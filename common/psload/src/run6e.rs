//! `ps-run6e`: Run E stage E2 (`docs/research/ag16k-ps-plan-runE2.md`), the
//! table-driven PIO responder ("disc present"). E1's groups (4, 1, 5), E1's
//! write path and every Run E safety rule; this file is the pure part: the
//! fake discs, the drive state, the per-opcode plan (what to answer, with
//! which length rule), the reply generators, the sector pattern and the
//! CRC the log carries. The firmware (`mcu/netgd/src/pinfind_run6e.rs`)
//! only executes a [`Act`]; `tools/pinfind/psmodel.py --run6` rebuilds the
//! same replies in Python and checks the logged CRCs.
//!
//! Everything here is generated: no reply bytes come from stock firmware,
//! Sega or third-party sources (user decisions D-1 / D-2, 2026-11-29). The
//! REQ_MODE name / version / date are NetGD's own; 0x71 is never answered
//! with data (stop, or CHECK ILLEGAL REQUEST by the variant).
//!
//! Variant fields: `psload::run6` (`VAR_E2_*`, [`variant_ok_e2`]).

pub use crate::run6::*;

/// The stage number `PF r6 cfg stage=` shows.
pub const STAGE_E: u8 = E2;

// ---- the fake discs (plan §3) ----------------------------------------------------------------------

pub const TM_AUDIO: u8 = 0;
pub const TM_MODE1: u8 = 1;
pub const TM_MODE2: u8 = 2;

/// One track: number, first FAD, length in sectors, sector mode, session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trk {
    pub no: u8,
    pub fad: u32,
    pub len: u32,
    pub mode: u8,
    pub ses: u8,
}
impl Trk {
    /// CTRL: 4 = data, 0 = audio.
    pub const fn ctrl(&self) -> u8 {
        if self.mode == TM_AUDIO {
            0
        } else {
            4
        }
    }
    pub const fn end(&self) -> u32 {
        self.fad + self.len
    }
}
const fn trk(no: u8, fad: u32, len: u32, mode: u8, ses: u8) -> Trk {
    Trk { no, fad, len, mode, ses }
}
const T0: Trk = trk(0, 0, 0, 0, 0);

/// A disc: its design name (D0..D3, D7), the format nibble (SECNR and
/// REQ_STAT byte 1), the tracks, the sessions, the first FAD of the high
/// density area (GD only; 0 = a CD, whose TOC is the same for both areas as
/// `discimg::atapi::build_toc` answers a CDI) and the boot area FAD.
#[derive(Clone, Copy, Debug)]
pub struct Disc {
    pub d: u8,
    pub fmt: u8,
    pub nt: u8,
    pub t: [Trk; 3],
    pub nses: u8,
    pub hd: u32,
    pub boot: u32,
}
pub const D7_IDX: usize = 4;
pub const DISCS: [Disc; 5] = [
    // D0 audio CD: one audio track of a minute.
    Disc { d: 0, fmt: 0x00, nt: 1, t: [trk(1, 150, 4500, TM_AUDIO, 1), T0, T0], nses: 1, hd: 0, boot: 0 },
    // D1 CD-ROM, one session, one Mode 1 track.
    Disc { d: 1, fmt: 0x10, nt: 1, t: [trk(1, 150, 1000, TM_MODE1, 1), T0, T0], nses: 1, hd: 0, boot: 150 },
    // D2 MIL-CD-like: audio session 1, Mode 2 Form 1 data in session 2.
    Disc {
        d: 2,
        fmt: 0x20,
        nt: 2,
        t: [trk(1, 150, 300, TM_AUDIO, 1), trk(2, 11850, 1000, TM_MODE2, 2), T0],
        nses: 2,
        hd: 0,
        boot: 11850,
    },
    // D3 GD-like: single density data + audio, high density data at 45150.
    Disc {
        d: 3,
        fmt: 0x80,
        nt: 3,
        t: [trk(1, 150, 300, TM_MODE1, 1), trk(2, 750, 300, TM_AUDIO, 1), trk(3, 45150, 2000, TM_MODE1, 2)],
        nses: 2,
        hd: 45150,
        boot: 45150,
    },
    // D7 no disc (E1's answers: the regression run).
    Disc { d: 7, fmt: 0x00, nt: 0, t: [T0, T0, T0], nses: 0, hd: 0, boot: 0 },
];
/// The disc of variant `v` (bits 22:20: 0 D1, 1 D0, 2 D2, 3 D3, 7 D7).
pub const fn disc_idx(v: u32) -> usize {
    match var_disc(v) {
        0 => 1,
        1 => 0,
        2 => 2,
        3 => 3,
        _ => D7_IDX,
    }
}
/// The lead-out FAD: the end of the last track (`discimg::atapi::leadout_lba`).
pub const fn leadout(d: &Disc) -> u32 {
    if d.nt == 0 {
        0
    } else {
        d.t[d.nt as usize - 1].end()
    }
}

// ---- drive status, sense ----------------------------------------------------------------------------

pub const DRIVE_BUSY: u8 = 0x00;
pub const DRIVE_PAUSE: u8 = 0x01;
pub const DRIVE_STANDBY: u8 = 0x02;
pub const DRIVE_PLAY: u8 = 0x03;
pub const SENSE_ILLEGAL: u8 = 0x05;
pub const SENSE_UA: u8 = 0x06;
/// ASCs used (key / ASC / ASCQ): 5/20/00 invalid command, 5/24/00 invalid
/// field in the CDB, 5/64/00 illegal mode for this track (CD_READ type),
/// 6/28/00 medium changed, 6/29/00 power on / reset, 2/04/01 becoming
/// ready, 2/3A/00 no medium.
pub const ASC_BAD_OP: u8 = 0x20;
pub const ASC_BAD_FIELD: u8 = 0x24;
pub const ASC_BAD_MODE: u8 = 0x64;
pub const ASC_CHANGED: u8 = 0x28;
pub const ASC_POWER_ON: u8 = 0x29;
pub const ASC_NOT_READY: u8 = 0x04;

/// The 10 settings bytes of REQ_MODE (SET_MODE writes them): all 0 but the
/// read retry count (byte 9) = 8. NetGD's own values.
pub const MODE_SET: usize = 10;
pub const MODE_INIT: [u8; MODE_SET] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 8];
/// REQ_MODE bytes 10..31: drive name, firmware version, date (D-2: NetGD's
/// own strings, never the stock ones).
/// Bytes 18..25 are the version field the BIOS checks (F1, trace §7:
/// "Rev", a space, a digit >= '5'); the number is NetGD's own (user OK
/// 2026-11-29). 26..31: NetGD tag and date.
pub const MODE_ID: [u8; 22] = *b"NETGD   Rev 5.00E21129";
pub const MODE_LEN: usize = 32;
const _: () = assert!(MODE_SET + MODE_ID.len() == MODE_LEN);

/// What the drive remembers between commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drv {
    /// Index into [`DISCS`].
    pub di: u8,
    /// Drive status (SECNR low nibble, REQ_STAT / REQ_SES byte 0).
    pub drv: u8,
    /// The head (REQ_STAT): FAD 150 at power-on, after a read the FAD past
    /// the last sector sent (`discimg::atapi::read_end_fad`).
    pub head: u32,
    /// The pending sense (key, ASC, ASCQ) for REQ_ERROR; cleared once sent.
    pub sense: [u8; 3],
    pub mode: [u8; MODE_SET],
    /// TEST UNIT READY: answered so far, the time (ms) of the first.
    pub ntur: u8,
    pub t_tur0: u32,
    /// `SEEN_*` bits.
    pub seen: u8,
    /// Sectors sent in all.
    pub nsec: u16,
}
pub const SEEN_TOC: u8 = 1;
pub const SEEN_70: u8 = 2;
pub const SEEN_UA: u8 = 4;
/// The drive at the start of a run with variant `v`.
pub const fn drv_new(v: u32) -> Drv {
    let di = disc_idx(v);
    Drv {
        di: di as u8,
        drv: if di == D7_IDX { DRIVE_NODISC } else { DRIVE_STANDBY },
        head: 150,
        sense: [0; 3],
        mode: MODE_INIT,
        ntur: 0,
        t_tur0: 0,
        seen: 0,
        nsec: 0,
    }
}
pub const fn disc(d: &Drv) -> &'static Disc {
    &DISCS[d.di as usize]
}
/// SECNR's low byte: the format nibble | the drive status (D7: 0x07).
pub const fn secnr_lo(d: &Drv) -> u8 {
    disc(d).fmt | d.drv
}
/// The slot-6 word (LBA_MID = the ATAPI signature byte 0x14).
pub const fn secnr_word(d: &Drv) -> u16 {
    (LBA_MID_SIG as u16) << 8 | secnr_lo(d) as u16
}
const _: () = {
    assert!(secnr_word(&drv_new(0)) == 0x1412, "D1 standby");
    assert!(secnr_word(&drv_new(1 << VAR_E2_DISC_SHIFT)) == 0x1402);
    assert!(secnr_word(&drv_new(2 << VAR_E2_DISC_SHIFT)) == 0x1422);
    assert!(secnr_word(&drv_new(3 << VAR_E2_DISC_SHIFT)) == 0x1482);
    assert!(secnr_word(&drv_new(7 << VAR_E2_DISC_SHIFT)) == SECNR_WORD);
};

// ---- the plan of one command ------------------------------------------------------------------------

/// Why E2 stopped (`PF e2 x why=`, `PF e2 sum why=`). A stop is no abort:
/// the command is recorded and not answered (BSY stays, no INTRQ).
pub const WHY_NONE: u8 = 0;
pub const WHY_UNKNOWN: u8 = 1;
pub const WHY_SEC: u8 = 2;
pub const WHY_DMA: u8 = 3;
/// A CD_READ form E2 does not serve: MSF address, a data select other than
/// user data (0x2_), a sector type other than any / Mode 1 / Mode 2 Form 1,
/// an audio track, or a byte count below one sector.
pub const WHY_FORM: u8 = 4;
pub const WHY_RANGE: u8 = 5;
pub const WHY_LONG: u8 = 6;
pub const WHY_OUT: u8 = 7;
pub const WHY_IDENT: u8 = 8;
/// [`NPKT_E2`] commands taken (`PF r6b end stop=1`).
pub const WHY_BUDGET: u8 = 9;
pub const WHY_STAGE: u8 = 10;
/// A non-PACKET ATA command other than SET FEATURES / IDENTIFY.
pub const WHY_ATA: u8 = 11;

/// Reply generators (data-in from the reply buffer).
pub const GEN_STAT: u8 = 1;
pub const GEN_MODE: u8 = 2;
pub const GEN_SENSE: u8 = 3;
pub const GEN_TOC: u8 = 4;
pub const GEN_SES: u8 = 5;
/// GET_SCD: format 0 = 100 bytes (4 header + 96 raw P-W, all 0), else 14
/// (Q); audio status 0x15 (none), no subcode data of our own.
pub const GEN_SCD: u8 = 6;
pub const SCD_LEN0: u16 = 100;
pub const SCD_LENQ: u16 = 14;
pub const REPLY_MAX: usize = 408;

/// What the firmware does with one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Recorded, not answered; E2 stops (reason `WHY_*`).
    Stop(u8),
    /// No data phase: ERROR `err`, STATUS `st` (GOOD 0x50 / CHECK 0x11)
    /// with INTRQ; `ata`: a non-PACKET command (no IRR write).
    Done { err: u8, st: u8, ata: bool },
    /// Data-in of bytes `off .. off + n` of reply `gen` (n >= 1; an odd n is
    /// padded with one 0: the byte count is always even).
    In { gen: u8, off: u16, n: u16 },
    /// CD_READ by PIO: `cnt` sectors of 2048 bytes from `fad`, one DRQ block
    /// each.
    Read { fad: u32, cnt: u16 },
    /// Data-out (SET_MODE): `n` bytes into the settings at `off`.
    Out { off: u8, n: u8 },
}
/// `PF e2 x a=` codes.
pub const fn act_code(a: &Act) -> u8 {
    match a {
        Act::Stop(_) => 0,
        Act::Done { st, .. } => {
            if *st == ST_ATA_IDLE {
                1
            } else {
                2
            }
        }
        Act::In { .. } => 3,
        Act::Read { .. } => 4,
        Act::Out { .. } => 5,
    }
}

pub const OP_TUR: u8 = 0x00;
pub const OP_REQ_STAT: u8 = 0x10;
pub const OP_REQ_MODE: u8 = 0x11;
pub const OP_SET_MODE: u8 = 0x12;
pub const OP_REQ_ERROR: u8 = 0x13;
pub const OP_GET_TOC: u8 = 0x14;
pub const OP_REQ_SES: u8 = 0x15;
pub const OP_CD_PLAY: u8 = 0x20;
pub const OP_CD_SEEK: u8 = 0x21;
pub const OP_CD_SCAN: u8 = 0x22;
pub const OP_CD_READ: u8 = 0x30;
pub const OP_CD_READ2: u8 = 0x31;
pub const OP_GET_SCD: u8 = 0x40;
pub const OP_SYS70: u8 = 0x70;
pub const OP_SYS71: u8 = 0x71;
pub const ATA_SET_FEATURES: u8 = 0xEF;
pub const ATA_IDENTIFY_PACKET: u8 = 0xA1;

/// E2's limits: commands taken, sectors in one CD_READ, the NOT READY
/// window of first-TUR mode D.
pub const NPKT_E2: usize = 64;
pub const MAX_SECTORS: u32 = 16;
pub const SECTOR_BYTES: u32 = 2048;
pub const NOTREADY_MS: u32 = 1_000;

pub const GOOD: Act = Act::Done { err: 0, st: ST_ATA_IDLE, ata: false };
/// CHECK CONDITION with `key / asc / ascq` kept for REQ_ERROR (`ide.rs`
/// `finish_check`: ERROR = key << 4, STATUS 0x11).
pub fn check(d: &mut Drv, key: u8, asc: u8, ascq: u8) -> Act {
    d.sense = [key, asc, ascq];
    Act::Done { err: key << 4, st: ST_CHECK, ata: false }
}

/// The data-in length: `n` bytes from `off`, cut to the PACKET byte count
/// `bc` (Holly's limit; 0 = none). 0 bytes: no data phase, GOOD.
fn cut(gen: u8, off: u16, n: u16, bc: u16) -> Act {
    let n = if bc != 0 && n > bc { bc } else { n };
    if n == 0 {
        GOOD
    } else {
        Act::In { gen, off, n }
    }
}
/// A window (`off`, `len` from the CDB) of a reply of `size` bytes: len 0 ->
/// GOOD, past the end -> CHECK 5/24/00.
fn window(d: &mut Drv, gen: u8, size: u16, off: u8, len: u8, bc: u16) -> Act {
    if len == 0 {
        GOOD
    } else if off as u16 + len as u16 > size {
        check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0)
    } else {
        cut(gen, off as u16, len as u16, bc)
    }
}
/// A fixed reply of `size` bytes cut to the allocation length `alloc`.
fn fixed(gen: u8, size: u16, alloc: u16, bc: u16) -> Act {
    cut(gen, 0, if alloc < size { alloc } else { size }, bc)
}
const fn be16(a: u8, b: u8) -> u16 {
    (a as u16) << 8 | b as u16
}
const fn be24(a: u8, b: u8, c: u8) -> u32 {
    (a as u32) << 16 | (b as u32) << 8 | c as u32
}

/// The track holding `fad` (index 1 .. end), if any.
pub fn track_at(dk: &Disc, fad: u32) -> Option<&Trk> {
    dk.t[..dk.nt as usize].iter().find(|t| fad >= t.fad && fad < t.end())
}

fn tur(d: &mut Drv, v: u32, now: u32) -> Act {
    if d.ntur == 0 {
        d.t_tur0 = now;
    }
    d.ntur = d.ntur.saturating_add(1);
    let m = var_tur(v);
    if m == 3 && now.wrapping_sub(d.t_tur0) < NOTREADY_MS {
        return check(d, SENSE_NOT_READY, ASC_NOT_READY, 1);
    }
    if m != 0 && d.seen & SEEN_UA == 0 {
        d.seen |= SEEN_UA;
        return check(d, SENSE_UA, if m == 2 { ASC_POWER_ON } else { ASC_CHANGED }, 0);
    }
    GOOD
}

fn read(d: &mut Drv, v: u32, feat: u8, bc: u16, p: &[u8; 12]) -> Act {
    if feat & 1 != 0 {
        return if v & VAR_E2_DMA_CHECK != 0 { check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0) } else { Act::Stop(WHY_DMA) };
    }
    let fl = p[1];
    let fad = be24(p[2], p[3], p[4]);
    let cnt = be24(p[8], p[9], p[10]);
    if cnt == 0 {
        return GOOD;
    }
    if fl & 1 != 0 || fl & 0xF0 != 0x20 || (bc != 0 && (bc as u32) < SECTOR_BYTES) {
        return Act::Stop(WHY_FORM);
    }
    if cnt > MAX_SECTORS {
        return Act::Stop(WHY_LONG);
    }
    let t = match track_at(disc(d), fad) {
        Some(t) if fad + cnt <= t.end() => *t,
        _ => return Act::Stop(WHY_RANGE),
    };
    if t.mode == TM_AUDIO {
        return Act::Stop(WHY_FORM);
    }
    // The sector type (bits 3..1): any, Mode 1 or Mode 2 Form 1; a type the
    // track's mode does not fit is CHECK 5/64/00 (`discimg::atapi::
    // cd_read_type_mismatch`, stock D8 / D9).
    let want = match (fl >> 1) & 7 {
        0 => t.mode,
        2 => TM_MODE1,
        4 => TM_MODE2,
        _ => return Act::Stop(WHY_FORM),
    };
    if want != t.mode {
        return check(d, SENSE_ILLEGAL, ASC_BAD_MODE, 0);
    }
    Act::Read { fad, cnt: cnt as u16 }
}

/// The table (plan §4.2), before the stop stage.
fn plan0(d: &mut Drv, v: u32, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32) -> Act {
    if cmd != PACKET {
        return match cmd {
            ATA_SET_FEATURES => Act::Done { err: 0, st: ST_ATA_IDLE, ata: true },
            ATA_IDENTIFY_PACKET => Act::Stop(WHY_IDENT),
            _ => Act::Stop(WHY_ATA),
        };
    }
    let op = p[0];
    if d.di as usize == D7_IDX && op != OP_REQ_ERROR {
        return check(d, SENSE_NOT_READY, ASC_NO_MEDIUM, 0);
    }
    match op {
        OP_TUR => tur(d, v, now),
        OP_REQ_STAT => window(d, GEN_STAT, 10, p[2], p[4], bc),
        OP_REQ_MODE => window(d, GEN_MODE, MODE_LEN as u16, p[2], p[4], bc),
        OP_SET_MODE => {
            if v & VAR_E2_SETMODE_STOP != 0 {
                Act::Stop(WHY_OUT)
            } else if p[4] == 0 {
                GOOD
            } else if p[2] as usize + p[4] as usize > MODE_SET {
                check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0)
            } else {
                Act::Out { off: p[2], n: p[4] }
            }
        }
        OP_REQ_ERROR => fixed(GEN_SENSE, SENSE_LEN as u16, p[4] as u16, bc),
        OP_GET_TOC => fixed(GEN_TOC, REPLY_MAX as u16, be16(p[3], p[4]), bc),
        OP_REQ_SES => {
            if p[2] > disc(d).nses {
                check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0)
            } else {
                fixed(GEN_SES, 6, p[4] as u16, bc)
            }
        }
        OP_CD_PLAY | OP_CD_SCAN => {
            d.drv = DRIVE_PLAY;
            GOOD
        }
        OP_CD_SEEK => {
            d.drv = DRIVE_PAUSE;
            GOOD
        }
        OP_GET_SCD => fixed(GEN_SCD, if p[1] & 0xF == 0 { SCD_LEN0 } else { SCD_LENQ }, be16(p[3], p[4]), bc),
        OP_CD_READ | OP_CD_READ2 => read(d, v, feat, bc, p),
        OP_SYS70 => GOOD,
        OP_SYS71 => {
            if var_sec(v) == 1 {
                check(d, SENSE_ILLEGAL, ASC_BAD_OP, 0)
            } else {
                Act::Stop(WHY_SEC)
            }
        }
        _ => {
            if v & VAR_E2_UNK_CHECK != 0 {
                check(d, SENSE_ILLEGAL, ASC_BAD_OP, 0)
            } else {
                Act::Stop(WHY_UNKNOWN)
            }
        }
    }
}

/// The plan of one command: `cmd` (slot 4 low byte), `feat` (its high
/// byte), `bc` (the PACKET byte count, slots 6 / 7), the 12 packet bytes
/// (zeros for an ATA command), `now` (ms). The variant's stop stage first
/// (2, 3, 4), then the table, then stage 1 (before any data phase).
pub fn plan(d: &mut Drv, v: u32, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32) -> Act {
    let stg = var_stage(v);
    let rd = cmd == PACKET && (p[0] == OP_CD_READ || p[0] == OP_CD_READ2);
    if (stg == 2 && d.seen & SEEN_TOC != 0) || (stg == 3 && d.seen & SEEN_70 != 0) || (stg == 4 && rd) {
        return Act::Stop(WHY_STAGE);
    }
    let a = plan0(d, v, cmd, feat, bc, p, now);
    if stg == 1 && matches!(a, Act::In { .. } | Act::Read { .. } | Act::Out { .. }) {
        return Act::Stop(WHY_STAGE);
    }
    a
}
/// Stop stage 5: after the first sector of a CD_READ (no completion).
pub const fn stop_after_block(v: u32, blk: u32) -> bool {
    var_stage(v) == 5 && blk == 1
}

/// After an exchange that went through (`sent` = sectors the host drained):
/// REQ_ERROR clears the sense; GET_TOC / 0x70 are remembered (stop stages
/// 2 / 3); a read moves the head past the sectors sent and pauses.
pub fn after(d: &mut Drv, a: &Act, p: &[u8; 12], sent: u32) {
    match *a {
        Act::In { gen: GEN_SENSE, .. } => d.sense = [0; 3],
        Act::In { gen: GEN_TOC, .. } => d.seen |= SEEN_TOC,
        Act::Read { fad, .. } => {
            d.head = fad + sent;
            d.drv = DRIVE_PAUSE;
            d.nsec = d.nsec.saturating_add(sent as u16);
        }
        Act::Done { st: ST_ATA_IDLE, ata: false, .. } if p[0] == OP_SYS70 => d.seen |= SEEN_70,
        _ => {}
    }
}
/// SET_MODE's data: `b` into the settings at `off` (the plan checked the
/// window).
pub fn apply_out(d: &mut Drv, off: u8, b: &[u8]) {
    let o = off as usize;
    let n = b.len().min(MODE_SET - o.min(MODE_SET));
    d.mode[o..o + n].copy_from_slice(&b[..n]);
}

// ---- the replies ------------------------------------------------------------------------------------

/// REQ_STAT (10 bytes): drive status, format | repeat 0xF, CTRL/ADR, track,
/// index 1, head FAD, 0, 0. Off every track: CTRL/ADR 0x41 and the last
/// track before the head (`discimg::atapi::req_stat_reply` at an on-track
/// head).
fn stat(d: &Drv, o: &mut [u8]) {
    let dk = disc(d);
    let (ca, no) = match track_at(dk, d.head) {
        Some(t) => (t.ctrl() << 4 | 1, t.no),
        None => (0x41, dk.t[..dk.nt as usize].iter().rev().find(|t| t.fad <= d.head).map_or(1, |t| t.no)),
    };
    o[..10].copy_from_slice(&[
        d.drv,
        dk.fmt | 0x0F,
        ca,
        no,
        1,
        (d.head >> 16) as u8,
        (d.head >> 8) as u8,
        d.head as u8,
        0,
        0,
    ]);
}
fn put24(o: &mut [u8], x: u32) {
    o[0] = (x >> 16) as u8;
    o[1] = (x >> 8) as u8;
    o[2] = x as u8;
}
/// GET_TOC (408 bytes) of area `area`: 99 track entries (CTRL<<4|1, FAD),
/// first, last, lead-out; 0xFF where no track (`discimg::atapi::build_toc`).
fn toc(dk: &Disc, area: u8, o: &mut [u8]) {
    o[..REPLY_MAX].fill(0xFF);
    let mut first: Option<Trk> = None;
    let mut last: Option<Trk> = None;
    for t in dk.t[..dk.nt as usize].iter() {
        if dk.hd != 0 && (t.fad >= dk.hd) != (area & 1 != 0) {
            continue;
        }
        let i = (t.no as usize - 1) * 4;
        o[i] = t.ctrl() << 4 | 1;
        put24(&mut o[i + 1..], t.fad);
        if first.is_none() {
            first = Some(*t);
        }
        last = Some(*t);
    }
    if let (Some(f), Some(l)) = (first, last) {
        o[396..408].copy_from_slice(&[f.ctrl() << 4 | 1, f.no, 0, 0, l.ctrl() << 4 | 1, l.no, 0, 0, l.ctrl() << 4 | 1, 0, 0, 0]);
        put24(&mut o[405..], l.end());
    }
}
/// REQ_SES (6 bytes) of session `s`: 0 -> status, 0, sessions, lead-out
/// FAD; n -> status, 0, its first track, its FAD.
fn ses(d: &Drv, s: u8, o: &mut [u8]) {
    let dk = disc(d);
    o[..6].fill(0);
    o[0] = d.drv;
    if s == 0 {
        o[2] = dk.nses;
        put24(&mut o[3..], leadout(dk));
    } else if let Some(t) = dk.t[..dk.nt as usize].iter().find(|t| t.ses == s) {
        o[2] = t.no;
        put24(&mut o[3..], t.fad);
    }
}
/// Reply `gen` for packet `p` into `o` from byte 0; its full length.
pub fn reply(d: &Drv, gen: u8, p: &[u8; 12], o: &mut [u8; REPLY_MAX]) -> usize {
    match gen {
        GEN_STAT => {
            stat(d, o);
            10
        }
        GEN_MODE => {
            o[..MODE_SET].copy_from_slice(&d.mode);
            o[MODE_SET..MODE_LEN].copy_from_slice(&MODE_ID);
            MODE_LEN
        }
        GEN_SENSE => {
            o[..SENSE_LEN].copy_from_slice(&sense_reply(d.sense[0], d.sense[1], d.sense[2]));
            SENSE_LEN
        }
        GEN_TOC => {
            toc(disc(d), p[1], o);
            REPLY_MAX
        }
        GEN_SCD => {
            let n = if p[1] & 0xF == 0 { SCD_LEN0 } else { SCD_LENQ };
            o[..n as usize].fill(0);
            o[1] = 0x15;
            o[3] = n as u8;
            n as usize
        }
        _ => {
            ses(d, p[2], o);
            6
        }
    }
}
/// Word `i` of the data-in `off .. off + n` of buffer `o` (low byte first,
/// an odd tail padded 0).
pub fn in_word(o: &[u8; REPLY_MAX], off: u16, n: u16, i: u16) -> u16 {
    let b = |j: u16| if j < n { o[(off + j) as usize] as u16 } else { 0 };
    b(2 * i) | b(2 * i + 1) << 8
}
/// Words of a data-in of `n` bytes.
pub const fn in_words(n: u32) -> u32 {
    (n + 1) / 2
}

// ---- the sectors (plan §3.2) ------------------------------------------------------------------------

/// User data of the sector at `fad`: "NETGD E2 SECTOR ", the FAD (BE),
/// then `(i + fad) & 0xFF`. Not a bootable IP.BIN (no hardware name, D-4).
pub const SECTOR_TAG: [u8; 16] = *b"NETGD E2 SECTOR ";
pub const fn sector_byte(fad: u32, i: u32) -> u8 {
    if i < 16 {
        SECTOR_TAG[i as usize]
    } else if i < 20 {
        (fad >> (8 * (19 - i))) as u8
    } else {
        (i.wrapping_add(fad) & 0xFF) as u8
    }
}
pub const fn sector_word(fad: u32, i: u32) -> u16 {
    sector_byte(fad, 2 * i) as u16 | (sector_byte(fad, 2 * i + 1) as u16) << 8
}

// ---- the CRC of what was sent (`PF e2 x crc=`) ------------------------------------------------------

/// CRC-32 (IEEE, reflected, as zlib.crc32): start [`CRC_INIT`], feed each
/// pushed word (low byte first), finish with `!`.
pub const CRC_INIT: u32 = 0xFFFF_FFFF;
pub const fn crc_byte(c: u32, b: u8) -> u32 {
    let mut c = c ^ b as u32;
    let mut k = 0;
    while k < 8 {
        c = if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
        k += 1;
    }
    c
}
pub const fn crc_word(c: u32, w: u16) -> u32 {
    crc_byte(crc_byte(c, w as u8), (w >> 8) as u8)
}

// ---- timing and aborts ------------------------------------------------------------------------------

/// A block (or the completion) waits for a refresh first once the last one
/// is this old.
pub const E2_REF_MS: u32 = 400;
/// One block's pushes must be done within this (ab 58): 1024 words at
/// ~125 us (E3 plan) are ~130 ms.
pub const E2_PUSH_MS: u32 = 400;
/// The host drains a block within this (ab 59).
pub const E2_DRAIN_MS: u32 = 100;
/// SET_MODE: the host's words in the write FIFO within this (ab 60).
pub const E2_OUT_MS: u32 = 50;
/// After a stop: watch (refresh, SRST) this long, then the end.
pub const E2_STOP_OBS_MS: u32 = 2_000;
const _: () = {
    // A block from its refresh check to its end: the pushes, two INTRQ
    // waits, the drain, the reads and writes around them.
    assert!(E2_REF_MS + E2_PUSH_MS + 2 * INTRQ_MAX_MS + E2_DRAIN_MS + 50 < REFRESH_MAX_MS);
    assert!(E2_REF_MS + E2_OUT_MS + 2 * INTRQ_MAX_MS + 50 < REFRESH_MAX_MS);
    // A command is taken at most MAX_STEP_MS after a refresh check that
    // found less than REFRESH_MS; its first block checks again.
    assert!(REFRESH_MS + MAX_STEP_MS < REFRESH_MAX_MS);
    assert!(E2_STOP_OBS_MS < E0A_MS && NPKT_E2 <= 64 && MAX_SECTORS as usize * 1024 <= 4096 * 4);
};
/// A block: the read FIFO does not hold the words pushed, or the pushes
/// took longer than [`E2_PUSH_MS`].
pub const AB_E2_PUSH: u8 = 58;
/// A block not drained within [`E2_DRAIN_MS`].
pub const AB_E2_DRAIN: u8 = 59;
/// SET_MODE's words did not come (or too many) within [`E2_OUT_MS`].
pub const AB_E2_OUT: u8 = 60;
/// A table guard (an act outside its limits: a firmware bug).
pub const AB_E2_TAB: u8 = 61;
/// The SECNR rewrite did not read back.
pub const AB_E2_SECNR: u8 = 62;
/// Is act `a` inside the limits the firmware relies on?
pub fn act_ok(a: &Act) -> bool {
    match *a {
        Act::In { off, n, .. } => n >= 1 && off as usize + n as usize <= REPLY_MAX,
        Act::Read { cnt, .. } => cnt >= 1 && cnt as u32 <= MAX_SECTORS,
        Act::Out { off, n } => n >= 1 && off as usize + n as usize <= MODE_SET,
        _ => true,
    }
}

/// `PF e2 x st=` bits.
pub const XS_ACK: u8 = 1;
pub const XS_DATA: u8 = 2;
pub const XS_DONE: u8 = 4;
pub const XS_IRQ: u8 = 8;
pub const XS_DROP: u8 = 16;
pub const XS_STOP: u8 = 32;
