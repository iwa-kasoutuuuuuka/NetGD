/* C unit tests of netgd-mgr (host build): paths, guard, JSON, request parsing, and the routes called directly
   (no sockets) against a FAT32 image with netgd-recv's NetGD b4 model.  Exit code 0 = all passed. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_title.h"
#include "mgr_thread.h"
#include "host.h"
#include "simdisk.h"
#include "crc32.h"
#include "ff.h"
#include "vmucore.h"

static int fails, checks;
#define CHECK(c) do { checks++; if (!(c)) { fails++; printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); } } while (0)

/* ------------------------------------------------------------------ paths + guard */

static void t_paths(void)
{
    char o[300];
    const char *why;
    CHECK(mgr_path_norm("/", o, sizeof o, &why) == 0 && !strcmp(o, "/"));
    CHECK(mgr_path_norm("//a//b/", o, sizeof o, &why) == 0 && !strcmp(o, "/a/b"));
    CHECK(mgr_path_norm("a/b", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/a/../b", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/a/./b", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/a./b", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/ a", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/a*", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/a\\b", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/caf\xc3\xa9", o, sizeof o, &why) != 0);
    CHECK(mgr_path_norm("/Game (Track 1).bin", o, sizeof o, &why) == 0);
    {
        char longp[300];
        memset(longp, 'a', sizeof longp);
        longp[0] = '/';
        longp[128] = 0;                                 /* one component of 127 */
        CHECK(mgr_path_norm(longp, o, sizeof o, &why) == 0);
        longp[128] = 'a';
        longp[129] = 0;                                 /* 128 */
        CHECK(mgr_path_norm(longp, o, sizeof o, &why) != 0);
        for (int i = 1; i < 260; i++) longp[i] = (i % 100) ? 'b' : '/';
        longp[260] = 0;
        CHECK(mgr_path_norm(longp, o, sizeof o, &why) != 0);   /* > 240 */
    }
    CHECK(mgr_path_is_tmp("/x/~ngtmp.$$$"));
    CHECK(!mgr_path_is_tmp("/x/a"));
    CHECK(mgr_path_parent("/a/b", o, sizeof o) == 0 && !strcmp(o, "/a"));
    CHECK(mgr_path_parent("/a", o, sizeof o) == 0 && !strcmp(o, "/"));
    CHECK(mgr_path_parent("/", o, sizeof o) != 0);
    CHECK(mgr_path_under("/01/x", "/01") && mgr_path_under("/01", "/01") && !mgr_path_under("/010", "/01"));
    CHECK(mgr_path_under("/A/b", "/a"));
    mgr_path_fat("/a/b", o, sizeof o);
    CHECK(!strcmp(o, "0:/a/b"));
}

static void t_guard(void)
{
    const char *r;
    mgr_guard_set("/02", "default_cfg", "/02");
    CHECK(mgr_guard_check("/", GUARD_REMOVE, &r) == GUARD_PROTECTED && !strcmp(r, "root"));
    CHECK(mgr_guard_check("/", GUARD_WRITE, &r) == GUARD_PROTECTED);
    CHECK(mgr_guard_check("/NETGD.BIT", GUARD_WRITE, &r) == GUARD_PROTECTED && !strcmp(r, "system_file"));
    CHECK(mgr_guard_check("/netgd.ogf", GUARD_REMOVE, &r) == GUARD_PROTECTED);
    CHECK(mgr_guard_check("/01", GUARD_REMOVE, &r) == GUARD_PROTECTED && !strcmp(r, "menu"));
    CHECK(mgr_guard_check("/01/new.txt", GUARD_WRITE, &r) == GUARD_PROTECTED && !strcmp(r, "menu"));
    CHECK(mgr_guard_check("/02/disc.gdi", GUARD_WRITE, &r) == GUARD_PROTECTED && !strcmp(r, "mounted"));
    CHECK(mgr_guard_check("/03", GUARD_REMOVE, &r) == GUARD_OK);
    CHECK(mgr_guard_check("/03/x", GUARD_WRITE, &r) == GUARD_OK);
    CHECK(mgr_guard_check("/GDEMU.INI", GUARD_WRITE, &r) == GUARD_READONLY);
    CHECK(mgr_guard_check("/gdemu.cfg", GUARD_REMOVE, &r) == GUARD_READONLY);
    CHECK(mgr_guard_check("/sub/GDEMU.INI", GUARD_WRITE, &r) == GUARD_OK);
    mgr_guard_set("/games/05", "default_cfg", NULL);
    CHECK(mgr_guard_check("/games", GUARD_REMOVE, &r) == GUARD_PROTECTED && !strcmp(r, "ancestor"));
    CHECK(mgr_guard_check("/games", GUARD_WRITE, &r) == GUARD_OK);
    CHECK(mgr_guard_check("/games/06", GUARD_REMOVE, &r) == GUARD_OK);
    CHECK(mgr_guard_flag("/03") == NULL);
    /* 8.3 aliases: FatFs would resolve them to a long-named (maybe protected) entry, so no change goes through one */
    CHECK(mgr_guard_check("/SONICA~1", GUARD_REMOVE, &r) == GUARD_PROTECTED && !strcmp(r, "alias"));
    CHECK(mgr_guard_check("/games/MYGAME~2.GDI", GUARD_WRITE, &r) == GUARD_PROTECTED);
    CHECK(mgr_guard_check("/netgd~1.bit", GUARD_WRITE, &r) == GUARD_PROTECTED);
    CHECK(mgr_guard_check("/LONGNA~A/x", GUARD_WRITE, &r) == GUARD_PROTECTED);         /* FatFs numbers them in hex */
    CHECK(mgr_guard_check("/03/~NGTMP.$$$", GUARD_REMOVE, &r) == GUARD_OK);             /* the upload's own leftover */
    CHECK(mgr_guard_check("/03/a~b.txt", GUARD_WRITE, &r) == GUARD_PROTECTED);
    CHECK(mgr_guard_check("/03/Game ~ Disc 1.gdi", GUARD_WRITE, &r) == GUARD_OK);       /* not an 8.3 shape */
    CHECK(mgr_guard_check("/03/track~.bin", GUARD_WRITE, &r) == GUARD_OK);
    CHECK(mgr_guard_check("/03/verylongname~1.bin", GUARD_WRITE, &r) == GUARD_OK);
    CHECK(mgr_guard_flag("/GDEMU.INI") && !strcmp(mgr_guard_flag("/GDEMU.INI"), "readonly"));
    mgr_guard_set(NULL, NULL, NULL);
}

/* ------------------------------------------------------------------ JSON + request parsing */

static int strs_cb(void *ctx, int i, const char *s) { char *o = (char *)ctx; if (i == 1) strcpy(o, s); return 0; }

static void t_json(void)
{
    mgr_buf_t b;
    jw_t j;
    char s[64];
    int v = -1;
    const char *in = "{\"a\": \"x\\ny\\u0041\", \"n\": {\"deep\": [1, 2, {\"k\": null}]}, \"t\": true, \"l\": [\"p\", \"q\"]}";
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    jw_str(&j, "s", "a\"b\\c\n");
    jw_arr(&j, "arr");
    jw_int(&j, NULL, -5);
    jw_bool(&j, NULL, 1);
    jw_null(&j, NULL);
    jw_end(&j);
    jw_hex(&j, "h", 0xABCDEF);
    jw_finish(&j);
    CHECK(!strcmp(b.p, "{\"s\":\"a\\\"b\\\\c\\n\",\"arr\":[-5,true,null],\"h\":\"00ABCDEF\"}"));
    CHECK(jr_valid_object(b.p, b.len));
    buf_free(&b);
    CHECK(jr_valid_object(in, strlen(in)));
    CHECK(!jr_valid_object("{\"a\":}", 6));
    CHECK(!jr_valid_object("[1]", 3));
    CHECK(jr_str(in, strlen(in), "a", s, sizeof s) == 1 && !strcmp(s, "x\nyA"));
    CHECK(jr_str(in, strlen(in), "zz", s, sizeof s) == 0);
    CHECK(jr_str(in, strlen(in), "a", s, 3) == -1);
    CHECK(jr_bool(in, strlen(in), "t", &v) == 1 && v == 1);
    CHECK(jr_strs(in, strlen(in), "l", strs_cb, s) == 2 && !strcmp(s, "q"));
    CHECK(jr_str(in, strlen(in), "deep", s, sizeof s) == 0);       /* only top-level members */
    {
        /* "\u0000" would end the C string early: "/03\u0000/../01" must not become "/03" */
        const char *nul = "{\"path\":\"/03\\u0000/x\"}";
        CHECK(jr_str(nul, strlen(nul), "path", s, sizeof s) == -1);
    }
}

static void t_head(void)
{
    char h[512];
    mgr_req_t rq;
    char v[64];
    uint64_t u;
    strcpy(h, "PUT /api/sd/file?path=%2Fa%20b%2Fc.bin&offset=0&size=12 HTTP/1.1\r\nHost: x\r\ncontent-length: 12\r\nX-CRC32: 0a1b2c3d\r\n");
    CHECK(mgr_parse_head(h, &rq) == 0);
    CHECK(!strcmp(rq.method, "PUT") && rq.nseg == 3 && !strcmp(rq.seg[2], "file"));
    CHECK(rq.has_len && rq.clen == 12 && rq.has_xcrc && !strcmp(rq.xcrc, "0a1b2c3d"));
    CHECK(rq_query(&rq, "path", v, sizeof v) == 1 && !strcmp(v, "/a b/c.bin"));
    CHECK(rq_query_u64(&rq, "size", &u) == 1 && u == 12);
    CHECK(rq_query(&rq, "nope", v, sizeof v) == 0);
    strcpy(h, "GET /api/sd/ls?path=%zz HTTP/1.1\r\n");
    CHECK(mgr_parse_head(h, &rq) == 0 && rq_query(&rq, "path", v, sizeof v) == -1);
    strcpy(h, "GET /api/x HTTP/1.1\r\nContent-Length: 12a\r\n");
    CHECK(mgr_parse_head(h, &rq) == 400);
    strcpy(h, "GARBAGE\r\n");
    CHECK(mgr_parse_head(h, &rq) != 0);
}

/* spec 3.1 "who may ask": Host, Origin, the owning client */
static int access_of(const char *host, const char *origin, const char *site, const char *peer, char *cors, size_t cn)
{
    mgr_req_t rq;
    mgr_resp_t rs;
    int r;
    memset(&rq, 0, sizeof rq);
    snprintf(rq.host, sizeof rq.host, "%s", host ? host : "");
    if (origin) { rq.has_origin = 1; snprintf(rq.origin, sizeof rq.origin, "%s", origin); }
    snprintf(rq.fetch_site, sizeof rq.fetch_site, "%s", site ? site : "");
    snprintf(rq.peer, sizeof rq.peer, "%s", peer ? peer : "");
    rs_init(&rs);
    r = mgr_access_check(&rq, &rs);
    if (cors) snprintf(cors, cn, "%s", rs.cors);
    if (r) { CHECK(rs.status == 403); CHECK(!rs.cors[0]); }
    rs_free(&rs);
    return r;
}

static void t_access(void)
{
    char c[128];
    char h[256];
    mgr_req_t rq;
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "192.168.10.2");
    mgr_access_reset();
    /* the PC tools: Host = the IP, no Origin */
    CHECK(access_of("192.168.10.2", NULL, NULL, NULL, c, sizeof c) == 0 && !c[0]);
    CHECK(access_of("192.168.10.2:80", NULL, NULL, NULL, NULL, 0) == 0);
    CHECK(access_of("", NULL, NULL, NULL, NULL, 0) == 0);                       /* HTTP/1.0 */
    CHECK(access_of("localhost:8080", NULL, NULL, NULL, NULL, 0) == 0);
    /* DNS rebinding: the page's own host name */
    CHECK(access_of("evil.example", NULL, NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2.evil.example", NULL, NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2:80:80", NULL, NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2:x", NULL, NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10", NULL, NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.256", NULL, NULL, NULL, NULL, 0) != 0);
    /* CSRF: a page of another site (the browser names it), also when the header is cut or strange */
    CHECK(access_of("192.168.10.2", "https://evil.example", "cross-site", NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", "null", NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", "", NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", "http://localhost.evil.example", NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", "http://localhost:80@evil.example", NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", "http://localhost\r\nX: y", NULL, NULL, NULL, 0) != 0);
    CHECK(access_of("192.168.10.2", NULL, "cross-site", NULL, NULL, 0) != 0);   /* <img src=...>, a link */
    CHECK(access_of("192.168.10.2", NULL, "same-origin", NULL, NULL, 0) == 0);
    CHECK(access_of("192.168.10.2", NULL, "none", NULL, NULL, 0) == 0);         /* typed into the address bar */
    /* a local page (a GUI on the PC, the DC's own page): accepted, and only it gets the CORS header */
    CHECK(access_of("192.168.10.2", "http://localhost:5173", "cross-site", NULL, c, sizeof c) == 0 && !strcmp(c, "http://localhost:5173"));
    CHECK(access_of("192.168.10.2", "http://127.0.0.1", NULL, NULL, c, sizeof c) == 0 && !strcmp(c, "http://127.0.0.1"));
    CHECK(access_of("192.168.10.2", "http://[::1]:8000", NULL, NULL, NULL, 0) == 0);
    CHECK(access_of("192.168.10.2:80", "http://192.168.10.2", NULL, NULL, NULL, 0) == 0);
    /* the first client address owns the server */
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.1", NULL, 0) == 0);
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.1", NULL, 0) == 0);
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.77", NULL, 0) != 0);
    mgr_access_owner(c, sizeof c);
    CHECK(!strcmp(c, "192.168.10.1"));
    /* a refused request never becomes the owner */
    mgr_access_reset();
    CHECK(access_of("evil.example", NULL, NULL, "192.168.10.77", NULL, 0) != 0);
    mgr_access_owner(c, sizeof c);
    CHECK(!c[0]);
    mgr_access_reset();
    /* the owner is released on the DC only: X held for 2 s (not a tap, not a button that was never up) */
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.1", NULL, 0) == 0);
    host_buttons = MGR_BTN_X;                                               /* down from the start: never counts */
    for (int i = 0; i < 125; i++) { mgr_ui_pad(); mgr_sleep_ms(20); }
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.77", NULL, 0) != 0);
    host_buttons = 0;
    for (int i = 0; i < 15; i++) { mgr_ui_pad(); mgr_sleep_ms(20); }        /* seen released */
    host_buttons = MGR_BTN_X;
    for (int i = 0; i < 40; i++) { mgr_ui_pad(); mgr_sleep_ms(20); }        /* 0.8 s: a tap */
    host_buttons = 0;
    for (int i = 0; i < 5; i++) { mgr_ui_pad(); mgr_sleep_ms(20); }
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.77", NULL, 0) != 0);
    host_buttons = MGR_BTN_X | MGR_BTN_A;
    for (int i = 0; i < 110; i++) { mgr_ui_pad(); mgr_sleep_ms(20); }       /* 2.2 s */
    host_buttons = 0;
    mgr_ui_pad();
    mgr_access_owner(c, sizeof c);
    CHECK(!c[0]);
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.77", NULL, 0) == 0);
    CHECK(access_of("192.168.10.2", NULL, NULL, "192.168.10.1", NULL, 0) != 0);
    mgr_ui_render();
    CHECK(strstr(host_screen[2], "192.168.10.77") && strstr(host_screen[13], "hold X"));
    mgr_access_reset();
    /* the headers as the parser hands them over */
    strcpy(h, "POST /api/sd/mkdir?path=/x HTTP/1.1\r\nHOST:  192.168.10.2:80 \r\norigin: https://evil.example\r\nSec-Fetch-Site: cross-site\r\n");
    CHECK(mgr_parse_head(h, &rq) == 0 && !strcmp(rq.host, "192.168.10.2:80") && rq.has_origin &&
          !strcmp(rq.origin, "https://evil.example") && !strcmp(rq.fetch_site, "cross-site"));
    snprintf(h, sizeof h, "GET / HTTP/1.1\r\nOrigin: http://%0150d\r\n", 1);                 /* too long to keep */
    CHECK(mgr_parse_head(h, &rq) == 0 && rq.has_origin && !rq.origin[0]);
    snprintf(h, sizeof h, "GET / HTTP/1.1\r\nHost: %0100d\r\n", 1);
    CHECK(mgr_parse_head(h, &rq) == 400);
}

/* ------------------------------------------------------------------ routes on a card image */

typedef struct { int status; char body[8192]; uint32_t binlen; } res_t;

static res_t R;

static int call(const char *method, const char *target, const void *body, uint32_t blen, const char *xcrc)
{
    char h[1024];
    mgr_req_t rq;
    mgr_resp_t rs;
    snprintf(h, sizeof h, "%s %s HTTP/1.1\r\nContent-Length: %u\r\n%s%s%s", method, target, (unsigned)blen,
             xcrc ? "X-CRC32: " : "", xcrc ? xcrc : "", xcrc ? "\r\n" : "");
    if (mgr_parse_head(h, &rq)) return -1;
    rq.body = (uint8_t *)malloc(blen + 1);
    memcpy(rq.body, body ? body : "", blen);
    rq.body[blen] = 0;
    rq.blen = blen;
    rs_init(&rs);
    mgr_route(&rq, &rs);
    rs_finish(&rs);
    R.status = rs.status;
    R.binlen = rs.bin ? rs.binlen : 0;
    if (rs.bin) { memcpy(R.body, rs.bin, rs.binlen < sizeof R.body ? rs.binlen : sizeof R.body - 1); R.body[rs.binlen < sizeof R.body ? rs.binlen : 0] = 0; }
    else snprintf(R.body, sizeof R.body, "%s", rs.body.p ? rs.body.p : "");
    rs_free(&rs);
    free(rq.body);
    return R.status;
}

static int put(const char *target, const char *data)
{
    char c[16];
    snprintf(c, sizeof c, "%08X", (unsigned)ng_crc32(0, data, strlen(data)));
    return call("PUT", target, data, (uint32_t)strlen(data), c);
}

static int has(const char *s) { return strstr(R.body, s) != NULL; }

static void wait_approval(const char *id)
{
    char t[64];
    snprintf(t, sizeof t, "/api/approvals/%s", id);
    for (int i = 0; i < 200; i++) {
        call("GET", t, NULL, 0, NULL);
        if (!has("\"state\":\"waiting\"") && !has("\"state\":\"approved\"")) return;
        mgr_sleep_ms(10);
    }
}

/* ------------------------------------------------------------------ game titles (mgr_title.c) */

static int put_bin(const char *path, const void *data, uint32_t n, int overwrite)
{
    char t[300], c[16];
    snprintf(t, sizeof t, "/api/sd/file?path=%s&offset=0&size=%u%s", path, (unsigned)n, overwrite ? "&overwrite=1" : "");
    snprintf(c, sizeof c, "%08X", (unsigned)ng_crc32(0, data, n));
    return call("PUT", t, data, n, c);
}

static void ipbin(uint8_t *p, const char *product, const char *title)
{
    memset(p, ' ', 256);
    memcpy(p, "SEGA SEGAKATANA SEGA ENTERPRISES", 32);
    memcpy(p + 0x30, "JUE", 3);
    memcpy(p + 0x40, product, strlen(product));
    memcpy(p + 0x4A, "V1.005", 6);
    memcpy(p + 0x50, "19990909", 8);
    memcpy(p + 0x80, title, strlen(title));
}

static void w32(uint8_t *p, uint32_t v) { p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24); }

/* a DiscJuggler v3.5 CDI as mkdcdisc lays out a selfboot disc: session 1 one audio track (2352), session 2 one data
   track (Mode 2, 2336 stored bytes: IP.BIN after the 8-byte subheader).  Returns the length. */
static uint32_t mk_cdi(uint8_t *f, const uint8_t *ip)
{
    uint32_t pos = 0, desc;
    static const uint32_t rmode[2] = { 2, 1 }, ssz[2] = { 2352, 2336 }, ctrl[2] = { 0, 4 };
    memset(f, 0, 2 * 2352 + 2 * 2336 + 1024);
    pos = 2 * 2352;
    memcpy(f + pos + 8, ip, 256);
    pos += 2 * 2336;
    desc = pos;
    f[pos++] = 2;                               /* sessions */
    for (int s = 0; s < 2; s++) {
        uint8_t *td;
        f[pos + 1] = 1;                         /* one track */
        pos += 7;
        f[pos + 24] = 4;                        /* name length */
        memcpy(f + pos + 25, "x.ab", 4);
        pos += 25 + 4 + 31;
        td = f + pos;
        w32(td + 2, 0);                         /* pregap */
        w32(td + 6, 2);                         /* sectors */
        w32(td + 16, s);                        /* mode */
        w32(td + 32, s ? 6000 : 0);
        w32(td + 36, 2);                        /* total length */
        w32(td + 56, rmode[s]);
        w32(td + 60, ctrl[s]);
        (void)ssz;
        pos += 188;
    }
    w32(f + pos, 0x80000006u);
    w32(f + pos + 4, pos + 8 - desc);
    return pos + 8;
}

static void t_titles(void)
{
    static uint8_t sec[2352], cdi[16384];
    uint8_t ip[256];
    uint32_t n;
    const char *gdi = "3\r\n1 0 4 2352 track01.raw 0\r\n2 600 0 2352 track02.raw 0\r\n3 45000 4 2048 \"track 03.iso\" 0\r\n";
    CHECK(call("POST", "/api/sd/mkdir?path=/70", NULL, 0, NULL) == 201);
    CHECK(put_bin("/70/disc.gdi", gdi, (uint32_t)strlen(gdi), 0) == 201);
    memset(sec, 0, sizeof sec);
    ipbin(sec, "HDR-0001", "SONIC ADVENTURE");
    CHECK(put_bin("/70/track%2003.iso", sec, 2048, 0) == 201);
    CHECK(put_bin("/70/name.txt", "Other name\n", 11, 0) == 201);
    CHECK(call("GET", "/api/sd/title?path=/70", NULL, 0, NULL) == 200 && has("\"title\":\"SONIC ADVENTURE\"") &&
          has("\"source\":\"ip.bin\"") && has("\"product\":\"HDR-0001\"") && has("\"region\":\"JUE\"") &&
          has("\"version\":\"V1.005\"") && has("\"date\":\"19990909\"") && has("\"kind\":\"gdi\"") &&
          has("\"image\":\"disc.gdi\"") && has("\"name_txt\":\"Other name\""));

    /* CDI: the first data track of the last session; a raw-sector GDI track (2352: the data at 16) */
    CHECK(call("POST", "/api/sd/mkdir?path=/71", NULL, 0, NULL) == 201);
    ipbin(ip, "T-0000", "NETGD MANAGER");
    n = mk_cdi(cdi, ip);
    CHECK(put_bin("/71/netgd-mgr.cdi", cdi, n, 0) == 201);
    CHECK(call("GET", "/api/sd/title?path=/71", NULL, 0, NULL) == 200 && has("\"title\":\"NETGD MANAGER\"") &&
          has("\"kind\":\"cdi\"") && has("\"product\":\"T-0000\""));

    /* name.txt only; nothing at all; broken images: no title, never an error */
    CHECK(call("POST", "/api/sd/mkdir?path=/72", NULL, 0, NULL) == 201);
    CHECK(put_bin("/72/NAME.TXT", "\xEF\xBB\xBFMy  Game\r\nline 2", 20, 0) == 201);
    CHECK(call("GET", "/api/sd/title?path=/72", NULL, 0, NULL) == 200 && has("\"title\":\"My Game\"") &&
          has("\"source\":\"name.txt\"") && has("\"ipbin\":null") && has("\"kind\":null"));
    CHECK(call("POST", "/api/sd/mkdir?path=/73", NULL, 0, NULL) == 201);
    CHECK(call("GET", "/api/sd/title?path=/73", NULL, 0, NULL) == 200 && has("\"title\":null") && has("\"source\":null"));
    {
        const char *bad = "3\n3 45000 4 2048 ../../NETGD.BIT 0\n";
        CHECK(put_bin("/73/bad.gdi", bad, (uint32_t)strlen(bad), 0) == 201);
        CHECK(call("GET", "/api/sd/title?path=/73", NULL, 0, NULL) == 200 && has("\"title\":null") && has("\"kind\":\"gdi\""));
        CHECK(call("POST", "/api/sd/mkdir?path=/74", NULL, 0, NULL) == 201);
        memset(cdi + n - 8, 0xFF, 8);           /* a CDI with a broken trailer */
        CHECK(put_bin("/74/x.cdi", cdi, n, 0) == 201);
        CHECK(call("GET", "/api/sd/title?path=/74", NULL, 0, NULL) == 200 && has("\"title\":null") && has("\"kind\":\"cdi\""));
        w32(cdi + n - 8, 0x80000006u);          /* the descriptor offset beyond the file */
        w32(cdi + n - 4, n + 100);
        CHECK(put_bin("/74/x.cdi", cdi, n, 1) == 200);
        CHECK(call("GET", "/api/sd/title?path=/74", NULL, 0, NULL) == 200 && has("\"title\":null"));
        w32(cdi + n - 4, 300);                  /* inside the file but not a descriptor */
        CHECK(put_bin("/74/x.cdi", cdi, n, 1) == 200);
        CHECK(call("GET", "/api/sd/title?path=/74", NULL, 0, NULL) == 200 && has("\"title\":null"));
    }
    {
        /* a .gdi longer than the 8 KiB looked at: the line cut at 8192 is not used (its name would be another file) */
        static char big[8300];
        size_t l = 0;
        CHECK(call("POST", "/api/sd/mkdir?path=/75", NULL, 0, NULL) == 201);
        l += (size_t)snprintf(big + l, sizeof big - l, "3%c", 10);
        while (l < 8192 - 22) big[l++] = ' ';      /* the track line starts at 8171 */
        big[l++] = 10;
        l += (size_t)snprintf(big + l, sizeof big - l, "3 45000 4 2048 track03.iso 0%c", 10);   /* cut after "track0" */
        CHECK(put_bin("/75/disc.gdi", big, (uint32_t)l, 0) == 201);
        CHECK(put_bin("/75/track0", sec, 2048, 0) == 201);
        CHECK(call("GET", "/api/sd/title?path=/75", NULL, 0, NULL) == 200 && has("\"title\":null") && has("\"kind\":\"gdi\""));
        CHECK(call("DELETE", "/api/sd/file?path=/75&recursive=1", NULL, 0, NULL) == 200);
    }
    {
        /* a Redump cue/bin set (LOG R222): IP.BIN in the first data track after "REM HIGH-DENSITY AREA", at its
           INDEX 01 (here one sector into its file), raw 2352 (the 16-byte header first) */
        static uint8_t bin[2 * 2352];
        static const char *cue =
            "REM SINGLE-DENSITY AREA\r\nFILE \"G (Track 1).bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n"
            "FILE \"G (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n"
            "rem high-density area\r\nfile \"G (Track 3).bin\" binary\r\n  track 03 mode1/2352\r\n    index 00 00:00:00\r\n"
            "    index 01 00:00:01\r\n";
        const char *cd = "FILE \"a.bin\" BINARY\n TRACK 01 MODE1/2352\n  INDEX 01 00:00:00\n";      /* a CD's cue */
        const char *au = "REM HIGH-DENSITY AREA\nFILE a.bin BINARY\n TRACK 03 AUDIO\n  INDEX 01 00:00:00\n";
        const char *bad = "REM HIGH-DENSITY AREA\nFILE a.bin BINARY\n TRACK 03 MODE1/2352\n  INDEX 01 00:61:00\n";
        char fn[64];
        unsigned ss = 0;
        uint32_t off = 0;
        CHECK(mgr_cue_boot_track(cue, strlen(cue), fn, sizeof fn, &ss, &off) == 1 && !strcmp(fn, "G (Track 3).bin") &&
              ss == 2352 && off == 2352);
        CHECK(mgr_cue_boot_track(cue, strlen(cue), fn, 15, &ss, &off) == 0);             /* the name does not fit */
        CHECK(mgr_cue_boot_track(cue, strlen(cue) - 22, fn, sizeof fn, &ss, &off) == 0); /* cut before INDEX 01 */
        CHECK(mgr_cue_boot_track(cd, strlen(cd), fn, sizeof fn, &ss, &off) == 0);
        CHECK(mgr_cue_boot_track(au, strlen(au), fn, sizeof fn, &ss, &off) == 0);
        CHECK(mgr_cue_boot_track(bad, strlen(bad), fn, sizeof fn, &ss, &off) == 0);
        CHECK(call("POST", "/api/sd/mkdir?path=/76", NULL, 0, NULL) == 201);
        CHECK(put_bin("/76/G.cue", cue, (uint32_t)strlen(cue), 0) == 201);
        CHECK(call("GET", "/api/sd/title?path=/76", NULL, 0, NULL) == 200 && has("\"title\":null") && has("\"kind\":\"cue\""));
        memset(bin, 0, sizeof bin);
        ipbin(bin + 2352 + 16, "T-1234N", "CUE GAME");
        CHECK(put_bin("/76/G%20(Track%203).bin", bin, sizeof bin, 0) == 201);
        CHECK(call("GET", "/api/sd/title?path=/76", NULL, 0, NULL) == 200 && has("\"title\":\"CUE GAME\"") &&
              has("\"kind\":\"cue\"") && has("\"image\":\"G.cue\""));
        CHECK(call("DELETE", "/api/sd/file?path=/76&recursive=1", NULL, 0, NULL) == 200);
    }
    CHECK(call("GET", "/api/sd/title?path=/70/disc.gdi", NULL, 0, NULL) == 409);
    CHECK(call("GET", "/api/sd/title?path=/79", NULL, 0, NULL) == 404);

    /* ls titles=1: a title (or null) for every folder, none for files; cached, but a changed folder is read again */
    CHECK(call("GET", "/api/sd/ls?path=/&titles=1", NULL, 0, NULL) == 200 && has("\"title\":\"SONIC ADVENTURE\"") &&
          has("\"title\":\"NETGD MANAGER\"") && has("\"title\":\"My Game\"") && has("\"title\":null"));
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && !has("\"title\""));
    CHECK(put_bin("/72/NAME.TXT", "Renamed\n", 8, 1) == 200);
    CHECK(call("GET", "/api/sd/ls?path=/&titles=1", NULL, 0, NULL) == 200 && has("\"title\":\"Renamed\"") && !has("My Game"));
    CHECK(call("DELETE", "/api/sd/file?path=/72&recursive=1", NULL, 0, NULL) == 200);
    CHECK(call("DELETE", "/api/sd/file?path=/73&recursive=1", NULL, 0, NULL) == 200);
    CHECK(call("DELETE", "/api/sd/file?path=/74&recursive=1", NULL, 0, NULL) == 200);
}

/* a file written straight with FatFs (a card reader, as far as netgd-mgr knows) */
static int fat_put(const char *fat, const char *text)
{
    FIL fp;
    UINT w = 0;
    FRESULT r;
    lock_sd();
    r = f_open(&fp, fat, FA_CREATE_ALWAYS | FA_WRITE);
    if (r == FR_OK) {
        r = f_write(&fp, text, (UINT)strlen(text), &w);
        if (f_close(&fp) != FR_OK) r = FR_DISK_ERR;
    }
    unlock_sd();
    return r == FR_OK ? 0 : -1;
}

static volatile unsigned appr_denied;
static void appr_exec(unsigned ext, int *status, char **result, char **error) { (void)ext; *status = 200; *result = NULL; *error = NULL; }
static void appr_deny(unsigned ext) { appr_denied = ext; }

/* the id of the approval the last answer (a 202) asked for */
static const char *appr_id(void)
{
    static char id[16];
    const char *p = strstr(R.body, "\"approval\":\"");
    size_t k = 0;
    id[0] = 0;
    if (!p) return id;
    for (p += 12; p[k] && p[k] != '"' && k + 1 < sizeof id; k++) id[k] = p[k];
    id[k] = 0;
    return id;
}

/* POST /api/sd/selftag (spec 9.3): the only way the API makes NETGD-MGR.TAG.  Comes last in t_routes: /70 is a GDI
   game, /71 holds netgd-mgr.cdi (IP.BIN title "NETGD MANAGER"). */
static void t_selftag(void)
{
    char t[300], id[16];
    int ok = 1;
    g_mgr.mode = MODE_DCLOAD;
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    lock_sd();
    CHECK(f_mkdir("0:/01") == FR_OK);           /* the menu folder (the API cannot make it) */
    unlock_sd();
    /* under dcload the tag is made too (the folder is guarded once netgd-mgr runs from the card) */
    CHECK(call("POST", "/api/sd/mkdir?path=/78", NULL, 0, NULL) == 201);
    {
        static uint8_t cdi[16384];
        uint8_t ip[256];
        uint32_t n;
        ipbin(ip, "T-0000", "NETGD MANAGER");
        n = mk_cdi(cdi, ip);
        CHECK(put_bin("/78/netgd-mgr.cdi", cdi, n, 0) == 201);
        CHECK(put_bin("/78/name.txt", "netgd-mgr\n", 10, 0) == 201);
        CHECK(put_bin("/78/NETGD.MF", "x", 1, 0) == 201);
        CHECK(call("POST", "/api/sd/selftag?path=/78", NULL, 0, NULL) == 202 && has("\"op\":\"sd.selftag\"") && has("Protect /78"));
        snprintf(id, sizeof id, "%s", appr_id());
        mgr_ui_render();
        CHECK(strstr(host_screen[7], "APPROVAL NEEDED (") && strstr(host_screen[8], "Protect /78") &&
              strstr(host_screen[9], "NETGD-MGR.TAG") && strstr(host_screen[10], "A: approve"));
        mgr_approval_answer(1);
        wait_approval(id);
        CHECK(has("\"state\":\"done\"") && has("\"status\":201") && has("\"tagged\":true") && has("\"guarded\":false"));
        CHECK(call("GET", "/api/sd/stat?path=/78/NETGD-MGR.TAG", NULL, 0, NULL) == 200 && has("\"size\":0"));
        CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"self_folders\":[]"));
        /* a .cdi that is not netgd-mgr; a second .cdi */
        CHECK(call("POST", "/api/sd/mkdir?path=/79", NULL, 0, NULL) == 201);
        ipbin(ip, "T-1234", "SOME GAME");
        n = mk_cdi(cdi, ip);
        CHECK(put_bin("/79/game.cdi", cdi, n, 0) == 201);
        CHECK(call("POST", "/api/sd/selftag?path=/79", NULL, 0, NULL) == 409 && has("\"not_mgr\"") && has("\"why\":\"title\"") &&
              has("\"title\":\"SOME GAME\""));
        CHECK(put_bin("/71/second.cdi", cdi, n, 0) == 201);
        CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 409 && has("\"why\":\"no_cdi\""));
        CHECK(call("DELETE", "/api/sd/file?path=/71/second.cdi", NULL, 0, NULL) == 200);
    }

    g_mgr.mode = MODE_STANDALONE;
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"/78\"") && has("\"self_overflow\":false"));
    CHECK(call("DELETE", "/api/sd/file?path=/78/netgd-mgr.cdi", NULL, 0, NULL) == 403 && has("\"reason\":\"self\""));

    /* what it refuses before it asks */
    CHECK(call("POST", "/api/sd/selftag", NULL, 0, NULL) == 400);
    CHECK(call("POST", "/api/sd/selftag?path=/", NULL, 0, NULL) == 400 && has("bad_path"));
    CHECK(call("POST", "/api/sd/selftag?path=/71/sub", NULL, 0, NULL) == 400 && has("bad_path"));
    CHECK(call("POST", "/api/sd/selftag?path=/nope", NULL, 0, NULL) == 404);
    CHECK(call("POST", "/api/sd/selftag?path=/x.txt", NULL, 0, NULL) == 409 && has("not_a_dir"));
    CHECK(call("POST", "/api/sd/selftag?path=/01", NULL, 0, NULL) == 403 && has("\"reason\":\"menu\""));
    CHECK(call("POST", "/api/sd/selftag?path=/01&remove=1", NULL, 0, NULL) == 403 && has("\"reason\":\"menu\""));
    CHECK(call("POST", "/api/sd/selftag?path=/70", NULL, 0, NULL) == 409 && has("\"not_mgr\"") && has("\"why\":\"extra\""));
    CHECK(call("POST", "/api/sd/selftag?path=/79", NULL, 0, NULL) == 409 && has("\"why\":\"title\""));
    CHECK(call("POST", "/api/sd/mkdir?path=/71/sub", NULL, 0, NULL) == 201);
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 409 && has("\"why\":\"extra\"") && has("\"name\":\"sub\""));
    CHECK(call("DELETE", "/api/sd/file?path=/71/sub", NULL, 0, NULL) == 200);
    CHECK(put("/api/sd/file?path=/71/NETGD.CKP&offset=0&size=1", "z") == 201);
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 409 && has("\"why\":\"unfinished\""));
    CHECK(call("DELETE", "/api/sd/file?path=/71/NETGD.CKP", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"waiting\":null"));       /* none of them asked */

    /* B: no tag.  "allow all this boot" does not skip the question.  A: the tag, and G5 at once */
    g_mgr.allow_all = 1;
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 202 && has("\"pending\":\"approval\""));
    g_mgr.allow_all = 0;
    snprintf(id, sizeof id, "%s", appr_id());
    mgr_approval_answer(0);
    wait_approval(id);
    CHECK(has("\"state\":\"denied\""));
    CHECK(call("GET", "/api/sd/stat?path=/71/NETGD-MGR.TAG", NULL, 0, NULL) == 404);
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 202);
    snprintf(id, sizeof id, "%s", appr_id());
    /* the folder changes while the question is up: the A tags nothing (the checks run again) */
    CHECK(put("/api/sd/file?path=/71/extra.bin&offset=0&size=1", "z") == 201);
    mgr_approval_answer(1);
    wait_approval(id);
    CHECK(has("\"state\":\"done\"") && has("\"status\":409") && has("not_mgr"));
    CHECK(call("GET", "/api/sd/stat?path=/71/NETGD-MGR.TAG", NULL, 0, NULL) == 404);
    CHECK(call("DELETE", "/api/sd/file?path=/71/extra.bin", NULL, 0, NULL) == 200);
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 202);
    snprintf(id, sizeof id, "%s", appr_id());
    mgr_approval_answer(1);
    wait_approval(id);
    CHECK(has("\"state\":\"done\"") && has("\"status\":201") && has("\"guarded\":true"));
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"/71\"") && has("\"/78\""));
    CHECK(call("DELETE", "/api/sd/file?path=/71&recursive=1", NULL, 0, NULL) == 403 && has("\"reason\":\"self\""));
    CHECK(put("/api/sd/file?path=/71/new&offset=0&size=1", "z") == 403);
    CHECK(call("POST", "/api/sd/selftag?path=/71", NULL, 0, NULL) == 200 && has("\"changed\":false") && has("\"tagged\":true"));
    /* the other ways to a tag stay shut */
    CHECK(put("/api/sd/file?path=/79/NETGD-MGR.TAG&offset=0&size=0", "") == 403 && has("\"reason\":\"tag\""));

    /* remove=1: the A again; the folder is an ordinary one afterwards */
    CHECK(call("POST", "/api/sd/selftag?path=/79&remove=1", NULL, 0, NULL) == 200 && has("\"changed\":false"));
    CHECK(call("POST", "/api/sd/selftag?path=/71&remove=1", NULL, 0, NULL) == 202 && has("Unprotect /71"));
    snprintf(id, sizeof id, "%s", appr_id());
    mgr_approval_answer(0);
    wait_approval(id);
    CHECK(call("DELETE", "/api/sd/file?path=/71&recursive=1", NULL, 0, NULL) == 403);
    CHECK(call("POST", "/api/sd/selftag?path=/71&remove=1", NULL, 0, NULL) == 202);
    snprintf(id, sizeof id, "%s", appr_id());
    mgr_approval_answer(1);
    wait_approval(id);
    CHECK(has("\"state\":\"done\"") && has("\"status\":200") && has("\"tagged\":false"));
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && !has("\"/71\"") && has("\"/78\""));
    CHECK(call("DELETE", "/api/sd/file?path=/71&recursive=1", NULL, 0, NULL) == 200);

    /* MGR_SELF_MAX tagged folders already: one more would switch every change off, so it is refused */
    g_mgr.mode = MODE_DCLOAD;
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    ok = 1;
    for (int i = 0; i < MGR_SELF_MAX - 1; i++) {        /* /78 + these = MGR_SELF_MAX */
        snprintf(t, sizeof t, "/api/sd/mkdir?path=/t%02d", i);
        ok &= call("POST", t, NULL, 0, NULL) == 201;
        snprintf(t, sizeof t, "0:/t%02d/NETGD-MGR.TAG", i);
        ok &= fat_put(t, "") == 0;
    }
    CHECK(ok);
    CHECK(call("POST", "/api/sd/mkdir?path=/80", NULL, 0, NULL) == 201);
    {
        static uint8_t cdi[16384];
        uint8_t ip[256];
        ipbin(ip, "T-0000", "NETGD MANAGER");
        CHECK(put_bin("/80/netgd-mgr.cdi", cdi, mk_cdi(cdi, ip), 0) == 201);
    }
    CHECK(call("POST", "/api/sd/selftag?path=/80", NULL, 0, NULL) == 409 && has("\"why\":\"too_many\""));
    CHECK(call("DELETE", "/api/sd/file?path=/t00&recursive=1", NULL, 0, NULL) == 200);
    CHECK(call("POST", "/api/sd/selftag?path=/80", NULL, 0, NULL) == 202);
    snprintf(id, sizeof id, "%s", appr_id());
    mgr_approval_answer(1);
    wait_approval(id);
    CHECK(has("\"status\":201"));
    g_mgr.mode = MODE_STANDALONE;
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"/80\"") && has("\"self_overflow\":false"));
    g_mgr.mode = MODE_DCLOAD;
}

/* HW 2026-12-05: approvals expired with no question seen on the Dreamcast (the second one within a second).  The
   60 s are now counted by the screen frames that show the question, a frame adds at most a second and a clock that
   steps back adds nothing: whatever mgr_ms() does (a start near the 32-bit wrap, a step back, a jump ahead), the
   question stays until it has been on the screen for 60 s.  host_clock_skew moves the clock. */
static int appr_state_is(const char *id, const char *state)
{
    char t[64], want[40];
    snprintf(t, sizeof t, "/api/approvals/%s", id);
    snprintf(want, sizeof want, "\"state\":\"%s\"", state);
    return call("GET", t, NULL, 0, NULL) == 200 && has(want);
}

static void t_appr_clock(void)
{
    mgr_resp_t rs;
    char id[16];
    uint32_t skew0 = host_clock_skew;
    /* the clock 3 s before its 32-bit wrap */
    host_clock_skew = skew0 + (0xFFFFFFFFu - 3000u - mgr_ms());
    rs_init(&rs);
    appr_denied = 0;
    CHECK(mgr_approval_external(&rs, "vmu_delete", "delete TEST on A1", appr_exec, appr_deny, 9) == 0);
    rs_finish(&rs);
    snprintf(R.body, sizeof R.body, "%s", rs.body.p ? rs.body.p : "");
    snprintf(id, sizeof id, "%s", appr_id());
    rs_free(&rs);
    mgr_ui_render();
    CHECK(strstr(host_screen[7], "APPROVAL NEEDED (60 s left)") && strstr(host_screen[8], "delete TEST on A1"));
    /* over the wrap, in frames of 250 ms: 5 s on the screen */
    for (int i = 0; i < 20; i++) { host_clock_skew += 250; mgr_ui_render(); }
    mgr_sleep_ms(150);                                  /* the worker looks every 50 ms */
    CHECK(appr_state_is(id, "waiting") && strstr(host_screen[7], "(55 s left)"));
    /* the clock steps back 10 minutes, then jumps ahead an hour (the old deadline, mgr_ms() - t0 > 60 s, dropped the
       question at once in both cases): still waiting, still on the screen, a second lost at most */
    host_clock_skew -= 600000u;
    mgr_ui_render();
    mgr_sleep_ms(150);
    CHECK(appr_state_is(id, "waiting") && strstr(host_screen[7], "(55 s left)"));
    host_clock_skew += 3600000u;
    mgr_ui_render();
    mgr_sleep_ms(150);
    CHECK(appr_state_is(id, "waiting") && strstr(host_screen[7], "(54 s left)") && strstr(host_screen[8], "delete TEST"));
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"waiting\":\"a"));
    /* a screen that stalls (no frame for 30 s) does not use the time up either */
    host_clock_skew += 30000;
    mgr_sleep_ms(150);
    CHECK(appr_state_is(id, "waiting"));
    mgr_ui_render();
    CHECK(strstr(host_screen[7], "(53 s left)"));
    /* B still answers; the diagnostics say how the DC saw it */
    for (int i = 0; i < 8; i++) { host_clock_skew += 250; mgr_ui_render(); }
    CHECK(appr_state_is(id, "waiting") && has("\"frames\":") && has("\"shown_ms\":9000"));
    /* 51 more seconds of frames: now it expires, and the answer says what happened */
    for (int i = 0; i < 4 * 51 + 2; i++) { host_clock_skew += 250; mgr_ui_render(); }
    for (int i = 0; i < 100 && !appr_denied; i++) mgr_sleep_ms(10);
    CHECK(appr_denied == 9);
    CHECK(appr_state_is(id, "expired") && has("within 60 s (on the screen 60 s in") && has("steps back") && !has("steps back 0"));
    if (fails) printf("%s\n", R.body);
    mgr_ui_render();
    CHECK(!strstr(host_screen[7], "APPROVAL"));
    /* a question the screen never shows (no frame at all) goes after MGR_APPROVAL_CAP_S, not before */
    rs_init(&rs);
    appr_denied = 0;
    CHECK(mgr_approval_external(&rs, "vmu_delete", "delete TEST on A1", appr_exec, appr_deny, 10) == 0);
    rs_finish(&rs);
    snprintf(R.body, sizeof R.body, "%s", rs.body.p ? rs.body.p : "");
    snprintf(id, sizeof id, "%s", appr_id());
    rs_free(&rs);
    for (int i = 0; i < 180; i++) { host_clock_skew += 500; mgr_sleep_ms(100); }      /* 90 s for the worker */
    CHECK(appr_state_is(id, "waiting") && has("\"frames\":0"));
    for (int i = 0; i < 500 && !appr_denied; i++) { host_clock_skew += 500; mgr_sleep_ms(100); }
    if (appr_denied != 10) { appr_state_is(id, "x"); printf("%s\n", R.body); }
    CHECK(appr_denied == 10 && appr_state_is(id, "expired") && has("in 0 frames"));
    host_clock_skew = skew0;
}

/* the text rows: broken at blanks, never wider than the screen */
static void t_wrap(void)
{
    char l[3][MGR_UI_COLS + 1];
    CHECK(MGR_UI_COLS == 50 && 16 + MGR_UI_COLS * 12 <= 640);       /* the BIOS font: 12 pixels a column, from x = 16 */
    CHECK(mgr_ui_wrap("short", l, 2) == 1 && !strcmp(l[0], "short") && !l[1][0]);
    CHECK(mgr_ui_wrap("", l, 2) == 0 && !l[0][0]);
    CHECK(mgr_ui_wrap("Overwrite on VMU a1 file ABCDEFGHIJKL (200 blocks)?", l, 2) == 2 &&
          !strcmp(l[0], "Overwrite on VMU a1 file ABCDEFGHIJKL (200") && !strcmp(l[1], "blocks)?"));
    CHECK(mgr_ui_wrap("12345678901234567890123456789012345678901234567890", l, 2) == 1 && strlen(l[0]) == 50);
    CHECK(mgr_ui_wrap("12345678901234567890123456789012345678901234567890 x", l, 2) == 2 && strlen(l[0]) == 50 && !strcmp(l[1], "x"));
    CHECK(mgr_ui_wrap("1234567890123456789012345678901234567890123456789012345", l, 2) == 2 && strlen(l[0]) == 50 &&
          !strcmp(l[1], "12345"));                      /* no blank: split */
    CHECK(mgr_ui_wrap("Reset the Dreamcast now (NetGD reads the SD card again)", l, 1) == 1 && strlen(l[0]) <= 50 &&
          !strcmp(l[0] + strlen(l[0]) - 2, ".."));      /* the HW 2026-12-05 note: cut with a mark, not silently */
    {
        char big[400];
        memset(big, 'w', sizeof big - 1);
        big[sizeof big - 1] = 0;
        for (int i = 7; i < 390; i += 9) big[i] = ' ';
        CHECK(mgr_ui_wrap(big, l, 3) == 3 && strlen(l[0]) <= 50 && strlen(l[1]) <= 50 && strlen(l[2]) <= 50 &&
              !strcmp(l[2] + strlen(l[2]) - 2, ".."));
    }
    /* the longest prompts the routes make (spec 7.1) fit their two rows whole */
    CHECK(mgr_ui_wrap("Protect /12345678 as netgd-mgr's own folder (NETGD-MGR.TAG)?", l, 2) == 2 && !strstr(l[1], ".."));
    CHECK(mgr_ui_wrap("Write VMU a1 (128 KiB image, 256 blocks change)?", l, 2) == 1);
    CHECK(mgr_ui_wrap("Copy 200 file(s) VMU a1 -> b2?", l, 2) == 1);
    /* a note longer than a row is stored cut */
    mgr_ui_note("ARM failed: %s", "a reason that is much longer than anything the screen row can show at once");
    mgr_ui_render();
    CHECK(strlen(host_screen[5]) <= 50 && strstr(host_screen[5], "ARM failed") && strstr(host_screen[5], ".."));
    CHECK(host_overflow == 0);
}

static void t_routes(const char *img)
{
    char t[256];
    CHECK(host_mkimage(img, 80, 1024) == 0);
    CHECK(host_open_card(img) == 0);
    host_quiet = 1;
    mgr_core_init();
    mgr_thread(mgr_worker_main, NULL, 1024 * 1024);

    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"state\":\"idle\"") && has("\"sd\":null"));
    CHECK(call("GET", "/api/nope", NULL, 0, NULL) == 404);
    CHECK(call("DELETE", "/api/info", NULL, 0, NULL) == 405);
    CHECK(call("GET", "/api/vmu", NULL, 0, NULL) == 200 && has("\"slots\""));
    CHECK(call("GET", "/api/vmu/a1", NULL, 0, NULL) == 404 && has("no_vmu"));
    CHECK(call("GET", "/api/vmu/z9", NULL, 0, NULL) == 404);
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && has("\"total\":0"));
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"state\":\"armed\"") && has("\"fs\":\"FAT32\""));
    CHECK(sim_session == 1);
    CHECK(call("GET", "/api/sd/ls?path=/../x", NULL, 0, NULL) == 400 && has("bad_path"));
    CHECK(call("GET", "/api/sd/ls", NULL, 0, NULL) == 400 && has("bad_request"));

    /* range upload */
    CHECK(put("/api/sd/file?path=/a.txt&offset=0&size=10", "hello") == 200 && has("\"have\":5"));
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && !has("~NGTMP.$$$") && has("\"total\":0"));   /* hidden */
    CHECK(call("GET", "/api/sd/ls?path=/&all=1", NULL, 0, NULL) == 200 && has("~NGTMP.$$$") && has("\"total\":1"));
    CHECK(put("/api/sd/file?path=/a.txt&offset=3&size=10", "xx") == 409 && has("offset_mismatch") && has("\"have\":5"));
    CHECK(call("PUT", "/api/sd/file?path=/a.txt&offset=5&size=10", "world", 5, "00000000") == 422 && has("crc_mismatch"));
    CHECK(call("PUT", "/api/sd/file?path=/a.txt&offset=5&size=10", "world", 5, NULL) == 400);
    CHECK(put("/api/sd/file?path=/a.txt&offset=5&size=10", "world") == 201 && has("\"complete\":true"));
    CHECK(call("GET", "/api/sd/file?path=/a.txt", NULL, 0, NULL) == 200 && R.binlen == 10 && !memcmp(R.body, "helloworld", 10));
    CHECK(call("GET", "/api/sd/file?path=/a.txt&offset=5&length=3", NULL, 0, NULL) == 200 && R.binlen == 3 && !memcmp(R.body, "wor", 3));
    CHECK(call("GET", "/api/sd/file?path=/a.txt&offset=11", NULL, 0, NULL) == 400);
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && !has("~NGTMP.$$$") && has("\"total\":1"));
    CHECK(put("/api/sd/file?path=/a.txt&offset=0&size=2", "zz") == 409 && has("\"exists\""));
    CHECK(put("/api/sd/file?path=/a.txt&offset=0&size=2&overwrite=1", "zz") == 200);
    CHECK(put("/api/sd/file?path=/empty&offset=0&size=0", "") == 201);
    CHECK(put("/api/sd/file?path=/nodir/x&offset=0&size=1", "z") == 404);
    CHECK(put("/api/sd/file?path=/x/~NGTMP.$$$&offset=0&size=1", "z") == 400);
    CHECK(put("/api/sd/file?path=/01/x&offset=0&size=1", "z") == 403 && has("\"reason\":\"menu\""));
    CHECK(put("/api/sd/file?path=/NETGD.BIT&offset=0&size=1", "z") == 403 && has("system_file"));
    CHECK(call("GET", "/api/sd/stat?path=/a.txt", NULL, 0, NULL) == 200 && has("\"size\":2") && has("\"protected\":false"));
    CHECK(call("GET", "/api/sd/stat?path=/", NULL, 0, NULL) == 200 && has("\"type\":\"dir\""));
    CHECK(call("GET", "/api/sd/statfs", NULL, 0, NULL) == 200 && has("free_bytes"));
    t_titles();

    /* standalone: netgd-mgr's own folder is the one marked NETGD-MGR.TAG (b4 cannot name the folder GDmenu started).
       The API never writes a tag (it would protect its folder for good): it is put there with a card reader. */
    CHECK(g_mgr.mode == MODE_STANDALONE);
    CHECK(call("POST", "/api/sd/mkdir?path=/66", NULL, 0, NULL) == 201);
    CHECK(put("/api/sd/file?path=/66/netgd-mgr.cdi&offset=0&size=3", "cdi") == 201);
    CHECK(put("/api/sd/file?path=/66/NETGD-MGR.TAG&offset=0&size=0", "") == 403 && has("\"reason\":\"tag\""));
    CHECK(put("/api/sd/file?path=/66/netgd-mgr.tag&offset=0&size=0", "") == 403 && has("\"reason\":\"tag\""));
    snprintf(t, sizeof t, "{\"from\":\"/66/netgd-mgr.cdi\",\"to\":\"/66/Netgd-Mgr.Tag\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403 && has("\"reason\":\"tag\""));
    {
        const char *mf = "NETGD-MANIFEST 1\\nimage 67\\ntype cdi\\ndescriptor x.cdi\\nfile 1 00000000 x.cdi\\nfile 0 00000000 NETGD-MGR.TAG\\nend\\n";
        snprintf(t, sizeof t, "{\"manifest\":\"%s\"}", mf);
        CHECK(call("POST", "/api/sd/image", t, (uint32_t)strlen(t), NULL) == 403 && has("\"reason\":\"tag\""));
    }
    CHECK(fat_put("0:/66/NETGD-MGR.TAG", "card reader") == 0);
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200);
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"self\":\"/66\"") && has("\"self_folders\":[\"/66\"]") &&
          has("\"self_overflow\":false"));
    CHECK(call("DELETE", "/api/sd/file?path=/66/netgd-mgr.cdi", NULL, 0, NULL) == 403 && has("\"reason\":\"self\""));
    CHECK(call("DELETE", "/api/sd/file?path=/66&recursive=1", NULL, 0, NULL) == 403 && has("\"reason\":\"self\""));
    CHECK(put("/api/sd/file?path=/66/new&offset=0&size=1", "z") == 403);
    CHECK(call("GET", "/api/sd/ls?path=/66", NULL, 0, NULL) == 200);    /* reading is always allowed */
    /* the scan is one pass over the root (the subfolders opened at their clusters; 1 KiB clusters here, so the window
       crosses many cluster boundaries and the f_stat fallback runs too): every tag is found, the others are not */
    {
        char f[64];
        int ok = 1;
        for (int i = 0; i < 40; i++) {
            snprintf(f, sizeof f, "/api/sd/mkdir?path=/many%%20folder%%20number%%20%02d", i);
            ok &= call("POST", f, NULL, 0, NULL) == 201;
            if (i % 3 == 0) {
                snprintf(f, sizeof f, "0:/many folder number %02d/NETGD-MGR.TAG", i);
                ok &= fat_put(f, "") == 0;
            }
        }
        CHECK(ok);
        CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
        CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"/many folder number 39\"") &&
              has("\"/many folder number 00\"") && !has("\"/many folder number 01\"") && !has("\"/many folder number 38\"") &&
              has("\"self_overflow\":false"));
        /* more tags than MGR_SELF_MAX: nothing may change until the extra tags are gone */
        for (int i = 0; i < 40; i++) {
            snprintf(f, sizeof f, "0:/many folder number %02d/NETGD-MGR.TAG", i);
            ok &= fat_put(f, "") == 0;
        }
        CHECK(ok);
        CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
        CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"self_overflow\":true"));
        CHECK(call("POST", "/api/sd/mkdir?path=/zz", NULL, 0, NULL) == 403 && has("self_unknown"));
        CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200);
    }
    g_mgr.mode = MODE_DCLOAD;                   /* under dcload it is not running from the card: no G5 */
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200);
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"self\":null") && has("\"self_folders\":[]"));
    CHECK(call("DELETE", "/api/sd/file?path=/66&recursive=1", NULL, 0, NULL) == 200);
    {
        char f[64];
        int ok = 1;
        for (int i = 0; i < 40; i++) {
            snprintf(f, sizeof f, "/api/sd/file?path=/many%%20folder%%20number%%20%02d&recursive=1", i);
            ok &= call("DELETE", f, NULL, 0, NULL) == 200;
        }
        CHECK(ok);
    }
    g_mgr.mode = MODE_STANDALONE;
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && call("POST", "/api/session/arm", NULL, 0, NULL) == 200);

    /* folders */
    CHECK(call("POST", "/api/sd/mkdir?path=/d", NULL, 0, NULL) == 201);
    CHECK(call("POST", "/api/sd/mkdir?path=/d", NULL, 0, NULL) == 409);
    CHECK(call("POST", "/api/sd/mkdir?path=/d&parents=1", NULL, 0, NULL) == 200);
    CHECK(call("POST", "/api/sd/mkdir?path=/p/q/r", NULL, 0, NULL) == 404);
    CHECK(call("POST", "/api/sd/mkdir?path=/p/q/r&parents=1", NULL, 0, NULL) == 201);
    CHECK(call("POST", "/api/sd/mkdir?path=/01", NULL, 0, NULL) == 403);
    snprintf(t, sizeof t, "{\"from\":\"/a.txt\",\"to\":\"/d/b.txt\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 200);
    snprintf(t, sizeof t, "{\"from\":\"/d\",\"to\":\"/d/e\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 400);
    snprintf(t, sizeof t, "{\"from\":\"/nope\",\"to\":\"/z\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 404);
    CHECK(call("GET", "/api/sd/ls?path=/d/b.txt", NULL, 0, NULL) == 409 && has("not_a_dir"));
    CHECK(call("DELETE", "/api/sd/file?path=/d", NULL, 0, NULL) == 409 && has("not_empty"));
    CHECK(call("DELETE", "/api/sd/file?path=/d&recursive=1", NULL, 0, NULL) == 200 && has("\"files\":1") && has("\"dirs\":1"));
    CHECK(call("DELETE", "/api/sd/file?path=/", NULL, 0, NULL) == 403 && has("root"));
    CHECK(call("DELETE", "/api/sd/file?path=/p&recursive=1", NULL, 0, NULL) == 200 && has("\"dirs\":3"));

    /* GDEMU.INI: force + the DC's A; the range is written after the A */
    CHECK(put("/api/sd/file?path=/GDEMU.INI&offset=0&size=12", "reset_goto=") == 403 && has("readonly"));
    CHECK(put("/api/sd/file?path=/GDEMU.INI&offset=0&size=12&force=1", "reset_goto=") == 202 && has("\"approval\":\"a1\""));
    CHECK(put("/api/sd/file?path=/x.txt&offset=0&size=1&force=1", "1") == 201);   /* other requests go on */
    CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"waiting\":\"a1\""));
    mgr_approval_answer(1);
    wait_approval("a1");
    CHECK(has("\"state\":\"done\"") && has("\"status\":200") && has("\"have\":11"));
    CHECK(put("/api/sd/file?path=/GDEMU.INI&offset=11&size=12", "5") == 201);
    CHECK(call("GET", "/api/sd/file?path=/GDEMU.INI", NULL, 0, NULL) == 200 && !memcmp(R.body, "reset_goto=5", 12));
    CHECK(call("DELETE", "/api/sd/file?path=/GDEMU.INI&force=1", NULL, 0, NULL) == 202);
    mgr_approval_answer(0);
    wait_approval("a2");
    CHECK(has("\"state\":\"denied\"") && has("\"status\":403"));
    CHECK(call("GET", "/api/events?since=0&timeout=0", NULL, 0, NULL) == 200 && has("\"type\":\"approval\"") && has("\"type\":\"session\""));

    /* verify job */
    snprintf(t, sizeof t, "{\"path\":\"/x.txt\",\"crc32\":\"%08X\"}", (unsigned)ng_crc32(0, "1", 1));
    CHECK(call("POST", "/api/sd/verify", t, (uint32_t)strlen(t), NULL) == 202 && has("\"job\":\"j1\""));
    for (int i = 0; i < 200 && call("GET", "/api/jobs/j1", NULL, 0, NULL) == 200 && has("running"); i++) mgr_sleep_ms(10);
    CHECK(has("\"state\":\"done\"") && has("\"ok\":true"));

    /* a folder made at the upload's path between its ranges: the last range does not replace it */
    CHECK(put("/api/sd/file?path=/late&offset=0&size=4", "ab") == 200);
    CHECK(call("POST", "/api/sd/mkdir?path=/late", NULL, 0, NULL) == 201);
    CHECK(put("/api/sd/file?path=/late&offset=2&size=4", "cd") == 409 && has("is_a_dir"));
    CHECK(call("GET", "/api/sd/stat?path=/late", NULL, 0, NULL) == 200 && has("\"type\":\"dir\""));
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && !has("~NGTMP.$$$"));
    CHECK(call("DELETE", "/api/sd/file?path=/late", NULL, 0, NULL) == 200);

    /* a cut-off upload's leftover: not listed, does not make its folder "not empty", goes with the folder */
    CHECK(call("POST", "/api/sd/mkdir?path=/cut", NULL, 0, NULL) == 201);
    CHECK(put("/api/sd/file?path=/cut/f&offset=0&size=4", "ab") == 200);
    mgr_sd_drop(0);                                     /* the DC forgets the upload, the file stays */
    CHECK(call("GET", "/api/sd/ls?path=/cut", NULL, 0, NULL) == 200 && has("\"total\":0"));
    CHECK(call("GET", "/api/sd/ls?path=/cut&all=1", NULL, 0, NULL) == 200 && has("~NGTMP.$$$"));
    CHECK(call("DELETE", "/api/sd/file?path=/cut", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/sd/stat?path=/cut", NULL, 0, NULL) == 404);

    /* a long-named protected folder cannot be reached through its 8.3 alias (FatFs does resolve it) */
    CHECK(call("POST", "/api/sd/mkdir?path=/Sonic%20Adventure", NULL, 0, NULL) == 201);
    CHECK(put("/api/sd/file?path=/Sonic%20Adventure/disc.gdi&offset=0&size=1", "1") == 201);
    mgr_guard_set("/Sonic Adventure", "default_cfg", NULL);
    CHECK(call("GET", "/api/sd/stat?path=/SONICA~1", NULL, 0, NULL) == 200 && has("\"type\":\"dir\"") && has("\"protected\":true"));
    CHECK(call("DELETE", "/api/sd/file?path=/Sonic%20Adventure&recursive=1", NULL, 0, NULL) == 403 && has("mounted"));
    CHECK(call("DELETE", "/api/sd/file?path=/SONICA~1&recursive=1", NULL, 0, NULL) == 403 && has("alias"));
    CHECK(call("DELETE", "/api/sd/file?path=/sonica~1/disc.gdi", NULL, 0, NULL) == 403 && has("alias"));
    CHECK(put("/api/sd/file?path=/SONICA~1/disc.gdi&offset=0&size=1&overwrite=1", "2") == 403);
    snprintf(t, sizeof t, "{\"from\":\"/SONICA~1\",\"to\":\"/gone\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403 && has("alias"));
    snprintf(t, sizeof t, "{\"from\":\"/x.txt\",\"to\":\"/SONICA~1/disc.gdi\",\"overwrite\":true}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403);
    CHECK(call("GET", "/api/sd/file?path=/Sonic%20Adventure/disc.gdi", NULL, 0, NULL) == 200 && R.binlen == 1 && R.body[0] == '1');
    mgr_guard_set(NULL, NULL, NULL);

    /* rename: protected things neither leave nor get replaced, whatever the spelling */
    snprintf(t, sizeof t, "{\"from\":\"/x.txt\",\"to\":\"/netgd.BIT\",\"overwrite\":true,\"force\":true}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403 && has("system_file"));
    snprintf(t, sizeof t, "{\"from\":\"/x.txt\",\"to\":\"//01//x.txt\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403 && has("menu"));
    snprintf(t, sizeof t, "{\"from\":\"/x.txt\",\"to\":\"/GDEMU.ini\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 403 && has("readonly"));
    snprintf(t, sizeof t, "{\"from\":\"/x.txt\",\"to\":\"/y\\u0000/../01\"}");
    CHECK(call("POST", "/api/sd/rename", t, (uint32_t)strlen(t), NULL) == 400);
    CHECK(call("POST", "/api/sd/mkdir?path=/NETGD.OGF", NULL, 0, NULL) == 403);
    CHECK(call("POST", "/api/sd/mkdir?path=/01./x&parents=1", NULL, 0, NULL) == 400);
    CHECK(call("POST", "/api/sd/mkdir?path=/01%20/x&parents=1", NULL, 0, NULL) == 400);
    CHECK(call("POST", "/api/sd/mkdir?path=/01%5Cx", NULL, 0, NULL) == 400);
    CHECK(call("POST", "/api/sd/mkdir?path=/0%C3%A91", NULL, 0, NULL) == 400);
    CHECK(call("DELETE", "/api/sd/file?path=/%2e%2e/01&recursive=1", NULL, 0, NULL) == 400);

    /* pc: sources: only under dcload with pc_sources (the KOS build never: its network stack owns the BBA) */
    {
        char mf[256], body[600];
        int mode = g_mgr.mode, pcs = g_mgr.pc_sources;
        snprintf(mf, sizeof mf, "NETGD-MANIFEST 1\\nimage 78\\ntype gdi\\ndescriptor disc.gdi\\nfile 1 %08X disc.gdi\\nend\\n",
                 (unsigned)ng_crc32(0, "1", 1));
        snprintf(body, sizeof body, "{\"manifest\":\"%s\",\"sources\":[\"pc:/pc/g/disc.gdi\"]}", mf);
        g_mgr.mode = MODE_DCLOAD;
        g_mgr.pc_sources = 0;
        CHECK(call("POST", "/api/sd/image", body, (uint32_t)strlen(body), NULL) == 409 && has("no_dcload") && has("pc_sources"));
        CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"pc_sources\":false"));
        g_mgr.mode = MODE_STANDALONE;
        g_mgr.pc_sources = 1;
        CHECK(call("POST", "/api/sd/image", body, (uint32_t)strlen(body), NULL) == 409 && has("no_dcload"));
        CHECK(call("GET", "/api/info", NULL, 0, NULL) == 200 && has("\"pc_sources\":false"));
        g_mgr.mode = mode;
        g_mgr.pc_sources = pcs;
    }

    /* an image write does not empty a folder of more than MGR_DELETE_CONFIRM files (that is DELETE's, with the A) */
    CHECK(call("POST", "/api/sd/mkdir?path=/77", NULL, 0, NULL) == 201);
    for (int i = 0; i < MGR_DELETE_CONFIRM + 1; i++) {
        snprintf(t, sizeof t, "/api/sd/file?path=/77/f%d&offset=0&size=1", i);
        if (put(t, "z") != 201) { CHECK(0); break; }
    }
    {
        char mf[256], body[512];
        snprintf(mf, sizeof mf, "NETGD-MANIFEST 1\\nimage 77\\ntype gdi\\ndescriptor disc.gdi\\nfile 1 %08X disc.gdi\\nend\\n",
                 (unsigned)ng_crc32(0, "1", 1));
        snprintf(body, sizeof body, "{\"manifest\":\"%s\",\"mode\":\"overwrite\"}", mf);
        CHECK(call("POST", "/api/sd/image", body, (uint32_t)strlen(body), NULL) == 409 && has("\"exists\"") && has("\"files\":65"));
        CHECK(call("GET", "/api/sd/stat?path=/77/f0", NULL, 0, NULL) == 200);
        CHECK(call("DELETE", "/api/sd/file?path=/77/f0", NULL, 0, NULL) == 200);
        CHECK(call("POST", "/api/sd/image", body, (uint32_t)strlen(body), NULL) == 201);       /* 64 files: as before */
        CHECK(call("GET", "/api/sd/stat?path=/77/f1", NULL, 0, NULL) == 404);
        CHECK(call("DELETE", "/api/jobs/j2", NULL, 0, NULL) == 200 && has("stopped"));
    }

    /* B twice, B after the expiry: closed once */
    CHECK(call("DELETE", "/api/sd/file?path=/GDEMU.INI&force=1", NULL, 0, NULL) == 202 && has("\"approval\":\"a3\""));
    mgr_approval_answer(0);
    mgr_approval_answer(0);
    mgr_approval_answer(1);
    wait_approval("a3");
    CHECK(has("\"state\":\"denied\""));
    CHECK(call("GET", "/api/sd/stat?path=/GDEMU.INI", NULL, 0, NULL) == 200);

    /* NetGD ends the session by itself: the next SD request notices (INFO) before it touches device 1 */
    sim_session = 0;
    mgr_sleep_ms(1100);
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 409 && has("rearm_needed"));
    mgr_ui_render();
    /* lost after writes: the card changed all the same -> the big notice (HW R219) */
    CHECK(host_banner && strstr(host_screen[0], "RESET") && strstr(host_screen[1], "DREAMCAST NOW") &&
          strstr(host_screen[2], "LOST (not_armed)"));
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200 && has("\"state\":\"armed\""));
    mgr_ui_render();
    CHECK(!host_banner && strstr(host_screen[13], "hold X"));

    /* ARM lost -> 409 rearm_needed -> re-ARM */
    sim_session = 0;
    mgr_keepalive_now();
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 409 && has("rearm_needed") && has("not_armed"));
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200 && has("\"state\":\"armed\""));
    CHECK(call("GET", "/api/sd/stat?path=/x.txt", NULL, 0, NULL) == 200);

    /* end */
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && has("\"reset_required\":true") && has("\"state\":\"ended\""));
    CHECK(sim_session == 0);
    mgr_ui_render();
    CHECK(host_banner && strstr(host_screen[0], "RESET THE") && strstr(host_screen[2], "ended"));
    /* a VMU approval still gets the normal screen (its A / B prompt) */
    {
        mgr_resp_t rs;
        rs_init(&rs);
        CHECK(mgr_approval_external(&rs, "vmu_delete", "delete TEST on A1", appr_exec, appr_deny, 7) == 0);
        rs_free(&rs);
        mgr_ui_render();
        CHECK(!host_banner && strstr(host_screen[7], "APPROVAL NEEDED"));
        mgr_approval_answer(0);
        for (int i = 0; i < 200 && !appr_denied; i++) mgr_sleep_ms(10);
        CHECK(appr_denied == 7);
        mgr_ui_render();
        CHECK(host_banner);
    }
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 409 && has("session_ended"));
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/sd/stat?path=/x.txt", NULL, 0, NULL) == 200);
    t_selftag();
    t_appr_clock();
    CHECK(sim_violations == 0);
    /* nothing that was drawn in all of the above was wider than the Dreamcast screen */
    mgr_ui_render();
    CHECK(host_overflow == 0);
    if (host_overflow) printf("too wide for the screen: \"%s\"\n", host_overflow_text);
    host_close_card();
}

/* VMU dates written by homebrew (HW R219: "19fe" years): the vendored savemgr decoder repairs them */
static void t_vmu_date(void)
{
    static const uint8_t kos98[8] = { 0x19, 0xFE, 0x11, 0x27, 0x12, 0x34, 0x56, 0x04 }, kos26[8] = { 0x1A, 0x26, 0x12, 0x04, 0, 0, 0, 0 },
                         bcd[8] = { 0x20, 0x26, 0x12, 0x04, 0x09, 0x08, 0x07, 0x03 }, bad[8] = { 0xAB, 0xCD, 1, 1, 0, 0, 0, 0 },
                         zero[8] = { 0 };
    int v[6];
    CHECK(vc_decode_timestamp(kos98, v) == 2 && v[0] == 1998 && v[1] == 11 && v[2] == 27 && v[3] == 12 && v[5] == 56);
    CHECK(vc_decode_timestamp(kos26, v) == 2 && v[0] == 2026);
    CHECK(vc_decode_timestamp(bcd, v) == 1 && v[0] == 2026 && v[1] == 12 && v[4] == 8);
    CHECK(vc_decode_timestamp(bad, v) == -1);
    {
        static const uint8_t bin98[8] = { 19, 98, 11, 27, 11, 59, 58, 0 };     /* binary: BCD would say 1362 */
        CHECK(vc_decode_timestamp(bin98, v) == 2 && v[0] == 1998 && v[3] == 11);
    }
    CHECK(vc_decode_timestamp(zero, v) == 0);
}

/* R238: the 4-byte-step ng_crc32 against a bit-by-bit CRC-32, at every start alignment and the lengths around the
   steps, chained from a running value, and over a 16 KiB range */
static uint32_t crc_bitwise(uint32_t crc, const uint8_t *p, size_t n)
{
    crc = ~crc;
    while (n--) {
        crc ^= *p++;
        for (int k = 0; k < 8; k++) crc = (crc & 1) ? 0xEDB88320u ^ (crc >> 1) : crc >> 1;
    }
    return ~crc;
}

static void t_crc_slices(void)
{
    static uint8_t buf[16384 + 16];
    uint32_t x = 99;
    int bad = 0;
    for (size_t i = 0; i < sizeof buf; i++) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; buf[i] = (uint8_t)x; }
    /* R241: every alignment 0..7 and every length 0..1024, three start values */
    for (size_t a = 0; a < 8; a++)
        for (size_t n = 0; n <= 1024; n++) {
            if (ng_crc32(0, buf + a, n) != crc_bitwise(0, buf + a, n)) bad++;
            if (ng_crc32(0xDEADBEEFu, buf + a, n) != crc_bitwise(0xDEADBEEFu, buf + a, n)) bad++;
            if (ng_crc32(0xFFFFFFFFu, buf + a, n) != crc_bitwise(0xFFFFFFFFu, buf + a, n)) bad++;
        }
    /* R241: random chains (random start, length and split point) against one bitwise pass */
    for (int t = 0; t < 2000; t++) {
        size_t o, n, s;
        x ^= x << 13; x ^= x >> 17; x ^= x << 5; o = x % 64;
        x ^= x << 13; x ^= x >> 17; x ^= x << 5; n = x % (sizeof buf - 64);
        x ^= x << 13; x ^= x >> 17; x ^= x << 5; s = x % (n + 1);
        if (ng_crc32(ng_crc32(0, buf + o, s), buf + o + s, n - s) != crc_bitwise(0, buf + o, n)) bad++;
    }
    for (size_t a = 0; a < 4; a++) {
        if (ng_crc32(0, buf + a, 16384) != crc_bitwise(0, buf + a, 16384)) bad++;
        if (ng_crc32(ng_crc32(0, buf + a, 4097), buf + a + 4097, 16384 - 4097) != crc_bitwise(0, buf + a, 16384)) bad++;
    }
    CHECK(bad == 0);
    CHECK(ng_crc32(0, "123456789", 9) == 0xCBF43926u);
}

/* R231: ng_crc32_combine against one pass, for many split points and both the cached and a fresh length */
static void t_crc_combine(void)
{
    static uint8_t buf[70000];
    uint32_t x = 12345;
    for (size_t i = 0; i < sizeof buf; i++) { x = x * 1103515245u + 12345u; buf[i] = (uint8_t)(x >> 16); }
    uint32_t whole = ng_crc32(0, buf, sizeof buf);
    const size_t cuts[] = { 0, 1, 2, 511, 512, 513, 16384, 16385, 40000, 69999, 70000 };
    for (size_t k = 0; k < sizeof cuts / sizeof cuts[0]; k++) {
        size_t c = cuts[k];
        uint32_t a = ng_crc32(0, buf, c), b = ng_crc32(0, buf + c, sizeof buf - c);
        CHECK(ng_crc32_combine(a, b, sizeof buf - c) == whole);
        CHECK(ng_crc32_combine(a, b, sizeof buf - c) == whole);       /* the cached operator */
    }
    /* a running CRC made of 16 KiB pieces and a tail, as the PUT ranges are */
    uint32_t run = 0;
    for (size_t o = 0; o < sizeof buf; o += 16384) {
        size_t n = sizeof buf - o < 16384 ? sizeof buf - o : 16384;
        run = ng_crc32_combine(run, ng_crc32(0, buf + o, n), n);
    }
    CHECK(run == whole);
    CHECK(ng_crc32_combine(0x12345678u, 0, 0) == 0x12345678u);
}

/* LOG R233: property test of ng_crc32_combine against one plain pass, over random splits of random buffers into pieces
   of random and of repeated lengths (the cached operator: built on the 2nd use of a length, used from the 3rd), in any
   order of lengths; and long zero runs (len2 up to 4 GiB - 1) against shifting by smaller zero runs */
static void t_crc_combine_random(void)
{
    static uint8_t buf[300000];
    static uint8_t zeros[65536];
    uint32_t x = 777;
    int bad = 0;
    for (size_t i = 0; i < sizeof buf; i++) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; buf[i] = (uint8_t)x; }
    for (int it = 0; it < 3000; it++) {
        size_t len, o = 0;
        uint32_t run = 0, whole, fixed;
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        len = x % sizeof buf + 1;
        whole = ng_crc32(0, buf, len);
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        fixed = (x % 4 == 0) ? 1 : (x % 4 == 1 ? 512 : (x % 4 == 2 ? 16384 : x % 20000 + 1));
        while (o < len) {
            size_t n;
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            n = (x & 3) ? fixed : x % 70000 + 1;       /* mostly a repeated length, now and then another one */
            if (n > len - o) n = len - o;
            run = ng_crc32_combine(run, ng_crc32(0, buf + o, n), n);
            o += n;
        }
        if (run != whole) bad++;
    }
    CHECK(bad == 0);
    /* crc(A + zeros(a + b)) = combine(combine(crc(A), crc(zeros(a)), a), crc(zeros(b)), b), with zero runs far longer
       than a buffer: crc(zeros(n)) itself comes from combining 64 KiB zero blocks */
    {
        uint32_t z64 = ng_crc32(0, zeros, sizeof zeros), za = 0;
        uint64_t a = 0;
        for (int k = 0; k < 64; k++) { za = ng_crc32_combine(za, z64, sizeof zeros); a += sizeof zeros; }   /* 4 MiB */
        uint32_t base = ng_crc32(0, "netgd", 5);
        /* shifting by 4 MiB of zeros once == 64 shifts by 64 KiB */
        uint32_t s1 = ng_crc32_combine(base, za, a), s2 = base;
        for (int k = 0; k < 64; k++) s2 = ng_crc32_combine(s2, z64, sizeof zeros);
        CHECK(s1 == s2);
        /* and 4 GiB - 1 bytes: (2^32 - 1) = 4 MiB * 1023 + (4 MiB - 1) */
        uint32_t zbig = 0, zrest;
        for (int k = 0; k < 1023; k++) zbig = ng_crc32_combine(zbig, za, a);
        {
            uint32_t r = 0;
            for (int k = 0; k < 63; k++) r = ng_crc32_combine(r, z64, sizeof zeros);
            zrest = ng_crc32_combine(r, ng_crc32(0, zeros, sizeof zeros - 1), sizeof zeros - 1);      /* 4 MiB - 1 */
        }
        zbig = ng_crc32_combine(zbig, zrest, a - 1);
        {
            /* the same 4 GiB - 1 shift built as base -> 1023 x 4 MiB -> 4 MiB - 1 */
            uint32_t t = base;
            for (int k = 0; k < 1023; k++) t = ng_crc32_combine(t, za, a);
            t = ng_crc32_combine(t, zrest, a - 1);
            CHECK(ng_crc32_combine(base, zbig, 0xFFFFFFFFull) == t);
        }
    }
}

/* ------------------------------------------------------------------ "back" (mgr_back.c): the decision and the pad */

static void t_back_decide(void)
{
    /* mode, approval pending, job busy, reset required, leaving */
    CHECK(mgr_back_decide(MODE_STANDALONE, 0, 0, 0, 0) == MGR_BACK_OK);
    CHECK(mgr_back_decide(MODE_DCLOAD, 0, 0, 0, 0) == MGR_BACK_DCLOAD);
    CHECK(mgr_back_decide(MODE_STANDALONE, 1, 0, 0, 0) == MGR_BACK_PROMPT);
    CHECK(mgr_back_decide(MODE_STANDALONE, 0, 1, 0, 0) == MGR_BACK_BUSY);
    CHECK(mgr_back_decide(MODE_STANDALONE, 0, 0, 1, 0) == MGR_BACK_WRITTEN);
    CHECK(mgr_back_decide(MODE_STANDALONE, 0, 0, 0, 1) == MGR_BACK_LEAVING);
    /* the order of the reasons: already leaving first, then dcload, then the question, the job, the write */
    CHECK(mgr_back_decide(MODE_DCLOAD, 1, 1, 1, 1) == MGR_BACK_LEAVING);
    CHECK(mgr_back_decide(MODE_DCLOAD, 1, 1, 1, 0) == MGR_BACK_DCLOAD);
    CHECK(mgr_back_decide(MODE_STANDALONE, 1, 1, 1, 0) == MGR_BACK_PROMPT);
    CHECK(mgr_back_decide(MODE_STANDALONE, 0, 1, 1, 0) == MGR_BACK_BUSY);
    for (int c = 0; c < MGR_BACK_N; c++) CHECK(strcmp(mgr_back_code_name(c), "?") != 0);
    /* the VMU write gate: counted while running; refused once "back" is under way (both under g_st) */
    CHECK(mgr_vmu_writes_running() == 0);
    CHECK(mgr_vmu_write_begin() == 0 && mgr_vmu_writes_running() == 1);
    mgr_set_leaving(1);
    CHECK(mgr_vmu_write_begin() == -1 && mgr_vmu_writes_running() == 1);
    mgr_vmu_write_end();
    CHECK(mgr_vmu_writes_running() == 0);
    mgr_set_leaving(0);
    CHECK(mgr_vmu_write_begin() == 0);
    mgr_vmu_write_end();
    CHECK(mgr_vmu_writes_running() == 0);
    CHECK(!strcmp(mgr_back_code_name(MGR_BACK_N), "?") && !strcmp(mgr_back_code_name(-1), "?"));
}

/* n pad looks, one Maple frame (20 ms of the skewed clock) apart; the number of "back" requests they made */
static int pad_run(uint32_t buttons, int n)
{
    int req = 0;
    host_buttons = buttons;
    for (int i = 0; i < n; i++) {
        host_clock_skew += 20;
        mgr_ui_pad();
        req += mgr_back_take_request();
    }
    return req;
}

static void t_back_pad(void)
{
    uint32_t skew0 = host_clock_skew;
    while (mgr_back_take_request()) {}
    host_pad_odd = 0;
    host_pad_id = 2;                                        /* a pad plugged in with Y down (stuck) */
    CHECK(pad_run(MGR_BTN_Y, 150) == 0);                    /* down from the start (3 s): never seen released */
    /* review: another button with the stuck Y is not a release of Y (the guard sees Y's own level) */
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_A, 10) == 0);
    CHECK(pad_run(MGR_BTN_Y, 150) == 0);
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_START, 10) == 0);
    CHECK(pad_run(MGR_BTN_Y, 150) == 0);
    CHECK(pad_run(0, 15) == 0);                             /* released */
    CHECK(pad_run(MGR_BTN_Y, 45) == 0);                     /* 0.9 s: short of the hold */
    CHECK(pad_run(0, 5) == 0);
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_A, 100) == 0);        /* Y with another button: never */
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_X, 100) == 0);
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_START, 100) == 0);
    CHECK(pad_run(0, 5) == 0);
    /* 0.6 s of Y, then B pressed with it: the hold starts over when B is let go */
    CHECK(pad_run(MGR_BTN_Y, 30) == 0);
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_B, 5) == 0);
    CHECK(pad_run(MGR_BTN_Y, 45) == 0);
    CHECK(pad_run(MGR_BTN_Y, 10) == 1);                     /* 1.1 s of Y alone: one request */
    CHECK(pad_run(MGR_BTN_Y, 150) == 0);                    /* held on: still one */
    CHECK(pad_run(MGR_BTN_Y | MGR_BTN_A, 5) == 0);          /* and not again when another button comes and goes */
    CHECK(pad_run(MGR_BTN_Y, 100) == 0);
    CHECK(pad_run(0, 5) == 0);
    CHECK(pad_run(MGR_BTN_Y, 55) == 1);                     /* released, held again: the next one */
    CHECK(pad_run(0, 5) == 0);
    /* an implausible status (KOS: an all-zero reply reads as every button): never, and Y must be seen released again */
    host_pad_odd = 1;
    CHECK(pad_run(MGR_BTN_Y, 100) == 0);
    host_pad_odd = 0;
    CHECK(pad_run(MGR_BTN_Y, 100) == 0);
    CHECK(pad_run(0, 10) == 0);
    CHECK(pad_run(MGR_BTN_Y, 55) == 1);
    CHECK(pad_run(0, 5) == 0);
    host_pad_id = 1;
    CHECK(pad_run(0, 10) == 0);
    host_clock_skew = skew0;
    /* the hint row (standalone, nothing written): offered only once the drive is known to be NetGD (52 00 at start,
       stock-safe); a stock GDEMU's 52 00 and no answer at all do not offer it, and "back" sends it nothing more */
    {
        int e0 = sim_e0_packets, pk;
        CHECK(mgr_fw_netgd(NULL) == -1);                    /* nothing asked yet */
        mgr_ui_render();
        CHECK(!strcmp(host_screen[14], "no back here (NetGD not found): RESET to leave"));
        sim_stock = 1;
        mgr_gdemu_probe();
        CHECK(mgr_fw_netgd(NULL) == 0);
        mgr_ui_render();
        CHECK(!strcmp(host_screen[14], "no back here (NetGD not found): RESET to leave"));
        pk = sim_packets;
        CHECK(mgr_back_run() == MGR_BACK_NOTNETGD);
        CHECK(sim_packets == pk && sim_e0_packets == e0 && !g_mgr.leaving && !g_mgr.http_hold);
        mgr_ui_render();
        CHECK(!strcmp(host_screen[5], "Back refused: GDEMU 5.20.5 is not NetGD"));
        sim_stock = 0;
        sim_fw_dead = 1;
        mgr_gdemu_probe();
        CHECK(mgr_fw_netgd(NULL) == -1);
        sim_fw_dead = 0;
        mgr_gdemu_probe();
        CHECK(mgr_fw_netgd(NULL) == 1 && sim_e0_packets == e0);
        CHECK(strlen("Back refused: no NetGD answer to 52 00") <= MGR_UI_COLS);
        CHECK(strlen("Back failed: 99999 tagged folders (max 32)") <= MGR_UI_COLS);
        CHECK(strlen("Back failed: no INFO after the session end") <= MGR_UI_COLS);
    }
    mgr_ui_render();
    CHECK(!strcmp(host_screen[14], "hold Y 1 s: back to the DC Toolbox menu"));
    CHECK(strlen("dcload: 'netgd end --exit' on the PC ends it") <= MGR_UI_COLS);
}

int main(int argc, char **argv)
{
    t_crc_slices();
    t_crc_combine();
    t_crc_combine_random();
    const char *img = argc > 1 ? argv[1] : "build/test_unit.img";
    t_paths();
    t_guard();
    t_json();
    t_head();
    t_vmu_date();
    mgr_core_init();
    t_access();
    t_back_decide();
    t_back_pad();
    t_wrap();
    t_routes(img);
    printf("%s: %d checks, %d failed\n", fails ? "FAIL" : "OK", checks, fails);
    remove(img);
    return fails ? 1 : 0;
}
