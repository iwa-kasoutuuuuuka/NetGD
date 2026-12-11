/* What differs between the Dreamcast (plat_kos.c) and the host build (host/plat_host.c). */
#ifndef MGR_PLAT_H
#define MGR_PLAT_H
#include <stdint.h>
#include <stddef.h>

uint32_t mgr_ms(void);
void mgr_sleep_ms(uint32_t ms);
void mgr_log(const char *fmt, ...);             /* one console line (dcload console / stdout) */

/* sockets (BSD on KOS, winsock / BSD on the host).  KOS: the sockets are non-blocking and every wait is recv / send
   + a 1 ms sleep (netgd-menu's nm_net way, R178), never KOS poll(): KOS 2.3 poll() holds its list mutex while it
   takes a socket's mutex, and the BBA receive thread (priority 1) holds that socket's mutex while it takes the poll
   mutex (__poll_event_trigger).  The two can deadlock, and then nothing is received any more (ping included). */
int mgr_sock_listen(int port);                  /* -1 on failure */
int mgr_sock_accept(int ls, char *peer, size_t n);  /* -1: nobody yet (KOS: non-blocking) or an error */
#define MGR_SOCK_TIMEOUT (-2)
/* up to n bytes, waiting at most ms: > 0 bytes, 0 the peer closed, -1 an error, MGR_SOCK_TIMEOUT nothing came */
int mgr_sock_recv(int fd, void *buf, int n, uint32_t ms);
/* up to n bytes of buf, waiting at most ms for room: > 0 bytes sent, -1 an error or no room in time */
int mgr_sock_send(int fd, const void *buf, int n, uint32_t ms);
void mgr_sock_close(int fd);

/* dcload's /pc/ (open / read, never stdio: one read = one dcload transfer, netgd-recv R217) */
int mgr_pc_open(const char *pcpath);            /* "/pc/..." -> fd, -1 on failure */
int32_t mgr_pc_read(int fd, void *buf, uint32_t n);
int mgr_pc_seek(int fd, uint32_t off);          /* 0 ok (off <= 0x7FFFFFFF) */
void mgr_pc_close(int fd);

/* screen: a text row (0-based), and the number of rows */
void mgr_plat_draw(int row, const char *text);
int mgr_plat_rows(void);
void mgr_plat_font_init(void);                  /* KOS: the BIOS font to RAM, once, before any other thread */
/* The end-of-session notice (spec 13; HW R219: the one text row went unnoticed): a whole screen nobody can miss.
   big0 / big1: 2 lines in letters 3 times the size (at most 17 characters), small: up to 5 lines of 50 columns (NULL
   = none), jp: also "Dreamcast をリセットしてください" (the BIOS font's kana, twice the size; KOS only).  Drawn again on
   every call (the UI thread, every 250 ms); on = 0 leaves it and clears the screen for the text rows.  While it is
   up the UI draws no text rows; the heartbeat row (MGR_HB_ROW) stays. */
void mgr_plat_banner(int on, const char *big0, const char *big1, const char *const small[5], int jp);

/* the first controller: 0 = no pad, else an id stable for one port/unit; *odd = implausible status */
#define MGR_BTN_A     0x01
#define MGR_BTN_B     0x02
#define MGR_BTN_START 0x04
#define MGR_BTN_X     0x08
#define MGR_BTN_Y     0x10
uint32_t mgr_plat_pad(uint32_t *buttons, int *odd);

/* back to dcload (session end with exit:true); never returns */
void mgr_plat_exit(void);

/* "back" (mgr_back.c), in this order:
   netdown: before `52 82`, so that nothing slow sits inside rstgrace's 8 s: the KOS network and the BBA stopped
            (nm_net_shutdown: sockets, KOS net_shutdown = net thread, BBA RX thread, receiver and its G2 IRQ off).
            The network cannot come back in this program (KOS 2.3: no second net_init).
   irqoff:  right after the GOOD `52 82 n`: interrupts off (no KOS handler may run once the BIOS has the machine) and
            a maple DMA in flight left to finish (no new one: they start from the vblank IRQ).  No lock, no log after it.
   reboot:  KOS arch_menu (as netgd-menu's launch; arch_reboot if that returns).  KOS: never returns.
   Host: each counts its call and returns. */
void mgr_plat_back_netdown(void);
void mgr_plat_back_irqoff(void);
void mgr_plat_back_reboot(void);

#endif
