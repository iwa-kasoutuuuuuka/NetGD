"""VMU saves on the Dreamcast (spec section 10; port of vmu-workbench src/dcclient.js + the write side).

Rule: before ANY write to a VMU (restore, push, delete) the current image is saved to the backup folder, and its
ETag is sent as If-Match, so a VMU swapped in the meantime is refused (412) instead of overwritten.
Every write also needs the A button on the Dreamcast (the client waits; on_approval tells the UI to say so).
"""

import os
import time

from . import client as cl
from . import vmufs

SLOTS = vmufs.SLOTS


def normalize_slot(slot):
    s = str(slot or "").lower()
    if s not in SLOTS:
        raise ValueError("slot must be a1..d2: %r" % (slot,))
    return s


def decode_sjis_hex(h):
    try:
        return bytes.fromhex(h or "").decode("shift_jis", "replace").rstrip()
    except ValueError:
        return ""


def default_backup_dir():
    env = os.environ.get("NETGD_BACKUP_DIR")
    if env:
        return env
    base = os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), ".local", "share")
    return os.path.join(base, "netgd", "vmu-backup")


def list_slots(client):
    return client.vmu_slots()


def list_files(client, slot):
    """the listing with desc / longDesc decoded from Shift-JIS (descHex / longDescHex)"""
    j = client.vmu_list(normalize_slot(slot))
    for f in j.get("files", []):
        if f.get("header"):
            f["desc"] = decode_sjis_hex(f.get("descHex")) or f.get("desc", "")
            f["longDesc"] = decode_sjis_hex(f.get("longDescHex")) or f.get("longDesc", "")
    return j


def _safe(name):
    return "".join(c if (c.isalnum() or c in "-_.") else "_" for c in name) or "_"


def pull(client, slot, name=None, out=None, fmt="dci"):
    """Save a whole VMU (name=None: vmu_<slot>.bin) or one file (<name>.dci / .vms).  Returns the local path."""
    slot = normalize_slot(slot)
    if name is None:
        data, _etag = client.vmu_image(slot)
        default = "vmu_%s.bin" % slot
    else:
        data, _etag = client.vmu_file(slot, name, fmt)
        default = _safe(name) + (".dci" if fmt == "dci" else ".vms")
    if out is None:
        out = default
    elif os.path.isdir(out):
        out = os.path.join(out, default)
    with open(out, "wb") as f:
        f.write(data)
    return out


def _save_backup(data, slot, root):
    vol = "vmu_" + vmufs.volume(data) if vmufs.is_formatted(data) else "vmu_unknown"
    d = os.path.join(root, vol)
    os.makedirs(d, exist_ok=True)
    old = sorted(f for f in os.listdir(d) if f.endswith("_%s.bin" % slot))
    if old:
        with open(os.path.join(d, old[-1]), "rb") as f:
            if f.read() == bytes(data):
                return os.path.join(d, old[-1]), False
    p = os.path.join(d, "%s_%s.bin" % (time.strftime("%Y%m%d_%H%M%S"), slot))
    n = 1
    while os.path.exists(p):
        n += 1
        p = os.path.join(d, "%s_%s_%d.bin" % (time.strftime("%Y%m%d_%H%M%S"), slot, n))
    with open(p, "wb") as f:
        f.write(data)
    return p, True


def backup_one(client, slot, root=None):
    """-> (path, etag, written).  Same content as the newest backup of this slot: nothing new is written."""
    slot = normalize_slot(slot)
    data, etag = client.vmu_image(slot)
    path, written = _save_backup(data, slot, root or default_backup_dir())
    return path, etag, written


def backup(client, slots=None, root=None):
    """Back up every present, readable VMU (or the given slots).  Returns [{"slot","path","written","etag"}]."""
    if slots is None:
        slots = [s["slot"] for s in client.vmu_slots() if s.get("present") and s.get("readable", True)]
    out = []
    for s in slots:
        path, etag, written = backup_one(client, s, root)
        out.append({"slot": normalize_slot(s), "path": path, "written": written, "etag": etag})
    return out


def restore(client, slot, image_path, root=None, on_approval=None):
    """Write a 128 KiB image back to a VMU (backup first; A on the DC)."""
    slot = normalize_slot(slot)
    with open(image_path, "rb") as f:
        data = f.read()
    if len(data) != vmufs.IMAGE_SIZE:
        raise ValueError("%s: a VMU image is exactly %d bytes" % (image_path, vmufs.IMAGE_SIZE))
    bpath, etag, _w = backup_one(client, slot, root)
    r = client.vmu_put_image(slot, data, etag, on_approval=on_approval)
    r["backup"] = bpath
    return r


def push_file(client, slot, path, overwrite=False, root=None, on_approval=None):
    """Add a .dci (or a raw .vms as a data file named after it) to a VMU (backup first; A on the DC)."""
    slot = normalize_slot(slot)
    with open(path, "rb") as f:
        data = f.read()
    if path.lower().endswith(".dci"):
        e, _body = vmufs.from_dci(data)
        name, fmt = e.name, "dci"
    else:
        name, fmt = os.path.splitext(os.path.basename(path))[0][:12].upper(), "raw"
    bpath, etag, _w = backup_one(client, slot, root)
    r = client.vmu_put_file(slot, name, data, etag, fmt=fmt, overwrite=overwrite, on_approval=on_approval)
    r["backup"] = bpath
    return r


def remove(client, slot, name, root=None, on_approval=None):
    """Delete one file from a VMU (backup first; A on the DC)."""
    slot = normalize_slot(slot)
    bpath, etag, _w = backup_one(client, slot, root)
    r = client.vmu_delete(slot, name, etag, on_approval=on_approval)
    r["backup"] = bpath
    return r


def copy(client, slot, to, names=None, root=None, on_approval=None):
    """VMU -> VMU on the DC.  Copy-protected saves are refused (names) or skipped (whole VMU).  Backs up `to`."""
    slot, to = normalize_slot(slot), normalize_slot(to)
    if names:
        prot = [f["name"] for f in client.vmu_list(slot).get("files", []) if f.get("protected") and f["name"] in names]
        if prot:
            raise cl.CopyProtected("copy-protected saves cannot be copied VMU to VMU: %s" % ", ".join(prot), 403,
                                   "copy_protected", {"error": "copy_protected", "names": prot})
    bpath, etag, _w = backup_one(client, to, root)
    r = client.vmu_copy(slot, to, etag, names, on_approval=on_approval)
    r["backup"] = bpath
    return r
