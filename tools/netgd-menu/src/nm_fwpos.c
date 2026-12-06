#include <stdio.h>
#include <string.h>
#include "nm_fwpos.h"
#include "fwctl.h"
#include "ff.h"
#include "ngdev.h"

int nm_fw_positional(uint8_t caps) { return (caps & (FW_CAP_OGFW | FW_CAP_SDW)) != 0; }

/* R240: the card is walked RAW, entry by entry, as the firmware walks it (b4_card.rs walk_dir / folder_no /
   folder_has_image, fat.rs fat_next), not through FatFs's names: FatFs drops the spaces inside an 8.3 name ("01 5" reads
   as "015", the firmware reads folder 01), lists entries with attribute bits the firmware skips (0x08 with others, 0x1F)
   and opens a folder whose first cluster is 0 as the root.  Each of those made the menu count folders differently from
   the firmware (a wrong position = another disc). */

static uint8_t sec[512], fsec[512];
static uint32_t fsec_lba;                      /* the FAT sector in fsec + 1 (0: none) */

static uint32_t ld16(const uint8_t *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8; }
static uint32_t ld32(const uint8_t *p) { return ld16(p) | ld16(p + 2) << 16; }

/* fat.rs fat_next + fatmap Geometry::link: 1 = *cl is the next cluster; 0 = the chain ends (end mark, or a value the
   firmware takes as the end: free, reserved, bad, past the volume); -1 = a read error */
static int fat_next(const FATFS *fs, uint32_t *cl)
{
    uint32_t ncl = (uint32_t)fs->n_fatent - 2, s = *cl / 128, v;
    if (s >= (uint32_t)fs->fsize || *cl < 2 || *cl - 2 >= ncl) return 0;
    if (fsec_lba != (uint32_t)fs->fatbase + s + 1) {
        fsec_lba = 0;
        if (ngblk_read((uint32_t)fs->fatbase + s, 1, fsec)) return -1;
        fsec_lba = (uint32_t)fs->fatbase + s + 1;
    }
    v = ld32(fsec + (*cl % 128) * 4) & 0x0FFFFFFFu;
    if (v >= 0x0FFFFFF8u || v < 2 || v - 2 >= ncl) return 0;
    *cl = v;
    return 1;
}

typedef int (*ent_fn)(const uint8_t *e, void *ctx);   /* 0: stop the walk */

/* b4_card.rs walk_dir: 0 = walked (to its end, or where the firmware stops too); -1 = a card read error (the firmware
   would have stopped there and seen fewer entries: the caller does not guess) */
static int walk_dir(const FATFS *fs, uint32_t cl, ent_fn f, void *ctx)
{
    uint32_t ncl = (uint32_t)fs->n_fatent - 2, hops = 0, max_hops = (65536u * 32 / 512 + fs->csize - 1) / fs->csize;
    if (max_hops > ncl) max_hops = ncl;
    for (;;) {
        uint32_t base;
        int r;
        if (++hops > max_hops) return 0;
        if (cl < 2 || cl - 2 >= ncl) return 0;
        base = (uint32_t)fs->database + (cl - 2) * fs->csize;
        for (uint32_t b = 0; b < fs->csize; b++) {
            if (ngblk_read(base + b, 1, sec)) return -1;
            for (int o = 0; o < 512; o += 32) {
                const uint8_t *e = sec + o;
                if (e[0] == 0x00) return 0;
                if (e[0] == 0xE5) continue;
                if ((e[11] & 0x0F) == 0x0F || (e[11] & 0x08)) continue;
                if (!f(e, ctx)) return 0;
            }
        }
        r = fat_next(fs, &cl);
        if (r <= 0) return r;
    }
}

/* b4_card.rs folder_no (discimg::slot::number_of): a directory, no extension, 2..4 digits up to the first space, >= 1 */
static unsigned folder_no(const uint8_t *e, uint32_t *cl)
{
    unsigned v = 0, len = 0;
    if (!(e[11] & 0x10) || e[8] != ' ' || e[9] != ' ' || e[10] != ' ') return 0;
    while (len < 8 && e[len] != ' ') len++;
    if (len < 2 || len > 4) return 0;
    for (unsigned i = 0; i < len; i++) {
        if (e[i] < '0' || e[i] > '9') return 0;
        v = v * 10 + (unsigned)(e[i] - '0');
    }
    if (!v) return 0;
    *cl = ld16(e + 0x14) << 16 | ld16(e + 0x1A);
    return v;
}

static int ieq3(const uint8_t *a, const char *b)
{
    for (int i = 0; i < 3; i++) {
        uint8_t c = a[i];
        if (c >= 'a' && c <= 'z') c = (uint8_t)(c - 32);
        if (c != (uint8_t)b[i]) return 0;
    }
    return 1;
}

static int image_ent(const uint8_t *e, void *ctx)
{
    if (!(e[11] & 0x10) && (ieq3(e + 8, "GDI") || ieq3(e + 8, "CDI") || ieq3(e + 8, "CUE"))) { *(int *)ctx = 1; return 0; }
    return 1;
}

/* b4_card.rs folder_has_image (NETGD_B4_CUE=1): 1 yes, 0 no, -1 read error */
static int has_image(const FATFS *fs, uint32_t cl)
{
    int found = 0;
    if (walk_dir(fs, cl, image_ent, &found) < 0) return -1;
    return found;
}

struct root_walk {
    uint16_t num[NM_FWPOS_MAX];
    uint32_t cl[NM_FWPOS_MAX];
    int n, full;
    uint32_t chosen_cl;                         /* the menu's folder (its first cluster, from FatFs) */
    unsigned chosen_num;                        /* its number for the firmware (0: not a numbered folder) */
    int chosen_seen;
};

static int root_ent(const uint8_t *e, void *ctx)
{
    struct root_walk *w = (struct root_walk *)ctx;
    uint32_t cl = 0;
    unsigned v = folder_no(e, &cl);
    if (!w->chosen_seen && (e[11] & 0x10) && (ld16(e + 0x14) << 16 | ld16(e + 0x1A)) == w->chosen_cl) {
        w->chosen_seen = 1;
        w->chosen_num = v;
    }
    if (!v) return 1;
    for (int i = 0; i < w->n; i++) if (w->num[i] == v) return 1;  /* the first in directory order counts (find_folder) */
    if (w->n == NM_FWPOS_MAX) { w->full = 1; return 1; }
    w->num[w->n] = (uint16_t)v;
    w->cl[w->n] = cl;
    w->n++;
    return 1;
}

int nm_fw_position(unsigned folder, const char *chosen, unsigned *pos)
{
    static struct root_walk w;
    char path[NM_FWPOS_PATH];
    const FATFS *fs;
    DIR d;
    int target = -1, r;
    unsigned k = 0;
    if (folder < 1 || folder > 9999) return NM_FWPOS_NOTNUM;
    memset(&w, 0, sizeof w);
    fsec_lba = 0;
    /* the menu's folder as FatFs finds it by its listed name: its first cluster says which raw entry it is */
    if (snprintf(path, sizeof path, "0:/%s", chosen) >= (int)sizeof path) return NM_FWPOS_NOTNUM;
    switch (f_opendir(&d, path)) {
    case FR_OK: break;
    case FR_NO_PATH: case FR_NO_FILE: case FR_INVALID_NAME: return NM_FWPOS_NOTNUM;   /* e.g. FatFs lists "01 5" as "015" */
    default: return NM_FWPOS_IO;
    }
    fs = d.obj.fs;
    w.chosen_cl = d.obj.sclust;
    f_closedir(&d);
    if (!fs || fs->fs_type != FS_FAT32 || w.chosen_cl < 2) return NM_FWPOS_NOTNUM;  /* cluster 0: the firmware has no image there */
    if (walk_dir(fs, (uint32_t)fs->dirbase, root_ent, &w) < 0) return NM_FWPOS_IO;
    if (w.full) return NM_FWPOS_TOOMANY;
    if (!w.chosen_seen || w.chosen_num != folder) return NM_FWPOS_NOTNUM;   /* the firmware reads another number (or none) */
    for (int i = 0; i < w.n; i++) if (w.num[i] == folder) { target = i; break; }
    if (target < 0) return NM_FWPOS_NOTNUM;
    if (w.cl[target] != w.chosen_cl) return NM_FWPOS_DUP;          /* "08" chosen, "008" first: the firmware boots that one */
    r = has_image(fs, w.cl[target]);
    if (r < 0) return NM_FWPOS_IO;
    if (!r) return NM_FWPOS_NOIMAGE;
    for (int i = 0; i < w.n; i++) {
        if (w.num[i] >= folder) continue;
        r = has_image(fs, w.cl[i]);
        if (r < 0) return NM_FWPOS_IO;
        k += (unsigned)r;
    }
    *pos = k + 1;
    return NM_FWPOS_OK;
}
