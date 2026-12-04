//! The GDEMU 6.0 layout (`--features layout-16k`, owner decision R211,
//! `docs/research/ag16k-b7-resident-plan.md` §2-1): resident 16 KB at
//! 0x80000, application 0x84000..0x9FE00, spare page 0x9FE00, b4 record page
//! 0x9FF00. The shared vectors in `tools/fwimage/vectors` are for the 8 KB
//! layout; these are the 16 KB rules, checked here and by `fwimage
//! --layout 16k` against the same constants (`tools/fwimage/test_fwimage.py`).
#![cfg(feature = "layout-16k")]

mod common;

use bootcore::app::*;
use bootcore::boot::LOCK_RESIDENT_BIT;
use bootcore::fat::NAME_APP;
use bootcore::fcr::*;
use bootcore::info::INFO_ADDR;
use bootcore::ogfw::*;
use bootcore::part::Part;
use bootcore::update::{lock_mask_at, sd_recover};
use common::*;

#[test]
fn the_6_0_layout() {
    assert_eq!(LAYOUT, 0x4000);
    assert_eq!(APP_BASE, 0x0008_4000);
    assert_eq!(APP_END, 0x0009_FE00);
    assert_eq!(APP_MAX_LEN, 0x1BE00);
    assert_eq!(INFO_ADDR, 0x0008_3FF0);
    assert_eq!((RESIDENT_PAGES, APP_END_PAGE, RESIDENT_REGIONS), (64, 510, 2));
    assert_eq!(LOCK_RESIDENT_BIT, 0b11);
    // the application covers lock regions 2..15, never 0 or 1
    assert_eq!(lock_mask_at(APP_BASE, APP_MAX_LEN), 0xFFFC);
    assert_eq!(lock_mask_at(APP_BASE, 512), 0x0004);
}

#[test]
fn header_rules_16k() {
    let part = Part::Sam3u2e;
    let pl = app_image(part, 512, 1);
    let h = |dest: u32, len: Option<u32>, layout: u32| {
        let mut b = header(0, part, dest, &pl);
        if let Some(l) = len {
            put32(&mut b, 20, l);
        }
        put32(&mut b, 36, layout);
        fix_header_crc(&mut b);
        let x = parse_header(b.as_slice().try_into().unwrap()).unwrap();
        check_header(&x, part)
    };
    assert_eq!(h(APP_BASE, None, 0x4000), Ok(()));
    // an 8 KB-layout file (v5.5) is refused on a 6.0 resident
    assert_eq!(h(0x0008_2000, None, 0x2000), Err(Reject::BadDest));
    assert_eq!(h(APP_BASE, None, 0x2000), Err(Reject::BadDest));
    assert_eq!(h(0x0008_2000, None, 0x4000), Err(Reject::BadDest));
    assert_eq!(h(0x0008_0000, None, 0x4000), Err(Reject::BadDest));
    // length: up to the spare page, not into it
    assert_eq!(h(APP_BASE, Some(APP_MAX_LEN), 0x4000), Ok(()));
    assert_eq!(h(APP_BASE, Some(APP_MAX_LEN + 512), 0x4000), Err(Reject::BadLength));
    assert_eq!(h(APP_BASE, Some(0x1C000), 0x4000), Err(Reject::BadLength));
}

#[test]
fn a_descriptor_longer_than_the_slot_is_refused() {
    let mut d = [0u8; DESC_LEN];
    let put = |d: &mut [u8; DESC_LEN], o: usize, v: u32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    for (len, ok) in [(APP_MAX_LEN, true), (APP_MAX_LEN + 512, false), (0x1E000, false)] {
        put(&mut d, 0, DESC_MAGIC);
        put(&mut d, 4, DESC_VERSION);
        put(&mut d, 8, len);
        let c = bootcore::crc::crc32(&d[..28]);
        put(&mut d, 28, c);
        assert_eq!(parse_descriptor(&d, false).is_ok(), ok, "{len:#x}");
    }
}

/// The largest image there is, written over a full old one: no EWP outside
/// 0x84000..0x9FE00, the record page and the spare keep their bytes.
#[test]
fn largest_update_leaves_the_record_page_alone() {
    let part = Part::Sam3u2e;
    let app = app_image(part, MAXL, 5);
    let mut m = Model::new(part);
    m.poke(APP_BASE, &app_image(part, MAXL, 4));
    let rec = lcg(42, 512);
    m.poke(APP_END, &rec);
    let mut f = Fat::new(8192 * 2, 1);
    f.add_file(&NAME_APP, &image(0, part, &app), Layout::Stride3, true);
    let mut card = Card::new(with_mbr(&f.img, 0x0C));
    let mut buf = [0u8; 512];
    assert_eq!(sd_recover(&mut card, &mut m, part, &mut buf, &NAME_APP), Ok(APP_MAX_LEN));
    assert!(m.log.iter().all(|&a| (APP_BASE..APP_END).contains(&a)));
    assert_eq!(m.peek(APP_END, 512), &rec[..]);
    assert_eq!(m.peek(APP_BASE, MAXL), &app[..]);
}
