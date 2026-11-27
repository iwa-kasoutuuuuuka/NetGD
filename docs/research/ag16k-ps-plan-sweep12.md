# AG16K PS: Run A, the scan2 variants (ps-sweep12, 2026-11-28)

Previous run: ps-sweep11 (`ag16k-ps-plan-sweep11.md`, results in `ag16k-ps-runs-20261124.md` §18: bus, T0, T1, T2 all as modelled; B4 / DC_INTRQ toggles). This build is Run A of `ag16k-ps-plan-run4.md` (section 2). Register map: `H:\OpenGDEmu-ep2c5\docs\research\ep2c5-scan2.md` (authoritative; it differs from the plan: g1x at 0x41..0x43 / 0x45..0x4E, pointer readout, 0x81..0x8F unused, g1x clear 0x48 separate from scan's 0xF0). Not run on hardware yet.

## 1. Goal

Decide what B4 (v5.5 DC_INTRQ) is, input only on the Dreamcast side, and get the v1 load signature of every G1 ball:

- per variant, the g1x measurements of plan 2.1 (a)..(h) over one 5.59 s window with the Dreamcast idle at the BIOS menu;
- three pull variants in one power-on (plan 2.2): v0 weak pull-up on (as scan), v1 pull-up off on the 33 DC_* balls and C4 / C5, v2 bus hold on the 33 DC_* balls;
- the decision table of plan 2.3 (psmodel prints the verdict).

## 2. The FPGA images and how three fit in flash

| variant | file (`H:\OpenGDEmu-ep2c5\out-ci\scan2-run1\`) | bytes | sha256 | cksum | header bits | CONF_DONE pred |
|---|---|---|---|---|---|---|
| v0 | `scan2-ep2c5-v0-rbf\scan2_v0.rbf` | 84,146 | `d36c10dd...08c4d` | 2164389627 | 673,168 | 673,151 |
| v1 | `scan2-ep2c5-v1-rbf\scan2_v1.rbf` | 84,135 | `d85c9e38...e450` | 1949716470 | 673,076 (8 x len - 4) | 673,059 |
| v2 | `scan2-ep2c5-v2-rbf\scan2_v2.rbf` | 84,178 | `96b534e5...bae4` | 424708 | 673,424 | 673,407 |

ep2c5 branch baca4a29, CI run 46019207933, `ep2c5gate.py --scan2` PASS for each. Prediction: header bits - 17 (as for every stage-0-shaped file), +-8.

Flash: each file is ~63.4 KB after LZMA (the scan rbf of sweep 11 was 42 KB); three would be 190 KB against 128 KB. The files are Quartus-compressed (zero-nibble groups: a 4-bit mask, then one literal nibble per mask bit set, 4 output nibbles a group, nibbles low half first) and the variants differ only in I/O settings. Decompressed, v1 / v2 differ from v0 in 224 / 322 output nibbles, all inside the first 1,543 groups (the I/O configuration at the start of the stream). From the first group after the last difference on, the compressed streams are the same nibbles, shifted by a fixed nibble count (v1: -23, odd, so no byte-level match, which is why LZMA over the concatenation found nothing; v2: +64). So:

- v0 is embedded whole (LZMA, 63,353 B);
- v1 and v2 are embedded as their compressed prefix up to that group (raw: 1,539 B = 3,077 nibbles; 1,582 B = 3,164 nibbles);
- at run time `psload::sweep12::Patched` emits the prefix nibbles, then v0's nibbles from nibble 3,100 on, then F nibbles to the file's length (v1 needs one: v0's ff tail is one nibble short after the shift). v0's head is skipped one nibble per prefix nibble, so the decode work stays spread over the stream (no long DCLK gap).

Checks: build.rs pins length / sha256 / cksum / DE option byte / header bit count / ff tail of each file, recomputes the delta (must equal `psload::sweep12::VARIANTS`'s `pre_nibs` / `base_nib`) and rebuilds v1 / v2 from v0 + prefix, which must hash to the files' sha256. The firmware asserts the generated constants against the table at compile time and, in the precheck, decodes every variant through the very `Patched` path to its length and POSIX cksum before anything is driven. The psload host test `patched_rebuilds_the_real_files` rebuilds both byte for byte when the files are present. No rbf bytes (or prefixes) in the repository.

The compressed AG16K stream of ps-sweep3 (11 KB) is not embedded in this build: the sweep-9 gate never sends it (its precheck and head check are compiled out under `ps-sweep12`; the head tables stay).

## 3. Sequence (one power-on)

1. Precheck (the AG16K stream, stage0.rbf, the three scan2 variants), PFGO consumed to PFRN, 10 s with every line an input, `tb::ensure`.
2. The sweep-9 gate: #0 AG16K control 582 and #1 stage0 prefix 12707, both exact, or nothing else runs. The gate needs `BUDGET_FULL_MS` (all three variants) + 2 s.
3. For v0, v1, v2 in turn (`full12`; a variant starts only if nothing has tripped and the deadline leaves `VAR_BUDGET_MS` + 0.5 s): `psload::sweep10::load_measure` as in sweep 11 (sweep 8's start, the stream to CONF_DONE with the 9 s SysTick hold cap armed there, the rest of the file, 512 DATA = 1 clocks, the tests, nCONFIG low, post samples), then the variant's log lines with nCONFIG low. Each variant is a full reconfiguration (nCONFIG low between them).
4. End: `PF s12 run`, `PF s9 end ... full=<variants measured>`, `PF s12 end restored=`.

Tests per variant (`pinfind_s12.rs`, all inside the hold):

1. **T0** (sweep 11's 63 reads, unchanged in scan2: ID first and last, walking 1 / 0, one-hots, echo). Any mismatch, or the ID words wrong, ends the variant (`ab=6`): no PCK0, no window.
2. g1x static words: 0x41 = 0x5C21, 0x47 = 28, 0x42 tag 0xA0xx (`ab=7` otherwise).
3. PCK0 on (PA21 -> H16, `pck0_on` of sweep 11 with the 422e4d92 fix: MDDR before PDR, MDER back in `pck0_off`); `ab=8` if PCK0 is not ready.
4. g1x clear 0x48, status (A009 expected), 10 us, status (must be A000), scan clear 0xF0 + ID, scan G1 observation on (0xF2), g1x arm 0x49, status (A092 expected); poll status every 100 ms until `frozen` (timeout window + 1 s, then 0x4A stop and `ab=9` if still not frozen); scan observation off (0xF3).
5. The scan T3 words (status, oticks, wcnt, seen0 / seen1, 33 toggle counters, captures, raw) over the same ~5.6 s.
6. The g1x items through the pointer: per region of `READ_PLAN` 0x4B, 0x4D x region, then (0x45, 0x46, 0x4C) per entry: region 0 entries 0..21, regions 1..6 entries 0..7, regions 7 and 8 entries 0..31, region 9 entries 0..7 (142 items; everything else reads 0 by design). Then 0x43 (ptr, 296 expected).
7. PCK0 off.

## 4. Log (machine-readable, one set per variant `v=0..2`)

```text
PF s12 cfg v= len= ck= pred= tol= pre= base=                                    (x3)
PF s12 cfg lz= pre1= pre2= hold_ms= tests_ms= var_ms= budget_ms= limit_ms= win_log2= t0n= nitems=
PF s11 bus addr=[8] ncs= nrd= data=[16] test=[9] drive=[3] touch=[3] cyc=[6] t1=[2]
PF s12 load v= r= clk= pred= dok= bytes= pad= stop= rest= rc= extra= xc= hold_us= tripped= htrip= ms= meas= line= post=[4]
PF s12 t0 v= n= nbad= dbits=0x.... unst= id= w=[63]
PF s12 g1x v= id=0x.... win= st0= clr= rdy= arm= run= frz= polls= cyc= stopped= ptr= unst=
PF s12 g v= reg=<0..9> w=[n]          (the items of that region, entry 0..n-1; 32-bit words)
PF s12 t3 v= st=0x.... ot= cyc= wcnt= tog=[33]
PF s12 t3 v= s0=[9] s1=[9]
PF s12 t3 v= cap=[16] raw=[9]
PF s12 sum v= verdict= b4r= b4a= short= long= coin_rd= coin_cs= rdf= rd_alt= rd_other= wr= ticks=
PF s12 tests v= ab= done=<bits: T0 ran, T0 ok, g1x words, frozen, readout> id= tb= us= restored=
PF s12 v v= not started: left_ms= need_ms=      (only if the deadline would not leave the time)
PF s12 run nvar= nmeas= stop= tripped= htrip= ms=
PF s9 end Done ms= tripped= ncfg_low= cdtrip= full=<variants measured> restored=
PF s12 end restored=
```

About 1.3 KB of RTT per variant, logged after nCONFIG low; the 4 KB buffer holds a whole variant even if the host reads late.

## 5. Analysis (psmodel --sweep 12)

```powershell
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --sweep 12 --strict --log sweep12-run.log
```

PASS / FAIL: gate; cfg lines = `sweep12.rs`; per variant the load (CONF_DONE +-8, rest, extra clocks, no trip), no abort, T0 (63 words, with sweep 11's data-bit / address-line diagnosis), g1x ID / WIN_LOG2 / the four status words / ran to its end / arm-to-frozen ~ 5.59 s / ptr / stable reads, the testbench's invariants on the items (ticks = 2^28, level table sums to ticks, rises - falls = end - start per signal, each coincidence histogram sums to the B4 rises, width histograms ~ edges, read bins = RDn falls, write bins = WRn falls, async RDn = sampled +-2), scan T3 oticks and status; the run line and the end lines.

INFO per variant (plan 2.1): (a) rises / falls and Hz of B4, RDn, CSn1, CSn0, WRn, DMACKn, RSTn, C4; (b) async vs sampled B4 rises (async > sampled = sub-tick glitches); (c) duty of B4 high / RDn low; (d) both width histograms; (e) the four B4 rise age histograms and "RDn fall then B4 rise within 4 ticks"; (f) the {B4, RDn} level table; (g) the AltStatus read bin (CSn0=1 CSn1=0 A=6) vs every other read bin and every write bin (each nonzero one printed as a `NEW` line), DATA AND / OR during reads; (h) RDn low width and period, min / max in ns; start / end levels; the per-variant B4 verdict; scan T3 toggles and DC levels.

Per-variant verdict (the testbench rule, also `psload::sweep12::summarize` in the firmware's `sum` line): none if no B4 rise; H2 if {B4, RDn} never equal (items 16 and 19 zero); H1 if >= 90 % of B4 pulses are 1..2 ticks and >= 90 % of B4 rises are 0..3 ticks after an RDn edge; else H3.

B4 verdict (plan 2.3), PASS only for H1 or quiet:

| outcome | verdict |
|---|---|
| any variant H2 | **H2** (FAIL): B4 is not INTRQ |
| v0 H1, v1 B4 no rise and 0 at start and end | **H1** (PASS) |
| v0 none, v1 solid 0 | **quiet** (PASS, but the sweep-11 toggles were not reproduced: look before Phase B) |
| v1 still pulsing, H3-shaped | **H3** (FAIL) |
| anything else (e.g. H1-shaped pulses surviving v1), or a variant missing | **undecided** / **incomplete** (FAIL) |

The v1 load signature (INFO, one line per DC ball): levels v0 / v1 / v2 from the scan T3 seen words, classified as solid in all (driven or pulled by the board), moves in v1, or follows the FPGA pull (no driver seen); INTRQ 0 / DMARQ 0 / IORDY 1 are compared with the plan's expectation; a driven net (ADDR, CSn, RDn, WRn, DMACKn, RSTn) that follows the pull is marked NOT PROVEN (plan 2.3 last row: it stays input-only). These are information, not failures.

`--win-log2 14` lets the tests feed logs built from `tb_scan2.v`'s items (`tools/pinfind/tests/sweep12_tb_items.txt`: the quiet / H1 / H2 / H3 scenarios dumped from the testbench); the real run uses the default 28.

## 6. Safety

- Unchanged from sweep 11: PFGO arm; during configuration only PA23 / PA24 driven, PA25 only low; after it only `DRIVE_MASK` lines, open-drain low only (the bus lines; this build pulls no T1 test line and sends no T2a pulse); D0..D15 never outputs; PCK0 on PA21 only after T0 has matched (ID words and every word), with sweep 11's MDDR-before-PDR order and the MDER restore in `pck0_off`; every bus cycle with interrupts masked and only if nothing has tripped; `release_all` from `fpga_off` (deadline hook, hold cap, panic, HardFault, halt) and after every variant's tests.
- Dreamcast side: input only. scan2 has no G1 output (only the 16 MCU_DATA balls are outputs, driven while NCS3 and NRD are low; CI gate). v1 leaves 35 balls floating for ~6 s, v2 puts bus hold on 33 (plan 2.2: harmless).
- Hold per variant: ~5.7 s planned, SysTick cap 9 s. Deadline 45 s after the 10 s wait (sweep 11: 30 s); `BUDGET_FULL_MS` ~31.5 s (`VAR_BUDGET_MS` ~10.5 s each) and `BUDGET_MS` ~31.8 s at 4 us/bit; the gate needs `BUDGET_FULL_MS` + 2 s. Expected: 3 x (~2.7 s load + ~5.7 s tests) ~ 25.5 s after the gate, so the host must stay attached for precheck + 10 s + ~26 s (about 40 s from reset).

## 7. Build

```text
DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-sweep12   (mcu/netgd; target/openmenu.map backed up and restored)
```

- ELF: `tools\pinfind\out\sweep12.elf` (not committed), with `sweep12.txt` beside it.
- Flash 110,808 B of 128 KB (vector 184 + text 34,404 + rodata 4,656 + data 96 + flash1 71,468: AG16K stream 1,699, stage0.rbf 3,294, scan2 v0 63,353, prefixes 1,539 + 1,582). RAM .data 96 + .bss 1,204 + .uninit 4,096 (RTT).
- A ps-sweep11 build from the same tree links to the same image as `sweep11.elf` except 8 bytes of panic-location line numbers.

Hardware steps: as sweep 11 (the sweep-10 procedure, PFGO, census restored afterwards), with this ELF and the Dreamcast idle at the BIOS menu; the host must read RTT for ~40 s.

## 8. Uncertain

- No hardware run. The firmware glue (`full12`, `s12`) has no host test beyond psload's table / rebuild / verdict tests and psmodel's synthetic logs.
- The delta depends on the zero-nibble group model only to find the resync point; correctness is the byte-exact rebuild (build.rs sha256, firmware cksum).
- The g1x RAM readout timing (>= 100 ns after a pointer command) is met by a ~15 us bus cycle, but the RAM read address path is only simulated, not seen on hardware.
- 35 floating inputs in v1 may make the scan T3 seen words show both levels for undriven balls (that is the signature being looked for) but could also add noise to region-0 counts of CSn0 / WRn / DMACKn / RSTn / C4; psmodel prints them, it does not judge them.
- The 45 s deadline is longer than any earlier run's; the hold cap is per variant.
