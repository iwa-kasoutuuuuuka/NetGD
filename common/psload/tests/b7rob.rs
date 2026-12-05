//! `psload::b7rob` (B7 §2.8, b7v13): the stop classes, the recovery reset's
//! GPBR4 word and its cap, the SD read recovery loop, the fault injection,
//! and the boot record's new bits (`b4::prev_stack`, `b4::prev_sd_rec`).

use psload::b4::{self, *};
use psload::b7rob::*;

const RST_POWER_ON: u32 = 0 << 8;
const RST_SOFT: u32 = RSTTYP_SOFT << 8;

/// The plan's table (§2.8): every stop code and its class.
#[test]
fn classes_match_the_plan_table() {
    let want: &[(u8, u8)] = &[
        (AB_FAULT, CL_STOP),
        (AB_MASTER, CL_STOP),
        (AB_H16, CL_STOP),
        (AB_CORE_RUN, CL_STOP),
        (AB_MODE, CL_REC),
        (AB_GUARD, CL_STOP),
        (AB_WRITE, CL_REC),
        (AB_HANG, CL_REC),
        (AB_SRST, CL_REC),
        (AB_CORE_RST, CL_REC),
        (AB_DMACK, CL_STOP),
        (AB_LEVEL, CL_REC),
        (AB_TRIP, CL_STOP),
        (AB_PKT, CL_REC),
        (AB_OUT, CL_REC),
        (AB_PIO, CL_REC),
        (AB_QUIESCE, CL_ASKED),
        (AB_AUTOQ, CL_ASKED),
    ];
    for &(ab, cl) in want {
        assert_eq!(ab_class(ab), cl, "ab {ab}");
    }
    // Every code 1..=18 is in the table; anything else (0, unknown) stops.
    let mut seen: Vec<u8> = want.iter().map(|w| w.0).collect();
    seen.sort();
    assert_eq!(seen, (1..=18).collect::<Vec<u8>>());
    for ab in [0u8, 19, 44, 0xFF] {
        assert_eq!(ab_class(ab), CL_STOP);
    }
}

#[test]
fn a_trip_is_judged_by_its_reason() {
    assert_eq!(ab_eff(AB_TRIP, AB_HANG), AB_HANG);
    assert_eq!(ab_class(ab_eff(AB_TRIP, AB_HANG)), CL_REC);
    // The panic / default handler / PS limit trip with AB_TRIP itself.
    assert_eq!(ab_class(ab_eff(AB_TRIP, AB_TRIP)), CL_STOP);
    assert_eq!(ab_class(ab_eff(AB_TRIP, 0)), CL_STOP);
    // A plain stop keeps its own code even if a trip came later.
    assert_eq!(ab_eff(AB_WRITE, AB_HANG), AB_WRITE);
}

#[test]
fn rec_mark_round_trips_and_rejects_the_rest() {
    for n in 1..=REC_MAX {
        for dir in [1u16, 12, 99, 150, 255, 256, 1000, 9999] {
            let m = rec_mark(n, dir);
            assert_eq!(m & REC_TAG_MASK, REC_TAG);
            assert_eq!(rec_of(m, RST_SOFT), Some((n, dir)), "n {n} dir {dir}");
            // Not after a power-on, an NRST, a watchdog or a backup reset.
            for rst in [RST_POWER_ON, 1 << 8, 2 << 8, 4 << 8] {
                assert_eq!(rec_of(m, rst), None);
            }
            // One flipped bit anywhere in the tag / check / count is refused
            // (or names another valid n only when both nibbles flip).
            for b in 16..32 {
                assert_eq!(rec_of(m ^ 1 << b, RST_SOFT), None, "n {n} bit {b}");
            }
            // Not one of the ASCII markers, nor a cold register.
            assert!(m != MARK_RUN && m != MARK_FAULT && m != MARK_STOP && m != 0 && m != u32::MAX);
            // The boot does not escape on it (only the button still does).
            assert_eq!(escape_at_boot(m, false), ESC_NONE);
            assert_eq!(escape_at_boot(m, true), ESC_BUTTON);
        }
    }
    // n = 0, n past the cap, folders B4 does not serve.
    assert_eq!(rec_of(rec_mark(0, 5), RST_SOFT), None);
    assert_eq!(rec_of(rec_mark(REC_MAX + 1, 5), RST_SOFT), None);
    assert_eq!(rec_of(rec_mark(1, 0), RST_SOFT), None);
    assert_eq!(rec_of(rec_mark(1, 10_000), RST_SOFT), None);
    for w in [0u32, u32::MAX, MARK_RUN, MARK_FAULT, MARK_STOP, HOST_MAGIC | 5] {
        assert_eq!(rec_of(w, RST_SOFT), None);
    }
}

#[test]
fn rec_next_only_for_class_rec_under_the_cap() {
    assert_eq!(rec_next(AB_WRITE, 0, 0, 7, 0), Some(rec_mark(1, 7)));
    assert_eq!(rec_next(AB_TRIP, AB_HANG, 1, 7, 0), Some(rec_mark(2, 7)));
    assert_eq!(rec_next(AB_PIO, 0, REC_MAX - 1, 9999, 0), Some(rec_mark(REC_MAX, 9999)));
    assert_eq!(rec_next(AB_PIO, 0, REC_MAX, 7, 0), None);
    assert_eq!(rec_next(AB_FAULT, 0, 0, 7, 0), None);
    assert_eq!(rec_next(AB_QUIESCE, 0, 0, 7, 0), None);
    assert_eq!(rec_next(AB_AUTOQ, 0, 0, 7, 0), None);
    assert_eq!(rec_next(AB_TRIP, AB_TRIP, 0, 7, 0), None);
    assert_eq!(rec_next(AB_WRITE, 0, 0, 0, 0), None);
    // Never over a resident request (it would update from the card).
    assert_eq!(rec_next(AB_WRITE, 0, 0, 7, GPBR0_REQ), None);
    assert_eq!(rec_next(AB_WRITE, 0, 0, 7, GPBR0_BUSY), None);
    assert_eq!(GPBR0_REQ, 0x4352_474E);
    // Any other GPBR0 (0, the resident's leftovers) is fine.
    assert!(rec_next(AB_WRITE, 0, 0, 7, 0x1234_5678).is_some());
}

/// A persistent class-"recover" fault: power-on, then `REC_MAX` resets,
/// then the old stop; a power-on starts the count again.
#[test]
fn the_cap_ends_a_persistent_fault_in_the_old_stop() {
    let dir = 0151u16;
    let mut gpbr4 = 0u32;
    let mut rstc = RST_POWER_ON;
    let mut resets = 0;
    for _boot in 0..10 {
        let n = rec_of(gpbr4, rstc).map_or(0, |r| r.0);
        if let Some((_, d)) = rec_of(gpbr4, rstc) {
            assert_eq!(d, dir);
        }
        // The run marks GPBR4 before it drives, then stops on AB_LEVEL.
        gpbr4 = MARK_RUN;
        assert_eq!(escape_at_boot(gpbr4, false), ESC_MARK_RUN);
        match rec_next(AB_LEVEL, 0, n, dir, 0) {
            Some(m) => {
                gpbr4 = m;
                rstc = RST_SOFT;
                resets += 1;
            }
            None => {
                gpbr4 = MARK_FAULT;
                break;
            }
        }
    }
    assert_eq!(resets, REC_MAX as u32);
    assert_eq!(gpbr4, MARK_FAULT);
    // A warm reset now escapes (as before b7v13); a power-on clears it.
    assert_eq!(escape_at_boot(gpbr4, false), ESC_MARK_FAULT);
    // A rec mark left by a backup domain that kept power over a power-on is
    // not a recovery boot.
    assert_eq!(rec_of(rec_mark(2, dir), RST_POWER_ON), None);
}

/// A card model: each load fails while `fails` > 0; a re-init answers
/// `reinit_ok`.
struct Card {
    fails: u32,
    loads: u32,
    reinits: u32,
    reinit_ok: bool,
}
impl Card {
    fn read(&mut self, rec: &mut SdRec) -> bool {
        read_with_rec::<()>(
            rec,
            |_| {
                self.loads += 1;
                if self.fails > 0 {
                    self.fails = self.fails.saturating_sub(1);
                    Ok(false)
                } else {
                    Ok(true)
                }
            },
            || {
                self.reinits += 1;
                Ok(self.reinit_ok)
            },
        )
        .unwrap()
    }
}

#[test]
fn sd_steps_retry_then_reinit_then_fail() {
    let mut r = SdRec::new();
    r.start();
    assert_eq!(r.on_fail(), SdStep::Retry);
    assert_eq!(r.on_fail(), SdStep::Retry);
    assert_eq!(r.on_fail(), SdStep::Reinit);
    assert_eq!(r.on_fail(), SdStep::Fail);
    assert_eq!((r.n_retry, r.n_reinit, r.n_lost), (2, 1, 1));
    assert_eq!(SD_LOADS_MAX, 4);
}

#[test]
fn sd_read_loop_saves_what_it_can_and_is_bounded() {
    let mut rec = SdRec::new();
    // The fast path: one load, nothing counted.
    let mut c = Card { fails: 0, loads: 0, reinits: 0, reinit_ok: true };
    assert!(c.read(&mut rec));
    assert_eq!((c.loads, c.reinits), (1, 0));
    assert_eq!(rec, SdRec::new());
    // A retry saves it.
    let mut c = Card { fails: 1, loads: 0, reinits: 0, reinit_ok: true };
    assert!(c.read(&mut rec));
    assert_eq!((c.loads, c.reinits, rec.n_saved), (2, 0, 1));
    // Only the re-init saves it.
    let mut c = Card { fails: SD_RETRIES as u32 + 1, loads: 0, reinits: 0, reinit_ok: true };
    assert!(c.read(&mut rec));
    assert_eq!((c.loads, c.reinits, rec.n_saved, rec.n_reinit_ok), (SD_LOADS_MAX, 1, 2, 1));
    // Lost: never more than SD_LOADS_MAX loads and one re-init.
    for f in [SD_LOADS_MAX, 100] {
        let mut c = Card { fails: f, loads: 0, reinits: 0, reinit_ok: false };
        assert!(!c.read(&mut rec));
        assert_eq!((c.loads, c.reinits), (SD_LOADS_MAX, 1));
    }
    assert_eq!(rec.n_lost, 2);
    assert_eq!(rec.streak, 2);
}

#[test]
fn a_dead_card_stops_costing_reinits() {
    let mut rec = SdRec::new();
    let mut dead = Card { fails: u32::MAX, loads: 0, reinits: 0, reinit_ok: false };
    for _ in 0..SD_REINIT_GIVEUP {
        assert!(!dead.read(&mut rec));
    }
    assert_eq!(dead.reinits, SD_REINIT_GIVEUP as u32);
    // From now on: the retries only.
    let before = (dead.loads, dead.reinits);
    assert!(!dead.read(&mut rec));
    assert_eq!((dead.loads - before.0, dead.reinits - before.1), (1 + SD_RETRIES as u32, 0));
    // A read that works (the card is back) restores the re-inits.
    let mut ok = Card { fails: 0, loads: 0, reinits: 0, reinit_ok: true };
    assert!(ok.read(&mut rec));
    assert_eq!(rec.streak, 0);
    let mut once = Card { fails: SD_RETRIES as u32 + 1, loads: 0, reinits: 0, reinit_ok: true };
    assert!(once.read(&mut rec));
    assert_eq!(once.reinits, 1);
}

#[test]
fn a_stop_passes_through_the_loop() {
    let mut rec = SdRec::new();
    let r = read_with_rec::<u8>(&mut rec, |i| if i == 0 { Ok(false) } else { Err(AB_TRIP) }, || Ok(true));
    assert_eq!(r, Err(AB_TRIP));
    let r = read_with_rec::<u8>(&mut rec, |_| Ok(false), || Err(AB_HANG));
    assert_eq!(r, Err(AB_HANG));
}

/// The injection's cycle through the same loop: saved by a retry, saved by
/// a re-init, lost.
#[test]
fn injection_cycle() {
    assert!(!inj_due(0, 5));
    assert!(!inj_due(4, 5));
    assert!(inj_due(5, 5) && inj_due(10, 5));
    assert!(!inj_due(5, 0));
    let mut rec = SdRec::new();
    let mut out = vec![];
    for k in 1..=16 {
        let mut c = Card { fails: inj_fails(k), loads: 0, reinits: 0, reinit_ok: true };
        out.push((c.read(&mut rec), c.reinits));
    }
    let cycle = [(true, 0), (true, 1), (true, 0), (true, 1), (true, 0), (true, 1), (true, 0), (false, 1)];
    assert_eq!(out, [cycle, cycle].concat());
    assert_eq!((rec.n_saved, rec.n_lost, rec.n_reinit), (14, 2, 8));
    assert!(inj_stop_due(40, 40, 0, false));
    assert!(!inj_stop_due(40, 40, 1, false));
    assert!(inj_stop_due(40, 40, 2, true));
    assert!(!inj_stop_due(39, 40, 0, true));
    assert!(!inj_stop_due(0, 0, 0, true));
}

#[test]
fn record_bits_for_the_stack_and_the_sd_recoveries() {
    let junk = [0u32; P_NW];
    let mut w = prev_new(&junk, RST_SOFT, rec_mark(1, 3), 0);
    prev_phase(&mut w, PH_UP, PF_TOC);
    prev_stack(&mut w, 5_512);
    // The phase byte and its flags stay; the mark never goes down.
    assert_eq!(w[P_PHASE], PH_UP | PF_TOC | 5_512 << 16);
    prev_stack(&mut w, 4_000);
    assert_eq!(w[P_PHASE] >> 16, 5_512);
    prev_phase(&mut w, PH_UP, PF_BIG_OK);
    assert_eq!(w[P_PHASE] >> 16, 5_512);
    prev_stack(&mut w, 1 << 20);
    assert_eq!(w[P_PHASE] >> 16, 0xFFFF);
    // P_SD: the mount's half kept.
    w[P_SD] = 2 | 0 << 8;
    prev_sd_rec(&mut w, 3, 7);
    assert_eq!(w[P_SD], 2 | 3 << 16 | 7 << 24);
    prev_sd_rec(&mut w, 300, 1000);
    assert_eq!(w[P_SD], 2 | 255 << 16 | 255 << 24);
    // The layout is unchanged (an older psmodel still decodes the record).
    assert_eq!(PREV_VER, 1 | 32 << 16);
    assert_eq!(b4::P_NW, 32);
    prev_end(&mut w, END_REC, 0, AB_TRIP, AB_HANG);
    assert_eq!(w[P_END] >> 24, END_REC);
    assert_eq!(FW_REC, 9);
}

#[test]
fn the_end_word_of_a_recovery() {
    let junk = [0u32; P_NW];
    let mut w = prev_new(&junk, 0, 0, 0);
    prev_end_rec(&mut w, AB_LEVEL, 0);
    assert_eq!(w[P_END], (AB_LEVEL as u32) << 8 | END_REC << 24);
    // The heartbeat's trip wrote its end first: kept, marked as recovered.
    let mut w = prev_new(&junk, 0, 0, 0);
    prev_end(&mut w, END_TRIP, 0, AB_HANG, AB_HANG);
    prev_end_rec(&mut w, AB_TRIP, AB_HANG);
    assert_eq!(w[P_END], (AB_HANG as u32) << 8 | (AB_HANG as u32) << 16 | END_REC << 24);
}

// ---- R239: the multi-block gate (`Sd18`) -------------------------------------------------------------

#[test]
fn sd18_never_touched_without_errors() {
    let mut g = Sd18::new(false);
    assert!(g.on());
    // While on, CMD17 sectors (a track's edge) do nothing.
    for i in 0..10_000 {
        assert!(!g.cmd17(true, i));
        assert!(!g.cmd17(false, i));
    }
    assert_eq!(g, Sd18::new(false));
    // NETGD_B7_SD=17: off for good, nothing brings it back.
    let mut g = Sd18::new(true);
    assert!(!g.on());
    for i in 0..10_000 {
        assert!(!g.cmd17(true, i));
    }
    assert_eq!(g.left, SD18_NEVER);
}

#[test]
fn sd18_backoff_then_off_for_good() {
    assert_eq!([1, 2, 3].map(Sd18::wait_of), [128, 512, 2048]);
    assert_eq!(Sd18::wait_of(SD18_STRIKES), SD18_NEVER);
    let mut g = Sd18::new(false);
    let mut waits = vec![];
    for strike in 1..=SD18_STRIKES {
        g.trip(100, false);
        assert!(!g.on());
        assert_eq!(g.strikes, strike);
        if g.left == SD18_NEVER {
            break;
        }
        let mut n = 0;
        while !g.cmd17(true, 100) {
            n += 1;
            assert!(n < 100_000);
        }
        waits.push(n + 1);
        assert!(g.on());
    }
    assert_eq!(waits, [128, 512, 2048]);
    assert_eq!((g.strikes, g.left, g.n_back), (SD18_STRIKES, SD18_NEVER, 3));
    for _ in 0..100_000 {
        assert!(!g.cmd17(true, 100));
    }
}

#[test]
fn sd18_cmd17_failure_restarts_the_wait() {
    let mut g = Sd18::new(false);
    g.trip(0, false);
    for _ in 0..127 {
        assert!(!g.cmd17(true, 0));
    }
    assert_eq!(g.left, 1);
    assert!(!g.cmd17(false, 0));
    assert_eq!(g.left, 128);
    assert_eq!(g.strikes, 1);
}

#[test]
fn sd18_slow_or_no_recovery_is_forever() {
    let mut g = Sd18::new(false);
    g.trip(5, true);
    assert_eq!((g.strikes, g.left), (SD18_STRIKES, SD18_NEVER));
    // A later trip (never with CMD18 off, but harmless) keeps it off.
    g.trip(1_000_000, false);
    assert_eq!(g.left, SD18_NEVER);
}

#[test]
fn sd18_long_clean_run_forgives() {
    let mut g = Sd18::new(false);
    for s in 1..SD18_STRIKES {
        g.trip(1000, false);
        assert_eq!(g.strikes, s);
        while !g.cmd17(true, 1000) {}
    }
    // Three strikes, CMD18 back at gather 1000. A 4th error right away:
    // off for good; after SD18_FORGIVE clean gathers: strike 1 again.
    let mut a = g;
    a.trip(1000 + SD18_FORGIVE - 1, false);
    assert_eq!(a.left, SD18_NEVER);
    let mut b = g;
    b.trip(1000 + SD18_FORGIVE, false);
    assert_eq!((b.strikes, b.left), (1, 128));
    // The gather counter wraps.
    let mut c = Sd18::new(false);
    c.trip(u32::MAX - 10, false);
    while !c.cmd17(true, u32::MAX - 10) {}
    c.trip(SD18_FORGIVE - 11, false);
    assert_eq!(c.strikes, 1);
}

#[test]
fn injection_cap() {
    assert!(inj_due_cap(50, 50, 0, 0) && inj_due_cap(50, 50, 99, 0));
    assert!(inj_due_cap(100, 50, 1, 2));
    assert!(!inj_due_cap(150, 50, 2, 2));
    assert!(!inj_due_cap(49, 50, 0, 2));
    assert!(!inj_due_cap(50, 0, 0, 2));
}

/// The firmware's window loop (`card::win_load` + `read_sectors` +
/// `win_load_rec`'s injection) over a card model: gathers (CMD18) fail at
/// the given gather indices or by injection; a failed gather is read again by
/// CMD17 at once. [`Sim::run`] checks every window's sectors (never stale or
/// missing ones); the counts say which path read them.
struct Sim {
    g: Sd18,
    off: bool,
    rec: bool,
    /// Gathers that worked (`SD_G_N`), CMD18 reads tried, failed.
    g_n: u32,
    g_try: u32,
    g_fail: u32,
    s17: u32,
    /// CMD18 attempts (0-based) that fail.
    bad: Box<dyn Fn(u32) -> bool>,
    nload: u32,
    ninj: u32,
    inj_every: u32,
    inj_max: u32,
    sdrec: SdRec,
    lost: u32,
}
impl Sim {
    fn new(rec: bool, bad: Box<dyn Fn(u32) -> bool>) -> Sim {
        Sim { g: Sd18::new(false), off: false, rec, g_n: 0, g_try: 0, g_fail: 0, s17: 0, bad, nload: 0, ninj: 0, inj_every: 0, inj_max: 0, sdrec: SdRec::new(), lost: 0 }
    }
    fn trip(&mut self, slow: bool) {
        self.g.trip(self.g_n, slow || !self.rec);
        self.off = true;
    }
    fn cmd17(&mut self, ok: bool) {
        if self.g.cmd17(ok, self.g_n) {
            self.off = false;
        }
    }
    /// `card::win_load`: one window of `ns` sectors at `fad` (the sectors it got
    /// appended to `out`).
    fn load_raw(&mut self, fad: u32, ns: u32, out: &mut Vec<u32>) {
        let mut have = 0;
        while have < ns {
            let f = fad + have;
            if !self.off {
                let k = (ns - have).min(8);
                let t = self.g_try;
                self.g_try += 1;
                if (self.bad)(t) {
                    self.g_fail += 1;
                    self.trip(false);
                    // CMD17 of the one sector (never stale data).
                    out.push(f);
                    self.s17 += 1;
                    have += 1;
                } else {
                    self.g_n += 1;
                    out.extend(f..f + k);
                    have += k;
                }
            } else {
                out.push(f);
                self.s17 += 1;
                self.cmd17(true);
                have += 1;
            }
        }
    }
    /// An injected failure (`card::sd18_inj`).
    fn inj_fail(&mut self) {
        if self.off {
            self.cmd17(false);
        } else {
            self.trip(false);
        }
    }
    /// `card::win_load_rec` / `win_rec`: the load, then the injection through
    /// the same recovery loop (`read_with_rec`: the retries and the re-init
    /// load for real -- CMD17 sectors counting towards CMD18 -- and are then
    /// made to fail). A lost read: the BIOS asks again (one more load).
    fn win_load(&mut self, fad: u32, ns: u32, out: &mut Vec<u32>) {
        let start = out.len();
        self.load_raw(fad, ns, out);
        self.nload += 1;
        if !inj_due_cap(self.nload, self.inj_every, self.ninj, self.inj_max) {
            return;
        }
        self.ninj += 1;
        let mut left = inj_fails(self.ninj);
        let mut rec = self.sdrec;
        let ok = read_with_rec::<()>(
            &mut rec,
            |i| {
                if i != 0 {
                    out.truncate(start);
                    self.load_raw(fad, ns, out);
                }
                if left != 0 {
                    left -= 1;
                    out.truncate(start);
                    self.inj_fail();
                    return Ok(false);
                }
                Ok(true)
            },
            || Ok(true),
        )
        .unwrap();
        self.sdrec = rec;
        if !ok {
            self.lost += 1;
            out.truncate(start);
            self.load_raw(fad, ns, out);
        }
    }
    fn run(&mut self, windows: u32) {
        let mut out = vec![];
        for w in 0..windows {
            let fad = 45_150 + w * 30;
            out.clear();
            self.win_load(fad, 30, &mut out);
            assert_eq!(out, (fad..fad + 30).collect::<Vec<_>>(), "window {w}");
        }
    }
}

#[test]
fn sim_no_error_is_all_cmd18() {
    let mut s = Sim::new(true, Box::new(|_| false));
    s.run(5000);
    assert_eq!((s.s17, s.g_fail, s.g.n_back), (0, 0, 0));
    assert_eq!(s.g, Sd18::new(false));
}

#[test]
fn sim_one_transient_error_comes_back() {
    // Before R239 (rec = false): CMD17 for the rest of the session.
    let mut old = Sim::new(false, Box::new(|t| t == 100));
    old.run(5000);
    assert!(old.off && old.s17 > 140_000, "s17 {}", old.s17);
    // R239: 128 CMD17 sectors (+ the failed gather's one), then CMD18.
    let mut s = Sim::new(true, Box::new(|t| t == 100));
    s.run(5000);
    assert!(!s.off);
    assert_eq!((s.g_fail, s.s17, s.g.n_back, s.g.strikes), (1, 129, 1, 1));
}

#[test]
fn sim_persistent_cmd18_failure_is_bounded() {
    // CMD18 broken for good (e.g. after a re-init): 4 failed gathers, then
    // CMD17 only; every sector still right.
    let mut s = Sim::new(true, Box::new(|_| true));
    s.run(5000);
    assert!(s.off);
    assert_eq!((s.g_fail, s.g.strikes, s.g.n_back), (SD18_STRIKES as u32, SD18_STRIKES, 3));
    assert_eq!(s.s17, 5000 * 30);
}

#[test]
fn sim_rare_errors_never_stay_off() {
    // One error every 5,000 gathers (> SD18_FORGIVE clean ones): each a
    // first strike, CMD18 always comes back.
    let mut s = Sim::new(true, Box::new(|t| t % 5000 == 4999));
    s.run(20_000);
    assert!(s.g_fail >= 10 && !s.off);
    assert_eq!(s.g.strikes, 1);
    assert_eq!(s.g.n_back, s.g_fail);
}

#[test]
fn sim_injection_build() {
    // NETGD_B7_SDERR_N=50, no cap: back after strikes 1 and 2; the 3rd
    // wait (2,048 clean sectors, 69 windows) never ends, an injection every
    // 50 windows (CMD17 then) starts it again.
    let mut s = Sim::new(true, Box::new(|_| false));
    s.inj_every = 50;
    s.run(2000);
    assert!(s.off);
    assert_eq!((s.g.strikes, s.g.n_back), (3, 2));
    // NETGD_B7_SDERR_N=100: the 3rd wait ends too; the 4th strike is final.
    let mut s = Sim::new(true, Box::new(|_| false));
    s.inj_every = 100;
    s.run(2000);
    assert!(s.off);
    assert_eq!((s.g.strikes, s.g.n_back, s.g.left), (SD18_STRIKES, 3, SD18_NEVER));
    // NETGD_B7_SDERR_MAX=2: two injections, then CMD18 back for the rest.
    let mut s = Sim::new(true, Box::new(|_| false));
    s.inj_every = 50;
    s.inj_max = 2;
    s.run(2000);
    assert_eq!(s.ninj, 2);
    assert!(!s.off);
    assert_eq!((s.g.strikes, s.g.n_back), (2, 2));
    // CMD17 sectors: 128 (the 1st: its retry's 30 count); the 2nd fails
    // its two retries too (2 x 30 read by CMD17, each failure restarts the
    // wait), then 512.
    assert_eq!(s.s17, 128 + 2 * 30 + 512);
    assert_eq!((s.lost, s.sdrec.n_saved, s.sdrec.n_reinit), (0, 2, 1));
    // The same build without the recovery (NETGD_B7_SD18_REC=0): CMD17 from
    // the first injection on.
    let mut o = Sim::new(false, Box::new(|_| false));
    o.inj_every = 50;
    o.inj_max = 2;
    o.run(2000);
    assert!(o.off && o.s17 > 1900 * 30);
}
