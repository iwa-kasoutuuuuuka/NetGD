/* netgd-mgr: the Dreamcast-side HTTP/1.1 + JSON server of the NetGD manager.
   Contract: docs/design/netgd-manager.md (the API spec wins over anything written here).

   Threads (KOS and the host build alike, pthreads):
     - the accept thread hands connections to MGR_HTTP_THREADS handler threads (keep-alive: one connection serves
       requests one after the other; an idle one gives its thread up to a waiting connection);
     - the worker thread runs jobs (image pull / commit, verify), approved operations and the session keepalive;
     - the UI thread (KOS main) draws the screen and reads the pad (A approve, B deny, START allow-all).
   Locks: g_sd (every FatFs / ngdev / firmware command except the keepalive's INFO, which uses trylock) and
   g_st (the small shared state: session, jobs, approvals, events, UI).  Order: g_sd before g_st, never the reverse.
   g_st is never held across I/O, and neither lock across a socket call (a body is in RAM before its handler runs).
   Every thread beats g_hb (lock-free) so that the screen shows which one stopped (mgr_ui_hb_line). */
#ifndef MGR_H
#define MGR_H
#include <stdint.h>
#include <stddef.h>
#include "mgr_json.h"

#define MGR_APP      "netgd-mgr"                 /* the id in the API; the PC tools check it */
#define MGR_TITLE    "DC Toolbox - SD / VMU Manager"   /* the name shown on the TV */
#define MGR_VERSION  "0.1.0"
#define MGR_API      1

/* spec 3.5 limits (also reported by GET /api/info) */
#define MGR_CHUNK              16384u
#define MGR_MAX_RANGE          (1024u * 1024u)
#define MGR_DEF_RANGE          (256u * 1024u)   /* GET ranges (the DC sends; the PC's window is large) */
#define MGR_PUT_RANGE          16384u           /* PUT ranges: <= the 20 KiB receive window with the head (R178) */
/* R238: PUT ranges a PC may keep in flight on one keep-alive connection (HTTP pipelining, answered in order; the
   server has read pipelined requests in order since keep-alive came, 57ed2ba4).  The receive window stays 20 KiB:
   KOS 2.3 TCP sends no window update on recv() and stacks a segment that follows a lost one as if it were the next
   (R178: a 64 KiB window broke the stream), so the window must stay about one PC burst.  2 in flight are safe with it:
   a range (16 KiB + head) fits the window whole, and the DC answers each range after reading it, which carries the
   reopened window, so the PC never waits on a closed window for the range the DC is waiting for (spec 3.5). */
#define MGR_PUT_INFLIGHT       2
#define MGR_MAX_PATH           240
#define MGR_MAX_NAME           127
#define MGR_LS_PAGE            512
#define MGR_DELETE_CONFIRM     64
#define MGR_APPROVAL_TIMEOUT_S 60               /* of the question being on the DC screen (mgr_approval_prompt) */
#define MGR_APPROVAL_CAP_S     300              /* a question the screen never (or hardly) showed is dropped after this */
#define MGR_EVENTS_TIMEOUT_S   30
#define MGR_EVENTS_DEFAULT_S   25
#define MGR_ARM_TIMEOUT_S      600
#define MGR_KEEPALIVE_S        30
#define MGR_CKP_BYTES          (8u * 1024u * 1024u)
#define MGR_SPACE_MARGIN       (16u * 1024u * 1024u)
#define MGR_MAX_BODY           (MGR_MAX_RANGE + 128u * 1024u)
#define MGR_APPROVAL_BODY_MAX  (128u * 1024u + 4096u)
#define MGR_HTTP_THREADS       4
/* a connection that says nothing must not keep one of the MGR_HTTP_THREADS handlers */
#define MGR_HEAD_TIMEOUT_MS    10000u           /* the whole request head */
#define MGR_IO_TIMEOUT_MS      15000u           /* one recv() / send() of the body */
#define MGR_BODY_TIMEOUT_MS    120000u          /* the whole body (at most MGR_MAX_BODY) */
#define MGR_KEEPALIVE_IDLE_MS  5000u            /* an idle keep-alive connection is closed after this */
#define MGR_TMP_NAME           "~NGTMP.$$$"
#define MGR_RELEASE_HOLD_MS    2000u            /* X held this long on the DC: the owning PC is released (spec 3.1) */

/* ------------------------------------------------------------------ request / response */

#define MGR_MAX_SEG 8
typedef struct mgr_req {
    char method[8];
    char path[256];             /* raw URL path (not decoded) */
    char query[1024];           /* raw query string, without '?' */
    char seg[MGR_MAX_SEG][96];  /* decoded path segments ("api", "sd", "file") */
    int nseg;
    int has_len;
    uint64_t clen;
    int chunked;
    char xcrc[16], xfilecrc[16], ifmatch[24];
    int has_xcrc, has_xfilecrc;
    uint8_t *body;
    uint32_t blen;
    int approved;               /* replayed by the worker after the DC's A (spec 7.1) */
    char host[64], origin[128], fetch_site[16]; /* Host / Origin / Sec-Fetch-Site (spec 3.1: who may ask) */
    int has_origin;
    char peer[20];              /* the client's IPv4 address ("" in the unit tests) */
    int http10;                 /* HTTP/1.0 */
    int conn_close, conn_keep;  /* Connection: close / keep-alive */
} mgr_req_t;

typedef struct mgr_resp {
    int status;
    mgr_buf_t body;             /* JSON (or HTML) text */
    jw_t jw;
    const char *ctype;
    char hdr[512];              /* extra header lines, each ending in \r\n */
    uint8_t *bin;               /* binary body (malloc'd, freed by the sender) instead of `body` */
    uint32_t binlen;
    int exit_after;             /* POST /api/session/end exit:true under dcload */
    char cors[128];             /* the request's Origin when it is a trusted one (echoed), else "" */
    int quiet;                  /* R238: a routine range answer, no "HTTP ..." log line (http_one) */
} mgr_resp_t;

void rs_init(mgr_resp_t *rs);
void rs_free(mgr_resp_t *rs);
/* start a JSON object body with this status (any earlier body is dropped); returns the writer */
jw_t *rs_json(mgr_resp_t *rs, int status);
/* an error body {"error": code, "message": msg}; add fields through the returned writer */
jw_t *rs_err(mgr_resp_t *rs, int status, const char *code, const char *msg);
void rs_header(mgr_resp_t *rs, const char *fmt, ...);
void rs_finish(mgr_resp_t *rs);         /* close the open JSON containers */

/* query parameters (decoded): 1 present, 0 absent */
int rq_query(const mgr_req_t *rq, const char *key, char *out, size_t n);
/* 1 = present and a valid unsigned number, 0 = absent, -1 = present but invalid */
int rq_query_u64(const mgr_req_t *rq, const char *key, uint64_t *v);
int rq_flag(const mgr_req_t *rq, const char *key);     /* "1" / "true" / "yes" */
int url_decode(const char *in, size_t n, char *out, size_t outn);  /* -1 on a bad escape or overflow */

/* the router (mgr_http.c); also used by the unit tests without sockets */
void mgr_route(mgr_req_t *rq, mgr_resp_t *rs);
/* parse one request head (request line + headers, NUL-terminated); 0 ok, else the HTTP status to answer */
int mgr_parse_head(char *head, mgr_req_t *rq);
/* the accept loop (never returns) and one connection (tests) */
void mgr_http_run(int port);
void mgr_http_conn(int fd, const char *peer, int hb);   /* hb: the g_hb slot of the calling thread */
/* "back": stop taking connections and wait (at most ms) until no handler serves one, but `own` (the caller's own
   connection: the host test route).  0 = quiet, -1 = not in time (call mgr_http_release) */
int mgr_http_quiesce(uint32_t ms, int own);
void mgr_http_release(void);
/* Spec 3.1 "who may ask" (before routing): Host must be an IPv4 literal or localhost (DNS rebinding), a browser's
   Origin must be a local one (CSRF), and the first client address owns the server until it exits.
   0 = go on; else a 403 forbidden is in rs. */
int mgr_access_check(const mgr_req_t *rq, mgr_resp_t *rs);
void mgr_access_owner(char *out, size_t n);     /* "" until the first request */
/* forget the owner: the next client becomes it.  Only the DC's pad (X held, mgr_ui.c) and the tests call this;
   there is no route to it. */
void mgr_access_reset(void);

/* ------------------------------------------------------------------ global state (mgr_core.c) */

enum { MODE_STANDALONE = 0, MODE_DCLOAD = 1 };

typedef struct {
    int mode;
    /* the DC may read pc: image sources from dcload's /pc/.  The KOS build: never (0) - its network stack owns the BBA,
       and dcload's /pc/ syscalls on the same BBA are not safe (main_kos.c).  The host build: dcload mode, unless
       --no-pc-sources. */
    int pc_sources;
    char ip[16], mac[18];
    int allow_all;              /* START on the DC screen: skip the skippable approvals (spec 7.2) */
    volatile int quit;
    uint32_t keepalive_ms;      /* MGR_KEEPALIVE_S * 1000; the host tests shorten it */
    volatile int leaving;       /* "back" (mgr_back.c) is under way: every API request gets 503 leaving */
    volatile int http_hold;     /* "back": accept nothing new, end every connection after its answer (mgr_http_quiesce) */
    volatile int net_down;      /* "back" stopped the network and then failed: only RESET is left */
} mgr_global_t;
extern mgr_global_t g_mgr;

void mgr_core_init(void);

/* thread heartbeats (lock-free: the KOS screen watchdog reads them even when a lock is stuck) */
enum { HB_UI = 0, HB_ACCEPT, HB_WORKER, HB_H0, HB_N = HB_H0 + MGR_HTTP_THREADS };
typedef struct { volatile uint32_t beat; volatile char stage; } mgr_hb_t;
extern mgr_hb_t g_hb[HB_N];
extern volatile uint32_t g_net_rx, g_net_requests;     /* bytes received on HTTP connections, requests answered */
static inline void mgr_hb(int t, char stage) { g_hb[t].beat++; g_hb[t].stage = stage; }
void lock_st(void);
void unlock_st(void);
void lock_sd(void);
int trylock_sd(void);           /* 1 = taken */
void unlock_sd(void);

/* events (spec 7.3): `json` is the event object without "seq"; it is copied */
void mgr_event(const char *type, const char *json_fields);

/* jobs (spec 6) */
enum { JOB_IMAGE = 1, JOB_VERIFY = 2 };
typedef struct mgr_job mgr_job_t;
int mgr_busy_job(char *id, size_t n);   /* 1 if a job is running in the worker (SD requests get 409 busy) */
int mgr_check_busy(mgr_resp_t *rs);     /* the same, writing the 409 busy body; 1 = busy */

/* approvals (spec 7) */
/* an approval whose work is not an HTTP replay (the VMU writes): exec runs on the worker after the A and fills the
   status and the result / error JSON (malloc'd); deny is called on B or expiry.  0 = 202 in rs, -1 = 409 in rs */
typedef void (*mgr_appr_exec_t)(unsigned ext, int *status, char **result, char **error);
typedef void (*mgr_appr_deny_t)(unsigned ext);
int mgr_approval_external(mgr_resp_t *rs, const char *op, const char *prompt, mgr_appr_exec_t exec, mgr_appr_deny_t deny,
                          unsigned ext);
/* 1: the request has to wait for the DC (a 202 or 409 is in rs); 0: go on (approved replay or allow_all) */
int mgr_need_approval(mgr_req_t *rq, mgr_resp_t *rs, const char *op, const char *prompt, int skippable);
/* UI: the waiting approval's prompt (0 = none) with the seconds left before it expires, and the answer.
   The UI thread calls it for every frame it draws, and THAT is the approval's clock: the 60 s count only time the
   question was on the screen (a frame adds at most a second, a clock that steps back adds nothing), so neither a
   jump of the clock nor a stalled screen can take the question away before the user had the time to answer it
   (HW 2026-12-05: approvals expired with no question seen). */
int mgr_approval_prompt(char *out, size_t n, unsigned *left_s);
void mgr_approval_answer(int approve);
/* 1 while an approval waits for its answer or is being run after the A (no side effect: not the prompt's clock) */
int mgr_approval_pending(void);
/* a VMU write (vmu_exec: after the A, or at once with "allow all") around the VMU commit.  begin: -1 = refused because
   "back" is under way (nothing may be written while the Dreamcast is about to restart), 0 = counted (call end).
   g_st inside, the same lock "back" sets `leaving` under (mgr_set_leaving) */
int mgr_vmu_write_begin(void);
void mgr_vmu_write_end(void);
int mgr_vmu_writes_running(void);
void mgr_set_leaving(int on);

/* worker thread body (KOS / host start it) */
void *mgr_worker_main(void *arg);
void mgr_worker_kick(void);
/* host tests: run one keepalive look now */
void mgr_keepalive_now(void);

/* core routes */
void api_info(mgr_req_t *rq, mgr_resp_t *rs);
void api_events(mgr_req_t *rq, mgr_resp_t *rs);
void api_approval_get(mgr_req_t *rq, mgr_resp_t *rs);
void api_job_get(mgr_req_t *rq, mgr_resp_t *rs);
void api_job_delete(mgr_req_t *rq, mgr_resp_t *rs);
void api_session_arm(mgr_req_t *rq, mgr_resp_t *rs);
void api_session_end(mgr_req_t *rq, mgr_resp_t *rs);

/* ------------------------------------------------------------------ session (mgr_session.c) */

enum { SES_IDLE = 0, SES_ARMED, SES_LOST, SES_ENDED };
const char *mgr_session_state_name(void);
int mgr_session_state(void);
/* SD handlers call this with g_sd held: arms on the first request; 0 = go on, else rs holds the error */
int mgr_session_ensure(mgr_resp_t *rs);
int mgr_session_arm(mgr_resp_t *rs);            /* g_sd held */
int mgr_session_end(mgr_resp_t *rs);            /* g_sd held; 0 ok */
void mgr_session_json(jw_t *j, const char *key);
void mgr_session_keepalive(void);               /* worker: every keepalive_ms (takes g_sd with trylock) */
void mgr_session_note_write(void);              /* an operation wrote to the card */
void mgr_session_lost(const char *reason);      /* g_sd held */
/* g_sd held: ask NetGD (INFO) whether the session is still armed, unless it said so less than a second ago;
   1 = armed, 0 = not (the session is now lost).  Before anything touches device 1: KOS g1ata has no timeouts. */
int mgr_session_alive(void);
int mgr_session_refused_base(uint32_t *base);   /* INFO's refused count now (0 ok) */
int mgr_session_fw_json(jw_t *j);               /* "firmware" object */
void mgr_g1_boot_check(void);                   /* main thread, before any other thread: lift the G1 bus protection */
void api_debug(mgr_req_t *rq, mgr_resp_t *rs);  /* GET /api/debug: the G1 bus and the last ATAPI transactions */
int mgr_reset_required(void);
/* stock-safe identification for "back" (mgr_session.c): 52 00 only (at start, standalone); 1 = NetGD (52 00 said 5.20.0, or
   an E0 03 VERSION answered), 0 = another firmware answered 52 00 (word: its version word), -1 = no answer yet */
void mgr_gdemu_probe(void);
int mgr_fw_netgd(uint32_t *word);
void mgr_session_restore_idle(void);            /* "back" failed after arming from idle: ended -> idle (nothing written) */

/* ------------------------------------------------------------------ guard (mgr_guard.c) */

/* Spec 8: decoded `in` -> "/A/B" ("/" = the root).  0 ok, -1 bad (why set). */
int mgr_path_norm(const char *in, char *out, size_t n, const char **why);
int mgr_path_is_tmp(const char *norm);          /* last component is ~NGTMP.$$$ */
void mgr_path_fat(const char *norm, char *out, size_t n);   /* "0:/A/B" */
int mgr_path_under(const char *path, const char *base);     /* path == base or inside it (both normalized, case-folded) */
const char *mgr_path_last(const char *norm);    /* the last component ("" for the root) */
int mgr_path_parent(const char *norm, char *out, size_t n); /* 0 ok, -1 for the root */

enum { GUARD_WRITE = 1, GUARD_REMOVE = 2 };     /* WRITE: create/overwrite at path; REMOVE: delete / rename away */
enum { GUARD_OK = 0, GUARD_PROTECTED = 1, GUARD_READONLY = 2 };
/* G1..G7 for `norm` (spec 9.1).  *reason: "root" "system_file" "menu" "mounted" "self" "ancestor" (PROTECTED) */
int mgr_guard_check(const char *norm, int op, const char **reason);
/* ls / stat: can it be changed at all?  0 no restriction; else the reason or "readonly" */
const char *mgr_guard_flag(const char *norm);
/* set at ARM (spec 9.2); NULL = none.  self: the first G5 folder; mgr_guard_add_self adds more (g_st held) */
void mgr_guard_set(const char *mounted, const char *mounted_how, const char *self);
#define MGR_SELF_MAX 32
#define MGR_SELF_PATH (MGR_MAX_PATH + 16)
#define MGR_SELF_TAG "NETGD-MGR.TAG"            /* the marker of netgd-mgr's own folder (standalone, spec 9.2) */
void mgr_guard_add_self(const char *norm);
void mgr_guard_remove_self(const char *norm);   /* its tag was removed (POST /api/sd/selftag?remove=1; g_st held) */
#define MGR_SELF_TITLE "NETGD MANAGER"          /* the IP.BIN title of netgd-mgr's own CDI (Makefile: mkdcdisc -n) */
#define MGR_SELF_TITLE_TOOLS "DC TOOLBOX"       /* the DC TOOLBOX disc (tools/netgd-menu make toolsdisc; NM_TOOLBOX_TITLE in its nm.h), which starts netgd-mgr */
void mgr_guard_self_overflow(void);             /* more tagged folders than MGR_SELF_MAX: refuse every change */
/* g_sd held, FatFs mounted: the top-level folders that hold MGR_SELF_TAG -> out ("/NAME", at most max); the count
   (more than max: not all of them are in out) */
int mgr_guard_find_tagged(char out[][MGR_SELF_PATH], int max);
void mgr_guard_json(jw_t *j);
void mgr_mounted_json(jw_t *j);
/* read GDEMU.INI reset_goto / GDEMU.CFG image= with FatFs (mounted volume) -> "/NN" or "" */
void mgr_guard_detect_mounted(char *out, size_t n, const char **how);
/* the folder of an active image job (modifications inside: 409 busy); "" none */
void mgr_guard_set_busy_folder(const char *norm);
int mgr_guard_in_busy_folder(const char *norm);
int mgr_guard_busy_folder_set(void);            /* 1 while an image job has a folder */

/* ------------------------------------------------------------------ SD routes (mgr_sd.c, mgr_image.c) */

void api_sd_ls(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_stat(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_statfs(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_probe(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_title(mgr_req_t *rq, mgr_resp_t *rs);  /* mgr_title.c */
void api_sd_file_get(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_file_put(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_file_delete(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_mkdir(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_selftag(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_rename(mgr_req_t *rq, mgr_resp_t *rs);
void api_sd_verify(mgr_req_t *rq, mgr_resp_t *rs);
void mgr_sd_drop(int unlink_tmp);               /* forget the RAM upload: 1 remove its tmp, 0 keep, -1 no I/O; g_sd held */
void mgr_sd_drop_in(const char *folder);        /* the same if the upload's target is in folder (it is emptied) */
extern uint32_t mgr_put_direct_uploads, mgr_put_fil_uploads;  /* uploads by path: one run by sector / FIL (R231) */
void mgr_sd_volume_changed(void);               /* a folder was removed: remount before the next allocation */
int mgr_sd_remount_if_needed(void);             /* g_sd held; 0 ok */
int mgr_sd_mounted(void);
void mgr_sd_set_mounted(int m);
void mgr_sd_info_json(jw_t *j, const char *key);

void api_image_begin(mgr_req_t *rq, mgr_resp_t *rs);
void api_image_data(mgr_req_t *rq, mgr_resp_t *rs);
void api_image_pull(mgr_req_t *rq, mgr_resp_t *rs);
void api_image_commit(mgr_req_t *rq, mgr_resp_t *rs);
void mgr_image_lost(void);                      /* stop the image job: session lost (g_sd held) */

/* jobs, shared by mgr_core.c and mgr_image.c / mgr_sd.c */
#define MGR_JOBS 8
struct mgr_job {
    int used;
    char id[8];
    int kind;
    char state[16];
    uint64_t done, total;
    char *error;                /* error object JSON or NULL */
    char *result;               /* result JSON or NULL */
    volatile int stop;
    int running;                /* the worker is on it */
    int (*run)(mgr_job_t *jb);  /* worker step; returns when the state changed */
    void *ctx;
    void (*json)(mgr_job_t *jb, jw_t *j);   /* extra fields (image); g_st held */
    void (*cancel)(mgr_job_t *jb);          /* stop a job that is not running (g_sd held) */
    int queued;                 /* run() is due in the worker */
};
mgr_job_t *mgr_job_new(int kind);               /* takes g_st itself; NULL = table full of running jobs */
mgr_job_t *mgr_job_find(const char *id);        /* g_st held */
void mgr_job_json(mgr_job_t *jb, jw_t *j);      /* g_st held */
void mgr_job_set_state(mgr_job_t *jb, const char *state);   /* takes g_st, emits a job event */
void mgr_job_fail(mgr_job_t *jb, const char *state, int status, const char *code, const char *msg);
void mgr_job_start(mgr_job_t *jb);              /* hand to the worker */
void mgr_job_set_result(mgr_job_t *jb, const char *json);

/* ------------------------------------------------------------------ VMU hook (mgr_vmu.c) */

/* /api/vmu...: the vendored savemgr core behind the spec's shapes; always answers (1) */
int mgr_vmu_route(mgr_req_t *rq, mgr_resp_t *rs);
void mgr_vmu_info_json(jw_t *j, const char *key);
void mgr_vmu_poll(void);                        /* the worker, twice a second: VMUs plugged in / out -> "vmu" events */
/* the screen's VMU row, e.g. "VMU: A1 B1! (!=cannot be read)"; made by mgr_vmu_poll, read without any VMU lock */
void mgr_vmu_status_line(char *out, size_t n);
#define MGR_VMU_ROW 17

/* ------------------------------------------------------------------ UI (mgr_ui.c) */

#define MGR_UI_COLS 50                          /* the longest text row: 50 x 12 pixels from x = 16 (640 wide) */
/* `in` broken at blanks into at most `max` rows of at most MGR_UI_COLS characters (a longer word is split); text
   that is left over ends the last row in "..".  The unused rows are "".  Returns the rows used. */
int mgr_ui_wrap(const char *in, char lines[][MGR_UI_COLS + 1], int max);
void mgr_ui_last(const char *fmt, ...);         /* the "last request" line */
void mgr_ui_note(const char *fmt, ...);         /* a status message (e.g. "Reset the Dreamcast") */
void mgr_ui_diag(int slot, const char *fmt, ...);   /* G1 diagnostics: slot 0 row 6 (bus), slot 1 row 11 (E0) */
void mgr_ui_netlog(const char *line);           /* one network bring-up step: the last 3 stay at the bottom */
void mgr_ui_render(void);                       /* one frame (UI thread) */
/* the heartbeat line ("U12d A34a W56w 0:78k ..."): no lock taken (the KOS watchdog thread draws it too) */
void mgr_ui_hb_line(char *out, size_t n);
#define MGR_HB_ROW 15                           /* the screen row of the heartbeat line once the network is up */
extern volatile int g_hb_on;
void mgr_ui_pad(void);                          /* one pad look (UI thread) */

/* ------------------------------------------------------------------ "back" to the DC Toolbox menu (mgr_back.c)

   Y held alone for MGR_BACK_HOLD_MS (after Y was seen released, never on an implausible pad status) asks for it; the UI
   thread then runs mgr_back_run: the SD session is armed if it is not (read only), the DC TOOLBOX folder is looked up
   on the card (a NETGD-MGR.TAG folder whose image's IP.BIN title is MGR_SELF_TITLE_TOOLS, exactly one), its position
   for NetGD b4's `52 82 n` (netgd-menu's nm_fw_position), the session ended (DISARM: b4 refuses a disc switch while
   armed), `52 82 n`, and the reboot (KOS arch_menu, as netgd-menu's launch).  The firmware's rstgrace (R242) keeps
   that one reset from going to reset_goto, so the BIOS boots the DC TOOLBOX disc again.
   Refused: under dcload (`netgd end --exit` goes back to dcload-ip), while an approval waits or runs, while a job or an
   image job runs, once anything was written to the card (NetGD must read the card again: RESET), and unless the drive
   is known to be NetGD (mgr_fw_netgd: a stock GDEMU gets 52 00 and nothing else, also from the pad). */
#define MGR_BACK_HOLD_MS 1000u
enum {
    MGR_BACK_OK = 0,
    MGR_BACK_DCLOAD,            /* dcload mode */
    MGR_BACK_PROMPT,            /* an approval waits for A / B, or runs */
    MGR_BACK_BUSY,              /* a job, an image job, or the SD lock did not come free */
    MGR_BACK_WRITTEN,           /* the card was written: a reset is needed anyway */
    MGR_BACK_LEAVING,           /* already under way (or done) */
    MGR_BACK_NOARM,             /* the SD session could not be armed */
    MGR_BACK_NONE,              /* no tagged DC TOOLBOX folder */
    MGR_BACK_MANY,              /* more than one */
    MGR_BACK_POS,               /* its firmware position is not certain */
    MGR_BACK_DISARM,            /* the session did not end */
    MGR_BACK_MOUNT,             /* `52 82 n` was refused (the network is already off then: RESET) */
    MGR_BACK_PCBUSY,            /* a PC connection did not end in time (before anything was touched) */
    MGR_BACK_NETDOWN,           /* an earlier "back" stopped the network and failed: RESET */
    MGR_BACK_NOTNETGD,          /* 52 00 did not say NetGD (a stock GDEMU, or no answer): no E0 packet is sent */
    MGR_BACK_N
};
/* the pure decision before anything is touched */
int mgr_back_decide(int mode, int approval_pending, int job_busy, int reset_required, int leaving);
const char *mgr_back_code_name(int code);       /* "ok", "dcload", ... (logs, the host test route) */
/* the pad side (mgr_ui_pad): one deliberate hold is one request; the UI thread takes it */
void mgr_back_request(void);
int mgr_back_take_request(void);                /* 1 once per request */
/* UI thread: refuse (a note says why) or go.  On the Dreamcast a success never returns. */
int mgr_back_run(void);
/* what the last run did, in order ("arm find end bus mount reboot"), its folder and position (diagnostics, tests) */
typedef struct {
    char steps[96];
    char folder[MGR_SELF_PATH];
    unsigned number, pos;
    uint8_t sense;
    int code;
} mgr_back_info_t;
void mgr_back_last(mgr_back_info_t *out);
void mgr_back_clear(void);                      /* host tests: leaving = 0, http_hold = 0, net_down = 0 again */
void mgr_back_set_own_handlers(int n);          /* host test route: it runs "back" on an HTTP handler (mgr_http_quiesce) */
#define MGR_BACK_QUIESCE_MS 3000u               /* the PC's connections have this long to end */

#endif
