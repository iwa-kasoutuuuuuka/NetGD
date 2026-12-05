"""An in-memory Dreamcast for the GUI's tests and for `python -m netgd.gui --demo` (no network, no hardware).

Knobs (attributes) let tests drive the unhappy paths: `online`, `armed`, `approval` ('approve' | 'deny' |
'timeout'), `delay` (seconds per progress step), `chunk` (bytes per progress step).
"""

import os
import threading
import time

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
        self._mk("02", "CRAZY TAXI", {"disc.gdi": 100, "track01.bin": 1199520, "track02.raw": 1764000,
                                       "track03.bin": 1185760000, "name.txt": 11})
        self._mk("03", "SOUL CALIBUR", {"disc.cdi": 734003200, "name.txt": 13})
        self._files["GDEMU.ini"] = 412
        self._files["netgd.bit"] = 368011
        self.vmu["A1"] = b.VmuSlot("A1", True, 148, [
            b.VmuFile("CRAZYTAXI", 7, False, "data", "CRAZY TAXI save"),
            b.VmuFile("SOULCALIB", 22, False, "data", "SOUL CALIBUR"),
            b.VmuFile("CHAOGARDEN", 50, True, "game", "Chao Adventure"),
        ])
        self.vmu["B1"] = b.VmuSlot("B1", True, 200, [])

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
        if not image_path.lower().endswith((".gdi", ".cdi", ".cue")):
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
        return [self.vmu.get(s, b.VmuSlot(s, False)) for s in b.VMU_SLOTS]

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

