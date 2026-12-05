//! B7 item 8, robustness (`docs/research/ag16k-b7-plan.md` §2.8, LOG R214):
//! the pure part of b7v13.
//!
//! - Which `b4::AB_*` stop must stay a stop (class [`CL_STOP`]: a bus
//!   conflict, g1gate_p's own safety verdicts, a firmware invariant), which
//!   one may go back to serving after a clean MCU reset (class [`CL_REC`],
//!   at most `b4::REC_MAX` a power-on), and which were asked for
//!   ([`CL_ASKED`]: the quiesce button / the diagnostic auto-quiesce).
//! - The SD read recovery while serving ([`SdRec`]): a failed window load
//!   is read again `SD_RETRIES` times, then the card is initialised again
//!   (CMD0 .. ACMD41, CMD2 / 3 / 7, the 4-bit bus, the clock) and read once
//!   more; only then does the read end without a completion as before
//!   (the BIOS resets the drive and asks again, F0 §9.3: it waits ~10 s for
//!   the data to start).
//! - The build-time fault injection for the hardware test (default off).
//!
//! Host tests: `tests/b7rob.rs`.

use crate::b4;

/// Stays a stop (R14 released, nothing driven until power-off).
pub const CL_STOP: u8 = 1;
/// May reset the MCU and serve again (capped).
pub const CL_REC: u8 = 2;
/// A stop the user (the button) or a diagnostic build asked for.
pub const CL_ASKED: u8 = 3;

/// The ab that decides: a trip's own reason (`AB_TRIP` says only that the
/// SysTick hook or a fault path released the bus; the hook's reason is
/// `AB_HANG` for the heartbeat).
pub const fn ab_eff(ab: u8, trip_ab: u8) -> u8 {
    if ab == b4::AB_TRIP && trip_ab != 0 {
        trip_ab
    } else {
        ab
    }
}

/// The class of a stop code (the table in the plan §2.8). Unknown codes
/// stay stops.
pub const fn ab_class(ab: u8) -> u8 {
    match ab {
        // g1gate_p's health (a ball's collision, R14 / the groups, H16,
        // core_run): the FPGA's own guard said no; Holly's DMA lines not at
        // rest; a bus access outside the guard (a firmware bug: a reset
        // would run into it again); a bare trip (panic path, PS limit).
        b4::AB_FAULT | b4::AB_MASTER | b4::AB_H16 | b4::AB_CORE_RUN | b4::AB_DMACK | b4::AB_GUARD | b4::AB_TRIP => {
            CL_STOP
        }
        // Register readback / FIFO accounting / the host's reset handshake /
        // the service loop hung: the bus was in a known state, the reset
        // brings everything up again from the power-on path.
        b4::AB_MODE
        | b4::AB_WRITE
        | b4::AB_HANG
        | b4::AB_SRST
        | b4::AB_CORE_RST
        | b4::AB_LEVEL
        | b4::AB_PKT
        | b4::AB_OUT
        | b4::AB_PIO => CL_REC,
        b4::AB_QUIESCE | b4::AB_AUTOQ => CL_ASKED,
        _ => CL_STOP,
    }
}

/// GPBR0 words that would make the resident update from the card on the
/// next reset (`bootcore::boot::GPBR_RECOVER_MAGIC` and its complement): a
/// recovery reset is not made over them (it must never look like a
/// resident request).
pub const GPBR0_REQ: u32 = u32::from_le_bytes(*b"NGRC");
pub const GPBR0_BUSY: u32 = !GPBR0_REQ;

/// The recovery reset for a stop: Some(the GPBR4 word to write before the
/// reset) when the stop is of class [`CL_REC`] (after [`ab_eff`]), this
/// power-on has had fewer than `b4::REC_MAX` (`n` = this boot's own index,
/// 0 after a power-on), the folder is one B4 serves, and GPBR0 holds no
/// resident request. None: the old stop.
pub const fn rec_next(ab: u8, trip_ab: u8, n: u8, dir: u16, gpbr0: u32) -> Option<u32> {
    if ab_class(ab_eff(ab, trip_ab)) != CL_REC
        || n >= b4::REC_MAX
        || !b4::folder_ok(dir)
        || gpbr0 == GPBR0_REQ
        || gpbr0 == GPBR0_BUSY
    {
        return None;
    }
    Some(b4::rec_mark(n + 1, dir))
}

// ---- the SD read recovery ------------------------------------------------------------------------

/// Reads of the same window again after a failed one (each a full
/// `win_load`: CMD18, its CMD17 fallback, `read_block`'s own CRC retry).
pub const SD_RETRIES: u8 = 2;
/// Card re-inits for one failed read (then one more read).
pub const SD_REINITS: u8 = 1;
/// Reads in a row whose re-init did not save them: no more re-inits until a
/// read works again (a card that is gone costs each read its retries only).
pub const SD_REINIT_GIVEUP: u8 = 3;
/// ms between two reads of a retry.
pub const SD_RETRY_GAP_MS: u32 = 1;

/// What to do after a failed load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum SdStep {
    /// Read the window again.
    Retry,
    /// Initialise the card again, then read again.
    Reinit,
    /// Give up: the read ends without a completion (as before b7v13).
    Fail,
}

/// The recovery state: per read (`tries`, `reinits`) and across reads
/// (`streak`), plus the run's counts (`PF b4 rec`, the boot record).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SdRec {
    pub tries: u8,
    pub reinits: u8,
    /// Reads in a row that a re-init did not save.
    pub streak: u8,
    /// Retries / re-inits made, re-inits that worked (the card answered),
    /// reads saved (a retry or a re-init made them good), reads lost.
    pub n_retry: u32,
    pub n_reinit: u32,
    pub n_reinit_ok: u32,
    pub n_saved: u32,
    pub n_lost: u32,
}
impl SdRec {
    pub const fn new() -> SdRec {
        SdRec { tries: 0, reinits: 0, streak: 0, n_retry: 0, n_reinit: 0, n_reinit_ok: 0, n_saved: 0, n_lost: 0 }
    }
    /// A new read (the first load of a window).
    pub fn start(&mut self) {
        self.tries = 0;
        self.reinits = 0;
    }
    /// The load failed: the next step (counted).
    pub fn on_fail(&mut self) -> SdStep {
        if self.tries < SD_RETRIES {
            self.tries += 1;
            self.n_retry = self.n_retry.saturating_add(1);
            SdStep::Retry
        } else if self.reinits < SD_REINITS && self.streak < SD_REINIT_GIVEUP {
            self.reinits += 1;
            self.n_reinit = self.n_reinit.saturating_add(1);
            SdStep::Reinit
        } else {
            if self.reinits != 0 {
                self.streak = self.streak.saturating_add(1);
            }
            self.n_lost = self.n_lost.saturating_add(1);
            SdStep::Fail
        }
    }
    /// The re-init's own result (the card answered CMD0 .. CMD7).
    pub fn on_reinit(&mut self, ok: bool) {
        if ok {
            self.n_reinit_ok = self.n_reinit_ok.saturating_add(1);
        }
    }
    /// The load worked (after `tries` / `reinits` of this read).
    pub fn on_ok(&mut self) {
        if self.tries != 0 || self.reinits != 0 {
            self.n_saved = self.n_saved.saturating_add(1);
        }
        self.streak = 0;
    }
}

/// Loads at most a read makes before it gives up (the first, the retries,
/// the one after each re-init).
pub const SD_LOADS_MAX: u32 = 1 + SD_RETRIES as u32 + SD_REINITS as u32;

/// One window read with the recovery: `load(i)` loads the window (`i` = 0
/// for the first load, then 1, 2 ...; Ok(false) = an SD read failed,
/// `Err` = the caller's stop, passed through at once), `reinit()`
/// initialises the card again (Ok(true): it answered). Ok(true) as soon as
/// a load works; Ok(false) when [`SdRec::on_fail`] gives up. The firmware's
/// `card::win_load_rec` and the host tests run this same loop.
pub fn read_with_rec<E>(
    rec: &mut SdRec,
    mut load: impl FnMut(u32) -> Result<bool, E>,
    mut reinit: impl FnMut() -> Result<bool, E>,
) -> Result<bool, E> {
    rec.start();
    let mut i = 0u32;
    loop {
        if load(i)? {
            rec.on_ok();
            return Ok(true);
        }
        i += 1;
        match rec.on_fail() {
            SdStep::Retry => {}
            SdStep::Reinit => {
                let ok = reinit()?;
                rec.on_reinit(ok);
            }
            SdStep::Fail => return Ok(false),
        }
    }
}

// ---- R239: CMD18 back after a read error (bounded) ------------------------------------------------
//
// Before R239 one failed multi-block gather (`card::read_sectors`: HSMCI
// DCRCE / DTOE / OVRE / UNRE, or a CMD18 response CRC) turned gathers off
// until power-off (`SD18_OFF`): one transient error left the whole session
// on CMD17 (LOG R214 T2, `docs/research/read-mode-default.md` §4.3). Now an
// error trip is a strike: CMD18 comes back after `SD18_BACK_BASE` sectors
// read cleanly by CMD17, 4x that after the 2nd strike, 16x after the 3rd;
// the `SD18_STRIKES`-th strike turns it off for good (this power-on). A
// long clean CMD18 run (`SD18_FORGIVE` gathers since CMD18 came back)
// forgives the strikes before the next one is counted. A slow gather
// (`b7::gather_slow`, the guard) still turns CMD18 off for good, as before.
// The data path is not touched: a failed gather is read again by CMD17 at
// once, and `SdRec`'s retries / re-init run as before.

/// CMD17 sectors read without an error before CMD18 comes back after the
/// first strike (then << `SD18_BACK_SHIFT` per strike: 128, 512, 2048).
pub const SD18_BACK_BASE: u32 = 128;
pub const SD18_BACK_SHIFT: u32 = 2;
/// The strike that turns CMD18 off for good (this power-on).
pub const SD18_STRIKES: u8 = 4;
/// Clean gathers since CMD18 came back that forgive the strikes (a card
/// with a rare transient error is not pushed to CMD17 for good).
pub const SD18_FORGIVE: u32 = 4096;
/// `Sd18::left`: off for good.
pub const SD18_NEVER: u32 = u32::MAX;

/// The multi-block gate. `left` == 0: CMD18 on; [`SD18_NEVER`]: off for
/// good; else the CMD17 sectors still to read cleanly before it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sd18 {
    pub left: u32,
    pub strikes: u8,
    /// The gather count (`card::SD_G_N`) when CMD18 last came back.
    pub g_on: u32,
    /// Times CMD18 came back.
    pub n_back: u32,
}
impl Sd18 {
    /// `off`: off for good from the start (`NETGD_B7_SD=17`).
    pub const fn new(off: bool) -> Sd18 {
        Sd18 { left: if off { SD18_NEVER } else { 0 }, strikes: 0, g_on: 0, n_back: 0 }
    }
    pub const fn on(&self) -> bool {
        self.left == 0
    }
    /// The clean CMD17 sectors to wait at `strikes` (>= 1).
    pub const fn wait_of(strikes: u8) -> u32 {
        if strikes == 0 || strikes >= SD18_STRIKES {
            SD18_NEVER
        } else {
            SD18_BACK_BASE << (SD18_BACK_SHIFT * (strikes as u32 - 1))
        }
    }
    /// A gather failed (`forever` = false) or was slow / the recovery is
    /// off (`forever`); `g` = the clean gathers so far. CMD18 is off after it.
    pub fn trip(&mut self, g: u32, forever: bool) {
        if self.strikes != 0 && self.strikes < SD18_STRIKES && g.wrapping_sub(self.g_on) >= SD18_FORGIVE {
            self.strikes = 0;
        }
        self.strikes = if forever { SD18_STRIKES } else { self.strikes.saturating_add(1).min(SD18_STRIKES) };
        self.left = Self::wait_of(self.strikes);
    }
    /// A CMD17 sector read while CMD18 is off (`ok`: without an error; a
    /// failure starts the wait again). True: CMD18 is on again from now
    /// (`g` = the clean gathers so far, the start of the forgive count).
    pub fn cmd17(&mut self, ok: bool, g: u32) -> bool {
        if self.left == 0 || self.left == SD18_NEVER {
            return false;
        }
        if !ok {
            self.left = Self::wait_of(self.strikes);
            return false;
        }
        self.left -= 1;
        if self.left == 0 {
            self.g_on = g;
            self.n_back = self.n_back.saturating_add(1);
            return true;
        }
        false
    }
}

// ---- the fault injection (build-time, `NETGD_B7_SDERR_N`, `NETGD_B7_STOP_AT`) ------------------------

/// Every `every`-th window load (1-based `nload`) is an injected failure
/// (`every` = 0: off).
pub const fn inj_due(nload: u32, every: u32) -> bool {
    every != 0 && nload != 0 && nload % every == 0
}
/// R239 `NETGD_B7_SDERR_MAX`: [`inj_due`] while fewer than `max` injections
/// were made (`ninj`; `max` = 0: no cap). A capped build shows CMD18 coming
/// back once the errors stop.
pub const fn inj_due_cap(nload: u32, every: u32, ninj: u32, max: u32) -> bool {
    inj_due(nload, every) && (max == 0 || ninj < max)
}
/// How many loads of the `k`-th injected read (1-based) fail: odd k once
/// (a retry saves it), even k `SD_RETRIES + 1` times (only the re-init
/// saves it: a real CMD0 .. ACMD41 on the live card), every 8th all of them
/// (the read is lost: the old end without a completion; the BIOS waits up
/// to ~10 s, resets the drive and asks again -- a visible pause, so rare).
pub const fn inj_fails(k: u32) -> u32 {
    if k % 8 == 0 {
        u32::MAX
    } else if k % 2 == 1 {
        1
    } else {
        SD_RETRIES as u32 + 1
    }
}
/// `NETGD_B7_STOP_AT`: the stop injected after this many completed DMA
/// reads (`AB_WRITE`, class "recover"), on the power-on boot only (`all` =
/// false) or on every boot (true: the cap ends it in the old stop).
pub const fn inj_stop_due(done: u32, at: u32, rec_n: u8, all: bool) -> bool {
    at != 0 && done == at && (all || rec_n == 0)
}
