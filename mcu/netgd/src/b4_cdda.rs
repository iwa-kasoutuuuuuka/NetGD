//! `b4` + B6 (`b6v0`): CD-DA, the firmware side (pure part `psload::cdda`).
//!
//! The samples go out through the v5.5 core's CD-DA block in v55p (core
//! slots 29 control, 30 FIFO level, 31 push; `fpga/amaranth/hw/cdda.py`),
//! onto g1gate_p's group 6 (b6v2: on from the bring-up, `b4_srv.rs` `up`:
//! CDCLK is the AICA's master clock; b6v0 / b6v1 enabled it at the first
//! CD_PLAY and the play was silent on HW).
//! No interrupt touches the bus: everything runs in the service loop, from
//! `srv::check` (every wait in it calls `check`), at most once a ms:
//!
//! - feed: the FPGA FIFO (768 words, 8.7 ms) topped up from the ring by CPU
//!   writes to slot 31 (core mode only: the health check's wrapper mode and
//!   a DMA data phase never see a push);
//! - produce: the ring (4 KB in the NFC SRAM, 23 ms) filled from the card,
//!   one 512-byte CMD17 block per round (two while the FIFO is below half),
//!   through the track file's own extent map (`card::audio_at`); silence
//!   for sectors no audio track holds;
//! - account: the position (`psload::cdda::Play::out`) from the bytes pushed
//!   minus the FIFO's words; the end of the last lap once the FIFO is empty.
//!
//! The deadline while one block is read is the FIFO alone (8.7 ms against
//! ~0.5 ms a CMD17 at 12 MHz); a card stall past it plays silence, counted
//! by the FPGA (slot 29's underflow frames, `PF b4 au sum uf=`).
//!
//! b6v4 (v55q): the serial format register, core slot 33. HW b6v3: the
//! BIOS jingle plays (CDCLK reaches the AICA), all five balls move at the
//! pads, a play runs with uf 0, and nothing is heard. So the format or the
//! SCK / SDAT / LRCK / EMPH balls are not what the AICA wants: this build
//! walked `psload::cdda::FMT_TABLE`, one step every 4 s of audio gone out
//! since the CD_PLAY (`PF b4 au fmt`), or held `NETGD_B6_FMT`. The step
//! is kept in the record's progress word (`t::prev_fmt`).
//!
//! b6v5: HW 2026-12-02 (v55q, `NETGD_B6_FMT=0x0500`): clean CD-DA. The
//! firmware now holds `psload::cdda::FMT_DEFAULT` (0x0500: SCK / SDAT balls
//! swapped, right-justified, MSB first, no inversion, EMPH low), written at
//! the bring-up and at every CD_PLAY; the sweep is a diagnostic build only
//! (`NETGD_B6_SWEEP=1`); `NETGD_B6_FMT` still overrides. `pin=` in the logs
//! (and `PROG_FMT_PIN` in the record) now means "held, no sweep".
//!
//! b6v7 (v55r): the image puts the core's SCK on B3 and SDAT on A3 (the
//! 6.0 board's wiring), so `FMT_DEFAULT` is 0 (the core's reset value);
//! 0x0500 (`FMT_V55Q`) is v55q's and silent on v55r. The FIFO level (slot
//! 30) is read live (`level`).
//!
//! Every stop of the service releases R14 first (`b4.rs` `fpga_off`): the
//! audio balls go with the other groups; nothing here survives a stop.

use super::bus::{self, crd, cwr};
use super::card;
use super::prev;
use super::{dwt, ms};
use defmt::{info, warn};
use psload::cdda as c;
use psload::b4 as t;

type R<T> = Result<T, u8>;

const RING: usize = c::RING_BYTES as usize;
/// NOLOAD (NFC SRAM): every byte is written by the producer before the
/// consumer reads it.
#[link_section = ".nfc"]
static mut RING_BUF: [u8; RING] = [0; RING];
/// The card block the producer copies from (NOLOAD SRAM1: `blk` says
/// whether it holds one).
#[link_section = ".sram1"]
static mut ABLK: [u8; 512] = [0; 512];

struct St {
    pl: c::Play,
    /// The producer's stream position (repeats owed, byte of the lap), and
    /// whether it reached the end of the last lap.
    prep: u8,
    poff: u32,
    pdone: bool,
    /// Ring byte counters since the (re)start: produced, pushed; the
    /// consumed count the position was last advanced to.
    head: u32,
    tail: u32,
    last: u32,
    /// The FPGA output enabled (after the first push of a start).
    armed: bool,
    /// The card block in `ABLK` (`u32::MAX`: none).
    blk: u32,
    t_pump: u32,
    t_uf: u32,
    /// Group 6 is on.
    grp: bool,
    n_play: u32,
    n_blk: u32,
    n_uf: u32,
    n_err: u32,
    rd_max_us: u32,
    lv_min: u32,
    /// The last pad check: reads (of `PAD_READS`) with CDCLK, SCK, SDAT,
    /// LRCK, EMPH high; the checks done; SDAT seen moving in any of them.
    pads: [u8; 5],
    n_pads: u32,
    sdat_moved: u32,
    /// b6v4: bytes gone out since the CD_PLAY (pauses do not count), the
    /// sweep's step and slot 33's value in force, the steps taken.
    fmt_played: u32,
    fmt_idx: u8,
    fmt_code: u16,
    n_fmt: u32,
}
static mut ST: St = St {
    pl: c::PLAY0,
    prep: 0,
    poff: 0,
    pdone: true,
    head: 0,
    tail: 0,
    last: 0,
    armed: false,
    blk: u32::MAX,
    t_pump: 0,
    t_uf: 0,
    grp: false,
    n_play: 0,
    n_blk: 0,
    n_uf: 0,
    n_err: 0,
    rd_max_us: 0,
    lv_min: u32::MAX,
    pads: [0; 5],
    n_pads: 0,
    sdat_moved: 0,
    fmt_played: 0,
    fmt_idx: 0,
    fmt_code: 0,
    n_fmt: 0,
};
fn st() -> &'static mut St {
    unsafe { &mut *core::ptr::addr_of_mut!(ST) }
}

pub fn play() -> &'static c::Play {
    &st().pl
}
pub fn play_mut() -> &'static mut c::Play {
    &mut st().pl
}
/// Playing: the pump has work (cheap, `check` asks every pass).
#[inline(always)]
pub fn active() -> bool {
    unsafe { (*core::ptr::addr_of!(ST)).pl.au == c::Au::Playing }
}
pub fn grp() -> bool {
    st().grp
}
pub fn set_grp() {
    st().grp = true;
}
/// A pad check's tally (`b4_srv.rs` `pads`).
pub fn set_pads(hi: [u8; 5]) {
    let s = st();
    s.pads = hi;
    s.n_pads = s.n_pads.wrapping_add(1);
    if c::pad_moves(hi[2]) {
        s.sdat_moved = s.sdat_moved.wrapping_add(1);
    }
}
/// `PF b4 au pad`: the last check (reads of `n` with the pad high), the
/// checks so far, those that saw SDAT move (samples going out).
pub fn log_pads() {
    let s = st();
    if s.n_pads == 0 {
        return;
    }
    info!(
        "PF b4 au pad n={=u8} cdclk={=u8} sck={=u8} sdat={=u8} lrck={=u8} emph={=u8} clk_ok={=bool} checks={=u32} sdat_moved={=u32}",
        c::PAD_READS,
        s.pads[0],
        s.pads[1],
        s.pads[2],
        s.pads[3],
        s.pads[4],
        c::pad_moves(s.pads[0]) && c::pad_moves(s.pads[1]) && c::pad_moves(s.pads[3]),
        s.n_pads,
        s.sdat_moved
    );
}

/// b6v4: slot 33 written and read back; the step (or the pin) into the
/// record. `why`: 0 the bring-up, 1 a CD_PLAY, 2 a step of the sweep.
fn fmt_set(idx: u8, why: u8) -> R<()> {
    let s = st();
    let code = c::fmt_code(super::FMT_PIN, super::SWEEP, idx);
    cwr(c::SL_FMT, code)?;
    let rb = crd(c::SL_FMT)?;
    s.fmt_idx = idx;
    s.fmt_code = code;
    s.n_fmt = s.n_fmt.wrapping_add(1);
    prev::with(|w| t::prev_fmt(w, if super::FMT_FIXED { t::PROG_FMT_PIN } else { idx as u32 + 1 }));
    info!(
        "PF b4 au fmt step={=u8} code=0x{=u16:04x} rb=0x{=u16:04x} ok={=bool} pin={=bool} why={=u8} played_s={=u32} fad={=u32} t={=u32}",
        idx,
        code,
        rb,
        rb == code,
        super::FMT_FIXED,
        why,
        s.fmt_played / (c::FMT_STEP_BYTES / c::FMT_STEP_S),
        s.pl.fad(),
        ms()
    );
    Ok(())
}
/// The bring-up (core mode, group 6 on or not): the format a play starts
/// with, so an idle line already has it.
pub fn fmt_init() -> R<()> {
    st().fmt_played = 0;
    fmt_set(super::FMT_START, 0)
}
/// A CD_PLAY (not a resume): the sweep starts over, or (with
/// `NETGD_B6_FMT_CONT` set at build time) goes on from the audio played so far.
pub fn fmt_start() -> R<()> {
    if !FMT_CONT {
        st().fmt_played = 0;
        return fmt_set(super::FMT_START, 1);
    }
    if FMT_LOOP {
        // Test builds: the play repeats for ever (as CD_PLAY repeat 15), so
        // one CD_PLAY carries the whole sweep.
        // restart() already copied the host's count to the producer.
        let s = st();
        s.pl.rep = 0xF;
        s.prep = 0xF;
        s.pdone = s.pl.done();
    }
    let idx = c::fmt_step(super::FMT_START, st().fmt_played);
    fmt_set(idx, 1)
}
const FMT_CONT: bool = super::SWEEP && option_env!("NETGD_B6_FMT_CONT").is_some();
/// `NETGD_B6_LOOP` (with `NETGD_B6_FMT_CONT`, sweep builds only): every
/// CD_PLAY repeats for ever.
const FMT_LOOP: bool = super::SWEEP && option_env!("NETGD_B6_LOOP").is_some();
/// The sweep's clock: the step the bytes played ask for.
fn fmt_tick() -> R<()> {
    if super::FMT_FIXED {
        return Ok(());
    }
    let s = st();
    let idx = c::fmt_step(super::FMT_START, s.fmt_played);
    if idx != s.fmt_idx {
        fmt_set(idx, 2)?;
    }
    Ok(())
}

/// The FPGA FIFO's level in words. b6v7: slot 30 moves with the audio
/// clock under the reads, so it is a live read (`bus::crd_live`: no
/// agreement = read again, a soft miss in the record), and only after
/// `psload::cdda::LEVEL_ROUNDS` such rounds the strict `crd` (an ab 5 stop
/// with its cause, b6v6's only path).
fn level() -> R<u32> {
    c::level_read(|| bus::crd_live(c::SL_LEVEL), || crd(c::SL_LEVEL))
}

/// The position up to the sample going out now; the level read.
fn account() -> R<u32> {
    let lv = level()?;
    let s = st();
    let cons = c::consumed(s.tail, lv);
    let delta = cons.wrapping_sub(s.last);
    if delta != 0 && (delta as i32) > 0 {
        let lap = s.pl.lap();
        c::step(&mut s.pl.rep, &mut s.pl.out, lap, delta);
        s.last = cons;
        s.fmt_played = s.fmt_played.wrapping_add(delta);
    }
    Ok(lv)
}

/// Bring the position up to date (Playing only; core mode).
pub fn sync() -> R<()> {
    if active() && bus::mode() == bus::MODE_CORE {
        account()?;
    }
    Ok(())
}

/// The FIFO topped up from the ring; the level after.
fn feed() -> R<u32> {
    let s = st();
    let lv = level()?;
    s.lv_min = s.lv_min.min(lv);
    let room = c::FILL_WORDS.saturating_sub(lv);
    let have = s.head.wrapping_sub(s.tail) / 2;
    let n = room.min(have);
    let ring = unsafe { &*core::ptr::addr_of!(RING_BUF) };
    for _ in 0..n {
        let i = (s.tail as usize) % RING;
        cwr(c::SL_PUSH, u16::from_le_bytes([ring[i], ring[i + 1]]))?;
        s.tail = s.tail.wrapping_add(2);
    }
    if !s.armed && c::arm_now(lv + n, s.pdone && s.head == s.tail) {
        // Half a FIFO of the new stream is in (or all there is): output on
        // (earlier would play the wait as silence and count it as an
        // underflow; at the first word, b6v0, the second block's read
        // outlasted a short first piece).
        cwr(c::SL_CTRL, c::CTRL_ENABLE | c::CTRL_CLEAR_UF)?;
        s.armed = true;
    }
    Ok(lv + n)
}

/// The ring filled from the stream: silence as needed, at most one new
/// card block. Ok(true): a block was read. Err(()): the card failed.
fn produce() -> Result<bool, ()> {
    let s = st();
    let hd = card::disc();
    let lap = s.pl.lap();
    let ring = unsafe { &mut *core::ptr::addr_of_mut!(RING_BUF) };
    let blk = unsafe { &mut *core::ptr::addr_of_mut!(ABLK) };
    let mut read = false;
    while !s.pdone {
        let used = s.head.wrapping_sub(s.tail);
        let free = c::RING_BYTES - used.min(c::RING_BYTES);
        if free == 0 {
            break;
        }
        let idx = (s.head as usize) % RING;
        let contig = (RING - idx) as u32;
        let k = match c::src(hd, s.pl.start, lap, s.poff) {
            c::Src::Zero(n) => {
                let k = n.min(free).min(contig);
                ring[idx..idx + k as usize].fill(0);
                k
            }
            c::Src::File { ti, foff, n } => {
                let Some((lba, bo)) = card::audio_at(ti, foff) else { return Err(()) };
                if s.blk != lba {
                    if read {
                        break;
                    }
                    let c0 = dwt::now();
                    if !card::audio_block(lba, blk) {
                        s.blk = u32::MAX;
                        return Err(());
                    }
                    let us = dwt::now().wrapping_sub(c0) / (bootcore::part::MCK_HZ / 1_000_000);
                    s.rd_max_us = s.rd_max_us.max(us);
                    s.blk = lba;
                    s.n_blk = s.n_blk.wrapping_add(1);
                    read = true;
                }
                let k = n.min(512 - bo).min(free).min(contig);
                ring[idx..idx + k as usize].copy_from_slice(&blk[bo as usize..(bo + k) as usize]);
                k
            }
        };
        if k == 0 {
            // Never with poff < lap (src gives at least a byte); a guard.
            s.pdone = true;
            break;
        }
        s.head = s.head.wrapping_add(k);
        c::step(&mut s.prep, &mut s.poff, lap, k);
        s.pdone = s.poff >= lap && s.prep == 0;
    }
    Ok(read)
}

/// What a pump round saw.
pub enum Out {
    None,
    /// The last byte went out: the caller finishes (PAUSE, SECNR).
    Finished,
    /// A card read failed: the caller fails the play (PAUSE, SECNR).
    Failed,
}

/// One round (Playing, core mode, at most once a ms; else nothing).
#[inline(never)]
pub fn pump() -> R<Out> {
    let s = st();
    if s.pl.au != c::Au::Playing || bus::mode() != bus::MODE_CORE {
        return Ok(Out::None);
    }
    let now = ms();
    if now.wrapping_sub(s.t_pump) < c::PUMP_MS {
        return Ok(Out::None);
    }
    s.t_pump = now;
    feed()?;
    for _ in 0..c::PUMP_BLOCKS {
        let read = match produce() {
            Ok(r) => r,
            Err(()) => {
                s.n_err = s.n_err.wrapping_add(1);
                halt()?;
                warn!("PF b4 au err fad={=u32} blk={=u32}", s.pl.fad(), s.n_blk);
                return Ok(Out::Failed);
            }
        };
        let lv = feed()?;
        if !read || lv >= c::LOW_WORDS {
            break;
        }
    }
    // The FPGA's silent frames (sticky, saturating at 255), every 100 ms.
    if s.armed && now.wrapping_sub(s.t_uf) >= 100 {
        s.t_uf = now;
        let w = crd(c::SL_CTRL)?;
        if w & 0x02 != 0 {
            s.n_uf = s.n_uf.wrapping_add((w >> 8) as u32);
            cwr(c::SL_CTRL, c::CTRL_ENABLE | c::CTRL_CLEAR_UF)?;
        }
    }
    let lv = account()?;
    fmt_tick()?;
    if s.pdone && s.head == s.tail && lv == 0 {
        halt()?;
        info!(
            "PF b4 au end fad={=u32} t={=u32} blk={=u32} uf={=u32} rd_max_us={=u32} lv_min={=u32}",
            s.pl.fad(),
            now,
            s.n_blk,
            s.n_uf,
            s.rd_max_us,
            s.lv_min
        );
        return Ok(Out::Finished);
    }
    Ok(Out::None)
}

/// A start or a resume: the stream from the play's position (whole stereo
/// frames), the FIFO flushed, output off until the first push.
pub fn restart() -> R<()> {
    let s = st();
    cwr(c::SL_CTRL, c::CTRL_CLEAR_UF | c::CTRL_FLUSH)?;
    s.pl.out = c::frame_floor(s.pl.out);
    s.prep = s.pl.rep;
    s.poff = s.pl.out;
    s.pdone = s.pl.done();
    s.head = 0;
    s.tail = 0;
    s.last = 0;
    s.armed = false;
    s.blk = u32::MAX;
    s.t_pump = ms().wrapping_sub(c::PUMP_MS);
    s.t_uf = ms();
    s.n_play = s.n_play.wrapping_add(1);
    s.lv_min = u32::MAX;
    Ok(())
}

/// Output off, the FIFO and the ring dropped; the position kept (whole
/// frames). Pause, stop, the end, an error.
pub fn halt() -> R<()> {
    let s = st();
    cwr(c::SL_CTRL, c::CTRL_CLEAR_UF | c::CTRL_FLUSH)?;
    s.armed = false;
    s.head = 0;
    s.tail = 0;
    s.last = 0;
    s.pl.out = c::frame_floor(s.pl.out);
    Ok(())
}

/// `PF b4 au sum` (with `PF b4 sum`, once CD-DA was used).
pub fn log_sum() {
    log_pads();
    let s = st();
    if s.n_play == 0 {
        return;
    }
    info!(
        "PF b4 au fmt sum step={=u8} code=0x{=u16:04x} pin={=bool} start={=u8} played_s={=u32} sets={=u32}",
        s.fmt_idx,
        s.fmt_code,
        super::FMT_FIXED,
        super::FMT_START,
        s.fmt_played / (c::FMT_STEP_BYTES / c::FMT_STEP_S),
        s.n_fmt
    );
    info!(
        "PF b4 au sum au={=u8} start={=u32} end={=u32} rep={=u8} fad={=u32} plays={=u32} blk={=u32} uf={=u32} err={=u32} rd_max_us={=u32} lv_min={=u32} grp={=bool}",
        s.pl.au as u8,
        s.pl.start,
        s.pl.end,
        s.pl.rep,
        s.pl.fad(),
        s.n_play,
        s.n_blk,
        s.n_uf,
        s.n_err,
        s.rd_max_us,
        s.lv_min,
        s.grp
    );
}
