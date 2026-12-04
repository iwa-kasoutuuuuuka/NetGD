//! B7 §2.5: track files fragmented into hundreds of runs, read the way the
//! b4 firmware reads them: a synthetic FAT32 volume (boot sector parsed by
//! `fatmap::geom::parse_fat32`, the FAT read a sector at a time with the
//! firmware's one-sector cache, `fat.rs` `fat_next`), the file's map a
//! `fatmap::extent::ChainMap<32, 64>` (b4_card.rs `TMAP`: window hit, else a
//! refill from a mark), and the window loads by `psload::b7::gather_sectors`.
//! Every sector read must equal the file's bytes, and no gather read may
//! cross a run.

use fatmap::extent::{blocks_of, ChainMap};
use fatmap::geom::{parse_fat32, Geometry};
use psload::b7::{gather_sectors, Card, SCRATCH_BLOCKS};
use std::collections::HashMap;

const SPC: u32 = 8; // 4 KB clusters: many runs for a small file
const CLUSTERS: u32 = 70_000;

/// A sparse card holding one FAT32 volume (no MBR).
struct Img {
    blocks: HashMap<u32, [u8; 512]>,
    g: Geometry,
}

impl Img {
    fn new() -> Img {
        let reserved = 32u32;
        let spf = (CLUSTERS + 2).div_ceil(128);
        let total = reserved + 2 * spf + CLUSTERS * SPC;
        let mut bs = [0u8; 512];
        bs[..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
        bs[11..13].copy_from_slice(&512u16.to_le_bytes());
        bs[13] = SPC as u8;
        bs[14..16].copy_from_slice(&(reserved as u16).to_le_bytes());
        bs[16] = 2;
        bs[21] = 0xF8;
        bs[32..36].copy_from_slice(&total.to_le_bytes());
        bs[0x24..0x28].copy_from_slice(&spf.to_le_bytes());
        bs[0x2C..0x30].copy_from_slice(&2u32.to_le_bytes());
        bs[510] = 0x55;
        bs[511] = 0xAA;
        let g = parse_fat32(&bs, 0).expect("FAT32 boot sector");
        let mut img = Img { blocks: HashMap::new(), g };
        img.blocks.insert(0, bs);
        img.set_fat(0, 0x0FFF_FFF8);
        img.set_fat(1, 0x0FFF_FFFF);
        img.set_fat(2, 0x0FFF_FFFF); // the root
        img
    }
    fn get(&self, lba: u32) -> [u8; 512] {
        self.blocks.get(&lba).copied().unwrap_or([0; 512])
    }
    fn set_fat(&mut self, c: u32, v: u32) {
        let lba = self.g.fat_lba + c / 128;
        let b = self.blocks.entry(lba).or_insert([0; 512]);
        let o = (c % 128) as usize * 4;
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    /// A file of `data` laid over `chain` (one cluster each, in file order).
    fn write_file(&mut self, chain: &[u32], data: &[u8]) {
        for w in chain.windows(2) {
            self.set_fat(w[0], w[1]);
        }
        self.set_fat(*chain.last().unwrap(), 0x0FFF_FFFF);
        for (i, part) in data.chunks(SPC as usize * 512).enumerate() {
            let lba = self.g.cluster_lba(chain[i]).unwrap();
            for (j, blk) in part.chunks(512).enumerate() {
                let mut b = [0u8; 512];
                b[..blk.len()].copy_from_slice(blk);
                self.blocks.insert(lba + j as u32, b);
            }
        }
    }
}

/// Deterministic xorshift.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// `clusters` clusters in `runs` runs with gaps (other files' clusters)
/// between them: what a PC copy onto a used card makes (`shuffle` false: the
/// runs in ascending card order, as a FAT32 driver fills the free gaps;
/// true: in random order, the worst case for FAT reads). Starts after
/// `from`; returns the chain and the next free cluster.
fn fragmented_chain(rng: &mut Rng, clusters: u32, runs: u32, from: u32, shuffle: bool) -> (Vec<u32>, u32) {
    let mut lens = vec![clusters / runs; runs as usize];
    for i in 0..(clusters % runs) as usize {
        lens[i] += 1;
    }
    let mut order: Vec<usize> = (0..lens.len()).collect();
    for i in (1..order.len()).rev() {
        if shuffle {
            order.swap(i, rng.below(i as u64 + 1) as usize);
        }
    }
    let mut start = vec![0u32; lens.len()];
    let mut next = from;
    for &r in &order {
        start[r] = next;
        next += lens[r] + 1 + rng.below(4) as u32;
    }
    let mut chain = Vec::new();
    for (r, &l) in lens.iter().enumerate() {
        chain.extend(start[r]..start[r] + l);
    }
    (chain, next)
}

fn file_bytes(seed: u32, len: usize) -> Vec<u8> {
    (0..len as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13 ^ seed ^ i >> 9) as u8).collect()
}

/// The firmware's card for a gather: `map_at` (window hit, else a refill
/// whose FAT reads go through a one-sector cache) and block reads.
struct Fw<'a> {
    img: &'a Img,
    map: &'a mut ChainMap<32, 64>,
    reads: Vec<(u32, u32)>,
    fat_reads: usize,
}
impl Card for Fw<'_> {
    fn locate(&mut self, file_off: u32) -> Option<(u32, u32, u32)> {
        if let Some(h) = self.map.hit(file_off) {
            return Some(h);
        }
        let (img, g) = (self.img, self.img.g);
        let mut cached = 0u32;
        let mut buf = [0u8; 512];
        let fr = &mut self.fat_reads;
        self.map.locate(file_off, &mut |c| fat_next(img, &g, c, &mut cached, &mut buf, fr))
    }
    fn read(&mut self, lba: u32, dst: &mut [u8]) -> bool {
        self.reads.push((lba, dst.len() as u32 / 512));
        for (i, b) in dst.chunks_mut(512).enumerate() {
            b.copy_from_slice(&self.img.get(lba + i as u32));
        }
        true
    }
}

/// `fat.rs` `fat_next`: the FAT sector of `c`, read once per sector change.
fn fat_next(img: &Img, g: &Geometry, c: u32, cached: &mut u32, buf: &mut [u8; 512], n: &mut usize) -> Result<Option<u32>, ()> {
    let sector = c / 128;
    if sector >= g.sectors_per_fat || c < 2 || c - 2 >= g.clusters {
        return Err(());
    }
    if sector + 1 != *cached {
        *buf = img.get(g.fat_lba + sector);
        *n += 1;
        *cached = sector + 1;
    }
    let o = (c % 128) as usize * 4;
    g.link(u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]))
}

fn build(img: &Img, first: u32, size: u32) -> ChainMap<32, 64> {
    let mut m = ChainMap::new();
    let (mut cached, mut buf, mut n) = (0u32, [0u8; 512], 0usize);
    let g = img.g;
    assert!(m.build(&g.cluster_geom(), first, size, &mut |c| fat_next(img, &g, c, &mut cached, &mut buf, &mut n)));
    m
}

/// Read sectors of a track (`ss` bytes stored, user data `uoff` in) at
/// random and in streams, by `gather_sectors`, and compare.
fn check_track(img: &Img, chain: &[u32], data: &[u8], ss: u32, uoff: u32, rng: &mut Rng) -> (u32, usize) {
    let size = data.len() as u32;
    let mut map = build(img, chain[0], size);
    let nsec = size / ss;
    let mut fw = Fw { img, map: &mut map, reads: Vec::new(), fat_reads: 0 };
    let mut dst = vec![0u8; 8 * 2048];
    let mut scratch = vec![0u8; SCRATCH_BLOCKS as usize * 512];
    let mut j = 0u32;
    for i in 0..1500 {
        // two in three: carry on from the last read; else a seek anywhere
        if i % 3 == 0 || j >= nsec {
            j = rng.below(nsec as u64) as u32;
        }
        let k = (1 + rng.below(8) as u32).min(nsec - j);
        fw.reads.clear();
        let (_, got) = gather_sectors(&mut fw, j * ss + uoff, ss, k, &mut dst, &mut scratch).expect("gather");
        assert!(got >= 1 && got <= k);
        for s in 0..got {
            let at = ((j + s) * ss + uoff) as usize;
            assert!(
                dst[(s * 2048) as usize..(s * 2048 + 2048) as usize] == data[at..at + 2048],
                "ss={ss} sector {} differs",
                j + s
            );
        }
        // no read crosses a run of the chain
        for &(lba, nb) in &fw.reads {
            let c0 = (lba - img.g.data_lba) / SPC + 2;
            let c1 = (lba + nb - 1 - img.g.data_lba) / SPC + 2;
            let p0 = chain.iter().position(|&c| c == c0).expect("read inside the file");
            assert_eq!(chain[p0 + (c1 - c0) as usize], c1, "a read crossed a run");
        }
        j += got;
    }
    let refills = fw.map.refills;
    (refills, fw.fat_reads)
}

#[test]
fn fragmented_tracks_read_back_exactly_through_the_b4_map() {
    let mut rng = Rng(0x0213_B725);
    let mut img = Img::new();
    // A 2352-byte track of 600 sectors in 100 runs, 2048-byte ones of 4000
    // sectors in 1000 runs (card order and shuffled), a 2352-byte one of 300
    // sectors in 2 runs, a 2048-byte one in exactly 32 and 33 runs.
    let mut next = 3u32;
    let mut tracks = Vec::new();
    for (seed, ss, uoff, nsec, runs, shuffle) in [
        (1u32, 2352u32, 16u32, 600u32, 100u32, true),
        (2, 2048, 0, 4000, 1000, false),
        (3, 2048, 0, 4000, 1000, true),
        (4, 2352, 16, 300, 2, true),
        (5, 2048, 0, 640, 32, true),
        (6, 2048, 0, 640, 33, false),
    ] {
        let size = ss * nsec;
        let data = file_bytes(seed, size as usize);
        let clusters = blocks_of(size).div_ceil(SPC);
        let (chain, nx) = fragmented_chain(&mut rng, clusters, runs, next, shuffle);
        next = nx;
        img.write_file(&chain, &data);
        tracks.push((chain, data, ss, uoff, runs, shuffle));
    }
    for (chain, data, ss, uoff, runs, shuffle) in &tracks {
        let m = build(&img, chain[0], data.len() as u32);
        assert_eq!(m.runs(), *runs);
        assert_eq!(m.is_whole(), *runs <= 32);
        let (refills, fat_reads) = check_track(&img, chain, data, *ss, *uoff, &mut rng);
        if *runs <= 32 {
            assert_eq!((refills, fat_reads), (0, 0), "a file held whole never reads the FAT");
        } else {
            assert!(refills > 0);
            // A refill walks at most one mark spacing (`stride` clusters) and
            // then at most 32 runs: runs in card order cost a FAT sector per
            // 128 clusters (plus the sector a refill starts in, plus a run
            // whose next one lies in the next sector); shuffled runs up to
            // one a run.
            let per = if *shuffle { m.stride() as usize + 33 } else { m.stride().div_ceil(128) as usize + 2 };
            println!("ss={ss} runs={runs} shuffle={shuffle} stride={} refills={refills} fat_reads={fat_reads}", m.stride());
            assert!(fat_reads <= refills as usize * per, "{fat_reads} FAT reads for {refills} refills");
        }
    }
}
