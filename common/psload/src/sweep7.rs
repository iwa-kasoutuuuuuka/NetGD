//! `ps-sweep7`: the attempt table of the seventh AG16K PS sweep (the genuine
//! Cyclone II stream almost to its end), its byte rule and its gate (which
//! never picks a full load). Pure, so the host tests and
//! `tools/pinfind/psmodel.py` see exactly what the firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep7.md`.
//!
//! Sweep 6 showed that the chip checks the EP2C5 stream's CRC frames like
//! an EP2C5 (frames 25..32 accepted, single flipped bits caught). This sweep
//! sends the genuine `fpga/Quartus/output_files/OpenGDEMU.rbf` (74,685 bytes,
//! POSIX cksum [`CYC_FILE_CKSUM`]) up to the end of frame 1268 of its 1,271
//! (byte [`FRAME1268_END`]), so the chip sees 99.85 % of the stream but never
//! frames 1269 / 1270 nor the trailing 1 x 288 (wire: ff x 45 from byte
//! [`FF_TAIL`]): CONF_DONE cannot rise. Some attempts flip one bit (a
//! literal) to test the frame / CRC model far into the stream.
//!
//! The firmware embeds only `OpenGDEMU.rbf[0..MAX_CUT)` (build.rs, LZMA in
//! flash, never committed): the bytes past [`MAX_CUT`] are not in the image
//! at all. The compile-time checks below keep every attempt inside that
//! prefix and the prefix short of frame 1269's end, the trailing ff run and
//! the file's end.
//!
//! Offsets: rbf bytes (wire bit `k` is bit `k % 8` of byte `k / 8`, as in
//! [`crate::sweep3`]). The frame layout and the drop rule are psmodel's
//! (`crc_predict`; run record sections 12 and 13).
//!
//! # Table format
//!
//! [`ATTEMPTS`] is read by `tools/pinfind/psmodel.py` (`parse_table7`): one
//! attempt per line, the fields in this order, plain integer literals.

use crate::sweep3::{self as s3, CUT};
pub use crate::sweep3::{Pick, Rec, RC_DROP};

/// OpenGDEMU.rbf, the file every offset here was worked out against.
pub const CYC_FILE_LEN: usize = 74_685;
/// Its POSIX `cksum` (build.rs refuses any other file).
pub const CYC_FILE_CKSUM: u32 = 468_522_095;
/// The bit length its header announces (= [`CYC_FILE_LEN`] x 8).
pub const CYC_HDR_BITS: u32 = 597_480;
/// Bytes up to the end of frame 1268 (output bit 1,263,232; its last group
/// ends at wire bit 596,592, a byte boundary).
pub const FRAME1268_END: usize = 74_574;
/// Bytes up to the end of frame 1269 (output 1,264,208, wire 596,856).
pub const FRAME1269_END: usize = 74_607;
/// Where the trailing ff run (the 1 x 288 after frame 1270) starts; it runs
/// to the end of the file (45 bytes).
pub const FF_TAIL: usize = 74_640;

/// Which bytes an attempt sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src7 {
    /// The AG16K stage-0 stream's first [`CUT`] bytes (sweep 6's control,
    /// built in the RAM window).
    Real,
    /// The genuine Cyclone II stream from its first byte, straight from the
    /// LZMA prefix, with [`Attempt::flips`] applied.
    Cyc,
}

/// Byte `at` (rbf) XOR `x` (one bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flip {
    pub at: u32,
    pub x: u8,
}

/// One cut attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: u8,
    pub src: Src7,
    pub ncfg_low_us: u32,
    pub post_nstatus_us: u32,
    /// Bytes sent.
    pub cut: u32,
    /// `Cyc` only: single-bit flips, in increasing `at`.
    pub flips: &'static [Flip],
}

pub const NCFG_US: u32 = s3::NCFG_US;
pub const POST_US: u32 = s3::POST_US;
const _: () = assert!(NCFG_US == 1_000 && POST_US == 50, "the table below spells these out");

/// Plan section 3, #0..#6. Flipped bits (all literals; output bit, block):
/// #2 0x117f8 bit 1 (1,196,001, frame 1200's data), #3 0x8e15 bit 6
/// (645,446, frame 636), #4 0x79 bit 4 (696, the 0x80 run), #5 0xc2 bit 1
/// (1,873, stretched unit 0, copy 0).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 7] = [
    Attempt { id: 0, src: Src7::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[] },
    Attempt { id: 1, src: Src7::Cyc, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 74_574, flips: &[] },
    Attempt { id: 2, src: Src7::Cyc, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 74_574, flips: &[Flip { at: 0x117f8, x: 0x02 }] },
    Attempt { id: 3, src: Src7::Cyc, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 74_574, flips: &[Flip { at: 0x8e15, x: 0x40 }] },
    Attempt { id: 4, src: Src7::Cyc, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[Flip { at: 0x79, x: 0x10 }] },
    Attempt { id: 5, src: Src7::Cyc, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[Flip { at: 0xc2, x: 0x02 }] },
    Attempt { id: 6, src: Src7::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[] },
];

/// Cut attempts; attempt [`FULL`] is the gate's slot, which never loads.
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the gate's slot included (it sends nothing).
pub const N: u32 = N_CUT + 1;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 6];

/// The longest attempt, in bytes: the length of the embedded prefix.
pub const MAX_CUT: usize = {
    let mut m = 0;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        if ATTEMPTS[i].cut as usize > m {
            m = ATTEMPTS[i].cut as usize;
        }
        i += 1;
    }
    m
};
/// Bytes of OpenGDEMU.rbf the firmware embeds (`[0..CYC_LEN)`).
pub const CYC_LEN: usize = MAX_CUT;

// Never the final frames: at most the end of frame 1269, short of the ff
// tail and of the file, by a margin.
const _: () = assert!(CYC_HDR_BITS as usize == CYC_FILE_LEN * 8);
const _: () = assert!(FRAME1268_END < FRAME1269_END && FRAME1269_END < FF_TAIL && FF_TAIL < CYC_FILE_LEN);
const _: () = assert!(MAX_CUT <= FRAME1269_END, "an attempt would reach past the end of frame 1269");
const _: () = assert!(MAX_CUT < FF_TAIL, "an attempt would send the trailing ff run");
const _: () = assert!(MAX_CUT < CYC_FILE_LEN, "an attempt would send the whole file");
const _: () = assert!(MAX_CUT == FRAME1268_END, "the plan cuts at frame 1268's end");

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        let a = &ATTEMPTS[i];
        assert!(a.id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        assert!(a.ncfg_low_us == NCFG_US && a.post_nstatus_us == POST_US, "default waits only");
        assert!(a.cut as usize >= CUT && a.cut as usize <= CYC_LEN, "cut: 1024..=CYC_LEN");
        match a.src {
            Src7::Real => assert!(a.cut as usize == CUT && a.flips.is_empty(), "a control is 1024 plain bytes"),
            Src7::Cyc => {}
        }
        let mut k = 0;
        while k < a.flips.len() {
            let f = a.flips[k];
            assert!(f.x.count_ones() == 1, "one bit per flip");
            assert!((f.at as usize) < a.cut as usize, "a flip inside the attempt");
            assert!(k == 0 || a.flips[k - 1].at < f.at, "flips in increasing order");
            k += 1;
        }
        i += 1;
    }
};

/// Bit time the run's length is budgeted with (sweep 6: 2.93 us a bit over
/// whole bytes; the denser LZMA of this stream costs more per byte).
pub const BUDGET_NS_PER_BIT: u64 = 4_000;
/// Per attempt: handshake, line samples, the reset between attempts, the
/// post-failure watch (~60 ms at most) and the logging, generously.
pub const BUDGET_ATTEMPT_MS: u64 = 100;
/// The whole sweep's budget at [`BUDGET_NS_PER_BIT`], in ms.
pub const BUDGET_MS: u64 = {
    let mut bits = 0u64;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        bits += ATTEMPTS[i].cut as u64 * 8;
        i += 1;
    }
    bits * BUDGET_NS_PER_BIT / 1_000_000 + ATTEMPTS.len() as u64 * BUDGET_ATTEMPT_MS
};
/// Well inside the pin-finder's 30 s load limit.
const _: () = assert!(BUDGET_MS <= 15_000, "the sweep must stay well under 30 s");

/// The byte attempt `a` sends at offset `i` of its source (`Cyc`: with its
/// flips; `Real`: unchanged). The firmware's source and the tests use this.
#[inline(always)]
pub fn byte_at(a: &Attempt, i: u32, b: u8) -> u8 {
    flip(a.flips, i, b)
}

/// Byte `b` at offset `i` with `flips` applied (the firmware's per-byte step).
#[inline(always)]
pub fn flip(flips: &[Flip], i: u32, b: u8) -> u8 {
    let mut b = b;
    for f in flips {
        if f.at == i {
            b ^= f.x;
        }
    }
    b
}

/// The bytes attempt `a` sends (host side; the firmware streams them: `Real`
/// straight from the AG16K stream's LZMA, `Cyc` from the Cyclone II prefix
/// through [`byte_at`]), from the AG16K head `real` or a Cyclone II prefix
/// `cyc` of at least `a.cut` bytes. Returns `a.cut`.
pub fn sent(a: &Attempt, real: &[u8; CUT], cyc: &[u8], out: &mut [u8]) -> usize {
    let n = a.cut as usize;
    match a.src {
        Src7::Real => out[..CUT].copy_from_slice(real),
        Src7::Cyc => {
            for (i, o) in out[..n].iter_mut().enumerate() {
                *o = byte_at(a, i as u32, cyc[i]);
            }
        }
    }
    n
}

/// Both controls dropped at a per-bit sample at the same clock in byte 73
/// (logged in the gate line; it decides nothing).
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    let (a, b) = (&recs[CONTROLS[0]], &recs[CONTROLS[1]]);
    a.ran && b.ran && a.code == RC_DROP && b.code == RC_DROP && a.clk == b.clk && s3::CONTROL_CLOCKS.contains(&a.clk)
}

/// Sweep 7 sends no full load, whatever the attempts did.
pub const fn pick(_recs: &[Rec; ATTEMPTS.len()]) -> Pick {
    Pick::None
}

/// Result code of an attempt the CONF_DONE guard stopped (PB1 read high:
/// DCLK stopped, nCONFIG sunk at once, the sweep ended). Unused by
/// sweeps 3..6 (between `RC_TRIPPED` 8 and `RC_GUARD` 10).
pub const RC_CONFDONE_TRIP: u8 = 9;
const _: () = assert!(RC_CONFDONE_TRIP == s3::RC_TRIPPED + 1 && RC_CONFDONE_TRIP + 1 == s3::RC_GUARD);
