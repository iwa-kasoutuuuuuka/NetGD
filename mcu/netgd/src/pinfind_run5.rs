//! `ps-run5`: Run C, the status answers on the v55g image (`psload::run5`,
//! plans `docs/research/ag16k-ps-plan-run4.md` 3.4 and
//! `docs/research/ag16k-ps-plan-run5-fw.md`), run inside the hold
//! (CONF_DONE .. nCONFIG low) by `sweep3::full_r4` in place of Run B's walk.
//!
//! Set-up exactly as Run B (`pinfind_run4.rs`, copied here so the ps-run4
//! build stays byte-identical): PA30 low, PA26 low, the pre-H16 words, PCK0,
//! status, clear, R14 low, G0. Then the mode-3 steps of [`t::STEPS`]: walk0
//! (one DATA ball low), bsy (0x80), walk1 (one DATA ball high, seven low)
//! and, only if those name one consistent D7 that is the v5.5 DATA7 ball
//! ([`t::ready_allowed`]), ready (0x50). Every step: stage, check, ARM, poll
//! (follow, mismatch, AltStatus reads per window, time), judge, then every
//! DATA ball left low driven back to 1 (one AltStatus read each, v5.5 DATA7
//! first), passive, snapshot. R14 is released first on every exit.
//!
//! Every wrapper read of 0x40..0xFF is a command and goes through [`cmd`]
//! ([`t::cmd_allowed5`]: Run B's list plus mode 3 and the pattern / mask
//! nibbles the table uses; never core_run, group enables, INTRQ / DMARQ).

use super::s11::{self, read};
use super::{tb, TRIPPED};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use defmt::info;
use embassy_time::Instant;
use psload::run5 as t;
use psload::sweep8::{L_CONF_DONE, L_NSTATUS};

/// Run C never stages INTRQ / DMARQ (for `PF r4 cfg src=`).
pub const SOURCE_ON: bool = false;
#[cfg(feature = "ps-run4-source")]
compile_error!("ps-run5 never drives INTRQ / DMARQ: build it without ps-run4-source");

const MCK_MS: u32 = bootcore::part::MCK_HZ / 1000;
const C_POLL: u32 = s11::cyc(t::POLL_US * 1_000);
const C_MASTER: u32 = s11::cyc(t::MASTER_SETTLE_US * 1_000);
const C_SHORT: u32 = s11::cyc(10_000);
const C_LOG_GAP: u32 = bootcore::part::MCK_HZ / 50;

/// st_arm, st_end, pulses, follow, mis, AltStatus reads during the step.
const NST: usize = 6;
/// Snapshots per step: before, right after the step, after the restores,
/// after the passive window (and a second restore if the Dreamcast wrote).
const NSN: usize = 4;
/// The last restore's read-back: ball, st_arm, st_end, pulses, follow, mis.
const NRL: usize = 6;

#[derive(Clone, Copy)]
struct PRec {
    ran: bool,
    ab: u8,
    st: [u16; NST],
    nsnap: u8,
    snap: [[u16; t::NSNAP_W]; NSN],
    /// DATA balls found low (needed a restore) / restored, and restore steps run.
    rneed: u16,
    rok: u16,
    rcnt: u8,
    rlast: [u16; NRL],
    react: bool,
    /// The Dreamcast wrote during the step itself (the per-ball pattern
    /// check was skipped).
    wrote: bool,
    /// DATA8..15 driven to 1 before the step ([`t::refresh_upper`]).
    fr: u16,
    /// 0x1A and the 8 capture words right after the step (counters and
    /// captures are cleared right before it).
    cap: [u16; NCAP],
}

impl PRec {
    const fn new() -> Self {
        PRec { ran: false, ab: 0, st: [0; NST], nsnap: 0, snap: [[0; t::NSNAP_W]; NSN], rneed: 0, rok: 0, rcnt: 0, rlast: [0; NRL], react: false, wrote: false, fr: 0, cap: [0; NCAP] }
    }
}

const NCAP: usize = 1 + t::NCAP_W;

struct Res {
    ab: u8,
    tb: bool,
    done: u8,
    pre: [u16; t::NPRE],
    pre_n: u8,
    pre_bad: u8,
    pre_unst: u8,
    pre_h16: bool,
    st_on: u16,
    st_clr: u16,
    stage0: u16,
    seq0: u16,
    lv2_0: u16,
    flt0: u16,
    st_held: u16,
    g0: [[u16; t::NSNAP_W]; 2],
    g0_n: u8,
    nstep: u8,
    /// 1 + the index of the step the run stopped in (0: none).
    stop: u8,
    ready: bool,
    steps: [PRec; t::NSTEPS],
    /// 0x1A and the 8 capture words at the exit (after the end dwell):
    /// cycles after the last step's own capture read (e.g. after a stop).
    cap_end: [u16; NCAP],
    /// The end refresh of DATA8..15 (success only) and the end dwell:
    /// samples {AltStatus count, DATA} every [`t::DWELL_MS`].
    endrec: PRec,
    dwell: [[u16; 2]; t::NDWELL],
    dwell_n: u8,
    fin: [u16; t::NFIN],
    fin_n: u8,
    us: u32,
}

impl Res {
    const fn new() -> Self {
        Res {
            ab: t::AB_NONE,
            tb: false,
            done: 0,
            pre: [0; t::NPRE],
            pre_n: 0,
            pre_bad: 0,
            pre_unst: 0,
            pre_h16: false,
            st_on: 0,
            st_clr: 0,
            stage0: 0,
            seq0: 0,
            lv2_0: 0,
            flt0: 0,
            st_held: 0,
            g0: [[0; t::NSNAP_W]; 2],
            g0_n: 0,
            nstep: 0,
            stop: 0,
            ready: false,
            steps: [PRec::new(); t::NSTEPS],
            cap_end: [0; NCAP],
            endrec: PRec::new(),
            dwell: [[0; 2]; t::NDWELL],
            dwell_n: 0,
            fin: [0; t::NFIN],
            fin_n: 0,
            us: 0,
        }
    }
}

static mut RES: Res = Res::new();
static UNST: AtomicU32 = AtomicU32::new(0);
/// INTRQ rises at the baseline (never driven; any new rise stops the run).
static INTRQ0: AtomicU32 = AtomicU32::new(0);

fn res() -> &'static mut Res {
    unsafe { &mut *core::ptr::addr_of_mut!(RES) }
}

/// Run C (the measurement of `load_measure`). On return R14 has been
/// released first, then PCK0, then every other line.
pub fn tests(l: u8) -> u32 {
    let t0 = Instant::now();
    let r = res();
    r.ab = run_tests(r, l);
    s11::release_all();
    r.us = (Instant::now() - t0).as_micros() as u32;
    r.us
}

fn run_tests(r: &mut Res, l: u8) -> u8 {
    if TRIPPED.load(Relaxed) {
        return t::AB_TRIP;
    }
    if l != L_NSTATUS | L_CONF_DONE {
        return t::AB_LINES;
    }
    if !s11::all_touchable() {
        return t::AB_BOOT;
    }
    r.tb = tb::ensure(false).ok;
    s11::setup_lines();

    if !s11::line_low(t::CORE_RST_PIN) || !s11::line_low(t::WRAP_PIN) {
        return t::AB_TRIP;
    }
    cortex_m::asm::delay(C_SHORT);

    for (i, &a) in t::PRE_ADDRS.iter().enumerate() {
        if a >= 0x40 {
            match read(t::W_ST) {
                Some((t::ST_PRE, true)) => {}
                Some(_) => {
                    r.pre_bad = r.pre_bad.saturating_add(1);
                    r.pre_h16 = true;
                    return t::AB_PRE;
                }
                None => return t::AB_TRIP,
            }
        }
        let Some((w, st)) = read(a) else { return t::AB_TRIP };
        r.pre[i] = w;
        r.pre_n = i as u8 + 1;
        if !st {
            r.pre_unst = r.pre_unst.saturating_add(1);
        }
        if Some(w) != t::pre_model(a) {
            r.pre_bad = r.pre_bad.saturating_add(1);
        }
    }
    if r.pre.iter().all(|&w| w == 0xFFFF) {
        return t::AB_DEAD;
    }
    if r.pre_unst != 0 {
        return t::AB_UNST;
    }
    if r.pre_bad != 0 {
        return t::AB_PRE;
    }
    r.done |= 1;
    if !s11::state_ok() {
        return s11::abort();
    }

    if !s11::pck0_on() {
        s11::pck0_off();
        return t::AB_PCK;
    }
    r.done |= 2;
    let out = run_c(r);

    // Every exit: R14 first, then the end dwell (reads only, nothing can
    // drive; H16 still runs so the live levels are sampled), then H16, then
    // the final words (reads below 0x40 only, combinational), then
    // `release_all` in `tests`.
    s11::master_release();
    dwell(r);
    let _ = caps(&mut r.cap_end);
    s11::pck0_off();
    for (k, &a) in t::FIN.iter().enumerate() {
        let Some((w, _)) = read(a) else { break };
        r.fin[k] = w;
        r.fin_n = k as u8 + 1;
    }
    match out {
        Ok(()) => t::AB_NONE,
        Err(ab) => ab,
    }
}

fn check() -> Result<(), u8> {
    if s11::state_ok() {
        Ok(())
    } else {
        s11::master_release();
        Err(s11::abort())
    }
}

fn rdw(a: u8) -> Result<u16, u8> {
    for _ in 0..4 {
        let (w, st) = read(a).ok_or(t::AB_TRIP)?;
        if st {
            return Ok(w);
        }
        UNST.fetch_add(1, Relaxed);
    }
    Err(t::AB_UNST)
}

/// A command read. Only [`t::cmd_allowed5`].
fn cmd(a: u8) -> Result<(), u8> {
    if !t::cmd_allowed5(a) {
        s11::master_release();
        return Err(t::AB_CMD);
    }
    read(a).ok_or(t::AB_TRIP)?;
    Ok(())
}

fn fail<T>(ab: u8) -> Result<T, u8> {
    s11::master_release();
    Err(ab)
}

/// R14 released at once, then STOP, then `ab`.
fn stop<T>(ab: u8) -> Result<T, u8> {
    s11::master_release();
    let _ = cmd(t::C_STOP);
    Err(ab)
}

fn snap(w: &mut [u16; t::NSNAP_W]) -> Result<(), u8> {
    for (k, &a) in t::SNAP.iter().enumerate() {
        w[k] = rdw(a)?;
    }
    Ok(())
}

/// No DC_RSTn fall, no new INTRQ rise, no mismatching sample beyond `mis`,
/// every ball at rest.
fn quiet(w: &[u16; t::NSNAP_W], mis: u16) -> Result<(), u8> {
    if w[t::SN_RST] != 0 {
        return fail(t::AB_RST);
    }
    if w[t::SN_INTRQ] as u32 != INTRQ0.load(Relaxed) {
        return fail(t::AB_INTRQ);
    }
    if w[t::SN_MIS] != mis {
        return fail(t::AB_MISMATCH);
    }
    if !t::at_rest5(w[t::SN_LV0], w[t::SN_LV1]) {
        return fail(t::AB_LEVEL);
    }
    Ok(())
}

fn watch(dwt: bool, ms: u32) -> Result<(), u8> {
    let c0 = s11::now(dwt);
    let n = ms * MCK_MS;
    while s11::now(dwt).wrapping_sub(c0) < n {
        if let Err(ab) = s11::wait_ms(dwt, t::WATCH_MS) {
            return fail(ab);
        }
        let st = rdw(t::W_ST)?;
        if let Some(ab) = t::health(st) {
            return fail(ab);
        }
        if st & (t::ST_ARMED | t::ST_DRIVING) != 0 {
            return fail(t::AB_STATUS);
        }
    }
    Ok(())
}

/// Per step: reacted, ran (the D7 decision and the ready gate).
fn flags(r: &Res) -> ([bool; t::NSTEPS], [bool; t::NSTEPS]) {
    let (mut react, mut ran) = ([false; t::NSTEPS], [false; t::NSTEPS]);
    for (k, s) in r.steps.iter().enumerate() {
        react[k] = s.react;
        ran[k] = s.ran;
    }
    (react, ran)
}

fn caps(w: &mut [u16; NCAP]) -> Result<(), u8> {
    w[0] = rdw(t::W_LV2)?;
    for k in 0..t::NCAP_W {
        w[1 + k] = rdw(t::W_CAP + k as u8)?;
    }
    Ok(())
}

fn run_c(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    let c0 = s11::now(dwt);
    loop {
        let st = rdw(t::W_ST)?;
        r.st_on = st;
        if st == t::ST_IDLE {
            break;
        }
        if s11::now(dwt).wrapping_sub(c0) > t::ALIVE_WAIT_MS * MCK_MS {
            return fail(t::AB_STATUS);
        }
        check()?;
        cortex_m::asm::delay(s11::cyc(100_000));
    }
    cmd(t::C_CLEAR)?;
    cortex_m::asm::delay(C_SHORT);
    r.st_clr = rdw(t::W_ST)?;
    r.stage0 = rdw(t::W_STAGE)?;
    r.seq0 = rdw(t::W_SEQ)?;
    r.lv2_0 = rdw(t::W_LV2)?;
    r.flt0 = rdw(t::W_FAULT_LO)? | rdw(t::W_FAULT_HI)? | rdw(t::W_F0)?;
    if r.st_clr != t::ST_IDLE
        || r.stage0 != t::STAGE_RESET
        || r.seq0 != 0
        || r.lv2_0 & t::LV2_MASK != t::LV2_IDLE
        || r.flt0 != 0
    {
        return fail(t::AB_STATUS);
    }
    r.done |= 4;
    check()?;

    if !s11::line_low(t::MASTER_PIN) {
        return fail(t::AB_TRIP);
    }
    cortex_m::asm::delay(C_MASTER);
    r.st_held = rdw(t::W_ST)?;
    if r.st_held != t::ST_HELD {
        return fail(t::AB_STATUS);
    }

    // G0: passive baseline.
    snap(&mut r.g0[0])?;
    r.g0_n = 1;
    INTRQ0.store(r.g0[0][t::SN_INTRQ] as u32, Relaxed);
    quiet(&r.g0[0], 0)?;
    watch(dwt, t::G0_MS)?;
    snap(&mut r.g0[1])?;
    r.g0_n = 2;
    let g = &r.g0[1];
    quiet(g, 0)?;
    if g[t::SN_ALT] == r.g0[0][t::SN_ALT] || g[t::SN_RDO] != 0 || g[t::SN_WR] != 0 || g[t::SN_DMACK] != 0 {
        return fail(t::AB_POLL);
    }
    if g[7] != 0 {
        return fail(t::AB_STATUS);
    }
    r.done |= 8;

    for i in 0..t::NSTEPS {
        let p = &t::STEPS[i];
        if i == t::READY_IX {
            let (react, ran) = flags(r);
            if !t::ready_allowed(&react, &ran) {
                // The BIOS is no longer idle: 0x50 skipped, walk1 goes on.
                continue;
            }
            r.ready = true;
        }
        // Fresh counters and captures for every step (the status is
        // checked first: the clear also drops the sticky DC_RSTn flag).
        if t::CLEAR_EACH_STEP {
            let st = rdw(t::W_ST)?;
            if let Some(ab) = t::health(st) {
                return fail(ab);
            }
            check()?;
            cmd(t::C_CLEAR)?;
            cortex_m::asm::delay(C_SHORT);
            let st = rdw(t::W_ST)?;
            if let Some(ab) = t::health(st) {
                return fail(ab);
            }
            if st & t::ST_ARMED != 0 {
                return fail(t::AB_STATUS);
            }
            INTRQ0.store(0, Relaxed);
        }
        r.stop = i as u8 + 1;
        let rec = &mut r.steps[i];
        rec.ran = true;
        let out = pstep(dwt, p, rec, i == t::READY_IX);
        r.nstep = i as u8 + 1;
        // This step's captures (reads below 0x40 only), pass or fail.
        let _ = caps(&mut rec.cap);
        if let Err(ab) = out {
            rec.ab = ab;
            // R14 is released; a last snapshot (reads only) shows what the
            // Dreamcast did (run 5d: it wrote its packet after the stop).
            let k = rec.nsnap as usize;
            if k >= 1 && k < NSN && snap(&mut rec.snap[k]).is_ok() {
                rec.nsnap = k as u8 + 1;
            }
            if rec.nsnap >= 2 {
                rec.react = t::reacted(&rec.snap[0], &rec.snap[rec.nsnap as usize - 1]);
            }
            return fail(ab);
        }
        // A walk0 ball whose pattern check was skipped (Holly wrote) is not
        // proven to be its own net: no multi-low step after it.
        if t::walk0_unproven(p, rec.wrote) {
            rec.ab = t::AB_UNPROVEN;
            return fail(t::AB_UNPROVEN);
        }
        // The last step of its kind passed: that stage is done.
        if i == t::last_of(p.kind) {
            r.done |= match p.kind {
                t::K_WALK0 => t::DONE_WALK0,
                t::K_BSY => t::DONE_BSY,
                t::K_WALK1 => t::DONE_WALK1,
                _ => t::DONE_READY,
            };
        }
    }
    r.stop = 0;
    // DATA8..15 back to 1 at the end (they drift by themselves).
    check()?;
    refresh(dwt, &mut r.endrec)?;
    Ok(())
}

/// The end dwell: [`t::NDWELL`] samples of {AltStatus count, DATA}, one
/// every [`t::DWELL_MS`]. R14 is released (nothing driven); stops at a trip.
fn dwell(r: &mut Res) {
    for k in 0..t::NDWELL {
        if k > 0 && s11::wait_ms(r.tb, t::DWELL_MS).is_err() {
            return;
        }
        let (Ok(a), Ok(d)) = (rdw(t::W_ALT), rdw(t::W_LV0)) else { return };
        r.dwell[k] = [a, d];
        r.dwell_n = k as u8 + 1;
    }
}

/// Every DATA ball left low driven back to 1: one restore step per ball
/// (v5.5 DATA7 first), up to [`t::RESTORE_ROUNDS`] rounds (a ball whose
/// level changed under the ARM is retried in the next round).
fn restore_data(dwt: bool, rec: &mut PRec, mask: u16) -> Result<(), u8> {
    for _ in 0..t::RESTORE_ROUNDS {
        let lv0 = rdw(t::W_LV0)? | !mask;
        if lv0 == 0xFFFF {
            return Ok(());
        }
        for &d in t::RESTORE_ORDER.iter() {
            if lv0 >> d & 1 != 0 {
                continue;
            }
            rec.rneed |= 1 << d;
            rec.rcnt = rec.rcnt.saturating_add(1);
            match anchor(dwt, d, false, &mut rec.rlast) {
                Ok(()) => rec.rok |= 1 << d,
                Err(AB_SOFT) => {}
                // No AltStatus read in 43.7 ms: the BIOS left its poll
                // (R14 already released by the step).
                Err(t::AB_EXPIRED) => return Err(t::AB_NOPOLL),
                Err(ab) => return Err(ab),
            }
        }
    }
    // DATA[15:8] drifts by itself (third Run C run): judged on DATA[7:0].
    if rdw(t::W_LV0)? & t::LOWER != t::LOWER {
        return fail(t::AB_RESTORE);
    }
    Ok(())
}

/// Internal: the ball was not low any more (at the level read or at the
/// ARM, g1gate refusal 5): nothing driven, retry in the next round.
const AB_SOFT: u8 = 0xFE;

/// DATA8..15 to a solid 1 before a multi-low step: one AltStatus read each,
/// the level step if the ball reads 1, the restore if it reads 0 (a ball
/// that changes under the ARM is tried once more).
fn refresh(dwt: bool, rec: &mut PRec) -> Result<(), u8> {
    for &d in t::UPPER.iter() {
        let mut ok = false;
        for _ in 0..2 {
            let level = rdw(t::W_LV0)? >> d & 1 != 0;
            if !level {
                // found low (drifted): logged as `rn` with the restores
                rec.rneed |= 1 << d;
            }
            match anchor(dwt, d, level, &mut rec.rlast) {
                Ok(()) => {
                    if !level {
                        rec.rok |= 1 << d;
                    }
                    ok = true;
                    break;
                }
                Err(AB_SOFT) => {}
                Err(t::AB_EXPIRED) => return Err(t::AB_NOPOLL),
                Err(ab) => return Err(ab),
            }
        }
        if !ok {
            return fail(t::AB_LEVEL);
        }
        rec.fr |= 1 << d;
    }
    Ok(())
}

/// One drive of DATA `d` to 1 for one AltStatus read strobe, short expiry
/// (2.6 poll periods): `level` = the ball is at 1 (Run B's level step,
/// mode 1), else Run B's restore (mode 2, the rest flag inverted).
fn anchor(dwt: bool, d: u8, level: bool, out: &mut [u16; NRL]) -> Result<(), u8> {
    let e = t::anchor_entry(d, level);
    let n = t::anchor_step(level).2;
    *out = [e.b as u16, 0, 0, 0, 0, 0];
    // Every staging register the active words show, the mask included: a
    // mode-3 step leaves its mask staged and the ARM copies it into 0x1B
    // (Run C 2026-11-28, ab 18 at the first restore).
    for a in t::anchor_cmds(d, level) {
        cmd(a)?;
    }
    let (s9, msk, a0, a1) = t::anchor_words(d, level);
    if rdw(t::W_STAGE)? != s9 || rdw(t::W_PATMSK)? >> 8 != msk || rdw(t::W_SEQ)? & 0x3F != n as u16 {
        return fail(t::AB_STAGE);
    }
    if t::ball_level(rdw(t::W_LV0)?, rdw(t::W_LV1)?, e.b) != e.rest {
        return Err(AB_SOFT);
    }
    let st0 = rdw(t::W_ST)?;
    if let Some(ab) = t::health(st0) {
        return fail(ab);
    }
    if st0 & t::ST_ARMED != 0 {
        return fail(t::AB_STATUS);
    }
    let mis0 = rdw(t::W_MIS)?;
    check()?;
    cmd(t::C_ARM)?;
    let c0 = s11::now(dwt);
    let st_arm = rdw(t::W_ST)?;
    out[1] = st_arm;
    if st_arm & t::ST_FAULT != 0 {
        return stop(t::AB_FAULT);
    }
    if t::st_ref(st_arm) == t::REF_LEVEL {
        return Err(AB_SOFT);
    }
    if t::st_ref(st_arm) != 0 || st_arm & (t::ST_ARMED | t::ST_DONE) == 0 {
        return fail(t::AB_REFUSED);
    }
    if st_arm & t::ST_ARMED != 0 {
        if rdw(t::W_ACT0)? != a0 || rdw(t::W_ACT1)? != a1 {
            return stop(t::AB_STAGE);
        }
    }
    let lim = (t::E_SHORT_MS + t::HANG_MARGIN_MS) * MCK_MS;
    let mut st = st_arm;
    while st & t::ST_ARMED != 0 {
        cortex_m::asm::delay(C_POLL);
        check()?;
        st = rdw(t::W_ST)?;
        if let Some(ab) = t::health(st) {
            return stop(ab);
        }
        let p = rdw(t::W_PULSES)?;
        let f = rdw(t::W_FOLLOW)?;
        let m = rdw(t::W_MIS)?.wrapping_sub(mis0);
        if let Some(ab) = t::poll_verdict(p, f, m) {
            *out = [e.b as u16, st_arm, st, p, f, m];
            return stop(ab);
        }
        if s11::now(dwt).wrapping_sub(c0) > lim {
            return stop(t::AB_HANG);
        }
    }
    let pulses = rdw(t::W_PULSES)?;
    let follow = rdw(t::W_FOLLOW)?;
    let faults = rdw(t::W_FAULT_LO)? as u32 | (rdw(t::W_FAULT_HI)? as u32) << 16;
    let mis = rdw(t::W_MIS)?.wrapping_sub(mis0);
    *out = [e.b as u16, st_arm, st, pulses, follow, mis];
    let s = t::Step { st_arm, st, pulses, follow, faults, mis };
    match t::judge(&s, n) {
        t::AB_NONE => Ok(()),
        ab => fail(ab),
    }
}

/// One mode-3 step `p`: snapshot (everything at rest), stage, check the
/// staging and the levels, ARM, poll until disarmed (fault / health /
/// follow / mismatch / AltStatus reads per window / time: R14 released at
/// once), read back, judge, restore DATA, passive, snapshot.
fn pstep(dwt: bool, p: &t::Pat, rec: &mut PRec, ready: bool) -> Result<(), u8> {
    check()?;
    if rdw(t::W_ID)? != t::ID_WORD || rdw(t::W_VER)? != t::VERSION {
        return fail(t::AB_ID);
    }
    // The never-driven upper byte to a solid 1 before several balls fall
    // together (second Run C run: it drifted to 0xCC in the bsy step).
    // Also before a walk0 step if the upper byte is not all 1: ab 34 needs
    // it at 1 when the step starts.
    let lv0 = rdw(t::W_LV0)?;
    if lv0 & t::LOWER != t::LOWER {
        return fail(t::AB_LEVEL);
    }
    if t::refresh_upper(p) || lv0 != 0xFFFF {
        refresh(dwt, rec)?;
    }
    snap(&mut rec.snap[0])?;
    rec.nsnap = 1;
    // Mismatching samples stop the run and the counter is cleared at the
    // init and before ready: it must still be 0 here.
    quiet(&rec.snap[0], 0)?;

    #[rustfmt::skip]
    let cmds = [
        t::c_ball(t::PAT_SEL), t::c_mode(t::MODE_PAT), t::c_w(t::PAT_W), t::c_rest(t::PAT_REST), t::c_exp(true),
        t::c_n(p.n), t::c_pat_lo(p.pat), t::c_pat_hi(p.pat >> 4), t::c_msk_lo(p.mask), t::c_msk_hi(p.mask >> 4),
    ];
    for a in cmds {
        cmd(a)?;
    }
    let (s9, sa) = t::pat_stage(p);
    if rdw(t::W_STAGE)? != s9 || rdw(t::W_PATMSK)? != sa || rdw(t::W_SEQ)? & 0x3F != p.n as u16 {
        return fail(t::AB_STAGE);
    }
    // DATA[7:0] at 1 (g1gate checks the masked ones again at the ARM); a
    // walk0 step also needs DATA[15:8] at 1 (its bridge check).
    let lv = rdw(t::W_LV0)?;
    if lv & t::LOWER != t::LOWER || (p.kind == t::K_WALK0 && lv != 0xFFFF) {
        return fail(t::AB_LEVEL);
    }
    let st0 = rdw(t::W_ST)?;
    if let Some(ab) = t::health(st0) {
        return fail(ab);
    }
    if st0 & t::ST_ARMED != 0 {
        return fail(t::AB_STATUS);
    }
    let mis0 = rdw(t::W_MIS)?;
    let alt0 = rdw(t::W_ALT)?;
    check()?;

    cmd(t::C_ARM)?;
    let c0 = s11::now(dwt);
    let st_arm = rdw(t::W_ST)?;
    rec.st[0] = st_arm;
    if st_arm & t::ST_FAULT != 0 {
        return stop(t::AB_FAULT);
    }
    if t::st_ref(st_arm) != 0 || st_arm & (t::ST_ARMED | t::ST_DONE) == 0 {
        return fail(t::AB_REFUSED);
    }
    if st_arm & t::ST_ARMED != 0 {
        let (a0, a1) = t::pat_act(p);
        if rdw(t::W_ACT0)? != a0 || rdw(t::W_ACT1)? != a1 {
            return stop(t::AB_STAGE);
        }
    }
    let lim = t::step_limit_ms(p.n) * MCK_MS;
    let mut st = st_arm;
    while st & t::ST_ARMED != 0 {
        cortex_m::asm::delay(C_POLL);
        check()?;
        st = rdw(t::W_ST)?;
        if let Some(ab) = t::health(st) {
            return stop(ab);
        }
        let pl = rdw(t::W_PULSES)?;
        let f = rdw(t::W_FOLLOW)?;
        let m = rdw(t::W_MIS)?.wrapping_sub(mis0);
        let ad = rdw(t::W_ALT)?.wrapping_sub(alt0);
        rec.st = [st_arm, st, pl, f, m, ad];
        if let Some(ab) = t::poll_verdict5(pl, f, m, ad) {
            return stop(ab);
        }
        if s11::now(dwt).wrapping_sub(c0) > lim {
            return stop(t::AB_SLOW);
        }
    }
    let alt_d = rdw(t::W_ALT)?.wrapping_sub(alt0);
    let pulses = rdw(t::W_PULSES)?;
    let follow = rdw(t::W_FOLLOW)?;
    let faults = rdw(t::W_FAULT_LO)? as u32 | (rdw(t::W_FAULT_HI)? as u32) << 16;
    let m = rdw(t::W_MIS)?.wrapping_sub(mis0);
    rec.st = [st_arm, st, pulses, follow, m, alt_d];
    snap(&mut rec.snap[1])?;
    rec.nsnap = 2;
    let wrote = rec.snap[1][t::SN_WR] != rec.snap[0][t::SN_WR];
    rec.wrote = wrote;
    let s = t::Step { st_arm, st, pulses, follow, faults, mis: m };
    let j = t::judge5(&s, p, alt_d, rec.snap[1][t::SN_LV0], wrote);
    if j != t::AB_NONE {
        // No drive after a failed step, not even a restore: R14 released,
        // DATA keeps the pattern until a Holly write or the power-off.
        return fail(j);
    }

    if let Err(ab) = restore_data(dwt, rec, if wrote { 0xFFFF } else { t::LOWER }) {
        // R14 is released; one more snapshot (reads only) shows what the
        // Dreamcast did meanwhile (e.g. it left its AltStatus poll).
        if snap(&mut rec.snap[2]).is_ok() {
            rec.nsnap = 3;
        }
        return Err(ab);
    }
    if let Err(ab) = tail(dwt, rec, ready) {
        // As above: the last snapshot shows what the Dreamcast did.
        let k = rec.nsnap as usize;
        if k < NSN && snap(&mut rec.snap[k]).is_ok() {
            rec.nsnap = k as u8 + 1;
        }
        return Err(ab);
    }
    rec.react = t::reacted(&rec.snap[0], &rec.snap[3]);
    Ok(())
}

/// After the restores: snapshot, passive window, a second restore if the
/// Dreamcast wrote meanwhile, snapshot.
fn tail(dwt: bool, rec: &mut PRec, ready: bool) -> Result<(), u8> {
    snap(&mut rec.snap[2])?;
    rec.nsnap = 3;
    quiet(&rec.snap[2], 0)?;
    watch(dwt, if ready { t::READY_WATCH_MS } else { t::PASSIVE_MS })?;
    // A Dreamcast write in the passive window leaves DATA at Holly's levels.
    // DATA[15:8] alone may drift (logged in the snapshot, not judged).
    let lv0 = rdw(t::W_LV0)?;
    if lv0 & t::LOWER != t::LOWER {
        if rdw(t::W_WR)? == rec.snap[2][t::SN_WR] {
            return fail(t::AB_LEVEL);
        }
        restore_data(dwt, rec, 0xFFFF)?;
    }
    snap(&mut rec.snap[3])?;
    rec.nsnap = 4;
    quiet(&rec.snap[3], 0)
}

fn flat<const N: usize, const M: usize, const NM: usize>(a: &[[u16; N]; M], k: usize) -> [u16; NM] {
    let mut o = [0u16; NM];
    for (i, w) in a.iter().enumerate().take(k) {
        o[i * N..(i + 1) * N].copy_from_slice(w);
    }
    o
}

/// `PF r5 cfg`, `PF r4 pre / init / g0` (Run B's format), `PF r5 s` (one per
/// step that ran), `PF r5 d7`, `PF r5 cap`, `PF r4 fin`, `PF r5 tests`.
pub fn log_results() {
    let r = res();
    let gap = || cortex_m::asm::delay(C_LOG_GAP);
    info!(
        "PF r5 cfg nsteps={=u8} run_ms={=u32} max_lows={=u8} slack={=u16} ready_ix={=u8} bsy_ix={=u8} hyp={=u8}",
        t::NSTEPS as u8,
        t::RUN5_MS,
        t::MAX_LOWS as u8,
        t::ALT_SLACK,
        t::READY_IX as u8,
        t::BSY_IX as u8,
        t::D7_HYP
    );
    info!(
        "PF r4 pre n={=u8} bad={=u8} unst={=u8} h16={=bool} w={=[?]}",
        r.pre_n,
        r.pre_bad,
        r.pre_unst,
        r.pre_h16,
        &r.pre[..r.pre_n as usize]
    );
    if r.done & 2 != 0 {
        info!(
            "PF r4 init st_on=0x{=u16:04x} st_clr=0x{=u16:04x} stage=0x{=u16:04x} seq=0x{=u16:04x} lv2=0x{=u16:04x} flt=0x{=u16:04x} held=0x{=u16:04x}",
            r.st_on,
            r.st_clr,
            r.stage0,
            r.seq0,
            r.lv2_0,
            r.flt0,
            r.st_held
        );
    }
    if r.g0_n == 2 {
        info!("PF r4 g0 a={=[?]} b={=[?]}", &r.g0[0][..], &r.g0[1][..]);
    }
    gap();
    for (i, s) in r.steps.iter().enumerate() {
        if !s.ran {
            continue;
        }
        let p = &t::STEPS[i];
        let sn: [u16; t::NSNAP_W * NSN] = flat(&s.snap, s.nsnap as usize);
        info!(
            "PF r5 s i={=u8} kind={=u8} j={=u8} mask=0x{=u8:02x} pat=0x{=u8:02x} ab={=u8} st={=[?]} s={=[?]} rn=0x{=u16:04x} rk=0x{=u16:04x} rc={=u8} rl={=[?]} re={=bool} fr=0x{=u16:04x} cp={=[?]}",
            i as u8,
            p.kind,
            p.j,
            p.mask,
            p.pat,
            s.ab,
            &s.st[..],
            &sn[..s.nsnap as usize * t::NSNAP_W],
            s.rneed,
            s.rok,
            s.rcnt,
            &s.rlast[..],
            s.react,
            s.fr,
            &s.cap[..]
        );
        gap();
    }
    let (react, ran) = flags(r);
    let (d7, d7j) = t::d7_decide(&react, &ran);
    let (mut rm, mut nm) = (0u32, 0u32);
    for k in 0..t::NSTEPS {
        rm |= (react[k] as u32) << k;
        nm |= (ran[k] as u32) << k;
    }
    info!(
        "PF r5 d7 code={=u8} j={=u8} re=0x{=u32:05x} ran=0x{=u32:05x} ready={=bool}",
        d7,
        d7j,
        rm,
        nm,
        r.ready
    );
    let mut dw = [0u16; 2 * t::NDWELL];
    for (k, w) in r.dwell.iter().enumerate() {
        dw[2 * k..2 * k + 2].copy_from_slice(w);
    }
    info!(
        "PF r5 end fr=0x{=u16:04x} rn=0x{=u16:04x} rl={=[?]} dn={=u8} dw={=[?]} cp={=[?]}",
        r.endrec.fr,
        r.endrec.rneed,
        &r.endrec.rlast[..],
        r.dwell_n,
        &dw[..2 * r.dwell_n as usize],
        &r.cap_end[..]
    );
    info!("PF r4 fin n={=u8} w={=[?]}", r.fin_n, &r.fin[..r.fin_n as usize]);
    info!(
        "PF r5 tests ab={=u8} done={=u8} nstep={=u8} stop={=u8} d7={=u8} ready={=bool} unst={=u32} tb={=bool} us={=u32} restored={=bool}",
        r.ab,
        r.done,
        r.nstep,
        r.stop,
        d7,
        r.ready,
        UNST.load(Relaxed),
        r.tb,
        r.us,
        s11::all_restored()
    );
}
