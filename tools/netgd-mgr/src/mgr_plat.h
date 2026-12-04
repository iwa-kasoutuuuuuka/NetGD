/* What differs between the Dreamcast (plat_kos.c) and the host build (host/plat_host.c). */
#ifndef MGR_PLAT_H
#define MGR_PLAT_H
#include <stdint.h>
#include <stddef.h>

uint32_t mgr_ms(void);
void mgr_sleep_ms(uint32_t ms);
void mgr_log(const char *fmt, ...);             /* one console line (dcload console / stdout) */

/* sockets (BSD on KOS, winsock / BSD on the host) */
int mgr_sock_listen(int port);                  /* -1 on failure */
int mgr_sock_accept(int ls, char *peer, size_t n);
int mgr_sock_recv(int fd, void *buf, int n);    /* <= 0: closed / error */
int mgr_sock_send(int fd, const void *buf, int n);
void mgr_sock_close(int fd);
/* wait until fd can be read (wr = 0) or written (wr = 1): 1 ready (or closed / error: the recv / send tells),
   0 after ms without it */
int mgr_sock_wait(int fd, int wr, uint32_t ms);

/* dcload's /pc/ (open / read, never stdio: one read = one dcload transfer, netgd-recv R217) */
int mgr_pc_open(const char *pcpath);            /* "/pc/..." -> fd, -1 on failure */
int32_t mgr_pc_read(int fd, void *buf, uint32_t n);
int mgr_pc_seek(int fd, uint32_t off);          /* 0 ok (off <= 0x7FFFFFFF) */
void mgr_pc_close(int fd);

/* screen: a text row (0-based), and the number of rows */
void mgr_plat_draw(int row, const char *text);
int mgr_plat_rows(void);

/* the first controller: 0 = no pad, else an id stable for one port/unit; *odd = implausible status */
#define MGR_BTN_A     0x01
#define MGR_BTN_B     0x02
#define MGR_BTN_START 0x04
#define MGR_BTN_X     0x08
uint32_t mgr_plat_pad(uint32_t *buttons, int *odd);

/* back to dcload (session end with exit:true); never returns */
void mgr_plat_exit(void);

#endif
