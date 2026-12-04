//! `b4` v4 (A-3, user OK 2026-11-29): a copy of the boot record in the last
//! page of the MCU's flash (`psload::b4::FLASH_REC_ADDR` = 0x9FF00, page
//! 511 of the ATSAM3U2E's single 128 KB plane), so it survives a power
//! cycle. Read it over SWD after powering on with the button held (escape
//! (b): nothing driven, nothing written):
//! `probe-rs read @P b32 0x9FF00 64`, decoded by `psmodel.py --b4-prev`.
//!
//! Rules: only EEFC0's EWP (erase page + write page) on that one page --
//! never EA, never the GPNVM or lock bits. Behind the resident (feature
//! `resident`, R211) this is the one `EEFC_FCR` write outside the resident
//! that the hand-off contract allows (resident-app-contract.md §5, "b4's
//! record page"): page 511 only, a constant, outside the application's
//! image and outside every page the resident or an update may write.
//! Behind the resident it also writes page 510 (0x9FE00, `t::OGF_MEMO_*`)
//! once per `NETGD.OGF` the resident refused for its content (R211, F3):
//! the same routine, the same rules. Written only at the end of a boot
//! attempt (an escape after the card checks, a stop, a quiesce), after R14,
//! the bus and the FPGA are released. b6v3 (HW b6v2 left no record at all):
//! also from a panic / HardFault and from the tick when a trip never
//! reached its end (R14 / bus / FPGA released first, past the boot escapes
//! only), for a boot that finds `B4RN` (`FW_RSTRUN`), and in diagnostic
//! builds once in `up` with R14 low (`FW_UP`, user OK 2026-12-01). At most `FR_MAX_PER_BOOT` writes a boot. Refused when the
//! image could reach the page (the end of flash data from the linker) or
//! when the page holds anything but 0xFF or a B4 flash record (it is not
//! ours). The command runs from SRAM with interrupts off (the plane cannot
//! be read while it programs); FWS is raised to the maximum around it.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use defmt::{info, warn};
use psload::b4 as t;

const EEFC_FMR: *mut u32 = 0x400E_0800 as *mut u32;
const EEFC_FCR: *mut u32 = 0x400E_0804 as *mut u32;
const EEFC_FSR: *const u32 = 0x400E_0808 as *const u32;
const FSR_FRDY: u32 = 1;
const FSR_FCMDE: u32 = 1 << 1;
const FSR_FLOCKE: u32 = 1 << 2;

static WRITES: AtomicU32 = AtomicU32::new(0);

extern "C" {
    static __sidata: u32;
    static __sdata: u32;
    static __edata: u32;
}

/// The end of what the image puts in flash: .data's load image is the last
/// FLASH output of cortex-m-rt's script (`.flash1` is empty in `b4`: the
/// bitstream is on the card; checked with nm for each ELF).
#[cfg(not(feature = "resident"))]
fn image_end() -> u32 {
    let li = core::ptr::addr_of!(__sidata) as u32;
    let n = core::ptr::addr_of!(__edata) as u32 - core::ptr::addr_of!(__sdata) as u32;
    li + n
}

/// Behind the resident (R211): the image ends with its trailer CRC
/// (`.image_crc`, link/sam3u2e_resident16.x `__eimage`), after `.data`'s
/// load image and the padding to 512 bytes. The linker script already
/// asserts it ends below the spare page 0x9FE00.
#[cfg(feature = "resident")]
fn image_end() -> u32 {
    extern "C" {
        static __eimage: u32;
    }
    core::ptr::addr_of!(__eimage) as u32
}

/// From SRAM (`.data`, copied by Reset): the command, then wait for FRDY.
/// Nothing in here touches the flash (no calls; checked in the disassembly).
/// If FRDY never came the core would spin here, which is a safe idle too
/// (R14 and the bus are released before any write).
#[inline(never)]
#[link_section = ".data.b4flash"]
unsafe extern "C" fn eefc_cmd_ram(fcr: u32) -> u32 {
    write_volatile(EEFC_FCR, fcr);
    loop {
        let s = read_volatile(EEFC_FSR);
        if s & FSR_FRDY != 0 {
            return s;
        }
    }
}

fn page() -> [u32; t::FR_NW] {
    let p = t::FLASH_REC_ADDR as *const u32;
    let mut w = [0u32; t::FR_NW];
    for (i, x) in w.iter_mut().enumerate() {
        *x = unsafe { read_volatile(p.add(i)) };
    }
    w
}

/// The page holds a valid flash record whose first words are `rec`.
pub fn holds(rec: &[u32; t::P_NW]) -> bool {
    let w = page();
    t::fr_check(&w).is_some() && w[..t::P_NW] == rec[..]
}

/// The page now (for the boot log): its seq if it holds a valid record.
pub fn log_boot() {
    let w = page();
    let end = image_end();
    match t::fr_check(&w) {
        Some(seq) => info!(
            "PF b4 flash rec seq={=u32} why=0x{=u32:08x} t={=u32} boot={=u32} end=0x{=u32:08x} image_end=0x{=u32:08x}",
            seq,
            w[t::FR_WHY],
            w[t::FR_T],
            w[t::P_BOOT],
            w[t::P_END],
            end
        ),
        None => info!(
            "PF b4 flash rec none (blank={=bool}) image_end=0x{=u32:08x}",
            w.iter().all(|&x| x == u32::MAX),
            end
        ),
    }
}

/// Write `rec` (this boot's record) and the trailer `extra` to the page.
/// Call only with R14 / bus / FPGA released. Logs `PF b4 flash w ...`.
pub fn save(rec: &[u32; t::P_NW], extra: &[(usize, u32)]) {
    let n = WRITES.load(Relaxed);
    if n >= t::FR_MAX_PER_BOOT {
        warn!("PF b4 flash w skipped (already {=u32} this boot)", n);
        return;
    }
    let end = image_end();
    if !t::fr_page_free(end) {
        warn!("PF b4 flash w refused: image_end=0x{=u32:08x} reaches the page", end);
        return;
    }
    let old = page();
    if t::fr_check(&old).is_none() && !old.iter().all(|&x| x == u32::MAX) {
        warn!("PF b4 flash w refused: the page is neither blank nor a B4 record (not ours)");
        return;
    }
    WRITES.store(n + 1, Relaxed);
    // The trailer (8) and the B5v1 trace (`t::TR_NW`), with room to spare.
    let mut ex = [(0usize, 0u32); 32];
    let k = extra.len().min(ex.len());
    ex[..k].copy_from_slice(&extra[..k]);
    // FR_WHY's top byte: the writes this boot (this one included).
    for e in ex[..k].iter_mut() {
        if e.0 == t::FR_WHY {
            e.1 = (e.1 & 0x00FF_FFFF) | (n + 1) << 24;
        }
    }
    let w = t::fr_build(&old, rec, &ex[..k]);
    let fsr = ewp(t::FLASH_REC_ADDR, t::FLASH_PAGE_NO, &w);
    let back = page();
    info!(
        "PF b4 flash w seq={=u32} fsr=0x{=u32:x} cmde={=bool} locke={=bool} verify={=bool} n={=u32}",
        w[t::FR_SEQ],
        fsr,
        fsr & FSR_FCMDE != 0,
        fsr & FSR_FLOCKE != 0,
        back == w,
        n + 1
    );
}

/// EWP of one of b4's two pages (511, the record; 510, the `NETGD.OGF` memo
/// behind the resident) with `w`, interrupts off, FWS at its maximum around
/// the command. The address and page number are the callers' constants.
/// Any other page is refused at run time (returns 0, nothing written; R211
/// Sonnet N2): only the two (address, page) pairs below exist.
fn ewp(addr: u32, page_no: u32, w: &[u32; t::FR_NW]) -> u32 {
    let ok = (addr == t::FLASH_REC_ADDR && page_no == t::FLASH_PAGE_NO)
        || (addr == t::OGF_MEMO_ADDR && page_no == t::OGF_MEMO_PAGE);
    if !ok {
        warn!("PF b4 flash ewp refused: addr=0x{=u32:08x} page={=u32}", addr, page_no);
        return 0;
    }
    cortex_m::interrupt::free(|_| unsafe {
        while read_volatile(EEFC_FSR) & FSR_FRDY == 0 {}
        let fmr = read_volatile(EEFC_FMR);
        write_volatile(EEFC_FMR, (fmr & !(0xF << 8)) | 0xF << 8);
        // The latch buffer: the whole page, word by word.
        let p = addr as *mut u32;
        for (i, &x) in w.iter().enumerate() {
            write_volatile(p.add(i), x);
        }
        cortex_m::asm::dsb();
        let s = eefc_cmd_ram(t::eefc_fcr(page_no, t::EEFC_EWP));
        write_volatile(EEFC_FMR, fmr);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        s
    })
}

/// The spare page 0x9FE00 as words (R211, F3: b4's memo of the refused
/// `NETGD.OGF`).
#[cfg(feature = "resident")]
pub fn memo_page() -> [u32; t::FR_NW] {
    let p = t::OGF_MEMO_ADDR as *const u32;
    let mut w = [0u32; t::FR_NW];
    for (i, x) in w.iter_mut().enumerate() {
        *x = unsafe { read_volatile(p.add(i)) };
    }
    w
}

/// Write the memo (R211, F3): only behind the resident, only if the page is
/// erased or already a memo, the image ends below it, and not yet more than
/// `FR_MAX_PER_BOOT` writes this boot (shared with the record).
#[cfg(feature = "resident")]
pub fn save_memo(len: u32, trailer: u32, file_crc: u32) {
    let n = WRITES.load(Relaxed);
    if n >= t::FR_MAX_PER_BOOT || image_end() > t::OGF_MEMO_ADDR || !t::ogf_memo_page_ours(&memo_page()) {
        warn!("PF b4 ogf memo w refused (n={=u32} image_end=0x{=u32:08x})", n, image_end());
        return;
    }
    WRITES.store(n + 1, Relaxed);
    let w = t::ogf_memo_build(len, trailer, file_crc);
    let fsr = ewp(t::OGF_MEMO_ADDR, t::OGF_MEMO_PAGE, &w);
    info!(
        "PF b4 ogf memo w len={=u32} tail=0x{=u32:08x} fcrc=0x{=u32:08x} fsr=0x{=u32:x} verify={=bool}",
        len,
        trailer,
        file_crc,
        fsr,
        memo_page() == w
    );
}
