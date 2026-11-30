//! `psload::run6h` with a CDI (B4's MIL-CD path): synthetic DiscJuggler
//! descriptors (the layout of `discimg`'s own CDI tests; no image bytes)
//! parsed by `discimg::cdi::parse_info`, the tracks pushed as B4's mount
//! does (`HTrk::cd`), then TOC / REQ_SES against `discimg::atapi`'s CDI
//! answers byte for byte, the format nibble (SECNR), the sector map
//! (2048 / 2336 / 2352, Mode 1 / Mode 2 Form 1) and the boot reads the BIOS
//! sends for a MIL-CD (F0 §2: REQ_SES 0 / 2, CD_READ 0x28 by DMA).

use discimg::atapi;
use discimg::cdi::parse_info;
use discimg::{TrackDesc, VecSink};
use psload::run6h::*;

/// (pregap, sector_count, start_lba, total_length, read_mode, control, desc mode)
type T = (u32, u32, u32, u32, u32, u32, u32);

fn build(sessions: &[Vec<T>]) -> Vec<u8> {
    let mut f = vec![0xAAu8; 1000];
    let desc_start = f.len();
    f.push(sessions.len() as u8);
    for s in sessions {
        f.extend_from_slice(&[0, s.len() as u8, 0, 0, 0, 0, 0]);
        for (i, t) in s.iter().enumerate() {
            let mut h = vec![0x11u8; 25];
            h[24] = 4;
            f.extend_from_slice(&h);
            f.extend_from_slice(b"NAME");
            f.extend_from_slice(&[0x22u8; 31]);
            let mut d = vec![0u8; if i + 1 == s.len() { 188 } else { 180 }];
            d[2..6].copy_from_slice(&t.0.to_le_bytes());
            d[6..10].copy_from_slice(&t.1.to_le_bytes());
            d[16..20].copy_from_slice(&t.6.to_le_bytes());
            d[32..36].copy_from_slice(&t.2.to_le_bytes());
            d[36..40].copy_from_slice(&t.3.to_le_bytes());
            d[56..60].copy_from_slice(&t.4.to_le_bytes());
            d[60..64].copy_from_slice(&t.5.to_le_bytes());
            f.extend_from_slice(&d);
        }
    }
    f.extend_from_slice(&[0u8; 7]);
    f.extend_from_slice(&[0u8; 56]);
    f.extend_from_slice(&[0x33u8; 40]);
    f.extend_from_slice(&0x8000_0006u32.to_le_bytes());
    let len = (f.len() - desc_start + 4) as u32;
    f.extend_from_slice(&len.to_le_bytes());
    f
}

/// The disc B4 builds from a CDI, and discimg's view of it.
fn disc_of(f: &[u8]) -> (HDisc, Vec<TrackDesc>, u8) {
    let mut sink = VecSink::new();
    let info = parse_info(
        f.len() as u32,
        |off, buf| {
            buf.copy_from_slice(f.get(off as usize..off as usize + buf.len()).ok_or(())?);
            Ok(())
        },
        &mut sink,
    )
    .unwrap();
    let v: Vec<TrackDesc> = sink.0.iter().cloned().collect();
    let mut hd = hdisc_cdi(info.sessions, info.boot_track);
    for t in &v {
        hd.push(HTrk::cd(t.number, t.ctrl, t.sector_size, t.start_lba, t.sector_count, t.mode, t.session)).unwrap();
    }
    assert_eq!(hd.check(), GDI_OK);
    (hd, v, info.sessions)
}

fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
fn rd_cdb(fl: u8, fad: u32, cnt: u32) -> [u8; 12] {
    pkt(&[0x30, fl, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8, 0, 0, 0, (cnt >> 16) as u8, (cnt >> 8) as u8, cnt as u8, 0])
}

// The common homebrew MIL-CD (mkdcdisc / DiscJuggler): session 1 one audio
// track (2352), session 2 one Mode 2 data track stored 2336 per sector,
// data LBA 11702 (FAD 11852, as F0's savemgr_test.cdi).
const AUDIO: T = (150, 11_400, 0, 11_550, 2, 0, 0);
const DATA2: T = (150, 20_000, 11_702, 20_150, 1, 4, 2);

fn check_answers(hd: &HDisc, v: &[TrackDesc], nses: u8) {
    let boot = hd.boot_lba();
    assert_eq!(boot, atapi::cdi_boot_area_lba(v, hd.boot_no));
    assert_eq!(hd.leadout_lba(), atapi::leadout_lba(v, true));
    for area in 0..2u8 {
        let mut want = [0u8; 408];
        atapi::build_toc(v, true, boot, area, &mut want);
        let mut got = [0u8; 408];
        toc_h(hd, area, &mut got);
        assert_eq!(got[..], want[..], "area {area}");
    }
    for s in 0..5u8 {
        assert_eq!(ses_h(hd, s, 0x02), atapi::req_ses_reply(v, true, boot, nses, s, 0x02), "ses {s}");
    }
    assert_eq!(hd.fmt(), atapi::disc_format(v, true));
}

#[test]
fn mil_cd_answers_match_discimg() {
    let f = build(&[vec![AUDIO], vec![DATA2]]);
    let (hd, v, n) = disc_of(&f);
    assert!(hd.cdi);
    assert_eq!((hd.nt, hd.nses, hd.boot_no, hd.boot_lba()), (2, 2, 2, 11_702));
    check_answers(&hd, &v, n);
    // CD-ROM XA: SECNR 0x22 in standby (E2's D2 format), REQ_STAT 0x2F.
    assert_eq!(hd.fmt(), 0x20);
    let e = eff_variant_hd(0, &hd);
    assert!(variant_ok_g(e));
    let d = drv_new(e);
    assert_eq!(secnr_word(&d), 0x1422);
    let mut o = [0u8; REPLY_MAX];
    stat_h(&hd, &d, &mut o);
    assert_eq!(o[1], 0x2F);
    // REQ_SES 0: two sessions, lead-out FAD 11702 + 20000 + 150.
    assert_eq!(ses_h(&hd, 0, 2), Some([2, 0, 2, 0x00, 0x7C, 0x6C]));
    // REQ_SES 2: track 2 at FAD 11852 (0x2E4C), as F0 §2 #12.
    assert_eq!(ses_h(&hd, 2, 2), Some([2, 0, 2, 0x00, 0x2E, 0x4C]));
    assert_eq!(ses_h(&hd, 3, 2), None);
}

#[test]
fn mil_cd_boot_reads() {
    let f = build(&[vec![AUDIO], vec![DATA2]]);
    let (hd, _, _) = disc_of(&f);
    let mut d = drv_new(eff_variant_hd(0, &hd));
    let p = |d: &mut Drv, feat: u8, cdb: [u8; 12]| plan_h(d, &hd, 0, 0, PACKET, feat, 0, &cdb, 1_000);
    // F0 §2 #13..17: 0x28 (data only, Mode 2 Form 1) by DMA.
    assert_eq!(p(&mut d, 1, rd_cdb(0x28, 11_852, 7)), HAct::Dma { fad: 11_852, cnt: 7 });
    assert_eq!(p(&mut d, 1, rd_cdb(0x28, 11_859, 9)), HAct::Dma { fad: 11_859, cnt: 9 });
    assert_eq!(p(&mut d, 1, rd_cdb(0x28, 11_868, 1)), HAct::Dma { fad: 11_868, cnt: 1 });
    assert_eq!(p(&mut d, 1, rd_cdb(0x28, 12_000, 1990)), HAct::Dma { fad: 12_000, cnt: 1990 });
    // Any type is fine; Mode 1 (0x24) on a Mode 2 track: CHECK 5/64.
    assert_eq!(p(&mut d, 1, rd_cdb(0x20, 11_852, 1)), HAct::Dma { fad: 11_852, cnt: 1 });
    assert!(matches!(p(&mut d, 1, rd_cdb(0x24, 11_852, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_BAD_MODE, 0]);
    // The audio session: CHECK 5/64; past the end: 5/21.
    assert!(matches!(p(&mut d, 1, rd_cdb(0x28, 150, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_BAD_MODE, 0]);
    assert!(matches!(p(&mut d, 1, rd_cdb(0x28, 11_852 + 19_999, 2)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_RANGE, 0]);
    // The sector map: 2336 per sector, the 2048 after the 8-byte subheader.
    assert_eq!(locate(&hd, 11_852), Some((1, 8)));
    assert_eq!(locate(&hd, 11_853), Some((1, 2336 + 8)));
    assert_eq!(locate(&hd, 150), Some((0, 16)));
    // The boot area's IP.BIN and the 1ST_READ candidate (the summary's rule).
    let boot = hd.boot_lba() + 150;
    assert!(psload::b4::is_ip_read(boot, 11_852) && psload::b4::is_ip_read(boot, 11_859));
    assert!(psload::b4::is_big_read(boot, 12_000, 1990));
}

#[test]
fn file_offsets_of_the_tracks() {
    // discimg's file offsets: track 2's data starts after track 1's whole
    // stored length (pregap included) and its own pregap.
    let f = build(&[vec![AUDIO], vec![DATA2]]);
    let (_, v, _) = disc_of(&f);
    assert_eq!(v[0].file_offset, 150 * 2352);
    assert_eq!(v[1].file_offset, 11_550 * 2352 + 150 * 2336);
}

#[test]
fn mode1_cdi_is_cd_rom() {
    // One session, one Mode 1 track stored 2048 (read_mode 0).
    let f = build(&[vec![(150, 3000, 0, 3150, 0, 4, 1)]]);
    let (hd, v, n) = disc_of(&f);
    check_answers(&hd, &v, n);
    assert_eq!(hd.fmt(), 0x10);
    let mut d = drv_new(eff_variant_hd(0, &hd));
    assert_eq!(secnr_word(&d), 0x1412);
    let p = |d: &mut Drv, cdb: [u8; 12]| plan_h(d, &hd, 0, 0, PACKET, 1, 0, &cdb, 1_000);
    assert_eq!(p(&mut d, rd_cdb(0x24, 150, 16)), HAct::Dma { fad: 150, cnt: 16 });
    assert!(matches!(p(&mut d, rd_cdb(0x28, 150, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(locate(&hd, 151), Some((0, 2048)));
    assert_eq!(ses_h(&hd, 1, 2), Some([2, 0, 1, 0, 0, 150]));
    assert_eq!(ses_h(&hd, 2, 2), None);
}

#[test]
fn mode2_raw_2352() {
    let f = build(&[vec![AUDIO], vec![(150, 500, 11_702, 650, 2, 4, 2)]]);
    let (hd, v, n) = disc_of(&f);
    check_answers(&hd, &v, n);
    assert_eq!(locate(&hd, 11_852), Some((1, 24)));
    assert_eq!(hd.t[1].user_off(), 24);
}

#[test]
fn gdi_unchanged() {
    // A GDI track keeps 2336 refused, Mode 1 data, the GD format.
    let mut hd = HDISC0;
    assert_eq!(hd.push(HTrk { no: 1, ctrl: 4, ss: 2336, lba: 0, count: 1, ..HTRK0 }), Err(GDI_SIZE));
    hd.push(HTrk { no: 1, ctrl: 4, ss: 2352, lba: 0, count: 10, ..HTRK0 }).unwrap();
    assert_eq!(hd.t[0].tmode(), psload::run6e::TM_MODE1);
    assert_eq!(hd.t[0].user_off(), 16);
    assert_eq!(hd.fmt(), 0x80);
    assert_eq!(eff_variant_hd(0, &hd), eff_variant(0));
    // A CDI disc takes 2336.
    let mut c = hdisc_cdi(1, 1);
    assert!(c.push(HTrk::cd(1, 4, 2336, 0, 1, 2, 1)).is_ok());
}

/// A real CDI on this machine (NETGD_CDI=path; never in the repository):
/// the descriptor parses, the disc checks, the tracks fit the file. Prints
/// the layout only.
#[test]
fn real_cdi_when_present() {
    let Ok(path) = std::env::var("NETGD_CDI") else {
        eprintln!("skip: NETGD_CDI not set");
        return;
    };
    for path in path.split(';') {
        use std::io::{Read, Seek, SeekFrom};
        let mut fh = std::fs::File::open(path).expect("open");
        let len = fh.metadata().unwrap().len() as u32;
        let mut sink = VecSink::new();
        let info = parse_info(
            len,
            |off, buf| {
                fh.seek(SeekFrom::Start(off as u64)).map_err(|_| ())?;
                fh.read_exact(buf).map_err(|_| ())
            },
            &mut sink,
        )
        .expect("parse");
        let mut hd = hdisc_cdi(info.sessions, info.boot_track);
        let mut offs: Vec<u32> = Vec::new();
        for t in sink.0.iter() {
            offs.push(t.file_offset);
            let end = t.file_offset as u64 + t.sector_count as u64 * t.sector_size as u64;
            eprintln!(
                "{path}: trk {} ses {} lba {} count {} ss {} mode {} ctrl {} off {} end {} (file {})",
                t.number, t.session, t.start_lba, t.sector_count, t.sector_size, t.mode, t.ctrl, t.file_offset, end, len
            );
            assert!(end <= len as u64);
            hd.push(HTrk::cd(t.number, t.ctrl, t.sector_size, t.start_lba, t.sector_count, t.mode, t.session)).unwrap();
        }
        assert_eq!(hd.check(), GDI_OK);
        eprintln!(
            "{path}: sessions {} boot track {} boot lba {} fmt 0x{:02x} lead-out {}",
            hd.nses,
            hd.boot_no,
            hd.boot_lba(),
            hd.fmt(),
            hd.leadout_lba()
        );
        check_content(path, &mut fh, &hd, &offs);
    }
}

/// B-1: what the firmware would send for the boot reads, from the same
/// positions (`locate` + the track's `file_offset`, as `b4_card::read_sector`).
/// Prints markers and FADs only (never the image's bytes).
fn check_content(path: &str, fh: &mut std::fs::File, hd: &HDisc, offs: &[u32]) {
    use std::io::{Read, Seek, SeekFrom};
    let mut sector = |fad: u32| -> [u8; 2048] {
        let (ti, off) = locate(hd, fad).unwrap_or_else(|| panic!("{path}: FAD {fad} not on the disc"));
        let mut b = [0u8; 2048];
        fh.seek(SeekFrom::Start(offs[ti] as u64 + off as u64)).unwrap();
        fh.read_exact(&mut b).unwrap();
        b
    };
    let boot = hd.boot_lba() + 150;
    // The BIOS reads IP.BIN at the REQ_SES 2 FAD (the boot FAD).
    let ses2 = ses_h(hd, if hd.nses >= 2 { 2 } else { 1 }, 2).unwrap();
    let ses2_fad = (ses2[3] as u32) << 16 | (ses2[4] as u32) << 8 | ses2[5] as u32;
    assert_eq!(ses2_fad, boot, "{path}: REQ_SES FAD is the boot FAD");
    let ip = sector(boot);
    assert_eq!(&ip[..16], b"SEGA SEGAKATANA ", "{path}: IP.BIN marker at FAD {boot}");
    let boot_name: String = ip[0x60..0x70].iter().map(|&c| c as char).collect();
    // IP.BIN's 16 sectors: all on the boot track, all CD_READ 0x28 by DMA.
    let mut d = drv_new(eff_variant_hd(0, hd));
    for (f, n) in [(boot, 7u32), (boot + 7, 9)] {
        let a = plan_h(&mut d, hd, 0, 0, PACKET, 1, 0, &rd_cdb(0x28, f, n), 1_000);
        assert_eq!(a, HAct::Dma { fad: f, cnt: n }, "{path}: IP.BIN read {f}+{n}");
    }
    // The PVD at boot + 16 (the session's ISO9660, absolute LBAs).
    let pvd = sector(boot + 16);
    assert_eq!((pvd[0], &pvd[1..6]), (1, &b"CD001"[..]), "{path}: PVD at FAD {}", boot + 16);
    let rec = &pvd[156..190];
    let root_lba = u32::from_le_bytes(rec[2..6].try_into().unwrap());
    let root_len = u32::from_le_bytes(rec[10..14].try_into().unwrap());
    // The root directory: find 1ST_READ.BIN (the IP.BIN's boot file name).
    let want = boot_name.trim_end().to_ascii_uppercase();
    let mut found = None;
    for k in 0..root_len.div_ceil(2048) {
        let s = sector(root_lba + 150 + k);
        let mut i = 0usize;
        while i < 2048 && s[i] != 0 {
            let l = s[i] as usize;
            let nl = s[i + 32] as usize;
            let name: String = s[i + 33..i + 33 + nl].iter().map(|&c| c as char).collect();
            let name = name.split(';').next().unwrap().to_ascii_uppercase();
            if name == want {
                let lba = u32::from_le_bytes(s[i + 2..i + 6].try_into().unwrap());
                let len = u32::from_le_bytes(s[i + 10..i + 14].try_into().unwrap());
                found = Some((lba, len));
            }
            i += l;
        }
    }
    let (lba, len) = found.unwrap_or_else(|| panic!("{path}: {want} not in the root"));
    let (f0, n) = (lba + 150, len.div_ceil(2048));
    let (t0, t1) = (hd.track_at(f0).copied(), hd.track_at(f0 + n - 1).copied());
    let (t0, t1) = (t0.expect("1ST_READ start on a track"), t1.expect("1ST_READ end on a track"));
    assert_eq!(t0.no, t1.no, "{path}: 1ST_READ on one track");
    assert!(t0.data() && t0.tmode() == psload::run6e::TM_MODE2, "{path}: 1ST_READ on a Mode 2 data track");
    // The BIOS's big read (one CD_READ 0x28 by DMA over the extent).
    let a = plan_h(&mut d, hd, 0, 0, PACKET, 1, 0, &rd_cdb(0x28, f0, n), 1_000);
    assert_eq!(a, HAct::Dma { fad: f0, cnt: n }, "{path}: 1ST_READ read");
    // The first and last sectors read (the positions exist in the file).
    let _ = sector(f0);
    let _ = sector(f0 + n - 1);
    eprintln!(
        "{path}: B-1 ok: IP.BIN 'SEGA SEGAKATANA' at FAD {boot} (REQ_SES {}), PVD CD001 at FAD {}, root FAD {} ({} B), boot file {want} FAD {f0}..{} ({n} sectors) on track {} session {} (boot track {})",
        if hd.nses >= 2 { 2 } else { 1 },
        boot + 16,
        root_lba + 150,
        root_len,
        f0 + n - 1,
        t0.no,
        t0.ses,
        hd.boot_no
    );
}
