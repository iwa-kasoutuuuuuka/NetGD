//! `psload::b8ogf` (R212): the BBA update's command decode, the map and
//! sector checks, the header-last session and APPLY's verdict, with a card
//! model and a power cut at every step.

use psload::b1;
use psload::b8ogf::*;

const MAXF: u32 = 512 + 0x1BE00;

fn vol() -> Vol {
    // MBR at 0, the volume at 8192, 2 reserved..FAT at 8224, data at 16384,
    // 8 sectors a cluster, root at cluster 2
    Vol { part_lba: 8192, fat_lba: 8224, data_lba: 16384, spc: 8, clusters: 100_000, root_cluster: 2, vol_id: 0x1234_ABCD }
}

fn map_of(exts: &[(u32, u32)], size: u32) -> Map {
    let mut m = Map::EMPTY;
    m.vol = vol();
    m.size = size;
    m.first_cluster = 10;
    for (i, &(lba, blocks)) in exts.iter().enumerate() {
        m.ext[i] = Ext { lba, blocks };
    }
    m.n = exts.len() as u8;
    m
}

fn cl(c: u32) -> u32 {
    vol().cluster_lba(c).unwrap()
}

/// A 114688-byte file in three runs (the last cluster only partly used).
fn good() -> Map {
    map_of(&[(cl(10), 80), (cl(40), 64), (cl(100), 88)], MAXF)
}

fn cdb(sub: u8, key: &[u8; 4], arg: u32) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = 0xE0;
    p[1] = sub;
    p[2..6].copy_from_slice(key);
    p[6..10].copy_from_slice(&arg.to_le_bytes());
    p
}

#[test]
fn decode_commands() {
    assert_eq!(decode(&cdb(SUB_VERSION, &[0; 4], 0)), Some(Cmd::Version));
    assert_eq!(decode(&cdb(SUB_INFO, &[0; 4], 0)), Some(Cmd::Info));
    assert_eq!(decode(&cdb(SUB_OPEN, &KEY, 0)), Some(Cmd::Open));
    assert_eq!(decode(&cdb(SUB_WRITE, &KEY, 0x0102_0304)), Some(Cmd::Write(0x0102_0304)));
    assert_eq!(decode(&cdb(SUB_VERIFY, &KEY, 0xDEAD_BEEF)), Some(Cmd::Verify(0xDEAD_BEEF)));
    assert_eq!(decode(&cdb(SUB_APPLY, &KEY, 7)), Some(Cmd::Apply(7)));
    // a wrong key never opens, writes, verifies or applies
    for sub in [SUB_OPEN, SUB_WRITE, SUB_VERIFY, SUB_APPLY] {
        assert_eq!(decode(&cdb(sub, b"NGOE", 0)), Some(Cmd::Bad));
        assert_eq!(decode(&cdb(sub, &[0; 4], 0)), Some(Cmd::Bad));
    }
    // the main firmware's sub-commands and unknown ones are not ours
    for sub in [0u8, 1, 2, 5, 6, 7, 8, 9, 0x0F, 0xFF] {
        assert_eq!(decode(&cdb(sub, &KEY, 0)), Some(Cmd::Bad), "sub {sub}");
    }
    let mut p = cdb(SUB_INFO, &KEY, 0);
    p[0] = 0x52;
    assert_eq!(decode(&p), None);
}

#[test]
fn map_rules() {
    assert_eq!(map_ok(&good(), MAXF), Ok(()));
    let bad = |m: Map| assert_eq!(map_ok(&m, MAXF), Err(Why::BadMap), "{m:?}");
    // size: a whole number of sectors, a header and a payload sector, not
    // more than the largest filled image
    bad(map_of(&[(cl(10), 800)], 512));
    bad(map_of(&[(cl(10), 800)], 1023));
    bad(map_of(&[(cl(10), 800)], 2000));
    bad(map_of(&[(cl(10), 800)], MAXF + 512));
    assert_eq!(map_ok(&map_of(&[(cl(10), 8)], 1024), MAXF), Ok(()));
    // no runs / runs that do not cover the file
    bad(map_of(&[], MAXF));
    bad(map_of(&[(cl(10), 80), (cl(40), 64)], MAXF));
    // below the data area: the FAT, the reserved sectors, before the partition, the MBR
    bad(map_of(&[(16384 - 8, 8), (cl(10), 224)], MAXF));
    bad(map_of(&[(8224, 224)], MAXF));
    bad(map_of(&[(8192, 224)], MAXF));
    bad(map_of(&[(0, 224)], MAXF));
    // past the data area
    let end = 16384 + 100_000 * 8;
    bad(map_of(&[(end - 8, 224)], MAXF));
    // not on a cluster boundary
    bad(map_of(&[(cl(10) + 1, 224)], MAXF));
    // on the root directory's (first) cluster
    bad(map_of(&[(cl(2), 224)], MAXF));
    bad(map_of(&[(cl(1 + 2) - 8, 224)], MAXF));
    // two runs over the same sectors
    bad(map_of(&[(cl(10), 120), (cl(20), 112)], MAXF));
    bad(map_of(&[(cl(10), 112), (cl(10), 112)], MAXF));
    // a zero-length run
    bad(map_of(&[(cl(10), 0), (cl(40), 224)], MAXF));
    // a volume that makes no sense
    let mut m = good();
    m.vol.fat_lba = m.vol.data_lba;
    bad(m);
    let mut m = good();
    m.vol.part_lba = m.vol.fat_lba + 1;
    bad(m);
    let mut m = good();
    m.vol.spc = 0;
    bad(m);
    let mut m = good();
    m.n = MAX_EXT as u8 + 1;
    bad(m);
    // 16 runs are fine
    let ex: Vec<(u32, u32)> = (0..16).map(|i| (cl(10 + 4 * i), 16)).collect();
    assert_eq!(map_ok(&map_of(&ex, 200 * 512), MAXF), Ok(()));
}

#[test]
fn sector_map() {
    let m = good();
    assert_eq!(m.sectors(), 224);
    assert_eq!(lba_of(&m, 0), Some(cl(10)));
    assert_eq!(lba_of(&m, 79), Some(cl(10) + 79));
    assert_eq!(lba_of(&m, 80), Some(cl(40)));
    assert_eq!(lba_of(&m, 143), Some(cl(40) + 63));
    assert_eq!(lba_of(&m, 144), Some(cl(100)));
    assert_eq!(lba_of(&m, 223), Some(cl(100) + 79));
    // the rest of the last cluster is not the file's
    assert_eq!(lba_of(&m, 224), None);
    assert_eq!(lba_of(&m, u32::MAX), None);
    assert!(!lba_in_file(&m, cl(100) + 80));
    // lba_in_file is exactly the image of lba_of
    let mut hit = std::collections::HashSet::new();
    for i in 0..m.sectors() {
        let l = lba_of(&m, i).unwrap();
        assert!(lba_in_file(&m, l));
        assert!(hit.insert(l), "two file sectors on one card sector");
    }
    for l in 0..cl(120) {
        assert_eq!(lba_in_file(&m, l), hit.contains(&l), "lba {l}");
    }
}

// ---- the session ----------------------------------------------------------------------------------

fn header(len: u32, crc: u32) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..4].copy_from_slice(b"OGFW");
    h[4] = 3;
    h[20..24].copy_from_slice(&len.to_le_bytes());
    h[24..28].copy_from_slice(&crc.to_le_bytes());
    h
}

fn opened() -> Sess {
    let mut s = Sess::new();
    s.set_map(Some(good()), MAXF);
    assert_eq!(s.open(Some((vol(), 10, MAXF))), Ok(()));
    s
}

fn w(s: &mut Sess, idx: u32, d: &[u8; 512], hdr_ok: bool) -> Result<u32, Why> {
    let r = s.write(idx, d, hdr_ok, true);
    if r.is_ok() {
        s.write_done(true);
    }
    r
}

#[test]
fn open_needs_the_boots_file() {
    let mut s = Sess::new();
    assert_eq!(s.open(Some((vol(), 10, MAXF))), Err(Why::NotMapped));
    assert_eq!(s.write(1, &[0; 512], false, true), Err(Why::NotMapped));
    // a map that is not ours is dropped
    s.set_map(Some(map_of(&[(cl(2), 224)], MAXF)), MAXF);
    assert_eq!((s.map, s.err), (None, Why::BadMap));
    s.set_map(Some(good()), MAXF);
    // another card / volume, another file, another size
    let mut v2 = vol();
    v2.data_lba += 8;
    let mut v3 = vol();
    v3.vol_id ^= 1;
    for now in [None, Some((v2, 10, MAXF)), Some((v3, 10, MAXF)), Some((vol(), 11, MAXF)), Some((vol(), 10, MAXF - 512))] {
        assert_eq!(s.open(now), Err(Why::CardChanged));
        assert_eq!(s.st, St::Idle);
        assert_eq!(s.write(0, &[0; 512], false, true), Err(Why::NotOpen));
    }
    assert_eq!(s.open(Some((vol(), 10, MAXF))), Ok(()));
    assert_eq!(s.st, St::Open);
}

#[test]
fn header_last_protocol() {
    let mut s = opened();
    let crc = 0x1234_5678;
    let h = header(MAXF - 512, crc);
    // nothing but an invalid header first
    assert_eq!(s.write(5, &[1; 512], false, true), Err(Why::NotInvalidated));
    assert_eq!(s.write(0, &h, true, true), Err(Why::NotInvalidated));
    assert_eq!(w(&mut s, 0, &[0; 512], false), Ok(cl(10)));
    assert_eq!(s.st, St::Inval);
    for i in 1..224 {
        assert_eq!(w(&mut s, i, &[i as u8; 512], false), Ok(lba_of(&good(), i).unwrap()));
    }
    assert_eq!(s.write(224, &[0; 512], false, true), Err(Why::OutOfFile));
    // the real header before a verify
    assert_eq!(s.write(0, &h, true, true), Err(Why::NotVerified));
    assert_eq!(s.verify(crc), Ok(()));
    assert_eq!(s.verify_done(Some(crc)), Ok(()));
    assert_eq!((s.st, s.crc), (St::Verified, crc));
    // a header that is not this file's
    assert_eq!(s.write(0, &header(MAXF - 1024, crc), true, true), Err(Why::BadHeader));
    assert_eq!(s.write(0, &header(MAXF - 512, crc ^ 1), true, true), Err(Why::BadHeader));
    assert_eq!(s.write(0, &h, false, true), Err(Why::BadHeader));
    assert_eq!(s.st, St::Verified);
    assert_eq!(w(&mut s, 0, &h, true), Ok(cl(10)));
    assert_eq!(s.st, St::Committed);
    assert_eq!(s.apply_allowed(), Ok(()));
    // after the commit: payload only after invalidating again
    assert_eq!(s.write(3, &[0; 512], false, true), Err(Why::NotInvalidated));
    assert_eq!(s.write(0, &h, true, true), Err(Why::NotInvalidated));
}

#[test]
fn a_payload_write_after_the_verify_voids_it() {
    let mut s = opened();
    w(&mut s, 0, &[0; 512], false).unwrap();
    s.verify(9).unwrap();
    s.verify_done(Some(9)).unwrap();
    w(&mut s, 7, &[0; 512], false).unwrap();
    assert_eq!(s.st, St::Inval);
    assert_eq!(s.write(0, &header(MAXF - 512, 9), true, true), Err(Why::NotVerified));
    assert_eq!(s.apply_allowed(), Err(Why::Busy));
}

#[test]
fn verify_mismatch_and_errors() {
    let mut s = opened();
    assert_eq!(s.verify(1), Err(Why::NotInvalidated));
    w(&mut s, 0, &[0; 512], false).unwrap();
    s.verify(1).unwrap();
    assert_eq!(s.verify_done(Some(2)), Err(Why::Mismatch));
    assert_eq!(s.st, St::Inval);
    assert_eq!(s.verify_done(Some(1)), Err(Why::NotOpen), "no verify pending");
    s.verify(1).unwrap();
    assert_eq!(s.verify_done(None), Err(Why::Io));
    assert_eq!(s.st, St::Failed);
    assert_eq!(s.verify(1), Err(Why::NotOpen));
}

#[test]
fn a_failed_write_needs_a_new_open() {
    let mut s = opened();
    w(&mut s, 0, &[0; 512], false).unwrap();
    assert!(s.write(1, &[0; 512], false, true).is_ok());
    s.write_done(false);
    assert_eq!((s.st, s.err), (St::Failed, Why::Io));
    assert_eq!(s.write(2, &[0; 512], false, true), Err(Why::NotOpen));
    assert_eq!(s.apply_allowed(), Err(Why::Busy));
    assert_eq!(s.open(Some((vol(), 10, MAXF))), Ok(()));
    assert_eq!(s.write(2, &[0; 512], false, true), Err(Why::NotInvalidated));
    // card gone
    assert_eq!(s.write(0, &[0; 512], false, false), Err(Why::NoCard));
    assert_eq!(s.st, St::Failed);
    // a write_done without a write changes nothing
    let before = s;
    s.write_done(true);
    assert_eq!(s, before);
}

#[test]
fn apply_rules() {
    let size = MAXF;
    let ok = OnCard { hdr: Ok(true), len: size - 512, hdr_crc: 5, card_crc: Some(5), memo: false, allowed: true };
    assert_eq!(apply_verdict(size, 5, &ok), Ok(()));
    let t = |c: OnCard, want: u32, e: Why| assert_eq!(apply_verdict(size, want, &c), Err(e), "{c:?}");
    t(OnCard { hdr: Err(()), ..ok }, 5, Why::NotVerifiedOnCard);
    t(ok, 6, Why::NotVerifiedOnCard);
    t(OnCard { card_crc: Some(6), ..ok }, 5, Why::NotVerifiedOnCard);
    t(OnCard { card_crc: None, ..ok }, 5, Why::NotVerifiedOnCard);
    // the resident refuses bytes after the image: the image must fill the file
    t(OnCard { len: size - 1024, ..ok }, 5, Why::NotVerifiedOnCard);
    t(OnCard { len: u32::MAX, ..ok }, 5, Why::NotVerifiedOnCard);
    t(OnCard { hdr: Ok(false), ..ok }, 5, Why::Same);
    t(OnCard { memo: true, ..ok }, 5, Why::Refused);
    t(OnCard { allowed: false, ..ok }, 5, Why::NotAllowed);
    // not in the middle of a write
    let mut s = opened();
    assert_eq!(s.apply_allowed(), Err(Why::Busy));
    let mut idle = Sess::new();
    assert_eq!(idle.apply_allowed(), Err(Why::NotMapped));
    idle.set_map(Some(good()), MAXF);
    assert_eq!(idle.apply_allowed(), Ok(()));
    w(&mut s, 0, &[0; 512], false).unwrap();
    assert_eq!(s.apply_allowed(), Err(Why::Busy));
}

#[test]
fn info_and_version_layout() {
    let mut s = opened();
    w(&mut s, 0, &[0; 512], false).unwrap();
    let o = s.info(INFO_F_ALLOWED | INFO_F_CARD, 0x1_6200, 0xAABB_CCDD);
    assert_eq!(&o[..4], b"NGOF");
    assert_eq!((o[4], o[5], o[6], o[7]), (INFO_PROTO, St::Inval as u8, 0, 0x07));
    assert_eq!(u32::from_le_bytes(o[8..12].try_into().unwrap()), MAXF);
    assert_eq!(u32::from_le_bytes(o[12..16].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(o[20..24].try_into().unwrap()), 0x1_6200);
    assert_eq!(u32::from_le_bytes(o[24..28].try_into().unwrap()), 0xAABB_CCDD);
    assert_eq!(o[28], 3);
    let o = Sess::new().info(0, 0, 0);
    assert_eq!((o[5], o[7], o[28]), (0, 0, 0));
    let v = version_reply(0x0102, b"netgd-b4 0.1.1");
    assert_eq!(&v[..4], b"OGDM");
    assert_eq!((v[4], v[5], v[6], v[7]), (3, FEATURE_OGFW, 2, 1));
    assert_eq!(&v[8..22], b"netgd-b4 0.1.1");
    assert!(v[22..].iter().all(|&b| b == 0));
    assert_eq!(&version_reply(0, &[b'x'; 40])[8..], &[b'x'; 24][..]);
}

#[test]
fn payload_crc_is_zlib() {
    let mut c = PayloadCrc::new();
    c.feed(b"1234");
    c.feed(b"56789");
    assert_eq!(c.finish(), 0xCBF4_3926);
    assert_eq!(c.finish(), b1::crc32(b"123456789"));
}

// ---- the whole update over a card model, with a power cut at every step -----------------------------

/// The card: every sector the model has, by LBA.
struct Card {
    sec: std::collections::HashMap<u32, [u8; 512]>,
    writes_outside: u32,
}

/// What the boot after a power cut makes of the file (b4's check + the
/// resident): `Some(true)` the new application would be installed,
/// `Some(false)` the old one is still the file, None the file is refused
/// (header invalid) and the running application stays.
fn boot_sees(card: &Card, m: &Map, old: &[u8], new: &[u8]) -> Option<bool> {
    let mut file = Vec::new();
    for i in 0..m.sectors() {
        file.extend_from_slice(&card.sec[&lba_of(m, i).unwrap()]);
    }
    let h: [u8; 512] = file[..512].try_into().unwrap();
    let (len, crc) = header_fields(&h)?;
    // the header's own CRC (bootcore), modelled as "exactly the header the
    // tool builds for these fields"
    if h != header(len, crc) {
        return None;
    }
    if len + 512 != m.size || b1::crc32(&file[512..]) != crc {
        // a valid-looking header over a payload that does not match it:
        // never produced by the protocol (the resident would refuse it, but
        // it must not happen at all)
        panic!("header with a payload that is not its own");
    }
    if file == new {
        Some(true)
    } else if file == old {
        Some(false)
    } else {
        panic!("a valid file that is neither the old nor the new one");
    }
}

fn file_bytes(seed: u8, size: u32) -> Vec<u8> {
    let mut f: Vec<u8> = (0..size).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    let crc = b1::crc32(&f[512..]);
    f[..512].copy_from_slice(&header(size - 512, crc));
    f
}

/// The tool's steps (netgd-ogfput): open, invalidate, payload, verify,
/// header, apply check. `cut` = the number of card writes after which the
/// power goes (None: no cut). Returns the card.
fn run_update(cut: Option<u32>, glitch_at: Option<u32>) -> (Card, bool) {
    let m = good();
    let old = file_bytes(1, m.size);
    let new = file_bytes(2, m.size);
    let mut card = Card { sec: Default::default(), writes_outside: 0 };
    for i in 0..m.sectors() {
        let mut b = [0u8; 512];
        b.copy_from_slice(&old[i as usize * 512..][..512]);
        card.sec.insert(lba_of(&m, i).unwrap(), b);
    }
    let mut s = Sess::new();
    s.set_map(Some(m), MAXF);
    s.open(Some((vol(), 10, m.size))).unwrap();
    let mut n = 0u32;
    let mut put = |s: &mut Sess, card: &mut Card, idx: u32, d: &[u8; 512], hdr_ok: bool| -> bool {
        if cut == Some(n) {
            return false;
        }
        let lba = s.write(idx, d, hdr_ok, true).unwrap();
        if !lba_in_file(&m, lba) {
            card.writes_outside += 1;
        }
        let mut d2 = *d;
        if glitch_at == Some(n) {
            d2[17] ^= 0x40;
        }
        card.sec.insert(lba, d2);
        n += 1;
        // the read-back compare
        let back = card.sec[&lba];
        s.write_done(back == *d);
        back == *d
    };
    let blk = |i: u32| -> [u8; 512] { new[i as usize * 512..][..512].try_into().unwrap() };
    if !put(&mut s, &mut card, 0, &[0; 512], false) {
        return (card, false);
    }
    for i in 1..m.sectors() {
        if !put(&mut s, &mut card, i, &blk(i), false) {
            return (card, false);
        }
    }
    let want = b1::crc32(&new[512..]);
    s.verify(want).unwrap();
    let mut c = PayloadCrc::new();
    for i in 1..m.sectors() {
        c.feed(&card.sec[&lba_of(&m, i).unwrap()]);
    }
    if s.verify_done(Some(c.finish())).is_err() {
        return (card, false);
    }
    if !put(&mut s, &mut card, 0, &blk(0), true) {
        return (card, false);
    }
    assert_eq!(s.st, St::Committed);
    assert_eq!(s.apply_allowed(), Ok(()));
    let on = OnCard { hdr: Ok(true), len: m.size - 512, hdr_crc: want, card_crc: Some(c.finish()), memo: false, allowed: true };
    assert_eq!(apply_verdict(m.size, want, &on), Ok(()));
    (card, true)
}

#[test]
fn power_cut_at_every_write() {
    let m = good();
    let old = file_bytes(1, m.size);
    let new = file_bytes(2, m.size);
    let (card, done) = run_update(None, None);
    assert!(done);
    assert_eq!(card.writes_outside, 0);
    assert_eq!(boot_sees(&card, &m, &old, &new), Some(true));
    let total = m.sectors() + 1;
    for cut in 0..=total {
        let (card, done) = run_update(Some(cut), None);
        assert_eq!(card.writes_outside, 0);
        let seen = boot_sees(&card, &m, &old, &new);
        match cut {
            0 => assert_eq!(seen, Some(false), "nothing written yet: the old file"),
            c if c < total => assert_eq!((seen, done), (None, false), "cut after {c} writes: refused, old app runs"),
            _ => assert_eq!((seen, done), (Some(true), true)),
        }
    }
}

#[test]
fn a_sector_that_reads_back_wrong_stops_the_update() {
    let m = good();
    let old = file_bytes(1, m.size);
    let new = file_bytes(2, m.size);
    for g in [0u32, 1, 100, m.sectors()] {
        let (card, done) = run_update(None, Some(g));
        assert!(!done, "glitch at write {g}");
        // the header was never made valid over a damaged payload
        let seen = boot_sees(&card, &m, &old, &new);
        assert_eq!(seen, None, "glitch at write {g}");
    }
}

#[test]
fn streamed_data_out_pops() {
    assert!(pop_stream_ok(1, 1, 256));
    assert!(pop_stream_ok(32, 31, 256));
    assert!(!pop_stream_ok(0, 3, 256), "a level that is not there yet");
    assert!(!pop_stream_ok(33, 33, 256), "above the FIFO");
    assert!(pop_stream_ok(4, 4, 4));
    assert!(!pop_stream_ok(5, 4, 4), "the host wrote past the byte count");
    assert!(!pop_stream_ok(1, 1, 0));
    assert_eq!(XFER_PIO_WR & 0xFF, 0x04);
    assert_eq!(XFER_PIO_WR >> 8, psload::run6::XFER_OFF >> 8);
}
