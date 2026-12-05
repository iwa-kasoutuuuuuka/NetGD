/* The menu's read access to the SD card (device 1 of the G1 bus, the card as an ATA disk; FatFs reads it through ngdev).

   Older NetGD firmware (VERSION caps without FW_CAP_SDW) shows device 1 all the time: ngdev_init and read.
   NetGD b4 (FW_CAP_SDW, R215) shows device 1 only while its keyed SD session is armed (E0 10 "NGSW" ARM, fwctl.h), and the
   firmware refuses a disc switch (52 82 / 52 81) and CD-DA while armed.  So the menu:
     - ARMs before the first card access (and INFO must say armed, device 1 must answer within 3 s) -- nm_sd_open;
     - keeps the session with INFO every NM_SD_INFO_MS while it reads the card (the firmware ends it after
       NM_SD_ARM_TIMEOUT_S without traffic) and ARMs again when the firmware ended it -- nm_sd_keepalive;
     - DISARMs before every launch (52 82 / mount by name), before the BIOS hand-off and before the network screen
       (netgd-recv's write session ARMs by itself) -- nm_sd_end.
   The menu never writes to the card (ngfs_mount_light: ngblk_readonly), so the end needs no Dreamcast reset.
   Every step has a time limit: a failure is an error string for the "SD card not available" screen, never a hang. */
#ifndef NM_SD_H
#define NM_SD_H
#include <stddef.h>
#include <stdint.h>
#include "fwctl.h"

#define NM_SD_ARM_TIMEOUT_S 300u        /* the firmware's idle timeout we ask for (traffic = any E0 1x or device-1 command) */
#define NM_SD_INFO_MS 20000u            /* INFO (keeps the session) at least this often while the card is in use */
#define NM_SD_PROBE_MS 3000u            /* device 1 must leave BSY within this after ARM (ngdev_probe_slave) */

enum { NM_SD_DIRECT = 0, NM_SD_ARM = 1 };

typedef struct {
    int mode;                           /* NM_SD_DIRECT (device 1 always there) or NM_SD_ARM (b4: keyed session) */
    int armed;                          /* NM_SD_ARM: we hold an armed session (as far as the last INFO said) */
    int dev_ok;                         /* ngdev_init has succeeded (KOS g1ata is set up once) */
    uint32_t info_at;                   /* ms of the last ARM / INFO that said armed */
    uint32_t arms, rearms, ends;        /* ARMs sent, of them after the firmware ended the session, DISARMs sent */
} nm_sd_t;

void nm_sd_init(nm_sd_t *sd, const ng_fwinfo_t *fw);
/* Make the card readable now: NM_SD_ARM -> ARM if not armed (INFO, device 1, ngdev_init); NM_SD_DIRECT -> ngdev_init.
   0 = ok; -1 = not available, *why says why ("ARM failed: ..." / "no disk ...").  Nothing is left armed on failure. */
int nm_sd_open(nm_sd_t *sd, uint32_t now, char *why, size_t whyn);
/* Call every frame while the card is mounted, before any card access of the frame.  NM_SD_ARM: INFO after NM_SD_INFO_MS;
   the firmware ended the session (timeout, ...) -> ARM again (nm_sd_open).  0 = the card is readable; -1 = it is not
   (*why), the caller must forget the mount without I/O. */
int nm_sd_keepalive(nm_sd_t *sd, uint32_t now, char *why, size_t whyn);
/* DISARM if armed (NM_SD_ARM); the light mount must already be gone.  Nothing for NM_SD_DIRECT. */
void nm_sd_end(nm_sd_t *sd);

#endif
