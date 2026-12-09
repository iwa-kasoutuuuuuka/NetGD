"""View-models / presenters: everything the window shows or decides, in plain Python (no Qt), so it is unit-tested.

The Qt layer (window.py) only turns these into widgets and runs backend calls in workers.
"""

import json
import os
import re
import sys
import time

from .. import gdpos, xferrate

from . import backend as b
from . import theme
from .i18n import TABLES, language, tr

IMAGE_EXTS = (".gdi", ".cdi", ".cue", ".ccd", ".mds", ".iso")
MULTI_FILE_EXTS = (".gdi", ".cue", ".ccd", ".mds")     # an image that may come with its track files selected too
CONVERT_EXTS = (".ccd", ".mds", ".iso")                # converted on the PC before the send (LOG R248)
_NAME_RE = re.compile(r"^[A-Za-z0-9._\-]{1,64}$")


# ------------------------------------------------------------------------------------------------------- formatting

def fmt_size(n):
    n = float(n or 0)
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if n < 1024 or unit == "TiB":
            return ("%d %s" % (n, unit)) if unit == "B" else ("%.1f %s" % (n, unit))
        n /= 1024.0


def fmt_duration(s):
    s = int(round(max(0, s or 0)))
    m, sec = divmod(s, 60)
    h, m = divmod(m, 60)
    if language() == "ja":
        if h:
            return "%d 時間 %02d 分" % (h, m)
        return ("%d 分 %02d 秒" % (m, sec)) if m else ("%d 秒" % sec)
    if h:
        return "%d h %02d min" % (h, m)
    return ("%d min %02d s" % (m, sec)) if m else ("%d s" % sec)


def valid_sd_name(name):
    return bool(_NAME_RE.match(name or "")) and name not in (".", "..")


def error_message(exc, host=""):
    """one user-facing message for any exception a backend call raised"""
    if isinstance(exc, b.BackendError):
        info = dict(exc.info)
        info.setdefault("path", info.get("path") or (exc.args[0] if exc.args else ""))
        return tr("err." + exc.key, detail=str(exc), host=host, **{k: v for k, v in info.items() if k != "detail"})
    if isinstance(exc, (ConnectionError, OSError)) and getattr(exc, "filename", None) is None \
            and not isinstance(exc, FileNotFoundError):
        if isinstance(exc, TimeoutError):
            return tr("err.timeout")
        return tr("err.network", host=host)
    if isinstance(exc, OSError):
        return tr("err.local", detail=str(exc))
    return tr("err.generic", detail="%s: %s" % (type(exc).__name__, exc))


# ------------------------------------------------------------------------------------------------------- settings

def config_dir():
    base = os.environ.get("APPDATA") or os.path.expanduser("~/.config")
    return os.path.join(base, "netgd")


class Settings(object):
    DEFAULTS = {
        "host": "192.168.10.2",
        "language": "ja",
        "theme": "system",          # system | light | dark (theme.py)
        "dc_tool": "",
        "history_dir": "",
        "download_dir": "",
        "workbench_dir": r"H:\DC\tools\vmu-workbench" if sys.platform == "win32" else "",
        "workbench_url": "http://localhost:8765/",
        "notify": "1",              # Windows notification when a transfer ends while the window is not active
    }

    def __init__(self, path=None):
        self.path = path or os.path.join(config_dir(), "gui.json")
        self.values = dict(self.DEFAULTS)
        self.values["history_dir"] = default_history_dir()
        self.values["download_dir"] = os.path.join(os.path.expanduser("~"), "Downloads", "netgd")

    def __getitem__(self, k):
        return self.values.get(k, "")

    def __setitem__(self, k, v):
        self.values[k] = v

    def load(self):
        try:
            with open(self.path, encoding="utf-8") as f:
                data = json.load(f)
            if isinstance(data, dict):
                self.values.update({k: v for k, v in data.items() if isinstance(v, str)})
        except (OSError, ValueError):
            pass
        # an older gui.json has no "theme" (the default stays); a value from a newer / hand-edited file that this
        # version does not know falls back to the default instead of reaching the window
        self.values["theme"] = theme.normalize(self.values.get("theme"))
        if self.values.get("language") not in TABLES:
            self.values["language"] = self.DEFAULTS["language"]
        return self

    def save(self):
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.values, f, ensure_ascii=False, indent=1)
        os.replace(tmp, self.path)


# ------------------------------------------------------------------------------------------------------- connection

class ConnectionView(object):
    """status texts and which buttons are enabled"""

    def __init__(self, state=None, busy=False, connecting=False, hint=None, probing=False):
        st = state or b.ConnState()
        self.connected = st.connected
        self.hint = None if (connecting or probing or st.connected) else hint
        if connecting or (probing and not st.connected):
            self.status = tr("conn.state.connecting")
        elif st.connected:
            self.status = tr("conn.state.online", app=st.app or st.host)
        elif self.hint == "reset":
            self.status = tr("conn.state.reset")
        elif self.hint == "offline":
            self.status = tr("conn.state.offline.hint")
        else:
            self.status = tr("conn.state.offline")
        self.arm = tr("conn.arm.on") if (st.connected and st.armed) else \
            (tr("conn.arm.off") if st.connected else tr("conn.arm.unknown"))
        self.armed = st.connected and st.armed
        self.can_connect = not busy and not connecting
        self.can_start = not busy and not connecting and not st.connected
        self.can_end = st.connected and not connecting
        self.can_write = st.connected and st.armed and not busy
        self.can_read = st.connected and not busy


# ------------------------------------------------------------------------------------------------------- SD card

def _folder_key(name):
    return (0, int(name), name) if name.isdigit() else (1, 0, name.lower())


def sd_tooltip(entry):
    return tr("sd.locked") if entry.protected else entry.path


def pos_texts(fp, dup_of=""):
    """(cell text, tool tip, state) of the "GDmenu #" column for a FolderPos (None: not a numbered folder).
    state: "" | "ok" | "shift" (booted by another number than its own) | "noimage" (skipped) | "dup" (never booted)"""
    if fp is None:
        return "", "", ""
    num = fp.name
    if fp.status == gdpos.DUP:
        return tr("sd.pos.dup"), tr("sd.pos.tip.dup", num=num, other=dup_of), "dup"
    if fp.status == gdpos.NOIMAGE:
        return tr("sd.pos.skip"), tr("sd.pos.tip.skip", num=num), "noimage"
    if fp.shifted:
        return tr("sd.pos.shift", pos=fp.position, num=num), tr("sd.pos.tip.shift", pos=fp.position, num=num), "shift"
    return str(fp.position), tr("sd.pos.tip.ok", pos=fp.position), "ok"


class SdRow(object):
    __slots__ = ("entry", "name", "title", "size", "size_text", "locked", "is_dir", "children", "tooltip",
                 "pos", "pos_text", "pos_tip", "pos_state", "dup_of")

    def __init__(self, entry, pos=None):
        self.entry = entry
        self.name = entry.name
        self.is_dir = entry.is_dir
        self.title = entry.title or ""
        self.size = entry.total_size()
        self.size_text = fmt_size(self.size) if (self.size or not entry.is_dir) else ""
        self.locked = bool(entry.protected)
        self.tooltip = sd_tooltip(entry)
        self.pos = pos                  # gdpos.FolderPos of a numbered top-level folder, else None
        self.dup_of = ""
        self.pos_text = self.pos_tip = self.pos_state = ""
        kids = sorted(entry.children, key=lambda e: (not e.is_dir, _folder_key(e.name)))
        self.children = [SdRow(c) for c in kids]

    def retranslate(self):
        self.tooltip = sd_tooltip(self.entry)
        self.pos_text, self.pos_tip, self.pos_state = pos_texts(self.pos, self.dup_of)


class SdTree(object):
    def __init__(self, listing):
        self.listing = listing
        # GDmenu positions from the root in directory order (the firmware's order for duplicate numbers)
        self.positions = gdpos.from_entries(listing.root)
        top = sorted(listing.root, key=lambda e: (not e.is_dir, _folder_key(e.name)))
        self.rows = [SdRow(e, self.positions.get(e.name) if e.is_dir else None) for e in top]
        owner = {}
        for fp in self.positions.values():
            if fp.status != gdpos.DUP:
                owner[fp.number] = fp.name
        for r in self.rows:
            if r.pos is not None and r.pos.status == gdpos.DUP:
                r.dup_of = owner.get(r.pos.number, "")
        self.free_text = ""
        self.retranslate()
        self._index = {}
        stack = list(self.rows)
        while stack:
            r = stack.pop()
            self._index[r.entry.path] = r.entry
            stack.extend(r.children)

    def retranslate(self):
        """the UI language changed: redo the texts (the listing is not fetched again)"""
        self.free_text = tr("sd.free", free=fmt_size(self.listing.free), total=fmt_size(self.listing.total))
        stack = list(self.rows)
        while stack:
            r = stack.pop()
            r.retranslate()
            stack.extend(r.children)

    def find(self, path):
        return self._index.get(path)

    def game_folders(self):
        return [r for r in self.rows if r.is_dir and r.name.isdigit()]


def delete_plan(entries):
    """-> (deletable [(path, size)], locked [(path, size)]); children of a selected folder are not listed twice"""
    chosen = sorted({e.path: e for e in entries}.values(), key=lambda e: e.path)
    top = [e for e in chosen if not any(e.path.startswith(o.path + "/") for o in chosen if o is not e)]
    ok, locked = [], []
    for e in top:
        if e.protected or _has_protected(e):
            locked.append((e.path, e.total_size()))
        else:
            ok.append((e.path, e.total_size()))
    return ok, locked


def _has_protected(e):
    return any(c.protected or _has_protected(c) for c in e.children)


def delete_confirm_text(ok, locked):
    if not ok:
        return tr("sd.delete.none")
    lines = [tr("sd.delete.head", n=len(ok), size=fmt_size(sum(s for _p, s in ok))), ""]
    lines += ["  %s  (%s)" % (p, fmt_size(s)) for p, s in ok]
    if locked:
        lines += ["", tr("sd.delete.locked")]
        lines += ["  %s  (%s)" % (p, fmt_size(s)) for p, s in locked]
    return "\n".join(lines)


def can_modify(entry):
    return entry is not None and not entry.protected


# ------------------------------------------------------------------------------------------------------- drops / ETA

def _netgd_send():
    """netgd_send lives in tools/netgd-send; import it from there when it is not installed"""
    try:
        import netgd_send  # noqa: F401
        return netgd_send
    except ImportError:
        here = os.path.dirname(os.path.abspath(__file__))
        cand = os.path.normpath(os.path.join(here, "..", "..", "..", "netgd-send"))
        if os.path.isdir(os.path.join(cand, "netgd_send")) and cand not in sys.path:
            sys.path.append(cand)
        try:
            import netgd_send  # noqa: F401,F811
            return netgd_send
        except ImportError:
            return None


def image_files(image_path):
    """the local files a send of this image reads (the .gdi and its tracks, the .cue and its .bin files, or the
    .cdi)"""
    if image_path.lower().endswith(CONVERT_EXTS):
        try:
            from netgd import imgconv
            return imgconv.source_files(image_path)
        except Exception:
            return [image_path]
    if image_path.lower().endswith(".cue"):
        try:
            from netgd import cue as cuemod
            return [image_path] + [f.path for f in cuemod.read_cue(image_path).files]
        except Exception:
            return [image_path]
    ns = _netgd_send()
    if ns is not None:
        try:
            from netgd_send import image as imgmod
            _kind, _desc, sources = imgmod.plan_image(image_path)
            out = [src for _t, src, text in sources if text is None and src]
            return [image_path] + [p for p in out if os.path.abspath(p) != os.path.abspath(image_path)]
        except Exception:
            pass
    if image_path.lower().endswith(".gdi"):
        d = os.path.dirname(os.path.abspath(image_path))
        out = [image_path]
        try:
            with open(image_path, "r", errors="replace") as f:
                for line in f.read().splitlines()[1:]:
                    m = re.search(r'"([^"]+)"|(\S+\.(?:bin|raw|iso))', line, re.I)
                    if m:
                        p = os.path.join(d, m.group(1) or m.group(2))
                        if os.path.isfile(p):
                            out.append(p)
        except OSError:
            pass
        return out
    return [image_path]


def estimate_seconds(total_bytes, nfiles=1):
    ns = _netgd_send()
    if ns is not None:
        try:
            from netgd_send import estimate as est
            return est.estimate(total_bytes, nfiles)["total"]
        except Exception:
            pass
    return 3.0 + total_bytes / (700 * 1024.0)       # R217: ~705 KiB/s incl. verify


class DropPlan(object):
    __slots__ = ("kind", "paths", "folder", "total", "eta", "nfiles", "image")

    def __init__(self, kind, paths, folder, total, nfiles, image=None):
        self.kind, self.paths, self.folder, self.total, self.nfiles = kind, paths, folder, total, nfiles
        self.image = image
        self.eta = estimate_seconds(total, nfiles)

    def confirm_text(self):
        what = tr("sd.drop.image", name=os.path.basename(self.image)) if self.kind == "image" \
            else tr("sd.drop.files", n=len(self.paths))
        text = tr("sd.drop.confirm", what=what, folder=self.folder, size=fmt_size(self.total),
                  eta=fmt_duration(self.eta))
        if self.kind == "image" and self.image.lower().endswith(CONVERT_EXTS):
            text += "\n" + tr("sd.drop.convert")
        return text


def plan_drop(local_paths, target, next_free):
    """local_paths: files dropped from Explorer; target: SdEntry under the cursor (or None = card root);
    next_free: callable -> free number folder name.  Returns a DropPlan, or None when nothing usable was dropped.
    One GDI/CDI image -> send_image (into the folder dropped on, else a new number folder); otherwise send_files
    into the folder dropped on (or its parent folder; at the root: a new number folder)."""
    paths = [p for p in local_paths if os.path.isfile(p)]
    if not paths:
        return None
    folder = None
    if target is not None and not target.protected:
        folder = target.path if target.is_dir else (target.path.rsplit("/", 1)[0] if "/" in target.path else None)
    images = [p for p in paths if p.lower().endswith(IMAGE_EXTS)]
    # one image (a .gdi / .cue may come with its track files selected too)
    if len(images) == 1 and (len(paths) == 1 or images[0].lower().endswith(MULTI_FILE_EXTS)):
        img = images[0]
        files = image_files(img)
        total = sum(os.path.getsize(p) for p in files if os.path.isfile(p))
        folder = folder.split("/", 1)[0] if folder else next_free()     # images go into a top-level folder
        return DropPlan("image", [img], folder, total, len(files), image=img)
    total = sum(os.path.getsize(p) for p in paths)
    if folder is None:
        folder = next_free()
    return DropPlan("files", paths, folder, total, len(paths))


class TransferTracker(object):
    """percent / speed / ETA of the running transfer from its progress reports: the speed is a moving average
    (netgd.xferrate.RateMeter, last 8 s); before it is measured the ETA comes from the model (netgd_send.estimate)"""

    ETA_SPAN = 2.0          # seconds of measured progress before the measured ETA replaces the model's

    def __init__(self, what="", model_eta=None, clock=time.monotonic):
        self.what, self.model_eta, self.clock = what, model_eta, clock
        self.meter = xferrate.RateMeter(clock=clock)
        self.t0 = clock()
        self.text = ""

    def update(self, done, total, text=""):
        self.meter.update(done, total)
        self.text = text or self.text

    @property
    def done(self):
        return self.meter.done

    @property
    def total(self):
        return self.meter.total

    @property
    def rate(self):
        return self.meter.rate or 0.0

    @property
    def percent(self):
        return self.meter.percent

    def eta(self):
        left = max(0, self.total - self.done)
        if self.meter.rate and self.meter.span >= self.ETA_SPAN:
            return left / self.meter.rate
        if self.model_eta is not None and self.total:
            return self.model_eta * left / self.total
        return None

    def label(self):
        parts = ["%s  %d%%  %s / %s" % (self.what, self.percent, fmt_size(self.done), fmt_size(self.total))]
        if self.rate > 0:
            parts.append(tr("xfer.rate", rate=fmt_size(self.rate)))
        elif self.done < self.total:
            parts.append(tr("xfer.measuring"))
        e = self.eta()
        if e is not None and self.done < self.total:
            parts.append(tr("xfer.eta", eta=fmt_duration(e)))
        return "  ".join(parts)

    def summary(self):
        """for the end: bytes moved, time taken and the average speed ('' when nothing was measured)"""
        avg = self.meter.average
        if not self.done or avg is None:
            return ""
        return tr("xfer.stats", size=fmt_size(self.done), time=fmt_duration(self.clock() - self.t0),
                  rate=fmt_size(avg))


# ------------------------------------------------------------------------------------------------------- VMU

class VmuRow(object):
    __slots__ = ("name", "blocks", "protect", "file")

    def __init__(self, f):
        self.file = f
        self.name, self.blocks = f.name, str(f.blocks)
        self.protect = tr("yes") if f.copy_protect else ""


class VmuView(object):
    def __init__(self, slot):
        self.slot = slot
        self.present = slot.present
        self.header = "%s  %s" % (slot.slot, tr("vmu.free", n=slot.free_blocks) if slot.present else tr("vmu.empty"))
        self.rows = [VmuRow(f) for f in slot.files] if slot.present else []

    def can_delete(self, name):
        f = next((r.file for r in self.rows if r.name == name), None)
        return f is not None and not f.copy_protect


def list_backups(history_dir, slot):
    """backups of one slot, newest first: netgd.vmu's layout root/vmu_<volume>/<stamp>_<slot>.bin
    (any VMU that was in that slot), plus *.vmu / *.bin files in root/<SLOT>/"""
    out = []
    suffix = "_%s.bin" % slot.lower()
    try:
        subdirs = [os.path.join(history_dir, d) for d in os.listdir(history_dir)]
    except OSError:
        return []
    for d in subdirs:
        if not os.path.isdir(d):
            continue
        own = os.path.basename(d).upper() == slot.upper()
        for n in os.listdir(d):
            low = n.lower()
            if (own and low.endswith((".vmu", ".bin"))) or low.endswith(suffix) or ("_%s_" % slot.lower()) in low:
                out.append(os.path.join(d, n))
    return sorted(out, key=lambda p: (os.path.basename(p), p), reverse=True)


def default_history_dir():
    try:
        from netgd import vmu
        return vmu.default_backup_dir()
    except Exception:       # noqa: BLE001
        return os.path.join(config_dir(), "vmu-history")


# ------------------------------------------------------------------------------------------------------- VMU Workbench

def workbench_action(settings, probe):
    """decide how to open VMU Workbench -> ('open', url) | ('start', dir, url) | ('none',).
    probe(url) -> True when something answers at url."""
    url = settings["workbench_url"] or "http://localhost:8765/"
    if probe(url):
        return ("open", url)
    d = settings["workbench_dir"]
    if d and os.path.isfile(os.path.join(d, "serve.js")):
        return ("start", d, url)
    if d and os.path.isfile(os.path.join(d, "index.html")):
        return ("open", "file:///" + os.path.join(d, "index.html").replace("\\", "/"))
    return ("none",)


# ------------------------------------------------------------------------------------------------------- renumber (gui-sd)

def rn_fixed(entry):
    """a folder the renumber never moves (besides 01): protected, or holding a protected file (netgd-mgr's own)"""
    return bool(entry.protected) or _has_protected(entry)


def rn_pos_text(pos, status):
    if pos is not None:
        return str(pos)
    if status == gdpos.NOIMAGE:
        return tr("sd.pos.skip")
    if status == gdpos.DUP:
        return tr("sd.pos.dup")
    return "-"


def rn_error(e):
    """renumber.PlanError -> message"""
    return tr("rn.err." + e.key, **e.fmt)


def rn_state_text(journal, step=None):
    """where the folders of a stopped run are (from its journal)"""
    c = journal.counts()
    lines = [tr("rn.state", new=c.get("new", 0), tmp=c.get("tmp", 0), old=c.get("old", 0))]
    tmps = journal.at_tmp()
    if tmps:
        lines.append(tr("rn.state.tmp", names=", ".join(tmps)))
    if step is not None:
        frm = step["loc"]
        if journal.data.get("direction") == "forward":
            to = "tmp" if frm == "old" else "new"
        else:
            to = "tmp" if frm == "new" else "old"
        lines.append(tr("rn.state.step", frm=step[frm], to=step[to]))
    lines.append(tr("rn.state.journal", path=journal.path))
    return "\n".join(lines)


def rn_confirm_text(plan, journal_dir):
    ch = plan.changes()
    lines = ["  %s  ->  %s" % (f.name, new) for f, new in ch]
    return tr("rn.confirm", n=len(ch), lines="\n".join(lines), dir=journal_dir)


def rn_card_text(journal):
    """which card a journal was written for (shown before finish / undo)"""
    card = journal.data.get("card")
    host = journal.data.get("host") or "?"
    if not isinstance(card, dict):
        return tr("rn.card.unknown", host=host)
    return tr("rn.card", host=host, size=fmt_size(card.get("total_bytes") or 0), n=len(card.get("staying") or []))


def rn_mismatch_text(reasons):
    lines = [tr("rn.mismatch.head")]
    for key, fmt in reasons:
        if key == "total":
            lines.append("  " + tr("rn.mismatch.total", was=fmt_size(fmt["was"]), now=fmt_size(fmt["now"])))
        elif key == "names":
            lines.append("  " + tr("rn.mismatch.names", names=fmt["names"]))
        else:
            lines.append("  " + tr("rn.mismatch.unknown"))
    lines += ["", tr("rn.mismatch.ask")]
    return "\n".join(lines)
