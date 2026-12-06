/* KOS build: ngdev on top of KOS g1ata (the secondary IDE disk = the SD card).
   KOS g1ata has no timeouts (design 2.3), so a watchdog thread aborts after 60 s without
   progress (design 8, "firmware does not answer"). */
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <kos.h>
#include <dc/g1ata.h>
#include "ngdev.h"

int ngdev_use_dma;
static int inited;
static int dma_proven;                   /* a DMA command has succeeded: never fall back after that */
static uint32_t nsectors;
static volatile uint64_t busy_since;     /* 0 = idle; a 64-bit value: written and read with IRQs off */
static uint8_t *bounce;                  /* 32-byte aligned, 256 sectors */
static int watch_started;

static void set_busy(uint64_t v)
{
    irq_mask_t m = irq_disable();
    busy_since = v;
    irq_restore(m);
}

static void *watchdog(void *arg)
{
    (void)arg;
    for (;;) {
        uint64_t b;
        irq_mask_t m;
        thd_sleep(1000);
        m = irq_disable();               /* the SH-4 has no atomic 64-bit load: take a consistent copy */
        b = busy_since;
        irq_restore(m);
        if (b && timer_ms_gettime64() - b > 60000) {
            dbglog(DBG_ERROR, "netgd-recv: G1 ATA call stuck for 60 s, aborting\n");
            /* Ending the write session from here is not possible: the stuck call holds the G1 mutex
               and the bus.  The session (and the ejected disc) is left to the next run / a reset. */
            arch_abort();
        }
    }
    return NULL;
}

static void start_watch(void)
{
    if (watch_started) return;
    watch_started = 1;
    thd_create(1, watchdog, NULL);
}

void ngdev_watch_begin(void) { start_watch(); set_busy(timer_ms_gettime64()); }
void ngdev_watch_end(void) { set_busy(0); }

int ngdev_probe_slave(uint32_t ms)
{
    uint64_t t0;
    uint8_t st = 0xFF;
    int rc = -1;
    /* also after ngdev_init: netgd-mgr asks again at every ARM (device 1 is closed between its sessions) */
    if (g1_ata_mutex_lock() != 0) return -1;
    *(volatile uint8_t *)0xA05F7098 = 0xF0;             /* DEVICE: the slave, LBA */
    t0 = timer_ms_gettime64();
    while (timer_ms_gettime64() - t0 < ms) {
        st = *(volatile uint8_t *)0xA05F7018;           /* Alt Status */
        if (st != 0xFF && !(st & 0x80)) { rc = 0; break; }
    }
    *(volatile uint8_t *)0xA05F7098 = 0xA0;             /* back to the master (the GD-ROM) */
    g1_ata_mutex_unlock();
    if (rc) dbglog(DBG_WARNING, "netgd-recv: device 1 does not answer (status %02x)\n", st);
    return rc;
}

/* KOS g1_ata_init's scan sends IDENTIFY to device 1 and then waits for BSY to clear with no limit: a device 1 that
   takes the command and never answers (NetGD b4 while its SD session is not armed, R236) hangs the caller for good.
   Ask first, with a limit: BSY clear before the command (0xFF = nothing there), then IDENTIFY, then BSY clear with
   DRQ within `ms`; the 256 words are read and dropped.  -1: g1_ata_init is not called.  A command left pending
   here stays BSY on device 1 (b4's next ARM ends it with ABRT); nothing else is sent to it. */
#define NGDEV_IDENT_MS 3000
static int identify_probe(uint32_t ms)
{
    volatile uint8_t *alt = (volatile uint8_t *)0xA05F7018, *stat = (volatile uint8_t *)0xA05F709C;
    volatile uint8_t *dsel = (volatile uint8_t *)0xA05F7098, *cmd = (volatile uint8_t *)0xA05F709C;
    volatile uint16_t *data = (volatile uint16_t *)0xA05F7080;
    uint64_t t0;
    uint8_t st = 0xFF;
    int rc = -1, ready = 0;
    if (g1_ata_mutex_lock() != 0) return -1;
    *dsel = 0xF0;                                       /* the slave, LBA (as g1_ata_scan) */
    thd_sleep(1);                                       /* the status is the slave's only 400 ns after the select */
    t0 = timer_ms_gettime64();
    while (timer_ms_gettime64() - t0 < ms) {
        st = *alt;
        if (st != 0xFF && !(st & 0x80)) { ready = 1; break; }
    }
    if (ready) {
        *(volatile uint8_t *)0xA05F7088 = 0;            /* sector count, LBA low / mid / high: 0 (as g1_ata_scan) */
        *(volatile uint8_t *)0xA05F708C = 0;
        *(volatile uint8_t *)0xA05F7090 = 0;
        *(volatile uint8_t *)0xA05F7094 = 0;
        *cmd = 0xEC;                                    /* IDENTIFY DEVICE */
        thd_sleep(1);                                   /* well past the 400 ns before BSY is valid */
        t0 = timer_ms_gettime64();
        while (timer_ms_gettime64() - t0 < ms) {
            st = *alt;
            if (st == 0xFF || (st & 0x80)) continue;
            if (st & 0x21) break;                       /* ERR / DF: not an ATA disk (an ATAPI device aborts IDENTIFY) */
            if (st & 0x08) {                            /* DRQ: the data is there */
                for (int i = 0; i < 256; i++) (void)*data;
                rc = 0;
                break;
            }
        }
        (void)*stat;                                    /* STATUS (not ALT): clears a pending INTRQ */
    }
    *dsel = 0xA0;                                       /* back to the master (the unlock does it on retail units only) */
    g1_ata_mutex_unlock();
    if (rc) dbglog(DBG_WARNING, "netgd-recv: device 1 IDENTIFY: no answer within %u ms (status %02x)\n", (unsigned)ms, st);
    return rc;
}

int ngdev_init(void)
{
    kos_blockdev_t bd;
    uint64_t cnt;
    if (inited) return 0;
    if (identify_probe(NGDEV_IDENT_MS) != 0) return -1;
    if (g1_ata_init() != 0) return -1;
    if (g1_ata_blockdev_for_device(0, &bd) != 0) {
        g1_ata_shutdown();                              /* scanned with no device: the next ngdev_init scans again */
        return -1;
    }
    cnt = bd.count_blocks(&bd);
    free(bd.dev_data);
    /* KOS g1ata: block_count = max_lba + 1, but IDENTIFY's "max_lba" (words 60..61 / 100..103) is already
       the NUMBER of user sectors, and g1ata itself refuses sector + count > max_lba: one sector too many. */
    nsectors = cnt ? (uint32_t)(cnt - 1) : 0;
    bounce = (uint8_t *)memalign(32, 256 * 512);
    if (!bounce) { g1_ata_shutdown(); return -1; }
    start_watch();
    inited = 1;
    return 0;
}

uint32_t ngdev_sectors(void) { return nsectors; }

/* One transfer.  DMA that fails before any DMA command has ever worked (the first reads at mount
   time) is repeated once as PIO; if that works, DMA is switched off for the rest of the run. */
int ngdev_read(uint32_t lba, uint32_t n, void *buf)
{
    int r;
    uint8_t *use = (uint8_t *)buf;
    if (!inited || n > 256) return -1;
    if (ngdev_use_dma && ((uintptr_t)buf & 31)) use = bounce;
    set_busy(timer_ms_gettime64());
    r = ngdev_use_dma ? g1_ata_read_lba_dma(lba, n, use, 1) : g1_ata_read_lba(lba, n, use);
    set_busy(0);
    if (r != 0 && ngdev_use_dma && !dma_proven) {
        set_busy(timer_ms_gettime64());
        r = g1_ata_read_lba(lba, n, use);
        set_busy(0);
        if (r == 0) {
            ngdev_use_dma = 0;
            dbglog(DBG_WARNING, "netgd-recv: DMA read failed at mount time, PIO from now on\n");
        }
    } else if (r == 0 && ngdev_use_dma) {
        dma_proven = 1;
    }
    if (r != 0) return -1;
    if (use != buf) memcpy(buf, use, (size_t)n * 512);
    return 0;
}

int ngdev_write(uint32_t lba, uint32_t n, const void *buf)
{
    int r;
    const uint8_t *use = (const uint8_t *)buf;
    if (!inited || n > 256) return -1;
    if (ngdev_use_dma && ((uintptr_t)buf & 31)) { memcpy(bounce, buf, (size_t)n * 512); use = bounce; }
    set_busy(timer_ms_gettime64());
    r = ngdev_use_dma ? g1_ata_write_lba_dma(lba, n, use, 1) : g1_ata_write_lba(lba, n, use);
    set_busy(0);
    if (r != 0 && ngdev_use_dma && !dma_proven) {
        set_busy(timer_ms_gettime64());
        r = g1_ata_write_lba(lba, n, use);
        set_busy(0);
        if (r == 0) {
            ngdev_use_dma = 0;
            dbglog(DBG_WARNING, "netgd-recv: DMA write failed before any DMA worked, PIO from now on\n");
        }
    } else if (r == 0 && ngdev_use_dma) {
        dma_proven = 1;
    }
    return r == 0 ? 0 : -1;
}

int ngdev_flush(void)
{
    int r;
    if (!inited) return 0;
    set_busy(timer_ms_gettime64());
    r = g1_ata_flush();
    set_busy(0);
    return r == 0 ? 0 : -1;
}
