/* netgd-ogfput, KOS: one ATAPI PACKET to the PRIMARY (GD-ROM) device through the G1 ATA registers,
 * under g1_ata_mutex_lock. Plain ATAPI PIO; data-in in DRQ blocks (the byte count each time), data-out
 * as NetGD b4 asks for it (mcu/netgd/src/b4_ogf.rs): one DRQ block of 512 bytes with PIO write flow
 * control, so DRQ (Alt Status) is looked at before EVERY word: the drive's write FIFO holds 32 words
 * and DRQ drops while it is full. NOT run on hardware. */
#include <stdint.h>
#include <string.h>
#include <kos.h>
#include <dc/g1ata.h>
#include "ogfput.h"
#include "ata_kos.h"

#define G1_ALTSTATUS    0xA05F7018
#define G1_DATA         0xA05F7080
#define G1_ERROR        0xA05F7084
#define G1_FEATURES     0xA05F7084
#define G1_IREASON      0xA05F7088
#define G1_MID          0xA05F7090
#define G1_HIGH         0xA05F7094
#define G1_STATUS       0xA05F709C
#define G1_COMMAND      0xA05F709C
#define SR_ERR 0x01
#define SR_DRQ 0x08
#define SR_BSY 0x80

#define OUT8(a, v)  (*(volatile uint8_t *)(a) = (v))
#define OUT16(a, v) (*(volatile uint16_t *)(a) = (v))
#define IN8(a)      (*(volatile uint8_t *)(a))
#define IN16(a)     (*(volatile uint16_t *)(a))

static uint64_t g_deadline;

/* The G1 ATA bus protection (KOS cdrom_init's first half, without its syscall_gdrom_init: no
 * command goes to the drive). After a MIL-CD boot (dcload-ip from GDmenu) the system ASIC keeps the
 * GD-ROM registers blocked until the BIOS is read across the bus once; without this no packet ever
 * reaches the drive (HW 12-04, P4-1: b4 saw no command at all). Returns the status before (3 = passed). */
uint32_t ata_kos_bus_enable(void)
{
    volatile uint32_t *react = (volatile uint32_t *)(G1_ATA_BUS_PROTECTION | 0xA0000000);
    volatile uint32_t *state = (volatile uint32_t *)(G1_ATA_BUS_PROTECTION_STATUS | 0xA0000000);
    volatile uint32_t *bios = (volatile uint32_t *)0xA0000000;
    uint32_t before = *state, p;
    if (before != G1_ATA_BUS_PROTECTION_STATUS_PASSED) {
        g1_ata_mutex_lock();
        if (*(volatile uint16_t *)0xA0000000 == 0xe6ff) {
            *react = 0x3ff;
            for (p = 0; p < 0x400 / 4; p++) (void)bios[p];
        } else {
            *react = 0x1fffff;
            for (p = 0; p < 0x200000 / 4; p++) (void)bios[p];
        }
        g1_ata_mutex_unlock();
    }
    return before;
}

/* (Alt Status & mask) == want before the command's deadline; 0 ok, -1 timeout */
static int wait_for(uint8_t mask, uint8_t want)
{
    while ((IN8(G1_ALTSTATUS) & mask) != want)
        if (timer_ms_gettime64() > g_deadline) return -1;
    return 0;
}

/* Wait for the end of BSY; then the status (a Status read: it acknowledges INTRQ). */
static int settle(uint8_t *st)
{
    if (wait_for(SR_BSY, 0)) return -1;
    *st = IN8(G1_STATUS);
    return 0;
}

int ata_kos_packet(void *ctx, const uint8_t cdb[12], int dir, uint8_t *buf, uint32_t len, uint32_t *got,
                   uint8_t *err, uint32_t timeout_ms)
{
    int rc = OGP_IO_TIMEOUT, i;
    uint8_t st;
    uint32_t n_in = 0;
    (void)ctx;
    if (got) *got = 0;
    if (err) *err = 0;
    g_deadline = timer_ms_gettime64() + timeout_ms;
    if (g1_ata_mutex_lock() != 0) return OGP_IO_PROTO;
    g1_ata_select_device(G1_ATA_MASTER);
    if (wait_for(SR_BSY | SR_DRQ, 0)) goto out;
    OUT8(G1_FEATURES, 0);                                   /* PIO */
    OUT8(G1_MID, 0xFE);                                     /* byte count limit for data-in */
    OUT8(G1_HIGH, 0xFF);
    OUT8(G1_COMMAND, 0xA0);                                 /* PACKET */
    if (wait_for(SR_BSY | SR_DRQ, SR_DRQ)) goto out;
    for (i = 0; i < 6; i++) OUT16(G1_DATA, (uint16_t)(cdb[2 * i] | (cdb[2 * i + 1] << 8)));
    for (;;) {
        uint32_t bc, k;
        if (settle(&st)) goto out;
        if (st & SR_ERR) {
            if (err) *err = IN8(G1_ERROR);
            rc = OGP_IO_CHECK;
            goto out;
        }
        if (!(st & SR_DRQ)) break;                          /* the completion */
        bc = (uint32_t)IN8(G1_MID) | ((uint32_t)IN8(G1_HIGH) << 8);
        if (IN8(G1_IREASON) & 0x02) {                       /* I/O = 1: data-in */
            if (dir != OGP_DIR_IN) { rc = OGP_IO_PROTO; goto out; }
            for (k = 0; k < bc; k += 2) {
                uint16_t w = IN16(G1_DATA);
                if (buf && n_in < len) buf[n_in] = (uint8_t)w;
                if (buf && n_in + 1 < len) buf[n_in + 1] = (uint8_t)(w >> 8);
                n_in += 2;
            }
        } else {                                            /* data-out */
            if (dir != OGP_DIR_OUT || bc != len || len % 2) { rc = OGP_IO_PROTO; goto out; }
            for (k = 0; k < len; k += 2) {
                /* flow control: DRQ only while the drive's FIFO has room */
                if (wait_for(SR_DRQ, SR_DRQ)) goto out;
                OUT16(G1_DATA, (uint16_t)(buf[k] | (buf[k + 1] << 8)));
            }
            /* the drive raises BSY after the last word itself; then it writes the card */
        }
    }
    if (got) *got = n_in < len ? n_in : len;
    rc = OGP_IO_OK;
out:
    g1_ata_mutex_unlock();
    return rc;
}
