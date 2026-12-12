#include <stdio.h>
#include <string.h>
#include "nm_ui.h"
#include "nm_plat.h"
#include "nm_text.h"
#include "ngdev.h"
#include "ngfs.h"
#include "ngtp.h"
#include "nm_net.h"
#include "nm_disc.h"
#include "nm_art.h"
#include "nm_fwpos.h"
#include "ng_plat.h"
#include "nm_tools.h"
#include "crc32.h"

#define LIST_ROW0 2
#define LIST_ROWS 15
#define STATUS_ROW 17
#define HINT_ROW 18
#define TITLE_COLS 38
#define TITLE_COLS_ART (NM_ART_COL - 12)    /* the row is 12 + title columns wide: it ends where the art block starts */

void nm_ui_reset_text(unsigned reset_goto, char *out, size_t n)
{
    if (reset_goto == 0) snprintf(out, n, "Reset: stays in the game (reset_goto off)");
    else if (reset_goto == 1) snprintf(out, n, "Reset: back to this menu");
    else snprintf(out, n, "Reset: goes to %u", reset_goto);
}

void nm_ui_init(nm_ui_t *ui)
{
    memset(ui, 0, sizeof *ui);
    ui->state = NM_S_BOOT;
    ui->handoff_mode = NM_HANDOFF_DEFAULT;
    ui->idle_ms = 300000;
    ui->confirm_max_ms = 30000;
    nm_ui_set_tcpfix(ui, NM_TCPFIX);
    ui->controller = 1;
    nm_input_init(&ui->in);
    nm_art_init(&ui->art);
    nm_ini_defaults(&ui->ini);
    nm_screen_clear(&ui->scr);
}

void nm_ui_set_tcpfix(nm_ui_t *ui, int tcpfix)
{
    ui->tcpfix = tcpfix ? 1 : 0;
    ui->want_bytes = tcpfix ? NGTP_WANT_TCPFIX : NGTP_WANT_STOCK;
    ui->depth = tcpfix ? NGTP_DEPTH_TCPFIX : NGTP_DEPTH_STOCK;
    if (tcpfix) {                       /* make tcpfix NM_WANT=...: an explicit window, never on stock TCP (R178) */
#ifdef NM_WANT
        ui->want_bytes = NM_WANT;
#endif
#ifdef NM_DEPTH
        ui->depth = NM_DEPTH;
#endif
    }
}

/* The buttons of this frame.  A, B and START are events only from a pad that has been seen with them released (ng_btnguard.h). */
static uint32_t read_events(nm_ui_t *ui, uint32_t now)
{
    uint32_t btn, pad = nm_plat_pad(&btn), ev;
    int odd = (btn & NM_BTN_ODD) != 0;
    btn &= ~(uint32_t)NM_BTN_ODD;
    ev = nm_input_update(&ui->in, btn, now);
    ui->pad_id = odd ? 0 : pad;         /* what approves something sees an implausible status as no pad */
    if (!ng_btnguard_sample(&ui->bguard, pad, (btn & NM_BTN_B) != 0, odd, now)) ev &= ~(uint32_t)NM_BTN_B;
    if (!ng_btnguard_update(&ui->aguard, ui->pad_id, (btn & NM_BTN_A) != 0, now)) ev &= ~(uint32_t)NM_BTN_A;
    if (!ng_btnguard_update(&ui->sguard, ui->pad_id, (btn & NM_BTN_START) != 0, now)) ev &= ~(uint32_t)NM_BTN_START;
    return ev;
}

/* With B stuck, START does what B would do on the screens that have no other way back.  Never with a healthy pad. */
static int stuck_back(const nm_ui_t *ui)
{
    return ng_btnguard_stuck(&ui->bguard) && (ui->events & NM_BTN_START);
}

/* ---- drawing helpers ---- */

static void draw_frame(nm_ui_t *ui, const char *hint1, const char *hint2)
{
    char right[32];
    nm_screen_row(&ui->scr, 0, NM_APP_TITLE " " NM_VERSION, NM_ATTR_INVERT);
    if (ui->gdemu_fw)
        snprintf(right, sizeof right, "fw %x.%x.%x ", (unsigned)(ui->gdemu_fw >> 24) & 0xFF, (unsigned)(ui->gdemu_fw >> 16) & 0xFF,
                 (unsigned)(ui->gdemu_fw >> 8) & 0xFF);
    else if (ui->fw.fwstr[0])
        snprintf(right, sizeof right, "fw %.20s ", ui->fw.fwstr);
    else
        right[0] = 0;
    nm_screen_put_right(&ui->scr, 0, right, NM_ATTR_INVERT);
    nm_screen_row(&ui->scr, HINT_ROW, hint1, NM_ATTR_DIM);
    nm_screen_row(&ui->scr, HINT_ROW + 1, hint2, NM_ATTR_DIM);
}

static void game_row(const nm_game_t *g, int selected, int tcols, char *out, int *attr)
{
    char t[NM_TITLE_MAX + 24], fit[TITLE_COLS + 1], num[8];
    const char *kind = g->kind == NM_KIND_GDI ? "GDI" : g->kind == NM_KIND_CDI ? "CDI" : g->kind == NM_KIND_CUE ? "CUE" : "   ";
    *attr = selected ? NM_ATTR_INVERT : NM_ATTR_NORMAL;
    if (g->number) snprintf(num, sizeof num, "%04u", g->number); else snprintf(num, sizeof num, "    ");
    if (g->state == NM_ST_PARTIAL) snprintf(t, sizeof t, "%s (incomplete)", g->title);
    else if (g->state == NM_ST_ERROR) snprintf(t, sizeof t, "%s (read error)", g->title);
    else snprintf(t, sizeof t, "%s", g->title);
    if (!selected && (g->state == NM_ST_PARTIAL || g->state == NM_ST_EMPTY || g->state == NM_ST_ERROR)) *attr = NM_ATTR_DIM;
    nm_text_fit(fit, sizeof fit, t, tcols);
    snprintf(out, NM_COLS + 1, "%c%s  %-*s %s %c", selected ? '>' : ' ', num, tcols, fit,
             g->state == NM_ST_COMPLETE ? kind : "   ", (g->flags & NM_F_DEFAULT) ? '*' : ' ');
}

static void status_text(const nm_ui_t *ui, char *out, size_t n)
{
    const nm_scan_t *sc = &ui->scan;
    char reset[64], line[160];
    int warn = 0;
    if (!ui->controller) { snprintf(out, n, "No controller"); return; }
    if (ui->msg[0] && (int32_t)(ui->now - ui->msg_until) < 0) { snprintf(out, n, "%s", ui->msg); return; }
    if (ui->state == NM_S_NET_IDLE || ui->state == NM_S_NET_BUSY) { out[0] = 0; return; }
    if (ui->state == NM_S_TOOLS && ui->tools_from != NM_S_LIST) { out[0] = 0; return; }     /* no list behind it */
    if (sc->state == NM_SCAN_RUNNING) {
        snprintf(out, n, "Scanning %d/%d ...", sc->next, sc->total);
        return;
    }
    if (sc->state == NM_SCAN_ABORTED) {
        snprintf(out, n, "SD read error (scan stopped)  %d games", ui->list.count);
        return;
    }
    snprintf(line, sizeof line, "%d game%s", ui->list.count, ui->list.count == 1 ? "" : "s");
    if (ui->list.truncated) { strcat(line, "  list truncated"); warn = 1; }
    if (ui->list.duplicate) { size_t l = strlen(line); snprintf(line + l, sizeof line - l, "  duplicate number %02u", ui->list.duplicate); warn = 1; }
    if (sc->failed) { size_t l = strlen(line); snprintf(line + l, sizeof line - l, "  %d unreadable", sc->failed); warn = 1; }
    if (!warn) {
        size_t l = strlen(line);
        nm_ui_reset_text(ui->ini.reset_goto, reset, sizeof reset);
        snprintf(line + l, sizeof line - l, "  %s", reset);
    }
    snprintf(out, n, "%s", line);
}

static void draw_status(nm_ui_t *ui, int attr)
{
    char s[160], fit[NM_COLS + 1];
    status_text(ui, s, sizeof s);
    nm_text_fit(fit, sizeof fit, s, NM_COLS);
    nm_screen_row(&ui->scr, STATUS_ROW, fit, attr);
}

static void draw_list(nm_ui_t *ui)
{
    nm_screen_clear(&ui->scr);
    for (int r = 0; r < LIST_ROWS; r++) {
        int i = ui->top + r;
        char line[NM_COLS + 8];
        int attr;
        if (i >= ui->list.count) break;
        game_row(&ui->list.items[i], i == ui->cursor, ui->art_layout ? TITLE_COLS_ART : TITLE_COLS, line, &attr);
        nm_screen_row(&ui->scr, LIST_ROW0 + r, line, attr);
        if (ui->art_layout)                                         /* the art block stays blank (the platform draws the picture there) */
            for (int c = NM_ART_COL; c < NM_COLS; c++) { ui->scr.ch[LIST_ROW0 + r][c] = ' '; ui->scr.attr[LIST_ROW0 + r][c] = NM_ATTR_NORMAL; }
    }
    if (ui->list.count == 0 && ui->scan.state == NM_SCAN_DONE)
        nm_screen_put(&ui->scr, LIST_ROW0 + 1, 2, "No game folders on the card.", NM_ATTR_NORMAL);
    /* no Y when the network failed for good (KOS: no second net_init, nm_net.h) */
    draw_frame(ui, nm_net_final() ? "A:Start  X:Tools  START:BIOS menu" : "A:Start  X:Tools  Y:Network  START:BIOS menu",
               "Up/Down:Select  Left/Right, L/R:Page");
    draw_status(ui, NM_ATTR_NORMAL);
}

static void draw_info(nm_ui_t *ui)
{
    char reset[64], buf[96];
    const char *def = ui->scan.default_image[0] ? ui->scan.default_image : "(none)";
    nm_screen_clear(&ui->scr);
    draw_frame(ui, ng_btnguard_stuck(&ui->bguard) ? "A:Switch hand-off  START:Back (B is stuck)" : "A:Switch hand-off  B:Back", "");
    nm_screen_printf(&ui->scr, 2, 1, NM_ATTR_NORMAL, "Firmware      %.24s", ui->fw.fwstr);
    nm_screen_printf(&ui->scr, 3, 1, NM_ATTR_NORMAL, "Protocol      OGDM %u  features 0x%02X%s%s%s%s", ui->fw.proto, ui->fw.caps,
                     (ui->fw.caps & FW_CAP_SESSION) ? " session" : "", (ui->fw.caps & FW_CAP_CHECKSUM) ? " checksum" : "",
                     (ui->fw.caps & FW_CAP_DMA) ? " dma" : "", (ui->fw.caps & FW_CAP_SDW) ? " sdw" : "");
    nm_ui_reset_text(ui->ini.reset_goto, reset, sizeof reset);
    nm_screen_printf(&ui->scr, 4, 1, NM_ATTR_NORMAL, "%s", reset);
    nm_screen_printf(&ui->scr, 5, 1, NM_ATTR_NORMAL, "GDEMU.INI      %s", ui->scan.have_ini ? "found" : "not found");
    snprintf(buf, sizeof buf, "open_time %u ms%s  detect_time %u ms%s", ui->ini.open_time, ui->scan.ini.open_time_set ? "" : " (default)",
             ui->ini.detect_time, ui->scan.ini.detect_time_set ? "" : " (default)");
    nm_screen_printf(&ui->scr, 6, 1, NM_ATTR_NORMAL, "%.51s", buf);
    nm_screen_printf(&ui->scr, 7, 1, NM_ATTR_NORMAL, "Default image %.37s", def);
    nm_screen_printf(&ui->scr, 8, 1, NM_ATTR_NORMAL, "Games         %d", ui->list.count);
    if (ui->stack_ok)                   /* a stack-hw firmware: high-water mark since its reset (PLAN A-1) */
        nm_screen_printf(&ui->scr, 9, 1, NM_ATTR_NORMAL, "Stack         %u of %u bytes used%s", (unsigned)ui->stack.used,
                         (unsigned)ui->stack.reserved, ui->stack.used >= ui->stack.reserved ? " OVERRUN" : "");
    nm_screen_printf(&ui->scr, 10, 1, NM_ATTR_NORMAL, "Hand-off      %s",
                     ui->handoff_mode == NM_HANDOFF_REBOOT ? "restart the console" : "BIOS menu");
    draw_status(ui, NM_ATTR_NORMAL);
}

static void draw_text_screen(nm_ui_t *ui, const char *l1, const char *l2, const char *l3, const char *l4, const char *l5)
{
    nm_screen_clear(&ui->scr);
    draw_frame(ui, "START:BIOS menu", "");
    nm_screen_put(&ui->scr, 3, 2, l1, NM_ATTR_WARN);
    if (l2) nm_screen_put(&ui->scr, 5, 2, l2, NM_ATTR_NORMAL);
    if (l3) nm_screen_put(&ui->scr, 6, 2, l3, NM_ATTR_NORMAL);
    if (l4) nm_screen_put(&ui->scr, 7, 2, l4, NM_ATTR_NORMAL);
    if (l5) nm_screen_put(&ui->scr, 8, 2, l5, NM_ATTR_NORMAL);
}

/* ---- cursor ---- */

static void remember_cursor(nm_ui_t *ui)
{
    if (ui->cursor >= 0 && ui->cursor < ui->list.count)
        snprintf(ui->cursor_folder, sizeof ui->cursor_folder, "%s", ui->list.items[ui->cursor].folder);
    else
        ui->cursor_folder[0] = 0;
}

static void fix_view(nm_ui_t *ui)
{
    int n = ui->list.count;
    if (ui->cursor >= n) ui->cursor = n - 1;
    if (ui->cursor < 0) ui->cursor = 0;
    if (ui->cursor < ui->top) ui->top = ui->cursor;
    if (ui->cursor >= ui->top + LIST_ROWS) ui->top = ui->cursor - LIST_ROWS + 1;
    if (ui->top > n - LIST_ROWS) ui->top = n - LIST_ROWS;
    if (ui->top < 0) ui->top = 0;
}

static void move_cursor(nm_ui_t *ui, int delta, int page)
{
    int n = ui->list.count;
    if (!n) return;
    ui->cursor += delta;
    if (page) ui->top += delta;
    if (ui->cursor < 0) ui->cursor = 0;
    if (ui->cursor >= n) ui->cursor = n - 1;
    fix_view(ui);
    remember_cursor(ui);
}

/* the scan removed items: find the item the cursor was on again */
static void relocate_cursor(nm_ui_t *ui)
{
    int i = ui->cursor_folder[0] ? nm_list_find_folder(&ui->list, ui->cursor_folder) : -1;
    if (i >= 0) ui->cursor = i;
    fix_view(ui);
    remember_cursor(ui);
}

/* ---- the states ---- */

static void to_nosd(nm_ui_t *ui, const char *why)
{
    snprintf(ui->why, sizeof ui->why, "%s", why);
    ui->state = NM_S_NOSD;
}

static void start_scan(nm_ui_t *ui)
{
    ui->cursor = ui->top = 0;
    nm_art_cancel(&ui->art);
    if (nm_scan_begin(&ui->scan, &ui->list, NM_SHOW_SLOT1) != 0) { to_nosd(ui, "read error"); return; }
    ui->ini = ui->scan.ini;
    ui->scan_gen_seen = ui->scan.generation;
    remember_cursor(ui);
    ui->state = NM_S_LIST;
}

/* The stock-safe gate (as netgd-t2's t2_gate): 52 00 GDEMU_VERSION first, byte for byte the CDB the stock record has, and
   E0 03 VERSION only when 52 00 reports NetGD's 5.20.0 (fw_probe_netgd, fwctl.h).  A stock GDEMU gets 52 00 and nothing else
   from the menu: no E0 packet (VERSION, session, mount by name), no SD access.  START then only hands over to the BIOS. */
static void boot_work(nm_ui_t *ui)
{
    uint32_t boot = 0, fwv = 0;
    char why[96];
    int r = fw_probe_netgd(&ui->fw, &boot, &fwv);
    ui->gdemu_fw = r == FW_PROBE_NOANSWER ? 0 : fwv;
    if (r != FW_PROBE_NETGD) {
        if (r == FW_PROBE_NOANSWER) snprintf(ui->why, sizeof ui->why, "The drive did not answer 52 00 (GDEMU version).");
        else if (r == FW_PROBE_OTHER)
            snprintf(ui->why, sizeof ui->why, "GDEMU %x.%02x.%x is not NetGD: no NetGD command sent.", (unsigned)(fwv >> 24) & 0xFF,
                     (unsigned)(fwv >> 16) & 0xFF, (unsigned)(fwv >> 8) & 0xFF);
        else snprintf(ui->why, sizeof ui->why, "GDEMU 5.20.0, but no OGDM answer to E0 03.");
        ui->state = NM_S_NOFW;
        return;
    }
    nm_sd_init(&ui->sd, &ui->fw);
    if (nm_sd_open(&ui->sd, nm_plat_millis(), why, sizeof why) != 0) { to_nosd(ui, why); return; }
    if (ngfs_mount_light(why, sizeof why) != NG_OK) { nm_sd_end(&ui->sd); to_nosd(ui, why); return; }
    ui->sd_mounted = 1;
    start_scan(ui);
}

/* The light mount goes and the card is given back (b4: DISARM), without I/O to the card: before a launch, the BIOS, the
   network screen.  The menu never wrote, so the firmware's view of the card is still right (no reset needed). */
static void sd_release(nm_ui_t *ui)
{
    nm_art_cancel(&ui->art);
    if (ui->sd_mounted) { ngfs_unmount(); ui->sd_mounted = 0; }
    nm_sd_end(&ui->sd);
}

/* the light mount again (after a dialog / the network screen): b4 ARMs again first */
static int sd_remount(nm_ui_t *ui)
{
    char why[96];
    if (ui->sd_mounted) return 0;
    if (nm_sd_open(&ui->sd, nm_plat_millis(), why, sizeof why) != 0) { to_nosd(ui, why); return -1; }
    if (ngfs_mount_light(why, sizeof why) != NG_OK) { nm_sd_end(&ui->sd); to_nosd(ui, why); return -1; }
    ui->sd_mounted = 1;
    return 0;
}

/* ---- launching ---- */

static void folder_label(const nm_ui_t *ui, char *out, size_t n)
{
    if (ui->dlg_number) snprintf(out, n, "%02u", ui->dlg_number);
    else snprintf(out, n, "%s", ui->dlg_folder);
}

static void set_msg(nm_ui_t *ui, const char *text, uint32_t ms)
{
    snprintf(ui->msg, sizeof ui->msg, "%s", text);
    ui->msg_until = ui->now + ms;
}

static void show_dialog(nm_ui_t *ui, int kind)
{
    ui->dialog = kind;
    ui->state = NM_S_DIALOG;
}

static void enter_handoff(nm_ui_t *ui, const char *msg, int target)
{
    snprintf(ui->start_msg, sizeof ui->start_msg, "%s", msg);
    ui->handoff_target = target;
    ui->handoff_since = ui->now;
    ui->state = NM_S_HANDOFF;
}

static void begin_launch(nm_ui_t *ui)
{
    const nm_game_t *g;
    if (ui->list.count == 0) return;
    g = &ui->list.items[ui->cursor];
    ui->dlg_number = g->number;
    snprintf(ui->dlg_folder, sizeof ui->dlg_folder, "%s", g->folder);
    if (g->state == NM_ST_EMPTY) { show_dialog(ui, NM_DLG_NOIMAGE); return; }
    if (g->state == NM_ST_PARTIAL) { show_dialog(ui, NM_DLG_INCOMPLETE); return; }
    ui->fw_pos = 0;
    if (nm_fw_positional(ui->fw.caps)) {
        /* NetGD b4: `52 82 n` mounts the n-th folder with an image (run6h.rs), not folder n, and has no mount by name.
           The position comes from the card with the firmware's rules (nm_fwpos.h), read now while the card is mounted;
           anything it cannot place exactly is a dialog, never a guess (a wrong n boots another disc or folder 01). */
        int r = g->number ? nm_fw_position(g->number, g->folder, &ui->fw_pos) : 0;
        if (!g->number || r != NM_FWPOS_OK) { ui->fw_pos_err = r; ui->fw_pos = 0; show_dialog(ui, NM_DLG_NOPOS); return; }
    }
    nm_art_cancel(&ui->art);                                        /* its file must be closed before the volume goes */
    nm_launch_begin(&ui->launch, ui->fw_pos ? ui->fw_pos : g->number, g->folder, nm_ini_ready_limit_ms(&ui->ini));
    ui->sd_mounted = 0;
    nm_sd_end(&ui->sd);                                             /* b4 refuses a disc switch while the SD session is armed */
    ui->state = NM_S_LAUNCH;
}

/* back to the list after a dialog: the light mount comes back (the menu's own image is still the mounted one) */
static void back_to_list(nm_ui_t *ui)
{
    if (sd_remount(ui) != 0) return;
    ui->state = NM_S_LIST;
}

static void launch_frame(nm_ui_t *ui)
{
    char label[NM_FOLDER_MAX + 1], msg[NM_COLS + 1];
    switch (nm_launch_step(&ui->launch)) {
    case NM_L_OK:
        folder_label(ui, label, sizeof label);
        snprintf(msg, sizeof msg, "Starting %s ...", label);
        enter_handoff(ui, msg, ui->handoff_mode);
        break;
    case NM_L_NOIMAGE: show_dialog(ui, NM_DLG_NOIMAGE); break;
    case NM_L_FWERR: show_dialog(ui, NM_DLG_FWERR); break;
    case NM_L_NOTREADY: show_dialog(ui, NM_DLG_NOTREADY); break;
    default: break;
    }
}

/* ---- the transfer screen (design 7.4) ---- */

static void draw_net(nm_ui_t *ui)
{
    char line[NM_COLS + 40];
    const ng_ui_t *u = &ui->prog;
    int busy = ui->state == NM_S_NET_BUSY;
    nm_screen_clear(&ui->scr);
    draw_frame(ui, ng_btnguard_stuck(&ui->bguard) ? (busy ? "B is stuck: stop from the PC" : "START:Leave this screen (B is stuck)")
                   : busy ? "B:Stop safely (a later push resumes)" : "B:Leave this screen",
               "Send with: netgd-send push <image> --host <IP> --code <code>");
    nm_screen_printf(&ui->scr, 2, 1, NM_ATTR_NORMAL, "IP %s  port %u  code %04u", ui->ip, (unsigned)NGTP_PORT, (unsigned)ui->code);
    if (!ui->srv.connected) snprintf(line, sizeof line, "waiting for the PC%s", ui->srv.session ? " (session open)" : "");
    else if (!ui->srv.hello) snprintf(line, sizeof line, "client connected");
    else snprintf(line, sizeof line, "client %.20s%s", ui->srv.client, ui->srv.session ? "  session open" : "");
    nm_screen_put(&ui->scr, 3, 1, line, NM_ATTR_NORMAL);
    nm_screen_printf(&ui->scr, 4, 1, NM_ATTR_DIM, "window %u KiB x %d (%s)", (unsigned)(ui->srv.want_max / 1024), ui->srv.depth,
                     ui->tcpfix ? "tcpfix" : "stock tcp");
    if (ui->prog_valid) {
        int pct = u->total ? (int)(u->cum * 100 / u->total) : 0;
        nm_screen_printf(&ui->scr, 5, 1, NM_ATTR_NORMAL, "%s %d/%d", ui->prog_op, u->fi, u->fn);
        nm_screen_printf(&ui->scr, 6, 1, NM_ATTR_NORMAL, "%.50s", ui->prog_file);
        nm_screen_bar(&ui->scr, 7, 1, 40, pct, NM_ATTR_NORMAL);
        nm_screen_printf(&ui->scr, 7, 42, NM_ATTR_NORMAL, "%3d%%", pct);
        nm_screen_printf(&ui->scr, 8, 1, NM_ATTR_NORMAL, "%u KB/s  %u/%u MB", (unsigned)(u->rate / 1024), (unsigned)(u->cum >> 20),
                         (unsigned)(u->total >> 20));
        if (u->rate && u->total > u->cum) {
            unsigned left = (unsigned)((u->total - u->cum) / u->rate);
            nm_screen_printf(&ui->scr, 9, 1, NM_ATTR_NORMAL, "left about %u min %u s", left / 60, left % 60);
        }
    }
    for (int i = 0; i < ui->nlog; i++) nm_screen_printf(&ui->scr, 11 + i, 1, NM_ATTR_NORMAL, "%.51s", ui->log[i]);
    draw_status(ui, NM_ATTR_NORMAL);
}

static void draw_net_confirm(nm_ui_t *ui)
{
    uint32_t held = ng_holdconfirm_ms(&ui->confirm_a, ui->now);
    nm_screen_clear(&ui->scr);
    draw_frame(ui, ng_btnguard_stuck(&ui->confirm_a.g) ? "Release A, then hold it for 1 second" : "Hold A for 1 second: allow",
               ng_btnguard_stuck(&ui->bguard) ? "B is stuck: 30 seconds refuses" : "B (or 30 seconds): refuse");
    nm_screen_printf(&ui->scr, 3, 2, NM_ATTR_WARN, "The PC asks to %s a protected folder:", ui->confirm_what);
    nm_screen_printf(&ui->scr, 5, 2, NM_ATTR_NORMAL, "%.48s", ui->confirm_folder);
    nm_screen_put(&ui->scr, 7, 2, "The folder is the card's default image or 01.", NM_ATTR_NORMAL);
    nm_screen_bar(&ui->scr, 9, 2, 20, (int)(held > 1000 ? 100 : held / 10), NM_ATTR_NORMAL);
}

static void draw_tools(nm_ui_t *ui);
static void draw_tool_run(nm_ui_t *ui);

static void draw_state(nm_ui_t *ui)
{
    switch (ui->state) {
    case NM_S_LIST: draw_list(ui); break;
    case NM_S_INFO: draw_info(ui); break;
    case NM_S_NOFW:
        draw_text_screen(ui, "NetGD firmware not found", ui->why, "This menu works with the NetGD firmware only",
                         "(a stock GDEMU is not supported).", "Nothing was read from the SD card.");
        nm_screen_row(&ui->scr, HINT_ROW, "X:Tools  START:BIOS menu", NM_ATTR_DIM);
        break;
    case NM_S_NOSD: {
        char w[120];
        if (!strncmp(ui->why, "SD card", 7)) {                     /* b4: the ARM (nm_sd.c) */
            draw_text_screen(ui, ui->why, "NetGD did not open the SD card for reading.", "Reset the console to try again.", NULL, NULL);
            nm_screen_row(&ui->scr, HINT_ROW, "X:Tools  START:BIOS menu", NM_ATTR_DIM);
            break;
        }
        snprintf(w, sizeof w, "SD card: %s", ui->why);
        draw_text_screen(ui, w, "The menu needs a FAT32 card (first partition)", "in the NetGD board's SD slot.", NULL, NULL);
        nm_screen_row(&ui->scr, HINT_ROW, "X:Tools  START:BIOS menu", NM_ATTR_DIM);
        break;
    }
    case NM_S_LAUNCH: {
        char label[NM_FOLDER_MAX + 1];
        folder_label(ui, label, sizeof label);
        nm_screen_clear(&ui->scr);
        draw_frame(ui, "", "");
        nm_screen_printf(&ui->scr, 3, 2, NM_ATTR_NORMAL, "Mounting %s ...", label);
        if (ui->launch.phase == 1)
            nm_screen_printf(&ui->scr, 5, 2, NM_ATTR_NORMAL, "Waiting for the drive ... %u s",
                             (unsigned)(nm_launch_waited_ms(&ui->launch) / 1000));
        break;
    }
    case NM_S_DIALOG: {
        char label[NM_FOLDER_MAX + 1];
        folder_label(ui, label, sizeof label);
        nm_screen_clear(&ui->scr);
        draw_frame(ui, ui->dialog != NM_DLG_NOTREADY ? "A:Back to the list"
                       : ng_btnguard_stuck(&ui->bguard) ? "A:Wait again  START:Back (B is stuck)" : "A:Wait again  B:Back to the list", "");
        switch (ui->dialog) {
        case NM_DLG_NOIMAGE:
            nm_screen_printf(&ui->scr, 4, 2, NM_ATTR_WARN, "No image in folder %s", label);
            nm_screen_put(&ui->scr, 6, 2, "The firmware found no disc image to mount there.", NM_ATTR_NORMAL);
            break;
        case NM_DLG_INCOMPLETE:
            nm_screen_printf(&ui->scr, 4, 2, NM_ATTR_WARN, "Image in folder %s is incomplete", label);
            nm_screen_put(&ui->scr, 6, 2, "Send it again (netgd-send push, resume).", NM_ATTR_NORMAL);
            break;
        case NM_DLG_NOPOS:
            nm_screen_printf(&ui->scr, 4, 2, NM_ATTR_WARN, "Cannot start %s on this firmware", label);
            nm_screen_put(&ui->scr, 6, 2,
                          ui->fw_pos_err == 0 ? "NetGD b4 starts numbered folders only."
                          : ui->fw_pos_err == NM_FWPOS_IO ? "SD read error while finding its position."
                          : ui->fw_pos_err == NM_FWPOS_NOIMAGE ? "The firmware sees no GDI/CDI/CUE in it."
                          : ui->fw_pos_err == NM_FWPOS_TOOMANY ? "Too many numbered folders on the card."
                          : ui->fw_pos_err == NM_FWPOS_DUP ? "Another folder has the same number: rename one."
                          : "Not a numbered folder for the firmware.", NM_ATTR_NORMAL);
            break;
        case NM_DLG_FWERR:
            nm_screen_printf(&ui->scr, 4, 2, NM_ATTR_WARN, "Firmware error while mounting %s", label);
            nm_screen_printf(&ui->scr, 6, 2, NM_ATTR_NORMAL, "sense key %u", ui->launch.sense);
            break;
        default:
            nm_screen_put(&ui->scr, 4, 2, "Drive not ready", NM_ATTR_WARN);
            nm_screen_printf(&ui->scr, 6, 2, NM_ATTR_NORMAL, "%s did not become READY in %u s.", label,
                             (unsigned)(ui->launch.limit_ms / 1000));
            break;
        }
        break;
    }
    case NM_S_CONFIRM_BIOS:
        nm_screen_clear(&ui->scr);
        draw_frame(ui, "A:Yes, go to the BIOS menu", ng_btnguard_stuck(&ui->bguard) ? "START:No, stay in the menu (B is stuck)" : "B:No, stay in the menu");
        nm_screen_put(&ui->scr, 4, 2, "Go back to the BIOS menu?", NM_ATTR_WARN);
        break;
    case NM_S_HANDOFF:
        nm_screen_clear(&ui->scr);
        draw_frame(ui, "", "");
        nm_screen_put(&ui->scr, 4, 2, ui->start_msg, NM_ATTR_NORMAL);
        break;
    case NM_S_NET_IDLE:
    case NM_S_NET_BUSY: draw_net(ui); break;
    case NM_S_NET_CONFIRM: draw_net_confirm(ui); break;
    case NM_S_TOOLS: draw_tools(ui); break;
    case NM_S_TOOL_LOAD:
    case NM_S_TOOL_EXEC: draw_tool_run(ui); break;
    case NM_S_FATAL:
        draw_text_screen(ui, ui->fatal, "The console is left as it is.", "Reset it: the firmware brings the card back.", NULL, NULL);
        break;
    default: break;
    }
}

/* ---- the transfer: hooks for the NGTP server and the screens' flow ---- */

static void net_redraw(nm_ui_t *ui)
{
    ui->now = nm_plat_millis();
    draw_state(ui);
    nm_plat_present(&ui->scr);
}

static int line_worth_showing(const char *l)
{
    static const char *const keep[] = { "NGD:ERROR", "NGD:DONE", "NGD:FINISH", "NGD:MOUNT pct=100", "NGD:FILE", "NGD:STOP",
                                        "NGD:VERIFY", "NGD:DELETE", "NGD:RESUME", "NGD:NOTE", "NGD:HELLO" };
    for (unsigned i = 0; i < sizeof keep / sizeof keep[0]; i++)
        if (!strncmp(l, keep[i], strlen(keep[i]))) return 1;
    return 0;
}

static void hk_line(void *ctx, const char *line, int throttled)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    if (throttled || !line_worth_showing(line)) return;
    if (ui->nlog == 5) {
        for (int i = 1; i < 5; i++) memcpy(ui->log[i - 1], ui->log[i], sizeof ui->log[0]);
        ui->nlog = 4;
    }
    snprintf(ui->log[ui->nlog++], sizeof ui->log[0], "%s", line + 4);          /* without the "NGD:" */
}

static void hk_progress(void *ctx, const ng_ui_t *u)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    ui->prog = *u;
    snprintf(ui->prog_op, sizeof ui->prog_op, "%s", u->op ? u->op : "");
    snprintf(ui->prog_file, sizeof ui->prog_file, "%s", u->file ? u->file : "");
    ui->prog_valid = 1;
    net_redraw(ui);
}

static int hk_stop(void *ctx)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    uint32_t pad = 0;
    int odd = 0, down = ng_plat_user_stop(&pad, &odd);
    int stop = ng_btnguard_sample(&ui->bguard, pad, down, odd, nm_plat_millis());
    if (stop) ui->b_wait_release = 1;       /* the same press must not also leave the screen when the operation has stopped */
    return stop;
}

static void hk_busy(void *ctx, int busy)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    ui->state = busy ? NM_S_NET_BUSY : NM_S_NET_IDLE;
    if (busy) ui->prog_valid = 0;
    net_redraw(ui);
}

static void hk_idle(void *ctx)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    net_redraw(ui);
}

static uint32_t hk_millis(void *ctx) { (void)ctx; return nm_plat_millis(); }

static void hk_before_session(void *ctx)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    sd_release(ui);                     /* net_start did it already; b4: netgd-recv's session ARMs by itself */
}

/* The PC asked for force on a protected folder: A released and then held for a second allows it, B or 30 s refuses (design 8.3).
   An A that was down before the question, or a pad that reports it all the time, never approves (ng_holdconfirm_t). */
static int hk_confirm(void *ctx, const char *what, const char *folder)
{
    nm_ui_t *ui = (nm_ui_t *)ctx;
    int saved = ui->state, allow = 0;
    uint32_t t0 = nm_plat_millis();
    snprintf(ui->confirm_what, sizeof ui->confirm_what, "%s", what);
    snprintf(ui->confirm_folder, sizeof ui->confirm_folder, "%s", folder);
    ui->state = NM_S_NET_CONFIRM;
    ui->confirm_since = t0;
    memset(&ui->confirm_a, 0, sizeof ui->confirm_a);
    for (;;) {
        uint32_t ev;
        ui->now = nm_plat_millis();
        ev = read_events(ui, ui->now);
        if (ev & NM_BTN_B) break;
        if (ng_holdconfirm_update(&ui->confirm_a, ui->pad_id, (ui->in.held & NM_BTN_A) != 0, ui->now, 1000)) { allow = 1; break; }
        if (ui->now - t0 >= ui->confirm_max_ms) break;
        net_redraw(ui);
        nm_plat_sleep(16);
    }
    ui->state = saved;
    net_redraw(ui);
    return allow;
}

uint16_t nm_ui_code_from_seed(uint32_t seed)
{
    seed = seed * 1103515245u + 12345u;
    return (uint16_t)((seed >> 8) % 10000u);
}

/* the bring-up steps (nm_net_log) while nm_net_up runs: one row each, shown at once (the call blocks the frames) */
static nm_ui_t *net_log_ui;
static void net_log_line(const char *line)
{
    nm_ui_t *ui = net_log_ui;
    if (!ui) return;
    if (ui->net_log_row > HINT_ROW - 1) {           /* full: scroll the step rows up by one */
        for (int r = 7; r < HINT_ROW - 1; r++) {
            char t[NM_COLS + 1];
            nm_screen_row_text(&ui->scr, r + 1, t);
            nm_screen_row(&ui->scr, r, t, NM_ATTR_DIM);
        }
        nm_screen_row(&ui->scr, HINT_ROW - 1, "", NM_ATTR_DIM);
        ui->net_log_row = HINT_ROW - 1;
    }
    nm_screen_printf(&ui->scr, ui->net_log_row++, 2, NM_ATTR_DIM, "%.50s", line);
    nm_plat_present(&ui->scr);
}

static void net_start(nm_ui_t *ui)
{
    ngtp_hooks_t hk;
    int r;
    const char *why;
    if (nm_plat_dcload()) { set_msg(ui, "Started from dcload: use netgd-recv", 4000); return; }
    if (nm_net_final()) {                                           /* Y does nothing but say why again: never a second start */
        why = nm_net_error();
        set_msg(ui, why[0] ? why : "No network: restart the console", 6000);
        return;
    }
    /* the bring-up can block for up to about 40 s without a link: say so before it starts (R104 finding 1) */
    nm_screen_clear(&ui->scr);
    draw_frame(ui, "", "");
    nm_screen_put(&ui->scr, 3, 2, "Starting network ...", NM_ATTR_NORMAL);
    nm_screen_put(&ui->scr, 5, 2, "(static IP, no DHCP; up to 40 s without a link)", NM_ATTR_DIM);
    nm_plat_set_art(NULL);
    nm_plat_present(&ui->scr);
    ui->net_log_row = 7;
    net_log_ui = ui;
    nm_net_log = net_log_line;
    r = nm_net_up(ui->ip, sizeof ui->ip);
    nm_net_log = NULL;
    net_log_ui = NULL;
    why = nm_net_error();
    if (r == NM_NET_NODEV) { set_msg(ui, why[0] ? why : "BBA not found", 6000); return; }
    if (r == NM_NET_NOLINK) { set_msg(ui, why[0] ? why : NM_NETUP_MSG_FINAL, 6000); return; }
    if (r != 0) { set_msg(ui, why[0] ? why : "No IP address", 6000); return; }
    if (nm_net_listen(NGTP_PORT) != 0) { set_msg(ui, "Cannot listen on the port", 3000); return; }
    nm_net_udp_listen(NGTP_PORT);                                   /* discovery is optional: no message when it fails */
    sd_release(ui);                                                 /* the light mount and a write session never coexist; b4:
                                                                       netgd-recv's session ARMs by itself */
    ui->code = nm_ui_code_from_seed(nm_plat_entropy());
    memset(&hk, 0, sizeof hk);
    hk.ctx = ui; hk.line = hk_line; hk.progress = hk_progress; hk.stop = hk_stop; hk.confirm = hk_confirm;
    hk.busy = hk_busy; hk.idle = hk_idle; hk.millis = hk_millis; hk.before_session = hk_before_session;
    ngtp_srv_init(&ui->srv, &hk, &ui->fw, ui->code);
    ngtp_srv_set_window(&ui->srv, ui->want_bytes, ui->depth);      /* 16 KiB x 1 by default (ngtp_srv.h) */
    ui->nlog = 0;
    ui->prog_valid = 0;
    ui->msg[0] = 0;
    ui->state = NM_S_NET_IDLE;
}

/* After a failed end command: is the write session still open?  1 = open or no answer (the card is not safe to read),
   0 = closed.  The F6 firmwares answer STATUS (E0 08).  NetGD b4 (nm_fw_positional: OGFW / SDW) has no STATUS: E0 08 ends
   in ILLEGAL REQUEST there (b4_ogf.rs: Cmd::Bad), so asking it always gave the FATAL screen.  b4's session is the SD write
   session, whose INFO (E0 13) says whether it is still armed; a b4 without SDW has nothing to ask (and opens no session). */
static int session_still_open(const nm_ui_t *ui)
{
    if (nm_fw_positional(ui->fw.caps)) {
        ng_sdwinfo_t in;
        if (!(ui->fw.caps & FW_CAP_SDW)) return 1;
        return fw_sdw_info(&in) != 0 || (in.flags & FW_SDW_INFO_ARMED);
    } else {
        ng_fwstatus_t st;
        return fw_status(&st) != 0 || (st.flags & FW_ST_SESSION);
    }
}

/* Leave the transfer screen: close the session if it is open, stop the network, read the card again. */
static void net_close(nm_ui_t *ui)
{
    int closed_anyway = 0;
    ng_err_t e = ngtp_srv_end(&ui->srv, 1);
    nm_net_close_client();
    nm_net_stop();
    if (e != NG_OK) {
        /* The end command failed, but the failure may have come after the firmware closed the session (the mode 2 mount of a
           folder, a lost answer): ask it.  Closed = the card is the console's again, so go back to the list; still open or no
           answer = the card is not safe to read (R104 C). */
        if (session_still_open(ui)) {
            snprintf(ui->fatal, sizeof ui->fatal, "Could not close the session: reset the console");
            ui->state = NM_S_FATAL;
            return;
        }
        closed_anyway = 1;
    }
    if (sd_remount(ui) != 0) return;
    ui->msg[0] = 0;
    start_scan(ui);
    if (closed_anyway) set_msg(ui, "The end command failed, but the session is closed", 6000);
}

static void net_frame(nm_ui_t *ui)
{
    int ev;
    if ((ui->events & NM_BTN_B) || stuck_back(ui)) { net_close(ui); return; }
    nm_disc_service(ui->srv.connected);
    ev = ngtp_srv_service(&ui->srv);
    if (ui->srv.code_expired) {
        ui->code = nm_ui_code_from_seed(nm_plat_entropy() + (uint32_t)ui->now);
        ngtp_srv_new_code(&ui->srv, ui->code);
    }
    if (ui->state != NM_S_NET_IDLE && ui->state != NM_S_NET_BUSY) return;
    ui->state = NM_S_NET_IDLE;
    if (ev & NGTP_EV_FINISH) { net_close(ui); return; }
    if ((ev & NGTP_EV_CLOSED) && !(ev & NGTP_EV_FINISH)) set_msg(ui, "connection closed", 4000);
    ui->now = nm_plat_millis();
    /* signed: a request may have finished after this frame's clock was read */
    if (ui->srv.session && (int32_t)(ui->now - ui->srv.last_frame_ms) >= (int32_t)ui->idle_ms) net_close(ui);
}

/* The box art of the game under the cursor: choose, load a piece per frame (design step 11).  Only in the list. */
static void art_frame(nm_ui_t *ui)
{
    const char *want = (ui->sd_mounted && ui->list.count > 0 && ui->cursor < ui->list.count) ? ui->list.items[ui->cursor].folder : NULL;
    nm_art_select(&ui->art, want, ui->now);
    nm_art_step(&ui->art, ui->now);
    if (nm_art_pixels(&ui->art)) ui->art_layout = 1;
}

static void scan_frame(nm_ui_t *ui)
{
    nm_scan_step(&ui->scan);
    if (ui->scan.generation != ui->scan_gen_seen) {
        ui->scan_gen_seen = ui->scan.generation;
        relocate_cursor(ui);
    } else {
        fix_view(ui);
    }
}

/* ---- the Tools menu (X): information, SD / VMU Manager (netgd-mgr), dcload-ip, back (nm_tools.h) ---- */

static int tool_of_item(int item) { return item == NM_TI_NGMGR ? NM_TOOL_NGMGR : item == NM_TI_DCLOAD ? NM_TOOL_DCLOAD : -1; }

/* SD / VMU Manager (netgd-mgr) talks to the firmware: never offered when 52 00 did not say NetGD (the stock-safe gate of boot_work) */
static int tool_blocked(const nm_ui_t *ui, int id) { return ui->tools[id].needs_netgd && ui->tools_from == NM_S_NOFW; }

static void tool_summary(const nm_ui_t *ui, int id, char *out, size_t n)
{
    const nm_tool_t *t = &ui->tools[id];
    int src = nm_tool_choose(t, 0);
    if (tool_blocked(ui, id)) snprintf(out, n, "needs the NetGD firmware");
    else if (src == NM_TSRC_SD && nm_tool_sd_differs(t))       /* row: 19 + 18 + up to 7 digits + 6 <= NM_COLS */
        snprintf(out, n, "SD card (differs) %u bytes", (unsigned)t->sd_size);
    else if (src == NM_TSRC_SD) snprintf(out, n, "SD card   %u bytes", (unsigned)t->sd_size);
    else if (src == NM_TSRC_BUILTIN) snprintf(out, n, "built-in  %u bytes", (unsigned)t->builtin_size);
    else snprintf(out, n, "not available");
}

static void tool_card_text(const nm_tool_t *t, char *out, size_t n)
{
    switch (t->sd) {
    case NM_TSD_NOCARD: snprintf(out, n, "not read (no SD access here)"); break;
    case NM_TSD_ABSENT: snprintf(out, n, "none"); break;
    case NM_TSD_OK: snprintf(out, n, "%u bytes", (unsigned)t->sd_size); break;
    case NM_TSD_SMALL: snprintf(out, n, "%u bytes: too small, ignored", (unsigned)t->sd_size); break;
    case NM_TSD_BIG: snprintf(out, n, "%u bytes: too large, ignored", (unsigned)t->sd_size); break;
    case NM_TSD_ELF: snprintf(out, n, "an ELF file, ignored (needs the .BIN)"); break;
    default: snprintf(out, n, "read error, ignored"); break;
    }
}

static void draw_tools(nm_ui_t *ui)
{
    static const char *const fixed[NM_TI_COUNT] = { "Information", NULL, NULL, "Back" };
    int id = tool_of_item(ui->tools_cursor), y_ok = 0;
    char hint2[NM_COLS + 1];
    nm_screen_clear(&ui->scr);
    if (id >= 0 && !tool_blocked(ui, id))
        y_ok = ui->tools[id].builtin && nm_tool_choose(&ui->tools[id], 0) == NM_TSRC_SD;
    snprintf(hint2, sizeof hint2, "Up/Down:Select%s", y_ok ? "  Y:Start the built-in copy" : "");
    draw_frame(ui, ng_btnguard_stuck(&ui->bguard) ? "A:Choose  START:Back (B is stuck)" : "A:Choose  B:Back", hint2);
    nm_screen_put(&ui->scr, 2, 1, "Tools", NM_ATTR_WARN);
    for (int i = 0; i < NM_TI_COUNT; i++) {
        char line[NM_COLS + 8], right[40];
        int t = tool_of_item(i), attr = i == ui->tools_cursor ? NM_ATTR_INVERT : NM_ATTR_NORMAL;
        if (t >= 0) tool_summary(ui, t, right, sizeof right);
        else if (i == NM_TI_INFO && ui->tools_from != NM_S_LIST) snprintf(right, sizeof right, "needs the SD card list");
        else if (i == NM_TI_INFO) snprintf(right, sizeof right, "firmware, card, hand-off");
        else snprintf(right, sizeof right, "%s", ui->tools_from == NM_S_LIST ? "to the list" : "");
        if (i != ui->tools_cursor && ((t >= 0 && (tool_blocked(ui, t) || nm_tool_choose(&ui->tools[t], 0) == NM_TSRC_NONE)) ||
                                      (i == NM_TI_INFO && ui->tools_from != NM_S_LIST)))
            attr = NM_ATTR_DIM;
        snprintf(line, sizeof line, "%c %-16s %s", i == ui->tools_cursor ? '>' : ' ', t >= 0 ? nm_tool_name(t) : fixed[i], right);
        nm_screen_row(&ui->scr, 4 + i, line, attr);
    }
    if (id >= 0) {
        const nm_tool_t *t = &ui->tools[id];
        char card[48];
        tool_card_text(t, card, sizeof card);
        nm_screen_printf(&ui->scr, 10, 1, NM_ATTR_NORMAL, "SD card   /NETGD/TOOLS/%s", nm_tool_file(id));
        nm_screen_printf(&ui->scr, 11, 1, NM_ATTR_NORMAL, "          %.42s", card);
        if (t->builtin) nm_screen_printf(&ui->scr, 12, 1, NM_ATTR_NORMAL, "Built-in  %u bytes", (unsigned)t->builtin_size);
        else nm_screen_put(&ui->scr, 12, 1, "Built-in  none in this build", NM_ATTR_NORMAL);
        if (tool_blocked(ui, id)) nm_screen_put(&ui->scr, 14, 1, "Not offered: the drive is not NetGD.", NM_ATTR_DIM);
        else if (nm_tool_choose(t, 0) == NM_TSRC_SD)
            nm_screen_put(&ui->scr, 14, 1, nm_tool_sd_differs(t) ? "A starts the SD card's copy (differs in size)."
                                                                 : "A starts the SD card's copy.", NM_ATTR_DIM);
        else if (t->builtin) nm_screen_put(&ui->scr, 14, 1, "A starts the built-in copy.", NM_ATTR_DIM);
        else nm_screen_put(&ui->scr, 14, 1, "Put the .BIN on the card to use it.", NM_ATTR_DIM);
        nm_screen_put(&ui->scr, 15, 1, "The menu stops; reset the console to come back.", NM_ATTR_DIM);
    }
    draw_status(ui, NM_ATTR_NORMAL);
}

static void draw_tool_run(nm_ui_t *ui)
{
    const nm_tool_t *t = &ui->tools[ui->tool_id];
    char file[40];
    snprintf(file, sizeof file, "/NETGD/TOOLS/%s", nm_tool_file(ui->tool_id));
    nm_screen_clear(&ui->scr);
    draw_frame(ui, "", "");
    if (ui->state == NM_S_TOOL_LOAD) {
        if (ui->tool_src == NM_TSRC_SD) {
            nm_screen_printf(&ui->scr, 3, 2, NM_ATTR_NORMAL, "Loading %s from the SD card ...", nm_tool_name(ui->tool_id));
            nm_screen_printf(&ui->scr, 5, 2, NM_ATTR_NORMAL, "%s  %u bytes", file, (unsigned)t->sd_size);
        } else {
            nm_screen_printf(&ui->scr, 3, 2, NM_ATTR_NORMAL, "Preparing %s (built-in copy) ...", nm_tool_name(ui->tool_id));
        }
        return;
    }
    nm_screen_printf(&ui->scr, 3, 2, NM_ATTR_NORMAL, "Starting %s ...", nm_tool_name(ui->tool_id));
    if (ui->tool_src == NM_TSRC_SD) nm_screen_printf(&ui->scr, 5, 2, NM_ATTR_NORMAL, "from the SD card: %s", file);
    else nm_screen_put(&ui->scr, 5, 2, "the copy built into this menu", NM_ATTR_NORMAL);
    nm_screen_printf(&ui->scr, 6, 2, NM_ATTR_NORMAL, "%u bytes  CRC-32 %08X",
                     (unsigned)(ui->tool_src == NM_TSRC_SD ? t->sd_size : t->builtin_size), (unsigned)ui->tool_crc);
    nm_screen_put(&ui->scr, 8, 2, "SD session ended, network stopped.", NM_ATTR_DIM);
}

static void tools_open(nm_ui_t *ui, int from)
{
    ui->tools_from = from;
    for (int id = 0; id < NM_TOOL_COUNT; id++) nm_tools_probe(id, ui->sd_mounted, &ui->tools[id]);
    if (from == NM_S_LIST) ui->tools_cursor = NM_TI_INFO;
    else ui->tools_cursor = tool_blocked(ui, NM_TOOL_NGMGR) ? NM_TI_DCLOAD : NM_TI_NGMGR;
    ui->msg[0] = 0;
    ui->state = NM_S_TOOLS;
}

static void tools_back(nm_ui_t *ui)
{
    ui->msg[0] = 0;
    ui->state = ui->tools_from;
}

static void tool_choose(nm_ui_t *ui, int force_builtin)
{
    int id = tool_of_item(ui->tools_cursor), src;
    char m[NM_COLS + 1];
    if (id < 0) return;
    if (tool_blocked(ui, id)) { set_msg(ui, "SD / VMU Manager needs the NetGD firmware", 4000); return; }
    src = nm_tool_choose(&ui->tools[id], force_builtin);
    if (src == NM_TSRC_NONE) {
        if (force_builtin) snprintf(m, sizeof m, "%s: no built-in copy in this build", nm_tool_name(id));
        else snprintf(m, sizeof m, "%s: not on the SD card, none built in", nm_tool_name(id));
        set_msg(ui, m, 4000);
        return;
    }
    ui->tool_id = id;
    ui->tool_src = src;
    ui->msg[0] = 0;
    ui->state = NM_S_TOOL_LOAD;
}

/* Give back everything the menu holds before arch_exec, in this order: the box art's open file, the FatFs light mount, the
   SD session (b4: DISARM; the firmware then serves the disc and accepts 52 82 again), the network (the listener, the client,
   UDP, dc-tool-ip's console socket, KOS's net_shutdown when the stack is up).  KOS's arch_shutdown (inside arch_exec) then
   stops IRQs, maple, the PVR, video, sound and the timers. */
static void tools_teardown(nm_ui_t *ui)
{
    char *tr = ui->tool_trace;
    size_t n = sizeof ui->tool_trace;
    nm_art_cancel(&ui->art);
    snprintf(tr, n, "art");
    if (ui->sd_mounted) { ngfs_unmount(); ui->sd_mounted = 0; }
    snprintf(tr + strlen(tr), n - strlen(tr), ",unmount");
    nm_sd_end(&ui->sd);
    snprintf(tr + strlen(tr), n - strlen(tr), ",disarm");
    nm_net_shutdown();
    snprintf(tr + strlen(tr), n - strlen(tr), ",net");
}

static void tool_fail(nm_ui_t *ui, const char *why)
{
    char m[NM_COLS + 1];
    if (ui->tool_buf) { nm_plat_tool_free(ui->tool_buf); ui->tool_buf = NULL; }
    if (ui->tool_src == NM_TSRC_SD && ui->tools[ui->tool_id].builtin) snprintf(m, sizeof m, "%.38s (Y: built-in)", why);
    else snprintf(m, sizeof m, "%s", why);
    set_msg(ui, m, 6000);
    ui->state = NM_S_TOOLS;
}

/* NM_S_TOOL_LOAD, second frame: the image into RAM (nothing is given back before it is there), then the teardown */
static void tool_load(nm_ui_t *ui)
{
    const nm_tool_t *t = &ui->tools[ui->tool_id];
    char why[NM_COLS + 1];
    if (ui->tool_src == NM_TSRC_SD) {
        uint32_t cap = nm_tool_exec_size(t->sd_size);
        if (!ui->sd_mounted) { tool_fail(ui, "The SD card is not mounted"); return; }
        ui->tool_buf = nm_plat_tool_alloc(cap);
        if (!ui->tool_buf) { tool_fail(ui, "Not enough memory for the SD copy"); return; }
        if (nm_tool_read_sd(ui->tool_id, t->sd_size, (uint8_t *)ui->tool_buf, cap, why, sizeof why) != 0) { tool_fail(ui, why); return; }
        ui->tool_img = (const uint8_t *)ui->tool_buf;
        ui->tool_size = cap;
        ui->tool_crc = ng_crc32(0, ui->tool_buf, t->sd_size);
    } else {
        ui->tool_img = t->builtin;
        ui->tool_size = nm_tool_exec_size(t->builtin_size);
        ui->tool_crc = ng_crc32(0, t->builtin, t->builtin_size);
    }
    tools_teardown(ui);
    ui->tool_since = ui->now;
    ui->state = NM_S_TOOL_EXEC;
}

/* NM_S_TOOL_EXEC: after the pause, start it.  nm_plat_exec returns only when it refuses the image: the card and the
   network were already given back, so the list comes back through a new light mount (the network stays stopped). */
static void tool_exec_frame(nm_ui_t *ui)
{
    if ((uint32_t)(ui->now - ui->tool_since) < NM_TOOL_EXEC_PAUSE_MS) return;
    nm_plat_exec(ui->tool_img, ui->tool_size);
    if (ui->tool_buf) { nm_plat_tool_free(ui->tool_buf); ui->tool_buf = NULL; }
    ui->tool_img = NULL;
    if (ui->tools_from == NM_S_LIST) {
        if (sd_remount(ui) != 0) return;            /* NOSD, with its reason */
        start_scan(ui);
        if (ui->state != NM_S_LIST) return;         /* the card could not be read again (NOSD): keep that screen */
    }
    ui->state = NM_S_TOOLS;                         /* tools_cursor is untouched: the same row as before */
    for (int id = 0; id < NM_TOOL_COUNT; id++) nm_tools_probe(id, ui->sd_mounted, &ui->tools[id]);
    set_msg(ui, "The console refused to start it (image too large?)", 6000);
}

static void tools_frame(nm_ui_t *ui)
{
    uint32_t ev = ui->events;
    int id = tool_of_item(ui->tools_cursor);
    if ((ev & NM_BTN_B) || stuck_back(ui)) tools_back(ui);
    else if (ev & NM_BTN_A) {
        if (ui->tools_cursor == NM_TI_BACK) tools_back(ui);
        else if (ui->tools_cursor == NM_TI_INFO) {
            if (ui->tools_from != NM_S_LIST) set_msg(ui, "No information without the SD card list", 3000);
            else {
                ui->msg[0] = 0;
                ui->state = NM_S_INFO;
                /* read once per visit: one 20-byte data-in, only from a firmware that announces it */
                ui->stack_ok = (ui->fw.caps & FW_CAP_STACK) && fw_stack(&ui->stack) == 0;
            }
        } else tool_choose(ui, 0);
    } else if (ev & NM_BTN_Y) {
        if (id >= 0) tool_choose(ui, 1);
    } else {
        if ((ev & NM_BTN_UP) && ui->tools_cursor > 0) ui->tools_cursor--;
        if ((ev & NM_BTN_DOWN) && ui->tools_cursor < NM_TI_COUNT - 1) ui->tools_cursor++;
    }
}

void nm_ui_step(nm_ui_t *ui)
{
    ui->now = nm_plat_millis();
    ui->controller = nm_plat_controller();
    ui->events = read_events(ui, ui->now);
    if (ui->b_wait_release) {           /* B stopped an operation: the press that did it must not count as a new B (R104 D) */
        if (ui->in.held & NM_BTN_B) ui->events &= ~(uint32_t)NM_BTN_B;
        else ui->b_wait_release = 0;
    }

    /* b4: the SD session must still be armed before this frame reads the card (scan, box art) */
    if (ui->sd_mounted) {
        char why[96];
        if (nm_sd_keepalive(&ui->sd, ui->now, why, sizeof why) != 0) {
            nm_art_cancel(&ui->art);                                /* no I/O: device 1 no longer answers */
            ngfs_unmount();                                         /* read-only: no flush */
            ui->sd_mounted = 0;
            to_nosd(ui, why);
        }
    }

    switch (ui->state) {
    case NM_S_BOOT:
        if (ui->boot_stage == 0) {
            nm_screen_clear(&ui->scr);
            draw_frame(ui, "", "");
            nm_screen_put(&ui->scr, 3, 2, "Looking for the NetGD firmware ...", NM_ATTR_NORMAL);
            ui->boot_stage = 1;
        } else {
            boot_work(ui);
            if (ui->state == NM_S_BOOT) ui->state = NM_S_NOFW;     /* not reached */
        }
        break;

    case NM_S_LIST:
        /* One transition per frame (R104 B): when several buttons come in the same frame, the first of A, Y, X, START wins and
           the others are dropped, so "X and A together" never shows the info screen and starts the game too.  The cursor
           moves only when no transition was asked for. */
        if (ui->events & NM_BTN_A) begin_launch(ui);
        else if (ui->events & NM_BTN_Y) net_start(ui);
        else if (ui->events & NM_BTN_X) tools_open(ui, NM_S_LIST);    /* the Tools menu; its first row is the info screen */
        else if (ui->events & NM_BTN_START) ui->state = NM_S_CONFIRM_BIOS;
        else {
            if (ui->events & NM_BTN_UP) move_cursor(ui, -1, 0);
            if (ui->events & NM_BTN_DOWN) move_cursor(ui, 1, 0);
            if (ui->events & (NM_BTN_LEFT | NM_BTN_LT)) move_cursor(ui, -LIST_ROWS, 1);
            if (ui->events & (NM_BTN_RIGHT | NM_BTN_RT)) move_cursor(ui, LIST_ROWS, 1);
        }
        if (ui->state == NM_S_LIST || ui->state == NM_S_TOOLS || ui->state == NM_S_CONFIRM_BIOS) scan_frame(ui);
        if (ui->state == NM_S_LIST) art_frame(ui);
        break;

    case NM_S_INFO:
        if ((ui->events & NM_BTN_B) || stuck_back(ui)) ui->state = NM_S_TOOLS;     /* back to the Tools menu (X) */
        else if (ui->events & NM_BTN_A) ui->handoff_mode = ui->handoff_mode == NM_HANDOFF_REBOOT ? NM_HANDOFF_BIOS : NM_HANDOFF_REBOOT;
        scan_frame(ui);
        break;

    case NM_S_LAUNCH:
        launch_frame(ui);
        break;

    case NM_S_DIALOG:
        if (ui->dialog == NM_DLG_NOTREADY && (ui->events & NM_BTN_A)) {
            nm_launch_wait_again(&ui->launch);
            ui->state = NM_S_LAUNCH;
        } else if ((ui->events & (NM_BTN_A | NM_BTN_B)) || stuck_back(ui)) {
            back_to_list(ui);
        }
        break;

    case NM_S_CONFIRM_BIOS:
        if (ui->events & NM_BTN_A) {
            sd_release(ui);
            enter_handoff(ui, "Returning to the BIOS menu ...", NM_HANDOFF_BIOS);
        } else if ((ui->events & NM_BTN_B) || stuck_back(ui)) {
            ui->state = NM_S_LIST;
        }
        if (ui->state == NM_S_CONFIRM_BIOS) scan_frame(ui);
        break;

    case NM_S_HANDOFF:
        if (ui->now - ui->handoff_since >= 100) nm_plat_handoff(ui->handoff_target);
        break;

    case NM_S_NET_IDLE:
        net_frame(ui);
        break;

    case NM_S_NOFW:
    case NM_S_NOSD:
        if (ui->events & NM_BTN_START) { sd_release(ui); nm_plat_handoff(NM_HANDOFF_BIOS); }
        else if (ui->events & NM_BTN_X) tools_open(ui, ui->state);     /* the built-in tools still start (no SD access) */
        break;

    case NM_S_TOOLS:
        tools_frame(ui);
        /* from the list: the scan goes on behind the menu and the info screen, as it does behind the info screen */
        if (ui->tools_from == NM_S_LIST && ui->sd_mounted && (ui->state == NM_S_TOOLS || ui->state == NM_S_INFO)) scan_frame(ui);
        break;

    case NM_S_TOOL_LOAD:
        tool_load(ui);                                              /* the last frame presented "Loading ..." */
        break;

    case NM_S_TOOL_EXEC:
        tool_exec_frame(ui);
        break;

    default:
        break;
    }

    nm_plat_set_art(ui->state == NM_S_LIST ? nm_art_pixels(&ui->art) : NULL);
    draw_state(ui);
    nm_plat_present(&ui->scr);
}
