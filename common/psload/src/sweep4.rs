//! `ps-sweep4`: the attempt table of the fourth AG16K PS sweep (the sync
//! test), its edits and its gate (which never picks a full load). Pure, so
//! the host tests and `tools/pinfind/psmodel.py` see exactly what the
//! firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep4.md`.
//!
//! The model under test: the AG16K's PS front end hunts bit-serially for the
//! wire pattern `0 1 0 1 0 1 1 0` (rbf `0x6A` sent LSB first, the Altera
//! Cyclone sync byte), clocks a 216-bit header after it and drops nSTATUS:
//! logged `clk` = (wire index of the first sync bit) + 217. In the real stream
//! that is a false match at wire bit 365 (`.bin` 0x2D..0x2E `6a b7`).
//!
//! Views and the per-bit numbering are those of [`crate::sweep3`]: offsets
//! are the same in the `.bin` and the rbf view, wire bit `k` is bit `k % 8`
//! of rbf byte `k / 8`. Unlike sweep 3 this table also sets bytes by their
//! rbf value ([`Op::SetRbf`], [`Op::XorRbf`]), since the sync byte is
//! defined on the wire.
//!
//! The third source is the head of the Cyclone II stream
//! `fpga/Quartus/output_files/OpenGDEMU.rbf` (bytes `0..CYC_LEN`: 16 x ff and
//! the three 9-byte header copies starting `6A`). It is never written into
//! the repository: the firmware's build reads it from that file
//! (`mcu/netgd/build.rs`), the host tests read the file or skip.
//!
//! # Table format
//!
//! [`ATTEMPTS`] is read by `tools/pinfind/psmodel.py` like sweep 3's: one
//! attempt per line, the fields in this order, plain integer literals.

use crate::sweep3::{self as s3, CUT};
pub use crate::sweep3::{Pick, Rec, Src, CUT_BITS, RC_DROP};

/// Bytes of the Cyclone II stream's head the table uses (`OpenGDEMU.rbf[0..43)`).
pub const CYC_LEN: usize = 43;
/// Where the three header copies start in it (rbf offset, each 9 bytes).
pub const CYC_COPIES: [usize; 3] = [0x10, 0x19, 0x22];
/// The sync byte, rbf view (wire `0 1 0 1 0 1 1 0`).
pub const SYNC_RBF: u8 = 0x6a;

/// One edit of the 1024-byte window (rbf view), applied in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Every byte becomes `fill`.
    Fill { fill: u8 },
    /// Bytes `from..to` become 00.
    Zero { from: u16, to: u16 },
    /// Byte `at` becomes the `.bin` value `bin` (stored bit-reversed).
    SetBin { at: u16, bin: u8 },
    /// Byte `at` becomes the rbf value `rbf` (sent bit 0 first).
    SetRbf { at: u16, rbf: u8 },
    /// Byte `at` (rbf) XOR `x`.
    XorRbf { at: u16, x: u8 },
    /// `n` bytes of `fill` in front of everything; the rest moves up.
    Prefix { fill: u8, n: u16 },
    /// `n` (1..=7) zero bits inserted on the wire before wire bit `bit`.
    InsertBits { bit: u32, n: u8 },
    /// Cyclone II head bytes `from..from+n` copied to `at..` (cut at the
    /// window and at [`CYC_LEN`]).
    PutCyc { at: u16, from: u8, n: u8 },
}

/// One cut attempt (the same fields as sweep 3's, so the firmware and the
/// model treat both alike; every sweep-4 attempt uses the default waits).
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

/// Plan section 3, #0..#15 (offsets: rbf view = `.bin` view).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 16] = [
    Attempt { id: 0, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
    Attempt { id: 1, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x28, to: 0x2c }] },
    Attempt { id: 2, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x2d, to: 0x2e }] },
    Attempt { id: 3, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 64, rbf: 0x6a }] },
    Attempt { id: 4, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 64, rbf: 0x6a }, Op::InsertBits { bit: 512, n: 3 }] },
    Attempt { id: 5, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::SetRbf { at: 64, rbf: 0x6a }] },
    Attempt { id: 6, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 64, rbf: 0xea }] },
    Attempt { id: 7, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 64, rbf: 0x6b }] },
    Attempt { id: 8, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::SetRbf { at: 64, rbf: 0xeb }] },
    Attempt { id: 9, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Zero { from: 43, to: 45 }] },
    Attempt { id: 10, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Zero { from: 43, to: 45 }, Op::XorRbf { at: 0x23, x: 0xff }] },
    Attempt { id: 11, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0xff }, Op::PutCyc { at: 16, from: 16, n: 27 }, Op::Zero { from: 43, to: 45 }, Op::XorRbf { at: 0x1e, x: 0x01 }] },
    Attempt { id: 12, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Fill { fill: 0x00 }, Op::SetRbf { at: 32, rbf: 0x6a }, Op::SetRbf { at: 41, rbf: 0x6a }, Op::SetRbf { at: 50, rbf: 0x6a }] },
    Attempt { id: 13, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Prefix { fill: 0x00, n: 43 }, Op::PutCyc { at: 0, from: 0, n: 43 }] },
    Attempt { id: 14, src: Src::Comp, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::SetBin { at: 0x32, bin: 0x7a }] },
    Attempt { id: 15, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
];

/// Cut attempts; attempt [`FULL`] is the gate's slot, which never loads.
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the gate's slot included (it sends nothing).
pub const N: u32 = N_CUT + 1;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 15];

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        assert!(ATTEMPTS[i].id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        i += 1;
    }
};

/// One edit, in place. `cyc`: the Cyclone II head.
pub fn apply_op(buf: &mut [u8; CUT], op: &Op, cyc: &[u8; CYC_LEN]) {
    match *op {
        Op::Fill { fill } => buf.fill(fill),
        Op::Zero { from, to } => s3::apply_op(buf, &s3::Op::Zero { from, to }),
        Op::SetBin { at, bin } => s3::apply_op(buf, &s3::Op::SetBin { at, bin }),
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
        Op::InsertBits { bit, n } => s3::apply_op(buf, &s3::Op::InsertBits { bit, n }),
        Op::PutCyc { at, from, n } => {
            let (at, from) = (at as usize, from as usize);
            let n = (n as usize).min(CYC_LEN.saturating_sub(from)).min(CUT.saturating_sub(at));
            buf[at..at + n].copy_from_slice(&cyc[from..from + n]);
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
        apply_op(out, op, cyc);
    }
}

/// Both controls dropped at a per-bit sample at the same clock in byte 73
/// (logged in the gate line; it decides nothing).
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    let (a, b) = (&recs[CONTROLS[0]], &recs[CONTROLS[1]]);
    a.ran && b.ran && a.code == RC_DROP && b.code == RC_DROP && a.clk == b.clk && s3::CONTROL_CLOCKS.contains(&a.clk)
}

/// Sweep 4 sends no full load, whatever the attempts did.
pub const fn pick(_recs: &[Rec; ATTEMPTS.len()]) -> Pick {
    Pick::None
}
