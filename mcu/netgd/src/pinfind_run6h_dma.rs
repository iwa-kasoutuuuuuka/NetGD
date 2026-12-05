//! `ps-run6h` (B3), inside E3 (`pinfind_run6g.rs`): the plan of a command
//! against the GDI (`psload::run6h::plan_h`), the DMA CD_READ from the SD
//! card, ATA DEVICE RESET, the counters and the `PF b3 r` records.
//!
//! A DMA read of `cnt` sectors (any length inside one track):
//!
//! 1. STATUS 0xD0 (numbered), the read FIFO empty (else ab 63, E3's).
//! 2. Per chunk (`run6g::chunk_words`, <= 4080 words, DMA off: nothing
//!    pops): a refresh when due and the host check (a new command, a
//!    reset or a NOP: DMA off, no completion, back to E2: `RES_HOST`); the
//!    chunk's sectors into the window (`b3::win_load`; a failed SD read:
//!    `RES_SD`); the words pushed: SMC + DMAC (`b3::push`) and the level
//!    (slot 10) must then be the chunk (else the SMC is off for the run
//!    and the read ends `RES_PUSH`), or bit-banged and counted word by
//!    word as E3 (ab 63 there, as E3).
//! 3. The first chunk only: E3's data-in envelope (byte count, IRR 0x02,
//!    ERROR 0, BSY) and the data phase opened (group 2 by a refresh).
//! 4. Slot 19 = DMA (read back); E3's drain wait (level reads, the host
//!    check every 64 passes, refreshes); limits `H_START_MS`,
//!    `H_STALL_MS`, `h_max_ms(cnt)`: past one, DMA off and no completion
//!    (`RES_START` / `RES_STALL` / `RES_LONG`; the BIOS resets the drive
//!    and asks again, F0 §9.3) -- no abort. The level rising twice: ab 66.
//! 5. Empty: slot 19 = 0, DMACK falls taken as allowed, DMACKn / DMARQ
//!    checked (ab 43 / 67, E3's), the byte count; E2 posts the completion.
//!
//! R14 is released first on every abort (`fail` / `dfail`).

use super::*;
use psload::run6h as h;

struct HS {
    devrst: bool,
    cnt: u32,
    sent: u32,
    ndone: u32,
    nserved: u32,
    q: [[u32; h::NR]; h::NRD],
}
static mut HS0: HS = HS { devrst: false, cnt: 0, sent: 0, ndone: 0, nserved: 0, q: [[0; h::NR]; h::NRD] };
fn hs() -> &'static mut HS {
    unsafe { &mut *core::ptr::addr_of_mut!(HS0) }
}
use crate::pinfind::b3;

/// The plan of one command (`run6h::plan_h` with the GDI and the raw
/// variant): a DMA read comes back as E2's read with `is_dma()` set (its
/// length in `HS.cnt`), DEVICE RESET as an ATA `Done` with `is_devrst()`.
pub(in super::super) fn plan(d: &mut e::Drv, _v: u32, cmd: u8, feat: u8, bc: u16, pk: &[u8; 12], now: u32) -> e::Act {
    let s = gs();
    let x = hs();
    s.now = false;
    x.devrst = false;
    let a = h::plan_h(d, b3::disc(), b3::var(), x.ndone, cmd, feat, bc, pk, now);
    if !h::act_ok_h(&a) {
        return e::Act::Stop(e::WHY_LONG);
    }
    match a {
        h::HAct::Dma { fad, cnt } => {
            s.now = true;
            x.cnt = cnt;
            e::Act::Read { fad, cnt: cnt.min(0xFFFF) as u16 }
        }
        h::HAct::DevReset => {
            x.devrst = true;
            e::Act::Done { err: 1, st: 0, ata: true }
        }
        h::HAct::E2(a) => a,
        // B3's variants never set VH_GDEMU (B5 only): never planned here.
        h::HAct::Gdemu(_) | h::HAct::Var(_) => e::check(d, e::SENSE_ILLEGAL, e::ASC_BAD_OP, 0),
    }
}
pub(in super::super) fn is_devrst() -> bool {
    hs().devrst
}
/// Sectors the host took in the last DMA read (E2's `after` moves the head).
pub(in super::super) fn dma_sent() -> u32 {
    hs().sent
}

/// The counters a command moves (`PF b3 sum`).
pub(in super::super) fn count(cmd: u8, pk: &[u8; 12], a: &e::Act) {
    b3::count_add(h::C_NCMD, 1);
    match cmd {
        h::ATA_NOP => b3::count_add(h::C_NNOP, 1),
        h::ATA_DEVICE_RESET => b3::count_add(h::C_NDEVRST, 1),
        e::ATA_SET_FEATURES => b3::count_add(h::C_NEF, 1),
        _ => {}
    }
    if cmd == e::PACKET && pk[0] == e::OP_GET_TOC {
        b3::count_add(h::C_NTOC, 1);
    }
    match *a {
        e::Act::Done { st: t::ST_CHECK, .. } => b3::count_add(h::C_NCHECK, 1),
        e::Act::Read { .. } if !is_dma() => b3::count_add(h::C_NPIO, 1),
        _ => {}
    }
}

/// ATA DEVICE RESET (after the numbered ack and the SECNR check): the
/// ATAPI signature (IRR 1, byte count 0xEB14 with SECNR kept), ERROR 0x01,
/// STATUS 0x00 numbered and without INTRQ (`ide.rs` `CMD_DEVICE_RESET`).
pub(in super::super) fn dev_reset(r: &mut Res, tok: u16, x: &mut X) -> Result<(), u8> {
    let s6 = crd(t::SL_SECNR)?;
    wr_rb(r, t::SL_SECNR, (s6 & 0x00FF) | (t::LBA_MID_SIG as u16) << 8, 0xFFFF, t::BRT_BC, &mut x.rt)?;
    let s7 = crd(t::SL_LBAH)?;
    wr_rb(r, t::SL_LBAH, (s7 & 0xFF00) | 0x00EB, 0xFFFF, t::BRT_BC, &mut x.rt)?;
    wr_rb(r, t::SL_IRR, 0x01, 0x00FF, t::BRT_IRR, &mut x.rt)?;
    wr_rb(r, t::SL_ERROR, 0x01, 0x00FF, t::BRT_ERR, &mut x.rt)?;
    cwr(r, t::SL_STATUS, t::status_word(0x00, false, tok), false)?;
    x.st |= e::XS_DONE;
    Ok(())
}

/// The data phase ended without a completion (`res`): DMA off if it was
/// armed, the counts; Ok(false) to E2 (no completion, the next pass takes
/// what came).
fn end_h(r: &mut Res, q: &mut [u32; h::NR], armed: bool, res: u8) -> Result<bool, u8> {
    if armed {
        off_h(r, q)?;
    }
    q[h::R_RES] = res as u32;
    Ok(false)
}

/// E3's `dma_off` for a B3 record: slot 19 = 0 (read back), the DMACK falls
/// allowed from now on, DMACKn high and the DMARQ pad low (ab 43 / 67).
fn off_h(r: &mut Res, q: &mut [u32; h::NR]) -> Result<(), u8> {
    xfer(r, t::XFER_OFF)?;
    q[h::R_TEND] = ms(r);
    to_wrap()?;
    let d15 = wlive(t::W_DMACK, 0)?;
    q[h::R_D15] = d15 as u32;
    rg::set_dmack_ok(d15);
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

/// The DMA read of `hs().cnt` sectors from `fad` (the numbered ack is done).
/// Ok(true): every word went (DMA off, the byte count set; E2 posts the
/// completion). Ok(false): it ended without one (the record says why).
#[inline(never)]
pub(in super::super) fn dma_h(r: &mut Res, k: usize, tok: u16, fad: u32, x: &mut X) -> Result<bool, u8> {
    let st = hs();
    let cnt = st.cnt;
    st.sent = 0;
    let mut q = [0u32; h::NR];
    q[h::R_K] = super::super::super::ntot().wrapping_sub(1);
    q[h::R_FAD] = fad;
    q[h::R_CNT] = cnt;
    q[h::R_T] = ms(r);
    let _ = k;
    b3::count_add(h::C_NREAD, 1);
    let res = inner(r, tok, fad, cnt, x, &mut q);
    let st = hs();
    st.nserved += 1;
    let i = (st.nserved as usize - 1) % h::NRD;
    st.q[i] = q;
    if let Ok(true) = res {
        st.ndone += 1;
        st.sent = cnt;
        b3::count_add(h::C_NREAD_OK, 1);
        b3::count_add(h::C_NSEC, cnt);
    }
    match q[h::R_RES] as u8 {
        h::RES_HOST => b3::count_add(h::C_NHOST, 1),
        h::RES_SD => b3::count_add(h::C_NSDERR, 1),
        h::RES_PUSH => b3::count_add(h::C_NPUSHBAD, 1),
        _ => {}
    }
    // One short live line per read (a boot makes ~5..20).
    info!(
        "PF b3 rd k={=u32} fad={=u32} cnt={=u32} res={=u8} t={=u32} ms={=u32} smc={=u32} bb={=u32}",
        q[h::R_K],
        fad,
        cnt,
        q[h::R_RES] as u8,
        q[h::R_T],
        q[h::R_TEND].wrapping_sub(q[h::R_T]),
        q[h::R_NSMC],
        q[h::R_NBB]
    );
    res
}

fn inner(r: &mut Res, tok: u16, fad: u32, cnt: u32, x: &mut X, q: &mut [u32; h::NR]) -> Result<bool, u8> {
    let seq = t::cmd_seq(tok);
    let nw = cnt * h::SECTOR_WORDS;
    let mut crc = e::CRC_INIT;
    let mut nslow = 0u16;
    let mut done = 0u32;
    let mut armed = false;
    let mut ca = 0u32;
    bsy(r, tok)?;
    // Words a read ended without a completion left (a command write clears
    // the FIFO, so not expected): no completion, the BIOS asks again.
    if crd(t::SL_RLVL)? != 0 {
        return end_h(r, q, false, h::RES_FIFO);
    }
    let rst0 = super::super::super::super::rstn::count();
    b3::win_reset();
    let _ = b3::take_sd_us();
    let c0 = nowc(r);
    let max_us = h::h_max_ms(cnt).saturating_mul(1_000);
    loop {
        let n = g::chunk_words(nw - done);
        let (s0, off, ns) = h::window(done, n);
        maybe_ref(r)?;
        if host(seq)? || super::super::super::super::rstn::count() != rst0 {
            q[h::R_PUSHED] = done;
            return end_h(r, q, armed, h::RES_HOST);
        }
        if b3::run_over(ms(r)) {
            q[h::R_PUSHED] = done;
            return end_h(r, q, armed, h::RES_RUN);
        }
        if !b3::win_load(fad + s0, ns, &mut || maybe_ref(r))? {
            q[h::R_SD_US] += b3::take_sd_us();
            q[h::R_PUSHED] = done;
            return end_h(r, q, armed, h::RES_SD);
        }
        q[h::R_SD_US] += b3::take_sd_us();
        // A DC_super::super::super::super::rstnn fall seen by a refresh during the SD reads.
        if super::super::super::super::rstn::count() != rst0 {
            q[h::R_PUSHED] = done;
            return end_h(r, q, armed, h::RES_HOST);
        }
        let wds = &b3::words()[off as usize..(off + n) as usize];
        let cp = nowc(r);
        if b3::smc_ok() {
            guard(t::ACC_CWR, t::SL_FIFO)?;
            let ok = b3::push(wds);
            check()?;
            let lv = crd(t::SL_RLVL)? as u32;
            if !ok || lv != n {
                q[h::R_LVBAD] = lv << 16 | n;
                q[h::R_PUSHED] = done;
                b3::smc_bad();
                return end_h(r, q, armed, h::RES_PUSH);
            }
            q[h::R_NSMC] += 1;
        } else {
            // E3's pushes: each counted on slot 10 (DMA off), a refresh /
            // host check every 256.
            for i in 0..n {
                if i != 0 && i % g::FILL_CHECK_WORDS == 0 {
                    maybe_ref(r)?;
                    if host(seq)? || super::super::super::super::rstn::count() != rst0 {
                        q[h::R_PUSHED] = done + i;
                        return end_h(r, q, armed, h::RES_HOST);
                    }
                }
                let w = wds[i as usize];
                rg::push(r, w, &mut nslow)?;
                let mut lv = crd(t::SL_RLVL)? as u32;
                if lv == i {
                    x.rt |= t::BRT_FIFO;
                    cwr(r, t::SL_FIFO, w, false)?;
                    lv = crd(t::SL_RLVL)? as u32;
                }
                if lv != i + 1 {
                    return Err(dfail(r, g::AB_E3_PUSH));
                }
            }
            q[h::R_NBB] += 1;
        }
        q[h::R_PUSH_US] += el(r, cp);
        for (j, &w) in wds.iter().enumerate() {
            crc = e::crc_word(crc, w);
            let a = done as usize + j;
            if a < 5 {
                x.hd[a] = w;
            }
        }
        if done == 0 {
            q[h::R_W0] = wds[0] as u32;
        }
        q[h::R_NCHUNK] += 1;
        if !armed {
            // E3's data-in envelope, BSY, no INTRQ; the data phase opens.
            byte_count(r, g::dma_bc(nw * 2), &mut x.rt)?;
            wr_rb(r, t::SL_IRR, t::IRR_DATA_IN, 0x00FF, t::BRT_IRR, &mut x.rt)?;
            wr_rb(r, t::SL_ERROR, 0, 0x00FF, t::BRT_ERR, &mut x.rt)?;
            bsy(r, tok)?;
            if host(seq)? {
                return end_h(r, q, false, h::RES_HOST);
            }
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            rg::set_dphase(true);
            to_wrap()?;
            refresh(r, false)?;
            to_core()?;
        }
        // No DMA mode after a DC_super::super::super::super::rstnn fall (the arming refresh or one
        // between chunks saw it): DMA off (dphase cleared), no completion.
        if super::super::super::super::rstn::count() != rst0 {
            q[h::R_PUSHED] = done;
            return end_h(r, q, true, h::RES_HOST);
        }
        xfer(r, g::XFER_DMA_RD)?;
        let cm0 = nowc(r);
        if !armed {
            armed = true;
            ca = cm0;
            q[h::R_TARM] = ms(r);
        }
        let first = done == 0;
        let mut lvp = n;
        let mut moved = false;
        let mut cm = cm0;
        let mut zeros = 0u8;
        let mut bad = 0u8;
        let mut it = 0u32;
        let res = loop {
            check()?;
            it = it.wrapping_add(1);
            if it % 64 == 0 {
                if host(seq)? {
                    break h::RES_HOST;
                }
                maybe_ref(r)?;
                // A DC_RSTn fall (seen by that refresh): the data phase
                // ends now, DMA mode off.
                if super::super::super::super::rstn::count() != rst0 {
                    break h::RES_HOST;
                }
                if b3::run_over(ms(r)) {
                    break h::RES_RUN;
                }
            }
            if el(r, c0) > max_us {
                break h::RES_LONG;
            }
            if el(r, cm) > if moved { h::H_STALL_MS } else { h::H_START_MS } * 1_000 {
                break if moved { h::RES_STALL } else { h::RES_START };
            }
            let Some(lv) = level()? else {
                q[h::R_NSKIP] += 1;
                continue;
            };
            if lv > lvp {
                bad += 1;
                if bad >= 2 {
                    return Err(dfail(r, g::AB_E3_LEVEL));
                }
                continue;
            }
            bad = 0;
            if lv < lvp {
                if first && !moved {
                    q[h::R_FIRST_US] = el(r, ca);
                }
                moved = true;
                lvp = lv;
                cm = nowc(r);
            }
            zeros = if lv == 0 { zeros + 1 } else { 0 };
            if zeros >= g::E3_ZEROS {
                break h::RES_OK;
            }
        };
        q[h::R_DRAIN_MAX_US] = q[h::R_DRAIN_MAX_US].max(el(r, cm0));
        if res != h::RES_OK {
            q[h::R_PUSHED] = done + n;
            return end_h(r, q, true, res);
        }
        done += n;
        q[h::R_PUSHED] = done;
        if done == nw {
            break;
        }
        xfer(r, t::XFER_OFF)?;
    }
    q[h::R_EMPTY_US] = el(r, ca);
    q[h::R_CRC] = !crc;
    off_h(r, q)?;
    byte_count(r, g::dma_bc(done * 2), &mut x.rt)?;
    q[h::R_H24] = crd(t::SL_HOSTRD)? as u32;
    q[h::R_H25] = crd(t::SL_HOSTDATA)? as u32;
    q[h::R_RES] = h::RES_OK as u32;
    let _ = nslow;
    x.blk = cnt.min(255) as u8;
    x.n = done * 2;
    x.crc = !crc;
    x.push_us = q[h::R_PUSH_US];
    x.drain_us = q[h::R_EMPTY_US];
    x.rds = q[h::R_H25] as u16;
    Ok(true)
}

/// `PF b3 r` (the last `NRD` DMA reads, oldest first), `PF b3 sum`.
pub(in super::super) fn log() {
    let s = hs();
    let n = (s.nserved as usize).min(h::NRD);
    for i in 0..n {
        let j = (s.nserved as usize - n + i) % h::NRD;
        info!("PF b3 r i={=u32} w={=[?]}", (s.nserved as usize - n + i) as u32, &s.q[j][..]);
        cortex_m::asm::delay(C_LOG_GAP);
    }
    info!("PF b3 reads served={=u32} done={=u32}", s.nserved, s.ndone);
    b3::log_sum();
}
