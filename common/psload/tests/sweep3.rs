//! `psload::sweep3`: the edits, the table, the result codes and the gate.
//!
//! The golden file `tools/pinfind/tests/sweep3_golden.txt` holds the CRC-32
//! of every attempt built from two synthetic 1024-byte sources; the Python
//! model (`tools/pinfind/psmodel.py`) is checked against the same file, so
//! the two implementations of the table agree. Regenerate (only after a
//! deliberate change of the table or an edit):
//!
//! ```text
//! PSLOAD_WRITE_GOLDEN=1 cargo test --test sweep3
//! ```

use psload::guarded::GuardedError;
use psload::sweep3::*;
use psload::{LoadStats, PsError};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/pinfind/tests/sweep3_golden.txt");

/// Synthetic "real" and "compressed" sources (no real bitstream is in the
/// repository). Same formulas in tools/pinfind/tests/test_psmodel.py.
fn synth() -> ([u8; CUT], [u8; CUT]) {
    let mut r = [0u8; CUT];
    let mut c = [0u8; CUT];
    for i in 0..CUT {
        r[i] = (((i * 7) ^ ((i >> 3) * 13)) + 0x5a) as u8;
        c[i] = ((i * 11) ^ 0xa5) as u8;
    }
    (r, c)
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn built(id: usize) -> [u8; CUT] {
    let (r, c) = synth();
    let mut out = [0u8; CUT];
    build(&ATTEMPTS[id], &r, &c, &mut out);
    out
}

/// Wire bit k (sending order) of an rbf-view buffer.
fn wire(b: &[u8], k: usize) -> u8 {
    b[k / 8] >> (k % 8) & 1
}

#[test]
fn golden_crcs_match_the_shared_file() {
    let text: String = (0..ATTEMPTS.len()).map(|i| format!("{} {:08x}\n", i, crc32(&built(i)))).collect();
    if std::env::var_os("PSLOAD_WRITE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &text).unwrap();
    }
    let want = std::fs::read_to_string(GOLDEN).expect("golden file").replace("\r\n", "\n");
    assert_eq!(text, want, "the table or an edit changed: see the file header");
}

#[test]
fn table_matches_the_plan() {
    assert_eq!(ATTEMPTS.len(), 23);
    assert_eq!((N_CUT, FULL, N), (23, 23, 24));
    let t: Vec<(u32, u32)> = ATTEMPTS.iter().map(|a| (a.ncfg_low_us, a.post_nstatus_us)).collect();
    assert_eq!(t[0], (1_000, 50));
    assert_eq!(t[1], (1_000, 5_000));
    assert_eq!(t[2], (1_000, 100_000));
    assert_eq!(t[3], (1_000, 1_000_000));
    assert_eq!(t[4], (100_000, 100_000));
    assert_eq!(t[21], (1_000, 5_000));
    for (i, a) in ATTEMPTS.iter().enumerate() {
        if ![1, 2, 3, 4, 21].contains(&i) {
            assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}");
        }
        assert_eq!(a.src == Src::Comp, i == 17, "#{i}");
        assert!(a.ncfg_low_us <= psload::guarded::MAX_PLAN_WAIT_US);
        assert!(a.post_nstatus_us <= psload::guarded::MAX_PLAN_WAIT_US);
    }
    for i in [0, 1, 2, 3, 4, 17, 22] {
        assert!(ATTEMPTS[i].ops.is_empty(), "#{i} is the plain source");
    }
}

#[test]
fn plain_sources_and_waits_only_attempts() {
    let (r, c) = synth();
    for i in [0, 1, 2, 3, 4, 22] {
        assert_eq!(built(i), r);
    }
    assert_eq!(built(17), c);
}

#[test]
fn edits_in_the_bin_view() {
    let (r, _) = synth();
    // #5: R[0..0x20) + 32 x 00 + R[0x20..0x30) + Z.
    let b = built(5);
    assert_eq!(b[..0x20], r[..0x20]);
    assert!(b[0x20..0x40].iter().all(|&x| x == 0));
    assert_eq!(b[0x40..0x50], r[0x20..0x30]);
    assert!(b[0x50..].iter().all(|&x| x == 0));
    // #6: R[0..0x20) + 40 x 00 + R[0x20..].
    let b = built(6);
    assert_eq!(b[..0x20], r[..0x20]);
    assert!(b[0x20..0x48].iter().all(|&x| x == 0));
    assert_eq!(b[0x48..], r[0x20..CUT - 40]);
    // #7, #21: 0x20..0x27 zero, the rest real.
    for i in [7, 21] {
        let b = built(i);
        assert!(b[0x20..0x28].iter().all(|&x| x == 0));
        assert_eq!(b[..0x20], r[..0x20]);
        assert_eq!(b[0x28..], r[0x28..]);
    }
    // #8..#10: R[0..k) + Z.
    for (i, k) in [(8, 0x24), (9, 0x28), (10, 0x2c)] {
        let b = built(i);
        assert_eq!(b[..k], r[..k]);
        assert!(b[k..].iter().all(|&x| x == 0), "#{i}");
    }
    // #11..#13: ranges zero.
    for (i, a, z) in [(11, 0, 0x20), (12, 8, 0x0c), (13, 0, 8)] {
        let b = built(i);
        assert!(b[a..z].iter().all(|&x| x == 0));
        assert_eq!(b[z..], r[z..]);
        assert_eq!(b[..a], r[..a]);
    }
    // #14: .bin 0x18 = 0x80 is rbf 0x01: one 1 on the wire, the first bit of
    // the byte (wire bit 0x18 * 8).
    let b = built(14);
    assert_eq!(b[0x18], 0x01);
    assert_eq!(wire(&b, 0x18 * 8), 1);
    assert!((1..8).all(|k| wire(&b, 0x18 * 8 + k) == 0));
    // #15 / #16: 896 x fill + R[0..128).
    for (i, f) in [(15, 0x00), (16, 0xff)] {
        let b = built(i);
        assert!(b[..896].iter().all(|&x| x == f));
        assert_eq!(b[896..], r[..128]);
    }
    // #20: bytes reversed within each word.
    let b = built(20);
    for w in 0..CUT / 4 {
        for k in 0..4 {
            assert_eq!(b[4 * w + k], r[4 * w + 3 - k]);
        }
    }
}

#[test]
fn bit_insertions_on_the_wire() {
    let (r, _) = synth();
    // #18: one zero bit first, then every real bit one place later.
    let b = built(18);
    assert_eq!(wire(&b, 0), 0);
    for k in 0..CUT * 8 - 1 {
        assert_eq!(wire(&b, k + 1), wire(&r, k), "bit {k}");
    }
    assert_eq!(b[0], r[0] << 1);
    assert_eq!(b[1], r[1] << 1 | r[0] >> 7);
    // #19: five zero bits between bytes 0x1f and 0x20.
    let b = built(19);
    assert_eq!(b[..0x20], r[..0x20]);
    for k in 256..261 {
        assert_eq!(wire(&b, k), 0);
    }
    for k in 256..CUT * 8 - 5 {
        assert_eq!(wire(&b, k + 5), wire(&r, k), "bit {k}");
    }
    assert_eq!(b[0x20], r[0x20] << 5);
    assert_eq!(b[0x21], r[0x21] << 5 | r[0x20] >> 3);
}

#[test]
fn bit_insertion_inside_a_byte_keeps_the_bits_before() {
    let mut b = [0xffu8; CUT];
    apply_op(&mut b, &Op::InsertBits { bit: 8 * 3 + 2, n: 3 });
    assert_eq!(b[..3], [0xff; 3]);
    // Wire bits 0, 1 kept, 2..4 zero, then the ones again.
    assert_eq!(b[3], 0b1110_0011);
    assert!(b[4..].iter().all(|&x| x == 0xff));
}

#[test]
fn edits_never_reach_past_the_window() {
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::Zero { from: 1000, to: 5000 });
    apply_op(&mut b, &Op::SetBin { at: 4000, bin: 1 });
    apply_op(&mut b, &Op::Cut { at: 9000 });
    apply_op(&mut b, &Op::InsertBytes { at: 1020, n: 100, fill: 1 });
    apply_op(&mut b, &Op::Prefix { fill: 2, n: 2000 });
    assert!(b.iter().all(|&x| x == 2), "a prefix longer than the window fills it");
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::InsertBits { bit: CUT_BITS + 3, n: 7 });
    assert!(b.iter().all(|&x| x == 0x5a));
}

#[test]
fn result_codes() {
    use GuardedError as G;
    let ok: Result<LoadStats, G> = Ok(LoadStats::default());
    let e = |e: G| -> Result<LoadStats, G> { Err(e) };
    let drop = e(G::Load(PsError::NstatusDropped { byte: 72 }));
    assert_eq!(result_code(&drop, true, false), RC_DROP);
    assert_eq!(result_code(&drop, false, false), RC_DROP_CHECK);
    assert_eq!(result_code(&drop, true, true), RC_TRIPPED, "a trip reads as a drop");
    assert_eq!(result_code(&e(G::Load(PsError::ConfDoneTimeout { padding: 0 })), false, false), RC_CLEAN);
    assert_eq!(result_code(&e(G::Load(PsError::ConfDoneTimeout { padding: 9 })), false, false), RC_NO_DONE);
    assert_eq!(result_code(&ok, false, false), RC_CONFIGURED);
    assert_eq!(result_code(&e(G::EarlyDone { sent: 1, want: 2 }), false, false), RC_EARLY_DONE);
    assert_eq!(result_code(&e(G::ShortTransfer { sent: 1, want: 2 }), false, false), RC_SHORT);
    assert_eq!(result_code(&e(G::Load(PsError::Decode { produced: 3 })), false, false), RC_DECODE);
    assert_eq!(result_code(&e(G::NstatusLowBeforeReset), false, false), RC_GUARD);
    assert_eq!(result_code(&e(G::OutputsRefused), false, false), RC_GUARD + 8);
    assert_eq!(result_code(&e(G::Load(PsError::NstatusStuckLow)), false, false), RC_GUARD + 9);
}

fn rec(code: u8, clk: u32, high: bool) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: high }
}

/// Every cut attempt dropped at clock 580 (the runs so far).
fn all_drop() -> [Rec; 23] {
    [rec(RC_DROP, 580, true); 23]
}

#[test]
fn gate_needs_both_controls_in_byte_73_at_the_same_clock() {
    let mut r = all_drop();
    r[2] = rec(RC_CLEAN, 8192, true);
    assert_eq!(pick(&r), Pick::Real { from: 2 });
    for (a, b) in [(580, 581), (576, 576), (585, 585)] {
        let mut x = r;
        x[0].clk = a;
        x[22].clk = b;
        assert_eq!(pick(&x), Pick::None, "controls {a} / {b}");
    }
    let mut x = r;
    x[22] = rec(RC_DROP_CHECK, 580, true);
    assert_eq!(pick(&x), Pick::None, "a byte-level drop is not a control");
    let mut x = r;
    x[0].ran = false;
    assert_eq!(pick(&x), Pick::None);
    for c in [577, 584] {
        let mut x = r;
        x[0].clk = c;
        x[22].clk = c;
        assert_eq!(pick(&x), Pick::Real { from: 2 });
    }
}

#[test]
fn gate_prefers_the_shortest_clean_wait_then_compressed() {
    let mut r = all_drop();
    for i in [3, 4, 2, 1] {
        r[i] = rec(RC_CLEAN, 8192, true);
        assert_eq!(pick(&r), Pick::Real { from: i as u8 }, "after #{i} clean");
    }
    // #4 (100 ms after a 100 ms reset) after #2 (100 ms), before #3 (1 s).
    let mut r = all_drop();
    r[3] = rec(RC_CLEAN, 8192, true);
    r[4] = rec(RC_CLEAN, 8192, true);
    assert_eq!(pick(&r), Pick::Real { from: 4 });
    // nSTATUS low at the end: not clean.
    let mut r = all_drop();
    r[1] = rec(RC_CLEAN, 8192, false);
    assert_eq!(pick(&r), Pick::None);
    r[17] = rec(RC_CLEAN, 8192, true);
    assert_eq!(pick(&r), Pick::Comp);
    // A clean real wait wins over the compressed stream.
    r[3] = rec(RC_CLEAN, 8192, true);
    assert_eq!(pick(&r), Pick::Real { from: 3 });
}

#[test]
fn gate_never_uses_the_padded_or_other_attempts() {
    let mut r = all_drop();
    for i in [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 20, 21] {
        r[i] = rec(RC_CLEAN, 8192, true);
    }
    assert_eq!(pick(&r), Pick::None);
    assert_eq!(Pick::None.id(), 255);
    assert_eq!(Pick::Comp.id(), 17);
}
