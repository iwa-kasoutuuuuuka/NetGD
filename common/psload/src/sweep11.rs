//! `ps-sweep11`: the eleventh AG16K PS run ("Run 3" of the Fable plan).
//! Sweep 10 mapped the 33 candidate MCU lines to F256 balls (pad-identical
//! to v5.5). This run loads the EP2C5F256 scan core (ep2c5 branch 49e1192c,
//! `fpga/scan-ep2c5/scan_core.v`, [`SCAN`]) once and, in user mode, reads it
//! over a bit-banged bus: address A1..A8, NCS3 and NRD as GPIO, D0..D15
//! always MCU inputs (the core drives them while NCS3 and NRD are both low).
//!
//! Plan: `docs/research/ag16k-ps-plan-sweep11.md`.
//!
//! 1. The gate of sweep 9 ([`ATTEMPTS`]), both exact, or nothing else runs.
//! 2. The scan core: sweep 8's start, the stream to CONF_DONE (checked
//!    against [`Scan::done_clk`] within [`DONE_TOL`]), the rest of the file,
//!    the [`EXTRA_CLOCKS`], then the tests (the measurement of
//!    `sweep10::load_measure`), nCONFIG low, sweep 8's post samples.
//! 3. Tests (firmware, `pinfind.rs` `s11`): T0 logic patterns ([`T0_ADDRS`]
//!    against [`model`]), T1 raw levels with each test line ([`TEST_LINES`])
//!    pulled low in turn.
//!
//! Every line the firmware ever moves after the load is in [`DRIVE_MASK`]
//! (the bus lines and the test lines), and only open-drain low; the data
//! lines ([`DATA_MASK`]) are never outputs.
//!
//! Pure: host tests and `tools/pinfind/psmodel.py --sweep 11` read this
//! file. Everything of sweep 9 is re-exported (the gate, the time base);
//! [`BUDGET_FULL_MS`] and [`BUDGET_MS`] are this run's.

pub use crate::sweep9::*;

use crate::sweep8 as s8;
use crate::sweep10 as s10;

// ---- the scan core ------------------------------------------------------------------

/// The one bitstream. `len`, `sha256`, `cksum` pin the file (build.rs
/// refuses any other); `hdr_bits` is the bit count of its header (bytes
/// 0x15..0x19, LE; here exactly 8 x `len`); `ff_tail` where its trailing ff
/// run starts; `done_clk` the predicted CONF_DONE clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scan {
    pub len: usize,
    pub cksum: u32,
    pub sha256: &'static str,
    pub hdr_bits: u32,
    pub ff_tail: usize,
    pub done_clk: u32,
}

/// `H:\OpenGDEmu-ep2c5\out-ci\scan-run1\scan-ep2c5-rbf\scan.rbf` (CI run
/// 45855092435, gate PASS). The prediction: header bits - 17, as for every
/// stage-0-shaped file so far (sweep 8, 9b, 10).
pub const SCAN: Scan = Scan {
    len: 68796,
    cksum: 2365140708,
    sha256: "600fced48f13100c986d32ab96be151d10ac6b26f4575ff6885d35c8cdb216c1",
    hdr_bits: 550368,
    ff_tail: 68749,
    done_clk: 550351,
};
pub const DONE_TOL: u32 = s10::DONE_TOL;
/// The scan's report tag (`PF s11 load k=`) and measurement slot.
pub const SCAN_TAG: u8 = 11;
pub const SCAN_SLOT: u8 = 1;

const _: () = {
    assert!(SCAN.hdr_bits as usize == SCAN.len * 8);
    assert!(SCAN.done_clk + s10::DONE_BEFORE_END == SCAN.hdr_bits);
    assert!(SCAN.ff_tail < SCAN.len && SCAN.done_clk as usize > SCAN.ff_tail * 8, "CONF_DONE in the ff tail");
    assert!(SCAN.sha256.len() == 64);
};

/// Is `clk` the predicted CONF_DONE clock, within [`DONE_TOL`]?
pub const fn done_ok(clk: u32) -> bool {
    clk + DONE_TOL >= SCAN.done_clk && clk <= SCAN.done_clk + DONE_TOL
}

// ---- the bus --------------------------------------------------------------------------

const A: u8 = 0;
const B: u8 = 1;
const C: u8 = 2;

/// `addr[i]` of the core = MCU address line A(i+1) (scan.v
/// `assign addr[i] = p_<ball>; // MCU A<i+1>`), on the v5.5 SMC pins
/// (sweep 10: pad-identical): A1 PB8 (R11), A2..A8 PC0..PC6 (R5 T5 R4 T4 P4
/// P5 T3). The "address" of every read here is that 8-bit value; the
/// MCU's byte address plays no part (no SMC).
#[rustfmt::skip]
pub const ADDR_PINS: [u8; 8] = [
    pin(B, 8), pin(C, 0), pin(C, 1), pin(C, 2), pin(C, 3), pin(C, 4), pin(C, 5), pin(C, 6),
];
/// NCS3 (R8) and NRD (M12, `MCU_NRE`), active low.
pub const NCS_PIN: u8 = pin(C, 17);
pub const NRD_PIN: u8 = pin(B, 19);
/// D0..D15 (all PIOB): M11 L11 T14 R13 R12 N12 T7 T8 K1 K4 K5 J4 P3 L4 M4 T12.
#[rustfmt::skip]
pub const DATA_PINS: [u8; 16] = [
    pin(B, 9), pin(B, 10), pin(B, 11), pin(B, 12), pin(B, 13), pin(B, 14), pin(B, 15), pin(B, 16),
    pin(B, 25), pin(B, 26), pin(B, 27), pin(B, 28), pin(B, 29), pin(B, 30), pin(B, 31), pin(B, 6),
];

const fn mask_of(pins: &[u8]) -> [u32; 3] {
    let mut m = [0u32; 3];
    let mut i = 0;
    while i < pins.len() {
        m[(pins[i] / 32) as usize] |= 1 << (pins[i] % 32);
        i += 1;
    }
    m
}

/// The data word from a PIOB PDSR read.
pub const fn data_of(piob: u32) -> u16 {
    let mut d = 0u16;
    let mut i = 0;
    while i < 16 {
        if piob >> (DATA_PINS[i] % 32) & 1 != 0 {
            d |= 1 << i;
        }
        i += 1;
    }
    d
}

/// Per port, the address lines to pull low for `addr` (a 0 bit = low; a 1
/// bit = released, high by the pull-ups).
pub const fn addr_low_mask(addr: u8) -> [u32; 3] {
    let mut m = [0u32; 3];
    let mut i = 0;
    while i < 8 {
        if addr >> i & 1 == 0 {
            m[(ADDR_PINS[i] / 32) as usize] |= 1 << (ADDR_PINS[i] % 32);
        }
        i += 1;
    }
    m
}

// ---- the test lines (T1) ------------------------------------------------------------

/// No raw bit expected (the line is on no FPGA ball).
pub const NO_RAW: u8 = 0xff;

/// One MCU line that is not part of the bus protocol, pulled low on its own
/// in T1. `raw`: the raw index of its expected ball (ep2c5_scan.csv).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestLine {
    pub pin: u8,
    pub name: &'static str,
    pub ball: &'static str,
    pub raw: u8,
}

/// The table read by psmodel (`parse_tlines11`): one entry per line.
#[rustfmt::skip]
pub const TEST_LINES: [TestLine; 9] = [
    TestLine { pin: pin(B, 7), name: "PB7", ball: "N11", raw: 55 },
    TestLine { pin: pin(B, 23), name: "PB23", ball: "K2", raw: 17 },
    TestLine { pin: pin(C, 15), name: "PC15", ball: "T9", raw: 42 },
    TestLine { pin: pin(A, 22), name: "PA22", ball: "T11", raw: 46 },
    TestLine { pin: pin(A, 30), name: "PA30", ball: "R9", raw: 43 },
    TestLine { pin: pin(A, 21), name: "PA21", ball: "H16", raw: 80 },
    TestLine { pin: pin(A, 28), name: "PA28", ball: "R14", raw: 60 },
    TestLine { pin: pin(A, 26), name: "PA26", ball: "N8", raw: 37 },
    TestLine { pin: pin(B, 18), name: "PB18", ball: "-", raw: NO_RAW },
];
pub const NTEST: usize = TEST_LINES.len();

const fn test_pins() -> [u8; NTEST] {
    let mut p = [0u8; NTEST];
    let mut i = 0;
    while i < NTEST {
        p[i] = TEST_LINES[i].pin;
        i += 1;
    }
    p
}

/// The bus outputs (address, NCS3, NRD).
pub const BUS_MASK: [u32; 3] = {
    let a = mask_of(&ADDR_PINS);
    let c = mask_of(&[NCS_PIN, NRD_PIN]);
    [a[0] | c[0], a[1] | c[1], a[2] | c[2]]
};
pub const TEST_MASK: [u32; 3] = mask_of(&test_pins());
/// The only lines this run moves after the load (open-drain low).
pub const DRIVE_MASK: [u32; 3] = [BUS_MASK[0] | TEST_MASK[0], BUS_MASK[1] | TEST_MASK[1], BUS_MASK[2] | TEST_MASK[2]];
/// Never an output.
pub const DATA_MASK: [u32; 3] = mask_of(&DATA_PINS);

/// The bus balls in the raw words (ep2c5_scan.csv): (raw index, addr bit
/// 0..7, or 8 = NCS3, 9 = NRD). During a read of raw word n (address
/// [`RAW0`] + n) these read the address bits, NCS3 and NRD low.
#[rustfmt::skip]
pub const BUS_RAW: [(u8, u8); 10] = [
    (47, 0), (35, 1), (34, 2), (33, 3), (32, 4), (31, 5), (30, 6), (29, 7), (41, 8), (61, 9),
];

const _: () = {
    let mut p = 0;
    while p < 3 {
        assert!(BUS_MASK[p] & TEST_MASK[p] == 0, "a test line is a bus line");
        assert!(DRIVE_MASK[p] & DATA_MASK[p] == 0, "a data line would be driven");
        p += 1;
    }
    assert!(DATA_MASK[0] == 0 && DATA_MASK[2] == 0, "data_of reads PIOB only");
    assert!(DATA_MASK[1].count_ones() == 16);
    assert!(BUS_MASK[0].count_ones() + BUS_MASK[1].count_ones() + BUS_MASK[2].count_ones() == 10);
    assert!(TEST_MASK[0].count_ones() + TEST_MASK[1].count_ones() + TEST_MASK[2].count_ones() == NTEST as u32);
    // Never a PS line (PA23 DATA0, PA24 DCLK, PA25 nCONFIG, PB1, PB2).
    assert!(DRIVE_MASK[0] & ((1 << 23) | (1 << 24) | (1 << 25)) == 0);
    assert!(DRIVE_MASK[1] & ((1 << 1) | (1 << 2)) == 0);
    // Nor SWD-adjacent / SD / UART / button (sweep 9's list without the LED
    // PB18, which T1 pulls low on purpose).
    assert!(DRIVE_MASK[0] & 0x0010_19FF == 0);
};

// ---- the register map (scan_core.v) --------------------------------------------------

pub const A_ID: u8 = 0x00;
pub const A_STATUS: u8 = 0x06;
pub const A_WIN: u8 = 0x07;
/// Raw levels: word n at 0x60 + n, n = 0..8 (raw index i = bit i % 16 of
/// word i / 16; 142 inputs, the top two bits of word 8 read 0).
pub const RAW0: u8 = 0x60;
pub const NRAW: usize = 9;
pub const NRAW_BITS: usize = 142;
pub const WIN_LOG2: u16 = 22;
/// Reads with a side effect (latched on NRD rising): clear, arm window, G1
/// on, G1 off, and the no-op 0xF4.
pub const A_CLR: u8 = 0xF0;
pub const A_ARM_W: u8 = 0xF1;
pub const A_ARM_G: u8 = 0xF2;
pub const A_OFF_G: u8 = 0xF3;
pub const A_NOP: u8 = 0xF4;

/// The word the core returns at `addr`, if it does not depend on time or
/// pins: `None` for status, raw / seen / toggle / counter / capture words
/// and 0xF0..0xF7. The case order of scan_core.v: the one-hot override
/// (0x01, 0x02, ... 0x80) comes last there and wins over everything; then
/// the case on `addr[7:4]`; unmapped = `{8'hA5, addr}`.
pub const fn model(addr: u8) -> Option<u16> {
    let echo = 0xA500 | addr as u16;
    match addr {
        0x01 => return Some(0xB001),
        0x02 => return Some(0xB102),
        0x04 => return Some(0xB204),
        0x08 => return Some(0xB308),
        0x10 => return Some(0xB410),
        0x20 => return Some(0xB520),
        0x40 => return Some(0xB640),
        0x80 => return Some(0xB780),
        _ => {}
    }
    let lo = addr & 15;
    match addr >> 4 {
        0x0 => match lo {
            0 => Some(0xC0DE),
            3 => Some(0x3F21),
            5 => Some(0x5CA1),
            6 => None,
            7 => Some(WIN_LOG2),
            _ => Some(echo),
        },
        0x3 => Some(1u16 << lo),
        0x5 => Some(!(1u16 << lo)),
        0x6 | 0x7 | 0x9 => {
            if lo <= 8 {
                None
            } else {
                Some(echo)
            }
        }
        0xA | 0xC | 0xD | 0xE => None,
        0xB => {
            if lo == 0 {
                None
            } else {
                Some(echo)
            }
        }
        0xF => {
            if lo <= 7 {
                None
            } else {
                Some(echo)
            }
        }
        _ => Some(echo), // 0x1, 0x2, 0x4, 0x8 (one-hots above)
    }
}

/// T0, in order: the constants, walking 1, walking 0, the address one-hot
/// words, then unmapped addresses (the echo puts the address on D0..D7)
/// chosen to set and clear every address bit. Every entry has a
/// [`model`] word; none has a side effect. The ID is read first and last.
#[rustfmt::skip]
pub const T0_ADDRS: [u8; 63] = [
    0x00, 0x03, 0x05, 0x07,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F,
    0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F,
    0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80,
    0x0B, 0x0D, 0x0E, 0x11, 0x22, 0x44, 0x88, 0x1F, 0x2F, 0x4F, 0x8F, 0x7F, 0xBF, 0xFE, 0xFD, 0xFB, 0xFF, 0x6A,
    0x00,
];
pub const NT0: usize = T0_ADDRS.len();

const _: () = {
    let mut i = 0;
    while i < NT0 {
        assert!(model(T0_ADDRS[i]).is_some(), "a T0 address without a fixed word");
        assert!(T0_ADDRS[i] < A_CLR || T0_ADDRS[i] > 0xF7, "a T0 address with a side effect");
        i += 1;
    }
    // Every address bit is both 0 and 1 in some T0 read.
    let mut b = 0;
    while b < 8 {
        let mut z = false;
        let mut o = false;
        let mut j = 0;
        while j < NT0 {
            if T0_ADDRS[j] >> b & 1 == 0 {
                z = true;
            } else {
                o = true;
            }
            j += 1;
        }
        assert!(z && o);
        b += 1;
    }
};

/// The levels the bus balls must show in raw word `n` (read at
/// [`RAW0`] + n): (raw bit within the word, level) for the ones in it.
pub fn bus_raw_expect(n: usize) -> impl Iterator<Item = (u8, bool)> {
    let addr = RAW0 + n as u8;
    BUS_RAW.iter().filter(move |&&(i, _)| i as usize / 16 == n).map(move |&(i, what)| {
        let level = match what {
            0..=7 => addr >> what & 1 != 0,
            _ => false, // NCS3 and NRD are low during the read
        };
        (i % 16, level)
    })
}

// ---- clock counters (T2) ------------------------------------------------------------

/// The 8 dedicated clock balls, clk index 0..7 (mk_scan.CLOCKS).
pub const CLOCKS: [&str; 8] = ["H1", "H2", "J1", "J2", "H15", "H16", "J15", "J16"];
/// H16 (v5.5 CLK_48_MHz, MCU PA21 / PCK0): the window and G1 reference.
pub const REF_CI: usize = 5;
/// J2: v5.5 CLK_11_2896_MHz (from the Dreamcast).
pub const J2_CI: usize = 3;
pub const PA21_PIN: u8 = pin(A, 21);
const _: () = assert!(TEST_LINES[5].pin == PA21_PIN && TEST_LINES[5].raw == 80);
/// Free-running edge count of clock `ci` (32 bit): low / high half.
pub const fn fc_addr(ci: usize, hi: bool) -> u8 {
    0xC0 | (ci as u8) << 1 | hi as u8
}
/// Windowed edge count of clock `ci` (24 bit): bits 15..0 / bits 23..16.
pub const fn wc_addr(ci: usize, hi: bool) -> u8 {
    0xD0 | (ci as u8) << 1 | hi as u8
}
/// Status word bits.
pub const ST_CLR: u16 = 1 << 0;
pub const ST_ARM_W: u16 = 1 << 1;
pub const ST_ARM_G: u16 = 1 << 2;
pub const ST_WIN_RUN: u16 = 1 << 3;
pub const ST_WIN_DONE: u16 = 1 << 4;
pub const ST_G_EN: u16 = 1 << 5;
pub const ST_TAG: u16 = 0xF000;
pub const ST_TAG_VAL: u16 = 0x5000;
pub const fn st_cap_n(st: u16) -> u8 {
    (st >> 8 & 15) as u8
}

/// T2a: PA21 pulses (push-pull, only with the ID read as modelled) after a
/// clear and the window arm. H16's free-running count must be exactly
/// this; its windowed count this minus the arm synchroniser and window
/// start ([`T2A_WC_LAG`] edges: 2 to sync the arm, 1 to start the window, 2
/// to sync the window into H16's own counter).
pub const T2A_PULSES: u32 = 4096;
pub const T2A_WC_LAG: u32 = 5;
pub const T2A_LOW_NS: u32 = 1_000;
pub const T2A_HIGH_NS: u32 = 1_000;
/// Pulses per interrupt-masked chunk.
pub const T2A_CHUNK: u32 = 64;
/// T2b: free-running counts of all 8 clocks, [`T2B_REPS`] times, each over
/// [`T2B_GAP_MS`] timed by the DWT cycle counter (PA21 idle: H16 reads 0).
pub const T2B_REPS: usize = 3;
pub const T2B_GAP_MS: u32 = 100;
/// T2c: PCK0 (MCK / 2 = 48 MHz) on PA21, one full window (2^22 H16
/// cycles, 87.4 ms); then the frozen windowed counts: Hz = wc x
/// [`PCK0_HZ`] / 2^22. H16's own windowed count is exactly 2^22.
pub const PCK0_HZ: u32 = 48_000_000;
pub const T2C_TIMEOUT_MS: u32 = 500;
/// The J2 clock and the tolerances psmodel uses.
pub const J2_HZ: u32 = 11_289_600;

/// Hz from a count over `cyc` core cycles at `mck_hz` (0 if no time).
pub const fn hz(count: u32, cyc: u32, mck_hz: u32) -> u32 {
    if cyc == 0 {
        0
    } else {
        (count as u64 * mck_hz as u64 / cyc as u64) as u32
    }
}
/// Hz from a windowed count (window = 2^[`WIN_LOG2`] cycles of [`PCK0_HZ`]).
pub const fn win_hz(wc: u32) -> u32 {
    ((wc as u64 * PCK0_HZ as u64) >> WIN_LOG2) as u32
}

// ---- G1 observation (T3) ------------------------------------------------------------

/// The 33 DC_* balls in G1 index order (mk_scan.DC_ORDER): name, raw index.
#[rustfmt::skip]
pub const DC: [(&str, u8); 33] = [
    ("DATA0", 110), ("DATA1", 107), ("DATA2", 100), ("DATA3", 102), ("DATA4", 85), ("DATA5", 98),
    ("DATA6", 83), ("DATA7", 93), ("DATA8", 97), ("DATA9", 84), ("DATA10", 99), ("DATA11", 91),
    ("DATA12", 106), ("DATA13", 101), ("DATA14", 109), ("DATA15", 111),
    ("ADDR0", 134), ("ADDR1", 137), ("ADDR2", 140), ("CSn0", 135), ("CSn1", 141),
    ("RDn", 117), ("WRn", 126), ("DMACKn", 120), ("RSTn", 92),
    ("INTRQ", 136), ("DMARQ", 116), ("IORDY", 127),
    ("CDCLK", 11), ("SCK", 138), ("SDAT", 139), ("LRCK", 10), ("EMPH", 125),
];
pub const NDC: usize = DC.len();
/// The drive's outputs to the Dreamcast (the core drives nothing): no
/// toggle expected while the Dreamcast idles at the BIOS menu.
pub const DC_OUT_ONLY: [usize; 7] = [25, 26, 27, 29, 30, 31, 32];

pub const A_SEEN0: u8 = 0x70;
pub const A_SEEN1: u8 = 0x90;
/// Toggle counters: word n at 0xA0 + n (n = 0..15), counter 2n in the low
/// byte and 2n+1 in the high byte; counter 32 in the low byte of 0xB0.
pub const A_TOG: u8 = 0xA0;
pub const A_TOG_TAIL: u8 = 0xB0;
pub const NTOG_WORDS: usize = 17;
pub const fn tog_addr(n: usize) -> u8 {
    if n < 16 {
        A_TOG + n as u8
    } else {
        A_TOG_TAIL
    }
}
/// Toggle counter `j` (DC index) from the 17 words.
pub const fn tog_of(words: &[u16; NTOG_WORDS], j: usize) -> u8 {
    let w = words[j / 2];
    if j % 2 == 0 {
        w as u8
    } else {
        (w >> 8) as u8
    }
}
/// Captures: word k (DC_DATA) at 0xE0 + 2k, {valid, CSn1, ADDR2..0} at
/// 0xE1 + 2k, k = 0..7.
pub const A_CAP: u8 = 0xE0;
pub const NCAP_WORDS: usize = 16;
pub const A_WCNT: u8 = 0xF5;
pub const A_OT_LO: u8 = 0xF6;
pub const A_OT_HI: u8 = 0xF7;
/// G1 observation time (H16 = PCK0, 48 MHz): oticks = this x 48,000.
pub const T3_OBS_MS: u32 = 3_000;
/// After the off read, before the reads (g_en drops 2 H16 cycles later).
pub const T3_OFF_NS: u32 = 10_000;

const _: () = {
    let mut j = 0;
    while j < NDC {
        assert!((DC[j].1 as usize) < NRAW_BITS);
        let mut k = j + 1;
        while k < NDC {
            assert!(DC[j].1 != DC[k].1);
            k += 1;
        }
        j += 1;
    }
    assert!(model(A_SEEN0).is_none() && model(A_SEEN1 + 8).is_none() && model(A_TOG_TAIL).is_none());
};

// ---- bus timing (firmware) -----------------------------------------------------------

/// Address lines set (released or low) to NCS3 low; NCS3 low to NRD low;
/// NRD low to the first data sample; between the two samples; NRD high to
/// NCS3 high; NCS3 high to the next read. Generous: the release edges come
/// from pull-ups only (the MCU's and the core's weak ones).
pub const T_ADDR_NS: u32 = 4_000;
pub const T_CS_NS: u32 = 1_000;
pub const T_RD_NS: u32 = 3_000;
pub const T_SAMPLE_NS: u32 = 500;
pub const T_RDH_NS: u32 = 4_000;
pub const T_IDLE_NS: u32 = 2_000;
/// T1: a test line low to the raw reads; released to the next line (PA21 /
/// H16 has only the MCU's pull-up).
pub const T1_LOW_NS: u32 = 20_000;
pub const T1_REL_NS: u32 = 100_000;

// ---- abort codes ------------------------------------------------------------------------

/// `ab=` of the tests: 0 none.
pub const AB_NONE: u8 = 0;
/// The deadline / hold cap had tripped.
pub const AB_TRIP: u8 = 1;
/// nSTATUS or CONF_DONE not high (the core is not configured).
pub const AB_LINES: u8 = 2;
/// T0: every word read 0xFFFF (nothing drives D0..D15: no core answering).
pub const AB_DEAD: u8 = 3;
/// The time base did not count.
pub const AB_TB: u8 = 4;
/// A drive line was not a plain PIO input at boot (nothing is driven).
pub const AB_BOOT: u8 = 5;

// ---- hold and budget ---------------------------------------------------------------------

/// CONF_DONE to nCONFIG low, the firmware's SysTick cap for this run.
pub const HOLD_HARD_MS: u32 = 8_000;
/// The tests' own time, generously (budget).
pub const TESTS_MS: u64 = 1_500 + T3_OBS_MS as u64;

/// The scan core's load and the tests.
pub const BUDGET_FULL_MS: u64 = (SCAN.len as u64 * 8 + s8::FULL_PAD_CAP as u64 + EXTRA_CLOCKS as u64) * s8::BUDGET_NS_PER_BIT
    / 1_000_000
    + TESTS_MS
    + s8::POST_TOTAL_US as u64 / 1_000
    + s8::BUDGET_ATTEMPT_MS;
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
const _: () = assert!(BUDGET_MS + 2_000 <= 24_000, "ps-sweep11 must fit one 30 s run with margin");
const _: () = assert!(TESTS_MS < HOLD_HARD_MS as u64);
