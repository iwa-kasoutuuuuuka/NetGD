/* VMU routes (spec 10): the vendored savemgr core (third_party/savemgr, VENDORED.txt) behind an adapter that makes
   its answers the netgd-manager API's:
     - errors {"error": message, "code": c} -> {"error": spec code, "message": ...} (+ slot / etag / names);
     - a write that savemgr parks for the DC's A (its 202 + op id) becomes one of OUR approvals (spec 7): the A / B /
       expiry of the netgd-mgr screen drive vmuapi_begin / _finish / _deny, the result goes to /api/approvals/{id}
       and the "approval" event; "allow all this boot" (START) writes at once and answers 200;
     - spec query parameters (type, protected, overwrite (default 0), keep_date) -> savemgr's headers / query.
   savemgr's own /api/events?id= is not exposed: /api/events is the spec's (mgr_core.c), with "vmu" events here.
   vmuapi_handle keeps its answer in static buffers: one call at a time (m_api). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_thread.h"
#include "mgr_vmuplat.h"
#include "vmuapi.h"
#include "vmucore.h"

static mgr_mutex_t m_api, m_ops;
static int inited;
static vmuapi_op_t s_op;                /* the op waiting for our approval (one at a time, like savemgr's) */

void vmuapi_lock(void) { mx_lock(&m_ops); }
void vmuapi_unlock(void) { mx_unlock(&m_ops); }
/* savemgr's own clock for a parked write: never backwards (a step back would read as a huge wait and drop the op) */
uint64_t vmuapi_now_ms(void)
{
    static uint64_t now;
    static uint32_t last;
    static int have;
    uint32_t t = mgr_ms();
    int32_t d = have ? (int32_t)(t - last) : 0;
    last = t;
    have = 1;
    if (d > 0) now += (uint32_t)d;
    return now;
}
void vmuapi_sleep_ms(int ms) { mgr_sleep_ms((uint32_t)ms); }

static void init(void)
{
    if (inited) return;
    mx_init(&m_api);
    mx_init(&m_ops);
    vmuplat_init();
    /* the DC's A / B / expiry of OUR approval decides (mgr_core.c: 60 s of the question on the screen, 5 minutes at
       most): savemgr's own 60 s from the request must not drop the parked write first */
    vmuapi_set_timeout_ms((MGR_APPROVAL_CAP_S + 60u) * 1000u);
    inited = 1;
}

/* ------------------------------------------------------------------ translation */

static const struct { const char *from, *to; int status; } codes[] = {
    { "no_vmu", "no_vmu", 404 },          { "unreadable", "vmu_unreadable", 503 },
    { "no_space", "vmu_full", 507 },      { "dir_full", "vmu_full", 507 },       { "no_game_space", "vmu_full", 507 },
    { "game_exists", "game_exists", 409 },{ "exists", "exists", 409 },           { "bad_name", "bad_name", 400 },
    { "not_found", "not_found", 404 },    { "too_big", "too_large", 413 },       { "etag_mismatch", "etag_mismatch", 412 },
    { "if_match_required", "if_match_required", 428 }, { "copy_protected", "copy_protected", 403 },
    { "busy", "busy", 409 },              { "not_formatted", "bad_param", 409 }, { "broken_chain", "io_error", 500 },
    { "bad_size", "bad_param", 400 },     { "bad_to", "bad_param", 400 },        { "bad_names", "bad_param", 400 },
    { "bad_type", "bad_param", 400 },     { "bad_date", "bad_param", 400 },      { "empty", "bad_param", 400 },
    { "bad_dci", "bad_param", 400 },
};

static const char *code_of_status(int st)
{
    switch (st) {
    case 400: return "bad_request";
    case 404: return "not_found";
    case 405: return "method_not_allowed";
    case 409: return "busy";
    case 412: return "etag_mismatch";
    case 413: return "too_large";
    case 428: return "if_match_required";
    case 503: return "vmu_unreadable";
    default: return "internal";
    }
}

static void translate_error(mgr_resp_t *rs, int status, const char *body, size_t len, const char *slot)
{
    char msg[160] = "", code[32] = "", etag[16] = "";
    const char *spec = NULL;
    jw_t *j;
    if (jr_valid_object(body, len)) {
        jr_str(body, len, "error", msg, sizeof msg);
        jr_str(body, len, "code", code, sizeof code);
        jr_str(body, len, "etag", etag, sizeof etag);
    }
    for (size_t i = 0; i < sizeof codes / sizeof codes[0]; i++)
        if (code[0] && !strcmp(code, codes[i].from)) { spec = codes[i].to; status = codes[i].status; break; }
    if (!spec) spec = code_of_status(status);
    j = rs_err(rs, status, spec, msg[0] ? msg : spec);
    if (!strcmp(spec, "no_vmu") || !strcmp(spec, "vmu_unreadable")) jw_str(j, "slot", slot);
    if (etag[0]) { jw_str(j, "etag", etag); rs_header(rs, "ETag: \"%s\"\r\n", etag); }
    if (!strcmp(spec, "copy_protected")) { jw_arr(j, "names"); jw_end(j); }
}

/* ------------------------------------------------------------------ the approved write */

static int free_blocks(const uint8_t *img)
{
    int f;
    vmuapi_core_lock();
    f = vc_root_ok(img) ? vc_free_count(img) : 0;
    vmuapi_core_unlock();
    return f;
}

static void vmu_event(int s)
{
    char f[96];
    int present = 0, have = 0;
    uint32_t crc = 0;
    vmuplat_state(s, &present, &have, &crc);
    if (have) snprintf(f, sizeof f, "\"slot\":\"%s\",\"present\":%s,\"etag\":\"%08x\"", vmuapi_slot_name(s), present ? "true" : "false", (unsigned)crc);
    else snprintf(f, sizeof f, "\"slot\":\"%s\",\"present\":%s,\"etag\":null", vmuapi_slot_name(s), present ? "true" : "false");
    mgr_event("vmu", f);
}

static char *result_json(const vmuapi_op_t *op, uint32_t crc, int blocks, int freeb)
{
    mgr_buf_t b;
    jw_t j;
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    jw_str(&j, "slot", vmuapi_slot_name(op->slot));
    { char e[12]; snprintf(e, sizeof e, "%08x", (unsigned)crc); jw_str(&j, "etag", e); }
    if (op->kind == VMUAPI_OP_COPY) {
        jw_int(&j, "copied", op->files);        /* savemgr counts them; the names are not kept */
        jw_int(&j, "skipped", op->skipped);
        jw_str(&j, "from", vmuapi_slot_name(op->src_slot));
    } else if (op->name[0]) {
        jw_str(&j, "name", op->name);
    }
    if (op->kind != VMUAPI_OP_IMAGE && op->kind != VMUAPI_OP_COPY) jw_int(&j, "blocks", blocks);
    if (freeb >= 0 && op->kind != VMUAPI_OP_IMAGE) jw_int(&j, "free", freeb);
    jw_end(&j);
    return buf_steal(&b);
}

static char *error_json(const char *code, const char *msg, const char *slot)
{
    mgr_buf_t b;
    jw_t j;
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    jw_str(&j, "error", code);
    jw_str(&j, "message", msg);
    if (slot) jw_str(&j, "slot", slot);
    jw_end(&j);
    return buf_steal(&b);
}

static void vmu_exec(unsigned id, int *status, char **result, char **error)
{
    vmuapi_op_t op = s_op;
    const uint8_t *img;
    const char *err = NULL;
    uint32_t crc = 0;
    int blocks = 0, st, freeb;
    if (mgr_vmu_write_begin() != 0) {           /* "back" is under way: the Dreamcast restarts, never mid-write */
        vmuapi_deny(id);
        *status = 503;
        *error = error_json("leaving", "the Dreamcast is going back to the DC Toolbox menu", vmuapi_slot_name(op.slot));
        return;
    }
    img = vmuapi_begin(id);
    if (!img) {
        mgr_vmu_write_end();
        *status = 403;
        *error = error_json("expired", "the VMU write was no longer waiting", NULL);
        return;
    }
    freeb = free_blocks(img);
    st = vmuplat_commit(op.slot, img, op.base_crc, &blocks, &crc, &err);
    vmuapi_finish(id, st, blocks, crc, st == 200 ? NULL : err);
    *status = st;
    if (st == 200) *result = result_json(&op, crc, blocks, freeb);
    else *error = error_json(st == 412 ? "etag_mismatch" : st == 404 ? "no_vmu" : st == 503 ? "vmu_unreadable" : "io_error",
                             err ? err : "VMU write failed", vmuapi_slot_name(op.slot));
    mgr_vmu_write_end();
    vmu_event(op.slot);
}

static void vmu_deny(unsigned id) { vmuapi_deny(id); }

static void prompt_of(const vmuapi_op_t *op, char *out, size_t n)
{
    const char *sl = vmuapi_slot_name(op->slot);
    switch (op->kind) {
    case VMUAPI_OP_PUT_FILE: snprintf(out, n, "%s VMU %s file %s (%d blocks)?", op->overwrite ? "Overwrite on" : "Write to", sl, op->name, op->blocks); break;
    case VMUAPI_OP_DELETE: snprintf(out, n, "Delete %s from VMU %s?", op->name, sl); break;
    case VMUAPI_OP_IMAGE: snprintf(out, n, "Write VMU %s (128 KiB image, %d blocks change)?", sl, op->blocks); break;
    default: snprintf(out, n, "Copy %d file(s) VMU %s -> %s?", op->files, vmuapi_slot_name(op->src_slot), sl); break;
    }
}

/* ------------------------------------------------------------------ routes */

int mgr_vmu_route(mgr_req_t *rq, mgr_resp_t *rs)
{
    char query[1200], headers[256], v[32];
    vmuapi_req_t q;
    vmuapi_resp_t r;
    vmuapi_op_t op;
    int st, pending = 0, write = strcmp(rq->method, "GET") && strcmp(rq->method, "HEAD");
    const char *slot = rq->nseg > 2 ? rq->seg[2] : "";
    char *body = NULL;
    size_t len;
    init();
    /* spec parameters -> savemgr's */
    snprintf(query, sizeof query, "%s", rq->query);
    headers[0] = 0;
    if (rq->ifmatch[0]) snprintf(headers, sizeof headers, "If-Match: %s\r\n", rq->ifmatch);
    if (!strcmp(rq->method, "PUT") && rq->nseg >= 5 && !strcmp(rq->seg[3], "file")) {
        size_t l = strlen(headers);
        if (rq_query(rq, "type", v, sizeof v) > 0) l += (size_t)snprintf(headers + l, sizeof headers - l, "X-Vmu-Type: %s\r\n", v);
        if (rq_flag(rq, "protected")) l += (size_t)snprintf(headers + l, sizeof headers - l, "X-Vmu-Protected: 1\r\n");
        if (!rq_flag(rq, "overwrite")) strncat(query, query[0] ? "&overwrite=0" : "overwrite=0", sizeof query - strlen(query) - 1);
        if (!rq_flag(rq, "keep_date")) strncat(query, query[0] ? "&date=now" : "date=now", sizeof query - strlen(query) - 1);
    }
    memset(&q, 0, sizeof q);
    q.method = rq->method;
    q.path = rq->path;
    q.query = query;
    q.headers = headers;
    q.body = rq->body;
    q.body_len = rq->blen;
    mx_lock(&m_api);
    if (!vmuapi_handle(&q, &r)) { mx_unlock(&m_api); rs_err(rs, 404, "not_found", "no such VMU path"); return 1; }
    st = r.status;
    len = r.len;
    body = (char *)malloc(len + 1);
    if (body) { memcpy(body, r.body, len); body[len] = 0; }
    if (st == 202 && vmuapi_pending(&op)) { s_op = op; pending = 1; }
    if (st == 202 && !pending) {            /* parked but already gone (its own timeout): nothing was written */
        mx_unlock(&m_api);
        free(body);
        rs_err(rs, 409, "busy", "the VMU write could not be held for the DC's approval; send it again");
        return 1;
    }
    if (st < 400 && !pending) {
        if (!body) { mx_unlock(&m_api); rs_err(rs, 500, "internal", "out of memory"); return 1; }
        if (write) {
            /* nothing changed (savemgr answers 200 with the op): the result shape */
            char etag[16] = "", name[16] = "";
            jw_t *j = rs_json(rs, 200);
            jr_str(body, len, "etag", etag, sizeof etag);
            jr_str(body, len, "name", name, sizeof name);
            jw_str(j, "slot", slot);
            jw_str(j, "etag", etag);
            if (name[0]) jw_str(j, "name", name);
            jw_int(j, "blocks", 0);
        } else {
            rs_json(rs, st);
            rs->jw.depth = 0;
            buf_reset(&rs->body);
            if (r.ctype && strncmp(r.ctype, "application/json", 16)) {
                rs->bin = (uint8_t *)body;
                rs->binlen = (uint32_t)len;
                body = NULL;
                rs->ctype = "application/octet-stream";
            } else {
                buf_put(&rs->body, body, len);
            }
            rs_header(rs, "%s", r.headers);
        }
        mx_unlock(&m_api);
        free(body);
        return 1;
    }
    mx_unlock(&m_api);
    if (st >= 400) { translate_error(rs, st, body ? body : "", body ? len : 0, slot); free(body); return 1; }
    free(body);
    /* a write parked for the DC's A */
    {
        char prompt[100], opname[24];
        snprintf(opname, sizeof opname, "vmu.%s", vmuapi_op_name(op.kind));
        prompt_of(&op, prompt, sizeof prompt);
        if (g_mgr.allow_all) {                 /* START on the DC: write now, answer like an unparked request */
            char *res = NULL, *err = NULL;
            int status = 500;
            vmu_exec(op.id, &status, &res, &err);
            rs_json(rs, status);
            rs->jw.depth = 0;
            buf_reset(&rs->body);
            buf_puts(&rs->body, res ? res : err ? err : "{}");
            free(res);
            free(err);
            return 1;
        }
        if (mgr_approval_external(rs, opname, prompt, vmu_exec, vmu_deny, op.id) != 0) vmuapi_deny(op.id);
    }
    return 1;
}

void mgr_vmu_info_json(jw_t *j, const char *key)
{
    vmuapi_resp_t r;
    const char *p, *e;
    init();
    mx_lock(&m_api);
    vmuapi_info(NULL, &r);
    p = r.body ? strstr((const char *)r.body, "\"slots\":") : NULL;
    e = r.body ? strrchr((const char *)r.body, ']') : NULL;
    if (p && e && e > p) {
        mgr_buf_t b;
        char *s;
        buf_init(&b);
        buf_put(&b, p + 8, (size_t)(e - (p + 8)) + 1);
        s = buf_steal(&b);
        jw_raw(j, key, s);
        free(s);
    } else {
        jw_arr(j, key);
        jw_end(j);
    }
    mx_unlock(&m_api);
}

/* the screen's VMU row (g_st): which slots hold a VMU, "!" after one whose last read failed */
static char s_status[64] = "VMU: -";

void mgr_vmu_status_line(char *out, size_t n)
{
    lock_st();
    snprintf(out, n, "%s", s_status);
    unlock_st();
}

static void status_update(void)
{
    char t[64];
    size_t l = (size_t)snprintf(t, sizeof t, "VMU:");
    int any = 0, bad = 0;
    for (int s = 0; s < VMUAPI_SLOTS; s++) {
        int present = 0, have = 0, un;
        uint32_t crc = 0;
        vmuplat_state(s, &present, &have, &crc);
        if (!present) continue;
        un = vmuplat_unreadable(s);
        l += (size_t)snprintf(t + l, sizeof t - l, " %c%c%s", 'A' + s / 2, '1' + s % 2, un ? "!" : "");
        any = 1;
        bad |= un;
    }
    if (!any) snprintf(t + l, sizeof t - l, " none");
    else if (bad) snprintf(t + l, sizeof t - l, " (!=bad)");
    lock_st();
    snprintf(s_status, sizeof s_status, "%s", t);
    unlock_st();
}

/* the worker, twice a second: VMUs plugged in / out -> "vmu" events, and the screen's row.  Never the UI thread: the
   store's lock is held while a VMU is read (seconds) */
void mgr_vmu_poll(void)
{
    uint32_t ch;
    init();
    ch = vmuplat_poll();
    status_update();
    if (!ch) return;
    for (int s = 0; s < VMUAPI_SLOTS; s++)
        if (ch & (1u << s)) vmu_event(s);
    vmuapi_notify();
}
