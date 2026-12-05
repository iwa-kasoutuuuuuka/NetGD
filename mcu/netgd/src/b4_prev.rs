//! `b4`: the persistent boot summary (`psload::b4::P_*`). Two records of 32
//! words from `psload::b4::PREV_ADDR` (the last 256 bytes of SRAM1, section
//! `.b4keep`, NOLOAD, outside `__sbss..__ebss` since b4v2 -- see the
//! INSERT note in link/sam3u4e.x): the current boot's, sealed with a CRC after every
//! update, and at `PREV_RUN_ADDR` a copy of the last record that got past
//! the card mount (`prev_keep`). They survive an MCU reset that keeps power
//! (the HW run of 2026-11-29 §42 lost its RTT log when a probe replug
//! rebooted the MCU), so the next boot logs the last run's outcome as `PF b4
//! prev` before anything else, and the host can read both over SWD without
//! RTT: `probe-rs read @P b32 0x20083F00 64`, decoded by `psmodel.py
//! --b4-prev`.
//!
//! Every update runs with interrupts off (the SysTick trip and the fault
//! paths write the end word too); one costs a CRC over 124 bytes (a few us).

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use defmt::{info, warn};
use psload::b4 as t;

#[used]
#[link_section = ".b4keep"]
static mut KEEP: [u32; 2 * t::P_NW] = [0; 2 * t::P_NW];
/// The record is ours (its address is `PREV_ADDR`, `boot` ran).
static ON: AtomicBool = AtomicBool::new(false);

/// Record 0 (this boot's) or 1 (the last run kept).
fn rec(i: usize) -> *mut u32 {
    unsafe { (core::ptr::addr_of_mut!(KEEP) as *mut u32).add(i * t::P_NW) }
}

fn load(i: usize) -> [u32; t::P_NW] {
    let p = rec(i);
    let mut w = [0u32; t::P_NW];
    for (k, x) in w.iter_mut().enumerate() {
        *x = unsafe { core::ptr::read_volatile(p.add(k)) };
    }
    w
}
fn store(i: usize, w: &[u32; t::P_NW]) {
    let p = rec(i);
    for (k, &x) in w.iter().enumerate() {
        unsafe { core::ptr::write_volatile(p.add(k), x) };
    }
}

/// Change this boot's record (any context): `f`, then the CRC.
/// R225: the frame (interrupts off, the copy in, the stamp / CRC / copy
/// out) is one body for all callers (`open` / `close`); only `f` is inlined
/// at each call site (it was 14 copies of the whole, ~1.3 KB of flash).
/// Same order and the same interrupt-free span as `interrupt::free`.
#[inline(always)]
pub fn with(f: impl FnOnce(&mut [u32; t::P_NW])) {
    if let Some((mut w, on)) = open() {
        f(&mut w);
        close(&mut w, on);
    }
}
/// Interrupts off, this boot's record. None: no record (`ON` false;
/// interrupts untouched). Some: the record, interrupts were on before.
#[inline(never)]
fn open() -> Option<([u32; t::P_NW], bool)> {
    if !ON.load(Relaxed) {
        return None;
    }
    let on = cortex_m::register::primask::read().is_active();
    cortex_m::interrupt::disable();
    Some((load(0), on))
}
#[inline(never)]
fn close(w: &mut [u32; t::P_NW], on: bool) {
    w[t::P_T_LAST] = super::ms();
    t::prev_seal(w);
    store(0, w);
    if on {
        unsafe { cortex_m::interrupt::enable() };
    }
}

const RSTC_SR: u32 = 0x400E_1204;

/// One record to the log (`what`: "prev" = the previous boot's, "run" = the
/// last run kept).
fn log(what: &str, w: &[u32; t::P_NW]) {
    let (magic, crc) = t::prev_check(w);
    if !magic {
        info!("PF b4 {=str} none (power-on or not a B4 record)", what);
        return;
    }
    info!(
        "PF b4 {=str} crc={=bool} boot={=u32} rstc=0x{=u32:08x} phase=0x{=u32:04x} end=0x{=u32:08x} disc=0x{=u32:06x} ncmd={=u32} reads={=u32}/{=u32} sec={=u32} fad0={=u32} fadl={=u32} cntl={=u32} t_up={=u32} t_rd0={=u32} t_big={=u32} t_last={=u32}",
        what,
        crc,
        w[t::P_BOOT],
        w[t::P_RSTC],
        w[t::P_PHASE],
        w[t::P_END],
        w[t::P_DISC],
        w[t::P_NCMD],
        w[t::P_NREAD_OK],
        w[t::P_NREAD],
        w[t::P_NSEC],
        w[t::P_FAD0],
        w[t::P_FADL],
        w[t::P_CNTL],
        w[t::P_T_UP],
        w[t::P_T_RD0],
        w[t::P_T_BIG],
        w[t::P_T_LAST]
    );
    info!("PF b4 {=str} w={=[?]}", what, &w[..]);
}

/// At boot, first: the previous record and the last run kept logged, the
/// previous kept if it was a run, a new record started.
pub fn boot(gpbr4: u32, gpbr5: u32) {
    let at = rec(0) as u32;
    let rstc = unsafe { core::ptr::read_volatile(RSTC_SR as *const u32) };
    if at != t::PREV_ADDR {
        warn!("PF b4 prev at=0x{=u32:08x} (not 0x{=u32:08x}: the record is off)", at, t::PREV_ADDR);
        return;
    }
    let old = load(0);
    log("prev", &old);
    if t::prev_keep(&old) {
        store(1, &old);
    } else {
        log("run", &load(1));
    }
    let w = t::prev_new(&old, rstc, gpbr4, gpbr5);
    store(0, &w);
    ON.store(true, Relaxed);
    info!("PF b4 prev new boot={=u32} rstc=0x{=u32:08x} at=0x{=u32:08x}", w[t::P_BOOT], rstc, at);
}

/// This boot's record as it stands (for the flash copy).
pub fn current() -> [u32; t::P_NW] {
    cortex_m::interrupt::free(|_| load(0))
}

/// The last run kept (record 1), valid or not.
pub fn kept() -> [u32; t::P_NW] {
    cortex_m::interrupt::free(|_| load(1))
}

pub fn phase(ph: u32, flags: u32) {
    with(|w| t::prev_phase(w, ph, flags));
}
pub fn end(how: u32, esc: u8, ab: u8, trip: u8) {
    with(|w| t::prev_end(w, how, esc, ab, trip));
}
pub fn set(i: usize, v: u32) {
    with(|w| w[i] = v);
}
