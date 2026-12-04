/* netgd-ogfput host tests: the core against the fake drive (fakedrive.c), with every refusal the
 * tool must make, every drive-side refusal, and a power cut after every card write (whole and torn).
 *   sh test/run_tests.sh */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../src/ogfput.h"
#include "fakedrive.h"
#include "fwcore.h"

static int g_checks, g_fail;
#define CHECK(c) do { g_checks++; if (!(c)) { g_fail++; printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); } } while (0)

static void put32(uint8_t *b, uint32_t v)
{
    b[0] = (uint8_t)v; b[1] = (uint8_t)(v >> 8); b[2] = (uint8_t)(v >> 16); b[3] = (uint8_t)(v >> 24);
}

/* A format-3 SAM3U2E application image for the 16 KB layout: `code` bytes of "program", filled
 * (0xFF) to `len`, descriptor and trailer sealed, in a file of 512 + len bytes. As fwimage.py
 * build --fill. Returns the file size. layout / cidr for the refusal tests. */
static uint32_t make_file(uint8_t *out, uint32_t seed, uint32_t code, uint32_t len, uint32_t layout, uint32_t cidr)
{
    uint8_t *p = out + 512, *h = out;
    uint32_t i, s = seed * 2654435761u + 1, base = layout == 0x4000 ? 0x84000u : 0x82000u;
    memset(out, 0, 512);
    for (i = 0; i < len; i++) {
        s = s * 1103515245u + 12345u;
        p[i] = i < code ? (uint8_t)(s >> 16) : 0xFF;
    }
    put32(p + 0, 0x20004000u);
    put32(p + 4, base + 0x201);
    put32(p + 8, base + 0x203);
    put32(p + 12, base + 0x205);
    memcpy(p + 0x100, "NGAP", 4);
    put32(p + 0x104, 1);
    put32(p + 0x108, len);
    memset(p + 0x10C, 0, 16);
    put32(p + 0x118, 0x01000000u | (seed & 0xFFFFFF));
    put32(p + 0x11C, fw_crc32(p + 0x100, 28));
    put32(p + len - 4, fw_crc32(p, len - 4));
    put32(h + 0, 0x5746474Fu);
    put32(h + 4, 3);
    put32(h + 8, 0);
    put32(h + 12, cidr);
    put32(h + 16, base);
    put32(h + 20, len);
    put32(h + 24, fw_crc32(p, len));
    put32(h + 28, seed);
    put32(h + 36, layout);
    {
        uint32_t c = fw_crc32_update(0, h, 32);
        c = fw_crc32_update(c, h + 36, 4);
        put32(h + 32, c);
    }
    return 512 + len;
}

static uint32_t filled(uint8_t *out, uint32_t seed)
{
    return make_file(out, seed, 40 * 512 + 100, OGP_APP_MAX, 0x4000, FW_CIDR_2E);
}

static uint8_t g_old[OGP_FILE_MAX], g_new[OGP_FILE_MAX], g_tmp[OGP_FILE_MAX];
static fakedrive g_fd;
static int g_steps[8];

static void t_sleep(void *ctx, uint32_t ms) { (void)ctx; (void)ms; }
static void t_progress(void *ctx, int step, uint32_t done, uint32_t total)
{
    (void)ctx; (void)done; (void)total;
    if (step > 0 && step < 8) g_steps[step]++;
}

static ogp_dev dev_of(fakedrive *f)
{
    ogp_dev d;
    memset(&d, 0, sizeof d);
    d.ctx = f;
    d.packet = fd_packet;
    d.sleep_ms = t_sleep;
    d.progress = t_progress;
    return d;
}

/* The drive runs the old image, NETGD.OGF on the card is the old file. */
static void drive_old(void)
{
    uint32_t n = filled(g_old, 1);
    fd_init(&g_fd, FD_B4, g_old, n);
    CHECK(fd_power_on(&g_fd) == 1);       /* installs the old one: the running application */
    g_fd.allowed = 1;
}

/* The whole tool, as main_kos.c runs it, up to (and with apply = 1, including) APPLY. */
static int run_tool(int apply, ogp_info *last)
{
    ogp_dev d = dev_of(&g_fd);
    ogp_version v;
    ogp_info in;
    ogp_image img;
    int rc;
    char why[120];
    uint32_t n = filled(g_new, 2);
    if ((rc = ogp_probe(&d, &v)) != OGP_OK) return rc;
    if ((rc = ogp_get_info(&d, &in)) != OGP_OK) return rc;
    if (!(in.flags & OGP_F_MAPPED)) return OGP_E_NOT_MAPPED;
    if ((rc = ogp_check_image(g_new, n, &in, &img, why, sizeof why)) != OGP_OK) return rc;
    if ((rc = ogp_write_image(&d, &img, last)) != OGP_OK) return rc;
    if (!apply) return OGP_E_CANCELLED;
    return ogp_apply(&d, &img, 10000, last);
}

static void test_refuses_other_drives(void)
{
    ogp_dev d;
    ogp_version v;
    int kinds[3] = { FD_STOCK, FD_MAINFW, FD_NONE }, want[3] = { OGP_E_NOT_NETGD, OGP_E_NO_FEATURE, OGP_E_NOANSWER };
    int i;
    for (i = 0; i < 3; i++) {
        fd_init(&g_fd, kinds[i], g_old, filled(g_old, 1));
        d = dev_of(&g_fd);
        CHECK(ogp_probe(&d, &v) == want[i]);
        CHECK(run_tool(1, NULL) == want[i]);
        CHECK(g_fd.n_card_writes == 0);
    }
    /* a stock GDEMU never sees an 0xE0 */
    fd_init(&g_fd, FD_STOCK, NULL, 0);
    d = dev_of(&g_fd);
    CHECK(ogp_probe(&d, &v) == OGP_E_NOT_NETGD);
    CHECK(g_fd.n_e0 == 0);
    CHECK(v.gd_fw == 0x05200500u);
    /* the main firmware gets 52 00 and E0 03 only */
    fd_init(&g_fd, FD_MAINFW, NULL, 0);
    d = dev_of(&g_fd);
    CHECK(ogp_probe(&d, &v) == OGP_E_NO_FEATURE);
    CHECK(g_fd.n_e0 == 1 && g_fd.n_packets == 2);
    CHECK(v.features == 0x07);
}

static void test_image_checks(void)
{
    ogp_info in;
    ogp_image img;
    char why[120];
    uint32_t n;
    memset(&in, 0, sizeof in);
    in.size = OGP_FILE_MAX;
    n = filled(g_new, 2);
    CHECK(n == 114688);
    CHECK(ogp_check_image(g_new, n, &in, &img, why, sizeof why) == OGP_OK);
    CHECK(img.len == OGP_APP_MAX && img.size == n && !img.same);
    CHECK(img.crc == fw_crc32(g_new + 512, n - 512));
    /* the drive runs it already */
    in.own_len = img.len;
    in.own_tail = img.tail;
    CHECK(ogp_check_image(g_new, n, &in, &img, why, sizeof why) == OGP_OK && img.same);
    in.own_len = in.own_tail = 0;
    /* not filled: an image shorter than its file can only come from padding after it */
    n = make_file(g_tmp, 3, 4000, 40 * 512, 0x4000, FW_CIDR_2E);
    CHECK(ogp_check_image(g_tmp, n, NULL, &img, why, sizeof why) == OGP_OK);      /* a fine image */
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_SIZE);   /* not the card's size */
    memset(g_tmp + n, 0xFF, 2048);
    CHECK(ogp_check_image(g_tmp, n + 2048, &in, &img, why, sizeof why) == OGP_E_IMAGE); /* padded after: no header */
    /* a filled image of another size */
    n = make_file(g_tmp, 3, 4000, 0x8000, 0x4000, FW_CIDR_2E);
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_SIZE);
    /* the v5.5 (8 KB) layout, a 4E image, a damaged payload, a damaged header, a too-long file */
    n = make_file(g_tmp, 3, 4000, OGP_APP_MAX, 0x2000, FW_CIDR_2E);
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_IMAGE);
    n = make_file(g_tmp, 3, 4000, OGP_APP_MAX, 0x4000, FW_CIDR_4E);
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_IMAGE);
    n = filled(g_tmp, 3);
    g_tmp[600] ^= 1;
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_IMAGE);
    n = filled(g_tmp, 3);
    g_tmp[28] ^= 1;
    CHECK(ogp_check_image(g_tmp, n, &in, &img, why, sizeof why) == OGP_E_IMAGE);
    CHECK(ogp_check_image(g_tmp, OGP_FILE_MAX + 512, &in, &img, why, sizeof why) == OGP_E_IMAGE);
    CHECK(ogp_check_image(g_tmp, 0, &in, &img, why, sizeof why) == OGP_E_IMAGE);
}

static void test_update(void)
{
    ogp_info last;
    uint32_t n;
    drive_old();
    memset(g_steps, 0, sizeof g_steps);
    CHECK(run_tool(1, &last) == OGP_OK);
    n = filled(g_new, 2);
    CHECK(!memcmp(g_fd.card, g_new, n));
    CHECK(g_fd.n_installs == 2);
    CHECK(last.own_len == OGP_APP_MAX && last.own_tail == g_fd.own_tail);
    CHECK(g_fd.n_card_writes == (int)(n / 512 + 1));
    CHECK(g_steps[OGP_P_INVALIDATE] == 1 && g_steps[OGP_P_VERIFY] == 1 && g_steps[OGP_P_HEADER] == 1);
    /* the install answered after some silent polls too */
    drive_old();
    g_fd.reboot_polls = 5;
    CHECK(run_tool(1, &last) == OGP_OK);
    drive_old();
    g_fd.reboot_polls = 50;                 /* longer than the 10 s the test waits */
    CHECK(run_tool(1, &last) == OGP_E_UNCONFIRMED);
    CHECK(g_fd.n_installs == 1);
    /* not applied: the file is complete; the next power-on installs it */
    drive_old();
    CHECK(run_tool(0, &last) == OGP_E_CANCELLED);
    CHECK(last.st == OGP_ST_COMMITTED);
    CHECK(fd_card_valid(&g_fd));
    n = filled(g_new, 2);
    CHECK(fd_power_on(&g_fd) == 1);
    CHECK(g_fd.own_tail == ((uint32_t)g_new[n - 4] | (uint32_t)g_new[n - 3] << 8 | (uint32_t)g_new[n - 2] << 16 | (uint32_t)g_new[n - 1] << 24));
}

static void test_drive_refusals(void)
{
    ogp_info last;
    /* no usable NETGD.OGF at the drive's boot */
    drive_old();
    g_fd.mapped = 0;
    CHECK(run_tool(1, &last) == OGP_E_NOT_MAPPED);
    CHECK(g_fd.n_card_writes == 0);
    /* the card was swapped since the boot: OPEN refused, nothing written */
    drive_old();
    g_fd.swapped = 1;
    CHECK(run_tool(1, &last) == OGP_E_OPEN);
    CHECK(g_fd.n_card_writes == 0 && last.why == 3);
    /* a bad read-back: the session fails, the header stays invalid; running again finishes it */
    drive_old();
    g_fd.bad_readback_at = 30;
    CHECK(run_tool(1, &last) == OGP_E_WRITE);
    CHECK(last.st == OGP_ST_FAILED && last.why == 9);
    CHECK(!fd_card_valid(&g_fd) && fd_power_on(&g_fd) == 0);
    g_fd.bad_readback_at = 0;
    CHECK(run_tool(1, &last) == OGP_OK);
    /* silent corruption that reads back "fine": VERIFY catches it, the header is never written */
    drive_old();
    g_fd.corrupt_at = 77;
    CHECK(run_tool(1, &last) == OGP_E_VERIFY);
    CHECK(last.why == 10 && last.st == OGP_ST_INVAL);
    CHECK(fd_power_on(&g_fd) == 0 && g_fd.n_installs == 1);
    g_fd.corrupt_at = 0;
    CHECK(run_tool(1, &last) == OGP_OK);
    /* APPLY: not allowed in this boot (X6), refused before (memo), already installed */
    drive_old();
    g_fd.allowed = 0;
    CHECK(run_tool(1, &last) == OGP_E_APPLY && last.why == 15);
    CHECK(fd_power_on(&g_fd) == 1);         /* the boot check installs it */
    drive_old();
    g_fd.memo = 1;
    CHECK(run_tool(1, &last) == OGP_E_APPLY && last.why == 14);
    {
        ogp_dev d;
        ogp_image img;
        ogp_info in;
        char why[100];
        drive_old();
        d = dev_of(&g_fd);
        ogp_get_info(&d, &in);
        CHECK(ogp_check_image(g_old, g_fd.size, &in, &img, why, sizeof why) == OGP_OK && img.same);
        CHECK(ogp_apply(&d, &img, 0, &in) == OGP_E_APPLY && in.why == 13);
        /* APPLY with another file's CRC */
        img.crc ^= 1;
        CHECK(ogp_apply(&d, &img, 0, &in) == OGP_E_APPLY && in.why == 12);
    }
}

/* A power cut after every card write, whole and torn: after the next power-on the drive runs
 * either the old application (the file was invalid or still the old one) or the complete new one;
 * never a header over a payload that is not its own. Running the tool again always finishes. */
static void test_power_cuts(void)
{
    uint32_t n = filled(g_new, 2), total = n / 512 + 1, k;
    int torns[3] = { 0, 3, 200 }, t, installs_new = 0;
    for (t = 0; t < 3; t++) {
        for (k = 1; k <= total; k++) {
            ogp_info last;
            int r, p;
            drive_old();
            g_fd.cut_after = (int)k;
            g_fd.torn = torns[t];
            r = run_tool(1, &last);
            CHECK(r != OGP_OK);
            p = fd_power_on(&g_fd);
            CHECK(p >= 0);
            if (p == 1) {
                /* only once the real header landed (whole, or torn after its 40 bytes: the rest
                   of the sector is zeros in both) */
                CHECK(k == total && (torns[t] == 0 || torns[t] >= 40));
                CHECK(!memcmp(g_fd.card, g_new, n));
                installs_new++;
            } else {
                CHECK(g_fd.n_installs == 1);        /* the old one still runs */
            }
            /* run again (a new session) */
            g_fd.cut_after = 0;
            r = run_tool(1, &last);
            if (p == 1) {
                CHECK(r == OGP_E_APPLY && last.why == 13);   /* already installed */
            } else {
                CHECK(r == OGP_OK);
            }
            CHECK(!memcmp(g_fd.card, g_new, n));
            CHECK(g_fd.n_outside == 0);
        }
    }
    CHECK(installs_new == 2);
}

static void test_confirm(void)
{
    enum { A = 4, B = 2, START = 8, X = 0x400, Y = 0x200 };
    uint32_t all = A | B | X | Y | START;
    ogp_confirm c;
    uint32_t t = 0;
    int i, r = 0;
    /* held from before: not a press until let go */
    ogp_confirm_init(&c, A | START, B, all);
    for (i = 0; i < 100; i++) CHECK(ogp_confirm_feed(&c, 1, A, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, 0, t += 20) == 0);
    for (i = 0; i < 25; i++) r = ogp_confirm_feed(&c, 1, A, t += 20);
    CHECK(r == 0);                                       /* held 480 ms */
    CHECK(ogp_confirm_feed(&c, 1, A, t += 20) == 1);     /* 500 ms */
    /* START too; a short tap is not enough */
    ogp_confirm_init(&c, A | START, B, all);
    CHECK(ogp_confirm_feed(&c, 1, 0, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, START, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, 0, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, START, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, START, t += 600) == 1);
    /* every button down (KOS's all-zero reply) and no pad: ignored, and they break a hold */
    ogp_confirm_init(&c, A | START, B, all);
    CHECK(ogp_confirm_feed(&c, 1, all, t += 20) == 0);
    CHECK(!c.armed);
    CHECK(ogp_confirm_feed(&c, 1, 0, t += 20) == 0 && c.armed);
    CHECK(ogp_confirm_feed(&c, 1, A, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 0, A, t += 300) == 0);
    CHECK(ogp_confirm_feed(&c, 1, A, t += 300) == 0);
    CHECK(ogp_confirm_feed(&c, 1, all, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, A, t += 20) == 0);
    /* B cancels (once armed) */
    ogp_confirm_init(&c, A | START, B, all);
    CHECK(ogp_confirm_feed(&c, 1, B, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, 0, t += 20) == 0);
    CHECK(ogp_confirm_feed(&c, 1, B, t += 20) == -1);
}

static void test_texts(void)
{
    int i;
    for (i = 0; i < OGP_E__COUNT; i++) CHECK(strcmp(ogp_rc_text(i), "?") != 0);
    for (i = 0; i <= 17; i++) CHECK(strcmp(ogp_why_text(i), "?") != 0);
    CHECK(strcmp(ogp_why_text(18), "?") == 0);
    for (i = 0; i <= 5; i++) CHECK(strcmp(ogp_st_text(i), "?") != 0);
}

int main(void)
{
    test_refuses_other_drives();
    test_image_checks();
    test_update();
    test_drive_refusals();
    test_power_cuts();
    test_confirm();
    test_texts();
    if (g_fail) {
        printf("netgd-ogfput host tests: %d of %d checks FAILED\n", g_fail, g_checks);
        return 1;
    }
    printf("netgd-ogfput host tests: %d checks passed\n", g_checks);
    return 0;
}
