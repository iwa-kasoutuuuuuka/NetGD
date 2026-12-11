/* A small HTTP/1.1 server: persistent connections (keep-alive, spec 3.2; Connection: close is honoured), Content-Length
   bodies only (no chunked uploads), every recv() / send() at most MGR_CHUNK = 16 KiB (KOS TCP broke on frames of 32 KiB
   and more, spec D4).  KOS 2.3 TCP sends no window update when recv() frees room, so a body larger than the 20 KiB
   window crawls (R175/R178: 4-6 KB/s); PUT ranges of 16 KiB, one request after the other on one connection, keep it
   at the NGTP speed: each answer carries the reopened window.  Pipelined requests (R238: a PC keeps MGR_PUT_INFLIGHT
   ranges in flight) are read and answered strictly in order: what a recv() brought after one request is the start of
   the next (http_one's *have).  The whole body is read into RAM before the handler runs (at most MGR_MAX_BODY), so a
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

static size_t hdr_len(const char *v)
{
    size_t l;
    while (*v == ' ' || *v == '\t') v++;
    l = strlen(v);
    while (l && (v[l - 1] == ' ' || v[l - 1] == '\t' || v[l - 1] == '\r')) l--;
    return l;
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
    rq->http10 = sp2[8] == '0';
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
            } else if (kl == 10 && ieq_n(line, "connection", 10)) {
                char s[64];
                hdr_val(v, s, sizeof s);
                for (char *c = s; *c; c++) if (*c >= 'A' && *c <= 'Z') *c += 32;
                if (strstr(s, "close")) rq->conn_close = 1;
                if (strstr(s, "keep-alive")) rq->conn_keep = 1;
            } else if (kl == 8 && ieq_n(line, "if-match", 8)) {
                hdr_val(v, rq->ifmatch, sizeof rq->ifmatch);
            } else if (kl == 4 && ieq_n(line, "host", 4)) {
                if (hdr_len(v) >= sizeof rq->host) return 400;
                hdr_val(v, rq->host, sizeof rq->host);
            } else if (kl == 6 && ieq_n(line, "origin", 6)) {
                rq->has_origin = 1;             /* one that does not fit is not a trusted one: left empty */
                if (hdr_len(v) < sizeof rq->origin) hdr_val(v, rq->origin, sizeof rq->origin);
            } else if (kl == 14 && ieq_n(line, "sec-fetch-site", 14)) {
                hdr_val(v, rq->fetch_site, sizeof rq->fetch_site);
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
    { "GET",    "api/debug",                api_debug },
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
    { "GET",    "api/sd/title",             api_sd_title },
    { "GET",    "api/sd/file",              api_sd_file_get },
    { "PUT",    "api/sd/file",              api_sd_file_put },
    { "DELETE", "api/sd/file",              api_sd_file_delete },
    { "POST",   "api/sd/mkdir",             api_sd_mkdir },
    { "POST",   "api/sd/selftag",           api_sd_selftag },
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
    if (g_mgr.leaving) {                        /* "back" (mgr_back.c): the Dreamcast is about to restart */
        rs_err(rs, 503, "leaving", "the Dreamcast is going back to the DC Toolbox menu");
        return;
    }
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

/* ------------------------------------------------------------------ who may ask (spec 3.1) */

/* There is no login (spec D1: a direct cable).  What is cheap and costs the PC tools nothing:
     - Host must be an IPv4 literal or "localhost": a page that reaches the DC through DNS rebinding carries its
       own host name;
     - a request a browser sends for another site's page (an Origin that is not a local one, or
       Sec-Fetch-Site: cross-site without one) is refused, and only local origins get the CORS headers: a web
       page the PC happens to visit cannot drive the DC (CSRF);
     - the first client address owns the server until netgd-mgr exits: a second machine on the LAN gets 403. */
static char s_owner[20];

void mgr_access_owner(char *out, size_t n)
{
    lock_st();
    snprintf(out, n, "%s", s_owner);
    unlock_st();
}

void mgr_access_reset(void)
{
    lock_st();
    s_owner[0] = 0;
    unlock_st();
}

static int is_ipv4(const char *s, size_t n)
{
    int parts = 0, digits = 0, val = 0;
    for (size_t i = 0; i <= n; i++) {
        if (i < n && s[i] >= '0' && s[i] <= '9') {
            val = val * 10 + (s[i] - '0');
            if (++digits > 3 || val > 255) return 0;
        } else if (i == n || s[i] == '.') {
            if (!digits) return 0;
            parts++;
            digits = 0;
            val = 0;
        } else {
            return 0;
        }
    }
    return parts == 4;
}

/* "host[:port]" -> the length of host (0 = malformed) */
static size_t host_part(const char *h)
{
    const char *c;
    size_t l;
    if (h[0] == '[') {
        c = strchr(h, ']');
        if (!c) return 0;
        l = (size_t)(c + 1 - h);
    } else {
        c = strchr(h, ':');
        l = c ? (size_t)(c - h) : strlen(h);
    }
    c = h + l;
    if (*c == ':') {
        if (!c[1] || strlen(c + 1) > 5) return 0;
        for (c++; *c; c++) if (*c < '0' || *c > '9') return 0;
    } else if (*c) {
        return 0;
    }
    return l;
}

static int origin_trusted(const mgr_req_t *rq, size_t host_len)
{
    const char *o = rq->origin;
    size_t l;
    if (!strncmp(o, "http://", 7)) o += 7;
    else if (!strncmp(o, "https://", 8)) o += 8;
    else return 0;                              /* "null" (a file, a sandboxed frame), an extension, ... */
    l = host_part(o);
    if (!l) return 0;
    if ((l == 9 && ieq_n(o, "localhost", 9)) || (l == 9 && !memcmp(o, "127.0.0.1", 9)) || (l == 5 && !memcmp(o, "[::1]", 5))) return 1;
    if (host_len && l == host_len && ieq_n(o, rq->host, l)) return 1;        /* a page the DC itself served */
    return l == strlen(g_mgr.ip) && !memcmp(o, g_mgr.ip, l);
}

static int forbid(mgr_resp_t *rs, const char *reason, const char *msg)
{
    jw_str(rs_err(rs, 403, "forbidden", msg), "reason", reason);
    return -1;
}

int mgr_access_check(const mgr_req_t *rq, mgr_resp_t *rs)
{
    size_t hl = 0;
    int origin_ok = 0;
    if (rq->host[0]) {
        hl = host_part(rq->host);
        if (!hl || !(is_ipv4(rq->host, hl) || (hl == 9 && ieq_n(rq->host, "localhost", 9))))
            return forbid(rs, "host", "the Host header must be the Dreamcast's IP address");
    }
    if (rq->has_origin) {
        if (!origin_trusted(rq, hl)) return forbid(rs, "origin", "requests from this web origin are not accepted");
        origin_ok = 1;
    } else if (!strcmp(rq->fetch_site, "cross-site") || !strcmp(rq->fetch_site, "same-site")) {
        return forbid(rs, "origin", "requests from another web site are not accepted");
    }
    if (rq->peer[0]) {
        char owner[sizeof s_owner];
        lock_st();
        if (!s_owner[0]) snprintf(s_owner, sizeof s_owner, "%s", rq->peer);
        snprintf(owner, sizeof owner, "%s", s_owner);
        unlock_st();
        if (strcmp(owner, rq->peer)) {
            jw_str(rs_err(rs, 403, "forbidden", "another client owns this netgd-mgr (restart it on the Dreamcast to change)"), "reason", "client");
            jw_str(&rs->jw, "owner", owner);
            return -1;
        }
    }
    if (origin_ok) snprintf(rs->cors, sizeof rs->cors, "%s", rq->origin);
    return 0;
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

/* recv() that gives up: after idle_ms without a byte, or once total_ms have passed since t0.  > 0 bytes; 0 the peer
   closed; < 0 an error or the time is up */
static int recv_wait(int fd, void *buf, int n, uint32_t t0, uint32_t total_ms, uint32_t idle_ms)
{
    uint32_t el = mgr_ms() - t0, left;
    int r;
    if (el >= total_ms) return -1;
    left = total_ms - el;
    if (left > idle_ms) left = idle_ms;
    r = mgr_sock_recv(fd, buf, n, left);
    if (r > 0) g_net_rx += (uint32_t)r;
    return r == 0 ? 0 : r < 0 ? -1 : r;
}

static int send_all(int fd, const void *buf, size_t n)
{
    const uint8_t *p = (const uint8_t *)buf;
    while (n) {
        int c = (int)(n > MGR_CHUNK ? MGR_CHUNK : n);
        int r = mgr_sock_send(fd, p, c, MGR_IO_TIMEOUT_MS);       /* a client that does not read: -1 */
        if (r <= 0) return -1;
        p += r;
        n -= (size_t)r;
    }
    return 0;
}

/* 0 = sent; keep: the connection stays open for the next request (HTTP/1.1 keep-alive) */
static int send_resp(int fd, mgr_resp_t *rs, int keep)
{
    char head[1536], cors[400];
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
    cors[0] = 0;
    if (rs->cors[0])                            /* a trusted (local) Origin only: mgr_access_check */
        snprintf(cors, sizeof cors, "Access-Control-Allow-Origin: %s\r\nVary: Origin\r\n"
                 "Access-Control-Expose-Headers: ETag, X-CRC32, X-File-Size, X-Offset\r\n", rs->cors);
    n = snprintf(head, sizeof head,
                 "HTTP/1.1 %d %s\r\nContent-Type: %s\r\nContent-Length: %u\r\nConnection: %s\r\n"
                 "X-Content-Type-Options: nosniff\r\n%s%s\r\n",
                 rs->status, reason(rs->status), rs->ctype ? rs->ctype : "application/json", (unsigned)blen,
                 keep ? "keep-alive" : "close", cors, rs->hdr);
    if (n < 0 || (size_t)n >= sizeof head) return -1;
    /* head and a small body in one send: one segment for the usual JSON answer */
    if (blen && (size_t)n + blen <= sizeof head && !rs->bin) {
        memcpy(head + n, body, blen);
        return send_all(fd, head, (size_t)n + blen);
    }
    if (send_all(fd, head, (size_t)n)) return -1;
    return blen ? send_all(fd, body, blen) : 0;
}

/* answer an error before routing (no body read); the connection is closed after it */
static void early(int fd, int status, const char *code, const char *msg, uint32_t max)
{
    mgr_resp_t rs;
    jw_t *j;
    rs_init(&rs);
    j = rs_err(&rs, status, code, msg);
    if (max) jw_u64(j, "max", max);
    send_resp(fd, &rs, 0);
    rs_free(&rs);
}

static volatile int s_queued;           /* connections waiting for a handler (an idle keep-alive gives way) */
static volatile uint32_t s_quiet_lines; /* range answers not logged since the last line (a count only: no lock) */

/* One request on fd.  head[0..*have) holds what was received after the previous request (keep-alive); on return it
   holds what came after this one.  1 = the connection may serve another request, 0 = close it. */
static int http_one(int fd, const char *peer, char *head, int *have, int hb, int first)
{
    static const int head_max = 4096;
    mgr_req_t *rq = (mgr_req_t *)malloc(sizeof *rq);
    mgr_resp_t rs;
    int got = *have, st, keep = 0;
    char *end = NULL;
    uint32_t extra = 0, t0 = mgr_ms(), body_off;
    if (!rq) return 0;
    rq->body = NULL;
    *have = 0;
    head[got] = 0;
    end = got ? strstr(head, "\r\n\r\n") : NULL;
    /* the head, byte-wise bounded by head_max; what follows it is the start of the body */
    while (!end) {
        int r;
        if (got >= head_max) { early(fd, 431, "bad_request", "request head larger than 4 KiB", 0); goto out; }
        if (!got && !first) {
            /* keep-alive: wait for the next request in short steps; give the thread up to a waiting connection, or
               after MGR_KEEPALIVE_IDLE_MS */
            mgr_hb(hb, 'k');
            r = mgr_sock_recv(fd, head, head_max, 100);
            if (r == MGR_SOCK_TIMEOUT) {
                if (s_queued || g_mgr.quit || g_mgr.http_hold || mgr_ms() - t0 >= MGR_KEEPALIVE_IDLE_MS) goto out;
                continue;
            }
            if (r <= 0) goto out;
            g_net_rx += (uint32_t)r;
            t0 = mgr_ms();
        } else {
            mgr_hb(hb, 'h');
            r = recv_wait(fd, head + got, head_max - got, t0, MGR_HEAD_TIMEOUT_MS, MGR_HEAD_TIMEOUT_MS);
            if (r <= 0) goto out;               /* closed, or a head that does not come: nothing is answered */
        }
        got += r;
        head[got] = 0;
        end = strstr(head, "\r\n\r\n");
        /* a NUL inside the head (the start of a binary body after it is fine) */
        if (!end && strlen(head) < (size_t)got) { early(fd, 400, "bad_request", "malformed request", 0); goto out; }
    }
    body_off = (uint32_t)(end + 4 - head);
    extra = (uint32_t)got - body_off;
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
    snprintf(rq->peer, sizeof rq->peer, "%s", peer ? peer : "");
    rs_init(&rs);
    if (mgr_access_check(rq, &rs)) {
        mgr_log("HTTP %s %s refused (peer %s host %s origin %s)", rq->method, rq->path, rq->peer, rq->host, rq->origin);
        send_resp(fd, &rs, 0);
        rs_free(&rs);
        goto out;
    }
    if (rq->clen > MGR_MAX_BODY) {
        /* answer, then take (and drop) a little of what the client is still sending, so that it reads the
           answer instead of a reset */
        uint32_t t1 = mgr_ms();
        uint64_t left = rq->clen > extra ? rq->clen - extra : 0;
        rs_free(&rs);
        early(fd, 413, "too_large", "request body too large", MGR_MAX_BODY);
        while (left && left <= 8u * 1024u * 1024u) {
            int r = recv_wait(fd, head, head_max, t1, 3000, 1000);
            if (r <= 0) break;
            left -= (uint64_t)r > left ? left : (uint64_t)r;
        }
        goto out;
    }
    /* HTTP/1.1 keeps the connection unless the client says close; HTTP/1.0 only with keep-alive */
    keep = rq->http10 ? rq->conn_keep : !rq->conn_close;
    t0 = mgr_ms();
    {
        uint32_t want = (uint32_t)rq->clen, bh = 0, more = 0;
        if (extra > want) { more = extra - want; extra = want; }       /* the next request's start (pipelined) */
        if (want) {
            /* the whole body in RAM before anything is done with it: no lock is ever held while the PC sends */
            rq->body = (uint8_t *)malloc(want + 1);
            if (!rq->body) { rs_free(&rs); early(fd, 500, "internal", "out of memory for the body", 0); keep = 0; goto out; }
            memcpy(rq->body, head + body_off, extra);
            bh = extra;
            mgr_hb(hb, 'b');
            while (bh < want) {
                uint32_t c = want - bh > MGR_CHUNK ? MGR_CHUNK : want - bh;
                int r = recv_wait(fd, rq->body + bh, (int)c, t0, MGR_BODY_TIMEOUT_MS, MGR_IO_TIMEOUT_MS);
                if (r <= 0) { rs_free(&rs); keep = 0; goto out; }    /* the client went away or stalled: nothing is done */
                bh += (uint32_t)r;
                mgr_hb(hb, 'b');
            }
            rq->body[want] = 0;
            rq->blen = want;
        }
        if (more) {
            memmove(head, head + body_off + extra, more);
            *have = (int)more;
        }
    }
    mgr_hb(hb, 'r');
    mgr_route(rq, &rs);
    g_net_requests++;
    mgr_ui_last("%s %s %d", rq->method, rq->path, rs.status);
    /* R238: no line for a routine range (rs.quiet: a PUT / image range that did not finish the file, a GET range past
       offset 0).  Standalone, printf goes to the SCIF at 115200 baud and KOS writes it by busy-waiting: a ~85-character
       line held the handler about 7 ms, a quarter of a 16 KiB PUT range's time on hardware (R235: ~30 ms a range).
       The next logged line says how many were left out. */
    if (rs.quiet) {
        s_quiet_lines++;
    } else {
        uint32_t q = s_quiet_lines;
        s_quiet_lines = 0;
        if (q) mgr_log("HTTP %s %s?%s %d (+%u range answers not logged)", rq->method, rq->path, rq->query, rs.status,
                       (unsigned)q);
        else mgr_log("HTTP %s %s?%s %d", rq->method, rq->path, rq->query, rs.status);
    }
    if (rs.exit_after) keep = 0;
    mgr_hb(hb, 's');
    if (send_resp(fd, &rs, keep)) keep = 0;
    if (rs.exit_after) {
        mgr_sock_close(fd);
        rs_free(&rs);
        mgr_plat_exit();
    }
    rs_free(&rs);
    if (g_mgr.http_hold) keep = 0;              /* "back": every connection ends after its answer (mgr_http_quiesce) */
out:
    if (!keep) *have = 0;
    free(rq->body);
    free(rq);
    return keep;
}

void mgr_http_conn(int fd, const char *peer, int hb)
{
    char *head = (char *)malloc(4096 + 1);
    int have = 0, first = 1;
    if (!head) return;
    while (http_one(fd, peer, head, &have, hb, first)) first = 0;
    free(head);
}

/* ------------------------------------------------------------------ accept loop + handler threads */

#define QLEN 8
static int q_fd[QLEN];
static char q_peer[QLEN][20];
static int q_n;
static mgr_mutex_t q_mx;                /* initialized in mgr_http_run */
static mgr_cond_t q_cv;
static int q_active;                    /* handlers serving a connection (q_mx) */
static volatile int s_accept_held;      /* the accept loop has seen http_hold and accepts nothing */
static volatile int s_http_running;

static void *handler_main(void *arg)
{
    int hb = (int)(intptr_t)arg;
    for (;;) {
        int fd;
        char peer[20];
        mgr_hb(hb, 'i');
        mx_lock(&q_mx);
        while (!q_n) cv_wait(&q_cv, &q_mx);
        fd = q_fd[0];
        memcpy(peer, q_peer[0], sizeof peer);
        memmove(q_fd, q_fd + 1, sizeof q_fd[0] * (size_t)(q_n - 1));
        memmove(q_peer, q_peer + 1, sizeof q_peer[0] * (size_t)(q_n - 1));
        q_n--;
        s_queued = q_n;
        q_active++;
        mx_unlock(&q_mx);
        mgr_http_conn(fd, peer, hb);
        mgr_sock_close(fd);
        mx_lock(&q_mx);
        q_active--;
        mx_unlock(&q_mx);
    }
    return NULL;
}

void mgr_http_run(int port)
{
    int ls = -1;
    while (ls < 0) {
        ls = mgr_sock_listen(port);
        if (ls < 0) { mgr_log("manager: cannot listen on port %d, retrying", port); mgr_sleep_ms(2000); }
    }
    mx_init(&q_mx);
    cv_init(&q_cv);
    s_http_running = 1;
    for (int i = 0; i < MGR_HTTP_THREADS; i++) mgr_thread(handler_main, (void *)(intptr_t)(HB_H0 + i), 128 * 1024);
    mgr_log("manager: listening on port %d", port);
    while (!g_mgr.quit) {
        char peer[48];
        int fd;
        mgr_hb(HB_ACCEPT, 'a');
        if (g_mgr.http_hold) {                  /* "back": nothing new (mgr_http_quiesce) */
            s_accept_held = 1;
            mgr_sleep_ms(10);
            continue;
        }
        s_accept_held = 0;
        fd = mgr_sock_accept(ls, peer, sizeof peer);
        if (fd < 0) { mgr_sleep_ms(10); continue; }             /* KOS: non-blocking, nobody yet */
        mx_lock(&q_mx);
        if (g_mgr.http_hold) {
            /* accepted just before the hold (host: accept blocks): not served, closed at once */
        } else if (q_n < QLEN) {
            snprintf(q_peer[q_n], sizeof q_peer[0], "%s", peer);
            q_fd[q_n++] = fd;
            s_queued = q_n;
            fd = -1;
            cv_signal(&q_cv);
        }
        mx_unlock(&q_mx);
        if (fd >= 0) mgr_sock_close(fd);        /* the queue is full: the client retries */
    }
    mgr_sock_close(ls);
}

/* "back" (mgr_back.c): no new connection, every open one ends after its answer, and the handlers that serve one
   finish it.  0 = quiet (only `own` handlers - the caller's own, for the host test route - still in a connection),
   -1 = not within ms (the hold stays on; mgr_http_release turns it off).  Before mgr_http_run: quiet at once. */
int mgr_http_quiesce(uint32_t ms, int own)
{
    uint32_t t0 = mgr_ms();
    if (!s_http_running) { g_mgr.http_hold = 1; return 0; }
    mx_lock(&q_mx);                             /* set under q_mx: no connection is queued after this */
    g_mgr.http_hold = 1;
    s_accept_held = 0;                          /* the accept loop says so again for THIS hold */
    mx_unlock(&q_mx);
    for (;;) {
        int busy;
        mx_lock(&q_mx);
        busy = q_n > 0 || q_active > own;
        mx_unlock(&q_mx);
#ifdef MGR_HOST
        if (!busy) return 0;                    /* the host's accept() blocks: it cannot say it is held */
#else
        /* KOS: accept is non-blocking; the loop must also be out of it (no socket call when the network goes down) */
        if (!busy && s_accept_held) return 0;
#endif
        if (mgr_ms() - t0 >= ms) return -1;
        mgr_sleep_ms(10);
    }
}

void mgr_http_release(void) { g_mgr.http_hold = 0; }
