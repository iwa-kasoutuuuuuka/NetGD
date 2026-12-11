/* Packet-level model of the firmware's IMAGE_CTL commands and write session (docs:
   common/discimg/src/wsession.rs, mcu/netgd/src/ide.rs).  It is the transport under the
   real src/fwctl.c (fw_xfer), so the packet layouts and the UNIT ATTENTION retry are tested. */
#include <string.h>
#include <stdio.h>
#include "fwctl.h"
#include "fwxfer.h"
#include "simdisk.h"
#include "crc32.h"

int sim_session;
uint8_t sim_caps = 7;
int sim_end_calls = 0, sim_end_mode = -1, sim_begin_calls = 0;
char sim_end_name[128];
int sim_ua_mode;                    /* a UNIT ATTENTION is raised at start and after every END / MOUNT */
int sim_ua_pending, sim_ua_served;
int sim_fail_end;                   /* END of any mode (b4: DISARM) fails: 1 = the session ends anyway, 2 = it stays open */
int sim_status_calls;               /* STATUS (E0 08) packets seen; NetGD b4 (no FW_CAP_SESSION) refuses them */
int sim_fail_end2;                  /* END mode 2 fails (ILLEGAL REQUEST) but still ends the session */
int sim_default_mounts, sim_named_mounts, sim_packets;

int sim_slots[64];
int sim_mounted_number;
int sim_notready_polls;
int sim_gdemu_mounts;
char sim_names[256];
int sim_trace;
int sim_fw_dead;
int sim_mount_in_session;
int sim_tur_calls;
uint32_t sim_fw_version = 0x05200000u;     /* 5.20.0: bytes 00 00 20 05 */
uint32_t fw_xfer_limit_ms;                  /* fwxfer.h; the model answers at once, it only records the limit */
int sim_stock;                              /* a stock GDEMU 6.0 as gdprobe recorded it (record 08) */
int sim_e0_packets;                         /* 0xE0 packets seen (a stock GDEMU must never get one from netgd-t2) */
int sim_ua_on_e0;                           /* the next 0xE0 packet gets a UNIT ATTENTION */
uint32_t sim_probe_limit_max;               /* largest fw_xfer_limit_ms seen with 52 00 / E0 03 (0 counted as 39000) */
uint32_t sim_stack_reserved = 7128, sim_stack_used = 4816, sim_stack_unpainted = 96;   /* STACK (E0 09), with FW_CAP_STACK */
int sim_stack_calls;
static int notready_left;

static char staged[128];

int sim_sdw_refuse;
int sim_arm_calls, sim_disarm_calls, sim_verify_calls;
uint32_t sim_verify_bytes;
static uint32_t v_crc, v_next = 0xFFFFFFFFu;
static uint8_t sdw_why, sdw_end;
int sim_info_calls;
int sim_info_fail_unarmed;          /* INFO (E0 13) fails (CHECK) while no session is armed */
int sim_fw_list[256];                /* NetGD b4: the folders with an image in the firmware's order (0-terminated) */
void sim_sdw_timeout(void) { if (sim_session) sdw_end = 2; sim_session = 0; }

uint32_t sim_bus_status = 3;                /* G1 bus protection (fwxfer.h): 3 passed; fw_bus_enable passes it */
fw_bus_info_t fw_bus_last;
fw_xfer_trace_t fw_xfer_ring[FW_XFER_RING];
fw_xfer_trace_t fw_xfer_fail;
volatile uint32_t fw_xfer_seq;
int sim_recover_calls;
int sim_stuck52;                    /* the next this many 52 00 time out and leave DRQ set (sim_drq_stuck) */
int sim_drq_stuck;                  /* a timed-out data-in phase: every packet times out until fw_xfer_recover */
uint32_t fw_bus_status(void) { return sim_bus_status; }
uint32_t fw_bus_enable(void)
{
    uint32_t before = sim_bus_status;
    fw_bus_last.calls++;
    fw_bus_last.before = before;
    sim_bus_status = 3;
    fw_bus_last.after = 3;
    fw_bus_last.ms = before != 3 ? 1 : 0;
    fw_bus_last.custom_bios = 0;
    return before;
}
int fw_xfer_recover(uint32_t ms, fw_xfer_trace_t *tr)
{
    (void)ms;
    sim_recover_calls++;
    if (!sim_fw_dead) sim_drq_stuck = 0;        /* the data-in phase drained */
    if (tr) { memset(tr, 0, sizeof *tr); tr->step = FWX_DONE; tr->status = 0x50; tr->altstatus = 0x50; tr->bus = sim_bus_status; }
    return sim_fw_dead ? -1 : 0;
}
static int sim_xfer(const uint8_t pkt[12], void *data, uint32_t alloc, uint32_t *got, uint8_t *err);
static int copy_out(const uint8_t *src, uint32_t n, void *data, uint32_t alloc, uint32_t *got);

static void le32(uint8_t *b, uint32_t v) { b[0] = (uint8_t)v; b[1] = (uint8_t)(v >> 8); b[2] = (uint8_t)(v >> 16); b[3] = (uint8_t)(v >> 24); }
static uint32_t rd32(const uint8_t *b) { return (uint32_t)b[0] | (uint32_t)b[1] << 8 | (uint32_t)b[2] << 16 | (uint32_t)b[3] << 24; }

/* NetGD b4's E0 10..13 (mcu/netgd/src/b4_sdw.rs): ARM sets sim_session (device 1 answers), the allow list is
   sim_protect_lba (writes below it refused, counted in sim_violations = INFO's refused), VERIFY reads the image */
static int sdw(const uint8_t *pkt, void *data, uint32_t alloc, uint32_t *got, uint8_t *err)
{
    int key = !memcmp(pkt + 2, "NGSW", 4);
    if (!(sim_caps & FW_CAP_SDW)) { *err = 0x50; return -1; }
    switch (pkt[1]) {
    case 0x10:
        if (!key) { *err = 0x50; return -1; }
        sim_arm_calls++;
        if (sim_sdw_refuse) { sim_session = 0; sdw_why = 5; *err = 0x50; return -1; }
        sim_session = 1;
        sdw_why = 0; sdw_end = 0;
        v_next = 0xFFFFFFFFu;
        return 0;
    case 0x11:
        if (!key) { *err = 0x50; return -1; }
        sim_disarm_calls++;
        if (sim_fail_end == 2) { *err = 0x50; return -1; }  /* fails and the session stays armed */
        if (sim_session) sdw_end = 1;
        sim_session = 0;
        if (sim_fail_end == 1) { *err = 0x50; return -1; }  /* fails after the session ended */
        return 0;
    case 0x12: {
        uint32_t lba = rd32(pkt + 2), bytes = rd32(pkt + 6), done = 0, l = lba;
        int cont = pkt[10] & 1;
        uint8_t b[16], sec[512];
        sim_verify_calls++;
        if (!sim_session || !bytes || bytes > FW_SDW_VERIFY_MAX || (cont && v_next != lba)) { v_next = 0xFFFFFFFFu; *err = 0x50; return -1; }
        if (!cont) v_crc = 0;
        while (done < bytes) {
            uint32_t n = bytes - done < 512 ? bytes - done : 512;
            if (sim_raw_read(l++, 1, sec)) { *err = 0x50; return -1; }
            v_crc = ng_crc32(v_crc, sec, n);
            done += n;
        }
        sim_verify_bytes += bytes;
        v_next = bytes % 512 ? 0xFFFFFFFFu : lba + bytes / 512;
        memset(b, 0, sizeof b);
        memcpy(b, "NGSV", 4);
        le32(b + 4, v_crc);
        le32(b + 8, ~v_crc);
        le32(b + 12, bytes);
        return copy_out(b, sizeof b, data, alloc, got);
    }
    case 0x13: {
        uint8_t b[48];
        sim_info_calls++;
        if (sim_info_fail_unarmed && !sim_session) { *err = 0x50; return -1; }
        memset(b, 0, sizeof b);
        memcpy(b, "NGSW", 4);
        b[4] = 1;
        b[5] = (uint8_t)((sim_session ? FW_SDW_INFO_ARMED : 0) | FW_SDW_INFO_CARD);
        b[6] = sdw_why;
        b[7] = sdw_end;
        le32(b + 12, sim_protect_lba);
        le32(b + 20, (uint32_t)sim_cmd_writes);
        le32(b + 24, (uint32_t)sim_sector_writes);
        le32(b + 28, (uint32_t)sim_sector_reads);
        le32(b + 32, (uint32_t)sim_violations);
        b[44] = (uint8_t)sim_arm_calls;
        return copy_out(b, sizeof b, data, alloc, got);
    }
    default:
        *err = 0x50;
        return -1;
    }
}

static int slot_ok(int n) { for (int i = 0; i < 63 && sim_slots[i]; i++) if (sim_slots[i] == n) return 1; return 0; }

static int name_ok(void)
{
    char *p, up[sizeof sim_names + 2];
    size_t i, l = strlen(staged);
    if (!sim_names[0]) return 1;
    snprintf(up, sizeof up, "|%s|", sim_names);
    for (i = 0; up[i]; i++) if (up[i] >= 'a' && up[i] <= 'z') up[i] = (char)(up[i] - 32);
    {
        char key[160];
        if (l > 120) return 0;
        key[0] = '|';
        for (i = 0; i < l; i++) key[1 + i] = (staged[i] >= 'a' && staged[i] <= 'z') ? (char)(staged[i] - 32) : staged[i];
        key[1 + l] = '|'; key[2 + l] = 0;
        p = strstr(up, key);
    }
    return p != NULL;
}

static void raise_ua(void) { if (sim_ua_mode) sim_ua_pending = 1; }

static int copy_out(const uint8_t *src, uint32_t n, void *data, uint32_t alloc, uint32_t *got)
{
    uint32_t c = n < alloc ? n : alloc;
    if (data) memcpy(data, src, c);
    if (got) *got = c;
    return 0;
}

/* the trace fwxfer_kos.c keeps, from the model's answer (registers: what a drive would show) */
int fw_xfer(const uint8_t pkt[12], void *data, uint32_t alloc, uint32_t *got, uint8_t *err)
{
    fw_xfer_trace_t t;
    uint32_t g = 0;
    uint8_t e = 0;
    int rc = sim_xfer(pkt, data, alloc, &g, &e);
    if (got) *got = g;
    if (err) *err = e;
    memset(&t, 0, sizeof t);
    memset(t.step_ms, 0xFF, sizeof t.step_ms);
    t.seq = fw_xfer_seq + 1;
    memcpy(t.pkt, pkt, 4);
    t.rc = (int8_t)rc;
    t.got = g;
    t.bus = sim_bus_status;
    t.error = e;
    if (rc == 0) { t.step = FWX_DONE; t.status = t.altstatus = 0x50; }
    else if (e) { t.step = FWX_CHECK; t.status = t.altstatus = 0x51; }
    else { t.step = FWX_DRQ; t.timeout = 1; t.status = t.altstatus = 0xFF; t.ireason = 0xFF; t.bytecount = 0xFFFF; }
    fw_xfer_ring[t.seq % FW_XFER_RING] = t;
    fw_xfer_seq = t.seq;
    if (rc) fw_xfer_fail = t;
    return rc;
}

static int sim_xfer(const uint8_t pkt[12], void *data, uint32_t alloc, uint32_t *got, uint8_t *err)
{
    *err = 0;
    if (got) *got = 0;
    sim_packets++;
    if ((pkt[0] == 0x52 && pkt[1] == 0x00) || (pkt[0] == 0xE0 && pkt[1] == 3)) {
        uint32_t l = fw_xfer_limit_ms ? fw_xfer_limit_ms : 39000u;
        if (l > sim_probe_limit_max) sim_probe_limit_max = l;
    }
    if (pkt[0] == 0xE0) sim_e0_packets++;
    if (sim_drq_stuck) return -1;               /* DRQ still set from the last one: no answer (timeout) */
    if (pkt[0] == 0x52 && pkt[1] == 0x00 && sim_stuck52 > 0) { sim_stuck52--; sim_drq_stuck = 1; return -1; }
    if (sim_fw_dead) {                          /* not a NetGD board: nothing answers (timeout, no sense key) */
        if (sim_trace) printf("FW (no answer)\n");
        return -1;
    }
    if (sim_trace) {
        printf("FW");
        for (int i = 0; i < 12; i++) printf(" %02X", pkt[i]);
        printf("\n");
    }
    if (pkt[0] == 0xE0 && sim_ua_on_e0) { sim_ua_on_e0 = 0; *err = 0x60; return -1; }
    if (sim_stock) {                            /* record 08: 52 00 -> 8 bytes; what else stock does is not modelled */
        static const uint8_t v[8] = { 0x00, 0x00, 0x05, 0x02, 0x00, 0x05, 0x20, 0x05 };
        if (sim_ua_pending) { sim_ua_pending = 0; sim_ua_served++; *err = 0x60; return -1; }
        if (pkt[0] == 0x52 && pkt[1] == 0x00) return copy_out(v, 8, data, alloc ? alloc : 8, got);
        *err = 0x50;
        return -1;
    }
    if (sim_ua_pending) {                       /* not executed: CHECK CONDITION, sense key 6 */
        sim_ua_pending = 0;
        sim_ua_served++;
        *err = 0x60;
        return -1;
    }
    if (pkt[0] == 0x00) {                       /* TEST UNIT READY */
        sim_tur_calls++;
        if (notready_left > 0) { notready_left--; *err = 0x20; return -1; }
        return 0;
    }
    if (pkt[0] == 0x52) {                       /* GDEMU: 00 version, 81 step, 82 mount by number */
        if (pkt[1] == 0x00) {
            uint8_t b[8];
            uint32_t v = sim_fw_version;
            memcpy(b, &v, 4);
            memcpy(b + 4, &v, 4);
            return copy_out(b, 8, data, alloc, got);
        }
        if (pkt[1] != 0x81 && pkt[1] != 0x82) { *err = 0x50; return -1; }
        if (sim_session) { sim_mount_in_session++; *err = 0x50; return -1; }
        if (pkt[1] == 0x82 && (sim_caps & (FW_CAP_OGFW | FW_CAP_SDW)) && sim_fw_list[0]) {
            /* b4 (run6h.rs gd_target, B5v5): 52 82 n = the n-th folder with an image; none: refused, the disc stays */
            int n = pkt[2] | pkt[3] << 8, cnt = 0;
            while (cnt < 255 && sim_fw_list[cnt]) cnt++;
            if (n < 1 || n > cnt) { *err = 0x50; return -1; }
            sim_mounted_number = sim_fw_list[n - 1];
            sim_gdemu_mounts++;
            raise_ua();
            notready_left = sim_notready_polls;
            return 0;
        }
        if (pkt[1] == 0x82) {
            int n = pkt[2] | pkt[3] << 8;
            if (n == 0) { sim_mounted_number = 0; sim_gdemu_mounts++; raise_ua(); notready_left = sim_notready_polls; return 0; }
            if (!slot_ok(n)) { *err = 0x50; return -1; }
            sim_mounted_number = n;
        } else {
            int cnt = 0, idx = -1, next;
            while (cnt < 63 && sim_slots[cnt]) { if (sim_slots[cnt] == sim_mounted_number) idx = cnt; cnt++; }
            if (!cnt || (pkt[2] != 0x55 && pkt[2] != 0x44)) { *err = 0x50; return -1; }
            next = pkt[2] == 0x55 ? (idx + 1) % cnt : (idx <= 0 ? cnt - 1 : idx - 1);
            sim_mounted_number = sim_slots[next];
        }
        sim_gdemu_mounts++;
        raise_ua();
        notready_left = sim_notready_polls;
        return 0;
    }
    if (pkt[0] != 0xE0) { *err = 0x50; return -1; }
    if (pkt[1] >= 0x10 && pkt[1] <= 0x13) return sdw(pkt, data, alloc, got, err);
    switch (pkt[1]) {
    case 3: {                                   /* VERSION */
        uint8_t b[32];
        memset(b, 0, sizeof b);
        memcpy(b, "OGDM", 4);
        b[4] = 3;
        b[5] = sim_caps;
        strcpy((char *)b + 8, "sim-0.0");
        return copy_out(b, sizeof b, data, alloc, got);
    }
    case 6:                                     /* WSESSION_BEGIN */
        if (memcmp(pkt + 2, "NGWS", 4) || !(sim_caps & FW_CAP_SESSION) || sim_session) { *err = 0x50; return -1; }
        sim_begin_calls++;
        sim_session = 1;
        return 0;
    case 5: {                                   /* MOUNT_NAME */
        size_t off = (size_t)pkt[2] * 9;
        if (off + 10 > sizeof staged) { *err = 0x50; return -1; }
        if (pkt[2] == 0) memset(staged, 0, sizeof staged);
        memcpy(staged + off, pkt + 3, 9);
        return 0;
    }
    case 2:                                     /* MOUNT */
        if (sim_session) { sim_mount_in_session++; *err = 0x50; return -1; }
        if (pkt[2] == 0xFF) sim_default_mounts++;
        else {
            if (!name_ok()) { *err = 0x50; return -1; }
            sim_named_mounts++;
        }
        raise_ua();
        notready_left = sim_notready_polls;
        return 0;
    case 7: {                                   /* WSESSION_END */
        int mode = pkt[2];
        if (!sim_session) { *err = 0x50; return -1; }       /* END without a session: ILLEGAL REQUEST */
        if (sim_fail_end == 2) { *err = 0x50; return -1; }  /* fails and the session stays open */
        sim_session = 0;
        sim_end_calls++;
        sim_end_mode = mode;
        sim_end_name[0] = 0;
        raise_ua();
        if (sim_fail_end == 1) { *err = 0x50; return -1; }  /* fails after the session ended */
        if (mode == 2) {
            if (sim_fail_end2) { *err = 0x50; return -1; }
            strncpy(sim_end_name, staged, sizeof sim_end_name - 1);
        }
        return 0;
    }
    case 8: {                                   /* STATUS */
        uint8_t b[48];
        uint32_t v;
        sim_status_calls++;
        /* b4 has no STATUS: E0 08 is not one of its E0 commands (b4_ogf.rs b8::decode -> Cmd::Bad, ILLEGAL REQUEST) */
        if (!(sim_caps & FW_CAP_SESSION)) { *err = 0x50; return -1; }
        memset(b, 0, sizeof b);
        memcpy(b, "NGST", 4);
        b[4] = (uint8_t)((sim_session ? FW_ST_SESSION : 0) | (sim_last_ok ? FW_ST_LASTOK : 0));
        v = sim_last_lba;  memcpy(b + 16, &v, 4);
        v = sim_last_n;    memcpy(b + 20, &v, 4);
        v = sim_last_fnv;  memcpy(b + 24, &v, 4);
        v = sim_protect_lba; memcpy(b + 28, &v, 4);
        return copy_out(b, sizeof b, data, alloc, got);
    }
    case 9: {                                   /* STACK (firmware feature stack-hw) */
        uint8_t b[20];
        sim_stack_calls++;
        if (!(sim_caps & FW_CAP_STACK)) { *err = 0x50; return -1; }
        memset(b, 0, sizeof b);
        memcpy(b, "NGSK", 4);
        b[4] = 1;
        memcpy(b + 8, &sim_stack_reserved, 4);
        memcpy(b + 12, &sim_stack_used, 4);
        memcpy(b + 16, &sim_stack_unpainted, 4);
        return copy_out(b, sizeof b, data, alloc, got);
    }
    default:
        *err = 0x50;
        return -1;
    }
}
