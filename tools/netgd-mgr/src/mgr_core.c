/* Shared state: locks, events (spec 7.3), jobs (spec 6), approvals (spec 7), the worker thread, /api/info. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mgr_thread.h"
#include "mgr.h"
#include "mgr_plat.h"

mgr_global_t g_mgr;
mgr_hb_t g_hb[HB_N];
volatile uint32_t g_net_rx, g_net_requests;
static mgr_mutex_t m_st, m_sd;          /* mgr_core_init */

void lock_st(void) { mx_lock(&m_st); }
void unlock_st(void) { mx_unlock(&m_st); }
void lock_sd(void) { mx_lock(&m_sd); }
int trylock_sd(void) { return mx_trylock(&m_sd); }
void unlock_sd(void) { mx_unlock(&m_sd); }

static volatile int g_kick;
void mgr_worker_kick(void) { g_kick = 1; }

void mgr_core_init(void)
{
    mx_init(&m_st);
    mx_init(&m_sd);
    if (!g_mgr.keepalive_ms) g_mgr.keepalive_ms = MGR_KEEPALIVE_S * 1000u;
}

/* ------------------------------------------------------------------ events */

#define NEV 64
static struct { uint32_t seq; char *json; } g_ev[NEV];
static uint32_t g_seq;                  /* the last event's number */
static int g_pollers;                   /* handler threads waiting in GET /api/events */

void mgr_event(const char *type, const char *fields)
{
    mgr_buf_t b;
    char *s;
    buf_init(&b);
    lock_st();
    g_seq++;
    buf_printf(&b, "{\"seq\":%u,\"type\":\"%s\"", (unsigned)g_seq, type);
    if (fields && *fields) { buf_puts(&b, ","); buf_puts(&b, fields); }
    buf_puts(&b, "}");
    s = buf_steal(&b);
    {
        int i = (int)(g_seq % NEV);
        free(g_ev[i].json);
        g_ev[i].json = s;
        g_ev[i].seq = g_seq;
    }
    unlock_st();
}

void api_events(mgr_req_t *rq, mgr_resp_t *rs)
{
    uint64_t since = 0, tmo = MGR_EVENTS_DEFAULT_S;
    int hs = rq_query_u64(rq, "since", &since), ht = rq_query_u64(rq, "timeout", &tmo);
    uint32_t t0 = mgr_ms();
    jw_t *j;
    if (hs < 0) { jw_str(rs_err(rs, 400, "bad_param", "since must be a number"), "param", "since"); return; }
    if (ht < 0) { jw_str(rs_err(rs, 400, "bad_param", "timeout must be a number"), "param", "timeout"); return; }
    if (tmo > MGR_EVENTS_TIMEOUT_S) tmo = MGR_EVENTS_TIMEOUT_S;
    if (hs == 0) {
        lock_st();
        j = rs_json(rs, 200);
        jw_u64(j, "seq", g_seq);
        jw_arr(j, "events");
        jw_end(j);
        unlock_st();
        return;
    }
    /* a long poll holds its handler thread: one thread always stays free for the other requests (a poll that
       would take the last one answers at once, as if its timeout were 0) */
    lock_st();
    if (g_pollers >= MGR_HTTP_THREADS - 1) tmo = 0;
    else g_pollers++;
    unlock_st();
    if (tmo) {
        for (;;) {
            uint32_t cur;
            lock_st();
            cur = g_seq;
            unlock_st();
            /* http_hold: "back" waits for every handler (mgr_http_quiesce): the poll answers now */
            if (cur > since || mgr_ms() - t0 >= (uint32_t)tmo * 1000u || g_mgr.quit || g_mgr.http_hold) break;
            mgr_sleep_ms(100);
        }
        lock_st();
        g_pollers--;
        unlock_st();
    }
    lock_st();
    j = rs_json(rs, 200);
    jw_u64(j, "seq", g_seq);
    {
        uint32_t oldest = g_seq >= NEV ? g_seq - NEV + 1 : 1;
        int reset = since > g_seq || (since + 1 < oldest);
        jw_bool(j, "reset", reset);
        jw_arr(j, "events");
        for (uint32_t s = (since + 1 > oldest ? (uint32_t)since + 1 : oldest); s <= g_seq && !(since > g_seq); s++) {
            int i = (int)(s % NEV);
            if (g_ev[i].json && g_ev[i].seq == s) jw_raw(j, NULL, g_ev[i].json);
        }
        jw_end(j);
    }
    unlock_st();
}

/* ------------------------------------------------------------------ jobs */

static mgr_job_t g_jobs[MGR_JOBS];
static unsigned g_job_next = 1;

static int job_final(const mgr_job_t *jb)
{
    static const char *const fin[] = { "complete", "stopped", "failed", "done" };
    for (unsigned i = 0; i < 4; i++) if (!strcmp(jb->state, fin[i])) return 1;
    return 0;
}

mgr_job_t *mgr_job_new(int kind)
{
    mgr_job_t *jb = NULL, *old = NULL;
    lock_st();
    for (int i = 0; i < MGR_JOBS; i++) {
        if (!g_jobs[i].used) { jb = &g_jobs[i]; break; }
        if (!g_jobs[i].running && !g_jobs[i].queued && job_final(&g_jobs[i]) &&
            (!old || strcmp(g_jobs[i].id, old->id) < 0 || strlen(g_jobs[i].id) < strlen(old->id)))
            old = &g_jobs[i];
    }
    if (!jb && old) {
        free(old->error);
        free(old->result);
        if (old->kind == JOB_VERIFY) free(old->ctx);   /* image jobs keep their state in mgr_image.c */
        jb = old;
    }
    if (jb) {
        memset(jb, 0, sizeof *jb);
        jb->used = 1;
        jb->kind = kind;
        snprintf(jb->id, sizeof jb->id, "j%u", g_job_next++);
        snprintf(jb->state, sizeof jb->state, "%s", kind == JOB_VERIFY ? "running" : "transfer");
    }
    unlock_st();
    return jb;
}

mgr_job_t *mgr_job_find(const char *id)
{
    for (int i = 0; i < MGR_JOBS; i++)
        if (g_jobs[i].used && !strcmp(g_jobs[i].id, id)) return &g_jobs[i];
    return NULL;
}

void mgr_job_json(mgr_job_t *jb, jw_t *j)
{
    jw_str(j, "job", jb->id);
    jw_str(j, "kind", jb->kind == JOB_IMAGE ? "image" : "verify");
    jw_str(j, "state", jb->state);
    if (jb->json) jb->json(jb, j);
    jw_obj(j, "progress");
    jw_u64(j, "done", jb->done);
    jw_u64(j, "total", jb->total);
    jw_end(j);
    jw_raw(j, "error", jb->error);
    jw_raw(j, "result", jb->result);
}

static void job_event(mgr_job_t *jb)
{
    char f[160];
    snprintf(f, sizeof f, "\"job\":\"%s\",\"kind\":\"%s\",\"state\":\"%s\"", jb->id,
             jb->kind == JOB_IMAGE ? "image" : "verify", jb->state);
    mgr_event("job", f);
}

void mgr_job_set_state(mgr_job_t *jb, const char *state)
{
    int changed;
    lock_st();
    changed = strcmp(jb->state, state) != 0;
    snprintf(jb->state, sizeof jb->state, "%s", state);
    unlock_st();
    if (changed) job_event(jb);
}

void mgr_job_fail(mgr_job_t *jb, const char *state, int status, const char *code, const char *msg)
{
    mgr_buf_t b;
    jw_t j;
    (void)status;
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    jw_str(&j, "error", code);
    jw_str(&j, "message", msg);
    jw_end(&j);
    lock_st();
    free(jb->error);
    jb->error = buf_steal(&b);
    unlock_st();
    mgr_job_set_state(jb, state);
}

void mgr_job_set_result(mgr_job_t *jb, const char *json)
{
    char *s = json ? strdup(json) : NULL;
    lock_st();
    free(jb->result);
    jb->result = s;
    unlock_st();
}

void mgr_job_start(mgr_job_t *jb)
{
    lock_st();
    jb->queued = 1;
    jb->stop = 0;
    unlock_st();
    mgr_worker_kick();
}

int mgr_busy_job(char *id, size_t n)
{
    int busy = 0;
    lock_st();
    for (int i = 0; i < MGR_JOBS; i++)
        if (g_jobs[i].used && (g_jobs[i].running || g_jobs[i].queued)) {
            if (id) snprintf(id, n, "%s", g_jobs[i].id);
            busy = 1;
            break;
        }
    unlock_st();
    return busy;
}

int mgr_check_busy(mgr_resp_t *rs)
{
    char id[8];
    if (!mgr_busy_job(id, sizeof id)) return 0;
    jw_str(rs_err(rs, 409, "busy", "a long operation is running"), "job", id);
    return 1;
}

void api_job_get(mgr_req_t *rq, mgr_resp_t *rs)
{
    mgr_job_t *jb;
    lock_st();
    jb = mgr_job_find(rq->seg[rq->nseg - 1]);      /* /api/jobs/{id} and /api/sd/image/{id} */
    if (!jb) { unlock_st(); rs_err(rs, 404, "not_found", "no such job"); return; }
    mgr_job_json(jb, rs_json(rs, 200));
    unlock_st();
}

void api_job_delete(mgr_req_t *rq, mgr_resp_t *rs)
{
    mgr_job_t *jb;
    int run;
    lock_st();
    jb = mgr_job_find(rq->seg[2]);
    if (!jb) { unlock_st(); rs_err(rs, 404, "not_found", "no such job"); return; }
    run = jb->running || jb->queued;
    if (!job_final(jb)) jb->stop = 1;
    unlock_st();
    if (run) {
        uint32_t t0 = mgr_ms();         /* the worker stops at its next boundary (64 KiB .. 8 MiB) */
        for (;;) {
            lock_st();
            run = jb->running || jb->queued;
            unlock_st();
            if (!run || mgr_ms() - t0 > 20000 || g_mgr.http_hold) break;     /* "back" waits for this handler */
            mgr_sleep_ms(50);
        }
    }
    if (!run) {
        lock_st();
        run = !job_final(jb);
        unlock_st();
        if (run) {
            lock_sd();
            if (jb->cancel) jb->cancel(jb);
            else mgr_job_set_state(jb, "stopped");
            unlock_sd();
        }
    }
    lock_st();
    mgr_job_json(jb, rs_json(rs, 200));
    unlock_st();
}

/* ------------------------------------------------------------------ approvals */

#define NAP 8
typedef struct {
    int used;
    char id[8];
    char op[24];
    char prompt[100];
    char state[12];
    uint32_t t0;                /* mgr_ms() when it was made (diagnostics only) */
    uint32_t shown_ms;          /* how long the question has been on the screen: this is what expires it */
    uint32_t frames;            /* frames of the DC screen that showed it */
    uint32_t first_ms;          /* age_ms at the first of them */
    uint32_t seen_at;           /* mgr_ms() of the last frame */
    uint32_t age_ms;            /* since it was made, counted by the worker in steps of at most a second */
    uint32_t tick_at;           /* mgr_ms() of the worker's last look */
    uint32_t clk_back, clk_fwd; /* steps of mgr_ms() backwards / of more than 5 s forwards seen meanwhile */
    int status;
    char *result, *error;
    mgr_req_t *rq;              /* SD: the request, replayed after the A */
    mgr_appr_exec_t exec;       /* VMU: the write, run by the worker after the A */
    mgr_appr_deny_t deny;       /* VMU: tell the owner it was denied / expired */
    unsigned ext;
} appr_t;
static appr_t g_ap[NAP];
static unsigned g_ap_next = 1;
static appr_t *g_wait;                  /* waiting or approved (being run) */

static void appr_free_req(appr_t *a)
{
    if (a->rq) { free(a->rq->body); free(a->rq); a->rq = NULL; }
}

static void appr_json(const appr_t *a, jw_t *j, int ev)
{
    if (!ev) jw_str(j, "approval", a->id);
    jw_str(j, "op", a->op);
    jw_str(j, "state", a->state);
    if (a->status) jw_int(j, "status", a->status); else jw_null(j, "status");
    jw_raw(j, "result", a->result);
    jw_raw(j, "error", a->error);
    if (!ev) {                  /* how the DC saw it (diagnostics; spec 7.1) */
        jw_u64(j, "shown_ms", a->shown_ms);
        jw_u64(j, "frames", a->frames);
        jw_u64(j, "age_ms", a->age_ms);
    }
}

/* a new waiting record's clocks (g_st held) */
static void appr_start(appr_t *a)
{
    a->t0 = a->tick_at = a->seen_at = mgr_ms();
    a->shown_ms = a->frames = a->first_ms = a->age_ms = a->clk_back = a->clk_fwd = 0;
    a->status = 0;
}

/* the time since `*at`, as far as it can be believed: never negative, at most a second a look (a look comes every
   50 ms from the worker and every 250 ms from the screen; more than that is a stall or a jump, and counting less
   only gives the user more time) */
static uint32_t appr_step(appr_t *a, uint32_t *at)
{
    uint32_t now = mgr_ms();
    int32_t d = (int32_t)(now - *at);
    *at = now;
    if (d < 0) { a->clk_back++; return 0; }
    if (d > 5000) a->clk_fwd++;
    return d > 1000 ? 1000u : (uint32_t)d;
}

static void appr_event(appr_t *a)
{
    mgr_buf_t b;
    jw_t j;
    char *s;
    buf_init(&b);
    jw_init(&j, &b);
    lock_st();
    jw_obj(&j, NULL);
    jw_str(&j, "approval", a->id);
    appr_json(a, &j, 1);
    jw_end(&j);
    unlock_st();
    s = buf_steal(&b);
    /* the fields without the braces */
    if (s && strlen(s) >= 2) {
        s[strlen(s) - 1] = 0;
        mgr_event("approval", s + 1);
    }
    free(s);
}

/* a free record (g_st held); NULL never: the oldest is reused */
static appr_t *appr_slot(void)
{
    appr_t *a = NULL;
    for (int i = 0; i < NAP; i++) if (!g_ap[i].used) return &g_ap[i];
    for (int i = 0; i < NAP; i++)
        if (!a || strlen(g_ap[i].id) < strlen(a->id) || (strlen(g_ap[i].id) == strlen(a->id) && strcmp(g_ap[i].id, a->id) < 0))
            a = &g_ap[i];
    free(a->result);
    free(a->error);
    if (a->rq) { free(a->rq->body); free(a->rq); }
    memset(a, 0, sizeof *a);
    return a;
}

static void appr_202(mgr_resp_t *rs, appr_t *a)
{
    jw_t *j = rs_json(rs, 202);
    jw_str(j, "pending", "approval");
    jw_str(j, "approval", a->id);
    jw_str(j, "op", a->op);
    jw_str(j, "prompt", a->prompt);
    jw_int(j, "expires_s", MGR_APPROVAL_TIMEOUT_S);
}

int mgr_approval_external(mgr_resp_t *rs, const char *op, const char *prompt, mgr_appr_exec_t exec, mgr_appr_deny_t deny,
                          unsigned ext)
{
    appr_t *a;
    lock_st();
    if (g_wait) {
        char id[sizeof g_wait->id];
        snprintf(id, sizeof id, "%s", g_wait->id);      /* g_wait may be gone once g_st is released */
        unlock_st();
        jw_str(rs_err(rs, 409, "busy", "another approval is waiting on the DC"), "approval", id);
        return -1;
    }
    a = appr_slot();
    a->used = 1;
    snprintf(a->id, sizeof a->id, "a%u", g_ap_next++);
    snprintf(a->op, sizeof a->op, "%s", op);
    snprintf(a->prompt, sizeof a->prompt, "%s", prompt);
    snprintf(a->state, sizeof a->state, "waiting");
    appr_start(a);
    a->exec = exec;
    a->deny = deny;
    a->ext = ext;
    g_wait = a;
    appr_202(rs, a);
    unlock_st();
    mgr_log("approval %s waiting: %s", a->id, a->prompt);
    return 0;
}

int mgr_need_approval(mgr_req_t *rq, mgr_resp_t *rs, const char *op, const char *prompt, int skippable)
{
    appr_t *a = NULL;
    if (rq->approved) return 0;
    if (skippable && g_mgr.allow_all) return 0;
    if (rq->blen > MGR_APPROVAL_BODY_MAX) {
        jw_u64(rs_err(rs, 413, "too_large", "body too large to hold while waiting for the DC"), "max", MGR_APPROVAL_BODY_MAX);
        return 1;
    }
    lock_st();
    if (g_wait) {
        char id[sizeof g_wait->id];
        snprintf(id, sizeof id, "%s", g_wait->id);
        unlock_st();
        jw_str(rs_err(rs, 409, "busy", "another approval is waiting on the DC"), "approval", id);
        return 1;
    }
    a = appr_slot();
    a->used = 1;
    snprintf(a->id, sizeof a->id, "a%u", g_ap_next++);
    snprintf(a->op, sizeof a->op, "%s", op);
    snprintf(a->prompt, sizeof a->prompt, "%s", prompt);
    snprintf(a->state, sizeof a->state, "waiting");
    appr_start(a);
    a->rq = (mgr_req_t *)malloc(sizeof *a->rq);
    if (a->rq) {
        *a->rq = *rq;
        a->rq->body = NULL;
        if (rq->blen) {
            a->rq->body = (uint8_t *)malloc(rq->blen + 1);
            if (a->rq->body) { memcpy(a->rq->body, rq->body, rq->blen); a->rq->body[rq->blen] = 0; }
        }
    }
    if (!a->rq || (rq->blen && !a->rq->body)) {
        appr_free_req(a);
        a->used = 0;
        unlock_st();
        rs_err(rs, 500, "internal", "out of memory");
        return 1;
    }
    a->rq->approved = 1;
    g_wait = a;
    appr_202(rs, a);
    unlock_st();
    mgr_log("approval %s waiting: %s", a->id, a->prompt);
    return 1;
}

/* "back" (mgr_back.c) and the VMU writes: both under g_st, so a write either counts before "back" looks, or sees
   `leaving` and does not start (no gap between the check and the start) */
static int g_vmu_writes;

int mgr_vmu_write_begin(void)
{
    int ok;
    lock_st();
    ok = !g_mgr.leaving;
    if (ok) g_vmu_writes++;
    unlock_st();
    return ok ? 0 : -1;
}

void mgr_vmu_write_end(void)
{
    lock_st();
    if (g_vmu_writes > 0) g_vmu_writes--;
    unlock_st();
}

int mgr_vmu_writes_running(void)
{
    int n;
    lock_st();
    n = g_vmu_writes;
    unlock_st();
    return n;
}

void mgr_set_leaving(int on)
{
    lock_st();
    g_mgr.leaving = on;
    unlock_st();
}

int mgr_approval_pending(void)
{
    int r;
    lock_st();
    r = g_wait != NULL;                         /* waiting, or approved and being run (a VMU write) */
    unlock_st();
    return r;
}

int mgr_approval_prompt(char *out, size_t n, unsigned *left_s)
{
    int r = 0;
    lock_st();
    if (g_wait && !strcmp(g_wait->state, "waiting")) {
        appr_t *a = g_wait;
        uint32_t lim = MGR_APPROVAL_TIMEOUT_S * 1000u;
        if (!a->frames) { a->first_ms = a->age_ms; a->seen_at = mgr_ms(); }
        else a->shown_ms += appr_step(a, &a->seen_at);
        a->frames++;
        snprintf(out, n, "%s", a->prompt);
        if (left_s) *left_s = a->shown_ms >= lim ? 0 : (unsigned)((lim - a->shown_ms + 999u) / 1000u);
        r = 1;
    }
    unlock_st();
    return r;
}

static void appr_close(appr_t *a, const char *state, const char *code, const char *msg)
{
    mgr_buf_t b;
    jw_t j;
    buf_init(&b);
    jw_init(&j, &b);
    jw_obj(&j, NULL);
    jw_str(&j, "error", code);
    jw_str(&j, "message", msg);
    jw_str(&j, "approval", a->id);
    jw_end(&j);
    /* B (UI thread) and the expiry (worker) can both come here, and A can come in between: only the one that
       finds it still waiting closes it */
    lock_st();
    if (g_wait != a || strcmp(a->state, "waiting")) {
        unlock_st();
        buf_free(&b);
        return;
    }
    snprintf(a->state, sizeof a->state, "%s", state);
    a->status = 403;
    free(a->error);
    a->error = buf_steal(&b);
    appr_free_req(a);
    unlock_st();
    if (a->deny) a->deny(a->ext);
    lock_st();
    if (g_wait == a) g_wait = NULL;
    unlock_st();
    appr_event(a);
    mgr_log("approval %s %s", a->id, state);
}

void mgr_approval_answer(int approve)
{
    appr_t *a;
    lock_st();
    a = g_wait;
    if (!a || strcmp(a->state, "waiting")) { unlock_st(); return; }
    if (approve) {
        snprintf(a->state, sizeof a->state, "approved");
        unlock_st();
        mgr_worker_kick();
        mgr_log("approval %s approved on the DC", a->id);
        return;
    }
    unlock_st();
    appr_close(a, "denied", "denied", "denied on the Dreamcast (B)");
}

void api_approval_get(mgr_req_t *rq, mgr_resp_t *rs)
{
    lock_st();
    for (int i = 0; i < NAP; i++)
        if (g_ap[i].used && !strcmp(g_ap[i].id, rq->seg[2])) {
            jw_t *j = rs_json(rs, 200);
            appr_json(&g_ap[i], j, 0);
            unlock_st();
            return;
        }
    unlock_st();
    rs_err(rs, 404, "not_found", "no such approval");
}

/* the worker: run an approved request as if it had come in now */
static void appr_run(appr_t *a)
{
    mgr_resp_t rs;
    char *body;
    if (a->exec) {
        int status = 500;
        char *res = NULL, *err = NULL;
        a->exec(a->ext, &status, &res, &err);
        lock_st();
        a->status = status;
        a->result = res;
        a->error = err;
        snprintf(a->state, sizeof a->state, "done");
        if (g_wait == a) g_wait = NULL;
        unlock_st();
        appr_event(a);
        mgr_ui_last("approved %s -> %d", a->op, status);
        return;
    }
    rs_init(&rs);
    mgr_route(a->rq, &rs);
    rs_finish(&rs);
    body = rs.bin ? strdup("null") : buf_steal(&rs.body);
    lock_st();
    a->status = rs.status;
    if (rs.status >= 400) a->error = body; else a->result = body;
    snprintf(a->state, sizeof a->state, "done");
    appr_free_req(a);
    if (g_wait == a) g_wait = NULL;
    unlock_st();
    rs_free(&rs);
    appr_event(a);
    mgr_ui_last("approved %s -> %d", a->op, a->status);
}

/* ------------------------------------------------------------------ worker */

void mgr_keepalive_now(void) { mgr_session_keepalive(); }

void *mgr_worker_main(void *arg)
{
    uint32_t last_ka = mgr_ms(), last_vmu = last_ka - 1000u;
    (void)arg;
    while (!g_mgr.quit) {
        appr_t *run_a = NULL, *exp_a = NULL;
        mgr_job_t *run_j = NULL;
        char exp_msg[200];
        g_kick = 0;
        mgr_hb(HB_WORKER, 'l');                 /* taking g_st */
        lock_st();
        if (g_wait) {
            if (!strcmp(g_wait->state, "approved")) run_a = g_wait;
            else {
                /* expired: the question was on the screen for the 60 s; or the screen is not showing it and it has
                   been waiting for 5 minutes */
                g_wait->age_ms += appr_step(g_wait, &g_wait->tick_at);
                if (g_wait->shown_ms >= MGR_APPROVAL_TIMEOUT_S * 1000u || g_wait->age_ms >= MGR_APPROVAL_CAP_S * 1000u) {
                    exp_a = g_wait;
                    snprintf(exp_msg, sizeof exp_msg, "no answer on the Dreamcast within %u s (on the screen %u s in %u "
                             "frames, first after %u ms; waited %u s; clock %u ms, steps back %u, forward %u)",
                             (unsigned)MGR_APPROVAL_TIMEOUT_S, (unsigned)(exp_a->shown_ms / 1000u), (unsigned)exp_a->frames,
                             (unsigned)exp_a->first_ms, (unsigned)(exp_a->age_ms / 1000u),
                             (unsigned)(mgr_ms() - exp_a->t0), (unsigned)exp_a->clk_back, (unsigned)exp_a->clk_fwd);
                }
            }
        }
        for (int i = 0; i < MGR_JOBS && !run_a; i++)
            if (g_jobs[i].used && g_jobs[i].queued) {
                run_j = &g_jobs[i];
                run_j->queued = 0;
                run_j->running = 1;
                break;
            }
        unlock_st();
        if (exp_a) {
            appr_close(exp_a, "expired", "expired", exp_msg);
            mgr_ui_note("%s expired: shown %us, %u frames", exp_a->id, (unsigned)(exp_a->shown_ms / 1000u), (unsigned)exp_a->frames);
        }
        if (run_a) { mgr_hb(HB_WORKER, 'a'); appr_run(run_a); }
        if (run_j) {
            mgr_hb(HB_WORKER, 'j');
            run_j->run(run_j);
            lock_st();
            run_j->running = 0;
            unlock_st();
        }
        if (mgr_ms() - last_ka >= g_mgr.keepalive_ms) {
            last_ka = mgr_ms();
            mgr_hb(HB_WORKER, 'k');
            mgr_session_keepalive();
        }
        /* VMUs plugged in / out -> "vmu" events and the screen's VMU row.  Here, not on the UI thread: this takes the
           VMU store's lock, which a handler holds for as long as it reads a VMU */
        if (mgr_ms() - last_vmu >= 500u) {
            last_vmu = mgr_ms();
            mgr_hb(HB_WORKER, 'v');
            mgr_vmu_poll();
        }
        mgr_hb(HB_WORKER, 'w');
        if (!run_a && !run_j) {
            for (int i = 0; i < 5 && !g_kick; i++) mgr_sleep_ms(10);
        }
    }
    return NULL;
}

/* ------------------------------------------------------------------ /api/info */

void api_info(mgr_req_t *rq, mgr_resp_t *rs)
{
    jw_t *j = rs_json(rs, 200);
    char busy[8];
    (void)rq;
    jw_str(j, "app", MGR_APP);
    jw_str(j, "version", MGR_VERSION);
    jw_int(j, "api", MGR_API);
    jw_str(j, "mode", g_mgr.mode == MODE_DCLOAD ? "dcload" : "standalone");
    jw_bool(j, "pc_sources", g_mgr.mode == MODE_DCLOAD && g_mgr.pc_sources);
    /* manifest types POST /api/sd/image takes (LOG R230: cue).  Missing in older builds = gdi and cdi only */
    jw_arr(j, "image_types");
    jw_str(j, NULL, "gdi");
    jw_str(j, NULL, "cdi");
    jw_str(j, NULL, "cue");
    jw_end(j);
    jw_str(j, "ip", g_mgr.ip);
    jw_str(j, "mac", g_mgr.mac);
    {
        char o[20];
        mgr_access_owner(o, sizeof o);
        jw_str(j, "client", o[0] ? o : NULL);
    }
    mgr_session_fw_json(j);
    mgr_session_json(j, "session");
    mgr_sd_info_json(j, "sd");
    lock_st();
    mgr_mounted_json(j);
    mgr_guard_json(j);
    jw_obj(j, "approval");
    jw_bool(j, "allow_all", g_mgr.allow_all);
    if (g_wait && !strcmp(g_wait->state, "waiting")) jw_str(j, "waiting", g_wait->id); else jw_null(j, "waiting");
    jw_end(j);
    unlock_st();
    if (mgr_busy_job(busy, sizeof busy)) jw_str(j, "busy", busy); else jw_null(j, "busy");
    jw_obj(j, "limits");
    jw_u64(j, "chunk_bytes", MGR_CHUNK);
    jw_u64(j, "max_range_bytes", MGR_MAX_RANGE);
    jw_u64(j, "default_range_bytes", MGR_DEF_RANGE);
    jw_u64(j, "put_range_bytes", MGR_PUT_RANGE);
    jw_int(j, "put_inflight", MGR_PUT_INFLIGHT);        /* R238 (absent: a PC assumes 2 when keep_alive is true) */
    jw_bool(j, "keep_alive", 1);
    jw_int(j, "max_path_bytes", MGR_MAX_PATH);
    jw_int(j, "max_name_bytes", MGR_MAX_NAME);
    jw_int(j, "ls_page", MGR_LS_PAGE);
    jw_int(j, "delete_confirm_files", MGR_DELETE_CONFIRM);
    jw_int(j, "approval_timeout_s", MGR_APPROVAL_TIMEOUT_S);
    jw_int(j, "events_timeout_s", MGR_EVENTS_TIMEOUT_S);
    jw_int(j, "arm_timeout_s", MGR_ARM_TIMEOUT_S);
    jw_int(j, "keepalive_s", MGR_KEEPALIVE_S);
    jw_u64(j, "ckp_bytes", MGR_CKP_BYTES);
    jw_u64(j, "space_margin_bytes", MGR_SPACE_MARGIN);
    jw_end(j);
    mgr_vmu_info_json(j, "vmu");
}
