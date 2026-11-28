# G1 side: INTRQ discrimination, input-only verification, gated-output walk (Run 4 plan, 2026-11-27)

Previous run: ps-sweep11 (`ag16k-ps-plan-sweep11.md`, results in `ag16k-ps-runs-20261124.md` §18). Plan only: nothing here is built or run yet.

Proven so far: PS load and user mode; the MCU<->FPGA bus (D0..D15, A1..A8, NCS3, NRD) and the nine test lines (T1); PA21 -> H15 + H16 (48 MHz PCK0); 11.2896 MHz on J1 and J2. **Nothing on the G1 (Dreamcast) side is proven.** The G1 ball names below are the v5.5 T144 assignment carried pad-for-pad to F256 (`ep2c5_padmap.csv`), a hypothesis for the 6.0 board.

Note on J1/J2: `docs/PCB.md` (v5.5 board) lists T144 pins 21 and 22 (pads 23/24 = J2/J1) as the 11.2896 MHz crystal. The clock on J1+J2 is therefore most likely the board's own audio crystal, not a Dreamcast clock. Identical counts on both (1138651 per 100 ms) fit one oscillator net on two balls.

## 1. What the sweep-11 T3 data already says

Decoding `seen0` / `seen1` / `raw` of `sweep11_20261127.log` (lines 33..35) with `ep2c5_scan.csv`, the only balls that took both levels in the 3 s window were:

| ball | v5.5 name | rest level (raw) | note |
|---|---|---|---|
| J2, J1 | crystal | clock | expected |
| R8, M12, R11 | MCU NCS3, NRD, A1 | - | the MCU's own 0xF2 / 0xF3 reads inside the window (expected) |
| D10 | DC_RDn | 1 | toggles |
| F6 | DC_CSn[1] | 1 | toggles |
| B4 | DC_INTRQ | **0** | toggles |

Static: B5 ADDR0 = 0, A4 ADDR1 = 1, E6 ADDR2 = 1, D11 DMARQ = **0**, everything else 1 (all with the FPGA weak pull-up on), WRn no falls, `wcnt` = 0.

Readings:

1. **The traffic is ATA alternate-status polling.** CS1 low with A2..A0 = 110 is the control-block register 6, i.e. Holly's GD Alternate Status / Device Control (0x005F7018). Only reads, no writes. This is what the BIOS does with no drive present: the bus floats high (DATA all 1 = 0xFF, BSY set), so it keeps polling AltStatus (reading AltStatus never clears INTRQ, which is why the BIOS uses it). The levels match that model on five balls at once (CSn1, RDn, ADDR0..2), which is already good evidence that those five balls are the right nets. It does not prove CSn0, WRn, DMACKn, RSTn or DATA: they rest high, and an unconnected ball with the weak pull-up also reads 1.
2. **B4 rests at 0 although its weak pull-up is on.** Something on the board pulls B4 low harder than the FPGA pull-up (Cyclone II weak pull-up ~10..50 k, value to be checked in the datasheet). D11 (DMARQ) is the same. ATA hosts put pull-downs on INTRQ and DMARQ (DMARQ 5.6 k; INTRQ ~10 k in ATA/ATAPI-4+), so "B4 and D11 rest low against a pull-up" is exactly the load signature of INTRQ and DMARQ seen from the drive side. This argues for B4 being the real INTRQ net.
3. **No package-level coupling.** None of B4's eight F256 neighbours (A3 SCK, A4 ADDR1, A5 CSn0, B3 SDAT, B5 ADDR0, C3, C4, C5) moved. The aggressors are far away on the die (B4 = pad 164, RDn D10 = pad 145, CSn1 F6 = pad 169) and on T144 (pin 137 vs 126 / 144). Any coupling must be on the board / connector / GD cable.
4. **Marginal level.** A weak pull-up against a ~10 k pull-down sits at roughly 0.6..1.2 V, i.e. inside or near the LVTTL input threshold band (VIL 0.8 V, VIH 1.7 V). Small coupled spikes from RDn / CSn1 strobes would then cross the threshold and be counted by the 48 MHz sampler. DMARQ's stronger 5.6 k pull-down would leave more margin, consistent with D11 being quiet.

Hypotheses, ranked:

- **H1 (likely): real INTRQ net, artefact toggles.** Marginal level from pull-up vs pull-down, plus board/cable coupling of the RDn / CSn1 edges.
- **H2: wrong ball.** B4 carries some other G1 net. It would have to rest low and pulse high, and no DC-driven ATA strobe does that (RDn, WRn, CSx, DMACKn all rest high). Unlikely, but it must be excluded before B4 is ever driven.
- **H3: a real signal.** With no drive there is no source: INTRQ is a Holly input. Only a board-level oddity (a buffer, a shared line) would explain it. Unlikely.

## 2. Phase A: the scan2 core (input only), discriminating test

The scan2 core is `scan_core.v` unchanged (T0..T3 must still pass bit for bit) plus a `g1x` block decoded only at currently unmapped addresses (0x41..0x4F, 0x81..0x8F; 0x40 and 0x80 stay one-hot). No new outputs: the gate keeps "outputs only on the 16 MCU_DATA balls". All logic runs on H16 (PCK0 48 MHz), using both edges where noted.

### 2.1 Measurements (one 5 s window per variant, Dreamcast idle at the BIOS menu)

| # | block | what | discriminates |
|---|---|---|---|
| a | wide edge counters | 24-bit rise and fall counters (sampled, 2-flop sync) for B4, RDn, CSn1, CSn0, WRn, DMACKn, RSTn, and control ball C4 (unassigned neighbour of B4) | gives the real rates, so no 255 saturation; ratio B4 / RDn |
| b | async counters | 16-bit counters clocked directly by B4 (rising) and by RDn (falling), via global routing | async >> sampled for B4 means sub-20 ns glitches (H1); equal counts mean clean edges |
| c | duty | 32-bit ticks with B4 = 1, ticks with RDn = 0 | H1: B4 high time ~ 1-2 ticks per edge; H2: B4 high time = some strobe's low time |
| d | width histograms | B4 high-pulse width and RDn low-pulse width, 8 bins in ticks: 1, 2, 3-4, 5-8, 9-16, 17-64, 65-1024, >1024 (16-bit each) | H1: B4 in bins 1-2; H2: same shape as RDn (or CSn1); H3: long pulses |
| e | coincidence | for each B4 rising edge, ticks since the last RDn fall, RDn rise, CSn1 fall, CSn1 rise: 4 x 8 bins (0, 1, 2, 3, 4-7, 8-15, 16-63, >=64). Plus "RDn falls followed by a B4 rise within 4 ticks" | H1: concentrated in 0-3 ticks after an aggressor edge; H3: spread out |
| f | level contingency | ticks in each of {B4, RDn} = 00, 01, 10, 11 | H2 (B4 = inverted RDn) shows only 10 / 01 |
| g | protocol histogram | at each RDn fall (+2 ticks) a 16-bit count in bin {CSn0, CSn1, A2, A1, A0} (32 bins); the same for WRn falls (32 bins); AND / OR of DATA[15:0] sampled during reads | expect every RD in bin CSn0=1 CSn1=0 A=6 and no WR: confirms the AltStatus poll; any other bin is new information |
| h | timing | min / max RDn low width, min / max RDn fall-to-fall period (ticks, both H16 edges) | Holly's PIO timing, needed for the v5.5 core and for the Phase B drive windows |

Cost: ~33 x 16..32-bit counters plus 4 x 8 histogram bins, well inside an EP2C5 (the scan core is small). The async counters (b) are the only new clock domains; read them only with the window closed.

### 2.2 Pull-up variants (the cheap discriminator)

Three images that differ only in I/O settings, loaded one after the other in one power-on, as the sweep-10 variants were (each: load, 5 s window, nCONFIG low):

- **v0**: as scan (weak pull-up on all I/O).
- **v1**: weak pull-up **off** on the 33 DC_* balls and on C4/C5 (B4's unassigned neighbours). Everything else unchanged.
- **v2**: bus hold on for the 33 DC_* balls, pull-up off.

v1 also gives a load signature for every G1 ball: a ball still at a solid level with no FPGA pull is driven or pulled by the board; a floating ball shows seen0 and seen1, or drifts. Expected under the v5.5 map: INTRQ 0, DMARQ 0 (host pull-downs), IORDY 1 (host pull-up), RDn / WRn / CSx / DMACKn / RSTn / ADDR solid (Holly push-pull outputs), DATA either solid (host pull-ups or keepers) or floating (then not decided). A floating input for 5 s is harmless (input buffer crowbar current only, one bank, briefly).

### 2.3 Decision table

| outcome | verdict | next |
|---|---|---|
| v0: B4 pulses are 1-2 ticks, coincide (0-3 ticks) with RDn / CSn1 edges, async >= sampled; v1: B4 solid 0, edges ~0 | **H1**: B4 = INTRQ net (pulled down); the toggles are a threshold artefact of the weak pull-up. Fix: v55g runs with B4 pull-up off. | Phase B allowed for B4 |
| B4 widths match RDn (or CSn1), counts 1:1, survive v1 | **H2**: B4 is not INTRQ | no G1 outputs at all until the G1 map is re-derived (scope or continuity test by the user) |
| long or uncorrelated pulses that survive v1 | **H3**: a real or foreign signal | stop and ask for a scope look at B4 |
| any other G1 ball floats in v1 where a driven net is expected (CSn0, WRn, DMACKn, RSTn, ADDR) | that ball is not proven | it stays input-only, and any output whose correctness depends on it (DATA qualification on CS0) waits |

psmodel `--sweep 12` prints the verdict per ball; `--strict` fails on H2/H3 or on any protocol bin other than the AltStatus one being nonzero without being logged.

### 2.4 Phase A2 (optional): see the BIOS's writes

At the menu the BIOS only reads, so WRn, CSn0 and DATA can't be proven as inputs. They move when the BIOS probes the drive after power-on (RSTn pulse, Device Control / command writes). An input-only image is harmless if it runs on every power-on, so a dedicated A2 build may skip the PFGO arm and the 10 s wait: it loads scan2 as early as possible (~2 s after power-on) and captures the first WR cycles. To do that, the capture block is extended to WR falls with CS0 *or* CS1, 32 entries {CSn0, CSn1, A2..A0, DATA}, plus RSTn edge timestamps. The user re-flashes census afterwards. Value: written command / control bytes (e.g. SRST / nIEN in Device Control, the BIOS's ATA / GD commands) give a DATA bit map without driving anything. Risk: the BIOS may probe before the core is up; then A2 shows only RSTn and polling, and the DATA map comes from Phase C instead.

## 3. Phase B: Run 4 proper, v5.5 core on F256 with gated G1 outputs ("v55g")

### 3.1 Image

- `fpga/Quartus/OpenGDEMU.qsf` retargeted to EP2C5F256C8; the 66 pin assignments generated from `ep2c5_padmap.csv` (no hand edits). The Amaranth core is unchanged. The PLLs keep their clock pads (H16 = CLK_48_MHz, J2 = CLK_11_2896_MHz; same pads as T144, so the same PLL inputs).
- A new wrapper `g1gate.v` sits between the core and every G1 output / bidir pad:
  - **Default off.** Every G1 output enable is `oe_core & grp_en[g] & ~fault[ball] & master & DC_RSTn`. `grp_en` resets to 0 at configuration.
  - **Master enable = R14 (PA28) low.** Pull-up on; the MCU pulls it low (open drain, already a T1 line). MCU crash, `release_all`, nCONFIG or a probe reset releases it, and the outputs go off within the 2-flop sync (<= 42 ns).
  - **Wrapper mode = N8 (PA26) low.** While N8 is low, MCU reads go to the wrapper's own read-only map (ID word, status, faults, counters, commands as reads, as in the scan core). The v5.5 core never sees CS in that mode, so there are no address collisions with the core map. The core is held in reset by PA30 (MCU_RSTn, R9) low for all of Phase B.
  - **Watchdog.** Each arm expires by itself (walk steps: 2^21 ticks = 43.7 ms; group soak: 3 s). No ordinary read extends it; only a new arm command read starts a new period.
  - **Collision monitor.** For every driven ball, the pad's own input buffer (sampled on both H16 edges) is compared with the value driven. A mismatch on 2 consecutive samples after a 1-tick settle latches `fault[ball]` and removes that ball's enable combinationally (<= ~60 ns from the mismatch start). Faults are sticky until reconfiguration. Each fault also records the walk step and the G1 input levels at the time.
  - **Pulse engine** (so the timing does not depend on MCU bit-banging): level-match hold, or N opposite pulses of W ticks every P ticks, for one ball or one group. For DATA balls the engine drives only inside a qualified DC read strobe (CSn1 = 0, A = 6, RDn = 0, synchronised), i.e. only when the Dreamcast itself expects the drive to drive.
  - **I/O settings.** All DC outputs: 3.3-V LVTTL, lowest programmable current strength (Cyclone II LVTTL steps 4..24 mA; use 4 mA / MINIMUM CURRENT); B4 weak pull-up off if Phase A gave H1; everything not in the v5.5 list RESERVED_INPUT.

### 3.2 Current-limit reasoning

- Worst case: a ball we drive is really a Holly push-pull output at the opposite level. Model the 4 mA-setting driver as ~100 ohm and Holly as ~25..50 ohm: peak ~3.3 V / 125..150 ohm = 22..26 mA. Check against the Cyclone II absolute-maximum per-pin output current (datasheet, to confirm offline; believed -25..+40 mA) and against the IBIS model before building.
- The collision monitor bounds each event to <= ~60 ns plus the sync. Even with the monitor broken, the pulse engine limits an opposite-level pulse to 1 us at <= 0.1 % duty: average << 1 mA, no heating.
- One ball at a time in the walk, so bank current is one driver.
- The level-match step (driving the level the ball already rests at) draws no current against a passive pull or against a driver at the same level. It does test the gating path: no glitches when the enable rises and falls.

### 3.3 Groups and walk order

Order: best evidence and mildest consequence of a wrong net first. A group runs only after every earlier group passed, and only after the Phase A verdict allowed it.

| g | balls | rest (observed) | opposite-level step | condition to run |
|---|---|---|---|---|
| G0 | none | - | - | always: baseline, monitor idle, readback = inputs |
| G1 | INTRQ B4 | 0 | 16 high pulses of 1 us, 1 ms apart | Phase A verdict H1 |
| G2 | DMARQ D11 | 0 | 16 high pulses of 1 us (G1 DMA is not set up, so Holly ignores them) | v1 shows a pull-down |
| G3 | IORDY A6 | 1 | 16 low pulses of 0.5 us, only while CSn0 = CSn1 = 1 and RDn = 1, so no Holly cycle is stretched | v1 shows a pull-up |
| G4 | DATA[7:0] | 1 | inside qualified AltStatus reads only: per ball, drive 0 for 64 reads | G1..G3 pass, Phase A protocol histogram = AltStatus only |
| G5 | DATA[15:8] | 1 | as G4 | G4 pass |
| G6 | CDCLK E1, SCK A3, SDAT B3, LRCK F3, EMPH D8 | 1 | 16 low pulses of 1 us | G5 pass; not needed for boot, may be deferred |

Per ball: 100 ms passive (levels, edges), 10 ms level-match, the opposite-level step, 100 ms passive again. About 0.25 s per ball, ~6 s for all 24 balls, one power-on.

What to observe (per ball, in RAM, logged after nCONFIG is low): fault bit and step, readback-follows count (pad sampled = driven value), the scan2 protocol histogram and edge counters before / during / after (does the Dreamcast react?), the TV (ask the user: menu unchanged, frozen or black).

- **Pass (ball):** no fault in either step, readback follows every pulse, and the other G1 inputs unchanged except for an explained BIOS reaction.
- **Fail (ball):** any fault, or readback does not follow (the ball is held by something stronger than 4 mA: a wrong net). The ball is marked contended and never driven again; the walk stops.

Abort (the firmware stops the walk, releases R14, sinks nCONFIG, logs):

- any `fault` bit, any trip, nSTATUS / CONF_DONE low, any bus read unstable (`unst`), or ID / status words wrong;
- DC_RSTn falling (Dreamcast reset; v5.5 gating already tri-states);
- the watchdog deadline of the whole run.

The user powers off on smell, heat, or a frozen / black TV.

### 3.4 Phase C: the Dreamcast reacts (after the walk passes)

Still in wrapper mode, core in reset. The engine answers AltStatus reads with fixed status bytes on DATA[7:0]:

1. **0x80** (BSY only). The Dreamcast sees BSY as before, so no reaction is expected. Bits 0..6 are now driven 0 against the bus pull-ups: a readback / collision check with the real read timing.
2. **Walking zero, one DATA ball per pass** (others released, so the bus reads 0xFF minus one bit). Only the ball that is really D7 clears BSY. The BIOS then leaves its BSY poll: new bins appear in the protocol histogram (CS0 reads, register 7 / 1), or WR cycles. This identifies D7 with no assumption about the others.
3. **0x50** (DRDY | DSC) on all eight. The BIOS should start its drive init: WR cycles to CS0 / CS1, captured with data (the A2 capture block). The known command and control bytes give the full DATA[7:0] map; a 16-bit PIO data transfer later gives DATA[15:8].

After Phase C: release PA30 and let the v5.5 core run (all groups enabled, monitor still on). That needs the NetGD main firmware on 6.0, a separate step outside this plan.

### 3.5 MCU firmware changes

- `psload::sweep12` (pure): the scan2 variant table (v0..v2, len / sha256 / cksum / hdr_bits / done_clk = hdr_bits - 17), g1x register map, model words, decision thresholds; host tests. `psload::run4` (pure): v55g stream constants, wrapper map, walk table (ball, group, rest level, step, W / P / N), abort codes.
- `pinfind_s12.rs`: s11 plus the variant loop (sweep-10 style), the g1x reads, 5 s windows, a longer budget / deadline. DRIVE_MASK unchanged (bus + test lines, open drain only).
- `pinfind_run4.rs`: loads v55g; PA30 low (core reset), PA26 low (wrapper mode), checks the ID and status words before PCK0 (the rule of sweep 11) and before PA28 (master); runs the walk from the table with each step a wrapper command read; polls `fault` after every step; `release_all` releases PA28 first. No new MCU output pins: PA28 / PA26 / PA30 are already T1 lines.
- psmodel `--sweep 12` and `--run4` with synthetic-log tests, as before.
- Flash: sweep 10 fitted 10 near-identical variants; check that scan2 v0..v2 do the same (build.rs reports the LZMA size). v55g is larger than the scan core (a PLL design with the Amaranth core): measure its compressed size in CI first. If it does not fit beside the firmware, Run 4 needs a cut-down firmware or a load from SD (not proven on 6.0). This is the main schedule risk.

## 4. Order of work

Offline first (no hardware; each item has a CI gate):

1. **scan2 RTL + testbench** (ep2c5 branch, `fpga/scan-ep2c5/tb`): extend `tb_scan.v` with a Holly model (AltStatus poll: CS1, A = 6, RD pulses with measured-like timing), a crosstalk model (1-tick B4 pulses 0..2 ticks after RDn edges), an "H2" model (B4 = ~RDn) and an "H3" model (random long pulses). Assert every histogram, counter and verdict. Also regression: the 63 T0 words and the sweep-11 register map unchanged.
2. **CI** `fpga-scan-ep2c5`: build v0..v2; `ep2c5gate.py --scan` extended per variant: outputs only on MCU_DATA, and the I/O-setting differences limited to the listed balls (pull-up / bus hold diff = exactly the v1 / v2 sets). Pin each rbf's sha256.
3. **psload sweep12 + psmodel --sweep 12** with synthetic logs for H1 / H2 / H3 (host tests, CI `build.yaml`).
4. **s12 firmware** build, map / flash check, `--strict` dry run of psmodel on a synthetic log.
5. **v55g** (in parallel with 1..4): qsf generated from the padmap, `g1gate.v`, Verilator testbench around wrapper + core: off at configuration; off with R14 high; off with RSTn low; watchdog expiry; a fault latched within <= 3 ticks when the testbench forces the pad against the driver; DATA only inside qualified reads; the pulse engine's W / P / N; wrapper mode hides CS from the core. CI gate `ep2c5gate.py --v55g`: device F256; outputs / bidirs exactly the v5.5 G1 + MCU set at the padmap balls; minimum current strength on every DC output; R14 / N8 inputs with pull-up; B4 pull-up as decided; timing met at 48 MHz; PLL inputs on the dedicated clock balls. Optional: a gate-level simulation of the fitted netlist (`.vo` + cycloneii atoms) to prove that the enables survive synthesis.
6. **v55g size**: compressed size vs flash, decided before writing `pinfind_run4.rs`.

Hardware (each one run, one power-on, user present, census restored afterwards):

7. **Run A (s12, scan2 v0..v2)** -> verdict for B4 and the v1 load signature of every G1 ball.
   - **DONE 2026-11-28: result H1** (91 pass, 0 fail; see `ag16k-ps-runs-20261124.md` §19).
8. **Run A2 (optional)** -> DATA / WRn / CSn0 map from the BIOS's own writes.
9. **Run B (v55g walk)** only if Run A gave H1 and nothing in v1 contradicts the map.
10. **Run C (status answers)**, then the NetGD main firmware with v55g.

## 5. Open risks

- B4 pull-up / threshold model (H1) is an inference from rest levels; Run A decides it. If H2 / H3, the G1 map from v5.5 is in doubt as a whole.
- Static-high G1 inputs (CSn0, WRn, DMACKn, RSTn, DATA) are unproven until v1 / A2 / Phase C; v1 may leave DATA undecided if the Dreamcast has no pull on them.
- Cyclone II current-strength and absolute-maximum numbers are from memory; check the datasheet / IBIS model before Run B.
- The BIOS's reaction to INTRQ pulses or to a fake status (Phase C) is not known; it may change the menu state or log an error. The user may need to power-cycle.
- The v55g image size versus MCU flash.
- The 6.0 board may have parts on the G1 side (series resistors, buffers) that v5.5 lacks; the readback / collision monitor sees only the FPGA pad, not the connector.
- Async counters clocked by B4 / RDn add clock domains: Quartus timing warnings, and metastable reads if read with the window open.


- 2026-11-28: Run B (sinking groups, 22 balls) DONE — 177 pass / 0 fail, run4 93f37778 (see ag16k-ps-runs-20261124.md §21). INTRQ/DMARQ (source) not yet walked.
- 2026-11-28: Run C (Phase C, 3.4) firmware built: ps-run5 (`ag16k-ps-plan-run5-fw.md`), run5.elf eb4724a4, not yet run.

## 6. Run C status (2026-11-28) and the next step

Run C (ps-run5, 5 hardware runs 5a..5e, `ag16k-ps-runs-20261124.md` §22) is **done for its purpose**:
- DATA7 = BSY and DATA3 = DRQ.
- CS0 (A5), WRn (B6) and the A = 7 decode are seen in a captured write.
- 14 of 16 DATA balls are driven by Holly in 16-bit writes.
- The BIOS's ATAPI PACKET sequence: 0xA0 to COMMAND, wait for DRQ, 6 data words, wait for INTRQ.
- No fault, no mismatch, TV unchanged in all runs.

Still open: the INTRQ / DMARQ source side, DMACKn, RSTn, Holly reading a CS0 register, A1 / A2 at 0, DATA1 / DATA2 driven by Holly, and the packet's content.

Options for Run D:

1. **INTRQ / DMARQ source walk** (`ps-run4-source`, firmware already built and host-tested, no FPGA change). Run A showed B4 and D11 rest low against a pull-down, not against a driver (v1 / v2: solid 0, no edges). Driving high into a ~10 k pull-down is ~0.3 mA, far from the -25 mA source limit. It is the only G1 output not yet proven, and the BIOS waits for INTRQ after the packet, so every responder needs it.
2. **A minimal ATAPI responder in g1gate** that answers the packet with CHECK CONDITION / "no disc" and INTRQ. It gives a defined BIOS state, but needs new FPGA logic (v55g is at 97 % LEs), duplicates what the v5.5 core already does in hardware, and would be thrown away.
3. **The v5.5 core behind g1gate** (`core_run`, group enables, monitor still on; already in the image). This is the real path. It needs MCU firmware that serves the core's register interface on 6.0 (the NetGD main firmware, at least a "no disc" answer). The group enables also expire after ~2.8 s, so the firmware must re-enable them periodically (wrapper mode), or a later image drops the expiry.

**Recommendation: option 1 as Run D, then option 3 as Run E. Skip option 2.**
- Run D is one short power-on with existing, reviewed code, and it closes the last electrical unknown (sourcing) with a known-passive load.
- Run E then enables the core group by group:
  - first IORDY / DATA / INTRQ with the MCU answering the PACKET with an error (no disc), so the menu should show a defined "no disc" state;
  - DMARQ / DMA only after that;
  - the collision monitor and R14 stay the safety net.
- A g1gate responder would cost FPGA room and review time for a throwaway result, and the v5.5 core already implements the bus protocol that Run C has now confirmed from the Dreamcast side.
- Before Run E, check the core's G1 port timing against Run A's measured strobes (RDn low ~100 ns).
