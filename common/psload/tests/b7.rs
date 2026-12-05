//! `psload::b7`: the window gather over a simulated card (files split into
//! extents at odd places), checked byte for byte against the file; the read
//! counts B7 is for; and B7's head rule for refused CD_READs.

use psload::b7::*;
use psload::run6h::{self as h, hdisc_cdi, HAct, HTrk, HDISC0, HTRK0};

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

// ---- b7v1: raw sectors batched in the window ----

/// Loads sectors `first .. first + want` of a track (stored `ss`, user data
/// at `uo`, the track at file byte `base`) the way `b4_card::win_load` does:
/// into a window of `win` sectors, `have` already there, by
/// `gather_sectors`; checks every byte and returns the reads.
fn load_window(sim: &mut Sim, base: u32, ss: u32, uo: u32, first: u32, have: u32, want: u32, win: u32) -> u32 {
    let mut w = vec![0xEEu8; (win * 2048) as usize];
    let mut sc = vec![0u8; (SCRATCH_BLOCKS * 512) as usize];
    let mut got = have;
    let mut nrd = 0;
    while got < have + want {
        let at = base + (first + got - have) * ss + uo;
        let (n, k) = gather_sectors(sim, at, ss, have + want - got, &mut w[(got * 2048) as usize..], &mut sc).expect("gather_sectors");
        assert!(k >= 1 && got + k <= have + want);
        got += k;
        nrd += n;
    }
    for j in 0..want {
        let at = base + (first + j) * ss + uo;
        for i in 0..2048u32 {
            assert_eq!(w[((have + j) * 2048 + i) as usize], sim.file_byte(at + i), "sector {} byte {i}", first + j);
        }
    }
    // What was there before stays.
    assert!(w[..(have * 2048) as usize].iter().all(|&b| b == 0xEE));
    nrd
}

#[test]
fn raw_blocks_and_fit() {
    // 2352 Mode 1, aligned start: 4 blocks for one sector (16 + 2048 fits in 5 only past 0).
    assert_eq!(raw_blocks(0, 2352, 1), 4);
    assert_eq!(raw_blocks(16, 2352, 1), 5);
    assert_eq!(raw_blocks(16, 2352, 4), (16 + 3 * 2352 + 2048 + 511) / 512);
    // A 5-sector window (20 blocks) takes 4 raw 2352 sectors a read, whatever `a`.
    for a in (0..512).step_by(16) {
        assert_eq!(raw_fit(a, 2352, 20, 5), 4, "a={a}");
        assert_eq!(raw_fit(a, 2352, 16, 5), 3, "a={a}");
        assert!(raw_fit(a, 2352, 8, 5) >= 1);
    }
    assert_eq!(raw_fit(500, 2352, 4, 5), 0);
    assert_eq!(raw_fit(0, 2352, 4, 5), 1);
    assert_eq!(raw_fit(16, 2352, 100, 2), 2);
    // 2336 (user data at 8).
    assert_eq!(raw_fit(8, 2336, 20, 5), 4);
}

#[test]
fn raw_window_loads_are_exact_and_batched() {
    // MvC2's case: a 2352 Mode 1 track deep in a contiguous file; every
    // window state (sectors already held) and every start sector modulo 32
    // (all the in-block offsets of the user data).
    let mut s = Sim::new(vec![(40_000, 4000)]);
    for first in 0..64u32 {
        for have in 0..5u32 {
            s.reads.clear();
            let want = 5 - have;
            let n = load_window(&mut s, 0, 2352, 16, first, have, want, 5);
            // A whole window: 2 reads (4 sectors + 1), not 5.
            if have == 0 {
                assert_eq!(n, 2, "first {first}");
            }
            assert!(n <= want);
            assert!(s.reads.iter().all(|&(_, nb)| nb as u32 <= MAX_RUN_BLOCKS));
        }
    }
    // Mode 2 2352 (24) and 2336 (8), at an odd file base (a CDI track).
    let mut s = Sim::new(vec![(7_000, 3000)]);
    for first in 0..40u32 {
        load_window(&mut s, 777, 2352, 24, first, 0, 5, 5);
        load_window(&mut s, 1234, 2336, 8, first, 1, 4, 5);
    }
    // 2048 tracks: one read for the window.
    let mut s = Sim::new(vec![(9_000, 3000)]);
    assert_eq!(load_window(&mut s, 0, 2048, 0, 3, 0, 5, 5), 1);
}

#[test]
fn raw_window_loads_fragmented() {
    // Extents that cut sectors anywhere: never a read across one, bytes exact.
    let mut ext = Vec::new();
    let mut lba = 500u32;
    for (i, n) in [3u32, 17, 1, 9, 30, 2, 5, 64, 11, 4, 19, 7, 200].iter().enumerate() {
        ext.push((lba, *n));
        lba += n + 5 + i as u32;
    }
    let mut s = Sim::new(ext);
    let size = s.size();
    for base in [0u32, 16, 300] {
        for first in 0..((size - base) / 2352 - 6) {
            for have in [0u32, 2, 4] {
                load_window(&mut s, base, 2352, 16, first, have, 5 - have, 5);
            }
        }
    }
}

#[test]
fn raw_window_errors() {
    let mut s = Sim::new(vec![(10, 100)]);
    let mut w = vec![0u8; 5 * 2048];
    let mut sc = vec![0u8; 2560];
    // A failed batched read is an error (the firmware then reads by CMD17).
    s.fail_at = Some(1);
    assert_eq!(gather_sectors(&mut s, 16, 2352, 4, &mut w, &mut sc), Err(GatherErr::Read));
    // Past the file.
    s.fail_at = None;
    assert_eq!(gather_sectors(&mut s, 100 * 512, 2352, 2, &mut w, &mut sc), Err(GatherErr::Locate));
    // Bad arguments: no sectors, a window slice too small or not whole blocks.
    assert_eq!(gather_sectors(&mut s, 16, 2352, 0, &mut w, &mut sc), Err(GatherErr::Args));
    assert_eq!(gather_sectors(&mut s, 16, 2352, 1, &mut w[..1024], &mut sc), Err(GatherErr::Args));
    assert_eq!(gather_sectors(&mut s, 16, 2352, 1, &mut w[..2100], &mut sc), Err(GatherErr::Args));
    // One free slot: one sector through the scratch.
    s.reads.clear();
    assert_eq!(gather_sectors(&mut s, 16, 2352, 3, &mut w[..2048], &mut sc), Ok((1, 1)));
    assert_eq!(s.reads, vec![(10, 5)]);
}

#[test]
fn guard_budget() {
    // HW b7-1: 25 sectors in ~3 s (one gather a sector, ~120 ms each): slow.
    assert!(gather_slow(120_000, 1));
    // R213: a map refill inside the gather is not the card's time
    assert!(gather_slow(9_000, 1) && !gather_slow(gather_card_us(9_000, 2_000), 1));
    assert_eq!(gather_card_us(1_000, 3_000), 0);
    assert_eq!(gather_card_us(5_000, 0), 5_000);
    assert!(gather_slow(30_000, 4));
    // A CMD17-like 4 ms a sector or better is not.
    assert!(!gather_slow(8_000, 1));
    assert!(!gather_slow(15_000, 4));
    assert!(gather_slow(20_001, 4));
}

/// b7v2: the NOP rule cases. Every NOP the BIOS sent on HW was its abort of
/// a CD_READ (feat 0x01): after a host-ended read (b7-1's MvC2), after a
/// read that completed (GDmenu's 1ST_READ, b5-2..b7-1), on a GDI or a CDI.
/// Auto answers ABRT in every one, through the variant word `plan_h` reads.
#[test]
fn nop_rule_cases() {
    use psload::b4::*;
    use psload::run6h::VH_NOP_ABRT;
    let c = Cfg { host: false, dir: 1, t2: false, nop_abrt: false };
    // Auto: ABRT whatever the disc and whatever ended the read before it
    // (the variant word is per build and GPBR5, not per disc or command).
    assert!(nop_abrt_for(&c, NOP_AUTO));
    assert_ne!(plan_var_disc(&c, NOP_AUTO) & VH_NOP_ABRT, 0);
    // Explicit builds keep their answer.
    assert!(!nop_abrt_for(&c, NOP_GOOD));
    assert_eq!(plan_var_disc(&c, NOP_GOOD) & VH_NOP_ABRT, 0);
    assert!(nop_abrt_for(&c, NOP_ABRT));
    // An unknown build value is not GOOD (only `good` opts out).
    assert!(nop_abrt_for(&c, 7));
    // GPBR5's request always wins.
    let cg = Cfg { nop_abrt: true, ..c };
    assert!(nop_abrt_for(&cg, NOP_GOOD));

    // Through `plan_h` on a GDI (MvC2's shape: track 3 Mode 1 2352 at LBA
    // 45000): the NOP (feat 0x01) after a completed DMA read (ndone 1) and
    // after one the host ended (ndone 0), and a NOP with no read before it.
    let mut hd = HDISC0;
    hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: 0, count: 300, ..HTRK0 }).unwrap();
    hd.push(HTrk { no: 2, ctrl: 0, ss: 2352, lba: 450, count: 300, ..HTRK0 }).unwrap();
    hd.push(HTrk { no: 3, ctrl: 4, ss: 2352, lba: 45_000, count: 500, ..HTRK0 }).unwrap();
    let mut cdi = hdisc_cdi(2, 2);
    cdi.push(HTrk { no: 1, ctrl: 0, ss: 2352, lba: 0, count: 300, ..HTRK0 }).unwrap();
    cdi.push(HTrk { no: 2, ctrl: 4, ss: 2336, lba: 11_700, count: 600, ..HTRK0 }).unwrap();
    let rd = |fad: u32, cnt: u32| {
        let mut p = [0u8; 12];
        p[0] = 0x30;
        p[1] = 0x24;
        p[2..5].copy_from_slice(&fad.to_be_bytes()[1..]);
        p[8..11].copy_from_slice(&cnt.to_be_bytes()[1..]);
        p
    };
    let abrt = HAct::E2(h::Act::Done { err: h::ERR_ABRT, st: h::ST_ABRT, ata: true });
    let good = HAct::E2(h::Act::Done { err: 0, st: h::ST_ATA_IDLE, ata: true });
    for (disc, read) in [(&hd, Some(45_150 + 150)), (&cdi, None)] {
        for (nop_def, want) in [(NOP_AUTO, abrt), (NOP_ABRT, abrt), (NOP_GOOD, good)] {
            let v = plan_var_disc(&c, nop_def);
            for ndone in [0u32, 1] {
                let mut d = h::drv_new(h::eff_variant_hd(v, disc));
                if let Some(fad) = read {
                    let a = h::plan_h(&mut d, disc, v, 0, h::PACKET, 1, 0, &rd(fad, 25), 0);
                    assert!(matches!(a, HAct::Dma { .. }), "{a:?}");
                }
                for feat in [0u8, 1] {
                    let a = h::plan_h(&mut d, disc, v, ndone, h::ATA_NOP, feat, 0, &[0; 12], 0);
                    assert_eq!(a, want, "cdi={} nop_def={nop_def} ndone={ndone} feat={feat}", disc.cdi);
                }
            }
        }
    }
}

// ---- b7v5: the table CRC and the throughput split ---------------------------------------------

fn crc_bitwise(ws: &[u16]) -> u32 {
    ws.iter().fold(psload::run6e::CRC_INIT, |c, &w| psload::run6e::crc_word(c, w))
}

#[test]
fn table_crc_is_the_bitwise_crc() {
    // zlib's check value: "123456789" (+ a 0 byte to make words) and the
    // bit-wise CRC over the same words.
    let b = b"123456789\0";
    let ws: Vec<u16> = b.chunks(2).map(|p| p[0] as u16 | (p[1] as u16) << 8).collect();
    assert_eq!(!crc_words(psload::run6e::CRC_INIT, &ws[..]), !crc_bitwise(&ws[..]));
    let ws9: Vec<u16> = b[..8].chunks(2).map(|p| p[0] as u16 | (p[1] as u16) << 8).collect();
    let c = crc_words(psload::run6e::CRC_INIT, &ws9[..]);
    assert_eq!(!psload::run6e::crc_byte(c, b'9'), 0xCBF4_3926);
    // Pseudo-random chunks of every size a read pushes, whole and in slices.
    let mut x = 0x1234_5678u32;
    let mut ws = Vec::new();
    for _ in 0..(4080 * 3 + 7) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        ws.push(x as u16);
    }
    for n in [0usize, 1, 2, 15, 16, 255, 256, 257, 1024, 2064, 4080, ws.len()] {
        let want = crc_bitwise(&ws[..n]);
        assert_eq!(crc_words(psload::run6e::CRC_INIT, &ws[..n]), want, "n={n}");
        // As dma_inner does it: slices while draining, the rest after.
        let mut c = psload::run6e::CRC_INIT;
        let mut pos = 0u32;
        let mut slices = 0;
        loop {
            let (a, b) = crc_slice(pos, n as u32);
            if a == b {
                break;
            }
            assert!(b - a <= CRC_SLICE && b <= n as u32 && a == pos);
            c = crc_words(c, &ws[a as usize..b as usize]);
            pos = b;
            slices += 1;
            if slices == 3 {
                // the drain ended early: the rest at once
                c = crc_words(c, &ws[pos as usize..n]);
                pos = n as u32;
            }
        }
        assert_eq!(pos, n as u32);
        assert_eq!(c, want, "sliced n={n}");
    }
    // The table's spot values (zlib).
    assert_eq!(CRC_TAB[0], 0);
    assert_eq!(CRC_TAB[1], 0x7707_3096);
    assert_eq!(CRC_TAB[255], 0x2D02_EF8D);
}

#[test]
fn throughput_split_and_sums() {
    assert_eq!(kibps(0, 0), 0);
    assert_eq!(kibps(1024, 1_000_000), 1);
    // HW b7v2 (MvC2, 732 sectors): 1,499,136 bytes in 2,499,000 us.
    assert_eq!(kibps(1_499_136, 2_499_000), 585);
    // The stock PIO figure: 16 sectors in ~14 ms.
    assert_eq!(kibps(32_768, 14_040), 2279);
    let s = Split { bytes: 16384, us: 27_000, sd: 5_064, push: 1_391, wait: 2_000, crc: 18_000, crc_out: 18_000 };
    assert_eq!(s.other(), 545);
    let big = Split { crc_out: 40_000, ..s };
    assert_eq!(big.other(), 0, "saturates");
    let mut tp = Tp::new();
    assert!(!tp.add(8, &s), "small reads only counted");
    assert_eq!((tp.n, tp.big, tp.sum), (1, 0, Split::default()));
    let a = Split { bytes: 1_499_136, us: 2_499_000, sd: 527_666, push: 126_962, wait: 120_000, crc: 1_660_000, crc_out: 1_660_000 };
    let b = Split { bytes: 65_536, us: 50_000, sd: 1, push: 2, wait: 3, crc: 4, crc_out: 5 };
    assert!(tp.add(732, &a));
    assert_eq!((tp.best, tp.worst), (585, 585));
    assert!(tp.add(TP_BIG, &b));
    assert_eq!((tp.n, tp.big), (3, 2));
    assert_eq!((tp.best, tp.worst), (1280, 585));
    assert_eq!(tp.sum.bytes, 1_499_136 + 65_536);
    assert_eq!(tp.sum.us, 2_549_000);
    assert_eq!(tp.sum.crc_out, 1_660_005);
    assert_eq!(Tp::new(), Tp::default());
}

// ---- R223: the read-ahead pipeline (`NETGD_B8_RD`) -----------------------------------------------

use psload::run6g as g6;

/// The firmware's sector window (`b4_card::win_load`): sectors `fad ..
/// fad + n` at its start; a load keeps what it holds of the new range
/// (moved down) and reads the rest.
struct WinSim {
    fad: u32,
    n: u32,
    w: Vec<u16>,
    /// Every sector read from the "card", in order.
    reads: Vec<u32>,
    /// Loads (counted from 0) that fail: the window is then empty.
    fail: Vec<usize>,
    nload: usize,
}
fn img_word(fad: u32, i: u32) -> u16 {
    (fad.wrapping_mul(2654435761).wrapping_add(i.wrapping_mul(40503)) >> 7) as u16
}
impl WinSim {
    fn new() -> Self {
        WinSim { fad: 0, n: 0, w: vec![0; (h::WIN_SECTORS * h::SECTOR_WORDS) as usize], reads: Vec::new(), fail: Vec::new(), nload: 0 }
    }
    fn load(&mut self, fad0: u32, ns: u32) -> bool {
        assert!(ns >= 1 && ns <= h::WIN_SECTORS, "window of {ns} sectors");
        let sw = h::SECTOR_WORDS as usize;
        let mut have = 0u32;
        if self.n != 0 && fad0 >= self.fad && fad0 < self.fad + self.n {
            let k = fad0 - self.fad;
            have = self.n - k;
            self.w.copy_within(k as usize * sw..self.n as usize * sw, 0);
        }
        self.fad = fad0;
        let i = self.nload;
        self.nload += 1;
        if self.fail.contains(&i) {
            self.n = 0;
            return false;
        }
        while have < ns {
            let f = fad0 + have;
            self.reads.push(f);
            for j in 0..sw {
                self.w[have as usize * sw + j] = img_word(f, j as u32);
            }
            have += 1;
        }
        self.n = have;
        true
    }
}
/// One DMA read in `dma_inner`'s order: (the words pushed, the CRC, the
/// chunks whose window came from a read-ahead).
fn pipeline(rd: Rd, win: &mut WinSim, fad: u32, cnt: u32) -> (Vec<u16>, u32, u32) {
    let nw = cnt * h::SECTOR_WORDS;
    let (mut done, mut pre, mut npre) = (0u32, false, 0u32);
    let mut out = Vec::new();
    let mut crc = 0xFFFF_FFFFu32;
    win.n = 0; // `win_reset`
    while done < nw {
        let n = g6::chunk_words(nw - done);
        let (s0, off, ns) = h::window(done, n);
        if pre {
            npre += 1;
        } else {
            // The recovery's second try (`win_load_rec`) is a plain load.
            assert!(win.load(fad + s0, ns) || win.load(fad + s0, ns));
        }
        assert!(win.fad == fad + s0 && win.n >= ns, "chunk at {done}: window {}+{} for {}+{ns}", win.fad, win.n, fad + s0);
        let wds = win.w[off as usize..(off + n) as usize].to_vec();
        // The push, in the DMAC's pieces; the CRC with it or after it.
        let in_push = crc_in_push(rd, done, n, nw);
        for p in wds.chunks(h::DMAC_PIECE as usize) {
            out.extend_from_slice(p);
            if in_push {
                crc = crc_words(crc, p);
            }
        }
        // Armed: the read-ahead overwrites the window.
        pre = match next_window(rd, done, n, nw) {
            Some((s2, ns2)) => {
                assert!(s2 + ns2 <= cnt, "read-ahead past the read: {s2}+{ns2} of {cnt}");
                win.load(fad + s2, ns2)
            }
            None => false,
        };
        // The drain wait: b7v5's slices, from the copy the firmware no
        // longer has when a read-ahead ran (`in_push` or no CRC then).
        if rd.crc() && !in_push {
            assert!(next_window(rd, done, n, nw).is_none());
            let mut pos = 0;
            while pos < n {
                let (a, b) = crc_slice(pos, n);
                crc = crc_words(crc, &wds[a as usize..b as usize]);
                pos = b;
            }
        }
        done += n;
    }
    (out, if rd.crc() { !crc } else { 0 }, npre)
}

#[test]
fn rd_mode_parse() {
    assert_eq!(Rd::DEFAULT, Rd::V7n);
    assert_eq!(Rd::parse(None), Some(Rd::V7n));
    assert_eq!(Rd::parse(Some("")), Some(Rd::V7n));
    assert_eq!(Rd::parse(Some("v6")), Some(Rd::V6));
    assert_eq!(Rd::parse(Some("v7")), Some(Rd::V7));
    assert_eq!(Rd::parse(Some("v7n")), Some(Rd::V7n));
    for bad in ["v5", "V7", "v7 ", "7", "v7nn"] {
        assert_eq!(Rd::parse(Some(bad)), None, "{bad}");
    }
    assert!(!Rd::V6.prefetch() && Rd::V6.crc());
    assert!(Rd::V7.prefetch() && Rd::V7.crc());
    assert!(Rd::V7n.prefetch() && !Rd::V7n.crc());
    assert_eq!([Rd::V6.name(), Rd::V7.name(), Rd::V7n.name()], ["v6", "v7", "v7n"]);
}

#[test]
fn rd_next_window_cases() {
    let sw = h::SECTOR_WORDS;
    // v6 never reads ahead; a single-chunk read (<= 3 sectors) neither.
    assert_eq!(next_window(Rd::V6, 0, 4080, 32 * sw), None);
    for cnt in 1..=3 {
        assert_eq!(next_window(Rd::V7, 0, cnt * sw, cnt * sw), None);
        assert!(!crc_in_push(Rd::V7, 0, cnt * sw, cnt * sw));
    }
    // 4 sectors: 4,080 words, then the last 16 of sector 3 (kept, no read).
    assert_eq!(next_window(Rd::V7, 0, 4080, 4 * sw), Some((3, 1)));
    assert_eq!(next_window(Rd::V7, 4080, 16, 4 * sw), None);
    // 32 sectors: chunk 1 starts 1,008 words into sector 3 and ends in 7.
    assert_eq!(next_window(Rd::V7, 0, 4080, 32 * sw), Some((3, 5)));
    assert_eq!(next_window(Rd::V7n, 4080, 4080, 32 * sw), Some((7, 5)));
    // The last chunk of 32 sectors is 128 words of sector 31.
    assert_eq!(next_window(Rd::V7, 7 * 4080, 4080, 32 * sw), Some((31, 1)));
    assert_eq!(next_window(Rd::V7, 8 * 4080, 128, 32 * sw), None);
    assert!(crc_in_push(Rd::V7, 0, 4080, 32 * sw) && !crc_in_push(Rd::V7, 8 * 4080, 128, 32 * sw));
    assert!(!crc_in_push(Rd::V7n, 0, 4080, 32 * sw) && !crc_in_push(Rd::V6, 0, 4080, 32 * sw));
    assert_eq!((wait_net(1000, 400), wait_net(400, 1000)), (600, 0));
}

#[test]
fn rd_pipeline_pushes_the_image_in_every_mode() {
    let sw = h::SECTOR_WORDS;
    for cnt in (1..=70).chain([99, 292, 717]) {
        let fad = 45_150 + cnt * 13;
        let want: Vec<u16> = (0..cnt * sw).map(|i| img_word(fad + i / sw, i % sw)).collect();
        let want_crc = !crc_words(0xFFFF_FFFF, &want);
        let nchunk = (cnt * sw).div_ceil(g6::PREFILL_WORDS);
        for rd in [Rd::V6, Rd::V7, Rd::V7n] {
            let mut win = WinSim::new();
            let (out, crc, npre) = pipeline(rd, &mut win, fad, cnt);
            assert!(out == want, "{rd:?} cnt {cnt}: the words");
            assert_eq!(crc, if rd.crc() { want_crc } else { 0 }, "{rd:?} cnt {cnt}: the CRC");
            // Every sector read from the card once, in order, none past the read.
            assert_eq!(win.reads, (fad..fad + cnt).collect::<Vec<_>>(), "{rd:?} cnt {cnt}: the card reads");
            // Every chunk but the first comes from a read-ahead.
            assert_eq!(npre, if rd.prefetch() { nchunk - 1 } else { 0 }, "{rd:?} cnt {cnt}");
        }
    }
}

#[test]
fn rd_pipeline_failed_read_ahead_is_read_again() {
    let sw = h::SECTOR_WORDS;
    let (fad, cnt) = (548_433u32, 40u32);
    let want: Vec<u16> = (0..cnt * sw).map(|i| img_word(fad + i / sw, i % sw)).collect();
    let nchunk = (cnt * sw).div_ceil(g6::PREFILL_WORDS) as usize;
    // Load k (0 = the first chunk's, k >= 1 = a read-ahead) fails: the
    // window is empty, the chunk's own load reads its sectors (the kept
    // partial sector too) and the words are the same.
    for k in 0..nchunk {
        for rd in [Rd::V7, Rd::V7n] {
            let mut win = WinSim::new();
            win.fail = vec![k];
            let (out, crc, npre) = pipeline(rd, &mut win, fad, cnt);
            assert!(out == want, "{rd:?} fail {k}");
            if rd.crc() {
                assert_eq!(crc, !crc_words(0xFFFF_FFFF, &want));
            }
            assert_eq!(npre as usize, nchunk - 1 - (k != 0) as usize, "{rd:?} fail {k}");
            assert!(win.reads.iter().all(|&f| f >= fad && f < fad + cnt));
        }
    }
}

// ---- R225: the read-ahead (R223) next to CD_READ's variants (R224) ------------------------------

#[test]
fn rd_variants_never_read_ahead_plain_reads_unchanged() {
    let sw = h::SECTOR_WORDS;
    for rd in [Rd::V6, Rd::V7, Rd::V7n] {
        for nw in [sw, 4 * sw, 32 * sw, 99 * sw] {
            let mut done = 0;
            while done < nw {
                let n = g6::chunk_words(nw - done);
                assert_eq!(next_window_v(rd, false, done, n, nw), next_window(rd, done, n, nw));
                assert_eq!(crc_in_push_v(rd, false, done, n, nw), crc_in_push(rd, done, n, nw));
                assert_eq!(next_window_v(rd, true, done, n, nw), None);
                assert!(!crc_in_push_v(rd, true, done, n, nw));
                done += n;
            }
        }
    }
}

/// `dma_inner`'s loop for a variant read (`card::var_chunk`): chunks of
/// `VCHUNK_WORDS`, the last one padded to a burst. No chunk reads ahead
/// (`next_window_v`), and the CRC (unless `v7n`) runs in the drain wait over
/// the data words only (never the pad), whatever the build's mode.
#[test]
fn rd_variant_stream_never_reads_ahead() {
    use psload::cdrd::{dma_pad_words, VCHUNK_WORDS};
    // Sector sizes of the variants: raw 2352, Mode 2 2336, Form 2 2324,
    // header + data 2052, subheader + data 2056, 12-byte sync 12 (odd
    // counts too).
    for len in [2352u32, 2336, 2324, 2052, 2056, 2340, 2328, 12, 16, 4, 8] {
        for cnt in [1u32, 2, 3, 5, 7, 16, 31, 32, 33, 100] {
            let nw = len * cnt / 2;
            let stream: Vec<u16> = (0..nw).map(|i| img_word(cnt * 7 + len, i)).collect();
            for build in [Rd::V6, Rd::V7, Rd::V7n] {
                let mut done = 0u32;
                let mut crc = 0xFFFF_FFFFu32;
                let mut pushed = 0u32;
                while done < nw {
                    let n = (nw - done).min(VCHUNK_WORDS);
                    let pad = if done + n == nw { dma_pad_words(n) } else { 0 };
                    assert_eq!(next_window_v(build, true, done, n, nw), None, "{build:?} len {len} cnt {cnt} at {done}");
                    assert!(!crc_in_push_v(build, true, done, n, nw));
                    pushed += n + pad;
                    // The drain wait's slices over the chunk's data words.
                    let mut pos = 0;
                    while pos < n {
                        let (a, b) = crc_slice(pos, n);
                        crc = crc_words(crc, &stream[(done + a) as usize..(done + b) as usize]);
                        pos = b;
                    }
                    done += n;
                }
                // `v7n` computes none (0 in the lines), as for plain reads.
                let got = if build.crc() { !crc } else { 0 };
                let want = if build.crc() { !crc_words(0xFFFF_FFFF, &stream) } else { 0 };
                assert_eq!(got, want, "{build:?} len {len} cnt {cnt}");
                assert!(pushed >= nw && pushed - nw < 16 * 2);
            }
        }
    }
}

/// A plain v7 read, a variant read that writes over the window's head and
/// forgets it (`card::var_set`: `WIN_N` = 0), then plain reads again: the
/// plain reads still push the image, the one after the variant reading
/// every sector from the card (nothing read ahead survives a variant).
#[test]
fn rd_plain_after_variant_reads_the_card_again() {
    let sw = h::SECTOR_WORDS;
    for rd in [Rd::V7, Rd::V7n] {
        let mut win = WinSim::new();
        for (k, (fad, cnt)) in [(45_150u32, 32u32), (45_170, 20), (45_150, 32), (45_160, 5)].into_iter().enumerate() {
            if k == 2 {
                // The variant read: the window's head holds its chunk, the
                // window is forgotten.
                for w in win.w.iter_mut().take(psload::cdrd::VCHUNK_WORDS as usize) {
                    *w = 0xDEAD;
                }
                win.n = 0;
            }
            let r0 = win.reads.len();
            let want: Vec<u16> = (0..cnt * sw).map(|i| img_word(fad + i / sw, i % sw)).collect();
            let (out, crc, _) = pipeline(rd, &mut win, fad, cnt);
            assert!(out == want, "{rd:?} read {k}");
            if rd.crc() {
                assert_eq!(crc, !crc_words(0xFFFF_FFFF, &want));
            }
            assert_eq!(win.reads[r0..].to_vec(), (fad..fad + cnt).collect::<Vec<_>>(), "{rd:?} read {k}");
        }
    }
}
