"""`Backend` (netgd/mcp/backend.py) on top of the NetGD core: netgd.client, netgd.ops, netgd.launch."""

from __future__ import annotations

import os
from typing import Any, Dict, List, Optional

from .backend import BackendError, OnApproval, Progress


def _err(e: Exception) -> BackendError:
    from netgd import client as cl
    if isinstance(e, BackendError):
        return e
    if isinstance(e, cl.ConnectError):
        return BackendError("network", "no answer from the Dreamcast (cable, IP, netgd-mgr not running): %s" % e)
    if isinstance(e, cl.ApprovalTimeout):
        return BackendError("expired", str(e))
    if isinstance(e, cl.NetgdError):
        body = dict(e.body or {})
        body.pop("error", None)
        body.pop("message", None)
        return BackendError(e.code or type(e).__name__.lower(), str(e), **body)
    try:
        from netgd import launch
        if isinstance(e, launch.LaunchError):
            return BackendError("launch_" + str(e.code), str(e), log=e.log)
    except ImportError:
        pass
    try:
        from netgd import ops
        if isinstance(e, (ops.ImageError, ops.ManifestError)):
            return BackendError("bad_image", str(e))
    except ImportError:
        pass
    if isinstance(e, OSError):
        return BackendError("pc_io", str(e))
    return BackendError("internal", "%s: %s" % (type(e).__name__, e))


def _guarded(fn):
    def wrapper(*a, **kw):
        try:
            return fn(*a, **kw)
        except Exception as e:
            raise _err(e)
    wrapper.__name__ = fn.__name__
    wrapper.__doc__ = fn.__doc__
    return wrapper


def _slot(s: str) -> str:
    return s.lower()


class CoreBackend(object):
    def __init__(self, host: Optional[str] = None, port: Optional[int] = None, client=None,
                 dctool_cwd: Optional[str] = None):
        from netgd import DEFAULT_HOST, DEFAULT_PORT
        from netgd.client import NetgdClient
        self.host = host or DEFAULT_HOST
        self.port = int(port or DEFAULT_PORT)
        self.c = client or NetgdClient(self.host, self.port)
        self.dctool_cwd = dctool_cwd

    # --- connection
    def status(self) -> Dict[str, Any]:
        from netgd import client as cl
        try:
            info = self.c.info()
        except cl.ConnectError as e:
            return {"connected": False, "host": self.host,
                    "hint": "netgd-mgr does not answer: run netgd_start (or start it from GDmenu)", "error": str(e)}
        except Exception as e:
            raise _err(e)
        return dict(info, connected=True, host=self.host)

    @_guarded
    def start(self, host=None, timeout_s=60.0):
        from netgd import launch
        # the MCP layer (NetgdTools._check_host) has already limited `host` to the configured / listed addresses
        if host and host != self.host:
            from netgd.client import NetgdClient
            self.host = host
            self.c = NetgdClient(host, self.port)
        r = launch.start(self.host, self.port, wait_s=float(timeout_s), cwd=self.dctool_cwd)
        out = self.status()
        out["launch"] = r.as_dict()
        return out

    @_guarded
    def session_end(self, abort=False):
        return self.c.session_end(abort=abort)

    @_guarded
    def session_arm(self):
        return self.c.session_arm()

    @_guarded
    def guard(self):
        return self.c.info().get("guard") or {}

    # --- SD
    @_guarded
    def sd_list(self, path, titles=False):
        from netgd import paths
        out = []
        for e in self.c.ls(path, classify=True, titles=titles):
            e = dict(e)
            e.setdefault("path", paths.join(path, e["name"]))
            out.append(e)
        return out

    def sd_stat(self, path):
        from netgd import client as cl
        try:
            return self.c.stat(path)
        except cl.NotFound:
            return None
        except Exception as e:
            raise _err(e)

    @_guarded
    def sd_statfs(self, exact=False):
        return self.c.statfs(exact)

    @_guarded
    def sd_mkdir(self, path, parents=False):
        return self.c.mkdir(path, parents)

    @_guarded
    def sd_rename(self, src, dst, force=False, on_approval: OnApproval = None):
        return self.c.rename(src, dst, overwrite=False, force=force, on_approval=on_approval)

    @_guarded
    def sd_delete(self, path, recursive=False, force=False, on_approval: OnApproval = None):
        return self.c.delete(path, recursive=recursive, force=force, on_approval=on_approval)

    @_guarded
    def sd_get(self, path, local_path, progress: Progress = None):
        from netgd import ops
        out = ops.get(self.c, path, local_path, progress)
        return {"path": path, "local_path": out, "bytes": os.path.getsize(out)}

    @_guarded
    def sd_put(self, local_path, path, overwrite=False, force=False, progress: Progress = None,
               on_approval: OnApproval = None):
        return self.c.put_file(local_path, path, overwrite, force, progress, on_approval)

    @_guarded
    def sd_send_image(self, image_path, slot="auto", name=None, mode="resume", progress: Progress = None,
                      title=None, pc_check=None):
        from netgd import ops
        if name is not None and slot == "auto":
            slot = None
        elif slot is None and name is None:
            slot = "auto"
        if pc_check is not None and ops.imgconv.convertible(image_path):
            # a .ccd / .mds / .iso is read while it is converted (in plan_image): its files are checked first
            try:
                for p in ops.imgconv.source_files(image_path):
                    pc_check(p)
            except ops.imgconv.ConvError as e:
                raise ops.ImageError(str(e))
        plan = ops.plan_image(image_path, slot=slot, name=name, title=title)
        try:
            if pc_check is not None:
                # the files this plan opens (and, under dcload, the files the Dreamcast pulls through /pc/); for a
                # converted image the source files, not the temporary CDI the conversion wrote
                for p in plan.pc_files():
                    pc_check(p)
            return ops.send_image(self.c, image_path, slot=slot, name=name, title=title, mode=mode,
                                  progress=progress, plan=plan)
        finally:
            plan.cleanup()

    @_guarded
    def sd_install_mgr(self, cdi_path, slot="auto", progress: Progress = None, on_approval: OnApproval = None,
                       pc_check=None):
        from netgd import ops
        if pc_check is not None:
            pc_check(cdi_path)
        plan = ops.plan_image(cdi_path, slot=slot if slot != "auto" else "auto")
        if pc_check is not None:
            # every PC file the send reads: the CDI and a name.txt next to it
            for f in plan.files:
                if f.path:
                    pc_check(f.path)
        r = ops.install_mgr(self.c, cdi_path, slot=slot, on_approval=on_approval, progress=progress, plan=plan)
        sent = r.get("sent")
        return {"folder": r["folder"], "tagged": r["tagged"], "changed": r["changed"],
                "sent": None if sent is None else {k: sent.get(k) for k in ("folder", "files", "bytes", "resumed",
                                                                             "seconds")}}

    @_guarded
    def sd_verify(self, path, crc32=None, progress: Progress = None):
        cb = None
        if progress:
            def cb(job):
                p = job.get("progress") or {}
                progress(int(p.get("done") or 0), p.get("total"), "")
        return self.c.verify(path, crc32=crc32, progress=cb)

    # --- VMU
    @_guarded
    def vmu_slots(self) -> List[Dict[str, Any]]:
        return self.c.vmu_slots()

    @_guarded
    def vmu_list(self, slot):
        return self.c.vmu_list(_slot(slot))

    @_guarded
    def vmu_image(self, slot) -> bytes:
        return self.c.vmu_image(_slot(slot))[0]

    @_guarded
    def vmu_file(self, slot, name, fmt="dci") -> bytes:
        return self.c.vmu_file(_slot(slot), name, fmt)[0]

    @_guarded
    def vmu_put_image(self, slot, data, etag, on_approval: OnApproval = None):
        return self.c.vmu_put_image(_slot(slot), data, etag, on_approval=on_approval)

    @_guarded
    def vmu_put_file(self, slot, name, data, etag, fmt="dci", overwrite=False, on_approval: OnApproval = None):
        return self.c.vmu_put_file(_slot(slot), name, data, etag, fmt=fmt, overwrite=overwrite,
                                   on_approval=on_approval)

    @_guarded
    def vmu_delete(self, slot, name, etag, on_approval: OnApproval = None):
        return self.c.vmu_delete(_slot(slot), name, etag, on_approval=on_approval)
