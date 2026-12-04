/* vmuapi — VMU の HTTP API (説明は vmuapi.h) */
#include "vmuapi.h"
#include "vmucore.h"
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *slot_names[VMUAPI_SLOTS] = { "a1", "a2", "b1", "b2", "c1", "c2", "d1", "d2" };

const char *vmuapi_slot_name(int s) { return s >= 0 && s < VMUAPI_SLOTS ? slot_names[s] : "--"; }

const char *vmuapi_op_name(int kind) {
    switch(kind) {
        case VMUAPI_OP_PUT_FILE: return "put_file";
        case VMUAPI_OP_DELETE: return "delete";
        case VMUAPI_OP_IMAGE: return "put_image";
        case VMUAPI_OP_COPY: return "copy";
        default: return "?";
    }
}

static const char *state_name(int st) {
    switch(st) {
        case VMUAPI_PENDING: return "pending";
        case VMUAPI_RUNNING: return "running";
        case VMUAPI_DONE: return "done";
        case VMUAPI_DENIED: return "denied";
        case VMUAPI_TIMEOUT: return "timeout";
        case VMUAPI_FAILED: return "failed";
        default: return "?";
    }
}

static uint8_t img[VMU_IMAGE_SIZE];           /* 今のイメージ (要求ごとに読む) */
static uint8_t src_img[VMU_IMAGE_SIZE];       /* copy の元 */
static uint8_t new_img[VMU_IMAGE_SIZE];       /* 許可待ちの新しいイメージ */
static uint8_t file_buf[VMU_IMAGE_SIZE + 64];
static char body[160 * 1024];                 /* JSON の組み立て */
static size_t body_len;
static int body_overflow;

/* ---------------- 許可待ちの表 ---------------- */

#define HISTORY 8
static vmuapi_op_t ops[HISTORY];   /* 最近の操作 (id % HISTORY の位置) */
static unsigned next_id = 1;
static unsigned active_id;         /* 許可待ち / 書き込み中の id (0 = なし) */
static int building;               /* HTTP のスレッドが new_img を組み立て中 */
static int allow_all;
static uint32_t timeout_ms = VMUAPI_DEFAULT_TIMEOUT_MS;
static unsigned seq = 1;           /* 何か変わるたびに増える (/api/events?since=) */

static vmuapi_op_t *op_by_id(unsigned id) {
    vmuapi_op_t *o = &ops[id % HISTORY];
    return id && o->id == id ? o : NULL;
}

/* 鍵をかけて呼ぶ */
static void expire_locked(void) {
    vmuapi_op_t *o = op_by_id(active_id);
    if(o && o->state == VMUAPI_PENDING && vmuapi_now_ms() - o->created_ms >= timeout_ms) {
        o->state = VMUAPI_TIMEOUT;
        o->status = 408;
        snprintf(o->error, sizeof(o->error), "not approved on the Dreamcast in time");
        active_id = 0;
        seq++;
    }
}

int vmuapi_pending(vmuapi_op_t *out) {
    int r = 0;
    vmuapi_lock();
    expire_locked();
    vmuapi_op_t *o = op_by_id(active_id);
    if(o && o->state == VMUAPI_PENDING) {
        if(out) *out = *o;
        r = 1;
    }
    vmuapi_unlock();
    return r;
}

uint32_t vmuapi_timeout_left_ms(const vmuapi_op_t *op) {
    uint64_t el = vmuapi_now_ms() - op->created_ms;
    return el >= timeout_ms ? 0 : (uint32_t)(timeout_ms - el);
}

const uint8_t *vmuapi_begin(unsigned id) {
    const uint8_t *r = NULL;
    vmuapi_lock();
    expire_locked();
    vmuapi_op_t *o = op_by_id(id);
    if(o && id == active_id && o->state == VMUAPI_PENDING) {
        o->state = VMUAPI_RUNNING;
        seq++;
        r = new_img;
    }
    vmuapi_unlock();
    return r;
}

void vmuapi_finish(unsigned id, int status, int blocks, uint32_t new_crc, const char *error) {
    vmuapi_lock();
    vmuapi_op_t *o = op_by_id(id);
    if(o && o->state == VMUAPI_RUNNING) {
        o->state = status == 200 ? VMUAPI_DONE : VMUAPI_FAILED;
        o->status = status;
        o->blocks = blocks;
        o->new_crc = new_crc;
        snprintf(o->error, sizeof(o->error), "%s", error ? error : "");
        if(active_id == id) active_id = 0;
        seq++;
    }
    vmuapi_unlock();
}

void vmuapi_deny(unsigned id) {
    vmuapi_lock();
    vmuapi_op_t *o = op_by_id(id);
    if(o && o->state == VMUAPI_PENDING) {
        o->state = VMUAPI_DENIED;
        o->status = 403;
        snprintf(o->error, sizeof(o->error), "denied on the Dreamcast");
        if(active_id == id) active_id = 0;
        seq++;
    }
    vmuapi_unlock();
}

void vmuapi_set_allow_all(int on) {
    vmuapi_lock();
    if(allow_all != !!on) seq++;
    allow_all = !!on;
    vmuapi_unlock();
}

int vmuapi_allow_all(void) { return allow_all; }

void vmuapi_set_timeout_ms(uint32_t ms) { timeout_ms = ms; }

void vmuapi_notify(void) {
    vmuapi_lock();
    seq++;
    vmuapi_unlock();
}

/* ---------------- JSON ---------------- */

static void out(const char *fmt, ...) {
    va_list ap;
    if(body_len >= sizeof(body) - 1) { body_overflow = 1; return; }
    va_start(ap, fmt);
    int n = vsnprintf(body + body_len, sizeof(body) - body_len, fmt, ap);
    va_end(ap);
    if(n < 0 || (size_t)n >= sizeof(body) - body_len) { body_overflow = 1; body_len = sizeof(body) - 1; }
    else body_len += (size_t)n;
}

/* 文字列 (バイト列) を JSON に。0x80 以上は \u00XX (Latin-1 として) */
static void out_str(const char *s, size_t n) {
    out("\"");
    for(size_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        if(c == '"' || c == '\\') out("\\%c", c);
        else if(c < 0x20 || c >= 0x7f) out("\\u%04x", c);
        else out("%c", c);
    }
    out("\"");
}

static void out_hex(const char *s) {
    out("\"");
    for(const unsigned char *p = (const unsigned char *)s; *p; p++) out("%02x", *p);
    out("\"");
}

/* 日時を "YYYY-MM-DDTHH:MM:SS" で。BCD でない書き方 (KOS で作ったセーブの "19fe" など) は vc_decode_timestamp が直し、
 * 読めなければ null */
static void out_date(const uint8_t *ts) {
    int v[6];
    if(vc_decode_timestamp(ts, v) <= 0) { out("null"); return; }
    out("\"%04d-%02d-%02dT%02d:%02d:%02d\"", v[0], v[1], v[2], v[3], v[4], v[5]);
}

static void begin_json(void) { body_len = 0; body_overflow = 0; }

static void reply(vmuapi_resp_t *r, int status, const char *ctype, const void *data, size_t len) {
    r->status = status;
    r->ctype = ctype;
    r->body = data;
    r->len = len;
}

static void reply_json(vmuapi_resp_t *r, int status) { reply(r, status, "application/json", body, body_len); }

static void add_header(vmuapi_resp_t *r, const char *fmt, ...) {
    size_t n = strlen(r->headers);
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(r->headers + n, sizeof(r->headers) - n, fmt, ap);
    va_end(ap);
}

static void error_code(vmuapi_resp_t *r, int status, const char *code, const char *msg) {
    begin_json();
    out("{\"error\":");
    out_str(msg, strlen(msg));
    if(code) out(",\"code\":\"%s\"", code);
    out("}\n");
    reply_json(r, status);
}

static void error_json(vmuapi_resp_t *r, int status, const char *msg) { error_code(r, status, NULL, msg); }

static void out_op(const vmuapi_op_t *o) {
    out("{\"id\":%u,\"op\":\"%s\",\"slot\":\"%s\",\"state\":\"%s\",\"status\":%d", o->id, vmuapi_op_name(o->kind),
        vmuapi_slot_name(o->slot), state_name(o->state), o->status);
    if(o->src_slot >= 0) out(",\"from\":\"%s\"", vmuapi_slot_name(o->src_slot));
    if(o->name[0]) { out(",\"name\":"); out_str(o->name, strlen(o->name)); }
    if(o->kind == VMUAPI_OP_COPY) out(",\"files\":%d,\"skipped\":%d", o->files, o->skipped);
    out(",\"protected\":%s,\"overwrite\":%s,\"blocks\":%d,\"etag\":\"%08lx\"", o->copy_protected ? "true" : "false",
        o->overwrite ? "true" : "false", o->blocks, (unsigned long)o->base_crc);
    if(o->state == VMUAPI_DONE) out(",\"newEtag\":\"%08lx\"", (unsigned long)o->new_crc);
    if(o->state == VMUAPI_PENDING) out(",\"timeoutMs\":%lu", (unsigned long)vmuapi_timeout_left_ms(o));
    if(o->error[0]) { out(",\"error\":"); out_str(o->error, strlen(o->error)); }
    out("}");
}

/* ---------------- 要求の解釈 ---------------- */

static int hexval(int c) {
    if(c >= '0' && c <= '9') return c - '0';
    if(c >= 'a' && c <= 'f') return c - 'a' + 10;
    if(c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

/* %XX と + を戻す */
static void url_decode(char *s) {
    char *o = s;
    for(char *p = s; *p; p++) {
        if(*p == '%' && hexval(p[1]) >= 0 && hexval(p[2]) >= 0) { *o++ = (char)(hexval(p[1]) * 16 + hexval(p[2])); p += 2; }
        else if(*p == '+') *o++ = ' ';
        else *o++ = *p;
    }
    *o = 0;
}

static int slot_index(const char *s, size_t n) {
    for(int i = 0; i < VMUAPI_SLOTS; i++)
        if(n == 2 && (s[0] | 32) == slot_names[i][0] && s[1] == slot_names[i][1]) return i;
    return -1;
}

static const char *query_value(const char *query, const char *key, char *buf, size_t n) {
    size_t kl = strlen(key);
    for(const char *p = query; p && *p;) {
        if(!strncmp(p, key, kl) && p[kl] == '=') {
            const char *v = p + kl + 1;
            size_t len = strcspn(v, "&");
            if(len >= n) len = n - 1;
            memcpy(buf, v, len);
            buf[len] = 0;
            url_decode(buf);
            return buf;
        }
        p = strchr(p, '&');
        if(p) p++;
    }
    return NULL;
}

static int lower(int c) { return c >= 'A' && c <= 'Z' ? c + 32 : c; }

/* ヘッダの値 (前後の空白を除く)。なければ NULL */
static const char *header_value(const char *headers, const char *name, char *buf, size_t n) {
    size_t nl = strlen(name);
    for(const char *p = headers; p && *p;) {
        size_t i = 0;
        while(i < nl && p[i] && lower((unsigned char)p[i]) == lower((unsigned char)name[i])) i++;
        if(i == nl && p[i] == ':') {
            const char *v = p + nl + 1;
            while(*v == ' ' || *v == '\t') v++;
            size_t len = strcspn(v, "\r\n");
            while(len > 0 && (v[len - 1] == ' ' || v[len - 1] == '\t')) len--;
            if(len >= n) len = n - 1;
            memcpy(buf, v, len);
            buf[len] = 0;
            return buf;
        }
        p = strchr(p, '\n');
        if(p) p++;
    }
    return NULL;
}

/* If-Match の値を CRC に。"..." / W/"..." のどちらも。1 = 読めた */
static int parse_etag(const char *v, uint32_t *crc) {
    if(!strncmp(v, "W/", 2)) v += 2;
    if(*v == '"') v++;
    uint32_t c = 0;
    int n = 0;
    for(; hexval((unsigned char)*v) >= 0 && n < 9; v++, n++) c = c * 16 + (uint32_t)hexval((unsigned char)*v);
    if(n != 8) return 0;
    *crc = c;
    return 1;
}

static int changed_blocks(const uint8_t *a, const uint8_t *b) {
    int n = 0;
    for(int i = 0; i < VMU_BLOCK_COUNT; i++) n += memcmp(a + i * VMU_BLOCK_SIZE, b + i * VMU_BLOCK_SIZE, VMU_BLOCK_SIZE) != 0;
    return n;
}

/* ---------------- 読む API ---------------- */

/* スロットを読む。失敗したら答えを入れて -1 */
static int load_for(vmuapi_resp_t *r, int s, vmuapi_slot_t *si) {
    int rr = vmuapi_slot(s, si, img);
    if(!si->present) { error_code(r, 404, "no_vmu", "no VMU in this slot"); return -1; }
    if(rr != 0 || !si->readable) { error_code(r, 503, "unreadable", "cannot read this VMU"); return -1; }
    return 0;
}

static void slots_json(void) {
    out("\"slots\":[");
    for(int s = 0; s < VMUAPI_SLOTS; s++) {
        vmuapi_slot_t si;
        int r = vmuapi_slot(s, &si, img);
        out("%s{\"slot\":\"%s\",\"present\":%s", s ? "," : "", slot_names[s], si.present ? "true" : "false");
        if(si.present) {
            out(",\"readable\":%s", r == 0 && si.readable ? "true" : "false");
            if(r == 0 && si.readable) {
                vmuapi_core_lock();
                int fmt = vc_root_ok(img);
                vc_root_t root;
                vc_get_root(img, &root);
                out(",\"formatted\":%s,\"etag\":\"%08lx\",\"volume\":\"", fmt ? "true" : "false", (unsigned long)si.crc);
                for(int i = 0; i < 8; i++) out("%02x", root.timestamp[i]);
                out("\"");
                if(fmt) out(",\"free\":%d,\"files\":%d", vc_free_count(img), vc_list(img, NULL, 0));
                vmuapi_core_unlock();
            }
        }
        out("}");
    }
    out("]");
}

void vmuapi_info(const char *head, vmuapi_resp_t *resp) {
    memset(resp, 0, sizeof(*resp));
    begin_json();
    out("{%s%s\"writable\":true,\"allowAll\":%s,", head ? head : "", head && *head ? "," : "", allow_all ? "true" : "false");
    slots_json();
    out("}\n");
    reply_json(resp, 200);
}

static void api_list(vmuapi_resp_t *r, int s) {
    static vc_entry_t list[VMU_MAX_FILES];
    vmuapi_slot_t si;
    if(load_for(r, s, &si) < 0) return;
    add_header(r, "ETag: \"%08lx\"\r\n", (unsigned long)si.crc);
    vmuapi_core_lock();
    int fmt = vc_root_ok(img);
    begin_json();
    out("{\"slot\":\"%s\",\"etag\":\"%08lx\",\"formatted\":%s", slot_names[s], (unsigned long)si.crc, fmt ? "true" : "false");
    if(!fmt) { out(",\"files\":[]}\n"); vmuapi_core_unlock(); reply_json(r, 200); return; }
    int n = vc_list(img, list, VMU_MAX_FILES);
    if(n > VMU_MAX_FILES) n = VMU_MAX_FILES;
    out(",\"free\":%d,\"files\":[", vc_free_count(img));
    for(int i = 0; i < n; i++) {
        vc_entry_t *e = &list[i];
        vms_header_t h;
        out("%s{\"dirSlot\":%d,\"name\":", i ? "," : "", e->slot);
        out_str(e->name, e->name_len);
        out(",\"type\":\"%s\",\"typeByte\":%d,\"protected\":%s,\"firstBlock\":%d,\"blocks\":%d,\"headerOffset\":%d,\"date\":",
            e->type == VMU_FILE_GAME ? "game" : e->type == VMU_FILE_DATA ? "data" : "other", e->type,
            e->copy_protected ? "true" : "false", e->first_block, e->size_blocks, e->header_offset);
        out_date(e->timestamp);
        out(",\"fragmented\":%s", vc_fragmented(img, e->slot) ? "true" : "false");
        int len = vc_read_file(img, e, file_buf, sizeof(file_buf));
        if(len < 0) { out(",\"readable\":false}"); continue; }
        out(",\"readable\":true");
        if(vms_parse_header(file_buf, (size_t)len, vms_header_position(e), &h) && h.valid) {
            /* 説明は Shift-JIS なので 16 進で (descHex)。ASCII だけの人向けに desc も */
            out(",\"header\":true,\"desc\":");
            out_str(h.description, strlen(h.description));
            out(",\"descHex\":");
            out_hex(h.description);
            out(",\"longDesc\":");
            out_str(h.long_description, strlen(h.long_description));
            out(",\"longDescHex\":");
            out_hex(h.long_description);
            out(",\"appId\":");
            out_str(h.app_id, strlen(h.app_id));
            int crc_ok = vms_crc_range_valid(&h, (size_t)len) ? (vms_calc_crc(file_buf, &h) == h.crc ? 1 : 2) : 0;
            out(",\"icons\":%d,\"animSpeed\":%d,\"crc\":\"%s\"}", h.icon_count, h.anim_speed,
                crc_ok == 1 ? "ok" : crc_ok == 2 ? "bad" : "none");
        } else out(",\"header\":false}");
    }
    vmuapi_core_unlock();
    out("]}\n");
    if(body_overflow) { r->headers[0] = 0; error_json(r, 503, "listing too large"); return; }
    reply_json(r, 200);
}

static void api_image(vmuapi_resp_t *r, int s) {
    vmuapi_slot_t si;
    if(load_for(r, s, &si) < 0) return;
    add_header(r, "ETag: \"%08lx\"\r\nContent-Disposition: attachment; filename=\"vmu_%s.bin\"\r\n",
               (unsigned long)si.crc, slot_names[s]);
    reply(r, 200, "application/octet-stream", img, VMU_IMAGE_SIZE);
}

static void api_file(vmuapi_resp_t *r, int s, const char *name, const char *query) {
    vmuapi_slot_t si;
    vc_entry_t e;
    char fmt[8] = "raw", fname[40];
    if(load_for(r, s, &si) < 0) return;
    query_value(query, "fmt", fmt, sizeof(fmt));
    if(strcmp(fmt, "dci") && strcmp(fmt, "raw")) { error_json(r, 400, "fmt must be raw or dci"); return; }
    vmuapi_core_lock();
    int found = vc_root_ok(img) && vc_find(img, name, &e);
    int len = found ? vc_read_file(img, &e, file_buf, sizeof(file_buf)) : 0;
    vmuapi_core_unlock();
    if(!found) { error_code(r, 404, "not_found", "no such file"); return; }
    if(len < 0) { error_json(r, 503, "file is broken (FAT chain)"); return; }
    /* ファイル名に使えない文字は _ に */
    size_t k = 0;
    for(int i = 0; i < e.name_len && k < sizeof(fname) - 5; i++) {
        unsigned char c = (unsigned char)e.name[i];
        fname[k++] = (c > 0x20 && c < 0x7f && c != '"' && c != '\\' && c != '/') ? (char)c : '_';
    }
    fname[k] = 0;
    if(!strcmp(fmt, "dci")) {
        static uint8_t dci[VMU_IMAGE_SIZE + VMU_DIR_ENTRY];
        size_t n = vc_to_dci(&e, file_buf, (size_t)len, dci);
        add_header(r, "ETag: \"%08lx\"\r\nContent-Disposition: attachment; filename=\"%s.dci\"\r\n", (unsigned long)si.crc, fname);
        reply(r, 200, "application/octet-stream", dci, n);
    } else {
        add_header(r, "ETag: \"%08lx\"\r\nContent-Disposition: attachment; filename=\"%s.vms\"\r\n", (unsigned long)si.crc, fname);
        reply(r, 200, "application/octet-stream", file_buf, (size_t)len);
    }
}

static void api_check(vmuapi_resp_t *r, int s) {
    static vc_problem_t probs[256];
    static const char *codes[] = { "", "not_formatted", "root_position", "duplicate_name", "size_mismatch", "shared_block", "broken_chain" };
    vmuapi_slot_t si;
    if(load_for(r, s, &si) < 0) return;
    vmuapi_core_lock();
    int n = vc_check(img, probs, 256);
    begin_json();
    out("{\"slot\":\"%s\",\"etag\":\"%08lx\",\"count\":%d,\"problems\":[", slot_names[s], (unsigned long)si.crc, n);
    for(int i = 0; i < n && i < 256; i++) {
        int c = probs[i].code >= 1 && probs[i].code <= 6 ? probs[i].code : 6;
        out("%s{\"code\":\"%s\",\"dirSlot\":%d,\"a\":%d,\"b\":%d}", i ? "," : "", codes[c], probs[i].slot, probs[i].a, probs[i].b);
    }
    vmuapi_core_unlock();
    out("]}\n");
    reply_json(r, 200);
}

/* ---------------- 書く API ---------------- */

static const char *vc_code(int err) {
    switch(err) {
        case VMU_ERR_NOT_FORMATTED: return "not_formatted";
        case VMU_ERR_BAD_NAME: return "bad_name";
        case VMU_ERR_EMPTY: return "empty";
        case VMU_ERR_EXISTS: return "exists";
        case VMU_ERR_GAME_EXISTS: return "game_exists";
        case VMU_ERR_NO_GAME_SPACE: return "no_game_space";
        case VMU_ERR_NO_SPACE: return "no_space";
        case VMU_ERR_DIR_FULL: return "dir_full";
        case VMU_ERR_BROKEN_CHAIN: return "broken_chain";
        case VMU_ERR_NOT_FOUND: return "not_found";
        case VMU_ERR_TOO_BIG: return "too_big";
        case VMU_ERR_BAD_DCI: return "bad_dci";
        default: return "error";
    }
}

static int vc_status(int err) {
    switch(err) {
        case VMU_ERR_BAD_NAME: case VMU_ERR_EMPTY: case VMU_ERR_BAD_DCI: return 400;
        case VMU_ERR_NOT_FOUND: return 404;
        case VMU_ERR_TOO_BIG: return 413;
        default: return 409;
    }
}

static void vc_error(vmuapi_resp_t *r, int err) { error_code(r, vc_status(err), vc_code(err), vmucore_strerror(err)); }

/* 書き込みを始める: 許可待ちが空いているか確かめて予約する。0 = 予約できた */
static int reserve(vmuapi_resp_t *r) {
    vmuapi_lock();
    expire_locked();
    int busy = active_id != 0 || building;
    unsigned id = active_id;
    if(!busy) building = 1;
    vmuapi_unlock();
    if(busy) {
        begin_json();
        out("{\"error\":\"another write is waiting for approval on the Dreamcast\",\"code\":\"busy\",\"id\":%u}\n", id);
        reply_json(r, 409);
        return -1;
    }
    return 0;
}

static void release(void) {
    vmuapi_lock();
    building = 0;
    vmuapi_unlock();
}

/* 書き先を読み、If-Match と比べる。0 = 進めてよい (img に今のイメージ) */
static int precondition(vmuapi_resp_t *r, const vmuapi_req_t *q, int s, int required, vmuapi_slot_t *si) {
    char v[64];
    uint32_t want;
    if(load_for(r, s, si) < 0) return -1;
    if(!header_value(q->headers, "If-Match", v, sizeof(v))) {
        if(!required) return 0;
        error_code(r, 428, "if_match_required", "If-Match (the ETag from GET) is required for writes");
        return -1;
    }
    if(!parse_etag(v, &want) || want != si->crc) {
        begin_json();
        out("{\"error\":\"the VMU has changed (ETag does not match)\",\"code\":\"etag_mismatch\",\"etag\":\"%08lx\"}\n", (unsigned long)si->crc);
        add_header(r, "ETag: \"%08lx\"\r\n", (unsigned long)si->crc);
        reply_json(r, 412);
        return -1;
    }
    return 0;
}

/* new_img ができたので許可待ちにする (変わらなければすぐ 200) */
static void submit(vmuapi_resp_t *r, vmuapi_op_t *o) {
    o->blocks = changed_blocks(img, new_img);
    if(o->blocks == 0) {
        release();
        o->id = 0;
        o->state = VMUAPI_DONE;
        o->status = 200;
        o->new_crc = o->base_crc;
        begin_json();
        out_op(o);
        out("\n");
        reply_json(r, 200);
        return;
    }
    vmuapi_lock();
    o->id = next_id++;
    if(next_id == 0) next_id = 1;
    o->state = VMUAPI_PENDING;
    o->status = 202;
    o->created_ms = vmuapi_now_ms();
    ops[o->id % HISTORY] = *o;
    active_id = o->id;
    building = 0;
    seq++;
    begin_json();
    out_op(o);
    out("\n");
    vmuapi_unlock();
    add_header(r, "Location: /api/events?id=%u\r\n", o->id);
    reply_json(r, 202);
}

static void new_op(vmuapi_op_t *o, int kind, int s, uint32_t base) {
    memset(o, 0, sizeof(*o));
    o->kind = kind;
    o->slot = s;
    o->src_slot = -1;
    o->base_crc = base;
}

static int parse_bcd16(const char *s, uint8_t ts[8]) {
    if(strlen(s) != 16) return 0;
    for(int i = 0; i < 8; i++) {
        int a = hexval((unsigned char)s[i * 2]), b = hexval((unsigned char)s[i * 2 + 1]);
        if(a < 0 || b < 0) return 0;
        ts[i] = (uint8_t)(a * 16 + b);
    }
    return 1;
}

/* PUT /api/vmu/{slot}/file/{name}
 *   本文が DCI (?fmt=dci か Content-Type: application/x-dci): 種類・コピー禁止・日付・ヘッダ位置は DCI のもの
 *   本文が生データ (既定): X-Vmu-Type: data|game、X-Vmu-Protected: 0|1、X-Vmu-Header-Offset、X-Vmu-Date (BCD 16 桁)
 *   ?date=now で日付を DC の時計に、?overwrite=0 で同じ名前があれば 409 */
static void api_put_file(vmuapi_resp_t *r, const vmuapi_req_t *q, int s, const char *name) {
    static uint8_t data[VMU_IMAGE_SIZE];
    char v[64], fmt[8] = "", tmp[8];
    vmuapi_slot_t si;
    vmuapi_op_t o;
    uint8_t type = VMU_FILE_DATA, ts[8];
    int prot = 0;
    uint16_t hdr = 0;
    size_t len = q->body_len;
    const uint8_t *src = q->body;

    query_value(q->query, "fmt", fmt, sizeof(fmt));
    int is_dci = !strcmp(fmt, "dci") || (header_value(q->headers, "Content-Type", v, sizeof(v)) && strstr(v, "x-dci"));
    vmuapi_timestamp(ts);
    if(is_dci) {
        vc_dci_t d;
        int e = vc_parse_dci(q->body, q->body_len, &d);
        if(e < 0) { vc_error(r, e); return; }
        type = d.type;
        prot = d.copy_protected;
        hdr = d.header_offset;
        len = (size_t)d.size_blocks * VMU_BLOCK_SIZE;
        if(len > sizeof(data)) { vc_error(r, VMU_ERR_TOO_BIG); return; }
        vc_swap32(d.swapped, data, len);
        src = data;
        if(!(query_value(q->query, "date", tmp, sizeof(tmp)) && !strcmp(tmp, "now"))) memcpy(ts, d.timestamp, 8);
    } else {
        if(header_value(q->headers, "X-Vmu-Type", v, sizeof(v))) {
            if(!strcmp(v, "game")) type = VMU_FILE_GAME;
            else if(strcmp(v, "data")) { error_code(r, 400, "bad_type", "X-Vmu-Type must be data or game"); return; }
        }
        hdr = type == VMU_FILE_GAME ? 1 : 0;
        if(header_value(q->headers, "X-Vmu-Protected", v, sizeof(v))) prot = !strcmp(v, "1") || !strcmp(v, "true");
        if(header_value(q->headers, "X-Vmu-Header-Offset", v, sizeof(v))) hdr = (uint16_t)atoi(v);
        if(header_value(q->headers, "X-Vmu-Date", v, sizeof(v)) && strcmp(v, "now") && !parse_bcd16(v, ts)) {
            error_code(r, 400, "bad_date", "X-Vmu-Date must be 16 hex digits (BCD) or now");
            return;
        }
    }
    if(type != VMU_FILE_DATA && type != VMU_FILE_GAME) { error_code(r, 400, "bad_type", "file type must be data (0x33) or game (0xcc)"); return; }
    if(len == 0) { vc_error(r, VMU_ERR_EMPTY); return; }
    if(len > VMU_IMAGE_SIZE) { vc_error(r, VMU_ERR_TOO_BIG); return; }
    int overwrite = !(query_value(q->query, "overwrite", tmp, sizeof(tmp)) && !strcmp(tmp, "0"));

    if(reserve(r) < 0) return;
    if(precondition(r, q, s, 1, &si) < 0) { release(); return; }
    new_op(&o, VMUAPI_OP_PUT_FILE, s, si.crc);
    vmuapi_core_lock();
    int exists = vc_root_ok(img) && vc_find(img, name, NULL);
    memcpy(new_img, img, VMU_IMAGE_SIZE);
    int e = vc_write_file(new_img, name, src, len, type, prot, ts, hdr, overwrite);
    vmuapi_core_unlock();
    if(e < 0) { release(); vc_error(r, e); return; }
    snprintf(o.name, sizeof(o.name), "%.12s", name);
    o.copy_protected = prot;
    o.overwrite = exists;
    submit(r, &o);
}

static void api_delete(vmuapi_resp_t *r, const vmuapi_req_t *q, int s, const char *name) {
    vmuapi_slot_t si;
    vmuapi_op_t o;
    vc_entry_t e;
    if(reserve(r) < 0) return;
    if(precondition(r, q, s, 1, &si) < 0) { release(); return; }
    vmuapi_core_lock();
    int found = vc_root_ok(img) && vc_find(img, name, &e);
    int err = VMU_ERR_NOT_FOUND;
    if(found) {
        memcpy(new_img, img, VMU_IMAGE_SIZE);
        err = vc_delete_file(new_img, e.slot);
    }
    vmuapi_core_unlock();
    if(err < 0) { release(); vc_error(r, err); return; }
    new_op(&o, VMUAPI_OP_DELETE, s, si.crc);
    snprintf(o.name, sizeof(o.name), "%.*s", e.name_len, e.name);
    o.copy_protected = e.copy_protected;
    submit(r, &o);
}

/* PUT /api/vmu/{slot}/image: 128KB をそのまま (PC のバックアップから戻す。コピー禁止のファイルも戻してよい) */
static void api_put_image(vmuapi_resp_t *r, const vmuapi_req_t *q, int s) {
    vmuapi_slot_t si;
    vmuapi_op_t o;
    if(q->body_len != VMU_IMAGE_SIZE) { error_code(r, 400, "bad_size", "the image must be exactly 131072 bytes"); return; }
    if(reserve(r) < 0) return;
    if(precondition(r, q, s, 1, &si) < 0) { release(); return; }
    memcpy(new_img, q->body, VMU_IMAGE_SIZE);
    new_op(&o, VMUAPI_OP_IMAGE, s, si.crc);
    submit(r, &o);
}

/* JSON から "key":"文字列" を読む (\" \\ \uXXXX)。p の後ろで最初に見つかったもの。次の位置 or NULL */
static const char *json_string(const char *p, char *buf, size_t n) {
    p = strchr(p, '"');
    if(!p) return NULL;
    size_t k = 0;
    for(p++; *p && *p != '"'; p++) {
        int c = (unsigned char)*p;
        if(c == '\\' && p[1]) {
            p++;
            if(*p == 'u' && hexval(p[1]) >= 0 && hexval(p[2]) >= 0 && hexval(p[3]) >= 0 && hexval(p[4]) >= 0) {
                c = (hexval(p[1]) << 12) | (hexval(p[2]) << 8) | (hexval(p[3]) << 4) | hexval(p[4]);
                p += 4;
            } else c = (unsigned char)*p;
        }
        if(k + 1 < n) buf[k++] = (char)c;
    }
    buf[k] = 0;
    return *p ? p + 1 : NULL;
}

/* POST /api/vmu/{from}/copy  {"to":"b1","names":["A","B"]}。names を省くと丸ごと (コピー禁止のファイルは写さない)。
 * コピー禁止のファイルを名前で指定すると 403 (本体と同じく VMU どうしではコピーしない)。If-Match は書き先の版 (任意) */
static void api_copy(vmuapi_resp_t *r, const vmuapi_req_t *q, int from) {
    static char json[2048];
    static char names[16][VMU_NAME_LEN + 4];
    static vc_entry_t list[VMU_MAX_FILES];
    char to[8] = "";
    int nn = 0, whole = 1;
    size_t jl = q->body_len < sizeof(json) - 1 ? q->body_len : sizeof(json) - 1;
    memcpy(json, q->body, jl);
    json[jl] = 0;
    const char *p = strstr(json, "\"to\"");
    if(p) json_string(p + 4, to, sizeof(to));
    int dst = slot_index(to, strlen(to));
    if(dst < 0 || dst == from) { error_code(r, 400, "bad_to", "\"to\" must be another slot (a1..d2)"); return; }
    p = strstr(json, "\"names\"");
    if(p && (p = strchr(p, '[')) != NULL) {
        whole = 0;
        const char *end = strchr(p, ']');
        while(p && end && nn < 16) {
            const char *qt = strchr(p, '"');
            if(!qt || qt > end) break;
            p = json_string(p, names[nn], sizeof(names[nn]));
            nn++;
        }
        if(nn == 0) { error_code(r, 400, "bad_names", "\"names\" is empty"); return; }
    }

    vmuapi_slot_t si, ss;
    vmuapi_op_t o;
    if(reserve(r) < 0) return;
    if(load_for(r, from, &ss) < 0) { release(); return; }
    memcpy(src_img, img, VMU_IMAGE_SIZE);
    if(precondition(r, q, dst, 0, &si) < 0) { release(); return; }
    new_op(&o, VMUAPI_OP_COPY, dst, si.crc);
    o.src_slot = from;
    int err = 0;
    vmuapi_core_lock();
    if(!vc_root_ok(src_img) || !vc_root_ok(img)) err = VMU_ERR_NOT_FORMATTED;
    else if(whole) {
        /* 丸ごと: 元をそのまま写し、コピー禁止のファイルを消す (DC の画面の「丸ごと」と同じ) */
        memcpy(new_img, src_img, VMU_IMAGE_SIZE);
        int n = vc_list(new_img, list, VMU_MAX_FILES);
        for(int i = 0; i < n && i < VMU_MAX_FILES; i++) {
            if(list[i].copy_protected && vc_delete_file(new_img, list[i].slot) == 0) o.skipped++;
            else o.files++;
        }
    } else {
        memcpy(new_img, img, VMU_IMAGE_SIZE);
        for(int i = 0; i < nn && !err; i++) {
            vc_entry_t e;
            if(!vc_find(src_img, names[i], &e)) { err = VMU_ERR_NOT_FOUND; break; }
            if(e.copy_protected) { err = 1; snprintf(o.name, sizeof(o.name), "%.12s", e.name); break; }
            int len = vc_read_file(src_img, &e, file_buf, sizeof(file_buf));
            if(len < 0) { err = len; break; }
            int ow = vc_find(new_img, e.name, NULL);
            int w = vc_write_file(new_img, e.name, file_buf, (size_t)len, e.type, 0, e.timestamp, e.header_offset, 1);
            if(w < 0) { err = w; break; }
            o.overwrite |= ow;
            o.files++;
            if(i == 0) snprintf(o.name, sizeof(o.name), "%.12s", e.name);
        }
    }
    vmuapi_core_unlock();
    if(err == 1) { release(); error_code(r, 403, "copy_protected", "this file is copy protected (no VMU to VMU copy)"); return; }
    if(err < 0) { release(); vc_error(r, err); return; }
    submit(r, &o);
}

/* ---------------- 待つ ---------------- */

/* GET /api/events?id=N&wait=ms : 操作 N の様子 (待ちか書き込み中なら wait まで待つ)
 * GET /api/events?since=S&wait=ms : seq が S より大きくなるまで待ち、許可待ちと最近の操作を返す */
static void api_events(vmuapi_resp_t *r, const char *query) {
    char v[16];
    long wait = query_value(query, "wait", v, sizeof(v)) ? atol(v) : 0;
    if(wait < 0) wait = 0;
    if(wait > VMUAPI_MAX_WAIT_MS) wait = VMUAPI_MAX_WAIT_MS;
    uint64_t end = vmuapi_now_ms() + (uint64_t)wait;
    if(query_value(query, "id", v, sizeof(v))) {
        unsigned id = (unsigned)strtoul(v, NULL, 10);
        for(;;) {
            vmuapi_lock();
            expire_locked();
            vmuapi_op_t *o = op_by_id(id);
            if(!o) { vmuapi_unlock(); error_code(r, 404, "unknown_id", "no such request (too old?)"); return; }
            if((o->state != VMUAPI_PENDING && o->state != VMUAPI_RUNNING) || vmuapi_now_ms() >= end) {
                begin_json();
                out_op(o);
                out("\n");
                vmuapi_unlock();
                reply_json(r, 200);
                return;
            }
            vmuapi_unlock();
            vmuapi_sleep_ms(50);
        }
    }
    unsigned since = query_value(query, "since", v, sizeof(v)) ? (unsigned)strtoul(v, NULL, 10) : 0;
    for(;;) {
        vmuapi_lock();
        expire_locked();
        if(seq > since || vmuapi_now_ms() >= end) {
            begin_json();
            out("{\"seq\":%u,\"allowAll\":%s,\"pending\":", seq, allow_all ? "true" : "false");
            vmuapi_op_t *a = op_by_id(active_id);
            if(a) out_op(a);
            else out("null");
            out(",\"ops\":[");
            int first = 1;
            unsigned lo = next_id > HISTORY ? next_id - HISTORY : 1;
            for(unsigned id = lo; id < next_id; id++) {
                vmuapi_op_t *o = op_by_id(id);
                if(!o) continue;
                out("%s", first ? "" : ",");
                out_op(o);
                first = 0;
            }
            out("]}\n");
            vmuapi_unlock();
            reply_json(r, 200);
            return;
        }
        vmuapi_unlock();
        vmuapi_sleep_ms(50);
    }
}

/* ---------------- 振り分け ---------------- */

int vmuapi_handle(const vmuapi_req_t *q, vmuapi_resp_t *r) {
    static char path[512];
    memset(r, 0, sizeof(*r));
    const char *m = q->method;
    int get = !strcmp(m, "GET") || !strcmp(m, "HEAD");
    if(!strcmp(q->path, "/api/events")) {
        if(!get) { error_json(r, 405, "use GET"); return 1; }
        api_events(r, q->query);
        return 1;
    }
    if(!strcmp(q->path, "/api/vmu") || !strcmp(q->path, "/api/vmu/")) {
        if(!get) { error_json(r, 405, "use GET"); return 1; }
        vmuapi_info(NULL, r);
        return 1;
    }
    if(strncmp(q->path, "/api/vmu/", 9)) return 0;
    snprintf(path, sizeof(path), "%s", q->path + 9);
    size_t sl = strcspn(path, "/");
    int s = slot_index(path, sl);
    char *rest = path + sl;
    if(s < 0) { error_json(r, 404, "slot must be a1..d2"); return 1; }
    int is_file = !strncmp(rest, "/file/", 6) && rest[6];
    if(is_file) url_decode(rest + 6);
    if(!*rest || !strcmp(rest, "/")) {
        if(get) api_list(r, s); else error_json(r, 405, "use GET");
    } else if(!strcmp(rest, "/image")) {
        if(get) api_image(r, s);
        else if(!strcmp(m, "PUT")) api_put_image(r, q, s);
        else error_json(r, 405, "use GET or PUT");
    } else if(!strcmp(rest, "/check")) {
        if(get) api_check(r, s); else error_json(r, 405, "use GET");
    } else if(!strcmp(rest, "/copy")) {
        if(!strcmp(m, "POST")) api_copy(r, q, s); else error_json(r, 405, "use POST");
    } else if(is_file) {
        if(get) api_file(r, s, rest + 6, q->query);
        else if(!strcmp(m, "PUT")) api_put_file(r, q, s, rest + 6);
        else if(!strcmp(m, "DELETE")) api_delete(r, q, s, rest + 6);
        else error_json(r, 405, "use GET, PUT or DELETE");
    } else error_json(r, 404, "not found");
    return 1;
}
