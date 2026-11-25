//! `psload::sweep4`: the edits, the table and the gate (which never loads).
//!
//! The golden file `tools/pinfind/tests/sweep4_golden.txt` holds the CRC-32
//! of every attempt built from three synthetic sources (real, compressed,
//! the 43-byte Cyclone II head); the Python model is checked against the
//! same file. Regenerate (only after a deliberate change of the table or an
//! edit):
//!
//! ```text
//! PSLOAD_WRITE_GOLDEN=1 cargo test --test sweep4
//! ```
//!
//! The tests marked "real" read the stage-0 streams and OpenGDEMU.rbf from
//! the working tree (never from the repository's history: no bitstream byte
//! is in a test) and are skipped, with a note, if a file is missing.

use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep4::*;

const CUT: usize = psload::sweep3::CUT;
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/pinfind/tests/sweep4_golden.txt");
const REAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/pinfind/output/pinfind_ag16k.rbf");
const COMP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/pinfind/output/pinfind_ag16k_compressed.rbf");
const CYC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/Quartus/output_files/OpenGDEMU.rbf");

/// Synthetic sources. Same formulas in tools/pinfind/tests/test_psmodel.py.
fn synth() -> ([u8; CUT], [u8; CUT], [u8; CYC_LEN]) {
    let mut r = [0u8; CUT];
    let mut c = [0u8; CUT];
    let mut y = [0u8; CYC_LEN];
    for i in 0..CUT {
        r[i] = (((i * 7) ^ ((i >> 3) * 13)) + 0x5a) as u8;
        c[i] = ((i * 11) ^ 0xa5) as u8;
    }
    for (i, b) in y.iter_mut().enumerate() {
        *b = ((i * 29) ^ 0x3c) as u8;
    }
    (r, c, y)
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

fn built_from(id: usize, r: &[u8; CUT], c: &[u8; CUT], y: &[u8; CYC_LEN]) -> [u8; CUT] {
    let mut out = [0u8; CUT];
    build(&ATTEMPTS[id], r, c, y, &mut out);
    out
}

fn built(id: usize) -> [u8; CUT] {
    let (r, c, y) = synth();
    built_from(id, &r, &c, &y)
}

fn wire(b: &[u8], k: usize) -> u8 {
    b[k / 8] >> (k % 8) & 1
}

/// Sync model, whole byte: wire index of the first `0 1 0 1 0 1 1 0` + 217,
/// or `None` (also past the cut).
fn sync8(b: &[u8; CUT]) -> Option<usize> {
    const P: [u8; 8] = [0, 1, 0, 1, 0, 1, 1, 0];
    (0..=CUT * 8 - 8).find(|&j| (0..8).all(|k| wire(b, j + k) == P[k])).map(|j| j + 217).filter(|&c| c <= CUT * 8)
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
    assert_eq!(ATTEMPTS.len(), 16);
    assert_eq!((N_CUT, FULL, N), (16, 16, 17));
    assert_eq!(CONTROLS, [0, 15]);
    for (i, a) in ATTEMPTS.iter().enumerate() {
        assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}: default waits only");
        assert_eq!(a.src == Src::Comp, i == 14, "#{i}");
    }
    assert!(ATTEMPTS[0].ops.is_empty() && ATTEMPTS[15].ops.is_empty());
    let (r, _, _) = synth();
    assert_eq!(built(0), r);
    assert_eq!(built(15), r);
}

#[test]
fn edits() {
    let (r, c, y) = synth();
    // #1: .bin 0x28..0x2b zero; #2: 0x2d zero.
    let b = built(1);
    assert!(b[0x28..0x2c].iter().all(|&x| x == 0));
    assert_eq!((&b[..0x28], &b[0x2c..]), (&r[..0x28], &r[0x2c..]));
    let b = built(2);
    assert_eq!(b[0x2d], 0);
    assert_eq!((&b[..0x2d], &b[0x2e..]), (&r[..0x2d], &r[0x2e..]));
    // #3, #5..#8: one rbf byte at 64 in a fill; it goes out bit 0 first.
    for (i, fill, v) in [(3, 0x00, 0x6a), (5, 0xff, 0x6a), (6, 0x00, 0xea), (7, 0x00, 0x6b), (8, 0xff, 0xeb)] {
        let b = built(i);
        assert_eq!(b[64], v, "#{i}");
        assert!(b.iter().enumerate().all(|(k, &x)| k == 64 || x == fill), "#{i}");
    }
    let b = built(3);
    assert_eq!((512..520).map(|k| wire(&b, k)).collect::<Vec<_>>(), [0, 1, 0, 1, 0, 1, 1, 0]);
    // #4: three zero bits before the sync byte: it starts at wire bit 515.
    let b = built(4);
    assert_eq!((512..523).map(|k| wire(&b, k)).collect::<Vec<_>>(), [0, 0, 0, 0, 1, 0, 1, 0, 1, 1, 0]);
    assert!(b.iter().enumerate().all(|(k, &x)| k == 64 || k == 65 || x == 0));
    // #9..#11: ff, head bytes 16..43 at 16, 00 00, ff.
    for i in [9, 10, 11] {
        let b = built(i);
        assert!(b[..16].iter().all(|&x| x == 0xff));
        assert_eq!(b[43..45], [0, 0]);
        assert!(b[45..].iter().all(|&x| x == 0xff));
        let mut want = y;
        match i {
            10 => want[0x23] ^= 0xff,
            11 => want[0x1e] ^= 0x01,
            _ => {}
        }
        assert_eq!(b[16..43], want[16..43], "#{i}");
    }
    // #12: 6A at 32, 41, 50, else zero.
    let b = built(12);
    assert!(b.iter().enumerate().all(|(k, &x)| x == if [32, 41, 50].contains(&k) { 0x6a } else { 0 }));
    // #13: the whole head, then the real stream from its start.
    let b = built(13);
    assert_eq!(b[..CYC_LEN], y);
    assert_eq!(b[CYC_LEN..], r[..CUT - CYC_LEN]);
    // #14: compressed, .bin 0x32 = 0x7a (rbf 0x5e).
    let b = built(14);
    assert_eq!(b[0x32], 0x5e);
    assert_eq!((&b[..0x32], &b[0x33..]), (&c[..0x32], &c[0x33..]));
}

#[test]
fn edits_never_reach_past_the_window() {
    let y = [0x11u8; CYC_LEN];
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::SetRbf { at: 4000, rbf: 1 }, &y);
    apply_op(&mut b, &Op::XorRbf { at: 1024, x: 0xff }, &y);
    apply_op(&mut b, &Op::PutCyc { at: 1020, from: 0, n: 43 }, &y);
    assert_eq!(b[1020..], [0x11; 4]);
    assert!(b[..1020].iter().all(|&x| x == 0x5a));
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::PutCyc { at: 0, from: 40, n: 43 }, &y);
    assert_eq!(b[..3], [0x11; 3], "cut at the head's end");
    assert_eq!(b[3], 0x5a);
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

#[test]
fn gate_never_loads() {
    let mut recs = [rec(RC_DROP, 582); 16];
    assert!(controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    for r in recs.iter_mut() {
        *r = rec(RC_CLEAN, 8192);
    }
    assert!(!controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    assert_eq!(Pick::None.id(), 255);
    recs[0] = rec(RC_DROP, 582);
    recs[15] = rec(RC_DROP, 583);
    assert!(!controls_agree(&recs), "same clock in both controls");
}

fn read_head(path: &str, n: usize) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(d) if d.len() >= n => Some(d[..n].to_vec()),
        _ => {
            eprintln!("skipped: {path} is not there");
            None
        }
    }
}

/// Real: the Cyclone II head has the shape the table relies on.
#[test]
fn real_cyclone_head_shape() {
    let Some(y) = read_head(CYC, CYC_LEN) else { return };
    assert!(y[..16].iter().all(|&x| x == 0xff));
    for &at in &CYC_COPIES {
        assert_eq!(y[at], SYNC_RBF);
        assert_eq!(y[at..at + 9], y[CYC_COPIES[0]..CYC_COPIES[0] + 9]);
    }
}

/// Real: the whole-byte sync model over the real streams gives the plan's
/// first column (docs/research/ag16k-ps-plan-sweep4.md).
#[test]
fn real_sync8_predictions() {
    let (Some(r), Some(c), Some(y)) = (read_head(REAL, CUT), read_head(COMP, CUT), read_head(CYC, CYC_LEN)) else {
        return;
    };
    let (r, c, y): ([u8; CUT], [u8; CUT], [u8; CYC_LEN]) =
        (r.try_into().unwrap(), c.try_into().unwrap(), y.try_into().unwrap());
    let want: [Option<usize>; 16] = [
        Some(582),
        Some(582),
        None,
        Some(729),
        Some(732),
        Some(729),
        None,
        None,
        None,
        Some(345),
        Some(345),
        Some(345),
        Some(473),
        Some(345),
        Some(803),
        Some(582),
    ];
    for (i, w) in want.iter().enumerate() {
        assert_eq!(sync8(&built_from(i, &r, &c, &y)), *w, "#{i}");
    }
    // Sweep 3's control and compressed stream.
    assert_eq!(sync8(&r), Some(582));
    assert_eq!(sync8(&c), Some(620));
}
