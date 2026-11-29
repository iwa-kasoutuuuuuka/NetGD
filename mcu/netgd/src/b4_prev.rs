//! `b4`: the persistent boot summary (`psload::b4::P_*`). A record of 32
//! words at `psload::b4::PREV_ADDR` (the last 128 bytes of SRAM1, section
//! `.b4keep`, NOLOAD), sealed with a CRC after every update. It survives an
//! MCU reset that keeps power (the HW run of 2026-11-29 §42 lost its RTT log
//! when a probe replug rebooted the MCU), so the next boot logs the last
//! run's outcome as `PF b4 prev` before anything else, and the host can read
//! it over SWD without RTT: `probe-rs read --chip ATSAM3U4E b32 0x20083F80
//! 32`, decoded by `psmodel.py --b4-prev`.
//!
//! Every update runs with interrupts off (the SysTick trip and the fault
//! paths write the end word too); one costs a CRC over 124 bytes (a few us).

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use defmt::{info, warn};
use psload::b4 as t;

#[used]
#[link_section = ".b4keep"]
static mut KEEP: [u32; t::P_NW] = [0; t::P_NW];
/// The record is ours (its address is `PREV_ADDR`, `boot` ran).
static ON: AtomicBool = AtomicBool::new(false);

fn rec() -> *mut [u32; t::P_NW] {
    core::ptr::addr_of_mut!(KEEP)
}

fn load() -> [u32; t::P_NW] {
    let p = rec() as *const u32;
    let mut w = [0u32; t::P_NW];
    for (i, x) in w.iter_mut().enumerate() {
        *x = unsafe { core::ptr::read_volatile(p.add(i)) };
    }
    w
}
fn store(w: &[u32; t::P_NW]) {
    let p = rec() as *mut u32;
    for (i, &x) in w.iter().enumerate() {
        unsafe { core::ptr::write_volatile(p.add(i), x) };
    }
}

/// Change the record (any context): `f`, then the CRC.
#[inline(never)]
pub fn with(f: impl FnOnce(&mut [u32; t::P_NW])) {
    if !ON.load(Relaxed) {
        return;
    }
    cortex_m::interrupt::free(|_| {
        let mut w = load();
        f(&mut w);
        w[t::P_T_LAST] = super::ms();
        t::prev_seal(&mut w);
        store(&w);
    });
}

const RSTC_SR: u32 = 0x400E_1204;

/// At boot, first: the previous record logged, a new one started.
pub fn boot(gpbr4: u32, gpbr5: u32) {
    let at = rec() as u32;
    let rstc = unsafe { core::ptr::read_volatile(RSTC_SR as *const u32) };
    if at != t::PREV_ADDR {
        warn!("PF b4 prev at=0x{=u32:08x} (not 0x{=u32:08x}: the record is off)", at, t::PREV_ADDR);
        return;
    }
    let old = load();
    let (magic, crc) = t::prev_check(&old);
    if magic {
        info!(
            "PF b4 prev crc={=bool} boot={=u32} rstc=0x{=u32:08x} phase=0x{=u32:04x} end=0x{=u32:08x} disc=0x{=u32:06x} ncmd={=u32} reads={=u32}/{=u32} sec={=u32} fad0={=u32} fadl={=u32} cntl={=u32} t_up={=u32} t_rd0={=u32} t_big={=u32} t_last={=u32}",
            crc,
            old[t::P_BOOT],
            old[t::P_RSTC],
            old[t::P_PHASE],
            old[t::P_END],
            old[t::P_DISC],
            old[t::P_NCMD],
            old[t::P_NREAD_OK],
            old[t::P_NREAD],
            old[t::P_NSEC],
            old[t::P_FAD0],
            old[t::P_FADL],
            old[t::P_CNTL],
            old[t::P_T_UP],
            old[t::P_T_RD0],
            old[t::P_T_BIG],
            old[t::P_T_LAST]
        );
        info!("PF b4 prev w={=[?]}", &old[..]);
    } else {
        info!("PF b4 prev none (power-on or not a B4 record) rstc=0x{=u32:08x}", rstc);
    }
    let w = t::prev_new(&old, rstc, gpbr4, gpbr5);
    store(&w);
    ON.store(true, Relaxed);
    info!("PF b4 prev new boot={=u32} rstc=0x{=u32:08x} at=0x{=u32:08x}", w[t::P_BOOT], rstc, at);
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
