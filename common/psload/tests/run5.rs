//! `psload::run5`: the Run C steps, the whitelist delta, the words, the
//! verdicts and the D7 decision.

use psload::run4 as r4;
use psload::run5::*;

#[test]
fn whitelist_adds_exactly_mode3_and_the_used_nibbles() {
    let mut added = Vec::new();
    for a in 0u8..=255 {
        let (o, n) = (r4::cmd_allowed(a, false), cmd_allowed5(a));
        assert!(!o || n, "{a:#x}: Run B's command dropped");
        if n && !o {
            added.push(a);
        }
        if a < 0x40 || (0xB4..=0xBF).contains(&a) || [0xA0, 0xA7, 0xB2, 0x80, 0x81].contains(&a) {
            assert!(!n, "{a:#x} must never be issued by ps-run5");
        }
    }
    // pattern lo {0,1,2,4,8,0}, hi {0,1,2,4,8,5}; mask lo {0,1,2,4,8,F}, hi {0,1,2,4,8,F}
    let want: Vec<u8> = [0xA3]
        .into_iter()
        .chain([0x40, 0x41, 0x42, 0x44, 0x48])
        .chain([0x50, 0x51, 0x52, 0x54, 0x55, 0x58])
        .chain([0x60, 0x61, 0x62, 0x64, 0x68, 0x6F])
        .chain([0x70, 0x71, 0x72, 0x74, 0x78, 0x7F])
        .collect();
    let mut want = want;
    want.sort();
    assert_eq!(added, want);
    // Run B's own whitelist is unchanged: still no Phase C.
    for a in 0x40..=0x7Fu8 {
        assert!(!r4::cmd_allowed(a, false) && !r4::cmd_allowed(a, true));
    }
    assert!(!r4::cmd_allowed(0xA3, false));
}

#[test]
fn steps_and_lows() {
    assert_eq!(NSTEPS, 19);
    let kinds: Vec<u8> = STEPS.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [vec![K_WALK0; 8], vec![K_BSY; 2], vec![K_WALK1; 8], vec![K_READY]].concat());
    for p in STEPS.iter() {
        let l = lows(p);
        assert!((1..=MAX_LOWS).contains(&l));
        match p.kind {
            K_WALK0 => assert_eq!(l, 1),
            K_BSY | K_WALK1 => assert_eq!(l, 7),
            _ => assert_eq!(l, 6),
        }
    }
    assert_eq!(STEPS[READY_IX].pat, 0x50);
    assert_eq!(STEPS[BSY_IX].pat, 0x80);
    let reads: u32 = STEPS.iter().map(|p| p.n as u32 + 1).sum();
    assert_eq!(reads, 8 * 4 + 1 + 4 + 8 * 2 + 1, "54 windows in all");
}

#[test]
fn words() {
    let p = STEPS[BSY_IX];
    let (s9, sa) = pat_stage(&p);
    assert_eq!(s9, 1 << 12 | 1 << 11 | 3 << 7 | 3, "long, rest 1, W 0, mode 3, ball 3");
    assert_eq!(sa, 0xFF80);
    let (a0, a1) = pat_act(&p);
    assert_eq!(a0, 0xFF00 | 3 << 6 | 1 << 1);
    assert_eq!(a1, 3 << 11 | 3);
    assert_eq!(pat_lv0(&p), 0xFF80);
    assert_eq!(pat_lv0(&STEPS[2]), 0xFFFB, "walk0 j=2: only DATA2 low");
    assert_eq!(pat_lv0(&STEPS[10 + 6]), 0xFF40, "walk1 j=6");
    assert_eq!(pat_lv0(&STEPS[READY_IX]), 0xFF50);
    assert_eq!(cap_n(0x8000 | 3 << 10), 3);
    assert_eq!(data_entry(7).name, "DATA7");
    assert_eq!(RESTORE_ORDER[0], D7_HYP);
}

fn good(n: u8) -> Step {
    Step { st_arm: ST_HELD | ST_ARMED, st: ST_HELD | ST_DONE, pulses: n as u16 + 1, follow: n as u16 + 1, faults: 0, mis: 0 }
}

#[test]
fn judge5_order() {
    let p = STEPS[BSY_IX];
    let lv = pat_lv0(&p);
    assert_eq!(judge5(&good(3), &p, 4, lv, false), AB_NONE);
    assert_eq!(judge5(&good(3), &p, 5, lv, false), AB_NONE, "one extra read at an edge");
    assert_eq!(judge5(&good(3), &p, 6, lv, false), AB_WINDOW, "two extra: merged windows");
    assert_eq!(judge5(&good(3), &p, 3, lv, false), AB_WINDOW, "a window without a read");
    assert_eq!(judge5(&good(3), &p, 4, 0xFF81, false), AB_PATTERN);
    assert_eq!(judge5(&good(3), &p, 4, 0xFF81, true), AB_NONE, "the Dreamcast wrote: levels are Holly's");
    assert_eq!(judge5(&Step { follow: 3, ..good(3) }, &p, 4, lv, false), AB_FOLLOW);
    assert_eq!(judge5(&Step { pulses: 3, follow: 3, ..good(3) }, &p, 3, lv, false), AB_COUNT);
    assert_eq!(judge5(&Step { faults: 1 << 10, ..good(3) }, &p, 4, lv, false), AB_FAULT);
    assert_eq!(judge5(&Step { st: ST_HELD | ST_EXPIRED, ..good(3) }, &p, 4, lv, false), AB_EXPIRED);
    assert_eq!(poll_verdict5(3, 3, 0, 5), None, "window open + one edge read");
    assert_eq!(poll_verdict5(3, 3, 0, 6), Some(AB_WINDOW));
    assert_eq!(poll_verdict5(3, 2, 0, 3), Some(AB_FOLLOW));
}

#[test]
fn d7_decision() {
    let f = [false; 8];
    let one = |j: usize| {
        let mut a = [false; 8];
        a[j] = true;
        a
    };
    let all_but = |j: usize| {
        let mut a = [true; 8];
        a[j] = false;
        a
    };
    // Nothing reacted anywhere: no decision, no ready step.
    assert_eq!(d7_decide(&f, false, &f), (D7_NONE, J_NONE));
    // walk0 names DATA7 (0x7F made the BIOS move), walk1 DATA7 = 0x80 quiet like bsy.
    assert_eq!(d7_decide(&one(7), false, &f), (D7_FOUND, 7));
    // walk0 quiet (as Run B), but every walk1 pattern except DATA7's (0x80) reacted.
    assert_eq!(d7_decide(&f, false, &all_but(7)), (D7_FOUND, 7));
    // Only DRDY (walk1 DATA6) reacted: B has 7 members -> no decision.
    assert_eq!(d7_decide(&f, false, &one(6)), (D7_NONE, J_NONE));
    // The map is swapped: DATA3 is the real D7.
    assert_eq!(d7_decide(&one(3), false, &all_but(3)), (D7_FOUND, 3));
    assert!(!ready_allowed(D7_FOUND, 3));
    assert!(ready_allowed(D7_FOUND, 7));
    // Two walk0 balls reacted / walk0 and walk1 disagree.
    assert_eq!(d7_decide(&{ let mut a = one(1); a[2] = true; a }, false, &f), (D7_INCONSISTENT, J_NONE));
    assert_eq!(d7_decide(&one(7), false, &one(7)), (D7_INCONSISTENT, J_NONE));
    // bsy itself reacted (busy -> a reset / SRST write): the D7 ball's walk1 reacts the same way.
    assert_eq!(d7_decide(&f, true, &one(7)), (D7_FOUND, 7));
    assert!(!ready_allowed(D7_NONE, 7) && !ready_allowed(D7_INCONSISTENT, 7));
}

#[test]
fn reaction() {
    let a = [10, 0, 0, 0, 0, 0, 0, 0, 0xFFFF, 0xFEFC];
    let mut b = a;
    b[SN_ALT] = 30;
    assert!(!reacted(&a, &b), "more AltStatus reads alone is the poll");
    b[SN_WR] = 1;
    assert!(reacted(&a, &b));
    let mut c = a;
    c[SN_RDO] = 2;
    assert!(reacted(&a, &c));
}

#[test]
fn budget() {
    assert!(RUN5_MS < 10_000, "{RUN5_MS}");
    assert!(RUN5_MS as u64 * 3 / 2 + 1_000 <= TESTS_MS);
    assert_eq!(step_limit_ms(7), 2 * 11 * 17);
}

#[test]
fn walk0_write_blocks_the_multi_low_steps() {
    for (i, p) in STEPS.iter().enumerate() {
        assert!(!walk0_unproven(p, false));
        assert_eq!(walk0_unproven(p, true), i < 8, "step {i}");
    }
    assert_eq!(ALT_SLACK, 1);
    assert!(STEPS[..8].iter().all(|p| lows(p) == 1) && STEPS[8..].iter().all(|p| lows(p) >= 6));
}
