/* netgd-menu (KOS build): start, then run the frames of the UI core. */
#include <kos.h>
#include <dc/video.h>
#include <dc/biosfont.h>
#include "nm_ui.h"
#include "nm_net.h"
#include "fwxfer.h"

/* No INIT_CDROM: the firmware serves the GD-ROM side itself, and the menu talks to it with raw ATAPI
   packets (fwxfer_kos.c), as netgd-recv does.  No INIT_NET: the network is started on demand (design D12), by hand with a
   static IP and no DHCP (net_kos.c, shared with netgd-t2; make NM_IP=0x...). */
/* the first maple scan before main() ends after 2 s: a VMU that never answers maple no longer hangs the start
   (ng_maple_wait.h, LOG R221/R227) */
#include "ng_maple_wait.h"
#define maple_wait_scan ng_maple_wait_scan
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);
#undef maple_wait_scan

static nm_ui_t ui;

int main(int argc, char **argv)
{
    (void)argc; (void)argv;
    /* A MIL-CD start (dcload-ip, GDmenu) leaves the G1 bus protection on, and the drive then never sees 52 00 ("The drive
       did not answer 52 00", HW 2026-12-05, LOG R235).  Lift it first, while this is the only thread and before the
       screen uses the BIOS font: the BIOS read-through must not be interleaved with other ROM reads (netgd-mgr,
       e9eaaac8).  Harmless when the protection is already off. */
    fw_bus_enable();
    vid_set_mode(DM_640x480, PM_RGB565);
    vid_empty();
    bfont_set_background_color(0x0000);
#ifdef NM_RCVBUF
    nm_net_rcvbuf = NM_RCVBUF;      /* the TCP receive window (default NM_NET_RCVBUF_DEFAULT, 20 KiB) */
#endif
    nm_ui_init(&ui);
    for (;;) {
        nm_ui_step(&ui);
        thd_sleep(16);
    }
    return 0;
}
