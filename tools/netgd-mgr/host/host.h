/* Host build: the same route / guard / session code over FatFs on an image file (netgd-recv's test/dev_file.c)
   and the packet-level NetGD model (netgd-recv's test/fwctl_sim.c). */
#ifndef MGR_HOST_H
#define MGR_HOST_H
#include <stdint.h>

extern char host_pc_root[512];
extern int host_quiet;
extern int host_stock;                  /* serve --stock: the drive is a stock GDEMU (fwctl_sim's sim_stock) */
extern char host_screen[20][64];
extern int host_banner;                 /* mgr_plat_banner is up */
extern int host_overflow;               /* texts drawn that are wider than the Dreamcast screen (want 0) */
extern char host_overflow_text[96];     /* the last of them */
extern uint32_t host_buttons;
extern int host_pad_odd;                /* mgr_plat_pad reports an implausible status */
extern uint32_t host_pad_id;            /* mgr_plat_pad's pad id (1); a new value = a pad plugged in */
extern volatile int host_back_reboots;  /* mgr_plat_back_reboot calls ("back" got to the restart) */
extern volatile int host_back_netdowns, host_back_irqoffs;     /* mgr_plat_back_netdown / _irqoff calls */
extern volatile int host_vmu_commit_delay_ms;   /* vmuplat_commit sleeps this long first (a VMU write in progress) */
extern volatile uint32_t host_clock_skew;  /* added to mgr_ms(): the tests step the clock with it */

/* a FAT32 image of `mib` MiB (MBR + one partition at 2048), cluster `cluster` bytes; 0 ok */
int host_mkimage(const char *img, uint32_t mib, uint32_t cluster);
/* copy a host folder tree into the image's root (or `dest`, "0:/..."); 0 ok */
int host_import(const char *img, const char *src, const char *dest);
/* open the image as the card and set up the NetGD b4 model; 0 ok */
int host_open_card(const char *img);
void host_close_card(void);
/* vmu_host.c: a VMU in slot s (0 = a1 .. 7 = d2), formatted or blank; removed */
int host_vmu_insert(int s, int format);
void host_vmu_remove(int s);
void host_vmu_insert_bad(int s);        /* plugged in, but every read fails */
/* plat_host.c (no FatFs headers there: both define DIR): cb for every entry of a host folder; 0 ok */
int host_listdir(const char *dir, void (*cb)(void *ctx, const char *name, int isdir), void *ctx);

#endif
