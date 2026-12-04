//! `bootcore::flash::Flash` on the SAM3U2E's EEFC0.
//!
//! **The one place that writes `EEFC_FCR`** (contract 3-4): [`eefc_ram`], in
//! SRAM. The 2E has a single plane; while an EWP runs, nothing can be fetched
//! from it, so the latch fill, the FCR write and the wait for FRDY all run
//! from RAM, and on a timeout of an EWP the routine resets the chip from RAM
//! (`RSTC_CR`) instead of returning into a plane that may still be busy
//! (`bootcore::flash` module docs, R89 B5). Every command word comes from
//! `bootcore::fcr::FcrCmd`, whose allowlist is EWP of the application's pages
//! (0x84000..0x9FE00 with `layout-16k`), GLB, and SLB of the resident's own
//! regions; this crate never builds a word itself. The development build
//! never reaches SLB (`lock_step` says Skip).

use crate::hw;
use bootcore::fcr::{FcrCmd, Plane};
use bootcore::flash::{Flash, FlashError, PAGE};
use bootcore::part::Part;

const FSR_FRDY: u32 = 1;
const FSR_FCMDE: u32 = 1 << 1;
const FSR_FLOCKE: u32 = 1 << 2;

/// The RAM routine: optionally fill the page latch (64 words from `src`),
/// read FSR once (FCMDE and FLOCKE clear on read), write `word` to FCR, wait
/// for FRDY. Returns the FSR value that showed FRDY, or 0 after about a
/// second without it -- unless `reset_on_timeout`, in which case it resets
/// the chip and never returns. Calls nothing (checked in the disassembly:
/// no `bl` in `.ramfunc`).
#[link_section = ".ramfunc"]
#[inline(never)]
#[no_mangle]
unsafe extern "C" fn eefc_ram(fcr: u32, word: u32, latch: u32, src: *const u8, reset_on_timeout: u32) -> u32 {
    use core::ptr::{read_volatile, write_volatile};
    if latch != 0 {
        let mut i = 0u32;
        while i < 64 {
            let p = src.add(i as usize * 4);
            let v = read_volatile(p) as u32
                | (read_volatile(p.add(1)) as u32) << 8
                | (read_volatile(p.add(2)) as u32) << 16
                | (read_volatile(p.add(3)) as u32) << 24;
            write_volatile((latch + i * 4) as *mut u32, v);
            i += 1;
        }
    }
    let fsr = (fcr + 4) as *const u32;
    let _ = read_volatile(fsr);
    write_volatile(fcr as *mut u32, word);
    let mut n = 0u32;
    loop {
        let s = read_volatile(fsr);
        if s & FSR_FRDY != 0 {
            return s;
        }
        n = n.wrapping_add(1);
        if n > 30_000_000 {
            if reset_on_timeout != 0 {
                loop {
                    write_volatile(0x400E_1200 as *mut u32, 0xA500_0005);
                }
            }
            return 0;
        }
    }
}

fn run(cmd: FcrCmd, data: Option<&[u8; PAGE]>, reset_on_timeout: bool) -> u32 {
    let (latch, src) = match data {
        Some(d) => (cmd.page_addr(), d.as_ptr()),
        None => (0, core::ptr::null()),
    };
    unsafe { eefc_ram(cmd.fcr_addr(), cmd.word(), latch, src, reset_on_timeout as u32) }
}

fn flags(fsr: u32) -> Result<(), FlashError> {
    if fsr & FSR_FLOCKE != 0 {
        Err(FlashError::Locked)
    } else if fsr & FSR_FCMDE != 0 {
        Err(FlashError::Refused)
    } else {
        Ok(())
    }
}

pub struct Hw {
    part: Part,
    /// EWPs so far: the LED toggles every 4 pages ("fast blink while
    /// writing").
    pages: u32,
}

impl Hw {
    pub fn new(part: Part) -> Hw {
        Hw { part, pages: 0 }
    }
}

impl Flash for Hw {
    fn read(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = unsafe { core::ptr::read_volatile((addr as usize + i) as *const u8) };
        }
    }

    fn set_fws(&mut self, fws: u8) {
        hw::set_fws(fws);
    }

    fn ewp(&mut self, cmd: FcrCmd, data: &[u8; PAGE]) -> Result<(), FlashError> {
        hw::wdt_rewind();
        if self.pages % 4 == 0 {
            hw::led_toggle();
        }
        self.pages = self.pages.wrapping_add(1);
        flags(run(cmd, Some(data), true))
    }

    fn slb(&mut self, cmd: FcrCmd) -> Result<(), FlashError> {
        match run(cmd, None, false) {
            0 => Err(FlashError::Timeout),
            fsr => flags(fsr),
        }
    }

    fn lock_bits(&mut self, plane: Plane) -> Option<u32> {
        let c = FcrCmd::glb(self.part, plane)?;
        let fsr = run(c, None, false);
        if fsr == 0 || fsr & FSR_FCMDE != 0 {
            return None;
        }
        // EEFC_FRR, the GLB result
        Some(hw::rd(c.eefc_base() + 0x0C))
    }
}
