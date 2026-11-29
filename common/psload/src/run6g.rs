//! `ps-run6g`: Run E stage E3 (`docs/research/ag16k-ps-plan-runE3-dma.md`),
//! a CD_READ whose FEATURES bit 0 (DMA) is set served by Holly's G1 DMA.
//! E2's table (`psload::run6e`) answers every other command exactly as in a
//! `ps-run6e` build; this file is the pure part E3 adds: the variant bits,
//! the plan of a DMA read (E2's checks, then the DMA act), the access guard
//! of the data phase (0xBA and slot 19's DMA value only between the arming
//! and the end of the data phase), the refresh rules while group 2 is on
//! (or still expiring), the FIFO fill rule, the byte count, the limits and
//! the aborts (63..68, after E2's 58..62). The firmware is
//! `mcu/netgd/src/pinfind_run6g.rs`; `tools/pinfind/psmodel.py --run6`
//! mirrors this file.
//!
//! Sector contents: E2's generated pattern (`run6e::sector_word`), never
//! stock data or an IP.BIN.

pub use crate::run6e::*;

/// The stage number `PF r6 cfg stage=` / `PF r6 tests stage=` show.
pub const STAGE_G: u8 = E3;
const _: () = assert!(STAGE_G == 4 && E3 > E2);

// ---- the variant (GPBR2): E2's fields plus two ----------------------------------------------------

/// Bit 18: a DMA CD_READ gets E2's answer (stop `WHY_DMA`, or CHECK 5/24/00
/// with bit 16) instead of the DMA data phase: the E2 fall-back of a
/// `ps-run6g` image. Default 0 = serve it by DMA.
pub const VAR_G_DMA_OFF: u32 = 1 << 18;
/// Bit 19: the FIFO pushes of a DMA read at the fast timing
/// ([`WR_SETTLE_FAST_US`] / [`NWE_FAST_US`]), only if E3-pre's 35-word
/// test at that timing read every word back (else the long timing, logged,
/// no stop). Default 0 = the long timing (the one every run so far used).
pub const VAR_G_FAST: u32 = 1 << 19;
/// Stop stage 6 (bits 11:8, `ps-run6g` only): the first command after a
/// DMA CD_READ whose data phase drained is recorded, not answered.
pub const STAGE_AFTER_DMA: u8 = 6;
pub const VAR_KNOWN_G: u32 = VAR_KNOWN_E2 | VAR_G_DMA_OFF | VAR_G_FAST;
const _: () = assert!(VAR_KNOWN_G == 0x007D_FF33 && VAR_KNOWN_E2 & (VAR_G_DMA_OFF | VAR_G_FAST) == 0);

/// Is `v` a variant a `ps-run6g` build knows? (E2's rules, stage 6 too.)
pub const fn variant_ok_g(v: u32) -> bool {
    v & !VAR_KNOWN_G == 0
        && v & VAR_OBS_MASK <= VAR_OBS_SHORT
        && var_stage(v) <= STAGE_AFTER_DMA
        && var_sec(v) <= 1
        && (var_disc(v) <= 3 || var_disc(v) == 7)
}
const _: () = {
    assert!(variant_ok_g(0) && variant_ok_g(VAR_G_DMA_OFF | VAR_G_FAST) && variant_ok_g(6 << VAR_E2_STAGE_SHIFT));
    assert!(!variant_ok_g(7 << VAR_E2_STAGE_SHIFT) && !variant_ok_g(1 << 23));
    // ps-run6e refuses the new bits and stage 6.
    assert!(!variant_ok_e2(VAR_G_DMA_OFF) && !variant_ok_e2(VAR_G_FAST) && !variant_ok_e2(6 << VAR_E2_STAGE_SHIFT));
};
pub const fn dma_on(v: u32) -> bool {
    v & VAR_G_DMA_OFF == 0
}
pub const fn fast_wanted(v: u32) -> bool {
    v & VAR_G_FAST != 0
}

// ---- the plan of a DMA CD_READ ---------------------------------------------------------------------

/// DMA CD_READs served in one run at most (plan K3); the next is recorded,
/// not answered ([`WHY_DMA_MAX`]).
pub const NDMA_MAX: u8 = 4;
/// `PF e2 sum why=` / `PF e2 x why=`: more DMA reads than [`NDMA_MAX`].
pub const WHY_DMA_MAX: u8 = 12;
/// `PF e2 x a=` of a DMA read (E2's codes are 0..5).
pub const ACT_DMA: u8 = 6;

/// What a `ps-run6g` build does with one command: E2's act, or the DMA
/// data phase of `cnt` sectors from `fad`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GAct {
    E2(Act),
    Dma { fad: u32, cnt: u16 },
}

/// The plan of one command. `ndone`: DMA reads whose data phase drained so
/// far (stop stage 6); `nserved`: DMA reads served (data phase started or
/// not). A CD_READ (0x30, not 0x31) with FEATURES bit 0 and DMA on goes
/// through E2's plan with the DMA bit cleared and no byte-count limit: the
/// stop stages, the form, range, track and type checks and the 16-sector
/// limit are E2's; a PIO read there becomes the DMA act. Everything else is E2's plan unchanged.
pub fn plan_g(d: &mut Drv, v: u32, ndone: u8, nserved: u8, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32) -> GAct {
    if var_stage(v) == STAGE_AFTER_DMA && ndone >= 1 {
        return GAct::E2(Act::Stop(WHY_STAGE));
    }
    if !(dma_on(v) && cmd == PACKET && p[0] == OP_CD_READ && feat & 1 != 0) {
        return GAct::E2(plan(d, v, cmd, feat, bc, p, now));
    }
    // The PACKET byte count is no limit for a DMA read (Holly's G1 DMA
    // length is): the BIOS leaves the last data-in's there (run6f2: 408
    // after GET_TOC), which E2's PIO rule would refuse (below one sector).
    let _ = bc;
    match plan(d, v, cmd, feat & !1, 0, p, now) {
        Act::Read { fad, cnt } => {
            if nserved >= NDMA_MAX {
                GAct::E2(Act::Stop(WHY_DMA_MAX))
            } else {
                GAct::Dma { fad, cnt }
            }
        }
        a => GAct::E2(a),
    }
}

// ---- the data phase: guard, groups, refresh -------------------------------------------------------

/// Slot 19 = DMA device -> host (mode 1), the PIO flow controls off, the
/// packet bit not touched (mask 0x0F; `ide.rs` `set_dma_mode(ToHost)`).
pub const XFER_DMA_RD: u16 = 0x0F01;
/// Slot 19's read-back bits 0..3 (DMA mode, the two PIO flow controls).
pub const XFER_RB_MASK: u16 = 0x000F;
const _: () = assert!(XFER_DMA_RD & XFER_RB_MASK == 1 && XFER_OFF & XFER_RB_MASK == 0);
/// g1gate group 2 (DMARQ, ball D11); its command 0xBA.
pub const GRP_DMARQ: u8 = 2;
pub const C_DMARQ_ON: u8 = c_grp_on(GRP_DMARQ);
const _: () = assert!(C_DMARQ_ON == 0xBA);
/// 0x19 bit 1: the DMARQ pad (g1gate `lvl[17]` = pad 1).
pub const LV1_DMARQ: u16 = 0x0002;

/// Wrapper commands of a `ps-run6g` build: E1 / E2's, plus 0xBA only in the
/// data phase (`dphase`: from the arming refresh to the end of the data
/// phase). 0xBB, 0xBE, 0xB0, 0xB1 stay refused.
pub const fn cmd_allowed_g(a: u8, dphase: bool) -> bool {
    cmd_allowed6(a, STAGE_G) || (a == C_DMARQ_ON && dphase)
}
/// The access guard of a `ps-run6g` build (E1's with the commands above).
pub const fn access_ok_g(mode: u8, acc: u8, a: u8, dphase: bool) -> bool {
    access_ok_e1(mode, acc, a) || (mode == MODE_WRAP && acc == ACC_CMD && cmd_allowed_g(a, dphase))
}
/// The value of a core write: E2's rules, and slot 19 = [`XFER_DMA_RD`] in
/// the data phase only.
pub const fn write_value_ok_g(a: u8, v: u16, dphase: bool) -> bool {
    write_value_ok(a, v, STAGE_G) || (a == SL_XFER && v == XFER_DMA_RD && dphase)
}
/// The groups a refresh must leave on: 4 + 1 + 5, + 2 in the data phase.
/// Outside it bit 2 may still be set (a group cannot be switched off alone
/// on v55s: it expires ~2.8 s after its last 0xBA) and is not judged.
pub const fn grp_ok_g(lv2: u16, dphase: bool) -> bool {
    let want = grp_want(STAGE_G);
    if dphase {
        lv2 & LV2_GRP == want | grp_bit(GRP_DMARQ)
    } else {
        lv2 & LV2_GRP & !grp_bit(GRP_DMARQ) == want
    }
}
/// The bits of 0x19 that must agree across two reads (`wlive`): DMACKn,
/// DMARQ and INTRQ outside the data phase; INTRQ only in it (DMACKn and
/// DMARQ move with Holly's bursts).
pub const fn lv1_mask_g(dphase: bool) -> u16 {
    if dphase {
        0x0001
    } else {
        0x8000 | LV1_DMARQ | 0x0001
    }
}
/// DMACK at a refresh: in the data phase anything; outside it the falls
/// (0x15, since E-pre's clear) must still be the count read when the last
/// data phase ended (`allowed`), and DMACKn high.
pub const fn dmack_ok_g(falls: u16, lv1: u16, allowed: u16, dphase: bool) -> bool {
    dphase || (falls == allowed && dmackn_high(lv1))
}
/// The DMARQ pad high outside the data phase (DMA mode off: the core keeps
/// it low; group 2 may still be on).
pub const fn dmarq_bad_g(lv1: u16, dphase: bool) -> bool {
    !dphase && lv1 & LV1_DMARQ != 0
}

// ---- the FIFO, the byte count ---------------------------------------------------------------------

/// The core's dev0 read FIFO (4096 words, `ide_device.py`) and Holly's
/// burst (16 words; the core grants DMARQ only for a whole one).
pub const FIFO_WORDS: u32 = 4096;
pub const BURST_WORDS: u32 = 16;
/// A chunk: the words pushed with DMA off before it is armed (again):
/// a whole number of bursts, one burst below the FIFO's depth.
pub const PREFILL_WORDS: u32 = FIFO_WORDS - BURST_WORDS;
const _: () = assert!(PREFILL_WORDS % BURST_WORDS == 0 && PREFILL_WORDS == 4080);
/// The next chunk of a read with `rest` words still to send (<= 3 sectors:
/// all of it; 4 or more: [`PREFILL_WORDS`], then the rest). A read is whole
/// sectors (1024 words), so every chunk is a whole number of bursts.
pub const fn chunk_words(rest: u32) -> u32 {
    if rest < PREFILL_WORDS {
        rest
    } else {
        PREFILL_WORDS
    }
}
/// A sector is 1024 words, a whole number of bursts: no pad.
const _: () = assert!(SECTOR_BYTES / 2 % BURST_WORDS == 0);
/// The ATAPI byte count of `bytes` (slots 6 / 7): even, at most 0xFFFE
/// (`ide.rs`: an odd count stops the BIOS's DMA from starting).
pub const fn dma_bc(bytes: u32) -> u16 {
    (if bytes > 0xFFFE { 0xFFFE } else { bytes } & !1) as u16
}
const _: () = assert!(dma_bc(7 * 2048) == 14336 && dma_bc(32 * 2048) == 0xFFFE && dma_bc(3) == 2);

// ---- timing ----------------------------------------------------------------------------------------

/// The fast write timing (E3-pre, variant bit 19): the D lines' settle
/// (released check and 0 bits) and NWE low. v55s latches D and the address
/// ~3 clocks after NWE falls and needs >= 100 ns either side (v55s.v);
/// released lines read high at the 1 us sample (run6d).
pub const WR_SETTLE_FAST_US: u32 = 2;
pub const NWE_FAST_US: u32 = 1;
const _: () = assert!(WR_SETTLE_FAST_US < WR_SETTLE_US && NWE_FAST_US < NWE_LOW_US);
/// One FIFO push at the long timing with its level reads, worst case
/// (run6f1 measured ~257 us: 4 words in 1030 us).
pub const WORD_US_MAX: u32 = 400;
/// Pushes between two refresh / host checks during a chunk.
pub const FILL_CHECK_WORDS: u32 = 256;
/// From an arming: the first word must leave the FIFO within this (ab 64),
/// and a chunk must not stand still this long while in the FIFO (ab 65).
pub const E3_START_MS: u32 = 300;
pub const E3_STALL_MS: u32 = 300;
/// The whole exchange, from the first push to the FIFO empty, at most
/// (ab 65): 16 sectors at [`WORD_US_MAX`].
pub const E3_MAX_MS: u32 = 6_600;
/// Zero level reads in a row that end a chunk.
pub const E3_ZEROS: u8 = 2;
/// The completion must be posted within this of the FIFO found empty
/// (psmodel; the BIOS soft-resets a drive that stays BSY ~100 ms after the
/// data).
pub const E3_DONE_US: u32 = 5_000;
const _: () = {
    // The prefill refreshes between pushes: a check every FILL_CHECK_WORDS.
    assert!(E2_REF_MS + FILL_CHECK_WORDS * WORD_US_MAX / 1_000 + 50 < REFRESH_MAX_MS);
    // The longest read (16 sectors) at the long timing fits the exchange.
    assert!(MAX_SECTORS * 1024 * WORD_US_MAX / 1_000 <= E3_MAX_MS);
    // An exchange that starts at the end of E0A_MS still ends inside the
    // tests' budget (the service loop ends after the exchange).
    assert!((RUN6_MS + E3_MAX_MS + 2 * INTRQ_MAX_MS) as u64 <= TESTS_MS);
};

// ---- aborts (E2 has 58..62) ------------------------------------------------------------------------

/// A chunk's pushes: FIFO not empty before, a push not counted (slot 10),
/// or the exchange past [`E3_MAX_MS`].
pub const AB_E3_PUSH: u8 = 63;
/// No word of the first chunk left the FIFO within [`E3_START_MS`] of the
/// arming.
pub const AB_E3_START: u8 = 64;
/// A chunk stood still for [`E3_STALL_MS`] after words had left (or a later
/// chunk at all), or the exchange passed [`E3_MAX_MS`].
pub const AB_E3_STALL: u8 = 65;
/// The level rose while DMA was on (no push then: a sentinel, never).
pub const AB_E3_LEVEL: u8 = 66;
/// The DMARQ pad high outside the data phase.
pub const AB_E3_DMARQ: u8 = 67;
/// The host ended a second data phase (new command / reset): the first one
/// goes back to E2, the second stops.
pub const AB_E3_HOST2: u8 = 68;
/// Slot 19 (DMA on / off) did not read back after two writes.
pub const AB_E3_XFER: u8 = 69;
const _: () = assert!(AB_E3_PUSH == AB_E2_SECNR + 1);

/// `PF e3 d w=`: one DMA read's record, these u32 words in this order.
pub const Q_K: usize = 0;
pub const Q_ST: usize = 1;
pub const Q_FAD: usize = 2;
pub const Q_CNT: usize = 3;
/// Words staged before the arming; pushed in all; the level after the
/// prefill.
pub const Q_PRE: usize = 4;
pub const Q_PUSHED: usize = 5;
pub const Q_LV0: usize = 6;
/// us: the prefill; arming -> the first word out; arming -> empty; empty
/// -> the completion STATUS written.
pub const Q_FILL_US: usize = 7;
pub const Q_FIRST_US: usize = 8;
pub const Q_EMPTY_US: usize = 9;
pub const Q_DONE_US: usize = 10;
/// 0x15 (DMACK falls) at the arming and after DMA off.
pub const Q_D15A: usize = 11;
pub const Q_D15B: usize = 12;
/// ms (the tests' clock, as `PF r6 ref` t=) at the arming and after DMA
/// off: the refreshes between are the data phase's.
pub const Q_TARM: usize = 13;
pub const Q_TEND: usize = 14;
/// Core slot 24 (Status | AltStatus reads) and 25 (PIO Data reads) at the
/// arming and at the end.
pub const Q_H24A: usize = 15;
pub const Q_H24B: usize = 16;
pub const Q_H25A: usize = 17;
pub const Q_H25B: usize = 18;
/// Refreshes in the data phase; level reads skipped (never two equal
/// samples); fast pushes made again at the long timing; chunks pushed.
pub const Q_NREF: usize = 19;
pub const Q_NSKIP: usize = 20;
pub const Q_NSLOW: usize = 21;
pub const Q_NCHUNK: usize = 22;
pub const NQ: usize = 23;

/// `PF e3 d st=` bits.
pub const QS_FILLED: u16 = 1;
pub const QS_ARMED: u16 = 2;
pub const QS_MOVED: u16 = 4;
pub const QS_PUSHED: u16 = 8;
pub const QS_EMPTY: u16 = 16;
pub const QS_OFF: u16 = 32;
pub const QS_HOST: u16 = 64;
pub const QS_FAST: u16 = 128;

/// `PF e3 pre` result: the fast pass not asked, passed (fast pushes on),
/// failed (long timing kept).
pub const FP_OFF: u8 = 0;
pub const FP_ON: u8 = 1;
pub const FP_FAILED: u8 = 2;
