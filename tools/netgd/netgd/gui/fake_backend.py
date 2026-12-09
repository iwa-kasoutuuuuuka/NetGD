"""An in-memory Dreamcast for the GUI's tests and for `python -m netgd.gui --demo` (no network, no hardware).

Knobs (attributes) let tests drive the unhappy paths: `online`, `armed`, `approval` ('approve' | 'deny' |
'timeout'), `delay` (seconds per progress step), `chunk` (bytes per progress step).
"""

import os
import threading
import time
import zlib

from netgd import vmsicon

from . import backend as b

PROTECTED_NAMES = ("gdemu.ini", "netgd.bit", "netgd.fw", "menu_data")


def _join(folder, name):
    return name if not folder else folder + "/" + name


class FakeBackend(b.Backend):
    def __init__(self, delay=0.0, chunk=4 * 1024 * 1024, populate=True):
        self.delay, self.chunk = delay, chunk
        self.online = True
        self.armed = True
        self.approval = "approve"
        self.connected = False
        self.host = ""
        self.total = 128 * 10 ** 9
        self._lock = threading.Lock()
        self._files = {}        # path -> size  (files only)
        self._dirs = set()      # folder paths
        self._titles = {}       # folder -> game title
        self._partial = {}      # folder -> bytes already written by a stopped send
        self.vmu = {}           # slot -> VmuSlot
        self.calls = []         # (method, args) log for tests
        if populate:
            self._populate()

    # ------------------------------------------------------------------------------------------------ fixture data
    def _populate(self):
        self._mk("01", "GDMENU", {"disc.gdi": 120, "track01.bin": 1425312, "track02.raw": 1589952,
                                   "track03.bin": 52428800}, protected_folder=True)
        self._mk("02", "SAMPLE RACER", {"disc.gdi": 100, "track01.bin": 1199520, "track02.raw": 1764000,
                                         "track03.bin": 1185760000, "name.txt": 13})
        self._mk("03", "DEMO FIGHTER", {"disc.cdi": 734003200, "name.txt": 13})
        self._files["GDEMU.ini"] = 412
        self._files["netgd.bit"] = 368011
        # made-up saves (no real game's names or data): icons drawn by demo_vms() below
        self.vmu["A1"] = b.VmuSlot("A1", True, 148, [
            b.VmuFile("DEMO_RACE_01", 7, False, "data", "DEMO RACE"),
            b.VmuFile("SAMPLE_RPG", 22, False, "data", "SAMPLE RPG"),
            b.VmuFile("MINIGAME_X", 50, True, "game", "MINI GAME"),
        ])
        self.vmu["B1"] = b.VmuSlot("B1", True, 200, [])
        self.vmu["D1"] = b.VmuSlot("D1", True, 193, [
            b.VmuFile("BROKEN_SAVE", 3, False, "data", ""),
            b.VmuFile("TEST_MEMO", 4, False, "data", "TEST MEMO"),
        ])
        self._vms = {("A1", "DEMO_RACE_01"): demo_vms("flag"), ("A1", "SAMPLE_RPG"): demo_vms("heart"),
                     ("A1", "MINIGAME_X"): demo_vms("smile"), ("D1", "BROKEN_SAVE"): bytes([0xA5]) * 1536,
                     ("D1", "TEST_MEMO"): demo_vms("memo")}

    def _mk(self, folder, title, files, protected_folder=False):
        self._dirs.add(folder)
        if title:
            self._titles[folder] = title
        for name, size in files.items():
            self._files[folder + "/" + name] = size
        if protected_folder:
            self._protected_dirs = getattr(self, "_protected_dirs", set()) | {folder}

    def _is_protected(self, path):
        top = path.split("/", 1)[0]
        if top in getattr(self, "_protected_dirs", set()):
            return True
        return path.rsplit("/", 1)[-1].lower() in PROTECTED_NAMES

    # ------------------------------------------------------------------------------------------------ helpers
    def _need_online(self):
        if not self.online:
            raise b.NetworkDown("no answer from the Dreamcast")
        if not self.connected:
            raise b.NetworkDown("not connected")

    def _need_armed(self):
        self._need_online()
        if not self.armed:
            raise b.RearmNeeded("session not armed")

    def _steps(self, total, progress, text=""):
        done = 0
        if progress:
            progress.report(0, total, text)
        while done < total:
            done = min(total, done + self.chunk)
            if self.delay:
                time.sleep(self.delay)
            if not self.online:
                raise b.NetworkDown("link lost")
            if progress:
                progress.report(done, total, text)
        return done

    def _approve(self, progress, what):
        if progress:
            progress.waiting_approval(what)
        if self.delay:
            time.sleep(self.delay * 3)
        if self.approval == "deny":
            raise b.ApprovalDenied(what)
        if self.approval == "timeout":
            raise b.ApprovalTimeout(what)

    def _used(self):
        return sum(self._files.values())

    # ------------------------------------------------------------------------------------------------ session
    def state(self):
        return b.ConnState(self.connected and self.online, self.armed, self.host, "netgd (fake)" if self.connected else "")

    def connect(self, host):
        self.calls.append(("connect", host))
        if not self.online:
            raise b.NetworkDown("no answer from %s" % host)
        self.connected, self.host = True, host
        return self.state()

    def probe_host(self, host):
        self.calls.append(("probe", host))
        return self.online

    def folder_title(self, path):
        self.title_calls = getattr(self, "title_calls", [])     # not in `calls`: it runs after every listing
        self.title_calls.append(path)
        self._need_online()
        over = getattr(self, "api_titles", None)
        if over is not None and path in over:
            v = over[path]
            if isinstance(v, Exception):
                raise v
            return v
        return self._titles.get(path)

    def launch(self, host, progress=None):
        self.calls.append(("launch", host))
        if not self.online:
            raise b.LaunchFailed("dc-tool-ip: no answer from %s" % host)
        self._steps(3, progress, "dc-tool-ip")
        return self.connect(host)

    def rearm(self):
        self.calls.append(("rearm",))
        self._need_online()
        self.armed = True
        return self.state()

    def end_session(self):
        self.calls.append(("end_session",))
        self.armed = False
        self.connected = False

    # ------------------------------------------------------------------------------------------------ SD
    def list_sd(self):
        self._need_online()
        with self._lock:
            nodes = {}
            for d in sorted(self._dirs):
                nodes[d] = b.SdEntry(d, True, 0, self._titles.get(d), self._is_protected(d))
            root = []
            for d in sorted(self._dirs):
                parent = d.rsplit("/", 1)[0] if "/" in d else None
                (nodes[parent].children if parent in nodes else root).append(nodes[d])
            for p, size in sorted(self._files.items()):
                e = b.SdEntry(p, False, size, None, self._is_protected(p))
                parent = p.rsplit("/", 1)[0] if "/" in p else None
                (nodes[parent].children if parent in nodes else root).append(e)
            return b.SdListing(root, self.total - self._used(), self.total)

    def _exists(self, path):
        return path in self._files or path in self._dirs

    def rename(self, path, new_name):
        self.calls.append(("rename", path, new_name))
        self._need_armed()
        if self._is_protected(path):
            raise b.ProtectedError(path, path=path)
        if not self._exists(path):
            raise b.NotFound(path)
        parent = path.rsplit("/", 1)[0] if "/" in path else ""
        new = _join(parent, new_name)
        with self._lock:
            for table in (self._files,):
                for k in [k for k in table if k == path or k.startswith(path + "/")]:
                    table[new + k[len(path):]] = table.pop(k)
            for k in [k for k in self._dirs if k == path or k.startswith(path + "/")]:
                self._dirs.discard(k)
                self._dirs.add(new + k[len(path):])
            if path in self._titles:
                self._titles[new] = self._titles.pop(path)

    def delete(self, paths, progress=None):
        self.calls.append(("delete", tuple(paths)))
        self._need_armed()
        for p in paths:
            if self._is_protected(p):
                raise b.ProtectedError(p, path=p)
            if not self._exists(p):
                raise b.NotFound(p)
        with self._lock:
            for p in paths:
                for k in [k for k in self._files if k == p or k.startswith(p + "/")]:
                    del self._files[k]
                for k in [k for k in self._dirs if k == p or k.startswith(p + "/")]:
                    self._dirs.discard(k)
                    self._titles.pop(k, None)

    def mkdir(self, path):
        self.calls.append(("mkdir", path))
        self._need_armed()
        if self._exists(path):
            raise b.Exists(path, path=path)
        self._dirs.add(path)

    def download(self, path, dest_dir, progress=None):
        self.calls.append(("download", path, dest_dir))
        self._need_online()
        if not self._exists(path):
            raise b.NotFound(path)
        items = [(k, v) for k, v in sorted(self._files.items()) if k == path or k.startswith(path + "/")]
        self._steps(sum(v for _k, v in items) or 1, progress, path)
        base = path.rsplit("/", 1)[0] + "/" if "/" in path else ""
        for k, v in items:
            local = os.path.join(dest_dir, *k[len(base):].split("/"))
            os.makedirs(os.path.dirname(local), exist_ok=True)
            with open(local, "wb") as f:
                f.write(b"\0" * min(v, 4096))
        return os.path.join(dest_dir, path.rsplit("/", 1)[-1])

    def verify(self, path, progress=None):
        self.calls.append(("verify", path))
        self._need_online()
        if not self._exists(path):
            raise b.NotFound(path)
        n = sum(v for k, v in self._files.items() if k == path or k.startswith(path + "/"))
        self._steps(n or 1, progress, path)
        return True, "CRC OK"

    def next_free_folder(self):
        n = 1
        while True:
            name = "%02d" % n
            if name not in self._dirs:
                return name
            n += 1

    def _local_files(self, image_path):
        image_path = os.path.abspath(image_path)
        if image_path.lower().endswith(".gdi"):
            d = os.path.dirname(image_path)
            out = [image_path]
            for f in sorted(os.listdir(d)):
                if f.lower().endswith((".bin", ".raw", ".iso")):
                    out.append(os.path.join(d, f))
            return out
        return [image_path]

    def send_image(self, image_path, folder, progress=None, resume=False):
        self.calls.append(("send_image", image_path, folder, resume))
        if not image_path.lower().endswith((".gdi", ".cdi", ".cue", ".ccd", ".mds", ".iso")):
            raise b.BackendError("not a GDI/CDI/CUE image: %s" % image_path)
        files = self._local_files(image_path)
        title = os.path.splitext(os.path.basename(image_path))[0].upper()
        self._send(files, folder, progress, resume, title)

    def install_mgr(self, cdi_path, folder, progress=None):
        self.calls.append(("install_mgr", cdi_path, folder))
        self._need_online()
        if not cdi_path.lower().endswith(".cdi"):
            raise b.BackendError("not a .cdi: %s" % cdi_path)
        tag = folder + "/NETGD-MGR.TAG"
        if tag in self._files:
            return {"folder": folder, "tagged": True, "changed": False}
        self._send([os.path.abspath(cdi_path)], folder, progress, False, "NETGD MANAGER")
        if any(p.startswith(folder + "/") and p != folder + "/" + os.path.basename(cdi_path)
               and not p.lower().endswith("name.txt") for p in self._files):
            raise b.BackendError("not_mgr: %s holds something else" % folder)
        self._approve(progress, "Protect /%s as netgd-mgr's own folder (NETGD-MGR.TAG)?" % folder)
        self._files[tag] = 0
        return {"folder": folder, "tagged": True, "changed": True}

    def send_files(self, paths, folder, progress=None, resume=False):
        self.calls.append(("send_files", tuple(paths), folder, resume))
        self._send([os.path.abspath(p) for p in paths], folder, progress, resume, None)

    def _send(self, files, folder, progress, resume, title):
        self._need_armed()
        if self._is_protected(folder):
            raise b.ProtectedError(folder, path=folder)
        sizes = [(f, os.path.getsize(f)) for f in files]
        total = sum(s for _f, s in sizes)
        if total > self.total - self._used():
            raise b.NoSpace(folder)
        done = self._partial.get(folder, 0) if resume else 0
        if progress:
            progress.report(done, total, folder)
        try:
            while done < total:
                done = min(total, done + self.chunk)
                if self.delay:
                    time.sleep(self.delay)
                if not self.online:
                    raise b.NetworkDown("link lost")
                if not self.armed:
                    raise b.RearmNeeded()
                if progress:
                    progress.report(done, total, folder)
        except b.BackendError:
            self._partial[folder] = max(0, done - self.chunk)
            raise
        self._partial.pop(folder, None)
        self._dirs.add(folder)
        if title:
            self._titles[folder] = title
        for f, s in sizes:
            self._files[folder + "/" + os.path.basename(f)] = s

    # ------------------------------------------------------------------------------------------------ VMU
    def vmu_slots(self):
        self._need_online()
        for v in self.vmu.values():         # a made-up ETag that changes with the files
            v.etag = "%08x" % (zlib.crc32(repr([(f.name, f.blocks) for f in v.files]).encode()) & 0xFFFFFFFF)
        return [self.vmu.get(s, b.VmuSlot(s, False)) for s in b.VMU_SLOTS]

    def vmu_icons(self, slot, etag=None):
        self.calls.append(("vmu_icons", slot, etag))
        self._need_online()
        v = self._slot(slot)
        out = {}
        for f in v.files:
            data = getattr(self, "_vms", {}).get((slot, f.name), b"")
            out[f.name] = vmsicon.parse(data, 0x200 if f.kind == "game" else 0, f.kind == "game")
        return out

    def _slot(self, slot):
        v = self.vmu.get(slot)
        if v is None or not v.present:
            raise b.NotFound("no VMU in %s" % slot)
        return v

    def vmu_backup(self, slot, root, progress=None):
        self.calls.append(("vmu_backup", slot, root))
        self._need_online()
        v = self._slot(slot)
        self._steps(128 * 1024, progress, slot)
        d = os.path.join(root, "vmu_fake%s" % slot)
        os.makedirs(d, exist_ok=True)
        dest_path = os.path.join(d, "%s_%s.bin" % (time.strftime("%Y%m%d_%H%M%S"), slot.lower()))
        n = 1
        while os.path.exists(dest_path):
            n += 1
            dest_path = os.path.join(d, "%s_%s_%d.bin" % (time.strftime("%Y%m%d_%H%M%S"), slot.lower(), n))
        with open(dest_path, "wb") as f:
            names = ",".join("%s:%d:%d" % (x.name, x.blocks, x.copy_protect) for x in v.files).encode("ascii")
            f.write(names.ljust(128 * 1024, b"\0"))
        return dest_path

    def vmu_restore(self, slot, image_path, progress=None):
        self.calls.append(("vmu_restore", slot, image_path))
        self._need_online()
        v = self._slot(slot)
        self._approve(progress, "restore %s" % slot)
        with open(image_path, "rb") as f:
            data = f.read()
        files = []
        head = data.split(b"\0", 1)[0].decode("ascii", "replace")
        for item in filter(None, head.split(",")):
            parts = item.split(":")
            if len(parts) == 3:
                files.append(b.VmuFile(parts[0], int(parts[1]), parts[2] == "1"))
        self._steps(len(data) or 1, progress, slot)
        v.files = files
        v.free_blocks = 200 - sum(x.blocks for x in files)

    def vmu_push(self, slot, file_path, progress=None):
        self.calls.append(("vmu_push", slot, file_path))
        self._need_online()
        v = self._slot(slot)
        size = os.path.getsize(file_path)
        blocks = max(1, -(-size // 512))
        if blocks > v.free_blocks:
            raise b.NoSpace(slot)
        self._approve(progress, "push %s" % os.path.basename(file_path))
        self._steps(size or 1, progress, slot)
        name = os.path.splitext(os.path.basename(file_path))[0].upper()[:12]
        v.files.append(b.VmuFile(name, blocks))
        v.free_blocks -= blocks

    def vmu_delete(self, slot, name, progress=None):
        self.calls.append(("vmu_delete", slot, name))
        self._need_online()
        v = self._slot(slot)
        f = next((x for x in v.files if x.name == name), None)
        if f is None:
            raise b.NotFound(name)
        if f.copy_protect:
            raise b.ProtectedError(name, path=name)
        self._approve(progress, "delete %s" % name)
        v.files.remove(f)
        v.free_blocks += f.blocks


    # ------------------------------------------------------------------------------------------------ firmware update
    def exit_to_dcload(self):
        self.calls.append(("exit_to_dcload",))
        self.connected = False
        return False

    def fw_launcher(self):
        if getattr(self, "_fw_launcher", None) is None:
            self._fw_launcher = FakeOgfLauncher(delay=self.delay)
        return self._fw_launcher


def _frames(kind):
    """32x32 palette-index pictures for the demo saves (simple shapes, 1-3 frames)"""
    def grid(fn):
        return [fn(x, y) for y in range(32) for x in range(32)]
    if kind == "flag":
        return [grid(lambda x, y, k=k: 0 if not (4 <= x < 28 and 6 <= y < 26) else
                     (1 if ((x - 4) // 4 + (y - 6) // 4 + k) % 2 else 2)) for k in (0, 1)]
    if kind == "heart":
        out = []
        for scale in (1.0, 0.85, 0.7):
            def f(x, y, s=scale):
                u, v = (x - 15.5) / (13 * s), (13 - y) / (13 * s)
                inside = (u * u + v * v - 1) ** 3 - u * u * v ** 3 <= 0
                return (3 if u * u + (v - 0.3) ** 2 < 0.05 else 4) if inside else 0
            out.append(grid(f))
        return out
    if kind == "smile":
        def face(wink):
            def f(x, y):
                d = (x - 15.5) ** 2 + (y - 15.5) ** 2
                if d > 14 ** 2:
                    return 0
                if d > 12.5 ** 2:
                    return 1
                if 10 <= y <= 13 and (10 <= x <= 12 or (19 <= x <= 21 and not wink)):
                    return 1
                if wink and y == 12 and 18 <= x <= 22:
                    return 1
                if 19 <= y <= 21 and 9 <= x <= 22 and (y - 19) * 4 >= abs(x - 15.5) - 5:
                    return 1
                return 5
            return grid(f)
        return [face(False), face(True)]
    return [grid(lambda x, y: 0 if not (6 <= x < 26 and 3 <= y < 29) else
                 (1 if x in (6, 25) or y in (3, 28) else (6 if y % 5 == 0 and 9 <= x < 23 else 2)))]


_PALETTE = [0x0000, 0xF000, 0xFFFF, 0xFFCC, 0xFE24, 0xFFD0, 0xF66A] + [0xF000 | (i * 0x111) for i in range(9)]


def demo_vms(kind):
    """a synthetic VMS file with a made-up description and the pictures above"""
    text = {"flag": ("DEMO RACE", "Demo race save (made up)"),
            "heart": ("サンプルRPG", "テスト用のセーブ（架空）"),
            "smile": ("MINI GAME", "Demo mini game (made up)"),
            "memo": ("TEST MEMO", "テストメモ")}[kind]
    return vmsicon.build(text[0], text[1], app_id="NETGD-DEMO", frames=_frames(kind), palette=_PALETTE,
                         speed={"flag": 15, "heart": 6, "smile": 20}.get(kind, 0), data=b"demo" * 64,
                         game=(kind == "smile"))


class FakeOgfRun(object):
    """a scripted dc-tool-ip + netgd-ogfput: the console lines of main_kos.c, one per `delay` seconds"""

    def __init__(self, launcher, lines, on_line):
        self.launcher, self.on_line = launcher, on_line
        self.returncode = None
        self.log = None
        self._stop = threading.Event()
        self.pad = threading.Event()
        self.done = threading.Event()
        self.thread = threading.Thread(target=self._play, args=(lines,), daemon=True)
        self.thread.start()

    def _play(self, lines):
        P = "[netgd-ogfput] "
        try:
            for ln in lines:
                if self._stop.is_set():
                    self.returncode = 1
                    return
                if ln == "<pad>":           # the program waits for A / B on the pad
                    choice = self.launcher.pad
                    if choice is None:
                        while not self.pad.wait(0.05):
                            if self._stop.is_set():
                                self.returncode = 1
                                return
                        choice = self.launcher.pressed
                    else:
                        time.sleep(self.launcher.pad_delay)
                    if choice == "B":
                        self.on_line(P + "not applied: the card holds the new file; the next power-on installs it")
                        self.on_line(P + "Press START to exit.")
                        self.returncode = 0
                        return
                    continue
                if ln.startswith("<exit "):
                    self.returncode = int(ln[6:-1])
                    return
                time.sleep(self.launcher.delay)
                self.on_line(ln)
            self.returncode = 0
        finally:
            self.done.set()

    @property
    def running(self):
        return not self.done.is_set()

    def stop(self):
        self._stop.set()

    def wait(self, timeout=None):
        return self.done.wait(timeout)


class FakeOgfLauncher(object):
    """stands in for netgd.ogfrun.Launcher.  scenario: ok | not_netgd | no_dcload | lost; pad: 'A' / 'B' pressed
    after pad_delay, or None (wait for press())."""

    def __init__(self, delay=0.0, scenario="ok", pad="A", pad_delay=1.5):
        self.delay, self.scenario, self.pad, self.pad_delay = delay, scenario, pad, pad_delay
        self.stale_pids = []
        self.stopped = []
        self.runs = []
        self.pressed = None
        self.current = None

    def find_elf(self):
        return "netgd-ogfput.elf (demo)"

    def find_dc_tool(self):
        return "dc-tool-ip.exe (demo)"

    def stale(self):
        return [(p, "dc-tool-ip.exe") for p in self.stale_pids]

    def check(self, host, ogf_path, elf):
        from netgd import launch
        self.checks = getattr(self, "checks", 0) + 1
        if self.scenario == "no_elf":
            from netgd.ogfrun import OgfRunError
            raise OgfRunError("no_elf", "netgd-ogfput.elf not found: %s" % elf)
        return launch.check_host(host), "dc-tool-ip.exe (demo)", elf

    def stop(self, pid):
        self.stopped.append(pid)
        self.stale_pids = [p for p in self.stale_pids if p != pid]

    def press(self, button="A"):
        self.pressed = button
        if self.current is not None:
            self.current.pad.set()

    def script(self, size=114688, sectors=224):
        P = "[netgd-ogfput] "
        head = ["dc-tool-ip (demo) -t 192.168.10.2 -x netgd-ogfput.elf", "Upload netgd-ogfput.elf ... done",
                "Sending execute command (0x8c010000, 0)...done"]
        if self.scenario == "no_dcload":
            return head[:1] + ["Error: no response from the Dreamcast", "<exit 1>"]
        out = head + [P + "NetGD firmware update over the BBA  v0.1",
                      P + "G1 bus protection: 0 before, 0 now"]
        if self.scenario == "not_netgd":
            return out + [P + "52 00: boot 0x00000000 fw 0x01020304",
                          P + "Drive: not NetGD (a stock GDEMU?): nothing was sent to it",
                          P + "Nothing was written.", P + "Press START to exit.", "<exit 0>"]
        out += [P + "Drive: NetGD (NetGD b4 demo), OGDM 1, features 0x10",
                P + "Card NETGD.OGF: %d bytes in 1 run(s); running app %d bytes" % (size, size - 512),
                P + "File /pc/NETGD.OGF: %d bytes, version 2, CRC 0badc0de" % size,
                P + "Writing NETGD.OGF on the card (header last). Do not power off.",
                P + "invalidating the header"]
        out += [P + "writing %d / %d" % (i, sectors - 1) for i in range(16, sectors - 1, 16)] + \
            [P + "writing %d / %d" % (sectors - 1, sectors - 1)]
        if self.scenario == "lost":
            return out[:-3] + ["<exit 1>"]
        out += [P + "verifying (drive reads back)", P + "writing the header",
                P + "written and verified: %d sectors, CRC 0x0badc0de" % sectors,
                P + "Written and verified by the drive (%d sectors)." % sectors,
                P + "Hold A or START to install now (the drive restarts).",
                P + "B: not now (the next power-on installs it).", "<pad>", P + "applying"]
        out += [P + "waiting for the new firmware %d / 60000" % (i * 1000) for i in range(1, 5)]
        out += [P + "the new firmware answers: length %d, trailer 0x12345678" % (size - 512),
                P + "Installed: the drive runs the new firmware (%d bytes)." % (size - 512),
                P + "Press START to exit."]
        return out

    def run(self, host, ogf_path, elf, on_line, pc_path="/pc/NETGD.OGF", expect=None):
        self.check(host, ogf_path, elf)
        if expect is not None and os.path.isfile(ogf_path):
            from netgd import ogfrun
            folder = ogfrun.stage(ogf_path, pc_path)
            try:
                ogfrun.verify_staged(folder, pc_path, expect)
            finally:
                import shutil
                shutil.rmtree(folder, ignore_errors=True)
        self.runs.append((host, ogf_path, elf))
        size = os.path.getsize(ogf_path) if os.path.isfile(ogf_path) else 114688
        self.current = FakeOgfRun(self, self.script(size, size // 512), on_line)
        return self.current
