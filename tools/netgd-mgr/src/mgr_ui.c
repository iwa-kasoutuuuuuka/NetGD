/* The DC screen (spec 13): IP and mode, the session (ARM seconds left), the last request, the approval prompt
   (A approve / B deny), a status note ("Reset the Dreamcast"), START toggles "allow all this boot".
   The pad goes through netgd-recv's ng_btnguard: a button counts only after it was seen released (a pad can
   report a button all the time), and an implausible status never approves anything. */
#include <stdio.h>
#include <string.h>
#include <stdarg.h>
#include <stdlib.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "ng_btnguard.h"

static char u_last[64], u_note[64];
static char u_diag[2][52];              /* G1 diagnostics (rows 6 and 11): the bus protection, the last E0 failure */
#define NETLOG_N 3
static char u_net[NETLOG_N][52];        /* the last network bring-up steps (rows 15..17) */
static ng_btnguard_t g_a, g_b, g_start, g_x;
static int start_was, a_was, b_was;
static uint32_t x_since;                /* when the current hold of X began (0 = not held) */
static int x_fired;                     /* this hold has released the owner already */

void mgr_ui_last(const char *fmt, ...)
{
    va_list ap;
    char t[64];
    va_start(ap, fmt);
    vsnprintf(t, sizeof t, fmt, ap);
    va_end(ap);
    lock_st();
    snprintf(u_last, sizeof u_last, "%s", t);
    unlock_st();
}

void mgr_ui_note(const char *fmt, ...)
{
    va_list ap;
    char t[64];
    va_start(ap, fmt);
    vsnprintf(t, sizeof t, fmt, ap);
    va_end(ap);
    lock_st();
    snprintf(u_note, sizeof u_note, "%s", t);
    unlock_st();
    mgr_log("UI: %s", t);
}

void mgr_ui_diag(int slot, const char *fmt, ...)
{
    va_list ap;
    char t[52];
    if (slot < 0 || slot > 1) return;
    va_start(ap, fmt);
    vsnprintf(t, sizeof t, fmt, ap);
    va_end(ap);
    lock_st();
    snprintf(u_diag[slot], sizeof u_diag[slot], "%s", t);
    unlock_st();
    mgr_log("G1: %s", t);
}

void mgr_ui_netlog(const char *line)
{
    lock_st();
    memmove(u_net[0], u_net[1], sizeof u_net[0] * (NETLOG_N - 1));
    snprintf(u_net[NETLOG_N - 1], sizeof u_net[0], "net: %.46s", line);
    unlock_st();
    mgr_log("NET: %s", line);           /* reaches the dcload console only until the KOS network takes the BBA */
}

volatile int g_hb_on;

/* Row MGR_HB_ROW once the network is up: every thread's heartbeat (2 digits) and what it is doing, the requests answered
   and the KiB received.  U ui (d draw, p pad, v vmu, s sleep), A accept (a), W worker (w wait, l g_st, a approval,
   j job, k keepalive INFO), H the handlers (i idle, h head, b body, r route, s send, k keep-alive wait).  A number
   that stops moving names the thread that hangs; the whole line frozen = nothing runs (bus stall / IRQs off). */
static size_t hb_one(char *out, size_t n, const char *tag, int i)
{
    char c = g_hb[i].stage;
    int w = snprintf(out, n, "%s%02u%c ", tag, (unsigned)(g_hb[i].beat % 100u), c >= 0x21 && c < 0x7F ? c : '-');
    return w < 0 ? 0 : (size_t)w < n ? (size_t)w : n ? n - 1 : 0;
}

void mgr_ui_hb_line(char *out, size_t n)
{
    size_t l = 0;
    if (!n) return;
    out[0] = 0;
    l += hb_one(out + l, n - l, "U", HB_UI);
    l += hb_one(out + l, n - l, "A", HB_ACCEPT);
    l += hb_one(out + l, n - l, "W", HB_WORKER);
    for (int i = HB_H0; i < HB_N; i++) l += hb_one(out + l, n - l, i == HB_H0 ? "H" : "", i);
    if (l + 1 < n) snprintf(out + l, n - l, "r%u %uK", (unsigned)(g_net_requests % 100000u), (unsigned)((g_net_rx >> 10) % 100000u));
}

/* The end of the SD session (HW R219: the one "RESET" row went unnoticed): after POST /api/session/end, and when the
   session was lost after something was written, the whole screen says so in big letters until the PC arms again (or
   the Dreamcast is reset).  A waiting approval (a VMU write) still gets the normal screen.  1 = the notice is up. */
static int end_banner(int st, const char *note, const char *diag)
{
    const char *small[5] = { NULL, NULL, NULL, NULL, NULL };
    char l0[64], l3[64], why[24] = "", o[20];
    mgr_buf_t b;
    jw_t j;
    if (!(st == SES_ENDED || (st == SES_LOST && mgr_reset_required()))) return 0;
    if (st == SES_LOST) {
        const char *p;
        buf_init(&b);
        jw_init(&j, &b);
        jw_obj(&j, NULL);
        mgr_session_json(&j, "s");
        jw_end(&j);
        p = b.p ? strstr(b.p, "\"lost_reason\":\"") : NULL;
        if (p) {
            size_t k = 0;
            p += 15;
            while (p[k] && p[k] != '"' && k + 1 < sizeof why) { why[k] = p[k]; k++; }
            why[k] = 0;
        }
        buf_free(&b);
        snprintf(l0, sizeof l0, "SD session LOST (%s) after writing.", why[0] ? why : "?");
        small[0] = l0;
    } else {
        small[0] = mgr_reset_required() ? "SD session ended. NetGD shows the new files"
                                        : "SD session ended. NetGD reads the card again";
    }
    small[1] = "only after a reset: press RESET (or power off/on),";
    small[2] = "then pick the game in the menu.";
    mgr_access_owner(o, sizeof o);
    snprintf(l3, sizeof l3, "PC: %s  hold X 2 s: release the PC", o[0] ? o : "-");
    small[3] = l3;
    small[4] = diag[0] ? diag : note;           /* a failed re-ARM says why (row 11 of the normal screen) */
    mgr_plat_banner(1, "RESET THE", "DREAMCAST NOW", small, 1);
    return 1;
}

void mgr_ui_render(void)
{
    char l[80], last[64], note[64], prompt[110], net[NETLOG_N][52], diag[2][52];
    int st = mgr_session_state(), have_prompt;
    mgr_buf_t b;
    jw_t j;
    lock_st();
    snprintf(last, sizeof last, "%s", u_last);
    snprintf(note, sizeof note, "%s", u_note);
    memcpy(net, u_net, sizeof net);
    memcpy(diag, u_diag, sizeof diag);
    unlock_st();
    have_prompt = mgr_approval_prompt(prompt, sizeof prompt);
    if (!have_prompt && end_banner(st, note, diag[1])) return;
    mgr_plat_banner(0, NULL, NULL, NULL, 0);
    snprintf(l, sizeof l, "netgd-mgr %s  %s", MGR_VERSION, g_mgr.mode == MODE_DCLOAD ? "(dcload)" : "(standalone)");
    mgr_plat_draw(0, l);
    snprintf(l, sizeof l, "http://%s/   %s", g_mgr.ip, g_mgr.mac);
    mgr_plat_draw(1, l);
    {
        char o[20];
        mgr_access_owner(o, sizeof o);          /* the one client address that is served (spec 3.1) */
        snprintf(l, sizeof l, "PC: %s", o[0] ? o : "(none yet)");
        mgr_plat_draw(2, l);
    }
    /* session line: the left_s from the JSON the API shows */
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    mgr_session_json(&j, "s");
    jw_end(&j);
    {
        const char *p = b.p ? strstr(b.p, "\"left_s\":") : NULL;
        long left = p && p[9] != 'n' ? strtol(p + 9, NULL, 10) : -1;
        if (st == SES_ARMED) snprintf(l, sizeof l, "SD session: ARMED (%lds left)", left);
        else snprintf(l, sizeof l, "SD session: %s", mgr_session_state_name());
    }
    buf_free(&b);
    mgr_plat_draw(3, l);
    snprintf(l, sizeof l, "last: %.50s", last);
    mgr_plat_draw(4, l);
    mgr_plat_draw(5, note);
    mgr_plat_draw(6, diag[0]);
    if (have_prompt) {
        snprintf(l, sizeof l, "%.50s", prompt);
        mgr_plat_draw(7, "APPROVAL NEEDED:");
        mgr_plat_draw(8, l);
        mgr_plat_draw(9, strlen(prompt) > 50 ? prompt + 50 : "");
        mgr_plat_draw(10, "A: approve    B: deny");
    } else {
        mgr_plat_draw(7, "");
        mgr_plat_draw(8, "");
        mgr_plat_draw(9, "");
        mgr_plat_draw(10, "");
    }
    mgr_plat_draw(11, diag[1]);
    snprintf(l, sizeof l, "START: allow all this boot [%s]", g_mgr.allow_all ? "ON" : "off");
    mgr_plat_draw(12, l);
    mgr_plat_draw(13, "hold X 2 s: release the PC (the next one owns)");
    /* after a write NetGD serves the old card contents until a reset: say so whenever no session is open
       (ended, or lost: a lost session's writes are on the card too) */
    if (mgr_reset_required() && st != SES_ARMED) mgr_plat_draw(14, "RESET the Dreamcast now (NetGD reads the card)");
    else mgr_plat_draw(14, "");
    if (g_hb_on) {
        char hb[64];
        mgr_ui_hb_line(hb, sizeof hb);
        mgr_plat_draw(MGR_HB_ROW, hb);
        for (int i = 1; i < NETLOG_N; i++) mgr_plat_draw(15 + i, net[i]);
    } else {
        for (int i = 0; i < NETLOG_N; i++) mgr_plat_draw(15 + i, net[i]);
    }
}

void mgr_ui_pad(void)
{
    uint32_t buttons = 0, t = mgr_ms();
    int odd = 0, a, b, s;
    uint32_t pad = mgr_plat_pad(&buttons, &odd);
    /* approving buttons get pad 0 on an implausible status (ng_btnguard.h) */
    a = ng_btnguard_update(&g_a, odd ? 0 : pad, (buttons & MGR_BTN_A) != 0, t);
    b = ng_btnguard_sample(&g_b, pad, (buttons & MGR_BTN_B) != 0, odd, t);
    s = ng_btnguard_update(&g_start, odd ? 0 : pad, (buttons & MGR_BTN_START) != 0, t);
    /* on the press only: a held button never answers the NEXT prompt */
    if (b && !b_was) mgr_approval_answer(0);
    else if (a && !a_was && !b) mgr_approval_answer(1);
    a_was = a;
    b_was = b;
    if (s && !start_was) {
        g_mgr.allow_all = !g_mgr.allow_all;
        mgr_log("allow all this boot: %s", g_mgr.allow_all ? "on" : "off");
    }
    start_was = s;
    /* X held for MGR_RELEASE_HOLD_MS: the owning PC is forgotten, the next client to ask becomes the owner.
       Like the approvals, never on an implausible status, and only after X was seen released */
    if (ng_btnguard_update(&g_x, odd ? 0 : pad, (buttons & MGR_BTN_X) != 0, t)) {
        if (!x_since) x_since = t ? t : 1;
        if (!x_fired && t - x_since >= MGR_RELEASE_HOLD_MS) {
            x_fired = 1;
            mgr_access_reset();
            mgr_ui_note("PC released: the next client owns netgd-mgr");
        }
    } else {
        x_since = 0;
        x_fired = 0;
    }
}
