//! `psload::run4`: the image, the pre-H16 words, the command whitelist, the
//! walk table and the step verdict.

use psload::run4::*;

#[test]
fn the_image() {
    assert_eq!(V55G.len, 86_999);
    assert_eq!(V55G.hdr_bits, V55G.len as u32 * 8 - 4);
    assert_eq!(V55G.done_clk, V55G.hdr_bits - 17);
    assert!(done_ok(V55G.done_clk + DONE_TOL) && !done_ok(V55G.done_clk + DONE_TOL + 1));
}

#[test]
fn pre_words() {
    assert_eq!(pre_model(0x00), Some(0x5C55));
    assert_eq!(pre_model(0x33), Some(8));
    assert_eq!(pre_model(0x2A), Some(0xA52A));
    assert_eq!(pre_model(0x80), Some(0));
    assert_eq!(pre_model(0x12), None, "a counter is not fixed");
}

#[test]
fn commands_never_phase_c_core_or_groups() {
    for on in [false, true] {
        for a in 0u8..=255 {
            let ok = cmd_allowed(a, on);
            if (0x40..=0x7F).contains(&a)
                || [0xA0, 0xA3, 0xA7, 0xB2].contains(&a)
                || (0xB4..=0xBF).contains(&a)
                || (0x98..=0x9F).contains(&a)
            {
                assert!(!ok, "{a:#x} must never be issued");
            }
            if a < 0x40 {
                assert!(!ok, "{a:#x} is not a command");
            }
        }
    }
    // INTRQ / DMARQ staging only with ps-run4-source.
    assert!(!cmd_allowed(0x80, false) && !cmd_allowed(0x81, false));
    assert!(cmd_allowed(0x80, true) && cmd_allowed(0x81, true) && cmd_allowed(0x82, false));
    // Every command one walk step issues is allowed.
    for e in WALK.iter() {
        for k in 0..NSTEP {
            let (m, w, n) = step_of(e, k);
            for a in [c_ball(e.b), c_mode(m), c_w(w), c_rest(e.rest), c_exp(e.long), c_n(n), C_ARM, C_STOP] {
                assert!(cmd_allowed(a, true), "{} step {k}: {a:#x}", e.name);
                assert_eq!(cmd_allowed(a, false), !(e.source && a == c_ball(e.b)), "{} step {k}: {a:#x}", e.name);
            }
            assert!(m == MODE_LEVEL || m == MODE_OPP);
        }
    }
}

#[test]
fn walk_order_and_levels() {
    let groups: Vec<u8> = WALK.iter().map(|e| e.group).collect();
    let mut order = groups.clone();
    order.dedup();
    assert_eq!(order, vec![3, 4, 5, 6, 1, 2], "sinking groups first, DMARQ last");
    assert_eq!(WALK.iter().filter(|e| e.source).count(), 2);
    assert!((0..NBALL).filter(|&i| walked(i, false)).all(|i| !WALK[i].source));
    assert_eq!((0..NBALL).filter(|&i| walked(i, false)).count(), 22);
    assert_eq!((0..NBALL).filter(|&i| walked(i, true)).count(), 24);
    for e in WALK.iter() {
        assert_eq!(step_of(e, STEP_PROBE).1, W_0US25, "probe at 0.25 us");
        assert_eq!(step_of(e, STEP_OPP).2, 15, "16 full pulses");
    }
    // Live words: all at rest.
    assert!(all_at_rest(0xFFFF, 0x00FC));
    assert!(all_at_rest(0xFFFF, 0xFFFC), "bus bits are not ball bits");
    assert!(!all_at_rest(0xFF7F, 0x00FC));
    assert!(!all_at_rest(0xFFFF, 0x00FD), "INTRQ high");
    assert!(ball_level(0, 1 << 2, 2), "IORDY is vector bit 18");
    assert!(ball_level(1 << 15, 0, 18), "DATA15 is bit 15");
    assert!(ball_level(0, 1 << 7, 23), "EMPH is bit 23");
}

#[test]
fn stage_and_active_words() {
    // tb-style: ball 2, mode 2, W 1, rest 1, long 0 -> 0x0B02 | 1 << 7 ...
    assert_eq!(stage_word(2, 2, 1, true, false), (1 << 11) | (1 << 9) | (2 << 7) | 2);
    assert_eq!(stage_word(10, 1, 2, true, true), (1 << 12) | (1 << 11) | (2 << 9) | (1 << 7) | 10);
    assert_eq!(act_words(10, 2, 2, true, 15), ((2 << 6) | (2 << 4) | 2, (10 << 11) | 15));
}

#[test]
fn budget() {
    assert!(WALK_MS > 10_000 && WALK_MS < 20_000, "{WALK_MS}");
    assert!(HOLD_HARD_MS as u64 > TESTS_MS);
    assert!(BUDGET_MS < LOAD_LIMIT_MS as u64);
}

fn good(n: u8) -> Step {
    Step {
        st_arm: ST_HELD | ST_ARMED,
        st: ST_HELD | ST_DONE,
        pulses: n as u16 + 1,
        follow: n as u16 + 1,
        faults: 0,
        mis: 0,
    }
}

#[test]
fn judge_each_failure() {
    assert_eq!(judge(&good(15), 15), AB_NONE);
    assert_eq!(judge(&Step { faults: 1 << 3, ..good(15) }, 15), AB_FAULT);
    assert_eq!(judge(&Step { st: ST_HELD | ST_DONE | ST_FAULT, ..good(15) }, 15), AB_FAULT);
    assert_eq!(judge(&Step { st_arm: ST_HELD | (5 << 12), ..good(15) }, 15), AB_REFUSED);
    assert_eq!(judge(&Step { st_arm: ST_HELD, ..good(15) }, 15), AB_REFUSED);
    assert_eq!(judge(&Step { st: (ST_HELD & !ST_RSTN) | ST_DONE, ..good(15) }, 15), AB_RST);
    assert_eq!(judge(&Step { st: ST_HELD | ST_DONE | ST_RST_FELL, ..good(15) }, 15), AB_RST);
    assert_eq!(judge(&Step { st: (ST_HELD & !ST_MASTER) | ST_DONE, ..good(15) }, 15), AB_STATUS);
    assert_eq!(judge(&Step { st: ST_HELD | ST_DONE | ST_CORE_RUN, ..good(15) }, 15), AB_STATUS);
    assert_eq!(judge(&Step { st: ST_HELD | ST_EXPIRED, ..good(15) }, 15), AB_EXPIRED);
    assert_eq!(judge(&Step { st: ST_HELD | ST_ARMED, ..good(15) }, 15), AB_EXPIRED);
    assert_eq!(judge(&Step { pulses: 15, follow: 15, ..good(15) }, 15), AB_COUNT);
    assert_eq!(judge(&Step { follow: 15, ..good(15) }, 15), AB_FOLLOW);
    assert_eq!(judge(&Step { mis: 1, ..good(15) }, 15), AB_MISMATCH);
    // A short step that finished before the status read after the ARM.
    assert_eq!(judge(&Step { st_arm: ST_HELD | ST_DONE, ..good(1) }, 1), AB_NONE);
}

#[test]
fn poll_verdict_per_pulse() {
    assert_eq!(poll_verdict(0, 0, 0), None);
    assert_eq!(poll_verdict(3, 3, 0), None);
    assert_eq!(poll_verdict(3, 4, 0), None, "a pulse ended between the two reads");
    assert_eq!(poll_verdict(4, 3, 0), Some(AB_FOLLOW));
    assert_eq!(poll_verdict(1, 1, 1), Some(AB_MISMATCH));
    assert_eq!(poll_verdict(2, 1, 1), Some(AB_FOLLOW), "follow first");
}

#[test]
fn health_words() {
    assert_eq!(health(ST_HELD), None);
    assert_eq!(health(ST_HELD | ST_ARMED | ST_DRIVING), None);
    assert_eq!(health(ST_IDLE), Some(AB_STATUS));
    assert_eq!(health(ST_HELD | ST_MDROP), Some(AB_STATUS));
    assert_eq!(health(ST_HELD & !ST_ALIVE), Some(AB_STATUS));
    assert_eq!(health(ST_HELD & !ST_WRAP), Some(AB_STATUS));
}

#[test]
fn restore_step() {
    for e in WALK.iter() {
        let r = restore_of(e);
        assert_eq!(r.rest, !e.rest);
        assert_eq!((r.b, r.w, r.long, r.group), (e.b, e.w, e.long, e.group));
        let (m, w, n) = step_of(&r, STEP_RESTORE);
        assert_eq!((m, w, n), (MODE_OPP, W_PROBE, 0), "one shortest pulse / one read");
        // Mode 2 drives ~rest of the staging = the ball's real rest level.
        assert_eq!(!r.rest, e.rest);
        for a in [c_ball(r.b), c_mode(m), c_w(w), c_rest(r.rest), c_exp(r.long), c_n(n), C_ARM, C_STOP] {
            assert!(cmd_allowed(a, true), "{} restore: {a:#x}", e.name);
            assert_eq!(cmd_allowed(a, false), !(e.source && a == c_ball(e.b)), "{} restore: {a:#x}", e.name);
        }
        // The staging / active words of the restore: rest bit inverted.
        assert_eq!(stage_word(r.b, m, w, r.rest, r.long) & (1 << 11) != 0, !e.rest);
        assert_eq!(act_words(r.b, m, w, r.rest, n).0 & 2 != 0, !e.rest);
    }
    // Run B 2026-11-28: DATA0 low after the probe (0xFFFE / 0xFEFC).
    let d0 = &WALK[1];
    assert_eq!(d0.name, "DATA0");
    assert!(needs_restore(0xFFFE, 0xFEFC, d0));
    assert!(!needs_restore(0xFFFF, 0xFEFC, d0));
    assert!(!needs_restore(0xFFFE, 0xFEFC, &WALK[2]), "only the walked ball's own bit");
    assert!(needs_restore(0xFFFF, 0xFEF8, &WALK[0]), "IORDY low");
    assert_eq!(judge(&good(0), 0), AB_NONE);
    assert_eq!(RS_NEEDED << 1 & RS_PASSED, 0);
    assert_eq!((RS_PASSED << 1) >> 4, 2);
}

#[test]
fn run_d_srconly() {
    // Run D walks IORDY, INTRQ, DMARQ only (WALK order), never a DATA ball.
    let w: Vec<&str> = (0..NBALL).filter(|&i| walked_in(i, true, true)).map(|i| WALK[i].name).collect();
    assert_eq!(w, ["IORDY", "INTRQ", "DMARQ"]);
    for i in 0..NBALL {
        assert_eq!(walked_in(i, true, false), walked(i, true));
        assert_eq!(walked_in(i, false, false), walked(i, false));
    }
    // The first Run D stop: DATA10 drifted low (0xFBFF): not judged with
    // srconly; DATA[7:0] and the non-DATA balls still are.
    assert!(!rest_ok(0xFBFF, 0xFEFC, false));
    assert!(rest_ok(0xFBFF, 0xFEFC, true));
    assert!(rest_ok(0x00FF, 0xFEFC, true));
    assert!(!rest_ok(0xFFFE, 0xFEFC, true), "DATA0 judged");
    assert!(!rest_ok(0xFFFF, 0xFEFD, true), "INTRQ high judged");
    assert!(!rest_ok(0xFFFF, 0xFEF8, true), "IORDY low judged");
    assert!(!rest_ok(0xFFFF, 0xFE7C, true), "audio judged");
    assert!(rest_ok(0xFFFF, 0x00FC, true) && rest_ok(0xFFFF, 0x00FC, false), "bus bits not judged");
}
