/* A bounded first maple scan for KOS programs (KOS 2.3).

   KOS waits for the first maple scan before main() (maple_wait_scan, called through the init flags), for ever.  A port is
   "scanned" when its last sub-device answered its device info - and KOS 2.3 never marks it when a sub-device the controller
   reports does NOT answer (maple_irq.c, vbl_autodet_callback: MAPLE_RESPONSE_NONE on a unit > 0 only detaches).  HW
   2026-12-05 (LOG R221): a VMU in A2 that says nothing kept netgd-mgr on a black screen for ever (main() never ran).  So the
   wait is ours, with an end.  A device that answers later is attached by KOS's periodic scan as always.

   Use, in the one file that has KOS_INIT_FLAGS (after <kos.h>), so that KOS's maple_wait_scan_weak points at ours:
       #include "ng_maple_wait.h"
       #define maple_wait_scan ng_maple_wait_scan
       KOS_INIT_FLAGS(...);
       #undef maple_wait_scan
   Defines a function: include it in one translation unit only.  Used by netgd-mgr, netgd-menu, netgd-t2, netgd-recv,
   netgd-fwupd, netgd-ogfput, gdprobe, cdvar and g2bench (LOG R227). */
#ifndef NG_MAPLE_WAIT_H
#define NG_MAPLE_WAIT_H
#include <kos.h>
#include <dc/maple.h>

#define NG_MAPLE_SCAN_MS 2000

static int ng_maple_scanned(void *st) { return ((maple_state_t *)st)->scan_ready_mask == 0xf; }
void ng_maple_wait_scan(void);
void ng_maple_wait_scan(void) { thd_poll(ng_maple_scanned, &maple_state, NG_MAPLE_SCAN_MS); }

#endif
