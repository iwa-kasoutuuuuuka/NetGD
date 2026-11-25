//! `psload::sweep6`: the edits, the table (lengths included), the gate (which
//! never loads) and the frame / CRC model on the real Cyclone II head.
//!
//! The golden file `tools/pinfind/tests/sweep6_golden.txt` holds the CRC-32
//! of every attempt's `cut` bytes built from three synthetic sources (real,
//! compressed, the 2304-byte Cyclone II head); the Python model is checked
//! against the same file. Regenerate (only after a deliberate change of the
//! table or an edit):
//!
//! ```text
//! PSLOAD_WRITE_GOLDEN=1 cargo test --test sweep6
//! ```
//!
//! The tests marked "real" read OpenGDEMU.rbf from the working tree (never
//! from the repository's history: no bitstream byte is in a test) and are
//! skipped, with a note, if it is missing.

use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep6::*;

const CUT: usize = psload::sweep3::CUT;
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/pinfind/tests/sweep6_golden.txt");
const CYC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/Quartus/output_files/OpenGDEMU.rbf");

/// Synthetic sources: sweep 5's formulas, the head over 2304 bytes. Same in
/// tools/pinfind/tests/test_psmodel.py.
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

/// The bytes attempt `id` sends.
fn sent_from(id: usize, r: &[u8; CUT], c: &[u8; CUT], y: &[u8; CYC_LEN]) -> Vec<u8> {
    let mut out = [0u8; MAX_CUT];
    build(&ATTEMPTS[id], r, c, y, &mut out);
    out[..ATTEMPTS[id].cut as usize].to_vec()
}

fn sent(id: usize) -> Vec<u8> {
    let (r, c, y) = synth();
    sent_from(id, &r, &c, &y)
}

#[test]
fn golden_crcs_match_the_shared_file() {
    let text: String = (0..ATTEMPTS.len()).map(|i| format!("{} {:08x}\n", i, crc32(&sent(i)))).collect();
    if std::env::var_os("PSLOAD_WRITE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &text).unwrap();
    }
    let want = std::fs::read_to_string(GOLDEN).expect("golden file").replace("\r\n", "\n");
    assert_eq!(text, want, "the table or an edit changed: see the file header");
}

#[test]
fn table_matches_the_plan() {
    assert_eq!(ATTEMPTS.len(), 21);
    assert_eq!((N_CUT, FULL, N), (21, 21, 22));
    assert_eq!(CONTROLS, [0, 20]);
    assert_eq!((CYC_LEN, MAX_CUT), (2304, 2304));
    for (i, a) in ATTEMPTS.iter().enumerate() {
        assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}: default waits only");
        assert_eq!(a.src, Src::Real, "#{i}");
        let long = [1, 2, 3].contains(&i);
        assert_eq!(a.cut as usize, if long { MAX_CUT } else { CUT }, "#{i}");
        assert_eq!(genuine_only(a), (1..=7).contains(&i), "#{i}");
    }
    assert!(ATTEMPTS[0].ops.is_empty() && ATTEMPTS[20].ops.is_empty());
    let (r, c, y) = synth();
    assert_eq!(sent(0), r.to_vec());
    assert_eq!(sent(20), r.to_vec());
    // #18 / #19 repeat sweep 5's #7 / #9 byte for byte.
    let mut y5 = [0u8; psload::sweep5::CYC_LEN];
    y5.copy_from_slice(&y[..psload::sweep5::CYC_LEN]);
    for (s6, s5) in [(18, 7), (19, 9)] {
        let mut b = [0u8; CUT];
        psload::sweep5::build(&psload::sweep5::ATTEMPTS[s5], &r, &c, &y5, &mut b);
        assert_eq!(sent(s6), b.to_vec(), "#{s6} = sweep 5 #{s5}");
    }
}

#[test]
fn edits() {
    let (_, _, y) = synth();
    let c_ok = |b: &[u8]| b[..16].iter().all(|&x| x == 0xff) && b[16..43] == y[16..43];
    let z_ok = |b: &[u8]| (0..59).all(|k| b[k] == if [32, 41, 50].contains(&k) { 0x6a } else { 0 });
    // The genuine head, with one bit flipped (or none).
    for (i, flip) in [(1, None), (2, Some((0x8a5, 0x08))), (3, Some((0x80d, 0x01))), (4, Some((0x55, 0x01))),
        (5, Some((0x71, 0x10))), (6, Some((0x6f, 0x10))), (7, Some((0x8b, 0x10)))]
    {
        let mut want = y[..ATTEMPTS[i].cut as usize].to_vec();
        if let Some((at, x)) = flip {
            want[at] ^= x;
        }
        assert_eq!(sent(i), want, "#{i}");
    }
    for (i, zeros) in [(8, 43..51), (9, 43..67)] {
        let b = sent(i);
        assert!(c_ok(&b), "#{i}");
        for (k, &x) in b.iter().enumerate().skip(43) {
            assert_eq!(x, if zeros.contains(&k) { 0 } else { 0xff }, "#{i} byte {k}");
        }
    }
    for (i, at59) in [(10, &[0x1f, 0x11, 0x01][..]), (11, &[0x11][..]), (12, &[0x01][..]), (19, &[0x69][..])] {
        let b = sent(i);
        assert!(z_ok(&b) && b[59..59 + at59.len()] == *at59, "#{i}");
        assert!(b[59 + at59.len()..].iter().all(|&x| x == 0), "#{i}");
    }
    for (i, n) in [(13, 10), (14, 15), (18, 5)] {
        let b = sent(i);
        assert!(z_ok(&b) && b[59..59 + n].iter().all(|&x| x == 0xff) && b[59 + n..].iter().all(|&x| x == 0), "#{i}");
    }
    let mut want = y[..CUT].to_vec();
    for at in [0x11, 0x1a, 0x23] {
        want[at] = 0xd7;
    }
    assert_eq!(sent(15), want);
    for (i, at) in [(16, 4), (17, 3)] {
        let b = sent(i);
        let mut want = vec![0xffu8; CUT];
        want[16..43].copy_from_slice(&y[16..43]);
        want[43..45].fill(0);
        for c in CYC_COPIES {
            want[c + at] = 0xff;
        }
        assert_eq!(b, want, "#{i}");
    }
}

#[test]
fn edits_never_reach_past_the_window() {
    let y = [0x11u8; CYC_LEN];
    let mut b = [0x5au8; MAX_CUT];
    apply_op(&mut b, &Op::SetRbf { at: 4000, rbf: 1 }, &y);
    apply_op(&mut b, &Op::XorRbf { at: MAX_CUT as u16, x: 0xff }, &y);
    apply_op(&mut b, &Op::Range { from: 2280, to: 9000, fill: 0x33 }, &y);
    apply_op(&mut b, &Op::Range { from: 9, to: 3, fill: 0x33 }, &y);
    apply_op(&mut b, &Op::PutCyc { at: 2300, from: 0, n: 2304 }, &y);
    assert_eq!(b[2300..], [0x11; 4]);
    assert!(b[2280..2300].iter().all(|&x| x == 0x33));
    assert!(b[..2280].iter().all(|&x| x == 0x5a));
    let mut b = [0x5au8; MAX_CUT];
    apply_op(&mut b, &Op::PutCyc { at: 0, from: 2300, n: 43 }, &y);
    assert_eq!(b[..4], [0x11; 4], "cut at the head's end");
    assert_eq!(b[4], 0x5a);
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

#[test]
fn gate_never_loads() {
    let mut recs = [rec(RC_DROP, 582); 21];
    assert!(controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    for r in recs.iter_mut() {
        *r = rec(RC_CLEAN, 18432);
    }
    assert!(!controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    recs[0] = rec(RC_DROP, 582);
    recs[20] = rec(RC_DROP, 583);
    assert!(!controls_agree(&recs), "same clock in both controls");
}

#[test]
fn crc16_model() {
    // 0x8005, direct form: one 1 bit from 0 gives the polynomial.
    assert_eq!(crc16_bits(0, [true]), 0x8005);
    assert_eq!(crc16_bits(0x8000, [false]), 0x8005);
    // data + its CRC from the preset leaves 0.
    let data: Vec<bool> = (0..40).map(|k| (k * 7) % 5 < 2).collect();
    let c = crc16_bits(CRC_INIT, data.iter().copied());
    let all = data.iter().copied().chain((0..16).rev().map(|k| c >> k & 1 != 0));
    assert_eq!(crc16_bits(CRC_INIT, all), 0);
}

/// The zero-nibble decompressor from wire bit `h`: (output bits, source wire
/// bit per output bit, (mask wire bit, first output bit) per whole group).
#[allow(clippy::type_complexity)]
fn decompress(b: &[u8], h: usize) -> (Vec<bool>, Vec<Option<usize>>, Vec<(usize, usize)>) {
    let n = b.len() * 8;
    let w = |k: usize| b[k / 8] >> (k % 8) & 1 != 0;
    let (mut out, mut src, mut gs) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = h;
    while i + 4 <= n {
        let m: Vec<bool> = (0..4).map(|k| w(i + k)).collect();
        if i + 4 + 4 * m.iter().filter(|&&x| x).count() > n {
            break;
        }
        gs.push((i, out.len()));
        let mut lit = i + 4;
        for &x in &m {
            for q in 0..4 {
                if x {
                    out.push(w(lit + q));
                    src.push(Some(lit + q));
                } else {
                    out.push(false);
                    src.push(None);
                }
            }
            if x {
                lit += 4;
            }
        }
        i = lit;
    }
    (out, src, gs)
}

/// Blocks with a CRC in the first `n` output bits: block 1, then the
/// 976-bit frames from bit 24,688.
fn blocks(n: usize) -> Vec<(usize, usize)> {
    let mut v = vec![(288, 632)];
    let mut a = 24_688;
    while a + 976 <= n {
        v.push((a, a + 976));
        a += 976;
    }
    v.retain(|&(_, e)| e <= n);
    v
}

/// The frame / CRC model's "crc" column: the first failed block's last bit
/// in group g, drop at the mask of group g + 2, + 2. `None`: none fails.
fn crc_drop(b: &[u8]) -> Option<usize> {
    let (out, _, gs) = decompress(b, 344);
    let (_, e) = blocks(out.len()).into_iter().find(|&(a, e)| crc16_bits(CRC_INIT, out[a..e].iter().copied()) != 0)?;
    let g = gs.iter().rposition(|&(_, o)| o < e)?;
    gs.get(g + 2).map(|&(w, _)| w + 2).filter(|&c| c <= b.len() * 8)
}

fn read_cyc() -> Option<[u8; CYC_LEN]> {
    match std::fs::read(CYC) {
        Ok(d) if d.len() >= CYC_LEN => Some(d[..CYC_LEN].try_into().unwrap()),
        _ => {
            eprintln!("skipped: {CYC} is not there");
            None
        }
    }
}

/// Real: the head has the layout the table assumes (header copies, the
/// preamble, block 1 and frames 25..32 pass the CRC, the flipped bits are
/// literals where the plan says), and the model gives the plan's "crc"
/// column for the genuine attempts.
#[test]
fn real_frames_and_crc_predictions() {
    let Some(y) = read_cyc() else { return };
    assert!(y[..16].iter().all(|&x| x == 0xff));
    for &at in &CYC_COPIES {
        assert_eq!(y[at], SYNC_RBF);
        assert_eq!(y[at..at + 9], y[CYC_COPIES[0]..CYC_COPIES[0] + 9]);
    }
    let len = u32::from_le_bytes(y[0x15..0x19].try_into().unwrap());
    assert_eq!(len, CYC_HDR_BITS);
    let (out, src, _) = decompress(&y, 344);
    assert!(out[..32].iter().all(|&x| !x) && out[32..288].iter().all(|&x| x), "0^32 1^256");
    let bl = blocks(out.len());
    assert_eq!(bl.len(), 1 + 8, "block 1 and frames 25..32 in the head");
    for &(a, e) in &bl {
        assert_eq!(crc16_bits(CRC_INIT, out[a..e].iter().copied()), 0, "block {a}..{e}");
    }
    for (at, bit, o) in [(0x8a5, 3, 30_047), (0x80d, 0, 25_648), (0x55, 0, 304), (0x71, 4, 616), (0x6f, 4, 592), (0x8b, 4, 888)] {
        assert_eq!(src[o], Some(at * 8 + bit), "output bit {o}");
    }
    assert_eq!(src[288], None, "output bit 288 is in a zero nibble");
    let r = [0u8; CUT];
    let want: [Option<usize>; 8] = [None, None, Some(17_886), Some(16_510), Some(942), Some(942), Some(942), None];
    for (i, w) in want.iter().enumerate().skip(1) {
        let b = sent_from(i, &r, &r, &y);
        assert_eq!(crc_drop(&b), *w, "#{i}");
    }
    let b = sent_from(15, &r, &r, &y);
    assert_eq!(crc_drop(&b), None, "#15: the same decompressed bits");
}
