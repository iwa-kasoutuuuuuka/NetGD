//! `psload::sweep10`: the variant table (lengths, predictions, the expected
//! codes), the decode bit, and the ten-variant run against a model of the
//! configuration pins (measurement slots in order and in the right nCONFIG
//! state, no DCLK edge while measuring, every bit of each file then the
//! extra clocks, on_done before the rest, report after nCONFIG low, the
//! time check, trips).

use psload::guarded::{DataLineLevels, GuardedPsPins};
use psload::sweep10::*;
use psload::{PsClock, PsPins, PsSource, AG16K};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn the_variant_table() {
    // Fable's predictions (CONF_DONE clock per variant), recomputed: the
    // header bit count - 17 (k3 / k4 / k5 / k8 have a half byte of padding).
    let fable = [387671, 387703, 387815, 387955, 388019, 387827, 387959, 387863, 387843, 387975];
    let lens = [48461, 48465, 48479, 48497, 48505, 48481, 48497, 48485, 48483, 48499];
    for (k, v) in VARIANTS.iter().enumerate() {
        assert_eq!(v.k as usize, k);
        assert_eq!(v.len, lens[k]);
        assert_eq!(v.done_clk, fable[k], "k{k}");
        let half = [3, 4, 5, 8].contains(&k);
        assert_eq!(v.hdr_bits as usize, v.len * 8 - if half { 4 } else { 0 }, "k{k}");
        assert!(done_ok(k, v.done_clk) && done_ok(k, v.done_clk + DONE_TOL) && done_ok(k, v.done_clk - DONE_TOL));
        assert!(!done_ok(k, v.done_clk + DONE_TOL + 1) && !done_ok(k, v.done_clk - DONE_TOL - 1));
    }
    assert_eq!(DONE_BEFORE_END, 17);
    assert_eq!((SLOT_U, SLOT_U2, NSLOT), (0, 11, 12));
    assert_eq!((0..NVAR).map(slot_of).collect::<Vec<_>>(), (1..=10).collect::<Vec<u8>>());
    assert!(BUDGET_MS + 2_000 <= 24_000, "{BUDGET_MS}");
    assert!(VAR_BUDGET_MS < 2_000, "{VAR_BUDGET_MS}");
    eprintln!("budget: variant {VAR_BUDGET_MS} ms, after the gate {BUDGET_FULL_MS} ms, run {BUDGET_MS} ms");
}

#[test]
fn the_expected_codes() {
    // Fable's table, in CANDIDATES order.
    let want = [
        ("M11", "1101000011"), ("L11", "0010111100"), ("T14", "1101000101"), ("R13", "0010111001"),
        ("R12", "1101001001"), ("N12", "1100111000"), ("T7", "0001111100"), ("T8", "0010010111"),
        ("K1", "1110101000"), ("K4", "0001010111"), ("K5", "1110100100"), ("J4", "1110100001"),
        ("P3", "1110010001"), ("L4", "0001101110"), ("M4", "1110001100"), ("T12", "0010110101"),
        ("N11", "1101001100"), ("R11", "1101011000"), ("R5", "1110000101"), ("T5", "0001111001"),
        ("R4", "1110000110"), ("T4", "0001110110"), ("P4", "1110001001"), ("P5", "0001110101"),
        ("T3", "1110001010"), ("M12", "0011000111"), ("K2", "0001001111"), ("R8", "1101100100"),
        ("T9", "0010011011"), ("T11", "0010011110"), ("R9", "1101100010"), ("H16", "0000000000"),
        ("R14", "0010111010"),
    ];
    for (i, (ball, code)) in want.iter().enumerate() {
        assert_eq!(EXPECT[i].ball, *ball, "line {i}");
        assert_eq!(EXPECT[i].code.unwrap_or("0000000000"), *code, "line {i}");
        assert_eq!(expected_bits(i), code_bits(code));
    }
    assert_eq!(code_bits("1000000000"), 1);
    assert_eq!(code_bits("0000000001"), 1 << 9);
    // PA21 (i 31) is the dedicated clock ball.
    assert_eq!(CANDIDATES[31], 21);
    assert!(EXPECT[31].code.is_none());
}

#[test]
fn the_code_bit() {
    let r = |f, lv| PinRes { f, lv, up: 2 };
    assert_eq!(code_bit(&r(MF_PRE_HIGH, 0b111111)), Some(true));
    assert_eq!(code_bit(&r(MF_PRE_HIGH, 0b000000)), Some(false));
    // Back between 20 us and 1 ms: neither.
    assert_eq!(code_bit(&r(MF_PRE_HIGH, 0b110000)), None);
    assert_eq!(code_bit(&r(MF_PRE_HIGH, 0b100000)), None);
    // High at 20 us but low again at 1 ms: neither.
    assert_eq!(code_bit(&r(0, 0b001111)), None);
    for f in [MF_COLLISION, MF_SKIP_COLL, MF_SKIP_STATE, MF_SKIP_TRIP] {
        assert_eq!(code_bit(&r(f, 0b111111)), None);
        assert_eq!(code_bit(&r(f, 0)), None);
    }
    // Timed on SysTick: still a bit.
    assert_eq!(code_bit(&r(MF_SYSTICK, 0)), Some(false));
}

// ---- a model of the configuration pins ---------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum E {
    Assert,
    Release,
    Enable,
    ReleaseData,
    Delay(u32),
    Done(u8),
    Report(u8),
    /// A measurement: slot, nCONFIG low, data lines outputs, clocks of this load.
    Measure { slot: u8, ncfg_low: bool, outputs: bool, clocks: u32 },
}

#[derive(Default)]
struct M {
    ncfg_low: bool,
    outputs: bool,
    dclk: bool,
    data: bool,
    /// Clocks since the last nCONFIG release.
    clocks: u32,
    /// Per variant (index = load number): CONF_DONE at this clock / nSTATUS low.
    done_at: Vec<Option<u32>>,
    drop_at: Vec<Option<u32>>,
    /// The variant being loaded (set by make_source), +1; 0 before the first.
    load: usize,
    trip_in_slot: Option<u8>,
    tripped: bool,
    /// Data bits per load (only kept for the first two loads).
    bits: Vec<Vec<bool>>,
    ev: Vec<E>,
}

impl M {
    fn cur(&self) -> usize {
        self.load.saturating_sub(1)
    }
    fn nstatus(&self) -> bool {
        !self.ncfg_low && self.drop_at.get(self.cur()).copied().flatten().map_or(true, |n| self.clocks < n)
    }
    fn done(&self) -> bool {
        !self.ncfg_low && self.done_at.get(self.cur()).copied().flatten().map_or(false, |n| self.clocks >= n)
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
            let (d, l) = (m.data, m.cur());
            if l < m.bits.len() {
                m.bits[l].push(d);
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
        panic!("the load reads both lines with lines()")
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
        let m = self.0.borrow();
        if m.outputs {
            assert!(m.dclk, "sampled after the rising edge");
        }
        (m.nstatus() as u8) * L_NSTATUS | (m.done() as u8) * L_CONF_DONE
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

/// Variant k's "file": len bytes of a pattern.
fn byte(k: usize, i: usize) -> u8 {
    (i as u32 * 37 + 11 + k as u32 * 5) as u8
}
struct Src {
    k: usize,
    at: usize,
}
impl Iterator for Src {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        if self.at >= VARIANTS[self.k].len {
            return None;
        }
        let b = byte(self.k, self.at);
        self.at += 1;
        Some(b)
    }
}
impl PsSource for Src {
    fn failed(&self) -> bool {
        false
    }
}

struct Out {
    run: Run10,
    reps: Vec<Report10>,
    ev: Vec<E>,
    bits: Vec<Vec<bool>>,
}

fn go(m: M, may: impl Fn(usize) -> bool) -> Out {
    let h = H(Rc::new(RefCell::new(M { ncfg_low: true, bits: vec![Vec::new(); 2], ..m })));
    let (mut pins, mut clk) = (h.clone(), h.clone());
    let (hd, hm, hr, hs) = (h.clone(), h.clone(), h.clone(), h.clone());
    let reps = RefCell::new(Vec::new());
    let run = run10(
        &AG16K,
        &mut pins,
        &mut clk,
        |k| {
            let mut m = hs.0.borrow_mut();
            assert!(!m.ncfg_low && m.clocks == 0, "the source is made after the start, before any clock");
            m.load = k + 1;
            Src { k, at: 0 }
        },
        may,
        || {
            let mut m = hd.0.borrow_mut();
            let l = m.load as u8;
            m.ev.push(E::Done(l));
        },
        |slot, _l| {
            let mut m = hm.0.borrow_mut();
            let e = E::Measure { slot, ncfg_low: m.ncfg_low, outputs: m.outputs, clocks: m.clocks };
            m.ev.push(e);
            if m.trip_in_slot == Some(slot) {
                m.trip();
            }
            36_000
        },
        |r| {
            let mut m = hr.0.borrow_mut();
            assert!(m.ncfg_low, "report with nCONFIG low");
            assert!(!m.outputs);
            m.ev.push(E::Report(r.k));
            reps.borrow_mut().push(*r);
        },
    );
    let m = h.0.borrow();
    assert!(m.ncfg_low, "nCONFIG low on return");
    assert!(!m.outputs, "lines released on return");
    for e in &m.ev {
        if let E::Measure { outputs, .. } = e {
            assert!(!outputs, "measured with DCLK / DATA0 outputs");
        }
    }
    Out { run, reps: reps.into_inner(), ev: m.ev.clone(), bits: m.bits.clone() }
}

fn measures(ev: &[E]) -> Vec<(u8, bool, u32)> {
    ev.iter()
        .filter_map(|e| if let E::Measure { slot, ncfg_low, clocks, .. } = e { Some((*slot, *ncfg_low, *clocks)) } else { None })
        .collect()
}

fn predicted() -> Vec<Option<u32>> {
    VARIANTS.iter().map(|v| Some(v.done_clk)).collect()
}

#[test]
fn ten_variants_in_order() {
    let o = go(M { done_at: predicted(), ..M::default() }, |_| true);
    assert_eq!(o.run, Run10 { ran: 0xfff, nvar: 10, nmeas: 10, stop: STOP_NONE, at: 10, tripped: false });
    assert_eq!(o.reps.len(), NVAR);
    for (k, r) in o.reps.iter().enumerate() {
        let v = &VARIANTS[k];
        assert_eq!(r.k as usize, k);
        assert_eq!((r.a.code, r.a.clk, r.done_ok, r.measured), (FR_DONE, v.done_clk, true, true), "k{k}");
        assert_eq!(r.rest, v.len as u32 * 8 - v.done_clk, "k{k}: the rest of the file");
        assert_eq!((r.rest_code, r.extra, r.extra_code), (RS_OK, EXTRA_CLOCKS, RS_OK), "k{k}");
        assert_eq!(r.line, L_NSTATUS | L_CONF_DONE);
        assert_eq!(r.a.post, [0; 4]);
        // Accounted hold: the clocks at 4 us and the phase.
        assert_eq!(r.hold_us, (r.rest * 4 + 1) + (EXTRA_CLOCKS * 4 + 1) + 36_000, "k{k}");
        assert!(r.hold_us < HOLD_CAP_US);
    }
    // U (nCONFIG low), each variant released with all its clocks, U2 low.
    let mut want = vec![(SLOT_U, true, 0)];
    for (k, v) in VARIANTS.iter().enumerate() {
        want.push((slot_of(k), false, v.len as u32 * 8 + EXTRA_CLOCKS));
    }
    want.push((SLOT_U2, true, VARIANTS[NVAR - 1].len as u32 * 8 + EXTRA_CLOCKS));
    assert_eq!(measures(&o.ev), want);
    // Every bit of the file, in order, then 512 ones (first two loads kept).
    for k in 0..2 {
        let mut w: Vec<bool> =
            (0..VARIANTS[k].len).flat_map(|i| (0..8).map(move |b| byte(k, i) & (1 << b) != 0)).collect();
        w.extend(std::iter::repeat(true).take(EXTRA_CLOCKS as usize));
        assert!(o.bits[k] == w, "k{k}: the bits sent");
    }
    // Per variant: release, CONF_DONE (on_done), measure, nCONFIG low, post
    // samples (1, 10, 100 ms), report; nothing released after the report
    // but the next variant's start.
    let pos = |e: &E| o.ev.iter().position(|x| x == e).unwrap();
    for k in 0..NVAR {
        let done = pos(&E::Done(k as u8 + 1));
        let meas = o.ev.iter().position(|e| matches!(e, E::Measure { slot, .. } if *slot == slot_of(k))).unwrap();
        let rep = pos(&E::Report(k as u8));
        assert!(done < meas && meas < rep, "k{k}");
        let between = &o.ev[meas..rep];
        assert!(between.contains(&E::Assert));
        let gaps: Vec<u32> =
            between.iter().filter_map(|e| if let E::Delay(us) = e { Some(*us) } else { None }).collect();
        assert_eq!(gaps, vec![1_000, 10_000, 100_000]);
        // nCONFIG stays low from the report to the next release.
        if k + 1 < NVAR {
            let next = o.ev[rep..].iter().position(|e| *e == E::Release).unwrap() + rep;
            assert!(o.ev[rep..next].iter().all(|e| !matches!(e, E::Enable | E::Measure { .. })));
        }
    }
}

#[test]
fn conf_done_off_the_prediction_is_flagged_and_still_measured() {
    let mut d = predicted();
    d[3] = Some(VARIANTS[3].done_clk + DONE_TOL + 1);
    d[5] = Some(VARIANTS[5].done_clk - DONE_TOL);
    let o = go(M { done_at: d, ..M::default() }, |_| true);
    assert!(!o.reps[3].done_ok && o.reps[3].measured);
    assert!(o.reps[5].done_ok);
    assert_eq!(o.run.nmeas, 10);
}

#[test]
fn a_variant_without_conf_done_is_not_measured() {
    let mut d = predicted();
    d[2] = None;
    let o = go(M { done_at: d, ..M::default() }, |_| true);
    let r = &o.reps[2];
    assert_eq!((r.a.code, r.measured, r.line), (FR_NO_DONE, false, L_NONE));
    assert_eq!(r.a.clk, VARIANTS[2].len as u32 * 8 + FULL_PAD_CAP);
    assert_eq!((r.rest_code, r.extra_code), (RS_NOT_RUN, RS_NOT_RUN));
    assert_eq!(o.run.ran, 0xfff & !(1 << slot_of(2)));
    assert_eq!((o.run.nvar, o.run.nmeas, o.run.stop), (10, 9, STOP_NONE));
    // nSTATUS low in the data: the same.
    let mut dr = vec![None; NVAR];
    dr[7] = Some(1000);
    let o = go(M { done_at: predicted(), drop_at: dr, ..M::default() }, |_| true);
    assert_eq!((o.reps[7].a.code, o.reps[7].a.clk, o.reps[7].measured), (FR_DROP, 1000, false));
    assert_eq!(o.run.nmeas, 9);
}

#[test]
fn nstatus_low_after_conf_done() {
    // In the rest of the file: no extra clocks, still measured.
    let mut dr = vec![None; NVAR];
    dr[0] = Some(VARIANTS[0].done_clk + 5);
    dr[1] = Some(VARIANTS[1].len as u32 * 8 + 100);
    let o = go(M { done_at: predicted(), drop_at: dr, ..M::default() }, |_| true);
    assert_eq!((o.reps[0].rest, o.reps[0].rest_code, o.reps[0].extra_code), (5, RS_DROP, RS_NOT_RUN));
    assert!(o.reps[0].measured);
    assert_eq!((o.reps[1].rest_code, o.reps[1].extra, o.reps[1].extra_code), (RS_OK, 100, RS_DROP));
    assert!(o.reps[1].measured);
}

#[test]
fn the_time_check_stops_before_a_variant() {
    let o = go(M { done_at: predicted(), ..M::default() }, |k| k < 4);
    assert_eq!((o.run.nvar, o.run.nmeas, o.run.stop, o.run.at), (4, 4, STOP_TIME, 4));
    assert_eq!(o.run.ran, 0b1 | 0b11110 | (1 << SLOT_U2));
    assert_eq!(o.reps.len(), 4);
    assert_eq!(measures(&o.ev).last().unwrap().0, SLOT_U2);
}

#[test]
fn a_trip_ends_the_run() {
    let o = go(M { done_at: predicted(), trip_in_slot: Some(slot_of(3)), ..M::default() }, |_| true);
    assert!(o.run.tripped);
    assert_eq!((o.run.nvar, o.run.stop, o.run.at), (4, STOP_TRIP, 4));
    assert_eq!(measures(&o.ev).last().unwrap().0, slot_of(3), "nothing measured after the trip");
    assert_eq!(o.reps.len(), 4);
    assert!(o.reps[3].a.tripped);
    // In U: no variant at all.
    let o = go(M { done_at: predicted(), trip_in_slot: Some(SLOT_U), ..M::default() }, |_| true);
    assert_eq!((o.run.nvar, o.run.stop, o.run.ran), (0, STOP_TRIP, 1));
}

// ---- psload::b4::load_keep: load_measure's pin calls, then nCONFIG released ----------------

/// One load of variant 0's file with `load_measure` (a measurement that
/// returns at once) or `b4::load_keep`: the events, nCONFIG low at the end,
/// the report.
fn one_load(m: M, keep: bool) -> (Vec<E>, bool, Report10) {
    let h = H(Rc::new(RefCell::new(M { ncfg_low: true, bits: vec![Vec::new(); 2], load: 1, ..m })));
    let (mut pins, mut clk) = (h.clone(), h.clone());
    let (hd, hm) = (h.clone(), h.clone());
    let v = &VARIANTS[0];
    let src = || Src { k: 0, at: 0 };
    let done = || hd.0.borrow_mut().ev.push(E::Done(1));
    let r = if keep {
        psload::b4::load_keep(&AG16K, &mut pins, &mut clk, v.len, v.done_clk, src, done)
    } else {
        load_measure(&AG16K, &mut pins, &mut clk, 0, v.len, v.done_clk, 0, src, done, &mut |slot, _| {
            let mut m = hm.0.borrow_mut();
            let e = E::Measure { slot, ncfg_low: m.ncfg_low, outputs: m.outputs, clocks: m.clocks };
            m.ev.push(e);
            0
        })
    };
    let m = h.0.borrow();
    assert!(!m.outputs, "DCLK / DATA0 inputs on return");
    (m.ev.clone(), m.ncfg_low, r)
}

#[test]
fn b4_load_keep_is_load_measure_up_to_its_measurement() {
    let m = || M { done_at: vec![Some(VARIANTS[0].done_clk)], ..M::default() };
    let (em, low_m, rm) = one_load(m(), false);
    let (ek, low_k, rk) = one_load(m(), true);
    let at = em.iter().position(|e| matches!(e, E::Measure { .. })).expect("measured");
    assert_eq!(&ek[..at], &em[..at], "the same pin calls up to the measurement");
    // After it only DCLK / DATA0 released once more (idempotent; load_measure
    // does the same in its step 3), and nCONFIG left alone.
    assert_eq!(&ek[at..], &[E::ReleaseData]);
    assert!(low_m, "load_measure sinks nCONFIG");
    assert!(!low_k, "load_keep leaves the FPGA configured");
    assert!(psload::b4::load_ok(&rk));
    assert_eq!((rk.a.code, rk.a.clk, rk.rest, rk.extra), (rm.a.code, rm.a.clk, rm.rest, rm.extra));
    assert_eq!((rk.done_ok, rk.rest_code, rk.extra_code), (true, RS_OK, RS_OK));
}

#[test]
fn b4_load_keep_sinks_nconfig_when_not_ok() {
    // CONF_DONE off the prediction: configured, but not the image (nCONFIG low).
    let (_, low, r) = one_load(M { done_at: vec![Some(VARIANTS[0].done_clk + 500)], ..M::default() }, true);
    assert!(!r.done_ok && !psload::b4::load_ok(&r) && low);
    // No CONF_DONE at all.
    let (_, low, r) = one_load(M { done_at: vec![None], ..M::default() }, true);
    assert!(!psload::b4::load_ok(&r) && low);
    // nSTATUS drops in the rest of the file.
    let (_, low, r) = one_load(
        M { done_at: vec![Some(VARIANTS[0].done_clk)], drop_at: vec![Some(VARIANTS[0].done_clk + 3)], ..M::default() },
        true,
    );
    assert_eq!(r.rest_code, RS_DROP);
    assert!(!psload::b4::load_ok(&r) && low);
}
