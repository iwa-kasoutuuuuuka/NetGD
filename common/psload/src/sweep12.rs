//! `ps-sweep12`: Run A of the Run 4 plan (`docs/research/ag16k-ps-plan-run4.md`
//! section 2, plan for this build `docs/research/ag16k-ps-plan-sweep12.md`).
//! Input only on the Dreamcast side: the EP2C5F256 scan2 core (ep2c5 branch,
//! `fpga/scan2-ep2c5`, register map `docs/research/ep2c5-scan2.md`) in three
//! I/O variants ([`VARIANTS`]: v0 weak pull-up on, v1 pull-up off on the 33
//! DC_* balls and C4 / C5, v2 bus hold on the 33 DC_* balls), loaded one
//! after the other in one power-on. Per variant, in user mode:
//!
//! 1. the sweep-11 T0 regression (the 63 fixed words, ID first and last);
//!    any mismatch aborts the variant (nothing else on it runs);
//! 2. the g1x ID and status ([`A_G_ID`], [`G_ID`]);
//! 3. PCK0 (48 MHz) on PA21 -> H16, g1x clear, scan clear, g1x arm and the
//!    scan core's own G1 observation (0xF2) together; one g1x window
//!    (2^[`G_WIN_LOG2`] H16 ticks, 5.59 s); the scan observation off; every
//!    scan T3 word and the g1x items of [`READ_PLAN`] through the pointer;
//!    PCK0 off; nCONFIG low.
//!
//! The bus, the drive lines and their rules are sweep 11's (re-exported):
//! only [`DRIVE_MASK`] lines, only open-drain low, PA21 push-pull only as
//! PCK0; the data lines are never outputs. Nothing new is driven, and on the
//! Dreamcast side nothing at all (the scan2 core has no G1 output).
//!
//! # Fitting three variants in flash
//!
//! The three files are Quartus-compressed (zero-nibble groups) and differ
//! only in the first ~1,540 groups (the I/O configuration); after that the
//! compressed streams are the same nibbles, shifted by a fixed nibble count.
//! The firmware embeds v0 whole (LZMA) and, for v1 / v2, the compressed
//! prefix up to the first group after the last difference (raw bytes); the
//! rest of the variant is v0's nibble stream from [`Variant::base_nib`] on,
//! then [`PAD_NIB`] to the file's length ([`Patched`]). build.rs checks the
//! rebuilt bytes against the file (SHA-256) and the firmware decodes every
//! variant to its length and POSIX cksum before anything is driven.
//!
//! Pure: host tests and `tools/pinfind/psmodel.py --sweep 12` read this
//! file.

pub use crate::sweep11::*;

use crate::sweep8 as s8;
use crate::sweep10 as s10;
use crate::PsSource;
/// `stop=` of the run (sweep 10's codes): every variant went / one was not
/// started for lack of time / something had tripped.
pub use crate::sweep10::{STOP_NONE, STOP_TIME, STOP_TRIP};

// ---- the variants -------------------------------------------------------------------

/// One scan2 bitstream. `len`, `sha256`, `cksum` pin the file (build.rs
/// refuses any other); `hdr_bits` the header's bit count (bytes 0x15..0x19,
/// LE); `ff_tail` where the trailing ff run starts; `done_clk` the
/// predicted CONF_DONE clock (header bits - 17, as for every
/// stage-0-shaped file so far). `pre_nibs` / `base_nib`: the delta against
/// v0 ([`Patched`]; 0 / 0 for v0 itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub v: u8,
    pub len: usize,
    pub cksum: u32,
    pub sha256: &'static str,
    pub hdr_bits: u32,
    pub ff_tail: usize,
    pub done_clk: u32,
    pub pre_nibs: u32,
    pub base_nib: u32,
}

/// `H:\OpenGDEmu-ep2c5\out-ci\scan2-run1\scan2-ep2c5-v<v>-rbf\scan2_v<v>.rbf`
/// (CI run 46019207933, gate PASS for each). Read by psmodel
/// (`parse_variants12`): one entry per line.
#[rustfmt::skip]
pub const VARIANTS: [Variant; 3] = [
    Variant { v: 0, len: 84146, cksum: 2164389627, sha256: "d36c10dd661a7568f0463086312d20817fc277eee60c7e228ef3b7a4a1208c4d", hdr_bits: 673168, ff_tail: 84099, done_clk: 673151, pre_nibs: 0, base_nib: 0 },
    Variant { v: 1, len: 84135, cksum: 1949716470, sha256: "d85c9e386ed678b3b915c415112c2a7a990686c8abea48a034d29b50cc48e450", hdr_bits: 673076, ff_tail: 84088, done_clk: 673059, pre_nibs: 3077, base_nib: 3100 },
    Variant { v: 2, len: 84178, cksum: 424708, sha256: "96b534e572daf35bb15722b9ad99ec63be02c733605cd04aa7c1cb10fbdebae4", hdr_bits: 673424, ff_tail: 84131, done_clk: 673407, pre_nibs: 3164, base_nib: 3100 },
];
pub const NVAR: usize = VARIANTS.len();
/// What each variant changes against scan (ep2c5-scan2.md "Variants").
pub const VARIANT_DESC: [&str; NVAR] = [
    "weak pull-up on (as scan)",
    "weak pull-up off: 33 DC_* balls + C4, C5",
    "pull-up off, bus hold on: 33 DC_* balls",
];
/// The nibble [`Patched`] appends once v0 has run out (the files end in an
/// ff run).
pub const PAD_NIB: u8 = 0xF;
/// Bytes before the first zero-nibble group (16 x ff and three 9-byte
/// header copies).
pub const HEAD_BYTES: usize = 43;
pub const DONE_TOL: u32 = s10::DONE_TOL;
/// Report tags (`k=` of the load report) and the measurement slot.
pub const TAG0: u8 = 120;
pub const SLOT: u8 = 1;

const _: () = {
    let mut k = 0;
    while k < NVAR {
        let v = VARIANTS[k];
        assert!(v.v as usize == k);
        assert!(v.hdr_bits as usize <= v.len * 8 && v.hdr_bits as usize + 8 > v.len * 8);
        assert!(v.done_clk + s10::DONE_BEFORE_END == v.hdr_bits);
        assert!(v.ff_tail < v.len && v.done_clk as usize > v.ff_tail * 8, "CONF_DONE in the ff tail");
        assert!(v.sha256.len() == 64);
        assert!(v.pre_nibs as usize <= 2 * v.len && v.pre_nibs as usize >= 2 * HEAD_BYTES || k == 0);
        k += 1;
    }
    assert!(VARIANTS[0].pre_nibs == 0 && VARIANTS[0].base_nib == 0);
};

/// Is `clk` variant `k`'s predicted CONF_DONE clock, within [`DONE_TOL`]?
pub const fn done_ok(k: usize, clk: u32) -> bool {
    let d = VARIANTS[k].done_clk;
    clk + DONE_TOL >= d && clk <= d + DONE_TOL
}

/// The longest variant.
pub const MAX_LEN: usize = {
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

/// Variant `k` from v0's stream: the first `pre_nibs` nibbles from
/// `prefix` (low nibble of each byte first, the wire order), then v0's
/// nibbles from `base_nib` on, then [`PAD_NIB`], up to `len` bytes. For v0
/// (`pre_nibs` = `base_nib` = 0) it is v0 itself.
pub struct Patched<I> {
    base: I,
    prefix: &'static [u8],
    pre_nibs: u32,
    skip: u32,
    len_nibs: u32,
    pos: u32,
    /// v0's next nibble if it is the high half of a byte already read.
    hi: Option<u8>,
    base_done: bool,
    /// Nibbles taken from v0 (skipped ones included).
    base_used: u32,
}

impl<I: Iterator<Item = u8>> Patched<I> {
    pub fn new(base: I, prefix: &'static [u8], v: &Variant) -> Self {
        assert!(prefix.len() * 2 >= v.pre_nibs as usize);
        Patched {
            base,
            prefix,
            pre_nibs: v.pre_nibs,
            skip: v.base_nib,
            len_nibs: v.len as u32 * 2,
            pos: 0,
            hi: None,
            base_done: false,
            base_used: 0,
        }
    }

    fn base_nib(&mut self) -> u8 {
        if let Some(h) = self.hi.take() {
            self.base_used += 1;
            return h;
        }
        if self.base_done {
            return PAD_NIB;
        }
        match self.base.next() {
            Some(b) => {
                self.hi = Some(b >> 4);
                self.base_used += 1;
                b & 15
            }
            None => {
                self.base_done = true;
                PAD_NIB
            }
        }
    }

    fn nib(&mut self) -> u8 {
        let p = self.pos;
        self.pos += 1;
        if p < self.pre_nibs {
            // Skip v0's head here, one nibble per prefix nibble, so the
            // decoder's work stays spread over the stream (no long DCLK
            // gap where the prefix ends).
            if self.base_used < self.skip && !self.base_done {
                self.base_nib();
            }
            let b = self.prefix[(p / 2) as usize];
            return if p % 2 == 0 { b & 15 } else { b >> 4 };
        }
        while self.base_used < self.skip && !self.base_done {
            self.base_nib();
        }
        self.base_nib()
    }

    /// v0 ran out before the end (the pad nibbles were used).
    pub fn padded(&self) -> bool {
        self.base_done
    }
    pub fn inner(&self) -> &I {
        &self.base
    }
}

impl<I: Iterator<Item = u8>> Iterator for Patched<I> {
    type Item = u8;
    #[inline]
    fn next(&mut self) -> Option<u8> {
        if self.pos >= self.len_nibs {
            return None;
        }
        let lo = self.nib();
        let hi = self.nib();
        Some(lo | hi << 4)
    }
}

impl<I: PsSource> PsSource for Patched<I> {
    fn failed(&self) -> bool {
        self.base.failed()
    }
    fn produced(&self) -> u32 {
        self.pos / 2
    }
}

// ---- the g1x register map (ep2c5-scan2.md) -------------------------------------------

pub const A_G_ID: u8 = 0x41;
pub const G_ID: u16 = 0x5C21;
pub const A_G_ST: u8 = 0x42;
pub const A_G_PTR: u8 = 0x43;
pub const A_G_LO: u8 = 0x45;
pub const A_G_HI: u8 = 0x46;
pub const A_G_WIN: u8 = 0x47;
/// Commands (side effect on NRD rising; each returns the status).
pub const A_G_CLR: u8 = 0x48;
pub const A_G_ARM: u8 = 0x49;
pub const A_G_STOP: u8 = 0x4A;
pub const A_G_P0: u8 = 0x4B;
pub const A_G_INC: u8 = 0x4C;
pub const A_G_NEXT: u8 = 0x4D;
pub const A_G_NOP: u8 = 0x4E;
/// The g1x window: 2^28 H16 ticks.
pub const G_WIN_LOG2: u16 = 28;
/// Status bits.
pub const GS_CLR: u16 = 1 << 0;
pub const GS_ARM: u16 = 1 << 1;
pub const GS_STOP: u16 = 1 << 2;
pub const GS_ZERO: u16 = 1 << 3;
pub const GS_RUN: u16 = 1 << 4;
pub const GS_DONE: u16 = 1 << 5;
pub const GS_FROZEN: u16 = 1 << 6;
pub const GS_ARM_SEEN: u16 = 1 << 7;
pub const GS_TAG_MASK: u16 = 0xFF00;
pub const GS_TAG: u16 = 0xA000;
/// The expected status words: right after the clear (clr_g, zeroing),
/// ready, running, frozen.
pub const GST_CLEARING: u16 = 0xA009;
pub const GST_READY: u16 = 0xA000;
pub const GST_RUNNING: u16 = 0xA092;
pub const GST_FROZEN: u16 = 0xA0E2;

/// Every g1x address (and 0x40 / 0x44 / 0x4F, which stay scan words).
pub const fn is_g1x(addr: u8) -> bool {
    addr >= 0x41 && addr <= 0x4E && addr != 0x44
}

const _: () = {
    // T0 never touches g1x; the g1x addresses are scan echo words in
    // sweep 11's model (no T0 entry depends on them).
    let mut i = 0;
    while i < NT0 {
        assert!(!is_g1x(T0_ADDRS[i]));
        i += 1;
    }
    assert!(matches!(model(A_G_ID), Some(0xA541)));
    assert!(GST_FROZEN & GS_FROZEN != 0 && GST_RUNNING & GS_RUN != 0);
    assert!(GST_CLEARING == GS_TAG | GS_CLR | GS_ZERO);
};

// ---- the items (ptr = region * 32 + entry) --------------------------------------------

/// Signal index k of regions 0 / 9 (item 294): B4, RDn, CSn1, CSn0, WRn,
/// DMACKn, RSTn, C4.
pub const SIG: [&str; 8] = ["B4", "RDn", "CSn1", "CSn0", "WRn", "DMACKn", "RSTn", "C4"];
/// (region, entries read from entry 0). Everything else reads 0 by design
/// and is not read.
pub const READ_PLAN: [(u8, u8); 10] = [(0, 22), (1, 8), (2, 8), (3, 8), (4, 8), (5, 8), (6, 8), (7, 32), (8, 32), (9, 8)];
pub const NITEMS: usize = {
    let mut n = 0;
    let mut i = 0;
    while i < READ_PLAN.len() {
        n += READ_PLAN[i].1 as usize;
        i += 1;
    }
    n
};
const _: () = assert!(NITEMS == 142);

/// Index into the flat item array of (region, entry), if read.
pub const fn idx(region: u8, entry: u8) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < READ_PLAN.len() {
        if READ_PLAN[i].0 == region {
            assert!(entry < READ_PLAN[i].1);
            return n + entry as usize;
        }
        n += READ_PLAN[i].1 as usize;
        i += 1;
    }
    panic!("region not read")
}
/// Region 0.
pub const fn i_rise(k: usize) -> usize {
    idx(0, k as u8)
}
pub const fn i_fall(k: usize) -> usize {
    idx(0, 8 + k as u8)
}
/// {B4, RDn} = 00, 01, 10, 11 (B4 is the high bit).
pub const fn i_lvl(c: usize) -> usize {
    idx(0, 16 + c as u8)
}
pub const I_W4: usize = idx(0, 20);
pub const I_QR: usize = idx(0, 21);
/// Regions 1..4: B4 rise age since the last RDn fall, RDn rise, CSn1 fall,
/// CSn1 rise. 5: B4 high width, 6: RDn low width. 7: read bins, 8: write
/// bins.
pub const R_AGE_RDF: u8 = 1;
pub const R_AGE_RDR: u8 = 2;
pub const R_AGE_CSF: u8 = 3;
pub const R_AGE_CSR: u8 = 4;
pub const R_W_B4: u8 = 5;
pub const R_W_RD: u8 = 6;
pub const R_RD_BIN: u8 = 7;
pub const R_WR_BIN: u8 = 8;
pub const I_TICKS: usize = idx(9, 0);
pub const I_ASYNC_B4: usize = idx(9, 1);
pub const I_ASYNC_RD: usize = idx(9, 2);
pub const I_RD_LOW: usize = idx(9, 3);
pub const I_RD_PER: usize = idx(9, 4);
pub const I_DATA: usize = idx(9, 5);
pub const I_LEVELS: usize = idx(9, 6);
pub const I_WIN: usize = idx(9, 7);
/// The AltStatus poll's protocol bin: {CSn0, CSn1, A2, A1, A0} = 1 0 110.
pub const BIN_ALTSTATUS: usize = 22;
/// Bin labels of the age histograms (ticks) and the width histograms.
pub const AGE_BINS: [&str; 8] = ["0", "1", "2", "3", "4-7", "8-15", "16-63", ">=64"];
pub const WIDTH_BINS: [&str; 8] = ["1", "2", "3-4", "5-8", "9-16", "17-64", "65-1024", ">1024"];

pub fn hist(items: &[u32; NITEMS], region: u8) -> [u32; 8] {
    let mut h = [0u32; 8];
    for (e, v) in h.iter_mut().enumerate() {
        *v = items[idx(region, e as u8)];
    }
    h
}

// ---- the verdict (the testbench's rule, ep2c5-scan2.md "Simulation") -----------------

pub const V_NONE: u8 = 0;
pub const V_H1: u8 = 1;
pub const V_H2: u8 = 2;
pub const V_H3: u8 = 3;
/// Shares in percent for H1: short B4 pulses (1..2 ticks) and B4 rises
/// 0..3 ticks after an RDn edge.
pub const H1_SHORT_PCT: u32 = 90;
pub const H1_COIN_PCT: u32 = 90;

/// The numbers the verdict uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub b4_rises: u32,
    pub b4_async: u32,
    pub short: u32,
    pub long: u32,
    /// B4 rises 0..3 ticks after an RDn fall or rise.
    pub coin_rd: u32,
    /// The same after a CSn1 fall or rise.
    pub coin_cs: u32,
    pub rd_falls: u32,
    /// Reads in the AltStatus bin, and in any other read bin; write bins.
    pub rd_alt: u32,
    pub rd_other: u32,
    pub wr_all: u32,
    pub verdict: u8,
}

pub fn summarize(items: &[u32; NITEMS]) -> Summary {
    let rd0 = hist(items, R_AGE_RDF);
    let rd1 = hist(items, R_AGE_RDR);
    let cs0 = hist(items, R_AGE_CSF);
    let cs1 = hist(items, R_AGE_CSR);
    let w = hist(items, R_W_B4);
    let mut s = Summary {
        b4_rises: items[i_rise(0)],
        b4_async: items[I_ASYNC_B4],
        short: w[0] + w[1],
        long: w[6] + w[7],
        coin_rd: rd0[..4].iter().sum::<u32>() + rd1[..4].iter().sum::<u32>(),
        coin_cs: cs0[..4].iter().sum::<u32>() + cs1[..4].iter().sum::<u32>(),
        rd_falls: items[i_fall(1)],
        ..Summary::default()
    };
    for e in 0..32u8 {
        let r = items[idx(R_RD_BIN, e)];
        if e as usize == BIN_ALTSTATUS {
            s.rd_alt = r;
        } else {
            s.rd_other += r;
        }
        s.wr_all += items[idx(R_WR_BIN, e)];
    }
    let nb = s.b4_rises as u64;
    s.verdict = if nb == 0 {
        V_NONE
    } else if items[i_lvl(0)] == 0 && items[i_lvl(3)] == 0 {
        V_H2
    } else if s.short as u64 * 100 >= nb * H1_SHORT_PCT as u64 && s.coin_rd as u64 * 100 >= nb * H1_COIN_PCT as u64 {
        V_H1
    } else {
        V_H3
    };
    s
}

// ---- timing, hold and budget -----------------------------------------------------------

/// The g1x window at PCK0 (48 MHz), ms (5,592.4).
pub const G_WIN_MS: u32 = ((1u64 << G_WIN_LOG2) * 1000 / PCK0_HZ as u64) as u32;
/// Poll the status for `frozen` this long after the arm, at most.
pub const G_FROZEN_TIMEOUT_MS: u32 = G_WIN_MS + 1_000;
/// Poll period while the window runs.
pub const G_POLL_MS: u32 = 100;
/// After the clear's second read, before the arm (zeroing: 32 ticks).
pub const G_ZERO_NS: u32 = 10_000;
/// The tests' own time per variant, generously: T0 and the readout (well
/// under 1 s) plus the window.
pub const TESTS_MS: u64 = 1_000 + G_FROZEN_TIMEOUT_MS as u64;
/// CONF_DONE to nCONFIG low, the SysTick cap per variant.
pub const HOLD_HARD_MS: u32 = 9_000;
const _: () = assert!(TESTS_MS + 500 < HOLD_HARD_MS as u64);

/// One variant: its data, padding and extra clocks at 4 us a bit, the
/// tests, the post samples, the handshake.
pub const fn var_budget_ms(k: usize) -> u64 {
    (VARIANTS[k].len as u64 * 8 + s8::FULL_PAD_CAP as u64 + EXTRA_CLOCKS as u64) * s8::BUDGET_NS_PER_BIT / 1_000_000
        + TESTS_MS
        + s8::POST_TOTAL_US as u64 / 1_000
        + s8::BUDGET_ATTEMPT_MS
}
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
/// Everything after the gate: the three variants.
pub const BUDGET_FULL_MS: u64 = {
    let mut ms = 0;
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
    bits * s8::BUDGET_NS_PER_BIT / 1_000_000 + ATTEMPTS.len() as u64 * s8::BUDGET_ATTEMPT_MS + BUDGET_FULL_MS
};
/// The firmware's deadline after the 10 s wait for this run (sweep 11: 30 s
/// for one load; three 5.6 s windows need more).
pub const LOAD_LIMIT_MS: u32 = 45_000;
const _: () = assert!(BUDGET_MS + 2_000 + 3 * VAR_MARGIN_MS <= LOAD_LIMIT_MS as u64 - 5_000, "ps-sweep12 must fit its deadline with margin");

// ---- abort codes (sweep 11's, plus) ------------------------------------------------------

/// T0 did not match the model (the variant is not tested further).
pub const AB_T0: u8 = 6;
/// The g1x ID or a status word was not as modelled.
pub const AB_G1X: u8 = 7;
/// PCK0 did not come up.
pub const AB_PCK: u8 = 8;
/// The window did not freeze in time.
pub const AB_FROZEN: u8 = 9;
