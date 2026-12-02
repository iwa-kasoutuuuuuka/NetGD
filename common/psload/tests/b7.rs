//! `psload::b7`: the window gather over a simulated card (files split into
//! extents at odd places), checked byte for byte against the file; the read
//! counts B7 is for; and B7's head rule for refused CD_READs.

use psload::b7::*;
use psload::run6h::{self as h, HAct, HTrk, HDISC0, HTRK0};

/// A card of `nblk` blocks whose bytes are a function of the block and the
/// offset, and one file laid over it as `ext` (lba, blocks) runs.
struct Sim {
    ext: Vec<(u32, u32)>,
    reads: Vec<(u32, usize)>,
    fail_at: Option<usize>,
}
fn card_byte(lba: u32, i: usize) -> u8 {
    (lba.wrapping_mul(131).wrapping_add(i as u32 * 7) ^ (i as u32 >> 3)) as u8
}
impl Sim {
    fn new(ext: Vec<(u32, u32)>) -> Self {
        Sim { ext, reads: Vec::new(), fail_at: None }
    }
    /// The file's byte `off` (what a gather must produce).
    fn file_byte(&self, off: u32) -> u8 {
        let mut base = 0u32;
        for &(lba, n) in &self.ext {
            if off < base + n * 512 {
                let r = off - base;
                return card_byte(lba + r / 512, (r % 512) as usize);
            }
            base += n * 512;
        }
        panic!("past the file");
    }
    fn size(&self) -> u32 {
        self.ext.iter().map(|e| e.1 * 512).sum()
    }
}
impl Card for Sim {
    fn locate(&mut self, file_off: u32) -> Option<(u32, u32, u32)> {
        let mut base = 0u32;
        for &(lba, n) in &self.ext {
            if file_off < base + n * 512 {
                let rel = (file_off - base) / 512;
                return Some((lba + rel, file_off % 512, n - rel));
            }
            base += n * 512;
        }
        None
    }
    fn read(&mut self, lba: u32, dst: &mut [u8]) -> bool {
        assert!(!dst.is_empty() && dst.len() % 512 == 0);
        // The read stays inside one extent (a CMD18 is one card run).
        assert!(self.ext.iter().any(|&(l, n)| lba >= l && lba + (dst.len() / 512) as u32 <= l + n), "read {lba} x{} crosses an extent", dst.len() / 512);
        self.reads.push((lba, dst.len() / 512));
        if self.fail_at == Some(self.reads.len()) {
            return false;
        }
        for (k, b) in dst.iter_mut().enumerate() {
            *b = card_byte(lba + (k / 512) as u32, k % 512);
        }
        true
    }
}

fn check(sim: &mut Sim, at: u32, len: usize) -> u32 {
    let mut dst = vec![0u8; len];
    let mut scratch = vec![0u8; (SCRATCH_BLOCKS * 512) as usize];
    let n = gather(sim, at, &mut dst, &mut scratch).expect("gather");
    for (i, &b) in dst.iter().enumerate() {
        assert_eq!(b, sim.file_byte(at + i as u32), "at {at} + {i}");
    }
    n
}

#[test]
fn aligned_runs_are_one_read_per_extent() {
    // One contiguous file: 4 sectors of 2048 bytes are one read of 16 blocks.
    let mut s = Sim::new(vec![(1000, 400)]);
    assert_eq!(check(&mut s, 0, 4 * 2048), 1);
    assert_eq!(s.reads, vec![(1000, 16)]);
    // Split by an extent boundary in the middle: two reads.
    let mut s = Sim::new(vec![(1000, 6), (5000, 400)]);
    assert_eq!(check(&mut s, 0, 4 * 2048), 2);
    assert_eq!(s.reads, vec![(1000, 6), (5000, 10)]);
}

#[test]
fn raw_sectors_are_one_read_each() {
    // A 2352-byte track: the 2048 bytes after the 16-byte header of each
    // sector, 5 blocks at most (were 5 CMD17 + copies).
    let mut s = Sim::new(vec![(2000, 1000)]);
    for k in 0..40u32 {
        s.reads.clear();
        let at = k * 2352 + 16;
        assert_eq!(check(&mut s, at, 2048), 1, "sector {k}");
        let (_, nb) = s.reads[0];
        assert!(nb as u32 <= SCRATCH_BLOCKS && nb >= 4);
    }
    // 2336 (Mode 2, user data at 8) and a CDI's track at an odd file offset.
    let mut s = Sim::new(vec![(3000, 1000)]);
    for k in 0..20u32 {
        assert!(check(&mut s, 777 + k * 2336 + 8, 2048) <= 2);
    }
}

#[test]
fn fragmented_files_any_offset() {
    // Extents of 1, 2, 3, 7, 1, 64, 5 ... blocks: every offset and length
    // still gives the file's bytes, and no read crosses an extent.
    let mut ext = Vec::new();
    let mut lba = 100u32;
    for (i, n) in [1u32, 2, 3, 7, 1, 64, 5, 1, 1, 9, 130, 2, 4].iter().enumerate() {
        ext.push((lba, *n));
        lba += n + 3 + i as u32;
    }
    let mut s = Sim::new(ext);
    let size = s.size();
    for at in (0..size - 2 * 2048).step_by(397) {
        for len in [1usize, 2, 511, 512, 513, 2048, 2 * 2048 + 4] {
            if at + len as u32 <= size {
                check(&mut s, at, len);
            }
        }
    }
    // Long aligned runs are capped at MAX_RUN_BLOCKS a read.
    let mut s = Sim::new(vec![(10, 1000)]);
    check(&mut s, 0, 100 * 512);
    assert_eq!(s.reads, vec![(10, MAX_RUN_BLOCKS as usize), (10 + MAX_RUN_BLOCKS, 100 - MAX_RUN_BLOCKS as usize)]);
}

#[test]
fn errors() {
    let mut s = Sim::new(vec![(10, 8)]);
    let mut dst = vec![0u8; 2048];
    let mut sc = vec![0u8; 2560];
    // Past the file.
    assert_eq!(gather(&mut s, 3 * 1024, &mut dst, &mut sc), Err(GatherErr::Locate));
    // A failed read.
    s.reads.clear();
    s.fail_at = Some(1);
    assert_eq!(gather(&mut s, 0, &mut dst, &mut sc), Err(GatherErr::Read));
    // A scratch smaller than a block.
    let mut tiny = vec![0u8; 100];
    assert_eq!(gather(&mut s, 0, &mut dst, &mut tiny), Err(GatherErr::Args));
}

#[test]
fn step_rules() {
    // Direct: aligned start, whole blocks, word-aligned destination.
    assert_eq!(step(0, 2048, 100, 0, 5), (4, true));
    assert_eq!(step(0, 2048, 3, 0, 5), (3, true));
    assert_eq!(step(0, 600, 100, 0, 5), (1, true));
    // Odd destination offset or a short tail: through the scratch.
    assert_eq!(step(0, 2048, 100, 2, 5), (4, false));
    assert_eq!(step(0, 100, 100, 0, 5), (1, false));
    // Unaligned start: covering blocks, capped by the scratch and the extent.
    assert_eq!(step(16, 2048, 100, 0, 5), (5, false));
    assert_eq!(step(16, 2048, 2, 0, 5), (2, false));
    assert_eq!(step(511, 4096, 100, 0, 5), (5, false));
}

#[test]
fn sectors_per_gather_rule() {
    assert_eq!(sectors_per_gather(2048, 0, 100, 5), 5);
    assert_eq!(sectors_per_gather(2048, 0, 3, 5), 3);
    assert_eq!(sectors_per_gather(2352, 16, 100, 5), 1);
    assert_eq!(sectors_per_gather(2336, 8, 100, 5), 1);
    assert_eq!(sectors_per_gather(2048, 0, 0, 5), 0);
}

/// B7: a CD_READ refused for its range (5/21/00) or its sector type
/// (5/64/00) moves the head to its start (stock R172 / R174).
#[test]
fn refused_read_moves_head() {
    let mut hd = HDISC0;
    hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: 0, count: 300, ..HTRK0 }).unwrap();
    hd.push(HTrk { no: 2, ctrl: 0, ss: 2352, lba: 450, count: 300, ..HTRK0 }).unwrap();
    hd.push(HTrk { no: 3, ctrl: 4, ss: 2048, lba: 45_000, count: 500, ..HTRK0 }).unwrap();
    let rd = |fad: u32, cnt: u32| {
        let mut p = [0u8; 12];
        p[0] = 0x30;
        p[1] = 0x20;
        p[2..5].copy_from_slice(&fad.to_be_bytes()[1..]);
        p[8..11].copy_from_slice(&cnt.to_be_bytes()[1..]);
        p
    };
    let v = h::eff_variant(0) | h::VH_GDEMU;
    for (fad, cnt, asc) in [(23_328u32, 1u32, h::ASC_RANGE), (600, 1, h::ASC_BAD_MODE), (45_640, 20, h::ASC_RANGE)] {
        let mut d = h::drv_new(h::eff_variant_hd(v, &hd));
        d.head = 150;
        let a = h::plan_h(&mut d, &hd, v, 0, h::PACKET, 0, 0, &rd(fad, cnt), 0);
        assert!(matches!(a, HAct::E2(h::Act::Done { .. })), "{a:?}");
        assert_eq!((d.sense[1], d.head), (asc, fad));
    }
    // A count of 0: GOOD, the head stays.
    let mut d = h::drv_new(h::eff_variant_hd(v, &hd));
    d.head = 150;
    h::plan_h(&mut d, &hd, v, 0, h::PACKET, 0, 0, &rd(23_328, 0), 0);
    assert_eq!(d.head, 150);
}
