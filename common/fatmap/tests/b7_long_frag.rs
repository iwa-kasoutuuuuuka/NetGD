//! B7 §2.5, end to end over a FAT32 image built by `common::build`: track
//! files with long names (33..128 bytes, the GDI's limit `discimg::MAX_NAME`)
//! in a numbered folder, every file fragmented (the builder's `frag`: every
//! other cluster, so a file of n clusters is n runs). Each file is found the
//! way `mcu/netgd/src/fat.rs` `lookup` finds it (the directory read a block
//! at a time through `LfnMatcher<128>`, the FAT followed sector by sector),
//! then read whole and at random through `ChainMap<32, 64>` (b4_card.rs
//! `TMAP`) and compared with what was written.

mod common;

use common::*;
use fatmap::extent::{blocks_of, ChainMap};
use fatmap::geom::{parse_fat32, Geometry};
use fatmap::lfn::{Feed, LfnMatcher};

fn geom(card: &Card) -> Geometry {
    let mbr = card.get(0);
    let base = u32::from_le_bytes([mbr[0x1C6], mbr[0x1C7], mbr[0x1C8], mbr[0x1C9]]);
    parse_fat32(&card.get(base), base).expect("FAT32")
}

/// `fat.rs` `fat_next` over the card (FAT sector cached in `buf`).
fn fat_next(card: &Card, g: &Geometry, c: u32, cached: &mut u32, buf: &mut [u8; 512]) -> Result<Option<u32>, ()> {
    let sector = c / 128;
    if sector >= g.sectors_per_fat || c < 2 || c - 2 >= g.clusters {
        return Err(());
    }
    if sector + 1 != *cached {
        *buf = card.get(g.fat_lba + sector);
        *cached = sector + 1;
    }
    let o = (c % 128) as usize * 4;
    g.link(u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]))
}

/// `fat.rs` `lookup` with `Key::Long`: (first cluster, size, is_dir).
fn lookup_long(card: &Card, g: &Geometry, dir: u32, name: &str) -> Option<(u32, u32, bool)> {
    let mut m = LfnMatcher::<128>::from_gdi_name(name)?;
    let mut cl = dir;
    let (mut cached, mut fbuf) = (0u32, [0u8; 512]);
    for _ in 0..g.dir_max_hops() {
        let base = g.cluster_lba(cl)?;
        for b in 0..g.blocks_per_cluster {
            let blk = card.get(base + b);
            for e in blk.chunks_exact(32) {
                match m.feed(e) {
                    Feed::End => return None,
                    Feed::Other => {}
                    Feed::Entry { long: false } => {}
                    Feed::Entry { long: true } => {
                        let c = (u16::from_le_bytes([e[0x14], e[0x15]]) as u32) << 16
                            | u16::from_le_bytes([e[0x1A], e[0x1B]]) as u32;
                        let size = u32::from_le_bytes([e[0x1C], e[0x1D], e[0x1E], e[0x1F]]);
                        return Some((c, size, e[11] & 0x10 != 0));
                    }
                }
            }
        }
        cl = fat_next(card, g, cl, &mut cached, &mut fbuf).ok()??;
    }
    None
}

fn read_all(card: &Card, g: &Geometry, m: &mut ChainMap<32, 64>, size: u32, offs: &[u32]) -> Vec<(u32, u8)> {
    let (mut cached, mut fbuf) = (0u32, [0u8; 512]);
    let mut out = Vec::new();
    for &o in offs {
        let (lba, intra, contig) = m.locate(o, &mut |c| fat_next(card, g, c, &mut cached, &mut fbuf)).expect("mapped");
        assert!(contig >= 1);
        assert!(o < blocks_of(size) * 512);
        out.push((o, card.get(lba)[intra as usize]));
    }
    out
}

#[test]
fn long_named_fragmented_tracks_in_a_numbered_folder() {
    // Names of 33, 49 (Redump style), 90 and 128 bytes, all past the 8.3
    // alias, some sharing a long prefix.
    let names = [
        "Track 03 - High Density Area.bin".to_string() + "x", // 33
        "Some Long Game Title (Region) (Lang,Lang) (Track 03).bin".to_string(),
        format!("{} (Track 01).bin", "A Very Long Game Title".repeat(3)),
        format!("{}.bin", "n".repeat(124)),
    ];
    assert_eq!(names[0].len(), 33);
    assert_eq!(names[3].len(), 128);
    let datas: Vec<Vec<u8>> = (0..names.len()).map(|i| lcg(i as u32 + 7, 40_000 + i * 9_000)).collect();
    let mut items = Vec::new();
    for (i, (n, d)) in names.iter().zip(&datas).enumerate() {
        items.push(lfile(n, sfn(&format!("TRACK~{}", i + 1), "BIN"), d.clone()));
    }
    items.push(file(sfn("DISC", "GDI"), b"4\n".to_vec()));
    let fmt = Fmt { frag: true, ..FAT32 };
    let card = build(fmt, vec![dir(sfn("0150", ""), items), dir(sfn("01", ""), vec![])]);
    let g = geom(&card);
    // the folder by its 8.3 name in the root (the firmware: by number)
    let blk = card.get(g.cluster_lba(g.root_cluster).unwrap());
    let e = blk.chunks_exact(32).find(|e| &e[..11] == b"0150       ").expect("folder 0150");
    assert!(e[11] & 0x10 != 0);
    let fold = (u16::from_le_bytes([e[0x14], e[0x15]]) as u32) << 16 | u16::from_le_bytes([e[0x1A], e[0x1B]]) as u32;
    for (n, d) in names.iter().zip(&datas) {
        let (cl, size, is_dir) = lookup_long(&card, &g, fold, n).unwrap_or_else(|| panic!("{n} not found"));
        assert!(!is_dir);
        assert_eq!(size as usize, d.len());
        // one char changed: not found
        let mut other = n.clone();
        other.replace_range(5..6, "#");
        assert!(lookup_long(&card, &g, fold, &other).is_none());
        let mut m: ChainMap<32, 64> = ChainMap::new();
        let (mut cached, mut fbuf) = (0u32, [0u8; 512]);
        assert!(m.build(&g.cluster_geom(), cl, size, &mut |c| fat_next(&card, &g, c, &mut cached, &mut fbuf)));
        // spc 1 and every other cluster: one run a block
        assert_eq!(m.runs(), blocks_of(size));
        assert!(!m.is_whole());
        let mut offs: Vec<u32> = (0..size).step_by(97).collect();
        offs.extend((0..size).rev().step_by(301));
        for (o, b) in read_all(&card, &g, &mut m, size, &offs) {
            assert_eq!(b, d[o as usize], "{n} byte {o}");
        }
    }
}
