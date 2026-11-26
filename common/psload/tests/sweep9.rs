//! `psload::sweep9`: the gate (sweep 8's #0 and #2), the candidate lines and
//! their exclusions, and the phased full load against a model of the
//! configuration pins (measurement phases in order and in the right nCONFIG
//! state, no DCLK edge while measuring, the rest of the file with its real
//! bits after CONF_DONE, the extra clocks, the hold cap, nCONFIG low at the
//! end).

use psload::guarded::{DataLineLevels, GuardedPsPins};
use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep9::*;
use psload::{PsClock, PsPins, PsSource, AG16K};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn gate_attempts_are_sweep8s() {
    assert_eq!((N_CUT, FULL, N), (2, 2, 3));
    assert_eq!(CONTROLS, [0]);
    let s8 = psload::sweep8::ATTEMPTS;
    for (i, &k) in FROM_SWEEP8.iter().enumerate() {
        let (a, b) = (ATTEMPTS[i], s8[k]);
        assert_eq!(a.id as usize, i);
        assert_eq!((a.src, a.cut, a.expect, a.ncfg_low_us, a.post_nstatus_us), (b.src, b.cut, b.expect, b.ncfg_low_us, b.post_nstatus_us));
        assert_eq!(a.flips, b.flips);
    }
    assert_eq!(ATTEMPTS[0].expect, Some(582));
    assert_eq!(ATTEMPTS[1].expect, Some(12_707));
    assert_eq!(ATTEMPTS[1].flips.iter().map(|f| (f.at, f.x)).collect::<Vec<_>>(), vec![(0x603, 0x01)]);
    assert!(BUDGET_MS <= 15_000, "{BUDGET_MS}");
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

#[test]
fn gate() {
    let g = [rec(RC_DROP, 582), rec(RC_DROP, 12_707)];
    assert_eq!(psload::sweep9::gate(&g), 0);
    assert!(controls_agree(&g));
    for i in 0..2 {
        let r = g[i];
        for b in [
            Rec { ran: false, ..r },
            Rec { clk: r.clk + 1, ..r },
            Rec { clk: r.clk - 1, ..r },
            Rec { code: RC_CLEAN, clk: ATTEMPTS[i].cut * 8, ..r },
            Rec { code: RC_CONFDONE_TRIP, ..r },
            Rec { code: psload::sweep3::RC_TRIPPED, ..r },
        ] {
            let mut recs = g;
            recs[i] = b;
            assert_eq!(psload::sweep9::gate(&recs), 1 << i, "#{i} {b:?}");
        }
    }
    assert_eq!(psload::sweep9::gate(&[Rec::default(); 2]), 3);
    assert!(!controls_agree(&[rec(RC_DROP, 583), g[1]]));
}

fn name(code: u8) -> String {
    format!("P{}{}", ['A', 'B', 'C'][code as usize / 32], code % 32)
}

#[test]
fn candidates_are_the_plans_lines() {
    let got: Vec<String> = CANDIDATES.iter().map(|&c| name(c)).collect();
    let mut want: Vec<String> = Vec::new();
    want.extend((9..=16).map(|b| format!("PB{b}"))); // D0..D7
    want.extend((25..=31).map(|b| format!("PB{b}"))); // D8..D14
    want.push("PB6".into()); // D15
    want.push("PB7".into()); // A0
    want.push("PB8".into()); // A1
    want.extend((0..=6).map(|b| format!("PC{b}"))); // A2..A8
    for s in ["PB19", "PB23", "PC17", "PC15", "PA22", "PA30", "PA21", "PA28"] {
        want.push(s.into());
    }
    assert_eq!(got, want);
    assert_eq!(NPINS, 33);
    let forbidden = [
        "PA0", "PA1", "PA3", "PA4", "PA5", "PA6", "PA7", "PA8", "PA11", "PA12", "PA20", "PB18", "PA23", "PA24", "PA25", "PB1",
        "PB2",
    ];
    for f in forbidden {
        assert!(!got.iter().any(|g| g == f), "{f} is a candidate");
        assert!(FORBIDDEN.iter().any(|&c| name(c) == f), "{f} not in FORBIDDEN");
    }
    for p in 0..3 {
        assert_eq!(CAND_MASK[p] & FORBIDDEN_MASK[p], 0);
    }
    assert_eq!(CAND_MASK.iter().map(|m| m.count_ones()).sum::<u32>(), 33);
    assert!(CANDIDATES.iter().all(|&c| is_candidate(c)));
    assert!(FORBIDDEN.iter().all(|&c| !is_candidate(c)));
    assert_eq!(CP_NS, [200, 1_000, 5_000, 20_000, 100_000, 1_000_000]);
}

// ---- the full load against a model -------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum E {
    Assert,
    Release,
    Enable,
    ReleaseData,
    Clock { data: bool },
    Delay(u32),
    Lines(u8),
    /// A measurement: phase, nCONFIG low, data lines outputs.
    Measure { ph: u8, ncfg_low: bool, outputs: bool, clocks: u32 },
}

#[derive(Default)]
struct M {
    ncfg_low: bool,
    outputs: bool,
    dclk: bool,
    data: bool,
    clocks: u32,
    done_at: Option<u32>,
    drop_at: Option<u32>,
    trip_at: Option<u32>,
    /// Trip at the start of this phase's measurement.
    trip_in_phase: Option<u8>,
    tripped: bool,
    /// What a measurement reports it took.
    phase_us: u32,
    ev: Vec<E>,
}

impl M {
    fn nstatus(&self) -> bool {
        !self.ncfg_low && self.drop_at.map_or(true, |n| self.clocks < n)
    }
    fn done(&self) -> bool {
        !self.ncfg_low && self.done_at.map_or(false, |n| self.clocks >= n)
    }
    fn trip(&mut self) {
        self.tripped = true;
        self.outputs = false;
        self.ncfg_low = true;
        self.ev.push(E::ReleaseData);
        self.ev.push(E::Assert);
    }
}

#[derive(Clone)]
struct H(Rc<RefCell<M>>);

impl PsPins for H {
    fn set_nconfig(&mut self, _: bool) {
        panic!("guarded path only")
    }
    fn set_dclk(&mut self, high: bool) {
        let mut m = self.0.borrow_mut();
        if !m.outputs {
            assert!(m.tripped, "DCLK moved while not an output");
            return;
        }
        if high && !m.dclk {
            assert!(!m.ncfg_low, "a DCLK edge with nCONFIG low");
            m.clocks += 1;
            let d = m.data;
            m.ev.push(E::Clock { data: d });
            if m.trip_at == Some(m.clocks) {
                m.trip();
            }
        }
        m.dclk = high;
    }
    fn set_data(&mut self, high: bool) {
        self.0.borrow_mut().data = high;
    }
    fn nstatus_high(&mut self) -> bool {
        let m = self.0.borrow();
        m.nstatus() && !m.tripped
    }
    fn conf_done_high(&mut self) -> bool {
        panic!("the full load reads both lines with lines()")
    }
}

impl GuardedPsPins for H {
    fn mark_run_started(&mut self) {
        panic!("the sweep has marked the run")
    }
    fn tripped(&mut self) -> bool {
        self.0.borrow().tripped
    }
    fn assert_nconfig(&mut self) {
        let mut m = self.0.borrow_mut();
        m.ncfg_low = true;
        m.ev.push(E::Assert);
    }
    fn release_nconfig(&mut self) {
        let mut m = self.0.borrow_mut();
        if !m.tripped {
            m.ncfg_low = false;
            m.clocks = 0;
        }
        m.ev.push(E::Release);
    }
    fn disarm_nconfig(&mut self) {
        panic!("nCONFIG is proven by the sweep")
    }
    fn data0_high(&mut self) -> bool {
        true
    }
    fn dclk_high(&mut self) -> bool {
        true
    }
    fn data_lines_passed(&mut self, _: DataLineLevels) {}
    fn enable_data_outputs(&mut self) -> bool {
        let mut m = self.0.borrow_mut();
        if m.tripped {
            return false;
        }
        // enable_data_outputs latches both low first (RegPins: CODR, OER).
        m.outputs = true;
        m.dclk = false;
        m.ev.push(E::Enable);
        true
    }
    fn release_data_outputs(&mut self, keep_dclk: bool) {
        assert!(!keep_dclk);
        let mut m = self.0.borrow_mut();
        m.outputs = false;
        m.ev.push(E::ReleaseData);
    }
}

impl LinePins for H {
    fn lines(&mut self) -> u8 {
        let mut m = self.0.borrow_mut();
        let l = (m.nstatus() as u8) * L_NSTATUS | (m.done() as u8) * L_CONF_DONE;
        if m.outputs {
            assert!(m.dclk, "sampled after the rising edge");
        }
        m.ev.push(E::Lines(l));
        l
    }
}

impl PsClock for H {
    fn nops(&mut self, _: u32) {}
    fn delay_us(&mut self, us: u32) {
        self.0.borrow_mut().ev.push(E::Delay(us));
    }
    fn now_us(&mut self) -> u64 {
        panic!("the guarded path must not depend on the system tick")
    }
}

struct Src {
    data: Vec<u8>,
    at: usize,
    fail_at: Option<usize>,
    failed: bool,
}
impl Iterator for Src {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        if Some(self.at) == self.fail_at {
            self.failed = true;
            return None;
        }
        let b = self.data.get(self.at).copied();
        self.at += 1;
        b
    }
}
impl PsSource for Src {
    fn failed(&self) -> bool {
        self.failed
    }
}

const LEN: usize = 64;

fn data() -> Vec<u8> {
    (0..LEN as u32).map(|i| (i * 37 + 11) as u8).collect()
}

fn run(m: M, fail_at: Option<usize>) -> (Report9, Vec<E>) {
    let phase_us = if m.phase_us == 0 { 35_000 } else { m.phase_us };
    let h = H(Rc::new(RefCell::new(M { ncfg_low: true, phase_us, ..m })));
    let (mut pins, mut clk) = (h.clone(), h.clone());
    let d = data();
    let hm = h.clone();
    let r = full_load(&AG16K, &mut pins, &mut clk, LEN, || Src { data: d, at: 0, fail_at, failed: false }, |ph, _l| {
        let mut m = hm.0.borrow_mut();
        let e = E::Measure { ph, ncfg_low: m.ncfg_low, outputs: m.outputs, clocks: m.clocks };
        m.ev.push(e);
        if m.trip_in_phase == Some(ph) {
            m.trip();
        }
        m.phase_us
    });
    let ev = h.0.borrow().ev.clone();
    assert!(h.0.borrow().ncfg_low, "nCONFIG low on return");
    assert!(!h.0.borrow().outputs, "lines released on return");
    // Never a measurement with DCLK / DATA0 driven.
    for e in &ev {
        if let E::Measure { outputs, .. } = e {
            assert!(!outputs, "measured with DCLK / DATA0 outputs");
        }
    }
    (r, ev)
}

fn measures(ev: &[E]) -> Vec<(u8, bool, u32)> {
    ev.iter()
        .filter_map(|e| if let E::Measure { ph, ncfg_low, clocks, .. } = e { Some((*ph, *ncfg_low, *clocks)) } else { None })
        .collect()
}

fn clocks(ev: &[E]) -> Vec<bool> {
    ev.iter().filter_map(|e| if let E::Clock { data } = e { Some(*data) } else { None }).collect()
}

fn file_bits() -> Vec<bool> {
    data().iter().flat_map(|&b| (0..8).map(move |i| b & (1 << i) != 0)).collect()
}

#[test]
fn all_five_phases_in_order() {
    // Mid-byte (as sweep 8: 17 clocks short), at a byte end, and early.
    for at in [LEN as u32 * 8 - 17, LEN as u32 * 8 - 16, LEN as u32 * 8 - 9, 1, 300] {
        let (r, ev) = run(M { done_at: Some(at), ..M::default() }, None);
        assert_eq!(r.a.code, FR_DONE, "at {at}");
        assert_eq!(r.a.clk, at);
        assert_eq!(r.a.bytes, at / 8, "whole bytes sent at the stop");
        assert_eq!(r.rest, LEN as u32 * 8 - at, "the rest of the file");
        assert_eq!(r.rest_code, RS_OK);
        assert_eq!((r.extra, r.extra_code), (EXTRA_CLOCKS, RS_OK));
        assert_eq!(r.ran, 0x1f);
        let ms = measures(&ev);
        assert_eq!(
            ms,
            vec![
                (PH_U, true, 0),
                (PH_C0, false, at),
                (PH_C1, false, LEN as u32 * 8),
                (PH_C2, false, LEN as u32 * 8 + EXTRA_CLOCKS),
                (PH_U2, true, LEN as u32 * 8 + EXTRA_CLOCKS),
            ],
            "at {at}"
        );
        // Every bit of the file, in order, then 512 ones; nothing else.
        let mut want = file_bits();
        want.extend(std::iter::repeat(true).take(EXTRA_CLOCKS as usize));
        assert_eq!(clocks(&ev), want, "at {at}");
        // Lines before each phase: U low/low, C nSTATUS and CONF_DONE high.
        assert_eq!(r.lines, [0, 3, 3, 3, 0]);
        assert_eq!(r.a.post, [0; 4]);
        assert_eq!(r.at_us[PH_C0 as usize], 0);
        assert_eq!(r.at_us[PH_C1 as usize], 35_000 + r.rest * 4 + 1, "accounted: the phase and the clocks at 4 us");
        assert!(r.hold_us < HOLD_CAP_US);
        // nCONFIG: low (U), released by the start, low before U2; never in between.
        let asserts: Vec<usize> = ev.iter().enumerate().filter(|(_, e)| **e == E::Assert).map(|(i, _)| i).collect();
        let u2 = ev.iter().position(|e| matches!(e, E::Measure { ph: 4, .. })).unwrap();
        let c0 = ev.iter().position(|e| matches!(e, E::Measure { ph: 1, .. })).unwrap();
        assert!(asserts.iter().all(|&i| i < c0 || i > ev.iter().rposition(|e| matches!(e, E::Measure { ph: 3, .. })).unwrap()));
        assert!(asserts.iter().any(|&i| i < u2 && i > c0));
        // The post samples come between nCONFIG low and U2.
        let gaps: Vec<u32> = ev[*asserts.last().unwrap()..u2]
            .iter()
            .filter_map(|e| if let E::Delay(us) = e { Some(*us) } else { None })
            .collect();
        assert_eq!(gaps, vec![1_000, 10_000, 100_000]);
    }
}

#[test]
fn done_in_the_padding() {
    let at = LEN as u32 * 8 + 5;
    let (r, ev) = run(M { done_at: Some(at), ..M::default() }, None);
    assert_eq!((r.a.code, r.a.clk, r.a.pad, r.a.bytes), (FR_DONE, at, 5, LEN as u32));
    assert_eq!((r.rest, r.rest_code), (0, RS_OK));
    assert_eq!(r.extra, EXTRA_CLOCKS);
    assert_eq!(r.ran, 0x1f);
    assert_eq!(clocks(&ev).len() as u32, at + EXTRA_CLOCKS);
}

#[test]
fn no_conf_done_measures_only_u() {
    let (r, ev) = run(M::default(), None);
    assert_eq!(r.a.code, FR_NO_DONE);
    assert_eq!(r.ran, (1 << PH_U) | (1 << PH_U2));
    assert_eq!((r.rest_code, r.extra_code), (RS_NOT_RUN, RS_NOT_RUN));
    assert_eq!(clocks(&ev).len() as u32, LEN as u32 * 8 + FULL_PAD_CAP);
    let ms = measures(&ev);
    assert_eq!(ms.iter().map(|m| (m.0, m.1)).collect::<Vec<_>>(), vec![(PH_U, true), (PH_U2, true)]);
    assert_eq!(r.lines[1..4], [L_NONE; 3]);

    let (r, _) = run(M { drop_at: Some(100), ..M::default() }, None);
    assert_eq!((r.a.code, r.a.clk), (FR_DROP, 100));
    assert_eq!(r.ran, 0x11);

    let (r, _) = run(M::default(), Some(3));
    assert_eq!((r.a.code, r.ran), (FR_DECODE, 0x11));
}

#[test]
fn nstatus_drop_after_conf_done() {
    // nSTATUS falls during the rest of the file: B stops there, C is not
    // clocked (nSTATUS low before it), every phase still measured.
    let at = LEN as u32 * 8 - 17;
    let (r, ev) = run(M { done_at: Some(at), drop_at: Some(at + 5), ..M::default() }, None);
    assert_eq!(r.a.code, FR_DONE);
    assert_eq!((r.rest, r.rest_code), (5, RS_DROP));
    assert_eq!((r.extra, r.extra_code), (0, RS_DROP));
    assert_eq!(r.ran, 0x1f);
    assert_eq!(clocks(&ev).len() as u32, at + 5);
    // In the extra clocks.
    let (r, _) = run(M { done_at: Some(at), drop_at: Some(LEN as u32 * 8 + 100), ..M::default() }, None);
    assert_eq!((r.rest_code, r.extra, r.extra_code), (RS_OK, 100, RS_DROP));
}

#[test]
fn a_trip_ends_the_measurements() {
    let at = LEN as u32 * 8 - 17;
    for ph in [PH_U, PH_C0, PH_C1, PH_C2] {
        let (r, ev) = run(M { done_at: Some(at), trip_in_phase: Some(ph), ..M::default() }, None);
        assert!(r.a.tripped);
        let ms = measures(&ev);
        assert_eq!(ms.last().unwrap().0, ph, "no measurement after the trip");
        assert_eq!(r.ran, (1u8 << (ph + 1)) - 1);
    }
    // A trip in the clocks of the rest.
    let (r, ev) = run(M { done_at: Some(at), trip_at: Some(at + 3), ..M::default() }, None);
    assert_eq!((r.rest_code, r.rest), (RS_TRIPPED, 3));
    assert!(r.a.tripped);
    assert_eq!(measures(&ev).last().unwrap().0, PH_C0);
}

#[test]
fn the_hold_cap() {
    // Phases that take 300 ms: C0 and C1 fit, the extra clocks and C2 do
    // not (C1 + one more such phase would pass 900 ms).
    let at = LEN as u32 * 8 - 17;
    let (r, ev) = run(M { done_at: Some(at), phase_us: 300_000, ..M::default() }, None);
    assert_eq!(r.rest_code, RS_OK);
    assert_eq!(r.extra_code, RS_HOLD);
    assert_eq!(r.ran, (1 << PH_U) | (1 << PH_C0) | (1 << PH_C1) | (1 << PH_U2));
    assert!(r.hold_us <= HOLD_CAP_US, "{}", r.hold_us);
    assert_eq!(clocks(&ev).len(), LEN * 8);
    // 500 ms phases: C0 only, B not started.
    let (r, _) = run(M { done_at: Some(at), phase_us: 500_000, ..M::default() }, None);
    assert_eq!((r.rest_code, r.extra_code), (RS_HOLD, RS_HOLD));
    assert_eq!(r.ran, (1 << PH_U) | (1 << PH_C0) | (1 << PH_U2));
}

// ---- sweep9b: the time base ----------------------------------------------------

#[test]
fn alive_check_rejects_a_stopped_or_garbage_counter() {
    // Counting: ~1-4 cycles a spin cycle.
    assert!(counter_moved(1000, 1000 + ALIVE_SPIN));
    assert!(counter_moved(u32::MAX - 10, ALIVE_SPIN * 2), "wraps");
    assert!(counter_moved(0, ALIVE_SPIN / 2));
    // Stopped (sweep 9: DEMCR cleared by the host after boot).
    assert!(!counter_moved(0x1234, 0x1234));
    assert!(!counter_moved(0, 0));
    // A few cycles only, or garbage (the post-run SWD read 0xb95788ad).
    assert!(!counter_moved(0, 3));
    assert!(!counter_moved(0, 0xb957_88ad));
    assert!(!counter_moved(0xb957_88ad, 0x1000_0000));
    assert!(!counter_moved(100, 99), "backwards");
}

#[test]
fn systick_fallback_needs_core_clock_and_a_long_reload() {
    let on = SYST_ENABLE | SYST_CLKSOURCE | 2; // TICKINT too
    assert!(systick_usable(on, 95_999));
    assert!(!systick_usable(on & !SYST_ENABLE, 95_999), "stopped");
    assert!(!systick_usable(on & !SYST_CLKSOURCE, 95_999), "external clock (MCK/8)");
    assert!(!systick_usable(on, 999), "reload too short");
    assert!(!systick_usable(on, 0x0100_0000), "not a 24-bit reload");
}

#[test]
fn down_counter_accumulates_across_reloads() {
    const RVR: u32 = 95_999; // 1 ms at 96 MHz
    // A model SysTick: CVR after `t` cycles from `start`.
    let cvr = |start: u32, t: u64| -> u32 {
        let p = RVR as u64 + 1;
        let pos = (p - 1 - start as u64 + t) % p; // cycles since the last reload
        (p - 1 - pos) as u32
    };
    for start in [0u32, 1, 17, 48_000, RVR] {
        let mut a = DownAcc::new(cvr(start, 0), RVR);
        let mut t = 0u64;
        // Steps of 1..=40_000 cycles (always < one period), 2.5 ms in total,
        // through two reloads; and one long run of 1 ms + 1.5 us windows.
        for step in [1u64, 19, 144, 40_000, 39_999, 96_000 - 1, 13, 25_000, 40_000] {
            t += step;
            assert_eq!(a.update(cvr(start, t)) as u64, t, "start {start} t {t}");
        }
    }
    // The drive window: 1.5 us (144 cycles) crossing a reload exactly.
    let mut a = DownAcc::new(50, RVR);
    assert_eq!(a.update(0), 50);
    assert_eq!(a.update(RVR), 51);
    assert_eq!(a.update(RVR - 92), 51 + 92);
    // Unchanged value: no time.
    assert_eq!(a.update(RVR - 92), 143);
}

#[test]
fn phase_time_never_under_the_systick_ms() {
    // DWT timed the whole phase: the larger of the two.
    assert_eq!(phase_us(Some(35_123), 35), 35_123);
    assert_eq!(phase_us(Some(10), 35), 35_000, "a counter that stopped halfway");
    // Not (wholly) on DWT: the ms rounded up.
    assert_eq!(phase_us(None, 0), 1_000);
    assert_eq!(phase_us(None, 35), 36_000);
    assert_eq!(phase_us(None, u32::MAX), u32::MAX);
    // A dead phase that drives nothing still counts at least 1 ms.
    assert!(phase_us(None, 0) > 0);
}

#[test]
fn line_flags_stay_distinct() {
    let all = [MF_COLLISION, MF_SKIP_COLL, MF_SKIP_STATE, MF_PRE_HIGH, MF_SKIP_TRIP, MF_RESTORE_BAD, MF_WATCH_CAP, MF_SYSTICK];
    let mut seen = 0u8;
    for f in all {
        assert_eq!(f.count_ones(), 1);
        assert_eq!(seen & f, 0);
        seen |= f;
    }
    assert_eq!(seen, 0xff);
    assert_eq!((TB_DWT, TB_SYSTICK, TB_NONE), (0, 1, 2));
    assert_eq!(DEMCR_TRCENA, 1 << 24);
    assert_eq!(LAR_KEY, 0xC5AC_CE55);
}
