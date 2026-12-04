//! `cdda` (B6, build `b6v0`): CD-DA for the `b4` firmware, the pure part.
//!
//! How the audio reaches the Dreamcast: the v5.5 core inside v55p (the
//! Amaranth `OpenGDEMUCore`, `fpga/amaranth/hw/cdda.py`) already holds the
//! GD-ROM's serial audio output: a 768-word sample FIFO fed by the MCU
//! through core slots 29 (control / status), 30 (FIFO level) and 31 (sample
//! push, one little-endian 16-bit word per write, left then right, as a raw
//! 2352-byte sector holds them), serialised at 44.1 kHz onto SCK / LRCK /
//! SDAT with CDCLK (33.8688 MHz from the audio PLL) and EMPH. In v55p those
//! five balls sit behind g1gate_p's group 6 (`0xBE`), which B4 / B5 never
//! enabled. No FPGA change and no new `NETGD.BIT` are needed: the firmware
//! enables group 6 (at the bring-up since b6v2, see [`C_AUDIO_ON`]) and
//! pushes the samples.
//!
//! Here: the play state ([`Play`]: start / end FAD, repeats, the byte
//! position of the sector going out), the commands that own it (CD_PLAY
//! 0x20 by FAD / MSF / resume, CD_SEEK 0x21 to a FAD / MSF, stop, pause,
//! CD_SCAN 0x22), the stream walk the firmware's producer and consumer share
//! ([`step`], [`src`]), and the replies that change with the state:
//! REQ_STAT (the position, the PLAY / PAUSE status, the repeat nibble),
//! REQ_SES byte 0 and GET_SCD (audio status 0x11..0x15, the Q data of the
//! position; byte-for-byte `discimg::atapi::get_scd_reply`, host tests).
//!
//! The packet forms follow flycast's `gdromv3.cpp` (the drive the real BIOS
//! talks to in emulation): CD_PLAY parameter type 1 = FAD, 2 = MSF (binary
//! minutes / seconds / frames), 7 = resume a pause; bytes 2..4 the start,
//! 8..10 the end (exclusive, 0 = the lead-out), byte 6 low nibble the
//! repeat count (15 = forever). "Play by track" is the BIOS's own syscall:
//! it looks the tracks up in the TOC and sends a FAD play. CD_SEEK type 1 /
//! 2 = position (pauses), 3 = stop (standby, the head home at FAD 150), 4 =
//! pause. A data read (CD_READ), a disc switch, DEVICE RESET and a host
//! reset end the play (standby), as flycast's CD_READ does.
//!
//! While no CD-DA is (or was) active ([`Au::Standby`]) every reply is
//! exactly B4 / B5's (`run6h::reply_h`, HW-proven boots): GET_SCD keeps E2's
//! zeroed Q with audio status 0x15.

use crate::run6h::{self as h, Act, Drv, HAct, HDisc, HTrk};

/// A raw audio sector.
pub const SEC: u32 = 2352;
/// The repeat count meaning "forever".
pub const REP_FOREVER: u8 = 15;
/// A play of at most this many sectors (keeps a lap's bytes in a u32; a GD's
/// lead-out is FAD 549300).
pub const MAX_PLAY_SECTORS: u32 = 1_000_000;
const _: () = assert!(MAX_PLAY_SECTORS as u64 * SEC as u64 <= u32::MAX as u64);

/// CD_PLAY / CD_SEEK parameter types.
pub const PT_FAD: u8 = 1;
pub const PT_MSF: u8 = 2;
pub const PT_STOP: u8 = 3;
pub const PT_PAUSE: u8 = 4;
pub const PT_RESUME: u8 = 7;

/// The CD-DA player state (the order of `discimg::atapi::AudioState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Au {
    /// Nothing started (or stopped: CD_SEEK 3, a read, a switch, a reset).
    Standby,
    Playing,
    Paused,
    /// The end reached with no repeat left: PAUSE, the last sector held.
    Finished,
    /// A card read failed mid-play: PAUSE, audio status 0x14.
    Error,
}

/// GET_SCD byte 1.
pub const fn audio_status(a: Au) -> u8 {
    match a {
        Au::Playing => 0x11,
        Au::Paused => 0x12,
        Au::Finished => 0x13,
        Au::Error => 0x14,
        Au::Standby => 0x15,
    }
}

/// The play: laps of `[start, end)`, `rep` repeats still owed after the
/// current lap ([`REP_FOREVER`] never runs out), `out` bytes of the current
/// lap gone out to the Dreamcast (the consumer's position).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Play {
    pub au: Au,
    pub start: u32,
    pub end: u32,
    pub rep: u8,
    pub out: u32,
}
pub const PLAY0: Play = Play { au: Au::Standby, start: 150, end: 151, rep: 0, out: 0 };

impl Play {
    /// Bytes in one lap.
    pub const fn lap(&self) -> u32 {
        (self.end - self.start) * SEC
    }
    /// The whole play has gone out.
    pub const fn done(&self) -> bool {
        self.rep == 0 && self.out >= self.lap()
    }
    /// The sector REQ_STAT / GET_SCD report: the one going out (or held by a
    /// pause), the last one once finished.
    pub const fn fad(&self) -> u32 {
        let f = self.start + self.out / SEC;
        if f >= self.end {
            self.end - 1
        } else {
            f
        }
    }
    /// CD-DA is (or was, until a stop) active: the replies change.
    pub const fn active(&self) -> bool {
        !matches!(self.au, Au::Standby)
    }
}

/// Advance a stream position (`rep` repeats owed, `off` bytes into the lap
/// of `lap` bytes) by `n` bytes. At a lap's end with a repeat owed the
/// position wraps to 0 of the next lap (a forever play skips whole laps at
/// once); with none it stops at `lap`. Returns the bytes advanced (less than
/// `n` only when the play ended).
pub fn step(rep: &mut u8, off: &mut u32, lap: u32, n: u32) -> u32 {
    if lap == 0 {
        return 0;
    }
    let mut n = n;
    let mut done = 0u32;
    loop {
        let room = lap - (*off).min(lap);
        if n < room {
            *off += n;
            return done.wrapping_add(n);
        }
        n -= room;
        done = done.wrapping_add(room);
        *off = lap;
        if *rep == 0 {
            return done;
        }
        if *rep == REP_FOREVER {
            let k = n / lap;
            done = done.wrapping_add(k.wrapping_mul(lap));
            n %= lap;
        } else {
            *rep -= 1;
        }
        *off = 0;
    }
}

/// A track the stream can take samples from: audio, raw 2352-byte sectors.
pub const fn is_audio(t: &HTrk) -> bool {
    !t.data() && t.ss as u32 == SEC
}

/// The next piece of the stream at byte `off` of a lap from `start` of `lap`
/// bytes (`off < lap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// `n` bytes of silence: no audio track holds the sector (a data track,
    /// a gap between tracks, a pregap). Never past the sector or the lap.
    Zero(u32),
    /// `n` bytes of track `ti`'s file from byte `foff` (from the track's
    /// first stored sector; a CDI's `file_offset` is the firmware's to add).
    /// Never past the track or the lap.
    File { ti: usize, foff: u32, n: u32 },
}
pub fn src(hd: &HDisc, start: u32, lap: u32, off: u32) -> Src {
    let fad = start + off / SEC;
    let inner = off % SEC;
    let lap_rest = lap - off.min(lap);
    match hd.index_at(fad) {
        Some(i) if is_audio(&hd.t[i]) => {
            let t = &hd.t[i];
            let trk_rest = (t.end_fad() - fad) * SEC - inner;
            Src::File { ti: i, foff: (fad - t.fad()) * SEC + inner, n: lap_rest.min(trk_rest) }
        }
        _ => Src::Zero(lap_rest.min(SEC - inner)),
    }
}

// ---- the commands ----------------------------------------------------------------------------------

pub const OP_CD_PLAY: u8 = h::OP_CD_PLAY;
pub const OP_CD_SEEK: u8 = h::OP_CD_SEEK;
pub const OP_CD_SCAN: u8 = h::OP_CD_SCAN;
pub const OP_GET_SCD: u8 = h::OP_GET_SCD;

/// A CD_PLAY / CD_SEEK address: FAD (24-bit BE) or binary MSF.
pub const fn addr(b0: u8, b1: u8, b2: u8, msf: bool) -> u32 {
    if msf {
        (b0 as u32 * 60 + b1 as u32) * 75 + b2 as u32
    } else {
        (b0 as u32) << 16 | (b1 as u32) << 8 | b2 as u32
    }
}

/// What the firmware does to the sample stream after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    None,
    /// A new play from `Play::start` / `out` 0 (group 6 on if not yet).
    Start,
    /// Go on from the paused position.
    Resume,
    /// Output off, the queue dropped, the position kept (pause, seek).
    Pause,
    /// Output off, the queue dropped (stop).
    Stop,
}

/// The plan of a command this module owns (CD_PLAY, CD_SEEK, CD_SCAN on a
/// disc; None for every other command and for the empty drive, whose
/// answers stay `run6h::plan_h`'s). The caller has brought `pl.out` up to
/// date first (a pause keeps the sector going out now).
pub fn plan_au(pl: &mut Play, d: &mut Drv, hd: &HDisc, cmd: u8, p: &[u8; 12]) -> Option<(HAct, Ev)> {
    if cmd != h::PACKET || d.di as usize == h::D7_IDX {
        return None;
    }
    let bad = |d: &mut Drv, asc: u8| (HAct::E2(h::check(d, h::SENSE_ILLEGAL, asc, 0)), Ev::None);
    let good = HAct::E2(h::GOOD);
    let pt = p[1] & 7;
    let r = match p[0] {
        OP_CD_PLAY => match pt {
            PT_FAD | PT_MSF => {
                let msf = pt == PT_MSF;
                let lead = hd.leadout_lba() + 150;
                let start = addr(p[2], p[3], p[4], msf);
                let e = addr(p[8], p[9], p[10], msf);
                let end = if e == 0 || e > lead { lead } else { e };
                if start >= lead {
                    bad(d, h::ASC_RANGE)
                } else if start >= end || end - start > MAX_PLAY_SECTORS {
                    bad(d, h::ASC_BAD_FIELD)
                } else {
                    *pl = Play { au: Au::Playing, start, end, rep: p[6] & 0xF, out: 0 };
                    d.drv = h::DRIVE_PLAY;
                    (good, Ev::Start)
                }
            }
            PT_RESUME => {
                if pl.au == Au::Paused && !pl.done() {
                    pl.au = Au::Playing;
                    d.drv = h::DRIVE_PLAY;
                    (good, Ev::Resume)
                } else {
                    (good, Ev::None)
                }
            }
            _ => bad(d, h::ASC_BAD_FIELD),
        },
        OP_CD_SEEK => match pt {
            PT_FAD | PT_MSF => {
                let fad = addr(p[2], p[3], p[4], pt == PT_MSF);
                let was = pl.active();
                d.drv = h::DRIVE_PAUSE;
                if was && fad < pl.end {
                    // The paused position moves there; a resume plays on to
                    // the old end (flycast: StartAddr = CurrAddr = fad).
                    pl.au = Au::Paused;
                    pl.start = fad;
                    pl.out = 0;
                    (good, Ev::Pause)
                } else {
                    pl.au = Au::Standby;
                    d.head = fad;
                    (good, if was { Ev::Stop } else { Ev::None })
                }
            }
            PT_STOP => {
                let was = pl.active();
                pl.au = Au::Standby;
                d.head = 150;
                d.drv = h::DRIVE_STANDBY;
                (good, if was { Ev::Stop } else { Ev::None })
            }
            PT_PAUSE => {
                d.drv = h::DRIVE_PAUSE;
                if pl.au == Au::Playing {
                    pl.au = Au::Paused;
                    (good, Ev::Pause)
                } else {
                    (good, Ev::None)
                }
            }
            _ => bad(d, h::ASC_BAD_FIELD),
        },
        // flycast: unhandled, answered GOOD; the play goes on.
        OP_CD_SCAN => (good, Ev::None),
        _ => return None,
    };
    Some(r)
}

/// Acts that end a play before they run (a data read, a disc switch, DEVICE
/// RESET): the firmware stops the stream ([`Ev::Stop`]) and the state goes
/// to standby ([`stop`]).
pub const fn stops(a: &HAct) -> bool {
    matches!(a, HAct::Dma { .. } | HAct::Var(_) | HAct::E2(Act::Read { .. }) | HAct::DevReset | HAct::Gdemu(_))
}
/// The play ended by a read, a switch, a reset: standby; a drive left at
/// PLAY pauses (a read that completes pauses at its end anyway,
/// `run6e::after`; one cut short, a DEVICE RESET, a host reset must not
/// leave SECNR at PLAY). True if a play was active (the firmware halts the
/// stream).
pub fn stop(pl: &mut Play, d: &mut Drv) -> bool {
    let was = pl.active();
    pl.au = Au::Standby;
    if d.drv == h::DRIVE_PLAY {
        d.drv = h::DRIVE_PAUSE;
    }
    was
}
/// The firmware saw the last byte go out: PAUSE at the last sector.
pub fn finish(pl: &mut Play, d: &mut Drv) {
    pl.au = Au::Finished;
    pl.out = pl.lap();
    pl.rep = 0;
    d.drv = h::DRIVE_PAUSE;
    d.head = pl.fad();
}
/// A card read failed mid-play: PAUSE, the position held.
pub fn fail(pl: &mut Play, d: &mut Drv) {
    pl.au = Au::Error;
    d.drv = h::DRIVE_PAUSE;
    d.head = pl.fad();
}

// ---- the replies -----------------------------------------------------------------------------------

/// Reply `gen` for packet `p`: `run6h::reply_h`'s; the head is the play's
/// position while CD-DA is active, the drive's (`Drv::head`) in standby;
/// REQ_STAT's low nibble of byte 1 the repeats owed while playing, GET_SCD
/// the Q of the head. B7: standby too -- GET_SCD the Q of the head (was E2's
/// all-zero Q), REQ_STAT's CTRL / track / index by the head rules
/// ([`stat_head`]; stock R130 / R172-R179).
pub fn reply_c(pl: &Play, d: &Drv, hd: &HDisc, gen: u8, p: &[u8; 12], o: &mut [u8; h::REPLY_MAX]) -> usize {
    let fad = if pl.active() { pl.fad() } else { d.head };
    if gen == h::GEN_SCD {
        return scd(pl.au, fad, hd, p[1] & 0xF, o);
    }
    let mut d2 = *d;
    d2.head = fad;
    let n = h::reply_h(&d2, hd, gen, p, o);
    if gen == h::GEN_STAT {
        stat_head(hd, fad, o);
        if pl.au == Au::Playing {
            o[1] = hd.fmt() | pl.rep & 0xF;
        }
    }
    n
}

/// B7: REQ_STAT's bytes 2..4 (CTRL/ADR, track, index) for a head at `fad`
/// (`discimg::atapi::req_stat_reply`): the [`head_track`] (the track whose
/// sectors hold it, else the next, else the last), its CTRL on its sectors
/// or pregap ([`head_on`]) else 0x41, index 0 in the pregap ([`index_rel`]).
/// Not kept: stock's "off every track, the number the previous query
/// reported" (`head_position`'s `last_tno`); NetGD reports the next track
/// there (B6 and before: the previous one, index always 1).
pub fn stat_head(hd: &HDisc, fad: u32, o: &mut [u8]) {
    let (ca, no, idx) = match head_track(hd, fad) {
        Some(t) => (if head_on(t, fad) { t.ctrl << 4 | 1 } else { 0x41 }, t.no, index_rel(t, fad).0),
        None => (0x41, 1, 1),
    };
    o[2] = ca;
    o[3] = no;
    o[4] = idx;
}

/// `discimg::atapi::head_track` over the disc: the track holding `fad`, else
/// the next one, else the last.
pub fn head_track(hd: &HDisc, fad: u32) -> Option<&HTrk> {
    let next = || hd.tracks().iter().find(|t| t.fad() > fad).or_else(|| hd.tracks().last());
    if fad < 150 {
        return next();
    }
    let lba = fad - 150;
    match hd.tracks().iter().rfind(|t| t.lba <= lba) {
        Some(t) if lba - t.lba < t.count => Some(t),
        _ => next(),
    }
}
/// `discimg::atapi::PREGAP_SECTORS`.
pub const PREGAP: u32 = 150;
/// `discimg::atapi::SCD_REL_OUTSIDE`.
pub const REL_OUTSIDE: u32 = 0x07_D67C;
/// `discimg::atapi::head_on`.
pub const fn head_on(t: &HTrk, fad: u32) -> bool {
    let s = t.fad();
    (fad >= s && fad - s < t.count) || (fad < s && s - fad <= PREGAP)
}
/// `discimg::atapi::head_index_rel`.
pub const fn index_rel(t: &HTrk, fad: u32) -> (u8, u32) {
    let s = t.fad();
    if fad >= s && fad - s < t.count {
        (1, fad - s)
    } else if fad < s && s - fad <= PREGAP {
        (0, s - fad)
    } else {
        (1, REL_OUTSIDE)
    }
}
const fn bcd(n: u32) -> u8 {
    ((n / 10) << 4 | n % 10) as u8
}
fn put24(o: &mut [u8], x: u32) {
    o[0] = (x >> 16) as u8;
    o[1] = (x >> 8) as u8;
    o[2] = x as u8;
}
fn put_msf(o: &mut [u8], b: u32) {
    o[0] = bcd(b / 4500);
    o[1] = bcd(b % 4500 / 75);
    o[2] = bcd(b % 75);
}
/// GET_SCD (`discimg::atapi::get_scd_reply` with a head at `fad`): format 0
/// the 100-byte raw form (the Q bits in bit 6, CRC-CCITT), any other the
/// 14-byte Q form (E2's length rule: only format 0 is 100 bytes).
pub fn scd(au: Au, fad: u32, hd: &HDisc, format: u8, o: &mut [u8]) -> usize {
    let mut q = [0u8; 12];
    let mut rel = 0;
    q[2] = 1;
    match head_track(hd, fad) {
        Some(t) => {
            q[0] = if head_on(t, fad) { t.ctrl << 4 | 1 } else { 0x41 };
            q[1] = bcd(t.no as u32);
            (q[2], rel) = index_rel(t, fad);
        }
        None => q[0] = 0x41,
    }
    let n = if format == 0 { h::SCD_LEN0 } else { h::SCD_LENQ } as usize;
    o[..n].fill(0);
    o[1] = audio_status(au);
    o[3] = n as u8;
    if n == h::SCD_LENQ as usize {
        o[4..7].copy_from_slice(&q[..3]);
        put24(&mut o[7..10], rel);
        put24(&mut o[11..14], fad);
        return n;
    }
    put_msf(&mut q[3..6], rel);
    put_msf(&mut q[7..10], fad);
    let mut crc: u16 = 0;
    for i in 0..12 {
        if i == 10 {
            let c = !crc;
            q[10] = (c >> 8) as u8;
            q[11] = c as u8;
        }
        for bit in 0..8 {
            let b = (q[i] >> (7 - bit)) & 1;
            let top = (crc >> 15) & 1;
            crc = (crc << 1) ^ if top ^ b as u16 != 0 { 0x1021 } else { 0 };
            o[4 + i * 8 + bit] = b << 6;
        }
    }
    n
}

// ---- the firmware's numbers --------------------------------------------------------------------------

/// Core slots (primary device, `fpga/amaranth/hw/cdda.py`).
pub const SL_CTRL: u8 = 29;
pub const SL_LEVEL: u8 = 30;
pub const SL_PUSH: u8 = 31;
pub const CTRL_ENABLE: u16 = 0x01;
pub const CTRL_CLEAR_UF: u16 = 0x02;
pub const CTRL_FLUSH: u16 = 0x04;
/// The FPGA's sample FIFO (words) and the fill the firmware tops it up to
/// (slack for the serialiser's prefetch and a stale level read).
pub const FIFO_WORDS: u32 = 768;
pub const FILL_WORDS: u32 = FIFO_WORDS - 8;
/// The MCU ring (NFC SRAM on the 2E): 23 ms of audio.
pub const RING_BYTES: u32 = 4096;
/// Blocks read in one pump at most; a second only while the FIFO is below
/// half (a start, a resume, a slow read before).
pub const PUMP_BLOCKS: u32 = 2;
pub const LOW_WORDS: u32 = FIFO_WORDS / 2;
/// The FPGA output goes on (after a start / a resume) once the FIFO holds
/// `level_words` of the new stream: half the FIFO, or all there is to play
/// (`stream_end`: produced to the play's end and the ring empty). Arming at
/// the first word (b6v0) underflowed whenever the first card block gave only
/// a few bytes (a start late in a 512-byte block: the second block's CMD17
/// outlasts them), a click and a false `uf` just after the start.
pub const fn arm_now(level_words: u32, stream_end: bool) -> bool {
    level_words >= LOW_WORDS || (stream_end && level_words != 0)
}
/// The pump runs at most once a ms (the FIFO holds 8.7 ms).
pub const PUMP_MS: u32 = 1;
/// g1gate_p's audio group (wrapper command, 0x1A / 0x1B bit).
///
/// b6v2: on from the bring-up, with the other groups, not at the first
/// CD_PLAY. CDCLK (33.8688 MHz) is not only the CD-DA stream's clock: by
/// the public accounts (and docs/PCB.md's "weird boot animation without
/// signal") the Dreamcast has no audio crystal of its own and the AICA's
/// master clock is this line; a real drive gives it from power-on. With
/// group 6 off (B4 / B5) the AICA would be dead; with it on only at a play
/// (b6v0 / b6v1) the BIOS has set the AICA up (master volume, the CD
/// input's EFSDL / EFPAN, its sound driver) while the chip had no clock,
/// which fits HW b6v1: "playing", uf 0, no sound. The diagnosis is from
/// the desk; b6v2 is its test.
pub const C_AUDIO_ON: u8 = 0xBE;
pub const GRP_AUDIO: u16 = 1 << 6;
/// Wrapper 0x19 (live G1 levels), the audio balls' pad readback.
pub const LV1_CDCLK: u16 = 1 << 3;
pub const LV1_SCK: u16 = 1 << 4;
pub const LV1_SDAT: u16 = 1 << 5;
pub const LV1_LRCK: u16 = 1 << 6;
pub const LV1_EMPH: u16 = 1 << 7;
/// The pad check (`PF b4 au pad`): this many reads of 0x19, `PAD_GAP_US`
/// apart (0.45 ms in all: ~20 LRCK periods; SCK and CDCLK alias to about
/// half), the reads with each pad high counted. A clock that moves reads
/// neither 0 nor all; EMPH (driven low) 0; SDAT 0 unless a play is going.
pub const PAD_READS: u8 = 64;
pub const PAD_GAP_US: u32 = 7;
/// One read into the tally `[CDCLK, SCK, SDAT, LRCK, EMPH]`.
pub fn pad_tally(hi: &mut [u8; 5], lv1: u16) {
    for (i, m) in [LV1_CDCLK, LV1_SCK, LV1_SDAT, LV1_LRCK, LV1_EMPH].iter().enumerate() {
        if lv1 & m != 0 {
            hi[i] = hi[i].saturating_add(1);
        }
    }
}
/// A pad seen both low and high in `PAD_READS` reads.
pub const fn pad_moves(hi: u8) -> bool {
    hi != 0 && hi < PAD_READS
}
const _: () = {
    assert!(RING_BYTES.is_power_of_two() && RING_BYTES >= 2 * 512);
    assert!(FILL_WORDS < FIFO_WORDS && LOW_WORDS < FILL_WORDS);
    assert!(C_AUDIO_ON == 0xB8 + 6);
};

/// Bytes the Dreamcast has taken since a (re)start: pushed bytes minus the
/// FIFO's words (the serialiser's prefetched pair counts as gone).
pub const fn consumed(pushed: u32, level_words: u32) -> u32 {
    pushed.wrapping_sub(level_words.wrapping_mul(2))
}
/// A resume / restart position: whole stereo frames (L / R stay in step).
pub const fn frame_floor(off: u32) -> u32 {
    off & !3
}

// ---- b6v4: the serial format sweep (v55q, core slot 33) ------------------------------------------------

/// v55q's CD-DA serial format register (`fpga/amaranth/hw/cdda.py`; reads
/// back whole; 0 at the core's reset = v55p's stream on v55p's balls).
pub const SL_FMT: u8 = 33;
/// Bits 1:0, the justification: 16 zero bits then the sample (iceGDROM's,
/// v55p's), the sample then 16 zero bits, I2S (the left-justified form one
/// SCK later), 16-bit slots (32 SCK a frame).
pub const FMT_RJ: u16 = 0;
pub const FMT_LJ: u16 = 1;
pub const FMT_I2S: u16 = 2;
pub const FMT_S16: u16 = 3;
/// LRCK low for left; SDAT / LRCK change on SCK's rising edge; LSB first;
/// the FPGA's own 441 Hz square instead of the FIFO's samples (the FIFO is
/// still drained); EMPH driven high / not driven.
pub const FMT_LRCK_INV: u16 = 1 << 2;
pub const FMT_SCK_INV: u16 = 1 << 3;
pub const FMT_LSB: u16 = 1 << 4;
pub const FMT_TONE: u16 = 1 << 5;
pub const FMT_EMPH_HI: u16 = 1 << 6;
pub const FMT_EMPH_Z: u16 = 2 << 6;
/// Signal / ball numbers of the selector fields (bits 15:8).
pub const SIG_SCK: u8 = 0;
pub const SIG_SDAT: u8 = 1;
pub const SIG_LRCK: u8 = 2;
pub const SIG_EMPH: u8 = 3;
/// Bits 15:8 for `order`: the signal each ball carries, in ball order (SCK,
/// SDAT, LRCK, EMPH). Each 2-bit field is the signal XOR the ball's own
/// number, so the identity is 0.
pub const fn fmt_order(order: [u8; 4]) -> u16 {
    let mut v = 0u16;
    let mut b = 0;
    while b < 4 {
        v |= (((order[b] ^ b as u8) & 3) as u16) << (8 + 2 * b);
        b += 1;
    }
    v
}
/// The signal on each ball for a register value (the inverse).
pub const fn fmt_balls(code: u16) -> [u8; 4] {
    let mut o = [0u8; 4];
    let mut b = 0;
    while b < 4 {
        o[b] = ((code >> (8 + 2 * b)) as u8 & 3) ^ b as u8;
        b += 1;
    }
    o
}

/// b6v7: rounds of `b4_bus::crd_live` (each up to `b4::AGREE_TRIES` + 1
/// reads) for the FIFO level (slot 30, drained by the audio clock while the
/// output is on) before the strict read.
pub const LEVEL_ROUNDS: u32 = 4;
/// Slot 30's level bits (the FIFO holds up to 768 words).
pub const LEVEL_MASK: u16 = 0x3FF;
/// b6v7: the CD-DA FIFO level read (`b4_cdda::level`). `live` is a
/// `crd_live` round: None if no two reads in a row agreed (the soft miss is
/// counted in the record, not a stop); after `LEVEL_ROUNDS` such rounds,
/// `strict` (`crd`: an agreement, or an ab 5 stop with its cause recorded,
/// i.e. b6v6's behaviour, now only for a bus that never settles).
pub fn level_read<E>(
    mut live: impl FnMut() -> Result<Option<u16>, E>,
    strict: impl FnOnce() -> Result<u16, E>,
) -> Result<u32, E> {
    for _ in 0..LEVEL_ROUNDS {
        if let Some(v) = live()? {
            return Ok((v & LEVEL_MASK) as u32);
        }
    }
    Ok((strict()? & LEVEL_MASK) as u32)
}
const _: () = assert!(FIFO_WORDS <= LEVEL_MASK as u32);

/// b6v7: the format the firmware writes at the bring-up and at every CD_PLAY
/// unless a build asks for the sweep (`NETGD_B6_SWEEP=1`) or another value
/// (`NETGD_B6_FMT`): 0, the core's reset value. v55r (fpga/v55r-ep2c5, the
/// image of [`crate::b4::IMAGE`] since b6v7) puts the core's SCK output on
/// the B3 ball and SDAT on A3, which is how the GDEMU 6.0 board is wired (HW
/// 2026-12-02, v55q + [`FMT_V55Q`]): right-justified 16 bits in a 32-bit
/// half frame, MSB first, no inversion, EMPH driven low, every ball its own
/// signal. The selectors (bits 15:8) are relative to v55r's order.
pub const FMT_DEFAULT: u16 = fmt_order([SIG_SCK, SIG_SDAT, SIG_LRCK, SIG_EMPH]) | FMT_RJ;
const _: () = assert!(FMT_DEFAULT == 0x0000);
/// b6v5 / b6v6 (the v55q image): SCK's ball carries SDAT and SDAT's ball SCK
/// (v55q's A3 / B3 follow the v5.5 T144 table, which has the two swapped on
/// the 6.0 board): the only clean CD-DA on v55q (HW 2026-12-02, b6v4p0500).
/// On v55r it swaps them back (silent). Kept for the record and for a
/// `NETGD_B6_FMT=0x0500` build; the firmware itself never writes it.
pub const FMT_V55Q: u16 = fmt_order([SIG_SDAT, SIG_SCK, SIG_LRCK, SIG_EMPH]) | FMT_RJ;
const _: () = assert!(FMT_V55Q == 0x0500);
/// The slot 33 value the firmware writes for sweep step `idx`: a build's
/// `NETGD_B6_FMT` (`pin`) first, then the sweep's table when the build asked
/// for it (`sweep`), else [`FMT_DEFAULT`] (product and normal test builds:
/// the same value at the bring-up and at every CD_PLAY).
pub const fn fmt_code(pin: Option<u16>, sweep: bool, idx: u8) -> u16 {
    match pin {
        Some(v) => v,
        None if sweep => FMT_TABLE[idx as usize % FMT_STEPS],
        None => FMT_DEFAULT,
    }
}
/// The register held (no step of the sweep ever changes it).
pub const fn fmt_fixed(pin: Option<u16>, sweep: bool) -> bool {
    pin.is_some() || !sweep
}

/// The sweep: every `FMT_STEP_BYTES` of audio gone out since a CD_PLAY the
/// next register value of [`FMT_TABLE`], round and round. Counted in
/// samples played (a pause holds it; a new CD_PLAY starts over), so the
/// seconds a player shows since the play began name the step.
pub const FMT_STEP_S: u32 = 4;
pub const FMT_STEP_BYTES: u32 = FMT_STEP_S * 44_100 * 4;
pub const FMT_STEPS: usize = 84;
/// The orders that keep EMPH on its ball (the identity left out), then the
/// 18 that move it.
const ORDERS3: [[u8; 4]; 5] = [[0, 2, 1, 3], [1, 0, 2, 3], [1, 2, 0, 3], [2, 0, 1, 3], [2, 1, 0, 3]];
const fn orders4() -> [[u8; 4]; 18] {
    let mut o = [[0u8; 4]; 18];
    let mut n = 0;
    let mut a = 0u8;
    while a < 4 {
        let mut b = 0u8;
        while b < 4 {
            let mut c = 0u8;
            while c < 4 {
                if a != b && a != c && b != c && a + b + c != 3 {
                    o[n] = [a, b, c, 6 - a - b - c];
                    n += 1;
                }
                c += 1;
            }
            b += 1;
        }
        a += 1;
    }
    assert!(n == 18);
    o
}
/// Step -> register value. The likely ones first:
/// - 0..7 the disc's samples on v55p's balls: v55p's format, left-justified,
///   I2S (LRCK low = left), I2S (LRCK high = left), left-justified with LRCK
///   inverted, 16-bit slots, 16-bit slots with LRCK inverted, v55p's with
///   LRCK inverted;
/// - 8..15 the same eight with SCK inverted;
/// - 16..19 the FPGA's tone (no disc data involved) as v55p's format,
///   left-justified, I2S, 16-bit slots;
/// - 20..23 LSB first: the four of 16..19's formats with the disc's samples;
/// - 24..27 EMPH high (v55p's, left-justified), EMPH undriven (the same two);
/// - 28..47 the tone with SCK / SDAT / LRCK on each other's balls (5 orders
///   x v55p's, left-justified, I2S, 16-bit slots);
/// - 48..83 the tone with EMPH's ball in the exchange too (18 orders x
///   v55p's, left-justified; the EMPH level, low, goes to the ball left).
pub const FMT_TABLE: [u16; FMT_STEPS] = fmt_table();
const fn fmt_table() -> [u16; FMT_STEPS] {
    const I2S_STD: u16 = FMT_I2S | FMT_LRCK_INV;
    const BASE: [u16; 8] = [
        FMT_RJ,
        FMT_LJ,
        I2S_STD,
        FMT_I2S,
        FMT_LJ | FMT_LRCK_INV,
        FMT_S16,
        FMT_S16 | FMT_LRCK_INV,
        FMT_RJ | FMT_LRCK_INV,
    ];
    const FOUR: [u16; 4] = [FMT_RJ, FMT_LJ, I2S_STD, FMT_S16];
    let mut t = [0u16; FMT_STEPS];
    let mut n = 0;
    let mut i = 0;
    while i < 16 {
        t[n] = BASE[i % 8] | if i >= 8 { FMT_SCK_INV } else { 0 };
        n += 1;
        i += 1;
    }
    i = 0;
    while i < 4 {
        t[n] = FOUR[i] | FMT_TONE;
        t[n + 4] = FOUR[i] | FMT_LSB;
        n += 1;
        i += 1;
    }
    n += 4;
    t[n] = FMT_EMPH_HI | FMT_RJ;
    t[n + 1] = FMT_EMPH_HI | FMT_LJ;
    t[n + 2] = FMT_EMPH_Z | FMT_RJ;
    t[n + 3] = FMT_EMPH_Z | FMT_LJ;
    n += 4;
    i = 0;
    while i < 5 {
        let mut j = 0;
        while j < 4 {
            t[n] = fmt_order(ORDERS3[i]) | FOUR[j] | FMT_TONE;
            n += 1;
            j += 1;
        }
        i += 1;
    }
    let o4 = orders4();
    i = 0;
    while i < 18 {
        t[n] = fmt_order(o4[i]) | FMT_RJ | FMT_TONE;
        t[n + 1] = fmt_order(o4[i]) | FMT_LJ | FMT_TONE;
        n += 2;
        i += 1;
    }
    assert!(n == FMT_STEPS);
    t
}
/// The step `played` bytes into a play that began at step `start`.
pub const fn fmt_step(start: u8, played: u32) -> u8 {
    ((start as u32 + played / FMT_STEP_BYTES) % FMT_STEPS as u32) as u8
}
const _: () = assert!(FMT_STEPS <= 126, "the record keeps step + 1 in 7 bits");
