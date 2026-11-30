//! `ps-run6h` (boot stage B3, `docs/research/ag16k-b3-plan.md`): the SD
//! card, the GDI and the fast FIFO path of the harness that serves a real
//! GDI to the Dreamcast BIOS. The protocol is E2 / E3's
//! (`pinfind_run6e.rs`, `pinfind_run6g.rs`); this module adds:
//!
//! - the card (B1's way, `b1.rs`): HSMCI, FAT32, `NETGD.BIT` (the v55s
//!   image: length, POSIX cksum, CRC-32, one CRC per sector) as the PS
//!   source of the v55s load (no bitstream in this ELF), read only (CMD17);
//! - the GDI in folder `NN` (variant bits 30:24, default 01): the `.gdi`
//!   parsed (`discimg::gdi`), each track's file found (8.3 or long name)
//!   and sized, the disc (`psload::run6h::HDisc`) for TOC / REQ_SES /
//!   REQ_STAT / CD_READ;
//! - the sector window: whole 2048-byte sectors read from the track files
//!   (a 2352 file: the 2048 data bytes after the 16-byte header) into
//!   CD_READ_BUF (free once the gate and the load are done);
//! - the SMC (`psload::b1::SMC` T2, the timing B1 matched against
//!   bit-banging on v55s) and DMAC channel 0: a chunk of FIFO words pushed
//!   to core slot 9 in pieces of 510, bounded waits; the pins back to the
//!   harness's bit-banged idle after each chunk. Every fault path stops the
//!   DMAC and returns the pins first (`smc_kill`, from `s11::release_all`).
//!
//! Logged as `PF b3 ...`; `tools/pinfind/psmodel.py --run6` reads them.

use super::{pio, TRIPPED};
use crate::fat;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use defmt::{error, info};
use embassy_atsam3::{hsmci, pac};
use embedded_sdmmc::ShortFileName;
use fatmap::extent::Extent;
use heapless::Vec;
use psload::b1 as b1t;
use psload::run6h as h;
use psload::PsSource;

const MCK_HZ: u32 = bootcore::part::MCK_HZ;

// ---- the variant -------------------------------------------------------------------------------

/// The raw B3 variant (GPBR2); `pinfind::variant()` holds its
/// `run6h::eff_variant` for the shared E2 / E3 code.
static VAR_H: AtomicU32 = AtomicU32::new(0);
pub fn set_var(v: u32) {
    VAR_H.store(v, Relaxed)
}
pub fn var() -> u32 {
    VAR_H.load(Relaxed)
}

// ---- the card ----------------------------------------------------------------------------------

static SD_ON: AtomicBool = AtomicBool::new(false);
const SD_PINS: u32 = 0x1F8; // PA3..PA8

/// The SD lines back to PIO inputs (any context, idempotent).
#[inline(always)]
pub fn sd_off() {
    if SD_ON.swap(false, Relaxed) {
        unsafe {
            pio(0).odr.write_with_zero(|w| w.bits(SD_PINS));
            pio(0).per.write_with_zero(|w| w.bits(SD_PINS));
        }
    }
}

struct Card {
    geom: Option<fat::Geometry>,
    /// NETGD.BIT's runs and one CRC-32 per 512-byte sector.
    ext: Vec<Extent, 16>,
    sec: [u32; b1t::SECTORS],
}
static mut CARD: Card = Card { geom: None, ext: Vec::new(), sec: [0; b1t::SECTORS] };
fn card() -> &'static mut Card {
    unsafe { &mut *core::ptr::addr_of_mut!(CARD) }
}

/// The disc in SRAM1 beside CD_READ_BUF (NOLOAD: written by `mount`
/// before any use). Each track's file (first cluster, size) lives in SRAM0
/// since B5 grew HDisc by 4 B and ps-run6h's .sram1 no longer fit 16 KB.
#[link_section = ".sram1"]
static mut HD: h::HDisc = h::HDISC0;
static mut FILES: [(u32, u32); h::NTRK_H] = [(0, 0); h::NTRK_H];
pub fn disc() -> &'static h::HDisc {
    unsafe { &*core::ptr::addr_of!(HD) }
}

fn read_block(lba: u32, buf: &mut [u8; 512]) -> bool {
    sd_on();
    unsafe { hsmci::read_block(lba, buf) }.is_ok()
}

/// The SD lines back to HSMCI (peripheral A; `hsmci::init` set ABSR and
/// [`sd_off`] leaves it alone) before every read. `fpga_off` calls
/// [`sd_off`] on every exit of a load step, including the gate's probes
/// before the v55s load, so without this the NETGD.BIT stream read nothing
/// (HW 2026-11-29 b3-12b: `PF r4 load r=4 bytes=0`, after the mount had
/// read and checked the same sectors).
#[inline(always)]
fn sd_on() {
    if !SD_ON.swap(true, Relaxed) {
        unsafe { pio(0).pdr.write_with_zero(|w| w.bits(SD_PINS)) };
    }
}

/// Why the mount stopped (`PF b3 mnt r=`, then `halt`).
pub const MNT_OK: u8 = 0;
pub const MNT_SD: u8 = 1;
pub const MNT_FAT: u8 = 2;
pub const MNT_BIT: u8 = 3;
pub const MNT_DIR: u8 = 4;
pub const MNT_GDI: u8 = 5;
pub const MNT_TRK: u8 = 6;

/// The card, NETGD.BIT and the GDI (after the arm, the 10 s wait; before
/// the gate and the loads; nothing of the FPGA is driven here). Err: the
/// `MNT_*` reason (logged).
pub fn mount() -> Result<(), u8> {
    unsafe {
        HD = h::HDISC0;
        FILES = [(0, 0); h::NTRK_H];
    }
    let cd = pio(0).pdsr.read().bits() & (1 << 1) != 0;
    SD_ON.store(true, Relaxed);
    unsafe { hsmci::init(MCK_HZ) };
    let t0 = embassy_time::Instant::now();
    let c = match embassy_futures::block_on(crate::sdcard::init()) {
        Ok(c) => c,
        Err(e) => {
            error!("PF b3 sd r=1 cd={=bool} err={}", cd, e);
            return Err(MNT_SD);
        }
    };
    let hc = c.capacity == crate::sdcard::CardCapacity::HighCapacity;
    let bus4 = unsafe { (*pac::HSMCI::ptr()).sdcr.read().bits() } >> 6 & 3 == 2;
    let hz = if bus4 { unsafe { hsmci::set_clock_hz(b1t::SD_HZ) } } else { 0 };
    info!(
        "PF b3 sd r={=u8} cd={=bool} hc={=bool} blocks={=u32} bus4={=bool} hz={=u32} ms={=u32}",
        if hc { 0u8 } else { 2 },
        cd,
        hc,
        c.size_blocks,
        bus4,
        hz,
        (embassy_time::Instant::now() - t0).as_millis() as u32
    );
    if !hc {
        return Err(MNT_SD);
    }
    let Some(g) = fat::probe() else {
        info!("PF b3 fat r=1");
        return Err(MNT_FAT);
    };
    info!("PF b3 fat r=0 spc={=u32} root={=u32}", g.blocks_per_cluster, g.root_cluster);
    bit(&g)?;
    gdi(&g)?;
    card().geom = Some(g);
    Ok(())
}

/// NETGD.BIT: found in the root, mapped whole, length / cksum / CRC-32 of
/// v55s (`psload::b1::IMAGE`), a CRC per sector kept.
fn bit(g: &fat::Geometry) -> Result<(), u8> {
    let k = card();
    let mut buf = [0u8; 512];
    let name = ShortFileName::create_from_str("NETGD.BIT").unwrap();
    let Some(e) = fat::find_in_dir(g, g.root_cluster, &name, &mut buf).filter(|e| !e.is_dir) else {
        info!("PF b3 bit found=false");
        return Err(MNT_BIT);
    };
    k.ext.clear();
    let mapped = fat::map_extents(g, &e, &mut k.ext).is_ok();
    let mut ck = psload::guarded::Cksum::new();
    let mut crc = b1t::CRC_INIT;
    let mut ok = mapped && e.size as usize == b1t::IMAGE.len;
    if ok {
        for s in 0..b1t::SECTORS {
            match fat::locate(&k.ext, s as u32 * 512) {
                Some((lba, _, _)) if read_block(lba, &mut buf) => {}
                _ => {
                    ok = false;
                    break;
                }
            }
            let len = (b1t::IMAGE.len - s * 512).min(512);
            for &b in &buf[..len] {
                ck.update(b);
            }
            crc = b1t::crc32_update(crc, &buf[..len]);
            k.sec[s] = b1t::crc32(&buf[..len]);
        }
    }
    let (ckv, crcv) = (ck.finish(), b1t::crc32_finish(crc));
    let ok = ok && ckv == b1t::IMAGE.cksum && crcv == b1t::IMAGE_CRC32;
    info!(
        "PF b3 bit found=true size={=u32} ext={=u8} mapped={=bool} ck={=u32} crc=0x{=u32:08x} ok={=bool}",
        e.size,
        k.ext.len() as u8,
        mapped,
        ckv,
        crcv,
        ok
    );
    if ok {
        Ok(())
    } else {
        Err(MNT_BIT)
    }
}

/// Every 32-byte entry of the directory at `cluster` until `f` says stop.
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

struct Sink {
    r: u8,
    n: u8,
}
impl discimg::TrackSink for Sink {
    type Error = ();
    fn clear(&mut self) {
        self.n = 0;
    }
    fn push(&mut self, d: &discimg::TrackDesc) -> Result<(), ()> {
        self.n = self.n.saturating_add(1);
        if self.r != h::GDI_OK {
            return Ok(());
        }
        let Some(g) = card_geom_tmp() else { return Err(()) };
        let mut buf = [0u8; 512];
        let name = d.filename.as_str();
        let short = if name.is_ascii() { ShortFileName::create_from_str(name).ok() } else { None };
        let dcl = DIR_CL.load(Relaxed);
        let e = short
            .and_then(|s| fat::find_in_dir(&g, dcl, &s, &mut buf))
            .or_else(|| fat::lookup(&g, dcl, &fat::Key::Long(name), &mut buf))
            .filter(|e| !e.is_dir);
        let ss = d.sector_size as u32;
        let size = e.map_or(0, |e| e.size);
        let t = h::HTrk { no: d.number, ctrl: d.ctrl, ss: d.sector_size, lba: d.start_lba, count: if ss != 0 { size / ss } else { 0 }, ..h::HTRK0 };
        info!(
            "PF b3 trk n={=u8} lba={=u32} ctrl={=u8} ss={=u16} found={=bool} size={=u32} count={=u32} file={=str}",
            t.no,
            t.lba,
            t.ctrl,
            t.ss,
            e.is_some(),
            size,
            t.count,
            name
        );
        let Some(e) = e else {
            self.r = h::GDI_MISSING;
            return Ok(());
        };
        let hd = unsafe { &mut *core::ptr::addr_of_mut!(HD) };
        let i = hd.nt as usize;
        match hd.push(t) {
            Ok(()) => unsafe { (*core::ptr::addr_of_mut!(FILES))[i] = (e.first_cluster, e.size) },
            Err(r) => self.r = r,
        }
        Ok(())
    }
}
static DIR_CL: AtomicU32 = AtomicU32::new(0);
static mut GEOM_TMP: Option<fat::Geometry> = None;
fn card_geom_tmp() -> Option<fat::Geometry> {
    unsafe { *core::ptr::addr_of!(GEOM_TMP) }
}

/// The GDI of folder NN: the first `.GDI` there, parsed; every track file
/// found and sized.
fn gdi(g: &fat::Geometry) -> Result<(), u8> {
    let dir = h::vh_dir(var());
    let nm = [b'0' + dir / 10, b'0' + dir % 10];
    let fname = core::str::from_utf8(&nm[..]).unwrap_or("01");
    let mut buf = [0u8; 512];
    let folder = ShortFileName::create_from_str(fname).unwrap();
    let Some(d) = fat::find_in_dir(g, g.root_cluster, &folder, &mut buf).filter(|e| e.is_dir) else {
        info!("PF b3 gdi r=1 dir={=u8} (no folder)", dir);
        return Err(MNT_DIR);
    };
    DIR_CL.store(d.first_cluster, Relaxed);
    let mut ge: Option<fat::Entry> = None;
    walk_dir(g, d.first_cluster, |e| {
        if e[11] & 0x10 == 0 && e[8..11].eq_ignore_ascii_case(b"GDI") {
            let rd16 = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]) as u32;
            let mut short = [0u8; 11];
            short.copy_from_slice(&e[..11]);
            ge = Some(fat::Entry {
                first_cluster: rd16(0x14) << 16 | rd16(0x1A),
                size: u32::from_le_bytes([e[0x1C], e[0x1D], e[0x1E], e[0x1F]]),
                is_dir: false,
                short,
            });
            return false;
        }
        true
    });
    let Some(ge) = ge else {
        info!("PF b3 gdi r=2 dir={=u8} (no .GDI)", dir);
        return Err(MNT_GDI);
    };
    // The text into CD_READ_BUF (free: no LZMA source exists yet).
    let text = crate::ide::loader_scratch();
    let len = ge.size as usize;
    let mut ext: Vec<Extent, 16> = Vec::new();
    let mut ok = len <= text.len() && fat::map_extents(g, &ge, &mut ext).is_ok();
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
    unsafe { GEOM_TMP = Some(*g) };
    let mut sink = Sink { r: h::GDI_OK, n: 0 };
    let parsed = ok && discimg::gdi::parse(&text[..len], &mut sink).is_ok();
    let r = if !parsed {
        3
    } else if sink.r != h::GDI_OK {
        10 + sink.r
    } else if disc().check() != h::GDI_OK {
        10 + h::GDI_EMPTY
    } else {
        0
    };
    let hd = disc();
    info!(
        "PF b3 gdi r={=u8} dir={=u8} size={=u32} ntrk={=u8} nt={=u8} boot={=u32} lead={=u32}",
        r,
        dir,
        ge.size,
        sink.n,
        hd.nt,
        hd.boot_lba(),
        hd.leadout_lba()
    );
    if r != 0 {
        return Err(if sink.r == h::GDI_MISSING { MNT_TRK } else { MNT_GDI });
    }
    Ok(())
}

// ---- NETGD.BIT as the PS source ------------------------------------------------------------------

/// The v55s image from the card, sector by sector; a sector is used only
/// if its CRC is the mount's (else the source fails: `Decode`, no byte of
/// it goes out). B1's `SdSource`.
pub struct BitSource {
    off: u32,
    buf: [u8; 512],
    failed: bool,
}
impl BitSource {
    pub fn new() -> Self {
        BitSource { off: 0, buf: [0; 512], failed: false }
    }
    #[inline(never)]
    fn fill(&mut self) -> bool {
        let k = card();
        let s = (self.off / 512) as usize;
        let ok = match fat::locate(&k.ext, self.off) {
            Some((lba, _, _)) => read_block(lba, &mut self.buf),
            None => false,
        };
        let len = (b1t::IMAGE.len - s * 512).min(512);
        ok && s < b1t::SECTORS && b1t::crc32(&self.buf[..len]) == k.sec[s]
    }
}
impl Iterator for BitSource {
    type Item = u8;
    #[inline(always)]
    fn next(&mut self) -> Option<u8> {
        if self.failed || self.off as usize >= b1t::IMAGE.len {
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
impl PsSource for BitSource {
    fn failed(&self) -> bool {
        self.failed
    }
    fn produced(&self) -> u32 {
        self.off
    }
}

// ---- the sector window ----------------------------------------------------------------------------

/// CD_READ_BUF as halfwords: [`h::WIN_SECTORS`] sectors from `WIN_FAD`.
const WIN_WORDS: usize = (h::WIN_SECTORS * h::SECTOR_WORDS) as usize;
static WIN_FAD: AtomicU32 = AtomicU32::new(0);
static WIN_N: AtomicU32 = AtomicU32::new(0);
/// The track whose extents are mapped (`u32::MAX`: none).
static EXT_TRK: AtomicU32 = AtomicU32::new(u32::MAX);
static mut TEXT: Vec<Extent, 32> = Vec::new();
/// SD read time (cycles) since the last `take_sd_cycles`.
static SD_CYC: AtomicU32 = AtomicU32::new(0);
#[link_section = ".sram1"]
static mut BLK: [u8; 512] = [0; 512];

fn win() -> &'static mut [u16] {
    let b = crate::ide::loader_scratch();
    // CD_READ_BUF is a byte array: start at its first 4-aligned byte.
    let a = (4 - (b.as_ptr() as usize & 3)) & 3;
    assert!(b.len() >= a + WIN_WORDS * 2);
    unsafe { core::slice::from_raw_parts_mut(b.as_mut_ptr().add(a) as *mut u16, WIN_WORDS) }
}
/// The window's words (sector `i` of the window at `i * 1024`).
pub fn words() -> &'static [u16] {
    win()
}
/// Forget the window (a new read: the card is the truth).
pub fn win_reset() {
    WIN_N.store(0, Relaxed);
}

fn cyc_now() -> u32 {
    unsafe { core::ptr::read_volatile(0xE000_1004 as *const u32) }
}
/// us of SD reads since the last call.
pub fn take_sd_us() -> u32 {
    SD_CYC.swap(0, Relaxed) / (MCK_HZ / 1_000_000)
}

/// Sector `fad`'s 2048 bytes into `dst` (1024 words), from its track file.
fn read_sector(fad: u32, dst: &mut [u16]) -> bool {
    // Before `fat::map_extents` too: its FAT reads use fat.rs's own
    // `read_block`, which does not call [`sd_on`].
    sd_on();
    let hd = disc();
    let Some((ti, off)) = h::locate(hd, fad) else { return false };
    let Some(g) = card().geom.as_ref() else { return false };
    let ext = unsafe { &mut *core::ptr::addr_of_mut!(TEXT) };
    if EXT_TRK.load(Relaxed) != ti as u32 {
        EXT_TRK.store(u32::MAX, Relaxed);
        let (cl, size) = unsafe { (*core::ptr::addr_of!(FILES))[ti] };
        let e = fat::Entry { first_cluster: cl, size, is_dir: false, short: [b' '; 11] };
        ext.clear();
        if fat::map_extents(g, &e, ext).is_err() {
            return false;
        }
        EXT_TRK.store(ti as u32, Relaxed);
    }
    let bytes = unsafe { core::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut u8, 2048) };
    // One block for a 2352 file's split sectors: in SRAM1 (the hold's stack
    // already carries the PS source and the tests).
    let blk = unsafe { &mut *core::ptr::addr_of_mut!(BLK) };
    let mut o = 0usize;
    while o < 2048 {
        let at = off + o as u32;
        let Some((lba, _, _)) = fat::locate(ext, at & !511) else { return false };
        let a = (at % 512) as usize;
        let m = (512 - a).min(2048 - o);
        if a == 0 && m == 512 {
            let d: &mut [u8; 512] = (&mut bytes[o..o + 512]).try_into().unwrap();
            if !read_block(lba, d) {
                return false;
            }
        } else {
            if !read_block(lba, blk) {
                return false;
            }
            bytes[o..o + m].copy_from_slice(&blk[a..a + m]);
        }
        o += m;
    }
    true
}

/// The run's end (the tests' ms) for a DMA read in progress.
static RUN_END: AtomicU32 = AtomicU32::new(u32::MAX);
pub fn set_run_end(ms: u32) {
    RUN_END.store(ms, Relaxed)
}
/// `now` (the tests' ms) is at / past the run's end.
pub fn run_over(now: u32) -> bool {
    now >= RUN_END.load(Relaxed)
}

/// The window holds sectors `fad0 .. fad0 + ns` at its start (what it
/// already holds is moved down, the rest read). `tick` runs before each
/// sector read (the caller's refresh when due: a slow card cannot make it
/// late). Ok(false): an SD read failed (the window is then empty); Err:
/// `tick`'s abort.
pub fn win_load(fad0: u32, ns: u32, tick: &mut dyn FnMut() -> Result<(), u8>) -> Result<bool, u8> {
    let c0 = cyc_now();
    let w = win();
    let (f, n) = (WIN_FAD.load(Relaxed), WIN_N.load(Relaxed));
    let mut have = 0u32;
    if n != 0 && fad0 >= f && fad0 < f + n {
        let k = fad0 - f;
        have = n - k;
        w.copy_within((k * h::SECTOR_WORDS) as usize..(n * h::SECTOR_WORDS) as usize, 0);
    }
    WIN_FAD.store(fad0, Relaxed);
    let mut ok = true;
    while have < ns {
        if let Err(ab) = tick() {
            WIN_N.store(0, Relaxed);
            return Err(ab);
        }
        let a = (have * h::SECTOR_WORDS) as usize;
        if !read_sector(fad0 + have, &mut w[a..a + h::SECTOR_WORDS as usize]) {
            ok = false;
            have = 0;
            break;
        }
        have += 1;
    }
    WIN_N.store(have, Relaxed);
    SD_CYC.fetch_add(cyc_now().wrapping_sub(c0), Relaxed);
    Ok(ok)
}

// ---- the SMC and the DMAC --------------------------------------------------------------------------

static SMC_ON: AtomicBool = AtomicBool::new(false);
static DMAC_UP: AtomicBool = AtomicBool::new(false);
/// The SMC may be used (variant bit 17 clear, no chunk mismatched yet).
static SMC_OK: AtomicBool = AtomicBool::new(false);
const DM: u32 = psload::sweep11::DATA_MASK[1];
const _: () = assert!(DM & b1t::SMC_PIOB == DM && psload::sweep11::DATA_MASK[0] == 0 && psload::sweep11::DATA_MASK[2] == 0);
const FPGA: usize = embassy_atsam3::smc::FPGA_BASE;

pub fn smc_ok() -> bool {
    SMC_OK.load(Relaxed)
}
/// A chunk mismatched: bit-banged pushes for the rest of the run.
pub fn smc_bad() {
    SMC_OK.store(false, Relaxed)
}

/// The SMC's CS3 timing (T2), the SMC / DMAC clocks, DMAC channel 0. The
/// pins stay PIO (the harness's) until [`push`].
pub fn smc_init() {
    if !h::vh_smc(var()) {
        return;
    }
    let tm = &b1t::SMC[b1t::NSMC - 1];
    unsafe {
        // PMC: the SMC (PID 9) clock (B1 found it on; idempotent).
        (*pac::PMC::PTR).pmc_pcer0.write_with_zero(|w| w.bits(1 << 9));
        let smc = &*pac::SMC::PTR;
        smc.setup3.write(|w| w.bits(b1t::setup_reg(tm)));
        smc.pulse3.write(|w| w.bits(b1t::pulse_reg(tm)));
        smc.cycle3.write(|w| w.bits(b1t::cycle_reg(tm)));
        smc.mode3.write(|w| w.bits(b1t::mode_reg(tm)));
        embassy_atsam3::dmac::init();
    }
    DMAC_UP.store(true, Relaxed);
    SMC_OK.store(true, Relaxed);
}

/// Any context, idempotent: the DMAC channel stopped and the SMC pins back
/// to PIO (D open drain, as the harness's idle). First in
/// `s11::release_all`.
#[inline(always)]
pub fn smc_kill() {
    if DMAC_UP.load(Relaxed) {
        unsafe { (*pac::DMAC::PTR).chdr.write_with_zero(|w| w.bits(1)) };
        cortex_m::asm::dsb();
    }
    if SMC_ON.swap(false, Relaxed) {
        unsafe {
            pio(1).per.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
            pio(2).per.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
            pio(1).mder.write_with_zero(|w| w.bits(DM));
        }
    }
}

/// The bus pins to the SMC (core mode: PA26 stays a PIO line; D released
/// first, multi-drive off on D so the SMC can drive them both ways).
fn attach() -> bool {
    cortex_m::interrupt::free(|_| {
        if TRIPPED.load(Relaxed) || !SMC_OK.load(Relaxed) {
            return false;
        }
        unsafe {
            let b = pio(1);
            b.odr.write_with_zero(|w| w.bits(DM));
            b.mddr.write_with_zero(|w| w.bits(DM));
            let ab = b.absr.read().bits();
            b.absr.write_with_zero(|w| w.bits(ab & !b1t::SMC_PIOB | b1t::SMC_PIOB_B));
            let c = pio(2);
            let ac = c.absr.read().bits();
            c.absr.write_with_zero(|w| w.bits(ac & !b1t::SMC_PIOC));
            SMC_ON.store(true, Relaxed);
            b.pdr.write_with_zero(|w| w.bits(b1t::SMC_PIOB));
            c.pdr.write_with_zero(|w| w.bits(b1t::SMC_PIOC));
        }
        true
    })
}
/// Back to the bit-banged idle: the SMC's last write finished (DSB, then a
/// read of slot 0 = HW_INFO, no side effect; it completes after every
/// earlier SMC access), PIO again, D open drain.
fn detach() {
    cortex_m::interrupt::free(|_| {
        if !SMC_ON.load(Relaxed) {
            return;
        }
        cortex_m::asm::dsb();
        let _ = unsafe { core::ptr::read_volatile(FPGA as *const u16) };
        cortex_m::asm::dsb();
        smc_kill();
    })
}
/// Longest one DMAC piece may take (510 words at T0 is 0.32 ms).
const PIECE_MAX: u32 = MCK_HZ / 100;
fn dma_idle() -> bool {
    let c0 = cyc_now();
    while embassy_atsam3::dmac::busy() {
        if TRIPPED.load(Relaxed) || cyc_now().wrapping_sub(c0) > PIECE_MAX {
            unsafe { (*pac::DMAC::PTR).chdr.write_with_zero(|w| w.bits(1)) };
            return false;
        }
    }
    true
}

/// `src` pushed to core slot 9 by the DMAC through the SMC (the caller
/// holds core mode, DMA off, and checks the level after). False: not
/// attached, tripped, or a piece did not finish (the pins are back either
/// way).
pub fn push(src: &[u16]) -> bool {
    if !attach() {
        return false;
    }
    let dst = unsafe { (FPGA as *mut u16).add(psload::run6::SL_FIFO as usize) };
    let mut i = 0usize;
    let mut ok = true;
    while i < src.len() {
        let n = (src.len() - i).min(h::DMAC_PIECE as usize);
        if !dma_idle() {
            ok = false;
            break;
        }
        unsafe { embassy_atsam3::dmac::push_halfwords(src[i..].as_ptr(), dst, n as u32) };
        if !dma_idle() {
            ok = false;
            break;
        }
        i += n;
    }
    detach();
    ok
}

// ---- counters ------------------------------------------------------------------------------------

const ZC: AtomicU32 = AtomicU32::new(0);
static CNT: [AtomicU32; h::NC] = [ZC; h::NC];
pub fn count_add(i: usize, n: u32) {
    CNT[i].fetch_add(n, Relaxed);
}
pub fn count_set(i: usize, v: u32) {
    CNT[i].store(v, Relaxed);
}
/// `PF b3 sum c=` (`run6h::C_*`).
pub fn log_sum() {
    let mut c = [0u32; h::NC];
    for (i, x) in CNT.iter().enumerate() {
        c[i] = x.load(Relaxed);
    }
    c[h::C_SMC_ON] = smc_ok() as u32;
    info!("PF b3 sum var=0x{=u32:08x} c={=[?]}", var(), &c[..]);
}
