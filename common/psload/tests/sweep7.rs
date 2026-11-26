//! `psload::sweep7`: the table, its byte rule, the gate (which never loads)
//! and, on the real file, the cut points and flipped bits the plan relies on.
//!
//! The golden file `tools/pinfind/tests/sweep7_golden.txt` holds the CRC-32
//! of every attempt's bytes built from synthetic sources (the AG16K head and
//! a [`CYC_LEN`]-byte Cyclone II prefix); the Python model is checked against
//! the same file. Regenerate (only after a deliberate change of the table):
//!
//! ```text
//! PSLOAD_WRITE_GOLDEN=1 cargo test --test sweep7
//! ```
//!
//! The tests marked "real" read OpenGDEMU.rbf from the working tree (no
//! bitstream byte is in a test) and are skipped, with a note, if it is missing.

use psload::sweep3::{RC_CLEAN, RC_DROP};
use psload::sweep6::{crc16_bits, CRC_INIT};
use psload::sweep7::*;

const CUT: usize = psload::sweep3::CUT;
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/pinfind/tests/sweep7_golden.txt");
const CYC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fpga/Quartus/output_files/OpenGDEMU.rbf");

/// Synthetic sources: sweep 6's formulas, the prefix over [`CYC_LEN`] bytes.
/// Same in tools/pinfind/tests/test_psmodel.py.
fn synth() -> ([u8; CUT], Vec<u8>) {
    let mut r = [0u8; CUT];
    for (i, b) in r.iter_mut().enumerate() {
        *b = (((i * 7) ^ ((i >> 3) * 13)) + 0x5a) as u8;
    }
    let y = (0..CYC_LEN).map(|i| ((i * 29) ^ 0x3c) as u8).collect();
    (r, y)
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

fn sent_from(id: usize, r: &[u8; CUT], y: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; CYC_LEN];
    let n = sent(&ATTEMPTS[id], r, y, &mut out);
    out.truncate(n);
    out
}

#[test]
fn golden_crcs_match_the_shared_file() {
    let (r, y) = synth();
    let text: String = (0..ATTEMPTS.len()).map(|i| format!("{} {:08x}\n", i, crc32(&sent_from(i, &r, &y)))).collect();
    if std::env::var_os("PSLOAD_WRITE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &text).unwrap();
    }
    let want = std::fs::read_to_string(GOLDEN).expect("golden file").replace("\r\n", "\n");
    assert_eq!(text, want, "the table changed: see the file header");
}

#[test]
fn table_matches_the_plan() {
    assert_eq!(ATTEMPTS.len(), 7);
    assert_eq!((N_CUT, FULL, N), (7, 7, 8));
    assert_eq!(CONTROLS, [0, 6]);
    assert_eq!((CYC_LEN, MAX_CUT), (74_574, 74_574));
    let want: [(Src7, u32, &[(u32, u8)]); 7] = [
        (Src7::Real, 1024, &[]),
        (Src7::Cyc, 74_574, &[]),
        (Src7::Cyc, 74_574, &[(0x117f8, 0x02)]),
        (Src7::Cyc, 74_574, &[(0x8e15, 0x40)]),
        (Src7::Cyc, 1024, &[(0x79, 0x10)]),
        (Src7::Cyc, 1024, &[(0xc2, 0x02)]),
        (Src7::Real, 1024, &[]),
    ];
    for (i, (a, (src, cut, flips))) in ATTEMPTS.iter().zip(want).enumerate() {
        assert_eq!((a.src, a.cut), (src, cut), "#{i}");
        let f: Vec<(u32, u8)> = a.flips.iter().map(|f| (f.at, f.x)).collect();
        assert_eq!(f, flips, "#{i}");
        assert_eq!((a.ncfg_low_us, a.post_nstatus_us), (NCFG_US, POST_US), "#{i}");
    }
    // Never the final frames, the ff tail or the whole file.
    assert!(ATTEMPTS.iter().all(|a| a.cut as usize <= FRAME1269_END && (a.cut as usize) < FF_TAIL));
    assert!(MAX_CUT < CYC_FILE_LEN);
    assert!(BUDGET_MS <= 15_000, "{BUDGET_MS} ms");
}

#[test]
fn bytes_sent() {
    let (r, y) = synth();
    assert_eq!(sent_from(0, &r, &y), r.to_vec());
    assert_eq!(sent_from(6, &r, &y), r.to_vec());
    assert_eq!(sent_from(1, &r, &y), y);
    for i in 2..=5 {
        let a = &ATTEMPTS[i];
        let mut want = y[..a.cut as usize].to_vec();
        for f in a.flips {
            want[f.at as usize] ^= f.x;
        }
        let got = sent_from(i, &r, &y);
        assert_eq!(got, want, "#{i}");
        assert_eq!(got.iter().zip(&y).map(|(a, b)| (a ^ b).count_ones()).sum::<u32>(), 1, "#{i}: one bit");
    }
    // byte_at leaves every other offset alone.
    let a = &ATTEMPTS[2];
    assert_eq!(byte_at(a, 0x117f7, 0x55), 0x55);
    assert_eq!(byte_at(a, 0x117f8, 0x55), 0x57);
}

fn rec(code: u8, clk: u32) -> Rec {
    Rec { ran: true, code, clk, end_nstatus_high: true }
}

#[test]
fn gate_never_loads() {
    let mut recs = [rec(RC_DROP, 582); 7];
    assert!(controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
    for r in recs.iter_mut() {
        *r = rec(RC_CLEAN, 596_592);
    }
    assert!(!controls_agree(&recs));
    assert_eq!(pick(&recs), Pick::None);
}

/// The zero-nibble decompressor from wire bit `h` (as tests/sweep6.rs).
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

const FRAME0: usize = 24_688;
const FRAME_BITS: usize = 976;

/// The drop rule of run record section 13 for a failed frame ending at
/// output bit `e`: the group after the first group starting at or after
/// `e`, its mask's wire bit + 3 (e a group boundary) or + 2.
fn frame_drop(gs: &[(usize, usize)], e: usize) -> usize {
    let g_last = gs.iter().rposition(|&(_, o)| o < e).unwrap();
    let boundary = gs[g_last + 1].1 == e;
    gs[g_last + 2].0 + if boundary { 3 } else { 2 }
}

fn read_cyc() -> Option<Vec<u8>> {
    match std::fs::read(CYC) {
        Ok(d) => Some(d),
        _ => {
            eprintln!("skipped: {CYC} is not there");
            None
        }
    }
}

fn posix_cksum(data: &[u8]) -> u32 {
    let mut s = psload::guarded::Cksum::new();
    for &b in data {
        s.update(b);
    }
    s.finish()
}

/// Real: the file is the one the constants were worked out against; the
/// cut points are frame ends; the prefix holds frames 0..1268 whole, each
/// passing its CRC, and nothing of the ff tail; the flipped bits are
/// literals in the blocks the plan names; frames 1200 / 636 give the plan's
/// drop clocks under the section-13 rule.
#[test]
fn real_cut_points_and_flips() {
    let Some(d) = read_cyc() else { return };
    assert_eq!((d.len(), posix_cksum(&d)), (CYC_FILE_LEN, CYC_FILE_CKSUM));
    assert_eq!(u32::from_le_bytes(d[0x15..0x19].try_into().unwrap()), CYC_HDR_BITS);
    assert!(d[FF_TAIL..].iter().all(|&x| x == 0xff) && d[FF_TAIL - 1] != 0xff, "ff tail from {FF_TAIL}");
    let (out, src, gs) = decompress(&d, 344);
    let n_frames = (out.len() - FRAME0 - 288) / FRAME_BITS;
    assert_eq!(n_frames, 1271);
    // Bytes needed for all groups up to frame k's end.
    let bytes_to = |k: usize| {
        let e = FRAME0 + FRAME_BITS * (k + 1);
        let g = gs.iter().rposition(|&(_, o)| o < e).unwrap();
        gs[g + 1].0.div_ceil(8)
    };
    assert_eq!(bytes_to(1268), FRAME1268_END);
    assert_eq!(bytes_to(1269), FRAME1269_END);
    assert_eq!(bytes_to(1270), FF_TAIL);
    // The prefix: frames 0..=1268 complete and passing, frame 1269 not.
    let p = &d[..MAX_CUT];
    let (pout, _, _) = decompress(p, 344);
    assert_eq!(pout.len(), FRAME0 + FRAME_BITS * 1269, "the prefix ends exactly at frame 1268's end");
    for k in 0..1269 {
        let a = FRAME0 + FRAME_BITS * k;
        assert_eq!(crc16_bits(CRC_INIT, pout[a..a + FRAME_BITS].iter().copied()), 0, "frame {k}");
    }
    // The flips: literal bits at these output bits.
    for (at, bit, o) in [(0x117f8usize, 1, 1_196_001usize), (0x8e15, 6, 645_446), (0x79, 4, 696), (0xc2, 1, 1_873)] {
        assert_eq!(src[o], Some(at * 8 + bit), "output bit {o}");
    }
    assert_eq!((1_196_001 - FRAME0) / FRAME_BITS, 1200);
    assert_eq!((645_446 - FRAME0) / FRAME_BITS, 636);
    assert!((632..1264).contains(&696) && out[696], "a 0x80 byte's 1");
    assert!((1264..1264 + 3904).contains(&1_873), "stretched unit 0");
    // Frames 1200 and 636 under the section-13 drop rule.
    let (r, _) = synth();
    for (i, k, want) in [(2, 1200, 573_703), (3, 636, 291_439)] {
        let b = sent_from(i, &r, &d[..CYC_LEN]);
        let (o2, _, g2) = decompress(&b, 344);
        let a = FRAME0 + FRAME_BITS * k;
        assert_ne!(crc16_bits(CRC_INIT, o2[a..a + FRAME_BITS].iter().copied()), 0, "#{i}");
        for j in 0..k {
            let s = FRAME0 + FRAME_BITS * j;
            assert_eq!(crc16_bits(CRC_INIT, o2[s..s + FRAME_BITS].iter().copied()), 0, "#{i} frame {j}");
        }
        assert_eq!(frame_drop(&g2, a + FRAME_BITS), want, "#{i}");
    }
}
