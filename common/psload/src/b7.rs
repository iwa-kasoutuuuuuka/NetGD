//! B7: the sector window read by multi-block card reads (CMD18), as pure
//! logic. B4..B6 fill the window with one CMD17 per 512-byte block (4 a
//! 2048-byte sector, 5 a 2352-byte one plus a copy through a block buffer);
//! the per-command overhead, not the 4-bit bus at 12 MHz, is what bounds a
//! big DMA read (HW §41.1: 99 sectors in 469 ms, ~430 KB/s, against stock's
//! 2,279 KiB/s for 16-sector PIO reads, LOG R124). B7 gathers the bytes with
//! as few multi-block reads as the file's extents allow:
//!
//! - a run that starts on a block boundary goes straight into the
//!   destination (whole blocks; the destination offset a multiple of 4: the
//!   DMAC moves words), as many blocks as the extent holds;
//! - anything else (a 2352 / 2336 track's user data starts 16 / 24 / 8 bytes
//!   into the stored sector; a tail shorter than a block) is read into the
//!   scratch buffer (whole blocks covering it, at most the scratch's size)
//!   and copied.
//!
//! A 2048-byte sector of a 2352-byte GDI track is then one CMD18 of 5 blocks
//! (was 5 CMD17), a run of 2048-byte sectors in one extent one CMD18 for all
//! of them (was 4 CMD17 each). The firmware's [`Card`] does the reads
//! (`hsmci::read_blocks_dma_raw`, CMD17 for one block) and falls back to the
//! old per-block path when one fails; host tests check the bytes against a
//! simulated card with fragmented files.

/// The firmware's card as [`gather`] needs it.
pub trait Card {
    /// The card block holding byte `file_off` of the mapped file, the byte's
    /// offset in it, and the blocks contiguous from there in the file's
    /// extent (`fat::locate`). None: past the file / not mapped.
    fn locate(&mut self, file_off: u32) -> Option<(u32, u32, u32)>;
    /// `dst.len() / 512` blocks (whole, at least 1) from card block `lba`.
    /// False: the read failed.
    fn read(&mut self, lba: u32, dst: &mut [u8]) -> bool;
}

/// Why [`gather`] stopped short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatherErr {
    /// `locate` found no block (past the file, unmapped).
    Locate,
    /// A card read failed.
    Read,
    /// The caller's buffers break the contract (scratch < 1 block or not a
    /// multiple of 512, destination offset not a multiple of 4).
    Args,
}

/// The most blocks one read takes (the DMAC's BTSIZE allows 511; the window
/// is 5 sectors = 20 blocks).
pub const MAX_RUN_BLOCKS: u32 = 64;

/// One step of a gather from byte `pos` of the file with `rest` bytes still
/// wanted: `(blocks, direct)`. `a` = `pos % 512`, `avail` = blocks
/// contiguous from `pos`'s block in its extent, `dst_off` = bytes of the
/// destination already filled, `scratch_blocks` = the scratch's size.
/// Direct (into the destination): `a` 0, at least one whole block wanted,
/// the destination offset word-aligned; the whole blocks wanted, up to the
/// extent and [`MAX_RUN_BLOCKS`]. Else through the scratch: the blocks
/// covering `a .. a + rest`, up to the extent and the scratch.
pub const fn step(a: u32, rest: u32, avail: u32, dst_off: u32, scratch_blocks: u32) -> (u32, bool) {
    let lim = if avail < MAX_RUN_BLOCKS { avail } else { MAX_RUN_BLOCKS };
    if a == 0 && rest >= 512 && dst_off % 4 == 0 {
        let n = rest / 512;
        return (if n < lim { n } else { lim }, true);
    }
    let need = (a + rest + 511) / 512;
    let lim = if lim < scratch_blocks { lim } else { scratch_blocks };
    (if need < lim { need } else { lim }, false)
}

/// Bytes `at .. at + dst.len()` of the mapped file into `dst` (whose first
/// byte the DMAC can write a word to: the caller aligns it to 4). Ok: the
/// number of card reads it took.
pub fn gather<C: Card>(c: &mut C, at: u32, dst: &mut [u8], scratch: &mut [u8]) -> Result<u32, GatherErr> {
    let sb = (scratch.len() / 512) as u32;
    if sb == 0 || scratch.len() % 512 != 0 {
        return Err(GatherErr::Args);
    }
    let len = dst.len() as u32;
    let mut o = 0u32;
    let mut nrd = 0u32;
    while o < len {
        let pos = at.checked_add(o).ok_or(GatherErr::Locate)?;
        let (lba, a, avail) = c.locate(pos).ok_or(GatherErr::Locate)?;
        if avail == 0 || a >= 512 {
            return Err(GatherErr::Locate);
        }
        let rest = len - o;
        let (nb, direct) = step(a, rest, avail, o, sb);
        if nb == 0 {
            return Err(GatherErr::Args);
        }
        nrd += 1;
        if direct {
            let n = nb * 512;
            if !c.read(lba, &mut dst[o as usize..(o + n) as usize]) {
                return Err(GatherErr::Read);
            }
            o += n;
        } else {
            let buf = &mut scratch[..(nb * 512) as usize];
            if !c.read(lba, buf) {
                return Err(GatherErr::Read);
            }
            let take = (nb * 512 - a).min(rest);
            dst[o as usize..(o + take) as usize].copy_from_slice(&buf[a as usize..(a + take) as usize]);
            o += take;
        }
    }
    Ok(nrd)
}

/// Sectors of a window load [`gather`] may take in one call from sector
/// `k` of track (stored sector size `ss`, user data at `user_off` in it,
/// `left` sectors of the track from `k` on), `want` still to load: a
/// 2048-byte track's user data is contiguous in the file, so all of them;
/// any other one sector (its 2048 bytes are not next to the following
/// sector's).
pub const fn sectors_per_gather(ss: u32, user_off: u32, left: u32, want: u32) -> u32 {
    let n = if ss == 2048 && user_off == 0 { want } else { 1 };
    if n < left {
        n
    } else {
        left
    }
}

/// The scratch buffer: one 2352-byte sector's user data starts at most 511
/// bytes into a block and spans 2048 bytes, so 5 blocks cover it in one
/// read.
pub const SCRATCH_BLOCKS: u32 = 5;
const _: () = assert!((511 + 2048 + 511) / 512 <= SCRATCH_BLOCKS);

// ---- b7v1: raw sectors batched in the window --------------------------------------------------
//
// HW 2026-12-02 (b7-1, MvC2's 2352-byte HD track): one CMD18 + CMD12 per
// 2352-byte sector reached ~120 ms a sector late in the run (25 sectors in
// ~3 s, the host gave up), against ~4.7 ms a sector for b6v7's CMD17s. b7v1
// takes several raw sectors a read (fewer CMD18 / CMD12 pairs), straight
// into the free part of the window, and moves the user data down in place;
// the firmware also times every gather and goes back to CMD17 for good when
// one is slow (`b4_card.rs`).

/// Card blocks covering the user data of `k` (>= 1) consecutive stored
/// sectors of `ss` bytes whose first user byte is `a` bytes into its block:
/// from that block to the end of the last sector's 2048 user bytes.
pub const fn raw_blocks(a: u32, ss: u32, k: u32) -> u32 {
    (a + (k - 1) * ss + 2048 + 511) / 512
}

/// The most sectors (at most `k_max`) one read of at most `room` blocks
/// covers ([`raw_blocks`]); 0 when not even one fits.
pub const fn raw_fit(a: u32, ss: u32, room: u32, k_max: u32) -> u32 {
    let mut k = 0;
    while k < k_max && raw_blocks(a, ss, k + 1) <= room {
        k += 1;
    }
    k
}

/// Up to `k` (>= 1) consecutive sectors of a track with stored sectors of
/// `ss` bytes, the first one's user data at byte `at` of the mapped file,
/// into `dst` (`dst.len()` bytes free from a word-aligned start, a multiple
/// of 512; sector `j` of the result at `j * 2048`). Ok((reads, sectors)):
/// sectors >= 1 loaded.
///
/// `ss` 2048: [`gather`] of `k` * 2048 bytes (user data contiguous).
/// Else, when 2 or more sectors fit in one read (the extent, `dst`,
/// [`MAX_RUN_BLOCKS`]): one read of their [`raw_blocks`] into `dst`, then
/// each sector's 2048 bytes moved down to `j * 2048` (a source never lies
/// below its destination, nor below a later sector's: in order, in place).
/// Otherwise one sector by [`gather`] (through the scratch).
pub fn gather_sectors<C: Card>(
    c: &mut C,
    at: u32,
    ss: u32,
    k: u32,
    dst: &mut [u8],
    scratch: &mut [u8],
) -> Result<(u32, u32), GatherErr> {
    if k == 0 || dst.len() % 512 != 0 || dst.len() < 2048 {
        return Err(GatherErr::Args);
    }
    if ss == 2048 {
        let k = k.min(dst.len() as u32 / 2048);
        let n = gather(c, at, &mut dst[..(k * 2048) as usize], scratch)?;
        return Ok((n, k));
    }
    if ss < 2048 {
        return Err(GatherErr::Args);
    }
    let (lba, a, avail) = c.locate(at).ok_or(GatherErr::Locate)?;
    if avail == 0 || a >= 512 {
        return Err(GatherErr::Locate);
    }
    let room = (dst.len() as u32 / 512).min(avail).min(MAX_RUN_BLOCKS);
    let kk = raw_fit(a, ss, room, k);
    if kk < 2 {
        let n = gather(c, at, &mut dst[..2048], scratch)?;
        return Ok((n, 1));
    }
    let nb = raw_blocks(a, ss, kk);
    if !c.read(lba, &mut dst[..(nb * 512) as usize]) {
        return Err(GatherErr::Read);
    }
    for j in 0..kk {
        let s = (a + j * ss) as usize;
        dst.copy_within(s..s + 2048, (j * 2048) as usize);
    }
    Ok((1, kk))
}

/// b7v1's guard: a gather of `k` sectors that took longer than this is no
/// faster than CMD17 (b6v7: ~4.7 ms a 2352-byte sector, push included), and
/// the firmware reads by CMD17 from then on (until the next power-on).
pub const GUARD_US_BASE: u32 = 4_000;
pub const GUARD_US_PER_SECTOR: u32 = 4_000;
pub const fn gather_slow(us: u32, k: u32) -> bool {
    us > GUARD_US_BASE + GUARD_US_PER_SECTOR * k
}
/// R213: the card's share of a gather that took `us`, `map_us` of which went
/// to refilling a fragmented file's map (FAT reads, `fatmap::extent::
/// ChainMap`): the guard judges the multi-block reads, not the FAT walk
/// (one refill of a 1 GB track is ~4 FAT sectors, more on 4 KB clusters,
/// and must not turn gathers off for good).
pub const fn gather_card_us(us: u32, map_us: u32) -> u32 {
    us.saturating_sub(map_us)
}

// ---- b7v5: the read's CRC off the critical path -------------------------------------------------

/// b7v5: the DMA read's CRC-32 (`run6e::crc_word`, zlib's) by a 256-entry
/// table. HW b7v2 (MvC2, `PF b4 r`): a full chunk (4,080 words) took
/// ~13.5 ms, of which SD 2.9, push 0.7, host drain 0.65 and ~9 ms nothing
/// measured; the bit-wise `crc_word` (16 rounds a word, a call each, flash
/// wait states: ~210 cycles a word at 96 MHz) is that ~9 ms, ~2.2 us a
/// word, also on 1-sector reads (1,024 words: 3.57 ms = SD 0.78 + ~2.3 +
/// the rest). Same value as `crc_word`, word by word (low byte first).
pub const CRC_TAB: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};
/// `crc` (running, not inverted: start `run6e::CRC_INIT`) over `ws`, low
/// byte of each word first: `ws.iter().fold(crc, run6e::crc_word)`.
#[inline]
pub fn crc_words(crc: u32, ws: &[u16]) -> u32 {
    let mut c = crc;
    for &w in ws {
        c = CRC_TAB[((c ^ w as u32) & 0xFF) as usize] ^ c >> 8;
        c = CRC_TAB[((c ^ (w >> 8) as u32) & 0xFF) as usize] ^ c >> 8;
    }
    c
}
/// Words of the CRC done between two FIFO level reads while the host drains
/// a chunk (b7v5: the CRC overlaps the drain instead of delaying the next
/// chunk's SD read; ~250 words is well under 0.1 ms with the table).
pub const CRC_SLICE: u32 = 256;
/// The next slice of a chunk of `n` words whose CRC has reached `pos`:
/// `pos .. end`, empty when done.
pub const fn crc_slice(pos: u32, n: u32) -> (u32, u32) {
    let e = pos.saturating_add(CRC_SLICE);
    (pos, if e < n { e } else if pos < n { n } else { pos })
}

/// b7v5 throughput accounting (`PF b4 rt` / `PF b4 tp`): one DMA read's us
/// split (total from the take to DMA off; SD; SMC + DMAC pushes; the waits
/// for the host to drain each chunk (the CRC slices inside them included);
/// all CRC; the CRC outside those waits (on the critical path)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Split {
    pub bytes: u32,
    pub us: u32,
    pub sd: u32,
    pub push: u32,
    pub wait: u32,
    pub crc: u32,
    pub crc_out: u32,
}
impl Split {
    /// What is left: the FPGA register traffic, arming, the first chunk's
    /// set-up (saturating: the parts are measured separately).
    pub const fn other(&self) -> u32 {
        self.us.saturating_sub(self.sd).saturating_sub(self.push).saturating_sub(self.wait).saturating_sub(self.crc_out)
    }
}
/// KiB/s of `bytes` in `us` (0 if no time).
pub const fn kibps(bytes: u32, us: u32) -> u32 {
    if us == 0 {
        0
    } else {
        (bytes as u64 * 1_000_000 / 1024 / us as u64) as u32
    }
}
/// Reads at least this many sectors are "big" (`PF b4 rt` per read and the
/// `PF b4 tp` sums; the small ones are counted only): a load, not a poll.
pub const TP_BIG: u32 = 16;
/// The run's sums for `PF b4 tp`: completed DMA reads (all, big), and the
/// big ones' totals and best / worst KiB/s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tp {
    pub n: u32,
    pub big: u32,
    pub sum: Split,
    pub best: u32,
    pub worst: u32,
}
impl Tp {
    pub const fn new() -> Self {
        Tp { n: 0, big: 0, sum: Split { bytes: 0, us: 0, sd: 0, push: 0, wait: 0, crc: 0, crc_out: 0 }, best: 0, worst: 0 }
    }
    /// A completed read of `cnt` sectors. True: big (log it).
    pub fn add(&mut self, cnt: u32, s: &Split) -> bool {
        self.n = self.n.saturating_add(1);
        if cnt < TP_BIG {
            return false;
        }
        self.big = self.big.saturating_add(1);
        let a = &mut self.sum;
        a.bytes = a.bytes.saturating_add(s.bytes);
        a.us = a.us.saturating_add(s.us);
        a.sd = a.sd.saturating_add(s.sd);
        a.push = a.push.saturating_add(s.push);
        a.wait = a.wait.saturating_add(s.wait);
        a.crc = a.crc.saturating_add(s.crc);
        a.crc_out = a.crc_out.saturating_add(s.crc_out);
        let k = kibps(s.bytes, s.us);
        if self.big == 1 {
            self.best = k;
            self.worst = k;
        } else {
            self.best = self.best.max(k);
            self.worst = self.worst.min(k);
        }
        true
    }
}

// ---- R223 (B8 read speed): the next chunk's SD read under the host's drain ----------------------

/// R223: how a DMA read's chunks are pipelined (`NETGD_B8_RD` at build
/// time). HW b7v6 (24 MHz, Crazy Taxi, 32-sector reads, `PF b4 rt`): a read
/// is 33.3 ms = SD 16.4 + push 5.6 + drain wait 5.9 + CRC outside the wait
/// 5.2, one after the other, per chunk (4,080 words): SD 1.82 ms, push
/// 0.62, wait 0.66, CRC out 0.58. The window is free once its chunk is in
/// the FPGA's FIFO, so the next chunk's CMD18 can run while the host drains
/// (the wait then costs nothing; the CRC has to be done before the window
/// is read again).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rd {
    /// b7v5 / b7v6's path: SD, push, arm, drain (the table CRC in slices in
    /// the drain wait), DMA off, the next chunk's SD read.
    V6,
    /// The next chunk's window is read right after the arming; the CRC of a
    /// chunk that has a successor runs while the DMAC pushes it (the last
    /// chunk's as in `V6`). Same CRC value.
    V7,
    /// `V7` without the DMA read's CRC (it only feeds the RTT lines `PF b4
    /// x` / `PF b4 r`: they then show 0).
    V7n,
}
const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
impl Rd {
    /// The default since 2026-12-05 (LOG R235/R236: H1-H5 of
    /// `docs/research/read-mode-default.md` passed on hardware with v7n).
    pub const DEFAULT: Rd = Rd::V7n;
    /// `NETGD_B8_RD`: unset / empty ([`Rd::DEFAULT`], v7n), `v6`, `v7`, `v7n`.
    /// None: anything else.
    pub const fn parse(v: Option<&str>) -> Option<Rd> {
        match v {
            None => Some(Rd::DEFAULT),
            Some(s) => {
                if str_eq(s, "") {
                    Some(Rd::DEFAULT)
                } else if str_eq(s, "v6") {
                    Some(Rd::V6)
                } else if str_eq(s, "v7") {
                    Some(Rd::V7)
                } else if str_eq(s, "v7n") {
                    Some(Rd::V7n)
                } else {
                    None
                }
            }
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Rd::V6 => "v6",
            Rd::V7 => "v7",
            Rd::V7n => "v7n",
        }
    }
    /// The next chunk's window is read while the host drains this one.
    pub const fn prefetch(self) -> bool {
        !matches!(self, Rd::V6)
    }
    /// The DMA read's CRC-32 is computed.
    pub const fn crc(self) -> bool {
        !matches!(self, Rd::V7n)
    }
}
/// The window (first sector relative to the read, sectors) of the chunk
/// after the one of `n` words at word `done` of a read of `nw` words, to be
/// read ahead. None: no read-ahead in this mode, or that chunk is the last.
pub const fn next_window(rd: Rd, done: u32, n: u32, nw: u32) -> Option<(u32, u32)> {
    let d2 = done + n;
    if !rd.prefetch() || d2 >= nw {
        return None;
    }
    let (s, _, ns) = crate::run6h::window(d2, crate::run6g::chunk_words(nw - d2));
    Some((s, ns))
}
/// Where the CRC of the chunk of `n` words at `done` is computed. True:
/// piece by piece while the DMAC pushes it (the window is read again as
/// soon as the chunk is armed); false: in the drain wait as b7v5 does (no
/// read-ahead follows), or not at all ([`Rd::crc`]).
pub const fn crc_in_push(rd: Rd, done: u32, n: u32, nw: u32) -> bool {
    rd.crc() && next_window(rd, done, n, nw).is_some()
}
/// `PF b4 rt`'s wait of one chunk: arming to empty (`dw` cycles) without
/// the read-ahead inside it (`pf` cycles; that time is in `sd`).
pub const fn wait_net(dw: u32, pf: u32) -> u32 {
    dw.saturating_sub(pf)
}

/// R225: [`next_window`] for a read that may be a CD_READ variant
/// (`crate::cdrd`, R224: raw / header / subheader / Form 2 / pregap; `var`).
/// A variant never reads ahead, whatever the build's mode: its chunks are
/// `cdrd::VCHUNK_WORDS` gathered into the window's head from one raw sector
/// at the window's tail, its last chunk ends in pad words, so the 2048-byte
/// window geometry here and a read-ahead into the window do not apply. Its
/// CRC (if [`Rd::crc`]) then runs in the drain wait over the data words.
pub const fn next_window_v(rd: Rd, var: bool, done: u32, n: u32, nw: u32) -> Option<(u32, u32)> {
    if var {
        return None;
    }
    next_window(rd, done, n, nw)
}
/// R225: [`crc_in_push`] for a read that may be a variant ([`next_window_v`]).
pub const fn crc_in_push_v(rd: Rd, var: bool, done: u32, n: u32, nw: u32) -> bool {
    rd.crc() && next_window_v(rd, var, done, n, nw).is_some()
}
