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
