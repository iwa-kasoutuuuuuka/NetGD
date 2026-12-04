"""The NetGD MCP tools as plain synchronous functions (`NetgdTools`).  mcp_server.py registers them with FastMCP;
the tests call them directly.

Safety rules carried by every destructive tool (sd_rename, sd_delete, sd_put, vmu_restore, vmu_push_file,
vmu_delete_file, and sd_send_image with mode=overwrite):
- Without confirm=true the tool changes nothing and returns a dry-run preview that includes `expect`.
- With confirm=true the tool also needs `expect`: the exact SD path list from the preview, or the VMU etag.  The
  tool recomputes it and refuses (`expect_mismatch` / `etag_mismatch`) if the card or VMU changed meanwhile.
  For VMU writes the etag also goes to the Dreamcast as If-Match, so the DC re-checks it after the A press.
- PC files only inside NETGD_MCP_ROOTS (paths.PcRoots).  The DC's guard (netgd.paths + /api/info `guard`) is
  checked before anything is sent.
- Before every VMU write the current VMU image is saved on the PC (design D10), in NETGD_MCP_VMU_BACKUP or
  <first root>/netgd-vmu-backup.
- Operations the Dreamcast must approve (VMU writes, deleting > 64 files, GDEMU.ini with force) wait up to
  approval_wait_s (60 s, the DC's own timeout) and otherwise return {"status": "pending_approval", "event_id"};
  vmu_event_status / job_status poll it.
"""

from __future__ import annotations

import os
import threading
import time
import zlib
from typing import Any, Callable, Dict, List, Optional, Sequence

from .backend import Backend, BackendError
from .jobs import Job, JobManager
from .paths import PathError, PcRoots, check_change, norm_sd, sd_parent

Tick = Optional[Callable[[Job], None]]

VMU_SLOTS = tuple("%s%d" % (p, u) for p in "ABCD" for u in (1, 2))
VMU_IMAGE_BYTES = 128 * 1024
APPROVAL_WAIT_S = 60.0
TICK_S = 0.5
ENV_VMU_BACKUP = "NETGD_MCP_VMU_BACKUP"


class ToolError(Exception):
    def __init__(self, code: str, message: str, **detail: Any):
        super().__init__("%s: %s" % (code, message))
        self.code = code
        self.message = message
        self.detail = detail


def _wrap(e: Exception) -> ToolError:
    if isinstance(e, ToolError):
        return e
    if isinstance(e, PathError):
        return ToolError(e.code, e.message)
    if isinstance(e, BackendError):
        return ToolError(e.code, e.message, **e.info)
    return ToolError("internal", "%s: %s" % (type(e).__name__, e))


def _norm_slot(slot: str) -> str:
    s = (slot or "").strip().upper().replace("-", "")
    if s not in VMU_SLOTS:
        raise ToolError("bad_param", "VMU slot must be A1..D2 (port letter + unit), got %r" % (slot,))
    return s


def _crc_file(path: str) -> int:
    crc = 0
    with open(path, "rb") as f:
        while True:
            b = f.read(1 << 20)
            if not b:
                return crc & 0xFFFFFFFF
            crc = zlib.crc32(b, crc)


def _write_pc(path: str, data: bytes) -> None:
    tmp = path + ".netgd-tmp"
    with open(tmp, "wb") as f:
        f.write(data)
    os.replace(tmp, path)


def _etag(v: Any) -> str:
    return str(v or "").strip().strip('"').lower()


def _dci_name(data: bytes) -> str:
    return data[4:16].split(b"\0", 1)[0].decode("ascii", "replace").rstrip()


class NetgdTools(object):
    def __init__(self, backend: Backend, roots: PcRoots, approval_wait_s: float = APPROVAL_WAIT_S,
                 tick_s: float = TICK_S, vmu_backup_dir: Optional[str] = None):
        self.b = backend
        self.roots = roots
        self.approval_wait_s = approval_wait_s
        self.tick_s = tick_s
        self.vmu_backup_dir = vmu_backup_dir or os.environ.get(ENV_VMU_BACKUP) or (
            os.path.join(roots.roots[0], "netgd-vmu-backup") if roots.roots else None)
        self.busy_wait_s = 2.0
        self._link = threading.Lock()
        self.jobs = JobManager(self._link)

    # --- helpers ----------------------------------------------------------------------------------------------

    def _call(self, fn, *a, **kw):
        """A short call on the DC link (refused while a job holds it)."""
        if not self._link.acquire(timeout=self.busy_wait_s):
            raise ToolError("busy", "a NetGD job is running: %s (poll job_status)"
                            % ", ".join(j.id for j in self.jobs.running()))
        try:
            return fn(*a, **kw)
        except Exception as e:
            raise _wrap(e)
        finally:
            self._link.release()

    def _guard(self) -> Dict[str, Any]:
        try:
            return self._call(self.b.guard) or {}
        except ToolError as e:
            if e.code in ("busy",):
                raise
            return {}

    def _check(self, path: str, action: str, force: bool = False, guard=None) -> bool:
        try:
            return check_change(path, action, self._guard() if guard is None else guard, force)
        except PathError as e:
            raise _wrap(e)

    def _pc_in(self, path: str) -> str:
        try:
            return self.roots.check(path, must_exist=True)
        except PathError as e:
            raise _wrap(e)

    def _pc_out(self, path: str, overwrite: bool) -> str:
        try:
            return self.roots.check_output(path, overwrite)
        except PathError as e:
            raise _wrap(e)

    @staticmethod
    def _sd(path: str) -> str:
        try:
            return norm_sd(path)
        except PathError as e:
            raise _wrap(e)

    def _stat(self, path: str) -> Optional[Dict[str, Any]]:
        return self._call(self.b.sd_stat, path)

    def _check_expect(self, expect, actual: List[str]) -> None:
        if expect is None:
            raise ToolError("expect_required", "confirm=true needs expect = the path list from the dry-run preview",
                            actual=actual)
        if isinstance(expect, str):
            expect = [expect]
        want = sorted({self._sd(p) for p in expect}, key=str.lower)
        if [p.lower() for p in want] != sorted((p.lower() for p in actual)):
            raise ToolError("expect_mismatch", "the card changed since the preview (or expect is wrong); nothing "
                                               "was done. Run the tool again without confirm (内容が変わりました)",
                            expected=want, actual=actual)

    def _start(self, kind: str, summary: Dict[str, Any], fn, wait_s: float, tick: Tick, prefix: str = "job") -> Job:
        try:
            job = self.jobs.start(kind, summary, fn, prefix=prefix)
        except BackendError as e:
            raise _wrap(e)
        self._wait(job, wait_s, tick)
        return job

    def _wait(self, job: Job, wait_s: float, tick: Tick) -> None:
        deadline = time.monotonic() + max(0.0, float(wait_s or 0))
        while not job.finished_flag:
            left = deadline - time.monotonic()
            if left <= 0:
                break
            job.wait(min(self.tick_s, left))
            if tick is not None:
                tick(job)
        if tick is not None and job.finished_flag:
            tick(job)

    @staticmethod
    def _status(job: Job) -> Dict[str, Any]:
        d = job.to_dict()
        d["event_id"] = job.id
        if job.state == "running":
            if job.approval is not None:
                d["status"] = "pending_approval"
                d["next"] = ("ask the user to press A on the Dreamcast pad (B rejects; %s s), then poll "
                             "vmu_event_status(event_id=%r) (Dreamcast で A ボタンを押して許可)"
                             % (job.approval.get("expires_s", 60), job.id))
            else:
                d["status"] = "running"
                d["next"] = "poll job_status(job_id=%r, wait_s=30)" % job.id
        elif job.state == "done":
            d["status"] = "done"
        else:
            code = (job.error or {}).get("code")
            d["status"] = code if code in ("denied", "expired") else "failed"
        return d

    def _op(self, kind: str, summary: Dict[str, Any], fn, wait_s: Optional[float], tick: Tick) -> Dict[str, Any]:
        """Run a change that the Dreamcast may have to approve, as a job; raise if it failed."""
        job = self._start(kind, summary, fn, self.approval_wait_s if wait_s is None else wait_s, tick, prefix="op")
        if job.state == "failed":
            err = dict(job.error or {})
            raise ToolError(err.pop("code", "failed"), err.pop("message", "failed"), event_id=job.id, **err)
        return self._status(job)

    # --- connection -------------------------------------------------------------------------------------------

    def netgd_status(self) -> Dict[str, Any]:
        out: Dict[str, Any] = {"pc_roots": self.roots.describe(), "vmu_backup_dir": self.vmu_backup_dir}
        jobs = self.jobs.all()
        if jobs:
            out["jobs"] = [self._status(j) for j in jobs[-8:]]
        if self.jobs.running():
            out["busy"] = True
            out["note"] = "a job holds the DC link; the DC is queried again when it ends"
            return out
        out.update(self._call(self.b.status) or {})
        return out

    def netgd_start(self, host: Optional[str] = None, timeout_s: float = 60.0) -> Dict[str, Any]:
        return self._call(self.b.start, host, timeout_s)

    def session_end(self, abort: bool = False) -> Dict[str, Any]:
        return self._call(self.b.session_end, abort) or {}

    def job_status(self, job_id: str, wait_s: float = 0.0, tick: Tick = None) -> Dict[str, Any]:
        try:
            job = self.jobs.get(job_id)
        except BackendError as e:
            raise _wrap(e)
        self._wait(job, min(float(wait_s or 0), 600.0), tick)
        return self._status(job)

    def vmu_event_status(self, event_id: str, wait_s: float = 0.0, tick: Tick = None) -> Dict[str, Any]:
        return self.job_status(event_id, min(float(wait_s or 0), self.approval_wait_s), tick)

    # --- SD: read ---------------------------------------------------------------------------------------------

    def sd_list(self, path: str = "/") -> Dict[str, Any]:
        p = self._sd(path)
        entries = self._call(self.b.sd_list, p)
        return {"path": p, "count": len(entries), "entries": entries}

    def sd_stat(self, path: str) -> Dict[str, Any]:
        p = self._sd(path)
        st = self._stat(p)
        return dict(st, exists=True) if st else {"path": p, "exists": False}

    def sd_statfs(self, exact: bool = False) -> Dict[str, Any]:
        return self._call(self.b.sd_statfs, exact)

    def sd_get(self, path: str, local_path: str, overwrite: bool = False, wait_s: float = 600.0,
               tick: Tick = None) -> Dict[str, Any]:
        p = self._sd(path)
        dst = self._pc_out(local_path, overwrite)
        st = self._stat(p)
        if not st:
            raise ToolError("not_found", "SD file not found: %s" % p)
        if st.get("type") == "dir":
            raise ToolError("is_a_dir", "SD path is a folder: %s" % p)
        job = self._start("sd_get", {"path": p, "local_path": dst, "bytes": st.get("size")},
                          lambda j: self.b.sd_get(p, dst, progress=j.progress), wait_s, tick)
        return self._job_or_raise(job)

    def _job_or_raise(self, job: Job) -> Dict[str, Any]:
        if job.state == "failed":
            err = dict(job.error or {})
            raise ToolError(err.pop("code", "failed"), err.pop("message", "failed"), job_id=job.id, **err)
        return self._status(job)

    def sd_verify(self, path: str, local_path: Optional[str] = None, wait_s: float = 300.0,
                  tick: Tick = None) -> Dict[str, Any]:
        p = self._sd(path)
        crc = None
        if local_path:
            src = self._pc_in(local_path)
            crc = "%08X" % _crc_file(src)
        job = self._start("sd_verify", {"path": p, "pc_crc32": crc},
                          lambda j: self.b.sd_verify(p, crc32=crc, progress=j.progress), wait_s, tick)
        return self._job_or_raise(job)

    # --- SD: write --------------------------------------------------------------------------------------------

    def sd_mkdir(self, path: str, parents: bool = False) -> Dict[str, Any]:
        p = self._sd(path)
        self._check(p, "mkdir")
        return self._call(self.b.sd_mkdir, p, parents) or {"path": p}

    def sd_rename(self, src: str, dst: str, confirm: bool = False, expect: Optional[List[str]] = None,
                  tick: Tick = None) -> Dict[str, Any]:
        s, d = self._sd(src), self._sd(dst)
        g = self._guard()
        self._check(s, "rename", guard=g)
        self._check(d, "rename", guard=g)
        st = self._stat(s)
        if not st:
            raise ToolError("not_found", "SD path not found: %s" % s)
        if self._stat(d):
            raise ToolError("exists", "destination exists: %s" % d)
        if not self._stat(sd_parent(d)):
            raise ToolError("not_found", "destination folder does not exist: %s" % sd_parent(d))
        if d.lower().startswith(s.lower() + "/"):
            raise ToolError("bad_path", "cannot move a folder into itself")
        actual = sorted([s, d], key=str.lower)
        if not confirm:
            return {"dry_run": True, "action": "rename", "from": s, "to": d, "type": st.get("type"),
                    "expect": actual,
                    "next": "show this to the user; after their OK call sd_rename again with confirm=true and "
                            "expect=%s (ユーザーの了承後に実行)" % actual}
        self._check_expect(expect, actual)
        return self._op("sd_rename", {"from": s, "to": d},
                        lambda j: self.b.sd_rename(s, d, on_approval=j.on_approval), None, tick)

    def _delete_set(self, p: str, recursive: bool):
        st = self._stat(p)
        if not st:
            raise ToolError("not_found", "SD path not found: %s" % p)
        if st.get("type") != "dir":
            return [p], int(st.get("size") or 0), 1, False
        paths, total, files, stack = [p], 0, 0, [p]
        while stack:
            folder = stack.pop()
            for e in self._call(self.b.sd_list, folder):
                ep = self._sd(e.get("path") or (folder.rstrip("/") + "/" + e["name"]))
                paths.append(ep)
                if e.get("type") == "dir":
                    stack.append(ep)
                else:
                    files += 1
                    total += int(e.get("size") or 0)
        if len(paths) > 1 and not recursive:
            raise ToolError("not_empty", "folder is not empty: %s (pass recursive=true)" % p,
                            files=len(paths) - 1)
        return sorted(paths, key=str.lower), total, files, True

    def sd_delete(self, path: str, recursive: bool = False, confirm: bool = False,
                  expect: Optional[List[str]] = None, tick: Tick = None) -> Dict[str, Any]:
        p = self._sd(path)
        self._check(p, "delete")
        paths, total, files, is_dir = self._delete_set(p, recursive)
        if not confirm:
            d = {"dry_run": True, "action": "delete", "path": p, "is_dir": is_dir, "will_delete": paths,
                 "count": len(paths), "files": files, "bytes": total, "expect": paths,
                 "next": "show this list to the user; after their OK call sd_delete again with confirm=true and "
                         "expect=<will_delete> (ユーザーの了承後に削除)"}
            if len(paths) - 1 > 64:
                d["approval"] = "more than 64 entries: the Dreamcast will also ask for the A button"
            return d
        self._check_expect(expect, paths)
        return self._op("sd_delete", {"path": p, "count": len(paths)},
                        lambda j: self.b.sd_delete(p, recursive=recursive, on_approval=j.on_approval), None, tick)

    def sd_put(self, local_path: str, path: str, overwrite: bool = False, force: bool = False,
               confirm: bool = False, expect: Optional[List[str]] = None, wait_s: float = 600.0,
               tick: Tick = None) -> Dict[str, Any]:
        src = self._pc_in(local_path)
        p = self._sd(path)
        needs_a = self._check(p, "write", force=force)
        st = self._stat(p)
        if st and st.get("type") == "dir":
            raise ToolError("is_a_dir", "SD path is a folder; give the full file path: %s" % p)
        if st and not overwrite:
            raise ToolError("exists", "SD file exists (pass overwrite=true to replace it): %s" % p)
        if not self._stat(sd_parent(p)):
            raise ToolError("not_found", "SD folder does not exist: %s (sd_mkdir first)" % sd_parent(p))
        size = os.path.getsize(src)
        actual = [p]
        if not confirm:
            d = {"dry_run": True, "action": "put", "local_path": src, "path": p, "bytes": size,
                 "overwrites": bool(st), "old_size": st.get("size") if st else None, "expect": actual,
                 "next": "show this to the user; after their OK call sd_put again with confirm=true and "
                         "expect=%s (ユーザーの了承後に書き込み)" % actual}
            if needs_a:
                d["approval"] = "read-only file: the Dreamcast will ask for the A button"
            return d
        self._check_expect(expect, actual)
        return self._op("sd_put", {"path": p, "local_path": src, "bytes": size},
                        lambda j: self.b.sd_put(src, p, overwrite=overwrite, force=force, progress=j.progress,
                                                on_approval=j.on_approval), wait_s, tick)

    def sd_send_image(self, image_path: str, slot: Optional[int] = None, name: Optional[str] = None,
                      mode: str = "resume", confirm: bool = False, expect: Optional[List[str]] = None,
                      wait_s: float = 30.0, tick: Tick = None) -> Dict[str, Any]:
        src = self._pc_in(image_path)
        if not src.lower().endswith((".gdi", ".cdi")):
            raise ToolError("bad_param", "image must be a .gdi or .cdi file: %s" % image_path)
        if mode not in ("new", "resume", "overwrite"):
            raise ToolError("bad_param", "mode must be new, resume or overwrite")
        folder = None
        if slot is not None:
            slot = int(slot)
            if not 1 <= slot <= 9999:
                raise ToolError("bad_param", "slot must be 1..9999")
            folder = "/%02d" % slot
            self._check(folder, "write")
        if mode == "overwrite":
            if folder is None:
                raise ToolError("bad_param", "mode=overwrite needs an explicit slot (the folder that is replaced)")
            st = self._stat(folder)
            if st:
                actual = [folder]
                if not confirm:
                    contents = [e.get("name") for e in self._call(self.b.sd_list, folder)]
                    return {"dry_run": True, "action": "send_image (overwrite)", "image": src, "folder": folder,
                            "replaces": contents, "expect": actual,
                            "next": "show this to the user; after their OK call sd_send_image again with "
                                    "confirm=true and expect=%s" % actual}
                self._check_expect(expect, actual)
        job = self._start("sd_send_image", {"image": src, "folder": folder, "mode": mode},
                          lambda j: self.b.sd_send_image(src, slot="auto" if slot is None else slot, name=name,
                                                         mode=mode, progress=j.progress),
                          wait_s, tick)
        return self._job_or_raise(job)

    # --- VMU --------------------------------------------------------------------------------------------------

    def vmu_slots(self) -> Dict[str, Any]:
        slots = self._call(self.b.vmu_slots) or []
        for s in slots:
            if s.get("slot"):
                s["slot"] = str(s["slot"]).upper()
        return {"slots": slots}

    def _vmu_list(self, s: str) -> Dict[str, Any]:
        d = dict(self._call(self.b.vmu_list, s) or {})
        d["slot"] = s
        d["etag"] = _etag(d.get("etag"))
        return d

    def vmu_list(self, slot: str) -> Dict[str, Any]:
        return self._vmu_list(_norm_slot(slot))

    def vmu_backup(self, slot: str, local_path: str, overwrite: bool = False) -> Dict[str, Any]:
        s = _norm_slot(slot)
        dst = self._pc_out(local_path, overwrite)
        data = self._call(self.b.vmu_image, s)
        _write_pc(dst, data)
        return {"slot": s, "local_path": dst, "bytes": len(data), "etag": "%08x" % (zlib.crc32(data) & 0xFFFFFFFF)}

    def vmu_pull_file(self, slot: str, name: str, local_path: str, fmt: str = "dci",
                      overwrite: bool = False) -> Dict[str, Any]:
        s = _norm_slot(slot)
        if fmt not in ("dci", "raw"):
            raise ToolError("bad_param", "fmt must be dci or raw")
        dst = self._pc_out(local_path, overwrite)
        self._vmu_find(self._vmu_list(s), name)
        data = self._call(self.b.vmu_file, s, name, fmt)
        _write_pc(dst, data)
        return {"slot": s, "name": name, "fmt": fmt, "local_path": dst, "bytes": len(data)}

    @staticmethod
    def _vmu_find(listing: Dict[str, Any], name: str) -> Dict[str, Any]:
        for f in listing.get("files", []):
            if f.get("name") == name:
                return f
        raise ToolError("not_found", "no file %r on VMU %s" % (name, listing.get("slot")))

    def _vmu_confirm(self, s: str, expect, listing: Dict[str, Any]) -> str:
        """Check expect against the VMU now, then save the VMU image on the PC (design D10).  Returns the etag."""
        etag = listing.get("etag")
        if expect is None:
            raise ToolError("expect_required", "confirm=true needs expect = the VMU etag from the dry-run preview",
                            etag=etag)
        if _etag(expect) != etag:
            raise ToolError("etag_mismatch", "VMU %s changed since the preview (etag %s, now %s); nothing was done. "
                                             "Run the tool again without confirm (VMU の内容が変わりました)"
                            % (s, _etag(expect), etag), etag=etag)
        if not self.vmu_backup_dir:
            raise ToolError("outside_roots", "VMU writes need a backup folder first: set NETGD_MCP_ROOTS "
                                             "(or %s)" % ENV_VMU_BACKUP)
        try:
            bdir = self.roots.check(self.vmu_backup_dir)
            os.makedirs(bdir, exist_ok=True)
        except PathError as e:
            raise _wrap(e)
        except OSError as e:
            raise ToolError("io_error", "cannot create the VMU backup folder: %s" % e)
        data = self._call(self.b.vmu_image, s)
        got = "%08x" % (zlib.crc32(data) & 0xFFFFFFFF)
        if got != etag:
            raise ToolError("etag_mismatch", "VMU %s changed while saving the backup; nothing was done" % s, etag=got)
        path = os.path.join(bdir, "%s-%s-%s.bin" % (s, time.strftime("%Y%m%d-%H%M%S"), etag))
        _write_pc(path, data)
        return path

    def vmu_restore(self, slot: str, local_path: str, confirm: bool = False, expect: Optional[str] = None,
                    tick: Tick = None) -> Dict[str, Any]:
        s = _norm_slot(slot)
        src = self._pc_in(local_path)
        size = os.path.getsize(src)
        if size != VMU_IMAGE_BYTES:
            raise ToolError("bad_param", "a VMU image is 131072 bytes; %s is %d" % (src, size))
        listing = self._vmu_list(s)
        if not confirm:
            return {"dry_run": True, "action": "vmu_restore", "slot": s, "local_path": src,
                    "replaces_files": [f.get("name") for f in listing.get("files", [])],
                    "expect": listing.get("etag"),
                    "next": "show this to the user; after their OK call vmu_restore again with confirm=true and "
                            "expect=<etag>. The current VMU is saved on the PC first; the Dreamcast asks for A "
                            "(VMU 全体を上書き)"}
        backup = self._vmu_confirm(s, expect, listing)
        with open(src, "rb") as f:
            data = f.read()
        etag = listing["etag"]
        d = self._op("vmu_restore", {"slot": s, "local_path": src, "backup": backup},
                     lambda j: self.b.vmu_put_image(s, data, etag, on_approval=j.on_approval), None, tick)
        return d

    def vmu_push_file(self, slot: str, local_path: str, name: Optional[str] = None, fmt: Optional[str] = None,
                      overwrite: bool = False, confirm: bool = False, expect: Optional[str] = None,
                      tick: Tick = None) -> Dict[str, Any]:
        s = _norm_slot(slot)
        src = self._pc_in(local_path)
        fmt = fmt or ("dci" if src.lower().endswith(".dci") else "raw")
        if fmt not in ("dci", "raw"):
            raise ToolError("bad_param", "fmt must be dci or raw")
        with open(src, "rb") as f:
            data = f.read()
        if fmt == "dci":
            if len(data) < 32 + 512 or (len(data) - 32) % 512:
                raise ToolError("bad_param", "not a DCI file (32-byte entry + 512-byte blocks): %s" % src)
            name = name or _dci_name(data)
            blocks = (len(data) - 32) // 512
        else:
            if not data or len(data) % 512:
                raise ToolError("bad_param", "raw VMU data must be a multiple of 512 bytes: %s" % src)
            blocks = len(data) // 512
        if not name:
            raise ToolError("bad_name", "give name= (1..12 ASCII characters)")
        try:
            ok = 1 <= len(name.encode("ascii")) <= 12
        except UnicodeEncodeError:
            ok = False
        if not ok:
            raise ToolError("bad_name", "VMU file name must be 1..12 ASCII characters: %r" % (name,))
        listing = self._vmu_list(s)
        old = next((f for f in listing.get("files", []) if f.get("name") == name), None)
        if old and not overwrite:
            raise ToolError("exists", "VMU %s already has %s (pass overwrite=true)" % (s, name))
        free = listing.get("free")
        if free is not None and blocks > int(free) + (int(old.get("blocks") or 0) if old else 0):
            raise ToolError("vmu_full", "needs %d blocks, VMU %s has %s free" % (blocks, s, free), need=blocks,
                            free=free)
        if not confirm:
            return {"dry_run": True, "action": "vmu_push_file", "slot": s, "name": name, "fmt": fmt,
                    "local_path": src, "blocks": blocks, "overwrites": old is not None, "free": free,
                    "expect": listing.get("etag"),
                    "next": "show this to the user; after their OK call vmu_push_file again with confirm=true and "
                            "expect=<etag>. The current VMU is saved on the PC first; the Dreamcast asks for A"}
        backup = self._vmu_confirm(s, expect, listing)
        etag = listing["etag"]
        return self._op("vmu_push_file", {"slot": s, "name": name, "local_path": src, "backup": backup},
                        lambda j: self.b.vmu_put_file(s, name, data, etag, fmt=fmt, overwrite=overwrite,
                                                      on_approval=j.on_approval), None, tick)

    def vmu_delete_file(self, slot: str, name: str, confirm: bool = False, expect: Optional[str] = None,
                        tick: Tick = None) -> Dict[str, Any]:
        s = _norm_slot(slot)
        listing = self._vmu_list(s)
        f = self._vmu_find(listing, name)
        if not confirm:
            return {"dry_run": True, "action": "vmu_delete_file", "slot": s, "file": f,
                    "expect": listing.get("etag"),
                    "next": "show this to the user; after their OK call vmu_delete_file again with confirm=true "
                            "and expect=<etag>. The current VMU is saved on the PC first; the Dreamcast asks for A"}
        backup = self._vmu_confirm(s, expect, listing)
        etag = listing["etag"]
        return self._op("vmu_delete_file", {"slot": s, "name": name, "backup": backup},
                        lambda j: self.b.vmu_delete(s, name, etag, on_approval=j.on_approval), None, tick)
