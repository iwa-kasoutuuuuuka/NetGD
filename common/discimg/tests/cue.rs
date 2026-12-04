//! `discimg::cue`: Redump-style GD-ROM cue sheets (synthetic: names and
//! sizes only, no image bytes) into the track table a GDI conversion of the
//! set gives (`netgd-images` `cue2gdi.py`: pregaps cut, LBA at INDEX 01).

use discimg::cue::{parse, CueInfo, CueSink, HD_LBA};
use discimg::{Error, Full, TrackDesc, TrackSink, MAX_NAME, TRACK_AUDIO, TRACK_MODE1};

const S: u32 = 2352;

/// The folder: (name, size in bytes). Names match as the firmware's lookup
/// does (FAT: without regard to ASCII case).
struct Folder {
    files: Vec<(String, u32)>,
    out: Vec<TrackDesc>,
    asked: Vec<String>,
    cleared: bool,
}
impl Folder {
    fn new(files: &[(&str, u32)]) -> Self {
        Folder { files: files.iter().map(|(n, s)| (n.to_string(), *s)).collect(), out: vec![], asked: vec![], cleared: false }
    }
}
impl TrackSink for Folder {
    type Error = Full;
    fn clear(&mut self) {
        self.out.clear();
        self.cleared = true;
    }
    fn push(&mut self, t: &TrackDesc) -> Result<(), Full> {
        if self.out.len() >= 99 {
            return Err(Full);
        }
        self.out.push(t.clone());
        Ok(())
    }
}
impl CueSink for Folder {
    fn file(&mut self, name: &str) -> Option<u32> {
        self.asked.push(name.to_string());
        self.files.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, s)| *s)
    }
}

/// (number, lba, ctrl, sector size, count, file, byte offset)
type Row<'a> = (u8, u32, u8, u16, u32, &'a str, u32);

fn rows(f: &Folder) -> Vec<(u8, u32, u8, u16, u32, String, u32)> {
    f.out.iter().map(|t| (t.number, t.start_lba, t.ctrl, t.sector_size, t.sector_count, t.filename.as_str().to_string(), t.file_offset)).collect()
}
fn check(f: &Folder, want: &[Row]) {
    let want: Vec<_> = want.iter().map(|r| (r.0, r.1, r.2, r.3, r.4, r.5.to_string(), r.6)).collect();
    assert_eq!(rows(f), want);
}
fn run(cue: &str, files: &[(&str, u32)]) -> (Result<CueInfo, Error<Full>>, Folder) {
    let mut f = Folder::new(files);
    let r = parse(cue.as_bytes(), &mut f);
    assert!(f.cleared);
    (r, f)
}

/// A Redump GD-ROM set: data + audio in the single-density area, data,
/// audio and a last data track (3 s pregap in its file) in the high-density
/// area.
const REDUMP: &str = r#"REM SINGLE-DENSITY AREA
FILE "Game Name (Japan) (Track 1).bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
FILE "Game Name (Japan) (Track 2).bin" BINARY
  TRACK 02 AUDIO
    INDEX 00 00:00:00
    INDEX 01 00:02:00
REM HIGH-DENSITY AREA
FILE "Game Name (Japan) (Track 3).bin" BINARY
  TRACK 03 MODE1/2352
    INDEX 01 00:00:00
FILE "Game Name (Japan) (Track 4).bin" BINARY
  TRACK 04 AUDIO
    INDEX 00 00:00:00
    INDEX 01 00:02:00
FILE "Game Name (Japan) (Track 5).bin" BINARY
  TRACK 05 MODE1/2352
    INDEX 00 00:00:00
    INDEX 01 00:03:00
"#;
const REDUMP_FILES: &[(&str, u32)] = &[
    ("Game Name (Japan) (Track 1).bin", 1000 * S),
    ("Game Name (Japan) (Track 2).bin", 700 * S),
    ("Game Name (Japan) (Track 3).bin", 3000 * S),
    ("Game Name (Japan) (Track 4).bin", 500 * S),
    ("Game Name (Japan) (Track 5).bin", 1000 * S),
];
const REDUMP_ROWS: &[Row] = &[
    (1, 0, 4, 2352, 1000, "Game Name (Japan) (Track 1).bin", 0),
    (2, 1150, 0, 2352, 550, "Game Name (Japan) (Track 2).bin", 150 * S),
    (3, 45000, 4, 2352, 3000, "Game Name (Japan) (Track 3).bin", 0),
    (4, 48150, 0, 2352, 350, "Game Name (Japan) (Track 4).bin", 150 * S),
    (5, 48725, 4, 2352, 775, "Game Name (Japan) (Track 5).bin", 225 * S),
];

#[test]
fn redump_gd_layout() {
    let (r, f) = run(REDUMP, REDUMP_FILES);
    assert_eq!(r, Ok(CueInfo { tracks: 5, hd: true }));
    check(&f, REDUMP_ROWS);
    assert_eq!(f.out[0].mode, TRACK_MODE1);
    assert_eq!(f.out[1].mode, TRACK_AUDIO);
    assert!(f.out.iter().all(|t| t.session == 0));
    // each file asked once, in order, by the name without quotes
    assert_eq!(f.asked, REDUMP_FILES.iter().map(|x| x.0).collect::<Vec<_>>());
    assert_eq!(HD_LBA, 45000);
}

/// What `cue2gdi.py` writes for the same set, through the GDI parser: the
/// same numbers, LBAs and CTRL; the cue's count is the GDI file's sectors
/// (the pregap cut off).
#[test]
fn same_table_as_the_gdi_conversion() {
    let (_, f) = run(REDUMP, REDUMP_FILES);
    let gdi = "5\n1 0 4 2352 track01.bin 0\n2 1150 0 2352 track02.raw 0\n3 45000 4 2352 track03.bin 0\n\
               4 48150 0 2352 track04.raw 0\n5 48725 4 2352 track05.bin 0\n";
    let g = discimg::gdi::parse_vec(gdi.as_bytes()).unwrap();
    assert_eq!(g.len(), f.out.len());
    for (c, g) in f.out.iter().zip(g.iter()) {
        assert_eq!((c.number, c.start_lba, c.ctrl, c.sector_size, c.mode), (g.number, g.start_lba, g.ctrl, g.sector_size, g.mode));
        // the converted file: the cue's file less the pregap
        let whole = REDUMP_FILES[c.number as usize - 1].1;
        assert_eq!(c.sector_count * S, whole - c.file_offset);
    }
}

/// Windows line endings, a BOM, tabs, odd spacing, lower / mixed case,
/// blank lines, extra lines (CATALOG, FLAGS, ISRC, TITLE, other REMs).
#[test]
fn whitespace_case_and_line_endings() {
    let cue = REDUMP
        .replace("FILE", "\t file")
        .replace("BINARY", "Binary  ")
        .replace("  TRACK", "\ttrack")
        .replace("    INDEX", " \t Index\t")
        .replace("MODE1/2352", "mode1/2352")
        .replace("AUDIO", "Audio\n    FLAGS DCP\n    ISRC ABCDE1234567\n")
        .replace("REM HIGH-DENSITY AREA", "\n\nrem   high-density   area\nREM COMMENT \"x\"\nTITLE \"FILE TRACK INDEX\"")
        .replace('\n', "\r\n");
    let cue = format!("\u{FEFF}CATALOG 0000000000000\r\n{cue}");
    let (r, f) = run(&cue, REDUMP_FILES);
    assert_eq!(r, Ok(CueInfo { tracks: 5, hd: true }));
    check(&f, REDUMP_ROWS);
}

/// A bare (unquoted) file name, and a name found on the card in another case.
#[test]
fn bare_names() {
    let cue = "FILE track01.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n\
               FILE TRACK02.BIN BINARY\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:02:00\n\
               REM HIGH-DENSITY AREA\nFILE track03.bin BINARY\nTRACK 03 MODE1/2352\nINDEX 01 00:00:00";
    let (r, f) = run(cue, &[("track01.bin", 600 * S), ("track02.bin", 525 * S), ("track03.bin", 100 * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 3, hd: true }));
    check(&f, &[(1, 0, 4, 2352, 600, "track01.bin", 0), (2, 750, 0, 2352, 375, "TRACK02.BIN", 150 * S), (3, 45000, 4, 2352, 100, "track03.bin", 0)]);
}

/// Every track in one file per area: a track ends at the next one's INDEX 00
/// (else its INDEX 01); the last at the file's end. Minutes pass 99.
#[test]
fn several_tracks_in_one_file() {
    let cue = "FILE \"sd.bin\" BINARY\n TRACK 01 MODE1/2352\n  INDEX 01 00:00:00\n TRACK 02 AUDIO\n  INDEX 00 00:08:00\n  INDEX 01 00:10:00\n\
               REM HIGH-DENSITY AREA\nFILE \"hd.bin\" BINARY\n TRACK 03 MODE1/2352\n  INDEX 01 00:00:00\n TRACK 04 AUDIO\n  INDEX 01 100:00:00\n  INDEX 02 100:30:00\n\
               TRACK 05 AUDIO\n  INDEX 00 100:59:74\n  INDEX 01 101:01:74\n";
    let hd = 460_000u32;
    let (r, f) = run(cue, &[("sd.bin", 1500 * S), ("hd.bin", hd * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 5, hd: true }));
    check(
        &f,
        &[
            (1, 0, 4, 2352, 600, "sd.bin", 0),
            (2, 750, 0, 2352, 750, "sd.bin", 750 * S),
            (3, 45000, 4, 2352, 450_000, "hd.bin", 0),
            (4, 45000 + 450_000, 0, 2352, 4499, "hd.bin", 450_000 * S),
            (5, 45000 + 454_649, 0, 2352, hd - 454_649, "hd.bin", 454_649 * S),
        ],
    );
    assert_eq!(f.asked, ["sd.bin", "hd.bin"]);
}

/// `PREGAP`: sectors in no file. The track and everything after move up.
#[test]
fn pregap_directive() {
    let cue = "FILE a.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nFILE b.bin BINARY\nTRACK 02 AUDIO\nPREGAP 00:02:00\nINDEX 01 00:00:00\n\
               REM HIGH-DENSITY AREA\nFILE c.bin BINARY\nTRACK 03 MODE1/2352\nINDEX 01 00:00:00\nFILE d.bin BINARY\nTRACK 04 AUDIO\nPREGAP 00:02:00\nINDEX 01 00:00:00\n\
               FILE e.bin BINARY\nTRACK 05 AUDIO\nINDEX 01 00:00:00\n";
    let (r, f) = run(cue, &[("a.bin", 600 * S), ("b.bin", 300 * S), ("c.bin", 1000 * S), ("d.bin", 200 * S), ("e.bin", 100 * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 5, hd: true }));
    check(
        &f,
        &[
            (1, 0, 4, 2352, 600, "a.bin", 0),
            (2, 750, 0, 2352, 300, "b.bin", 0),
            (3, 45000, 4, 2352, 1000, "c.bin", 0),
            (4, 46150, 0, 2352, 200, "d.bin", 0),
            (5, 46350, 0, 2352, 100, "e.bin", 0),
        ],
    );
}

/// Cooked data (`MODE1/2048`) counts its file in 2048-byte sectors.
#[test]
fn mode1_2048() {
    let cue = "FILE a.iso BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nFILE b.bin BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n\
               REM HIGH-DENSITY AREA\nFILE c.iso BINARY\nTRACK 03 MODE1/2048\nINDEX 01 00:00:00\n";
    let (r, f) = run(cue, &[("a.iso", 600 * 2048), ("b.bin", 300 * S), ("c.iso", 1000 * 2048 + 5)]);
    assert_eq!(r, Ok(CueInfo { tracks: 3, hd: true }));
    check(&f, &[(1, 0, 4, 2048, 600, "a.iso", 0), (2, 600, 0, 2352, 300, "b.bin", 0), (3, 45000, 4, 2048, 1000, "c.iso", 0)]);
    assert_eq!(f.out[0].mode, TRACK_MODE1);
}

/// A CD's cue (no high-density area) parses, and says so.
#[test]
fn a_cd_cue_is_flagged() {
    let cue = "FILE a.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:04:00\nINDEX 01 00:06:00\n";
    let (r, f) = run(cue, &[("a.bin", 1000 * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 2, hd: false }));
    check(&f, &[(1, 0, 4, 2352, 300, "a.bin", 0), (2, 450, 0, 2352, 550, "a.bin", 450 * S)]);
    // the marker after the last track changes nothing
    let (r, _) = run(&format!("{cue}REM HIGH-DENSITY AREA\n"), &[("a.bin", 1000 * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 2, hd: false }));
}

/// The single-density area longer than 45000 sectors: the high-density
/// area does not move down (as `cue2gdi.py`).
#[test]
fn hd_area_never_moves_down() {
    let cue = "FILE a.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nREM HIGH-DENSITY AREA\nFILE b.bin BINARY\nTRACK 03 MODE1/2352\nINDEX 01 00:00:00\n";
    let (_, f) = run(cue, &[("a.bin", 46000 * S), ("b.bin", 10 * S)]);
    assert_eq!(f.out[1].start_lba, 46000);
}

#[test]
fn a_missing_file_stops_the_parse() {
    let (r, f) = run(REDUMP, &REDUMP_FILES[..3]);
    assert_eq!(r, Err(Error::Read));
    // what came before was pushed (the firmware's sink records the miss)
    assert_eq!(f.out.len(), 3);
    assert_eq!(f.asked.len(), 4);
}

#[test]
fn refused_sheets() {
    let one = |body: &str| format!("FILE a.bin BINARY\n{body}");
    let files: &[(&str, u32)] = &[("a.bin", 1000 * S)];
    let bad = [
        String::new(),
        "REM HIGH-DENSITY AREA\n".into(),
        "TRACK 01 MODE1/2352\nINDEX 01 00:00:00\n".into(), // no FILE
        "FILE a.bin WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n".into(),
        "FILE a.bin\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n".into(),
        "FILE \"a.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n".into(), // no closing quote
        "FILE\n".into(),
        one(""),                                                      // no tracks
        one("TRACK 01 MODE2/2352\nINDEX 01 00:00:00\n"),              // a GD-ROM has no Mode 2
        one("TRACK 01 MODE1/2336\nINDEX 01 00:00:00\n"),
        one("TRACK 01\nINDEX 01 00:00:00\n"),
        one("TRACK 256 AUDIO\nINDEX 01 00:00:00\n"),
        one("TRACK x AUDIO\nINDEX 01 00:00:00\n"),
        one("TRACK 01 AUDIO\n"),                                      // no INDEX 01
        one("TRACK 01 AUDIO\nINDEX 00 00:00:00\n"),
        one("TRACK 01 AUDIO\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n"),
        one("TRACK 01 AUDIO\nINDEX 00 00:00:00\nFILE a.bin BINARY\n"),
        one("INDEX 01 00:00:00\n"),                                   // no TRACK
        one("PREGAP 00:02:00\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:00:00\nPOSTGAP 00:02:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:00\n"),                      // bad times
        one("TRACK 01 AUDIO\nINDEX 01 00:60:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:00:75\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:0a:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00::00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:00:00:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01 100000:00:00\n"),
        one("TRACK 01 AUDIO\nINDEX 01\n"),
        one("TRACK 01 AUDIO\nINDEX 01 00:13:25\n"),                   // starts at the file's end (1000)
        one("TRACK 01 AUDIO\nINDEX 01 00:14:00\n"),                   // past it
        one("TRACK 01 AUDIO\nINDEX 01 00:02:00\nTRACK 02 AUDIO\nINDEX 01 00:01:00\n"), // backwards
        one("TRACK 01 AUDIO\nINDEX 01 00:02:00\nTRACK 02 AUDIO\nINDEX 00 00:20:00\nINDEX 01 00:22:00\n"), // past the file
        one("TRACK 01 MODE1/2352\nINDEX 01 00:00:00\nTRACK 02 MODE1/2048\nINDEX 01 00:02:00\n"), // two sizes in a file
    ];
    for b in &bad {
        let (r, _) = run(b, files);
        assert_eq!(r, Err(Error::Parse), "{b:?}");
    }
}

/// Small numbers are not misread: an INDEX time above 99 minutes is fine,
/// a truncated last file floors (as a GDI's track does).
#[test]
fn edges() {
    let (r, f) = run("FILE a.bin BINARY\nTRACK 99 AUDIO\nINDEX 01 00:00:00", &[("a.bin", 10 * S + 2351)]);
    assert_eq!(r, Ok(CueInfo { tracks: 1, hd: false }));
    check(&f, &[(99, 0, 0, 2352, 10, "a.bin", 0)]);
    // an empty file holds no track
    let (r, _) = run("FILE a.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00", &[("a.bin", 2351)]);
    assert_eq!(r, Err(Error::Parse));
}

#[test]
fn names() {
    // as long as a name may be, with blanks
    let long = format!("{} (Track 01).bin", "N".repeat(MAX_NAME - 15));
    assert_eq!(long.len(), MAX_NAME);
    let cue = format!("FILE \"{long}\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n");
    let (r, f) = run(&cue, &[(&long, 10 * S)]);
    assert_eq!(r, Ok(CueInfo { tracks: 1, hd: false }));
    assert_eq!(f.out[0].filename.as_str(), long);
    // one byte more
    let cue = format!("FILE \"{long}x\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n");
    assert_eq!(run(&cue, &[]).0, Err(Error::NameTooLong));
    // a byte >= 0x80 is widened as the GDI parser does (two bytes of the
    // name; the firmware's long-name matcher folds it back)
    let cue = b"FILE \"Pok\xC3\xA9.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    let mut f = Folder::new(&[]);
    assert_eq!(parse(cue, &mut f), Err(Error::Read));
    let g = discimg::gdi::parse_vec(b"1\n1 0 0 2352 \"Pok\xC3\xA9.bin\" 0\n").unwrap();
    assert_eq!(f.asked[0], g[0].filename.as_str());
}

/// A sink that refuses a track: its error comes back untouched.
#[test]
fn sink_error_is_passed_on() {
    let mut body = String::from("FILE a.bin BINARY\n");
    for i in 0..100u32 {
        body += &format!("TRACK {} AUDIO\nINDEX 01 {:02}:{:02}:00\n", i + 1, i / 60, i % 60);
    }
    let (r, f) = run(&body, &[("a.bin", 100_000 * S)]);
    assert_eq!(r, Err(Error::Sink(Full)));
    assert_eq!(f.out.len(), 99);
}
