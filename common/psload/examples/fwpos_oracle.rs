//! R240: the firmware's view of a card's numbered folders, for netgd-menu's
//! property test (`tools/netgd-menu/test/run_tests.py` `TestFwPosProperty`).
//!
//!   cargo run --example fwpos_oracle -- <card.img>
//!
//! The card: an MBR, FAT32 in the first partition (as `test_host mkimage`
//! makes it). The root walk, `folder_no`, `find_folder` and
//! `folder_has_image` are line-for-line copies of `mcu/netgd/src/b4_card.rs`
//! (product build: `NETGD_B4_CUE=1`); the position list is
//! `psload::run6h::gd_target` itself (`52 82 n`, n = 1, 2, ... until None).
//! Prints, per root entry in directory order that `walk_dir` offers:
//!   E|<8.3 name>|<number or ->|<first: 1 when find_folder(number) is this entry>|<has image 1/0>
//! and then
//!   L <the folder number Mount(1)> <Mount(2)> ...
use psload::run6h::{gd_target, Gd, GdNear};
use std::cell::Cell;

struct Card {
    img: Vec<u8>,
    fat_lba: u32,
    data_lba: u32,
    spc: u32,
    root: u32,
    clusters: u32,
}

impl Card {
    fn open(path: &str) -> Card {
        let img = std::fs::read(path).expect("read the card image");
        let le16 = |o: usize| u16::from_le_bytes([img[o], img[o + 1]]) as u32;
        let le32 = |o: usize| u32::from_le_bytes([img[o], img[o + 1], img[o + 2], img[o + 3]]);
        let part = le32(446 + 8);
        let b = part as usize * 512;
        assert_eq!(le16(b + 11), 512, "512-byte sectors only");
        let spc = img[b + 13] as u32;
        let rsvd = le16(b + 14);
        let nfats = img[b + 16] as u32;
        let fatsz = le32(b + 36);
        let root = le32(b + 44);
        let tot = le32(b + 32);
        let fat_lba = part + rsvd;
        let data_lba = fat_lba + nfats * fatsz;
        let clusters = (tot - (data_lba - part)) / spc;
        Card { img, fat_lba, data_lba, spc, root, clusters }
    }
    fn block(&self, lba: u32) -> Option<&[u8]> {
        let o = lba as usize * 512;
        self.img.get(o..o + 512)
    }
    /// `fat::Geometry::cluster_lba`
    fn cluster_lba(&self, cl: u32) -> Option<u32> {
        if cl < 2 || cl >= self.clusters + 2 {
            return None;
        }
        Some(self.data_lba + (cl - 2) * self.spc)
    }
    /// `fat::fat_next`: Some(next) or None (the end, or a bad entry)
    fn fat_next(&self, cl: u32) -> Option<u32> {
        let o = cl * 4;
        let b = self.block(self.fat_lba + o / 512)?;
        let i = (o % 512) as usize;
        let n = u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) & 0x0FFF_FFFF;
        if n >= 2 && n < self.clusters + 2 {
            Some(n)
        } else {
            None
        }
    }
    /// b4_card.rs `walk_dir`
    fn walk_dir(&self, cluster: u32, mut f: impl FnMut(&[u8]) -> bool) -> bool {
        let max_hops = (65536u32 * 32 / 512).div_ceil(self.spc).min(self.clusters);
        let mut cl = cluster;
        let mut hops = 0;
        loop {
            hops += 1;
            if hops > max_hops {
                return false;
            }
            let Some(base) = self.cluster_lba(cl) else { return false };
            for b in 0..self.spc {
                let Some(buf) = self.block(base + b) else { return false };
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
            match self.fat_next(cl) {
                Some(n) => cl = n,
                None => return true,
            }
        }
    }
}

/// b4_card.rs `folder_no`
fn folder_no(e: &[u8]) -> Option<(u16, u32)> {
    if e[11] & 0x10 == 0 || e[8..11] != *b"   " {
        return None;
    }
    let len = e[..8].iter().position(|&c| c == b' ').unwrap_or(8);
    let n = discimg::slot::number_of(&e[..len])?;
    let cl = (u16::from_le_bytes([e[0x14], e[0x15]]) as u32) << 16 | u16::from_le_bytes([e[0x1A], e[0x1B]]) as u32;
    Some((n, cl))
}

/// b4_card.rs `folder_has_image` (CUE = true, the product default)
fn folder_has_image(c: &Card, cl: u32) -> bool {
    let mut found = false;
    c.walk_dir(cl, |e| {
        if e[11] & 0x10 == 0 && [b"GDI", b"CDI", b"CUE"].iter().any(|x| e[8..11].eq_ignore_ascii_case(*x)) {
            found = true;
            return false;
        }
        true
    });
    found
}

/// b4_card.rs `find_folder`
fn find_folder(c: &Card, dir: u16) -> Option<u32> {
    let mut cl = None;
    c.walk_dir(c.root, |e| match folder_no(e) {
        Some((n, x)) if n == dir => {
            cl = Some(x);
            false
        }
        _ => true,
    });
    cl
}

fn sfn(e: &[u8]) -> String {
    let t = |s: &[u8]| String::from_utf8_lossy(s).trim_end_matches(' ').to_string();
    let (b, x) = (t(&e[..8]), t(&e[8..11]));
    if x.is_empty() {
        b
    } else {
        format!("{b}.{x}")
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: fwpos_oracle <card.img>");
    let c = Card::open(&path);
    let mut rows = vec![];
    c.walk_dir(c.root, |e| {
        if e[11] & 0x10 != 0 {
            rows.push((sfn(e), folder_no(e), (u16::from_le_bytes([e[0x14], e[0x15]]) as u32) << 16 | u16::from_le_bytes([e[0x1A], e[0x1B]]) as u32));
        }
        true
    });
    for (name, no, cl) in &rows {
        match no {
            Some((n, _)) => {
                let first = find_folder(&c, *n) == Some(*cl);
                println!("E|{name}|{n}|{}|{}", first as u8, folder_has_image(&c, *cl) as u8);
            }
            None => println!("E|{name}|-|0|0"),
        }
    }
    // The position list: the firmware's own gd_target over this card.
    let scans = Cell::new(0u32);
    let mut l = vec![];
    for n in 1..=psload::run6h::GD_DIR_MAX {
        let r = gd_target(
            Gd::Mount(n),
            1,
            1,
            |b: &mut GdNear| {
                scans.set(scans.get() + 1);
                c.walk_dir(c.root, |e| {
                    if let Some((num, cl)) = folder_no(e) {
                        b.offer(num, cl);
                    }
                    true
                });
            },
            |_, cl| folder_has_image(&c, cl),
        );
        match r {
            Some(f) => l.push(f),
            None => break,
        }
    }
    println!("L {}", l.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" "));
}
