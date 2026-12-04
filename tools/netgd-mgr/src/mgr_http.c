/* A small HTTP/1.1 server: one request per connection (Connection: close), Content-Length bodies only
   (no chunked uploads), every recv() / send() at most MGR_CHUNK = 16 KiB (KOS TCP broke on frames of 32 KiB
   and more, spec D4).  The whole body is read into RAM before the handler runs (at most MGR_MAX_BODY), so a
   range's CRC is checked before anything is written.  The router is a plain function (mgr_route) that the
   unit tests call without sockets. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdarg.h>
#include "mgr_thread.h"
#include "mgr.h"
#include "mgr_plat.h"

/* ------------------------------------------------------------------ response helpers */

void rs_init(mgr_resp_t *rs)
{
    memset(rs, 0, sizeof *rs);
    buf_init(&rs->body);
    jw_init(&rs->jw, &rs->body);
    rs->status = 200;
}

void rs_free(mgr_resp_t *rs)
{
    buf_free(&rs->body);
    free(rs->bin);
    rs->bin = NULL;
}

jw_t *rs_json(mgr_resp_t *rs, int status)
{
    buf_reset(&rs->body);
    free(rs->bin);
    rs->bin = NULL;
    rs->binlen = 0;
    rs->ctype = "application/json";
    rs->status = status;
    jw_init(&rs->jw, &rs->body);
    jw_obj(&rs->jw, NULL);
    return &rs->jw;
}

jw_t *rs_err(mgr_resp_t *rs, int status, const char *code, const char *msg)
{
    jw_t *j = rs_json(rs, status);
    rs->hdr[0] = 0;
    jw_str(j, "error", code);
    jw_str(j, "message", msg ? msg : code);
    return j;
}

void rs_header(mgr_resp_t *rs, const char *fmt, ...)
{
    size_t l = strlen(rs->hdr);
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(rs->hdr + l, sizeof rs->hdr - l, fmt, ap);
    va_end(ap);
}

void rs_finish(mgr_resp_t *rs) { jw_finish(&rs->jw); }

/* ------------------------------------------------------------------ request helpers */

static int hexd(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

int url_decode(const char *in, size_t n, char *out, size_t outn)
{
    size_t o = 0;
    for (size_t i = 0; i < n; i++) {
        char c = in[i];
        if (c == '%') {
            int a, b;
            if (i + 2 >= n) return -1;
            a = hexd(in[i + 1]);
            b = hexd(in[i + 2]);
            if (a < 0 || b < 0) return -1;
            c = (char)(a * 16 + b);
            if (!c) return -1;
            i += 2;
        } else if (c == '+') {
            c = ' ';
        }
        if (o + 1 >= outn) return -1;
        out[o++] = c;
    }
    out[o] = 0;
    return 0;
}

int rq_query(const mgr_req_t *rq, const char *key, char *out, size_t n)
{
    const char *p = rq->query;
    size_t kl = strlen(key);
    while (*p) {
        const char *amp = strchr(p, '&');
        size_t l = amp ? (size_t)(amp - p) : strlen(p);
        const char *eq = memchr(p, '=', l);
        size_t nl = eq ? (size_t)(eq - p) : l;
        if (nl == kl && !memcmp(p, key, kl)) {
            if (!eq) { if (n) out[0] = 0; return 1; }
            if (url_decode(eq + 1, l - nl - 1, out, n)) { if (n) out[0] = 0; return -1; }
            return 1;
        }
        p += l;
        if (*p == '&') p++;
    }
    if (n) out[0] = 0;
    return 0;
}

int rq_query_u64(const mgr_req_t *rq, const char *key, uint64_t *v)
{
    char s[32];
    uint64_t x = 0;
    int f = rq_query(rq, key, s, sizeof s);
    if (f <= 0) return f;
    if (!s[0] || strlen(s) > 19) return -1;
    for (const char *c = s; *c; c++) {
        if (*c < '0' || *c > '9') return -1;
        x = x * 10 + (uint64_t)(*c - '0');
    }
    *v = x;
    return 1;
}

int rq_flag(const mgr_req_t *rq, const char *key)
{
    char s[16];
    if (rq_query(rq, key, s, sizeof s) <= 0) return 0;
    return !strcmp(s, "1") || !strcmp(s, "true") || !strcmp(s, "yes");
}

static int ieq_n(const char *a, const char *b, size_t n)
{
    for (size_t i = 0; i < n; i++) {
        char x = a[i], y = b[i];
        if (x >= 'A' && x <= 'Z') x += 32;
        if (y >= 'A' && y <= 'Z') y += 32;
        if (x != y) return 0;
        if (!x) return 1;
    }
    return 1;
}

static void hdr_val(const char *v, char *out, size_t n)
{
    size_t l;
    while (*v == ' ' || *v == '\t') v++;
    l = strlen(v);
    while (l && (v[l - 1] == ' ' || v[l - 1] == '\t' || v[l - 1] == '\r')) l--;
    if (l >= n) l = n - 1;
    memcpy(out, v, l);
    out[l] = 0;
}

int mgr_parse_head(char *head, mgr_req_t *rq)
{
    char *line = head, *nl, *sp1, *sp2, *target, *q;
    memset(rq, 0, sizeof *rq);
    nl = strstr(line, "\r\n");
    if (!nl) return 400;
    *nl = 0;
    sp1 = strchr(line, ' ');
    if (!sp1) return 400;
    *sp1 = 0;
    target = sp1 + 1;
    sp2 = strchr(target, ' ');
    if (!sp2 || strncmp(sp2 + 1, "HTTP/1.", 7)) return 400;
    *sp2 = 0;
    if (strlen(line) >= sizeof rq->method) return 405;
    strcpy(rq->method, line);
    q = strchr(target, '?');
    if (q) {
        *q = 0;
        if (strlen(q + 1) >= sizeof rq->query) return 414;
        strcpy(rq->query, q + 1);
    }
    if (strlen(target) >= sizeof rq->path || target[0] != '/') return target[0] != '/' ? 400 : 414;
    strcpy(rq->path, target);
    /* segments, decoded */
    {
        const char *p = rq->path + 1;
        while (*p) {
            const char *e = strchr(p, '/');
            size_t l = e ? (size_t)(e - p) : strlen(p);
            if (l) {
                if (rq->nseg >= MGR_MAX_SEG) return 404;
                if (url_decode(p, l, rq->seg[rq->nseg], sizeof rq->seg[0])) return 400;
                rq->nseg++;
            }
            p += l;
            if (*p == '/') p++;
        }
    }
    /* headers */
    line = nl + 2;
    while (*line) {
        char *colon, *v;
        nl = strstr(line, "\r\n");
        if (nl) *nl = 0;
        colon = strchr(line, ':');
        if (colon) {
            size_t kl = (size_t)(colon - line);
            *colon = 0;
            v = colon + 1;
            if (kl == 14 && ieq_n(line, "content-length", 14)) {
                char s[24];
                uint64_t x = 0;
                hdr_val(v, s, sizeof s);
                if (!s[0]) return 400;
                for (char *c = s; *c; c++) {
                    if (*c < '0' || *c > '9') return 400;
                    x = x * 10 + (uint64_t)(*c - '0');
                    if (x > 0xFFFFFFFFull) return 413;
                }
                rq->has_len = 1;
                rq->clen = x;
            } else if (kl == 17 && ieq_n(line, "transfer-encoding", 17)) {
                char s[32];
                hdr_val(v, s, sizeof s);
                if (!ieq_n(s, "identity", 9)) rq->chunked = 1;
            } else if (kl == 7 && ieq_n(line, "x-crc32", 7)) {
                hdr_val(v, rq->xcrc, sizeof rq->xcrc);
                rq->has_xcrc = 1;
            } else if (kl == 12 && ieq_n(line, "x-file-crc32", 12)) {
                hdr_val(v, rq->xfilecrc, sizeof rq->xfilecrc);
                rq->has_xfilecrc = 1;
            } else if (kl == 8 && ieq_n(line, "if-match", 8)) {
                hdr_val(v, rq->ifmatch, sizeof rq->ifmatch);
            }
        }
        if (!nl) break;
        line = nl + 2;
    }
    return 0;
}

/* ------------------------------------------------------------------ router */

typedef void (*handler_t)(mgr_req_t *rq, mgr_resp_t *rs);
typedef struct {
    const char *method;
    const char *pat;            /* segments separated by '/', "*" matches one segment */
    handler_t h;
} route_t;

static void api_root(mgr_req_t *rq, mgr_resp_t *rs);

static const route_t routes[] = {
    { "GET",    "api/info",                 api_info },
    { "GET",    "api/events",               api_events },
    { "GET",    "api/approvals/*",          api_approval_get },
    { "GET",    "api/jobs/*",               api_job_get },
    { "DELETE", "api/jobs/*",               api_job_delete },
    { "POST",   "api/session/arm",          api_session_arm },
    { "POST",   "api/session/end",          api_session_end },
    { "GET",    "api/sd/ls",                api_sd_ls },
    { "GET",    "api/sd/stat",              api_sd_stat },
    { "GET",    "api/sd/statfs",            api_sd_statfs },
    { "GET",    "api/sd/probe",             api_sd_probe },
    { "GET",    "api/sd/file",              api_sd_file_get },
    { "PUT",    "api/sd/file",              api_sd_file_put },
    { "DELETE", "api/sd/file",              api_sd_file_delete },
    { "POST",   "api/sd/mkdir",             api_sd_mkdir },
    { "POST",   "api/sd/rename",            api_sd_rename },
    { "POST",   "api/sd/verify",            api_sd_verify },
    { "POST",   "api/sd/image",             api_image_begin },
    { "GET",    "api/sd/image/*",           api_job_get },
    { "PUT",    "api/sd/image/*/data",      api_image_data },
    { "POST",   "api/sd/image/*/pull",      api_image_pull },
    { "POST",   "api/sd/image/*/commit",    api_image_commit },
    { "GET",    "",                         api_root },
};

#ifdef MGR_HOST
void mgr_host_route(mgr_req_t *rq, mgr_resp_t *rs, int *handled);     /* host/main_host.c: /api/test/... */
#endif

/* 1 = the path matches (method aside) */
static int match(const mgr_req_t *rq, const char *pat)
{
    int i = 0;
    const char *p = pat;
    if (!*p) return rq->nseg == 0;
    while (*p) {
        const char *e = strchr(p, '/');
        size_t l = e ? (size_t)(e - p) : strlen(p);
        if (i >= rq->nseg) return 0;
        if (!(l == 1 && *p == '*') && (strlen(rq->seg[i]) != l || memcmp(rq->seg[i], p, l))) return 0;
        i++;
        p += l;
        if (*p == '/') p++;
    }
    return i == rq->nseg;
}

void mgr_route(mgr_req_t *rq, mgr_resp_t *rs)
{
    int path_ok = 0;
    if (!strcmp(rq->method, "OPTIONS")) {
        rs_json(rs, 204);
        buf_reset(&rs->body);
        rs->jw.depth = 0;
        rs_header(rs, "Access-Control-Allow-Methods: GET, PUT, POST, PATCH, DELETE, OPTIONS\r\n"
                      "Access-Control-Allow-Headers: Content-Type, If-Match, X-CRC32, X-File-CRC32\r\n");
        return;
    }
#ifdef MGR_HOST
    {
        int handled = 0;
        mgr_host_route(rq, rs, &handled);
        if (handled) return;
    }
#endif
    if (rq->nseg >= 2 && !strcmp(rq->seg[0], "api") && !strcmp(rq->seg[1], "vmu")) {
        if (mgr_vmu_route(rq, rs)) return;
    }
    for (size_t i = 0; i < sizeof routes / sizeof routes[0]; i++) {
        if (!match(rq, routes[i].pat)) continue;
        path_ok = 1;
        if (strcmp(rq->method, routes[i].method)) continue;
        routes[i].h(rq, rs);
        return;
    }
    if (path_ok) rs_err(rs, 405, "method_not_allowed", "method not allowed for this path");
    else rs_err(rs, 404, "not_found", "no such API path");
}

static void api_root(mgr_req_t *rq, mgr_resp_t *rs)
{
    (void)rq;
    rs_json(rs, 200);
    rs->jw.depth = 0;
    buf_reset(&rs->body);
    rs->ctype = "text/html; charset=us-ascii";
    buf_printf(&rs->body, "<!doctype html><html><head><title>netgd-mgr</title></head><body><h1>%s %s</h1>"
               "<p>session: %s</p><p>See <a href=\"/api/info\">/api/info</a>.</p></body></html>\n",
               MGR_APP, MGR_VERSION, mgr_session_state_name());
}

/* ------------------------------------------------------------------ connection */

static const char *reason(int s)
{
    switch (s) {
    case 200: return "OK";
    case 201: return "Created";
    case 202: return "Accepted";
    case 204: return "No Content";
    case 400: return "Bad Request";
    case 403: return "Forbidden";
    case 404: return "Not Found";
    case 405: return "Method Not Allowed";
    case 409: return "Conflict";
    case 411: return "Length Required";
    case 412: return "Precondition Failed";
    case 413: return "Payload Too Large";
    case 414: return "URI Too Long";
    case 422: return "Unprocessable Entity";
    case 428: return "Precondition Required";
    case 431: return "Request Header Fields Too Large";
    case 500: return "Internal Server Error";
    case 501: return "Not Implemented";
    case 503: return "Service Unavailable";
    case 507: return "Insufficient Storage";
    default: return "Status";
    }
}

static int send_all(int fd, const void *buf, size_t n)
{
    const uint8_t *p = (const uint8_t *)buf;
    while (n) {
        int c = (int)(n > MGR_CHUNK ? MGR_CHUNK : n);
        int r = mgr_sock_send(fd, p, c);
        if (r <= 0) return -1;
        p += r;
        n -= (size_t)r;
    }
    return 0;
}

static void send_resp(int fd, mgr_resp_t *rs)
{
    char head[1024];
    const void *body;
    size_t blen;
    int n;
    rs_finish(rs);
    if (rs->body.oom) {
        rs_err(rs, 500, "internal", "out of memory building the response");
        rs_finish(rs);
    }
    if (rs->bin) { body = rs->bin; blen = rs->binlen; }
    else { body = rs->body.p ? rs->body.p : ""; blen = rs->body.len; }
    if (rs->status == 204) blen = 0;
    n = snprintf(head, sizeof head,
                 "HTTP/1.1 %d %s\r\nContent-Type: %s\r\nContent-Length: %u\r\nConnection: close\r\n"
                 "Access-Control-Allow-Origin: *\r\n"
                 "Access-Control-Expose-Headers: ETag, X-CRC32, X-File-Size, X-Offset\r\n%s\r\n",
                 rs->status, reason(rs->status), rs->ctype ? rs->ctype : "application/json", (unsigned)blen, rs->hdr);
    if (n < 0 || (size_t)n >= sizeof head) return;
    if (send_all(fd, head, (size_t)n)) return;
    if (blen) send_all(fd, body, blen);
}

/* answer an error before routing (no body read) */
static void early(int fd, int status, const char *code, const char *msg, uint32_t max)
{
    mgr_resp_t rs;
    jw_t *j;
    rs_init(&rs);
    j = rs_err(&rs, status, code, msg);
    if (max) jw_u64(j, "max", max);
    send_resp(fd, &rs);
    rs_free(&rs);
}

void mgr_http_conn(int fd)
{
    static const int head_max = 4096;
    char *head = (char *)malloc((size_t)head_max + 1);
    mgr_req_t *rq = (mgr_req_t *)malloc(sizeof *rq);
    mgr_resp_t rs;
    int got = 0, st;
    char *end = NULL;
    uint32_t extra = 0;
    if (!head || !rq) { free(head); free(rq); return; }
    /* the head, byte-wise bounded by head_max; what follows it is the start of the body */
    while (!end) {
        int r;
        if (got >= head_max) { early(fd, 431, "bad_request", "request head larger than 4 KiB", 0); goto out; }
        r = mgr_sock_recv(fd, head + got, head_max - got);
        if (r <= 0) goto out;
        got += r;
        head[got] = 0;
        end = strstr(head, "\r\n\r\n");
    }
    extra = (uint32_t)(got - (int)(end + 4 - head));
    end[2] = 0;                                 /* keep the last header's \r\n */
    st = mgr_parse_head(head, rq);
    if (st) {
        early(fd, st, st == 405 ? "method_not_allowed" : st == 404 ? "not_found" : "bad_request", "malformed request", 0);
        goto out;
    }
    if (rq->chunked) { early(fd, 411, "length_required", "Transfer-Encoding is not supported; send Content-Length", 0); goto out; }
    if (!rq->has_len && (!strcmp(rq->method, "PUT") || !strcmp(rq->method, "PATCH"))) {
        early(fd, 411, "length_required", "Content-Length required", 0);
        goto out;
    }
    if (rq->clen > MGR_MAX_BODY) { early(fd, 413, "too_large", "request body too large", MGR_MAX_BODY); goto out; }
    if (rq->clen) {
        uint32_t have = 0, want = (uint32_t)rq->clen;
        rq->body = (uint8_t *)malloc(want + 1);
        if (!rq->body) { early(fd, 500, "internal", "out of memory for the body", 0); goto out; }
        if (extra > want) extra = want;
        memcpy(rq->body, end + 4, extra);
        have = extra;
        while (have < want) {
            uint32_t c = want - have > MGR_CHUNK ? MGR_CHUNK : want - have;
            int r = mgr_sock_recv(fd, rq->body + have, (int)c);
            if (r <= 0) goto out;               /* the client went away: nothing is done */
            have += (uint32_t)r;
        }
        rq->body[want] = 0;
        rq->blen = want;
    }
    rs_init(&rs);
    mgr_route(rq, &rs);
    mgr_ui_last("%s %s %d", rq->method, rq->path, rs.status);
    mgr_log("HTTP %s %s?%s %d", rq->method, rq->path, rq->query, rs.status);
    send_resp(fd, &rs);
    if (rs.exit_after) {
        mgr_sock_close(fd);
        rs_free(&rs);
        mgr_plat_exit();
    }
    rs_free(&rs);
out:
    if (rq) free(rq->body);
    free(rq);
    free(head);
}

/* ------------------------------------------------------------------ accept loop + handler threads */

#define QLEN 8
static int q_fd[QLEN];
static int q_n;
static mgr_mutex_t q_mx;                /* initialized in mgr_http_run */
static mgr_cond_t q_cv;

static void *handler_main(void *arg)
{
    (void)arg;
    for (;;) {
        int fd;
        mx_lock(&q_mx);
        while (!q_n) cv_wait(&q_cv, &q_mx);
        fd = q_fd[0];
        memmove(q_fd, q_fd + 1, sizeof q_fd[0] * (size_t)(q_n - 1));
        q_n--;
        mx_unlock(&q_mx);
        mgr_http_conn(fd);
        mgr_sock_close(fd);
    }
    return NULL;
}

void mgr_http_run(int port)
{
    int ls = -1;
    while (ls < 0) {
        ls = mgr_sock_listen(port);
        if (ls < 0) { mgr_log("netgd-mgr: cannot listen on port %d, retrying", port); mgr_sleep_ms(2000); }
    }
    mx_init(&q_mx);
    cv_init(&q_cv);
    for (int i = 0; i < MGR_HTTP_THREADS; i++) mgr_thread(handler_main, NULL, 128 * 1024);
    mgr_log("netgd-mgr: listening on port %d", port);
    while (!g_mgr.quit) {
        char peer[48];
        int fd = mgr_sock_accept(ls, peer, sizeof peer);
        if (fd < 0) { mgr_sleep_ms(50); continue; }
        mx_lock(&q_mx);
        if (q_n < QLEN) {
            q_fd[q_n++] = fd;
            fd = -1;
            cv_signal(&q_cv);
        }
        mx_unlock(&q_mx);
        if (fd >= 0) mgr_sock_close(fd);        /* the queue is full: the client retries */
    }
    mgr_sock_close(ls);
}
