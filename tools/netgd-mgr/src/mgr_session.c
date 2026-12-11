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
static uint32_t s_gdemu_fw;             /* the 52 00 firmware word (mgr_gdemu_probe); 0 = not answered */
static int s_netgd_seen;                /* E0 03 VERSION answered "OGDM" once (an ARM got that far) */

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
    mgr_sd_drop(-1);                            /* no I/O: device 1 no longer answers */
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

/* ------------------------------------------------------------------ G1 diagnostics (HW 2026-12-04: E0 03 never
   answered from netgd-mgr although netgd-recv got it on the same board).  The suspected cause: the BIOS read-through
   that lifts the G1 bus protection ran in an HTTP thread while the screen thread drew with the BIOS font (in the same
   ROM); fw_bus_enable now runs with interrupts off, and once at start-up before any thread (mgr_g1_boot_check).
   Whatever happens, the screen (rows 6 and 11) and GET /api/debug say which step of which command failed. */

static fw_bus_info_t s_bus_boot, s_bus_arm;
static int s_have_boot, s_have_arm;
static fw_xfer_trace_t s_dbg_fail, s_dbg_recover;
static uint32_t s_ver_tries, s_ver_fails, s_ver_recovered;
static int s_have_recover;

static void bus_line(void)
{
    char a[24] = "", b[24] = "";
    if (s_have_boot) snprintf(a, sizeof a, "boot %u->%u %ums", (unsigned)s_bus_boot.before, (unsigned)s_bus_boot.after,
                              (unsigned)s_bus_boot.ms);
    if (s_have_arm) snprintf(b, sizeof b, " arm %u->%u", (unsigned)s_bus_arm.before, (unsigned)s_bus_arm.after);
    mgr_ui_diag(0, "G1 bus (3=ok): %s%s", a, b);
}

void mgr_g1_boot_check(void)
{
    fw_bus_enable();
    lock_st();
    s_bus_boot = fw_bus_last;
    s_have_boot = 1;
    unlock_st();
    bus_line();
    /* standalone: whether "back" may be offered (mgr_fw_netgd).  52 00 only, safe on a stock GDEMU */
    if (g_mgr.mode == MODE_STANDALONE) mgr_gdemu_probe();
}

/* 52 00 GDEMU_VERSION alone, the stock record's CDB (fw_probe_gdemu): never an E0 packet, so it may go to a stock
   GDEMU.  The pad alone must not send a stock firmware anything else (the project rule netgd-menu and netgd-t2 keep):
   "back" arms the session (E0 03, E0 10) only once this, or an earlier E0 03, said NetGD. */
void mgr_gdemu_probe(void)
{
    uint32_t fw = 0;
    int r;
    if (fw_bus_status() != 3) fw_bus_enable();
    r = fw_probe_gdemu(NULL, &fw);
    if (r == FW_PROBE_NOANSWER) {
        /* a timed-out 52 00 may leave the drive in its data-in phase (DRQ set): every later packet would then fail
           until a reset.  fw_xfer_recover sends no command (device 0 selected, STATUS read, data drained: safe on a
           stock GDEMU), then 52 00 once more - nothing else */
        fw_xfer_recover(2000, NULL);
        if (fw_bus_status() != 3) fw_bus_enable();
        r = fw_probe_gdemu(NULL, &fw);
    }
    lock_st();
    s_gdemu_fw = r == FW_PROBE_NOANSWER ? 0 : fw;
    unlock_st();
    if (r == FW_PROBE_NOANSWER) mgr_log("52 00: no answer");
    else mgr_log("52 00: GDEMU firmware %08X (%s)", (unsigned)fw, r == FW_PROBE_NETGD ? "NetGD" : "not NetGD");
}

int mgr_fw_netgd(uint32_t *word)
{
    int r;
    lock_st();
    r = s_netgd_seen || s_gdemu_fw == FW_NETGD_GDEMU_WORD ? 1 : s_gdemu_fw ? 0 : -1;
    if (word) *word = s_gdemu_fw;
    unlock_st();
    return r;
}

static void trace_line(const char *what, const fw_xfer_trace_t *t)
{
    mgr_ui_diag(1, "%s %s%s st%02X er%02X ir%02X bc%04X %ums", what, fw_xfer_step_name(t->step),
                t->timeout == 2 ? "!" : t->timeout ? "?" : "", t->status, t->error, t->ireason, t->bytecount,
                (unsigned)t->ms);
}

/* VERSION with the bus check before it, and one retry after fw_xfer_recover */
static int fw_version_diag(void)
{
    int rc;
    fw_bus_enable();                            /* after a MIL-CD boot the drive's registers are blocked */
    lock_st();
    s_bus_arm = fw_bus_last;
    s_have_arm = 1;
    s_ver_tries++;
    unlock_st();
    bus_line();
    if (fw_version(&s_fw) == 0) return 0;
    lock_st();
    s_ver_fails++;
    s_dbg_fail = fw_xfer_fail;
    unlock_st();
    trace_line("E0 03", &s_dbg_fail);
    mgr_log("G1: E0 03 failed at %s (timeout %u) st=%02X alt=%02X err=%02X ir=%02X bc=%04X dev=%02X bus=%u %u ms",
            fw_xfer_step_name(s_dbg_fail.step), (unsigned)s_dbg_fail.timeout, s_dbg_fail.status, s_dbg_fail.altstatus,
            s_dbg_fail.error, s_dbg_fail.ireason, s_dbg_fail.bytecount, s_dbg_fail.devsel, (unsigned)s_dbg_fail.bus,
            (unsigned)s_dbg_fail.ms);
    {
        fw_xfer_trace_t r;
        fw_xfer_recover(2000, &r);              /* device 0 again, STATUS read, leftover data drained */
        lock_st();
        s_dbg_recover = r;
        s_have_recover = 1;
        unlock_st();
    }
    if (fw_bus_status() != 3) {                 /* the protection came back (or never went): once more */
        fw_bus_enable();
        lock_st();
        s_bus_arm = fw_bus_last;
        unlock_st();
        bus_line();
    }
    rc = fw_version(&s_fw);
    if (rc == 0) {
        lock_st();
        s_ver_recovered++;
        unlock_st();
        mgr_ui_diag(1, "E0 03 ok on retry (first: %s st%02X)", fw_xfer_step_name(s_dbg_fail.step), s_dbg_fail.status);
        return 0;
    }
    lock_st();
    s_dbg_fail = fw_xfer_fail;
    unlock_st();
    trace_line("E0 03 x2", &s_dbg_fail);
    return -1;
}

static void hex2(jw_t *j, const char *key, uint8_t v)
{
    char b[4];
    snprintf(b, sizeof b, "%02X", v);
    jw_str(j, key, b);
}

static void trace_json(jw_t *j, const char *key, const fw_xfer_trace_t *t)
{
    char p[16];
    jw_obj(j, key);
    jw_u64(j, "seq", t->seq);
    snprintf(p, sizeof p, "%02X %02X %02X %02X", t->pkt[0], t->pkt[1], t->pkt[2], t->pkt[3]);
    jw_str(j, "pkt", p);
    jw_int(j, "rc", t->rc);
    jw_str(j, "step", fw_xfer_step_name(t->step));
    jw_str(j, "timeout", t->timeout == 2 ? "deadline" : t->timeout ? "step" : NULL);
    jw_u64(j, "ms", t->ms);
    jw_u64(j, "t_start", t->t_start);
    jw_obj(j, "step_ms");
    for (int i = FWX_IDLE; i < FWX_NSTEPS; i++)
        if (t->step_ms[i] != 0xFFFF) jw_int(j, fw_xfer_step_name(i), t->step_ms[i]);
    jw_end(j);
    hex2(j, "status", t->status);
    hex2(j, "altstatus", t->altstatus);
    hex2(j, "error", t->error);
    hex2(j, "ireason", t->ireason);
    hex2(j, "devsel", t->devsel);
    jw_int(j, "bytecount", t->bytecount);
    jw_int(j, "bytecount_data", t->bytecount_data);
    jw_u64(j, "got", t->got);
    jw_u64(j, "bus", t->bus);
    jw_end(j);
}

static void bus_json(jw_t *j, const char *key, const fw_bus_info_t *b, int have)
{
    if (!have) { jw_null(j, key); return; }
    jw_obj(j, key);
    jw_u64(j, "before", b->before);
    jw_u64(j, "after", b->after);
    jw_u64(j, "ms", b->ms);
    jw_bool(j, "custom_bios", (int)b->custom_bios);
    jw_end(j);
}

/* GET /api/debug (the owner only, as every request: mgr_access_check) */
void api_debug(mgr_req_t *rq, mgr_resp_t *rs)
{
    jw_t *j = rs_json(rs, 200);
    fw_xfer_trace_t ring[FW_XFER_RING], fail, rec;
    fw_bus_info_t boot, arm;
    int have_boot, have_arm, have_rec;
    uint32_t seq, tries, fails, recd;
    (void)rq;
    /* the ring is written under the G1 mutex by whoever talks to the drive: a copy, a torn entry at worst */
    memcpy(ring, fw_xfer_ring, sizeof ring);
    seq = fw_xfer_seq;
    lock_st();
    boot = s_bus_boot; arm = s_bus_arm; have_boot = s_have_boot; have_arm = s_have_arm;
    fail = s_dbg_fail; rec = s_dbg_recover; have_rec = s_have_recover;
    tries = s_ver_tries; fails = s_ver_fails; recd = s_ver_recovered;
    unlock_st();
    if (!fail.seq && fw_xfer_fail.seq) fail = fw_xfer_fail;
    jw_obj(j, "bus");
    jw_u64(j, "now", fw_bus_status());
    jw_u64(j, "calls", fw_bus_last.calls);
    bus_json(j, "boot", &boot, have_boot);
    bus_json(j, "arm", &arm, have_arm);
    jw_end(j);
    jw_obj(j, "version");
    jw_u64(j, "tries", tries);
    jw_u64(j, "fails", fails);
    jw_u64(j, "recovered", recd);
    jw_end(j);
    jw_u64(j, "seq", seq);
    if (fail.seq) trace_json(j, "last_fail", &fail); else jw_null(j, "last_fail");
    if (fw_xfer_fail.seq && fw_xfer_fail.seq != fail.seq) trace_json(j, "last_fail_any", &fw_xfer_fail);
    if (have_rec) trace_json(j, "recover", &rec); else jw_null(j, "recover");
    jw_arr(j, "trace");                         /* oldest first */
    for (uint32_t k = seq >= FW_XFER_RING ? seq - FW_XFER_RING + 1 : 1; seq && k <= seq; k++) {
        const fw_xfer_trace_t *t = &ring[k % FW_XFER_RING];
        if (t->seq == k) trace_json(j, NULL, t);
    }
    jw_end(j);
}

int mgr_session_arm(mgr_resp_t *rs)
{
    ng_sdwinfo_t in;
    uint8_t sense = 0;
    char why[96] = "", mounted[NG_PATH_BUF];
    static char self[MGR_SELF_MAX][MGR_SELF_PATH];        /* g_sd held: one ARM at a time */
    const char *how = NULL;
    ng_err_t e;
    int armed, nself;
    jw_t *j;
    if (s_state == SES_ARMED) return 0;
    /* the stock-safe gate (mgr_gdemu_probe): no E0 packet (VERSION, ARM) unless 52 00 said NetGD or an E0 03 answered
       before; a stock GDEMU gets 52 00 and nothing else, from the PC as from the pad (dcload: asked here, first ARM) */
    if (mgr_fw_netgd(NULL) < 0) mgr_gdemu_probe();     /* the bus check, recover and one retry inside */
    {
        uint32_t w = 0;
        int nd = mgr_fw_netgd(&w);
        if (nd != 1) {
            char v[24];
            lock_st(); s_have_fw = 0; unlock_st();
            snprintf(v, sizeof v, "%x.%02x.%x", (unsigned)(w >> 24) & 0xFF, (unsigned)(w >> 16) & 0xFF,
                     (unsigned)(w >> 8) & 0xFF);
            j = rs_err(rs, 503, "no_sdw", nd == 0 ? "not NetGD: 52 00 reports another GDEMU firmware (no E0 command sent)"
                                                  : "no answer to 52 00 (GDEMU version): no E0 command sent");
            jw_str(j, "fw", NULL);
            jw_str(j, "gdemu", nd == 0 ? v : NULL);
            jw_int(j, "bus", fw_bus_status());
            mgr_ui_note("ARM refused: %s", nd == 0 ? "not NetGD (52 00)" : "no answer to 52 00");
            return -1;
        }
    }
    if (fw_version_diag() != 0) {
        uint32_t bus = fw_bus_status();
        lock_st(); s_have_fw = 0; unlock_st();
        j = rs_err(rs, 503, "no_sdw", bus != 3 ? "the G1 bus protection is still on: the drive cannot be reached"
                                               : "no NetGD firmware answered (E0 03 VERSION)");
        jw_str(j, "fw", NULL);
        jw_int(j, "bus", bus);
        jw_str(j, "step", fw_xfer_step_name(s_dbg_fail.step));
        trace_json(j, "trace", &s_dbg_fail);
        return -1;
    }
    lock_st(); s_have_fw = 1; s_netgd_seen = 1;   /* fw_version: "OGDM" */ unlock_st();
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
    /* G5 (standalone only): the folders marked NETGD-MGR.TAG; without one, the default image's folder as before (b4
       cannot say which folder GDmenu started, spec 15) */
    nself = g_mgr.mode == MODE_STANDALONE ? mgr_guard_find_tagged(self, MGR_SELF_MAX) : 0;
    lock_st();
    mgr_guard_set(mounted[0] ? mounted : NULL, how,
                  nself ? self[0] : g_mgr.mode == MODE_STANDALONE && mounted[0] ? mounted : NULL);
    for (int i = 1; i < nself && i < MGR_SELF_MAX; i++) mgr_guard_add_self(self[i]);
    if (nself > MGR_SELF_MAX) mgr_guard_self_overflow();
    s_refused_base = in.refused;
    s_armed_at = s_info_at = mgr_ms();
    s_info_left = MGR_ARM_TIMEOUT_S;
    unlock_st();
    set_state(SES_ARMED, NULL);
    if (nself > MGR_SELF_MAX) mgr_ui_note("%d NETGD-MGR.TAG folders (max %d): no SD changes", nself, MGR_SELF_MAX);
    else mgr_ui_note("SD session armed%s%s", mounted[0] ? ", mounted " : "", mounted);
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

/* "back" (mgr_back.c) armed the session itself from idle and then failed: ended, nothing written -> idle again (the
   first SD request of the PC arms, as before "back").  Not after a write: that keeps the ended state and its reset. */
void mgr_session_restore_idle(void)
{
    int idle;
    lock_st();
    idle = s_state == SES_ENDED && !s_reset_required && !s_writes;
    unlock_st();
    if (idle) set_state(SES_IDLE, NULL);
}

int mgr_session_end(mgr_resp_t *rs)
{
    (void)rs;
    if (s_state == SES_IDLE) return 0;
    mgr_sd_drop(s_state == SES_ARMED ? 1 : -1); /* the unfinished upload's ~NGTMP.$$$ */
    if (s_state == SES_ARMED) {
        ngfs_unmount();                         /* f_mount(NULL) + flush: device 1 still answers */
        mgr_sd_set_mounted(0);
    } else {
        forget_volume();
    }
    if (s_state == SES_ARMED || s_state == SES_LOST) fw_sdw_disarm();
    set_state(SES_ENDED, NULL);
    /* nothing written since the start: NetGD's view of the card is still right, no reset (and no red screen) */
    if (s_reset_required) mgr_ui_note("SD session ended: reset the Dreamcast now");
    else mgr_ui_note("SD session closed (nothing written, no reset)");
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
        /* http_hold: "back" waits for this handler (mgr_http_quiesce); it refuses anyway while a job runs */
        for (uint32_t t0 = mgr_ms(); mgr_busy_job(NULL, 0) && mgr_ms() - t0 < 30000 && !g_mgr.http_hold;) mgr_sleep_ms(50);
        if (mgr_busy_job(busy, sizeof busy)) { jw_str(rs_err(rs, 409, "busy", "the job did not stop"), "job", busy); return; }
    }
    lock_sd();
    mgr_image_lost();                           /* an image job waiting for data: stopped (NETGD.CKP resumes it) */
    mgr_session_end(rs);
    unlock_sd();
    j = rs_json(rs, 200);
    mgr_session_json(j, "session");
    jw_bool(j, "reset_required", s_reset_required);
    jw_str(j, "message", s_reset_required ? "Reset the Dreamcast so that GDEMU reads the SD card again"
                                          : "Nothing was written to the SD card: no reset is needed");
    if (exit_ && g_mgr.mode == MODE_DCLOAD) rs->exit_after = 1;
}
