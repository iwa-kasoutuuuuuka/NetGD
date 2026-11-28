# Run C firmware: ps-run5, status answers on DATA[7:0] (2026-11-28)

Plan: `ag16k-ps-plan-run4.md` 3.4 (Phase C). Previous run: Run B (`ag16k-ps-runs-20261124.md` §20 / §21: all 22 sinking balls pass at 4 mA; DATA0..15 have no pull-up and keep the last driven level; the BIOS polls AltStatus (CSn1 = 0, A = 6) at 60 Hz, RDn low ~100 ns). FPGA: the same v55g image (rbf `e1af92f4…`, 86,999 B), g1gate mode 3 (`H:\OpenGDEmu-ep2c5\docs\research\ep2c5-v55g.md`). **No FPGA change.** Built, not run on hardware.

Goal: prove which DATA ball is the Dreamcast's D7 (BSY) and, if the BIOS reacts, more of the DATA map and the write path. No ball is ever sourced against a low-resting line: mode 3 drives DATA only inside a Dreamcast AltStatus read strobe, when Holly is reading.

## 1. What it does

One power-on, the same as Run B up to G0 (ps-sweep9 gate, v55g load, PA30 / PA26 low, pre-H16 words, PCK0, status 0x01C0, clear, R14 low, status 0x01E0, 0.5 s passive baseline). The set-up code is a copy of `pinfind_run4.rs` (`pinfind_run5.rs`), so that the ps-run4 build is unchanged. Then the steps of `psload::run5::STEPS`, in order:

| # | stage | pattern / mask (bit j = v5.5 DATAj) | lows | reads | the BIOS sees | expected |
|---|---|---|---|---|---|---|
| 0..7 | walk0 j | 0x00 / 1 << j | 1 | 4 | 0xFF minus bit j (D7: 0x7F) | no reaction (Run B saw none in 16 reads) |
| 8 | bsy probe | 0x80 / 0xFF | 7 | 1 | 0x80 (BSY) | no reaction |
| 9 | bsy | 0x80 / 0xFF | 7 | 4 | 0x80 | no reaction |
| 10..17 | walk1 j | 1 << j / 0xFF | 7 | 2 | 1 << bit(j): D7 gives 0x80 (busy), every other ball BSY = 0 plus one bit (0x01 ERR .. 0x40 DRDY) | the real D7 behaves like bsy; others may make the BIOS move |
| 18 | ready (gated) | 0x50 / 0xFF | 6 | 1 | 0x50 (DRDY, DSC) | the BIOS may start its drive init (writes) |

Per step: snapshot (every ball at rest, no DC_RSTn fall, no new INTRQ rise, no mismatch); stage (ball 3, mode 3, W 0, rest 1, long expiry, N, pattern lo / hi, mask lo / hi); staging (0x09, 0x0A, 0x0B) read back; DATA = 0xFFFF; status healthy, not armed; ARM; status armed, ARM result 0, active words (0x1B / 0x1C) as staged; every 0.5 ms until disarmed: health, windows, follow, mismatches, AltStatus reads; then the verdict (`psload::run5::judge5`), the snapshot right after the step (DATA must hold the pattern unless Holly wrote), the restores, snapshot, passive 100 ms (500 ms after ready), snapshot. A Dreamcast write in the passive window is followed by another round of restores.

**Restores.** DATA has no pull-up, so every ball left low is driven back to 1 by Run B's restore step (mode 2, the rest flag inverted, one AltStatus read strobe, short expiry 43.7 ms), the v5.5 DATA7 first (with the map right, every read the BIOS sees during the restores has BSY set again), then DATA0..6, DATA8..15. Up to 3 rounds (a Holly write between the level read and the ARM makes g1gate refuse with code 5; the ball is retried). DATA must be 0xFFFF afterwards (`AB_RESTORE` 30).

**The D7 decision** (`psload::run5::d7_decide`, after step 17). A step "reacted" if, between its first and last snapshot, there was a CS read other than AltStatus, a CS write or a DMACK fall. Let A = walk0 balls that reacted, B = walk1 balls that behaved like the bsy step. |A| = 1: D7 = that ball, consistent only if it is in B. |A| = 0 and |B| = 1: D7 = that ball. Otherwise none (nothing stood out) or inconsistent (|A| >= 2, or the walk0 ball's walk1 step differs from bsy). **The ready step runs only if D7 was found and is the v5.5 DATA7 ball** (otherwise "0x50" with the v5.5 names would be some other byte on the real bus); before it, the captures are logged and the counters / captures cleared (status checked first: the clear also drops the sticky DC_RSTn flag).

Every exit (pass or fail): R14 released first, PCK0 off, the final words, `release_all`, nCONFIG low (Run B's exit). **After a failed step nothing is driven again, not even a restore**: DATA then keeps the pattern (or Holly's last write) until the next Holly write or the power-off. Power-cycle the Dreamcast after the run.

## 2. Stop rules (Run B's, plus)

Run B's codes 1..26 apply (the mismatch counter must be 0 in every snapshot: it is cleared at the init and before ready, and any mismatch stops the run) (`ag16k-ps-plan-run4-fw.md` 2): fault, refusal, health, ID, DC_RSTn, rest level, staging, expiry, count N, follow < windows, any mismatching sample, hang, whitelist. New:

| ab | cause |
|---|---|
| 27 | AltStatus reads during a step (0x12 read right before the ARM to right after the disarm) not in [windows, windows + 1]: merged windows (two back-to-back reads inside one window) or a changed poll. Slack 1 is what the read timing explains: the two counter reads bracket ~0.6 ms outside the engine's windows, where a 60 Hz read lands with ~4 % probability (both ends ~0.1 %). On every poll the limit is windows + 2 (an open window's read is already counted at its RDn fall, the window only at its end, plus the one edge read). A single merge is indistinguishable from one edge read, but then at most one extra read saw a level the retained bus shows anyway |
| 28 | a step longer than 2 x (N + 4) x 17 ms (STOP sent) |
| 29 | right after a step without a Dreamcast write, DATA[7:0] did not hold the pattern (follow only says "some masked ball matched"; this is the per-ball check) |
| 30 | DATA not 0xFFFF after the restore rounds |
| 31 | an INTRQ rise (never driven) |
| 32 | a restore found no AltStatus read in 43.7 ms: the BIOS left its poll |
| 33 | a walk0 step saw a Dreamcast write during its windows: the per-ball pattern check (29) was skipped, so that ball is not proven to be its own net; the run stops before any multi-low step (`psload::run5::walk0_unproven`) |
| 34 | DATA[15:8] (never driven by a pattern) changed during a 1-low walk0 step without a Dreamcast write: a possible bridge to the walked ball (section 9). After a multi-low step DATA[15:8] is not judged, only logged and restored |

Bounds: at most 54 pattern windows in the whole run (8 x 4 + 1 + 4 + 8 x 2 + 1) plus one window per restore; every window is one Dreamcast read strobe (~65 ns of drive, Run B); every step bounded by N, by time (28) and by the engine's 2.8 s expiry; the window count is cross-checked against the AltStatus counter (27) because g1gate counts windows, not RDn falls.

## 3. Safety and the current budget

- Whitelist (`psload::run5::cmd_allowed5`, host test `whitelist_adds_exactly_mode3_and_the_used_nibbles`): Run B's list with the sourcing balls off, plus exactly 0xA3 (mode 3) and the 22 pattern / mask nibble commands the table uses (0x40 41 42 44 48, 0x50 51 52 54 55 58, 0x60 61 62 64 68 6F, 0x70 71 72 74 78 7F). Never: modes 0, W 3, RELEASE, core_run, group enables, INTRQ / DMARQ staging (0x80 / 0x81), anything below 0x40. `psload::run4::cmd_allowed` is unchanged (still no Phase C in ps-run4). `ps-run5` with `ps-run4-source` does not compile.
- INTRQ (B4) and DMARQ (D11) are never driven; IORDY and the audio lines are never driven; only DATA0..7 by mode 3 and DATA0..15 by restores (driving 1, as Run B's level steps).
- **Simultaneous lows.** At most 7 of the 8 DATA[7:0] balls sink at once (bsy, walk1; ready 6; walk0 1; 0x00 is never used, `MAX_LOWS`). The low-lows-first order puts the 1-low walk0 before any multi-low step, and the first 7-low step is a single read (bsy probe).
- **Why 7 is acceptable** (`cyclone2-drive-limits.md`: sink abs-max +40 mA DC per pin, no per-bank limit in the handbook, only SSO guidance): the DATA lines have no pull-up and Holly does not drive them while it reads, so the steady current is ~0; each edge only moves the line capacitance (tens of pF x 3.3 V, ~0.1 nC per ball) through the 4 mA-setting driver. Run B drove each of the 16 DATA balls low inside 18 AltStatus reads without a single mismatch or fault, so no ball is held by something else at that moment. Even if a ball were a Holly output driving high, the estimate is ~22-26 mA for <= ~60 ns before its fault latch removes it (per ball, independent), inside the +40 mA sink rating; 7 such balls would be ~180 mA for tens of ns, once, after which every faulted ball is off and the run stops. With the 4 mA (slowest) setting, 7 balls switching is a small SSO case.
- Debugger: as Run B (no SWD / RTT memory window on the SMC range while PA28 is low).

## 4. What to watch on the TV (ask the user)

Setup as Run B: Dreamcast on, no disc, at the BIOS menu; the NetGD run starts ~10 s after its power-on and the steps take ~6-7.5 s after the load.

- **Expected (most likely): the menu does not change at all.** walk0 / bsy look to the BIOS like "drive busy / garbage" as before.
- During walk1 (about 3-4 s into the steps) the BIOS reads, for 2 reads each, "not busy" with one status bit: it may react. Possible visible effects: the disc icon / "no disc" area of the menu changes, the menu briefly stalls, the console resets (Dreamcast logo again: DC_RSTn stops the run) or the picture freezes.
- If ready (0x50) runs, the BIOS believes a drive is ready and may try to read a disc: watch for a disc / loading indication, an error, a reset to the logo, a freeze or a black screen.
- Ask the user afterwards: (a) unchanged menu, (b) changed (what, when), (c) frozen, (d) black, (e) reset / logo. Then **power-cycle the Dreamcast** (DATA may still hold a pattern after a stop) and restore census as after Run B.

## 5. Log

```text
PF r4 cfg ... (Run B's cfg line, from the shared load code)
PF r5 cfg nsteps= run_ms= max_lows= slack= ready_ix= bsy_ix= hyp=
PF r4 load / pre / init / g0                (Run B's formats)
PF r5 s i= kind= j= mask=0x pat=0x ab= st=[6] s=[4 x 10] rn=0x rk=0x rc= rl=[6] re=
        st = st_arm st_end windows follow mis AltStatus-reads; snapshots: before, right after the step,
        after the restores, after the passive window; rn / rk = DATA balls restored needed / done, rc =
        restore steps, rl = the last restore {ball, st_arm, st_end, pulses, follow, mis}, re = reacted
PF r5 d7 code= j= r0=0x rb= r1=0x ready= st_clr=0x   (code 0 found, 1 none, 2 inconsistent, 3 not reached)
PF r5 cap a=[0x1A + 8 capture words] b=[...]   (a before the ready clear, b at the end)
PF r4 fin n= w=[19]
PF r5 tests ab= done=<1 pre 2 PCK0 4 init 8 G0 16 walk0 32 bsy 64 walk1 128 ready> nstep= stop= d7= ready= unst= tb= us= restored=
PF s9 end ... / PF r4 end restored=
```

```powershell
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --run5 --strict --log run5.log
```

psmodel (`--run5`) recomputes the Run B head checks (gate, load, pre words, init, G0), each step's verdict (`judge5`), the retained pattern, the restores, the rest snapshots, the reaction per step (WARN with the counter deltas), the D7 decision from the reactions, the ready gate, the captured cycles decoded as task-file registers (e.g. `WR CS0 A=7 COMMAND = 0x00a0`, `WR CS1 A=6 DEVCTL`), the final words and the end lines. A run ended by ab 28 / 32 in a step that shows a reaction, or by ab 16 in the ready step after its writes, is a WARN ("ended after a BIOS reaction"), not a FAIL. A ball found low that went back to 1 by itself after a Holly write (restore skipped) is an INFO, not a failed restore; without any write it fails. A walk0 write followed by further steps fails. Tests: `tools/pinfind/tests/test_psmodel.py` class `Run5` (synthetic logs); `common/psload/tests/run5.rs`.

## 6. Build

```text
DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-run5   (mcu/netgd; target/openmenu.map backed up and restored, sha a905c2c0)
```

- `tools\pinfind\out\run5.elf` (not committed), sha256 `eb4724a47d80ebf6e573bf5e9e7ef2ffe121ff2c1e05f4e5a5be01eb46703156`, commit a0f94ccf, `run5.txt` beside it.
- Flash **114,576 B** (vector 184 + text 36,948 + rodata 5,004 + data 96 + flash1 72,344, the same streams as run4): 8,304 B free in the 122,880-byte application region. RAM .data 96 + .bss 3,236 + .uninit 4,096.
- Timing: the hold cap (23.3 s) and deadline (45 s) are Run B's; `RUN5_MS` (7.5 s estimate) x 1.5 + 1 s must fit Run B's tests budget (const assert).
- **ps-run4 unchanged:** rebuilt from this tree, its flash image (`objcopy -O binary`) is byte-identical to run4.elf 93f37778 (sha256 713c92c5…). `pinfind_run5.rs` is declared at the end of `pinfind.rs` and the shared code calls `super::rx` (same length as `r4`) because defmt's string order follows the source offsets of the log macros.

## 7. Open risks

- Nothing in Run C is hardware-tested; mode 3 and the pattern / mask path were simulated (g1gate tb), never run.
- The BIOS may not react to anything at the menu (Run B: no reaction to 0x7F). Then D7 stays undecided, the ready step does not run, and the result is only "mode 3 with up to 7 lows is electrically clean". A next step would be a longer exposure or the Phase A2 capture after power-on.
- With 1..4 reads per pattern the BIOS sees each pattern only briefly (plus the retained level until the restore read, ~17 ms); a BIOS that needs several consecutive reads may not react. Longer N is a table change, bounded by the risk below.
- A reacting BIOS may leave its AltStatus poll: then no further window and no restore is possible (g1gate drives DATA only inside AltStatus reads); the run ends (ab 32 / 28), R14 released, DATA keeps the pattern or Holly's last write. Not an electrical hazard (nothing drives against Holly), but the BIOS keeps reading that level until the power-off.
- Reactions are attributed per step; a reaction can also change the BIOS state for later steps (the decision rule assumes each step starts from the idle poll).
- The D7 rule needs either one walk0 reaction or seven walk1 reactions with one quiet ball; a BIOS that reacts only to DRDY (walk1 DATA6) leaves D7 undecided (logged, ready skipped).
- The ready step lets Holly write: write data is captured only for the first 4 non-AltStatus cycles; reads of other registers return the retained bus level (our last pattern / Holly's last write), which may take the BIOS further than intended (e.g. a packet command) before it times out or resets the bus.
- The 4 mA driver's real peak current is unmodelled; the monitor sees only the FPGA pad.

## 8. First hardware run (2026-11-28): ab 18 at the first restore, fixed

Log `H:\PicoSWD\census\run5_20261128.log` (not committed), ELF 5af289a6. Load, pre words, init, R14, G0 passed (G0: 30 AltStatus reads, nothing else). Step 0 walk0 DATA0: `st=[0x01e1, 0x01e4, 4, 4, 0, 4]` (armed, done, 4 windows, 4 followed, no mismatch, 4 AltStatus reads), DATA right after = 0xFFFE (DATA0 held the 0, as designed). The restore of DATA0 then armed (`rl=[3, 0x01e1, ...]`: ball 3, status armed, ARM result 0) and the active-word check right after the ARM failed: `stop(AB_STAGE)`, R14 released, STOP. Final status 0x09C0 (master released, "master dropped while armed" = this stop, no fault, ARM seq 2), valid compared samples 17 both before and after the restore ARM, mismatches 0.

Cause (firmware only): g1gate copies the staged mask into 0x1B (`{a_msk, a_mode, a_w, 2'b0, a_rest, 0}`) at every ARM, whatever the mode. walk0 DATA0 staged mask 0x01, the restore (Run B's staging: ball, mode, W, rest, expiry, N) did not touch the mask, so 0x1B read 0x0180 where the firmware expected Run B's 0x0080. In Run B the mask was never staged (always 0), so this never showed. Mode 2 ignores the mask (it drives only the staged ball), so the restore itself was the right one.

Driven: nothing unexpected. The restore was armed for DATA0 high for one AltStatus read, and stopped and R14 released within the few us of the active-word reads, before the next read (the compared-sample counter did not move). **DATA0 was not restored**: it kept 0 (snapshot 2: 0xFFFE), so the BIOS read 0xFE (BSY still set) until the power-off.

Fix: restores also stage mask 0 (`psload::run5::restore_cmds`: + 0x60, 0x70, both already whitelisted) and check the staged mask and the exact active words (`restore_words`). Host test `staging_and_active_words_through_the_whole_sequence` models g1gate's staging / ARM copy command for command, reproduces 0x0180 with the old restore commands, and checks every step followed by every possible restore and the next step.

## 9. Second hardware run (2026-11-28): the undriven upper byte drifted, fixed

Log `H:\PicoSWD\census\run5b_20261128.log` (not committed), ELF 405ebad5.

- Steps 0..7 (walk0, 1 low): all passed. Each one: 4 windows, follow 4, mis 0, 4 AltStatus reads. DATA right after the step was exactly 0xFFFF minus that bit, so **the upper byte stayed 0xFF in all eight**. The restore passed every time, and the BIOS did not react (AltStatus +11 per step, nothing else).
- Step 8 (bsy probe, 0x80, 7 low, 1 window): passed. DATA right after = 0xFF80, upper byte still 0xFF. All seven restores passed, then 0xFFFF.
- Step 9 (bsy, 0x80, 7 low, 4 windows): it started at 0xFFFF. The engine was clean: follow 4, mis 0, 4 AltStatus reads, no write, no fault. But right after the step DATA read **0xCC80**: DATA[7:0] exactly 0x80 as driven, and DATA8, 9, 12, 13 low. The old firmware judged all 16 bits, so it stopped with ab 29 before any restore. No compared sample was added after the step (232 both in the snapshot and the final words).
- End state: DATA was left at 0xCC80, so the BIOS read 0x80 (BSY still set) until the power-off.

Judgement: **coupling into floating lines, not a bridge.**
- DATA[15:8] is never driven in Run C and has no pull-up, so since power-on it sat at whatever level charge and leakage gave it, which reads as 1 but may be well below 3.3 V.
- The upper byte changed only after 4 windows of 7 simultaneous falling edges, and only on four lines.
- A low-impedance bridge from a DATA[7:0] ball to the upper byte would have pulled it in the 1-low walk0 steps, where that ball was driven low alone for 4 reads. None of the 8 walk0 steps moved it.
- Run B also drove every DATA ball separately and saw only the driven ball move.
- A Holly bus keeper can't be excluded. It would also explain the solid rail levels.

Fix (firmware only):
- **Upper byte refresh:** before every multi-low step, DATA8..15 are driven to a solid 1 for one AltStatus read each. This is Run B's level step: mode 1, rest 1, N 1, short expiry, mask 0. A ball that reads 0 gets Run B's restore instead. Logged as `fr=0x` in `PF r5 s` (0xFF00 = all eight). Cost: 8 reads (~140 ms) per multi-low step.
- **Pattern verdict on DATA[7:0] only (ab 29):** after a multi-low step, DATA[15:8] is logged (psmodel INFO "drifted") and any low upper ball is restored like every other low DATA ball.
- **New stop ab 34:** DATA[15:8] changing during a 1-low walk0 step without a Dreamcast write stops the run, since that would hint at a bridge to the walked ball.
- Tests: psload `upper_byte_drift`, plus the staging-model test extended with the level-step commands. psmodel `test_upper_byte_drift` covers the run's 0xCC80, the walk0 bridge stop and a missing refresh.

## 10. Third hardware run (2026-11-28): the upper byte drifts by itself, rest checks narrowed

Log `H:\PicoSWD\census\run5c_20261128.log` (not committed), ELF b58d4f91. The TV showed the BIOS menu, unchanged, as in every Run C run so far.

Steps 0..8 passed. Step 9 (bsy, 0x80, 7 low, 4 windows), timed by the AltStatus count (60 Hz, ~16.7 ms per read):

| when (AltStatus count) | DATA | note |
|---|---|---|
| 140..148 | - | refresh of DATA8..15, one read each (`fr=0xff00`) |
| 148 (snapshot 0) | 0xFFFF | |
| 148..152 | DATA0..6 low | the 4 windows; follow 4, mis 0 |
| 152 (snapshot 1) | 0xFF80 | upper byte 0xFF |
| 152..159 | | 7 restores, DATA0 first, DATA6 last: DATA0..6 were low for ~5..11 reads (~85..185 ms) in all |
| 159 (snapshot 2) | 0xFFFF | every ball at 1 |
| 159..165 | | passive 100 ms; nothing driven (compared samples 333 before and after), no write |
| 165 (snapshot 3) | 0xEEFF | DATA8, DATA12 low, so ab 16 |

So DATA8 and DATA12 went low within the 100 ms after **every DATA[7:0] ball was back at 1**, ~330..400 ms after they were refreshed. In run 5b it was DATA8, 9, 12, 13 (0xCC), right after the same step.

Analysis:
- **Not a low-impedance bridge.** In walk0, each DATA[7:0] ball was driven low alone for 4 reads and the upper byte never moved (8 steps, three runs).
- **A resistive path is unlikely.** The drop came after the lower balls were back at 1, so such a path would then pull the upper lines up, not down. Only a path with an RC lag of several hundred ms would fit.
- **The bit positions match** (8/0, 9/1, 12/4, 13/5). That suggests adjacent traces, i.e. capacitive coupling or leakage between neighbours, rather than chance.
- **Open question: leakage or coupling.** The upper byte held 1 for seconds during walk0 (floating since power-on) and dropped only after the 7-low bsy steps, even when refreshed right before them. Either the floating lines leak slowly (Holly input leakage, a keeper, or the board) and the multi-low edges move them closer to the threshold, or the coupling alone is enough. This run cannot separate the two.

Changes (firmware 7dfe7f3a):
- **Rest checks narrowed** (snapshots, restore result, post-passive check, ab 16 / 30): they judge DATA[7:0] and the eight non-DATA balls only (`psload::run5::at_rest5`). DATA[15:8] is logged; psmodel prints it as INFO with its timing.
- **Upper byte refreshed** before every multi-low step, and before a walk0 step if it is not all 1. A walk0 step still needs DATA[15:8] = 0xFF right before its ARM, and still stops with ab 34 if the step changes it.
- **Restores:** only DATA[7:0] normally. After a Dreamcast write, all 16 balls are restored, best effort, judged on DATA[7:0].
- **End of run (success):** DATA8..15 driven back to 1 (`PF r5 end fr=`, `rn=` = balls found low).
- **Diagnostic, every exit:** an end dwell after R14 is released and before PCK0 off, so nothing can drive but the live levels are still sampled. 6 samples of {AltStatus count, DATA}, 100 ms apart (`PF r5 end dn= dw=`). After a successful run DATA starts at 0xFFFF, so this measures the upper byte's drift with no DATA[7:0] edges at all. If it still drifts, the cause is leakage or a keeper; if it stays 0xFF for 500 ms, the drops come from the multi-low edges.

## 11. Fourth hardware run (2026-11-28): the BIOS reacted (PACKET protocol)

Log `H:\PicoSWD\census\run5d_20261128.log` (not committed), ELF ecd14ea0, the old step order (walk1 DATA0..7, ready last). TV: BIOS menu throughout.

| step | bus showed | windows / AltStatus | writes (cumulative) | DATA right after | result |
|---|---|---|---|---|---|
| 0..7 walk0 | 0xFF minus bit j (0x7F included) | 4 / 4 | 0 | 0xFFFF minus bit j | pass, no reaction |
| 8, 9 bsy | 0x80 | 1 / 1, 4 / 4 | 0 | 0xFF80 | pass, no reaction |
| 10 walk1 DATA0 | 0x01 (ERR, BSY clear) | 2 / 3 | **1** | **0x00A0** | pass; 14 balls restored (all but DATA5 / DATA7) |
| 11, 12 walk1 DATA1, 2 | 0x02, 0x04 | 2 / 2 | 1 | 0xFF02, 0xFF04 | pass, no new write |
| 13 walk1 DATA3 | 0x08 (DRQ) | 1 / 1, then no AltStatus read | **7** at the end | - | ab 28 (step too slow), R14 released |

End: the end dwell read DATA = 0x0000 at all 6 samples with +0 AltStatus reads. Final words: writes 7, other CS reads 0, DMACK 0, INTRQ rises 0, 0x1A = 0x9000 (**4 captures stored**).

Reading:
- **The ATAPI PACKET protocol.** The first status with BSY = 0 (0x01) made the BIOS write one byte 0xA0. 0xA0 is the PACKET command, written to the command register (CS0 A = 7; the capture would have shown it). It then waited for DRQ: 0x02 and 0x04 got no reaction. When 0x08 (DRQ) came, it wrote 6 more words, the 12-byte command packet to the data register. It then stopped reading AltStatus, probably waiting for INTRQ, which is never driven. The last packet word was 0x0000.
- **DATA map:**
  - BSY: 0x80 with only DATA7 high read as busy, and 0x01 read as not busy. So BSY = DATA7.
  - DRQ: the packet came exactly when only DATA3 was high, so DRQ = DATA3.
  - The command byte: Holly drove DATA7 and DATA5 to 1 and DATA0..4 and 6 to 0, i.e. 0xA0, consistent with v5.5 order for those bits.
  - The 16-bit write path: the upper byte went 1 to 0 in the same write, so Holly drives all of DATA8..15 on a write. DATA0, 5, 7 and 8..15 changed level because Holly drove them, which proves those 11 balls are on Holly's data bus. DATA1..4 and 6 were already 0.
  - The zeros after the packet are another full 16-bit write.
- **Why the capture was empty:** the 4 captures were taken. 0x1A said 4 stored, and they were the first 4 non-AltStatus cycles since the init clear: the 0xA0 command plus 3 packet words. The firmware read the capture words only just before the ready step and at the end of a successful run, so on the stop path nothing read them, and the log showed the never-filled buffers as zeros. Not an FPGA problem.
- **psmodel bug:** the end-dwell check passed with DATA[7:0] = 0x00 because a run with an abort skipped the check. Fixed: after a stop it is a WARN ("the pattern or Holly's last write stays on the bus"); after a successful run, DATA[7:0] off 1 fails.

Changes for the next run (run 5e, firmware a0f94ccf):
- **Captures per step.** Counters and captures are cleared (0xB3, status checked first) right before every step. Each step's 0x1A and 8 capture words are read right after it, pass or fail (`PF r5 s ... cp=[9]`), and again at the exit after the end dwell (`PF r5 end ... cp=[9]`: cycles after the last step, e.g. the packet after a stop). Each capture holds up to 4 cycles: {WR, CSn1, CSn0, A2..A0} plus DATA at the WRn rise. psmodel decodes them as task-file registers.
- **Post-stop snapshot.** A failing step gets one more snapshot (reads only, R14 already released), so a reaction after the stop (the packet writes) is visible. A run ended by ab 28 / 32 after a reaction is a WARN, and its engine words are not judged.
- **New order:** walk0 x8, bsy x2, walk1 DATA7 (0x80, the busy control), **ready 0x50**, walk1 DATA6, 5, 4, 2, 1, 0, **walk1 DATA3 (DRQ) last**.
  - Ready runs only while nothing has reacted yet (`ready_allowed`), so 0x50 is the first not-busy status. Its PACKET write is captured with CS / A.
  - The non-DRQ bits should then show no reaction.
  - DRQ last makes the BIOS write the packet (first 4 words captured) and go quiet. The run then ends with ab 28 / 32 as a BIOS-ended WARN.
  - If ready is skipped, the walk1 steps still run.
- **D7 rule** (`d7_decide`): only the steps up to the first reaction count, since the reaction moves the BIOS on.
  - If exactly one walk0 step reacted, D7 is that ball.
  - Otherwise every quiet single-high step before the first reacting step (bsy, walk1) names its high ball. D7 is found if they all name the same ball and the reacting pattern does not have it set.
  - On run 5d's data this gives D7 = DATA7.
- Still never: INTRQ / DMARQ drive, core_run, group enables, mode 0, RELEASE.
- psmodel decodes logs against the current table. To read the 5a..5d logs, use the commit they were built with.
