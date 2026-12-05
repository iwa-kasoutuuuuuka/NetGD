//! `psload::run6h` with a Redump cue/bin set (R222): a synthetic cue through
//! `discimg::cue::parse`, the tracks pushed as B4's mount does (a GDI disc,
//! each track a range of its file), against the disc of the GDI conversion
//! of the same set (`cue2gdi.py`: pregaps cut, files renamed): the same
//! TOC, sessions, format and track lookup, and every sector read from the
//! same bytes.

use discimg::cue::{parse, CueSink};
use discimg::{Full, TrackDesc, TrackSink};
use psload::run6h::*;

const S: u32 = 2352;

/// (file, sectors)
const FILES: &[(&str, u32)] = &[("G (Track 1).bin", 1000), ("G (Track 2).bin", 700), ("G (Track 3).bin", 3000), ("G (Track 4).bin", 500), ("G (Track 5).bin", 1000)];
const CUE: &str = "REM SINGLE-DENSITY AREA\r\nFILE \"G (Track 1).bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n\
FILE \"G (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n\
REM HIGH-DENSITY AREA\r\nFILE \"G (Track 3).bin\" BINARY\r\n  TRACK 03 MODE1/2352\r\n    INDEX 01 00:00:00\r\n\
FILE \"G (Track 4).bin\" BINARY\r\n  TRACK 04 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n\
FILE \"G (Track 5).bin\" BINARY\r\n  TRACK 05 MODE1/2352\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:03:00\r\n";

/// B4's `Sink` for a cue: the disc and, per track, (file index, byte offset).
struct Mount {
    hd: HDisc,
    at: Vec<(usize, u32)>,
    file: usize,
}
impl TrackSink for Mount {
    type Error = Full;
    fn clear(&mut self) {}
    fn push(&mut self, d: &TrackDesc) -> Result<(), Full> {
        let tk = HTrk { no: d.number, ctrl: d.ctrl, ss: d.sector_size, lba: d.start_lba, count: d.sector_count, ..HTRK0 };
        self.hd.push(tk).map_err(|_| Full)?;
        self.at.push((self.file, d.file_offset));
        Ok(())
    }
}
impl CueSink for Mount {
    fn file(&mut self, name: &str) -> Option<u32> {
        self.file = FILES.iter().position(|f| f.0 == name)?;
        Some(FILES[self.file].1 * S)
    }
}

fn cue_disc() -> Mount {
    let mut m = Mount { hd: HDISC0, at: vec![], file: 0 };
    let i = parse(CUE.as_bytes(), &mut m).unwrap();
    assert!(i.hd && i.tracks == 5);
    m
}

/// The GDI `cue2gdi.py` writes: (lba, pregap sectors cut from the file).
const GDI: &[(u32, u32)] = &[(0, 0), (1150, 150), (45000, 0), (48150, 150), (48725, 225)];
fn gdi_disc() -> HDisc {
    let mut hd = HDISC0;
    for (i, &(lba, cut)) in GDI.iter().enumerate() {
        let audio = i == 1 || i == 3;
        // the firmware's count: the converted file's size / 2352
        hd.push(HTrk { no: i as u8 + 1, ctrl: if audio { 0 } else { 4 }, ss: 2352, lba, count: FILES[i].1 - cut, ..HTRK0 }).unwrap();
    }
    hd
}

#[test]
fn the_disc_is_the_gdi_conversions() {
    let m = cue_disc();
    let g = gdi_disc();
    assert_eq!(m.hd.tracks(), g.tracks());
    assert_eq!(m.hd.check(), GDI_OK);
    assert!(!m.hd.cdi);
    assert_eq!(m.hd.fmt(), 0x80);
    assert_eq!(m.hd.boot_lba(), 45000);
    assert_eq!(m.hd.leadout_lba(), 48725 + 775);
    for area in 0..2 {
        let (mut a, mut b) = ([0u8; REPLY_MAX], [0u8; REPLY_MAX]);
        toc_h(&m.hd, area, &mut a);
        toc_h(&g, area, &mut b);
        assert_eq!(a[..], b[..]);
    }
    for s in 0..4 {
        assert_eq!(ses_h(&m.hd, s, 0x02), ses_h(&g, s, 0x02));
    }
    // GET_TOC of the high-density area: tracks 3..5, the lead-out
    let mut a = [0u8; REPLY_MAX];
    toc_h(&m.hd, 1, &mut a);
    assert_eq!(a[8..12], [0x41, 0x00, 0xB0, 0x5E]); // track 3: data, FAD 45150
    assert_eq!(a[12..16], [0x01, 0x00, 0xBC, 0xAC]); // track 4: audio, FAD 48300
    assert_eq!(a[0..8], [0xFF; 8]);
}

/// Every FAD of the disc: the same track as the GDI's, and the sector's
/// bytes come from the same place (the cue's file at the pregap + n, the
/// converted file at n). The pregaps themselves belong to no track, as in
/// the GDI.
#[test]
fn every_sector_reads_from_the_same_bytes() {
    let m = cue_disc();
    let g = gdi_disc();
    let mut served = 0;
    for fad in 0..49_800u32 {
        let (a, b) = (m.hd.index_at(fad), g.index_at(fad));
        assert_eq!(a, b, "fad {fad}");
        let Some(i) = a else { continue };
        let t = &m.hd.t[i];
        let n = fad - t.fad();
        // B4's read: FILES[i].2 + n * ss into the track's file
        let (file, base) = m.at[i];
        let off = base + n * S;
        assert_eq!(file, i);
        assert!(off + S <= FILES[file].1 * S, "inside the file");
        // the conversion copied the file from `cut` sectors on
        assert_eq!(off, (GDI[i].1 + n) * S);
        served += 1;
    }
    assert_eq!(served, 1000 + 550 + 3000 + 350 + 775);
    // the audio pregap (FAD 1150..1300) and the last track's are gaps
    assert_eq!(m.hd.index_at(1150 + 149), None);
    assert_eq!(m.hd.index_at(1150 + 150).map(|i| m.hd.t[i].no), Some(2));
    assert_eq!(m.hd.index_at(48725 + 149), None);
}
