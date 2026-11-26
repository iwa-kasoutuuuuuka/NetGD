//! `ps-sweep8`: the attempt table of the eighth AG16K PS sweep, its gate and
//! the one gated full load. The first sweep that may let CONF_DONE rise: its
//! stream is a do-nothing, all-input stage-0 design built for the EP2C5F256C8
//! (`stage0.rbf`, 48,342 bytes, POSIX cksum [`STG_FILE_CKSUM`], built in CI
//! on another branch; read by build.rs, never committed). Pure, so the host
//! tests and `tools/pinfind/psmodel.py` see exactly what the firmware does.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep8.md`.
//!
//! Sweep 7 asked whether the chip takes a genuine EP2C5 stream to the end of
//! frame 1268. This sweep repeats that question on the stage-0 stream (same
//! 976-bit frames: block 1, the 0x80 run, 6 stretched units and 1,271
//! frames, 1,278 CRC blocks, all passing the frame / CRC model), cut short
//! of its last two frames ([`FRAME1268_END`]), with single flipped bits deep
//! in it as the model's checks. Only if every cut attempt does exactly what
//! the model says ([`gate`]) does the firmware send the whole stream once
//! ([`full_load`]), watching nSTATUS and CONF_DONE on every DCLK.
//!
//! The firmware embeds the whole file (LZMA in flash): the cut attempts
//! stop at `cut` bytes, and the compile-time checks below keep every cut
//! attempt at or before the end of frame 1268, short of frame 1269's end and
//! the trailing ff run. The full load is the only path that sends past it.
//!
//! Offsets: rbf bytes (wire bit `k` is bit `k % 8` of byte `k / 8`, as in
//! [`crate::sweep3`]). Frame layout and drop rule: psmodel's `crc_predict`.
//!
//! # Table format
//!
//! [`ATTEMPTS`] is read by `tools/pinfind/psmodel.py` (`parse_table8`): one
//! attempt per line, the fields in this order, plain integer literals.

use crate::guarded::{self, GuardedError, GuardedPsPins, Wait};
use crate::sweep3::{self as s3, CUT};
pub use crate::sweep3::{Rec, RC_CLEAN, RC_DROP};
pub use crate::sweep7::{flip, Flip, RC_CONFDONE_TRIP};
use crate::{send_bit, BitOrder, PsClock, PsProfile, PsSource};

/// `stage0.rbf` (EP2C5F256C8, all pins input), the file every offset here
/// was worked out against. sha256 ad0325fa...c461c775 (build.rs checks it).
pub const STG_FILE_LEN: usize = 48_342;
/// Its POSIX `cksum`.
pub const STG_FILE_CKSUM: u32 = 1_021_383_474;
/// The bit length its header announces (= [`STG_FILE_LEN`] x 8).
pub const STG_HDR_BITS: u32 = 386_736;
/// Bytes up to the end of frame 1268 (all groups of frames 0..1268).
pub const FRAME1268_END: usize = 48_230;
/// Bytes up to the end of frame 1269.
pub const FRAME1269_END: usize = 48_263;
/// Where the trailing ff run (the 1 x 288 after frame 1270) starts; it runs
/// to the end of the file (47 bytes). Also the end of frame 1270.
pub const FF_TAIL: usize = 48_295;
/// The header's option byte, in each of its three copies: 0xDE here, 0xD6
/// in the v5.5 OpenGDEMU.rbf.
pub const HDR_OPT_AT: [u32; 3] = [0x11, 0x1a, 0x23];
pub const HDR_OPT_FILE: u8 = 0xde;
pub const HDR_OPT_V55: u8 = 0xd6;
/// The optional header patch (firmware feature `ps-sweep8-d6`, off by
/// default): DE -> D6 in all three copies, on every byte of the stage-0
/// stream the firmware sends (cut attempts and the full load). The
/// embedded bytes (and the boot precheck's cksum) stay the file's.
pub const HDR_D6: [Flip; 3] = [
    Flip { at: 0x11, x: HDR_OPT_FILE ^ HDR_OPT_V55 },
    Flip { at: 0x1a, x: HDR_OPT_FILE ^ HDR_OPT_V55 },
    Flip { at: 0x23, x: HDR_OPT_FILE ^ HDR_OPT_V55 },
];
const _: () = assert!(HDR_OPT_FILE ^ HDR_OPT_V55 == 0x08);
const _: () = {
    let mut k = 0;
    while k < 3 {
        assert!(HDR_D6[k].at == HDR_OPT_AT[k]);
        k += 1;
    }
    assert!(HDR_OPT_AT[1] == HDR_OPT_AT[0] + 9 && HDR_OPT_AT[2] == HDR_OPT_AT[1] + 9, "9-byte header copies");
};

/// Which bytes an attempt sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src8 {
    /// The AG16K stage-0 stream's first [`CUT`] bytes (the control of
    /// sweeps 6 and 7).
    Real,
    /// The EP2C5 stage-0 stream from its first byte, with [`Attempt::flips`].
    Stg,
}

/// One cut attempt, and what the frame / CRC model (Stg) or the 26-group
/// rule (Real) says it does: `Some(clk)` = nSTATUS drops at that per-DCLK
/// sample, `None` = runs to its cut with no drop (CONF_DONE low).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: u8,
    pub src: Src8,
    pub ncfg_low_us: u32,
    pub post_nstatus_us: u32,
    /// Bytes sent.
    pub cut: u32,
    /// `Stg` only: single-bit flips, in increasing `at`.
    pub flips: &'static [Flip],
    pub expect: Option<u32>,
}

pub const NCFG_US: u32 = s3::NCFG_US;
pub const POST_US: u32 = s3::POST_US;
const _: () = assert!(NCFG_US == 1_000 && POST_US == 50, "the table below spells these out");

/// The control's drop clock (sweeps 4..7: 582 every time).
pub const CONTROL_CLK: u32 = 582;

/// Plan section 3, #0..#6. Flipped bits (all literals; wire bit, output
/// bit, block): #2 0x603 bit 0 (12,312, 33,500, frame 9), #4 0x5e5e bit 0
/// (193,264, 630,836, frame 621), #5 0xbbd5 bit 0 (384,680, 1,259,376,
/// frame 1265).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 7] = [
    Attempt { id: 0, src: Src8::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[], expect: Some(582) },
    Attempt { id: 1, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, flips: &[], expect: None },
    Attempt { id: 2, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, flips: &[Flip { at: 0x603, x: 0x01 }], expect: Some(12707) },
    Attempt { id: 3, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 48_230, flips: &[], expect: None },
    Attempt { id: 4, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 48_230, flips: &[Flip { at: 0x5e5e, x: 0x01 }], expect: Some(193535) },
    Attempt { id: 5, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 48_230, flips: &[Flip { at: 0xbbd5, x: 0x01 }], expect: Some(385067) },
    Attempt { id: 6, src: Src8::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[], expect: Some(582) },
];

/// Cut attempts; attempt [`FULL`] is the gated full load.
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
/// Attempts in the sweep, the full load's slot included.
pub const N: u32 = N_CUT + 1;
/// The two controls.
pub const CONTROLS: [usize; 2] = [0, 6];

/// The longest cut attempt, in bytes.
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
/// Bytes of stage0.rbf the firmware embeds: the whole file (the full load
/// sends it all).
pub const STG_LEN: usize = STG_FILE_LEN;

// The cut attempts never reach the final frames; the full load is the file.
const _: () = assert!(STG_HDR_BITS as usize == STG_FILE_LEN * 8);
const _: () = assert!(FRAME1268_END < FRAME1269_END && FRAME1269_END < FF_TAIL && FF_TAIL < STG_FILE_LEN);
const _: () = assert!(MAX_CUT <= FRAME1268_END, "a cut attempt would reach past the end of frame 1268");
const _: () = assert!(MAX_CUT < FRAME1269_END && MAX_CUT < FF_TAIL && MAX_CUT < STG_FILE_LEN);
const _: () = assert!(MAX_CUT == FRAME1268_END, "the plan cuts at frame 1268's end");

const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        let a = &ATTEMPTS[i];
        assert!(a.id as usize == i, "ATTEMPTS ids must be 0, 1, 2, ...");
        assert!(a.ncfg_low_us == NCFG_US && a.post_nstatus_us == POST_US, "default waits only");
        assert!(a.cut as usize >= CUT && a.cut as usize <= MAX_CUT, "cut: 1024..=MAX_CUT");
        match a.src {
            Src8::Real => assert!(
                a.cut as usize == CUT && a.flips.is_empty() && matches!(a.expect, Some(CONTROL_CLK)),
                "a control is 1024 plain bytes, expected at 582"
            ),
            Src8::Stg => {}
        }
        if let Some(c) = a.expect {
            assert!(c >= 1 && c <= a.cut * 8, "a predicted drop inside the attempt");
        }
        let mut k = 0;
        while k < a.flips.len() {
            let f = a.flips[k];
            assert!(f.x.count_ones() == 1, "one bit per flip");
            assert!((f.at as usize) < a.cut as usize, "a flip inside the attempt");
            assert!(k == 0 || a.flips[k - 1].at < f.at, "flips in increasing order");
            // Never on the header option bytes (the optional patch's).
            assert!(f.at != HDR_OPT_AT[0] && f.at != HDR_OPT_AT[1] && f.at != HDR_OPT_AT[2]);
            k += 1;
        }
        i += 1;
    }
    assert!(CONTROLS[0] == 0 && CONTROLS[1] == ATTEMPTS.len() - 1);
};

/// The byte attempt `a` sends at offset `i` of its source (`Stg`: with its
/// flips and, `d6`, the header patch; `Real`: unchanged).
#[inline(always)]
pub fn byte_at(a: &Attempt, i: u32, b: u8, d6: bool) -> u8 {
    match a.src {
        Src8::Real => b,
        Src8::Stg => stg_byte(a.flips, i, b, d6),
    }
}

/// A stage-0 stream byte: `flips`, then (`d6`) the header patch.
#[inline(always)]
pub fn stg_byte(flips: &[Flip], i: u32, b: u8, d6: bool) -> u8 {
    let b = flip(flips, i, b);
    if d6 {
        flip(&HDR_D6, i, b)
    } else {
        b
    }
}

/// The bytes attempt `a` sends (host side), from the AG16K head `real` or
/// the stage-0 stream `stg` (at least `a.cut` bytes). Returns `a.cut`.
pub fn sent(a: &Attempt, real: &[u8; CUT], stg: &[u8], d6: bool, out: &mut [u8]) -> usize {
    let n = a.cut as usize;
    match a.src {
        Src8::Real => out[..CUT].copy_from_slice(real),
        Src8::Stg => {
            for (i, o) in out[..n].iter_mut().enumerate() {
                *o = byte_at(a, i as u32, stg[i], d6);
            }
        }
    }
    n
}

/// The full load's bytes (host side): the whole stream, `d6` patched.
pub fn sent_full(stg: &[u8], d6: bool, out: &mut [u8]) -> usize {
    for (i, o) in out[..stg.len()].iter_mut().enumerate() {
        *o = stg_byte(&[], i as u32, stg[i], d6);
    }
    stg.len()
}

// ---- time budget ----------------------------------------------------------

/// Bit time the run is budgeted with (sweep 6: 2.93 us a bit over whole
/// bytes; a margin on top).
pub const BUDGET_NS_PER_BIT: u64 = 4_000;
/// Per attempt: handshake, samples, the reset between attempts, the
/// post-failure watch (~60 ms at most) and the logging, generously.
pub const BUDGET_ATTEMPT_MS: u64 = 100;
/// The full load's own stretch: the data at [`BUDGET_NS_PER_BIT`], the
/// padding, the hold, the samples after nCONFIG low, the handshake.
pub const BUDGET_FULL_MS: u64 = (STG_FILE_LEN as u64 * 8 + FULL_PAD_CAP as u64) * BUDGET_NS_PER_BIT / 1_000_000
    + HOLD_US as u64 / 1_000
    + POST_TOTAL_US as u64 / 1_000
    + BUDGET_ATTEMPT_MS;
/// The whole run's budget, in ms.
pub const BUDGET_MS: u64 = {
    let mut bits = 0u64;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        bits += ATTEMPTS[i].cut as u64 * 8;
        i += 1;
    }
    bits * BUDGET_NS_PER_BIT / 1_000_000 + ATTEMPTS.len() as u64 * BUDGET_ATTEMPT_MS + BUDGET_FULL_MS
};
/// Well inside the pin-finder's 30 s load limit.
const _: () = assert!(BUDGET_MS <= 15_000, "the sweep must stay well under 30 s");

// ---- the gate ---------------------------------------------------------------

/// Did cut attempt `a` do what [`Attempt::expect`] says? A drop: at a
/// per-DCLK sample, exactly at the predicted clock. No drop: ran to its cut
/// (`RC_CLEAN`: CONF_DONE low at the end, no padding; nSTATUS high when the
/// lines were released), every bit sent.
pub fn meets(a: &Attempt, r: &Rec) -> bool {
    if !r.ran {
        return false;
    }
    match a.expect {
        Some(c) => r.code == RC_DROP && r.clk == c,
        None => s3::clean(r) && r.clk == a.cut * 8,
    }
}

/// The gate of the full load: bit `i` set = cut attempt `i` did not do what
/// the model says (0 = go). #0 and #6 must drop at 582, #1 and #3 must not
/// drop, #2, #4 and #5 must drop exactly at their predictions. A CONF_DONE
/// trip (r=9) or a deadline trip fails its attempt (and has ended the run
/// before the gate in the firmware).
pub fn gate(recs: &[Rec; ATTEMPTS.len()]) -> u8 {
    let mut fail = 0u8;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        if !meets(&ATTEMPTS[i], &recs[i]) {
            fail |= 1 << i;
        }
        i += 1;
    }
    fail
}

/// Both controls dropped at a per-bit sample at 582 (logged; part of the gate).
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    CONTROLS.iter().all(|&i| meets(&ATTEMPTS[i], &recs[i]))
}

// ---- the full load ------------------------------------------------------------

/// DATA = 1 clocks after the data at most, CONF_DONE low (both lines
/// watched on every one).
pub const FULL_PAD_CAP: u32 = 64;
/// CONF_DONE seen high: DCLK stopped, lines released, nCONFIG left released
/// this long, then sunk.
pub const HOLD_US: u32 = 1_000_000;
/// PB1 / PB2 samples in the hold: at 0, 250, 500, 750 and 1000 ms after the
/// stop (the last right before nCONFIG goes low).
pub const HOLD_SAMPLES: usize = 5;
pub const HOLD_STEP_US: u32 = HOLD_US / (HOLD_SAMPLES as u32 - 1);
const _: () = assert!(HOLD_STEP_US * (HOLD_SAMPLES as u32 - 1) == HOLD_US);
/// PB1 / PB2 samples after nCONFIG is sunk (every outcome): the wait before
/// each, so at 0, 1, 11 and 111 ms.
pub const POST_GAP_US: [u32; 4] = [0, 1_000, 10_000, 100_000];
pub const POST_TOTAL_US: u32 = POST_GAP_US[0] + POST_GAP_US[1] + POST_GAP_US[2] + POST_GAP_US[3];

/// A sample of the two status lines ([`LinePins::lines`]).
pub const L_NSTATUS: u8 = 1 << 0;
pub const L_CONF_DONE: u8 = 1 << 1;
/// No sample taken (a slot after a deadline trip, or not reached).
pub const L_NONE: u8 = 0xff;

/// The full load reads both status lines at once (one port read on the MCU).
pub trait LinePins: GuardedPsPins {
    /// PB2 (nSTATUS) as [`L_NSTATUS`], PB1 (CONF_DONE) as [`L_CONF_DONE`],
    /// as they are (no deadline masking, no guard). Moves nothing.
    fn lines(&mut self) -> u8;
}

/// How the full load ended (`r=` of its log line).
pub const FR_DONE: u8 = 1;
/// nSTATUS read low at a per-DCLK sample (data or padding), CONF_DONE low.
pub const FR_DROP: u8 = 2;
/// The data and [`FULL_PAD_CAP`] DATA = 1 clocks went out, CONF_DONE low.
pub const FR_NO_DONE: u8 = 3;
/// The source broke (LZMA).
pub const FR_DECODE: u8 = 4;
/// The source ended before the expected length (no padding sent).
pub const FR_SHORT: u8 = 5;
/// After the sweep's reset, nSTATUS did not rise when nCONFIG was released.
pub const FR_REARM: u8 = 6;
/// The deadline passed before a DCLK went out (`tripped` says if later).
pub const FR_TRIPPED: u8 = 7;
/// CONF_DONE already high after the handshake: nothing clocked.
pub const FR_DONE_AT_START: u8 = 8;
/// The handshake or the data-line check failed ([`FullReport::guard`]).
pub const FR_GUARD: u8 = 10;

/// What the full load did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullReport {
    pub code: u8,
    /// DCLK rising edges sent (data and padding).
    pub clk: u32,
    /// Whole bytes sent.
    pub bytes: u32,
    /// DATA = 1 padding clocks sent.
    pub pad: u32,
    /// The sample that stopped the clock (data / padding), else [`L_NONE`].
    pub stop: u8,
    /// The deadline had passed by the end (the hook has sunk nCONFIG).
    pub tripped: bool,
    /// [`FR_DONE`] only: the hold's samples (nCONFIG released).
    pub hold: [u8; HOLD_SAMPLES],
    /// After nCONFIG was sunk.
    pub post: [u8; 4],
    pub guard: Option<GuardedError>,
}

impl FullReport {
    pub(crate) const fn new() -> Self {
        FullReport {
            code: 0,
            clk: 0,
            bytes: 0,
            pad: 0,
            stop: L_NONE,
            tripped: false,
            hold: [L_NONE; HOLD_SAMPLES],
            post: [L_NONE; 4],
            guard: None,
        }
    }
}

/// One byte, bit by bit in `p`'s order; after each DCLK rising edge (the
/// DCLK-high wait over) one sample of both lines. `Some(sample)`: CONF_DONE
/// high or nSTATUS low; no edge follows it.
#[inline(always)]
fn send_byte_watched<P: LinePins, C: PsClock>(p: &PsProfile, pins: &mut P, clk: &mut C, byte: u8, n: &mut u32) -> Option<u8> {
    for k in 0..8 {
        let i = match p.bit_order {
            BitOrder::LsbFirst => k,
            BitOrder::MsbFirst => 7 - k,
        };
        send_bit(p, pins, clk, byte & (1 << i) != 0);
        *n += 1;
        let l = pins.lines();
        if l & (L_NSTATUS | L_CONF_DONE) != L_NSTATUS {
            return Some(l);
        }
    }
    None
}

/// The gated full load, after a sweep that has left nCONFIG sunk (and
/// armed). Not [`crate::CYCLONE2`] or `load_with_retries`: one attempt, no
/// retry, `p`'s waits and bit time (the sweep's profile), and its own end:
///
/// 1. nCONFIG released after [`guarded::SWEEP_RESET_US`], nSTATUS must rise;
///    then the guarded handshake, CONF_DONE low, DATA0 / DCLK read high, the
///    two outputs enabled, `p.post_nstatus_us`.
/// 2. Every byte of `src` (`raw_len` of them); after every DCLK rising edge
///    nSTATUS and CONF_DONE are read together. CONF_DONE high or nSTATUS
///    low: no further edge.
/// 3. Data over with neither: up to [`FULL_PAD_CAP`] DATA = 1 clocks, the
///    same sample after each.
/// 4. DCLK / DATA0 back to inputs at once (DCLK is high after a sample and
///    its pull-up keeps it so: no edge).
/// 5. CONF_DONE seen high ([`FR_DONE`]): `on_done` (the firmware logs the
///    clock), then nCONFIG stays released for [`HOLD_US`] with
///    [`HOLD_SAMPLES`] samples, then is sunk. Any other end: sunk at once.
///    Then the [`POST_GAP_US`] samples. nCONFIG is low on return, whatever
///    happened.
pub fn full_load<P, C, S, F, D>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    make_source: F,
    on_done: D,
) -> FullReport
where
    P: LinePins,
    C: PsClock,
    S: PsSource,
    F: FnOnce() -> S,
    D: FnOnce(&FullReport),
{
    let mut r = FullReport::new();
    r.code = start(p, pins, clk, &mut r);
    if r.code == 0 {
        r.code = run_stream(p, pins, clk, raw_len, make_source(), &mut r);
    }
    // 4. Inputs first (also after a failed start: idempotent).
    pins.release_data_outputs(false);
    r.tripped = pins.tripped();
    // 5. The hold, only for CONF_DONE high.
    if r.code == FR_DONE {
        on_done(&r);
        for k in 0..HOLD_SAMPLES {
            if k != 0 {
                clk.delay_us(HOLD_STEP_US);
            }
            if pins.tripped() {
                break; // the hook has sunk nCONFIG: the hold is over
            }
            r.hold[k] = pins.lines();
        }
    }
    pins.assert_nconfig();
    for (k, &gap) in POST_GAP_US.iter().enumerate() {
        if gap != 0 {
            clk.delay_us(gap);
        }
        r.post[k] = pins.lines();
    }
    r.tripped |= pins.tripped();
    r
}

/// Step 1: 0 = the outputs are enabled and the first DCLK may go out.
/// (Also `crate::sweep9`'s full load.)
pub(crate) fn start<P: LinePins, C: PsClock>(p: &PsProfile, pins: &mut P, clk: &mut C, r: &mut FullReport) -> u8 {
    clk.delay_us(guarded::SWEEP_RESET_US);
    pins.release_nconfig();
    match guarded::wait_nstatus(pins, clk, true, p.nstatus_high_timeout_us) {
        Wait::Seen => {}
        Wait::Timeout => return FR_REARM,
        Wait::Tripped => return FR_TRIPPED,
    }
    if let Err(e) = guarded::handshake(p, pins, clk) {
        r.guard = Some(e);
        return if matches!(e, GuardedError::DeadlineTripped | GuardedError::DeadlineBeforeReset) {
            FR_TRIPPED
        } else {
            FR_GUARD
        };
    }
    if pins.lines() & L_CONF_DONE != 0 {
        return FR_DONE_AT_START;
    }
    let levels = guarded::sample_data_lines(pins, clk);
    if !levels.safe_to_enable() {
        r.guard = Some(GuardedError::DataLinesNotHigh(levels));
        return FR_GUARD;
    }
    pins.data_lines_passed(levels);
    if !pins.enable_data_outputs() {
        r.guard = Some(GuardedError::OutputsRefused);
        return FR_TRIPPED;
    }
    if p.post_nstatus_us != 0 {
        clk.delay_us(p.post_nstatus_us);
    }
    0
}

/// Steps 2 and 3.
#[inline(always)]
fn run_stream<P: LinePins, C: PsClock, S: PsSource>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    mut src: S,
    r: &mut FullReport,
) -> u8 {
    pins.on_stream_start();
    let mut n = 0u32;
    let mut bytes = 0u32;
    let mut stop = None;
    for byte in &mut src {
        pins.on_stream_byte(bytes);
        if pins.tripped() {
            break;
        }
        stop = send_byte_watched(p, pins, clk, byte, &mut n);
        if stop.is_some() {
            break;
        }
        bytes += 1;
    }
    let failed = src.failed();
    drop(src);
    let code = if let Some(l) = stop {
        r.stop = l;
        if l & L_CONF_DONE != 0 {
            FR_DONE
        } else if pins.tripped() {
            FR_TRIPPED
        } else {
            FR_DROP
        }
    } else if pins.tripped() {
        FR_TRIPPED
    } else if failed {
        FR_DECODE
    } else if bytes as usize != raw_len {
        FR_SHORT
    } else {
        // 3. DATA = 1 padding, watched.
        let mut code = FR_NO_DONE;
        while r.pad < FULL_PAD_CAP {
            send_bit(p, pins, clk, true);
            n += 1;
            r.pad += 1;
            let l = pins.lines();
            if l & (L_NSTATUS | L_CONF_DONE) != L_NSTATUS {
                r.stop = l;
                code = if l & L_CONF_DONE != 0 { FR_DONE } else { FR_DROP };
                break;
            }
        }
        code
    };
    r.clk = n;
    r.bytes = bytes;
    code
}
