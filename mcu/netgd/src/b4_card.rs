//! `b4` (boot stage B4): the SD card, `NETGD.BIT`, the GDI of the folder and
//! the sector window. Ported from the B3 harness (`pinfind_run6h.rs`, HW
//! 2026-11-29 runs 48-57) without its harness hooks:
//!
//! - HSMCI 4-bit at 12 MHz (`psload::b1::SD_HZ`), SDHC / SDXC only, read
//!   only (CMD17 single blocks; no write function is called in this build);
//! - FAT32 (`fat.rs`), `NETGD.BIT` in the root: mapped whole, its length,
//!   POSIX cksum and CRC-32 must be the image's (`psload::b4::IMAGE`: v55q since b6v4, v55r since b6v7), a CRC per
//!   512-byte sector is kept and checked again as the PS source reads it;
//! - the folder `NN`: its first `.GDI` parsed (`discimg::gdi`), each track
//!   file found (8.3 or long name) and sized (`psload::run6h::HDisc`); with
//!   no `.GDI`, its first `.CDI` (a MIL-CD / CD-ROM image, B4 v1): the
//!   descriptor at the file's end parsed (`discimg::cdi::parse_info`), every
//!   track a range of that one file (`file_offset`, 2048 / 2336 / 2352 a
//!   sector, Mode 1 or Mode 2 Form 1), served as a CD (`HDisc::cdi`);
//! - the window: whole 2048-byte user-data sectors from the track files (a
//!   2352 file: the 2048 bytes after the 16-byte header; a CDI track as
//!   `HTrk::user_off`) in SRAM1.
//!
//! The SD lines (PA3..PA8) stay HSMCI from the mount to the stop: nothing in
//! B4 puts them back to PIO while reads are still needed (B3 pitfall 2).

use super::pio;
use crate::fat;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use defmt::{error, info};
use embassy_atsam3::{hsmci, pac};
use embedded_sdmmc::ShortFileName;
use fatmap::extent::{ChainMap, Extent};
use heapless::Vec;
use psload::b1 as b1t;
use psload::b4 as t;
use psload::b7;
use psload::b7rob as rob;
#[cfg(feature = "resident")]
use psload::b8ogf as b8;
use psload::cdrd as x;
use psload::run6h as h;
use psload::PsSource;

const MCK_HZ: u32 = bootcore::part::MCK_HZ;

static SD_ON: AtomicBool = AtomicBool::new(false);
const SD_PINS: u32 = 0x1F8; // PA3..PA8
/// B4 v3: how long the mount waits for PA1 (card detect) to read low.
const CD_WAIT_MS: u32 = 1500;

/// The SD lines back to PIO inputs (the stop paths; any context, idempotent).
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
    sec: [u32; t::SECTORS],
}
static mut CARD: Card = Card { geom: None, ext: Vec::new(), sec: [0; t::SECTORS] };
fn card() -> &'static mut Card {
    unsafe { &mut *core::ptr::addr_of_mut!(CARD) }
}

/// The disc and each track's file (first cluster, size, the byte offset of
/// the track's first stored sector: 0 for a GDI's own files, the CDI
/// track's `file_offset`), in SRAM1 (NOLOAD: written by `mount` before any
/// use).
#[link_section = ".sram1"]
static mut HD: h::HDisc = h::HDISC0;
#[link_section = ".sram1"]
static mut FILES: [(u32, u32, u32); h::NTRK_H] = [(0, 0, 0); h::NTRK_H];
pub fn disc() -> &'static h::HDisc {
    unsafe { &*core::ptr::addr_of!(HD) }
}
/// B5v4: the last `gdi` / `cdi` result code (the `PF b4 gdi r=` value: 1 no
/// folder, 2 no image, 3 parse, 4 not mapped, 10 + `GDI_*`; 0 ok).
static LAST_R: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
pub fn last_r() -> u8 {
    LAST_R.load(Relaxed)
}
/// B5v4: the folder served holds no disc that mounts (a `0x52` step landed
/// on it): `HD` empty.
static EMPTY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn is_empty() -> bool {
    EMPTY.load(Relaxed)
}
/// B5v4: serve folder `dir` as an empty drive (its image did not mount):
/// nothing mapped, no tracks, the position moved there (so the next `0x52`
/// step goes on from it, as a GDEMU shows an empty folder).
pub fn set_empty(dir: u16) {
    win_reset();
    audio_forget();
    EXT_CL.store(u32::MAX, Relaxed);
    unsafe {
        HD = h::HDISC0;
        FILES = [(0, 0, 0); h::NTRK_H];
    }
    CUR_DIR.store(dir, Relaxed);
    EMPTY.store(true, Relaxed);
}

fn read_block(lba: u32, buf: &mut [u8; 512]) -> bool {
    if !SD_ON.load(Relaxed) {
        return false;
    }
    unsafe { hsmci::read_block(lba, buf) }.is_ok()
}

/// The card and NETGD.BIT (nothing of the FPGA is touched here); the disc
/// is `mount_dir`'s (b7v4: GDEMU.INI is read between the two). Err: the
/// `psload::b4::ESC_*` reason (logged).
pub async fn mount_card() -> Result<(), u8> {
    unsafe {
        HD = h::HDISC0;
        FILES = [(0, 0, 0); h::NTRK_H];
    }
    // B4 v3: PA1 (card detect, low = a card in, census role / B3 HW logs)
    // read high on every failed warm-reset boot (HW 2026-11-29, b4-1 / b4-5)
    // and low on the B3 harness's mounts 10 s after the same resets. Give it
    // up to CD_WAIT_MS to go low before the first command (a power-on with
    // PA1 already low costs nothing), and log how long it took.
    let cd0 = pio(0).pdsr.read().bits() & (1 << 1) != 0;
    let w0 = super::ms();
    let mut cd = cd0;
    while cd && super::ms().wrapping_sub(w0) < CD_WAIT_MS {
        cd = pio(0).pdsr.read().bits() & (1 << 1) != 0;
    }
    let cd_wait = super::ms().wrapping_sub(w0);
    if cd0 {
        info!("PF b4 sd cd0=true cd={=bool} cd_wait={=u32} (PA1 high at mount start)", cd, cd_wait);
    }
    // R218: the register dump (`PF b4 sd early` / `sd host`) in DIAG builds only.
    if super::DIAG {
        crate::sdcard::hostdiag::log_start(super::ms(), cd_wait);
    }
    SD_ON.store(true, Relaxed);
    // The HSMCI from scratch (PMC clock off / on, SWRST, pins), its divider
    // from the MCK the PMC registers say (MCK_HZ = 96 MHz expected).
    unsafe { crate::sdcard::hostdiag::hard_reset() };
    let t0 = embassy_time::Instant::now();
    let (r, tries) = crate::sdcard::init_recover().await;
    super::prev::set(t::P_SD, tries as u32 | if r.is_ok() { 0 } else { 1 << 8 });
    let c = match r {
        Ok(c) => c,
        Err(e) => {
            error!("PF b4 sd r=1 cd={=bool} tries={=u8} err={}", cd, tries, e);
            return Err(t::ESC_SD);
        }
    };
    let hc = c.capacity == crate::sdcard::CardCapacity::HighCapacity;
    let bus4 = unsafe { (*pac::HSMCI::ptr()).sdcr.read().bits() } >> 6 & 3 == 2;
    let hz = if bus4 { unsafe { hsmci::set_clock_hz(SD_HZ) } } else { 0 };
    info!(
        "PF b4 sd r={=u8} cd={=bool} tries={=u8} hc={=bool} blocks={=u32} bus4={=bool} hz={=u32} ms={=u32}",
        if hc { 0u8 } else { 2 },
        cd,
        tries,
        hc,
        c.size_blocks,
        bus4,
        hz,
        (embassy_time::Instant::now() - t0).as_millis() as u32
    );
    if !hc {
        // fat.rs and CMD17 here address blocks (SDHC / SDXC).
        return Err(t::ESC_SD);
    }
    #[cfg(feature = "resident")]
    if super::SDW {
        SDW_CAP.store(c.size_blocks, Relaxed);
    }
    let Some(g) = fat::probe() else {
        info!("PF b4 fat r=1");
        return Err(t::ESC_FAT);
    };
    info!("PF b4 fat r=0 spc={=u32} root={=u32}", g.blocks_per_cluster, g.root_cluster);
    card().geom = Some(g);
    // R211: a different application in NETGD.OGF -> ask the resident to
    // install it (does not return then). Before NETGD.BIT is checked, so an
    // update that comes with a new bitstream is installed even while the
    // card's NETGD.BIT does not suit this (old) application.
    #[cfg(feature = "resident")]
    ogf_check(&g);
    bit(&g)
}

/// CRC-32 of the first image's payload (file bytes 512 .. 512 + len) as
/// the card holds them now. None on a read error.
#[cfg(feature = "resident")]
fn ogf_payload_crc(ext: &[Extent], len: u32, buf: &mut [u8; 512]) -> Option<u32> {
    let mut c = b1t::CRC_INIT;
    let mut off = 512u32;
    let end = 512u32.checked_add(len)?;
    while off < end {
        let (lba, _, _) = fat::locate(ext, off)?;
        if !read_block(lba, buf) {
            return None;
        }
        let n = (end - off).min(512) as usize;
        c = b1t::crc32_update(c, &buf[..n]);
        off += 512;
    }
    Some(b1t::crc32_finish(c))
}

/// R211: `NETGD.OGF` in the root holding an application other than this one
/// (`bootcore::ogfw::app_differs`: header for this board and layout, then
/// length and trailer CRC against this image's) -> GPBR0 request and reset
/// (`resident::request_recovery`), before anything of the FPGA or G1 is
/// touched. Not when the resident's report says this boot already is the
/// answer to a request (rule X6). A file the resident refused for its
/// content (result 5 or 8) is remembered in the spare page 0x9FE00 and not
/// asked for again until the card holds another one (F3,
/// `psload::b4::ogf_action`). A missing, foreign or unreadable file changes
/// nothing (logged).
#[cfg(feature = "resident")]
fn ogf_check(g: &fat::Geometry) {
    use bootcore::app::{APP_BASE, DESC_OFF};
    let mut buf = [0u8; 512];
    let name = ShortFileName::create_from_str("NETGD.OGF").unwrap();
    let Some(e) = fat::find_in_dir(g, g.root_cluster, &name, &mut buf).filter(|e| !e.is_dir) else {
        info!("PF b4 ogf found=false");
        return;
    };
    let mut ext: Vec<Extent, 16> = Vec::new();
    if fat::map_extents(g, &e, &mut ext).is_err() || e.size < 1024 {
        info!("PF b4 ogf found=true size={=u32} unusable (too short or too fragmented)", e.size);
        return;
    }
    // R212: the map the BBA update writes through (also for a file whose
    // header is invalid: an update cut by a power loss is finished by
    // running the tool again).
    if super::OGFW {
        ogfw_keep(g, &e, &ext, &mut buf);
    }
    let mut head = [0u8; 512];
    let Some((lba0, _, _)) = fat::locate(&ext, 0) else { return };
    if !read_block(lba0, &mut head) {
        info!("PF b4 ogf read failed");
        return;
    }
    let len = u32::from_le_bytes([head[20], head[21], head[22], head[23]]);
    // the last word of the first image: file offset 512 + len - 4
    let off = 512u32.wrapping_add(len).wrapping_sub(4);
    let tail = match fat::locate(&ext, off & !511) {
        Some((lba, _, _)) if len >= 512 && off + 4 <= e.size && read_block(lba, &mut buf) => {
            let o = (off & 511) as usize;
            u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]])
        }
        _ => {
            info!("PF b4 ogf size={=u32} len={=u32} unusable (shorter than its header says)", e.size, len);
            return;
        }
    };
    let own_len = unsafe { core::ptr::read_volatile((APP_BASE + DESC_OFF + 8) as *const u32) };
    let own_tr = if own_len >= 4 {
        unsafe { core::ptr::read_volatile((APP_BASE + own_len - 4) as *const u32) }
    } else {
        0
    };
    let v = bootcore::ogfw::app_differs(&head, tail, own_len, own_tr, bootcore::part::Part::Sam3u2e);
    let report = crate::resident::boot_report();
    let allowed = crate::resident::request_allowed(report);
    let (req, result) = report.map_or((false, 0), |r| (r.trigger.request, r.result));
    // F3: the memo of a file the resident refused for its content. Its key
    // includes the CRC of the file's payload (Sonnet S2), read from the card
    // only when it matters: the memo's length and trailer match, or this
    // boot is the refusal to remember (about 90 KB, tens of ms).
    let page = super::flash::memo_page();
    let need = v == Ok(true) && (t::ogf_memo_may_hold(&page, len, tail) || (req && t::ogf_refused_for_content(result)));
    let fcrc = if need { ogf_payload_crc(&ext, len, &mut buf) } else { None };
    let memo = fcrc.is_some_and(|c| t::ogf_memo_holds(&page, len, tail, c));
    let act = t::ogf_action(v == Ok(true), req, result, memo, allowed);
    info!(
        "PF b4 ogf found=true size={=u32} len={=u32} tail=0x{=u32:08x} own_len={=u32} own_tail=0x{=u32:08x} verdict={=?} report={=bool} req={=bool} result={=u8} fcrc={=?} memo={=bool} allowed={=bool} act={=u8}",
        e.size,
        len,
        tail,
        own_len,
        own_tr,
        v.map_err(|r| r as u8),
        report.is_some(),
        req,
        result,
        fcrc,
        memo,
        allowed,
        act as u8
    );
    match act {
        t::OgfAction::Request => {
            error!("PF b4 ogf: a different application in NETGD.OGF; asking the resident to install it (reset)");
            // (RSTC_CR's PERRST resets the HSMCI; the resident starts the
            // card from CMD0.)
            if crate::resident::request_recovery().is_err() {
                info!("PF b4 ogf: request not allowed");
            }
        }
        t::OgfAction::Remember => {
            defmt::warn!("PF b4 ogf: the resident refused this NETGD.OGF (code {=u8}); not asking again for it", result);
            match fcrc {
                Some(c) => super::flash::save_memo(len, tail, c),
                None => defmt::warn!("PF b4 ogf: payload unreadable, memo not written"),
            }
        }
        t::OgfAction::None => {}
    }
}

// ---- R212: the BBA update in place (`psload::b8ogf`, b4_ogf.rs) ---------------------------------

/// The largest file the update writes: one filled application image.
#[cfg(feature = "resident")]
pub const OGFW_MAX_FILE: u32 = 512 + bootcore::app::APP_MAX_LEN;

/// `NETGD.OGF` as the boot mapped it (`ogf_check`), if `b8ogf::map_ok`.
#[cfg(feature = "resident")]
static mut OGFW_MAP: Option<b8::Map> = None;

#[cfg(feature = "resident")]
fn vol_now(g: &fat::Geometry, buf: &mut [u8; 512]) -> Option<b8::Vol> {
    let part = fat::partition_start(buf).ok()?;
    if !read_block(part, buf) {
        return None;
    }
    Some(b8::Vol {
        vol_id: u32::from_le_bytes([buf[0x43], buf[0x44], buf[0x45], buf[0x46]]),
        part_lba: part,
        fat_lba: g.fat_lba,
        data_lba: g.data_lba,
        spc: g.blocks_per_cluster,
        clusters: g.clusters,
        root_cluster: g.root_cluster,
    })
}

#[cfg(feature = "resident")]
fn ogfw_keep(g: &fat::Geometry, e: &fat::Entry, ext: &[Extent], buf: &mut [u8; 512]) {
    let Some(vol) = vol_now(g, buf) else {
        info!("PF b4 ogfw map: MBR unreadable");
        return;
    };
    let mut m = b8::Map::EMPTY;
    m.vol = vol;
    m.first_cluster = e.first_cluster;
    m.size = e.size;
    for (d, x) in m.ext.iter_mut().zip(ext.iter()) {
        *d = b8::Ext { lba: x.lba, blocks: x.blocks };
    }
    m.n = ext.len().min(b8::MAX_EXT) as u8;
    let ok = ext.len() <= b8::MAX_EXT && b8::map_ok(&m, OGFW_MAX_FILE).is_ok();
    info!(
        "PF b4 ogfw map size={=u32} runs={=u8} first_lba={=u32} part={=u32} data={=u32} ok={=bool}",
        m.size,
        m.n,
        m.ext[0].lba,
        vol.part_lba,
        vol.data_lba,
        ok
    );
    if ok {
        unsafe { OGFW_MAP = Some(m) };
    }
}

#[cfg(feature = "resident")]
pub fn ogfw_map() -> Option<b8::Map> {
    unsafe { *core::ptr::addr_of!(OGFW_MAP) }
}

/// The card's volume (MBR, boot sector: the partition start and the volume
/// serial; the geometry is the boot's) and `NETGD.OGF` (first cluster,
/// size) read again now, OPEN's card-swap check. None: the card, the volume
/// or the file cannot be read.
#[cfg(feature = "resident")]
pub fn ogfw_now() -> Option<(b8::Vol, u32, u32)> {
    if !SD_ON.load(Relaxed) {
        return None;
    }
    let g = card().geom?;
    let mut buf = [0u8; 512];
    let name = ShortFileName::create_from_str("NETGD.OGF").ok()?;
    let e = fat::find_in_dir(&g, g.root_cluster, &name, &mut buf).filter(|e| !e.is_dir)?;
    let v = vol_now(&g, &mut buf)?;
    Some((v, e.first_cluster, e.size))
}

/// CMD24 of one sector at the bus clock b4 runs (`SD_HZ`, at most 24 MHz),
/// then CMD17 of the same sector and a compare. Only `b4_ogf.rs` calls it,
/// with an LBA `b8ogf::Sess::write` returned (inside the boot's map).
#[cfg(feature = "resident")]
pub fn ogfw_write(lba: u32, d: &[u8; 512]) -> bool {
    if !SD_ON.load(Relaxed) || unsafe { hsmci::write_block(lba, d) }.is_err() {
        return false;
    }
    let mut b = [0u8; 512];
    read_block(lba, &mut b) && b == *d
}

#[cfg(feature = "resident")]
pub fn ogfw_read(lba: u32, buf: &mut [u8; 512]) -> bool {
    read_block(lba, buf)
}

// ---- R215: the SD write session (`psload::sdw`, b4_sdw.rs) ------------------------------------

/// The card's sectors (the mount's CSD).
#[cfg(feature = "resident")]
static SDW_CAP: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "resident")]
pub fn sdw_cap() -> u32 {
    SDW_CAP.load(Relaxed)
}

/// The session's allow list, built at ARM: the fixed areas (MBR / gap,
/// the volume boot sector and its backup, past the volume) and the runs of
/// `NETGD.BIT`, `NETGD.OGF` and every file of the mounted image, in
/// `NETGD.BIT`'s per-sector CRC table (dead once the PS load is done; a
/// recovery reset boots and loads again). Ok: (fixed, runs).
#[cfg(feature = "resident")]
pub fn sdw_prot() -> Result<(psload::sdw::Fixed, usize), psload::sdw::Why> {
    use psload::sdw::{Fixed, Prot, Why};
    let g = card().geom.ok_or(Why::NoCard)?;
    if !SD_ON.load(Relaxed) || sdw_cap() == 0 {
        return Err(Why::NoCard);
    }
    // the FAT block buffer: the gather's scratch (idle between commands)
    let (b, _) = scr().split_at_mut(512);
    let buf: &mut [u8; 512] = b.try_into().unwrap();
    let vol = vol_now(&g, buf).ok_or(Why::ProtIo)?;
    // `buf` holds the volume boot sector now
    let bk = u16::from_le_bytes([buf[0x32], buf[0x33]]);
    let tot = u32::from_le_bytes([buf[0x20], buf[0x21], buf[0x22], buf[0x23]]);
    let f = Fixed {
        cap: sdw_cap(),
        part_lba: vol.part_lba,
        bk_boot: if bk == 0xFFFF { 0 } else { bk },
        vol_end: (vol.part_lba as u64 + tot as u64).min(sdw_cap() as u64) as u32,
    };
    let k = card();
    let mut p = Prot::new(&mut k.sec[..]);
    for x in k.ext.iter() {
        p.add(x.lba, x.blocks)?;
    }
    let mut cached = 0u32;
    let mut fb = [0u8; 512];
    let mut next = |c: u32| -> Option<u32> {
        super::beat();
        fat::fat_next(&g, c, &mut cached, &mut fb).ok().flatten()
    };
    if let Ok(name) = ShortFileName::create_from_str("NETGD.OGF") {
        if let Some(e) = fat::find_in_dir(&g, g.root_cluster, &name, buf).filter(|e| !e.is_dir) {
            p.add_chain(&vol, e.first_cluster, e.size, &mut next)?;
        }
    }
    let files = unsafe { &*core::ptr::addr_of!(FILES) };
    let mut last = 0u32;
    for &(cl, size, _) in files.iter() {
        // a CDI's tracks share one file
        if cl < 2 || cl == last {
            continue;
        }
        last = cl;
        p.add_chain(&vol, cl, size, &mut next)?;
    }
    Ok((f, p.len()))
}
/// The protected runs `sdw_prot` left (`n` of them).
#[cfg(feature = "resident")]
pub fn sdw_runs(n: usize) -> psload::sdw::Prot<'static> {
    psload::sdw::Prot::with(&mut card().sec[..], n)
}

/// The session's sector buffer: the window (20 sectors, word-aligned); the
/// caller forgets the window after ([`win_reset`]).
#[cfg(feature = "resident")]
pub fn sdw_buf() -> &'static mut [u16] {
    win_reset();
    &mut win()[..]
}
#[cfg(feature = "resident")]
pub fn sdw_buf_bytes() -> &'static mut [u8] {
    win_reset();
    win_bytes()
}

/// `dst.len() / 512` sectors from `lba`: CMD18 (DMAC channel 1) for more
/// than one, CMD17 for one; a failed CMD18 is read again sector by sector.
#[cfg(feature = "resident")]
pub fn sdw_read(lba: u32, dst: &mut [u8]) -> bool {
    if !SD_ON.load(Relaxed) || dst.len() % 512 != 0 {
        return false;
    }
    if dst.len() > 512 && unsafe { hsmci::read_blocks_dma_raw(lba, dst) }.is_ok() {
        return true;
    }
    for (i, c) in dst.chunks_exact_mut(512).enumerate() {
        let c: &mut [u8; 512] = c.try_into().unwrap();
        if !read_block(lba + i as u32, c) {
            return false;
        }
    }
    true
}

/// CMD25 of `n` sectors from `lba` (`hsmci::MultiWrite`: CMD12 and the
/// card's busy at `end`; dropped unfinished, it resets the HSMCI and sends
/// CMD12 itself, so every exit closes the card's receive state).
#[cfg(feature = "resident")]
pub fn sdw_begin(lba: u32, n: u32) -> Option<hsmci::MultiWrite> {
    if !SD_ON.load(Relaxed) {
        return None;
    }
    unsafe { hsmci::write_multi_begin(lba, n) }.ok()
}
#[cfg(feature = "resident")]
pub fn sdw_feed(w: &mut hsmci::MultiWrite, d: &[u8]) -> bool {
    let d: &[u8; 512] = match d.try_into() {
        Ok(d) => d,
        Err(_) => return false,
    };
    unsafe { w.feed(d) }.is_ok()
}
#[cfg(feature = "resident")]
pub fn sdw_end(w: hsmci::MultiWrite) -> bool {
    unsafe { w.end() }.is_ok()
}

/// After a session (DISARM, a timeout, a Dreamcast reset): forget every
/// cached map and window, so the next read goes to the card (the session
/// never writes the mounted image, but the FAT and the folders changed).
#[cfg(feature = "resident")]
pub fn sdw_after() {
    win_reset();
    audio_forget();
    EXT_CL.store(u32::MAX, Relaxed);
}

/// PA1 (card detect) low: a card is in.
#[cfg(feature = "resident")]
pub fn card_in() -> bool {
    pio(0).pdsr.read().bits() & (1 << 1) == 0
}

/// The boot's disc: the GDI / CDI of folder `dir` (a clean disc first, so a
/// second try after a failed one starts from nothing). Err: `gdi`'s escape.
pub fn mount_dir(dir: u16) -> Result<(), u8> {
    let Some(g) = card().geom else { return Err(t::ESC_SD) };
    unsafe {
        HD = h::HDISC0;
        FILES = [(0, 0, 0); h::NTRK_H];
    }
    gdi(&g, dir)?;
    CUR_DIR.store(dir, Relaxed);
    Ok(())
}

// ---- b7v4: GDEMU.INI ----------------------------------------------------------------------------

/// GDEMU.INI in the root, read once at boot (read only, at most
/// `b7ini::READ_MAX` bytes through `b7ini::LINE_MAX` of line buffer;
/// `gamecfg::ini` never fails on any content). None: no such file (or the
/// card is not mounted).
pub struct IniRead {
    pub ini: gamecfg::ini::Ini,
    pub diag: gamecfg::ini::Diag,
    pub size: u32,
    /// The file is longer than `READ_MAX` (the rest ignored).
    pub cut: bool,
    /// A card / FAT read failed part-way (what was read is kept).
    pub rd_err: bool,
}
pub fn read_ini() -> Option<IniRead> {
    use psload::b7ini::{LINE_MAX, READ_MAX};
    let g = card().geom?;
    let mut blk = [0u8; 512];
    let name = ShortFileName::create_from_str("GDEMU.INI").ok()?;
    let e = fat::find_in_dir(&g, g.root_cluster, &name, &mut blk).filter(|e| !e.is_dir)?;
    let lim = e.size.min(READ_MAX);
    let cut = e.size > lim;
    let mut fbuf = [0u8; 512];
    let mut cached = 0u32;
    let mut cl = e.first_cluster;
    let mut bi = 0u32; // block within the cluster
    let mut have = 0usize; // valid bytes in blk
    let mut at = 0usize; // next byte of blk
    let mut done = 0u32; // bytes handed over
    let mut rd_err = false;
    let mut line = [0u8; LINE_MAX];
    let (ini, diag) = gamecfg::ini::Ini::parse_reader_diag(
        &mut line,
        |out| {
            if done >= lim || rd_err {
                return 0;
            }
            if at >= have {
                if bi == g.blocks_per_cluster {
                    match fat::fat_next(&g, cl, &mut cached, &mut fbuf) {
                        Ok(Some(n)) => {
                            cl = n;
                            bi = 0;
                        }
                        _ => {
                            rd_err = true;
                            return 0;
                        }
                    }
                }
                match g.cluster_lba(cl) {
                    Some(base) if read_block(base + bi, &mut blk) => {}
                    _ => {
                        rd_err = true;
                        return 0;
                    }
                }
                bi += 1;
                at = 0;
                have = (lim - done).min(512) as usize;
            }
            let n = out.len().min(have - at);
            out[..n].copy_from_slice(&blk[at..at + n]);
            at += n;
            done += n as u32;
            n
        },
        !cut,
    );
    Some(IniRead { ini, diag, size: e.size, cut, rd_err })
}

// ---- B5: the GDEMU-compatible menu's disc switch ---------------------------------------------

/// The folder served now (set by `mount` / `remount`).
static CUR_DIR: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);
pub fn cur_dir() -> u16 {
    CUR_DIR.load(Relaxed)
}

/// The folder number a root directory entry stands for: a directory whose
/// 8.3 name is 2..4 digits with no extension (`discimg::slot::number_of`:
/// `01`..`9999`, leading zeros allowed, B7 §2.5), and its first cluster.
fn folder_no(e: &[u8]) -> Option<(u16, u32)> {
    if e[11] & 0x10 == 0 || e[8..11] != *b"   " {
        return None;
    }
    let len = e[..8].iter().position(|&c| c == b' ').unwrap_or(8);
    let n = discimg::slot::number_of(&e[..len])?;
    let cl = (u16::from_le_bytes([e[0x14], e[0x15]]) as u32) << 16 | u16::from_le_bytes([e[0x1A], e[0x1B]]) as u32;
    Some((n, cl))
}

/// B7 §2.5: one walk of the root offering every numbered folder to `b`
/// (`run6h::gd_target`'s scan). Nothing offered when the card cannot be
/// read.
pub fn scan_folders(b: &mut h::GdNear) {
    let Some(g) = card().geom else { return };
    walk_dir(&g, g.root_cluster, |e| {
        if let Some((n, cl)) = folder_no(e) {
            b.offer(n, cl);
        }
        true
    });
}

/// The numbered folder `dir` of the root (the first in directory order
/// when two names stand for it, e.g. `01` and `001`).
fn find_folder(g: &fat::Geometry, dir: u16) -> Option<u32> {
    let mut cl = None;
    walk_dir(g, g.root_cluster, |e| match folder_no(e) {
        Some((n, c)) if n == dir => {
            cl = Some(c);
            false
        }
        _ => true,
    });
    cl
}

/// The folder whose first cluster is `cl` holds a `.GDI`, a `.CDI` or a
/// `.CUE` (what `gdi` would serve; not parsed here). False when the card
/// cannot be read.
pub fn folder_has_image(cl: u32) -> bool {
    let Some(g) = card().geom else { return false };
    let mut found = false;
    walk_dir(&g, cl, |e| {
        if e[11] & 0x10 == 0 && [b"GDI", b"CDI", b"CUE"][..2 + super::CUE as usize].iter().any(|x| e[8..11].eq_ignore_ascii_case(*x)) {
            found = true;
            return false;
        }
        true
    });
    found
}

/// Serve folder `dir` instead (between commands, not in a data phase): the
/// window and the mapped extents forgotten, the disc parsed again (`gdi`,
/// read only). Err: `gdi`'s escape code; the disc is then whatever `gdi`
/// left (the caller mounts the previous folder again).
pub fn remount(dir: u16) -> Result<(), u8> {
    let Some(g) = card().geom else { return Err(t::ESC_SD) };
    win_reset();
    audio_forget();
    EXT_CL.store(u32::MAX, Relaxed);
    unsafe {
        HD = h::HDISC0;
        FILES = [(0, 0, 0); h::NTRK_H];
    }
    let r = gdi(&g, dir);
    if r.is_ok() {
        CUR_DIR.store(dir, Relaxed);
        EMPTY.store(false, Relaxed);
    }
    r
}

/// NETGD.BIT: found in the root, mapped whole, length / cksum / CRC-32 of
/// `psload::b4::IMAGE` (v55q since b6v4, v55r since b6v7), a CRC per sector kept.
fn bit(g: &fat::Geometry) -> Result<(), u8> {
    let k = card();
    let mut buf = [0u8; 512];
    let name = ShortFileName::create_from_str("NETGD.BIT").unwrap();
    let Some(e) = fat::find_in_dir(g, g.root_cluster, &name, &mut buf).filter(|e| !e.is_dir) else {
        info!("PF b4 bit found=false");
        return Err(t::ESC_BIT);
    };
    k.ext.clear();
    let mapped = fat::map_extents(g, &e, &mut k.ext).is_ok();
    let mut ck = psload::guarded::Cksum::new();
    let mut crc = b1t::CRC_INIT;
    let mut ok = mapped && e.size as usize == t::IMAGE.len;
    if ok {
        for s in 0..t::SECTORS {
            match fat::locate(&k.ext, s as u32 * 512) {
                Some((lba, _, _)) if read_block(lba, &mut buf) => {}
                _ => {
                    ok = false;
                    break;
                }
            }
            let len = (t::IMAGE.len - s * 512).min(512);
            for &b in &buf[..len] {
                ck.update(b);
            }
            crc = b1t::crc32_update(crc, &buf[..len]);
            k.sec[s] = b1t::crc32(&buf[..len]);
        }
    }
    let (ckv, crcv) = (ck.finish(), b1t::crc32_finish(crc));
    let ok = ok && ckv == t::IMAGE.cksum && crcv == t::IMAGE_CRC32;
    info!(
        "PF b4 bit found=true size={=u32} ext={=u8} mapped={=bool} ck={=u32} crc=0x{=u32:08x} ok={=bool}",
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
        Err(t::ESC_BIT)
    }
}

/// Every 32-byte entry of the directory at `cluster` until `f` says stop.
// b7v13 (B7 §2.8): its two blocks in the scratch (`scr`, free outside a
// window read: the walks run at mount / remount / a switch's scan, between
// commands, and `f` reads nothing). On the stack they sat in `gdi`'s frame
// under the track lookups of the parse, the deepest chain (a `52 82` or
// button remount while serving).
fn walk_dir(g: &fat::Geometry, cluster: u32, mut f: impl FnMut(&[u8]) -> bool) -> bool {
    let (b0, b1) = scr().split_at_mut(512);
    let buf: &mut [u8; 512] = b0.try_into().unwrap();
    let fbuf: &mut [u8; 512] = (&mut b1[..512]).try_into().unwrap();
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
            if !read_block(base + b, buf) {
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
        match fat::fat_next(g, cl, &mut cached, fbuf) {
            Ok(Some(n)) => cl = n,
            _ => return true,
        }
    }
}

struct Sink {
    g: fat::Geometry,
    dcl: u32,
    r: u8,
    n: u8,
    /// A cue: the file of the last `FILE` line (its tracks are ranges of
    /// it). `None` for a GDI (each track names its file).
    cue: Option<fat::Entry>,
}
impl Sink {
    /// The file `name` of the folder (8.3 first, then by its long name).
    fn find(&self, name: &str) -> Option<fat::Entry> {
        // b7v13: the scratch's first block (`walk_dir`'s note), not 512 B
        // more of `gdi`'s frame.
        let buf: &mut [u8; 512] = (&mut scr()[..512]).try_into().unwrap();
        let short = if name.is_ascii() { ShortFileName::create_from_str(name).ok() } else { None };
        short
            .and_then(|s| fat::find_in_dir(&self.g, self.dcl, &s, buf))
            .or_else(|| fat::lookup(&self.g, self.dcl, &fat::Key::Long(name), buf))
            .filter(|e| !e.is_dir)
    }
}
/// R222: a Redump cue/bin set. The parser sizes each `FILE` here and pushes
/// its tracks complete (LBA, count, the byte offset of `INDEX 01`).
impl discimg::cue::CueSink for Sink {
    fn file(&mut self, name: &str) -> Option<u32> {
        let e = self.find(name);
        if e.is_none() {
            info!("PF b4 trk found=false file={=str}", name);
            self.r = h::GDI_MISSING;
        }
        self.cue = e;
        e.map(|e| e.size)
    }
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
        let name = d.filename.as_str();
        let e = if self.cue.is_some() { self.cue } else { self.find(name) };
        let ss = d.sector_size as u32;
        let size = e.map_or(0, |e| e.size);
        // A GDI track is its whole file; a cue's comes with its count.
        let count = if d.sector_count != 0 {
            d.sector_count
        } else if ss != 0 {
            size / ss
        } else {
            0
        };
        let tk = h::HTrk { no: d.number, ctrl: d.ctrl, ss: d.sector_size, lba: d.start_lba, count, ..h::HTRK0 };
        info!(
            "PF b4 trk n={=u8} lba={=u32} ctrl={=u8} ss={=u16} found={=bool} size={=u32} count={=u32} off={=u32} file={=str}",
            tk.no,
            tk.lba,
            tk.ctrl,
            tk.ss,
            e.is_some(),
            size,
            tk.count,
            d.file_offset,
            name
        );
        let Some(e) = e else {
            self.r = h::GDI_MISSING;
            return Ok(());
        };
        let hd = unsafe { &mut *core::ptr::addr_of_mut!(HD) };
        let i = hd.nt as usize;
        match hd.push(tk) {
            Ok(()) => unsafe { (*core::ptr::addr_of_mut!(FILES))[i] = (e.first_cluster, e.size, d.file_offset) },
            Err(r) => self.r = r,
        }
        Ok(())
    }
}

/// The GDI of folder `dir`: the first `.GDI` there, parsed; every track
/// file found and sized. No `.GDI`: the first `.CDI` (`cdi`); neither: the
/// first `.CUE` (R222: a Redump GD-ROM cue/bin set, `discimg::cue`, served
/// as the GDI its conversion would give: each track a range of its file).
fn gdi(g: &fat::Geometry, dir: u16) -> Result<(), u8> {
    let Some(dcl) = find_folder(g, dir) else {
        LAST_R.store(1, Relaxed);
        info!("PF b4 gdi r=1 dir={=u16} (no folder)", dir);
        return Err(t::ESC_DIR);
    };
    let mut ge: Option<fat::Entry> = None;
    let mut ce: Option<fat::Entry> = None;
    let mut ue: Option<fat::Entry> = None;
    walk_dir(g, dcl, |e| {
        let ent = || {
            let rd16 = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]) as u32;
            let mut short = [0u8; 11];
            short.copy_from_slice(&e[..11]);
            fat::Entry {
                first_cluster: rd16(0x14) << 16 | rd16(0x1A),
                size: u32::from_le_bytes([e[0x1C], e[0x1D], e[0x1E], e[0x1F]]),
                is_dir: false,
                short,
            }
        };
        if e[11] & 0x10 != 0 {
            return true;
        }
        // The first of each kind; a `.GDI` ends the walk (it wins).
        let x = &e[8..11];
        let slot = if x.eq_ignore_ascii_case(b"GDI") {
            &mut ge
        } else if x.eq_ignore_ascii_case(b"CDI") {
            &mut ce
        } else if super::CUE && x.eq_ignore_ascii_case(b"CUE") {
            &mut ue
        } else {
            return true;
        };
        if slot.is_none() {
            *slot = Some(ent());
        }
        ge.is_none()
    });
    let cue = ge.is_none();
    let Some(ge) = ge.or(if ce.is_none() { ue } else { None }) else {
        let Some(ce) = ce else {
            LAST_R.store(2, Relaxed);
            info!("PF b4 gdi r=2 dir={=u16} (no .GDI, no .CDI, no .CUE)", dir);
            return Err(t::ESC_GDI);
        };
        return cdi(g, dir, &ce);
    };
    // The text into the window (free: nothing is served yet).
    let text = win_bytes();
    let len = ge.size as usize;
    let mut ext: Vec<Extent, 16> = Vec::new();
    let mut ok = len <= text.len() && fat::map_extents(g, &ge, &mut ext).is_ok();
    let mut off = 0;
    // b7v13: the scratch's first block (`walk_dir`'s note); done with it
    // before the parse's lookups take it.
    let buf: &mut [u8; 512] = (&mut scr()[..512]).try_into().unwrap();
    while ok && off < len {
        match fat::locate(&ext, off as u32) {
            Some((lba, _, _)) if read_block(lba, buf) => {
                let m = (len - off).min(512);
                text[off..off + m].copy_from_slice(&buf[..m]);
                off += m;
            }
            _ => ok = false,
        }
    }
    let mut sink = Sink { g: *g, dcl, r: h::GDI_OK, n: 0, cue: None };
    // A cue without a high-density area is a CD's: not served (r=3).
    let parsed = ok
        && if cue {
            matches!(discimg::cue::parse(&text[..len], &mut sink), Ok(i) if i.hd)
        } else {
            discimg::gdi::parse(&text[..len], &mut sink).is_ok()
        };
    // (a cue's missing file stops its parse: that is 16, not 3)
    let r = if !parsed && !(cue && sink.r != h::GDI_OK) {
        3
    } else if sink.r != h::GDI_OK {
        10 + sink.r
    } else if disc().check() != h::GDI_OK {
        10 + h::GDI_EMPTY
    } else {
        0
    };
    LAST_R.store(r, Relaxed);
    let hd = disc();
    info!(
        "PF b4 gdi r={=u8} dir={=u16} size={=u32} ntrk={=u8} nt={=u8} boot={=u32} lead={=u32}",
        r,
        dir,
        ge.size,
        sink.n,
        hd.nt,
        hd.boot_lba(),
        hd.leadout_lba()
    );
    super::prev::set(t::P_DISC, t::p_disc(dir, false, hd.nt));
    if r != 0 {
        return Err(if sink.r == h::GDI_MISSING { t::ESC_TRK } else { t::ESC_GDI });
    }
    Ok(())
}

// ---- a CDI (MIL-CD / CD-ROM) -----------------------------------------------------------------------

/// The CDI's tracks into the disc, each a range of the one file.
struct CdiSink {
    cl: u32,
    size: u32,
    r: u8,
    n: u8,
}
impl discimg::TrackSink for CdiSink {
    type Error = ();
    fn cdi_header(&mut self, desc_len: u32, sessions: u8) {
        info!("PF b4 cdi desc={=u32} ses={=u8}", desc_len, sessions);
        // The boot track is known at the end (`parse_info`'s result).
        unsafe { HD = h::hdisc_cdi(sessions, 0) };
    }
    fn clear(&mut self) {
        self.n = 0;
    }
    fn push(&mut self, d: &discimg::TrackDesc) -> Result<(), ()> {
        self.n = self.n.saturating_add(1);
        let tk = h::HTrk::cd(d.number, d.ctrl, d.sector_size, d.start_lba, d.sector_count, d.mode, d.session);
        let end = d.file_offset as u64 + d.sector_count as u64 * d.sector_size as u64;
        let fits = end <= self.size as u64;
        info!(
            "PF b4 trk n={=u8} lba={=u32} ctrl={=u8} ss={=u16} found=true size={=u32} count={=u32} mode={=u8} ses={=u8} off={=u32} fits={=bool}",
            tk.no,
            tk.lba,
            tk.ctrl,
            tk.ss,
            self.size,
            tk.count,
            d.mode,
            d.session,
            d.file_offset,
            fits
        );
        if self.r != h::GDI_OK {
            return Ok(());
        }
        if !fits {
            self.r = h::GDI_RANGE;
            return Ok(());
        }
        let hd = unsafe { &mut *core::ptr::addr_of_mut!(HD) };
        let i = hd.nt as usize;
        match hd.push(tk) {
            Ok(()) => unsafe { (*core::ptr::addr_of_mut!(FILES))[i] = (self.cl, self.size, d.file_offset) },
            Err(r) => self.r = r,
        }
        Ok(())
    }
}

/// The CDI `ce` of folder `dir`: mapped, its descriptor parsed, the disc
/// checked (the boot track is data). Logged as `PF b4 gdi .. cdi=true` (the
/// line psmodel reads) after the `PF b4 cdi` / `trk` lines.
fn cdi(g: &fat::Geometry, dir: u16, ce: &fat::Entry) -> Result<(), u8> {
    let ext = tmap();
    EXT_CL.store(u32::MAX, Relaxed);
    let mapped = map_build(ext, g, ce.first_cluster, ce.size);
    if mapped {
        EXT_CL.store(ce.first_cluster, Relaxed);
    }
    let mut buf = [0u8; 512];
    let size = ce.size;
    let read_at = |off: u32, out: &mut [u8]| -> Result<(), ()> {
        if !mapped || off as u64 + out.len() as u64 > size as u64 {
            return Err(());
        }
        let mut o = 0usize;
        while o < out.len() {
            let at = off + o as u32;
            let (lba, _, _) = map_at(ext, at & !511).ok_or(())?;
            if !read_block(lba, &mut buf) {
                return Err(());
            }
            let a = (at % 512) as usize;
            let m = (512 - a).min(out.len() - o);
            out[o..o + m].copy_from_slice(&buf[a..a + m]);
            o += m;
        }
        Ok(())
    };
    let mut sink = CdiSink { cl: ce.first_cluster, size, r: h::GDI_OK, n: 0 };
    let res = discimg::cdi::parse_info(size, read_at, &mut sink);
    let (parsed, ses, boot_no) = match res {
        Ok(i) => (true, i.sessions, i.boot_track),
        Err(_) => (false, 0, 0),
    };
    if parsed {
        unsafe { (*core::ptr::addr_of_mut!(HD)).boot_no = boot_no };
    }
    let hd = disc();
    let r = if !mapped {
        4
    } else if !parsed || !hd.cdi {
        3
    } else if sink.r != h::GDI_OK {
        10 + sink.r
    } else if hd.check() != h::GDI_OK {
        10 + h::GDI_EMPTY
    } else {
        0
    };
    LAST_R.store(r, Relaxed);
    info!(
        "PF b4 gdi r={=u8} dir={=u16} cdi=true size={=u32} ext={=u32} ntrk={=u8} nt={=u8} ses={=u8} boot_trk={=u8} boot={=u32} lead={=u32} fmt=0x{=u8:02x}",
        r,
        dir,
        size,
        ext.runs(),
        sink.n,
        hd.nt,
        ses,
        boot_no,
        hd.boot_lba(),
        hd.leadout_lba(),
        hd.fmt()
    );
    super::prev::set(t::P_DISC, t::p_disc(dir, true, hd.nt));
    if r != 0 {
        if !parsed {
            // A bad descriptor must not leave a half-built disc behind.
            unsafe { HD = h::HDISC0 };
        }
        return Err(t::ESC_GDI);
    }
    Ok(())
}

// ---- NETGD.BIT as the PS source ------------------------------------------------------------------

/// The v55p image from the card, sector by sector; a sector is used only
/// if its CRC is the mount's (else the source fails: `Decode`, no byte of
/// it goes out). B1's / B3's source.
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
        let len = (t::IMAGE.len - s * 512).min(512);
        ok && s < t::SECTORS && b1t::crc32(&self.buf[..len]) == k.sec[s]
    }
}
impl Iterator for BitSource {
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
impl PsSource for BitSource {
    fn failed(&self) -> bool {
        self.failed
    }
    fn produced(&self) -> u32 {
        self.off
    }
}

// ---- the sector window ----------------------------------------------------------------------------

/// [`h::WIN_SECTORS`] sectors from `WIN_FAD`, halfwords (SRAM1).
const WIN_WORDS: usize = (h::WIN_SECTORS * h::SECTOR_WORDS) as usize;
/// B7: word-aligned (CMD18 reads go straight into it by DMAC word moves).
#[repr(C, align(4))]
struct Win([u16; WIN_WORDS]);
#[link_section = ".sram1"]
static mut WIN: Win = Win([0; WIN_WORDS]);
static WIN_FAD: AtomicU32 = AtomicU32::new(0);
static WIN_N: AtomicU32 = AtomicU32::new(0);
/// The first cluster of the file whose extents are mapped (`u32::MAX`:
/// none; a CDI's tracks share one).
static EXT_CL: AtomicU32 = AtomicU32::new(u32::MAX);

/// B7 §2.5: a file's map, whatever its fragmentation
/// (`fatmap::extent::ChainMap`): up to `MAP_RUNS` runs held whole (the B4
/// map, no FAT read after the build), a longer file through a window of
/// `MAP_RUNS` runs refilled from one of `MAP_MARKS` marks (at most a mark
/// spacing of FAT walk a refill: for a 1 GB track at 32 KB clusters, 512
/// clusters = 4 FAT sectors). 552 bytes each.
const MAP_RUNS: usize = 32;
const MAP_MARKS: usize = 64;
type Map = ChainMap<MAP_RUNS, MAP_MARKS>;
/// The data reads' map (SRAM1, NOLOAD: used only after `map_build` succeeded
/// for `EXT_CL`).
#[link_section = ".sram1"]
static mut TMAP: Map = Map::new();
fn tmap() -> &'static mut Map {
    unsafe { &mut *core::ptr::addr_of_mut!(TMAP) }
}
/// B7 §2.5: maps built, of them too fragmented to be held whole, and window
/// refills (`PF b4 map`).
pub static MAP_BUILDS: AtomicU32 = AtomicU32::new(0);
pub static MAP_FRAG: AtomicU32 = AtomicU32::new(0);
pub static MAP_MISS: AtomicU32 = AtomicU32::new(0);
/// R213 review: refills that found no block (a FAT read failed, or past the
/// file), and the us all refills took (`read_sectors` takes them out of a
/// gather's time before the b7v1 guard; `PF b4 map`).
pub static MAP_MISS_FAIL: AtomicU32 = AtomicU32::new(0);
pub static MAP_MISS_US: AtomicU32 = AtomicU32::new(0);

/// `m` built for the file at `cl` of `size` bytes (one walk of its chain).
/// The FAT block buffer is this frame's (a build is rare). False: nothing
/// mapped (an empty file, a damaged chain, a failed read).
#[inline(never)]
fn map_build(m: &mut Map, g: &fat::Geometry, cl: u32, size: u32) -> bool {
    let mut buf = [0u8; 512];
    let mut cached = 0u32;
    // A long (or scrambled) chain is many FAT reads: the heartbeat beats
    // through the walk (R213 review: HB_MS).
    let ok = m.build(&g.cluster_geom(), cl, size, &mut |c| {
        super::beat();
        fat::fat_next(g, c, &mut cached, &mut buf)
    });
    MAP_BUILDS.fetch_add(1, Relaxed);
    if ok && !m.is_whole() {
        MAP_FRAG.fetch_add(1, Relaxed);
        info!(
            "PF b4 map cl={=u32} size={=u32} runs={=u32} stride={=u32} (fragmented: windowed)",
            cl,
            size,
            m.runs(),
            m.stride()
        );
    } else if !ok {
        info!("PF b4 map cl={=u32} size={=u32} failed", cl, size);
    }
    ok
}

/// `(card block, offset in it, contiguous blocks)` of byte `off` of `m`'s
/// file: the window (no FAT, the B4 path), else a refill ([`map_miss`]).
#[inline(always)]
fn map_at(m: &mut Map, off: u32) -> Option<(u32, u32, u32)> {
    match m.hit(off) {
        Some(h) => Some(h),
        None => map_miss(m, off),
    }
}
#[inline(never)]
fn map_miss(m: &mut Map, off: u32) -> Option<(u32, u32, u32)> {
    let g = card().geom?;
    MAP_MISS.fetch_add(1, Relaxed);
    let c0 = super::dwt::now();
    let mut buf = [0u8; 512];
    let mut cached = 0u32;
    let r = m.locate(off, &mut |c| {
        super::beat();
        fat::fat_next(&g, c, &mut cached, &mut buf)
    });
    MAP_MISS_US.fetch_add(us_of(super::dwt::now().wrapping_sub(c0)), Relaxed);
    if r.is_none() && MAP_MISS_FAIL.fetch_add(1, Relaxed) == 0 {
        error!("PF b4 map miss failed cl={=u32} off={=u32} runs={=u32}", m.first_cluster(), off, m.runs());
    }
    r
}
/// SD read time (cycles) since the last `take_sd_us`.
static SD_CYC: AtomicU32 = AtomicU32::new(0);
/// B7: the scratch of a gather (`psload::b7::SCRATCH_BLOCKS` blocks, the
/// first one also the CMD17 path's block buffer), word-aligned for the DMAC.
#[repr(C, align(4))]
struct Scr([u8; SCR_BYTES]);
const SCR_BYTES: usize = (b7::SCRATCH_BLOCKS * 512) as usize;
#[link_section = ".sram1"]
static mut SCR: Scr = Scr([0; SCR_BYTES]);
fn scr() -> &'static mut [u8; SCR_BYTES] {
    unsafe { &mut (*core::ptr::addr_of_mut!(SCR)).0 }
}

fn win() -> &'static mut [u16; WIN_WORDS] {
    unsafe { &mut (*core::ptr::addr_of_mut!(WIN)).0 }
}
fn win_bytes() -> &'static mut [u8] {
    let w = win();
    unsafe { core::slice::from_raw_parts_mut(w.as_mut_ptr() as *mut u8, WIN_WORDS * 2) }
}
/// The window's words (sector `i` of the window at `i * 1024`).
pub fn words() -> &'static [u16] {
    &win()[..]
}
/// Forget the window (a new read: the card is the truth).
pub fn win_reset() {
    WIN_N.store(0, Relaxed);
}

/// us of SD reads since the last call.
pub fn take_sd_us() -> u32 {
    SD_CYC.swap(0, Relaxed) / (MCK_HZ / 1_000_000)
}

/// Track `ti`'s file mapped into `TMAP` (once per file; a CDI's tracks
/// share one): the map and the track's byte offset in the file.
fn map_track(ti: usize) -> Option<(&'static mut Map, u32)> {
    let g = card().geom?;
    let ext = tmap();
    let (cl, size, base) = unsafe { (*core::ptr::addr_of!(FILES))[ti] };
    if EXT_CL.load(Relaxed) != cl {
        EXT_CL.store(u32::MAX, Relaxed);
        if !map_build(ext, &g, cl, size) {
            return None;
        }
        EXT_CL.store(cl, Relaxed);
    }
    Some((ext, base))
}

/// b7v5 / b7v6: `NETGD_B7_SD_HZ` at build time: the 4-bit bus clock after init.
/// Unset / `24`: 24 MHz (default-speed mode's limit is 25 MHz, no CMD6). b7v6
/// default: HW-verified on the 6.0 board 2026-12-03 (LOG R210: GDmenu, Crazy
/// Taxi, 9,831 sectors, fallback=0, trips=0). `12`: B1's 12 MHz (b7v5 and
/// before). The gather guard and the CMD17 fallback stay as they are.
pub const SD_HZ: u32 = match option_env!("NETGD_B7_SD_HZ") {
    None => 24_000_000,
    Some(v) => match v.as_bytes() {
        b"12" => b1t::SD_HZ,
        b"" | b"24" => 24_000_000,
        _ => panic!("NETGD_B7_SD_HZ: 12 or 24"),
    },
};

/// B7 / b7v1: `NETGD_B7_SD` at build time. Unset / `auto`: multi-block
/// reads ([`read_sectors`], raw sectors batched in the window), timed, and
/// CMD17 from the first slow or failed gather on (`b7::gather_slow`; HW b7-1:
/// ~120 ms a per-sector CMD18 on MvC2's HD track). `18`: the same without
/// the guard (to measure CMD18 alone). `17`: CMD17 only (B4..B6's path).
const SD_MODE: u8 = match option_env!("NETGD_B7_SD") {
    None => 0,
    Some(v) => match v.as_bytes() {
        b"" | b"auto" => 0,
        b"18" => 18,
        b"17" => 17,
        _ => panic!("NETGD_B7_SD: auto, 17 or 18"),
    },
};
/// Gathers are off (the guard tripped, a gather failed and CMD18 is not
/// back yet, or `NETGD_B7_SD=17`). The fast path's one test; [`G18`] says
/// when it turns on again (R239).
static SD18_OFF: AtomicBool = AtomicBool::new(SD_MODE == 17);
/// R239: `NETGD_B7_SD18_REC` at build time. Unset / `1`: a failed gather
/// turns CMD18 off for a while (`psload::b7rob::Sd18`: back after 128 /
/// 512 / 2,048 clean CMD17 sectors, off for good at the 4th strike). `0`:
/// off until power-off at the first failure (b7v1 .. R238; for an A/B).
const SD18_REC: bool = match option_env!("NETGD_B7_SD18_REC") {
    None => true,
    Some(v) => match v.as_bytes() {
        b"" | b"1" => true,
        b"0" => false,
        _ => panic!("NETGD_B7_SD18_REC: 0 or 1"),
    },
};
/// R239: the gate behind [`SD18_OFF`] (main context only, as `REC`).
static mut G18: rob::Sd18 = rob::Sd18::new(SD_MODE == 17);
pub fn sd18_stats() -> rob::Sd18 {
    unsafe { *core::ptr::addr_of!(G18) }
}
/// R239: a gather failed (`slow`: or the guard tripped): CMD18 off, for a
/// while or for good ([`SD18_REC`], the strikes). Auto mode only.
#[inline(never)]
fn sd18_trip(slow: bool) {
    let g = unsafe { &mut *core::ptr::addr_of_mut!(G18) };
    g.trip(SD_G_N.load(Relaxed), slow || !SD18_REC);
    SD18_OFF.store(true, Relaxed);
    SD_TRIP.fetch_add(1, Relaxed);
    error!("PF b4 sdm off strikes={=u8} wait={=u32} back={=u32}", g.strikes, g.left, g.n_back);
}
/// R239 (injection builds): an injected load failure.
#[inline(never)]
fn sd18_inj() {
    if SD18_OFF.load(Relaxed) {
        sd18_cmd17(false);
    } else {
        sd18_trip(false);
    }
}
/// R239: a CMD17 sector of the window while CMD18 is off: counts towards
/// CMD18 coming back (a failure starts the count again). Auto mode only.
#[inline(never)]
fn sd18_cmd17(ok: bool) {
    let g = unsafe { &mut *core::ptr::addr_of_mut!(G18) };
    if g.cmd17(ok, SD_G_N.load(Relaxed)) {
        SD18_OFF.store(false, Relaxed);
        info!("PF b4 sdm back n={=u32} strikes={=u8}", g.n_back, g.strikes);
    }
}
/// B7: gathers that failed and were read again by CMD17 ([`read_sectors`]),
/// card reads the gathers took, sectors they loaded (`PF b4 sum`).
pub static SD_FALLBACK: AtomicU32 = AtomicU32::new(0);
pub static SD_NRD: AtomicU32 = AtomicU32::new(0);
pub static SD_NSEC: AtomicU32 = AtomicU32::new(0);
/// b7v1 timing (`PF b4 sdt`): gathers, their us (sum, worst, and the worst
/// one's sectors), guard trips; the CMD18 phases' worst us
/// (`hsmci::RB_PHASE`: NOTBUSY before, data, XFRDONE, CMD12); CMD17
/// sectors and their us (sum, worst).
pub static SD_G_N: AtomicU32 = AtomicU32::new(0);
pub static SD_G_US: AtomicU32 = AtomicU32::new(0);
pub static SD_G_MAX: AtomicU32 = AtomicU32::new(0);
pub static SD_G_MAX_K: AtomicU32 = AtomicU32::new(0);
pub static SD_TRIP: AtomicU32 = AtomicU32::new(0);
pub static SD_PH_MAX: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// R223 (diag builds): CMD18s, their blocks, the four phases' us sums.
pub static SD_PH_N: AtomicU32 = AtomicU32::new(0);
pub static SD_PH_BLK: AtomicU32 = AtomicU32::new(0);
pub static SD_PH_SUM: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
pub static SD17_N: AtomicU32 = AtomicU32::new(0);
pub static SD17_US: AtomicU32 = AtomicU32::new(0);
pub static SD17_MAX: AtomicU32 = AtomicU32::new(0);
const CYC_US: u32 = MCK_HZ / 1_000_000;
fn us_of(cyc: u32) -> u32 {
    cyc / CYC_US
}

/// `psload::b7::Card` over the mapped track file: CMD17 for one block, CMD18
/// (`hsmci::read_blocks_dma_raw`, DMAC channel 1; the SMC pushes use
/// channel 0 and never run at the same time) for more.
struct Gc<'a> {
    ext: &'a mut Map,
}
impl b7::Card for Gc<'_> {
    fn locate(&mut self, file_off: u32) -> Option<(u32, u32, u32)> {
        map_at(self.ext, file_off)
    }
    fn read(&mut self, lba: u32, dst: &mut [u8]) -> bool {
        if !SD_ON.load(Relaxed) {
            return false;
        }
        if dst.len() == 512 {
            let d: &mut [u8; 512] = dst.try_into().unwrap();
            return unsafe { hsmci::read_block(lba, d) }.is_ok();
        }
        let ok = unsafe { hsmci::read_blocks_dma_raw(lba, dst) }.is_ok();
        for (m, p) in SD_PH_MAX.iter().zip(hsmci::RB_PHASE.iter()) {
            m.fetch_max(us_of(p.load(Relaxed)), Relaxed);
        }
        // R223: the phases' sums and the blocks (`PF b4 sdt`, diag builds):
        // what a CMD18 costs beyond its blocks' time on the bus.
        if super::DIAG {
            for (m, p) in SD_PH_SUM.iter().zip(hsmci::RB_PHASE.iter()) {
                m.fetch_add(us_of(p.load(Relaxed)), Relaxed);
            }
            SD_PH_N.fetch_add(1, Relaxed);
            SD_PH_BLK.fetch_add(dst.len() as u32 / 512, Relaxed);
        }
        ok
    }
}

/// B7 / b7v1: up to `k` sectors from `fad` (one track's, consecutive in its
/// file) into `dst` (the window's free words from a sector slot on,
/// word-aligned) by [`b7::gather_sectors`]: a 2048-byte track's run in one
/// read, a 2352 / 2336 one's raw sectors several a read (moved down in
/// place). Some(sectors loaded), None: no sector. Timed; in auto mode a
/// slow or failed gather turns gathers off for good. A gather that fails is
/// read again the B4 way, one sector ([`read_sector`], [`SD_FALLBACK`]).
fn read_sectors(fad: u32, k: u32, dst: &mut [u16]) -> Option<u32> {
    let hd = disc();
    let (ti, off) = h::locate(hd, fad)?;
    let ss = hd.track_at(fad)?.ss as u32;
    let (ext, base) = map_track(ti)?;
    let at = base.checked_add(off)?;
    let n = dst.len() & !(h::SECTOR_WORDS as usize - 1);
    let bytes = unsafe { core::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut u8, n * 2) };
    let c0 = super::dwt::now();
    let m0 = MAP_MISS_US.load(Relaxed);
    let r = b7::gather_sectors(&mut Gc { ext }, at, ss, k, bytes, scr());
    // R213 review: a map refill inside the gather (FAT reads) is not the
    // card's multi-block time the guard and the `PF b4 sdt` figures judge.
    let map_us = MAP_MISS_US.load(Relaxed).wrapping_sub(m0);
    let us = b7::gather_card_us(us_of(super::dwt::now().wrapping_sub(c0)), map_us);
    match r {
        Ok((nrd, got)) => {
            SD_NRD.fetch_add(nrd, Relaxed);
            SD_NSEC.fetch_add(got, Relaxed);
            SD_G_N.fetch_add(1, Relaxed);
            SD_G_US.fetch_add(us, Relaxed);
            if us > SD_G_MAX.load(Relaxed) {
                SD_G_MAX.store(us, Relaxed);
                SD_G_MAX_K.store(got, Relaxed);
            }
            if SD_MODE == 0 && b7::gather_slow(us, got) {
                sd18_trip(true);
                let ph = |i: usize| us_of(hsmci::RB_PHASE[i].load(Relaxed));
                error!(
                    "PF b4 sdm slow fad={=u32} k={=u32} nrd={=u32} us={=u32} ph=[{=u32},{=u32},{=u32},{=u32}]: CMD17 from now on",
                    fad,
                    got,
                    nrd,
                    us,
                    ph(0),
                    ph(1),
                    ph(2),
                    ph(3)
                );
            }
            Some(got)
        }
        Err(e) => {
            if SD_FALLBACK.fetch_add(1, Relaxed) == 0 {
                error!("PF b4 sdm gather fad={=u32} k={=u32} err={=u8} us={=u32}: CMD17 again", fad, k, e as u8, us);
            }
            if SD_MODE == 0 {
                sd18_trip(false);
            }
            read_sector_t(fad, &mut dst[..h::SECTOR_WORDS as usize]).then_some(1)
        }
    }
}

/// [`read_sector`], timed (`PF b4 sdt`'s CMD17 figures).
fn read_sector_t(fad: u32, dst: &mut [u16]) -> bool {
    let c0 = super::dwt::now();
    let ok = read_sector(fad, dst);
    let us = us_of(super::dwt::now().wrapping_sub(c0));
    SD17_N.fetch_add(1, Relaxed);
    SD17_US.fetch_add(us, Relaxed);
    SD17_MAX.fetch_max(us, Relaxed);
    ok
}

/// Sector `fad`'s 2048 bytes into `dst` (1024 words), from its track file.
fn read_sector(fad: u32, dst: &mut [u16]) -> bool {
    let hd = disc();
    let Some((ti, off)) = h::locate(hd, fad) else { return false };
    let Some((ext, base)) = map_track(ti) else { return false };
    let off = base + off;
    let bytes = unsafe { core::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut u8, 2048) };
    let blk: &mut [u8; 512] = (&mut scr()[..512]).try_into().unwrap();
    let mut o = 0usize;
    while o < 2048 {
        let at = off + o as u32;
        let Some((lba, _, _)) = map_at(ext, at & !511) else { return false };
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

// ---- B6: the audio track's blocks ---------------------------------------------------------------

/// The map of the file CD-DA streams from (its own: a data read's `TMAP`
/// is never remapped by the audio, nor the other way round; B7 §2.5: any
/// fragmentation), and its first cluster (`u32::MAX`: none).
static mut AMAP: Map = Map::new();
static A_CL: AtomicU32 = AtomicU32::new(u32::MAX);
/// Forget the audio map (a remount: the files change).
pub fn audio_forget() {
    A_CL.store(u32::MAX, Relaxed);
}
/// The card block holding byte `foff` of track `ti`'s stored sectors (a
/// CDI's `file_offset` added) and the byte's offset in it. None: the track
/// or its file is not mapped (a damaged chain), or past the file.
pub fn audio_at(ti: usize, foff: u32) -> Option<(u32, u32)> {
    let hd = disc();
    if ti >= hd.nt as usize {
        return None;
    }
    let g = card().geom?;
    let ext = unsafe { &mut *core::ptr::addr_of_mut!(AMAP) };
    let (cl, size, base) = unsafe { (*core::ptr::addr_of!(FILES))[ti] };
    if A_CL.load(Relaxed) != cl {
        A_CL.store(u32::MAX, Relaxed);
        if !map_build(ext, &g, cl, size) {
            return None;
        }
        A_CL.store(cl, Relaxed);
    }
    let at = base.checked_add(foff)?;
    if at >= size {
        return None;
    }
    map_at(ext, at).map(|(lba, o, _)| (lba, o))
}
/// One card block for the audio (CMD17, read only).
pub fn audio_block(lba: u32, buf: &mut [u8; 512]) -> bool {
    read_block(lba, buf)
}

/// The window holds sectors `fad0 .. fad0 + ns` at its start (what it
/// already holds is moved down, the rest read). `tick` runs before each
/// sector read (the caller's checks: a slow card cannot starve them).
/// Ok(false): an SD read failed (the window is then empty); Err: `tick`'s
/// stop.
pub fn win_load(fad0: u32, ns: u32, tick: &mut dyn FnMut() -> Result<(), u8>) -> Result<bool, u8> {
    let c0 = super::dwt::now();
    // R224: a read outside the 2048-byte form loads one raw sector.
    if let Some(v) = var() {
        tick()?;
        let ok = var_load(&v, fad0);
        SD_CYC.fetch_add(super::dwt::now().wrapping_sub(c0), Relaxed);
        return Ok(ok);
    }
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
        let fad = fad0 + have;
        // B7 / b7v1: as many sectors a gather as the track and the window
        // allow (the gather says how many it loaded), unless gathers are off.
        let got = match disc().track_at(fad) {
            Some(t) if !SD18_OFF.load(Relaxed) => {
                let k = (t.end_fad() - fad).min(ns - have);
                if k == 0 { None } else { read_sectors(fad, k, &mut w[a..]) }
            }
            _ => {
                let ok = read_sector_t(fad, &mut w[a..a + h::SECTOR_WORDS as usize]);
                // R239: CMD18 back after enough clean CMD17 sectors (a
                // sector in no track is not the card's failure).
                if SD_MODE == 0 && (ok || h::locate(disc(), fad).is_some()) {
                    sd18_cmd17(ok);
                }
                ok.then_some(1)
            }
        };
        let Some(k) = got else {
            ok = false;
            have = 0;
            break;
        };
        have += k;
    }
    WIN_N.store(have, Relaxed);
    SD_CYC.fetch_add(super::dwt::now().wrapping_sub(c0), Relaxed);
    Ok(ok)
}

// ---- R224 (B7 §2.6): CD_READ's other forms -------------------------------------------------------
//
// While a `psload::cdrd::VRd` is set, the window is two parts: its first
// `VCHUNK_WORDS` words the chunk a DMA read pushes, its last `VR_BYTES`
// bytes one raw sector (`cdrd::canon`), which `win_load` (and so the SD
// recovery of `win_load_rec`) fills for one FAD.

static mut VAR: Option<x::VRd> = None;
/// The FAD of the raw sector held (`u32::MAX`: none).
static VAR_FAD: AtomicU32 = AtomicU32::new(u32::MAX);
const VR_AT: usize = WIN_WORDS * 2 - x::VR_BYTES as usize;
#[inline(always)]
pub fn var() -> Option<x::VRd> {
    unsafe { *core::ptr::addr_of!(VAR) }
}
/// The read being served (None: the 2048-byte form, the window as B7 uses
/// it). `fresh`: the raw sector held is forgotten (the window was used
/// otherwise since).
pub fn var_set(v: Option<x::VRd>, fresh: bool) {
    unsafe { *core::ptr::addr_of_mut!(VAR) = v };
    if fresh {
        VAR_FAD.store(u32::MAX, Relaxed);
    }
    WIN_N.store(0, Relaxed);
}
/// The raw sector of `fad` (zeros in the pregap part of `v`) at `VR_AT`.
#[inline(never)]
fn var_load(v: &x::VRd, fad: u32) -> bool {
    if VAR_FAD.load(Relaxed) == fad {
        return true;
    }
    VAR_FAD.store(u32::MAX, Relaxed);
    let r = &mut win_bytes()[VR_AT..];
    let t = &disc().t[v.ti as usize];
    if fad < t.fad() {
        r[..x::RAW as usize].fill(0);
    } else {
        // The stored sector to its place in the raw sector (`psload::b7::
        // gather`: any offset in a block, any fragmentation; multi-block
        // reads whatever the B7 guard said -- these reads are rare).
        let (ss, at) = (t.ss as u32, x::canon_at(t.ss, t.tmode()) as usize);
        let Some((ext, base)) = map_track(v.ti as usize) else { return false };
        let Some(o) = ((fad - t.fad()).checked_mul(ss)).and_then(|o| o.checked_add(base)) else { return false };
        if b7::gather(&mut Gc { ext }, o, &mut r[at..at + ss as usize], scr()).is_err() {
            return false;
        }
        x::canon(r, t.ss, t.tmode(), fad);
    }
    VAR_FAD.store(fad, Relaxed);
    true
}
/// `n` bytes from byte `so` of the sector of read `v` that is held (after
/// `win_load_rec`): its words. `v.off + so + n` <= 2352 (`cdrd::act_ok_x`,
/// `VRd::pio_block`), inside the window's tail.
pub fn var_words(v: &x::VRd, so: u32, n: u32) -> &'static [u16] {
    let a = ((VR_AT as u32 + v.off as u32 + so) / 2).min((WIN_WORDS as u32).saturating_sub(n / 2));
    unsafe { core::slice::from_raw_parts(win().as_ptr().add(a as usize), n as usize / 2) }
}
/// The submode byte of the raw sector held says Form 2.
pub fn var_form2() -> bool {
    x::form2_of((win()[(VR_AT + 18) / 2] & 0xFF) as u8)
}
/// Words `done .. done + n` of read `v`'s stream at the window's start,
/// then `pad` zero words. Ok(false): an SD read failed.
pub fn var_chunk(v: &x::VRd, done: u32, n: u32, pad: u32, tick: &mut dyn FnMut() -> Result<(), u8>) -> Result<bool, u8> {
    let w = win_bytes().as_mut_ptr();
    let r = x::pieces(v, done * 2, n * 2, |i, so, o, k| match win_load_rec(v.fad + i, 1, tick) {
        Ok(true) => {
            // Within the window: the raw sector's range into the chunk part.
            unsafe { core::ptr::copy_nonoverlapping(w.add(VR_AT + v.off as usize + so as usize), w.add(o as usize), k as usize) };
            Ok(())
        }
        Ok(false) => Err(None),
        Err(ab) => Err(Some(ab)),
    });
    match r {
        Ok(()) => {
            // `n + pad` <= `VCHUNK_WORDS` (the caller's chunk).
            for i in n..(n + pad).min(x::VCHUNK_WORDS) {
                win()[i as usize] = 0;
            }
            Ok(true)
        }
        Err(None) => Ok(false),
        Err(Some(ab)) => Err(ab),
    }
}

// ---- b7v13 (B7 §2.8): the SD read recovery while serving ----------------------------------------

/// `NETGD_B7_SDERR_N` at build time (a test build only; unset / 0 = off):
/// every N-th window load is made to fail (`psload::b7rob::inj_fails`:
/// alternately once and `SD_RETRIES + 1` times -- the re-init then runs for
/// real on the live card --, and every 8th injection every time -- the read
/// is lost as before b7v13, the BIOS asks again after its ~10 s).
pub const SDERR_N: u32 = match option_env!("NETGD_B7_SDERR_N") {
    None => 0,
    Some(v) => super::parse_u32(v.as_bytes()),
};
/// R239 `NETGD_B7_SDERR_MAX` (with `NETGD_B7_SDERR_N`; unset / 0 = no cap):
/// only the first this many injections are made (`psload::b7rob::
/// inj_due_cap`), so a test build shows CMD18 coming back after them.
pub const SDERR_MAX: u32 = match option_env!("NETGD_B7_SDERR_MAX") {
    None => 0,
    Some(v) => super::parse_u32(v.as_bytes()),
};
static NLOAD: AtomicU32 = AtomicU32::new(0);
static NINJ: AtomicU32 = AtomicU32::new(0);
/// The recovery's state and counts (main context only: the DMA / PIO
/// reads of the service loop).
static mut REC: rob::SdRec = rob::SdRec::new();
/// Events logged one by one (then only the `PF b4 rec` sums).
static NLOG: AtomicU32 = AtomicU32::new(0);
const NLOG_MAX: u32 = 24;
pub fn rec_stats() -> rob::SdRec {
    unsafe { *core::ptr::addr_of!(REC) }
}

/// [`win_load`] with the recovery (`psload::b7rob::read_with_rec`): a failed
/// load is read again, then the card is initialised again and read once
/// more. Ok(false) only when that did not help (the caller ends the read
/// without a completion, as before), or the sectors are not on the card
/// at all (no track holds them: not an SD fault, nothing retried). The first
/// load is the fast path, unchanged.
#[inline(always)]
pub fn win_load_rec(fad0: u32, ns: u32, tick: &mut dyn FnMut() -> Result<(), u8>) -> Result<bool, u8> {
    let ok = win_load(fad0, ns, tick)?;
    let inj = if SDERR_N != 0 {
        let n = NLOAD.fetch_add(1, Relaxed).wrapping_add(1);
        if rob::inj_due_cap(n, SDERR_N, NINJ.load(Relaxed), SDERR_MAX) {
            rob::inj_fails(NINJ.fetch_add(1, Relaxed).wrapping_add(1))
        } else {
            0
        }
    } else {
        0
    };
    if ok && inj == 0 {
        return Ok(true);
    }
    win_rec(fad0, ns, tick, ok, inj)
}

/// R223 (`NETGD_B8_RD=v7` / `v7n`): the next chunk's window read ahead,
/// while the FPGA's FIFO holds the current chunk and the host drains it.
/// The fast path only ([`win_load`]). Ok(false): not loaded -- the caller
/// then loads it the usual way ([`win_load_rec`], DMA off, with the
/// recovery); a failed read leaves the window empty, so nothing stale is
/// served. In an injection build (`NETGD_B7_SDERR_N`) a load that is due
/// to fail is left to `win_load_rec` (the window untouched).
pub fn win_prefetch(fad0: u32, ns: u32, tick: &mut dyn FnMut() -> Result<(), u8>) -> Result<bool, u8> {
    if SDERR_N != 0 {
        if rob::inj_due_cap(NLOAD.load(Relaxed).wrapping_add(1), SDERR_N, NINJ.load(Relaxed), SDERR_MAX) {
            return Ok(false);
        }
        NLOAD.fetch_add(1, Relaxed);
    }
    win_load(fad0, ns, tick)
}

/// Every sector of `fad0 .. fad0 + ns` is in a track (a failed load there
/// is the card's).
fn on_card(fad0: u32, ns: u32) -> bool {
    (0..ns).all(|i| h::locate(disc(), fad0 + i).is_some())
}

#[inline(never)]
fn win_rec(fad0: u32, ns: u32, tick: &mut dyn FnMut() -> Result<(), u8>, ok0: bool, inj: u32) -> Result<bool, u8> {
    if !ok0 && !on_card(fad0, ns) {
        return Ok(false);
    }
    if inj != 0 {
        // As a real failure leaves it: the window empty.
        win_reset();
    }
    let t0 = super::ms();
    let rec = unsafe { &mut *core::ptr::addr_of_mut!(REC) };
    let mut left = inj;
    let r = rob::read_with_rec(
        rec,
        |i| {
            let ok = if i == 0 {
                ok0
            } else {
                let tg = super::ms();
                while super::ms().wrapping_sub(tg) < rob::SD_RETRY_GAP_MS {
                    tick()?;
                }
                win_load(fad0, ns, tick)?
            };
            let ok = if left != 0 {
                left -= 1;
                win_reset();
                // R239: each injected failure acts on the multi-block gate as
                // a real one would (CMD18 on: a gather error; off: a CMD17
                // error, the wait starts again -- the clean CMD17 sectors this
                // load just read do not count). Not for a raw-sector read
                // (`var_load` gathers outside the gate).
                if SD_MODE == 0 && var().is_none() {
                    sd18_inj();
                }
                false
            } else {
                ok
            };
            if !ok && NLOG.fetch_add(1, Relaxed) < NLOG_MAX {
                error!("PF b4 rec sd fail fad={=u32} ns={=u32} i={=u32} inj={=bool} t={=u32}", fad0, ns, i, inj != 0, super::ms());
            }
            Ok(ok)
        },
        // (No `tick` here: the load after it runs the checks first; the
        // re-init is bounded well inside the heartbeat's HB_MS.)
        || Ok(sd_reinit()),
    );
    let ok = matches!(r, Ok(true));
    if NLOG.load(Relaxed) <= NLOG_MAX {
        info!(
            "PF b4 rec sd end fad={=u32} ns={=u32} ok={=bool} tries={=u8} reinits={=u8} ms={=u32} saved={=u32} lost={=u32}",
            fad0,
            ns,
            ok,
            rec.tries,
            rec.reinits,
            super::ms().wrapping_sub(t0),
            rec.n_saved,
            rec.n_lost
        );
    }
    r
}

/// The card from CMD0 again (`sdcard::reinit_sync`), then the serving clock.
/// The window and the multi-block guard are left as they are (the window
/// is empty after a failed load; a CMD18 trip stays, as at any failure).
fn sd_reinit() -> bool {
    let t0 = super::ms();
    let r = crate::sdcard::reinit_sync();
    let bus4 = unsafe { (*pac::HSMCI::ptr()).sdcr.read().bits() } >> 6 & 3 == 2;
    let hz = if r.is_ok() && bus4 { unsafe { hsmci::set_clock_hz(SD_HZ) } } else { 0 };
    let hc = matches!(&r, Ok(c) if c.capacity == crate::sdcard::CardCapacity::HighCapacity);
    let ok = hc && bus4;
    error!(
        "PF b4 rec sd reinit ok={=bool} hc={=bool} bus4={=bool} hz={=u32} ms={=u32} err={=bool}",
        ok,
        hc,
        bus4,
        hz,
        super::ms().wrapping_sub(t0),
        r.is_err()
    );
    ok
}
