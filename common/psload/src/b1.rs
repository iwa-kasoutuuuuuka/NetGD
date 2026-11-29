//! `ps-b1`: boot phase B1 of `docs/research/ag16k-boot-plan.md` (plan
//! `docs/research/ag16k-b1-plan.md`): on the GDEMU 6.0, with R14 (PA28)
//! never driven, so g1gate can enable no Dreamcast G1 output at all,
//!
//! - (a) the SD card over the SAM3U HSMCI (PA3..PA8, card detect PA1 read
//!   only): CID / CSD, FAT32, the root directory, `NETGD.BIT` (length, POSIX
//!   cksum and CRC-32 must be the v55s image's, [`IMAGE`]) and the first
//!   sectors of the GDI in folder `01`. Read only: nothing writes the card.
//! - (b) the v55s image PS-loaded from that file, stage by stage faster
//!   ([`STAGE_NOPS`], up to the variant's [`var_ps_max`]), each load the
//!   harness's (`sweep10::load_measure`: guarded handshake, CONF_DONE at the
//!   predicted clock, the rest of the file, nCONFIG low after);
//! - (c) one more load at the fastest stage that passed and, in its hold, the
//!   MCU bus: g1gate's read-only words and the core (core_run, never a group
//!   command), first bit-banged (the harness's way), then through the SAM3U
//!   SMC at the timings of [`SMC`] (derived from v55s.v), compared word for
//!   word; a mismatch stops the SMC and the bus is checked again bit-banged.
//!
//! Pure: host tests (`tests/b1.rs`) and `tools/pinfind/psmodel.py --b1` read
//! this file. The firmware is `mcu/netgd/src/b1.rs`.

use crate::run4::{self, Image};
use crate::run6;
use crate::{PsProfile, AG16K};

// ---- the image ----------------------------------------------------------------------------------

/// The one bitstream this build loads: v55s (ep2c5 a7975427, CI run
/// 46161495120), as `run4::V55S`. The SD file must match it in length,
/// POSIX cksum and CRC-32; anything else is refused before a line moves.
pub const IMAGE: Image = run4::V55S;
/// CRC-32 (IEEE, zlib's) of the whole v55s.rbf.
pub const IMAGE_CRC32: u32 = 0xAFEF_43F9;
const _: () = assert!(IMAGE.len == 87019 && IMAGE.cksum == 3296333318 && IMAGE.done_clk == 696135);
/// The file in the card's root (8.3: `NETGD.BIT`, the raw `.rbf`).
pub const FILE_BASE: &str = "NETGD";
pub const FILE_EXT: &str = "BIT";
/// 512-byte sectors of the file (the last one partial).
pub const SECTORS: usize = (IMAGE.len + 511) / 512;
const _: () = assert!(SECTORS == 170);
/// The image's predicted CONF_DONE clock and its tolerance (as the harness).
pub const DONE_TOL: u32 = run4::DONE_TOL;

// ---- CRC-32 -----------------------------------------------------------------------------------

/// CRC-32 (reflected, polynomial 0xEDB88320), nibble table: zlib's value.
const CRC_NIB: [u32; 16] = {
    let mut t = [0u32; 16];
    let mut i = 0;
    while i < 16 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 4 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// The running state of [`crc32`] (start with [`CRC_INIT`], end with
/// [`crc32_finish`]).
pub const CRC_INIT: u32 = 0xFFFF_FFFF;
#[inline]
pub fn crc32_update(mut c: u32, data: &[u8]) -> u32 {
    for &b in data {
        c ^= b as u32;
        c = (c >> 4) ^ CRC_NIB[(c & 15) as usize];
        c = (c >> 4) ^ CRC_NIB[(c & 15) as usize];
    }
    c
}
pub const fn crc32_finish(c: u32) -> u32 {
    !c
}
pub fn crc32(data: &[u8]) -> u32 {
    crc32_finish(crc32_update(CRC_INIT, data))
}

// ---- the variant (GPBR2) ----------------------------------------------------------------------

/// GPBR2, as every harness build (`run6::VARIANT_ADDR`).
pub const VARIANT_ADDR: u32 = run6::VARIANT_ADDR;
/// Bits 2:0: the fastest PS stage to try (0 = the harness speed only).
pub const VAR_PS_MASK: u32 = 0x7;
/// Bit 3: SD clock 24 MHz after init (default 12 MHz).
pub const VAR_SD_FAST: u32 = 1 << 3;
/// Bits 5:4: the fastest SMC timing to try (0 = [`SMC`]`[0]` only).
pub const VAR_SMC_SHIFT: u32 = 4;
pub const VAR_SMC_MASK: u32 = 0x3 << VAR_SMC_SHIFT;
/// Bit 6: no SMC at all (the bus test bit-banged only).
pub const VAR_NO_SMC: u32 = 1 << 6;
/// Bit 7: no bus test at all ((a) and (b) only; the last load is the
/// fastest stage's own).
pub const VAR_PS_ONLY: u32 = 1 << 7;
/// Bit 8: no DMAC FIFO fill (the CPU's SMC pushes only).
pub const VAR_NO_DMAC: u32 = 1 << 8;
pub const VAR_KNOWN: u32 = VAR_PS_MASK | VAR_SD_FAST | VAR_SMC_MASK | VAR_NO_SMC | VAR_PS_ONLY | VAR_NO_DMAC;
const _: () = assert!(VAR_KNOWN == 0x1FF);
/// The variant the B1 plan's first run uses: every PS stage, every SMC
/// timing, SD at 12 MHz, the DMAC fill on.
pub const VAR_FIRST_RUN: u32 = 4 | 2 << VAR_SMC_SHIFT;
const _: () = assert!(VAR_FIRST_RUN == 0x24);

pub const fn var_ps_max(v: u32) -> usize {
    (v & VAR_PS_MASK) as usize
}
pub const fn var_smc_max(v: u32) -> usize {
    ((v & VAR_SMC_MASK) >> VAR_SMC_SHIFT) as usize
}
pub const fn var_sd_hz(v: u32) -> u32 {
    if v & VAR_SD_FAST != 0 {
        SD_HZ_FAST
    } else {
        SD_HZ
    }
}
/// A word this build knows: no unknown bit, a PS stage and an SMC timing
/// that exist.
pub const fn variant_ok(v: u32) -> bool {
    v & !VAR_KNOWN == 0 && var_ps_max(v) < NSTAGE && var_smc_max(v) < NSMC
}

// ---- (a) the card -----------------------------------------------------------------------------

/// The data clock after init (4-bit only; init itself runs at 400 kHz).
pub const SD_HZ: u32 = 12_000_000;
pub const SD_HZ_FAST: u32 = 24_000_000;
/// Root entries logged at most.
pub const DIR_MAX: usize = 32;
/// The image folder and the GDI tracks logged (the first ones in the file).
pub const GDI_FOLDER: &str = "01";
pub const GDI_MAX_BYTES: usize = 1024;
pub const NTRK: usize = 3;
/// Raw sectors CRC'd at the start of each logged track (track 3 of a GD:
/// IP.BIN is its first 16 sectors).
pub const TRK_SECTORS: u32 = 16;
/// No GDI in 01 (a CDI only, e.g. GDmenu): one CRC-32 over this many first
/// 512-byte blocks of the folder's first `.CDI` (16 sectors of 2048).
pub const CDI_BLOCKS: u32 = 64;
/// The read-rate test: this many blocks in a row from the first track file
/// (one CMD17 each, as the PS source reads).
pub const RATE_BLOCKS: u32 = 2048;

// ---- (b) the PS stages ------------------------------------------------------------------------

pub const NSTAGE: usize = 5;
/// No-ops per bit (DCLK low, DATA set, DCLK high), the `psload::PsClock`
/// loop. Stage 0 is the harness's `ps-slow` speed (`AG16K_NOPS` with
/// `ps-slow`, ~2.5 us a bit, every run so far); then about 2x, 4x, 8x and
/// none (the plan's ~6.4 MHz at 96 MHz MCK, never run on the 6.0 yet).
pub const STAGE_NOPS: [[u32; 3]; NSTAGE] = [[12, 12, 25], [6, 6, 12], [3, 3, 6], [1, 1, 2], [0, 0, 0]];
const _: () = {
    // Strictly faster, stage after stage.
    let mut k = 1;
    while k < NSTAGE {
        let a = STAGE_NOPS[k - 1];
        let b = STAGE_NOPS[k];
        assert!(b[0] + b[1] + b[2] < a[0] + a[1] + a[2]);
        k += 1;
    }
};
/// Stage `k`'s profile: the AG16K's waits and bit order, `STAGE_NOPS[k]`,
/// and (as the harness's full load) no padding cap of its own and no
/// trailing clocks (`sweep10::load_measure` sends its own).
pub const fn profile(k: usize) -> PsProfile {
    PsProfile {
        name: "b1",
        nops_clk_low: STAGE_NOPS[k][0],
        nops_data: STAGE_NOPS[k][1],
        nops_clk_high: STAGE_NOPS[k][2],
        pad_cap_clocks: 0,
        extra_clocks: 0,
        ..AG16K
    }
}
/// One stage's load, ms (SysTick cap: the tick hook sinks nCONFIG past it).
/// Stage 0 at ~3.1 us a bit over whole bytes is ~2.2 s, plus the SD reads.
pub const STAGE_LIMIT_MS: u32 = 15_000;
/// CONF_DONE to nCONFIG low: a probing stage (nothing in its hold), and the
/// bus test's load.
pub const HOLD_STAGE_MS: u32 = 1_000;
pub const HOLD_BUS_MS: u32 = 15_000;
/// The whole run after the arm, ms.
pub const RUN_LIMIT_MS: u32 = 120_000;
/// Wait after the arm, every line an input (attach the host).
pub const PRE_WAIT_MS: u32 = 2_000;

/// A stage passed: CONF_DONE at the predicted clock, the rest of the file
/// and the 512 extra clocks with nSTATUS high, not tripped.
pub const fn stage_ok(code: u8, done_ok: bool, rest_code: u8, extra_code: u8, tripped: bool) -> bool {
    code == crate::sweep8::FR_DONE
        && done_ok
        && rest_code == crate::sweep9::RS_OK
        && extra_code == crate::sweep9::RS_OK
        && !tripped
}

// ---- (c) the bus: SMC timings derived from v55s.v --------------------------------------------

/// MCK (`bootcore::part::MCK_HZ`): one SMC cycle is 1000 / 96 ns.
pub const MCK_MHZ: u32 = 96;
pub const fn ns(cycles: u32) -> u32 {
    cycles * 1000 / MCK_MHZ
}
/// v55s.v:44-47: ADDR / D stable >= ~100 ns before NWE / NRE fall, the
/// strobe low >= ~100 ns, >= ~150 ns between strobes, core read data valid
/// ~105 ns (5 clocks of 48 MHz) after NRE falls.
pub const V55S_SETUP_NS: u32 = 100;
pub const V55S_PULSE_NS: u32 = 100;
pub const V55S_GAP_NS: u32 = 150;
pub const V55S_RD_VALID_NS: u32 = 105;
/// On top of the read data's 105 ns: one 48 MHz clock of synchroniser
/// phase (20.8 ns) and the pads.
pub const RD_MARGIN_NS: u32 = 40;
/// NCS3 stays low this many cycles after the strobe rises (the core takes a
/// write one clock after the filtered NWE rise, with CS still seen).
pub const NCS_HOLD_MIN: u8 = 2;

/// One SMC chip-select-3 timing, in MCK cycles: NWE / NRD setup and pulse
/// (the same for both), NCS3 low from the cycle's start for `ncs_pulse`,
/// the cycle, and the data float time after a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmcTiming {
    pub setup: u8,
    pub pulse: u8,
    pub ncs_pulse: u8,
    pub cycle: u8,
    pub tdf: u8,
}

/// Does `t` meet v55s's MCU port and the SAM3U register ranges (setup < 32,
/// pulse < 64, cycle < 128: the plain encodings)?
pub const fn timing_ok(t: &SmcTiming) -> bool {
    let (s, p, n, c) = (t.setup as u32, t.pulse as u32, t.ncs_pulse as u32, t.cycle as u32);
    s < 32
        && p < 64
        && n < 64
        && c < 128
        && t.tdf <= 15
        && ns(s) >= V55S_SETUP_NS
        && ns(p) >= V55S_PULSE_NS
        && ns(p) >= V55S_RD_VALID_NS + RD_MARGIN_NS
        && c > s + p
        && ns(c - p) >= V55S_GAP_NS
        && n >= s + p + NCS_HOLD_MIN as u32
        && n < c
}

pub const NSMC: usize = 3;
/// T0: wide (250 ns strobes, 625 ns a cycle). T1: the boot plan's ~0.42 us
/// cycle (setup 104 ns, strobe 167 ns). T2: the v55s minimum gap with the
/// same strobe (333 ns a cycle).
pub const SMC: [SmcTiming; NSMC] = [
    SmcTiming { setup: 12, pulse: 24, ncs_pulse: 40, cycle: 60, tdf: 8 },
    SmcTiming { setup: 10, pulse: 16, ncs_pulse: 29, cycle: 44, tdf: 4 },
    SmcTiming { setup: 10, pulse: 16, ncs_pulse: 28, cycle: 32, tdf: 2 },
];
const _: () = {
    let mut k = 0;
    while k < NSMC {
        assert!(timing_ok(&SMC[k]));
        if k > 0 {
            assert!(SMC[k].cycle < SMC[k - 1].cycle);
        }
        k += 1;
    }
};

/// SMC_SETUP3 / PULSE3 / CYCLE3 / MODE3 of a timing (NCS setup 0 for both
/// directions; NRD- and NWE-controlled, 16-bit, byte select, no NWAIT,
/// TDF_MODE 0).
pub const fn setup_reg(t: &SmcTiming) -> u32 {
    t.setup as u32 | (t.setup as u32) << 16
}
pub const fn pulse_reg(t: &SmcTiming) -> u32 {
    t.pulse as u32 | (t.ncs_pulse as u32) << 8 | (t.pulse as u32) << 16 | (t.ncs_pulse as u32) << 24
}
pub const fn cycle_reg(t: &SmcTiming) -> u32 {
    t.cycle as u32 | (t.cycle as u32) << 16
}
pub const MODE_READ_NRD: u32 = 1 << 0;
pub const MODE_WRITE_NWE: u32 = 1 << 1;
pub const MODE_DBW16: u32 = 1 << 12;
pub const fn mode_reg(t: &SmcTiming) -> u32 {
    MODE_READ_NRD | MODE_WRITE_NWE | MODE_DBW16 | (t.tdf as u32) << 16
}
/// Bus cycles a second at timing `t` (the CPU's loop adds to it).
pub const fn words_per_s(t: &SmcTiming) -> u32 {
    MCK_MHZ * 1_000_000 / t.cycle as u32
}

/// The SMC pins of chip select 3 (`embassy-atsam3` smc.rs): D0..D15, A1..A8,
/// NRD, NWE, NCS3, NBS0 (PB7), NBS1 (PC15). PIOB and PIOC masks; the same
/// lines the harness bit-bangs (`sweep11` / `run6` pin tables, checked in
/// the tests).
pub const SMC_PIOB: u32 = (1 << 6) | (1 << 7) | (1 << 8)
    | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 14) | (1 << 15) | (1 << 16)
    | (1 << 19) | (1 << 23)
    | (1 << 25) | (1 << 26) | (1 << 27) | (1 << 28) | (1 << 29) | (1 << 30) | (1 << 31);
/// The PIOB lines on peripheral B (D15, NBS0, A1); the rest are A.
pub const SMC_PIOB_B: u32 = (1 << 6) | (1 << 7) | (1 << 8);
pub const SMC_PIOC: u32 = 0x7F | (1 << 15) | (1 << 17);

// ---- (c) the bus: what is accessed, and how ---------------------------------------------------

pub use run6::{MODE_CORE, MODE_SETTLE_US, MODE_WRAP};
/// Access kinds. A wrapper table read (< 0x40, no side effect); a wrapper
/// command (bit-banged only); a core register read; a core register write.
pub const K_WRD: u8 = 0;
pub const K_CMD: u8 = 1;
pub const K_CRD: u8 = 2;
pub const K_CWR: u8 = 3;
/// The only wrapper commands: 0xB3 clear, 0xB4 / 0xB5 core_run on / off,
/// 0xB2 release (core_run off, groups off). Never a group command (0xB8 ..
/// 0xBF), never ARM / STOP or a staging command.
pub const CMDS: [u8; 4] = [run4::C_CLEAR, run6::C_CORE_ON, run6::C_CORE_OFF, run6::C_RELEASE];
const _: () = assert!(CMDS[0] == 0xB3 && CMDS[1] == 0xB4 && CMDS[2] == 0xB5 && CMDS[3] == 0xB2);
/// Core reads: HW_INFO, STATUS, slot 4 (the write test's read-back), the
/// read FIFO level, ID on dev0 and dev1. Never slot 9 (a read pops).
pub const CORE_RD: [u8; 6] = [run6::SL_HW, run6::SL_STATUS, run6::SL_CMD, run6::SL_RLVL, run6::SL_ID, run6::DEV1_ID];
/// Core writes: slot 4 (the harness's write test: only the read-back
/// changes) and slot 9 (a read-FIFO push).
pub const CORE_WR: [u8; 2] = [run6::SL_CMD, run6::SL_FIFO];

const fn in_list(a: u8, l: &[u8]) -> bool {
    let mut i = 0;
    while i < l.len() {
        if l[i] == a {
            return true;
        }
        i += 1;
    }
    false
}

/// The access guard: `kind` of address `a` in bus mode `mode` (the mode the
/// firmware holds), through the SMC (`smc`) or bit-banged. A wrapper read
/// of 0x40..0xFF is a g1gate command, so the SMC never reads there; the
/// commands are bit-banged and only [`CMDS`].
pub const fn access_ok(mode: u8, kind: u8, a: u8, smc: bool) -> bool {
    match kind {
        K_WRD => mode == MODE_WRAP && a < 0x40,
        K_CMD => mode == MODE_WRAP && !smc && in_list(a, &CMDS),
        K_CRD => mode == MODE_CORE && in_list(a, &CORE_RD),
        K_CWR => mode == MODE_CORE && in_list(a, &CORE_WR),
        _ => false,
    }
}

/// The wrapper words read in each bus pass: ID, version, status, then the
/// walking-1 words 0x30..0x3F (`1 << n`), then ID again.
pub const NWRAP: usize = 20;
pub const WRAP_ADDRS: [u8; NWRAP] = {
    let mut a = [0u8; NWRAP];
    a[0] = run4::W_ID;
    a[1] = run4::W_VER;
    a[2] = run4::W_ST;
    let mut k = 0;
    while k < 16 {
        a[3 + k] = run4::W_WALK1 + k as u8;
        k += 1;
    }
    a[19] = run4::W_ID;
    a
};
/// The value a wrapper word must read (`None`: the status, judged by
/// [`st_ok`]).
pub const fn wrap_expect(a: u8) -> Option<u16> {
    match a {
        0x00 => Some(run4::ID_WORD),
        0x01 => Some(run4::VERSION),
        0x30..=0x3F => Some(1u16 << (a & 15)),
        _ => None,
    }
}
/// g1gate's status in B1: H16 alive, wrapper mode, R14 NOT held (the master
/// bit must read 0), no fault; `run` = core_run expected. DC_RSTn (bit 7)
/// is reported, not judged (the Dreamcast may be off or in reset).
pub const fn st_ok(st: u16, run: bool) -> bool {
    let must = run4::ST_ALIVE | run4::ST_WRAP | if run { run4::ST_CORE_RUN } else { 0 };
    let never = run4::ST_MASTER | run4::ST_FAULT | run4::ST_DRIVING | run4::ST_ARMED | if run { 0 } else { run4::ST_CORE_RUN };
    st & must == must && st & never == 0
}
/// 0x1A bits 6..1 (`grp_en`): must read 0 throughout.
pub const LV2_GRP: u16 = run6::LV2_GRP;
pub const fn dc_rstn_high(st: u16) -> bool {
    st & run4::ST_RSTN != 0
}

/// The slot-4 write test (the harness's 35 words).
pub const NWT: usize = run6::NWT;
pub const WTEST: [u16; NWT] = run6::WTEST;
/// Read FIFO pushes: bit-banged, then by the CPU through the SMC, then by
/// the DMAC (chunks of [`DMA_CHUNK`] from one RAM buffer). The FIFO holds
/// 4096 words; nothing pops it (no group is on).
pub const FIFO_WORDS: u32 = 4096;
pub const BB_PUSH: u32 = 64;
pub const SMC_PUSH: u32 = 4080;
pub const DMA_CHUNK: u32 = 510;
pub const DMA_PUSH: u32 = 8 * DMA_CHUNK;
const _: () = assert!(SMC_PUSH <= FIFO_WORDS && DMA_PUSH == SMC_PUSH && BB_PUSH < SMC_PUSH);
/// The word pushed as number `i` (a counter with the index in the top bits;
/// nothing reads it back: the level is what is counted).
pub const fn push_word(i: u32) -> u16 {
    (i as u16) ^ 0xA500
}
/// The core's post-reset BSY (`run6::READY_WAIT_MS`).
pub const READY_WAIT_MS: u32 = run6::READY_WAIT_MS;
pub const CORE_RST_WAIT_MS: u32 = run6::CORE_RST_WAIT_MS;
/// The core held in reset this long to empty its FIFOs (sync reset).
pub const FIFO_RESET_US: u32 = 100;

// ---- results ----------------------------------------------------------------------------------

/// `PF b1 pass` `how=`: bit-banged, or SMC timing `T0 + k`.
pub const HOW_BB: u8 = 0xFF;
/// `PF b1 pass` bits of `bad=`: which test of the pass mismatched.
pub const BAD_WRAP: u16 = 1 << 0;
pub const BAD_ST: u16 = 1 << 1;
pub const BAD_ID: u16 = 1 << 2;
pub const BAD_WT: u16 = 1 << 3;
pub const BAD_FIFO: u16 = 1 << 4;
pub const BAD_DMA: u16 = 1 << 5;
pub const BAD_CMP: u16 = 1 << 6;
pub const BAD_GRP: u16 = 1 << 7;

/// `PF b1 end why=`: how the run ended.
pub const END_OK: u8 = 0;
pub const END_NOT_ARMED: u8 = 1;
pub const END_VARIANT: u8 = 2;
pub const END_SD: u8 = 3;
pub const END_FAT: u8 = 4;
pub const END_NOFILE: u8 = 5;
pub const END_IMAGE: u8 = 6;
pub const END_PS: u8 = 7;
pub const END_BUS: u8 = 8;
pub const END_TRIP: u8 = 9;
pub const END_BOOT: u8 = 10;

/// `PF b1 bit` / `PF b1 sd` result codes.
pub const SD_OK: u8 = 0;
pub const SD_INIT: u8 = 1;
pub const SD_NOT_HC: u8 = 2;
