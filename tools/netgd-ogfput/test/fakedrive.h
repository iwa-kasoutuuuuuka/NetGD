/* A fake drive for the host tests: NetGD b4's 0xE0 sub-commands (mcu/netgd/src/b4_ogf.rs with the
 * rules of psload::b8ogf, re-implemented here from the Rust), the card file, b4's boot check and the
 * resident's install, plus the other drives the tool must refuse (a stock GDEMU, the main firmware,
 * nothing) and fault injection (a power cut after the n-th card write, torn sector writes, a bad
 * read-back, a card swapped, silent corruption). */
#ifndef OGP_FAKEDRIVE_H
#define OGP_FAKEDRIVE_H
#include <stdint.h>
#include "../src/ogfput.h"

enum { FD_B4 = 0, FD_STOCK, FD_MAINFW, FD_NONE };

typedef struct {
    int kind;
    /* the card's NETGD.OGF */
    uint8_t card[OGP_FILE_MAX];
    uint32_t size;
    int mapped;
    /* the running application (descriptor length, trailer) and the resident's memory */
    uint32_t own_len, own_tail;
    int allowed;            /* X6 */
    int memo;               /* b4's memo names the card file (set by the test) */
    /* the session (b8ogf::Sess) */
    int st, why;
    uint32_t writes, crc;
    /* faults */
    int cut_after;          /* > 0: the drive dies after this many card writes (power cut) */
    int torn;               /* with cut_after: the last write lands only partly (this many bytes) */
    int bad_readback_at;    /* > 0: the read-back of this card write (1-based) differs */
    int corrupt_at;         /* > 0: this card write lands with a flipped byte, read back fine */
    int swapped;            /* OPEN: the card is another one */
    int reboot_polls;       /* after APPLY: packets that time out before the new b4 answers */
    /* state */
    int dead;
    int rebooting;
    /* record */
    int n_packets, n_e0, n_card_writes, n_installs;
    int n_outside;          /* writes outside the file (never) */
} fakedrive;

void fd_init(fakedrive *f, int kind, const uint8_t *file, uint32_t size);
int fd_packet(void *ctx, const uint8_t cdb[12], int dir, uint8_t *buf, uint32_t len, uint32_t *got,
              uint8_t *err, uint32_t timeout_ms);
/* Power on after a cut: the session is gone; b4's boot check and the resident: a card file that
 * checks (fwcore, the whole file) and differs from the running application is installed.
 * Returns 1 if it installed, 0 if not; -1 if the file has a header that looks valid over a payload
 * that does not match it (must never happen). */
int fd_power_on(fakedrive *f);
/* The card file checks (fwcore + the image fills the file). */
int fd_card_valid(const fakedrive *f);

#endif
