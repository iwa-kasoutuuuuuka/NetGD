/* C unit tests of netgd-mgr (host build): paths, guard, JSON, request parsing, and the routes called directly
   (no sockets) against a FAT32 image with netgd-recv's NetGD b4 model.  Exit code 0 = all passed. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_thread.h"
#include "host.h"
#include "simdisk.h"
#include "crc32.h"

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
    CHECK(strstr(host_screen[14], "RESET") != NULL);       /* lost after writes: the card changed all the same */
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200 && has("\"state\":\"armed\""));

    /* ARM lost -> 409 rearm_needed -> re-ARM */
    sim_session = 0;
    mgr_keepalive_now();
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 409 && has("rearm_needed") && has("not_armed"));
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200 && has("\"state\":\"armed\""));
    CHECK(call("GET", "/api/sd/stat?path=/x.txt", NULL, 0, NULL) == 200);

    /* end */
    CHECK(call("POST", "/api/session/end", NULL, 0, NULL) == 200 && has("\"reset_required\":true") && has("\"state\":\"ended\""));
    CHECK(sim_session == 0);
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 409 && has("session_ended"));
    CHECK(call("POST", "/api/session/arm", NULL, 0, NULL) == 200);
    CHECK(call("GET", "/api/sd/stat?path=/x.txt", NULL, 0, NULL) == 200);
    CHECK(sim_violations == 0);
    host_close_card();
}

int main(int argc, char **argv)
{
    const char *img = argc > 1 ? argv[1] : "build/test_unit.img";
    t_paths();
    t_guard();
    t_json();
    t_head();
    mgr_core_init();
    t_access();
    t_routes(img);
    printf("%s: %d checks, %d failed\n", fails ? "FAIL" : "OK", checks, fails);
    remove(img);
    return fails ? 1 : 0;
}
