/* netgd-mgr (KOS build): the Dreamcast-side server of the NetGD manager.  Spec: docs/design/netgd-manager.md.
   Started as a CDI from GDmenu (standalone) or with dc-tool-ip -x (dcload: /pc/ sources for images).
   NOT run on hardware yet. */
#include <stdio.h>
#include <string.h>
#include "mgr_thread.h"
#include <kos.h>
#include <dc/video.h>
#include <dc/fs_dcload.h>
#include <dc/fs_dclsocket.h>
#include "mgr.h"
#include "mgr_plat.h"

/* No INIT_NET: it would wait up to 60 s for DHCP on a direct cable; the BBA is brought up by hand below
   (tools/vmu-workbench savemgr net.c).  No INIT_CDROM: nothing may talk to the GD-ROM behind NetGD's back. */
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);

#ifndef NET_IP
#define NET_IP "192.168.10.2"
#endif

void eth_init(void);                    /* KOS hardware.c: only called by KOS itself with INIT_NET */
uint32_t _fs_dclsocket_get_ip(void);    /* KOS fs_dclsocket.c */

static void set_addr(uint8_t out[4], uint32_t host_order) { net_ipv4_parse_address(host_order, out); }

static uint32_t parse_ip(const char *s)
{
    unsigned a = 0, b = 0, c = 0, d = 0;
    sscanf(s, "%u.%u.%u.%u", &a, &b, &c, &d);
    return (a << 24) | (b << 16) | (c << 8) | d;
}

/* static IP, no DHCP; under dcload: dcload's IP, and dcload's console and /pc/ handed to fs_dclsocket */
static int bring_up(void)
{
    uint32_t ip = parse_ip(NET_IP);
    netif_t *nif;
    int r;
    if (g_mgr.mode == MODE_DCLOAD) {
        union { uint32_t l; uint8_t b[4]; } d;
        d.l = _fs_dclsocket_get_ip();
        ip = ((uint32_t)d.b[3] << 24) | ((uint32_t)d.b[2] << 16) | ((uint32_t)d.b[1] << 8) | d.b[0];
        dbgio_disable();
    }
    eth_init();
    LIST_FOREACH(nif, net_get_if_list(), if_list) {
        set_addr(nif->ip_addr, ip);
        set_addr(nif->netmask, 0xffffff00);
        set_addr(nif->broadcast, (ip & 0xffffff00) | 0xff);
        set_addr(nif->gateway, (ip & 0xffffff00) | 1);
    }
    r = net_init(0);
    if (g_mgr.mode == MODE_DCLOAD) {
        if (r == 0) {
            fs_dclsocket_init_console();
            if (!fs_dclsocket_init()) dbgio_dev_select("fs_dclsocket");
        }
        dbgio_enable();
    }
    if (r < 0 || !net_default_dev) return -1;
    set_addr(net_default_dev->ip_addr, ip);     /* the driver may have taken the flashrom settings */
    {
        const uint8_t *a = net_default_dev->ip_addr, *m = net_default_dev->mac_addr;
        snprintf(g_mgr.ip, sizeof g_mgr.ip, "%d.%d.%d.%d", a[0], a[1], a[2], a[3]);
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

int main(int argc, char **argv)
{
    uint32_t last_draw = 0, last_vmu = 0;
    (void)argc; (void)argv;
    vid_set_mode(DM_640x480, PM_RGB565);
    vid_empty();
    g_mgr.mode = dcload_type == DCLOAD_TYPE_IP ? MODE_DCLOAD : MODE_STANDALONE;
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "%s", NET_IP);
    mgr_core_init();
    mgr_ui_note("bringing up the BBA ...");
    mgr_ui_render();
    if (bring_up() != 0) {
        mgr_ui_note("No Broadband Adapter found.");
        mgr_ui_render();
        for (;;) thd_sleep(1000);
    }
    mgr_log("netgd-mgr %s: http://%s/ (%s)", MGR_VERSION, g_mgr.ip, g_mgr.mode == MODE_DCLOAD ? "dcload" : "standalone");
    mgr_ui_note("ready: the SD card is armed on the first SD request");
    mgr_thread(mgr_worker_main, NULL, 128 * 1024);
    mgr_thread(http_main, NULL, 32 * 1024);
    for (;;) {
        mgr_ui_pad();
        if (mgr_ms() - last_draw >= 250) {
            last_draw = mgr_ms();
            mgr_ui_render();
        }
        if (mgr_ms() - last_vmu >= 500) {
            last_vmu = mgr_ms();
            mgr_vmu_poll();
        }
        thd_sleep(20);
    }
    return 0;
}
