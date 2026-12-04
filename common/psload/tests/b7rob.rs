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
