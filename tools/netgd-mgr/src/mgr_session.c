/* The SD write session (spec 5): lift the G1 bus protection, ARM NetGD b4's session (E0 10 "NGSW", 600 s),
   keep it with INFO (E0 13) every 30 s, DISARM at the end and ask for a Dreamcast reset (b4 reads the card
   again only after one).  Device 1 (the card as an ATA disk) is touched only while INFO says armed: KOS g1ata
   has no timeouts, a command to a closed device 1 would hang until dev_kos.c's 60 s watchdog. */
#include <stdio.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "fwctl.h"
#include "fwxfer.h"
#include "ngdev.h"
#include "ngfs.h"

static int s_state = SES_IDLE;
static uint32_t s_armed_at, s_info_at;
static uint16_t s_info_left;
static uint32_t s_writes;
static int s_reset_required;
static char s_lost[16];
static uint32_t s_refused_base;
static int s_have_fw = -1;              /* -1 not asked, 0 no NetGD, 1 ok */
static ng_fwinfo_t s_fw;
static int s_dev_inited;

int mgr_session_state(void) { return s_state; }

const char *mgr_session_state_name(void)
{
    static const char *const n[] = { "idle", "armed", "lost", "ended" };
    return n[s_state];
}

int mgr_reset_required(void) { return s_reset_required; }

void mgr_session_note_write(void)
{
    lock_st();
    s_writes++;
    s_reset_required = 1;
    unlock_st();
}

void mgr_session_json(jw_t *j, const char *key)
{
    uint32_t now = mgr_ms();
    lock_st();
    jw_obj(j, key);
    jw_str(j, "state", mgr_session_state_name());
    jw_int(j, "timeout_s", MGR_ARM_TIMEOUT_S);
    if (s_state == SES_ARMED) {
        uint32_t since = (now - s_info_at) / 1000u;
        jw_u64(j, "armed_for_s", (now - s_armed_at) / 1000u);
        jw_u64(j, "left_s", s_info_left > since ? s_info_left - since : 0);
    } else {
        jw_null(j, "armed_for_s");
        jw_null(j, "left_s");
    }
    jw_u64(j, "writes", s_writes);
    jw_bool(j, "reset_required", s_reset_required);
    jw_str(j, "lost_reason", s_lost[0] ? s_lost : NULL);
    jw_end(j);
    unlock_st();
}

int mgr_session_fw_json(jw_t *j)
{
    lock_st();
    jw_obj(j, "firmware");
    if (s_have_fw < 0) {
        jw_null(j, "netgd");                    /* not asked yet: GET /api/info never touches the drive */
    } else {
        jw_bool(j, "netgd", s_have_fw == 1);
        if (s_have_fw == 1) {
            jw_int(j, "proto", s_fw.proto);
            jw_int(j, "caps", s_fw.caps);
            jw_str(j, "fwstr", s_fw.fwstr);
            jw_bool(j, "sdw", (s_fw.caps & FW_CAP_SDW) != 0);
        }
    }
    jw_end(j);
    unlock_st();
    return 0;
}

static void set_state(int st, const char *lost)
{
    char f[96];
    lock_st();
    s_state = st;
    snprintf(s_lost, sizeof s_lost, "%s", lost ? lost : "");
    unlock_st();
    if (lost) snprintf(f, sizeof f, "\"state\":\"%s\",\"reason\":\"%s\"", mgr_session_state_name(), lost);
    else snprintf(f, sizeof f, "\"state\":\"%s\",\"reason\":null", mgr_session_state_name());
    mgr_event("session", f);
}

/* FatFs forgets the volume WITHOUT any I/O (ngfs_unmount would flush through device 1, which may be closed):
   whatever was cached and not written is dropped. */
static void forget_volume(void)
{
    f_mount(NULL, "0:", 0);
    mgr_sd_set_mounted(0);
}

void mgr_session_lost(const char *reason)
{
    if (s_state != SES_ARMED) return;
    mgr_log("session lost: %s", reason);
    mgr_sd_drop(0);
    mgr_image_lost();
    forget_volume();
    set_state(SES_LOST, reason);
    mgr_ui_note("SD session lost (%s): PC must re-arm", reason);
}

int mgr_session_refused_base(uint32_t *base)
{
    ng_sdwinfo_t in;
    if (fw_sdw_info(&in) != 0) return -1;
    *base = in.refused;
    return 0;
}

static int arm_fail(mgr_resp_t *rs, int disarm, const char *why, const char *msg)
{
    if (disarm) fw_sdw_disarm();
    jw_str(rs_err(rs, 503, "arm_failed", msg), "why", why);
    mgr_ui_note("ARM failed: %s", why);
    return -1;
}

int mgr_session_arm(mgr_resp_t *rs)
{
    ng_sdwinfo_t in;
    uint8_t sense = 0;
    char why[96] = "", mounted[NG_PATH_BUF];
    const char *how = NULL;
    ng_err_t e;
    int armed;
    if (s_state == SES_ARMED) return 0;
    {
        uint32_t bp = fw_bus_enable();          /* after a MIL-CD boot (GDmenu, dcload-ip) the drive's registers are blocked */
        if (bp != 3) mgr_log("G1 bus protection was %u: lifted", (unsigned)bp);
    }
    if (fw_version(&s_fw) != 0) {
        lock_st(); s_have_fw = 0; unlock_st();
        jw_str(rs_err(rs, 503, "no_sdw", "no NetGD firmware answered (E0 03 VERSION)"), "fw", NULL);
        return -1;
    }
    lock_st(); s_have_fw = 1; unlock_st();
    if (!(s_fw.caps & FW_CAP_SDW)) {
        jw_str(rs_err(rs, 503, "no_sdw", "this firmware has no SD write session (VERSION caps bit 5)"), "fw", s_fw.fwstr);
        return -1;
    }
    armed = fw_sdw_arm(MGR_ARM_TIMEOUT_S, &sense) == 0;
    if (fw_sdw_info(&in) != 0 || !(in.flags & FW_SDW_INFO_ARMED)) {
        char w[32];
        snprintf(w, sizeof w, "why=%u", (unsigned)in.why);
        /* not armed: device 1 is never touched */
        return arm_fail(rs, armed, w, "NetGD refused ARM (or INFO does not say armed)");
    }
    /* every ARM (the first, and again after an end or a loss): device 1 must answer before g1ata, which has no
       timeouts, is let at it.  g1ata itself is set up once (the card cannot change without a Dreamcast reset). */
    if (ngdev_probe_slave(3000) != 0 || (!s_dev_inited && ngdev_init() != 0))
        return arm_fail(rs, 1, "device1", "device 1 (the SD card) does not answer although armed");
    s_dev_inited = 1;
    ngblk_check_fnv = 0;                        /* b4: no per-write check value; VERIFY at the end instead */
    ngdev_use_dma = 0;                          /* device 1 is PIO only */
    e = ngfs_mount_fast(why, sizeof why, NULL, NULL);
    if (e) return arm_fail(rs, 1, e == NG_E_FS ? "not_fat32" : "mount_io", why[0] ? why : "cannot mount the card");
    mgr_sd_set_mounted(1);
    mgr_guard_detect_mounted(mounted, sizeof mounted, &how);
    lock_st();
    mgr_guard_set(mounted[0] ? mounted : NULL, how, g_mgr.mode == MODE_STANDALONE && mounted[0] ? mounted : NULL);
    s_refused_base = in.refused;
    s_armed_at = s_info_at = mgr_ms();
    s_info_left = MGR_ARM_TIMEOUT_S;
    unlock_st();
    set_state(SES_ARMED, NULL);
    mgr_ui_note("SD session armed%s%s", mounted[0] ? ", mounted " : "", mounted);
    mgr_log("session armed: cap=%u part=%u mounted=%s", (unsigned)in.cap, (unsigned)in.part_lba, mounted[0] ? mounted : "-");
    return 0;
}

static void info_check(void)
{
    ng_sdwinfo_t in;
    if (fw_sdw_info(&in) != 0) mgr_session_lost("io");
    else if (!(in.flags & FW_SDW_INFO_ARMED)) mgr_session_lost(in.end == 2 ? "timeout" : "not_armed");
    else if (in.refused != s_refused_base) mgr_session_lost("refused");
    else {
        lock_st();
        s_info_at = mgr_ms();
        s_info_left = in.left_s ? in.left_s : MGR_ARM_TIMEOUT_S;
        unlock_st();
    }
}

int mgr_session_alive(void)
{
    if (s_state != SES_ARMED) return 0;
    if (mgr_ms() - s_info_at >= 1000u) info_check();
    return s_state == SES_ARMED;
}

int mgr_session_ensure(mgr_resp_t *rs)
{
    /* armed as far as we know: NetGD may have ended the session by itself (timeout, a Dreamcast-side reset of the
       drive); a command to the closed device 1 would hang in g1ata until dev_kos.c's 60 s watchdog aborts */
    if (s_state == SES_ARMED) mgr_session_alive();
    switch (s_state) {
    case SES_ARMED: return 0;
    case SES_IDLE: return mgr_session_arm(rs);
    case SES_LOST: jw_str(rs_err(rs, 409, "rearm_needed", "the SD session was lost; POST /api/session/arm"), "reason", s_lost); return -1;
    default: rs_err(rs, 409, "session_ended", "the SD session has ended; POST /api/session/arm to start again"); return -1;
    }
}

void mgr_session_keepalive(void)
{
    if (s_state != SES_ARMED) return;
    if (!trylock_sd()) return;                  /* someone is using the card: that is traffic already */
    if (s_state == SES_ARMED) info_check();
    unlock_sd();
}

int mgr_session_end(mgr_resp_t *rs)
{
    (void)rs;
    if (s_state == SES_IDLE) return 0;
    mgr_sd_drop(s_state == SES_ARMED);          /* the unfinished upload's ~NGTMP.$$$ */
    if (s_state == SES_ARMED) {
        ngfs_unmount();                         /* f_mount(NULL) + flush: device 1 still answers */
        mgr_sd_set_mounted(0);
    } else {
        forget_volume();
    }
    if (s_state == SES_ARMED || s_state == SES_LOST) fw_sdw_disarm();
    set_state(SES_ENDED, NULL);
    mgr_ui_note("Reset the Dreamcast now (NetGD reads the SD card again)");
    return 0;
}

/* ------------------------------------------------------------------ routes */

void api_session_arm(mgr_req_t *rq, mgr_resp_t *rs)
{
    jw_t *j;
    (void)rq;
    if (mgr_check_busy(rs)) return;
    lock_sd();
    if (s_state == SES_ENDED || s_state == SES_LOST) {
        /* a new ARM: whatever FatFs held is stale */
        if (s_state == SES_LOST) forget_volume();
    }
    if (mgr_session_arm(rs) != 0) { unlock_sd(); return; }
    unlock_sd();
    j = rs_json(rs, 200);
    mgr_session_json(j, "session");
    mgr_sd_info_json(j, "sd");
}

void api_session_end(mgr_req_t *rq, mgr_resp_t *rs)
{
    int abort_ = 0, exit_ = 0;
    char busy[8];
    jw_t *j;
    if (rq->blen) {
        if (!jr_valid_object((const char *)rq->body, rq->blen)) { rs_err(rs, 400, "bad_request", "body is not a JSON object"); return; }
        jr_bool((const char *)rq->body, rq->blen, "abort", &abort_);
        jr_bool((const char *)rq->body, rq->blen, "exit", &exit_);
    }
    if (mgr_busy_job(busy, sizeof busy)) {
        if (!abort_) { jw_str(rs_err(rs, 409, "busy", "a long operation is running (abort: true stops it)"), "job", busy); return; }
        lock_st();
        {
            mgr_job_t *jb = mgr_job_find(busy);
            if (jb) jb->stop = 1;
        }
        unlock_st();
        for (uint32_t t0 = mgr_ms(); mgr_busy_job(NULL, 0) && mgr_ms() - t0 < 30000;) mgr_sleep_ms(50);
        if (mgr_busy_job(busy, sizeof busy)) { jw_str(rs_err(rs, 409, "busy", "the job did not stop"), "job", busy); return; }
    }
    lock_sd();
    mgr_image_lost();                           /* an image job waiting for data: stopped (NETGD.CKP resumes it) */
    mgr_session_end(rs);
    unlock_sd();
    j = rs_json(rs, 200);
    mgr_session_json(j, "session");
    jw_bool(j, "reset_required", s_reset_required);
    jw_str(j, "message", "Reset the Dreamcast so that GDEMU reads the SD card again");
    if (exit_ && g_mgr.mode == MODE_DCLOAD) rs->exit_after = 1;
}
