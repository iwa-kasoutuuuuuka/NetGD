//! `ps-run6`: Run E, stages E-pre and E0a, on the v55g image
//! (`psload::run6`, plan `docs/research/ag16k-ps-plan-runE.md`), run inside
//! the hold (CONF_DONE .. nCONFIG low) by `sweep3::full_r4` in place of Run
//! B's walk.
//!
//! Set-up exactly as Run B / C (`pinfind_run5.rs`): PA30 low, PA26 low, the
//! pre-H16 words, PCK0, status, clear, R14 low, G0. Then:
//!
//! - E-pre (every group off): 0xB3, 0xB4 (`core_run`), PA30 released, core
//!   mode (PA26 high): ID 0xC0DE on dev0 and dev1, DEV_ID, CMD_SEQ bit; the
//!   slot-4 write test (35 words, each read back), MCU_IRQn on COMMAND_PEND,
//!   SECNR 0x1407 and ERROR 0, the status 0x80 -> 0x50, the core's
//!   AltStatus count against g1gate's 0x12, the wrapper words, 0xB3.
//! - E0a: 0xBC (group 4 = DATA[7:0]), then the service loop every 0.5 ms in
//!   core mode (slot 0, slot 1, dev1 slot 0x80): a RESET_SEEN gets SECNR
//!   written again; a new command is snapshotted (`take_command`'s way) and,
//!   if it is PACKET, its 6 words are read from the FIFO; nothing is
//!   answered. Group 4 is refreshed in wrapper mode every 500 ms (health,
//!   faults, counters, 0xBC, 0x1A). `OBS_MS` after the first command
//!   (variant bits 1:0 = 1: `OBS_SHORT_MS`), or `E0A_MS`.
//! - The end: if the BIOS still polls, STATUS = 0x80 (BSY on DATA[7:0])
//!   for two AltStatus reads; R14 released; 0xB2; PCK0 off; the last words;
//!   PA30 low; `release_all`.
//!
//! R14 is released FIRST on every exit (`fail`). The bus mode (PA26) is
//! held in [`MODE`]; every bus access goes through [`guard`]
//! (`psload::run6::access_ok`): the wrong mode, a command outside
//! `cmd_allowed6` or a slot outside the core lists stops the run (ab 54).

use super::s11::{self, read};
use super::{tb, TRIPPED};
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};
use defmt::info;
use embassy_time::Instant;
use psload::run6 as t;
use psload::sweep8::{L_CONF_DONE, L_NSTATUS};

/// Run E never stages INTRQ / DMARQ in the engine (for `PF r4 cfg src=`).
pub const SOURCE_ON: bool = false;
#[cfg(feature = "ps-run4-source")]
compile_error!("ps-run6 never walks INTRQ / DMARQ: build it without ps-run4-source");

const MCK_MS: u32 = bootcore::part::MCK_HZ / 1000;
const C_MASTER: u32 = s11::cyc(t::MASTER_SETTLE_US * 1_000);
const C_SHORT: u32 = s11::cyc(10_000);
const C_MODE: u32 = s11::cyc(t::MODE_SETTLE_US * 1_000);
const C_SERVICE: u32 = s11::cyc(t::SERVICE_US * 1_000);
const C_US: u32 = s11::cyc(1_000);
const C_LOG_GAP: u32 = bootcore::part::MCK_HZ / 50;

/// The bus mode the firmware holds (PA26): [`t::MODE_WRAP`] / [`t::MODE_CORE`].
static MODE: AtomicU8 = AtomicU8::new(t::MODE_WRAP);
static UNST: AtomicU32 = AtomicU32::new(0);
/// The slot whose read gave ab 13 (wrapper slots | 0x80); 0 = none.
static UNST_SLOT: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy)]
struct Epre {
    st_run: u16,
    hw: u16,
    hw1: u16,
    id1: u16,
    /// Slot 1 right after the reset release, and once 0x50.
    s1: [u16; 2],
    rdy_ms: u32,
    /// g1gate 0x12 and core slot 24 at the start / end of the count window.
    a: [u16; 2],
    c: [u16; 2],
    /// Core slot 17, g1gate 0x19, 0x1A (at the window start).
    bus: [u16; 3],
    nwt: u8,
    wt: [u16; t::NWT],
    hw_wt: u16,
    /// IRQn high before, us to low, us to high (0xFFFF: never).
    irq: [u16; 3],
    hw_irq: u16,
    secnr: u16,
    err: u16,
    /// 0x02, faults | 0x0F, 0x13 .. 0x17, slot 0x80, 0x19 at the end.
    ctr: [u16; 9],
}

#[derive(Clone, Copy)]
struct Cmd {
    t: u32,
    tok: u16,
    tries: u8,
    /// Slots 4 (command | features), 5, 6, 7, 2.
    w: [u16; 5],
    /// The lower FIFO level seen last before the pops.
    lvl: u16,
    npk: u8,
    pk: [u16; 6],
    /// Pops whose two samples differed.
    pu: u8,
    lend: u16,
    s1: u16,
}

impl Cmd {
    const fn new() -> Self {
        Cmd { t: 0, tok: 0, tries: 0, w: [0; 5], lvl: 0, npk: 0, pk: [0; 6], pu: 0, lend: 0, s1: 0 }
    }
}

struct Res {
    ab: u8,
    tb: bool,
    done: u8,
    pre: [u16; t::NPRE],
    pre_n: u8,
    pre_bad: u8,
    pre_unst: u8,
    pre_h16: bool,
    st_on: u16,
    st_clr: u16,
    stage0: u16,
    seq0: u16,
    lv2_0: u16,
    flt0: u16,
    st_held: u16,
    g0: [[u16; t::NSNAP_W]; 2],
    g0_n: u8,
    epre_ok: bool,
    ep: Epre,
    nref: u8,
    refs: [[u16; t::NREF_W]; t::NREF],
    /// The core's slots 0, 1, 24, 26 last read in the service loop.
    core: [u16; 4],
    ncmd: u8,
    cmds: [Cmd; t::NCMD],
    nsrst: u8,
    srst_secnr: u16,
    /// End step 1: 0 not tried (stopped), 1 skipped (no AltStatus poll), 2
    /// BSY written and read twice, 3 BSY written, fewer reads.
    endb: u8,
    end_alt: u16,
    fin: [u16; t::NFIN6],
    fin_n: u8,
    werr: u8,
    wseen: u16,
    wslot: u8,
    wval: u16,
    /// DWT / tick origin of the tests; the last refresh (ms).
    org: u32,
    t_ref: u32,
    us: u32,
}

impl Res {
    const fn new() -> Self {
        Res {
            ab: t::AB_NONE,
            tb: false,
            done: 0,
            pre: [0; t::NPRE],
            pre_n: 0,
            pre_bad: 0,
            pre_unst: 0,
            pre_h16: false,
            st_on: 0,
            st_clr: 0,
            stage0: 0,
            seq0: 0,
            lv2_0: 0,
            flt0: 0,
            st_held: 0,
            g0: [[0; t::NSNAP_W]; 2],
            g0_n: 0,
            epre_ok: false,
            ep: Epre {
                st_run: 0,
                hw: 0,
                hw1: 0,
                id1: 0,
                s1: [0; 2],
                rdy_ms: 0,
                a: [0; 2],
                c: [0; 2],
                bus: [0; 3],
                nwt: 0,
                wt: [0; t::NWT],
                hw_wt: 0,
                irq: [0; 3],
                hw_irq: 0,
                secnr: 0,
                err: 0,
                ctr: [0; 9],
            },
            nref: 0,
            refs: [[0; t::NREF_W]; t::NREF],
            core: [0; 4],
            ncmd: 0,
            cmds: [Cmd::new(); t::NCMD],
            nsrst: 0,
            srst_secnr: 0,
            endb: 0,
            end_alt: 0,
            fin: [0; t::NFIN6],
            fin_n: 0,
            werr: t::WERR_NONE,
            wseen: 0,
            wslot: 0,
            wval: 0,
            org: 0,
            t_ref: 0,
            us: 0,
        }
    }
}

static mut RES: Res = Res::new();

fn res() -> &'static mut Res {
    unsafe { &mut *core::ptr::addr_of_mut!(RES) }
}

/// Run E (the measurement of `load_measure`). On return R14 has been
/// released first, then the core stopped (0xB2), PCK0, PA30 low, then
/// every other line.
pub fn tests(l: u8) -> u32 {
    let t0 = Instant::now();
    let r = res();
    MODE.store(t::MODE_WRAP, Relaxed);
    r.ab = run_tests(r, l);
    if r.ab == t::AB_UNST && r.wslot == 0 {
        r.wslot = UNST_SLOT.load(Relaxed);
    }
    s11::release_all();
    r.us = (Instant::now() - t0).as_micros() as u32;
    r.us
}

fn run_tests(r: &mut Res, l: u8) -> u8 {
    if TRIPPED.load(Relaxed) {
        return t::AB_TRIP;
    }
    if l != L_NSTATUS | L_CONF_DONE {
        return t::AB_LINES;
    }
    if !s11::all_touchable() {
        return t::AB_BOOT;
    }
    r.tb = tb::ensure(false).ok;
    r.org = s11::now(r.tb);
    s11::setup_lines(); #[cfg(not(feature = "ps-run6d"))] s11::pp_setup();

    if !s11::line_low(t::CORE_RST_PIN) || !s11::line_low(t::WRAP_PIN) {
        return t::AB_TRIP;
    }
    MODE.store(t::MODE_WRAP, Relaxed);
    cortex_m::asm::delay(C_SHORT);

    // The pre-H16 words (H16 stopped: no command can execute; the status
    // is checked to read 0 before every command address).
    for (i, &a) in t::PRE_ADDRS.iter().enumerate() {
        if a >= 0x40 {
            match read(t::W_ST) {
                Some((t::ST_PRE, true)) => {}
                Some(_) => {
                    r.pre_bad = r.pre_bad.saturating_add(1);
                    r.pre_h16 = true;
                    return t::AB_PRE;
                }
                None => return t::AB_TRIP,
            }
        }
        let Some((w, st)) = read(a) else { return t::AB_TRIP };
        r.pre[i] = w;
        r.pre_n = i as u8 + 1;
        if !st {
            r.pre_unst = r.pre_unst.saturating_add(1);
        }
        if Some(w) != t::pre_model(a) {
            r.pre_bad = r.pre_bad.saturating_add(1);
        }
    }
    if r.pre.iter().all(|&w| w == 0xFFFF) {
        return t::AB_DEAD;
    }
    if r.pre_unst != 0 {
        return t::AB_UNST;
    }
    if r.pre_bad != 0 {
        return t::AB_PRE;
    }
    r.done |= 1;
    if !s11::state_ok() {
        return s11::abort();
    }

    if !s11::pck0_on() {
        s11::pck0_off();
        return t::AB_PCK;
    }
    r.done |= 2;
    let out = run_e(r);

    // Every exit: R14 first (again: `fail` already did), then the wrapper
    // mode for 0xB2 (core_run off; H16 still runs so it executes), PCK0
    // off, the final words (reads below 0x40 only, combinational), PA30
    // low, then `release_all` in `tests`.
    s11::master_release();
    if s11::line_low(t::WRAP_PIN) {
        MODE.store(t::MODE_WRAP, Relaxed);
        cortex_m::asm::delay(C_MODE);
        let _ = cmd(t::C_RELEASE);
        cortex_m::asm::delay(C_SHORT);
    }
    s11::pck0_off();
    if MODE.load(Relaxed) == t::MODE_WRAP {
        for (k, &a) in t::FIN6.iter().enumerate() {
            let Ok(w) = wrd(a) else { break };
            r.fin[k] = w;
            r.fin_n = k as u8 + 1;
        }
    }
    let _ = s11::line_low(t::CORE_RST_PIN);
    match out {
        Ok(()) => t::AB_NONE,
        Err(ab) => ab,
    }
}

// ---- the bus, by mode ---------------------------------------------------------------------------

fn fail<T>(ab: u8) -> Result<T, u8> {
    s11::master_release();
    Err(ab)
}

fn check() -> Result<(), u8> {
    if s11::state_ok() {
        Ok(())
    } else {
        fail(s11::abort())
    }
}

/// Every access: allowed for the mode held, else R14 released and ab 54.
fn guard(acc: u8, a: u8) -> Result<(), u8> {
    if access_ok6(MODE.load(Relaxed), acc, a) {
        Ok(())
    } else {
        fail(t::AB_GUARD)
    }
}

/// A wrapper table read (two equal samples, up to 4 tries).
fn wrd(a: u8) -> Result<u16, u8> {
    guard(t::ACC_WRD, a)?;
    for _ in 0..4 {
        let (w, st) = read(a).ok_or(t::AB_TRIP)?;
        if st {
            return Ok(w);
        }
        UNST.fetch_add(1, Relaxed);
    }
    UNST_SLOT.store(a | 0x80, Relaxed);
    fail(t::AB_UNST)
}

/// A live wrapper read (G1 levels, host counters): the DC bus moves under
/// it, so only the bits in `m` must agree across two reads (m = 0: one
/// value taken as is).
fn wlive(a: u8, m: u16) -> Result<u16, u8> {
    guard(t::ACC_WRD, a)?;
    let mut p = read(a).ok_or(t::AB_TRIP)?.0;
    for _ in 0..4 {
        let w = read(a).ok_or(t::AB_TRIP)?.0;
        if (w ^ p) & m == 0 {
            return Ok(w);
        }
        UNST.fetch_add(1, Relaxed);
        p = w;
    }
    UNST_SLOT.store(a | 0x80, Relaxed);
    fail(t::AB_UNST)
}

/// A wrapper command read. Only [`t::cmd_allowed6`].
fn cmd(a: u8) -> Result<(), u8> {
    guard(t::ACC_CMD, a)?;
    read(a).ok_or(t::AB_TRIP)?;
    Ok(())
}

/// A core register read (never slot 9).
fn crd(a: u8) -> Result<u16, u8> {
    guard(t::ACC_CRD, a)?;
    for _ in 0..4 {
        let (w, st) = s11::read_core(a).ok_or(t::AB_TRIP)?;
        if st {
            return Ok(w);
        }
        UNST.fetch_add(1, Relaxed);
    }
    UNST_SLOT.store(a, Relaxed);
    fail(t::AB_UNST)
}

/// The one popping read (slot 9): one read, never repeated.
fn cpop() -> Result<(u16, bool), u8> {
    guard(t::ACC_POP, t::SL_FIFO)?;
    s11::read_core(t::SL_FIFO).ok_or(t::AB_TRIP)
}

/// A core register write (`epre`: the slot-4 test).
fn cwr(r: &mut Res, a: u8, v: u16, epre: bool) -> Result<(), u8> {
    guard(if epre { t::ACC_CWR_EPRE } else { t::ACC_CWR }, a)?;
    if !wv_ok(a, v) {
        return fail(t::AB_GUARD);
    }
    let (k, seen) = match s11::write(a, v) {
        Ok(()) => return Ok(()),
        Err(s11::WrErr::Trip) => return fail(t::AB_TRIP),
        Err(s11::WrErr::Busy) => (t::WERR_BUSY, 0),
        Err(s11::WrErr::Driven(d)) => (t::WERR_DRIVEN, d),
        Err(s11::WrErr::Settle(d)) => (t::WERR_SETTLE, d),
    };
    r.werr = k;
    r.wseen = seen;
    r.wslot = a;
    r.wval = v;
    fail(t::AB_WPATH)
}

/// Wrapper mode (PA26 low), then 0x00 / 0x01 must read the ID / version.
fn to_wrap() -> Result<(), u8> {
    if !s11::line_low(t::WRAP_PIN) {
        return fail(t::AB_TRIP);
    }
    MODE.store(t::MODE_WRAP, Relaxed);
    cortex_m::asm::delay(C_MODE);
    if wrd(t::W_ID)? != t::ID_WORD || wrd(t::W_VER)? != t::VERSION {
        return fail(t::AB_MODE);
    }
    Ok(())
}

/// Core mode (PA26 released), then slot 12 must read 0xC0DE.
fn to_core() -> Result<(), u8> {
    s11::line_release(t::WRAP_PIN);
    MODE.store(t::MODE_CORE, Relaxed);
    cortex_m::asm::delay(C_MODE);
    if crd(t::SL_ID)? != t::CORE_ID {
        return fail(t::AB_MODE);
    }
    Ok(())
}

fn ms(r: &Res) -> u32 {
    s11::now(r.tb).wrapping_sub(r.org) / MCK_MS
}

fn wait(r: &Res, n: u32) -> Result<(), u8> {
    match s11::wait_ms(r.tb, n) {
        Ok(()) => Ok(()),
        Err(ab) => fail(ab),
    }
}

fn snap(w: &mut [u16; t::NSNAP_W]) -> Result<(), u8> {
    for (k, &a) in t::SNAP.iter().enumerate() {
        w[k] = wrd(a)?;
    }
    Ok(())
}

// ---- set-up and G0 (Run B / C) ------------------------------------------------------------------

#[cfg_attr(any(feature = "ps-run6d", feature = "ps-run6b"), allow(unreachable_code))] fn run_e(r: &mut Res) -> Result<(), u8> {
    let dwt = r.tb;
    let c0 = s11::now(dwt);
    loop {
        let st = wrd(t::W_ST)?;
        r.st_on = st;
        if st == t::ST_IDLE {
            break;
        }
        if s11::now(dwt).wrapping_sub(c0) > t::ALIVE_WAIT_MS * MCK_MS {
            return fail(t::AB_STATUS);
        }
        check()?;
        cortex_m::asm::delay(s11::cyc(100_000));
    }
    cmd(t::C_CLEAR)?;
    cortex_m::asm::delay(C_SHORT);
    r.st_clr = wrd(t::W_ST)?;
    r.stage0 = wrd(t::W_STAGE)?;
    r.seq0 = wrd(t::W_SEQ)?;
    r.lv2_0 = wrd(t::W_LV2)?;
    r.flt0 = wrd(t::W_FAULT_LO)? | wrd(t::W_FAULT_HI)? | wrd(t::W_F0)?;
    if r.st_clr != t::ST_IDLE
        || r.stage0 != t::STAGE_RESET
        || r.seq0 != 0
        || r.lv2_0 & t::LV2_MASK != t::LV2_IDLE
        || r.flt0 != 0
    {
        return fail(t::AB_STATUS);
    }
    r.done |= 4;
    check()?;

    if !s11::line_low(t::MASTER_PIN) {
        return fail(t::AB_TRIP);
    }
    cortex_m::asm::delay(C_MASTER);
    r.st_held = wrd(t::W_ST)?;
    if r.st_held != t::ST_HELD {
        return fail(t::AB_STATUS);
    }

    // G0: passive baseline (DATA[15:8] floats: not judged, as Run C).
    snap(&mut r.g0[0])?;
    r.g0_n = 1;
    quiet(&r.g0[0])?;
    let g0 = ms(r);
    while ms(r).wrapping_sub(g0) < t::G0_MS {
        wait(r, t::WATCH_MS)?;
        if let Some(ab) = t::health(wrd(t::W_ST)?) {
            return fail(ab);
        }
    }
    snap(&mut r.g0[1])?;
    r.g0_n = 2;
    let g = &r.g0[1];
    quiet(g)?;
    if g[t::SN_ALT] == r.g0[0][t::SN_ALT] || g[t::SN_RDO] != 0 || g[t::SN_WR] != 0 || g[t::SN_DMACK] != 0 {
        return fail(t::AB_POLL);
    }
    if g[7] != 0 {
        return fail(t::AB_STATUS);
    }
    r.done |= 8;
    #[cfg(feature = "ps-run6d")] return diag::run(r); // ps-run6d: the write-path diagnostic instead of E-pre / E0a
    #[cfg(feature = "ps-run6e")] e0b::e2::init(); // the drive state from the variant, before SECNR is written
    epre(r)?;
    r.epre_ok = true;
    r.done |= t::DONE_EPRE;
    #[cfg(feature = "ps-run6b")] return e0b::run(r); e0a(r)
}

/// No DC_RSTn fall, no INTRQ rise, no mismatch, DATA[7:0] and the non-DATA
/// balls at rest.
fn quiet(w: &[u16; t::NSNAP_W]) -> Result<(), u8> {
    if w[t::SN_RST] != 0 {
        return fail(t::AB_RST);
    }
    if w[t::SN_INTRQ] != 0 {
        return fail(t::AB_INTRQ);
    }
    if w[t::SN_MIS] != 0 {
        return fail(t::AB_MISMATCH);
    }
    if !t::rest_ok(w[t::SN_LV0], w[t::SN_LV1], true) {
        return fail(t::AB_LEVEL);
    }
    Ok(())
}

// ---- E-pre ------------------------------------------------------------------------------------------

fn epre(r: &mut Res) -> Result<(), u8> {
    check()?;
    cmd(t::C_CLEAR)?;
    cortex_m::asm::delay(C_SHORT);
    cmd(t::C_CORE_ON)?;
    cortex_m::asm::delay(C_SHORT);
    r.ep.st_run = wrd(t::W_ST)?;
    if let Some(ab) = t::health6(r.ep.st_run, t::ST_RUN) {
        return fail(ab);
    }
    // The core out of reset (it needs core_run and MCU_RSTn high).
    s11::line_release(t::CORE_RST_PIN);
    let t_rel = ms(r);
    wait(r, t::CORE_RST_WAIT_MS)?;
    // The count window opens (g1gate side, then the core side).
    r.ep.a[0] = wrd(t::W_ALT)?;
    r.ep.bus[1] = wrd(t::W_LV1)?;
    r.ep.bus[2] = wrd(t::W_LV2)?;
    // DMACKn must be high (a stuck-low A8 would let the core drive DATA
    // on reads without CS once group 4 is on).
    if !t::dmackn_high(r.ep.bus[1]) {
        return fail(t::AB_DMACK);
    }
    to_core()?;
    r.ep.c[0] = crd(t::SL_HOSTRD)?;
    let t_c0 = ms(r);
    r.ep.s1[0] = crd(t::SL_STATUS)?;
    r.ep.bus[0] = crd(t::SL_BUS)?;
    r.ep.hw = crd(t::SL_HW)?;
    r.ep.hw1 = crd(t::DEV1)?;
    r.ep.id1 = crd(t::DEV1_ID)?;
    if r.ep.id1 != t::CORE_ID || r.ep.hw & t::HW_DEV_ID != 0 || r.ep.hw & t::HW_ACK_BY_SEQ == 0 || r.ep.hw1 & t::HW_DEV_ID == 0
    {
        return fail(t::AB_CORE);
    }

    ev::ready(r, t_rel)?; // the core's post-reset BSY over first; then the write path: slot 4, every word read back
    for (k, &v) in t::WTEST.iter().enumerate() {
        let fr0 = cfree()?; cwr(r, t::SL_CMD, v, true)?;
        let b = crd(t::SL_CMD)?;
        r.ep.wt[k] = b;
        r.ep.nwt = k as u8 + 1;
        if b != v {
            if ev::mismatch(fr0).is_err() || !ev::retry(r, k, v)? { return fail(t::AB_WTEST); } // evidence best-effort; a lone glitch retried (PF r6 rt)
        }
    }
    #[cfg(feature = "ps-run6g")]
    g::fast_init();
    r.ep.hw_wt = crd(t::SL_HW)?;
    if r.ep.hw_wt & t::HW_CMD_PEND != 0 {
        return fail(t::AB_WTEST);
    }

    // MCU_IRQn follows COMMAND_PEND (plain form; the host sees nothing).
    let irq0 = s11::irq_high();
    r.ep.irq = [irq0 as u16, 0xFFFF, 0xFFFF];
    cwr(r, t::SL_HW, t::IRQ_TEST_ON, true)?;
    for us in 0..=t::IRQ_WAIT_US {
        if !s11::irq_high() {
            r.ep.irq[1] = us as u16;
            break;
        }
        cortex_m::asm::delay(C_US);
    }
    cwr(r, t::SL_HW, t::IRQ_TEST_OFF, true)?;
    for us in 0..=t::IRQ_WAIT_US {
        if s11::irq_high() {
            r.ep.irq[2] = us as u16;
            break;
        }
        cortex_m::asm::delay(C_US);
    }
    r.ep.hw_irq = crd(t::SL_HW)?;
    if !irq0 || r.ep.irq[1] == 0xFFFF || r.ep.irq[2] == 0xFFFF || r.ep.hw_irq & t::HW_CMD_PEND != 0 {
        return fail(t::AB_IRQ);
    }

    // SECNR (NO DISC; E2: the variant's disc, ready) and ERROR 0.
    cwr(r, t::SL_SECNR, secnr6(), true)?;
    r.ep.secnr = crd(t::SL_SECNR)?;
    cwr(r, t::SL_ERROR, 0, true)?; // ACC_CWR_EPRE: slot 3 is no E0a write (ACC_CWR stopped here with ab 54)
    r.ep.err = crd(t::SL_ERROR)?;
    if r.ep.secnr != secnr6() || r.ep.err != 0 {
        return fail(t::AB_WTEST);
    }

    // The post-reset counter: 0x80 -> 0x50.
    loop {
        let s1 = crd(t::SL_STATUS)?;
        r.ep.s1[1] = s1;
        r.ep.rdy_ms = ms(r).wrapping_sub(t_rel);
        if s1 == t::ST_CORE_READY {
            break;
        }
        if r.ep.rdy_ms > t::READY_WAIT_MS {
            return fail(t::AB_CORE);
        }
        wait(r, 1)?;
    }
    // The count window closes (core side, then g1gate side).
    while ms(r).wrapping_sub(t_c0) < t::ALT_WIN_MS {
        wait(r, t::WATCH_MS)?;
    }
    r.ep.c[1] = crd(t::SL_HOSTRD)?; ev::end()?;
    r.ep.ctr[7] = crd(t::DEV1)?;
    if r.ep.ctr[7] & t::HW_CMD_PEND != 0 {
        return fail(t::AB_DEV1);
    }
    to_wrap()?;
    r.ep.a[1] = wrd(t::W_ALT)?;
    let da = r.ep.a[1].wrapping_sub(r.ep.a[0]);
    let (c0, c1) = (r.ep.c[0] >> 8, r.ep.c[1] >> 8);
    if da == 0 {
        return fail(t::AB_POLL);
    }
    if c1 >= 0xFF || c1 < c0 || !t::alt_agree(da, c1 - c0) {
        return fail(t::AB_ALTCNT);
    }

    // The wrapper words: healthy, nothing but AltStatus reads so far.
    let st = wrd(t::W_ST)?;
    r.ep.ctr[0] = st;
    r.ep.ctr[1] = wrd(t::W_FAULT_LO)? | wrd(t::W_FAULT_HI)? | wrd(t::W_MIS)?;
    for k in 0..5 {
        r.ep.ctr[2 + k] = wrd(t::W_RDO + k as u8)?;
    }
    r.ep.ctr[8] = wrd(t::W_LV1)?;
    if let Some(ab) = t::health6(st, t::ST_RUN) {
        return fail(ab);
    }
    let c = r.ep.ctr;
    if c[1] != 0 {
        return fail(t::AB_FAULT6);
    }
    if c[5] != 0 {
        return fail(t::AB_RSTFALL);
    }
    if c[4] != 0 || !t::dmackn_high(c[8]) {
        return fail(t::AB_DMACK);
    }
    if c[6] != 0 {
        return fail(t::AB_INTRQ);
    }
    if c[2] != 0 || c[3] != 0 {
        return fail(t::AB_POLL);
    }
    // Fresh counters and captures for E0a.
    cmd(t::C_CLEAR)?;
    cortex_m::asm::delay(C_SHORT);
    Ok(())
}

// ---- E0a --------------------------------------------------------------------------------------------

/// One refresh in wrapper mode (`first`: the group's own enable):
/// health, faults, counters, the group command, 0x1A, a record.
fn refresh(r: &mut Res, first: bool) -> Result<(), u8> {
    let now = ms(r);
    if !first && t::refresh_late(now, r.t_ref) {
        return fail(t::AB_REFRESH);
    }
    check()?;
    let st = wrd(t::W_ST)?;
    // ps-run6h: the DC_RSTn fall count (0x16) first, then the status with
    // B3's reset rule (run6h::health_h: the sticky fall bit and RSTn low
    // excused within the fall limit / grace).
    #[cfg(feature = "ps-run6h")]
    let rst = rstn::seen(wlive(t::W_RST, 0)?, now);
    #[cfg(feature = "ps-run6h")]
    let hl = psload::run6h::health_h(st, t::ST_RUN, rst != rstn::TOO_MANY, rstn::grace(now));
    #[cfg(not(feature = "ps-run6h"))]
    let hl = t::health6(st, t::ST_RUN);
    if let Some(ab) = hl {
        return fail(ab);
    }
    let flt = wrd(t::W_FAULT_LO)? | wrd(t::W_FAULT_HI)?;
    let mis = wrd(t::W_MIS)?;
    if flt != 0 || mis != 0 {
        return fail(t::AB_FAULT6);
    }
    let mut w = [0u16; t::NREF_W];
    w[0] = now as u16;
    w[1] = st;
    for k in 0..6 {
        w[2 + k] = wlive(t::W_ALT + k as u8, 0)?;
    }
    w[8] = wlive(t::W_VALID_LO, 0)?;
    w[9] = wlive(t::W_VALID_HI, 0)?;
    w[10] = wrd(t::W_LV2)?;
    w[11..15].copy_from_slice(&r.core);
    // only DMACKn (15) and the INTRQ pad (0) are judged
    w[15] = wlive(t::W_LV1, lv1_mask())?;
    // DC_RSTn, DMACK (falls, or DMACKn low: a stuck A8 would let the core
    // drive DATA on CS-less reads), INTRQ: the record is kept, then stop.
    #[cfg(feature = "ps-run6h")]
    #[cfg(feature = "ps-run6h")]
    let rst2 = rstn::seen(w[6], now);
    #[cfg(feature = "ps-run6h")]
    let rst_bad = rst == rstn::TOO_MANY || rst2 == rstn::TOO_MANY;
    #[cfg(not(feature = "ps-run6h"))]
    let rst_bad = w[6] != 0;
    let bad = if rst_bad {
        t::AB_RSTFALL
    } else if dmack_bad(w[5], w[15]) {
        t::AB_DMACK
    } else if w[7] > intrq_ok() || intrq_pad_high(w[15]) {
        t::AB_INTRQ
    } else {
        dmarq_ab(w[15])
    };
    if bad != t::AB_NONE {
        push_ref(r, &w);
        return fail(bad);
    }
    for &c in GRP_CMDS6.iter() {
        cmd(c)?;
    }
    // E3: group 2 (DMARQ) only in the data phase.
    // ps-run6h: not right after a DC_RSTn fall (the read in progress ends
    // at once, RES_HOST, with DMA mode off).
    #[cfg(feature = "ps-run6h")]
    let dmarq = dphase() && rst == rstn::OK && rst2 == rstn::OK;
    #[cfg(all(feature = "ps-run6g", not(feature = "ps-run6h")))]
    let dmarq = dphase();
    #[cfg(feature = "ps-run6g")]
    if dmarq {
        cmd(psload::run6g::C_DMARQ_ON)?;
    }
    let t_cmd = ms(r);
    cortex_m::asm::delay(C_SHORT);
    let lv2 = wrd(t::W_LV2)?;
    w[0] = t_cmd as u16;
    w[10] = lv2;
    push_ref(r, &w);
    // ps-run6h: right after a DC_RSTn fall the groups may be off until the
    // Dreamcast lets RSTn go (g1gate drops them; this refresh re-armed
    // them): not a stop within `RSTN_GRACE_MS`.
    #[cfg(feature = "ps-run6h")]
    let grp_bad = !grp_ok(lv2) && !rstn::grace(now);
    #[cfg(not(feature = "ps-run6h"))]
    let grp_bad = !grp_ok(lv2);
    if grp_bad {
        return fail(t::AB_REFRESH);
    }
    r.t_ref = t_cmd;
    Ok(())
}

#[cfg(not(feature = "ps-run6h"))]
fn push_ref(r: &mut Res, w: &[u16; t::NREF_W]) {
    let k = r.nref as usize;
    if k < t::NREF {
        r.refs[k] = *w;
        r.nref += 1;
    }
}
/// ps-run6h: the refresh records are a ring (the last `NREF`; a 120 s run
/// makes ~240); `rstn::NREF_TOT` counts them all.
#[cfg(feature = "ps-run6h")]
fn push_ref(r: &mut Res, w: &[u16; t::NREF_W]) {
    let n = rstn::NREF_TOT.fetch_add(1, Relaxed);
    r.refs[n as usize % t::NREF] = *w;
    r.nref = (n + 1).min(t::NREF as u32) as u8;
}
/// ps-run6h: the record `back` refreshes ago (0 = the last) in the ring.
#[cfg(feature = "ps-run6h")]
fn ref_back(r: &Res, back: usize) -> &[u16; t::NREF_W] {
    let n = rstn::NREF_TOT.load(Relaxed) as usize;
    &r.refs[(n - 1 - back) % t::NREF]
}

/// ps-run6h: DC_RSTn falls (g1gate 0x16, since E-pre's clear) the run rides
/// through: up to `run6h::NRSTN_MAX`, each re-armed by the refresh that
/// sees it (the core's own reset shows as RESET_SEEN: `srst`).
#[cfg(feature = "ps-run6h")]
pub(super) mod rstn {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use psload::run6h as h;
    pub static NREF_TOT: AtomicU32 = AtomicU32::new(0);
    static OK_N: AtomicU32 = AtomicU32::new(0);
    static T_FALL: AtomicU32 = AtomicU32::new(u32::MAX);
    pub const OK: u8 = 0;
    pub const NEW: u8 = 1;
    pub const TOO_MANY: u8 = 2;
    /// The fall count `n` at a refresh at `now` (ms): OK (no new fall), NEW
    /// (counted, the grace starts), TOO_MANY (past `NRSTN_MAX`).
    pub fn seen(n: u16, now: u32) -> u8 {
        let ok = OK_N.load(Relaxed);
        if n as u32 > ok {
            if n > h::NRSTN_MAX {
                return TOO_MANY;
            }
            OK_N.store(n as u32, Relaxed);
            T_FALL.store(now, Relaxed);
            return NEW;
        }
        OK
    }
    /// Within the grace after the last fall.
    pub fn grace(now: u32) -> bool {
        let t = T_FALL.load(Relaxed);
        t != u32::MAX && now.wrapping_sub(t) < h::RSTN_GRACE_MS
    }
    pub fn count() -> u32 {
        OK_N.load(Relaxed)
    }
}

fn e0a(r: &mut Res) -> Result<(), u8> {
    refresh(r, true)?;
    r.done |= t::DONE_GRP;
    to_core()?;
    let obs = t::obs_ms(super::variant());
    let t0 = ms(r);
    let mut t_cmd0 = 0u32;
    let mut seq_last = 0xFFu8;
    loop {
        cortex_m::asm::delay(C_SERVICE);
        check()?;
        let hw = crd(t::SL_HW)?;
        let s1 = crd(t::SL_STATUS)?;
        r.core[0] = hw;
        r.core[1] = s1;
        if crd(t::DEV1)? & t::HW_CMD_PEND != 0 {
            return fail(t::AB_DEV1);
        }
        if hw & t::HW_RESET_SEEN != 0 {
            srst(r)?;
        }
        let seq = t::cmd_seq(hw); ev::e0a_secnr()?; // SECNR lost without RESET_SEEN = core reset: ab 56
        if hw & t::HW_CMD_PEND != 0 && seq != seq_last && (r.ncmd as usize) < t::NCMD {
            seq_last = seq;
            if r.ncmd == 0 {
                t_cmd0 = ms(r);
            }
            take(r, hw)?;
            r.done |= t::DONE_CMD;
        }
        let now = ms(r);
        if t::refresh_due(now, r.t_ref) {
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            to_wrap()?;
            refresh(r, false)?;
            to_core()?;
        }
        let now = ms(r);
        if (r.ncmd > 0 && now.wrapping_sub(t_cmd0) >= obs) || now.wrapping_sub(t0) >= t::E0A_MS {
            break;
        }
    }
    r.done |= t::DONE_E0A;
    end_bsy(r)
}

/// RESET_SEEN (SRST or RSTn): wait for IN_RESET to end, write SECNR again
/// (the reset reloads LBA_LOW 0x81 = "GD-ROM, ready"), clear RESET_SEEN.
fn srst(r: &mut Res) -> Result<(), u8> {
    r.nsrst = r.nsrst.saturating_add(1);
    let c0 = ms(r);
    let mut hw = crd(t::SL_HW)?;
    // ps-run6h: the Dreamcast may hold its reset for longer (a DC_RSTn
    // fall): up to SRST_WAIT_H_MS, refreshing when due.
    #[cfg(feature = "ps-run6h")]
    let lim = psload::run6h::SRST_WAIT_H_MS;
    #[cfg(not(feature = "ps-run6h"))]
    let lim = t::SRST_WAIT_MS;
    while hw & t::HW_IN_RESET != 0 {
        if ms(r).wrapping_sub(c0) > lim {
            return fail(t::AB_SECNR);
        }
        cortex_m::asm::delay(C_SERVICE);
        check()?;
        #[cfg(feature = "ps-run6h")]
        if t::refresh_due(ms(r), r.t_ref) {
            r.core[2] = crd(t::SL_HOSTRD)?;
            r.core[3] = crd(t::SL_DEVCTL)?;
            to_wrap()?;
            refresh(r, false)?;
            to_core()?;
        }
        hw = crd(t::SL_HW)?;
    }
    cwr(r, t::SL_SECNR, secnr6(), false)?;
    r.srst_secnr = crd(t::SL_SECNR)?;
    if r.srst_secnr != secnr6() {
        return fail(t::AB_SECNR);
    }
    let hw = crd(t::SL_HW)?;
    cwr(r, t::SL_HW, t::clear_reset_seen_word(hw), false)?;
    if crd(t::SL_HW)? & t::HW_RESET_SEEN != 0 {
        return fail(t::AB_SECNR);
    }
    Ok(())
}

/// Two reads of the write-FIFO level: (lower, higher).
fn lvl2() -> Result<(u16, u16), u8> {
    let (a, b) = (crd(t::SL_WLVL)?, crd(t::SL_WLVL)?);
    Ok(if a < b { (a, b) } else { (b, a) })
}

/// A new command: its registers with the number read on both sides
/// (`ide.rs` `take_command`); if PACKET, its 6 words. Nothing answered.
fn take(r: &mut Res, hw: u16) -> Result<(), u8> {
    let k = r.ncmd as usize;
    r.ncmd += 1;
    let tm = ms(r);
    let mut tok = hw & t::HW_TOKEN;
    let mut w = [0u16; 5];
    let mut tries = 0u8;
    loop {
        for (i, &a) in [t::SL_CMD, t::SL_IRR, t::SL_SECNR, t::SL_LBAH, t::SL_DEVICE].iter().enumerate() {
            w[i] = crd(a)?;
        }
        tries += 1;
        let again = crd(t::SL_HW)? & t::HW_TOKEN;
        if again == tok || tries >= 4 {
            tok = again;
            break;
        }
        tok = again;
    }
    {
        let c = &mut r.cmds[k];
        c.t = tm;
        c.tok = tok;
        c.tries = tries;
        c.w = w;
    }
    if w[0] & 0xFF != t::PACKET as u16 {
        return Ok(());
    }
    let c0 = ms(r);
    loop {
        let (lo, hi) = lvl2()?;
        r.cmds[k].lvl = lo;
        if hi > t::PKT_WORDS {
            return fail(t::AB_PKT);
        }
        if lo == t::PKT_WORDS {
            break;
        }
        if ms(r).wrapping_sub(c0) > t::PKT_WAIT_MS {
            return fail(t::AB_PKT);
        }
        cortex_m::asm::delay(s11::cyc(100_000));
        check()?;
    }
    for i in 0..t::PKT_WORDS {
        let (lo, hi) = lvl2()?;
        if !t::pop_ok(lo, hi, t::PKT_WORDS - i) {
            return fail(t::AB_PKT);
        }
        let (v, st) = cpop()?;
        let c = &mut r.cmds[k];
        c.pk[i as usize] = v;
        c.npk = i as u8 + 1;
        if !st {
            c.pu |= 1 << i;
        }
    }
    let (_, hi) = lvl2()?;
    r.cmds[k].lend = hi;
    r.cmds[k].s1 = crd(t::SL_STATUS)?;
    if hi != 0 {
        return fail(t::AB_PKT);
    }
    Ok(())
}

/// The end of a run that did not stop: if the BIOS still polls AltStatus
/// (the last refresh saw new reads), STATUS = 0x80 (BSY, no INTRQ) and two
/// AltStatus reads, so DATA[7:0] keeps BSY after the group is gone.
fn end_bsy(r: &mut Res) -> Result<(), u8> {
    let n = r.nref as usize;
    #[cfg(not(feature = "ps-run6h"))]
    let polling = n >= 2 && r.refs[n - 1][2] != r.refs[n - 2][2];
    #[cfg(feature = "ps-run6h")]
    let polling = n >= 2 && ref_back(r, 0)[2] != ref_back(r, 1)[2];
    if !polling {
        r.endb = 1;
        return Ok(());
    }
    // The group must still be on for the two reads.
    if ms(r).wrapping_sub(r.t_ref) + t::END_ALT_MS > t::REFRESH_MAX_MS {
        to_wrap()?;
        refresh(r, false)?;
        to_core()?;
    }
    cwr(r, t::SL_STATUS, t::END_BSY, false)?;
    to_wrap()?;
    let a0 = wlive(t::W_ALT, 0)?;
    let c0 = ms(r);
    r.endb = 3;
    loop {
        r.end_alt = wlive(t::W_ALT, 0)?.wrapping_sub(a0);
        if r.end_alt >= t::END_NALT {
            r.endb = 2;
            break;
        }
        if ms(r).wrapping_sub(c0) > t::END_ALT_MS {
            break;
        }
        wait(r, 1)?;
    }
    Ok(())
}

// ---- the log ----------------------------------------------------------------------------------------

/// `PF r6 cfg`, `PF r4 pre / init / g0` (Run B's format), `PF r6 epre /
/// wt / ref / cmd / end / fin / tests`.
pub fn log_results() {
    let r = res();
    let gap = || cortex_m::asm::delay(C_LOG_GAP);
    info!(
        "PF r6 cfg stage={=u8} run_ms={=u32} ref_ms={=u32} ref_max={=u32} e0a_ms={=u32} obs_ms={=u32} nwt={=u8} secnr=0x{=u16:04x} grp=0x{=u16:04x} var=0x{=u32:08x}",
        STG,
        t::RUN6_MS,
        t::REFRESH_MS,
        t::REFRESH_MAX_MS,
        t::E0A_MS,
        t::obs_ms(super::variant()),
        t::NWT as u8,
        secnr_cfg(),
        t::grp_want(STG),
        super::variant()
    );
    info!(
        "PF r4 pre n={=u8} bad={=u8} unst={=u8} h16={=bool} w={=[?]}",
        r.pre_n,
        r.pre_bad,
        r.pre_unst,
        r.pre_h16,
        &r.pre[..r.pre_n as usize]
    );
    if r.done & 2 != 0 {
        info!(
            "PF r4 init st_on=0x{=u16:04x} st_clr=0x{=u16:04x} stage=0x{=u16:04x} seq=0x{=u16:04x} lv2=0x{=u16:04x} flt=0x{=u16:04x} held=0x{=u16:04x}",
            r.st_on,
            r.st_clr,
            r.stage0,
            r.seq0,
            r.lv2_0,
            r.flt0,
            r.st_held
        );
    }
    if r.g0_n == 2 {
        info!("PF r4 g0 a={=[?]} b={=[?]}", &r.g0[0][..], &r.g0[1][..]);
    }
    gap();
    if r.done & 8 != 0 {
        let e = &r.ep;
        info!(
            "PF r6 epre ok={=bool} st=0x{=u16:04x} hw=0x{=u16:04x} hw1=0x{=u16:04x} id1=0x{=u16:04x} s1={=[?]} rdy_ms={=u32} a={=[?]} c={=[?]} bus={=[?]} nwt={=u8} hwwt=0x{=u16:04x} irq={=[?]} hwirq=0x{=u16:04x} secnr=0x{=u16:04x} err=0x{=u16:04x} ctr={=[?]}",
            r.epre_ok,
            e.st_run,
            e.hw,
            e.hw1,
            e.id1,
            &e.s1[..],
            e.rdy_ms,
            &e.a[..],
            &e.c[..],
            &e.bus[..],
            e.nwt,
            e.hw_wt,
            &e.irq[..],
            e.hw_irq,
            e.secnr,
            e.err,
            &e.ctr[..]
        );
        info!("PF r6 wt w={=[?]}", &e.wt[..e.nwt as usize]); #[cfg(not(feature = "ps-run6d"))] ev::log();
        gap();
    }
    #[cfg(not(feature = "ps-run6h"))]
    for k in 0..r.nref as usize {
        info!("PF r6 ref k={=u8} w={=[?]}", k as u8, &r.refs[k][..]);
        gap();
    }
    // ps-run6h: the ring, oldest first, `k` = the refresh's own number.
    #[cfg(feature = "ps-run6h")]
    {
        let tot = rstn::NREF_TOT.load(Relaxed) as usize;
        let n = r.nref as usize;
        for i in 0..n {
            let k = tot - n + i;
            info!("PF r6 ref k={=u32} w={=[?]}", k as u32, &r.refs[k % t::NREF][..]);
            gap();
        }
        info!("PF b3 refs tot={=u32} kept={=u8} rstn={=u32}", tot as u32, n as u8, rstn::count());
    }
    // E0a's records (ps-run6g, flash: E0b's loop takes every command, so
    // there are none).
    #[cfg(not(feature = "ps-run6g"))]
    for k in 0..r.ncmd as usize {
        let c = &r.cmds[k];
        info!(
            "PF r6 cmd k={=u8} t={=u32} tok=0x{=u16:04x} tries={=u8} w={=[?]} lvl={=u16} pk={=[?]} pu=0x{=u8:02x} lend={=u16} s1=0x{=u16:04x}",
            k as u8,
            c.t,
            c.tok,
            c.tries,
            &c.w[..],
            c.lvl,
            &c.pk[..c.npk as usize],
            c.pu,
            c.lend,
            c.s1
        );
        gap();
    } #[cfg(feature = "ps-run6d")] diag::log(); #[cfg(feature = "ps-run6b")] e0b::log();
    info!(
        "PF r6 end endb={=u8} alt={=u16} srst={=u8} secnr=0x{=u16:04x} core={=[?]}",
        r.endb,
        r.end_alt,
        r.nsrst,
        r.srst_secnr,
        &r.core[..]
    );
    info!("PF r6 fin n={=u8} w={=[?]}", r.fin_n, &r.fin[..r.fin_n as usize]);
    info!(
        "PF r6 tests ab={=u8} done={=u8} stage={=u8} ncmd={=u8} nref={=u8} werr={=u8} wslot={=u8} wval=0x{=u16:04x} wseen=0x{=u16:04x} mode={=u8} unst={=u32} tb={=bool} us={=u32} restored={=bool}",
        r.ab,
        r.done,
        STG,
        r.ncmd,
        r.nref,
        r.werr,
        r.wslot,
        r.wval,
        r.wseen,
        MODE.load(Relaxed),
        UNST.load(Relaxed),
        r.tb,
        r.us,
        s11::all_restored()
    );
}

// ---- ps-run6d: the write-path diagnostic -------------------------------------------------------------

/// `ps-run6d` (`psload::run6::DPASSES`): E-pre's preamble (as [`epre`]: core
/// out of reset, DMACKn, core mode, ID / DEV_ID / CMD_SEQ), the three write
/// passes on slot 4 (every word, no stop at a mismatch: slot 4 and the
/// free-running slot 14 read before and after, the D lines sampled four
/// times), then E-pre's IRQn / SECNR / ERROR / 0x50 steps recorded without
/// stopping, wrapper mode and its words, the normal end. No group command
/// is ever read on this path, so the core drives nothing on the Dreamcast
/// bus.
#[cfg(feature = "ps-run6d")]
mod diag {
    use super::*;

    #[derive(Clone, Copy)]
    struct Diag {
        pub n: u8,
        pub w: [[u16; t::DREC_W]; t::NDW],
        /// Slot 0, slot 1 right after the passes.
        pub hw: u16,
        pub s1: u16,
        /// Slot 1 at the end of the ready wait, and ms since the reset
        /// release (u32::MAX: not 0x50 within `DREADY_WAIT_MS`).
        pub s1r: u16,
        pub rdy_ms: u32,
        pub irq: [u16; 3],
        pub hw_irq: u16,
        pub secnr: u16,
        pub err: u16,
        /// The wrapper words at the end, as `Epre::ctr`.
        pub ctr: [u16; 9],
        /// Bit 0 passes done, 1 IRQn test, 2 SECNR / ERROR, 3 ready wait,
        /// 4 wrapper words read.
        pub st: u8,
    }

    impl Diag {
        const fn new() -> Self {
            Diag {
                n: 0,
                w: [[0; t::DREC_W]; t::NDW],
                hw: 0,
                s1: 0,
                s1r: 0,
                rdy_ms: 0,
                irq: [0; 3],
                hw_irq: 0,
                secnr: 0,
                err: 0,
                ctr: [0; 9],
                st: 0,
            }
        }
    }

    /// A core read that never stops on an unstable word: (last word, stable).
    fn crd_d(a: u8) -> Result<(u16, bool), u8> {
        guard(t::ACC_CRD, a)?;
        let mut last = (0, false);
        for _ in 0..4 {
            last = s11::read_core(a).ok_or(t::AB_TRIP)?;
            if last.1 {
                return Ok(last);
            }
            UNST.fetch_add(1, Relaxed);
        }
        Ok(last)
    }

    /// A slot-4 write that records Driven / Settle (nothing strobed then)
    /// instead of stopping; Trip / Busy stop the run.
    fn cwr_d(v: u16, cs: u32, cn: u32, s: &mut [u16; 4]) -> Result<u8, u8> {
        guard(t::ACC_CWR_EPRE, t::SL_CMD)?;
        if !t::write_value_ok(t::SL_CMD, v, t::STAGE) {
            return fail(t::AB_GUARD);
        }
        match s11::write_d(t::SL_CMD, v, cs, cn, s) {
            Ok(()) => Ok(t::WERR_NONE),
            Err(s11::WrErr::Trip) => fail(t::AB_TRIP),
            Err(s11::WrErr::Busy) => fail(t::AB_WPATH),
            Err(s11::WrErr::Driven(_)) => Ok(t::WERR_DRIVEN),
            Err(s11::WrErr::Settle(_)) => Ok(t::WERR_SETTLE),
        }
    }

    static mut DG: Diag = Diag::new();
    fn dg() -> &'static mut Diag {
        unsafe { &mut *core::ptr::addr_of_mut!(DG) }
    }

    pub(super) fn run(r: &mut Res) -> Result<(), u8> {
        let d = dg();
        // E-pre's preamble, as `epre`.
        check()?;
        cmd(t::C_CLEAR)?;
        cortex_m::asm::delay(C_SHORT);
        cmd(t::C_CORE_ON)?;
        cortex_m::asm::delay(C_SHORT);
        r.ep.st_run = wrd(t::W_ST)?;
        if let Some(ab) = t::health6(r.ep.st_run, t::ST_RUN) {
            return fail(ab);
        }
        s11::line_release(t::CORE_RST_PIN);
        let t_rel = ms(r);
        wait(r, t::CORE_RST_WAIT_MS)?;
        r.ep.a[0] = wrd(t::W_ALT)?;
        r.ep.bus[1] = wrd(t::W_LV1)?;
        r.ep.bus[2] = wrd(t::W_LV2)?;
        if !t::dmackn_high(r.ep.bus[1]) {
            return fail(t::AB_DMACK);
        }
        to_core()?;
        r.ep.c[0] = crd(t::SL_HOSTRD)?;
        r.ep.s1[0] = crd(t::SL_STATUS)?;
        r.ep.bus[0] = crd(t::SL_BUS)?;
        r.ep.hw = crd(t::SL_HW)?;
        r.ep.hw1 = crd(t::DEV1)?;
        r.ep.id1 = crd(t::DEV1_ID)?;
        if r.ep.id1 != t::CORE_ID || r.ep.hw & t::HW_DEV_ID != 0 || r.ep.hw & t::HW_ACK_BY_SEQ == 0 || r.ep.hw1 & t::HW_DEV_ID == 0
        {
            return fail(t::AB_CORE);
        }

        // The passes: every word, no stop at a mismatch.
        let mut s = [0u16; 4];
        for k in 0..t::NDW {
            let (p, v) = t::dword(k);
            let cs = s11::cyc(t::DSETTLE_US[p] * 1_000);
            let cn = s11::cyc(t::DNWE_US[p] * 1_000);
            let (pre, pst) = crd_d(t::SL_CMD)?;
            let (fr0, _) = crd_d(t::SL_FREE)?;
            let kind = cwr_d(v, cs, cn, &mut s)?;
            let (rb, rst) = crd_d(t::SL_CMD)?;
            let (fr1, _) = crd_d(t::SL_FREE)?;
            let mut kd = kind as u16;
            if !rst {
                kd |= t::DK_RB_UNST;
            }
            if !pst {
                kd |= t::DK_PRE_UNST;
            }
            d.w[k] = [pre, fr0, kd, s[0], s[1], s[2], s[3], rb, fr1];
            d.n = k as u8 + 1;
            check()?;
        }
        d.st |= 1;
        d.hw = crd(t::SL_HW)?;
        d.s1 = crd(t::SL_STATUS)?;

        // MCU_IRQn on COMMAND_PEND (as `epre`, recorded). E-pre writes go
        // through ACC_CWR_EPRE (slots 0 / 3 / 4 / 6): `epre` writes ERROR
        // (slot 3) as ACC_CWR, which E0a's whitelist refuses (ab 54).
        let irq0 = s11::irq_high();
        d.irq = [irq0 as u16, 0xFFFF, 0xFFFF];
        cwr(r, t::SL_HW, t::IRQ_TEST_ON, true)?;
        for us in 0..=t::IRQ_WAIT_US {
            if !s11::irq_high() {
                d.irq[1] = us as u16;
                break;
            }
            cortex_m::asm::delay(C_US);
        }
        cwr(r, t::SL_HW, t::IRQ_TEST_OFF, true)?;
        for us in 0..=t::IRQ_WAIT_US {
            if s11::irq_high() {
                d.irq[2] = us as u16;
                break;
            }
            cortex_m::asm::delay(C_US);
        }
        d.hw_irq = crd(t::SL_HW)?;
        d.st |= 2;

        // SECNR and ERROR (as `epre`, recorded, no stop).
        cwr(r, t::SL_SECNR, t::SECNR_WORD, true)?;
        d.secnr = crd(t::SL_SECNR)?;
        cwr(r, t::SL_ERROR, 0, true)?;
        d.err = crd(t::SL_ERROR)?;
        d.st |= 4;

        // The core's 0x50 (a core reset in the passes restarts its counter).
        d.rdy_ms = u32::MAX;
        loop {
            let s1 = crd(t::SL_STATUS)?;
            d.s1r = s1;
            let el = ms(r).wrapping_sub(t_rel);
            if s1 == t::ST_CORE_READY {
                d.rdy_ms = el;
                break;
            }
            if el > t::DREADY_WAIT_MS {
                break;
            }
            wait(r, 1)?;
        }
        r.ep.c[1] = crd(t::SL_HOSTRD)?;
        d.st |= 8;

        // Wrapper mode and its words (as the end of `epre`, recorded).
        to_wrap()?;
        r.ep.a[1] = wrd(t::W_ALT)?;
        d.ctr[0] = wrd(t::W_ST)?;
        d.ctr[1] = wrd(t::W_FAULT_LO)? | wrd(t::W_FAULT_HI)? | wrd(t::W_MIS)?;
        for k in 0..5 {
            d.ctr[2 + k] = wrd(t::W_RDO + k as u8)?;
        }
        d.ctr[8] = wrd(t::W_LV1)?;
        d.st |= 16;
        if let Some(ab) = t::health6(d.ctr[0], t::ST_RUN) {
            return fail(ab);
        }
        if d.ctr[1] != 0 {
            return fail(t::AB_FAULT6);
        }
        r.done |= t::DONE_EPRE;
        Ok(())
    }

    /// `PF r6d cfg / w / end`.
    pub(super) fn log() {
        let gap = || cortex_m::asm::delay(C_LOG_GAP);
        let d = dg();
        info!(
            "PF r6d cfg n={=[?]} settle_us={=[?]} nwe_us={=[?]} early_us={=u32} rec={=u8}",
            &[t::DPASS_N[0] as u8, t::DPASS_N[1] as u8, t::DPASS_N[2] as u8][..],
            &t::DSETTLE_US[..],
            &t::DNWE_US[..],
            t::DEARLY_US,
            t::DREC_W as u8
        );
        for k in 0..d.n as usize {
            let (p, v) = t::dword(k);
            info!("PF r6d w k={=u8} p={=u8} v=0x{=u16:04x} r={=[?]}", k as u8, p as u8, v, &d.w[k][..]);
            gap();
        }
        info!(
            "PF r6d end st={=u8} n={=u8} hw=0x{=u16:04x} s1=0x{=u16:04x} s1r=0x{=u16:04x} rdy_ms={=u32} irq={=[?]} hwirq=0x{=u16:04x} secnr=0x{=u16:04x} err=0x{=u16:04x} ctr={=[?]}",
            d.st,
            d.n,
            d.hw,
            d.s1,
            d.s1r,
            d.rdy_ms,
            &d.irq[..],
            d.hw_irq,
            d.secnr,
            d.err,
            &d.ctr[..]
        );
        gap();
    }
}

// ---- E-pre: the ready wait and the evidence (ps-run6; ps-run6d never runs `epre`) ------------------

/// Before the slot-4 test the core's post-reset BSY must be over (0x50
/// within `READY_WAIT_MS` of its reset release; run6e0's one mismatch came
/// while it was still 0x80). The evidence read on a write-test mismatch
/// (`w`) and at the end of E-pre (`e`): `t::EV_W` words (free counter
/// before, slot 0, slots 24 / 25 / 26, free counter after). `PF r6 ev`.
mod ev {
    use super::*;

    struct Ev {
        rdy0_ms: u32,
        s1: u16,
        /// Bit 0 `w` read, bit 1 `e` read.
        st: u8,
        w: [u16; t::EV_W],
        e: [u16; t::EV_W],
        /// E0a: SECNR checks made, and the words read when one failed
        /// (slot 6, slot 7, slot 14, slot 0).
        nk: u32,
        k: [u16; 4],
    }
    static mut EV: Ev = Ev { rdy0_ms: 0, s1: 0, st: 0, w: [0; t::EV_W], e: [0; t::EV_W], nk: 0, k: [0; 4] };

    /// The slot-4 retries (`t::RT_*`): words recovered, attempts recorded.
    struct Rt {
        nw: u8,
        na: u8,
        a: [[u16; t::RT_W]; t::RT_N],
    }
    static mut RT: Rt = Rt { nw: 0, na: 0, a: [[0; t::RT_W]; t::RT_N] };
    fn rt() -> &'static mut Rt {
        unsafe { &mut *core::ptr::addr_of_mut!(RT) }
    }

    /// A write-test mismatch on word `k` (value `v`): `mismatch` has kept
    /// the evidence. No retry if slot 1 is not 0x50 there (a core reset
    /// shows BSY for 175 ms) or `t::RT_WORDS` words were recovered already.
    /// Else up to `t::RT_TRIES` attempts: slot 4 read again (the word back
    /// = the read path lost it: no rewrite), else written again at the long
    /// timing and read back. Ok(true): the word is in slot 4, the test goes on.
    /// ps-run6c (flash): no retry, a mismatch stops with ab 46.
    #[cfg(feature = "ps-run6c")]
    pub(super) fn retry(_r: &mut Res, _k: usize, _v: u16) -> Result<bool, u8> {
        Ok(false)
    }
    #[cfg(not(feature = "ps-run6c"))]
    pub(super) fn retry(r: &mut Res, k: usize, v: u16) -> Result<bool, u8> {
        let e = get();
        if e.st & 1 == 0 || e.w[2] != t::ST_CORE_READY {
            return Ok(false);
        }
        let q = rt();
        if q.nw >= t::RT_WORDS {
            return Ok(false);
        }
        let b0 = r.ep.wt[k];
        let cs = s11::cyc(t::RT_SETTLE_US * 1_000);
        let cn = s11::cyc(t::RT_NWE_US * 1_000);
        for _ in 0..t::RT_TRIES {
            let rr = crd(t::SL_CMD)?;
            let fr0 = super::cfree()?;
            let mut d = [0u16; 4];
            let mut kind = t::WERR_NONE;
            if rr != v {
                guard(t::ACC_CWR_EPRE, t::SL_CMD)?;
                if !t::write_value_ok(t::SL_CMD, v, STG) {
                    return fail(t::AB_GUARD);
                }
                kind = match s11::write_d(t::SL_CMD, v, cs, cn, &mut d) {
                    Ok(()) => t::WERR_NONE,
                    Err(s11::WrErr::Trip) => return fail(t::AB_TRIP),
                    Err(s11::WrErr::Busy) => return fail(t::AB_WPATH),
                    Err(s11::WrErr::Driven(_)) => t::WERR_DRIVEN,
                    Err(s11::WrErr::Settle(_)) => t::WERR_SETTLE,
                };
            }
            let rb = crd(t::SL_CMD)?;
            let fr1 = super::cfree()?;
            if (q.na as usize) < t::RT_N {
                q.a[q.na as usize] = [k as u16, b0, rr, fr0, kind as u16, d[0], d[1], d[2], d[3], rb, fr1];
                q.na += 1;
            }
            r.ep.wt[k] = rb;
            if rb == v {
                q.nw += 1;
                return Ok(true);
            }
            check()?;
        }
        Ok(false)
    }
    fn get() -> &'static mut Ev {
        unsafe { &mut *core::ptr::addr_of_mut!(EV) }
    }

    pub(super) fn ready(r: &Res, t_rel: u32) -> Result<(), u8> {
        let v = get();
        loop {
            let s1 = crd(t::SL_STATUS)?;
            let el = ms(r).wrapping_sub(t_rel);
            v.s1 = s1;
            v.rdy0_ms = el;
            if s1 == t::ST_CORE_READY {
                return Ok(());
            }
            if el > t::READY_WAIT_MS {
                return fail(t::AB_CORE);
            }
            wait(r, 1)?;
        }
    }

    /// Slot 0, 24, 25, 26, then the free counter again (core mode).
    #[cfg(not(feature = "ps-run6g"))]
    fn evidence(fr0: u16) -> Result<[u16; t::EV_W], u8> {
        let mut w = [0u16; t::EV_W];
        w[0] = fr0;
        for (k, &a) in t::EV_SLOTS.iter().enumerate() {
            w[1 + k] = crd(a)?;
        }
        w[t::EV_W - 1] = super::cfree()?;
        Ok(w)
    }

    /// ps-run6g (flash): no evidence (a mismatch stops with ab 46, as in
    /// ps-run6c; `PF r6 ev` keeps its format with `w` / `e` zero).
    #[cfg(feature = "ps-run6g")]
    #[inline(always)]
    pub(super) fn mismatch(_fr0: u16) -> Result<(), u8> {
        Ok(())
    }
    #[cfg(not(feature = "ps-run6g"))]
    pub(super) fn mismatch(fr0: u16) -> Result<(), u8> {
        let v = get();
        v.w = evidence(fr0)?;
        v.st |= 1;
        Ok(())
    }

    /// E0a, every service pass (core mode, after the RESET_SEEN handling):
    /// slot 6's low byte must still be the SECNR written (0x07). A core
    /// reset (MCU_RSTn glitch) reloads 0x81 and clears RESET_SEEN, so
    /// `srst` would never rewrite it (and CMD_SEQ restarts at 0). If it
    /// differs and RESET_SEEN is set, the host's reset is served next pass;
    /// otherwise slots 6 / 7 (LBA_LOW_PREV in the high byte) / 14 / 0 are
    /// kept and the run stops (ab 56). At most 4 reads.
    pub(super) fn e0a_secnr() -> Result<(), u8> {
        let v = get();
        v.nk = v.nk.wrapping_add(1);
        let s6 = crd(t::SL_SECNR)?;
        if s6 & 0xFF == super::secnr6() & 0xFF {
            return Ok(());
        }
        let hw = crd(t::SL_HW)?;
        if hw & t::HW_RESET_SEEN != 0 {
            return Ok(());
        }
        v.k = [s6, crd(t::SL_LBAH)?, super::cfree()?, hw];
        v.st |= 4;
        fail(t::AB_CORE_RST)
    }

    #[cfg(feature = "ps-run6g")]
    #[inline(always)]
    pub(super) fn end() -> Result<(), u8> {
        Ok(())
    }
    #[cfg(not(feature = "ps-run6g"))]
    pub(super) fn end() -> Result<(), u8> {
        let fr0 = super::cfree()?;
        let v = get();
        v.e = evidence(fr0)?;
        v.st |= 2;
        Ok(())
    }

    #[cfg(not(feature = "ps-run6d"))]
    pub(super) fn log() {
        let v = get();
        info!(
            "PF r6 ev rdy0_ms={=u32} s1=0x{=u16:04x} st={=u8} w={=[?]} e={=[?]} nk={=u32} k={=[?]}",
            v.rdy0_ms,
            v.s1,
            v.st,
            &v.w[..],
            &v.e[..],
            v.nk,
            &v.k[..]
        );
        // ps-run6c and later never retry (`retry`): no record. ps-run6g
        // (flash) drops the loop.
        #[cfg(not(feature = "ps-run6g"))]
        {
            let q = rt();
            for n in 0..q.na as usize {
                info!("PF r6 rt n={=u8} nw={=u8} a={=[?]}", n as u8, q.nw, &q.a[n][..]);
            }
        }
        #[cfg(not(feature = "ps-run6c"))]
        {
            let (n, wv, wd) = s11::wdn();
            info!("PF r6 wdn n={=u32} val=0x{=u16:04x} dn=0x{=u16:04x}", n, wv, wd);
        }
    }
}

/// The free counter (slot 14) runs at 48 MHz, so two reads never agree:
/// one read, its stability flag ignored (`crd` would stop with ab 13).
#[allow(dead_code)]
fn cfree() -> Result<u16, u8> {
    guard(t::ACC_CRD, t::SL_FREE)?;
    Ok(s11::read_core(t::SL_FREE).ok_or(t::AB_TRIP)?.0)
}

// ---- the stage of this build: E0a (`ps-run6`) or E0b (`ps-run6b`) ---------------------------------

#[cfg(not(feature = "ps-run6b"))]
const STG: u8 = t::STAGE;
#[cfg(all(feature = "ps-run6b", not(feature = "ps-run6c")))]
const STG: u8 = t::STAGE_B;
#[cfg(all(feature = "ps-run6c", not(feature = "ps-run6e")))]
const STG: u8 = t::STAGE_C;
#[cfg(all(feature = "ps-run6e", not(feature = "ps-run6g")))]
const STG: u8 = t::E2;
#[cfg(feature = "ps-run6g")]
const STG: u8 = t::E3;
/// The SECNR word (slot 6) E-pre, a reset and the service check use: NO
/// DISC 0x1407, or E2's drive (the variant's disc, its current status).
#[cfg(not(feature = "ps-run6e"))]
#[inline(always)]
fn secnr6() -> u16 {
    t::SECNR_WORD
}
#[cfg(feature = "ps-run6e")]
#[inline(always)]
fn secnr6() -> u16 {
    e0b::e2::secnr_word()
}
/// The SECNR `PF r6 cfg` shows: the one E-pre wrote.
#[cfg(not(feature = "ps-run6e"))]
#[inline(always)]
fn secnr_cfg() -> u16 {
    t::SECNR_WORD
}
#[cfg(feature = "ps-run6e")]
#[inline(always)]
fn secnr_cfg() -> u16 {
    e0b::e2::secnr_start()
}
#[cfg(not(feature = "ps-run6b"))]
const GRP_CMDS6: [u8; 1] = t::GRP_CMDS;
#[cfg(all(feature = "ps-run6b", not(feature = "ps-run6c")))]
const GRP_CMDS6: [u8; 2] = t::GRP_CMDS_B;
#[cfg(feature = "ps-run6c")]
const GRP_CMDS6: [u8; 3] = t::GRP_CMDS_C;
/// The INTRQ rises (0x17) a refresh tolerates: none in E0a; in E0b one
/// per STATUS write with INTRQ made.
#[cfg(not(feature = "ps-run6b"))]
#[inline(always)]
fn intrq_ok() -> u16 {
    0
}
#[cfg(feature = "ps-run6b")]
#[inline(always)]
fn intrq_ok() -> u16 {
    e0b::nans()
}
#[cfg(all(feature = "ps-run6b", feature = "ps-run6d"))]
compile_error!("ps-run6b (E0b) and ps-run6d (the write diagnostic) are separate builds: pick one");
#[cfg(feature = "ps-run6b")]
#[path = "pinfind_run6b.rs"]
mod e0b;

/// E0b: INTRQ (0x19 bit 0) must be low at every refresh (each answer waits
/// for slot 13 = 0 before the loop goes on). E0a: never judged here.
#[cfg(not(feature = "ps-run6b"))]
#[inline(always)]
fn intrq_pad_high(_lv1: u16) -> bool {
    false
}
#[cfg(all(feature = "ps-run6b", not(feature = "ps-run6h")))]
#[inline(always)]
fn intrq_pad_high(lv1: u16) -> bool {
    lv1 & 1 != 0
}
/// ps-run6h: a completion's INTRQ may wait seconds for the host's Status
/// read (the licence screen): the pad is not judged (its rises still are,
/// against the STATUS writes made).
#[cfg(feature = "ps-run6h")]
#[inline(always)]
fn intrq_pad_high(_lv1: u16) -> bool {
    false
}

/// The access guard of this build's stage (E1 adds slot 7, the byte count
/// high byte: `psload::run6::access_ok_e1`).
#[cfg(not(feature = "ps-run6c"))]
#[inline(always)]
fn access_ok6(mode: u8, acc: u8, a: u8) -> bool {
    t::access_ok(mode, acc, a, STG)
}
#[cfg(all(feature = "ps-run6c", not(feature = "ps-run6g")))]
#[inline(always)]
fn access_ok6(mode: u8, acc: u8, a: u8) -> bool {
    t::access_ok_e1(mode, acc, a)
}

// ---- E3 (ps-run6g): the data phase's guard and refresh rules, E3-pre -----------------------------

/// The value rule of a core write (E3: slot 19's DMA mode in the data phase
/// only, `psload::run6g::write_value_ok_g`).
#[cfg(not(feature = "ps-run6g"))]
#[inline(always)]
fn wv_ok(a: u8, v: u16) -> bool {
    t::write_value_ok(a, v, STG)
}
/// 0x19 bits a refresh needs stable: DMACKn (15), INTRQ (0); E3 also DMARQ
/// (1) outside the data phase, only INTRQ in it.
#[cfg(not(feature = "ps-run6g"))]
#[inline(always)]
fn lv1_mask() -> u16 {
    0x8001
}
/// A DMACK fall since E-pre's clear, or DMACKn low (E3: only outside the
/// data phase, falls beyond the data phases' own).
#[cfg(not(feature = "ps-run6g"))]
#[inline(always)]
fn dmack_bad(falls: u16, lv1: u16) -> bool {
    falls != 0 || !t::dmackn_high(lv1)
}
/// E3: the DMARQ pad high outside the data phase (ab 67), else none.
#[cfg(not(feature = "ps-run6g"))]
#[inline(always)]
fn dmarq_ab(_lv1: u16) -> u8 {
    t::AB_NONE
}
/// grp_en (0x1A) after a refresh (E3: + group 2 in the data phase, group
/// 2 not judged outside it: it expires by itself).
#[cfg(not(feature = "ps-run6g"))]
#[inline(always)]
fn grp_ok(lv2: u16) -> bool {
    lv2 & t::LV2_GRP == t::grp_want(STG)
}

#[cfg(feature = "ps-run6g")]
use g::{dmack_bad, dmarq_ab, dphase, grp_ok, lv1_mask, wv_ok};
#[cfg(feature = "ps-run6g")]
#[inline(always)]
fn access_ok6(mode: u8, acc: u8, a: u8) -> bool {
    psload::run6g::access_ok_g(mode, acc, a, dphase())
}
#[cfg(feature = "ps-run6g")]
pub(super) mod g {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicU16};
    use psload::run6g as g;

    /// In the data phase (from the arming refresh to the DMA mode off).
    static DPHASE: AtomicBool = AtomicBool::new(false);
    /// DMACK falls (0x15) allowed outside the data phase: the count read
    /// when the last one ended.
    static DMACK_OK: AtomicU16 = AtomicU16::new(0);
    /// Variant bit 19: FIFO pushes at the fast timing (set in E-pre, after
    /// the slot-4 test at the long timing).
    static FAST: AtomicBool = AtomicBool::new(false);
    pub(super) fn fast_init() {
        FAST.store(g::fast_wanted(crate::pinfind::variant()), Relaxed)
    }

    #[inline(always)]
    pub(super) fn dphase() -> bool {
        DPHASE.load(Relaxed)
    }
    pub(super) fn set_dphase(on: bool) {
        DPHASE.store(on, Relaxed)
    }
    pub(super) fn set_dmack_ok(n: u16) {
        DMACK_OK.store(n, Relaxed)
    }
    pub(super) fn fast() -> bool {
        FAST.load(Relaxed)
    }
    #[inline(always)]
    pub(super) fn wv_ok(a: u8, v: u16) -> bool {
        g::write_value_ok_g(a, v, dphase())
    }
    #[inline(always)]
    pub(super) fn lv1_mask() -> u16 {
        g::lv1_mask_g(dphase())
    }
    #[inline(always)]
    pub(super) fn dmack_bad(falls: u16, lv1: u16) -> bool {
        !g::dmack_ok_g(falls, lv1, DMACK_OK.load(Relaxed), dphase())
    }
    #[inline(always)]
    pub(super) fn dmarq_ab(lv1: u16) -> u8 {
        if g::dmarq_bad_g(lv1, dphase()) {
            g::AB_E3_DMARQ
        } else {
            t::AB_NONE
        }
    }
    #[inline(always)]
    pub(super) fn grp_ok(lv2: u16) -> bool {
        g::grp_ok_g(lv2, dphase())
    }

    /// One FIFO push (slot 9): at the fast timing with variant bit 19 (a
    /// cycle that did not strobe is made again at the long timing, counted
    /// in `nslow`), else [`cwr`]. Every push of E3 is counted on slot 10
    /// with DMA off (`pinfind_run6g.rs`): a fast push that did not land is
    /// made again at the long timing there, one that landed twice stops.
    pub(super) fn push(r: &mut Res, v: u16, nslow: &mut u16) -> Result<(), u8> {
        if FAST.load(Relaxed) {
            guard(t::ACC_CWR, t::SL_FIFO)?;
            if !wv_ok(t::SL_FIFO, v) {
                return fail(t::AB_GUARD);
            }
            match s11::write_fast(t::SL_FIFO, v) {
                Ok(()) => return Ok(()),
                Err(s11::WrErr::Trip) => return fail(t::AB_TRIP),
                Err(s11::WrErr::Busy) => return fail(t::AB_WPATH),
                Err(_) => *nslow = nslow.saturating_add(1),
            }
        }
        cwr(r, t::SL_FIFO, v, false)
    }
}
