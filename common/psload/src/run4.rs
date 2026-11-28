//! `ps-run4`: Run B of the Run 4 plan (`docs/research/ag16k-ps-plan-run4.md`
//! section 3, build notes `docs/research/ag16k-ps-plan-run4-fw.md`): the
//! v55g image (the v5.5 core behind `g1gate.v`, ep2c5 branch, register map
//! `H:\OpenGDEmu-ep2c5\docs\research\ep2c5-v55g.md`, authoritative) loaded
//! once, then, in wrapper mode with the core held in reset, the gated G1
//! output walk of [`WALK`], one ball at a time.
//!
//! Everything on the MCU side is sweep 11's (re-exported): the bit-banged
//! bus (A1..A8, NCS3, NRD open-drain low only; D0..D15 never outputs), the
//! test lines (PA26 = N8 wrapper mode, PA28 = R14 master enable, PA30 = R9
//! MCU_RSTn, open-drain low only), PCK0 on PA21 (H16), the gate of sweep 9.
//! The Dreamcast side is driven only by g1gate's pulse engine, armed by
//! command reads (0x40..0xFF) of the wrapper map, never by the core
//! (`core_run` is never set, no group enable is ever issued).
//!
//! Pure: host tests (`tests/run4.rs`) and `tools/pinfind/psmodel.py --run4`
//! read this file. [`WALK`] is the one table to edit when the G1 map
//! changes; psmodel parses it (one entry per line).

pub use crate::sweep11::*;

use crate::sweep8 as s8;
use crate::sweep10 as s10;
pub use crate::sweep10::{STOP_NONE, STOP_TIME, STOP_TRIP};

// ---- the image -----------------------------------------------------------------------

/// The one bitstream. `len`, `sha256`, `cksum` pin the file (build.rs
/// refuses any other); `hdr_bits` the header's bit count (bytes
/// 0x15..0x19, LE); `ff_tail` where the trailing ff run starts;
/// `done_clk` the predicted CONF_DONE clock (header bits - 17, as for every
/// stage-0-shaped file so far).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub len: usize,
    pub cksum: u32,
    pub sha256: &'static str,
    pub hdr_bits: u32,
    pub ff_tail: usize,
    pub done_clk: u32,
}

/// `H:\OpenGDEmu-ep2c5\out-ci\v55g-run1\v55g-ep2c5-rbf\v55g.rbf` (CI run
/// 46038161175, `ep2c5gate.py --v55g` PASS). Read by psmodel
/// (`parse_table_r4`).
pub const V55G: Image = Image {
    len: 86999,
    cksum: 3406778782,
    sha256: "e1af92f4a56ed3147a67b399ac22ca15200c0bdeb73e42a4964600ef930ed526",
    hdr_bits: 695988,
    ff_tail: 86952,
    done_clk: 695971,
};
pub const DONE_TOL: u32 = s10::DONE_TOL;
/// The load report's tag and the measurement slot.
pub const TAG: u8 = 40;
pub const SLOT: u8 = 1;

const _: () = {
    assert!(V55G.hdr_bits as usize <= V55G.len * 8 && V55G.hdr_bits as usize + 8 > V55G.len * 8);
    assert!(V55G.done_clk + s10::DONE_BEFORE_END == V55G.hdr_bits);
    assert!(V55G.ff_tail < V55G.len && V55G.done_clk as usize > V55G.ff_tail * 8, "CONF_DONE in the ff tail");
    assert!(V55G.sha256.len() == 64);
};

/// Is `clk` the predicted CONF_DONE clock, within [`DONE_TOL`]?
pub const fn done_ok(clk: u32) -> bool {
    clk + DONE_TOL >= V55G.done_clk && clk <= V55G.done_clk + DONE_TOL
}

// ---- the three wrapper lines (sweep 11 test lines) ---------------------------------------

/// PA26 -> N8 (`G_WRAPn`): low = wrapper mode (the core never sees CS).
pub const WRAP_PIN: u8 = TEST_LINES[7].pin;
/// PA28 -> R14 (`G_MASTERn`): low = G1 outputs allowed. Released FIRST on
/// every exit.
pub const MASTER_PIN: u8 = TEST_LINES[6].pin;
/// PA30 -> R9 (`MCU_RSTn`): low = the core held in reset (it also needs
/// `core_run`, which this run never sets).
pub const CORE_RST_PIN: u8 = TEST_LINES[4].pin;
const _: () = {
    assert!(TEST_LINES[7].pin == pin(0, 26) && TEST_LINES[7].raw == 37); // N8
    assert!(TEST_LINES[6].pin == pin(0, 28) && TEST_LINES[6].raw == 60); // R14
    assert!(TEST_LINES[4].pin == pin(0, 30) && TEST_LINES[4].raw == 43); // R9
};

// ---- the wrapper read map (g1gate.v, N8 low; addr = A8..A1) ---------------------------------

pub const W_ID: u8 = 0x00;
pub const W_VER: u8 = 0x01;
pub const W_ST: u8 = 0x02;
pub const W_FAULT_LO: u8 = 0x03;
pub const W_FAULT_HI: u8 = 0x04;
/// First fault: 15 valid, 14..13 mode, 12..8 ball, 7..0 ARM seq.
pub const W_F0: u8 = 0x05;
/// First fault G1 levels [15:0], [31:16], {7'd0, [32], pulse count}.
pub const W_FLV0: u8 = 0x06;
pub const W_FLV1: u8 = 0x07;
pub const W_FLV2: u8 = 0x08;
/// Staging: 12 long, 11 rest, 10..9 W, 8..7 mode, 4..0 ball.
pub const W_STAGE: u8 = 0x09;
/// ARM seq [15:8], staging N-1 [5:0].
pub const W_SEQ: u8 = 0x0B;
pub const W_PULSES: u8 = 0x0D;
pub const W_FOLLOW: u8 = 0x0E;
pub const W_MIS: u8 = 0x0F;
pub const W_VALID_LO: u8 = 0x10;
pub const W_VALID_HI: u8 = 0x11;
/// AltStatus reads, other CS reads, CS writes, DMACKn falls, DC_RSTn
/// falls, INTRQ rises (16 bit each, cleared by [`C_CLEAR`]).
pub const W_ALT: u8 = 0x12;
pub const W_RDO: u8 = 0x13;
pub const W_WR: u8 = 0x14;
pub const W_DMACK: u8 = 0x15;
pub const W_RST: u8 = 0x16;
pub const W_INTRQ: u8 = 0x17;
/// Live G1 levels [15:0] (DATA), [31:16], {RSTn, 2'b0, captures, 3'b0,
/// grp_en[6:1], 0}.
pub const W_LV0: u8 = 0x18;
pub const W_LV1: u8 = 0x19;
pub const W_LV2: u8 = 0x1A;
/// Active engine settings: {mask, mode, W, 2'b0, rest, 0}; {ball, 5'b0, N-1}.
pub const W_ACT0: u8 = 0x1B;
pub const W_ACT1: u8 = 0x1C;
/// Walking 1 at 0x30..0x3F.
pub const W_WALK1: u8 = 0x30;

pub const ID_WORD: u16 = 0x5C55;
pub const VERSION: u16 = 0x0001;

/// Status bits (0x02).
pub const ST_ARMED: u16 = 1 << 0;
pub const ST_DRIVING: u16 = 1 << 1;
pub const ST_DONE: u16 = 1 << 2;
pub const ST_EXPIRED: u16 = 1 << 3;
pub const ST_FAULT: u16 = 1 << 4;
pub const ST_MASTER: u16 = 1 << 5;
pub const ST_WRAP: u16 = 1 << 6;
pub const ST_RSTN: u16 = 1 << 7;
pub const ST_ALIVE: u16 = 1 << 8;
pub const ST_CORE_RUN: u16 = 1 << 9;
pub const ST_RST_FELL: u16 = 1 << 10;
pub const ST_MDROP: u16 = 1 << 11;
/// The last ARM's result (15..12): 0 ok, else the refusal code.
pub const fn st_ref(st: u16) -> u8 {
    (st >> 12) as u8
}

/// Before H16 runs every register is at its configuration value: the
/// status word reads 0 (the synchronised wrapper / master / DC_RSTn copies
/// and `alive` power up "not allowed").
pub const ST_PRE: u16 = 0x0000;
/// H16 running, wrapper mode, DC_RSTn high, master released.
pub const ST_IDLE: u16 = ST_WRAP | ST_RSTN | ST_ALIVE;
/// The same with R14 held low.
pub const ST_HELD: u16 = ST_IDLE | ST_MASTER;
/// The bits that must stay exactly as [`ST_HELD`] during the walk (the
/// engine bits 0..3 and the ARM result move).
pub const ST_HEALTH_MASK: u16 = 0x0FF0;
/// Staging (0x09) after configuration: ball 31 (none), everything else 0.
pub const STAGE_RESET: u16 = 0x001F;
/// 0x1A with nothing captured and no group enabled: RSTn high.
pub const LV2_IDLE: u16 = 0x8000;
pub const LV2_MASK: u16 = 0xFFFE;

/// The words readable before H16 runs (combinational from the address
/// pins): ID, version, status, every walking-1 word, the `{0xA5, addr}`
/// echo on the unmapped addresses below 0x40, and command addresses (they
/// return the status; with H16 stopped no command can execute), ID last.
#[rustfmt::skip]
pub const PRE_ADDRS: [u8; 30] = [
    0x00, 0x01, 0x02,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F,
    0x1D, 0x1E, 0x1F, 0x28, 0x2A, 0x2D, 0x2F,
    0x40, 0x80, 0xFF,
    0x00,
];
pub const NPRE: usize = PRE_ADDRS.len();

/// The word at `addr` before H16 runs (`None`: not a fixed word).
pub const fn pre_model(addr: u8) -> Option<u16> {
    match addr {
        0x00 => Some(ID_WORD),
        0x01 => Some(VERSION),
        0x02 => Some(ST_PRE),
        0x1D..=0x1F | 0x28..=0x2F => Some(0xA500 | addr as u16),
        0x30..=0x3F => Some(1u16 << (addr & 15)),
        0x40..=0xFF => Some(ST_PRE),
        _ => None,
    }
}

const _: () = {
    let mut i = 0;
    while i < NPRE {
        assert!(pre_model(PRE_ADDRS[i]).is_some());
        i += 1;
    }
    // Every address line both 0 and 1 in some pre read.
    let mut b = 0;
    while b < 8 {
        let (mut z, mut o) = (false, false);
        let mut j = 0;
        while j < NPRE {
            if PRE_ADDRS[j] >> b & 1 == 0 {
                z = true;
            } else {
                o = true;
            }
            j += 1;
        }
        assert!(z && o);
        b += 1;
    }
    assert!(PRE_ADDRS[0] == W_ID && PRE_ADDRS[NPRE - 1] == W_ID);
};

// ---- commands (reads of 0x40..0xFF; executed at the end of the read) ------------------------

pub const fn c_ball(b: u8) -> u8 {
    0x80 + b
}
pub const fn c_mode(m: u8) -> u8 {
    0xA0 + m
}
pub const fn c_w(w: u8) -> u8 {
    0xA4 + w
}
pub const fn c_rest(r: bool) -> u8 {
    0xA8 + r as u8
}
pub const fn c_exp(long: bool) -> u8 {
    0xAA + long as u8
}
/// N-1 = `n` (0..63): N pulses / periods / reads.
pub const fn c_n(n: u8) -> u8 {
    0xC0 + n
}
pub const C_ARM: u8 = 0xB0;
pub const C_STOP: u8 = 0xB1;
pub const C_CLEAR: u8 = 0xB3;

/// Engine modes this run uses (mode 0 passive is not needed: the MCU
/// times the passive windows; mode 3 is Phase C and is never issued).
pub const MODE_LEVEL: u8 = 1;
pub const MODE_OPP: u8 = 2;

/// The only command addresses the firmware may read (`source_on` =
/// `ps-run4-source`). Allowed: balls 2..23 (0 INTRQ / 1 DMARQ only with
/// `source_on`), modes 1 / 2, W 0..2, rest, expiry, ARM, STOP, CLEAR, N.
/// NOT allowed: 0x40..0x7F (Phase C pattern / mask), 0xA0 / 0xA3 (modes 0 /
/// 3), 0xA7 (W 3, unused), 0xB2 (RELEASE, unused), 0xB4 / 0xB5 (core_run),
/// 0xB8..0xBF (group enables), balls >= 24.
pub const fn cmd_allowed(a: u8, source_on: bool) -> bool {
    match a {
        0x80 | 0x81 => source_on,
        0x82..=0x97 | 0xA1 | 0xA2 | 0xA4..=0xA6 | 0xA8..=0xAB | 0xB0 | 0xB1 | 0xB3 | 0xC0..=0xFF => true,
        _ => false,
    }
}
const _: () = {
    let mut s = 0;
    while s < 2 {
        let on = s == 1;
        assert!(!cmd_allowed(0xA3, on) && !cmd_allowed(0xA0, on) && !cmd_allowed(0xB4, on) && !cmd_allowed(0xB5, on));
        assert!(!cmd_allowed(0x40, on) && !cmd_allowed(0x7F, on) && !cmd_allowed(0x98, on) && !cmd_allowed(0xB9, on));
        assert!(!cmd_allowed(0xA7, on) && !cmd_allowed(0xB2, on) && !cmd_allowed(0xBE, on));
        assert!(cmd_allowed(c_mode(MODE_LEVEL), on) && cmd_allowed(c_mode(MODE_OPP), on) && cmd_allowed(C_ARM, on));
        assert!(cmd_allowed(C_STOP, on) && cmd_allowed(C_CLEAR, on));
        s += 1;
    }
    assert!(!cmd_allowed(c_ball(0), false) && !cmd_allowed(c_ball(1), false));
    assert!(cmd_allowed(c_ball(0), true) && cmd_allowed(c_ball(1), true));
};

// ---- the G1 balls and the walk ---------------------------------------------------------------

/// Pulse width codes (W): 0 0.25 us, 1 0.5 us, 2 1 us.
pub const W_0US25: u8 = 0;
pub const W_0US5: u8 = 1;
pub const W_1US: u8 = 2;
/// The probe's width: the first opposite-level step on every ball is
/// 0.25 us (and small N); the full width only after it passed (v55g
/// safety review, 2026-11-28).
pub const W_PROBE: u8 = W_0US25;

/// One G1 ball of g1gate and its walk step. `b` = g1gate ball index (0
/// INTRQ, 1 DMARQ, 2 IORDY, 3..18 DATA0..15, 19 CDCLK, 20 SCK, 21 SDAT, 22
/// LRCK, 23 EMPH); `group` = g1gate group (1..6); `rest` = the level it
/// rests at (Run A, `ag16k-ps-runs-20261124.md` 19.4; the ARM is refused
/// if the ball is elsewhere); `w` = width code of the opposite pulses
/// (ignored on DATA: the drive lasts one qualified AltStatus read strobe);
/// `n_lvl` / `n_probe` / `n_opp` = N-1 of the level-match step, of the
/// short probe (opposite pulses of 0.25 us, [`W_PROBE`]) and of the full
/// opposite step at width `w` (periods of 1 ms, or AltStatus reads on
/// DATA, where the drive is one read strobe in both); `long` = engine
/// expiry 2.80 s (DATA: reads arrive at 60 Hz) instead of 43.7 ms;
/// `source` = the opposite step drives HIGH into a low-resting line
/// (sourcing, Cyclone II abs-max -25 mA): only with `ps-run4-source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ball {
    pub b: u8,
    pub name: &'static str,
    pub f256: &'static str,
    pub group: u8,
    pub rest: bool,
    pub w: u8,
    pub n_lvl: u8,
    pub n_probe: u8,
    pub n_opp: u8,
    pub long: bool,
    pub source: bool,
}

/// THE WALK, in order: the sinking groups first (G3 IORDY, G4 DATA[7:0],
/// G5 DATA[15:8], G6 audio: drive low against a high-resting line, abs-max
/// +40 mA), then the sourcing G1 INTRQ and G2 DMARQ (drive high against a
/// low-resting line, abs-max -25 mA; skipped unless `ps-run4-source`).
/// Per ball: passive, level-match (`n_lvl` + 1 = 4 ms, or 4 reads: kept
/// short, and only right after the rest level was confirmed), the probe
/// (`n_probe` + 1 opposite pulses of 0.25 us; 2 reads on DATA), the full
/// step (`n_opp` + 1 = 16 opposite pulses; IORDY 0.5 us, others 1 us,
/// DATA one read strobe each), passive. Any failed step stops the walk. Edit only this table when the G1 map changes; psmodel reads
/// it (`WALK_RE`, one entry per line).
#[rustfmt::skip]
pub const WALK: [Ball; 24] = [
    Ball { b: 2, name: "IORDY", f256: "A6", group: 3, rest: true, w: W_0US5, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 3, name: "DATA0", f256: "G10", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 4, name: "DATA1", f256: "A12", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 5, name: "DATA2", f256: "A14", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 6, name: "DATA3", f256: "C12", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 7, name: "DATA4", f256: "F15", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 8, name: "DATA5", f256: "D14", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 9, name: "DATA6", f256: "G16", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 10, name: "DATA7", f256: "D16", group: 4, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 11, name: "DATA8", f256: "E14", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 12, name: "DATA9", f256: "G15", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 13, name: "DATA10", f256: "B14", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 14, name: "DATA11", f256: "H13", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 15, name: "DATA12", f256: "B12", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 16, name: "DATA13", f256: "C13", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 17, name: "DATA14", f256: "C11", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 18, name: "DATA15", f256: "G11", group: 5, rest: true, w: W_1US, n_lvl: 3, n_probe: 1, n_opp: 15, long: true, source: false },
    Ball { b: 19, name: "CDCLK", f256: "E1", group: 6, rest: true, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 20, name: "SCK", f256: "A3", group: 6, rest: true, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 21, name: "SDAT", f256: "B3", group: 6, rest: true, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 22, name: "LRCK", f256: "F3", group: 6, rest: true, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 23, name: "EMPH", f256: "D8", group: 6, rest: true, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: false },
    Ball { b: 0, name: "INTRQ", f256: "B4", group: 1, rest: false, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: true },
    Ball { b: 1, name: "DMARQ", f256: "D11", group: 2, rest: false, w: W_1US, n_lvl: 3, n_probe: 3, n_opp: 15, long: false, source: true },
];
pub const NBALL: usize = WALK.len();

/// g1gate's group of ball `b` (g1gate.v M_G1..M_G6).
pub const fn group_of(b: u8) -> u8 {
    match b {
        0 => 1,
        1 => 2,
        2 => 3,
        3..=10 => 4,
        11..=18 => 5,
        _ => 6,
    }
}
pub const fn is_data(b: u8) -> bool {
    b >= 3 && b <= 18
}
/// Bit of ball `b` in the 33-bit live level vector (0x18 / 0x19): bits
/// 0..15 DATA0..15, 16 INTRQ, 17 DMARQ, 18 IORDY, 19..23 CDCLK SCK SDAT
/// LRCK EMPH.
pub const fn lvl_bit(b: u8) -> u8 {
    match b {
        0..=2 => 16 + b,
        3..=18 => b - 3,
        _ => b,
    }
}
/// The level of ball `b` from the two live words.
pub const fn ball_level(lv0: u16, lv1: u16, b: u8) -> bool {
    let v = (lv1 as u32) << 16 | lv0 as u32;
    v >> lvl_bit(b) & 1 != 0
}
/// The bus lines in 0x19 (bits 24..31 of the vector): A0..A2, CSn0, CSn1,
/// RDn, WRn, DMACKn.
pub const LV1_BUS_SHIFT: u8 = 8;

/// The 24 balls' rest levels as the two live words would show them, and
/// the mask of those 24 bits in each.
pub const REST_LV: (u16, u16) = {
    let mut v = 0u32;
    let mut i = 0;
    while i < NBALL {
        if WALK[i].rest {
            v |= 1 << lvl_bit(WALK[i].b);
        }
        i += 1;
    }
    (v as u16, (v >> 16) as u16)
};
pub const BALL_MASK_LV: (u16, u16) = (0xFFFF, 0x00FF);
/// Every one of the 24 balls at its rest level?
pub const fn all_at_rest(lv0: u16, lv1: u16) -> bool {
    lv0 & BALL_MASK_LV.0 == REST_LV.0 && lv1 & BALL_MASK_LV.1 == REST_LV.1
}

const _: () = {
    // Every g1gate ball exactly once, in its group; the rest levels of Run
    // A; sinking groups strictly before sourcing ones; 16 opposite pulses.
    let mut seen = 0u32;
    let mut first_src = NBALL;
    let mut i = 0;
    while i < NBALL {
        let e = WALK[i];
        assert!(e.b < 24 && seen & (1 << e.b) == 0);
        seen |= 1 << e.b;
        assert!(e.group == group_of(e.b));
        assert!(e.n_opp == 15, "16 opposite pulses");
        assert!(e.n_lvl <= 3, "level-match kept short (<= 4 ms / 4 reads)");
        assert!(e.n_probe <= 3 && e.n_probe < e.n_opp, "the probe: small N");
        assert!(e.source == !e.rest, "sourcing = driving high into a low rest");
        assert!(is_data(e.b) == e.long, "DATA waits for 60 Hz reads (long expiry), others are short");
        assert!(e.b != 2 || e.w == W_0US5, "IORDY pulses are 0.5 us");
        assert!(e.b == 2 || e.w == W_1US);
        // A sourcing ball's staging needs the source flag; every other
        // command of a step is allowed either way.
        assert!(cmd_allowed(c_ball(e.b), true) && cmd_allowed(c_ball(e.b), false) == !e.source);
        assert!(cmd_allowed(c_w(e.w), false) && cmd_allowed(c_w(W_PROBE), false));
        assert!(cmd_allowed(c_n(e.n_lvl), false) && cmd_allowed(c_n(e.n_probe), false) && cmd_allowed(c_n(e.n_opp), false));
        if e.source && first_src == NBALL {
            first_src = i;
        }
        if first_src != NBALL {
            assert!(e.source, "a sinking ball after a sourcing one");
        }
        i += 1;
    }
    assert!(seen == (1 << 24) - 1);
    assert!(WALK[0].group == 3 && WALK[1].group == 4 && WALK[9].group == 5 && WALK[17].group == 6);
    assert!(WALK[22].group == 1 && WALK[23].group == 2);
    assert!(REST_LV.0 == 0xFFFF && REST_LV.1 == 0x00FC);
};

/// Is ball entry `i` walked in this build (`source_on` = `ps-run4-source`)?
pub const fn walked(i: usize, source_on: bool) -> bool {
    !WALK[i].source || source_on
}

/// Run D (`ps-run4-srconly`, 2026-11-28): only IORDY (the control, a
/// proven sinking ball) and the sourcing INTRQ / DMARQ are walked, in
/// [`WALK`] order (IORDY, INTRQ, DMARQ). DATA is never driven in that
/// build. Why: the first Run D run stopped at DATA11 (ab 16) because the
/// floating DATA[15:8] drifted low by itself (DATA10, already walked and
/// restored, read 0 in a passive snapshot); DATA and audio were already
/// proven by Run B.
pub const fn in_run_d(i: usize) -> bool {
    WALK[i].b <= 2
}
/// Is ball entry `i` walked in this build (`srconly` = `ps-run4-srconly`,
/// which implies `source_on`)?
pub const fn walked_in(i: usize, source_on: bool, srconly: bool) -> bool {
    walked(i, source_on) && (!srconly || in_run_d(i))
}
/// The judged DATA bits of Run D's rest check: DATA[7:0] only (DATA[15:8]
/// floats and drifts, logged in the snapshots, not judged; as Run C's
/// `run5::at_rest5`).
pub const REST_LOWER: u16 = 0x00FF;
/// The rest check: every ball ([`all_at_rest`]), or with `srconly` the
/// non-DATA balls and DATA[7:0].
pub const fn rest_ok(lv0: u16, lv1: u16, srconly: bool) -> bool {
    if srconly {
        lv0 & REST_LOWER == REST_LV.0 & REST_LOWER && lv1 & BALL_MASK_LV.1 == REST_LV.1
    } else {
        all_at_rest(lv0, lv1)
    }
}
const _: () = {
    // Run D walks exactly IORDY, INTRQ, DMARQ, in that order, never a DATA ball.
    let mut ix = [0usize; 3];
    let mut n = 0;
    let mut i = 0;
    while i < NBALL {
        if walked_in(i, true, true) {
            assert!(!is_data(WALK[i].b) && n < 3);
            ix[n] = i;
            n += 1;
        }
        i += 1;
    }
    assert!(n == 3 && WALK[ix[0]].b == 2 && WALK[ix[1]].b == 0 && WALK[ix[2]].b == 1);
};

/// The staging word (0x09) the commands of one step must leave.
pub const fn stage_word(b: u8, mode: u8, w: u8, rest: bool, long: bool) -> u16 {
    (long as u16) << 12 | (rest as u16) << 11 | (w as u16) << 9 | (mode as u16) << 7 | b as u16
}
/// The active words (0x1B, 0x1C) right after a successful ARM.
pub const fn act_words(b: u8, mode: u8, w: u8, rest: bool, n: u8) -> (u16, u16) {
    ((mode as u16) << 6 | (w as u16) << 4 | (rest as u16) << 1, (b as u16) << 11 | n as u16)
}

// ---- timing --------------------------------------------------------------------------------------

/// G0: the passive baseline before the first ball.
pub const G0_MS: u32 = 500;
/// The passive windows before and after each ball.
pub const PASSIVE_MS: u32 = 100;
/// While the engine runs: one status read every this long.
pub const POLL_US: u32 = 500;
/// While passive: one status read every this long.
pub const WATCH_MS: u32 = 5;
/// After PCK0 on: `alive` needs H16 and 8 J2 cycles, the synchronisers a
/// few ticks; wait this long at most for [`ST_IDLE`].
pub const ALIVE_WAIT_MS: u32 = 10;
/// After R14 low, before the status read.
pub const MASTER_SETTLE_US: u32 = 100;
/// Engine expiry (g1gate E_SHORT / E_LONG): 2^21 / 2^27 ticks of 48 MHz.
pub const E_SHORT_MS: u32 = 44;
pub const E_LONG_MS: u32 = 2_797;
/// Beyond the expiry, before the firmware gives up on an armed engine
/// (STOP command, abort).
pub const HANG_MARGIN_MS: u32 = 50;
/// The Dreamcast's AltStatus poll (Run A: 60 Hz), for the budget only.
pub const ALT_PERIOD_MS: u32 = 17;

/// One step's expected time (ms): N periods of 1 ms (+1 for the first
/// pulse's period), or N reads (+1 for the first read's phase).
pub const fn step_ms(e: &Ball, n: u8) -> u32 {
    if is_data(e.b) {
        (n as u32 + 2) * ALT_PERIOD_MS
    } else {
        n as u32 + 2
    }
}
/// One ball: two passive windows, the three steps and both possible
/// restores, plus 15 ms of reads.
pub const fn ball_ms(e: &Ball) -> u32 {
    2 * PASSIVE_MS + step_ms(e, e.n_lvl) + step_ms(e, e.n_probe) + step_ms(e, e.n_opp) + NRESTORE as u32 * step_ms(e, 0) + 15
}
/// The whole walk (every ball, sourcing ones included), with the set-up
/// and G0.
pub const WALK_MS: u32 = {
    let mut ms = 200 + G0_MS;
    let mut i = 0;
    while i < NBALL {
        ms += ball_ms(&WALK[i]);
        i += 1;
    }
    ms
};
/// The tests' own time, generously (budget): the walk x 1.5 + 1 s.
pub const TESTS_MS: u64 = WALK_MS as u64 * 3 / 2 + 1_000;
/// CONF_DONE to nCONFIG low, the SysTick cap.
pub const HOLD_HARD_MS: u32 = TESTS_MS as u32 + 3_000;
const _: () = assert!(TESTS_MS + 2_000 < HOLD_HARD_MS as u64);

/// The image's load and the tests.
pub const BUDGET_FULL_MS: u64 = (V55G.len as u64 * 8 + s8::FULL_PAD_CAP as u64 + EXTRA_CLOCKS as u64) * s8::BUDGET_NS_PER_BIT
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
/// The firmware's deadline after the 10 s wait.
pub const LOAD_LIMIT_MS: u32 = 45_000;
const _: () = assert!(BUDGET_MS + 2_000 + 5_000 <= LOAD_LIMIT_MS as u64, "ps-run4 must fit its deadline with margin");

// ---- abort codes (sweep 11's 1..5, plus) --------------------------------------------------------------

/// A pre-H16 word (ID, version, status 0, walking 1, echo) was wrong.
pub const AB_PRE: u8 = 10;
/// PCK0 did not come up.
pub const AB_PCK: u8 = 11;
/// A status word other than expected (master / wrapper / alive / core_run
/// / ARM result bits), or the staging / idle words after configuration.
pub const AB_STATUS: u8 = 12;
/// A read never gave two equal samples.
pub const AB_UNST: u8 = 13;
/// The ID / version words changed during the walk.
pub const AB_ID: u8 = 14;
/// DC_RSTn low, or it fell (status bit 7 / 10, or the counter).
pub const AB_RST: u8 = 15;
/// A ball was not at its rest level in a passive window.
pub const AB_LEVEL: u8 = 16;
/// G0: no AltStatus reads (the Dreamcast is not polling), or other bus
/// traffic (CS reads other than AltStatus, writes, DMACK) before any drive.
pub const AB_POLL: u8 = 17;
/// The staging or active words did not read back as commanded.
pub const AB_STAGE: u8 = 18;
/// ARM refused (code in the status) or not armed after the ARM.
pub const AB_REFUSED: u8 = 19;
/// A fault bit (status bit 4, or 0x03 / 0x04 nonzero).
pub const AB_FAULT: u8 = 20;
/// The engine expired before its N pulses / reads (no done bit).
pub const AB_EXPIRED: u8 = 21;
/// Done, but the pulse / read count is not N.
pub const AB_COUNT: u8 = 22;
/// The pad did not follow every pulse (follow < pulses): held by
/// something stronger than the 4 mA driver.
pub const AB_FOLLOW: u8 = 23;
/// A mismatching sample without a fault (0x0F moved).
pub const AB_MISMATCH: u8 = 24;
/// Still armed past expiry + [`HANG_MARGIN_MS`] (STOP sent).
pub const AB_HANG: u8 = 25;
/// A command address outside [`cmd_allowed`] (never: a firmware bug).
pub const AB_CMD: u8 = 26;
/// A mismatching sample is a stop (the pad must follow every pulse).
pub const STOP_ON_MISMATCH: bool = true;

/// The status word during the walk, outside the engine bits: `None` if
/// healthy, else the abort code. Fault first, then DC_RSTn, then the rest.
pub const fn health(st: u16) -> Option<u8> {
    if st & ST_FAULT != 0 {
        Some(AB_FAULT)
    } else if st & ST_RSTN == 0 || st & ST_RST_FELL != 0 {
        Some(AB_RST)
    } else if st & ST_HEALTH_MASK != ST_HELD & ST_HEALTH_MASK {
        Some(AB_STATUS)
    } else {
        None
    }
}

/// One engine step as read back after the engine disarmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Status right after the ARM.
    pub st_arm: u16,
    /// Status once the engine disarmed.
    pub st: u16,
    pub pulses: u16,
    pub follow: u16,
    /// 0x03 | 0x04 << 16.
    pub faults: u32,
    /// Mismatching samples during the step (0x0F after - before).
    pub mis: u16,
}

/// While the engine runs (read every poll, pulses before follow): a
/// pulse the pad did not follow, or any mismatching sample, stops the walk
/// at once.
pub const fn poll_verdict(pulses: u16, follow: u16, mis: u16) -> Option<u8> {
    if follow < pulses {
        Some(AB_FOLLOW)
    } else if STOP_ON_MISMATCH && mis != 0 {
        Some(AB_MISMATCH)
    } else {
        None
    }
}

/// The verdict on one step with N-1 = `n`: 0 = pass, else the abort code.
/// Order: fault, refusal, health, expiry, count, follow, mismatch.
pub const fn judge(s: &Step, n: u8) -> u8 {
    if s.faults != 0 || s.st & ST_FAULT != 0 || s.st_arm & ST_FAULT != 0 {
        return AB_FAULT;
    }
    if st_ref(s.st_arm) != 0 || s.st_arm & ST_ARMED == 0 && s.st_arm & ST_DONE == 0 {
        return AB_REFUSED;
    }
    if let Some(ab) = health(s.st) {
        return ab;
    }
    if s.st & ST_EXPIRED != 0 || s.st & ST_DONE == 0 || s.st & ST_ARMED != 0 {
        return AB_EXPIRED;
    }
    if s.pulses != n as u16 + 1 {
        return AB_COUNT;
    }
    if s.follow != s.pulses {
        return AB_FOLLOW;
    }
    if STOP_ON_MISMATCH && s.mis != 0 {
        return AB_MISMATCH;
    }
    AB_NONE
}

// ---- the per-ball snapshot ---------------------------------------------------------------------

/// The words of one snapshot, in order.
pub const SNAP: [u8; 10] = [W_ALT, W_RDO, W_WR, W_DMACK, W_RST, W_INTRQ, W_MIS, W_VALID_LO, W_LV0, W_LV1];
pub const NSNAP_W: usize = SNAP.len();
/// Snapshots per ball: before the passive window, after it, after the
/// level step, after the probe, after the full step, after the second
/// passive window.
pub const NSNAP: usize = 6;
/// The three engine steps of a ball, in order.
pub const NSTEP: usize = 3;
pub const STEP_LVL: usize = 0;
pub const STEP_PROBE: usize = 1;
pub const STEP_OPP: usize = 2;
/// The restore step (not part of the [`NSTEP`] loop): one opposite pulse
/// of [`W_PROBE`] (DATA: one AltStatus read strobe) staged on
/// [`restore_of`], i.e. driving the ball back to its rest level.
pub const STEP_RESTORE: usize = 3;
/// Step `k` of ball `e`: (mode, width code, N-1).
pub const fn step_of(e: &Ball, k: usize) -> (u8, u8, u8) {
    match k {
        STEP_LVL => (MODE_LEVEL, e.w, e.n_lvl),
        STEP_PROBE => (MODE_OPP, W_PROBE, e.n_probe),
        STEP_RESTORE => (MODE_OPP, W_PROBE, 0),
        _ => (MODE_OPP, e.w, e.n_opp),
    }
}

// ---- the restore (Run B 2026-11-28: DATA0 kept the driven level) -------------------------------

/// Restores per ball: after the probe and after the full step.
pub const NRESTORE: usize = 2;
/// The ball as the restore stages it: the rest flag inverted, so g1gate's
/// ARM check wants the ball at the driven (opposite) level and mode 2
/// drives the real rest level (`~a_rest`) for one pulse / one read.
///
/// Why: Run B (2026-11-28) stopped after the DATA0 probe with DATA0 still
/// low 0.2..0.8 ms after the drive ended (engine idle, no AltStatus read in
/// between, no compared sample, so nothing drove it): the DATA lines have
/// no pull-up on the Dreamcast side (or one far above 1 M), they keep the
/// last driven level (charge or a Holly bus keeper). A low left on DATA
/// would also be read by the BIOS (DATA7 = BSY) and blocks the next ARM
/// (g1gate refuses a ball off its rest level). The level step showed that
/// driving DATA high inside a read strobe is clean (4 / 4 followed, no
/// mismatch).
pub const fn restore_of(e: &Ball) -> Ball {
    Ball { rest: !e.rest, ..*e }
}
/// After an opposite step: the ball did not go back to rest by itself.
pub const fn needs_restore(lv0: u16, lv1: u16, e: &Ball) -> bool {
    ball_level(lv0, lv1, e.b) != e.rest
}
/// Restore record flags (`PF r4 b ... rs=`): bit `j` the restore after
/// opposite step `j + 1` was needed (and started), bit `j + 4` it passed.
pub const RS_NEEDED: u8 = 1;
pub const RS_PASSED: u8 = 1 << 4;
pub const SN_ALT: usize = 0;
pub const SN_RDO: usize = 1;
pub const SN_WR: usize = 2;
pub const SN_DMACK: usize = 3;
pub const SN_RST: usize = 4;
pub const SN_INTRQ: usize = 5;
pub const SN_MIS: usize = 6;
pub const SN_LV0: usize = 8;
pub const SN_LV1: usize = 9;

/// The final words read after the walk (R14 released, PCK0 off; all
/// combinational): status, faults, first fault, its levels, ARM seq,
/// counters, mismatches, valid samples.
#[rustfmt::skip]
pub const FIN: [u8; 19] = [
    W_ST, W_FAULT_LO, W_FAULT_HI, W_F0, W_FLV0, W_FLV1, W_FLV2, W_SEQ,
    W_ALT, W_RDO, W_WR, W_DMACK, W_RST, W_INTRQ, W_MIS, W_VALID_LO, W_VALID_HI, W_LV2, W_ID,
];
pub const NFIN: usize = FIN.len();

// ---- v55s: v55g with a synchronised, filtered MCU port ------------------------------------------

/// `H:\OpenGDEmu-ep2c5\out-ci\v55s-run1\v55s-ep2c5-rbf\v55s.rbf` (ep2c5
/// a7975427, CI run 46161495120): v55g's pins, drive strengths, G1 paths
/// and g1gate (wrapper map, ID 0x5C55, version 1); NCS / NWE / NRE /
/// G_WRAPn / MCU_RSTn synchronised with a 2-sample glitch filter, ADDR / D
/// frozen during the strobe, one write pulse after the filtered NWE rise,
/// weak pull-ups on MCU_ADDR / MCU_RSTn. Chosen by the firmware's
/// `ps-v55s` feature (`pinfind::R4_IMG`); read by psmodel.
pub const V55S: Image = Image {
    len: 87019,
    cksum: 3296333318,
    sha256: "7a09df72b0b0fd3667146fe47106290fe09a81d0fdad10949410b27557cf9fcc",
    hdr_bits: 696152,
    ff_tail: 86972,
    done_clk: 696135,
};
const _: () = {
    assert!(V55S.hdr_bits as usize <= V55S.len * 8 && V55S.hdr_bits as usize + 8 > V55S.len * 8);
    assert!(V55S.done_clk + s10::DONE_BEFORE_END == V55S.hdr_bits);
    assert!(V55S.ff_tail < V55S.len && V55S.done_clk as usize > V55S.ff_tail * 8, "CONF_DONE in the ff tail");
    assert!(V55S.sha256.len() == 64);
    // The budget above is v55g's: v55s is 20 bytes (160 clocks) longer, far
    // inside the pad cap and the margins.
    assert!(V55S.len - V55G.len < 64);
};
