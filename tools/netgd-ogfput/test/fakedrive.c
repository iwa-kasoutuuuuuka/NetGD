/* The fake drive (see fakedrive.h). */
#include <string.h>
#include "fakedrive.h"
#include "fwcore.h"

enum {
    W_NONE = 0, W_NOT_MAPPED, W_BAD_MAP, W_CARD_CHANGED, W_NOT_OPEN, W_OUT_OF_FILE, W_NOT_INVALIDATED,
    W_NOT_VERIFIED, W_BAD_HEADER, W_IO, W_MISMATCH, W_BUSY, W_NOT_ON_CARD, W_SAME, W_REFUSED,
    W_NOT_ALLOWED, W_BAD_CMD, W_NO_CARD
};

static uint32_t le32(const uint8_t *b)
{
    return (uint32_t)b[0] | (uint32_t)b[1] << 8 | (uint32_t)b[2] << 16 | (uint32_t)b[3] << 24;
}

static void put32(uint8_t *b, uint32_t v)
{
    b[0] = (uint8_t)v; b[1] = (uint8_t)(v >> 8); b[2] = (uint8_t)(v >> 16); b[3] = (uint8_t)(v >> 24);
}

void fd_init(fakedrive *f, int kind, const uint8_t *file, uint32_t size)
{
    memset(f, 0, sizeof *f);
    f->kind = kind;
    if (file && size <= OGP_FILE_MAX) {
        memcpy(f->card, file, size);
        f->size = size;
        f->mapped = size >= 1024 && size % 512 == 0;
    }
    f->allowed = 1;
}

/* bootcore: parse_header + check_header (2E, 16 KB layout) + kind 0 */
static int hdr_ok(const uint8_t *b)
{
    fw_header h;
    return fw_header_parse_ex(b, &h, FW_ACCEPT_3) == FWV_OK && fw_header_check(&h, FW_PART_2E) == FWV_OK &&
           h.kind == FW_KIND_CODE;
}

int fd_card_valid(const fakedrive *f)
{
    fw_file ff;
    fw_vres r;
    return f->size && fw_parse_file_ex(f->card, f->size, &ff, &r, FW_ACCEPT_3) == 0 && ff.n == 1 &&
           ff.img[0].h.len + 512 == f->size;
}

static uint32_t card_tail(const fakedrive *f)
{
    return le32(f->card + f->size - 4);
}

static void install(fakedrive *f)
{
    f->own_len = le32(f->card + 20);
    f->own_tail = card_tail(f);
    f->n_installs++;
    f->allowed = 0;         /* this boot answers a request (X6) */
}

static void sess_reset(fakedrive *f)
{
    f->st = OGP_ST_IDLE;
    f->why = W_NONE;
    f->writes = 0;
    f->crc = 0;
}

int fd_power_on(fakedrive *f)
{
    f->dead = 0;
    f->rebooting = 0;
    f->allowed = 1;
    sess_reset(f);
    if (!f->size) return 0;
    if (fd_card_valid(f)) {
        if (le32(f->card + 20) != f->own_len || card_tail(f) != f->own_tail) {
            install(f);
            return 1;
        }
        return 0;
    }
    /* a header that passes its own CRC and the board checks, over a payload that is not its own */
    if (hdr_ok(f->card) && le32(f->card + 20) + 512 == f->size &&
        fw_crc32(f->card + 512, f->size - 512) != le32(f->card + 24))
        return -1;
    return 0;
}

static int check(fakedrive *f, int why, uint8_t *err)
{
    f->why = why;
    if (err) *err = 0x54;
    return OGP_IO_CHECK;
}

static int data_in(const uint8_t *src, uint32_t n, uint8_t *buf, uint32_t len, uint32_t *got)
{
    uint32_t k = n < len ? n : len;
    memcpy(buf, src, k);
    if (got) *got = k;
    return OGP_IO_OK;
}

static int b4_write(fakedrive *f, uint32_t idx, const uint8_t *d, uint8_t *err)
{
    int hdr = idx == 0 && le32(d) == 0x5746474Fu, next;
    uint32_t n;
    if (!f->mapped) return check(f, W_NOT_MAPPED, err);
    if (f->st == OGP_ST_IDLE || f->st == OGP_ST_FAILED) return check(f, W_NOT_OPEN, err);
    if (idx >= f->size / 512) return check(f, W_OUT_OF_FILE, err);
    if (idx == 0 && !hdr) {
        next = OGP_ST_INVAL;
    } else if (idx != 0) {
        if (f->st != OGP_ST_INVAL && f->st != OGP_ST_VERIFIED) return check(f, W_NOT_INVALIDATED, err);
        next = OGP_ST_INVAL;
    } else if (f->st == OGP_ST_VERIFIED) {
        if (!hdr_ok(d) || le32(d + 20) + 512 != f->size || le32(d + 24) != f->crc) return check(f, W_BAD_HEADER, err);
        next = OGP_ST_COMMITTED;
    } else if (f->st == OGP_ST_INVAL) {
        return check(f, W_NOT_VERIFIED, err);
    } else {
        return check(f, W_NOT_INVALIDATED, err);
    }
    /* CMD24, read back */
    n = (uint32_t)++f->n_card_writes;
    if (f->cut_after && (int)n == f->cut_after) {
        memcpy(f->card + (size_t)idx * 512, d, f->torn > 0 && f->torn < 512 ? (size_t)f->torn : 512);
        f->dead = 1;
        return OGP_IO_TIMEOUT;
    }
    memcpy(f->card + (size_t)idx * 512, d, 512);
    if ((int)n == f->corrupt_at || (int)n == f->bad_readback_at) f->card[(size_t)idx * 512 + 100] ^= 0x10;
    if ((int)n == f->bad_readback_at) {
        f->st = OGP_ST_FAILED;
        return check(f, W_IO, err);
    }
    f->st = next;
    f->writes++;
    f->why = W_NONE;
    return OGP_IO_OK;
}

static int b4_apply(fakedrive *f, uint32_t want, uint8_t *err)
{
    uint32_t len;
    if (!f->mapped) return check(f, W_NOT_MAPPED, err);
    if (f->st != OGP_ST_IDLE && f->st != OGP_ST_COMMITTED) return check(f, W_BUSY, err);
    len = le32(f->card + 20);
    if (!hdr_ok(f->card) || len + 512 != f->size || le32(f->card + 24) != want ||
        fw_crc32(f->card + 512, f->size - 512) != want)
        return check(f, W_NOT_ON_CARD, err);
    if (len == f->own_len && card_tail(f) == f->own_tail) return check(f, W_SAME, err);
    if (f->memo) return check(f, W_REFUSED, err);
    if (!f->allowed) return check(f, W_NOT_ALLOWED, err);
    f->rebooting = f->reboot_polls + 1;
    return OGP_IO_OK;
}

int fd_packet(void *ctx, const uint8_t cdb[12], int dir, uint8_t *buf, uint32_t len, uint32_t *got,
              uint8_t *err, uint32_t timeout_ms)
{
    fakedrive *f = (fakedrive *)ctx;
    uint8_t b[32];
    uint32_t arg = le32(cdb + 6);
    int key = memcmp(cdb + 2, "NGOF", 4) == 0;
    (void)timeout_ms;
    if (got) *got = 0;
    if (err) *err = 0;
    f->n_packets++;
    if (cdb[0] == OGP_OP) f->n_e0++;
    if (f->kind == FD_NONE || f->dead) return OGP_IO_TIMEOUT;
    if (f->rebooting) {
        /* the APPLY's answer went out; the drive resets, the resident installs, b4 starts */
        if (--f->rebooting > 0) return OGP_IO_TIMEOUT;
        install(f);
        sess_reset(f);
    }
    if (cdb[0] == 0x52 && cdb[1] == 0) {
        memset(b, 0, 8);
        if (f->kind == FD_STOCK) {
            static const uint8_t stock[8] = { 0, 0, 5, 2, 0, 5, 0x20, 5 };   /* 2.5.0 / 5.20.5 (R-record 08) */
            memcpy(b, stock, 8);
        } else {
            put32(b + 4, OGP_GDEMU_WORD);
        }
        return data_in(b, 8, buf, len, got);
    }
    if (cdb[0] != OGP_OP || f->kind == FD_STOCK) return check(f, W_BAD_CMD, err);
    if (cdb[1] == OGP_SUB_VERSION) {
        memset(b, 0, 32);
        memcpy(b, "OGDM", 4);
        b[4] = 3;
        b[5] = f->kind == FD_MAINFW ? 0x07 : OGP_FEATURE;
        memcpy(b + 8, "fake", 4);
        return data_in(b, 32, buf, len, got);
    }
    if (f->kind != FD_B4) return check(f, W_BAD_CMD, err);
    switch (cdb[1]) {
    case OGP_SUB_INFO:
        memset(b, 0, 32);
        memcpy(b, "NGOF", 4);
        b[4] = 1;
        b[5] = (uint8_t)f->st;
        b[6] = (uint8_t)f->why;
        b[7] = (uint8_t)((f->mapped ? OGP_F_MAPPED : 0) | (f->allowed ? OGP_F_ALLOWED : 0) | OGP_F_CARD);
        put32(b + 8, f->mapped ? f->size : 0);
        put32(b + 12, f->writes);
        put32(b + 16, f->crc);
        put32(b + 20, f->own_len);
        put32(b + 24, f->own_tail);
        b[28] = f->mapped ? 1 : 0;
        return data_in(b, 32, buf, len, got);
    case OGP_SUB_OPEN:
        if (!key) return check(f, W_BAD_CMD, err);
        if (!f->mapped) { f->st = OGP_ST_IDLE; return check(f, W_NOT_MAPPED, err); }
        if (f->swapped) { f->st = OGP_ST_IDLE; return check(f, W_CARD_CHANGED, err); }
        sess_reset(f);
        f->st = OGP_ST_OPEN;
        return OGP_IO_OK;
    case OGP_SUB_WRITE:
        if (!key) return check(f, W_BAD_CMD, err);
        if (dir != OGP_DIR_OUT || len != 512 || !buf) return OGP_IO_PROTO;
        return b4_write(f, arg, buf, err);
    case OGP_SUB_VERIFY:
        if (!key) return check(f, W_BAD_CMD, err);
        if (!f->mapped) return check(f, W_NOT_MAPPED, err);
        if (f->st == OGP_ST_IDLE || f->st == OGP_ST_FAILED) return check(f, W_NOT_OPEN, err);
        if (f->st != OGP_ST_INVAL && f->st != OGP_ST_VERIFIED) return check(f, W_NOT_INVALIDATED, err);
        if (fw_crc32(f->card + 512, f->size - 512) != arg) {
            f->st = OGP_ST_INVAL;
            return check(f, W_MISMATCH, err);
        }
        f->st = OGP_ST_VERIFIED;
        f->crc = arg;
        f->why = W_NONE;
        return OGP_IO_OK;
    case OGP_SUB_APPLY:
        if (!key) return check(f, W_BAD_CMD, err);
        return b4_apply(f, arg, err);
    default:
        return check(f, W_BAD_CMD, err);
    }
}
