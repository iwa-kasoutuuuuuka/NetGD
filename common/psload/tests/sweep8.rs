//! `psload::sweep8`: the table, its byte rule, the gate of the full load
//! and the full load itself (against a small model of the configuration
//! pins: when CONF_DONE rises no further DCLK edge, the hold with nCONFIG
//! released, DATA = 1 padding capped and watched, nCONFIG low at the end).
//!
//! The test marked "real" reads stage0.rbf (`NETGD_STAGE0_EP2C5_RBF`, else
//! the CI artefact next to this worktree; no bitstream byte is in a test)
//! and is skipped, with a note, if it is missing.

use psload::guarded::{DataLineLevels, GuardedError, GuardedPsPins};
use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep8::*;
use psload::{PsClock, PsPins, PsSource, AG16K};
use std::cell::RefCell;
use std::rc::Rc;

const CUT: usize = psload::sweep3::CUT;
const STG_DEFAULT: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../../OpenGDEmu-ep2c5/out-ci/run3/stage0-ep2c5-rbf/stage0.rbf");

#[test]
fn table_matches_the_plan() {
    assert_eq!(ATTEMPTS.len(), 7);
    assert_eq!((N_CUT, FULL, N), (7, 7, 8));
    assert_eq!(CONTROLS, [0, 6]);
    assert_eq!((MAX_CUT, STG_LEN), (48_230, 48_342));
    let want: [(Src8, u32, &[(u32, u8)], Option<u32>); 7] = [
        (Src8::Real, 1024, &[], Some(582)),
        (Src8::Stg, 2304, &[], None),
        (Src8::Stg, 2304, &[(0x603, 0x01)], Some(12_707)),
        (Src8::Stg, 48_230, &[], None),
        (Src8::Stg, 48_230, &[(0x5e5e, 0x01)], Some(193_535)),
        (Src8::Stg, 48_230, &[(0xbbd5, 0x01)], Some(385_067)),
        (Src8::Real, 1024, &[], Some(582)),
    ];
    for (i, (a, (src, cut, flips, expect))) in ATTEMPTS.iter().zip(want).enumerate() {
        assert_eq!((a.src, a.cut, a.expect), (src, cut, expect), "#{i}");
        let f: Vec<(u32, u8)> = a.flips.iter().map(|f| (f.at, f.x)).collect();
        assert_eq!(f, flips, "#{i}");
        assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}");
    }
    assert!(ATTEMPTS.iter().all(|a| a.cut as usize <= FRAME1268_END));
    assert_eq!(STG_HDR_BITS, 386_736);
    assert!(BUDGET_MS <= 15_000, "{BUDGET_MS} ms");
    assert_eq!(HDR_D6.map(|f| (f.at, f.x)), [(0x11, 0x08), (0x1a, 0x08), (0x23, 0x08)]);
}

fn synth() -> ([u8; CUT], Vec<u8>) {
    let mut r = [0u8; CUT];
    for (i, b) in r.iter_mut().enumerate() {
        *b = (((i * 7) ^ ((i >> 3) * 13)) + 0x5a) as u8;
    }
    let mut y: Vec<u8> = (0..STG_LEN).map(|i| ((i * 29) ^ 0x3c) as u8).collect();
    for at in HDR_OPT_AT {
        y[at as usize] = HDR_OPT_FILE;
    }
    (r, y)
}

#[test]
fn bytes_sent() {
    let (r, y) = synth();
    for d6 in [false, true] {
        let mut out = vec![0u8; STG_LEN];
        for (i, a) in ATTEMPTS.iter().enumerate() {
            let n = sent(a, &r, &y, d6, &mut out);
            assert_eq!(n, a.cut as usize);
            let got = &out[..n];
            match a.src {
                Src8::Real => assert_eq!(got, &r[..], "#{i}: the control is never patched"),
                Src8::Stg => {
                    let mut want = y[..n].to_vec();
                    for f in a.flips {
                        want[f.at as usize] ^= f.x;
                    }
                    if d6 {
                        for at in HDR_OPT_AT {
                            want[at as usize] = HDR_OPT_V55;
                        }
                    }
                    assert_eq!(got, &want[..], "#{i} d6={d6}");
                    let diff: u32 = got.iter().zip(&y).map(|(a, b)| (a ^ b).count_ones()).sum();
                    assert_eq!(diff, a.flips.len() as u32 + if d6 { 3 } else { 0 }, "#{i}");
                }
            }
        }
        let n = sent_full(&y, d6, &mut out);
        assert_eq!(n, STG_LEN);
        let changed: Vec<usize> = (0..n).filter(|&i| out[i] != y[i]).collect();
        assert_eq!(changed, if d6 { vec![0x11, 0x1a, 0x23] } else { vec![] });
    }
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

fn good() -> [Rec; 7] {
    let mut r = [Rec::default(); 7];
    for (i, a) in ATTEMPTS.iter().enumerate() {
        r[i] = match a.expect {
            Some(c) => rec(RC_DROP, c),
            None => rec(RC_CLEAN, a.cut * 8),
        };
    }
    r
}

#[test]
fn gate() {
    let g = good();
    assert_eq!(psload::sweep8::gate(&g), 0);
    assert!(controls_agree(&g));
    // Any one attempt off by anything fails the gate, on its own bit.
    for i in 0..7 {
        let mut bad = Vec::new();
        let r = g[i];
        bad.push(Rec { ran: false, ..r });
        bad.push(Rec { clk: r.clk + 1, ..r });
        bad.push(Rec { clk: r.clk - 1, ..r });
        bad.push(Rec { code: psload::sweep3::RC_DROP_CHECK, ..r });
        bad.push(Rec { code: RC_CONFDONE_TRIP, ..r });
        bad.push(Rec { code: psload::sweep3::RC_TRIPPED, ..r });
        if r.code == RC_CLEAN {
            bad.push(Rec { end_nstatus_high: false, ..r });
            bad.push(rec(RC_DROP, r.clk));
            bad.push(rec(psload::sweep3::RC_NO_DONE, r.clk));
        } else {
            bad.push(rec(RC_CLEAN, ATTEMPTS[i].cut * 8));
        }
        for b in bad {
            let mut recs = g;
            recs[i] = b;
            assert_eq!(psload::sweep8::gate(&recs), 1 << i, "#{i} {b:?}");
        }
    }
    let mut recs = g;
    recs[0].clk = 583;
    assert!(!controls_agree(&recs));
    recs[6].clk = 581;
    assert_eq!(psload::sweep8::gate(&recs), 0x41);
    assert_eq!(psload::sweep8::gate(&[Rec::default(); 7]), 0x7f);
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
}

#[derive(Default)]
struct M {
    ncfg_low: bool,
    outputs: bool,
    dclk: bool,
    data: bool,
    /// Rising edges since nCONFIG was last released.
    clocks: u32,
    /// CONF_DONE rises after this many clocks; nSTATUS drops after this many.
    done_at: Option<u32>,
    drop_at: Option<u32>,
    /// The deadline trips after this many clocks (the hook: lines released,
    /// nCONFIG sunk).
    trip_at: Option<u32>,
    tripped: bool,
    ev: Vec<E>,
}

impl M {
    fn nstatus(&self) -> bool {
        !self.ncfg_low && self.drop_at.map_or(true, |n| self.clocks < n)
    }
    fn done(&self) -> bool {
        !self.ncfg_low && self.done_at.map_or(false, |n| self.clocks >= n)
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
        // No edge once CONF_DONE has been seen high (the load must stop).
        if high && !m.dclk {
            assert!(!m.ev.iter().any(|e| matches!(e, E::Lines(l) if l & L_CONF_DONE != 0)), "a DCLK edge after CONF_DONE");
            m.clocks += 1;
            let d = m.data;
            m.ev.push(E::Clock { data: d });
            if m.trip_at == Some(m.clocks) {
                m.tripped = true;
                m.outputs = false;
                m.ncfg_low = true;
                m.ev.push(E::ReleaseData);
                m.ev.push(E::Assert);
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
        m.outputs = true;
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

fn run(m: M, fail_at: Option<usize>) -> (FullReport, Vec<E>) {
    let h = H(Rc::new(RefCell::new(M { ncfg_low: true, ..m })));
    let (mut pins, mut clk) = (h.clone(), h.clone());
    let data: Vec<u8> = (0..LEN as u32).map(|i| (i * 37 + 11) as u8).collect();
    let done = std::cell::Cell::new(None);
    let r = full_load(&AG16K, &mut pins, &mut clk, LEN, || Src { data, at: 0, fail_at, failed: false }, |r| {
        // Called once, before the hold: lines released, nCONFIG still released.
        assert!(!h.0.borrow().outputs && !h.0.borrow().ncfg_low);
        done.set(Some(r.clk));
    });
    assert_eq!(done.get().is_some(), r.code == FR_DONE);
    if let Some(c) = done.get() {
        assert_eq!(c, r.clk);
    }
    let ev = h.0.borrow().ev.clone();
    assert!(h.0.borrow().ncfg_low, "nCONFIG low on return");
    assert!(!h.0.borrow().outputs, "lines released on return");
    (r, ev)
}

fn pos(ev: &[E], f: impl Fn(&E) -> bool) -> Vec<usize> {
    ev.iter().enumerate().filter(|(_, e)| f(e)).map(|(i, _)| i).collect()
}

/// The end of a run: lines released, then (hold) nCONFIG sunk, then the
/// post samples.
fn check_end(ev: &[E], hold: bool) {
    let last_clock = pos(ev, |e| matches!(e, E::Clock { .. })).last().copied().unwrap_or(0);
    let rel = pos(ev, |e| *e == E::ReleaseData);
    let asrt = pos(ev, |e| *e == E::Assert);
    let rel = *rel.last().unwrap();
    let asrt = *asrt.last().unwrap();
    assert!(last_clock < rel && rel < asrt, "release the lines, then sink nCONFIG");
    let between = &ev[rel..asrt];
    let held: u32 = between.iter().map(|e| if let E::Delay(us) = e { *us } else { 0 }).sum();
    assert_eq!(held, if hold { HOLD_US } else { 0 });
    assert_eq!(pos(between, |e| matches!(e, E::Lines(_))).len(), if hold { HOLD_SAMPLES } else { 0 });
    let after = &ev[asrt..];
    let gaps: Vec<u32> = after.iter().filter_map(|e| if let E::Delay(us) = e { Some(*us) } else { None }).collect();
    assert_eq!(gaps, POST_GAP_US.iter().copied().filter(|&g| g != 0).collect::<Vec<_>>());
    assert_eq!(pos(after, |e| matches!(e, E::Lines(_))).len(), 4);
}

#[test]
fn full_load_stops_at_conf_done_and_holds() {
    for at in [1, 7, 8, 9, 300, LEN as u32 * 8] {
        let (r, ev) = run(M { done_at: Some(at), ..M::default() }, None);
        assert_eq!(r.code, FR_DONE, "at {at}");
        assert_eq!(r.clk, at, "stopped at the edge that raised it");
        assert_eq!(r.bytes, (at - 1) / 8, "whole bytes before the stopping one");
        assert_eq!((r.pad, r.tripped), (0, false));
        assert_eq!(r.stop, L_NSTATUS | L_CONF_DONE);
        assert_eq!(r.hold, [L_NSTATUS | L_CONF_DONE; HOLD_SAMPLES], "nCONFIG released through the hold");
        assert_eq!(r.post, [0; 4], "both low once nCONFIG is sunk");
        assert_eq!(pos(&ev, |e| matches!(e, E::Clock { .. })).len() as u32, at);
        check_end(&ev, true);
        // The re-arm: the sweep's nCONFIG low is released before the handshake.
        assert_eq!(ev[0], E::Delay(psload::guarded::SWEEP_RESET_US));
        assert_eq!(ev[1], E::Release);
    }
}

#[test]
fn full_load_pads_with_ones_then_gives_up() {
    let (r, ev) = run(M::default(), None);
    assert_eq!(r.code, FR_NO_DONE);
    assert_eq!((r.bytes, r.pad, r.clk), (LEN as u32, FULL_PAD_CAP, LEN as u32 * 8 + FULL_PAD_CAP));
    let clocks: Vec<bool> = ev.iter().filter_map(|e| if let E::Clock { data } = e { Some(*data) } else { None }).collect();
    assert!(clocks[LEN * 8..].iter().all(|&d| d), "padding is DATA = 1");
    assert_eq!(clocks.len(), LEN * 8 + FULL_PAD_CAP as usize);
    assert_eq!(r.stop, L_NONE);
    check_end(&ev, false);
}

#[test]
fn full_load_done_in_the_padding() {
    let at = LEN as u32 * 8 + 5;
    let (r, ev) = run(M { done_at: Some(at), ..M::default() }, None);
    assert_eq!((r.code, r.clk, r.pad, r.bytes), (FR_DONE, at, 5, LEN as u32));
    check_end(&ev, true);
}

#[test]
fn full_load_nstatus_drop() {
    for at in [3, 200, LEN as u32 * 8 + 2] {
        let (r, ev) = run(M { drop_at: Some(at), ..M::default() }, None);
        assert_eq!((r.code, r.clk), (FR_DROP, at), "at {at}");
        assert_eq!(r.stop, 0);
        assert_eq!(r.hold, [L_NONE; HOLD_SAMPLES]);
        check_end(&ev, false);
    }
}

#[test]
fn full_load_decode_short_and_trip() {
    let (r, ev) = run(M::default(), Some(10));
    assert_eq!((r.code, r.bytes, r.pad), (FR_DECODE, 10, 0));
    check_end(&ev, false);

    let h = H(Rc::new(RefCell::new(M { ncfg_low: true, ..M::default() })));
    let (mut p, mut c) = (h.clone(), h.clone());
    let r = full_load(&AG16K, &mut p, &mut c, LEN + 1, || Src { data: vec![0; LEN], at: 0, fail_at: None, failed: false }, |_| panic!());
    assert_eq!((r.code, r.bytes, r.pad), (FR_SHORT, LEN as u32, 0));

    let (r, ev) = run(M { trip_at: Some(100), ..M::default() }, None);
    assert_eq!(r.code, FR_TRIPPED);
    assert!(r.tripped);
    assert!(r.clk <= 104, "stops within the byte");
    assert!(pos(&ev, |e| matches!(e, E::Delay(us) if *us == HOLD_STEP_US)).is_empty(), "no hold");
}

#[test]
fn full_load_refuses_conf_done_at_start() {
    let (r, ev) = run(M { done_at: Some(0), ..M::default() }, None);
    assert_eq!((r.code, r.clk), (FR_DONE_AT_START, 0));
    assert!(pos(&ev, |e| matches!(e, E::Clock { .. } | E::Enable)).is_empty());
    let g = r.guard;
    assert_eq!(g, None::<GuardedError>);
}

#[test]
fn full_load_rearm_stuck() {
    let (r, ev) = run(M { drop_at: Some(0), ..M::default() }, None);
    assert_eq!(r.code, FR_REARM);
    assert!(pos(&ev, |e| matches!(e, E::Clock { .. } | E::Enable)).is_empty());
}

/// Real: stage0.rbf's length, cksum, header option bytes and ff tail.
#[test]
fn real_file() {
    let path = std::env::var("NETGD_STAGE0_EP2C5_RBF").unwrap_or_else(|_| STG_DEFAULT.to_string());
    let Ok(d) = std::fs::read(&path) else {
        eprintln!("note: {path} missing; real-file test skipped");
        return;
    };
    assert_eq!(d.len(), STG_FILE_LEN);
    let mut c = psload::guarded::Cksum::new();
    d.iter().for_each(|&b| c.update(b));
    assert_eq!(c.finish(), STG_FILE_CKSUM);
    assert!(d[..16].iter().all(|&b| b == 0xff));
    for at in HDR_OPT_AT {
        assert_eq!(d[at as usize], HDR_OPT_FILE, "{at:#x}");
        assert_eq!(d[at as usize - 1], 0x6a);
    }
    let len = u32::from_le_bytes([d[0x15], d[0x16], d[0x17], d[0x18]]);
    assert_eq!(len, STG_HDR_BITS, "the header's bit count");
    assert!(d[FF_TAIL..].iter().all(|&b| b == 0xff) && d[FF_TAIL - 1] != 0xff);
    for a in &ATTEMPTS {
        for f in a.flips {
            assert!((f.at as usize) < FRAME1268_END);
        }
    }
}
