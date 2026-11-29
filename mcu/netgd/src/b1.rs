//! `ps-b1`: boot phase B1 on the GDEMU 6.0 (`docs/research/ag16k-b1-plan.md`,
//! pure part `psload::b1`). NOT a NetGD firmware: a one-shot test, armed by
//! the host like every harness build (GPBR3 = `PFGO`, GPBR2 = the variant).
//!
//! (a) SD over the HSMCI (PA3..PA8; PA1 card detect, read only): CID / CSD,
//!     FAT32 (`fat.rs`), the root directory, `NETGD.BIT` (must be the v55s
//!     image: length, POSIX cksum, CRC-32; a CRC per 512-byte sector is kept)
//!     and the first raw sectors of the first tracks of the GDI in `01/`. The
//!     card is only read: CMD17 single-block reads, no write command exists
//!     in this build's call graph.
//! (b) the v55s image PS-loaded from the card at the speeds of
//!     `psload::b1::STAGE_NOPS`, one full harness load per stage
//!     (`psload::sweep10::load_measure`: guarded handshake, CONF_DONE at the
//!     predicted clock, the rest of the file, 512 extra clocks, nCONFIG low
//!     after). Every byte comes from a sector whose CRC matched the check
//!     pass before it is clocked out; a mismatch or a read error ends the
//!     stream (`Decode`).
//! (c) one more load at the fastest passing stage; in its hold the MCU bus:
//!     g1gate's words, core_run (0xB4), the core (ID, slot-4 write test, read
//!     FIFO pushes and level), bit-banged first (the harness's way), then
//!     through the SMC at `psload::b1::SMC` (CPU and DMAC), compared; a
//!     mismatch stops the SMC (fallback: bit-banged again). No g1gate group
//!     command is ever issued and R14 (PA28) is never touched (it stays an
//!     input; its pull-up keeps g1gate's master released, so no G1 output
//!     can be enabled whatever the FPGA does).
//!
//! Safety, as the harness (`pinfind.rs`): nothing is driven before the arm is
//! consumed; nCONFIG only sinks; DCLK / DATA0 are outputs only inside a
//! guarded load; a SysTick deadline, panic, HardFault and the default
//! handler release the bus and sink nCONFIG (`fpga_off`). Logged as
//! `PF b1 ...` lines, read by `tools/pinfind/psmodel.py --b1`. Not run on
//! hardware.

use crate::{cyclone, fat, sdcard};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed, Ordering::SeqCst};
use defmt::{error, info, warn};
use embassy_atsam3::{hsmci, pac};
use embassy_time::Instant;
use embedded_sdmmc::ShortFileName;
use fatmap::extent::Extent;
use heapless::Vec;
use psload::b1 as t;
use psload::guarded::{self, GuardedPsPins, ARM_MAGIC, RAN_MAGIC};
use psload::sweep8::{LinePins, L_CONF_DONE, L_NSTATUS};
use psload::{PsPins, PsSource};

const MCK_HZ: u32 = bootcore::part::MCK_HZ;
const _: () = assert!(MCK_HZ / 1_000_000 == t::MCK_MHZ, "psload::b1's SMC ns assume this MCK");
const fn cyc(ns: u32) -> u32 {
    (ns as u64 * (MCK_HZ / 1_000_000) as u64 / 1_000) as u32
}

const GPBR3: *mut u32 = 0x400E_129C as *mut u32;
const GPBR2: *mut u32 = t::VARIANT_ADDR as *mut u32;
const _: () = assert!(ARM_MAGIC == 0x4F47_4650 && RAN_MAGIC == 0x4E52_4650);

const NCONFIG_BIT: u32 = 1 << 25; // PA25
const DATA0_BIT: u32 = 1 << 23; // PA23
const DCLK_BIT: u32 = 1 << 24; // PA24
const CONF_DONE_BIT: u32 = 1 << 1; // PB1
const NSTATUS_BIT: u32 = 1 << 2; // PB2
const CD_BIT: u32 = 1 << 1; // PA1, card detect (read only)

/// The arm was used up (GPBR3 = PFRN): drives allowed.
static RUN_ARMED: AtomicBool = AtomicBool::new(false);
/// nCONFIG may be sunk by the fault paths.
static NCONFIG_ARMED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU32 = AtomicU32::new(0);
static DEADLINE: AtomicU32 = AtomicU32::new(u32::MAX);
static RUN_END: AtomicU32 = AtomicU32::new(u32::MAX);
static TRIPPED: AtomicBool = AtomicBool::new(false);
/// DWT cycles: the PS stream's start, SD reads during it, at CONF_DONE.
static S_C0: AtomicU32 = AtomicU32::new(0);
static S_RD: AtomicU32 = AtomicU32::new(0);
static S_DONE: AtomicU32 = AtomicU32::new(0);
static S_RD_DONE: AtomicU32 = AtomicU32::new(0);

fn pio(port: usize) -> &'static pac::pioa::RegisterBlock {
    unsafe {
        match port {
            0 => &*pac::PIOA::PTR,
            1 => &*pac::PIOB::PTR,
            _ => &*pac::PIOC::PTR,
        }
    }
}

// ---- time ---------------------------------------------------------------------------------------

mod dwt {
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

fn us_of(c: u32) -> u32 {
    c / (MCK_HZ / 1_000_000)
}
/// Words a second for `n` words in `c` cycles.
fn wps(n: u32, c: u32) -> u32 {
    if c == 0 {
        0
    } else {
        (n as u64 * MCK_HZ as u64 / c as u64) as u32
    }
}

fn on_tick() {
    let t = TICKS.fetch_add(1, Relaxed).wrapping_add(1);
    if t >= DEADLINE.load(Relaxed) || t >= RUN_END.load(Relaxed) {
        fpga_off();
        TRIPPED.store(true, Relaxed);
    }
}
fn set_deadline_ms(ms: u32) {
    DEADLINE.store(TICKS.load(Relaxed).saturating_add(ms), Relaxed);
}
fn tripped() -> bool {
    TRIPPED.load(Relaxed)
}
fn wait_ms(ms: u32) {
    let t0 = Instant::now();
    while (Instant::now() - t0).as_millis() < ms as u64 {}
}

// ---- the PS lines -------------------------------------------------------------------------------

/// The five PS lines by register (any context, zero-sized), as the harness's
/// `RegPins` without its diagnostics.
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
    fn on_stream_start(&mut self) {
        S_RD.store(0, Relaxed);
        S_C0.store(dwt::now(), Relaxed);
    }
}

impl GuardedPsPins for Pins {
    #[inline(always)]
    fn tripped(&mut self) -> bool {
        tripped()
    }
    fn mark_run_started(&mut self) {
        if !RUN_ARMED.load(SeqCst) {
            halt("a load started without a consumed arm (GPBR3); not running", t::END_NOT_ARMED);
        }
        unsafe { core::ptr::write_volatile(GPBR3, RAN_MAGIC) };
        cortex_m::asm::dsb();
    }
    #[inline(always)]
    fn assert_nconfig(&mut self) {
        if !RUN_ARMED.load(Relaxed) {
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
            if tripped() || !RUN_ARMED.load(Relaxed) {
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

/// The five PS lines to PIO inputs with pull-up, latches 0, nothing driven.
fn ps_lines_to_input() {
    const A: u32 = NCONFIG_BIT | DCLK_BIT | DATA0_BIT;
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

// ---- fault paths --------------------------------------------------------------------------------

/// Every exit: the bus lines back to their boot state (SMC off, PCK0 off,
/// PA26 / PA30 inputs), then DCLK / DATA0 inputs and nCONFIG low if armed.
/// Any context, idempotent.
#[inline(never)]
pub fn fpga_off() {
    // The bus quiet first (DMAC off, the SMC's last write finished, the
    // pins back to PIO, PA30 low = core in reset, PA26 low), then DCLK /
    // DATA0 inputs and nCONFIG low, and only then the bus lines back to
    // their boot state (PA30 / PA26 pull-up inputs), so the core never
    // leaves reset while the FPGA is still configured.
    bus::quiesce();
    guarded::fault_release(&mut Pins, NCONFIG_ARMED.load(Relaxed));
    bus::release_all();
}

/// HSMCI was set up: the SD pins go back to PIO inputs at the end.
static SD_ON: AtomicBool = AtomicBool::new(false);
const SD_PINS: u32 = 0x1F8; // PA3..PA8


#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    fpga_off();
    cortex_m::interrupt::disable();
    match info.location() {
        Some(l) => error!("PF panic at {=str}:{=u32}; PS lines released", l.file(), l.line()),
        None => error!("PF panic; PS lines released"),
    }
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

#[cortex_m_rt::exception]
unsafe fn HardFault(_ef: &cortex_m_rt::ExceptionFrame) -> ! {
    fpga_off();
    loop {
        cortex_m::asm::wfi();
    }
}

/// Release everything and stop for good (RTT stays readable).
fn halt(why: &'static str, end: u8) -> ! {
    fpga_off();
    // The SD lines back to PIO inputs (pull-ups as HSMCI init left them).
    if SD_ON.swap(false, Relaxed) {
        unsafe {
            pio(0).odr.write_with_zero(|w| w.bits(SD_PINS));
            pio(0).per.write_with_zero(|w| w.bits(SD_PINS));
        }
    }
    let st = pio(1).pdsr.read().bits();
    info!(
        "PF b1 end why={=u8} tripped={=bool} ncfg_low={=bool} cd={=bool} ns={=bool} restored={=bool}",
        end,
        tripped(),
        NCONFIG_ARMED.load(Relaxed),
        st & CONF_DONE_BIT != 0,
        st & NSTATUS_BIT != 0,
        bus::all_restored()
    );
    if NCONFIG_ARMED.load(Relaxed) {
        error!("PF stop: {=str}. DCLK/DATA0 inputs, FPGA held in reset (nCONFIG low). Power off.", why);
    } else {
        error!("PF stop: {=str}. PA23/PA24/PA25 all inputs, nothing driven. Power off.", why);
    }
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

// ---- the run ------------------------------------------------------------------------------------

/// The whole B1 run. Called first thing in `main_task`; never returns.
pub async fn run() -> ! {
    ps_lines_to_input();
    info!(
        "PF b1 cfg len={=u32} ck={=u32} crc=0x{=u32:08x} done={=u32} tol={=u32} nstage={=u8} nsmc={=u8} sd_hz={=u32} limit_ms={=u32}",
        t::IMAGE.len as u32,
        t::IMAGE.cksum,
        t::IMAGE_CRC32,
        t::IMAGE.done_clk,
        t::DONE_TOL,
        t::NSTAGE as u8,
        t::NSMC as u8,
        t::SD_HZ,
        t::RUN_LIMIT_MS
    );
    // The arm: refuse with nothing driven (the SD lines included).
    let arm = unsafe { core::ptr::read_volatile(GPBR3) };
    if let Err(e) = guarded::arm_check(arm) {
        if Pins.conf_done_high() {
            error!("PF precheck: CONF_DONE (PB1) reads high: the FPGA may still be configured. Remove power now.");
        }
        error!("PF not armed (GPBR3=0x{=u32:08x}): write PFGO over SWD and reset", arm);
        let _ = e;
        halt("precheck: GPBR3 not armed; write PFGO (0x4F474650) to 0x400E129C over SWD and reset", t::END_NOT_ARMED);
    }
    let v = unsafe { core::ptr::read_volatile(GPBR2) };
    info!("PF var=0x{=u32:08x}", v);
    if !t::variant_ok(v) {
        halt("variant: GPBR2 (0x400E1298) holds unknown bits; write a known variant (0 = default) and reset", t::END_VARIANT);
    }
    unsafe { core::ptr::write_volatile(GPBR2, 0) };
    unsafe { core::ptr::write_volatile(GPBR3, RAN_MAGIC) };
    cortex_m::asm::dsb();
    let back = unsafe { core::ptr::read_volatile(GPBR3) };
    if back != RAN_MAGIC {
        halt("GPBR3 did not take PFRN; not running", t::END_NOT_ARMED);
    }
    RUN_ARMED.store(true, SeqCst);
    info!("PF armed: GPBR3 was PFGO, now PFRN (0x{=u32:08x}); one run", back);
    info!(
        "PF b1 var ps_max={=u8} sd_hz={=u32} smc_max={=u8} no_smc={=bool} ps_only={=bool} no_dmac={=bool}",
        t::var_ps_max(v) as u8,
        t::var_sd_hz(v),
        t::var_smc_max(v) as u8,
        v & t::VAR_NO_SMC != 0,
        v & t::VAR_PS_ONLY != 0,
        v & t::VAR_NO_DMAC != 0
    );

    embassy_atsam3::systick::set_tick_hook(on_tick);
    RUN_END.store(TICKS.load(Relaxed).saturating_add(t::RUN_LIMIT_MS), Relaxed);
    let l0 = Pins.lines();
    info!("PF b1 wait ms={=u32} lines={=u8}", t::PRE_WAIT_MS, l0);
    wait_ms(t::PRE_WAIT_MS);
    dwt::on();

    // (a)
    let mut card = sd_init(v).await;
    sd_part(&mut card);

    // (b)
    let best = ps_stages(&card, v);

    // (c)
    if v & t::VAR_PS_ONLY != 0 {
        halt("done (ps-only variant: no bus test)", t::END_OK);
    }
    bus_load(&card, best, v)
}

// ---- (a) the card -------------------------------------------------------------------------------

struct Card {
    geom: Option<fat::Geometry>,
    /// NETGD.BIT's runs on the card and the CRC of each of its sectors.
    ext: Vec<Extent, 16>,
    sec: [u32; t::SECTORS],
    size: u32,
}

async fn sd_init(v: u32) -> Card {
    let cd = pio(0).pdsr.read().bits() & CD_BIT != 0;
    info!("PF b1 cd pa1={=bool}", cd);
    SD_ON.store(true, Relaxed);
    unsafe { hsmci::init(MCK_HZ) };
    let t0 = Instant::now();
    let card = match sdcard::init().await {
        Ok(c) => c,
        Err(e) => {
            error!("PF b1 sd r={=u8} err={}", t::SD_INIT, e);
            halt("SD init failed", t::END_SD);
        }
    };
    let ms = (Instant::now() - t0).as_millis() as u32;
    let hc = card.capacity == sdcard::CardCapacity::HighCapacity;
    // 4-bit if ACMD6 went through (SDCR.SDCBUS = 2); only then the clock.
    let bus4 = unsafe { (*pac::HSMCI::ptr()).sdcr.read().bits() } >> 6 & 3 == 2;
    let hz = if bus4 { unsafe { hsmci::set_clock_hz(t::var_sd_hz(v)) } } else { 0 };
    info!(
        "PF b1 sd r={=u8} hc={=bool} rca=0x{=u16:04x} blocks={=u32} bus4={=bool} hz={=u32} ms={=u32} cid={=[?]} csd={=[?]}",
        if hc { t::SD_OK } else { t::SD_NOT_HC },
        hc,
        card.rca,
        card.size_blocks,
        bus4,
        hz,
        ms,
        &card.cid[..],
        &card.csd[..]
    );
    if !hc {
        // fat.rs and CMD17 here address blocks (SDHC / SDXC); an SDSC card
        // wants byte addresses.
        halt("SD: not an SDHC / SDXC card (block addressing)", t::END_SD);
    }
    Card { geom: None, ext: Vec::new(), sec: [0; t::SECTORS], size: 0 }
}

fn read_block(lba: u32, buf: &mut [u8; 512]) -> bool {
    unsafe { hsmci::read_block(lba, buf) }.is_ok()
}

/// The 8.3 name of a directory entry, trimmed ("NAME.EXT").
fn name83(e: &[u8], out: &mut [u8; 12]) -> usize {
    let mut n = 0;
    for &b in e[..8].iter().take_while(|&&b| b != b' ') {
        out[n] = b;
        n += 1;
    }
    if e[8] != b' ' {
        out[n] = b'.';
        n += 1;
        for &b in e[8..11].iter().take_while(|&&b| b != b' ') {
            out[n] = b;
            n += 1;
        }
    }
    n
}

/// Every 32-byte entry of the directory at `cluster`, until the end mark or
/// `f` returns false. Skips deleted entries, long-name pieces and labels.
fn walk_dir(g: &fat::Geometry, cluster: u32, mut f: impl FnMut(&[u8]) -> bool) -> bool {
    let mut buf = [0u8; 512];
    let mut fbuf = [0u8; 512];
    let mut cl = cluster;
    let mut cached = 0u32;
    let mut hops = 0;
    loop {
        hops += 1;
        if hops > g.dir_max_hops() {
            return false;
        }
        let Some(base) = g.cluster_lba(cl) else { return false };
        for b in 0..g.blocks_per_cluster {
            if !read_block(base + b, &mut buf) {
                return false;
            }
            for e in buf.chunks_exact(32) {
                match e[0] {
                    0x00 => return true,
                    0xE5 => continue,
                    _ => {}
                }
                if e[11] & 0x0F == 0x0F || e[11] & 0x08 != 0 {
                    continue;
                }
                if !f(e) {
                    return true;
                }
            }
        }
        match fat::fat_next(g, cl, &mut cached, &mut fbuf) {
            Ok(Some(n)) => cl = n,
            _ => return true,
        }
    }
}

fn entry_of(e: &[u8]) -> fat::Entry {
    let rd16 = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]) as u32;
    let mut short = [0u8; 11];
    short.copy_from_slice(&e[..11]);
    fat::Entry {
        first_cluster: rd16(0x14) << 16 | rd16(0x1A),
        size: u32::from_le_bytes([e[0x1C], e[0x1D], e[0x1E], e[0x1F]]),
        is_dir: e[11] & 0x10 != 0,
        short,
    }
}

/// `e`'s runs; a file too fragmented for 16 runs keeps its first cluster.
fn map(g: &fat::Geometry, e: &fat::Entry, out: &mut Vec<Extent, 16>) -> bool {
    out.clear();
    match fat::map_extents(g, e, out) {
        Ok(_) => true,
        Err(fat::MapError::PoolFull) => match g.cluster_lba(e.first_cluster) {
            Some(lba) => {
                let _ = out.push(Extent { lba, blocks: g.blocks_per_cluster });
                true
            }
            None => false,
        },
        Err(_) => false,
    }
}

fn sd_part(card: &mut Card) {
    let Some(g) = fat::probe() else {
        error!("PF b1 fat r=1 (no FAT32 volume on the card)");
        halt("SD: no FAT32 volume", t::END_FAT);
    };
    info!(
        "PF b1 fat r=0 fat={=u32} spf={=u32} data={=u32} spc={=u32} root={=u32} clusters={=u32}",
        g.fat_lba,
        g.sectors_per_fat,
        g.data_lba,
        g.blocks_per_cluster,
        g.root_cluster,
        g.clusters
    );
    // The root directory.
    let mut n = 0u32;
    let ok = walk_dir(&g, g.root_cluster, |e| {
        if (n as usize) < t::DIR_MAX {
            let mut s = [0u8; 12];
            let k = name83(e, &mut s);
            let en = entry_of(e);
            info!(
                "PF b1 dir i={=u32} name={=str} size={=u32} dir={=bool} attr=0x{=u8:02x}",
                n,
                core::str::from_utf8(&s[..k]).unwrap_or("?"),
                en.size,
                en.is_dir,
                e[11]
            );
        }
        n += 1;
        true
    });
    info!("PF b1 dirs n={=u32} ok={=bool}", n, ok);

    // NETGD.BIT: found, mapped, the image's length, cksum and CRC-32; one
    // CRC per sector for the loads.
    let mut buf = [0u8; 512];
    let name = ShortFileName::create_from_str("NETGD.BIT").unwrap();
    let Some(e) = fat::find_in_dir(&g, g.root_cluster, &name, &mut buf).filter(|e| !e.is_dir) else {
        info!("PF b1 bit found=false");
        halt("SD: no NETGD.BIT in the root (copy v55s.rbf there as NETGD.BIT)", t::END_NOFILE);
    };
    // The whole file must be mapped (no first-cluster fallback here).
    card.ext.clear();
    let mapped = fat::map_extents(&g, &e, &mut card.ext).is_ok();
    let mut ck = guarded::Cksum::new();
    let mut crc = t::CRC_INIT;
    let mut rd_ok = mapped && e.size as usize == t::IMAGE.len;
    let c0 = dwt::now();
    if rd_ok {
        for s in 0..t::SECTORS {
            let off = s as u32 * 512;
            let Some((lba, _, _)) = fat::locate(&card.ext, off) else {
                rd_ok = false;
                break;
            };
            if !read_block(lba, &mut buf) {
                rd_ok = false;
                break;
            }
            let len = (t::IMAGE.len - s * 512).min(512);
            for &b in &buf[..len] {
                ck.update(b);
            }
            crc = t::crc32_update(crc, &buf[..len]);
            card.sec[s] = t::crc32(&buf[..len]);
        }
    }
    let us = us_of(dwt::now().wrapping_sub(c0));
    let (ckv, crcv) = (ck.finish(), t::crc32_finish(crc));
    let ok = rd_ok && ckv == t::IMAGE.cksum && crcv == t::IMAGE_CRC32;
    info!(
        "PF b1 bit found=true size={=u32} ext={=u8} mapped={=bool} read={=bool} ck={=u32} crc=0x{=u32:08x} us={=u32} ok={=bool}",
        e.size,
        card.ext.len() as u8,
        mapped,
        rd_ok,
        ckv,
        crcv,
        us,
        ok
    );
    if !ok {
        halt("SD: NETGD.BIT is not the v55s image (length / cksum / CRC-32); nothing loaded", t::END_IMAGE);
    }
    card.size = e.size;

    // The read rate: NETGD.BIT's sectors over and over, one CMD17 each.
    let c0 = dwt::now();
    let mut nrd = 0u32;
    let mut bad = 0u32;
    while nrd < t::RATE_BLOCKS {
        let s = nrd as usize % t::SECTORS;
        let (lba, _, _) = fat::locate(&card.ext, s as u32 * 512).unwrap_or((0, 0, 0));
        if !read_block(lba, &mut buf) {
            bad += 1;
        } else if s + 1 < t::SECTORS && t::crc32(&buf) != card.sec[s] {
            bad += 1;
        }
        nrd += 1;
    }
    let us = us_of(dwt::now().wrapping_sub(c0)).max(1);
    info!(
        "PF b1 rate blocks={=u32} us={=u32} kbs={=u32} bad={=u32}",
        nrd,
        us,
        (nrd as u64 * 512 * 1000 / us as u64) as u32,
        bad
    );

    gdi_part(&g);
    card.geom = Some(g);
}

/// The first tracks of the GDI in folder 01 (best effort: nothing here
/// stops the run).
struct Sink {
    n: u8,
    t: Vec<discimg::TrackDesc, { t::NTRK }>,
}
impl discimg::TrackSink for Sink {
    type Error = ();
    fn clear(&mut self) {
        self.n = 0;
        self.t.clear();
    }
    fn push(&mut self, d: &discimg::TrackDesc) -> Result<(), ()> {
        self.n = self.n.saturating_add(1);
        let _ = self.t.push(d.clone());
        Ok(())
    }
}

fn gdi_part(g: &fat::Geometry) {
    let mut buf = [0u8; 512];
    let folder = ShortFileName::create_from_str(t::GDI_FOLDER).unwrap();
    let Some(d) = fat::find_in_dir(g, g.root_cluster, &folder, &mut buf).filter(|e| e.is_dir) else {
        info!("PF b1 gdi r=1 (no folder 01)");
        return;
    };
    let dcl = d.first_cluster;
    let mut gdi: Option<fat::Entry> = None;
    let mut cdi: Option<fat::Entry> = None;
    walk_dir(g, dcl, |e| {
        if e[11] & 0x10 == 0 && e[8..11].eq_ignore_ascii_case(b"GDI") {
            gdi = Some(entry_of(e));
            return false;
        }
        if cdi.is_none() && e[11] & 0x10 == 0 && e[8..11].eq_ignore_ascii_case(b"CDI") {
            cdi = Some(entry_of(e));
        }
        true
    });
    let Some(ge) = gdi else {
        info!("PF b1 gdi r=2 (no .GDI in 01)");
        if let Some(ce) = cdi {
            cdi_head(g, &ce);
        }
        return;
    };
    let mut nm = [0u8; 12];
    let k = name83(&ge.short, &mut nm);
    let mut ext: Vec<Extent, 16> = Vec::new();
    let mut text = [0u8; t::GDI_MAX_BYTES];
    let len = (ge.size as usize).min(t::GDI_MAX_BYTES);
    let mut ok = ge.size as usize <= t::GDI_MAX_BYTES && map(g, &ge, &mut ext);
    let mut off = 0;
    while ok && off < len {
        match fat::locate(&ext, off as u32) {
            Some((lba, _, _)) if read_block(lba, &mut buf) => {
                let m = (len - off).min(512);
                text[off..off + m].copy_from_slice(&buf[..m]);
                off += m;
            }
            _ => ok = false,
        }
    }
    let mut sink = Sink { n: 0, t: Vec::new() };
    let parsed = ok && discimg::gdi::parse(&text[..len], &mut sink).is_ok();
    info!(
        "PF b1 gdi r={=u8} name={=str} size={=u32} crc=0x{=u32:08x} ntrk={=u8}",
        if parsed { 0 } else { 3 },
        core::str::from_utf8(&nm[..k]).unwrap_or("?"),
        ge.size,
        if ok { t::crc32(&text[..len]) } else { 0 },
        sink.n
    );
    if !parsed {
        return;
    }
    for d in sink.t.iter() {
        track(g, dcl, d);
    }
}

/// No GDI in 01: the first `CDI_BLOCKS` blocks of the folder's CDI (one
/// CRC-32 over them; the CDI's own layout is not parsed). Read only.
fn cdi_head(g: &fat::Geometry, e: &fat::Entry) {
    let mut buf = [0u8; 512];
    let mut nm = [0u8; 12];
    let k = name83(&e.short, &mut nm);
    let mut ext: Vec<Extent, 16> = Vec::new();
    let n = (e.size / 512).min(t::CDI_BLOCKS);
    let mut ok = map(g, e, &mut ext);
    let mut c = t::CRC_INIT;
    let mut i = 0;
    while ok && i < n {
        match fat::locate(&ext, i * 512) {
            Some((lba, _, _)) if read_block(lba, &mut buf) => c = t::crc32_update(c, &buf),
            _ => ok = false,
        }
        i += 1;
    }
    info!(
        "PF b1 cdi r={=u8} name={=str} size={=u32} blocks={=u32} crc=0x{=u32:08x}",
        if ok { 0 } else { 1 },
        core::str::from_utf8(&nm[..k]).unwrap_or("?"),
        e.size,
        n,
        if ok { t::crc32_finish(c) } else { 0 }
    );
}

/// One track: its file, then the CRC-32 of each of its first raw sectors.
fn track(g: &fat::Geometry, dcl: u32, d: &discimg::TrackDesc) {
    let mut buf = [0u8; 512];
    let name = d.filename.as_str();
    let short = if name.is_ascii() { ShortFileName::create_from_str(name).ok() } else { None };
    let e = short
        .and_then(|s| fat::find_in_dir(g, dcl, &s, &mut buf))
        .or_else(|| fat::lookup(g, dcl, &fat::Key::Long(name), &mut buf))
        .filter(|e| !e.is_dir);
    let mut ext: Vec<Extent, 16> = Vec::new();
    let mapped = e.as_ref().map_or(false, |e| map(g, e, &mut ext));
    info!(
        "PF b1 trk n={=u8} lba={=u32} ctrl={=u8} ss={=u16} found={=bool} size={=u32} ext={=u8} file={=str}",
        d.number,
        d.start_lba,
        d.ctrl,
        d.sector_size,
        e.is_some(),
        e.map_or(0, |e| e.size),
        ext.len() as u8,
        name
    );
    let Some(e) = e else { return };
    if !mapped {
        return;
    }
    let ss = d.sector_size as u32;
    let mut cached = u32::MAX;
    for i in 0..t::TRK_SECTORS {
        let start = i * ss;
        if start + ss > e.size {
            break;
        }
        let mut c = t::CRC_INIT;
        let mut off = start;
        let mut fail = false;
        while off < start + ss {
            let blk = off / 512;
            if blk != cached {
                match fat::locate(&ext, blk * 512) {
                    Some((lba, _, _)) if read_block(lba, &mut buf) => cached = blk,
                    _ => {
                        fail = true;
                        break;
                    }
                }
            }
            let a = (off % 512) as usize;
            let m = ((start + ss - off) as usize).min(512 - a);
            c = t::crc32_update(c, &buf[a..a + m]);
            off += m as u32;
        }
        if fail {
            info!("PF b1 sec n={=u8} i={=u32} r=1", d.number, i);
            return;
        }
        info!("PF b1 sec n={=u8} i={=u32} r=0 crc=0x{=u32:08x}", d.number, i, t::crc32_finish(c));
    }
}

// ---- (b) the loads ------------------------------------------------------------------------------

/// NETGD.BIT as the PS source: sector by sector; a sector is used only if its
/// CRC is the check pass's. A read error or a mismatch ends the stream as a
/// failed source (`Decode`); no byte of that sector goes out.
struct SdSource<'a> {
    card: &'a Card,
    off: u32,
    buf: [u8; 512],
    failed: bool,
}

impl<'a> SdSource<'a> {
    fn new(card: &'a Card) -> Self {
        SdSource { card, off: 0, buf: [0; 512], failed: false }
    }
    #[inline(never)]
    fn fill(&mut self) -> bool {
        let c0 = dwt::now();
        let s = (self.off / 512) as usize;
        let ok = match fat::locate(&self.card.ext, self.off) {
            Some((lba, _, _)) => read_block(lba, &mut self.buf),
            None => false,
        };
        let len = (t::IMAGE.len - s * 512).min(512);
        let ok = ok && s < t::SECTORS && t::crc32(&self.buf[..len]) == self.card.sec[s];
        S_RD.fetch_add(dwt::now().wrapping_sub(c0), Relaxed);
        ok
    }
}

impl Iterator for SdSource<'_> {
    type Item = u8;
    #[inline(always)]
    fn next(&mut self) -> Option<u8> {
        if self.failed || self.off as usize >= t::IMAGE.len {
            return None;
        }
        if self.off % 512 == 0 && !self.fill() {
            self.failed = true;
            return None;
        }
        let b = self.buf[(self.off % 512) as usize];
        self.off += 1;
        Some(b)
    }
}

impl PsSource for SdSource<'_> {
    fn failed(&self) -> bool {
        self.failed
    }
    fn produced(&self) -> u32 {
        self.off
    }
}

/// One harness load of the image at stage `k` from the card. `hold_ms`: the
/// SysTick cap from CONF_DONE; `measure` runs in the hold (nCONFIG
/// released, DCLK / DATA0 inputs). nCONFIG is low on return.
fn load(card: &Card, k: usize, hold_ms: u32, measure: &mut impl FnMut(u8, u8) -> u32) -> bool {
    let prof = t::profile(k);
    set_deadline_ms(t::STAGE_LIMIT_MS);
    S_DONE.store(0, Relaxed);
    let t0 = Instant::now();
    let r = psload::sweep10::load_measure(
        &prof,
        &mut Pins,
        &mut cyclone::McuClock,
        k as u8,
        t::IMAGE.len,
        t::IMAGE.done_clk,
        0,
        || SdSource::new(card),
        || {
            S_DONE.store(dwt::now(), Relaxed);
            S_RD_DONE.store(S_RD.load(Relaxed), Relaxed);
            set_deadline_ms(hold_ms);
        },
        measure,
    );
    let ms = (Instant::now() - t0).as_millis() as u32;
    let trip = tripped();
    DEADLINE.store(u32::MAX, Relaxed);
    let done = S_DONE.load(Relaxed);
    // ns a bit up to CONF_DONE, the SD reads taken out.
    let bit_c = done.wrapping_sub(S_C0.load(Relaxed)).wrapping_sub(S_RD_DONE.load(Relaxed));
    let nsbit = if done != 0 && r.a.clk != 0 { (bit_c as u64 * 1000 / t::MCK_MHZ as u64 / r.a.clk as u64) as u32 } else { 0 };
    let ok = t::stage_ok(r.a.code, r.done_ok, r.rest_code, r.extra_code, r.a.tripped || trip);
    info!(
        "PF b1 ps k={=u8} nops={=[?]} r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} meas={=bool} ms={=u32} rd_us={=u32} ns_bit={=u32} post={=[u8]} tripped={=bool} ok={=bool}",
        k as u8,
        &t::STAGE_NOPS[k][..],
        r.a.code,
        r.a.clk,
        t::IMAGE.done_clk,
        r.done_ok,
        r.a.bytes,
        r.a.pad,
        r.a.stop,
        r.rest,
        r.rest_code,
        r.extra,
        r.extra_code,
        r.hold_us,
        r.measured,
        ms,
        us_of(S_RD.load(Relaxed)),
        nsbit,
        &r.a.post[..],
        r.a.tripped || trip,
        ok
    );
    if let Some(g) = r.a.guard {
        warn!("PF b1 ps guard {}", g);
    }
    ok
}

/// The stages 0..=ps_max; stops at the first that fails. Returns the
/// fastest that passed (halts if stage 0 failed).
fn ps_stages(card: &Card, v: u32) -> usize {
    let max = t::var_ps_max(v);
    let mut best = None;
    for k in 0..=max {
        if tripped() {
            break;
        }
        if load(card, k, t::HOLD_STAGE_MS, &mut |_, _| 0) {
            best = Some(k);
        } else {
            break;
        }
    }
    info!("PF b1 stages max={=u8} best={=i8}", max as u8, best.map_or(-1, |b| b as i8));
    match best {
        Some(b) if !tripped() => b,
        _ => halt("PS: the image did not configure at the harness speed", if tripped() { t::END_TRIP } else { t::END_PS }),
    }
}

// ---- (c) the bus ----------------------------------------------------------------------------------

/// The last load, at stage `best`, with the bus test in its hold; the
/// results are logged once nCONFIG is low again.
fn bus_load(card: &Card, best: usize, v: u32) -> ! {
    if !bus::capture_boot() {
        bus::log_boot();
        halt("bus: a bus line was not a plain PIO input at boot; no bus test", t::END_BOOT);
    }
    let mut out = bus::Out::new();
    let ok = load(card, best, t::HOLD_BUS_MS, &mut |_, l| {
        let c0 = dwt::now();
        if l == L_NSTATUS | L_CONF_DONE {
            bus::test(v, &mut out);
        }
        // PA30 stays low (core in reset) until nCONFIG is low.
        bus::quiesce();
        us_of(dwt::now().wrapping_sub(c0))
    });
    // nCONFIG is low again (load_measure): now the lines go back to boot.
    bus::release_all();
    bus::log(&out);
    if tripped() {
        halt("time limit passed", t::END_TRIP);
    }
    if !ok || !out.ran || out.abort != 0 {
        halt("bus test did not complete", t::END_BUS);
    }
    halt("done", t::END_OK)
}

mod bus {
    use super::{cyc, dwt, pio, tripped, us_of, wps};
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
    use defmt::info;
    use embassy_atsam3::pac;
    use psload::b1 as t;
    use psload::{run4, run6, sweep11 as s11};

    // ---- the lines ----

    const PA21: u32 = 1 << (s11::PA21_PIN % 32);
    const WRAP: u32 = 1 << (run4::WRAP_PIN % 32);
    const RST: u32 = 1 << (run4::CORE_RST_PIN % 32);
    const R14: u32 = 1 << (run4::MASTER_PIN % 32);
    const IRQ: u32 = 1 << (run6::IRQ_PIN % 32);
    const _: () = assert!(
        s11::PA21_PIN / 32 == 0 && run4::WRAP_PIN / 32 == 0 && run4::CORE_RST_PIN / 32 == 0 && run4::MASTER_PIN / 32 == 0
    );
    const NCS: u32 = 1 << (s11::NCS_PIN % 32);
    const NRD: u32 = 1 << (s11::NRD_PIN % 32);
    const NWE: u32 = 1 << (run6::NWE_PIN % 32);
    const NBS0: u32 = 1 << (run6::NBS0_PIN % 32);
    const NBS1: u32 = 1 << (run6::NBS1_PIN % 32);
    const _: () = assert!(s11::NCS_PIN / 32 == 2 && s11::NRD_PIN / 32 == 1 && run6::NWE_PIN / 32 == 1);
    const _: () = assert!(run6::NBS0_PIN / 32 == 1 && run6::NBS1_PIN / 32 == 2);
    const DM: u32 = s11::DATA_MASK[1];
    const ADDR: [u32; 3] = s11::addr_low_mask(0x00);
    /// Push-pull in the bit-banged bus (run6c1 on): A1..A8, NCS3, NRD, NWE,
    /// NBS0 / NBS1, PA26, PA30. D0..D15 open drain (latch 0), R14 and PA22
    /// never touched.
    const PP: [u32; 3] = [WRAP | RST, ADDR[1] | NRD | NWE | NBS0, ADDR[2] | NCS | NBS1];
    /// Every line this test may move.
    const LINES: [u32; 3] = [PP[0] | PA21, PP[1] | DM, PP[2]];
    const _: () = {
        assert!(ADDR[0] == 0);
        // The SMC pin set is exactly the bus.
        assert!(LINES[1] == t::SMC_PIOB && LINES[2] == t::SMC_PIOC);
        // Never R14, MCU_IRQn, a PS line, card detect or an HSMCI line.
        assert!(LINES[0] & (R14 | IRQ | (1 << 23) | (1 << 24) | (1 << 25) | 0x1FA) == 0);
        assert!(LINES[1] & ((1 << 1) | (1 << 2)) == 0);
    };

    const Z: AtomicU32 = AtomicU32::new(0);
    static PSR: [AtomicU32; 3] = [Z; 3];
    static OSR: [AtomicU32; 3] = [Z; 3];
    static MDSR: [AtomicU32; 3] = [Z; 3];
    static PUSR: [AtomicU32; 3] = [Z; 3];
    static ODSR: [AtomicU32; 3] = [Z; 3];
    static ABSR: [AtomicU32; 3] = [Z; 3];
    /// Boot state captured and every line a plain PIO input then.
    static CAPTURED: AtomicBool = AtomicBool::new(false);
    /// Some line may be away from its boot state.
    static LIVE: AtomicBool = AtomicBool::new(false);
    static SMC_ON: AtomicBool = AtomicBool::new(false);
    static PCK_ON: AtomicBool = AtomicBool::new(false);
    static MODE: AtomicU8 = AtomicU8::new(t::MODE_WRAP);

    fn pmc() -> &'static pac::pmc::RegisterBlock {
        unsafe { &*pac::PMC::PTR }
    }

    /// The boot state of every bus line (before anything moves them). True
    /// if each was a plain PIO input (PSR 1, OSR 0, MDSR 0).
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

    pub fn log_boot() {
        for port in 0..3 {
            info!(
                "PF b1 boot port={=u8} psr=0x{=u32:08x} osr=0x{=u32:08x} mdsr=0x{=u32:08x} mask=0x{=u32:08x}",
                port as u8,
                PSR[port].load(Relaxed),
                OSR[port].load(Relaxed),
                MDSR[port].load(Relaxed),
                LINES[port]
            );
        }
    }

    /// Every line back to its boot state: SMC off (PIO again), PCK0 off,
    /// outputs off first, then latch / multi-drive / pull-up / ABSR as at
    /// boot. Any context, idempotent; nothing before `capture_boot`.
    #[inline(always)]
    pub fn release_all() {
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
        SMC_ON.store(false, Relaxed);
        if PCK_ON.swap(false, Relaxed) {
            unsafe { pmc().pmc_scdr.write_with_zero(|w| w.pck0().set_bit()) };
        }
        MODE.store(t::MODE_WRAP, Relaxed);
        LIVE.store(false, Relaxed);
    }

    /// Every line as at boot (for the end line; true before any test).
    pub fn all_restored() -> bool {
        !CAPTURED.load(Relaxed)
            || !LIVE.load(Relaxed)
                && (0..3).all(|port| {
                    let p = pio(port);
                    let m = LINES[port];
                    p.psr.read().bits() & m == PSR[port].load(Relaxed)
                        && p.osr.read().bits() & m == OSR[port].load(Relaxed)
                        && p.mdsr.read().bits() & m == MDSR[port].load(Relaxed)
                        && p.pusr.read().bits() & m == PUSR[port].load(Relaxed)
                })
    }

    /// The bit-banged idle: D open drain (latch 0, released), the push-pull
    /// lines high, PA26 low (wrapper mode), PA30 low (core in reset).
    fn setup_bb() -> bool {
        cortex_m::interrupt::free(|_| {
            if tripped() || !CAPTURED.load(Relaxed) {
                return false;
            }
            LIVE.store(true, Relaxed);
            unsafe {
                let b = pio(1);
                b.odr.write_with_zero(|w| w.bits(DM));
                b.codr.write_with_zero(|w| w.bits(DM));
                b.mder.write_with_zero(|w| w.bits(DM));
                b.puer.write_with_zero(|w| w.bits(DM));
                for port in 0..3 {
                    let p = pio(port);
                    let m = PP[port];
                    // High: everything but PA26 / PA30 (low: wrapper mode,
                    // core in reset).
                    let high = if port == 0 { 0 } else { m };
                    p.sodr.write_with_zero(|w| w.bits(high));
                    p.codr.write_with_zero(|w| w.bits(!high & m));
                    p.mddr.write_with_zero(|w| w.bits(m));
                    p.oer.write_with_zero(|w| w.bits(m));
                }
            }
            MODE.store(t::MODE_WRAP, Relaxed);
            true
        })
    }

    #[inline(always)]
    fn hi(port: usize, m: u32) {
        unsafe { pio(port).sodr.write_with_zero(|w| w.bits(m & PP[port])) }
    }
    #[inline(always)]
    fn lo(port: usize, m: u32) {
        unsafe { pio(port).codr.write_with_zero(|w| w.bits(m & PP[port])) }
    }

    /// PCK0 = MCK / 2 (48 MHz) on PA21 (peripheral B): the FPGA's H16.
    fn pck0_on() -> bool {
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

    // ---- the guard and the modes ----

    /// Abort codes of the bus test (`PF b1 bus ab=`).
    pub const AB_NONE: u8 = 0;
    pub const AB_TRIP: u8 = 1;
    pub const AB_GUARD: u8 = 2;
    pub const AB_SETUP: u8 = 3;
    pub const AB_PCK: u8 = 4;
    pub const AB_WRAP: u8 = 5;
    pub const AB_RUN: u8 = 6;
    pub const AB_CORE: u8 = 7;
    pub const AB_WRITE: u8 = 8;
    pub const AB_GRP: u8 = 9;
    pub const AB_DMA: u8 = 10;

    fn guard(kind: u8, a: u8, smc: bool) -> Result<(), u8> {
        if tripped() || !LIVE.load(Relaxed) {
            return Err(AB_TRIP);
        }
        if smc != SMC_ON.load(Relaxed) || !t::access_ok(MODE.load(Relaxed), kind, a, smc) {
            return Err(AB_GUARD);
        }
        Ok(())
    }

    /// PA26: high = core mode, low = wrapper mode (NCS3 idle high).
    fn set_mode(m: u8) -> Result<(), u8> {
        if tripped() || !LIVE.load(Relaxed) {
            return Err(AB_TRIP);
        }
        if m == t::MODE_CORE {
            hi(0, WRAP);
        } else {
            lo(0, WRAP);
        }
        MODE.store(m, Relaxed);
        cortex_m::asm::delay(cyc(t::MODE_SETTLE_US * 1_000));
        Ok(())
    }
    fn core_reset(on: bool) {
        if on {
            lo(0, RST);
        } else {
            hi(0, RST);
        }
    }

    // ---- the bit-banged bus (the harness's timing) ----

    const C_ADDR: u32 = cyc(s11::T_ADDR_NS);
    const C_CS: u32 = cyc(s11::T_CS_NS);
    const C_RD: u32 = cyc(s11::T_RD_NS);
    const C_SAMPLE: u32 = cyc(s11::T_SAMPLE_NS);
    const C_RDH: u32 = cyc(s11::T_RDH_NS);
    const C_IDLE: u32 = cyc(s11::T_IDLE_NS);
    const C_WREL: u32 = cyc(run6::WR_SETTLE_US * 1_000);
    const C_WSET: u32 = cyc(run6::WR_SETTLE2_US * 1_000);
    const C_NWE: u32 = cyc(run6::NWE2_US * 1_000);

    fn set_addr(a: u8) {
        let low = s11::addr_low_mask(a);
        for port in 1..3 {
            hi(port, ADDR[port] & !low[port]);
            lo(port, low[port]);
        }
    }

    /// One read; `core`: NBS0/1 low for the cycle (the core drives D only
    /// with them). (word, both samples agreed).
    #[inline(never)]
    fn bb_read(a: u8, core: bool) -> Option<(u16, bool)> {
        cortex_m::interrupt::free(|_| {
            if tripped() || !LIVE.load(Relaxed) || SMC_ON.load(Relaxed) {
                return None;
            }
            set_addr(a);
            if core {
                lo(1, NBS0);
                lo(2, NBS1);
            }
            cortex_m::asm::delay(C_ADDR);
            lo(2, NCS);
            cortex_m::asm::delay(C_CS);
            lo(1, NRD);
            cortex_m::asm::delay(C_RD);
            let s1 = pio(1).pdsr.read().bits();
            cortex_m::asm::delay(C_SAMPLE);
            let s2 = pio(1).pdsr.read().bits();
            hi(1, NRD);
            cortex_m::asm::delay(C_RDH);
            hi(2, NCS);
            hi(1, NBS0);
            hi(2, NBS1);
            cortex_m::asm::delay(C_IDLE);
            let (d1, d2) = (s11::data_of(s1), s11::data_of(s2));
            Some((d2, d1 == d2))
        })
    }

    /// One write (run6's long timing): every D line released and read high,
    /// the 0 bits pulled low and read back, then NCS3 / NWE. NBS high.
    #[inline(never)]
    fn bb_write(a: u8, v: u16) -> Result<(), u8> {
        cortex_m::interrupt::free(|_| {
            if tripped() || !LIVE.load(Relaxed) || SMC_ON.load(Relaxed) {
                return Err(AB_TRIP);
            }
            if pio(1).pdsr.read().bits() & NRD == 0 || pio(2).pdsr.read().bits() & NCS == 0 {
                return Err(AB_WRITE);
            }
            unsafe { pio(1).odr.write_with_zero(|w| w.bits(DM)) };
            cortex_m::asm::delay(C_WREL);
            if s11::data_of(pio(1).pdsr.read().bits()) != 0xFFFF {
                return Err(AB_WRITE);
            }
            set_addr(a);
            let zm = run6::data_low_mask(v) & DM;
            unsafe { pio(1).oer.write_with_zero(|w| w.bits(zm)) };
            cortex_m::asm::delay(C_WSET);
            if s11::data_of(pio(1).pdsr.read().bits()) != v {
                unsafe { pio(1).odr.write_with_zero(|w| w.bits(DM)) };
                return Err(AB_WRITE);
            }
            lo(2, NCS);
            cortex_m::asm::delay(C_CS);
            lo(1, NWE);
            cortex_m::asm::delay(C_NWE);
            hi(1, NWE);
            cortex_m::asm::delay(C_RDH);
            hi(2, NCS);
            cortex_m::asm::delay(C_CS);
            unsafe { pio(1).odr.write_with_zero(|w| w.bits(DM)) };
            cortex_m::asm::delay(C_IDLE);
            Ok(())
        })
    }

    // ---- the SMC ----

    const FPGA: usize = embassy_atsam3::smc::FPGA_BASE;

    fn smc_config(tm: &t::SmcTiming) {
        let smc = unsafe { &*pac::SMC::PTR };
        unsafe {
            smc.setup3.write(|w| w.bits(t::setup_reg(tm)));
            smc.pulse3.write(|w| w.bits(t::pulse_reg(tm)));
            smc.cycle3.write(|w| w.bits(t::cycle_reg(tm)));
            smc.mode3.write(|w| w.bits(t::mode_reg(tm)));
        }
    }

    /// The bus pins to the SMC (wrapper mode, NCS3 idle high, D released
    /// first). D15, NBS0, A1 on peripheral B, the rest on A.
    fn smc_attach() -> Result<(), u8> {
        cortex_m::interrupt::free(|_| {
            if tripped() || !LIVE.load(Relaxed) || MODE.load(Relaxed) != t::MODE_WRAP {
                return Err(AB_GUARD);
            }
            unsafe {
                let b = pio(1);
                b.odr.write_with_zero(|w| w.bits(DM));
                // Multi-drive off on D0..D15: it applies to peripheral-driven
                // pins too, and would let SMC writes only pull low. Safe as
                // push-pull: v55s drives MCU_DATA only while the raw NCS3 and
                // NRD are both low (and, in core mode, its filtered read
                // agrees; v55s.v:116-123); an SMC write holds NRD high.
                b.mddr.write_with_zero(|w| w.bits(DM));
                let ab = b.absr.read().bits();
                b.absr.write_with_zero(|w| w.bits(ab & !t::SMC_PIOB | t::SMC_PIOB_B));
                let c = pio(2);
                let ac = c.absr.read().bits();
                c.absr.write_with_zero(|w| w.bits(ac & !t::SMC_PIOC));
                b.pdr.write_with_zero(|w| w.bits(t::SMC_PIOB));
                c.pdr.write_with_zero(|w| w.bits(t::SMC_PIOC));
            }
            SMC_ON.store(true, Relaxed);
            Ok(())
        })
    }

    /// Back to the bit-banged idle (PIO again; the PIO latches still hold
    /// the idle levels, D are inputs).
    fn smc_detach() {
        cortex_m::interrupt::free(|_| smc_detach_inner())
    }

    /// Any context (masked or the tick hook): the DMAC channel stopped, the
    /// SMC's buffered write finished (DSB, then a read of word 0: the
    /// wrapper ID or the core's HW_INFO, no side effect in either mode; the
    /// read completes only after every earlier SMC access), then PIO again
    /// and D0..D15 open drain as in the bit-banged idle.
    fn smc_detach_inner() {
        if !LIVE.load(Relaxed) || !SMC_ON.load(Relaxed) {
            return;
        }
        if DMA_ON.load(Relaxed) {
            dma_stop();
        }
        cortex_m::asm::dsb();
        let _ = smc_rd(0);
        cortex_m::asm::dsb();
        unsafe {
            pio(1).per.write_with_zero(|w| w.bits(t::SMC_PIOB));
            pio(2).per.write_with_zero(|w| w.bits(t::SMC_PIOC));
            pio(1).mder.write_with_zero(|w| w.bits(DM));
        }
        SMC_ON.store(false, Relaxed);
    }

    /// The bus quiet, lines still ours: SMC drained and detached, PA26 low
    /// (wrapper mode), PA30 low (core in reset). Any context, idempotent.
    pub fn quiesce() {
        cortex_m::interrupt::free(|_| {
            if !CAPTURED.load(Relaxed) || !LIVE.load(Relaxed) {
                return;
            }
            smc_detach_inner();
            lo(0, WRAP | RST);
            MODE.store(t::MODE_WRAP, Relaxed);
        })
    }

    // ---- the DMAC (channel 0), bounded ----

    /// `dmac::init` ran (its clock is on).
    static DMA_ON: AtomicBool = AtomicBool::new(false);
    /// Longest one chunk may take: 510 words at T0 (625 ns) is 0.32 ms.
    const DMA_CHUNK_MAX: u32 = cyc(10_000_000);

    fn dma_stop() {
        unsafe { (*pac::DMAC::PTR).chdr.write_with_zero(|w| w.bits(1)) };
        cortex_m::asm::dsb();
    }

    /// Wait for channel 0 to be idle, bounded and trip-aware: false (and the
    /// channel disabled) on a trip or past [`DMA_CHUNK_MAX`].
    fn dma_idle() -> bool {
        let c0 = dwt::now();
        while embassy_atsam3::dmac::busy() {
            if tripped() || dwt::now().wrapping_sub(c0) > DMA_CHUNK_MAX {
                dma_stop();
                return false;
            }
        }
        true
    }

    #[inline(always)]
    fn smc_rd(a: u8) -> u16 {
        unsafe { core::ptr::read_volatile((FPGA as *const u16).add(a as usize)) }
    }
    #[inline(always)]
    fn smc_wr(a: u8, v: u16) {
        unsafe { core::ptr::write_volatile((FPGA as *mut u16).add(a as usize), v) }
    }

    // ---- accesses (guarded) ----

    fn wrd(a: u8, smc: bool) -> Result<u16, u8> {
        guard(t::K_WRD, a, smc)?;
        if smc {
            return Ok(smc_rd(a));
        }
        for _ in 0..4 {
            let (w, st) = bb_read(a, false).ok_or(AB_TRIP)?;
            if st {
                return Ok(w);
            }
        }
        Err(AB_WRAP)
    }
    fn cmd(a: u8) -> Result<(), u8> {
        guard(t::K_CMD, a, false)?;
        bb_read(a, false).ok_or(AB_TRIP)?;
        cortex_m::asm::delay(cyc(10_000));
        Ok(())
    }
    fn crd(a: u8, smc: bool) -> Result<u16, u8> {
        guard(t::K_CRD, a, smc)?;
        if smc {
            return Ok(smc_rd(a));
        }
        for _ in 0..4 {
            let (w, st) = bb_read(a, true).ok_or(AB_TRIP)?;
            if st {
                return Ok(w);
            }
        }
        Err(AB_CORE)
    }
    fn cwr(a: u8, v: u16, smc: bool) -> Result<(), u8> {
        guard(t::K_CWR, a, smc)?;
        if smc {
            smc_wr(a, v);
            Ok(())
        } else {
            bb_write(a, v)
        }
    }

    // ---- one pass ----

    /// What one pass (bit-banged, or one SMC timing) read.
    #[derive(Clone, Copy)]
    pub struct Pass {
        pub how: u8,
        pub bad: u16,
        pub ab: u8,
        pub wrap: [u16; t::NWRAP],
        pub grp: u16,
        pub id0: u16,
        pub id1: u16,
        pub hw: u16,
        /// ms until the core showed 0x50 after its reset (0xFFFF: not
        /// within `READY_WAIT_MS`).
        pub rdy: u16,
        pub nwt: u8,
        pub wt_bad: u8,
        pub wt_k: u8,
        pub wt_got: u16,
        /// Read FIFO level before / after the CPU pushes, and their number.
        pub lv: [u16; 2],
        pub n: u32,
        /// The same for the DMAC fill (0xFFFF: not run).
        pub dlv: [u16; 2],
        pub dn: u32,
        /// g1gate's Dreamcast write and DC_RSTn-fall counters (0x14, 0x16)
        /// before / after (host interference).
        pub hw_wr: [u16; 2],
        pub hw_rst: [u16; 2],
        /// Cycles: the wrapper words, the slot-4 test (write + read each),
        /// the pushes, the DMAC fill.
        pub c_wrap: u32,
        pub c_wt: u32,
        pub c_push: u32,
        pub c_dma: u32,
    }
    impl Pass {
        const fn new(how: u8) -> Self {
            Pass {
                how,
                bad: 0,
                ab: 0,
                wrap: [0; t::NWRAP],
                grp: 0,
                id0: 0,
                id1: 0,
                hw: 0,
                rdy: 0xFFFF,
                nwt: 0,
                wt_bad: 0,
                wt_k: 0xFF,
                wt_got: 0,
                lv: [0xFFFF; 2],
                n: 0,
                dlv: [0xFFFF; 2],
                dn: 0,
                hw_wr: [0; 2],
                hw_rst: [0; 2],
                c_wrap: 0,
                c_wt: 0,
                c_push: 0,
                c_dma: 0,
            }
        }
    }

    /// Everything the bus test recorded (logged after nCONFIG is low).
    pub struct Out {
        pub ran: bool,
        pub abort: u8,
        pub st0: u16,
        pub st_run: u16,
        pub st_end: u16,
        pub pre: [u16; t::NWRAP],
        pub pass: [Option<Pass>; 2 + t::NSMC],
        pub npass: u8,
        pub smc_best: i8,
        pub fallback: u8,
        pub dma_on: bool,
    }
    impl Out {
        pub const fn new() -> Self {
            Out {
                ran: false,
                abort: 0,
                st0: 0,
                st_run: 0,
                st_end: 0,
                pre: [0; t::NWRAP],
                pass: [None; 2 + t::NSMC],
                npass: 0,
                smc_best: -1,
                fallback: 0,
                dma_on: false,
            }
        }
        fn push(&mut self, p: Pass) {
            if (self.npass as usize) < self.pass.len() {
                self.pass[self.npass as usize] = Some(p);
                self.npass += 1;
            }
        }
    }

    static mut DMA_BUF: [u16; t::DMA_CHUNK as usize] = [0; t::DMA_CHUNK as usize];

    /// The read FIFO emptied: the core held in reset (its sync reset clears
    /// the levels), released again.
    fn fifo_reset() {
        core_reset(true);
        cortex_m::asm::delay(cyc(t::FIFO_RESET_US * 1_000));
        core_reset(false);
        cortex_m::asm::delay(cyc(t::CORE_RST_WAIT_MS * 1_000_000));
    }

    /// Core mode: until STATUS reads 0x50 (the core's post-reset BSY over,
    /// as E-pre waits before its write test). ms, or 0xFFFF past
    /// `READY_WAIT_MS` (the run goes on; a Dreamcast in reset keeps the core
    /// in reset too, which the log's `rstn=` shows).
    fn wait_ready(smc: bool) -> Result<u16, u8> {
        let c0 = dwt::now();
        loop {
            let s = crd(run6::SL_STATUS, smc)?;
            let ms = us_of(dwt::now().wrapping_sub(c0)) / 1_000;
            if s == run6::ST_CORE_READY {
                return Ok(ms as u16);
            }
            if ms > t::READY_WAIT_MS {
                return Ok(0xFFFF);
            }
            cortex_m::asm::delay(cyc(1_000_000));
        }
    }

    /// One pass in wrapper mode, then core mode, then wrapper mode again.
    fn pass(p: &mut Pass, smc: bool, dma: bool, n_push: u32) -> Result<(), u8> {
        // Wrapper words.
        p.hw_wr[0] = wrd(run4::W_WR, smc)?;
        p.hw_rst[0] = wrd(run4::W_RST, smc)?;
        let c0 = dwt::now();
        for (k, &a) in t::WRAP_ADDRS.iter().enumerate() {
            p.wrap[k] = wrd(a, smc)?;
        }
        p.c_wrap = dwt::now().wrapping_sub(c0);
        p.grp = wrd(run4::W_LV2, smc)?;
        for (k, &a) in t::WRAP_ADDRS.iter().enumerate() {
            match t::wrap_expect(a) {
                Some(w) if p.wrap[k] != w => p.bad |= t::BAD_WRAP,
                None if !t::st_ok(p.wrap[k], true) => p.bad |= t::BAD_ST,
                _ => {}
            }
        }
        if p.grp & t::LV2_GRP != 0 {
            p.bad |= t::BAD_GRP;
            return Err(AB_GRP);
        }
        // Core.
        set_mode(t::MODE_CORE)?;
        p.rdy = wait_ready(smc)?;
        p.id0 = crd(run6::SL_ID, smc)?;
        p.id1 = crd(run6::DEV1_ID, smc)?;
        p.hw = crd(run6::SL_HW, smc)?;
        if p.id0 != run6::CORE_ID || p.id1 != run6::CORE_ID {
            p.bad |= t::BAD_ID;
        }
        let c0 = dwt::now();
        for (k, &v) in t::WTEST.iter().enumerate() {
            cwr(run6::SL_CMD, v, smc)?;
            let b = crd(run6::SL_CMD, smc)?;
            p.nwt = k as u8 + 1;
            if b != v {
                if p.wt_bad == 0 {
                    p.wt_k = k as u8;
                    p.wt_got = b;
                }
                p.wt_bad += 1;
            }
        }
        p.c_wt = dwt::now().wrapping_sub(c0);
        if p.wt_bad != 0 {
            p.bad |= t::BAD_WT;
        }
        // Read FIFO pushes by the CPU.
        p.lv[0] = crd(run6::SL_RLVL, smc)?;
        let c0 = dwt::now();
        for i in 0..n_push {
            cwr(run6::SL_FIFO, t::push_word(i), smc)?;
        }
        p.c_push = dwt::now().wrapping_sub(c0);
        p.n = n_push;
        p.lv[1] = crd(run6::SL_RLVL, smc)?;
        if p.lv[0] != 0 || p.lv[1] as u32 != n_push {
            p.bad |= t::BAD_FIFO;
        }
        // The DMAC fill (SMC only), from an emptied FIFO.
        if smc && dma {
            set_mode(t::MODE_WRAP)?;
            fifo_reset();
            set_mode(t::MODE_CORE)?;
            let _ = wait_ready(smc)?;
            p.dlv[0] = crd(run6::SL_RLVL, smc)?;
            guard(t::K_CWR, run6::SL_FIFO, true)?;
            let buf = unsafe { &mut *core::ptr::addr_of_mut!(DMA_BUF) };
            for (i, w) in buf.iter_mut().enumerate() {
                *w = t::push_word(i as u32);
            }
            let dst = unsafe { (FPGA as *mut u16).add(run6::SL_FIFO as usize) };
            let c0 = dwt::now();
            let mut sent = 0;
            while sent < t::DMA_PUSH {
                if tripped() {
                    return Err(AB_TRIP);
                }
                // Idle first, so push_halfwords' own wait returns at once;
                // then a bounded wait (never dmac::wait_done).
                if !dma_idle() {
                    return Err(AB_DMA);
                }
                unsafe { embassy_atsam3::dmac::push_halfwords(buf.as_ptr(), dst, t::DMA_CHUNK) };
                if !dma_idle() {
                    return Err(AB_DMA);
                }
                sent += t::DMA_CHUNK;
            }
            p.c_dma = dwt::now().wrapping_sub(c0);
            p.dn = sent;
            p.dlv[1] = crd(run6::SL_RLVL, smc)?;
            if p.dlv[0] != 0 || p.dlv[1] as u32 != sent {
                p.bad |= t::BAD_DMA;
            }
        }
        set_mode(t::MODE_WRAP)?;
        p.hw_wr[1] = wrd(run4::W_WR, smc)?;
        p.hw_rst[1] = wrd(run4::W_RST, smc)?;
        Ok(())
    }

    /// The whole bus test (in the hold of the last load).
    pub fn test(v: u32, out: &mut Out) {
        out.ran = true;
        out.abort = match run(v, out) {
            Ok(()) => AB_NONE,
            Err(ab) => ab,
        };
        // The end: wrapper mode, core_run off, released, the core in reset.
        if !tripped() && LIVE.load(Relaxed) {
            if SMC_ON.load(Relaxed) {
                smc_detach();
            }
            let _ = set_mode(t::MODE_WRAP);
            let _ = cmd(run6::C_CORE_OFF);
            let _ = cmd(run6::C_RELEASE);
            out.st_end = wrd(run4::W_ST, false).unwrap_or(0xFFFF);
            core_reset(true);
        }
        quiesce();
    }

    fn run(v: u32, out: &mut Out) -> Result<(), u8> {
        if !setup_bb() {
            return Err(AB_SETUP);
        }
        if !pck0_on() {
            return Err(AB_PCK);
        }
        cortex_m::asm::delay(cyc(run4::ALIVE_WAIT_MS * 1_000_000));
        // g1gate before anything: alive, wrapper, R14 not held, no group.
        for (k, &a) in t::WRAP_ADDRS.iter().enumerate() {
            out.pre[k] = wrd(a, false)?;
        }
        out.st0 = out.pre[2];
        if !t::st_ok(out.st0, false) || out.pre[0] != run4::ID_WORD {
            return Err(AB_WRAP);
        }
        if wrd(run4::W_LV2, false)? & t::LV2_GRP != 0 {
            return Err(AB_GRP);
        }
        cmd(run4::C_CLEAR)?;
        cmd(run6::C_CORE_ON)?;
        out.st_run = wrd(run4::W_ST, false)?;
        if !t::st_ok(out.st_run, true) {
            return Err(AB_RUN);
        }
        // The core out of reset.
        core_reset(false);
        cortex_m::asm::delay(cyc(t::CORE_RST_WAIT_MS * 1_000_000));

        // Bit-banged reference.
        let mut bb = Pass::new(t::HOW_BB);
        let r = pass(&mut bb, false, false, t::BB_PUSH);
        bb.ab = r.err().unwrap_or(AB_NONE);
        out.push(bb);
        r?;
        if bb.bad != 0 {
            return Err(AB_CORE);
        }
        if v & t::VAR_NO_SMC != 0 {
            return Ok(());
        }

        // The SMC, timing by timing.
        let dma = v & t::VAR_NO_DMAC == 0;
        if dma {
            unsafe { embassy_atsam3::dmac::init() };
            DMA_ON.store(true, Relaxed);
        }
        out.dma_on = dma;
        for k in 0..=t::var_smc_max(v) {
            fifo_reset();
            smc_config(&t::SMC[k]);
            smc_attach()?;
            let mut p = Pass::new(k as u8);
            let r = pass(&mut p, true, dma, t::SMC_PUSH);
            p.ab = r.err().unwrap_or(AB_NONE);
            if MODE.load(Relaxed) != t::MODE_WRAP {
                let _ = set_mode(t::MODE_WRAP);
            }
            smc_detach();
            // The same words as bit-banged.
            if p.wrap[..2] != bb.wrap[..2] || p.wrap[3..] != bb.wrap[3..] || p.id0 != bb.id0 || p.id1 != bb.id1 {
                p.bad |= t::BAD_CMP;
            }
            out.push(p);
            if tripped() {
                return Err(AB_TRIP);
            }
            if r.is_err() || p.bad != 0 {
                // Fallback: the bus bit-banged again (wrapper words, core,
                // the write test).
                fifo_reset();
                let mut f = Pass::new(t::HOW_BB);
                let rf = pass(&mut f, false, false, 0);
                f.ab = rf.err().unwrap_or(AB_NONE);
                out.fallback = if rf.is_ok() && f.bad & !t::BAD_FIFO == 0 { 1 } else { 2 };
                out.push(f);
                break;
            }
            out.smc_best = k as i8;
        }
        Ok(())
    }

    /// The bus test's lines (after nCONFIG is low).
    pub fn log(o: &Out) {
        if !o.ran {
            info!("PF b1 bus ran=false");
            return;
        }
        info!(
            "PF b1 bus ran=true ab={=u8} st0=0x{=u16:04x} st_run=0x{=u16:04x} st_end=0x{=u16:04x} rstn={=bool} npass={=u8} smc_best={=i8} fallback={=u8} dma={=bool}",
            o.abort,
            o.st0,
            o.st_run,
            o.st_end,
            t::dc_rstn_high(o.st0),
            o.npass,
            o.smc_best,
            o.fallback,
            o.dma_on
        );
        info!("PF b1 pre w={=[?]}", &o.pre[..]);
        for p in o.pass.iter().flatten() {
            info!("PF b1 wrap how={=u8} w={=[?]}", p.how, &p.wrap[..]);
            info!(
                "PF b1 pass how={=u8} bad=0x{=u16:04x} ab={=u8} grp=0x{=u16:04x} id0=0x{=u16:04x} id1=0x{=u16:04x} hw=0x{=u16:04x} rdy={=u16} nwt={=u8} wt_bad={=u8} wt_k={=u8} wt_got=0x{=u16:04x} lv={=[?]} n={=u32} dlv={=[?]} dn={=u32} hwr={=[?]} hrst={=[?]}",
                p.how,
                p.bad,
                p.ab,
                p.grp,
                p.id0,
                p.id1,
                p.hw,
                p.rdy,
                p.nwt,
                p.wt_bad,
                p.wt_k,
                p.wt_got,
                &p.lv[..],
                p.n,
                &p.dlv[..],
                p.dn,
                &p.hw_wr[..],
                &p.hw_rst[..]
            );
            info!(
                "PF b1 speed how={=u8} wrap_us={=u32} wrap_wps={=u32} wt_us={=u32} wt_wps={=u32} push_us={=u32} push_wps={=u32} dma_us={=u32} dma_wps={=u32}",
                p.how,
                us_of(p.c_wrap),
                wps(t::NWRAP as u32, p.c_wrap),
                us_of(p.c_wt),
                wps(2 * p.nwt as u32, p.c_wt),
                us_of(p.c_push),
                wps(p.n, p.c_push),
                us_of(p.c_dma),
                wps(p.dn, p.c_dma)
            );
        }
    }
}
