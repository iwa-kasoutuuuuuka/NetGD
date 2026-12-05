/* netgd-ogfput: update NetGD b4's firmware on the GDEMU 6.0 over the BBA (LOG R212). KOS glue only;
 * everything testable on a PC is in ogfput.c (test/run_tests.sh). NOT run on hardware yet.
 *
 * Run through dcload-ip (dc-tool-ip -x netgd-ogfput.elf): reads NETGD.OGF from the PC's /pc/ folder,
 * checks the drive (52 00 + E0 03: NetGD b4 with the update feature, anything else is refused before an
 * E0 is sent to it), checks the file (format 3, 16 KB layout, filled to the size of NETGD.OGF on the
 * card), writes it over the card's NETGD.OGF header-last (b4 writes only inside that file), shows the
 * result and waits for A / START held (B: not now) before APPLY. */
#include <kos.h>
#include <dc/g1ata.h>
#include <dc/biosfont.h>
#include <dc/maple.h>
#include <dc/maple/controller.h>
#include <dc/video.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "ogfput.h"
#include "ata_kos.h"

#define OGFPUT_VERSION "0.1"

/* No INIT_CDROM: KOS must not send its own commands to the drive (as netgd-fwupd / gdprobe).
 * dcload-ip provides /pc/. */
/* the first maple scan before main() ends after 2 s: a VMU that never answers maple no longer hangs the start
   (ng_maple_wait.h, LOG R221/R227) */
#include "../../netgd-recv/src/ng_maple_wait.h"
#define maple_wait_scan ng_maple_wait_scan
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);
#undef maple_wait_scan

#define STR_(x) #x
#define STR(x)  STR_(x)
#ifdef OGF_PATH_RAW
#define OGF_PATH STR(OGF_PATH_RAW)
#else
#define OGF_PATH "/pc/NETGD.OGF"
#endif

#define COL_WHITE  0xFFFF
#define COL_RED    0xF800
#define COL_YELLOW 0xFFE0
#define COL_GREEN  0x07E0
#define COL_GREY   0xAD55
#define LINE_H     24
#define ROWS       19

static uint8_t g_file[OGP_FILE_MAX + 1];
static int g_prog_row = 10;

static void draw(int row, uint32_t color, const char *s)
{
    int y0;
    if (row < 0 || row >= ROWS) return;
    y0 = 12 + row * LINE_H;
    memset(vram_s + y0 * 640, 0, (size_t)LINE_H * 640 * 2);
    bfont_set_foreground_color(color);
    bfont_draw_str(vram_s + y0 * 640 + 16, 640, 1, s);
}

static void drawf(int row, uint32_t color, const char *fmt, ...)
{
    char b[120];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(b, sizeof b, fmt, ap);
    va_end(ap);
    draw(row, color, b);
    printf("[netgd-ogfput] %s\n", b);
}

static void k_sleep(void *ctx, uint32_t ms) { (void)ctx; thd_sleep((int)ms); }

static void k_log(void *ctx, const char *line) { (void)ctx; printf("[netgd-ogfput] %s\n", line); }

static void k_progress(void *ctx, int step, uint32_t done, uint32_t total)
{
    static const char *name[] = { "", "invalidating the header", "writing", "verifying (drive reads back)",
                                  "writing the header", "applying", "waiting for the new firmware" };
    (void)ctx;
    if (step < 1 || step > 6) return;
    if (step == OGP_P_WRITE || step == OGP_P_WAIT)
        drawf(g_prog_row, COL_GREY, "%s %lu / %lu", name[step], (unsigned long)done, (unsigned long)total);
    else
        drawf(g_prog_row, COL_GREY, "%s", name[step]);
#ifdef OGP_TEST_PAUSE_AT
    /* HW test P4-4 only: stop in the middle of the payload so the power can be cut there. */
    if (step == OGP_P_WRITE && done >= OGP_TEST_PAUSE_AT) {
        drawf(g_prog_row + 1, COL_YELLOW, "TEST: stopped mid-write. Power off the Dreamcast now.");
        printf("[netgd-ogfput] TEST: stopped at %lu / %lu, power off now\n", (unsigned long)done,
               (unsigned long)total);
        for (;;) thd_sleep(1000);
    }
#endif
}

static uint32_t pad(int *present)
{
    uint32_t b = 0;
    int i;
    *present = 0;
    for (i = 0; i < 4; i++) {
        maple_device_t *c = maple_enum_type(i, MAPLE_FUNC_CONTROLLER);
        cont_state_t *st;
        if (!c) break;
        st = (cont_state_t *)maple_dev_status(c);
        if (st) {
            *present = 1;
            b |= st->buttons;
        }
    }
    return b;
}

static void finish(int code, int row)
{
    int present;
    drawf(row, COL_GREY, "Press START to exit.");
    while (pad(&present) & CONT_START) thd_sleep(30);
    while (!(pad(&present) & CONT_START)) thd_sleep(30);
    exit(code);
}

static int read_file(const char *path, size_t *n)
{
    FILE *f = fopen(path, "rb");
    size_t got = 0, k;
    if (!f) return -1;
    /* modest reads: a long single read over dcload-ip is not something to rely on */
    while (got < sizeof g_file) {
        size_t want = sizeof g_file - got;
        if (want > 8192) want = 8192;
        k = fread(g_file + got, 1, want, f);
        got += k;
        if (k < want) break;
    }
    fclose(f);
    *n = got;
    return 0;
}

int main(int argc, char **argv)
{
    ogp_dev d;
    ogp_version v;
    ogp_info in, after;
    ogp_image img;
    ogp_confirm c;
    char why[120];
    size_t n = 0;
    int rc, r;
    (void)argc; (void)argv;

    vid_set_mode(DM_640x480, PM_RGB565);
    vid_empty();
    bfont_set_encoding(BFONT_CODE_ISO8859_1);
    bfont_set_background_color(0x0000);
    drawf(0, COL_WHITE, "NetGD firmware update over the BBA  v" OGFPUT_VERSION);

    memset(&d, 0, sizeof d);
    d.packet = ata_kos_packet;
    d.sleep_ms = k_sleep;
    d.progress = k_progress;
    d.log = k_log;

    {
        uint32_t before = ata_kos_bus_enable();
        printf("[netgd-ogfput] G1 bus protection: %lu before, %lu now\n", (unsigned long)before,
               (unsigned long)*(volatile uint32_t *)(G1_ATA_BUS_PROTECTION_STATUS | 0xA0000000));
    }
    rc = ogp_probe(&d, &v);
    if (rc != OGP_OK) {
        drawf(2, COL_RED, "Drive: %s", ogp_rc_text(rc));
        drawf(3, COL_RED, "Nothing was written.");
        finish(1, 5);
    }
    drawf(2, COL_WHITE, "Drive: NetGD (%s), OGDM %u, features 0x%02x", v.fw, v.proto, v.features);
    rc = ogp_get_info(&d, &in);
    if (rc != OGP_OK) {
        drawf(3, COL_RED, "%s", ogp_rc_text(rc));
        finish(1, 5);
    }
    if (!(in.flags & OGP_F_MAPPED)) {
        drawf(3, COL_RED, "%s", ogp_rc_text(OGP_E_NOT_MAPPED));
        finish(1, 5);
    }
    drawf(3, COL_WHITE, "Card NETGD.OGF: %lu bytes in %u run(s); running app %lu bytes",
          (unsigned long)in.size, in.runs, (unsigned long)in.own_len);

    if (read_file(OGF_PATH, &n) != 0) {
        drawf(4, COL_RED, "Cannot open %s", OGF_PATH);
        finish(1, 6);
    }
    rc = ogp_check_image(g_file, n, &in, &img, why, sizeof why);
    if (rc != OGP_OK) {
        drawf(4, COL_RED, "%s: %s", OGF_PATH, ogp_rc_text(rc));
        drawf(5, COL_RED, "%s", why);
        drawf(6, COL_RED, "Nothing was written.");
        finish(1, 8);
    }
    drawf(4, COL_WHITE, "File %s: %lu bytes, version %lu, CRC %08lx", OGF_PATH, (unsigned long)n,
          (unsigned long)img.version, (unsigned long)img.crc);
    if (img.same) {
        drawf(5, COL_YELLOW, "The drive already runs this firmware. Nothing to do.");
        finish(0, 7);
    }

    drawf(6, COL_YELLOW, "Writing NETGD.OGF on the card (header last). Do not power off.");
    rc = ogp_write_image(&d, &img, &after);
    if (rc != OGP_OK) {
        drawf(7, COL_RED, "%s", ogp_rc_text(rc));
        drawf(8, COL_RED, "Drive: state %s, %s", ogp_st_text(after.st), ogp_why_text(after.why));
        drawf(9, COL_GREY, "The running firmware is unchanged. Run this program again.");
        finish(1, 11);
    }
    drawf(7, COL_GREEN, "Written and verified by the drive (%lu sectors).", (unsigned long)(img.size / 512));
    if (!(after.flags & OGP_F_ALLOWED))
        drawf(8, COL_YELLOW, "This boot cannot ask the resident again: power-cycle to install.");

    drawf(12, COL_WHITE, "Hold A or START to install now (the drive restarts).");
    drawf(13, COL_WHITE, "B: not now (the next power-on installs it).");
    ogp_confirm_init(&c, CONT_A | CONT_START, CONT_B, CONT_A | CONT_B | CONT_X | CONT_Y | CONT_START);
    for (;;) {
        int present;
        uint32_t b = pad(&present);
        r = ogp_confirm_feed(&c, present, b, (uint32_t)timer_ms_gettime64());
        if (r) break;
        thd_sleep(20);
    }
    if (r < 0) {
        drawf(14, COL_YELLOW, "%s", ogp_rc_text(OGP_E_CANCELLED));
        finish(0, 16);
    }
    g_prog_row = 15;
    rc = ogp_apply(&d, &img, 60000, &after);
    if (rc == OGP_OK) {
        drawf(16, COL_GREEN, "Installed: the drive runs the new firmware (%lu bytes).", (unsigned long)after.own_len);
        finish(0, 18);
    }
    drawf(16, rc == OGP_E_UNCONFIRMED ? COL_YELLOW : COL_RED, "%s", ogp_rc_text(rc));
    if (rc == OGP_E_APPLY) drawf(17, COL_RED, "Drive: %s", ogp_why_text(after.why));
    finish(1, 18);
    return 0;
}
