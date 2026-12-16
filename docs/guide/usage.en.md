# Using it with the Dreamcast

How to use a GDEMU 6.0 running NetGD in everyday play. Installing is in the [installation guide](install.en.md); managing the card from a PC is in the [PC software guide](pc-software.en.md).

> [!NOTE]
> NetGD is experimental software **for homebrew**. Much of what is described here was checked on a real GDEMU 6.0 and Dreamcast, but not all of it. Statements taken from the code or the specification are marked "per the code/spec", and anything not checked is marked "not yet verified on hardware".

## 1. What goes on the SD card

```
(card root)
  NETGD.BIT      the FPGA bitstream (required)
  NETGD.OGF      (optional) firmware update file
  GDEMU.ini      (optional) settings
  01/            booted at power-on (e.g. GDmenu)
  02/            game 1: game.gdi + track files
  03/            game 2
  ...
```

- The card is **FAT32**.
- Game folder names are **2-4 digit numbers** (`01`-`9999`; leading zeros optional).
- Put **one** image in each folder. If several are present the order is `.gdi`, then `.cdi`, then `.cue`.
- Track files with long names, or fragmented on the card, are fine.
- A one-line `name.txt` in a folder is used as the title by the PC software and some menus; it is optional.
- You **supply** GDmenu, IP.BIN and the game data yourself; they are not part of this project or this guide.

### Supported image formats

| Format | Support | Notes |
|---|---|---|
| GDI (`.gdi` + track files) | Yes | 2048- and 2352-byte tracks |
| CDI (`.cdi`) | Yes | MIL-CD (Mode 2); GDmenu itself is a MIL-CD CDI |
| Redump cue/bin (GD-ROM) | Yes | Copy as they are: the `.cue` and every `.bin` it names, into one folder |
| CCD (`.ccd` + `.img`) / MDS (`.mds` + `.mdf`) / ISO (`.iso`) | **Not on the card as-is** | `netgd send`, the GUI and MCP convert them on the PC before sending (CCD/MDS → CDI, a self-boot ISO → CDI or a GD cue set). For a card reader, run `netgd convert` first and copy the result (not yet verified on hardware, LOG R248) |
| A plain CD cue | No | Only GD-ROM cues (with `REM HIGH-DENSITY AREA`) |

An ISO is placed by its own ISO 9660 data (the volume size and root directory in sector 16): one that starts at LBA 45000 (GD-layout homebrew) becomes a GD cue set, one that starts at 11,702-44,999 (the second session of a MIL-CD) becomes a CDI. A plain ISO that starts at LBA 0, and one without an IP.BIN in its first sector, are refused (no guessing).

The fine print for cue/bin (modes such as `MODE2/*`, `WAVE` tracks and `POSTGAP` are refused; the `.cue` may be at most 11,760 bytes; ...) is in the "cue/bin" section of [`tools/netgd/README_ja.md`](../../tools/netgd/README_ja.md) (Japanese). Booting a cue/bin was verified on hardware (one title).

## 2. Powering on

At power-on the board reads the SD card, loads `NETGD.BIT` into the FPGA and presents folder `01` (or the folder set by `reset_goto` in `GDEMU.ini`). With GDmenu in `01`, GDmenu simply starts; nothing needs pressing.

If it does not start (the Dreamcast shows no disc), see §9-§10 of the [installation guide](install.en.md#9-first-power-on).

## 3. Choosing a game in GDmenu

Pick a game in GDmenu's list; NetGD switches to that image and the Dreamcast boots it.

**The folder number and GDmenu's number are not always the same.** GDmenu sends a **position** ("the n-th one"); NetGD counts the numbered folders that contain an image in ascending order and serves the one at that position.

- Folders without an image are not counted; later folders shift up by one.
- Gaps in the numbering are closed up when counting.
- With two names for one number (`08` and `008`), only the first in directory order is used. Avoid this.
- If your GDmenu has the list built in (made with a card-maker tool), you may need to rebuild it after renumbering.

The PC [NetGD Manager GUI](pc-software.en.md) has a "GDmenu #" column that shows which GDmenu position each folder gets.

## 4. The board button

The button on the board:

| Action | What happens |
|---|---|
| **Short press** | Switches to the next numbered folder's image (wrapping to `01`, skipping folders without an image). It tells the Dreamcast about a disc change the way the stock board does; the BIOS CD player re-read the new disc. |
| **Hold 3 s** | Stops the drive (the original behaviour). Power-cycle to use it again. |
| **Held at power-on** | Keeps the drive off, as an escape for SWD work (see the [installation guide](install.en.md)). |

The button can be used to swap discs of a multi-disc game, but this has **not yet been tried with a multi-disc game**.

The length of the swap "window" can be changed with `open_time` and `detect_time` in `GDEMU.ini` (§6).

## 5. Resetting the Dreamcast

When the Dreamcast is hardware-reset, the board returns to the `reset_goto` folder from `GDEMU.ini`. Normally you set `reset_goto=1` so you land in GDmenu. An in-game soft reset (A+B+X+Y+Start and similar) was verified to return to GDmenu.

Notes:

- Some soft resets (for example on a title screen) do not pull the reset line and just go to the BIOS menu.
- Two resets in quick succession can make the Dreamcast give up reading.
- Automatic recovery: SD read errors are retried, and recoverable stops reset the microcontroller and present the same folder again (the game carried on after about a 1-second gap; at most 3 times per power-on).

## 6. `GDEMU.ini`

An optional settings file in the card root. **It is read at power-on.**

```
reset_goto=1
open_time=500
detect_time=250
```

| Key | Meaning | Range (default) |
|---|---|---|
| `reset_goto` | The folder presented at power-on and after a Dreamcast reset. If it cannot be loaded, the build-time folder (normally `01`) is used. | 1-99 (0 = off; 100 or more is ignored and the build-time folder is used) |
| `open_time` | First part of the disc-change window (ms) | 150-5000, default 500 (the clamping is per the code/spec) |
| `detect_time` | Second part of the window (ms) | 150-5000, default 250 (same) |

- `key=value` lines; lines starting with `#` or `;` are comments.
- **Other keys are not used** (ignored). Only roughly the first 4 KB are read, so keep it short.
- Power-cycle after changing it.
- Writing it from the PC needs an A-button confirmation on the Dreamcast, as a safeguard (see the [PC software guide](pc-software.md)).

## 7. CD audio

CD audio tracks work. They were checked with the Dreamcast BIOS CD player (play, skip, pause, stop) and with KallistiOS programs. In-game music (track changes, looping, playing during loads) was also ear-checked with one game that uses CD audio (a Redump cue/bin copied as-is).

## 8. Firmware update from the SD card

With the resident installed (the recommended layout in the [installation guide](install.en.md)), put a new `NETGD.OGF` in the card root and power on; the board updates itself.

- It rewrites itself in a few seconds and boots; the same file does nothing.
- A broken file is refused and not asked for again; a power cut mid-write is repaired at the next power-on.
- Updates over the BBA, and what to do if it fails, are in [§11 of the installation guide](install.en.md#11-updating-later).

## 9. dcload-ip over the BBA

**dcload-ip**, the development loader that talks to a PC through the Broadband Adapter (BBA), can be started from GDmenu. Uploading, running and showing output from the PC were verified. You supply dcload-ip yourself; it is not part of this project.

For a direct cable the defaults are the PC at `192.168.10.1` and the Dreamcast at `192.168.10.2` (netmask 255.255.255.0). The PC software uses that Dreamcast address by default.

On the PC you use DreamSDK's `dc-tool-ip`, for example:

```
dc-tool-ip -t 192.168.10.2 -x program.elf
```

**Do not kill `dc-tool-ip`** (the Dreamcast then needs a power cycle).

With dcload-ip as the base, you can run the SD-card manager program (netgd-mgr) on the Dreamcast; see the [PC software guide](pc-software.en.md).

## 10. netgd-menu (NetGD's own menu)

`tools/netgd-menu` is a Dreamcast menu that only works with the NetGD firmware (placed in folder `01` instead of GDmenu). You build it yourself.

> [!NOTE]
> **Experimental; use GDmenu for everyday play.** The list works on hardware. In the 2026-12-06 hardware session, however, choosing a game in netgd-menu started from dcload-ip launched GDmenu instead of the chosen game (a fix is in, but not yet verified on hardware). Importing games over the BBA from the menu has not been verified on hardware either.

Usage and button assignments are in [`tools/netgd-menu/README_ja.md`](../../tools/netgd-menu/README_ja.md) (Japanese).

## 11. Known limits

- **Read speed** is about the same as stock (large reads average about 2,200 KiB/s with the current default read path; stock is about 2,279 KiB/s, so about 97 %, measured under different conditions).
- MDS / CCD images are not supported.
- Disc swapping in a multi-disc game is untried.
- Swapping the card while running is not supported.
- One folder is booted at power-on (`01` or `reset_goto`); you choose games through a menu such as GDmenu.
- Some stock GDEMU features are not in yet; the gap list is in [`docs/research/gdemu6-and-parity.md`](../research/gdemu6-and-parity.md) (Japanese).
- The board is powered by the Dreamcast; follow the power notes in the [installation guide](install.en.md) when working over SWD.

The latest verification status is in the "Status" section of the [README](../../README.md#状況--status).

