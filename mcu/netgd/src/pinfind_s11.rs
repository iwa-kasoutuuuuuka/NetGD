//! `ps-sweep11`: the tests on the EP2C5F256 scan core (`psload::sweep11`,
//! plan `docs/research/ag16k-ps-plan-sweep11.md`), run inside the hold
//! (CONF_DONE .. nCONFIG low) by `sweep3::full11`.
//!
//! The bus is bit-banged: A1..A8 (PB8, PC0..PC6), NCS3 (PC17) and NRD
//! (PB19) are open-drain outputs with the latch at 0 and the MCU pull-up
//! on: a 0 is `OER` (pulled low), a 1 is `ODR` (released, high by the
//! pull-ups). They are never driven high. D0..D15 are never outputs (not
//! even a latch write): every read samples PIOB PDSR while NCS3 and NRD are
//! both low, when the core drives them.
//!
//! T1's test lines are the same kind of open-drain low, one at a time.
//!
//! Only lines that were plain PIO inputs at boot (PSR 1, OSR 0, MDSR 0) are
//! touched; if any line of `DRIVE_MASK` was not, nothing runs (`AB_BOOT`).
//! [`release_all`] (from `fpga_off`: deadline hook, hold cap, panic,
//! HardFault, halt, and at the end of the tests) puts every one back to
//! its boot state, output off first. Every bus cycle runs with interrupts
//! masked (~16 us) and starts only if nothing has tripped, so the tick
//! hook's release is never undone half-way.
//!
//! Results stay in RAM and are logged after nCONFIG is low
//! ([`log_results`]).

// `ps-sweep12` uses the bus, the line handling and PCK0 from here, not
// sweep 11's tests.
// `ps-run4` the same, plus the wrapper lines (PA26 / PA28 / PA30) through
// [`line_low`] / [`line_release`] and R14 (PA28) released first in
// [`release_all`].
#![cfg_attr(any(feature = "ps-sweep12", feature = "ps-run4"), allow(dead_code))]

use super::{pio, tb, RegPins, TICKS, TRIPPED};
use cortex_m::peripheral::DWT;
use embassy_atsam3::pac;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use defmt::info;
use embassy_time::Instant;
use psload::sweep11 as t;
use psload::sweep8::{LinePins, L_CONF_DONE, L_NSTATUS};

const MHZ: u32 = bootcore::part::MCK_HZ / 1_000_000;
const _: () = assert!(MHZ == 96, "the cycle constants below assume a 96 MHz MCK");
pub(super) const fn cyc(ns: u32) -> u32 {
    (ns as u64 * MHZ as u64 / 1_000) as u32
}
const C_ADDR: u32 = cyc(t::T_ADDR_NS);
const C_CS: u32 = cyc(t::T_CS_NS);
const C_RD: u32 = cyc(t::T_RD_NS);
const C_SAMPLE: u32 = cyc(t::T_SAMPLE_NS);
const C_RDH: u32 = cyc(t::T_RDH_NS);
const C_IDLE: u32 = cyc(t::T_IDLE_NS);
const C_T1_LOW: u32 = cyc(t::T1_LOW_NS);
const C_T1_REL: u32 = cyc(t::T1_REL_NS);
const C_T2A_LOW: u32 = cyc(t::T2A_LOW_NS);
const C_T2A_HIGH: u32 = cyc(t::T2A_HIGH_NS);
pub(super) const C_T3_OFF: u32 = cyc(t::T3_OFF_NS);
const PA21_BIT: u32 = 1 << (t::PA21_PIN % 32);
const _: () = assert!(t::PA21_PIN / 32 == 0);
const _: () = assert!(bootcore::part::MCK_HZ / 2 == t::PCK0_HZ, "PCK0 = MCK / 2 must be the core's 48 MHz");

const NCS_BIT: u32 = 1 << (t::NCS_PIN % 32);
const NRD_BIT: u32 = 1 << (t::NRD_PIN % 32);
const _: () = assert!(t::NCS_PIN / 32 == 2 && t::NRD_PIN / 32 == 1);
/// The address lines only.
const ADDR_MASK: [u32; 3] = t::addr_low_mask(0x00);

// Never a data line, never a PS line (psload checks the tables; this
// checks the masks used here).
const _: () = {
    let mut p = 0;
    while p < 3 {
        assert!(t::DRIVE_MASK[p] & t::DATA_MASK[p] == 0);
        assert!(ADDR_MASK[p] & !t::BUS_MASK[p] == 0);
        p += 1;
    }
    assert!(t::DRIVE_MASK[0] & (super::NCONFIG_BIT | super::DATA0_BIT | super::DCLK_BIT) == 0);
    assert!(t::DRIVE_MASK[1] & (super::NSTATUS_BIT | super::CONF_DONE_BIT) == 0);
};

const Z: AtomicU32 = AtomicU32::new(0);
static BOOT_PSR: [AtomicU32; 3] = [Z; 3];
static BOOT_OSR: [AtomicU32; 3] = [Z; 3];
static BOOT_MDSR: [AtomicU32; 3] = [Z; 3];
static BOOT_PUSR: [AtomicU32; 3] = [Z; 3];
static BOOT_ODSR: [AtomicU32; 3] = [Z; 3];
/// `DRIVE_MASK` lines that were plain PIO inputs at boot: the only ones
/// ever touched. 0 until [`capture_boot`].
static TOUCH: [AtomicU32; 3] = [Z; 3];
/// Some bus / test line may be away from its boot state.
static LIVE: AtomicBool = AtomicBool::new(false);
/// PIOA ABSR bit 21 at boot; PCK0 may be on (PA21 on peripheral B).
static BOOT_ABSR21: AtomicU32 = AtomicU32::new(0);
static PCK_ON: AtomicBool = AtomicBool::new(false);

/// `ps-run6`: D0..D15 (all PIOB) become open-drain outputs for the MCU ->
/// FPGA write cycle (latch 0, MCU pull-up; a 0 bit is pulled low, a 1 bit
/// released, never driven high). Their boot state, kept apart from
/// `DRIVE_MASK` (sweep 11's tables say "never an output"), and the lines
/// that were plain PIO inputs at boot (0 until [`capture_boot`]).
#[cfg(feature = "ps-run6")]
mod dl {
    use core::sync::atomic::AtomicU32;
    pub static PSR: AtomicU32 = AtomicU32::new(0);
    pub static OSR: AtomicU32 = AtomicU32::new(0);
    pub static MDSR: AtomicU32 = AtomicU32::new(0);
    pub static PUSR: AtomicU32 = AtomicU32::new(0);
    pub static ODSR: AtomicU32 = AtomicU32::new(0);
    pub static TOUCH: AtomicU32 = AtomicU32::new(0);
}
#[cfg(feature = "ps-run6")]
const DM: u32 = t::DATA_MASK[1];
#[cfg(feature = "ps-run6")]
const _: () = assert!(t::DATA_MASK[0] == 0 && t::DATA_MASK[2] == 0 && DM & t::DRIVE_MASK[1] == 0);

fn pmc() -> &'static pac::pmc::RegisterBlock {
    unsafe { &*pac::PMC::PTR }
}

/// The drive lines' boot state (prepare_pins has run). At the start of the
/// run, before anything is read or driven.
pub fn capture_boot() {
    for port in 0..3 {
        let p = pio(port);
        let m = t::DRIVE_MASK[port];
        let psr = p.psr.read().bits() & m;
        let osr = p.osr.read().bits() & m;
        let mdsr = p.mdsr.read().bits() & m;
        BOOT_PSR[port].store(psr, Relaxed);
        BOOT_OSR[port].store(osr, Relaxed);
        BOOT_MDSR[port].store(mdsr, Relaxed);
        BOOT_PUSR[port].store(p.pusr.read().bits() & m, Relaxed);
        BOOT_ODSR[port].store(p.odsr.read().bits() & m, Relaxed);
        TOUCH[port].store(psr & !osr & !mdsr & m, Relaxed);
    }
    BOOT_ABSR21.store(pio(0).absr.read().bits() & PA21_BIT, Relaxed);
    #[cfg(feature = "ps-run6")]
    {
        let p = pio(1);
        let psr = p.psr.read().bits() & DM;
        let osr = p.osr.read().bits() & DM;
        let mdsr = p.mdsr.read().bits() & DM;
        dl::PSR.store(psr, Relaxed);
        dl::OSR.store(osr, Relaxed);
        dl::MDSR.store(mdsr, Relaxed);
        dl::PUSR.store(p.pusr.read().bits() & DM, Relaxed);
        dl::ODSR.store(p.odsr.read().bits() & DM, Relaxed);
        dl::TOUCH.store(psr & !osr & !mdsr & DM, Relaxed);
    }
}

pub(super) fn all_touchable() -> bool {
    #[cfg(feature = "ps-run6")]
    if dl::TOUCH.load(Relaxed) != DM {
        return false;
    }
    (0..3).all(|p| TOUCH[p].load(Relaxed) == t::DRIVE_MASK[p])
}

/// Every touched line back to its boot state: output off first, then the
/// latch, multi-drive and pull-up as captured. Any context, idempotent.
#[inline(always)]
pub fn release_all() {
    // `ps-run4`: R14 (PA28, g1gate's master enable) released before
    // anything else, so every G1 output is off (combinationally in the
    // FPGA) before any other line moves or nCONFIG falls.
    #[cfg(feature = "ps-run4")]
    master_release(); pp_off();
    // `ps-run6h`: the DMAC stopped and the SMC pins back to PIO before
    // anything else moves.
    #[cfg(feature = "ps-run6h")]
    super::b3::smc_kill();
    // `ps-run6`: the D lines released and back to their boot state (a
    // write cycle cut here leaves NWE / NCS3 to the loop below).
    #[cfg(feature = "ps-run6")]
    {
        let m = dl::TOUCH.load(Relaxed);
        if m != 0 {
            let p = pio(1);
            let odsr = dl::ODSR.load(Relaxed);
            let mdsr = dl::MDSR.load(Relaxed);
            let pusr = dl::PUSR.load(Relaxed);
            unsafe {
                p.odr.write_with_zero(|w| w.bits(m));
                p.per.write_with_zero(|w| w.bits(m));
                p.sodr.write_with_zero(|w| w.bits(odsr & m));
                p.codr.write_with_zero(|w| w.bits(!odsr & m));
                p.mder.write_with_zero(|w| w.bits(mdsr & m));
                p.mddr.write_with_zero(|w| w.bits(!mdsr & m));
                p.pudr.write_with_zero(|w| w.bits(pusr & m));
                p.puer.write_with_zero(|w| w.bits(!pusr & m));
            }
        }
    }
    for port in 0..3 {
        let m = TOUCH[port].load(Relaxed);
        if m == 0 {
            continue;
        }
        let p = pio(port);
        let odsr = BOOT_ODSR[port].load(Relaxed);
        let mdsr = BOOT_MDSR[port].load(Relaxed);
        let pusr = BOOT_PUSR[port].load(Relaxed);
        unsafe {
            p.odr.write_with_zero(|w| w.bits(m));
            p.per.write_with_zero(|w| w.bits(m));
            p.sodr.write_with_zero(|w| w.bits(odsr & m));
            p.codr.write_with_zero(|w| w.bits(!odsr & m));
            p.mder.write_with_zero(|w| w.bits(mdsr & m));
            p.mddr.write_with_zero(|w| w.bits(!mdsr & m));
            // PUSR: 1 = pull-up disabled.
            p.pudr.write_with_zero(|w| w.bits(pusr & m));
            p.puer.write_with_zero(|w| w.bits(!pusr & m));
        }
    }
    // PA21 is a PIO line again (PER above): PCK0 off, ABSR as at boot.
    if PCK_ON.swap(false, Relaxed) {
        unsafe {
            pmc().pmc_scdr.write_with_zero(|w| w.pck0().set_bit());
            let a = pio(0).absr.read().bits();
            pio(0).absr.write_with_zero(|w| w.bits(a & !PA21_BIT | BOOT_ABSR21.load(Relaxed)));
        }
    }
    LIVE.store(false, Relaxed);
}

/// `ps-run4`: PA28 (R14, master enable) released (output off; high by the
/// MCU and FPGA pull-ups). Any context, idempotent; first in
/// [`release_all`].
#[cfg(feature = "ps-run4")]
#[inline(always)]
pub fn master_release() {
    const M: u32 = 1 << (psload::run4::MASTER_PIN % 32);
    const _: () = assert!(psload::run4::MASTER_PIN / 32 == 0);
    unsafe { pio(0).odr.write_with_zero(|w| w.bits(M)) }
}

/// One `DRIVE_MASK` test line low (open drain, latch 0; [`setup_lines`]
/// has run). False (nothing moved) if something had tripped or the line
/// is not one of [`TOUCH`].
#[cfg(feature = "ps-run4")]
pub(super) fn line_low(pin: u8) -> bool {
    // `ps-run6`: PA22 (MCU_IRQn) is driven by the FPGA in core mode.
    #[cfg(feature = "ps-run6")]
    if pin == psload::run6::IRQ_PIN {
        return false;
    }
    let (port, bit) = ((pin / 32) as usize, 1u32 << (pin % 32));
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) || TOUCH[port].load(Relaxed) & bit == 0 || t::TEST_MASK[port] & bit == 0 {
            return false;
        }
        low(port, bit);
        true
    })
}

/// That line released (high by the pull-ups).
#[cfg(feature = "ps-run4")]
pub(super) fn line_release(pin: u8) {
    release((pin / 32) as usize, 1u32 << (pin % 32));
}

/// Every drive line as at boot (the end line).
pub fn all_restored() -> bool {
    (0..3).all(|port| {
        let p = pio(port);
        let m = t::DRIVE_MASK[port];
        p.psr.read().bits() & m == BOOT_PSR[port].load(Relaxed)
            && p.osr.read().bits() & m == BOOT_OSR[port].load(Relaxed)
            && p.mdsr.read().bits() & m == BOOT_MDSR[port].load(Relaxed)
            && p.pusr.read().bits() & m == BOOT_PUSR[port].load(Relaxed)
            && p.odsr.read().bits() & m == BOOT_ODSR[port].load(Relaxed)
    }) && pio(0).absr.read().bits() & PA21_BIT == BOOT_ABSR21.load(Relaxed)
        && !PCK_ON.load(Relaxed)
        && data_restored()
}

#[cfg(not(feature = "ps-run6"))]
#[inline(always)]
fn data_restored() -> bool {
    true
}
/// `ps-run6`: the D lines as at boot.
#[cfg(feature = "ps-run6")]
fn data_restored() -> bool {
    let p = pio(1);
    p.psr.read().bits() & DM == dl::PSR.load(Relaxed)
        && p.osr.read().bits() & DM == dl::OSR.load(Relaxed)
        && p.mdsr.read().bits() & DM == dl::MDSR.load(Relaxed)
        && p.pusr.read().bits() & DM == dl::PUSR.load(Relaxed)
        && p.odsr.read().bits() & DM == dl::ODSR.load(Relaxed)
}

/// Every drive line: latch 0, open drain, pull-up on, output off (still an
/// input, high by the pull-ups). Nothing moves.
pub(super) fn setup_lines() {
    for port in 0..3 {
        let m = TOUCH[port].load(Relaxed);
        let p = pio(port);
        unsafe {
            p.odr.write_with_zero(|w| w.bits(m));
            p.codr.write_with_zero(|w| w.bits(m));
            p.mder.write_with_zero(|w| w.bits(m));
            p.puer.write_with_zero(|w| w.bits(m));
        }
    }
    // `ps-run6`: the D lines the same way (inputs until a write cycle).
    #[cfg(feature = "ps-run6")]
    unsafe {
        let m = dl::TOUCH.load(Relaxed);
        let p = pio(1);
        p.odr.write_with_zero(|w| w.bits(m));
        p.codr.write_with_zero(|w| w.bits(m));
        p.mder.write_with_zero(|w| w.bits(m));
        p.puer.write_with_zero(|w| w.bits(m));
    }
    LIVE.store(true, Relaxed);
}

#[inline(always)]
fn low(port: usize, m: u32) {
    // Only latch-0, open-drain lines of TOUCH.
    let m = m & TOUCH[port].load(Relaxed);
    pp_low(port, m); unsafe { pio(port).oer.write_with_zero(|w| w.bits(m)) }
}
#[inline(always)]
fn release(port: usize, m: u32) {
    let m = pp_high(port, m); unsafe { pio(port).odr.write_with_zero(|w| w.bits(m)) }
}

/// Neither tripped nor unconfigured.
pub(super) fn state_ok() -> bool {
    !TRIPPED.load(Relaxed) && RegPins.lines() == L_NSTATUS | L_CONF_DONE
}

/// One bus read of `addr`: (data word, the two samples agreed). `None`
/// if something had tripped (nothing driven).
#[inline(never)]
pub(super) fn read(addr: u8) -> Option<(u16, bool)> {
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) {
            return None;
        }
        let am = t::addr_low_mask(addr);
        for port in 0..3 {
            release(port, ADDR_MASK[port] & !am[port]);
            low(port, am[port]);
        }
        cortex_m::asm::delay(C_ADDR);
        low(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        low(1, NRD_BIT);
        cortex_m::asm::delay(C_RD);
        let s1 = pio(1).pdsr.read().bits();
        cortex_m::asm::delay(C_SAMPLE);
        let s2 = pio(1).pdsr.read().bits();
        release(1, NRD_BIT);
        cortex_m::asm::delay(C_RDH);
        release(2, NCS_BIT);
        cortex_m::asm::delay(C_IDLE);
        let (d1, d2) = (t::data_of(s1), t::data_of(s2));
        Some((d2, d1 == d2))
    })
}

#[cfg(feature = "ps-run6")]
const NBS_MASK: [u32; 3] = {
    use psload::run6 as r6;
    let mut m = [0u32; 3];
    m[(r6::NBS0_PIN / 32) as usize] |= 1 << (r6::NBS0_PIN % 32);
    m[(r6::NBS1_PIN / 32) as usize] |= 1 << (r6::NBS1_PIN % 32);
    m
};
#[cfg(feature = "ps-run6")]
const NWE_BIT: u32 = 1 << (psload::run6::NWE_PIN % 32);
#[cfg(feature = "ps-run6")]
const _: () = {
    assert!(psload::run6::NWE_PIN / 32 == 1);
    // NBS0 / NBS1 / NWE are sweep 11 test lines (TOUCH, open drain).
    let mut p = 0;
    while p < 3 {
        assert!(NBS_MASK[p] & !t::TEST_MASK[p] == 0);
        p += 1;
    }
    assert!(NWE_BIT & !t::TEST_MASK[1] == 0);
};
#[cfg(feature = "ps-run6d")]
const C_WSETTLE: u32 = cyc(psload::run6::WR_SETTLE_US * 1_000);
#[cfg(feature = "ps-run6d")]
const C_NWE: u32 = cyc(psload::run6::NWE_LOW_US * 1_000);

/// `ps-run6`: one read of the core map (PA26 high): [`read`] with NBS0 and
/// NBS1 low for the cycle (v55g drives MCU_DATA in core mode only with
/// `~MCU_NBS`). `None` if something had tripped (nothing driven).
#[cfg(feature = "ps-run6")]
#[inline(never)]
pub(super) fn read_core(addr: u8) -> Option<(u16, bool)> {
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) {
            return None;
        }
        let am = t::addr_low_mask(addr);
        for port in 0..3 {
            release(port, ADDR_MASK[port] & !am[port]);
            low(port, am[port] | NBS_MASK[port]);
        }
        cortex_m::asm::delay(C_ADDR);
        low(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        low(1, NRD_BIT);
        cortex_m::asm::delay(C_RD);
        let s1 = pio(1).pdsr.read().bits();
        cortex_m::asm::delay(C_SAMPLE);
        let s2 = pio(1).pdsr.read().bits();
        release(1, NRD_BIT);
        cortex_m::asm::delay(C_RDH);
        release(2, NCS_BIT);
        for port in 0..3 {
            release(port, NBS_MASK[port]);
        }
        cortex_m::asm::delay(C_IDLE);
        let (d1, d2) = (t::data_of(s1), t::data_of(s2));
        Some((d2, d1 == d2))
    })
}

/// `ps-run6`: why a write cycle did not happen (nothing was strobed).
#[cfg(feature = "ps-run6")]
#[derive(Clone, Copy)]
pub(super) enum WrErr {
    /// Tripped, or the D lines are not ours.
    Trip,
    /// NRD or NCS3 not high before the cycle.
    Busy,
    /// With every D line released, this word was read (a 0: something,
    /// the FPGA, holds that line low).
    Driven(u16),
    /// The D lines did not read the value before NWE.
    Settle(u16),
}

/// `ps-run6`: one MCU -> FPGA write cycle of `val` to core slot `addr`
/// (`ag16k-ps-plan-runE.md` 5). Every line open drain, never driven high:
/// NRD and NCS3 high; every D line released, [`C_WSETTLE`], none low; the
/// address, NBS0/1 low and the 0 bits of `val` low, [`C_WSETTLE`], the D
/// lines must read `val`; then NCS3 low, NWE low for [`C_NWE`], NWE
/// released, NCS3 released, the D lines and NBS released. The core takes a
/// register write as a level (`cs & wr`), so the data is settled and
/// checked before NWE falls. Interrupts masked (~35 us).
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6g")))]
#[inline(never)]
pub(super) fn write(addr: u8, val: u16) -> Result<(), WrErr> {
    write_at(addr, val, C_WSETTLE0, C_WSETTLE, C_NWE)
}
/// `ps-run6g`: [`write`] at the long timing (every core write), and
/// [`write_fast`] (E3's FIFO pushes once E3-pre's fast pass read every word
/// back, variant bit 19): one out-of-line copy, the delays as arguments.
#[cfg(feature = "ps-run6g")]
#[inline(always)]
pub(super) fn write(addr: u8, val: u16) -> Result<(), WrErr> {
    write_rt(addr, val, C_WSETTLE0, C_WSETTLE, C_NWE)
}
#[cfg(feature = "ps-run6g")]
pub(super) fn write_fast(addr: u8, val: u16) -> Result<(), WrErr> {
    const C_F: u32 = cyc(psload::run6g::WR_SETTLE_FAST_US * 1_000);
    const C_FN: u32 = cyc(psload::run6g::NWE_FAST_US * 1_000);
    write_rt(addr, val, C_F, C_F, C_FN)
}
#[cfg(feature = "ps-run6g")]
#[inline(never)]
fn write_rt(addr: u8, val: u16, c_rel: u32, c_set: u32, c_nwe: u32) -> Result<(), WrErr> {
    write_at(addr, val, c_rel, c_set, c_nwe)
}
/// The write cycle of [`write`]: `c_rel` the released-lines settle, `c_set`
/// the 0 bits' settle, `c_nwe` NWE low (cycles).
#[cfg(feature = "ps-run6")]
#[inline(always)]
fn write_at(addr: u8, val: u16, c_rel: u32, c_set: u32, c_nwe: u32) -> Result<(), WrErr> {
    let dm = dl::TOUCH.load(Relaxed);
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) || dm != DM {
            return Err(WrErr::Trip);
        }
        if pio(1).pdsr.read().bits() & NRD_BIT == 0 || pio(2).pdsr.read().bits() & NCS_BIT == 0 {
            return Err(WrErr::Busy);
        }
        release(1, dm);
        cortex_m::asm::delay(c_rel);
        let d0 = t::data_of(pio(1).pdsr.read().bits());
        if d0 != 0xFFFF {
            return Err(WrErr::Driven(d0));
        }
        let am = t::addr_low_mask(addr);
        for port in 0..3 {
            release(port, ADDR_MASK[port] & !am[port]);
            low(port, am[port] | WR_NBS[port]); // run6b3: NBS0/1 stay high on a write (WR_NBS)
        }
        // Only latch-0, open-drain D lines of dl::TOUCH (= DM, checked).
        let zm = psload::run6::data_low_mask(val) & dm;
        unsafe { pio(1).oer.write_with_zero(|w| w.bits(zm)) };
        cortex_m::asm::delay(c_set);
        let d1 = t::data_of(pio(1).pdsr.read().bits());
        if d1 != val {
            release(1, dm);
            for port in 0..3 {
                release(port, NBS_MASK[port]);
            }
            return Err(WrErr::Settle(d1));
        }
        low(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        low(1, NWE_BIT);
        cortex_m::asm::delay(c_nwe); #[cfg(not(any(feature = "ps-run6d", feature = "ps-run6c")))] wdn_check(t::data_of(pio(1).pdsr.read().bits()), val);
        release(1, NWE_BIT);
        cortex_m::asm::delay(C_RDH);
        release(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        release(1, dm);
        for port in 0..3 {
            release(port, NBS_MASK[port]);
        }
        cortex_m::asm::delay(C_IDLE);
        Ok(())
    })
}

/// `ps-run6d`: [`write`] with the settle and NWE times given (cycles) and
/// the D lines sampled into `s` ([`psload::run6::DR_D0`] order: released,
/// early, settled, just before NWE rises; 0 where the cycle stopped). The
/// same rules: nothing strobed unless every released line read high and
/// the D lines read `val` before NWE. (ps-run6 / ps-run6b: the slot-4 retry.)
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6c")))]
#[inline(never)]
pub(super) fn write_d(addr: u8, val: u16, c_settle: u32, c_nwe: u32, s: &mut [u16; 4]) -> Result<(), WrErr> {
    const C_EARLY: u32 = cyc(psload::run6::DEARLY_US * 1_000);
    let dm = dl::TOUCH.load(Relaxed);
    *s = [0; 4];
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) || dm != DM {
            return Err(WrErr::Trip);
        }
        if pio(1).pdsr.read().bits() & NRD_BIT == 0 || pio(2).pdsr.read().bits() & NCS_BIT == 0 {
            return Err(WrErr::Busy);
        }
        release(1, dm);
        cortex_m::asm::delay(c_settle);
        let d0 = t::data_of(pio(1).pdsr.read().bits());
        s[0] = d0;
        if d0 != 0xFFFF {
            return Err(WrErr::Driven(d0));
        }
        let am = t::addr_low_mask(addr);
        for port in 0..3 {
            release(port, ADDR_MASK[port] & !am[port]);
            low(port, am[port] | WR_NBS[port]); // run6b3: NBS0/1 stay high on a write (WR_NBS)
        }
        // Only latch-0, open-drain D lines of dl::TOUCH (= DM, checked).
        let zm = psload::run6::data_low_mask(val) & dm;
        unsafe { pio(1).oer.write_with_zero(|w| w.bits(zm)) };
        cortex_m::asm::delay(C_EARLY);
        s[1] = t::data_of(pio(1).pdsr.read().bits());
        cortex_m::asm::delay(c_settle.saturating_sub(C_EARLY));
        let d1 = t::data_of(pio(1).pdsr.read().bits());
        s[2] = d1;
        if d1 != val {
            release(1, dm);
            for port in 0..3 {
                release(port, NBS_MASK[port]);
            }
            return Err(WrErr::Settle(d1));
        }
        low(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        low(1, NWE_BIT);
        cortex_m::asm::delay(c_nwe);
        s[3] = t::data_of(pio(1).pdsr.read().bits());
        release(1, NWE_BIT);
        cortex_m::asm::delay(C_RDH);
        release(2, NCS_BIT);
        cortex_m::asm::delay(C_CS);
        release(1, dm);
        for port in 0..3 {
            release(port, NBS_MASK[port]);
        }
        cortex_m::asm::delay(C_IDLE);
        Ok(())
    })
}

/// `ps-run6`: MCU_IRQn (PA22, an input; high = no request, or not driven).
#[cfg(feature = "ps-run6")]
#[inline(always)]
pub(super) fn irq_high() -> bool {
    const B: u32 = 1 << (psload::run6::IRQ_PIN % 32);
    const _: () = assert!(psload::run6::IRQ_PIN / 32 == 0);
    pio(0).pdsr.read().bits() & B != 0
}

/// The raw words (0x60..0x68). `None` on a trip.
pub(super) fn read_raw(unstable: &mut u8) -> Option<[u16; t::NRAW]> {
    let mut w = [0u16; t::NRAW];
    for (n, v) in w.iter_mut().enumerate() {
        let (d, st) = read(t::RAW0 + n as u8)?;
        *v = d;
        if !st {
            *unstable = unstable.saturating_add(1);
        }
    }
    Some(w)
}

/// What the tests found (logged after nCONFIG low).
struct Res {
    ab: u8,
    /// The ID words (0x00 first and last, 0x05) as modelled.
    id: bool,
    tb: bool,
    /// Tests that ran to their end: bit 0 T0, bit 1 T1.
    done: u8,
    t0: [u16; t::NT0],
    t0_unst: u8,
    t0_n: u8,
    base: [u16; t::NRAW],
    t1_d: [[u16; t::NRAW]; t::NTEST],
    t1_b: [[u16; t::NRAW]; t::NTEST],
    t1_n: u8,
    t1_unst: u8,
    /// T2a: ran (push-pull pulses sent), H16 fc / wc, the status after.
    t2a: bool,
    t2a_n: u32,
    t2a_fc: u32,
    t2a_wc: u32,
    t2a_st: u16,
    /// T2b: per repetition and clock: count delta, core cycles.
    t2b_n: u8,
    t2b_d: [[u32; 8]; t::T2B_REPS],
    t2b_cyc: [[u32; 8]; t::T2B_REPS],
    /// T2c: ran (PCK0 on), the window ended, the frozen counts, core
    /// cycles from the arm to the done read, the status, H16's fc.
    t2c: bool,
    t2c_done: bool,
    t2c_wc: [u32; 8],
    t2c_cyc: u32,
    t2c_st: u16,
    t2c_fc: u32,
    /// T3: ran (PCK0 on), the status after the off read, oticks, wcnt,
    /// seen0 / seen1, toggle counters, captures, raw words at the end.
    t3: bool,
    t3_st: u16,
    t3_ot: u32,
    t3_wcnt: u16,
    t3_s0: [u16; t::NRAW],
    t3_s1: [u16; t::NRAW],
    t3_tog: [u16; t::NTOG_WORDS],
    t3_cap: [u16; t::NCAP_WORDS],
    t3_raw: [u16; t::NRAW],
    t3_cyc: u32,
    us: u32,
}
static mut RES: Res = Res {
    ab: t::AB_NONE,
    id: false,
    tb: false,
    done: 0,
    t0: [0; t::NT0],
    t0_unst: 0,
    t0_n: 0,
    base: [0; t::NRAW],
    t1_d: [[0; t::NRAW]; t::NTEST],
    t1_b: [[0; t::NRAW]; t::NTEST],
    t1_n: 0,
    t1_unst: 0,
    t2a: false,
    t2a_n: 0,
    t2a_fc: 0,
    t2a_wc: 0,
    t2a_st: 0,
    t2b_n: 0,
    t2b_d: [[0; 8]; t::T2B_REPS],
    t2b_cyc: [[0; 8]; t::T2B_REPS],
    t2c: false,
    t2c_done: false,
    t2c_wc: [0; 8],
    t2c_cyc: 0,
    t2c_st: 0,
    t2c_fc: 0,
    t3: false,
    t3_st: 0,
    t3_ot: 0,
    t3_wcnt: 0,
    t3_s0: [0; t::NRAW],
    t3_s1: [0; t::NRAW],
    t3_tog: [0; t::NTOG_WORDS],
    t3_cap: [0; t::NCAP_WORDS],
    t3_raw: [0; t::NRAW],
    t3_cyc: 0,
    us: 0,
};

fn res() -> &'static mut Res {
    unsafe { &mut *core::ptr::addr_of_mut!(RES) }
}

/// The tests (the measurement of `load_measure`): `l` = the status lines
/// right before. Returns their time in us. Every line is back at its boot
/// state on return.
pub fn tests(l: u8) -> u32 {
    let t0 = Instant::now();
    let r = res();
    r.ab = run_tests(r, l);
    release_all();
    r.us = (Instant::now() - t0).as_micros() as u32;
    r.us
}

fn run_tests(r: &mut Res, l: u8) -> u8 {
    if TRIPPED.load(Relaxed) {
        return t::AB_TRIP;
    }
    if l != L_NSTATUS | L_CONF_DONE {
        return t::AB_LINES;
    }
    if !all_touchable() {
        return t::AB_BOOT;
    }
    r.tb = tb::ensure(false).ok;
    setup_lines();

    // T0: the fixed words.
    for (i, &a) in t::T0_ADDRS.iter().enumerate() {
        let Some((w, st)) = read(a) else { return t::AB_TRIP };
        r.t0[i] = w;
        r.t0_n = i as u8 + 1;
        if !st {
            r.t0_unst = r.t0_unst.saturating_add(1);
        }
    }
    let model = |i: usize| t::model(t::T0_ADDRS[i]);
    r.id = [0, 2, t::NT0 - 1].iter().all(|&i| Some(r.t0[i]) == model(i));
    if r.t0.iter().all(|&w| w == 0xFFFF) {
        return t::AB_DEAD;
    }
    r.done |= 1;
    if !state_ok() {
        return if TRIPPED.load(Relaxed) { t::AB_TRIP } else { t::AB_LINES };
    }

    // T1: each test line low on its own.
    let Some(base) = read_raw(&mut r.t1_unst) else { return t::AB_TRIP };
    r.base = base;
    for (i, tl) in t::TEST_LINES.iter().enumerate() {
        if !state_ok() {
            return if TRIPPED.load(Relaxed) { t::AB_TRIP } else { t::AB_LINES };
        }
        let (port, bit) = ((tl.pin / 32) as usize, 1u32 << (tl.pin % 32));
        let pulled = cortex_m::interrupt::free(|_| {
            if TRIPPED.load(Relaxed) {
                return false;
            }
            low(port, bit);
            true
        });
        if !pulled {
            return t::AB_TRIP;
        }
        cortex_m::asm::delay(C_T1_LOW);
        let lo = read_raw(&mut r.t1_unst);
        release(port, bit);
        cortex_m::asm::delay(C_T1_REL);
        let Some(lo) = lo else { return t::AB_TRIP };
        let Some(back) = read_raw(&mut r.t1_unst) else { return t::AB_TRIP };
        for n in 0..t::NRAW {
            r.t1_d[i][n] = base[n] ^ lo[n];
            r.t1_b[i][n] = base[n] ^ back[n];
        }
        r.t1_n = i as u8 + 1;
    }
    r.done |= 2;

    // T2: the clock counters.
    if let Err(ab) = t2(r) {
        return ab;
    }
    r.done |= 4;

    // T3: G1 observation (PCK0 on H16), with the ID only.
    if r.id {
        if pck0_on() {
            r.t3 = true;
            let res = t3(r);
            pck0_off();
            if let Err(ab) = res {
                return ab;
            }
            r.done |= 8;
        } else {
            pck0_off();
        }
    }
    t::AB_NONE
}

/// T3: clear, G1 on, [`t::T3_OBS_MS`], G1 off, then every observation word.
fn t3(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    clear()?;
    rd(t::A_ARM_G)?;
    let c0 = now(dwt);
    wait_ms(dwt, t::T3_OBS_MS)?;
    rd(t::A_OFF_G)?;
    r.t3_cyc = now(dwt).wrapping_sub(c0);
    cortex_m::asm::delay(C_T3_OFF);
    r.t3_st = rd(t::A_STATUS)?;
    let lo = rd(t::A_OT_LO)?;
    let hi = rd(t::A_OT_HI)?;
    r.t3_ot = (hi as u32) << 16 | lo as u32;
    r.t3_wcnt = rd(t::A_WCNT)?;
    for n in 0..t::NRAW {
        r.t3_s0[n] = rd(t::A_SEEN0 + n as u8)?;
        r.t3_s1[n] = rd(t::A_SEEN1 + n as u8)?;
    }
    for n in 0..t::NTOG_WORDS {
        r.t3_tog[n] = rd(t::tog_addr(n))?;
    }
    for n in 0..t::NCAP_WORDS {
        r.t3_cap[n] = rd(t::A_CAP + n as u8)?;
    }
    let mut unst = 0u8;
    r.t3_raw = read_raw(&mut unst).ok_or(t::AB_TRIP)?;
    if !state_ok() {
        return Err(abort());
    }
    Ok(())
}

/// The core cycle clock of the tests: DWT CYCCNT if it counts, else the
/// millisecond ticks in core cycles.
#[inline(always)]
pub(super) fn now(dwt: bool) -> u32 {
    if dwt {
        DWT::cycle_count()
    } else {
        TICKS.load(Relaxed).wrapping_mul(bootcore::part::MCK_HZ / 1000)
    }
}

pub(super) fn abort() -> u8 {
    if TRIPPED.load(Relaxed) {
        t::AB_TRIP
    } else {
        t::AB_LINES
    }
}

/// Wait `ms`, checking the state every ~100 us.
pub(super) fn wait_ms(dwt: bool, ms: u32) -> Result<(), u8> {
    let c0 = now(dwt);
    let n = ms * (bootcore::part::MCK_HZ / 1000);
    while now(dwt).wrapping_sub(c0) < n {
        if !state_ok() {
            return Err(abort());
        }
        cortex_m::asm::delay(cyc(100_000));
    }
    Ok(())
}

pub(super) fn rd(addr: u8) -> Result<u16, u8> {
    read(addr).map(|(w, _)| w).ok_or(t::AB_TRIP)
}

/// Clear (0xF0), then any other read to end `clr`.
pub(super) fn clear() -> Result<(), u8> {
    rd(t::A_CLR)?;
    rd(t::A_ID)?;
    Ok(())
}

/// A 32-bit free-running count (high, low, high; the low again if the high
/// moved), and the core cycle stamp right before its low read.
fn fc(dwt: bool, ci: usize) -> Result<(u32, u32), u8> {
    let h1 = rd(t::fc_addr(ci, true))?;
    let mut c = now(dwt);
    let mut lo = rd(t::fc_addr(ci, false))?;
    let h2 = rd(t::fc_addr(ci, true))?;
    if h1 != h2 {
        c = now(dwt);
        lo = rd(t::fc_addr(ci, false))?;
    }
    Ok(((h2 as u32) << 16 | lo as u32, c))
}

/// A 24-bit windowed count.
fn wc(ci: usize) -> Result<u32, u8> {
    let lo = rd(t::wc_addr(ci, false))?;
    let hi = rd(t::wc_addr(ci, true))?;
    Ok(((hi as u32 & 0xff) << 16) | lo as u32)
}

/// PCK0 = MCK / 2 on PA21 (peripheral B). Only from the open-drain idle
/// state (PA21 released). False if PCK0 did not report ready (then off).
pub(super) fn pck0_on() -> bool {
    if TOUCH[0].load(Relaxed) & PA21_BIT == 0 {
        return false;
    }
    let p = pmc();
    unsafe {
        p.pmc_scdr.write_with_zero(|w| w.pck0().set_bit());
        p.pmc_pck[0].write_with_zero(|w| w.css().mck().pres().clk_2());
    }
    let mut ok = false;
    for _ in 0..100_000 {
        if p.pmc_sr.read().pckrdy0().bit_is_set() {
            ok = true;
            break;
        }
    }
    cortex_m::interrupt::free(|_| {
        if !ok || TRIPPED.load(Relaxed) {
            return;
        }
        unsafe {
            p.pmc_scer.write_with_zero(|w| w.pck0().set_bit());
            let pa = pio(0);
            pa.odr.write_with_zero(|w| w.bits(PA21_BIT));
            let a = pa.absr.read().bits();
            pa.absr.write_with_zero(|w| w.bits(a | PA21_BIT));
            PCK_ON.store(true, Relaxed);
            // Multi-drive off, or PCK0 could only pull low (H16 would stay low).
            pa.mddr.write_with_zero(|w| w.bits(PA21_BIT));
            pa.pdr.write_with_zero(|w| w.bits(PA21_BIT));
        }
    });
    PCK_ON.load(Relaxed)
}

/// PA21 back to the open-drain idle state (PIO, output off), PCK0 off.
pub(super) fn pck0_off() {
    cortex_m::interrupt::free(|_| unsafe {
        let pa = pio(0);
        pa.odr.write_with_zero(|w| w.bits(PA21_BIT));
        pa.per.write_with_zero(|w| w.bits(PA21_BIT));
        // Back to the open-drain idle (multi-drive on).
        pa.mder.write_with_zero(|w| w.bits(PA21_BIT));
        if PCK_ON.swap(false, Relaxed) {
            pmc().pmc_scdr.write_with_zero(|w| w.pck0().set_bit());
            let a = pa.absr.read().bits();
            pa.absr.write_with_zero(|w| w.bits(a & !PA21_BIT | BOOT_ABSR21.load(Relaxed)));
        }
    });
}

/// T2c's window: arm, poll the status for `win_done`, then the frozen
/// counts.
fn t2c_window(r: &mut Res, dwt: bool) -> Result<(), u8> {
    clear()?;
    rd(t::A_ARM_W)?;
    let c0 = now(dwt);
    let lim = t::T2C_TIMEOUT_MS * (bootcore::part::MCK_HZ / 1000);
    loop {
        let st = rd(t::A_STATUS)?;
        r.t2c_st = st;
        if st & t::ST_WIN_DONE != 0 {
            r.t2c_done = true;
            r.t2c_cyc = now(dwt).wrapping_sub(c0);
            break;
        }
        if now(dwt).wrapping_sub(c0) > lim {
            break;
        }
        if !state_ok() {
            return Err(abort());
        }
        cortex_m::asm::delay(cyc(200_000));
    }
    for ci in 0..8 {
        r.t2c_wc[ci] = wc(ci)?;
    }
    r.t2c_fc = fc(dwt, t::REF_CI)?.0;
    Ok(())
}

/// T2a (with the ID only), T2b, T2c (with the ID only).
fn t2(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    // T2a: PA21 push-pull pulses inside an armed window.
    if r.id && TOUCH[0].load(Relaxed) & PA21_BIT != 0 {
        clear()?;
        rd(t::A_ARM_W)?;
        let pa = pio(0);
        // Latch high first (output still off: no edge), push-pull, on.
        let on = cortex_m::interrupt::free(|_| {
            if TRIPPED.load(Relaxed) {
                return false;
            }
            unsafe {
                pa.sodr.write_with_zero(|w| w.bits(PA21_BIT));
                pa.mddr.write_with_zero(|w| w.bits(PA21_BIT));
                pa.oer.write_with_zero(|w| w.bits(PA21_BIT));
            }
            true
        });
        r.t2a = on;
        let mut n = 0;
        while on && n < t::T2A_PULSES {
            let sent = cortex_m::interrupt::free(|_| {
                if TRIPPED.load(Relaxed) {
                    return 0;
                }
                let k = t::T2A_CHUNK.min(t::T2A_PULSES - n);
                for _ in 0..k {
                    unsafe { pa.codr.write_with_zero(|w| w.bits(PA21_BIT)) };
                    cortex_m::asm::delay(C_T2A_LOW);
                    unsafe { pa.sodr.write_with_zero(|w| w.bits(PA21_BIT)) };
                    cortex_m::asm::delay(C_T2A_HIGH);
                }
                k
            });
            if sent == 0 {
                break;
            }
            n += sent;
        }
        r.t2a_n = n;
        // Back to the open-drain idle: off (high by the pull-up), latch 0,
        // open drain.
        unsafe {
            pa.odr.write_with_zero(|w| w.bits(PA21_BIT));
            pa.codr.write_with_zero(|w| w.bits(PA21_BIT));
            pa.mder.write_with_zero(|w| w.bits(PA21_BIT));
        }
        if !state_ok() {
            return Err(abort());
        }
        r.t2a_fc = fc(dwt, t::REF_CI)?.0;
        r.t2a_wc = wc(t::REF_CI)?;
        r.t2a_st = rd(t::A_STATUS)?;
    }

    // T2b: free-running counts over T2B_GAP_MS (PA21 idle).
    clear()?;
    for rep in 0..t::T2B_REPS {
        let mut a = [(0u32, 0u32); 8];
        for (ci, v) in a.iter_mut().enumerate() {
            *v = fc(dwt, ci)?;
        }
        wait_ms(dwt, t::T2B_GAP_MS)?;
        for ci in 0..8 {
            let (b, cb) = fc(dwt, ci)?;
            r.t2b_d[rep][ci] = b.wrapping_sub(a[ci].0);
            r.t2b_cyc[rep][ci] = cb.wrapping_sub(a[ci].1);
        }
        r.t2b_n = rep as u8 + 1;
    }

    // T2c: one full window on PCK0.
    if r.id {
        if pck0_on() {
            r.t2c = true;
            let res = t2c_window(r, dwt);
            pck0_off();
            res?;
        } else {
            pck0_off();
        }
    }
    if !state_ok() {
        return Err(abort());
    }
    Ok(())
}

/// `PF s11 t0`, `t1`, `tests` (after nCONFIG low).
pub fn log_results() {
    let r = res();
    let n0 = r.t0_n as usize;
    let mut bad = 0u16;
    let mut nbad = 0u8;
    for i in 0..n0 {
        if let Some(m) = t::model(t::T0_ADDRS[i]) {
            if r.t0[i] != m {
                bad |= r.t0[i] ^ m;
                nbad += 1;
            }
        }
    }
    info!(
        "PF s11 t0 n={=u8} nbad={=u8} dbits=0x{=u16:04x} unst={=u8} id={=bool} a={=[u8]} w={=[?]}",
        r.t0_n,
        nbad,
        bad,
        r.t0_unst,
        r.id,
        &t::T0_ADDRS[..n0],
        &r.t0[..n0]
    );
    if r.done & 1 != 0 {
        info!("PF s11 t1 base={=[?]} unst={=u8}", &r.base[..], r.t1_unst);
    }
    for i in 0..r.t1_n as usize {
        info!(
            "PF s11 t1 l={=u8} pin={=u8} d={=[?]} b={=[?]}",
            i as u8,
            t::TEST_LINES[i].pin,
            &r.t1_d[i][..],
            &r.t1_b[i][..]
        );
    }
    if r.t2a {
        info!(
            "PF s11 t2a n={=u32} fc={=u32} wc={=u32} st=0x{=u16:04x} want_fc={=u32} want_wc={=u32}",
            r.t2a_n,
            r.t2a_fc,
            r.t2a_wc,
            r.t2a_st,
            t::T2A_PULSES,
            t::T2A_PULSES - t::T2A_WC_LAG
        );
    }
    for rep in 0..r.t2b_n as usize {
        let mut hz = [0u32; 8];
        for ci in 0..8 {
            hz[ci] = t::hz(r.t2b_d[rep][ci], r.t2b_cyc[rep][ci], bootcore::part::MCK_HZ);
        }
        info!(
            "PF s11 t2b r={=u8} d={=[?]} cyc={=[?]} hz={=[?]}",
            rep as u8,
            &r.t2b_d[rep][..],
            &r.t2b_cyc[rep][..],
            &hz[..]
        );
    }
    if r.t2c {
        let mut hz = [0u32; 8];
        for ci in 0..8 {
            hz[ci] = t::win_hz(r.t2c_wc[ci]);
        }
        info!(
            "PF s11 t2c done={=bool} wc={=[?]} hz={=[?]} cyc={=u32} ref_hz={=u32} st=0x{=u16:04x} fc={=u32}",
            r.t2c_done,
            &r.t2c_wc[..],
            &hz[..],
            r.t2c_cyc,
            t::hz(1 << t::WIN_LOG2, r.t2c_cyc, bootcore::part::MCK_HZ),
            r.t2c_st,
            r.t2c_fc
        );
    }
    if r.t3 {
        let mut tog = [0u8; t::NDC];
        for (j, v) in tog.iter_mut().enumerate() {
            *v = t::tog_of(&r.t3_tog, j);
        }
        info!(
            "PF s11 t3 st=0x{=u16:04x} ot={=u32} cyc={=u32} wcnt={=u16} tog={=[u8]}",
            r.t3_st,
            r.t3_ot,
            r.t3_cyc,
            r.t3_wcnt,
            &tog[..]
        );
        info!("PF s11 t3 s0={=[?]} s1={=[?]}", &r.t3_s0[..], &r.t3_s1[..]);
        info!("PF s11 t3 cap={=[?]} raw={=[?]}", &r.t3_cap[..], &r.t3_raw[..]);
    }
    // The summary: which tests ran, and the firmware's own quick checks
    // (psmodel --sweep 11 is the judge).
    let mut t1_match = 0u8;
    for i in 0..r.t1_n as usize {
        let mut bits = [0u16; t::NRAW];
        for n in 0..t::NRAW {
            bits[n] = r.t1_d[i][n] & !r.t1_b[i][n];
        }
        let want = t::TEST_LINES[i].raw;
        let ok = (0..t::NRAW).all(|n| {
            let w = if want != t::NO_RAW && want as usize / 16 == n { 1u16 << (want % 16) } else { 0 };
            bits[n] == w
        });
        t1_match += ok as u8;
    }
    let j2 = if r.t2b_n > 0 {
        t::hz(r.t2b_d[0][t::J2_CI], r.t2b_cyc[0][t::J2_CI], bootcore::part::MCK_HZ)
    } else {
        0
    };
    let mut quiet_bad = 0u8;
    if r.t3 {
        for &j in t::DC_OUT_ONLY.iter() {
            quiet_bad += (t::tog_of(&r.t3_tog, j) != 0) as u8;
        }
    }
    info!(
        "PF s11 sum ab={=u8} done={=u8} id={=bool} t0bad={=u8} t1match={=u8}/{=u8} t2a_fc={=u32} j2_hz={=u32} t3_ot={=u32} quiet_bad={=u8}",
        r.ab,
        r.done,
        r.id,
        nbad,
        t1_match,
        r.t1_n,
        r.t2a_fc,
        j2,
        r.t3_ot,
        quiet_bad
    );
    info!(
        "PF s11 tests ab={=u8} done={=u8} id={=bool} tb={=bool} us={=u32} restored={=bool}",
        r.ab,
        r.done,
        r.id,
        r.tb,
        r.us,
        all_restored()
    );
}

/// `PF s11 bus` (boot, after the header): the pins and timing.
pub fn log_cfg() {
    let ld = |a: &[AtomicU32; 3]| [a[0].load(Relaxed), a[1].load(Relaxed), a[2].load(Relaxed)];
    info!(
        "PF s11 bus addr={=[u8]} ncs={=u8} nrd={=u8} data={=[u8]} test={=[u8]} drive={=[?]} touch={=[?]} cyc=[{=u32},{=u32},{=u32},{=u32},{=u32},{=u32}] t1=[{=u32},{=u32}]",
        &t::ADDR_PINS[..],
        t::NCS_PIN,
        t::NRD_PIN,
        &t::DATA_PINS[..],
        &test_pins()[..],
        &t::DRIVE_MASK[..],
        &ld(&TOUCH)[..],
        C_ADDR,
        C_CS,
        C_RD,
        C_SAMPLE,
        C_RDH,
        C_IDLE,
        C_T1_LOW,
        C_T1_REL
    );
}

fn test_pins() -> [u8; t::NTEST] {
    let mut p = [0u8; t::NTEST];
    for (i, tl) in t::TEST_LINES.iter().enumerate() {
        p[i] = tl.pin;
    }
    p
}

/// `ps-run6`: the released-lines check of [`write`] keeps Run E's 10 us
/// (only the 0 bits' settle and NWE are long from run6b2).
#[cfg(feature = "ps-run6")]
const C_WSETTLE0: u32 = cyc(psload::run6::WR_SETTLE_US * 1_000);
/// From run6b2 (every ps-run6 build but ps-run6d): the 0 bits' settle and
/// NWE at the long timing (`psload::run6::WR_SETTLE2_US` / `NWE2_US`).
/// Interrupts stay masked for one write ~10 + 100 + 1 + 10 + 4 + 1 + 2 =
/// 128 us nominal (~0.33 ms measured scale), well under 1 ms.
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
const C_WSETTLE: u32 = cyc(psload::run6::WR_SETTLE2_US * 1_000);
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
const C_NWE: u32 = cyc(psload::run6::NWE2_US * 1_000);

/// run6b3: the NBS lines of a write cycle. v55g drives MCU_DATA in core
/// mode whenever MCU_READ (= ~NCS & ~NRE, unsynchronised) is true AND the
/// lane's NBS is low (v55g.v:57,61-62); the core ignores NBS on writes
/// (`ide_device.py` declares `mcu_bs` and never reads it). With NBS low
/// during a write, any moment the FPGA sees NRE low (NRE high only by the
/// pull-ups) makes it drive the slot's OLD value against the MCU's 0 bits,
/// and the core's level-latched write (`wmcu`, every clock) takes old &
/// new: exactly 0x0000 for every failure seen (0x0000 -> 0xFFFF, 0x0002 ->
/// 0x0004, 0x0010 -> 0x0020, 0x1000 -> 0x2000). With NBS released (high)
/// the FPGA cannot drive MCU_DATA in core mode during a write at all.
/// ps-run6d keeps NBS low (its image is a record of run6d).
#[cfg(feature = "ps-run6d")]
const WR_NBS: [u32; 3] = NBS_MASK;
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
const WR_NBS: [u32; 3] = [0; 3];

/// run6b3: D read just before NWE rises in every write; a difference from
/// the value (the FPGA driving, or a line dip under the strobe) is counted
/// and the last one kept (`wdn()`, logged in `PF r6 ev`).
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d"), not(feature = "ps-run6c")))]
static WDN_N: AtomicU32 = AtomicU32::new(0);
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d"), not(feature = "ps-run6c")))]
static WDN_LAST: AtomicU32 = AtomicU32::new(0);
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d"), not(feature = "ps-run6c")))]
#[inline(always)]
fn wdn_check(dn: u16, val: u16) {
    if dn != val {
        WDN_N.fetch_add(1, Relaxed);
        WDN_LAST.store((val as u32) << 16 | dn as u32, Relaxed);
    }
}
/// (count, last value written, last D seen under NWE).
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d"), not(feature = "ps-run6c")))]
pub(super) fn wdn() -> (u32, u16, u16) {
    let l = WDN_LAST.load(Relaxed);
    (WDN_N.load(Relaxed), (l >> 16) as u16, l as u16)
}

// ---- run6c1: the MCU -> FPGA control and address lines push-pull -----------------------------------
//
// Every input of the core's MCU port but D was held high only by pull-ups
// while released (MCU ~100 k; FPGA weak pull-ups on NCS / NRE / NWE / NBS /
// G_WRAPn, none on MCU_ADDR or MCU_RSTn: v55g.qsf), and v55g takes them
// unsynchronised (v55g.v:53,57,94,98-103). run6c0 still lost writes with NBS
// high (a slot-4 word latched 0x0000, 3 of 5 read-FIFO pushes missing). From
// run6c1 (every ps-run6 build but ps-run6d) A1..A8, NCS3, NRD, NWE, NBS0/1,
// PA26 (G_WRAPn) and PA30 (MCU_RSTn) are push-pull once `pp_setup` has run:
// "released" = driven high, "low" = driven low. They are FPGA inputs only
// (v55g.v ports), never Dreamcast lines. D0..D15 stay open drain (the FPGA
// drives them on reads), R14 (PA28) stays open drain (`master_release`).
// `release_all` puts every line back to its boot latch / multi-drive / input
// state (ODR first), as before.

#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
const PP_MASK: [u32; 3] = {
    use psload::run4 as r4;
    let mut m = ADDR_MASK;
    m[1] |= NRD_BIT | NWE_BIT;
    m[2] |= NCS_BIT;
    let mut p = 0;
    while p < 3 {
        m[p] |= NBS_MASK[p];
        p += 1;
    }
    m[(r4::WRAP_PIN / 32) as usize] |= 1 << (r4::WRAP_PIN % 32);
    m[(r4::CORE_RST_PIN / 32) as usize] |= 1 << (r4::CORE_RST_PIN % 32);
    // Never a D line, R14, MCU_IRQn (an FPGA output) or a PS line.
    assert!(m[1] & DM == 0);
    assert!(m[(r4::MASTER_PIN / 32) as usize] & 1 << (r4::MASTER_PIN % 32) == 0);
    assert!(m[(psload::run6::IRQ_PIN / 32) as usize] & 1 << (psload::run6::IRQ_PIN % 32) == 0);
    let mut q = 0;
    while q < 3 {
        assert!(m[q] & !(t::DRIVE_MASK[q] | t::TEST_MASK[q]) == 0);
        q += 1;
    }
    m
};

/// After `setup_lines`: the push-pull lines of TOUCH switch from open drain
/// to push-pull at their present level (a released one: latch 1 first,
/// then the driver on; a low one keeps 0).
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
pub(super) fn pp_setup() {
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !LIVE.load(Relaxed) {
            return;
        }
        for port in 0..3 {
            let p = pio(port);
            let m = PP_MASK[port] & TOUCH[port].load(Relaxed);
            let off = m & !p.osr.read().bits();
            unsafe {
                p.sodr.write_with_zero(|w| w.bits(off));
                p.mddr.write_with_zero(|w| w.bits(m));
                p.oer.write_with_zero(|w| w.bits(off));
            }
        }
    })
}

/// `low`: a push-pull line's latch to 0 (its driver is on).
///
/// Before `pp_setup` (open drain, latch 0) a CODR changes nothing and a
/// SODR on an enabled open-drain line releases it as ODR does, so these
/// need no state; after `release_all` the lines are inputs (SODR only
/// moves the latch) and nothing calls them.
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
#[inline(always)]
fn pp_low(port: usize, m: u32) {
    unsafe { pio(port).codr.write_with_zero(|w| w.bits(m & PP_MASK[port])) }
}
/// `release`: a push-pull line driven high instead of let go; the rest of
/// `m` is returned for the open-drain release (ODR).
#[cfg(all(feature = "ps-run6", not(feature = "ps-run6d")))]
#[inline(always)]
fn pp_high(port: usize, m: u32) -> u32 {
    let pp = m & PP_MASK[port] & TOUCH[port].load(Relaxed);
    unsafe { pio(port).sodr.write_with_zero(|w| w.bits(pp)) }
    m & !pp
}
#[cfg(not(all(feature = "ps-run6", not(feature = "ps-run6d"))))]
#[inline(always)]
fn pp_low(_port: usize, _m: u32) {}
#[cfg(not(all(feature = "ps-run6", not(feature = "ps-run6d"))))]
#[inline(always)]
fn pp_high(_port: usize, m: u32) -> u32 {
    m
}
/// `release_all`: the lines go back to open drain / input; `low` / `release`
/// act as before from here.
#[inline(always)]
fn pp_off() {}
