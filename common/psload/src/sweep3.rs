//! `ps-sweep3`: the attempt table of the third AG16K PS sweep, the byte
//! operations it is built from, the result codes of its log, and the gate of
//! the one full load. Pure, so the host tests and `tools/pinfind/psmodel.py`
//! see exactly what the firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep3.md` section 4.
//!
//! # Views
//!
//! The firmware streams the `.rbf`: each byte is Supra's `.bin` byte with its
//! bits reversed, and goes on DATA0 bit 0 first. So the wire carries the
//! `.bin` bytes MSB first, and
//!
//! * byte offsets are the same in both views (the plan's table is in the
//!   `.bin` view; a zero byte, `00` and `ff` are the same in both);
//! * the only view-dependent operation is setting a byte to a value:
//!   [`Op::SetBin`] takes the `.bin` value and stores its bit-reverse;
//! * wire bit `k` (0-based, in sending order) is bit `k % 8` of rbf byte
//!   `k / 8` (= bit `7 - k % 8` of `.bin` byte `k / 8`). [`Op::InsertBits`]
//!   counts in wire bits.
//!
//! # Table format
//!
//! [`ATTEMPTS`] is also read by `tools/pinfind/psmodel.py` (a regular
//! expression over this file): keep one attempt per line, the fields in this
//! order, and plain integer literals.

use crate::guarded::GuardedError;
use crate::{LoadStats, PsError};

/// Bytes per cut attempt. The real stream drops before byte 73.
pub const CUT: usize = 1024;
/// Wire bits per cut attempt.
pub const CUT_BITS: u32 = CUT as u32 * 8;

/// Where an attempt's bytes come from (both: the first [`CUT`] bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Src {
    /// The stage-0 `.rbf` (f377fe36..., uncompressed, 552,352 bytes).
    Real,
    /// The same design with Supra's compression on (7b42e69a..., 272,727
    /// bytes): the alternate source.
    Comp,
}

/// One edit of the 1024-byte window, applied in order to the source's first
/// [`CUT`] bytes (rbf view). Whatever an edit pushes past [`CUT`] is lost;
/// nothing is read from beyond it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Bytes `from..to` become 00 (`to` is cut to [`CUT`]).
    Zero { from: u16, to: u16 },
    /// Byte `at` becomes the `.bin` value `bin` (stored bit-reversed).
    SetBin { at: u16, bin: u8 },
    /// Keep bytes `..at`, the rest 00 (the plan's "R[0..at) + Z").
    Cut { at: u16 },
    /// `n` bytes of `fill` inserted before byte `at`; the rest moves up.
    InsertBytes { at: u16, n: u16, fill: u8 },
    /// `n` bytes of `fill` in front of everything (`InsertBytes` at 0).
    Prefix { fill: u8, n: u16 },
    /// `n` (1..=7) zero bits inserted on the wire before wire bit `bit`; every
    /// later bit moves `n` places later (a carry shift across the bytes).
    InsertBits { bit: u32, n: u8 },
    /// The four bytes of every 32-bit word (offsets 4k..4k+3) in reverse order.
    ReverseWords,
}

/// One cut attempt: source, the two waits, and the edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: u8,
    pub src: Src,
    /// nCONFIG low time of the handshake.
    pub ncfg_low_us: u32,
    /// From DCLK / DATA0 enabled (nSTATUS seen high, then the 8 line samples)
    /// to the first DCLK.
    pub post_nstatus_us: u32,
    pub ops: &'static [Op],
}

/// The AG16K profile's own waits (attempts with no special timing).
pub const NCFG_US: u32 = crate::AG16K.ncfg_low_us;
pub const POST_US: u32 = crate::AG16K.post_nstatus_us;
const _: () = assert!(NCFG_US == 1_000 && POST_US == 50, "the table below spells these out");

/// Plan section 4, #0..#22 (offsets in the `.bin` view = rbf view).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 23] = [
    Attempt { id: 0, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
    Attempt { id: 1, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 5_000, ops: &[] },
    Attempt { id: 2, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 100_000, ops: &[] },
    Attempt { id: 3, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 1_000_000, ops: &[] },
    Attempt { id: 4, src: Src::Real, ncfg_low_us: 100_000, post_nstatus_us: 100_000, ops: &[] },
    Attempt { id: 5, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Cut { at: 0x30 }, Op::InsertBytes { at: 0x20, n: 32, fill: 0x00 }] },
    Attempt { id: 6, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::InsertBytes { at: 0x20, n: 40, fill: 0x00 }] },
    Attempt { id: 7, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x20, to: 0x28 }] },
    Attempt { id: 8, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Cut { at: 0x24 }] },
    Attempt { id: 9, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Cut { at: 0x28 }] },
    Attempt { id: 10, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Cut { at: 0x2c }] },
    Attempt { id: 11, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x00, to: 0x20 }] },
    Attempt { id: 12, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x08, to: 0x0c }] },
    Attempt { id: 13, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Zero { from: 0x00, to: 0x08 }] },
    Attempt { id: 14, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::SetBin { at: 0x18, bin: 0x80 }] },
    Attempt { id: 15, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Prefix { fill: 0x00, n: 896 }] },
    Attempt { id: 16, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::Prefix { fill: 0xff, n: 896 }] },
    Attempt { id: 17, src: Src::Comp, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
    Attempt { id: 18, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::InsertBits { bit: 0, n: 1 }] },
    Attempt { id: 19, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::InsertBits { bit: 256, n: 5 }] },
    Attempt { id: 20, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[Op::ReverseWords] },
    Attempt { id: 21, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 5_000, ops: &[Op::Zero { from: 0x20, to: 0x28 }] },
    Attempt { id: 22, src: Src::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, ops: &[] },
];

/// Cut attempts; the full load is attempt [`FULL`] (the last of the sweep).
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the gated full load included.
pub const N: u32 = N_CUT + 1;

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        assert!(ATTEMPTS[i].id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        i += 1;
    }
};

#[inline]
fn get_bit(buf: &[u8; CUT], k: u32) -> bool {
    buf[(k >> 3) as usize] >> (k & 7) & 1 != 0
}

#[inline]
fn set_bit(buf: &mut [u8; CUT], k: u32, v: bool) {
    let (i, m) = ((k >> 3) as usize, 1u8 << (k & 7));
    if v {
        buf[i] |= m;
    } else {
        buf[i] &= !m;
    }
}

fn insert_bytes(buf: &mut [u8; CUT], at: usize, n: usize, fill: u8) {
    let at = at.min(CUT);
    let n = n.min(CUT - at);
    buf.copy_within(at..CUT - n, at + n);
    buf[at..at + n].fill(fill);
}

/// One edit, in place.
pub fn apply_op(buf: &mut [u8; CUT], op: &Op) {
    match *op {
        Op::Zero { from, to } => {
            let (a, b) = ((from as usize).min(CUT), (to as usize).min(CUT));
            if a < b {
                buf[a..b].fill(0);
            }
        }
        Op::SetBin { at, bin } => {
            if (at as usize) < CUT {
                buf[at as usize] = bin.reverse_bits();
            }
        }
        Op::Cut { at } => buf[(at as usize).min(CUT)..].fill(0),
        Op::InsertBytes { at, n, fill } => insert_bytes(buf, at as usize, n as usize, fill),
        Op::Prefix { fill, n } => insert_bytes(buf, 0, n as usize, fill),
        Op::InsertBits { bit, n } => {
            let n = (n as u32).min(7);
            // From the end down, so every bit is read before it is written.
            let mut k = CUT_BITS;
            while k > bit {
                k -= 1;
                let v = k >= bit + n && get_bit(buf, k - n);
                set_bit(buf, k, v);
            }
        }
        Op::ReverseWords => {
            for w in buf.chunks_exact_mut(4) {
                w.reverse();
            }
        }
    }
}

/// The bytes attempt `a` sends: its source's first [`CUT`] bytes, edited.
pub fn build(a: &Attempt, real: &[u8; CUT], comp: &[u8; CUT], out: &mut [u8; CUT]) {
    out.copy_from_slice(match a.src {
        Src::Real => real,
        Src::Comp => comp,
    });
    for op in a.ops {
        apply_op(out, op);
    }
}

// ---- result codes (the `r=` of the log line) ------------------------------

/// nSTATUS read low at a per-bit sample in the data (`clk` = that clock).
pub const RC_DROP: u8 = 0;
/// The data ran out without a drop, CONF_DONE low, no padding allowed: a cut
/// attempt that went through (`ConfDoneTimeout { padding: 0 }`).
pub const RC_CLEAN: u8 = 1;
/// CONF_DONE rose at the end of the whole stream (nCONFIG sunk at once).
pub const RC_CONFIGURED: u8 = 2;
/// The data and the padding cap ran out, CONF_DONE low.
pub const RC_NO_DONE: u8 = 3;
/// nSTATUS low at a byte check or in the padding, not at a per-bit sample.
pub const RC_DROP_CHECK: u8 = 4;
pub const RC_EARLY_DONE: u8 = 5;
pub const RC_SHORT: u8 = 6;
pub const RC_DECODE: u8 = 7;
/// The deadline had passed when the attempt ended (whatever else it says).
pub const RC_TRIPPED: u8 = 8;
/// Handshake and other failures: `RC_GUARD + k`.
pub const RC_GUARD: u8 = 10;

/// The log's result code for an attempt. `bit_drop`: the per-bit hook saw
/// the drop; `tripped`: the deadline had passed by the report.
pub fn result_code(r: &Result<LoadStats, GuardedError>, bit_drop: bool, tripped: bool) -> u8 {
    use GuardedError as G;
    if tripped {
        return RC_TRIPPED;
    }
    match r {
        Ok(_) => RC_CONFIGURED,
        Err(G::Load(PsError::NstatusDropped { .. })) => {
            if bit_drop {
                RC_DROP
            } else {
                RC_DROP_CHECK
            }
        }
        Err(G::Load(PsError::ConfDoneTimeout { padding: 0 })) => RC_CLEAN,
        Err(G::Load(PsError::ConfDoneTimeout { .. })) => RC_NO_DONE,
        Err(G::Load(PsError::Decode { .. })) => RC_DECODE,
        Err(G::Load(_)) => RC_GUARD + 9,
        Err(G::EarlyDone { .. }) => RC_EARLY_DONE,
        Err(G::ShortTransfer { .. }) => RC_SHORT,
        Err(G::NstatusLowBeforeReset) => RC_GUARD,
        Err(G::NstatusStuckHigh) => RC_GUARD + 1,
        Err(G::NstatusRoseWhileLow) => RC_GUARD + 2,
        Err(G::DeadlineBeforeReset) => RC_GUARD + 3,
        Err(G::DeadlineTripped) => RC_GUARD + 4,
        Err(G::NstatusStuckLow) => RC_GUARD + 5,
        Err(G::ConfDoneHighAfterReset) => RC_GUARD + 6,
        Err(G::DataLinesNotHigh(_)) => RC_GUARD + 7,
        Err(G::OutputsRefused) => RC_GUARD + 8,
    }
}

// ---- the gate of the full load ----------------------------------------------

/// What the gate keeps of one cut attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rec {
    pub ran: bool,
    pub code: u8,
    /// Per-bit drop clock (`RC_DROP`), else clocks sent.
    pub clk: u32,
    /// nSTATUS high when DCLK / DATA0 were released at the end.
    pub end_nstatus_high: bool,
}

/// The control's drop: the real stream drops in byte 73 (clocks 577..=584,
/// 1-based) in every run so far.
pub const CONTROL_CLOCKS: core::ops::RangeInclusive<u32> = 577..=584;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 22];
/// The real-stream timing candidates, shortest wait first: 5 ms, 100 ms,
/// 100 ms after a 100 ms reset, 1 s.
pub const TIMING_CANDIDATES: [usize; 4] = [1, 2, 4, 3];
/// The compressed stream's attempt.
pub const COMP_ATTEMPT: usize = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Pick {
    /// The whole real stream with the timing of cut attempt `from`.
    Real { from: u8 },
    /// The whole compressed stream, default timing.
    Comp,
    /// No full load.
    None,
}

impl Pick {
    /// `pick=` in the gate line: the attempt whose result chose it, 255 none.
    pub const fn id(&self) -> u8 {
        match self {
            Pick::Real { from } => *from,
            Pick::Comp => COMP_ATTEMPT as u8,
            Pick::None => 255,
        }
    }
}

/// Ran to its cut with no drop and nSTATUS high at the end.
pub fn clean(r: &Rec) -> bool {
    r.ran && r.code == RC_CLEAN && r.end_nstatus_high
}

/// Both controls dropped at a per-bit sample, at the same clock, in byte 73.
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    let (a, b) = (&recs[CONTROLS[0]], &recs[CONTROLS[1]]);
    a.ran && b.ran && a.code == RC_DROP && b.code == RC_DROP && a.clk == b.clk && CONTROL_CLOCKS.contains(&a.clk)
}

/// Plan section 4, "条件つきの全量 1 回": only if both controls agree; then
/// the shortest clean wait with the real stream, else the compressed stream
/// if #17 was clean, else nothing. The padded #6 is never a candidate.
pub fn pick(recs: &[Rec; ATTEMPTS.len()]) -> Pick {
    if !controls_agree(recs) {
        return Pick::None;
    }
    for &i in &TIMING_CANDIDATES {
        if clean(&recs[i]) {
            return Pick::Real { from: i as u8 };
        }
    }
    if clean(&recs[COMP_ATTEMPT]) {
        return Pick::Comp;
    }
    Pick::None
}
