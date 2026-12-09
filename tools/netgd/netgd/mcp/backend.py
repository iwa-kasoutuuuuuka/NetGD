"""The calls the NetGD MCP server needs from the NetGD core (netgd.client / netgd.ops / netgd.vmu / netgd.launch,
API contract docs/design/netgd-manager.md section 14).

The MCP layer only talks to a `Backend`.  `make_backend()` builds `core_adapter.CoreBackend` over the core modules;
the tests use the same adapter against tools/netgd/tests/fake_dc.py.

Conventions (all calls block; the MCP layer runs them on worker threads):
- SD paths are normalised card paths (`/`, `/03`, `/03/disc.gdi`); PC paths are absolute and already checked
  against NETGD_MCP_ROOTS.
- `progress(done, total, message)` may be None; `total` may be None.
- `on_approval(info)` is called once when the Dreamcast shows an A/B prompt for the operation (info = the 202 body
  of section 7.1: approval, op, prompt, expires_s).  The call then keeps blocking until the user answers.
- VMU slots are `A1` .. `D2`.
- Failures raise `BackendError(code, message)`; `code` is the DC error name of section 3.4 (`protected`,
  `not_found`, `exists`, `etag_mismatch`, `denied`, `expired`, `busy`, `rearm_needed`, ...) or `network` / `launch`.
"""

from __future__ import annotations

from typing import Any, Callable, Dict, List, Optional, Protocol, runtime_checkable

Progress = Optional[Callable[[int, Optional[int], str], None]]
OnApproval = Optional[Callable[[Dict[str, Any]], None]]


class BackendError(Exception):
    def __init__(self, code: str, message: str = "", **info: Any):
        super().__init__("%s: %s" % (code, message) if message else code)
        self.code = code
        self.message = message or code
        self.info = info


@runtime_checkable
class Backend(Protocol):
    # --- connection -------------------------------------------------------------------------------------------
    def status(self) -> Dict[str, Any]:
        """GET /api/info, plus {"connected": bool, "host": str}.  Never raises for "no answer": connected=False."""

    def start(self, host: Optional[str] = None, timeout_s: float = 60.0) -> Dict[str, Any]:
        """If netgd-mgr does not answer, start it under dc-tool-ip (netgd.launch); then status()."""

    def session_end(self, abort: bool = False) -> Dict[str, Any]:
        """POST /api/session/end: flush, DISARM; the response says the Dreamcast must be reset."""

    def session_arm(self) -> Dict[str, Any]:
        """POST /api/session/arm: start the SD write session again after session_end / a lost ARM."""

    def guard(self) -> Dict[str, Any]:
        """The `guard` object of /api/info: {"protected": [...], "readonly": [...], "mounted", "self"}."""

    # --- SD ---------------------------------------------------------------------------------------------------
    def sd_list(self, path: str, titles: bool = False) -> List[Dict[str, Any]]:
        """All entries (pages joined): {"name", "path", "type": "dir"|"file", "size", "mtime", "protected", "class"};
        titles=True adds "title" (IP.BIN / name.txt, or None) to folders."""

    def sd_stat(self, path: str) -> Optional[Dict[str, Any]]:
        """{"path", "name", "type", "size", "mtime", "protected", "reason"}, or None when it does not exist."""

    def sd_statfs(self, exact: bool = False) -> Dict[str, Any]: ...

    def sd_mkdir(self, path: str, parents: bool = False) -> Dict[str, Any]: ...

    def sd_rename(self, src: str, dst: str, force: bool = False, on_approval: OnApproval = None) -> Dict[str, Any]: ...

    def sd_delete(self, path: str, recursive: bool = False, force: bool = False,
                  on_approval: OnApproval = None) -> Dict[str, Any]: ...

    def sd_get(self, path: str, local_path: str, progress: Progress = None) -> Dict[str, Any]: ...

    def sd_put(self, local_path: str, path: str, overwrite: bool = False, force: bool = False,
               progress: Progress = None, on_approval: OnApproval = None) -> Dict[str, Any]: ...

    def sd_send_image(self, image_path: str, slot: Any = "auto", name: Optional[str] = None,
                      mode: str = "resume", progress: Progress = None, title: Optional[str] = None,
                      pc_check: Optional[Callable[[str], str]] = None) -> Dict[str, Any]:
        """ops.send_image: plan, begin, transfer (pull from /pc/ under dcload, else HTTP), commit with verify.
        A Redump GD-ROM .cue goes up as plain files (its .bin files under their cue names, the .cue last).
        A .ccd / .mds / .iso is converted on the PC first (a temporary CDI, or a GD cue set; LOG R248).
        name: ASCII folder name (instead of a slot); title: the text of name.txt (what the menu shows).
        pc_check(path) is called for every PC file the plan reads (the tracks a .gdi names, name.txt) before
        anything is sent; it raises BackendError for a file outside the allowed folders."""

    def sd_verify(self, path: str, crc32: Optional[str] = None, progress: Progress = None) -> Dict[str, Any]: ...

    def sd_install_mgr(self, cdi_path: str, slot: Any = "auto", progress: Progress = None,
                       on_approval: OnApproval = None,
                       pc_check: Optional[Callable[[str], str]] = None) -> Dict[str, Any]:
        """ops.install_mgr: send netgd-mgr.cdi into the folder (resumable; nothing is sent when it is there), then
        POST /api/sd/selftag, which the Dreamcast asks its A button for.  {"folder", "sent", "tagged", "changed"}."""

    # --- VMU --------------------------------------------------------------------------------------------------
    def vmu_slots(self) -> List[Dict[str, Any]]: ...

    def vmu_list(self, slot: str) -> Dict[str, Any]:
        """{"slot", "etag", "formatted", "free", "files": [...]} (section 10.2)."""

    def vmu_image(self, slot: str) -> bytes:
        """The 128 KiB image."""

    def vmu_file(self, slot: str, name: str, fmt: str = "dci") -> bytes: ...

    def vmu_put_image(self, slot: str, data: bytes, etag: str, on_approval: OnApproval = None) -> Dict[str, Any]: ...

    def vmu_put_file(self, slot: str, name: str, data: bytes, etag: str, fmt: str = "dci", overwrite: bool = False,
                     on_approval: OnApproval = None) -> Dict[str, Any]: ...

    def vmu_delete(self, slot: str, name: str, etag: str, on_approval: OnApproval = None) -> Dict[str, Any]: ...


def make_backend(host: Optional[str] = None, dctool_cwd: Optional[str] = None) -> Backend:
    """The real backend: the adapter over netgd.client / netgd.ops / netgd.launch.  dctool_cwd: the folder
    dc-tool-ip is started in by netgd_start (its drive becomes /pc/ on the Dreamcast)."""
    from .core_adapter import CoreBackend
    return CoreBackend(host=host, dctool_cwd=dctool_cwd)
