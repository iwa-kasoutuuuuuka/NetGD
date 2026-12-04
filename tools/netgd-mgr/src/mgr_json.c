/* Text buffer, JSON writer, JSON reader. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdarg.h>
#include "mgr_json.h"

/* ------------------------------------------------------------------ buffer */

void buf_init(mgr_buf_t *b) { memset(b, 0, sizeof *b); }
void buf_free(mgr_buf_t *b) { free(b->p); memset(b, 0, sizeof *b); }
void buf_reset(mgr_buf_t *b) { b->len = 0; b->oom = 0; if (b->p) b->p[0] = 0; }

static int grow(mgr_buf_t *b, size_t need)
{
    size_t c;
    char *q;
    if (b->len + need + 1 <= b->cap) return 0;
    c = b->cap ? b->cap : 256;
    while (c < b->len + need + 1) c *= 2;
    q = (char *)realloc(b->p, c);
    if (!q) { b->oom = 1; return -1; }
    b->p = q;
    b->cap = c;
    return 0;
}

void buf_put(mgr_buf_t *b, const char *s, size_t n)
{
    if (b->oom || grow(b, n)) return;
    memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = 0;
}

void buf_puts(mgr_buf_t *b, const char *s) { buf_put(b, s, strlen(s)); }

void buf_printf(mgr_buf_t *b, const char *fmt, ...)
{
    char tmp[256];
    va_list ap;
    int n;
    va_start(ap, fmt);
    n = vsnprintf(tmp, sizeof tmp, fmt, ap);
    va_end(ap);
    if (n < 0) return;
    if ((size_t)n < sizeof tmp) { buf_put(b, tmp, (size_t)n); return; }
    if (b->oom || grow(b, (size_t)n)) return;
    va_start(ap, fmt);
    vsnprintf(b->p + b->len, (size_t)n + 1, fmt, ap);
    va_end(ap);
    b->len += (size_t)n;
}

char *buf_steal(mgr_buf_t *b)
{
    char *p = b->p;
    if (!p) { p = (char *)malloc(1); if (p) p[0] = 0; }
    memset(b, 0, sizeof *b);
    return p;
}

/* ------------------------------------------------------------------ writer */

void json_escape(mgr_buf_t *b, const char *s, size_t n)
{
    buf_put(b, "\"", 1);
    for (size_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        char e[8];
        if (c == '"' || c == '\\') { e[0] = '\\'; e[1] = (char)c; buf_put(b, e, 2); }
        else if (c == '\n') buf_put(b, "\\n", 2);
        else if (c == '\r') buf_put(b, "\\r", 2);
        else if (c == '\t') buf_put(b, "\\t", 2);
        else if (c < 0x20 || c >= 0x7F) { snprintf(e, sizeof e, "\\u%04x", c); buf_put(b, e, 6); }
        else buf_put(b, (const char *)&c, 1);
    }
    buf_put(b, "\"", 1);
}

void jw_init(jw_t *j, mgr_buf_t *b) { memset(j, 0, sizeof *j); j->b = b; }

static void member(jw_t *j, const char *key)
{
    if (j->depth > 0) {
        if (j->n[j->depth - 1]) buf_put(j->b, ",", 1);
        j->n[j->depth - 1] = 1;
        if (j->kind[j->depth - 1] == '{') {
            json_escape(j->b, key ? key : "", key ? strlen(key) : 0);
            buf_put(j->b, ":", 1);
        }
    }
}

static void open_(jw_t *j, const char *key, char k)
{
    member(j, key);
    buf_put(j->b, k == '{' ? "{" : "[", 1);
    if (j->depth < JW_DEPTH) {
        j->kind[j->depth] = k;
        j->n[j->depth] = 0;
        j->depth++;
    }
}

void jw_obj(jw_t *j, const char *key) { open_(j, key, '{'); }
void jw_arr(jw_t *j, const char *key) { open_(j, key, '['); }

void jw_end(jw_t *j)
{
    if (!j->depth) return;
    j->depth--;
    buf_put(j->b, j->kind[j->depth] == '{' ? "}" : "]", 1);
}

void jw_finish(jw_t *j) { while (j->depth) jw_end(j); }

void jw_strn(jw_t *j, const char *key, const char *v, size_t n)
{
    member(j, key);
    if (!v) buf_put(j->b, "null", 4);
    else json_escape(j->b, v, n);
}

void jw_str(jw_t *j, const char *key, const char *v) { jw_strn(j, key, v, v ? strlen(v) : 0); }
void jw_int(jw_t *j, const char *key, long long v) { member(j, key); buf_printf(j->b, "%lld", v); }
void jw_u64(jw_t *j, const char *key, uint64_t v) { member(j, key); buf_printf(j->b, "%llu", (unsigned long long)v); }
void jw_bool(jw_t *j, const char *key, int v) { member(j, key); buf_puts(j->b, v ? "true" : "false"); }
void jw_null(jw_t *j, const char *key) { member(j, key); buf_put(j->b, "null", 4); }
void jw_hex(jw_t *j, const char *key, uint32_t v) { member(j, key); buf_printf(j->b, "\"%08X\"", (unsigned)v); }
void jw_raw(jw_t *j, const char *key, const char *json) { member(j, key); buf_puts(j->b, json ? json : "null"); }

/* ------------------------------------------------------------------ reader */

typedef struct { const char *p, *e; } rd_t;

static void ws(rd_t *r) { while (r->p < r->e && (*r->p == ' ' || *r->p == '\t' || *r->p == '\n' || *r->p == '\r')) r->p++; }

static int hexv(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

/* a string at r->p; out may be NULL (skip).  *outlen = the unescaped length.  0 ok, -1 bad, -2 does not fit */
static int str_(rd_t *r, char *out, size_t n, size_t *outlen)
{
    size_t o = 0;
    int fit = 1;
    if (r->p >= r->e || *r->p != '"') return -1;
    r->p++;
    while (r->p < r->e && *r->p != '"') {
        unsigned c = (unsigned char)*r->p++;
        char ch[4];
        size_t cl = 1;
        if (c < 0x20) return -1;
        if (c == '\\') {
            if (r->p >= r->e) return -1;
            c = (unsigned char)*r->p++;
            switch (c) {
            case 'n': ch[0] = '\n'; break;
            case 'r': ch[0] = '\r'; break;
            case 't': ch[0] = '\t'; break;
            case 'b': ch[0] = '\b'; break;
            case 'f': ch[0] = '\f'; break;
            case '"': case '\\': case '/': ch[0] = (char)c; break;
            case 'u': {
                unsigned v = 0;
                if (r->e - r->p < 4) return -1;
                for (int i = 0; i < 4; i++) { int h = hexv(r->p[i]); if (h < 0) return -1; v = v * 16 + (unsigned)h; }
                r->p += 4;
                if (!v) return -1;              /* a NUL would cut the C string short of what the PC meant */
                if (v < 0x80) ch[0] = (char)v;
                else if (v < 0x800) { ch[0] = (char)(0xC0 | (v >> 6)); ch[1] = (char)(0x80 | (v & 0x3F)); cl = 2; }
                else { ch[0] = (char)(0xE0 | (v >> 12)); ch[1] = (char)(0x80 | ((v >> 6) & 0x3F)); ch[2] = (char)(0x80 | (v & 0x3F)); cl = 3; }
                break;
            }
            default: return -1;
            }
        } else {
            ch[0] = (char)c;
        }
        if (out) {
            if (o + cl < n) memcpy(out + o, ch, cl);
            else fit = 0;
        }
        o += cl;
    }
    if (r->p >= r->e) return -1;
    r->p++;
    if (out && n) out[fit ? o : 0] = 0;
    if (outlen) *outlen = o;
    return fit ? 0 : -2;
}

static int value_(rd_t *r, int depth);

static int container_(rd_t *r, int depth, char close, int obj)
{
    r->p++;
    ws(r);
    if (r->p < r->e && *r->p == close) { r->p++; return 0; }
    for (;;) {
        ws(r);
        if (obj) {
            if (str_(r, NULL, 0, NULL)) return -1;
            ws(r);
            if (r->p >= r->e || *r->p != ':') return -1;
            r->p++;
        }
        if (value_(r, depth + 1)) return -1;
        ws(r);
        if (r->p >= r->e) return -1;
        if (*r->p == ',') { r->p++; continue; }
        if (*r->p == close) { r->p++; return 0; }
        return -1;
    }
}

static int lit(rd_t *r, const char *w)
{
    size_t n = strlen(w);
    if ((size_t)(r->e - r->p) < n || memcmp(r->p, w, n)) return -1;
    r->p += n;
    return 0;
}

static int value_(rd_t *r, int depth)
{
    if (depth > 32) return -1;
    ws(r);
    if (r->p >= r->e) return -1;
    switch (*r->p) {
    case '"': return str_(r, NULL, 0, NULL) == 0 ? 0 : -1;
    case '{': return container_(r, depth, '}', 1);
    case '[': return container_(r, depth, ']', 0);
    case 't': return lit(r, "true");
    case 'f': return lit(r, "false");
    case 'n': return lit(r, "null");
    default: {
        const char *s = r->p;
        if (*r->p == '-') r->p++;
        while (r->p < r->e && ((*r->p >= '0' && *r->p <= '9') || *r->p == '.' || *r->p == 'e' || *r->p == 'E' ||
                               *r->p == '+' || *r->p == '-'))
            r->p++;
        return r->p > s ? 0 : -1;
    }
    }
}

int jr_valid_object(const char *json, size_t len)
{
    rd_t r = { json, json + len };
    ws(&r);
    if (r.p >= r.e || *r.p != '{') return 0;
    if (value_(&r, 0)) return 0;
    ws(&r);
    return r.p == r.e;
}

/* position r at the value of top-level member `key`; 1 found, 0 absent, -1 malformed */
static int find(const char *json, size_t len, const char *key, rd_t *r)
{
    char k[64];
    r->p = json;
    r->e = json + len;
    ws(r);
    if (r->p >= r->e || *r->p != '{') return -1;
    r->p++;
    ws(r);
    if (r->p < r->e && *r->p == '}') return 0;
    for (;;) {
        int rc;
        ws(r);
        rc = str_(r, k, sizeof k, NULL);
        if (rc == -1) return -1;
        ws(r);
        if (r->p >= r->e || *r->p != ':') return -1;
        r->p++;
        ws(r);
        if (rc == 0 && !strcmp(k, key)) return 1;
        if (value_(r, 1)) return -1;
        ws(r);
        if (r->p >= r->e) return -1;
        if (*r->p == ',') { r->p++; continue; }
        if (*r->p == '}') return 0;
        return -1;
    }
}

int jr_str(const char *json, size_t len, const char *key, char *out, size_t n)
{
    rd_t r;
    int f = find(json, len, key, &r);
    if (f <= 0) return f;
    return str_(&r, out, n, NULL) == 0 ? 1 : -1;
}

int jr_str_alloc(const char *json, size_t len, const char *key, char **out, size_t *outlen)
{
    rd_t r, r2;
    size_t n = 0;
    int f = find(json, len, key, &r);
    if (f <= 0) return f;
    r2 = r;
    if (str_(&r2, NULL, 0, &n)) return -1;
    *out = (char *)malloc(n + 1);
    if (!*out) return -1;
    if (str_(&r, *out, n + 1, outlen)) { free(*out); *out = NULL; return -1; }
    return 1;
}

int jr_bool(const char *json, size_t len, const char *key, int *v)
{
    rd_t r;
    int f = find(json, len, key, &r);
    if (f <= 0) return f;
    if (!lit(&r, "true") || !lit(&r, "1")) { *v = 1; return 1; }
    if (!lit(&r, "false") || !lit(&r, "0")) { *v = 0; return 1; }
    if (!lit(&r, "null")) return 0;
    return -1;
}

int jr_strs(const char *json, size_t len, const char *key, int (*cb)(void *ctx, int i, const char *s), void *ctx)
{
    rd_t r;
    char s[512];
    int i = 0;
    int f = find(json, len, key, &r);
    if (f <= 0) return f;
    if (!lit(&r, "null")) return 0;
    if (r.p >= r.e || *r.p != '[') return -1;
    r.p++;
    ws(&r);
    if (r.p < r.e && *r.p == ']') return 0;
    for (;;) {
        ws(&r);
        if (str_(&r, s, sizeof s, NULL)) return -1;
        if (cb && cb(ctx, i, s)) return -1;
        i++;
        ws(&r);
        if (r.p >= r.e) return -1;
        if (*r.p == ',') { r.p++; continue; }
        if (*r.p == ']') return i;
        return -1;
    }
}
