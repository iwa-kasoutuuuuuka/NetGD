//! Registers the resident touches, by raw address (SAM3U datasheet
//! Atmel-6430G; the same addresses as `atsam3u4e-pac`). Nothing here enables
//! an interrupt. The values the clocks are left in are `bootcore::part`'s, so
//! the application's "already configured" test (`embassy-atsam3`, feature
//! `resident`) recognises them (contract 2-2).

use bootcore::part::{FWS_RUN, MOSC_XTST, PLLA_COUNT, PLLA_DIV, PLLA_MUL};
use core::ptr::{read_volatile, write_volatile};

#[inline(always)]
pub fn rd(a: u32) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
#[inline(always)]
pub fn wr(a: u32, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

// ---- PMC
const PMC_PCER0: u32 = 0x400E_0410;
const PMC_PCDR0: u32 = 0x400E_0414;
const PMC_PCSR0: u32 = 0x400E_0418;
const CKGR_MOR: u32 = 0x400E_0420;
const CKGR_PLLAR: u32 = 0x400E_0428;
const PMC_MCKR: u32 = 0x400E_0430;
const PMC_SR: u32 = 0x400E_0468;
const SR_MOSCXTS: u32 = 1 << 0;
const SR_LOCKA: u32 = 1 << 1;
const SR_MCKRDY: u32 = 1 << 3;
const SR_MOSCSELS: u32 = 1 << 16;
const MOR_KEY: u32 = 0x37 << 16;
const MOR_MOSCXTEN: u32 = 1 << 0;
const MOR_MOSCSEL: u32 = 1 << 24;

pub const PID_PIOA: u32 = 10;
pub const PID_PIOB: u32 = 11;
pub const PID_HSMCI: u32 = 17;

// ---- EEFC0, chip id, system controller
pub const EEFC0_FMR: u32 = 0x400E_0800;
const CHIPID_CIDR: u32 = 0x400E_0740;
const WDT_CR: u32 = 0x400E_1250;
const GPBR0: u32 = 0x400E_1290;

// ---- PIO
pub const PIOA: u32 = 0x400E_0C00;
pub const PIOB: u32 = 0x400E_0E00;
pub const PIO_PER: u32 = 0x00;
pub const PIO_PDR: u32 = 0x04;
pub const PIO_OER: u32 = 0x10;
pub const PIO_ODR: u32 = 0x14;
pub const PIO_SODR: u32 = 0x30;
pub const PIO_CODR: u32 = 0x34;
pub const PIO_ODSR: u32 = 0x38;
pub const PIO_PDSR: u32 = 0x3C;
pub const PIO_PUER: u32 = 0x64;
pub const PIO_ABSR: u32 = 0x70;

/// The front button, PA20: low = pressed (b4, `psload::b4`).
const BTN: u32 = 1 << 20;
/// The LED, PB18: low = lit (b4v4, A-8).
const LED: u32 = 1 << 18;

// ---- SysTick (polled; its interrupt is never enabled)
const SYST_CSR: u32 = 0xE000_E010;
const SYST_RVR: u32 = 0xE000_E014;
const SYST_CVR: u32 = 0xE000_E018;
pub const SCB_VTOR: u32 = 0xE000_ED08;

/// MCK after [`clocks`].
pub const MCK_HZ: u32 = bootcore::part::MCK_HZ;
const TICKS_PER_US: u32 = MCK_HZ / 1_000_000;

/// `EEFC_FMR`: FWS, FRDY interrupt off.
#[inline(always)]
pub fn set_fws(fws: u8) {
    wr(EEFC0_FMR, (fws as u32) << 8);
}

/// 12 MHz crystal -> PLLA x8 /1 = 96 MHz -> MCK, prescaler 1. The same
/// sequence and values as `embassy-atsam3::clocks` (HW-proven there). FWS = 4
/// first: the reset value 0 is too few at 96 MHz.
///
/// Entry state (contract H11, R211 Sonnet S1): after a power-on the PMC is
/// at its reset values (MCK = 4 MHz RC). After a reset that does not reset
/// the PMC -- `probe-rs reset` (SYSRESETREQ), the watchdog, b4's request
/// (`RSTC_CR` PROCRST | PERRST) -- MCK may still run from PLLA at 96 MHz.
/// PLLA must not be rewritten while it clocks MCK, so MCK goes to the main
/// clock first (as `embassy-atsam3/src/clocks.rs` does for the `resident`
/// case), then everything is set up as after a power-on.
pub fn clocks() {
    set_fws(FWS_RUN);
    if rd(PMC_MCKR) & 0x3 == 2 {
        wr(PMC_MCKR, (rd(PMC_MCKR) & !0x3) | 1);
        while rd(PMC_SR) & SR_MCKRDY == 0 {}
    }
    // crystal on, RC still on (MCK runs from it)
    let mor = rd(CKGR_MOR) & !(0xFF << 16) & !(0xFF << 8);
    wr(CKGR_MOR, mor | MOR_KEY | (MOSC_XTST as u32) << 8 | MOR_MOSCXTEN);
    while rd(PMC_SR) & SR_MOSCXTS == 0 {}
    // main clock = crystal (and the RC off, as the application leaves it)
    wr(CKGR_MOR, MOR_KEY | (MOSC_XTST as u32) << 8 | MOR_MOSCXTEN | MOR_MOSCSEL);
    while rd(PMC_SR) & SR_MOSCSELS == 0 {}
    // PLLA: bit 29 must be 1, MULA = mul - 1, PLLACOUNT, DIVA
    wr(CKGR_PLLAR, 1 << 29 | (PLLA_MUL - 1) << 16 | (PLLA_COUNT as u32) << 8 | PLLA_DIV);
    while rd(PMC_SR) & SR_LOCKA == 0 {}
    // prescaler 1, then source PLLA
    let m = rd(PMC_MCKR) & !(0x7 << 4);
    wr(PMC_MCKR, m);
    while rd(PMC_SR) & SR_MCKRDY == 0 {}
    wr(PMC_MCKR, (m & !0x3) | 2);
    while rd(PMC_SR) & SR_MCKRDY == 0 {}
}

pub fn periph_on(pid: u32) {
    wr(PMC_PCER0, 1 << pid);
    let mut n = 0u32;
    while rd(PMC_PCSR0) & (1 << pid) == 0 && n < 100_000 {
        n += 1;
    }
}

pub fn periph_off(pid: u32) {
    wr(PMC_PCDR0, 1 << pid);
}

pub fn cidr() -> u32 {
    rd(CHIPID_CIDR)
}

pub fn gpbr(n: u32) -> u32 {
    rd(GPBR0 + 4 * n)
}

pub fn set_gpbr(n: u32, v: u32) {
    wr(GPBR0 + 4 * n, v);
}

/// Restart the watchdog counter. `WDT_MR` is never written (contract W1).
#[inline(always)]
pub fn wdt_rewind() {
    wr(WDT_CR, 0xA500_0001);
}

// ---- time

pub fn systick_start() {
    wr(SYST_RVR, 0x00FF_FFFF);
    wr(SYST_CVR, 0);
    wr(SYST_CSR, 0b101); // processor clock, enabled, no interrupt
}

/// Back to the reset values (contract: SysTick as after reset).
pub fn systick_stop() {
    wr(SYST_CSR, 0);
    wr(SYST_RVR, 0);
    wr(SYST_CVR, 0);
}

#[inline(always)]
pub fn ticks() -> u32 {
    rd(SYST_CVR)
}

/// Microseconds since `t0` (a [`ticks`] value), for gaps below 174 ms.
pub fn us_since(t0: u32) -> u32 {
    (t0.wrapping_sub(ticks()) & 0x00FF_FFFF) / TICKS_PER_US
}

pub fn delay_us(us: u32) {
    let mut left = us;
    while left > 0 {
        let step = if left > 100_000 { 100_000 } else { left };
        let t0 = ticks();
        while us_since(t0) < step {}
        left -= step;
    }
}

/// Milliseconds, rewinding the watchdog every 100 ms.
pub fn delay_ms(ms: u32) {
    let mut left = ms;
    while left > 0 {
        let step = if left > 100 { 100 } else { left };
        wdt_rewind();
        delay_us(step * 1000);
        left -= step;
    }
}

// ---- button and LED

/// PA20 reads high (not pressed). The pull-up is on from reset.
pub fn button_up() -> bool {
    rd(PIOA + PIO_PDSR) & BTN != 0
}

/// Owner decision R211 / b4's rule (`psload::b4::BTN_*`): the button counts
/// as held only if it still reads low at about 1 s after power-on, on all of
/// 5 samples 10 ms apart. PA20 reads low for some 40 ms after power-on with
/// nobody pressing (HW b5-9): a first sample that reads high (the normal
/// boot) costs nothing; one that reads low costs the 1 s wait.
pub fn button_held() -> bool {
    if button_up() {
        return false;
    }
    delay_ms(1000);
    let mut lows = 0;
    for k in 0..5 {
        if k != 0 {
            delay_ms(10);
        }
        if !button_up() {
            lows += 1;
        }
    }
    lows == 5
}

pub fn led_init() {
    wr(PIOB + PIO_SODR, LED); // off first
    wr(PIOB + PIO_PER, LED);
    wr(PIOB + PIO_OER, LED);
}

pub fn led(on: bool) {
    wr(PIOB + if on { PIO_CODR } else { PIO_SODR }, LED);
}

pub fn led_toggle() {
    let lit = rd(PIOB + PIO_ODSR) & LED == 0;
    led(!lit);
}

/// The LED back to a plain input (reset state, contract P4).
pub fn led_release() {
    wr(PIOB + PIO_SODR, LED);
    wr(PIOB + PIO_ODR, LED);
}

/// One showing of a result code (`fw-bootloader.md` 2-3, R211): a long
/// on (1 s) that says "the resident", then `n` short blinks, then 1 s dark.
/// About 3 to 6 s; rewinds the watchdog throughout.
pub fn show_code(n: u8) {
    led(true);
    delay_ms(1000);
    led(false);
    delay_ms(500);
    for _ in 0..n {
        led(true);
        delay_ms(200);
        led(false);
        delay_ms(300);
    }
    delay_ms(1000);
}
