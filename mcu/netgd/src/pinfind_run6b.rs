//! `ps-run6b`: Run E stage E0b (`docs/research/ag16k-ps-plan-runE.md` 8.3),
//! a child of `pinfind_run6` (its bus helpers, guard, refresh, `srst`, the
//! SECNR check and `end_bsy`). After E-pre as in E0a:
//!
//! - groups 4 (DATA[7:0]) and 1 (INTRQ) on (0xBC, 0xB9; every refresh
//!   reloads both, `GRP_CMDS6`);
//! - the service loop of E0a (0.5 ms: slot 0, slot 1, dev1 slot 0x80,
//!   RESET_SEEN -> `srst`, slot 6 SECNR 0x07 -> ab 56, refresh every
//!   500 ms with DMACKn and the INTRQ rises bounded by the STATUS writes
//!   made);
//! - each new command on dev0 taken as `take_command` does. A PACKET whose
//!   opcode has no data phase (`psload::run6::pkt_no_data`) is answered
//!   CHECK CONDITION / NOT READY as `ide.rs` `finish_check`: slot 5 = 0x03,
//!   slot 3 = 0x20, slot 1 = 0x11 | INTRQ | the command's number
//!   (`check_word`: the core drops it if a newer command was written),
//!   then the numbered ack on slot 0. INTRQ (slot 13) must drop within
//!   20 ms (Holly's Status read), else slot 13 = 0 and ab 49.
//! - a command that is not PACKET, or a packet that asks for a data phase
//!   (REQUEST SENSE, ...), is recorded, not answered, and E0b ends there
//!   (normal end). At most `NPKT_B` answers; the next command after them
//!   ends it too. `OBS_MS` after the last command (variant bits 1:0 = 1:
//!   `OBS_SHORT_MS`), or `E0A_MS`.

use super::*;

#[derive(Clone, Copy)]
struct Pkt {
    t: u32,
    tok: u16,
    tries: u8,
    /// Slots 4 (command | features), 5, 6, 7, 2 at the take.
    w: [u16; t::NPKW_B],
    lvl: u16,
    npk: u8,
    pk: [u16; 6],
    pu: u8,
    lend: u16,
    /// Slot 1 after the 6 pops (the core's BSY).
    s1: u16,
    /// `ANS_*`; slot 1 after the STATUS write; slot 0 after the ack.
    ans: u8,
    s1a: u16,
    hwa: u16,
    /// us from the STATUS write to slot 13 = 0 (0xFFFF: cleared by the
    /// MCU after 20 ms); slot 24 (host Status | AltStatus reads) then.
    irq_us: u16,
    c24: u16,
    /// The writes retried (`t::BRT_*`).
    rt: u8,
}

impl Pkt {
    const fn new() -> Self {
        Pkt {
            t: 0,
            tok: 0,
            tries: 0,
            w: [0; t::NPKW_B],
            lvl: 0,
            npk: 0,
            pk: [0; 6],
            pu: 0,
            lend: 0,
            s1: 0,
            ans: t::ANS_NONE,
            s1a: 0,
            hwa: 0,
            irq_us: 0,
            c24: 0,
            rt: 0,
        }
    }
}

/// Commands answered at most (E0b / E1: `NPKT_B`; E2: `run6e::NPKT_E2`).
#[cfg(not(feature = "ps-run6e"))]
const NPKT: usize = t::NPKT_B;
#[cfg(all(feature = "ps-run6e", not(feature = "ps-run6h")))]
const NPKT: usize = psload::run6e::NPKT_E2;
/// ps-run6h: a ring of the last `run6h::NRING` commands (record `k % NPKT`).
#[cfg(feature = "ps-run6h")]
const NPKT: usize = psload::run6h::NRING;
/// One record more than the answers: the command that ended E0b.
const NREC: usize = NPKT + 1;

struct B {
    n: u8,
    /// STATUS writes with INTRQ made (the INTRQ rises a refresh tolerates).
    nstat: u16,
    /// Answers to a command that a newer one had replaced.
    ndrop: u8,
    stop: u8,
    t0: u32,
    t_last: u32,
    p: [Pkt; NREC],
}

static mut BS: B = B {
    n: 0,
    nstat: 0,
    ndrop: 0,
    stop: t::BSTOP_TIME,
    t0: 0,
    t_last: 0,
    p: [Pkt::new(); NREC],
};

fn get() -> &'static mut B {
    unsafe { &mut *core::ptr::addr_of_mut!(BS) }
}

/// The INTRQ rises (g1gate 0x17) a refresh tolerates: one per STATUS
/// write with INTRQ.
pub(super) fn nans() -> u16 {
    get().nstat
}

#[cfg(not(feature = "ps-run6h"))]
pub(super) fn run(r: &mut Res) -> Result<(), u8> {
    refresh(r, true)?;
    r.done |= t::DONE_GRP;
    to_core()?;
    get().t0 = ms(r);
    let mut seq_last = 0xFFu8;
    // E2: a command recorded and not answered (`serve` true) stops taking
    // commands; the loop goes on (refresh, SRST) for `E2_STOP_OBS_MS`.
    let mut t_stop: Option<u32> = None;
    loop {
        cortex_m::asm::delay(C_SERVICE);
        check()?;
        let hw = crd(t::SL_HW)?;
        let s1 = crd(t::SL_STATUS)?;
        r.core[0] = hw;
        r.core[1] = s1;
        if crd(t::DEV1)? & t::HW_CMD_PEND != 0 {
            return fail(t::AB_DEV1);
        }
        if hw & t::HW_RESET_SEEN != 0 {
            srst(r)?;
        }
        super::ev::e0a_secnr()?;
        let seq = t::cmd_seq(hw);
        if hw & t::HW_CMD_PEND != 0 && seq != seq_last && t_stop.is_none() {
            seq_last = seq;
            let k = get().n as usize;
            take_b(r, hw, k)?;
            r.done |= t::DONE_CMD;
            let (cmd0, op) = {
                let b = get();
                b.n += 1;
                b.t_last = b.p[k].t;
                (b.p[k].w[0] & 0xFF, (b.p[k].pk[0] & 0xFF) as u8)
            };
            let stop = if k >= NPKT {
                Some(t::BSTOP_MAX)
            } else if cfg!(feature = "ps-run6e") {
                None // E2: its table decides (`e2::serve`)
            } else if cmd0 != t::PACKET as u16 {
                Some(t::BSTOP_NONPKT)
            } else if !t::pkt_no_data(op) && !e1_serves(op) {
                Some(t::BSTOP_DATA)
            } else {
                None
            };
            if let Some(st) = stop {
                get().stop = st;
                break;
            }
            if serve(r, k, op)? {
                get().stop = t::BSTOP_E2;
                t_stop = Some(ms(r));
            }
            if cfg!(feature = "ps-run6e") {
                // E2: the observation runs from the end of the answer (a
                // 16-sector read takes ~2 s).
                get().t_last = ms(r);
            }
        }
        let now = ms(r);
        if t::refresh_due(now, r.t_ref) {
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            to_wrap()?;
            refresh(r, false)?;
            to_core()?;
        }
        let now = ms(r);
        let b = get();
        if let Some(ts) = t_stop {
            if now.wrapping_sub(ts) >= E2_STOP_OBS {
                break;
            }
        } else if (b.n > 0 && now.wrapping_sub(b.t_last) >= t::obs_ms(crate::pinfind::variant()))
            || now.wrapping_sub(b.t0) >= t::E0A_MS
        {
            b.stop = t::BSTOP_TIME;
            break;
        }
        if now.wrapping_sub(b.t0) >= t::E0A_MS {
            break;
        }
    }
    r.done |= t::DONE_E0A;
    end_bsy(r)
}

/// ps-run6h: commands taken in all (the ring holds the last `NPKT`).
#[cfg(feature = "ps-run6h")]
static NTOT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "ps-run6h")]
pub(super) fn ntot() -> u32 {
    NTOT.load(Relaxed)
}

/// ps-run6h (B3): E2's loop without its 12 s / 64-command limits. Every
/// command is taken (record `n % NPKT`) and served from E2 / E3's table
/// and the GDI; a reset (SRST, DC_RSTn) is followed by `srst` and the loop
/// goes on. The end: a stop and `E2_STOP_OBS_MS`; `run6h::quiet_ms` with no
/// command after at least one; or `run6h::run_ms`.
#[cfg(feature = "ps-run6h")]
pub(super) fn run(r: &mut Res) -> Result<(), u8> {
    use psload::run6h as h;
    refresh(r, true)?;
    r.done |= t::DONE_GRP;
    to_core()?;
    let v = super::super::b3::var();
    let (run_ms, quiet_ms) = (h::run_ms(v), h::quiet_ms(v));
    get().t0 = ms(r);
    // A DMA read in progress ends at the run's end too.
    super::super::b3::set_run_end(get().t0.wrapping_add(run_ms));
    let mut seq_last = 0xFFu8;
    let mut t_stop: Option<u32> = None;
    let why = loop {
        cortex_m::asm::delay(C_SERVICE);
        check()?;
        let hw = crd(t::SL_HW)?;
        let s1 = crd(t::SL_STATUS)?;
        r.core[0] = hw;
        r.core[1] = s1;
        if crd(t::DEV1)? & t::HW_CMD_PEND != 0 {
            return fail(t::AB_DEV1);
        }
        if hw & t::HW_RESET_SEEN != 0 {
            srst(r)?;
            super::super::b3::count_add(psload::run6h::C_NSRST, 1);
            // A reset clears the core's command state: the next command
            // may carry any number.
            seq_last = 0xFF;
        }
        super::ev::e0a_secnr()?;
        let seq = t::cmd_seq(hw);
        if hw & t::HW_CMD_PEND != 0 && seq != seq_last && t_stop.is_none() {
            seq_last = seq;
            let n = NTOT.fetch_add(1, Relaxed);
            let k = n as usize % NPKT;
            get().p[k] = Pkt::new();
            take_b(r, hw, k)?;
            r.done |= t::DONE_CMD;
            let op = {
                let b = get();
                b.n = (n + 1).min(NPKT as u32) as u8;
                b.t_last = b.p[k].t;
                (b.p[k].pk[0] & 0xFF) as u8
            };
            if serve(r, k, op)? {
                get().stop = t::BSTOP_E2;
                t_stop = Some(ms(r));
            }
            get().t_last = ms(r);
        }
        let now = ms(r);
        if t::refresh_due(now, r.t_ref) {
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            to_wrap()?;
            refresh(r, false)?;
            to_core()?;
        }
        let now = ms(r);
        let b = get();
        if let Some(ts) = t_stop {
            if now.wrapping_sub(ts) >= E2_STOP_OBS {
                break h::END_STOP;
            }
        } else if NTOT.load(Relaxed) > 0 && now.wrapping_sub(b.t_last) >= quiet_ms {
            break h::END_QUIET;
        }
        if now.wrapping_sub(b.t0) >= run_ms {
            break h::END_TIME;
        }
    };
    if why != h::END_STOP {
        get().stop = t::BSTOP_TIME;
    }
    super::super::b3::count_set(h::C_WHY, why as u32);
    super::super::b3::count_set(h::C_NRSTN, super::rstn::count());
    r.done |= t::DONE_E0A;
    end_bsy(r)
}

/// The command snapshot (`take_command`'s way) into record `k`; if PACKET,
/// its 6 words from the FIFO (as `take`).
fn take_b(r: &mut Res, hw: u16, k: usize) -> Result<(), u8> {
    let tm = ms(r);
    let mut tok = hw & t::HW_TOKEN;
    let mut w = [0u16; t::NPKW_B];
    let mut tries = 0u8;
    loop {
        for (i, &a) in [t::SL_CMD, t::SL_IRR, t::SL_SECNR, t::SL_LBAH, t::SL_DEVICE].iter().enumerate() {
            w[i] = crd(a)?;
        }
        tries += 1;
        let again = crd(t::SL_HW)? & t::HW_TOKEN;
        if again == tok || tries >= 4 {
            tok = again;
            break;
        }
        tok = again;
    }
    let p = &mut get().p[k];
    p.t = tm;
    p.tok = tok;
    p.tries = tries;
    p.w = w;
    if w[0] & 0xFF != t::PACKET as u16 {
        return Ok(());
    }
    let c0 = ms(r);
    loop {
        let (lo, hi) = lvl2()?;
        p.lvl = lo;
        if hi > t::PKT_WORDS {
            return fail(t::AB_PKT);
        }
        if lo == t::PKT_WORDS {
            break;
        }
        if ms(r).wrapping_sub(c0) > t::PKT_WAIT_MS {
            return fail(t::AB_PKT);
        }
        cortex_m::asm::delay(s11::cyc(100_000));
        check()?;
    }
    for i in 0..t::PKT_WORDS {
        let (lo, hi) = lvl2()?;
        if !t::pop_ok(lo, hi, t::PKT_WORDS - i) {
            return fail(t::AB_PKT);
        }
        let (v, st) = cpop()?;
        p.pk[i as usize] = v;
        p.npk = i as u8 + 1;
        if !st {
            p.pu |= 1 << i;
        }
    }
    let (_, hi) = lvl2()?;
    p.lend = hi;
    p.s1 = crd(t::SL_STATUS)?;
    if hi != 0 {
        return fail(t::AB_PKT);
    }
    Ok(())
}

/// CHECK CONDITION / NOT READY for record `k` (`finish_check`), then
/// INTRQ down within 20 ms.
///
/// The numbered ack comes FIRST and is read back (COMMAND_PEND 0, the
/// number unchanged): the BIOS writes no next command before INTRQ /
/// BSY = 0, so an ack that lost bit 15 (the plain form) cannot clear a
/// newer command's latch. A newer number there = the command was replaced:
/// nothing is answered (`ANS_DROPPED`), the next pass takes the new one.
/// Then IRR (slot 5), ERROR (slot 3), STATUS 0x11 | INTRQ | number (slot 1;
/// the core drops it if a newer command came), each read back and written
/// once more if it did not take (`PF r6b pkt rt=`, `t::BRT_*`). A STATUS
/// retry carries INTRQ only if it has not risen (slot 13 = 0) and the host
/// has not read Status since (slot 24's low byte); a STATUS that took
/// without bit 8 gets slot 13 = 1 under the same rule. The INTRQ clear
/// writes 0 (every line low), which a lost 1 cannot change.
fn answer(r: &mut Res, k: usize) -> Result<(), u8> {
    let b = get();
    let tok = b.p[k].tok;
    let seq = t::cmd_seq(tok);
    let mut rtb = 0u8;
    cwr(r, t::SL_HW, t::ack_word(tok), false)?;
    let mut hwa = crd(t::SL_HW)?;
    if t::cmd_seq(hwa) == seq && hwa & t::HW_CMD_PEND != 0 {
        rtb |= t::BRT_ACK;
        cwr(r, t::SL_HW, t::ack_word(tok), false)?;
        hwa = crd(t::SL_HW)?;
    }
    b.p[k].hwa = hwa;
    if t::cmd_seq(hwa) != seq {
        let p = &mut b.p[k];
        p.rt = rtb;
        p.ans = t::ANS_DROPPED;
        b.ndrop = b.ndrop.saturating_add(1);
        return Ok(());
    }
    cwr(r, t::SL_IRR, t::IRR_CHECK, false)?;
    if crd(t::SL_IRR)? & 0xFF != t::IRR_CHECK {
        rtb |= t::BRT_IRR;
        cwr(r, t::SL_IRR, t::IRR_CHECK, false)?;
    }
    cwr(r, t::SL_ERROR, t::ERR_NOT_READY, false)?;
    if crd(t::SL_ERROR)? & 0xFF != t::ERR_NOT_READY {
        rtb |= t::BRT_ERR;
        cwr(r, t::SL_ERROR, t::ERR_NOT_READY, false)?;
    }
    let st0 = crd(t::SL_HOSTRD)? & 0xFF;
    let us_c = (MCK_MS / 1000).max(1);
    let c0 = s11::now(r.tb);
    b.nstat = b.nstat.saturating_add(1);
    cwr(r, t::SL_STATUS, t::check_word(tok), false)?;
    let mut s1a = crd(t::SL_STATUS)?;
    let mut i0 = crd(t::SL_INTRQ)? & 1;
    let mut newer = t::cmd_seq(crd(t::SL_HW)?) != seq;
    if !newer && s1a & 0xFF != t::ST_CHECK as u16 {
        let raised = i0 != 0 || crd(t::SL_HOSTRD)? & 0xFF != st0;
        if raised {
            rtb |= t::BRT_ST_NOIRQ;
            cwr(r, t::SL_STATUS, t::status_word(t::ST_CHECK, false, tok), false)?;
        } else {
            rtb |= t::BRT_ST;
            b.nstat = b.nstat.saturating_add(1);
            cwr(r, t::SL_STATUS, t::check_word(tok), false)?;
        }
        s1a = crd(t::SL_STATUS)?;
        i0 = crd(t::SL_INTRQ)? & 1;
        newer = t::cmd_seq(crd(t::SL_HW)?) != seq;
    }
    if !newer && s1a & 0xFF == t::ST_CHECK as u16 && i0 == 0 && crd(t::SL_HOSTRD)? & 0xFF == st0 {
        rtb |= t::BRT_IRQ;
        b.nstat = b.nstat.saturating_add(1);
        cwr(r, t::SL_INTRQ, 1, false)?;
    }
    {
        let p = &mut b.p[k];
        p.s1a = s1a;
        p.rt = rtb;
        p.ans = if newer { t::ANS_DROPPED } else { t::ANS_OK };
    }
    if newer {
        b.ndrop = b.ndrop.saturating_add(1);
    }
    loop {
        let i = crd(t::SL_INTRQ)? & 1;
        let us = s11::now(r.tb).wrapping_sub(c0) / us_c;
        if i == 0 {
            b.p[k].irq_us = us.min(0xFFFE) as u16;
            break;
        }
        if us > t::INTRQ_MAX_MS * 1_000 {
            b.p[k].irq_us = 0xFFFF;
            // R14 first (the groups go: INTRQ is no longer driven), then
            // the latch cleared, then stop.
            s11::master_release();
            let _ = cwr(r, t::SL_INTRQ, 0, false);
            return fail(t::AB_INTRQ_LONG);
        }
        check()?;
    }
    b.p[k].c24 = crd(t::SL_HOSTRD)?;
    Ok(())
}

/// `PF r6b pkt / end`.
pub(super) fn log() {
    let b = get();
    let gap = || cortex_m::asm::delay(C_LOG_GAP);
    #[cfg(feature = "ps-run6h")]
    let (tot, nk) = (NTOT.load(Relaxed) as usize, b.n as usize);
    #[cfg(not(feature = "ps-run6h"))]
    let (tot, nk) = (b.n as usize, (b.n as usize).min(NREC));
    for i in 0..nk {
        // ps-run6h: oldest first, `k` = the command's own number.
        let kk = tot - nk + i;
        #[cfg(feature = "ps-run6h")]
        let k = kk % NPKT;
        #[cfg(not(feature = "ps-run6h"))]
        let k = i;
        let p = &b.p[k];
        #[cfg(not(feature = "ps-run6h"))]
        let _ = kk;
        #[cfg(feature = "ps-run6h")]
        info!(
            "PF r6b pkt k={=u32} t={=u32} tok=0x{=u16:04x} tries={=u8} w={=[?]} lvl={=u16} pk={=[?]} pu=0x{=u8:02x} lend={=u16} s1=0x{=u16:04x} ans={=u8} s1a=0x{=u16:04x} hwa=0x{=u16:04x} irq_us={=u16} c24=0x{=u16:04x} rt=0x{=u8:02x}",
            kk as u32,
            p.t,
            p.tok,
            p.tries,
            &p.w[..],
            p.lvl,
            &p.pk[..p.npk as usize],
            p.pu,
            p.lend,
            p.s1,
            p.ans,
            p.s1a,
            p.hwa,
            p.irq_us,
            p.c24,
            p.rt
        );
        #[cfg(not(feature = "ps-run6h"))]
        info!(
            "PF r6b pkt k={=u8} t={=u32} tok=0x{=u16:04x} tries={=u8} w={=[?]} lvl={=u16} pk={=[?]} pu=0x{=u8:02x} lend={=u16} s1=0x{=u16:04x} ans={=u8} s1a=0x{=u16:04x} hwa=0x{=u16:04x} irq_us={=u16} c24=0x{=u16:04x} rt=0x{=u8:02x}",
            k as u8,
            p.t,
            p.tok,
            p.tries,
            &p.w[..],
            p.lvl,
            &p.pk[..p.npk as usize],
            p.pu,
            p.lend,
            p.s1,
            p.ans,
            p.s1a,
            p.hwa,
            p.irq_us,
            p.c24,
            p.rt
        );
        gap();
    }
    info!(
        "PF r6b end stop={=u8} n={=u8} nstat={=u16} drop={=u8} t0={=u32} t_last={=u32} max={=u8}",
        b.stop,
        b.n,
        b.nstat,
        b.ndrop,
        b.t0,
        b.t_last,
        NPKT as u8
    );
    gap();
    #[cfg(all(feature = "ps-run6c", not(feature = "ps-run6e")))]
    e1_log();
    #[cfg(feature = "ps-run6e")]
    e2::log();
}

// ---- E1 (ps-run6c): REQUEST SENSE served by PIO data-in --------------------------------------------
//
// E0b's loop and answers unchanged; a REQUEST SENSE (0x13) packet is served
// as `ide.rs` `send_data_in` + `complete(0, STATUS_IDLE)` do, with the
// reply of `req_error_reply` (NOT READY / MEDIUM NOT PRESENT,
// `psload::run6::SENSE_NODISC`), cut to the CDB's allocation length
// (byte 4): the numbered ack first (as `answer`), the read FIFO empty, the
// words pushed (slot 9) and counted (slot 10), the byte count (slots 6 / 7,
// SECNR and LBA_LOW_PREV written back as read), IRR 0x02, ERROR 0, STATUS
// 0x58 | INTRQ | number, INTRQ down within 20 ms, the FIFO drained within
// `E1_DRAIN_MS` (ab 57), IRR 0x03, STATUS 0x50 | INTRQ | number, INTRQ
// down within 20 ms. A newer command or a reset on the way ends the
// exchange (the next pass takes it). Every write read back and retried
// once (`PF r6b pkt rt=`), NBS high (s11). `PF r6c sns`.

/// E2's observation after a stop (unused before E2).
#[cfg(feature = "ps-run6e")]
const E2_STOP_OBS: u32 = psload::run6e::E2_STOP_OBS_MS;
#[cfg(not(feature = "ps-run6e"))]
const E2_STOP_OBS: u32 = 0;

#[cfg(not(feature = "ps-run6c"))]
#[inline(always)]
fn e1_serves(_op: u8) -> bool {
    false
}
/// Answer record `k`; true = E2 recorded it without an answer and stops.
#[cfg(not(feature = "ps-run6c"))]
#[inline(always)]
fn serve(r: &mut Res, k: usize, _op: u8) -> Result<bool, u8> {
    answer(r, k).map(|()| false)
}

#[cfg(feature = "ps-run6c")]
fn e1_serves(op: u8) -> bool {
    op == t::REQ_SENSE_OP
}
#[cfg(all(feature = "ps-run6c", not(feature = "ps-run6e")))]
fn serve(r: &mut Res, k: usize, op: u8) -> Result<bool, u8> {
    if op == t::REQ_SENSE_OP {
        sense(r, k)
    } else {
        answer(r, k)
    }
    .map(|()| false)
}
#[cfg(feature = "ps-run6e")]
#[inline(always)]
fn serve(r: &mut Res, k: usize, _op: u8) -> Result<bool, u8> {
    e2::serve(r, k)
}
#[cfg(feature = "ps-run6e")]
#[path = "pinfind_run6e.rs"]
pub(super) mod e2;

/// One REQUEST SENSE exchange: `st` bits 1 acked, 2 staged, 4 data-in
/// STATUS taken, 8 its INTRQ down, 16 drained, 32 completion taken, 64 its
/// INTRQ down, 128 a newer command / reset ended it.
#[cfg(feature = "ps-run6c")]
#[derive(Clone, Copy)]
struct Sns {
    k: u8,
    n: u8,
    st: u8,
    rt: u8,
    /// Read FIFO level before the pushes, after, at the end of the drain.
    lv: [u16; 3],
    irq: [u16; 2],
    drain_us: u32,
    /// Host Data reads (slot 25) after the drain; slot 27 (the previous
    /// command's Status | AltStatus reads) at the end.
    rds: u16,
    prev: u16,
    s1: [u16; 2],
}
#[cfg(feature = "ps-run6c")]
const SNS0: Sns = Sns { k: 0, n: 0, st: 0, rt: 0, lv: [0; 3], irq: [0; 2], drain_us: 0, rds: 0, prev: 0, s1: [0; 2] };
#[cfg(feature = "ps-run6c")]
static mut SN: (u8, [Sns; t::NPKT_B]) = (0, [SNS0; t::NPKT_B]);
#[cfg(feature = "ps-run6c")]
fn sn() -> &'static mut (u8, [Sns; t::NPKT_B]) {
    unsafe { &mut *core::ptr::addr_of_mut!(SN) }
}

#[cfg(feature = "ps-run6c")]
fn us_since(r: &Res, c0: u32) -> u32 {
    s11::now(r.tb).wrapping_sub(c0) / (MCK_MS / 1000).max(1)
}

/// A core write read back (`mask`) and written once more if it differs.
#[cfg(feature = "ps-run6c")]
fn wr_rb(r: &mut Res, a: u8, v: u16, mask: u16, bit: u8, rt: &mut u8) -> Result<(), u8> {
    cwr(r, a, v, false)?;
    if crd(a)? & mask != v & mask {
        *rt |= bit;
        cwr(r, a, v, false)?;
    }
    Ok(())
}

/// INTRQ (slot 13) down within 20 ms of `c0`, else R14 first, slot 13 = 0,
/// ab 49. The time in us.
#[cfg(feature = "ps-run6c")]
fn irq_wait(r: &mut Res, c0: u32) -> Result<u16, u8> {
    loop {
        let i = crd(t::SL_INTRQ)? & 1;
        let us = us_since(r, c0);
        if i == 0 {
            return Ok(us.min(0xFFFE) as u16);
        }
        if us > t::INTRQ_MAX_MS * 1_000 {
            // ps-run6h: the BIOS may read Status seconds later (F0 §9.2:
            // ~2.1 s after the 1ST_READ transfer, the licence screen).
            // INTRQ stays up (driven by the core, group 1 refreshed) and
            // the loop goes on; counted.
            #[cfg(feature = "ps-run6h")]
            {
                super::super::b3::count_add(psload::run6h::C_NINTRQ_LATE, 1);
                return Ok(0xFFFF);
            }
            #[cfg(not(feature = "ps-run6h"))]
            {
                s11::master_release();
                let _ = cwr(r, t::SL_INTRQ, 0, false);
                return fail(t::AB_INTRQ_LONG);
            }
        }
        check()?;
    }
}

/// STATUS `stv` | INTRQ | the number of `tok`, with `answer`'s read-back
/// rules (a retry carries INTRQ only if it has not risen and the host has
/// not read Status since `st0`; a STATUS without bit 8 gets slot 13 = 1
/// under the same rule). (slot 1 after, a newer command came).
#[cfg(feature = "ps-run6c")]
fn post(r: &mut Res, tok: u16, stv: u8, st0: u16, rt: &mut u8) -> Result<(u16, bool), u8> {
    let seq = t::cmd_seq(tok);
    get().nstat = get().nstat.saturating_add(1);
    cwr(r, t::SL_STATUS, t::status_word(stv, true, tok), false)?;
    let mut s1 = crd(t::SL_STATUS)?;
    let mut i0 = crd(t::SL_INTRQ)? & 1;
    if t::cmd_seq(crd(t::SL_HW)?) != seq {
        return Ok((s1, true));
    }
    if s1 & 0xFF != stv as u16 {
        let raised = i0 != 0 || crd(t::SL_HOSTRD)? & 0xFF != st0;
        if raised {
            *rt |= t::BRT_ST_NOIRQ;
        } else {
            *rt |= t::BRT_ST;
            get().nstat = get().nstat.saturating_add(1);
        }
        cwr(r, t::SL_STATUS, t::status_word(stv, !raised, tok), false)?;
        s1 = crd(t::SL_STATUS)?;
        i0 = crd(t::SL_INTRQ)? & 1;
    }
    if s1 & 0xFF == stv as u16 && i0 == 0 && crd(t::SL_HOSTRD)? & 0xFF == st0 {
        *rt |= t::BRT_IRQ;
        get().nstat = get().nstat.saturating_add(1);
        cwr(r, t::SL_INTRQ, 1, false)?;
    }
    Ok((s1, false))
}

#[cfg(feature = "ps-run6c")]
fn sense(r: &mut Res, k: usize) -> Result<(), u8> {
    let mut q = SNS0;
    let mut rt = 0u8;
    q.k = k as u8;
    let res = sense_steps(r, k, &mut q, &mut rt);
    q.rt = rt;
    get().p[k].rt = rt;
    let s = sn();
    if (s.0 as usize) < t::NPKT_B {
        s.1[s.0 as usize] = q;
        s.0 += 1;
    }
    res
}

#[cfg(feature = "ps-run6c")]
fn sense_steps(r: &mut Res, k: usize, q: &mut Sns, rt: &mut u8) -> Result<(), u8> {
    let (tok, alloc) = {
        let p = &get().p[k];
        (p.tok, p.pk[2] & 0xFF)
    };
    let seq = t::cmd_seq(tok);
    let n = (alloc as usize).min(t::SENSE_LEN);
    let nw = (n + 1) / 2;
    q.n = n as u8;
    // The numbered ack first (as `answer`).
    cwr(r, t::SL_HW, t::ack_word(tok), false)?;
    let mut hw = crd(t::SL_HW)?;
    if t::cmd_seq(hw) == seq && hw & t::HW_CMD_PEND != 0 {
        *rt |= t::BRT_ACK;
        cwr(r, t::SL_HW, t::ack_word(tok), false)?;
        hw = crd(t::SL_HW)?;
    }
    {
        let b = get();
        b.p[k].hwa = hw;
        if t::cmd_seq(hw) != seq {
            b.p[k].ans = t::ANS_DROPPED;
            q.st |= 128;
            b.ndrop = b.ndrop.saturating_add(1);
            return Ok(());
        }
        b.p[k].ans = t::ANS_DATA;
    }
    q.st |= 1;
    // Stage the reply, then the byte count, IRR, ERROR.
    q.lv[0] = crd(t::SL_RLVL)?;
    if q.lv[0] != 0 {
        return fail(t::AB_E1);
    }
    // Each push counted (slot 10); a push that did not land is made once
    // more (run6c0 lost 3 of 5), one that landed twice stops (no way to
    // take a word back out).
    for i in 0..nw {
        let w = t::sense_word(&t::SENSE_NODISC, n, i);
        cwr(r, t::SL_FIFO, w, false)?;
        let mut lv = crd(t::SL_RLVL)?;
        if lv == i as u16 {
            *rt |= t::BRT_FIFO;
            cwr(r, t::SL_FIFO, w, false)?;
            lv = crd(t::SL_RLVL)?;
        }
        if lv != i as u16 + 1 {
            q.lv[1] = lv;
            return fail(t::AB_E1);
        }
    }
    q.lv[1] = crd(t::SL_RLVL)?;
    if q.lv[1] as usize != nw {
        return fail(t::AB_E1);
    }
    q.st |= 2;
    let s6 = crd(t::SL_SECNR)?;
    wr_rb(r, t::SL_SECNR, (s6 & 0x00FF) | (n as u16) << 8, 0xFFFF, t::BRT_BC, rt)?;
    let s7 = crd(t::SL_LBAH)?;
    wr_rb(r, t::SL_LBAH, s7 & 0xFF00, 0xFFFF, t::BRT_BC, rt)?;
    wr_rb(r, t::SL_IRR, t::IRR_DATA_IN, 0x00FF, t::BRT_IRR, rt)?;
    wr_rb(r, t::SL_ERROR, 0, 0x00FF, t::BRT_ERR, rt)?;
    // DRQ with INTRQ; the host reads Status, then the data.
    let st0 = crd(t::SL_HOSTRD)? & 0xFF;
    let c0 = s11::now(r.tb);
    let (s1, newer) = post(r, tok, t::ST_DATA_IN, st0, rt)?;
    q.s1[0] = s1;
    if newer {
        q.st |= 128;
        get().p[k].ans = t::ANS_DROPPED;
        return Ok(());
    }
    q.st |= 4;
    q.irq[0] = irq_wait(r, c0)?;
    q.st |= 8;
    let c1 = s11::now(r.tb);
    loop {
        let lv = crd(t::SL_RLVL)?;
        q.lv[2] = lv;
        if lv == 0 {
            break;
        }
        let hw = crd(t::SL_HW)?;
        if t::cmd_seq(hw) != seq || hw & t::HW_RESET_SEEN != 0 {
            q.st |= 128;
            get().p[k].ans = t::ANS_DROPPED;
            return Ok(());
        }
        if us_since(r, c1) > t::E1_DRAIN_MS * 1_000 {
            return fail(t::AB_E1);
        }
        check()?;
    }
    q.drain_us = us_since(r, c1);
    q.rds = crd(t::SL_HOSTDATA)?;
    q.st |= 16;
    // The status phase: IRR 0x03, STATUS 0x50 with INTRQ.
    wr_rb(r, t::SL_IRR, t::IRR_CHECK, 0x00FF, t::BRT_IRR, rt)?;
    let st0 = crd(t::SL_HOSTRD)? & 0xFF;
    let c2 = s11::now(r.tb);
    let (s1, newer) = post(r, tok, t::ST_ATA_IDLE, st0, rt)?;
    q.s1[1] = s1;
    if newer {
        q.st |= 128;
        get().p[k].ans = t::ANS_DROPPED;
        return Ok(());
    }
    q.st |= 32;
    q.irq[1] = irq_wait(r, c2)?;
    q.st |= 64;
    let c24 = crd(t::SL_HOSTRD)?;
    q.prev = crd(t::SL_HOSTRD_PREV)?;
    let p = &mut get().p[k];
    p.s1a = s1;
    p.c24 = c24;
    Ok(())
}

#[cfg(feature = "ps-run6c")]
fn e1_log() {
    let s = sn();
    for j in 0..s.0 as usize {
        let q = &s.1[j];
        info!(
            "PF r6c sns k={=u8} n={=u8} st=0x{=u8:02x} rt=0x{=u8:02x} lv={=[?]} irq={=[?]} drain_us={=u32} rds={=u16} prev=0x{=u16:04x} s1={=[?]}",
            q.k,
            q.n,
            q.st,
            q.rt,
            &q.lv[..],
            &q.irq[..],
            q.drain_us,
            q.rds,
            q.prev,
            &q.s1[..]
        );
    }
}
