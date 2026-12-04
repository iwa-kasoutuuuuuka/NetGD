//! `b4`: boot stage B4 (`docs/research/ag16k-b4-plan.md`), the pure part of
//! the first production-style NetGD build for the GDEMU 6.0 (`board-v60` +
//! feature `b4` in `mcu/netgd`): at power-on, with no SWD arm, the MCU reads
//! the SD card, loads the v55p image (v55q since b6v4, v55r since b6v7) from `NETGD.BIT` by PS, enables
//! g1gate_p once and serves the GDI of one folder to the Dreamcast BIOS the
//! way the B3 harness did on hardware (`run6h::plan_h`, E2's table).
//!
//! Here: the image the card must hold (numbers only, never its bytes), the
//! SMC timings, the backup-register words (the run marker and the host's
//! override), the boot escapes (user decision U3), g1gate_p's health rule,
//! the counters of `PF b4 sum`. Host tests: `tests/b4.rs`; `psmodel.py
//! --b4` reads this file.

use crate::b1::{self, SmcTiming};
use crate::run4::{Image, ST_ALIVE, ST_CORE_RUN, ST_FAULT, ST_MASTER, ST_MDROP, ST_WRAP};
use crate::run6h;
use crate::sweep10 as s10;

// ---- the image (v55r, fpga/v55r-ep2c5, local Quartus II 13.0 SP1 build 2026-12-02) --------------

/// `v55r.rbf` (b6v7): v55q with the SCK / SDAT balls put right in the top
/// level (fpga/v55r-ep2c5/README.md; A3 takes the core's SDAT, B3 its SCK,
/// as the 6.0 board is wired; 4,175 LE, timing met, `ep2c5gate --v55g`
/// PASS, the .pin equal to v55q's, g1gate_p.v byte for byte v55q's). The
/// card's `NETGD.BIT` must be this file, byte for byte (length, POSIX
/// cksum, CRC-32): a card with v55q's (b6v4..b6v6: len 82,944, cksum
/// 1,706,807,244, sha256 dc17807b..., CRC-32 0xFF75FF24) or v55p's (b6v3
/// and before: len 82,373, cksum 143,098,937, CRC-32 0xDA7C3F9C) escapes
/// with nothing driven. g1gate_p's VERSION stays 0x0002 (the file is not
/// touched): this check is what tells v55r from v55q.
/// `hdr_bits`: the u32 at 0x15 of the file; `ff_tail`: the length without
/// the trailing 0xFF run; `done_clk`: `hdr_bits` - 17, as for every EP2C5
/// image so far (sweep 10, v55g, v55s, v55p, v55q).
pub const IMAGE: Image = Image {
    len: 82_818,
    cksum: 373_157_603,
    sha256: "e44dc0bb489e6d0c59668bd3119884772033db0b8096792c9089548b23caca83",
    hdr_bits: 662_544,
    ff_tail: 82_771,
    done_clk: 662_527,
};
/// zlib CRC-32 of the whole file (`b1::crc32`).
pub const IMAGE_CRC32: u32 = 0xBD73_A0C7;
/// 512-byte sectors of the file (one CRC each is kept at the check).
pub const SECTORS: usize = (IMAGE.len + 511) / 512;
const _: () = {
    assert!(IMAGE.hdr_bits as usize <= IMAGE.len * 8 && IMAGE.hdr_bits as usize + 8 > IMAGE.len * 8);
    assert!(IMAGE.done_clk + s10::DONE_BEFORE_END == IMAGE.hdr_bits);
    assert!(IMAGE.ff_tail < IMAGE.len && IMAGE.done_clk as usize > IMAGE.ff_tail * 8, "CONF_DONE in the ff tail");
    assert!(IMAGE.sha256.len() == 64);
    assert!(SECTORS == 162);
};
/// g1gate_p's VERSION (wrapper word 0x01): v55p. v55g / v55s read 0x0001.
pub const VERSION_P: u16 = 0x0002;
/// The PS stage of `b1::profile` (no no-ops: 683 ns a bit on HW, B1 run 47
/// and B3 runs 48-57 with v55s).
pub const PS_STAGE: usize = 4;
const _: () = assert!(PS_STAGE < b1::NSTAGE);
/// The load from the first handshake to CONF_DONE, ms (the SysTick hook
/// sinks nCONFIG past it). 0.73 s on HW for v55s at stage 4.
pub const LOAD_LIMIT_MS: u32 = 10_000;

// ---- the SMC (NCS3) ---------------------------------------------------------------------------

/// One NCS3 set-up as the four SMC registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmcRegs {
    pub setup: u32,
    pub pulse: u32,
    pub cycle: u32,
    pub mode: u32,
}
/// fpga/v55p-ep2c5/README.md §2.1, the recommended values (tb_v55p with
/// 0..4 ns of skew and every MCK / H16 phase): write NWE setup 2, pulse 8,
/// cycle 16; read NRD setup 2, pulse 16, cycle 24 (MCK); NCS the same as
/// the strobe. MODE3 NRD / NWE controlled, 16-bit, TDF 2 (a read's data
/// float before the next access; v55p releases D combinationally on the
/// raw NRD rise, so it only adds margin).
pub const P_W_SETUP: u32 = 2;
pub const P_W_PULSE: u32 = 8;
pub const P_W_CYCLE: u32 = 16;
pub const P_R_SETUP: u32 = 2;
pub const P_R_PULSE: u32 = 16;
pub const P_R_CYCLE: u32 = 24;
pub const P_TDF: u32 = 2;
pub const SMC_P: SmcRegs = SmcRegs {
    setup: P_W_SETUP | P_W_SETUP << 8 | P_R_SETUP << 16 | P_R_SETUP << 24,
    pulse: P_W_PULSE | P_W_PULSE << 8 | P_R_PULSE << 16 | P_R_PULSE << 24,
    cycle: P_W_CYCLE | P_R_CYCLE << 16,
    mode: b1::MODE_READ_NRD | b1::MODE_WRITE_NWE | b1::MODE_DBW16 | P_TDF << 16,
};
/// The lower bounds tb_v55p found (README §2.1): write NWE low >= 5, the
/// gap between strobes >= 5, D held >= 9 MCK from the NWE fall; read NRD low
/// >= 12, the gap >= 6.
pub const fn p_timing_ok(ws: u32, wp: u32, wc: u32, rs: u32, rp: u32, rc: u32) -> bool {
    wp >= 5 && wc >= ws + wp && wc - wp >= 5 && wc - ws >= 9 && rp >= 12 && rc >= rs + rp && rc - rp >= 6
        && ws < 32 && rs < 32 && wp < 64 && rp < 64 && wc < 512 && rc < 512
}
const _: () = assert!(p_timing_ok(P_W_SETUP, P_W_PULSE, P_W_CYCLE, P_R_SETUP, P_R_PULSE, P_R_CYCLE));
/// B1's T2 (`b1::SMC[2]`: setup 10, strobe 16, NCS 28, cycle 32, both
/// directions), the timing B1 and B3 ran on HW against v55s: the host's
/// fallback (`HOST_T2`). Inside every v55p bound too.
pub const T2: SmcTiming = b1::SMC[b1::NSMC - 1];
pub const SMC_T2: SmcRegs =
    SmcRegs { setup: b1::setup_reg(&T2), pulse: b1::pulse_reg(&T2), cycle: b1::cycle_reg(&T2), mode: b1::mode_reg(&T2) };
const _: () = {
    let (s, p, c) = (T2.setup as u32, T2.pulse as u32, T2.cycle as u32);
    assert!(p_timing_ok(s, p, c, s, p, c));
};

// ---- the backup registers -------------------------------------------------------------------------

/// GPBR0 / GPBR1: the resident's request / report words; GPBR2 / GPBR3: the
/// harness's variant and arm. B4 takes GPBR4 and GPBR5 (nothing else in
/// the tree uses them).
pub const GPBR_STATE: u32 = 0x400E_12A0;
pub const GPBR_HOST: u32 = 0x400E_12A4;
const _: () = assert!(GPBR_STATE == 0x400E_1290 + 4 * 4 && GPBR_HOST == 0x400E_1290 + 5 * 4);

/// GPBR4, the run marker. `MARK_RUN` is written before anything can drive
/// G1 (before the PS load); `MARK_FAULT` by the panic / HardFault / fault
/// stop paths after the bus is released; `MARK_STOP` by a stop that never
/// drove (an escape on the card, the image, the PS). A boot that finds
/// `MARK_RUN` (the last run was cut by a reset while it may have been
/// driving) or `MARK_FAULT` drives nothing (escape c) and leaves the word as
/// it is: only a power-off (if the backup domain loses power with the
/// board, unverified) or the host writing 0 clears it.
pub const MARK_RUN: u32 = u32::from_le_bytes(*b"B4RN");
pub const MARK_FAULT: u32 = u32::from_le_bytes(*b"B4FL");
pub const MARK_STOP: u32 = u32::from_le_bytes(*b"B4SP");
const _: () = assert!(MARK_RUN == 0x4E52_3442 && MARK_FAULT == 0x4C46_3442 && MARK_STOP == 0x5053_3442);

/// B7 §2.8 (b7v13): GPBR4 of a recovery reset. A stop of class "recover"
/// (`b7rob::ab_class`) releases R14, the bus and the FPGA as every stop,
/// writes this word and resets the MCU (RSTC PROCRST | PERRST, GPBR0 left
/// alone: the resident starts the application as after any reset). The
/// boot that finds it (with RSTC_SR saying a software reset) is not an
/// escape: it serves folder `dir` again from scratch. Bits 31:24
/// `REC_TAG`, 23:20 the complement of 19:16, 19:16 `n` (this is the n-th
/// recovery of the power-on, 1..=`REC_MAX`), 15:0 the folder (1..=9999).
/// Top byte 0xC4 is none of the ASCII markers' ('N' / 'L' / 'P').
pub const REC_TAG: u32 = 0xC4 << 24;
pub const REC_TAG_MASK: u32 = 0xFF << 24;
/// Recovery resets per power-on; the next class-"recover" stop is the old
/// safe stop (`MARK_FAULT`, nothing driven until power-off).
pub const REC_MAX: u8 = 3;
/// RSTC_SR bits 10:8 after `RSTC_CR` PROCRST (a software reset).
pub const RSTTYP_SOFT: u32 = 3;
/// The GPBR4 word of the `n`-th recovery reset of folder `dir`.
pub const fn rec_mark(n: u8, dir: u16) -> u32 {
    let n = n as u32 & 0xF;
    REC_TAG | (!n & 0xF) << 20 | n << 16 | dir as u32
}
/// The recovery (n, folder) a boot found: GPBR4 a well-formed `rec_mark`
/// with n in 1..=`REC_MAX` and a folder B4 serves, and RSTC_SR a software
/// reset (a power-on never counts, even if the backup domain kept the
/// word). None: an ordinary boot.
pub const fn rec_of(gpbr4: u32, rstc_sr: u32) -> Option<(u8, u16)> {
    let n = (gpbr4 >> 16 & 0xF) as u8;
    let dir = (gpbr4 & 0xFFFF) as u16;
    if gpbr4 & REC_TAG_MASK != REC_TAG
        || (gpbr4 >> 20 & 0xF) != (!(n as u32) & 0xF)
        || n == 0
        || n > REC_MAX
        || !folder_ok(dir)
        || (rstc_sr >> 8 & 7) != RSTTYP_SOFT
    {
        return None;
    }
    Some((n, dir))
}

/// GPBR5, the host's override (written over SWD before a reset; never
/// written by the firmware): `0xB4` in bits 31:24, the folder in 6:0
/// (1..127; 0 = the build's default; b7v6 and before: 1..99; folders past
/// 127 only by the build's default or GDEMU.INI), `HOST_T2`, `HOST_NOP_ABRT`. Any other
/// word (0 after a power-on, a stale or unknown one) is ignored: the
/// build's defaults apply.
pub const HOST_MAGIC: u32 = 0xB4 << 24;
pub const HOST_MAGIC_MASK: u32 = 0xFF << 24;
pub const HOST_DIR_MASK: u32 = 0x7F;
/// SMC at B1's T2 instead of v55p's recommended timing.
pub const HOST_T2: u32 = 1 << 8;
/// ATA NOP answered ABRT 0x04 / 0x51 (`run6h::VH_NOP_ABRT`) instead of GOOD.
pub const HOST_NOP_ABRT: u32 = 1 << 9;
pub const HOST_KNOWN: u32 = HOST_MAGIC_MASK | HOST_DIR_MASK | HOST_T2 | HOST_NOP_ABRT;

/// What a boot runs with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cfg {
    /// The override word was valid.
    pub host: bool,
    pub dir: u16,
    pub t2: bool,
    pub nop_abrt: bool,
}
/// A folder number a build serves: `01`..`9999` (B7 §2.5; 01..99 before).
pub const fn folder_ok(d: u16) -> bool {
    d >= 1 && d <= run6h::GD_DIR_MAX
}
/// A folder number in a diagnostic byte (the flash record's, the boot
/// record's): 255 stands for 255 and above.
pub const fn dir8(d: u16) -> u8 {
    if d > 255 {
        255
    } else {
        d as u8
    }
}
/// The boot record's `P_DISC` word: the folder's low byte | 1 << 8 for a
/// CDI | the folder's bits 8..13 << 9 | tracks << 16 (a folder up to 255
/// gives the b7v6 word).
pub const fn p_disc(dir: u16, cdi: bool, nt: u8) -> u32 {
    (dir as u32 & 0xFF) | (cdi as u32) << 8 | (dir as u32 >> 8 & 0x3F) << 9 | (nt as u32) << 16
}
/// The configuration from GPBR5 and the build's default folder.
pub const fn cfg(host_word: u32, default_dir: u16) -> Cfg {
    let d0 = if folder_ok(default_dir) { default_dir } else { 1 };
    let ok = host_word & HOST_MAGIC_MASK == HOST_MAGIC && host_word & !HOST_KNOWN == 0;
    let hd = (host_word & HOST_DIR_MASK) as u16;
    if !ok || (hd != 0 && !folder_ok(hd)) {
        return Cfg { host: false, dir: d0, t2: false, nop_abrt: false };
    }
    Cfg {
        host: true,
        dir: if hd == 0 { d0 } else { hd },
        t2: host_word & HOST_T2 != 0,
        nop_abrt: host_word & HOST_NOP_ABRT != 0,
    }
}
/// The B3 variant word `run6h::plan_h` gets: B3's default (0: the GD drive,
/// 0x71 CHECK 5/20/00, unknown packets CHECK 5/20/00, SET_MODE taken, DMA
/// reads served, no stop stage), NOP ABRT on request. The folder bits stay
/// 0 (the plan does not use them).
pub const fn plan_var(c: &Cfg) -> u32 {
    if c.nop_abrt {
        run6h::VH_NOP_ABRT
    } else {
        0
    }
}
/// B5: the build's ATA NOP answer (`NETGD_B4_NOP`): auto (the default;
/// b7v2: ABRT for every disc), or GOOD / ABRT for every disc.
pub const NOP_AUTO: u8 = 0;
pub const NOP_GOOD: u8 = 1;
pub const NOP_ABRT: u8 = 2;
/// b7v2's NOP rule: auto answers every ATA NOP with ABRT, on a GDI as on a
/// CDI (B5..b7v1: GOOD on a GDI, b7v1 ABRT there only after a host-ended DMA
/// read). Evidence (LOG R206): every NOP the BIOS sent on HW was feat 0x01
/// right after a CD_READ, the BIOS's abort of a read (f0-bios-trace §10.2):
/// five boots' flash records (seq 5..28, GDmenu's CDI) answered ABRT and the
/// BIOS went on with a TUR (no repeat); the one GOOD (b7-1, MvC2's GDI,
/// after a read the host had ended) and flycast's GOOD on a MIL-CD hang in
/// the BIOS's wait loop. In those five the NOP came right after a read that
/// had *completed* (GDmenu's 1ST_READ, +3.3..3.7 s), so the read's end is
/// no test. GD boots on HW sent no NOP at all (`PF b4 sum` c[5]), so GOOD on a
/// GDI was never exercised; flycast's GD-ROM ABRTs every NOP and ATA defines
/// NOP to complete with ABRT. The old `ide.rs` note ("ABRT makes the BIOS
/// retry forever", v5.5) has no record behind it and the HW records show
/// the contrary. `NETGD_B4_NOP=good` keeps GOOD; GPBR5's `HOST_NOP_ABRT`
/// always asks for ABRT.
pub const fn nop_abrt_for(c: &Cfg, nop_def: u8) -> bool {
    c.nop_abrt || nop_def != NOP_GOOD
}
/// B5's variant word for the disc served: [`plan_var`]'s with the NOP rule
/// of [`nop_abrt_for`] and the GDEMU menu command on.
pub const fn plan_var_disc(c: &Cfg, nop_def: u8) -> u32 {
    run6h::VH_GDEMU | if nop_abrt_for(c, nop_def) { run6h::VH_NOP_ABRT } else { 0 }
}
/// Diagnostic builds' auto-quiesce (`NETGD_B4_AUTOQ_S`): 0 (off, the product)
/// or at least this many seconds (the BIOS waits ~44 s before a MIL-CD's
/// first CD_READ, HW run 64; a menu may sit without reads far longer).
pub const AUTOQ_MIN_S: u32 = 90;
pub const fn autoq_ok(s: u32) -> bool {
    s == 0 || s >= AUTOQ_MIN_S
}
const _: () = {
    assert!(run6h::variant_ok_h(0) && run6h::variant_ok_h(run6h::VH_NOP_ABRT));
    assert!(run6h::eff_variant(0) == 0x0030_5000);
};

// ---- the escapes (U3) -------------------------------------------------------------------------------

/// `PF b4 esc why=`: why the boot drives nothing on G1. 0 = it went on.
pub const ESC_NONE: u8 = 0;
/// (c) GPBR4 held `MARK_RUN` / `MARK_FAULT`.
pub const ESC_MARK_RUN: u8 = 1;
pub const ESC_MARK_FAULT: u8 = 2;
/// (b) the board button (PA20, low = pressed) held at power-on.
pub const ESC_BUTTON: u8 = 3;
/// (a) the card or the image: SD init / not SDHC, no FAT32, NETGD.BIT
/// missing or not v55p, the PS load did not end at the predicted clock.
pub const ESC_SD: u8 = 4;
pub const ESC_FAT: u8 = 5;
pub const ESC_BIT: u8 = 6;
pub const ESC_PS: u8 = 7;
/// No disc to serve: no folder; no usable `.gdi`, or (a folder with no
/// `.gdi`) no `.cdi`, one whose descriptor does not parse or whose boot
/// track is not data (B4 v1 serves a CDI); a track file missing.
pub const ESC_DIR: u8 = 8;
pub const ESC_GDI: u8 = 9;
pub const ESC_TRK: u8 = 10;
/// The bus set-up before any group was enabled (g1gate_p's ID / VERSION,
/// H16, core_run, the core's ID and ready, R14 seen, the groups).
pub const ESC_UP: u8 = 11;

/// The escapes decided before the card is touched: the marker first, then
/// the button.
pub const fn escape_at_boot(state: u32, button_held: bool) -> u8 {
    if state == MARK_RUN {
        ESC_MARK_RUN
    } else if state == MARK_FAULT {
        ESC_MARK_FAULT
    } else if button_held {
        ESC_BUTTON
    } else {
        ESC_NONE
    }
}
/// PA20 samples at boot: held = every one of `BTN_SAMPLES` reads, `BTN_GAP_MS`
/// apart, low.
pub const BTN_SAMPLES: u32 = 5;
pub const BTN_GAP_MS: u32 = 10;
pub const fn button_held(lows: u32) -> bool {
    lows >= BTN_SAMPLES
}
/// b5v6: a boot that read the button held samples it again at this many ms
/// since boot; held only when both read held (HW b5-9: a false hold in the
/// first 40 ms of a power-on).
pub const BTN_RECHECK_MS: u32 = 1000;
/// The record's boot-lows byte after a recheck: bit 7 set, the first
/// samples' lows in bits 3..0, the recheck's in bits 6..4.
pub const fn btn_rec(lows: u32, lows2: u32) -> u32 {
    0x80 | (lows2 & 7) << 4 | (lows & 0xF)
}

// ---- g1gate_p's health ------------------------------------------------------------------------------

/// `PF b4 stop ab=`: why a running service stopped (R14 released first).
pub const AB_NONE: u8 = 0;
/// A ball's collision fault (g1gate_p keeps it off until reconfiguration).
pub const AB_FAULT: u8 = 1;
/// R14 not seen low, or g1gate_p saw it drop (`seen_mdrop`).
pub const AB_MASTER: u8 = 2;
/// H16 (PCK0) not alive.
pub const AB_H16: u8 = 3;
/// core_run gone.
pub const AB_CORE_RUN: u8 = 4;
/// The wrapper's ID / VERSION or the core's 0xC0DE did not read back after
/// a mode switch.
pub const AB_MODE: u8 = 5;
/// A bus access outside the guard (the wrong mode, a slot or command not
/// on the lists).
pub const AB_GUARD: u8 = 6;
/// A core register write did not read back after a retry (SECNR, slot 19).
pub const AB_WRITE: u8 = 7;
/// The heartbeat (SysTick): the service loop did not pass a check for
/// `HB_MS`.
pub const AB_HANG: u8 = 8;
/// The core's IN_RESET did not end within `SRST_WAIT_MS` after RESET_SEEN.
pub const AB_SRST: u8 = 9;
/// SECNR lost without a RESET_SEEN (a core reset the MCU did not ask for).
pub const AB_CORE_RST: u8 = 10;
/// DMACKn low, or the DMARQ pad high, outside a DMA data phase.
pub const AB_DMACK: u8 = 11;
/// The read FIFO level rose twice in a row during a DMA drain.
pub const AB_LEVEL: u8 = 12;
/// A tripped bus (the SysTick hook or a fault path released it).
pub const AB_TRIP: u8 = 13;
/// A packet whose 6 words did not arrive / pop as counted.
pub const AB_PKT: u8 = 14;
/// A SET_MODE data-out that did not arrive as counted.
pub const AB_OUT: u8 = 15;
/// A PIO data-in push that did not land / a drain past its limit.
pub const AB_PIO: u8 = 16;

/// The wrapper status (0x02, read in wrapper mode) of a healthy running
/// service: R14 seen low, H16 alive, core_run, no fault, no R14 drop.
/// DC_RSTn low or its sticky fall bit are fine (g1gate_p keeps the groups
/// and gives them back when DC_RSTn rises; the core resets itself and the
/// MCU sees RESET_SEEN).
pub const fn health_p(st: u16) -> Option<u8> {
    if st & ST_FAULT != 0 {
        Some(AB_FAULT)
    } else if st & ST_MASTER == 0 || st & ST_MDROP != 0 {
        Some(AB_MASTER)
    } else if st & ST_ALIVE == 0 {
        Some(AB_H16)
    } else if st & ST_CORE_RUN == 0 {
        Some(AB_CORE_RUN)
    } else if st & ST_WRAP == 0 {
        Some(AB_MODE)
    } else {
        None
    }
}
/// Wrapper 0x1A bits 6..1 (grp_en) and 0x1B (bit 7 allow, bits 6..1 the
/// live groups).
pub const LV2_GRP: u16 = 0x007E;
pub const ACT_ALLOW: u16 = 0x0080;
/// Groups 1 (INTRQ), 4 (DATA[7:0]), 5 (DATA[15:8]) from the start; group 2
/// (DMARQ) from the first DMA data phase on (B3 enabled it at each data
/// phase and it expired ~2.8 s later; in g1gate_p it stays). Never 3
/// (IORDY) or 6 (audio).
pub const GRP_BASE: u16 = 1 << 1 | 1 << 4 | 1 << 5;
pub const GRP_DMARQ: u16 = 1 << 2;
pub const fn grp_ok_p(lv2: u16, dmarq: bool) -> bool {
    grp_ok_pa(lv2, dmarq, false)
}
/// B6: group 6 (the five audio balls, `crate::cdda::GRP_AUDIO`); it stays
/// until the stop releases R14. b6v0 / b6v1: from the first accepted
/// CD_PLAY on. b6v2: from the bring-up (CDCLK is the AICA's master clock,
/// `crate::cdda::C_AUDIO_ON`).
pub const fn grp_ok_pa(lv2: u16, dmarq: bool, audio: bool) -> bool {
    lv2 & LV2_GRP
        == GRP_BASE | if dmarq { GRP_DMARQ } else { 0 } | if audio { crate::cdda::GRP_AUDIO } else { 0 }
}

// ---- timing -------------------------------------------------------------------------------------------

/// The service loop's pass (core mode, polling slot 0).
pub const SERVICE_US: u32 = 100;
/// A health check in wrapper mode at most this often (B3 refreshed every
/// 500 ms; g1gate_p needs no refresh, the check is for the stop rules).
pub const HEALTH_MS: u32 = 500;
/// The SysTick heartbeat: past this without a `check`, the hook releases R14
/// and the bus (AB_HANG). Longer than any bounded wait below.
pub const HB_MS: u32 = 10_000;
/// RESET_SEEN: IN_RESET must end within this (B3's `SRST_WAIT_H_MS`).
pub const SRST_WAIT_MS: u32 = run6h::SRST_WAIT_H_MS;
/// The core's post-reset BSY (2^23 ticks of 48 MHz = 175 ms) must end
/// within this after PA30 is released.
pub const READY_WAIT_MS: u32 = 500;
/// `PF b4 sum` every this many ms while the service runs (and at a stop).
pub const SUM_MS: u32 = 10_000;

// ---- the counters (`PF b4 sum c=`) -------------------------------------------------------------------

pub const C_NCMD: usize = 0;
pub const C_NREAD: usize = 1;
pub const C_NREAD_OK: usize = 2;
pub const C_NSEC: usize = 3;
pub const C_NHOST: usize = 4;
pub const C_NNOP: usize = 5;
pub const C_NDEVRST: usize = 6;
pub const C_NSRST: usize = 7;
pub const C_NRSTN: usize = 8;
pub const C_NSDERR: usize = 9;
pub const C_NPUSHBAD: usize = 10;
pub const C_NCHECK: usize = 11;
pub const C_NPIO: usize = 12;
pub const C_NEF: usize = 13;
pub const C_NTOC: usize = 14;
pub const C_NINTRQ_LATE: usize = 15;
pub const C_NDROP: usize = 16;
pub const C_NDEV1: usize = 17;
pub const C_NHEALTH: usize = 18;
pub const C_NSECNR: usize = 19;
pub const C_NDMACK: usize = 20;
pub const C_NSTOP: usize = 21;
pub const C_T_MS: usize = 22;
pub const NC: usize = 23;

/// `PF b4 x st=` bits (one per command).
pub const XS_ACK: u8 = 1;
pub const XS_DATA: u8 = 2;
pub const XS_DONE: u8 = 4;
pub const XS_IRQ: u8 = 8;
pub const XS_DROP: u8 = 16;
/// The plan stopped it (a stop act: never in B4's variant; answered
/// nothing).
pub const XS_STOP: u8 = 32;

// ---- the PS load that keeps the FPGA configured -----------------------------------------------------

/// `sweep10::load_measure`'s steps 1 and 2 (the HW-proven B1 / B3 load:
/// sweep 8's start and guarded handshake, the stream to the DCLK sample that
/// sees CONF_DONE, `on_done` there, the rest of the file, the 512 DATA = 1
/// clocks), then DCLK / DATA0 inputs, and **nCONFIG left released** when
/// [`load_ok`]: the FPGA stays configured for the service. Any other end
/// sinks nCONFIG (load_measure's step 3 without the post samples). The same
/// pin calls in the same order as load_measure up to its measurement
/// (`tests/sweep10.rs` compares the two).
pub fn load_keep<P, C, S, F, D>(
    p: &crate::PsProfile,
    pins: &mut P,
    clk: &mut C,
    raw_len: usize,
    done_clk: u32,
    make_source: F,
    on_done: D,
) -> s10::Report10
where
    P: crate::sweep8::LinePins,
    C: crate::PsClock,
    S: crate::PsSource,
    F: FnOnce() -> S,
    D: FnOnce(),
{
    use crate::sweep8 as s8;
    use crate::sweep9 as s9;
    let mut r = s10::Report10::new(0);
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
    if r.a.code == s10::FR_DONE {
        r.done_ok = r.a.clk + s10::DONE_TOL >= done_clk && r.a.clk <= done_clk + s10::DONE_TOL;
        on_done();
        r.rest_code = if pins.tripped() {
            s10::RS_TRIPPED
        } else if pins.lines() & s10::L_NSTATUS == 0 {
            s10::RS_DROP
        } else if !pins.enable_data_outputs() {
            s10::RS_REFUSED
        } else {
            match src.as_mut() {
                Some(s) => s9::rest_of_file(p, pins, clk, raw_len, s, cur, &r.a, &mut r.rest),
                None => s10::RS_SHORT,
            }
        };
        drop(src.take());
        if r.rest_code == s10::RS_OK {
            r.extra_code = if pins.tripped() {
                s10::RS_TRIPPED
            } else if pins.lines() & s10::L_NSTATUS == 0 {
                s10::RS_DROP
            } else {
                s9::extra_clocks(p, pins, clk, &mut r.extra)
            };
        }
        pins.release_data_outputs(false);
        r.line = pins.lines();
    }
    drop(src);
    pins.release_data_outputs(false);
    r.a.tripped |= pins.tripped();
    if !load_ok(&r) {
        pins.assert_nconfig();
    }
    r
}

/// The load configured the FPGA as B3's did: CONF_DONE at the predicted
/// clock, the whole file and the extra clocks with nSTATUS high, both
/// status lines high after, not tripped.
pub fn load_ok(r: &s10::Report10) -> bool {
    b1::stage_ok(r.a.code, r.done_ok, r.rest_code, r.extra_code, r.a.tripped)
        && r.line == s10::L_NSTATUS | s10::L_CONF_DONE
}

// ---- the persistent boot summary (`PF b4 prev`) -----------------------------------------------------

/// The summary record: [`P_NW`] words at [`PREV_ADDR`], in the last 256
/// bytes of SRAM1 (`link/sam3u2e.x` section `.b4keep`, NOLOAD and outside
/// cortex-m-rt's `__sbss..__ebss` -- true only since b4v2: before, the
/// sections inserted after .bss pushed `__ebss` to 0x20100000 and Reset
/// zeroed it, docs/research/ag16k-b4-plan.md §12.6), so it survives an
/// MCU reset that keeps power (NRST, a watchdog, a software reset, a
/// probe's reset); a power loss leaves
/// garbage, which the magic and the CRC reject). The firmware updates it
/// live (after each command, each DMA read, each health check, at every
/// stop) and logs the previous one as `PF b4 prev` first thing at boot.
///
/// [`PREV_RUN_ADDR`] keeps a copy of the last record that got past the card
/// mount ([`prev_keep`]): a reset during a run makes the next boot escape
/// (GPBR4 = `B4RN`), and that escape's own record must not push the run's
/// out. Over SWD without RTT, both: `probe-rs read @P b32 0x20083F00 64`,
/// decoded by `psmodel.py --b4-prev`.
pub const PREV_ADDR: u32 = 0x2008_3F00;
pub const PREV_RUN_ADDR: u32 = PREV_ADDR + P_NW as u32 * 4;
pub const P_NW: usize = 32;
const _: () = assert!(PREV_ADDR as usize + 2 * P_NW * 4 == 0x2008_4000, "the last 256 bytes of SRAM1");
/// Word 0: `B4PV`.
pub const PREV_MAGIC: u32 = u32::from_le_bytes(*b"B4PV");
/// Word 1: the layout (version | words << 16).
pub const PREV_VER: u32 = 1 | (P_NW as u32) << 16;
pub const P_MAGIC: usize = 0;
pub const P_VER: usize = 1;
/// Boots counted since the record was last invalid (1 = the first).
pub const P_BOOT: usize = 2;
/// RSTC_SR at this boot (bits 10:8 RSTTYP: 0 general / power-on, 1 backup,
/// 2 watchdog, 3 software, 4 user = NRST).
pub const P_RSTC: usize = 3;
/// GPBR4 / GPBR5 as found at this boot.
pub const P_GPBR4: usize = 4;
pub const P_GPBR5: usize = 5;
/// Bits 7:0 the furthest phase (`PH_*`), bits 15:8 `PF_*` flags; b7v13:
/// bits 31:16 the stack's high-water mark in bytes ([`prev_stack`]; 0 =
/// not measured yet).
pub const P_PHASE: usize = 6;
/// The end: esc | ab << 8 | trip ab << 16 | `END_*` << 24 (0 = the run was
/// still going when the record was last written: cut by a reset or a power
/// loss).
pub const P_END: usize = 7;
/// The folder | 1 << 8 for a CDI | tracks << 16 ([`p_disc`]: a folder past
/// 255 has its bits 8..13 in 9..14).
pub const P_DISC: usize = 8;
pub const P_NCMD: usize = 9;
/// DMA reads started / completed, sectors completed.
pub const P_NREAD: usize = 10;
pub const P_NREAD_OK: usize = 11;
pub const P_NSEC: usize = 12;
/// The first and the last CD_READ (any): FAD, the last one's count.
pub const P_FAD0: usize = 13;
pub const P_FADL: usize = 14;
pub const P_CNTL: usize = 15;
/// SD errors (low half) | host-side ends (high half).
pub const P_ERR: usize = 16;
/// DC_RSTn falls (low half) | SRST / RESET_SEEN served (high half).
pub const P_RST: usize = 17;
/// ms since boot: the service up (R14 low, the groups on), the first
/// CD_READ, the end of the first big read (`is_big_read`), the last write.
pub const P_T_UP: usize = 18;
pub const P_T_RD0: usize = 19;
pub const P_T_BIG: usize = 20;
pub const P_T_LAST: usize = 21;
/// The first big read: FAD, count, its `run6h::RES_*` | sectors pushed << 8.
pub const P_BIG_FAD: usize = 22;
pub const P_BIG_CNT: usize = 23;
pub const P_BIG_RES: usize = 24;
/// The last command: ATA cmd | packet byte 0 << 8 | (commands taken & 0xFFFF) << 16.
pub const P_LAST: usize = 25;
/// CHECKs answered.
pub const P_NCHECK: usize = 26;
/// SD init attempts (`sdcard::init_recover`) | the boot's SD result << 8;
/// b7v13: SD re-inits while serving << 16 | SD read retries << 24 (each
/// saturating at 255, [`prev_sd_rec`]).
pub const P_SD: usize = 27;
/// B5: the folder served ([`dir8`]) | `0x52` switches << 8 (12 bits) | refused << 20.
pub const P_GD: usize = 28;
/// B5: the last register read that never agreed (`AB_MODE`'s cause): the
/// site (`MS_*`) | the slot << 8 | the last value << 16.
pub const P_MODEERR: usize = 29;
pub const MS_WRAP_ID: u32 = 1;
pub const MS_WRAP_VER: u32 = 2;
pub const MS_CORE_ID: u32 = 3;
pub const MS_WRD: u32 = 4;
pub const MS_WLIVE: u32 = 5;
pub const MS_CRD: u32 = 6;
/// b6v6: not a stop. Live core reads (a FIFO level the host is moving)
/// that never agreed and were read again: slot = the last such slot, value
/// = how many (saturating). A hard site (1..=6, an `AB_MODE` stop)
/// overwrites it; a soft miss never overwrites a hard site.
pub const MS_SOFT: u32 = 7;
/// b6v7: `health_p`'s `ST_WRAP` case (the wrapper status read in wrapper
/// mode says g1gate_p is not in wrapper mode): slot = `run4::W_ST` (a
/// wrapper address), value = the status word. Before b6v7 an ab 5 with no
/// cause recorded.
pub const MS_ST_WRAP: u32 = 8;
/// b6v7: `up()`'s ID check after `to_core`: slot = the first of
/// `run6::DEV1_ID` / `SL_HW` / `DEV1` that is wrong, value = what it read.
pub const MS_UP_ID: u32 = 9;
/// b6v7: `up()`'s wait for the core's post-reset Status
/// (`run6::ST_CORE_READY`) ran out: slot = `run6::SL_STATUS`, value = the
/// last Status.
pub const MS_UP_READY: u32 = 10;
/// The `P_MODEERR` word of a hard site: site | slot << 8 | value << 16.
pub const fn modeerr_word(site: u32, a: u8, v: u16) -> u32 {
    site | (a as u32) << 8 | (v as u32) << 16
}
/// b6v7: the `P_MODEERR` word for a wrapper status whose `health_p` is
/// `AB_MODE` (`MS_ST_WRAP`); None for any other verdict (those have their
/// own ab).
pub const fn health_modeerr(st: u16) -> Option<u32> {
    match health_p(st) {
        Some(AB_MODE) => Some(modeerr_word(MS_ST_WRAP, crate::run4::W_ST, st)),
        _ => None,
    }
}
/// b6v7: `up()`'s ID check on the core (slot 0 = HW of device 0, 0x80 = HW
/// of device 1, 0x8C = device 1's ID): None when the core is v5.5's with
/// device 0 the GD drive and the ACK-by-sequence bit on; else the
/// `P_MODEERR` word (`MS_UP_ID`) naming the first wrong slot.
pub const fn up_id_check(hw: u16, hw1: u16, id1: u16) -> Option<u32> {
    use crate::run6 as r6;
    if id1 != r6::CORE_ID {
        Some(modeerr_word(MS_UP_ID, r6::DEV1_ID, id1))
    } else if hw & r6::HW_DEV_ID != 0 || hw & r6::HW_ACK_BY_SEQ == 0 {
        Some(modeerr_word(MS_UP_ID, r6::SL_HW, hw))
    } else if hw1 & r6::HW_DEV_ID == 0 {
        Some(modeerr_word(MS_UP_ID, r6::DEV1, hw1))
    } else {
        None
    }
}
/// b6v7: the `P_MODEERR` word when `up()`'s post-reset wait runs out.
pub const fn up_ready_modeerr(status: u16) -> u32 {
    modeerr_word(MS_UP_READY, crate::run6::SL_STATUS, status)
}

// ---- b6v6: reads that must agree (ab 5) -----------------------------------------------------------

/// Reads of one register until two in a row agree on `m` (B4: 5 reads; B5:
/// 17).
pub const AGREE_TRIES: u32 = 16;
/// Two reads in a row (of `tries + 1`) whose bits `m` agree: the later
/// one. `m = 0`: one read as is. The MCU's `b4_bus` runs this on the SMC;
/// the host tests run it on a model of a live register.
#[inline(always)]
pub fn agree_by<F: FnMut() -> u16>(mut rd: F, m: u16, tries: u32) -> Option<u16> {
    let mut p = rd();
    if m == 0 {
        return Some(p);
    }
    for _ in 0..tries {
        let w = rd();
        if (w ^ p) & m == 0 {
            return Some(w);
        }
        p = w;
    }
    None
}
/// b6v6: the bits of a core slot a strict read (`crd`) must see agree.
/// Slot 24 is two counters since the last Command write: Status reads (low
/// byte, the one B4 judges) and AltStatus reads (high byte). The host
/// spins on AltStatus while BSY / waiting for INTRQ, so the high byte can
/// move between any two SMC reads (250 ns apart): a full-word agreement
/// there races the host's polling, and B4 / B5 turned a lost race into an
/// `AB_MODE` stop. Slot 25 (host Data reads, a diagnostic): one read.
pub const fn crd_mask(a: u8) -> u16 {
    match a {
        crate::run6::SL_HOSTRD => 0x00FF,
        crate::run6::SL_HOSTDATA => 0,
        _ => 0xFFFF,
    }
}
/// b6v6: the FIFO levels (slot 10 while the host pops PIO data, slot 11
/// while it writes SET_MODE data, the CD-DA level while the audio clock
/// drains it) move under the MCU's reads: in a wait loop they are read
/// with `crd_live` (no agreement = read again, counted as [`MS_SOFT`]),
/// never as a stop.
pub const fn crd_is_level(a: u8) -> bool {
    a == crate::run6::SL_RLVL || a == crate::run6::SL_WLVL || a == crate::cdda::SL_LEVEL
}
/// `P_MODEERR` after a soft miss at slot `a`: the count goes up (to
/// 0xFFFF); a hard site already there (an `AB_MODE` cause, or b6v3's
/// HardFault PC written at the end) is kept.
pub const fn modeerr_soft(prev: u32, a: u8) -> u32 {
    let site = prev & 0xFF;
    if prev != 0 && site != MS_SOFT {
        return prev;
    }
    let n = if site == MS_SOFT { prev >> 16 } else { 0 };
    let n = if n < 0xFFFF { n + 1 } else { n };
    MS_SOFT | (a as u32) << 8 | n << 16
}
/// b6v3: the progress word (HW b6v2 neither served nor left a record, and
/// SWD could not connect: where did it get to). Bits 7:0 the furthest step
/// (`PG_*`), bit 8 the build drives the audio group from the bring-up
/// (`PGF_AUDIO_EARLY`), bits 15:9 the CD-DA format step (b6v4,
/// [`prev_fmt`]), bits 31:16 the last audio pad check ([`pg_pads`]).
pub const P_PROG: usize = 30;
/// Past the boot escapes (nothing driven yet, the card next).
pub const PG_BOOT: u32 = 1;
/// The card mounted; v55p loaded by PS; the SMC bus set up.
pub const PG_CARD: u32 = 2;
pub const PG_PS: u32 = 3;
pub const PG_BUS: u32 = 4;
/// `up`: g1gate_p alive and clean; the core ready (0x50) and SECNR written;
/// R14 low and healthy; groups 1 / 4 / 5 on and checked (b6v1's bring-up
/// ends here); the early flash record written (`FW_UP`); 0xBE issued; the
/// audio group and the health checked; the pad check done.
pub const PG_WRAP: u32 = 5;
pub const PG_CORE: u32 = 6;
pub const PG_R14: u32 = 7;
pub const PG_GRP: u32 = 8;
pub const PG_EARLY_REC: u32 = 9;
pub const PG_AUDIO_CMD: u32 = 10;
pub const PG_AUDIO_OK: u32 = 11;
pub const PG_PADS: u32 = 12;
/// The service loop entered; its first health check passed; the first
/// command taken.
pub const PG_SERVE: u32 = 13;
pub const PG_HEALTH1: u32 = 14;
pub const PG_CMD1: u32 = 15;
pub const PGF_AUDIO_EARLY: u32 = 1 << 8;
/// b6v4: bits 15:9 the CD-DA format step in force + 1 (`cdda::FMT_TABLE`;
/// 0: slot 33 never written, 127: a pinned register value, not a step).
pub const PROG_FMT_SHIFT: u32 = 9;
pub const PROG_FMT_MASK: u32 = 0x7F << PROG_FMT_SHIFT;
pub const PROG_FMT_PIN: u32 = 127;
pub fn prev_fmt(w: &mut [u32; P_NW], v: u32) {
    w[P_PROG] = (w[P_PROG] & !PROG_FMT_MASK) | (v << PROG_FMT_SHIFT) & PROG_FMT_MASK;
}
/// Raise the step (never lowers it), set flags (bit 8).
pub fn prev_prog(w: &mut [u32; P_NW], step: u32, flags: u32) {
    let p = w[P_PROG];
    let lo = (p & 0xFF).max(step & 0xFF);
    w[P_PROG] = (p & !0xFF) | lo | (flags & 0x0100);
}
/// A pad check's tally `[CDCLK, SCK, SDAT, LRCK, EMPH]` (reads high of
/// `n`) in 16 bits: bits 0..4 the pad was seen both low and high, bits
/// 5..9 it was high in every read, bit 15 a check was done.
pub const fn pg_pads(hi: [u8; 5], n: u8) -> u32 {
    let mut v = 1u32 << 15;
    let mut i = 0;
    while i < 5 {
        if hi[i] != 0 && hi[i] < n {
            v |= 1 << i;
        }
        if hi[i] >= n {
            v |= 1 << (5 + i);
        }
        i += 1;
    }
    v
}
/// The pad summary into the progress word (bits 31:16).
pub fn prev_pads(w: &mut [u32; P_NW], hi: [u8; 5], n: u8) {
    w[P_PROG] = (w[P_PROG] & 0xFFFF) | pg_pads(hi, n) << 16;
}
/// CRC-32 (`b1::crc32`) of words 0 .. P_CRC, little-endian bytes.
pub const P_CRC: usize = P_NW - 1;
const _: () = assert!(P_MODEERR < P_PROG && P_PROG < P_CRC);
/// Phases (`P_PHASE` bits 7:0): how far the run got.
pub const PH_BOOT: u32 = 1;
pub const PH_CARD: u32 = 2;
pub const PH_PS: u32 = 3;
pub const PH_UP: u32 = 4;
/// `P_PHASE` flags (bits 15:8): a big read completed; a big read ended by
/// the host (a MIL-CD's NOP abort is the normal end of its 1ST_READ); a
/// GET_TOC was answered; an IP.BIN read (the boot area) completed.
pub const PF_BIG_OK: u32 = 1 << 8;
pub const PF_BIG_HOST: u32 = 1 << 9;
pub const PF_TOC: u32 = 1 << 10;
pub const PF_IP: u32 = 1 << 11;
/// `P_END` bits 31:24: how the run ended.
pub const END_ESC: u32 = 1;
pub const END_STOP: u32 = 2;
pub const END_PANIC: u32 = 3;
pub const END_HARDFAULT: u32 = 4;
pub const END_TRIP: u32 = 5;
/// b7v13 (B7 §2.8): a stop of class "recover" that reset the MCU to serve
/// again (GPBR4 = [`rec_mark`]); the ab as for `END_STOP`.
pub const END_REC: u32 = 6;

/// The CRC of a record.
pub fn prev_crc(w: &[u32; P_NW]) -> u32 {
    let mut c = b1::CRC_INIT;
    for x in &w[..P_CRC] {
        c = b1::crc32_update(c, &x.to_le_bytes());
    }
    b1::crc32_finish(c)
}
/// Seal a record (the CRC word).
pub fn prev_seal(w: &mut [u32; P_NW]) {
    w[P_CRC] = prev_crc(w);
}
/// What a boot finds: (the magic and layout are B4's, the CRC holds).
pub fn prev_check(w: &[u32; P_NW]) -> (bool, bool) {
    let m = w[P_MAGIC] == PREV_MAGIC && w[P_VER] == PREV_VER;
    (m, m && w[P_CRC] == prev_crc(w))
}
/// A new record for this boot: the boot count carried from a valid previous
/// one (else 1), everything else 0 but the reset cause and the GPBRs.
pub fn prev_new(old: &[u32; P_NW], rstc: u32, gpbr4: u32, gpbr5: u32) -> [u32; P_NW] {
    let (_, ok) = prev_check(old);
    let mut w = [0u32; P_NW];
    w[P_MAGIC] = PREV_MAGIC;
    w[P_VER] = PREV_VER;
    w[P_BOOT] = if ok { old[P_BOOT].wrapping_add(1).max(1) } else { 1 };
    w[P_RSTC] = rstc;
    w[P_GPBR4] = gpbr4;
    w[P_GPBR5] = gpbr5;
    w[P_PHASE] = PH_BOOT;
    prev_seal(&mut w);
    w
}
/// Raise the phase (never lowers it), set flags.
pub fn prev_phase(w: &mut [u32; P_NW], ph: u32, flags: u32) {
    let p = w[P_PHASE];
    let lo = (p & 0xFF).max(ph & 0xFF);
    w[P_PHASE] = (p & !0xFF) | lo | (flags & 0xFF00);
}
/// The end word (the first end wins: a stop then its end line keep the stop).
pub fn prev_end(w: &mut [u32; P_NW], how: u32, esc: u8, ab: u8, trip: u8) {
    if w[P_END] >> 24 == 0 {
        w[P_END] = esc as u32 | (ab as u32) << 8 | (trip as u32) << 16 | (how & 0xFF) << 24;
    }
}
/// b7v13: the end word of a recovery reset: `END_REC` with the stop's ab
/// and trip ab; a trip's end word already there (the heartbeat writes
/// `END_TRIP` first) keeps its codes and becomes `END_REC`.
pub fn prev_end_rec(w: &mut [u32; P_NW], ab: u8, trip: u8) {
    if w[P_END] >> 24 == 0 {
        prev_end(w, END_REC, 0, ab, trip);
    } else {
        w[P_END] = (w[P_END] & 0x00FF_FFFF) | END_REC << 24;
    }
}
/// b7v13: the stack's high-water mark (bytes) into `P_PHASE` bits 31:16
/// (saturating; never lowers it: the mark only grows within a boot).
pub fn prev_stack(w: &mut [u32; P_NW], used: u32) {
    let v = used.min(0xFFFF).max(w[P_PHASE] >> 16);
    w[P_PHASE] = (w[P_PHASE] & 0xFFFF) | v << 16;
}
/// b7v13: the serving SD recoveries into `P_SD` bits 31:16 (re-inits in
/// 23:16, retries in 31:24, each saturating at 255; bits 15:0 the boot's
/// mount as before).
pub fn prev_sd_rec(w: &mut [u32; P_NW], reinits: u32, retries: u32) {
    w[P_SD] = (w[P_SD] & 0xFFFF) | reinits.min(255) << 16 | retries.min(255) << 24;
}
/// Keep `old` (a boot's previous record) as the last run: valid and past
/// the card mount.
pub fn prev_keep(old: &[u32; P_NW]) -> bool {
    prev_check(old).1 && old[P_PHASE] & 0xFF >= PH_CARD
}
/// A "big" read: the 1ST_READ candidate. Not the boot area's IP.BIN (its
/// first 16 sectors), not a one-sector read (the PVD, a directory).
pub const fn is_big_read(boot_fad: u32, fad: u32, cnt: u32) -> bool {
    cnt >= 2 && !(fad >= boot_fad && fad < boot_fad + 16)
}
/// A read of the boot area's IP.BIN.
pub const fn is_ip_read(boot_fad: u32, fad: u32) -> bool {
    fad >= boot_fad && fad < boot_fad + 16
}

// ---- b4v4: quiesce on demand (A-1) ---------------------------------------------------------------------

/// `ab` of a quiesce (a stop the user or the diagnostic build asked for:
/// R14 released first, as every stop, then a safe idle with RTT and the
/// record readable): the board button pressed while serving, or
/// `NETGD_B4_AUTOQ_S` seconds without a CD_READ.
pub const AB_QUIESCE: u8 = 17;
pub const AB_AUTOQ: u8 = 18;
/// The button while serving: sampled every `BTN_GAP_MS`, pressed when it
/// differs from the level seen idle at boot `BTN_SAMPLES` times in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Btn {
    /// The idle level at boot (true = high; v5.5's button pulls low).
    pub idle_high: bool,
    pub t_last: u32,
    pub run: u32,
    /// R211 (T6): a press already under way at boot (the button held
    /// through a resident update, [`still_held`]) is not a press: no look
    /// counts until `BTN_SAMPLES` looks in a row read the idle level (a
    /// bounce of the held button is not its release; `run` counts them
    /// meanwhile).
    pub wait_up: bool,
}
impl Btn {
    /// From the boot's samples: idle is the level most of them read (the
    /// boot escapes when all 5 read low, so a run sees at most 4 lows).
    pub const fn new(boot_lows: u32) -> Btn {
        Btn { idle_high: boot_lows * 2 < BTN_SAMPLES, t_last: 0, run: 0, wait_up: false }
    }
    /// As [`Btn::new`], but the button is taken as still held from before
    /// the service: it must be let go once before a press counts.
    pub const fn new_held(boot_lows: u32) -> Btn {
        let mut b = Btn::new(boot_lows);
        b.wait_up = true;
        b
    }
    /// One look at the pad (`high` its level) at `now` ms: true once the
    /// press is debounced. Looks closer than `BTN_GAP_MS` are ignored.
    pub fn poll(&mut self, now: u32, high: bool) -> bool {
        if now.wrapping_sub(self.t_last) < BTN_GAP_MS {
            return false;
        }
        self.t_last = now;
        if self.wait_up {
            // Sonnet nit (T6 review): one idle look was enough to end the
            // wait, so a contact bounce of the held button let the rest of
            // the hold count as a new press.
            if high == self.idle_high {
                self.run += 1;
                if self.run >= BTN_SAMPLES {
                    self.wait_up = false;
                    self.run = 0;
                }
            } else {
                self.run = 0;
            }
            return false;
        }
        if high != self.idle_high {
            self.run += 1;
        } else {
            self.run = 0;
        }
        self.run >= BTN_SAMPLES
    }
}
/// Auto-quiesce (diagnostic builds, `NETGD_B4_AUTOQ_S` > 0): `s` seconds
/// with no CD_READ since `t_ref` (the last CD_READ, or the service start).
pub const fn autoq_due(now: u32, t_ref: u32, s: u32) -> bool {
    s != 0 && now.wrapping_sub(t_ref) >= s.saturating_mul(1000)
}

// ---- b4v4: the boot record in the MCU's flash (A-3) ----------------------------------------------------

/// The last page of the ATSAM3U2E's flash (128 KB at 0x80000, 256 B
/// pages, one plane: EEFC0). The firmware image must end below it (checked
/// at run time against the linker's end of flash data; b4 is ~54 KB).
/// Written with EEFC0 "erase page and write page" (EWP) only: never EA, the
/// GPNVM bits or the lock bits. `probe-rs download` erases only the pages
/// it writes, so the page survives reflashing a smaller image.
pub const FLASH_REC_ADDR: u32 = 0x0009_FF00;
pub const FLASH_BASE: u32 = 0x0008_0000;
pub const FLASH_PAGE: u32 = 256;
pub const FLASH_PAGE_NO: u32 = (FLASH_REC_ADDR - FLASH_BASE) / FLASH_PAGE;
const _: () = assert!(FLASH_REC_ADDR + FLASH_PAGE == FLASH_BASE + 0x2_0000 && FLASH_PAGE_NO == 511);
/// Words in the page: 0..31 this boot's record (`P_*`, sealed), then the
/// trailer `FR_*`, the last word a CRC-32 of words 0..63.
pub const FR_NW: usize = 64;
pub const FR_MAGIC_W: u32 = u32::from_le_bytes(*b"B4FS");
pub const FR_MAGIC: usize = 32;
/// Layout version | words << 16.
pub const FR_VER: usize = 33;
pub const FR_VER_W: u32 = 1 | (FR_NW as u32) << 16;
/// Writes ever (the page's last valid seq + 1, 1 on a blank page).
pub const FR_SEQ: usize = 34;
/// Why: `FW_*` | esc << 8 | ab << 16 | writes this boot << 24.
pub const FR_WHY: usize = 35;
/// ms since boot at the write.
pub const FR_T: usize = 36;
/// C-1 (a warm boot with CONF_DONE high): PIOA / PIOB PDSR before nCONFIG
/// was driven low, and 100 ms after (0 when CONF_DONE was low at boot).
pub const FR_C1_A0: usize = 37;
pub const FR_C1_B0: usize = 38;
pub const FR_C1_A1: usize = 39;
pub const FR_C1_B1: usize = 40;
/// The button: boot lows | idle level high << 8 | seen pressed << 9.
pub const FR_BTN: usize = 41;
/// GPBR4 at the write.
pub const FR_GPBR4: usize = 42;
pub const FR_CRC: usize = FR_NW - 1;
/// B5v1: the command trace in the trailer's free words (`FR_TR` ..
/// `FR_CRC`; 0xFFFF_FFFF on older pages: no trace). Same page, same
/// layout version (an older page is still ours), covered by `FR_CRC`.
/// See [`Trace`].
pub const FR_TR: usize = 43;
/// `FR_WHY` bits 7:0.
pub const FW_ESC: u32 = 1;
pub const FW_STOP: u32 = 2;
pub const FW_QUIESCE: u32 = 3;
pub const FW_AUTOQ: u32 = 4;
/// b6v3 (diagnostic builds only, user OK 2026-12-01): the early record, once
/// a boot, in `up` after groups 1 / 4 / 5 are on and checked and before the
/// audio group (R14 is low: the one write made while G1 is driven).
pub const FW_UP: u32 = 5;
/// b6v3: a panic / HardFault / unhandled exception past the boot escapes
/// (R14, the bus and the FPGA released first). A HardFault leaves the
/// stacked PC in `P_MODEERR`.
pub const FW_FAULT: u32 = 6;
/// b6v3: tripped (the heartbeat, the PS limit) and the main code did not
/// reach its end within `TRIP_LATE_MS` (it spins somewhere that does not
/// look at the trip): written from the tick.
pub const FW_TRIP: u32 = 7;
pub const TRIP_LATE_MS: u32 = 3_000;
/// b6v3: this boot found GPBR4 = `B4RN` (the MCU was reset while a run was
/// going, which left no record of its own) and escaped: the record is the
/// run's (kept in RAM across the reset; `P_END` 0 = cut), `FR_C1_A0` this
/// boot's RSTC_SR (the reset's cause), `FR_C1_B0` `FR_RSTRUN_TAG`. Without a
/// kept run the record is this boot's own.
pub const FW_RSTRUN: u32 = 8;
pub const FR_RSTRUN_TAG: u32 = u32::from_le_bytes(*b"RSTC");
/// b7v13 (B7 §2.8): a stop of class "recover" that reset the MCU (the
/// record is the stopped run's; the next boot serves again). At most
/// `REC_MAX` a power-on, one a boot.
pub const FW_REC: u32 = 9;
/// The escapes that leave the flash page alone (it is being read back):
/// the button held, `B4FL` (the run's own stop wrote its record). b6v3:
/// not `B4RN` any more (`FW_RSTRUN`).
pub const fn esc_readout(esc: u8) -> bool {
    matches!(esc, ESC_MARK_FAULT | ESC_BUTTON)
}
/// At most this many page writes in one boot (an endurance bound: the page
/// is good for ~10k cycles).
pub const FR_MAX_PER_BOOT: u32 = 3;

pub fn fr_crc(w: &[u32; FR_NW]) -> u32 {
    let mut c = b1::CRC_INIT;
    for x in &w[..FR_CRC] {
        c = b1::crc32_update(c, &x.to_le_bytes());
    }
    b1::crc32_finish(c)
}
/// The page's seq if it holds a valid record (magic, layout, CRC).
pub fn fr_check(w: &[u32; FR_NW]) -> Option<u32> {
    (w[FR_MAGIC] == FR_MAGIC_W && w[FR_VER] == FR_VER_W && w[FR_CRC] == fr_crc(w)).then_some(w[FR_SEQ])
}
/// The page to write: `rec` (this boot's record), the next seq after `old`,
/// the trailer words given as (index, value) (`FR_WHY` .. `FR_GPBR4`), the
/// rest of the trailer 0xFFFF_FFFF (erased), sealed.
pub fn fr_build(old: &[u32; FR_NW], rec: &[u32; P_NW], extra: &[(usize, u32)]) -> [u32; FR_NW] {
    let mut w = [0xFFFF_FFFFu32; FR_NW];
    w[..P_NW].copy_from_slice(rec);
    w[FR_MAGIC] = FR_MAGIC_W;
    w[FR_VER] = FR_VER_W;
    w[FR_SEQ] = fr_check(old).map_or(1, |s| s.wrapping_add(1).max(1));
    for &(i, v) in extra {
        if i > FR_SEQ && i < FR_CRC {
            w[i] = v;
        }
    }
    w[FR_CRC] = fr_crc(&w);
    w
}
/// The EEFC command word: FKEY 0x5A, the page, the command.
pub const EEFC_FKEY: u32 = 0x5A << 24;
pub const EEFC_EWP: u32 = 0x03;
pub const fn eefc_fcr(page: u32, cmd: u32) -> u32 {
    EEFC_FKEY | (page & 0xFFFF) << 8 | (cmd & 0xFF)
}
const _: () = assert!(eefc_fcr(FLASH_PAGE_NO, EEFC_EWP) == 0x5A01_FF03);
/// The image may share no byte with the record's page.
pub const fn fr_page_free(image_end: u32) -> bool {
    image_end <= FLASH_REC_ADDR
}

// ---- b4v4: the LED (A-8; PB18 as v5.5, sweep 11 T1: on no FPGA ball) ----------------------------------

/// The LED pattern at `t` ms into it: (lit). `LED_BOOT`: 3 blinks once.
/// An escape: `n` blinks every 3 s. Quiesce: 1 Hz. A stop: 5 Hz.
pub const LED_OFF: u8 = 0;
pub const LED_BOOT: u8 = 1;
pub const LED_ESC: u8 = 2;
pub const LED_QUIESCE: u8 = 3;
pub const LED_STOP: u8 = 4;
pub const fn led_lit(kind: u8, n: u32, t: u32) -> bool {
    match kind {
        LED_BOOT => t < 3 * 300 && t % 300 < 150,
        LED_ESC => {
            let p = t % 3000;
            p < n * 300 && p % 300 < 150
        }
        LED_QUIESCE => t % 1000 < 500,
        LED_STOP => t % 200 < 100,
        _ => false,
    }
}

// ---- b5v1 / b5v2: the command trace in the flash page (words 43..62) ------------------------------

/// Trace words: the header, [`TR_NAFTER`] commands after the first big read
/// ended, the last [`TR_NRING`] commands (oldest first), three counter
/// words, the B5v2 timing word. B5v2 (magic [`TR_MAGIC`] 0x7D) traded 8 of
/// B5v1's 12 after-window entries (on HW, b5-2, they matched flycast's
/// GDmenu start) for 7 more ring entries and [`TR_TW`]; byte 2 of an entry
/// is now the time since the previous entry ([`dt_code`]).
pub const TR_NAFTER: usize = 4;
pub const TR_NRING: usize = 11;
pub const TR_NW: usize = 1 + TR_NAFTER + TR_NRING + 4;
const _: () = assert!(FR_TR == FR_GPBR4 + 1 && FR_TR + TR_NW == FR_CRC);
/// Word offsets inside the trace (add [`FR_TR`] for the page).
/// Header: [`TR_MAGIC`] << 24 | ring entries << 20 | the build's NOP
/// default (`NOP_*`) << 16 | B5v3 (magic 0x7E): the INTRQ races ([`TR_TW`]
/// in B5v2; 4 bits, saturating) << 12 | the build's `NETGD_B4_AUTOQ_S` (12
/// bits; B5v2 16).
pub const TR_HDR: usize = 0;
pub const TR_AFTER: usize = 1;
pub const TR_RING: usize = TR_AFTER + TR_NAFTER;
/// 0x52 00 | 0x52 81 << 8 | 0x52 82 << 16 (packets of the whole boot, each
/// saturating at 255) | B5v3 (magic 0x7E): the folder of the last `0x52`
/// remount that failed << 24 (0: none; B5v2 had the GET_SCD count here).
pub const TR_C52: usize = TR_RING + TR_NRING;
/// TUR 0x00 | REQ_STAT 0x10 << 8 | REQ_ERROR 0x13 << 16 | GET_TOC 0x14 << 24
/// (packets of the whole boot, saturating at 255).
pub const TR_COPS: usize = TR_C52 + 1;
/// Entries offered to the after window (events included; 8 bits,
/// saturating) | `0x52` remounts that failed << 8 (8 bits, saturating) | PIO
/// CD_READs of the boot << 16 (16 bits). (B5v2: the entries had 16 bits.)
pub const TR_CN: usize = TR_C52 + 2;
/// B5v2: the ms the last `0x52` switch took (its remount; 16 bits,
/// saturating) | completions the host answered at once (a newer command
/// right after the status write, [`ND_POSTED`]; 8 bits) << 16 | INTRQ
/// races: a hand-raised INTRQ ([`late_irq`]) that a Command write overtook,
/// taken back (8 bits) << 24. B5v3: byte 3 is the last failed remount's
/// reason (`b4_card.rs` `gdi` / `cdi` r: 1 no folder, 2 no image, 3 parse,
/// 4 not mapped (a CDI in more than 32 pieces), 10 + `GDI_*`); the INTRQ
/// races moved to the header (bits 15..12, saturating at 15).
pub const TR_TW: usize = TR_C52 + 3;
const _: () = assert!(TR_TW + 1 == TR_NW);
pub const TR_MAGIC: u32 = 0x7E;
/// B5v2's magic (the GET_SCD count, 16-bit after count, INTRQ races in
/// [`TR_TW`]; psmodel decodes all three).
pub const TR_MAGIC_V2: u32 = 0x7D;
/// B5v1's magic (12 after, 4 ring, no timing word; psmodel decodes both).
pub const TR_MAGIC_V1: u32 = 0x7C;
/// An entry: op (the ATA command, or the packet's opcode) | byte 1 << 8
/// (the ASC instead when the kind is [`TK_CHECK`]) | [`dt_code`] of the
/// time since the previous entry << 16 | the detail (4 bits) << 24 | the
/// kind (3 bits) << 28 | packet << 31.
/// Kinds (and their detail): GOOD without data (detail: for `0x52`, its
/// byte 2's low nibble: 5 = next, 4 = previous, the folder's for 82).
pub const TK_GOOD: u8 = 0;
/// Data-in by PIO, GOOD (detail: [`len_class`] of the bytes sent).
pub const TK_PIO: u8 = 1;
/// Data by DMA, GOOD (detail: [`len_class`] of the bytes).
pub const TK_DMA: u8 = 2;
/// Data-out (SET_MODE), GOOD (detail: [`len_class`]).
pub const TK_OUT: u8 = 3;
/// CHECK (detail: the sense key; byte 1 holds the ASC).
pub const TK_CHECK: u8 = 4;
/// An ATA command answered with ERR (detail: ERROR & 0xF, 4 = ABRT).
pub const TK_ATAERR: u8 = 5;
/// No completion (detail: `ND_*`, where it ended).
pub const TK_NODONE: u8 = 6;
/// An event, no command answered (op: `TE_*`).
pub const TK_EVENT: u8 = 7;
/// Events: RESET_SEEN (SRST / DC_RSTn) served; a packet that never came
/// whole (dropped at the take).
pub const TE_SRST: u8 = 1;
pub const TE_PKTDROP: u8 = 2;
/// [`TK_NODONE`]'s detail: where the exchange ended.
pub const ND_UNKNOWN: u8 = 0;
/// A newer command or a reset before the numbered ack took.
pub const ND_ACK: u8 = 1;
/// Acked; a newer command / reset came before the completion was posted.
pub const ND_GONE: u8 = 2;
/// The completion was posted and the host's next command came at once (it
/// got the status: the host's answer, not a loss).
pub const ND_POSTED: u8 = 3;
/// Data-in: the host never read Status (INTRQ still up after
/// `INTRQ_MAX_MS`) and did not drain the block in `HOST_WAIT_MS`.
pub const ND_NOREAD: u8 = 4;
/// Data-in: the host read Status but did not drain the block in time.
pub const ND_NODRAIN: u8 = 5;
/// Data-in: a newer command / reset during the data phase.
pub const ND_DGONE: u8 = 6;
/// Data-in: the SD read failed.
pub const ND_SD: u8 = 7;
/// Data-in: the read FIFO was not empty at a block's start.
pub const ND_FIFO: u8 = 8;
/// The DMA read ended without a completion (the `PF b4 r` record's RES).
pub const ND_DMA: u8 = 9;
/// Data-out: the host's words did not come (or a newer command).
pub const ND_OUT: u8 = 10;
/// Data-in: a newer command right after the DATA_IN status post.
pub const ND_DPOST: u8 = 11;

pub const fn tr_entry(pkt: bool, op: u8, b1: u8, b2: u8, kind: u8, detail: u8) -> u32 {
    op as u32 | (b1 as u32) << 8 | (b2 as u32) << 16 | ((detail & 0xF) as u32) << 24 | ((kind & 7) as u32) << 28 | (pkt as u32) << 31
}
/// (packet, op, byte 1, byte 2 / dt, kind, detail) of an entry.
pub const fn tr_unentry(e: u32) -> (bool, u8, u8, u8, u8, u8) {
    (e >> 31 != 0, e as u8, (e >> 8) as u8, (e >> 16) as u8, ((e >> 28) & 7) as u8, ((e >> 24) & 0xF) as u8)
}
/// A byte count's class: 0 for none, else 1 + ceil(log2(n)) capped at 15
/// (class c: 2^(c-2) < n <= 2^(c-1); 2048 -> 12, 15 = more than 8 KB).
pub const fn len_class(n: u32) -> u8 {
    if n == 0 {
        return 0;
    }
    let c = if n == 1 { 1 } else { 33 - (n - 1).leading_zeros() };
    if c > 15 {
        15
    } else {
        c as u8
    }
}
/// The time code of an entry (byte 2): `us` in units of [`DT_UNIT_US`] as a
/// 4.4 float (exponent << 4 | mantissa; below 16 units exact, else
/// (16 + m) << (e - 1) units, within ~6 %); [`DT_MAX`] = 4.06 s or more.
pub const DT_UNIT_US: u32 = 8;
pub const DT_MAX: u8 = 0xFF;
pub const fn dt_code(us: u32) -> u8 {
    let u = us / DT_UNIT_US;
    if u < 16 {
        return u as u8;
    }
    let n = 32 - u.leading_zeros();
    let e = n - 4;
    if e > 15 {
        return DT_MAX;
    }
    (e << 4 | (u >> (n - 5)) & 0xF) as u8
}
/// The smallest time (us) of code `c` ([`dt_code`]'s inverse, rounded down).
pub const fn dt_us(c: u8) -> u32 {
    let (e, m) = ((c >> 4) as u32, (c & 0xF) as u32);
    if e == 0 {
        m * DT_UNIT_US
    } else {
        ((16 + m) << (e - 1)) * DT_UNIT_US
    }
}
const _: () = {
    assert!(dt_code(0) == 0 && dt_code(7) == 0 && dt_code(8) == 1 && dt_code(127) == 15);
    assert!(dt_code(128) == 0x10 && dt_us(0x10) == 128 && dt_us(dt_code(40_000)) <= 40_000);
    assert!(dt_code(10_000_000) == DT_MAX && dt_code(u32::MAX) == DT_MAX);
};

/// The trace kept in RAM during a boot, packed into the flash page at the
/// attempt's end ([`Trace::extra`] into [`fr_build`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trace {
    pub after: [u32; TR_NAFTER],
    /// Entries offered since the big read ended (the window keeps the first).
    pub n_after: u32,
    pub ring: [u32; TR_NRING],
    /// Entries pushed in all (the ring's write position).
    pub n_all: u32,
    /// The first big read has ended: entries go to the after window too.
    pub armed: bool,
    pub c52: [u8; 4],
    pub cops: [u8; 4],
    pub npio: u32,
    /// B5v2: [`TR_TW`]'s fields.
    pub sw_ms: u32,
    pub n_posted: u8,
    pub n_irq_race: u8,
    /// B5v3: `0x52` remounts that failed, the last one's folder and reason.
    pub n_rmfail: u8,
    pub rmfail_dir: u8,
    pub rmfail_r: u8,
}
impl Trace {
    pub const fn new() -> Trace {
        Trace {
            after: [0; TR_NAFTER],
            n_after: 0,
            ring: [0; TR_NRING],
            n_all: 0,
            armed: false,
            c52: [0; 4],
            cops: [0; 4],
            npio: 0,
            sw_ms: 0,
            n_posted: 0,
            n_irq_race: 0,
            n_rmfail: 0,
            rmfail_dir: 0,
            rmfail_r: 0,
        }
    }
    /// The first big read ended.
    pub fn arm(&mut self) {
        self.armed = true;
    }
    /// One entry: the ring always, the after window once armed.
    pub fn push(&mut self, e: u32) {
        self.ring[self.n_all as usize % TR_NRING] = e;
        self.n_all = self.n_all.wrapping_add(1);
        if self.armed {
            if (self.n_after as usize) < TR_NAFTER {
                self.after[self.n_after as usize] = e;
            }
            self.n_after = self.n_after.saturating_add(1);
        }
    }
    /// One command answered: the counters, then the entry (`asc` replaces
    /// byte 1 for a CHECK; `dt`: [`dt_code`] since the previous entry).
    #[allow(clippy::too_many_arguments)]
    pub fn cmd(&mut self, pkt: bool, op: u8, b1: u8, kind: u8, detail: u8, asc: u8, dt: u8) {
        fn inc(c: &mut u8) {
            *c = c.saturating_add(1);
        }
        if pkt {
            match (op, b1) {
                (0x52, 0x00) => inc(&mut self.c52[0]),
                (0x52, 0x81) => inc(&mut self.c52[1]),
                (0x52, 0x82) => inc(&mut self.c52[2]),
                (0x00, _) => inc(&mut self.cops[0]),
                (0x10, _) => inc(&mut self.cops[1]),
                (0x13, _) => inc(&mut self.cops[2]),
                (0x14, _) => inc(&mut self.cops[3]),
                _ => {}
            }
            if kind == TK_PIO && (op == 0x30 || op == 0x31) {
                self.npio = self.npio.saturating_add(1);
            }
        }
        if kind == TK_NODONE && detail == ND_POSTED {
            self.n_posted = self.n_posted.saturating_add(1);
        }
        let b1 = if kind == TK_CHECK { asc } else { b1 };
        self.push(tr_entry(pkt, op, b1, dt, kind, detail));
    }
    pub fn event(&mut self, code: u8, dt: u8) {
        self.push(tr_entry(false, code, 0, dt, TK_EVENT, 0));
    }
    /// B5v3: a `0x52` remount of `dir` failed (`r`: the parser's reason).
    pub fn rm_fail(&mut self, dir: u16, r: u8) {
        self.n_rmfail = self.n_rmfail.saturating_add(1);
        self.rmfail_dir = dir8(dir);
        self.rmfail_r = r;
    }
    /// A hand-raised INTRQ taken back (a Command write overtook it).
    pub fn irq_race(&mut self) {
        self.n_irq_race = self.n_irq_race.saturating_add(1);
    }
    /// The [`TR_NW`] words for the page (from [`FR_TR`]); unused entries
    /// 0xFFFF_FFFF (erased).
    pub fn pack(&self, autoq_s: u32, nop_def: u8) -> [u32; TR_NW] {
        let mut w = [0xFFFF_FFFFu32; TR_NW];
        let nring = (self.n_all as usize).min(TR_NRING);
        w[TR_HDR] = TR_MAGIC << 24 | (nring as u32) << 20 | ((nop_def & 0xF) as u32) << 16
            | (self.n_irq_race.min(15) as u32) << 12
            | autoq_s.min(0xFFF);
        let na = (self.n_after as usize).min(TR_NAFTER);
        w[TR_AFTER..TR_AFTER + na].copy_from_slice(&self.after[..na]);
        for i in 0..nring {
            // Oldest first.
            let j = (self.n_all as usize - nring + i) % TR_NRING;
            w[TR_RING + i] = self.ring[j];
        }
        w[TR_C52] = u32::from_le_bytes([self.c52[0], self.c52[1], self.c52[2], self.rmfail_dir]);
        w[TR_COPS] = u32::from_le_bytes(self.cops);
        w[TR_CN] = self.n_after.min(0xFF) | (self.n_rmfail as u32) << 8 | self.npio.min(0xFFFF) << 16;
        w[TR_TW] = self.sw_ms.min(0xFFFF) | (self.n_posted as u32) << 16 | (self.rmfail_r as u32) << 24;
        w
    }
    /// The (index, value) pairs of [`fr_build`]'s `extra` for the page.
    pub fn extra(&self, autoq_s: u32, nop_def: u8) -> [(usize, u32); TR_NW] {
        let w = self.pack(autoq_s, nop_def);
        let mut x = [(0usize, 0u32); TR_NW];
        for (i, e) in x.iter_mut().enumerate() {
            *e = (FR_TR + i, w[i]);
        }
        x
    }
}
impl Default for Trace {
    fn default() -> Self {
        Trace::new()
    }
}
/// The page holds a trace (an older page has 0xFFFF_FFFF at [`FR_TR`];
/// B5v1's layout counts too).
pub const fn fr_has_trace(w: &[u32; FR_NW]) -> bool {
    w[FR_TR] >> 24 == TR_MAGIC || w[FR_TR] >> 24 == TR_MAGIC_V2 || w[FR_TR] >> 24 == TR_MAGIC_V1
}

/// B5v2: the late-INTRQ rule of a status post (`b4_srv.rs` `post`, B3's
/// harness): after the status write took, INTRQ is raised by hand only if
/// it reads low, the host has not read Status since (`hostrd == st0`) and
/// no newer command came, judged on reads taken in that order with the
/// command number read last (`seq_same`). A Command write clears INTRQ and
/// the core's Status-read count (slot 24) at once, so a host that read
/// Status and wrote its next command between the reads looks like one that
/// never read Status: B5v1 read the number first and could raise INTRQ
/// into the next command's CDB phase (b5-2: a REQ_ERROR right after 0x71's
/// CHECK whose data-in the host never drained).
/// B5v3: a count saturated at 0xFF is judged as B5v1 did (equal: INTRQ by
/// hand). B5v2 refused it; b5-3 (BIOS menu, no record) came with that
/// rule, so only the provable race (the command number changed) refuses.
/// The BIOS reads Status about once a command and polls AltStatus (F0 §2),
/// and every Command write zeroes the count, so 0xFF is not expected; a
/// spurious INTRQ after a read Status is what B5v1 did and GDmenu booted.
pub const fn late_irq(st_took: bool, intrq: bool, hostrd: u16, st0: u16, seq_same: bool) -> bool {
    st_took && !intrq && hostrd == st0 && seq_same
}

// ---- R211: behind the GDEMU 6.0 resident (16 KB at 0x80000, b4 at 0x84000) ------------------------

/// The boot button after the resident's report (Fable F2). The resident
/// reads the button first; `btn` = its report says the button was held,
/// `wrote` = it wrote a new image in this boot. Returns (held, idle lows for
/// [`Btn::new`]):
/// * no `btn`: b4's own samples, as before;
/// * `btn` and nothing written: the old escape (b), even if the button has
///   been let go by now;
/// * `btn` and written: no escape, and the idle level is **high** (the pad's
///   pull-up; `Btn::new(0)`), not the level read now: the user may still be
///   holding the button from the update, and calibrating on that would take
///   its release for a press (a long-press quiesce).
/// R211 (T6, HW 12-04): a boot whose report has `BTN` and `WROTE` may
/// still have the button held when the service starts (the user keeps it
/// down until the update is over). That press began before b4 and is not
/// the long-press quiesce or a disc switch: the service's button trackers
/// start as "held, wait for the release" ([`Btn::new_held`],
/// `b7sw::Press::new_held`).
pub const fn still_held(btn: bool, wrote: bool) -> bool {
    btn && wrote
}

pub const fn after_resident(held: bool, idle_lows: u32, btn: bool, wrote: bool) -> (bool, u32) {
    if !btn {
        (held, idle_lows)
    } else if wrote {
        (false, 0)
    } else {
        (true, idle_lows)
    }
}

/// The spare page 0x9FE00 (page 510): b4's memo of the last `NETGD.OGF` the
/// resident refused for its content (Fable F3; key with the file's CRC,
/// Sonnet S2). Written by b4 only (its
/// record-page routine), never by the resident or an update (their EWP
/// allowlist ends at page 509), never part of the image (it ends below
/// 0x9FE00).
pub const OGF_MEMO_ADDR: u32 = 0x0009_FE00;
pub const OGF_MEMO_PAGE: u32 = (OGF_MEMO_ADDR - FLASH_BASE) / FLASH_PAGE;
const _: () = assert!(OGF_MEMO_PAGE == 510 && OGF_MEMO_ADDR + FLASH_PAGE == FLASH_REC_ADDR);
pub const OGF_MEMO_MAGIC: u32 = u32::from_le_bytes(*b"B4OR");

/// The memo page: magic, the refused file's application length, trailer
/// word and the CRC-32 of the file's payload bytes as read from the card
/// (`file_crc`), then the CRC-32 of those four words, the rest erased.
/// `file_crc` is in the key (R211, Sonnet S2): a copy that went wrong keeps
/// the length, the header and usually the trailer of the right file, so
/// without it the right file, copied again, would never be asked for.
pub fn ogf_memo_build(len: u32, trailer: u32, file_crc: u32) -> [u32; FR_NW] {
    let mut w = [0xFFFF_FFFFu32; FR_NW];
    w[0] = OGF_MEMO_MAGIC;
    w[1] = len;
    w[2] = trailer;
    w[3] = file_crc;
    w[4] = ogf_memo_crc(&w);
    w
}

fn ogf_memo_crc(w: &[u32; FR_NW]) -> u32 {
    let mut c = b1::CRC_INIT;
    for x in &w[..4] {
        c = b1::crc32_update(c, &x.to_le_bytes());
    }
    b1::crc32_finish(c)
}

fn ogf_memo_valid(w: &[u32; FR_NW]) -> bool {
    w[0] == OGF_MEMO_MAGIC && w[4] == ogf_memo_crc(w)
}

/// The cheap first look (no file read): a valid memo with this length and
/// trailer. Only then is the file's CRC worth computing for
/// [`ogf_memo_holds`].
pub fn ogf_memo_may_hold(w: &[u32; FR_NW], len: u32, trailer: u32) -> bool {
    ogf_memo_valid(w) && w[1] == len && w[2] == trailer
}

/// The memo names exactly this file (length, trailer word, payload CRC).
pub fn ogf_memo_holds(w: &[u32; FR_NW], len: u32, trailer: u32, file_crc: u32) -> bool {
    ogf_memo_may_hold(w, len, trailer) && w[3] == file_crc
}

/// The page may be written: erased, or a memo (anything else is not ours).
pub fn ogf_memo_page_ours(w: &[u32; FR_NW]) -> bool {
    w.iter().all(|&x| x == u32::MAX) || ogf_memo_valid(w)
}

/// Resident result codes (`bootcore::boot::RESULT_*`) that blame the file
/// itself: 5 (header / descriptor / vectors refused) and 8 (CRC, truncated).
/// The others (no card, no file, read error, lock, write, verify) may pass,
/// so the request is made again on a later boot.
pub const fn ogf_refused_for_content(result: u8) -> bool {
    matches!(result, 5 | 8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OgfAction {
    /// Nothing to do (same image, a file refused before, not allowed).
    None,
    /// Ask the resident (GPBR0 + reset).
    Request,
    /// The resident has just refused this file for its content: write the
    /// memo, do not ask again.
    Remember,
}

/// What b4 does with a `NETGD.OGF` whose header suits this board:
/// `differs` = `app_differs` said so, `req` / `result` = the resident's
/// report of this boot (`REQ` set: this boot answers b4's own request),
/// `memo` = the memo page names this file, `allowed` = rule X6.
pub const fn ogf_action(differs: bool, req: bool, result: u8, memo: bool, allowed: bool) -> OgfAction {
    if !differs {
        OgfAction::None
    } else if req && ogf_refused_for_content(result) {
        if memo {
            OgfAction::None
        } else {
            OgfAction::Remember
        }
    } else if memo || !allowed {
        OgfAction::None
    } else {
        OgfAction::Request
    }
}
