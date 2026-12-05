#include <stdio.h>
#include <string.h>
#include "nm_fwpos.h"
#include "fwctl.h"
#include "ff.h"

int nm_fw_positional(uint8_t caps) { return (caps & (FW_CAP_OGFW | FW_CAP_SDW)) != 0; }

/* the 8.3 name as stored (FatFs: altname, or fname when there is no LFN / case info) */
static const char *sfn(const FILINFO *fi) { return fi->altname[0] ? fi->altname : fi->fname; }

/* discimg::slot::number_of: 2..4 ASCII digits, value >= 1; else 0 */
static unsigned number_of(const char *n)
{
    size_t l = strlen(n);
    unsigned v = 0;
    if (l < 2 || l > 4) return 0;
    for (size_t i = 0; i < l; i++) {
        if (n[i] < '0' || n[i] > '9') return 0;
        v = v * 10 + (unsigned)(n[i] - '0');
    }
    return v;
}

static int ext_is(const char *n, const char *e)
{
    const char *d = strrchr(n, '.');
    if (!d) return 0;
    d++;
    for (; *d && *e; d++, e++) {
        char c = *d;
        if (c >= 'a' && c <= 'z') c = (char)(c - 32);
        if (c != *e) return 0;
    }
    return !*d && !*e;
}

/* b4_card.rs folder_has_image: 1 yes, 0 no, -1 read error */
static int has_image(const char *name)
{
    char path[24];
    DIR d;
    FILINFO fi;
    int found = 0;
    snprintf(path, sizeof path, "0:/%s", name);
    if (f_opendir(&d, path) != FR_OK) return -1;
    for (;;) {
        fi.fname[0] = 0;
        if (f_readdir(&d, &fi) != FR_OK) { f_closedir(&d); return -1; }
        if (!fi.fname[0]) break;
        if (fi.fattrib & AM_DIR) continue;
        if (ext_is(sfn(&fi), "GDI") || ext_is(sfn(&fi), "CDI") || ext_is(sfn(&fi), "CUE")) { found = 1; break; }
    }
    f_closedir(&d);
    return found;
}

int nm_fw_position(unsigned folder, const char *chosen, unsigned *pos)
{
    static uint16_t num[NM_FWPOS_MAX];
    static char name[NM_FWPOS_MAX][13];
    DIR d;
    FILINFO fi;
    int n = 0, target = -1, r;
    unsigned k = 0;
    if (folder < 1 || folder > 9999) return NM_FWPOS_NOTNUM;
    if (f_opendir(&d, "0:/") != FR_OK) return NM_FWPOS_IO;
    for (;;) {
        unsigned v;
        int dup = 0;
        fi.fname[0] = 0;
        if (f_readdir(&d, &fi) != FR_OK) { f_closedir(&d); return NM_FWPOS_IO; }
        if (!fi.fname[0]) break;
        if (!(fi.fattrib & AM_DIR)) continue;
        v = number_of(sfn(&fi));
        if (!v) continue;
        for (int i = 0; i < n; i++) if (num[i] == v) { dup = 1; break; }     /* the first in directory order counts */
        if (dup) continue;
        if (n == NM_FWPOS_MAX) { f_closedir(&d); return NM_FWPOS_TOOMANY; }
        num[n] = (uint16_t)v;
        snprintf(name[n], sizeof name[n], "%s", sfn(&fi));
        if (v == folder) target = n;
        n++;
    }
    f_closedir(&d);
    if (target < 0) return NM_FWPOS_NOTNUM;
    {
        const char *a = name[target], *b = chosen;      /* "08" chosen but "008" comes first in the directory: refuse */
        for (; *a && *b; a++, b++) {
            char x = *a, y = *b;
            if (x >= 'a' && x <= 'z') x = (char)(x - 32);
            if (y >= 'a' && y <= 'z') y = (char)(y - 32);
            if (x != y) break;
        }
        if (*a || *b) return NM_FWPOS_DUP;
    }
    r = has_image(name[target]);
    if (r < 0) return NM_FWPOS_IO;
    if (!r) return NM_FWPOS_NOIMAGE;
    for (int i = 0; i < n; i++) {
        if (num[i] >= folder) continue;
        r = has_image(name[i]);
        if (r < 0) return NM_FWPOS_IO;
        k += (unsigned)r;
    }
    *pos = k + 1;
    return NM_FWPOS_OK;
}
