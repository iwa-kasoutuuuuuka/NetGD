/* NetGD b4's `52 82 n` is POSITIONAL (common/psload/src/run6h.rs gd_target, B5v5): n = the n-th folder with an image in
   ascending folder-number order, not the folder number (older NetGD firmware and stock GDEMU take the number).  So the menu
   recomputes the firmware's list from the card with the firmware's own rules (mcu/netgd/src/b4_card.rs):
     - numbered folder: a root DIRECTORY whose 8.3 short name is 2..4 digits, value 1..9999 (discimg::slot::number_of); any
       attributes (hidden / system count); two names for one number ("01", "001"): the first in directory order;
     - with an image: a non-directory entry in it whose short-name extension is GDI, CDI or CUE (not parsed); CUE assumes
       the product build (NETGD_B4_CUE=1, the default; VERSION has no bit for it: a CUE=0 build would shift positions);
   It does NOT use the menu's own list (which hides 01, drops duplicates differently, and has no CUE): the position comes
   from the card as the firmware will see it.  R240: and not through FatFs's names either -- the root and the folders are
   walked raw, entry by entry, as b4_card.rs walk_dir does (FatFs drops spaces inside an 8.3 name and lists attribute
   combinations the firmware skips); the menu's folder is identified by its first cluster.  The light mount must be up. */
#ifndef NM_FWPOS_H
#define NM_FWPOS_H
#include <stdint.h>

#define NM_FWPOS_MAX 2048               /* numbered folders looked at (more: an error, never a guess) */
#define NM_FWPOS_PATH 280               /* "0:/" + the folder name as listed */

enum {
    NM_FWPOS_OK = 0,
    NM_FWPOS_IO = -1,                   /* the card could not be read */
    NM_FWPOS_NOTNUM = -2,               /* the folder is not a numbered folder for the firmware */
    NM_FWPOS_NOIMAGE = -3,              /* the firmware sees no GDI / CDI / CUE in it */
    NM_FWPOS_TOOMANY = -4,              /* more than NM_FWPOS_MAX numbered folders */
    NM_FWPOS_DUP = -5                   /* another folder with the same number comes first: the firmware would boot that one */
};

/* folder: the folder number (1..9999), name: the folder chosen in the menu.  *pos: its 1-based position for `52 82`. */
int nm_fw_position(unsigned folder, const char *name, unsigned *pos);
/* 1 when this firmware's 52 82 is positional (NetGD b4: VERSION caps OGFW or SDW) */
int nm_fw_positional(uint8_t caps);

#endif
