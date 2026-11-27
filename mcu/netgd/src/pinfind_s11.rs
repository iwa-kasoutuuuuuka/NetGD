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

use super::{pio, tb, RegPins, TRIPPED};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use defmt::info;
use embassy_time::Instant;
use psload::sweep11 as t;
use psload::sweep8::{LinePins, L_CONF_DONE, L_NSTATUS};

const MHZ: u32 = bootcore::part::MCK_HZ / 1_000_000;
const _: () = assert!(MHZ == 96, "the cycle constants below assume a 96 MHz MCK");
const fn cyc(ns: u32) -> u32 {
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
}

fn all_touchable() -> bool {
    (0..3).all(|p| TOUCH[p].load(Relaxed) == t::DRIVE_MASK[p])
}

/// Every touched line back to its boot state: output off first, then the
/// latch, multi-drive and pull-up as captured. Any context, idempotent.
#[inline(always)]
pub fn release_all() {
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
    LIVE.store(false, Relaxed);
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
    })
}

/// Every drive line: latch 0, open drain, pull-up on, output off (still an
/// input, high by the pull-ups). Nothing moves.
fn setup_lines() {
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
    LIVE.store(true, Relaxed);
}

#[inline(always)]
fn low(port: usize, m: u32) {
    // Only latch-0, open-drain lines of TOUCH.
    let m = m & TOUCH[port].load(Relaxed);
    unsafe { pio(port).oer.write_with_zero(|w| w.bits(m)) }
}
#[inline(always)]
fn release(port: usize, m: u32) {
    unsafe { pio(port).odr.write_with_zero(|w| w.bits(m)) }
}

/// Neither tripped nor unconfigured.
fn state_ok() -> bool {
    !TRIPPED.load(Relaxed) && RegPins.lines() == L_NSTATUS | L_CONF_DONE
}

/// One bus read of `addr`: (data word, the two samples agreed). `None`
/// if something had tripped (nothing driven).
#[inline(never)]
fn read(addr: u8) -> Option<(u16, bool)> {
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

/// The raw words (0x60..0x68). `None` on a trip.
fn read_raw(unstable: &mut u8) -> Option<[u16; t::NRAW]> {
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
    t::AB_NONE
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
