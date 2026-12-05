/* netgd-mgr (KOS build): the Dreamcast-side server of the NetGD manager.  Spec: docs/design/netgd-manager.md.
   Started as a CDI from GDmenu (standalone) or with dc-tool-ip -x (dcload).
   The network: netgd-menu's nm_net layer (../netgd-menu/src/net_kos.c + nm_netup.c, compiled in place, read-only).
   HW 2026-12-04: the old bring-up (the savemgr net.c way: dbgio_disable, eth_init, net_init(0), then fs_dclsocket_init)
   stayed on "bringing up the BBA ..." for ever under dcload-ip (ping answered, port 80 never opened):
   fs_dclsocket_init() spins on the ARP of the PC.  nm_net_up puts the IP on every netif (no DHCP), runs net_init(0)
   in a thread with a time limit, bounds the PC's ARP, and starts fs_dclsocket only for the exit hand-off (DC00 back
   to dc-tool-ip, mgr_plat_exit).  From then on KOS owns the BBA: no dcload console, no /pc/ (g_mgr.pc_sources = 0). */
#include <stdio.h>
#include <string.h>
#include "mgr_thread.h"
#include <kos.h>
#include <dc/video.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "nm_net.h"

/* No INIT_NET: it would wait up to 60 s for DHCP (nm_net does the bring-up).  No INIT_CDROM: nothing may talk to the
   GD-ROM behind NetGD's back. */
/* KOS waits for the first maple scan before main() (maple_wait_scan), for ever.  A port is "scanned" when its last
   sub-device answered its device info - and KOS 2.3 never marks it when a sub-device the controller reports does NOT
   answer (maple_irq.c, vbl_autodet_callback: MAPLE_RESPONSE_NONE on a unit > 0 only detaches).  HW 2026-12-05: a VMU in
   A2 that says nothing kept netgd-mgr on a black screen for ever (no network either: main() never ran).  So the wait
   is ours, with an end: the macro makes KOS's init flags point maple_wait_scan_weak at mgr_maple_wait_scan.  A device
   that answers later is attached by KOS's periodic scan as always. */
#define MGR_MAPLE_SCAN_MS 2000
static int maple_scanned(void *st) { return ((maple_state_t *)st)->scan_ready_mask == 0xf; }
void mgr_maple_wait_scan(void);
void mgr_maple_wait_scan(void) { thd_poll(maple_scanned, &maple_state, MGR_MAPLE_SCAN_MS); }
#define maple_wait_scan mgr_maple_wait_scan
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);
#undef maple_wait_scan

#ifndef NET_IP
#define NET_IP "192.168.10.2"
#endif

static uint32_t parse_ip(const char *s)
{
    unsigned a = 0, b = 0, c = 0, d = 0;
    sscanf(s, "%u.%u.%u.%u", &a, &b, &c, &d);
    return (a << 24) | (b << 16) | (c << 8) | d;
}

/* every bring-up step on the screen at once (the main thread is blocked in nm_net_up, so render here) */
static void net_log(const char *line)
{
    mgr_ui_netlog(line);
    mgr_ui_render();
}

/* the static IP (or dcload-ip's), no DHCP; 0 = up, else the reason is on the screen and it never comes up */
static int bring_up(void)
{
    char ip[16];
    int r;
    nm_net_static_ip = parse_ip(NET_IP);
    nm_net_rcvbuf = NM_NET_RCVBUF_DEFAULT;     /* only nm_net's own listener; mgr_http's: plat_kos.c */
    nm_net_log = net_log;
    for (;;) {
        r = nm_net_up(ip, sizeof ip);
        if (r == 0 || nm_net_final()) break;
        /* NM_NET_NOLINK with net_init still running (no link yet): wait for the same thread again, never a second
           net_init */
        mgr_ui_note("%s", nm_net_error());
        mgr_ui_render();
    }
    if (r != 0) {
        mgr_ui_note("%s", nm_net_error());
        return -1;
    }
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "%s", ip);
    if (net_default_dev) {
        const uint8_t *m = net_default_dev->mac_addr;
        snprintf(g_mgr.mac, sizeof g_mgr.mac, "%02x:%02x:%02x:%02x:%02x:%02x", m[0], m[1], m[2], m[3], m[4], m[5]);
    }
    return 0;
}

static void *http_main(void *arg)
{
    (void)arg;
    mgr_http_run(80);
    return NULL;
}

/* The heartbeat row, drawn every 500 ms by its own thread above the default priority: it takes no lock and draws from
   the RAM font, so it keeps going when the UI thread is stuck on a lock (the "U" number stops) or a handler spins.
   If this line freezes too, nothing below priority 9 runs: a spinning BBA receive thread (priority 1), interrupts
   left off, or a stalled bus.  "t" is the seconds since start. */
static void *hb_main(void *arg)
{
    (void)arg;
    for (;;) {
        char l[80], hb[64];
        mgr_ui_hb_line(hb, sizeof hb);
        snprintf(l, sizeof l, "%s t%u", hb, (unsigned)(mgr_ms() / 1000u % 10000u));
        mgr_plat_draw(MGR_HB_ROW, l);
        thd_sleep(500);
    }
    return NULL;
}

int main(int argc, char **argv)
{
    uint32_t last_draw = 0;
    (void)argc; (void)argv;
    vid_set_mode(DM_640x480, PM_RGB565);
    vid_empty();
    mgr_plat_font_init();                       /* the BIOS font to RAM: no ROM reads from the screen from now on */
    g_mgr.mode = dcload_type == DCLOAD_TYPE_IP ? MODE_DCLOAD : MODE_STANDALONE;
    g_mgr.pc_sources = 0;                       /* KOS owns the BBA: no dcload /pc/ (see the top) */
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "%s", NET_IP);
    mgr_core_init();
    /* the G1 bus protection (a MIL-CD boot: GDmenu, dcload-ip) is lifted here, while this is the only thread: the
       BIOS read-through must not be interleaved with a screen redraw, whose BIOS font lives in the same ROM */
    mgr_g1_boot_check();
    mgr_ui_note("bringing up the BBA ...");     /* the last line on the dcload console (dbgio goes off next) */
    mgr_ui_render();
    if (bring_up() != 0) {
        mgr_ui_render();
        for (;;) thd_sleep(1000);
    }
    mgr_log("netgd-mgr %s: http://%s/ (%s)", MGR_VERSION, g_mgr.ip, g_mgr.mode == MODE_DCLOAD ? "dcload" : "standalone");
    mgr_ui_note("ready: the first SD request arms the SD card");
    mgr_thread(mgr_worker_main, NULL, 128 * 1024);
    mgr_thread(http_main, NULL, 32 * 1024);
    g_hb_on = 1;
    {
        kthread_attr_t at = { 0 };
        at.create_detached = 1;
        at.stack_size = 16 * 1024;
        at.prio = PRIO_DEFAULT - 1;
        at.label = "netgd-mgr hb";
        thd_create_ex(&at, hb_main, NULL);
    }
    for (;;) {
        mgr_hb(HB_UI, 'p');
        mgr_ui_pad();
        if (mgr_ms() - last_draw >= 250) {
            last_draw = mgr_ms();
            mgr_hb(HB_UI, 'd');
            mgr_ui_render();
        }
        /* no VMU work here: the worker looks for plugged / unplugged VMUs (mgr_vmu_poll).  The store's lock is held
           for the seconds a VMU takes to read, and the screen and the pad must not wait for it */
        mgr_hb(HB_UI, 's');
        thd_sleep(20);
    }
    return 0;
}
