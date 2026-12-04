/* One ATAPI PACKET command to the primary (GD-ROM) device = the transport under fwctl.c.
   KOS build: fwxfer_kos.c (G1 registers).  Host tests: test/fwctl_sim.c (a packet-level model
   of the firmware), so fwctl.c itself -- the packet layouts and the UNIT ATTENTION retry --
   is built and tested on the host. */
#ifndef NG_FWXFER_H
#define NG_FWXFER_H
#include <stdint.h>

/* data/alloc: data-in buffer (alloc 0 = none).  Returns 0 ok, -1 error/timeout.
   *err receives the ATA error register after a CHECK CONDITION (sense key = *err >> 4),
   0 for a timeout / transport failure. */
int fw_xfer(const uint8_t pkt[12], void *data, uint32_t alloc, uint32_t *got, uint8_t *err);

/* 0 (default): the fixed waits of fw_xfer (up to about 39 s for one command, 30 s of it for BSY after the packet).
   Otherwise every command ends within this many ms however the drive behaves (netgd-t2's identification of the
   drive: a stock GDEMU that stays BSY must not hold the PC's connection past its timeout). */
extern uint32_t fw_xfer_limit_ms;

/* The G1 ATA bus protection (KOS cdrom_init's first half, without its syscall: no command goes to the drive).
   After a MIL-CD boot (dcload-ip from GDmenu) the system ASIC blocks the GD-ROM registers until the BIOS is read
   across the bus once; without this no packet reaches the drive (netgd-ogfput, HW 2026-12-04).  KOS build:
   fwxfer_kos.c; host: a no-op.  Returns the protection status before (3 = passed). */
uint32_t fw_bus_enable(void);

/* What the last fw_bus_enable saw (diagnostics; host: filled by the model).  The BIOS read-through runs with
   interrupts off: the controller checks the words in order, and another thread reading the ROM in between (the
   BIOS font of a screen redraw) breaks the check (netgd-mgr, HW 2026-12-04). */
typedef struct {
    uint32_t calls;             /* fw_bus_enable calls so far */
    uint32_t before, after;     /* G1_ATA_BUS_PROTECTION_STATUS at the start / after the read-through (3 = passed) */
    uint32_t ms;                /* how long the read-through took (0: none was needed) */
    uint32_t custom_bios;       /* 1: the 1 KiB (0xe6ff) variant */
} fw_bus_info_t;
extern fw_bus_info_t fw_bus_last;
uint32_t fw_bus_status(void);   /* the protection status now (3 = passed) */

/* A trace of every fw_xfer (diagnostics: netgd-mgr GET /api/debug, the screen).  step = where the command ended. */
enum {
    FWX_LOCK = 0,               /* g1_ata_mutex_lock failed */
    FWX_IDLE,                   /* waiting for BSY=0 DRQ=0 before the PACKET command */
    FWX_DRQ,                    /* waiting for DRQ after A0 (the drive asks for the 12 packet bytes) */
    FWX_BSY,                    /* waiting for BSY=0 after the packet */
    FWX_CHECK,                  /* the drive ended the command with ERR (CHECK CONDITION) */
    FWX_DRAIN,                  /* waiting for BSY=0 DRQ=0 after the data-in phase */
    FWX_DRAIN_ERR,              /* ERR after the data-in phase */
    FWX_DONE,                   /* ok */
    FWX_NSTEPS
};
static inline const char *fw_xfer_step_name(int s)
{
    static const char *const n[FWX_NSTEPS] = { "lock", "idle", "drq", "bsy", "check", "drain", "drain_err", "done" };
    return s >= 0 && s < FWX_NSTEPS ? n[s] : "?";
}
typedef struct {
    uint32_t seq;               /* 1, 2, ... (0 = no command yet) */
    uint32_t t_start;           /* timer ms at the start */
    uint32_t ms;                /* how long it took */
    uint16_t step_ms[FWX_NSTEPS];   /* ms from the start when each step was reached (0xFFFF = not reached) */
    uint8_t pkt[4];             /* the first packet bytes (E0 03 ...) */
    uint8_t step;               /* FWX_* where it ended */
    uint8_t timeout;            /* 1: that step timed out, 2: the fw_xfer_limit_ms deadline passed */
    int8_t rc;
    uint8_t status, altstatus, error, ireason, devsel;  /* the registers at the end (ireason = sector count) */
    uint16_t bytecount;         /* byte count high:low at the end */
    uint16_t bytecount_data;    /* the byte count of the data-in phase (0 if none) */
    uint32_t got;
    uint32_t bus;               /* the bus protection status at the start */
} fw_xfer_trace_t;
#define FW_XFER_RING 8
extern fw_xfer_trace_t fw_xfer_ring[FW_XFER_RING];  /* entry seq % FW_XFER_RING */
extern fw_xfer_trace_t fw_xfer_fail;                /* the last one that failed (seq 0 = none) */
extern volatile uint32_t fw_xfer_seq;               /* the last seq written */

/* After a failed command: select device 0 again, read STATUS (clears a pending INTRQ), drain a data-in phase the
   drive may still hold, wait up to ms for BSY=0.  Never sends a command.  0 = the drive looks idle (BSY=0 DRQ=0,
   status not FF); the registers seen go to *tr (may be NULL). */
int fw_xfer_recover(uint32_t ms, fw_xfer_trace_t *tr);

#endif
