//! `ps-run5`: Run C of the Run 4 plan (`docs/research/ag16k-ps-plan-run4.md`
//! 3.4 "Phase C", build notes `docs/research/ag16k-ps-plan-run5-fw.md`): the
//! same v55g image and the same set-up as Run B (`psload::run4`: load, pre-H16
//! words, PCK0, R14, G0), then, instead of the walk, g1gate's mode 3: fixed
//! status bytes on the masked DATA[7:0] balls, driven only inside the
//! Dreamcast's own AltStatus read strobes (CSn1 = 0, A = 6, RDn = 0).
//!
//! The question: which ball is the Dreamcast's D7 (BSY), and does the BIOS
//! react to other status bits (more of the DATA map, and the write path)?
//! Pattern bit `j` is the ball the v5.5 map calls DATAj (g1gate ball
//! `3 + j`); that naming is the hypothesis under test.
//!
//! Run B facts this relies on (`ag16k-ps-runs-20261124.md` 20 / 21): DATA0..15
//! have no pull-up and keep the last driven level (so every pattern is
//! followed by restores, one AltStatus read per low ball), all 16 DATA balls
//! sink 4 mA without contention inside AltStatus reads, the BIOS polls
//! AltStatus at 60 Hz and did not react to 0xFF minus one bit for 16 reads.
//!
//! Pure: host tests (`tests/run5.rs`) and `tools/pinfind/psmodel.py --run5`
//! read this file. [`STEPS`] is the one table (psmodel parses it, one entry
//! per line).

pub use crate::run4::*;

use crate::run4 as r4;

// ---- commands (only what Run C adds to Run B's whitelist) ---------------------------------------

/// g1gate mode 3: the pattern on the masked DATA[7:0] in N + 1 AltStatus reads.
pub const MODE_PAT: u8 = 3;
pub const fn c_pat_lo(n: u8) -> u8 {
    0x40 + (n & 15)
}
pub const fn c_pat_hi(n: u8) -> u8 {
    0x50 + (n & 15)
}
pub const fn c_msk_lo(n: u8) -> u8 {
    0x60 + (n & 15)
}
pub const fn c_msk_hi(n: u8) -> u8 {
    0x70 + (n & 15)
}
/// The ball staged with every pattern step (mode 3 ignores it; staged so the
/// active words are deterministic).
pub const PAT_SEL: u8 = 3;
/// W and rest staged with every pattern step (ignored by mode 3).
pub const PAT_W: u8 = W_0US25;
pub const PAT_REST: bool = true;

// ---- the steps ---------------------------------------------------------------------------------

/// Step kinds, in run order.
pub const K_WALK0: u8 = 0;
pub const K_BSY: u8 = 1;
pub const K_WALK1: u8 = 2;
pub const K_READY: u8 = 3;
/// `j` of a step that does not test one ball.
pub const J_NONE: u8 = 8;

/// One mode-3 step: `mask` / `pat` = DATA[7:0] (bit j = ball DATAj), `n` =
/// N-1 (N AltStatus reads, one window each), `j` = the ball under test (walk
/// steps) or [`J_NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pat {
    pub kind: u8,
    pub j: u8,
    pub mask: u8,
    pub pat: u8,
    pub n: u8,
}

/// THE STEPS, in order (fewest simultaneous lows first):
///
/// N is small on purpose: DATA keeps the driven level (no pull-up), so the
/// BIOS sees a pattern from its first window until the restore read, and a
/// BIOS that reacts may leave its AltStatus poll (then no further window
/// and no restore can happen: the run ends, `AB_NOPOLL` / `AB_SLOW`).
///
/// Run 5d (`ag16k-ps-plan-run5-fw.md` 11) showed the BIOS drive probe: on
/// the first not-busy status it writes one byte 0xA0 (ATAPI PACKET), then
/// waits for DRQ, writes 6 words (the 12-byte packet) and goes quiet
/// waiting for INTRQ (never driven here). So the order is:
///
/// 1. `walk0` (8): one ball low (0xFF minus bit j), 4 reads, 1 low. Run B /
///    C: no reaction (0x7F included).
/// 2. `bsy` (2): 0x80 on all eight (7 lows), a single read, then 4 reads.
/// 3. `walk1` DATA7 (control): 0x80 again, 2 reads (busy: no reaction).
/// 4. `ready`: 0x50 (DRDY | DSC), 1 read, 6 lows, only while the BIOS is
///    still idle (nothing reacted before, [`ready_allowed`]): the first
///    not-busy status, so its writes (the PACKET command) are captured.
/// 5. `walk1` DATA6, 5, 4, 2, 1, 0 (7 lows, 2 reads): one bit high each;
///    while the BIOS waits for DRQ these should not react.
/// 6. `walk1` DATA3 last: 0x08 (DRQ): the BIOS writes its packet and goes
///    quiet; the run then ends (`AB_SLOW` / `AB_NOPOLL` after a reaction).
#[rustfmt::skip]
pub const STEPS: [Pat; 19] = [
    Pat { kind: K_WALK0, j: 0, mask: 0x01, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 1, mask: 0x02, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 2, mask: 0x04, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 3, mask: 0x08, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 4, mask: 0x10, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 5, mask: 0x20, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 6, mask: 0x40, pat: 0x00, n: 3 },
    Pat { kind: K_WALK0, j: 7, mask: 0x80, pat: 0x00, n: 3 },
    Pat { kind: K_BSY, j: 8, mask: 0xFF, pat: 0x80, n: 0 },
    Pat { kind: K_BSY, j: 8, mask: 0xFF, pat: 0x80, n: 3 },
    Pat { kind: K_WALK1, j: 7, mask: 0xFF, pat: 0x80, n: 1 },
    Pat { kind: K_READY, j: 8, mask: 0xFF, pat: 0x50, n: 0 },
    Pat { kind: K_WALK1, j: 6, mask: 0xFF, pat: 0x40, n: 1 },
    Pat { kind: K_WALK1, j: 5, mask: 0xFF, pat: 0x20, n: 1 },
    Pat { kind: K_WALK1, j: 4, mask: 0xFF, pat: 0x10, n: 1 },
    Pat { kind: K_WALK1, j: 2, mask: 0xFF, pat: 0x04, n: 1 },
    Pat { kind: K_WALK1, j: 1, mask: 0xFF, pat: 0x02, n: 1 },
    Pat { kind: K_WALK1, j: 0, mask: 0xFF, pat: 0x01, n: 1 },
    Pat { kind: K_WALK1, j: 3, mask: 0xFF, pat: 0x08, n: 1 },
];
pub const NSTEPS: usize = STEPS.len();
/// The index of the (gated) ready step.
pub const READY_IX: usize = 11;
/// The 4-read bsy step.
pub const BSY_IX: usize = 9;
/// The walk1 balls in run order (DATA7 the busy control first, DRQ last).
pub const WALK1_ORDER: [u8; 8] = [7, 6, 5, 4, 2, 1, 0, 3];
/// The last step of each kind (its `done` bit is set when it passed).
pub const fn last_of(kind: u8) -> usize {
    let mut i = NSTEPS;
    while i > 0 {
        i -= 1;
        if STEPS[i].kind == kind {
            return i;
        }
    }
    NSTEPS
}

/// Balls driven low at once by a step (mask & !pat).
pub const fn lows(p: &Pat) -> u32 {
    (p.mask & !p.pat).count_ones()
}
/// At most this many DATA balls sink at once (never 0x00 on all eight).
pub const MAX_LOWS: u32 = 7;
/// At most this many reads per step (one window each).
pub const MAX_N: u8 = 7;

const _: () = {
    let mut i = 0;
    let mut nlow = 0;
    let mut w1 = 0;
    let mut seen1 = 0u32;
    while i < NSTEPS {
        let p = STEPS[i];
        assert!(p.mask != 0 && p.pat & !p.mask == 0, "pattern bits only under the mask");
        assert!(lows(&p) <= MAX_LOWS && lows(&p) >= 1, "1..7 sinking balls");
        assert!(p.n <= MAX_N);
        match p.kind {
            K_WALK0 => assert!(i < 8 && p.j < 8 && p.mask == 1 << p.j && p.pat == 0 && p.j as usize == i),
            K_BSY => assert!((i == 8 || i == 9) && p.j == J_NONE && p.mask == 0xFF && p.pat == 0x80),
            K_WALK1 => {
                assert!(p.j < 8 && p.mask == 0xFF && p.pat == 1 << p.j && p.j == WALK1_ORDER[w1]);
                seen1 |= 1 << p.j;
                w1 += 1;
            }
            _ => assert!(i == READY_IX && p.j == J_NONE && p.mask == 0xFF && p.pat == 0x50),
        }
        nlow += lows(&p);
        i += 1;
    }
    assert!(w1 == 8 && seen1 == 0xFF);
    assert!(STEPS[BSY_IX].kind == K_BSY && STEPS[BSY_IX].n == 3 && STEPS[BSY_IX - 1].n == 0);
    assert!(STEPS[10].pat == 0x80 && STEPS[READY_IX - 1].kind == K_WALK1, "the busy control right before ready");
    assert!(STEPS[NSTEPS - 1].pat == 0x08, "DRQ last");
    assert!(nlow == 8 + 7 + 7 + 8 * 7 + 6);
};

/// Is `v` one of the nibbles of `f(step)` (lo / hi of mask / pattern)?
const fn nib_used(v: u8, which: u8) -> bool {
    let mut i = 0;
    while i < NSTEPS {
        let p = STEPS[i];
        let x = match which {
            0 => p.pat & 15,
            1 => p.pat >> 4,
            2 => p.mask & 15,
            _ => p.mask >> 4,
        };
        if x == v {
            return true;
        }
        i += 1;
    }
    false
}

/// The only command addresses ps-run5 may read: Run B's (sourcing balls
/// off), plus mode 3 (0xA3) and exactly the pattern / mask nibble commands
/// that some [`STEPS`] entry needs. Still never: modes 0, W 3, RELEASE,
/// core_run, group enables, INTRQ / DMARQ staging.
pub const fn cmd_allowed5(a: u8) -> bool {
    if r4::cmd_allowed(a, false) || a == 0xA3 {
        return true;
    }
    match a {
        0x40..=0x4F => nib_used(a & 15, 0),
        0x50..=0x5F => nib_used(a & 15, 1),
        0x60..=0x6F => nib_used(a & 15, 2),
        0x70..=0x7F => nib_used(a & 15, 3),
        _ => false,
    }
}
const _: () = {
    let mut i = 0;
    while i < NSTEPS {
        let p = STEPS[i];
        assert!(cmd_allowed5(c_pat_lo(p.pat)) && cmd_allowed5(c_pat_hi(p.pat >> 4)));
        assert!(cmd_allowed5(c_msk_lo(p.mask)) && cmd_allowed5(c_msk_hi(p.mask >> 4)));
        assert!(cmd_allowed5(c_n(p.n)));
        i += 1;
    }
    assert!(cmd_allowed5(c_mode(MODE_PAT)) && cmd_allowed5(c_ball(PAT_SEL)) && cmd_allowed5(c_w(PAT_W)));
    assert!(cmd_allowed5(c_rest(PAT_REST)) && cmd_allowed5(c_exp(true)) && cmd_allowed5(c_exp(false)));
    assert!(!cmd_allowed5(0xA0) && !cmd_allowed5(0xA7) && !cmd_allowed5(0xB2) && !cmd_allowed5(0xB4));
    assert!(!cmd_allowed5(0xB5) && !cmd_allowed5(0xB8) && !cmd_allowed5(0xBC) && !cmd_allowed5(0x80));
    assert!(!cmd_allowed5(0x81) && !cmd_allowed5(0x4F) && !cmd_allowed5(0x5F) && !cmd_allowed5(0x7E));
};

/// The staging words of a pattern step: 0x09 and 0x0A.
pub const fn pat_stage(p: &Pat) -> (u16, u16) {
    (stage_word(PAT_SEL, MODE_PAT, PAT_W, PAT_REST, true), (p.mask as u16) << 8 | p.pat as u16)
}
/// The active words (0x1B, 0x1C) right after a successful ARM.
pub const fn pat_act(p: &Pat) -> (u16, u16) {
    let (a0, a1) = act_words(PAT_SEL, MODE_PAT, PAT_W, PAT_REST, p.n);
    ((p.mask as u16) << 8 | a0, a1)
}
/// DATA[15:0] (0x18) right after the step: the masked balls keep the pattern
/// (no pull-up), every other DATA ball 1.
pub const fn pat_lv0(p: &Pat) -> u16 {
    0xFF00 | (p.mask & p.pat | !p.mask) as u16
}

// ---- the restore of DATA (no pull-up: every low is driven back) ---------------------------------

/// Restore order (DATA index): the v5.5 D7 first, so with the hypothesis
/// right every read the BIOS sees during the restores has BSY set again;
/// then DATA0..6, DATA8..15 (DATA8..15 only after a Holly write).
pub const RESTORE_ORDER: [u8; 16] = [7, 0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15];
const _: () = {
    let mut seen = 0u32;
    let mut i = 0;
    while i < 16 {
        seen |= 1 << RESTORE_ORDER[i];
        i += 1;
    }
    assert!(seen == 0xFFFF);
};
/// Rounds over the low DATA balls (a Holly write between the level read
/// and the ARM can make g1gate refuse with code 5; the next round re-reads).
pub const RESTORE_ROUNDS: u8 = 3;
/// g1gate ball index of DATA `d`.
pub const fn data_ball(d: u8) -> u8 {
    3 + d
}
/// The WALK entry of DATA `d` (run4 order: IORDY, DATA0..15, ...).
pub const fn data_entry(d: u8) -> &'static Ball {
    &WALK[1 + d as usize]
}
const _: () = {
    let mut d = 0;
    while d < 16 {
        assert!(data_entry(d).b == data_ball(d) && data_entry(d).rest);
        d += 1;
    }
};
/// g1gate's refusal "level mismatch".
pub const REF_LEVEL: u8 = 5;
/// Staging mask[15:8] / pattern[7:0] (0x0A).
pub const W_PATMSK: u8 = 0x0A;

/// The commands of one restore of DATA `d`: Run B's restore staging (ball,
/// mode 2, W 0.25 us, rest flag inverted, short expiry, N 1) plus mask = 0.
/// g1gate copies the staged mask into the active word 0x1B at every ARM,
/// whatever the mode; a mode-3 step leaves its mask staged, so without the
/// mask commands the restore's 0x1B reads `mask << 8 | ...` (Run C
/// 2026-11-28: 0x0180 after walk0 DATA0, expected 0x0080, ab 18). Mode 2
/// ignores the mask (it drives the one staged ball), so it is cleared only
/// to make the active words exact.
pub const fn restore_cmds(d: u8) -> [u8; 8] {
    anchor_cmds(d, false)
}
/// What a restore of DATA `d` must read back: staging 0x09, the staged mask
/// (0x0A bits 15..8), and the active words 0x1B / 0x1C after the ARM.
pub const fn restore_words(d: u8) -> (u16, u16, u16, u16) {
    anchor_words(d, false)
}

// ---- the upper byte refresh (Run C 2026-11-28 second run) -------------------------------------

/// Run C's second hardware run (`ag16k-ps-plan-run5-fw.md` 9): DATA[15:8] is
/// never driven by the pattern steps and floats (no pull-up); it read 0xFF
/// before the 4-window bsy step and 0xCC right after it (DATA8, 9, 12, 13
/// below the threshold) with DATA[7:0] exactly 0x80, no write, no fault.
/// The walk0 steps (one low each) never moved it, so no DATA[7:0] ball is
/// bridged to it at a low impedance; seven simultaneous falling edges
/// coupled into lines that were at an undefined, never-driven level. So:
/// before every multi-low step, DATA8..15 are driven to a solid 1 for one
/// AltStatus read each (Run B's level step: mode 1, rest 1, N 1), and a
/// ball found low is restored instead (mode 2). The pattern verdict looks
/// at DATA[7:0] only; DATA[15:8] after a multi-low step is logged and
/// restored like any low DATA ball.
pub const fn refresh_upper(p: &Pat) -> bool {
    lows(p) >= 2
}
/// DATA balls refreshed before a multi-low step.
pub const UPPER: [u8; 8] = [8, 9, 10, 11, 12, 13, 14, 15];

/// Run C's third hardware run (`ag16k-ps-plan-run5-fw.md` 10): even after
/// the refresh, DATA8 and DATA12 read 0 in the passive window after the
/// bsy step while every DATA[7:0] ball had been back at 1 for the whole
/// window (nothing driven, no write). The floating upper byte drifts by
/// itself, so the rest checks judge DATA[7:0] and the non-DATA balls only;
/// DATA[15:8] is logged (snapshots, the end dwell), refreshed before every
/// multi-low step (and before a walk0 step if it is not all 1), driven back
/// to 1 at the end, and a change inside a 1-low walk0 step still stops the
/// run (ab 34).
pub const LOWER: u16 = 0x00FF;
/// The rest check of Run C: DATA[7:0] at 1 and the 8 non-DATA balls at
/// their rest levels (DATA[15:8] not judged).
pub const fn at_rest5(lv0: u16, lv1: u16) -> bool {
    lv0 & LOWER == LOWER && lv1 & BALL_MASK_LV.1 == REST_LV.1
}
/// The end dwell (after every exit, R14 released, nothing driven, PCK0
/// still on so the live levels are sampled): one DATA / AltStatus sample at
/// the start and every [`DWELL_MS`], [`NDWELL`] samples: the upper byte's
/// drift with DATA[7:0] at rest.
pub const DWELL_MS: u32 = 100;
pub const NDWELL: usize = 6;

/// One single-read drive of DATA `d` to 1: `level` = the ball is at 1 (mode
/// 1, level-match, rest 1), else at 0 (mode 2 with the rest flag inverted:
/// Run B's restore). W 0.25 us, short expiry, N 1, mask 0.
pub const fn anchor_entry(d: u8, level: bool) -> Ball {
    if level {
        *data_entry(d)
    } else {
        restore_of(data_entry(d))
    }
}
pub const fn anchor_step(level: bool) -> (u8, u8, u8) {
    if level {
        (MODE_LEVEL, W_PROBE, 0)
    } else {
        (MODE_OPP, W_PROBE, 0)
    }
}
pub const fn anchor_cmds(d: u8, level: bool) -> [u8; 8] {
    let e = anchor_entry(d, level);
    let (m, w, n) = anchor_step(level);
    [c_ball(e.b), c_mode(m), c_w(w), c_rest(e.rest), c_exp(false), c_n(n), c_msk_lo(0), c_msk_hi(0)]
}
pub const fn anchor_words(d: u8, level: bool) -> (u16, u16, u16, u16) {
    let e = anchor_entry(d, level);
    let (m, w, n) = anchor_step(level);
    let (a0, a1) = act_words(e.b, m, w, e.rest, n);
    (stage_word(e.b, m, w, e.rest, false), 0, a0, a1)
}
const _: () = {
    let mut d = 0;
    while d < 16 {
        let (a, b) = (anchor_cmds(d, true), anchor_cmds(d, false));
        let mut k = 0;
        while k < 8 {
            assert!(cmd_allowed5(a[k]) && cmd_allowed5(b[k]));
            k += 1;
        }
        // the restore is still Run B's restore step
        let (m, w, n) = step_of(&restore_of(data_entry(d)), STEP_RESTORE);
        let (m2, w2, n2) = anchor_step(false);
        assert!(m == m2 && w == w2 && n == n2);
        d += 1;
    }
};
const _: () = {
    let mut d = 0;
    while d < 16 {
        let c = restore_cmds(d);
        let mut k = 0;
        while k < 8 {
            assert!(cmd_allowed5(c[k]));
            k += 1;
        }
        d += 1;
    }
};

// ---- the BIOS reaction and the D7 decision ----------------------------------------------------------

/// One step's bus reaction between its first and last snapshot: new CS
/// reads other than AltStatus, CS writes or DMACK falls.
pub const fn reacted(a: &[u16; NSNAP_W], b: &[u16; NSNAP_W]) -> bool {
    b[SN_RDO] != a[SN_RDO] || b[SN_WR] != a[SN_WR] || b[SN_DMACK] != a[SN_DMACK]
}

/// The D7 decision (`PF r5 d7 code=`).
pub const D7_FOUND: u8 = 0;
/// No step named a ball (the BIOS did not react to any pattern).
pub const D7_NONE: u8 = 1;
/// Two or more walk0 balls reacted, or the quiet single-high steps before
/// the first reaction named different balls (or the reacting pattern has
/// the named ball set).
pub const D7_INCONSISTENT: u8 = 2;
/// The decision could not run (a step before it did not complete).
pub const D7_NOT_RUN: u8 = 3;
/// The ball the v5.5 map calls DATA7.
pub const D7_HYP: u8 = 7;

/// The D7 decision over the steps in run order (`react[i]`, `ran[i]`).
/// It assumes that the BIOS, while idle, reacts to a not-busy status and
/// that its reaction can change its state (run 5d: after the first
/// not-busy it waits for DRQ), so only the steps up to the first reaction
/// are used:
/// - walk0 (0xFF minus bit j): exactly one reacted: D7 = that j (its BSY was
///   cleared); two or more: inconsistent.
/// - otherwise the first reacting bsy / walk1 / ready step k0: every quiet
///   single-high step before it (bsy, walk1: only ball b high) says "BSY is
///   b"; if they all name the same b and k0 does not have b set, D7 = b;
///   several different b, or k0 with b set: inconsistent; none, a step not
///   run before any reaction, or no reaction at all: none.
///
/// Returns (code, j); j = [`J_NONE`] unless found.
pub const fn d7_decide(react: &[bool; NSTEPS], ran: &[bool; NSTEPS]) -> (u8, u8) {
    let (mut na, mut a) = (0, J_NONE);
    let mut i = 0;
    while i < NSTEPS {
        if STEPS[i].kind == K_WALK0 && ran[i] && react[i] {
            na += 1;
            a = STEPS[i].j;
        }
        i += 1;
    }
    if na >= 2 {
        return (D7_INCONSISTENT, J_NONE);
    }
    if na == 1 {
        return (D7_FOUND, a);
    }
    let mut cand = 0u8;
    let mut i = 0;
    while i < NSTEPS {
        let p = STEPS[i];
        if !ran[i] {
            return (D7_NONE, J_NONE);
        }
        if p.kind != K_WALK0 {
            if react[i] {
                if cand == 0 {
                    return (D7_NONE, J_NONE);
                }
                if cand.count_ones() != 1 || p.pat & cand != 0 {
                    return (D7_INCONSISTENT, J_NONE);
                }
                return (D7_FOUND, cand.trailing_zeros() as u8);
            }
            if p.kind == K_BSY || p.kind == K_WALK1 {
                cand |= p.pat;
            }
        }
        i += 1;
    }
    (D7_NONE, J_NONE)
}

/// The ready step (0x50) runs only while the BIOS is still idle: every step
/// before it ran and nothing reacted (else its state has moved on and 0x50
/// would not be the first not-busy status it sees). If it is skipped, the
/// walk1 steps after it still run.
pub const fn ready_allowed(react: &[bool; NSTEPS], ran: &[bool; NSTEPS]) -> bool {
    let mut i = 0;
    while i < READY_IX {
        if !ran[i] || react[i] {
            return false;
        }
        i += 1;
    }
    true
}

// ---- the step verdict ----------------------------------------------------------------------------------

/// AltStatus reads counted beyond the engine's windows that the read timing
/// can explain: one. The firmware reads 0x12 right before the ARM and right
/// after it sees the engine disarmed (one poll, <= 0.5 ms + ~15 reads of
/// ~15 us); a Dreamcast read (60 Hz) falls into those ~0.6 ms with ~4 %
/// probability, into both with ~0.1 %. More means merged windows
/// (back-to-back reads inside one window) or a changed poll: stop.
pub const ALT_SLACK: u16 = 1;
/// AltStatus reads inside a step (0x12 after - before, from right before the
/// ARM to right after the disarm) against its windows (pulses): `None` if
/// plausible.
pub const fn window_verdict(alt_d: u16, pulses: u16) -> Option<u8> {
    if alt_d < pulses || alt_d > pulses + ALT_SLACK {
        Some(AB_WINDOW)
    } else {
        None
    }
}
/// The per-poll verdict: Run B's (follow, mismatch) plus the AltStatus count.
/// While a window is open its read is already counted (g1gate counts the
/// RDn fall, the window at its end), so the poll allows windows + 1 + the
/// edge slack.
pub const fn poll_verdict5(pulses: u16, follow: u16, mis: u16, alt_d: u16) -> Option<u8> {
    if let Some(ab) = poll_verdict(pulses, follow, mis) {
        return Some(ab);
    }
    if alt_d > pulses + 1 + ALT_SLACK {
        return Some(AB_WINDOW);
    }
    None
}
/// One pattern step's verdict: Run B's [`judge`] (fault, refusal, health,
/// expiry, count N, follow, mismatch), then the window count, then the
/// retained levels (`lv0` right after the step; checked only if the
/// Dreamcast wrote nothing during the step, `wrote`).
pub const fn judge5(s: &Step, p: &Pat, alt_d: u16, lv0: u16, wrote: bool) -> u8 {
    let j = judge(s, p.n);
    if j != AB_NONE {
        return j;
    }
    if let Some(ab) = window_verdict(alt_d, s.pulses) {
        return ab;
    }
    if !wrote && lv0 & 0xFF != pat_lv0(p) & 0xFF {
        return AB_PATTERN;
    }
    // One low ball moved the never-driven upper byte: a bridge?
    if !wrote && p.kind == K_WALK0 && lv0 >> 8 != 0xFF {
        return AB_BRIDGE;
    }
    AB_NONE
}

// ---- timing ------------------------------------------------------------------------------------------

/// A step's own time limit (firmware): twice N + 4 AltStatus periods; past
/// it the engine is stopped (the BIOS slowed its poll).
pub const fn step_limit_ms(n: u8) -> u32 {
    2 * (n as u32 + 4) * ALT_PERIOD_MS
}
/// After the ready step: the window in which the BIOS's writes are watched.
pub const READY_WATCH_MS: u32 = 500;
/// One step: the step, up to 7 restores (one read each, up to two periods),
/// the passive window, reads.
pub const fn pstep_ms(p: &Pat) -> u32 {
    // multi-low: the refresh of DATA8..15 and, if they drifted, their
    // restores (one AltStatus read each, consecutive reads)
    let upper = if refresh_upper(p) { 2 * UPPER.len() as u32 * ALT_PERIOD_MS } else { 0 };
    (p.n as u32 + 2) * ALT_PERIOD_MS + lows(p) * 2 * ALT_PERIOD_MS + upper + PASSIVE_MS + 15
}
/// The whole run: set-up and G0, every step (ready included) and its watch.
pub const RUN5_MS: u32 = {
    // + the end refresh of DATA8..15 and the end dwell
    let mut ms = 200 + G0_MS + READY_WATCH_MS + 2 * UPPER.len() as u32 * ALT_PERIOD_MS + DWELL_MS * (NDWELL as u32 - 1);
    let mut i = 0;
    while i < NSTEPS {
        ms += pstep_ms(&STEPS[i]);
        i += 1;
    }
    ms
};
/// Run C uses Run B's hold cap and deadline unchanged: it must fit Run B's
/// tests budget with the same margin.
const _: () = assert!(RUN5_MS as u64 * 3 / 2 + 1_000 <= TESTS_MS, "ps-run5 must fit ps-run4's TESTS_MS");

// ---- abort codes (Run B's, plus) -----------------------------------------------------------------------

/// More AltStatus reads than windows (merged windows / changed poll), or fewer.
pub const AB_WINDOW: u8 = 27;
/// A step took longer than [`step_limit_ms`] (STOP sent).
pub const AB_SLOW: u8 = 28;
/// A restore found no AltStatus read within the short expiry: the BIOS left
/// its poll (a reaction); DATA keeps the levels until a Holly write or the
/// power-off.
pub const AB_NOPOLL: u8 = 32;
/// Right after a step without a Dreamcast write, DATA did not hold the
/// pattern (a masked ball did not take its level).
pub const AB_PATTERN: u8 = 29;
/// DATA not back at 1 after [`RESTORE_ROUNDS`].
pub const AB_RESTORE: u8 = 30;
/// An INTRQ rise (never driven: unexpected).
pub const AB_INTRQ: u8 = 31;
/// A walk0 step saw a Dreamcast write during its windows, so the per-ball
/// pattern check (29) was skipped: that ball is not proven to be its own net
/// and the multi-low steps must not run.
pub const AB_UNPROVEN: u8 = 33;
/// DATA[15:8] (never driven by a pattern) changed during a 1-low walk0 step
/// without a Dreamcast write: a possible bridge to the walked ball.
pub const AB_BRIDGE: u8 = 34;
/// Stop after this step? (walk0 with a write during the step.)
pub const fn walk0_unproven(p: &Pat, wrote: bool) -> bool {
    p.kind == K_WALK0 && wrote
}

/// Clear counters and captures (0xB3) right before every step, so each
/// step's 4 captures are its own first non-AltStatus cycles (run 5d: 7
/// writes, the captures held the first 4 and were never read on the stop
/// path).
pub const CLEAR_EACH_STEP: bool = true;

/// `PF r5 tests done=` bits: 1 pre, 2 PCK0, 4 init, 8 R14 + G0, 16 walk0,
/// 32 bsy, 64 walk1, 128 ready (ran and passed).
pub const DONE_WALK0: u8 = 16;
pub const DONE_BSY: u8 = 32;
pub const DONE_WALK1: u8 = 64;
pub const DONE_READY: u8 = 128;

/// The capture words (0x20..0x27): {WR, CSn1, CSn0, A2..A0, 1}, DATA; x4.
pub const W_CAP: u8 = 0x20;
pub const NCAP_W: usize = 8;
/// Captures stored (0x1A bits 12..10).
pub const fn cap_n(lv2: u16) -> u8 {
    (lv2 >> 10 & 7) as u8
}
