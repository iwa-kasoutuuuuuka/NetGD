//! `ps-run6g`: Run E stage E3 (`docs/research/ag16k-ps-plan-runE3-dma.md`),
//! a child of E2 (`pinfind_run6e.rs`: its ack, BSY, byte count, refresh
//! check, host check, completion). A CD_READ with FEATURES bit 0 that
//! `psload::run6g::plan_g` gives the DMA act reaches E2's exchange as a
//! read; its data phase is [`dma`] instead of E2's PIO blocks:
//!
//! 1. STATUS 0xD0 (numbered), the read FIFO empty.
//! 2. A chunk of at most `PREFILL_WORDS` (4080 = 255 bursts; <= 3 sectors
//!    = the whole read) pushed with DMA off (nothing pops): each push
//!    counted on slot 10 as E2's, a refresh / host check every 256 pushes.
//! 3. The first chunk only: the byte count (the whole transfer, even,
//!    <= 0xFFFE), IRR 0x02, ERROR 0, STATUS 0xD0 again (no INTRQ, BSY
//!    through the data phase); then the data phase opens: a refresh with
//!    group 2 (0xBA) and its 0x1A check (groups 1 / 2 / 4 / 5).
//! 4. Slot 19 = DMA device -> host (read back): the core raises DMARQ for
//!    each whole burst. The wait: the level read (a read without two equal
//!    samples skipped), the host checked every 64 passes (a new command /
//!    reset: DMA off, no completion, back to E2; a second time ab 68), a
//!    refresh when due (group 2 reloaded). The first chunk standing 300 ms:
//!    ab 64; a later standstill of 300 ms, or 6.6 s from the first push:
//!    ab 65; the level rising twice in a row: ab 66. Two zero reads: the
//!    chunk is out; more to send: slot 19 = 0 (DMARQ down, Holly waits
//!    between bursts) and the next chunk from 2.
//! 5. Slot 19 = 0 (read back), DMACK's falls (0x15) read in wrapper mode as
//!    the count allowed from now on, DMACKn high and the DMARQ pad low
//!    there (ab 43 / 67); the byte count = the bytes the host took. E2
//!    then posts the completion: SECNR (paused), IRR 0x03, ERROR 0, STATUS
//!    0x50 | INTRQ | number, INTRQ down within 50 ms.
//!
//! Every abort releases R14 first (`fail`; the armed paths then write slot
//! 19 = 0). Group 2 is not refreshed after the data phase and expires by
//! itself (~2.8 s; DMARQ stays driven low until then). `PF e3 d` per DMA
//! read (`psload::run6g::Q_*`), `PF e3 sum w=[served, drained, ended by
//! the host, fast]`.

use super::*;
use crate::pinfind::r6::g as rg;
use psload::run6g as g;

struct G {
    /// The plan gave the DMA act to the command being served.
    now: bool,
    /// DMA reads served / drained; data phases the host ended.
    nserved: u8,
    ndone: u8,
    nhost: u8,
    q: [[u32; g::NQ]; g::NDMA_MAX as usize],
}
static mut GS: G = G { now: false, nserved: 0, ndone: 0, nhost: 0, q: [[0; g::NQ]; g::NDMA_MAX as usize] };
fn gs() -> &'static mut G {
    unsafe { &mut *core::ptr::addr_of_mut!(GS) }
}

/// The plan of one command (`psload::run6g::plan_g`): the DMA act comes
/// back as E2's read with [`is_dma`] set for this command.
#[cfg(not(feature = "ps-run6h"))]
pub(super) fn plan(d: &mut e::Drv, v: u32, cmd: u8, feat: u8, bc: u16, pk: &[u8; 12], now: u32) -> e::Act {
    let s = gs();
    match g::plan_g(d, v, s.ndone, s.nserved, cmd, feat, bc, pk, now) {
        g::GAct::Dma { fad, cnt } => {
            s.now = true;
            e::Act::Read { fad, cnt }
        }
        g::GAct::E2(a) => {
            s.now = false;
            a
        }
    }
}
/// Is the command being served the DMA read?
#[inline(always)]
pub(super) fn is_dma() -> bool {
    gs().now
}

/// One level read (slot 10) while Holly may be popping: up to 4 cycles for
/// two equal samples; None if none was (not an abort: read again).
fn level() -> Result<Option<u32>, u8> {
    guard(t::ACC_CRD, t::SL_RLVL)?;
    for _ in 0..4 {
        let (w, st) = s11::read_core(t::SL_RLVL).ok_or(t::AB_TRIP)?;
        if st {
            return Ok(Some(w as u32));
        }
    }
    Ok(None)
}

/// Out-of-line copies of E2's helpers (one call each instead of inlined).
#[inline(never)]
fn el(r: &Res, c: u32) -> u32 {
    us_since(r, c)
}
#[inline(never)]
fn nowc(r: &Res) -> u32 {
    s11::now(r.tb)
}
#[inline(never)]
fn host(seq: u8) -> Result<bool, u8> {
    gone(seq)
}


#[cfg(feature = "ps-run6h")]
#[path = "pinfind_run6h_dma.rs"]
mod hb;
#[cfg(feature = "ps-run6h")]
pub(super) use hb::{count, dev_reset, dma_h, dma_sent, is_devrst, plan};

/// R14 first, then DMA off (best effort): the abort code to return.
#[inline(never)]
fn dfail(r: &mut Res, ab: u8) -> u8 {
    s11::master_release();
    let _ = cwr(r, t::SL_XFER, t::XFER_OFF, false);
    rg::set_dphase(false);
    ab
}

/// Slot 19 = `v`, read back (bits 0..3), written once more if it differs;
/// still wrong: ab 69.
fn xfer(r: &mut Res, v: u16) -> Result<(), u8> {
    for _ in 0..2 {
        cwr(r, t::SL_XFER, v, false)?;
        if crd(t::SL_XFER)? & g::XFER_RB_MASK == v & g::XFER_RB_MASK {
            return Ok(());
        }
    }
    Err(dfail(r, g::AB_E3_XFER))
}

/// 0x15, DMACK's falls (wrapper mode), into `q[Q_D15A + i]`.
fn counts(q: &mut [u32; g::NQ], i: usize) -> Result<(), u8> {
    q[g::Q_D15A + i] = wlive(t::W_DMACK, 0)? as u32;
    Ok(())
}

/// DMA off at the end of a data phase (or the host's end of it): slot 19
/// = 0 read back; in wrapper mode the DMACK falls taken as allowed from
/// now on, DMACKn high and the DMARQ pad low checked.
fn dma_off(r: &mut Res, q: &mut [u32; g::NQ]) -> Result<(), u8> {
    xfer(r, t::XFER_OFF)?;
    q[g::Q_TEND] = ms(r);
    q[g::Q_ST] |= g::QS_OFF as u32;
    to_wrap()?;
    counts(q, 1)?;
    rg::set_dmack_ok(q[g::Q_D15B] as u16);
    rg::set_dphase(false);
    let lv1 = wlive(t::W_LV1, g::lv1_mask_g(false))?;
    if !t::dmackn_high(lv1) {
        return fail(t::AB_DMACK);
    }
    if g::dmarq_bad_g(lv1, false) {
        return fail(g::AB_E3_DMARQ);
    }
    to_core()
}

/// The data phase of a DMA read of `cnt` sectors from `fad` (the numbered
/// ack is done). Ok(true): the host took every word (DMA off, the byte
/// count set; the caller posts the completion). Ok(false): a new command or
/// a reset ended it (DMA off if it was on, no completion).
#[inline(never)]
pub(super) fn dma(r: &mut Res, k: usize, tok: u16, fad: u32, cnt: u16, x: &mut X) -> Result<bool, u8> {
    let s = gs();
    let q = &mut s.q[s.nserved as usize];
    s.nserved += 1;
    *q = [0; g::NQ];
    q[g::Q_K] = k as u32;
    q[g::Q_FAD] = fad;
    q[g::Q_CNT] = cnt as u32;
    if rg::fast() {
        q[g::Q_ST] |= g::QS_FAST as u32;
    }
    let seq = t::cmd_seq(tok);
    let nw = cnt as u32 * (e::SECTOR_BYTES / 2);
    let mut crc = e::CRC_INIT;
    let mut nslow = 0u16;
    let mut done = 0u32;
    let mut ca = 0u32;
    // BSY (numbered), the FIFO empty.
    bsy(r, tok)?;
    if crd(t::SL_RLVL)? != 0 {
        return fail(g::AB_E3_PUSH);
    }
    let c0 = nowc(r);
    loop {
        // A chunk (DMA off: nothing pops): each push counted.
        let n = g::chunk_words(nw - done);
        let mut i = 0u32;
        while i < n {
            if i != 0 && i % g::FILL_CHECK_WORDS == 0 {
                maybe_ref(r)?;
                if host(seq)? {
                    q[g::Q_ST] |= g::QS_HOST as u32;
                    return host_end(r, q, done != 0);
                }
            }
            let j = done + i;
            let w = e::sector_word(fad + j / 1024, j % 1024);
            rg::push(r, w, &mut nslow)?;
            let mut lv = crd(t::SL_RLVL)? as u32;
            if lv == i {
                x.rt |= t::BRT_FIFO;
                cwr(r, t::SL_FIFO, w, false)?;
                lv = crd(t::SL_RLVL)? as u32;
            }
            if lv != i + 1 || el(r, c0) > g::E3_MAX_MS * 1_000 {
                return Err(dfail(r, g::AB_E3_PUSH));
            }
            crc = e::crc_word(crc, w);
            if j < 5 {
                x.hd[j as usize] = w;
            }
            i += 1;
        }
        q[g::Q_NCHUNK] += 1;
        if done == 0 {
            // The first chunk: the data-in envelope, BSY, no INTRQ; then
            // the data phase opens (group 2 by a refresh).
            q[g::Q_FILL_US] = el(r, c0);
            q[g::Q_PRE] = n;
            q[g::Q_LV0] = crd(t::SL_RLVL)? as u32;
            q[g::Q_ST] |= g::QS_FILLED as u32;
            byte_count(r, g::dma_bc(nw * 2), &mut x.rt)?;
            wr_rb(r, t::SL_IRR, t::IRR_DATA_IN, 0x00FF, t::BRT_IRR, &mut x.rt)?;
            wr_rb(r, t::SL_ERROR, 0, 0x00FF, t::BRT_ERR, &mut x.rt)?;
            bsy(r, tok)?;
            if host(seq)? {
                q[g::Q_ST] |= g::QS_HOST as u32;
                return Ok(false);
            }
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            rg::set_dphase(true);
            to_wrap()?;
            refresh(r, false)?;
            counts(q, 0)?;
            to_core()?;
            q[g::Q_H24A] = crd(t::SL_HOSTRD)? as u32;
            q[g::Q_H25A] = crd(t::SL_HOSTDATA)? as u32;
        }
        // DMA on; wait for the chunk to leave.
        xfer(r, g::XFER_DMA_RD)?;
        let cm0 = nowc(r);
        if done == 0 {
            ca = cm0;
            q[g::Q_TARM] = ms(r);
            q[g::Q_ST] |= g::QS_ARMED as u32;
        }
        let mut lvp = n;
        let mut cm = cm0;
        let mut zeros = 0u8;
        let mut bad = 0u8;
        let mut it = 0u32;
        let ab = loop {
            check()?;
            it = it.wrapping_add(1);
            if it % 64 == 0 {
                if host(seq)? {
                    q[g::Q_ST] |= g::QS_HOST as u32;
                    q[g::Q_PUSHED] = done + n;
                    return host_end(r, q, true);
                }
                let t0 = r.t_ref;
                maybe_ref(r)?;
                q[g::Q_NREF] += (r.t_ref != t0) as u32;
            }
            if el(r, c0) > g::E3_MAX_MS * 1_000 {
                break g::AB_E3_STALL;
            }
            if el(r, cm) > g::E3_STALL_MS * 1_000 {
                break if done == 0 && lvp == n { g::AB_E3_START } else { g::AB_E3_STALL };
            }
            let Some(lv) = level()? else {
                q[g::Q_NSKIP] += 1;
                continue;
            };
            if lv > lvp {
                // Twice in a row (one torn read is no reason to stop).
                bad += 1;
                if bad >= 2 {
                    break g::AB_E3_LEVEL;
                }
                continue;
            }
            bad = 0;
            if lv < lvp {
                if done == 0 && lvp == n {
                    q[g::Q_FIRST_US] = el(r, ca);
                    q[g::Q_ST] |= g::QS_MOVED as u32;
                }
                lvp = lv;
                cm = nowc(r);
            }
            zeros = if lv == 0 { zeros + 1 } else { 0 };
            if zeros >= g::E3_ZEROS {
                break 0;
            }
        };
        q[g::Q_PUSHED] = done + n;
        if ab != 0 {
            return Err(dfail(r, ab));
        }
        done += n;
        if done == nw {
            break;
        }
        // DMARQ down (DMA off) for the next chunk's pushes.
        xfer(r, t::XFER_OFF)?;
    }
    q[g::Q_DONE_US] = nowc(r);
    q[g::Q_EMPTY_US] = el(r, ca);
    q[g::Q_ST] |= (g::QS_EMPTY | g::QS_PUSHED) as u32;
    q[g::Q_NSLOW] = nslow as u32;
    dma_off(r, q)?;
    byte_count(r, g::dma_bc(done * 2), &mut x.rt)?;
    q[g::Q_H24B] = crd(t::SL_HOSTRD)? as u32;
    q[g::Q_H25B] = crd(t::SL_HOSTDATA)? as u32;
    s.ndone += 1;
    x.blk = cnt as u8;
    x.n = done * 2;
    x.crc = !crc;
    x.push_us = q[g::Q_FILL_US];
    x.drain_us = q[g::Q_EMPTY_US];
    x.rds = q[g::Q_H25B] as u16;
    Ok(true)
}

/// The host wrote a new command or reset during the exchange (`dphase`:
/// the data phase was open): DMA off and the counts if so, no completion,
/// back to E2; the second time in a run, ab 68.
fn host_end(r: &mut Res, q: &mut [u32; g::NQ], dphase: bool) -> Result<bool, u8> {
    if dphase {
        dma_off(r, q)?;
        let s = gs();
        s.nhost += 1;
        if s.nhost >= 2 {
            return fail(g::AB_E3_HOST2);
        }
    }
    Ok(false)
}

#[cfg(feature = "ps-run6h")]
pub(super) fn posted(_r: &Res) {}
/// The completion STATUS was written (E2's `post`): the time from the
/// FIFO found empty (`Q_DONE_US` held its cycle stamp).
#[cfg(not(feature = "ps-run6h"))]
pub(super) fn posted(r: &Res) {
    let s = gs();
    if s.now {
        let q = &mut s.q[(s.nserved as usize).saturating_sub(1)];
        q[g::Q_DONE_US] = el(r, q[g::Q_DONE_US]);
    }
}

/// `PF e3 d` (one per DMA read), `PF e3 sum`.
#[cfg(feature = "ps-run6h")]
pub(super) fn log() {
    hb::log();
}
#[cfg(not(feature = "ps-run6h"))]
pub(super) fn log() {
    let s = gs();
    for i in 0..s.nserved as usize {
        info!("PF e3 d w={=[?]}", &s.q[i][..]);
        cortex_m::asm::delay(C_LOG_GAP);
    }
    info!("PF e3 sum w={=[?]}", &[s.nserved, s.ndone, s.nhost, rg::fast() as u8][..]);
}
