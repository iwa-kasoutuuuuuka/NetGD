# Cyclone II (EP2C5/F256, 3.3 V LVTTL/LVCMOS) drive and abuse limits

Source: Cyclone II Device Handbook Vol. 1, Feb 2007 (cyc2_cii5v1.pdf), text extracted with pdftotext.
Mirror: https://www.cs.columbia.edu/~sedwards/classes/2013/4840/cyc2_cii5v1.pdf
Official landing page (chapter 5, Rev 4.0, 2008): https://www.intel.com/content/www/us/en/content-details/654246.html
Page numbers below are handbook page numbers.

## 1. Drive-strength settings
- Table 2-16 (p2-49/2-50) and Table 10-6 (p10-24): 3.3-V LVTTL and 3.3-V LVCMOS offer 4, 8, 12, 16, 20 and 24 mA.
- The text says "Using minimum settings provides signal slew rate control to reduce system noise and signal overshoot".
- Quartus II default is the maximum setting (24 mA) for Cyclone II (community post, not the handbook).
- The extracted table layout is garbled, so I could not confirm whether side pins differ from top/bottom pins for 3.3 V. Only the 2.5 V and 1.8 V rows clearly differ.
- Quartus 13.0 qsf: `set_instance_assignment -name CURRENT_STRENGTH_NEW "4MA" -to <pin>`.
  - The "4MA" form (also "8MA", "12MA", ...) is from Intel's documented syntax example, which shows `12MA`.
  - The "MINIMUM CURRENT" / "MAXIMUM CURRENT" strings also exist, from memory. I could not verify either string. Intel/Altera pages returned 403 and Quartus is not installed locally (no C:\altera).
  - Check the fitter report "Output Pins" table for the applied value.
  - Quartus help: https://www.intel.com/content/www/us/en/programmable/quartushelp/17.0/mapIdTopics/mwh1465427366940.htm

## 2. IOH / IOL
- Table 5-7 (p5-6): 3.3-V LVTTL is specified at IOL = 4 mA, IOH = -4 mA, VOL <= 0.45 V, VOH >= 2.4 V.
- 3.3-V LVCMOS is specified at IOL = 0.1 mA, IOH = -0.1 mA, VOL <= 0.2 V, VOH >= VCCIO-0.2 V.
- Note 2: the spec is supported across all programmable drive settings.
- The datasheet gives NO short-circuit, peak or typical current figures at any strength. The only limits are the 4 mA guarantee points and the absolute max below.

## 3. Absolute maximums (Table 5-1, p5-1) and input limits
| Item | Value |
|---|---|
| VCCIO | -0.5 to 4.6 V |
| VIN (DC input) | -0.5 to 4.6 V |
| IOUT, DC output current per pin | **-25 mA to +40 mA** |
| TJ | 125 C max (BGA, under bias) |

- Recommended operating (Table 5-2, p5-2): VCCIO 3.135-3.465 V for 3.3 V I/O.
- Table 5-3 (p5-3): VIN is -0.5 to 4.0 V. Leakage is +/-10 uA.
- Overshoot (Table 5-4, p5-4, Table 5-3 note 2): 4.0 V at 100% duty, 4.5 V at 10% duty. Undershoot to -2.0 V is allowed for input currents below 100 mA and periods under 20 ns.
- Clamp diodes:
  - There is no general clamp-diode current rating.
  - The only clamp mentioned is the optional "PCI clamp" diode. It is not available on top/bottom I/O pins (Table 2-17 note 3, p10-34).
  - Where present it "can support 25 mA" (p10-35).
  - Reverse current in 5 V-tolerance mode is only analysed there.
- No per-bank or per-VCCIO-pin total current limit is given in this chapter. The only guidance is SSO and jitter notes (Table 5-54 note 2).

## 4. Pull-ups and bus hold
- User-mode programmable pull-up: typically 25 kohm to VCCIO (p2-51).
- Before and during configuration, RCONF at 3.3 V is 10 / 25 / 50 kohm (min/typ/max) (Table 5-3 Part 2, p5-4).
  - Note 6: the resistance can be lower if the pin is driven above VCCIO.
- Bus hold: RBH is about 7 kohm nominal (p2-51). Table 5-11 gives the values below (VCCIO = 3.3 V).
  - Sustaining current: 70 uA min.
  - Overdrive current: 500 uA max.
  - Trip point: 0.8-2.0 V.
- Bus hold and the weak pull-up are mutually exclusive.
- Both are negligible compared with the pin drivers.

## 5. Output contention
- The handbook has no guidance on two outputs fighting.
- It only warns about not driving out before or during power-up, and says bus hold and pull-ups override HIGHZ/CLAMP/EXTEST.
- The only limit that applies is the absolute-max DC IOUT.

## 6. The 22-26 mA / <=60 ns estimate at 4 mA
- The datasheet neither supports nor contradicts it. No short-circuit or peak figure exists for any setting.
- Guaranteed only: >=4 mA at 0.45 V from VOL, or at 2.4 V from VOH.
- The weak-pull-up and bus-hold figures are irrelevant at that scale.
- Limits to compare against:
  - Sinking (pin low, bus driver high) is allowed up to +40 mA DC. 22-26 mA for 60 ns is well inside that.
  - Sourcing (pin high into a bus driver pulling low) is limited to -25 mA DC. The estimate sits right at or above this -25 mA limit, but a 1 us pulse at 0.1% duty is far from DC and the datasheet defines no pulsed rating.
- The datasheet states no duty or time derating for IOUT. Treat it as a DC number.
- The unknown is the real peak current. It depends on the opposing driver's Ron and on the Cyclone buffer's saturation current at the 4 mA setting. Only an IBIS or HSPICE model gives that.
- Intel's mature-device IBIS archive page: https://intel.com/content/www/us/en/support/programmable/support-resources/board-layout/ibs-archive.html
  - I could not fetch it (redirect/403), so I could not confirm a Cyclone II IBIS file exists.
  - Altera lists an HSPICE Cyclone II GPIO model (cyclone2_gpio_model.zip, rev 3.0, 2006): https://www.altera.com/design/devices/resources/models/hspice
- Recommendation: add a series resistor of about 100-220 ohm to cap the peak at VCCIO / (R + Ron) of about 15 mA or less.

## Note for Run B (2026-11-27)

No soldering is possible on this board, so series resistors are not an option. Sourcing abs-max is -25 mA DC; the 22-26 mA peak estimate is at that edge for <=60 ns. Prefer pulses that SINK (drive low against a high-resting line, +40 mA abs-max) first, and keep the 4 mA setting, collision monitor and 0.1% duty.
