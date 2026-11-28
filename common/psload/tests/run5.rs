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
    assert_eq!(kinds, [vec![K_WALK0; 8], vec![K_BSY; 2], vec![K_WALK1], vec![K_READY], vec![K_WALK1; 7]].concat());
    let w1: Vec<u8> = STEPS.iter().filter(|p| p.kind == K_WALK1).map(|p| p.j).collect();
    assert_eq!(w1, WALK1_ORDER, "DATA7 control first, DRQ (DATA3) last");
    assert_eq!(STEPS[READY_IX].kind, K_READY);
    assert_eq!((last_of(K_WALK0), last_of(K_BSY), last_of(K_READY), last_of(K_WALK1)), (7, 9, 11, 18));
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
    assert_eq!(pat_lv0(&STEPS[12]), 0xFF40, "walk1 j=6");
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

fn flags(react: &[usize]) -> [bool; NSTEPS] {
    let mut r = [false; NSTEPS];
    for &i in react {
        r[i] = true;
    }
    r
}

#[test]
fn d7_decision() {
    let all = [true; NSTEPS];
    // Nothing reacted: no decision.
    assert_eq!(d7_decide(&flags(&[]), &all), (D7_NONE, J_NONE));
    // The expected run: quiet up to the busy control, ready (0x50) reacts
    // (PACKET write), DRQ last reacts: BSY = DATA7 (0x80 quiet, 0x50 not).
    assert_eq!(d7_decide(&flags(&[READY_IX, 18]), &all), (D7_FOUND, 7));
    // Run 5d in this order: the first not-busy walk1 reacts.
    assert_eq!(d7_decide(&flags(&[12]), &all), (D7_FOUND, 7));
    // 0x80 itself reacted (bsy probe): the BIOS reacts to busy, nothing named.
    assert_eq!(d7_decide(&flags(&[8]), &all), (D7_NONE, J_NONE));
    // A swapped map: the "0x80" control reacts after bsy was quiet: the
    // reacting pattern has the candidate set -> inconsistent.
    assert_eq!(d7_decide(&flags(&[10]), &all), (D7_INCONSISTENT, J_NONE));
    // One walk0 ball reacted: that ball is D7.
    assert_eq!(d7_decide(&flags(&[3]), &all), (D7_FOUND, 3));
    assert_eq!(d7_decide(&flags(&[3, 5]), &all), (D7_INCONSISTENT, J_NONE));
    // A step not run before any reaction: none.
    let mut ran = all;
    ran[10] = false;
    assert_eq!(d7_decide(&flags(&[12]), &ran), (D7_NONE, J_NONE));
    // Ready gate: everything before it ran and was quiet.
    assert!(ready_allowed(&flags(&[]), &all));
    assert!(ready_allowed(&flags(&[12]), &all), "later steps do not matter");
    assert!(!ready_allowed(&flags(&[10]), &all));
    assert!(!ready_allowed(&flags(&[0]), &all));
    assert!(!ready_allowed(&flags(&[]), &ran));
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
    assert!(RUN5_MS < 13_000, "{RUN5_MS}");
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

/// g1gate.v's staging registers and the ARM's copy into the active words
/// (0x09, 0x0A, 0x0B, 0x1B, 0x1C), command for command (`cmd_fire` casez).
#[derive(Default, Clone, Copy)]
struct Gate {
    mode: u16,
    sel: u16,
    rest: u16,
    long: u16,
    w: u16,
    n: u16,
    pat: u16,
    msk: u16,
    act: (u16, u16),
}

impl Gate {
    fn new() -> Self {
        Gate { sel: 31, ..Default::default() }
    }
    fn cmd(&mut self, a: u8) {
        let v = (a & 15) as u16;
        match a {
            0x40..=0x4F => self.pat = self.pat & 0xF0 | v,
            0x50..=0x5F => self.pat = self.pat & 0x0F | v << 4,
            0x60..=0x6F => self.msk = self.msk & 0xF0 | v,
            0x70..=0x7F => self.msk = self.msk & 0x0F | v << 4,
            0x80..=0x9F => self.sel = (a & 31) as u16,
            0xA0..=0xA3 => self.mode = (a & 3) as u16,
            0xA4..=0xA7 => self.w = (a & 3) as u16,
            0xA8 | 0xA9 => self.rest = (a & 1) as u16,
            0xAA | 0xAB => self.long = (a & 1) as u16,
            0xC0..=0xFF => self.n = (a & 63) as u16,
            0xB0 => {
                // e_arm: a_* <= s_*; 0x1B = {a_msk, a_mode, a_w, 2'b0, a_rest, 0}; 0x1C = {a_sel, 5'b0, a_n}
                self.act = (self.msk << 8 | self.mode << 6 | self.w << 4 | self.rest << 1, self.sel << 11 | self.n);
            }
            _ => {}
        }
    }
    fn stage(&self) -> u16 {
        self.long << 12 | self.rest << 11 | self.w << 9 | self.mode << 7 | self.sel
    }
    fn patmsk(&self) -> u16 {
        self.msk << 8 | self.pat
    }
}

fn pat_cmds(p: &Pat) -> [u8; 10] {
    // pinfind_run5.rs `pstep`, in its order
    [
        c_ball(PAT_SEL), c_mode(MODE_PAT), c_w(PAT_W), c_rest(PAT_REST), c_exp(true),
        c_n(p.n), c_pat_lo(p.pat), c_pat_hi(p.pat >> 4), c_msk_lo(p.mask), c_msk_hi(p.mask >> 4),
    ]
}

#[test]
fn staging_and_active_words_through_the_whole_sequence() {
    // Run C 2026-11-28: walk0 DATA0 passed, then its restore stopped with
    // ab 18 because 0x1B read 0x0180 (the walk0 mask 0x01 still staged).
    let mut g = Gate::new();
    for p in STEPS[..1].iter() {
        for a in pat_cmds(p) {
            g.cmd(a);
        }
        g.cmd(C_ARM);
        assert_eq!(g.act, pat_act(p));
    }
    let old: Vec<u8> = restore_cmds(0)[..6].to_vec();
    let mut g_old = g;
    for &a in old.iter() {
        g_old.cmd(a);
    }
    g_old.cmd(C_ARM);
    assert_eq!(g_old.act.0, 0x0180, "the bug as seen on hardware");
    assert_ne!(g_old.act.0, restore_words(0).2);

    // Every step (after its upper-byte refresh) followed by every restore it
    // can need, then the next step.
    let mut g = Gate::new();
    for p in STEPS.iter() {
        if refresh_upper(p) {
            for &d in UPPER.iter() {
                for level in [true, false] {
                    for a in anchor_cmds(d, level) {
                        assert!(cmd_allowed5(a));
                        g.cmd(a);
                    }
                    let (s9, msk, a0, a1) = anchor_words(d, level);
                    assert_eq!((g.stage(), g.patmsk() >> 8), (s9, msk), "DATA{d} level={level}");
                    g.cmd(C_ARM);
                    assert_eq!(g.act, (a0, a1));
                    assert_eq!(g.mode, if level { 1 } else { 2 });
                    assert_eq!(g.rest, level as u16, "mode 1 drives rest = 1, mode 2 drives ~rest = 1");
                }
            }
        }
        for a in pat_cmds(p) {
            assert!(cmd_allowed5(a));
            g.cmd(a);
        }
        let (s9, sa) = pat_stage(p);
        assert_eq!((g.stage(), g.patmsk(), g.n), (s9, sa, p.n as u16));
        g.cmd(C_ARM);
        assert_eq!(g.act, pat_act(p));
        for &d in RESTORE_ORDER.iter() {
            for a in restore_cmds(d) {
                assert!(cmd_allowed5(a));
                g.cmd(a);
            }
            let (s9, msk, a0, a1) = restore_words(d);
            assert_eq!((g.stage(), g.patmsk() >> 8), (s9, msk), "DATA{d} staging");
            g.cmd(C_ARM);
            assert_eq!(g.act, (a0, a1), "DATA{d} active words after {:?}", p);
        }
    }
}

#[test]
fn upper_byte_drift() {
    // Second Run C run: bsy (0x80, 7 low) left DATA = 0xCC80.
    let p = STEPS[BSY_IX];
    let ok = Step { st_arm: ST_HELD | ST_ARMED, st: ST_HELD | ST_DONE, pulses: 4, follow: 4, faults: 0, mis: 0 };
    assert_eq!(judge5(&ok, &p, 4, 0xCC80, false), AB_NONE, "the upper byte is not judged on a multi-low step");
    assert_eq!(judge5(&ok, &p, 4, 0xCC81, false), AB_PATTERN);
    // The same drift in a 1-low walk0 step hints at a bridge.
    let w = STEPS[0];
    assert_eq!(judge5(&ok, &w, 4, 0xCCFE, false), AB_BRIDGE);
    assert_eq!(judge5(&ok, &w, 4, 0xCCFE, true), AB_NONE, "Holly wrote");
    assert_eq!(judge5(&ok, &w, 4, 0xFFFE, false), AB_NONE);
    // The refresh runs before exactly the multi-low steps.
    for (i, p) in STEPS.iter().enumerate() {
        assert_eq!(refresh_upper(p), i >= 8, "step {i}");
    }
    assert!(RUN5_MS as u64 * 3 / 2 + 1_000 <= TESTS_MS);
}

#[test]
fn rest_check_ignores_the_upper_byte() {
    // Third Run C run: 0xEEFF after the bsy step's passive window.
    assert!(at_rest5(0xEEFF, 0xFEFC));
    assert!(at_rest5(0x00FF, 0x00FC));
    assert!(!at_rest5(0xFFFE, 0xFEFC), "a lower DATA ball low");
    assert!(!at_rest5(0xFFFF, 0xFEFD), "INTRQ high");
    assert!(!at_rest5(0xFFFF, 0xFEF8), "IORDY low");
    assert!(!all_at_rest(0xEEFF, 0xFEFC), "Run B's check still sees it");
    assert_eq!(NDWELL, 6);
}
