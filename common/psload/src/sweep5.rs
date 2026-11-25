//! `ps-sweep5`: the attempt table of the fifth AG16K PS sweep (the
//! decompressor test), its edits and its gate (which never picks a full
//! load). Pure, so the host tests and `tools/pinfind/psmodel.py` see exactly
//! what the firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep5.md`.
//!
//! The model under test (from the sweep-4 run): after the sync byte (wire
//! `0 1 0 1 0 1 1 0`, rbf `0x6A`, first match on the wire) the AG16K reads a
//! 216-bit header, three 72-bit copies each starting with the sync byte. If
//! the copies differ, nSTATUS drops at (first sync bit) + 217. If they agree,
//! the stream after the header goes through an Altera-style zero-nibble
//! decompressor: a 4-bit mask (wire order), then 4 literal bits for every
//! mask bit 1 (a 0 stands for the nibble 0000), 16 output bits per group.
//! The engine errors after 26 groups (416 output bits): logged `clk` = (wire
//! index of the 27th mask's first bit) + 3.
//!
//! Views and the per-bit numbering are those of [`crate::sweep3`]: wire bit
//! `k` is bit `k % 8` of rbf byte `k / 8`; every offset here is an rbf byte.
//!
//! The third source is the head of the Cyclone II stream
//! `fpga/Quartus/output_files/OpenGDEMU.rbf` (bytes `0..CYC_LEN`: 16 x ff,
//! the three 9-byte header copies starting `6A`, then its compressed data).
//! It is never written into the repository: the firmware's build reads it
//! from that file (`mcu/netgd/build.rs`), the host tests read the file or
//! skip.
//!
//! [`Op::PutNib`] compresses the real (stage-0 AGM) stream's head with the
//! zero-nibble scheme ([`nib_compress`]) at run time, from the same bytes
//! the other attempts use.
//!
//! # Table format
//!
//! [`ATTEMPTS`] is read by `tools/pinfind/psmodel.py` like sweep 3's and 4's:
//! one attempt per line, the fields in this order, plain integer literals.

use crate::sweep3::{self as s3, CUT};
pub use crate::sweep3::{Pick, Rec, Src, CUT_BITS, RC_DROP};

/// Bytes of the Cyclone II stream's head the table uses (`OpenGDEMU.rbf[0..1024)`).
pub const CYC_LEN: usize = CUT;
/// Where the three header copies start in it (rbf offset, each 9 bytes).
pub const CYC_COPIES: [usize; 3] = [0x10, 0x19, 0x22];
/// The sync byte, rbf view (wire `0 1 0 1 0 1 1 0`).
pub const SYNC_RBF: u8 = 0x6a;

/// One edit of the 1024-byte window (rbf view), applied in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Every byte becomes `fill`.
    Fill { fill: u8 },
    /// Bytes `from..to` become `fill`.
    Range { from: u16, to: u16, fill: u8 },
    /// Byte `at` becomes the rbf value `rbf` (sent bit 0 first).
    SetRbf { at: u16, rbf: u8 },
    /// Byte `at` (rbf) XOR `x`.
    XorRbf { at: u16, x: u8 },
    /// `n` bytes of `fill` in front of everything; the rest moves up.
    Prefix { fill: u8, n: u16 },
    /// Cyclone II head bytes `from..from+n` copied to `at..` (cut at the
    /// window and at [`CYC_LEN`]).
    PutCyc { at: u16, from: u16, n: u16 },
    /// Bytes `at..` become the real stream (from its byte 0) compressed
    /// with [`nib_compress`]; the rest of the window, if the source runs
    /// out, 00 (= zero groups).
    PutNib { at: u16 },
}

/// One cut attempt (the same fields as sweep 3's, so the firmware and the
/// model treat both alike; every sweep-5 attempt uses the default waits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: u8,
    pub src: Src,
    pub ncfg_low_us: u32,
    pub post_nstatus_us: u32,
    pub ops: &'static [Op],
}

pub const NCFG_US: u32 = s3::NCFG_US;
pub const POST_US: u32 = s3::POST_US;
const _: () = assert!(NCFG_US == 1_000 && POST_US == 50, "the table below spells these out");

/// Plan section 3, #0..#19 (offsets: rbf view). C = ff x16 + the Cyclone II
/// header copies (head bytes 16..43, header ends at wire bit 344); Z = 00
/// with [6A + 00 x8] x3 at byte 32 (header ends at bit 472).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 20] = [
    Attempt { id: 0, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
    Attempt { id: 1, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 45, fill: 0x00 }] },
    Attempt { id: 2, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Prefix { fill: 0x00, n: 43 }, Op::PutCyc { at: 0, from: 0, n: 43 }] },
    Attempt { id: 3, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::Range { from: 59, to: 1024, fill: 0xff }] },
    Attempt { id: 4, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::Range { from: 0, to: 16, fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }] },
    Attempt { id: 5, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xf1 }, Op::Range { from: 0, to: 16, fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }] },
    Attempt { id: 6, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xf8 }, Op::Range { from: 0, to: 16, fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }] },
    Attempt { id: 7, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::Range { from: 59, to: 64, fill: 0xff }] },
    Attempt { id: 8, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x0f }] },
    Attempt { id: 9, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x69 }] },
    Attempt { id: 10, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x96 }] },
    Attempt { id: 11, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 34, rbf: 0x6a }, Op::SetRbf { at: 43, rbf: 0x6a }, Op::SetRbf { at: 52, rbf: 0x6a }] },
    Attempt { id: 12, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }] },
    Attempt { id: 13, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x2c, x: 0x10 }] },
    Attempt { id: 14, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x60, x: 0x10 }] },
    Attempt { id: 15, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 45, fill: 0x00 }, Op::Range { from: 17, to: 21, fill: 0x00 }, Op::Range { from: 26, to: 30, fill: 0x00 }, Op::Range { from: 35, to: 39, fill: 0x00 }] },
    Attempt { id: 16, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 45, fill: 0x00 }, Op::Range { from: 17, to: 21, fill: 0xff }, Op::Range { from: 26, to: 30, fill: 0xff }, Op::Range { from: 35, to: 39, fill: 0xff }] },
    Attempt { id: 17, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Range { from: 0, to: 16, fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::PutNib { at: 43 }] },
    Attempt { id: 18, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::PutNib { at: 59 }] },
    Attempt { id: 19, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
];

/// Cut attempts; attempt [`FULL`] is the gate's slot, which never loads.
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the gate's slot included (it sends nothing).
pub const N: u32 = N_CUT + 1;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 19];

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        assert!(ATTEMPTS[i].id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        i += 1;
    }
};

/// Zero-nibble compression of `src` (wire order) into `dst`, which is
/// cleared first: per 16 source bits (two bytes; nibble `j` = bits
/// `4j..4j+4` on the wire, the low nibble of each byte first) a 4-bit mask
/// (bit `j` set = nibble `j` is not 0000), then the nonzero nibbles in
/// order. Nibbles are packed low half first, so they go out in that order.
/// Stops when `dst` is full (a cut group is cut) or `src` is used up (an odd
/// last byte counts as a group with a zero second byte). Returns the source
/// bytes used (whole groups that fit; a partly written group not counted).
pub fn nib_compress(src: &[u8], dst: &mut [u8]) -> usize {
    dst.fill(0);
    let cap = dst.len() * 2;
    let mut k = 0usize; // nibbles written
    let put = |dst: &mut [u8], k: &mut usize, v: u8| -> bool {
        if *k >= cap {
            return false;
        }
        dst[*k / 2] |= (v & 15) << (4 * (*k % 2));
        *k += 1;
        true
    };
    let mut used = 0;
    let mut g = 0;
    while 2 * g < src.len() {
        let lo = src[2 * g];
        let hi = if 2 * g + 1 < src.len() { src[2 * g + 1] } else { 0 };
        let nib = [lo & 15, lo >> 4, hi & 15, hi >> 4];
        let mut mask = 0u8;
        for (j, &n) in nib.iter().enumerate() {
            if n != 0 {
                mask |= 1 << j;
            }
        }
        if !put(dst, &mut k, mask) {
            return used;
        }
        for &n in nib.iter() {
            if n != 0 && !put(dst, &mut k, n) {
                return used;
            }
        }
        used = (2 * g + 2).min(src.len());
        g += 1;
    }
    used
}

/// One edit, in place. `real`: the real stream's head (for [`Op::PutNib`]),
/// `cyc`: the Cyclone II head.
pub fn apply_op(buf: &mut [u8; CUT], op: &Op, real: &[u8; CUT], cyc: &[u8; CYC_LEN]) {
    match *op {
        Op::Fill { fill } => buf.fill(fill),
        Op::Range { from, to, fill } => {
            let (a, b) = ((from as usize).min(CUT), (to as usize).min(CUT));
            if a < b {
                buf[a..b].fill(fill);
            }
        }
        Op::SetRbf { at, rbf } => {
            if (at as usize) < CUT {
                buf[at as usize] = rbf;
            }
        }
        Op::XorRbf { at, x } => {
            if (at as usize) < CUT {
                buf[at as usize] ^= x;
            }
        }
        Op::Prefix { fill, n } => s3::apply_op(buf, &s3::Op::Prefix { fill, n }),
        Op::PutCyc { at, from, n } => {
            let (at, from) = (at as usize, from as usize);
            let n = (n as usize).min(CYC_LEN.saturating_sub(from)).min(CUT.saturating_sub(at));
            buf[at..at + n].copy_from_slice(&cyc[from..from + n]);
        }
        Op::PutNib { at } => {
            let at = (at as usize).min(CUT);
            nib_compress(real, &mut buf[at..]);
        }
    }
}

/// The bytes attempt `a` sends: its source's first [`CUT`] bytes, edited.
pub fn build(a: &Attempt, real: &[u8; CUT], comp: &[u8; CUT], cyc: &[u8; CYC_LEN], out: &mut [u8; CUT]) {
    out.copy_from_slice(match a.src {
        Src::Real => real,
        Src::Comp => comp,
    });
    for op in a.ops {
        apply_op(out, op, real, cyc);
    }
}

/// Both controls dropped at a per-bit sample at the same clock in byte 73
/// (logged in the gate line; it decides nothing).
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    let (a, b) = (&recs[CONTROLS[0]], &recs[CONTROLS[1]]);
    a.ran && b.ran && a.code == RC_DROP && b.code == RC_DROP && a.clk == b.clk && s3::CONTROL_CLOCKS.contains(&a.clk)
}

/// Sweep 5 sends no full load, whatever the attempts did.
pub const fn pick(_recs: &[Rec; ATTEMPTS.len()]) -> Pick {
    Pick::None
}
