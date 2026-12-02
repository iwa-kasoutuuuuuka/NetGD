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
