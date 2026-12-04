"""PC path sandbox (NETGD_MCP_ROOTS) and SD path checks for the NetGD MCP server."""

from __future__ import annotations

import os
from typing import Any, Dict, Iterable, List, Optional

ENV_ROOTS = "NETGD_MCP_ROOTS"


class PathError(Exception):
    def __init__(self, code: str, message: str):
        super().__init__("%s: %s" % (code, message))
        self.code = code
        self.message = message


# --- PC side ---------------------------------------------------------------------------------------------------

def _real(p: str) -> str:
    return os.path.normcase(os.path.realpath(os.path.abspath(p)))


class PcRoots(object):
    """The PC folders the MCP tools may read from / write to.  Everything else is refused; symlinks and junctions
    are resolved before the check, so a link inside a root that points outside it is refused too."""

    def __init__(self, roots: Iterable[str]):
        self.roots: List[str] = []
        for r in roots:
            r = r.strip().strip('"')
            if r:
                self.roots.append(_real(r))

    @classmethod
    def from_env(cls, env=None) -> "PcRoots":
        env = os.environ if env is None else env
        return cls((env.get(ENV_ROOTS) or "").split(os.pathsep))

    def describe(self) -> List[str]:
        return list(self.roots)

    def _inside(self, real: str) -> bool:
        for r in self.roots:
            try:
                if os.path.commonpath([r, real]) == r:
                    return True
            except ValueError:  # different drives
                pass
        return False

    def check(self, path: str, must_exist: bool = False, want_file: bool = True) -> str:
        """Return the resolved absolute path, or raise PathError (EROOT / ENOENT / EISDIR)."""
        if not self.roots:
            raise PathError("outside_roots", "PC file access is off: set %s to the folders the server may use "
                                     "(PC ファイルの操作には %s の設定が必要)" % (ENV_ROOTS, ENV_ROOTS))
        if not path or not os.path.isabs(path):
            raise PathError("outside_roots", "PC path must be absolute: %r" % (path,))
        real = _real(path)
        if not self._inside(real):
            raise PathError("outside_roots", "PC path is outside %s: %s (許可フォルダの外)" % (ENV_ROOTS, path))
        if must_exist and not os.path.exists(real):
            raise PathError("not_found", "PC file not found: %s" % path)
        if must_exist and want_file and os.path.isdir(real):
            raise PathError("is_a_dir", "PC path is a folder, a file is needed: %s" % path)
        return os.path.realpath(os.path.abspath(path))

    def check_output(self, path: str, overwrite: bool) -> str:
        real = self.check(path)
        if os.path.isdir(real):
            raise PathError("is_a_dir", "PC path is a folder: %s" % path)
        if os.path.exists(real) and not overwrite:
            raise PathError("exists", "PC file exists (pass overwrite=true to replace it): %s" % path)
        parent = os.path.dirname(real)
        if not os.path.isdir(parent):
            raise PathError("not_found", "PC folder does not exist: %s" % parent)
        return real


# --- SD side (rules: netgd.paths = docs/design/netgd-manager.md sections 8 and 9) -----------------------------

def norm_sd(path: str) -> str:
    """Normalise an SD card path to `/a/b`.  Also accepts `a/b`, `\a\b` and `sd:/a`."""
    from netgd import paths as ngp
    if path is None:
        raise PathError("bad_path", "SD path is missing")
    p = path.strip()
    if p.lower().startswith("sd:"):
        p = p[3:]
    p = p.replace("\\", "/")
    if not p.startswith("/"):
        p = "/" + p
    try:
        return ngp.norm_path(p)
    except ngp.PathError as e:
        raise PathError("bad_path", "%s (SD のパスの規則違反)" % e)


def sd_parent(path: str) -> str:
    head = path.rsplit("/", 1)[0]
    return head or "/"


def check_change(path: str, action: str, guard: Optional[Dict[str, Any]] = None, force: bool = False) -> bool:
    """Client-side copy of the DC's guard (netgd.paths.guard + the `guard` object of GET /api/info).
    action: write | mkdir | delete | rename.  Raises PathError(protected/readonly/bad_path).
    Returns True when the path is read-only (GDEMU.ini) and force is set: the DC will ask for the A button."""
    from netgd import paths as ngp
    guard = guard or {}
    if ngp.is_reserved(path) and action != "delete":
        raise PathError("bad_path", "%s is reserved for unfinished uploads" % path)
    verdict = ngp.guard(path, action, mounted=guard.get("mounted"), self_folder=guard.get("self"))
    if verdict is None:
        for p in guard.get("protected") or []:
            if p != "/" and ngp.under(path, p):
                verdict = ("protected", "dc")
            elif action in ("delete", "rename") and p != "/" and ngp.under(p, path):
                verdict = ("protected", "ancestor")
        for p in guard.get("readonly") or []:
            if verdict is None and ngp.same(path, p):
                verdict = ("readonly", None)
    if verdict is None:
        return False
    kind, reason = verdict
    if kind == "readonly":
        if force:
            return True
        raise PathError("readonly", "%s is read-only; it can be changed only with force=true and the A button on "
                                    "the Dreamcast (GDEMU.ini は force と DC の A が必要)" % path)
    raise PathError("protected", "%s is protected (%s); the Dreamcast refuses to change it (保護対象: %s)"
                    % (path, reason, reason))
