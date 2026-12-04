/* A game folder's title (spec 11.1 GET /api/sd/title, GET /api/sd/ls?titles=1): IP.BIN of the image, else name.txt.
     GDI: the data track at LBA 45000 (else data track 3, else the first data track), its first sector.
     CDI: the first track of the last session (the DiscJuggler descriptor at the end of the file, the same
          arithmetic as common/discimg/src/cdi.rs), its first sector.
   IP.BIN: "SEGA SEGAKATANA " at 0, then area symbols 0x30 (8), product number 0x40 (10), version 0x4A (6), release
   date 0x50 (8 of 16), title 0x80 (128); the text is cleaned to printable ASCII (nm_text_clean).
   Cost: one readdir of the folder per call; on a cache miss also the .gdi (<= 8 KiB) and one sector, or the CDI's
   descriptor (a few hundred bytes at the end of the file: FatFs follows the cluster chain to get there) and one
   sector.  The cache is keyed by the folder's path and a CRC of its directory entries (names, sizes, dates), so a
   changed image is read again; it is dropped at every mount.  Every read is bounded and checked: a broken .gdi or
   CDI gives no IP.BIN title, never an error.  All with g_sd held (the SD routes); SD reads are refused (409 busy)
   while a job runs (sd_begin). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_sdutil.h"
#include "mgr_title.h"
#include "ngfs.h"
#include "crc32.h"
#include "nm_text.h"

#define TITLE_CACHE      256
#define DIR_SCAN_MAX     4096           /* entries read for the signature; a folder with more is not cached */
#define GDI_MAX          8192           /* bytes of a .gdi looked at */
#define NAMETXT_MAX      512
#define CDI_MAX_TRACKS   99
#define SECTOR_MAX       2352

static uint8_t s_buf[GDI_MAX + 1];

typedef struct {
    int used;
    uint32_t sig, age;
    char path[MGR_MAX_PATH + 1];
    mgr_title_t t;
} tcache_t;
static tcache_t s_cache[TITLE_CACHE];
static uint32_t s_age;

void mgr_title_flush(void)
{
    memset(s_cache, 0, sizeof s_cache);
    s_age = 0;
}

static int ieq(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        char x = *a, y = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return *a == *b;
}

static int ext_is(const char *name, const char *ext)
{
    const char *d = strrchr(name, '.');
    return d && ieq(d + 1, ext);
}

/* read n bytes at off of an open file: 0 = all of them */
static int rd_at(FIL *fp, uint32_t off, void *buf, uint32_t n)
{
    UINT got = 0;
    if ((uint64_t)off + n > (uint64_t)f_size(fp)) return -1;
    if (f_lseek(fp, (FSIZE_t)off) != FR_OK) return -1;
    if (f_read(fp, buf, (UINT)n, &got) != FR_OK || got != n) return -1;
    return 0;
}

static uint32_t le32(const uint8_t *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }

/* ------------------------------------------------------------------ IP.BIN */

static void field(char *out, size_t outn, const uint8_t *src, size_t n)
{
    nm_text_clean(out, outn, (const char *)src, n, outn - 1);
}

/* the sector as read (2048, 2336 or 2352 bytes): the user data may start at 0 (cooked), 8 (Mode 2 without the
   header), 16 (raw Mode 1) or 24 (raw Mode 2) */
int mgr_ipbin_parse(const uint8_t *sec, size_t n, mgr_title_t *t)
{
    static const size_t offs[] = { 0, 16, 24, 8 };
    for (unsigned i = 0; i < sizeof offs / sizeof offs[0]; i++) {
        const uint8_t *p = sec + offs[i];
        if (offs[i] + 0x100 > n || memcmp(p, "SEGA SEGAKATANA ", 16)) continue;
        field(t->ip_title, sizeof t->ip_title, p + 0x80, 128);
        field(t->region, sizeof t->region, p + 0x30, 8);
        field(t->product, sizeof t->product, p + 0x40, 10);
        field(t->version, sizeof t->version, p + 0x4A, 6);
        field(t->date, sizeof t->date, p + 0x50, 8);
        t->has_ipbin = 1;
        return 1;
    }
    return 0;
}

/* ------------------------------------------------------------------ GDI */

/* the next blank-separated field of [*p, e); a "quoted name" may hold blanks.  0 at the end of the line */
static int gfield(const char **p, const char *e, const char **fb, const char **fe)
{
    while (*p < e && (**p == ' ' || **p == '\t')) (*p)++;
    if (*p >= e) return 0;
    if (**p == '"') {
        *fb = ++*p;
        while (*p < e && **p != '"') (*p)++;
        *fe = *p;
        if (*p < e) (*p)++;
        return 1;
    }
    *fb = *p;
    while (*p < e && **p != ' ' && **p != '\t') (*p)++;
    *fe = *p;
    return 1;
}

static int gnum(const char *b, const char *e, unsigned long *v)
{
    unsigned long x = 0;
    if (b == e || e - b > 9) return 0;
    for (; b < e; b++) {
        if (*b < '0' || *b > '9') return 0;
        x = x * 10 + (unsigned long)(*b - '0');
    }
    *v = x;
    return 1;
}

/* The track that holds IP.BIN: the data track at LBA 45000 (the start of the high-density area, whatever its
   number: a GDI with 3 audio tracks in the low-density area has it as track 5), else data track 3, else the first
   data track.  A broken line is skipped.  1 = found (name, sector size 2048 / 2352). */
int mgr_gdi_boot_track(const char *data, size_t n, char *fname, size_t fnamen, unsigned *ssz)
{
    size_t i = 0;
    int lineno = 0, best = 0;           /* 3: LBA 45000, 2: track 3, 1: the first data track */
    if (n >= 3 && (uint8_t)data[0] == 0xEF && (uint8_t)data[1] == 0xBB && (uint8_t)data[2] == 0xBF) { data += 3; n -= 3; }
    while (i < n) {
        const char *p = data + i, *e, *fb[5], *fe[5];
        unsigned long track, lba, type, size;
        int ok = 1, rank;
        while (i < n && data[i] != '\n' && data[i] != '\r') i++;
        e = data + i;
        i++;
        if (lineno++ == 0) continue;                    /* the track count */
        for (int k = 0; k < 5 && ok; k++) ok = gfield(&p, e, &fb[k], &fe[k]);
        if (!ok || !gnum(fb[0], fe[0], &track) || !gnum(fb[1], fe[1], &lba) || !gnum(fb[2], fe[2], &type) ||
            !gnum(fb[3], fe[3], &size))
            continue;
        if (type != 4 || (size != 2048 && size != 2352) || fe[4] == fb[4] || (size_t)(fe[4] - fb[4]) >= fnamen ||
            memchr(fb[4], 0, (size_t)(fe[4] - fb[4])))
            continue;                                   /* a NUL would cut the name short */
        rank = lba == 45000 ? 3 : track == 3 ? 2 : 1;
        if (rank <= best) continue;
        best = rank;
        memcpy(fname, fb[4], (size_t)(fe[4] - fb[4]));
        fname[fe[4] - fb[4]] = 0;
        *ssz = (unsigned)size;
        if (rank == 3) break;
    }
    return best > 0;
}

static int name_ok(const char *s)
{
    if (!s[0] || strlen(s) > MGR_MAX_NAME) return 0;
    for (; *s; s++)
        if (*s == '/' || *s == '\\' || *s == ':' || (unsigned char)*s < 0x20 || (unsigned char)*s > 0x7E) return 0;
    return 1;
}

/* ------------------------------------------------------------------ CUE */

static int tok_is(const char *b, const char *e, const char *word)
{
    for (; b < e && *word; b++, word++) {
        char x = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (x != *word) return 0;
    }
    return b == e && !*word;
}

/* A Redump GD-ROM cue (the firmware's common/discimg/src/cue.rs): IP.BIN is in the first data track after the line
   "REM HIGH-DENSITY AREA"; its file, sector size and the bytes its file holds before INDEX 01.  A cue without that
   line is a CD's (the firmware does not serve it): not found.  1 = found. */
int mgr_cue_boot_track(const char *data, size_t n, char *fname, size_t fnamen, unsigned *ssz, uint32_t *off)
{
    size_t i = 0;
    const char *nb = NULL, *ne = NULL;  /* the current FILE's name */
    int hd = 0, want = 0;
    unsigned ss = 0;
    if (n >= 3 && (uint8_t)data[0] == 0xEF && (uint8_t)data[1] == 0xBB && (uint8_t)data[2] == 0xBF) { data += 3; n -= 3; }
    while (i < n) {
        const char *p = data + i, *e, *kb, *ke, *ab, *ae, *bb, *be;
        while (i < n && data[i] != '\n' && data[i] != '\r') i++;
        e = data + i;
        i++;
        if (!gfield(&p, e, &kb, &ke) || !gfield(&p, e, &ab, &ae)) continue;
        if (tok_is(kb, ke, "REM")) {
            if (tok_is(ab, ae, "HIGH-DENSITY")) hd = 1;
        } else if (tok_is(kb, ke, "FILE")) {
            nb = ab; ne = ae;
            want = 0;
        } else if (tok_is(kb, ke, "TRACK")) {
            if (!gfield(&p, e, &bb, &be)) continue;
            ss = tok_is(bb, be, "MODE1/2352") ? 2352 : tok_is(bb, be, "MODE1/2048") ? 2048 : 0;
            want = hd && ss && nb;
        } else if (want && tok_is(kb, ke, "INDEX")) {
            unsigned long x, m, sec, f;
            const char *c1, *c2;
            if (!gnum(ab, ae, &x) || x != 1 || !gfield(&p, e, &bb, &be)) continue;
            c1 = memchr(bb, ':', (size_t)(be - bb));
            c2 = c1 ? memchr(c1 + 1, ':', (size_t)(be - c1 - 1)) : NULL;
            if (!c2 || !gnum(bb, c1, &m) || !gnum(c1 + 1, c2, &sec) || !gnum(c2 + 1, be, &f) || m > 9999 || sec > 59 || f > 74)
                return 0;
            if (ne == nb || (size_t)(ne - nb) >= fnamen || memchr(nb, 0, (size_t)(ne - nb))) return 0;
            memcpy(fname, nb, (size_t)(ne - nb));
            fname[ne - nb] = 0;
            *ssz = ss;
            *off = (uint32_t)(((m * 60 + sec) * 75 + f) * ss);
            return 1;
        }
    }
    return 0;
}

/* the title of a .gdi (cue 0) or of a Redump .cue (cue 1): the text, then one sector of the boot track's file */
static void from_gdi(const char *fat_dir, const char *gdi, int cue, mgr_title_t *t)
{
    char p[NG_PATH_BUF + NG_FNAME_BUF], track[NG_FNAME_BUF];
    unsigned ss = 0;
    uint32_t off = 0;
    UINT got = 0;
    FIL fp;
    snprintf(p, sizeof p, "%s/%s", fat_dir, gdi);
    if (f_open(&fp, p, FA_READ) != FR_OK) return;
    if (f_read(&fp, s_buf, GDI_MAX, &got) != FR_OK) got = 0;
    if (got == GDI_MAX && f_size(&fp) > GDI_MAX)        /* cut: only whole lines (a cut name would be another file) */
        while (got && s_buf[got - 1] != '\n' && s_buf[got - 1] != '\r') got--;
    f_close(&fp);
    if (!got) return;
    if (!(cue ? mgr_cue_boot_track((const char *)s_buf, got, track, sizeof track, &ss, &off)
              : mgr_gdi_boot_track((const char *)s_buf, got, track, sizeof track, &ss)) || !name_ok(track))
        return;
    snprintf(p, sizeof p, "%s/%s", fat_dir, track);
    if (f_open(&fp, p, FA_READ) != FR_OK) return;
    if (rd_at(&fp, off, s_buf, ss) == 0) mgr_ipbin_parse(s_buf, ss, t);
    f_close(&fp);
}

/* ------------------------------------------------------------------ CDI */

static uint32_t cdi_sector_size(uint32_t read_mode)
{
    return read_mode == 0 ? 2048u : read_mode == 1 ? 2336u : read_mode == 2 ? 2352u : 0u;
}

/* the file offset and stored sector size of the first track of the last session (the boot track, as the firmware's
   common/discimg cdi.rs).
   0 ok, -1 not a CDI this understands (v3 / v3.5 only, as the firmware) */
int mgr_cdi_boot(FIL *fp, uint32_t *off, uint32_t *ssz)
{
    uint8_t tail[8], one, sh[7], head[25], td[188];
    uint32_t flen = (uint32_t)f_size(fp), ver, o, desc, cur;
    uint64_t base = 0;
    int ntracks = 0, have = 0;
    if ((uint64_t)f_size(fp) > 0xFFFFFFFFull || flen < 16 || rd_at(fp, flen - 8, tail, 8)) return -1;
    ver = le32(tail);
    o = le32(tail + 4);
    if (ver == 0x80000006u) {                   /* v3.5: counted back from the end */
        if (o < 16 || o > flen) return -1;
        desc = flen - o;
    } else if (ver == 0x80000005u) {            /* v3: from the start */
        if (o == 0 || o > flen || flen - o < 16) return -1;
        desc = o;
    } else return -1;
    if (rd_at(fp, desc, &one, 1)) return -1;
    cur = desc + 1;
    for (unsigned s = 0; s < one; s++) {
        uint32_t tc;
        if (rd_at(fp, cur, sh, 7)) return -1;
        tc = (uint32_t)sh[1] | (uint32_t)sh[2] << 8;
        cur += 7;
        for (uint32_t ti = 0; ti < tc; ti++) {
            uint32_t td_at, ss, pregap, total;
            uint64_t foff;
            if (++ntracks > CDI_MAX_TRACKS) return -1;
            if (rd_at(fp, cur, head, 25)) return -1;
            td_at = cur + 25u + head[24] + 31u;
            if (td_at < cur || rd_at(fp, td_at, td, 188)) return -1;
            pregap = le32(td + 2);
            total = le32(td + 36);
            ss = cdi_sector_size(le32(td + 56));
            if (!ss) return -1;
            foff = base + (uint64_t)pregap * ss;
            /* the first track of every non-empty session: the last one is the track the Dreamcast boots (cdi.rs
               boot_track); an audio track there has no IP.BIN, and gives no title */
            if (ti == 0) {
                if (foff + ss <= flen) { *off = (uint32_t)foff; *ssz = ss; have = 1; }
                else have = 0;
            }
            base += (uint64_t)total * ss;
            if (base > flen) return -1;
            cur = td_at + (ti + 1 == tc ? 188u : 180u);
        }
    }
    return have ? 0 : -1;
}

static void from_cdi(const char *fat_dir, const char *cdi, mgr_title_t *t)
{
    char p[NG_PATH_BUF + NG_FNAME_BUF];
    uint32_t off = 0, ss = 0;
    FIL fp;
    snprintf(p, sizeof p, "%s/%s", fat_dir, cdi);
    if (f_open(&fp, p, FA_READ) != FR_OK) return;
    if (mgr_cdi_boot(&fp, &off, &ss) == 0 && ss <= SECTOR_MAX && rd_at(&fp, off, s_buf, ss) == 0) mgr_ipbin_parse(s_buf, ss, t);
    f_close(&fp);
}

/* ------------------------------------------------------------------ name.txt */

static void from_nametxt(const char *fat_dir, const char *name, mgr_title_t *t)
{
    char p[NG_PATH_BUF + NG_FNAME_BUF];
    const uint8_t *d = s_buf;
    UINT got = 0, i = 0;
    FIL fp;
    snprintf(p, sizeof p, "%s/%s", fat_dir, name);
    if (f_open(&fp, p, FA_READ) != FR_OK) return;
    if (f_read(&fp, s_buf, NAMETXT_MAX, &got) != FR_OK) got = 0;
    f_close(&fp);
    if (got >= 3 && d[0] == 0xEF && d[1] == 0xBB && d[2] == 0xBF) { d += 3; got -= 3; }
    while (i < got && d[i] != '\r' && d[i] != '\n') i++;
    nm_text_clean(t->name_txt, sizeof t->name_txt, (const char *)d, i, sizeof t->name_txt - 1);
}

/* ------------------------------------------------------------------ the folder */

static void sig_add(uint32_t *sig, const FILINFO *f)
{
    uint8_t m[11];
    m[0] = (uint8_t)f->fsize; m[1] = (uint8_t)(f->fsize >> 8); m[2] = (uint8_t)(f->fsize >> 16); m[3] = (uint8_t)(f->fsize >> 24);
    m[4] = (uint8_t)f->fdate; m[5] = (uint8_t)(f->fdate >> 8); m[6] = (uint8_t)f->ftime; m[7] = (uint8_t)(f->ftime >> 8);
    m[8] = f->fattrib; m[9] = m[10] = 0;
    *sig = ng_crc32(*sig, f->fname, strlen(f->fname) + 1);
    *sig = ng_crc32(*sig, m, sizeof m);
}

int mgr_title_get(const char *norm, mgr_title_t *t)
{
    char fat[NG_PATH_BUF], gdi[NG_FNAME_BUF] = "", cdi[NG_FNAME_BUF] = "", cue[NG_FNAME_BUF] = "", ntxt[NG_FNAME_BUF] = "";
    uint32_t sig = 0, n = 0;
    FILINFO fno;
    DIR d;
    tcache_t *c, *victim = NULL;
    memset(t, 0, sizeof *t);
    if (strlen(norm) > MGR_MAX_PATH) return -1;
    mgr_path_fat(norm, fat, sizeof fat);
    if (f_opendir(&d, fat) != FR_OK) return -1;
    for (;;) {
        fno.fname[0] = 0;
        if (f_readdir(&d, &fno) != FR_OK) { f_closedir(&d); return -1; }
        if (!fno.fname[0]) break;
        if (++n > DIR_SCAN_MAX) break;
        sig_add(&sig, &fno);
        if (fno.fattrib & AM_DIR) continue;
        if (!gdi[0] && ext_is(fno.fname, "GDI")) snprintf(gdi, sizeof gdi, "%s", fno.fname);
        else if (!cdi[0] && ext_is(fno.fname, "CDI")) snprintf(cdi, sizeof cdi, "%s", fno.fname);
        else if (!cue[0] && ext_is(fno.fname, "CUE")) snprintf(cue, sizeof cue, "%s", fno.fname);
        else if (!ntxt[0] && ieq(fno.fname, "NAME.TXT")) snprintf(ntxt, sizeof ntxt, "%s", fno.fname);
    }
    f_closedir(&d);
    if (n <= DIR_SCAN_MAX) {
        for (int i = 0; i < TITLE_CACHE; i++) {
            c = &s_cache[i];
            if (c->used && c->sig == sig && ieq(c->path, norm)) {
                c->age = ++s_age;
                *t = c->t;
                return 0;
            }
        }
    }
    if (gdi[0]) {
        snprintf(t->image, sizeof t->image, "%s", gdi);
        t->kind = "gdi";
        from_gdi(fat, gdi, 0, t);
    } else if (cdi[0]) {
        snprintf(t->image, sizeof t->image, "%s", cdi);
        t->kind = "cdi";
        from_cdi(fat, cdi, t);
    } else if (cue[0]) {                /* the firmware's order: .gdi, .cdi, .cue (LOG R222) */
        snprintf(t->image, sizeof t->image, "%s", cue);
        t->kind = "cue";
        from_gdi(fat, cue, 1, t);
    }
    if (ntxt[0]) from_nametxt(fat, ntxt, t);
    if (n > DIR_SCAN_MAX) return 0;
    for (int i = 0; i < TITLE_CACHE; i++) {
        c = &s_cache[i];
        if (c->used && ieq(c->path, norm)) { victim = c; break; }       /* the same folder, changed */
        if (!victim || !c->used || (victim->used && c->age < victim->age)) victim = c;
    }
    victim->used = 1;
    victim->sig = sig;
    victim->age = ++s_age;
    snprintf(victim->path, sizeof victim->path, "%s", norm);
    victim->t = *t;
    return 0;
}

void mgr_title_json(jw_t *j, const mgr_title_t *t)
{
    jw_str(j, "title", mgr_title_text(t));
    jw_str(j, "source", mgr_title_source(t));
    jw_str(j, "image", t->image[0] ? t->image : NULL);
    jw_str(j, "kind", t->kind);
    if (!t->has_ipbin) jw_null(j, "ipbin");
    else {
        jw_obj(j, "ipbin");
        jw_str(j, "title", t->ip_title);
        jw_str(j, "product", t->product);
        jw_str(j, "version", t->version);
        jw_str(j, "date", t->date);
        jw_str(j, "region", t->region);
        jw_end(j);
    }
    jw_str(j, "name_txt", t->name_txt[0] ? t->name_txt : NULL);
}

/* GET /api/sd/title?path=/02 */
void api_sd_title(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF];
    FILINFO fno;
    mgr_title_t *t;
    jw_t *j;
    int k;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    t = (mgr_title_t *)malloc(sizeof *t);
    if (!t) { rs_err(rs, 500, "internal", "out of memory"); return; }
    if (sd_begin(rs)) { free(t); return; }
    k = sd_kind(norm, &fno);
    if (k == 0) jw_str(rs_err(rs, 404, "not_found", "no such folder"), "path", norm);
    else if (k == 2) jw_str(rs_err(rs, 409, "not_a_dir", "path is a file"), "path", norm);
    else if (k < 0 || mgr_title_get(norm, t) != 0) sd_io_error(rs, "cannot read the folder", 0);
    else {
        j = rs_json(rs, 200);
        jw_str(j, "path", norm);
        mgr_title_json(j, t);
    }
    unlock_sd();
    free(t);
}
