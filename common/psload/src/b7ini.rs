//! b7v4: what B4 does with `GDEMU.INI` (plan `docs/research/ag16k-b7-plan.md`
//! §2.4), as pure rules over plain numbers (the file itself is parsed by
//! `gamecfg::ini`; this crate does not depend on it).
//!
//! Stock GDEMU 6.0 (our records only): `open_time` / `detect_time` are the
//! two phases of the disc-change window, 500 / 250 ms when the keys are
//! absent (R135), the file's values when present (150 / 150 R119, 600 / 300
//! R129); `reset_goto` is the folder loaded at power-on and at a reset
//! (R129; a folder that does not boot leaves the console without a menu).
//!
//! B4's rules (b7v4):
//!
//! - **The window** ([`window`]): a build override (`NETGD_B7_OPEN_MS` /
//!   `NETGD_B7_DETECT_MS`) wins, else the file's key, else stock's 500 /
//!   250. Each length is clamped to [`TIME_MIN`]..=[`TIME_MAX`] (the
//!   documented range; `gamecfg` clamps the file's values the same way).
//! - **The power-on folder** ([`boot`]): GPBR5's explicit folder (the host's
//!   override over SWD, a debug tool's choice) wins and has no fallback (as
//!   before b7v4); else `reset_goto` when it names a folder B4 can serve
//!   (1..=99), with the build's folder (`NETGD_B4_DIR`, else 01) as the
//!   fallback when it does not mount -- the drive is never left empty at
//!   boot because of the file; else the build's folder. `reset_goto = 0`,
//!   absent, or 100..=9999: the build's folder (logged).
//! - **A Dreamcast reset** (a DC_RSTn fall while serving, [`reset_target`]):
//!   back to `reset_goto` with the window, only when the build allows it
//!   (`NETGD_B7_RESET_GOTO`), the file set a usable `reset_goto`, and the
//!   boot folder did not come from GPBR5. Already there: nothing. The
//!   GDmenu paths (`52 82` / `52 81`) are not affected (their `52 82 0` still
//!   means the GPBR5 / build folder, not `reset_goto`).
//!
//! No file, or a file without these keys: exactly b7v3.

use crate::b4;
use crate::run6h::GD_DIR_MAX;

/// The window's length range, ms (the GDEMU documentation's, `gamecfg::ini`).
pub const TIME_MIN: u32 = 150;
pub const TIME_MAX: u32 = 5_000;
/// Bytes of the file B4 reads at most (the rest is ignored, logged).
pub const READ_MAX: u32 = 8 * 512;
/// The line buffer (a longer line is dropped whole by `gamecfg`).
pub const LINE_MAX: usize = 160;

/// The parts of a parsed `GDEMU.INI` B4 uses (`None`: the key is absent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IniIn {
    pub found: bool,
    pub open_ms: Option<u32>,
    pub detect_ms: Option<u32>,
    /// 0 = disabled / absent.
    pub reset_goto: u16,
}
/// No file.
pub const NO_INI: IniIn = IniIn { found: false, open_ms: None, detect_ms: None, reset_goto: 0 };

const fn clamp_ms(v: u32) -> u32 {
    if v < TIME_MIN {
        TIME_MIN
    } else if v > TIME_MAX {
        TIME_MAX
    } else {
        v
    }
}

/// Where a window length came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// Stock's default (500 / 250, R135).
    Stock = 0,
    Ini = 1,
    /// The build's `NETGD_B7_*_MS`.
    Build = 2,
}

/// One length: build override > the file's key > stock's.
pub const fn len_ms(build: Option<u32>, ini: Option<u32>, stock: u32) -> (u32, Src) {
    match (build, ini) {
        (Some(b), _) => (clamp_ms(b), Src::Build),
        (None, Some(i)) => (clamp_ms(i), Src::Ini),
        (None, None) => (stock, Src::Stock),
    }
}

/// (open, detect) ms and their sources.
pub const fn window(build_open: Option<u32>, build_detect: Option<u32>, ini: &IniIn) -> ((u32, Src), (u32, Src)) {
    (
        len_ms(build_open, ini.open_ms, crate::b7sw::OPEN_MS),
        len_ms(build_detect, ini.detect_ms, crate::b7sw::DETECT_MS),
    )
}

/// `reset_goto` as a folder B4 can serve (1..=9999; b7v4..b7v6: 1..=99),
/// else None.
pub const fn goto_dir(reset_goto: u16) -> Option<u16> {
    if reset_goto >= 1 && reset_goto <= GD_DIR_MAX {
        Some(reset_goto)
    } else {
        None
    }
}

/// GPBR5's explicit folder (a valid override word whose folder bits are
/// not 0), else None (`b4::cfg`'s rules).
pub const fn host_dir(host_word: u32) -> Option<u16> {
    let c = b4::cfg(host_word, 1);
    if c.host && host_word & b4::HOST_DIR_MASK != 0 {
        Some(c.dir)
    } else {
        None
    }
}

/// Where the power-on folder came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootSrc {
    /// The build's folder (`NETGD_B4_DIR`, else 01; or GPBR5 with folder 0).
    Build = 0,
    /// GDEMU.INI `reset_goto`.
    Ini = 1,
    /// GPBR5's explicit folder.
    Host = 2,
}

/// The power-on folder to try first and the one to try if it does not
/// mount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub first: u16,
    pub fallback: Option<u16>,
    pub src: BootSrc,
}

/// The power-on folder: `host` = [`host_dir`], `build` = `b4::cfg(..).dir`
/// (GPBR5 with folder 0, else the build's folder, always 1..=9999).
pub const fn boot(host: Option<u16>, reset_goto: u16, build: u16) -> Boot {
    if let Some(h) = host {
        return Boot { first: h, fallback: None, src: BootSrc::Host };
    }
    match goto_dir(reset_goto) {
        Some(g) if g != build => Boot { first: g, fallback: Some(build), src: BootSrc::Ini },
        Some(g) => Boot { first: g, fallback: None, src: BootSrc::Ini },
        None => Boot { first: build, fallback: None, src: BootSrc::Build },
    }
}

/// The boot mount: `mount(n)` tries folder `n` (true: it serves a disc).
/// Some((folder, fell_back)), or None when neither mounts (the caller's
/// escape, as before b7v4).
pub fn boot_mount(b: &Boot, mut mount: impl FnMut(u16) -> bool) -> Option<(u16, bool)> {
    if mount(b.first) {
        return Some((b.first, false));
    }
    match b.fallback {
        Some(f) if mount(f) => Some((f, true)),
        _ => None,
    }
}

/// [`IniIn`] from `gamecfg::ini::Ini`'s fields (the firmware's conversion).
pub const fn ini_in(found: bool, open_set: bool, open: u16, detect_set: bool, detect: u16, reset_goto: u16) -> IniIn {
    IniIn {
        found,
        open_ms: if found && open_set { Some(open as u32) } else { None },
        detect_ms: if found && detect_set { Some(detect as u32) } else { None },
        reset_goto: if found { reset_goto } else { 0 },
    }
}

/// The folder a Dreamcast reset switches to (None: the reset changes no
/// disc). `enabled`: the build switch; `src`: where the boot folder came
/// from ([`reset_act`] then compares it with what is served).
pub const fn reset_target(enabled: bool, reset_goto: u16, src: BootSrc) -> Option<u16> {
    if !enabled || matches!(src, BootSrc::Host) {
        return None;
    }
    goto_dir(reset_goto)
}

/// What to do with a reset's target given the drive's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RstAct {
    /// Not armed.
    Off,
    /// `reset_goto` is already served (with a disc): nothing (stock: a switch
    /// to the same folder does nothing, R160).
    Same,
    /// Switch to this folder, with the window.
    Go(u16),
}
pub const fn reset_act(target: Option<u16>, cur: u16, empty: bool) -> RstAct {
    match target {
        None => RstAct::Off,
        Some(n) if n == cur && !empty => RstAct::Same,
        Some(n) => RstAct::Go(n),
    }
}

/// R242: after a host disc switch (`52 82`, GOOD) the first DC_RSTn fall
/// within this many ms is the host handing off to the new disc (netgd-menu
/// started from GDmenu: KOS `arch_menu` / `arch_reboot` end in a hard
/// reset), not a reset back to `reset_goto`. 8 s: the KOS exit and the
/// reset come well within it after the `52 82` reply; a reset pressed in
/// the new game's first 8 s boots that game again (once).
pub const GD_GRACE_MS: u32 = 8_000;

/// A DC_RSTn fall at `t_fall` (ms, wrapping) skips the reset switch: armed
/// (`goto`), a host switch at `t_gd` not yet followed by a fall (the caller
/// clears it on every fall), and within [`GD_GRACE_MS`].
pub const fn rst_skip(goto: Option<u16>, t_gd: Option<u32>, t_fall: u32) -> bool {
    match (goto, t_gd) {
        (Some(_), Some(t)) => t_fall.wrapping_sub(t) < GD_GRACE_MS,
        _ => false,
    }
}

// ---- the flash record's button word (`b4::FR_BTN` bits 24..31) ------------------------------------

/// `FR_BTN` bits 24..31 (b7v4): 24 GDEMU.INI found, 25 the reset switch
/// armed, 26 the boot folder is `reset_goto`'s, 27 `reset_goto`'s folder
/// did not mount at boot (the fallback served), 28..31 reset switches done
/// this boot (saturating at 15). Bits 0..23 are b4v4's / b7v3's.
pub const fn fr_ini(found: bool, armed: bool, boot_ini: bool, fell_back: bool, ngoto: u32) -> u32 {
    let n = if ngoto > 15 { 15 } else { ngoto };
    (found as u32) << 24 | (armed as u32) << 25 | (boot_ini as u32) << 26 | (fell_back as u32) << 27 | n << 28
}
