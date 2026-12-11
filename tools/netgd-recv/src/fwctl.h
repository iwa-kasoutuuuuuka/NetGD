/* The command layer to the NetGD firmware: 0xE0 IMAGE_CTL on the primary (GD-ROM)
   device -- VERSION, MOUNT_NAME, and the F6 write session (design 4.2).

   ALL of the firmware-facing packet layouts live in fwctl.c so that when the firmware
   side settles (mcu/netgd/src/ide.rs), this is the one file to fix.  fwctl.c sends
   its packets through fw_xfer (fwxfer.h): fwxfer_kos.c on the Dreamcast, the packet-level
   firmware model test/fwctl_sim.c in the host tests. */
#ifndef NG_FWCTL_H
#define NG_FWCTL_H
#include <stdint.h>

/* VERSION reply byte 5 */
#define FW_CAP_SESSION  0x01    /* WSESSION_BEGIN / END / STATUS */
#define FW_CAP_CHECKSUM 0x02    /* STATUS carries the FNV-1a of the last write command */
#define FW_CAP_DMA      0x04    /* IDENTIFY advertises MWDMA2 */
#define FW_CAP_STACK    0x08    /* STACK (sub-command 9): stack high-water mark (firmware feature stack-hw) */
#define FW_CAP_OGFW     0x10    /* NetGD b4: the BBA update of NETGD.OGF (E0 0A..0E, tools/netgd-ogfput) */
#define FW_CAP_SDW      0x20    /* NetGD b4 (R215): the SD write session, E0 10 ARM / 11 DISARM / 12 VERIFY / 13 INFO;
                                   device 1 answers only while armed, no per-write check value (the end VERIFY instead) */

typedef struct {
    uint8_t proto;              /* OGDM protocol version */
    uint8_t caps;               /* FW_CAP_* */
    char fwstr[25];             /* firmware version string */
} ng_fwinfo_t;

typedef struct {
    uint8_t flags;              /* bit0 media present, bit1 session, bit2 last write ok */
    uint32_t sectors_written;
    uint32_t failed_cmds;
    uint32_t last_lba;
    uint32_t last_count;
    uint32_t last_fnv;
    uint32_t part_lba;          /* first partition start (protected area boundary), 0 = unknown */
} ng_fwstatus_t;

/* STACK reply (common/stackmark/src/lib.rs, Report::encode).  Byte counts. */
typedef struct {
    uint8_t format;             /* reply layout version (1) */
    uint32_t reserved;          /* _stack_start - __sheap: the whole stack region */
    uint32_t used;              /* high-water mark since the firmware's reset; == reserved: overrun */
    uint32_t unpainted;         /* top bytes never painted (counted as used): the smallest `used` can show */
} ng_fwstack_t;

#define FW_ST_MEDIA   0x01
#define FW_ST_SESSION 0x02
#define FW_ST_LASTOK  0x04

/* 0 on success.  <0: no answer / not "OGDM" (a stock GDEMU, or no firmware). */
int fw_version(ng_fwinfo_t *out);

/* Eject the GD-ROM image and open the write session (WSESSION_BEGIN).  There is no fallback
   for a firmware without FW_CAP_SESSION: ng_session_open refuses to write to one. */
int fw_session_begin(const ng_fwinfo_t *fw);

/* End it.  mode 0: mount nothing, 1: previous selection / GDEMU.CFG default,
   2: mount the folder `name` (MOUNT_NAME chunks, then the end).  0 on success. */
int fw_session_end(const ng_fwinfo_t *fw, int mode, const char *name);

int fw_status(ng_fwstatus_t *out);

/* E0 09: the firmware's stack high-water mark.  Read-only.  Ask only when VERSION has FW_CAP_STACK
   (any other firmware answers ILLEGAL REQUEST).  0 on success, -1: no answer / not "NGSK". */
int fw_stack(ng_fwstack_t *out);

/* ---- NetGD b4's SD write session (R215, common/psload/src/sdw.rs, mcu/netgd/src/b4_sdw.rs) ----
   ARM:    E0 10 "NGSW" t_lo t_hi     device 1 = the whole SD card as an ATA disk until DISARM, a Dreamcast reset or
                                      t seconds without traffic (0 = the firmware's 120 s)
   DISARM: E0 11 "NGSW"
   VERIFY: E0 12 lba(4 LE) bytes(4 LE) flags   -> 16 bytes "NGSV" crc state bytes: the CRC-32 of `bytes` bytes from
           card sector `lba`, read from the card by the MCU (flags bit 0: go on from the previous VERIFY's CRC, the
           range must start where that one ended); at most FW_SDW_VERIFY_MAX bytes a command
   INFO:   E0 13                              -> 48 bytes "NGSW" (ng_sdwinfo_t) */
#define FW_SDW_VERIFY_MAX   (16u << 20)
#define FW_SDW_VERIFY_CHUNK (8u << 20)      /* what the app asks for in one VERIFY (well inside fw_xfer's 30 s) */
#define FW_SDW_INFO_ARMED   0x01
#define FW_SDW_INFO_CARD    0x02
typedef struct {
    uint8_t flags;              /* FW_SDW_INFO_* */
    uint8_t why;                /* the last refusal (psload::sdw::Why) */
    uint8_t end;                /* how the last session ended (1 DISARM, 2 timeout, 3 reset, 4 stop) */
    uint32_t cap, part_lba, vol_end;
    uint32_t wr_cmds, wr_sectors, rd_sectors;
    uint32_t refused, first_refused, io_err;
    uint8_t n_arm, runs;
    uint16_t left_s;
} ng_sdwinfo_t;
int fw_sdw_arm(uint16_t timeout_s, uint8_t *sense);
int fw_sdw_disarm(void);
int fw_sdw_info(ng_sdwinfo_t *out);
/* *crc: the finished CRC-32 of the range (chained with cont) */
int fw_sdw_verify(uint32_t lba, uint32_t bytes, int cont, uint32_t *crc);
/* the CRC-32 of a file of `size` bytes from card sector `lba`, in FW_SDW_VERIFY_CHUNK pieces */
int fw_sdw_verify_range(uint32_t lba, uint32_t size, uint32_t *crc);

/* ---- commands for the menu (netgd-menu), design docs/design/menu-app.md 5.2 ----
   All return 0 = success, -1 = failure.  `sense` (may be NULL) gets the sense key of the failure:
   5 ILLEGAL REQUEST (no such folder / no image / mount failed), 2 NOT READY, 6 UNIT ATTENTION.
   A UNIT ATTENTION is repeated once inside (not executed), except in fw_test_unit_ready. */
int fw_gdemu_mount(uint16_t n, uint8_t *sense);             /* 52 82 lo hi; n = 0: the default image */
int fw_gdemu_step(int prev, uint8_t *sense);                /* 52 81 55 (next) / 52 81 44 (prev) */
int fw_gdemu_version(uint32_t *boot, uint32_t *fw);         /* 52 00 00 00 08: two LE u32 (major<<24|minor<<16|patch<<8) */
int fw_mount_named(const char *name, uint8_t *sense);       /* E0 05 chunks, then E0 02 00 */
int fw_mount_default(uint8_t *sense);                       /* E0 02 FF */
int fw_test_unit_ready(uint8_t *sense);                     /* 00: 0 = READY; never repeated on UNIT ATTENTION */

/* ---- identification that is safe on a STOCK GDEMU (netgd-t2's write gate) ----
   1. 52 00 GDEMU_VERSION with the CDB gdprobe sent to the stock GDEMU 6.0 (52 00 00 .. 00, R-record 08: it answered
      8 bytes 00 00 05 02 00 05 20 05 = bootloader 2.5.0, firmware 5.20.5).  Repeated once on UNIT ATTENTION.
   2. Only when the firmware word is NetGD's (FW_NETGD_GDEMU_WORD: NetGD reports GDEMU 5.20.0, mcu/netgd/src/ide.rs
      GDEMU_COMPAT_VERSION): E0 03 VERSION, once, NOT repeated on UNIT ATTENTION, must answer "OGDM".
   Every packet is limited to FW_PROBE_LIMIT_MS (fw_xfer_limit_ms).  IDENTIFY PACKET and REQ_MODE cannot tell the
   two apart: NetGD answers them with the stock bytes on purpose.  A stock firmware that reported exactly 5.20.0
   would get the one E0 03 (none known: the record is 5.20.5). */
#define FW_NETGD_GDEMU_WORD 0x05200000u
#define FW_PROBE_LIMIT_MS   3000u
enum { FW_PROBE_NETGD = 0, FW_PROBE_NOANSWER = -1, FW_PROBE_OTHER = -2, FW_PROBE_NOTOGDM = -3 };
/* step 1 alone (52 00, never an E0 packet): FW_PROBE_NETGD when the word is NetGD's, FW_PROBE_OTHER, FW_PROBE_NOANSWER */
int fw_probe_gdemu(uint32_t *boot, uint32_t *fwv);
/* out: the VERSION reply (FW_PROBE_NETGD only).  boot / fwv (may be NULL): the 52 00 words when they were read. */
int fw_probe_netgd(ng_fwinfo_t *out, uint32_t *boot, uint32_t *fwv);

#endif
