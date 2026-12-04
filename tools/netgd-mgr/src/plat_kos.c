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

void mgr_plat_font_init(void)
{
    if (s_font_ok) return;
    lock_bfont();
    for (int c = 32; c < 127; c++) memcpy(s_glyph[c - 32], bfont_find_char((uint32_t)c), GLYPH_BYTES);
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

/* FatFs clock (FF_FS_NORTC = 0) */
DWORD get_fattime(void)
{
    time_t t = time(NULL);
    struct tm *tm = localtime(&t);
    if (!tm || tm->tm_year < 80) return ((DWORD)(2025 - 1980) << 25) | (1u << 21) | (1u << 16);
    return ((DWORD)(tm->tm_year - 80) << 25) | ((DWORD)(tm->tm_mon + 1) << 21) | ((DWORD)tm->tm_mday << 16) |
           ((DWORD)tm->tm_hour << 11) | ((DWORD)tm->tm_min << 5) | ((DWORD)tm->tm_sec >> 1);
}
