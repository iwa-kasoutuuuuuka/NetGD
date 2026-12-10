#include <stdio.h>
#include <string.h>
#include "nm_tools.h"
#include "nm_plat.h"
#include "ff.h"

static const char *const names[NM_TOOL_COUNT] = { "SD / VMU Manager", "dcload-ip" };    /* NM_TOOL_NGMGR is netgd-mgr */
static const char *const files[NM_TOOL_COUNT] = { "NGMGR.BIN", "DCLOAD.BIN" };

const char *nm_tool_name(int id) { return id >= 0 && id < NM_TOOL_COUNT ? names[id] : "?"; }
const char *nm_tool_file(int id) { return id >= 0 && id < NM_TOOL_COUNT ? files[id] : "?"; }

void nm_tool_path(int id, char *out, size_t n) { snprintf(out, n, "0:/NETGD/TOOLS/%s", nm_tool_file(id)); }

int nm_tool_size_check(uint32_t size)
{
    if (size < NM_TOOL_MIN) return NM_TSD_SMALL;
    if (size > NM_TOOL_MAX) return NM_TSD_BIG;
    return 0;
}

static int is_elf(const uint8_t *b) { return b[0] == 0x7F && b[1] == 'E' && b[2] == 'L' && b[3] == 'F'; }

void nm_tools_probe(int id, int card, nm_tool_t *t)
{
    char path[48];
    FILINFO fi;
    FRESULT r;
    memset(t, 0, sizeof *t);
    t->builtin = nm_plat_tool_builtin(id, &t->builtin_size);
    if (!t->builtin || t->builtin_size == 0) { t->builtin = NULL; t->builtin_size = 0; }
    t->needs_netgd = id == NM_TOOL_NGMGR;
    if (!card) { t->sd = NM_TSD_NOCARD; return; }
    nm_tool_path(id, path, sizeof path);
    r = f_stat(path, &fi);
    if (r == FR_NO_FILE || r == FR_NO_PATH || r == FR_INVALID_NAME) { t->sd = NM_TSD_ABSENT; return; }
    if (r != FR_OK) { t->sd = NM_TSD_IOERR; return; }
    if (fi.fattrib & AM_DIR) { t->sd = NM_TSD_ABSENT; return; }
    t->sd_size = (uint32_t)fi.fsize;            /* FSIZE_t is 32 bits here (no exFAT) */
    if ((t->sd = nm_tool_size_check(t->sd_size)) != 0) return;
    {
        FIL f;
        uint8_t head[4];
        UINT br = 0;
        if (f_open(&f, path, FA_READ) != FR_OK) { t->sd = NM_TSD_IOERR; return; }
        r = f_read(&f, head, sizeof head, &br);
        f_close(&f);
        if (r != FR_OK || br != sizeof head) { t->sd = NM_TSD_IOERR; return; }
        t->sd = is_elf(head) ? NM_TSD_ELF : NM_TSD_OK;
    }
}

int nm_tool_choose(const nm_tool_t *t, int force_builtin)
{
    if (!force_builtin && t->sd == NM_TSD_OK) return NM_TSRC_SD;
    if (t->builtin) return NM_TSRC_BUILTIN;
    return NM_TSRC_NONE;
}

int nm_tool_read_sd(int id, uint32_t size, uint8_t *buf, uint32_t cap, char *why, size_t whyn)
{
    char path[48];
    FIL f;
    uint32_t got = 0;
    if (nm_tool_size_check(size) != 0 || cap < nm_tool_exec_size(size)) { snprintf(why, whyn, "%s: bad size", nm_tool_file(id)); return -1; }
    nm_tool_path(id, path, sizeof path);
    if (f_open(&f, path, FA_READ) != FR_OK) { snprintf(why, whyn, "%s: cannot open it", nm_tool_file(id)); return -1; }
    if (f_size(&f) != size) {
        f_close(&f);
        snprintf(why, whyn, "%s changed on the card", nm_tool_file(id));
        return -1;
    }
    while (got < size) {
        UINT br = 0, want = size - got > 32768u ? 32768u : (UINT)(size - got);
        if (f_read(&f, buf + got, want, &br) != FR_OK || br == 0) {
            f_close(&f);
            snprintf(why, whyn, "%s: SD read error at %u", nm_tool_file(id), (unsigned)got);
            return -1;
        }
        got += br;
    }
    f_close(&f);
    memset(buf + size, 0, cap - size);
    if (is_elf(buf)) { snprintf(why, whyn, "%s is an ELF file, not a binary", nm_tool_file(id)); return -1; }
    return 0;
}
