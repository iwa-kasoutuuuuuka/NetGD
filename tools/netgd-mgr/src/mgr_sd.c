/* SD routes (spec 11.1, 11.2): ls / stat / statfs / probe, range GET, resumable range PUT through ~NGTMP.$$$,
   mkdir, rename, delete, verify.  FatFs over KOS g1ata device 1 (netgd-recv's ngfs.c / ngblk.c / diskio.c);
   every handler runs with g_sd held (sd_begin). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr.h"
#include "mgr_plat.h"
#include "mgr_sdutil.h"
#include "ngfs.h"
#include "ngdev.h"
#include "fwctl.h"
#include "crc32.h"
#include "manifest.h"
#include "mgr_title.h"

/* ------------------------------------------------------------------ volume state */

static int s_mounted, s_need_remount;
static uint64_t s_free, s_total;
static uint32_t s_cluster;
static int s_est;

int mgr_sd_mounted(void) { return s_mounted; }

void sd_cache(void)
{
    uint64_t fr = 0, tot = 0;
    uint32_t cb = 0;
    if (!s_mounted) return;
    if (ngfs_statfs(&fr, &tot, &cb) != 0) return;
    lock_st();
    s_free = fr;
    s_total = tot;
    s_cluster = cb;
    s_est = ngfs_free_is_estimate();
    unlock_st();
}

void mgr_sd_set_mounted(int m)
{
    s_mounted = m;
    s_need_remount = 0;
    mgr_title_flush();                  /* the card may have changed while it was not mounted */
    if (m) sd_cache();
}

void mgr_sd_volume_changed(void) { s_need_remount = 1; }

int mgr_sd_remount_if_needed(void)
{
    char why[96];
    if (!s_need_remount) return 0;
    mgr_sd_drop(1);                     /* its FIL would not survive the remount, nothing resumes it: remove the tmp (R233) */
    if (ngfs_mount_fast(why, sizeof why, NULL, NULL) != NG_OK) { s_mounted = 0; return -1; }
    s_need_remount = 0;
    mgr_title_flush();
    sd_cache();
    return 0;
}

void mgr_sd_info_json(jw_t *j, const char *key)
{
    lock_st();
    if (!s_mounted) { jw_null(j, key); unlock_st(); return; }
    jw_obj(j, key);
    jw_bool(j, "mounted", 1);
    jw_str(j, "fs", "FAT32");
    jw_u64(j, "free_bytes", s_free);
    jw_u64(j, "total_bytes", s_total);
    jw_u64(j, "cluster_bytes", s_cluster);
    jw_bool(j, "free_is_estimate", s_est);
    jw_end(j);
    unlock_st();
}

/* ------------------------------------------------------------------ helpers */

int sd_begin(mgr_resp_t *rs)
{
    if (mgr_check_busy(rs)) return -1;
    lock_sd();
    if (mgr_session_ensure(rs) != 0) { unlock_sd(); return -1; }
    return 0;
}

int sd_path(mgr_req_t *rq, mgr_resp_t *rs, const char *key, char *norm, size_t n)
{
    char raw[512];
    const char *why = NULL;
    int f = rq_query(rq, key, raw, sizeof raw);
    if (f == 0) { jw_str(rs_err(rs, 400, "bad_request", "path parameter missing"), "param", key); return -1; }
    if (f < 0 || mgr_path_norm(raw, norm, n, &why)) {
        jw_str(rs_err(rs, 400, "bad_path", why ? why : "bad percent-encoding"), "path", raw);
        return -1;
    }
    return 0;
}

int sd_path_str(const char *raw, mgr_resp_t *rs, char *norm, size_t n)
{
    const char *why = NULL;
    if (mgr_path_norm(raw, norm, n, &why)) { jw_str(rs_err(rs, 400, "bad_path", why), "path", raw); return -1; }
    return 0;
}

/* 1 dir, 2 file, 0 absent, -1 error */
int sd_kind(const char *norm, FILINFO *fno)
{
    char fat[NG_PATH_BUF];
    FRESULT r;
    if (!strcmp(norm, "/")) { if (fno) memset(fno, 0, sizeof *fno); return 1; }
    mgr_path_fat(norm, fat, sizeof fat);
    r = f_stat(fat, fno);
    if (r == FR_NO_FILE || r == FR_NO_PATH || r == FR_INVALID_NAME) return 0;
    if (r != FR_OK) return -1;
    return (fno->fattrib & AM_DIR) ? 1 : 2;
}

void sd_io_error(mgr_resp_t *rs, const char *msg, int fr)
{
    char m[128];
    snprintf(m, sizeof m, "%s (FatFs %d)", msg, fr);
    rs_err(rs, 500, "io_error", m);
}

int sd_guard(mgr_resp_t *rs, const char *norm, int op, int force, int *needs_cfg_approval)
{
    const char *reason = NULL;
    int g = mgr_guard_check(norm, op, &reason);
    if (needs_cfg_approval) *needs_cfg_approval = 0;
    if (g == GUARD_PROTECTED) {
        jw_t *j = rs_err(rs, 403, "protected", "protected by the NetGD guard");
        jw_str(j, "path", norm);
        jw_str(j, "reason", reason);
        return -1;
    }
    if (g == GUARD_READONLY) {
        if (!force) { jw_str(rs_err(rs, 403, "readonly", "GDEMU config files need force=1 and the DC's A"), "path", norm); return -1; }
        if (needs_cfg_approval) *needs_cfg_approval = 1;
    }
    if (mgr_guard_in_busy_folder(norm)) {
        rs_err(rs, 409, "busy", "an image job is writing this folder");
        return -1;
    }
    return 0;
}

static void mtime(const FILINFO *f, char *out, size_t n)
{
    snprintf(out, n, "%04u-%02u-%02uT%02u:%02u:%02u", 1980u + (f->fdate >> 9), (f->fdate >> 5) & 15u, f->fdate & 31u,
             (unsigned)(f->ftime >> 11), (f->ftime >> 5) & 63u, (f->ftime & 31u) * 2u);
}

/* unlink a FILE so that ngfs's free-run table learns about the freed clusters.  R233: ngfs_unlink, no longer a
   truncation to 0 first (ngfs_alloc_file(fat, 0)): a power cut between the truncation and the unlink left an EMPTY
   file under the name, e.g. the old file of an overwriting PUT just before the rename.  A missing file is fine. */
int sd_unlink_file(const char *fat)
{
    FRESULT r = ngfs_unlink(fat);
    return r == FR_NO_FILE ? (int)FR_OK : (int)r;
}

uint32_t parse_hex32(const char *s, int *ok)
{
    uint32_t v = 0;
    int n = 0;
    *ok = 0;
    if (!s) return 0;
    while (*s == ' ' || *s == '"') s++;
    for (; *s && *s != '"' && *s != ' '; s++, n++) {
        char c = *s;
        int d;
        if (c >= '0' && c <= '9') d = c - '0';
        else if (c >= 'a' && c <= 'f') d = c - 'a' + 10;
        else if (c >= 'A' && c <= 'F') d = c - 'A' + 10;
        else return 0;
        if (n >= 8) return 0;
        v = v << 4 | (uint32_t)d;
    }
    *ok = n > 0;
    return v;
}

/* the body against X-CRC32: 0 ok, else the error is in rs */
int sd_body_crc(mgr_req_t *rq, mgr_resp_t *rs)
{
    int ok;
    uint32_t want, have;
    if (!rq->has_xcrc) { jw_str(rs_err(rs, 400, "bad_request", "X-CRC32 header required"), "param", "X-CRC32"); return -1; }
    want = parse_hex32(rq->xcrc, &ok);
    if (!ok) { jw_str(rs_err(rs, 400, "bad_param", "X-CRC32 is not 8 hex digits"), "param", "X-CRC32"); return -1; }
    have = ng_crc32(0, rq->body, rq->blen);
    if (want != have) {
        jw_t *j = rs_err(rs, 422, "crc_mismatch", "body does not match X-CRC32; nothing written");
        jw_hex(j, "expected", want);
        jw_hex(j, "actual", have);
        return -1;
    }
    return 0;
}

/* a file's CRC-32: NetGD's VERIFY (E0 12, read by the MCU straight from the card) when the file is one run of
   clusters, else read back over G1.  Progress/stop through jb (may be NULL).  0 ok, NG_E_STOP, or an NG error. */
static uint8_t s_iobuf[256 * 1024] __attribute__((aligned(32)));
uint8_t *sd_iobuf(void) { return s_iobuf; }

typedef struct { mgr_job_t *jb; uint64_t base; } tick_t;
static int crc_tick(void *ctx, uint32_t done)
{
    tick_t *t = (tick_t *)ctx;
    if (!t->jb) return 0;
    lock_st();
    t->jb->done = t->base + done;
    unlock_st();
    return t->jb->stop ? 1 : 0;
}

int sd_file_crc(const char *fat, uint32_t *size, uint32_t *crc, int *by_fw, mgr_job_t *jb, uint64_t base)
{
    uint32_t lba = 0, sz = 0;
    int ext = ngfs_file_extent(fat, &lba, &sz);
    tick_t t = { jb, base };
    *by_fw = 0;
    if (ext < 0) return NG_E_NOENT;
    if (ext == 0) {
        uint32_t done = 0, c = 0;
        *by_fw = 1;
        *size = sz;
        while (done < sz) {
            uint32_t n = sz - done > FW_SDW_VERIFY_CHUNK ? FW_SDW_VERIFY_CHUNK : sz - done;
            if (fw_sdw_verify(lba + done / 512, n, done != 0, &c) != 0) return NG_E_IO;
            done += n;
            if (crc_tick(&t, done)) return NG_E_STOP;
        }
        *crc = c;
        return NG_OK;
    }
    return ngfs_file_crc(fat, size, crc, s_iobuf, sizeof s_iobuf, crc_tick, &t);
}

static int ieq_name(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        char x = *a, y = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return *a == *b;
}

/* ------------------------------------------------------------------ read routes */

void api_sd_ls(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF], child[NG_PATH_BUF];
    uint64_t start = 0, limit = MGR_LS_PAGE;
    int classify = rq_flag(rq, "classify"), all = rq_flag(rq, "all"), titles = rq_flag(rq, "titles"), k;
    mgr_title_t *tt = NULL;
    FILINFO fno;
    DIR d;
    FRESULT r;
    jw_t *j;
    uint32_t total = 0;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (rq_query_u64(rq, "start", &start) < 0) { jw_str(rs_err(rs, 400, "bad_param", "start"), "param", "start"); return; }
    if (rq_query_u64(rq, "limit", &limit) < 0) { jw_str(rs_err(rs, 400, "bad_param", "limit"), "param", "limit"); return; }
    if (limit > MGR_LS_PAGE) limit = MGR_LS_PAGE;
    if (titles && !(tt = (mgr_title_t *)malloc(sizeof *tt))) { rs_err(rs, 500, "internal", "out of memory"); return; }
    if (sd_begin(rs)) { free(tt); return; }
    k = sd_kind(norm, &fno);
    if (k == 0) { jw_str(rs_err(rs, 404, "not_found", "no such folder"), "path", norm); goto out; }
    if (k == 2) { jw_str(rs_err(rs, 409, "not_a_dir", "path is a file"), "path", norm); goto out; }
    if (k < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    mgr_path_fat(norm, fat, sizeof fat);
    r = f_opendir(&d, fat);
    if (r != FR_OK) { sd_io_error(rs, "opendir failed", r); goto out; }
    j = rs_json(rs, 200);
    jw_str(j, "path", norm);
    jw_u64(j, "start", start);
    jw_arr(j, "entries");
    for (;;) {
        fno.fname[0] = 0;
        r = f_readdir(&d, &fno);
        if (r != FR_OK || !fno.fname[0]) break;
        /* an upload's ~NGTMP.$$$ (the running one, or what a cut-off one left) is not the user's file: listed
           only with all=1; a new upload to the folder, the session's end or the folder's deletion removes it */
        if (!all && !(fno.fattrib & AM_DIR) && ieq_name(fno.fname, MGR_TMP_NAME)) continue;
        if (total >= start && total < start + limit) {
            char mt[24];
            const char *flag;
            int isdir = (fno.fattrib & AM_DIR) != 0;
            snprintf(child, sizeof child, "%s/%s", strcmp(norm, "/") ? norm : "", fno.fname);
            flag = mgr_guard_flag(child);
            mtime(&fno, mt, sizeof mt);
            jw_obj(j, NULL);
            jw_str(j, "name", fno.fname);
            jw_str(j, "type", isdir ? "dir" : "file");
            jw_u64(j, "size", isdir ? 0 : (uint64_t)fno.fsize);
            jw_str(j, "mtime", mt);
            jw_bool(j, "protected", flag != NULL);
            if (classify && isdir) {
                char cf[NG_PATH_BUF];
                mgr_path_fat(child, cf, sizeof cf);
                jw_str(j, "class", ngfs_classify(cf));
            }
            /* titles=1: the game's title (IP.BIN, else name.txt; mgr_title.c, cached) */
            if (tt && isdir) jw_str(j, "title", mgr_title_get(child, tt) == 0 ? mgr_title_text(tt) : NULL);
            jw_end(j);
        }
        total++;
    }
    f_closedir(&d);
    jw_end(j);
    jw_u64(j, "total", total);
    if (r != FR_OK) sd_io_error(rs, "readdir failed", r);
out:
    unlock_sd();
    free(tt);
}

void api_sd_stat(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], mt[24];
    FILINFO fno;
    int k;
    jw_t *j;
    const char *flag;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (sd_begin(rs)) return;
    k = sd_kind(norm, &fno);
    if (k == 0) jw_str(rs_err(rs, 404, "not_found", "no such file or folder"), "path", norm);
    else if (k < 0) sd_io_error(rs, "stat failed", 0);
    else {
        flag = mgr_guard_flag(norm);
        j = rs_json(rs, 200);
        jw_str(j, "path", norm);
        jw_str(j, "name", strcmp(norm, "/") ? (fno.fname[0] ? fno.fname : mgr_path_last(norm)) : "");
        jw_str(j, "type", k == 1 ? "dir" : "file");
        jw_u64(j, "size", k == 1 ? 0 : (uint64_t)fno.fsize);
        if (strcmp(norm, "/")) { mtime(&fno, mt, sizeof mt); jw_str(j, "mtime", mt); } else jw_null(j, "mtime");
        jw_bool(j, "protected", flag != NULL);
        jw_str(j, "reason", flag);
    }
    unlock_sd();
}

void api_sd_statfs(mgr_req_t *rq, mgr_resp_t *rs)
{
    jw_t *j;
    if (sd_begin(rs)) return;
    if (rq_flag(rq, "exact") && ngfs_exact_free(NULL, NULL) != NG_OK) { sd_io_error(rs, "cannot read the FAT", 0); unlock_sd(); return; }
    sd_cache();
    unlock_sd();
    lock_st();
    j = rs_json(rs, 200);
    jw_str(j, "fs", "FAT32");
    jw_u64(j, "free_bytes", s_free);
    jw_u64(j, "total_bytes", s_total);
    jw_u64(j, "cluster_bytes", s_cluster);
    jw_bool(j, "free_is_estimate", s_est);
    unlock_st();
}

void api_sd_probe(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF], p[NG_PATH_BUF];
    FILINFO fno;
    DIR d;
    int nfiles = 0, subdir = 0, has_mf = 0, has_ckp = 0, mf_valid = 0, k;
    uint32_t mf_crc = 0;
    jw_t *j;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (sd_begin(rs)) return;
    k = sd_kind(norm, &fno);
    mgr_path_fat(norm, fat, sizeof fat);
    if (k == 2) { jw_str(rs_err(rs, 409, "not_a_dir", "path is a file"), "path", norm); goto out; }
    if (k < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    j = rs_json(rs, 200);
    jw_str(j, "path", norm);
    jw_bool(j, "exists", k == 1);
    if (k == 0) { jw_int(j, "nfiles", 0); jw_bool(j, "has_subdir", 0); jw_null(j, "class"); jw_bool(j, "has_mf", 0); jw_null(j, "ckp"); goto out; }
    if (f_opendir(&d, fat) == FR_OK) {
        for (;;) {
            fno.fname[0] = 0;
            if (f_readdir(&d, &fno) != FR_OK || !fno.fname[0]) break;
            if (fno.fattrib & AM_DIR) { subdir = 1; continue; }
            nfiles++;
            if (!strcmp(fno.fname, "NETGD.MF")) has_mf = 1;
            if (!strcmp(fno.fname, "NETGD.CKP")) has_ckp = 1;
        }
        f_closedir(&d);
    }
    jw_int(j, "nfiles", nfiles);
    jw_bool(j, "has_subdir", subdir);
    jw_str(j, "class", ngfs_classify(fat));
    jw_bool(j, "has_mf", has_mf);
    if (has_mf) {
        FIL fp;
        UINT got = 0;
        snprintf(p, sizeof p, "%s/NETGD.MF", fat);
        if (f_open(&fp, p, FA_READ) == FR_OK) {
            FSIZE_t sz = f_size(&fp);
            if (sz <= 32768 && f_read(&fp, s_iobuf, (UINT)sz, &got) == FR_OK && got == sz) {
                static ng_manifest_t m;
                char why[64];
                mf_crc = ng_crc32(0, s_iobuf, got);
                mf_valid = ng_manifest_parse((const char *)s_iobuf, got, &m, why, sizeof why) == 0;
            }
            f_close(&fp);
        }
        jw_hex(j, "mf_crc", mf_crc);
        jw_bool(j, "mf_valid", mf_valid);
    } else {
        jw_null(j, "mf_crc");
        jw_bool(j, "mf_valid", 0);
    }
    if (!has_ckp) jw_null(j, "ckp");
    else {
        ng_ckp_t ck;
        int rc = ngfs_ckp_read(fat, mf_crc, &ck);
        jw_obj(j, "ckp");
        if (rc != 0) jw_int(j, "state", -1);
        else {
            jw_int(j, "state", ck.state);
            jw_int(j, "files_done", ck.files_done);
            jw_u64(j, "offset", ck.offset);
            jw_hex(j, "crc", ck.crc);
            jw_hex(j, "mf_crc", ck.mf_crc);
        }
        jw_end(j);
    }
out:
    unlock_sd();
}

void api_sd_file_get(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF];
    uint64_t off = 0, len = MGR_MAX_RANGE;
    FILINFO fno;
    FIL fp;
    UINT got = 0;
    FRESULT r;
    uint8_t *b;
    int k;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (rq_query_u64(rq, "offset", &off) < 0) { jw_str(rs_err(rs, 400, "bad_param", "offset"), "param", "offset"); return; }
    if (rq_query_u64(rq, "length", &len) < 0) { jw_str(rs_err(rs, 400, "bad_param", "length"), "param", "length"); return; }
    if (len > MGR_MAX_RANGE) len = MGR_MAX_RANGE;
    if (sd_begin(rs)) return;
    k = sd_kind(norm, &fno);
    if (k == 0) { jw_str(rs_err(rs, 404, "not_found", "no such file"), "path", norm); goto out; }
    if (k == 1) { jw_str(rs_err(rs, 409, "is_a_dir", "path is a folder"), "path", norm); goto out; }
    if (k < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    if (off > fno.fsize) { jw_str(rs_err(rs, 400, "bad_param", "offset beyond the end of the file"), "param", "offset"); goto out; }
    if (len > fno.fsize - off) len = fno.fsize - off;
    b = (uint8_t *)malloc((size_t)len + 1);
    if (!b) { rs_err(rs, 500, "internal", "out of memory"); goto out; }
    mgr_path_fat(norm, fat, sizeof fat);
    r = f_open(&fp, fat, FA_READ);
    if (r == FR_OK) r = f_lseek(&fp, (FSIZE_t)off);
    if (r == FR_OK && len) r = f_read(&fp, b, (UINT)len, &got);
    if (r == FR_OK) f_close(&fp);
    if (r != FR_OK || got != len) { free(b); sd_io_error(rs, "read failed", r); goto out; }
    rs_json(rs, 200);
    rs->jw.depth = 0;
    buf_reset(&rs->body);
    rs->ctype = "application/octet-stream";
    rs->bin = b;
    rs->binlen = (uint32_t)len;
    rs_header(rs, "X-CRC32: %08X\r\nX-File-Size: %llu\r\nX-Offset: %llu\r\n", (unsigned)ng_crc32(0, b, (size_t)len),
              (unsigned long long)fno.fsize, (unsigned long long)off);
    rs->quiet = off > 0;                        /* R238: the first range of a read is logged, the rest are not */
out:
    unlock_sd();
}

/* ------------------------------------------------------------------ range upload */

/* R231: a large upload (size >= MGR_PUT_CONTIG_MIN) gets its whole size as ONE run of clusters at offset 0, as the image
   job's files do (ngfs_alloc_file + ngfs_wfile_open's FAT check), and its data goes straight to the card's sectors,
   gathered in up_buf into MGR_PUT_BUF commands.  The FIL path grew the file cluster by cluster: FAT sectors (both
   copies) written and read back between the data writes, and one write command per cluster (FatFs never joins
   clusters), i.e. 4 per 16 KiB range on a 4 KiB-cluster card.  Without a contiguous area (or with a small file) the
   FIL path is kept.  Either way the file is ~NGTMP.$$$ until it is complete and its CRC matches; gathered data that is
   not yet on the card is lost with the RAM upload state, exactly like the upload itself (it never survived a restart). */
#define MGR_PUT_CONTIG_MIN     (1024u * 1024u)
#define MGR_PUT_BUF            (128u * 1024u)       /* 256 sectors = one LBA28 write command (ngblk_write) */
/* The allocation runs inside the first range's request: f_expand + the FAT check cost ~9 one-sector commands per FAT
   sector of the file (128 clusters).  A client that says it waits for it (contig=1: netgd >= R231 gives that range
   180 s) gets up to MGR_PUT_MAX_FATSEC_WAIT and an unlimited search (a whole-FAT rescan when the run table is stale,
   ~21 s on a 128 GB card, as the image job does); any other client (30 s, retries offset 0 on a timeout) only up to
   MGR_PUT_MAX_FATSEC (512 MiB on 32 KiB clusters) and MGR_PUT_FIND_BUDGET FAT sectors of search. */
#define MGR_PUT_MAX_FATSEC     128u
#define MGR_PUT_FIND_BUDGET    1024u
#define MGR_PUT_MAX_FATSEC_WAIT 2048u

static struct {
    int active;
    char path[NG_PATH_BUF];     /* normalized target */
    char fat[NG_PATH_BUF];
    char tmp[NG_PATH_BUF];      /* "0:/dir/~NGTMP.$$$" */
    uint64_t size, have;
    uint32_t crc;
    FIL fp;
    int direct;                 /* 1: contiguous, written by sector (base_lba); fp is not open */
    uint32_t base_lba;
    uint32_t done;              /* bytes on the card (direct): have - done are in up_buf */
} up;

static uint8_t up_buf[MGR_PUT_BUF] __attribute__((aligned(32)));
uint32_t mgr_put_direct_uploads, mgr_put_fil_uploads;    /* which path the uploads took (host tests) */

static int ieq_path(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        char x = *a, y = *b;
        if (x >= 'a' && x <= 'z') x -= 32;
        if (y >= 'a' && y <= 'z') y -= 32;
        if (x != y) return 0;
    }
    return *a == *b;
}

/* unlink_tmp: 1 close and remove ~NGTMP.$$$, 0 close it (it stays: a later upload / the folder's deletion removes it),
   -1 no card I/O at all (the volume is being forgotten).  R233: 0 used to skip the f_close too: a FIL-path upload's
   entry still said 0 bytes / no cluster (FatFs writes it at f_sync), so its whole chain was lost for good, also
   when the tmp was deleted right after (DELETE of the tmp, an image job emptying the folder, a remount) */
void mgr_sd_drop(int unlink_tmp)
{
    if (!up.active) return;
    up.active = 0;
    if (unlink_tmp < 0 || !s_mounted) return;
    if (!up.direct) f_close(&up.fp);
    if (unlink_tmp) sd_unlink_file(up.tmp);
}

void mgr_sd_drop_in(const char *folder)
{
    if (up.active && mgr_path_under(up.path, folder)) mgr_sd_drop(0);
}

/* the tmp path of the folder of norm */
static void tmp_of(const char *norm, char *out, size_t n)
{
    char parent[NG_PATH_BUF], pf[NG_PATH_BUF];
    mgr_path_parent(norm, parent, sizeof parent);
    mgr_path_fat(parent, pf, sizeof pf);
    snprintf(out, n, "%s%s%s", pf, strcmp(parent, "/") ? "/" : "", MGR_TMP_NAME);
}

/* direct: up_buf to the card.  final: also the last partial sector, zero padded (the rest of the cluster is the file's) */
static int up_flush(int final)
{
    uint32_t n = up.have - up.done, secs;
    if (!n) return 0;
    if (!final && n < MGR_PUT_BUF) return 0;
    secs = (n + 511) / 512;
    if (n & 511) memset(up_buf + n, 0, secs * 512 - n);
    if (ngblk_write(up.base_lba + up.done / 512, secs, up_buf)) return (int)FR_DISK_ERR;
    up.done += n;
    return 0;
}

/* bcrc: ng_crc32 of the n bytes (the range's X-CRC32, already checked): folded into the file CRC without a 2nd pass */
static int up_write(const uint8_t *b, uint32_t n, uint32_t bcrc)
{
    UINT bw = 0;
    FRESULT r = FR_OK;
    if (!n) return 0;
    if (up.direct) {
        uint32_t left = n;
        const uint8_t *p = b;
        while (left) {
            uint32_t at = (uint32_t)(up.have - up.done), c = MGR_PUT_BUF - at;
            int rc;
            if (c > left) c = left;
            memcpy(up_buf + at, p, c);
            up.have += c;
            p += c;
            left -= c;
            if ((rc = up_flush(0)) != 0) return rc;
        }
    } else {
        if (f_tell(&up.fp) != up.have) r = f_lseek(&up.fp, (FSIZE_t)up.have);
        if (r == FR_OK) r = f_write(&up.fp, b, n, &bw);
        if (r == FR_OK && bw != n) r = FR_DENIED;
        if (r != FR_OK) return (int)r;
        up.have += n;
    }
    up.crc = ng_crc32_combine(up.crc, bcrc, n);
    return 0;
}

/* offset 0 of a large file: ~NGTMP.$$$ as one run of `size` bytes.  0 = direct path ready, 1 = use the FIL path (no
   contiguous area within the budget, or the FAT check refused it), < 0 = I/O error (FatFs code negated) */
static int up_open_direct(int wait)
{
    static ng_wfile_t w;                        /* g_sd held; a FIL is too big for the worker's stack */
    uint64_t ncl = s_cluster ? (up.size + s_cluster - 1) / s_cluster : 0;
    ng_err_t e;
    int frag = 0;
    if (up.size < MGR_PUT_CONTIG_MIN || !ncl || ncl / 128 + 1 > (wait ? MGR_PUT_MAX_FATSEC_WAIT : MGR_PUT_MAX_FATSEC)) {
        if (up.size >= MGR_PUT_CONTIG_MIN) mgr_log("put: %s too large to allocate in one request: FIL path", up.path);
        return 1;
    }
    ngfs_find_budget = wait ? 0 : MGR_PUT_FIND_BUDGET;
    e = ngfs_alloc_file(up.tmp, (uint32_t)up.size, 0, &frag);
    ngfs_find_budget = 0;
    if (e == NG_E_FRAG) { mgr_log("put: %s no contiguous area found: FIL path", up.path); return 1; }
    if (e != NG_OK) return -(int)FR_DISK_ERR;
    e = ngfs_wfile_open(&w, up.tmp, (uint32_t)up.size, 1);
    if (e != NG_OK) return -(int)FR_DISK_ERR;
    if (!w.contig) {                            /* the FAT does not show one run after all */
        ngfs_wfile_close(&w);
        mgr_log("put: %s not contiguous (%s): FIL path", up.path, w.note ? w.note : "?");
        return sd_unlink_file(up.tmp) == FR_OK ? 1 : -(int)FR_DISK_ERR;    /* give the run back (run table) */
    }
    up.direct = 1;
    up.base_lba = w.base_lba;
    up.done = 0;
    return 0;
}

static void up_finish(mgr_req_t *rq, mgr_resp_t *rs)
{
    FILINFO fno;
    FRESULT r;
    int existed, ok;
    jw_t *j;
    if (rq->has_xfilecrc) {
        uint32_t want = parse_hex32(rq->xfilecrc, &ok);
        if (!ok || want != up.crc) {
            j = rs_err(rs, 422, "file_crc_mismatch", "whole-file CRC does not match X-File-CRC32; upload dropped");
            jw_str(j, "path", up.path);
            jw_hex(j, "expected", want);
            jw_hex(j, "actual", up.crc);
            mgr_sd_drop(1);
            return;
        }
    }
    if (up.direct) {
        /* the file's size and clusters were synced by ngfs_alloc_file at offset 0: only the gathered tail is left */
        r = (FRESULT)up_flush(1);
        if (r != FR_OK) { sd_io_error(rs, "write failed", r); mgr_sd_drop(1); return; }
    } else {
        r = f_sync(&up.fp);
        f_close(&up.fp);
        if (r != FR_OK) { sd_io_error(rs, "sync failed", r); mgr_sd_drop(1); return; }
    }
    existed = f_stat(up.fat, &fno) == FR_OK;
    if (existed && (fno.fattrib & AM_DIR)) {    /* made after this upload's offset 0 */
        jw_str(rs_err(rs, 409, "is_a_dir", "path is a folder"), "path", up.path);
        mgr_sd_drop(1);
        return;
    }
    if (existed) {
        r = (FRESULT)sd_unlink_file(up.fat);
        if (r != FR_OK) { sd_io_error(rs, "cannot remove the old file", r); mgr_sd_drop(1); return; }
    }
    r = f_rename(up.tmp, up.fat);
    if (r != FR_OK) { sd_io_error(rs, "rename of ~NGTMP.$$$ failed", r); up.active = 0; return; }
    up.active = 0;
    sd_cache();
    j = rs_json(rs, existed ? 200 : 201);
    jw_str(j, "path", up.path);
    jw_u64(j, "size", up.size);
    jw_hex(j, "crc32", up.crc);
    jw_bool(j, "complete", 1);
}

void api_sd_file_put(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], parent[NG_PATH_BUF];
    uint64_t off = 0, size = 0;
    int hs, cfg = 0, k, rc;
    uint32_t bcrc;
    FILINFO fno;
    jw_t *j;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (!strcmp(norm, "/") || mgr_path_is_tmp(norm)) { jw_str(rs_err(rs, 400, "bad_path", "reserved or root path"), "path", norm); return; }
    if (rq_query_u64(rq, "offset", &off) < 0) { jw_str(rs_err(rs, 400, "bad_param", "offset"), "param", "offset"); return; }
    hs = rq_query_u64(rq, "size", &size);
    if (hs <= 0) { jw_str(rs_err(rs, 400, hs ? "bad_param" : "bad_request", "size required"), "param", "size"); return; }
    if (size > 0xFFFFFFFFull) { jw_str(rs_err(rs, 400, "bad_param", "size beyond the FAT32 limit"), "param", "size"); return; }
    if (rq->blen > MGR_MAX_RANGE) { jw_u64(rs_err(rs, 413, "too_large", "range larger than 1 MiB"), "max", MGR_MAX_RANGE); return; }
    if (off + rq->blen > size) { jw_str(rs_err(rs, 400, "bad_param", "offset + body length beyond size"), "param", "offset"); return; }
    if (sd_body_crc(rq, rs)) return;
    bcrc = parse_hex32(rq->xcrc, &k);          /* = ng_crc32 of the body (sd_body_crc compared them) */
    if (sd_begin(rs)) return;
    if (off > 0) {
        if (!up.active || !ieq_path(up.path, norm) || up.size != size || up.have != off) {
            j = rs_err(rs, 409, "offset_mismatch", "range does not continue the upload the DC holds");
            /* R233: the held upload's have only for the same path AND size: a resume of a changed file (same name,
               other size) used to get the other upload's have and then failed on it until its retries ran out */
            jw_u64(j, "have", up.active && ieq_path(up.path, norm) && up.size == size ? up.have : 0);
            goto out;
        }
        if ((rc = up_write(rq->body, rq->blen, bcrc)) != 0) { sd_io_error(rs, "write failed", rc); mgr_sd_drop(1); goto out; }
        mgr_session_note_write();
        goto done;
    }
    /* offset 0: a new upload.  G7 (GDEMU.ini): the request waits for the DC's A with its range in RAM and is
       replayed (rq->approved) by the worker; the approval's result is this range's answer (spec 11.2) */
    if (sd_guard(rs, norm, GUARD_WRITE, rq_flag(rq, "force"), &cfg)) goto out;
    mgr_path_parent(norm, parent, sizeof parent);
    k = sd_kind(parent, &fno);
    if (k != 1) { jw_str(rs_err(rs, k == 2 ? 409 : 404, k == 2 ? "not_a_dir" : "not_found", "parent folder does not exist"), "path", parent); goto out; }
    k = sd_kind(norm, &fno);
    if (k == 1) { jw_str(rs_err(rs, 409, "is_a_dir", "path is a folder"), "path", norm); goto out; }
    if (k == 2 && !rq_flag(rq, "overwrite")) { jw_str(rs_err(rs, 409, "exists", "file exists (overwrite=1 replaces it)"), "path", norm); goto out; }
    if (cfg) {
        char prompt[100];
        snprintf(prompt, sizeof prompt, "Write %.60s (%llu bytes)?", norm, (unsigned long long)size);
        if (mgr_need_approval(rq, rs, "sd.put_file", prompt, 0)) goto out;
    }
    sd_cache();
    if (s_free < size + s_cluster) {
        j = rs_err(rs, 507, "no_space", "not enough free space");
        jw_u64(j, "need", size + s_cluster);
        jw_u64(j, "free", s_free);
        goto out;
    }
    mgr_sd_drop(1);
    memset(&up, 0, sizeof up);
    snprintf(up.path, sizeof up.path, "%s", norm);
    mgr_path_fat(norm, up.fat, sizeof up.fat);
    tmp_of(norm, up.tmp, sizeof up.tmp);
    up.size = size;
    {
        FILINFO t;
        FRESULT r;
        if (f_stat(up.tmp, &t) == FR_OK) sd_unlink_file(up.tmp);      /* a leftover of an earlier upload */
        mgr_session_note_write();
        rc = up_open_direct(rq_flag(rq, "contig"));
        if (rc < 0) { sd_io_error(rs, "cannot create ~NGTMP.$$$", -rc); sd_unlink_file(up.tmp); goto out; }
        if (rc > 0) {
            r = f_open(&up.fp, up.tmp, FA_CREATE_ALWAYS | FA_WRITE);
            if (r != FR_OK) { sd_io_error(rs, "cannot create ~NGTMP.$$$", r); goto out; }
            mgr_put_fil_uploads++;
        } else {
            mgr_put_direct_uploads++;
        }
    }
    up.active = 1;
    if ((rc = up_write(rq->body, rq->blen, bcrc)) != 0) { sd_io_error(rs, "write failed", rc); mgr_sd_drop(1); goto out; }
done:
    if (up.have == up.size) { up_finish(rq, rs); goto out; }
    j = rs_json(rs, 200);
    jw_str(j, "path", up.path);
    jw_u64(j, "size", up.size);
    jw_u64(j, "have", up.have);
    jw_bool(j, "complete", 0);
    rs->quiet = off > 0;                        /* R238: offset 0, errors and the last range are still logged */
out:
    unlock_sd();
}

/* ------------------------------------------------------------------ mkdir / rename / delete */

void api_sd_mkdir(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF], parent[NG_PATH_BUF];
    int parents = rq_flag(rq, "parents"), k;
    FILINFO fno;
    FRESULT r;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (mgr_path_is_tmp(norm)) { jw_str(rs_err(rs, 400, "bad_path", "reserved name"), "path", norm); return; }
    if (sd_begin(rs)) return;
    if (sd_guard(rs, norm, GUARD_WRITE, 0, NULL)) goto out;
    k = sd_kind(norm, &fno);
    if (k == 1) {
        if (parents) jw_str(rs_json(rs, 200), "path", norm);
        else jw_str(rs_err(rs, 409, "exists", "folder exists"), "path", norm);
        goto out;
    }
    if (k == 2) { jw_str(rs_err(rs, 409, "exists", "a file has this name"), "path", norm); goto out; }
    mgr_path_fat(norm, fat, sizeof fat);
    mgr_path_parent(norm, parent, sizeof parent);
    if (parents) r = (FRESULT)ngfs_mkdir_p(fat);
    else {
        k = sd_kind(parent, &fno);
        if (k != 1) { jw_str(rs_err(rs, k == 2 ? 409 : 404, k == 2 ? "not_a_dir" : "not_found", "parent folder does not exist"), "path", parent); goto out; }
        r = f_mkdir(fat);
    }
    if (r == FR_NO_PATH) { jw_str(rs_err(rs, 409, "not_a_dir", "a parent is a file"), "path", norm); goto out; }
    if (r != FR_OK) { sd_io_error(rs, "mkdir failed", r); goto out; }
    mgr_session_note_write();
    sd_cache();
    jw_str(rs_json(rs, 201), "path", norm);
out:
    unlock_sd();
}

/* POST /api/sd/selftag?path=/NN[&remove=1] (spec 9.3): the one way the API makes (or removes) NETGD-MGR.TAG, the
   marker of netgd-mgr's own folder.  Everything else refuses the name (guard "tag"), because a tag protects its folder
   from the API for good.  So this route only tags a folder that is netgd-mgr and nothing else, and only after the A
   on the Dreamcast ("allow all this boot" does not skip it):
     - a folder directly under the root, changeable by the guard (not /01, not the mounted image, no 8.3 alias);
     - in it exactly one .cdi whose IP.BIN title is MGR_SELF_TITLE (or MGR_SELF_TITLE_TOOLS: the DC TOOLBOX disc, which
       starts netgd-mgr from its Tools menu), and nothing but name.txt, NETGD.MF and the tag
       itself: no subfolder, no other file, no unfinished image (.NGP / NETGD.CKP);
     - fewer than MGR_SELF_MAX tagged folders on the card (one more would switch every change off).
   remove=1 deletes the tag again (the A too): the folder is an ordinary one afterwards.
   The checks run again after the A (the request is replayed), so what was approved is what is tagged. */
static jw_t *not_mgr(mgr_resp_t *rs, const char *norm, const char *why, const char *msg)
{
    jw_t *j = rs_err(rs, 409, "not_mgr", msg);
    jw_str(j, "path", norm);
    jw_str(j, "why", why);
    return j;
}

void api_sd_selftag(mgr_req_t *rq, mgr_resp_t *rs)
{
    static char tagged[MGR_SELF_MAX][MGR_SELF_PATH];       /* g_sd held */
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF], tagp[NG_PATH_BUF + 16], prompt[100], extra[NG_FNAME_BUF] = "";
    int remove = rq_flag(rq, "remove"), k, ncdi = 0, has_tag = 0, subdir = 0, partial = 0;
    const char *reason = NULL;
    mgr_title_t ti;
    FILINFO fno;
    DIR d;
    FIL fp;
    FRESULT r;
    jw_t *j;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (!norm[1] || strchr(norm + 1, '/')) {
        jw_str(rs_err(rs, 400, "bad_path", "a folder directly under the root (/NAME)"), "path", norm);
        return;
    }
    if (sd_begin(rs)) return;
    k = sd_kind(norm, &fno);
    if (k == 0) { jw_str(rs_err(rs, 404, "not_found", "no such folder"), "path", norm); goto out; }
    if (k < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    if (k != 1) { jw_str(rs_err(rs, 409, "not_a_dir", "not a folder"), "path", norm); goto out; }
    if (mgr_guard_in_busy_folder(norm)) { rs_err(rs, 409, "busy", "an image job is writing this folder"); goto out; }
    mgr_path_fat(norm, fat, sizeof fat);
    snprintf(tagp, sizeof tagp, "%s/%s", fat, MGR_SELF_TAG);
    if (f_opendir(&d, fat) != FR_OK) { sd_io_error(rs, "cannot read the folder", 0); goto out; }
    for (int n = 0; n < 65536; n++) {
        fno.fname[0] = 0;
        if (f_readdir(&d, &fno) != FR_OK) { f_closedir(&d); sd_io_error(rs, "cannot read the folder", 0); goto out; }
        if (!fno.fname[0]) break;
        if (fno.fattrib & AM_DIR) { subdir = 1; snprintf(extra, sizeof extra, "%s", fno.fname); continue; }
        if (ieq_name(fno.fname, MGR_SELF_TAG)) { has_tag = 1; continue; }
        if (ieq_name(fno.fname, "NAME.TXT") || ieq_name(fno.fname, "NETGD.MF")) continue;
        {
            const char *dot = strrchr(fno.fname, '.');
            if (dot && ieq_name(dot, ".CDI")) { ncdi++; continue; }
            if (ieq_name(fno.fname, "NETGD.CKP") || (dot && ieq_name(dot, ".NGP"))) partial = 1;
        }
        if (!extra[0]) snprintf(extra, sizeof extra, "%s", fno.fname);
    }
    f_closedir(&d);
    if (remove) {
        /* /01 never changes; anything else that holds a tag may lose it (also when too many tags switched the
           changes off: taking tags away is the way out of that) */
        if (mgr_path_under(norm, "/01")) {
            j = rs_err(rs, 403, "protected", "protected by the NetGD guard");
            jw_str(j, "path", norm);
            jw_str(j, "reason", "menu");
            goto out;
        }
        if (!has_tag) { j = rs_json(rs, 200); jw_str(j, "path", norm); jw_bool(j, "tagged", 0); jw_bool(j, "changed", 0); goto out; }
        snprintf(prompt, sizeof prompt, "Unprotect %.40s (remove its NETGD-MGR.TAG)?", norm);
        if (mgr_need_approval(rq, rs, "sd.selftag", prompt, 0)) goto out;
        r = f_unlink(tagp);
        if (r != FR_OK) { sd_io_error(rs, "cannot remove the tag", r); goto out; }
        mgr_session_note_write();
        lock_st();
        mgr_guard_remove_self(norm);
        unlock_st();
        sd_cache();
        mgr_log("selftag: %s untagged", norm);
        j = rs_json(rs, 200);
        jw_str(j, "path", norm);
        jw_bool(j, "tagged", 0);
        jw_bool(j, "changed", 1);
        goto out;
    }
    if (has_tag) {                              /* tagged already: nothing to ask, nothing to write */
        j = rs_json(rs, 200);
        jw_str(j, "path", norm);
        jw_bool(j, "tagged", 1);
        jw_bool(j, "changed", 0);
        goto out;
    }
    if (mgr_guard_check(norm, GUARD_REMOVE, &reason) == GUARD_PROTECTED) {
        j = rs_err(rs, 403, "protected", "protected by the NetGD guard");
        jw_str(j, "path", norm);
        jw_str(j, "reason", reason);
        goto out;
    }
    if (subdir || extra[0]) {
        jw_str(not_mgr(rs, norm, partial ? "unfinished" : "extra", partial ? "an unfinished image is in the folder"
                                                                           : "the folder holds something else"),
               "name", extra);
        goto out;
    }
    if (ncdi != 1) { not_mgr(rs, norm, "no_cdi", "the folder must hold exactly one .cdi (netgd-mgr.cdi)"); goto out; }
    if (mgr_title_get(norm, &ti) != 0) { sd_io_error(rs, "cannot read the folder", 0); goto out; }
    if (!ti.has_ipbin || (strcmp(ti.ip_title, MGR_SELF_TITLE) && strcmp(ti.ip_title, MGR_SELF_TITLE_TOOLS))) {
        jw_str(not_mgr(rs, norm, "title", "the .cdi is not netgd-mgr (IP.BIN title)"), "title", ti.has_ipbin ? ti.ip_title : NULL);
        goto out;
    }
    if (mgr_guard_find_tagged(tagged, MGR_SELF_MAX) >= MGR_SELF_MAX) {
        jw_int(not_mgr(rs, norm, "too_many", "too many folders hold NETGD-MGR.TAG already"), "max", MGR_SELF_MAX);
        goto out;
    }
    snprintf(prompt, sizeof prompt, "Protect %.40s as netgd-mgr's own folder (NETGD-MGR.TAG)?", norm);
    if (mgr_need_approval(rq, rs, "sd.selftag", prompt, 0)) goto out;
    r = f_open(&fp, tagp, FA_WRITE | FA_CREATE_NEW);
    if (r == FR_OK) r = f_close(&fp);
    if (r != FR_OK) { sd_io_error(rs, "cannot create the tag", r); goto out; }
    mgr_session_note_write();
    if (g_mgr.mode == MODE_STANDALONE) {        /* G5 from now on (under dcload nothing runs from the card) */
        lock_st();
        mgr_guard_add_self(norm);
        unlock_st();
    }
    sd_cache();
    mgr_log("selftag: %s tagged", norm);
    j = rs_json(rs, 201);
    jw_str(j, "path", norm);
    jw_bool(j, "tagged", 1);
    jw_bool(j, "changed", 1);
    jw_bool(j, "guarded", g_mgr.mode == MODE_STANDALONE);
out:
    unlock_sd();
}

void api_sd_rename(mgr_req_t *rq, mgr_resp_t *rs)
{
    char rf[512], rt[512], from[NG_PATH_BUF], to[NG_PATH_BUF], ff[NG_PATH_BUF], ft[NG_PATH_BUF], parent[NG_PATH_BUF];
    int overwrite = 0, force = 0, cfg1 = 0, cfg2 = 0, kf, kt, kp, same;
    FILINFO fno;
    FRESULT r;
    jw_t *j;
    const char *b = (const char *)rq->body;
    if (!rq->blen || !jr_valid_object(b, rq->blen)) { rs_err(rs, 400, "bad_request", "body must be a JSON object"); return; }
    if (jr_str(b, rq->blen, "from", rf, sizeof rf) != 1) { jw_str(rs_err(rs, 400, "bad_request", "from missing"), "param", "from"); return; }
    if (jr_str(b, rq->blen, "to", rt, sizeof rt) != 1) { jw_str(rs_err(rs, 400, "bad_request", "to missing"), "param", "to"); return; }
    jr_bool(b, rq->blen, "overwrite", &overwrite);
    jr_bool(b, rq->blen, "force", &force);
    if (sd_path_str(rf, rs, from, sizeof from) || sd_path_str(rt, rs, to, sizeof to)) return;
    if (mgr_path_is_tmp(to) || mgr_path_is_tmp(from)) { jw_str(rs_err(rs, 400, "bad_path", "reserved name"), "path", mgr_path_is_tmp(to) ? to : from); return; }
    same = ieq_path(from, to);
    if (!same && mgr_path_under(to, from)) { jw_str(rs_err(rs, 400, "bad_path", "destination inside the source"), "path", to); return; }
    if (sd_begin(rs)) return;
    if (sd_guard(rs, from, GUARD_REMOVE, force, &cfg1)) goto out;
    if (sd_guard(rs, to, GUARD_WRITE, force, &cfg2)) goto out;
    kf = sd_kind(from, &fno);
    if (kf == 0) { jw_str(rs_err(rs, 404, "not_found", "no such file or folder"), "path", from); goto out; }
    if (kf < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    mgr_path_parent(to, parent, sizeof parent);
    kp = sd_kind(parent, &fno);
    if (kp != 1) { jw_str(rs_err(rs, kp == 2 ? 409 : 404, kp == 2 ? "not_a_dir" : "not_found", "destination folder does not exist"), "path", parent); goto out; }
    kt = same ? 0 : sd_kind(to, &fno);
    if (kt != 0) {
        if (!overwrite || kt == 1 || kf == 1) { jw_str(rs_err(rs, 409, "exists", "destination exists"), "path", to); goto out; }
        if (sd_guard(rs, to, GUARD_REMOVE, force, &cfg2)) goto out;
    }
    if (cfg1 || cfg2) {
        char prompt[100];
        snprintf(prompt, sizeof prompt, "Rename %.40s -> %.40s?", from, to);
        if (mgr_need_approval(rq, rs, "sd.rename", prompt, 0)) goto out;
    }
    mgr_path_fat(from, ff, sizeof ff);
    mgr_path_fat(to, ft, sizeof ft);
    if (kt == 2) {
        r = (FRESULT)sd_unlink_file(ft);
        if (r != FR_OK) { sd_io_error(rs, "cannot remove the destination", r); goto out; }
    }
    if (up.active && (ieq_path(up.path, from) || mgr_path_under(up.path, from))) mgr_sd_drop(1);
    r = f_rename(ff, ft);
    if (r != FR_OK) { sd_io_error(rs, "rename failed", r); goto out; }
    mgr_session_note_write();
    j = rs_json(rs, 200);
    jw_str(j, "from", from);
    jw_str(j, "to", to);
out:
    unlock_sd();
}

/* recursive count / delete.  Names are taken BATCH at a time (re-opening the folder) so that nothing is
   deleted while a directory is being read, and the stack stays small. */
#define BATCH 24
typedef struct { uint32_t files, dirs; } cnt_t;

static int count_tree(const char *fat, int depth, cnt_t *c)
{
    DIR *d;
    FILINFO *fno;
    char *child;
    int rc = 0;
    if (depth > 64) return -1;
    d = (DIR *)malloc(sizeof *d);
    fno = (FILINFO *)malloc(sizeof *fno);
    child = (char *)malloc(NG_PATH_BUF);
    if (!d || !fno || !child) { free(d); free(fno); free(child); return -1; }
    if (f_opendir(d, fat) != FR_OK) rc = -1;
    else {
        for (;;) {
            fno->fname[0] = 0;
            if (f_readdir(d, fno) != FR_OK) { rc = -1; break; }
            if (!fno->fname[0]) break;
            if (fno->fattrib & AM_DIR) {
                c->dirs++;
                if (snprintf(child, NG_PATH_BUF, "%s/%s", fat, fno->fname) >= NG_PATH_BUF) { rc = -1; break; }
                if (count_tree(child, depth + 1, c)) { rc = -1; break; }
            } else if (!ieq_name(fno->fname, MGR_TMP_NAME)) {
                c->files++;                     /* a leftover ~NGTMP.$$$ does not make a folder "not empty" */
            }
        }
        f_closedir(d);
    }
    free(d); free(fno); free(child);
    return rc;
}

static int is_desc(const char *n)
{
    const char *e = strrchr(n, '.');
    return e && (ieq_path(e, ".GDI") || ieq_path(e, ".CDI") || ieq_path(e, ".CUE") || ieq_path(e, ".NGP"));
}

/* pass 0: image descriptors, 1: other files, 2: folders */
static int del_tree(const char *fat, int depth, cnt_t *c)
{
    char (*names)[NG_FNAME_BUF];
    char *child;
    int rc = 0;
    if (depth > 64) return -1;
    names = malloc(sizeof(*names) * BATCH);
    child = (char *)malloc(NG_PATH_BUF);
    if (!names || !child) { free(names); free(child); return -1; }
    for (int pass = 0; pass < 3 && !rc; pass++) {
        for (;;) {
            DIR d;
            FILINFO fno;
            int n = 0;
            if (f_opendir(&d, fat) != FR_OK) { rc = -1; break; }
            while (n < BATCH) {
                int isdir;
                fno.fname[0] = 0;
                if (f_readdir(&d, &fno) != FR_OK) { rc = -1; break; }
                if (!fno.fname[0]) break;
                isdir = (fno.fattrib & AM_DIR) != 0;
                if ((pass == 0 && !isdir && is_desc(fno.fname)) || (pass == 1 && !isdir) || (pass == 2 && isdir))
                    snprintf(names[n++], NG_FNAME_BUF, "%s", fno.fname);
            }
            f_closedir(&d);
            if (rc || !n) break;
            for (int i = 0; i < n && !rc; i++) {
                if (snprintf(child, NG_PATH_BUF, "%s/%s", fat, names[i]) >= NG_PATH_BUF) { rc = -1; break; }
                if (pass == 2) rc = del_tree(child, depth + 1, c);
                else if (sd_unlink_file(child) != FR_OK) rc = -1;
                else c->files++;
            }
        }
    }
    if (!rc) {
        if (f_unlink(fat) != FR_OK) rc = -1;
        else c->dirs++;
    }
    free(names);
    free(child);
    return rc;
}

void api_sd_file_delete(mgr_req_t *rq, mgr_resp_t *rs)
{
    char norm[NG_PATH_BUF], fat[NG_PATH_BUF];
    int recursive = rq_flag(rq, "recursive"), cfg = 0, k;
    FILINFO fno;
    cnt_t c = { 0, 0 }, del = { 0, 0 };
    jw_t *j;
    if (sd_path(rq, rs, "path", norm, sizeof norm)) return;
    if (sd_begin(rs)) return;
    if (sd_guard(rs, norm, GUARD_REMOVE, rq_flag(rq, "force"), &cfg)) goto out;
    k = sd_kind(norm, &fno);
    if (k == 0) { jw_str(rs_err(rs, 404, "not_found", "no such file or folder"), "path", norm); goto out; }
    if (k < 0) { sd_io_error(rs, "stat failed", 0); goto out; }
    mgr_path_fat(norm, fat, sizeof fat);
    if (k == 1) {
        if (count_tree(fat, 0, &c)) { sd_io_error(rs, "cannot read the folder", 0); goto out; }
        if (c.files + c.dirs && !recursive) {
            j = rs_err(rs, 409, "not_empty", "folder is not empty (recursive=1 deletes it all)");
            jw_str(j, "path", norm);
            jw_u64(j, "files", c.files + c.dirs);
            goto out;
        }
    }
    if (cfg || c.files + c.dirs > MGR_DELETE_CONFIRM) {
        char prompt[100];
        if (k == 1) snprintf(prompt, sizeof prompt, "Delete %.50s (%u files)?", norm, (unsigned)(c.files + c.dirs));
        else snprintf(prompt, sizeof prompt, "Delete %.70s?", norm);
        if (mgr_need_approval(rq, rs, "sd.delete", prompt, !cfg)) goto out;
    }
    if (up.active && mgr_path_under(up.path, norm)) mgr_sd_drop(1);
    if (up.active && ieq_path(up.tmp + 2, norm)) mgr_sd_drop(0);   /* deleting the upload's own ~NGTMP.$$$ */
    mgr_session_note_write();
    if (k == 2) {
        FRESULT r = (FRESULT)sd_unlink_file(fat);
        if (r != FR_OK) { sd_io_error(rs, "delete failed", r); goto out; }
        del.files = 1;
    } else {
        int rc = del_tree(fat, 0, &del);
        mgr_sd_volume_changed();
        if (rc) { sd_io_error(rs, "recursive delete stopped", 0); goto out; }
    }
    sd_cache();
    j = rs_json(rs, 200);
    jw_str(j, "path", norm);
    jw_obj(j, "deleted");
    jw_u64(j, "files", del.files);
    jw_u64(j, "dirs", del.dirs);
    jw_end(j);
out:
    unlock_sd();
}

/* ------------------------------------------------------------------ verify job */

typedef struct {
    char path[NG_PATH_BUF];
    int has_crc;
    uint32_t crc;
} verify_ctx_t;

static int verify_run(mgr_job_t *jb)
{
    verify_ctx_t *v = (verify_ctx_t *)jb->ctx;
    char fat[NG_PATH_BUF], p[NG_PATH_BUF];
    FILINFO fno;
    mgr_buf_t b;
    jw_t j;
    int k, e;
    buf_init(&b);
    jw_init(&j, &b);
    lock_sd();
    if (!mgr_session_alive()) { mgr_job_fail(jb, "failed", 409, "rearm_needed", "SD session not armed"); goto out; }
    k = sd_kind(v->path, &fno);
    mgr_path_fat(v->path, fat, sizeof fat);
    if (k == 0) { mgr_job_fail(jb, "failed", 404, "not_found", "no such file or folder"); goto out; }
    if (k < 0) { mgr_job_fail(jb, "failed", 500, "io_error", "stat failed"); goto out; }
    jw_obj(&j, NULL);
    jw_str(&j, "path", v->path);
    if (k == 2) {
        uint32_t size = 0, crc = 0;
        int fw;
        lock_st(); jb->total = fno.fsize; unlock_st();
        e = sd_file_crc(fat, &size, &crc, &fw, jb, 0);
        if (e == NG_E_STOP) { mgr_job_fail(jb, "stopped", 0, "stopped", "stopped"); goto out; }
        if (e) { mgr_job_fail(jb, "failed", 500, "io_error", "read failed"); goto out; }
        jw_u64(&j, "size", size);
        jw_hex(&j, "crc32", crc);
        if (v->has_crc) jw_bool(&j, "ok", crc == v->crc); else jw_null(&j, "ok");
    } else {
        static ng_manifest_t m;
        char why[96], ngp[16], fin[16];
        FIL fp;
        UINT got = 0;
        int all = 1;
        uint64_t base = 0;
        snprintf(p, sizeof p, "%s/NETGD.MF", fat);
        if (f_open(&fp, p, FA_READ) != FR_OK) { mgr_job_fail(jb, "failed", 404, "not_found", "no NETGD.MF in this folder"); goto out; }
        if (f_size(&fp) > 32768 || f_read(&fp, s_iobuf, (UINT)f_size(&fp), &got) != FR_OK || got != f_size(&fp)) {
            f_close(&fp);
            mgr_job_fail(jb, "failed", 500, "io_error", "cannot read NETGD.MF");
            goto out;
        }
        f_close(&fp);
        if (ng_manifest_parse((const char *)s_iobuf, got, &m, why, sizeof why)) { mgr_job_fail(jb, "failed", 422, "bad_manifest", why); goto out; }
        ng_manifest_ngp_name(&m, ngp, fin);
        lock_st(); jb->total = m.total_bytes; unlock_st();
        jw_arr(&j, "files");
        for (int i = 0; i < m.nfiles; i++) {
            uint32_t size = 0, crc = 0;
            int fw, ok;
            if (i == m.descriptor) {
                snprintf(p, sizeof p, "%s/%s", fat, fin);
                if (f_stat(p, &fno) != FR_OK) snprintf(p, sizeof p, "%s/%s", fat, ngp);
            } else {
                snprintf(p, sizeof p, "%s/%s", fat, m.files[i].name);
            }
            e = sd_file_crc(p, &size, &crc, &fw, jb, base);
            if (e == NG_E_STOP) { mgr_job_fail(jb, "stopped", 0, "stopped", "stopped"); goto out; }
            ok = e == NG_OK && size == m.files[i].size && crc == m.files[i].crc;
            all &= ok;
            jw_obj(&j, NULL);
            jw_str(&j, "name", m.files[i].name);
            if (e) { jw_null(&j, "size"); jw_null(&j, "crc32"); }
            else { jw_u64(&j, "size", size); jw_hex(&j, "crc32", crc); }
            jw_hex(&j, "expected", m.files[i].crc);
            jw_bool(&j, "ok", ok);
            jw_end(&j);
            base += m.files[i].size;
        }
        jw_end(&j);
        jw_bool(&j, "ok", all);
    }
    jw_end(&j);
    {
        char *s = buf_steal(&b);
        mgr_job_set_result(jb, s);
        free(s);
    }
    lock_st(); jb->done = jb->total; unlock_st();
    mgr_job_set_state(jb, "done");
out:
    unlock_sd();
    buf_free(&b);
    return 0;
}

void api_sd_verify(mgr_req_t *rq, mgr_resp_t *rs)
{
    char raw[512], crcs[24];
    verify_ctx_t *v;
    mgr_job_t *jb;
    jw_t *j;
    const char *b = (const char *)rq->body;
    if (!rq->blen || !jr_valid_object(b, rq->blen)) { rs_err(rs, 400, "bad_request", "body must be a JSON object"); return; }
    if (jr_str(b, rq->blen, "path", raw, sizeof raw) != 1) { jw_str(rs_err(rs, 400, "bad_request", "path missing"), "param", "path"); return; }
    v = (verify_ctx_t *)calloc(1, sizeof *v);
    if (!v) { rs_err(rs, 500, "internal", "out of memory"); return; }
    if (sd_path_str(raw, rs, v->path, sizeof v->path)) { free(v); return; }
    if (jr_str(b, rq->blen, "crc32", crcs, sizeof crcs) == 1) {
        int ok;
        v->crc = parse_hex32(crcs, &ok);
        if (!ok) { free(v); jw_str(rs_err(rs, 400, "bad_param", "crc32 is not 8 hex digits"), "param", "crc32"); return; }
        v->has_crc = 1;
    }
    if (sd_begin(rs)) { free(v); return; }        /* ARM now (spec 5.2), so the job finds the session armed */
    unlock_sd();
    jb = mgr_job_new(JOB_VERIFY);
    if (!jb) { free(v); rs_err(rs, 409, "busy", "job table full"); return; }
    jb->ctx = v;
    jb->run = verify_run;
    mgr_job_start(jb);
    j = rs_json(rs, 202);
    jw_str(j, "pending", "job");
    jw_str(j, "job", jb->id);
    jw_str(j, "kind", "verify");
    jw_str(j, "state", "running");
}
