//! `ps-sweep10`: the tenth AG16K PS run ("Run 2" of the Fable plan). Sweep 9
//! proved that the all-input EP2C5F256C8 stage-0 enters user mode once the
//! file's last 17 clocks are sent after CONF_DONE, and that the 33 candidate
//! MCU lines ([`CANDIDATES`]) are all FPGA user I/O. This run maps each of
//! them to an F256 ball.
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep10.md`.
//!
//! Ten "pull-up code" bitstreams (`pullcode_k<k>.rbf`, k = 0..9, CI run
//! 45825036847 on the ep2c5 branch, [`VARIANTS`]) are the stage-0 design with
//! the weak pull-up of each user I/O ball switched by one bit of a 10-bit,
//! weight-5 code: in variant k, the balls whose code bit k is 1 have the
//! weak pull-up on, all other ports have it off. Loaded one after the other,
//! each followed by measurement M (the sweep-9 one, unchanged) on the 33
//! lines: a line on a pulled-up ball returns high fast; a line on a ball
//! without pull-up stays low >= 1 ms (sweep 9's user mode). The ten bits read
//! per line are its ball's code.
//!
//! 1. The gate of sweep 9 ([`ATTEMPTS`], sweep 8's #0 at 582 and #2 at 12707,
//!    with stage0.rbf still embedded), both exact, or nothing else runs.
//! 2. [`run10`]: `M_U` (nCONFIG low, [`SLOT_U`]); then per variant k
//!    ([`variant_load`]): sweep 8's start, the stream to the DCLK sample that
//!    sees CONF_DONE (checked against [`Variant::done_clk`] within
//!    [`DONE_TOL`]), the rest of the file with its real bits, the sweep-9
//!    [`EXTRA_CLOCKS`] DATA = 1 clocks, then M ([`slot_of`]`(k)`), nCONFIG
//!    low, sweep 8's post samples; finally `M_U2` ([`SLOT_U2`]).
//!
//! nCONFIG is released only from a variant's start to the end of its
//! measurement. CONF_DONE to nCONFIG low is capped per variant, twice: here
//! ([`HOLD_CAP_US`], accounted) and by the firmware's SysTick hook
//! ([`HOLD_HARD_MS`], armed by `on_done`).
//!
//! Pure: host tests and `tools/pinfind/psmodel.py --sweep 10` read this
//! file. Everything of sweep 9 is re-exported (the gate, the lines, the
//! measurement constants, the time base); [`BUDGET_FULL_MS`] and
//! [`BUDGET_MS`] are this run's.
//!
//! # Table format
//!
//! [`VARIANTS`] and [`EXPECT`] are read by psmodel (`parse_variants10`,
//! `parse_expect10`): one entry per line, as written.

pub use crate::sweep9::*;

use crate::sweep8 as s8;
use crate::sweep9 as s9;
use crate::{PsClock, PsProfile, PsSource};

// ---- the variants -----------------------------------------------------------------

/// One pull-up code bitstream. `len`, `sha256`, `cksum` pin the file
/// (build.rs refuses any other); `hdr_bits` is the bit count of its header
/// (bytes 0x15..0x19, LE); `ff_tail` where its trailing ff run starts;
/// `done_clk` the predicted CONF_DONE clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub k: u8,
    pub len: usize,
    pub cksum: u32,
    pub sha256: &'static str,
    pub hdr_bits: u32,
    pub ff_tail: usize,
    pub done_clk: u32,
}

/// CONF_DONE rose 17 clocks before the end of stage0.rbf's header bit count
/// (sweep 8 and 9: clk 386,719 of 386,736). The prediction for each variant
/// is the same distance before its own header bit count, which is also
/// psmodel's frame model (the same decompressed output bit, 287 bits past
/// the end of frame 1270, for every variant). Four variants (k3, k4, k5, k8)
/// have a header count 4 below 8 x their length (a half byte of padding at
/// the end of the file).
pub const DONE_BEFORE_END: u32 = s8::STG_HDR_BITS - 386_719;
const _: () = assert!(DONE_BEFORE_END == 17);
/// The CONF_DONE clock may differ from [`Variant::done_clk`] by this much.
pub const DONE_TOL: u32 = 8;

/// The ten files (out-ci/pullcode-run2/pullcode-ep2c5-k<k>-rbf/pullcode_k<k>.rbf).
#[rustfmt::skip]
pub const VARIANTS: [Variant; 10] = [
    Variant { k: 0, len: 48461, cksum: 1874650490, sha256: "20b07d4c527c24bae7ecf00176179867587c60c7c56b136c2edc3f98b48b3bd3", hdr_bits: 387688, ff_tail: 48414, done_clk: 387671 },
    Variant { k: 1, len: 48465, cksum: 2051154250, sha256: "236b96853f37dd79a8949b18e2edc79f89c6659c6b23b13ce82934c14f2f0678", hdr_bits: 387720, ff_tail: 48418, done_clk: 387703 },
    Variant { k: 2, len: 48479, cksum: 1019143715, sha256: "cc9e6fa46d17bb8105c5d3bb08a4ecec10fa853831f86cd7e7ac60376bc822a9", hdr_bits: 387832, ff_tail: 48432, done_clk: 387815 },
    Variant { k: 3, len: 48497, cksum: 1627023617, sha256: "ee1fec391f944f6e5ec652c95fdb0de0cca25564943fe543aef5f0a410d3f9aa", hdr_bits: 387972, ff_tail: 48449, done_clk: 387955 },
    Variant { k: 4, len: 48505, cksum: 3382079180, sha256: "5edaaf2ddb2c293016ab490ddf89b610acdf06cff1a06ee6c28c25aebba695ac", hdr_bits: 388036, ff_tail: 48457, done_clk: 388019 },
    Variant { k: 5, len: 48481, cksum: 4160030189, sha256: "742eff4c07e39e5f707a50ba9acb635102a579c21ddfc98ba761d77af0e8580a", hdr_bits: 387844, ff_tail: 48433, done_clk: 387827 },
    Variant { k: 6, len: 48497, cksum: 3242024358, sha256: "4d83e01ef9dbb88da630deb9d701e15fb4c01c17f2efe3e8e15c13dad2350186", hdr_bits: 387976, ff_tail: 48450, done_clk: 387959 },
    Variant { k: 7, len: 48485, cksum: 3487395727, sha256: "85bcc9317c28380b8c144d4c4c2fdaa5cf1613c3e7debcb04c6a9dfe66633a0a", hdr_bits: 387880, ff_tail: 48438, done_clk: 387863 },
    Variant { k: 8, len: 48483, cksum: 973662208, sha256: "e750e5e4bb419d84e9e47dec4df6d232a69d165a5258717be11451aef12ce8f6", hdr_bits: 387860, ff_tail: 48435, done_clk: 387843 },
    Variant { k: 9, len: 48499, cksum: 871014907, sha256: "e11d0dd18ddc2685ff6e467262ab0c8681b188ea7155090df37098e47818ebf7", hdr_bits: 387992, ff_tail: 48452, done_clk: 387975 },
];
pub const NVAR: usize = VARIANTS.len();
/// The longest variant.
pub const MAX_VAR_LEN: usize = {
    let mut m = 0;
    let mut k = 0;
    while k < NVAR {
        if VARIANTS[k].len > m {
            m = VARIANTS[k].len;
        }
        k += 1;
    }
    m
};

const _: () = {
    assert!(NVAR == 10, "k = 0..9");
    let mut k = 0;
    while k < NVAR {
        let v = &VARIANTS[k];
        assert!(v.k as usize == k);
        assert!(v.sha256.len() == 64);
        // The whole file, or a half byte less (k3 / k4 / k5 / k8).
        assert!(v.hdr_bits as usize == v.len * 8 || v.hdr_bits as usize + 4 == v.len * 8);
        assert!(v.done_clk + DONE_BEFORE_END == v.hdr_bits, "the prediction is the header count - 17");
        assert!(v.ff_tail < v.len && (v.done_clk as usize) > v.ff_tail * 8, "CONF_DONE in the ff tail");
        assert!(v.len > s8::STG_FILE_LEN && v.len < s8::STG_FILE_LEN + 256, "a stage-0-sized file");
        k += 1;
    }
};

// ---- the expected mapping -------------------------------------------------------

/// The v5.5 prediction for one candidate line: its F256 ball and that
/// ball's code (`ep2c5_pullcode.csv`; char k = variant k). `code: None`: a
/// dedicated clock input (no weak pull-up in any variant: all-0 expected).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expect {
    pub ball: &'static str,
    pub code: Option<&'static str>,
}

/// In [`CANDIDATES`] order (`i=` of the log). Fable's audit, checked against
/// `tools/pinfind/ep2c5_pullcode.csv` and `ep2c5_padmap.csv` (ep2c5 branch,
/// 6a9adddf): every ball's code there is the one here. PA28 has no v5.5
/// signal; R14 is Fable's guess (a free Column I/O ball, GND* in v5.5).
#[rustfmt::skip]
pub const EXPECT: [Expect; NPINS] = [
    Expect { ball: "M11", code: Some("1101000011") }, // PB9 D0
    Expect { ball: "L11", code: Some("0010111100") }, // PB10 D1
    Expect { ball: "T14", code: Some("1101000101") }, // PB11 D2
    Expect { ball: "R13", code: Some("0010111001") }, // PB12 D3
    Expect { ball: "R12", code: Some("1101001001") }, // PB13 D4
    Expect { ball: "N12", code: Some("1100111000") }, // PB14 D5
    Expect { ball: "T7", code: Some("0001111100") }, // PB15 D6
    Expect { ball: "T8", code: Some("0010010111") }, // PB16 D7
    Expect { ball: "K1", code: Some("1110101000") }, // PB25 D8
    Expect { ball: "K4", code: Some("0001010111") }, // PB26 D9
    Expect { ball: "K5", code: Some("1110100100") }, // PB27 D10
    Expect { ball: "J4", code: Some("1110100001") }, // PB28 D11
    Expect { ball: "P3", code: Some("1110010001") }, // PB29 D12
    Expect { ball: "L4", code: Some("0001101110") }, // PB30 D13
    Expect { ball: "M4", code: Some("1110001100") }, // PB31 D14
    Expect { ball: "T12", code: Some("0010110101") }, // PB6 D15
    Expect { ball: "N11", code: Some("1101001100") }, // PB7 A0/NBS0
    Expect { ball: "R11", code: Some("1101011000") }, // PB8 A1
    Expect { ball: "R5", code: Some("1110000101") }, // PC0 A2
    Expect { ball: "T5", code: Some("0001111001") }, // PC1 A3
    Expect { ball: "R4", code: Some("1110000110") }, // PC2 A4
    Expect { ball: "T4", code: Some("0001110110") }, // PC3 A5
    Expect { ball: "P4", code: Some("1110001001") }, // PC4 A6
    Expect { ball: "P5", code: Some("0001110101") }, // PC5 A7
    Expect { ball: "T3", code: Some("1110001010") }, // PC6 A8
    Expect { ball: "M12", code: Some("0011000111") }, // PB19 NRD
    Expect { ball: "K2", code: Some("0001001111") }, // PB23 NWE
    Expect { ball: "R8", code: Some("1101100100") }, // PC17 NCS3
    Expect { ball: "T9", code: Some("0010011011") }, // PC15 NBS1
    Expect { ball: "T11", code: Some("0010011110") }, // PA22 IRQn
    Expect { ball: "R9", code: Some("1101100010") }, // PA30 RSTn
    Expect { ball: "H16", code: None }, // PA21 CLK48_PCK0 (dedicated clock input)
    Expect { ball: "R14", code: Some("0010111010") }, // PA28 CLK48_PWMH0 (no v5.5 signal)
];

/// `code` as bits: bit k = char k is '1'. Panics (at compile time in a
/// const) on anything but ten '0' / '1'.
pub const fn code_bits(code: &str) -> u16 {
    let b = code.as_bytes();
    assert!(b.len() == NVAR);
    let mut v = 0u16;
    let mut k = 0;
    while k < NVAR {
        match b[k] {
            b'1' => v |= 1 << k,
            b'0' => {}
            _ => panic!("a code is ten 0 / 1"),
        }
        k += 1;
    }
    v
}

/// The expected code of line `i` (0 for a dedicated clock input).
pub const fn expected_bits(i: usize) -> u16 {
    match EXPECT[i].code {
        Some(c) => code_bits(c),
        None => 0,
    }
}

const _: () = {
    let mut i = 0;
    while i < NPINS {
        let c = expected_bits(i);
        match EXPECT[i].code {
            Some(_) => assert!(c.count_ones() == 5, "a weight-5 codeword"),
            None => assert!(c == 0),
        }
        let mut j = i + 1;
        while j < NPINS {
            assert!(EXPECT[i].code.is_none() || c != expected_bits(j), "two lines, one ball");
            j += 1;
        }
        i += 1;
    }
    // Every variant has lines expected held low and lines expected fast:
    // each measurement is its own user-mode control.
    let mut k = 0;
    while k < NVAR {
        let mut ones = 0;
        let mut i = 0;
        while i < NPINS {
            ones += (expected_bits(i) >> k) & 1;
            i += 1;
        }
        assert!(ones > 0 && (ones as usize) < NPINS);
        k += 1;
    }
};

/// Line `r`'s code bit in a variant: `Some(true)` fast (high by the 20 us
/// read: a pull-up), `Some(false)` held (still low at 1 ms: no pull-up, user
/// mode), `None` neither (or not driven): no bit.
pub fn code_bit(r: &PinRes) -> Option<bool> {
    if r.f & (MF_COLLISION | MF_SKIP_COLL | MF_SKIP_STATE | MF_SKIP_TRIP) != 0 {
        return None;
    }
    let fast = r.lv & (1 << FAST_CP) != 0;
    let held = r.lv & (1 << (NCP - 1)) == 0;
    match (fast, held) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}
/// The read that decides "fast" (20 us).
pub const FAST_CP: usize = 3;
const _: () = assert!(CP_NS[FAST_CP] == 20_000 && CP_NS[NCP - 1] == 1_000_000);

// ---- the measurement slots ---------------------------------------------------------

/// `ph=` of the sweep-10 log: `M_U`, one per variant, `M_U2`.
pub const SLOT_U: u8 = 0;
pub const SLOT_U2: u8 = NVAR as u8 + 1;
pub const NSLOT: usize = NVAR + 2;
pub const fn slot_of(k: usize) -> u8 {
    k as u8 + 1
}
const _: () = assert!(NSLOT == 12 && slot_of(NVAR - 1) + 1 == SLOT_U2);

// ---- one variant --------------------------------------------------------------------

/// What one variant did (`PF s10 v` line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report10 {
    pub k: u8,
    /// The load to CONF_DONE: sweep 8's fields (`hold` unused).
    pub a: FullReport,
    /// The rest of the file after the stop (real bits), and how it ended
    /// (`RS_*`).
    pub rest: u32,
    pub rest_code: u8,
    /// The [`EXTRA_CLOCKS`] DATA = 1 clocks.
    pub extra: u32,
    pub extra_code: u8,
    /// The status lines right before the measurement ([`L_NONE`]: none).
    pub line: u8,
    /// CONF_DONE stop to nCONFIG low, accounted ([`FR_DONE`] only).
    pub hold_us: u32,
    /// The measurement ran.
    pub measured: bool,
    /// [`FR_DONE`] and the clock within [`DONE_TOL`] of the prediction.
    pub done_ok: bool,
}

impl Report10 {
    pub(crate) const fn new(k: u8) -> Self {
        Report10 {
            k,
            a: s8::FullReport::new(),
            rest: 0,
            rest_code: RS_NOT_RUN,
            extra: 0,
            extra_code: RS_NOT_RUN,
            line: L_NONE,
            hold_us: 0,
            measured: false,
            done_ok: false,
        }
    }
}

/// Is `clk` the predicted CONF_DONE clock of variant `k`, within [`DONE_TOL`]?
pub const fn done_ok(k: usize, clk: u32) -> bool {
    let p = VARIANTS[k].done_clk;
    clk + DONE_TOL >= p && clk <= p + DONE_TOL
}

/// One variant, after nCONFIG has been sunk (the sweep, or the variant
/// before). `make_source` gives its stream (`VARIANTS[k].len` bytes);
/// `on_done` is called once, right after the clock stopped on CONF_DONE
/// (the firmware arms its SysTick hold cap there); `measure(slot, lines)`
/// measures every candidate line and returns its time in us.
///
/// 1. Sweep 8's start (re-arm, guarded handshake, CONF_DONE low, DATA0 /
///    DCLK high, outputs on). The stream; after every DCLK rising edge
///    nSTATUS and CONF_DONE together; CONF_DONE high or nSTATUS low stops
///    the clock at that sample; data over with neither: up to
///    [`FULL_PAD_CAP`] DATA = 1 clocks, watched the same way.
/// 2. Only for CONF_DONE high ([`FR_DONE`]): `on_done`; the rest of the
///    stopping byte and of the file with its real data, then the
///    [`EXTRA_CLOCKS`], nSTATUS watched after every clock (a low sample
///    stops it); DCLK / DATA0 back to inputs; M. Nothing starts that could
///    take the accounted hold past [`HOLD_CAP_US`].
/// 3. DCLK / DATA0 inputs, nCONFIG low, sweep 8's post samples.
///
/// nCONFIG is low on return, DCLK / DATA0 inputs, whatever happened.
pub fn variant_load<P, C, S, F, D, M>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    k: usize,
    make_source: F,
    on_done: D,
    measure: &mut M,
) -> Report10
where
    P: LinePins,
    C: PsClock,
    S: PsSource,
    F: FnOnce() -> S,
    D: FnOnce(),
    M: FnMut(u8, u8) -> u32,
{
    load_measure(p, pins, clk, k as u8, VARIANTS[k].len, VARIANTS[k].done_clk, slot_of(k), make_source, on_done, measure)
}

/// [`variant_load`] for any whole-file stream: `tag` goes into
/// [`Report10::k`], `raw_len` is the file's length, `done_clk` the
/// predicted CONF_DONE clock (checked within [`DONE_TOL`]), `slot` the
/// measurement's slot (`measure(slot, lines)`). Same steps, same caps
/// (`ps-sweep11` loads its scan core with it).
#[allow(clippy::too_many_arguments)]
pub fn load_measure<P, C, S, F, D, M>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    tag: u8,
    raw_len: usize,
    done_clk: u32,
    slot: u8,
    make_source: F,
    on_done: D,
    measure: &mut M,
) -> Report10
where
    P: LinePins,
    C: PsClock,
    S: PsSource,
    F: FnOnce() -> S,
    D: FnOnce(),
    M: FnMut(u8, u8) -> u32,
{
    let mut r = Report10::new(tag);
    // 1.
    r.a.code = s8::start(p, pins, clk, &mut r.a);
    let mut src = None;
    let mut cur = None;
    if r.a.code == 0 {
        let mut s = make_source();
        let (code, c) = s9::to_conf_done(p, pins, clk, raw_len, &mut s, &mut r.a);
        r.a.code = code;
        cur = c;
        src = Some(s);
    }
    pins.release_data_outputs(false);
    r.a.tripped = pins.tripped();

    // 2.
    if r.a.code == FR_DONE {
        r.done_ok = r.a.clk + DONE_TOL >= done_clk && r.a.clk <= done_clk + DONE_TOL;
        on_done();
        let mut h = s9::Hold { us: 0, phase: PHASE_MAX_US };
        let left = (raw_len as u32 * 8).saturating_sub(r.a.clk) + 8;
        // B and C together, then one phase, must fit.
        r.rest_code = if pins.tripped() {
            RS_TRIPPED
        } else if !h.fits(s9::bits_us(left) + s9::bits_us(EXTRA_CLOCKS)) {
            RS_HOLD
        } else if pins.lines() & L_NSTATUS == 0 {
            RS_DROP
        } else if !pins.enable_data_outputs() {
            RS_REFUSED
        } else {
            match src.as_mut() {
                Some(s) => s9::rest_of_file(p, pins, clk, raw_len, s, cur, &r.a, &mut r.rest),
                None => RS_SHORT,
            }
        };
        drop(src.take());
        h.us += s9::bits_us(r.rest);
        // C, straight after B (the outputs still on), only after a whole B.
        if r.rest_code == RS_OK {
            r.extra_code = if pins.tripped() {
                RS_TRIPPED
            } else if pins.lines() & L_NSTATUS == 0 {
                RS_DROP
            } else {
                s9::extra_clocks(p, pins, clk, &mut r.extra)
            };
            h.us += s9::bits_us(r.extra);
        }
        pins.release_data_outputs(false);
        // M: no DCLK / DATA0 output; only inside the cap.
        if !pins.tripped() && h.us as u64 + h.phase as u64 <= HOLD_CAP_US as u64 {
            let l = pins.lines();
            r.line = l;
            r.measured = true;
            let t = measure(slot, l);
            h.us = h.us.saturating_add(t);
        }
        r.hold_us = h.us;
    }
    drop(src);

    // 3.
    pins.release_data_outputs(false);
    pins.assert_nconfig();
    for (j, &gap) in POST_GAP_US.iter().enumerate() {
        if gap != 0 {
            clk.delay_us(gap);
        }
        r.a.post[j] = pins.lines();
    }
    r.a.tripped |= pins.tripped();
    r
}

// ---- the run ------------------------------------------------------------------------

/// `stop=` of the run: every variant went.
pub const STOP_NONE: u8 = 0;
/// A variant was not started: the deadline would not have left time for it.
pub const STOP_TIME: u8 = 1;
/// The deadline (or the hold cap) had tripped.
pub const STOP_TRIP: u8 = 2;

/// What [`run10`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run10 {
    /// Bit `slot` set = that measurement ran.
    pub ran: u16,
    /// Variants started, and measured.
    pub nvar: u8,
    pub nmeas: u8,
    /// `STOP_*`; `at`: the first variant not started (NVAR if none).
    pub stop: u8,
    pub at: u8,
    pub tripped: bool,
}

/// The run after the gate (nCONFIG sunk by the sweep). `make_source(k)`:
/// variant k's stream; `may_start(k)`: is there time for variant k
/// (firmware: the deadline left against [`VAR_BUDGET_MS`]); `on_done`: at
/// each variant's CONF_DONE; `measure(slot, lines)`; `report(&r)`: after
/// each variant, nCONFIG low (the firmware logs there).
///
/// `M_U`, the variants in order, `M_U2`. A variant that does not reach
/// CONF_DONE is not measured; the next one still runs. A trip ends the
/// variants; `M_U2` is then not measured either.
#[allow(clippy::too_many_arguments)]
pub fn run10<P, C, S, F, G, D, M, R>(
    p: &PsProfile,
    pins: &mut P,
    clk: &mut C,
    mut make_source: F,
    mut may_start: G,
    mut on_done: D,
    mut measure: M,
    mut report: R,
) -> Run10
where
    P: LinePins,
    C: PsClock,
    S: PsSource,
    F: FnMut(usize) -> S,
    G: FnMut(usize) -> bool,
    D: FnMut(),
    M: FnMut(u8, u8) -> u32,
    R: FnMut(&Report10),
{
    let mut run = Run10 { ran: 0, nvar: 0, nmeas: 0, stop: STOP_NONE, at: NVAR as u8, tripped: false };
    pins.assert_nconfig();
    if !pins.tripped() {
        let l = pins.lines();
        run.ran |= 1 << SLOT_U;
        measure(SLOT_U, l);
    }
    for k in 0..NVAR {
        if pins.tripped() {
            run.stop = STOP_TRIP;
            run.at = k as u8;
            break;
        }
        if !may_start(k) {
            run.stop = STOP_TIME;
            run.at = k as u8;
            break;
        }
        run.nvar += 1;
        let r = variant_load(p, pins, clk, k, || make_source(k), &mut on_done, &mut measure);
        if r.measured {
            run.ran |= 1 << slot_of(k);
            run.nmeas += 1;
        }
        report(&r);
    }
    pins.release_data_outputs(false);
    pins.assert_nconfig();
    if !pins.tripped() {
        let l = pins.lines();
        run.ran |= 1 << SLOT_U2;
        measure(SLOT_U2, l);
    }
    run.tripped = pins.tripped();
    run
}

// ---- time budget ----------------------------------------------------------------

/// One variant: its data, the padding and the extra clocks at
/// [`BUDGET_NS_PER_BIT`], one phase, the post samples, the handshake.
pub const fn var_budget_ms(k: usize) -> u64 {
    (VARIANTS[k].len as u64 * 8 + FULL_PAD_CAP as u64 + EXTRA_CLOCKS as u64) * BUDGET_NS_PER_BIT / 1_000_000
        + PHASE_MAX_US as u64 / 1_000
        + POST_TOTAL_US as u64 / 1_000
        + BUDGET_ATTEMPT_MS
}
/// [`var_budget_ms`] of the longest variant (the firmware's per-variant
/// time check, with [`VAR_MARGIN_MS`]).
pub const VAR_BUDGET_MS: u64 = {
    let mut m = 0;
    let mut k = 0;
    while k < NVAR {
        if var_budget_ms(k) > m {
            m = var_budget_ms(k);
        }
        k += 1;
    }
    m
};
pub const VAR_MARGIN_MS: u64 = 500;
/// Everything after the gate: the ten variants and the two U phases.
pub const BUDGET_FULL_MS: u64 = {
    let mut ms = 2 * PHASE_MAX_US as u64 / 1_000;
    let mut k = 0;
    while k < NVAR {
        ms += var_budget_ms(k);
        k += 1;
    }
    ms
};
/// The whole run after the 10 s wait, in ms.
pub const BUDGET_MS: u64 = {
    let mut bits = 0u64;
    let mut i = 0;
    while i < ATTEMPTS.len() {
        bits += ATTEMPTS[i].cut as u64 * 8;
        i += 1;
    }
    bits * BUDGET_NS_PER_BIT / 1_000_000 + ATTEMPTS.len() as u64 * BUDGET_ATTEMPT_MS + BUDGET_FULL_MS
};
/// One build: the budget with the firmware's 2 s margin stays well under
/// the 30 s limit.
const _: () = assert!(BUDGET_MS + 2_000 <= 24_000, "ps-sweep10 must fit one 30 s run with margin");
/// The per-variant hold: rest (<= 1 byte + the tail) and extra clocks and
/// one phase, far inside the cap.
const _: () = assert!(
    (8 * 8 + EXTRA_CLOCKS as u64) * BUDGET_NS_PER_BIT / 1_000 + (PHASE_MAX_US as u64) < (HOLD_CAP_US as u64) / 4
);
