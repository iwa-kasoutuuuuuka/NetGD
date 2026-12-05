//! CUE sheet parser for Redump-style GD-ROM cue/bin sets.
//!
//! A Redump GD-ROM cue lists the single-density area (track 1 data, track 2
//! audio) and, after the line `REM HIGH-DENSITY AREA`, the high-density area
//! (track 3.. from LBA 45000), normally one `FILE` per track:
//!
//! ```text
//! REM SINGLE-DENSITY AREA
//! FILE "Game (Track 1).bin" BINARY
//!   TRACK 01 MODE1/2352
//!     INDEX 01 00:00:00
//! FILE "Game (Track 2).bin" BINARY
//!   TRACK 02 AUDIO
//!     INDEX 00 00:00:00
//!     INDEX 01 00:02:00
//! REM HIGH-DENSITY AREA
//! FILE "Game (Track 3).bin" BINARY
//!   TRACK 03 MODE1/2352
//!     INDEX 01 00:00:00
//! ```
//!
//! The files lie on the disc one after the other (the first at LBA 0, the
//! first of the high-density area at LBA 45000). A track starts at its
//! `INDEX 01`: the sectors a file holds before it (the `INDEX 00` pregap)
//! are skipped by [`TrackDesc::file_offset`], so the track table is the one
//! a GDI conversion of the set gives (pregaps cut, the LBA moved to
//! `INDEX 01`) without copying a byte. A track ends where the next track of
//! the same file begins (its `INDEX 00`, else its `INDEX 01`), else at the
//! end of its file, so a single-file cue works too.
//!
//! The parser needs each file's size ([`CueSink::file`]) and pushes complete
//! tracks: `start_lba`, `sector_count` and `file_offset` are all set.
//!
//! Accepted: `AUDIO`, `MODE1/2352`, `MODE1/2048` tracks in `BINARY` files;
//! `PREGAP` (sectors that are in no file: everything after moves up).
//! Refused ([`Error::Parse`]): other track modes, other file types, `POSTGAP`,
//! a track without `INDEX 01`, a track that does not fit its file, a sheet
//! without tracks. Keywords are matched without regard to case; blank lines,
//! `\r\n`, tabs, a UTF-8 BOM and unknown lines (`REM`, `CATALOG`, `FLAGS`,
//! `TITLE`, ...) are skipped.

use crate::gdi::{trim, SplitLines, SplitWS};
use crate::{Error, String, TrackDesc, TrackSink};

/// LBA of the high-density area's first sector.
pub const HD_LBA: u32 = 45_000;

/// A [`TrackSink`] that can also size the files a cue names.
pub trait CueSink: TrackSink {
    /// Size in bytes of the file `name` (as written in the cue, quotes
    /// removed), or `None` if it is not there: the parse then stops with
    /// [`Error::Read`]. Called once per `FILE` line, before that file's
    /// tracks are pushed.
    fn file(&mut self, name: &str) -> Option<u32>;
}

/// What a parsed cue is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueInfo {
    /// Tracks pushed.
    pub tracks: u8,
    /// The sheet has a `REM HIGH-DENSITY AREA` line with a track after it:
    /// a GD-ROM dump. Without it the sheet is a CD's.
    pub hd: bool,
}

#[inline(never)]
fn kw(tok: Option<&[u8]>, word: &[u8]) -> bool {
    tok.is_some_and(|t| t.eq_ignore_ascii_case(word))
}

/// Up to three decimal numbers separated by `:` (`mm:ss:ff`, or a plain
/// number), digits only, each below 100,000; the count of numbers.
#[inline(never)]
fn nums(tok: Option<&[u8]>) -> Option<([u32; 3], usize)> {
    let mut v = [0u32; 3];
    let mut i = 0;
    let mut digits = false;
    for &b in tok? {
        if b == b':' {
            i += 1;
            if i > 2 || !digits {
                return None;
            }
            digits = false;
        } else {
            let d = b.wrapping_sub(b'0') as u32;
            if d > 9 || v[i] > 9999 {
                return None;
            }
            v[i] = v[i] * 10 + d;
            digits = true;
        }
    }
    if digits {
        Some((v, i + 1))
    } else {
        None
    }
}

/// A plain decimal number (a track or index number).
fn dec(tok: Option<&[u8]>) -> Option<u32> {
    match nums(tok)? {
        (v, 1) => Some(v[0]),
        _ => None,
    }
}

/// `mm:ss:ff` in sectors (minutes may pass 99).
fn msf(tok: Option<&[u8]>) -> Option<u32> {
    match nums(tok)? {
        ([m, s, f], 3) if s < 60 && f < 75 => Some((m * 60 + s) * 75 + f),
        _ => None,
    }
}

/// No value (a track number, an index time).
const NONE: u32 = u32::MAX;

/// Parse `data` (the whole `.cue` text) into `sink`. See the module text.
pub fn parse<S: CueSink>(data: &[u8], sink: &mut S) -> Result<CueInfo, Error<S::Error>> {
    sink.clear();
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let mut lines = SplitLines::new(data);

    // The track waiting for its end (`open`), in place: its `filename` is
    // the current file's name whether a track is open or not (one name on
    // the stack, as the firmware's is small). While it is open its
    // `file_offset` is its INDEX 01 in sectors of the file.
    let mut d = TrackDesc {
        number: 0,
        start_lba: 0,
        ctrl: 0,
        sector_size: 0,
        sector_count: 0,
        filename: String::new(),
        file_offset: 0,
        session: 0,
        mode: 0,
    };
    let mut open = false;
    let mut have_file = false;
    let mut fbytes = 0u32;
    let mut file_ss = 0u32; // sector size of the file's tracks (0: none yet)
    let mut base = 0u32; // LBA of the current file's first sector
    // TRACK seen, INDEX 01 not yet: its number (else NONE), CTRL, INDEX 00
    let mut cur = NONE;
    let mut cur_ctrl = 0u8;
    let mut idx0 = NONE;
    let mut info = CueInfo { tracks: 0, hd: false };
    let mut hd_next = false;

    loop {
        let line = lines.next();
        let eof = line.is_none();
        let mut f = SplitWS::new(trim(line.unwrap_or(b"")));
        let key = f.next();
        let is_file = kw(key, b"FILE");
        // Where the open track ends (NONE: it stays open; 0: at its file's
        // end), and where the track declared by `cur` then opens.
        let mut end = NONE;
        let mut next = 0;

        if eof || is_file {
            if cur != NONE {
                return Err(Error::Parse); // a track without INDEX 01
            }
            end = 0;
        } else if kw(key, b"REM") {
            hd_next |= kw(f.next(), b"HIGH-DENSITY");
        } else if kw(key, b"TRACK") {
            let no = dec(f.next()).filter(|&n| n <= 255).ok_or(Error::Parse)?;
            let mode = f.next();
            let ss = if kw(mode, b"MODE1/2048") { 2048 } else { 2352 };
            cur_ctrl = if kw(mode, b"AUDIO") { 0 } else { 4 };
            // One sector size per file (index times count the file's sectors).
            if !(kw(mode, b"AUDIO") || kw(mode, b"MODE1/2352") || ss == 2048)
                || !have_file
                || cur != NONE
                || (file_ss != 0 && file_ss != ss)
            {
                return Err(Error::Parse);
            }
            if hd_next && file_ss == 0 {
                base = base.max(HD_LBA);
                hd_next = false;
                info.hd = true;
            }
            file_ss = ss;
            cur = no;
            idx0 = NONE;
        } else if kw(key, b"PREGAP") && cur != NONE {
            base = msf(f.next()).and_then(|g| base.checked_add(g)).ok_or(Error::Parse)?;
        } else if kw(key, b"PREGAP") || kw(key, b"POSTGAP") {
            return Err(Error::Parse);
        } else if kw(key, b"INDEX") {
            let n = dec(f.next()).ok_or(Error::Parse)?;
            let t = msf(f.next()).ok_or(Error::Parse)?;
            if n <= 1 {
                if cur == NONE {
                    return Err(Error::Parse);
                }
                if n == 0 {
                    idx0 = t;
                } else {
                    // the open track ends at this one's pregap; this one opens at `t`
                    end = if idx0 != NONE { idx0 } else { t };
                    next = t;
                }
            } // INDEX 02..: inside the track
        }

        if end != NONE {
            if open {
                let ss = d.sector_size as u32;
                let fsec = fbytes / ss;
                let start = d.file_offset;
                if end == 0 {
                    end = fsec;
                }
                if end > fsec || end <= start {
                    return Err(Error::Parse);
                }
                d.sector_count = end - start;
                d.file_offset = start * ss;
                sink.push(&d).map_err(Error::Sink)?;
                info.tracks = info.tracks.saturating_add(1);
                open = false;
            }
            if cur != NONE {
                d.number = cur as u8;
                d.ctrl = cur_ctrl;
                d.sector_size = file_ss as u16;
                d.mode = crate::track_mode(cur_ctrl, None, file_ss as u16);
                d.start_lba = base.checked_add(next).ok_or(Error::Parse)?;
                d.file_offset = next;
                open = true;
                cur = NONE;
            }
        }

        if eof {
            break;
        }
        if is_file {
            if file_ss != 0 {
                base = base.checked_add(fbytes / file_ss).ok_or(Error::Parse)?;
            }
            file_ss = 0;
            // The name as in a GDI: each byte widened to a char.
            let name = f.next_name().ok_or(Error::Parse)?;
            if !kw(f.next(), b"BINARY") {
                return Err(Error::Parse);
            }
            d.filename.clear();
            for &b in name {
                d.filename.push(b as char).map_err(|_| Error::NameTooLong)?;
            }
            fbytes = sink.file(d.filename.as_str()).ok_or(Error::Read)?;
            have_file = true;
        }
    }
    if info.tracks == 0 {
        return Err(Error::Parse);
    }
    Ok(info)
}
