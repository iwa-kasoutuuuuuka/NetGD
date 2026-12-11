/* KOS platform glue: time, console, sockets, dcload /pc/ (off), screen (BIOS font, cached), pad, FatFs clock, the exit to
   dcload. */
#include <stdio.h>
#include <stdlib.h>
#include <stdarg.h>
#include <string.h>
#include <time.h>
#include <fcntl.h>
#include <unistd.h>
#include <errno.h>
#include <kos.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <dc/video.h>
#include <dc/biosfont.h>
#include <dc/maple.h>
#include <dc/maple/controller.h>
#include "mgr_plat.h"
#include "ng_btnguard.h"
#include "nm_net.h"                     /* ../netgd-menu: NM_NET_RCVBUF_DEFAULT, nm_net_shutdown */
#include "ff.h"

uint32_t mgr_ms(void) { return (uint32_t)timer_ms_gettime64(); }
void mgr_sleep_ms(uint32_t ms) { thd_sleep((int)ms); }

void mgr_log(const char *fmt, ...)
{
    char line[200];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(line, sizeof line, fmt, ap);
    va_end(ap);
    printf("%s\n", line);                       /* one dcload console call per line */
    fflush(stdout);
}

/* ------------------------------------------------------------------ sockets */

static void set_nonblock(int fd)
{
    int fl = fcntl(fd, F_GETFL, 0);
    if (fl >= 0) fcntl(fd, F_SETFL, fl | O_NONBLOCK);
}

int mgr_sock_listen(int port)
{
    struct sockaddr_in a;
    int s = socket(PF_INET, SOCK_STREAM, 0);
    uint32_t rb = NM_NET_RCVBUF_DEFAULT;
    if (s < 0) return -1;
    /* BEFORE bind/listen: the accepted sockets inherit it; set later the window stays at the KOS default 8 KiB and a
       16 KiB piece does not fit (netgd-menu R175/R178).  KOS 2.3 never frees a listener's receive buffer, so the
       listener is made once (mgr_http_run) and never closed. */
    if (setsockopt(s, SOL_SOCKET, SO_RCVBUF, &rb, sizeof rb) != 0) mgr_log("netgd-mgr: SO_RCVBUF %u refused", (unsigned)rb);
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons((uint16_t)port);
    a.sin_addr.s_addr = htonl(INADDR_ANY);
    if (bind(s, (struct sockaddr *)&a, sizeof a) < 0 || listen(s, 4) < 0) { close(s); return -1; }
    set_nonblock(s);                            /* the accept loop sleeps between looks (mgr_http_run) */
    return s;
}

int mgr_sock_accept(int ls, char *peer, size_t n)
{
    struct sockaddr_in p;
    socklen_t pl = sizeof p;
    int c = accept(ls, (struct sockaddr *)&p, &pl);
    if (c >= 0) {
        const uint8_t *b = (const uint8_t *)&p.sin_addr.s_addr;
        snprintf(peer, n, "%d.%d.%d.%d", b[0], b[1], b[2], b[3]);
        set_nonblock(c);
    }
    return c;
}

/* KOS TCP has no SO_RCVTIMEO / SO_SNDTIMEO, and its poll() can deadlock the receive thread (mgr_plat.h): non-blocking
   calls and a 1 ms sleep, as netgd-menu's nm_net_recv_all (about 2 MB/s on hardware, R178) */
int mgr_sock_recv(int fd, void *buf, int n, uint32_t ms)
{
    uint32_t t0 = mgr_ms();
    for (;;) {
        int r = (int)recv(fd, buf, (size_t)n, 0);
        if (r >= 0) return r;
        if (errno != EAGAIN && errno != EWOULDBLOCK) return -1;
        if (mgr_ms() - t0 >= ms) return MGR_SOCK_TIMEOUT;
        thd_sleep(1);
    }
}

int mgr_sock_send(int fd, const void *buf, int n, uint32_t ms)
{
    uint32_t t0 = mgr_ms();
    for (;;) {
        int r = (int)send(fd, buf, (size_t)n, 0);
        if (r > 0) return r;
        if (r == 0 || (errno != EAGAIN && errno != EWOULDBLOCK)) return -1;
        if (mgr_ms() - t0 >= ms) return -1;     /* the PC does not read */
        thd_sleep(1);
    }
}

void mgr_sock_close(int fd) { close(fd); }

/* ------------------------------------------------------------------ /pc/
   Never used on the KOS build (g_mgr.pc_sources = 0, main_kos.c): KOS networking owns the BBA, and dcload's /pc/
   syscalls (or fs_dclsocket's /pc/ over the KOS stack, untried) would share it.  Refused here as well. */

int mgr_pc_open(const char *pcpath) { (void)pcpath; return -1; }
int32_t mgr_pc_read(int fd, void *buf, uint32_t n) { return (int32_t)read(fd, buf, n); }
int mgr_pc_seek(int fd, uint32_t off) { return lseek(fd, (off_t)off, SEEK_SET) == (off_t)off ? 0 : -1; }
void mgr_pc_close(int fd) { close(fd); }

/* ------------------------------------------------------------------ screen + pad
   The BIOS font lives in the boot ROM, on the G1 bus with the drive's ATA registers (NetGD).  Drawing straight from
   it (bfont_draw_str) read the ROM from the screen thread in the middle of the handlers' PIO transfers and the
   firmware commands; and e9eaaac8 found that the bus-protection read-through must not be interleaved with ROM reads.
   So ASCII 32..126 is copied to RAM once (mgr_plat_font_init, main thread, before any other thread) and every draw
   uses the copy: after start-up only fw_bus_enable reads the ROM. */

#define LINE_H 24
#define COLS 50
#define GLYPH_BYTES (BFONT_THIN_WIDTH * BFONT_HEIGHT / 8)       /* 36: 12 x 24, 1 bit per pixel */

extern int lock_bfont(void);            /* KOS biosfont.c (the BIOS font lock syscall) */
extern int unlock_bfont(void);

static uint8_t s_glyph[95][GLYPH_BYTES];
static int s_font_ok;

/* "Dreamcast をリセットしてください" for the end-of-session notice: the JIS codes of the full-width glyphs (24 x 24,
   3 bytes a row), copied with the ASCII ones */
#define WIDE_BYTES (BFONT_WIDE_WIDTH * BFONT_HEIGHT / 8)        /* 72 */
static const uint16_t s_jp_jis[] = { 0x2472,                                            /* を */
                                     0x256A, 0x253B, 0x2543, 0x2548,                    /* リセット */
                                     0x2437, 0x2446, 0x242F, 0x2440, 0x2435, 0x2424 };  /* してください */
#define JP_N (sizeof s_jp_jis / sizeof s_jp_jis[0])
static uint8_t s_jp[JP_N][WIDE_BYTES];
static int s_jp_ok;

void mgr_plat_font_init(void)
{
    if (s_font_ok) return;
    lock_bfont();
    for (int c = 32; c < 127; c++) memcpy(s_glyph[c - 32], bfont_find_char((uint32_t)c), GLYPH_BYTES);
    bfont_set_encoding(BFONT_CODE_EUC);         /* EUC -> JIS is "& ~0x8080": a JIS code goes through as it is */
    s_jp_ok = 1;
    for (unsigned i = 0; i < JP_N; i++) {
        const uint8_t *g = bfont_find_char_jp(s_jp_jis[i]);
        if (g) memcpy(s_jp[i], g, WIDE_BYTES);
        else s_jp_ok = 0;
    }
    bfont_set_encoding(BFONT_CODE_ISO8859_1);
    unlock_bfont();
    s_font_ok = 1;
}

static void row12(uint16_t *d, uint32_t bits)
{
    for (int x = 0; x < BFONT_THIN_WIDTH; x++) d[x] = (bits & (0x800u >> x)) ? 0xFFFF : 0x0000;
}

static void draw_glyph(uint16_t *dst, int c)
{
    const uint8_t *g;
    if (c < 32 || c > 126) c = '?';
    g = s_glyph[c - 32];
    /* bfont_draw_ex's layout: 3 bytes hold 2 rows of 12 bits */
    for (int y = 0; y < BFONT_HEIGHT; y += 2, g += 3) {
        row12(dst + y * 640, ((uint32_t)g[0] << 4) | (g[1] >> 4));
        row12(dst + (y + 1) * 640, (((uint32_t)g[1] & 0x0F) << 8) | g[2]);
    }
}

void mgr_plat_draw(int row, const char *text)
{
    size_t l = strlen(text);
    uint16_t *base;
    if (row < 0 || row >= mgr_plat_rows() || !s_font_ok) return;
    base = vram_s + (24 + row * LINE_H) * 640 + 16;
    for (int i = 0; i < COLS; i++) draw_glyph(base + i * BFONT_THIN_WIDTH, i < (int)l ? (unsigned char)text[i] : ' ');
}

int mgr_plat_rows(void) { return 18; }

/* ------------------------------------------------------------------ the end-of-session notice */

#define BANNER_BG 0xA000                /* dark red */
#define BANNER_FG 0xFFFF
#define BANNER_HI 0xFFE0                /* yellow */

static int s_banner;

static void fill(uint16_t c)
{
    for (int i = 0; i < 640 * 480; i++) vram_s[i] = c;
}

/* one glyph, w x 24 bits (w = 12 thin, 24 wide), each pixel scale x scale, opaque */
static void big_glyph(int x0, int y0, const uint8_t *g, int w, int scale, uint16_t fg, uint16_t bg)
{
    for (int y = 0; y < BFONT_HEIGHT; y++) {
        uint32_t bits;
        if (w == 24) bits = (uint32_t)g[y * 3] << 16 | (uint32_t)g[y * 3 + 1] << 8 | g[y * 3 + 2];
        else {
            const uint8_t *r = g + (y >> 1) * 3;
            bits = (y & 1) ? (((uint32_t)r[1] & 0x0F) << 8 | r[2]) : ((uint32_t)r[0] << 4 | r[1] >> 4);
        }
        for (int sy = 0; sy < scale; sy++) {
            int py = y0 + y * scale + sy;
            uint16_t *d;
            if (py < 0 || py >= 480) continue;
            d = vram_s + py * 640;
            for (int x = 0; x < w; x++) {
                uint16_t c = (bits & (1u << (w - 1 - x))) ? fg : bg;
                for (int sx = 0; sx < scale; sx++) {
                    int px = x0 + x * scale + sx;
                    if (px >= 0 && px < 640) d[px] = c;
                }
            }
        }
    }
}

/* an ASCII line, centred; returns the x after it */
static int big_text(int y, const char *t, int scale, uint16_t fg, int extra_w)
{
    int n = (int)strlen(t), w = n * BFONT_THIN_WIDTH * scale + extra_w, x = (640 - w) / 2;
    if (x < 0) x = 0;
    for (int i = 0; i < n; i++, x += BFONT_THIN_WIDTH * scale) {
        int c = (unsigned char)t[i];
        if (c < 32 || c > 126) c = '?';
        big_glyph(x, y, s_glyph[c - 32], BFONT_THIN_WIDTH, scale, fg, BANNER_BG);
    }
    return x;
}

void mgr_plat_banner(int on, const char *big0, const char *big1, const char *const small[5], int jp)
{
    /* y: big 24..96, 104..176; Japanese 196..244, 252..300; small 312, 336, 360 and, below the heartbeat row
       (MGR_HB_ROW = 15: 384..408), 420, 444 */
    static const int small_y[5] = { 312, 336, 360, 420, 444 };
    if (!s_font_ok) return;
    if (!on) {
        if (s_banner) fill(0);
        s_banner = 0;
        return;
    }
    if (!s_banner) fill(BANNER_BG);
    s_banner = 1;
    if (big0) big_text(24, big0, 3, BANNER_HI, 0);
    if (big1) big_text(104, big1, 3, BANNER_HI, 0);
    if (jp && s_jp_ok) {
        /* "Dreamcast を" / "リセットしてください", twice the size */
        int x = big_text(196, "Dreamcast ", 2, BANNER_FG, BFONT_WIDE_WIDTH * 2);
        big_glyph(x, 196, s_jp[0], BFONT_WIDE_WIDTH, 2, BANNER_FG, BANNER_BG);
        x = (640 - (int)(JP_N - 1) * BFONT_WIDE_WIDTH * 2) / 2;
        for (unsigned i = 1; i < JP_N; i++, x += BFONT_WIDE_WIDTH * 2)
            big_glyph(x, 252, s_jp[i], BFONT_WIDE_WIDTH, 2, BANNER_FG, BANNER_BG);
    }
    for (int i = 0; i < 5; i++) {
        char l[COLS + 1];
        snprintf(l, sizeof l, "%-50.50s", small && small[i] ? small[i] : "");
        big_text(small_y[i], l, 1, BANNER_FG, 0);
    }
}

uint32_t mgr_plat_pad(uint32_t *buttons, int *odd)
{
    maple_device_t *cont = maple_enum_type(0, MAPLE_FUNC_CONTROLLER);
    cont_state_t *st = cont ? (cont_state_t *)maple_dev_status(cont) : NULL;
    *buttons = 0;
    *odd = 0;
    if (!st) return 0;
    *odd = ng_pad_implausible(st->buttons, CONT_DPAD_UP, CONT_DPAD_DOWN, CONT_DPAD_LEFT, CONT_DPAD_RIGHT,
                              CONT_A | CONT_B | CONT_X | CONT_Y | CONT_START);
    if (st->buttons & CONT_A) *buttons |= MGR_BTN_A;
    if (st->buttons & CONT_B) *buttons |= MGR_BTN_B;
    if (st->buttons & CONT_START) *buttons |= MGR_BTN_START;
    if (st->buttons & CONT_X) *buttons |= MGR_BTN_X;
    if (st->buttons & CONT_Y) *buttons |= MGR_BTN_Y;
    return (uint32_t)cont->port * MAPLE_UNIT_COUNT + (uint32_t)cont->unit + 1u;
}

/* back to dc-tool-ip: the response has been sent; give it a moment on the wire, then nm_net_shutdown sends dcload's
   DC00 (fs_dclsocket, started only for this) and stops the KOS network, as netgd-t2 does */
void mgr_plat_exit(void)
{
    thd_sleep(300);
    nm_net_shutdown();
    exit(0);
}

/* "back" (mgr_back.c), right after the GOOD `52 82 n`: the same hand-off as netgd-menu's launch (nm_plat_handoff with its
   default NM_HANDOFF_BIOS, HW R245 M1: the game chosen in netgd-menu started).  Under GDmenu's boot the BIOS menu call
   ends in a Dreamcast reset (R242); rstgrace keeps that first DC_RSTn from going to reset_goto, and the BIOS boots the
   disc mounted now.  No delay before it: rstgrace's window is 8 s from the GOOD. */
void mgr_plat_back_reboot(void)
{
    arch_menu();
    arch_reboot();                              /* not reached */
}

/* Before `52 82`: the network as netgd-menu's tool teardown and mgr_plat_exit give it back (nm_net_shutdown: client,
   listener, fs_dclsocket if up, then KOS net_shutdown - kernel/net/net_core.c: net_thd_kill, the TCP/UDP/socket layers,
   then per netif if_stop + if_shutdown = broadband_adapter.c bba_if_stop (the RX thread joined) and bba_hw_shutdown
   (RT_RXCONFIG = 0: the receiver off, the ASIC_EVT_EXP_PCI G2 interrupt disabled and its handler removed)).  The HTTP
   handlers have ended their connections already (mgr_http_quiesce): none is inside a socket call meanwhile.
   When the bring-up failed (main_kos.c's no-network loop) nm_net_shutdown does not call net_shutdown (net_kos.c: only
   when up), and that is right: the only failure after the BBA was touched is net_init's -1, and KOS's net_dev_init
   (kernel/net/net_core.c) then calls if_shutdown itself = bba_hw_shutdown (receiver off, the G2 interrupt disabled and
   its handler removed) and returns before net_thd_init and the socket layers.  Left over is bba_if_start's RX thread
   blocked on its semaphore (if_stop is not called for a netif that never ran), with nothing to wake it; interrupts go
   off before arch_menu anyway (mgr_plat_back_irqoff).  No BBA / no address / no net_init: nothing was started.
   main_kos.c's loop runs only once the bring-up is final (net_init returned): never under a running net_init. */
void mgr_plat_back_netdown(void)
{
    nm_net_shutdown();
}

/* Right after the GOOD `52 82`, right before arch_menu.  KOS 9ba0350f arch_menu (kernel/arch/dreamcast/kernel/init.c)
   is only syscall_system_bios_menu (hardware/syscalls.c: a jump through the BIOS system vector at 0x8C0000E0) - no
   irq_disable, no arch_shutdown - so KOS's timer, vblank (maple) and other interrupts could still be taken on KOS's VBR
   while the BIOS (or GDmenu's hook, R242) takes the machine over.  arch_reboot does irq_disable first for the same
   reason; arch_abort and arch_shutdown (arch_auto_shutdown) as well.  Only the interrupts go off here, nothing is shut
   down (the BIOS path is the one netgd-menu uses, R245 M1).  A maple DMA already started (maple_dma_in_progress,
   hardware/maple/maple_utils.c) is left to finish: no new one starts without the vblank interrupt, and stopping one in
   the middle (maple_dma_stop) is what arch_abort does in a panic, not needed here.  The wait is bounded. */
void mgr_plat_back_irqoff(void)
{
    irq_disable();
    for (int i = 0; i < 2000000 && maple_dma_in_progress(); i++) {}
}

/* FatFs clock (FF_FS_NORTC = 0) */
DWORD get_fattime(void)
{
    time_t t = time(NULL);
    struct tm *tm = localtime(&t);
    if (!tm || tm->tm_year < 80) return ((DWORD)(2025 - 1980) << 25) | (1u << 21) | (1u << 16);
    return ((DWORD)(tm->tm_year - 80) << 25) | ((DWORD)(tm->tm_mon + 1) << 21) | ((DWORD)tm->tm_mday << 16) |
           ((DWORD)tm->tm_hour << 11) | ((DWORD)tm->tm_min << 5) | ((DWORD)tm->tm_sec >> 1);
}
