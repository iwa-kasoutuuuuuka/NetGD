"""SD path rules and guard rules (docs/design/netgd-manager.md sections 8 and 9).

The Dreamcast (netgd-mgr) is the authority; the PC uses these only to refuse early with a clear message.
The fake DC (tests/fake_dc.py) uses the same functions.
"""

MAX_PATH_BYTES = 240
MAX_NAME_BYTES = 127
TMP_NAME = "~NGTMP.$$$"
SYSTEM_FILES = ("/NETGD.BIT", "/NETGD.OGF")
MENU_FOLDER = "/01"
READONLY_FILES = ("/GDEMU.INI", "/GDEMU.CFG")
DELETE_CONFIRM_FILES = 64

_BAD = set('\\:*?"<>|')


class PathError(ValueError):
    pass


def check_name(name):
    """One component: printable ASCII, 1..127 bytes, no FAT-illegal characters, not . or .., no edge space/dot."""
    if not name:
        raise PathError("empty path component")
    for ch in name:
        if not 0x20 <= ord(ch) <= 0x7E:
            raise PathError("%r: only printable ASCII is allowed" % name)
        if ch in _BAD:
            raise PathError("%r: the character %r is not allowed" % (name, ch))
    if name in (".", ".."):
        raise PathError("'.' and '..' are not allowed")
    if name != name.strip(" ") or name.endswith("."):
        raise PathError("%r: leading/trailing space or trailing dot" % name)
    if len(name) > MAX_NAME_BYTES:
        raise PathError("%r: longer than %d bytes" % (name, MAX_NAME_BYTES))


def norm_path(path):
    """'/a//b/' -> '/a/b'.  Raises PathError.  The root is '/'."""
    if not isinstance(path, str) or not path.startswith("/"):
        raise PathError("path must start with '/': %r" % (path,))
    parts = [p for p in path.split("/") if p != ""]
    for p in parts:
        check_name(p)
    out = "/" + "/".join(parts)
    if len(out) > MAX_PATH_BYTES:
        raise PathError("path longer than %d bytes" % MAX_PATH_BYTES)
    return out


def split(path):
    """normalized path -> (parent, name); the root -> ('/', '')"""
    if path == "/":
        return "/", ""
    head, _, name = path.rpartition("/")
    return head or "/", name


def join(parent, name):
    return (parent.rstrip("/") + "/" + name) if parent != "/" else "/" + name


def same(a, b):
    return a.lower() == b.lower()


def under(path, root):
    """path equals root or is inside it (case-insensitive, normalized paths)"""
    p, r = path.lower(), root.lower()
    if r == "/":
        return True
    return p == r or p.startswith(r + "/")


def protected_roots(mounted=None, self_folder=None):
    """[(path, reason)] of the trees nothing may change (G2..G5)"""
    out = [(p, "system_file") for p in SYSTEM_FILES] + [(MENU_FOLDER, "menu")]
    if mounted and mounted != "/":
        out.append((mounted, "mounted"))
    # self_folder: netgd-mgr's own folder, or a list of them (a DC that keeps several)
    for sf in ([self_folder] if isinstance(self_folder, str) else list(self_folder or [])):
        if isinstance(sf, str) and sf and sf != "/":
            out.append((sf, "self"))
    return out


def guard(path, action, mounted=None, self_folder=None):
    """Check a change of `path` (normalized).  action: write | mkdir | delete | rename.

    Returns None (allowed), ("protected", reason) or ("readonly", None) (allowed only with force=1 + DC A-press)."""
    if path == "/":
        return ("protected", "root")
    for root, reason in protected_roots(mounted, self_folder):
        if under(path, root):
            return ("protected", reason)
    if action in ("delete", "rename"):
        for root, _reason in protected_roots(mounted, self_folder):
            if under(root, path):
                return ("protected", "ancestor")
    if any(same(path, r) for r in READONLY_FILES):
        return ("readonly", None)
    return None


def is_reserved(path):
    return split(path)[1].upper() == TMP_NAME
