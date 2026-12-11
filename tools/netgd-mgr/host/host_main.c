/* netgd-mgr host build: the same server on the PC, over FatFs on an image file.

     netgd-mgr-host mkimage <img> <MiB> [cluster_bytes]        a FAT32 image (MBR + one partition)
     netgd-mgr-host import <img> <folder> [0:/dest]            copy a folder tree into it
     netgd-mgr-host serve <img> [--port N] [--mode standalone|dcload] [--pc-root DIR] [--keepalive-ms N] [--quiet] [--stock]
                                                               the HTTP server on 127.0.0.1 (test routes under /api/test/)
*/
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_thread.h"
#include "host.h"

static void *ui_main(void *arg)
{
    (void)arg;
    while (!g_mgr.quit) {
        mgr_ui_render();
        mgr_sleep_ms(200);
    }
    return NULL;
}

static int usage(void)
{
    fprintf(stderr, "usage: netgd-mgr-host mkimage <img> <MiB> [cluster] | import <img> <dir> [0:/dest] | serve <img> [options]\n"
                    "  serve: --port N --mode standalone|dcload --pc-root DIR --no-pc-sources --keepalive-ms N --quiet --stock\n");
    return 2;
}

int main(int argc, char **argv)
{
    int port = 8080;
    if (argc < 3) return usage();
    if (!strcmp(argv[1], "mkimage")) {
        if (argc < 4) return usage();
        return host_mkimage(argv[2], (uint32_t)strtoul(argv[3], NULL, 10), argc > 4 ? (uint32_t)strtoul(argv[4], NULL, 10) : 0);
    }
    if (!strcmp(argv[1], "import")) {
        if (argc < 4) return usage();
        return host_import(argv[2], argv[3], argc > 4 ? argv[4] : NULL);
    }
    if (strcmp(argv[1], "serve")) return usage();
    g_mgr.mode = MODE_STANDALONE;
    int no_pc = 0;
    for (int i = 3; i < argc; i++) {
        if (!strcmp(argv[i], "--port") && i + 1 < argc) port = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--mode") && i + 1 < argc) g_mgr.mode = !strcmp(argv[++i], "dcload") ? MODE_DCLOAD : MODE_STANDALONE;
        else if (!strcmp(argv[i], "--pc-root") && i + 1 < argc) snprintf(host_pc_root, sizeof host_pc_root, "%s", argv[++i]);
        else if (!strcmp(argv[i], "--keepalive-ms") && i + 1 < argc) g_mgr.keepalive_ms = (uint32_t)strtoul(argv[++i], NULL, 10);
        else if (!strcmp(argv[i], "--quiet")) host_quiet = 1;
        else if (!strcmp(argv[i], "--stock")) host_stock = 1;
        else if (!strcmp(argv[i], "--no-pc-sources")) no_pc = 1;
        else return usage();
    }
    g_mgr.pc_sources = g_mgr.mode == MODE_DCLOAD && !no_pc;
    if (host_open_card(argv[2])) { fprintf(stderr, "cannot open the image %s\n", argv[2]); return 1; }
    snprintf(g_mgr.ip, sizeof g_mgr.ip, "127.0.0.1");
    snprintf(g_mgr.mac, sizeof g_mgr.mac, "00:00:00:00:00:00");
    mgr_core_init();
    mgr_g1_boot_check();
    mgr_thread(mgr_worker_main, NULL, 1024 * 1024);
    g_hb_on = 1;                                /* the screen as it is once the network is up (heartbeat, VMU row) */
    mgr_thread(ui_main, NULL, 256 * 1024);
    printf("netgd-mgr-host listening on 127.0.0.1:%d\n", port);
    fflush(stdout);
    mgr_http_run(port);
    host_close_card();
    return 0;
}
