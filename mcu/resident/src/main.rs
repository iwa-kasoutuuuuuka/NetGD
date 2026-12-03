//! The resident boot region of the GDEMU 6.0 (SAM3U2E): 16 KB at 0x80000,
//! the application (b4) at 0x84000. Owner decisions R211,
//! `docs/research/ag16k-b7-resident-plan.md` §2; the hand-off contract is
//! `docs/design/resident-app-contract.md` (generation 1). All decisions are
//! `bootcore`'s (host-tested, power-cut sweeps); this file is the hardware
//! around them.
//!
//! Power-on / reset:
//! 1. FWS = 4, clocks 96 MHz, PIO clocks, SysTick (polled).
//! 2. GLB (the development build never issues SLB: the region stays
//!    unlocked until the owner decides otherwise after T1-T7).
//! 3. GPBR0 (the application's request), the button (PA20, 1 s recheck).
//! 4. The application: descriptor, vectors, CRC. `bootcore::boot::decide`.
//! 5. Run it, or recover from `NETGD.OGF` (`bootcore::update`) and then run
//!    it; on failure the LED shows the code (long on, then 2..9 blinks).
//! Hand-off (contract 2): watchdog rewound, LED and SD lines back to inputs,
//! HSMCI off, FWS 4, GPBR0 / GPBR1, SysTick off, >= 100 us, VTOR, MSP, jump.
//!
//! Never written: `WDT_MR`, GPNVM, any page outside 0x84000..0x9FE00 (the
//! allowlist in `bootcore::fcr`), GPBR2..7, SRAM1, the FPGA's pins, R14.

#![no_std]
#![no_main]

mod eefc;
mod hw;
mod sd;

use bootcore::app::{self, APP_BASE, LAYOUT};
use bootcore::boot::{self, Action, Fallback, LockOutcome, Request, Trigger};
use bootcore::fat::NAME_APP;
use bootcore::info::{IFACE_GEN, INFO_F_BUTTON, INFO_F_DEV, INFO_F_LED};
use bootcore::part::{Part, FWS_RUN};
use bootcore::update;

const DEV: bool = cfg!(feature = "dev");

/// The resident's own version (information block, `major << 16 | minor << 8
/// | patch`).
const VERSION: u32 = 0x00_01_00; // 0.1.0

const FLAGS: u8 = INFO_F_BUTTON | INFO_F_LED | if DEV { INFO_F_DEV } else { 0 };

/// The information block "NGRS" (bootcore::info): the last 16 bytes of the
/// region. The CRC word is filled by `fwimage --layout 16k seal-resident`.
#[link_section = ".resident_info"]
#[used]
static INFO: [u8; 16] = {
    let w1 = IFACE_GEN as u32 | (FLAGS as u32) << 8 | (LAYOUT >> 8) << 16;
    let w = [u32::from_le_bytes(*b"NGRS"), w1, VERSION, 0];
    let mut b = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        b[i] = (w[i / 4] >> (8 * (i % 4))) as u8;
        i += 1;
    }
    b
};

#[repr(C)]
struct Vectors {
    sp: u32,
    handlers: [unsafe extern "C" fn() -> !; 15],
}

/// SP = the end of SRAM0 (2E: 16 KB). Every exception but Reset is a
/// fault: [`Fault`].
#[link_section = ".vector_table"]
#[used]
static VECTORS: Vectors = Vectors {
    sp: 0x2000_4000,
    handlers: [
        Reset, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault, Fault,
    ],
};

/// A fault in the resident: the LED flickers fast, the watchdog is **not**
/// rewound, so it resets the chip after about 16 s and the next boot tries
/// again (a power cycle does too).
#[no_mangle]
unsafe extern "C" fn Fault() -> ! {
    hw::led_init();
    loop {
        hw::led_toggle();
        let mut n = 0u32;
        while n < 2_000_000 {
            n = core::hint::black_box(n + 1);
        }
    }
}

#[no_mangle]
unsafe extern "C" fn Reset() -> ! {
    extern "C" {
        static mut _sramfunc: u32;
        static _eramfunc: u32;
        static _siramfunc: u32;
    }
    let mut d = core::ptr::addr_of_mut!(_sramfunc);
    let e = core::ptr::addr_of!(_eramfunc) as *mut u32;
    let mut s = core::ptr::addr_of!(_siramfunc);
    while d < e {
        core::ptr::write_volatile(d, core::ptr::read_volatile(s));
        d = d.add(1);
        s = s.add(1);
    }
    main()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { Fault() }
}

fn main() -> ! {
    hw::clocks();
    hw::periph_on(hw::PID_PIOA);
    hw::periph_on(hw::PID_PIOB);
    hw::systick_start();
    let part = Part::from_cidr(hw::cidr()).unwrap_or(Part::Sam3u2e);
    let mut f = eefc::Hw::new(part);

    let lock = boot::lock_resident(&mut f, part, DEV);
    let gpbr0 = hw::gpbr(0);
    let held = hw::button_held();
    let app = app::verify_flash_app(&mut f, part, DEV);
    let action = boot::decide(app.is_ok(), held, gpbr0);
    let trig = Trigger::of(action, held);
    match action {
        Action::RunApp { request } => {
            let result = if request == Request::Interrupted { boot::RESULT_INTERRUPTED } else { boot::RESULT_NONE };
            handoff(request, boot::report(trig, false, lock, app == Ok(0), result))
        }
        Action::Recover { request } => recover(&mut f, part, request, trig, lock),
    }
}

fn recover(f: &mut eefc::Hw, part: Part, request: Request, trig: Trigger, lock: LockOutcome) -> ! {
    if let Some(w) = request.gpbr0_before_recovery() {
        hw::set_gpbr(0, w);
    }
    hw::led_init();
    let mut buf = [0u8; 512];
    let mut writing = 0u8;
    // Did any attempt of this boot write flash (also a failed one before the
    // attempt that succeeded): the report's `WROTE`.
    let mut any_wrote = false;
    loop {
        hw::wdt_rewind();
        let (code, wrote) = match sd::init() {
            None => {
                sd::off();
                (boot::RESULT_NO_CARD, false)
            }
            Some(mut card) => {
                let a = update::sd_recover_attempt(&mut card, f, part, &mut buf, &NAME_APP);
                sd::off();
                match a.result {
                    Ok(r) => {
                        let unsealed = false; // a recovered image is sealed
                        handoff(request, boot::report(trig, any_wrote || r.wrote, lock, unsealed, boot::RESULT_RECOVERED))
                    }
                    Err(e) => (e.result_code(), a.wrote),
                }
            }
        };
        if wrote {
            writing = writing.saturating_add(1);
            any_wrote = true;
        }
        hw::set_fws(FWS_RUN);
        let now = app::verify_flash_app(f, part, DEV);
        // after a failed attempt that wrote, the head is erased: invalid
        match boot::after_failed_recovery(now.is_ok(), writing) {
            Fallback::StartApp => {
                // The button alone with no card / no file is b4's escape
                // (R211): no LED code, no delay.
                let quiet = !trig.request && (code == boot::RESULT_NO_CARD || code == boot::RESULT_NO_FILE);
                // R211 / Fable F3: a recovery the application asked for (b4
                // found a different NETGD.OGF) shows its code once; b4 then
                // remembers a file refused for its content and does not ask
                // again for it. The button shows it twice (the user is
                // looking at the LED).
                if !quiet {
                    hw::show_code(code);
                    if trig.button {
                        hw::show_code(code);
                    }
                }
                handoff(request, boot::report(trig, any_wrote, lock, now == Ok(0), code))
            }
            Fallback::RetryRecovery => hw::show_code(code),
            Fallback::GiveUp => loop {
                hw::show_code(code);
            },
        }
    }
}

/// The one way into the application (contract 2, E2).
fn handoff(request: Request, report: u32) -> ! {
    hw::wdt_rewind();
    let t0 = hw::ticks();
    hw::led_release();
    hw::set_fws(FWS_RUN);
    if let Some(w) = request.gpbr0_at_handoff() {
        hw::set_gpbr(0, w);
    }
    hw::set_gpbr(1, report);
    while hw::us_since(t0) < boot::WDT_RESTART_TO_JUMP_US {}
    hw::systick_stop();
    unsafe {
        hw::wr(hw::SCB_VTOR, APP_BASE);
        let sp = hw::rd(APP_BASE);
        let pc = hw::rd(APP_BASE + 4);
        core::arch::asm!(
            "msr msp, {sp}",
            "isb",
            "bx {pc}",
            sp = in(reg) sp,
            pc = in(reg) pc,
            options(noreturn)
        );
    }
}
