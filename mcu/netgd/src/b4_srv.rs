//! `b4` (boot stage B4): bringing g1gate_p up and serving the GDI to the
//! Dreamcast. The exchange is the B3 harness's, step for step (HW-proven
//! 2026-11-29 runs 51 / 57: initial checks, TOC, IP.BIN, 1ST_READ by G1
//! DMA, KOS's re-init): `pinfind_run6b.rs` (take, ack, post, INTRQ wait),
//! `pinfind_run6e.rs` (E2's exchange, PIO data-in / data-out),
//! `pinfind_run6g.rs` + `pinfind_run6h_dma.rs` (the DMA data phase from the
//! card through SMC + DMAC pushes, DEVICE RESET), `pinfind_run6.rs` (SRST,
//! the SECNR check). Every answer comes from the same pure planner,
//! `psload::run6h::plan_h` with B3's default variant (`psload::b4::plan_var`).
//!
//! What changed for a firmware that runs until power-off:
//!
//! - every core / wrapper access goes through the SMC (`b4_bus.rs`), no
//!   bit-banging, no E-pre write tests (they needed the BIOS polling);
//! - g1gate_p: the groups are enabled once (1, 4, 5 at the start; 2 at the
//!   first DMA data phase) and stay; no 500 ms refresh. A health check in
//!   wrapper mode at most every `HEALTH_MS`, between commands only;
//! - no run limit, no quiet end, no command limit, any number of DC_RSTn
//!   falls (g1gate_p gives the groups back itself; the core's reset shows
//!   as RESET_SEEN and is served as SRST);
//! - host-side timeouts (a PIO drain, a SET_MODE data-out, a DMA start or
//!   stall) end the exchange without a completion (the BIOS resets the
//!   drive and asks again, F0 §9.3) instead of stopping; a dev1 command,
//!   a SECNR lost without RESET_SEEN, DMACK falls outside a data phase
//!   are counted (SECNR rewritten);
//! - what still stops (R14 released first, then the bus and the FPGA,
//!   GPBR4 = MARK_FAULT): g1gate_p's fault / R14 / H16 / core_run health,
//!   the groups gone, a guard miss, a write that does not read back, DMACKn
//!   low or DMARQ high outside a data phase, a FIFO level that rises, a
//!   packet / data path that does not count, the heartbeat.
//!
//! Logged live (the run has no end to log at): `PF b4 up`, one `PF b4 x`
//! per command, one `PF b4 r` per DMA read (B3's `PF b3 r` record), `PF b4
//! rstn`, `PF b4 sum` every `SUM_MS`, `PF b4 stop` (psmodel `--b4`).

use super::au;
use super::bus::{self, cmd, cpop, crd, crd_live, cwr, level, to_core, to_wrap, wlive};
use super::card;
use super::prev;
use super::{beat, cyc, dwt, ms, tripped};
use defmt::{error, info};
use psload::b4 as t;
use psload::b7 as b7r;
use psload::b7ini;
use psload::b7rob as rob;
use psload::b7sw as w7;
use psload::cdda as c;
use psload::cdrd as v;
use psload::run4 as r4;
use psload::run6 as r6;
use psload::run6e as e;
use psload::run6g as g;
use psload::run6h as h;

type R<T> = Result<T, u8>;

/// R212: the BBA update in place (`psload::b8ogf`).
#[cfg(feature = "resident")]
#[path = "b4_ogf.rs"]
mod ogf;
/// R215: the SD write session (`psload::sdw`); off in `NETGD_B4_SDW=0` builds.
#[cfg(feature = "resident")]
#[path = "b4_sdw.rs"]
mod sdw;
/// Device 1 is answered (an armed SD write session).
#[inline(always)]
fn sdw_armed() -> bool {
    #[cfg(feature = "resident")]
    if super::SDW {
        return sdw::armed();
    }
    false
}

/// One command taken: (time, token, CMD/IRR/SECNR/LBAH/DEVICE, packet).
#[derive(Clone, Copy)]
struct Pkt {
    t: u32,
    /// The take's DWT cycle (the trace's time since the previous entry).
    c: u32,
    tok: u16,
    w: [u16; r6::NPKW_B],
    pk: [u16; 6],
}
const PKT0: Pkt = Pkt { t: 0, c: 0, tok: 0, w: [0; r6::NPKW_B], pk: [0; 6] };

/// The `PF b4 x` record of one exchange.
#[derive(Clone, Copy)]
struct X {
    a: u8,
    st: u8,
    rt: u8,
    n: u32,
    ck: u32,
    crc: u32,
    irq: u16,
    sec: u16,
    /// B5v2: where an exchange without completion ended (`t::ND_*`).
    nd: u8,
    /// b7v2: a CD_READ's SD read time (us; DMA: the `PF b4 r` record's).
    sd: u32,
}
const X0: X = X { a: 0, st: 0, rt: 0, n: 0, ck: 0, crc: 0, irq: 0, sec: 0, nd: t::ND_UNKNOWN, sd: 0 };
/// `PF b4 x a=` for a DMA read / DEVICE RESET (E2's codes are below 8).
const ACT_DMA: u8 = g::ACT_DMA;
const ACT_DEVRST: u8 = 9;

struct Srv {
    d: e::Drv,
    var: u32,
    buf: [u8; e::REPLY_MAX],
    ntot: u32,
    /// DMA reads served / drained (plan_h's `ndone`).
    nserved: u32,
    ndone: u32,
    /// Group 2 (DMARQ) is on (from the first DMA data phase on).
    dmarq: bool,
    /// In a DMA data phase (slot 19 DMA mode on, or about to be).
    dphase: bool,
    /// DMACK falls (wrapper 0x15) allowed outside a data phase.
    dmack_ok: u16,
    /// DC_RSTn falls (wrapper 0x16) seen, and when the last was (ms).
    rst_n: u16,
    t_rst: u32,
    /// Collision mismatches (wrapper 0x0F) seen.
    mis: u16,
    t_health: u32,
    t_sum: u32,
    dev1_seq: u8,
    c: [u32; t::NC],
    /// B5: the boot configuration (the variant is rebuilt for each disc).
    cfg: t::Cfg,
    /// B5: `0x52` switches done / refused.
    ngd: u16,
    ngd_bad: u16,
    /// b7v1: the last read (DMA, b7v2 PIO too) ended without its completion
    /// on the host's side (the BIOS aborts a read with an ATA NOP); a packet
    /// clears it. b7v2: only for the `PF b4 nop` line (auto ABRTs every NOP,
    /// `t::nop_abrt_for`).
    host_end: bool,
    /// b7v3: the button's disc-change window and its UA (`psload::b7sw`).
    sw: w7::Sw,
    /// b7v3: a short press waiting for the gap between commands (its ms).
    btn_pend: Option<u32>,
    /// b7v3: commands still to log after a button switch, and its start.
    sw_log: u8,
    sw_t0: u32,
    /// b7v3: SECNR to rewrite at the next `sw_step` (a window ended where
    /// the core could not be written: `health`, in wrapper mode).
    sw_dirty: bool,
    /// b7v4: the folder a Dreamcast reset switches to (GDEMU.INI
    /// `reset_goto`, `b7ini::reset_target`), and a fall waiting for the gap.
    goto: Option<u16>,
    rst_pend: Option<u32>,
}
/// R242: a host `52 82` switch's ms | 1 (0: none) until the next DC_RSTn
/// fall (`b7ini::rst_skip`: the handoff's reset keeps the new disc). A
/// static, not in `Srv`: smaller code.
static T_GD: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static mut SRV: Srv = Srv {
    d: e::Drv { di: 0, drv: 0, head: 0, sense: [0; 3], mode: [0; e::MODE_SET], ntur: 0, t_tur0: 0, seen: 0, nsec: 0 },
    var: 0,
    buf: [0; e::REPLY_MAX],
    ntot: 0,
    nserved: 0,
    ndone: 0,
    dmarq: false,
    dphase: false,
    dmack_ok: 0,
    rst_n: 0,
    t_rst: u32::MAX,
    mis: 0,
    t_health: 0,
    t_sum: 0,
    dev1_seq: 0xFF,
    c: [0; t::NC],
    cfg: t::cfg(0, 1),
    ngd: 0,
    ngd_bad: 0,
    host_end: false,
    sw: w7::Sw::new(w7::OPEN_MS, w7::DETECT_MS),
    btn_pend: None,
    sw_log: 0,
    sw_t0: 0,
    sw_dirty: false,
    goto: None,
    rst_pend: None,
};
/// b7v4: the window's lengths and the reset's folder (`b4.rs` `ini_boot`,
/// before `up`).
pub fn ini_set(open_ms: u32, detect_ms: u32, goto: Option<u16>) {
    let sv = s();
    sv.sw.open_ms = open_ms;
    sv.sw.detect_ms = detect_ms;
    sv.goto = goto;
}
fn s() -> &'static mut Srv {
    unsafe { &mut *core::ptr::addr_of_mut!(SRV) }
}
fn count(i: usize, n: u32) {
    let c = &mut s().c[i];
    *c = c.saturating_add(n);
}

/// The heartbeat, then: tripped? B6: while CD-DA plays, the pump (at most
/// once a ms; every wait of the service calls this).
#[inline(always)]
fn check() -> R<()> {
    beat();
    if tripped() {
        return Err(t::AB_TRIP);
    }
    // R215 review #2: no CD-DA card reads while the SD write session is
    // armed (a CMD25 may be open)
    if au::active() && !sdw_armed() {
        au_pump()?;
    }
    Ok(())
}

/// B6: one pump round (not in a DMA data phase: no play then anyway); the
/// end of a play or a card error sets the drive to PAUSE and SECNR at once
/// (games poll it). A play keeps the auto-quiesce away like a read.
#[inline(never)]
fn au_pump() -> R<()> {
    let sv = s();
    if sv.dphase {
        return Ok(());
    }
    match au::pump()? {
        au::Out::None => {}
        au::Out::Finished => {
            c::finish(au::play_mut(), &mut sv.d);
            secnr_now()?;
        }
        au::Out::Failed => {
            c::fail(au::play_mut(), &mut sv.d);
            count(t::C_NSDERR, 1);
            secnr_now()?;
        }
    }
    LAST_RD.store(ms(), core::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// B6: what a command did to the stream (before its exchange: the host
/// waits on BSY; a play's first samples go out while the completion is
/// posted).
/// R215: ARM ends a play (its pump would read the card between the
/// session's commands).
#[cfg(feature = "resident")]
fn au_stop_for_sdw() -> R<()> {
    if c::stop(au::play_mut(), &mut s().d) {
        au_event(c::Ev::Stop)?;
    }
    Ok(())
}
fn au_event(ev: c::Ev) -> R<()> {
    match ev {
        c::Ev::None => return Ok(()),
        c::Ev::Start | c::Ev::Resume => {
            audio_on()?;
            au::restart()?;
            if ev == c::Ev::Start {
                au::fmt_start()?;
            }
        }
        c::Ev::Pause | c::Ev::Stop => au::halt()?,
    }
    let pl = *au::play();
    diag!(
        "PF b4 au ev={=u8} au={=u8} start={=u32} end={=u32} rep={=u8} fad={=u32} t={=u32}",
        ev as u8,
        pl.au as u8,
        pl.start,
        pl.end,
        pl.rep,
        pl.fad(),
        ms()
    );
    Ok(())
}

/// SECNR's low byte to the drive's state now (the byte count byte kept).
fn secnr_now() -> R<()> {
    let s6 = crd(r6::SL_SECNR)?;
    wr_check(r6::SL_SECNR, (s6 & 0xFF00) | secnr_lo() as u16, 0x00FF)
}

/// b7v3: SECNR's low byte: the button window's (open `0x06`, detecting
/// `0x00`, as of its last tick: `sw_step` / `sw_gate` move it) while one
/// runs, else the drive's (`e::secnr_lo`).
fn secnr_lo() -> u8 {
    let sv = s();
    sv.sw.secnr_held().unwrap_or_else(|| e::secnr_lo(&sv.d))
}

/// b6v2: the audio balls' pad readback (wrapper mode, group 6 on):
/// `PAD_READS` reads of 0x19, the reads with each pad high (`PF b4 au pad`).
/// CDCLK / SCK / LRCK must move; nothing is judged here (a log only).
fn pads() -> R<()> {
    let mut hi = [0u8; 5];
    for _ in 0..c::PAD_READS {
        c::pad_tally(&mut hi, wlive(r4::W_LV1, 0)?);
        cortex_m::asm::delay(cyc(c::PAD_GAP_US));
    }
    au::set_pads(hi);
    prev::with(|w| t::prev_pads(w, hi, c::PAD_READS));
    Ok(())
}

/// B6: group 6 (the audio balls) on, once, checked (it stays until a stop
/// releases R14), and the CD-DA block quiet (output off, FIFO empty).
/// Since b6v2 the bring-up has done it (`up`); this is the guard.
fn audio_on() -> R<()> {
    if au::grp() {
        return Ok(());
    }
    to_wrap()?;
    cmd(c::C_AUDIO_ON)?;
    let lv2 = wlive(r4::W_LV2, t::LV2_GRP)?;
    if !t::grp_ok_pa(lv2, s().dmarq, true) {
        info!("PF b4 hl audio lv2=0x{=u16:04x}", lv2);
        return Err(t::AB_MASTER);
    }
    au::set_grp();
    to_core()?;
    cwr(c::SL_CTRL, c::CTRL_CLEAR_UF | c::CTRL_FLUSH)?;
    diag!("PF b4 au grp lv2=0x{=u16:04x} t={=u32}", lv2, ms());
    Ok(())
}
#[inline(never)]
fn us_since(c0: u32) -> u32 {
    dwt::now().wrapping_sub(c0) / (bootcore::part::MCK_HZ / 1_000_000)
}
fn wait_ms(n: u32) -> R<()> {
    let t0 = ms();
    while ms().wrapping_sub(t0) < n {
        check()?;
    }
    Ok(())
}

/// The drive's SECNR word (status, format, the ATAPI signature's 0x14).
fn secnr() -> u16 {
    (e::secnr_word(&s().d) & 0xFF00) | secnr_lo() as u16
}

// ---- bring-up -----------------------------------------------------------------------------------

/// g1gate_p and the core up, then the groups (fpga/v55p-ep2c5 README §2.2,
/// in the harness's order: E-pre's core start, SECNR, then R14 and the
/// groups). Err before any group is on: an escape (`ESC_UP`, with the stop
/// code in the log); after: a stop.
pub fn up(cfg: &t::Cfg) -> Result<(), (bool, u8)> {
    let sv = s();
    sv.cfg = *cfg;
    sv.var = t::plan_var_disc(cfg, super::DEFAULT_NOP);
    sv.d = e::drv_new(h::eff_variant_hd(sv.var, card::disc()));
    let pre = |ab: u8| (false, ab);
    let t0 = ms();
    to_wrap().map_err(pre)?;
    if !bus::pck0_on() {
        return Err((false, t::AB_H16));
    }
    // H16 alive, no fault, R14 not yet seen, core_run off.
    let st0 = loop {
        let st = wlive(r4::W_ST, r4::ST_ALIVE | r4::ST_FAULT | r4::ST_MASTER | r4::ST_CORE_RUN).map_err(pre)?;
        if st & r4::ST_ALIVE != 0 {
            break st;
        }
        if ms().wrapping_sub(t0) > 200 {
            return Err((false, t::AB_H16));
        }
        check().map_err(pre)?;
    };
    if st0 & (r4::ST_FAULT | r4::ST_MASTER | r4::ST_CORE_RUN) != 0 {
        info!("PF b4 up st0=0x{=u16:04x}", st0);
        return Err((false, t::AB_FAULT));
    }
    super::prog(t::PG_WRAP);
    cmd(r4::C_CLEAR).map_err(pre)?;
    cmd(r6::C_CORE_ON).map_err(pre)?;
    let st1 = wlive(r4::W_ST, r4::ST_CORE_RUN | r4::ST_ALIVE).map_err(pre)?;
    if st1 & r4::ST_CORE_RUN == 0 {
        return Err((false, t::AB_CORE_RUN));
    }
    // The core out of reset (core_run and MCU_RSTn high).
    if !bus::core_release() {
        return Err((false, t::AB_TRIP));
    }
    wait_ms(r6::CORE_RST_WAIT_MS + 1).map_err(pre)?;
    if !r6::dmackn_high(wlive(r4::W_LV1, 0x8000).map_err(pre)?) {
        return Err((false, t::AB_DMACK));
    }
    to_core().map_err(pre)?;
    let hw = crd(r6::SL_HW).map_err(pre)?;
    let hw1 = crd(r6::DEV1).map_err(pre)?;
    let id1 = crd(r6::DEV1_ID).map_err(pre)?;
    if let Some(w) = t::up_id_check(hw, hw1, id1) {
        info!("PF b4 up hw=0x{=u16:04x} hw1=0x{=u16:04x} id1=0x{=u16:04x}", hw, hw1, id1);
        // b6v7: the cause into the record (MS_UP_ID), as every other ab 5.
        return Err((false, bus::mode_err_word(w)));
    }
    // The core's post-reset BSY (0x80 -> 0x50; longer while DC_RSTn holds it).
    let t_rel = ms();
    loop {
        let s1 = crd(r6::SL_STATUS).map_err(pre)?;
        if s1 == r6::ST_CORE_READY {
            break;
        }
        if ms().wrapping_sub(t_rel) > t::READY_WAIT_MS + t::SRST_WAIT_MS {
            info!("PF b4 up s1=0x{=u16:04x}", s1);
            return Err((false, bus::mode_err_word(t::up_ready_modeerr(s1))));
        }
        check().map_err(pre)?;
    }
    let rdy = ms().wrapping_sub(t_rel);
    // SECNR (the GD drive, ready), ERROR 0, RESET_SEEN cleared.
    wr_check(r6::SL_SECNR, secnr(), 0xFFFF).map_err(pre)?;
    wr_check(r6::SL_ERROR, 0, 0x00FF).map_err(pre)?;
    super::prog(t::PG_CORE);
    // R14 low: g1gate_p's master. Nothing drives yet (no group).
    to_wrap().map_err(pre)?;
    if !bus::master_low() {
        return Err((false, t::AB_TRIP));
    }
    cortex_m::asm::delay(cyc(r6::MASTER_SETTLE_US));
    let st2 = wlive(r4::W_ST, 0x0FF0).map_err(pre)?;
    if let Some(ab) = health_ck(st2) {
        info!("PF b4 up st2=0x{=u16:04x}", st2);
        return Err((false, ab));
    }
    super::prog(t::PG_R14);
    // Fresh counters (DC_RSTn falls, DMACK falls, the sticky bits).
    cmd(r4::C_CLEAR).map_err(pre)?;
    // From here G1 is driven: any error is a stop.
    for &c in r6::GRP_CMDS_C.iter() {
        cmd(c).map_err(|ab| (true, ab))?;
    }
    // b6v3: b6v1's bring-up ends here (HW-proven): checked on its own,
    // then (diagnostic builds) the early flash record, before the audio
    // group -- HW b6v2 neither served nor left a record.
    let lv2b = wlive(r4::W_LV2, t::LV2_GRP).map_err(|ab| (true, ab))?;
    let stb = wlive(r4::W_ST, 0x0FF0).map_err(|ab| (true, ab))?;
    if !t::grp_ok_p(lv2b, false) {
        info!("PF b4 hl lv2=0x{=u16:04x} st=0x{=u16:04x}", lv2b, stb);
        return Err((true, t::AB_MASTER));
    }
    if let Some(ab) = health_ck(stb) {
        info!("PF b4 hl lv2=0x{=u16:04x} st=0x{=u16:04x}", lv2b, stb);
        return Err((true, ab));
    }
    super::prog(t::PG_GRP);
    super::early_rec();
    beat();
    super::prog(t::PG_EARLY_REC);
    // b6v2: the audio group with them. CDCLK is the AICA's master clock
    // (`psload::cdda::C_AUDIO_ON`): it has to run before the BIOS (or a
    // game) sets the AICA up, not from the first CD_PLAY.
    // (`NETGD_B6_AUDIO=late`: b6v1's way, at the first CD_PLAY.)
    if super::AUDIO_EARLY {
        cmd(c::C_AUDIO_ON).map_err(|ab| (true, ab))?;
        au::set_grp();
        super::prog(t::PG_AUDIO_CMD);
    }
    let lv2 = wlive(r4::W_LV2, t::LV2_GRP).map_err(|ab| (true, ab))?;
    let act = wlive(r4::W_ACT0, 0x00FE).map_err(|ab| (true, ab))?;
    let st3 = wlive(r4::W_ST, 0x0FF0).map_err(|ab| (true, ab))?;
    sv.dmack_ok = wlive(r4::W_DMACK, 0).map_err(|ab| (true, ab))?;
    sv.rst_n = wlive(r4::W_RST, 0).map_err(|ab| (true, ab))?;
    sv.mis = wlive(r4::W_MIS, 0).map_err(|ab| (true, ab))?;
    info!(
        "PF b4 up ms={=u32} rdy={=u32} st=0x{=u16:04x} lv2=0x{=u16:04x} act=0x{=u16:04x} secnr=0x{=u16:04x} d15={=u16} rst={=u16} mis={=u16}",
        ms().wrapping_sub(t0),
        rdy,
        st3,
        lv2,
        act,
        secnr(),
        sv.dmack_ok,
        sv.rst_n,
        sv.mis
    );
    if !t::grp_ok_pa(lv2, false, super::AUDIO_EARLY) {
        return Err((true, t::AB_MASTER));
    }
    if let Some(ab) = health_ck(st3) {
        return Err((true, ab));
    }
    if super::AUDIO_EARLY {
        super::prog(t::PG_AUDIO_OK);
        pads().map_err(|ab| (true, ab))?;
        au::log_pads();
        super::prog(t::PG_PADS);
    }
    // (The CD-DA block is quiet from the core's reset: output off, FIFO
    // empty, SDAT zeros; `au::restart` flushes it again at a play.)
    to_core().map_err(|ab| (true, ab))?;
    // b6v4: v55q's serial format register (slot 33) as a play will start.
    au::fmt_init().map_err(|ab| (true, ab))?;
    sv.t_health = ms();
    sv.t_sum = ms();
    Ok(())
}

/// A core write, read back (`mask`), written once more; still wrong: stop,
/// unless the core is in (or came out of) a host reset meanwhile (its
/// registers reload; `srst` writes them again).
fn wr_check(a: u8, v: u16, mask: u16) -> R<()> {
    for _ in 0..2 {
        cwr(a, v)?;
        if crd(a)? & mask == v & mask {
            return Ok(());
        }
    }
    if crd(r6::SL_HW)? & (r6::HW_RESET_SEEN | r6::HW_IN_RESET) != 0 {
        return Ok(());
    }
    Err(t::AB_WRITE)
}

// ---- the service loop ---------------------------------------------------------------------------

/// Serve until power-off. Returns only a stop code.
pub fn run() -> u8 {
    let r = match run_inner() {
        Ok(()) => t::AB_NONE,
        Err(ab) => ab,
    };
    // R215: a stop ends the session (R14 and the bus go off next; a CMD25
    // was closed when its command returned: MultiWrite's drop)
    #[cfg(feature = "resident")]
    if super::SDW {
        sdw::end(psload::sdw::End::Stop);
    }
    r
}

/// ms of the last CD_READ taken (or of the service start): auto-quiesce.
static LAST_RD: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// A1: the button pressed while serving, or (diagnostic builds) no CD_READ
/// for `AUTOQ_S` seconds: stop with `AB_QUIESCE` / `AB_AUTOQ` (the caller
/// releases R14 first, as every stop).
fn quiesce_check() -> R<()> {
    let now = ms();
    if !super::BTN_SWITCH {
        if super::btn_poll(now) {
            info!("PF b4 quiesce btn t={=u32}", now);
            return Err(t::AB_QUIESCE);
        }
    } else {
        // b7v3: a short press is the switch (done between commands, `run_inner`),
        // a press held `w7::LONG_MS` the old quiesce.
        match super::btn_ev(now) {
            w7::Ev::None => {}
            w7::Ev::Short(held) => {
                info!("PF b4 btn press ms={=u32} t={=u32} -> switch", held, now);
                s().btn_pend = Some(held);
            }
            w7::Ev::Long(held) => {
                info!("PF b4 btn press ms={=u32} t={=u32} long -> quiesce", held, now);
                info!("PF b4 quiesce btn t={=u32}", now);
                return Err(t::AB_QUIESCE);
            }
        }
    }
    if t::autoq_due(now, LAST_RD.load(core::sync::atomic::Ordering::Relaxed), super::AUTOQ_S) {
        info!("PF b4 quiesce auto s={=u32} t={=u32}", super::AUTOQ_S, now);
        return Err(t::AB_AUTOQ);
    }
    Ok(())
}

fn run_inner() -> R<()> {
    let mut seq_last = 0xFFu8;
    LAST_RD.store(ms(), core::sync::atomic::Ordering::Relaxed);
    super::prog(t::PG_SERVE);
    loop {
        cortex_m::asm::delay(cyc(t::SERVICE_US));
        check()?;
        let hw = crd(r6::SL_HW)?;
        let hw1 = crd(r6::DEV1)?;
        #[cfg(feature = "resident")]
        if super::SDW {
            // R215: armed, device 1 is an ATA disk over the card (between
            // the GD-ROM's commands, never inside one); not armed, as below.
            sdw::tick();
            if sdw::armed() && hw1 & r6::HW_RESET_SEEN != 0 {
                sdw::dev1_reset()?;
            }
            if hw1 & r6::HW_CMD_PEND != 0 && hw1 & r6::HW_IN_RESET == 0 {
                sdw::dev1(hw1)?;
            }
        }
        if !super::SDW && hw1 & r6::HW_CMD_PEND != 0 && r6::cmd_seq(hw1) != s().dev1_seq {
            // A command to device 1 (the BIOS never sends one): counted,
            // not answered (the host sees dev1 BSY and gives up on it).
            s().dev1_seq = r6::cmd_seq(hw1);
            count(t::C_NDEV1, 1);
        }
        if hw & r6::HW_RESET_SEEN != 0 {
            srst()?;
            count(t::C_NSRST, 1);
            trace_event(t::TE_SRST, ms(), dwt::now());
            // A reset clears the core's command state.
            seq_last = 0xFF;
            continue;
        }
        sw_step()?;
        secnr_check()?;
        // b7v4: a Dreamcast reset back to `reset_goto`, between commands
        // (a command that came meanwhile waits on BSY, as through a `52 82`
        // remount).
        if let Some(t_fall) = s().rst_pend.take() {
            rst_goto(t_fall)?;
            continue;
        }
        let seq = r6::cmd_seq(hw);
        let pend = hw & r6::HW_CMD_PEND != 0 && seq != seq_last;
        if !pend {
            // b7v3: the button's switch only in the gap between commands
            // (never in a data phase: every exchange has ended here).
            if let Some(held) = s().btn_pend.take() {
                // R215: no disc switch while the SD write session is armed
                if sdw_armed() {
                    info!("PF b4 btn switch blocked: sdw armed");
                    continue;
                }
                btn_switch(held)?;
                continue;
            }
        }
        if pend {
            seq_last = seq;
            let k = s().ntot;
            s().ntot += 1;
            if let Some(p) = take(hw)? {
                if k == 0 {
                    super::prog(t::PG_CMD1);
                }
                serve(k, &p)?;
                // b7v13: `NETGD_B7_STOP_AT` (test builds only): a class
                // "recover" stop after that many completed DMA reads.
                if super::STOP_AT != 0 && rob::inj_stop_due(s().ndone, super::STOP_AT, super::rec_n(), super::STOP_ALL) {
                    info!("PF b4 rec inject stop ab={=u8} done={=u32} rst_n={=u8}", t::AB_WRITE, s().ndone, super::rec_n());
                    return Err(t::AB_WRITE);
                }
            } else {
                trace_event(t::TE_PKTDROP, ms(), dwt::now());
            }
        }
        quiesce_check()?;
        let now = ms();
        if now.wrapping_sub(s().t_health) >= t::HEALTH_MS {
            health()?;
            super::prog(t::PG_HEALTH1);
        }
        if now.wrapping_sub(s().t_sum) >= t::SUM_MS {
            s().t_sum = now;
            log_sum();
        }
    }
}

/// RESET_SEEN (SRST or DC_RSTn): wait for IN_RESET to end, SECNR again
/// (the reset reloads LBA_LOW 0x81), RESET_SEEN cleared.
fn srst() -> R<()> {
    let c0 = ms();
    let mut long = false;
    let mut hw = crd(r6::SL_HW)?;
    while hw & r6::HW_IN_RESET != 0 {
        // The host (or DC_RSTn) may hold the reset: wait as long as it
        // does (B3 stopped after 3 s; never seen), checking the wrapper.
        if !long && ms().wrapping_sub(c0) > t::SRST_WAIT_MS {
            long = true;
            info!("PF b4 srst long t={=u32}", ms());
        }
        cortex_m::asm::delay(cyc(t::SERVICE_US));
        check()?;
        if ms().wrapping_sub(s().t_health) >= t::HEALTH_MS {
            health()?;
        }
        hw = crd(r6::SL_HW)?;
    }
    // B6: a reset ends a play (the core's reset emptied its FIFO too).
    if c::stop(au::play_mut(), &mut s().d) {
        au_event(c::Ev::Stop)?;
    }
    wr_check(r6::SL_SECNR, secnr(), 0xFFFF)?;
    let hw = crd(r6::SL_HW)?;
    cwr(r6::SL_HW, r6::clear_reset_seen_word(hw))?;
    if crd(r6::SL_HW)? & r6::HW_RESET_SEEN != 0 {
        return Err(t::AB_SRST);
    }
    // b7v4: with a `reset_goto` armed, look at the DC_RSTn counter now (a
    // Dreamcast reset shows here first as RESET_SEEN), so the switch comes
    // before the BIOS's first command rather than up to HEALTH_MS later.
    // R215: and an armed SD write session ends at once on a Dreamcast reset
    if s().goto.is_some() || sdw_armed() {
        health()?;
    }
    Ok(())
}

/// Slot 6's low byte must still be the drive's status: a core reset that
/// did not show RESET_SEEN reloads 0x81. Rewritten and counted (B3
/// stopped, ab 56; never seen on HW).
fn secnr_check() -> R<()> {
    let s6 = crd(r6::SL_SECNR)?;
    if s6 & 0xFF == secnr() & 0xFF {
        return Ok(());
    }
    if crd(r6::SL_HW)? & r6::HW_RESET_SEEN != 0 {
        return Ok(());
    }
    count(t::C_NSECNR, 1);
    if s().c[t::C_NSECNR] <= 8 {
        info!("PF b4 secnr lost s6=0x{=u16:04x} want=0x{=u16:04x}", s6, secnr());
    }
    wr_check(r6::SL_SECNR, (s6 & 0xFF00) | (secnr() & 0x00FF), 0x00FF)
}

/// `psload::b4::health_p`, with b6v7's cause for its ab 5 (`ST_WRAP` clear:
/// `MS_ST_WRAP` and the status word into `P_MODEERR`).
fn health_ck(st: u16) -> Option<u8> {
    match t::health_modeerr(st) {
        Some(w) => Some(bus::mode_err_word(w)),
        None => t::health_p(st),
    }
}

/// The wrapper's view (between commands; not in a data phase): g1gate_p's
/// health, the groups, DMACKn / DMARQ at rest, the DC_RSTn / DMACK falls.
fn health() -> R<()> {
    let sv = s();
    count(t::C_NHEALTH, 1);
    to_wrap()?;
    let st = wlive(r4::W_ST, r4::ST_FAULT | r4::ST_MASTER | r4::ST_ALIVE | r4::ST_CORE_RUN | r4::ST_MDROP)?;
    if let Some(ab) = health_ck(st) {
        info!("PF b4 hl st=0x{=u16:04x}", st);
        return Err(ab);
    }
    let now = ms();
    let rst = wlive(r4::W_RST, 0)?;
    if rst != sv.rst_n {
        count(t::C_NRSTN, rst.wrapping_sub(sv.rst_n) as u32);
        info!("PF b4 rstn n={=u16} t={=u32} st=0x{=u16:04x}", rst, now, st);
        // R215: a Dreamcast reset ends the SD write session (and forgets
        // every cached map)
        #[cfg(feature = "resident")]
        if super::SDW {
            sdw::on_dc_reset();
        }
        sv.rst_n = rst;
        sv.t_rst = now;
        // b7v3: no window survives a Dreamcast reset (`ide.rs`
        // `service_hard_reset`); a medium gets its UA now. SECNR follows in
        // the loop (`sw_step`).
        if sv.sw.cancel() {
            sw_closed(now, 1);
            sv.sw_dirty = true;
        }
        // b7v4: back to `reset_goto` in the loop's next pass (`rst_goto`);
        // R242: not the first fall just after a host `52 82` switch.
        let t_gd = T_GD.swap(0, core::sync::atomic::Ordering::Relaxed);
        if b7ini::rst_skip(sv.goto, if t_gd != 0 { Some(t_gd) } else { None }, now) {
            info!("PF b4 rst goto skip after gd");
        } else if sv.goto.is_some() {
            sv.rst_pend = Some(now);
        }
    }
    let lv2 = wlive(r4::W_LV2, t::LV2_GRP)?;
    if !t::grp_ok_pa(lv2, sv.dmarq, au::grp()) {
        info!("PF b4 hl lv2=0x{=u16:04x} st=0x{=u16:04x}", lv2, st);
        return Err(t::AB_MASTER);
    }
    let mis = wlive(r4::W_MIS, 0)?;
    if mis != sv.mis {
        info!("PF b4 mis n={=u16} t={=u32}", mis, now);
        sv.mis = mis;
    }
    if au::grp() {
        pads()?;
    }
    // DMACKn high and the DMARQ pad low at rest (not while DC_RSTn is low or
    // within 3 s of a fall: Holly's lines are not at rest then).
    let in_rst = st & r4::ST_RSTN == 0 || (sv.t_rst != u32::MAX && now.wrapping_sub(sv.t_rst) < h::RSTN_GRACE_MS);
    let d15 = wlive(r4::W_DMACK, 0)?;
    if !in_rst {
        let lv1 = wlive(r4::W_LV1, g::lv1_mask_g(false))?;
        if !r6::dmackn_high(lv1) || g::dmarq_bad_g(lv1, false) {
            info!("PF b4 hl lv1=0x{=u16:04x} st=0x{=u16:04x}", lv1, st);
            return Err(t::AB_DMACK);
        }
        if d15 != sv.dmack_ok {
            count(t::C_NDMACK, 1);
            info!("PF b4 dmack n={=u16} ok={=u16} t={=u32}", d15, sv.dmack_ok, now);
        }
    }
    sv.dmack_ok = d15;
    to_core()?;
    sv.t_health = ms();
    prev_sync();
    Ok(())
}

// ---- one command --------------------------------------------------------------------------------

/// Two reads of the write-FIFO level: (lower, higher).
fn lvl2() -> R<(u16, u16)> {
    let (a, b) = (crd(r6::SL_WLVL)?, crd(r6::SL_WLVL)?);
    Ok(if a < b { (a, b) } else { (b, a) })
}
/// b6v6: `lvl2` while the host may still be writing: None (read again) if
/// a level did not hold for two reads.
fn lvl2_live() -> R<Option<(u16, u16)>> {
    let (Some(a), Some(b)) = (crd_live(r6::SL_WLVL)?, crd_live(r6::SL_WLVL)?) else {
        return Ok(None);
    };
    Ok(Some(if a < b { (a, b) } else { (b, a) }))
}

/// The command's registers with the number read on both sides
/// (`take_command`'s way); if PACKET, its 6 words from the FIFO. None: a
/// newer command or a reset came on the way, or the 6 words did not
/// (counted; B3 stopped there, ab 47, never seen on HW).
fn take(hw: u16) -> R<Option<Pkt>> {
    let mut p = PKT0;
    p.t = ms();
    p.c = dwt::now();
    let mut tok = hw & r6::HW_TOKEN;
    let mut tries = 0u8;
    loop {
        for (i, &a) in [r6::SL_CMD, r6::SL_IRR, r6::SL_SECNR, r6::SL_LBAH, r6::SL_DEVICE].iter().enumerate() {
            p.w[i] = crd(a)?;
        }
        tries += 1;
        let again = crd(r6::SL_HW)? & r6::HW_TOKEN;
        if again == tok || tries >= 4 {
            tok = again;
            break;
        }
        tok = again;
    }
    p.tok = tok;
    if p.w[0] & 0xFF != r6::PACKET as u16 {
        return Ok(Some(p));
    }
    let seq = r6::cmd_seq(tok);
    let c0 = ms();
    loop {
        let (lo, hi) = lvl2()?;
        if hi > r6::PKT_WORDS {
            return pkt_bad(seq);
        }
        if lo == r6::PKT_WORDS {
            break;
        }
        if ms().wrapping_sub(c0) > r6::PKT_WAIT_MS {
            count(t::C_NDROP, 1);
            return Ok(None);
        }
        check()?;
    }
    for i in 0..r6::PKT_WORDS {
        let (lo, hi) = lvl2()?;
        if !r6::pop_ok(lo, hi, r6::PKT_WORDS - i) {
            return pkt_bad(seq);
        }
        p.pk[i as usize] = cpop()?;
    }
    let (_, hi) = lvl2()?;
    if hi != 0 {
        return pkt_bad(seq);
    }
    Ok(Some(p))
}
/// The packet's words did not count: dropped if the host moved on, else a
/// stop (the FIFO path is not what the core says).
fn pkt_bad(seq: u8) -> R<Option<Pkt>> {
    if gone(seq)? {
        count(t::C_NDROP, 1);
        Ok(None)
    } else {
        Err(t::AB_PKT)
    }
}

/// The plan of command `k` and its exchange; the `PF b4 x` line.
fn serve(k: u32, p: &Pkt) -> R<()> {
    let sv = s();
    // R224: no `cdrd` read is being served (whatever the last command left).
    card::var_set(None, false);
    let mut pk = [0u8; 12];
    for i in 0..6 {
        pk[2 * i] = p.pk[i] as u8;
        pk[2 * i + 1] = (p.pk[i] >> 8) as u8;
    }
    let cmd = p.w[0] as u8;
    let feat = (p.w[0] >> 8) as u8;
    // R212: NetGD's vendor packet (the BBA update in place), before every
    // table: no other path of the service answers it.
    #[cfg(feature = "resident")]
    if super::SDW && cmd == e::PACKET && psload::sdw::is_ours(&pk) {
        count(t::C_NCMD, 1);
        return sdw::serve(k, p, &pk);
    }
    #[cfg(feature = "resident")]
    if super::OGFW && cmd == e::PACKET && pk[0] == psload::b8ogf::OP_IMAGE_CTL {
        count(t::C_NCMD, 1);
        return ogf::serve(k, p, &pk);
    }
    let bc = (p.w[2] >> 8) | (p.w[3] & 0xFF) << 8;
    let disc = card::disc();
    // B6: the play's position first (a pause keeps the sector going out
    // now); CD_PLAY / CD_SEEK / CD_SCAN are `psload::cdda`'s, the rest
    // plan_h's; a read, a switch, DEVICE RESET end a play before they run.
    au::sync()?;
    let mut ev = c::Ev::None;
    // b7v3: the button's window first (NOT READY / its UA), as stock's
    // `drive_not_ready` before any table (`psload::b7sw::Sw::gate`).
    let gate = sw_gate(cmd, &pk);
    let mut ha = if let w7::Gate::Check(k, a, q) = gate {
        if cmd == e::PACKET {
            sv.host_end = false;
        }
        h::HAct::E2(e::check(&mut sv.d, k, a, q))
    } else {
        match c::plan_au(au::play_mut(), &mut sv.d, disc, cmd, &pk) {
            Some((a, v)) => {
                ev = v;
                a
            }
            None => {
                // b7v2: the NOP's answer is the variant's (auto: ABRT for every
                // disc, `t::nop_abrt_for`); the line says what came before it.
                if cmd == h::ATA_NOP {
                    info!(
                        "PF b4 nop feat=0x{=u8:02x} abrt={=bool} after_host_end={=bool} last_rd_ms={=u32}",
                        feat,
                        sv.var & h::VH_NOP_ABRT != 0,
                        sv.host_end,
                        ms().wrapping_sub(LAST_RD.load(core::sync::atomic::Ordering::Relaxed))
                    );
                }
                if cmd == e::PACKET {
                    sv.host_end = false;
                }
                v::plan_x(&mut sv.d, disc, sv.var, sv.ndone, cmd, feat, bc, &pk, ms())
            }
        }
    };
    // R215 review #2: no play while the SD write session is armed (its pump
    // would read the card while a CMD25 is open): refused, as a 0x52 switch
    if matches!(ev, c::Ev::Start | c::Ev::Resume) && sdw_armed() {
        info!("PF b4 cd play refused: sdw armed");
        c::stop(au::play_mut(), &mut sv.d);
        ev = c::Ev::None;
        ha = h::HAct::E2(e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0));
    }
    if c::stops(&ha) && c::stop(au::play_mut(), &mut sv.d) {
        ev = c::Ev::Stop;
    }
    au_event(ev)?;
    if !v::act_ok_x(&ha) || matches!(ha, h::HAct::E2(e::Act::Stop(_))) {
        // Never from B4's variant on a GDI (a stop is a harness stage); a
        // CHECK 5/24/00 rather than a command left BSY.
        count(t::C_NSTOP, 1);
        ha = h::HAct::E2(e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0));
    }
    count(t::C_NCMD, 1);
    match cmd {
        h::ATA_NOP => count(t::C_NNOP, 1),
        h::ATA_DEVICE_RESET => count(t::C_NDEVRST, 1),
        e::ATA_SET_FEATURES => count(t::C_NEF, 1),
        _ => {}
    }
    if cmd == e::PACKET && pk[0] == e::OP_GET_TOC {
        count(t::C_NTOC, 1);
    }
    // B5: a disc switch is done before the completion (the host waits on
    // BSY meanwhile, as the main firmware's `0x52`), then completed as E2's
    // GOOD / CHECK with the new disc's SECNR.
    if matches!(ha, h::HAct::Gdemu(_)) && sdw_armed() {
        // R215: no disc switch while the SD write session is armed
        info!("PF b4 0x52 switch refused: sdw armed");
        ha = h::HAct::E2(e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0));
    }
    if let h::HAct::Gdemu(g) = ha {
        let a = gdemu_switch(g);
        let now = ms();
        LAST_RD.store(now, core::sync::atomic::Ordering::Relaxed);
        // R242: a `52 82` that answers GOOD (mounted, or already served)
        // marks the time for the handoff's reset (`health`).
        if matches!(g, h::Gd::Mount(_)) && a == e::GOOD {
            T_GD.store(now | 1, core::sync::atomic::Ordering::Relaxed);
        }
        ha = h::HAct::E2(a);
    }
    // R224: a read outside the 2048-byte form (`psload::cdrd`). Untyped on a
    // Mode 2 track: the first data sector's form decides (Form 1 with no
    // pregap part is the read as it always was). From here on it is a Dma /
    // Read act of the same start and count, `card::var()` the form.
    let mut vr = false;
    if let h::HAct::Var(x0) = ha {
        card::var_set(Some(x0), true);
        if x0.fl & v::V_FORM != 0 {
            let f2 = x0.zeros < x0.cnt && card::win_load_rec(x0.fad + x0.zeros, 1, &mut || check())? && card::var_form2();
            ha = v::resolve(&x0, f2);
            // `NETGD_CDRD_PAD=0`: its length is known only now.
            if !v::act_ok_x(&ha) {
                ha = h::HAct::E2(e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0));
            }
        }
        match ha {
            h::HAct::Var(x) => {
                card::var_set(Some(x), false);
                vr = true;
                ha = if x.dma() { h::HAct::Dma { fad: x.fad, cnt: x.cnt } } else { h::HAct::E2(e::Act::Read { fad: x.fad, cnt: x.cnt as u16 }) };
            }
            _ => card::var_set(None, false),
        }
    }
    let rd = match ha {
        h::HAct::Dma { fad, cnt } => Some((fad, cnt)),
        h::HAct::E2(e::Act::Read { fad, cnt }) => Some((fad, cnt as u32)),
        _ => None,
    };
    {
        let (now, ntot) = (ms(), sv.ntot);
        let toc = cmd == e::PACKET && pk[0] == e::OP_GET_TOC;
        if rd.is_some() {
            LAST_RD.store(now, core::sync::atomic::Ordering::Relaxed);
        }
        prev::with(|w| {
            w[t::P_LAST] = cmd as u32 | (pk[0] as u32) << 8 | (ntot & 0xFFFF) << 16;
            if toc {
                t::prev_phase(w, 0, t::PF_TOC);
            }
            if let Some((fad, cnt)) = rd {
                if w[t::P_T_RD0] == 0 {
                    w[t::P_FAD0] = fad;
                    w[t::P_T_RD0] = now.max(1);
                }
                w[t::P_FADL] = fad;
                w[t::P_CNTL] = cnt;
            }
        });
    }
    let mut x = X0;
    let res = match ha {
        h::HAct::E2(a) => {
            x.a = e::act_code(&a);
            if let e::Act::Done { st, .. } = a {
                let sn = sv.d.sense;
                x.ck = (st as u32) << 24 | (sn[0] as u32) << 16 | (sn[1] as u32) << 8 | sn[2] as u32;
                if st == r6::ST_CHECK {
                    count(t::C_NCHECK, 1);
                }
            }
            if matches!(a, e::Act::Read { .. }) {
                count(t::C_NPIO, 1);
            }
            xchg(k, p.tok, &a, &pk, &mut x, None)
        }
        h::HAct::Dma { fad, cnt } => {
            x.a = ACT_DMA;
            let a = e::Act::Read { fad, cnt: cnt.min(0xFFFF) as u16 };
            xchg(k, p.tok, &a, &pk, &mut x, Some(cnt))
        }
        h::HAct::DevReset => {
            x.a = ACT_DEVRST;
            x.ck = 1;
            devrst(p.tok, &mut x)
        }
        // Replaced above.
        h::HAct::Gdemu(_) | h::HAct::Var(_) => Err(t::AB_GUARD),
    };
    if vr {
        card::var_set(None, false);
    }
    if x.st & t::XS_DROP != 0 {
        count(t::C_NDROP, 1);
    }
    trace_cmd(cmd, feat, &pk, &ha, &x, res.is_ok(), p);
    prev_sync();
    info!(
        "PF b4 x k={=u32} t={=u32} w0=0x{=u16:04x} pk={=[?]} a={=u8} st=0x{=u8:02x} rt=0x{=u8:02x} n={=u32} ck=0x{=u32:08x} crc=0x{=u32:08x} irq={=u16} sec=0x{=u16:04x} sd_us={=u32}",
        k,
        p.t,
        p.w[0],
        &p.pk[..],
        x.a,
        x.st,
        x.rt,
        x.n,
        x.ck,
        x.crc,
        x.irq,
        x.sec,
        x.sd
    );
    res
}

/// B5v1: the command trace for the flash page (`t::Trace`; RAM only,
/// packed by `b4.rs` `end` into `flash::save`).
static mut TRACE: t::Trace = t::Trace::new();
fn tr() -> &'static mut t::Trace {
    unsafe { &mut *core::ptr::addr_of_mut!(TRACE) }
}
/// The trace words for the page (`(index, value)` for `fr_build`).
pub fn trace_extra() -> [(usize, u32); t::TR_NW] {
    tr().extra(super::AUTOQ_S, super::DEFAULT_NOP)
}
/// (ms, DWT cycle) of the previous trace entry; ms 0: none yet.
static mut TR_LAST: (u32, u32) = (0, 0);
/// The entry time code since the previous entry (`t::dt_code`; the first
/// entry and gaps past the code's range: `t::DT_MAX`).
fn tr_dt(t_ms: u32, c: u32) -> u8 {
    let last = unsafe { &mut *core::ptr::addr_of_mut!(TR_LAST) };
    let (m0, c0) = *last;
    *last = (t_ms.max(1), c);
    if m0 == 0 || t_ms.wrapping_sub(m0) > 4_100 {
        return t::DT_MAX;
    }
    t::dt_code(c.wrapping_sub(c0) / (bootcore::part::MCK_HZ / 1_000_000))
}
/// An event (`t::TE_*`) into the trace.
fn trace_event(code: u8, t_ms: u32, c: u32) {
    let dt = tr_dt(t_ms, c);
    tr().event(code, dt);
}
/// One served command into the trace: its result kind from the act and
/// how far the exchange got. The first big DMA read arms the after window
/// once it has ended (that read itself is not in the window).
fn trace_cmd(cmd: u8, feat: u8, pk: &[u8; 12], ha: &h::HAct, x: &X, ok: bool, p: &Pkt) {
    let pkt = cmd == e::PACKET;
    let (op, b1) = if pkt { (pk[0], pk[1]) } else { (cmd, feat) };
    let done = ok && x.st & t::XS_DROP == 0 && x.st & t::XS_DONE != 0;
    let (kind, det, asc) = if !done {
        (t::TK_NODONE, x.nd, 0)
    } else {
        match *ha {
            h::HAct::E2(e::Act::Done { err, st, ata }) => {
                if st & r6::ATA_ERR == 0 {
                    // 0x52: byte 2's low nibble (next / previous / folder).
                    (t::TK_GOOD, if pkt && op == h::OP_GDEMU { pk[2] & 0xF } else { 0 }, 0)
                } else if ata {
                    (t::TK_ATAERR, err & 0xF, 0)
                } else {
                    (t::TK_CHECK, (x.ck >> 16) as u8 & 0xF, (x.ck >> 8) as u8)
                }
            }
            h::HAct::E2(e::Act::In { .. } | e::Act::Read { .. }) => (t::TK_PIO, t::len_class(x.n), 0),
            h::HAct::E2(e::Act::Out { .. }) => (t::TK_OUT, t::len_class(x.n), 0),
            h::HAct::Dma { cnt, .. } => (t::TK_DMA, t::len_class(cnt.saturating_mul(e::SECTOR_BYTES)), 0),
            _ => (t::TK_GOOD, 0, 0),
        }
    };
    let dt = tr_dt(p.t, p.c);
    let trc = tr();
    trc.cmd(pkt, op, b1, kind, det, asc, dt);
    if !trc.armed && matches!(ha, h::HAct::Dma { .. }) && prev::current()[t::P_T_BIG] != 0 {
        trc.arm();
    }
}

/// B5: `0x52` mount / step. The target from the card (`gd_target`: a
/// numbered folder with a `.GDI` / `.CDI`); the same folder: nothing to do;
/// else `remount`, the variant (NOP per disc type) and the drive state
/// (`drv_new`: the new disc's format, standby, sense cleared) rebuilt, SECNR
/// written by the completion. B5v4 (b5-5: folder 11's audio-only CDI did
/// not mount, the position stayed on 10 and GDmenu stepped ~1000 times): a
/// step (`52 81`) whose folder does not mount moves there anyway as an
/// empty drive (E2's D7, SECNR 0x07, GOOD), so the next step goes on and
/// GDmenu reaches the wrap to its own folder. A mount (`52 82 n`) that does
/// not mount (B5v5: n is the n-th image of the list, `gd_target`): the
/// previous disc again (or the empty drive it was) and CHECK
/// 5/24/00, as before. Read only; the heartbeat beats around the card reads.
fn gdemu_switch(g: h::Gd) -> e::Act {
    let sv = s();
    let cur = card::cur_dir();
    let was_empty = card::is_empty();
    beat();
    let tgt = h::gd_target(g, cur, sv.cfg.dir, |b| {
        beat();
        card::scan_folders(b)
    }, |_, cl| {
        beat();
        card::folder_has_image(cl)
    });
    beat();
    let Some(n) = tgt else {
        sv.ngd_bad = sv.ngd_bad.saturating_add(1);
        info!("PF b4 gd cmd=0x{=u32:05x} cur={=u16} r=none", gd_code(g), cur);
        return e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0);
    };
    if n == cur && !was_empty {
        info!("PF b4 gd cmd=0x{=u32:05x} cur={=u16} r=same", gd_code(g), cur);
        return e::GOOD;
    }
    let step = !matches!(g, h::Gd::Mount(_));
    let t0 = ms();
    let r = card::remount(n);
    beat();
    let ok = r.is_ok();
    let mut empty = false;
    if !ok {
        tr().rm_fail(n, card::last_r());
        if step || was_empty && n == cur {
            // B5v4: the step lands on it, an empty drive.
            card::set_empty(n);
            empty = true;
        } else if was_empty {
            card::set_empty(cur);
            empty = true;
        } else {
            let back = card::remount(cur);
            beat();
            if back.is_err() {
                error!("PF b4 gd remount {=u16} failed and {=u16} too: no disc", n, cur);
                card::set_empty(cur);
                empty = true;
            }
        }
    }
    sv.var = t::plan_var_disc(&sv.cfg, super::DEFAULT_NOP);
    let ev = if empty { h::eff_variant_empty(sv.var) } else { h::eff_variant_hd(sv.var, card::disc()) };
    sv.d = e::drv_new(ev);
    sv.ndone = 0;
    // b7v3: a `52 82` switch keeps its own path (no window, no UA): a
    // button window still running, or its UA, ends here.
    sv.sw.clear();
    sv.ngd = sv.ngd.saturating_add(1);
    tr().sw_ms = ms().wrapping_sub(t0);
    info!(
        "PF b4 gd cmd=0x{=u32:05x} cur={=u16} to={=u16} ok={=bool} empty={=bool} r={=u8} ms={=u32} cdi={=bool} nt={=u8} var=0x{=u32:08x} secnr=0x{=u16:04x}",
        gd_code(g),
        cur,
        n,
        ok,
        empty,
        card::last_r(),
        ms().wrapping_sub(t0),
        card::disc().cdi,
        card::disc().nt,
        sv.var,
        secnr()
    );
    prev::with(|w| w[t::P_GD] = t::dir8(card::cur_dir()) as u32 | (sv.ngd as u32) << 8 | (sv.ngd_bad as u32) << 20);
    if ok || step {
        e::GOOD
    } else {
        e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0)
    }
}

// ---- b7v3: the button's switch and its window -----------------------------------------------------

/// The window closed at `now` (`how`: 0 its end, 1 a Dreamcast reset):
/// the drive paused with a medium (stock's `0xX1`), SECNR rewritten by the
/// caller (`sw_step`) or the command's completion.
fn sw_closed(now: u32, how: u8) {
    let sv = s();
    if sv.sw.medium {
        sv.d.drv = e::DRIVE_PAUSE;
    }
    info!(
        "PF b4 btn win done how={=u8} t={=u32} dt={=u32} medium={=bool} ua={=bool} secnr=0x{=u8:02x}",
        how,
        now,
        now.wrapping_sub(sv.sw_t0),
        sv.sw.medium,
        sv.sw.ua,
        e::secnr_lo(&sv.d)
    );
}

/// Between commands: the window's phase; SECNR follows each change.
fn sw_step() -> R<()> {
    let sv = s();
    if sv.sw_dirty {
        sv.sw_dirty = false;
        secnr_now()?;
    }
    if !sv.sw.on {
        return Ok(());
    }
    let now = ms();
    match sv.sw.tick(now) {
        None => return Ok(()),
        Some(w7::Phase::Done) => sw_closed(now, 0),
        Some(p) => diag!(
            "PF b4 btn win phase={=u8} t={=u32} dt={=u32} secnr=0x{=u8:02x}",
            p.code(),
            now,
            now.wrapping_sub(sv.sw_t0),
            secnr_lo()
        ),
    }
    secnr_now()
}

/// The window's answer to a command (and DEVICE RESET's re-detect); the
/// first commands after a switch are logged with it.
fn sw_gate(cmd: u8, pk: &[u8; 12]) -> w7::Gate {
    let sv = s();
    let now = ms();
    if cmd == h::ATA_DEVICE_RESET && sv.sw.device_reset(now) {
        diag!("PF b4 btn win redetect t={=u32} dt={=u32}", now, now.wrapping_sub(sv.sw_t0));
    }
    let was_on = sv.sw.on;
    let g = sv.sw.gate(now, cmd, pk);
    if was_on && !sv.sw.on {
        sw_closed(now, 0);
    }
    if sv.sw_log > 0 {
        sv.sw_log -= 1;
        diag!(
            "PF b4 btn cmd dt={=u32} cmd=0x{=u8:02x} op=0x{=u8:02x} phase={=u8} gate=0x{=u32:06x} ua={=bool}",
            now.wrapping_sub(sv.sw_t0),
            cmd,
            if cmd == e::PACKET { pk[0] } else { 0 },
            sv.sw.phase(now).code(),
            g.code(),
            sv.sw.ua
        );
    }
    g
}

/// Commands logged after a button switch (`PF b4 btn cmd`).
const SW_LOG_N: u8 = 12;

/// b7v3: the short press: the next numbered folder with an image after the
/// one served (`h::gd_target(Next)`, wrapping to 01), then stock's window.
/// The same folder (no other image): nothing. A target that does not mount:
/// the disc served before stays (no window), or, if that is gone too, the
/// drive is empty (window, then no medium). Card reads only; the heartbeat
/// beats around them. A play is stopped first.
fn btn_switch(held: u32) -> R<()> {
    let sv = s();
    let t_in = ms();
    let cur = card::cur_dir();
    let was_empty = card::is_empty();
    beat();
    let tgt = h::gd_target(h::Gd::Next, cur, sv.cfg.dir, |b| {
        beat();
        card::scan_folders(b)
    }, |_, cl| {
        beat();
        card::folder_has_image(cl)
    });
    beat();
    let Some(n) = tgt else {
        info!("PF b4 btn sw from={=u16} to=none press_ms={=u32} ms={=u32}", cur, held, ms().wrapping_sub(t_in));
        return Ok(());
    };
    if n == cur {
        info!("PF b4 btn sw from={=u16} to={=u16} same press_ms={=u32} empty={=bool}", cur, n, held, was_empty);
        return Ok(());
    }
    let w = match win_switch(cur, n, was_empty)? {
        Ok(w) => w,
        Err((r_code, ms_)) => {
            info!(
                "PF b4 btn sw from={=u16} to={=u16} ok=false r={=u8} back=true press_ms={=u32} ms={=u32}",
                cur,
                n,
                r_code,
                held,
                ms_
            );
            return Ok(());
        }
    };
    super::btn_sw_note(n, w.empty);
    let (o, d) = sv.sw.lens();
    info!(
        "PF b4 btn sw from={=u16} to={=u16} ok={=bool} empty={=bool} r={=u8} press_ms={=u32} rm_ms={=u32} t0={=u32} open_ms={=u32} detect_ms={=u32} cdi={=bool} nt={=u8} var=0x{=u32:08x} secnr=0x{=u16:04x} final=0x{=u8:02x}",
        cur,
        n,
        w.ok,
        w.empty,
        w.r,
        held,
        w.rm_ms,
        w.now,
        o,
        d,
        card::disc().cdi,
        card::disc().nt,
        sv.var,
        crd(r6::SL_SECNR)?,
        w7::done_secnr(!w.empty, e::secnr_lo(&sv.d))
    );
    Ok(())
}

/// A window switch done (`win_switch`).
struct SwDone {
    ok: bool,
    empty: bool,
    /// `card::last_r` of the remount.
    r: u8,
    rm_ms: u32,
    now: u32,
}

/// b7v3 / b7v4: serve folder `n` instead of `cur`, then stock's window
/// (the button's switch, a Dreamcast reset's). A play is stopped first.
/// `n` does not mount: the disc served before comes back with no window
/// (Ok(Err((r, ms)))), or, if that is gone too (or there was none), the
/// drive is empty (window, then no medium). Card reads only; the heartbeat
/// beats around them.
fn win_switch(cur: u16, n: u16, was_empty: bool) -> R<Result<SwDone, (u8, u32)>> {
    let sv = s();
    if c::stop(au::play_mut(), &mut sv.d) {
        au_event(c::Ev::Stop)?;
    }
    let t0 = ms();
    let r = card::remount(n);
    beat();
    let ok = r.is_ok();
    let r_code = card::last_r();
    let mut empty = false;
    if !ok {
        tr().rm_fail(n, r_code);
        let back = if was_empty { false } else { card::remount(cur).is_ok() };
        beat();
        if back {
            return Ok(Err((r_code, ms().wrapping_sub(t0))));
        }
        card::set_empty(n);
        empty = true;
    }
    let rm_ms = ms().wrapping_sub(t0);
    sv.var = t::plan_var_disc(&sv.cfg, super::DEFAULT_NOP);
    let ev = if empty { h::eff_variant_empty(sv.var) } else { h::eff_variant_hd(sv.var, card::disc()) };
    sv.d = e::drv_new(ev);
    sv.ndone = 0;
    sv.host_end = false;
    let now = ms();
    sv.sw.start(now, !empty);
    sv.sw_t0 = now;
    sv.sw_log = SW_LOG_N;
    secnr_now()?;
    LAST_RD.store(now, core::sync::atomic::Ordering::Relaxed);
    prev::with(|w| w[t::P_GD] = (w[t::P_GD] & !0xFF) | t::dir8(card::cur_dir()) as u32);
    Ok(Ok(SwDone { ok, empty, r: r_code, rm_ms, now }))
}

/// b7v4: a Dreamcast reset (DC_RSTn fell at `t_fall`, seen by `health`)
/// with GDEMU.INI's `reset_goto` armed: back to that folder with stock's
/// window (`b7ini::reset_act`): already served, nothing; it does not mount,
/// the disc served stays (no window).
fn rst_goto(t_fall: u32) -> R<()> {
    let sv = s();
    let cur = card::cur_dir();
    let was_empty = card::is_empty();
    let n = match b7ini::reset_act(sv.goto, cur, was_empty) {
        b7ini::RstAct::Off => return Ok(()),
        b7ini::RstAct::Same => {
            info!("PF b4 rst goto to={=u16} same t={=u32} fall_t={=u32}", cur, ms(), t_fall);
            return Ok(());
        }
        b7ini::RstAct::Go(n) => n,
    };
    super::rst_goto_note();
    let w = match win_switch(cur, n, was_empty)? {
        Ok(w) => w,
        Err((r_code, ms_)) => {
            info!(
                "PF b4 rst goto from={=u16} to={=u16} ok=false r={=u8} back=true ms={=u32} fall_t={=u32}",
                cur,
                n,
                r_code,
                ms_,
                t_fall
            );
            return Ok(());
        }
    };
    let (o, d) = sv.sw.lens();
    info!(
        "PF b4 rst goto from={=u16} to={=u16} ok={=bool} empty={=bool} r={=u8} rm_ms={=u32} t0={=u32} fall_t={=u32} open_ms={=u32} detect_ms={=u32} cdi={=bool} nt={=u8} secnr=0x{=u16:04x}",
        cur,
        n,
        w.ok,
        w.empty,
        w.r,
        w.rm_ms,
        w.now,
        t_fall,
        o,
        d,
        card::disc().cdi,
        card::disc().nt,
        crd(r6::SL_SECNR)?
    );
    Ok(())
}

/// `PF b4 gd cmd=`: 0x82 << 12 | the number, 0x81 << 12 | 0x55 / 0x44.
fn gd_code(g: h::Gd) -> u32 {
    match g {
        h::Gd::Mount(n) => (h::GD_SUB_MOUNT as u32) << 12 | n as u32 & 0xFFF,
        h::Gd::Next => (h::GD_SUB_STEP as u32) << 12 | h::GD_STEP_NEXT as u32,
        h::Gd::Prev => (h::GD_SUB_STEP as u32) << 12 | h::GD_STEP_PREV as u32,
    }
}

/// The numbered ack: false = a newer command replaced this one.
fn ack(tok: u16, rt: &mut u8) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    cwr(r6::SL_HW, r6::ack_word(tok))?;
    let mut hw = crd(r6::SL_HW)?;
    if r6::cmd_seq(hw) == seq && hw & r6::HW_CMD_PEND != 0 {
        *rt |= r6::BRT_ACK;
        cwr(r6::SL_HW, r6::ack_word(tok))?;
        hw = crd(r6::SL_HW)?;
    }
    Ok(r6::cmd_seq(hw) == seq)
}

/// A newer command or a reset since the take?
fn gone(seq: u8) -> R<bool> {
    let hw = crd(r6::SL_HW)?;
    Ok(r6::cmd_seq(hw) != seq || hw & r6::HW_RESET_SEEN != 0)
}

/// STATUS 0xD0 (BSY | DRDY | DSC), no INTRQ, numbered.
fn bsy(tok: u16) -> R<()> {
    cwr(r6::SL_STATUS, r6::status_word(r6::ATA_BSY | r6::ST_ATA_IDLE, false, tok))
}

/// A core write read back (`mask`) and written once more if it differs.
fn wr_rb(a: u8, v: u16, mask: u16, bit: u8, rt: &mut u8) -> R<()> {
    cwr(a, v)?;
    if crd(a)? & mask != v & mask {
        *rt |= bit;
        cwr(a, v)?;
    }
    Ok(())
}

/// The byte count `bb` into slots 6 (high byte) / 7 (low byte), SECNR and
/// LBA_LOW_PREV kept as read.
fn byte_count(bb: u16, rt: &mut u8) -> R<()> {
    let s6 = crd(r6::SL_SECNR)?;
    wr_rb(r6::SL_SECNR, (s6 & 0x00FF) | (bb & 0xFF) << 8, 0xFFFF, r6::BRT_BC, rt)?;
    let s7 = crd(r6::SL_LBAH)?;
    wr_rb(r6::SL_LBAH, (s7 & 0xFF00) | bb >> 8, 0xFFFF, r6::BRT_BC, rt)
}

/// STATUS `stv` | INTRQ | the number of `tok`, with the harness's read-back
/// rules (a retry carries INTRQ only if it has not risen and the host has
/// not read Status since `st0`; a STATUS that took without bit 8 gets slot
/// 13 = 1 under the same rule). (slot 1 after, a newer command came).
fn post(tok: u16, stv: u8, st0: u16, rt: &mut u8) -> R<(u16, bool)> {
    let seq = r6::cmd_seq(tok);
    cwr(r6::SL_STATUS, r6::status_word(stv, true, tok))?;
    let mut s1 = crd(r6::SL_STATUS)?;
    let mut i0 = crd(r6::SL_INTRQ)? & 1;
    if r6::cmd_seq(crd(r6::SL_HW)?) != seq {
        return Ok((s1, true));
    }
    if s1 & 0xFF != stv as u16 {
        let raised = i0 != 0 || crd(r6::SL_HOSTRD)? & 0xFF != st0;
        *rt |= if raised { r6::BRT_ST_NOIRQ } else { r6::BRT_ST };
        cwr(r6::SL_STATUS, r6::status_word(stv, !raised, tok))?;
        s1 = crd(r6::SL_STATUS)?;
        i0 = crd(r6::SL_INTRQ)? & 1;
    }
    // B5v2: INTRQ by hand only on reads taken in `t::late_irq`'s order, the
    // command number last (a Command write clears INTRQ and the Status-read
    // count together: B5v1 could raise INTRQ into the next command's CDB
    // phase, b5-2's REQ_ERROR after 0x71). B5v3: a saturated Status-read
    // count is judged as B5v1 did; only a changed number refuses.
    let took = s1 & 0xFF == stv as u16;
    if took && i0 == 0 {
        let hr = crd(r6::SL_HOSTRD)? & 0xFF;
        let same = r6::cmd_seq(crd(r6::SL_HW)?) == seq;
        if !same {
            return Ok((s1, true));
        }
        if t::late_irq(took, false, hr, st0, same) {
            *rt |= r6::BRT_IRQ;
            cwr(r6::SL_INTRQ, 1)?;
            // A Command write between the number's read and this write:
            // INTRQ taken back (slot 13 is not numbered; no INTRQ of that
            // command is due before it is served).
            if r6::cmd_seq(crd(r6::SL_HW)?) != seq {
                cwr(r6::SL_INTRQ, 0)?;
                tr().irq_race();
                return Ok((s1, true));
            }
        }
    }
    Ok((s1, false))
}

/// INTRQ (slot 13) down: the host read Status. Past `INTRQ_MAX_MS` it is
/// counted and the service goes on (INTRQ stays up until the host reads
/// Status; the BIOS reads it ~2.1 s late on the licence screen, F0 §9.2),
/// as B3. The time in us (0xFFFF: late).
fn irq_wait(c0: u32) -> R<u16> {
    loop {
        let i = crd(r6::SL_INTRQ)? & 1;
        let us = us_since(c0);
        if i == 0 {
            return Ok(us.min(0xFFFE) as u16);
        }
        if us > r6::INTRQ_MAX_MS * 1_000 {
            count(t::C_NINTRQ_LATE, 1);
            return Ok(0xFFFF);
        }
        check()?;
    }
}

/// One exchange of a planned command. `dma`: the DMA read's sector count.
fn xchg(k: u32, tok: u16, a: &e::Act, pk: &[u8; 12], x: &mut X, dma: Option<u32>) -> R<()> {
    let sv = s();
    let data = !matches!(a, e::Act::Done { .. });
    if !ack(tok, &mut x.rt)? {
        x.st |= t::XS_DROP;
        x.nd = t::ND_ACK;
        return Ok(());
    }
    x.st |= t::XS_ACK;
    let mut sent = 0u32;
    let ok = match (*a, dma) {
        (e::Act::In { gen, off, n }, _) => {
            c::reply_c(au::play(), &sv.d, card::disc(), gen, pk, &mut sv.buf);
            data_in(tok, Src::Buf(off, n), n as u32, x)?
        }
        (e::Act::Read { fad, .. }, Some(cnt)) => {
            let o = dma_read(k, tok, fad, cnt, x)?;
            if o {
                sent = cnt;
            } else {
                x.nd = t::ND_DMA;
            }
            o
        }
        (e::Act::Read { fad, cnt }, None) => {
            let o = match card::var() {
                Some(vr) => data_in(tok, Src::Var(vr), vr.bytes(), x)?,
                None => data_in(tok, Src::Sec(fad), cnt as u32 * e::SECTOR_BYTES, x)?,
            };
            if o {
                sent = cnt as u32;
            }
            o
        }
        (e::Act::Out { off, n }, _) => {
            let o = data_out(tok, off, n, x)?;
            if !o {
                x.nd = t::ND_OUT;
            }
            o
        }
        _ => true,
    };
    if !ok {
        x.st |= t::XS_DROP;
        return Ok(());
    }
    if data {
        x.st |= t::XS_DATA;
    }
    e::after(&mut sv.d, a, pk, sent);
    // The completion.
    let (err, st, ata) = match *a {
        e::Act::Done { err, st, ata } => (err, st, ata),
        _ => (0, r6::ST_ATA_IDLE, false),
    };
    complete(tok, err, st, ata, x)
}

/// An exchange's end after its data phase (or none): SECNR read back, then
/// ERROR `err`, STATUS `st` with INTRQ (IRR = CHECK's status phase unless
/// `ata`), and the wait for the host's Status read. Shared by `xchg` and
/// R212's `b4_ogf.rs`.
fn complete(tok: u16, err: u8, st: u8, ata: bool, x: &mut X) -> R<()> {
    let seq = r6::cmd_seq(tok);
    // SECNR: the status the table set, read back.
    let want = secnr_lo() as u16;
    let s6 = crd(r6::SL_SECNR)?;
    if s6 & 0xFF != want {
        wr_check(r6::SL_SECNR, (s6 & 0xFF00) | want, 0x00FF)?;
    }
    x.sec = crd(r6::SL_SECNR)?;
    if gone(seq)? {
        x.st |= t::XS_DROP;
        x.nd = t::ND_GONE;
        return Ok(());
    }
    if !ata {
        wr_rb(r6::SL_IRR, r6::IRR_CHECK, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
    }
    wr_rb(r6::SL_ERROR, err as u16, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
    let st0 = crd(r6::SL_HOSTRD)? & 0xFF;
    let c0 = dwt::now();
    let (_, newer) = post(tok, st, st0, &mut x.rt)?;
    if newer {
        x.st |= t::XS_DROP;
        x.nd = t::ND_POSTED;
        return Ok(());
    }
    x.st |= t::XS_DONE;
    x.irq = irq_wait(c0)?;
    x.st |= t::XS_IRQ;
    Ok(())
}

/// ATA DEVICE RESET (after the numbered ack and the SECNR check): the
/// ATAPI signature (IRR 1, byte count 0xEB14 with SECNR kept), ERROR 0x01,
/// STATUS 0x00 numbered and without INTRQ (`ide.rs` `CMD_DEVICE_RESET`,
/// B3's `dev_reset`).
fn devrst(tok: u16, x: &mut X) -> R<()> {
    if !ack(tok, &mut x.rt)? {
        x.st |= t::XS_DROP;
        x.nd = t::ND_ACK;
        return Ok(());
    }
    x.st |= t::XS_ACK;
    let want = secnr_lo() as u16;
    let s6 = crd(r6::SL_SECNR)?;
    if s6 & 0xFF != want {
        wr_check(r6::SL_SECNR, (s6 & 0xFF00) | want, 0x00FF)?;
    }
    let s6 = crd(r6::SL_SECNR)?;
    wr_rb(r6::SL_SECNR, (s6 & 0x00FF) | (r6::LBA_MID_SIG as u16) << 8, 0xFFFF, r6::BRT_BC, &mut x.rt)?;
    let s7 = crd(r6::SL_LBAH)?;
    wr_rb(r6::SL_LBAH, (s7 & 0xFF00) | 0x00EB, 0xFFFF, r6::BRT_BC, &mut x.rt)?;
    wr_rb(r6::SL_IRR, 0x01, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
    wr_rb(r6::SL_ERROR, 0x01, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
    x.sec = crd(r6::SL_SECNR)?;
    cwr(r6::SL_STATUS, r6::status_word(0x00, false, tok))?;
    x.st |= t::XS_DONE;
    Ok(())
}

/// Where a data-in's words come from: the reply buffer (`off`, `n` bytes)
/// or the sectors from `fad` (through the window, one sector a block).
#[derive(Clone, Copy)]
enum Src {
    Buf(u16, u16),
    Sec(u32),
    /// R224: the sectors of a `psload::cdrd` read, one a block.
    Var(v::VRd),
}

/// A host-side wait inside an exchange (a PIO drain, a SET_MODE data-out)
/// gives up after this: no completion, the BIOS resets and asks again.
const HOST_WAIT_MS: u32 = 2_000;

/// The PIO data-in of `n` bytes in blocks of at most one sector. Ok(false):
/// a newer command, a reset, an SD read error or the host's wait ended it.
// R212: out of line (also called by b4_ogf.rs; one copy, not two).
#[inline(never)]
fn data_in(tok: u16, src: Src, n: u32, x: &mut X) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    let nw = e::in_words(n);
    let mut w0 = 0u32;
    let mut crc = e::CRC_INIT;
    dwt::on();
    let c_rd = dwt::now();
    let _ = card::take_sd_us();
    cwr(r6::SL_XFER, r6::XFER_PIO_RD)?;
    let ok = 'blk: loop {
        if w0 >= nw {
            break true;
        }
        if gone(seq)? {
            x.nd = t::ND_DGONE;
            break false;
        }
        let mut bw = (nw - w0).min(1024);
        let mut words = card::words();
        // R224: a `cdrd` read's block: to its sector's end, the host's byte
        // count at most.
        let vb = match src {
            Src::Var(vr) => vr.pio_block(w0 * 2),
            _ => (0, 0, 0),
        };
        if let Some(f) = match src {
            Src::Sec(fad) => Some(fad + w0 / 1024),
            Src::Var(vr) => Some(vr.fad + vb.0),
            _ => None,
        } {
            card::win_reset();
            let ok = card::win_load_rec(f, 1, &mut || check())?;
            x.sd += card::take_sd_us();
            if !ok {
                count(t::C_NSDERR, 1);
                x.nd = t::ND_SD;
                break false;
            }
            if let Src::Var(vr) = src {
                words = card::var_words(&vr, vb.1, vb.2);
                bw = vb.2 / 2;
            }
        }
        bsy(tok)?;
        // Not empty (a command write clears the FIFO, so not expected): no
        // completion, the host asks again (B3's RES_FIFO).
        if crd(r6::SL_RLVL)? != 0 {
            x.nd = t::ND_FIFO;
            break false;
        }
        // Each push counted (slot 10); one that did not land is made once
        // more, one that landed twice stops.
        for i in 0..bw {
            let w = match src {
                Src::Buf(off, nb) => e::in_word(&s().buf, off, nb, (w0 + i) as u16),
                _ => words[i as usize],
            };
            cwr(r6::SL_FIFO, w)?;
            let mut lv = crd(r6::SL_RLVL)? as u32;
            if lv == i {
                x.rt |= r6::BRT_FIFO;
                cwr(r6::SL_FIFO, w)?;
                lv = crd(r6::SL_RLVL)? as u32;
            }
            if lv != i + 1 {
                if gone(seq)? {
                    x.nd = t::ND_DGONE;
                    break 'blk false;
                }
                return Err(t::AB_PIO);
            }
            crc = crc1(crc, w);
        }
        byte_count((bw * 2) as u16, &mut x.rt)?;
        if w0 == 0 {
            wr_rb(r6::SL_IRR, r6::IRR_DATA_IN, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
            wr_rb(r6::SL_ERROR, 0, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
        }
        let st0 = crd(r6::SL_HOSTRD)? & 0xFF;
        let c1 = dwt::now();
        if post(tok, r6::ST_DATA_IN, st0, &mut x.rt)?.1 {
            x.nd = t::ND_DPOST;
            break false;
        }
        x.irq = irq_wait(c1)?;
        let c2 = ms();
        // b6v6: the host pops while this reads: a level that did not hold
        // for two reads is read again (B4 / B5: ab 5).
        while crd_live(r6::SL_RLVL)? != Some(0) {
            if gone(seq)? {
                x.nd = t::ND_DGONE;
                break 'blk false;
            }
            if ms().wrapping_sub(c2) > HOST_WAIT_MS {
                count(t::C_NHOST, 1);
                // INTRQ still up: the host never read Status.
                x.nd = if crd(r6::SL_INTRQ)? & 1 != 0 { t::ND_NOREAD } else { t::ND_NODRAIN };
                break 'blk false;
            }
            check()?;
        }
        w0 += bw;
        x.n = w0 * 2;
    };
    // b7v2: a PIO CD_READ cut short on the host's side (a newer command,
    // the host never drained, a FIFO not empty) is a host-ended read, as the
    // DMA path's RES_HOST / START / STALL / LONG / FIFO (`PF b4 nop`).
    if let Some((fad, cnt)) = match src {
        Src::Sec(fad) => Some((fad, n / e::SECTOR_BYTES)),
        Src::Var(vr) => Some((vr.fad, vr.cnt)),
        _ => None,
    } {
        if !ok && matches!(x.nd, t::ND_DGONE | t::ND_DPOST | t::ND_NOREAD | t::ND_NODRAIN | t::ND_FIFO) {
            s().host_end = true;
        }
        sd_last(fad, cnt, true, if ok { 0 } else { x.nd }, x.sd, us_since(c_rd));
    }
    // BSY before the flow control goes (its BSY lasts only while armed).
    // Not after a newer command / a reset: STATUS is theirs then.
    if ok {
        bsy(tok)?;
    }
    cwr(r6::SL_XFER, r6::XFER_OFF)?;
    x.crc = !crc;
    Ok(ok)
}

/// SET_MODE's data-out of `n` bytes at `off`. Ok(false): replaced, or the
/// host's words did not come.
fn data_out(tok: u16, off: u8, n: u8, x: &mut X) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    let nw = (n as u16 + 1) / 2;
    wr_rb(r6::SL_IRR, 0, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
    byte_count(nw * 2, &mut x.rt)?;
    wr_rb(r6::SL_ERROR, 0, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
    let st0 = crd(r6::SL_HOSTRD)? & 0xFF;
    let c0 = dwt::now();
    if post(tok, r6::ST_DATA_IN, st0, &mut x.rt)?.1 {
        return Ok(false);
    }
    x.irq = irq_wait(c0)?;
    let c1 = ms();
    loop {
        if let Some((lo, hi)) = lvl2_live()? {
            if hi > nw {
                return Err(t::AB_OUT);
            }
            if lo == nw {
                break;
            }
        }
        if gone(seq)? {
            return Ok(false);
        }
        if ms().wrapping_sub(c1) > HOST_WAIT_MS {
            count(t::C_NHOST, 1);
            return Ok(false);
        }
        check()?;
    }
    let mut b = [0u8; e::MODE_SET];
    let mut crc = e::CRC_INIT;
    for i in 0..nw {
        let (lo, hi) = lvl2()?;
        if !r6::pop_ok(lo, hi, nw - i) {
            return Err(t::AB_OUT);
        }
        let w = cpop()?;
        crc = crc1(crc, w);
        if (2 * i as usize + 1) < b.len() {
            b[2 * i as usize] = w as u8;
            b[2 * i as usize + 1] = (w >> 8) as u8;
        }
    }
    bsy(tok)?;
    e::apply_out(&mut s().d, off, &b[..(n as usize).min(e::MODE_SET)]);
    x.n = nw as u32 * 2;
    x.crc = !crc;
    Ok(true)
}

// ---- the DMA read (B3's `dma_h` / `inner`) --------------------------------------------------------

/// Slot 19 = `v`, read back (bits 0..3), written once more; still wrong: stop.
fn xfer(v: u16) -> R<()> {
    wr_check(r6::SL_XFER, v, g::XFER_RB_MASK)
}

/// The first DMA data phase: group 2 (DMARQ) on, checked (it stays on).
fn dmarq_on() -> R<()> {
    let sv = s();
    if sv.dmarq {
        return Ok(());
    }
    to_wrap()?;
    cmd(g::C_DMARQ_ON)?;
    let lv2 = wlive(r4::W_LV2, t::LV2_GRP)?;
    if !t::grp_ok_pa(lv2, true, au::grp()) {
        info!("PF b4 hl dmarq lv2=0x{=u16:04x}", lv2);
        return Err(t::AB_MASTER);
    }
    sv.dmarq = true;
    to_core()
}

/// DMA off at the end of a data phase: slot 19 = 0 read back; in wrapper
/// mode the DMACK falls taken as allowed from now on, DMACKn high and the
/// DMARQ pad low (E3's `dma_off`).
fn dma_off(q: &mut [u32; h::NR]) -> R<()> {
    let sv = s();
    xfer(r6::XFER_OFF)?;
    sv.dphase = false;
    q[h::R_TEND] = ms();
    to_wrap()?;
    let d15 = wlive(r4::W_DMACK, 0)?;
    q[h::R_D15] = d15 as u32;
    sv.dmack_ok = d15;
    let st = wlive(r4::W_ST, r4::ST_RSTN)?;
    let lv1 = wlive(r4::W_LV1, g::lv1_mask_g(false))?;
    if st & r4::ST_RSTN != 0 && (!r6::dmackn_high(lv1) || g::dmarq_bad_g(lv1, false)) {
        info!("PF b4 hl off lv1=0x{=u16:04x}", lv1);
        return Err(t::AB_DMACK);
    }
    to_core()
}

/// The data phase ended without a completion (`res`).
fn end_h(q: &mut [u32; h::NR], armed: bool, res: u8) -> R<bool> {
    if armed {
        dma_off(q)?;
    }
    q[h::R_RES] = res as u32;
    Ok(false)
}

/// The DMA read of `cnt` sectors from `fad` (the numbered ack is done).
/// Ok(true): every word went (DMA off, the byte count set; the caller posts
/// the completion). Ok(false): it ended without one (the record says why).
fn dma_read(k: u32, tok: u16, fad: u32, cnt: u32, x: &mut X) -> R<bool> {
    let mut q = [0u32; h::NR];
    q[h::R_K] = k;
    q[h::R_FAD] = fad;
    q[h::R_CNT] = cnt;
    q[h::R_T] = ms();
    count(t::C_NREAD, 1);
    // b7v5: CYCCNT on again (a probe-rs session's end writes DEMCR = 0:
    // HW b7v3 / b7v4 RTT runs logged every us field as 0, and the us-based
    // limits (H_START / H_STALL, the DMAC piece limit, the gather guard)
    // never fired there).
    dwt::on();
    let c_rd = dwt::now();
    let mut sp = b7r::Split::default();
    let res = dma_inner(tok, fad, cnt, x, &mut q, &mut sp);
    let us_rd = us_since(c_rd);
    x.sd = q[h::R_SD_US];
    sd_last(fad, cnt, false, q[h::R_RES] as u8, q[h::R_SD_US], us_rd);
    let sv = s();
    let i = sv.nserved;
    sv.nserved += 1;
    s().dphase = false;
    if let Ok(true) = res {
        sv.ndone += 1;
        count(t::C_NREAD_OK, 1);
        count(t::C_NSEC, cnt);
        sp.bytes = q[h::R_PUSHED] * 2;
        sp.us = us_rd;
        sp.sd = q[h::R_SD_US];
        sp.push = q[h::R_PUSH_US];
        // b7v5: a big read's split (`PF b4 rt`), the run's sums (`PF b4 tp`).
        if tp().add(cnt, &sp) {
            diag!(
                "PF b4 rt i={=u32} fad={=u32} cnt={=u32} us={=u32} kibps={=u32} sd={=u32} push={=u32} wait={=u32} crc={=u32} crc_out={=u32} other={=u32} nch={=u32}",
                sv.nserved - 1,
                fad,
                cnt,
                sp.us,
                b7r::kibps(sp.bytes, sp.us),
                sp.sd,
                sp.push,
                sp.wait,
                sp.crc,
                sp.crc_out,
                sp.other(),
                q[h::R_NCHUNK]
            );
        }
    }
    match q[h::R_RES] as u8 {
        h::RES_HOST | h::RES_START | h::RES_STALL | h::RES_LONG | h::RES_FIFO => {
            count(t::C_NHOST, 1);
            sv.host_end = true;
        }
        h::RES_SD => count(t::C_NSDERR, 1),
        h::RES_PUSH => count(t::C_NPUSHBAD, 1),
        _ => {}
    }
    diag!("PF b4 r i={=u32} w={=[?]}", i, &q[..]);
    let boot = card::disc().boot_lba() + 150;
    let (rs, pushed, ok, now) = (q[h::R_RES], q[h::R_PUSHED] / h::SECTOR_WORDS, matches!(res, Ok(true)), ms());
    LAST_RD.store(now, core::sync::atomic::Ordering::Relaxed);
    prev::with(|w| {
        if ok && t::is_ip_read(boot, fad) {
            t::prev_phase(w, 0, t::PF_IP);
        }
        if t::is_big_read(boot, fad, cnt) && w[t::P_T_BIG] == 0 {
            w[t::P_T_BIG] = now.max(1);
            w[t::P_BIG_FAD] = fad;
            w[t::P_BIG_CNT] = cnt;
            w[t::P_BIG_RES] = rs & 0xFF | pushed << 8;
            let f = if ok { t::PF_BIG_OK } else { 0 } | if rs == h::RES_HOST as u32 { t::PF_BIG_HOST } else { 0 };
            t::prev_phase(w, 0, f);
        }
    });
    res
}

/// The record's counters (`b4_prev.rs`): after each command, each health
/// check and each `PF b4 sum`.
fn prev_sync() {
    let c = s().c;
    let m = |v: u32| v.min(0xFFFF);
    prev::with(|w| {
        w[t::P_NCMD] = c[t::C_NCMD];
        w[t::P_NREAD] = c[t::C_NREAD];
        w[t::P_NREAD_OK] = c[t::C_NREAD_OK];
        w[t::P_NSEC] = c[t::C_NSEC];
        w[t::P_ERR] = m(c[t::C_NSDERR]) | m(c[t::C_NHOST]) << 16;
        w[t::P_RST] = m(c[t::C_NRSTN]) | m(c[t::C_NSRST]) << 16;
        w[t::P_NCHECK] = c[t::C_NCHECK];
        // b7v13: the SD recoveries (P_SD 31:16).
        let r = card::rec_stats();
        t::prev_sd_rec(w, r.n_reinit, r.n_retry);
    });
}

/// b7v5: `NETGD_B7_RD` at build time. Unset / `v5`: each chunk's CRC by
/// table ([`b7r::crc_words`]), in slices while the host drains the chunk
/// (it was ~9 ms of every 13.5 ms chunk, bit-wise, before the arming).
/// `v4`: b7v4's path (the bit-wise CRC of the whole chunk between its push
/// and its arming), timed the same way for comparison.
pub(super) const RD_V4: bool = match option_env!("NETGD_B7_RD") {
    None => false,
    Some(v) => match v.as_bytes() {
        b"" | b"v5" => false,
        b"v4" => true,
        _ => panic!("NETGD_B7_RD: v5 or v4"),
    },
};
/// R223: `NETGD_B8_RD` at build time ([`b7r::Rd`]). `v6`: b7v6's path (each
/// chunk: SD, push, arm, drain, DMA off). `v7`: the next chunk's window is
/// read from the card while the host drains the armed one; the CRC of a chunk
/// with a successor runs while the DMAC pushes it. `v7n`: `v7` without the DMA
/// read's CRC (`PF b4 x` / `PF b4 r` show 0). Unset: `v7n` since R236
/// (hardware H1-H5 passed, R235), except with `NETGD_B7_RD=v4`, which keeps `v6`.
pub(super) const RD: b7r::Rd = match option_env!("NETGD_B8_RD") {
    None if RD_V4 => b7r::Rd::V6,
    v => match b7r::Rd::parse(v) {
        Some(r) => r,
        None => panic!("NETGD_B8_RD: v6, v7 or v7n"),
    },
};
const _: () = assert!(!(RD_V4 && RD.prefetch()), "NETGD_B7_RD=v4 goes with NETGD_B8_RD=v6 only");
/// The read path's name in `PF b4 v5` / `PF b4 tp` (`v4`, `v6`, `v7`, `v7n`;
/// `v6` is what b7v5 / b7v6 logged as `v5`).
pub(super) const fn rd_name() -> &'static str {
    if RD_V4 { "v4" } else { RD.name() }
}
/// The CRC-32 of one pushed word (PIO data-in / data-out): the table unless
/// `NETGD_B7_RD=v4` (both give `run6e::crc_word`'s value).
#[inline(always)]
fn crc1(c: u32, w: u16) -> u32 {
    if RD_V4 { e::crc_word(c, w) } else { b7r::crc_words(c, &[w]) }
}
/// b7v5: the run's DMA read sums (`PF b4 tp`).
static mut TP: b7r::Tp = b7r::Tp::new();
fn tp() -> &'static mut b7r::Tp {
    unsafe { &mut *core::ptr::addr_of_mut!(TP) }
}
fn cyc_us(c: u32) -> u32 {
    c / (bootcore::part::MCK_HZ / 1_000_000)
}

fn dma_inner(tok: u16, fad: u32, cnt: u32, x: &mut X, q: &mut [u32; h::NR], sp: &mut b7r::Split) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    // R224: a `psload::cdrd` read's stream (`card::var_chunk`) in place of
    // the window's 2048-byte sectors; its last chunk ends in `pad` zero
    // words (a whole burst for the core's DMARQ).
    let vr = card::var();
    let nw = match vr {
        Some(x) => x.words(),
        None => cnt * h::SECTOR_WORDS,
    };
    // R225: a variant read keeps R224's path whatever `NETGD_B8_RD` says: no
    // read-ahead, the CRC (unless `v7n`) in the drain wait
    // (`b7r::next_window_v`). Its chunks are `VCHUNK_WORDS` gathered into the
    // window's head from the raw sector at its tail (`card::var_load`), its
    // last one ends in pad words: a read-ahead would reload that tail with a
    // 2048-byte window geometry.
    let isv = vr.is_some();
    let mut crc = e::CRC_INIT;
    let mut done = 0u32;
    let mut armed = false;
    let mut ca = 0u32;
    // b7v5: cycles of all CRC / of the CRC outside the drain waits / of the
    // drain waits (arming to empty, the CRC slices in them included).
    let (mut crc_c, mut crc_o, mut wait_c) = (0u32, 0u32, 0u32);
    bsy(tok)?;
    if crd(r6::SL_RLVL)? != 0 {
        return end_h(q, false, h::RES_FIFO);
    }
    card::win_reset();
    let _ = card::take_sd_us();
    let c0 = dwt::now();
    let t0 = ms();
    let max_ms = h::h_max_ms(cnt);
    // R223: the window already holds this chunk (read ahead while the host
    // drained the one before).
    let mut pre = false;
    loop {
        let n = if vr.is_some() { (nw - done).min(v::VCHUNK_WORDS) } else { g::chunk_words(nw - done) };
        let (s0, off, ns) = h::window(done, n);
        if gone(seq)? {
            q[h::R_PUSHED] = done;
            return end_h(q, armed, h::RES_HOST);
        }
        let mut pad = 0u32;
        let ok = match vr {
            Some(x) => {
                if done + n == nw {
                    pad = v::dma_pad_words(n);
                }
                card::var_chunk(&x, done, n, pad, &mut || check())?
            }
            // R223: already read ahead (plain reads only, see `isv`).
            None => pre || card::win_load_rec(fad + s0, ns, &mut || check())?,
        };
        if !ok {
            q[h::R_SD_US] += card::take_sd_us();
            q[h::R_PUSHED] = done;
            return end_h(q, armed, h::RES_SD);
        }
        q[h::R_SD_US] += card::take_sd_us();
        let wds = if vr.is_some() { &card::words()[..(n + pad) as usize] } else { &card::words()[off as usize..(off + n) as usize] };
        let cp = dwt::now();
        // SMC + DMAC, then the level must be the chunk (DMA off: nothing
        // pops). A short chunk cannot be taken back: no completion (B3's
        // RES_PUSH; B3 fell back to bit-banged pushes, B4 has none).
        // R223 (v7): a chunk that is read over as soon as it is armed has
        // its CRC done here, piece by piece under the DMAC.
        let in_push = b7r::crc_in_push_v(RD, isv, done, n, nw);
        let ok = if in_push {
            let mut cc = 0u32;
            let r = bus::push_with(wds, |p| {
                let c = dwt::now();
                crc = b7r::crc_words(crc, p);
                cc = cc.wrapping_add(dwt::now().wrapping_sub(c));
            })?;
            crc_c = crc_c.wrapping_add(cc);
            r
        } else {
            bus::push(wds)?
        };
        check()?;
        let lv = crd(r6::SL_RLVL)? as u32;
        if !ok || lv != n + pad {
            q[h::R_LVBAD] = lv << 16 | n;
            q[h::R_PUSHED] = done;
            error!("PF b4 push bad ok={=bool} lv={=u32} n={=u32}", ok, lv, n);
            return end_h(q, armed, h::RES_PUSH);
        }
        q[h::R_NSMC] += 1;
        q[h::R_PUSH_US] += us_since(cp);
        if done == 0 {
            q[h::R_W0] = wds.first().map_or(0, |&w| w as u32);
        }
        // b7v4: the whole chunk's CRC now; b7v5: in slices in the drain wait
        // (`cpos` = words of this chunk in the CRC so far). R223: done in
        // the push, or no CRC at all (`v7n`).
        let mut cpos = if in_push || !RD.crc() { n } else { 0 };
        if RD_V4 {
            let c = dwt::now();
            for &w in wds {
                crc = e::crc_word(crc, w);
            }
            let d = dwt::now().wrapping_sub(c);
            crc_c = crc_c.wrapping_add(d);
            crc_o = crc_o.wrapping_add(d);
            cpos = n;
        }
        q[h::R_NCHUNK] += 1;
        if !armed {
            // E3's data-in envelope, BSY, no INTRQ; the data phase opens.
            byte_count(g::dma_bc(nw * 2), &mut x.rt)?;
            wr_rb(r6::SL_IRR, r6::IRR_DATA_IN, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
            wr_rb(r6::SL_ERROR, 0, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
            bsy(tok)?;
            if gone(seq)? {
                return end_h(q, false, h::RES_HOST);
            }
            s().dphase = true;
            dmarq_on()?;
        }
        xfer(g::XFER_DMA_RD)?;
        let cm0 = dwt::now();
        if !armed {
            armed = true;
            ca = cm0;
            q[h::R_TARM] = ms();
        }
        let first = done == 0;
        let mut lvp = n + pad;
        let mut moved = false;
        let mut cm = cm0;
        // R223 (v7 / v7n): the chunk is in the FIFO and the host is taking
        // it: the window is free, the next chunk's sectors are read now
        // (CMD18 on DMAC channel 1; nothing touches the SMC meanwhile). A
        // read that fails is done again at the loop's top the b7v6 way
        // (DMA off, with the recovery). `wds` is stale from here on (the
        // CRC is done: `cpos` = n). The start / stall clocks run from the
        // read-ahead's end: the host is judged by what it did while watched.
        let mut pf = 0u32;
        pre = false;
        if let Some((s2, ns2)) = b7r::next_window_v(RD, isv, done, n, nw) {
            pre = card::win_prefetch(fad + s2, ns2, &mut || check())?;
            q[h::R_SD_US] += card::take_sd_us();
            cm = dwt::now();
            pf = cm.wrapping_sub(cm0);
        }
        let mut zeros = 0u8;
        let mut bad = 0u8;
        let mut it = 0u32;
        let res = loop {
            check()?;
            if cpos < n {
                let (a, b) = b7r::crc_slice(cpos, n);
                let c = dwt::now();
                crc = b7r::crc_words(crc, &wds[a as usize..b as usize]);
                crc_c = crc_c.wrapping_add(dwt::now().wrapping_sub(c));
                cpos = b;
            }
            it = it.wrapping_add(1);
            if it % 64 == 0 && gone(seq)? {
                break h::RES_HOST;
            }
            if ms().wrapping_sub(t0) > max_ms {
                break h::RES_LONG;
            }
            if us_since(cm) > if moved { h::H_STALL_MS } else { h::H_START_MS } * 1_000 {
                break if moved { h::RES_STALL } else { h::RES_START };
            }
            let Some(lv) = level()? else {
                q[h::R_NSKIP] += 1;
                continue;
            };
            if lv > lvp {
                bad += 1;
                if bad >= 2 {
                    return Err(t::AB_LEVEL);
                }
                continue;
            }
            bad = 0;
            if lv < lvp {
                if first && !moved {
                    q[h::R_FIRST_US] = us_since(ca);
                }
                moved = true;
                lvp = lv;
                cm = dwt::now();
            }
            zeros = if lv == 0 { zeros + 1 } else { 0 };
            // R224: only the pad left and standing: a host that stopped at
            // its own length (`cdrd::PAD_SETTLE_US`). Never with `pad` 0.
            if zeros >= g::E3_ZEROS || (lv != 0 && lv == pad && us_since(cm) > v::PAD_SETTLE_US) {
                break h::RES_OK;
            }
        };
        let dw = dwt::now().wrapping_sub(cm0);
        wait_c = wait_c.wrapping_add(b7r::wait_net(dw, pf));
        q[h::R_DRAIN_MAX_US] = q[h::R_DRAIN_MAX_US].max(cyc_us(dw));
        if res != h::RES_OK {
            q[h::R_PUSHED] = done + n;
            return end_h(q, true, res);
        }
        // b7v5: what the drain left of this chunk's CRC (the window is
        // reloaded next).
        if cpos < n {
            let c = dwt::now();
            crc = b7r::crc_words(crc, &wds[cpos as usize..n as usize]);
            let d = dwt::now().wrapping_sub(c);
            crc_c = crc_c.wrapping_add(d);
            crc_o = crc_o.wrapping_add(d);
        }
        done += n;
        q[h::R_PUSHED] = done;
        if done == nw {
            break;
        }
        xfer(r6::XFER_OFF)?;
    }
    sp.wait = cyc_us(wait_c);
    sp.crc = cyc_us(crc_c);
    sp.crc_out = cyc_us(crc_o);
    q[h::R_EMPTY_US] = us_since(ca);
    // R223: `v7n` computes none (0 in the lines).
    let crc = if RD.crc() { !crc } else { 0 };
    q[h::R_CRC] = crc;
    let _ = c0;
    dma_off(q)?;
    byte_count(g::dma_bc(done * 2), &mut x.rt)?;
    q[h::R_H24] = crd(r6::SL_HOSTRD)? as u32;
    q[h::R_H25] = crd(r6::SL_HOSTDATA)? as u32;
    q[h::R_RES] = h::RES_OK as u32;
    x.n = done * 2;
    x.crc = crc;
    Ok(true)
}

/// b7v2: the last [`SDL_N`] CD_READs (DMA or PIO, oldest first in `PF b4
/// sdl`): FAD, sectors | PIO << 15 | the end (DMA `RES_*`, PIO `ND_*`; 0
/// = completed) << 16, the SD read us, the read's us from its start to its
/// end (SD, pushes and the host's drain). Not in the flash page: its 64
/// words are all assigned (`FR_TR` .. `FR_CRC`, entries full).
const SDL_N: usize = 6;
static mut SDL: ([[u32; 4]; SDL_N], u32) = ([[0; 4]; SDL_N], 0);
fn sd_last(fad: u32, cnt: u32, pio: bool, end: u8, sd_us: u32, us: u32) {
    let l = unsafe { &mut *core::ptr::addr_of_mut!(SDL) };
    l.0[l.1 as usize % SDL_N] = [fad, cnt.min(0x7FFF) | (pio as u32) << 15 | (end as u32) << 16, sd_us, us];
    l.1 = l.1.wrapping_add(1);
}

// ---- the log ------------------------------------------------------------------------------------

/// `PF b4 sum`: the counters (`psload::b4::C_*`).
pub fn log_sum() {
    #[cfg(feature = "resident")]
    if super::SDW {
        sdw::log_sum();
    }
    prev_sync();
    let sv = s();
    sv.c[t::C_T_MS] = ms();
    info!(
        "PF b4 sum ntot={=u32} reads={=u32} done={=u32} dmarq={=bool} secnr=0x{=u16:04x} head={=u32} c={=[?]}",
        sv.ntot,
        sv.nserved,
        sv.ndone,
        sv.dmarq,
        e::secnr_word(&sv.d),
        sv.d.head,
        &sv.c[..]
    );
    {
        use core::sync::atomic::Ordering::Relaxed;
        // B7: the window's multi-block reads (gathers' card reads, sectors,
        // gathers read again by CMD17); R239: CMD18 on now, its strikes,
        // the times it came back.
        let g18 = card::sd18_stats();
        info!(
            "PF b4 sdm nrd={=u32} nsec={=u32} fallback={=u32} on={=bool} strikes={=u8} back={=u32}",
            card::SD_NRD.load(Relaxed),
            card::SD_NSEC.load(Relaxed),
            card::SD_FALLBACK.load(Relaxed),
            g18.on(),
            g18.strikes,
            g18.n_back
        );
        // B7 §2.5: file maps built, of them too fragmented to be held whole
        // (windowed), and window refills (each a short FAT walk).
        info!(
            "PF b4 map builds={=u32} frag={=u32} miss={=u32} miss_fail={=u32} miss_us={=u32}",
            card::MAP_BUILDS.load(Relaxed),
            card::MAP_FRAG.load(Relaxed),
            card::MAP_MISS.load(Relaxed),
            card::MAP_MISS_FAIL.load(Relaxed),
            card::MAP_MISS_US.load(Relaxed)
        );
        // b7v1: gathers (count, us sum / worst with its sectors, guard trips,
        // CMD18 gathers on now), the worst CMD18 phases (us: NOTBUSY before,
        // data, XFRDONE, CMD12), CMD17 sectors (count, us sum / worst).
        let ph = |i: usize| card::SD_PH_MAX[i].load(Relaxed);
        diag!(
            "PF b4 sdt g={=u32} g_us={=u32} g_max={=u32} g_max_k={=u32} trips={=u32} ph_max=[{=u32},{=u32},{=u32},{=u32}] s17={=u32} s17_us={=u32} s17_max={=u32} c18={=u32} blk={=u32} ph_sum=[{=u32},{=u32},{=u32},{=u32}]",
            card::SD_G_N.load(Relaxed),
            card::SD_G_US.load(Relaxed),
            card::SD_G_MAX.load(Relaxed),
            card::SD_G_MAX_K.load(Relaxed),
            card::SD_TRIP.load(Relaxed),
            ph(0),
            ph(1),
            ph(2),
            ph(3),
            card::SD17_N.load(Relaxed),
            card::SD17_US.load(Relaxed),
            card::SD17_MAX.load(Relaxed),
            card::SD_PH_N.load(Relaxed),
            card::SD_PH_BLK.load(Relaxed),
            card::SD_PH_SUM[0].load(Relaxed),
            card::SD_PH_SUM[1].load(Relaxed),
            card::SD_PH_SUM[2].load(Relaxed),
            card::SD_PH_SUM[3].load(Relaxed)
        );
        // b7v2: the last CD_READs, oldest first, 4 words each (`SDL`).
        let l = unsafe { &*core::ptr::addr_of!(SDL) };
        let n = (l.1 as usize).min(SDL_N);
        let mut w = [0u32; 4 * SDL_N];
        for i in 0..n {
            let j = (l.1 as usize - n + i) % SDL_N;
            w[4 * i..4 * i + 4].copy_from_slice(&l.0[j]);
        }
        diag!("PF b4 sdl n={=u32} w={=[?]} (per read: fad, cnt | pio << 15 | end << 16, sd_us, us)", l.1, &w[..4 * n]);
        // b7v5: completed DMA reads, the big ones' (>= 16 sectors) sums.
        let p = *tp();
        diag!(
            "PF b4 tp rd={=str} sd_hz={=u32} n={=u32} big={=u32} bytes={=u32} us={=u32} kibps={=u32} sd={=u32} push={=u32} wait={=u32} crc={=u32} crc_out={=u32} other={=u32} best={=u32} worst={=u32}",
            rd_name(),
            card::SD_HZ,
            p.n,
            p.big,
            p.sum.bytes,
            p.sum.us,
            b7r::kibps(p.sum.bytes, p.sum.us),
            p.sum.sd,
            p.sum.push,
            p.sum.wait,
            p.sum.crc,
            p.sum.crc_out,
            p.sum.other(),
            p.best,
            p.worst
        );
    }
    au::log_sum();
    // b7v13 (B7 §2.8): the stack's high-water mark (painted at boot,
    // `stack.rs`), the SD recoveries, the recovery resets of this power-on.
    let k = crate::stack::report();
    prev::with(|w| t::prev_stack(w, k.used));
    let r = card::rec_stats();
    info!(
        "PF b4 rec stk_used={=u32} stk_res={=u32} stk_free={=u32} sd_retry={=u32} sd_reinit={=u32} sd_reinit_ok={=u32} sd_saved={=u32} sd_lost={=u32} rst_n={=u8} rst_max={=u8} sderr_n={=u32}",
        k.used,
        k.reserved,
        k.free(),
        r.n_retry,
        r.n_reinit,
        r.n_reinit_ok,
        r.n_saved,
        r.n_lost,
        super::rec_n(),
        t::REC_MAX,
        card::SDERR_N
    );
}
/// Which mode the bus was in, for the stop line.
pub fn in_dphase() -> bool {
    s().dphase
}
