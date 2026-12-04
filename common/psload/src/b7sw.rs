//! b7v3: the board button switches to the next disc image, with stock
//! GDEMU 6.0's disc-change window, as pure logic (plan
//! `docs/research/ag16k-b7-plan.md` §2.2, §2.3).
//!
//! Stock (R119, R129, R135, R144, R155, R159, R164; the model is
//! `discimg::atapi::swap_phase` and its neighbours, the old `ide.rs`
//! `drive_not_ready`): after a switch the drive shows the tray open (SECNR
//! `0x06`, every disc command NOT READY 2/3A/00) for `open_time`, then
//! detects (SECNR `0x00`, 2/04/01) for `detect_time`, then the next normal
//! command gets one UNIT ATTENTION 6/28/00 and the drive is READY with the
//! new disc's SECNR (format | paused `1`); an empty folder stays 2/3A/00
//! with NO DISC `0x07`. REQUEST SENSE (0x03) and REQ_ERROR (0x13) neither
//! advance nor close the window and never take the UNIT ATTENTION; `0x52`
//! is served inside it and leaves the UA alone. An ATA DEVICE RESET inside
//! the window restarts it as a re-detect (no open phase, `detect_time`).
//!
//! The lengths: the build's `NETGD_B7_OPEN_MS` / `NETGD_B7_DETECT_MS`, else
//! (b7v4) GDEMU.INI's `open_time` / `detect_time`, else stock's without the
//! keys, 500 + 250 ms (R135; `discimg::atapi::SWAP_OPEN_MS` /
//! `SWAP_DETECT_MS`); `psload::b7ini::window`.
//!
//! The button ([`Press`]): a press shorter than [`LONG_MS`] is the switch
//! (on release), one held [`LONG_MS`] is the old quiesce (A-1's escape),
//! reported once while it is still held.

use crate::b4::{BTN_GAP_MS, BTN_SAMPLES};

/// Stock's window without GDEMU.INI keys (R135).
pub const OPEN_MS: u32 = 500;
pub const DETECT_MS: u32 = 250;
/// Held this long: the quiesce (`AB_QUIESCE`), not a switch.
pub const LONG_MS: u32 = 3_000;

/// SECNR drive status nibbles (`discimg::atapi::DRIVE_*`).
pub const DRIVE_BUSY: u8 = 0x00;
pub const DRIVE_PAUSE: u8 = 0x01;
pub const DRIVE_OPEN: u8 = 0x06;
pub const DRIVE_NODISC: u8 = 0x07;

pub const SENSE_NOT_READY: u8 = 0x02;
pub const SENSE_ILLEGAL: u8 = 0x05;
pub const SENSE_UA: u8 = 0x06;
pub const ASC_NO_MEDIUM: (u8, u8) = (0x3A, 0x00);
pub const ASC_BECOMING_READY: (u8, u8) = (0x04, 0x01);
pub const ASC_CHANGED: (u8, u8) = (0x28, 0x00);
pub const ASC_BAD_FIELD: (u8, u8) = (0x24, 0x00);

pub const PACKET: u8 = 0xA0;
pub const ATA_DEVICE_RESET: u8 = 0x08;
pub const OP_REQUEST_SENSE: u8 = 0x03;
pub const OP_REQ_ERROR: u8 = 0x13;
pub const OP_GDEMU: u8 = 0x52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No window.
    Idle,
    /// Tray open: NOT READY 2/3A/00, SECNR 0x06.
    Open,
    /// Detecting: NOT READY 2/04/01, SECNR 0x00.
    Detect,
    /// Over, not yet closed (the next tick / command closes it).
    Done,
}
impl Phase {
    pub const fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// After a switch: open, detect.
    Switch,
    /// After DEVICE RESET inside a window: detect only.
    Redetect,
}

/// The phase `el` ms into a window of `open` + `detect` ms
/// (`discimg::atapi::swap_phase`).
pub const fn phase_at(el: u32, open: u32, detect: u32) -> Phase {
    if el < open {
        Phase::Open
    } else if el - open < detect {
        Phase::Detect
    } else {
        Phase::Done
    }
}

/// ASC/ASCQ of the NOT READY in `p` (`discimg::atapi::not_ready_asc`).
pub const fn not_ready_asc(p: Phase) -> (u8, u8) {
    match p {
        Phase::Detect => ASC_BECOMING_READY,
        _ => ASC_NO_MEDIUM,
    }
}

/// Whether a command runs the window's clock (`discimg::atapi::
/// advances_swap_window`): not the two sense readers.
pub const fn advances(op: u8) -> bool {
    op != OP_REQUEST_SENSE && op != OP_REQ_ERROR
}

/// How a packet is answered while not ready (`discimg::atapi::
/// not_ready_answer`, stock records 04 / 06).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nr {
    Serve,
    NotReady,
    Illegal,
}
pub const fn not_ready_answer(cdb: &[u8; 12]) -> Nr {
    match cdb[0] {
        0x00 | 0x10 | 0x14 | 0x20 | 0x30 | 0x31 | 0x40 => Nr::NotReady,
        0x15 if cdb[2] == 0 => Nr::NotReady,
        0x15 => Nr::Illegal,
        _ => Nr::Serve,
    }
}

/// What the window does to one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// As usual (the planner's answer).
    Serve,
    /// CHECK CONDITION with this sense (key, ASC, ASCQ).
    Check(u8, u8, u8),
}
impl Gate {
    /// key << 16 | ASC << 8 | ASCQ, 0 for Serve (the log's).
    pub const fn code(self) -> u32 {
        match self {
            Gate::Serve => 0,
            Gate::Check(k, a, q) => (k as u32) << 16 | (a as u32) << 8 | q as u32,
        }
    }
}

/// The window and its UNIT ATTENTION.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sw {
    pub on: bool,
    pub kind: Kind,
    /// Start (ms).
    pub t0: u32,
    pub open_ms: u32,
    pub detect_ms: u32,
    /// The drive holds an image (decided at the switch).
    pub medium: bool,
    /// 6/28/00 owed to the next normal command.
    pub ua: bool,
    /// The phase the last [`Sw::tick`] saw.
    pub last: Phase,
}

impl Sw {
    pub const fn new(open_ms: u32, detect_ms: u32) -> Sw {
        Sw { on: false, kind: Kind::Switch, t0: 0, open_ms, detect_ms, medium: false, ua: false, last: Phase::Idle }
    }

    /// A switch landed at `now` (`medium`: an image mounted). Any UA still
    /// owed belongs to the old disc and goes.
    pub fn start(&mut self, now: u32, medium: bool) {
        self.on = true;
        self.kind = Kind::Switch;
        self.t0 = now;
        self.medium = medium;
        self.ua = false;
        self.last = Phase::Open;
    }

    /// ATA DEVICE RESET at `now`: inside a window (or with its UA still
    /// owed) the window restarts as a re-detect (stock R155 / R159; B4 does
    /// not do this outside one, so a boot's DEVICE RESET is as before).
    /// True: it did.
    pub fn device_reset(&mut self, now: u32) -> bool {
        if !self.on && !self.ua {
            return false;
        }
        self.on = true;
        self.kind = Kind::Redetect;
        self.t0 = now;
        self.ua = false;
        self.last = Phase::Detect;
        true
    }

    /// End the window now (a 0x52 switch, a Dreamcast reset): a medium gets
    /// its UA as at the window's end. True: one was running.
    pub fn cancel(&mut self) -> bool {
        if !self.on {
            return false;
        }
        self.on = false;
        self.ua = self.medium;
        self.last = Phase::Idle;
        true
    }

    /// Drop the window and any UA (a `52 82` switch: its own path, no window).
    pub fn clear(&mut self) {
        self.on = false;
        self.ua = false;
        self.last = Phase::Idle;
    }

    /// (open, detect) of the running window.
    pub const fn lens(&self) -> (u32, u32) {
        match self.kind {
            Kind::Switch => (self.open_ms, self.detect_ms),
            Kind::Redetect => (0, self.detect_ms),
        }
    }

    pub fn phase(&self, now: u32) -> Phase {
        if !self.on {
            return Phase::Idle;
        }
        let (o, d) = self.lens();
        phase_at(now.wrapping_sub(self.t0), o, d)
    }

    /// SECNR's low byte while the window holds it (format nibble 0, R144):
    /// open `0x06`, detecting `0x00`; None: the drive's own byte.
    pub fn secnr_lo(&self, now: u32) -> Option<u8> {
        match self.phase(now) {
            Phase::Open => Some(DRIVE_OPEN),
            Phase::Detect => Some(DRIVE_BUSY),
            _ => None,
        }
    }

    /// [`Sw::secnr_lo`] as of the last [`Sw::tick`] (the firmware's SECNR
    /// changes only where it is written: a tick, a command's completion).
    pub fn secnr_held(&self) -> Option<u8> {
        if !self.on {
            return None;
        }
        match self.last {
            Phase::Open => Some(DRIVE_OPEN),
            Phase::Detect => Some(DRIVE_BUSY),
            _ => None,
        }
    }

    /// Between commands (and before each one that runs the clock): the
    /// phase now; Some(new) when it moved since the last tick. Reaching
    /// [`Phase::Done`] closes the window and owes the UA with a medium
    /// (the caller then sets the drive paused and SECNR).
    pub fn tick(&mut self, now: u32) -> Option<Phase> {
        if !self.on {
            return None;
        }
        let p = self.phase(now);
        if p == Phase::Done {
            self.on = false;
            self.ua = self.medium;
            self.last = Phase::Idle;
            return Some(Phase::Done);
        }
        if p != self.last {
            self.last = p;
            return Some(p);
        }
        None
    }

    /// The answer the window gives command `cmd` (packet `cdb`) at `now`,
    /// before the planner. Non-packet commands are served (DEVICE RESET
    /// via [`Sw::device_reset`] first). The tick a command makes is the
    /// caller's to see through `self.on` / `self.ua` afterwards.
    pub fn gate(&mut self, now: u32, cmd: u8, cdb: &[u8; 12]) -> Gate {
        if cmd != PACKET {
            return Gate::Serve;
        }
        let op = cdb[0];
        if advances(op) {
            self.tick(now);
        }
        if self.on {
            let p = self.phase(now);
            return match not_ready_answer(cdb) {
                Nr::NotReady => {
                    let (a, q) = not_ready_asc(p);
                    Gate::Check(SENSE_NOT_READY, a, q)
                }
                Nr::Illegal => Gate::Check(SENSE_ILLEGAL, ASC_BAD_FIELD.0, ASC_BAD_FIELD.1),
                Nr::Serve => Gate::Serve,
            };
        }
        if self.ua && advances(op) && op != OP_GDEMU {
            self.ua = false;
            return Gate::Check(SENSE_UA, ASC_CHANGED.0, ASC_CHANGED.1);
        }
        Gate::Serve
    }
}

/// The SECNR low byte at the window's end: the format | paused with a
/// medium (stock `0xX1`), NO DISC `0x07` without (`discimg::atapi::
/// swap_secnr` in `Done`).
pub const fn done_secnr(medium: bool, fmt: u8) -> u8 {
    if medium {
        (fmt & 0xF0) | DRIVE_PAUSE
    } else {
        DRIVE_NODISC
    }
}

// ---- the button ----------------------------------------------------------------------------------

/// A button event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    None,
    /// Released before [`LONG_MS`]: held this many ms.
    Short(u32),
    /// Held [`LONG_MS`] (once a press, while still held): ms held.
    Long(u32),
}

/// Press / release tracking on `b4::Btn`'s sampling (every `BTN_GAP_MS`,
/// `BTN_SAMPLES` equal looks to change state, the idle level from boot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub idle_high: bool,
    pub t_last: u32,
    pub down: bool,
    /// Looks in a row at the other level than `down` says.
    pub run: u32,
    /// The first look of the run that changed the state.
    pub t_run0: u32,
    /// When the press began (its first pressed look).
    pub t_down: u32,
    pub long_sent: bool,
}
impl Press {
    pub const fn new(idle_high: bool) -> Press {
        Press { idle_high, t_last: 0, down: false, run: 0, t_run0: 0, t_down: 0, long_sent: false }
    }
    /// R211 (T6): the button is still held from before the service (held
    /// through a resident update, `b4::still_held`). It starts as a press
    /// already reported, so its release is neither a switch nor (held on) a
    /// quiesce; the next press after it counts as usual.
    pub const fn new_held(idle_high: bool) -> Press {
        Press { idle_high, t_last: 0, down: true, run: 0, t_run0: 0, t_down: 0, long_sent: true }
    }
    /// One look at the pad (`high` its level) at `now` ms.
    pub fn poll(&mut self, now: u32, high: bool) -> Ev {
        if now.wrapping_sub(self.t_last) < BTN_GAP_MS {
            return Ev::None;
        }
        self.t_last = now;
        let pressed = high != self.idle_high;
        if pressed != self.down {
            if self.run == 0 {
                self.t_run0 = now;
            }
            self.run += 1;
        } else {
            self.run = 0;
        }
        if self.run >= BTN_SAMPLES {
            self.run = 0;
            self.down = pressed;
            if pressed {
                self.t_down = self.t_run0;
                self.long_sent = false;
            } else {
                let held = self.t_run0.wrapping_sub(self.t_down);
                if !self.long_sent {
                    return Ev::Short(held);
                }
                return Ev::None;
            }
        }
        if self.down && !self.long_sent {
            let held = now.wrapping_sub(self.t_down);
            if held >= LONG_MS {
                self.long_sent = true;
                return Ev::Long(held);
            }
        }
        Ev::None
    }
}

// ---- the flash record's button word (`b4::FR_BTN`) ------------------------------------------------

/// `FR_BTN` bits 10..15: button switches this boot (saturating), 16..22:
/// the folder the last one went to (127: 127 and above), 23: it ended with
/// no image. Bits 0..9 are b4v4's (boot lows, idle level, quiesce).
pub const fn fr_btn_sw(nsw: u32, to: u16, empty: bool) -> u32 {
    let n = if nsw > 63 { 63 } else { nsw };
    let to = if to > 127 { 127 } else { to };
    n << 10 | (to as u32) << 16 | (empty as u32) << 23
}
