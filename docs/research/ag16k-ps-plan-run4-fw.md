# Run B firmware: ps-run4, the v55g load and the gated G1 walk (2026-11-28)

Plan: `ag16k-ps-plan-run4.md` section 3 (Run B). Previous run: ps-sweep12 (Run A, `ag16k-ps-runs-20261124.md` §19: B4 = INTRQ net, H1). FPGA image and register map: `H:\OpenGDEmu-ep2c5\docs\research\ep2c5-v55g.md` (authoritative), `fpga/v55g-ep2c5/g1gate.v`. Built, not run on hardware.

## 1. What it does

One power-on. The ps-sweep9 gate first (#0 AG16K control 582, #1 stage0 prefix 12707, both exact, or nothing else runs), then one full load of v55g, then, inside the hold, the walk:

1. PA30 low (R9, core held in reset; `core_run` is never set either), PA26 low (N8, wrapper mode: the core never sees CS).
2. **Pre-H16 words** (H16 stopped, every register at its configuration value, no command can execute): `PRE_ADDRS` = ID 0x5C55, version 1, status 0x0000, the 16 walking-1 words, `{0xA5, addr}` echoes, three command addresses (they read the status, 0), ID again. Every address line 0 and 1. Right before each of the three command-address reads (0x40 / 0x80 / 0xFF) the status is read again and must be 0 with a stable read (H16 stopped, no command can execute); otherwise that read is not issued (`ab=10`, `h16=true` in the log). Any wrong word (`ab=10`), unstable read (`ab=13`) or a dead bus (`ab=3`) ends here: no PCK0.
3. PCK0 on PA21 (sweep 11's `pck0_on`, MDDR before PDR).
4. Status must reach **0x01C0** (wrapper, DC_RSTn, alive) within 10 ms; clear (0xB3); status 0x01C0, staging 0x001F, seq 0, 0x1A = 0x8000, fault words and first-fault 0.
5. **R14 low** (PA28). Status must be **0x01E0**.
6. **G0**: 0.5 s passive. Every ball at its rest level, AltStatus reads counted (the Dreamcast is polling), no other CS read / write / DMACK, no DC_RSTn fall, no mismatch, no compared sample (nothing driven).
7. **The walk**, `psload::run4::WALK` in order, one ball at a time. Per ball: ID / version recheck; passive 100 ms; three engine steps; passive 100 ms. Steps:
   - **level**: mode 1, drive the rest level, 4 ms (4 reads on DATA). Only right after the rest level was read back.
   - **probe**: mode 2, opposite level, **0.25 us**, 4 pulses (2 reads on DATA).
   - **full**: mode 2, opposite level, 16 pulses: IORDY 0.5 us, others 1 us, DATA one AltStatus read strobe each.
   Before each ARM: the six staging commands (ball, mode, W, rest, expiry, N), then 0x09 / 0x0B read back as commanded, the ball's live level = rest, status healthy and not armed. After the ARM: status must show armed with ARM result 0, and 0x1B / 0x1C (active settings) must match. Then every 0.5 ms until disarmed: status, pulses, follow, mismatches (`psload::run4::poll_verdict`, pulses read before follow). Any fault / health problem, **any pulse the pad did not follow** (follow < pulses) or any mismatching sample: R14 released at once, then STOP, then the stop. Pulses are 1 ms apart (AltStatus reads 17 ms), so at most one non-followed pulse is driven after the probe. After the disarm: pulses, follow, faults, mismatches; the verdict (`psload::run4::judge`).
8. Every exit (pass or fail): **R14 released first**, PCK0 off (the J2 watchdog removes every enable a second way), the final words (`FIN`, reads below 0x40 only, combinational), `release_all` (PA26, PA30, bus), nCONFIG low.

Walk order (sinking first, `cyclone2-drive-limits.md`): G3 IORDY A6, G4 DATA0..7, G5 DATA8..15, G6 CDCLK E1 / SCK A3 / SDAT B3 / LRCK F3 / EMPH D8, then G1 INTRQ B4, G2 DMARQ D11. **G1 and G2 (sourcing, near the -25 mA abs-max) are OFF in this build**: they are walked only with the cargo feature `ps-run4-source` (`SOURCE_ON`, logged as `src=` in `cfg` and `tests`). Default build: 22 balls, ~12.4 s.

## 2. Stop rules

Any of these stops the whole walk at once (R14 released before anything else, then the exit of 1.8):

| ab | cause |
|---|---|
| 1 / 2 | deadline or hold cap tripped / nSTATUS or CONF_DONE not high (checked before every step and every poll) |
| 12 | status not as expected (master, wrapper, alive, core_run, master-dropped bits), or configuration words wrong |
| 13 | a read without two equal samples (4 tries) |
| 14 | ID / version changed |
| 15 | DC_RSTn low or fell (status bits 7 / 10, or the counter) |
| 16 | a ball off its rest level in any snapshot or right before an ARM |
| 17 | G0: no AltStatus polling, or other bus traffic |
| 18 | staging / active words not as commanded |
| 19 | ARM refused (g1gate's code in status 15..12) or not armed |
| 20 | fault latched (status bit 4, 0x03 / 0x04) |
| 21 | engine expired before its N pulses / reads |
| 22 | done, but the count is not N |
| 23 | **the pad did not follow every pulse** (follow < pulses): hard fail, also without a fault (mid-rail contention may never trip the latch); checked on every poll during the step, not only at its end |
| 24 | a mismatching sample without a fault |
| 25 | still armed past expiry + 50 ms (STOP sent) |
| 26 | a command outside the whitelist (cannot happen: firmware bug guard) |

## 3. Safety

- Unchanged from sweep 11 / 12: PFGO arm; only `DRIVE_MASK` lines, open drain low only; D0..D15 never outputs; PA21 push-pull only as PCK0 (422e4d92 order kept); every bus cycle with interrupts masked and only if nothing has tripped; `release_all` from `fpga_off` (deadline hook, hold cap, panic, HardFault, halt) and at the end of the tests. `release_all` now starts with `master_release` (PA28 ODR) under `ps-run4`.
- **Commands.** Every wrapper read of 0x40..0xFF is a command. The firmware issues them only through `cmd`, which refuses anything outside `psload::run4::cmd_allowed(a, SOURCE_ON)`: balls 2..23 (0x80 INTRQ / 0x81 DMARQ only with `ps-run4-source`), modes 1 / 2, W 0..2, rest, expiry, N, ARM, STOP, CLEAR. Never: 0x40..0x7F (Phase C pattern / mask), 0xA0 / 0xA3 (modes 0 / 3), 0xA7 (W 3), 0xB2 (RELEASE, unused), 0xB4 / 0xB5 (core_run), 0xB8..0xBF (group enables). Status and data reads are all below 0x40. **Phase C does not run in this build** (host test `commands_never_phase_c_core_or_groups`).
- **Debugger.** The bus is bit-banged GPIO (the SMC does not own the pins in this build), so a debugger memory access cannot produce a bus cycle. Still: no SWD / RTT memory window may be pointed at the SMC NCS3 range, and nothing but RTT reading should run on the probe while PA28 is low.
- The pulse engine needs no group enable (`eng_oe = e_arm & e_drive & e_mask & qual`); the guards are R14, the fault latch, the expiry, the firmware's sequencing and the stop rules. No group enable is ever issued.
- DATA steps use the long expiry (2.80 s; reads at 60 Hz), bounded by N; the others the short one (43.7 ms).
- The DC_RSTn interlock depends on the unproven RSTn ball (D15): R14 is the real guard.
- Hold cap 23.3 s (SysTick), deadline 45 s after the 10 s wait.

## 4. Log

```text
PF r4 cfg len= ck= pred= tol= lz= hold_ms= tests_ms= walk_ms= budget_ms= limit_ms= nball= src= npre=
PF s11 bus ...
PF r4 load r= clk= pred= dok= ... meas= line= post=[4]
PF r4 pre n= bad= unst= h16= w=[30]
PF r4 init st_on=0x st_clr=0x stage=0x seq=0x lv2=0x flt=0x held=0x
PF r4 g0 a=[10] b=[10]                    snapshot = ALT RDO WR DMACK RST INTRQ MIS VALID_LO LV0 LV1
PF r4 b i=<walk idx> ball=<g1gate idx> ab= ns=<steps> st=[5 x ns] s=[10 x snapshots]
                                          step = st_arm st_end pulses follow mis; snapshots: start, after passive,
                                          after level, after probe, after full, after passive
PF r4 fin n= w=[19]                       status, faults lo/hi, first fault, its levels x3, seq, counters, mis, valid, 0x1A, ID
PF r4 tests ab= done=<1 pre, 2 PCK0, 4 init, 8 R14+G0, 16 walk> nball= stop=<walk idx + 1, 0 none> src= unst= tb= us= restored=
PF s9 end Done ... full=1 restored=
PF r4 end restored=
```

Logged after nCONFIG low, 20 ms between ball lines so the host drains the 4 KB RTT buffer (~3.5 KB in all).

```powershell
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --run4 --strict --log run4-run.log
```

psmodel recomputes every check and the step verdict from `run4.rs` (V55G, WALK, PRE_ADDRS parsed from the file), prints per step the bus reaction (AltStatus reads, other CS reads, writes, DMACK, INTRQ rises, compared samples; a `WARN` when the Dreamcast reacted), the stop reason and the first fault (ball, mode, ARM seq, levels). Tests: `tools/pinfind/tests/test_psmodel.py` class `Run4` (synthetic logs).

## 5. Build

```text
DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-run4   (mcu/netgd; target/openmenu.map backed up and restored)
```

- **Current ELF (restore fix, section 7):** `tools\pinfind\out\run4.elf` (not committed), sha256 `93f37778798f30b95989aa6fb2e846b441390912d2303af15787a21c61ec6f83`, flash 111,096 B (text 33,652), .bss 4,732. The build below (run on 2026-11-28) is kept as `run4_dab01784.elf`.
- Previous ELF, sha256 `dab017840003b516e1cebe5e5bbd616ade5cea3d049e2199e582d345d8c4f500` (after the review hardening, de24aeb3: status check before the pre command reads, per-pulse follow, tighter whitelist; the first build fcd8c0f2 was ef8e8cca...), `run4.txt` beside it.
- Flash **110,544 B** of 128 KB (vector 184 + text 33,100 + rodata 4,820 + data 96 + flash1 72,344: AG16K stream 1,699, stage0.rbf 3,294, v55g 67,348 LZMA). 12.3 KB free in the 122,880-byte application region. RAM .data 96 + .bss 4,204 + .uninit 4,096.
- build.rs `v55g_stream`: `NETGD_V55G_RBF` or `out-ci/v55g-run1/v55g-ep2c5-rbf/v55g.rbf`; length, SHA-256, cksum, DE option byte, header bit count 695,988, ff tail 86,952 pinned; the firmware decodes the stream to its length and cksum before anything is driven. No rbf bytes in the repository.
- A ps-sweep12 build from the same tree links to the same section sizes as `sweep12.elf`.

## 6. Open risks

- No hardware run; the walk glue has host tests only through psload (`tests/run4.rs`) and psmodel's synthetic logs. g1gate is simulated, not hardware-verified.
- **DATA[7:0] opposite steps change what Holly reads**: driving one DATA ball 0 inside AltStatus reads makes the BIOS read 0xFF minus one bit; on the real D7 ball that clears BSY (status 0x7F). The BIOS may leave its poll (new CS reads / writes, a reset, a different screen). psmodel flags it (`WARN`), DC_RSTn stops the walk, missing reads end the step as expired (stop). Ask what the TV shows.
- DATA windows are one read strobe (~94..104 ns); the follow count needs a compared sample inside it (>= 1 tick settle). A slow edge on a loaded bus could read as non-follow (a safe false stop) or, at mid-rail, never fault (hence follow is a hard stop).
- The 4 mA setting's real peak current is unmodelled; the monitor sees only the FPGA pad, not the connector.
- The readback of an opposite pulse on IORDY needs an idle bus at the pulse; a pulse cut by a Holly cycle still counts.
- G1 / G2 (sourcing) are not tested by this build; enabling `ps-run4-source` is a separate decision.
- Single mismatching samples stop the walk (`STOP_ON_MISMATCH`); a metastable sample (single flop per pad) could cause a false stop.

## 7. Run B on hardware (2026-11-28) and the restore step

Log `H:\PicoSWD\census\run4_20261128.log` (not committed), ELF dab01784. Load, pre words, init, G0 and IORDY (all three steps) passed. DATA0: level (4 reads) and probe (2 reads, pulses 2 follow 2 mis 0) passed, then snapshot 3 (after the probe) read 0x18 = 0xFFFE: **DATA0 still low**, AB_LEVEL (16), walk stopped, R14 released. No fault, no mismatch, no DC_RSTn fall, AltStatus 57 reads, nothing else on the bus.

Decode of snapshot 3 `[57, 0, 0, 0, 0, 0, 0, 57168, 65534, 65276]`: AltStatus 57 = 55 + the probe's 2 (no read between the probe's end and the snapshot); compared samples 57,168 = 57,159 + 9 (~4.5 per read strobe, i.e. ~65 ns of drive per ~100 ns RDn low) and equal to the final word, so **no pad was driven after the probe**; 0x19 = 0xFEFC: INTRQ 0, DMARQ 0, IORDY 1, audio 1, ADDR 6, CSn0 / CSn1 / RDn / WRn / DMACKn all 1 (idle bus, not inside a strobe). The engine was idle (status 0x01e4, done). The read came 0.2..0.8 ms after the second drive (one 0.5 ms poll + ~14 bus reads of ~15 us).

Conclusion: **the DATA lines have no pull-up on the Dreamcast side** (none below a few M at tens of pF), and no FPGA pull or bus hold (v55g qsf): DATA keeps the last driven level (charge, or a Holly bus keeper; Run A's "solid 1 in v0 / v1 / v2" is the same fact). Not a hazard electrically (nothing fights the pad; Holly does not drive DATA outside its writes), but a retained 0 is read by the BIOS on later reads (DATA7 = BSY) and blocks g1gate's next ARM (refusal 5). The firmware rule "back at rest after the step" was wrong for DATA; the RTL is fine.

Fix (firmware only, no FPGA change): after the probe and after the full step, if the ball is not at its rest level, one **restore** step (`psload::run4::restore_of`: the same ball staged with the rest flag inverted, mode 2, W 0.25 us, N 1) drives the rest level for one read strobe (DATA) / one 0.25 us pulse (others), with the usual ARM checks, poll verdicts and judge. Then the snapshot and the rest check as before. Log: `PF r4 b ... rs=<flags> r=[10 words]` (bit j needed, bit j+4 passed; j 0 after the probe, 1 after the full step). psmodel checks each restore and lists the balls that kept the driven level. The walk adds at most 2 x 34 ms per ball.

Risks: the restore drives DATA high (the level step already did so cleanly, 4 / 4 followed); if something really held DATA low the monitor faults within ~50 ns as for any step. Between a step's end and the restore's drive there are ~0.2..0.8 ms in which a BIOS AltStatus read (period 16.7 ms, ~5 % chance) sees the retained bit, the same thing the step itself shows the BIOS for 2 / 16 reads. Waiting or re-sampling would not help (no pull: the level never comes back), and ignoring DATA in the rest check would only move the stop to the next ARM (g1gate refusal 5).
