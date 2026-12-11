/* "back": from the SD / VMU Manager to the DC Toolbox menu with the pad (mgr.h, the "back" section).

   Why the card decides which folder: NetGD b4 has no command that names the folder it serves, and the DC TOOLBOX menu,
   started by GDmenu, does not know its own folder either, so a hand-over from the menu in RAM would carry nothing the
   Manager cannot find out itself.  The Manager reads the card the way it protects its own folder (guard G5, spec 9.2):
   the folders marked NETGD-MGR.TAG (make toolsdisc puts the tag next to the CDI), of which the one whose image's IP.BIN
   title is "DC TOOLBOX".  Exactly one, or nothing happens (two copies: which one runs cannot be told).

   The order (each step only after the one before it worked):
     1. the decision (mgr_back_decide) and the SD lock (g_sd; the API answers 503 leaving from now on);
     2. ARM if the session is not armed: device 1 is the only way to read the card (nothing is written);
     3. the folder and its position for `52 82 n` (b4's n is the n-th folder with an image: netgd-menu's nm_fw_position,
        the walk of the raw directory that matches the firmware);
     4. the session ended (unmount + DISARM): b4 refuses a disc switch while armed;
     5. the G1 bus protection checked again, then `52 82 n`;
     6. the reboot at once: rstgrace (R242) skips reset_goto only for the first DC_RSTn within 8 s of the GOOD.
   A refusal or a failure before 6 leaves the Manager running (a note on the screen says why). */
#include <stdio.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_title.h"
#include "fwctl.h"
#include "fwxfer.h"
#include "nm_fwpos.h"
#include "nm_slot.h"

static volatile int s_req;
static mgr_back_info_t s_last;

static const char *const s_names[MGR_BACK_N] = {
    "ok", "dcload", "prompt", "busy", "written", "leaving", "noarm", "none", "many", "pos", "disarm", "mount", "pcbusy",
    "netdown", "notnetgd"
};

const char *mgr_back_code_name(int code) { return code >= 0 && code < MGR_BACK_N ? s_names[code] : "?"; }

int mgr_back_decide(int mode, int approval_pending, int job_busy, int reset_required, int leaving)
{
    if (leaving) return MGR_BACK_LEAVING;
    if (mode != MODE_STANDALONE) return MGR_BACK_DCLOAD;
    if (approval_pending) return MGR_BACK_PROMPT;
    if (job_busy) return MGR_BACK_BUSY;
    if (reset_required) return MGR_BACK_WRITTEN;
    return MGR_BACK_OK;
}

void mgr_back_request(void) { s_req = 1; }

int mgr_back_take_request(void)
{
    if (!s_req) return 0;
    s_req = 0;
    return 1;
}

void mgr_back_last(mgr_back_info_t *out)
{
    lock_st();
    *out = s_last;
    unlock_st();
}

static int s_own;                       /* HTTP handlers the caller itself occupies (host test route: 1) */
void mgr_back_set_own_handlers(int n) { s_own = n; }

void mgr_back_clear(void)
{
    mgr_set_leaving(0);
    mgr_http_release();
    g_mgr.net_down = 0;
}

/* this run armed the session from idle (the PC had not asked for anything yet): a failure puts it back to idle, so
   that the PC's next SD request arms it as before instead of getting 409 session_ended */
static int s_from_idle;

static void step(const char *s)
{
    lock_st();
    size_t l = strlen(s_last.steps);
    snprintf(s_last.steps + l, sizeof s_last.steps - l, "%s%s", l ? " " : "", s);
    unlock_st();
}

/* the refusals before anything was touched: what to do instead */
static const char *refuse_text(int code)
{
    switch (code) {
    case MGR_BACK_DCLOAD:  return "dcload mode: no back here (PC: netgd end --exit)";
    case MGR_BACK_PROMPT:  return "Back refused: answer the question (A / B) first";
    case MGR_BACK_BUSY:    return "Back refused: an SD job or VMU write is running";
    case MGR_BACK_WRITTEN: return "Back refused: SD written, press RESET instead";
    case MGR_BACK_LEAVING: return "Back: already on the way";
    case MGR_BACK_NETDOWN: return "Network is off: press RESET";
    case MGR_BACK_NOTNETGD: return "Back refused: no NetGD answer to 52 00";
    default:               return "Back refused";
    }
}

/* an SD job, an image job, or a VMU write (vmu_exec runs on an HTTP thread at once with "allow all", without an
   approval: mgr_vmu_write_begin counts it) */
static int job_busy(void) { return mgr_busy_job(NULL, 0) || mgr_guard_busy_folder_set() || mgr_vmu_writes_running() > 0; }

/* g_sd held, the card mounted: the one tagged DC TOOLBOX folder -> its folder, number and firmware position; else
   the reason in why */
static int find_toolbox(char *folder, size_t fn, unsigned *number, unsigned *pos, char *why, size_t wn)
{
    static char tagged[MGR_SELF_MAX][MGR_SELF_PATH];   /* g_sd held */
    char hits[40] = "";
    int n = mgr_guard_find_tagged(tagged, MGR_SELF_MAX), found = 0, r;
    if (n > MGR_SELF_MAX) {
        /* the folders past MGR_SELF_MAX were not kept: "exactly one" could not be told (the ARM refuses every change
           then, too: self_unknown) */
        snprintf(why, wn, "Back failed: %d tagged folders (max %d)", n, MGR_SELF_MAX);
        return MGR_BACK_MANY;
    }
    for (int i = 0; i < n; i++) {
        mgr_title_t ti;
        if (mgr_title_get(tagged[i], &ti) != 0 || !ti.has_ipbin || strcmp(ti.ip_title, MGR_SELF_TITLE_TOOLS)) continue;
        if (!found) snprintf(folder, fn, "%s", tagged[i]);
        if (strlen(hits) + strlen(tagged[i]) + 2 < sizeof hits) {
            size_t l = strlen(hits);
            snprintf(hits + l, sizeof hits - l, "%s%s", l ? " " : "", tagged[i]);
        }
        found++;
    }
    if (!found) {
        snprintf(why, wn, "Back failed: no tagged DC TOOLBOX folder");
        return MGR_BACK_NONE;
    }
    if (found > 1) {
        /* the row keeps "press RESET" (50 columns); which folders: the log */
        snprintf(why, wn, "Back failed: %d DC TOOLBOX folders: press RESET", found);
        mgr_log("back: DC TOOLBOX folders: %s", hits);
        return MGR_BACK_MANY;
    }
    *number = nm_slot_number(folder + 1);
    if (!*number) {
        snprintf(why, wn, "Back failed: %.30s is not a numbered folder", folder);
        return MGR_BACK_POS;
    }
    /* NetGD b4 (the only firmware with the SD session that got us here) reads `52 82 n` as a position */
    r = nm_fw_position(*number, folder + 1, pos);
    if (r != NM_FWPOS_OK) {
        snprintf(why, wn, "Back failed: no firmware position for %.20s (%d)", folder, r);
        return MGR_BACK_POS;
    }
    return MGR_BACK_OK;
}

/* g_sd held: the end of a run that did not restart.  A session this run armed is ended again (nothing was written:
   the card is as it was found); then the note, after the session's own one */
static int fail(int code, int armed_here, const char *why)
{
    if (armed_here && mgr_session_state() == SES_ARMED) mgr_session_end(NULL);
    if (s_from_idle) mgr_session_restore_idle();        /* nothing was written: as the PC left it */
    lock_st();
    s_last.code = code;
    unlock_st();
    mgr_set_leaving(0);
    mgr_http_release();                         /* the PC's connections again (the network was never touched) */
    unlock_sd();
    mgr_ui_note("%s", why);
    mgr_log("back: %s (%s)", mgr_back_code_name(code), s_last.steps);
    return code;
}

int mgr_back_run(void)
{
    char folder[MGR_SELF_PATH] = "", why[96];
    unsigned number = 0, pos = 0;
    int code, armed_here = 0, got = 0, was;
    uint8_t sense = 0;
    if (g_mgr.net_down) {                       /* an earlier "back" stopped the network and then failed */
        mgr_ui_note("%s", refuse_text(MGR_BACK_NETDOWN));
        return MGR_BACK_NETDOWN;
    }
    code = mgr_back_decide(g_mgr.mode, mgr_approval_pending(), job_busy(), mgr_reset_required(), g_mgr.leaving);
    if (code != MGR_BACK_OK) {
        mgr_ui_note("%s", refuse_text(code));
        if (code != MGR_BACK_LEAVING) {
            lock_st();
            memset(&s_last, 0, sizeof s_last);
            s_last.code = code;
            unlock_st();
        }
        return code;
    }
    /* a firmware that answered 52 00 with another version (a stock GDEMU) gets nothing more: refused at once */
    {
        uint32_t w = 0;
        if (mgr_fw_netgd(&w) == 0) {
            mgr_ui_note("Back refused: GDEMU %x.%02x.%x is not NetGD", (unsigned)(w >> 24) & 0xFF,
                        (unsigned)(w >> 16) & 0xFF, (unsigned)(w >> 8) & 0xFF);
            lock_st();
            memset(&s_last, 0, sizeof s_last);
            s_last.code = MGR_BACK_NOTNETGD;
            unlock_st();
            return MGR_BACK_NOTNETGD;
        }
    }
    /* `leaving` is set under g_st, test and set in one: a VMU write (mgr_vmu_write_begin) either counted before this,
       and the check under the SD lock below sees it, or sees `leaving` and does not start.  New API requests get 503. */
    lock_st();
    if (g_mgr.leaving) {
        unlock_st();
        mgr_ui_note("%s", refuse_text(MGR_BACK_LEAVING));
        return MGR_BACK_LEAVING;
    }
    g_mgr.leaving = 1;
    memset(&s_last, 0, sizeof s_last);
    unlock_st();
    s_from_idle = 0;
    mgr_ui_note("Back to the DC Toolbox: looking for its folder ...");
    mgr_ui_render();
    /* the PC's connections end first (new requests already get 503 leaving): before the SD lock, so that a request
       that holds or waits for it can finish, and long before the network goes down (no handler is then inside a socket
       call when KOS's net_shutdown takes the stack away) */
    if (mgr_http_quiesce(MGR_BACK_QUIESCE_MS, s_own) != 0) {
        mgr_http_release();
        mgr_set_leaving(0);
        mgr_ui_note("Back refused: the PC is still busy, try again");
        lock_st();
        s_last.code = MGR_BACK_PCBUSY;
        unlock_st();
        return MGR_BACK_PCBUSY;
    }
    step("quiesce");
    /* the SD lock, without waiting long behind a handler (the UI thread draws nothing meanwhile) */
    for (uint32_t t0 = mgr_ms(); !(got = trylock_sd()) && mgr_ms() - t0 < 5000u;) mgr_sleep_ms(20);
    if (!got) {
        mgr_http_release();
        mgr_set_leaving(0);
        mgr_ui_note("Back refused: the SD card is busy, try again");
        lock_st();
        s_last.code = MGR_BACK_BUSY;
        unlock_st();
        return MGR_BACK_BUSY;
    }
    step("lock");
    /* again under the lock: a request that came in before `leaving` may have written or started something */
    code = mgr_back_decide(g_mgr.mode, mgr_approval_pending(), job_busy(), mgr_reset_required(), 0);
    if (code != MGR_BACK_OK) return fail(code, 0, refuse_text(code));
    /* 52 00 was not answered at start: once more (52 00 only, under the SD lock: no other packet meanwhile).  Nothing
       else goes to the drive unless it says NetGD */
    if (mgr_fw_netgd(NULL) < 0) {
        if (fw_bus_status() != 3) fw_bus_enable();  /* the G1 bus protection, as before every command */
        mgr_gdemu_probe();
        step("52 00");
    }
    if (mgr_fw_netgd(NULL) != 1) {
        uint32_t w = 0;
        mgr_fw_netgd(&w);
        if (w) snprintf(why, sizeof why, "Back refused: GDEMU %x.%02x.%x is not NetGD", (unsigned)(w >> 24) & 0xFF,
                        (unsigned)(w >> 16) & 0xFF, (unsigned)(w >> 8) & 0xFF);
        else snprintf(why, sizeof why, "%s", refuse_text(MGR_BACK_NOTNETGD));
        return fail(MGR_BACK_NOTNETGD, 0, why);
    }
    if ((was = mgr_session_state()) != SES_ARMED) {
        mgr_resp_t rs;
        rs_init(&rs);
        if (mgr_session_arm(&rs) != 0) {
            char err[32] = "?";
            rs_finish(&rs);
            if (rs.body.p) jr_str(rs.body.p, rs.body.len, "error", err, sizeof err);
            rs_free(&rs);
            snprintf(why, sizeof why, "Back failed: SD session not armed (%s)", err);
            return fail(MGR_BACK_NOARM, 0, why);
        }
        rs_free(&rs);
        armed_here = 1;
        s_from_idle = was == SES_IDLE;
        step("arm");
    }
    code = find_toolbox(folder, sizeof folder, &number, &pos, why, sizeof why);
    lock_st();
    snprintf(s_last.folder, sizeof s_last.folder, "%s", folder);
    s_last.number = number;
    s_last.pos = pos;
    unlock_st();
    if (code != MGR_BACK_OK) {
        step("find!");
        return fail(code, armed_here, why);
    }
    step("find");
    if (mgr_reset_required())                   /* nothing above writes; checked once more before the end */
        return fail(MGR_BACK_WRITTEN, armed_here, refuse_text(MGR_BACK_WRITTEN));
    mgr_session_end(NULL);                      /* unmount, DISARM (b4 refuses `52 82` while armed) */
    {
        ng_sdwinfo_t in;
        int ri = fw_sdw_info(&in);
        if (ri != 0 || (in.flags & FW_SDW_INFO_ARMED)) {
            /* INFO unanswered: whether b4 still holds the session (and would refuse, or worse take, `52 82`) is not
               known; refused as when it says armed */
            step("end!");
            return fail(MGR_BACK_DISARM, 0, ri != 0 ? "Back failed: no INFO after the session end"
                                                    : "Back failed: the SD session did not end");
        }
    }
    step("end");
    if (fw_bus_status() != 3) fw_bus_enable();  /* the G1 bus protection (a MIL-CD boot), as before every command */
    step("bus");
    /* Everything that can fail and be undone is behind us.  The network goes now, before `52 82`: KOS's net_shutdown
       (thread joins, the BBA) must not run inside rstgrace's 8 s.  From here a failure cannot give the network back
       (no second net_init in KOS 2.3): the screen says RESET and "back" stays off. */
    mgr_ui_note("Back to the DC Toolbox (%s) ...", folder);
    mgr_ui_render();
    mgr_log("back: %s = 52 82 %u: the network goes down", folder, pos);
    mgr_plat_back_netdown();
    g_mgr.net_down = 1;
    step("netdown");
    if (fw_gdemu_mount((uint16_t)pos, &sense) != 0) {
        lock_st();
        s_last.sense = sense;
        s_last.code = MGR_BACK_MOUNT;
        unlock_st();
        step("mount!");
        if (s_from_idle) mgr_session_restore_idle();
        unlock_sd();                            /* leaving and the HTTP hold stay: there is no network any more */
        mgr_ui_note("Back failed (52 82 %u refused): press RESET", pos);
        mgr_log("back: 52 82 %u (%s) refused, sense %u, network off", pos, folder, (unsigned)sense);
        return MGR_BACK_MOUNT;
    }
    step("mount");
    lock_st();
    s_last.code = MGR_BACK_OK;
    unlock_st();
    /* the last steps are written down BEFORE interrupts go off: no lock, no log, no drawing after mgr_plat_back_irqoff */
    step("irqoff");
    step("reboot");
    mgr_plat_back_irqoff();
    mgr_plat_back_reboot();                     /* KOS: does not return */
    unlock_sd();                                /* host: the Manager stays "leaving" (mgr_back_clear) */
    return MGR_BACK_OK;
}
