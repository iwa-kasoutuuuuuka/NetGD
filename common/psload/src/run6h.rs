//! `ps-run6h`: boot stage B3 (`docs/research/ag16k-b3-plan.md`), the
//! harness that serves a real GDI from the SD card to the Dreamcast BIOS.
//! E2's table (`run6e`) and E3's DMA data phase (`run6g`) answer the
//! protocol; this file is the pure part B3 adds:
//!
//! - its own variant word (folder 01..99, PS stage, SMC on / off, the
//!   policies) and the E2 / E3 variant it maps to ([`eff_variant`]);
//! - the disc built from the parsed GDI ([`HDisc`]): TOC areas 0 / 1,
//!   REQ_SES, REQ_STAT, the lead-out, the boot area (as
//!   `discimg::atapi` answers a GDI; host tests compare byte for byte);
//! - the plan of a command ([`plan_h`]): CD_READ (DMA or PIO) against the
//!   real tracks (data-only Mode 1 2048 from 2048 / 2352 tracks), ATA NOP /
//!   DEVICE RESET, everything else E2's table with the GD format;
//! - where a sector's 2048 bytes are in its track file ([`locate`]);
//! - the window of whole sectors one FIFO chunk needs ([`window`]);
//! - the limits (no 16-sector / 4-read / 6.6 s cap: a read of any length
//!   inside one track, bounded by time) and the per-read records.
//!
//! Sector contents come from the user's card at run time; nothing here
//! holds disc data.

pub use crate::run6g::*;

// ---- the variant (GPBR2) ---------------------------------------------------------------------------

/// Bits 1:0: the run's length. 0 = [`RUN_MS`] / [`QUIET_MS`], 1 =
/// [`RUN_SHORT_MS`] / [`QUIET_SHORT_MS`]; 2, 3 reserved.
pub const VH_OBS_MASK: u32 = 0x3;
/// Bits 5:4: the first TEST UNIT READY (E2's bits 5:4, same values).
pub const VH_TUR_MASK: u32 = VAR_E2_TUR_MASK;
/// Bits 11:8: E2 / E3's stop stage (0 none .. 6 after the first DMA read).
pub const VH_STAGE_MASK: u32 = VAR_E2_STAGE_MASK;
/// Bit 12: 0x71 stops (default: CHECK 5/20/00 and go on).
pub const VH_SEC_STOP: u32 = 1 << 12;
/// Bit 13 (B5): answer the GDEMU-compatible menu command `0x52`
/// ([`OP_GDEMU`]: version, mount by number, next / previous) that GDmenu
/// and openMenu send. Off (B3, B4 before B5): `0x52` is an unknown opcode.
pub const VH_GDEMU: u32 = 1 << 13;
/// Bit 14: an unknown opcode stops (default: CHECK 5/20/00 and go on).
pub const VH_UNK_STOP: u32 = 1 << 14;
/// Bit 15: SET_MODE stops (E2's bit 15).
pub const VH_SETMODE_STOP: u32 = VAR_E2_SETMODE_STOP;
/// Bit 16: ATA NOP (0x00) is answered ABORTED (ERROR 0x04, STATUS 0x51,
/// as ATA and flycast do). Default: GOOD 0x50 (`ide.rs`: the v5.5 firmware
/// on hardware; the BIOS retried forever on ABRT there).
pub const VH_NOP_ABRT: u32 = 1 << 16;
/// Bit 17: never use the SMC: every FIFO push bit-banged (E3's way).
pub const VH_NO_SMC: u32 = 1 << 17;
/// Bit 18: a DMA CD_READ gets E2's answer (run6g's bit 18).
pub const VH_DMA_OFF: u32 = VAR_G_DMA_OFF;
/// Bit 19: the bit-banged pushes at E3's fast timing (run6g's bit 19).
pub const VH_FAST: u32 = VAR_G_FAST;
/// Bits 22:20: the v55s load's PS stage = 4 - value (`psload::b1`
/// stages; 0 = stage 4, the fastest B1 passed; 4 = stage 0, the harness
/// speed). 5..7 reserved.
pub const VH_PS_SHIFT: u32 = 20;
pub const VH_PS_MASK: u32 = 0x7 << VH_PS_SHIFT;
/// Bits 30:24: the folder of the GDI (1..99; 0 = 01).
pub const VH_DIR_SHIFT: u32 = 24;
pub const VH_DIR_MASK: u32 = 0x7F << VH_DIR_SHIFT;
pub const VH_KNOWN: u32 = VH_OBS_MASK
    | VH_TUR_MASK
    | VH_STAGE_MASK
    | VH_SEC_STOP
    | VH_UNK_STOP
    | VH_GDEMU
    | VH_SETMODE_STOP
    | VH_NOP_ABRT
    | VH_NO_SMC
    | VH_DMA_OFF
    | VH_FAST
    | VH_PS_MASK
    | VH_DIR_MASK;
const _: () = assert!(VH_KNOWN == 0x7F7F_FF33);

pub const fn vh_dir(v: u32) -> u8 {
    let d = ((v & VH_DIR_MASK) >> VH_DIR_SHIFT) as u8;
    if d == 0 {
        1
    } else {
        d
    }
}
pub const fn vh_ps_stage(v: u32) -> usize {
    4 - ((v & VH_PS_MASK) >> VH_PS_SHIFT) as usize
}
pub const fn vh_smc(v: u32) -> bool {
    v & VH_NO_SMC == 0
}
/// Is `v` a variant a `ps-run6h` build knows?
pub const fn variant_ok_h(v: u32) -> bool {
    v & !VH_KNOWN == 0
        && v & VH_OBS_MASK <= 1
        && var_stage(v) <= STAGE_AFTER_DMA
        && (v & VH_PS_MASK) >> VH_PS_SHIFT <= 4
        && (v & VH_DIR_MASK) >> VH_DIR_SHIFT <= 99
}
/// The E2 / E3 variant the shared code sees: the observation, the TUR
/// mode, the stop stage, SET_MODE, DMA off and fast as given; 0x71 and
/// unknown opcodes CHECK unless bits 12 / 14 ask to stop; the disc D3
/// (GD format 0x80; its fake tracks are never used: TOC, REQ_SES,
/// REQ_STAT and every CD_READ are [`plan_h`]'s).
pub const fn eff_variant(v: u32) -> u32 {
    let mut e = v & (VH_OBS_MASK | VH_TUR_MASK | VH_STAGE_MASK | VH_SETMODE_STOP | VH_DMA_OFF | VH_FAST);
    if v & VH_SEC_STOP == 0 {
        e |= 1 << VAR_E2_SEC_SHIFT;
    }
    if v & VH_UNK_STOP == 0 {
        e |= VAR_E2_UNK_CHECK;
    }
    e | 3 << VAR_E2_DISC_SHIFT
}
const _: () = {
    assert!(variant_ok_h(0) && variant_ok_g(eff_variant(0)) && eff_variant(0) == 0x0030_5000);
    assert!(vh_dir(0) == 1 && vh_dir(7 << VH_DIR_SHIFT) == 7 && vh_ps_stage(0) == 4 && vh_ps_stage(4 << VH_PS_SHIFT) == 0);
    assert!(!variant_ok_h(100 << VH_DIR_SHIFT) && !variant_ok_h(5 << VH_PS_SHIFT) && !variant_ok_h(1 << 31) && !variant_ok_h(2));
    assert!(variant_ok_g(eff_variant(VH_KNOWN & !VH_STAGE_MASK & !VH_OBS_MASK)));
};
/// [`eff_variant`] for disc `hd`: a CDI is E2's D2 (CD-ROM XA, SECNR 0x2_)
/// when it has a Mode 2 track, else D1 (CD-ROM, 0x1_): the format nibble
/// is what sends the BIOS down the CD path (F2 §8.2; GD 0x80 the GD path).
/// TOC, REQ_SES, REQ_STAT and CD_READ stay [`plan_h`]'s.
/// B5v4: [`eff_variant`] with E2's D7 (no disc, SECNR 0x07): a `0x52` step
/// that landed on a folder whose image does not mount ([`plan_h`] answers
/// NOT READY / MEDIUM NOT PRESENT but for REQ_ERROR and `0x52`).
pub const fn eff_variant_empty(v: u32) -> u32 {
    (eff_variant(v) & !(7 << VAR_E2_DISC_SHIFT)) | 7 << VAR_E2_DISC_SHIFT
}
pub fn eff_variant_hd(v: u32, hd: &HDisc) -> u32 {
    let e = eff_variant(v);
    if !hd.cdi {
        return e;
    }
    let dk = if hd.fmt() == 0x20 { 2 } else { 0 };
    (e & !(7 << VAR_E2_DISC_SHIFT)) | dk << VAR_E2_DISC_SHIFT
}
/// The run's length and the quiet end (no command for this long after at
/// least one) of variant `v`.
pub const RUN_MS: u32 = 120_000;
pub const QUIET_MS: u32 = 20_000;
pub const RUN_SHORT_MS: u32 = 60_000;
pub const QUIET_SHORT_MS: u32 = 10_000;
pub const fn run_ms(v: u32) -> u32 {
    if v & VH_OBS_MASK == 0 {
        RUN_MS
    } else {
        RUN_SHORT_MS
    }
}
pub const fn quiet_ms(v: u32) -> u32 {
    if v & VH_OBS_MASK == 0 {
        QUIET_MS
    } else {
        QUIET_SHORT_MS
    }
}
/// The tests' budget (CONF_DONE to nCONFIG low, run4's `HOLD_HARD_MS` for
/// this build), and the whole run after the 10 s wait (the SD part, the
/// gate, the load, the tests).
pub const TESTS_H_MS: u32 = RUN_MS + 30_000;
pub const HOLD_H_MS: u32 = TESTS_H_MS + 5_000;
pub const LOAD_LIMIT_H_MS: u32 = HOLD_H_MS + 60_000;
const _: () = assert!(
    (crate::run4::BUDGET_MS - crate::run4::TESTS_MS) + HOLD_H_MS as u64 + 20_000 <= LOAD_LIMIT_H_MS as u64,
    "B3: the gate, the load and the tests fit the deadline"
);

// ---- the disc (the GDI) ----------------------------------------------------------------------------

/// Tracks of a GDI at most (a GD has 3 or more; games with CD-DA ~30).
pub const NTRK_H: usize = 64;
/// One track: number, first LBA, sectors (GDI: file size / sector size;
/// CDI: the descriptor's count), CTRL (4 data, 0 audio), the stored sector
/// size (GDI 2048 / 2352; a CDI also 2336), the mode (`m`: [`HM_CTRL`] for a
/// GDI, else [`hm_cd`] of the CDI track's mode) and the CDI session (0 for a
/// GDI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct HTrk {
    pub no: u8,
    pub ctrl: u8,
    pub ss: u16,
    pub lba: u32,
    pub count: u32,
    pub m: u8,
    pub ses: u8,
}
/// `HTrk::m`: a GDI track (data = CTRL bit 2, data is Mode 1).
pub const HM_CTRL: u8 = 0;
/// `HTrk::m` of a CDI track whose mode is `tm` (`run6e::TM_*`, the same
/// values as `discimg::TRACK_*`).
pub const fn hm_cd(tm: u8) -> u8 {
    1 + tm
}
pub const HTRK0: HTrk = HTrk { no: 0, ctrl: 0, ss: 0, lba: 0, count: 0, m: HM_CTRL, ses: 0 };
impl HTrk {
    /// A CDI track from its descriptor (`discimg::TrackDesc`: number, ctrl,
    /// sector size, start LBA, count, mode `TRACK_*`, session).
    pub const fn cd(no: u8, ctrl: u8, ss: u16, lba: u32, count: u32, tm: u8, ses: u8) -> HTrk {
        HTrk { no, ctrl, ss, lba, count, m: hm_cd(tm), ses }
    }
    pub const fn data(&self) -> bool {
        match self.m {
            HM_CTRL => self.ctrl & 4 != 0,
            m => m != hm_cd(TM_AUDIO),
        }
    }
    /// The sector mode (`TM_*`): a GDI's data tracks are Mode 1.
    pub const fn tmode(&self) -> u8 {
        match self.m {
            HM_CTRL => {
                if self.ctrl & 4 != 0 {
                    TM_MODE1
                } else {
                    TM_AUDIO
                }
            }
            m => m - 1,
        }
    }
    /// Where the 2048 user-data bytes start in a stored sector: 0 (2048),
    /// 16 (2352 Mode 1: sync + header), 24 (2352 Mode 2: + the 8-byte
    /// subheader), 8 (2336 Mode 2: the subheader).
    pub const fn user_off(&self) -> u32 {
        match (self.ss, self.tmode()) {
            (2352, TM_MODE2) => 24,
            (2352, _) => 16,
            (2336, _) => 8,
            _ => 0,
        }
    }
    pub const fn fad(&self) -> u32 {
        self.lba + 150
    }
    pub const fn end_fad(&self) -> u32 {
        self.lba + self.count + 150
    }
}
/// The disc: a GDI (`cdi` false: a GD-ROM, sessions and areas fixed) or a
/// CDI (a CD-ROM / CD-ROM XA: `nses` sessions, the boot area at the first
/// track of the last session, `boot_no`).
#[derive(Clone, Copy, Debug)]
pub struct HDisc {
    pub nt: u8,
    pub t: [HTrk; NTRK_H],
    pub cdi: bool,
    pub nses: u8,
    pub boot_no: u8,
}
pub const HDISC0: HDisc = HDisc { nt: 0, t: [HTRK0; NTRK_H], cdi: false, nses: 0, boot_no: 0 };
/// An empty CDI disc of `nses` sessions booting from track `boot_no`
/// (`discimg::cdi::CdiInfo`); tracks are pushed after.
pub const fn hdisc_cdi(nses: u8, boot_no: u8) -> HDisc {
    HDisc { nt: 0, t: [HTRK0; NTRK_H], cdi: true, nses, boot_no }
}
/// Why a GDI cannot be served (`PF b3 gdi r=`).
pub const GDI_OK: u8 = 0;
pub const GDI_EMPTY: u8 = 1;
pub const GDI_MANY: u8 = 2;
pub const GDI_ORDER: u8 = 3;
pub const GDI_SIZE: u8 = 4;
pub const GDI_NUMBER: u8 = 5;
/// A track's file is not in the folder (the firmware's own check).
pub const GDI_MISSING: u8 = 6;
/// A track whose FADs do not fit 24 bits (a malformed .gdi).
pub const GDI_RANGE: u8 = 7;
/// The last FAD a track may reach (CD_READ carries 24 bits).
pub const FAD_MAX: u32 = 0x00FF_FFFF;
impl HDisc {
    pub fn tracks(&self) -> &[HTrk] {
        &self.t[..self.nt as usize]
    }
    /// Add a track (in the .gdi's order). Errors: too many tracks, a
    /// number not 1..99 or not above the last, a start below the last
    /// track's, a sector size other than 2048 / 2352. (A file longer than
    /// the gap to the next track is allowed: the later track wins there.)
    pub fn push(&mut self, t: HTrk) -> Result<(), u8> {
        if self.nt as usize >= NTRK_H {
            return Err(GDI_MANY);
        }
        if t.no == 0 || t.no > 99 {
            return Err(GDI_NUMBER);
        }
        if t.ss != 2048 && t.ss != 2352 && !(self.cdi && t.ss == 2336) {
            return Err(GDI_SIZE);
        }
        // lba + 150 + count must not wrap (or pass 24 bits).
        if t.lba > FAD_MAX - 150 || t.count > FAD_MAX - 150 - t.lba {
            return Err(GDI_RANGE);
        }
        if let Some(l) = self.tracks().last() {
            if t.no <= l.no || t.lba < l.lba {
                return Err(GDI_ORDER);
            }
        }
        self.t[self.nt as usize] = t;
        self.nt += 1;
        Ok(())
    }
    /// A GD: 3 tracks or more, track 3 data (the HD area's first). A CDI:
    /// a track, and the boot track a data track; B5v4: or no data track at
    /// all (an audio CD: stock mounts folder 11's audio-only CDI, SECNR
    /// format 1, LOG R148 / R150).
    pub fn check(&self) -> u8 {
        if self.cdi {
            match self.tracks().iter().find(|t| t.no == self.boot_no) {
                Some(t) if t.data() => GDI_OK,
                _ if self.nt != 0 && !self.tracks().iter().any(|t| t.data()) => GDI_OK,
                _ => GDI_EMPTY,
            }
        } else if self.nt < 3 {
            GDI_EMPTY
        } else {
            GDI_OK
        }
    }
    /// `discimg::atapi::gdi_boot_area_lba`: the first track numbered 3 or
    /// more, else 45000. A CDI: `cdi_boot_area_lba` (the boot track, else
    /// the first).
    pub fn boot_lba(&self) -> u32 {
        if self.cdi {
            return self
                .tracks()
                .iter()
                .find(|t| t.no == self.boot_no)
                .or_else(|| self.tracks().first())
                .map_or(0, |t| t.lba);
        }
        self.tracks().iter().find(|t| t.no >= 3).map_or(45_000, |t| t.lba)
    }
    /// SECNR's / REQ_STAT's format (`discimg::atapi::disc_format`): GD-ROM
    /// 0x80; a CDI with a Mode 2 track CD-ROM XA 0x20, else CD-ROM 0x10.
    pub fn fmt(&self) -> u8 {
        if !self.cdi {
            0x80
        } else if self.tracks().iter().any(|t| t.tmode() == TM_MODE2) {
            0x20
        } else {
            0x10
        }
    }
    /// `discimg::atapi::leadout_lba`: the last track's end.
    pub fn leadout_lba(&self) -> u32 {
        self.tracks().last().map_or(549_150, |t| t.lba + t.count)
    }
    /// The track holding `fad` (the last that starts at or before it).
    pub fn track_at(&self, fad: u32) -> Option<&HTrk> {
        self.index_at(fad).map(|i| &self.t[i])
    }
    pub fn index_at(&self, fad: u32) -> Option<usize> {
        self.tracks().iter().rposition(|t| fad >= t.fad()).filter(|&i| fad < self.t[i].end_fad())
    }
}

/// GET_TOC (408 bytes) of `area` (0 low density, 1 high density) as
/// `discimg::atapi::build_toc(.., is_cdi, boot_lba, area, ..)`: a CDI has
/// no areas (every area gets all its tracks).
pub fn toc_h(hd: &HDisc, area: u8, o: &mut [u8]) {
    o[..REPLY_MAX].fill(0xFF);
    let boot = hd.boot_lba();
    let ca = |c: u8| c << 4 | 1;
    let mut first: Option<&HTrk> = None;
    let mut last: Option<&HTrk> = None;
    for t in hd.tracks() {
        let hdz = t.lba >= boot;
        if !hd.cdi && (area == 0) == hdz {
            continue;
        }
        let i = (t.no as usize - 1) * 4;
        o[i] = ca(t.ctrl);
        let f = t.fad();
        o[i + 1] = (f >> 16) as u8;
        o[i + 2] = (f >> 8) as u8;
        o[i + 3] = f as u8;
        if first.is_none() {
            first = Some(t);
        }
        last = Some(t);
    }
    if let (Some(f), Some(l)) = (first, last) {
        let lo = l.end_fad();
        o[396..408].copy_from_slice(&[
            ca(f.ctrl),
            f.no,
            0,
            0,
            ca(l.ctrl),
            l.no,
            0,
            0,
            ca(l.ctrl),
            (lo >> 16) as u8,
            (lo >> 8) as u8,
            lo as u8,
        ]);
    }
}
/// A GD's sessions (REQ_SES 0).
pub const NSES_GD: u8 = 2;
/// REQ_SES (6 bytes) of session `s` as `discimg::atapi::req_ses_reply(..,
/// is_cdi, boot_lba, sessions, s, status)`: 0 the count and the lead-out,
/// 1 the first low-density track (a CDI: its first track), a CDI's session
/// 2.. its first track; anything else None (CHECK 5/24/00).
pub fn ses_h(hd: &HDisc, s: u8, status: u8) -> Option<[u8; 6]> {
    let boot = hd.boot_lba();
    let (no, fad) = match s {
        0 => (if hd.cdi { hd.nses } else { NSES_GD }, hd.leadout_lba() + 150),
        1 => {
            let t = if hd.cdi { hd.tracks().first()? } else { hd.tracks().iter().find(|t| t.lba < boot)? };
            (t.no, t.fad())
        }
        n if hd.cdi && n >= 2 && hd.tracks().iter().any(|t| t.ses != 0) => {
            let t = hd.tracks().iter().find(|t| t.ses == n)?;
            (t.no, t.fad())
        }
        2 if hd.cdi && hd.nses >= 2 => {
            let t = hd.tracks().iter().find(|t| t.lba >= boot)?;
            (t.no, t.fad())
        }
        _ => return None,
    };
    Some([status, 0, no, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8])
}
/// REQ_STAT (10 bytes) at the head: E2's form with the GDI's tracks.
pub fn stat_h(hd: &HDisc, d: &Drv, o: &mut [u8]) {
    let (ca, no) = match hd.track_at(d.head) {
        Some(t) => (t.ctrl << 4 | 1, t.no),
        None => (0x41, hd.tracks().iter().rev().find(|t| t.fad() <= d.head).map_or(1, |t| t.no)),
    };
    o[..10].copy_from_slice(&[
        d.drv,
        hd.fmt() | 0x0F,
        ca,
        no,
        1,
        (d.head >> 16) as u8,
        (d.head >> 8) as u8,
        d.head as u8,
        0,
        0,
    ]);
}

/// Where the 2048 user-data bytes of the sector at `fad` are: (track
/// index, byte offset from the track's first stored sector; a GDI track's
/// file starts there, a CDI's track at its `file_offset` in the image). A
/// 2352 GDI file holds Mode 1 raw sectors (12 sync + 4 header, then the
/// data); a CDI's track as [`HTrk::user_off`].
pub fn locate(hd: &HDisc, fad: u32) -> Option<(usize, u32)> {
    let i = hd.index_at(fad)?;
    let t = &hd.t[i];
    let k = fad - t.fad();
    let off = k * t.ss as u32 + t.user_off();
    Some((i, off))
}

// ---- the plan ----------------------------------------------------------------------------------------

pub const ATA_NOP: u8 = 0x00;
pub const ATA_DEVICE_RESET: u8 = 0x08;
/// ATA's aborted command: ERROR ABRT, STATUS DRDY | DSC | ERR.
pub const ERR_ABRT: u8 = 0x04;
pub const ST_ABRT: u8 = 0x51;
/// ASC 0x21: logical block address out of range.
pub const ASC_RANGE: u8 = 0x21;
/// A DMA read of at most this many sectors (one track's worth of a big
/// file; the time limits bound it anyway), a PIO read of at most E2's 16.
pub const MAX_SECTORS_DMA: u32 = 0x1_0000;
pub const MAX_SECTORS_PIO: u32 = MAX_SECTORS;

/// What a `ps-run6h` build does with one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HAct {
    /// E2's act (a `Read` is a PIO read from the card).
    E2(Act),
    /// The DMA data phase of `cnt` sectors from `fad`, from the card.
    Dma { fad: u32, cnt: u32 },
    /// R224: a read outside `rd`'s form (`cdrd::rd_x`; never from
    /// [`plan_h`]).
    Var(crate::cdrd::VRd),
    /// ATA DEVICE RESET: the ATAPI signature, ERROR 0x01, STATUS 0x00, no
    /// INTRQ (`ide.rs` `CMD_DEVICE_RESET`, without its re-detect).
    DevReset,
    /// `0x52` mount / step ([`VH_GDEMU`]): the firmware changes the served
    /// folder, then completes GOOD (or CHECK 5/24/00 when there is no such
    /// folder with an image; the disc stays).
    Gdemu(Gd),
}
/// A GDEMU-compatible disc switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gd {
    /// `52 82 lo hi`: folder number `lo | hi << 8` (0 = the boot folder).
    Mount(u16),
    /// `52 81 55` / `52 81 44`: the next / previous numbered folder with an
    /// image, wrapping.
    Next,
    Prev,
}

// ---- the GDEMU-compatible menu command (B5) -------------------------------------------------------------

/// The menu command GDmenu / openMenu send to the drive (public: openMenu's
/// `gdemu_sdk.c`; traced with GDmenu v0.6 in flycast, 2026-11-30): CDB
/// byte 1 the sub-command.
pub const OP_GDEMU: u8 = 0x52;
/// `52 00`: data-in, 8 bytes: two little-endian words, the bootloader's and
/// the firmware's version, each `BCD(major) << 24 | BCD(minor) << 16 |
/// BCD(patch) << 8`. GDmenu v0.6 needs a firmware word of 5.13.0 or more
/// (flycast: 5.12.0 and an error both give its "firmware update required"
/// screen and a return to the system menu; 5.13.0 lists the folders).
pub const GD_SUB_VER: u8 = 0x00;
pub const GD_SUB_MOUNT: u8 = 0x82;
pub const GD_SUB_STEP: u8 = 0x81;
pub const GD_STEP_NEXT: u8 = 0x55;
pub const GD_STEP_PREV: u8 = 0x44;
/// The reply generator of `52 00` (`reply_h`).
pub const GEN_GDVER: u8 = 16;
pub const GDVER_LEN: u16 = 8;
/// The GDEMU protocol level answered (the main firmware's `ide.rs`
/// `GDEMU_COMPAT_VERSION`): it claims a GDEMU firmware version, a number
/// the menus compare, nothing else (user decision U-B5-1).
pub const GDEMU_FW: (u8, u8, u8) = (5, 20, 0);
pub const GDEMU_BL: (u8, u8, u8) = (0, 0, 0);
const fn bcd(v: u8) -> u32 {
    ((v / 10 % 10) << 4 | v % 10) as u32
}
/// A version word as `52 00` carries it.
pub const fn gdemu_word(v: (u8, u8, u8)) -> u32 {
    bcd(v.0) << 24 | bcd(v.1) << 16 | bcd(v.2) << 8
}
const _: () = assert!(gdemu_word((5, 13, 0)) == 0x0513_0000 && gdemu_word((5, 20, 0)) == 0x0520_0000);
/// The 8 bytes of `52 00`.
pub const fn gdver_reply() -> [u8; 8] {
    let b = gdemu_word(GDEMU_BL).to_le_bytes();
    let f = gdemu_word(GDEMU_FW).to_le_bytes();
    [b[0], b[1], b[2], b[3], f[0], f[1], f[2], f[3]]
}
fn gdemu(d: &mut Drv, bc: u16, p: &[u8; 12]) -> HAct {
    match (p[1], p[2]) {
        (GD_SUB_VER, _) => {
            // Allocation length 0 = the whole reply (GDmenu sends 0; the
            // main firmware's `send_alloc` does the same).
            let al = (p[3] as u16) << 8 | p[4] as u16;
            HAct::E2(cut_fixed(GEN_GDVER, GDVER_LEN, if al == 0 { GDVER_LEN } else { al }, bc))
        }
        (GD_SUB_MOUNT, _) => HAct::Gdemu(Gd::Mount(p[2] as u16 | (p[3] as u16) << 8)),
        (GD_SUB_STEP, GD_STEP_NEXT) => HAct::Gdemu(Gd::Next),
        (GD_SUB_STEP, GD_STEP_PREV) => HAct::Gdemu(Gd::Prev),
        _ => HAct::E2(check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0)),
    }
}
/// Folders a build can serve (`psload::b4::folder_ok`): numbered folders
/// `01`..`9999` (B7 §2.5: two to four digits, as the original GDEMU; B5..
/// b7v6 took two digits, 01..99).
pub const GD_DIR_MAX: u16 = 9999;

/// Numbered folders one root walk offers ([`GdNear::offer`]: the number a
/// folder's name stands for, `discimg::slot::number_of`, and its first
/// cluster).
pub const GD_BATCH: usize = 16;

/// The [`GD_BATCH`] numbered folders nearest past a bound, in step order
/// (ascending above it, or descending below it), from one walk of the root
/// directory in any order. Two folders with one number (`01` and `001`):
/// the first offered (directory order) is kept.
#[derive(Clone, Copy, Debug)]
pub struct GdNear {
    up: bool,
    /// Exclusive: numbers above it (`up`) or below it.
    bound: u32,
    v: [(u16, u32); GD_BATCH],
    n: usize,
}
impl GdNear {
    /// Numbers above `x`, ascending.
    pub const fn above(x: u16) -> Self {
        GdNear { up: true, bound: x as u32, v: [(0, 0); GD_BATCH], n: 0 }
    }
    /// Numbers below `x` (up to `GD_DIR_MAX + 1`: all), descending.
    pub const fn below(x: u32) -> Self {
        GdNear { up: false, bound: x, v: [(0, 0); GD_BATCH], n: 0 }
    }
    /// A folder numbered `num` whose first cluster is `cl`.
    pub fn offer(&mut self, num: u16, cl: u32) {
        let k = num as u32;
        if num == 0 || num > GD_DIR_MAX || (self.up && k <= self.bound) || (!self.up && k >= self.bound) {
            return;
        }
        let before = |a: u16, b: u16| if self.up { a < b } else { a > b };
        let mut at = self.n;
        for (i, &(m, _)) in self.v[..self.n].iter().enumerate() {
            if m == num {
                return;
            }
            if before(num, m) {
                at = i;
                break;
            }
        }
        if at == GD_BATCH {
            return;
        }
        let end = if self.n < GD_BATCH { self.n } else { GD_BATCH - 1 };
        self.v.copy_within(at..end, at + 1);
        self.v[at] = (num, cl);
        if self.n < GD_BATCH {
            self.n += 1;
        }
    }
    /// The folders found, in step order.
    pub fn items(&self) -> &[(u16, u32)] {
        &self.v[..self.n]
    }
}

/// The folder `0x52` (and the button) switches to. `scan(b)` walks the root
/// directory once and offers every numbered folder to `b`; `has(n, cl)` says
/// whether folder `n` (first cluster `cl`) holds an image (each reads the
/// card, so both are asked lazily, a batch of [`GD_BATCH`] folders a root
/// walk). `cur`: the folder served, `dir0`: the boot folder.
///
/// `Mount(n)`: the n-th folder with an image, ascending (B5v5; 0 = `dir0`),
/// else None (the command is refused, the disc stays). `Next` / `Prev`: the
/// nearest numbered folder with an image after / before `cur`, wrapping;
/// `cur` itself when it is the only one; None when none has. Only folders
/// that exist are visited, so a card with `01`..`99` gives what B5..b7v6's
/// number-by-number search gave.
pub fn gd_target(
    g: Gd,
    cur: u16,
    dir0: u16,
    mut scan: impl FnMut(&mut GdNear),
    mut has: impl FnMut(u16, u32) -> bool,
) -> Option<u16> {
    let mut batch = |b: GdNear| {
        let mut b = b;
        scan(&mut b);
        b
    };
    match g {
        // B5v5 (HW b5-7): `52 82 n` is the n-th image of the list (1-based,
        // ascending folders with an image, the order and skipping of the
        // steps), not the folder number; 0 = the boot folder `dir0`.
        Gd::Mount(0) => {
            if dir0 < 1 || dir0 > GD_DIR_MAX {
                return None;
            }
            let b = batch(GdNear::above(dir0 - 1));
            match b.items().first() {
                Some(&(f, cl)) if f == dir0 && has(f, cl) => Some(f),
                _ => None,
            }
        }
        Gd::Mount(n) => {
            if n > GD_DIR_MAX {
                return None;
            }
            let (mut k, mut x) = (0u16, 0u16);
            loop {
                let b = batch(GdNear::above(x));
                let it = b.items();
                let &(last, _) = it.last()?;
                for &(f, cl) in it {
                    if has(f, cl) {
                        k += 1;
                        if k == n {
                            return Some(f);
                        }
                    }
                }
                if it.len() < GD_BATCH {
                    return None; // that was the last batch
                }
                x = last;
            }
        }
        Gd::Next | Gd::Prev => {
            let up = g == Gd::Next;
            let c = if cur >= 1 && cur <= GD_DIR_MAX { cur } else { 1 };
            // Past `cur` to the end, then (wrapping) from the other end up to
            // `cur` itself.
            for wrap in [false, true] {
                let mut x: u32 = if !wrap { c as u32 } else if up { 0 } else { GD_DIR_MAX as u32 + 1 };
                loop {
                    let b = batch(if up { GdNear::above(x as u16) } else { GdNear::below(x) });
                    let it = b.items();
                    let Some(&(last, _)) = it.last() else { break };
                    for &(f, cl) in it {
                        if wrap && (if up { f > c } else { f < c }) {
                            return None;
                        }
                        if has(f, cl) {
                            return Some(f);
                        }
                    }
                    if it.len() < GD_BATCH {
                        break; // that was the last batch
                    }
                    x = last as u32;
                }
            }
            None
        }
    }
}

fn rd(d: &mut Drv, hd: &HDisc, v: u32, feat: u8, bc: u16, p: &[u8; 12]) -> HAct {
    let ck = |d: &mut Drv, asc: u8| HAct::E2(check(d, SENSE_ILLEGAL, asc, 0));
    let fl = p[1];
    let fad = (p[2] as u32) << 16 | (p[3] as u32) << 8 | p[4] as u32;
    let cnt = (p[8] as u32) << 16 | (p[9] as u32) << 8 | p[10] as u32;
    if cnt == 0 {
        return HAct::E2(GOOD);
    }
    // FAD addressing, user data only, any / Mode 1 / Mode 2 Form 1.
    if fl & 1 != 0 || fl & 0xF0 != 0x20 {
        return ck(d, ASC_BAD_FIELD);
    }
    let want = match (fl >> 1) & 7 {
        0 => None,
        2 => Some(TM_MODE1),
        4 => Some(TM_MODE2),
        _ => return ck(d, ASC_BAD_FIELD),
    };
    // B7: a read refused for its range or its sector type still moves the
    // head to its start (stock R172 / R174, `discimg::atapi::
    // read_head_start`: REQ_STAT / GET_SCD then report that FAD).
    let t = match hd.track_at(fad) {
        Some(t) if fad + cnt <= t.end_fad() => *t,
        _ => {
            d.head = fad;
            return ck(d, ASC_RANGE);
        }
    };
    // A GDI's data tracks are Mode 1; a CDI's as its descriptor says
    // (`discimg::atapi::cd_read_type_mismatch`).
    if !t.data() || matches!(want, Some(m) if m != t.tmode()) {
        d.head = fad;
        return ck(d, ASC_BAD_MODE);
    }
    if feat & 1 != 0 {
        if v & VH_DMA_OFF != 0 {
            return HAct::E2(Act::Stop(WHY_DMA));
        }
        if cnt > MAX_SECTORS_DMA {
            return ck(d, ASC_BAD_FIELD);
        }
        return HAct::Dma { fad, cnt };
    }
    if cnt > MAX_SECTORS_PIO || (bc != 0 && (bc as u32) < SECTOR_BYTES) {
        return ck(d, ASC_BAD_FIELD);
    }
    HAct::E2(Act::Read { fad, cnt: cnt as u16 })
}

/// The plan of one command (`v` the raw B3 variant, `e` its
/// [`eff_variant`], `ndone` DMA reads drained so far): the stop stages
/// first (E2's 2 / 3 / 4, E3's 6); ATA NOP / DEVICE RESET / IDENTIFY /
/// unknown ATA; GET_TOC, REQ_SES, REQ_STAT, CD_READ (0x30) from the GDI;
/// 0x31 CHECK 5/20/00; everything else E2's table; then stage 1.
pub fn plan_h(d: &mut Drv, hd: &HDisc, v: u32, ndone: u32, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32) -> HAct {
    plan_with(d, hd, v, ndone, cmd, feat, bc, p, now, false)
}
/// [`plan_h`]; `x` (R224, `cdrd::plan_x`): CD_READ and CD_READ2 are
/// `cdrd::rd_x`'s (a constant at each caller: a build links one reader).
#[inline(always)]
pub(crate) fn plan_with(d: &mut Drv, hd: &HDisc, v: u32, ndone: u32, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32, x: bool) -> HAct {
    let e = eff_variant_hd(v, hd);
    let stg = var_stage(e);
    let pkt = cmd == PACKET;
    let op = p[0];
    let rdop = pkt && (op == OP_CD_READ || op == OP_CD_READ2);
    if (stg == STAGE_AFTER_DMA && ndone >= 1)
        || (stg == 2 && d.seen & SEEN_TOC != 0)
        || (stg == 3 && d.seen & SEEN_70 != 0)
        || (stg == 4 && rdop)
    {
        return HAct::E2(Act::Stop(WHY_STAGE));
    }
    // B5v4: an empty folder (D7): NOT READY / MEDIUM NOT PRESENT for every
    // packet but REQ_ERROR and `0x52` (E2's D7 rule, before the GDI's own
    // TOC / REQ_SES / CD_READ answers).
    if pkt && d.di as usize == D7_IDX && op != OP_REQ_ERROR && op != OP_GDEMU {
        return HAct::E2(check(d, SENSE_NOT_READY, ASC_NO_MEDIUM, 0));
    }
    let a = if !pkt {
        match cmd {
            ATA_SET_FEATURES => HAct::E2(Act::Done { err: 0, st: ST_ATA_IDLE, ata: true }),
            ATA_NOP if v & VH_NOP_ABRT == 0 => HAct::E2(Act::Done { err: 0, st: ST_ATA_IDLE, ata: true }),
            ATA_DEVICE_RESET => HAct::DevReset,
            _ => HAct::E2(Act::Done { err: ERR_ABRT, st: ST_ABRT, ata: true }),
        }
    } else {
        match op {
            OP_GET_TOC => HAct::E2(cut_fixed(GEN_TOC, REPLY_MAX as u16, (p[3] as u16) << 8 | p[4] as u16, bc)),
            OP_REQ_SES => {
                if ses_h(hd, p[2], 0).is_none() {
                    HAct::E2(check(d, SENSE_ILLEGAL, ASC_BAD_FIELD, 0))
                } else {
                    HAct::E2(cut_fixed(GEN_SES, 6, p[4] as u16, bc))
                }
            }
            OP_CD_READ | OP_CD_READ2 if x => crate::cdrd::rd_x(d, hd, v, feat, bc, p),
            OP_CD_READ => rd(d, hd, v, feat, bc, p),
            OP_CD_READ2 => HAct::E2(check(d, SENSE_ILLEGAL, ASC_BAD_OP, 0)),
            OP_GDEMU if v & VH_GDEMU != 0 => gdemu(d, bc, p),
            _ => HAct::E2(plan(d, e, cmd, feat, bc, p, now)),
        }
    };
    if stg == 1 && matches!(a, HAct::Dma { .. } | HAct::E2(Act::In { .. } | Act::Read { .. } | Act::Out { .. })) {
        return HAct::E2(Act::Stop(WHY_STAGE));
    }
    a
}
/// E2's fixed-reply rule (`run6e::fixed`): `size` cut to the allocation
/// length and the PACKET byte count; 0 bytes = GOOD.
fn cut_fixed(gen: u8, size: u16, alloc: u16, bc: u16) -> Act {
    let mut n = if alloc < size { alloc } else { size };
    if bc != 0 && n > bc {
        n = bc;
    }
    if n == 0 {
        GOOD
    } else {
        Act::In { gen, off: 0, n }
    }
}

/// Reply `gen` for packet `p`: TOC / REQ_SES / REQ_STAT from the GDI,
/// the rest E2's.
pub fn reply_h(d: &Drv, hd: &HDisc, gen: u8, p: &[u8; 12], o: &mut [u8; REPLY_MAX]) -> usize {
    match gen {
        GEN_TOC => {
            toc_h(hd, p[1] & 1, o);
            REPLY_MAX
        }
        GEN_SES => {
            o[..6].copy_from_slice(&ses_h(hd, p[2], d.drv).unwrap_or([0; 6]));
            6
        }
        GEN_STAT => {
            stat_h(hd, d, o);
            10
        }
        GEN_GDVER => {
            o[..8].copy_from_slice(&gdver_reply());
            8
        }
        _ => reply(d, gen, p, o),
    }
}
/// A PIO read act within the firmware's limits (E2's `act_ok` caps a read
/// at 16 sectors, which a B3 PIO read keeps).
pub fn act_ok_h(a: &HAct) -> bool {
    match a {
        HAct::E2(a) => act_ok(a),
        HAct::Dma { cnt, .. } => *cnt >= 1 && *cnt <= MAX_SECTORS_DMA,
        HAct::DevReset | HAct::Gdemu(_) => true,
        HAct::Var(_) => false,
    }
}

// ---- the FIFO chunks of a DMA read -------------------------------------------------------------------

/// The sector window in RAM: whole sectors, enough for any chunk
/// ([`PREFILL_WORDS`] words starting anywhere in a sector).
pub const WIN_SECTORS: u32 = 5;
pub const SECTOR_WORDS: u32 = SECTOR_BYTES / 2;
const _: () = assert!(SECTOR_WORDS - 1 + PREFILL_WORDS <= WIN_SECTORS * SECTOR_WORDS);
/// The chunk of `n` words at word `done` of a read: (its first sector
/// (relative to the read), the word offset in that sector, the sectors it
/// touches).
pub const fn window(done: u32, n: u32) -> (u32, u32, u32) {
    let s = done / SECTOR_WORDS;
    let off = done % SECTOR_WORDS;
    let ns = (off + n + SECTOR_WORDS - 1) / SECTOR_WORDS;
    (s, off, ns)
}
/// The DMAC moves a chunk in pieces of this many halfwords (B1's proven
/// transfer size).
pub const DMAC_PIECE: u32 = 510;

/// How one DMA read ended (`PF b3 r res=`).
pub const RES_OK: u8 = 0;
/// A new command, a reset or a NOP ended the data phase (no completion).
pub const RES_HOST: u8 = 1;
/// An SD read failed (DMA off, no completion: the BIOS times out and
/// resets, ~10 s).
pub const RES_SD: u8 = 2;
/// A chunk's level after the SMC / DMAC pushes was not the words pushed
/// (the SMC is off for the rest of the run; the read ends without a
/// completion).
pub const RES_PUSH: u8 = 3;
/// No word left within [`H_START_MS`] of the arming / a chunk stood still
/// [`H_STALL_MS`] / the whole read past [`h_max_ms`].
pub const RES_START: u8 = 4;
pub const RES_STALL: u8 = 5;
pub const RES_LONG: u8 = 6;
/// The read FIFO was not empty at the start (words a read ended without a
/// completion left; a command write clears it, so this is not expected):
/// the read ends without one, the BIOS asks again.
pub const RES_FIFO: u8 = 7;
/// The run's own end (`run_ms`) came during the read.
pub const RES_RUN: u8 = 8;
/// Timing of a B3 DMA read. None of these aborts the run: the read ends
/// without a completion and the BIOS resets the drive (~10 s after the
/// command, F0 §9.3).
pub const H_START_MS: u32 = 5_000;
pub const H_STALL_MS: u32 = 5_000;
/// The whole read: 50 ms a sector (the bit-banged fallback is ~0.26 s a
/// chunk of four) plus 10 s.
pub const fn h_max_ms(cnt: u32) -> u32 {
    let c = if cnt > 20_000 { 20_000 } else { cnt };
    c * 300 + 10_000
}
/// A read is pushed chunk by chunk; between two chunks the refresh and the
/// host check run, so no refresh can be late.
const _: () = assert!(E2_REF_MS + 2 * 50 < REFRESH_MAX_MS);

// ---- records --------------------------------------------------------------------------------------

/// Commands kept (a ring: the last `NRING`), DMA reads kept (the last
/// `NRD`).
pub const NRING: usize = 24;
pub const NRD: usize = 8;
/// `PF b3 r w=`: one DMA read, these u32 words.
pub const R_K: usize = 0;
pub const R_RES: usize = 1;
pub const R_FAD: usize = 2;
pub const R_CNT: usize = 3;
/// Words pushed; chunks; chunks pushed by the SMC / bit-banged.
pub const R_PUSHED: usize = 4;
pub const R_NCHUNK: usize = 5;
pub const R_NSMC: usize = 6;
pub const R_NBB: usize = 7;
/// ms (the tests' clock): the take, the first arming, DMA off.
pub const R_T: usize = 8;
pub const R_TARM: usize = 9;
pub const R_TEND: usize = 10;
/// us: arming -> first word out; arming -> empty; SD reads in all; pushes
/// in all; the longest wait for one chunk to drain.
pub const R_FIRST_US: usize = 11;
pub const R_EMPTY_US: usize = 12;
pub const R_SD_US: usize = 13;
pub const R_PUSH_US: usize = 14;
pub const R_DRAIN_MAX_US: usize = 15;
/// CRC-32 of the words pushed (`run6e::crc_word`), the first data word.
pub const R_CRC: usize = 16;
pub const R_W0: usize = 17;
/// DMACK falls (0x15) at the end; slot 24 / 25 at the end.
pub const R_D15: usize = 18;
pub const R_H24: usize = 19;
pub const R_H25: usize = 20;
/// Level reads skipped (two samples never agreed); the level the failed
/// chunk showed / wanted (RES_PUSH).
pub const R_NSKIP: usize = 21;
pub const R_LVBAD: usize = 22;
pub const NR: usize = 23;

/// `PF b3 sum c=`: the run's counters, these u32 words.
pub const C_NCMD: usize = 0;
pub const C_NREAD: usize = 1;
pub const C_NREAD_OK: usize = 2;
pub const C_NSEC: usize = 3;
pub const C_NHOST: usize = 4;
pub const C_NNOP: usize = 5;
pub const C_NDEVRST: usize = 6;
pub const C_NSRST: usize = 7;
pub const C_NRSTN: usize = 8;
pub const C_NSDERR: usize = 9;
pub const C_NPUSHBAD: usize = 10;
pub const C_NCHECK: usize = 11;
pub const C_NPIO: usize = 12;
pub const C_NEF: usize = 13;
pub const C_NTOC: usize = 14;
pub const C_NINTRQ_LATE: usize = 15;
pub const C_SMC_ON: usize = 16;
pub const C_T_LAST: usize = 17;
pub const C_WHY: usize = 18;
pub const NC: usize = 19;

/// `PF b3 sum why=`: how the service loop ended.
pub const END_TIME: u8 = 1;
pub const END_QUIET: u8 = 2;
pub const END_STOP: u8 = 3;

/// DC_RSTn falls the run rides through (the groups re-armed by the next
/// refresh); one more stops (ab 42).
pub const NRSTN_MAX: u16 = 8;
/// The wrapper status at a refresh (`run6::health6` with B3's reset rule):
/// a fault stops (41); DC_RSTn low or the sticky "fell" bit (g1gate
/// `seen_rst`, cleared only by 0xB3, which also clears every counter, so it
/// is never sent mid-run) are excused while `rst_ok` (the fall count is
/// within [`NRSTN_MAX`]), RSTn low only within the grace after the last
/// fall (`grace`); anything else must be `want` (40); else 42.
pub const fn health_h(st: u16, want: u16, rst_ok: bool, grace: bool) -> Option<u8> {
    if st & ST_FAULT != 0 {
        return Some(AB_FAULT6);
    }
    let low = st & ST_RSTN == 0;
    let fell = st & ST_RST_FELL != 0;
    if (low || fell) && !rst_ok {
        return Some(AB_RSTFALL);
    }
    if low && !grace {
        return Some(AB_RSTFALL);
    }
    // core_run survives DC_RSTn in g1gate (only 0xB5 / 0xB2 clear it).
    if (st | ST_RSTN) & !ST_RST_FELL != want {
        Some(AB_WSTATE)
    } else {
        None
    }
}
const _: () = {
    assert!(health_h(ST_RUN, ST_RUN, true, false).is_none());
    assert!(health_h(ST_RUN | ST_RST_FELL, ST_RUN, true, false).is_none());
    assert!(matches!(health_h(ST_RUN | ST_RST_FELL, ST_RUN, false, true), Some(AB_RSTFALL)));
    assert!(health_h(ST_RUN & !ST_RSTN | ST_RST_FELL, ST_RUN, true, true).is_none());
    assert!(matches!(health_h(ST_RUN & !ST_RSTN, ST_RUN, true, false), Some(AB_RSTFALL)));
    assert!(matches!(health_h(ST_RUN & !ST_CORE_RUN, ST_RUN, true, true), Some(AB_WSTATE)));
};
/// The SRST / reset wait of a B3 run (`srst`): the Dreamcast may hold its
/// reset longer than the harness's 200 ms; refreshes run meanwhile.
pub const SRST_WAIT_H_MS: u32 = RSTN_GRACE_MS;

/// After a DC_RSTn fall the groups may stay off (the core in reset while
/// the Dreamcast holds RSTn low) this long before the refresh check
/// stops the run.
pub const RSTN_GRACE_MS: u32 = 3_000;
