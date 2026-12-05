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

int main(int argc, char **argv)
{
    unsigned iters = argc > 1 ? (unsigned)strtoul(argv[1], NULL, 10) : 200000u;
    if (argc > 2) rs = (uint32_t)strtoul(argv[2], NULL, 10) | 1u;
    arena_init(&A_IN);
    arena_init(&A_OUT);
    arena_init(&A_OUT2);
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "192.168.10.2");
    mgr_core_init();
    for (g_iter = 0; g_iter < iters; g_iter++) {
        f_head();
        f_urldecode();
        f_path();
        f_json();
        f_manifest();
        f_access();
        f_gdi();
        f_ipbin();
    }
    printf("%s: fuzz %u iterations x 8 targets, %d broken promise(s)\n", fails ? "FAILED" : "OK", iters, fails);
    return fails ? 1 : 0;
}
