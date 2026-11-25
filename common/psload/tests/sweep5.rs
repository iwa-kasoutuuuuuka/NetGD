//! `psload::sweep5`: the edits, the zero-nibble compressor, the table and the
//! gate (which never loads).
//!
//! The golden file `tools/pinfind/tests/sweep5_golden.txt` holds the CRC-32
//! of every attempt built from three synthetic sources (real, compressed,
//! the 1024-byte Cyclone II head); the Python model is checked against the
//! same file. Regenerate (only after a deliberate change of the table or an
//! edit):
//!
//! ```text
//! PSLOAD_WRITE_GOLDEN=1 cargo test --test sweep5
//! ```
//!
//! The tests marked "real" read the stage-0 streams and OpenGDEMU.rbf from
//! the working tree (never from the repository's history: no bitstream byte
//! is in a test) and are skipped, with a note, if a file is missing.

use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep5::*;

const CUT: usize = psload::sweep3::CUT;
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/pinfind/tests/sweep5_golden.txt");
const REAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/pinfind/output/pinfind_ag16k.rbf");
const COMP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/pinfind/output/pinfind_ag16k_compressed.rbf");
const CYC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/Quartus/output_files/OpenGDEMU.rbf");

/// Synthetic sources. Same formulas in tools/pinfind/tests/test_psmodel.py
/// (the real and compressed ones are sweep 3's, the head sweep 4's formula
/// over 1024 bytes).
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

/// The decompressor model ("dec", lag 3; see tools/pinfind/psmodel.py
/// `dec_predict`): first whole-byte sync at S; copies differ -> S + 217;
/// agree -> 26 zero-nibble groups from S + 216, drop at the 27th mask + 3.
/// `None`: no drop within the cut.
fn dec(b: &[u8; CUT], lag: usize) -> Option<usize> {
    const P: [u8; 8] = [0, 1, 0, 1, 0, 1, 1, 0];
    let n = CUT * 8;
    let s = (0..=n - 8).find(|&j| (0..8).all(|k| wire(b, j + k) == P[k]))?;
    if s + 216 > n {
        return None;
    }
    let same = (0..72).all(|k| wire(b, s + k) == wire(b, s + 72 + k) && wire(b, s + k) == wire(b, s + 144 + k));
    let clk = if !same {
        s + 217
    } else {
        let mut i = s + 216;
        for _ in 0..26 {
            if i + 4 > n {
                return None;
            }
            i += 4 + 4 * (0..4).map(|k| wire(b, i + k) as usize).sum::<usize>();
        }
        if i + 4 > n {
            return None;
        }
        i + lag
    };
    Some(clk).filter(|&c| c <= n)
}

/// The inverse of `nib_compress`, for the round trip.
fn nib_expand(src: &[u8], out_bytes: usize) -> Vec<u8> {
    let nib = |k: usize| (src[k / 2] >> (4 * (k % 2))) & 15;
    let mut out = Vec::new();
    let mut k = 0;
    while out.len() < out_bytes {
        let m = nib(k);
        k += 1;
        let mut g = [0u8; 4];
        for (j, v) in g.iter_mut().enumerate() {
            if m >> j & 1 != 0 {
                *v = nib(k);
                k += 1;
            }
        }
        out.push(g[0] | g[1] << 4);
        out.push(g[2] | g[3] << 4);
    }
    out.truncate(out_bytes);
    out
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
    assert_eq!(ATTEMPTS.len(), 20);
    assert_eq!((N_CUT, FULL, N), (20, 20, 21));
    assert_eq!(CONTROLS, [0, 19]);
    assert_eq!(CYC_LEN, 1024);
    for (i, a) in ATTEMPTS.iter().enumerate() {
        assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}: default waits only");
        assert_eq!(a.src, Src::Real, "#{i}");
    }
    assert!(ATTEMPTS[0].ops.is_empty() && ATTEMPTS[19].ops.is_empty());
    let (r, _, _) = synth();
    assert_eq!(built(0), r);
    assert_eq!(built(19), r);
    // #1 and #2 repeat sweep 4's #9 and #13 byte for byte.
    let (r, c, y) = synth();
    let mut y43 = [0u8; psload::sweep4::CYC_LEN];
    y43.copy_from_slice(&y[..psload::sweep4::CYC_LEN]);
    let mut s4 = [0u8; CUT];
    psload::sweep4::build(&psload::sweep4::ATTEMPTS[9], &r, &c, &y43, &mut s4);
    assert_eq!(built(1), s4);
    psload::sweep4::build(&psload::sweep4::ATTEMPTS[13], &r, &c, &y43, &mut s4);
    assert_eq!(built(2), s4);
}

#[test]
fn nib_compress_scheme() {
    // ab 00 | 00 0c -> mask 0011 (nibbles b, a), mask 1000 (c).
    let mut d = [0xeeu8; 4];
    assert_eq!(nib_compress(&[0xab, 0x00, 0x00, 0xc0], &mut d), 4);
    // nibbles: 3, b, a, 8, c -> 0xb3, 0x8a, 0x0c, 0x00
    assert_eq!(d, [0xb3, 0x8a, 0x0c, 0x00]);
    // All zero: one 0 nibble per two bytes.
    let mut d = [0xeeu8; 4];
    assert_eq!(nib_compress(&[0; 8], &mut d), 8);
    assert_eq!(d, [0; 4]);
    // Full: stops at dst, counts whole groups only.
    let mut d = [0u8; 4];
    assert_eq!(nib_compress(&[0xff; 8], &mut d), 2, "5 nibbles a group: 1 whole group in 8 nibbles");
    assert_eq!(d, [0xff; 4]);
    // Odd length: the last group has a zero second byte.
    let mut d = [0u8; 2];
    assert_eq!(nib_compress(&[0x10], &mut d), 1);
    assert_eq!(d, [0x12, 0x00]);
    // Round trip on the synthetic real stream.
    let (r, _, _) = synth();
    let mut d = [0u8; 2000];
    assert_eq!(nib_compress(&r, &mut d), CUT);
    assert_eq!(nib_expand(&d, CUT), r.to_vec());
}

#[test]
fn edits() {
    let (r, _, y) = synth();
    // C: ff x16 + head 16..43; Z: 00 with 6A at 32, 41, 50 (or 34, 43, 52).
    let c_ok = |b: &[u8; CUT]| b[..16].iter().all(|&x| x == 0xff) && b[16..43] == y[16..43];
    let z_ok = |b: &[u8; CUT], at: usize| {
        (0..at + 27).all(|k| b[k] == if [at, at + 9, at + 18].contains(&k) { 0x6a } else { 0 })
    };
    let b = built(3);
    assert!(z_ok(&b, 32) && b[59..].iter().all(|&x| x == 0xff));
    for (i, fill) in [(4, 0x00), (5, 0xf1), (6, 0xf8)] {
        let b = built(i);
        assert!(c_ok(&b) && b[43..].iter().all(|&x| x == fill), "#{i}");
    }
    let b = built(7);
    assert!(z_ok(&b, 32) && b[59..64] == [0xff; 5] && b[64..].iter().all(|&x| x == 0));
    for (i, v) in [(8, 0x0f), (9, 0x69), (10, 0x96)] {
        let b = built(i);
        assert!(z_ok(&b, 32) && b[59] == v && b[60..].iter().all(|&x| x == 0), "#{i}");
    }
    let b = built(11);
    assert!(z_ok(&b, 34) && b[61..].iter().all(|&x| x == 0));
    assert_eq!(built(12), y);
    for (i, at) in [(13, 0x2c), (14, 0x60)] {
        let mut want = y;
        want[at] ^= 0x10;
        assert_eq!(built(i), want, "#{i}");
    }
    for (i, v) in [(15, 0x00), (16, 0xff)] {
        let b = built(i);
        let mut want = built(1);
        for at in [17, 26, 35] {
            want[at..at + 4].fill(v);
        }
        assert_eq!(b, want, "#{i}");
        assert_eq!((b[16], b[25], b[34]), (y[16], y[25], y[34]), "#{i}: the sync bytes stay");
    }
    let mut nib = [0u8; CUT - 43];
    nib_compress(&r, &mut nib);
    let b = built(17);
    assert!(c_ok(&b) && b[43..] == nib);
    let mut nib = [0u8; CUT - 59];
    nib_compress(&r, &mut nib);
    let b = built(18);
    assert!(z_ok(&b, 32) && b[59..] == nib);
}

#[test]
fn edits_never_reach_past_the_window() {
    let y = [0x11u8; CYC_LEN];
    let r = [0x22u8; CUT];
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::SetRbf { at: 4000, rbf: 1 }, &r, &y);
    apply_op(&mut b, &Op::XorRbf { at: 1024, x: 0xff }, &r, &y);
    apply_op(&mut b, &Op::Range { from: 1000, to: 5000, fill: 0x33 }, &r, &y);
    apply_op(&mut b, &Op::Range { from: 9, to: 3, fill: 0x33 }, &r, &y);
    apply_op(&mut b, &Op::PutCyc { at: 1020, from: 0, n: 1024 }, &r, &y);
    apply_op(&mut b, &Op::PutNib { at: 3000 }, &r, &y);
    assert_eq!(b[1020..], [0x11; 4]);
    assert!(b[1000..1020].iter().all(|&x| x == 0x33));
    assert!(b[..1000].iter().all(|&x| x == 0x5a));
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::PutCyc { at: 0, from: 1020, n: 43 }, &r, &y);
    assert_eq!(b[..4], [0x11; 4], "cut at the head's end");
    assert_eq!(b[4], 0x5a);
    let mut b = [0x5au8; CUT];
    apply_op(&mut b, &Op::PutNib { at: 1022 }, &r, &y);
    assert_eq!(b[1022..], [0x2f, 0x22], "mask 1111, then 2 2 2 (cut)");
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

#[test]
fn gate_never_loads() {
    let mut recs = [rec(RC_DROP, 582); 20];
    assert!(controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    for r in recs.iter_mut() {
        *r = rec(RC_CLEAN, 8192);
    }
    assert!(!controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    recs[0] = rec(RC_DROP, 582);
    recs[19] = rec(RC_DROP, 583);
    assert!(!controls_agree(&recs), "same clock in both controls");
}

#[test]
fn dec_model_on_synthetic_streams() {
    // Z + zeros: 472 + 26 * 4 + 3 = 579 (sweep 4's #12); copies that differ:
    // first sync bit + 217.
    let mut b = [0u8; CUT];
    for at in [32, 41, 50] {
        b[at] = SYNC_RBF;
    }
    assert_eq!(dec(&b, 3), Some(579));
    assert_eq!(dec(&b, 2), Some(578));
    b[45] = 1;
    assert_eq!(dec(&b, 3), Some(256 + 217));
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

/// Real: the decompressor model over the real streams gives the plan's
/// predictions (docs/research/ag16k-ps-plan-sweep5.md section 3), and sweep
/// 4's run but for #13 (514, the dec-1 value).
#[test]
fn real_dec_predictions() {
    let (Some(r), Some(c), Some(y)) = (read_head(REAL, CUT), read_head(COMP, CUT), read_head(CYC, CYC_LEN)) else {
        return;
    };
    let (r, c, y): ([u8; CUT], [u8; CUT], [u8; CYC_LEN]) =
        (r.try_into().unwrap(), c.try_into().unwrap(), y.try_into().unwrap());
    assert!(y[..16].iter().all(|&x| x == 0xff));
    for &at in &CYC_COPIES {
        assert_eq!(y[at], SYNC_RBF);
        assert_eq!(y[at..at + 9], y[CYC_COPIES[0]..CYC_COPIES[0] + 9]);
    }
    let want: [usize; 20] =
        [582, 803, 515, 995, 451, 555, 555, 611, 595, 587, 587, 595, 759, 759, 759, 803, 803, 583, 711, 582];
    for (i, &w) in want.iter().enumerate() {
        let b = built_from(i, &r, &c, &y);
        assert_eq!(dec(&b, 3), Some(w), "#{i}");
        assert_eq!(dec(&b, 2), Some(if i == 0 || i == 19 { w } else { w - 1 }), "#{i} dec-1");
    }
    let run4: [Option<usize>; 16] = [
        Some(582),
        Some(582),
        None,
        Some(729),
        Some(732),
        Some(729),
        None,
        None,
        None,
        Some(803),
        Some(345),
        Some(345),
        Some(579),
        Some(514),
        Some(803),
        Some(582),
    ];
    let mut y43 = [0u8; psload::sweep4::CYC_LEN];
    y43.copy_from_slice(&y[..psload::sweep4::CYC_LEN]);
    for (i, w) in run4.iter().enumerate() {
        let mut b = [0u8; CUT];
        psload::sweep4::build(&psload::sweep4::ATTEMPTS[i], &r, &c, &y43, &mut b);
        let got = dec(&b, 3);
        if i == 13 {
            assert_eq!((got, dec(&b, 2)), (Some(515), *w), "sweep 4 #13: the one miss");
        } else {
            assert_eq!(got, *w, "sweep 4 #{i}");
        }
    }
}
