//! `ps-sweep9`: the ninth AG16K PS run ("Run 1" of the Fable plan). Sweep 8
//! loaded the all-input EP2C5F256C8 stage-0 (`stage0.rbf`) whole: CONF_DONE
//! rose at clk 386,719, 359 clocks into the ff tail, and the clock was
//! stopped there (17 data clocks never sent). Whether the chip then entered
//! user mode is unproven. This run asks the I/O pins, not the status lines.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep9.md`.
//!
//! 1. A gate of two cut attempts from sweep 8 (#0 the AG16K control at 582,
//!    #2 stage0[0..2304) with 0x603 bit 0 flipped at 12,707), both exactly
//!    as predicted, or nothing else runs.
//! 2. Measurement M on each MCU line of [`CANDIDATES`] (the v5.5 SMC bus,
//!    IRQn, RSTn and the two 48 MHz clock candidates), one at a time: MCU
//!    pull-up off, open-drain low ~1.5 us (a high read while driving is a
//!    collision: released at once, skipped for the rest of the run),
//!    released, the level read at 0.2 / 1 / 5 / 20 / 100 / 1000 us, then the
//!    line restored to its boot state. Done in five phases ([`PH_U`] ..
//!    [`PH_U2`]) by [`full_load`]:
//!    * `M_U`: nCONFIG held low (the sweep left it so), before the load;
//!    * the whole stream, stopped at the DCLK sample that sees CONF_DONE
//!      (sweep 8's rule), then `M_C0`;
//!    * the rest of the file's bits with their real data (to byte 48,342),
//!      nSTATUS watched, then `M_C1`;
//!    * [`EXTRA_CLOCKS`] DATA = 1 clocks, nSTATUS watched, then `M_C2`;
//!    * nCONFIG low, the sweep-8 post samples, then `M_U2`.
//!
//! nCONFIG is released only from the load to the end of `M_C2`; the stretch
//! from CONF_DONE to nCONFIG low is capped ([`HOLD_CAP_US`] here, from the
//! measured phase times and a conservative bit time; the firmware adds a
//! SysTick cap of [`HOLD_HARD_MS`]).
//!
//! Pure, like the other sweep tables: host tests and
//! `tools/pinfind/psmodel.py --sweep 9` read this file. The measurement's
//! register access is in the firmware (`mcu/netgd/src/pinfind.rs`, `m9`);
//! here are its pin list, its constants and the order of the phases.
//!
//! # Table format
//!
//! [`ATTEMPTS`] and [`CANDIDATES`] are read by psmodel (`parse_table8`,
//! `parse_pins9`): one entry per line, as written.

use crate::sweep3::CUT;
pub use crate::sweep3::{Rec, RC_CLEAN, RC_DROP};
use crate::sweep8 as s8;
pub use crate::sweep8::{
    byte_at, meets, stg_byte, Attempt, FullReport, LinePins, Src8, BUDGET_ATTEMPT_MS, BUDGET_NS_PER_BIT, CONTROL_CLK,
    FF_TAIL, FRAME1268_END, FRAME1269_END, FR_DECODE, FR_DONE, FR_DONE_AT_START, FR_DROP, FR_GUARD, FR_NO_DONE,
    FR_REARM, FR_SHORT, FR_TRIPPED, FULL_PAD_CAP, HDR_D6, HDR_OPT_AT, HDR_OPT_FILE, HDR_OPT_V55, L_CONF_DONE,
    L_NONE, L_NSTATUS, NCFG_US, POST_GAP_US, POST_TOTAL_US, POST_US, STG_FILE_CKSUM, STG_FILE_LEN, STG_HDR_BITS,
    STG_LEN,
};
pub use crate::sweep7::{flip, Flip, RC_CONFDONE_TRIP};
use crate::{send_bit, BitOrder, PsClock, PsProfile, PsSource};

// ---- the gate -----------------------------------------------------------------

/// Sweep 8's #0 and #2, renumbered 0 and 1 (the firmware logs the index).
#[rustfmt::skip]
pub const ATTEMPTS: [Attempt; 2] = [
    Attempt { id: 0, src: Src8::Real, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 1024, flips: &[], expect: Some(582) },
    Attempt { id: 1, src: Src8::Stg, ncfg_low_us: 1_000, post_nstatus_us: 50, cut: 2304, flips: &[Flip { at: 0x603, x: 0x01 }], expect: Some(12707) },
];
/// Which sweep-8 attempt each one is.
pub const FROM_SWEEP8: [usize; 2] = [0, 2];

/// Cut attempts; attempt [`FULL`] is the gated full load (with the
/// measurements).
pub const N_CUT: u32 = ATTEMPTS.len() as u32;
pub const FULL: u32 = N_CUT;
pub const N: u32 = N_CUT + 1;
/// The control.
pub const CONTROLS: [usize; 1] = [0];
/// The longest cut attempt.
pub const MAX_CUT: usize = 2304;

const fn same_attempt(a: &Attempt, b: &Attempt) -> bool {
    if !(matches!((a.src, b.src), (Src8::Real, Src8::Real) | (Src8::Stg, Src8::Stg))
        && a.ncfg_low_us == b.ncfg_low_us
        && a.post_nstatus_us == b.post_nstatus_us
        && a.cut == b.cut
        && a.flips.len() == b.flips.len())
    {
        return false;
    }
    match (a.expect, b.expect) {
        (Some(x), Some(y)) if x == y => {}
        (None, None) => {}
        _ => return false,
    }
    let mut k = 0;
    while k < a.flips.len() {
        if a.flips[k].at != b.flips[k].at || a.flips[k].x != b.flips[k].x {
            return false;
        }
        k += 1;
    }
    true
}

// The gate is sweep 8's #0 and #2, unchanged.
const _: () = {
    let mut i = 0;
    while i < ATTEMPTS.len() {
        assert!(ATTEMPTS[i].id as usize == i, "ids 0, 1");
        assert!(same_attempt(&ATTEMPTS[i], &s8::ATTEMPTS[FROM_SWEEP8[i]]), "the gate is sweep 8's #0 and #2");
        assert!(ATTEMPTS[i].expect.is_some(), "both gate attempts drop at a predicted clock");
        assert!(ATTEMPTS[i].cut as usize <= MAX_CUT);
        i += 1;
    }
    assert!(matches!(ATTEMPTS[0].src, Src8::Real) && ATTEMPTS[0].cut as usize == CUT);
    assert!(MAX_CUT == ATTEMPTS[1].cut as usize && MAX_CUT <= FRAME1268_END);
    assert!(CONTROLS[0] == 0);
};

/// Bit `i` set = cut attempt `i` did not drop exactly where predicted (0 = go).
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

/// The control dropped at a per-bit sample at 582.
pub fn controls_agree(recs: &[Rec; ATTEMPTS.len()]) -> bool {
    CONTROLS.iter().all(|&i| meets(&ATTEMPTS[i], &recs[i]))
}

// ---- the candidate lines --------------------------------------------------------

/// Line code: `port * 32 + bit` (port 0 = PIOA, 1 = PIOB, 2 = PIOC).
pub const fn pin(port: u8, bit: u8) -> u8 {
    port * 32 + bit
}
const A: u8 = 0;
const B: u8 = 1;
const C: u8 = 2;

/// The lines measured, in order: the v5.5 mapping of the repository
/// (`mcu/embassy-atsam3/src/smc.rs` for the SMC bus, `lib.rs` /
/// `docs/PCB.md` for IRQn, RSTn and the 48 MHz clock; `tools/pinfind/
/// pins2asf.py` `MCU_MAP`). The index in this table is the `i=` of the log.
#[rustfmt::skip]
pub const CANDIDATES: [u8; 33] = [
    pin(B, 9), // D0
    pin(B, 10), // D1
    pin(B, 11), // D2
    pin(B, 12), // D3
    pin(B, 13), // D4
    pin(B, 14), // D5
    pin(B, 15), // D6
    pin(B, 16), // D7
    pin(B, 25), // D8
    pin(B, 26), // D9
    pin(B, 27), // D10
    pin(B, 28), // D11
    pin(B, 29), // D12
    pin(B, 30), // D13
    pin(B, 31), // D14
    pin(B, 6), // D15
    pin(B, 7), // A0/NBS0
    pin(B, 8), // A1
    pin(C, 0), // A2
    pin(C, 1), // A3
    pin(C, 2), // A4
    pin(C, 3), // A5
    pin(C, 4), // A6
    pin(C, 5), // A7
    pin(C, 6), // A8
    pin(B, 19), // NRD
    pin(B, 23), // NWE
    pin(C, 17), // NCS3
    pin(C, 15), // NBS1
    pin(A, 22), // IRQn
    pin(A, 30), // RSTn
    pin(A, 21), // CLK48_PCK0
    pin(A, 28), // CLK48_PWMH0
];
pub const NPINS: usize = CANDIDATES.len();

/// Never touched by the measurement: SWD-adjacent / SD / UART / button /
/// LED lines (PA0, PA1, PA3..PA8, PA11, PA12, PA20, PB18) and the five PS
/// lines (PA23 DATA0, PA24 DCLK, PA25 nCONFIG, PB1 CONF_DONE, PB2 nSTATUS),
/// which only the loader moves, in their existing roles.
#[rustfmt::skip]
pub const FORBIDDEN: [u8; 18] = [
    pin(A, 0), pin(A, 1), pin(A, 3), pin(A, 4), pin(A, 5), pin(A, 6), pin(A, 7), pin(A, 8),
    pin(A, 11), pin(A, 12), pin(A, 20), pin(B, 18),
    pin(A, 23), pin(A, 24), pin(A, 25), pin(B, 1), pin(B, 2),
    // PA2 is not on the list of the plan, but it is SWD-adjacent on no board
    // we know; kept out as well.
    pin(A, 2),
];

/// Per-port masks of [`CANDIDATES`]: the only bits the measurement and its
/// restore paths ever write.
pub const CAND_MASK: [u32; 3] = {
    let mut m = [0u32; 3];
    let mut i = 0;
    while i < NPINS {
        let p = CANDIDATES[i];
        m[(p / 32) as usize] |= 1 << (p % 32);
        i += 1;
    }
    m
};
pub const FORBIDDEN_MASK: [u32; 3] = {
    let mut m = [0u32; 3];
    let mut i = 0;
    while i < FORBIDDEN.len() {
        let p = FORBIDDEN[i];
        m[(p / 32) as usize] |= 1 << (p % 32);
        i += 1;
    }
    m
};

const _: () = {
    assert!(NPINS == 33, "the plan's 33 lines");
    let mut i = 0;
    while i < NPINS {
        assert!(CANDIDATES[i] < 96 && CANDIDATES[i] % 32 < 32);
        let mut k = 0;
        while k < FORBIDDEN.len() {
            assert!(CANDIDATES[i] != FORBIDDEN[k], "a forbidden line is in the candidate list");
            k += 1;
        }
        let mut j = i + 1;
        while j < NPINS {
            assert!(CANDIDATES[i] != CANDIDATES[j], "a line twice in the candidate list");
            j += 1;
        }
        i += 1;
    }
    let mut n = 0;
    let mut p = 0;
    while p < 3 {
        assert!(CAND_MASK[p] & FORBIDDEN_MASK[p] == 0, "candidate and forbidden masks overlap");
        n += CAND_MASK[p].count_ones();
        p += 1;
    }
    assert!(n == NPINS as u32);
    // The PS lines, by their bits (pinfind.rs NCONFIG_BIT etc.).
    assert!(CAND_MASK[0] & ((1 << 23) | (1 << 24) | (1 << 25)) == 0);
    assert!(CAND_MASK[1] & ((1 << 1) | (1 << 2)) == 0);
};

/// Is `code` a candidate line (and so never a forbidden one)?
pub const fn is_candidate(code: u8) -> bool {
    let mut i = 0;
    while i < NPINS {
        if CANDIDATES[i] == code {
            return true;
        }
        i += 1;
    }
    false
}

// ---- the measurement --------------------------------------------------------------

/// The low pulse: open-drain low this long, counted from the output enable.
pub const DRIVE_NS: u32 = 1_500;
/// The collision check reads the line from this long after the output enable
/// to the end of the pulse (the input synchroniser and the fall are over by
/// then); a high read is a collision.
pub const SETTLE_NS: u32 = 500;
/// Reads after the release, counted from the output disable.
pub const CP_NS: [u32; 6] = [200, 1_000, 5_000, 20_000, 100_000, 1_000_000];
pub const NCP: usize = CP_NS.len();
/// Interrupts stay masked from the setup to this read (index into
/// [`CP_NS`]); the rest of the watch only reads.
pub const MASK_UNTIL_CP: usize = 3;
/// Between two lines, after the restore.
pub const GAP_US: u32 = 50;
/// Backstops on the loops, should the cycle counter stop (the firmware
/// checks that it runs before any drive): the drive loop and the watch.
pub const DRIVE_ITER_MAX: u32 = 48;
pub const WATCH_ITER_MAX: u32 = 400_000;
/// One phase, all lines, generously (33 x (1 ms + gap) ~ 35 ms).
pub const PHASE_MAX_US: u32 = 60_000;
const _: () = {
    assert!(SETTLE_NS < DRIVE_NS && DRIVE_NS <= 2_000, "a 1-2 us pulse");
    let mut k = 1;
    while k < NCP {
        assert!(CP_NS[k - 1] < CP_NS[k]);
        k += 1;
    }
    assert!(CP_NS[NCP - 1] == 1_000_000);
    assert!(NPINS as u32 * (CP_NS[NCP - 1] / 1_000 + GAP_US + 20) <= PHASE_MAX_US);
};

/// `f=` of a measurement line.
pub const MF_COLLISION: u8 = 1 << 0;
/// Not driven in this phase: an earlier collision on this line.
pub const MF_SKIP_COLL: u8 = 1 << 1;
/// Not driven: not a plain PIO input at boot (never touched in the run).
pub const MF_SKIP_STATE: u8 = 1 << 2;
/// The level before the pulse (MCU pull-up as at boot).
pub const MF_PRE_HIGH: u8 = 1 << 3;
/// Not driven: the deadline had tripped (or the cycle counter was dead).
pub const MF_SKIP_TRIP: u8 = 1 << 4;
/// After the restore, PUSR / MDSR / OSR / ODSR of the line differ from boot.
pub const MF_RESTORE_BAD: u8 = 1 << 5;
/// The watch ended on its iteration backstop before the last read.
pub const MF_WATCH_CAP: u8 = 1 << 6;
/// `sweep9b`: the line was timed on SysTick (the DWT cycle counter was off
/// or did not count; see [`TB_SYSTICK`]).
pub const MF_SYSTICK: u8 = 1 << 7;
/// `up=`: never read high in the watch.
pub const UP_NONE: u16 = 0xffff;

// ---- the time base (sweep9b) -------------------------------------------------------
//
// Sweep 9 ran twice with every phase `dead=true`: the firmware enabled the
// DWT cycle counter once, at boot (`DEMCR.TRCENA`, `DWT_CTRL.CYCCNTENA`),
// and the host's `probe-rs reset` then ended its session, which writes
// `DEMCR = 0` (probe-rs 0.32 `debug_core_stop`), after the firmware had
// already booted: the counter stopped for the rest of the run. The firmware
// now (re)enables and checks the counter before every timed stretch, and
// times a phase on SysTick (the core clock, 1 ms reload) when the counter
// still does not count. These are the pure parts.

/// `tb=` of a phase line: the time base of its measurement.
pub const TB_DWT: u8 = 0;
/// SysTick's current value, accumulated over its reloads ([`DownAcc`]).
pub const TB_SYSTICK: u8 = 1;
/// Neither counts: nothing is driven (`dead=true`).
pub const TB_NONE: u8 = 2;

/// DEMCR (0xE000EDFC) bit 24.
pub const DEMCR_TRCENA: u32 = 1 << 24;
/// DWT_CTRL (0xE0001000) bit 0.
pub const DWT_CYCCNTENA: u32 = 1 << 0;
/// The CoreSight lock key for DWT_LAR (0xE0001FB0).
pub const LAR_KEY: u32 = 0xC5AC_CE55;
/// DWT_LSR (0xE0001FB4): SLI (lock implemented) and SLK (locked).
pub const LSR_SLI: u32 = 1 << 0;
pub const LSR_SLK: u32 = 1 << 1;

/// The aliveness check spins this long (`cortex_m::asm::delay`).
pub const ALIVE_SPIN: u32 = 256;
/// A counter that moved by this much across [`ALIVE_SPIN`] counts the core
/// clock: at least half the spin and at most 64 x (flash wait states, an
/// interrupt). A stopped counter (0), or the garbage a DWT read returns
/// with TRCENA off, fails.
pub fn counter_moved(c0: u32, c1: u32) -> bool {
    let d = c1.wrapping_sub(c0);
    d >= ALIVE_SPIN / 2 && d <= ALIVE_SPIN * 64
}

/// SysTick CSR (0xE000E010): ENABLE, CLKSOURCE (the core clock).
pub const SYST_ENABLE: u32 = 1 << 0;
pub const SYST_CLKSOURCE: u32 = 1 << 2;
/// The SysTick fallback needs the counter running on the core clock with a
/// reload of at least this (two reads must stay under one period apart;
/// the loops read every few dozen cycles).
pub const SYST_MIN_RELOAD: u32 = 9_599;
/// Can [`DownAcc`] time on this SysTick (CSR, RVR)?
pub fn systick_usable(csr: u32, rvr: u32) -> bool {
    csr & (SYST_ENABLE | SYST_CLKSOURCE) == SYST_ENABLE | SYST_CLKSOURCE
        && (SYST_MIN_RELOAD..=0x00FF_FFFF).contains(&rvr)
}

/// Core cycles from SysTick's current value (CVR counts down from RVR to 0,
/// then reloads), accumulated read by read. Exact as long as two reads are
/// less than one period (RVR + 1 cycles) apart; it never reads TICKS, so a
/// masked stretch (no SysTick exception) does not matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownAcc {
    prev: u32,
    acc: u32,
    period: u32,
}
impl DownAcc {
    pub fn new(cvr: u32, rvr: u32) -> Self {
        DownAcc { prev: cvr, acc: 0, period: rvr.wrapping_add(1) }
    }
    /// Cycles since [`DownAcc::new`].
    #[inline(always)]
    pub fn update(&mut self, cvr: u32) -> u32 {
        let d = if cvr <= self.prev { self.prev - cvr } else { self.prev + (self.period - cvr) };
        self.prev = cvr;
        self.acc = self.acc.wrapping_add(d);
        self.acc
    }
}

/// A phase's time in us for the hold accounting: never less than the
/// SysTick milliseconds that passed (`ticks`; rounded up by one more when
/// the cycle counter did not time the whole phase), so a counter that stops
/// halfway cannot make a phase look shorter than it was.
pub fn phase_us(cyc_us: Option<u32>, ticks: u32) -> u32 {
    match cyc_us {
        Some(us) => us.max(ticks.saturating_mul(1_000)),
        None => ticks.saturating_add(1).saturating_mul(1_000),
    }
}

/// One line in one phase. `lv` bit `k` = the level at [`CP_NS`]`[k]`; `up`
/// the first high read after the release, in 100 ns ([`UP_NONE`]: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinRes {
    pub f: u8,
    pub lv: u8,
    pub up: u16,
}
impl PinRes {
    pub const NONE: PinRes = PinRes { f: 0, lv: 0, up: UP_NONE };
}

// ---- the phases -------------------------------------------------------------------

/// The five measurement phases (`ph=` of the log).
pub const PH_U: u8 = 0;
pub const PH_C0: u8 = 1;
pub const PH_C1: u8 = 2;
pub const PH_C2: u8 = 3;
pub const PH_U2: u8 = 4;
pub const NPH: usize = 5;

/// DATA = 1 clocks after the file (phase C).
pub const EXTRA_CLOCKS: u32 = 512;
/// CONF_DONE stop to nCONFIG low, as [`full_load`] accounts it (phase
/// times as the measurement reports them, clocks at [`BUDGET_NS_PER_BIT`]):
/// no clocking or measurement starts that could take it past this.
pub const HOLD_CAP_US: u32 = 900_000;
/// The firmware's own SysTick cap on the same stretch (nCONFIG sunk and the
/// run ended by the tick hook): at most 1 s.
pub const HOLD_HARD_MS: u32 = 1_000;
const _: () = assert!(HOLD_CAP_US < HOLD_HARD_MS * 1_000 && HOLD_HARD_MS <= 1_000);
/// Planned: three phases and the clocks, far inside the cap.
const _: () = assert!(
    3 * PHASE_MAX_US as u64 + (EXTRA_CLOCKS as u64 + 64) * BUDGET_NS_PER_BIT / 1_000 < HOLD_CAP_US as u64 / 2
);

/// `rc=` / `pc=` of the full line: how the rest of the file (B) and the
/// extra clocks (C) went.
pub const RS_NOT_RUN: u8 = 0;
/// Every clock sent, nSTATUS high at each sample.
pub const RS_OK: u8 = 1;
/// nSTATUS read low at a sample: no further clock.
pub const RS_DROP: u8 = 2;
/// DCLK / DATA0 refused to become outputs again (the deadline had passed).
pub const RS_REFUSED: u8 = 3;
/// The source broke (B).
pub const RS_DECODE: u8 = 4;
/// The source ended early (B).
pub const RS_SHORT: u8 = 5;
/// Not started: it could have taken the hold past [`HOLD_CAP_US`].
pub const RS_HOLD: u8 = 6;
/// The deadline passed during it.
pub const RS_TRIPPED: u8 = 7;

/// What the run's full load did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report9 {
    /// The load to CONF_DONE: sweep 8's fields (`code`, `clk`, `bytes`,
    /// `pad`, `stop`, `tripped`, `guard`, `post`; `hold` unused).
    pub a: FullReport,
    /// Phase B: clocks sent after the stop, and how it ended.
    pub rest: u32,
    pub rest_code: u8,
    /// Phase C.
    pub extra: u32,
    pub extra_code: u8,
    /// The status lines right before each phase's measurement
    /// ([`L_NONE`]: the phase did not run).
    pub lines: [u8; NPH],
    /// Hold time (us, accounted) at the start of each C phase; 0 for U.
    pub at_us: [u32; NPH],
    /// CONF_DONE stop to nCONFIG low, accounted ([`FR_DONE`] only).
    pub hold_us: u32,
    /// Bit `ph` set = phase `ph` was measured.
    pub ran: u8,
}

/// Where the clock stopped inside a byte.
pub(crate) struct Cursor {
    byte: u8,
    /// Bits of `byte` already sent (1..=8).
    sent: u8,
}

#[inline(always)]
fn bit_of(p: &PsProfile, byte: u8, k: u8) -> bool {
    let i = match p.bit_order {
        BitOrder::LsbFirst => k,
        BitOrder::MsbFirst => 7 - k,
    };
    byte & (1 << i) != 0
}

pub(crate) fn bits_us(n: u32) -> u32 {
    (n as u64 * BUDGET_NS_PER_BIT / 1_000) as u32 + 1
}

/// The ninth run's full load, after a sweep that has left nCONFIG sunk (and
/// armed). `measure(ph, lines)` measures every candidate line (firmware:
/// register access; it never touches a PS line) and returns how long it took
/// in us. It is called only while the deadline has not tripped.
///
/// 1. `M_U` ([`PH_U`]), nCONFIG low.
/// 2. Sweep 8's start (re-arm, guarded handshake, CONF_DONE low, DATA0 /
///    DCLK high, outputs on). The stream; after every DCLK rising edge
///    nSTATUS and CONF_DONE together. CONF_DONE high or nSTATUS low stops
///    the clock at that sample; data over with neither: up to
///    [`FULL_PAD_CAP`] DATA = 1 clocks, watched the same way.
/// 3. DCLK / DATA0 back to inputs (no edge: DCLK is high after a sample).
/// 4. Only for CONF_DONE high ([`FR_DONE`]), nCONFIG released throughout:
///    `M_C0`; outputs on, the rest of the stopping byte and of the file
///    with its real data, nSTATUS watched after every clock (a low sample
///    stops it; CONF_DONE is not a stop here), inputs; `M_C1`; outputs on,
///    [`EXTRA_CLOCKS`] DATA = 1 clocks watched the same way, inputs; `M_C2`.
///    Nothing starts that could take the accounted hold past [`HOLD_CAP_US`].
/// 5. nCONFIG low, sweep 8's post samples, then `M_U2` ([`PH_U2`]).
///
/// nCONFIG is low on return, DCLK / DATA0 inputs, whatever happened.
pub fn full_load<P, C, S, F, M>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    make_source: F,
    mut measure: M,
) -> Report9
where
    P: LinePins,
    C: PsClock,
    S: PsSource,
    F: FnOnce() -> S,
    M: FnMut(u8, u8) -> u32,
{
    let mut r = Report9 {
        a: FullReport::new(),
        rest: 0,
        rest_code: RS_NOT_RUN,
        extra: 0,
        extra_code: RS_NOT_RUN,
        lines: [L_NONE; NPH],
        at_us: [0; NPH],
        hold_us: 0,
        ran: 0,
    };
    // 1. Unconfigured, nCONFIG held low (the sweep's end; sink it again).
    pins.assert_nconfig();
    phase(pins, &mut r, PH_U, &mut measure);

    // 2. The load to CONF_DONE.
    r.a.code = s8::start(p, pins, clk, &mut r.a);
    let mut src = None;
    let mut cur = None;
    if r.a.code == 0 {
        let mut s = make_source();
        let (code, c) = to_conf_done(p, pins, clk, raw_len, &mut s, &mut r.a);
        r.a.code = code;
        cur = c;
        src = Some(s);
    }
    // 3.
    pins.release_data_outputs(false);
    r.a.tripped = pins.tripped();

    // 4.
    if r.a.code == FR_DONE {
        // The accounted hold, and what one more phase may cost: at least
        // PHASE_MAX_US, more if a phase already took longer.
        let mut h = Hold { us: 0, phase: PHASE_MAX_US };
        c_phase(pins, &mut r, PH_C0, &mut h, &mut measure);
        // B: the rest of the file.
        if !pins.tripped() {
            let left = (raw_len as u32 * 8).saturating_sub(r.a.clk) + 8;
            r.rest_code = if !h.fits(bits_us(left)) {
                RS_HOLD
            } else if pins.lines() & L_NSTATUS == 0 {
                RS_DROP
            } else if !pins.enable_data_outputs() {
                RS_REFUSED
            } else {
                let code = match src.as_mut() {
                    Some(s) => rest_of_file(p, pins, clk, raw_len, s, cur, &r.a, &mut r.rest),
                    None => RS_SHORT,
                };
                pins.release_data_outputs(false);
                h.us += bits_us(r.rest);
                code
            };
            c_phase(pins, &mut r, PH_C1, &mut h, &mut measure);
        }
        drop(src.take());
        // C: the extra clocks.
        if !pins.tripped() {
            r.extra_code = if !h.fits(bits_us(EXTRA_CLOCKS)) {
                RS_HOLD
            } else if pins.lines() & L_NSTATUS == 0 {
                RS_DROP
            } else if !pins.enable_data_outputs() {
                RS_REFUSED
            } else {
                let code = extra_clocks(p, pins, clk, &mut r.extra);
                pins.release_data_outputs(false);
                h.us += bits_us(r.extra);
                code
            };
            c_phase(pins, &mut r, PH_C2, &mut h, &mut measure);
        }
        r.hold_us = h.us;
    }
    drop(src);

    // 5. nCONFIG low, the post samples, then the last phase.
    pins.release_data_outputs(false);
    pins.assert_nconfig();
    for (k, &gap) in POST_GAP_US.iter().enumerate() {
        if gap != 0 {
            clk.delay_us(gap);
        }
        r.a.post[k] = pins.lines();
    }
    phase(pins, &mut r, PH_U2, &mut measure);
    r.a.tripped |= pins.tripped();
    r
}

/// One measurement phase, if the deadline has not tripped. Returns its time.
fn phase<P: LinePins, M: FnMut(u8, u8) -> u32>(pins: &mut P, r: &mut Report9, ph: u8, measure: &mut M) -> u32 {
    if pins.tripped() {
        return 0;
    }
    let l = pins.lines();
    r.lines[ph as usize] = l;
    r.ran |= 1 << ph;
    measure(ph, l)
}

/// The hold so far (us, accounted) and the cost assumed for the next phase.
pub(crate) struct Hold {
    pub(crate) us: u32,
    pub(crate) phase: u32,
}
impl Hold {
    /// May `us` more, and a phase after it, still end inside the cap?
    pub(crate) fn fits(&self, us: u32) -> bool {
        self.us as u64 + us as u64 + self.phase as u64 <= HOLD_CAP_US as u64
    }
}

/// A C phase: only if it fits the hold.
fn c_phase<P: LinePins, M: FnMut(u8, u8) -> u32>(pins: &mut P, r: &mut Report9, ph: u8, h: &mut Hold, measure: &mut M) {
    if h.us as u64 + h.phase as u64 > HOLD_CAP_US as u64 {
        return;
    }
    r.at_us[ph as usize] = h.us;
    let t = phase(pins, r, ph, measure);
    h.us = h.us.saturating_add(t);
    h.phase = h.phase.max(t);
}

/// Step 2 after the start: sweep 8's stream, keeping where it stopped.
pub(crate) fn to_conf_done<P: LinePins, C: PsClock, S: PsSource>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    src: &mut S,
    r: &mut FullReport,
) -> (u8, Option<Cursor>) {
    pins.on_stream_start();
    let mut n = 0u32;
    let mut bytes = 0u32;
    let mut stop = None;
    let mut cur = None;
    'bytes: for byte in &mut *src {
        pins.on_stream_byte(bytes);
        if pins.tripped() {
            break;
        }
        for k in 0..8u8 {
            send_bit(p, pins, clk, bit_of(p, byte, k));
            n += 1;
            let l = pins.lines();
            if l & (L_NSTATUS | L_CONF_DONE) != L_NSTATUS {
                stop = Some(l);
                if k < 7 {
                    cur = Some(Cursor { byte, sent: k + 1 });
                } else {
                    bytes += 1;
                }
                break 'bytes;
            }
        }
        bytes += 1;
    }
    let failed = src.failed();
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
    // `bytes`: whole bytes sent (the stopping byte counts if its last bit went).
    r.bytes = bytes;
    (code, cur)
}

/// Phase B: the rest of the stopping byte, then the rest of the source;
/// nSTATUS after every clock. `a` is the load to CONF_DONE; `rest` counts
/// the clocks sent here. (Also `crate::sweep10`.)
#[allow(clippy::too_many_arguments)]
pub(crate) fn rest_of_file<P: LinePins, C: PsClock, S: PsSource>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    src: &mut S,
    cur: Option<Cursor>,
    a: &FullReport,
    rest: &mut u32,
) -> u8 {
    let mut bytes = a.bytes;
    if let Some(c) = cur {
        for k in c.sent..8 {
            send_bit(p, pins, clk, bit_of(p, c.byte, k));
            *rest += 1;
            if pins.tripped() {
                return RS_TRIPPED;
            }
            if pins.lines() & L_NSTATUS == 0 {
                return RS_DROP;
            }
        }
        bytes += 1;
    }
    // CONF_DONE came in the padding: the file is out already.
    if a.pad != 0 {
        return RS_OK;
    }
    for byte in &mut *src {
        pins.on_stream_byte(bytes);
        if pins.tripped() {
            return RS_TRIPPED;
        }
        for k in 0..8u8 {
            send_bit(p, pins, clk, bit_of(p, byte, k));
            *rest += 1;
            if pins.tripped() {
                return RS_TRIPPED;
            }
            if pins.lines() & L_NSTATUS == 0 {
                return RS_DROP;
            }
        }
        bytes += 1;
    }
    if src.failed() {
        RS_DECODE
    } else if bytes as usize != raw_len {
        RS_SHORT
    } else {
        RS_OK
    }
}

/// Phase C ([`EXTRA_CLOCKS`] DATA = 1 clocks; `extra` counts them).
pub(crate) fn extra_clocks<P: LinePins, C: PsClock>(p: &PsProfile, pins: &mut P, clk: &mut C, extra: &mut u32) -> u8 {
    while *extra < EXTRA_CLOCKS {
        if pins.tripped() {
            return RS_TRIPPED;
        }
        send_bit(p, pins, clk, true);
        *extra += 1;
        if pins.tripped() {
            return RS_TRIPPED;
        }
        if pins.lines() & L_NSTATUS == 0 {
            return RS_DROP;
        }
    }
    RS_OK
}

// ---- time budget ----------------------------------------------------------------

/// The full load's stretch: the data and the padding at
/// [`BUDGET_NS_PER_BIT`], the extra clocks, five phases, the post samples,
/// the hold cap, the handshake.
pub const BUDGET_FULL_MS: u64 = (STG_FILE_LEN as u64 * 8 + FULL_PAD_CAP as u64 + EXTRA_CLOCKS as u64)
    * BUDGET_NS_PER_BIT
    / 1_000_000
    + NPH as u64 * PHASE_MAX_US as u64 / 1_000
    + POST_TOTAL_US as u64 / 1_000
    + HOLD_HARD_MS as u64
    + BUDGET_ATTEMPT_MS;
/// The whole run, in ms.
pub const BUDGET_MS: u64 = {
    let mut bits = 0u64;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        bits += ATTEMPTS[i].cut as u64 * 8;
        i += 1;
    }
    bits * BUDGET_NS_PER_BIT / 1_000_000 + ATTEMPTS.len() as u64 * BUDGET_ATTEMPT_MS + BUDGET_FULL_MS
};
const _: () = assert!(BUDGET_MS <= 15_000, "well under the 30 s limit");
