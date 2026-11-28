//! `ps-run4`: Run B, the gated G1 output walk on the v55g image
//! (`psload::run4`, plans `docs/research/ag16k-ps-plan-run4.md` 3 and
//! `docs/research/ag16k-ps-plan-run4-fw.md`), run inside the hold
//! (CONF_DONE .. nCONFIG low) by `sweep3::full_r4`.
//!
//! The MCU side is sweep 11's (`super::s11`): the bit-banged bus (address,
//! NCS3, NRD open-drain low only; D0..D15 never outputs), `release_all`,
//! PCK0 on PA21 (MDDR before PDR). The three wrapper lines are sweep 11's
//! test lines, open-drain low only: PA30 (R9, core reset), PA26 (N8,
//! wrapper mode), PA28 (R14, master enable). R14 is released first on
//! every exit (`s11::release_all` starts with it; every failed check calls
//! `s11::master_release` before anything else).
//!
//! Sequence: PA30 low, PA26 low; the pre-H16 words ([`t::PRE_ADDRS`]: ID,
//! version, status 0, walking 1, echo, command addresses returning the
//! status; H16 stopped, so no command can execute); PCK0 on; status
//! [`t::ST_IDLE`]; clear; the configuration words; R14 low, status
//! [`t::ST_HELD`]; G0 (passive baseline, [`t::G0_MS`]); then every ball of
//! [`t::WALK`] that this build walks (the sourcing INTRQ / DMARQ only with
//! `ps-run4-source`): passive, level-match, 0.25 us probe, full opposite
//! step, passive; after the probe and the full step a ball still at the
//! driven level is driven back to rest by one restore pulse / read
//! ([`t::restore_of`]). Any failed check stops the whole walk.
//!
//! Every wrapper read of 0x40..0xFF is a command: the only ones issued go
//! through [`cmd`], which refuses anything outside [`t::cmd_allowed`] (no
//! Phase C pattern / mask / mode 3, no core_run, no group enable).
//!
//! Results stay in RAM and are logged after nCONFIG is low
//! ([`log_results`]).

use super::s11::{self, read};
use super::{tb, TRIPPED};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use defmt::info;
use embassy_time::Instant;
use psload::run4 as t;
use psload::sweep8::{L_CONF_DONE, L_NSTATUS};

/// G1 INTRQ / G2 DMARQ (sourcing) walked? Off unless `ps-run4-source`.
pub const SOURCE_ON: bool = cfg!(feature = "ps-run4-source");
/// Run D (`ps-run4-srconly`, implies `ps-run4-source`): only IORDY, INTRQ,
/// DMARQ are walked ([`t::walked_in`]), DATA is never driven, and the rest
/// checks judge the non-DATA balls and DATA[7:0] only ([`t::rest_ok`]:
/// DATA[15:8] floats and drifts; it stays in the snapshots).
pub const SRC_ONLY: bool = cfg!(feature = "ps-run4-srconly");
const _: () = assert!(!SRC_ONLY || SOURCE_ON);

const MCK_MS: u32 = bootcore::part::MCK_HZ / 1000;
const C_POLL: u32 = s11::cyc(t::POLL_US * 1_000);
const C_MASTER: u32 = s11::cyc(t::MASTER_SETTLE_US * 1_000);
const C_SHORT: u32 = s11::cyc(10_000);
/// Between log lines (nCONFIG is low): lets the host drain the 4 KB RTT
/// buffer.
const C_LOG_GAP: u32 = bootcore::part::MCK_HZ / 50;

/// One step's read-back: status after the ARM, status at the end, pulses,
/// follow, mismatching samples during the step.
const NSTEP_W: usize = 5;

#[derive(Clone, Copy)]
struct BallRec {
    ran: bool,
    ab: u8,
    nstep: u8,
    nsnap: u8,
    steps: [[u16; NSTEP_W]; t::NSTEP],
    snap: [[u16; t::NSNAP_W]; t::NSNAP],
    /// Restore flags ([`t::RS_NEEDED`] / [`t::RS_PASSED`] << j) and the
    /// restore steps' read-backs (j = 0 after the probe, 1 after the full
    /// step).
    rsn: u8,
    rs: [[u16; NSTEP_W]; t::NRESTORE],
}

impl BallRec {
    const fn new() -> Self {
        BallRec {
            ran: false,
            ab: 0,
            nstep: 0,
            nsnap: 0,
            steps: [[0; NSTEP_W]; t::NSTEP],
            snap: [[0; t::NSNAP_W]; t::NSNAP],
            rsn: 0,
            rs: [[0; NSTEP_W]; t::NRESTORE],
        }
    }
}

struct Res {
    ab: u8,
    tb: bool,
    /// bit 0 pre words ok, 1 PCK0 on, 2 configuration words ok, 3 R14
    /// held + G0 ok, 4 walk completed.
    done: u8,
    pre: [u16; t::NPRE],
    pre_n: u8,
    pre_bad: u8,
    pre_unst: u8,
    /// The status was not 0 before a pre read of 0x40..0xFF (not issued).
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
    nball: u8,
    /// 1 + the WALK index of the ball the walk stopped in (0: none; all
    /// zero, so the record is in .bss, not .data).
    stop: u8,
    balls: [BallRec; t::NBALL],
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
            nball: 0,
            stop: 0,
            balls: [BallRec::new(); t::NBALL],
            fin: [0; t::NFIN],
            fin_n: 0,
            us: 0,
        }
    }
}

/// Runs once per power-on (no reset of the record needed).
static mut RES: Res = Res::new();
/// Reads repeated because the two samples differed.
static UNST: AtomicU32 = AtomicU32::new(0);

fn res() -> &'static mut Res {
    unsafe { &mut *core::ptr::addr_of_mut!(RES) }
}

/// The walk (the measurement of `load_measure`): `l` = the status lines
/// right before. Returns its time in us. On return R14 has been released
/// first, then PCK0, then every other line (`s11::release_all`).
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

    // Core in reset, wrapper mode (the core never sees CS from here on).
    if !s11::line_low(t::CORE_RST_PIN) || !s11::line_low(t::WRAP_PIN) {
        return t::AB_TRIP;
    }
    cortex_m::asm::delay(C_SHORT);

    // The pre-H16 words (combinational; no command can execute).
    for (i, &a) in t::PRE_ADDRS.iter().enumerate() {
        // A read of 0x40..0xFF is a command: only while the status says
        // H16 is stopped (status 0: nothing synchronised, no command can
        // execute), checked right before each such read.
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
    let out = walk(r);

    // Every exit: R14 first (all G1 outputs off), then H16 (the watchdog
    // turns them off a second way), then the final words (reads below
    // 0x40 only, combinational), then `release_all` in `tests`.
    s11::master_release();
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

/// A word with two equal samples (up to four tries).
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

/// A command read (executed by g1gate at the end of the read). Only the
/// whitelisted addresses.
fn cmd(a: u8) -> Result<(), u8> {
    if !t::cmd_allowed(a, SOURCE_ON) {
        return Err(t::AB_CMD);
    }
    read(a).ok_or(t::AB_TRIP)?;
    Ok(())
}

fn fail<T>(ab: u8) -> Result<T, u8> {
    s11::master_release();
    Err(ab)
}

/// R14 released at once, then the engine stopped (STOP), then `ab`.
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

/// Every ball at rest, no DC_RSTn fall counted, no mismatching sample
/// beyond `mis`.
fn quiet(w: &[u16; t::NSNAP_W], mis: u16) -> Result<(), u8> {
    if w[t::SN_RST] != 0 {
        return fail(t::AB_RST);
    }
    if w[t::SN_MIS] != mis {
        return fail(t::AB_MISMATCH);
    }
    if !t::rest_ok(w[t::SN_LV0], w[t::SN_LV1], SRC_ONLY) {
        return fail(t::AB_LEVEL);
    }
    Ok(())
}

/// Passive for `ms`, the status read every [`t::WATCH_MS`]: healthy and
/// nothing armed.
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

fn walk(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    // H16 up: the synchronisers and `alive`.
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

    // R14 low: G1 outputs allowed from here (none is enabled: no ARM yet,
    // core_run 0, no group).
    if !s11::line_low(t::MASTER_PIN) {
        return fail(t::AB_TRIP);
    }
    cortex_m::asm::delay(C_MASTER);
    r.st_held = rdw(t::W_ST)?;
    if r.st_held != t::ST_HELD {
        return fail(t::AB_STATUS);
    }

    // G0: passive baseline (counters cleared above).
    snap(&mut r.g0[0])?;
    r.g0_n = 1;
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
        // valid compared samples with nothing driven
        return fail(t::AB_STATUS);
    }
    r.done |= 8;

    for i in 0..t::NBALL {
        if !t::walked_in(i, SOURCE_ON, SRC_ONLY) {
            continue;
        }
        r.stop = i as u8 + 1;
        let rec = &mut r.balls[i];
        rec.ran = true;
        if let Err(ab) = ball(dwt, &t::WALK[i], rec) {
            rec.ab = ab;
            return fail(ab);
        }
        r.nball += 1;
    }
    r.stop = 0;
    r.done |= 16;
    Ok(())
}

fn ball(dwt: bool, e: &t::Ball, rec: &mut BallRec) -> Result<(), u8> {
    check()?;
    if rdw(t::W_ID)? != t::ID_WORD || rdw(t::W_VER)? != t::VERSION {
        return fail(t::AB_ID);
    }
    snap(&mut rec.snap[0])?;
    rec.nsnap = 1;
    let mis = rec.snap[0][t::SN_MIS];
    quiet(&rec.snap[0], mis)?;
    watch(dwt, t::PASSIVE_MS)?;
    snap(&mut rec.snap[1])?;
    rec.nsnap = 2;
    quiet(&rec.snap[1], mis)?;
    for k in 0..t::NSTEP {
        let mis0 = rec.snap[k + 1][t::SN_MIS];
        let out = step(dwt, e, k, &mut rec.steps[k]);
        rec.nstep = k as u8 + 1;
        out?;
        // An opposite step leaves the DATA lines at the driven level (no
        // pull-up on the Dreamcast side, Run B 2026-11-28): drive the rest
        // level back at once (next AltStatus read), before the snapshot.
        if k != t::STEP_LVL {
            let j = k - 1;
            if t::needs_restore(rdw(t::W_LV0)?, rdw(t::W_LV1)?, e) {
                rec.rsn |= t::RS_NEEDED << j;
                step(dwt, &t::restore_of(e), t::STEP_RESTORE, &mut rec.rs[j])?;
                rec.rsn |= t::RS_PASSED << j;
            }
        }
        snap(&mut rec.snap[k + 2])?;
        rec.nsnap = k as u8 + 3;
        // Disarmed: nothing drives, every ball back at rest.
        quiet(&rec.snap[k + 2], mis0)?;
    }
    watch(dwt, t::PASSIVE_MS)?;
    snap(&mut rec.snap[5])?;
    rec.nsnap = 6;
    quiet(&rec.snap[5], mis)?;
    Ok(())
}

/// One engine step of ball `e` (`k`: level, probe, full): stage, check the
/// staging, the rest level and the status, ARM, poll until disarmed (any
/// fault or health problem: R14 released at once), read back, judge.
fn step(dwt: bool, e: &t::Ball, k: usize, out: &mut [u16; NSTEP_W]) -> Result<(), u8> {
    let (mode, w, n) = t::step_of(e, k);
    for a in [t::c_ball(e.b), t::c_mode(mode), t::c_w(w), t::c_rest(e.rest), t::c_exp(e.long), t::c_n(n)] {
        cmd(a)?;
    }
    if rdw(t::W_STAGE)? != t::stage_word(e.b, mode, w, e.rest, e.long) || rdw(t::W_SEQ)? & 0x3F != n as u16 {
        return fail(t::AB_STAGE);
    }
    // The rest level confirmed right before the drive (g1gate checks it
    // again at the ARM).
    let (lv0, lv1) = (rdw(t::W_LV0)?, rdw(t::W_LV1)?);
    if t::ball_level(lv0, lv1, e.b) != e.rest {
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
    check()?;

    cmd(t::C_ARM)?;
    let c0 = s11::now(dwt);
    let st_arm = rdw(t::W_ST)?;
    out[0] = st_arm;
    if st_arm & t::ST_FAULT != 0 {
        return stop(t::AB_FAULT);
    }
    if t::st_ref(st_arm) != 0 || st_arm & (t::ST_ARMED | t::ST_DONE) == 0 {
        return fail(t::AB_REFUSED);
    }
    if st_arm & t::ST_ARMED != 0 {
        let (a0, a1) = t::act_words(e.b, mode, w, e.rest, n);
        if rdw(t::W_ACT0)? != a0 || rdw(t::W_ACT1)? != a1 {
            return stop(t::AB_STAGE);
        }
    }
    let exp = if e.long { t::E_LONG_MS } else { t::E_SHORT_MS };
    let lim = (exp + t::HANG_MARGIN_MS) * MCK_MS;
    let mut st = st_arm;
    while st & t::ST_ARMED != 0 {
        cortex_m::asm::delay(C_POLL);
        check()?;
        st = rdw(t::W_ST)?;
        if let Some(ab) = t::health(st) {
            return stop(ab);
        }
        // Per pulse: pulses first, then follow (both only grow; a pulse
        // ending between the two reads makes follow larger, never
        // smaller). One poll per 0.5 ms, pulses 1 ms apart: at most one
        // non-followed pulse before R14 is released.
        let p = rdw(t::W_PULSES)?;
        let f = rdw(t::W_FOLLOW)?;
        let m = rdw(t::W_MIS)?;
        out[2] = p;
        out[3] = f;
        out[4] = m.wrapping_sub(mis0);
        if let Some(ab) = t::poll_verdict(p, f, m.wrapping_sub(mis0)) {
            out[1] = st;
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
    *out = [st_arm, st, pulses, follow, mis];
    let s = t::Step { st_arm, st, pulses, follow, faults, mis };
    match t::judge(&s, n) {
        t::AB_NONE => Ok(()),
        ab => fail(ab),
    }
}

fn r_flat(rs: &[[u16; NSTEP_W]; t::NRESTORE]) -> [u16; NSTEP_W * t::NRESTORE] {
    let mut o = [0u16; NSTEP_W * t::NRESTORE];
    for (j, w) in rs.iter().enumerate() {
        o[j * NSTEP_W..(j + 1) * NSTEP_W].copy_from_slice(w);
    }
    o
}

/// `PF r4 pre`, `init`, `g0`, `b` (one per ball that ran), `fin`, `tests`
/// (after nCONFIG low; a pause between lines for the host).
pub fn log_results() {
    let r = res();
    let gap = || cortex_m::asm::delay(C_LOG_GAP);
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
    for (i, b) in r.balls.iter().enumerate() {
        if !b.ran {
            continue;
        }
        let mut st = [0u16; NSTEP_W * t::NSTEP];
        for k in 0..b.nstep as usize {
            st[k * NSTEP_W..(k + 1) * NSTEP_W].copy_from_slice(&b.steps[k]);
        }
        let mut sn = [0u16; t::NSNAP_W * t::NSNAP];
        for k in 0..b.nsnap as usize {
            sn[k * t::NSNAP_W..(k + 1) * t::NSNAP_W].copy_from_slice(&b.snap[k]);
        }
        info!(
            "PF r4 b i={=u8} ball={=u8} ab={=u8} ns={=u8} st={=[?]} s={=[?]} rs={=u8} r={=[?]}",
            i as u8,
            t::WALK[i].b,
            b.ab,
            b.nstep,
            &st[..b.nstep as usize * NSTEP_W],
            &sn[..b.nsnap as usize * t::NSNAP_W],
            b.rsn,
            &r_flat(&b.rs)[..]
        );
        gap();
    }
    info!("PF r4 fin n={=u8} w={=[?]}", r.fin_n, &r.fin[..r.fin_n as usize]);
    info!(
        "PF r4 tests ab={=u8} done={=u8} nball={=u8} stop={=u8} src={=bool} unst={=u32} tb={=bool} us={=u32} restored={=bool} so={=bool}",
        r.ab,
        r.done,
        r.nball,
        r.stop,
        SOURCE_ON,
        UNST.load(Relaxed),
        r.tb,
        r.us,
        s11::all_restored(),
        SRC_ONLY
    );
}
