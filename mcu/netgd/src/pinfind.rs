//! `pinfind` feature: the MCU side of the AG16K pin-finder (GDEMU 6.0).
//!
//! `docs/design/g1-ag16k-port.md` 2-4 method 2, `fpga/pinfind/README_ja.md`.
//! The pin-finder bitstream (fpga/pinfind) drives one FPGA ball at a time and
//! sends that ball's index on it. This firmware loads it over the normal
//! passive-serial loader, turns every MCU pin it can into an input with
//! pull-up (the state the SAM3U leaves them in after reset), and listens: an
//! index arriving on PB9 means "ball <index> is wired to PB9". Results go out
//! over RTT (defmt), in lines `tools/pinfind/pins2asf.py` reads:
//!
//! ```text
//! PF new pin=PB9 idx=37              first frame of ball 37 on PB9
//! PF hit pin=PB9 idx=37 n=12         summary (cumulative, every 10 s and at the end)
//! PF act pin=PA21 edges=1234         toggled, but never a frame
//! PF clk c=3 cnt=96 unit=1536 div=10 win=6 hz=48000000   clock probe 3
//! PF unit=1536                       tick length in CPU cycles (oscillator speed)
//! PF diff port=B changed=0x00000200 before=.. after=..   a pin changed across configuration
//! PF end                             FPGA held in reset (nCONFIG low)
//! ```
//!
//! The `ps-sweep` build loads nothing: it runs 11 cut-short PS attempts with
//! different data and logs `PF sweep p=.. r=.. byte=..` per attempt
//! (`sweep`, `diag::log_sweep`). `ps-sweep2` runs 13 with the second pattern
//! set; three of them keep clocking through an nSTATUS pulse, and the last
//! (gated on the two before it) sends the whole stream. `ps-sweep3` runs the
//! table of `psload::sweep3` (23 cut attempts, per-bit nSTATUS sampling,
//! per-attempt waits, one gated full load) and logs `PF s3 ...` lines
//! (`sweep3`). `ps-sweep4` is the same run with the table of
//! `psload::sweep4` (16 cut attempts, the sync test; a third source, the
//! Cyclone II stream's head from build.rs) and a gate that never loads; its
//! lines are `PF s4 ...`. `ps-sweep5` likewise with `psload::sweep5` (20
//! cut attempts, the decompressor test; the Cyclone II head is 1024 bytes),
//! lines `PF s5 ...`. `ps-sweep6` with `psload::sweep6` (21 cut attempts, the
//! frame / CRC test; each attempt has its own length, up to 2304 bytes for
//! the genuine Cyclone II head; head 2304 bytes), lines `PF s6 ...`.
//! `ps-sweep7` with `psload::sweep7` (7 cut attempts: two AG16K controls and
//! the genuine OpenGDEMU.rbf up to the end of frame 1268, 74,574 bytes, from
//! a third LZMA source that holds only that prefix), lines `PF s7 ...`, and a
//! CONF_DONE guard: PB1 is read with PB2 after every DCLK (and at every byte
//! check); high stops the clock, sinks nCONFIG and ends the run
//! (`confdone_trip`, line `PF s7 CONFDONE_TRIP at clk N ...`).
//! `ps-sweep8` with `psload::sweep8` (7 cut attempts: two AG16K controls and
//! the do-nothing EP2C5F256C8 stage-0 stream, stage0.rbf, cut at 2304 bytes
//! and at the end of frame 1268, from a third LZMA source that holds the
//! whole file), lines `PF s8 ...`, the same CONF_DONE guard in the cut
//! attempts, and then, only if every attempt did what psmodel predicts,
//! one full load of stage0.rbf (`sweep3::full8`, `psload::sweep8::full_load`:
//! PB1 / PB2 on every DCLK; CONF_DONE high stops the clock, 1 s hold with
//! nCONFIG released, then nCONFIG low; lines `PF s8 gate`, `PF s8 full`).
//! `ps-sweep9` (on top of `ps-sweep8`) with `psload::sweep9`: a gate of two
//! of sweep 8's attempts (#0 and #2), then one phased full load of
//! stage0.rbf (`sweep3::full9`) with measurement M on the 33 candidate MCU
//! lines (`m9`: pull-up off, open-drain low ~1.5 us, released, read at
//! 0.2 .. 1000 us on the DWT cycle counter, restored to the boot state) in
//! five phases: nCONFIG low, at CONF_DONE, after the rest of the file, after
//! 512 DATA = 1 clocks, nCONFIG low again. Lines `PF s9 ...`; the
//! measurement lines are logged after nCONFIG is low. Every exit path
//! (`fpga_off`) also restores the candidate lines (`m9::release_all`).
//!
//! Nothing here is used by the normal firmware; the feature is off by default.
//! Not run on hardware.
//!
//! Safety, MCU side (LOG R143; order in `psload::guarded`):
//! * Until every software check has passed (GPBR3 arm word, bitstream present, full
//!   decode, length, CRC) PA23, PA24 and PA25 are inputs. `McuPins::new`,
//!   which would drive them, is not called in this build.
//! * PA25 (nCONFIG) only ever sinks: its output latch stays 0 and it moves by
//!   OER / ODR, so the MCU cannot drive it high whatever the FPGA's I/O
//!   voltage. Released, a pull-up raises it (nCONFIG is a plain input of the
//!   FPGA, and the internal pull-up is on).
//! * DCLK / DATA0 become outputs only after nSTATUS has followed nCONFIG down
//!   and back up, CONF_DONE reads low, and both read high in every sample
//!   with their pull-ups on; afterwards, or on any failure, they
//!   go back to input + pull-up (the reset state), before nCONFIG is touched.
//!   With a `ball:PIN_G1` clock PA24 stays an output after a good load.
//! * Final state of nCONFIG on failure: held low once PB2 has followed PA25
//!   or a clock may have gone out (user I/O off, nothing half-configured can
//!   drive). Left an input if the handshake never proved PA25 is nCONFIG: no
//!   clock was sent, and an unproven line is not sunk until power-off.
//! * A failed load is not retried; a SysTick hook ends the load or the run at
//!   its time limit; panic, HardFault and the default handler release the
//!   lines the same way.
//! * One run per host arm: a boot runs only if GPBR3 (0x400E129C, kept across
//!   resets, cleared when the backup domain loses power: on this board by a
//!   cold boot of the Dreamcast) holds `PFGO` (0x4F474650), written by the
//!   host over SWD before a reset. Anything else halts with every line an
//!   input: `PFRN` (0x4E524650) is an arm already used, 0 or any other word
//!   was never armed. So a power-on with this build in flash does nothing.
//!   Right after the precheck passes, before the wait and before any drive,
//!   the run overwrites `PFGO` with `PFRN` (`consume_arm`); a later reset
//!   then refuses until the host arms again:
//!   `probe-rs write --chip ATSAM3U2E --protocol swd --speed 100 b32 0x400E129C 0x4F474650`,
//!   then `probe-rs reset ...`. Every drive is also gated on that consume
//!   (`RUN_ARMED`): `mark_run_started` halts, and nCONFIG / DCLK / DATA0
//!   refuse to become outputs, before it.
//! * Not covered: a debugger halting the core; and an MCU reset while the
//!   FPGA is configured. The refused boot may not drive PA25, so the FPGA
//!   stays configured: the log says so when CONF_DONE reads high. Power off.

// `ps-sweep` / `ps-sweep3` replace the single load, stage 0 and the scan.
#![cfg_attr(any(feature = "ps-sweep", feature = "ps-sweep3"), allow(dead_code, unused_imports))]

#[cfg(all(feature = "ps-sweep", feature = "ps-sweep3"))]
compile_error!("`ps-sweep3` is its own sweep; build it without `ps-sweep` / `ps-sweep2`");

use crate::cyclone;
/// The reason `halt` logs: a plain string, or (`ps-run6g`, flash) a defmt
/// interned one (the text lives in the ELF's defmt table, not in flash;
/// the decoded log reads the same).
#[cfg(not(feature = "ps-run6g"))]
type Why = &'static str;
#[cfg(feature = "ps-run6g")]
type Why = defmt::Str;
#[cfg(not(feature = "ps-run6g"))]
macro_rules! why {
    ($s:literal) => {
        $s
    };
}
#[cfg(feature = "ps-run6g")]
macro_rules! why {
    ($s:literal) => {
        defmt::intern!($s)
    };
}
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use cortex_m::peripheral::DWT;
use defmt::{error, info, warn};
use embassy_atsam3::pac;
use embassy_time::Instant;
use pinfind::{Decoder, Frame, Tally};
use psload::guarded::{self, GuardedError, GuardedPsPins, PrecheckError};
use psload::{PsPins, PsSource};

mod params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_params.rs"));
}

/// Lines left alone: the PS loader's five (PA23 DATA0, PA24 DCLK, PA25
/// nCONFIG; PB1 CONF_DONE, PB2 nSTATUS -- `cyclone::pinmap`). The
/// configuration balls are never scanned, so nothing would arrive there.
const SKIP: [u32; 3] = [(1 << 23) | (1 << 24) | (1 << 25), (1 << 1) | (1 << 2), 0];
/// Watched lines per port.
const MASK: [u32; 3] = [!SKIP[0], !SKIP[1], !SKIP[2]];
const NPINS: usize = 96;
const NCONFIG_BIT: u32 = 1 << 25; // PA25
const DATA0_BIT: u32 = 1 << 23; // PA23
const DCLK_BIT: u32 = 1 << 24; // PA24
const CONF_DONE_BIT: u32 = 1 << 1; // PB1
const NSTATUS_BIT: u32 = 1 << 2; // PB2

/// Wait this long after boot, every PS line an input, before loading: time to attach the logic analyser and the external
/// pull-ups to a powered board (README_ja.md section 5).
const PRE_LOAD_WAIT_S: u64 = 10;
/// The configuration of the FPGA may take this long (estimated 1-3 s,
/// ag16k-config.md 4-3); past it the tick hook drives nCONFIG low.
#[cfg(not(any(feature = "ps-sweep12", feature = "ps-run4")))]
const LOAD_LIMIT_MS: u32 = 30_000;
/// `ps-sweep12`: three loads and three 5.6 s windows (psload::sweep12).
#[cfg(feature = "ps-sweep12")]
const LOAD_LIMIT_MS: u32 = psload::sweep12::LOAD_LIMIT_MS;
/// `ps-run4`: one load and the gated G1 walk (psload::run4).
#[cfg(all(feature = "ps-run4", not(feature = "ps-run6h")))]
const LOAD_LIMIT_MS: u32 = psload::run4::LOAD_LIMIT_MS;
/// `ps-run6h`: the mount, the gate, the load from the card and B3's long
/// run (psload::run6h).
#[cfg(feature = "ps-run6h")]
const LOAD_LIMIT_MS: u32 = psload::run6h::LOAD_LIMIT_H_MS;
/// Stop scanning after this long whatever happens.
const RUN_LIMIT_S: u64 = 120;
/// Stop this long after the last frame on any pin.
const QUIET_END_S: u64 = 30;
/// Stage 0: keep the (output-free) design configured this long, for the
/// current reading, then nCONFIG low. The `pinfind-dc` build (stage 0 run
/// inside a powered Dreamcast, where no current can be read) holds it 1 s,
/// which bounds the time a pad that should not drive could fight G1.
#[cfg(not(feature = "pinfind-dc"))]
const STAGE0_HOLD_S: u64 = 20;
#[cfg(feature = "pinfind-dc")]
const STAGE0_HOLD_S: u64 = 1;
// Stages 1 and 2 drive pads: never inside the Dreamcast.
#[cfg(feature = "pinfind-dc")]
const _: () = assert!(params::STAGE0, "pinfind-dc builds only with a stage-0 bitstream");
/// The tick hook's own limit lies this far beyond the loop's.
const HOOK_MARGIN_MS: u32 = 3_000;
/// Summary period (not with a `ball:` clock: the loop is the clock).
const REPORT_S: u64 = 10;
/// A watched line that went low after the start and stays low this long
/// (no frame holds a line low for more than 8 ticks) ends the run.
const STUCK_LOW_MS: u32 = 500;
const STUCK_LOW_CYCLES: u32 = STUCK_LOW_MS * (bootcore::part::MCK_HZ / 1000);

/// GPBR3: the one-shot arm word. The host writes [`ARM_MAGIC`] ("PFGO",
/// 0x4F474650) over SWD to allow one run; the run replaces it with
/// [`RAN_MAGIC`] ("PFRN", 0x4E524650) before anything is driven. Any other
/// value (0 after a cold boot) refuses. GPBR0 / GPBR1 belong to the resident
/// (bootcore::boot).
const GPBR3: *mut u32 = 0x400E_129C as *mut u32;
use psload::guarded::{ARM_MAGIC, RAN_MAGIC};
const _: () = assert!(ARM_MAGIC == 0x4F47_4650 && RAN_MAGIC == 0x4E52_4650);

/// Set only by [`consume_arm`]: this boot found GPBR3 armed, passed its
/// precheck and has replaced the arm with [`RAN_MAGIC`]. Nothing drives a PS
/// line before.
static RUN_ARMED: AtomicBool = AtomicBool::new(false);

/// The precheck passed on an armed GPBR3: use the arm up (GPBR3 = `PFRN`)
/// before the wait and before any line is driven, and allow the drives.
fn consume_arm() {
    #[cfg(feature = "ps-run6")]
    latch_variant();
    unsafe { core::ptr::write_volatile(GPBR3, RAN_MAGIC) };
    cortex_m::asm::dsb();
    let back = unsafe { core::ptr::read_volatile(GPBR3) };
    if back != RAN_MAGIC {
        error!("PF GPBR3 reads 0x{=u32:08x} after writing PFRN", back);
        halt(why!("GPBR3 did not take PFRN; not running"));
    }
    RUN_ARMED.store(true, Ordering::SeqCst);
    info!("PF armed: GPBR3 was PFGO, now PFRN (0x{=u32:08x}); one run", back);
}

/// `ps-run6`: GPBR2, the host's run-time variant word
/// (`psload::run6::VARIANT_ADDR`, bit layout there and in
/// docs/research/ag16k-ps-plan-runE.md "Run-time variants"). GPBR0 / GPBR1
/// are the resident's, GPBR3 the arm word; nothing else uses GPBR2.
#[cfg(feature = "ps-run6")]
const GPBR2: *mut u32 = psload::run6::VARIANT_ADDR as *mut u32;
#[cfg(feature = "ps-run6")]
static VARIANT: AtomicU32 = AtomicU32::new(0);

/// `ps-run6`: the variant this run uses (latched once with the arm; 0 = the
/// compiled-in run).
#[cfg(feature = "ps-run6")]
pub fn variant() -> u32 {
    VARIANT.load(Ordering::Relaxed)
}

/// `ps-run6`: read GPBR2 once, as the arm is used up (before the wait and
/// before any line is driven). A word this firmware does not know stops
/// here with the arm left as it is (GPBR2 too: fix it and reset). Else the
/// variant is latched and GPBR2 cleared, so a later arm without a new
/// variant write runs variant 0.
#[cfg(feature = "ps-run6")]
fn latch_variant() {
    let v = unsafe { core::ptr::read_volatile(GPBR2) };
    info!("PF var=0x{=u32:08x}", v);
    // ps-run6e knows E2's fields too (psload::run6::VAR_KNOWN_E2); every
    // other ps-run6 build refuses them.
    #[cfg(all(feature = "ps-run6e", not(feature = "ps-run6g")))]
    let ok = psload::run6::variant_ok_e2(v);
    // ps-run6g: E2's fields plus bits 18 / 19 and stop stage 6.
    #[cfg(all(feature = "ps-run6g", not(feature = "ps-run6h")))]
    let ok = psload::run6g::variant_ok_g(v);
    // ps-run6h: B3's own word (psload::run6h); the shared E2 / E3 code sees
    // the E3 variant it maps to.
    #[cfg(feature = "ps-run6h")]
    let ok = psload::run6h::variant_ok_h(v);
    #[cfg(not(feature = "ps-run6e"))]
    let ok = psload::run6::variant_ok(v);
    if !ok {
        halt(why!("variant: GPBR2 (0x400E1298) holds unknown bits; write a known variant (0 = default) and reset"));
    }
    #[cfg(feature = "ps-run6h")]
    let v = {
        b3::set_var(v);
        let e = psload::run6h::eff_variant(v);
        info!("PF b3 var raw=0x{=u32:08x} eff=0x{=u32:08x} dir={=u8} ps={=u8} smc={=bool}", v, e, psload::run6h::vh_dir(v), psload::run6h::vh_ps_stage(v) as u8, psload::run6h::vh_smc(v));
        e
    };
    VARIANT.store(v, Ordering::Relaxed);
    unsafe { core::ptr::write_volatile(GPBR2, 0) };
    cortex_m::asm::dsb();
}

/// The DWT cycle counter as a time base, made to count by the firmware
/// itself before every timed stretch (`sweep9b`). Sweep 9 enabled it once at
/// boot; the host's `probe-rs reset` ends its session after the reset, and
/// probe-rs' `debug_core_stop` writes DEMCR = 0 then: TRCENA off, CYCCNT
/// stopped (and DWT reads garbage) for the rest of the run, so every
/// measurement phase was `dead=true`. A SYSRESETREQ does not reset DEMCR
/// or the DWT; only a power-on reset does, and nothing touched them after a
/// cold boot (sweep 8). Pure parts and constants: `psload::sweep9`.
#[allow(dead_code)]
mod tb {
    use core::ptr::{read_volatile, write_volatile};
    use psload::sweep9 as t;

    const DEMCR: *mut u32 = 0xE000_EDFC as *mut u32;
    const DWT_CTRL: *mut u32 = 0xE000_1000 as *mut u32;
    const DWT_CYCCNT: *mut u32 = 0xE000_1004 as *mut u32;
    const DWT_LAR: *mut u32 = 0xE000_1FB0 as *mut u32;
    const DWT_LSR: *const u32 = 0xE000_1FB4 as *const u32;
    const SYST_CSR: *const u32 = 0xE000_E010 as *const u32;
    const SYST_RVR: *const u32 = 0xE000_E014 as *const u32;
    const SYST_CVR: *const u32 = 0xE000_E018 as *const u32;

    /// What [`ensure`] found and whether the counter counts afterwards.
    #[derive(Clone, Copy)]
    pub struct Report {
        /// DEMCR before; DWT_CTRL before (read with TRCENA on); DWT_LSR.
        pub demcr: u32,
        pub ctrl: u32,
        pub lsr: u32,
        /// CYCCNT moved by `d` over [`t::ALIVE_SPIN`] ([`t::counter_moved`]).
        pub d: u32,
        pub ok: bool,
    }

    /// DEMCR.TRCENA on, the DWT unlocked if it has a lock (the M3 has none:
    /// LSR.SLI = 0), CYCCNT = 0 if `reset` (only where no CYCCNT time is in
    /// flight), CYCCNTENA on, then CYCCNT must move over a short spin.
    #[inline(never)]
    pub fn ensure(reset: bool) -> Report {
        unsafe {
            let demcr = read_volatile(DEMCR);
            write_volatile(DEMCR, demcr | t::DEMCR_TRCENA);
            cortex_m::asm::dsb();
            cortex_m::asm::isb();
            let lsr = read_volatile(DWT_LSR);
            if lsr & t::LSR_SLI != 0 && lsr & t::LSR_SLK != 0 {
                write_volatile(DWT_LAR, t::LAR_KEY);
                cortex_m::asm::dsb();
            }
            let ctrl = read_volatile(DWT_CTRL);
            if reset {
                write_volatile(DWT_CYCCNT, 0);
            }
            write_volatile(DWT_CTRL, ctrl | t::DWT_CYCCNTENA);
            cortex_m::asm::dsb();
            cortex_m::asm::isb();
            let c0 = read_volatile(DWT_CYCCNT);
            cortex_m::asm::delay(t::ALIVE_SPIN);
            let c1 = read_volatile(DWT_CYCCNT);
            Report { demcr, ctrl, lsr, d: c1.wrapping_sub(c0), ok: t::counter_moved(c0, c1) }
        }
    }

    /// TRCENA and CYCCNTENA set again if TRCENA was cleared, no check (a few
    /// cycles: for the start of a stream, where the PS timing runs).
    #[inline(always)]
    pub fn reassert() {
        unsafe {
            let d = read_volatile(DEMCR);
            if d & t::DEMCR_TRCENA == 0 {
                write_volatile(DEMCR, d | t::DEMCR_TRCENA);
                cortex_m::asm::dsb();
                write_volatile(DWT_CTRL, read_volatile(DWT_CTRL) | t::DWT_CYCCNTENA);
            }
        }
    }

    /// Both enable bits still set (per line of a measurement phase).
    #[inline(always)]
    pub fn enabled() -> bool {
        unsafe {
            read_volatile(DEMCR) & t::DEMCR_TRCENA != 0 && read_volatile(DWT_CTRL) & t::DWT_CYCCNTENA != 0
        }
    }

    /// SysTick runs on the core clock with a long reload: the fallback.
    pub fn systick_ok() -> bool {
        unsafe { t::systick_usable(read_volatile(SYST_CSR), read_volatile(SYST_RVR)) }
    }
    #[inline(always)]
    pub fn systick_rvr() -> u32 {
        unsafe { read_volatile(SYST_RVR) & 0x00FF_FFFF }
    }
    #[inline(always)]
    pub fn systick_cvr() -> u32 {
        unsafe { read_volatile(SYST_CVR) & 0x00FF_FFFF }
    }

    /// `PF tb` line (`at`: 0 boot / calibrate, 1 after the pre-load wait).
    pub fn log(at: u8, r: &Report) {
        defmt::info!(
            "PF tb at={=u8} demcr=0x{=u32:08x} ctrl=0x{=u32:08x} lsr=0x{=u32:x} d={=u32} ok={=bool} syst={=bool}",
            at,
            r.demcr,
            r.ctrl,
            r.lsr,
            r.d,
            r.ok,
            systick_ok()
        );
    }
}

fn pio(port: usize) -> &'static pac::pioa::RegisterBlock {
    unsafe {
        match port {
            0 => &*pac::PIOA::PTR,
            1 => &*pac::PIOB::PTR,
            _ => &*pac::PIOC::PTR,
        }
    }
}

/// May the fault paths sink nCONFIG? False until the handshake first drives
/// it, and again once a failed handshake has left it unproven.
static NCONFIG_ARMED: AtomicBool = AtomicBool::new(false);

/// The five PS lines by register, from any context. A zero-sized handle, so
/// the panic and fault handlers can use it too.
pub struct RegPins;

impl PsPins for RegPins {
    #[inline(always)]
    fn set_nconfig(&mut self, high: bool) {
        if high {
            self.release_nconfig()
        } else {
            self.assert_nconfig()
        }
    }
    /// The output latch only: with the line released this drives nothing.
    #[inline(always)]
    fn set_dclk(&mut self, high: bool) {
        let a = pio(0);
        unsafe {
            if high {
                a.sodr.write_with_zero(|w| w.bits(DCLK_BIT));
            } else {
                a.codr.write_with_zero(|w| w.bits(DCLK_BIT));
            }
        }
    }
    #[inline(always)]
    fn set_data(&mut self, high: bool) {
        let a = pio(0);
        unsafe {
            if high {
                a.sodr.write_with_zero(|w| w.bits(DATA0_BIT));
            } else {
                a.codr.write_with_zero(|w| w.bits(DATA0_BIT));
            }
        }
    }
    /// Reads low once the deadline has tripped, which ends the stream at the
    /// next byte.
    #[inline(always)]
    fn nstatus_high(&mut self) -> bool {
        !TRIPPED.load(Ordering::Relaxed) && pio(1).pdsr.read().bits() & NSTATUS_BIT != 0
    }
    #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
    #[inline(always)]
    fn conf_done_high(&mut self) -> bool {
        pio(1).pdsr.read().bits() & CONF_DONE_BIT != 0
    }
    /// `ps-sweep7`: the byte-level half of the CONF_DONE guard. Once the
    /// sweep is under way ([`CD_GUARD`]), a high read here (the handshake's
    /// check, every byte check, the end of the data) trips it at once
    /// ([`confdone_trip`]), before the loader can clock anything more.
    /// (`ps-sweep8` likewise; its full load reads PB1 through
    /// `LinePins::lines` instead, unguarded.)
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    #[inline(always)]
    fn conf_done_high(&mut self) -> bool {
        let high = pio(1).pdsr.read().bits() & CONF_DONE_BIT != 0;
        if high && CD_GUARD.load(Ordering::Relaxed) {
            confdone_trip(diag::bytes_checked() * 8);
        }
        high
    }
    #[cfg(feature = "ps-slow")]
    #[inline(always)]
    fn on_stream_start(&mut self) {
        diag::stream_start();
    }
    #[cfg(feature = "ps-slow")]
    #[inline(always)]
    fn on_stream_byte(&mut self, index: u32) {
        diag::stream_byte(index);
    }
    /// Abort, except in a sweep attempt that continues through the pulse
    /// (`diag::set_continue`), and never once the deadline has passed (a
    /// trip reads as nSTATUS low and must end the stream).
    #[cfg(feature = "ps-slow")]
    fn on_nstatus_dropped(&mut self, bytes: u32) -> bool {
        diag::nstatus_dropped(bytes);
        diag::continuing() && !TRIPPED.load(Ordering::Relaxed)
    }
    /// `ps-sweep3`: PB2 by PDSR after every DCLK rising edge (at the end of
    /// the DCLK-high wait). One load from PIOB and a bit test, the same on
    /// every bit. PDSR rather than PIO_ISR: the level is what the stop needs;
    /// the pulses seen so far are 5-16 us, several bit times, so a level
    /// sample per bit cannot miss one; and a PDSR read has no side effect
    /// (an ISR read clears every PIOB change flag, and the change detector
    /// would also flag the rise). A trip is not checked here: it sinks
    /// nCONFIG, nSTATUS follows, and the next byte check reads the trip.
    #[cfg(all(feature = "ps-sweep3", not(any(feature = "ps-sweep7", feature = "ps-sweep8"))))]
    #[inline(always)]
    fn bit_nstatus_ok(&mut self) -> bool {
        pio(1).pdsr.read().bits() & NSTATUS_BIT != 0
    }
    /// `ps-sweep7`: the same sample, with the per-DCLK half of the CONF_DONE
    /// guard. PB2 and PB1 come from the one PDSR load (one mask and compare
    /// more than above): nSTATUS high and CONF_DONE low go on; CONF_DONE
    /// high trips the guard ([`confdone_trip`]: DCLK / DATA0 released, nCONFIG
    /// sunk) before this returns, and the `false` stops the byte loop, so no
    /// DCLK edge follows the sample that saw it. nSTATUS low alone is the
    /// usual stop. (`ps-sweep8`: the same, in its cut attempts.)
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    #[inline(always)]
    fn bit_nstatus_ok(&mut self) -> bool {
        let b = pio(1).pdsr.read().bits();
        if b & (NSTATUS_BIT | CONF_DONE_BIT) == NSTATUS_BIT {
            return true;
        }
        if b & CONF_DONE_BIT != 0 {
            confdone_trip(u32::MAX);
        }
        false
    }
    #[cfg(feature = "ps-sweep3")]
    fn on_bit_drop(&mut self, clocks: u32) {
        diag::bit_drop(clocks);
    }
}

impl GuardedPsPins for RegPins {
    #[inline(always)]
    fn tripped(&mut self) -> bool {
        TRIPPED.load(Ordering::Relaxed)
    }
    fn mark_run_started(&mut self) {
        if !RUN_ARMED.load(Ordering::SeqCst) {
            halt(why!("a load started without a consumed arm (GPBR3); not running"));
        }
        unsafe { core::ptr::write_volatile(GPBR3, RAN_MAGIC) };
        cortex_m::asm::dsb();
    }
    #[inline(always)]
    fn assert_nconfig(&mut self) {
        // Not before the arm was consumed: nothing is driven on a refused boot.
        if !RUN_ARMED.load(Ordering::Relaxed) {
            return;
        }
        NCONFIG_ARMED.store(true, Ordering::Relaxed);
        let a = pio(0);
        unsafe {
            a.codr.write_with_zero(|w| w.bits(NCONFIG_BIT));
            a.oer.write_with_zero(|w| w.bits(NCONFIG_BIT));
        }
        // `ps-sweep9` (sweep9b): nCONFIG is low, the hold is over; its
        // SysTick cap goes at once, not after the post samples.
        #[cfg(feature = "ps-sweep9")]
        m9::hold_over();
    }
    /// Masked so the deadline hook cannot sink it between the check and the
    /// release; after a trip nCONFIG stays low.
    fn release_nconfig(&mut self) {
        cortex_m::interrupt::free(|_| {
            if !TRIPPED.load(Ordering::Relaxed) {
                unsafe { pio(0).odr.write_with_zero(|w| w.bits(NCONFIG_BIT)) };
            }
        });
        #[cfg(feature = "ps-sweep3")]
        diag::nconfig_released();
    }
    fn disarm_nconfig(&mut self) {
        NCONFIG_ARMED.store(false, Ordering::Relaxed);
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
    fn data_lines_passed(&mut self, l: guarded::DataLineLevels) {
        // Every sweep attempt passes here; the line carries no news (a
        // failure is logged) and the RTT buffer is small.
        #[cfg(any(feature = "ps-sweep", feature = "ps-sweep3"))]
        let _ = l;
        #[cfg(not(any(feature = "ps-sweep", feature = "ps-sweep3")))]
        info!(
            "PF data lines before enable: PA23 high={} PA24 high={} ({} samples, pull-ups on)",
            l.data0_high,
            l.dclk_high,
            guarded::DATA_LINE_SAMPLES
        );
    }
    /// Masked for the same reason: a trip either comes first (refused) or
    /// finds the lines enabled and releases them.
    fn enable_data_outputs(&mut self) -> bool {
        cortex_m::interrupt::free(|_| {
            if TRIPPED.load(Ordering::Relaxed) || !RUN_ARMED.load(Ordering::Relaxed) {
                return false;
            }
            let a = pio(0);
            unsafe {
                a.codr.write_with_zero(|w| w.bits(DCLK_BIT | DATA0_BIT));
                a.oer.write_with_zero(|w| w.bits(DCLK_BIT | DATA0_BIT));
            }
            true
        })
    }
    #[inline(always)]
    fn release_data_outputs(&mut self, keep_dclk: bool) {
        let bits = if keep_dclk { DATA0_BIT } else { DATA0_BIT | DCLK_BIT };
        let a = pio(0);
        unsafe {
            a.odr.write_with_zero(|w| w.bits(bits));
            a.puer.write_with_zero(|w| w.bits(bits));
        }
    }
    #[cfg(feature = "ps-slow")]
    fn before_final_nconfig(&mut self, e: &GuardedError) {
        diag::stream_end();
        if let GuardedError::Load(psload::PsError::NstatusDropped { .. }) = e {
            diag::after_release();
        }
    }
}

/// `ps-sweep8`: the full load's per-DCLK sample. PB2 and PB1 from one PDSR
/// load, as they are: no deadline masking (the load checks `tripped`) and
/// no CONF_DONE guard (CONF_DONE high is what the full load waits for; it
/// stops the clock itself).
#[cfg(feature = "ps-sweep8")]
impl psload::sweep8::LinePins for RegPins {
    #[inline(always)]
    fn lines(&mut self) -> u8 {
        let b = pio(1).pdsr.read().bits();
        (b & NSTATUS_BIT != 0) as u8 * psload::sweep8::L_NSTATUS
            | (b & CONF_DONE_BIT != 0) as u8 * psload::sweep8::L_CONF_DONE
    }
}

/// `ps-slow` diagnostics of the PS load. Reads and the DWT cycle counter
/// only: no line is driven, and the drive sequence is the stock one (only
/// the clock is slower). Results are kept in statics and logged after
/// nCONFIG has been settled, so logging never delays the reset.
#[cfg(feature = "ps-slow")]
mod diag {
    use super::{pio, CONF_DONE_BIT, DATA0_BIT, NCONFIG_BIT, NSTATUS_BIT, TRIPPED};
    use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use cortex_m::peripheral::DWT;
    use defmt::{info, warn};

    const NONE: u32 = u32::MAX;
    const CYC_PER_US: u32 = bootcore::part::MCK_HZ / 1_000_000;
    /// The post-failure watch: PA25 released (pull-up), DCLK / DATA0 inputs.
    const AFTER_MS: u32 = 50;
    /// A second bound on the watch, in loop passes, should CYCCNT not count
    /// (each pass takes well over 4 cycles, so this never cuts it short).
    const AFTER_MAX_PASSES: u32 = AFTER_MS * (bootcore::part::MCK_HZ / 1000) / 4;

    static T0: AtomicU32 = AtomicU32::new(0);
    static DROP_CYC: AtomicU32 = AtomicU32::new(NONE);
    static DROP_BYTE: AtomicU32 = AtomicU32::new(0);
    static DROP_PIOA: AtomicU32 = AtomicU32::new(0);
    static DROP_PIOB: AtomicU32 = AtomicU32::new(0);
    static DROP_TRIPPED: AtomicBool = AtomicBool::new(false);
    static PA25_LOW_N: AtomicU32 = AtomicU32::new(0);
    static PA25_FIRST: AtomicU32 = AtomicU32::new(NONE);
    static AFTER_DONE: AtomicBool = AtomicBool::new(false);
    static AFTER_SKIPPED_TRIP: AtomicBool = AtomicBool::new(false);
    static AFTER_RISE_CYC: AtomicU32 = AtomicU32::new(NONE);
    static AFTER_PB2_EDGES: AtomicU32 = AtomicU32::new(0);
    static AFTER_PB1_SEEN_HIGH: AtomicBool = AtomicBool::new(false);
    static AFTER_PIOB_END: AtomicU32 = AtomicU32::new(0);
    static AFTER_PA25_LOW_N: AtomicU32 = AtomicU32::new(0);
    static AFTER_CYC: AtomicU32 = AtomicU32::new(0);
    /// Per-byte checks that read PA23 (DATA0, driven) high, and PB2 low.
    static PA23_HIGH_N: AtomicU32 = AtomicU32::new(0);
    static PB2_LOW_N: AtomicU32 = AtomicU32::new(0);
    /// Byte checks made (the index of the last one, plus 1).
    static CHECKS: AtomicU32 = AtomicU32::new(0);
    /// Cycles from stream start to `before_final_nconfig` (DCLK / DATA0 just
    /// released).
    static END_CYC: AtomicU32 = AtomicU32::new(NONE);
    /// What PA23 should have read high in those checks: the source adds the
    /// last wire bit of each byte before the newest (`expect_prev_last_bit`).
    static PA23_EXPECT: AtomicU32 = AtomicU32::new(0);
    /// A stream started since the last `reset` (T0 is valid).
    static STREAMING: AtomicBool = AtomicBool::new(false);
    /// PB2 at the byte checks: first and last check that read it low, falling
    /// edges (low after a high check; nSTATUS is high at stream start) and
    /// the check of the last one; the level at the previous check.
    static PB2_FIRST_LOW: AtomicU32 = AtomicU32::new(NONE);
    static PB2_LAST_LOW: AtomicU32 = AtomicU32::new(NONE);
    static PB2_FALLS: AtomicU32 = AtomicU32::new(0);
    static PB2_LAST_FALL: AtomicU32 = AtomicU32::new(NONE);
    static PB2_WAS_LOW: AtomicBool = AtomicBool::new(false);
    /// PIOB when DCLK / DATA0 were released after a failed stream.
    static END_PIOB: AtomicU32 = AtomicU32::new(0);
    /// The stream keeps clocking through nSTATUS low (`ps-sweep2`).
    static CONTINUE: AtomicBool = AtomicBool::new(false);
    /// `ps-sweep3`: the per-bit sample's drop clock (1-based DCLK count);
    /// CYCCNT when the post-failure watch started; CYCCNT at the last
    /// release of nCONFIG (kept across `reset`); and cycles from that release
    /// to the stream start (the handshake's rise wait, the line samples, the
    /// wait before the first DCLK, making the source).
    static BIT_CLK: AtomicU32 = AtomicU32::new(NONE);
    static AFTER_T0: AtomicU32 = AtomicU32::new(0);
    static REL_CYC: AtomicU32 = AtomicU32::new(0);
    static W_CYC: AtomicU32 = AtomicU32::new(NONE);

    pub fn set_continue(on: bool) {
        CONTINUE.store(on, Relaxed);
    }

    #[inline(always)]
    pub fn continuing() -> bool {
        CONTINUE.load(Relaxed)
    }

    /// Start CYCCNT (debug unit only) and log the build's clock. The no-op
    /// loops are timed here, before anything is driven; the LZMA decoder
    /// comes on top, so the load takes somewhat longer than this says.
    pub fn announce(raw_len: usize) {
        let cyc = calibrate();
        let p = &crate::cyclone::PROFILE;
        let ns_bit = cyc * 1000 / CYC_PER_US;
        let load_ms = (raw_len as u64 * 8 * ns_bit as u64 / 1_000_000) as u32;
        info!(
            "PF ps-slow: nops {}/{}/{}, ~{} ns/bit ({} cyc), expected load ~{} ms (limit {} ms)",
            p.nops_clk_low,
            p.nops_data,
            p.nops_clk_high,
            ns_bit,
            cyc,
            load_ms,
            super::LOAD_LIMIT_MS
        );
    }

    /// Start CYCCNT and estimate the CPU cycles a bit takes: the no-op loops
    /// timed here plus a fixed count for the port writes, bit select and
    /// loop (and, `ps-sweep3`, the per-bit PB2 sample). The LZMA decoder and
    /// the byte checks come on top (once per byte).
    pub fn calibrate() -> u32 {
        calibrate_tb().0
    }

    /// [`calibrate`], and what `super::tb::ensure` (CYCCNT reset: nothing is
    /// timed yet) found.
    pub fn calibrate_tb() -> (u32, super::tb::Report) {
        let tbr = super::tb::ensure(true);
        const CAL_BITS: u32 = 256;
        /// The port writes, bit select and loop per bit, on top of the no-op
        /// loops (~15 cycles in the stream loop, less the calibration loop's own).
        const PIN_CYCLES: u32 = 10;
        /// `ps-sweep3`: PDSR load, bit test, not-taken branch (counted in
        /// the disassembly of the sweep-3 bit loop).
        #[cfg(feature = "ps-sweep3")]
        const SAMPLE_CYCLES: u32 = 4;
        #[cfg(not(feature = "ps-sweep3"))]
        const SAMPLE_CYCLES: u32 = 0;
        let p = &crate::cyclone::PROFILE;
        let mut clk = crate::cyclone::McuClock;
        let c0 = DWT::cycle_count();
        for _ in 0..CAL_BITS {
            psload::PsClock::nops(&mut clk, p.nops_clk_low);
            psload::PsClock::nops(&mut clk, p.nops_data);
            psload::PsClock::nops(&mut clk, p.nops_clk_high);
        }
        (DWT::cycle_count().wrapping_sub(c0) / CAL_BITS + PIN_CYCLES + SAMPLE_CYCLES, tbr)
    }

    /// Every statistic is per stream: a sweep streams several times. (The
    /// source is built before this hook but produces its first byte after
    /// it, so `PA23_EXPECT` is reset here too.)
    #[inline(always)]
    pub fn stream_start() {
        reset();
        // `sweep9b`: a host that detached since (probe-rs writes DEMCR = 0)
        // has stopped CYCCNT; start it again.
        super::tb::reassert();
        let t0 = DWT::cycle_count();
        T0.store(t0, Relaxed);
        W_CYC.store(t0.wrapping_sub(REL_CYC.load(Relaxed)), Relaxed);
        STREAMING.store(true, Relaxed);
    }

    /// nCONFIG was just released (handshake or re-arm).
    #[cfg(feature = "ps-sweep3")]
    #[inline(always)]
    pub fn nconfig_released() {
        REL_CYC.store(DWT::cycle_count(), Relaxed);
    }

    /// The per-bit sample read PB2 low after DCLK `clocks` (1-based).
    #[cfg(feature = "ps-sweep3")]
    pub fn bit_drop(clocks: u32) {
        BIT_CLK.store(clocks, Relaxed);
        // `ps-sweep7` / `ps-sweep8`: a per-DCLK CONF_DONE trip learns its clock here.
        #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
        if super::CD_TRIPPED.load(Relaxed) && super::CD_CLK.load(Relaxed) == NONE {
            super::CD_CLK.store(clocks, Relaxed);
        }
    }

    /// `ps-sweep7`: byte checks made in this stream (each byte is checked
    /// before it is sent), for a byte-level CONF_DONE trip's clock.
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    #[inline(always)]
    pub fn bytes_checked() -> u32 {
        CHECKS.load(Relaxed)
    }

    /// Forget the last stream (also after each sweep line, so an attempt
    /// that never streams logs zeros, not its predecessor's numbers).
    pub fn reset() {
        STREAMING.store(false, Relaxed);
        DROP_CYC.store(NONE, Relaxed);
        DROP_BYTE.store(0, Relaxed);
        DROP_PIOA.store(0, Relaxed);
        DROP_PIOB.store(0, Relaxed);
        DROP_TRIPPED.store(false, Relaxed);
        PA25_LOW_N.store(0, Relaxed);
        PA25_FIRST.store(NONE, Relaxed);
        AFTER_DONE.store(false, Relaxed);
        AFTER_SKIPPED_TRIP.store(false, Relaxed);
        AFTER_RISE_CYC.store(NONE, Relaxed);
        AFTER_PB2_EDGES.store(0, Relaxed);
        AFTER_PB1_SEEN_HIGH.store(false, Relaxed);
        AFTER_PIOB_END.store(0, Relaxed);
        AFTER_PA25_LOW_N.store(0, Relaxed);
        AFTER_CYC.store(0, Relaxed);
        PA23_HIGH_N.store(0, Relaxed);
        PB2_LOW_N.store(0, Relaxed);
        CHECKS.store(0, Relaxed);
        END_CYC.store(NONE, Relaxed);
        PA23_EXPECT.store(0, Relaxed);
        PB2_FIRST_LOW.store(NONE, Relaxed);
        PB2_LAST_LOW.store(NONE, Relaxed);
        PB2_FALLS.store(0, Relaxed);
        PB2_LAST_FALL.store(NONE, Relaxed);
        PB2_WAS_LOW.store(false, Relaxed);
        END_PIOB.store(0, Relaxed);
        BIT_CLK.store(NONE, Relaxed);
        AFTER_T0.store(0, Relaxed);
        W_CYC.store(NONE, Relaxed);
    }

    /// Before the checks of byte `index`. DATA0 still carries the last bit of
    /// byte `index - 1` (low before byte 0): reading the pad back tells
    /// whether PA23 follows what is written to it.
    #[inline(always)]
    pub fn stream_byte(index: u32) {
        let a = pio(0).pdsr.read().bits();
        let b = pio(1).pdsr.read().bits();
        if a & NCONFIG_BIT == 0 {
            PA25_LOW_N.store(PA25_LOW_N.load(Relaxed).wrapping_add(1), Relaxed);
            if PA25_FIRST.load(Relaxed) == NONE {
                PA25_FIRST.store(index, Relaxed);
            }
        }
        if a & DATA0_BIT != 0 {
            PA23_HIGH_N.store(PA23_HIGH_N.load(Relaxed).wrapping_add(1), Relaxed);
        }
        if b & NSTATUS_BIT == 0 {
            PB2_LOW_N.store(PB2_LOW_N.load(Relaxed).wrapping_add(1), Relaxed);
            if PB2_FIRST_LOW.load(Relaxed) == NONE {
                PB2_FIRST_LOW.store(index, Relaxed);
            }
            PB2_LAST_LOW.store(index, Relaxed);
            if !PB2_WAS_LOW.load(Relaxed) {
                PB2_WAS_LOW.store(true, Relaxed);
                PB2_FALLS.store(PB2_FALLS.load(Relaxed).wrapping_add(1), Relaxed);
                PB2_LAST_FALL.store(index, Relaxed);
            }
        } else {
            PB2_WAS_LOW.store(false, Relaxed);
        }
        CHECKS.store(index.wrapping_add(1), Relaxed);
    }

    /// The source produced a byte after the first: `bit` is the last wire bit
    /// of the byte before it, which DATA0 holds at the next byte check.
    #[cfg(any(feature = "ps-sweep", feature = "ps-sweep3"))]
    #[inline(always)]
    pub fn expect_prev_last_bit(bit: bool) {
        if bit {
            PA23_EXPECT.store(PA23_EXPECT.load(Relaxed).wrapping_add(1), Relaxed);
        }
    }

    /// A failed stream has just released DCLK / DATA0.
    #[inline(always)]
    pub fn stream_end() {
        if !STREAMING.load(Relaxed) {
            return;
        }
        END_CYC.store(DWT::cycle_count().wrapping_sub(T0.load(Relaxed)), Relaxed);
        END_PIOB.store(pio(1).pdsr.read().bits(), Relaxed);
    }

    /// The first time per stream only (a continuing stream calls it at every
    /// byte check that reads low).
    pub fn nstatus_dropped(bytes: u32) {
        if DROP_CYC.load(Relaxed) != NONE {
            return;
        }
        let now = DWT::cycle_count();
        DROP_PIOB.store(pio(1).pdsr.read().bits(), Relaxed);
        DROP_PIOA.store(pio(0).pdsr.read().bits(), Relaxed);
        DROP_TRIPPED.store(TRIPPED.load(Relaxed), Relaxed);
        DROP_CYC.store(now.wrapping_sub(T0.load(Relaxed)), Relaxed);
        DROP_BYTE.store(bytes, Relaxed);
    }

    /// DCLK / DATA0 are inputs again and PA25 is still released (the
    /// failure path sinks it right after this returns). Watch PB2 and PB1
    /// for `AFTER_MS`, interrupts on: the SysTick deadline stays armed, and
    /// a trip ends the watch (the hook has sunk nCONFIG by then).
    pub fn after_release() {
        if TRIPPED.load(Relaxed) {
            AFTER_SKIPPED_TRIP.store(true, Relaxed);
            return;
        }
        let limit = AFTER_MS * (bootcore::part::MCK_HZ / 1000);
        let t0 = DWT::cycle_count();
        AFTER_T0.store(t0, Relaxed);
        let mut rise = NONE;
        let mut edges = 0u32;
        let mut pb1_high = false;
        let mut pa25_low = 0u32;
        let mut last_b = pio(1).pdsr.read().bits();
        let mut dt;
        let mut passes = 0u32;
        loop {
            let b = pio(1).pdsr.read().bits();
            let a = pio(0).pdsr.read().bits();
            dt = DWT::cycle_count().wrapping_sub(t0);
            if b & NSTATUS_BIT != 0 && rise == NONE {
                rise = dt;
            }
            if (b ^ last_b) & NSTATUS_BIT != 0 {
                edges += 1;
            }
            last_b = b;
            pb1_high |= b & CONF_DONE_BIT != 0;
            if a & NCONFIG_BIT == 0 {
                pa25_low += 1;
            }
            passes += 1;
            if dt >= limit || passes >= AFTER_MAX_PASSES || TRIPPED.load(Relaxed) {
                break;
            }
        }
        AFTER_RISE_CYC.store(rise, Relaxed);
        AFTER_PB2_EDGES.store(edges, Relaxed);
        AFTER_PB1_SEEN_HIGH.store(pb1_high, Relaxed);
        AFTER_PIOB_END.store(last_b, Relaxed);
        AFTER_PA25_LOW_N.store(pa25_low, Relaxed);
        AFTER_CYC.store(dt, Relaxed);
        AFTER_DONE.store(true, Relaxed);
    }

    fn us(cyc: u32) -> u32 {
        cyc / CYC_PER_US
    }

    /// What the byte checks saw of PB2 in the last stream, for the
    /// `ps-sweep2` gate.
    #[cfg(feature = "ps-sweep2")]
    pub struct Pb2Summary {
        pub low_checks: u32,
        pub falls: u32,
        pub last_fall: u32,
        /// PB2 high when DCLK / DATA0 were released after the stream (false
        /// if it configured or never ran: no failure path saw it).
        pub end_high: bool,
    }

    #[cfg(feature = "ps-sweep2")]
    pub fn pb2_summary() -> Pb2Summary {
        Pb2Summary {
            low_checks: PB2_LOW_N.load(Relaxed),
            falls: PB2_FALLS.load(Relaxed),
            last_fall: PB2_LAST_FALL.load(Relaxed),
            end_high: STREAMING.load(Relaxed)
                && END_CYC.load(Relaxed) != NONE
                && END_PIOB.load(Relaxed) & NSTATUS_BIT != 0,
        }
    }

    /// One sweep attempt, one line (DCLK / DATA0 inputs, nCONFIG settled):
    ///
    /// `p` attempt; `r` 0 = nSTATUS dropped (aborted), 1 = no drop at the
    /// end of the cut stream (ConfDoneTimeout, no padding), 2 = anything
    /// else (a `PF sweep err` line follows), 3 = configured (CONF_DONE rose
    /// at the end of the whole stream; nCONFIG already sunk); `byte` the
    /// drop byte (r=0), bytes sent (r=3), or byte checks made; `us` stream
    /// start to the release of DCLK / DATA0 (r=3: to this line); `pa23`
    /// every byte check read PA23 (DATA0, driven) at the level last written
    /// (count of high reads == expected); `pb2lo` byte checks that read PB2
    /// low, `lo` the first and last of them (-1 none); `falls` PB2 falling
    /// edges between byte checks, `lastfall` the check of the last one (-1
    /// none); `pa25lo` byte checks that read PA25 low; `rise_cyc` CPU cycles
    /// (96 MHz) from the release until PB2 read high (-1 never, or no watch:
    /// the watch runs only after an aborted drop); `edges` PB2 edges in
    /// that 50 ms watch; `endpb2` PB2 at the release; `pb1` CONF_DONE seen
    /// high in the watch.
    ///
    /// RTT: the format string is interned (not sent); the arguments are 42
    /// bytes, at most ~49 on the wire after rzcobs (~25 with the small
    /// numbers expected), so 13 lines and the rest of the run stay under the
    /// 1 KB buffer that is read only after the run.
    #[cfg(feature = "ps-sweep")]
    pub fn log_sweep(p: u32, r: &Result<psload::LoadStats, super::GuardedError>) {
        use super::GuardedError as G;
        use psload::PsError;
        let checks = CHECKS.load(Relaxed);
        let (code, byte): (u8, u32) = match r {
            Err(G::Load(PsError::NstatusDropped { byte })) => (0, *byte),
            Err(G::Load(PsError::ConfDoneTimeout { .. })) => (1, checks),
            Err(_) => (2, checks),
            Ok(s) => (3, s.bytes),
        };
        let end = END_CYC.load(Relaxed);
        let t = if end != NONE {
            end
        } else if STREAMING.load(Relaxed) {
            DWT::cycle_count().wrapping_sub(T0.load(Relaxed))
        } else {
            NONE
        };
        let rise = AFTER_RISE_CYC.load(Relaxed);
        let rise = if !AFTER_DONE.load(Relaxed) || rise == NONE { -1 } else { rise as i32 };
        let opt = |v: u32| if v == NONE { -1 } else { v as i32 };
        info!(
            "PF sweep p={=u8} r={=u8} byte={=u32} us={=u32} pa23={=bool} pb2lo={=u32} lo={=i32}..{=i32} falls={=u32} lastfall={=i32} pa25lo={=u32} rise_cyc={=i32} edges={=u8} endpb2={=bool} pb1={=bool}",
            p as u8,
            code,
            byte,
            if t == NONE { 0 } else { us(t) },
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            PB2_LOW_N.load(Relaxed),
            opt(PB2_FIRST_LOW.load(Relaxed)),
            opt(PB2_LAST_LOW.load(Relaxed)),
            PB2_FALLS.load(Relaxed),
            opt(PB2_LAST_FALL.load(Relaxed)),
            PA25_LOW_N.load(Relaxed),
            rise,
            AFTER_PB2_EDGES.load(Relaxed).min(255) as u8,
            END_PIOB.load(Relaxed) & NSTATUS_BIT != 0,
            AFTER_PB1_SEEN_HIGH.load(Relaxed)
        );
        if code == 2 {
            warn!("PF sweep err p={=u8} {}", p as u8, r);
        }
        reset();
    }

    /// `ps-sweep3`: one attempt, one line, logged after the attempt (DCLK /
    /// DATA0 inputs, nCONFIG settled); then the statistics are cleared.
    /// Returns what the gate keeps.
    ///
    /// ```text
    /// PF s3 a=<id> r=<code> clk=<n> us=<n> w=<n> pw=<n> pb2=<b> pb1=<b> pa23=<b> f=<bits>
    /// ```
    ///
    /// * `a` attempt (0..22 cut, 23 the full load); `r` result code
    ///   (`psload::sweep3::RC_*`: 0 drop at a per-bit sample, 1 clean to the
    ///   cut, 2 configured, 3 no CONF_DONE after the padding, 4 drop at a byte
    ///   check / in the padding, 5 early CONF_DONE, 6 short, 7 decode, 8
    ///   deadline, 10.. handshake and other errors);
    /// * `clk` r=0: the DCLK count (1-based) after which the per-bit sample
    ///   first read PB2 low (it fell between the samples after `clk-1` and
    ///   `clk`); otherwise DCLKs sent in the data and padding (r=4: whole
    ///   bytes x 8);
    /// * `us` stream start to the release of DCLK / DATA0 (r=2: to this line);
    /// * `w` us from the last nCONFIG release (the handshake's) to the stream
    ///   start: nSTATUS rise + line samples + the attempt's wait + making the
    ///   source (0 = no stream);
    /// * `pw` CPU cycles (96 MHz) from the first low sample to PB2 read high
    ///   in the post-release watch (4294967295 = none: no drop, or no rise
    ///   within 50 ms); the pulse width to +- one bit time;
    /// * `pb2` / `pb1` at the release of DCLK / DATA0 (false if not sampled,
    ///   see `f` bit 4); `pa23` every byte check read PA23 at the last level
    ///   written;
    /// * `f` bit 0 deadline passed, 1 PA25 read low at a byte check, 2 PB1 seen
    ///   high in the watch, 3 the watch ran, 4 the end sample was taken, 5 more
    ///   than one PB2 edge in the watch.
    ///
    /// RTT: the format string is interned; the arguments are 22 bytes, with
    /// the 2-byte index and rzcobs (one byte per 7 at worst) and the frame
    /// end at most 29 bytes a line (main_sweep3 sums the run).
    #[cfg(feature = "ps-sweep3")]
    pub fn log3(id: u32, r: &Result<psload::LoadStats, super::GuardedError>) -> psload::sweep3::Rec {
        use super::GuardedError as G;
        use psload::sweep3 as t;
        use psload::PsError;
        let bit = BIT_CLK.load(Relaxed);
        let tripped = TRIPPED.load(Relaxed) || DROP_TRIPPED.load(Relaxed);
        let code = t::result_code(r, bit != NONE, tripped);
        let checks = CHECKS.load(Relaxed);
        let clk = if bit != NONE {
            bit
        } else {
            match r {
                Ok(s) => s.bytes * 8 + s.padding,
                Err(G::Load(PsError::ConfDoneTimeout { padding })) => checks * 8 + padding,
                Err(G::Load(PsError::NstatusDropped { byte })) => byte * 8,
                _ => checks * 8,
            }
        };
        let streamed = STREAMING.load(Relaxed);
        let end = END_CYC.load(Relaxed);
        let t = if end != NONE {
            end
        } else if streamed {
            DWT::cycle_count().wrapping_sub(T0.load(Relaxed))
        } else {
            0
        };
        let w = W_CYC.load(Relaxed);
        let w = if streamed && w != NONE { us(w) } else { 0 };
        let after = AFTER_DONE.load(Relaxed);
        let rise = AFTER_RISE_CYC.load(Relaxed);
        let drop = DROP_CYC.load(Relaxed);
        let pw = if after && rise != NONE && drop != NONE {
            AFTER_T0.load(Relaxed).wrapping_add(rise).wrapping_sub(T0.load(Relaxed).wrapping_add(drop))
        } else {
            NONE
        };
        let end_valid = end != NONE;
        let endb = END_PIOB.load(Relaxed);
        let flags = tripped as u8
            | ((PA25_LOW_N.load(Relaxed) != 0) as u8) << 1
            | (AFTER_PB1_SEEN_HIGH.load(Relaxed) as u8) << 2
            | (after as u8) << 3
            | (end_valid as u8) << 4
            | ((AFTER_PB2_EDGES.load(Relaxed) > 1) as u8) << 5;
        let end_high = end_valid && endb & NSTATUS_BIT != 0;
        // `ps-sweep7`: the CONF_DONE guard tripped in this attempt (it ends
        // the sweep, so at most one attempt has it): its own result code and
        // flag bit 6, and a line of its own before the attempt line. `clk`
        // is then the guard's clock.
        #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
        let (code, clk, flags) = if super::CD_TRIPPED.load(Relaxed) {
            let c = super::CD_CLK.load(Relaxed);
            let by_bit = super::CD_BY_BIT.load(Relaxed);
            #[cfg(feature = "ps-sweep7")]
            defmt::error!(
                "PF s7 CONFDONE_TRIP at clk {=u32} a={=u8} bit={=bool} (DCLK stopped, nCONFIG low, run ends)",
                c,
                id as u8,
                by_bit
            );
            #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
            defmt::error!(
                "PF s8 CONFDONE_TRIP at clk {=u32} a={=u8} bit={=bool} (DCLK stopped, nCONFIG low, run ends)",
                c,
                id as u8,
                by_bit
            );
            #[cfg(feature = "ps-sweep9")]
            defmt::error!(
                "PF s9 CONFDONE_TRIP at clk {=u32} a={=u8} bit={=bool} (DCLK stopped, nCONFIG low, run ends)",
                c,
                id as u8,
                by_bit
            );
            (psload::sweep7::RC_CONFDONE_TRIP, c, flags | 1 << 6)
        } else {
            (code, clk, flags)
        };
        #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
        info!(
            "PF s3 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(feature = "ps-sweep4")]
        info!(
            "PF s4 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(feature = "ps-sweep5")]
        info!(
            "PF s5 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(feature = "ps-sweep6")]
        info!(
            "PF s6 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(feature = "ps-sweep7")]
        info!(
            "PF s7 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
        info!(
            "PF s8 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        #[cfg(feature = "ps-sweep9")]
        info!(
            "PF s9 a={=u8} r={=u8} clk={=u32} us={=u32} w={=u32} pw={=u32} pb2={=bool} pb1={=bool} pa23={=bool} f={=u8}",
            id as u8,
            code,
            clk,
            us(t),
            w,
            pw,
            end_high,
            end_valid && endb & CONF_DONE_BIT != 0,
            PA23_HIGH_N.load(Relaxed) == PA23_EXPECT.load(Relaxed),
            flags
        );
        reset();
        t::Rec { ran: true, code, clk, end_nstatus_high: end_high }
    }

    /// PA25 during the stream; after any load, failed or not.
    pub fn log_stream() {
        let n = PA25_LOW_N.load(Relaxed);
        if n == 0 {
            info!("PF diag PA25 low during stream: 0");
        } else {
            warn!("PF diag PA25 low during stream: {} byte checks, first at byte {}", n, PA25_FIRST.load(Relaxed));
        }
    }

    /// The NstatusDropped report: when, and what PB2 / PB1 did afterwards.
    pub fn log_drop() {
        let c = DROP_CYC.load(Relaxed);
        if c != NONE {
            let b = DROP_PIOB.load(Relaxed);
            warn!(
                "PF diag drop: byte {} at {} us after stream start; PB2={} PB1={} PA25={} tripped={}",
                DROP_BYTE.load(Relaxed),
                us(c),
                b & NSTATUS_BIT != 0,
                b & CONF_DONE_BIT != 0,
                DROP_PIOA.load(Relaxed) & NCONFIG_BIT != 0,
                DROP_TRIPPED.load(Relaxed)
            );
        }
        if AFTER_SKIPPED_TRIP.load(Relaxed) {
            warn!("PF diag after release: skipped (deadline tripped)");
        } else if AFTER_DONE.load(Relaxed) {
            let r = AFTER_RISE_CYC.load(Relaxed);
            let e = AFTER_PIOB_END.load(Relaxed);
            warn!(
                "PF diag after release ({} us, PA25 released): PB2 high at {} us (-1 never), PB2 edges {}, PB1 seen high={}, end PB2={} PB1={}, PA25 low samples {}",
                us(AFTER_CYC.load(Relaxed)),
                if r == NONE { -1 } else { us(r) as i32 },
                AFTER_PB2_EDGES.load(Relaxed),
                AFTER_PB1_SEEN_HIGH.load(Relaxed),
                e & NSTATUS_BIT != 0,
                e & CONF_DONE_BIT != 0,
                AFTER_PA25_LOW_N.load(Relaxed)
            );
        }
    }
}

/// `ps-sweep` / `ps-sweep2`: one power-up, [`sweep::N`] PS attempts on the
/// same five lines (PA23 DATA0, PA24 DCLK, PA25 nCONFIG sink-only, PB2
/// nSTATUS, PB1 CONF_DONE), each with its own data pattern and cut short
/// (`sweep::cut`) so the FPGA cannot finish configuring -- except
/// `ps-sweep2` attempt 12, the whole stream, run only when attempts 10 and
/// 11 pass the gate (`sweep::Gate`). Line format: `diag::log_sweep`.
///
/// `ps-sweep` asked whether the FPGA sees PA23 at all, or rejects the header
/// at a fixed place whatever the data (runs 1-3: byte 73 at 6.4 MHz and
/// ~0.43 MHz, LSB and MSB first). Answer (2026-11-24): PA23 is DATA0; the
/// real stream drops nSTATUS before byte 73, 00 / ff never drop, a 32-byte
/// prefix moves it to 105 and a 14-byte one to 87; bytes 1, 4, 0x20 and 12
/// changed nothing; the pulse ends by itself ~15 us after the release.
/// `ps-sweep2` asks which header bytes the drop depends on, and what the
/// FPGA does when the clock keeps going through the pulse.
#[cfg(feature = "ps-sweep")]
mod sweep {
    use super::{diag, fpga_off, RegPins, NCONFIG_ARMED, TRIPPED};
    use crate::cyclone;
    use core::cell::Cell;
    use core::sync::atomic::Ordering;
    use defmt::info;
    use embassy_time::Instant;
    use psload::{guarded, BitOrder, PsProfile, PsSource};

    #[cfg(not(feature = "ps-sweep2"))]
    pub const N: u32 = 11;
    #[cfg(feature = "ps-sweep2")]
    pub const N: u32 = 13;
    /// Bytes per cut attempt. Runs 1-3 dropped at byte 73; the AG16K's
    /// 552,352 can never be reached.
    pub const BYTES: u32 = 1024;

    /// No zero padding after the cut: an attempt the FPGA does not reject
    /// ends right after the data as `ConfDoneTimeout { padding: 0 }` (the
    /// padding loop checks CONF_DONE and nSTATUS, then stops at the cap of
    /// 0, before any clock). The 64 trailing clocks follow CONF_DONE only.
    const PROFILE: PsProfile = PsProfile { pad_cap_clocks: 0, ..cyclone::PROFILE };

    /// The patterns below are worked out against this bitstream (the stage-0
    /// f377fe36... build): rbf bytes 0-5 `69 7e 3c 5a 80 0a`, 12-13 `00 c0`,
    /// 0x20 `44`, 0x28 `45`.
    const _: () = assert!(
        super::params::RBF_CKSUM == 2_379_527_099,
        "ps-sweep: patterns are for the stage-0 bitstream f377fe36 (cksum 2379527099)"
    );
    const HEAD: [u8; 64] = super::params::RBF_HEAD;
    const _: () = assert!(
        HEAD[0] == 0x69
            && HEAD[1] == 0x7e
            && HEAD[2] == 0x3c
            && HEAD[3] == 0x5a
            && HEAD[4] == 0x80
            && HEAD[5] == 0x0a
            && HEAD[12] == 0x00
            && HEAD[0x20] == 0x44
            && HEAD[0x28] == 0x45,
        "ps-sweep: the rbf header bytes the patterns rely on have changed"
    );

    /// Which bit of a byte goes out last on DATA0 (and stays there until the
    /// next byte check).
    const LAST_BIT: u8 = match PROFILE.bit_order {
        BitOrder::LsbFirst => 7,
        BitOrder::MsbFirst => 0,
    };

    // ---- ps-sweep (first set) --------------------------------------------

    /// The 14 bytes Supra puts in front of the bitstream in
    /// `fpga/pinfind/build/supra/PinFind_master.bin` (the AS-flash image; the
    /// rest of that file is `PinFind.bin`), in `.bin` byte order.
    #[cfg(not(feature = "ps-sweep2"))]
    const AS_PREFIX_BIN: [u8; 14] = [0x55, 0x55, 0x00, 0x00, 0x0e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    /// The same in `.rbf` byte order (each byte bit-reversed, as the `.rbf`
    /// is of the `.bin`): `aa aa 00 00 70 00 ...`.
    #[cfg(not(feature = "ps-sweep2"))]
    const AS_PREFIX_RBF: [u8; 14] = {
        let mut o = [0u8; 14];
        let mut i = 0;
        while i < 14 {
            o[i] = AS_PREFIX_BIN[i].reverse_bits();
            i += 1;
        }
        o
    };
    /// The compressed build's .bin byte 12 is `55` (this one: `00`); in rbf
    /// order `aa`.
    #[cfg(not(feature = "ps-sweep2"))]
    const COMPRESSED_FLAG_RBF: u8 = 0x55u8.reverse_bits();
    #[cfg(not(feature = "ps-sweep2"))]
    const RING: usize = 32;

    // ---- ps-sweep2 (second set) ------------------------------------------

    /// Attempt 11 sends the first [`REPEAT`] real bytes, then the stream
    /// again from byte 0 (delayed through the ring).
    #[cfg(feature = "ps-sweep2")]
    const REPEAT: usize = 96;
    #[cfg(feature = "ps-sweep2")]
    const RING: usize = 128;
    #[cfg(feature = "ps-sweep2")]
    const _: () = assert!(RING >= REPEAT && RING.is_power_of_two());
    /// The attempts that keep clocking through an nSTATUS pulse.
    #[cfg(feature = "ps-sweep2")]
    pub const fn continues(id: u32) -> bool {
        matches!(id, 10..=12)
    }
    #[cfg(not(feature = "ps-sweep2"))]
    pub const fn continues(_id: u32) -> bool {
        false
    }
    /// The attempt that sends the whole stream (gated).
    #[cfg(feature = "ps-sweep2")]
    pub const FULL: u32 = 12;
    #[cfg(not(feature = "ps-sweep2"))]
    pub const FULL: u32 = u32::MAX;

    /// Bytes attempt `id` sends at most. The full attempt is bounded by the
    /// source (`raw_len`, checked by the precheck).
    pub const fn cut(id: u32) -> u32 {
        if id == FULL {
            u32::MAX
        } else {
            BYTES
        }
    }

    /// Pattern `id` over the real stream (`.rbf` byte view; the loader puts
    /// it on the wire in `PROFILE.bit_order`). One byte is taken from the
    /// LZMA source per byte out, whatever the pattern, so the per-byte timing
    /// is that of runs 2-3; a prefix or repeat delays the real bytes through
    /// a ring. R[i] is the real byte i.
    ///
    /// `ps-sweep`: 0 real (control); 1 all 00; 2 all ff; 3 32 x ff, then
    /// real from byte 0; 4 32 x 00, then real; 5 real, byte 1 = 00 (sync
    /// broken); 6 real, byte 4 ^ 01 (ID); 7 real, byte 0x20 ^ ff (first
    /// command word); 8 the AS prefix, then real; 9 real, byte 12 = aa
    /// (compressed flag, header only); 10 real again (repeatability).
    ///
    /// `ps-sweep2`: 0 real (control); 1-5 R[0..k) then 00 for k = 4, 0x0c,
    /// 0x20, 0x30, 0x40; 6 real, byte 0 = 00; 7 real, bytes 2-3 = 00; 8 real,
    /// byte 5 ^ ff; 9 real, byte 0x28 ^ ff; 10 real, continuing through
    /// nSTATUS low; 11 R[0..96) then R[0..) again, continuing; 12 the whole
    /// real stream, continuing (gated). All cut at 1024 bytes except 12.
    pub struct Pat<S> {
        id: u32,
        i: u32,
        inner: S,
        ring: [u8; RING],
        last: u8,
    }

    impl<S> Pat<S> {
        pub fn new(id: u32, inner: S) -> Self {
            Pat { id, i: 0, inner, ring: [0; RING], last: 0 }
        }
        /// How far the real bytes are delayed (0 = not at all).
        fn delay(&self) -> usize {
            #[cfg(not(feature = "ps-sweep2"))]
            return match self.id {
                3 | 4 => 32,
                8 => AS_PREFIX_RBF.len(),
                _ => 0,
            };
            #[cfg(feature = "ps-sweep2")]
            return match self.id {
                11 => REPEAT,
                _ => 0,
            };
        }

        #[cfg(not(feature = "ps-sweep2"))]
        #[inline(always)]
        fn pattern(&self, i: usize, real: u8, delayed: u8) -> u8 {
            match self.id {
                1 => 0x00,
                2 => 0xff,
                3 => if i < 32 { 0xff } else { delayed },
                4 => if i < 32 { 0x00 } else { delayed },
                5 => if i == 1 { 0x00 } else { real },
                6 => if i == 4 { real ^ 0x01 } else { real },
                7 => if i == 0x20 { real ^ 0xff } else { real },
                8 => if i < AS_PREFIX_RBF.len() { AS_PREFIX_RBF[i] } else { delayed },
                9 => if i == 12 { COMPRESSED_FLAG_RBF } else { real },
                _ => real,
            }
        }

        #[cfg(feature = "ps-sweep2")]
        #[inline(always)]
        fn pattern(&self, i: usize, real: u8, delayed: u8) -> u8 {
            let prefix = |k: usize| if i < k { real } else { 0x00 };
            match self.id {
                1 => prefix(0x04),
                2 => prefix(0x0c),
                3 => prefix(0x20),
                4 => prefix(0x30),
                5 => prefix(0x40),
                6 => if i == 0 { 0x00 } else { real },
                7 => if i == 2 || i == 3 { 0x00 } else { real },
                8 => if i == 5 { real ^ 0xff } else { real },
                9 => if i == 0x28 { real ^ 0xff } else { real },
                11 => if i < REPEAT { real } else { delayed },
                _ => real,
            }
        }
    }

    impl<S: PsSource> Iterator for Pat<S> {
        type Item = u8;
        #[inline(always)]
        fn next(&mut self) -> Option<u8> {
            if self.i >= cut(self.id) {
                return None;
            }
            let real = self.inner.next()?;
            let i = self.i as usize;
            let k = self.delay();
            // Read before write: with k == RING the slot holds real[i - k].
            let delayed = if k != 0 && i >= k { self.ring[(i - k) % RING] } else { 0 };
            if k != 0 {
                self.ring[i % RING] = real;
            }
            let b = self.pattern(i, real, delayed);
            if i > 0 {
                diag::expect_prev_last_bit(self.last >> LAST_BIT & 1 != 0);
            }
            self.last = b;
            self.i += 1;
            Some(b)
        }
    }

    impl<S: PsSource> PsSource for Pat<S> {
        fn failed(&self) -> bool {
            self.inner.failed()
        }
        fn produced(&self) -> u32 {
            self.i
        }
    }

    /// `ps-sweep2`'s gate for the full attempt, from the attempts that
    /// continue through the pulse at 1024 bytes:
    /// * 10 (real): ended without a drop at the cut (`ConfDoneTimeout`), PB2
    ///   high at the end, exactly one PB2 falling edge seen at the byte
    ///   checks, at most 3 checks low (one short pulse);
    /// * 11 (header twice): ended the same way, and no PB2 falling edge at
    ///   or after byte [`SECOND_DROP_FROM`] (the header sent again did not
    ///   make the FPGA reject it a second time).
    #[cfg(feature = "ps-sweep2")]
    pub const SECOND_DROP_FROM: u32 = REPEAT as u32 + 60;

    #[derive(Default)]
    struct Gate {
        ok10: Cell<bool>,
        ok11: Cell<bool>,
    }

    impl Gate {
        /// After attempt `i`, before its line resets the statistics.
        fn note(&self, i: u32, r: &Result<psload::LoadStats, super::GuardedError>) {
            #[cfg(feature = "ps-sweep2")]
            {
                use super::GuardedError as G;
                use psload::PsError;
                let s = diag::pb2_summary();
                let clean = matches!(r, Err(G::Load(PsError::ConfDoneTimeout { .. }))) && s.end_high;
                match i {
                    10 => self.ok10.set(clean && s.falls == 1 && s.low_checks <= 3),
                    11 => self.ok11.set(clean && (s.falls == 0 || s.last_fall < SECOND_DROP_FROM)),
                    _ => {}
                }
            }
            #[cfg(not(feature = "ps-sweep2"))]
            let _ = (i, r);
        }
        fn skip(&self, i: u32) -> bool {
            if i != FULL || (self.ok10.get() && self.ok11.get()) {
                return false;
            }
            info!("PF sweep p={=u8} skipped", i as u8);
            true
        }
    }

    /// The sweep, then nCONFIG low for good. Never returns. `raw_len` is the
    /// whole stream (precheck has decoded and checked all of it).
    pub fn run<S: PsSource>(raw_len: usize, mut make_source: impl FnMut() -> S) -> ! {
        let t0 = Instant::now();
        cortex_m::asm::delay(bootcore::part::MCK_HZ / 500); // 2 ms: inputs settle
        let mut clk = cyclone::McuClock;
        let gate = Gate::default();
        let end = guarded::guarded_sweep(
            &PROFILE,
            &mut RegPins,
            &mut clk,
            |i| if i == FULL { raw_len } else { cut(i) as usize },
            N,
            |i| {
                diag::set_continue(continues(i));
                Pat::new(i, make_source())
            },
            |i| gate.skip(i),
            |i, r| {
                diag::set_continue(false);
                gate.note(i, r);
                diag::log_sweep(i, r)
            },
        );
        diag::set_continue(false);
        // guarded_sweep has left nCONFIG low (or, refused at attempt 0,
        // released and disarmed); fpga_off keeps it so from here on.
        fpga_off();
        info!(
            "PF sweep end {} ms={=u32} tripped={=bool} ncfg_low={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed)
        );
        loop {
            fpga_off();
            cortex_m::asm::wfi();
        }
    }
}

// ---- ps-sweep3 ------------------------------------------------------------

#[cfg(feature = "ps-sweep3")]
mod s3params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep3.rs"));
}
/// The compressed stream's length (main.rs builds its decoder).
#[cfg(feature = "ps-sweep3")]
pub const COMP_RAW_LEN: usize = s3params::COMP_RAW_LEN;
/// `ps-sweep4`: the Cyclone II stream's head (`CYC_HEAD`, `CYC_CKSUM`),
/// generated by build.rs from OpenGDEMU.rbf into OUT_DIR.
#[cfg(feature = "ps-sweep4")]
mod s4params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep4.rs"));
}
/// `ps-sweep5`: the same constants for the 1024-byte head
/// (`pinfind_sweep5.rs`).
#[cfg(feature = "ps-sweep5")]
mod s4params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep5.rs"));
}
/// `ps-sweep6`: the same constants for the 2304-byte head
/// (`pinfind_sweep6.rs`).
#[cfg(feature = "ps-sweep6")]
mod s4params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep6.rs"));
}
/// `ps-sweep7`: the Cyclone II prefix's constants (`pinfind_sweep7.rs`;
/// the prefix itself is LZMA in flash, main.rs).
#[cfg(feature = "ps-sweep7")]
mod s7params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep7.rs"));
}
/// The prefix's length (main.rs builds its decoder).
#[cfg(feature = "ps-sweep7")]
pub const CYC7_LEN: usize = s7params::CYC7_LEN;
/// `ps-sweep8`: stage0.rbf's constants (`pinfind_sweep8.rs`; the stream
/// itself is LZMA in flash, main.rs).
#[cfg(feature = "ps-sweep8")]
mod s8params {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep8.rs"));
}
/// The stage-0 stream's length (main.rs builds its decoder).
#[cfg(feature = "ps-sweep8")]
pub const STG8_LEN: usize = s8params::STG8_LEN;
#[cfg(any(
    all(feature = "ps-sweep4", feature = "ps-sweep5"),
    all(feature = "ps-sweep4", feature = "ps-sweep6"),
    all(feature = "ps-sweep5", feature = "ps-sweep6"),
    all(feature = "ps-sweep7", any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6")),
    all(feature = "ps-sweep8", any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7"))
))]
compile_error!("ps-sweep4, ps-sweep5, ps-sweep6, ps-sweep7 and ps-sweep8 are separate builds: pick one");
#[cfg(any(
    all(feature = "ps-sweep10", feature = "ps-sweep11"),
    all(feature = "ps-sweep10", feature = "ps-sweep12"),
    all(feature = "ps-sweep11", feature = "ps-sweep12"),
    all(feature = "ps-run4", any(feature = "ps-sweep10", feature = "ps-sweep11", feature = "ps-sweep12"))
))]
compile_error!("ps-sweep10, ps-sweep11, ps-sweep12 and ps-run4 are separate builds: pick one");

/// `ps-sweep3`: one power-up, the 23 cut attempts of `psload::sweep3::ATTEMPTS`
/// and the gated full load (attempt 23), on the same five lines as before.
///
/// * Every cut attempt sends 1024 bytes built before its handshake from the
///   first 1024 bytes of the real or the compressed stream (flash tables
///   from build.rs, checked against the LZMA streams before anything is
///   driven) into a RAM buffer. One byte of the real LZMA stream is still
///   decoded per byte sent and thrown away, so every cut attempt, #17
///   included, has the per-byte timing of runs 2-5. The full load sends the
///   LZMA stream itself (the real one, or the compressed one: a different
///   decode cost per byte, so a longer gap between bytes; the bit time is
///   the same).
/// * Per attempt: its nCONFIG low time and wait before the first DCLK
///   (`guarded_sweep_planned`; nothing else changes).
/// * nSTATUS is sampled after every DCLK; the attempt stops at the first low
///   sample (no attempt continues through a pulse).
/// * The full load runs only on `psload::sweep3::pick`, with the 64 trailing
///   clocks after CONF_DONE and nCONFIG sunk right after; and only if the
///   deadline leaves time for it at [`FULL_NS_PER_BIT`].
#[cfg(feature = "ps-sweep3")]
mod sweep3 {
    use super::{diag, fpga_off, params, s3params, RegPins, DEADLINE, NCONFIG_ARMED, TICKS, TRIPPED};
    use crate::cyclone;
    use core::cell::{Cell, RefCell};
    use core::sync::atomic::Ordering;
    use defmt::info;
    use embassy_time::Instant;
    use psload::guarded::{self, AttemptPlan};
    #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
    use psload::sweep3 as t;
    /// `ps-sweep4`: the same run over the sweep-4 table.
    #[cfg(feature = "ps-sweep4")]
    use psload::sweep4 as t;
    /// `ps-sweep5`: the same run over the sweep-5 table.
    #[cfg(feature = "ps-sweep5")]
    use psload::sweep5 as t;
    /// `ps-sweep6`: the same run over the sweep-6 table (per-attempt lengths).
    #[cfg(feature = "ps-sweep6")]
    use psload::sweep6 as t;
    /// `ps-sweep7`: the same run over the sweep-7 table (the genuine
    /// Cyclone II prefix as a third source, the CONF_DONE guard).
    #[cfg(feature = "ps-sweep7")]
    use psload::sweep7 as t;
    /// `ps-sweep8`: the sweep-8 table (the EP2C5 stage-0 stream as a third
    /// source, the CONF_DONE guard in the cut attempts) and its gated full
    /// load (`full8`).
    #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
    use psload::sweep8 as t;
    /// `ps-sweep9`: the two gate attempts of `psload::sweep9` (sweep 8's #0
    /// and #2) and its phased full load with the candidate-line
    /// measurements (`full9`, `super::m9`).
    #[cfg(all(feature = "ps-sweep9", not(any(feature = "ps-sweep10", feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))))]
    use psload::sweep9 as t;
    /// `ps-sweep10`: the same gate (`psload::sweep10` re-exports sweep 9),
    /// this run's budget, and the ten pull-up code variants instead of the
    /// phased load (`full10`, `super::v10`).
    #[cfg(feature = "ps-sweep10")]
    use psload::sweep10 as t;
    /// `ps-sweep11`: the same gate (`psload::sweep11` re-exports sweep 9),
    /// this run's budget, and the scan core with its tests (`full11`,
    /// `super::v11`, `super::s11`).
    #[cfg(feature = "ps-sweep11")]
    use psload::sweep11 as t;
    /// `ps-sweep12`: the same gate (`psload::sweep12` re-exports sweep 11
    /// and so sweep 9), this run's budget, and the three scan2 variants
    /// with their tests (`full12`, `super::v12`, `super::s12`).
    #[cfg(feature = "ps-sweep12")]
    use psload::sweep12 as t;
    /// `ps-run4`: the same gate (`psload::run4` re-exports sweep 11 and so
    /// sweep 9), this run's budget, and the v55g load with the gated G1
    /// walk (`full_r4`, `super::v4`, `super::r4`).
    #[cfg(feature = "ps-run4")]
    use psload::run4 as t;
    use psload::sweep3::{Pick, Rec, CUT};
    use psload::{BitOrder, PsProfile, PsSource};

    /// The table is worked out against these two streams.
    const _: () = assert!(
        params::RBF_CKSUM == 2_379_527_099,
        "ps-sweep3: the table is for the stage-0 bitstream f377fe36 (cksum 2379527099)"
    );
    const _: () = assert!(
        s3params::COMP_CKSUM == 1_464_191_408 && s3params::COMP_RAW_LEN == 272_727,
        "ps-sweep3: the compressed stream must be 7b42e69a (cksum 1464191408, 272727 bytes)"
    );
    /// The heads are rbf bytes, which go out bit 0 first.
    const _: () = assert!(matches!(cyclone::PROFILE.bit_order, BitOrder::LsbFirst));

    /// Cut attempts: no padding (a stream the FPGA keeps ends right after
    /// its data as `ConfDoneTimeout { padding: 0 }`).
    #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
    const PROFILE: PsProfile = PsProfile { pad_cap_clocks: 0, ..cyclone::PROFILE };
    /// `ps-sweep7`: and no trailing clocks at all, so a CONF_DONE seen high
    /// at a byte check or after the data is never followed by the
    /// initialisation clocks the loader gives a finished load. (`ps-sweep8`:
    /// the same for its cut attempts; its full load takes only this
    /// profile's waits and bit time: `psload::sweep8::full_load` has its own
    /// padding (<= 64 DATA = 1 clocks, watched) and no retry.)
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    const PROFILE: PsProfile = PsProfile { pad_cap_clocks: 0, extra_clocks: 0, ..cyclone::PROFILE };
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    const _: () = assert!(PROFILE.extra_clocks == 0 && PROFILE.pad_cap_clocks == 0);
    #[cfg(feature = "ps-sweep8")]
    const _: () = assert!(matches!(PROFILE.bit_order, BitOrder::LsbFirst), "stage0.rbf goes out bit 0 first");
    /// The bit time the full load's time check assumes. Runs 2-5: ~2.2-2.3
    /// us a bit in the bit loop, 2.8-3.1 us a bit over whole bytes (LZMA and
    /// the byte checks); a margin on top. The real stream: 15.5 s + margin
    /// against ~27 s left after the sweep.
    pub const FULL_NS_PER_BIT: u64 = 3_500;
    /// Time left at the start of the full load beyond its estimate.
    const FULL_MARGIN_MS: u64 = 2_000;

    /// `ps-sweep4` / `ps-sweep5`: no full load, whatever the attempts do.
    #[cfg(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6"))]
    const _: () = {
        const R: Rec = Rec { ran: true, code: psload::sweep3::RC_CLEAN, clk: 8192, end_nstatus_high: true };
        assert!(matches!(t::pick(&[R; t::ATTEMPTS.len()]), Pick::None));
        assert!(t::N == t::N_CUT + 1 && t::CYC_LEN == super::s4params::CYC_HEAD.len());
    };
    #[cfg(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6"))]
    static CYC_HEAD: [u8; t::CYC_LEN] = super::s4params::CYC_HEAD;

    /// `ps-sweep7`: no full load; the embedded prefix is the table's, and
    /// the file it was cut from the one psload's offsets are for; never the
    /// final frames (psload::sweep7 checks the table against the same
    /// bounds).
    #[cfg(feature = "ps-sweep7")]
    const _: () = {
        use super::s7params as p;
        const R: Rec = Rec { ran: true, code: psload::sweep3::RC_CLEAN, clk: 8192, end_nstatus_high: true };
        assert!(matches!(t::pick(&[R; t::ATTEMPTS.len()]), Pick::None));
        assert!(t::N == t::N_CUT + 1);
        assert!(p::CYC7_LEN == t::CYC_LEN && p::CYC7_LEN == t::MAX_CUT, "embedded prefix = the longest attempt");
        assert!(p::CYC7_FILE_LEN == t::CYC_FILE_LEN && p::CYC7_FILE_CKSUM == t::CYC_FILE_CKSUM, "the file of the table");
        assert!(p::CYC7_FRAME1269_END == t::FRAME1269_END && p::CYC7_FF_TAIL == t::FF_TAIL);
        assert!(p::CYC7_LEN <= p::CYC7_FRAME1269_END, "never past frame 1269's end");
        assert!(p::CYC7_LEN < p::CYC7_FF_TAIL && p::CYC7_LEN < p::CYC7_FILE_LEN, "never the ff tail / whole file");
        let mut i = 0;
        while i < t::ATTEMPTS.len() {
            assert!(t::ATTEMPTS[i].cut as usize <= p::CYC7_LEN);
            i += 1;
        }
    };

    /// `ps-sweep8`: the embedded stream is the table's file, whole; every
    /// cut attempt stops at or before the end of frame 1268; the gate of a
    /// sweep that did exactly what the model says is open, and closed for
    /// any one attempt off.
    #[cfg(feature = "ps-sweep8")]
    const _: () = {
        use super::s8params as p;
        assert!(t::N == t::N_CUT + 1 && t::FULL == t::N_CUT);
        assert!(p::STG8_LEN == t::STG_LEN && p::STG8_LEN == t::STG_FILE_LEN, "the whole file of the table");
        assert!(p::STG8_CKSUM == t::STG_FILE_CKSUM, "the file of the table");
        assert!(p::STG8_FRAME1268_END == t::FRAME1268_END && p::STG8_FRAME1269_END == t::FRAME1269_END);
        assert!(p::STG8_FF_TAIL == t::FF_TAIL);
        assert!(t::MAX_CUT <= p::STG8_FRAME1268_END && t::MAX_CUT < p::STG8_FF_TAIL);
        let mut i = 0;
        while i < t::ATTEMPTS.len() {
            assert!(t::ATTEMPTS[i].cut as usize <= p::STG8_FRAME1268_END);
            i += 1;
        }
    };
    /// `ps-sweep8-d6`: the header patch (bytes 0x11, 0x1a, 0x23 DE -> D6)
    /// on every stage-0 byte sent; off by default.
    #[cfg(feature = "ps-sweep8")]
    const D6: bool = cfg!(feature = "ps-sweep8-d6");

    static REAL_HEAD: [u8; CUT] = s3params::REAL_HEAD;
    static COMP_HEAD: [u8; CUT] = s3params::COMP_HEAD;
    /// The window cut attempts are built in: [`CUT`] bytes, `ps-sweep6`
    /// its longest attempt. (`ps-sweep7` has none: every attempt streams
    /// from its LZMA source.)
    #[cfg(not(any(feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
    const BUF_LEN: usize = CUT;
    #[cfg(feature = "ps-sweep6")]
    const BUF_LEN: usize = t::MAX_CUT;
    /// The bytes of the current cut attempt (.bss, 1 KB; `ps-sweep6` 2.25 KB).
    #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
    static mut BUF: [u8; BUF_LEN] = [0; BUF_LEN];

    /// Bytes cut attempt `a` sends: [`CUT`], `ps-sweep6` / `ps-sweep7` its
    /// own length.
    #[cfg(not(any(feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
    fn cut_len(_a: &t::Attempt) -> usize {
        CUT
    }
    #[cfg(any(feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8"))]
    fn cut_len(a: &t::Attempt) -> usize {
        a.cut as usize
    }
    #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
    const _: () = assert!(BUF_LEN >= CUT);

    /// What attempt 23 sends, once the gate has chosen.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Full {
        None,
        Real,
        Comp,
    }

    /// An attempt's bytes. `cut`: the first `len` bytes of [`BUF`], one byte
    /// of `inner` (the real stream) decoded and dropped per byte; else
    /// `inner` itself.
    ///
    /// `ps-sweep7`: no window. `cut`: the first `len` bytes of `inner`
    /// itself (the AG16K stream for a control, the Cyclone II prefix for a
    /// genuine attempt), with `flips` applied.
    pub struct Src3<S> {
        inner: S,
        cut: bool,
        len: u32,
        i: u32,
        last: u8,
        #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
        flips: &'static [psload::sweep7::Flip],
        /// `ps-sweep8`: a stage-0 stream source: [`D6`] applies.
        #[cfg(feature = "ps-sweep8")]
        stg: bool,
    }

    impl<S: PsSource> Iterator for Src3<S> {
        type Item = u8;
        #[inline(always)]
        fn next(&mut self) -> Option<u8> {
            if self.cut && self.i >= self.len {
                return None;
            }
            let real = self.inner.next()?;
            #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
            let b = if self.cut { unsafe { (*core::ptr::addr_of!(BUF))[self.i as usize] } } else { real };
            #[cfg(feature = "ps-sweep7")]
            let b = psload::sweep7::flip(self.flips, self.i, real);
            #[cfg(feature = "ps-sweep8")]
            let b = psload::sweep8::stg_byte(self.flips, self.i, real, D6 && self.stg);
            if self.i > 0 {
                // LSB first: bit 7 is the last on DATA0 (`expect_prev_last_bit`).
                diag::expect_prev_last_bit(self.last >> 7 & 1 != 0);
            }
            self.last = b;
            self.i += 1;
            Some(b)
        }
    }

    impl<S: PsSource> PsSource for Src3<S> {
        fn failed(&self) -> bool {
            self.inner.failed()
        }
        fn produced(&self) -> u32 {
            self.i
        }
    }

    /// The first [`CUT`] bytes of a fresh source must be `head`. Returns the
    /// first offset that differs (or `CUT as u16` if the source ended early).
    pub fn check_head<S: PsSource>(mut src: S, head: &[u8; CUT]) -> Option<u16> {
        for (i, &want) in head.iter().enumerate() {
            match src.next() {
                Some(b) if b == want => {}
                _ => return Some(i as u16),
            }
        }
        None
    }

    /// `ps-sweep8`: the gate of the full load, asked once after #6's report
    /// (the sweep then skips attempt FULL: `None`). `psload::sweep8::gate`
    /// (every cut attempt exactly as predicted) and the time left before the
    /// deadline hook against the full load's budget. Logs the verdict and
    /// one line per attempt that missed.
    #[cfg(feature = "ps-sweep8")]
    fn gate8(recs: &[Rec; t::ATTEMPTS.len()], go: &Cell<Option<bool>>) -> Option<AttemptPlan> {
        let fail = t::gate(recs);
        let left_ms = DEADLINE.load(Ordering::Relaxed).saturating_sub(TICKS.load(Ordering::Relaxed));
        let need_ms = (t::BUDGET_FULL_MS + FULL_MARGIN_MS) as u32;
        let ok = fail == 0 && left_ms >= need_ms;
        let full = if ok {
            1u8
        } else if fail != 0 {
            0
        } else {
            3
        };
        #[cfg(not(feature = "ps-sweep9"))]
        info!(
            "PF s8 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32} fail={=u8} need_ms={=u32}",
            t::controls_agree(recs),
            if fail == 0 { t::FULL as u8 } else { 255 },
            full,
            left_ms,
            fail,
            need_ms
        );
        #[cfg(feature = "ps-sweep9")]
        info!(
            "PF s9 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32} fail={=u8} need_ms={=u32}",
            t::controls_agree(recs),
            if fail == 0 { t::FULL as u8 } else { 255 },
            full,
            left_ms,
            fail,
            need_ms
        );
        for (i, a) in t::ATTEMPTS.iter().enumerate() {
            if fail & 1 << i != 0 {
                let r = &recs[i];
                #[cfg(not(feature = "ps-sweep9"))]
                info!(
                    "PF s8 gate miss a={=u8} want_drop={=bool} want={=u32} ran={=bool} r={=u8} clk={=u32} pb2={=bool}",
                    i as u8,
                    a.expect.is_some(),
                    a.expect.unwrap_or(a.cut * 8),
                    r.ran,
                    r.code,
                    r.clk,
                    r.end_nstatus_high
                );
                #[cfg(feature = "ps-sweep9")]
                info!(
                    "PF s9 gate miss a={=u8} want_drop={=bool} want={=u32} ran={=bool} r={=u8} clk={=u32} pb2={=bool}",
                    i as u8,
                    a.expect.is_some(),
                    a.expect.unwrap_or(a.cut * 8),
                    r.ran,
                    r.code,
                    r.clk,
                    r.end_nstatus_high
                );
            }
        }
        go.set(Some(ok));
        None
    }

    /// `ps-sweep8`: the one full load of stage0.rbf (the whole embedded
    /// stream, `D6` patched if the feature is on), never retried:
    /// `psload::sweep8::full_load` with this sweep's profile (waits, bit
    /// time), PB1 / PB2 read together after every DCLK (`LinePins`).
    /// CONF_DONE high: the clock stops at that edge, DCLK / DATA0 go back to
    /// inputs, the clock is logged, nCONFIG stays released 1 s (5 samples),
    /// then is sunk; else (data and <= 64 DATA = 1 clocks out, or nSTATUS
    /// low) nCONFIG is sunk at once. 4 samples after nCONFIG low. Returns
    /// the result code (`FR_*`).
    #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
    fn full8<S: PsSource>(clk: &mut cyclone::McuClock, make_stg: &mut impl FnMut() -> S) -> u8 {
        let t0 = Instant::now();
        let r = psload::sweep8::full_load(
            &PROFILE,
            &mut RegPins,
            clk,
            t::STG_LEN,
            || Src3 { inner: make_stg(), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: true },
            |r| {
                defmt::warn!(
                    "PF s8 CONF_DONE high at clk {=u32} (bytes {=u32}, pad {=u32}, lines {=u8}): DCLK stopped, lines released; nCONFIG released 1 s, then low",
                    r.clk,
                    r.bytes,
                    r.pad,
                    r.stop
                );
            },
        );
        info!(
            "PF s8 full r={=u8} clk={=u32} bytes={=u32} pad={=u32} stop={=u8} tripped={=bool} ms={=u32} hold={=[u8]} post={=[u8]}",
            r.code,
            r.clk,
            r.bytes,
            r.pad,
            r.stop,
            r.tripped,
            (Instant::now() - t0).as_millis() as u32,
            &r.hold[..],
            &r.post[..]
        );
        if let Some(g) = r.guard {
            defmt::warn!("PF s8 full guard {}", g);
        }
        r.code
    }

    /// `ps-sweep9`: the one phased full load of stage0.rbf with the
    /// candidate-line measurements (`psload::sweep9::full_load`, the
    /// measurement `super::m9::phase`), never retried. `M_U` with nCONFIG
    /// low; the stream to the DCLK sample that sees CONF_DONE; `M_C0`; the
    /// rest of the file (real bits, nSTATUS watched); `M_C1`; 512 DATA = 1
    /// clocks; `M_C2`; nCONFIG low, the post samples; `M_U2`. The hold
    /// (CONF_DONE to nCONFIG low) is capped twice: by psload's accounting
    /// (900 ms) and by the SysTick hook (`m9::HOLD_DEADLINE`, 1 s, armed
    /// at the start of `M_C0`). Everything is logged afterwards, with
    /// nCONFIG low. Returns the load's code (`FR_*`).
    #[cfg(all(feature = "ps-sweep9", not(any(feature = "ps-sweep10", feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))))]
    fn full9<S: PsSource>(clk: &mut cyclone::McuClock, make_stg: &mut impl FnMut() -> S) -> u8 {
        let t0 = Instant::now();
        let r = psload::sweep9::full_load(
            &PROFILE,
            &mut RegPins,
            clk,
            t::STG_LEN,
            || Src3 { inner: make_stg(), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: true },
            |ph, l| {
                if ph == psload::sweep9::PH_C0 {
                    // CONF_DONE has just stopped the clock: the hold starts.
                    super::m9::hold_start();
                }
                super::m9::phase(ph, l)
            },
        );
        super::m9::hold_over();
        let ms = (Instant::now() - t0).as_millis() as u32;
        super::fpga_off();
        info!(
            "PF s9 full r={=u8} clk={=u32} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} tripped={=bool} htrip={=bool} ms={=u32} ran={=u8} lines={=[u8]} at={=[?]} post={=[u8]}",
            r.a.code,
            r.a.clk,
            r.a.bytes,
            r.a.pad,
            r.a.stop,
            r.rest,
            r.rest_code,
            r.extra,
            r.extra_code,
            r.hold_us,
            r.a.tripped,
            super::m9::hold_tripped(),
            ms,
            r.ran,
            &r.lines[..],
            &r.at_us[..],
            &r.a.post[..]
        );
        if let Some(g) = r.a.guard {
            defmt::warn!("PF s9 full guard {}", g);
        }
        super::m9::log_results(r.ran);
        r.a.code
    }

    /// `ps-sweep10`: the ten pull-up code variants with measurement M after
    /// each (`psload::sweep10::run10`, the measurement `super::m9::phase`),
    /// never retried. `M_U` with nCONFIG low; per variant k: the stream to
    /// the DCLK sample that sees CONF_DONE (the hold's SysTick cap armed
    /// there, `m9::hold_start`), the rest of the file, 512 DATA = 1 clocks,
    /// M, nCONFIG low, the post samples, then its log lines (nCONFIG low);
    /// `M_U2`. A variant starts only if the deadline leaves its budget.
    /// Returns the number of variants measured.
    #[cfg(feature = "ps-sweep10")]
    fn full10(clk: &mut cyclone::McuClock) -> u8 {
        use psload::sweep10 as t10;
        let t0 = Instant::now();
        let vt0 = Cell::new(Instant::now());
        let run = t10::run10(
            &PROFILE,
            &mut RegPins,
            clk,
            |k| Src3 { inner: super::v10::source(k), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: false },
            |k| {
                // nCONFIG is low here (after M_U or the variant before).
                let left_ms = DEADLINE.load(Ordering::Relaxed).saturating_sub(TICKS.load(Ordering::Relaxed));
                let need_ms = (t10::VAR_BUDGET_MS + t10::VAR_MARGIN_MS) as u32;
                vt0.set(Instant::now());
                if left_ms < need_ms {
                    info!("PF s10 v k={=u8} not started: left_ms={=u32} need_ms={=u32}", k as u8, left_ms, need_ms);
                    return false;
                }
                true
            },
            super::m9::hold_start,
            super::m9::phase,
            |r| {
                // After nCONFIG low and the post samples.
                let k = r.k as usize;
                info!(
                    "PF s10 v k={=u8} r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} tripped={=bool} htrip={=bool} ms={=u32} meas={=bool} line={=u8} post={=[u8]}",
                    r.k,
                    r.a.code,
                    r.a.clk,
                    t10::VARIANTS[k].done_clk,
                    r.done_ok,
                    r.a.bytes,
                    r.a.pad,
                    r.a.stop,
                    r.rest,
                    r.rest_code,
                    r.extra,
                    r.extra_code,
                    r.hold_us,
                    r.a.tripped,
                    super::m9::hold_tripped(),
                    (Instant::now() - vt0.get()).as_millis() as u32,
                    r.measured,
                    r.line,
                    &r.a.post[..]
                );
                if let Some(g) = r.a.guard {
                    defmt::warn!("PF s10 v k={=u8} guard {}", r.k, g);
                }
                if r.measured {
                    super::m9::log_slot10(t10::slot_of(k));
                }
            },
        );
        super::m9::hold_over();
        let ms = (Instant::now() - t0).as_millis() as u32;
        super::fpga_off();
        for slot in [t10::SLOT_U, t10::SLOT_U2] {
            if run.ran & (1 << slot) != 0 {
                super::m9::log_slot10(slot);
            }
        }
        info!(
            "PF s10 run ran={=u16} nvar={=u8} nmeas={=u8} stop={=u8} at={=u8} tripped={=bool} htrip={=bool} ms={=u32}",
            run.ran,
            run.nvar,
            run.nmeas,
            run.stop,
            run.at,
            run.tripped,
            super::m9::hold_tripped(),
            ms
        );
        super::m9::log_collisions();
        run.nmeas
    }

    /// `ps-sweep11`: the scan core, once (`psload::sweep10::load_measure`
    /// with `psload::sweep11::SCAN`): the stream to the DCLK sample that
    /// sees CONF_DONE (the hold's SysTick cap armed there,
    /// `m9::hold_start_ms`), the rest of the file, 512 DATA = 1 clocks, the
    /// tests (`super::s11::tests`), nCONFIG low, the post samples; then the
    /// log lines (nCONFIG low). Returns 1 if the tests ran, else 0.
    #[cfg(feature = "ps-sweep11")]
    fn full11(clk: &mut cyclone::McuClock) -> u8 {
        use psload::sweep11 as t11;
        let t0 = Instant::now();
        let r = psload::sweep10::load_measure(
            &PROFILE,
            &mut RegPins,
            clk,
            t11::SCAN_TAG,
            t11::SCAN.len,
            t11::SCAN.done_clk,
            t11::SCAN_SLOT,
            || Src3 { inner: super::v11::source(), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: false },
            || super::m9::hold_start_ms(t11::HOLD_HARD_MS),
            &mut |_slot, l| super::s11::tests(l),
        );
        super::m9::hold_over();
        let ms = (Instant::now() - t0).as_millis() as u32;
        super::fpga_off();
        info!(
            "PF s11 load r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} tripped={=bool} htrip={=bool} ms={=u32} meas={=bool} line={=u8} post={=[u8]}",
            r.a.code,
            r.a.clk,
            t11::SCAN.done_clk,
            r.done_ok,
            r.a.bytes,
            r.a.pad,
            r.a.stop,
            r.rest,
            r.rest_code,
            r.extra,
            r.extra_code,
            r.hold_us,
            r.a.tripped,
            super::m9::hold_tripped(),
            ms,
            r.measured,
            r.line,
            &r.a.post[..]
        );
        if let Some(g) = r.a.guard {
            defmt::warn!("PF s11 load guard {}", g);
        }
        if r.measured {
            super::s11::log_results();
        }
        r.measured as u8
    }

    /// `ps-sweep12`: the three scan2 variants, v0, v1, v2, each with
    /// `psload::sweep10::load_measure` (sweep 8's start, the stream to the
    /// DCLK sample that sees CONF_DONE with the hold's SysTick cap armed
    /// there, the rest of the file, 512 DATA = 1 clocks, the tests
    /// `super::s12::tests`, nCONFIG low, the post samples), then its log
    /// lines (nCONFIG low). A variant starts only if the deadline leaves
    /// its budget, and only if nothing has tripped. Returns the number of
    /// variants whose tests ran.
    #[cfg(feature = "ps-sweep12")]
    fn full12(clk: &mut cyclone::McuClock) -> u8 {
        use psload::sweep12 as t12;
        let t0 = Instant::now();
        let mut nmeas = 0u8;
        let mut nvar = 0u8;
        let mut stop = t12::STOP_NONE;
        for k in 0..t12::NVAR {
            let left_ms = DEADLINE.load(Ordering::Relaxed).saturating_sub(TICKS.load(Ordering::Relaxed));
            let need_ms = (t12::VAR_BUDGET_MS + t12::VAR_MARGIN_MS) as u32;
            if TRIPPED.load(Ordering::Relaxed) {
                stop = t12::STOP_TRIP;
                break;
            }
            if left_ms < need_ms {
                info!("PF s12 v v={=u8} not started: left_ms={=u32} need_ms={=u32}", k as u8, left_ms, need_ms);
                stop = t12::STOP_TIME;
                break;
            }
            let vt0 = Instant::now();
            nvar += 1;
            let r = psload::sweep10::load_measure(
                &PROFILE,
                &mut RegPins,
                clk,
                t12::TAG0 + k as u8,
                t12::VARIANTS[k].len,
                t12::VARIANTS[k].done_clk,
                t12::SLOT,
                || Src3 { inner: super::v12::source(k), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: false },
                || super::m9::hold_start_ms(t12::HOLD_HARD_MS),
                &mut |_slot, l| super::s12::tests(k, l),
            );
            super::m9::hold_over();
            let ms = (Instant::now() - vt0).as_millis() as u32;
            // nCONFIG is low (load_measure's step 3); the bus lines released.
            super::s11::release_all();
            info!(
                "PF s12 load v={=u8} r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} tripped={=bool} htrip={=bool} ms={=u32} meas={=bool} line={=u8} post={=[u8]}",
                k as u8,
                r.a.code,
                r.a.clk,
                t12::VARIANTS[k].done_clk,
                r.done_ok,
                r.a.bytes,
                r.a.pad,
                r.a.stop,
                r.rest,
                r.rest_code,
                r.extra,
                r.extra_code,
                r.hold_us,
                r.a.tripped,
                super::m9::hold_tripped(),
                ms,
                r.measured,
                r.line,
                &r.a.post[..]
            );
            if let Some(g) = r.a.guard {
                defmt::warn!("PF s12 load v={=u8} guard {}", k as u8, g);
            }
            if r.measured {
                nmeas += 1;
                super::s12::log_results();
            }
        }
        super::fpga_off();
        info!(
            "PF s12 run nvar={=u8} nmeas={=u8} stop={=u8} tripped={=bool} htrip={=bool} ms={=u32}",
            nvar,
            nmeas,
            stop,
            TRIPPED.load(Ordering::Relaxed),
            super::m9::hold_tripped(),
            (Instant::now() - t0).as_millis() as u32
        );
        nmeas
    }

    /// `ps-run4`: the v55g image, once (`psload::sweep10::load_measure`
    /// with `psload::run4::V55G`): the stream to the DCLK sample that sees
    /// CONF_DONE (the hold's SysTick cap armed there), the rest of the
    /// file, 512 DATA = 1 clocks, the walk (`super::r4::tests`: R14
    /// released first on every exit), nCONFIG low, the post samples; then
    /// the log lines (nCONFIG low). Returns 1 if the walk ran, else 0.
    #[cfg(feature = "ps-run4")]
    fn full_r4(clk: &mut cyclone::McuClock) -> u8 {
        use super::r4sel as t4;
        let t0 = Instant::now();
        // `ps-run6h`: v55s from NETGD.BIT at B1's stage (variant bits
        // 22:20; default stage 4), the image B1 checked (`psload::b1::IMAGE`
        // = run4's V55S).
        #[cfg(feature = "ps-run6h")]
        let prof = psload::b1::profile(psload::run6h::vh_ps_stage(super::b3::var()));
        #[cfg(not(feature = "ps-run6h"))]
        let prof = PROFILE;
        #[cfg(feature = "ps-run6h")]
        let src = || super::b3::BitSource::new();
        #[cfg(not(feature = "ps-run6h"))]
        let src = || Src3 { inner: super::v4::source(), cut: false, len: 0, i: 0, last: 0, flips: &[], stg: false };
        let r = psload::sweep10::load_measure(
            &prof,
            &mut RegPins,
            clk,
            t4::TAG,
            t4::V55G.len,
            t4::V55G.done_clk,
            t4::SLOT,
            src,
            || super::m9::hold_start_ms(t4::HOLD_HARD_MS),
            &mut |_slot, l| super::rx::tests(l),
        );
        super::m9::hold_over();
        let ms = (Instant::now() - t0).as_millis() as u32;
        super::fpga_off();
        info!(
            "PF r4 load r={=u8} clk={=u32} pred={=u32} dok={=bool} bytes={=u32} pad={=u32} stop={=u8} rest={=u32} rc={=u8} extra={=u32} xc={=u8} hold_us={=u32} tripped={=bool} htrip={=bool} ms={=u32} meas={=bool} line={=u8} post={=[u8]}",
            r.a.code,
            r.a.clk,
            t4::V55G.done_clk,
            r.done_ok,
            r.a.bytes,
            r.a.pad,
            r.a.stop,
            r.rest,
            r.rest_code,
            r.extra,
            r.extra_code,
            r.hold_us,
            r.a.tripped,
            super::m9::hold_tripped(),
            ms,
            r.measured,
            r.line,
            &r.a.post[..]
        );
        if let Some(g) = r.a.guard {
            defmt::warn!("PF r4 load guard {}", g);
        }
        if r.measured {
            super::rx::log_results();
        }
        r.measured as u8
    }

    /// The sweep, then nCONFIG low for good. Never returns.
    pub fn run<S: PsSource>(
        raw_len: usize,
        mut make_real: impl FnMut() -> S,
        mut make_comp: impl FnMut() -> S,
        #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))] mut make_cyc: impl FnMut() -> S,
    ) -> ! {
        let t0 = Instant::now();
        cortex_m::asm::delay(bootcore::part::MCK_HZ / 500); // 2 ms: inputs settle
        // `ps-sweep7`: the CONF_DONE guard is live from here on (before the
        // first handshake, so every read of PB1 in the sweep is guarded).
        #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
        super::CD_GUARD.store(true, Ordering::Relaxed);
        let mut clk = cyclone::McuClock;
        let recs: RefCell<[Rec; t::ATTEMPTS.len()]> = RefCell::new([Rec::default(); t::ATTEMPTS.len()]);
        let full = Cell::new(Full::None);
        // `ps-sweep8`: no attempt streams the compressed stream or the whole
        // AG16K stream (the full load is stage0.rbf, `full8`).
        #[cfg(feature = "ps-sweep8")]
        let _ = (raw_len, &mut make_comp, &full);
        #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
        let make_src = |i: u32| {
            if i < t::N_CUT {
                let len = cut_len(&t::ATTEMPTS[i as usize]).min(BUF_LEN) as u32;
                Src3 { inner: make_real(), cut: true, len, i: 0, last: 0 }
            } else if full.get() == Full::Comp {
                Src3 { inner: make_comp(), cut: false, len: 0, i: 0, last: 0 }
            } else {
                Src3 { inner: make_real(), cut: false, len: 0, i: 0, last: 0 }
            }
        };
        // `ps-sweep7`: a control streams the AG16K stream's first 1024
        // bytes, a genuine attempt the Cyclone II prefix (at most its
        // CYC_LEN bytes, the decoder's own end) with its flips. The gate
        // never picks a full load; were this reached for one, it would be
        // the AG16K stream, as in sweeps 4-6.
        #[cfg(feature = "ps-sweep7")]
        let make_src = |i: u32| {
            if i < t::N_CUT {
                let a = &t::ATTEMPTS[i as usize];
                match a.src {
                    t::Src7::Real => {
                        let len = cut_len(a).min(CUT) as u32;
                        Src3 { inner: make_real(), cut: true, len, i: 0, last: 0, flips: &[] }
                    }
                    t::Src7::Cyc => {
                        let len = cut_len(a).min(t::CYC_LEN) as u32;
                        Src3 { inner: make_cyc(), cut: true, len, i: 0, last: 0, flips: a.flips }
                    }
                }
            } else if full.get() == Full::Comp {
                Src3 { inner: make_comp(), cut: false, len: 0, i: 0, last: 0, flips: &[] }
            } else {
                Src3 { inner: make_real(), cut: false, len: 0, i: 0, last: 0, flips: &[] }
            }
        };
        // `ps-sweep8`: as sweep 7, the stage-0 stream for the genuine
        // attempts (`D6` patched if the feature is on). The sweep never
        // asks for attempt `FULL` (its plan skips it): the full load is
        // `full8`, after the sweep.
        #[cfg(feature = "ps-sweep8")]
        let make_src = |i: u32| {
            let a = &t::ATTEMPTS[(i as usize).min(t::ATTEMPTS.len() - 1)];
            match a.src {
                t::Src8::Stg if i < t::N_CUT => {
                    let len = cut_len(a).min(t::MAX_CUT) as u32;
                    Src3 { inner: make_cyc(), cut: true, len, i: 0, last: 0, flips: a.flips, stg: true }
                }
                _ => {
                    let len = cut_len(a).min(CUT) as u32;
                    Src3 { inner: make_real(), cut: true, len, i: 0, last: 0, flips: &[], stg: false }
                }
            }
        };
        // `ps-sweep8`: the gate's verdict (set when the sweep asks for
        // attempt FULL, i.e. after #6's report with no stop): the full load
        // runs only if `Some(true)`.
        #[cfg(feature = "ps-sweep8")]
        let go8: Cell<Option<bool>> = Cell::new(None);
        #[cfg(not(feature = "ps-sweep8"))]
        let plan = |i: u32| {
            if i < t::N_CUT {
                let a = &t::ATTEMPTS[i as usize];
                // Before the handshake: building takes ~0.1 ms.
                #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
                t::build(a, &REAL_HEAD, &COMP_HEAD, unsafe { &mut *core::ptr::addr_of_mut!(BUF) });
                #[cfg(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6"))]
                t::build(a, &REAL_HEAD, &COMP_HEAD, &CYC_HEAD, unsafe { &mut *core::ptr::addr_of_mut!(BUF) });
                return Some(AttemptPlan {
                    raw_len: cut_len(a),
                    ncfg_low_us: a.ncfg_low_us,
                    post_nstatus_us: a.post_nstatus_us,
                    pad_cap_clocks: 0,
                });
            }
            let recs = recs.borrow();
            let pick = t::pick(&recs);
            let (kind, plan) = match pick {
                Pick::Real { from } => {
                    let a = &t::ATTEMPTS[from as usize];
                    (Full::Real, AttemptPlan {
                        raw_len,
                        ncfg_low_us: a.ncfg_low_us,
                        post_nstatus_us: a.post_nstatus_us,
                        pad_cap_clocks: cyclone::PROFILE.pad_cap_clocks,
                    })
                }
                Pick::Comp => (Full::Comp, AttemptPlan {
                    raw_len: s3params::COMP_RAW_LEN,
                    ncfg_low_us: t::NCFG_US,
                    post_nstatus_us: t::POST_US,
                    pad_cap_clocks: cyclone::PROFILE.pad_cap_clocks,
                }),
                Pick::None => (Full::None, AttemptPlan::from_profile(&PROFILE, 0)),
            };
            // Time left before the deadline hook, against the estimate.
            let left_ms =
                DEADLINE.load(Ordering::Relaxed).saturating_sub(TICKS.load(Ordering::Relaxed)) as u64;
            let need_ms = plan.raw_len as u64 * 8 * FULL_NS_PER_BIT / 1_000_000
                + (plan.ncfg_low_us + plan.post_nstatus_us) as u64 / 1_000
                + FULL_MARGIN_MS;
            #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
            let kind = if kind != Full::None && left_ms < need_ms { None } else { Some(kind) };
            // `ps-sweep4` / `ps-sweep5`: never a full load (pick is
            // always None; this makes it so even if the table's gate
            // changed).
            #[cfg(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8"))]
            let kind = {
                let _ = (kind, need_ms);
                Some(Full::None)
            };
            #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
            info!(
                "PF s3 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32}",
                t::controls_agree(&recs),
                pick.id(),
                match kind {
                    Some(Full::None) => 0u8,
                    Some(Full::Real) => 1,
                    Some(Full::Comp) => 2,
                    None => 3,
                },
                left_ms as u32
            );
            #[cfg(feature = "ps-sweep4")]
            info!(
                "PF s4 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32}",
                t::controls_agree(&recs),
                pick.id(),
                match kind {
                    Some(Full::None) => 0u8,
                    Some(Full::Real) => 1,
                    Some(Full::Comp) => 2,
                    None => 3,
                },
                left_ms as u32
            );
            #[cfg(feature = "ps-sweep5")]
            info!(
                "PF s5 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32}",
                t::controls_agree(&recs),
                pick.id(),
                match kind {
                    Some(Full::None) => 0u8,
                    Some(Full::Real) => 1,
                    Some(Full::Comp) => 2,
                    None => 3,
                },
                left_ms as u32
            );
            #[cfg(feature = "ps-sweep6")]
            info!(
                "PF s6 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32}",
                t::controls_agree(&recs),
                pick.id(),
                match kind {
                    Some(Full::None) => 0u8,
                    Some(Full::Real) => 1,
                    Some(Full::Comp) => 2,
                    None => 3,
                },
                left_ms as u32
            );
            #[cfg(feature = "ps-sweep7")]
            info!(
                "PF s7 gate ctl={=bool} pick={=u8} full={=u8} left_ms={=u32}",
                t::controls_agree(&recs),
                pick.id(),
                match kind {
                    Some(Full::None) => 0u8,
                    Some(Full::Real) => 1,
                    Some(Full::Comp) => 2,
                    None => 3,
                },
                left_ms as u32
            );
            match kind {
                Some(k @ (Full::Real | Full::Comp)) => {
                    full.set(k);
                    Some(plan)
                }
                _ => None,
            }
        };
        // `ps-sweep8`: the cut attempts' own waits, no build (every attempt
        // streams its LZMA source); attempt FULL is the gate (`gate8`),
        // which always skips it here: the full load is `full8`, below.
        #[cfg(feature = "ps-sweep8")]
        let plan = |i: u32| {
            if i < t::N_CUT {
                let a = &t::ATTEMPTS[i as usize];
                return Some(AttemptPlan {
                    raw_len: cut_len(a),
                    ncfg_low_us: a.ncfg_low_us,
                    post_nstatus_us: a.post_nstatus_us,
                    pad_cap_clocks: 0,
                });
            }
            gate8(&recs.borrow(), &go8)
        };
        let end = guarded::guarded_sweep_planned(
            &PROFILE,
            &mut RegPins,
            &mut clk,
            t::N,
            plan,
            make_src,
            |i, r| {
                let rec = diag::log3(i, r);
                if let Some(slot) = recs.borrow_mut().get_mut(i as usize) {
                    *slot = rec;
                }
            },
        );
        // guarded_sweep_planned has left nCONFIG low (or, refused at attempt
        // 0, released and disarmed); fpga_off keeps it so from here on.
        fpga_off();
        #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
        info!(
            "PF s3 end {} ms={=u32} tripped={=bool} ncfg_low={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed)
        );
        #[cfg(feature = "ps-sweep4")]
        info!(
            "PF s4 end {} ms={=u32} tripped={=bool} ncfg_low={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed)
        );
        #[cfg(feature = "ps-sweep5")]
        info!(
            "PF s5 end {} ms={=u32} tripped={=bool} ncfg_low={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed)
        );
        #[cfg(feature = "ps-sweep6")]
        info!(
            "PF s6 end {} ms={=u32} tripped={=bool} ncfg_low={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed)
        );
        // `ps-sweep8`: the gated full load, at most once: only if the gate
        // said go (every cut attempt as predicted, time left), the sweep ran
        // to its end (nCONFIG held low) and nothing tripped.
        #[cfg(feature = "ps-sweep8")]
        let full_code = {
            let done = matches!(end, guarded::SweepEnd::Done);
            let tripped = TRIPPED.load(Ordering::Relaxed);
            let gate = match go8.get() {
                None => 2u8,
                Some(false) => 0,
                Some(true) => 1,
            };
            if go8.get() == Some(true) && done && !tripped {
                #[cfg(not(feature = "ps-sweep9"))]
                let c = full8(&mut clk, &mut make_cyc);
                #[cfg(all(feature = "ps-sweep9", not(any(feature = "ps-sweep10", feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))))]
                let c = full9(&mut clk, &mut make_cyc);
                #[cfg(feature = "ps-sweep10")]
                let c = full10(&mut clk);
                #[cfg(feature = "ps-sweep11")]
                let c = full11(&mut clk);
                #[cfg(feature = "ps-sweep12")]
                let c = full12(&mut clk);
                #[cfg(feature = "ps-run4")]
                let c = full_r4(&mut clk);
                c
            } else {
                #[cfg(not(feature = "ps-sweep9"))]
                info!("PF s8 full skipped: gate={=u8} sweep_done={=bool} tripped={=bool}", gate, done, tripped);
                #[cfg(feature = "ps-sweep9")]
                info!(
                    "PF s9 full skipped: gate={=u8} sweep_done={=bool} tripped={=bool} (no measurement, nothing after the gate)",
                    gate,
                    done,
                    tripped
                );
                0
            }
        };
        #[cfg(feature = "ps-sweep8")]
        fpga_off();
        #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
        info!(
            "PF s8 end {} ms={=u32} tripped={=bool} ncfg_low={=bool} cdtrip={=bool} full={=u8}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed),
            super::CD_TRIPPED.load(Ordering::Relaxed),
            full_code
        );
        // `ps-sweep9`: `restored` = every candidate line reads back its boot
        // PUSR / MDSR / OSR / ODSR (after the final release). (`ps-sweep10`:
        // the same line; `full` = variants measured, 0 if the gate closed.)
        #[cfg(feature = "ps-sweep9")]
        info!(
            "PF s9 end {} ms={=u32} tripped={=bool} ncfg_low={=bool} cdtrip={=bool} full={=u8} restored={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed),
            super::CD_TRIPPED.load(Ordering::Relaxed),
            full_code,
            super::m9::all_restored()
        );
        #[cfg(feature = "ps-sweep11")]
        info!("PF s11 end restored={=bool}", super::s11::all_restored());
        #[cfg(feature = "ps-sweep12")]
        info!("PF s12 end restored={=bool}", super::s11::all_restored());
        #[cfg(feature = "ps-run4")]
        info!("PF r4 end restored={=bool}", super::s11::all_restored());
        // `ps-sweep7`: `cdtrip` = the CONF_DONE guard ended the run (then
        // `tripped` is true too, and the end is `Tripped`).
        #[cfg(feature = "ps-sweep7")]
        info!(
            "PF s7 end {} ms={=u32} tripped={=bool} ncfg_low={=bool} cdtrip={=bool}",
            end,
            (Instant::now() - t0).as_millis() as u32,
            TRIPPED.load(Ordering::Relaxed),
            NCONFIG_ARMED.load(Ordering::Relaxed),
            super::CD_TRIPPED.load(Ordering::Relaxed)
        );
        loop {
            fpga_off();
            cortex_m::asm::wfi();
        }
    }
}

/// `ps-sweep3`'s whole run (instead of [`main`]): checks of both streams,
/// the 10 s wait with every PS line an input, then the sweep. Never returns.
///
/// RTT, worst case for the 1 KB buffer that is read only after the run (each
/// line: 2-byte index + arguments, rzcobs at most one byte per 7, 1 byte
/// frame end; arguments + index -> worst on the wire): header 13+2 -> 19;
/// precheck 8+2 -> 13; wait 8+2 -> 13; 24 attempt lines 22+2 -> 29 each,
/// 696; gate 7+2 -> 12; end 11+2 -> 16. Total <= 769 bytes (defmt packs
/// adjacent bools, and small numbers compress, so the real log is
/// shorter). A failure stops the run with one to three lines instead of the
/// rest.
///
/// `ps-sweep4`: header 17+2 -> 22 (`yc`), 16 attempt lines 464, the rest as
/// above: <= 540 bytes. `ps-sweep5`: the same header, 20 attempt lines 580:
/// <= 656 bytes. `ps-sweep6`: the same header, 21 attempt lines 609: <= 685
/// bytes. `ps-sweep7`: header 26+2 -> 33 (`cut` a u32, `fc`), 7 attempt
/// lines 203, a CONFDONE_TRIP line 10+2 -> 15 at most, gate 12, end 12+2 ->
/// 17: <= 306 bytes. Each also logs `PF armed` after the precheck (index +
/// u32, 6+2 -> 9): add 9 to every total (ps-sweep3 <= 778).
#[cfg(feature = "ps-sweep3")]
pub fn main_sweep3<S: PsSource>(
    present: bool,
    raw_len: usize,
    mut make_real: impl FnMut() -> S,
    mut make_comp: impl FnMut() -> S,
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))] mut make_cyc: impl FnMut() -> S,
) -> ! {
    // `ps-sweep9`: the candidate lines' boot state (prepare_pins has run),
    // before anything else; the restore paths put them back to it.
    #[cfg(feature = "ps-sweep9")]
    m9::capture_boot();
    #[cfg(any(feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))]
    s11::capture_boot();
    let (cyc, tb_boot) = diag::calibrate_tb();
    #[cfg(not(feature = "ps-sweep9"))]
    let _ = tb_boot;
    #[cfg(not(any(feature = "ps-sweep4", feature = "ps-sweep5", feature = "ps-sweep6", feature = "ps-sweep7", feature = "ps-sweep8")))]
    info!(
        "PF s3 hdr rc={=u32} cc={=u32} n={=u8} cut={=u16} ns={=u16}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep3::N as u8,
        psload::sweep3::CUT as u16,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16
    );
    // `yc`: POSIX cksum of the Cyclone II head the table copies.
    #[cfg(feature = "ps-sweep4")]
    info!(
        "PF s4 hdr rc={=u32} cc={=u32} n={=u8} cut={=u16} ns={=u16} yc={=u32}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep4::N as u8,
        psload::sweep3::CUT as u16,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s4params::CYC_CKSUM
    );
    // `yc`: here the cksum of OpenGDEMU.rbf[0..1024).
    #[cfg(feature = "ps-sweep5")]
    info!(
        "PF s5 hdr rc={=u32} cc={=u32} n={=u8} cut={=u16} ns={=u16} yc={=u32}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep5::N as u8,
        psload::sweep3::CUT as u16,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s4params::CYC_CKSUM
    );
    // `ps-sweep6`: `cut` is the longest attempt (2304), `yc` the cksum of
    // OpenGDEMU.rbf[0..2304).
    #[cfg(feature = "ps-sweep6")]
    info!(
        "PF s6 hdr rc={=u32} cc={=u32} n={=u8} cut={=u16} ns={=u16} yc={=u32}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep6::N as u8,
        psload::sweep6::MAX_CUT as u16,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s4params::CYC_CKSUM
    );
    // `ps-sweep7`: `cut` is the longest attempt (74574, a u32 here), `yc`
    // the cksum of the embedded prefix OpenGDEMU.rbf[0..74574), `fc` that of
    // the whole file it was cut from (only the prefix is in the image).
    #[cfg(feature = "ps-sweep7")]
    info!(
        "PF s7 hdr rc={=u32} cc={=u32} n={=u8} cut={=u32} ns={=u16} yc={=u32} fc={=u32}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep7::N as u8,
        psload::sweep7::MAX_CUT as u32,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s7params::CYC7_CKSUM,
        s7params::CYC7_FILE_CKSUM
    );
    // `ps-sweep8`: `cut` is the longest cut attempt (48230), `sc` / `sl` the
    // cksum / length of the embedded stage0.rbf (whole: the full load sends
    // it all), `d6` the header patch.
    #[cfg(all(feature = "ps-sweep8", not(feature = "ps-sweep9")))]
    info!(
        "PF s8 hdr rc={=u32} cc={=u32} n={=u8} cut={=u32} ns={=u16} sc={=u32} sl={=u32} d6={=bool}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep8::N as u8,
        psload::sweep8::MAX_CUT as u32,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s8params::STG8_CKSUM,
        s8params::STG8_LEN as u32,
        cfg!(feature = "ps-sweep8-d6")
    );
    // `ps-sweep9`: the same header (`n` = 3: two gate attempts and the full
    // load); then the candidate lines and their boot state (`m9`).
    #[cfg(feature = "ps-sweep9")]
    info!(
        "PF s9 hdr rc={=u32} cc={=u32} n={=u8} cut={=u32} ns={=u16} sc={=u32} sl={=u32} d6={=bool}",
        params::RBF_CKSUM,
        s3params::COMP_CKSUM,
        psload::sweep9::N as u8,
        psload::sweep9::MAX_CUT as u32,
        (cyc * 1000 / (bootcore::part::MCK_HZ / 1_000_000)) as u16,
        s8params::STG8_CKSUM,
        s8params::STG8_LEN as u32,
        cfg!(feature = "ps-sweep8-d6")
    );
    #[cfg(feature = "ps-sweep9")]
    m9::log_boot();
    #[cfg(feature = "ps-sweep10")]
    v10::log_cfg();
    #[cfg(feature = "ps-sweep11")]
    v11::log_cfg();
    #[cfg(feature = "ps-sweep12")]
    v12::log_cfg();
    #[cfg(feature = "ps-run4")]
    v4::log_cfg();
    #[cfg(feature = "ps-sweep9")]
    tb::log(0, &tb_boot);
    // Armed by the host (GPBR3 = PFGO), and a bitstream that decodes to what
    // was built. Every PS line is still an input.
    let arm = unsafe { core::ptr::read_volatile(GPBR3) };
    if let Err(e) = guarded::precheck_armed(arm, present, raw_len, params::RBF_CKSUM, &mut make_real) {
        report_precheck(e);
    }
    // `ps-sweep12`: the compressed stream is not embedded (never sent by
    // this run): neither checked nor read.
    #[cfg(not(any(feature = "ps-sweep12", feature = "ps-run4")))]
    if let Err(e) = guarded::precheck(false, true, COMP_RAW_LEN, s3params::COMP_CKSUM, &mut make_comp) {
        error!("PF s3: the compressed stream failed its check");
        report_precheck(e);
    }
    #[cfg(any(feature = "ps-sweep12", feature = "ps-run4"))]
    let _ = &mut make_comp;
    // ps-run6g (flash): no 1 KB head table; `precheck_armed` above already
    // decoded the whole AG16K stream to its length and cksum, and no
    // ps-run4 attempt is built from the table (sweep 8's cut attempts
    // stream from the LZMA source).
    #[cfg(not(feature = "ps-run6g"))]
    if let Some(at) = sweep3::check_head(make_real(), &s3params::REAL_HEAD) {
        error!("PF s3: real stream head differs at {=u16}", at);
        halt(why!("precheck: head table"));
    }
    #[cfg(not(any(feature = "ps-sweep12", feature = "ps-run4")))]
    if let Some(at) = sweep3::check_head(make_comp(), &s3params::COMP_HEAD) {
        error!("PF s3: compressed stream head differs at {=u16}", at);
        halt(why!("precheck: head table"));
    }
    // `ps-sweep7`: the Cyclone II prefix decodes whole, to its length and
    // cksum, before anything is driven.
    #[cfg(feature = "ps-sweep7")]
    if let Err(e) = guarded::precheck(false, true, s7params::CYC7_LEN, s7params::CYC7_CKSUM, &mut make_cyc) {
        error!("PF s7: the Cyclone II prefix failed its check");
        report_precheck(e);
    }
    // `ps-sweep8`: stage0.rbf decodes whole, to its length and cksum (the
    // file's, before any D6 patch), before anything is driven.
    #[cfg(feature = "ps-sweep8")]
    if let Err(e) = guarded::precheck(false, true, s8params::STG8_LEN, s8params::STG8_CKSUM, &mut make_cyc) {
        error!("PF s8: the EP2C5 stage-0 stream failed its check");
        report_precheck(e);
    }
    // `ps-sweep10`: every pull-up code variant decodes whole, to its length
    // and cksum, before anything is driven.
    #[cfg(feature = "ps-sweep10")]
    for k in 0..psload::sweep10::NVAR {
        if let Err(e) = guarded::precheck(false, true, v10::PC_LEN[k], v10::PC_CKSUM[k], &mut || v10::source(k)) {
            error!("PF s10: pull-up code variant k{=u8} failed its check", k as u8);
            report_precheck(e);
        }
    }
    // `ps-sweep11`: the scan core decodes whole, to its length and cksum,
    // before anything is driven.
    #[cfg(feature = "ps-sweep11")]
    if let Err(e) = guarded::precheck(false, true, v11::SCAN_LEN, v11::SCAN_CKSUM, &mut || v11::source()) {
        error!("PF s11: the scan core stream failed its check");
        report_precheck(e);
    }
    // `ps-sweep12`: every scan2 variant (v0 itself, v1 / v2 rebuilt from v0
    // and their prefixes, the firmware's own `Patched` path) decodes whole,
    // to its length and cksum, before anything is driven.
    #[cfg(feature = "ps-sweep12")]
    for k in 0..psload::sweep12::NVAR {
        if let Err(e) = guarded::precheck(false, true, v12::S2_LEN[k], v12::S2_CKSUM[k], &mut || v12::source(k)) {
            error!("PF s12: scan2 variant v{=u8} failed its check", k as u8);
            report_precheck(e);
        }
    }
    // `ps-run4`: the v55g image decodes whole, to its length and cksum,
    // before anything is driven.
    #[cfg(all(feature = "ps-run4", not(feature = "ps-run6h")))]
    if let Err(e) = guarded::precheck(false, true, v4::V55G_LEN, v4::V55G_CKSUM, &mut || v4::source()) {
        error!("PF r4: the v55g stream failed its check");
        report_precheck(e);
    }
    info!("PF precheck passed ({} bytes, cksum {=u32})", raw_len, params::RBF_CKSUM);
    consume_arm();

    info!("PF waiting {} s, PS lines all inputs, before loading (attach probes now)", PRE_LOAD_WAIT_S);
    let w0 = Instant::now();
    while (Instant::now() - w0).as_secs() < PRE_LOAD_WAIT_S {}

    // `sweep9b`: the cycle counter again, now that the host's reset session
    // is long over (probe-rs clears DEMCR when it ends, after our boot), and
    // CYCCNT from 0: nothing is timed before this.
    let tb_run = tb::ensure(true);
    #[cfg(feature = "ps-sweep9")]
    tb::log(1, &tb_run);
    #[cfg(not(feature = "ps-sweep9"))]
    let _ = tb_run;

    embassy_atsam3::systick::set_tick_hook(on_tick);
    set_deadline_ms(LOAD_LIMIT_MS);
    // `ps-run6h`: the card, NETGD.BIT and the GDI before the gate (nothing
    // of the FPGA is driven yet; v55s comes from the card).
    #[cfg(feature = "ps-run6h")]
    if let Err(r) = b3::mount() {
        info!("PF b3 mnt r={=u8}", r);
        b3::sd_off();
        halt(why!("B3: the SD card, NETGD.BIT or the GDI could not be used (PF b3 mnt r=)"));
    }
    // `ps-run6h`: the SMC's CS3 timing and the DMAC (registers only; the
    // bus pins stay the harness's PIO until a push attaches them). Without
    // this `smc_ok` stayed false and every read was bit-banged (HW
    // 2026-11-29 b3-12e: 99 sectors in 26.6 s, `smc=0`).
    #[cfg(feature = "ps-run6h")]
    b3::smc_init();
    #[cfg(not(any(feature = "ps-sweep7", feature = "ps-sweep8")))]
    sweep3::run(raw_len, make_real, make_comp);
    #[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
    sweep3::run(raw_len, make_real, make_comp, make_cyc)
}

/// Every exit: DCLK / DATA0 to inputs first, then nCONFIG low if it is armed.
/// From any context; idempotent. One out-of-line copy (it inlined to ~0.5 KB
/// at every call site); HardFault keeps its own inlined copy
/// ([`fpga_off_inline`]) so the fault path needs no call.
#[inline(never)]
pub fn fpga_off() {
    fpga_off_inline()
}

/// [`fpga_off`], always inlined: for the HardFault handler only.
#[inline(always)]
fn fpga_off_inline() {
    // `ps-sweep9`: every candidate line back to its boot state first (a
    // no-op before the capture; only lines the measurement may touch).
    // `ps-sweep11`: the bus and test lines first (PA21 back from PCK0).
    #[cfg(any(feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))]
    s11::release_all();
    #[cfg(feature = "ps-sweep9")]
    m9::release_all();
    #[cfg(feature = "ps-run6h")]
    b3::sd_off();
    guarded::fault_release(&mut RegPins, NCONFIG_ARMED.load(Ordering::Relaxed));
}

/// The five PS lines to PIO inputs with pull-up, nothing driven, the output
/// latches 0. First thing in the run: also covers what a boot ROM or an
/// earlier firmware left behind across a warm reset.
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

/// Every watched line to PIO input with pull-up, no glitch filter, no
/// interrupt, no multi-drive. Call before the FPGA is loaded. (With
/// `no-board-io` nothing has set them up; this also covers whatever the
/// boot ROM or a resident left behind.)
pub fn prepare_pins() {
    ps_lines_to_input();
    for (port, &m) in MASK.iter().enumerate() {
        let p = pio(port);
        unsafe {
            p.idr.write_with_zero(|w| w.bits(m));
            p.mddr.write_with_zero(|w| w.bits(m));
            p.ifdr.write_with_zero(|w| w.bits(m));
            p.odr.write_with_zero(|w| w.bits(m));
            p.puer.write_with_zero(|w| w.bits(m));
            p.per.write_with_zero(|w| w.bits(m));
        }
    }
}

// ---- independent deadline (SysTick hook) -------------------------------

static TICKS: AtomicU32 = AtomicU32::new(0);
static DEADLINE: AtomicU32 = AtomicU32::new(u32::MAX);
static TRIPPED: AtomicBool = AtomicBool::new(false);

/// Runs every millisecond in the SysTick exception, whatever the main loop
/// does (unless interrupts are masked for that long, which nothing here does).
fn on_tick() {
    let t = TICKS.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    if t >= DEADLINE.load(Ordering::Relaxed) {
        // ps-run6h: TRIPPED first, so a DMAC / SMC chunk the hook cuts
        // (smc_kill in fpga_off) is seen as tripped by the code it returns to.
        #[cfg(feature = "ps-run6h")]
        TRIPPED.store(true, Ordering::Relaxed);
        fpga_off();
        TRIPPED.store(true, Ordering::Relaxed);
    }
    // `ps-sweep9`: the hold's own cap (CONF_DONE to nCONFIG low <= 1 s).
    #[cfg(feature = "ps-sweep9")]
    m9::on_tick(t);
}

fn set_deadline_ms(ms: u32) {
    DEADLINE.store(TICKS.load(Ordering::Relaxed).saturating_add(ms), Ordering::Relaxed);
}

// ---- ps-sweep7 / ps-sweep8: CONF_DONE guard ---------------------------

/// The guard is live (set once at the start of the sweep, before the first
/// handshake; never cleared).
#[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
static CD_GUARD: AtomicBool = AtomicBool::new(false);
/// PB1 (CONF_DONE) has read high during the sweep.
#[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
static CD_TRIPPED: AtomicBool = AtomicBool::new(false);
/// The trip's clock: the DCLK count after which the per-bit sample read it
/// (`diag::bit_drop`), or 8 x byte checks for a byte-level read. u32::MAX
/// until known.
#[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
static CD_CLK: AtomicU32 = AtomicU32::new(u32::MAX);
/// The trip came from the per-DCLK sample (else a byte-level read).
#[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
static CD_BY_BIT: AtomicBool = AtomicBool::new(false);

/// `ps-sweep7`: CONF_DONE read high. Does what the deadline hook does, at
/// once and from the sample that saw it: DCLK / DATA0 back to inputs (DCLK
/// is high after a sample, and its pull-up keeps it so: no edge), nCONFIG
/// sunk (the handshake has armed it before any DCLK), and [`TRIPPED`] set,
/// so nothing more is clocked or released: the loader's next nSTATUS read
/// is low, `release_nconfig` and `enable_data_outputs` refuse, the sweep
/// ends `Tripped` after this attempt's line, and nCONFIG stays low. No
/// initialisation clocks (the sweep-7 profile has no trailing clocks, and the
/// lines are inputs anyway). `clk` = u32::MAX for the per-bit sample (the
/// count follows in `diag::bit_drop`).
#[cfg(any(feature = "ps-sweep7", feature = "ps-sweep8"))]
#[inline(never)]
#[cold]
fn confdone_trip(clk: u32) {
    fpga_off();
    TRIPPED.store(true, Ordering::Relaxed);
    if !CD_TRIPPED.swap(true, Ordering::Relaxed) {
        CD_BY_BIT.store(clk == u32::MAX, Ordering::Relaxed);
        CD_CLK.store(clk, Ordering::Relaxed);
    }
}

// ---- ps-sweep10: the pull-up code variants -----------------------------

/// `ps-sweep10`: the ten pull-up code bitstreams (build.rs
/// `pullcode_streams`: LZMA in flash, never in the repository), checked
/// against `psload::sweep10::VARIANTS`, and their sources.
#[cfg(feature = "ps-sweep10")]
mod v10 {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep10.rs"));
    use defmt::info;
    use psload::sweep10 as t;

    // The embedded files are the table's (length, cksum, ff tail; build.rs
    // has checked the SHA-256 and the header against the same numbers).
    const _: () = {
        let mut k = 0;
        while k < t::NVAR {
            assert!(PC_LEN[k] == t::VARIANTS[k].len, "ps-sweep10: a variant's length differs from psload::sweep10");
            assert!(PC_CKSUM[k] == t::VARIANTS[k].cksum, "ps-sweep10: a variant's cksum differs from psload::sweep10");
            assert!(PC_FF_TAIL[k] == t::VARIANTS[k].ff_tail);
            k += 1;
        }
    };

    macro_rules! pc {
        ($name:ident, $file:literal) => {
            #[link_section = ".flash1"]
            static $name: [u8; include_bytes!(concat!(env!("OUT_DIR"), $file)).len()] =
                *include_bytes!(concat!(env!("OUT_DIR"), $file));
        };
    }
    pc!(PC0, "/bitstream_pc0.lzma");
    pc!(PC1, "/bitstream_pc1.lzma");
    pc!(PC2, "/bitstream_pc2.lzma");
    pc!(PC3, "/bitstream_pc3.lzma");
    pc!(PC4, "/bitstream_pc4.lzma");
    pc!(PC5, "/bitstream_pc5.lzma");
    pc!(PC6, "/bitstream_pc6.lzma");
    pc!(PC7, "/bitstream_pc7.lzma");
    pc!(PC8, "/bitstream_pc8.lzma");
    pc!(PC9, "/bitstream_pc9.lzma");
    static STREAMS: [&[u8]; t::NVAR] = [&PC0, &PC1, &PC2, &PC3, &PC4, &PC5, &PC6, &PC7, &PC8, &PC9];

    /// Variant k's stream (re-borrows the one LZMA scratch buffer: the
    /// source before must be dropped).
    pub fn source(k: usize) -> crate::cyclone::LzSource<'static> {
        let scratch = lzma::Scratch::from_buf(crate::ide::loader_scratch())
            .expect("CD_READ_BUF too small for the LZMA scratch");
        crate::cyclone::LzSource(lzma::Decoder::new(STREAMS[k], PC_LEN[k], scratch))
    }

    /// `PF s10 cfg` (after the sweep-9 header lines).
    pub fn log_cfg() {
        let mut pred = [0u32; t::NVAR];
        let mut lz = [0u32; t::NVAR];
        let mut len = [0u32; t::NVAR];
        for k in 0..t::NVAR {
            pred[k] = t::VARIANTS[k].done_clk;
            lz[k] = STREAMS[k].len() as u32;
            len[k] = PC_LEN[k] as u32;
        }
        info!(
            "PF s10 cfg nv={=u8} len={=[?]} ck={=[?]} pred={=[?]} tol={=u32} lz={=[?]} slots={=u8} var_ms={=u32} budget_ms={=u32}",
            t::NVAR as u8,
            &len[..],
            &PC_CKSUM[..],
            &pred[..],
            t::DONE_TOL,
            &lz[..],
            t::NSLOT as u8,
            t::VAR_BUDGET_MS as u32,
            t::BUDGET_MS as u32
        );
    }
}

// ---- ps-sweep11: the scan core -------------------------------------------

/// `ps-sweep11`: the scan core bitstream (build.rs `scan_stream`: LZMA in
/// flash, never in the repository), checked against `psload::sweep11::SCAN`,
/// and its source.
#[cfg(feature = "ps-sweep11")]
mod v11 {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep11.rs"));
    use defmt::info;
    use psload::sweep11 as t;

    // The embedded file is the table's (length, cksum, ff tail; build.rs
    // has checked the SHA-256 and the header against the same numbers).
    const _: () = {
        assert!(SCAN_LEN == t::SCAN.len, "ps-sweep11: the scan core's length differs from psload::sweep11");
        assert!(SCAN_CKSUM == t::SCAN.cksum, "ps-sweep11: the scan core's cksum differs from psload::sweep11");
        assert!(SCAN_FF_TAIL == t::SCAN.ff_tail);
    };

    #[link_section = ".flash1"]
    static SCAN: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_scan.lzma")).len()] =
        *include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_scan.lzma"));

    /// The scan core's stream (re-borrows the one LZMA scratch buffer: the
    /// source before must be dropped).
    pub fn source() -> crate::cyclone::LzSource<'static> {
        let scratch = lzma::Scratch::from_buf(crate::ide::loader_scratch())
            .expect("CD_READ_BUF too small for the LZMA scratch");
        crate::cyclone::LzSource(lzma::Decoder::new(&SCAN, SCAN_LEN, scratch))
    }

    /// `PF s11 cfg` and `PF s11 bus` (after the sweep-9 header lines).
    pub fn log_cfg() {
        info!(
            "PF s11 cfg len={=u32} ck={=u32} pred={=u32} tol={=u32} lz={=u32} hold_ms={=u32} tests_ms={=u32} budget_ms={=u32} t0n={=u8} ntest={=u8}",
            SCAN_LEN as u32,
            SCAN_CKSUM,
            t::SCAN.done_clk,
            t::DONE_TOL,
            SCAN.len() as u32,
            t::HOLD_HARD_MS,
            t::TESTS_MS as u32,
            t::BUDGET_MS as u32,
            t::NT0 as u8,
            t::NTEST as u8
        );
        super::s11::log_cfg();
    }
}

/// `ps-sweep12`: the bus, line handling and PCK0 of sweep 11 (the same
/// module), the scan2 tests in `pinfind_s12.rs`.
#[cfg(any(feature = "ps-sweep11", feature = "ps-sweep12", feature = "ps-run4"))]
#[path = "pinfind_s11.rs"]
mod s11;

// ---- ps-sweep12: the scan2 variants ----------------------------------------

/// `ps-sweep12`: v0 (LZMA in flash) and the v1 / v2 prefixes (raw, in
/// flash), checked against `psload::sweep12::VARIANTS`; each variant's
/// source is `Patched` over v0's decoder (build.rs `scan2_streams`, never
/// in the repository).
#[cfg(feature = "ps-sweep12")]
mod v12 {
    include!(concat!(env!("OUT_DIR"), "/pinfind_sweep12.rs"));
    use defmt::info;
    use psload::sweep12 as t;

    // The embedded files are the table's (build.rs has checked SHA-256,
    // header, delta and the rebuild against the same numbers).
    const _: () = {
        let mut k = 0;
        while k < t::NVAR {
            assert!(S2_LEN[k] == t::VARIANTS[k].len, "ps-sweep12: a variant's length differs from psload::sweep12");
            assert!(S2_CKSUM[k] == t::VARIANTS[k].cksum, "ps-sweep12: a variant's cksum differs from psload::sweep12");
            assert!(S2_FF_TAIL[k] == t::VARIANTS[k].ff_tail);
            assert!(S2_PRE_NIBS[k] == t::VARIANTS[k].pre_nibs && S2_BASE_NIB[k] == t::VARIANTS[k].base_nib);
            k += 1;
        }
    };

    #[link_section = ".flash1"]
    static V0: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_scan2_v0.lzma")).len()] =
        *include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_scan2_v0.lzma"));
    #[link_section = ".flash1"]
    static PRE1: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/scan2_pre1.bin")).len()] =
        *include_bytes!(concat!(env!("OUT_DIR"), "/scan2_pre1.bin"));
    #[link_section = ".flash1"]
    static PRE2: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/scan2_pre2.bin")).len()] =
        *include_bytes!(concat!(env!("OUT_DIR"), "/scan2_pre2.bin"));
    const _: () = assert!(PRE1.len() * 2 >= S2_PRE_NIBS[1] as usize && PRE2.len() * 2 >= S2_PRE_NIBS[2] as usize);

    pub type Src = psload::sweep12::Patched<crate::cyclone::LzSource<'static>>;

    /// Variant `k`'s stream (re-borrows the one LZMA scratch buffer: the
    /// source before must be dropped). v0 decodes to its own length.
    pub fn source(k: usize) -> Src {
        let scratch = lzma::Scratch::from_buf(crate::ide::loader_scratch())
            .expect("CD_READ_BUF too small for the LZMA scratch");
        let base = crate::cyclone::LzSource(lzma::Decoder::new(&V0, S2_LEN[0], scratch));
        let pre: &'static [u8] = match k {
            1 => &PRE1,
            2 => &PRE2,
            _ => &[],
        };
        psload::sweep12::Patched::new(base, pre, &t::VARIANTS[k])
    }

    /// `PF s12 cfg` (one line per variant) and the bus (sweep 11's line).
    pub fn log_cfg() {
        for k in 0..t::NVAR {
            let v = &t::VARIANTS[k];
            info!(
                "PF s12 cfg v={=u8} len={=u32} ck={=u32} pred={=u32} tol={=u32} pre={=u32} base={=u32}",
                k as u8,
                S2_LEN[k] as u32,
                S2_CKSUM[k],
                v.done_clk,
                t::DONE_TOL,
                v.pre_nibs,
                v.base_nib
            );
        }
        info!(
            "PF s12 cfg lz={=u32} pre1={=u32} pre2={=u32} hold_ms={=u32} tests_ms={=u32} var_ms={=u32} budget_ms={=u32} limit_ms={=u32} win_log2={=u16} t0n={=u8} nitems={=u16}",
            V0.len() as u32,
            PRE1.len() as u32,
            PRE2.len() as u32,
            t::HOLD_HARD_MS,
            t::TESTS_MS as u32,
            t::VAR_BUDGET_MS as u32,
            t::BUDGET_MS as u32,
            t::LOAD_LIMIT_MS,
            t::G_WIN_LOG2,
            t::NT0 as u8,
            t::NITEMS as u16
        );
        super::s11::log_cfg();
    }
}

#[cfg(feature = "ps-sweep12")]
#[path = "pinfind_s12.rs"]
mod s12;

// ---- ps-run4: the v55g image and the gated G1 walk -----------------------------

/// `ps-run4`: the v55g bitstream (build.rs `v55g_stream`: LZMA in flash,
/// never in the repository), checked against `psload::run4::V55G`, and its
/// source.
#[cfg(feature = "ps-run4")]
mod v4 {
    include!(concat!(env!("OUT_DIR"), "/pinfind_run4.rs"));
    use defmt::info;
    use super::r4sel as t;

    const _: () = {
        assert!(V55G_LEN == t::V55G.len, "ps-run4: the v55g length differs from psload::run4");
        assert!(V55G_CKSUM == t::V55G.cksum, "ps-run4: the v55g cksum differs from psload::run4");
        assert!(V55G_FF_TAIL == t::V55G.ff_tail);
    };

    #[cfg(not(feature = "ps-run6h"))]
    #[link_section = ".flash1"]
    static V55G: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_v55g.lzma")).len()] =
        *include_bytes!(concat!(env!("OUT_DIR"), "/bitstream_v55g.lzma"));
    /// `ps-run6h`: nothing embedded (the `lz=` of `PF r4 cfg` is 0).
    #[cfg(feature = "ps-run6h")]
    static V55G: [u8; 0] = [];

    /// The v55g stream (re-borrows the one LZMA scratch buffer: the source
    /// before must be dropped).
    #[cfg(not(feature = "ps-run6h"))]
    pub fn source() -> crate::cyclone::LzSource<'static> {
        let scratch = lzma::Scratch::from_buf(crate::ide::loader_scratch())
            .expect("CD_READ_BUF too small for the LZMA scratch");
        crate::cyclone::LzSource(lzma::Decoder::new(&V55G, V55G_LEN, scratch))
    }

    /// `PF r4 cfg` and the bus (sweep 11's line).
    pub fn log_cfg() {
        info!(
            "PF r4 cfg len={=u32} ck={=u32} pred={=u32} tol={=u32} lz={=u32} hold_ms={=u32} tests_ms={=u32} walk_ms={=u32} budget_ms={=u32} limit_ms={=u32} nball={=u8} src={=bool} npre={=u8}",
            V55G_LEN as u32,
            V55G_CKSUM,
            t::V55G.done_clk,
            t::DONE_TOL,
            V55G.len() as u32,
            t::HOLD_HARD_MS,
            t::TESTS_MS as u32,
            t::WALK_MS,
            t::BUDGET_MS as u32,
            t::LOAD_LIMIT_MS,
            t::NBALL as u8,
            super::rx::SOURCE_ON,
            t::NPRE as u8
        );
        super::s11::log_cfg();
    }
}

#[cfg(feature = "ps-run4")]
#[path = "pinfind_run4.rs"]
mod r4;

// ---- ps-sweep9: the candidate-line measurement ------------------------

/// `ps-sweep9`: measurement M on the candidate lines (`psload::sweep9`
/// `CANDIDATES`, the v5.5 SMC bus, IRQn, RSTn and the two 48 MHz clock
/// candidates), and the restore paths.
///
/// Per line, one at a time, with PRIMASK set from the setup to the 20 us
/// read: `CODR` (latch 0, still an input), `MDER` (open drain), `PUDR`
/// (pull-up off), `OER`: the line is pulled low, never driven high (the
/// latch is 0 and the driver open-drain). From 0.5 us to 1.5 us after `OER`
/// every read must be low; a high read is a collision: `ODR` at once, the
/// line restored and skipped for the rest of the run. Else `ODR` at 1.5 us,
/// then the line is read in a loop on the DWT cycle counter; the level at
/// 0.2 / 1 / 5 / 20 / 100 / 1000 us and the first high read are kept. Then
/// the line goes back to exactly its boot PUSR / MDSR / OSR / ODSR
/// (`restore_one`), which is checked. 50 us to the next line.
///
/// Only lines that were plain PIO inputs at boot (PSR 1, OSR 0, MDSR 0) are
/// ever touched (`TOUCH`); the restore of those never enables an output
/// or multi-drive. `release_all` (from `fpga_off`: deadline hook, hold cap,
/// CONF_DONE guard, panic, HardFault, halt) does the same for every touched
/// line: `ODR` first, then latch, multi-drive and pull-up as at boot.
///
/// Results stay in RAM ([`RES`], [`PH`]) and are logged after nCONFIG is
/// low (`log_results`): no RTT write inside the hold.
#[cfg(feature = "ps-sweep9")]
mod m9 {
    use super::{fpga_off, pio, tb, TICKS, TRIPPED};
    use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use cortex_m::interrupt;
    use cortex_m::peripheral::DWT;
    use cortex_m::register::primask;
    use defmt::{info, warn};
    use psload::sweep9 as t;
    use psload::sweep9::PinRes;

    const MHZ: u32 = bootcore::part::MCK_HZ / 1_000_000;
    const _: () = assert!(MHZ == 96, "the cycle constants below assume a 96 MHz MCK");
    const fn cyc(ns: u32) -> u32 {
        (ns as u64 * MHZ as u64 / 1_000) as u32
    }
    const DRIVE_CYC: u32 = cyc(t::DRIVE_NS);
    const SETTLE_CYC: u32 = cyc(t::SETTLE_NS);
    const CP_CYC: [u32; t::NCP] = {
        let mut c = [0u32; t::NCP];
        let mut k = 0;
        while k < t::NCP {
            c[k] = cyc(t::CP_NS[k]);
            k += 1;
        }
        c
    };
    const GAP_CYC: u32 = t::GAP_US * MHZ;

    // The only bits ever written here: candidates, never a forbidden or a PS
    // line (psload::sweep9 checks the table; this checks the masks used).
    const _: () = {
        let mut p = 0;
        while p < 3 {
            assert!(t::CAND_MASK[p] & t::FORBIDDEN_MASK[p] == 0);
            p += 1;
        }
        assert!(t::CAND_MASK[0] & (super::NCONFIG_BIT | super::DATA0_BIT | super::DCLK_BIT) == 0);
        assert!(t::CAND_MASK[1] & (super::NSTATUS_BIT | super::CONF_DONE_BIT) == 0);
        // PA0, PA1, PA3..PA8, PA11, PA12, PA20; PB18.
        assert!(t::CAND_MASK[0] & 0x0010_19FB == 0);
        assert!(t::CAND_MASK[1] & (1 << 18) == 0);
    };

    const Z: AtomicU32 = AtomicU32::new(0);
    /// Boot state, masked to the candidates, per port.
    static BOOT_PSR: [AtomicU32; 3] = [Z; 3];
    static BOOT_OSR: [AtomicU32; 3] = [Z; 3];
    static BOOT_MDSR: [AtomicU32; 3] = [Z; 3];
    static BOOT_PUSR: [AtomicU32; 3] = [Z; 3];
    static BOOT_ODSR: [AtomicU32; 3] = [Z; 3];
    /// Candidates that were plain PIO inputs at boot: the only lines driven
    /// or restored. 0 until [`capture_boot`].
    static TOUCH: [AtomicU32; 3] = [Z; 3];
    /// Lines that collided: never driven again.
    static COLL: [AtomicU32; 3] = [Z; 3];
    /// The SysTick cap of the hold (tick count), armed at `M_C0`.
    static HOLD_DEADLINE: AtomicU32 = AtomicU32::new(u32::MAX);
    static HOLD_TRIPPED: AtomicBool = AtomicBool::new(false);

    /// One phase's summary.
    #[derive(Clone, Copy)]
    struct Ph {
        pdsr: [u32; 3],
        us: u32,
        /// Lines driven.
        n: u8,
        /// Latest read after its checkpoint, in cycles (all lines).
        late: u32,
        /// Longest pulse, OER to ODR, in cycles.
        drive: u32,
        /// No time base counted (or no consumed arm): nothing driven.
        dead: bool,
        /// `sweep9b`: the worst time base of the phase (`t::TB_*`).
        tb: u8,
    }
    const PH0: Ph = Ph { pdsr: [0; 3], us: 0, n: 0, late: 0, drive: 0, dead: false, tb: t::TB_NONE };

    /// `sweep9b`: the time base of one drive and watch, in core cycles since
    /// `start` (the DWT cycle counter, or SysTick's current value).
    trait Clk {
        fn start(&mut self);
        fn el(&mut self) -> u32;
    }
    struct DwtClk(u32);
    impl Clk for DwtClk {
        #[inline(always)]
        fn start(&mut self) {
            self.0 = DWT::cycle_count();
        }
        #[inline(always)]
        fn el(&mut self) -> u32 {
            DWT::cycle_count().wrapping_sub(self.0)
        }
    }
    /// SysTick (core clock, reload ~1 ms): every loop pass reads it, far
    /// more often than once a period (`t::DownAcc`). `.1`: the reload.
    struct SysClk(t::DownAcc, u32);
    impl Clk for SysClk {
        #[inline(always)]
        fn start(&mut self) {
            self.0 = t::DownAcc::new(tb::systick_cvr(), self.1);
        }
        #[inline(always)]
        fn el(&mut self) -> u32 {
            self.0.update(tb::systick_cvr())
        }
    }
    /// Result slots: sweep 9's five phases, `ps-sweep10`'s twelve
    /// measurements (`M_U`, one per variant, `M_U2`).
    #[cfg(not(feature = "ps-sweep10"))]
    pub const NSLOT: usize = t::NPH;
    #[cfg(feature = "ps-sweep10")]
    pub const NSLOT: usize = psload::sweep10::NSLOT;
    const _: () = assert!(NSLOT >= t::NPH);
    static mut RES: [[PinRes; t::NPINS]; NSLOT] = [[PinRes::NONE; t::NPINS]; NSLOT];
    static mut PH: [Ph; NSLOT] = [PH0; NSLOT];

    /// The candidates' boot state (prepare_pins has run). First thing in
    /// the run, before any line is read or driven.
    pub fn capture_boot() {
        for port in 0..3 {
            let p = pio(port);
            let m = t::CAND_MASK[port];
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

    /// The table and the boot state (after the header).
    pub fn log_boot() {
        let ld = |a: &[AtomicU32; 3]| [a[0].load(Relaxed), a[1].load(Relaxed), a[2].load(Relaxed)];
        info!(
            "PF s9 pins n={=u8} p={=[u8]} touch={=[?]} psr={=[?]} osr={=[?]} mdsr={=[?]} pusr={=[?]} odsr={=[?]}",
            t::NPINS as u8,
            &t::CANDIDATES[..],
            &ld(&TOUCH)[..],
            &ld(&BOOT_PSR)[..],
            &ld(&BOOT_OSR)[..],
            &ld(&BOOT_MDSR)[..],
            &ld(&BOOT_PUSR)[..],
            &ld(&BOOT_ODSR)[..]
        );
        info!(
            "PF s9 mcfg mhz={=u32} drive={=u32} settle={=u32} cp={=[?]} gap={=u32} unmask_cp={=u8} hold_cap_us={=u32} hold_hard_ms={=u32} extra={=u32}",
            MHZ,
            DRIVE_CYC,
            SETTLE_CYC,
            &CP_CYC[..],
            GAP_CYC,
            t::MASK_UNTIL_CP as u8,
            t::HOLD_CAP_US,
            t::HOLD_HARD_MS,
            t::EXTRA_CLOCKS
        );
    }

    /// One line back to its boot state: output off first, then the latch,
    /// multi-drive and pull-up as captured. `m`: bits of `port` in TOUCH.
    #[inline(always)]
    fn restore(port: usize, m: u32) {
        if m == 0 {
            return;
        }
        let p = pio(port);
        let odsr = BOOT_ODSR[port].load(Relaxed);
        let mdsr = BOOT_MDSR[port].load(Relaxed);
        let pusr = BOOT_PUSR[port].load(Relaxed);
        unsafe {
            // TOUCH lines had OSR = 0 and MDSR = 0 at boot.
            p.odr.write_with_zero(|w| w.bits(m));
            p.sodr.write_with_zero(|w| w.bits(odsr & m));
            p.codr.write_with_zero(|w| w.bits(!odsr & m));
            p.mder.write_with_zero(|w| w.bits(mdsr & m));
            p.mddr.write_with_zero(|w| w.bits(!mdsr & m));
            p.pudr.write_with_zero(|w| w.bits(pusr & m));
            p.puer.write_with_zero(|w| w.bits(!pusr & m));
        }
    }

    /// Every touched line to its boot state. Any context, idempotent.
    #[inline(always)]
    pub fn release_all() {
        for port in 0..3 {
            restore(port, TOUCH[port].load(Relaxed));
        }
    }

    /// Do `port`'s bits `m` read back their boot state?
    fn restored(port: usize, m: u32) -> bool {
        let p = pio(port);
        p.osr.read().bits() & m == BOOT_OSR[port].load(Relaxed) & m
            && p.mdsr.read().bits() & m == BOOT_MDSR[port].load(Relaxed) & m
            && p.pusr.read().bits() & m == BOOT_PUSR[port].load(Relaxed) & m
            && p.odsr.read().bits() & m == BOOT_ODSR[port].load(Relaxed) & m
    }

    /// Every candidate as at boot (the end line).
    pub fn all_restored() -> bool {
        (0..3).all(|port| restored(port, t::CAND_MASK[port]))
    }

    /// The tick hook's part: the hold cap.
    #[inline(always)]
    pub fn on_tick(now: u32) {
        if now >= HOLD_DEADLINE.load(Relaxed) {
            #[cfg(feature = "ps-run6h")]
            TRIPPED.store(true, Relaxed);
            fpga_off();
            TRIPPED.store(true, Relaxed);
            HOLD_TRIPPED.store(true, Relaxed);
        }
    }

    /// CONF_DONE has stopped the clock: nCONFIG low within
    /// [`t::HOLD_HARD_MS`] from now, or the tick hook ends the run.
    pub fn hold_start() {
        hold_start_ms(t::HOLD_HARD_MS);
    }

    /// [`hold_start`] with this run's cap (`ps-sweep11`: its tests).
    pub fn hold_start_ms(ms: u32) {
        HOLD_DEADLINE.store(TICKS.load(Relaxed).saturating_add(ms), Relaxed);
    }

    /// nCONFIG is low again: the hold cap is moot.
    pub fn hold_over() {
        HOLD_DEADLINE.store(u32::MAX, Relaxed);
    }

    pub fn hold_tripped() -> bool {
        HOLD_TRIPPED.load(Relaxed)
    }

    /// One line, driven. Returns the result, the latest checkpoint read and
    /// the pulse length (cycles). Interrupts masked from the setup to the
    /// [`t::MASK_UNTIL_CP`] read (about 20 us), as they were before after.
    #[inline(never)]
    fn drive_one<C: Clk>(clk: &mut C, port: usize, m: u32, mut res: PinRes) -> (PinRes, u32, u32) {
        let p = pio(port);
        let was_masked = primask::read().is_inactive();
        interrupt::disable();
        let mut unmasked = false;
        let mut late = 0u32;
        let drive;
        if TRIPPED.load(Relaxed) {
            if !was_masked {
                unsafe { interrupt::enable() };
            }
            res.f |= t::MF_SKIP_TRIP;
            return (res, 0, 0);
        }
        unsafe {
            p.codr.write_with_zero(|w| w.bits(m));
            p.mder.write_with_zero(|w| w.bits(m));
            p.pudr.write_with_zero(|w| w.bits(m));
            clk.start();
            p.oer.write_with_zero(|w| w.bits(m));
            let mut coll = false;
            let mut n = 0u32;
            loop {
                let e = clk.el();
                if e >= SETTLE_CYC && p.pdsr.read().bits() & m != 0 {
                    coll = true;
                    break;
                }
                n += 1;
                if e >= DRIVE_CYC || n >= t::DRIVE_ITER_MAX {
                    break;
                }
            }
            p.odr.write_with_zero(|w| w.bits(m));
            let t1 = clk.el();
            drive = t1;
            if coll {
                res.f |= t::MF_COLLISION;
                COLL[port].fetch_or(m, Relaxed);
                restore(port, m);
                if !was_masked {
                    interrupt::enable();
                }
                return (res, 0, drive);
            }
            // The watch: reads only (no division or call in the loop; the
            // first high read is converted to 100 ns units afterwards).
            let mut k = 0usize;
            let mut iters = 0u32;
            let mut up = u32::MAX;
            loop {
                let e = clk.el().wrapping_sub(t1);
                let v = p.pdsr.read().bits() & m != 0;
                if v && up == u32::MAX {
                    up = e;
                }
                while k < t::NCP && e >= CP_CYC[k] {
                    if v {
                        res.lv |= 1 << k;
                    }
                    late = late.max(e - CP_CYC[k]);
                    k += 1;
                }
                if !unmasked && k > t::MASK_UNTIL_CP {
                    unmasked = true;
                    if !was_masked {
                        interrupt::enable();
                    }
                }
                if k >= t::NCP {
                    break;
                }
                iters += 1;
                if iters >= t::WATCH_ITER_MAX {
                    res.f |= t::MF_WATCH_CAP;
                    break;
                }
            }
            restore(port, m);
            if up != u32::MAX {
                res.up = (up as u64 * 10 / MHZ as u64).min(0xfffe) as u16;
            }
        }
        if !unmasked && !was_masked {
            unsafe { interrupt::enable() };
        }
        (res, late, drive)
    }

    /// Measurement M on every candidate (the measure of
    /// `psload::sweep9::full_load`). Returns its time in us.
    pub fn phase(ph: u8, _lines: u8) -> u32 {
        // The hold's SysTick cap is armed by the caller at CONF_DONE
        // (`hold_start`: sweep 9 at `M_C0`, sweep 10 per variant); it ends
        // in `assert_nconfig`, right at nCONFIG low (`sweep9b`).
        let k0 = TICKS.load(Relaxed);
        // `sweep9b`: the cycle counter made to count here (a host may have
        // cleared DEMCR since boot), else SysTick, else nothing is driven.
        let sys_ok = tb::systick_ok();
        let mut mode = if tb::ensure(false).ok {
            t::TB_DWT
        } else if sys_ok {
            t::TB_SYSTICK
        } else {
            t::TB_NONE
        };
        let mut worst = mode;
        // The cycle counter timed the whole phase (for `us`).
        let mut dwt_whole = mode == t::TB_DWT;
        let c0 = DWT::cycle_count();
        // No time base, or a run without a consumed arm (cannot happen: the
        // sweep before needs it): nothing is driven.
        let dead = mode == t::TB_NONE || !super::RUN_ARMED.load(Relaxed);
        let mut ph_r = Ph { pdsr: super::pdsr_all(), dead, ..PH0 };
        // Never past the slots (a bad index would be a bug: nothing driven).
        if ph as usize >= NSLOT {
            return 0;
        }
        let res = unsafe { &mut (*core::ptr::addr_of_mut!(RES))[ph as usize] };
        for (i, &code) in t::CANDIDATES.iter().enumerate() {
            let port = (code / 32) as usize;
            let m = 1u32 << (code % 32);
            let mut r = PinRes::NONE;
            if pio(port).pdsr.read().bits() & m != 0 {
                r.f |= t::MF_PRE_HIGH;
            }
            r = if TOUCH[port].load(Relaxed) & m == 0 {
                PinRes { f: r.f | t::MF_SKIP_STATE, ..r }
            } else if COLL[port].load(Relaxed) & m != 0 {
                PinRes { f: r.f | t::MF_SKIP_COLL, ..r }
            } else if dead || TRIPPED.load(Relaxed) {
                PinRes { f: r.f | t::MF_SKIP_TRIP, ..r }
            } else {
                // The counter lost mid-phase (a host detached): on again,
                // else the rest of the phase on SysTick.
                if mode == t::TB_DWT && !tb::enabled() {
                    dwt_whole = false;
                    if !tb::ensure(false).ok {
                        mode = if sys_ok { t::TB_SYSTICK } else { t::TB_NONE };
                        worst = worst.max(mode);
                    }
                }
                let (r, late, drive) = match mode {
                    t::TB_DWT => drive_one(&mut DwtClk(0), port, m, r),
                    t::TB_SYSTICK => {
                        let mut c = SysClk(t::DownAcc::new(0, 0), tb::systick_rvr());
                        let (r, l, d) = drive_one(&mut c, port, m, r);
                        (PinRes { f: r.f | t::MF_SYSTICK, ..r }, l, d)
                    }
                    _ => (PinRes { f: r.f | t::MF_SKIP_TRIP, ..r }, 0, 0),
                };
                ph_r.late = ph_r.late.max(late);
                ph_r.drive = ph_r.drive.max(drive);
                ph_r.n += (r.f & t::MF_SKIP_TRIP == 0) as u8;
                let r = if restored(port, m) { r } else { PinRes { f: r.f | t::MF_RESTORE_BAD, ..r } };
                cortex_m::asm::delay(GAP_CYC);
                r
            };
            res[i] = r;
        }
        let cyc_us = if dwt_whole && tb::enabled() { Some(DWT::cycle_count().wrapping_sub(c0) / MHZ) } else { None };
        ph_r.us = t::phase_us(cyc_us, TICKS.load(Relaxed).wrapping_sub(k0));
        ph_r.tb = worst;
        unsafe { (*core::ptr::addr_of_mut!(PH))[ph as usize] = ph_r };
        ph_r.us
    }

    /// Every measured phase: one line for the phase, one per line
    /// (`psmodel --sweep 9 --log`). After nCONFIG is low.
    pub fn log_results(ran: u8) {
        for ph in 0..t::NPH {
            if ran & (1 << ph) == 0 {
                continue;
            }
            let s = unsafe { (*core::ptr::addr_of!(PH))[ph] };
            info!(
                "PF s9 ph={=u8} pdsr={=[?]} us={=u32} n={=u8} late={=u32} drive={=u32} dead={=bool} tb={=u8}",
                ph as u8,
                &s.pdsr[..],
                s.us,
                s.n,
                s.late,
                s.drive,
                s.dead,
                s.tb
            );
            let res = unsafe { &(*core::ptr::addr_of!(RES))[ph] };
            for (i, r) in res.iter().enumerate() {
                info!("PF s9 m ph={=u8} i={=u8} f={=u8} lv={=u8} up={=u16}", ph as u8, i as u8, r.f, r.lv, r.up);
            }
        }
        log_collisions();
    }

    pub fn log_collisions() {
        let coll = [COLL[0].load(Relaxed), COLL[1].load(Relaxed), COLL[2].load(Relaxed)];
        if coll != [0; 3] {
            warn!("PF s9 collisions {=[?]} (released at once, skipped afterwards)", &coll[..]);
        }
    }

    /// `ps-sweep10`: one measurement slot, packed: the phase line, then one
    /// line with every candidate's `f`, `lv` and `up` (in CANDIDATES order;
    /// `up` in 100 ns, 254 = 25.4 us or later, 255 = never high in the 1 ms
    /// watch). After nCONFIG is low.
    #[cfg(feature = "ps-sweep10")]
    pub fn log_slot10(slot: u8) {
        if slot as usize >= NSLOT {
            return;
        }
        let s = unsafe { (*core::ptr::addr_of!(PH))[slot as usize] };
        info!(
            "PF s10 ph={=u8} pdsr={=[?]} us={=u32} n={=u8} late={=u32} drive={=u32} dead={=bool} tb={=u8}",
            slot,
            &s.pdsr[..],
            s.us,
            s.n,
            s.late,
            s.drive,
            s.dead,
            s.tb
        );
        let res = unsafe { &(*core::ptr::addr_of!(RES))[slot as usize] };
        let mut f = [0u8; t::NPINS];
        let mut lv = [0u8; t::NPINS];
        let mut up = [0u8; t::NPINS];
        for (i, r) in res.iter().enumerate() {
            f[i] = r.f;
            lv[i] = r.lv;
            up[i] = if r.up == t::UP_NONE { 255 } else { r.up.min(254) as u8 };
        }
        info!("PF s10 m ph={=u8} f={=[u8]} lv={=[u8]} up={=[u8]}", slot, &f[..], &lv[..], &up[..]);
    }
}

// ---- fault paths -------------------------------------------------------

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
    fpga_off_inline();
    loop {
        cortex_m::asm::wfi();
    }
}

/// Release the lines and stop for good (RTT stays readable).
fn halt(why: Why) -> ! {
    fpga_off();
    #[cfg(not(feature = "ps-run6g"))]
    if NCONFIG_ARMED.load(Ordering::Relaxed) {
        error!("PF stop: {=str}. DCLK/DATA0 inputs, FPGA held in reset (nCONFIG low). Power off.", why);
    } else {
        error!("PF stop: {=str}. PA23/PA24/PA25 all inputs, nothing driven. Power off.", why);
    }
    #[cfg(feature = "ps-run6g")]
    if NCONFIG_ARMED.load(Ordering::Relaxed) {
        error!("PF stop: {=istr}. DCLK/DATA0 inputs, FPGA held in reset (nCONFIG low). Power off.", why);
    } else {
        error!("PF stop: {=istr}. PA23/PA24/PA25 all inputs, nothing driven. Power off.", why);
    }
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

fn report_precheck(e: PrecheckError) -> ! {
    match e {
        PrecheckError::AlreadyRan => {
            if RegPins.conf_done_high() {
                error!("PF precheck: CONF_DONE (PB1) reads high: the FPGA may still be configured from the earlier run. Remove power now.");
            }
            error!("PF not armed (GPBR3=0x{=u32:08x}): write PFGO over SWD and reset", RAN_MAGIC);
            halt(why!("precheck: GPBR3 is PFRN, this arm already ran; write PFGO (0x4F474650) to 0x400E129C over SWD and reset to run again"))
        }
        PrecheckError::NotArmed { word } => {
            if RegPins.conf_done_high() {
                error!("PF precheck: CONF_DONE (PB1) reads high: the FPGA may be configured. Remove power now.");
            }
            error!("PF not armed (GPBR3=0x{=u32:08x}): write PFGO over SWD and reset", word);
            halt(why!("precheck: GPBR3 not armed; write PFGO (0x4F474650) to 0x400E129C over SWD and reset to run"))
        }
        PrecheckError::NoBitstream => {
            halt(why!("precheck: no bitstream in this firmware (fpga/pinfind/output/pinfind_ag16k.rbf was missing at build time)"))
        }
        PrecheckError::Decode { produced } => {
            error!("PF precheck: bitstream does not decode (stopped after {} bytes)", produced);
            halt(why!("precheck: corrupt bitstream"))
        }
        PrecheckError::Length { got, want } => {
            error!("PF precheck: bitstream decodes to {} bytes, expected {}", got, want);
            halt(why!("precheck: bitstream length"))
        }
        PrecheckError::Cksum { got, want } => {
            error!("PF precheck: bitstream cksum {=u32} != {=u32}", got, want);
            halt(why!("precheck: bitstream checksum"))
        }
    }
}

fn report_load(e: GuardedError) -> ! {
    if TRIPPED.load(Ordering::Relaxed) {
        error!("PF load: time limit ({} ms) passed", LOAD_LIMIT_MS);
    }
    match e {
        GuardedError::NstatusLowBeforeReset => {
            error!("PF handshake FAILED: nSTATUS (PB2) already low before nCONFIG moved; PA25 not driven");
            halt(why!("handshake: nSTATUS low at start"))
        }
        GuardedError::NstatusStuckHigh => {
            error!("PF handshake FAILED: nSTATUS (PB2) did not fall with PA25 low; PA25 released, PA23/PA24 never enabled");
            halt(why!("handshake: nSTATUS stuck high"))
        }
        GuardedError::NstatusRoseWhileLow => {
            error!("PF handshake FAILED: nSTATUS (PB2) read high again while PA25 was still low; PA25 released, PA23/PA24 never enabled; PA25 is not shown to control PB2");
            halt(why!("handshake: nSTATUS rose while nCONFIG low"))
        }
        GuardedError::DeadlineBeforeReset => {
            error!("PF handshake FAILED: time limit passed before PA25 moved; nothing driven");
            halt(why!("handshake: deadline before reset"))
        }
        GuardedError::DeadlineTripped => {
            error!("PF handshake FAILED: time limit passed during the handshake; PB2 not shown to move; PA23/PA24 never enabled, PA25 held low");
            halt(why!("handshake: deadline"))
        }
        GuardedError::NstatusStuckLow => {
            error!("PF handshake FAILED: nSTATUS (PB2) did not rise after PA25 release; PA23/PA24 never enabled");
            halt(why!("handshake: nSTATUS stuck low"))
        }
        GuardedError::ConfDoneHighAfterReset => {
            error!("PF handshake FAILED: CONF_DONE (PB1) high after reset; PA23/PA24 never enabled");
            halt(why!("handshake: CONF_DONE high"))
        }
        GuardedError::DataLinesNotHigh(l) => {
            error!(
                "PF data-line check FAILED: PA23 high={} PA24 high={} ({} samples, pull-ups on); PA23/PA24 never enabled",
                l.data0_high,
                l.dclk_high,
                guarded::DATA_LINE_SAMPLES
            );
            halt(why!("data lines not high before enable"))
        }
        GuardedError::OutputsRefused => halt(why!("load: deadline passed before DCLK/DATA0 were enabled")),
        GuardedError::Load(f) => {
            error!("PF stream FAILED: {}", f);
            #[cfg(feature = "ps-slow")]
            {
                diag::log_drop();
                diag::log_stream();
            }
            halt(why!("load failed"))
        }
        GuardedError::EarlyDone { sent, want } => {
            error!("PF stream: CONF_DONE early, {} of {} bytes", sent, want);
            halt(why!("configuration did not take the whole bitstream"))
        }
        GuardedError::ShortTransfer { sent, want } => {
            error!("PF stream: short transfer, {} of {} bytes", sent, want);
            halt(why!("configuration did not take the whole bitstream"))
        }
    }
}

// ---- PIO snapshots -----------------------------------------------------

#[inline(always)]
fn pdsr_all() -> [u32; 3] {
    [pio(0).pdsr.read().bits(), pio(1).pdsr.read().bits(), pio(2).pdsr.read().bits()]
}

/// Report watched lines that differ between two snapshots. Returns how many.
fn report_diff(what: &str, a: &[u32; 3], b: &[u32; 3]) -> u32 {
    let mut n = 0;
    for port in 0..3 {
        let d = (a[port] ^ b[port]) & MASK[port];
        if d != 0 {
            warn!(
                "PF diff {=str} port={} changed={=u32:#010x} before={=u32:#010x} after={=u32:#010x}",
                what,
                port_char(port * 32),
                d,
                a[port],
                b[port]
            );
            n += d.count_ones();
        }
    }
    n
}

/// The whole pin-finder run. Called by `main_task` before anything has made a
/// PS line an output; never returns. `make_source` starts the bitstream (as for
/// `cyclone::load`).
pub fn main<S: PsSource>(
    present: bool,
    raw_len: usize,
    mut make_source: impl FnMut() -> S,
) -> ! {
    // The sweep's log must fit the 1 KB RTT buffer read after the run: one
    // short header instead of these (the bitstream is pinned by a const
    // assert on its cksum).
    #[cfg(feature = "ps-sweep")]
    info!(
        "PF ps-sweep{=str} stage0 cksum={=u32} n={=u8} cut={=u16}",
        if cfg!(feature = "ps-sweep2") { "2" } else { "" },
        params::RBF_CKSUM,
        sweep::N as u8,
        sweep::BYTES as u16
    );
    #[cfg(not(feature = "ps-sweep"))]
    if params::STAGE0 {
        info!("PF STAGE 0 (no outputs driven) bitstream sha256={} ({} bytes raw)", params::RBF_SHA256, raw_len);
    } else {
        info!("PF STAGE 1-3 (DRIVES balls; NOT stage 0) bitstream sha256={} ({} bytes raw)", params::RBF_SHA256, raw_len);
    }
    #[cfg(not(feature = "ps-sweep"))]
    info!(
        "PF pin-finder: stage0={} toggle_dclk={} ball_clock={} loops={} frames={} prescale={} drive={}",
        params::STAGE0,
        params::TOGGLE_DCLK,
        params::BALL_CLOCK,
        params::MAX_LOOPS,
        params::FRAMES,
        params::PRESCALE,
        params::N_DRIVE
    );

    // Armed by the host (GPBR3 = PFGO), and a bitstream that decodes to what
    // was built. Every PS line is still an input.
    let arm = unsafe { core::ptr::read_volatile(GPBR3) };
    if let Err(e) = guarded::precheck_armed(arm, present, raw_len, params::RBF_CKSUM, &mut make_source) {
        report_precheck(e);
    }
    info!("PF precheck passed ({} bytes, cksum {=u32})", raw_len, params::RBF_CKSUM);
    consume_arm();

    #[cfg(all(feature = "ps-slow", not(feature = "ps-sweep")))]
    diag::announce(raw_len);
    #[cfg(feature = "ps-sweep")]
    diag::announce(sweep::BYTES as usize);

    info!("PF waiting {} s, PS lines all inputs, before loading (attach probes now)", PRE_LOAD_WAIT_S);
    let w0 = Instant::now();
    while (Instant::now() - w0).as_secs() < PRE_LOAD_WAIT_S {}

    embassy_atsam3::systick::set_tick_hook(on_tick);
    set_deadline_ms(LOAD_LIMIT_MS);

    #[cfg(feature = "ps-sweep")]
    sweep::run(raw_len, make_source);
    #[cfg(not(feature = "ps-sweep"))]
    load_and_run(raw_len, make_source)
}

/// The single guarded load, then stage 0 or the scan. Never returns.
#[cfg(not(feature = "ps-sweep"))]
fn load_and_run<S: PsSource>(raw_len: usize, make_source: impl FnMut() -> S) -> ! {
    let t0 = Instant::now();
    cortex_m::asm::delay(bootcore::part::MCK_HZ / 500); // 2 ms: inputs settle
    let before = pdsr_all();

    info!("PF handshake: PA25 low, expecting PB2 to follow");
    let mut clk = cyclone::McuClock;
    let stats = match guarded::guarded_load(
        &cyclone::PROFILE,
        &mut RegPins,
        &mut clk,
        raw_len,
        params::TOGGLE_DCLK,
        make_source,
    ) {
        Ok(s) => s,
        Err(e) => report_load(e),
    };
    if TRIPPED.load(Ordering::Relaxed) {
        halt(why!("load took longer than the limit"));
    }
    info!(
        "PF FPGA configured ({} ms, {} bytes, padding {}); PA23{} back to input",
        (Instant::now() - t0).as_millis(),
        stats.bytes,
        stats.padding,
        if params::TOGGLE_DCLK { "" } else { "/PA24" }
    );
    #[cfg(feature = "ps-slow")]
    diag::log_stream();

    if params::STAGE0 {
        set_deadline_ms(STAGE0_HOLD_S as u32 * 1000 + HOOK_MARGIN_MS);
    } else {
        set_deadline_ms(RUN_LIMIT_S as u32 * 1000 + HOOK_MARGIN_MS);
    }
    cortex_m::asm::delay(bootcore::part::MCK_HZ / 1000); // 1 ms
    let after = pdsr_all();
    let n = report_diff("across-configuration", &before, &after);
    info!("PF across configuration: {} watched line(s) changed (PS lines not counted)", n);

    if params::STAGE0 {
        stage0(&after);
    }
    run(&mut RegPins)
}

/// Stage 0: the design has no outputs. Hold it configured for the current
/// reading, and report any watched line that changes meanwhile.
fn stage0(after: &[u32; 3]) -> ! {
    info!("PF stage 0: holding the output-free design for {} s (read the supply current now)", STAGE0_HOLD_S);
    let start = Instant::now();
    let mut last = *after;
    let mut changes = 0u32;
    while (Instant::now() - start).as_secs() < STAGE0_HOLD_S {
        if TRIPPED.load(Ordering::Relaxed) {
            break;
        }
        let s = pdsr_all();
        if (s[0] ^ last[0]) & MASK[0] | (s[1] ^ last[1]) & MASK[1] | (s[2] ^ last[2]) & MASK[2] != 0 {
            changes += report_diff("during-stage0", &last, &s);
            last = s;
        }
    }
    fpga_off();
    info!(
        "PF end (stage 0): {} change(s) while configured. FPGA held in reset (nCONFIG low). Power off.",
        changes
    );
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

#[inline(always)]
fn sample() -> [u32; 3] {
    [
        pio(0).pdsr.read().bits() & MASK[0],
        pio(1).pdsr.read().bits() & MASK[1],
        pio(2).pdsr.read().bits() & MASK[2],
    ]
}

struct Pin {
    dec: Decoder,
    tally: Tally,
    edges: u32,
    /// Cycle count of the last falling edge.
    low_since: u32,
}

const PIN0: Pin = Pin { dec: Decoder::new(false), tally: Tally::new(), edges: 0, low_since: 0 };

/// ~90 bytes a line, in SRAM0. Uninitialised (.bss, not .data: the initial
/// value is not all zeros and would cost 8.5 KB of flash) and filled in by
/// `run`. Only the active-low decoder runs here (an inverter between the
/// FPGA and the MCU is not expected; such a line shows up as `PF act`); the
/// logic-analyser path tries both polarities.
static mut PINS: core::mem::MaybeUninit<[Pin; NPINS]> = core::mem::MaybeUninit::uninit();

fn port_char(i: usize) -> char {
    (b'A' + (i / 32) as u8) as char
}

fn report(pins: &[Pin; NPINS], clock: &Option<Frame>) {
    for (i, p) in pins.iter().enumerate() {
        for &(idx, n) in p.tally.hits() {
            info!("PF hit pin=P{}{} idx={} n={}", port_char(i), i % 32, idx, n);
        }
        if p.tally.hits().is_empty() && p.edges > 0 {
            info!("PF act pin=P{}{} edges={}", port_char(i), i % 32, p.edges);
        }
    }
    if let Some(f) = clock {
        info!("PF unit={}", f.unit);
        if let Some(c) = f.clocks() {
            for k in 0..c.n as usize {
                let hz = c.hz(k, f.unit, bootcore::part::MCK_HZ);
                info!(
                    "PF clk c={} cnt={} unit={} div={} win={} hz={}",
                    k, c.counts[k], f.unit, c.div_bits, c.win_bits, hz as u32
                );
            }
        }
    }
}

/// Listen until the run ends, then hold the FPGA in reset. Never returns.
fn run(fpga: &mut RegPins) -> ! {
    // CPU cycle counter as the time base (96 MHz, wraps every ~44 s; only
    // differences are used).
    let mut cp = unsafe { cortex_m::Peripherals::steal() };
    cp.DCB.enable_trace();
    cp.DWT.enable_cycle_counter();
    // `sweep9b`: probe-rs's reset clears DEMCR after our boot; set TRCENA /
    // CYCCNTENA again and check that CYCCNT counts.
    let tbr = tb::ensure(false);
    if !tbr.ok {
        warn!("PF: DWT CYCCNT does not count (demcr=0x{=u32:08x}); stuck-low times will read 0", tbr.demcr);
    }

    // One element at a time, so the 8.5 KB array is never built on the stack.
    let pins: &mut [Pin; NPINS] = unsafe {
        let base = core::ptr::addr_of_mut!(PINS) as *mut Pin;
        for i in 0..NPINS {
            base.add(i).write(PIN0);
        }
        (*core::ptr::addr_of_mut!(PINS)).assume_init_mut()
    };
    let mut prev = sample();
    // Lines low at the start are someone else's (not a stuck scan output).
    let low_at_start = [!prev[0] & MASK[0], !prev[1] & MASK[1], !prev[2] & MASK[2]];
    let t0 = DWT::cycle_count();
    for (i, p) in pins.iter_mut().enumerate() {
        let high = prev[i / 32] >> (i % 32) & 1 != 0;
        p.dec.edge(t0, high); // the starting level
        p.low_since = t0;
    }
    info!(
        "PF start: watching {} lines (PS lines excluded), limit {} s, quiet end {} s, stuck-low {} ms",
        MASK.iter().map(|m| m.count_ones()).sum::<u32>(),
        RUN_LIMIT_S,
        QUIET_END_S,
        STUCK_LOW_MS
    );

    let start = Instant::now();
    let mut last_report = Instant::now();
    let mut last_frame: Option<Instant> = None;
    let mut clock: Option<Frame> = None;
    let mut dclk = false;
    let mut iter: u32 = 0;
    let why: &str;

    loop {
        if params::TOGGLE_DCLK {
            dclk = !dclk;
            fpga.set_dclk(dclk);
        }
        let now = DWT::cycle_count();
        let s = sample();
        let diff = [s[0] ^ prev[0], s[1] ^ prev[1], s[2] ^ prev[2]];
        if diff[0] | diff[1] | diff[2] != 0 {
            for (port, &d) in diff.iter().enumerate() {
                let mut bits = d;
                while bits != 0 {
                    let b = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let i = port * 32 + b;
                    let high = s[port] >> b & 1 != 0;
                    let p = &mut pins[i];
                    p.edges = p.edges.saturating_add(1);
                    if !high {
                        p.low_since = now;
                    }
                    if let Some(f) = p.dec.edge(now, high) {
                        got_frame(i, p, f, &mut clock, &mut last_frame);
                    }
                }
            }
            prev = s;
        }

        iter = iter.wrapping_add(1);
        if iter % 1024 == 0 {
            let now = DWT::cycle_count();
            let mut stuck = None;
            for i in 0..NPINS {
                let p = &mut pins[i];
                if p.dec.in_frame() {
                    if let Some(f) = p.dec.poll(now) {
                        got_frame(i, p, f, &mut clock, &mut last_frame);
                    }
                }
                let (port, b) = (i / 32, i % 32);
                let low = prev[port] >> b & 1 == 0 && MASK[port] >> b & 1 != 0;
                if low && low_at_start[port] >> b & 1 == 0 && now.wrapping_sub(p.low_since) >= STUCK_LOW_CYCLES {
                    stuck = Some(i);
                }
            }
            if let Some(i) = stuck {
                fpga_off();
                error!("PF stuck-low pin=P{}{} for >= {} ms: a stopped scan? FPGA put in reset", port_char(i), i % 32, STUCK_LOW_MS);
                why = "stuck-low line";
                break;
            }
            if TRIPPED.load(Ordering::Relaxed) {
                why = "time limit (tick hook)";
                break;
            }
            if iter % (64 * 1024) == 0 {
                let t = Instant::now();
                let quiet = last_frame.map(|l| (t - l).as_secs() >= QUIET_END_S).unwrap_or(false);
                let limit = (t - start).as_secs() >= RUN_LIMIT_S;
                // With a `ball:` clock the loop is the FPGA's clock: no long
                // summary while it runs (LOG R143 item 4).
                if !params::BALL_CLOCK && !quiet && !limit && (t - last_report).as_secs() >= REPORT_S {
                    report(pins, &clock);
                    last_report = t;
                }
                if quiet || limit {
                    why = if quiet { "quiet" } else { "time limit" };
                    break;
                }
            }
        }
    }

    // FPGA back into configuration: user I/O off. Then the summary.
    fpga_off();
    report(pins, &clock);
    info!(
        "PF end ({=str}, {} s): FPGA held in reset (nCONFIG low). Power off, then flash the normal firmware.",
        why,
        (Instant::now() - start).as_secs()
    );
    loop {
        fpga_off();
        cortex_m::asm::wfi();
    }
}

#[inline(never)]
fn got_frame(i: usize, p: &mut Pin, f: Frame, clock: &mut Option<Frame>, last: &mut Option<Instant>) {
    *last = Some(Instant::now());
    if p.tally.add(f.index()) {
        info!("PF new pin=P{}{} idx={} unit={}", port_char(i), i % 32, f.index(), f.unit);
    }
    if f.clocks().is_some() {
        *clock = Some(f);
    }
}

// ---- ps-run5: Run C (Phase C) in place of Run B's walk ------------------------

/// `ps-run5`: the same v55g load and hold as `ps-run4` (`full_r4`, `v4`),
/// with `pinfind_run5.rs` (Run C) as the measurement instead of the walk.
/// The shared code calls `super::rx` (`tests`, `log_results`, `SOURCE_ON`).
/// Declared here at the end (and `r4` left as it was) so that the ps-run4
/// build is byte-identical: defmt's interned-string order follows the
/// source offsets of the log macros. `r4` is still compiled in ps-run5 but
/// unused (the linker drops it).
#[cfg(feature = "ps-run5")]
#[path = "pinfind_run5.rs"]
mod r5;
#[cfg(all(feature = "ps-run4", not(any(feature = "ps-run5", feature = "ps-run6"))))]
use r4 as rx;
#[cfg(feature = "ps-run5")]
use r5 as rx;

// ---- ps-run6: Run E (E-pre, E0a) in place of Run B's walk ---------------------

/// `ps-run6`: the same v55g load and hold as `ps-run4`, with
/// `pinfind_run6.rs` (Run E, stages E-pre and E0a: the v5.5 core behind
/// g1gate's group enables) as the measurement. Declared at the end, as
/// `r5`, so the ps-run4 / ps-run5 builds stay byte-identical.
#[cfg(all(feature = "ps-run5", feature = "ps-run6"))]
compile_error!("ps-run5 and ps-run6 are separate builds: pick one");
#[cfg(feature = "ps-run6")]
#[path = "pinfind_run6.rs"]
mod r6;
#[cfg(feature = "ps-run6")]
use r6 as rx;

/// `ps-run4` family: `psload::run4` with the FPGA image the build loads in
/// `V55G` (v55g; `ps-v55s`: v55s, the synchronised MCU port). build.rs
/// embeds the matching file.
#[cfg(feature = "ps-run4")]
mod r4sel {
    pub use psload::run4::*;
    #[cfg(feature = "ps-v55s")]
    pub const V55G: Image = V55S;
    /// `ps-run6h`: B3's long run in the hold.
    #[cfg(feature = "ps-run6h")]
    pub const HOLD_HARD_MS: u32 = psload::run6h::HOLD_H_MS;
    #[cfg(feature = "ps-run6h")]
    pub const TESTS_MS: u64 = psload::run6h::TESTS_H_MS as u64;
}
/// `ps-run6h`: the card, the GDI, the sector window, the SMC / DMAC.
#[cfg(feature = "ps-run6h")]
#[path = "pinfind_run6h.rs"]
pub mod b3;
#[cfg(all(feature = "ps-v55s", not(feature = "ps-run4")))]
compile_error!("ps-v55s selects the image of the ps-run4 family: build it with ps-run4 / ps-run6*");
