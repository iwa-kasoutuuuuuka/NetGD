/* A game folder's title from the image's IP.BIN, else name.txt (mgr_title.c; spec 11.1 GET /api/sd/title). */
#ifndef MGR_TITLE_H
#define MGR_TITLE_H
#include <stdint.h>
#include <stddef.h>
#include "mgr.h"
#include "ff.h"
#include "manifest.h"           /* NG_FNAME_BUF */

typedef struct {
    int has_ipbin;              /* the image's IP.BIN was found */
    char ip_title[129];         /* IP.BIN 0x80 (128), cleaned to printable ASCII, blanks folded */
    char product[11];           /* 0x40 (10), e.g. "HDR-0001" */
    char version[7];            /* 0x4A (6), e.g. "V1.005" */
    char date[9];               /* 0x50 (8), "YYYYMMDD" */
    char region[9];             /* 0x30 area symbols (8), e.g. "JUE" */
    char name_txt[129];         /* name.txt's first line ("" none) */
    char image[NG_FNAME_BUF];   /* the .gdi / .cdi / .cue looked at ("" none) */
    const char *kind;           /* "gdi" / "cdi" / "cue" / NULL */
} mgr_title_t;

/* the title to show: IP.BIN's, else name.txt's, else NULL; and where it came from ("ip.bin" / "name.txt" / NULL) */
static inline const char *mgr_title_text(const mgr_title_t *t)
{
    return t->has_ipbin && t->ip_title[0] ? t->ip_title : t->name_txt[0] ? t->name_txt : NULL;
}
static inline const char *mgr_title_source(const mgr_title_t *t)
{
    return t->has_ipbin && t->ip_title[0] ? "ip.bin" : t->name_txt[0] ? "name.txt" : NULL;
}

/* g_sd held, `norm` a normalized folder path: 0 = *t filled (maybe without a title), -1 = the folder cannot be read */
int mgr_title_get(const char *norm, mgr_title_t *t);
void mgr_title_flush(void);                     /* forget the cache (every mount) */
void mgr_title_json(jw_t *j, const mgr_title_t *t);
/* exposed for the unit tests */
int mgr_ipbin_parse(const uint8_t *sec, size_t n, mgr_title_t *t);
int mgr_cdi_boot(FIL *fp, uint32_t *off, uint32_t *ssz);
int mgr_gdi_boot_track(const char *data, size_t n, char *fname, size_t fnamen, unsigned *ssz);
int mgr_cue_boot_track(const char *data, size_t n, char *fname, size_t fnamen, unsigned *ssz, uint32_t *off);

#endif
