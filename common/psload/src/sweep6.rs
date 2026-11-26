//! `ps-sweep6`: the attempt table of the sixth AG16K PS sweep (the frame /
//! CRC test), its edits and its gate (which never picks a full load). Pure,
//! so the host tests and `tools/pinfind/psmodel.py` see exactly what the
//! firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep6.md`.
//!
//! The model under test (sweep 5 and the decompressed Cyclone II stream,
//! EP2C5): after the 216-bit header the zero-nibble decompressor of
//! [`crate::sweep5`] gives 32 zeros, 256 ones, block 1 (output bits 288..632:
//! 41 bytes of data and a CRC-16), 0x80 x 79 (632..1264), six 3,904-bit units
//! (1264..24,688; each a 976-bit frame with every byte written 4 times), then
//! 976-bit frames (from output bit 24,688), each ending in a CRC-16:
//! polynomial 0x8005, first output bit = highest degree, register preset so
//! that data + CRC leaves 0 (augmented form: 0xCCE8; direct form: 0x2A7F).
//! A failed check drops nSTATUS at the mask two groups after the group that
//! holds the CRC's last bit, + 2 (sweep 5 #14: 942), or + 3 when the block
//! ends exactly on a group boundary (frames: sweep 6 #2 17887, #3 16511).
//! (Sweep 6 #7 showed that 632..24,688 is not CRC-free: 3294.)
//!
//! Views and the per-bit numbering are those of [`crate::sweep3`]: wire bit
//! `k` is bit `k % 8` of rbf byte `k / 8`; every offset here is an rbf byte.
//!
//! The Cyclone II source is the head of `fpga/Quartus/output_files/
//! OpenGDEMU.rbf`, here [`CYC_LEN`] bytes (the first eight CRC frames, 25..32). It is
//! never written into the repository: the firmware's build reads it from
//! that file (`mcu/netgd/build.rs`), the host tests read the file or skip.
//!
//! Unlike sweeps 3-5 each attempt has its own length ([`Attempt::cut`]): 1024
//! bytes, or up to [`MAX_CUT`] for the attempts that send nothing but the
//! genuine Cyclone II head with single bits flipped (checked at compile
//! time). [`MAX_CUT`] x 8 is far below the 597,480 bits the header announces,
//! so CONF_DONE cannot rise.
//!
//! # Table format
//!
//! [`ATTEMPTS`] is read by `tools/pinfind/psmodel.py` (`parse_table6`): one
//! attempt per line, the fields in this order, plain integer literals.

use crate::sweep3::{self as s3, CUT};
pub use crate::sweep3::{Pick, Rec, Src, RC_DROP};

/// The longest attempt (bytes): 18,432 clocks, the first eight CRC frames
/// of the Cyclone II stream and their checks. 3.1 % of its 74,685 bytes.
pub const MAX_CUT: usize = 2304;
/// Bytes of the Cyclone II stream's head the table uses (`OpenGDEMU.rbf[0..2304)`).
pub const CYC_LEN: usize = MAX_CUT;
/// Where the three header copies start in it (rbf offset, each 9 bytes).
pub const CYC_COPIES: [usize; 3] = [0x10, 0x19, 0x22];
/// The sync byte, rbf view (wire `0 1 0 1 0 1 1 0`).
pub const SYNC_RBF: u8 = 0x6a;
/// The bit length the Cyclone II header announces (bytes 5..9 of a copy,
/// little endian): 74,685 bytes.
pub const CYC_HDR_BITS: u32 = 597_480;
const _: () = assert!(MAX_CUT * 8 * 30 < CYC_HDR_BITS as usize, "far below the announced length");
const _: () = assert!(MAX_CUT * 100 <= 74_685 * 6, "at most 6 % of the file");

/// One edit of the window (rbf view), applied in order.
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
    /// Cyclone II head bytes `from..from+n` copied to `at..` (cut at the
    /// window and at [`CYC_LEN`]).
    PutCyc { at: u16, from: u16, n: u16 },
}

/// One cut attempt: sweep 3's fields and the number of bytes sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: u8,
    pub src: Src,
    pub ncfg_low_us: u32,
    pub post_nstatus_us: u32,
    /// Bytes sent (1024, or more only for a genuine head, see the module).
    pub cut: u16,
    pub ops: &'static [Op],
}

pub const NCFG_US: u32 = s3::NCFG_US;
pub const POST_US: u32 = s3::POST_US;
const _: () = assert!(NCFG_US == 1_000 && POST_US == 50, "the table below spells these out");

/// Plan section 3, #0..#20 (offsets: rbf view). C = ff x16 + the Cyclone II
/// header copies (head bytes 16..43, header ends at wire bit 344); Z = 00
/// with [6A + 00 x8] x3 at byte 32 (header ends at bit 472). The flipped
/// bits of #2..#7 are literal bits (output bit in brackets): #2 0x8a5 bit 3
/// (30,047, frame 30's data), #3 0x80d bit 0 (25,648, frame 25's CRC), #4
/// 0x55 bit 0 (304, the first literal of block 1), #5 0x71 bit 4 (616,
/// block 1's CRC), #6 0x6f bit 4 (592), #7 0x8b bit 4 (888, a 0x80 byte: 3294 measured).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 21] = [
    Attempt { id: 0, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[] },
    Attempt { id: 1, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, ops: &[Op::PutCyc { at: 0, from: 0, n: 2304 }] },
    Attempt { id: 2, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, ops: &[Op::PutCyc { at: 0, from: 0, n: 2304 }, Op::XorRbf { at: 0x8a5, x: 0x08 }] },
    Attempt { id: 3, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, ops: &[Op::PutCyc { at: 0, from: 0, n: 2304 }, Op::XorRbf { at: 0x80d, x: 0x01 }] },
    Attempt { id: 4, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x55, x: 0x01 }] },
    Attempt { id: 5, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x71, x: 0x10 }] },
    Attempt { id: 6, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x6f, x: 0x10 }] },
    Attempt { id: 7, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::XorRbf { at: 0x8b, x: 0x10 }] },
    Attempt { id: 8, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 51, fill: 0x00 }] },
    Attempt { id: 9, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 67, fill: 0x00 }] },
    Attempt { id: 10, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x1f }, Op::SetRbf { at: 60, rbf: 0x11 }, Op::SetRbf { at: 61, rbf: 0x01 }] },
    Attempt { id: 11, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x11 }] },
    Attempt { id: 12, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x01 }] },
    Attempt { id: 13, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::Range { from: 59, to: 69, fill: 0xff }] },
    Attempt { id: 14, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::Range { from: 59, to: 74, fill: 0xff }] },
    Attempt { id: 15, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::PutCyc { at: 0, from: 0, n: 1024 }, Op::SetRbf { at: 0x11, rbf: 0xd7 }, Op::SetRbf { at: 0x1a, rbf: 0xd7 }, Op::SetRbf { at: 0x23, rbf: 0xd7 }] },
    Attempt { id: 16, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 45, fill: 0x00 }, Op::SetRbf { at: 0x14, rbf: 0xff }, Op::SetRbf { at: 0x1d, rbf: 0xff }, Op::SetRbf { at: 0x26, rbf: 0xff }] },
    Attempt { id: 17, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Range { from: 43, to: 45, fill: 0x00 }, Op::SetRbf { at: 0x13, rbf: 0xff }, Op::SetRbf { at: 0x1c, rbf: 0xff }, Op::SetRbf { at: 0x25, rbf: 0xff }] },
    Attempt { id: 18, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::Range { from: 59, to: 64, fill: 0xff }] },
    Attempt { id: 19, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }, Op::SetRbf { at: 59, rbf: 0x69 }] },
    Attempt { id: 20, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, ops: &[] },
];

/// Cut attempts; attempt [`FULL`] is the gate's slot, which never loads.
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the gate's slot included (it sends nothing).
pub const N: u32 = N_CUT + 1;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 20];

/// Whether `a` may be longer than [`CUT`]: its first edit copies the
/// genuine head over the whole length from byte 0, and every other edit
/// flips bits (XorRbf).
pub const fn genuine_only(a: &Attempt) -> bool {
    if a.ops.is_empty() {
        return false;
    }
    match a.ops[0] {
        Op::PutCyc { at: 0, from: 0, n } if n >= a.cut => {}
        _ => return false,
    }
    let mut i = 1;
    while i < a.ops.len() {
        if !matches!(a.ops[i], Op::XorRbf { .. }) {
            return false;
        }
        i += 1;
    }
    true
}

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        let a = &ATTEMPTS[i];
        assert!(a.id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        assert!(a.cut as usize <= MAX_CUT && a.cut as usize >= CUT, "cut: 1024..=MAX_CUT");
        assert!(a.cut as usize == CUT || genuine_only(a), "only a genuine head goes past 1024 bytes");
        i += 1;
    }
};

/// One edit, in place (the whole [`MAX_CUT`] window; only `cut` bytes go out).
pub fn apply_op(buf: &mut [u8; MAX_CUT], op: &Op, cyc: &[u8; CYC_LEN]) {
    match *op {
        Op::Fill { fill } => buf.fill(fill),
        Op::Range { from, to, fill } => {
            let (a, b) = ((from as usize).min(MAX_CUT), (to as usize).min(MAX_CUT));
            if a < b {
                buf[a..b].fill(fill);
            }
        }
        Op::SetRbf { at, rbf } => {
            if (at as usize) < MAX_CUT {
                buf[at as usize] = rbf;
            }
        }
        Op::XorRbf { at, x } => {
            if (at as usize) < MAX_CUT {
                buf[at as usize] ^= x;
            }
        }
        Op::PutCyc { at, from, n } => {
            let (at, from) = (at as usize, from as usize);
            let n = (n as usize).min(CYC_LEN.saturating_sub(from)).min(MAX_CUT.saturating_sub(at));
            buf[at..at + n].copy_from_slice(&cyc[from..from + n]);
        }
    }
}

/// The bytes attempt `a` sends (`out[..a.cut]`): its source's first [`CUT`]
/// bytes (the rest of the window 00), edited.
pub fn build(a: &Attempt, real: &[u8; CUT], comp: &[u8; CUT], cyc: &[u8; CYC_LEN], out: &mut [u8; MAX_CUT]) {
    out.fill(0);
    out[..CUT].copy_from_slice(match a.src {
        Src::Real => real,
        Src::Comp => comp,
    });
    for op in a.ops {
        apply_op(out, op, cyc);
    }
}

/// Both controls dropped at a per-bit sample at the same clock in byte 73
/// (logged in the gate line; it decides nothing).
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    let (a, b) = (&recs[CONTROLS[0]], &recs[CONTROLS[1]]);
    a.ran && b.ran && a.code == RC_DROP && b.code == RC_DROP && a.clk == b.clk && s3::CONTROL_CLOCKS.contains(&a.clk)
}

/// Sweep 6 sends no full load, whatever the attempts did.
pub const fn pick(_recs: &[Rec; ATTEMPTS.len()]) -> Pick {
    Pick::None
}

/// The CRC-16 step of the model (polynomial 0x8005, direct form, output
/// bits in order): the register after `bits` from `init`.
pub fn crc16_bits(init: u16, bits: impl IntoIterator<Item = bool>) -> u16 {
    let mut r = init;
    for b in bits {
        let top = r >> 15 != 0;
        r <<= 1;
        if top ^ b {
            r ^= 0x8005;
        }
    }
    r
}

/// The direct-form preset that leaves 0 after data + CRC (= the augmented
/// form's 0xCCE8).
pub const CRC_INIT: u16 = 0x2a7f;
