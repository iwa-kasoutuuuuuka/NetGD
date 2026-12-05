/* g2netbench: phase D of docs/research/g2-perf-plan.md. Measures how fast the Dreamcast can RECEIVE the data
 * stream over KallistiOS's own TCP/IP stack on the BBA, with the NGTP frames and the checksums of netgd-recv's
 * plan (docs/design/menu-app.md 8: the Dreamcast sends WANT, the PC answers DATA, up to 64 KiB per frame), and
 * the data goes into a sink (a 64 KiB buffer) instead of the SD card.
 *
 * Needs a Dreamcast + BBA started through dcload-ip (dc_auto.ps1 + the g2netbench preset). KOS is NOT started
 * with INIT_NET: with dcload-ip, KOS's net_init(ip) first asks DHCP for that IP and waits up to 60 s (kernel/net/
 * net_core.c: net_dhcp_request, 60 * 1000 ms), and fs_dclsocket_init() spins forever on the ARP lookup of the
 * PC (fs_dclsocket.c). With dbgio disabled meanwhile (arch_init_net_dcload_ip) the screen stays black and the
 * console silent, which is what the first hardware run looked like. So the network is brought up here, by hand,
 * like tools/vmu-workbench/dc/savemgr/net.c: set the IP on the netif, net_init(0) (no DHCP when the netif has
 * an address), bounded ARP lookup of the PC, then fs_dclsocket for the exit hand-off only.
 * Progress is drawn on the screen (bfont) with a once-a-second heartbeat in row 0: the console is not used
 * once KOS owns the NIC. The PC side is g2n_send.py (started by the preset); results travel as LINE frames.
 * Never touches the GD-ROM drive: INIT_CDROM is off, no G1 / ATA / cdrom call.
 *
 * Passes (TCP): want size / WANTs in flight / receive buffer / checksums on or off. Then UDP bursts (what a
 * custom UDP transfer could count on), then g2x passes: the custom UDP transfer itself (g2x_core.h,
 * docs/research/g2-transport.md). Results are sent to the PC as LINE frames (key=value); g2n_send.py
 * writes them to host\g2net_NNN.txt. See README_ja.md.
 *
 * Built with G2N_TCPFIX=1 (make net-tcpfix -> g2netbench_tcpfix.elf), KOS's net_tcp.c is replaced by a patched
 * copy linked into the ELF (tools/kos-patches/net_tcp-rx-fix.patch; DreamSDK is not modified), and the passes
 * are the TCP ones that the stock stack cannot do (64 KiB frames, two WANTs in flight). */
#include <kos.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <stdarg.h>
#include <dc/biosfont.h>
#include <dc/dcload.h>
#include <dc/fs_dclsocket.h>
#include "g2b_core.h"
#include "g2n_core.h"
#include "g2x_core.h"
#include "../netgd-recv/src/crc32.h"

/* the first maple scan before main() ends after 2 s: a VMU that never answers maple no longer hangs the start
   (ng_maple_wait.h, LOG R221/R227) */
#include "../netgd-recv/src/ng_maple_wait.h"
#define maple_wait_scan ng_maple_wait_scan
KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM);
#undef maple_wait_scan

#define WAIT_PC_MS     600000     /* wait this long for the PC sender to connect */
#define NET_INIT_MS    30000      /* net_init() (link-up wait included) must finish within this */
#define ARP_MS         8000       /* ARP lookup of the PC */
#define FRAME_TO_MS    15000      /* inside a frame (menu-app.md 8: 15 s) */
#define DATA_TO_MS     12000      /* WANT -> DATA: report and move on (menu-app.md 8 allows 30 s) */
#define DRAIN_IDLE_MS  5000       /* after a failed pass: discard what is still in flight until this much silence */
#ifndef G2N_LISTEN_RCVBUF
#define G2N_LISTEN_RCVBUF 20480   /* receive buffer = TCP window of accepted connections (set on the listener).
                                      65535 corrupted the stream on hardware: the PC then sends bursts of up to 45
                                      segments, the BBA drops some, and KOS TCP (net_tcp.c process_pkt) appends a
                                      later segment as if it were in sequence (no seq == rcv.nxt check).
                                      16384 (a 16 KiB DATA frame is 16416 bytes) reset the connection at p1 on the
                                      4th hardware run: 20480 holds one 16 KiB frame and its headers, and a burst
                                      of 20480 = 14 segments is close to what the BBA FIFO took without loss (11) */
#endif
#define PASS_LIMIT_US  (20ull * 1000000ull)
#define PASS_BYTES     (32ull << 20)

static uint64_t now_us(void) { return timer_us_gettime64(); }

static volatile uint64_t g_rx_total;           /* every byte recv_all() took */
static volatile unsigned g_frames_total;
static volatile int g_conn_dead;               /* the TCP connection is gone (closed / reset) */
static volatile int g_dead_errno = -1, g_dead_eof;   /* why: errno of the failing call; eof = recv() returned 0 */

/* ---- on-screen log (works when the console is dead) ---- */
#define SCR_W     640
#define SCR_ROWS  19                       /* rows 1..19 of 24 px; row 0 = heartbeat */
static int g_row = 1;
static int g_con = 1;                      /* mirror to the dcload console (only before KOS owns the NIC) */
static const char *g_stage = "start";
static volatile int g_hb_run = 1;

static void scr_put(int row, const char *t)
{
    char b[56];
    snprintf(b, sizeof b, "%-52.52s", t);   /* pad: overwrites the old row text (opaque background) */
    bfont_draw_str(vram_s + (size_t)row * BFONT_HEIGHT * SCR_W + 4, SCR_W, 1, b);
}

static void say(const char *fmt, ...)
{
    char b[160];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(b, sizeof b, fmt, ap);
    va_end(ap);
    if (g_con) printf("[g2net] %s\n", b);
    if (g_row > SCR_ROWS) { memset(vram_s + BFONT_HEIGHT * SCR_W, 0, (size_t)SCR_ROWS * BFONT_HEIGHT * SCR_W * 2); g_row = 1; }
    scr_put(g_row++, b);
}

static void *heartbeat(void *arg)
{
    (void)arg;
    unsigned n = 0;
    while (g_hb_run) {
        char b[64];
        snprintf(b, sizeof b, "%c %us %s rx=%luKB fr=%u", "|/-\\"[n & 3], (unsigned)(timer_ms_gettime64() / 1000), g_stage,
                 (unsigned long)(g_rx_total / 1024), g_frames_total);
        scr_put(0, b);
        n++;
        thd_sleep(500);
    }
    return NULL;
}

static void stage(const char *s) { g_stage = s; }
static char g_stage_buf[40];
static void stage_f(const char *fmt, unsigned a, const char *b)
{
    snprintf(g_stage_buf, sizeof g_stage_buf, fmt, a, b);
    g_stage = g_stage_buf;
}

static int g_fd = -1;
static uint32_t g_txseq;                       /* sequence of the request being served */
static uint8_t g_tx[G2N_HDR + 256 + 4];
static uint8_t g_rxbuf[G2N_MAX_PAYLOAD + 4] __attribute__((aligned(32)));
static uint8_t g_sink[G2N_MAX_DATA] __attribute__((aligned(32)));

typedef struct {
    uint64_t recv_us, send_us, copy_us, crc_frame_us, crc_file_us, fnv_us, max_frame_us;
    uint64_t frames, recv_calls;
} g2n_stat;

static uint32_t le32(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

/* ---- socket helpers ---- */
/* Not poll(): KOS's poll() holds its mutex while it takes the socket mutex, and the BBA rx thread holds the socket
   mutex while it takes the poll mutex (__poll_event_trigger). That AB-BA deadlock stopped the whole network on real
   hardware (hang record 2026-11-23: mutex_cycle tid 1 -> tid 6 -> tid 1, on poll.c's _mutex).  1: data, EOF or a socket
   error (the recv that follows reports it), 0: nothing within ms. */
static int wait_readable(int fd, int ms)
{
    uint64_t t0 = now_us();
    uint8_t b;
    for (;;) {
        ssize_t r = recv(fd, &b, 1, MSG_PEEK | MSG_DONTWAIT);
        if (r >= 0 || (errno != EAGAIN && errno != EWOULDBLOCK)) return 1;
        if (now_us() - t0 >= (uint64_t)ms * 1000u) return 0;
        thd_sleep(1);
    }
}

/* a connection within ms, as a blocking socket; -1 with errno (ETIMEDOUT: nobody came) */
static int accept_within(int lfd, struct sockaddr *peer, socklen_t *pl, int ms)
{
    uint64_t t0 = now_us();
    int fl = fcntl(lfd, F_GETFL, 0);
    if (fl < 0 || fcntl(lfd, F_SETFL, fl | O_NONBLOCK) < 0) return -1;
    for (;;) {
        socklen_t n = *pl;
        int c = accept(lfd, peer, &n);
        if (c >= 0) {
            int cf = fcntl(c, F_GETFL, 0);
            if (cf >= 0) fcntl(c, F_SETFL, cf & ~O_NONBLOCK);
            *pl = n;
            return c;
        }
        if (errno != EAGAIN && errno != EWOULDBLOCK) return -1;
        if (now_us() - t0 >= (uint64_t)ms * 1000u) { errno = ETIMEDOUT; return -1; }
        thd_sleep(10);
    }
}

/* all n bytes, or -1 on error / close (errno 0) / timeout (ETIMEDOUT) */
static int recv_all(int fd, uint8_t *buf, size_t n, int ms, g2n_stat *st)
{
    size_t got = 0;
    uint64_t t0 = now_us();
    while (got < n) {
        int w = wait_readable(fd, ms);
        if (w <= 0) { if (st) st->recv_us += now_us() - t0; if (w < 0) { g_conn_dead = 1; g_dead_errno = errno; } errno = w == 0 ? ETIMEDOUT : errno; return -1; }
        ssize_t r = recv(fd, buf + got, n - got, 0);
        if (st) st->recv_calls++;
        if (r <= 0) { if (st) st->recv_us += now_us() - t0; g_conn_dead = 1; g_dead_errno = errno; g_dead_eof = r == 0; if (r == 0) errno = 0; return -1; }
        got += (size_t)r;
        g_rx_total += (uint64_t)r;
    }
    if (st) st->recv_us += now_us() - t0;
    return 0;
}

static int send_all(int fd, const uint8_t *buf, size_t n, g2n_stat *st)
{
    size_t sent = 0;
    uint64_t t0 = now_us();
    while (sent < n) {
        ssize_t r = send(fd, buf + sent, n - sent, 0);
        if (r <= 0) { if (st) st->send_us += now_us() - t0; g_conn_dead = 1; g_dead_errno = errno; return -1; }
        sent += (size_t)r;
    }
    if (st) st->send_us += now_us() - t0;
    return 0;
}

static int send_frame(uint8_t type, const void *payload, uint32_t n, g2n_stat *st)
{
    size_t len = g2n_frame_build(g_tx, type, 0, g_txseq, payload, n);
    return send_all(g_fd, g_tx, len, st);
}

static void send_line(const char *text)
{
    send_frame(G2N_T_LINE, text, (uint32_t)strlen(text), NULL);
}

/* a frame whose payload is at most 256 bytes must fit g_tx: LINE texts are short (<= 120) */

/* the buffer of g2b_kv, one LINE per line */
static void send_kv(const char *text)
{
    char line[120];
    while (*text) {
        size_t n = strcspn(text, "\n");
        if (n >= sizeof line) n = sizeof line - 1;
        memcpy(line, text, n); line[n] = 0;
        if (n) { send_line(line); say("%s", line); }
        text += n; if (*text == '\n') text++;
    }
}

/* After a failed pass the PC may still be sending the DATA frame we gave up on: discard it until it is quiet,
   so the next pass starts on a frame boundary. Returns the bytes thrown away. */
static uint64_t drain(int idle_ms)
{
    uint64_t n = 0;
    for (;;) {
        int w = wait_readable(g_fd, idle_ms);
        if (w < 0) { g_conn_dead = 1; break; }
        if (w == 0) break;
        ssize_t r = recv(g_fd, g_sink, sizeof g_sink, 0);
        if (r <= 0) { g_conn_dead = 1; break; }
        n += (uint64_t)r;
        g_rx_total += (uint64_t)r;
    }
    return n;
}

/* ---- one TCP pass ---- */
typedef struct { uint32_t want, depth, rcvbuf; int ck; } pass_cfg;
#ifndef G2N_TCPFIX
#define G2N_TCPFIX 0
#endif
#ifndef G2N_XPORT
#define G2N_XPORT (!G2N_TCPFIX)  /* the g2x passes (custom UDP transfer) */
#endif
#ifndef G2N_TCP_ALL
#define G2N_TCP_ALL 0            /* 1: also the stock-stack passes that stall (R178: 32-64 KiB frames, 4-6 KB/s) */
#endif
static const pass_cfg PASSES[] = {   /* the biggest frames come last */
#if G2N_TCPFIX
    { 16384, 1, 0, 1 },       /* the R178 baseline, now with the patched stack */
    { 16384, 1, 0, 0 },
    { 65536, 1, 0, 1 },       /* frame > window: stalled without the window-update ACK */
    { 65536, 2, 0, 1 },       /* one WANT read ahead: the stream never stops */
    { 65536, 2, 0, 0 },
    { 32768, 2, 0, 1 },
#else
    { 16384, 1, 0, 1 },
    { 16384, 1, 0, 0 },       /* no checksums: the network alone */
#if G2N_TCP_ALL
    { 32768, 1, 0, 1 },
    { 49152, 1, 0, 1 },
    { 65536, 1, 0, 1 },       /* netgd-recv's plan (menu-app.md D6) */
    { 65536, 1, 0, 0 },
    { 65536, 2, 0, 1 },       /* one WANT read ahead */
    { 65536, 2, 0, 0 },
#endif
#endif
};

#if G2N_TCPFIX
/* defined by the patched net_tcp.c (build-fix/net_tcp_fix.c): proves it is the one linked in */
extern volatile uint32_t net_tcp_fix_ooo_dropped, net_tcp_fix_trimmed, net_tcp_fix_wnd_updates;
#endif

static volatile unsigned g_pass_no;
static char g_text[2048];
static g2b_kv g_kv;

static void kvp(const char *pfx, const char *key, uint64_t v)
{
    char k[64];
    snprintf(k, sizeof k, "%s_%s", pfx, key);
    g2b_kv_u64(&g_kv, k, v);
}

static void kvs(const char *pfx, const char *key, const char *v)
{
    char k[64];
    snprintf(k, sizeof k, "%s_%s", pfx, key);
    g2b_kv_str(&g_kv, k, v);
}

static void kvh(const char *pfx, const char *key, uint32_t v)
{
    char k[64];
    snprintf(k, sizeof k, "%s_%s", pfx, key);
    g2b_kv_hex32(&g_kv, k, v);
}

static int run_pass(unsigned n, const pass_cfg *c)
{
    char pfx[16];
    snprintf(pfx, sizeof pfx, "p%u", n);
    g2b_kv_init(&g_kv, g_text, sizeof g_text);
    kvp(pfx, "want", c->want); kvp(pfx, "depth", c->depth); kvp(pfx, "checksums", (uint64_t)c->ck);

    /* SO_RCVBUF on a connected KOS socket only reallocs the buffer, the advertised window (rcv.wnd) stays at the
       value from accept(): the size is therefore set once on the listener (main) */
    uint32_t got_rb = 0; socklen_t gl = sizeof got_rb;
    if (getsockopt(g_fd, SOL_SOCKET, SO_RCVBUF, &got_rb, &gl) != 0) got_rb = 0;
    kvp(pfx, "rcvbuf", got_rb);
    g_pass_no = n;
    uint64_t rx0 = g_rx_total;
#if G2N_TCPFIX
    uint32_t ooo0 = net_tcp_fix_ooo_dropped, trim0 = net_tcp_fix_trimmed, wu0 = net_tcp_fix_wnd_updates;
#endif

    g2n_pass ps;
    g2n_pass_init(&ps, (uint16_t)n, PASS_BYTES, c->want, c->depth);
    g2n_stat st; memset(&st, 0, sizeof st);
    uint32_t crc = 0, fnv = NG_FNV_INIT;
    const char *status = "ok";
    uint64_t t0 = now_us();
    uint8_t hdr[G2N_HDR];

    while (!g2n_pass_done(&ps)) {
        uint64_t off; uint32_t len; uint8_t w[16];
        while (g2n_pass_next_want(&ps, &off, &len)) {
            g2n_want_build(w, ps.idx, off, len);
            if (!st.frames) stage_f("p%u WANT sent (%s)", n, "wait");
            if (send_frame(G2N_T_WANT, w, sizeof w, &st) != 0) { status = "send_failed"; goto out; }
        }
        if (g2n_pass_done(&ps)) break;
        uint64_t f0 = now_us();
        if (recv_all(g_fd, hdr, G2N_HDR, ps.outstanding ? DATA_TO_MS : FRAME_TO_MS, &st) != 0) {
            status = errno == ETIMEDOUT ? "timeout" : "recv_failed"; goto out;
        }
        g2n_hdr h;
        if (g2n_hdr_parse(hdr, &h) != 0 || h.type != G2N_T_DATA || h.seq != g_txseq || h.len < 12) { status = "bad_header"; goto out; }
        if (recv_all(g_fd, g_rxbuf, h.len + 4, FRAME_TO_MS, &st) != 0) { status = "recv_failed"; goto out; }
        if (c->ck) {
            uint64_t t = now_us();
            uint32_t fc = g2n_frame_crc(hdr, g_rxbuf, h.len);
            st.crc_frame_us += now_us() - t;
            if (fc != le32(g_rxbuf + h.len)) { status = "bad_frame_crc"; goto out; }
        }
        uint16_t idx; uint64_t foff; uint32_t dlen; const uint8_t *data;
        if (g2n_data_parse(g_rxbuf, h.len, &idx, &foff, &dlen, &data) != 0) { status = "bad_data"; goto out; }
        if (g2n_pass_on_data(&ps, idx, foff, dlen) != 0) { status = "bad_sequence"; goto out; }
        uint64_t t = now_us();
        memcpy(g_sink, data, dlen);                    /* netgd-recv's ng_src_t.read copies into its buffer */
        st.copy_us += now_us() - t;
        if (c->ck) {
            t = now_us(); crc = ng_crc32(crc, g_sink, dlen); st.crc_file_us += now_us() - t;
            t = now_us(); fnv = ng_fnv1a(fnv, g_sink, dlen); st.fnv_us += now_us() - t;
        }
        st.frames++;
        if (st.frames == 1) stage_f("p%u streaming (%s)", n, "ok");
        g_frames_total++;
        uint64_t ft = now_us() - f0;
        if (ft > st.max_frame_us) st.max_frame_us = ft;
        if (!ps.stopped && now_us() - t0 > PASS_LIMIT_US) { g2n_pass_stop(&ps); status = "time_limit"; }
    }
out:;
    uint64_t us = now_us() - t0;
    uint64_t accounted = st.recv_us + st.send_us + st.copy_us + st.crc_frame_us + st.crc_file_us + st.fnv_us;
    int good = strcmp(status, "ok") == 0 || strcmp(status, "time_limit") == 0;
    say("p%u %s: %lu KB in %u frames, rx %lu B, errno %d", n, status, (unsigned long)(ps.recv_off / 1024), (unsigned)st.frames,
        (unsigned long)(g_rx_total - rx0), good ? 0 : (int)errno);
    kvp(pfx, "status_ok", (uint64_t)good);
    kvs(pfx, "status", status);
    kvp(pfx, "bytes", ps.recv_off); kvp(pfx, "us", us); kvp(pfx, "kbps", g2b_kbps(ps.recv_off, us));
    kvp(pfx, "frames", st.frames); kvp(pfx, "recv_calls", st.recv_calls);
    kvp(pfx, "recv_wait_us", st.recv_us); kvp(pfx, "send_us", st.send_us); kvp(pfx, "copy_us", st.copy_us);
    kvp(pfx, "crc_frame_us", st.crc_frame_us); kvp(pfx, "crc_file_us", st.crc_file_us); kvp(pfx, "fnv_us", st.fnv_us);
    kvp(pfx, "other_us", us > accounted ? us - accounted : 0);
    kvp(pfx, "max_frame_us", st.max_frame_us);
    kvp(pfx, "rx_bytes_total", g_rx_total - rx0);   /* incl. a frame cut off by the failure */
    kvp(pfx, "outstanding", ps.outstanding);
    kvp(pfx, "conn_dead", (uint64_t)g_conn_dead); kvp(pfx, "conn_errno", (uint64_t)(g_dead_errno < 0 ? 0 : g_dead_errno));
    kvp(pfx, "conn_eof", (uint64_t)g_dead_eof);
    kvh(pfx, "crc", crc); kvh(pfx, "fnv", fnv);
#if G2N_TCPFIX
    kvp(pfx, "tcp_ooo_dropped", net_tcp_fix_ooo_dropped - ooo0);
    kvp(pfx, "tcp_trimmed", net_tcp_fix_trimmed - trim0);
    kvp(pfx, "tcp_wnd_updates", net_tcp_fix_wnd_updates - wu0);
#endif
    send_kv(g_text);
    return good ? 0 : -1;
}

/* ---- UDP burst: the PC sends `count` datagrams of `size` bytes at `pps` per second (0 = as fast as it can) ---- */
static int run_udp(int ufd, unsigned n, unsigned count, unsigned size, unsigned pps)
{
    char pfx[16], line[96];
    snprintf(pfx, sizeof pfx, "u%u", n);
    g2n_udp_stat us; g2n_udp_stat_init(&us);
    snprintf(line, sizeof line, "G2N-UDP go pass=%u count=%u size=%u pps=%u", n, count, size, pps);
    send_line(line);
    static uint8_t pkt[2048];
    uint64_t t0 = now_us(), tfirst = 0, tlast = 0, tidle = t0;
    int ended = 0;
    uint64_t pkts_seen = 0;
    while (!ended) {
        struct sockaddr_in from; socklen_t fl = sizeof from;
        ssize_t r = recvfrom(ufd, pkt, sizeof pkt, 0, (struct sockaddr *)&from, &fl);
        uint64_t t = now_us();
        if (r < 0) {
            if (t - tidle > (pkts_seen ? 3000000ull : 15000000ull)) break;   /* idle: the end packets were lost */
            thd_pass();
            continue;
        }
        uint8_t type; uint16_t pass; uint32_t seq;
        if (g2n_udp_parse(pkt, (uint32_t)r, &type, &pass, &seq) != 0) continue;   /* stray traffic does not keep the pass alive */
        tidle = t;
        if (pass != n) continue;
        pkts_seen++;
        if (type == G2N_U_END) { ended = 1; break; }
        if (!tfirst) tfirst = t;
        tlast = t;
        g2n_udp_stat_pkt(&us, seq, (uint32_t)r);
    }
    g2b_kv_init(&g_kv, g_text, sizeof g_text);
    uint64_t span = tlast > tfirst ? tlast - tfirst : 0;
    kvp(pfx, "count", count); kvp(pfx, "size", size); kvp(pfx, "pps", pps);
    kvp(pfx, "got", us.got); kvp(pfx, "missing", g2n_udp_stat_missing(&us)); kvp(pfx, "late", us.late);
    kvp(pfx, "bytes", us.bytes); kvp(pfx, "span_us", span); kvp(pfx, "kbps", g2b_kbps(us.bytes, span));
    kvp(pfx, "end_seen", (uint64_t)ended);
    send_kv(g_text);
    (void)t0;
    return 0;
}

#if G2N_XPORT
/* ---- g2x: the custom UDP transfer (g2x_core.h). The PC streams 1,400-byte datagrams, paced; we deliver them in
   order into the sink and answer with cumulative + selective ACKs. ck: 0 = nothing checked here (the UDP checksum
   only), 1 = CRC-32 per datagram, 2 = per datagram + the file CRC-32 / FNV-1a of netgd-recv ---- */
typedef struct { unsigned pps, pps_min, pps_max; int ck; } xpass_cfg;
static const xpass_cfg XPASSES[] = {
    { 1200, 0, 0, 1 },           /* the rate R178 got through without loss */
    { 2000, 0, 0, 1 },
    { 1500, 800, 4000, 1 },      /* adaptive: +3 pps per ACK with progress, x0.85 per loss event */
    { 1500, 800, 4000, 0 },      /* the network alone */
    { 1500, 800, 4000, 2 },      /* what netgd-recv would compute */
    { 2500, 0, 0, 1 },           /* R178 lost 17 % at this rate: the recovery has to work */
};
static uint8_t g_xslots[G2X_WIN][G2X_PAYLOAD] __attribute__((aligned(32)));

typedef struct { int ck; uint32_t crc, fnv; uint64_t ck_us, copy_us, bytes; } xsink_t;
static void xsink(void *ctx, uint32_t seq, const uint8_t *data, uint16_t len)
{
    xsink_t *x = ctx;
    uint64_t t = now_us();
    size_t o = (size_t)(((uint64_t)seq * G2X_PAYLOAD) % (sizeof g_sink - G2X_PAYLOAD));
    memcpy(g_sink + o, data, len);                     /* stands for the hand-off to the SD writer */
    uint64_t t2 = now_us();
    x->copy_us += t2 - t;
    if (x->ck >= 2) { x->crc = ng_crc32(x->crc, data, len); x->fnv = ng_fnv1a(x->fnv, data, len); x->ck_us += now_us() - t2; }
    x->bytes += len;
    g_rx_total += len;
}

/* the final ACK (DONE, or STOP after the time limit) of the last finished pass: a stray datagram of that pass
   means the PC missed every copy of it, so it gets it again (else the PC would wait for its idle limit) */
static struct { int valid; uint16_t pass; uint8_t ack[G2X_ACK_LEN]; } g_xlast;
static uint8_t g_xack[G2X_ACK_LEN];                    /* the last ACK sent */
static uint8_t g_xpkt[2048] __attribute__((aligned(32)));

static void x_ack(int ufd, g2x_rx *rx, const struct sockaddr_in *to, uint8_t flags)
{
    g2x_ack a;
    g2x_rx_make_ack(rx, &a, flags, now_us());
    g2x_ack_build(g_xack, &a);
    sendto(ufd, g_xack, sizeof g_xack, 0, (const struct sockaddr *)to, sizeof *to);
}

/* 1 when p is a DATA datagram of the finished pass (answered with its final ACK) */
static int x_stray(int ufd, const uint8_t *p, ssize_t n, const struct sockaddr_in *from)
{
    if (!g_xlast.valid || n < 8 || memcmp(p, "G2X1", 4) != 0 || p[4] != G2X_T_DATA ||
        (uint16_t)(p[6] | (p[7] << 8)) != g_xlast.pass) return 0;
    sendto(ufd, g_xlast.ack, sizeof g_xlast.ack, 0, (const struct sockaddr *)from, sizeof *from);
    return 1;
}

/* after the last pass (no next pass answers its strays): until no stray for quiet_ms (> the PC's 500 ms RTO cap) */
static void x_linger(int ufd, unsigned quiet_ms, unsigned max_ms)
{
    if (!g_xlast.valid) return;
    uint64_t t0 = now_us(), tq = t0;
    while (now_us() - tq < quiet_ms * 1000ull && now_us() - t0 < max_ms * 1000ull) {
        struct sockaddr_in f; socklen_t fl = sizeof f;
        ssize_t r = recvfrom(ufd, g_xpkt, sizeof g_xpkt, 0, (struct sockaddr *)&f, &fl);
        if (r >= 0) { if (x_stray(ufd, g_xpkt, r, &f)) tq = now_us(); continue; }
        thd_sleep(1);
    }
}

static int run_xport(int ufd, unsigned n, const xpass_cfg *c)
{
    char pfx[16], line[128];
    snprintf(pfx, sizeof pfx, "x%u", n);
    uint8_t *pkt = g_xpkt;
    static g2x_rx rx;
    xsink_t xs; memset(&xs, 0, sizeof xs); xs.ck = c->ck; xs.fnv = NG_FNV_INIT;
    g2x_rx_init(&rx, (uint16_t)n, PASS_BYTES, g_xslots, xsink, &xs);
    rx.need_crc = c->ck >= 1;
    {   /* whatever is still queued from earlier passes (strays of the previous one are answered) */
        struct sockaddr_in f; socklen_t fl = sizeof f;
        ssize_t r;
        while ((r = recvfrom(ufd, pkt, sizeof g_xpkt, 0, (struct sockaddr *)&f, &fl)) >= 0) { x_stray(ufd, pkt, r, &f); fl = sizeof f; }
    }
    snprintf(line, sizeof line, "G2X go pass=%u bytes=%lu pps=%u min=%u max=%u crc=%d win=%u limit_s=%u", n,
             (unsigned long)PASS_BYTES, c->pps, c->pps_min, c->pps_max, c->ck >= 1, G2X_WIN, (unsigned)(PASS_LIMIT_US / 1000000ull));
    send_line(line);
    struct sockaddr_in peer; memset(&peer, 0, sizeof peer);
    int have_peer = 0;
    const char *status = "done";
    uint64_t tfirst = 0, tlast = now_us();
    while (!g2x_rx_complete(&rx)) {
        struct sockaddr_in from; socklen_t fl = sizeof from;
        ssize_t r = recvfrom(ufd, pkt, sizeof g_xpkt, 0, (struct sockaddr *)&from, &fl);
        uint64_t t = now_us();
        if (r >= 0) {
            int w = g2x_rx_input(&rx, pkt, (size_t)r, t);
            if (w < 0) { x_stray(ufd, pkt, r, &from); continue; }   /* not ours: the previous pass, old UDP bursts */
            if (!have_peer) { peer = from; have_peer = 1; tfirst = t; stage_f("x%u streaming (%s)", n, "g2x"); }
            tlast = t;
            if (w == 1) x_ack(ufd, &rx, &peer, 0);
            continue;                                  /* empty the queue before anything else */
        }
        if (have_peer && g2x_rx_poll(&rx, t)) x_ack(ufd, &rx, &peer, 0);
        if (have_peer && t - tfirst > PASS_LIMIT_US) { status = "time_limit"; break; }
        if (t - tlast > (have_peer ? 3000000ull : 15000000ull)) { status = have_peer ? "idle" : "no_data"; break; }
        thd_pass();
    }
    uint64_t tend = now_us();
    if (have_peer) {                                   /* the end: the PC stops on DONE / STOP */
        for (int i = 0; i < 5; i++) { x_ack(ufd, &rx, &peer, strcmp(status, "done") ? G2X_A_STOP : 0); thd_sleep(3); }
        memcpy(g_xlast.ack, g_xack, sizeof g_xack);    /* strays of this pass get it again (x_stray) */
        g_xlast.pass = (uint16_t)n; g_xlast.valid = 1;
    }
    uint64_t bytes = xs.bytes, span = tfirst && tend > tfirst ? tend - tfirst : 0;
    int good = !strcmp(status, "done") || !strcmp(status, "time_limit");
    say("x%u %s: %lu KB, %lu KB/s, dgrams %u bad %u dups %u gaps %u acks %u", n, status, (unsigned long)(bytes / 1024),
        (unsigned long)g2b_kbps(bytes, span), (unsigned)rx.dgrams, (unsigned)rx.bad, (unsigned)rx.dups, (unsigned)rx.gaps, (unsigned)rx.acks);
    g2b_kv_init(&g_kv, g_text, sizeof g_text);
    kvp(pfx, "pps", c->pps); kvp(pfx, "pps_min", c->pps_min); kvp(pfx, "pps_max", c->pps_max); kvp(pfx, "ck", (uint64_t)c->ck);
    kvp(pfx, "status_ok", (uint64_t)good); kvs(pfx, "status", status);
    kvp(pfx, "bytes", bytes); kvp(pfx, "us", span); kvp(pfx, "kbps", g2b_kbps(bytes, span));
    kvp(pfx, "dgrams", rx.dgrams); kvp(pfx, "delivered", rx.cum); kvp(pfx, "dups", rx.dups); kvp(pfx, "bad", rx.bad);
    kvp(pfx, "gaps", rx.gaps); kvp(pfx, "beyond", rx.beyond); kvp(pfx, "acks", rx.acks);
    kvp(pfx, "copy_us", xs.copy_us); kvp(pfx, "file_ck_us", xs.ck_us);
    kvh(pfx, "crc", xs.crc); kvh(pfx, "fnv", xs.fnv);
    send_kv(g_text);
    return good ? 0 : -1;
}

#endif /* G2N_XPORT */
/* ---- main ---- */
extern void eth_init(void);                /* KOS hardware.c: registers the drivers (only INIT_NET calls it) */
extern uint32_t _fs_dclsocket_get_ip(void);
extern void fs_dclsocket_init_console(void);

static void set4(uint8_t *d, uint32_t v) { d[0] = (uint8_t)(v >> 24); d[1] = (uint8_t)(v >> 16); d[2] = (uint8_t)(v >> 8); d[3] = (uint8_t)v; }

static void ip_str(char *out, size_t n)
{
    snprintf(out, n, "?.?.?.?");
    if (net_default_dev)
        snprintf(out, n, "%u.%u.%u.%u", net_default_dev->ip_addr[0], net_default_dev->ip_addr[1],
                 net_default_dev->ip_addr[2], net_default_dev->ip_addr[3]);
}

static volatile int g_net_rc, g_net_done, g_net_started;
static void *netinit_thd(void *arg) { (void)arg; g_net_rc = net_init(0); g_net_done = 1; return NULL; }

static int g_dcls;                         /* fs_dclsocket is up: shut it down at the end (sends DC00) */

/* Bring the BBA up under KOS. 0 = net_default_dev usable. Every step is on the screen. */
static int bring_up(void)
{
    uint32_t ip = 0, hip = 0, hport = 0;
    int dcl = dcload_type == DCLOAD_TYPE_IP;
    if (dcl) {
        ip = _fs_dclsocket_get_ip();                 /* our IP as dcload-ip has it */
        dcload_gethostinfo(&hip, &hport);            /* dc-tool-ip's IP and port */
    } else {
        ip = (192u << 24) | (168u << 16) | (10u << 8) | 2u;
        hip = (ip & 0xffffff00u) | 1u;
    }
    say("dcload type %d  DC %u.%u.%u.%u  PC %u.%u.%u.%u", dcload_type, ip >> 24, (ip >> 16) & 255, (ip >> 8) & 255, ip & 255,
        hip >> 24, (hip >> 16) & 255, (hip >> 8) & 255, hip & 255);
    if (ip == 0) { say("no IP from dcload: set one by hand"); return -1; }
    say("console off from here (KOS takes the BBA)");
    g_con = 0;
    if (dcl) dbgio_disable();

    stage("eth_init");
    eth_init();
    netif_t *nif;
    int nifs = 0;
    LIST_FOREACH(nif, net_get_if_list(), if_list) {
        set4(nif->ip_addr, ip); set4(nif->netmask, 0xffffff00u);
        set4(nif->broadcast, (ip & 0xffffff00u) | 0xffu); set4(nif->gateway, hip);
        nifs++;
    }
    say("netifs registered: %d", nifs);
    if (!nifs) return -1;

    stage("net_init (no DHCP)");
    say("net_init ... (link up wait, <= %d s)", NET_INIT_MS / 1000);
    uint64_t t0 = timer_ms_gettime64();
    g_net_started = 1;
    kthread_t *th = thd_create(0, netinit_thd, NULL);
    if (!th) g_net_started = 0;
    while (th && !g_net_done && timer_ms_gettime64() - t0 < NET_INIT_MS) thd_sleep(100);
    if (!th || !g_net_done) { say("net_init STUCK after %d s (BBA / link?)", NET_INIT_MS / 1000); return -1; }
    say("net_init rc=%d in %u ms, default dev %s", g_net_rc, (unsigned)(timer_ms_gettime64() - t0),
        net_default_dev ? net_default_dev->name : "NONE");
    if (g_net_rc < 0 || !net_default_dev) return -1;

    /* the driver may have loaded the flashrom ISP settings: force ours */
    set4(net_default_dev->ip_addr, ip); set4(net_default_dev->netmask, 0xffffff00u);
    set4(net_default_dev->broadcast, (ip & 0xffffff00u) | 0xffu); set4(net_default_dev->gateway, hip);
    {
        const uint8_t *m = net_default_dev->mac_addr;
        say("MAC %02x:%02x:%02x:%02x:%02x:%02x", m[0], m[1], m[2], m[3], m[4], m[5]);
    }

    /* ARP of the PC, bounded (fs_dclsocket_init() would spin forever on a missing reply) */
    stage("ARP of the PC");
    uint8_t hb[4], mac[6];
    net_ipv4_parse_address(hip, hb);
    int err = -1;
    t0 = timer_ms_gettime64();
    while (timer_ms_gettime64() - t0 < ARP_MS) {
        err = net_arp_lookup(net_default_dev, hb, mac, NULL, NULL, 0);
        if (err == 0) break;
        thd_sleep(50);
    }
    if (err == 0) {
        say("PC MAC %02x:%02x:%02x:%02x:%02x:%02x (%u ms)", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5],
            (unsigned)(timer_ms_gettime64() - t0));
        net_arp_insert(net_default_dev, mac, hb, 0);
        if (dcl) {
            fs_dclsocket_init_console();
            g_dcls = fs_dclsocket_init() == 0;         /* console stays OFF (dbgio not re-selected): only DC00 at the end */
            say("fs_dclsocket (exit hand-off): %s", g_dcls ? "up" : "failed");
        }
    } else {
        say("PC did not answer ARP in %d s: no route to %u.%u.%u.%u?", ARP_MS / 1000, hb[0], hb[1], hb[2], hb[3]);
        say("(continuing: the PC may reach us)");
    }
    return 0;
}

static void shutdown_net(void)
{
    if (g_dcls) { fs_dclsocket_shutdown(); g_dcls = 0; }   /* DC00: dc-tool-ip ends, dc_auto sees the run finished */
    /* net_init() may still be running in its thread (the STUCK path of bring_up): shutting the stack down under it
     * is worse than leaving it, the program is about to end anyway. */
    if (g_net_started && !g_net_done) { say("net_shutdown skipped: net_init thread still running"); return; }
    net_shutdown();
}

static int fail(const char *why)
{
    say("FAILED: %s", why);
    stage("failed, returning in 20 s");
    thd_sleep(20000);
    g_hb_run = 0;
    return 1;
}

static int read_request(uint8_t want_type, uint32_t max_len, g2n_hdr *h)
{
    uint8_t hdr[G2N_HDR];
    if (recv_all(g_fd, hdr, G2N_HDR, FRAME_TO_MS, NULL) != 0 || g2n_hdr_parse(hdr, h) != 0 || h->type != want_type ||
        h->len > max_len || recv_all(g_fd, g_rxbuf, h->len + 4, FRAME_TO_MS, NULL) != 0 ||
        g2n_frame_crc(hdr, g_rxbuf, h->len) != le32(g_rxbuf + h->len))
        return -1;
    g_txseq = h->seq;
    return 0;
}

int main(int argc, char **argv)
{
    (void)argc; (void)argv;
    bfont_set_encoding(BFONT_CODE_ISO8859_1);
    bfont_set_foreground_color(0xffff);
    bfont_set_background_color(0x0000);
    memset(vram_s, 0, 640 * 480 * 2);
    thd_create(0, heartbeat, NULL);
    say("g2netbench: no GD-ROM access (INIT_CDROM off)");

    if (bring_up() != 0) { int r = fail("network bring-up"); shutdown_net(); return r; }
    char ip[24];
    ip_str(ip, sizeof ip);
    say("IP %s  TCP %u  UDP %u", ip, G2N_TCP_PORT, G2N_UDP_PORT);

    int lfd = socket(AF_INET, SOCK_STREAM, 0);
    int ufd = socket(AF_INET, SOCK_DGRAM, 0);
    if (lfd < 0 || ufd < 0) { say("socket() failed errno=%d", errno); int r = fail("socket"); shutdown_net(); return r; }
    {   /* accepted connections inherit it, window included (before bind / listen: the socket is plain then) */
        uint32_t rb = G2N_LISTEN_RCVBUF;
        int rc = setsockopt(lfd, SOL_SOCKET, SO_RCVBUF, &rb, sizeof rb);
        say("listener SO_RCVBUF %u: %s", (unsigned)rb, rc == 0 ? "ok" : "failed");
    }
    struct sockaddr_in a; memset(&a, 0, sizeof a);
    a.sin_family = AF_INET; a.sin_addr.s_addr = htonl(INADDR_ANY);
    a.sin_port = htons(G2N_TCP_PORT);
    if (bind(lfd, (struct sockaddr *)&a, sizeof a) != 0 || listen(lfd, 1) != 0) {
        say("TCP bind/listen failed errno=%d", errno); int r = fail("listen"); shutdown_net(); return r;
    }
    a.sin_port = htons(G2N_UDP_PORT);
    if (bind(ufd, (struct sockaddr *)&a, sizeof a) != 0) { say("UDP bind failed errno=%d", errno); int r = fail("udp bind"); shutdown_net(); return r; }
    fcntl(ufd, F_SETFL, fcntl(ufd, F_GETFL, 0) | O_NONBLOCK);
    say("listening on %s:%u; waiting for the PC sender", ip, G2N_TCP_PORT);
    stage("waiting for the PC sender");

    struct sockaddr_in peer; socklen_t pl = sizeof peer;
    g_fd = accept_within(lfd, (struct sockaddr *)&peer, &pl, WAIT_PC_MS);
    if (g_fd < 0) {
        if (errno == ETIMEDOUT) { int r = fail("no PC connected"); shutdown_net(); return r; }
        say("accept failed errno=%d", errno); int r = fail("accept"); shutdown_net(); return r;
    }
    say("PC connected");
    stage("handshake");

    g2n_hdr h;
    if (read_request(G2N_T_HELLO, 256, &h) != 0) { int r = fail("bad HELLO"); shutdown_net(); return r; }
    uint8_t ok[44]; memset(ok, 0, sizeof ok);
    ok[0] = 1;                                         /* version */
    ok[4] = (uint8_t)G2N_MAX_DATA; ok[5] = (uint8_t)(G2N_MAX_DATA >> 8); ok[6] = (uint8_t)(G2N_MAX_DATA >> 16);
    memcpy(ok + 34, "g2netbench", 10);
    send_frame(G2N_T_HELLO_OK, ok, sizeof ok, NULL);

    /* PUT starts the measurement (its manifest is ignored) */
    if (read_request(G2N_T_PUT, 4096, &h) != 0) { int r = fail("no PUT"); shutdown_net(); return r; }
    say("PUT received: measuring");
    g2b_kv_init(&g_kv, g_text, sizeof g_text);
    g2b_kv_str(&g_kv, "tool", "g2netbench");
    g2b_kv_str(&g_kv, "dc_ip", ip);
    g2b_kv_u64(&g_kv, "pass_bytes", PASS_BYTES);
    g2b_kv_u64(&g_kv, "pass_limit_s", PASS_LIMIT_US / 1000000ull);
    g2b_kv_u64(&g_kv, "passes", sizeof PASSES / sizeof PASSES[0]);
    g2b_kv_u64(&g_kv, "tcpfix", G2N_TCPFIX);
#if G2N_XPORT
    g2b_kv_u64(&g_kv, "xpasses", sizeof XPASSES / sizeof XPASSES[0]);
#else
    g2b_kv_u64(&g_kv, "xpasses", 0);
#endif
    g2b_kv_u64(&g_kv, "listen_rcvbuf", G2N_LISTEN_RCVBUF);
    send_kv(g_text);

    int failed = 0, nfail = 0;
    for (unsigned i = 0; i < sizeof PASSES / sizeof PASSES[0] && !failed; i++) {
        char nm[32];
        snprintf(nm, sizeof nm, "TCP pass %u", i + 1);
        stage(nm);
        snprintf(g_text, sizeof g_text, "next_pass=p%u", i + 1);
        send_line(g_text);
        if (run_pass(i + 1, &PASSES[i]) != 0) {
            nfail++;
            stage("draining");
            uint64_t d = g_conn_dead ? 0 : drain(DRAIN_IDLE_MS);
            snprintf(g_text, sizeof g_text, "p%u_drained_bytes=%lu", i + 1, (unsigned long)d);
            send_line(g_text);
            say("p%u failed; drained %lu bytes%s", i + 1, (unsigned long)d, g_conn_dead ? " (connection lost)" : "");
            if (g_conn_dead) { failed = 1; break; }
            send_line("note=connection kept after a failed pass");
        }
    }
    if (!failed && !G2N_TCPFIX) {
        static const unsigned pps[] = { 0, 2500, 1200 };
        for (unsigned i = 0; i < sizeof pps / sizeof pps[0]; i++) {
            char nm[32];
            snprintf(nm, sizeof nm, "UDP burst %u", i + 1);
            stage(nm);
            run_udp(ufd, i + 1, 4000, 1400, pps[i]);
        }
#if G2N_XPORT
        for (unsigned i = 0; i < sizeof XPASSES / sizeof XPASSES[0]; i++) {
            char nm[32];
            snprintf(nm, sizeof nm, "g2x pass %u", i + 1);
            stage(nm);
            if (run_xport(ufd, i + 1, &XPASSES[i]) != 0) nfail++;
        }
        stage("g2x linger");
        x_linger(ufd, 700, 3000);                      /* the last pass's strays */
#endif
    }
    snprintf(g_text, sizeof g_text, "passes_failed=%d", nfail);
    send_line(g_text);
    send_line(failed ? "status=failed" : "status=done");
    uint8_t done[1] = { (uint8_t)!failed };
    send_frame(G2N_T_DONE, done, 1, NULL);
    wait_readable(g_fd, 5000);                         /* let the PC close first: our last frames are not cut off */
    say("done%s", failed ? " (connection lost)" : (nfail ? " (some passes failed)" : ""));
    stage(failed ? "done (failed)" : "done");
    close(g_fd); close(lfd); close(ufd);
    thd_sleep(3000);                                   /* the result is readable on the screen */
    g_hb_run = 0;
    shutdown_net();
    return failed;
}
