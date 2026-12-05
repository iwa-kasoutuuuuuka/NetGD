/* cdvar: CD_READ's forms against the two synthetic images of `mksdcard.py --set cdvar` (LOG R224).
 *
 * For each case of cases.h (made by tools/mksdcard/cdvar_cases.py): the packet goes to the drive as it is
 * (PIO, or G1 DMA of exactly the expected length), and the bytes' length and CRC-32 -- or the sense of a
 * refusal -- are compared with what is expected. One `CV` line a case on the dcload console, `CV_SUMMARY` last.
 *
 * Read-only: CD_READ (0x30), CD_READ2 (0x31), TEST UNIT READY, REQ_ERROR, and the GDEMU menu command
 * `52 82 n` to mount the images (and the one to go back to). KOS-only glue around gdprobe's transport
 * (../gdprobe/gdraw.c). Meant for NetGD; on a stock GDEMU build with CV_STOCK=1 (skips the reads stock was
 * never asked: it has hung on two unusual ones, LOG R176 / R183).
 *
 * Build: make GDI=<n> CDI=<n> [RET=<n>] [STOCK=1]   (n = position in the menu's list, see README_ja.md) */
#include <kos.h>
#include <stdio.h>
#include <string.h>
#include "gdraw.h"
#include "hash.h"

/* the first maple scan before main() ends after 2 s: a VMU that never answers maple no longer hangs the start
   (ng_maple_wait.h, LOG R221/R227) */
#include "../netgd-recv/src/ng_maple_wait.h"
#define maple_wait_scan ng_maple_wait_scan
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);
#undef maple_wait_scan

#ifndef CV_GDI
#define CV_GDI 0
#endif
#ifndef CV_CDI
#define CV_CDI 0
#endif
#ifndef CV_RET
#define CV_RET 0
#endif
#ifndef CV_STOCK
#define CV_STOCK 0
#endif

typedef struct {
    const char *name;
    uint8_t img;        /* 20 = the GDI, 21 = the CDI */
    uint8_t dma;
    uint8_t cdb[12];
    uint8_t ok;         /* 1 = data expected, 0 = CHECK CONDITION */
    uint32_t len, crc, sense;
    uint8_t spec;       /* 1 = not measured on stock */
    uint8_t late;       /* the pass it runs in: 0, 1 (DMA of the new forms), 2 (their padded tails) */
} cv_case;
#include "cases.h"

#define NCASE (sizeof(cv_cases) / sizeof(cv_cases[0]))
#define BUF_BYTES (512u * 1024u)
#define GUARD 64u
#define FILL 0x5A
static uint8_t g_buf[BUF_BYTES + GUARD] __attribute__((aligned(32)));
static gd_ops g_ops;

static const char *rc_name(int rc)
{
    static const char *n[] = {"ok", "check", "timeout", "busy", "proto", "refused"};
    return rc >= 0 && rc <= 5 ? n[rc] : "?";
}

/* REQ_ERROR: key << 16 | ASC << 8 | ASCQ (0xFFFFFF if it could not be read). */
static uint32_t sense(void)
{
    uint8_t c[12] = {0x13, 0, 0, 0, 10}, d[10];
    gd_result r;
    memset(d, 0, sizeof(d));
    if (g_ops.packet(g_ops.ctx, c, d, sizeof(d), 2000, &r) != GD_OK || r.total < 10)
        return 0xFFFFFFu;
    return ((uint32_t)(d[2] & 0x0F) << 16) | ((uint32_t)d[8] << 8) | d[9];
}

/* `52 82 n`, then TEST UNIT READY until the disc is there (stock: ~350 ms, LOG R119). */
static int mount(int n)
{
    uint8_t c[12] = {0x52, 0x82, (uint8_t)n, (uint8_t)(n >> 8)}, tur[12] = {0};
    gd_result r;
    uint64_t t0 = g_ops.now_us(g_ops.ctx);
    uint32_t s = 0;
    int rc = g_ops.packet(g_ops.ctx, c, NULL, 0, 10000, &r);
    if (rc != GD_OK) {
        printf("CV_MOUNT n=%d rc=%s sense=%06lx\n", n, rc_name(rc), (unsigned long)(rc == GD_CHECK ? sense() : 0));
        return -1;
    }
    for (;;) {
        rc = g_ops.packet(g_ops.ctx, tur, NULL, 0, 2000, &r);
        if (rc == GD_OK)
            break;
        if (rc != GD_CHECK || g_ops.now_us(g_ops.ctx) - t0 > 15000000u) {
            printf("CV_MOUNT n=%d not ready rc=%s sense=%06lx\n", n, rc_name(rc), (unsigned long)s);
            return -1;
        }
        s = sense();
        g_ops.sleep_ms(g_ops.ctx, 50);
    }
    printf("CV_MOUNT n=%d ready ms=%lu\n", n, (unsigned long)((g_ops.now_us(g_ops.ctx) - t0) / 1000u));
    return 0;
}

/* Is image `img` the disc? Its boot sector carries "NETGD-PROBE img=NN" at 0x100 (mksdcard). */
static int ident(int img)
{
    uint32_t fad = img == 20 ? 45150u : 11852u;
    uint8_t c[12] = {0x30, (uint8_t)(img == 20 ? 0x24 : 0x28), (uint8_t)(fad >> 16), (uint8_t)(fad >> 8), (uint8_t)fad,
                     0, 0, 0, 0, 0, 1};
    char want[24];
    gd_result r;
    int rc = g_ops.packet(g_ops.ctx, c, g_buf, 2048, 5000, &r);
    snprintf(want, sizeof(want), "NETGD-PROBE img=%02d", img);
    if (rc == GD_CHECK)
        (void)sense();
    if (rc != GD_OK || r.total != 2048 || memcmp(g_buf + 0x100, want, strlen(want)) != 0) {
        printf("CV_IDENT img=%d rc=%s len=%lu: not the cdvar image (check GDI= / CDI=)\n", img, rc_name(rc),
               (unsigned long)r.total);
        return -1;
    }
    printf("CV_IDENT img=%d ok\n", img);
    return 0;
}

/* One case. 1 pass, 0 fail, -1 the drive stopped answering (the run ends). */
static int run_case(const cv_case *k)
{
    gd_result r;
    gd_dma d;
    uint32_t got = 0, crc = 0, sn = 0, ext = 0, i;
    char hex[25];
    int rc, pass;
    for (i = 0; i < 12; i++)
        snprintf(hex + 2 * i, 3, "%02x", k->cdb[i]);
    memset(&d, 0, sizeof(d));
    if (k->dma) {
        /* Exactly the expected bytes (stock answers an exact-length DMA, LOG R191); the buffer is a whole
         * number of 32-byte blocks more, filled, so what the engine wrote shows. */
        uint32_t blen = (k->len + 31u) & ~31u;
        memset(g_buf, FILL, blen + GUARD);
        rc = g_ops.packet_dma(g_ops.ctx, k->cdb, g_buf, blen + GUARD, k->len, 30000, &r, &d);
        if (rc == GD_OK && d.done) {
            /* The engine went idle: it moved the programmed length. (G1_ATA_DMA_LENGTH reads back the length
             * programmed, not what is left -- HW 2026-12-05: left = len on every good read -- so `left` is
             * only printed.) The CRC over those bytes says whether they are the sectors: bytes that never
             * came are still the fill; `ext` is where the written part ends. */
            got = k->len;
            for (ext = blen + GUARD; ext > 0 && g_buf[ext - 1] == FILL; ext--)
                ;
        }
    } else {
        rc = g_ops.packet(g_ops.ctx, k->cdb, g_buf, BUF_BYTES, 60000, &r);
        got = r.total;
    }
    if (rc == GD_CHECK)
        sn = sense();
    if (rc == GD_OK && got <= BUF_BYTES)
        crc = crc32_calc(g_buf, got);
    if (k->ok)
        pass = rc == GD_OK && got == k->len && crc == k->crc && (!k->dma || ext <= ((k->len + 31u) & ~31u));
    else
        pass = rc == GD_CHECK && sn == k->sense;
    printf("CV %-17s img=%d %s cdb=%s rc=%s len=%lu crc=%08lx sense=%06lx us=%lu", k->name, k->img, k->dma ? "dma" : "pio",
           hex, rc_name(rc), (unsigned long)got, (unsigned long)crc, (unsigned long)sn, (unsigned long)r.us);
    if (k->dma)
        printf(" ext=%lu left=%lu done=%d drq=%d", (unsigned long)ext, (unsigned long)d.len_left, d.done, d.drq);
    if (pass)
        printf(" PASS\n");
    else if (k->ok)
        printf(" FAIL want len=%lu crc=%08lx\n", (unsigned long)k->len, (unsigned long)k->crc);
    else
        printf(" FAIL want sense=%06lx\n", (unsigned long)k->sense);
    if (rc == GD_TIMEOUT || rc == GD_BUSY || rc == GD_PROTO)
        return -1;
    return pass;
}

/* 0 not run, 1 pass, 2 fail, 3 skipped, 4 the one the drive stopped on */
static uint8_t g_state[NCASE];

static void list(const char *tag, int st)
{
    unsigned i, n = 0;
    for (i = 0; i < NCASE; i++)
        n += g_state[i] == st;
    printf("%s n=%u", tag, n);
    for (i = 0; i < NCASE; i++)
        if (g_state[i] == st)
            printf(" %s", cv_cases[i].name);
    printf("\n");
}

int main(int argc, char **argv)
{
    static const struct { int img, n; } sets[2] = {{20, CV_GDI}, {21, CV_CDI}};
    char line[160];
    unsigned npass = 0, nfail = 0, nskip = 0, s, i, pass;
    int stop = 0;
    (void)argc;
    (void)argv;
    gdraw_get_ops(&g_ops);
    gdraw_bus_prepare(line, sizeof(line));
    printf("CV_START cases=%u gdi=%d cdi=%d ret=%d stock=%d bus: %s\n", (unsigned)NCASE, CV_GDI, CV_CDI, CV_RET, CV_STOCK, line);
    /* Pass 0: every case but the late ones, image by image. Pass 1: DMA reads of the new forms that are whole
     * 32-byte blocks. Pass 2: the ones with a padded tail. A drive that stops in a pass has answered every
     * case of the passes before. */
    for (pass = 0; pass < 3 && !stop; pass++) {
        for (s = 0; s < 2 && !stop; s++) {
            unsigned todo = 0;
            int up;
            for (i = 0; i < NCASE; i++)
                todo += cv_cases[i].img == sets[s].img && cv_cases[i].late == pass && !(CV_STOCK && cv_cases[i].spec);
            up = todo != 0 && sets[s].n != 0 && mount(sets[s].n) == 0 && ident(sets[s].img) == 0;
            for (i = 0; i < NCASE && !stop; i++) {
                const cv_case *k = &cv_cases[i];
                int r;
                if (k->img != sets[s].img || k->late != pass)
                    continue;
                if (!up || (CV_STOCK && k->spec)) {
                    g_state[i] = 3;
                    nskip++;
                    continue;
                }
                r = run_case(k);
                if (r < 0) {
                    printf("CV_ABORT at %s: the drive did not answer; power-cycle before the next run\n", k->name);
                    g_state[i] = 4;
                    stop = 1;
                    nfail++;
                } else if (r) {
                    g_state[i] = 1;
                    npass++;
                } else {
                    g_state[i] = 2;
                    nfail++;
                }
            }
        }
    }
    if (CV_RET != 0 && !stop)
        (void)mount(CV_RET);
    if (nfail)
        list("CV_FAILED", 2);
    if (stop) {
        /* What was answered before the stop, and what was never sent. */
        list("CV_RAN_OK", 1);
        list("CV_STOPPED_AT", 4);
        list("CV_NOT_RUN", 0);
    }
    printf("CV_SUMMARY pass=%u fail=%u skipped=%u not_run=%u %s\n", npass, nfail, nskip, (unsigned)NCASE - npass - nfail - nskip,
           stop ? "ABORTED" : nfail == 0 && nskip == 0 ? "ALL PASS" : nfail == 0 ? "no failure" : "FAILED");
    return 0;
}
