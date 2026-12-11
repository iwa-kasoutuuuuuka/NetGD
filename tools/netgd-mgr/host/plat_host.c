/* Host platform glue (Windows / POSIX): time, console, sockets, /pc/ mapped to a folder, a scripted screen. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdarg.h>
#include <fcntl.h>
#include <time.h>
#include <dirent.h>
#include <sys/stat.h>
#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <io.h>
#else
#include <unistd.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <sys/time.h>
#include <sys/select.h>
#endif
#include "mgr_plat.h"
#include "mgr_thread.h"
#include "host.h"

#ifndef O_BINARY
#define O_BINARY 0
#endif

char host_pc_root[512] = ".";
int host_quiet;
int host_stock;
char host_screen[20][64];

/* the tests move the clock: it can start anywhere (a wrap of the 32 bits included) and step both ways */
volatile uint32_t host_clock_skew;
static uint32_t host_ms_raw(void);
uint32_t mgr_ms(void) { return host_ms_raw() + host_clock_skew; }

static uint32_t host_ms_raw(void)
{
#ifdef _WIN32
    return (uint32_t)GetTickCount64();
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint32_t)(ts.tv_sec * 1000u + ts.tv_nsec / 1000000u);
#endif
}

void mgr_sleep_ms(uint32_t ms)
{
#ifdef _WIN32
    Sleep(ms);
#else
    usleep(ms * 1000u);
#endif
}

void mgr_log(const char *fmt, ...)
{
    va_list ap;
    if (host_quiet) return;
    va_start(ap, fmt);
    vprintf(fmt, ap);
    va_end(ap);
    printf("\n");
    fflush(stdout);
}

/* ------------------------------------------------------------------ sockets */

int mgr_sock_listen(int port)
{
    struct sockaddr_in a;
    int s, one = 1;
#ifdef _WIN32
    static int wsa;
    if (!wsa) { WSADATA w; WSAStartup(0x202, &w); wsa = 1; }
#endif
    s = (int)socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0) return -1;
#ifndef _WIN32
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, (const char *)&one, sizeof one);
#else
    (void)one;
#endif
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons((unsigned short)port);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(s, (struct sockaddr *)&a, sizeof a) < 0 || listen(s, 8) < 0) { mgr_sock_close(s); return -1; }
    return s;
}

int mgr_sock_accept(int ls, char *peer, size_t n)
{
    struct sockaddr_in p;
#ifdef _WIN32
    int pl = sizeof p;
#else
    socklen_t pl = sizeof p;
#endif
    int c = (int)accept(ls, (struct sockaddr *)&p, &pl);
    if (c >= 0) snprintf(peer, n, "%s", inet_ntoa(p.sin_addr));
    return c;
}

/* 1 ready (or closed / an error: the recv / send tells), 0 after ms without it */
static int sock_wait(int fd, int wr, uint32_t ms)
{
    fd_set s;
    struct timeval tv;
    FD_ZERO(&s);
    FD_SET((unsigned)fd, &s);
    tv.tv_sec = (long)(ms / 1000u);
    tv.tv_usec = (long)(ms % 1000u) * 1000;
    return select(fd + 1, wr ? NULL : &s, wr ? &s : NULL, NULL, &tv) != 0;
}

int mgr_sock_recv(int fd, void *buf, int n, uint32_t ms)
{
    int r;
    if (!sock_wait(fd, 0, ms)) return MGR_SOCK_TIMEOUT;
    r = (int)recv(fd, (char *)buf, n, 0);
    return r < 0 ? -1 : r;
}

int mgr_sock_send(int fd, const void *buf, int n, uint32_t ms)
{
    int r;
    if (!sock_wait(fd, 1, ms)) return -1;       /* a client that does not read */
    r = (int)send(fd, (const char *)buf, n, 0);
    return r <= 0 ? -1 : r;
}

void mgr_sock_close(int fd)
{
#ifdef _WIN32
    shutdown(fd, SD_SEND);
    closesocket(fd);
#else
    shutdown(fd, SHUT_WR);
    close(fd);
#endif
}

/* ------------------------------------------------------------------ /pc/ */

int mgr_pc_open(const char *pcpath)
{
    char p[1024];
    if (strncmp(pcpath, "/pc/", 4)) return -1;
    snprintf(p, sizeof p, "%s/%s", host_pc_root, pcpath + 4);
    return open(p, O_RDONLY | O_BINARY);
}

int32_t mgr_pc_read(int fd, void *buf, uint32_t n) { return (int32_t)read(fd, buf, n); }
int mgr_pc_seek(int fd, uint32_t off) { return lseek(fd, (long)off, SEEK_SET) == (long)off ? 0 : -1; }
void mgr_pc_close(int fd) { close(fd); }

/* ------------------------------------------------------------------ screen / pad (scripted) */

/* rows longer than the Dreamcast screen shows (50 columns; 17 big letters): the tests want none */
int host_overflow;
char host_overflow_text[96];
static void width_check(const char *text, size_t max)
{
    if (!text || strlen(text) <= max) return;
    host_overflow++;
    snprintf(host_overflow_text, sizeof host_overflow_text, "%s", text);
}

void mgr_plat_draw(int row, const char *text)
{
    width_check(text, 50);
    if (row < 0 || row >= 20) return;
    snprintf(host_screen[row], sizeof host_screen[row], "%s", text);
}

int mgr_plat_rows(void) { return 20; }

/* the end-of-session notice: "BIG:" rows 0 and 1, the small lines in rows 2..6, the rest cleared; host_banner = on */
int host_banner;
void mgr_plat_banner(int on, const char *big0, const char *big1, const char *const small[5], int jp)
{
    (void)jp;
    host_banner = on;
    if (!on) return;
    width_check(big0, 17);
    width_check(big1, 17);
    for (int i = 0; i < 5; i++) width_check(small ? small[i] : NULL, 50);
    for (int i = 0; i < 20; i++) host_screen[i][0] = 0;
    snprintf(host_screen[0], sizeof host_screen[0], "BIG: %s", big0 ? big0 : "");
    snprintf(host_screen[1], sizeof host_screen[1], "BIG: %s", big1 ? big1 : "");
    for (int i = 0; i < 5; i++) snprintf(host_screen[2 + i], sizeof host_screen[2 + i], "%s", small && small[i] ? small[i] : "");
}

uint32_t host_buttons;
int host_pad_odd;                       /* the next statuses are implausible (ng_pad_implausible) */
uint32_t host_pad_id = 1;               /* another value: another pad was plugged in */
uint32_t mgr_plat_pad(uint32_t *buttons, int *odd)
{
    *buttons = host_buttons;
    *odd = host_pad_odd;
    return host_pad_id;
}

void mgr_plat_exit(void) { exit(0); }

/* "back": the Dreamcast would restart here; the host counts it and goes on (the Manager stays "leaving") */
volatile int host_back_reboots, host_back_netdowns, host_back_irqoffs;
void mgr_http_release(void);            /* mgr.h (not included here) */
/* host: the test routes must still answer afterwards, so the HTTP hold ends here (the API answers 503 leaving) */
void mgr_plat_back_netdown(void) { host_back_netdowns++; mgr_http_release(); }
void mgr_plat_back_irqoff(void) { host_back_irqoffs++; }
void mgr_plat_back_reboot(void) { host_back_reboots++; }

int host_listdir(const char *dir, void (*cb)(void *ctx, const char *name, int isdir), void *ctx)
{
    DIR *d = opendir(dir);
    struct dirent *e;
    if (!d) return -1;
    while ((e = readdir(d)) != NULL) {
        char p[1024];
        struct stat st;
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        snprintf(p, sizeof p, "%s/%s", dir, e->d_name);
        if (stat(p, &st)) { closedir(d); return -1; }
        cb(ctx, e->d_name, S_ISDIR(st.st_mode));
    }
    closedir(d);
    return 0;
}
