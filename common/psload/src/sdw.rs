//! `sdw` (R215): writing files to the SD card from the Dreamcast over the
//! BBA, the pure part (`docs/research/ag16k-b8-bba-sdwrite-plan.md`, user
//! decisions 2026-12-04, design "A").
//!
//! The v55r core already has a second ATA device (device 1: a 512-word write
//! FIFO, a 1024-word read FIFO, its own PIO flow control in slot 19). b4
//! leaves it unanswered; with this module it answers **only while armed**:
//! a keyed `E0` ARM on the primary (the GD-ROM) turns device 1 into an ATA
//! disk over the whole SD card until DISARM, a Dreamcast reset, or
//! [`Sess::timed_out`]. A Dreamcast program (`tools/netgd-recv`: FatFs over
//! KOS `g1ata`) then writes the FAT32 volume itself; the MCU never writes a
//! FAT or a directory on its own.
//!
//! What is here (host-tested in `tests/sdw.rs`):
//!
//! - the `E0` sub-commands ([`decode`]) and the INFO / VERIFY replies;
//! - the device-1 command plan ([`plan`]): LBA28 / LBA48 decode, range,
//!   IDENTIFY's words ([`identify_word`]);
//! - the allow list ([`Fixed`], [`Prot`], [`write_ok`]): never the sectors
//!   before the partition, the volume boot sector or its backup, anything
//!   past the volume, the mounted image's files, `NETGD.OGF`, `NETGD.BIT`;
//! - the session ([`Sess`]): ARM / DISARM / timeout / reset, the write and
//!   refusal counters INFO shows, VERIFY's CRC continuation.

use crate::b8ogf::Vol;

/// The vendor packet (`b8ogf::OP_IMAGE_CTL`).
pub const OP_IMAGE_CTL: u8 = 0xE0;
/// `E0 10 key t_lo t_hi`: ARM (device 1 answers from now on). CDB 6..8: the
/// idle timeout in seconds (u16 LE, 0 = [`TIMEOUT_DEF_S`]).
pub const SUB_ARM: u8 = 0x10;
/// `E0 11 key`: DISARM (device 1 unanswered again).
pub const SUB_DISARM: u8 = 0x11;
/// `E0 12 lba bytes flags`: VERIFY: the CRC-32 of `bytes` bytes from card
/// sector `lba` (u32 LE at CDB 2..6 and 6..10), read from the card by the
/// MCU. CDB 10 bit 0: go on from the previous VERIFY's CRC (the range must
/// start where that one ended). Data-in [`VERIFY_LEN`] bytes.
pub const SUB_VERIFY: u8 = 0x12;
/// `E0 13`: INFO, data-in [`INFO_LEN`] bytes.
pub const SUB_INFO: u8 = 0x13;
/// CDB bytes 2..6 of ARM / DISARM: a stray `0xE0` must not arm the card.
pub const KEY: [u8; 4] = *b"NGSW";
/// VERSION byte 5 bit 5 (`b8ogf::FEATURE_OGFW` is bit 4): this drive takes
/// [`SUB_ARM`] .. [`SUB_INFO`].
pub const FEATURE_SDW: u8 = 0x20;

/// ARM's idle timeout: no device-1 command and no `E0` of this module for
/// this long ends the session (the Dreamcast program died, or the user
/// walked away). Clamped to [`TIMEOUT_MIN_S`, `TIMEOUT_MAX_S`].
pub const TIMEOUT_DEF_S: u16 = 120;
pub const TIMEOUT_MIN_S: u16 = 10;
pub const TIMEOUT_MAX_S: u16 = 3600;
/// One VERIFY reads at most this many bytes (16 MiB: some seconds of card
/// reads, well inside the tool's 30 s wait). Longer ranges are chained with
/// the continue flag.
pub const VERIFY_MAX: u32 = 16 << 20;

pub const INFO_MAGIC: [u8; 4] = *b"NGSW";
pub const INFO_PROTO: u8 = 1;
pub const INFO_LEN: usize = 48;
pub const VERIFY_MAGIC: [u8; 4] = *b"NGSV";
pub const VERIFY_LEN: usize = 16;

/// Why something was refused or a session ended (INFO byte 6 / 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[repr(u8)]
pub enum Why {
    None = 0,
    /// A bad key or an unknown sub-command.
    BadCmd = 1,
    /// A command that needs the session without one.
    NotArmed = 2,
    /// No card (card detect high), or the card is not mounted.
    NoCard = 3,
    /// The allow list could not be built (a FAT read failed, a chain is
    /// broken).
    ProtIo = 4,
    /// The allow list has no room for the protected files' runs (they are
    /// too fragmented): ARM refused.
    ProtFull = 5,
    /// A write that touches a protected sector (the command is answered
    /// ABRT, nothing of it is written).
    Protected = 6,
    /// A sector past the card's end (IDNF).
    Range = 7,
    /// The card answered an error (CMD25 / CMD12 / CMD18).
    Io = 8,
    /// VERIFY longer than [`VERIFY_MAX`], or of 0 bytes.
    VerifyLen = 9,
    /// VERIFY's continue flag without a previous VERIFY that ended where
    /// this one starts.
    VerifyCont = 10,
    /// CHS addressing (device register bit 6 clear).
    Chs = 11,
}

/// How the last session ended (INFO byte 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[repr(u8)]
pub enum End {
    /// Never armed, or armed now.
    None = 0,
    Disarm = 1,
    Timeout = 2,
    /// A Dreamcast reset (DC_RSTn) or the device-1 reset seen while armed.
    Reset = 3,
    /// The service stopped (`AB_*`) while armed.
    Stop = 4,
}

/// A decoded `0xE0` of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Arm { timeout_s: u16 },
    Disarm,
    Verify { lba: u32, bytes: u32, cont: bool },
    Info,
    /// One of this module's sub-commands with a bad key: CHECK 5/24/00.
    Bad,
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Is `p` one of this module's `0xE0` packets (the other `0xE0` are
/// `b8ogf`'s)?
pub const fn is_ours(p: &[u8; 12]) -> bool {
    p[0] == OP_IMAGE_CTL && p[1] >= SUB_ARM && p[1] <= SUB_INFO
}

/// The CDB of one of this module's packets. None: not ours ([`is_ours`]).
pub fn decode(p: &[u8; 12]) -> Option<Cmd> {
    if !is_ours(p) {
        return None;
    }
    let key = p[2..6] == KEY;
    Some(match p[1] {
        SUB_ARM if key => Cmd::Arm { timeout_s: u16::from_le_bytes([p[6], p[7]]) },
        SUB_DISARM if key => Cmd::Disarm,
        SUB_VERIFY => Cmd::Verify { lba: le32(p, 2), bytes: le32(p, 6), cont: p[10] & 1 != 0 },
        SUB_INFO => Cmd::Info,
        _ => Cmd::Bad,
    })
}

/// ARM's timeout in ms (0 = the default; clamped).
pub const fn timeout_ms(s: u16) -> u32 {
    let s = if s == 0 { TIMEOUT_DEF_S } else { s };
    let s = if s < TIMEOUT_MIN_S {
        TIMEOUT_MIN_S
    } else if s > TIMEOUT_MAX_S {
        TIMEOUT_MAX_S
    } else {
        s
    };
    s as u32 * 1000
}

// ---- device 1: the ATA command plan -------------------------------------------------------------

pub const ATA_READ_SECTORS: u8 = 0x20;
pub const ATA_READ_SECTORS_EXT: u8 = 0x24;
pub const ATA_WRITE_SECTORS: u8 = 0x30;
pub const ATA_WRITE_SECTORS_EXT: u8 = 0x34;
pub const ATA_IDENTIFY: u8 = 0xEC;
pub const ATA_SET_FEATURES: u8 = 0xEF;
pub const ATA_FLUSH: u8 = 0xE7;
pub const ATA_FLUSH_EXT: u8 = 0xEA;
pub const ATA_INIT_PARAMS: u8 = 0x91;
/// ATA ERROR bits (the core stores the byte as written, bit 3 aside).
pub const ERR_ABRT: u8 = 0x04;
pub const ERR_IDNF: u8 = 0x10;
pub const ERR_UNC: u8 = 0x40;
/// STATUS: idle, data request, idle with ERR.
pub const ST_IDLE: u8 = 0x50;
pub const ST_DRQ: u8 = 0x58;
pub const ST_ERR: u8 = 0x51;
/// Slot 19 of device 1 (`ide_device.py`): PIO write / read flow control,
/// DMA off, written with mask bits 0..3; off.
pub const XFER_PIO_WR: u16 = 0x0F04;
pub const XFER_PIO_RD: u16 = 0x0F08;
pub const XFER_OFF: u16 = 0x0F00;
/// Device 1's FIFOs (`ide_device.py` `SECONDARY_*`): host-to-MCU 512 words,
/// MCU-to-host 1024 words.
pub const WFIFO_WORDS: u16 = 512;
pub const RFIFO_WORDS: u16 = 1024;
pub const SECTOR_WORDS: u16 = 256;
/// Sectors a READ SECTORS batch pushes before one DRQ (the read FIFO).
pub const RD_BATCH: u32 = (RFIFO_WORDS / SECTOR_WORDS) as u32;
/// LBA28's largest address + 1.
pub const LBA28_MAX: u32 = 0x1000_0000;

/// Device 1's task file as the MCU reads it (core slots 0x82..0x88).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Regs {
    /// Slot 4: command (low byte), features (high).
    pub cmd: u16,
    /// Slot 5: sector count (low), the previous one (high, LBA48).
    pub sc: u16,
    /// Slot 6: LBA low (low), LBA mid (high).
    pub s6: u16,
    /// Slot 7: LBA high (low), the previous LBA low (high).
    pub s7: u16,
    /// Slot 8: the previous LBA mid (low) and LBA high (high).
    pub s8: u16,
    /// Slot 2: the device register.
    pub dev: u8,
}

/// `(lba, sectors)` of a READ / WRITE SECTORS (`ext`: the LBA48 form). Err:
/// CHS addressing (device bit 6 clear) on the LBA28 form.
pub fn ata_range(r: &Regs, ext: bool) -> Result<(u64, u32), Why> {
    let lo = (r.s6 & 0xFF) as u64 | ((r.s6 >> 8) as u64) << 8 | ((r.s7 & 0xFF) as u64) << 16;
    if ext {
        let hi = (r.s7 >> 8) as u64 | ((r.s8 & 0xFF) as u64) << 8 | ((r.s8 >> 8) as u64) << 16;
        let n = r.sc as u32;
        Ok((lo | hi << 24, if n == 0 { 65536 } else { n }))
    } else {
        if r.dev & 0x40 == 0 {
            return Err(Why::Chs);
        }
        let n = (r.sc & 0xFF) as u32;
        Ok((lo | ((r.dev & 0x0F) as u64) << 24, if n == 0 { 256 } else { n }))
    }
}

/// What device 1 does with a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// 256 words of [`identify_word`], data-in.
    Identify,
    Read { lba: u32, n: u32 },
    Write { lba: u32, n: u32 },
    /// Done at once, GOOD (SET FEATURES, FLUSH CACHE: every write command
    /// has closed its CMD25 and waited for the card before its GOOD).
    Good,
    /// Done at once with ERR and this ERROR byte, nothing transferred.
    Fail(u8, Why),
}

/// The plan of device-1 command `r.cmd` over a card of `cap` sectors.
pub fn plan(r: &Regs, cap: u32) -> Op {
    let cmd = r.cmd as u8;
    let (rw, ext) = match cmd {
        ATA_READ_SECTORS => (Some(false), false),
        ATA_READ_SECTORS_EXT => (Some(false), true),
        ATA_WRITE_SECTORS => (Some(true), false),
        ATA_WRITE_SECTORS_EXT => (Some(true), true),
        ATA_IDENTIFY => return Op::Identify,
        ATA_SET_FEATURES | ATA_FLUSH | ATA_FLUSH_EXT | ATA_INIT_PARAMS => return Op::Good,
        _ => return Op::Fail(ERR_ABRT, Why::BadCmd),
    };
    let w = rw.unwrap_or(false);
    let (lba, n) = match ata_range(r, ext) {
        Ok(v) => v,
        Err(y) => return Op::Fail(ERR_ABRT, y),
    };
    if lba + n as u64 > cap as u64 {
        return Op::Fail(ERR_IDNF, Why::Range);
    }
    let lba = lba as u32;
    // one CMD25 a command: CMD25's block count is 16 bits (LBA48's 0 =
    // 65536 sectors is refused; KOS g1ata never sends it, netgd-recv writes
    // at most 128)
    if w && n > 0xFFFF {
        return Op::Fail(ERR_ABRT, Why::BadCmd);
    }
    if w {
        Op::Write { lba, n }
    } else {
        Op::Read { lba, n }
    }
}

const fn ata_str(s: &[u8], i: usize, base: usize, words: usize) -> Option<u16> {
    if i < base || i >= base + words {
        return None;
    }
    let k = (i - base) * 2;
    let a = if k < s.len() { s[k] } else { b' ' };
    let b = if k + 1 < s.len() { s[k + 1] } else { b' ' };
    Some((a as u16) << 8 | b as u16)
}

/// IDENTIFY DEVICE word `i` (0..256) for a card of `sectors` sectors:
/// a fixed disk, LBA (no DMA: device 1 is PIO only), LBA48, the card's
/// size; NetGD's own strings (serial "NETGD-SD", firmware "b4-sdw", model
/// "NetGD SD"). Word 255 is the integrity word (signature 0xA5 + checksum).
pub const fn identify_word(i: usize, sectors: u32) -> u16 {
    if i == 255 {
        let mut sum: u32 = 0;
        let mut k = 0;
        while k < 255 {
            sum = identify_sum(sum, identify_word(k, sectors));
            k += 1;
        }
        return identify_integrity(sum);
    }
    identify_word_raw(i, sectors)
}
/// The byte sum of IDENTIFY words, word by word (for word 255).
pub const fn identify_sum(sum: u32, w: u16) -> u32 {
    sum + (w & 0xFF) as u32 + (w >> 8) as u32
}
/// Word 255 from the byte sum of words 0..255: signature 0xA5, and a
/// checksum byte that makes all 512 bytes sum to 0 mod 256.
pub const fn identify_integrity(sum: u32) -> u16 {
    ((0u32.wrapping_sub(sum + 0xA5) & 0xFF) as u16) << 8 | 0xA5
}
/// [`identify_word`] for words 0..255 (255 itself: 0; the firmware sums the
/// words as it makes them and ends with [`identify_integrity`]).
pub const fn identify_word_raw(i: usize, sectors: u32) -> u16 {
    if let Some(w) = ata_str(b"NETGD-SD", i, 10, 10) {
        return w;
    }
    if let Some(w) = ata_str(b"b4-sdw", i, 23, 4) {
        return w;
    }
    if let Some(w) = ata_str(b"NetGD SD", i, 27, 20) {
        return w;
    }
    let l28 = if sectors < LBA28_MAX { sectors } else { LBA28_MAX - 1 };
    let cyl = {
        let c = sectors / (16 * 63);
        if c > 16383 {
            16383
        } else if c == 0 {
            1
        } else {
            c
        }
    };
    match i {
        0 => 0x0040,
        1 => cyl as u16,
        3 => 16,
        6 => 63,
        // no READ / WRITE MULTIPLE
        47 => 0x8000,
        // LBA; bit 8 (DMA) clear
        49 => 0x0200,
        // words 64..70 and 88 valid
        53 => 0x0006,
        60 => l28 as u16,
        61 => (l28 >> 16) as u16,
        // PIO 3 and 4
        64 => 0x0003,
        // ATA-4 .. ATA-6
        80 => 0x0070,
        // LBA48 supported (83 bit 10), enabled (86 bit 10); bit 14 set /
        // bit 15 clear make 82..84 / 85..87 valid
        83 => 0x4400,
        84 => 0x4000,
        86 => 0x0400,
        87 => 0x4000,
        100 => sectors as u16,
        101 => (sectors >> 16) as u16,
        _ => 0,
    }
}

// ---- the allow list -----------------------------------------------------------------------------

/// The fixed part of the allow list, from the card and its volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixed {
    /// The card's sectors.
    pub cap: u32,
    /// The volume's first sector (its boot sector); everything below (the
    /// MBR, the gap) is refused.
    pub part_lba: u32,
    /// The backup boot sector's offset in the volume (`BPB_BkBootSec`, 0 =
    /// none). FSInfo (`BPB_FSInfo`) stays writable.
    pub bk_boot: u16,
    /// The volume's end (exclusive: `BPB_TotSec32` from `part_lba`); writes
    /// past it are refused.
    pub vol_end: u32,
}

/// The protected runs, as pairs `(lba, sectors)` in a caller's `u32` table
/// (b4 reuses `NETGD.BIT`'s per-sector CRC table, dead after the PS load).
pub struct Prot<'a> {
    t: &'a mut [u32],
    n: usize,
}

impl<'a> Prot<'a> {
    pub fn new(t: &'a mut [u32]) -> Prot<'a> {
        Prot { t, n: 0 }
    }
    /// The table as an earlier [`Prot`] left it (`n` runs; clamped).
    pub fn with(t: &'a mut [u32], n: usize) -> Prot<'a> {
        let n = n.min(t.len() / 2);
        Prot { t, n }
    }
    /// Runs held.
    pub fn len(&self) -> usize {
        self.n
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    /// Room for this many runs.
    pub fn cap(&self) -> usize {
        self.t.len() / 2
    }
    pub fn run(&self, i: usize) -> (u32, u32) {
        (self.t[2 * i], self.t[2 * i + 1])
    }
    /// Add `[lba, lba + n)`; joined to the last run when it follows it.
    /// Err(ProtFull): no room.
    pub fn add(&mut self, lba: u32, n: u32) -> Result<(), Why> {
        if n == 0 {
            return Ok(());
        }
        if self.n > 0 {
            let (l, c) = self.run(self.n - 1);
            if l as u64 + c as u64 == lba as u64 {
                self.t[2 * (self.n - 1) + 1] = c + n;
                return Ok(());
            }
        }
        if self.n >= self.cap() {
            return Err(Why::ProtFull);
        }
        self.t[2 * self.n] = lba;
        self.t[2 * self.n + 1] = n;
        self.n += 1;
        Ok(())
    }
    /// The runs of a file's cluster chain: `size` bytes from cluster
    /// `first` (`next`: the FAT entry of a cluster, None on a read error).
    /// An empty file adds nothing. A chain that ends early, leaves the data
    /// area or loops is `ProtIo` (ARM refused: the card is not what the boot
    /// read).
    pub fn add_chain(&mut self, vol: &Vol, first: u32, size: u32, next: &mut dyn FnMut(u32) -> Option<u32>) -> Result<(), Why> {
        if size == 0 {
            return Ok(());
        }
        let cb = vol.spc as u64 * 512;
        if cb == 0 {
            return Err(Why::ProtIo);
        }
        let need = (size as u64).div_ceil(cb);
        if need > vol.clusters as u64 {
            return Err(Why::ProtIo);
        }
        let mut c = first;
        let mut run: Option<(u32, u32)> = None;
        let mut k = 0u64;
        while k < need {
            let lba = vol.cluster_lba(c).ok_or(Why::ProtIo)?;
            run = match run {
                Some((l, n)) if l as u64 + n as u64 == lba as u64 => Some((l, n + vol.spc)),
                Some((l, n)) => {
                    self.add(l, n)?;
                    Some((lba, vol.spc))
                }
                None => Some((lba, vol.spc)),
            };
            k += 1;
            if k < need {
                c = next(c).ok_or(Why::ProtIo)?;
            }
        }
        if let Some((l, n)) = run {
            self.add(l, n)?;
        }
        Ok(())
    }
    /// Does `[lba, lba + n)` touch a run?
    pub fn hits(&self, lba: u32, n: u32) -> bool {
        let (a, b) = (lba as u64, lba as u64 + n as u64);
        (0..self.n).any(|i| {
            let (l, c) = self.run(i);
            (l as u64) < b && a < l as u64 + c as u64
        })
    }
}

/// May `[lba, lba + n)` be written? (A read is never refused inside the
/// card.)
pub fn write_ok(f: &Fixed, p: &Prot, lba: u32, n: u32) -> Result<(), Why> {
    let end = lba as u64 + n as u64;
    if n == 0 || end > f.cap as u64 {
        return Err(Why::Range);
    }
    let hit = |l: u64| (lba as u64) <= l && l < end;
    if (lba as u64) < f.part_lba as u64
        || hit(f.part_lba as u64)
        || (f.bk_boot != 0 && hit(f.part_lba as u64 + f.bk_boot as u64))
        || end > f.vol_end as u64
        || p.hits(lba, n)
    {
        return Err(Why::Protected);
    }
    Ok(())
}

// ---- the session --------------------------------------------------------------------------------

/// The write session (one per boot, b4's RAM). Device 1 answers only while
/// [`Sess::armed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sess {
    pub armed: bool,
    /// The last refusal (INFO byte 6).
    pub why: Why,
    /// How the last session ended (INFO byte 7).
    pub end: End,
    /// Sessions armed this boot.
    pub n_arm: u16,
    t_last: u32,
    timeout: u32,
    /// Write commands done / their sectors; read sectors; refused commands
    /// and the first refused LBA; card errors.
    pub wr_cmds: u32,
    pub wr_sectors: u32,
    pub rd_sectors: u32,
    pub refused: u32,
    pub first_refused: u32,
    pub io_err: u32,
    /// VERIFY's running CRC state and where the last one ended (the next
    /// sector, None: not on a sector boundary / none yet).
    vstate: u32,
    vnext: Option<u32>,
}

impl Sess {
    pub const fn new() -> Sess {
        Sess {
            armed: false,
            why: Why::None,
            end: End::None,
            n_arm: 0,
            t_last: 0,
            timeout: 0,
            wr_cmds: 0,
            wr_sectors: 0,
            rd_sectors: 0,
            refused: 0,
            first_refused: 0,
            io_err: 0,
            vstate: crate::b1::CRC_INIT,
            vnext: None,
        }
    }
    fn fail(&mut self, w: Why) -> Result<(), Why> {
        self.why = w;
        Err(w)
    }
    /// ARM at `now` (ms). `card`: a card is in and mounted; `prot`: the
    /// allow list was built. Counters start again; an armed session is
    /// armed again (its timeout restarts).
    pub fn arm(&mut self, now: u32, timeout_s: u16, card: bool, prot: Result<(), Why>) -> Result<(), Why> {
        if !card {
            self.disarm(End::Disarm);
            return self.fail(Why::NoCard);
        }
        if let Err(w) = prot {
            self.disarm(End::Disarm);
            return self.fail(w);
        }
        if !self.armed {
            self.n_arm = self.n_arm.saturating_add(1);
            self.wr_cmds = 0;
            self.wr_sectors = 0;
            self.rd_sectors = 0;
            self.refused = 0;
            self.first_refused = 0;
            self.io_err = 0;
        }
        self.armed = true;
        self.why = Why::None;
        self.end = End::None;
        self.t_last = now;
        self.timeout = timeout_ms(timeout_s);
        self.vstate = crate::b1::CRC_INIT;
        self.vnext = None;
        Ok(())
    }
    /// End the session (any state; an unarmed one keeps its old end).
    pub fn disarm(&mut self, e: End) {
        if self.armed {
            self.end = e;
        }
        self.armed = false;
        self.vnext = None;
    }
    /// Device-1 or `E0` traffic at `now`.
    pub fn touch(&mut self, now: u32) {
        self.t_last = now;
    }
    /// The idle timeout ran out at `now`: the session is ended (true once).
    pub fn timed_out(&mut self, now: u32) -> bool {
        if self.armed && now.wrapping_sub(self.t_last) > self.timeout {
            self.disarm(End::Timeout);
            return true;
        }
        false
    }
    /// A write command `[lba, lba + n)`: Ok = go (then [`Sess::write_done`]).
    pub fn write(&mut self, f: &Fixed, p: &Prot, lba: u32, n: u32) -> Result<(), Why> {
        if !self.armed {
            return self.fail(Why::NotArmed);
        }
        if let Err(w) = write_ok(f, p, lba, n) {
            if self.refused == 0 {
                self.first_refused = lba;
            }
            self.refused = self.refused.saturating_add(1);
            return self.fail(w);
        }
        Ok(())
    }
    /// After a write command: `done` sectors reached the card (CMD25 closed
    /// with CMD12 and the card's busy), `ok` = no card error.
    pub fn write_done(&mut self, done: u32, ok: bool) {
        self.wr_cmds = self.wr_cmds.saturating_add(1);
        self.wr_sectors = self.wr_sectors.saturating_add(done);
        if !ok {
            self.io_err = self.io_err.saturating_add(1);
            self.why = Why::Io;
        }
        // a write may change a range a chained VERIFY has covered
        self.vnext = None;
    }
    pub fn read_done(&mut self, n: u32, ok: bool) {
        self.rd_sectors = self.rd_sectors.saturating_add(n);
        if !ok {
            self.io_err = self.io_err.saturating_add(1);
            self.why = Why::Io;
        }
    }
    /// VERIFY of `bytes` from `lba` on a card of `cap` sectors: Ok = the CRC
    /// state to start from (feed the bytes, then [`Sess::verify_done`]).
    pub fn verify(&mut self, lba: u32, bytes: u32, cont: bool, cap: u32) -> Result<u32, Why> {
        if !self.armed {
            self.fail(Why::NotArmed)?;
        }
        if bytes == 0 || bytes > VERIFY_MAX {
            self.fail(Why::VerifyLen)?;
        }
        if lba as u64 + (bytes as u64).div_ceil(512) > cap as u64 {
            self.fail(Why::Range)?;
        }
        if cont && self.vnext != Some(lba) {
            self.vnext = None;
            self.fail(Why::VerifyCont)?;
        }
        self.vnext = None;
        Ok(if cont { self.vstate } else { crate::b1::CRC_INIT })
    }
    /// VERIFY's end: `state` after its bytes (None: a card error). The
    /// reply ([`verify_reply`]) carries the state and its CRC.
    pub fn verify_done(&mut self, lba: u32, bytes: u32, state: Option<u32>) {
        match state {
            Some(s) => {
                self.vstate = s;
                self.vnext = if bytes % 512 == 0 { Some(lba + bytes / 512) } else { None };
            }
            None => {
                self.io_err = self.io_err.saturating_add(1);
                self.why = Why::Io;
                self.vnext = None;
            }
        }
    }
    /// INFO's 48 bytes. `flags`: [`INFO_F_*`]; `f`: the fixed allow list
    /// (None: not built), `runs` the protected runs held. Layout: magic,
    /// proto, flags, why, end; u32 LE at 8: card sectors, partition start,
    /// volume end, write commands, sectors written, sectors read, refused
    /// commands, first refused LBA, card errors; 44: sessions armed, 45: runs,
    /// 46: seconds left before the timeout (u16 LE).
    pub fn info(&self, flags: u8, f: Option<&Fixed>, runs: u16, now: u32) -> [u8; INFO_LEN] {
        let mut o = [0u8; INFO_LEN];
        o[..4].copy_from_slice(&INFO_MAGIC);
        o[4] = INFO_PROTO;
        o[5] = flags | if self.armed { INFO_F_ARMED } else { 0 };
        o[6] = self.why as u8;
        o[7] = self.end as u8;
        let left = if self.armed { self.timeout.saturating_sub(now.wrapping_sub(self.t_last)) / 1000 } else { 0 };
        let (cap, part, vend) = f.map_or((0, 0, 0), |f| (f.cap, f.part_lba, f.vol_end));
        for (i, v) in [
            cap,
            part,
            vend,
            self.wr_cmds,
            self.wr_sectors,
            self.rd_sectors,
            self.refused,
            self.first_refused,
            self.io_err,
        ]
        .iter()
        .enumerate()
        {
            o[8 + 4 * i..12 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        o[44] = self.n_arm.min(0xFF) as u8;
        o[45] = runs.min(0xFF) as u8;
        o[46..48].copy_from_slice(&(left.min(0xFFFF) as u16).to_le_bytes());
        o
    }
}

impl Default for Sess {
    fn default() -> Self {
        Sess::new()
    }
}

/// INFO byte 5.
pub const INFO_F_ARMED: u8 = 0x01;
/// Card detect says a card is in.
pub const INFO_F_CARD: u8 = 0x02;

/// VERIFY's reply: "NGSV", the CRC (finished), the raw state (to go on
/// from), the bytes read.
pub fn verify_reply(state: u32, bytes: u32) -> [u8; VERIFY_LEN] {
    let mut o = [0u8; VERIFY_LEN];
    o[..4].copy_from_slice(&VERIFY_MAGIC);
    o[4..8].copy_from_slice(&crate::b1::crc32_finish(state).to_le_bytes());
    o[8..12].copy_from_slice(&state.to_le_bytes());
    o[12..16].copy_from_slice(&bytes.to_le_bytes());
    o
}

/// The `PF b4 sdw` rate: KB/s of `bytes` in `us` (0 us: 0).
pub const fn kbps(bytes: u64, us: u32) -> u32 {
    if us == 0 {
        return 0;
    }
    let v = bytes * 1_000_000 / 1024 / us as u64;
    if v > u32::MAX as u64 {
        u32::MAX
    } else {
        v as u32
    }
}

/// The write loop's DRQ for block `k` (0-based) of `n`: the next block's
/// DRQ goes up as soon as block `k` is whole in the FIFO (the FIFO holds two
/// blocks), before block `k` goes to the card.
pub const fn drq_next(k: u32, n: u32) -> bool {
    k + 1 < n
}
