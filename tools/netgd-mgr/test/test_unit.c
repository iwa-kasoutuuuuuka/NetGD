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
    CHECK(call("GET", "/api/sd/ls?path=/", NULL, 0, NULL) == 200 && has("~NGTMP.$$$"));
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
    t_routes(img);
    printf("%s: %d checks, %d failed\n", fails ? "FAIL" : "OK", checks, fails);
    remove(img);
    return fails ? 1 : 0;
}
