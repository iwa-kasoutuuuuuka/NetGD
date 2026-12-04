/* netgd-ogfput: the pure core (see ogfput.h). */
#include <stdio.h>
#include <string.h>
#include "ogfput.h"
#include "fwcore.h"

#ifndef FW_LAYOUT_16K
#error "netgd-ogfput needs fwcore built for the 16 KB layout (-DFW_LAYOUT_16K)"
#endif

#define T_PROBE_MS   3000u
#define T_CMD_MS     5000u
#define T_VERIFY_MS 30000u
#define T_APPLY_MS  30000u

static uint32_t le32(const uint8_t *b)
{
    return (uint32_t)b[0] | (uint32_t)b[1] << 8 | (uint32_t)b[2] << 16 | (uint32_t)b[3] << 24;
}

static void put32(uint8_t *b, uint32_t v)
{
    b[0] = (uint8_t)v; b[1] = (uint8_t)(v >> 8); b[2] = (uint8_t)(v >> 16); b[3] = (uint8_t)(v >> 24);
}

static void logf_(const ogp_dev *d, const char *fmt, uint32_t a, uint32_t b)
{
    char line[160];
    if (!d->log) return;
    snprintf(line, sizeof line, fmt, (unsigned long)a, (unsigned long)b);
    d->log(d->ctx, line);
}

static void prog(const ogp_dev *d, int step, uint32_t done, uint32_t total)
{
    if (d->progress) d->progress(d->ctx, step, done, total);
}

static void cdb_cmd(uint8_t cdb[12], uint8_t sub, uint32_t arg)
{
    memset(cdb, 0, 12);
    cdb[0] = OGP_OP;
    cdb[1] = sub;
    memcpy(cdb + 2, "NGOF", 4);
    put32(cdb + 6, arg);
}

const char *ogp_rc_text(int rc)
{
    static const char *t[OGP_E__COUNT] = {
        "ok",
        "the drive does not answer (52 00)",
        "not NetGD (a stock GDEMU?): nothing was sent to it",
        "the drive does not answer E0 03 with OGDM",
        "this NetGD firmware has no BBA update (b4 behind the resident is needed)",
        "INFO failed",
        "the drive found no usable NETGD.OGF at boot: copy a filled one to the SD root on a PC first",
        "the file is not a good update image for this board",
        "the image does not fill its file: make it with fwimage.py fill (or build --fill)",
        "the file's size is not the size of NETGD.OGF on the card",
        "OPEN refused: the card or NETGD.OGF changed since the drive started (power-cycle)",
        "writing a sector failed: the card's NETGD.OGF is invalid now; run again",
        "the card's data does not match the file: run again",
        "writing the header failed: run again",
        "not applied: the card holds the new file; the next power-on installs it",
        "APPLY refused",
        "APPLY accepted, but the new firmware did not answer in time",
    };
    return rc >= 0 && rc < OGP_E__COUNT ? t[rc] : "?";
}

const char *ogp_why_text(int why)
{
    static const char *t[] = {
        "none", "no NETGD.OGF mapped", "map refused", "card changed", "not open", "outside the file",
        "header not invalidated", "payload not verified", "header refused", "card I/O", "CRC mismatch",
        "busy (in the middle of a write)", "file on the card does not check", "already installed",
        "refused by the resident before", "not allowed in this boot (power-cycle)", "bad command", "no card",
    };
    return why >= 0 && why < (int)(sizeof t / sizeof t[0]) ? t[why] : "?";
}

const char *ogp_st_text(int st)
{
    static const char *t[] = { "idle", "open", "header invalid", "verified", "committed", "failed" };
    return st >= 0 && st < (int)(sizeof t / sizeof t[0]) ? t[st] : "?";
}

int ogp_probe(const ogp_dev *d, ogp_version *v)
{
    uint8_t cdb[12], b[OGP_VERSION_LEN];
    uint32_t got = 0;
    uint8_t err = 0;
    int r, tries;
    memset(v, 0, sizeof *v);
    memset(cdb, 0, sizeof cdb);
    cdb[0] = 0x52;
    /* repeated once on a CHECK (a UNIT ATTENTION after a reset), as netgd-recv's fw_probe_netgd */
    for (tries = 0; tries < 2; tries++) {
        memset(b, 0, sizeof b);
        r = d->packet(d->ctx, cdb, OGP_DIR_IN, b, 8, &got, &err, T_PROBE_MS);
        if (r != OGP_IO_CHECK) break;
    }
    if (r != OGP_IO_OK || got < 8) return OGP_E_NOANSWER;
    v->gd_boot = le32(b);
    v->gd_fw = le32(b + 4);
    logf_(d, "52 00: boot 0x%08lx fw 0x%08lx", v->gd_boot, v->gd_fw);
    if (v->gd_fw != OGP_GDEMU_WORD) return OGP_E_NOT_NETGD;
    memset(cdb, 0, sizeof cdb);
    cdb[0] = OGP_OP;
    cdb[1] = OGP_SUB_VERSION;
    memset(b, 0, sizeof b);
    r = d->packet(d->ctx, cdb, OGP_DIR_IN, b, sizeof b, &got, &err, T_PROBE_MS);
    if (r != OGP_IO_OK || got < 8 || memcmp(b, "OGDM", 4) != 0) return OGP_E_NO_OGDM;
    v->proto = b[4];
    v->features = b[5];
    v->gen_flags = (uint16_t)(b[6] | b[7] << 8);
    memcpy(v->fw, b + 8, got >= 32 ? 24 : (got > 8 ? got - 8 : 0));
    v->fw[24] = 0;
    logf_(d, "E0 03: OGDM proto %lu features 0x%02lx", v->proto, v->features);
    return (v->features & OGP_FEATURE) ? OGP_OK : OGP_E_NO_FEATURE;
}

int ogp_parse_info(const uint8_t *b, uint32_t n, ogp_info *in)
{
    memset(in, 0, sizeof *in);
    if (n < OGP_INFO_LEN || memcmp(b, "NGOF", 4) != 0 || b[4] != 1) return OGP_E_INFO;
    in->proto = b[4];
    in->st = b[5];
    in->why = b[6];
    in->flags = b[7];
    in->size = le32(b + 8);
    in->writes = le32(b + 12);
    in->crc = le32(b + 16);
    in->own_len = le32(b + 20);
    in->own_tail = le32(b + 24);
    in->runs = b[28];
    return OGP_OK;
}

static int info_t(const ogp_dev *d, ogp_info *in, uint32_t t)
{
    uint8_t cdb[12], b[OGP_INFO_LEN];
    uint32_t got = 0;
    uint8_t err = 0;
    memset(cdb, 0, sizeof cdb);
    cdb[0] = OGP_OP;
    cdb[1] = OGP_SUB_INFO;
    memset(b, 0, sizeof b);
    if (d->packet(d->ctx, cdb, OGP_DIR_IN, b, sizeof b, &got, &err, t) != OGP_IO_OK) {
        memset(in, 0, sizeof *in);
        return OGP_E_INFO;
    }
    return ogp_parse_info(b, got, in);
}

int ogp_get_info(const ogp_dev *d, ogp_info *in)
{
    return info_t(d, in, T_CMD_MS);
}

int ogp_check_image(const uint8_t *data, size_t n, const ogp_info *info, ogp_image *img, char *why, size_t whycap)
{
    fw_file f;
    fw_vres res;
    const fw_header *h;
    memset(img, 0, sizeof *img);
    if (why && whycap) why[0] = 0;
    if (n > OGP_FILE_MAX || fw_parse_file_ex(data, n, &f, &res, FW_ACCEPT_3) != 0) {
        if (why) snprintf(why, whycap, "fwcore: %s (image %d)", n > OGP_FILE_MAX ? "too big" : fw_msg_en(fw_verr_msgid(res.err)), res.index);
        return OGP_E_IMAGE;
    }
    h = &f.img[0].h;
    if (f.n != 1 || h->kind != FW_KIND_CODE || f.part != FW_PART_2E) {
        if (why) snprintf(why, whycap, "not one SAM3U2E application image (%d images)", f.n);
        return OGP_E_IMAGE;
    }
    img->data = data;
    img->size = (uint32_t)n;
    img->len = h->len;
    img->crc = h->crc;
    img->version = h->version;
    img->tail = le32(data + OGP_SECTOR + h->len - 4);
    /* the resident refuses bytes after the image: the image must end where the file ends */
    if ((size_t)h->len + OGP_SECTOR != n) {
        if (why) snprintf(why, whycap, "image %lu bytes in a file of %lu", (unsigned long)h->len, (unsigned long)n);
        return OGP_E_NOT_FILLED;
    }
    if (info && info->size && info->size != n) {
        if (why) snprintf(why, whycap, "file %lu bytes, NETGD.OGF on the card %lu", (unsigned long)n, (unsigned long)info->size);
        return OGP_E_SIZE;
    }
    img->same = info && info->own_len == h->len && info->own_tail == img->tail;
    return OGP_OK;
}

/* One WRITE of file sector idx. */
static int wr(const ogp_dev *d, uint32_t idx, const uint8_t *s512)
{
    uint8_t cdb[12], err = 0;
    uint32_t got = 0;
    cdb_cmd(cdb, OGP_SUB_WRITE, idx);
    return d->packet(d->ctx, cdb, OGP_DIR_OUT, (uint8_t *)s512, OGP_SECTOR, &got, &err, T_CMD_MS);
}

static int fail_info(const ogp_dev *d, int rc, ogp_info *after)
{
    ogp_info in;
    if (info_t(d, &in, T_CMD_MS) == OGP_OK) {
        logf_(d, "INFO after the failure: why %lu state %lu", in.why, in.st);
        if (after) *after = in;
    }
    return rc;
}

int ogp_write_image(const ogp_dev *d, const ogp_image *img, ogp_info *after)
{
    static const uint8_t zero[OGP_SECTOR];
    uint8_t cdb[12], err = 0;
    uint32_t got = 0, i, n = img->size / OGP_SECTOR, c;
    ogp_info in;
    if (after) memset(after, 0, sizeof *after);
    cdb_cmd(cdb, OGP_SUB_OPEN, 0);
    if (d->packet(d->ctx, cdb, OGP_DIR_NONE, NULL, 0, &got, &err, T_CMD_MS) != OGP_IO_OK)
        return fail_info(d, OGP_E_OPEN, after);
    /* 1. the header invalid first: from here a power cut leaves a file nobody installs */
    prog(d, OGP_P_INVALIDATE, 0, 1);
    if (wr(d, 0, zero) != OGP_IO_OK) return fail_info(d, OGP_E_WRITE, after);
    /* 2. the payload */
    for (i = 1; i < n; i++) {
        if (wr(d, i, img->data + (size_t)i * OGP_SECTOR) != OGP_IO_OK) {
            logf_(d, "WRITE of sector %lu of %lu failed", i, n);
            return fail_info(d, OGP_E_WRITE, after);
        }
        if (i % 16 == 0 || i + 1 == n) prog(d, OGP_P_WRITE, i, n - 1);
    }
    /* 3. read back by the drive */
    prog(d, OGP_P_VERIFY, 0, 1);
    c = fw_crc32(img->data + OGP_SECTOR, img->size - OGP_SECTOR);
    cdb_cmd(cdb, OGP_SUB_VERIFY, c);
    if (d->packet(d->ctx, cdb, OGP_DIR_NONE, NULL, 0, &got, &err, T_VERIFY_MS) != OGP_IO_OK)
        return fail_info(d, OGP_E_VERIFY, after);
    /* 4. the real header, last */
    prog(d, OGP_P_HEADER, 0, 1);
    if (wr(d, 0, img->data) != OGP_IO_OK) return fail_info(d, OGP_E_COMMIT, after);
    if (info_t(d, &in, T_CMD_MS) != OGP_OK || in.st != OGP_ST_COMMITTED || in.crc != img->crc)
        return fail_info(d, OGP_E_COMMIT, after);
    if (after) *after = in;
    logf_(d, "written and verified: %lu sectors, CRC 0x%08lx", n, c);
    return OGP_OK;
}

int ogp_apply(const ogp_dev *d, const ogp_image *img, uint32_t wait_ms, ogp_info *after)
{
    uint8_t cdb[12], err = 0;
    uint32_t got = 0, waited = 0;
    ogp_info in;
    if (after) memset(after, 0, sizeof *after);
    prog(d, OGP_P_APPLY, 0, 1);
    cdb_cmd(cdb, OGP_SUB_APPLY, img->crc);
    if (d->packet(d->ctx, cdb, OGP_DIR_NONE, NULL, 0, &got, &err, T_APPLY_MS) != OGP_IO_OK)
        return fail_info(d, OGP_E_APPLY, after);
    if (!wait_ms) return OGP_OK;
    /* the drive resets now; the resident installs (a few seconds), the new b4 starts */
    while (waited < wait_ms) {
        if (d->sleep_ms) d->sleep_ms(d->ctx, 1000);
        waited += 1000;
        prog(d, OGP_P_WAIT, waited, wait_ms);
        if (info_t(d, &in, 1000) == OGP_OK && in.own_len == img->len && in.own_tail == img->tail) {
            if (after) *after = in;
            logf_(d, "the new firmware answers: length %lu, trailer 0x%08lx", in.own_len, in.own_tail);
            return OGP_OK;
        }
    }
    return OGP_E_UNCONFIRMED;
}

void ogp_confirm_init(ogp_confirm *c, uint32_t go_mask, uint32_t cancel_mask, uint32_t all_mask)
{
    memset(c, 0, sizeof *c);
    c->go_mask = go_mask;
    c->cancel_mask = cancel_mask;
    c->all_mask = all_mask;
}

int ogp_confirm_feed(ogp_confirm *c, int present, uint32_t buttons, uint32_t now_ms)
{
    if (!present || (c->all_mask && (buttons & c->all_mask) == c->all_mask)) {
        c->down = 0;
        return 0;
    }
    if (!c->armed) {
        if (!(buttons & (c->go_mask | c->cancel_mask))) c->armed = 1;
        return 0;
    }
    if (buttons & c->cancel_mask) return -1;
    if (buttons & c->go_mask) {
        if (!c->down) {
            c->down = 1;
            c->t_down = now_ms;
        } else if (now_ms - c->t_down >= OGP_CONFIRM_HOLD_MS) {
            return 1;
        }
    } else {
        c->down = 0;
    }
    return 0;
}
