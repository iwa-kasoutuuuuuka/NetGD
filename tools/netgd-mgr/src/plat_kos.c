/* KOS platform glue: time, console, sockets, dcload /pc/ (off), screen (BIOS font), pad, FatFs clock, the exit to dcload. */
#include <stdio.h>
#include <stdlib.h>
#include <stdarg.h>
#include <string.h>
#include <time.h>
#include <fcntl.h>
#include <unistd.h>
#include <kos.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <poll.h>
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
    }
    return c;
}

int mgr_sock_recv(int fd, void *buf, int n) { return (int)recv(fd, buf, (size_t)n, 0); }
int mgr_sock_send(int fd, const void *buf, int n) { return (int)send(fd, buf, (size_t)n, 0); }
void mgr_sock_close(int fd) { close(fd); }

/* KOS TCP has no SO_RCVTIMEO / SO_SNDTIMEO; its poll() does wake on data, room in the send buffer and a hang-up */
int mgr_sock_wait(int fd, int wr, uint32_t ms)
{
    struct pollfd p;
    p.fd = fd;
    p.events = wr ? POLLWRNORM : POLLRDNORM;
    p.revents = 0;
    return poll(&p, 1, (int)ms) != 0;           /* > 0 ready / hang-up, < 0 error: let recv / send report it */
}

/* ------------------------------------------------------------------ /pc/
   Never used on the KOS build (g_mgr.pc_sources = 0, main_kos.c): KOS networking owns the BBA, and dcload's /pc/
   syscalls (or fs_dclsocket's /pc/ over the KOS stack, untried) would share it.  Refused here as well. */

int mgr_pc_open(const char *pcpath) { (void)pcpath; return -1; }
int32_t mgr_pc_read(int fd, void *buf, uint32_t n) { return (int32_t)read(fd, buf, n); }
int mgr_pc_seek(int fd, uint32_t off) { return lseek(fd, (off_t)off, SEEK_SET) == (off_t)off ? 0 : -1; }
void mgr_pc_close(int fd) { close(fd); }

/* ------------------------------------------------------------------ screen + pad */

#define LINE_H 24
#define COLS 50

void mgr_plat_draw(int row, const char *text)
{
    char buf[COLS + 1];
    int y = 24 + row * LINE_H;
    if (row < 0 || row >= mgr_plat_rows()) return;
    memset(buf, ' ', COLS);
    buf[COLS] = 0;
    memcpy(buf, text, strlen(text) > COLS ? COLS : strlen(text));    /* one draw: the old text is overwritten */
    bfont_draw_str(vram_s + y * 640 + 16, 640, 1, buf);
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
