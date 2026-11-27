//! `ps-sweep12`: the tests on each EP2C5F256 scan2 variant
//! (`psload::sweep12`, plan `docs/research/ag16k-ps-plan-sweep12.md`), run
//! inside the hold (CONF_DONE .. nCONFIG low) by `sweep3::full12`.
//!
//! Everything that touches a line is sweep 11's (`super::s11`): the
//! bit-banged bus (address, NCS3, NRD open-drain low only; D0..D15 never
//! outputs), the boot-state capture, `release_all`, PCK0 on PA21 (MDDR
//! before PDR; `pck0_off` restores MDER). Nothing else is driven: no T1
//! test-line pulls, no T2a pulses. The scan2 core has no G1 output, so the
//! Dreamcast side sees inputs only.
//!
//! Per variant: T0 (the sweep-11 regression; any mismatch ends the
//! variant), the g1x ID / window / status words, then with PCK0 on: g1x
//! clear, scan clear, scan G1 observation on (0xF2), g1x arm, the window
//! (status polled for `frozen`), the observation off (0xF3), every scan T3
//! word, the g1x items of `READ_PLAN` (pointer reads), PCK0 off.
//!
//! Results stay in RAM and are logged after nCONFIG is low
//! ([`log_results`]); the next variant overwrites them.

use super::s11::{self, rd, read, read_raw};
use super::{tb, TRIPPED};
use core::sync::atomic::Ordering::Relaxed;
use defmt::info;
use embassy_time::Instant;
use psload::sweep12 as t;
use psload::sweep8::{L_CONF_DONE, L_NSTATUS};

const C_ZERO: u32 = s11::cyc(t::G_ZERO_NS);
const MCK_MS: u32 = bootcore::part::MCK_HZ / 1000;

struct Res {
    k: u8,
    ab: u8,
    tb: bool,
    /// bit 0 T0 ran, 1 T0 matched, 2 g1x static words, 3 window frozen, 4
    /// readout done.
    done: u8,
    t0: [u16; t::NT0],
    t0_n: u8,
    t0_unst: u8,
    t0_bad: u8,
    t0_dbits: u16,
    id: bool,
    g_id: u16,
    g_win: u16,
    g_st0: u16,
    st_clr: u16,
    st_rdy: u16,
    st_arm: u16,
    st_run: u16,
    st_frz: u16,
    polls: u16,
    g_cyc: u32,
    stopped: bool,
    g_ptr: u16,
    g_unst: u16,
    items: [u32; t::NITEMS],
    t3_st: u16,
    t3_ot: u32,
    t3_cyc: u32,
    t3_wcnt: u16,
    t3_s0: [u16; t::NRAW],
    t3_s1: [u16; t::NRAW],
    t3_tog: [u16; t::NTOG_WORDS],
    t3_cap: [u16; t::NCAP_WORDS],
    t3_raw: [u16; t::NRAW],
    us: u32,
}

impl Res {
    const fn new() -> Self {
        Res {
            k: 0,
            ab: t::AB_NONE,
            tb: false,
            done: 0,
            t0: [0; t::NT0],
            t0_n: 0,
            t0_unst: 0,
            t0_bad: 0,
            t0_dbits: 0,
            id: false,
            g_id: 0,
            g_win: 0,
            g_st0: 0,
            st_clr: 0,
            st_rdy: 0,
            st_arm: 0,
            st_run: 0,
            st_frz: 0,
            polls: 0,
            g_cyc: 0,
            stopped: false,
            g_ptr: 0,
            g_unst: 0,
            items: [0; t::NITEMS],
            t3_st: 0,
            t3_ot: 0,
            t3_cyc: 0,
            t3_wcnt: 0,
            t3_s0: [0; t::NRAW],
            t3_s1: [0; t::NRAW],
            t3_tog: [0; t::NTOG_WORDS],
            t3_cap: [0; t::NCAP_WORDS],
            t3_raw: [0; t::NRAW],
            us: 0,
        }
    }
}

static mut RES: Res = Res::new();

fn res() -> &'static mut Res {
    unsafe { &mut *core::ptr::addr_of_mut!(RES) }
}

/// The tests on variant `k` (the measurement of `load_measure`): `l` = the
/// status lines right before. Returns their time in us. Every line is back
/// at its boot state on return.
pub fn tests(k: usize, l: u8) -> u32 {
    let t0 = Instant::now();
    let r = res();
    *r = Res::new();
    r.k = k as u8;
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

    // T0: the fixed words of sweep 11, unchanged in scan2.
    for (i, &a) in t::T0_ADDRS.iter().enumerate() {
        let Some((w, st)) = read(a) else { return t::AB_TRIP };
        r.t0[i] = w;
        r.t0_n = i as u8 + 1;
        if !st {
            r.t0_unst = r.t0_unst.saturating_add(1);
        }
    }
    r.done |= 1;
    for (i, &a) in t::T0_ADDRS.iter().enumerate() {
        if let Some(m) = t::model(a) {
            if r.t0[i] != m {
                r.t0_bad += 1;
                r.t0_dbits |= r.t0[i] ^ m;
            }
        }
    }
    let model = |i: usize| t::model(t::T0_ADDRS[i]);
    r.id = [0, 2, t::NT0 - 1].iter().all(|&i| Some(r.t0[i]) == model(i));
    if r.t0.iter().all(|&w| w == 0xFFFF) {
        return t::AB_DEAD;
    }
    if r.t0_bad != 0 || !r.id {
        return t::AB_T0;
    }
    r.done |= 2;
    if !s11::state_ok() {
        return s11::abort();
    }

    // g1x: the static words (no side effect).
    let Ok(g_id) = rd(t::A_G_ID) else { return t::AB_TRIP };
    let Ok(g_win) = rd(t::A_G_WIN) else { return t::AB_TRIP };
    let Ok(g_st0) = rd(t::A_G_ST) else { return t::AB_TRIP };
    (r.g_id, r.g_win, r.g_st0) = (g_id, g_win, g_st0);
    if g_id != t::G_ID || g_win != t::G_WIN_LOG2 || g_st0 & t::GS_TAG_MASK != t::GS_TAG {
        return t::AB_G1X;
    }
    r.done |= 4;

    // The window: H16 must run for the clear, the window and the readout.
    if !s11::pck0_on() {
        s11::pck0_off();
        return t::AB_PCK;
    }
    let res = window(r);
    s11::pck0_off();
    if let Err(ab) = res {
        return ab;
    }
    if !s11::state_ok() {
        return s11::abort();
    }
    t::AB_NONE
}

fn window(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    // g1x clear: the command, then a status read (clr_g and zeroing, the
    // read ends clr_g), the 32-tick zeroing, ready.
    rd(t::A_G_CLR)?;
    r.st_clr = rd(t::A_G_ST)?;
    cortex_m::asm::delay(C_ZERO);
    r.st_rdy = rd(t::A_G_ST)?;
    if r.st_rdy != t::GST_READY {
        return Err(t::AB_G1X);
    }
    // The scan core's own G1 observation over the same window.
    s11::clear()?;
    rd(t::A_ARM_G)?;
    let c3 = s11::now(dwt);
    r.st_arm = rd(t::A_G_ARM)?;
    let c0 = s11::now(dwt);
    r.st_run = rd(t::A_G_ST)?;
    if r.st_run & (t::GS_RUN | t::GS_ARM) != t::GS_RUN | t::GS_ARM {
        rd(t::A_G_STOP)?;
        rd(t::A_OFF_G)?;
        return Err(t::AB_G1X);
    }
    let lim = t::G_FROZEN_TIMEOUT_MS * MCK_MS;
    let mut st;
    loop {
        s11::wait_ms(dwt, t::G_POLL_MS)?;
        st = rd(t::A_G_ST)?;
        r.polls = r.polls.saturating_add(1);
        if st & t::GS_FROZEN != 0 {
            break;
        }
        if s11::now(dwt).wrapping_sub(c0) > lim {
            // End it (the counts so far stay; frozen 256 ticks later).
            rd(t::A_G_STOP)?;
            r.stopped = true;
            s11::wait_ms(dwt, 1)?;
            st = rd(t::A_G_ST)?;
            break;
        }
    }
    r.g_cyc = s11::now(dwt).wrapping_sub(c0);
    r.st_frz = st;
    rd(t::A_OFF_G)?;
    r.t3_cyc = s11::now(dwt).wrapping_sub(c3);
    cortex_m::asm::delay(s11::C_T3_OFF);
    if st & t::GS_FROZEN == 0 {
        return Err(t::AB_FROZEN);
    }
    r.done |= 8;

    // The scan T3 words (sweep 11's set).
    r.t3_st = rd(t::A_STATUS)?;
    let lo = rd(t::A_OT_LO)?;
    let hi = rd(t::A_OT_HI)?;
    r.t3_ot = (hi as u32) << 16 | lo as u32;
    r.t3_wcnt = rd(t::A_WCNT)?;
    for n in 0..t::NRAW {
        r.t3_s0[n] = rd(t::A_SEEN0 + n as u8)?;
        r.t3_s1[n] = rd(t::A_SEEN1 + n as u8)?;
    }
    for n in 0..t::NTOG_WORDS {
        r.t3_tog[n] = rd(t::tog_addr(n))?;
    }
    for n in 0..t::NCAP_WORDS {
        r.t3_cap[n] = rd(t::A_CAP + n as u8)?;
    }
    let mut unst = 0u8;
    r.t3_raw = read_raw(&mut unst).ok_or(t::AB_TRIP)?;

    // The g1x items: per region, ptr = 0, region x (ptr += 32), then
    // (lo, hi, ptr += 1) per entry. Frozen: nothing changes.
    let mut i = 0;
    for &(region, n) in t::READ_PLAN.iter() {
        rd(t::A_G_P0)?;
        for _ in 0..region {
            rd(t::A_G_NEXT)?;
        }
        for _ in 0..n {
            let (lo, s1) = read(t::A_G_LO).ok_or(t::AB_TRIP)?;
            let (hi, s2) = read(t::A_G_HI).ok_or(t::AB_TRIP)?;
            if !(s1 && s2) {
                r.g_unst = r.g_unst.saturating_add(1);
            }
            r.items[i] = (hi as u32) << 16 | lo as u32;
            i += 1;
            rd(t::A_G_INC)?;
        }
        if !s11::state_ok() {
            return Err(s11::abort());
        }
    }
    r.g_ptr = rd(t::A_G_PTR)?;
    r.done |= 16;
    Ok(())
}

/// `PF s12 t0`, `g1x`, `g`, `t3`, `sum`, `tests` (after nCONFIG low).
pub fn log_results() {
    let r = res();
    let v = r.k;
    let n0 = r.t0_n as usize;
    info!(
        "PF s12 t0 v={=u8} n={=u8} nbad={=u8} dbits=0x{=u16:04x} unst={=u8} id={=bool} w={=[?]}",
        v,
        r.t0_n,
        r.t0_bad,
        r.t0_dbits,
        r.t0_unst,
        r.id,
        &r.t0[..n0]
    );
    if r.done & 4 != 0 || r.g_id != 0 {
        info!(
            "PF s12 g1x v={=u8} id=0x{=u16:04x} win={=u16} st0=0x{=u16:04x} clr=0x{=u16:04x} rdy=0x{=u16:04x} arm=0x{=u16:04x} run=0x{=u16:04x} frz=0x{=u16:04x} polls={=u16} cyc={=u32} stopped={=bool} ptr={=u16} unst={=u16}",
            v,
            r.g_id,
            r.g_win,
            r.g_st0,
            r.st_clr,
            r.st_rdy,
            r.st_arm,
            r.st_run,
            r.st_frz,
            r.polls,
            r.g_cyc,
            r.stopped,
            r.g_ptr,
            r.g_unst
        );
    }
    if r.done & 16 != 0 {
        let mut i = 0;
        for &(region, n) in t::READ_PLAN.iter() {
            info!("PF s12 g v={=u8} reg={=u8} w={=[?]}", v, region, &r.items[i..i + n as usize]);
            i += n as usize;
        }
    }
    if r.done & 8 != 0 {
        let mut tog = [0u8; t::NDC];
        for (j, x) in tog.iter_mut().enumerate() {
            *x = t::tog_of(&r.t3_tog, j);
        }
        info!(
            "PF s12 t3 v={=u8} st=0x{=u16:04x} ot={=u32} cyc={=u32} wcnt={=u16} tog={=[u8]}",
            v,
            r.t3_st,
            r.t3_ot,
            r.t3_cyc,
            r.t3_wcnt,
            &tog[..]
        );
        info!("PF s12 t3 v={=u8} s0={=[?]} s1={=[?]}", v, &r.t3_s0[..], &r.t3_s1[..]);
        info!("PF s12 t3 v={=u8} cap={=[?]} raw={=[?]}", v, &r.t3_cap[..], &r.t3_raw[..]);
    }
    // The firmware's own reading (psmodel --sweep 12 is the judge).
    if r.done & 16 != 0 {
        let s = t::summarize(&r.items);
        info!(
            "PF s12 sum v={=u8} verdict={=u8} b4r={=u32} b4a={=u32} short={=u32} long={=u32} coin_rd={=u32} coin_cs={=u32} rdf={=u32} rd_alt={=u32} rd_other={=u32} wr={=u32} ticks={=u32}",
            v,
            s.verdict,
            s.b4_rises,
            s.b4_async,
            s.short,
            s.long,
            s.coin_rd,
            s.coin_cs,
            s.rd_falls,
            s.rd_alt,
            s.rd_other,
            s.wr_all,
            r.items[t::I_TICKS]
        );
    }
    info!(
        "PF s12 tests v={=u8} ab={=u8} done={=u8} id={=bool} tb={=bool} us={=u32} restored={=bool}",
        v,
        r.ab,
        r.done,
        r.id,
        r.tb,
        r.us,
        s11::all_restored()
    );
}
