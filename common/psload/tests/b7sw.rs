//! `psload::b7sw` (b7v3): the button's disc-change window against
//! `discimg::atapi`'s model of stock GDEMU 6.0 (phases, ASCs, SECNR, the
//! not-ready table, which commands run the clock), the sense sequence a
//! polling host sees, and the button's short / long press.

use discimg::atapi as m;
use psload::b7sw::*;

fn pkt(op: u8) -> [u8; 12] {
    let mut c = [0u8; 12];
    c[0] = op;
    c
}

#[test]
fn constants_match_the_model() {
    assert_eq!((OPEN_MS, DETECT_MS), (m::SWAP_OPEN_MS, m::SWAP_DETECT_MS));
    assert_eq!(DRIVE_OPEN, m::DRIVE_OPEN);
    assert_eq!(DRIVE_NODISC, m::DRIVE_NODISC);
    assert_eq!(ASC_NO_MEDIUM, m::ASC_NO_MEDIUM);
    assert_eq!(ASC_BECOMING_READY, m::ASC_BECOMING_READY);
    assert_eq!(ASC_CHANGED, m::ASC_MEDIUM_CHANGED);
    assert_eq!(SENSE_UA, m::SENSE_UNIT_ATTENTION);
    assert_eq!(SENSE_NOT_READY, m::SENSE_NOT_READY);
}

#[test]
fn phases_asc_and_secnr_match_the_model() {
    for &(o, d) in &[(500u32, 250u32), (150, 150), (600, 300), (0, 250)] {
        for el in 0..1200u32 {
            let want = m::swap_phase(el, o, d);
            let got = phase_at(el, o, d);
            let wp = match want {
                m::SwapPhase::Open => Phase::Open,
                m::SwapPhase::Detect => Phase::Detect,
                m::SwapPhase::Done => Phase::Done,
            };
            assert_eq!(got, wp, "el {el} o {o} d {d}");
            assert_eq!(not_ready_asc(got), m::not_ready_asc(want));
            for &medium in &[true, false] {
                for &fmt in &[0x80u8, 0x20, 0x10] {
                    let s = m::swap_secnr(want, medium, fmt);
                    match got {
                        Phase::Done => assert_eq!(done_secnr(medium, fmt), s),
                        _ => {
                            let mut sw = Sw::new(o, d);
                            sw.start(1000, medium);
                            assert_eq!(sw.secnr_lo(1000 + el), Some(s), "el {el}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn not_ready_table_and_clock_match_the_model() {
    for op in 0..=255u8 {
        assert_eq!(advances(op), m::advances_swap_window(op), "op {op:02x}");
        for b2 in [0u8, 1, 2, 0xFF] {
            let mut c = pkt(op);
            c[2] = b2;
            let want = match m::not_ready_answer(&c) {
                m::NotReadyAnswer::Serve => Nr::Serve,
                m::NotReadyAnswer::NotReady => Nr::NotReady,
                m::NotReadyAnswer::IllegalRequest => Nr::Illegal,
            };
            assert_eq!(not_ready_answer(&c), want, "op {op:02x} b2 {b2}");
        }
    }
}

/// A host polling TEST UNIT READY every `gap` ms from `t0`: the sense of
/// each answer (0 = GOOD) and its time.
fn poll_tur(sw: &mut Sw, t0: u32, gap: u32, until: u32) -> Vec<(u32, u32)> {
    let mut v = Vec::new();
    let mut t = t0;
    while t < until {
        sw.tick(t);
        v.push((t - t0, sw.gate(t, PACKET, &pkt(0x00)).code()));
        t += gap;
    }
    v
}

#[test]
fn tur_sequence_after_a_switch() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(10_000, true);
    let v = poll_tur(&mut sw, 10_000, 10, 11_200);
    let mut ua = 0;
    for &(el, c) in &v {
        let want = match m::swap_phase(el, OPEN_MS, DETECT_MS) {
            m::SwapPhase::Open => 0x02_3A_00,
            m::SwapPhase::Detect => 0x02_04_01,
            m::SwapPhase::Done => {
                if ua == 0 {
                    ua += 1;
                    0x06_28_00
                } else {
                    0
                }
            }
        };
        assert_eq!(c, want, "el {el}");
    }
    assert_eq!(ua, 1);
    // The UA came at 750 ms, READY at the next TUR.
    assert_eq!(v.iter().find(|x| x.1 == 0x06_28_00).unwrap().0, 750);
    assert_eq!(v.iter().find(|x| x.1 == 0).unwrap().0, 760);
}

#[test]
fn empty_folder_has_no_ua() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(0, false);
    let v = poll_tur(&mut sw, 0, 50, 2000);
    assert!(v.iter().all(|x| x.1 != 0x06_28_00));
    // After the window the planner (D7) answers no medium: the gate serves.
    assert_eq!(v.last().unwrap().1, 0);
    assert!(!sw.on && !sw.ua);
}

#[test]
fn sense_readers_do_not_close_the_window_or_take_the_ua() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(0, true);
    // REQ_ERROR / REQUEST SENSE well past the end: served, window still on.
    assert_eq!(sw.gate(900, PACKET, &pkt(0x13)), Gate::Serve);
    assert_eq!(sw.gate(901, PACKET, &pkt(0x03)), Gate::Serve);
    assert!(sw.on);
    // 0x52 runs the clock (closes it) but does not take the UA.
    assert_eq!(sw.gate(902, PACKET, &pkt(0x52)), Gate::Serve);
    assert!(!sw.on && sw.ua);
    assert_eq!(sw.gate(903, PACKET, &pkt(0x13)), Gate::Serve);
    assert_eq!(sw.gate(904, PACKET, &pkt(0x11)), Gate::Check(6, 0x28, 0));
    assert_eq!(sw.gate(905, PACKET, &pkt(0x00)), Gate::Serve);
}

#[test]
fn window_answers_by_command() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(0, true);
    assert_eq!(sw.gate(10, PACKET, &pkt(0x11)), Gate::Serve, "REQ_MODE served");
    assert_eq!(sw.gate(10, PACKET, &pkt(0x10)), Gate::Check(2, 0x3A, 0));
    assert_eq!(sw.gate(10, PACKET, &pkt(0x30)), Gate::Check(2, 0x3A, 0));
    let mut c = pkt(0x15);
    c[2] = 1;
    assert_eq!(sw.gate(10, PACKET, &c), Gate::Check(5, 0x24, 0));
    assert_eq!(sw.gate(600, PACKET, &pkt(0x14)), Gate::Check(2, 0x04, 1));
    // ATA commands are the planner's.
    assert_eq!(sw.gate(600, 0x00, &pkt(0)), Gate::Serve);
    assert_eq!(sw.gate(600, 0xEF, &pkt(0)), Gate::Serve);
}

#[test]
fn ticks_report_each_phase_once() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(100, true);
    let mut seen = Vec::new();
    for t in 100..1000 {
        if let Some(p) = sw.tick(t) {
            seen.push((t - 100, p));
        }
    }
    assert_eq!(seen, vec![(500, Phase::Detect), (750, Phase::Done)]);
    assert!(sw.ua && !sw.on);
}

#[test]
fn device_reset_in_a_window_redetects() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    // Outside a window: nothing (the boot's DEVICE RESET is as before).
    assert!(!sw.device_reset(5));
    assert!(!sw.on);
    sw.start(0, true);
    assert!(sw.device_reset(100));
    let (o, d) = m::device_reset_window(DETECT_MS);
    assert_eq!(sw.lens(), (o, d));
    assert_eq!(sw.secnr_lo(100), Some(0x00), "never 0x06");
    assert_eq!(sw.gate(200, PACKET, &pkt(0)), Gate::Check(2, 0x04, 1));
    assert_eq!(sw.gate(100 + d, PACKET, &pkt(0)), Gate::Check(6, 0x28, 0));
    assert_eq!(sw.gate(101 + d, PACKET, &pkt(0)), Gate::Serve);
    // With the UA still owed: a re-detect too.
    sw.start(0, true);
    sw.tick(800);
    assert!(sw.ua);
    assert!(sw.device_reset(900));
    assert!(sw.on && !sw.ua);
}

#[test]
fn cancel_and_clear() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(0, true);
    assert!(sw.cancel());
    assert!(!sw.on && sw.ua);
    sw.start(0, false);
    assert!(sw.cancel());
    assert!(!sw.ua);
    sw.start(0, true);
    sw.clear();
    assert!(!sw.on && !sw.ua);
    assert_eq!(sw.gate(10, PACKET, &pkt(0)), Gate::Serve);
}

#[test]
fn restart_inside_a_window() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    sw.start(0, true);
    sw.start(600, true);
    assert_eq!(sw.secnr_lo(700), Some(0x06));
    assert_eq!(sw.gate(1349, PACKET, &pkt(0)), Gate::Check(2, 0x04, 1));
    assert_eq!(sw.gate(1350, PACKET, &pkt(0)), Gate::Check(6, 0x28, 0));
}

/// The pad held pressed (`idle_high` = true: pressed is low) from `a` to `b`
/// ms, looked at every ms from 0 to `end`: the events and their times.
fn press(a: u32, b: u32, end: u32) -> Vec<(u32, Ev)> {
    let mut p = Press::new(true);
    let mut v = Vec::new();
    for t in 0..end {
        let high = !(t >= a && t < b);
        let e = p.poll(t, high);
        if e != Ev::None {
            v.push((t, e));
        }
    }
    v
}

#[test]
fn short_press_is_one_switch_on_release() {
    let v = press(1000, 1300, 3000);
    assert_eq!(v.len(), 1);
    let (t, e) = v[0];
    assert!(t >= 1300 && t < 1400, "{t}");
    match e {
        Ev::Short(ms) => assert!((290..=310).contains(&ms), "{ms}"),
        _ => panic!("{e:?}"),
    }
}

#[test]
fn long_press_is_one_quiesce_while_held() {
    let v = press(1000, 6000, 8000);
    assert_eq!(v.len(), 1, "{v:?}");
    let (t, e) = v[0];
    assert!(t >= 1000 + LONG_MS && t < 1000 + LONG_MS + 20, "{t}");
    assert!(matches!(e, Ev::Long(ms) if ms >= LONG_MS));
}

#[test]
fn bounce_is_nothing() {
    assert!(press(1000, 1030, 2000).is_empty());
    // A long press that ended just short of 3 s is a switch.
    let v = press(1000, 1000 + LONG_MS - 100, 6000);
    assert!(matches!(v.as_slice(), [(_, Ev::Short(_))]), "{v:?}");
}

#[test]
fn idle_low_board() {
    let mut p = Press::new(false);
    let mut v = Vec::new();
    for t in 0..2000u32 {
        let high = t >= 500 && t < 700;
        let e = p.poll(t, high);
        if e != Ev::None {
            v.push(e);
        }
    }
    assert!(matches!(v.as_slice(), [Ev::Short(_)]));
}

#[test]
fn fr_btn_word() {
    assert_eq!(fr_btn_sw(0, 0, false), 0);
    let w = fr_btn_sw(3, 17, true);
    assert_eq!(w >> 10 & 0x3F, 3);
    assert_eq!(w >> 16 & 0x7F, 17);
    assert_eq!(w >> 23 & 1, 1);
    assert_eq!(fr_btn_sw(500, 0, false) >> 10 & 0x3F, 63);
    assert_eq!(fr_btn_sw(63, 0x7F, true) & 0x3FF, 0, "b4v4's bits untouched");
}

#[test]
fn held_secnr_follows_the_ticks() {
    let mut sw = Sw::new(OPEN_MS, DETECT_MS);
    assert_eq!(sw.secnr_held(), None);
    sw.start(0, true);
    assert_eq!(sw.secnr_held(), Some(0x06));
    // Past the open phase but no tick yet: still the byte written.
    assert_eq!(sw.secnr_held(), Some(0x06));
    assert_eq!(sw.secnr_lo(600), Some(0x00));
    assert_eq!(sw.tick(600), Some(Phase::Detect));
    assert_eq!(sw.secnr_held(), Some(0x00));
    assert_eq!(sw.tick(760), Some(Phase::Done));
    assert_eq!(sw.secnr_held(), None);
    sw.start(0, true);
    assert!(sw.device_reset(10));
    assert_eq!(sw.secnr_held(), Some(0x00));
}

/// R211 T6 (HW 12-04): the button held through a resident update and kept
/// down after the service starts is neither a quiesce nor a switch; the
/// next press after its release counts as usual.
#[test]
fn held_through_update_is_not_a_press() {
    use psload::b4::{still_held, BTN_GAP_MS};
    assert!(still_held(true, true));
    assert!(!still_held(true, false) && !still_held(false, true));
    let mut p = Press::new_held(true);
    let mut t = 0u32;
    // still held (low) for 6 s: no long press
    for _ in 0..(6_000 / BTN_GAP_MS) {
        t += BTN_GAP_MS;
        assert_eq!(p.poll(t, false), Ev::None);
    }
    // released: no switch
    for _ in 0..20 {
        t += BTN_GAP_MS;
        assert_eq!(p.poll(t, true), Ev::None);
    }
    // a new short press: the switch on release
    let mut evs = Vec::new();
    for _ in 0..30 {
        t += BTN_GAP_MS;
        evs.push(p.poll(t, false));
    }
    for _ in 0..20 {
        t += BTN_GAP_MS;
        evs.push(p.poll(t, true));
    }
    assert!(evs.iter().any(|e| matches!(e, Ev::Short(_))));
    assert!(!evs.iter().any(|e| matches!(e, Ev::Long(_))));
    // a new long press: the quiesce
    let mut long = false;
    for _ in 0..(4_000 / BTN_GAP_MS) {
        t += BTN_GAP_MS;
        long |= matches!(p.poll(t, false), Ev::Long(_));
    }
    assert!(long);
}

/// The same for the non-switch tracker (`b4::Btn`, A-1's quiesce).
#[test]
fn btn_new_held_waits_for_the_release() {
    use psload::b4::{Btn, BTN_GAP_MS, BTN_SAMPLES};
    let mut b = Btn::new_held(0);
    assert!(b.idle_high);
    let mut t = 0u32;
    for _ in 0..100 {
        t += BTN_GAP_MS;
        assert!(!b.poll(t, false));
    }
    // the release: BTN_SAMPLES idle looks in a row
    for _ in 0..BTN_SAMPLES {
        t += BTN_GAP_MS;
        assert!(!b.poll(t, true));
    }
    assert!(!b.wait_up);
    let mut pressed = false;
    for _ in 0..10 {
        t += BTN_GAP_MS;
        pressed |= b.poll(t, false);
    }
    assert!(pressed);
}

/// Sonnet nit (T6 review): a bounce of the held button (fewer than
/// `BTN_SAMPLES` idle looks) is not its release, so the rest of the hold is
/// not a press.
#[test]
fn btn_new_held_ignores_a_bounce() {
    use psload::b4::{Btn, BTN_GAP_MS, BTN_SAMPLES};
    let mut b = Btn::new_held(0);
    let mut t = 0u32;
    for bounce in 1..BTN_SAMPLES {
        for _ in 0..bounce {
            t += BTN_GAP_MS;
            assert!(!b.poll(t, true));
        }
        for _ in 0..(3 * BTN_SAMPLES) {
            t += BTN_GAP_MS;
            assert!(!b.poll(t, false), "bounce of {bounce} idle looks taken as a release");
        }
        assert!(b.wait_up);
    }
    // idle looks interrupted by the held level start again from zero
    for _ in 0..(BTN_SAMPLES - 1) {
        t += BTN_GAP_MS;
        b.poll(t, true);
    }
    t += BTN_GAP_MS;
    b.poll(t, false);
    for _ in 0..(BTN_SAMPLES - 1) {
        t += BTN_GAP_MS;
        b.poll(t, true);
    }
    assert!(b.wait_up);
    t += BTN_GAP_MS;
    b.poll(t, true);
    assert!(!b.wait_up && b.run == 0);
}
