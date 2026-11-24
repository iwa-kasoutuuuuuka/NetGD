//! `psload::guarded` against a small model of the five lines, recording the
//! order of everything the loader does to them.

use psload::guarded::*;
use psload::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum E {
    Mark,
    Assert,
    Release,
    Disarm,
    ReadData,
    Passed(DataLineLevels),
    Enable,
    Refused,
    ReleaseData { keep_dclk: bool },
    Clock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fpga {
    Good,
    LowFromStart,
    StuckHigh,
    StuckLow,
    /// nSTATUS drops once this many clocks went in.
    DropAfterBits(u32),
    /// Follows nCONFIG down, then reads high again at the n-th (0-based)
    /// read after the assert.
    RisesAt(u32),
    /// As `DropAfterBits`, counted from each reset (every attempt drops).
    DropEach(u32),
    /// Drops after this many clocks of the first attempt and never rises
    /// again.
    DropThenStuck(u32),
}

struct M {
    fpga: Fpga,
    /// DCLKs until CONF_DONE; `None` = never.
    done_after: Option<u32>,
    done_at_start: bool,
    refuse: bool,
    /// Bit n set: the n-th read of that line returns low.
    data0_low: u32,
    dclk_low: u32,
    data0_reads: u32,
    dclk_reads: u32,
    t_us: u64,
    /// The deadline hook has fired (set at once, or after this many delays).
    tripped: bool,
    trip_after_delays: Option<u32>,
    delays: u32,
    /// nSTATUS reads while nCONFIG was sunk.
    low_reads: u32,
    ncfg_low: bool,
    seen_reset: bool,
    outputs: bool,
    dclk: bool,
    clocks: u32,
    /// Clocks since the last nCONFIG assert.
    att_clocks: u32,
    stuck: bool,
    ev: Vec<E>,
    /// Diagnostics hooks, kept out of `ev`: stream starts, byte indices
    /// seen, `on_nstatus_dropped` argument, and (outputs, nCONFIG low) when
    /// `before_final_nconfig` ran.
    hook_starts: u32,
    hook_bytes: Vec<u32>,
    hook_drop: Option<u32>,
    hook_final: Option<(bool, bool)>,
}

impl M {
    fn new(fpga: Fpga, done_after: Option<u32>) -> Self {
        M {
            fpga,
            done_after,
            done_at_start: false,
            refuse: false,
            data0_low: 0,
            dclk_low: 0,
            data0_reads: 0,
            dclk_reads: 0,
            t_us: 0,
            tripped: false,
            trip_after_delays: None,
            delays: 0,
            low_reads: 0,
            ncfg_low: false,
            seen_reset: false,
            outputs: false,
            dclk: false,
            clocks: 0,
            att_clocks: 0,
            stuck: false,
            ev: vec![],
            hook_starts: 0,
            hook_bytes: vec![],
            hook_drop: None,
            hook_final: None,
        }
    }
    fn count(&self, e: E) -> usize {
        self.ev.iter().filter(|x| **x == e).count()
    }
    fn pos(&self, e: E) -> usize {
        self.ev.iter().position(|x| *x == e).unwrap_or_else(|| panic!("{e:?} missing: {:?}", self.ev))
    }
    /// The last two events that are not clocks: how the run ended.
    fn ending(&self) -> Vec<E> {
        let v: Vec<E> = self.ev.iter().copied().filter(|e| *e != E::Clock).collect();
        v[v.len().saturating_sub(2)..].to_vec()
    }
}

#[derive(Clone)]
struct H(Rc<RefCell<M>>);

impl PsPins for H {
    fn set_nconfig(&mut self, _: bool) {
        panic!("the guarded path must use assert/release");
    }
    fn set_dclk(&mut self, high: bool) {
        let mut m = self.0.borrow_mut();
        assert!(m.outputs, "DCLK moved while not an output");
        if high && !m.dclk {
            m.clocks += 1;
            m.att_clocks += 1;
            m.ev.push(E::Clock);
        }
        m.dclk = high;
    }
    fn set_data(&mut self, _: bool) {
        assert!(self.0.borrow().outputs, "DATA moved while not an output");
    }
    fn nstatus_high(&mut self) -> bool {
        let mut m = self.0.borrow_mut();
        m.t_us += 1;
        let idx = m.low_reads;
        if m.ncfg_low {
            m.low_reads += 1;
        }
        let v = match m.fpga {
            Fpga::LowFromStart => false,
            Fpga::StuckHigh => true,
            Fpga::StuckLow => !m.seen_reset,
            Fpga::Good => !m.ncfg_low,
            Fpga::DropAfterBits(n) => !m.ncfg_low && m.clocks < n,
            Fpga::RisesAt(k) => !m.ncfg_low || idx >= k,
            Fpga::DropEach(n) => !m.ncfg_low && m.att_clocks < n,
            Fpga::DropThenStuck(n) => {
                if m.att_clocks >= n {
                    m.stuck = true;
                }
                !m.ncfg_low && !m.stuck
            }
        };
        // As the firmware's RegPins: reads low once the deadline has tripped.
        v && !m.tripped
    }
    fn conf_done_high(&mut self) -> bool {
        let m = self.0.borrow();
        m.done_at_start || m.done_after.map_or(false, |n| m.clocks >= n)
    }
    fn on_stream_start(&mut self) {
        let mut m = self.0.borrow_mut();
        m.hook_starts += 1;
        // A sweep streams more than once: the drop is per stream.
        m.hook_drop = None;
    }
    fn on_stream_byte(&mut self, index: u32) {
        self.0.borrow_mut().hook_bytes.push(index);
    }
    fn on_nstatus_dropped(&mut self, bytes: u32) {
        let mut m = self.0.borrow_mut();
        assert!(m.hook_drop.is_none(), "dropped reported twice");
        m.hook_drop = Some(bytes);
    }
}

impl GuardedPsPins for H {
    fn mark_run_started(&mut self) {
        self.0.borrow_mut().ev.push(E::Mark);
    }
    fn tripped(&mut self) -> bool {
        self.0.borrow().tripped
    }
    fn assert_nconfig(&mut self) {
        let mut m = self.0.borrow_mut();
        m.ncfg_low = true;
        m.seen_reset = true;
        m.att_clocks = 0;
        m.ev.push(E::Assert);
    }
    fn release_nconfig(&mut self) {
        let mut m = self.0.borrow_mut();
        // As the firmware: after a trip nCONFIG stays low.
        if !m.tripped {
            m.ncfg_low = false;
        }
        m.ev.push(E::Release);
    }
    fn disarm_nconfig(&mut self) {
        let mut m = self.0.borrow_mut();
        m.ncfg_low = false;
        m.ev.push(E::Disarm);
    }
    fn data0_high(&mut self) -> bool {
        let mut m = self.0.borrow_mut();
        assert!(!m.outputs, "sampled while an output");
        let n = m.data0_reads;
        m.data0_reads += 1;
        m.ev.push(E::ReadData);
        m.data0_low >> n & 1 == 0
    }
    fn dclk_high(&mut self) -> bool {
        let mut m = self.0.borrow_mut();
        assert!(!m.outputs, "sampled while an output");
        let n = m.dclk_reads;
        m.dclk_reads += 1;
        m.ev.push(E::ReadData);
        m.dclk_low >> n & 1 == 0
    }
    fn data_lines_passed(&mut self, levels: DataLineLevels) {
        self.0.borrow_mut().ev.push(E::Passed(levels));
    }
    fn enable_data_outputs(&mut self) -> bool {
        let mut m = self.0.borrow_mut();
        if m.refuse || m.tripped {
            m.ev.push(E::Refused);
            return false;
        }
        m.outputs = true;
        m.ev.push(E::Enable);
        true
    }
    fn release_data_outputs(&mut self, keep_dclk: bool) {
        let mut m = self.0.borrow_mut();
        m.outputs = false;
        m.ev.push(E::ReleaseData { keep_dclk });
    }
    fn before_final_nconfig(&mut self, _e: &GuardedError) {
        let mut m = self.0.borrow_mut();
        m.hook_final = Some((m.outputs, m.ncfg_low));
    }
}

impl PsClock for H {
    fn nops(&mut self, _: u32) {}
    fn delay_us(&mut self, us: u32) {
        let mut m = self.0.borrow_mut();
        m.t_us += us as u64;
        m.delays += 1;
        if m.trip_after_delays == Some(m.delays) {
            m.tripped = true;
        }
    }
    fn now_us(&mut self) -> u64 {
        panic!("the guarded path must not depend on the system tick")
    }
}

struct Src {
    data: Vec<u8>,
    at: usize,
    fail: bool,
}
impl Iterator for Src {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        let b = self.data.get(self.at).copied();
        self.at += 1;
        b
    }
}
impl PsSource for Src {
    fn failed(&self) -> bool {
        self.fail
    }
    fn produced(&self) -> u32 {
        self.data.len() as u32
    }
}
fn src(n: usize) -> Src {
    Src { data: vec![0xA5; n], at: 0, fail: false }
}

const LEN: usize = 16;
const ALL_BITS: u32 = LEN as u32 * 8;

fn run_with(
    m: M,
    keep_dclk: bool,
    mk: impl FnMut() -> Src,
) -> (Result<LoadStats, GuardedError>, M) {
    let h = H(Rc::new(RefCell::new(m)));
    let (mut pins, mut clk) = (h.clone(), h.clone());
    let r = guarded_load(&AG16K, &mut pins, &mut clk, LEN, keep_dclk, mk);
    drop((pins, clk));
    let m = Rc::try_unwrap(h.0).ok().expect("sole owner").into_inner();
    (r, m)
}

fn load(m: M) -> (Result<LoadStats, GuardedError>, M) {
    run_with(m, false, || src(LEN))
}

/// The worst the handshake may take on this profile.
fn handshake_bound() -> u64 {
    let p = AG16K;
    (p.nstatus_low_wait_us + p.ncfg_low_us + p.nstatus_high_timeout_us) as u64 * 2 + 1_000
}

fn assert_no_data_activity(m: &M) {
    assert_eq!(m.count(E::Enable), 0);
    assert_eq!(m.clocks, 0);
    assert!(!m.outputs);
}

const REL: E = E::ReleaseData { keep_dclk: false };

#[test]
fn good_load_orders_every_step() {
    let (r, m) = load(M::new(Fpga::Good, Some(ALL_BITS)));
    assert_eq!(r.unwrap().bytes, LEN as u32);
    let (mark, a, rel, en, clk) = (m.pos(E::Mark), m.pos(E::Assert), m.pos(E::Release), m.pos(E::Enable), m.pos(E::Clock));
    assert!(mark < a && a < rel && rel < en && en < clk, "{:?}", m.ev);
    assert_eq!(m.count(E::Assert), 1, "one reset only");
    assert_eq!(*m.ev.last().unwrap(), REL);
    assert!(!m.outputs && !m.ncfg_low);
}

#[test]
fn keep_dclk_applies_to_success_only() {
    let (r, m) = run_with(M::new(Fpga::Good, Some(ALL_BITS)), true, || src(LEN));
    r.unwrap();
    assert_eq!(*m.ev.last().unwrap(), E::ReleaseData { keep_dclk: true });

    let (r, m) = run_with(M::new(Fpga::Good, None), true, || src(LEN));
    r.unwrap_err();
    assert_eq!(m.count(E::ReleaseData { keep_dclk: true }), 0);
}

#[test]
fn nstatus_low_before_reset_drives_nothing() {
    let (r, m) = load(M::new(Fpga::LowFromStart, Some(0)));
    assert_eq!(r, Err(GuardedError::NstatusLowBeforeReset));
    assert_eq!(m.count(E::Assert), 0, "nCONFIG must not move");
    assert_no_data_activity(&m);
    assert_eq!(m.ending(), [REL, E::Disarm]);
}

#[test]
fn nstatus_stuck_high_releases_nconfig_and_never_clocks() {
    let (r, m) = load(M::new(Fpga::StuckHigh, Some(ALL_BITS)));
    assert_eq!(r, Err(GuardedError::NstatusStuckHigh));
    assert_eq!(m.count(E::Assert), 1);
    assert_no_data_activity(&m);
    assert!(!m.ncfg_low, "an unproven line is not left sunk");
    assert_eq!(m.ending(), [REL, E::Disarm]);
    assert!(m.t_us <= handshake_bound(), "{} us", m.t_us);
    assert!(m.t_us >= AG16K.nstatus_low_wait_us as u64);
}

#[test]
fn nstatus_stuck_low_holds_reset_and_never_clocks() {
    let (r, m) = load(M::new(Fpga::StuckLow, Some(ALL_BITS)));
    assert_eq!(r, Err(GuardedError::NstatusStuckLow));
    assert_no_data_activity(&m);
    assert!(m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Assert]);
    assert!(m.t_us <= handshake_bound(), "{} us", m.t_us);
    assert!(m.t_us >= AG16K.nstatus_high_timeout_us as u64);
}

#[test]
fn nstatus_rising_during_the_low_period_is_refused() {
    // Read 0 is the fall wait; reads 1..=4 are the samples across the low
    // period. A rise at any of them must stop the run before the release.
    for k in 1..=4 {
        let (r, m) = load(M::new(Fpga::RisesAt(k), Some(ALL_BITS)));
        assert_eq!(r, Err(GuardedError::NstatusRoseWhileLow), "rise at read {k}");
        assert_no_data_activity(&m);
        assert_eq!(m.count(E::Release), 0, "nCONFIG released only after a clean low period");
        assert_eq!(m.count(E::ReadData), 0, "PA23/PA24 never sampled either");
        assert!(!m.ncfg_low, "PA25 is not proven: released");
        assert_eq!(m.ending(), [REL, E::Disarm]);
        assert!(m.t_us <= handshake_bound(), "{} us", m.t_us);
    }
    // The last sample comes after the whole low period.
    let (_, m) = load(M::new(Fpga::RisesAt(4), Some(ALL_BITS)));
    assert!(m.t_us >= AG16K.ncfg_low_us as u64);
}

#[test]
fn deadline_before_the_assert_never_sinks_nconfig() {
    let mut m = M::new(Fpga::Good, Some(ALL_BITS));
    m.tripped = true;
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::DeadlineBeforeReset));
    assert_eq!(m.count(E::Assert), 0, "PA25 never sunk");
    assert_no_data_activity(&m);
    assert_eq!(m.count(E::ReadData), 0);
    assert!(!m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Disarm]);
}

#[test]
fn deadline_in_the_fall_wait_is_not_a_fall() {
    // PB2 stays high, but a tripped nstatus_high() reads low.
    let mut m = M::new(Fpga::StuckHigh, Some(ALL_BITS));
    m.trip_after_delays = Some(3);
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::DeadlineTripped));
    assert_no_data_activity(&m);
    assert_eq!(m.count(E::ReadData), 0);
    assert_eq!(m.count(E::Release), 0);
    assert!(m.ncfg_low, "armed and tripped: stays low");
    assert_eq!(m.ending(), [REL, E::Assert]);
}

#[test]
fn deadline_in_the_low_period_is_not_a_low_sample() {
    // Each delay in the low period is one slice; trip after the second.
    let mut m = M::new(Fpga::Good, Some(ALL_BITS));
    m.trip_after_delays = Some(2);
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::DeadlineTripped));
    assert_no_data_activity(&m);
    assert_eq!(m.count(E::ReadData), 0);
    assert_eq!(m.count(E::Release), 0);
    assert!(m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Assert]);
}

#[test]
fn deadline_in_the_rise_wait_holds_reset() {
    // Four slices, then the rise-wait polls; the release is skipped by the
    // trip and PB2 never rises.
    let mut m = M::new(Fpga::StuckLow, Some(ALL_BITS));
    m.trip_after_delays = Some(6);
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::DeadlineTripped));
    assert_no_data_activity(&m);
    assert_eq!(m.count(E::ReadData), 0);
    assert!(m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Assert]);
}

#[test]
fn conf_done_high_after_reset_never_clocks() {
    let mut m = M::new(Fpga::Good, Some(ALL_BITS));
    m.done_at_start = true;
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::ConfDoneHighAfterReset));
    assert_no_data_activity(&m);
    assert!(m.ncfg_low);
}

#[test]
fn refused_outputs_hold_reset() {
    let mut m = M::new(Fpga::Good, Some(ALL_BITS));
    m.refuse = true;
    let (r, m) = load(m);
    assert_eq!(r, Err(GuardedError::OutputsRefused));
    assert_no_data_activity(&m);
    assert!(m.ncfg_low);
}

#[test]
fn data_line_levels_each_combination() {
    for (d, c) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut m = M::new(Fpga::Good, Some(ALL_BITS));
        m.data0_low = if d { 0 } else { u32::MAX };
        m.dclk_low = if c { 0 } else { u32::MAX };
        let (r, m) = load(m);
        assert_eq!((m.data0_reads, m.dclk_reads), (DATA_LINE_SAMPLES, DATA_LINE_SAMPLES));
        let levels = DataLineLevels { data0_high: d, dclk_high: c };
        assert_eq!(levels.safe_to_enable(), d && c);
        if d && c {
            r.unwrap();
            let last_read = m.ev.iter().rposition(|e| *e == E::ReadData).unwrap();
            assert!(last_read < m.pos(E::Passed(levels)) && m.pos(E::Passed(levels)) < m.pos(E::Enable));
        } else {
            assert_eq!(r, Err(GuardedError::DataLinesNotHigh(levels)));
            assert_no_data_activity(&m);
            assert!(m.ncfg_low, "the handshake passed: nCONFIG stays sunk");
            assert_eq!(m.ending(), [REL, E::Assert]);
            assert!(!m.ev.iter().any(|e| matches!(e, E::Passed(_))));
        }
    }
}

#[test]
fn one_low_sample_on_either_line_refuses() {
    for n in 0..DATA_LINE_SAMPLES {
        for dclk in [false, true] {
            let mut m = M::new(Fpga::Good, Some(ALL_BITS));
            if dclk {
                m.dclk_low = 1 << n;
            } else {
                m.data0_low = 1 << n;
            }
            let (r, m) = load(m);
            let levels = DataLineLevels { data0_high: dclk, dclk_high: !dclk };
            assert_eq!(r, Err(GuardedError::DataLinesNotHigh(levels)), "sample {n}");
            assert_no_data_activity(&m);
        }
    }
}

#[test]
fn conf_done_timeout_releases_data_then_holds_reset() {
    let (r, m) = load(M::new(Fpga::Good, None));
    assert_eq!(r, Err(GuardedError::Load(PsError::ConfDoneTimeout { padding: AG16K.pad_cap_clocks })));
    assert_eq!(m.clocks, ALL_BITS + AG16K.pad_cap_clocks, "bounded by the pad cap");
    assert!(!m.outputs && m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Assert]);
    assert_eq!(m.count(E::Enable), 1, "no retry");
}

#[test]
fn nstatus_drop_mid_stream_releases_then_holds_reset() {
    let (r, m) = load(M::new(Fpga::DropAfterBits(40), None));
    assert!(matches!(r, Err(GuardedError::Load(PsError::NstatusDropped { .. }))));
    assert!(!m.outputs && m.ncfg_low);
    assert_eq!(m.ending(), [REL, E::Assert]);
}

#[test]
fn diagnostics_hooks_see_the_drop_and_run_before_nconfig_is_sunk() {
    // 40 clocks = 5 bytes; the check before byte 5 sees nSTATUS low.
    let (r, m) = load(M::new(Fpga::DropAfterBits(40), None));
    assert_eq!(r, Err(GuardedError::Load(PsError::NstatusDropped { byte: 5 })));
    assert_eq!(m.hook_starts, 1);
    assert_eq!(m.hook_bytes, [0, 1, 2, 3, 4, 5]);
    assert_eq!(m.hook_drop, Some(5));
    // DCLK / DATA0 already inputs, nCONFIG still released.
    assert_eq!(m.hook_final, Some((false, false)));
    assert_eq!(m.ending(), [REL, E::Assert]);
    // A good load: no drop, no final hook.
    let (r, m) = load(M::new(Fpga::Good, Some(ALL_BITS)));
    assert!(r.is_ok());
    assert_eq!(m.hook_drop, None);
    assert_eq!(m.hook_final, None);
    assert_eq!(m.hook_bytes.len(), LEN);
}

#[test]
fn broken_source_is_a_decode_error() {
    let (r, m) = run_with(M::new(Fpga::Good, Some(ALL_BITS)), false, || Src { fail: true, ..src(LEN) });
    assert_eq!(r, Err(GuardedError::Load(PsError::Decode { produced: LEN as u32 })));
    assert!(!m.outputs && m.ncfg_low);
}

#[test]
fn early_done_and_short_transfer_fail() {
    let (r, m) = load(M::new(Fpga::Good, Some(16)));
    assert_eq!(r, Err(GuardedError::EarlyDone { sent: 2, want: LEN as u32 }));
    assert!(!m.outputs && m.ncfg_low);

    let (r, m) = run_with(M::new(Fpga::Good, Some(8 * 8)), false, || src(8));
    assert_eq!(r, Err(GuardedError::ShortTransfer { sent: 8, want: LEN as u32 }));
    assert!(!m.outputs && m.ncfg_low);
}

#[test]
fn a_failure_builds_one_source_and_one_reset() {
    let mut made = 0;
    let (_, m) = run_with(M::new(Fpga::Good, None), false, || {
        made += 1;
        src(LEN)
    });
    assert_eq!(made, 1);
    // The handshake's assert, and the final hold.
    assert_eq!(m.count(E::Assert), 2);
    assert_eq!(m.count(E::Release), 1);
}

#[test]
fn fault_release_order() {
    let h = H(Rc::new(RefCell::new(M::new(Fpga::Good, None))));
    fault_release(&mut h.clone(), true);
    assert_eq!(h.0.borrow().ev, [REL, E::Assert]);

    let h = H(Rc::new(RefCell::new(M::new(Fpga::Good, None))));
    fault_release(&mut h.clone(), false);
    assert_eq!(h.0.borrow().ev, [REL], "unarmed nCONFIG is not touched");
}

#[test]
fn final_nconfig_table() {
    use GuardedError::*;
    for e in [NstatusLowBeforeReset, NstatusStuckHigh, NstatusRoseWhileLow, DeadlineBeforeReset] {
        assert_eq!(e.final_nconfig(), NconfigFinal::Released);
    }
    for e in [
        NstatusStuckLow,
        DeadlineTripped,
        ConfDoneHighAfterReset,
        DataLinesNotHigh(DataLineLevels { data0_high: false, dclk_high: true }),
        OutputsRefused,
        Load(PsError::ConfDoneTimeout { padding: 0 }),
        EarlyDone { sent: 0, want: 1 },
        ShortTransfer { sent: 0, want: 1 },
    ] {
        assert_eq!(e.final_nconfig(), NconfigFinal::HeldLow);
    }
}

fn cksum(d: &[u8]) -> u32 {
    let mut c = Cksum::new();
    d.iter().for_each(|b| c.update(*b));
    c.finish()
}

#[test]
fn cksum_matches_posix() {
    // `printf 123456789 | cksum`
    assert_eq!(cksum(b"123456789"), 930_766_865);
}

#[test]
fn precheck_paths() {
    let good = cksum(&[0xA5; LEN]);
    let mut made = 0;
    let mut mk = || {
        made += 1;
        src(LEN)
    };
    assert_eq!(precheck(true, true, LEN, good, &mut mk), Err(PrecheckError::AlreadyRan));
    assert_eq!(precheck(false, false, LEN, good, &mut mk), Err(PrecheckError::NoBitstream));
    assert_eq!(precheck(false, true, LEN, good, &mut mk), Ok(()));
    assert_eq!(
        precheck(false, true, LEN + 1, good, &mut mk),
        Err(PrecheckError::Length { got: LEN as u32, want: LEN as u32 + 1 })
    );
    assert_eq!(
        precheck(false, true, LEN, good ^ 1, &mut mk),
        Err(PrecheckError::Cksum { got: good, want: good ^ 1 })
    );
    assert_eq!(made, 3, "the refusals before the decode build no source");
    let mut bad = || Src { fail: true, ..src(LEN) };
    assert_eq!(precheck(false, true, LEN, good, &mut bad), Err(PrecheckError::Decode { produced: LEN as u32 }));
}

// ---- guarded_sweep -----------------------------------------------------

/// The sweep's profile in the firmware: no padding, so an attempt the FPGA
/// does not reject ends right after the data.
const SWEEP: PsProfile = PsProfile { pad_cap_clocks: 0, ..AG16K };

/// (attempt, result, DCLK/DATA0 outputs, nCONFIG low) per report.
type Reports = Vec<(u32, Result<LoadStats, GuardedError>, bool, bool)>;

/// Run a sweep of `n` over `m`. `on_report` may change the model.
fn sweep_with(m: M, n: u32, mut on_report: impl FnMut(u32, &mut M)) -> (SweepEnd, M, Reports, Vec<u32>) {
    let h = H(Rc::new(RefCell::new(m)));
    let (mut pins, mut clk, hr) = (h.clone(), h.clone(), h.clone());
    let mut made = vec![];
    let mut reports = vec![];
    let end = guarded_sweep(
        &SWEEP,
        &mut pins,
        &mut clk,
        LEN,
        n,
        |i| {
            made.push(i);
            src(LEN)
        },
        |i, r| {
            let mut m = hr.0.borrow_mut();
            reports.push((i, *r, m.outputs, m.ncfg_low));
            on_report(i, &mut m);
        },
    );
    drop((pins, clk, hr));
    let m = Rc::try_unwrap(h.0).ok().expect("sole owner").into_inner();
    (end, m, reports, made)
}

#[test]
fn sweep_resets_between_attempts_and_ends_low() {
    // 40 clocks = 5 bytes; every attempt drops at byte 5.
    let (end, m, reps, made) = sweep_with(M::new(Fpga::DropEach(40), None), 3, |_, _| {});
    assert_eq!(end, SweepEnd::Done);
    assert_eq!(made, [0, 1, 2], "one fresh source per attempt, by index");
    assert_eq!(reps.len(), 3);
    for (k, (i, r, outputs, low)) in reps.iter().enumerate() {
        assert_eq!(*i, k as u32);
        assert_eq!(*r, Err(GuardedError::Load(PsError::NstatusDropped { byte: 5 })));
        assert!(!outputs && *low, "reported after DCLK/DATA0 released and nCONFIG sunk");
    }
    assert_eq!(m.count(E::Mark), 1, "GPBR3 marked once");
    assert_eq!(m.pos(E::Mark), 0);
    assert_eq!(m.count(E::Enable), 3);
    // Per attempt: the handshake's assert and the post-attempt one; plus the
    // final hold.
    assert_eq!(m.count(E::Assert), 7);
    // Handshake releases (3) and the re-arm releases between attempts (2).
    assert_eq!(m.count(E::Release), 5);
    assert_eq!(m.count(E::Disarm), 0);
    // Every Enable follows a release of nCONFIG that follows its last assert
    // (the handshake), and every attempt after the first follows a
    // ReleaseData of the one before.
    let v: Vec<E> = m.ev.iter().copied().filter(|e| *e != E::Clock).collect();
    let mut enables = 0;
    for (k, e) in v.iter().enumerate() {
        if *e == E::Enable {
            let last_rel = v[..k].iter().rposition(|x| *x == E::Release).unwrap();
            let last_as = v[..k].iter().rposition(|x| *x == E::Assert).unwrap();
            assert!(last_rel > last_as, "{v:?}");
            if enables > 0 {
                assert!(v[..k].contains(&REL));
            }
            enables += 1;
        }
    }
    assert_eq!(m.ending(), [E::Assert, E::Assert], "post-attempt sink, then the final hold");
    assert!(!m.outputs && m.ncfg_low, "final nCONFIG low");
    assert_eq!(m.clocks, 3 * 40);
}

#[test]
fn sweep_without_padding_ends_each_attempt_at_the_data() {
    let (end, m, reps, _) = sweep_with(M::new(Fpga::Good, None), 2, |_, _| {});
    assert_eq!(end, SweepEnd::Done);
    assert_eq!(reps.len(), 2);
    for (_, r, _, _) in &reps {
        assert_eq!(*r, Err(GuardedError::Load(PsError::ConfDoneTimeout { padding: 0 })));
    }
    assert_eq!(m.clocks, 2 * ALL_BITS, "no padding, no extra clocks");
    assert!(m.ncfg_low && !m.outputs);
}

#[test]
fn sweep_stops_on_a_trip_seen_after_an_attempt() {
    let (end, m, reps, made) = sweep_with(M::new(Fpga::DropEach(40), None), 5, |i, m| {
        if i == 1 {
            m.tripped = true;
        }
    });
    assert_eq!(end, SweepEnd::Tripped { at: 1 });
    assert_eq!(reps.len(), 2);
    assert_eq!(made, [0, 1]);
    assert_eq!(m.count(E::Enable), 2);
    assert!(m.ncfg_low && !m.outputs);
    assert_eq!(*m.ev.last().unwrap(), E::Assert);
}

#[test]
fn sweep_stops_on_a_trip_in_the_rearm_wait() {
    // Delays one attempt takes; the next delay is the re-arm's.
    let (_, m1, _, _) = sweep_with(M::new(Fpga::DropEach(40), None), 1, |_, _| {});
    let mut m = M::new(Fpga::DropEach(40), None);
    m.trip_after_delays = Some(m1.delays + 1);
    let (end, m, reps, _) = sweep_with(m, 4, |_, _| {});
    assert_eq!(end, SweepEnd::Tripped { at: 0 });
    assert_eq!(reps.len(), 1);
    assert_eq!(m.count(E::Enable), 1);
    assert!(m.ncfg_low && !m.outputs, "a trip keeps nCONFIG low");
}

#[test]
fn sweep_stops_when_nstatus_does_not_rise() {
    let (end, m, reps, _) = sweep_with(M::new(Fpga::DropThenStuck(40), None), 4, |_, _| {});
    assert_eq!(end, SweepEnd::NstatusStuckLow { at: 0 });
    assert_eq!(reps.len(), 1);
    assert_eq!(m.count(E::Enable), 1, "no second attempt");
    assert!(m.ncfg_low && !m.outputs);
    assert_eq!(*m.ev.last().unwrap(), E::Assert);
    assert!(m.t_us <= handshake_bound() * 2, "bounded");
}

#[test]
fn sweep_unproven_first_handshake_releases_and_stops() {
    let (end, m, reps, made) = sweep_with(M::new(Fpga::StuckHigh, None), 4, |_, _| {});
    assert_eq!(end, SweepEnd::Unproven { at: 0 });
    assert_eq!(reps.len(), 1);
    assert_eq!(reps[0].1, Err(GuardedError::NstatusStuckHigh));
    assert!(made.is_empty());
    assert_no_data_activity(&m);
    assert!(!m.ncfg_low);
    assert_eq!(*m.ev.last().unwrap(), E::Disarm);
}

#[test]
fn sweep_stops_if_an_attempt_configures() {
    let (end, m, reps, _) = sweep_with(M::new(Fpga::Good, Some(ALL_BITS)), 4, |_, _| {});
    assert_eq!(end, SweepEnd::Configured { at: 0 });
    assert_eq!(reps.len(), 1);
    assert!(reps[0].1.is_ok());
    assert!(m.ncfg_low && !m.outputs, "held in reset");
}

#[test]
fn sweep_drives_only_the_ps_lines() {
    // The model knows only the five PS lines, panics on a DCLK / DATA move
    // while they are inputs and on `set_nconfig` (the guarded path only
    // sinks / releases). Every kind of attempt must get through.
    for f in [Fpga::DropEach(1), Fpga::DropEach(100), Fpga::Good, Fpga::DropThenStuck(9), Fpga::StuckLow] {
        let (_, m, reps, _) = sweep_with(M::new(f, None), 3, |_, _| {});
        assert!(!m.outputs);
        assert_eq!(m.count(E::Mark), 1);
        assert!(reps.iter().all(|r| !r.2), "DCLK/DATA0 inputs at every report");
    }
}
