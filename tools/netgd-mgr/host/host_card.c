/* Host build: the card image (mkimage / import / open) and the test-only routes under /api/test/. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "host.h"
#include "simdisk.h"
#include "ngdev.h"
#include "ngfs.h"
#include "fwctl.h"
#include "ff.h"

/* netgd-recv test/test_host.c mkimage: f_mkfs at sector 2048, then the MBR */
int host_mkimage(const char *img, uint32_t mib, uint32_t cluster)
{
    static BYTE work[FF_MAX_SS * 4];
    MKFS_PARM p = { FM_FAT32 | FM_SFD, 2, 0, 0, cluster };
    uint32_t sectors = mib * 2048u;
    uint8_t mbr[512];
    FRESULT r;
    int sess = sim_session;
    remove(img);
    if (sim_open_ex(img, sectors, 1)) return 1;
    sim_session = 1;
    ngdev_init();
    sim_part_off = 2048;
    r = f_mkfs("0:", &p, work, sizeof work);
    sim_part_off = 0;
    if (r != FR_OK) { fprintf(stderr, "f_mkfs failed %d\n", (int)r); sim_close(); sim_session = sess; return 1; }
    memset(mbr, 0, sizeof mbr);
    mbr[446 + 1] = 0xFE; mbr[446 + 2] = 0xFF; mbr[446 + 3] = 0xFF; mbr[446 + 4] = 0x0C;
    mbr[446 + 5] = 0xFE; mbr[446 + 6] = 0xFF; mbr[446 + 7] = 0xFF;
    {
        uint32_t st = 2048, sz = sectors - 2048;
        for (int i = 0; i < 4; i++) { mbr[446 + 8 + i] = (uint8_t)(st >> (8 * i)); mbr[446 + 12 + i] = (uint8_t)(sz >> (8 * i)); }
    }
    mbr[510] = 0x55; mbr[511] = 0xAA;
    r = ngdev_write(0, 1, mbr) ? FR_DISK_ERR : FR_OK;
    memset(mbr, 0, sizeof mbr);                 /* the file gets its full size (host_open_card takes it from there) */
    if (r == FR_OK && ngdev_write(sectors - 1, 1, mbr)) r = FR_DISK_ERR;
    sim_close();
    sim_session = sess;
    return r == FR_OK ? 0 : 1;
}

typedef struct { const char *src, *dst; int rc; } copy_t;

static int copy_tree(const char *src, const char *dst);

static void copy_one(void *ctx, const char *name, int isdir)
{
    copy_t *c = (copy_t *)ctx;
    char sp[1024], dp[NG_PATH_BUF];
    if (c->rc) return;
    snprintf(sp, sizeof sp, "%s/%s", c->src, name);
    if (snprintf(dp, sizeof dp, "%s/%s", c->dst, name) >= (int)sizeof dp) { c->rc = -1; return; }
    if (isdir) {
        FRESULT r = f_mkdir(dp);
        if (r != FR_OK && r != FR_EXIST) { c->rc = -1; return; }
        c->rc = copy_tree(sp, dp);
    } else {
        FILE *f = fopen(sp, "rb");
        FIL fp;
        static uint8_t buf[65536];
        size_t n;
        if (!f) { c->rc = -1; return; }
        if (f_open(&fp, dp, FA_CREATE_ALWAYS | FA_WRITE) != FR_OK) { fclose(f); c->rc = -1; return; }
        while ((n = fread(buf, 1, sizeof buf, f)) > 0) {
            UINT bw = 0;
            if (f_write(&fp, buf, (UINT)n, &bw) != FR_OK || bw != n) { c->rc = -1; break; }
        }
        f_close(&fp);
        fclose(f);
    }
}

static int copy_tree(const char *src, const char *dst)
{
    copy_t c = { src, dst, 0 };
    if (host_listdir(src, copy_one, &c)) return -1;
    return c.rc;
}

static uint32_t file_sectors(const char *img)
{
    FILE *f = fopen(img, "rb");
    long long n;
    if (!f) return 0;
    fseek(f, 0, SEEK_END);
    n = ftell(f);
    fclose(f);
    return n > 0 ? (uint32_t)(n / 512) : 0;
}

int host_import(const char *img, const char *src, const char *dest)
{
    char why[96];
    int rc, sess = sim_session;
    if (sim_open(img, file_sectors(img))) return 1;
    sim_session = 1;
    ngdev_init();
    ngblk_check_fnv = 0;
    if (ngfs_mount(why, sizeof why, NULL, NULL) != NG_OK) { fprintf(stderr, "mount: %s\n", why); sim_close(); sim_session = sess; return 1; }
    rc = copy_tree(src, dest && *dest ? dest : "0:");
    ngfs_unmount();
    sim_close();
    sim_session = sess;
    return rc ? 1 : 0;
}

int host_open_card(const char *img)
{
    uint32_t n = file_sectors(img);
    if (!n || sim_open(img, n)) return -1;
    sim_caps = FW_CAP_SDW;              /* NetGD b4: the SD write session, no F6 session / per-write check */
    sim_session = 0;                    /* device 1 answers only while armed */
    sim_protect_lba = 2048;             /* the MBR area and the VBR: writes there are refused (INFO's refused) */
    sim_bus_status = 2;                 /* the G1 bus protection as after a MIL-CD boot: mgr_g1_boot_check lifts it */
    sim_stock = host_stock;             /* serve --stock: a stock GDEMU 6.0 (52 00 answers 5.20.5, nothing else) */
    return 0;
}

void host_close_card(void) { sim_close(); }

/* ------------------------------------------------------------------ /api/test/ (host build only) */

void mgr_host_route(mgr_req_t *rq, mgr_resp_t *rs, int *handled)
{
    char v[32];
    jw_t *j;
    *handled = 0;
    if (rq->nseg < 3 || strcmp(rq->seg[0], "api") || strcmp(rq->seg[1], "test")) return;
    *handled = 1;
    if (!strcmp(rq->seg[2], "button")) {
        rq_query(rq, "b", v, sizeof v);
        if (!strcmp(v, "A")) mgr_approval_answer(1);
        else if (!strcmp(v, "B")) mgr_approval_answer(0);
        else if (!strcmp(v, "START")) g_mgr.allow_all = !g_mgr.allow_all;
        else { rs_err(rs, 400, "bad_param", "b=A|B|START"); return; }
        jw_bool(rs_json(rs, 200), "allow_all", g_mgr.allow_all);
    } else if (!strcmp(rq->seg[2], "lose_arm")) {
        sim_session = 0;                /* the firmware ended the session by itself (timeout / reset) */
        mgr_keepalive_now();
        jw_str(rs_json(rs, 200), "state", mgr_session_state_name());
    } else if (!strcmp(rq->seg[2], "keepalive")) {
        mgr_keepalive_now();
        jw_str(rs_json(rs, 200), "state", mgr_session_state_name());
    } else if (!strcmp(rq->seg[2], "sim")) {
        if (rq_query(rq, "refuse_arm", v, sizeof v) > 0) sim_sdw_refuse = atoi(v);
        if (rq_query(rq, "caps", v, sizeof v) > 0) sim_caps = (uint8_t)atoi(v);
        if (rq_query(rq, "fw_dead", v, sizeof v) > 0) sim_fw_dead = atoi(v);
        if (rq_query(rq, "info_fail_unarmed", v, sizeof v) > 0) sim_info_fail_unarmed = atoi(v);
        if (rq_query(rq, "stuck52", v, sizeof v) > 0) sim_stuck52 = atoi(v);
        if (rq_query(rq, "bus", v, sizeof v) > 0) sim_bus_status = (uint32_t)atoi(v);
        if (rq_query(rq, "vmu_delay", v, sizeof v) > 0) host_vmu_commit_delay_ms = atoi(v);
        if (rq_query(rq, "fw_list", v, sizeof v) > 0) {
            /* NetGD b4's folders with an image in its order ("1,2,3,5"): `52 82 n` mounts the n-th */
            char *p = v;
            int k = 0;
            memset(sim_fw_list, 0, sizeof sim_fw_list);
            while (*p && k < 255) {
                sim_fw_list[k++] = (int)strtol(p, &p, 10);
                if (*p == ',') p++;
                else break;
            }
        }
        /* power cut: after this many MORE sector writes every card I/O fails (the test then kills the server, as a
           power loss would: what FatFs held in RAM is lost); -1 = never */
        if (rq_query(rq, "cut_after", v, sizeof v) > 0) sim_cut_after = atoi(v) < 0 ? -1 : (int64_t)sim_sector_writes + atoi(v);
        j = rs_json(rs, 200);
        jw_int(j, "fw_dead", sim_fw_dead);
        jw_int(j, "recover_calls", sim_recover_calls);
        jw_int(j, "drq_stuck", sim_drq_stuck);
        jw_int(j, "session", sim_session);
        jw_int(j, "caps", sim_caps);
        jw_int(j, "arm_calls", sim_arm_calls);
        jw_int(j, "disarm_calls", sim_disarm_calls);
        jw_int(j, "verify_calls", sim_verify_calls);
        jw_u64(j, "verify_bytes", sim_verify_bytes);
        jw_u64(j, "sector_writes", sim_sector_writes);
        jw_u64(j, "cmd_writes", sim_cmd_writes);
        jw_u64(j, "cmd_reads", sim_cmd_reads);
        jw_u64(j, "sector_reads", sim_sector_reads);
        jw_int(j, "put_direct", (int)mgr_put_direct_uploads);
        jw_int(j, "put_fil", (int)mgr_put_fil_uploads);
        jw_u64(j, "violations", sim_violations);
        jw_int(j, "dev1_refused", sim_dev1_refused);
        jw_int(j, "dead", sim_dead);
    } else if (!strcmp(rq->seg[2], "screen")) {
        mgr_ui_render();
        j = rs_json(rs, 200);
        jw_arr(j, "lines");
        for (int i = 0; i < 20; i++) jw_str(j, NULL, host_screen[i]);
        jw_end(j);
        jw_bool(j, "banner", host_banner);
        jw_int(j, "overflow", host_overflow);
        jw_str(j, "overflow_text", host_overflow_text);
    } else if (!strcmp(rq->seg[2], "vmu")) {
        static const char *const sl[8] = { "a1", "a2", "b1", "b2", "c1", "c2", "d1", "d2" };
        int s = -1;
        rq_query(rq, "slot", v, sizeof v);
        for (int i = 0; i < 8; i++) if (!strcmp(v, sl[i])) s = i;
        if (s < 0) { rs_err(rs, 400, "bad_param", "slot=a1..d2"); return; }
        rq_query(rq, "op", v, sizeof v);
        if (!strcmp(v, "remove")) host_vmu_remove(s);
        else if (!strcmp(v, "bad")) host_vmu_insert_bad(s);
        else host_vmu_insert(s, strcmp(v, "blank") != 0);
        if (!rq_flag(rq, "quiet")) mgr_vmu_poll();     /* quiet=1: left to the worker's own look (hot-plug) */
        jw_str(rs_json(rs, 200), "slot", sl[s]);
    } else if (!strcmp(rq->seg[2], "back")) {
        /* "back" (mgr_back.c) as the UI thread runs it after Y was held; clear=1: forget an earlier run's "leaving" */
        mgr_back_info_t bi;
        int code = -1;
        if (rq_flag(rq, "clear")) mgr_back_clear();
        else {
            mgr_back_set_own_handlers(1);           /* this handler serves the request that runs it */
            code = mgr_back_run();
            mgr_back_set_own_handlers(0);
        }
        mgr_back_last(&bi);
        mgr_ui_render();
        j = rs_json(rs, 200);
        jw_int(j, "code", code);
        jw_str(j, "result", code >= 0 ? mgr_back_code_name(code) : NULL);
        jw_str(j, "steps", bi.steps);
        jw_str(j, "folder", bi.folder);
        jw_int(j, "number", (int)bi.number);
        jw_int(j, "pos", (int)bi.pos);
        jw_int(j, "reboots", host_back_reboots);
        jw_int(j, "netdowns", host_back_netdowns);
        jw_int(j, "irqoffs", host_back_irqoffs);
        jw_bool(j, "net_down", g_mgr.net_down);
        jw_bool(j, "http_hold", g_mgr.http_hold);
        jw_bool(j, "leaving", g_mgr.leaving);
        jw_int(j, "mounted_number", sim_mounted_number);
        jw_int(j, "gdemu_mounts", sim_gdemu_mounts);
        jw_int(j, "mount_in_session", sim_mount_in_session);
        jw_int(j, "session", sim_session);
        jw_str(j, "note", host_screen[5]);
        jw_int(j, "vmu_writes", mgr_vmu_writes_running());
        jw_int(j, "e0_packets", sim_e0_packets);
        jw_int(j, "packets", sim_packets);
    } else if (!strcmp(rq->seg[2], "quit")) {
        g_mgr.quit = 1;
        jw_bool(rs_json(rs, 200), "quit", 1);
    } else {
        rs_err(rs, 404, "not_found", "no such test route");
    }
}
