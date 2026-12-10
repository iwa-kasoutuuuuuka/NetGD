/* The Tools menu's platform functions for the host tests (nm_plat.h): built-in copies made from a pattern, a malloc'ed buffer
   for the card's copy, and an "exec" that prints what would be started and what the menu still held at that moment
   (the light mount, the SD session, the network) and exits.  Only netgd-menu's menu_host links this file. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "nm_plat.h"
#include "nm_tools.h"
#include "plat_host.h"
#include "simdisk.h"
#include "crc32.h"
#include "ff.h"

uint32_t nm_host_builtin_size[NM_TOOL_COUNT];       /* --builtin ngmgr:N / dcload:N (0 = none) */
int nm_host_alloc_fail;                             /* --nomem: nm_plat_tool_alloc fails */
int nm_host_exec_refuse;                            /* --exec-refuse: nm_plat_exec returns -1 */
void (*nm_host_exec_hook)(void);                    /* menu_host prints the UI's side (the teardown trace) */
static uint8_t *builtin[NM_TOOL_COUNT];

/* byte i of the built-in copy of tool id (never an ELF header: the first byte is 0x5A + id) */
uint8_t nm_host_builtin_byte(int id, uint32_t i) { return i == 0 ? (uint8_t)(0x5A + id) : (uint8_t)(i * 7u + 13u * (uint32_t)id); }

const uint8_t *nm_plat_tool_builtin(int id, uint32_t *size)
{
    *size = 0;
    if (id < 0 || id >= NM_TOOL_COUNT || !nm_host_builtin_size[id]) return NULL;
    if (!builtin[id]) {
        /* as tools_embed.S: padded to whole words */
        builtin[id] = calloc(1, nm_tool_exec_size(nm_host_builtin_size[id]));
        for (uint32_t i = 0; i < nm_host_builtin_size[id]; i++) builtin[id][i] = nm_host_builtin_byte(id, i);
    }
    *size = nm_host_builtin_size[id];
    return builtin[id];
}

void *nm_plat_tool_alloc(uint32_t size)
{
    if (nm_host_alloc_fail) return NULL;
    return malloc(size);
}

void nm_plat_tool_free(void *p) { free(p); }

int nm_plat_exec(const void *image, uint32_t size)
{
    char row[NM_COLS + 1];
    DIR d;
    int mounted = f_opendir(&d, "0:/") == FR_OK;
    if (mounted) f_closedir(&d);
    if (nm_host_exec_refuse) {
        printf("EXEC-REFUSED size=%u mounted=%d armed=%d net=%d\n", (unsigned)size, mounted, sim_session, nm_host_net_open());
        fflush(stdout);
        return -1;
    }
    for (int r = 0; r < NM_ROWS; r++) {                 /* what was on the screen when the tool took over */
        nm_screen_row_text(&nm_host_screen, r, row);
        if (row[0]) printf("E%02d|%s\n", r, row);
    }
    if (nm_host_exec_hook) nm_host_exec_hook();
    printf("EXEC size=%u words=%d crc=%08X mounted=%d armed=%d net=%d netshut=%d\n", (unsigned)size, (size & 3) == 0,
           (unsigned)ng_crc32(0, image, size), mounted, sim_session, nm_host_net_open(), nm_host_net_shutdowns);
    fflush(stdout);
    exit(0);                    /* atexit() prints the SIM summary line */
}
