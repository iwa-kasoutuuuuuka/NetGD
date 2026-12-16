# Installation

How to get NetGD onto a GDEMU 6.0. Prebuilt files are on [Releases](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest); with `netgd-firmware.zip` and `netgd-sd.zip` you can skip §3 and §4.

See also: [Usage](usage.en.md) · [PC software](pc-software.en.md) · [README](../../README.md)

## 0. Read this first: there is no way back

> [!WARNING]
>
> **Installing NetGD erases the board's stock firmware, and it can never be restored.**
> The GDEMU 6.0's microcontroller (ATSAM3U2E) is locked by the stock firmware, so it cannot be written as it is. To write it you first **ERASE** the chip. ERASE wipes the whole flash including the stock firmware, and the stock firmware cannot be dumped, so it cannot be brought back.
> Only try this on a board you can afford to lose; a spare board is a good idea.
> Stock firmware, game dumps and BIOS are not distributed by this project, and this guide does not point you to any source for them.


## 1. What you need

| Item | Notes |
|---|---|
| A GDEMU 6.0 board | ATSAM3U2E MCU and AGM AG16K FPGA. Other versions (v5.5 etc.) are not supported |
| An SWD probe | A Raspberry Pi Pico running `debugprobe` 2.2.0 or newer. The old `picoprobe` firmware does not work |
| 3 jumper wires | GND, SWCLK and SWDIO |
| A 1x7 2.54 mm pin header and a soldering iron | The 6.0's SWD header is seven bare holes; you solder a pin header into it |
| Dreamcast | The board is powered from it |
| A FAT32 SD card | Holds the disc images |
| A PC | Windows is assumed. Install the software below |
| Rust (rustup), `xz`, Python 3 | To build the firmware and make update files |
| `probe-rs` | The flashing tool |
| Quartus II 13.0 SP1 | To build the FPGA bitstream |
| Things you supply yourself | GDmenu, IP.BIN and your game data; none of it is in this project |

Optional: a Broadband Adapter (BBA) and DreamSDK's `dc-tool-ip`, for managing the SD card and updating the firmware from the PC ([PC software](pc-software.en.md)).

## 2. Overview

1. Build the FPGA bitstream `NETGD.BIT` (§3)
2. Build the firmware (§4)
3. Make the Pico an SWD probe and wire it to the board (§5)
4. ERASE the microcontroller (§6, **irreversible**)
5. Flash the firmware (§7)
6. Prepare the SD card (§8)
7. Put it in the Dreamcast and power on (§9)

## 3. Building the FPGA bitstream

The bitstream is not in the repository; you build it from the sources. The firmware drives nothing unless `NETGD.BIT` is **byte-for-byte the file it expects** (it checks length, checksum and CRC-32).

The current bitstream is **v55r** (for the EP2C5, built with Quartus II 13.0 SP1). The full procedure is in §4 of [`fpga/v55r-ep2c5/README.md`](../../fpga/v55r-ep2c5/README.md) (Japanese). In short:

1. Make a work folder and gather these files:
   - `fpga/v55r-ep2c5/`: `v55r.qpf` `v55r.qsf` `v55r.sdc` `v55r.v` `g1gate_p.v`
   - `fpga/amaranth/out/OpenGDEMUCore.v`
   - `fpga/Quartus/ip/audio_pll/Audio_PLL.v`
2. In that folder run:
   ```
   quartus_sh --flow compile v55r
   ```
3. Save the resulting `.rbf` as `NETGD.BIT` (`v55r.qsf` turns `.rbf` output on).
4. **Check it:** the author's build is **82,818 bytes with CRC-32 `0xBD73A0C7`**.
   ```powershell
   (Get-Item NETGD.BIT).Length
   py -3 -c "import zlib; print(hex(zlib.crc32(open('NETGD.BIT','rb').read())))"
   ```
   If the numbers differ, the firmware treats it as a different file and drives nothing (the Dreamcast sees no disc). Rebuild with the same Quartus version. The SHA-256 and other details are in the README above.

> Firmware and bitstream go together. The current firmware pairs with v55r (the older v55q belongs to older firmware).

## 4. Building the firmware

`rustup` reads `rust-toolchain.toml` and installs the toolchain and the `thumbv7m-none-eabi` target by itself.

The recommended layout is **with the resident**: only the first install needs SWD; later updates then come from the SD card or the BBA (§11).

```sh
# the resident (0x80000-0x83FFF)
cd mcu/resident && cargo build --release && cd ../..
python tools/fwimage/fwimage.py --layout 16k seal-resident mcu/resident/target/thumbv7m-none-eabi/release/resident -o resident.bin --elf-out resident.elf

# the application (from 0x84000)
#    NETGD_B4_DIR = the SD folder booted at power-on (1-99, default 01)
cd mcu/netgd
NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 \
  cargo build --release --no-default-features --features b4,resident
cd ../..
python tools/fwimage/fwimage.py --layout 16k seal mcu/netgd/target/thumbv7m-none-eabi/release/netgd -o app.elf

# the update file for the SD card
python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 -o NETGD.OGF
```

- **This build is the "product configuration" verified on hardware** (log R226, R235, R236): features `b4,resident`, `NETGD_B4_DIR=01`, `NETGD_B4_NOP=auto`, `DEFMT_RTT_BUFFER_SIZE=4096`, no DIAG, SD writes (SDW) on. With no other variables, the current source's defaults already include Redump cue/bin serving (`NETGD_B4_CUE`, on by default), the fast read-ahead path (`NETGD_B8_RD`, default `v7n`) and the `CD_READ` variants with padding (`NETGD_CDRD_PAD`, on by default). So `b4,resident` alone gives the README's "integration build b8i-v7n".
- Source from before R236 defaults the read path to `v6`; add `NETGD_B8_RD=v7n` there. To go back to the previous path, set `NETGD_B8_RD=v6`.
- Flash is tight: `NETGD_B4_DIAG=1` (verbose logging) does not fit.
- Hardware records: the integration build b8i (cue/bin, `CD_READ` variants 57/57, a title booting) is R226; the checks behind making v7n the default are R235/R236.
- Do not pass `--target-dir` to `cargo build` (the linker's map path is relative and the link fails).
- A simpler layout without the resident also exists (feature `b4` only, one ELF at `target/thumbv7m-none-eabi/release/netgd`). Every firmware update then needs SWD again.
- Other build-time settings are described at the `b4` feature in [`mcu/netgd/Cargo.toml`](../../mcu/netgd/Cargo.toml); you normally do not need them.

## 5. The SWD probe and wiring

### 5.1 Turning the Pico into a debugprobe

1. Hold **BOOTSEL** while plugging the Pico into USB; a drive named `RPI-RP2` appears.
2. Copy `debugprobe_on_pico.uf2` (version 2.2.0 or newer) from the Raspberry Pi `debugprobe` releases to that drive. The Pico restarts by itself.
3. Check that `probe-rs list` shows the probe.

### 5.2 The 6.0 board's header

Next to the SD slot there is a vertical row of seven bare holes. With the board out and unpowered, solder a 1x7 pin header into it, trim the legs underneath, and make sure it does not touch the cover or any metal.

The end nearest the SD slot is pin 1, the far end pin 7. **Connect only three wires:**

| Header pin | Signal | Pico |
|---|---|---|
| 4 | SWDIO | physical pin 5 |
| 5 | SWCLK | physical pin 4 |
| 7 | GND | any GND |
| 1, 2, 3, 6 | 3V3, TDI, TDO, NRST | **leave unconnected** (pin 1 is used only during the ERASE of §6) |

Before wiring, it is worth checking that the pin-7 hole is connected to the SD slot's metal shell (GND). The evidence for these pin numbers is in the "GDEMU 6.0 — SWD" section of [`INSTALL.md`](../../INSTALL.md).

### 5.3 Power

**Power the board from the Dreamcast, not from the Pico's USB** (that is why 3V3 stays unconnected). So SWD only works **while the Dreamcast is on**.

The order:

1. With the Dreamcast off, fit the board and route the wires out of the case (the top cover stays open).
2. Connect the wires to the Pico in the order **GND, SWCLK, SWDIO**.
3. Plug the Pico into the PC and check `probe-rs list`.
4. Power the Dreamcast on **last**.

> The top cover is open while powered, so keep away from the mains power section. Do not plug or unplug wires while powered, and do not touch any MCU pin, ERASE (pin 137) above all.

## 6. ERASE: removing the stock firmware

> [!WARNING]
> **This cannot be undone.** The stock firmware is gone for good, and until NetGD runs the board reads nothing in the Dreamcast.

This step is only for a board that still runs the stock firmware (SWD does not answer). Do **not** repeat it on a board already ERASEd or already running NetGD (NetGD does not lock the chip, so later rewrites need no ERASE).

**A silent SWD is expected.** If `probe-rs` says the target does not respond or is locked, a wiring fault cannot be told apart from the lock; re-check §5 first.

**Before ERASE make sure all of the following are true. If any is missing, do not ERASE.**

- The Pico probe has been self-tested and is known to drive SWD correctly (§4-1 of [`gdemu60-install-routes.md`](../research/gdemu60-install-routes.md)). If you ERASE untested and SWD stays silent, you cannot tell why.
- Header pin 1 = 3.3 V (N1) and pin 6 = NRST (N2) were checked by continuity with the power off (§2-1 of [`bringup`](../research/gdemu60-bringup.md)).
- You have a roughly 1 kOhm resistor and a current-limited supply.
- You accept that the stock firmware, bitstream and update path are **lost for good, and the board is unusable until NetGD runs**.

**Where the 3.3 V comes from (ERASE only):** header pin 1 is only **inferred** to be 3.3 V. Before ERASE, check with the power off that pin 1 is connected to the SD slot's VDD contact (contact 4). Pin 1 is used **only during ERASE**; **SWD itself stays at the three wires of §5** and pin 1 stays unconnected for flashing.

The one successful ERASE in the project log (R194) was done like this:

1. Power the board down completely.
2. Connect the ERASE test pad next to the microcontroller (near pin 137; about 15 kOhm to GND) to header pin 1 (3.3 V) with a wire that has **a roughly 1 kOhm resistor in series** (insurance against slipping onto a neighbouring pin).
3. Power on with the pad held at 3.3 V for at least half a second (a few seconds is fine).
4. **Remove the wire from the pad**, then power-cycle.

**How to work:** §1-2 of [`bringup`](../research/gdemu60-bringup.md) recommends doing this **with the board out of the console and powered from a current-limited bench supply**, rather than working near the power section with the cover open. Please do so if you can. If you work inside the console, keep away from the power section.

Important:

- A wire left on the pad erases the chip at every power-up and your fresh firmware disappears. Always remove it.
- **The exact position of the ERASE pad is not "confirmed" in this repository's photos and notes** (candidate positions are in [`docs/research/gdemu60-bringup.md`](../research/gdemu60-bringup.md)). Do not touch neighbouring pins (136 SHDN, 138 TST, ...). If you are not sure, stop here.
- The background and the full go/no-go list are in §1 and §3-0 of [`bringup`](../research/gdemu60-bringup.md) and §6 of [`INSTALL.md`](../../INSTALL.md).

### Checking that ERASE worked

With the wire removed and the board powered:

```sh
probe-rs read --chip ATSAM3U2E --protocol swd --speed 100 b32 0x400e0740 1
```

A CHIPID such as `400e0740: 281a0761` means success (the lock error is gone). The flash is empty now.

> Do not use `probe-rs info` as the check: it cannot auto-detect Atmel parts and fails even when SWD is healthy.

## 7. Flashing the firmware

Pass `--chip ATSAM3U2E --protocol swd --speed 100` **every time** (the probe runs at 100 kHz). `ATSAM3U4E` is for v5.5 boards; do not use it.

**Remove the SD card** while flashing.

```sh
# with the resident (recommended layout from §4)
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf resident.elf
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf app.elf
probe-rs reset    --chip ATSAM3U2E --protocol swd --speed 100

# the plain layout without the resident
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --binary-format elf mcu/netgd/target/thumbv7m-none-eabi/release/netgd
probe-rs reset    --chip ATSAM3U2E --protocol swd --speed 100
```

- Right after ERASE the chip boots from ROM (SAM-BA). `probe-rs download` flips that setting (GPNVM1) at the end. If the firmware never runs, see the troubleshooting table in [INSTALL.md](../../INSTALL.md) and §1-3 of [`bringup`](../research/gdemu60-bringup.md).
- **Never write the flash settings by hand.** In particular `0x5A00000B` sets the security (lock) bit and you would have to ERASE again.
- Do not use OpenOCD on the 6.0 (it does not flip that setting).
- While the firmware runs, the Pico's USB can hang. Unplug the Pico, power-cycle the Dreamcast, then plug the Pico in again.

## 8. Preparing the SD card

Format the card as **FAT32** (MBR, one partition) and lay it out like this:

```
(card root)
  NETGD.BIT      the FPGA bitstream (§3)
  NETGD.OGF      (optional) firmware update file (§4, step 3)
  GDEMU.ini      (optional) settings file
  01/            the first thing booted at power-on, e.g. GDmenu
  02/ 03/ ...    games: one .gdi (else .cdi or .cue) per folder
```

- Folder names are **2-4 digit numbers** (`01`-`9999`).
- You **supply** GDmenu, IP.BIN and the game data yourself.
- `GDEMU.ini`, image formats and the button are in the [usage guide](usage.en.md).
- **With `netgd-sd.zip` from Releases:** extracting it to the card root gives `NETGD.BIT`, `GDEMU.ini` (`reset_goto = 2`) and folder `02` (DC TOOLBOX). Such a card boots DC TOOLBOX in `02` at power-on and reset, so games go in `03` and up. If you use GDmenu, put it in `01` (a card with an empty `01` is not verified on hardware).

## 9. First power-on

1. Insert the SD card; remove the probe wires (or leave them routed out).
2. Power the Dreamcast on.
3. The board reads the SD card, loads `NETGD.BIT` into the FPGA and presents folder `01`. If GDmenu comes up, it worked; no arming or Start press is needed.
   With a `netgd-sd.zip` card (`reset_goto = 2`), DC TOOLBOX from `02` comes up instead of GDmenu.

### Escapes (drive stays off)

In these cases the board drives nothing and the Dreamcast sees no disc. This is a safety net so you can still repair the board over SWD:

- **The board button is held at power-on.** Use this when you need SWD.
- `NETGD.BIT` is missing or is not the expected file.
- The card cannot be read, is not FAT32, the boot folder has no usable image, or a track file is missing.
- The last run ended abnormally; the board keeps escaping until the power is fully cut.

## 10. Troubleshooting

| Symptom | Likely cause |
|---|---|
| "target not responding / locked" | Stock firmware (§6), or the Dreamcast is off, SWDIO and SWCLK swapped, or GND not connected |
| No probe listed | The Pico is still in BOOTSEL mode, or USB permissions (udev rules on Linux) |
| "firmware on the probe is outdated" | The old `picoprobe` is installed; use `debugprobe` 2.2.0 or newer |
| Flash is blank after every power-cycle | The ERASE wire is still on the pad (§6) |
| Written but the firmware never runs | The boot setting (GPNVM1) is still 0; make sure you used `probe-rs download`, not OpenOCD |
| "Timeout while attaching under reset" | `--connect-under-reset` without NRST wired; drop the flag |
| SD reads hang | The board is powered from the Pico's USB; power it from the Dreamcast |
| The Dreamcast shows no disc | An escape (§9): check `NETGD.BIT`'s size and CRC-32 (§3), FAT32, folder `01`, and that the button is not held |
| The Pico's USB hangs after flashing | Unplug the Pico, power-cycle the Dreamcast, plug it in again |

A longer table is in §11 of [`INSTALL.md`](../../INSTALL.md).

## 11. Updating later

With the resident installed (the recommended layout of §4) later updates need no SWD. **Only the resident itself can be rewritten over SWD.**

### From the SD card

1. Build the new firmware and make `NETGD.OGF` (§4, step 3).
2. Put that `NETGD.OGF` in the card root (overwriting the old one) and power on.
3. If it differs from what is installed, the board rewrites itself in a few seconds and boots. The same file is left alone. A broken file is refused and not asked for again, and a power cut while writing is repaired at the next power-on.
4. If the application no longer starts, a good `NETGD.OGF` on the card plus holding the button at power-on makes the resident write it directly (fallback).

### Over the BBA

You can update from the PC through the Broadband Adapter without removing the card: run `dcload-ip` on the Dreamcast and send the PC's `NETGD.OGF` with `tools/netgd-ogfput` (a Dreamcast program), or use the "Firmware update" dialog described in the [PC software guide](pc-software.en.md).

- The first time, put a **"filled" `NETGD.OGF` (always 114,688 bytes)** in the card root from a PC and power on. Make it by adding `--fill`:
  ```sh
  python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 --fill -o NETGD.OGF
  ```
- From then on the BBA overwrites that file's contents. After the write, hold A or START on the Dreamcast's confirmation screen to install now (about 3 s); B installs at the next power-on.
- Verified on hardware: the command-line `netgd-ogfput` (2026-12-04). The GUI's firmware dialog was checked on hardware only in the "same version, nothing to do" case (2026-12-09, LOG R245); writing a new version from it is not verified.
- Details: [README §7](../../README.md#7-bba-からの更新--updating-over-the-bba) and [`tools/netgd-ogfput/README_ja.md`](../../tools/netgd-ogfput/README_ja.md) (Japanese).

### Going back to the plain layout

Flash the plain build (feature `b4` only) over SWD.
