//! `b4`: boot stage B4 on the GDEMU 6.0 (`docs/research/ag16k-b4-plan.md`,
//! pure part `psload::b4`). The first production-style NetGD build: flashed
//! at 0x80000 on its own (no resident), or (feature `resident`, R211) at
//! 0x84000 behind the 16 KB resident (`mcu/resident`), which updates it from
//! the card's `NETGD.OGF`; it runs at power-on with no SWD arm:
//!
//! 1. Escapes first (user decision U3), before any line moves: GPBR4 left at
//!    `B4RN` (the last run was reset while it may have been driving) or
//!    `B4FL` (it stopped on a fault / panic), or the board button (PA20)
//!    held: drive nothing, R14 never low, the FPGA never loaded.
//! 2. The SD card (`b4_card.rs`, B3's mount): HSMCI, FAT32, `NETGD.BIT` =
//!    v55p (length, POSIX cksum, CRC-32, a CRC per sector), the GDI of the
//!    folder (GPBR5 override, else GDEMU.INI's `reset_goto` (b7v4; if it
//!    does not mount, the next), else the build's `NETGD_B4_DIR`, else 01;
//!    `psload::b7ini`). Any failure: an escape (nothing driven; GPBR4 = `B4SP`).
//! 3. GPBR4 = `B4RN`, then v55p by PS from the card (B1 / B3's load at
//!    stage 4, `psload::b4::load_keep`: CONF_DONE at the predicted clock, the
//!    whole file, nCONFIG left released). Not ok: nCONFIG low, an escape.
//! 4. The bus on the SMC at v55p's timing (`b4_bus.rs`), g1gate_p and the
//!    core up, SECNR, R14 low, groups 1 / 4 / 5 (`b4_srv.rs` `up`), then the
//!    service until power-off (`b4_srv.rs` `run`).
//!
//! Every stop of a driving run (a service stop, panic, HardFault, the
//! default handler, the SysTick heartbeat) releases R14 FIRST, then the bus
//! (DMAC, SMC pins, PA30 / PA26), then DCLK / DATA0 and nCONFIG low, then
//! writes GPBR4 = `B4FL` and halts with RTT readable (`fpga_off`).
//! Logged as `PF b4 ...` (psmodel `--b4`).

/// R218: a verbose bring-up line (per-command / per-read traces, timing
/// splits, bus bring-up values). Logged only in a `NETGD_B4_DIAG=1` build;
/// in the product (unset / 0) the call site and its arguments are compiled
/// out. Error lines, the boot record, the summaries (`PF b4 sum` / `map` /
/// `rec`, `sdw end`, `ogfw`) stay plain `info!` / `error!`.
macro_rules! diag {
    ($($a:tt)*) => {
        if crate::b4::DIAG {
            defmt::info!($($a)*);
        }
    };
}

#[path = "b4_cdda.rs"]
mod au;
#[path = "b4_bus.rs"]
mod bus;
#[path = "b4_card.rs"]
mod card;
#[path = "b4_flash.rs"]
mod flash;
#[path = "b4_prev.rs"]
mod prev;
#[path = "b4_srv.rs"]
mod srv;

use crate::cyclone;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use defmt::{error, info};
use embassy_atsam3::pac;
use psload::b4 as t;
use psload::b7ini;
use psload::b7sw;
use psload::guarded::{self, GuardedPsPins};
use psload::sweep8::{LinePins, L_CONF_DONE, L_NSTATUS};
use psload::PsPins;

const MCK_HZ: u32 = bootcore::part::MCK_HZ;
const _: () = assert!(MCK_HZ / 1_000_000 == psload::b1::MCK_MHZ, "psload::b1 / b4's SMC cycles assume this MCK");
/// MCK cycles in `us` microseconds.
pub(crate) const fn cyc(us: u32) -> u32 {
    us * (MCK_HZ / 1_000_000)
}

const NCONFIG_BIT: u32 = 1 << 25; // PA25
const DATA0_BIT: u32 = 1 << 23; // PA23
const DCLK_BIT: u32 = 1 << 24; // PA24
const CONF_DONE_BIT: u32 = 1 << 1; // PB1
const NSTATUS_BIT: u32 = 1 << 2; // PB2
const BTN_BIT: u32 = 1 << 20; // PA20, the board button (low = pressed)

/// The folder when GPBR5 holds no override: `NETGD_B4_DIR` at build time
/// (1..9999, B7 §2.5; unset or empty: 01).
const DEFAULT_DIR: u16 = match option_env!("NETGD_B4_DIR") {
    Some(s) => parse_dir(s.as_bytes()),
    None => 1,
};
const fn parse_dir(b: &[u8]) -> u16 {
    let mut v = 0u32;
    let mut i = 0;
    if b.is_empty() {
        return 1;
    }
    if b.len() > 4 {
        panic!("NETGD_B4_DIR: 1 to 4 digits (1..9999)");
    }
    while i < b.len() {
        let c = b[i];
        if c < b'0' || c > b'9' {
            panic!("NETGD_B4_DIR: digits only");
        }
        v = v * 10 + (c - b'0') as u32;
        i += 1;
    }
    if v < 1 || v > 9999 {
        panic!("NETGD_B4_DIR: 1..9999");
    }
    v as u16
}
const _: () = assert!(t::folder_ok(DEFAULT_DIR));
/// `NETGD_B4_SMC=t2` at build time: B1's T2 timing by default (the GPBR5
/// bit `HOST_T2` asks for it too), else v55p's recommended timing.
const DEFAULT_T2: bool = match option_env!("NETGD_B4_SMC") {
    Some(s) => match s.as_bytes() {
        b"t2" => true,
        b"p" => false,
        _ => panic!("NETGD_B4_SMC: t2 or p"),
    },
    None => false,
};
/// `NETGD_B4_NOP=auto|good|abrt` at build time: the answer to the BIOS's
/// ATA NOP (GPBR5's `HOST_NOP_ABRT` asks for ABRT too). Unset / auto: b7v2
/// ABRT for every disc (B5..b7v1: GOOD for a GDI; `t::nop_abrt_for`).
pub(crate) const DEFAULT_NOP: u8 = match option_env!("NETGD_B4_NOP") {
    Some(s) => match s.as_bytes() {
        b"abrt" => t::NOP_ABRT,
        b"good" => t::NOP_GOOD,
        b"auto" | b"" => t::NOP_AUTO,
        _ => panic!("NETGD_B4_NOP: auto, good or abrt"),
    },
    None => t::NOP_AUTO,
};
const fn nop_name(n: u8) -> &'static str {
    match n {
        t::NOP_ABRT => "abrt",
        t::NOP_GOOD => "good",
        _ => "auto",
    }
}
/// `NETGD_B4_AUTOQ_S=N` at build time (diagnostic builds): quiesce after N
/// seconds without a CD_READ (0 / unset: never).
pub(crate) const AUTOQ_S: u32 = match option_env!("NETGD_B4_AUTOQ_S") {
    Some(s) => parse_u32(s.as_bytes()),
    None => 0,
};
const _: () = assert!(t::autoq_ok(AUTOQ_S), "NETGD_B4_AUTOQ_S: 0 (off) or >= 90 (the BIOS waits ~44 s before a MIL-CD's first read)");
const fn parse_u32(b: &[u8]) -> u32 {
    let mut v = 0u32;
    let mut i = 0;
    if b.len() > 4 {
        panic!("NETGD_B4_AUTOQ_S: 0..9999");
    }
    while i < b.len() {
        let c = b[i];
        if c < b'0' || c > b'9' {
            panic!("NETGD_B4_AUTOQ_S: digits only");
        }
        v = v * 10 + (c - b'0') as u32;
        i += 1;
    }
    v
}

/// b7v3: `NETGD_B7_BTN=switch|quiesce` at build time. Unset / switch: a
/// short press while serving switches to the next folder with an image
/// (stock's disc-change window, `psload::b7sw`), a press held
/// `b7sw::LONG_MS` quiesces (`AB_QUIESCE`). quiesce: b4v4..b7v2's button
/// (any press quiesces).
pub(crate) const BTN_SWITCH: bool = match option_env!("NETGD_B7_BTN") {
    Some(s) => match s.as_bytes() {
        b"switch" | b"" => true,
        b"quiesce" => false,
        _ => panic!("NETGD_B7_BTN: switch or quiesce"),
    },
    None => true,
};
/// b7v3: the window's lengths (`NETGD_B7_OPEN_MS` / `NETGD_B7_DETECT_MS`).
/// b7v4: a build override wins over GDEMU.INI's `open_time` /
/// `detect_time`; unset: the file's keys, else stock's without them, 500 /
/// 250 ms (R135) (`psload::b7ini::window`).
pub(crate) const SW_OPEN_ENV: Option<u32> = match option_env!("NETGD_B7_OPEN_MS") {
    Some(s) => Some(parse_u32(s.as_bytes())),
    None => None,
};
pub(crate) const SW_DETECT_ENV: Option<u32> = match option_env!("NETGD_B7_DETECT_MS") {
    Some(s) => Some(parse_u32(s.as_bytes())),
    None => None,
};
/// b7v4: `NETGD_B7_RESET_GOTO=1|0` at build time. Unset / 1: a Dreamcast
/// reset (a DC_RSTn fall while serving) switches back to GDEMU.INI's
/// `reset_goto` folder with the window -- only when the file sets a usable
/// `reset_goto` and GPBR5 did not choose the boot folder (`b7ini::
/// reset_target`). 0: a reset changes no disc (b7v3), the file's
/// `reset_goto` still picks the power-on folder.
pub(crate) const RESET_GOTO: bool = match option_env!("NETGD_B7_RESET_GOTO") {
    Some(s) => match s.as_bytes() {
        b"1" | b"" => true,
        b"0" => false,
        _ => panic!("NETGD_B7_RESET_GOTO: 1 or 0"),
    },
    None => true,
};
/// R212: `NETGD_B4_OGFW=1|0` at build time. Unset / 1 (and only behind
/// the resident, feature `resident`): the BBA update in place of
/// `NETGD.OGF` (`b4_ogf.rs`, `psload::b8ogf`): `0xE0` VERSION / INFO /
/// OPEN / WRITE / VERIFY / APPLY. 0, or without `resident`: `0xE0` stays an
/// unknown opcode, as before.
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
pub(crate) const OGFW: bool = cfg!(feature = "resident")
    && match option_env!("NETGD_B4_OGFW") {
        Some(s) => match s.as_bytes() {
            b"1" | b"" => true,
            b"0" => false,
            _ => panic!("NETGD_B4_OGFW: 1 or 0"),
        },
        None => true,
    };
/// R215: `NETGD_B4_SDW=1|0` at build time. Unset / 1 (R218, the product
/// since b7v14; only behind the resident with the OGF update on): the SD
/// write session (`b4_sdw.rs`, `psload::sdw`): `0xE0` ARM / DISARM /
/// VERIFY / INFO, and device 1 answered as an ATA disk over the card, only
/// while armed. 0: device 1 is never answered, `0xE0 10..13` are unknown
/// sub-commands (b7v13).
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
pub(crate) const SDW: bool = OGFW
    && match option_env!("NETGD_B4_SDW") {
        Some(s) => match s.as_bytes() {
            b"1" | b"" => true,
            b"0" => false,
            _ => panic!("NETGD_B4_SDW: 1 or 0"),
        },
        None => true,
    };
/// R222: `NETGD_B4_CUE=1|0` at build time. Unset / 1: a folder with no
/// `.GDI` and no `.CDI` is served from its Redump `.CUE` (`discimg::cue`).
/// 0: as before R222 (about 2.1 KB of flash back).
pub(crate) const CUE: bool = match option_env!("NETGD_B4_CUE") {
    None => true,
    Some(v) => match v.as_bytes() {
        b"" | b"1" => true,
        b"0" => false,
        _ => panic!("NETGD_B4_CUE: 1 or 0"),
    },
};
/// R218: `NETGD_B4_DIAG=1|0` at build time. Unset / 0 (the product): the
/// `diag!` lines are compiled out. 1: they are logged as in b7v13 / b8sdw2
/// (bench builds; with the SD write session on the image may not fit).
pub(crate) const DIAG: bool = match option_env!("NETGD_B4_DIAG") {
    Some(s) => match s.as_bytes() {
        b"1" => true,
        b"0" | b"" => false,
        _ => panic!("NETGD_B4_DIAG: 1 or 0"),
    },
    None => false,
};
/// b7v13 (B7 §2.8): `NETGD_B7_STOP_AT=N` at build time (test builds only;
/// unset / 0 = off): after N completed DMA reads the service stops with
/// `AB_WRITE` (class "recover", `psload::b7rob`), on the power-on boot only,
/// or with `NETGD_B7_STOP_ALL=1` on every boot (the cap then ends it in the
/// old stop).
pub(crate) const STOP_AT: u32 = match option_env!("NETGD_B7_STOP_AT") {
    None => 0,
    Some(v) => parse_u32(v.as_bytes()),
};
pub(crate) const STOP_ALL: bool = match option_env!("NETGD_B7_STOP_ALL") {
    None => false,
    Some(v) => match v.as_bytes() {
        b"" | b"0" => false,
        b"1" => true,
        _ => panic!("NETGD_B7_STOP_ALL: 1 or 0"),
    },
};
/// b7v13: this boot's recovery index (0 = a power-on, or any boot that did
/// not find `t::rec_mark`; 1..=`t::REC_MAX`: the n-th recovery reset).
static REC_N: AtomicU8 = AtomicU8::new(0);
pub(crate) fn rec_n() -> u8 {
    REC_N.load(Relaxed)
}
/// `SYS_GPBR0` (the resident's request word: read only here) and `RSTC_CR`
/// / `RSTC_SR` (resident-app-contract X7: KEY | PROCRST | PERRST, never
/// SYSRESETREQ).
const GPBR0: u32 = 0x400E_1290;
const RSTC_CR: u32 = 0x400E_1200;
const RSTC_SR: u32 = 0x400E_1204;
const RSTC_PROC_PERI_RESET: u32 = 0xA500_0005;

/// b7v4: GDEMU.INI found | the reset switch armed << 1 | the boot folder is
/// `reset_goto`'s << 2 | its folder failed (fallback) << 3, and the reset
/// switches done (`b7ini::fr_ini`, the flash record's `FR_BTN` bits 24..31).
static INI_FLAGS: AtomicU32 = AtomicU32::new(0);
static RST_GOTO_N: AtomicU32 = AtomicU32::new(0);
pub(crate) fn rst_goto_note() {
    RST_GOTO_N.fetch_add(1, Relaxed);
}

/// b6v3: the early flash record (`t::FW_UP`), in diagnostic builds only
/// (`NETGD_B4_AUTOQ_S` set): one more page write a boot.
pub(crate) const EARLY_REC: bool = AUTOQ_S != 0;
/// `NETGD_B6_AUDIO=early|late` at build time: the audio group (CDCLK) on
/// from the bring-up (b6v2, the default) or from the first CD_PLAY (b6v1's
/// way: the comparison build).
pub(crate) const AUDIO_EARLY: bool = match option_env!("NETGD_B6_AUDIO") {
    Some(s) => match s.as_bytes() {
        b"early" | b"" => true,
        b"late" => false,
        _ => panic!("NETGD_B6_AUDIO: early or late"),
    },
    None => true,
};

/// `NETGD_B6_FMT=0xNNNN` (or decimal) at build time: v55q / v55r's CD-DA format
/// register (core slot 33, `psload::cdda::FMT_*`) held at this value instead
/// of the default, no sweep.
pub(crate) const FMT_PIN: Option<u16> = match option_env!("NETGD_B6_FMT") {
    Some(s) if !s.is_empty() => Some(parse_u16(s.as_bytes())),
    _ => None,
};
/// b6v5: `NETGD_B6_SWEEP=1` at build time (diagnostic builds only): the
/// b6v4 sweep (`psload::cdda::FMT_TABLE`, a step every 4 s of audio played
/// since the CD_PLAY; `NETGD_B6_FMT_START`, `NETGD_B6_FMT_CONT`,
/// `NETGD_B6_LOOP` need it). Unset (product and normal test builds): slot 33
/// holds `psload::cdda::FMT_DEFAULT` (b6v7: 0 with v55r; b6v5 / b6v6: 0x0500
/// with v55q, HW 2026-12-02), written at the
/// bring-up and at every CD_PLAY. `NETGD_B6_FMT` wins over both.
pub(crate) const SWEEP: bool = match option_env!("NETGD_B6_SWEEP") {
    Some(s) => match s.as_bytes() {
        b"1" => true,
        b"0" | b"" => false,
        _ => panic!("NETGD_B6_SWEEP: 1 or 0"),
    },
    None => false,
};
/// The format register never changes during a play (no sweep).
pub(crate) const FMT_FIXED: bool = psload::cdda::fmt_fixed(FMT_PIN, SWEEP);
const fn env_set(v: Option<&str>) -> bool {
    match v {
        Some(_) => true,
        None => false,
    }
}
const _: () = {
    if !SWEEP
        && (env_set(option_env!("NETGD_B6_FMT_START"))
            || env_set(option_env!("NETGD_B6_FMT_CONT"))
            || env_set(option_env!("NETGD_B6_LOOP")))
    {
        panic!("NETGD_B6_FMT_START / NETGD_B6_FMT_CONT / NETGD_B6_LOOP: sweep builds only (NETGD_B6_SWEEP=1)");
    }
};
/// `NETGD_B6_FMT_START=N` at build time (with `NETGD_B6_SWEEP=1`): the
/// sweep's step at a CD_PLAY (0..83, default 0), for a track too short to
/// reach the later steps.
pub(crate) const FMT_START: u8 = match option_env!("NETGD_B6_FMT_START") {
    Some(s) if !s.is_empty() => {
        let v = parse_u16(s.as_bytes());
        if v as usize >= psload::cdda::FMT_STEPS {
            panic!("NETGD_B6_FMT_START: 0..83");
        }
        v as u8
    }
    _ => 0,
};
const fn parse_u16(b: &[u8]) -> u16 {
    let hex = b.len() > 2 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X');
    let (mut i, radix) = if hex { (2, 16u32) } else { (0, 10u32) };
    let mut v = 0u32;
    while i < b.len() {
        let c = b[i];
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u32,
            b'a'..=b'f' if hex => (c - b'a') as u32 + 10,
            b'A'..=b'F' if hex => (c - b'A') as u32 + 10,
            _ => panic!("NETGD_B6_FMT / NETGD_B6_FMT_START: a number (decimal or 0x hex)"),
        };
        v = v * radix + d;
        if v > 0xFFFF {
            panic!("NETGD_B6_FMT / NETGD_B6_FMT_START: 16 bits at most");
        }
        i += 1;
    }
    v as u16
}

pub(crate) fn pio(port: usize) -> &'static pac::pioa::RegisterBlock {
    unsafe {
        match port {
            0 => &*pac::PIOA::PTR,
            1 => &*pac::PIOB::PTR,
            _ => &*pac::PIOC::PTR,
        }
    }
}

pub(crate) mod dwt {
    use core::ptr::{read_volatile, write_volatile};
    const DEMCR: *mut u32 = 0xE000_EDFC as *mut u32;
    const DWT_CTRL: *mut u32 = 0xE000_1000 as *mut u32;
    const DWT_CYCCNT: *mut u32 = 0xE000_1004 as *mut u32;
    /// TRCENA and CYCCNTENA on (a probe-rs reset may have cleared DEMCR).
    pub fn on() {
        unsafe {
            write_volatile(DEMCR, read_volatile(DEMCR) | 1 << 24);
            cortex_m::asm::dsb();
            write_volatile(DWT_CTRL, read_volatile(DWT_CTRL) | 1);
        }
    }
    #[inline(always)]
    pub fn now() -> u32 {
        unsafe { read_volatile(DWT_CYCCNT) }
    }
}

// ---- time, the trip and the heartbeat -----------------------------------------------------------

static TICKS: AtomicU32 = AtomicU32::new(0);
/// The PS load's limit (tick), `u32::MAX` = none.
static DEADLINE: AtomicU32 = AtomicU32::new(u32::MAX);
static TRIPPED: AtomicBool = AtomicBool::new(false);
static TRIP_AB: AtomicU8 = AtomicU8::new(0);
/// The service's heartbeat (tick of the last `beat`), armed once G1 may be
/// driven.
static HB: AtomicU32 = AtomicU32::new(0);
static HB_ON: AtomicBool = AtomicBool::new(false);
/// The PS lines and the bus may be driven (after the escapes and the mount).
static DRIVE_OK: AtomicBool = AtomicBool::new(false);
/// nCONFIG may be sunk by the fault paths.
static NCONFIG_ARMED: AtomicBool = AtomicBool::new(false);
/// b6v3: past the boot escapes (the flash page is not being read back: the
/// fault paths may write it).
static PAST_ESC: AtomicBool = AtomicBool::new(false);
/// b6v3: `end` was reached (it writes the record itself), or a fault path
/// wrote it.
static ENDED: AtomicBool = AtomicBool::new(false);
/// b6v3: the tick of the first trip (`t::FW_TRIP`'s clock), the late write
/// done.
static TRIP_T: AtomicU32 = AtomicU32::new(0);
static TRIP_LATE: AtomicBool = AtomicBool::new(false);

/// ms since boot (SysTick, 1 kHz).
#[inline(always)]
pub(crate) fn ms() -> u32 {
    TICKS.load(Relaxed)
}
#[inline(always)]
pub(crate) fn tripped() -> bool {
    TRIPPED.load(Relaxed)
}
#[inline(always)]
pub(crate) fn beat() {
    HB.store(TICKS.load(Relaxed), Relaxed);
}

// ---- A-8: the LED (PB18, v5.5's red LED; sweep 11 T1: on no FPGA ball, not
// an SD line). Push-pull while a pattern runs (low = lit on v5.5; the other
// polarity shows the same blinks inverted), an input with pull-up after.
const LED_BIT: u32 = 1 << 18; // PB18
static LED_KIND: AtomicU8 = AtomicU8::new(t::LED_OFF);
static LED_N: AtomicU32 = AtomicU32::new(0);
static LED_T0: AtomicU32 = AtomicU32::new(0);

/// Start a pattern (any context).
pub(crate) fn led(kind: u8, n: u32) {
    LED_N.store(n, Relaxed);
    LED_T0.store(TICKS.load(Relaxed), Relaxed);
    LED_KIND.store(kind, Relaxed);
    let p = pio(1);
    unsafe {
        p.sodr.write_with_zero(|w| w.bits(LED_BIT));
        p.per.write_with_zero(|w| w.bits(LED_BIT));
        p.mddr.write_with_zero(|w| w.bits(LED_BIT));
        p.oer.write_with_zero(|w| w.bits(LED_BIT));
    }
}
fn led_tick(now: u32) {
    let kind = LED_KIND.load(Relaxed);
    if kind == t::LED_OFF {
        return;
    }
    let dt = now.wrapping_sub(LED_T0.load(Relaxed));
    let p = pio(1);
    if kind == t::LED_BOOT && dt >= 1_000 {
        LED_KIND.store(t::LED_OFF, Relaxed);
        unsafe {
            p.odr.write_with_zero(|w| w.bits(LED_BIT));
            p.puer.write_with_zero(|w| w.bits(LED_BIT));
        }
        return;
    }
    unsafe {
        if t::led_lit(kind, LED_N.load(Relaxed), dt) {
            p.codr.write_with_zero(|w| w.bits(LED_BIT));
        } else {
            p.sodr.write_with_zero(|w| w.bits(LED_BIT));
        }
    }
}

// ---- A-1: the button while serving ------------------------------------------------------------
static mut BTN: t::Btn = t::Btn::new(0);
static BTN_LOWS: AtomicU32 = AtomicU32::new(0);
/// The service loop's look at PA20 (main context only): true once a press
/// is debounced (the level differs from boot's idle level 5 x 10 ms).
pub(crate) fn btn_poll(now: u32) -> bool {
    let high = pio(0).pdsr.read().bits() & BTN_BIT != 0;
    unsafe { (*core::ptr::addr_of_mut!(BTN)).poll(now, high) }
}
/// b7v3: press / release on the same pad (main context only).
static mut PRESS: b7sw::Press = b7sw::Press::new(true);
pub(crate) fn btn_ev(now: u32) -> b7sw::Ev {
    let high = pio(0).pdsr.read().bits() & BTN_BIT != 0;
    unsafe { (*core::ptr::addr_of_mut!(PRESS)).poll(now, high) }
}
/// b7v3: button switches this boot | the last one's folder << 8 | it ended
/// empty << 16 (the flash record's `FR_BTN` bits 10..23).
static BTN_SW: AtomicU32 = AtomicU32::new(0);
pub(crate) fn btn_sw_note(to: u16, empty: bool) {
    let n = (BTN_SW.load(Relaxed) & 0xFF).saturating_add(1).min(0xFF);
    BTN_SW.store(n | (t::dir8(to) as u32) << 8 | (empty as u32) << 16, Relaxed);
}

// ---- C-1: the warm boot's FPGA, unconfigured before the card ---------------------------------
static C1: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// The SD pads and the card detect: PA1, PA3..PA8.
const SD_PADS_A: u32 = 1 << 1 | 0x3F << 3;

/// The SysTick hook: the PS load's limit and the service's heartbeat; the
/// RTT up channel kept non-blocking (b6v5).
fn on_tick() {
    let t = TICKS.fetch_add(1, Relaxed).wrapping_add(1);
    if WDT_ON.load(Relaxed) {
        unsafe { core::ptr::write_volatile(WDT_CR as *mut u32, 0xA500_0001) };
    }
    // b6v5: a probe's detach must not leave the log blocking (`rtt.rs`).
    crate::rtt::nonblock();
    led_tick(t);
    if t >= DEADLINE.load(Relaxed) {
        trip(t::AB_TRIP);
    }
    if HB_ON.load(Relaxed) && t.wrapping_sub(HB.load(Relaxed)) > t::HB_MS {
        trip(t::AB_HANG);
    }
    // b6v3: tripped and the main code never got to its end (a spin that
    // does not look at the trip): the record from here, once. R14, the bus
    // and the FPGA went off at the trip.
    if TRIPPED.load(Relaxed)
        && PAST_ESC.load(Relaxed)
        && !ENDED.load(Relaxed)
        && t.wrapping_sub(TRIP_T.load(Relaxed)) >= t::TRIP_LATE_MS
        && !TRIP_LATE.swap(true, Relaxed)
    {
        fpga_off();
        flash_rec(t::FW_TRIP, t::ESC_NONE, TRIP_AB.load(Relaxed), &prev::current(), gpbr_read(t::GPBR_STATE), None);
        // b7v13: a hung service (AB_HANG) is class "recover".
        rec_try(t::AB_TRIP, true);
    }
}
/// From any context: tripped first (the code it interrupts sees it), then
/// R14, the bus and the FPGA off, the fault marker.
fn trip(ab: u8) {
    if !TRIPPED.swap(true, Relaxed) {
        TRIP_AB.store(ab, Relaxed);
        TRIP_T.store(TICKS.load(Relaxed), Relaxed);
    }
    HB_ON.store(false, Relaxed);
    DEADLINE.store(u32::MAX, Relaxed);
    fpga_off();
    if DRIVE_OK.load(Relaxed) {
        gpbr_write(t::GPBR_STATE, t::MARK_FAULT);
    }
    prev::end(t::END_TRIP, 0, ab, TRIP_AB.load(Relaxed));
}

fn gpbr_read(a: u32) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn gpbr_write(a: u32, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) };
    cortex_m::asm::dsb();
}

// ---- the PS lines -------------------------------------------------------------------------------

/// The five PS lines by register (any context, zero-sized), as B1's. Every
/// drive is refused before `DRIVE_OK` (the escapes and the mount passed).
pub struct Pins;

impl PsPins for Pins {
    #[inline(always)]
    fn set_nconfig(&mut self, high: bool) {
        if high {
            self.release_nconfig()
        } else {
            self.assert_nconfig()
        }
    }
    #[inline(always)]
    fn set_dclk(&mut self, high: bool) {
        unsafe {
            if high {
                pio(0).sodr.write_with_zero(|w| w.bits(DCLK_BIT));
            } else {
                pio(0).codr.write_with_zero(|w| w.bits(DCLK_BIT));
            }
        }
    }
    #[inline(always)]
    fn set_data(&mut self, high: bool) {
        unsafe {
            if high {
                pio(0).sodr.write_with_zero(|w| w.bits(DATA0_BIT));
            } else {
                pio(0).codr.write_with_zero(|w| w.bits(DATA0_BIT));
            }
        }
    }
    #[inline(always)]
    fn nstatus_high(&mut self) -> bool {
        !tripped() && pio(1).pdsr.read().bits() & NSTATUS_BIT != 0
    }
    #[inline(always)]
    fn conf_done_high(&mut self) -> bool {
        pio(1).pdsr.read().bits() & CONF_DONE_BIT != 0
    }
}

impl GuardedPsPins for Pins {
    #[inline(always)]
    fn tripped(&mut self) -> bool {
        tripped()
    }
    fn mark_run_started(&mut self) {}
    #[inline(always)]
    fn assert_nconfig(&mut self) {
        if !DRIVE_OK.load(Relaxed) {
            return;
        }
        NCONFIG_ARMED.store(true, Relaxed);
        unsafe {
            pio(0).codr.write_with_zero(|w| w.bits(NCONFIG_BIT));
            pio(0).oer.write_with_zero(|w| w.bits(NCONFIG_BIT));
        }
    }
    fn release_nconfig(&mut self) {
        cortex_m::interrupt::free(|_| {
            if !tripped() {
                unsafe { pio(0).odr.write_with_zero(|w| w.bits(NCONFIG_BIT)) };
            }
        });
    }
    fn disarm_nconfig(&mut self) {
        NCONFIG_ARMED.store(false, Relaxed);
        unsafe { pio(0).odr.write_with_zero(|w| w.bits(NCONFIG_BIT)) };
    }
    #[inline(always)]
    fn data0_high(&mut self) -> bool {
        pio(0).pdsr.read().bits() & DATA0_BIT != 0
    }
    #[inline(always)]
    fn dclk_high(&mut self) -> bool {
        pio(0).pdsr.read().bits() & DCLK_BIT != 0
    }
    fn data_lines_passed(&mut self, _l: guarded::DataLineLevels) {}
    fn enable_data_outputs(&mut self) -> bool {
        cortex_m::interrupt::free(|_| {
            if tripped() || !DRIVE_OK.load(Relaxed) {
                return false;
            }
            unsafe {
                pio(0).codr.write_with_zero(|w| w.bits(DCLK_BIT | DATA0_BIT));
                pio(0).oer.write_with_zero(|w| w.bits(DCLK_BIT | DATA0_BIT));
            }
            true
        })
    }
    #[inline(always)]
    fn release_data_outputs(&mut self, keep_dclk: bool) {
        let bits = if keep_dclk { DATA0_BIT } else { DATA0_BIT | DCLK_BIT };
        unsafe {
            pio(0).odr.write_with_zero(|w| w.bits(bits));
            pio(0).puer.write_with_zero(|w| w.bits(bits));
        }
    }
}

impl LinePins for Pins {
    #[inline(always)]
    fn lines(&mut self) -> u8 {
        let b = pio(1).pdsr.read().bits();
        (b & NSTATUS_BIT != 0) as u8 * L_NSTATUS | (b & CONF_DONE_BIT != 0) as u8 * L_CONF_DONE
    }
}

/// The five PS lines and the button to PIO inputs with pull-up, latches 0,
/// nothing driven (whatever the boot ROM or an earlier firmware left).
fn lines_to_input() {
    const A: u32 = NCONFIG_BIT | DCLK_BIT | DATA0_BIT | BTN_BIT;
    const B: u32 = NSTATUS_BIT | CONF_DONE_BIT;
    for (port, m) in [(0, A), (1, B)] {
        let p = pio(port);
        unsafe {
            p.odr.write_with_zero(|w| w.bits(m));
            p.codr.write_with_zero(|w| w.bits(m));
            p.idr.write_with_zero(|w| w.bits(m));
            p.mddr.write_with_zero(|w| w.bits(m));
            p.ifdr.write_with_zero(|w| w.bits(m));
            p.puer.write_with_zero(|w| w.bits(m));
            p.per.write_with_zero(|w| w.bits(m));
        }
    }
}

// ---- the stop paths -----------------------------------------------------------------------------

/// Every exit: R14 released first and the bus quiet (DMAC off, SMC pins
/// back to PIO, PA30 low = core in reset, PA26 low), then DCLK / DATA0
/// inputs and nCONFIG low if armed, then the bus lines back to their boot
/// state (PCK0 off). Any context, idempotent.
#[inline(never)]
pub fn fpga_off() {
    bus::quiesce();
    guarded::fault_release(&mut Pins, NCONFIG_ARMED.load(Relaxed));
    bus::release_all();
}

/// The default handler's path (main.rs): off, the fault marker.
pub fn fault_stop() {
    trip(t::AB_TRIP);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // R14 / bus first, then the record (review b4v1).
    trip(t::AB_TRIP);
    prev::end(t::END_PANIC, 0, t::AB_TRIP, TRIP_AB.load(Relaxed));
    cortex_m::interrupt::disable();
    fault_rec();
    crate::rtt::nonblock();
    match info.location() {
        Some(l) => error!("PF b4 panic at {=str}:{=u32}; R14 / bus / FPGA released", l.file(), l.line()),
        None => error!("PF b4 panic; R14 / bus / FPGA released"),
    }
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

#[cortex_m_rt::exception]
unsafe fn HardFault(ef: &cortex_m_rt::ExceptionFrame) -> ! {
    bus::quiesce();
    guarded::fault_release(&mut Pins, NCONFIG_ARMED.load(Relaxed));
    bus::release_all();
    if DRIVE_OK.load(Relaxed) {
        gpbr_write(t::GPBR_STATE, t::MARK_FAULT);
    }
    prev::end(t::END_HARDFAULT, 0, t::AB_TRIP, TRIP_AB.load(Relaxed));
    // b6v3: where (the stacked PC; `psmodel --b4-prev` shows it with the
    // HardFault end), and the record to flash.
    prev::set(t::P_MODEERR, ef.pc());
    fault_rec();
    loop {
        cortex_m::asm::wfi();
    }
}

/// b6v3: the flash record of a fault (panic, HardFault, the default
/// handler's panic), once, past the boot escapes only (before them the
/// page may be the one being read back). R14 / bus / FPGA are released.
fn fault_rec() {
    if !PAST_ESC.load(Relaxed) || ENDED.swap(true, Relaxed) {
        return;
    }
    flash_rec(t::FW_FAULT, t::ESC_NONE, t::AB_TRIP, &prev::current(), gpbr_read(t::GPBR_STATE), None);
}

/// The flash copy of `rec` with the trailer (A-3; B5v1: the command trace
/// in words 43..62). `c1`: the C-1 words' place taken (`t::FW_RSTRUN`).
fn flash_rec(fw: u32, why: u8, ab: u8, rec: &[u32; t::P_NW], gpbr4: u32, c1: Option<[u32; 4]>) {
    let bl = BTN_LOWS.load(Relaxed);
    let idle_high = unsafe { (*core::ptr::addr_of!(BTN)).idle_high };
    let c1 = c1.unwrap_or([C1[0].load(Relaxed), C1[1].load(Relaxed), C1[2].load(Relaxed), C1[3].load(Relaxed)]);
    let mut ex = [(0usize, 0u32); 8 + t::TR_NW];
    ex[..8].copy_from_slice(&[
        (t::FR_WHY, fw | (why as u32) << 8 | (ab as u32) << 16),
        (t::FR_T, ms()),
        (t::FR_C1_A0, c1[0]),
        (t::FR_C1_B0, c1[1]),
        (t::FR_C1_A1, c1[2]),
        (t::FR_C1_B1, c1[3]),
        (t::FR_BTN, bl | (idle_high as u32) << 8 | ((ab == t::AB_QUIESCE) as u32) << 9 | {
            let w = BTN_SW.load(Relaxed);
            let f = INI_FLAGS.load(Relaxed);
            b7sw::fr_btn_sw(w & 0xFF, (w >> 8 & 0xFF) as u16, w >> 16 & 1 != 0)
                | b7ini::fr_ini(f & 1 != 0, f & 2 != 0, f & 4 != 0, f & 8 != 0, RST_GOTO_N.load(Relaxed))
        }),
        (t::FR_GPBR4, gpbr4),
    ]);
    ex[8..].copy_from_slice(&srv::trace_extra());
    flash::save(rec, &ex);
}

/// b6v3: the early record (`t::FW_UP`; `srv::up`, groups 1 / 4 / 5 on, the
/// audio group not yet). Diagnostic builds only; ms with interrupts off.
pub(crate) fn early_rec() {
    if !EARLY_REC {
        return;
    }
    let t0 = ms();
    flash_rec(t::FW_UP, t::ESC_NONE, 0, &prev::current(), gpbr_read(t::GPBR_STATE), None);
    info!("PF b4 early rec t={=u32} (FW_UP; ticks lost while it programs)", t0);
}
/// b6v3: the progress word (`t::P_PROG`).
pub(crate) fn prog(step: u32) {
    prev::with(|w| t::prev_prog(w, step, if AUDIO_EARLY { t::PGF_AUDIO_EARLY } else { 0 }));
}

/// Nothing on G1 (it never was, or it is released now): the lines back,
/// the SD lines too, GPBR4 = `mark` if given, the end line, then wait for
/// power-off with RTT readable.
fn end(why: u8, ab: u8, mark: Option<u32>) -> ! {
    HB_ON.store(false, Relaxed);
    ENDED.store(true, Relaxed);
    fpga_off();
    card::sd_off();
    if let Some(m) = mark {
        gpbr_write(t::GPBR_STATE, m);
    }
    prev::end(if why != t::ESC_NONE { t::END_ESC } else { t::END_STOP }, why, ab, TRIP_AB.load(Relaxed));
    let quiesce = why == t::ESC_NONE && (ab == t::AB_QUIESCE || ab == t::AB_AUTOQ);
    if why != t::ESC_NONE {
        led(t::LED_ESC, why as u32);
    } else if quiesce {
        led(t::LED_QUIESCE, 0);
    } else {
        led(t::LED_STOP, 0);
    }
    // A-3: the flash copy, at the end of a boot attempt. Not for the escapes
    // decided before the card (the marker, the button held: that is how the
    // page is read back after a power cycle -- it must not be overwritten).
    // b6v3: `B4RN` at boot (reset while a run was going: that run left no
    // record) writes the run's record kept in RAM with this boot's reset
    // cause, unless the page holds it already (a second reset).
    if why == t::ESC_MARK_RUN {
        let own = prev::current();
        let kept = prev::kept();
        let cut = t::prev_check(&kept).1 && kept[t::P_END] >> 24 == 0;
        let rec = if cut { kept } else { own };
        if !flash::holds(&rec) {
            flash_rec(t::FW_RSTRUN, why, ab, &rec, gpbr_read(t::GPBR_STATE), Some([own[t::P_RSTC], t::FR_RSTRUN_TAG, 0, 0]));
        }
    } else if !t::esc_readout(why) {
        let fw = match (why, ab) {
            (t::ESC_NONE, t::AB_QUIESCE) => t::FW_QUIESCE,
            (t::ESC_NONE, t::AB_AUTOQ) => t::FW_AUTOQ,
            (t::ESC_NONE, _) => t::FW_STOP,
            _ => t::FW_ESC,
        };
        flash_rec(fw, why, ab, &prev::current(), mark.unwrap_or(gpbr_read(t::GPBR_STATE)), None);
    }
    let st = pio(1).pdsr.read().bits();
    info!(
        "PF b4 end esc={=u8} ab={=u8} trip={=u8} tripped={=bool} ncfg_low={=bool} cd={=bool} ns={=bool} gpbr4=0x{=u32:08x} t={=u32}",
        why,
        ab,
        TRIP_AB.load(Relaxed),
        tripped(),
        NCONFIG_ARMED.load(Relaxed),
        st & CONF_DONE_BIT != 0,
        st & NSTATUS_BIT != 0,
        gpbr_read(t::GPBR_STATE),
        ms()
    );
    if why != t::ESC_NONE {
        error!("PF b4 escape: drove nothing on G1 (R14 released). Power off to retry.");
    } else if quiesce {
        info!(
            "PF b4 quiesce idle: R14 released, bus / FPGA / SD off, GPBR4 = B4FL (a reset escapes), record 0x20083F00 + flash 0x9FF00; connect the probe now (no reset needed)"
        );
    } else {
        error!("PF b4 stop: R14 released, bus and FPGA off, GPBR4 = B4FL (the next warm boot escapes). Power off.");
    }
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

// ---- the run ------------------------------------------------------------------------------------

/// The B4 firmware. Called first thing in its task; never returns.
/// `NETGD_BUILD_TAG` at build time (R211): a label that only shows in the
/// log, e.g. to make two otherwise equal images differ for the update test
/// (T4: `NETGD.OGF` from `b7v7` and from `b7v7b`). Empty by default.
const BUILD_TAG: &str = match option_env!("NETGD_BUILD_TAG") {
    Some(s) => s,
    None => "",
};

/// `WDT_MR` / `WDT_CR` (R211, Fable F1). `embassy_atsam3::init` writes
/// WDDIS once (`wdt::disable`); `WDT_MR` is write-once and that write can be
/// lost if it comes within three slow-clock periods of a `WDT_CR` restart
/// (the resident's hand-off waits `bootcore::boot::WDT_RESTART_TO_JUMP_US`
/// for that). Read back at boot; if the watchdog still runs, the SysTick
/// hook keeps it rewound, so b4 behaves exactly as with it off.
const WDT_CR: u32 = 0x400E_1250;
const WDT_MR: u32 = 0x400E_1254;
const WDT_MR_WDDIS: u32 = 1 << 15;
static WDT_ON: AtomicBool = AtomicBool::new(false);

pub async fn run() -> ! {
    lines_to_input();
    dwt::on();
    let state = gpbr_read(t::GPBR_STATE);
    let host = gpbr_read(t::GPBR_HOST);
    // b7v13: a recovery reset's boot (GPBR4 = `t::rec_mark`, a software
    // reset): not an escape; the folder it served is served again.
    let rec = t::rec_of(state, gpbr_read(RSTC_SR));
    if let Some((n, _)) = rec {
        REC_N.store(n, Relaxed);
    }
    // The last run's summary first (it survives a reset without power loss).
    prev::boot(state, host);
    flash::log_boot();
    let mut cfg = t::cfg(host, DEFAULT_DIR);
    cfg.t2 |= DEFAULT_T2;
    // R218: one banner (was `PF b4 v5`, `PF b4 b7 v13` and `PF b4 sdw build`).
    info!(
        "PF b4 v5 nop_def={=str} autoq_s={=u32} flash=0x{=u32:08x} tag={=str} rec_n={=u8} rec_max={=u8} sderr_n={=u32} stop_at={=u32} stop_all={=bool} sdw={=bool} diag={=bool} rd={=str}",
        nop_name(DEFAULT_NOP),
        AUTOQ_S,
        t::FLASH_REC_ADDR,
        BUILD_TAG,
        REC_N.load(Relaxed),
        t::REC_MAX,
        card::SDERR_N,
        STOP_AT,
        STOP_ALL,
        SDW,
        DIAG,
        srv::rd_name()
    );
    diag!(
        "PF b4 b7 v4 btn={=str} long_ms={=u32} open_env={=?} detect_env={=?} rst_goto={=bool} (window: build > GDEMU.INI > 500/250)",
        if BTN_SWITCH { "switch" } else { "quiesce" },
        b7sw::LONG_MS,
        SW_OPEN_ENV,
        SW_DETECT_ENV,
        RESET_GOTO
    );
    diag!(
        "PF b4 b7 v5 rd={=str} sd_hz={=u32} (rd: v6 = table CRC in the drain wait (b7v5 / b7v6 logged v5), v4 = b7v4's serial bit-wise CRC, v7 = SD read-ahead under the drain + CRC under the push, v7n = v7 without the DMA CRC; PF b4 rt / tp)",
        srv::rd_name(),
        card::SD_HZ
    );
    diag!(
        "PF b4 b6 v6 audio={=str} early_rec={=bool} (prog word 30; fault / trip / B4RN records; live reads: word 29 soft misses)",
        if AUDIO_EARLY { "early" } else { "late" },
        EARLY_REC
    );
    info!(
        "PF b4 cfg len={=u32} ck={=u32} crc=0x{=u32:08x} done={=u32} dir={=u16} def={=u16} host={=bool} t2={=bool} nop_abrt={=bool} gpbr4=0x{=u32:08x} gpbr5=0x{=u32:08x}",
        t::IMAGE.len as u32,
        t::IMAGE.cksum,
        t::IMAGE_CRC32,
        t::IMAGE.done_clk,
        cfg.dir,
        DEFAULT_DIR,
        cfg.host,
        cfg.t2,
        cfg.nop_abrt,
        state,
        host
    );
    let warm_cd = Pins.conf_done_high();
    if warm_cd {
        // Only a warm reset can leave the FPGA configured: R14 is an input
        // since the reset (released), so g1gate drives nothing either way.
        info!("PF b4 note: CONF_DONE high at boot (a warm reset); C-1 unconfigures it before the card");
    }
    let wdt_mr = unsafe { core::ptr::read_volatile(WDT_MR as *const u32) };
    WDT_ON.store(wdt_mr & WDT_MR_WDDIS == 0, Relaxed);
    diag!(
        "PF b4 wdt mr=0x{=u32:08x} wddis={=bool}{=str}",
        wdt_mr,
        wdt_mr & WDT_MR_WDDIS != 0,
        if wdt_mr & WDT_MR_WDDIS != 0 { "" } else { " (WDDIS lost: the tick keeps the watchdog rewound)" }
    );
    embassy_atsam3::systick::set_tick_hook(on_tick);
    led(t::LED_BOOT, 0);
    // (b) the button: low on every sample.
    let mut lows = 0;
    for k in 0..t::BTN_SAMPLES {
        if k != 0 {
            let t0 = ms();
            while ms().wrapping_sub(t0) < t::BTN_GAP_MS {}
        }
        lows += (pio(0).pdsr.read().bits() & BTN_BIT == 0) as u32;
    }
    // b5v6: on HW (b5-9) PA20 read low on all 5 samples in the first 40 ms
    // of a power-on with nobody pressing (a false esc=3 -> no drive, the
    // BIOS menu). A held button (the escape is held ~3 s) is still low at
    // BTN_RECHECK_MS: only then is it held. The normal boot is not delayed.
    let mut held = t::button_held(lows);
    let mut idle_lows = lows;
    let mut bl = lows;
    if held {
        while ms() < t::BTN_RECHECK_MS {}
        let mut lows2 = 0;
        for k in 0..t::BTN_SAMPLES {
            if k != 0 {
                let t0 = ms();
                while ms().wrapping_sub(t0) < t::BTN_GAP_MS {}
            }
            lows2 += (pio(0).pdsr.read().bits() & BTN_BIT == 0) as u32;
        }
        held = t::button_held(lows2);
        idle_lows = lows2;
        bl = t::btn_rec(lows, lows2);
        info!("PF b4 boot btn recheck lows={=u32} lows2={=u32} held={=bool}", lows, lows2, held);
    }
    // R211, behind the 6.0 resident: it reads the button first (with the
    // same 1 s recheck). A power-on it took as "button held" and that wrote
    // no new image (none on the card, or the same one) is the old escape (b)
    // even if the button is let go by now; one that wrote a new image is not
    // an escape, even if the button is still held, and its idle level is
    // taken as high. With no `BTN` in its report b4's own samples decide,
    // as before.
    #[allow(unused_mut)]
    let mut btn_still = false;
    #[cfg(feature = "resident")]
    if let Some(r) = crate::resident::boot_report() {
        info!(
            "PF b4 resident report=0x{=u32:08x} btn={=bool} req={=bool} wrote={=bool} result={=u8} held_b4={=bool}",
            r.word(),
            r.trigger.button,
            r.trigger.request,
            r.wrote,
            r.result,
            held
        );
        // F2: with BTN and WROTE the idle level is high, not what the
        // (maybe still held) button reads now (`psload::b4::after_resident`).
        (held, idle_lows) = t::after_resident(held, idle_lows, r.trigger.button, r.wrote);
        // T6 (HW 12-04): a button still held from the update is not a
        // press; the trackers wait for its release.
        btn_still = t::still_held(r.trigger.button, r.wrote);
    }
    BTN_LOWS.store(bl, Relaxed);
    let idle_high = t::Btn::new(idle_lows).idle_high;
    if btn_still {
        info!("PF b4 btn held from the update: wait for the release");
        unsafe { *core::ptr::addr_of_mut!(BTN) = t::Btn::new_held(idle_lows) };
        unsafe { *core::ptr::addr_of_mut!(PRESS) = b7sw::Press::new_held(idle_high) };
    } else {
        unsafe { *core::ptr::addr_of_mut!(BTN) = t::Btn::new(idle_lows) };
        unsafe { *core::ptr::addr_of_mut!(PRESS) = b7sw::Press::new(idle_high) };
    }
    let esc = t::escape_at_boot(state, held);
    info!(
        "PF b4 boot btn_lows={=u32} btn_idle={=str} pa20={=bool} esc={=u8}",
        lows,
        if t::Btn::new(lows).idle_high { "high (press = low)" } else { "low (press = high)" },
        pio(0).pdsr.read().bits() & BTN_BIT != 0,
        esc
    );
    if esc != t::ESC_NONE {
        // The marker stays as it was (power-off or the host clears it).
        end(esc, 0, None);
    }
    PAST_ESC.store(true, Relaxed);
    prog(t::PG_BOOT);

    // C-1: a warm boot (CONF_DONE high): nCONFIG low first (the stop paths'
    // direction, the only line driven before the card), 100 ms, then the
    // card. The pads before / after go to the log and the flash record.
    if warm_cd {
        let (a0, b0) = (pio(0).pdsr.read().bits(), pio(1).pdsr.read().bits());
        NCONFIG_ARMED.store(true, Relaxed);
        unsafe {
            pio(0).codr.write_with_zero(|w| w.bits(NCONFIG_BIT));
            pio(0).oer.write_with_zero(|w| w.bits(NCONFIG_BIT));
        }
        let t0 = ms();
        while ms().wrapping_sub(t0) < 100 {}
        let (a1, b1) = (pio(0).pdsr.read().bits(), pio(1).pdsr.read().bits());
        for (i, v) in [a0, b0, a1, b1].into_iter().enumerate() {
            C1[i].store(v, Relaxed);
        }
        diag!(
            "PF b4 c1 ncfg_low before: pa1={=bool} sd=0x{=u32:03x} cd={=bool} ns={=bool} after 100ms: pa1={=bool} sd=0x{=u32:03x} cd={=bool} ns={=bool} pioa=0x{=u32:08x}/0x{=u32:08x} piob=0x{=u32:08x}/0x{=u32:08x}",
            a0 & 2 != 0,
            a0 & SD_PADS_A,
            b0 & CONF_DONE_BIT != 0,
            b0 & NSTATUS_BIT != 0,
            a1 & 2 != 0,
            a1 & SD_PADS_A,
            b1 & CONF_DONE_BIT != 0,
            b1 & NSTATUS_BIT != 0,
            a0,
            a1,
            b0,
            b1
        );
    }

    // (a) the card, the image; b7v4: GDEMU.INI; the GDI.
    if let Err(why) = card::mount_card().await {
        end(why, 0, Some(t::MARK_STOP));
    }
    let mut bplan = ini_boot(host, cfg.dir);
    if let Some((n, d)) = rec {
        // The folder the stopped run served (a button / `52 82` switch
        // included); if it no longer mounts, the power-on folder.
        info!("PF b4 rec boot n={=u8} max={=u8} dir={=u16} (power-on folder {=u16})", n, t::REC_MAX, d, bplan.first);
        bplan = b7ini::Boot { first: d, fallback: if d != bplan.first { Some(bplan.first) } else { None }, src: bplan.src };
    }
    let mut tried = [0u16; 2];
    let mut ntry = 0usize;
    let mut why_first = 0u8;
    let mut why_last = t::ESC_GDI;
    let got = b7ini::boot_mount(&bplan, |n| {
        tried[ntry.min(1)] = n;
        ntry += 1;
        match card::mount_dir(n) {
            Ok(()) => true,
            Err(w) => {
                if ntry == 1 {
                    why_first = w;
                }
                why_last = w;
                false
            }
        }
    });
    match got {
        Some((d, fell)) => {
            if fell {
                info!(
                    "PF b4 ini boot dir={=u16} failed (gdi r={=u8} esc={=u8}) -> fallback dir={=u16}",
                    tried[0],
                    card::last_r(),
                    why_first,
                    d
                );
                INI_FLAGS.fetch_or(8, Relaxed);
            }
        }
        None => {
            // As before b7v4: the folder's escape (the last try's reason).
            end(why_last, 0, Some(t::MARK_STOP));
        }
    }
    prev::phase(t::PH_CARD, 0);
    prog(t::PG_CARD);
    if !bus::capture_boot() {
        for p in 0..3 {
            let (psr, osr, mdsr) = bus::boot_word(p);
            diag!("PF b4 boot port={=u8} psr=0x{=u32:08x} osr=0x{=u32:08x} mdsr=0x{=u32:08x}", p as u8, psr, osr, mdsr);
        }
        end(t::ESC_UP, t::AB_GUARD, Some(t::MARK_STOP));
    }

    // From here the FPGA and (later) G1 may be driven: the run marker first.
    gpbr_write(t::GPBR_STATE, t::MARK_RUN);
    DRIVE_OK.store(true, Relaxed);
    let t0 = ms();
    DEADLINE.store(ms().saturating_add(t::LOAD_LIMIT_MS), Relaxed);
    let prof = psload::b1::profile(t::PS_STAGE);
    let r = t::load_keep(&prof, &mut Pins, &mut cyclone::McuClock, t::IMAGE.len, t::IMAGE.done_clk, card::BitSource::new, || {
        DEADLINE.store(u32::MAX, Relaxed)
    });
    DEADLINE.store(u32::MAX, Relaxed);
    let ok = t::load_ok(&r) && !tripped();
    info!(
        "PF b4 ps r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} rest={=u32} rc={=u8} extra={=u32} xc={=u8} line={=u8} tripped={=bool} ms={=u32} ok={=bool}",
        r.a.code,
        r.a.clk,
        t::IMAGE.done_clk,
        r.done_ok,
        r.a.bytes,
        r.a.pad,
        r.rest,
        r.rest_code,
        r.extra,
        r.extra_code,
        r.line,
        r.a.tripped,
        ms().wrapping_sub(t0),
        ok
    );
    if let Some(g) = r.a.guard {
        info!("PF b4 ps guard {}", g);
    }
    if !ok {
        end(t::ESC_PS, 0, Some(t::MARK_STOP));
    }
    prev::phase(t::PH_PS, 0);
    prog(t::PG_PS);

    // (4) the bus, g1gate_p, the groups. 10 ms for the device's own init
    // after CONF_DONE (main.rs's slack; the 512 extra clocks went already).
    let t1 = ms();
    while ms().wrapping_sub(t1) < 10 {}
    let regs = if cfg.t2 { t::SMC_T2 } else { t::SMC_P };
    if !bus::setup(&regs) {
        end(t::ESC_UP, t::AB_TRIP, Some(t::MARK_STOP));
    }
    prog(t::PG_BUS);
    beat();
    HB_ON.store(true, Relaxed);
    match srv::up(&cfg) {
        Ok(()) => {}
        Err((false, ab)) => {
            info!("PF b4 up failed ab={=u8} (no group was on)", ab);
            end(t::ESC_UP, ab, Some(t::MARK_STOP));
        }
        Err((true, ab)) => stop(ab),
    }
    prev::set(t::P_T_UP, ms());
    prev::phase(t::PH_UP, 0);
    let ab = srv::run();
    stop(ab)
}

/// b7v4: GDEMU.INI (read once, after NETGD.BIT): logged key by key, the
/// window's lengths and the reset's folder handed to the service, the
/// power-on folder plan returned (`psload::b7ini`). No file: b7v3's
/// behaviour exactly (the build's folder, 500 / 250 or the build's
/// lengths, no reset switch).
fn ini_boot(host_word: u32, build_dir: u16) -> b7ini::Boot {
    let t0 = ms();
    let r = card::read_ini();
    let inn = match &r {
        Some(f) => {
            let (i, d) = (&f.ini, &f.diag);
            diag!(
                "PF b4 ini found=true size={=u32} read={=u32} cut={=bool} rd_err={=bool} keys={=u8} bad={=u8} clamped={=u8} unknown={=u8} nonascii={=u8} noeq={=u8} long={=u8} cut_tail={=bool} ms={=u32}",
                f.size,
                d.bytes,
                f.cut,
                f.rd_err,
                d.keys,
                d.bad,
                d.clamped,
                i.unknown,
                d.non_ascii,
                d.no_eq,
                d.long,
                d.cut_tail,
                ms().wrapping_sub(t0)
            );
            diag!(
                "PF b4 ini keys open_time={=u16} set={=bool} detect_time={=u16} set={=bool} reset_goto={=u16} image_tests={=bool} high_speed={=bool} read_limit={=i16} (image_tests / high_speed / read_limit: not used by B4)",
                i.open_time,
                i.open_time_set,
                i.detect_time,
                i.detect_time_set,
                i.reset_goto,
                i.image_tests,
                i.high_speed,
                i.read_limit
            );
            if d.bad != 0 || d.clamped != 0 || f.cut || f.rd_err {
                info!(
                    "PF b4 ini note: {=u8} value(s) not a number ignored, {=u8} moved into range (times 150..5000 ms, reset_goto 0..9999), cut={=bool} rd_err={=bool}",
                    d.bad,
                    d.clamped,
                    f.cut,
                    f.rd_err
                );
            }
            b7ini::ini_in(true, i.open_time_set, i.open_time, i.detect_time_set, i.detect_time, i.reset_goto)
        }
        None => {
            info!("PF b4 ini found=false (GDEMU.INI absent: b7v3 behaviour) ms={=u32}", ms().wrapping_sub(t0));
            b7ini::NO_INI
        }
    };
    let ((o, os), (d, ds)) = b7ini::window(SW_OPEN_ENV, SW_DETECT_ENV, &inn);
    let hd = b7ini::host_dir(host_word);
    let plan = b7ini::boot(hd, inn.reset_goto, build_dir);
    let goto = b7ini::reset_target(RESET_GOTO, inn.reset_goto, plan.src);
    if inn.reset_goto != 0 && b7ini::goto_dir(inn.reset_goto).is_none() {
        info!("PF b4 ini note: reset_goto={=u16} is not a folder B4 serves (01..9999): ignored", inn.reset_goto);
    }
    let src_name = |s: b7ini::Src| match s {
        b7ini::Src::Stock => "stock",
        b7ini::Src::Ini => "ini",
        b7ini::Src::Build => "build",
    };
    info!(
        "PF b4 ini eff open_ms={=u32} ({=str}) detect_ms={=u32} ({=str}) boot={=u16} src={=str} fallback={=?} rst_goto={=?} build_dir={=u16} gpbr5_dir={=?}",
        o,
        src_name(os),
        d,
        src_name(ds),
        plan.first,
        match plan.src {
            b7ini::BootSrc::Build => "build",
            b7ini::BootSrc::Ini => "ini",
            b7ini::BootSrc::Host => "gpbr5",
        },
        plan.fallback,
        goto,
        build_dir,
        hd
    );
    srv::ini_set(o, d, goto);
    INI_FLAGS.store(
        inn.found as u32 | (goto.is_some() as u32) << 1 | ((plan.src == b7ini::BootSrc::Ini) as u32) << 2,
        Relaxed,
    );
    plan
}

/// R212: APPLY of the BBA update. The run ends the way a stop does (R14
/// first, then the bus and the FPGA, `fpga_off`; the SD lines), but with
/// GPBR4 = `B4SP`, which the next boot does not take for an escape; then
/// R211's request to the resident (GPBR0 + reset), which installs the
/// card's `NETGD.OGF` and starts it. The caller checked rule X6 (it is
/// `b8ogf::apply_verdict`'s), so the request does not return; if it did,
/// the run ends as a stop.
#[cfg(feature = "resident")]
pub(crate) fn ogfw_apply_reset() -> ! {
    HB_ON.store(false, Relaxed);
    fpga_off();
    card::sd_off();
    gpbr_write(t::GPBR_STATE, t::MARK_STOP);
    error!("PF b4 ogfw apply: R14 released, bus / FPGA / SD off, GPBR4 = B4SP; asking the resident to install NETGD.OGF (reset)");
    let _ = crate::resident::request_recovery();
    end(t::ESC_NONE, t::AB_GUARD, Some(t::MARK_STOP))
}

/// A driving run stops: R14 first (`fpga_off`), the fault marker, the
/// counters, the end line.
fn stop(ab: u8) -> ! {
    HB_ON.store(false, Relaxed);
    let (mode, dphase) = (bus::mode(), srv::in_dphase());
    fpga_off();
    // b7v13 (B7 §2.8): a class "recover" stop under the cap resets the MCU
    // and serves again (does not return).
    rec_try(ab, false);
    gpbr_write(t::GPBR_STATE, t::MARK_FAULT);
    prev::end(t::END_STOP, 0, ab, TRIP_AB.load(Relaxed));
    error!("PF b4 stop ab={=u8} trip={=u8} mode={=u8} dphase={=bool} t={=u32}", ab, TRIP_AB.load(Relaxed), mode, dphase, ms());
    srv::log_sum();
    end(t::ESC_NONE, ab, Some(t::MARK_FAULT))
}

/// b7v13 (B7 §2.8): the recovery reset, if `psload::b7rob::rec_next` allows
/// it (class "recover", under `t::REC_MAX` this power-on, a folder, no
/// resident request in GPBR0); else returns and the caller stops as before.
/// R14, the bus and the FPGA are already off (`fpga_off`). The record (RAM
/// and flash, `FW_REC`), the SD lines off, GPBR4 = the recovery word, then
/// RSTC PROCRST | PERRST: the resident (GPBR0 untouched: no request) starts
/// the application, which boots as from power-on into the same folder.
/// `tick`: from the SysTick hook (a trip whose main code never got to its
/// end; the flash record is written there already).
fn rec_try(ab: u8, tick: bool) {
    let trip = TRIP_AB.load(Relaxed);
    let n = REC_N.load(Relaxed);
    let dir = card::cur_dir();
    let Some(mark) = psload::b7rob::rec_next(ab, trip, n, dir, gpbr_read(GPBR0)) else {
        return;
    };
    ENDED.store(true, Relaxed);
    prev::with(|w| t::prev_end_rec(w, ab, trip));
    if !tick {
        error!(
            "PF b4 rec reset ab={=u8} trip={=u8} n={=u8} max={=u8} dir={=u16} t={=u32}: R14 / bus / FPGA released; MCU reset, serving again",
            ab,
            trip,
            n + 1,
            t::REC_MAX,
            dir,
            ms()
        );
        srv::log_sum();
        flash_rec(t::FW_REC, t::ESC_NONE, ab, &prev::current(), mark, None);
    }
    card::sd_off();
    cortex_m::interrupt::disable();
    gpbr_write(t::GPBR_STATE, mark);
    unsafe { core::ptr::write_volatile(RSTC_CR as *mut u32, RSTC_PROC_PERI_RESET) };
    loop {
        cortex_m::asm::wfi();
    }
}
