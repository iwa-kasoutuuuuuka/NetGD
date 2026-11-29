//! `ps-run6e`: Run E stage E2 (`docs/research/ag16k-ps-plan-runE2.md`), a
//! child of E0b's loop (`pinfind_run6b.rs`: the take, the refresh, `post`,
//! `irq_wait`, `wr_rb`, the records). Every command the loop takes is
//! planned by `psload::run6e::plan` (the table, the variant's disc and
//! policies) and executed here:
//!
//! - `Stop`: recorded, not answered (no ack, BSY stays, no INTRQ); the loop
//!   takes no more commands and ends `E2_STOP_OBS_MS` later (no abort).
//! - `Done`: the numbered ack, IRR 0x03 (not for an ATA command), ERROR,
//!   STATUS 0x50 / 0x11 | INTRQ | number, INTRQ down within 20 ms.
//! - `In` / `Read`: the numbered ack; slot 19 = PIO read flow control (the
//!   core shows BSY between blocks); per block (one sector, or the whole
//!   small reply): a refresh first if the last is `E2_REF_MS` old, STATUS
//!   0xD0, the words pushed and counted (read FIFO empty before, each push
//!   counted, `E2_PUSH_MS` cap), the byte count, IRR 0x02 / ERROR 0 (first
//!   block), STATUS 0x58 | INTRQ, INTRQ down, the FIFO drained within
//!   `E2_DRAIN_MS`; then STATUS 0xD0, slot 19 off, the completion as `Done`.
//! - `Out` (SET_MODE): IRR 0x00, the byte count, STATUS 0x58 | INTRQ, the
//!   host's words in the write FIFO within `E2_OUT_MS`, popped and kept,
//!   STATUS 0xD0, the completion.
//!
//! The drive status the table changed goes to SECNR (slot 6 low byte) and
//! is read back before the completion. A newer command or a reset on the
//! way ends the exchange without a completion (the next pass takes it).
//! `PF e2 x` per command (CRC-32 and the first words of the data sent),
//! `PF e2 sum`.

use super::*;
use psload::run6e as e;

#[derive(Clone, Copy)]
struct X {
    /// `run6e::act_code`, `WHY_*`, `XS_*`, the retries (`t::BRT_*`), the
    /// blocks drained.
    a: u8,
    why: u8,
    st: u8,
    rt: u8,
    blk: u8,
    /// Bytes sent (data-in) / received (data-out).
    n: u32,
    /// `Done`: STATUS << 24 | the sense kept (key, ASC, ASCQ).
    ck: u32,
    crc: u32,
    /// The first words sent (data-out: the words received).
    hd: [u16; 5],
    irq: u16,
    sec: u16,
    push_us: u32,
    drain_us: u32,
    /// Host Data reads (slot 25) at the end of the data phase.
    rds: u16,
}
const X0: X = X { a: 0, why: 0, st: 0, rt: 0, blk: 0, n: 0, ck: 0, crc: 0, hd: [0; 5], irq: 0, sec: 0, push_us: 0, drain_us: 0, rds: 0 };

struct S {
    d: e::Drv,
    x: [X; NPKT],
    nx: u8,
    why: u8,
    kstop: u8,
    buf: [u8; e::REPLY_MAX],
}
/// All zero (.bss, no flash copy); `init` sets the drive.
static mut S2: S = S {
    d: e::Drv { di: 0, drv: 0, head: 0, sense: [0; 3], mode: [0; e::MODE_SET], ntur: 0, t_tur0: 0, seen: 0, nsec: 0 },
    x: [X0; NPKT],
    nx: 0,
    why: 0,
    kstop: 0,
    buf: [0; e::REPLY_MAX],
};
fn s2() -> &'static mut S {
    unsafe { &mut *core::ptr::addr_of_mut!(S2) }
}

/// The drive from the variant (before E-pre writes SECNR).
pub(crate) fn init() {
    s2().d = e::drv_new(crate::pinfind::variant());
}
/// SECNR as the drive stands (E-pre, a reset, the service check).
pub(crate) fn secnr_word() -> u16 {
    e::secnr_word(&s2().d)
}
/// SECNR at the start (`PF r6 cfg secnr=`).
pub(crate) fn secnr_start() -> u16 {
    e::secnr_word(&e::drv_new(crate::pinfind::variant()))
}

/// A newer command or a reset since the take?
fn gone(seq: u8) -> Result<bool, u8> {
    let hw = crd(t::SL_HW)?;
    Ok(t::cmd_seq(hw) != seq || hw & t::HW_RESET_SEEN != 0)
}

/// A refresh in wrapper mode once the last one is `E2_REF_MS` old (between
/// exchanges' steps only: INTRQ down, no block staged).
fn maybe_ref(r: &mut Res) -> Result<(), u8> {
    if ms(r).wrapping_sub(r.t_ref) >= e::E2_REF_MS {
        r.core[2] = crd(t::SL_HOSTRD)?;
        r.core[3] = crd(t::SL_DEVCTL)?;
        to_wrap()?;
        refresh(r, false)?;
        to_core()?;
    }
    Ok(())
}

/// STATUS 0xD0 (BSY | DRDY | DSC), no INTRQ, numbered: the core drops it
/// if a newer command came.
fn bsy(r: &mut Res, tok: u16) -> Result<(), u8> {
    cwr(r, t::SL_STATUS, t::status_word(t::ATA_BSY | t::ST_ATA_IDLE, false, tok), false)
}

/// The byte count `bb` into slots 6 (high byte) / 7 (low byte), SECNR and
/// LBA_LOW_PREV kept as read.
fn byte_count(r: &mut Res, bb: u16, rt: &mut u8) -> Result<(), u8> {
    let s6 = crd(t::SL_SECNR)?;
    wr_rb(r, t::SL_SECNR, (s6 & 0x00FF) | (bb & 0xFF) << 8, 0xFFFF, t::BRT_BC, rt)?;
    let s7 = crd(t::SL_LBAH)?;
    wr_rb(r, t::SL_LBAH, (s7 & 0xFF00) | bb >> 8, 0xFFFF, t::BRT_BC, rt)
}

pub(super) fn serve(r: &mut Res, k: usize) -> Result<bool, u8> {
    let v = crate::pinfind::variant();
    let (tok, cmd, feat, bc, pk) = {
        let p = &get().p[k];
        let mut pk = [0u8; 12];
        for i in 0..p.npk as usize {
            pk[2 * i] = p.pk[i] as u8;
            pk[2 * i + 1] = (p.pk[i] >> 8) as u8;
        }
        (p.tok, p.w[0] as u8, (p.w[0] >> 8) as u8, (p.w[2] >> 8) | (p.w[3] & 0xFF) << 8, pk)
    };
    let now = ms(r);
    #[cfg(not(feature = "ps-run6g"))]
    let a = e::plan(&mut s2().d, v, cmd, feat, bc, &pk, now);
    // E3: a DMA CD_READ comes back as a read with `e3::is_dma()` set.
    #[cfg(feature = "ps-run6g")]
    let a = e3::plan(&mut s2().d, v, cmd, feat, bc, &pk, now);
    // ps-run6h: a DMA read may be longer than E2's 16 sectors
    // (`run6h::act_ok_h` checked it in `e3::plan`).
    #[cfg(feature = "ps-run6h")]
    let tab_ok = e3::is_dma() || e::act_ok(&a);
    #[cfg(not(feature = "ps-run6h"))]
    let tab_ok = e::act_ok(&a);
    if !tab_ok {
        return fail(e::AB_E2_TAB);
    }
    #[cfg(feature = "ps-run6h")]
    e3::count(cmd, &pk, &a);
    let mut x = X0;
    x.a = e::act_code(&a);
    #[cfg(feature = "ps-run6g")]
    if e3::is_dma() {
        x.a = psload::run6g::ACT_DMA;
    }
    if let e::Act::Done { st, .. } = a {
        let sn = s2().d.sense;
        x.ck = (st as u32) << 24 | (sn[0] as u32) << 16 | (sn[1] as u32) << 8 | sn[2] as u32;
    }
    let res = match a {
        e::Act::Stop(w) => {
            x.why = w;
            Ok(true)
        }
        _ => xchg(r, k, tok, v, &a, &pk, &mut x),
    };
    get().p[k].rt = x.rt;
    let s = s2();
    if x.why != e::WHY_NONE {
        s.why = x.why;
        s.kstop = k as u8;
    }
    s.x[k] = x;
    #[cfg(not(feature = "ps-run6h"))]
    {
        s.nx = k as u8 + 1;
    }
    #[cfg(feature = "ps-run6h")]
    {
        s.nx = super::ntot().min(NPKT as u32) as u8;
    }
    res
}

/// The numbered ack (as E1's): false = a newer command replaced this one.
fn ack(r: &mut Res, k: usize, tok: u16, data: bool, rt: &mut u8) -> Result<bool, u8> {
    let seq = t::cmd_seq(tok);
    cwr(r, t::SL_HW, t::ack_word(tok), false)?;
    let mut hw = crd(t::SL_HW)?;
    if t::cmd_seq(hw) == seq && hw & t::HW_CMD_PEND != 0 {
        *rt |= t::BRT_ACK;
        cwr(r, t::SL_HW, t::ack_word(tok), false)?;
        hw = crd(t::SL_HW)?;
    }
    let b = get();
    b.p[k].hwa = hw;
    if t::cmd_seq(hw) != seq {
        b.p[k].ans = t::ANS_DROPPED;
        b.ndrop = b.ndrop.saturating_add(1);
        return Ok(false);
    }
    b.p[k].ans = if data { t::ANS_DATA } else { t::ANS_OK };
    Ok(true)
}

fn dropped(k: usize, x: &mut X) -> Result<bool, u8> {
    x.st |= e::XS_DROP;
    let b = get();
    if b.p[k].ans != t::ANS_DROPPED {
        b.p[k].ans = t::ANS_DROPPED;
        b.ndrop = b.ndrop.saturating_add(1);
    }
    Ok(false)
}

/// One exchange of a planned (not stopped) command. Ok(true): stopped in
/// the middle (stop stage 5), no completion.
fn xchg(r: &mut Res, k: usize, tok: u16, v: u32, a: &e::Act, pk: &[u8; 12], x: &mut X) -> Result<bool, u8> {
    let data = !matches!(a, e::Act::Done { .. });
    if !ack(r, k, tok, data, &mut x.rt)? {
        x.st |= e::XS_DROP;
        return Ok(false);
    }
    x.st |= e::XS_ACK;
    let seq = t::cmd_seq(tok);
    let mut sent = 0u32;
    let ok = match *a {
        e::Act::In { gen, off, n } => {
            let s = s2();
            #[cfg(not(feature = "ps-run6h"))]
            e::reply(&s.d, gen, pk, &mut s.buf);
            #[cfg(feature = "ps-run6h")]
            psload::run6h::reply_h(&s.d, crate::pinfind::b3::disc(), gen, pk, &mut s.buf);
            data_in(r, tok, v, Src::Buf(off, n), n as u32, x)?
        }
        e::Act::Read { fad, cnt } => {
            #[cfg(all(feature = "ps-run6g", not(feature = "ps-run6h")))]
            let o = if e3::is_dma() {
                e3::dma(r, k, tok, fad, cnt, x)?
            } else {
                data_in(r, tok, v, Src::Sec(fad), cnt as u32 * e::SECTOR_BYTES, x)?
            };
            #[cfg(not(feature = "ps-run6g"))]
            let o = data_in(r, tok, v, Src::Sec(fad), cnt as u32 * e::SECTOR_BYTES, x)?;
            #[cfg(not(feature = "ps-run6h"))]
            {
                sent = x.blk as u32;
            }
            // ps-run6h: the DMA read from the card (any length), or E2's PIO
            // read with the sectors from the card.
            #[cfg(feature = "ps-run6h")]
            let o = if e3::is_dma() {
                let o = e3::dma_h(r, k, tok, fad, x)?;
                sent = e3::dma_sent();
                o
            } else {
                let o = data_in(r, tok, v, Src::Sec(fad), cnt as u32 * e::SECTOR_BYTES, x)?;
                sent = x.blk as u32;
                o
            };
            o
        }
        e::Act::Out { off, n } => data_out(r, tok, off, n, x)?,
        _ => true,
    };
    if !ok {
        return dropped(k, x);
    }
    if data {
        x.st |= e::XS_DATA;
    }
    e::after(&mut s2().d, a, pk, sent);
    if x.st & e::XS_STOP != 0 {
        return Ok(true);
    }
    // SECNR: the status the table set, read back.
    let want = e::secnr_lo(&s2().d) as u16;
    let s6 = crd(t::SL_SECNR)?;
    if s6 & 0xFF != want {
        cwr(r, t::SL_SECNR, (s6 & 0xFF00) | want, false)?;
        if crd(t::SL_SECNR)? & 0xFF != want {
            return fail(e::AB_E2_SECNR);
        }
    }
    x.sec = crd(t::SL_SECNR)?;
    // ps-run6h: ATA DEVICE RESET's own end (signature, no INTRQ).
    #[cfg(feature = "ps-run6h")]
    if e3::is_devrst() {
        e3::dev_reset(r, tok, x)?;
        return Ok(false);
    }
    // The completion.
    let (err, st, ata) = match *a {
        e::Act::Done { err, st, ata } => (err, st, ata),
        _ => (0, t::ST_ATA_IDLE, false),
    };
    maybe_ref(r)?;
    if gone(seq)? {
        return dropped(k, x);
    }
    if !ata {
        wr_rb(r, t::SL_IRR, t::IRR_CHECK, 0x00FF, t::BRT_IRR, &mut x.rt)?;
    }
    wr_rb(r, t::SL_ERROR, err as u16, 0x00FF, t::BRT_ERR, &mut x.rt)?;
    let st0 = crd(t::SL_HOSTRD)? & 0xFF;
    let c0 = s11::now(r.tb);
    let (s1, newer) = post(r, tok, st, st0, &mut x.rt)?;
    #[cfg(feature = "ps-run6g")]
    e3::posted(r);
    get().p[k].s1a = s1;
    if newer {
        return dropped(k, x);
    }
    x.st |= e::XS_DONE;
    x.irq = irq_wait(r, c0)?;
    x.st |= e::XS_IRQ;
    let p = &mut get().p[k];
    p.irq_us = x.irq;
    p.c24 = crd(t::SL_HOSTRD)?;
    Ok(false)
}

/// Where a data-in's words come from: the reply buffer (`off`, `n` bytes)
/// or the sectors from `fad`.
enum Src {
    Buf(u16, u16),
    Sec(u32),
}
fn word(src: &Src, i: u32) -> u16 {
    match *src {
        Src::Buf(off, n) => e::in_word(&s2().buf, off, n, i as u16),
        #[cfg(not(feature = "ps-run6h"))]
        Src::Sec(fad) => e::sector_word(fad + i / 1024, i % 1024),
        // ps-run6h: the block's sector, read into the window first.
        #[cfg(feature = "ps-run6h")]
        Src::Sec(_) => crate::pinfind::b3::words()[(i % 1024) as usize],
    }
}

/// The data-in of `n` bytes in blocks of at most one sector. Ok(false): a
/// newer command or a reset ended it. Stop stage 5 sets `XS_STOP` after the
/// first block of a read.
fn data_in(r: &mut Res, tok: u16, v: u32, src: Src, n: u32, x: &mut X) -> Result<bool, u8> {
    let seq = t::cmd_seq(tok);
    let nw = e::in_words(n);
    let mut w0 = 0u32;
    let mut crc = e::CRC_INIT;
    cwr(r, t::SL_XFER, t::XFER_PIO_RD, false)?;
    let ok = 'blk: loop {
        if w0 >= nw {
            break true;
        }
        maybe_ref(r)?;
        if gone(seq)? {
            break false;
        }
        let bw = (nw - w0).min(1024);
        // ps-run6h: the block's sector from the card (a failed read ends
        // the exchange without a completion).
        #[cfg(feature = "ps-run6h")]
        if let Src::Sec(fad) = src {
            crate::pinfind::b3::win_reset();
            if !crate::pinfind::b3::win_load(fad + w0 / 1024, 1, &mut || maybe_ref(r))? {
                crate::pinfind::b3::count_add(psload::run6h::C_NSDERR, 1);
                break false;
            }
        }
        bsy(r, tok)?;
        #[cfg(not(feature = "ps-run6h"))]
        if crd(t::SL_RLVL)? != 0 {
            return fail(t::AB_E1);
        }
        // ps-run6h: as a DMA read's RES_FIFO: no completion, the host asks
        // again (a command write clears the FIFO).
        #[cfg(feature = "ps-run6h")]
        if crd(t::SL_RLVL)? != 0 {
            break false;
        }
        // Each push counted (slot 10); one that did not land is made once
        // more, one that landed twice stops (as E1).
        let c0 = s11::now(r.tb);
        for i in 0..bw {
            let w = word(&src, w0 + i);
            cwr(r, t::SL_FIFO, w, false)?;
            let mut lv = crd(t::SL_RLVL)? as u32;
            if lv == i {
                x.rt |= t::BRT_FIFO;
                cwr(r, t::SL_FIFO, w, false)?;
                lv = crd(t::SL_RLVL)? as u32;
            }
            if lv != i + 1 || (i & 63 == 63 && us_since(r, c0) > e::E2_PUSH_MS * 1_000) {
                return fail(e::AB_E2_PUSH);
            }
            crc = e::crc_word(crc, w);
            if w0 + i < 5 {
                x.hd[(w0 + i) as usize] = w;
            }
        }
        x.push_us = x.push_us.max(us_since(r, c0));
        byte_count(r, (bw * 2) as u16, &mut x.rt)?;
        if w0 == 0 {
            wr_rb(r, t::SL_IRR, t::IRR_DATA_IN, 0x00FF, t::BRT_IRR, &mut x.rt)?;
            wr_rb(r, t::SL_ERROR, 0, 0x00FF, t::BRT_ERR, &mut x.rt)?;
        }
        let st0 = crd(t::SL_HOSTRD)? & 0xFF;
        let c1 = s11::now(r.tb);
        if post(r, tok, t::ST_DATA_IN, st0, &mut x.rt)?.1 {
            break false;
        }
        x.irq = irq_wait(r, c1)?;
        let c2 = s11::now(r.tb);
        while crd(t::SL_RLVL)? != 0 {
            if gone(seq)? {
                break 'blk false;
            }
            if us_since(r, c2) > e::E2_DRAIN_MS * 1_000 {
                return fail(e::AB_E2_DRAIN);
            }
            check()?;
        }
        x.drain_us = x.drain_us.max(us_since(r, c2));
        w0 += bw;
        x.blk += 1;
        x.n = w0 * 2;
        if matches!(src, Src::Sec(_)) && e::stop_after_block(v, x.blk as u32) && w0 < nw {
            x.st |= e::XS_STOP;
            x.why = e::WHY_STAGE;
            break true;
        }
    };
    // BSY before the flow control goes (its BSY lasts only while armed).
    // Not after a newer command / a reset: STATUS is theirs then (`ide.rs`
    // `aborted` -> `disarm` only).
    if ok {
        bsy(r, tok)?;
    }
    cwr(r, t::SL_XFER, t::XFER_OFF, false)?;
    x.crc = !crc;
    x.rds = crd(t::SL_HOSTDATA)?;
    Ok(ok)
}

/// SET_MODE's data-out of `n` bytes at `off`. Ok(false): replaced.
fn data_out(r: &mut Res, tok: u16, off: u8, n: u8, x: &mut X) -> Result<bool, u8> {
    let seq = t::cmd_seq(tok);
    let nw = (n as u16 + 1) / 2;
    wr_rb(r, t::SL_IRR, 0, 0x00FF, t::BRT_IRR, &mut x.rt)?;
    byte_count(r, nw * 2, &mut x.rt)?;
    wr_rb(r, t::SL_ERROR, 0, 0x00FF, t::BRT_ERR, &mut x.rt)?;
    let st0 = crd(t::SL_HOSTRD)? & 0xFF;
    let c0 = s11::now(r.tb);
    if post(r, tok, t::ST_DATA_IN, st0, &mut x.rt)?.1 {
        return Ok(false);
    }
    x.irq = irq_wait(r, c0)?;
    let c1 = s11::now(r.tb);
    loop {
        let (lo, hi) = lvl2()?;
        if hi > nw {
            return fail(e::AB_E2_OUT);
        }
        if lo == nw {
            break;
        }
        if gone(seq)? {
            return Ok(false);
        }
        if us_since(r, c1) > e::E2_OUT_MS * 1_000 {
            return fail(e::AB_E2_OUT);
        }
        check()?;
    }
    let mut b = [0u8; e::MODE_SET];
    for i in 0..nw {
        let (lo, hi) = lvl2()?;
        if !t::pop_ok(lo, hi, nw - i) {
            return fail(e::AB_E2_OUT);
        }
        let w = cpop()?.0;
        x.hd[i as usize] = w;
        b[2 * i as usize] = w as u8;
        b[2 * i as usize + 1] = (w >> 8) as u8;
    }
    bsy(r, tok)?;
    e::apply_out(&mut s2().d, off, &b[..n as usize]);
    x.n = nw as u32 * 2;
    x.blk = 1;
    x.drain_us = us_since(r, c1);
    Ok(true)
}

/// `PF e2 x` (one per command taken), `PF e2 sum`.
pub(super) fn log() {
    let s = s2();
    #[cfg(feature = "ps-run6h")]
    let tot = super::ntot() as usize;
    #[cfg(not(feature = "ps-run6h"))]
    let tot = s.nx as usize;
    for i in 0..s.nx as usize {
        let kk = tot - s.nx as usize + i;
        let k = kk % NPKT;
        let x = &s.x[k];
        #[cfg(feature = "ps-run6h")]
        info!(
            "PF e2 x k={=u32} a={=u8} why={=u8} st=0x{=u8:02x} rt=0x{=u8:02x} blk={=u8} n={=u32} ck=0x{=u32:08x} crc=0x{=u32:08x} hd={=[?]} irq={=u16} sec=0x{=u16:04x} push_us={=u32} drain_us={=u32} rds={=u16}",
            kk as u32,
            x.a,
            x.why,
            x.st,
            x.rt,
            x.blk,
            x.n,
            x.ck,
            x.crc,
            &x.hd[..],
            x.irq,
            x.sec,
            x.push_us,
            x.drain_us,
            x.rds
        );
        #[cfg(not(feature = "ps-run6h"))]
        info!(
            "PF e2 x k={=u8} a={=u8} why={=u8} st=0x{=u8:02x} rt=0x{=u8:02x} blk={=u8} n={=u32} ck=0x{=u32:08x} crc=0x{=u32:08x} hd={=[?]} irq={=u16} sec=0x{=u16:04x} push_us={=u32} drain_us={=u32} rds={=u16}",
            k as u8,
            x.a,
            x.why,
            x.st,
            x.rt,
            x.blk,
            x.n,
            x.ck,
            x.crc,
            &x.hd[..],
            x.irq,
            x.sec,
            x.push_us,
            x.drain_us,
            x.rds
        );
        cortex_m::asm::delay(C_LOG_GAP);
    }
    let d = &s.d;
    info!(
        "PF e2 sum var=0x{=u32:08x} d={=u8} n={=u8} why={=u8} k={=u8} nsec={=u16} secnr=0x{=u16:04x} head={=u32} seen=0x{=u8:02x} ntur={=u8}",
        crate::pinfind::variant(),
        e::disc(d).d,
        s.nx,
        s.why,
        s.kstop,
        d.nsec,
        e::secnr_word(d),
        d.head,
        d.seen,
        d.ntur
    );
    #[cfg(feature = "ps-run6g")]
    e3::log();
}

#[cfg(feature = "ps-run6g")]
#[path = "pinfind_run6g.rs"]
mod e3;
