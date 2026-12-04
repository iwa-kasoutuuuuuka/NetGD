#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dirent.h>
#include <fcntl.h>
#include <unistd.h>
#include "xport_pc.h"
#include "ng_plat.h"
#include "ngdev.h"
#include "ng_btnguard.h"

#define MAX_OPS 64

uint32_t ng_pc_poll_ms = 1000;          /* tests set 0 */
int ng_pc_pad_healthy;                  /* tests: the scripted pad counts from its first press */
void (*ng_pc_cfg_hook)(void);          /* tests: change ng_cfg after the defaults and the *.req flags */

typedef struct {
    char jobdir[160];
    FILE *res;
    uint32_t last_poll;
    int stop;
    ng_btnguard_t b;                    /* B counts only after it was seen released */
} pc_t;

static int pc_exists(const char *path)
{
    char buf[256];
    FILE *f = fopen(ng_plat_pcpath(path, buf, sizeof buf), "rb");
    if (!f) return 0;
    fclose(f);
    return 1;
}

static void pc_remove(const char *path)
{
    char buf[256];
    remove(ng_plat_pcpath(path, buf, sizeof buf));
}

/* read a whole small file; returns length or -1.  Caller frees. */
static long pc_slurp(const char *path, char **out, long cap)
{
    char buf[256];
    FILE *f = fopen(ng_plat_pcpath(path, buf, sizeof buf), "rb");
    char *p;
    long got;
    if (!f) return -1;
    p = (char *)malloc((size_t)cap + 1);
    if (!p) { fclose(f); return -1; }
    got = (long)fread(p, 1, (size_t)cap, f);
    fclose(f);
    p[got] = 0;
    *out = p;
    return got;
}

/* ------------------------------------------------------------------ sink */

static void sink_line(void *ctx, const char *line, int throttled)
{
    pc_t *pc = (pc_t *)ctx;
    (void)throttled;
    ng_plat_console(line);
    if (pc->res) {
        /* one line per fwrite, always far below 4 KiB, each followed by fflush (KNOWHOW 4) */
        char tmp[512];
        size_t n = (size_t)snprintf(tmp, sizeof tmp, "%s\n", line);
        if (n >= sizeof tmp) n = sizeof tmp - 1;
        fwrite(tmp, 1, n, pc->res);
        fflush(pc->res);
    }
}

static int sink_poll(void *ctx)
{
    pc_t *pc = (pc_t *)ctx;
    uint32_t t = ng_plat_millis();
    char p[200];
    uint32_t pad = 0;
    int down, odd = 0;
    if (pc->stop) return 1;
    down = ng_plat_user_stop(&pad, &odd);
    if (ng_btnguard_sample(&pc->b, pad, down, odd, t)) { pc->stop = 1; return 1; }
    if (t - pc->last_poll < ng_pc_poll_ms) return 0;     /* /pc/ is a dcload call: once a second */
    pc->last_poll = t;
    snprintf(p, sizeof p, "%s/reload.req", pc->jobdir);
    if (pc_exists(p)) pc->stop = 1;
    snprintf(p, sizeof p, "%s/cancel.req", pc->jobdir);
    if (pc_exists(p)) pc->stop = 1;
    return pc->stop;
}

static uint32_t sink_millis(void *ctx) { (void)ctx; return ng_plat_millis(); }

/* ------------------------------------------------------------------ source */

/* The image files are read with open()/read(), NOT stdio (R217): KOS has no fstat for /pc/ files, so newlib gives a
   FILE a BUFSIZ (1 KiB) buffer and fread() of a 16 KiB block became 16 dcload reads of 1 KiB, each with dc-tool-ip's
   ~25 ms end-of-transfer pause (send_data without -f): the 37 KB/s of the first HW test (R215 T1).  One read() here is
   ONE dcload read of the whole block (ng_cfg.read_bytes, 256 KiB in an SD write session). */
#ifndef O_BINARY
#define O_BINARY 0
#endif

typedef struct {
    char paths[NG_MAX_FILES][200];
    int n;
    int fd;                                 /* -1 = closed */
} src_t;

/* The largest offset src_open reaches with lseek (dcload's lseek takes a 32-bit signed offset).  A variable so that
   the host tests can lower it (test_host --seekmax) and exercise the >2 GiB resume path on small files. */
uint32_t ng_pc_seek_max = 0x7FFFFFFFu;

/* Read and discard `left` bytes (resume beyond ng_pc_seek_max).  R218 (review of R217): big reads, one dcload read
   per NG_SKIP_BYTES instead of per 8 KiB (each dcload read costs dc-tool-ip's ~25 ms pause without -f: a 3 GiB
   resume used to spend hours here).  0 ok, -1 short file / read error. */
#define NG_SKIP_BYTES (256u * 1024)
static int src_skip(int fd, uint64_t left)
{
    static char small[8192];
    char *b = left > sizeof small ? (char *)malloc(NG_SKIP_BYTES) : NULL;
    uint32_t cap = b ? NG_SKIP_BYTES : (uint32_t)sizeof small;
    int rc = 0;
    if (!b) b = small;
    while (left) {
        uint32_t c = left > cap ? cap : (uint32_t)left;
        int r = read(fd, b, c);
        if (r <= 0) { rc = -1; break; }
        left -= (uint32_t)r;
    }
    if (b != small) free(b);
    return rc;
}

static int src_open(void *ctx, int idx, uint64_t off)
{
    src_t *s = (src_t *)ctx;
    char buf[256];
    if (idx < 0 || idx >= s->n) return -1;
    if (s->fd >= 0) close(s->fd);
    s->fd = open(ng_plat_pcpath(s->paths[idx], buf, sizeof buf), O_RDONLY | O_BINARY);
    if (s->fd < 0) return -1;
    if (off && off <= ng_pc_seek_max) {
        if (lseek(s->fd, (long)off, SEEK_SET) != (long)off) return -1;
    } else if (off) {
        /* Beyond a 32-bit offset: seek as far as lseek goes (a 64 KiB multiple), then read and discard the rest. */
        long base = (long)(ng_pc_seek_max & ~0xFFFFu);
        if (base && lseek(s->fd, base, SEEK_SET) != base) return -1;
        if (src_skip(s->fd, off - (uint64_t)base)) return -1;
    }
    return 0;
}

static int32_t src_read(void *ctx, void *b, uint32_t n)
{
    src_t *s = (src_t *)ctx;
    if (s->fd < 0) return -1;
    return (int32_t)read(s->fd, b, n);
}

static void src_close(void *ctx)
{
    src_t *s = (src_t *)ctx;
    if (s->fd >= 0) close(s->fd);
    s->fd = -1;
}

static src_t g_src = { .fd = -1 };
static ng_manifest_t g_man;

static int load_src_list(const char *entry_dir, int nfiles, char *err, size_t en)
{
    char path[240], *txt = NULL, *p;
    long len;
    int n = 0;
    snprintf(path, sizeof path, "%s/src.txt", entry_dir);
    len = pc_slurp(path, &txt, 32768);
    if (len < 0) { snprintf(err, en, "cannot read src.txt"); return -1; }
    for (p = txt; *p;) {
        char *nl = strchr(p, '\n');
        size_t l = nl ? (size_t)(nl - p) : strlen(p);
        if (l && p[l - 1] == '\r') l--;
        if (l) {
            if (n >= NG_MAX_FILES || l >= sizeof g_src.paths[0]) { snprintf(err, en, "bad src.txt line"); free(txt); return -1; }
            memcpy(g_src.paths[n], p, l);
            g_src.paths[n][l] = 0;
            n++;
        }
        p = nl ? nl + 1 : p + strlen(p);
    }
    free(txt);
    if (n != nfiles) { snprintf(err, en, "src.txt has %d lines, manifest has %d files", n, nfiles); return -1; }
    g_src.n = n;
    if (g_src.fd >= 0) close(g_src.fd);
    g_src.fd = -1;
    return 0;
}

/* ------------------------------------------------------------------ job */

typedef struct { char kind[10]; char arg[120]; int mode; } op_t;

static int parse_job(const char *text, op_t *ops, int *nops, char *finish, size_t fn)
{
    const char *p = text;
    int first = 1;
    *nops = 0;
    snprintf(finish, fn, "default");
    while (*p) {
        const char *nl = strchr(p, '\n');
        size_t l = nl ? (size_t)(nl - p) : strlen(p);
        char line[200];
        char *sp;
        if (l >= sizeof line) return -1;
        memcpy(line, p, l);
        p = nl ? nl + 1 : p + l;
        if (l && line[l - 1] == 13) l--;        /* tolerate CRLF */
        line[l] = 0;
        if (!l) continue;
        if (first) {
            if (strcmp(line, "NETGD-JOB 1")) return -1;
            first = 0;
            continue;
        }
        sp = strchr(line, ' ');
        if (sp) *sp++ = 0;
        if (!strcmp(line, "finish")) { snprintf(finish, fn, "%s", sp ? sp : "default"); continue; }
        if (*nops >= MAX_OPS) return -1;
        if (!strcmp(line, "statfs") || !strcmp(line, "list") || !strcmp(line, "delete") || !strcmp(line, "verify") ||
            !strcmp(line, "put")) {
            op_t *o = &ops[(*nops)++];
            snprintf(o->kind, sizeof o->kind, "%s", line);
            o->arg[0] = 0;
            o->mode = NG_PUT_NEW;
            if (sp) snprintf(o->arg, sizeof o->arg, "%s", sp);
            if (!strcmp(line, "put")) {
                char *m = strchr(o->arg, ' ');
                if (m) {
                    *m++ = 0;
                    if (!strncmp(m, "resume", 6)) o->mode = NG_PUT_RESUME;
                    else if (!strncmp(m, "overwrite", 9)) o->mode = NG_PUT_OVERWRITE;
                    else if (strncmp(m, "new", 3)) return -1;
                }
                if (strlen(o->arg) != 4) return -1;
            }
        } else {
            return -1;
        }
    }
    return first ? -1 : 0;
}

static int do_put(const ng_sink_t *sk, const char *jobdir, const op_t *o)
{
    char dir[200], path[240], err[96];
    char *mtext = NULL;
    long mlen;
    ng_err_t e;
    snprintf(dir, sizeof dir, "%s/%s", jobdir, o->arg);
    snprintf(path, sizeof path, "%s/manifest.ngm", dir);
    mlen = pc_slurp(path, &mtext, 32768);
    if (mlen < 0) { ng_emit_error(sk, o->arg, NG_E_MANIFEST, 0, 0, "cannot read manifest.ngm"); return NG_E_MANIFEST; }
    if (ng_manifest_parse(mtext, (size_t)mlen, &g_man, err, sizeof err)) {
        ng_emit_error(sk, o->arg, NG_E_MANIFEST, 0, 0, err);
        free(mtext);
        return NG_E_MANIFEST;
    }
    if (load_src_list(dir, g_man.nfiles, err, sizeof err)) {
        ng_emit_error(sk, o->arg, NG_E_MANIFEST, 0, 0, err);
        free(mtext);
        return NG_E_MANIFEST;
    }
    {
        ng_src_t src = { &g_src, src_open, src_read, src_close };
        e = ng_put(sk, o->arg, &g_man, mtext, (size_t)mlen, &src, o->mode);
        src_close(&g_src);
    }
    free(mtext);
    return e;
}

static void (*g_ui)(const ng_ui_t *);
static void sink_ui(void *ctx, const ng_ui_t *u) { (void)ctx; if (g_ui) g_ui(u); }

int ng_pc_run(const char *jobdir, void (*ui)(const ng_ui_t *))
{
    static pc_t pc;
    ng_sink_t sk;
    op_t ops[MAX_OPS];
    int nops = 0, failed = 0, stopped = 0, halted = 0, had_force = 0;
    char path[240], finish[130], *jtext = NULL;
    long jl;
    ng_err_t e;

    memset(&pc, 0, sizeof pc);
    snprintf(pc.jobdir, sizeof pc.jobdir, "%s", jobdir);
    pc.last_poll = ng_plat_millis();
    if (ng_pc_pad_healthy) ng_btnguard_prearm(&pc.b, 1);
    sk.ctx = &pc; sk.line = sink_line; sk.poll = sink_poll; sk.millis = sink_millis;
    g_ui = ui;
    sk.ui = sink_ui;

    snprintf(path, sizeof path, "%s/result.ngr", jobdir);
    {
        char buf[256];
        pc.res = fopen(ng_plat_pcpath(path, buf, sizeof buf), "wb");
    }
    ng_cfg_defaults();
    snprintf(path, sizeof path, "%s/force.req", jobdir);
    if (pc_exists(path)) { ng_cfg.force = 1; had_force = 1; }
    snprintf(path, sizeof path, "%s/fragok.req", jobdir);
    if (pc_exists(path)) ng_cfg.allow_frag = 1;
    snprintf(path, sizeof path, "%s/fullscan.req", jobdir);    /* R217: count the whole FAT at mount, not FSInfo */
    if (pc_exists(path)) ng_cfg.fast_mount = 0;
    if (ng_pc_cfg_hook) ng_pc_cfg_hook();

    snprintf(path, sizeof path, "%s/job.ngj", jobdir);
    jl = pc_slurp(path, &jtext, 16384);
    if (jl < 0 || parse_job(jtext, ops, &nops, finish, sizeof finish)) {
        ng_emit_error(&sk, "job", NG_E_JOB, 0, 0, "job.ngj missing or not NETGD-JOB 1");
        ng_emitf(&sk, 0, "NGD:END ok=0");
        if (jtext) free(jtext);
        if (pc.res) fclose(pc.res);
        return 1;
    }
    free(jtext);

    e = ng_session_open(&sk);
    if (e) {
        ng_emitf(&sk, 0, "NGD:END ok=0");
        if (pc.res) fclose(pc.res);
        return 1;
    }

    for (int i = 0; i < nops && !stopped && !halted; i++) {
        const op_t *o = &ops[i];
        if (!strcmp(o->kind, "put")) e = (ng_err_t)do_put(&sk, jobdir, o);
        else if (!strcmp(o->kind, "statfs")) e = ng_statfs(&sk);
        else if (!strcmp(o->kind, "list")) e = ng_list(&sk, o->arg);
        else if (!strcmp(o->kind, "delete")) e = ng_delete(&sk, o->arg);
        else e = ng_verify(&sk, o->arg);
        if (e == NG_E_STOP) stopped = 1;
        else if (e) {
            failed = 1;
            if (e == NG_E_IO || e == NG_E_BUS || e == NG_E_FW) halted = 1;   /* hardware trouble: do not go on writing */
        }
    }

    if (stopped || halted) {
        ng_session_close(&sk, 1, NULL, 1);                     /* back to the default image, say nothing more */
        ng_emitf(&sk, 0, "NGD:END ok=0");
    } else {
        int mode = 1;
        const char *folder = NULL;
        if (!strcmp(finish, "none")) mode = 0;
        else if (!strncmp(finish, "mount ", 6)) { mode = 2; folder = finish + 6; }
        if (ng_session_close(&sk, mode, folder, 0) != NG_OK) failed = 1;
        ng_emitf(&sk, 0, "NGD:END ok=%d", failed ? 0 : 1);
    }
    if (pc.res) fclose(pc.res);
    /* force.req is for ONE run (R89 C2): consumed once the run is over, so it cannot linger and switch the
       protection of the default image off for good.  A run that was stopped (reload.req / cancel.req / B)
       keeps it: the resume that follows needs the same permission. */
    if (had_force && !stopped) {
        snprintf(path, sizeof path, "%s/force.req", jobdir);
        pc_remove(path);
    }
    return stopped ? 2 : (failed ? 1 : 0);
}

const char *ng_pc_find_jobdir(char *buf, size_t n)
{
    char path[240], root[] = "/pc/netgd", mapped[256];
    DIR *d;
    struct dirent *de;
    int found = 0;
    snprintf(path, sizeof path, "%s/job.ngj", NG_JOBDIR_DEFAULT);
    if (pc_exists(path)) { snprintf(buf, n, "%s", NG_JOBDIR_DEFAULT); return buf; }
    d = opendir(ng_plat_pcpath(root, mapped, sizeof mapped));
    if (!d) return NULL;
    while ((de = readdir(d)) != NULL) {
        if (de->d_name[0] == '.') continue;
        snprintf(path, sizeof path, "%s/%s/job.ngj", root, de->d_name);
        if (pc_exists(path)) {
            if (++found > 1) break;
            snprintf(buf, n, "%s/%s", root, de->d_name);
        }
    }
    closedir(d);
    return found == 1 ? buf : NULL;
}
