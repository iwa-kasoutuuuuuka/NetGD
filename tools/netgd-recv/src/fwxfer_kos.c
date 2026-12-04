/* KOS build: raw ATAPI PACKET to the PRIMARY (GD-ROM) device through the G1 ATA registers,
   under g1_ata_mutex_lock.  The plain ATAPI PIO protocol.  Nothing here has run on hardware.
   Wrapped in the 60 s G1 watchdog accounting of dev_kos.c (ngdev_watch_begin/end). */
#include <stdint.h>
#include <string.h>
#include <kos.h>
#include <dc/g1ata.h>
#include "fwxfer.h"
#include "ngdev.h"

#define G1_ALTSTATUS    0xA05F7018
#define G1_DATA         0xA05F7080
#define G1_ERROR        0xA05F7084
#define G1_FEATURES     0xA05F7084
#define G1_IREASON      0xA05F7088
#define G1_MID          0xA05F7090
#define G1_HIGH         0xA05F7094
#define G1_DEVSEL       0xA05F7098
#define G1_STATUS       0xA05F709C
#define G1_COMMAND      0xA05F709C
#define SR_ERR 0x01
#define SR_DRQ 0x08
#define SR_BSY 0x80

#define OUT8(a, v)  (*(volatile uint8_t *)(a) = (v))
#define OUT16(a, v) (*(volatile uint16_t *)(a) = (v))
#define IN8(a)      (*(volatile uint8_t *)(a))
#define IN16(a)     (*(volatile uint16_t *)(a))

uint32_t fw_xfer_limit_ms;
fw_bus_info_t fw_bus_last;
fw_xfer_trace_t fw_xfer_ring[FW_XFER_RING];
fw_xfer_trace_t fw_xfer_fail;
volatile uint32_t fw_xfer_seq;

uint32_t fw_bus_status(void)
{
    return *(volatile uint32_t *)(G1_ATA_BUS_PROTECTION_STATUS | 0xA0000000);
}

/* tools/netgd-ogfput/src/ata_kos.c ata_kos_bus_enable (HW-proven 2026-12-04, a single-threaded program).
   The read-through runs with interrupts off: the controller verifies the BIOS words in the order they cross the
   bus, so nothing else may read the ROM meanwhile -- in a threaded program (netgd-mgr) the screen thread draws
   with the BIOS font, which IS in that ROM, and a thread switch in the middle of the 2 MiB breaks the check. */
uint32_t fw_bus_enable(void)
{
    volatile uint32_t *react = (volatile uint32_t *)(G1_ATA_BUS_PROTECTION | 0xA0000000);
    volatile uint32_t *bios = (volatile uint32_t *)0xA0000000;
    uint32_t before = fw_bus_status(), p, custom = 0, ms = 0;
    fw_bus_last.calls++;
    if (before != G1_ATA_BUS_PROTECTION_STATUS_PASSED) {
        uint64_t t0;
        irq_mask_t m;
        g1_ata_mutex_lock();
        t0 = timer_ms_gettime64();
        m = irq_disable();
        if (*(volatile uint16_t *)0xA0000000 == 0xe6ff) {
            custom = 1;
            *react = 0x3ff;
            for (p = 0; p < 0x400 / 4; p++) (void)bios[p];
        } else {
            *react = 0x1fffff;
            for (p = 0; p < 0x200000 / 4; p++) (void)bios[p];
        }
        irq_restore(m);
        /* the result may need a moment (0 = in progress) */
        while (fw_bus_status() == G1_ATA_BUS_PROTECTION_STATUS_IN_PROGRESS && timer_ms_gettime64() - t0 < 2000) { }
        ms = (uint32_t)(timer_ms_gettime64() - t0);
        g1_ata_mutex_unlock();
    }
    fw_bus_last.before = before;
    fw_bus_last.after = fw_bus_status();
    fw_bus_last.ms = ms;
    fw_bus_last.custom_bios = custom;
    return before;
}
static uint64_t deadline;           /* fw_xfer_limit_ms: the whole command ends by then (0 = no limit) */
static fw_xfer_trace_t *cur;        /* the trace of the command in progress (under the G1 mutex) */
static uint64_t cur_t0;

static void mark(uint8_t step)
{
    uint64_t d = timer_ms_gettime64() - cur_t0;
    cur->step = step;
    cur->step_ms[step] = d > 0xFFFE ? 0xFFFE : (uint16_t)d;
}

static void snap(fw_xfer_trace_t *t)
{
    t->altstatus = IN8(G1_ALTSTATUS);
    t->error = IN8(G1_ERROR);
    t->ireason = IN8(G1_IREASON);
    t->bytecount = (uint16_t)(IN8(G1_MID) | (IN8(G1_HIGH) << 8));
    t->devsel = IN8(G1_DEVSEL);
}

/* wait until (status & mask) == want; 0 ok, -1 timeout */
static int wait_for(uint8_t mask, uint8_t want, uint32_t ms)
{
    uint64_t t0 = timer_ms_gettime64();
    while ((IN8(G1_ALTSTATUS) & mask) != want) {
        uint64_t t = timer_ms_gettime64();
        if (deadline && t > deadline) { cur->timeout = 2; return -1; }
        if (t - t0 > ms) { cur->timeout = 1; return -1; }
    }
    return 0;
}

int fw_xfer(const uint8_t pkt[12], void *data, uint32_t alloc, uint32_t *got, uint8_t *err)
{
    int rc = -1;
    uint8_t st;
    uint32_t seq = fw_xfer_seq + 1;
    fw_xfer_trace_t t;
    memset(&t, 0, sizeof t);
    memset(t.step_ms, 0xFF, sizeof t.step_ms);
    t.seq = seq ? seq : 1;
    memcpy(t.pkt, pkt, 4);
    t.bus = fw_bus_status();
    if (got) *got = 0;
    if (err) *err = 0;
    deadline = 0;
    if (g1_ata_mutex_lock() != 0) {
        t.rc = -1;
        fw_xfer_fail = t;
        return -1;
    }
    cur = &t;
    cur_t0 = timer_ms_gettime64();
    t.t_start = (uint32_t)cur_t0;
    deadline = fw_xfer_limit_ms ? cur_t0 + fw_xfer_limit_ms : 0;
    ngdev_watch_begin();
    g1_ata_select_device(G1_ATA_MASTER);
    mark(FWX_IDLE);
    if (wait_for(SR_BSY | SR_DRQ, 0, 2000)) goto out;
    OUT8(G1_FEATURES, 0);
    OUT8(G1_MID, alloc & 0xFF);
    OUT8(G1_HIGH, (alloc >> 8) & 0xFF);
    OUT8(G1_COMMAND, 0xA0);                                 /* PACKET */
    mark(FWX_DRQ);
    if (wait_for(SR_BSY | SR_DRQ, SR_DRQ, 2000)) goto out;
    for (int i = 0; i < 6; i++) OUT16(G1_DATA, (uint16_t)(pkt[2 * i] | (pkt[2 * i + 1] << 8)));
    mark(FWX_BSY);
    if (wait_for(SR_BSY, 0, 30000)) goto out;               /* a write session START may read LBA 0 from the card */
    st = IN8(G1_STATUS);
    if (st & SR_ERR) { mark(FWX_CHECK); if (err) *err = IN8(G1_ERROR); goto out; }
    if (st & SR_DRQ) {
        uint32_t n = (uint32_t)IN8(G1_MID) | ((uint32_t)IN8(G1_HIGH) << 8);
        uint8_t *p = (uint8_t *)data;
        uint32_t i;
        t.bytecount_data = (uint16_t)n;
        for (i = 0; i < n; i += 2) {
            uint16_t w = IN16(G1_DATA);
            if (p && i < alloc) p[i] = (uint8_t)w;
            if (p && i + 1 < alloc) p[i + 1] = (uint8_t)(w >> 8);
        }
        if (got) *got = n < alloc ? n : alloc;
        t.got = n < alloc ? n : alloc;
        mark(FWX_DRAIN);
        if (wait_for(SR_BSY | SR_DRQ, 0, 5000)) goto out;
        if (IN8(G1_STATUS) & SR_ERR) { mark(FWX_DRAIN_ERR); if (err) *err = IN8(G1_ERROR); goto out; }
    }
    mark(FWX_DONE);
    rc = 0;
out:
    /* No select of the SLAVE here: the firmware may not answer, and the next g1ata call
       (KOS g1_ata_* under the same mutex) selects its own device. */
    snap(&t);
    t.status = IN8(G1_STATUS);                              /* also acknowledges the INTRQ */
    t.ms = (uint32_t)(timer_ms_gettime64() - cur_t0);
    t.rc = (int8_t)rc;
    fw_xfer_ring[t.seq % FW_XFER_RING] = t;
    fw_xfer_seq = t.seq;
    if (rc) fw_xfer_fail = t;
    cur = NULL;
    ngdev_watch_end();
    g1_ata_mutex_unlock();
    return rc;
}

int fw_xfer_recover(uint32_t ms, fw_xfer_trace_t *tr)
{
    fw_xfer_trace_t t;
    uint64_t t0;
    uint32_t words = 0;
    uint8_t st;
    int rc;
    memset(&t, 0, sizeof t);
    memset(t.step_ms, 0xFF, sizeof t.step_ms);
    t.bus = fw_bus_status();
    if (g1_ata_mutex_lock() != 0) { if (tr) *tr = t; return -1; }
    t0 = timer_ms_gettime64();
    t.t_start = (uint32_t)t0;
    ngdev_watch_begin();
    OUT8(G1_DEVSEL, G1_ATA_MASTER);                         /* written directly: g1_ata_select_device may wait */
    (void)IN8(G1_ALTSTATUS);
    (void)IN8(G1_STATUS);                                   /* clears a pending INTRQ */
    t.step = FWX_IDLE;
    for (;;) {
        st = IN8(G1_ALTSTATUS);
        if (st != 0xFF && (st & (SR_BSY | SR_DRQ)) == SR_DRQ && words < 0x8000) {
            (void)IN16(G1_DATA);                            /* a data-in phase nobody read */
            words++;
            continue;
        }
        if (st != 0xFF && !(st & (SR_BSY | SR_DRQ))) break;
        if (timer_ms_gettime64() - t0 > ms) { t.timeout = 1; break; }
    }
    rc = t.timeout ? -1 : 0;
    if (!rc) t.step = FWX_DONE;
    t.got = words * 2;                                      /* bytes drained */
    snap(&t);
    t.status = IN8(G1_STATUS);
    t.ms = (uint32_t)(timer_ms_gettime64() - t0);
    t.rc = (int8_t)rc;
    ngdev_watch_end();
    g1_ata_mutex_unlock();
    if (tr) *tr = t;
    return rc;
}
