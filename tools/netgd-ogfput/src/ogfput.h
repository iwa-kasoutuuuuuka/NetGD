/* netgd-ogfput: firmware update over the BBA for NetGD b4 on the GDEMU 6.0 (LOG R212,
 * docs/research/ag16k-b8-bba-update-plan.md). The pure core: no KOS, no registers. The drive is
 * reached through ogp_dev.packet (KOS: ata_kos.c, host tests: test/fakedrive.c).
 *
 * The drive side is mcu/netgd/src/b4_ogf.rs; its rules are psload::b8ogf (common/psload/src/b8ogf.rs).
 * When this file and those disagree, those are right.
 *
 * Order (decision 4, power-cut safe at every step):
 *   52 00 (GDEMU word = NetGD's) -> E0 03 VERSION ("OGDM" + feature 0x10) -> E0 0A INFO
 *   -> the file from /pc/ checked (fwcore, format 3, 16 KB layout, exactly the card file's size)
 *   -> E0 0B OPEN -> E0 0C sector 0 = zeros (header invalid) -> E0 0C sectors 1..n-1
 *   -> E0 0D VERIFY (payload CRC read back from the card) -> E0 0C sector 0 = the real header
 *   -> E0 0A INFO (state Committed) -> the user's confirm -> E0 0E APPLY -> the drive resets,
 *   the resident installs, the new b4 answers INFO with the new length / trailer. */
#ifndef NETGD_OGFPUT_H
#define NETGD_OGFPUT_H
#include <stddef.h>
#include <stdint.h>

#define OGP_SECTOR      512u
/* psload::b8ogf */
#define OGP_OP          0xE0
#define OGP_SUB_VERSION 0x03
#define OGP_SUB_INFO    0x0A
#define OGP_SUB_OPEN    0x0B
#define OGP_SUB_WRITE   0x0C
#define OGP_SUB_VERIFY  0x0D
#define OGP_SUB_APPLY   0x0E
#define OGP_FEATURE     0x10        /* VERSION byte 5: FEATURE_OGFW */
#define OGP_GDEMU_WORD  0x05200000u /* 52 00's firmware word: NetGD's (GDEMU 5.20.0) */
#define OGP_INFO_LEN    32u
#define OGP_VERSION_LEN 32u
/* the largest file: a header and one filled application image (fwimage.py fill, 16 KB layout) */
#define OGP_APP_MAX     0x1BE00u
#define OGP_FILE_MAX    (OGP_SECTOR + OGP_APP_MAX)

/* INFO byte 5 (b8ogf::St) */
enum { OGP_ST_IDLE = 0, OGP_ST_OPEN, OGP_ST_INVAL, OGP_ST_VERIFIED, OGP_ST_COMMITTED, OGP_ST_FAILED };
/* INFO byte 7 */
#define OGP_F_MAPPED  0x01
#define OGP_F_ALLOWED 0x02
#define OGP_F_CARD    0x04

/* ---- the device ------------------------------------------------------------------------------ */
enum { OGP_DIR_NONE = 0, OGP_DIR_IN = 1, OGP_DIR_OUT = 2 };
enum { OGP_IO_OK = 0, OGP_IO_CHECK = 1, OGP_IO_TIMEOUT = 2, OGP_IO_PROTO = 3 };

typedef struct ogp_dev {
    void *ctx;
    /* One ATAPI PACKET to the primary (GD-ROM) device. dir IN: up to `len` bytes into buf (*got);
     * dir OUT: exactly `len` bytes from buf. Returns OGP_IO_*; *err = the ATA ERROR register after a
     * CHECK CONDITION (sense key << 4). Every wait ends within timeout_ms. */
    int (*packet)(void *ctx, const uint8_t cdb[12], int dir, uint8_t *buf, uint32_t len, uint32_t *got,
                  uint8_t *err, uint32_t timeout_ms);
    void (*sleep_ms)(void *ctx, uint32_t ms);                   /* may be NULL */
    void (*progress)(void *ctx, int step, uint32_t done, uint32_t total);   /* may be NULL */
    void (*log)(void *ctx, const char *line);                   /* one line, no '\n'; may be NULL */
} ogp_dev;

/* progress steps */
enum { OGP_P_INVALIDATE = 1, OGP_P_WRITE, OGP_P_VERIFY, OGP_P_HEADER, OGP_P_APPLY, OGP_P_WAIT };

typedef struct {
    uint32_t gd_boot, gd_fw;   /* 52 00 */
    uint8_t proto, features;
    uint16_t gen_flags;
    char fw[25];
} ogp_version;

typedef struct {
    uint8_t proto, st, why, flags, runs;
    uint32_t size, writes, crc, own_len, own_tail;
} ogp_info;

/* The file from the PC, checked. */
typedef struct {
    const uint8_t *data;
    uint32_t size;          /* bytes, header included */
    uint32_t len;           /* the image's payload length (= size - 512) */
    uint32_t crc;           /* the header's payload CRC (= CRC-32 of data[512..size)) */
    uint32_t tail;          /* the image's trailer word (its last 4 bytes) */
    uint32_t version;       /* the header's image_version */
    int same;               /* the drive already runs this application (INFO own_len / own_tail) */
} ogp_image;

typedef enum {
    OGP_OK = 0,
    OGP_E_NOANSWER,     /* 52 00 failed: no drive, or it does not answer */
    OGP_E_NOT_NETGD,    /* 52 00's firmware word is not NetGD's: a stock GDEMU (nothing else sent) */
    OGP_E_NO_OGDM,      /* E0 03 not "OGDM" */
    OGP_E_NO_FEATURE,   /* "OGDM" without the update feature: the main firmware, or b4 without it */
    OGP_E_INFO,         /* INFO failed or malformed */
    OGP_E_NOT_MAPPED,   /* the drive found no usable NETGD.OGF at boot (create it on the PC first) */
    OGP_E_IMAGE,        /* the file is not a good format-3 image for this board (fwcore) */
    OGP_E_NOT_FILLED,   /* the image does not fill its file (fwimage.py fill / build --fill) */
    OGP_E_SIZE,         /* the file's size is not the card file's size */
    OGP_E_OPEN,         /* OPEN refused (card swapped / file replaced since the drive's boot) */
    OGP_E_WRITE,        /* a WRITE failed (the header on the card is invalid: run again) */
    OGP_E_VERIFY,       /* VERIFY: the card's CRC is not the file's (run again) */
    OGP_E_COMMIT,       /* the header write or the final INFO failed (run again) */
    OGP_E_CANCELLED,    /* the user said no: the file on the card is complete and valid; the next
                           power-on installs it (b4's boot check) */
    OGP_E_APPLY,        /* APPLY refused (INFO says why) */
    OGP_E_UNCONFIRMED,  /* APPLY accepted, but the new application did not answer in time */
    OGP_E__COUNT
} ogp_rc;
const char *ogp_rc_text(int rc);
const char *ogp_why_text(int why);      /* b8ogf::Why */
const char *ogp_st_text(int st);

/* 52 00, then E0 03 only for NetGD's GDEMU word. */
int ogp_probe(const ogp_dev *d, ogp_version *v);
int ogp_get_info(const ogp_dev *d, ogp_info *in);
int ogp_parse_info(const uint8_t *b, uint32_t n, ogp_info *in);
/* The file: fwcore (format 3, 16 KB layout, one SAM3U2E code image), the image fills it, its size is
 * the card file's (info->size; 0 = not checked). */
int ogp_check_image(const uint8_t *data, size_t n, const ogp_info *info, ogp_image *img, char *why, size_t whycap);
/* OPEN, invalidate, payload, VERIFY, header, INFO. Leaves the drive in state Committed on success. */
int ogp_write_image(const ogp_dev *d, const ogp_image *img, ogp_info *after);
/* APPLY, then (wait_ms > 0) INFO polled until the new application answers with img's length and
 * trailer. */
int ogp_apply(const ogp_dev *d, const ogp_image *img, uint32_t wait_ms, ogp_info *after);

/* ---- the confirm on the Dreamcast --------------------------------------------------------------- */
/* Fed one controller sample at a time: `present` = a controller answered, `buttons` its state with
 * the masks below. A press counts only after a sample with both go buttons up (a press held from
 * before, or KOS's all-zero reply that reads as every button down, never counts); go (A or START) held
 * OGP_CONFIRM_HOLD_MS applies, B cancels; a sample with every button of all_mask down is ignored.
 * Returns 0 waiting, 1 apply, -1 cancel. */
#define OGP_CONFIRM_HOLD_MS 500u
typedef struct {
    uint32_t go_mask, cancel_mask, all_mask;
    int armed;
    uint32_t t_down;
    int down;
} ogp_confirm;
void ogp_confirm_init(ogp_confirm *c, uint32_t go_mask, uint32_t cancel_mask, uint32_t all_mask);
int ogp_confirm_feed(ogp_confirm *c, int present, uint32_t buttons, uint32_t now_ms);

#endif
