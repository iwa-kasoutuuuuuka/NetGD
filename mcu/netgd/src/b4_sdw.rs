//! R215: writing files to the SD card from the Dreamcast over the BBA,
//! b4's side (`docs/research/ag16k-b8-bba-sdwrite-plan.md`; the pure part,
//! the rules and their tests: `psload::sdw`). Only behind the resident with
//! the OGF update on, and not in a `NETGD_B4_SDW=0` build (on by default since
//! b7v14, R218).
//!
//! NetGD's vendor packet `0xE0` on the primary (the GD-ROM), answered before
//! every table of the service:
//!
//! - `E0 10 "NGSW" t` ARM: the allow list is built (the fixed areas, the
//!   runs of `NETGD.BIT`, `NETGD.OGF` and the mounted image's files), then
//!   device 1 answers as an ATA disk over the whole card until DISARM, a
//!   Dreamcast reset, or `t` seconds without traffic;
//! - `E0 11 "NGSW"` DISARM;
//! - `E0 12 lba bytes flags` VERIFY: the CRC-32 of a range read from the
//!   card by the MCU (data-in 16 bytes), chained across commands;
//! - `E0 13` INFO (data-in 48 bytes).
//!
//! Device 1 (core slots 0x80..; its own FIFOs and flow control): IDENTIFY,
//! READ / WRITE SECTORS (LBA28, LBA48), SET FEATURES / FLUSH CACHE (GOOD:
//! every write has closed its CMD25 and waited out the card's busy before its
//! completion), the rest ABRT. PIO only. A write that touches the allow list
//! is refused whole (ABRT before its data phase). A write streams by CMD25
//! from the 512-word FIFO: the next block's DRQ goes up as soon as a block is
//! whole in the FIFO, so the host writes block k + 1 while block k goes to
//! the card. Every exit of a write command closes the CMD25 (CMD12 and the
//! busy; dropped, `hsmci::MultiWrite` resets and sends CMD12 itself) before
//! the service goes on: nothing else touches the card while one is open.
//!
//! Logged as `PF b4 sdw ...`.

use super::{ack, bsy, card, check, complete, count, data_in, s, Pkt, Src, HOST_WAIT_MS, LAST_RD, R, X0};
use super::super::bus::{self, cpop1, crd, crd1_live, cwr};
use super::super::{dwt, ms};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use defmt::{info, warn};
use psload::b1;
use psload::b4 as t;
use psload::run6 as r6;
use psload::run6e as e;
use psload::sdw as sd;

/// Device 1's slots.
const D_HW: u8 = 0x80;
const D_STATUS: u8 = 0x81;
const D_DEVICE: u8 = 0x82;
const D_ERROR: u8 = 0x83;
const D_CMD: u8 = 0x84;
const D_SC: u8 = 0x85;
const D_S6: u8 = 0x86;
const D_S7: u8 = 0x87;
const D_S8: u8 = 0x88;
const D_RLVL: u8 = 0x8A;
const D_WLVL: u8 = 0x8B;
const D_XFER: u8 = 0x93;

static mut SESS: sd::Sess = sd::Sess::new();
static mut FIX: Option<sd::Fixed> = None;
static NRUNS: AtomicU32 = AtomicU32::new(0);
/// The last device-1 command number served (0xFF: none).
static SEQ1: AtomicU32 = AtomicU32::new(0xFF);
/// `PF b4 sdw` timing: write bytes, their us (whole command), the card's
/// share (CMD25 begin / feed / end), the host's (waits for blocks); read
/// bytes and us; lines logged.
static W_BYTES: AtomicU32 = AtomicU32::new(0);
static W_US: AtomicU32 = AtomicU32::new(0);
static W_CARD_US: AtomicU32 = AtomicU32::new(0);
static W_HOST_US: AtomicU32 = AtomicU32::new(0);
static R_BYTES: AtomicU32 = AtomicU32::new(0);
static R_US: AtomicU32 = AtomicU32::new(0);
static NLOG: AtomicU32 = AtomicU32::new(0);
const NLOG_MAX: u32 = 16;

fn ss() -> &'static mut sd::Sess {
    unsafe { &mut *core::ptr::addr_of_mut!(SESS) }
}
fn fix() -> Option<sd::Fixed> {
    unsafe { *core::ptr::addr_of!(FIX) }
}
fn us_of(c: u32) -> u32 {
    c / (bootcore::part::MCK_HZ / 1_000_000)
}
/// The first `NLOG_MAX` per-command lines (`sdw r` / `sdw w` / `sdw cmd`),
/// `NETGD_B4_DIAG=1` builds only (R218); failed commands are always logged.
fn logit() -> bool {
    crate::b4::DIAG && NLOG.fetch_add(1, Relaxed) < NLOG_MAX
}

/// Device 1 answers (the session is armed).
pub(super) fn armed() -> bool {
    super::super::SDW && ss().armed
}

/// Traffic of the session at `now`: its timeout and the auto-quiesce.
fn touch(now: u32) {
    ss().touch(now);
    LAST_RD.store(now, Relaxed);
}

/// End the session (any context of the service loop): device 1 closed, every
/// cached map forgotten.
pub(super) fn end(why: sd::End) {
    if !ss().armed {
        return;
    }
    ss().disarm(why);
    let _ = cwr(D_XFER, sd::XFER_OFF);
    bus::dev1_open(false);
    card::sdw_after();
    let s = ss();
    info!(
        "PF b4 sdw end={=u8} wr_cmds={=u32} wr_sec={=u32} rd_sec={=u32} refused={=u32} first_ref={=u32} io_err={=u32} t={=u32}",
        why as u8,
        s.wr_cmds,
        s.wr_sectors,
        s.rd_sectors,
        s.refused,
        s.first_refused,
        s.io_err,
        ms()
    );
}

/// The service loop's look, every pass while armed: the idle timeout.
pub(super) fn tick() {
    if armed() && ss().timed_out(ms()) {
        // `timed_out` disarmed it; close device 1 the same way
        ss().armed = true;
        end(sd::End::Timeout);
    }
}

/// A Dreamcast reset (DC_RSTn) while armed ends the session.
pub(super) fn on_dc_reset() {
    if armed() {
        end(sd::End::Reset);
    }
}

/// Device 1's RESET_SEEN while armed (KOS `g1_ata_init`'s SRST, or the
/// reset of a DC_RSTn): cleared; the core put device 1 back to its
/// post-reset state itself (BSY, then 0x50 and the ATA signature).
pub(super) fn dev1_reset() -> R<()> {
    let hw1 = crd(D_HW)?;
    if hw1 & r6::HW_RESET_SEEN != 0 && hw1 & r6::HW_IN_RESET == 0 {
        cwr(D_HW, r6::clear_reset_seen_word(hw1))?;
        SEQ1.store(r6::cmd_seq(crd(D_HW)?) as u32, Relaxed);
    }
    Ok(())
}

/// `PF b4 sdw sum` (with the service's `PF b4 sum`), after a session ran.
pub(super) fn log_sum() {
    let s = ss();
    if s.n_arm == 0 {
        return;
    }
    let (wb, wu, rb, ru) = (W_BYTES.load(Relaxed), W_US.load(Relaxed), R_BYTES.load(Relaxed), R_US.load(Relaxed));
    info!(
        "PF b4 sdw sum armed={=bool} n_arm={=u16} wr_cmds={=u32} wr_sec={=u32} wr_kbps={=u32} card_us={=u32} host_us={=u32} rd_sec={=u32} rd_kbps={=u32} refused={=u32} io_err={=u32} why={=u8}",
        s.armed,
        s.n_arm,
        s.wr_cmds,
        s.wr_sectors,
        sd::kbps(wb as u64, wu),
        W_CARD_US.load(Relaxed),
        W_HOST_US.load(Relaxed),
        s.rd_sectors,
        sd::kbps(rb as u64, ru),
        s.refused,
        s.io_err,
        s.why as u8
    );
}

// ---- E0 10..13 on the primary -------------------------------------------------------------------

/// ARM: the allow list, then device 1 open. A command left pending on
/// device 1 from before (a probe the host gave up on) is ended with ABRT so
/// device 1 is not left BSY.
fn arm(timeout_s: u16) -> Result<(), sd::Why> {
    // ARM again: the old session ends first (its allow list is rebuilt)
    if armed() {
        end(sd::End::Disarm);
    }
    let t0 = ms();
    let prot = card::sdw_prot();
    let card_ok = card::card_in() && card::sdw_cap() != 0;
    let (pr, runs) = match prot {
        Ok((f, n)) => {
            unsafe { FIX = Some(f) };
            NRUNS.store(n as u32, Relaxed);
            (Ok(()), n)
        }
        Err(w) => (Err(w), 0),
    };
    let r = ss().arm(ms(), timeout_s, card_ok, pr);
    let f = fix().unwrap_or(sd::Fixed { cap: 0, part_lba: 0, bk_boot: 0, vol_end: 0 });
    info!(
        "PF b4 sdw arm ok={=bool} why={=u8} cap={=u32} part={=u32} bk={=u16} vol_end={=u32} runs={=u32} timeout_s={=u16} ms={=u32}",
        r.is_ok(),
        ss().why as u8,
        f.cap,
        f.part_lba,
        f.bk_boot,
        f.vol_end,
        runs as u32,
        timeout_s,
        ms().wrapping_sub(t0)
    );
    r?;
    bus::dev1_open(true);
    let stale = (|| -> R<()> {
        cwr(D_XFER, sd::XFER_OFF)?;
        let hw1 = crd(D_HW)?;
        if hw1 & r6::HW_CMD_PEND != 0 {
            let tok = hw1 & r6::HW_TOKEN;
            cwr(D_HW, r6::ack_word(tok))?;
            cwr(D_ERROR, sd::ERR_ABRT as u16)?;
            cwr(D_STATUS, r6::status_word(sd::ST_ERR, false, tok))?;
        }
        dev1_reset()?;
        SEQ1.store(r6::cmd_seq(crd(D_HW)?) as u32, Relaxed);
        Ok(())
    })();
    if stale.is_err() {
        end(sd::End::Stop);
        return Err(sd::Why::Io);
    }
    Ok(())
}

/// VERIFY: the CRC state after `bytes` from `lba`, read into the window
/// (20 sectors a CMD18). None: a card error.
fn verify_read(lba: u32, bytes: u32, mut st: u32) -> R<Option<u32>> {
    let buf = card::sdw_buf_bytes();
    let per = (buf.len() / 512) as u32;
    let mut done = 0u32;
    let mut l = lba;
    while done < bytes {
        let left = bytes - done;
        let k = left.div_ceil(512).min(per);
        let chunk = &mut buf[..(k * 512) as usize];
        if !card::sdw_read(l, chunk) {
            card::win_reset();
            return Ok(None);
        }
        let use_n = left.min(k * 512) as usize;
        st = b1::crc32_update(st, &chunk[..use_n]);
        done += use_n as u32;
        l += k;
        check()?;
    }
    card::win_reset();
    Ok(Some(st))
}

/// One `E0 10..13` packet (out of line: the service loop stays as it was).
#[inline(never)]
pub(super) fn serve(k: u32, p: &Pkt, pk: &[u8; 12]) -> R<()> {
    let c = sd::decode(pk).unwrap_or(sd::Cmd::Bad);
    let mut x = X0;
    let tok = p.tok;
    if !ack(tok, &mut x.rt)? {
        return Ok(());
    }
    x.st |= t::XS_ACK;
    if armed() {
        touch(ms());
    }
    let mut reply = 0usize;
    let r: Result<(), sd::Why> = match c {
        sd::Cmd::Arm { timeout_s } => {
            bsy(tok)?;
            let r = arm(timeout_s);
            if r.is_ok() {
                // a CD-DA play would read the card between the session's
                // commands
                super::au_stop_for_sdw()?;
            }
            r
        }
        sd::Cmd::Disarm => {
            end(sd::End::Disarm);
            Ok(())
        }
        sd::Cmd::Info => {
            let fl = if card::card_in() { sd::INFO_F_CARD } else { 0 };
            let o = ss().info(fl, fix().as_ref(), NRUNS.load(Relaxed) as u16, ms());
            s().buf[..sd::INFO_LEN].copy_from_slice(&o);
            reply = sd::INFO_LEN;
            Ok(())
        }
        sd::Cmd::Verify { lba, bytes, cont } => match ss().verify(lba, bytes, cont, card::sdw_cap()) {
            Ok(st0) => {
                bsy(tok)?;
                let c0 = dwt::now();
                let t0 = ms();
                let st = verify_read(lba, bytes, st0)?;
                ss().verify_done(lba, bytes, st);
                let ms_ = ms().wrapping_sub(t0);
                info!(
                    "PF b4 sdw verify lba={=u32} bytes={=u32} cont={=bool} ok={=bool} crc=0x{=u32:08x} ms={=u32} kbps={=u32}",
                    lba,
                    bytes,
                    cont,
                    st.is_some(),
                    b1::crc32_finish(st.unwrap_or(0)),
                    ms_,
                    sd::kbps(bytes as u64, us_of(dwt::now().wrapping_sub(c0)))
                );
                touch(ms());
                match st {
                    Some(st) => {
                        s().buf[..sd::VERIFY_LEN].copy_from_slice(&sd::verify_reply(st, bytes));
                        reply = sd::VERIFY_LEN;
                        Ok(())
                    }
                    None => Err(sd::Why::Io),
                }
            }
            Err(w) => Err(w),
        },
        sd::Cmd::Bad => {
            ss().why = sd::Why::BadCmd;
            Err(sd::Why::BadCmd)
        }
    };
    if reply != 0 {
        if !data_in(tok, Src::Buf(0, reply as u16), reply as u32, &mut x)? {
            x.st |= t::XS_DROP;
            return Ok(());
        }
        x.st |= t::XS_DATA;
    }
    let sv = s();
    let a = match r {
        Ok(()) => e::GOOD,
        Err(_) => e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0),
    };
    let (err, st) = match a {
        e::Act::Done { err, st, .. } => (err, st),
        _ => (0, r6::ST_ATA_IDLE),
    };
    complete(tok, err, st, false, &mut x)?;
    if !matches!(c, sd::Cmd::Verify { .. } | sd::Cmd::Info) || r.is_err() {
        info!("PF b4 sdw k={=u32} sub=0x{=u8:02x} why={=u8} armed={=bool}", k, pk[1], ss().why as u8, ss().armed);
    }
    Ok(())
}

// ---- device 1 -----------------------------------------------------------------------------------

/// Device 1's task file with its command number read on both sides.
fn take1(hw1: u16) -> R<(u16, sd::Regs)> {
    let mut tok = hw1 & r6::HW_TOKEN;
    let mut r = sd::Regs::default();
    for _ in 0..4 {
        r = sd::Regs {
            cmd: crd(D_CMD)?,
            sc: crd(D_SC)?,
            s6: crd(D_S6)?,
            s7: crd(D_S7)?,
            s8: crd(D_S8)?,
            dev: crd(D_DEVICE)? as u8,
        };
        let again = crd(D_HW)? & r6::HW_TOKEN;
        if again == tok {
            break;
        }
        tok = again;
    }
    Ok((tok, r))
}

/// The numbered ack on device 1: false = a newer command replaced it.
fn ack1(tok: u16) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    cwr(D_HW, r6::ack_word(tok))?;
    let mut hw = crd(D_HW)?;
    if r6::cmd_seq(hw) == seq && hw & r6::HW_CMD_PEND != 0 {
        cwr(D_HW, r6::ack_word(tok))?;
        hw = crd(D_HW)?;
    }
    Ok(r6::cmd_seq(hw) == seq)
}

/// A newer command or a reset on device 1 since the take?
fn gone1(seq: u8) -> R<bool> {
    let hw = crd(D_HW)?;
    Ok(r6::cmd_seq(hw) != seq || hw & r6::HW_RESET_SEEN != 0)
}

/// STATUS of device 1, numbered (a write for an older command is dropped
/// by the core), with or without INTRQ. No wait for the host's Status read:
/// KOS polls Alt Status, and the next Command write clears INTRQ.
fn st1(tok: u16, st: u8, irq: bool) -> R<()> {
    cwr(D_STATUS, r6::status_word(st, irq, tok))
}
fn bsy1(tok: u16) -> R<()> {
    st1(tok, r6::ATA_BSY | sd::ST_IDLE, false)
}

/// The completion: ERROR, flow control off, STATUS with INTRQ.
fn done1(tok: u16, err: u8) -> R<()> {
    cwr(D_ERROR, err as u16)?;
    cwr(D_XFER, sd::XFER_OFF)?;
    st1(tok, if err != 0 { sd::ST_ERR } else { sd::ST_IDLE }, true)
}

/// The end of a data command: GOOD if `ok`; else `err` (a card error), or,
/// with no card error, ABRT unless a newer command or a reset took device 1
/// meanwhile (then nothing: the status is theirs).
fn fin1(tok: u16, ok: bool, err: u8) -> R<()> {
    if ok {
        return done1(tok, 0);
    }
    if err != 0 {
        return done1(tok, err);
    }
    if gone1(r6::cmd_seq(tok))? {
        return cwr(D_XFER, sd::XFER_OFF);
    }
    done1(tok, sd::ERR_ABRT)
}

/// A data-in block of `src` words (at most the read FIFO): BSY, the FIFO
/// empty, the words pushed by the DMAC and counted, DRQ with INTRQ, then the
/// host drains it. Ok(false): a newer command / a reset, a FIFO that did
/// not count, or the host did not drain within `HOST_WAIT_MS`.
fn in_block(tok: u16, src: &[u16]) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    bsy1(tok)?;
    if crd(D_RLVL)? != 0 {
        return Ok(false);
    }
    if !bus::push1(src)? || crd(D_RLVL)? as usize != src.len() {
        return Ok(false);
    }
    st1(tok, sd::ST_DRQ, true)?;
    let c0 = ms();
    loop {
        if crd1_live(D_RLVL)? == Some(0) {
            return Ok(true);
        }
        if gone1(seq)? {
            return Ok(false);
        }
        if ms().wrapping_sub(c0) > HOST_WAIT_MS {
            count(t::C_NHOST, 1);
            return Ok(false);
        }
        check()?;
    }
}

/// IDENTIFY: 256 words.
fn identify(tok: u16) -> R<()> {
    let cap = card::sdw_cap();
    let b = card::sdw_buf();
    let mut sum = 0u32;
    for (i, w) in b[..255].iter_mut().enumerate() {
        *w = sd::identify_word_raw(i, cap);
        sum = sd::identify_sum(sum, *w);
    }
    b[255] = sd::identify_integrity(sum);
    cwr(D_XFER, sd::XFER_PIO_RD)?;
    let ok = in_block(tok, &b[..256])?;
    card::win_reset();
    fin1(tok, ok, 0)
}

/// READ SECTORS: batches of [`sd::RD_BATCH`] sectors (the read FIFO), each
/// read by CMD18 into the window and pushed whole before its DRQ.
fn read1(tok: u16, lba: u32, n: u32) -> R<()> {
    let c0 = dwt::now();
    cwr(D_XFER, sd::XFER_PIO_RD)?;
    let mut done = 0u32;
    let mut ok = true;
    let mut io = false;
    while done < n {
        let k = (n - done).min(sd::RD_BATCH);
        let b = card::sdw_buf();
        let bytes = unsafe { core::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, (k * 512) as usize) };
        if !card::sdw_read(lba + done, bytes) {
            io = true;
            ok = false;
            break;
        }
        if !in_block(tok, &b[..(k * 256) as usize])? {
            ok = false;
            break;
        }
        done += k;
    }
    card::win_reset();
    ss().read_done(done, !io);
    let us = us_of(dwt::now().wrapping_sub(c0));
    R_BYTES.fetch_add(done * 512, Relaxed);
    R_US.fetch_add(us, Relaxed);
    fin1(tok, ok, if io { sd::ERR_UNC | sd::ERR_ABRT } else { 0 })?;
    if !ok || logit() {
        info!("PF b4 sdw r lba={=u32} n={=u32} done={=u32} ok={=bool} io={=bool} us={=u32} kbps={=u32}", lba, n, done, ok, io, us, sd::kbps(done as u64 * 512, us));
    }
    Ok(())
}

/// WRITE SECTORS: CMD25 of `n` sectors, fed block by block from the write
/// FIFO with PIO write flow control (the core raises BSY after each block's
/// 256th word; the next DRQ goes up once a block is whole in the FIFO).
/// Ok(false) from the loop (a newer command, a reset, the host's wait): the
/// CMD25 is dropped (CMD12) and no completion is posted.
fn write1(tok: u16, lba: u32, n: u32) -> R<()> {
    let seq = r6::cmd_seq(tok);
    let c0 = dwt::now();
    let mut card_c = 0u32;
    let mut host_c = 0u32;
    cwr(D_XFER, sd::XFER_PIO_WR)?;
    let cb = dwt::now();
    let Some(mut mw) = card::sdw_begin(lba, n) else {
        ss().write_done(0, false);
        return done1(tok, sd::ERR_ABRT);
    };
    card_c = card_c.wrapping_add(dwt::now().wrapping_sub(cb));
    // the first block's DRQ: no INTRQ (ATA PIO data-out)
    st1(tok, sd::ST_DRQ, false)?;
    let b = card::sdw_buf();
    let mut fed = 0u32;
    // 0 ok, 1 host / newer command / reset, 2 card
    let mut how = 0u8;
    'blk: while fed < n {
        let ch = dwt::now();
        let t0 = ms();
        loop {
            if let Some(lv) = crd1_live(D_WLVL)? {
                if lv >= sd::SECTOR_WORDS {
                    break;
                }
            }
            if gone1(seq)? {
                how = 1;
                break 'blk;
            }
            if ms().wrapping_sub(t0) > HOST_WAIT_MS {
                count(t::C_NHOST, 1);
                how = 1;
                break 'blk;
            }
            check()?;
        }
        host_c = host_c.wrapping_add(dwt::now().wrapping_sub(ch));
        if sd::drq_next(fed, n) {
            st1(tok, sd::ST_DRQ, true)?;
        }
        for w in b[..256].iter_mut() {
            *w = cpop1()?;
        }
        // Review R215 #1: an SRST, a DC reset or a new command clears the
        // FIFO; one that came after the level check made some of these pops
        // read an empty FIFO. Such a block never goes to the card.
        if gone1(seq)? {
            how = 1;
            break;
        }
        let cf = dwt::now();
        let bytes = unsafe { core::slice::from_raw_parts(b.as_ptr() as *const u8, 512) };
        let ok = card::sdw_feed(&mut mw, bytes);
        card_c = card_c.wrapping_add(dwt::now().wrapping_sub(cf));
        if !ok {
            how = 2;
            break;
        }
        fed += 1;
        super::super::beat();
    }
    card::win_reset();
    let ce = dwt::now();
    let ok = if how == 0 {
        card::sdw_end(mw)
    } else {
        // CMD12 and the busy (or the controller's reset) on the way out
        drop(mw);
        false
    };
    card_c = card_c.wrapping_add(dwt::now().wrapping_sub(ce));
    // `fed` blocks went to the card; after a failed end the last may not
    // have been programmed
    ss().write_done(fed, ok);
    touch(ms());
    let us = us_of(dwt::now().wrapping_sub(c0));
    W_BYTES.fetch_add(fed * 512, Relaxed);
    W_US.fetch_add(us, Relaxed);
    W_CARD_US.fetch_add(us_of(card_c), Relaxed);
    W_HOST_US.fetch_add(us_of(host_c), Relaxed);
    fin1(tok, ok, if how == 2 || (how == 0 && !ok) { sd::ERR_ABRT } else { 0 })?;
    if !ok || logit() {
        info!(
            "PF b4 sdw w lba={=u32} n={=u32} fed={=u32} ok={=bool} how={=u8} us={=u32} card_us={=u32} host_us={=u32} kbps={=u32}",
            lba,
            n,
            fed,
            ok,
            how,
            us,
            us_of(card_c),
            us_of(host_c),
            sd::kbps(fed as u64 * 512, us)
        );
    }
    Ok(())
}

/// A device-1 command (`hw1`: its HW_INFO, COMMAND_PEND set). Not armed:
/// counted, unanswered (as before R215).
#[inline(never)]
pub(super) fn dev1(hw1: u16) -> R<()> {
    let seq = r6::cmd_seq(hw1);
    if SEQ1.load(Relaxed) == seq as u32 {
        return Ok(());
    }
    SEQ1.store(seq as u32, Relaxed);
    count(t::C_NDEV1, 1);
    if !armed() {
        return Ok(());
    }
    let (tok, r) = take1(hw1)?;
    SEQ1.store(r6::cmd_seq(tok) as u32, Relaxed);
    if !ack1(tok)? {
        return Ok(());
    }
    touch(ms());
    let cap = card::sdw_cap();
    let op = sd::plan(&r, cap);
    if let sd::Op::Fail(err, why) = op {
        if logit() {
            info!("PF b4 sdw cmd=0x{=u16:04x} dev=0x{=u8:02x} err=0x{=u8:02x} why={=u8}", r.cmd, r.dev, err, why as u8);
        }
    }
    match op {
        sd::Op::Identify => identify(tok)?,
        sd::Op::Good => done1(tok, 0)?,
        sd::Op::Fail(err, why) => {
            ss().why = why;
            done1(tok, err)?
        }
        sd::Op::Read { lba, n } => read1(tok, lba, n)?,
        sd::Op::Write { lba, n } => {
            let f = fix().unwrap_or(sd::Fixed { cap: 0, part_lba: 0, bk_boot: 0, vol_end: 0 });
            let p = card::sdw_runs(NRUNS.load(Relaxed) as usize);
            match ss().write(&f, &p, lba, n) {
                Ok(()) => write1(tok, lba, n)?,
                Err(w) => {
                    if ss().refused <= 8 {
                        warn!("PF b4 sdw refused lba={=u32} n={=u32} why={=u8}", lba, n, w as u8);
                    }
                    done1(tok, sd::ERR_ABRT)?
                }
            }
        }
    }
    touch(ms());
    Ok(())
}
