/* Game image writes (spec 11.3), laid out exactly like netgd-recv (docs/design/bba-sd-write.md 5.2):
   folder -> NETGD.MF -> NETGD.CKP (allocating) -> every file allocated contiguously (ngfs_alloc_file), the
   descriptor as .NGP -> NETGD.CKP (transfer) -> the data, file by file in manifest order, a checkpoint every
   8 MiB -> VERIFY (NetGD's E0 12, or a G1 read-back) -> NETGD.CKP complete -> the .NGP's 3 extension bytes
   rewritten in one sector write -> NETGD.CKP deleted.  The data comes from HTTP ranges (PUT .../data) or, under
   dcload, from /pc/ (POST .../pull, the worker reads 256 KiB at a time like netgd-recv R217). */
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

#define E_FILE_CRC 1000         /* feed(): the finished file's CRC is not the manifest's */

static struct {
    mgr_job_t *jb;              /* the last image job (active while its state is not final) */
    ng_manifest_t m;
    char *mtext;
    size_t mlen;
    char folder[NG_PATH_BUF];   /* "/02" */
    char dir[NG_PATH_BUF];      /* "0:/02" */
    char ngp[16], fin[16];
    char *src[NG_MAX_FILES];    /* "/pc/..." or NULL (http) */
    uint64_t have[NG_MAX_FILES];
    int next;
    uint32_t crc;               /* running CRC of files[next] */
    ng_ckp_t ck;
    int contig, resumed, fragmented, verify;
    ng_wfile_t w;
    int wopen;
    uint32_t refused_base;
} im;

static int final_state(const char *s)
{
    return !strcmp(s, "complete") || !strcmp(s, "stopped") || !strcmp(s, "failed");
}

static int active(void) { return im.jb && !final_state(im.jb->state); }

static void file_path(int i, char *out, size_t n)
{
    snprintf(out, n, "%s/%s", im.dir, i == im.m.descriptor ? im.ngp : im.m.files[i].name);
}

static void set_state(const char *st)
{
    mgr_job_set_state(im.jb, st);
    if (final_state(st)) mgr_guard_set_busy_folder(NULL);
}

static void fail(const char *state, const char *code, const char *msg)
{
    if (im.wopen) { im.w.open = 0; im.wopen = 0; }     /* the FIL is dropped without I/O */
    mgr_job_fail(im.jb, state, 0, code, msg);
    mgr_guard_set_busy_folder(NULL);
}

static void progress(void)
{
    uint64_t d = 0;
    for (int i = 0; i < im.m.nfiles; i++) d += im.have[i];
    lock_st();
    im.jb->done = d;
    unlock_st();
}

static void image_json(mgr_job_t *jb, jw_t *j)
{
    if (jb != im.jb) return;
    jw_str(j, "folder", im.folder);
    jw_bool(j, "resumed", im.resumed);
    jw_bool(j, "fragmented", im.fragmented);
    if (im.next < im.m.nfiles) jw_int(j, "next", im.next); else jw_null(j, "next");
    jw_arr(j, "files");
    for (int i = 0; i < im.m.nfiles; i++) {
        jw_obj(j, NULL);
        jw_int(j, "index", i);
        jw_str(j, "name", im.m.files[i].name);
        jw_u64(j, "size", im.m.files[i].size);
        jw_hex(j, "crc32", im.m.files[i].crc);
        jw_str(j, "src", im.src[i] ? "pc" : "http");
        jw_u64(j, "have", im.have[i]);
        jw_bool(j, "done", im.have[i] == im.m.files[i].size && i < im.next);
        jw_bool(j, "contiguous", !im.fragmented);
        jw_end(j);
    }
    jw_end(j);
}

/* open files[next] for writing, skipping (and finishing) empty files; state "written" after the last */
static ng_err_t open_next(void)
{
    char path[NG_PATH_BUF];
    ng_err_t e;
    while (im.next < im.m.nfiles) {
        const ng_mfile_t *f = &im.m.files[im.next];
        if (f->size == 0) {
            if (f->crc != 0) return (ng_err_t)E_FILE_CRC;
            im.next++;
            im.ck.state = CKP_TRANSFER; im.ck.files_done = (uint16_t)im.next; im.ck.offset = 0; im.ck.crc = 0;
            if ((e = ngfs_ckp_write(&im.ck)) != NG_OK) return e;
            continue;
        }
        file_path(im.next, path, sizeof path);
        e = ngfs_wfile_open(&im.w, path, f->size, im.contig);
        if (e) return e;
        im.wopen = 1;
        if (im.w.note) mgr_log("image: file %d slow path: %s", im.next, im.w.note);
        return NG_OK;
    }
    set_state("written");
    return NG_OK;
}

/* n bytes for files[next] at have[next]: written in pieces that stop at the 8 MiB checkpoints.  has_bcrc: bcrc is
   ng_crc32 of the n bytes (a range's checked X-CRC32); a range written in one piece then folds it into the file CRC
   (ng_crc32_combine) instead of reading the bytes a second time (R231) */
static int feed(const uint8_t *b, uint32_t n, int has_bcrc, uint32_t bcrc)
{
    int i = im.next;
    const ng_mfile_t *f = &im.m.files[i];
    const uint32_t n0 = n;                      /* c == n0: the whole range in one piece */
    ng_err_t e;
    while (n) {
        uint64_t pos = im.have[i], bound = (pos / MGR_CKP_BYTES + 1) * MGR_CKP_BYTES;
        uint32_t c = n;
        if (c > bound - pos) c = (uint32_t)(bound - pos);
        e = ngfs_wfile_write(&im.w, (uint32_t)pos, b, c);
        if (e) return e;
        im.crc = has_bcrc && c == n0 ? ng_crc32_combine(im.crc, bcrc, c) : ng_crc32(im.crc, b, c);
        lock_st();
        im.have[i] = pos + c;
        unlock_st();
        b += c;
        n -= c;
        if (im.have[i] < f->size && im.have[i] % MGR_CKP_BYTES == 0) {
            im.ck.state = CKP_TRANSFER; im.ck.files_done = (uint16_t)i; im.ck.offset = im.have[i]; im.ck.crc = im.crc;
            if ((e = ngfs_ckp_write(&im.ck)) != NG_OK) return e;
        }
    }
    progress();
    if (im.have[i] < f->size) return 0;
    /* the file is complete */
    e = ngfs_wfile_close(&im.w);
    im.wopen = 0;
    if (e) return e;
    if (im.crc != f->crc) {
        lock_st();
        im.have[i] = 0;
        unlock_st();
        im.crc = 0;
        im.ck.state = CKP_TRANSFER; im.ck.files_done = (uint16_t)i; im.ck.offset = 0; im.ck.crc = 0;
        ngfs_ckp_write(&im.ck);
        progress();
        /* reopen it for the next attempt from 0 */
        {
            char path[NG_PATH_BUF];
            file_path(i, path, sizeof path);
            if (ngfs_wfile_open(&im.w, path, f->size, im.contig) == NG_OK) im.wopen = 1;
        }
        return E_FILE_CRC;
    }
    mgr_log("image: file %d %s size=%u crc=%08X", i, f->name, (unsigned)f->size, (unsigned)im.crc);
    im.next = i + 1;
    im.crc = 0;
    im.ck.state = CKP_TRANSFER; im.ck.files_done = (uint16_t)im.next; im.ck.offset = 0; im.ck.crc = 0;
    if ((e = ngfs_ckp_write(&im.ck)) != NG_OK) return e;
    return open_next();
}

static const char *err_code(int e)
{
    switch (e) {
    case NG_E_NOSPC: return "no_space";
    case NG_E_FRAG: return "fragmented";
    case NG_E_EXIST: return "exists";
    case NG_E_NOENT: return "not_found";
    case NG_E_PROTECTED: return "protected";
    case E_FILE_CRC: return "file_crc_mismatch";
    default: return "io_error";
    }
}

static int err_status(int e)
{
    switch (e) {
    case NG_E_NOSPC: return 507;
    case NG_E_FRAG: case NG_E_EXIST: return 409;
    case NG_E_NOENT: return 404;
    case NG_E_PROTECTED: return 403;
    case E_FILE_CRC: return 422;
    default: return 500;
    }
}

static void free_src(void)
{
    for (int i = 0; i < NG_MAX_FILES; i++) { free(im.src[i]); im.src[i] = NULL; }
    free(im.mtext);
    im.mtext = NULL;
}

/* ------------------------------------------------------------------ begin */

typedef struct { int n, bad, pc; char why[80]; } src_parse_t;

static int src_cb(void *ctx, int i, const char *s)
{
    src_parse_t *p = (src_parse_t *)ctx;
    if (i >= NG_MAX_FILES) { snprintf(p->why, sizeof p->why, "too many sources"); p->bad = 1; return 1; }
    if (!strcmp(s, "http")) { im.src[i] = NULL; }
    else if (!strncmp(s, "pc:/pc/", 7) && strlen(s) < 200 && !strstr(s, "..")) {
        im.src[i] = strdup(s + 3);
        if (!im.src[i]) { p->bad = 1; return 1; }
        p->pc = 1;
    } else {
        snprintf(p->why, sizeof p->why, "source %d must be \"http\" or \"pc:/pc/...\"", i);
        p->bad = 1;
        return 1;
    }
    p->n = i + 1;
    return 0;
}

static void begin_fail(mgr_resp_t *rs, int e, const char *msg)
{
    rs_err(rs, err_status(e), err_code(e), msg);
}

static void image_cancel(mgr_job_t *jb)
{
    if (jb != im.jb) { mgr_job_set_state(jb, "stopped"); return; }
    if (im.wopen) { ngfs_wfile_close(&im.w); im.wopen = 0; }
    fail("stopped", "stopped", "stopped by DELETE /api/jobs");
}

void mgr_image_lost(void)
{
    if (!active()) return;
    if (im.jb->running || im.jb->queued) return;        /* the worker sees the failed I/O itself */
    fail("stopped", "rearm_needed", "the SD session was lost or ended; resume with POST /api/sd/image");
}

void api_image_begin(mgr_req_t *rq, mgr_resp_t *rs)
{
    enum { A_NEW, A_INPLACE, A_CONTINUE, A_COMPLETE } action;
    char mode[16];
    const char *b = (const char *)rq->body;
    char why[128] = "", path[NG_PATH_BUF], busy[8];
    char *mtext = NULL;
    size_t mlen = 0;
    int allow_frag = 0, k, rc, status;
    src_parse_t sp;
    ng_probe_t pr;
    ng_err_t e;
    FILINFO fno;
    mgr_job_t *jb;
    uint64_t need, free_b = 0, tot_b = 0, reclaim = 0;
    uint32_t cb = 0;

    if (!rq->blen || !jr_valid_object(b, rq->blen)) { rs_err(rs, 400, "bad_request", "body must be a JSON object"); return; }
    if (jr_str_alloc(b, rq->blen, "manifest", &mtext, &mlen) != 1) { jw_str(rs_err(rs, 400, "bad_request", "manifest missing"), "param", "manifest"); return; }
    rc = jr_str(b, rq->blen, "mode", mode, sizeof mode);
    if (rc == 0) strcpy(mode, "resume");
    if (rc < 0 || (strcmp(mode, "new") && strcmp(mode, "resume") && strcmp(mode, "overwrite"))) {
        free(mtext);
        jw_str(rs_err(rs, 400, "bad_param", "mode must be new, resume or overwrite"), "param", "mode");
        return;
    }
    jr_bool(b, rq->blen, "allow_fragmented", &allow_frag);
    if (mgr_check_busy(rs)) { free(mtext); return; }
    lock_sd();
    if (active()) {
        snprintf(busy, sizeof busy, "%s", im.jb->id);
        jw_str(rs_err(rs, 409, "busy", "an image job is not finished (DELETE /api/jobs/{id} stops it)"), "job", busy);
        free(mtext);
        goto out;
    }
    if (mgr_session_ensure(rs)) { free(mtext); goto out; }
    /* parse into the shared state (no job is active) */
    free_src();
    memset(im.have, 0, sizeof im.have);
    if (ng_manifest_parse(mtext, mlen, &im.m, why, sizeof why)) { free(mtext); rs_err(rs, 422, "bad_manifest", why); goto out; }
    im.mtext = mtext;
    im.mlen = mlen;
    memset(&sp, 0, sizeof sp);
    rc = jr_strs(b, rq->blen, "sources", src_cb, &sp);
    if (rc < 0 || sp.bad) { jw_str(rs_err(rs, 400, "bad_param", sp.why[0] ? sp.why : "sources must be an array of strings"), "param", "sources"); goto out; }
    if (rc > 0 && sp.n != im.m.nfiles) { jw_str(rs_err(rs, 400, "bad_param", "sources must have one entry per manifest file"), "param", "sources"); goto out; }
    if (sp.pc && g_mgr.mode != MODE_DCLOAD) { rs_err(rs, 409, "no_dcload", "pc: sources need netgd-mgr started under dcload-ip"); goto out; }
    if (sp.pc && !g_mgr.pc_sources) { rs_err(rs, 409, "no_dcload", "pc: sources are off (pc_sources false: the DC's network stack owns the BBA); use http"); goto out; }
    snprintf(im.folder, sizeof im.folder, "/%s", im.m.image);
    mgr_path_fat(im.folder, im.dir, sizeof im.dir);
    if (sd_guard(rs, im.folder, GUARD_WRITE, 0, NULL)) goto out;
    for (int i = 0; i < im.m.nfiles; i++) {     /* nor through an image: the tag would protect the folder for good */
        char fp[NG_PATH_BUF];
        const char *r = NULL;
        snprintf(fp, sizeof fp, "/%s", im.m.files[i].name);
        if (mgr_guard_check(fp, GUARD_WRITE, &r) == GUARD_PROTECTED && r && !strcmp(r, "tag")) {
            jw_t *j = rs_err(rs, 403, "protected", "NETGD-MGR.TAG is not written through the API");
            jw_str(j, "path", im.folder);
            jw_str(j, "reason", "tag");
            goto out;
        }
    }
    if (ngfs_protected(im.m.image)) {
        jw_t *j = rs_err(rs, 403, "protected", "protected folder (GDEMU.CFG default or 01)");
        jw_str(j, "path", im.folder);
        jw_str(j, "reason", "mounted");
        goto out;
    }
    if (mgr_sd_remount_if_needed()) { rs_err(rs, 500, "io_error", "remount failed"); goto out; }
    k = sd_kind(im.folder, &fno);
    if (k == 2) { jw_str(rs_err(rs, 409, "exists", "a file has the folder's name"), "path", im.folder); goto out; }
    ng_manifest_ngp_name(&im.m, im.ngp, im.fin);
    memset(&im.ck, 0, sizeof im.ck);
    im.ck.mf_crc = im.m.crc;
    im.resumed = im.fragmented = 0;
    e = ngfs_probe(im.dir, &im.m, &pr);
    if (e) { begin_fail(rs, e, "cannot read the target folder"); goto out; }
    /* what to do: netgd-recv recv_core.c put_body, step 1 */
    if (!pr.exists) action = A_NEW;
    else if (!strcmp(mode, "new")) {
        if (pr.nfiles || pr.has_subdir) { jw_str(rs_err(rs, 409, "exists", "folder is not empty (mode resume or overwrite)"), "path", im.folder); goto out; }
        action = A_INPLACE;
    } else if (!strcmp(mode, "overwrite")) {
        if (pr.has_subdir) { jw_str(rs_err(rs, 409, "exists", "folder has sub-folders"), "path", im.folder); goto out; }
        action = A_INPLACE;
    } else if (!pr.has_mf) {
        if (pr.nfiles || pr.has_subdir) { jw_str(rs_err(rs, 409, "exists", "folder holds something that is not a netgd image"), "path", im.folder); goto out; }
        action = A_INPLACE;
    } else if (!pr.mf_matches && !pr.mf_valid && pr.ckp == 0 && !pr.has_image_ext) {
        action = A_INPLACE;                 /* a torn NETGD.MF of ours */
    } else if (!pr.mf_matches) {
        jw_str(rs_err(rs, 409, "exists", "a different image (other manifest) is in this folder"), "path", im.folder); goto out;
    } else if (pr.has_subdir) {
        jw_str(rs_err(rs, 409, "exists", "folder has sub-folders"), "path", im.folder); goto out;
    } else if (pr.ckp == 0) {
        action = pr.has_final ? A_COMPLETE : A_INPLACE;
    } else if (pr.ckp == CKP_TRANSFER || pr.ckp == CKP_COMPLETE) {
        int n = im.m.nfiles;
        int ok = pr.ck.files_done <= n && (pr.ck.offset % 512) == 0 &&
                 (pr.ck.files_done == n ? pr.ck.offset == 0 :
                  (pr.ck.offset < im.m.files[pr.ck.files_done].size ||
                   (pr.ck.offset == 0 && im.m.files[pr.ck.files_done].size == 0)));
        action = A_CONTINUE;
        for (int i = 0; ok && i < n; i++) {
            uint32_t sz;
            int have;
            if (i == im.m.descriptor) {
                snprintf(path, sizeof path, "%s/%s", im.dir, im.ngp);
                have = ngfs_stat_size(path, &sz) == 0;
                if (!have && pr.ckp == CKP_COMPLETE) {
                    snprintf(path, sizeof path, "%s/%s", im.dir, im.fin);
                    have = ngfs_stat_size(path, &sz) == 0;
                }
            } else {
                snprintf(path, sizeof path, "%s/%s", im.dir, im.m.files[i].name);
                have = ngfs_stat_size(path, &sz) == 0;
            }
            if (!have || sz != im.m.files[i].size) ok = 0;
        }
        if (!ok) action = A_INPLACE;
        else im.ck = pr.ck;
    } else {
        action = A_INPLACE;                 /* allocation cut, or an unreadable checkpoint */
    }

    /* an in-place (re)write empties the folder first.  A folder with more than MGR_DELETE_CONFIRM files is not
       emptied here: DELETE ...?recursive=1 does that, with the DC's A (G8) */
    if (action == A_INPLACE && pr.nfiles > MGR_DELETE_CONFIRM) {
        jw_t *j = rs_err(rs, 409, "exists", "the folder holds too many files to be emptied by an image write; delete it first");
        jw_str(j, "path", im.folder);
        jw_int(j, "files", pr.nfiles);
        goto out;
    }
    jb = mgr_job_new(JOB_IMAGE);
    if (!jb) { rs_err(rs, 409, "busy", "job table full"); goto out; }
    im.jb = jb;
    jb->json = image_json;
    jb->cancel = image_cancel;
    jb->total = im.m.total_bytes;
    im.verify = 1;
    im.wopen = 0;
    im.next = 0;
    im.crc = 0;
    status = 200;

    if (action == A_COMPLETE) {
        for (int i = 0; i < im.m.nfiles; i++) im.have[i] = im.m.files[i].size;
        im.next = im.m.nfiles;
        im.resumed = 1;
        progress();
        mgr_job_set_result(jb, NULL);
        {
            char r[160];
            snprintf(r, sizeof r, "{\"folder\":\"%s\",\"files\":%d,\"bytes\":%llu,\"verified\":false}", im.folder, im.m.nfiles,
                     (unsigned long long)im.m.total_bytes);
            mgr_job_set_result(jb, r);
        }
        set_state("complete");
        goto reply;
    }

    if (action == A_NEW || action == A_INPLACE) {
        if (pr.ckp == CKP_ALLOCATING || pr.ckp == -1) ngfs_exact_free(NULL, NULL);   /* FSInfo may count a cut run as free */
        ngfs_statfs(&free_b, &tot_b, &cb);
        need = (uint64_t)8 * cb;
        for (int i = 0; i < im.m.nfiles; i++) need += ((uint64_t)im.m.files[i].size + cb - 1) / cb * cb;
        if (action == A_INPLACE) reclaim = ngfs_dir_bytes(im.dir);
        if (ngfs_free_is_estimate() && free_b + reclaim < need + MGR_SPACE_MARGIN + (1024ull << 20)) {
            ngfs_exact_free(NULL, NULL);
            ngfs_statfs(&free_b, &tot_b, &cb);
        }
        if (free_b + reclaim < need + MGR_SPACE_MARGIN) {
            jw_t *j = rs_err(rs, 507, "no_space", "not enough free space on the card");
            jw_u64(j, "need", need + MGR_SPACE_MARGIN);
            jw_u64(j, "free", free_b + reclaim);
            fail("failed", "no_space", "not enough free space");
            goto out;
        }
        mgr_session_note_write();
        /* R231: a plain upload into this folder writes its ~NGTMP.$$$ by sector: forget it before its clusters are freed */
        mgr_sd_drop_in(im.folder);
        if (action == A_INPLACE) e = ngfs_delete_contents(im.dir);
        else e = ngfs_map((FRESULT)ngfs_mkdir_p(im.dir));
        if (e) { begin_fail(rs, e, "cannot prepare the folder"); fail("failed", err_code(e), "cannot prepare the folder"); goto out; }
        if ((e = ngfs_write_mf(im.dir, im.mtext, im.mlen)) != NG_OK) goto alloc_fail;
        im.ck.state = CKP_ALLOCATING;
        if ((e = ngfs_ckp_create(im.dir, &im.ck)) != NG_OK) goto alloc_fail;
        for (int i = 0; i < im.m.nfiles; i++) {
            int frag = 0;
            file_path(i, path, sizeof path);
            e = ngfs_alloc_file(path, im.m.files[i].size, allow_frag, &frag);
            if (e) goto alloc_fail;
            if (frag) im.ck.flags |= CKP_FL_FRAG;
        }
        im.ck.state = CKP_TRANSFER;
        if ((e = ngfs_ckp_write(&im.ck)) != NG_OK) goto alloc_fail;
        status = 201;
    } else {
        e = ngfs_ckp_open(im.dir);
        if (e) goto alloc_fail;
        im.resumed = 1;
        for (int i = 0; i < im.ck.files_done && i < im.m.nfiles; i++) im.have[i] = im.m.files[i].size;
        if (im.ck.files_done < im.m.nfiles) im.have[im.ck.files_done] = im.ck.offset;
        im.crc = im.ck.crc;
    }
    im.fragmented = (im.ck.flags & CKP_FL_FRAG) != 0;
    im.contig = !im.fragmented;
    im.next = im.ck.files_done;
    mgr_session_refused_base(&im.refused_base);
    mgr_guard_set_busy_folder(im.folder);
    progress();
    if (im.next >= im.m.nfiles) set_state("written");
    else {
        e = open_next();
        if (e) goto alloc_fail;
    }
    sd_cache();
reply:
    lock_st();
    mgr_job_json(jb, rs_json(rs, status));
    unlock_st();
out:
    unlock_sd();
    return;
alloc_fail:
    sd_cache();
    begin_fail(rs, e, e == NG_E_FRAG ? "no contiguous free area for a file (allow_fragmented)" : "cannot allocate the image");
    fail("failed", err_code(e), "allocation failed");
    unlock_sd();
}

/* ------------------------------------------------------------------ data / pull / commit */

static mgr_job_t *job_of(mgr_req_t *rq, mgr_resp_t *rs)
{
    if (!im.jb || strcmp(im.jb->id, rq->seg[3])) {
        lock_st();
        if (mgr_job_find(rq->seg[3])) {
            unlock_st();
            jw_str(rs_err(rs, 409, "job_state", "this image job is finished"), "state", "stopped");
        } else {
            unlock_st();
            rs_err(rs, 404, "not_found", "no such image job");
        }
        return NULL;
    }
    return im.jb;
}

void api_image_data(mgr_req_t *rq, mgr_resp_t *rs)
{
    uint64_t idx = 0, off = 0;
    mgr_job_t *jb;
    int e;
    if (rq_query_u64(rq, "index", &idx) != 1) { jw_str(rs_err(rs, 400, "bad_param", "index required"), "param", "index"); return; }
    if (rq_query_u64(rq, "offset", &off) != 1) { jw_str(rs_err(rs, 400, "bad_param", "offset required"), "param", "offset"); return; }
    if (rq->blen > MGR_MAX_RANGE) { jw_u64(rs_err(rs, 413, "too_large", "range larger than 1 MiB"), "max", MGR_MAX_RANGE); return; }
    if (sd_body_crc(rq, rs)) return;
    if (sd_begin(rs)) return;
    if (!(jb = job_of(rq, rs))) goto out;
    if (strcmp(jb->state, "transfer")) { jw_str(rs_err(rs, 409, "job_state", "the job does not take data now"), "state", jb->state); goto out; }
    if (idx != (uint64_t)im.next || off != im.have[im.next]) {
        jw_t *j = rs_err(rs, 409, "offset_mismatch", "range is not where the image job is");
        jw_int(j, "index", im.next);
        jw_u64(j, "have", im.have[im.next]);
        goto out;
    }
    if (off + rq->blen > im.m.files[im.next].size || (rq->blen % 512 && off + rq->blen != im.m.files[im.next].size)) {
        jw_str(rs_err(rs, 400, "bad_param", "range must be a multiple of 512 bytes (except the end) inside the file"), "param", "offset");
        goto out;
    }
    if (!rq->blen) { jw_str(rs_err(rs, 400, "bad_param", "empty range"), "param", "offset"); goto out; }
    if (im.src[im.next]) { jw_str(rs_err(rs, 409, "job_state", "this file comes from /pc/: POST .../pull"), "state", jb->state); goto out; }
    mgr_session_note_write();
    {
        int ok;
        uint32_t bcrc = parse_hex32(rq->xcrc, &ok);     /* sd_body_crc compared it with the body */
        e = feed(rq->body, rq->blen, ok, bcrc);
    }
    if (e == E_FILE_CRC) {
        jw_t *j = rs_err(rs, 422, "file_crc_mismatch", "the file's CRC does not match the manifest; send it again from 0");
        jw_int(j, "index", (int)idx);
        goto out;
    }
    if (e) {
        sd_io_error(rs, "write to the card failed", e);
        fail("stopped", "io_error", "write to the card failed");
        goto out;
    }
    lock_st();
    mgr_job_json(jb, rs_json(rs, 200));
    unlock_st();
    rs->quiet = off > 0 && im.have[idx] < im.m.files[idx].size;      /* R238: a file's first and last range are logged */
out:
    unlock_sd();
}

#define PC_SKIP_MAX 0x7FFFFFFFu

static int pull_run(mgr_job_t *jb)
{
    uint8_t *buf = sd_iobuf();
    lock_sd();
    while (im.next < im.m.nfiles && im.src[im.next] && !strcmp(jb->state, "pulling")) {
        int i = im.next, fd, e = 0;
        uint64_t pos = im.have[i], size = im.m.files[i].size;
        if (!mgr_session_alive()) { fail("stopped", "stopped", "SD session lost"); goto out; }
        fd = mgr_pc_open(im.src[i]);
        if (fd < 0) { fail("stopped", "src_io", "cannot open the /pc/ source"); goto out; }
        /* dcload's lseek takes a signed 32-bit offset: past 2 GiB, read and discard (netgd-recv R218) */
        if (pos) {
            uint64_t skip = pos;
            if (mgr_pc_seek(fd, (uint32_t)(pos > PC_SKIP_MAX ? PC_SKIP_MAX : pos))) { mgr_pc_close(fd); fail("stopped", "src_io", "seek failed"); goto out; }
            skip = pos > PC_SKIP_MAX ? pos - PC_SKIP_MAX : 0;
            while (skip) {
                uint32_t c = skip > SD_IOBUF_BYTES ? SD_IOBUF_BYTES : (uint32_t)skip;
                if (mgr_pc_read(fd, buf, c) != (int32_t)c) { mgr_pc_close(fd); fail("stopped", "src_io", "short read while skipping"); goto out; }
                skip -= c;
            }
        }
        while (im.next == i && im.have[i] < size) {
            uint32_t want = (uint32_t)(size - im.have[i] > SD_IOBUF_BYTES ? SD_IOBUF_BYTES : size - im.have[i]), got = 0;
            if (jb->stop) { mgr_pc_close(fd); fail("stopped", "stopped", "stopped"); goto out; }
            while (got < want) {
                int32_t r = mgr_pc_read(fd, buf + got, want - got);
                if (r <= 0) break;
                got += (uint32_t)r;
            }
            if (got != want) { mgr_pc_close(fd); fail("stopped", "src_io", "short read from the /pc/ source"); goto out; }
            e = feed(buf, got, 0, 0);
            if (e) break;
        }
        mgr_pc_close(fd);
        mgr_session_note_write();
        if (e == E_FILE_CRC) {
            fail("stopped", "file_crc_mismatch", "a /pc/ file's CRC does not match the manifest");
            goto out;
        }
        if (e) { fail("stopped", "io_error", "write to the card failed"); goto out; }
    }
    if (!strcmp(jb->state, "pulling")) set_state(im.next >= im.m.nfiles ? "written" : "transfer");
out:
    sd_cache();
    unlock_sd();
    return 0;
}

void api_image_pull(mgr_req_t *rq, mgr_resp_t *rs)
{
    mgr_job_t *jb;
    jw_t *j;
    if (sd_begin(rs)) return;
    if (!(jb = job_of(rq, rs))) goto out;
    if (g_mgr.mode != MODE_DCLOAD || !g_mgr.pc_sources) { rs_err(rs, 409, "no_dcload", "not running under dcload, or pc_sources false"); goto out; }
    if (strcmp(jb->state, "transfer") || im.next >= im.m.nfiles || !im.src[im.next]) {
        jw_str(rs_err(rs, 409, "job_state", "the next file is not a pc: source"), "state", jb->state);
        goto out;
    }
    jb->run = pull_run;
    set_state("pulling");
    mgr_job_start(jb);
    j = rs_json(rs, 202);
    jw_str(j, "pending", "job");
    jw_str(j, "job", jb->id);
    jw_str(j, "kind", "image");
    jw_str(j, "state", "pulling");
out:
    unlock_sd();
}

static int commit_run(mgr_job_t *jb)
{
    char path[NG_PATH_BUF], r[200];
    ng_err_t e;
    lock_sd();
    if (!mgr_session_alive()) { fail("stopped", "stopped", "SD session lost"); goto out; }
    if (im.verify) {
        uint64_t base = 0;
        uint32_t refused;
        lock_st(); jb->done = 0; unlock_st();
        for (int i = 0; i < im.m.nfiles; i++) {
            uint32_t size = 0, crc = 0;
            int fw;
            FILINFO fno;
            file_path(i, path, sizeof path);
            if (i == im.m.descriptor && f_stat(path, &fno) != FR_OK) snprintf(path, sizeof path, "%s/%s", im.dir, im.fin);
            e = (ng_err_t)sd_file_crc(path, &size, &crc, &fw, jb, base);
            if (e == NG_E_STOP) { fail("stopped", "stopped", "stopped"); goto out; }
            if (e || size != im.m.files[i].size || crc != im.m.files[i].crc) {
                im.ck.state = CKP_TRANSFER; im.ck.files_done = (uint16_t)i; im.ck.offset = 0; im.ck.crc = 0;
                ngfs_ckp_write(&im.ck);
                snprintf(r, sizeof r, "file %d (%s) does not verify%s", i, im.m.files[i].name, e ? " (read error)" : "");
                fail("failed", "verify_mismatch", r);
                goto out;
            }
            base += im.m.files[i].size;
        }
        if (mgr_session_refused_base(&refused) != 0 || refused != im.refused_base) {
            fail("failed", "verify_mismatch", "NetGD refused writes to protected sectors during this image");
            goto out;
        }
    }
    /* commit (bba-sd-write.md 5.2 step 5) */
    im.ck.state = CKP_COMPLETE; im.ck.files_done = (uint16_t)im.m.nfiles; im.ck.offset = 0; im.ck.crc = 0;
    if ((e = ngfs_ckp_write(&im.ck)) != NG_OK) { fail("failed", "io_error", "checkpoint write failed"); goto out; }
    snprintf(path, sizeof path, "%s/%s", im.dir, im.ngp);
    {
        FILINFO fno;
        if (f_stat(path, &fno) == FR_OK) {
            e = ngfs_commit_ext(path, "NGP", ng_manifest_ext(&im.m));
            if (e) { fail("failed", "io_error", "commit (extension rewrite) failed"); goto out; }
        }
    }
    if ((e = ngfs_ckp_delete(im.dir)) != NG_OK) { fail("failed", "io_error", "cannot delete NETGD.CKP"); goto out; }
    ngdev_flush();
    mgr_session_note_write();
    snprintf(r, sizeof r, "{\"folder\":\"%s\",\"files\":%d,\"bytes\":%llu,\"verified\":%s}", im.folder, im.m.nfiles,
             (unsigned long long)im.m.total_bytes, im.verify ? "true" : "false");
    mgr_job_set_result(jb, r);
    lock_st(); jb->done = jb->total; unlock_st();
    set_state("complete");
    mgr_log("image %s complete", im.folder);
out:
    sd_cache();
    unlock_sd();
    return 0;
}

void api_image_commit(mgr_req_t *rq, mgr_resp_t *rs)
{
    mgr_job_t *jb;
    jw_t *j;
    int verify = 1;
    if (rq->blen) {
        if (!jr_valid_object((const char *)rq->body, rq->blen)) { rs_err(rs, 400, "bad_request", "body must be a JSON object"); return; }
        jr_bool((const char *)rq->body, rq->blen, "verify", &verify);
    }
    if (sd_begin(rs)) return;
    if (!(jb = job_of(rq, rs))) goto out;
    if (strcmp(jb->state, "written")) { jw_str(rs_err(rs, 409, "job_state", "not all files are written"), "state", jb->state); goto out; }
    im.verify = verify;
    jb->run = commit_run;
    set_state("verifying");
    mgr_job_start(jb);
    j = rs_json(rs, 202);
    jw_str(j, "pending", "job");
    jw_str(j, "job", jb->id);
    jw_str(j, "kind", "image");
    jw_str(j, "state", "verifying");
out:
    unlock_sd();
}
