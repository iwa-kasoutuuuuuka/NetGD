//! `ps-run6`: Run E of `docs/research/ag16k-ps-plan-runE.md`, stages E-pre
//! and E0a only: the same v55g image and the same set-up as Run B / C
//! (`psload::run4`: load, pre-H16 words, PCK0, R14, G0), then the v5.5 core
//! itself (behind g1gate's group enables) answers the Dreamcast.
//!
//! - **E-pre** (every group off): `core_run`, the core out of reset, its
//!   MCU registers (ID 0xC0DE twice, DEV_ID, CMD_SEQ), the first MCU -> FPGA
//!   write cycles (NWE, D0..D15 open-drain, NBS0/1; walking test on slot 4
//!   with a read-back of the D lines before NWE), MCU_IRQn, SECNR 0x1407
//!   (NO DISC), and the core's own count of the Dreamcast's AltStatus reads
//!   against g1gate's (the core decodes Holly's reads, nothing driven yet).
//! - **E0a** (group 4 = DATA[7:0] only): the core shows its status, takes
//!   the PACKET command (0xA0: DRQ) and its 6 words; the MCU reads and logs
//!   the 12 packet bytes and answers nothing (BSY stays, no INTRQ). Group 4
//!   is refreshed every [`REFRESH_MS`] (expiry ~2.8 s); more than
//!   [`REFRESH_MAX_MS`] since the last refresh stops the run.
//!
//! Register facts (checked against the sources, not the plan):
//! `H:\OpenGDEmu-ep2c5\fpga\v55g-ep2c5\v55g.v` (MCU_DATA driven in core mode
//! only with `~MCU_NBS`; MCU_IRQn only with `core_run` outside wrapper
//! mode), `g1gate.v` (commands only in wrapper mode, `c_grp_on` needs the
//! raw R14 low, `g_kill` on R14 / DC_RSTn / 0xB2 / 0xB8), `fpga/amaranth/hw/
//! ide_device.py` (slots, CMD_SEQ, the PACKET shortcut, the post-reset
//! counter 2^23 ticks) and `docs/AddressMapMCU.md`.
//!
//! Pure: host tests (`tests/run6.rs`) and `tools/pinfind/psmodel.py --run6`
//! read this file.

pub use crate::run4::*;

// ---- stages ----------------------------------------------------------------------------------------

/// E0a: DATA[7:0] (group 4) only, the packet read and logged, no answer.
pub const E0A: u8 = 0;
/// E0b: + INTRQ (group 1), CHECK CONDITION answers. Not built.
pub const E0B: u8 = 1;
/// E1: + DATA[15:8] (group 5), short PIO data-in. Not built.
pub const E1: u8 = 2;
/// E2 (`ps-run6e`, `psload::run6e`): E1's groups and writes, the
/// table-driven PIO responder.
pub const E2: u8 = 3;
/// E3 (`ps-run6g`, `psload::run6g`): E2 plus a DMA CD_READ served by G1 DMA
/// (group 2, DMARQ, in its data phase only).
pub const E3: u8 = 4;
/// The one stage this build runs after E-pre.
pub const STAGE: u8 = E0A;

// ---- the extra MCU lines (sweep 11's test lines, T1-proven) -------------------------------------

/// PB7 -> N11 = MCU_NBS[0], PB23 -> K2 = MCU_NWE, PC15 -> T9 = MCU_NBS[1]
/// (v55g.qsf), PA22 -> T11 = MCU_IRQn (an input here: the FPGA drives it).
pub const NBS0_PIN: u8 = TEST_LINES[0].pin;
pub const NWE_PIN: u8 = TEST_LINES[1].pin;
pub const NBS1_PIN: u8 = TEST_LINES[2].pin;
pub const IRQ_PIN: u8 = TEST_LINES[3].pin;
const _: () = {
    assert!(NBS0_PIN == pin(1, 7) && TEST_LINES[0].raw == 55); // N11
    assert!(NWE_PIN == pin(1, 23) && TEST_LINES[1].raw == 17); // K2
    assert!(NBS1_PIN == pin(2, 15) && TEST_LINES[2].raw == 42); // T9
    assert!(IRQ_PIN == pin(0, 22) && TEST_LINES[3].raw == 46); // T11
    // D0..D15 are all on PIOB (the write path drives them open-drain).
    assert!(DATA_MASK[0] == 0 && DATA_MASK[2] == 0);
};
/// The PIOB bits to pull low so the D lines read `v` (a 0 bit = low, a 1
/// bit = released, high by the MCU pull-ups; never driven high).
pub const fn data_low_mask(v: u16) -> u32 {
    let mut m = 0u32;
    let mut i = 0;
    while i < 16 {
        if v >> i & 1 == 0 {
            m |= 1 << (DATA_PINS[i] % 32);
        }
        i += 1;
    }
    m
}

// ---- wrapper commands (only what Run E adds) ------------------------------------------------------

pub const C_RELEASE: u8 = 0xB2;
pub const C_CORE_ON: u8 = 0xB4;
pub const C_CORE_OFF: u8 = 0xB5;
pub const C_GRP_OFF: u8 = 0xB8;
/// Group `g` (1..6) on; reading it again reloads its ~2.8 s timer.
pub const fn c_grp_on(g: u8) -> u8 {
    0xB8 + g
}
pub const GRP_INTRQ: u8 = 1;
pub const GRP_DATA_LO: u8 = 4;
pub const GRP_DATA_HI: u8 = 5;
/// grp_en[6:1] in 0x1A bits 6..1.
pub const LV2_GRP: u16 = 0x007E;
pub const fn grp_bit(g: u8) -> u16 {
    1 << g
}
/// The groups of `stage`, as 0x1A shows them.
pub const fn grp_want(stage: u8) -> u16 {
    match stage {
        E0A => grp_bit(GRP_DATA_LO),
        E0B => grp_bit(GRP_DATA_LO) | grp_bit(GRP_INTRQ),
        _ => grp_bit(GRP_DATA_LO) | grp_bit(GRP_DATA_HI) | grp_bit(GRP_INTRQ),
    }
}
/// The group commands of a refresh of this build's stage (E0a: 0xBC only).
pub const GRP_CMDS: [u8; 1] = [c_grp_on(GRP_DATA_LO)];
const _: () = assert!(STAGE == E0A && grp_want(STAGE) == 1 << 4 && GRP_CMDS[0] == 0xBC);

/// The only wrapper command addresses ps-run6 may read: 0xB2 release,
/// 0xB3 clear, 0xB4 / 0xB5 core_run, 0xB8 all groups off, 0xBC group 4;
/// from E0b 0xB9 (INTRQ), from E1 0xBD (DATA[15:8]). Never 0xB0 (ARM),
/// 0xB1, the staging commands 0x40..0xAF and 0xC0..0xFF, 0xBA (DMARQ),
/// 0xBB (IORDY), 0xBE (audio).
pub const fn cmd_allowed6(a: u8, stage: u8) -> bool {
    match a {
        0xB2 | 0xB3 | 0xB4 | 0xB5 | 0xB8 | 0xBC => true,
        0xB9 => stage >= E0B,
        0xBD => stage >= E1,
        _ => false,
    }
}
const _: () = {
    let mut a = 0u16;
    while a < 256 {
        let x = a as u8;
        if cmd_allowed6(x, E1) {
            assert!(x >= 0xB2 && x <= 0xBD && x != 0xBA && x != 0xBB && x != 0xB0 && x != 0xB1);
        }
        a += 1;
    }
};

// ---- the bus modes and the access guard ---------------------------------------------------------------

/// PA26 low: g1gate's read-only map and its commands; the core never sees
/// CS. PA26 high: the core's MCU registers; g1gate executes no command.
pub const MODE_WRAP: u8 = 0;
pub const MODE_CORE: u8 = 1;
/// After every PA26 change (two synchroniser flops at 48 MHz, plus margin).
pub const MODE_SETTLE_US: u32 = 2;

/// Access kinds of the firmware's bus functions.
/// A wrapper table read (< 0x40).
pub const ACC_WRD: u8 = 0;
/// A wrapper command read.
pub const ACC_CMD: u8 = 1;
/// A core register read (never slot 9: a read pops the FIFO).
pub const ACC_CRD: u8 = 2;
/// The one popping read, of slot 9.
pub const ACC_POP: u8 = 3;
/// A core register write.
pub const ACC_CWR: u8 = 4;
/// A core register write of the E-pre write test (slot 4 allowed).
pub const ACC_CWR_EPRE: u8 = 5;

/// Core slots (dev0 = 0x00..0x7F, dev1 = 0x80..0xFF; `docs/AddressMapMCU.md`).
pub const SL_HW: u8 = 0;
pub const SL_STATUS: u8 = 1;
pub const SL_DEVICE: u8 = 2;
pub const SL_ERROR: u8 = 3;
pub const SL_CMD: u8 = 4;
pub const SL_IRR: u8 = 5;
pub const SL_SECNR: u8 = 6;
pub const SL_LBAH: u8 = 7;
pub const SL_FIFO: u8 = 9;
pub const SL_WLVL: u8 = 11;
pub const SL_ID: u8 = 12;
pub const SL_INTRQ: u8 = 13;
pub const SL_BUS: u8 = 17;
pub const SL_HOSTRD: u8 = 24;
pub const SL_DEVCTL: u8 = 26;
pub const DEV1: u8 = 0x80;
pub const DEV1_ID: u8 = 0x8C;

/// Core reads: dev0 slots 0..31 (slot 9 only as [`ACC_POP`]), dev1 only
/// HW_INFO, STATUS, DEVICE and ID.
pub const fn core_read_ok(a: u8) -> bool {
    (a <= 31 && a != SL_FIFO) || a == 0x80 || a == 0x81 || a == 0x82 || a == DEV1_ID
}
/// Core writes, only the slots the code writes: E-pre 0 (IRQn test), 3
/// (ERROR), 4 (the write test), 6 (SECNR); E0a 0 (RESET_SEEN clear), 1
/// (the end BSY), 6 (SECNR after a reset). E0b adds 3, 5 (IRR), 13 (INTRQ
/// clear); E1 also 9 (push) and 19 (flow control). Never dev1, never 31
/// (CDDA push). The value check is [`write_value_ok`].
pub const fn core_write_ok(a: u8, stage: u8, epre: bool) -> bool {
    if epre {
        return matches!(a, 0 | 3 | 4 | 6);
    }
    match a {
        0 | 1 | 6 => true,
        3 | 5 | 13 => stage >= E0B,
        9 | 19 => stage >= E1,
        _ => false,
    }
}
/// The value of a core write: in E0a no STATUS write may carry bit 8
/// (raise INTRQ), so "no INTRQ" holds by construction.
pub const fn write_value_ok(a: u8, v: u16, stage: u8) -> bool {
    !(stage == E0A && a == SL_STATUS && v & 0x0100 != 0) && (a != SL_XFER || v == XFER_OFF || v == XFER_PIO_RD)
}
/// Slot 19 (`ide_device.py` case 19, `ide.rs` `set_pio_flow_control`): the
/// transfer mode, bits 8..12 the write mask of bits 0..4. Run E writes only
/// the two values below: everything off, or PIO read flow control (bit 3:
/// DRQ shown only while the read FIFO holds data, BSY between blocks). DMA
/// mode (bits 0..1) is never written ([`write_value_ok`]).
pub const SL_XFER: u8 = 19;
pub const XFER_OFF: u16 = 0x0F00;
pub const XFER_PIO_RD: u16 = 0x0F08;
/// The access guard: is access `acc` of address `a` allowed in bus mode
/// `mode` (the mode the firmware holds) for `stage`? A wrong mode is the
/// dangerous mistake (a core slot 0x89 read in wrapper mode is a g1gate
/// command; a wrapper 0xB0 read in core mode is dev1 slot 0x30), so every
/// kind belongs to exactly one mode.
pub const fn access_ok(mode: u8, acc: u8, a: u8, stage: u8) -> bool {
    match acc {
        ACC_WRD => mode == MODE_WRAP && a < 0x40,
        ACC_CMD => mode == MODE_WRAP && cmd_allowed6(a, stage),
        ACC_CRD => mode == MODE_CORE && core_read_ok(a),
        ACC_POP => mode == MODE_CORE && a == SL_FIFO,
        ACC_CWR => mode == MODE_CORE && core_write_ok(a, stage, false),
        ACC_CWR_EPRE => mode == MODE_CORE && core_write_ok(a, stage, true),
        _ => false,
    }
}

// ---- core register bits -----------------------------------------------------------------------------

pub const CORE_ID: u16 = 0xC0DE;
pub const HW_DEV_ID: u16 = 0x0001;
pub const HW_CMD_PEND: u16 = 0x0002;
pub const HW_RESET_SEEN: u16 = 0x0004;
pub const HW_NIEN: u16 = 0x0008;
pub const HW_IN_RESET: u16 = 0x0010;
pub const HW_ACK_BY_SEQ: u16 = 0x8000;
/// The upper byte `take_command` keeps (bit 15 + CMD_SEQ).
pub const HW_TOKEN: u16 = 0xFF00;
pub const fn cmd_seq(hw: u16) -> u8 {
    (hw >> 8 & 0x7F) as u8
}
/// ATA status bits.
pub const ATA_BSY: u8 = 0x80;
pub const ATA_DRDY: u8 = 0x40;
pub const ATA_DSC: u8 = 0x10;
pub const ATA_DRQ: u8 = 0x08;
pub const ATA_ERR: u8 = 0x01;
/// The core's status right after reset (BSY) and once its post-reset
/// counter (2^23 ticks of 48 MHz, 0.175 s) has run out (DRDY | DSC).
pub const ST_CORE_RESET: u16 = ATA_BSY as u16;
pub const ST_CORE_READY: u16 = (ATA_DRDY | ATA_DSC) as u16;
/// SECNR = LBA_LOW (`discimg::atapi::DRIVE_NODISC`, the main firmware's
/// `rest_secnr`) and LBA_MID 0x14 (the ATAPI signature byte the core
/// resets it to): slot 6 is written as one word.
pub const DRIVE_NODISC: u8 = 0x07;
pub const LBA_MID_SIG: u8 = 0x14;
pub const SECNR_WORD: u16 = (LBA_MID_SIG as u16) << 8 | DRIVE_NODISC as u16;
const _: () = assert!(SECNR_WORD == 0x1407);
/// ATAPI PACKET, and its 6 command words (12 bytes).
pub const PACKET: u8 = 0xA0;
pub const PKT_WORDS: u16 = 6;

/// The STATUS (slot 1) word of a command being served: `status`, bit 8 =
/// raise INTRQ with it, bits 15..9 = the command's number from the token
/// `take_command` kept (bit 15 as read, CMD_SEQ bits 13..8 moved up one),
/// as `ide.rs` `post_status`. E0b and later; E0a writes only the plain
/// [`END_BSY`].
pub const fn status_word(status: u8, intrq: bool, tok: u16) -> u16 {
    status as u16 | (intrq as u16) << 8 | (tok & 0x8000) | ((tok << 1) & 0x7E00)
}
/// The acknowledge by number (`ack_command`): the token, bit 1 = 0.
pub const fn ack_word(tok: u16) -> u16 {
    tok & HW_TOKEN
}
/// Clear RESET_SEEN without touching COMMAND_PEND (`clear_reset_seen`).
pub const fn clear_reset_seen_word(hw: u16) -> u16 {
    hw & (HW_TOKEN | HW_CMD_PEND) | HW_RESET_SEEN
}
/// The IRQn test (plain form, bit 15 = 0): COMMAND_PEND set, then cleared.
pub const IRQ_TEST_ON: u16 = HW_CMD_PEND;
pub const IRQ_TEST_OFF: u16 = 0;
/// The end of a run that did not stop: BSY, no INTRQ, plain form.
pub const END_BSY: u16 = ATA_BSY as u16;

/// The E-pre write test on slot 4 (COMMAND / FEATURES; an MCU write changes
/// only the read-back, COMMAND_PEND does not rise): 0, 0xFFFF, walking 1,
/// walking 0, 0 again.
pub const NWT: usize = 35;
pub const WTEST: [u16; NWT] = {
    let mut w = [0u16; NWT];
    w[1] = 0xFFFF;
    let mut k = 0;
    while k < 16 {
        w[2 + k] = 1 << k;
        w[18 + k] = !(1u16 << k);
        k += 1;
    }
    w
};

/// The bus state the core shows (slot 17: RSTn, CSn0, CSn1, RD, WR) from
/// g1gate's live words (0x19: CSn0 bit 11, CSn1 12, RDn 13, WRn 14; 0x1A
/// bit 15 RSTn).
pub const fn bus_from_g1(lv1: u16, lv2: u16) -> u16 {
    (lv2 >> 15 & 1) | (lv1 >> 11 & 1) << 1 | (lv1 >> 12 & 1) << 2 | (!lv1 >> 13 & 1) << 3 | (!lv1 >> 14 & 1) << 4
}
/// The bus with nothing on it: RSTn high, both CS high, no strobe.
pub const BUS_IDLE: u16 = 0x07;

// ---- wrapper status ---------------------------------------------------------------------------------

/// With `core_run` set (R14 held, wrapper mode, DC_RSTn high, alive).
pub const ST_RUN: u16 = ST_HELD | ST_CORE_RUN;
const _: () = assert!(ST_RUN == 0x03E0);
/// The status word against `want`: fault first (41), DC_RSTn (42), then any
/// other difference (40). The engine is never armed: the whole word must
/// equal `want`.
pub const fn health6(st: u16, want: u16) -> Option<u8> {
    if st & ST_FAULT != 0 {
        Some(AB_FAULT6)
    } else if st & ST_RSTN == 0 || st & ST_RST_FELL != 0 {
        Some(AB_RSTFALL)
    } else if st != want {
        Some(AB_WSTATE)
    } else {
        None
    }
}

/// The AltStatus counts agree: the core's slot 24 high byte and g1gate's
/// 0x12 over the same window, within [`ALT_TOL`].
pub const ALT_TOL: u16 = 2;
pub const fn alt_agree(d_g1: u16, d_core: u16) -> bool {
    let d = if d_g1 > d_core { d_g1 - d_core } else { d_core - d_g1 };
    d <= ALT_TOL
}
/// A FIFO pop is allowed only if the lower of two level reads covers the
/// words still to read and the higher is not above a packet.
pub const fn pop_ok(l1: u16, l2: u16, remaining: u16) -> bool {
    let (lo, hi) = if l1 < l2 { (l1, l2) } else { (l2, l1) };
    remaining >= 1 && lo >= remaining && hi <= PKT_WORDS
}

// ---- timing ----------------------------------------------------------------------------------------

/// After PA30's release, before the first core read.
pub const CORE_RST_WAIT_MS: u32 = 1;
/// The D lines released / set, before they are read back (open drain, MCU
/// pull-up, line capacitance: ~1 us time constant).
pub const WR_SETTLE_US: u32 = 10;
/// NWE low.
pub const NWE_LOW_US: u32 = 2;
/// MCU_IRQn must follow COMMAND_PEND within this.
pub const IRQ_WAIT_US: u32 = 100;
/// The core's status must be 0x50 this long after its reset release.
pub const READY_WAIT_MS: u32 = 500;
/// The AltStatus count window (core vs g1gate) is at least this long.
pub const ALT_WIN_MS: u32 = 300;
/// The group refresh: every [`REFRESH_MS`]; more than [`REFRESH_MAX_MS`]
/// since the last one stops the run (ab 44). The group expires by itself
/// [`E_LONG_MS`] after its command (g1gate G_LOAD x 2^19 ticks).
pub const REFRESH_MS: u32 = 500;
pub const REFRESH_MAX_MS: u32 = 1_500;
/// The service poll.
pub const SERVICE_US: u32 = 500;
/// E0a: at most this long in all, and this long after the first command.
/// (run6s3: 12 s / 11.5 s, to see whether the BIOS asks again after
/// REQUEST SENSE; run6s2 saw nothing for 2 s.)
pub const E0A_MS: u32 = 12_000;
pub const OBS_MS: u32 = 11_500;

// ---- the run-time variant word (GPBR2) ----------------------------------------------------------

/// The variant word: the host writes it to GPBR2 ([`VARIANT_ADDR`]) with
/// the arm word, before the reset; the firmware latches it when it uses
/// the arm up, clears GPBR2, and logs it. 0 = the compiled-in run exactly.
/// Any bit outside [`VAR_KNOWN`] (or a reserved field value) refuses the
/// run before anything is driven.
pub const VARIANT_ADDR: u32 = 0x400E_1298;
/// Bits 1:0, the E0a / E0b observation after a command: 0 = [`OBS_MS`],
/// 1 = [`OBS_SHORT_MS`]; 2 and 3 reserved (refused). [`E0A_MS`] is the
/// cap either way, so every budget below holds for each choice.
pub const VAR_OBS_MASK: u32 = 0x3;
pub const VAR_OBS_SHORT: u32 = 1;
pub const OBS_SHORT_MS: u32 = 2_000;
/// The bits a variant may set (bits 31:2 reserved, must be 0).
pub const VAR_KNOWN: u32 = VAR_OBS_MASK;
/// Is `v` a variant this firmware knows?
pub const fn variant_ok(v: u32) -> bool {
    v & !VAR_KNOWN == 0 && v & VAR_OBS_MASK <= VAR_OBS_SHORT
}
/// The observation after a command for variant `v` (an unknown field value
/// gives the default; such a variant never runs, [`variant_ok`]).
pub const fn obs_ms(v: u32) -> u32 {
    if v & VAR_OBS_MASK == VAR_OBS_SHORT {
        OBS_SHORT_MS
    } else {
        OBS_MS
    }
}
const _: () = assert!(obs_ms(0) == OBS_MS && OBS_SHORT_MS <= OBS_MS && OBS_SHORT_MS < E0A_MS);

/// E2 (`ps-run6e`, `psload::run6e`) adds these fields to bits 1:0 (plan
/// `ag16k-ps-plan-runE2.md` §7, re-placed so that bits 1:0 keep their
/// meaning and 0 is the default run: disc D1 CD-ROM, first TEST UNIT READY
/// GOOD, no stop stage, stop at 0x71, stop at an unknown opcode, accept
/// SET_MODE, stop at a DMA read). Only a `ps-run6e` build accepts them
/// ([`variant_ok_e2`]); every other build refuses them ([`variant_ok`]).
///
/// Bits 5:4, the answer to the first TEST UNIT READY: 0 A GOOD, 1 B CHECK
/// UNIT ATTENTION 6/28/00 then GOOD, 2 C 6/29/00 then GOOD, 3 D NOT READY
/// 2/04/01 for [`run6e::NOTREADY_MS`](crate::run6e) after the first, then
/// 6/28/00, then GOOD.
pub const VAR_E2_TUR_SHIFT: u32 = 4;
pub const VAR_E2_TUR_MASK: u32 = 0x3 << VAR_E2_TUR_SHIFT;
/// Bits 11:8, the stop stage: 0 none, 1 before the first data phase, 2 at
/// the command after a GET_TOC, 3 at the command after a 0x70, 4 at a
/// CD_READ, 5 after the first sector of a CD_READ. 6..15 reserved.
pub const VAR_E2_STAGE_SHIFT: u32 = 8;
pub const VAR_E2_STAGE_MASK: u32 = 0xF << VAR_E2_STAGE_SHIFT;
pub const VAR_E2_STAGE_MAX: u32 = 5;
/// Bits 13:12, 0x71: 0 stop and log (D-1 default), 1 CHECK ILLEGAL
/// REQUEST 5/20/00 and go on; 2 and 3 reserved (no third-party reply data
/// is ever sent, D-1).
pub const VAR_E2_SEC_SHIFT: u32 = 12;
pub const VAR_E2_SEC_MASK: u32 = 0x3 << VAR_E2_SEC_SHIFT;
/// Bit 14: an unknown opcode is answered CHECK 5/20/00 (and E2 goes on)
/// instead of stopping.
pub const VAR_E2_UNK_CHECK: u32 = 1 << 14;
/// Bit 15: SET_MODE stops (default: its data-out is accepted and logged).
pub const VAR_E2_SETMODE_STOP: u32 = 1 << 15;
/// Bit 16: a DMA read is answered CHECK 5/24/00 (and E2 goes on) instead of
/// stopping. DMARQ is never driven either way.
pub const VAR_E2_DMA_CHECK: u32 = 1 << 16;
/// (Bit 17 was "CD-ROM DRIVE" at REQ_MODE 18..29 in run6f1; gone: it
/// overwrote the version field the BIOS checks.)
/// Bits 22:20, the fake disc: 0 D1 CD-ROM (default), 1 D0 audio CD, 2 D2
/// MIL-CD-like (two sessions), 3 D3 GD-like, 7 D7 no disc; 4..6 reserved.
/// (Bit 17, the stock REQ_MODE name of the plan, is gone: D-2 = our own.)
pub const VAR_E2_DISC_SHIFT: u32 = 20;
pub const VAR_E2_DISC_MASK: u32 = 0x7 << VAR_E2_DISC_SHIFT;
/// The bits a `ps-run6e` variant may set.
pub const VAR_KNOWN_E2: u32 = VAR_OBS_MASK
    | VAR_E2_TUR_MASK
    | VAR_E2_STAGE_MASK
    | VAR_E2_SEC_MASK
    | VAR_E2_UNK_CHECK
    | VAR_E2_SETMODE_STOP
    | VAR_E2_DMA_CHECK
    | VAR_E2_DISC_MASK;
const _: () = assert!(VAR_KNOWN_E2 == 0x0071_FF33 && VAR_KNOWN_E2 & VAR_KNOWN == VAR_KNOWN);
pub const fn var_tur(v: u32) -> u8 {
    ((v & VAR_E2_TUR_MASK) >> VAR_E2_TUR_SHIFT) as u8
}
pub const fn var_stage(v: u32) -> u8 {
    ((v & VAR_E2_STAGE_MASK) >> VAR_E2_STAGE_SHIFT) as u8
}
pub const fn var_sec(v: u32) -> u8 {
    ((v & VAR_E2_SEC_MASK) >> VAR_E2_SEC_SHIFT) as u8
}
pub const fn var_disc(v: u32) -> u8 {
    ((v & VAR_E2_DISC_MASK) >> VAR_E2_DISC_SHIFT) as u8
}
/// Is `v` a variant a `ps-run6e` build knows?
pub const fn variant_ok_e2(v: u32) -> bool {
    v & !VAR_KNOWN_E2 == 0
        && v & VAR_OBS_MASK <= VAR_OBS_SHORT
        && var_stage(v) as u32 <= VAR_E2_STAGE_MAX
        && var_sec(v) <= 1
        && (var_disc(v) <= 3 || var_disc(v) == 7)
}
const _: () = assert!(variant_ok_e2(0) && !variant_ok(1 << 4) && variant_ok_e2(1 << 4));
/// The 6 packet words must be in the FIFO this long after COMMAND_PEND.
pub const PKT_WAIT_MS: u32 = 50;
/// E0b: INTRQ high at most this long (not used by E0a).
pub const INTRQ_MAX_MS: u32 = 50;
/// After a RESET_SEEN: IN_RESET must end within this.
pub const SRST_WAIT_MS: u32 = 200;
/// The end: two AltStatus reads after the BSY write, within this.
pub const END_ALT_MS: u32 = 100;
pub const END_NALT: u16 = 2;
/// The longest step of the service loop between two refresh checks: a
/// RESET_SEEN (IN_RESET wait) and a packet (its 50 ms wait) in one pass,
/// plus the reads.
pub const MAX_STEP_MS: u32 = SRST_WAIT_MS + PKT_WAIT_MS + 20;
const _: () = {
    assert!(REFRESH_MS * 5 <= E_LONG_MS, "refresh at 1/5 of the group expiry or faster");
    assert!(REFRESH_MAX_MS < E_LONG_MS);
    assert!(REFRESH_MS + MAX_STEP_MS < REFRESH_MAX_MS, "no service step can make a refresh late");
    assert!(OBS_MS < E0A_MS);
};
/// Is a refresh due / late at `now` (ms) after the last one at `last`?
pub const fn refresh_due(now: u32, last: u32) -> bool {
    now.wrapping_sub(last) >= REFRESH_MS
}
pub const fn refresh_late(now: u32, last: u32) -> bool {
    now.wrapping_sub(last) > REFRESH_MAX_MS
}

/// Records kept: refreshes (time-stamped counters), commands taken.
pub const NREF: usize = 32;
pub const NCMD: usize = 2;
// E0a ends at E0A_MS after its start whatever OBS_MS says.
const _: () = assert!(NREF as u32 * REFRESH_MS > E0A_MS + 2 * REFRESH_MS);

/// The whole run: set-up and G0, E-pre (reset wait, ready, count window,
/// the bus cycles), E0a ([`E0A_MS`] at most: the observation after a
/// command never runs past it) and the end.
pub const EPRE_MS: u32 = CORE_RST_WAIT_MS + READY_WAIT_MS + ALT_WIN_MS + 100;
pub const RUN6_MS: u32 = 200 + G0_MS + EPRE_MS + E0A_MS + END_ALT_MS + 200;
const _: () = assert!(RUN6_MS as u64 * 3 / 2 + 1_000 <= TESTS_MS, "ps-run6 must fit ps-run4's TESTS_MS");

// ---- the words logged -------------------------------------------------------------------------------

/// One refresh record: time (ms since the tests began), status, the six
/// counters 0x12..0x17, compared samples 0x10 / 0x11, 0x1A, and the core's
/// last slot 0, slot 1, slot 24, slot 26 before it, and 0x19 (DMACKn in
/// bit 15).
pub const NREF_W: usize = 16;
/// The final words (R14 released, H16 stopped; combinational): 0x02..0x1A,
/// the captures 0x20..0x27, the ID.
pub const FIN6: [u8; 34] = {
    let mut f = [0u8; 34];
    let mut k = 0;
    while k < 25 {
        f[k] = 0x02 + k as u8;
        k += 1;
    }
    while k < 33 {
        f[k] = 0x20 + (k - 25) as u8;
        k += 1;
    }
    f[33] = W_ID;
    f
};
pub const NFIN6: usize = FIN6.len();

// ---- abort codes (Run B's 1..26 and Run C's 31, plus) ---------------------------------------------

/// An INTRQ rise (group 1 is never on in E0a).
pub const AB_INTRQ: u8 = 31;
/// The wrapper status is not as expected (master, DC_RSTn, alive, core_run,
/// master dropped).
pub const AB_WSTATE: u8 = 40;
/// A fault (status bit 4, 0x03 / 0x04) or a mismatching sample (0x0F).
pub const AB_FAULT6: u8 = 41;
/// DC_RSTn fell (0x16, status bit 10) or is low.
pub const AB_RSTFALL: u8 = 42;
/// A DMACKn fall (0x15), or DMACKn low (0x19 bit 15): DMARQ is never
/// driven in E0. v55g's `data_oe` has `~DC_DMACKn & ~DC_RDn` without CS,
/// so a DMACKn (A8, unproven) stuck low would let the core drive
/// DATA[7:0] on reads without CS; the fall counter does not see a line
/// that was low from the start, so the level is checked in E-pre and at
/// every refresh ([`dmackn_high`]).
pub const AB_DMACK: u8 = 43;
/// DMACKn (0x19 bit 15) high?
pub const fn dmackn_high(lv1: u16) -> bool {
    lv1 & 0x8000 != 0
}
/// A refresh late (> [`REFRESH_MAX_MS`]) or `grp_en` not as expected.
pub const AB_REFRESH: u8 = 44;
/// The write path: a released D line low (the FPGA drives MCU_DATA?), the
/// D lines did not take the value before NWE, or NRD / NCS not high.
pub const AB_WPATH: u8 = 45;
/// The E-pre write test (slot 4), or the SECNR / ERROR read-back.
pub const AB_WTEST: u8 = 46;
/// MCU_IRQn did not follow COMMAND_PEND.
pub const AB_IRQ: u8 = 47;
/// The core: ID, DEV_ID, CMD_SEQ bit, or not 0x50 within [`READY_WAIT_MS`].
pub const AB_CORE: u8 = 48;
/// E0b: INTRQ high too long (not used by E0a).
pub const AB_INTRQ_LONG: u8 = 49;
/// The packet: 6 words not in the FIFO within [`PKT_WAIT_MS`], more than 6,
/// or not empty after the 6 pops.
pub const AB_PKT: u8 = 50;
/// COMMAND_PEND on dev1 (0x80 bit 1).
pub const AB_DEV1: u8 = 51;
/// The mode check after a PA26 change (wrapper 0x00 / 0x01, core slot 12).
pub const AB_MODE: u8 = 52;
/// After a RESET_SEEN: IN_RESET did not end, or the SECNR rewrite / the
/// RESET_SEEN clear did not read back.
pub const AB_SECNR: u8 = 53;
/// An access outside [`access_ok`] (never: a firmware bug).
pub const AB_GUARD: u8 = 54;
/// The core's AltStatus count disagrees with g1gate's (or saturated).
pub const AB_ALTCNT: u8 = 55;

/// `PF r6 tests done=` bits: 1 pre, 2 PCK0, 4 init, 8 R14 + G0, 16 E-pre,
/// 32 group 4 on, 64 a command taken, 128 E0a's window to its end.
pub const DONE_EPRE: u8 = 16;
pub const DONE_GRP: u8 = 32;
pub const DONE_CMD: u8 = 64;
pub const DONE_E0A: u8 = 128;

/// Write-path failure kinds (`PF r6 tests werr=`).
pub const WERR_NONE: u8 = 0;
pub const WERR_BUSY: u8 = 1;
pub const WERR_DRIVEN: u8 = 2;
pub const WERR_SETTLE: u8 = 3;

// ---- ps-run6d: the write-path diagnostic (Run E0 failed in the write test) -------------------------

/// `ps-run6d` (run6e0 2026-11-28: slot 4 took 0, 0xFFFF and walking 1 bits
/// 0..4, then 0x0020 read back 0x0000): E-pre's preamble only (core out of
/// reset, ID / DEV_ID / CMD_SEQ), then three write passes that never stop
/// at a mismatch, each word with the D lines sampled four times and the
/// core's free-running counter (slot 14) read around it; then the rest of
/// E-pre recorded without stopping, wrapper mode, the normal end. No group
/// is ever enabled.
///
/// Pass 0: [`WTEST`] at Run E's timing; pass 1: [`WTEST`] with a long
/// settle and a long NWE; pass 2: [`WREP`] at Run E's timing (the failing
/// 0x0010 -> 0x0020 step, eight times).
pub const DPASSES: usize = 3;
pub const NWREP: usize = 16;
pub const WREP: [u16; NWREP] = {
    let mut w = [0u16; NWREP];
    let mut k = 0;
    while k < NWREP {
        w[k] = if k % 2 == 0 { 0x0010 } else { 0x0020 };
        k += 1;
    }
    w
};
/// Words per pass, and in all.
pub const DPASS_N: [usize; DPASSES] = [NWT, NWT, NWREP];
pub const NDW: usize = NWT + NWT + NWREP;
/// Settle before the read-back / NWE, and NWE low, per pass (us).
pub const DSETTLE_US: [u32; DPASSES] = [WR_SETTLE_US, 100, WR_SETTLE_US];
pub const DNWE_US: [u32; DPASSES] = [NWE_LOW_US, 10, NWE_LOW_US];
/// The early D sample, this long after the 0 bits were pulled low (us).
pub const DEARLY_US: u32 = 1;
const _: () = {
    let mut p = 0;
    while p < DPASSES {
        assert!(DSETTLE_US[p] > DEARLY_US && DSETTLE_US[p] <= 100 && DNWE_US[p] <= 10);
        p += 1;
    }
    assert!(DPASS_N[0] + DPASS_N[1] + DPASS_N[2] == NDW);
};
/// The word written at record `k` (pass, value).
pub const fn dword(k: usize) -> (usize, u16) {
    if k < NWT {
        (0, WTEST[k])
    } else if k < 2 * NWT {
        (1, WTEST[k - NWT])
    } else {
        (2, WREP[k - 2 * NWT])
    }
}
/// The core's free-running counter (48 MHz, wraps every 1.37 ms): a core
/// reset between two reads shows as a step back.
pub const SL_FREE: u8 = 14;
/// One record (`PF r6d w`): slot 4 before, slot 14 before, the kind (bits
/// 0..3 the write error `WERR_*`, bit 4 read-back unstable, bit 5 pre-read
/// unstable), D with every line released (`d0`), D [`DEARLY_US`] after
/// the 0 bits went low (`de`), D at the end of the settle (`d1`), D just
/// before NWE rises (`dn`), slot 4 after, slot 14 after.
pub const DREC_W: usize = 9;
pub const DR_PRE: usize = 0;
pub const DR_FR0: usize = 1;
pub const DR_KIND: usize = 2;
pub const DR_D0: usize = 3;
pub const DR_DE: usize = 4;
pub const DR_D1: usize = 5;
pub const DR_DN: usize = 6;
pub const DR_RB: usize = 7;
pub const DR_FR1: usize = 8;
pub const DK_RB_UNST: u16 = 0x10;
pub const DK_PRE_UNST: u16 = 0x20;
/// After the passes: wait this long for the core's 0x50 (a core reset
/// during the passes restarts its 175 ms counter).
pub const DREADY_WAIT_MS: u32 = 1_000;

// ---- E-pre: its writes and the evidence words (ps-run6) -------------------------------------------

/// Every core write E-pre makes (slot, value), in order: the slot-4 test,
/// the IRQn test on slot 0, SECNR, ERROR. All go through
/// [`ACC_CWR_EPRE`] (host test: each passes `access_ok` and
/// `write_value_ok`).
pub const EPRE_WRITES: [(u8, u16); NWT + 4] = {
    let mut w = [(0u8, 0u16); NWT + 4];
    let mut k = 0;
    while k < NWT {
        w[k] = (SL_CMD, WTEST[k]);
        k += 1;
    }
    w[NWT] = (SL_HW, IRQ_TEST_ON);
    w[NWT + 1] = (SL_HW, IRQ_TEST_OFF);
    w[NWT + 2] = (SL_SECNR, SECNR_WORD);
    w[NWT + 3] = (SL_ERROR, 0);
    w
};
/// Host Data-register reads since the last command.
pub const SL_HOSTDATA: u8 = 25;
/// The evidence (`PF r6 ev w= / e=`): the free counter (slot 14) before,
/// slot 0 (bit 4 IN_RESET = the host's reset / SRST), slot 1 (0x50; a
/// core reset shows 0x80 for 175 ms), slots 24 / 25 / 26
/// (host Status|AltStatus reads, Data reads, Device Control byte|writes),
/// the free counter after.
pub const EV_SLOTS: [u8; 5] = [SL_HW, SL_STATUS, SL_HOSTRD, SL_HOSTDATA, SL_DEVCTL];
pub const EV_W: usize = EV_SLOTS.len() + 2;

/// E0a: slot 6's low byte is not the SECNR written (0x07) and RESET_SEEN is
/// clear: the core was reset under the run (MCU_RSTn glitch: LBA_LOW back
/// to its 0x81 signature, RESET_SEEN and CMD_SEQ cleared), or the host
/// wrote the Sector Number register (slot 7's high byte, LBA_LOW_PREV,
/// then reads 0x07). `PF r6 ev k=` keeps slots 6 / 7 / 14 / 0.
pub const AB_CORE_RST: u8 = 56;
const _: () = assert!(AB_CORE_RST > AB_ALTCNT && DRIVE_NODISC == 0x07);

// ---- E0b (ps-run6b): DATA[7:0] + INTRQ, every PACKET answered CHECK CONDITION ---------------------

/// The stage of a `ps-run6b` build (the firmware picks it; [`STAGE`] stays
/// E0a for `ps-run6`).
pub const STAGE_B: u8 = E0B;
/// A refresh of E0b: group 4 (DATA[7:0]) and group 1 (INTRQ).
pub const GRP_CMDS_B: [u8; 2] = [c_grp_on(GRP_DATA_LO), c_grp_on(GRP_INTRQ)];
const _: () = {
    assert!(GRP_CMDS_B[0] == 0xBC && GRP_CMDS_B[1] == 0xB9);
    assert!(grp_want(STAGE_B) == (1 << 4 | 1 << 1));
    assert!(cmd_allowed6(0xB9, STAGE_B) && !cmd_allowed6(0xB9, E0A) && !cmd_allowed6(0xBD, STAGE_B));
};
/// At most this many packets answered (plan 8.3: K = 8).
pub const NPKT_B: usize = 8;
/// The CHECK CONDITION answer (`ide.rs` `finish_check`, NOT READY, no
/// disc): IRR C/D = 1, I/O = 1; ERROR = sense key 2 << 4; STATUS DSC | ERR
/// with INTRQ (bit 8) and the command's number ([`status_word`]).
pub const IRR_CHECK: u16 = 0x03;
pub const SENSE_NOT_READY: u8 = 0x02;
pub const ERR_NOT_READY: u16 = (SENSE_NOT_READY as u16) << 4;
pub const ST_CHECK: u8 = ATA_DSC | ATA_ERR;
const _: () = assert!(ERR_NOT_READY == 0x20 && ST_CHECK == 0x11);
/// The STATUS word of the answer to the command whose token is `tok`.
pub const fn check_word(tok: u16) -> u16 {
    status_word(ST_CHECK, true, tok)
}
/// GD-ROM packets without a data phase: answered CHECK CONDITION. Any
/// other opcode (REQ_SENSE 0x13, REQ_STAT 0x10, REQ_MODE 0x11, SET_MODE
/// 0x12, GET_TOC 0x14, CD_READ 0x30, the security 0x70 / 0x71, ...) asks
/// for a data phase E0b does not serve: it is recorded, not answered,
/// and E0b ends there (normal end, [`BSTOP_DATA`]).
pub const fn pkt_no_data(op: u8) -> bool {
    matches!(op, 0x00 | 0x20 | 0x21 | 0x22)
}
/// Why E0b's service loop ended (`PF r6b end stop=`).
pub const BSTOP_TIME: u8 = 0;
pub const BSTOP_MAX: u8 = 1;
pub const BSTOP_NONPKT: u8 = 2;
pub const BSTOP_DATA: u8 = 3;
/// E2 (`ps-run6e`): a command recorded and not answered by the table
/// (`PF e2 sum why=`, `run6e::WHY_*`); the loop watched on for
/// `run6e::E2_STOP_OBS_MS`.
pub const BSTOP_E2: u8 = 4;
/// E0b answers (`PF r6b pkt ans=`): taken (no newer command), or a newer
/// command was written meanwhile (slot 0's CMD_SEQ moved: the core dropped
/// the STATUS write if it came first; the newer one is taken next pass).
pub const ANS_NONE: u8 = 0;
pub const ANS_OK: u8 = 1;
pub const ANS_DROPPED: u8 = 2;
const _: () = assert!(INTRQ_MAX_MS == 50 && AB_INTRQ_LONG == 49);
/// The words of one E0b packet record (`PF r6b pkt w=`): slots 4, 5, 6, 7, 2
/// at the take, then the answer (kind, slot 1 after the STATUS write,
/// slot 13 at the first read after it) and the INTRQ time (us from the
/// answer to slot 13 = 0; 0xFFFF = cleared by the MCU after 20 ms).
pub const NPKW_B: usize = 5;

// ---- the slot-4 retry (run6e0 / run6b0: a lone 1 read back 0x0000 twice) --------------------------

/// On a write-test mismatch (and slot 1 still 0x50: no core reset), slot 4
/// is read again (a read-path glitch if it now shows the word), then
/// written again at the long timing ([`DSETTLE_US`] / [`DNWE_US`] pass 1,
/// D sampled four times) and read back, up to [`RT_TRIES`] times. The test
/// goes on if one attempt reads the word; at most [`RT_WORDS`] words may
/// be recovered so. `PF r6 rt` records every attempt ([`RT_W`] words: the
/// word index, the first read-back, slot 4 re-read, free counter before, the write kind, D
/// released / early / settled / under NWE, slot 4 after, free counter
/// after).
pub const RT_TRIES: usize = 2;
pub const RT_WORDS: u8 = 2;
pub const RT_N: usize = 4;
pub const RT_W: usize = 11;
pub const RT_SETTLE_US: u32 = DSETTLE_US[1];
pub const RT_NWE_US: u32 = DNWE_US[1];
const _: () = assert!(RT_N >= RT_TRIES * RT_WORDS as usize && RT_SETTLE_US == 100 && RT_NWE_US == 10);
/// E0b answer retries (`PF r6b pkt rt=` bits): IRR, ERROR, STATUS, the
/// INTRQ re-assert (slot 13 = 1: the STATUS write lost bit 8 and the host
/// had not read Status), the ack.
pub const BRT_IRR: u8 = 1;
pub const BRT_ERR: u8 = 2;
pub const BRT_ST: u8 = 4;
pub const BRT_IRQ: u8 = 8;
pub const BRT_ACK: u8 = 16;

// ---- run6b2: every core write at the long timing ---------------------------------------------------

/// From run6b2 every core write (`s11::write`, all ps-run6 builds but
/// ps-run6d) holds the 0 bits [`WR_SETTLE2_US`] before NCS3 / NWE and NWE
/// low [`NWE2_US`] (run6d's long pass, 35 / 35): the lone released line
/// (MCU pull-up only) gets time to recover from the coupling dip of the
/// falling lines. The released-lines check before keeps [`WR_SETTLE_US`].
/// ps-run6d keeps Run E's timing (its passes compare both).
pub const WR_SETTLE2_US: u32 = DSETTLE_US[1];
pub const NWE2_US: u32 = DNWE_US[1];
const _: () = assert!(WR_SETTLE2_US == 100 && NWE2_US == 10);
/// E0b: the STATUS retry without INTRQ (bit 8 already raised, or the host
/// already read Status): `PF r6b pkt rt=` bit.
pub const BRT_ST_NOIRQ: u8 = 32;

// ---- E1 (ps-run6c): REQUEST SENSE served by PIO data-in -------------------------------------------

/// The stage of a `ps-run6c` build.
pub const STAGE_C: u8 = E1;
/// A refresh of E1: groups 4 (DATA[7:0]), 1 (INTRQ), 5 (DATA[15:8]).
pub const GRP_CMDS_C: [u8; 3] = [c_grp_on(GRP_DATA_LO), c_grp_on(GRP_INTRQ), c_grp_on(GRP_DATA_HI)];
const _: () = {
    assert!(GRP_CMDS_C[2] == 0xBD && cmd_allowed6(0xBD, STAGE_C) && !cmd_allowed6(0xBD, STAGE_B));
    assert!(grp_want(STAGE_C) == (1 << 4 | 1 << 1 | 1 << 5));
};
/// The read FIFO level (the data the MCU staged for the host).
pub const SL_RLVL: u8 = 10;
/// Slot 24 as it stood at the last Command write (the previous command's
/// host Status | AltStatus reads).
pub const SL_HOSTRD_PREV: u8 = 27;
/// The access guard of E1: [`access_ok`] for stage E1, plus the byte count
/// high byte (slot 7, LBA_HIGH; its high byte LBA_LOW_PREV written back as
/// read) on a core write.
pub const fn access_ok_e1(mode: u8, acc: u8, a: u8) -> bool {
    access_ok(mode, acc, a, STAGE_C) || (mode == MODE_CORE && acc == ACC_CWR && a == SL_LBAH)
}
/// GD-ROM REQ_ERROR / REQUEST SENSE (0x13) reply, as `discimg::atapi::
/// req_error_reply` (stock GDEMU 6.0): 0xF0, 0, the sense key, five 0,
/// ASC, ASCQ. E1 answers NOT READY / MEDIUM NOT PRESENT (2 / 0x3A / 0).
pub const REQ_SENSE_OP: u8 = 0x13;
pub const ASC_NO_MEDIUM: u8 = 0x3A;
pub const SENSE_LEN: usize = 10;
pub const fn sense_reply(key: u8, asc: u8, ascq: u8) -> [u8; SENSE_LEN] {
    let mut r = [0u8; SENSE_LEN];
    r[0] = 0xF0;
    r[2] = key & 0x0F;
    r[8] = asc;
    r[9] = ascq;
    r
}
pub const SENSE_NODISC: [u8; SENSE_LEN] = sense_reply(SENSE_NOT_READY, ASC_NO_MEDIUM, 0);
/// The data word `i` of `n` bytes (low byte first, an odd tail padded 0).
pub const fn sense_word(d: &[u8; SENSE_LEN], n: usize, i: usize) -> u16 {
    let lo = if 2 * i < n { d[2 * i] as u16 } else { 0 };
    let hi = if 2 * i + 1 < n { d[2 * i + 1] as u16 } else { 0 };
    lo | hi << 8
}
/// The data phase: IRR I/O = 1, C/D = 0; STATUS DRDY | DSC | DRQ with
/// INTRQ; the completion IRR 0x03, STATUS DRDY | DSC with INTRQ
/// (`ide.rs` `send_data_in`, `complete(0, STATUS_IDLE)`).
pub const IRR_DATA_IN: u16 = 0x02;
pub const ST_DATA_IN: u8 = ATA_DRDY | ATA_DSC | ATA_DRQ;
pub const ST_ATA_IDLE: u8 = ATA_DRDY | ATA_DSC;
const _: () = assert!(ST_DATA_IN == 0x58 && ST_ATA_IDLE == 0x50);
/// The host must drain the staged words within this (the main firmware
/// waits 10 s; Holly's BIOS read the CDB within microseconds).
pub const E1_DRAIN_MS: u32 = 100;
const _: () = assert!(2 * INTRQ_MAX_MS + E1_DRAIN_MS + REFRESH_MS < REFRESH_MAX_MS);
/// E1: the staging (read FIFO not empty before, or not the words pushed
/// after), or the host did not drain it within [`E1_DRAIN_MS`].
pub const AB_E1: u8 = 57;
/// An E1 packet record answered with data (`PF r6b pkt ans=`).
pub const ANS_DATA: u8 = 3;
/// E1: the byte count (slots 6 / 7) retried (`PF r6b pkt rt=` bit).
pub const BRT_BC: u8 = 64;
/// E1: a read-FIFO push made once more (`PF r6b pkt rt=` bit).
pub const BRT_FIFO: u8 = 128;
