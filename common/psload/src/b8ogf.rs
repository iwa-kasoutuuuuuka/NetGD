//! `b8ogf` (R212): firmware update over the BBA, the pure part
//! (`docs/research/ag16k-b8-bba-update-plan.md`, user decisions 2026-12-04,
//! design "A").
//!
//! A Dreamcast program (`tools/netgd-ogfput`, run through dcload-ip) reads a
//! new `NETGD.OGF` from the PC and writes it, sector by sector, **over the
//! pre-allocated `NETGD.OGF` already on the card**: only the sectors inside
//! the file's extents, as b4's boot-time check mapped them
//! (`b4_card.rs` `ogf_check`). The MCU never writes the FAT, a directory,
//! the MBR or anything outside those extents. The file keeps its size (a
//! "filled" image, `fwimage.py fill`: every such file is 512 + 0x1BE00
//! bytes), so nothing in the FAT changes.
//!
//! The order makes a power cut at any point safe (decision 4):
//!
//! 1. `OPEN`: the card and the file are still the ones the boot mapped.
//! 2. sector 0 (the header) is written with anything that is not a header
//!    (the tool sends zeros): from here the file is refused by b4's boot
//!    check and by the resident (`BadHeader`), so a half-written file is
//!    never installed;
//! 3. sectors 1..n in any order (each written by CMD24 and read back);
//! 4. `VERIFY`: the MCU reads every payload sector back from the card and
//!    compares the CRC-32 with the one the tool computed;
//! 5. sector 0 last, with the real header: accepted only after a verify,
//!    and only if the header names exactly this file (length = size - 512,
//!    payload CRC = the verified CRC, `bootcore` header checks by the caller);
//! 6. `APPLY` (after the user's confirm on the Dreamcast): the file is
//!    checked again from the card and b4 does R211's GPBR0 request + reset;
//!    the resident installs it.
//!
//! Every command is a sub-command of NetGD's vendor packet `0xE0`
//! (`IMAGE_CTL`, `ide.rs`); the tool sends them only after the drive answered
//! `52 00` with NetGD's GDEMU word and `E0 03` VERSION with "OGDM" and
//! [`FEATURE_OGFW`] (netgd-recv's `fw_probe_netgd`).

use crate::b1;

/// The vendor packet command (`ide.rs` `OGDM_IMAGE_CTL`).
pub const OP_IMAGE_CTL: u8 = 0xE0;
/// `E0 03`: VERSION, data-in 32 bytes ("OGDM", protocol, features, ...).
pub const SUB_VERSION: u8 = 3;
/// `E0 0A`: INFO, data-in [`INFO_LEN`] bytes ("NGOF", state, file, ...).
pub const SUB_INFO: u8 = 0x0A;
/// `E0 0B key`: OPEN the write session (card and file checked again).
pub const SUB_OPEN: u8 = 0x0B;
/// `E0 0C key idx`: WRITE file sector `idx` (u32 LE at CDB 6..10), data-out
/// 512 bytes.
pub const SUB_WRITE: u8 = 0x0C;
/// `E0 0D key crc`: VERIFY: the CRC-32 (u32 LE at CDB 6..10) of the file's
/// bytes 512..size as the tool sent them.
pub const SUB_VERIFY: u8 = 0x0D;
/// `E0 0E key crc`: APPLY: the header's payload CRC (u32 LE at CDB 6..10),
/// so an APPLY meant for another file is refused.
pub const SUB_APPLY: u8 = 0x0E;
/// CDB bytes 2..6 of OPEN / WRITE / VERIFY / APPLY: a stray `0xE0` must not
/// write the card.
pub const KEY: [u8; 4] = *b"NGOF";

/// `E0 03` VERSION's protocol byte (`ide.rs` `OGDM_PROTOCOL_VERSION`).
pub const OGDM_PROTOCOL: u8 = 3;
/// VERSION byte 5 bit 4: this drive takes [`SUB_INFO`] .. [`SUB_APPLY`].
/// (bits 0..3: `ide.rs` `OGDM_FEATURES`; b4 has none of those.)
pub const FEATURE_OGFW: u8 = 0x10;
pub const VERSION_LEN: usize = 32;

/// INFO's reply.
pub const INFO_MAGIC: [u8; 4] = *b"NGOF";
pub const INFO_PROTO: u8 = 1;
pub const INFO_LEN: usize = 32;

/// The file's runs as the boot mapped them (b4's `Vec<Extent, 16>`).
pub const MAX_EXT: usize = 16;
/// Header-only files are not files to update with: a header and at least
/// one payload sector.
pub const MIN_FILE: u32 = 1024;

/// One run of the file on the card (`fatmap::extent::Extent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Ext {
    pub lba: u32,
    pub blocks: u32,
}

/// What of the volume the map is checked against (`fatmap::geom::Geometry`
/// plus the partition start).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Vol {
    /// First sector of the volume (the MBR's entry 0, or 0).
    pub part_lba: u32,
    pub fat_lba: u32,
    pub data_lba: u32,
    pub spc: u32,
    /// Data clusters (valid cluster numbers 2 .. clusters + 2).
    pub clusters: u32,
    pub root_cluster: u32,
    /// The boot sector's volume serial (FAT32 `BS_VolID`, offset 0x43): a
    /// card formatted again, or another card, has another one.
    pub vol_id: u32,
}
impl Vol {
    /// First sector of cluster `c` (None outside the data area).
    pub fn cluster_lba(&self, c: u32) -> Option<u32> {
        if c < 2 || c - 2 >= self.clusters {
            return None;
        }
        let o = (c as u64 - 2) * self.spc as u64 + self.data_lba as u64;
        if o > u32::MAX as u64 {
            None
        } else {
            Some(o as u32)
        }
    }
    fn data_end(&self) -> u64 {
        self.data_lba as u64 + self.clusters as u64 * self.spc as u64
    }
}

/// The file the boot found: where it is, its size and its runs. Also the
/// identity [`Sess::open`] compares (a card swapped or the file replaced
/// since the boot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Map {
    pub vol: Vol,
    pub first_cluster: u32,
    pub size: u32,
    pub ext: [Ext; MAX_EXT],
    pub n: u8,
}
impl Map {
    pub const EMPTY: Map = Map {
        vol: Vol { part_lba: 0, fat_lba: 0, data_lba: 0, spc: 0, clusters: 0, root_cluster: 0, vol_id: 0 },
        first_cluster: 0,
        size: 0,
        ext: [Ext { lba: 0, blocks: 0 }; MAX_EXT],
        n: 0,
    };
    pub fn exts(&self) -> &[Ext] {
        &self.ext[..(self.n as usize).min(MAX_EXT)]
    }
    /// Sectors of the file (header included).
    pub fn sectors(&self) -> u32 {
        self.size / 512
    }
    /// The same card and the same file (volume, first cluster, size).
    pub fn same_file(&self, vol: &Vol, first_cluster: u32, size: u32) -> bool {
        self.vol == *vol && self.first_cluster == first_cluster && self.size == size
    }
}

/// Why something was refused (INFO byte 6; every refusal is CHECK 5/24/00
/// on the bus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Why {
    None = 0,
    /// The boot found no usable NETGD.OGF (missing, too fragmented, ...).
    NotMapped = 1,
    /// The map is not one this module writes into (outside the data area,
    /// on the root directory, overlapping runs, size).
    BadMap = 2,
    /// The card or the file is not the one the boot mapped.
    CardChanged = 3,
    /// WRITE / VERIFY without OPEN (or after a failure).
    NotOpen = 4,
    /// A sector outside the file.
    OutOfFile = 5,
    /// A payload sector before the header was invalidated.
    NotInvalidated = 6,
    /// The real header before a verify of the payload.
    NotVerified = 7,
    /// A header whose length / CRC is not this file's verified payload, or
    /// that bootcore's checks refuse (board, layout, kind).
    BadHeader = 8,
    /// The card answered an error, or a sector read back differently.
    Io = 9,
    /// VERIFY: the card's CRC is not the tool's.
    Mismatch = 10,
    /// APPLY in the middle of a write.
    Busy = 11,
    /// APPLY: the file on the card does not check (header, length, CRC).
    NotVerifiedOnCard = 12,
    /// APPLY: the application in the file is the one running.
    Same = 13,
    /// APPLY: the resident refused this very file before (b4's memo, F3).
    Refused = 14,
    /// APPLY: rule X6 (this boot already answers a request): power-cycle,
    /// b4's boot check then asks for it.
    NotAllowed = 15,
    /// A bad key or sub-command.
    BadCmd = 16,
    /// The card is gone (card detect high).
    NoCard = 17,
}

/// The session's state (INFO byte 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum St {
    /// No session (boot, or after APPLY was refused).
    Idle = 0,
    /// OPEN done, the header not yet invalidated.
    Open = 1,
    /// The header on the card is invalid: payload sectors may be written.
    Inval = 2,
    /// The payload on the card matches the tool's CRC.
    Verified = 3,
    /// The real header was written after the verify.
    Committed = 4,
    /// A write or a read failed: OPEN again.
    Failed = 5,
}

/// A decoded `0xE0` sub-command of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Version,
    Info,
    Open,
    Write(u32),
    Verify(u32),
    Apply(u32),
    /// An `0xE0` this module does not take (bad key, unknown sub-command):
    /// CHECK 5/24/00.
    Bad,
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The CDB of an `0xE0` packet. None: not `0xE0`.
pub fn decode(p: &[u8; 12]) -> Option<Cmd> {
    if p[0] != OP_IMAGE_CTL {
        return None;
    }
    let key = p[2..6] == KEY;
    let arg = le32(p, 6);
    Some(match p[1] {
        SUB_VERSION => Cmd::Version,
        SUB_INFO => Cmd::Info,
        SUB_OPEN if key => Cmd::Open,
        SUB_WRITE if key => Cmd::Write(arg),
        SUB_VERIFY if key => Cmd::Verify(arg),
        SUB_APPLY if key => Cmd::Apply(arg),
        _ => Cmd::Bad,
    })
}

/// The map is one this module may write into: size within `[MIN_FILE,
/// max_file]` and a whole number of sectors; 1..=MAX_EXT runs that cover the
/// file; every run inside the data area (never below the partition start,
/// never on the reserved sectors or the FAT), starting on a cluster; none on
/// the root directory's first cluster; no two runs overlapping.
pub fn map_ok(m: &Map, max_file: u32) -> Result<(), Why> {
    let v = &m.vol;
    if m.size < MIN_FILE || m.size % 512 != 0 || m.size > max_file {
        return Err(Why::BadMap);
    }
    if m.n == 0 || m.n as usize > MAX_EXT || v.spc == 0 || v.clusters == 0 {
        return Err(Why::BadMap);
    }
    if !(v.part_lba <= v.fat_lba && v.fat_lba < v.data_lba) {
        return Err(Why::BadMap);
    }
    let root = v.cluster_lba(v.root_cluster).ok_or(Why::BadMap)? as u64;
    let root_end = root + v.spc as u64;
    let end = v.data_end();
    let mut total = 0u64;
    let ex = m.exts();
    for (i, e) in ex.iter().enumerate() {
        let a = e.lba as u64;
        let b = a + e.blocks as u64;
        if e.blocks == 0 || a < v.data_lba as u64 || b > end || (a - v.data_lba as u64) % v.spc as u64 != 0 {
            return Err(Why::BadMap);
        }
        if a < root_end && root < b {
            return Err(Why::BadMap);
        }
        for o in &ex[..i] {
            let (c, d) = (o.lba as u64, o.lba as u64 + o.blocks as u64);
            if a < d && c < b {
                return Err(Why::BadMap);
            }
        }
        total += e.blocks as u64;
    }
    if total * 512 < m.size as u64 {
        return Err(Why::BadMap);
    }
    Ok(())
}

/// The card sector of file sector `idx` (None: outside the file).
pub fn lba_of(m: &Map, idx: u32) -> Option<u32> {
    if idx >= m.sectors() {
        return None;
    }
    let mut at = 0u32;
    for e in m.exts() {
        if idx - at < e.blocks {
            return Some(e.lba + (idx - at));
        }
        at += e.blocks;
    }
    None
}

/// Belt and braces before every CMD24: `lba` lies inside one of the runs,
/// within the file's sectors.
pub fn lba_in_file(m: &Map, lba: u32) -> bool {
    let mut left = m.sectors();
    for e in m.exts() {
        let n = e.blocks.min(left);
        if lba >= e.lba && lba - e.lba < n {
            return true;
        }
        left -= n;
    }
    false
}

/// The magic, length and payload CRC of a header block, if it starts with
/// "OGFW" (everything else bootcore checks, in the caller).
pub fn header_fields(b: &[u8; 512]) -> Option<(u32, u32)> {
    if le32(b, 0) != 0x5746_474F {
        return None;
    }
    Some((le32(b, 20), le32(b, 24)))
}

/// The write session (one per boot, in b4's RAM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sess {
    pub st: St,
    pub err: Why,
    /// The boot's map (`None`: no usable file; nothing can be written).
    pub map: Option<Map>,
    /// Sectors written (and read back) since OPEN.
    pub writes: u32,
    /// The verified payload CRC (state Verified / Committed).
    pub crc: u32,
    /// A write in flight: (file sector, the state after it succeeds).
    pend: Option<(u32, St)>,
    /// A verify in flight: the tool's CRC.
    vpend: Option<u32>,
}

impl Sess {
    pub const fn new() -> Sess {
        Sess { st: St::Idle, err: Why::None, map: None, writes: 0, crc: 0, pend: None, vpend: None }
    }
    /// The boot check's map, checked by [`map_ok`] (a bad one is kept as
    /// none: nothing can be opened).
    pub fn set_map(&mut self, m: Option<Map>, max_file: u32) {
        self.map = match m {
            Some(m) if map_ok(&m, max_file).is_ok() => Some(m),
            Some(_) => {
                self.err = Why::BadMap;
                None
            }
            None => None,
        };
    }
    fn fail(&mut self, e: Why) -> Result<(), Why> {
        self.err = e;
        Err(e)
    }

    /// OPEN: `now` = the card's volume, the file's first cluster and size as
    /// read again now (None: the card or the file cannot be read). Any state.
    pub fn open(&mut self, now: Option<(Vol, u32, u32)>) -> Result<(), Why> {
        self.pend = None;
        self.vpend = None;
        let Some(m) = self.map else {
            self.st = St::Idle;
            return self.fail(Why::NotMapped);
        };
        match now {
            Some((v, fc, sz)) if m.same_file(&v, fc, sz) => {}
            _ => {
                self.st = St::Idle;
                return self.fail(Why::CardChanged);
            }
        }
        self.st = St::Open;
        self.err = Why::None;
        self.writes = 0;
        self.crc = 0;
        Ok(())
    }

    /// WRITE of file sector `idx` with `data`; `hdr_ok` = bootcore accepts
    /// `data` as this board's application header (only looked at when
    /// `data` starts with "OGFW"); `card` = card detect says a card is in.
    /// Ok: the card sector to write (CMD24, then read back and compare), and
    /// [`Sess::write_done`] after it.
    pub fn write(&mut self, idx: u32, data: &[u8; 512], hdr_ok: bool, card: bool) -> Result<u32, Why> {
        self.pend = None;
        let Some(m) = self.map else { return self.fail(Why::NotMapped).map(|_| 0) };
        if matches!(self.st, St::Idle | St::Failed) {
            return self.fail(Why::NotOpen).map(|_| 0);
        }
        if !card {
            self.st = St::Failed;
            return self.fail(Why::NoCard).map(|_| 0);
        }
        let Some(lba) = lba_of(&m, idx) else { return self.fail(Why::OutOfFile).map(|_| 0) };
        if !lba_in_file(&m, lba) {
            return self.fail(Why::OutOfFile).map(|_| 0);
        }
        let hdr = if idx == 0 { header_fields(data) } else { None };
        let next = match (self.st, idx, hdr) {
            // the header first, invalid (any state of an open session)
            (_, 0, None) => St::Inval,
            // payload sectors only while the header is invalid; one after a
            // verify makes the verify void
            (St::Inval | St::Verified, _, _) if idx != 0 => St::Inval,
            (St::Open | St::Committed, _, _) if idx != 0 => return self.fail(Why::NotInvalidated).map(|_| 0),
            // the real header: last, after a verify, naming exactly this file
            (St::Verified, 0, Some((len, crc))) => {
                if !hdr_ok || len.checked_add(512) != Some(m.size) || crc != self.crc {
                    return self.fail(Why::BadHeader).map(|_| 0);
                }
                St::Committed
            }
            (St::Inval, 0, Some(_)) => return self.fail(Why::NotVerified).map(|_| 0),
            // Open / Committed: a header over a valid header is not this
            // protocol (invalidate first)
            _ => return self.fail(Why::NotInvalidated).map(|_| 0),
        };
        self.pend = Some((idx, next));
        Ok(lba)
    }

    /// The CMD24 of the pending write and its read-back: `ok` = written and
    /// read back equal.
    pub fn write_done(&mut self, ok: bool) {
        let Some((_, next)) = self.pend.take() else { return };
        if ok {
            self.st = next;
            self.writes = self.writes.saturating_add(1);
            self.err = Why::None;
        } else {
            // what is on the card now is unknown; the header may be either
            self.st = St::Failed;
            self.err = Why::Io;
        }
    }

    /// VERIFY with the tool's CRC of file bytes 512..size: Ok = read the
    /// payload sectors back (1..sectors, [`lba_of`]) and call
    /// [`Sess::verify_done`].
    pub fn verify(&mut self, crc: u32) -> Result<(), Why> {
        self.vpend = None;
        if self.map.is_none() {
            return self.fail(Why::NotMapped);
        }
        match self.st {
            St::Inval | St::Verified => {}
            St::Idle | St::Failed => return self.fail(Why::NotOpen),
            _ => return self.fail(Why::NotInvalidated),
        }
        self.vpend = Some(crc);
        Ok(())
    }

    /// The CRC-32 of the payload as read back now (None: a read error).
    pub fn verify_done(&mut self, card_crc: Option<u32>) -> Result<(), Why> {
        let Some(want) = self.vpend.take() else { return self.fail(Why::NotOpen) };
        match card_crc {
            None => {
                self.st = St::Failed;
                self.fail(Why::Io)
            }
            Some(c) if c == want => {
                self.st = St::Verified;
                self.crc = c;
                self.err = Why::None;
                Ok(())
            }
            Some(_) => {
                self.st = St::Inval;
                self.fail(Why::Mismatch)
            }
        }
    }

    /// APPLY may go on to the check of the file on the card (not in the
    /// middle of a write: header invalid, or payload verified but no header).
    pub fn apply_allowed(&mut self) -> Result<(), Why> {
        if self.map.is_none() {
            return self.fail(Why::NotMapped);
        }
        match self.st {
            St::Idle | St::Committed => Ok(()),
            _ => self.fail(Why::Busy),
        }
    }

    /// INFO's 32 bytes. `flags`: [`INFO_F_*`] from the caller.
    pub fn info(&self, flags: u8, own_len: u32, own_tail: u32) -> [u8; INFO_LEN] {
        let mut o = [0u8; INFO_LEN];
        o[..4].copy_from_slice(&INFO_MAGIC);
        o[4] = INFO_PROTO;
        o[5] = self.st as u8;
        o[6] = self.err as u8;
        o[7] = flags | if self.map.is_some() { INFO_F_MAPPED } else { 0 };
        let (size, n) = self.map.map_or((0, 0), |m| (m.size, m.n));
        o[8..12].copy_from_slice(&size.to_le_bytes());
        o[12..16].copy_from_slice(&self.writes.to_le_bytes());
        o[16..20].copy_from_slice(&self.crc.to_le_bytes());
        o[20..24].copy_from_slice(&own_len.to_le_bytes());
        o[24..28].copy_from_slice(&own_tail.to_le_bytes());
        o[28] = n;
        o
    }
}

impl Default for Sess {
    fn default() -> Self {
        Sess::new()
    }
}

/// INFO byte 7.
pub const INFO_F_MAPPED: u8 = 0x01;
/// Rule X6 allows a request in this boot (APPLY can reset into the
/// resident now).
pub const INFO_F_ALLOWED: u8 = 0x02;
/// Card detect says a card is in.
pub const INFO_F_CARD: u8 = 0x04;

/// What APPLY found on the card (read again just now, `b4_card.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnCard {
    /// bootcore `app_differs`: Ok(differs) for a header this board takes.
    pub hdr: Result<bool, ()>,
    /// The header's length and payload CRC.
    pub len: u32,
    pub hdr_crc: u32,
    /// CRC-32 of file bytes 512..512 + len as read now (None: read error).
    pub card_crc: Option<u32>,
    /// b4's memo (F3) names this file.
    pub memo: bool,
    /// Rule X6.
    pub allowed: bool,
}

/// APPLY's verdict on the file as the card holds it: the header suits this
/// board, the image fills the file exactly (the resident refuses bytes after
/// the image), the payload's CRC is the header's and the one the tool asked
/// for, it is not the running application, not a file the resident refused
/// before, and X6 allows the request. Ok: request + reset.
pub fn apply_verdict(size: u32, want_crc: u32, c: &OnCard) -> Result<(), Why> {
    let differs = match c.hdr {
        Ok(d) => d,
        Err(()) => return Err(Why::NotVerifiedOnCard),
    };
    if c.len.checked_add(512) != Some(size) || c.hdr_crc != want_crc || c.card_crc != Some(c.hdr_crc) {
        return Err(Why::NotVerifiedOnCard);
    }
    if !differs {
        return Err(Why::Same);
    }
    if c.memo {
        return Err(Why::Refused);
    }
    if !c.allowed {
        return Err(Why::NotAllowed);
    }
    Ok(())
}

/// CRC-32 (zlib) of the payload sectors, fed one sector at a time.
pub struct PayloadCrc(u32);
impl PayloadCrc {
    pub const fn new() -> PayloadCrc {
        PayloadCrc(b1::CRC_INIT)
    }
    pub fn feed(&mut self, s: &[u8]) {
        self.0 = b1::crc32_update(self.0, s);
    }
    pub const fn finish(&self) -> u32 {
        b1::crc32_finish(self.0)
    }
}
impl Default for PayloadCrc {
    fn default() -> Self {
        PayloadCrc::new()
    }
}

/// The VERSION reply b4 sends (`ide.rs` `SUB_VERSION`'s layout): "OGDM",
/// protocol 3, features [`FEATURE_OGFW`], bytes 6..8 the resident's
/// generation / flags (`gen_flags`), then the firmware string.
pub fn version_reply(gen_flags: u16, fw: &[u8]) -> [u8; VERSION_LEN] {
    let mut o = [0u8; VERSION_LEN];
    o[..4].copy_from_slice(b"OGDM");
    o[4] = OGDM_PROTOCOL;
    o[5] = FEATURE_OGFW;
    o[6] = gen_flags as u8;
    o[7] = (gen_flags >> 8) as u8;
    let n = fw.len().min(24);
    o[8..8 + n].copy_from_slice(&fw[..n]);
    o
}

/// The primary device's write FIFO (`fpga/amaranth/hw/ide_device.py`
/// `WRITE_FIFO_DEPTH`): 32 words. A WRITE's 512 bytes come as one DRQ block
/// of 256 words with PIO write flow control on (slot 19 bit 2: the host sees
/// DRQ only while the FIFO has room, BSY after the 256th word), popped while
/// the host writes.
pub const FIFO_WORDS: u16 = 32;
pub const SECTOR_WORDS: u16 = 256;
/// Slot 19: PIO write flow control on, DMA and read flow control off (mask
/// bits 0..3), and back off (`run6::XFER_OFF`).
pub const XFER_PIO_WR: u16 = 0x0F04;

/// One pop of the streamed data-out may go: the lower of two level reads
/// has a word, the higher is within the FIFO and not more than the words
/// still due (`left`; more would be a host writing past the byte count).
pub const fn pop_stream_ok(l1: u16, l2: u16, left: u16) -> bool {
    let (lo, hi) = if l1 < l2 { (l1, l2) } else { (l2, l1) };
    lo >= 1 && hi <= FIFO_WORDS && hi <= left
}
