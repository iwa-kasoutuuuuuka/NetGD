/* A small fuzzer for what netgd-mgr parses from the network (host build): the request head, percent-decoding,
   query parameters, the SD path normaliser + guard, the JSON reader, the image manifest, the access check, and what
   the game titles read from the card (a .gdi's text, an IP.BIN sector).
   Every input (and every small output buffer) ends exactly at an unreadable page, so that an over-read or an
   overflow of one byte faults at once; the results are also checked against the rules they promise.

       build/test_fuzz [iterations] [seed]          exit code 0 = no fault, no broken promise */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <sys/mman.h>
#include <unistd.h>
#endif
#include "mgr.h"
#include "mgr_plat.h"
#include "manifest.h"
#include "mgr_title.h"
#include "mgr_thread.h"
#include "host.h"
#include "crc32.h"

static int fails;
#define CHECK(c) do { if (!(c)) { fails++; if (fails < 20) printf("FAIL %s:%d: %s (iteration %u)\n", __FILE__, __LINE__, #c, g_iter); } } while (0)
static unsigned g_iter;

/* ------------------------------------------------------------------ guard pages */

#define ARENA (64u * 1024u)
typedef struct { uint8_t *base; } arena_t;

static void arena_init(arena_t *a)
{
#ifdef _WIN32
    DWORD old;
    a->base = (uint8_t *)VirtualAlloc(NULL, ARENA + 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!a->base || !VirtualProtect(a->base + ARENA, 4096, PAGE_NOACCESS, &old)) { printf("no guard page\n"); exit(2); }
#else
    a->base = (uint8_t *)mmap(NULL, ARENA + 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (a->base == MAP_FAILED || mprotect(a->base + ARENA, 4096, PROT_NONE)) { printf("no guard page\n"); exit(2); }
#endif
}

/* n bytes that end at the guard page */
static void *edge(arena_t *a, size_t n) { return a->base + ARENA - n; }

static arena_t A_IN, A_OUT, A_OUT2;

/* ------------------------------------------------------------------ random */

static uint32_t rs = 1;
static uint32_t rnd(void) { rs ^= rs << 13; rs ^= rs >> 17; rs ^= rs << 5; return rs; }
static uint32_t rn(uint32_t n) { return n ? rnd() % n : 0; }

static const char *const dict[] = {
    "/", "//", "..", ".", "%", "%2", "%2F", "%00", "%2e%2e", "+", " ", "\\", ":", "*", "?", "\"", "<", ">", "|", "~", "~1",
    "NETGD.BIT", "NETGD.OGF", "GDEMU.INI", "GDEMU.CFG", "01", "02", "~NGTMP.$$$", "NETGD~1.BIT", "netgd.bit", ".GDI",
    "\r\n", "\r", "\n", "\r\n\r\n", "HTTP/1.1", "GET ", "PUT ", "POST ", "DELETE ", "OPTIONS ", "Content-Length: ",
    "Transfer-Encoding: chunked", "Host: ", "Origin: ", "Sec-Fetch-Site: cross-site", "X-CRC32: ", "If-Match: ",
    "4294967296", "18446744073709551616", "-1", "0", "99999999999999999999999", "http://", "https://", "localhost",
    "127.0.0.1", "[::1]", "192.168.10.2", "evil.example", ":80", ":", "null", "&", "=", "path=", "offset=", "size=",
    "{", "}", "[", "]", ",", "\\u0000", "\\u00e9", "\\ud800", "\\n", "\\", "true", "false", "\"from\"", "\"to\"",
    "\"path\"", "\"manifest\"", "\"sources\"", "\"mode\"", "pc:/pc/", "http", "1e999", "\x80", "\xff", "\x01", "\x7f",
    "NETGD-MANIFEST 1\n", "image ", "type gdi\n", "type cdi\n", "type cue\n", "descriptor ", "file ", "end\n", "DEADBEEF ",
};
#define NDICT (sizeof dict / sizeof dict[0])

/* mutate s (len *n, capacity cap) in place */
static void mutate(char *s, size_t *n, size_t cap)
{
    int k = 1 + (int)rn(4);
    while (k--) {
        size_t pos = rn((uint32_t)*n + 1);
        switch (rn(7)) {
        case 0:                                         /* flip a byte */
            if (*n) s[rn((uint32_t)*n)] = (char)rnd();
            break;
        case 1:                                         /* insert a dictionary word */
        case 2: {
            const char *w = dict[rn(NDICT)];
            size_t l = strlen(w);
            if (*n + l > cap) break;
            memmove(s + pos + l, s + pos, *n - pos);
            memcpy(s + pos, w, l);
            *n += l;
            break;
        }
        case 3: {                                       /* delete a run */
            size_t l = rn(8) + 1;
            if (pos + l > *n) break;
            memmove(s + pos, s + pos + l, *n - pos - l);
            *n -= l;
            break;
        }
        case 4: {                                       /* repeat a byte many times */
            size_t l = rn(300) + 1;
            char c = *n ? s[rn((uint32_t)*n)] : 'a';
            if (*n + l > cap) break;
            memmove(s + pos + l, s + pos, *n - pos);
            memset(s + pos, c, l);
            *n += l;
            break;
        }
        case 5:                                         /* truncate */
            *n = pos;
            break;
        default:                                        /* insert a random byte */
            if (*n + 1 > cap) break;
            memmove(s + pos + 1, s + pos, *n - pos);
            s[pos] = (char)rnd();
            *n += 1;
            break;
        }
    }
}

static size_t seeded(char *work, size_t cap, const char *const *seeds, size_t nseeds)
{
    const char *s = seeds[rn((uint32_t)nseeds)];
    size_t n = strlen(s);
    memcpy(work, s, n);
    mutate(work, &n, cap);
    return n;
}

static size_t cstr_len(const char *s, size_t n)         /* the C string inside n bytes */
{
    const char *z = memchr(s, 0, n);
    return z ? (size_t)(z - s) : n;
}

/* ------------------------------------------------------------------ targets */

static char work[8192];

static void f_head(void)
{
    static const char *const seeds[] = {
        "GET /api/info HTTP/1.1\r\nHost: 192.168.10.2\r\n\r\n",
        "PUT /api/sd/file?path=%2F03%2Fa.bin&offset=0&size=10 HTTP/1.1\r\nHost: 192.168.10.2:80\r\nContent-Length: 10\r\nX-CRC32: 0123ABCD\r\nX-File-CRC32: 0123abcd\r\n\r\n",
        "POST /api/sd/rename HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 30\r\nOrigin: http://localhost:8000\r\nSec-Fetch-Site: cross-site\r\n\r\n",
        "DELETE /api/vmu/a1/file/SAVE%20ONE HTTP/1.1\r\nIf-Match: \"0011aabb\"\r\nTransfer-Encoding: identity\r\n\r\n",
        "OPTIONS /a/b/c/d/e/f/g/h HTTP/1.0\r\n\r\n",
    };
    size_t n = seeded(work, 4096, seeds, sizeof seeds / sizeof seeds[0]);
    char *h;
    mgr_req_t *rq = (mgr_req_t *)malloc(sizeof *rq);
    mgr_resp_t rsp;
    int st;
    n = cstr_len(work, n);                              /* the server never hands a NUL inside the head on */
    h = (char *)edge(&A_IN, n + 1);
    memcpy(h, work, n);
    h[n] = 0;
    memset(rq, 0xA5, sizeof *rq);
    st = mgr_parse_head(h, rq);
    if (st == 0) {
        char v[40];
        uint64_t u;
        CHECK(strlen(rq->method) < sizeof rq->method && strlen(rq->path) < sizeof rq->path && strlen(rq->query) < sizeof rq->query);
        CHECK(rq->nseg >= 0 && rq->nseg <= MGR_MAX_SEG && rq->clen <= 0xFFFFFFFFull);
        for (int i = 0; i < rq->nseg; i++) CHECK(strlen(rq->seg[i]) < sizeof rq->seg[0]);
        CHECK(strlen(rq->host) < sizeof rq->host && strlen(rq->origin) < sizeof rq->origin && strlen(rq->xcrc) < sizeof rq->xcrc);
        rq_query(rq, "path", (char *)edge(&A_OUT, 16), 16);
        rq_query(rq, "path", v, sizeof v);
        rq_query_u64(rq, "offset", &u);
        rq_flag(rq, "overwrite");
        rq->peer[0] = 0;
        rs_init(&rsp);
        if (mgr_access_check(rq, &rsp) == 0 && rsp.cors[0]) {
            /* what is echoed in a response header is a plain local origin */
            CHECK(!strpbrk(rsp.cors, "\r\n ") && (!strncmp(rsp.cors, "http://", 7) || !strncmp(rsp.cors, "https://", 8)));
        }
        rs_free(&rsp);
    } else {
        CHECK(st >= 400 && st < 500);
    }
    free(rq);
}

static void f_urldecode(void)
{
    static const char *const seeds[] = { "%2F03%2Fa%20b.bin", "a+b%41%zz", "%", "%4", "plain" };
    size_t n = seeded(work, 600, seeds, 5), on = rn(40) + 1;
    char *in = (char *)edge(&A_IN, n ? n : 1), *out = (char *)edge(&A_OUT, on);
    memcpy(in, work, n);
    if (url_decode(in, n, out, on) == 0) {
        CHECK(strlen(out) < on && strlen(out) <= n);
    }
}

static int comp_bad(const char *s, size_t l)
{
    if (!l || l > MGR_MAX_NAME) return 1;
    if ((l == 1 && s[0] == '.') || (l == 2 && s[0] == '.' && s[1] == '.')) return 1;
    if (s[0] == ' ' || s[l - 1] == ' ' || s[l - 1] == '.') return 1;
    for (size_t i = 0; i < l; i++)
        if ((unsigned char)s[i] < 0x20 || (unsigned char)s[i] > 0x7E || strchr("\\:*?\"<>|/", s[i])) return 1;
    return 0;
}

static int ieq(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        char x = *a, y = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return *a == *b;
}

static void f_path(void)
{
    static const char *const seeds[] = {
        "/", "/03/track01.bin", "/NETGD.BIT", "/netgd.ogf", "/01/x", "/GDEMU.INI", "/02", "/games/05/disc.gdi",
        "/a/~NGTMP.$$$", "//03//", "/Sonic Adventure/disc.gdi", "/SONICA~1/disc.gdi", "/NETGD.BIT/", "/01.", "/01 ",
    };
    size_t n = seeded(work, 700, seeds, sizeof seeds / sizeof seeds[0]), on = rn(3) ? 320 : rn(320) + 1;
    char *in, *out = (char *)edge(&A_OUT, on), *out2 = (char *)edge(&A_OUT2, 320);
    const char *why = NULL, *reason = NULL;
    n = cstr_len(work, n);
    in = (char *)edge(&A_IN, n + 1);
    memcpy(in, work, n);
    in[n] = 0;
    if (mgr_path_norm(in, out, on, &why) != 0) return;
    {
        size_t l = strlen(out);
        const char *p = out;
        char fat[330], par[330];
        CHECK(l < on && l <= MGR_MAX_PATH && out[0] == '/');
        CHECK(l == 1 || out[l - 1] != '/');
        if (l > 1) {
            while (*p) {                                /* every component obeys spec 8 */
                const char *s;
                CHECK(*p == '/');
                s = ++p;
                while (*p && *p != '/') p++;
                CHECK(!comp_bad(s, (size_t)(p - s)));
            }
        }
        CHECK(mgr_path_norm(out, out2, 320, &why) == 0 && !strcmp(out, out2));      /* idempotent */
        mgr_path_fat(out, fat, sizeof fat);
        CHECK(!strncmp(fat, "0:/", 3));
        mgr_path_parent(out, par, sizeof par);
        mgr_path_is_tmp(out);
        /* the guard: nothing under these names, in any spelling the normaliser lets through, may be changed */
        mgr_guard_set("/02", "default_cfg", "/Sonic Adventure");
        {
            int w = mgr_guard_check(out, GUARD_WRITE, &reason), r = mgr_guard_check(out, GUARD_REMOVE, &reason);
            const char *c1 = out + 1;
            size_t l1 = strcspn(c1, "/");
            char first[330];
            memcpy(first, c1, l1);
            first[l1] = 0;
            if (l == 1) CHECK(w == GUARD_PROTECTED && r == GUARD_PROTECTED);
            if (ieq(first, "01") || ieq(first, "02") || ieq(first, "Sonic Adventure")) CHECK(w == GUARD_PROTECTED && r == GUARD_PROTECTED);
            if (ieq(out, "/NETGD.BIT") || ieq(out, "/NETGD.OGF")) CHECK(w == GUARD_PROTECTED && r == GUARD_PROTECTED);
            if (ieq(out, "/GDEMU.INI") || ieq(out, "/GDEMU.CFG")) CHECK(w == GUARD_READONLY && r == GUARD_READONLY);
            if (ieq(first, "SONICA~1") || ieq(first, "NETGD~1.BIT")) CHECK(w == GUARD_PROTECTED && r == GUARD_PROTECTED);
        }
        mgr_guard_set(NULL, NULL, NULL);
    }
}

static int strs_cb(void *ctx, int i, const char *s) { (void)ctx; (void)i; return strlen(s) > 600; }

static void f_json(void)
{
    static const char *const seeds[] = {
        "{\"from\": \"/03/a\", \"to\": \"/03/b\", \"overwrite\": true, \"force\": false}",
        "{\"path\":\"/03\",\"crc32\":\"0123ABCD\"}",
        "{\"manifest\":\"NETGD-MANIFEST 1\\nimage 03\\n\",\"mode\":\"resume\",\"sources\":[\"http\",\"pc:/pc/x\"],\"allow_fragmented\":false}",
        "{\"a\":{\"b\":[1,2,{\"c\":null}]},\"abort\":1,\"exit\":0,\"s\":\"\\u0041\\n\"}",
        "{}",
    };
    static const char *const keys[] = { "from", "to", "path", "manifest", "mode", "sources", "overwrite", "s", "a" };
    size_t n = seeded(work, 2000, seeds, 5), on = rn(64) + 1, al = 0;
    char *in = (char *)edge(&A_IN, n ? n : 1), *out = (char *)edge(&A_OUT, on), *alloc = NULL;
    const char *key = keys[rn(9)];
    int v = 0, r;
    memcpy(in, work, n);                                /* NOT NUL-terminated: the reader gets a length */
    jr_valid_object(in, n);
    r = jr_str(in, n, key, out, on);
    if (r == 1) CHECK(strlen(out) < on);
    jr_bool(in, n, key, &v);
    jr_strs(in, n, key, strs_cb, NULL);
    r = jr_str_alloc(in, n, key, &alloc, &al);
    if (r == 1) {
        CHECK(alloc && alloc[al] == 0 && !memchr(alloc, 0, al));    /* \u0000 is refused: no hidden tail */
        free(alloc);
    }
}

static void f_manifest(void)
{
    static const char *const seeds[] = {
        "NETGD-MANIFEST 1\nimage 03\ntype gdi\ndescriptor disc.gdi\nfile 100 0123ABCD disc.gdi\nfile 4096 DEADBEEF track01.bin\nend\n",
        "NETGD-MANIFEST 1\nimage games/My Game\ntype cdi\ndescriptor GAME.cdi\nfile 4294967294 00000000 GAME.cdi\nend\n",
    };
    static ng_manifest_t m;
    size_t n = seeded(work, 6000, seeds, 2);
    char *in = (char *)edge(&A_IN, n ? n : 1), why[96];
    memcpy(in, work, n);
    if (ng_manifest_parse(in, n, &m, why, sizeof why) == 0) {
        char ngp[16], fin[16], folder[340], norm[340];
        const char *w = NULL;
        CHECK(m.nfiles >= 1 && m.nfiles <= NG_MAX_FILES && m.descriptor >= 0 && m.descriptor < m.nfiles);
        ng_manifest_ngp_name(&m, ngp, fin);
        CHECK(strlen(ngp) < sizeof ngp && strlen(fin) < sizeof fin);
        /* the image folder and every file name stay inside the card's tree as the path rules see it */
        snprintf(folder, sizeof folder, "/%s", m.image);
        CHECK(mgr_path_norm(folder, norm, sizeof norm, &w) == 0 && !strcmp(folder, norm));
        for (int i = 0; i < m.nfiles; i++) CHECK(!comp_bad(m.files[i].name, strlen(m.files[i].name)));
    }
}

static void f_access(void)
{
    static const char *const hosts[] = { "192.168.10.2", "192.168.10.2:80", "localhost:8080", "evil.example", "", "[::1]:80", "1.2.3.4.5", "999.1.1.1" };
    static const char *const origins[] = { "http://localhost:3000", "http://127.0.0.1", "https://evil.example", "null", "http://192.168.10.2", "http://[::1]:5173", "" };
    mgr_req_t *rq = (mgr_req_t *)calloc(1, sizeof *rq);
    mgr_resp_t rsp;
    size_t n;
    int r;
    n = seeded(work, sizeof rq->host - 1, hosts, 8);
    n = cstr_len(work, n);
    memcpy(rq->host, work, n);
    n = seeded(work, sizeof rq->origin - 1, origins, 7);
    n = cstr_len(work, n);
    memcpy(rq->origin, work, n);
    rq->has_origin = (int)rn(2);
    if (!rn(4)) strcpy(rq->fetch_site, rn(2) ? "cross-site" : "same-origin");
    rs_init(&rsp);
    r = mgr_access_check(rq, &rsp);
    if (r == 0) {
        /* an accepted Host is an IPv4 literal or localhost (never a name an attacker's DNS can point at the DC) */
        if (rq->host[0]) {
            char hn[64];
            size_t hl = strcspn(rq->host, ":");
            memcpy(hn, rq->host, hl);
            hn[hl] = 0;
            CHECK((hl >= 7 && strspn(hn, "0123456789.") == hl) || ieq(hn, "localhost"));
        }
        if (rq->has_origin) CHECK(rsp.cors[0] && !strpbrk(rsp.cors, "\r\n ,;"));
        else CHECK(!rsp.cors[0] && strcmp(rq->fetch_site, "cross-site"));
    } else {
        CHECK(rsp.status == 403 && !rsp.cors[0]);
    }
    rs_free(&rsp);
    free(rq);
}

/* the card is not trusted either: a .gdi's text and the IP.BIN sector (mgr_title.c) */
static void f_gdi(void)
{
    static const char *const seeds[] = {
        "3\r\n1 0 4 2352 track01.bin 0\r\n2 600 0 2352 track02.raw 0\r\n3 45000 4 2352 track03.bin 0\r\n",
        "5\n1 0 4 2352 a 0\n2 756 0 2352 b 0\n3 1056 0 2352 c 0\n4 1356 0 2352 d 0\n5 45000 4 2048 \"e f.iso\" 0\n",
        "\xEF\xBB\xBF" "2\n1 0 4 2048 \"x\n",
        "REM HIGH-DENSITY AREA\r\nFILE \"e f.bin\" BINARY\r\n  TRACK 03 MODE1/2352\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:03:00\r\n",
    };
    size_t n = seeded(work, 3000, seeds, 4), fn = rn(64) + 1;
    char *in = (char *)edge(&A_IN, n ? n : 1), *out = (char *)edge(&A_OUT, fn);
    unsigned ss = 0;
    uint32_t off = 0;
    memcpy(in, work, n);
    if (mgr_gdi_boot_track(in, n, out, fn, &ss)) {
        CHECK(ss == 2048 || ss == 2352);
        CHECK(strlen(out) < fn && out[0]);
    }
    /* the same bytes as a cue (LOG R222) */
    if (mgr_cue_boot_track(in, n, out, fn, &ss, &off)) {
        CHECK(ss == 2048 || ss == 2352);
        CHECK(strlen(out) < fn && out[0]);
    }
}

static void f_ipbin(void)
{
    static mgr_title_t t;
    size_t n = rn(2400) + 1, at = rn(4) * 8;
    uint8_t *in = (uint8_t *)edge(&A_IN, n);
    for (size_t i = 0; i < n; i++) in[i] = (uint8_t)rn(256);
    if (at + 16 <= n && rn(2)) memcpy(in + at, "SEGA SEGAKATANA ", 16);
    memset(&t, 0, sizeof t);
    if (mgr_ipbin_parse(in, n, &t)) {
        const char *f[] = { t.ip_title, t.product, t.version, t.date, t.region };
        for (unsigned k = 0; k < 5; k++)
            for (const char *c = f[k]; *c; c++) CHECK(*c >= 0x20 && *c <= 0x7E);
        CHECK(strlen(t.ip_title) <= 128 && strlen(t.product) <= 10 && strlen(t.region) <= 8);
    }
}

/* ------------------------------------------------------------------ the range upload on a card (LOG R233)

   A model-based fuzz of PUT /api/sd/file (the R231 one-run path with its RAM buffer and the FIL path) against the host
   card, mixed with what may come between two ranges: a range that does not continue the upload, a wrong X-CRC32, a
   new upload, DELETE of the tmp / the folder, a folder rename, an image job emptying the folder, the session's end.
   The model knows the one upload the DC holds: every answer is checked against it (have, offset_mismatch, complete),
   a completed file is read back and compared, and every PUT_CHECK steps the session is ended (FatFs flushed) and the
   card is given to tools/netgd-recv/test/fatcheck.py (NETGD_FUZZ_PY = the Python command; skipped when unset):
   no structural error, FAT copies equal, no lost clusters, FSInfo right. */

#define PUT_IMG   "build/test_fuzz.img"
#define PUT_CHECK 400
static int put_on;
static unsigned put_ops, put_done, put_checks;
static struct { int active; char path[64]; uint32_t size, have, seed; } um;
static int st_last;
static char body_last[2048];

static uint8_t gen(uint32_t seed, uint32_t i) { return (uint8_t)((i * 2654435761u + seed) >> 13 ^ i >> 9); }

static int pcall(const char *method, const char *target, const uint8_t *body, uint32_t blen, const char *xcrc,
                 const char *xfile, uint8_t **bin, uint32_t *binlen)
{
    static char h[1024];
    mgr_req_t *rq = (mgr_req_t *)calloc(1, sizeof *rq);
    mgr_resp_t rs;
    snprintf(h, sizeof h, "%s %s HTTP/1.1\r\nContent-Length: %u\r\n%s%s%s%s%s%s", method, target, (unsigned)blen,
             xcrc ? "X-CRC32: " : "", xcrc ? xcrc : "", xcrc ? "\r\n" : "",
             xfile ? "X-File-CRC32: " : "", xfile ? xfile : "", xfile ? "\r\n" : "");
    if (mgr_parse_head(h, rq)) { free(rq); return -1; }
    /* the body ends at a guard page (small ones) or is its own allocation */
    if (blen <= ARENA - 16) { rq->body = (uint8_t *)edge(&A_OUT2, blen + 1); }
    else rq->body = (uint8_t *)malloc(blen + 1);
    memcpy(rq->body, body ? body : (const uint8_t *)"", blen);
    rq->body[blen] = 0;
    rq->blen = blen;
    rs_init(&rs);
    mgr_route(rq, &rs);
    rs_finish(&rs);
    st_last = rs.status;
    snprintf(body_last, sizeof body_last, "%s", rs.body.p ? rs.body.p : "");
    if (bin) { *bin = rs.bin; *binlen = rs.binlen; rs.bin = NULL; }
    rs_free(&rs);
    if (blen > ARENA - 16) free(rq->body);
    free(rq);
    return st_last;
}

static long long jnum(const char *key)
{
    char k[40];
    const char *p;
    snprintf(k, sizeof k, "\"%s\":", key);
    p = strstr(body_last, k);
    return p ? strtoll(p + strlen(k), NULL, 10) : -1;
}

static int jhas(const char *s) { return strstr(body_last, s) != NULL; }

static void put_fail(const char *what)
{
    fails++;
    if (fails < 20) printf("FAIL put model: %s (step %u, status %d, path %s size %u have %u): %.300s\n", what, put_ops,
                           st_last, um.path, (unsigned)um.size, (unsigned)um.have, body_last);
}

/* send [off, off + n) of the model upload's data (generated) */
static int put_range(const char *path, uint32_t size, uint32_t seed, uint32_t off, uint32_t n, int contig, int badcrc,
                     int xfile_bad)
{
    static uint8_t *b;
    char t[256], c[16], xf[16];
    uint32_t fc = 0;
    if (!b) b = (uint8_t *)malloc(1u << 20);
    for (uint32_t i = 0; i < n; i++) b[i] = gen(seed, off + i);
    snprintf(c, sizeof c, "%08X", (unsigned)(ng_crc32(0, b, n) ^ (badcrc ? 1u : 0u)));
    if (off + n == size) {
        /* the whole file's CRC (generated in pieces) */
        static uint8_t piece[65536];
        for (uint32_t o = 0; o < size; o += sizeof piece) {
            uint32_t k = size - o < sizeof piece ? size - o : (uint32_t)sizeof piece;
            for (uint32_t i = 0; i < k; i++) piece[i] = gen(seed, o + i);
            fc = ng_crc32(fc, piece, k);
        }
        snprintf(xf, sizeof xf, "%08X", (unsigned)(fc ^ (xfile_bad ? 1u : 0u)));
    }
    snprintf(t, sizeof t, "/api/sd/file?path=%s&offset=%u&size=%u&overwrite=1%s", path, (unsigned)off, (unsigned)size,
             contig ? "&contig=1" : "");
    return pcall("PUT", t, b, n, c, off + n == size ? xf : NULL, NULL, NULL);
}

static void read_back(const char *path, uint32_t size, uint32_t seed)
{
    char t[256];
    uint32_t off = 0;
    while (off < size) {
        uint8_t *bin = NULL;
        uint32_t bl = 0;
        snprintf(t, sizeof t, "/api/sd/file?path=%s&offset=%u&length=1048576", path, (unsigned)off);
        if (pcall("GET", t, NULL, 0, NULL, NULL, &bin, &bl) != 200 || !bin || !bl) { put_fail("read back"); free(bin); return; }
        for (uint32_t i = 0; i < bl; i++)
            if (bin[i] != gen(seed, off + i)) { put_fail("read back: wrong byte"); free(bin); return; }
        off += bl;
        free(bin);
    }
    put_done++;
}

static void fat_check(void)
{
    const char *py = getenv("NETGD_FUZZ_PY");
    char cmd[600];
    pcall("POST", "/api/session/end", NULL, 0, NULL, NULL, NULL, NULL);
    um.active = 0;
    put_checks++;
    if (!py || !*py) return;
    snprintf(cmd, sizeof cmd, "%s -c \"import sys; sys.path.insert(0, '../netgd-recv/test'); import fatcheck; "
             "f = fatcheck.Fat32('%s'); fi = f.fsinfo_free(); "
             "bad = f.errors or f.fat_mismatch() or f.lost_clusters() or (fi not in (None, 0xFFFFFFFF) and fi != f.free_clusters()); "
             "print('fatcheck', f.errors[:3], f.fat_mismatch(), f.lost_clusters(), fi, f.free_clusters()) if bad else None; "
             "sys.exit(1 if bad else 0)\"", py, PUT_IMG);
    if (system(cmd) != 0) put_fail("FAT check of the card");
}

static void f_put(void)
{
    static const char *const paths[] = { "/F/a.bin", "/F/b%20b.bin", "/G/c.bin", "/F/d.bin" };
    static const uint32_t M = 1u << 20, K = 128u * 1024u;
    uint32_t op = rn(100);
    put_ops++;
    if (op >= 90) {                                 /* a new upload over the held one (it is dropped) */
        um.active = 0;
        op = 0;
    }
    if (op < 55) {                                  /* the next range of the model upload (a new one if none) */
        uint32_t n, rs_[6] = { 16384, 16384, 512, 70001, 131072 + 5, 1u << 20 };
        int contig = (int)rn(2);
        if (!um.active) {
            static const uint32_t sizes[] = { 1u << 20, (1u << 20) - 1, (1u << 20) + 1, (1u << 20) + 128u * 1024u, 3000, 0 };
            uint32_t k = rn(8);
            snprintf(um.path, sizeof um.path, "%s", paths[rn(4)]);
            um.size = k < 5 ? sizes[k] : (k == 5 ? rn(3 * M) + 1 : (k == 6 ? M + rn(4) * K + rn(3) * 512 + rn(2) : rn(300000) + 1));
            um.seed = rnd();
            um.have = 0;
        }
        n = rn(3) ? rs_[rn(6)] : rn(70000) + 1;
        if (n > um.size - um.have) n = um.size - um.have;
        if (!n && um.size) n = 1;
        int xbad = um.have + n == um.size && !rn(10);
        put_range(um.path, um.size, um.seed, um.have, n, um.have == 0 && contig, 0, xbad);
        if (st_last == 507) { um.active = 0; pcall("DELETE", "/api/sd/file?path=/F&recursive=1", NULL, 0, NULL, NULL, NULL, NULL); return; }
        if (um.have + n == um.size) {
            if (xbad) {
                if (st_last != 422 || !jhas("file_crc_mismatch")) put_fail("a wrong X-File-CRC32 must be refused");
                um.active = 0;
            } else {
                if (st_last != 200 && st_last != 201) { put_fail("last range"); um.active = 0; return; }
                if (!jhas("\"complete\":true")) put_fail("complete");
                um.active = 0;
                if (rn(4) == 0 || um.size >= M) read_back(um.path, um.size, um.seed);
            }
        } else {
            if (st_last != 200 || jnum("have") != (long long)(um.have + n)) {
                put_fail("range");
                um.active = 0;
                return;
            }
            um.active = 1;
            um.have += n;
        }
    } else if (op < 63) {                           /* a range that does not continue it: nothing changes */
        uint32_t off = um.active ? (um.have ? um.have - 1 - rn(um.have) % (um.have) : 1) : rn(1000) + 1;
        if (off == um.have) off++;
        if (!um.active) { snprintf(um.path, sizeof um.path, "/F/zz.bin"); um.size = M + 5; um.seed = 1; um.have = 0; }
        if (off + 1 > um.size) off = um.size - 1;
        if (off == 0) return;
        put_range(um.path, um.size, um.seed, off, 1, 0, 0, 0);
        if (st_last != 409 || !jhas("offset_mismatch") || jnum("have") != (long long)(um.active ? um.have : 0))
            put_fail("offset_mismatch / have");
    } else if (op < 68) {                           /* a wrong X-CRC32: refused, nothing changes */
        if (!um.active) return;
        uint32_t n = um.size - um.have > 1000 ? 1000 : um.size - um.have;
        put_range(um.path, um.size, um.seed, um.have, n, 0, 1, 0);
        if (st_last != 422 || !jhas("crc_mismatch")) put_fail("wrong X-CRC32");
    } else if (op < 72) {                           /* DELETE of the tmp */
        pcall("DELETE", rn(2) ? "/api/sd/file?path=/F/~NGTMP.$$$" : "/api/sd/file?path=/G/~NGTMP.$$$", NULL, 0, NULL, NULL, NULL, NULL);
        if (st_last == 200 && um.active && strstr(body_last, um.path[1] == 'F' ? "/F/" : "/G/")) um.active = 0;
    } else if (op < 75) {                           /* DELETE of a folder, then made again */
        const char *f = rn(2) ? "F" : "G";
        char t[96];
        snprintf(t, sizeof t, "/api/sd/file?path=/%s&recursive=1", f);
        pcall("DELETE", t, NULL, 0, NULL, NULL, NULL, NULL);
        if (um.active && um.path[1] == f[0]) um.active = 0;
        snprintf(t, sizeof t, "/api/sd/mkdir?path=/%s", f);
        pcall("POST", t, NULL, 0, NULL, NULL, NULL, NULL);
    } else if (op < 78) {                           /* rename the folder away and back */
        static const char *const r1 = "{\"from\":\"/F\",\"to\":\"/H\"}", *const r2 = "{\"from\":\"/H\",\"to\":\"/F\"}";
        pcall("POST", "/api/sd/rename", (const uint8_t *)r1, (uint32_t)strlen(r1), NULL, NULL, NULL, NULL);
        if (st_last == 200 && um.active && um.path[1] == 'F') um.active = 0;
        pcall("POST", "/api/sd/rename", (const uint8_t *)r2, (uint32_t)strlen(r2), NULL, NULL, NULL, NULL);
    } else if (op < 80) {                           /* an image job that empties /G */
        static const char *const mf = "{\"manifest\":\"NETGD-MANIFEST 1\\nimage G\\ntype cdi\\ndescriptor disc.cdi\\nfile 4 B63CFBCD disc.cdi\\nend\\n\",\"mode\":\"overwrite\"}";
        char t[96];
        pcall("POST", "/api/sd/image", (const uint8_t *)mf, (uint32_t)strlen(mf), NULL, NULL, NULL, NULL);
        /* any upload may go: the job remounts the card first when a folder was deleted (mgr_sd_remount_if_needed) */
        um.active = 0;
        const char *j = strstr(body_last, "\"job\":\"");
        if (j) {
            char id[40] = "";
            sscanf(j + 7, "%39[^\"]", id);
            snprintf(t, sizeof t, "/api/jobs/%s", id);
            pcall("DELETE", t, NULL, 0, NULL, NULL, NULL, NULL);
        }
        pcall("DELETE", "/api/sd/file?path=/G&recursive=1", NULL, 0, NULL, NULL, NULL, NULL);
        if (um.active && um.path[1] == 'G') um.active = 0;
        pcall("POST", "/api/sd/mkdir?path=/G", NULL, 0, NULL, NULL, NULL, NULL);
    } else if (op < 82) {                           /* the session ends (and is armed again) */
        pcall("POST", "/api/session/end", NULL, 0, NULL, NULL, NULL, NULL);
        um.active = 0;
        pcall("POST", "/api/session/arm", NULL, 0, NULL, NULL, NULL, NULL);
    } else if (op < 90) {
        pcall("GET", rn(2) ? "/api/sd/ls?path=/F&all=1" : "/api/sd/statfs", NULL, 0, NULL, NULL, NULL, NULL);
        if (st_last != 200) put_fail("ls / statfs");
    }
    if (put_ops % PUT_CHECK == 0) {
        fat_check();
        pcall("POST", "/api/session/arm", NULL, 0, NULL, NULL, NULL, NULL);
        pcall("POST", "/api/sd/mkdir?path=/F", NULL, 0, NULL, NULL, NULL, NULL);
        pcall("POST", "/api/sd/mkdir?path=/G", NULL, 0, NULL, NULL, NULL, NULL);
    }
}

static void put_init(void)
{
    remove(PUT_IMG);
    if (host_mkimage(PUT_IMG, 40, 512) || host_open_card(PUT_IMG)) { printf("no card image\n"); exit(2); }
    host_quiet = 1;
    put_on = 1;
}

int main(int argc, char **argv)
{
    unsigned iters = argc > 1 ? (unsigned)strtoul(argv[1], NULL, 10) : 200000u;
    if (argc > 2) rs = (uint32_t)strtoul(argv[2], NULL, 10) | 1u;
    arena_init(&A_IN);
    arena_init(&A_OUT);
    arena_init(&A_OUT2);
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "192.168.10.2");
    put_init();
    mgr_core_init();
    mgr_thread(mgr_worker_main, NULL, 1024 * 1024);
    pcall("POST", "/api/sd/mkdir?path=/F", NULL, 0, NULL, NULL, NULL, NULL);
    pcall("POST", "/api/sd/mkdir?path=/G", NULL, 0, NULL, NULL, NULL, NULL);
    for (g_iter = 0; g_iter < iters; g_iter++) {
        f_head();
        f_urldecode();
        f_path();
        f_json();
        f_manifest();
        f_access();
        f_gdi();
        f_ipbin();
        if (put_on && g_iter % 25 == 0) f_put();
    }
    if (put_on) fat_check();
    printf("%s: fuzz %u iterations x 8 targets + %u upload steps (%u files read back, %u card checks), %d broken promise(s)\n",
           fails ? "FAILED" : "OK", iters, put_ops, put_done, put_checks, fails);
    return fails ? 1 : 0;
}
