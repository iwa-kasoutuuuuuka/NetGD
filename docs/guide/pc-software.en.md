# PC software

How to manage the **game folders on the SD card** and the **VMU saves** from a PC, through the Dreamcast's BBA (Broadband Adapter), without taking the card out.

See also: [Installation](install.en.md) · [Usage](usage.en.md) · [README](../../README.md)

## 1. How it works

A small server program, **netgd-mgr** (`tools/netgd-mgr`), runs on the Dreamcast, and the PC tool `netgd` (in three forms: command line, GUI and an MCP server) talks to it over the LAN cable with HTTP.

```
PC  ----- LAN cable ----- BBA (Dreamcast) : netgd-mgr
192.168.10.1                              192.168.10.2
```

> [!NOTE]
> Verified on hardware: the commands (ls / get / verify / send and so on), netgd-mgr, sending and fetching files, VMU backup and restore, and the exe's basic operations (listing, showing VMUs). In the GUI, the "GDmenu #" column, renumbering ("Move to number" and "Down"; "Close gaps" as a preview only), VMU icons and descriptions, deleting, and the firmware-update dialog (only the "same version, nothing to do" case) were also checked (2026-12-09, LOG R245). With the GUI of the 2026-12-15 PC zip: sending an image (a small GDI and a 1.1 GiB cue/bin, with cancel and resume; R304, R305) and adding, deleting and restoring saves on a VMU (a spare VMU; R309). Writing, deleting and restoring a VMU with MCP was checked on a spare VMU too (R308). Writing a new firmware version from the firmware-update dialog has **not yet been verified on hardware**. This software writes to your SD card, so try it first on a **card you can lose**, and run `chkdsk` on the card now and then.

## 2. What you need

| Item | Notes |
|---|---|
| BBA | The Broadband Adapter on the Dreamcast |
| A LAN cable | PC connected straight to the BBA |
| PC network setting | Set that port to `192.168.10.1`, netmask `255.255.255.0` |
| Python 3.10 or later | Windows: `py -3`. The command line needs only the standard library |
| PySide6 | Only for the GUI: `py -3 -m pip install PySide6` |
| `mcp` | Only for the MCP server: `py -3 -m pip install "mcp>=2"` |
| DreamSDK's `dc-tool-ip` | The PC side of dcload-ip |
| `netgd-mgr.elf` (and `netgd-mgr.cdi` if you can) | Not needed when you start it from DC TOOLBOX. For `netgd start`, use the `netgd-mgr.elf` in `netgd-pc-windows.zip` on Releases, or build it from `tools/netgd-mgr` with DreamSDK (`.\build.ps1`, `.\build.ps1 -Cdi`). `netgd-mgr.cdi` is not distributed |
| dcload-ip | Built into DC TOOLBOX (fixed IP `192.168.10.2`). To use another dcload-ip, supply it yourself as something GDmenu can start |

If you would rather not install PySide6, or the PC has no Python, you can build an exe folder with the GUI and the command (§8).

## 3. Starting netgd-mgr on the Dreamcast

With a card made from `netgd-sd.zip` on Releases, the simplest way is **DC TOOLBOX → X → SD / VMU Manager** on the Dreamcast (no dcload-ip and no `dc-tool-ip` needed). There are also two other ways to start netgd-mgr.

### 3.1 From dcload-ip (`netgd start`)

1. Power on the Dreamcast and start **dcload-ip** from GDmenu (leave it waiting on its screen).
2. On the PC run:
   ```
   cd tools\netgd
   py -3 -m netgd start --pc-dir D:\games
   ```
   `netgd start` first checks whether netgd-mgr already answers; if not it starts `dc-tool-ip` **in the background**, sends `netgd-mgr.elf` and waits up to 20 seconds.
3. The drive of the `--pc-dir` folder is what the Dreamcast sees as `/pc/`. **Put the game images on that same drive** for the fast path where the Dreamcast reads them directly (files on other drives, or with spaces or non-ASCII characters in the path, are sent over HTTP automatically).
4. `dc-tool-ip` keeps running. **Do not kill it** (the Dreamcast would need a power cycle). Its logs are in `%LOCALAPPDATA%\netgd\logs\`.

`netgd-mgr.elf` and `dc-tool-ip` are looked up through environment variables (`NETGD_MGR_ELF`, `DC_TOOL_IP`), the options (`--elf`, `--dc-tool`), files next to the exe, and the DreamSDK folder.

In `netgd-pc-windows.zip` of v2026.12.13, `netgd-mgr.elf` sits outside the `netgd` folder, where that version of `netgd.exe` / `netgd-gui.exe` does not look (`no_elf`). Move `netgd-mgr.elf` next to `netgd.exe`, or name it with `--elf`.

### 3.2 Standalone from the SD card

Put netgd-mgr on the card as a CDI in its own folder and start it from GDmenu as "NETGD MANAGER" (no dcload-ip needed). In this form the PC sends images over HTTP.

A command puts that CDI on the card and marks its own folder so it cannot be deleted (start netgd-mgr as in 3.1 first):

```
py -3 -m netgd install-mgr --slot 170
```

The Dreamcast shows a prompt: press **A** (within 60 seconds; B or no answer writes nothing). Then `netgd end` and reset the Dreamcast, and it can be started from GDmenu.

## 4. The command line (`netgd`)

Run it from `tools\netgd` as `py -3 -m netgd <subcommand>` (the exe is `netgd.exe <subcommand>`). The common options go **before** the subcommand.

```
py -3 -m netgd info
py -3 -m netgd ls /
py -3 -m netgd send D:\games\mygame\game.gdi
py -3 -m netgd end
```

### 4.1 Connecting

`info` shows the version, the SD write-session state, the mounted image, free space, protected items and VMUs. If there is no answer, check the cable, the PC's IP and that netgd-mgr is running (§10).

### 4.2 Browsing, sending, getting

```
py -3 -m netgd ls / -l              # with sizes, dates and image state
py -3 -m netgd ls / --titles        # with game titles (slow)
py -3 -m netgd send D:\games\mygame\game.gdi             # to the first free number, from 02
py -3 -m netgd send D:\games\mygame\game.gdi --slot 12   # into folder 12
py -3 -m netgd send D:\games\mygame\game.cdi --name SHMUP/MYGAME --title "My Game"
py -3 -m netgd get /02/game.gdi C:\temp\game.gdi          # fetch from the SD card
py -3 -m netgd get /02/game.gdi C:\temp\game.gdi --overwrite    # replace the PC file
py -3 -m netgd put notes.txt /02/notes.txt                # write an ordinary file
py -3 -m netgd verify /02                                 # check a sent folder
```

- **If a transfer stops, run the same command again and it continues.** Exit code 2 means "stopped midway".
- Before sending, free space, fragmentation and writes into protected folders are checked, and nothing is written if they fail.
- Speed is roughly 0.5-0.8 MB/s (allow about 20-40 minutes per GB).
- **Sending cue/bin:** pass a Redump GD-ROM `.cue` and the `.bin` files it names are sent with it (the `.bin` files keep their names, and the `.cue` goes last as `disc.cue`). No GDI conversion is needed. If the card already holds a file with the same name and different content, nothing is written.
  ```
  py -3 -m netgd send "D:\redump\My Game\My Game.cue" --slot auto
  ```
- **Sending CCD, MDS and ISO:** pass a `.ccd` (with its `.img` next to it; the `.sub` is not used), an `.mds` (with its `.mdf`) or a self-boot `.iso` and it is **converted on the PC** before it is sent. CCD and MDS become a CDI (every track keeps its LBA; the subchannel of 2,448-byte sectors is dropped); an ISO is placed by its own ISO 9660 data: one that starts at LBA 45000 (GD layout) becomes a GD cue set, one for the second session of a MIL-CD becomes a CDI. The converted files go into the system temp folder and are removed when the send ends. The conversion gives the same bytes every time, so an interrupted send continues with the same command (it converts again; tens of seconds to minutes for a large image). The firmware does not read `.ccd` / `.mds` / `.iso` files copied onto the card as they are. Not yet verified on hardware (LOG R248).
  ```
  py -3 -m netgd send "D:\images\My Game\My Game.ccd" --slot auto
  py -3 -m netgd convert "D:\images\My Game\My Game.mds" E:\05      # convert only, no Dreamcast (for a card reader)
  ```

### 4.3 Renaming and deleting

```
py -3 -m netgd mv /12 /13           # renumber a folder
py -3 -m netgd mkdir /TEST
py -3 -m netgd rm /13 -r            # delete a folder (asks first)
py -3 -m netgd rm /13 -r -y         # without asking
```

- These **cannot be changed or deleted** (the Dreamcast always refuses): the root, `NETGD.BIT`, `NETGD.OGF`, folder `01` (the menu) and its contents, **the folder of the image currently in use**, and netgd-mgr's own folder.
- Recursive deletes of more than 64 files, and rewriting `GDEMU.ini` (`put ... --force`), wait for **A** on the Dreamcast.
- After renumbering, make sure it still matches GDmenu's list (see [Usage §3](usage.en.md#3-choosing-a-game-in-gdmenu)).

### 4.4 Ending: close the session and reset

The first SD operation opens an "SD write session" on the Dreamcast (up to 600 seconds, extended automatically while you work). **When you are done, always:**

```
py -3 -m netgd end
```

Then, when the Dreamcast screen turns red, **reset the Dreamcast** so GDEMU reads the card again and the new folders show up in GDmenu. If nothing was written (only `ls`, `df`, `get`), the screen does not turn red and no reset is needed.

To continue after `end`, or if you see `rearm_needed` / `session_ended`, start again with `py -3 -m netgd arm`.

### 4.5 CLI reference

Common options (before the subcommand):

| Option | Meaning |
|---|---|
| `--host IP` | Dreamcast IP, default `192.168.10.2` (env `NETGD_HOST`) |
| `--port N` | port (env `NETGD_PORT`) |
| `--timeout sec` | network timeout (default 30) |
| `--retries N` | retries of a dropped request or bad range (default 3) |
| `--put-inflight N` | ranges sent without waiting for the reply; `1` = one at a time |
| `--lang ja\|en` | message language (env `NETGD_LANG`) |
| `--json` | machine-readable output |
| `-q`, `--quiet` | no progress display |
| `--version` | show the version |

Subcommands:

| Command | What it does |
|---|---|
| `start [--elf F] [--dc-tool F] [--pc-dir D] [--wait SEC] [--no-ping]` | find netgd-mgr, or start it under dcload-ip |
| `info` | version, session, image, free space, VMUs |
| `send IMAGE [--slot N\|auto \| --name NAME] [--title T] [--art ART] [--mode new\|resume\|overwrite] [--via auto\|http\|pc] [--allow-fragmented] [--no-verify]` | write a `.gdi`, `.cdi` or Redump `.cue` (resumable); a `.ccd` / `.mds` / `.iso` is converted on the PC first |
| `convert IMAGE OUTDIR [--force]` | offline, no Dreamcast: convert a `.ccd` / `.mds` / `.iso` into `disc.cdi`, or a GD cue set, plus `name.txt` in OUTDIR (for card-reader users) |
| `install-mgr [CDI] [--slot N\|auto \| --name NAME \| --untag /NN]` | put netgd-mgr on the card and mark its folder |
| `ls [PATH] [-l] [--titles]` | list a folder |
| `get REMOTE [LOCAL]` | download |
| `put LOCAL REMOTE [--overwrite] [--force]` | upload (`--force` only for `GDEMU.ini`) |
| `rm PATH [-r] [-y] [--force]` | delete |
| `mv SRC DST [--overwrite] [--force]` | rename or move |
| `mkdir PATH [-p]` | create a folder |
| `verify PATH [--crc32 XXXXXXXX]` | check an image folder against `NETGD.MF`, or a file's CRC-32 |
| `df [--exact]` | free space (`--exact` recounts the FAT; slow) |
| `arm` | start the write session again |
| `end [--abort] [--exit]` | end the session; `--abort` stops a transfer, `--exit` returns to dcload |
| `vmu ls [SLOT]` | list VMUs or a VMU's files |
| `vmu pull SLOT [NAME] [-o OUT] [--fmt dci\|raw]` | save the whole VMU or one file |
| `vmu backup [SLOT ...] [--dir D]` | back up every VMU present |
| `vmu restore SLOT IMAGE.bin [-y] [--dir D]` | restore a whole image |
| `vmu push SLOT FILE [--overwrite] [--dir D]` | add one save |
| `vmu rm SLOT NAME [-y] [--dir D]` | delete one save |
| `vmu copy SRC DST [NAME ...] [--dir D]` | copy VMU to VMU on the Dreamcast (copy-protected saves refused) |

Exit codes: `0` success, `1` failure, `2` stopped midway (rerun to resume), `3` answered "no".

## 5. VMUs (save data)

VMU slots are `a1`-`d2` (controller ports A-D, slot 1 or 2).

```
py -3 -m netgd vmu ls                   # VMUs present
py -3 -m netgd vmu ls a1                # saves on a1
py -3 -m netgd vmu backup               # back up all
py -3 -m netgd vmu pull a1 -o a1.bin    # save a1 whole
py -3 -m netgd vmu restore a1 a1.bin    # restore
```

- **Automatic backup before writes:** before any write (restore, add, delete) the PC saves the whole VMU (default folder `%LOCALAPPDATA%\netgd\vmu-backup`, change it with `NETGD_BACKUP_DIR` or `--dir`).
- **A on the Dreamcast:** VMU writes, deletes and restores run only after you press **A** on the prompt (B or 60 seconds cancels with no change). If you swap the VMU while waiting, A does not write.
- Copy-protected saves are refused for VMU-to-VMU copy, but can be backed up to the PC and restored.
- Write, delete and restore were verified byte-identical on hardware.

## 6. The GUI (NetGD Manager)

```
cd tools\netgd
py -3 -m pip install PySide6         # once
py -3 -m netgd.gui                   # start
py -3 -m netgd.gui --demo            # try the window with a fake Dreamcast (no network)
```

Options: `--host IP`, `--lang ja|en`, `--theme system|light|dark`.

### 6.1 Connecting

- The top connection bar holds the Dreamcast IP (default `192.168.10.2`).
- If netgd-mgr already runs, press **Connect**; if the Dreamcast is waiting in dcload-ip, press **Start (dc-tool-ip)**.
- "ARM: writable" means the SD card can be written.
- When done press **End session / Reset**, then press the **Dreamcast's reset button** as the dialog says (the red screen is the cue).

### 6.2 The SD card (left)

- Numbered folders are listed in order with the game title, size and free space. Protected items are grey with a lock icon and cannot be renamed or deleted.
- **Drag and drop:** drop a `.gdi` / `.cdi` / `.cue` (or a `.ccd` / `.mds` / `.iso`, converted on the PC first) from Explorer onto the list to send it — onto a folder to use that folder, onto empty space for the next free number. A GDI's track files go with it. Size and estimated time are shown first.
- **Right-click:** rename, delete, new folder, download to PC, verify (CRC). Before a delete, the list of what will go (and what is protected and stays) is shown.
- **Transfer bar (bottom):** progress, speed and time left. Cancel stops it and Resume continues. If the window is in the background when a transfer ends, a Windows notification appears (can be turned off in Settings).

### 6.3 The "GDmenu #" column


| Shown | Meaning |
|---|---|
| `3` | third in GDmenu (matches the number) |
| `4  (≠06)` (yellow) | folder 06 is booted as the 4th |
| `skip` (grey) | no image, so not counted |
| `duplicate` (red) | two names for one number (like `08` and `008`); only the first is used |

Verified on hardware (2026-12-09, LOG R245: the column matched the position table on the Dreamcast side). It ports the firmware's counting rules. When a folder is broken in a way the PC cannot see, netgd-menu's list on the Dreamcast is the truth.

### 6.4 Renumbering folders

**"Renumber..."** above the SD list (the dialog is titled "Renumber folders"; also in the right-click menu; only while armed) lets you close gaps or reorder.

- **Close gaps** — closes gaps (`02, 03, 05, 09` → `02, 03, 04, 05`).
- **Up / Down** — swap with the neighbour.
- **Move to number...** — move to a free number; if taken, the folders in between shift along.
- The table shows "now → after" and "GDmenu # before → after"; "Run..." stays disabled until something changes ("Start over" resets the plan).
- `01` and protected folders are not moved.
- If it stops midway, opening "Renumber..." again offers "Finish it / Undo / Forget it" (the journal is `%APPDATA%\netgd\renumber-*.json`).
- Afterwards end the session and reset the Dreamcast so the new numbers are read.

On hardware, "Move to number" and "Down" were run on test folders: only the expected renames happened and no other folder changed (2026-12-09, LOG R245). "Close gaps" was only previewed, not run. **Try it on a spare card first.**

### 6.5 VMUs (right)

- Slots A1-D2 and the selected VMU's saves are listed, with each save's **icon** (animated while selected), name, block count, copy-protect flag and description.
- "Back up to PC", "Restore backup...", add a save, "Delete file...". Writes wait for **A** on the Dreamcast after your confirmation.
- The VMU's current contents are always saved to the PC before a write.
- Icons and descriptions were verified on hardware (2026-12-09, LOG R245). Adding, deleting and restoring saves on a spare VMU with the GUI of the 2026-12-15 PC zip were verified too (LOG R309).

### 6.6 Firmware update

**File → Firmware update...** opens a dialog that replaces NetGD's firmware over the BBA (it uses `netgd-ogfput`).

1. Choose the update file (`.ogf`). It is checked on the PC first; if bad, the reason is shown in red and Start is disabled.
2. Point Settings at `netgd-ogfput.elf` (build `tools/netgd-ogfput` with DreamSDK) and `dc-tool-ip`.
3. Follow the on-screen steps: start dcload-ip in GDmenu → transfer and verify → writing (**do not power off**) → hold **A** on the Dreamcast.
4. If netgd-mgr is connected, the session is ended first and you return to dcload-ip (they cannot run together).

- **The first time, a "filled" `NETGD.OGF` must already be on the card** ([Installation §11](install.en.md#11-updating-later)).
- The resident and ERASE cannot be done from this dialog.
- On hardware this dialog was run up to "same version, nothing to do" (`The drive already runs this firmware. Nothing to do.`; 2026-12-09, LOG R245). **Writing a new version from this dialog has not yet been tried on hardware** (writing with the command-line `netgd-ogfput` has been).

## 7. Language and dark mode

- **Language:** the Language menu switches Japanese / English immediately (and is saved). On the command line use `--lang en` or `NETGD_LANG=en`.
- **Theme:** the View menu offers "Theme: follow the system" (default; follows Windows light/dark), "Theme: light" and "Theme: dark" (in Settings: "Follow the system / Light / Dark"). For one run only use `--theme dark`.
- Settings are stored in `%APPDATA%\netgd\gui.json` (also editable under File → Settings...).

## 8. Building an exe (for PCs without Python)

PyInstaller can bundle the GUI (`netgd-gui.exe`) and the command (`netgd.exe`) into **one folder** (about 60-70 MB). Only the building PC needs Python (`py -3`), PySide6 and PyInstaller.

```
powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1
```

The result is `tools\netgd\dist\netgd\`. **Distribute the whole folder** (the exes do not work alone). Put `netgd-mgr.elf`, `netgd-mgr.cdi` and `dc-tool-ip.exe` next to the exe and they are found automatically. It has been checked against a real netgd-mgr. Only the MCP server still runs with `py -3`.

## 9. The MCP server (for AI assistants)

MCP-capable AI assistants such as Claude Code or Antigravity can do the same operations. Start it with `py -3 -m netgd.mcp`. Setup and the safety rules (destructive operations show a preview first and run only after approval; PC files only inside allowed folders; ...) are in [`tools/netgd/mcp/README_ja.md`](../../tools/netgd/mcp/README_ja.md) (Japanese).

- Set `NETGD_MCP_ROOTS` to dedicated game-image and work folders only.
- Do **not** auto-approve the destructive tools.

## 10. Troubleshooting

| Symptom | What to do |
|---|---|
| Cannot connect, timeouts | Check the cable, that the PC is `192.168.10.1/255.255.255.0`, and that netgd-mgr (or dcload-ip) is running; use `--host` if you changed the IP; if it persists, `end` and reset the Dreamcast |
| `start` fails | Is the Dreamcast waiting in dcload-ip, and are `dc-tool-ip` and `netgd-mgr.elf` found (§3.1)? A leftover old `dc-tool-ip` can block a new connection |
| `rearm_needed` / `session_ended` | The session lapsed; run `netgd arm` (`send` retries once by itself) |
| "protected" | It cannot be changed (§4.3), not even with `--force` |
| A send stopped (exit code 2) | Run the same command again; after restarting netgd-mgr the current file may restart from its beginning |
| `exists` / `different_disc` | A file with the same name but different content is on the card; use `--mode overwrite` to replace it |
| Not enough space, fragmented | Check with `df`; if fragmentation is the reason, `--allow-fragmented` writes even without contiguous space (fragmented tracks are readable, but the option itself has not been examined closely on hardware) |
| Too slow pressing A | It times out after 60 seconds; run it again and press A while watching the screen |
| New games missing in GDmenu | Did you reset the Dreamcast after `end`? With gaps in numbering, or a GDmenu with a built-in list, you may need to rebuild the list ([Usage §3](usage.en.md#3-choosing-a-game-in-gdmenu)) |
| The card seems damaged | Run `chkdsk` on the card from a PC. The power-cut sweeps (650+ cut points) were host simulations that kept the FAT consistent (log R233); a `chkdsk` of a card after real-hardware use has not been done yet, so check now and then |
| The GUI will not start | PySide6 is missing (the install command is printed) |

## 11. More detail

- Commands and Python: [`tools/netgd/README_ja.md`](../../tools/netgd/README_ja.md) (Japanese)
- GUI: [`tools/netgd/README_gui_ja.md`](../../tools/netgd/README_gui_ja.md) (Japanese)
- The Dreamcast-side server: [`tools/netgd-mgr/README_ja.md`](../../tools/netgd-mgr/README_ja.md) (Japanese)
- The older route for writing GDI/CDI over the BBA: [README §8](../../README.md#8-bba-で-sd-カードにゲームを書く--writing-games-to-the-sd-card-over-the-bba)
