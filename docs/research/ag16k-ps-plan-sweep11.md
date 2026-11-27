# AG16K PS: scan core tests over the MCU bus (ps-sweep11, 2026-11-27)

Previous run: `ag16k-ps-plan-sweep10.md`, results in `ag16k-ps-runs-20261124.md` §17 (the 33 MCU lines are on the v5.5 balls, pad for pad). This is Fable's "Run 3". Not run on hardware yet.

## 1. Goal

Load a real logic design (the EP2C5F256 scan core) and talk to it from the MCU:

- T0: is the MCU bus (A1..A8, NCS3, NRD, D0..D15) wired as v5.5 says? Every data bit and every address bit, stuck or swapped.
- T1: which raw input ball does each non-bus MCU line reach? (PA26 is expected on N8, PB18 on no ball.)
- T2: do the dedicated clock balls count? Which one carries the Dreamcast's 11.2896 MHz?
- T3: what does the G1 side look like with the Dreamcast idle at the BIOS menu?

## 2. The FPGA image

- `H:\OpenGDEmu-ep2c5\out-ci\scan-run1\scan-ep2c5-rbf\scan.rbf`, 68,796 B, sha256 `600fced4...c216c1`, POSIX cksum 2365140708 (ep2c5 branch 49e1192c, `fpga/scan-ep2c5/scan_core.v`, CI run 45855092435, gate PASS; register map in that worktree's `docs/research/ep2c5-scan.md`).
- Header bit count 550,368 (= 8 x length, no half-byte padding), ff tail from byte 68,749. CONF_DONE predicted at clock 550,351 (header bits - 17, as for stage0 and all ten sweep-10 variants), +-8.
- build.rs `scan_stream` pins length / sha256 / cksum / header option byte DE / bit count / ff tail; LZMA into OUT_DIR only (42,394 B). Override path: `NETGD_SCAN_RBF`. The firmware checks the generated constants against `psload::sweep11::SCAN` at compile time and decodes the whole stream (length + cksum) in the precheck before anything is driven. No rbf bytes in the repository.
- Core contract: outputs only on the 16 MCU_DATA balls, driven combinationally while NCS3 and NRD are both low. Every other ball is an input (weak pull-up on; the 8 clock balls pull-up off). No write path: clear / arm are reads of 0xF0..0xF4, latched on the rising edge of NRD while NCS3 is low.

## 3. The bus as the firmware drives it

- No SMC. The "address" of a read is the core's 8-bit `addr`, `addr[i]` = MCU A(i+1) (scan.v). GPIO per bit: A1 PB8 (R11), A2 PC0 (R5), A3 PC1 (T5), A4 PC2 (R4), A5 PC3 (T4), A6 PC4 (P4), A7 PC5 (P5), A8 PC6 (T3). NCS3 PC17 (R8), NRD PB19 (M12). The MCU's byte address plays no part.
- D0..D15 = PB9..PB16, PB25..PB31, PB6 (M11 L11 T14 R13 R12 N12 T7 T8 K1 K4 K5 J4 P3 L4 M4 T12). Never outputs; read from PIOB PDSR.
- Every bus and test line is open drain with the latch at 0 and the MCU pull-up on: 0 = `OER` (pulled low), 1 = `ODR` (released, high by the pull-ups). Never driven high (the one exception is PA21 in T2a/T2c, below).
- One read (interrupts masked, ~16 us): set the address, 4 us; NCS3 low, 1 us; NRD low, 3 us; sample PDSR, 0.5 us, sample again (the two must agree: `unst`); NRD high (the latch edge), 4 us; NCS3 high, 2 us.
- Decode priority (scan_core.v): the address one-hot words (0x01, 0x02, 0x04, ..., 0x80 -> 0xB001, 0xB102, ..., 0xB780) are the last assignment in the Verilog and override everything at those addresses; then the case on `addr[7:4]`; unmapped = `0xA500 | addr`. `psload::sweep11::model` and `psmodel.model11` follow this order (the host tests check both against the same values).
- Toggle counters: word n at 0xA0 + n holds counter 2n (low byte) and 2n+1 (high byte) in DC index order, counter 32 in the low byte of 0xB0 (`togp = {8'h00, togv}`, read from the Verilog only).

## 4. Sequence (one power-on)

1. Precheck (all streams, scan core included), PFGO consumed to PFRN, 10 s with every line an input, `tb::ensure` (DWT CYCCNT on again after probe-rs's DEMCR clear; SysTick fallback).
2. The sweep-9 gate: #0 AG16K control 582 and #1 stage0 prefix 12707, both exact, or nothing else runs.
3. The scan core (`psload::sweep10::load_measure`, the sweep-10 variant load generalised): sweep 8's start, the stream to the DCLK sample that sees CONF_DONE (SysTick hold cap armed there: 8 s), the rest of the file (not stopping at CONF_DONE), 512 DATA = 1 clocks, DCLK / DATA0 back to inputs, the tests, nCONFIG low, post samples. Then the log lines.
4. End: nCONFIG low, every line back to its boot state (`PF s9 end ... restored=`, `PF s11 end restored=`).

## 5. Tests and expectations

All inside the hold; results in RAM, logged after nCONFIG is low.

| test | what | expectation (psmodel --sweep 11) |
|---|---|---|
| T0 | 63 reads: 0x00 C0DE, 0x03 3F21, 0x05 5CA1, 0x07 WIN_LOG2 (22), walking 1 (0x30..0x3F), walking 0 (0x50..0x5F), the 8 one-hot words, 18 echo addresses (every address bit 0 and 1), 0x00 again | every word as modelled; per data bit stuck 0 / stuck 1 / n wrong; a data-bit swap or an address line stuck / swapped that explains every read is named. Both samples stable. |
| T1 | raw words 0x60..0x68 (142 inputs); then each test line low on its own (20 us), raw again, released (100 us), raw again | the bus balls show the address / NCS3 / NRD levels of each raw read; each line moves exactly its ball's raw bit (bits that did not come back are noise): PB7 N11, PB23 K2, PC15 T9, PA22 T11, PA30 R9, PA21 H16, PA28 R14, **PA26 N8**, **PB18 no ball** |
| T2a | (ID read as modelled only) clear, arm window, 4096 push-pull PA21 pulses (1 us / 1 us) | H16 free-running count = 4096; windowed count 4091 (2 arm sync + 1 start + 2 window sync, accepted 4088..4096); status: window running, not done |
| T2b | clear; 3 x the free-running counts of all 8 clock balls over 100 ms (DWT) | 11.2896 MHz (+-1 %) on J2 or J1; H16 0 (PA21 idle) |
| T2c | (ID only) PCK0 = MCK/2 = 48 MHz on PA21; one full window (2^22 H16 cycles, 87.4 ms); frozen windowed counts | window done; H16 = 2^22 exactly; PCK0 by the DWT 48 MHz +-1 %; 11.2896 MHz on J2 or J1 (Hz = wc x 48e6 / 2^22) |
| T3 | (ID only, PCK0 on) clear, G1 on, 3 s, G1 off; status, oticks, wcnt, seen0 / seen1, 33 toggle counters, 8 captures, raw | oticks = 144e6 +-2 %; G1 off at the reads; the drive's outputs INTRQ DMARQ IORDY SCK SDAT LRCK EMPH do not toggle (and show one level only); cap_n = min(wcnt, 8). Everything else is logged only. |

`--strict` makes any FAIL exit 1. Missing tests are SKIP, not FAIL (T2a/T2c/T3 need the ID).

Firmware abort codes (`ab=`): 1 trip, 2 nSTATUS / CONF_DONE not high, 3 every T0 word 0xFFFF (no core answering: nothing further runs), 5 a drive line was not a plain PIO input at boot (nothing is driven). A partial T0 failure does not stop T1 / T2b (open-drain only), but the push-pull parts (T2a, PCK0 for T2c / T3) need the ID words (0x00 first and last, 0x05) to read as modelled.

## 6. Log

```text
PF s11 cfg len= ck= pred= tol= lz= hold_ms= tests_ms= budget_ms= t0n= ntest=
PF s11 bus addr=[8] ncs= nrd= data=[16] test=[9] drive=[3] touch=[3] cyc=[6] t1=[2]
PF s11 load r= clk= pred= dok= bytes= pad= stop= rest= rc= extra= xc= hold_us= tripped= htrip= ms= meas= line= post=[4]
PF s11 t0 n= nbad= dbits=0x.... unst= id= a=[63] w=[63]
PF s11 t1 base=[9] unst=
PF s11 t1 l=<0..8> pin= d=[9] b=[9]          (d = base ^ low, b = base ^ back)
PF s11 t2a n= fc= wc= st=0x.... want_fc= want_wc=
PF s11 t2b r=<0..2> d=[8] cyc=[8] hz=[8]
PF s11 t2c done= wc=[8] hz=[8] cyc= ref_hz= st=0x.... fc=
PF s11 t3 st=0x.... ot= cyc= wcnt= tog=[33]
PF s11 t3 s0=[9] s1=[9]
PF s11 t3 cap=[16] raw=[9]
PF s11 sum ab= done= id= t0bad= t1match=n/9 t2a_fc= j2_hz= t3_ot= quiet_bad=
PF s11 tests ab= done=<bits T0 T1 T2 T3> id= tb= us= restored=
PF s9 end Done ms= tripped= ncfg_low= cdtrip= full=<1 if the tests ran> restored=
PF s11 end restored=
```

RTT: about 2.5 KB in all; the 4 KB buffer (build.rs refuses less) holds it even if the host reads late.

## 7. Safety

- PFGO arm (GPBR3) as before: without it, every line stays an input and the firmware halts.
- During configuration only PA23 / PA24 are driven, PA25 only low (sweep 8/9/10 code, unchanged).
- After configuration only `DRIVE_MASK` moves: the 10 bus lines and the 9 test lines, open-drain low only. Compile-time checks: no data line, no PS line, none of PA0..PA8 / PA11 / PA12 / PA20. PB18 (the LED on v5.5) is pulled low on purpose in T1 (sweep 9 kept it off its list); a low there only lights the LED.
- D0..D15 are never outputs: the core drives them only while the MCU holds NCS3 and NRD low, and they are always MCU inputs.
- PA21 push-pull (T2a) and PCK0 (T2c, T3) only after the ID words read as modelled, i.e. with the scan core proven loaded: H16 is a dedicated clock input (input-only) in that design, and sweep 10 put PA21 on H16. On v5.5 this is the CLK_48_MHz net, which NetGD drives with PCK0 anyway.
- Every bus cycle and pulse chunk runs with interrupts masked and starts only if nothing has tripped. `fpga_off` (deadline hook, hold cap, panic, HardFault, halt) releases every drive line first (output off, back to PIO, PCK0 off, ABSR / latch / multi-drive / pull-up as at boot), then the PS lines. Any unexpected state (trip, nSTATUS or CONF_DONE low) ends the tests, releases everything and sinks nCONFIG.
- Hold (CONF_DONE to nCONFIG low): ~3.6 s planned, SysTick cap 8 s. Whole run: deadline 30 s after the 10 s wait; the gate starts the load only with `BUDGET_FULL_MS` (6,914 ms at 4 us/bit) + 2 s left (`BUDGET_MS` 7,220 ms for everything after the wait). Expected: ~1.7 s load + ~3.6 s tests.

## 8. Build and procedure

```text
DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-sweep11   (mcu/netgd; target/openmenu.map backed up and restored)
```

- ELF: `tools\pinfind\out\sweep11.elf` (not committed), sha256 `7060d88b94571b7e1099a51b4c06ed212855fcbc512ae260d0d9a71942050c9b`, 957,700 B file.
- Flash 98,656 B of 128 KB (vector 184 + text 34,824 + rodata 5,068 + data 96 + flash1 58,484). RAM .data 96 + .bss 1,204 + .uninit 4,096 (RTT).

Hardware steps: as sweep 10 (§12 of its plan), with this ELF; the Dreamcast powered and idle at the BIOS menu for T3; then

```powershell
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --sweep 11 --strict --log sweep11-run.log
```

## 9. Uncertain

- Bus timing is generous but unmeasured; rise times come from pull-ups only (the MCU's ~100 k and the core's weak ones). `unst` counts reads whose two samples differed.
- T2a's slow GPIO edges into H16 (a clock input without hysteresis) could double-count; the push-pull drive is there to keep the edges fast.
- Which DC_* lines are true drive outputs (the quiet expectation) is the GD-ROM interface as we understand it; CDCLK is logged only.
- No hardware run; the firmware glue (`full11`, `s11`) has no host test beyond psload's table tests and psmodel's synthetic logs.
