"""`Backend` on top of the core package (docs/design/netgd-manager.md §14): netgd.client, netgd.ops, netgd.vmu,
netgd.launch.  Core errors become backend errors (models.error_message turns them into messages).

GUI paths are card-relative without the leading '/' ('02/track01.bin'); the core uses '/02/track01.bin'.
Before any VMU write the whole VMU image is saved into the history folder (spec D10).
"""

import os
import socket

from . import backend as b
from .i18n import tr

try:
    from netgd import client as cl
except ImportError:         # pragma: no cover - the core is part of the same tree
    cl = None


def _core(name):
    """netgd.ops / netgd.vmu / netgd.launch, or None while they are not there"""
    try:
        return __import__("netgd." + name, fromlist=[name])
    except ImportError:
        return None


PROBE_TIMEOUT_S = 2.5     # auto-connect at start: one GET /api/info, no retries
TITLE_TIMEOUT_S = 20.0    # one folder's title: a .gdi read + one sector on the DC


def _clean_title(t):
    """a title from the DC for the tree: printable, one line, at most 128 characters; None when empty"""
    return "".join(ch for ch in t if ch >= " " and ch != "\x7f").strip()[:128] or None


def _abs(path):
    return "/" + path.strip("/")


def _rel(path):
    return path.strip("/")


def map_error(e):
    """core exception -> backend exception (returns e unchanged when it already is one)"""
    if isinstance(e, b.BackendError):
        return e
    if isinstance(e, (socket.timeout, TimeoutError)):
        return b.OpTimeout(str(e))
    if cl is None or not isinstance(e, cl.NetgdError):
        if isinstance(e, ConnectionError):
            return b.NetworkDown(str(e))
        return e
    body = getattr(e, "body", None) or {}
    path = _rel(body.get("path") or "") or ",".join(body.get("names") or [])
    if isinstance(e, cl.ConnectError):
        return b.NetworkDown(str(e))
    if isinstance(e, (cl.Protected, cl.ReadOnly, cl.CopyProtected)):
        return b.ProtectedError(path or str(e), path=path or str(e), reason=body.get("reason") or "")
    if isinstance(e, (cl.RearmNeeded, cl.SessionEnded)):
        return b.RearmNeeded(str(e), reason=body.get("reason") or "")
    if isinstance(e, cl.Denied):
        return b.ApprovalDenied(str(e))
    if isinstance(e, (cl.Expired, cl.ApprovalTimeout)):
        return b.ApprovalTimeout(str(e))
    if isinstance(e, cl.NotFound):
        return b.NotFound(path or str(e))
    if isinstance(e, cl.NoSpace):
        return b.NoSpace(str(e))
    if isinstance(e, cl.Exists):
        return b.Exists(path or str(e), path=path)
    if isinstance(e, cl.Busy):
        return b.Busy(str(e))
    if isinstance(e, cl.JobFailed) and e.code == "timeout":
        return b.OpTimeout(str(e))
    return b.BackendError(str(e))


def _guarded(fn):
    def wrap(*a, **kw):
        try:
            return fn(*a, **kw)
        except Exception as e:      # noqa: BLE001
            m = map_error(e)
            if m is e:
                raise
            raise m from e
    wrap.__name__, wrap.__doc__ = fn.__name__, fn.__doc__
    return wrap


def _bytes_cb(progress, label=""):
    """client/ops progress(done, total[, name]) -> Progress.report"""
    if progress is None:
        return None

    def cb(done, total, name=None):
        progress.report(done, total, name or label)
    return cb


def _job_cb(progress, label=""):
    """client.wait_job progress(job dict) -> Progress.report"""
    if progress is None:
        return None

    def cb(job):
        p = job.get("progress") or {}
        progress.report(int(p.get("done", 0)), int(p.get("total", 0)), label)
    return cb


def _approval_cb(progress):
    if progress is None:
        return None
    return lambda info: progress.waiting_approval((info or {}).get("prompt", ""))


class CoreBackend(b.Backend):
    def __init__(self, host="192.168.10.2", history_dir=None, dc_tool=None, client_factory=None):
        if cl is None:
            raise b.BackendError("netgd.client is missing")
        self.host = host
        self.history_dir = history_dir
        self.dc_tool = dc_tool or None
        self.client_factory = client_factory or (lambda host: cl.NetgdClient(host=host))
        self.client = None
        self._info = {}
        self._icons = {}            # slot -> (etag, {name: VmsInfo}): one VMU image read per changed VMU

    # ------------------------------------------------------------------------------------------------ session
    def _c(self):
        if self.client is None:
            raise b.NetworkDown("not connected")
        return self.client

    def _state_from(self, info):
        self._info = info or {}
        sess = self._info.get("session") or {}
        armed = sess.get("state") in ("armed", "idle")        # idle: the first SD request arms
        fw = (self._info.get("firmware") or {}).get("fwstr") or ""
        app = "%s %s (%s)%s" % (self._info.get("app", "netgd-mgr"), self._info.get("version", ""),
                                self._info.get("mode", "?"), (" / " + fw) if fw else "")
        return b.ConnState(True, armed, self.host, app.strip(), sess.get("state", ""))

    @_guarded
    def state(self):
        return self._state_from(self._c().info())

    @_guarded
    def connect(self, host):
        self.host = host
        self.client = self.client_factory(host)
        return self._state_from(self.client.info())

    def probe_host(self, host):
        try:
            return bool(self.client_factory(host).ping(timeout=PROBE_TIMEOUT_S))
        except Exception:       # noqa: BLE001 - anything but an answer is "nothing there"
            return False

    @_guarded
    def launch(self, host, progress=None):
        launch = _core("launch")
        if launch is None:
            raise b.LaunchFailed("netgd.launch is not available yet")
        if progress:
            progress.report(0, 2, "dc-tool-ip")
        try:
            kw = {"wait_s": 20}
            if self.dc_tool:
                kw["dc_tool"] = self.dc_tool
            launch.start(host, **kw)
        except Exception as e:      # noqa: BLE001
            m = map_error(e)
            if isinstance(m, b.BackendError) and not isinstance(m, b.LaunchFailed):
                raise m from e
            raise b.LaunchFailed(str(e)) from e
        if progress:
            progress.report(1, 2, "dc-tool-ip")
        st = self.connect(host)
        if progress:
            progress.report(2, 2, "dc-tool-ip")
        return st

    @_guarded
    def rearm(self):
        r = self._c().session_arm()
        return self._state_from(dict(self._info, session=(r or {}).get("session") or {"state": "armed"}))

    @_guarded
    def end_session(self):
        if self.client is not None:
            self.client.session_end(abort=True)

    # ------------------------------------------------------------------------------------------------ SD
    def _entry(self, parent, e):
        path = parent + "/" + e["name"] if parent else e["name"]
        return b.SdEntry(path, e.get("type") == "dir", int(e.get("size") or 0), None, bool(e.get("protected")))

    def _title(self, c, folder, files):
        """name.txt (what the menu shows) if it is in the folder"""
        for f in files:
            if not f.is_dir and f.name.lower() == "name.txt" and 0 < f.size <= 256:
                try:
                    data, _size = c.read_range(_abs(f.path), 0, f.size)
                except cl.NetgdError:
                    return None
                text = data.decode("latin-1", "replace").strip().splitlines()
                return text[0].strip() if text else None
        return None

    @_guarded
    def list_sd(self):
        c = self._c()
        root = []
        for e in c.ls("/", classify=True):
            ent = self._entry("", e)
            if ent.is_dir:
                ent.children = [self._entry(ent.path, x) for x in c.ls(_abs(ent.path))]
                api_title = e.get("title")     # the game title from IP.BIN, when netgd-mgr reports it
                if isinstance(api_title, str) and api_title.strip():
                    ent.title = _clean_title(api_title)
                elif ent.name.isdigit():
                    ent.title = self._title(c, ent.path, ent.children)
                if e.get("class") == "partial" and not ent.title:
                    ent.title = "(partial)"
            root.append(ent)
        fs = c.statfs()
        return b.SdListing(root, int(fs.get("free_bytes") or 0), int(fs.get("total_bytes") or 0))

    @_guarded
    def folder_title(self, path):
        t = self._c().sd_title(_abs(path), timeout=TITLE_TIMEOUT_S, retry=False).get("title")
        if not isinstance(t, str):
            return None
        return _clean_title(t)

    @_guarded
    def rename(self, path, new_name):
        parent = path.rsplit("/", 1)[0] if "/" in path else ""
        self._c().rename(_abs(path), _abs(parent + "/" + new_name if parent else new_name))

    @_guarded
    def delete(self, paths, progress=None):
        c = self._c()
        for i, p in enumerate(paths):
            if progress:
                progress.report(i, len(paths), p)
            c.delete(_abs(p), recursive=True, on_approval=_approval_cb(progress))
        if progress:
            progress.report(len(paths), len(paths), "")

    @_guarded
    def mkdir(self, path):
        self._c().mkdir(_abs(path))

    def _walk(self, c, path):
        """[(remote file path, size)] under a folder"""
        out = []
        for e in c.ls(_abs(path)):
            p = path + "/" + e["name"]
            if e.get("type") == "dir":
                out.extend(self._walk(c, p))
            else:
                out.append((p, int(e.get("size") or 0)))
        return out

    @_guarded
    def download(self, path, dest_dir, progress=None):
        c = self._c()
        st = c.stat(_abs(path))
        base = path.rsplit("/", 1)[0] + "/" if "/" in path else ""
        files = self._walk(c, path) if st.get("type") == "dir" else [(path, int(st.get("size") or 0))]
        total = sum(s for _p, s in files) or 1
        done = [0]
        for p, size in files:
            local = os.path.join(dest_dir, *p[len(base):].split("/"))
            os.makedirs(os.path.dirname(local), exist_ok=True)
            start = done[0]

            def cb(d, _t, start=start, p=p):
                if progress:
                    progress.report(start + d, total, p)
            tmp = local + ".part"
            try:
                c.get_file(_abs(p), tmp, cb)
                os.replace(tmp, local)
            finally:
                if os.path.exists(tmp):
                    os.remove(tmp)
            done[0] = start + size
        return os.path.join(dest_dir, path.rsplit("/", 1)[-1])

    @_guarded
    def verify(self, path, progress=None):
        r = self._c().verify(_abs(path), progress=_job_cb(progress, path))
        if "files" in r:
            bad = [str(f.get("name")) for f in r.get("files", []) if not f.get("ok")]
            if bad:
                return False, tr("sd.verify.files_bad", n=len(r["files"]), names=", ".join(bad))
            return bool(r.get("ok")), tr("sd.verify.files_ok", n=len(r["files"]))
        return (r.get("ok") is not False), tr("sd.verify.file", size=r.get("size"), crc=r.get("crc32"))

    @_guarded
    def next_free_folder(self):
        used = set()
        for e in self._c().ls("/"):
            if e.get("type") == "dir" and e["name"].isdigit():
                used.add(int(e["name"]))
        n = 2                                      # 01 is the menu
        while n in used:
            n += 1
        return "%02d" % n

    def _stop_running_job(self):
        try:
            job = (self.client.info() or {}).get("busy")
            if job:
                self.client.cancel_job(job)
        except Exception:       # noqa: BLE001 - best effort; the DC stops at its next checkpoint anyway
            pass

    @_guarded
    def send_image(self, image_path, folder, progress=None, resume=False):
        ops = _core("ops")
        if ops is None:
            raise b.BackendError("netgd.ops is not available")
        kw = {"slot": int(folder)} if folder.isdigit() else {"slot": None, "name": folder}
        try:
            return ops.send_image(self._c(), image_path, mode="resume", progress=_bytes_cb(progress, folder), **kw)
        except b.Cancelled:
            self._stop_running_job()
            raise

    @_guarded
    def install_mgr(self, cdi_path, folder, progress=None):
        ops = _core("ops")
        if ops is None:
            raise b.BackendError("netgd.ops is not available")
        kw = {"slot": int(folder)} if folder.isdigit() else {"slot": None, "name": folder}
        try:
            r = ops.install_mgr(self._c(), cdi_path, on_approval=_approval_cb(progress),
                                progress=_bytes_cb(progress, folder), **kw)
        except cl.Conflict as e:
            body = e.body or {}
            if e.code != "not_mgr":
                raise
            raise b.BackendError(tr("mgr.not_mgr", folder=_rel(body.get("path") or folder),
                                    why=body.get("why") or "")) from e
        return {"folder": _rel(r["folder"]), "tagged": r["tagged"], "changed": r["changed"]}

    @_guarded
    def send_files(self, paths, folder, progress=None, resume=False):
        c = self._c()
        c.mkdir(_abs(folder), parents=True)
        total = sum(os.path.getsize(p) for p in paths) or 1
        start = 0
        if not resume:
            self._sent = set()
        sent = getattr(self, "_sent", set())
        for p in paths:
            size = os.path.getsize(p)
            target = _abs(folder + "/" + os.path.basename(p))
            key = (os.path.abspath(p), target.lower(), size, os.stat(p).st_mtime_ns)
            # Resume skips only what this send has already written.  "A file of that size is there" is not
            # enough: the file being replaced can have the same size (a save, a patched track).
            if resume and key in sent:
                start += size
                continue

            def cb(d, _t, start=start, p=p):
                if progress:
                    progress.report(start + d, total, os.path.basename(p))
            c.put_file(p, target, overwrite=True, progress=cb, on_approval=_approval_cb(progress))
            sent.add(key)
            self._sent = sent
            start += size

    # ------------------------------------------------------------------------------------------------ VMU
    @_guarded
    def vmu_slots(self):
        c = self._c()
        out = []
        by = {(s.get("slot") or "").upper(): s for s in c.vmu_slots()}
        for slot in b.VMU_SLOTS:
            s = by.get(slot, {})
            if not s.get("present"):
                out.append(b.VmuSlot(slot, False))
                continue
            files = []
            free = int(s.get("free") or 0)
            if s.get("readable", True):
                lst = c.vmu_list(slot.lower())
                free = int(lst.get("free", free))
                for f in lst.get("files", []):
                    files.append(b.VmuFile(f.get("name", "?"), int(f.get("blocks") or 0), bool(f.get("protected")),
                                           f.get("type", "data"), f.get("desc", "")))
            out.append(b.VmuSlot(slot, True, free, files, (lst.get("etag") if s.get("readable", True) else None)
                                 or s.get("etag")))
        return out

    def _vmu(self):
        vmu = _core("vmu")
        if vmu is None:
            raise b.BackendError("netgd.vmu is not available")
        return vmu

    def _root(self):
        return self.history_dir or None             # None: netgd.vmu's default folder

    @_guarded
    def vmu_backup(self, slot, root, progress=None):
        if progress:
            progress.report(0, 1, slot)
        path, _etag, _written = self._vmu().backup_one(self._c(), slot.lower(), root or self._root())
        if progress:
            progress.report(1, 1, slot)
        return path

    # every write below saves the VMU image first (spec D10) inside netgd.vmu, then waits for A on the DC
    @_guarded
    def vmu_restore(self, slot, image_path, progress=None):
        try:
            return self._vmu().restore(self._c(), slot.lower(), image_path, self._root(), _approval_cb(progress))
        except ValueError as e:
            raise b.BackendError(str(e)) from e

    @_guarded
    def vmu_push(self, slot, file_path, progress=None):
        try:
            return self._vmu().push_file(self._c(), slot.lower(), file_path, root=self._root(),
                                         on_approval=_approval_cb(progress))
        except ValueError as e:
            raise b.BackendError(str(e)) from e

    @_guarded
    def vmu_delete(self, slot, name, progress=None):
        return self._vmu().remove(self._c(), slot.lower(), name, self._root(), _approval_cb(progress))

    # ------------------------------------------------------------------------------------------------ firmware update
    @_guarded
    def exit_to_dcload(self):
        """POST /api/session/end {abort, exit}: netgd-mgr leaves the session and (under dcload) returns to
        dcload-ip; its dc-tool-ip then ends.  -> reset_required"""
        if self.client is None:
            return False
        try:
            r = self.client.session_end(abort=True, exit=True) or {}
        finally:
            self.client = None
        return bool(r.get("reset_required"))

    def fw_launcher(self):
        from netgd import launch, ogfrun
        return ogfrun.Launcher(dc_tool=self.dc_tool, log_dir=os.path.join(launch.state_dir(), "logs"))

    # ------------------------------------------------------------------------------------------------ VMU icons
    @_guarded
    def vmu_icons(self, slot, etag=None):
        """GET /api/vmu/<slot>/image once (128 KiB; netgd-mgr has no partial file read) and take the VMS headers
        of every file from it; cached by the image's ETag"""
        from netgd import vmsicon
        key = slot.upper()
        got = self._icons.get(key)
        if got is not None and etag and got[0] == etag:
            return got[1]
        data, et = self._c().vmu_image(slot.lower())
        infos = vmsicon.from_image(data)
        self._icons[key] = (et or etag, infos)
        return infos
