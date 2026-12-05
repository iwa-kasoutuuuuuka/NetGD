//! `b4` (boot stage B4): the MCU bus to v55p, all through the SMC (NCS3).
//!
//! The harness (B3) bit-banged every register access and used the SMC only
//! for the FIFO pushes; v55p's MCU port is the SMC-ready one (fpga/v55p-ep2c5
//! README §2.1, tb_v55p at the recommended timing), so B4 keeps the bus pins
//! on the SMC from the set-up to the stop. Everything else follows the
//! harness and B1 (`b1.rs` `bus`):
//!
//! - PA26 (N8, wrapper select) and PA30 (MCU_RSTn, the core's reset) are
//!   push-pull (run6c1 on): PA26 low = wrapper mode (g1gate_p's map and
//!   commands, the core sees no CS), high = core mode; PA30 low = core in
//!   reset.
//! - PA28 (R14, g1gate's master enable) is only ever pulled low (latch 0,
//!   open drain) or released (input; the pull-ups take it high). Released
//!   FIRST on every exit ([`quiesce`]): every G1 output is then off in the
//!   FPGA, combinationally, before anything else moves.
//! - PA21 = PCK0 (MCK / 2 = 48 MHz), the FPGA's H16.
//! - PA22 (MCU_IRQn) is never touched (an input; B4 polls slot 0).
//!
//! Every access is guarded by the mode it needs and an allow list (a read at
//! 0x40.. in wrapper mode is a g1gate command); a guard miss stops the
//! service (`AB_GUARD`). The tick hook, panic, HardFault and every stop call
//! [`quiesce`] then [`release_all`] (`super::fpga_off`).

use super::{cyc, pio, tripped};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use embassy_atsam3::pac;
use psload::b1 as b1t;
use psload::b4 as t;
use psload::run4;
use psload::run6 as r6;
use psload::sweep11 as s11;

pub const MODE_WRAP: u8 = 0;
pub const MODE_CORE: u8 = 1;

const PA21: u32 = 1 << (s11::PA21_PIN % 32);
const WRAP: u32 = 1 << (run4::WRAP_PIN % 32);
const RST: u32 = 1 << (run4::CORE_RST_PIN % 32);
const R14: u32 = 1 << (run4::MASTER_PIN % 32);
const IRQ: u32 = 1 << (r6::IRQ_PIN % 32);
const _: () = assert!(
    s11::PA21_PIN / 32 == 0
        && run4::WRAP_PIN / 32 == 0
        && run4::CORE_RST_PIN / 32 == 0
        && run4::MASTER_PIN / 32 == 0
        && r6::IRQ_PIN / 32 == 0
);
const _: () = assert!(WRAP == 1 << 26 && RST == 1 << 30 && R14 == 1 << 28 && PA21 == 1 << 21 && IRQ == 1 << 22);
const DM: u32 = s11::DATA_MASK[1];
/// Every line B4's bus may move: PIOA's four, the SMC set.
const LINES: [u32; 3] = [WRAP | RST | R14 | PA21, b1t::SMC_PIOB, b1t::SMC_PIOC];
const _: () = {
    // Never MCU_IRQn, a PS line, card detect or an HSMCI line on PIOA; never
    // CONF_DONE / nSTATUS on PIOB.
    assert!(LINES[0] & (IRQ | (1 << 23) | (1 << 24) | (1 << 25) | 0x1FA | (1 << 20)) == 0);
    assert!(LINES[1] & ((1 << 1) | (1 << 2)) == 0);
    assert!(DM & b1t::SMC_PIOB == DM);
};

const Z: AtomicU32 = AtomicU32::new(0);
static PSR: [AtomicU32; 3] = [Z; 3];
static OSR: [AtomicU32; 3] = [Z; 3];
static MDSR: [AtomicU32; 3] = [Z; 3];
static PUSR: [AtomicU32; 3] = [Z; 3];
static ODSR: [AtomicU32; 3] = [Z; 3];
static ABSR: [AtomicU32; 3] = [Z; 3];
static CAPTURED: AtomicBool = AtomicBool::new(false);
/// Some line may be away from its boot state.
static LIVE: AtomicBool = AtomicBool::new(false);
static SMC_ON: AtomicBool = AtomicBool::new(false);
static PCK_ON: AtomicBool = AtomicBool::new(false);
static DMA_ON: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU8 = AtomicU8::new(MODE_WRAP);

fn pmc() -> &'static pac::pmc::RegisterBlock {
    unsafe { &*pac::PMC::PTR }
}

/// The boot state of every bus line (before anything moves them). True if
/// each was a plain PIO input (PSR 1, OSR 0, MDSR 0).
pub fn capture_boot() -> bool {
    let mut plain = true;
    for port in 0..3 {
        let p = pio(port);
        let m = LINES[port];
        PSR[port].store(p.psr.read().bits() & m, Relaxed);
        OSR[port].store(p.osr.read().bits() & m, Relaxed);
        MDSR[port].store(p.mdsr.read().bits() & m, Relaxed);
        PUSR[port].store(p.pusr.read().bits() & m, Relaxed);
        ODSR[port].store(p.odsr.read().bits() & m, Relaxed);
        ABSR[port].store(p.absr.read().bits() & m, Relaxed);
        plain &= PSR[port].load(Relaxed) == m && OSR[port].load(Relaxed) == 0 && MDSR[port].load(Relaxed) == 0;
    }
    CAPTURED.store(plain, Relaxed);
    plain
}
pub fn boot_word(port: usize) -> (u32, u32, u32) {
    (PSR[port].load(Relaxed), OSR[port].load(Relaxed), MDSR[port].load(Relaxed))
}

// ---- the stop paths (any context, idempotent) ----------------------------------------------------

/// R14 released (input; high by the pull-ups): g1gate_p drives nothing on
/// G1 from here, and its group enables are gone. First in every exit.
#[inline(always)]
pub fn master_release() {
    unsafe { pio(0).odr.write_with_zero(|w| w.bits(R14)) }
}

/// The bus quiet, lines still ours: R14 released, the DMAC stopped, the
/// SMC's last access finished, the pins back to PIO (D inputs), PA30 low
/// (core in reset), PA26 low (wrapper mode).
#[inline(always)]
pub fn quiesce() {
    master_release();
    if !CAPTURED.load(Relaxed) || !LIVE.load(Relaxed) {
        return;
    }
    cortex_m::interrupt::free(|_| {
        if DMA_ON.load(Relaxed) {
            unsafe { (*pac::DMAC::PTR).chdr.write_with_zero(|w| w.bits(1)) };
        }
        if SMC_ON.swap(false, Relaxed) {
            cortex_m::asm::dsb();
            // Word 0: the wrapper ID or the core's HW_INFO, no side effect;
            // it completes after every earlier SMC access.
            let _ = unsafe { core::ptr::read_volatile(embassy_atsam3::smc::FPGA_BASE as *const u16) };
            cortex_m::asm::dsb();
            unsafe {
                pio(1).odr.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
                pio(2).odr.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
                pio(1).puer.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
                pio(2).puer.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
                pio(1).per.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
                pio(2).per.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
            }
        }
        unsafe { pio(0).codr.write_with_zero(|w| w.bits(WRAP | RST)) };
        MODE.store(MODE_WRAP, Relaxed);
    })
}

/// Every line back to its boot state (after nCONFIG is low): outputs off
/// first, then latch / multi-drive / pull-up / ABSR as at boot, PCK0 off.
#[inline(always)]
pub fn release_all() {
    master_release();
    if !CAPTURED.load(Relaxed) || !LIVE.load(Relaxed) {
        return;
    }
    quiesce();
    for port in 0..3 {
        let p = pio(port);
        let m = LINES[port];
        unsafe {
            p.odr.write_with_zero(|w| w.bits(m));
            p.per.write_with_zero(|w| w.bits(m));
            let o = ODSR[port].load(Relaxed);
            p.sodr.write_with_zero(|w| w.bits(o & m));
            p.codr.write_with_zero(|w| w.bits(!o & m));
            let md = MDSR[port].load(Relaxed);
            p.mder.write_with_zero(|w| w.bits(md & m));
            p.mddr.write_with_zero(|w| w.bits(!md & m));
            let pu = PUSR[port].load(Relaxed);
            p.pudr.write_with_zero(|w| w.bits(pu & m));
            p.puer.write_with_zero(|w| w.bits(!pu & m));
            let ab = p.absr.read().bits();
            p.absr.write_with_zero(|w| w.bits(ab & !m | ABSR[port].load(Relaxed)));
        }
    }
    if PCK_ON.swap(false, Relaxed) {
        unsafe { pmc().pmc_scdr.write_with_zero(|w| w.pck0().set_bit()) };
    }
    LIVE.store(false, Relaxed);
}

// ---- set-up -------------------------------------------------------------------------------------

/// The lines as B4 runs them (FPGA configured, nothing enabled yet): R14
/// open drain released, PA26 / PA30 push-pull low (wrapper mode, core in
/// reset), the SMC (NCS3 at `regs`) on the bus pins, the DMAC up. False if
/// tripped or the boot state was not plain.
pub fn setup(regs: &t::SmcRegs) -> bool {
    cortex_m::interrupt::free(|_| {
        if tripped() || !CAPTURED.load(Relaxed) {
            return false;
        }
        LIVE.store(true, Relaxed);
        unsafe {
            let a = pio(0);
            // R14: latch 0, open drain, pull-up, output off.
            a.odr.write_with_zero(|w| w.bits(R14));
            a.codr.write_with_zero(|w| w.bits(R14));
            a.mder.write_with_zero(|w| w.bits(R14));
            a.puer.write_with_zero(|w| w.bits(R14));
            a.per.write_with_zero(|w| w.bits(R14));
            // PA26 / PA30: push-pull low.
            a.codr.write_with_zero(|w| w.bits(WRAP | RST));
            a.mddr.write_with_zero(|w| w.bits(WRAP | RST));
            a.per.write_with_zero(|w| w.bits(WRAP | RST));
            a.oer.write_with_zero(|w| w.bits(WRAP | RST));
            // The SMC: PID 9 clock (init set it; idempotent), NCS3 timing.
            (*pac::PMC::PTR).pmc_pcer0.write_with_zero(|w| w.bits(1 << 9));
            let smc = &*pac::SMC::PTR;
            smc.setup3.write(|w| w.bits(regs.setup));
            smc.pulse3.write(|w| w.bits(regs.pulse));
            smc.cycle3.write(|w| w.bits(regs.cycle));
            smc.mode3.write(|w| w.bits(regs.mode));
            // The pins to the SMC: D released and multi-drive off first (it
            // applies to peripheral-driven pins too); D15 / NBS0 / A1 on
            // peripheral B, the rest on A. v55p drives MCU_DATA only while
            // the raw NCS3 and NRD are low.
            let b = pio(1);
            b.odr.write_with_zero(|w| w.bits(DM));
            b.mddr.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
            b.pudr.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
            let ab = b.absr.read().bits();
            b.absr.write_with_zero(|w| w.bits(ab & !b1t::SMC_PIOB | b1t::SMC_PIOB_B));
            let c = pio(2);
            c.mddr.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
            c.pudr.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
            let ac = c.absr.read().bits();
            c.absr.write_with_zero(|w| w.bits(ac & !b1t::SMC_PIOC));
            SMC_ON.store(true, Relaxed);
            b.pdr.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
            c.pdr.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
            embassy_atsam3::dmac::init();
        }
        DMA_ON.store(true, Relaxed);
        MODE.store(MODE_WRAP, Relaxed);
        true
    })
}

/// PCK0 = MCK / 2 (48 MHz) on PA21 (peripheral B): the FPGA's H16.
pub fn pck0_on() -> bool {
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
        if !ok || tripped() || !LIVE.load(Relaxed) {
            return;
        }
        unsafe {
            p.pmc_scer.write_with_zero(|w| w.pck0().set_bit());
            let a = pio(0);
            a.odr.write_with_zero(|w| w.bits(PA21));
            let ab = a.absr.read().bits();
            a.absr.write_with_zero(|w| w.bits(ab | PA21));
            a.mddr.write_with_zero(|w| w.bits(PA21));
            a.pdr.write_with_zero(|w| w.bits(PA21));
        }
        PCK_ON.store(true, Relaxed);
    });
    PCK_ON.load(Relaxed)
}

/// R14 low (g1gate_p's master enable). False if tripped.
pub fn master_low() -> bool {
    cortex_m::interrupt::free(|_| {
        if tripped() || !LIVE.load(Relaxed) {
            return false;
        }
        unsafe { pio(0).oer.write_with_zero(|w| w.bits(R14)) };
        true
    })
}

/// PA30 high: the core leaves reset (with core_run).
pub fn core_release() -> bool {
    cortex_m::interrupt::free(|_| {
        if tripped() || !LIVE.load(Relaxed) {
            return false;
        }
        unsafe { pio(0).sodr.write_with_zero(|w| w.bits(RST)) };
        true
    })
}

/// MCU_IRQn (PA22) high: no request (or not driven).
#[allow(dead_code)]
pub fn irq_high() -> bool {
    pio(0).pdsr.read().bits() & IRQ != 0
}

// ---- the guard and the modes --------------------------------------------------------------------

pub fn mode() -> u8 {
    MODE.load(Relaxed)
}

/// Wrapper commands B4 may issue: 0xB2 release, 0xB3 clear, 0xB4 core_run,
/// 0xB8 groups off, 0xB9 INTRQ, 0xBA DMARQ, 0xBC / 0xBD DATA; B6: 0xBE
/// (group 6, the five audio balls: at the first accepted CD_PLAY). Never
/// 0xB0 / 0xB1 / 0xBB (IORDY) or the old engine's 0x40..0xAF / 0xC0..
/// (no-ops in g1gate_p, still refused).
pub const fn cmd_ok(a: u8) -> bool {
    matches!(a, 0xB2 | 0xB3 | 0xB4 | 0xB8 | 0xB9 | 0xBA | 0xBC | 0xBD | psload::cdda::C_AUDIO_ON)
}
/// Core slots B4 reads (dev0 0..=27, dev1's HW / ID; B6: the CD-DA block's
/// status 29 and FIFO level 30).
const fn core_read_ok(a: u8) -> bool {
    a <= 27
        || a == psload::cdda::SL_CTRL
        || a == psload::cdda::SL_LEVEL
        || a == psload::cdda::SL_FMT
        || a == r6::DEV1
        || a == r6::DEV1_ID
}
/// R215: device 1's slots (0x80..) may be read and written only while the
/// SD write session is armed (`b4_sdw.rs`); outside it the guard refuses
/// them as before (device 1 is never touched by the GD-ROM service).
static DEV1_OPEN: AtomicBool = AtomicBool::new(false);
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
pub fn dev1_open(on: bool) {
    DEV1_OPEN.store(on, Relaxed);
}
/// Device 1's slots the session reads (HW, STATUS, DEVICE, ERROR, the task
/// file 4..8, the FIFO levels, ID, INTRQ, XFER) and writes (HW, STATUS,
/// ERROR, FIFO push, INTRQ, XFER).
const fn dev1_read_ok(a: u8) -> bool {
    matches!(a, 0x80..=0x88 | 0x8A..=0x8D | 0x93)
}
const fn dev1_write_ok(a: u8) -> bool {
    matches!(a, 0x80 | 0x81 | 0x83 | 0x89 | 0x8D | 0x93)
}
#[inline(always)]
fn dev1_ok(a: u8, write: bool) -> bool {
    super::SDW && DEV1_OPEN.load(Relaxed) && if write { dev1_write_ok(a) } else { dev1_read_ok(a) }
}

/// Core slots B4 writes: HW (acks, RESET_SEEN clear), STATUS, ERROR, IRR,
/// SECNR / byte count low, LBA_HIGH / byte count high, FIFO, INTRQ, XFER;
/// B6: the CD-DA block's control 29 and sample push 31; b6v4: its serial
/// format 33 (v55q).
const fn core_write_ok(a: u8) -> bool {
    matches!(a, 0 | 1 | 3 | 5 | 6 | 7 | 9 | 13 | 19 | 29 | 31 | 33)
}
const _: () = assert!(
    psload::cdda::SL_CTRL == 29 && psload::cdda::SL_PUSH == 31 && psload::cdda::SL_LEVEL == 30 && psload::cdda::SL_FMT == 33
);
const _: () = assert!(core_read_ok(psload::cdda::SL_FMT) && core_write_ok(psload::cdda::SL_FMT));

#[inline(always)]
fn live() -> Result<(), u8> {
    if tripped() || !LIVE.load(Relaxed) || !SMC_ON.load(Relaxed) {
        Err(t::AB_TRIP)
    } else {
        Ok(())
    }
}

#[inline(always)]
fn smc_rd(a: u8) -> u16 {
    unsafe { core::ptr::read_volatile((embassy_atsam3::smc::FPGA_BASE as *const u16).add(a as usize)) }
}
#[inline(always)]
fn smc_wr(a: u8, v: u16) {
    unsafe { core::ptr::write_volatile((embassy_atsam3::smc::FPGA_BASE as *mut u16).add(a as usize), v) }
}

/// B5: a register read that never agreed, or a mode switch that did not
/// read back (`AB_MODE`): kept in the boot record (`P_MODEERR`) so a HW stop
/// says where (HW run 64 stopped with ab 5 at 90.4 s, cause unknown; b6v6:
/// most likely a live slot read with `crd`, see `psload::b4::crd_mask`).
fn mode_err(site: u32, a: u8, v: u16) -> u8 {
    mode_err_word(t::modeerr_word(site, a, v))
}
/// b6v7: an ab 5 stop whose cause word was made elsewhere
/// (`psload::b4::health_modeerr`, `up_id_check`, `up_ready_modeerr`).
pub fn mode_err_word(w: u32) -> u8 {
    super::prev::set(t::P_MODEERR, w);
    t::AB_MODE
}
/// Reads of one register until two in a row agree on `m`
/// (`psload::b4::agree_by`, `AGREE_TRIES`).
#[inline(always)]
fn agree(a: u8, m: u16) -> Option<u16> {
    t::agree_by(|| smc_rd(a), m, t::AGREE_TRIES)
}
/// A mode switch is retried this many times (each with the settle time)
/// before it stops with `AB_MODE`.
const SWITCH_TRIES: u32 = 3;

/// PA26 low, then 0x00 / 0x01 must read g1gate_p's ID / VERSION.
pub fn to_wrap() -> Result<(), u8> {
    let mut why = (0, 0, 0);
    for _ in 0..SWITCH_TRIES {
        live()?;
        cortex_m::asm::dsb();
        unsafe { pio(0).codr.write_with_zero(|w| w.bits(WRAP)) };
        MODE.store(MODE_WRAP, Relaxed);
        cortex_m::asm::delay(cyc(r6::MODE_SETTLE_US));
        match (agree(run4::W_ID, 0xFFFF), agree(run4::W_VER, 0xFFFF)) {
            (Some(id), Some(ver)) if id == run4::ID_WORD && ver == t::VERSION_P => return Ok(()),
            (Some(id), _) if id != run4::ID_WORD => why = (t::MS_WRAP_ID, run4::W_ID, id),
            (None, _) => why = (t::MS_WRAP_ID, run4::W_ID, smc_rd(run4::W_ID)),
            (_, v) => why = (t::MS_WRAP_VER, run4::W_VER, v.unwrap_or_else(|| smc_rd(run4::W_VER))),
        }
        cortex_m::asm::delay(cyc(r6::MODE_SETTLE_US));
    }
    Err(mode_err(why.0, why.1, why.2))
}

/// PA26 high, then slot 12 must read 0xC0DE.
pub fn to_core() -> Result<(), u8> {
    let mut last = 0;
    for _ in 0..SWITCH_TRIES {
        live()?;
        cortex_m::asm::dsb();
        unsafe { pio(0).sodr.write_with_zero(|w| w.bits(WRAP)) };
        MODE.store(MODE_CORE, Relaxed);
        cortex_m::asm::delay(cyc(r6::MODE_SETTLE_US));
        match agree(r6::SL_ID, 0xFFFF) {
            Some(r6::CORE_ID) => return Ok(()),
            Some(v) => last = v,
            None => last = smc_rd(r6::SL_ID),
        }
        cortex_m::asm::delay(cyc(r6::MODE_SETTLE_US));
    }
    Err(mode_err(t::MS_CORE_ID, r6::SL_ID, last))
}

/// A wrapper table read (below 0x40): two equal reads in a row.
#[allow(dead_code)]
pub fn wrd(a: u8) -> Result<u16, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_WRAP || a >= 0x40 {
        return Err(t::AB_GUARD);
    }
    agree(a, 0xFFFF).ok_or_else(|| mode_err(t::MS_WRD, a, smc_rd(a)))
}
/// A live wrapper read (counters, G1 levels): only the bits in `m` must
/// agree across two reads (m = 0: one value as is).
pub fn wlive(a: u8, m: u16) -> Result<u16, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_WRAP || a >= 0x40 {
        return Err(t::AB_GUARD);
    }
    if m == 0 {
        return Ok(smc_rd(a));
    }
    agree(a, m).ok_or_else(|| mode_err(t::MS_WLIVE, a, smc_rd(a)))
}
/// A wrapper command (a read at `a`), then 10 us (B1's gap).
pub fn cmd(a: u8) -> Result<(), u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_WRAP || !cmd_ok(a) {
        return Err(t::AB_GUARD);
    }
    let _ = smc_rd(a);
    cortex_m::asm::dsb();
    cortex_m::asm::delay(cyc(10));
    Ok(())
}
/// A core register read (never slot 9): two reads in a row equal on the
/// slot's stable bits (`psload::b4::crd_mask`; b6v6: slot 24's AltStatus
/// byte and slot 25 move with the host's polling and are not compared).
pub fn crd(a: u8) -> Result<u16, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !(core_read_ok(a) || dev1_ok(a, false)) || a == r6::SL_FIFO {
        return Err(t::AB_GUARD);
    }
    agree(a, t::crd_mask(a)).ok_or_else(|| mode_err(t::MS_CRD, a, smc_rd(a)))
}
/// b6v6: a FIFO level in a wait loop (`psload::b4::crd_is_level`: the host
/// or the audio clock moves it under the reads). None if no two reads in a
/// row agreed: not a stop (B4 / B5 stopped with ab 5), the caller reads
/// again; counted in the record (`P_MODEERR` = `MS_SOFT`).
pub fn crd_live(a: u8) -> Result<Option<u16>, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !t::crd_is_level(a) || !core_read_ok(a) {
        return Err(t::AB_GUARD);
    }
    let v = agree(a, 0xFFFF);
    if v.is_none() {
        super::prev::with(|w| w[t::P_MODEERR] = t::modeerr_soft(w[t::P_MODEERR], a));
    }
    Ok(v)
}
/// A live core read (the read FIFO level while Holly pops): None if no two
/// reads in four agreed (not a stop: read again).
pub fn level() -> Result<Option<u32>, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE {
        return Err(t::AB_GUARD);
    }
    let mut p = smc_rd(r6::SL_RLVL);
    for _ in 0..4 {
        let w = smc_rd(r6::SL_RLVL);
        if w == p {
            return Ok(Some(w as u32));
        }
        p = w;
    }
    Ok(None)
}
/// The one popping read (slot 9): once, never repeated.
pub fn cpop() -> Result<u16, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE {
        return Err(t::AB_GUARD);
    }
    Ok(smc_rd(r6::SL_FIFO))
}
/// R215: a device-1 FIFO level (0x8A / 0x8B) while the host moves it: None
/// if two reads in a row did not agree (read again; not a stop).
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
pub fn crd1_live(a: u8) -> Result<Option<u16>, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !(a == 0x8A || a == 0x8B) || !dev1_ok(a, false) {
        return Err(t::AB_GUARD);
    }
    Ok(agree(a, 0xFFFF))
}
/// R215: one pop of device 1's write FIFO (slot 0x89), never repeated.
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
#[inline(always)]
pub fn cpop1() -> Result<u16, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !super::SDW || !DEV1_OPEN.load(Relaxed) {
        return Err(t::AB_GUARD);
    }
    Ok(smc_rd(0x89))
}
/// A core register write.
pub fn cwr(a: u8, v: u16) -> Result<(), u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !(core_write_ok(a) || dev1_ok(a, true)) {
        return Err(t::AB_GUARD);
    }
    smc_wr(a, v);
    cortex_m::asm::dsb();
    Ok(())
}

// ---- the DMAC (channel 0) -----------------------------------------------------------------------

/// Longest one piece may take (510 words at 167 ns is 85 us).
const PIECE_MAX: u32 = bootcore::part::MCK_HZ / 100;
fn dma_idle() -> bool {
    let c0 = super::dwt::now();
    while embassy_atsam3::dmac::busy() {
        if tripped() || super::dwt::now().wrapping_sub(c0) > PIECE_MAX {
            unsafe { (*pac::DMAC::PTR).chdr.write_with_zero(|w| w.bits(1)) };
            return false;
        }
    }
    true
}

/// `src` pushed to core slot 9 by the DMAC through the SMC (core mode, DMA
/// off: the caller checks the level after). False: tripped, or a piece did
/// not finish.
#[inline(always)]
pub fn push(src: &[u16]) -> Result<bool, u8> {
    push_to(r6::SL_FIFO, src, |_| {})
}
/// R223: [`push`], with `f` called on each piece once the DMAC has started
/// moving it (the CPU's time while the DMAC works: `NETGD_B8_RD=v7`'s CRC).
/// `f` only reads the piece; the piece's end is waited for after it.
#[inline(always)]
pub fn push_with(src: &[u16], f: impl FnMut(&[u16])) -> Result<bool, u8> {
    push_to(r6::SL_FIFO, src, f)
}
/// R215: the same into device 1's read FIFO (slot 0x89), session only.
#[cfg_attr(not(feature = "resident"), allow(dead_code))]
pub fn push1(src: &[u16]) -> Result<bool, u8> {
    if !dev1_ok(0x89, true) {
        return Err(t::AB_GUARD);
    }
    push_to(0x89, src, |_| {})
}
#[inline(always)]
fn push_to(slot: u8, src: &[u16], mut f: impl FnMut(&[u16])) -> Result<bool, u8> {
    live()?;
    if MODE.load(Relaxed) != MODE_CORE || !DMA_ON.load(Relaxed) {
        return Err(t::AB_GUARD);
    }
    let dst = unsafe { (embassy_atsam3::smc::FPGA_BASE as *mut u16).add(slot as usize) };
    let mut i = 0usize;
    while i < src.len() {
        let n = (src.len() - i).min(psload::run6h::DMAC_PIECE as usize);
        if !dma_idle() {
            return Ok(false);
        }
        unsafe { embassy_atsam3::dmac::push_halfwords(src[i..].as_ptr(), dst, n as u32) };
        f(&src[i..i + n]);
        if !dma_idle() {
            return Ok(false);
        }
        i += n;
    }
    cortex_m::asm::dsb();
    Ok(true)
}
