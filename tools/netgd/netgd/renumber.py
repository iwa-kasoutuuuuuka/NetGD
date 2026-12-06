"""Renumber the SD card's game folders: close gaps, move a folder up / down / to a number (no Qt, no network).

  plan = Plan.from_root(root)      root: the card root in directory order, [(name, is_dir, children, fixed)]
  plan.compact() / plan.move(name, -1 | +1) / plan.move_to(name, n)
  plan.rows()                      the preview: every numbered folder, old -> new, GDmenu position before -> after
  j = Journal.create(plan, dir)    written BEFORE the first rename (%APPDATA%\\netgd\\renumber-*.json)
  run(j, rename, names)            the renames, collision-free in two phases (old -> temporary -> new)

Rules (the firmware's, see gdpos.py and common/discimg/src/slot.rs):
  - folder number 1 (01, GDmenu) and protected folders (the core's guard: netgd-mgr's own folder, ...) never move,
    and no other folder is given their numbers;
  - numbers 2..9999 (a folder name has 2..4 digits);
  - the name width follows the card: GDmenu's style ("02".."99", "100".."999", "1000"..) unless most numbered
    folders carry more leading zeros than that ("0002", "0151": four digits), then that fixed width;
  - folders that do not change keep their names; files and other folders are not touched.

Execution: phase 1 renames every changing folder to a temporary name (NGRN-xxx, not a number, so the firmware never
counts it), phase 2 renames each temporary name to its new number.  No rename ever targets a name in use.  The
journal is saved after every rename; an interrupted run (error, link lost, ARM lost, PC crash) is finished or undone
from it (run(direction="forward" | "undo")): where each folder is, is read from the card listing, the journal
only settles which of two names a folder must have when the temporary one is gone.
"""

import json
import os
import time

from . import gdpos

MIN_NUMBER = 2                  # 01 is the menu
MAX_NUMBER = gdpos.MAX_NUMBER   # 4 digits
TMP_PREFIX = "NGRN-"
JOURNAL_VERSION = 1


class PlanError(Exception):
    """a move / plan that is not allowed; `key` + `fmt` give the user-facing message (i18n rn.err.<key>)"""

    def __init__(self, key, **fmt):
        Exception.__init__(self, "%s %r" % (key, fmt))
        self.key, self.fmt = key, fmt


class RunError(Exception):
    """a run stopped: `cause` is the exception, the journal says where every folder is (in memory always; on disk
    unless `saved` is False: then the file may be one rename behind, which locate() settles from the card)"""

    def __init__(self, cause, journal, step=None, saved=True):
        Exception.__init__(self, str(cause))
        self.cause, self.journal, self.step, self.saved = cause, journal, step, saved


# ------------------------------------------------------------------------------------------------------- names

def canonical_name(n):
    """GDmenu's style: 2 digits up to 99, then 3, then 4"""
    return str(n).zfill(2)


def card_width(names):
    """0: GDmenu's style; else the fixed width most numbered folder names use ("0002", "0151" -> 4)"""
    nums = [(n, gdpos.folder_number(n)) for n in names]
    nums = [(n, v) for n, v in nums if v is not None]
    padded = [n for n, v in nums if len(n) > len(canonical_name(v))]
    if nums and len(padded) * 2 > len(nums):
        return max(len(n) for n in padded)
    return 0


def folder_name(n, width=0):
    if not 1 <= n <= MAX_NUMBER:
        raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
    return str(n).zfill(max(2, width))


# ------------------------------------------------------------------------------------------------------- the plan

class Folder(object):
    """a numbered top-level folder"""
    __slots__ = ("name", "number", "fixed", "index", "target")

    def __init__(self, name, number, fixed, index):
        self.name, self.number, self.fixed, self.index = name, number, fixed, index
        self.target = number

    def __repr__(self):
        return "Folder(%r, %d -> %d%s)" % (self.name, self.number, self.target, ", fixed" if self.fixed else "")


class Plan(object):
    def __init__(self, root, width=None):
        """root: [(name, is_dir, children [(name, is_dir)], fixed)] in directory order"""
        self.root = [(n, d, list(c or ()), bool(f)) for n, d, c, f in root]
        self.names = {n.lower() for n, _d, _c, _f in self.root}
        self.folders = []
        for i, (name, is_dir, _c, fixed) in enumerate(self.root):
            num = gdpos.folder_number(name) if is_dir else None
            if num is not None:
                self.folders.append(Folder(name, num, fixed or num == 1, i))
        self.width = card_width([f.name for f in self.folders]) if width is None else width
        self.before = gdpos.positions([(n, d, [(cn, cd) for cn, cd in c]) for n, d, c, _f in self.root])

    @classmethod
    def from_entries(cls, entries, fixed=None):
        """GUI SdEntry list; fixed(entry) -> True for folders that must not move (default: entry.protected)"""
        fx = fixed or (lambda e: bool(e.protected))
        return cls([(e.name, e.is_dir, [(c.name, c.is_dir) for c in (e.children or ())], e.is_dir and fx(e))
                    for e in entries])

    # ---- helpers
    def folder(self, name):
        for f in self.folders:
            if f.name == name:
                return f
        raise PlanError("unknown", name=name)

    def movable(self):
        return [f for f in self.folders if not f.fixed]

    def fixed_numbers(self):
        return {f.number: f.name for f in self.folders if f.fixed}

    def _order(self):
        """movable folders in their planned order"""
        return sorted(self.movable(), key=lambda f: (f.target, f.number, f.index))

    def reset(self):
        for f in self.folders:
            f.target = f.number

    def _need_movable(self, name):
        f = self.folder(name)
        if f.fixed:
            raise PlanError("fixed", name=name)
        return f

    # ---- edits
    def compact(self):
        """close the gaps: the movable folders, in their planned order, take the lowest free numbers from 2 on
        (the numbers of fixed folders are skipped); two folders with one number get two numbers"""
        fixed = self.fixed_numbers()
        n = MIN_NUMBER
        for f in self._order():
            while n in fixed:
                n += 1
            if n > MAX_NUMBER:
                raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
            f.target = n
            n += 1
        return self

    def move(self, name, delta):
        """swap places with the next movable folder above (delta -1) or below (+1) in the planned order"""
        f = self._need_movable(name)
        order = self._order()
        i = order.index(f)
        j = i + (1 if delta > 0 else -1)
        if not 0 <= j < len(order):
            raise PlanError("edge", name=name)
        o = order[j]
        if o.target == f.target:            # two names for one number: give them two numbers
            raise PlanError("dup", name=name, other=o.name)
        f.target, o.target = o.target, f.target
        return self

    def move_to(self, name, n):
        """give folder `name` number n.  A free n: just that.  A taken n: the folder there and the ones next to it
        shift by one towards the number `name` leaves (only as far as the next free number)"""
        f = self._need_movable(name)
        try:
            n = int(n)
        except (TypeError, ValueError):
            raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
        if not MIN_NUMBER <= n <= MAX_NUMBER:
            raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
        fixed = self.fixed_numbers()
        if n in fixed:
            raise PlanError("taken", num=n, name=fixed[n])
        old = f.target
        if n == old:
            return self
        step = -1 if n > old else 1
        others = [o for o in self.movable() if o is not f]
        saved = [(o, o.target) for o in self.folders]
        f.target = None
        cur, carry = n, f
        try:
            while True:
                occ = [o for o in others if o.target == cur and o is not carry]
                carry.target = cur
                if not occ:
                    break
                if len(occ) > 1:
                    raise PlanError("dup", name=occ[0].name, other=occ[1].name)
                carry = occ[0]
                cur += step
                while cur in fixed:
                    cur += step
                if not MIN_NUMBER <= cur <= MAX_NUMBER:     # cannot happen: `old` is free on the way; a guard
                    raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
        except PlanError:
            for o, t in saved:
                o.target = t
            raise
        return self

    # ---- results
    def new_name(self, f):
        return f.name if f.target == f.number else folder_name(f.target, self.width)

    def changes(self):
        """[(Folder, new name)] of the folders that are renamed"""
        return [(f, self.new_name(f)) for f in self.folders if self.new_name(f) != f.name]

    def rebase(self, root, fixed_root=True):
        """the same edits on a FRESH listing of the card (run time): every planned folder must still be there as a
        movable folder; folders that appeared meanwhile keep their numbers; then check() (a duplicate number or a
        name made meanwhile).  -> the new Plan.  Raises PlanError("stale") when the renames would differ."""
        fresh = Plan(root, width=self.width)
        for f in self.folders:
            try:
                g = fresh.folder(f.name)
            except PlanError:
                raise PlanError("stale", names=f.name)
            if g.fixed and f.target != f.number:
                raise PlanError("fixed", name=f.name)
            g.target = f.target
        fresh.check()
        if [(f.name, n) for f, n in fresh.changes()] != [(f.name, n) for f, n in self.changes()]:
            raise PlanError("stale", names=", ".join(sorted({f.name for f, _n in fresh.changes()} ^
                                                            {f.name for f, _n in self.changes()})) or "?")
        return fresh

    def check(self):
        """the plan must leave every number with one folder (unless the card already had the duplicate and
        neither moved) and no new name may hit an entry that stays"""
        by = {}
        for f in self.folders:
            by.setdefault(f.target, []).append(f)
        for num, fs in by.items():
            if len(fs) > 1 and any(x.target != x.number for x in fs):
                raise PlanError("dup", name=fs[0].name, other=fs[1].name)
            if not 1 <= num <= MAX_NUMBER:
                raise PlanError("range", lo=MIN_NUMBER, hi=MAX_NUMBER)
        changing = {f.name.lower() for f, _n in self.changes()}
        staying = self.names - changing
        for f, new in self.changes():
            if new.lower() in staying:
                raise PlanError("name_taken", name=new)
        return self

    def after(self):
        """GDmenu positions after the plan: {old name: FolderPos under the new name}"""
        ren = {f.name: n for f, n in self.changes()}
        root = [(ren.get(n, n), d, [(cn, cd) for cn, cd in c]) for n, d, c, _f in self.root]
        pos = gdpos.positions(root)
        return {old: pos[ren.get(old, old)] for old in (f.name for f in self.folders) if ren.get(old, old) in pos}

    def rows(self):
        """the preview, in planned order: dicts old, new, number, target, pos_before, pos_after, changed, fixed"""
        after = self.after()
        out = []
        for f in sorted(self.folders, key=lambda x: (x.target, x.number, x.index)):
            b, a = self.before.get(f.name), after.get(f.name)
            new = self.new_name(f)
            out.append({"old": f.name, "new": new, "number": f.number, "target": f.target,
                        "pos_before": b.position if b else None, "pos_after": a.position if a else None,
                        "status_before": b.status if b else None, "status_after": a.status if a else None,
                        "changed": new != f.name, "fixed": f.fixed})
        return out


# ------------------------------------------------------------------------------------------------------- journal

def default_dir():
    base = os.environ.get("APPDATA") or os.path.expanduser("~/.config")
    return os.path.join(base, "netgd")


def temp_names(olds, taken):
    """a temporary name per old name: not a folder number, not in use (case-insensitive), 8.3-safe"""
    used = {t.lower() for t in taken}
    out = []
    for i, old in enumerate(olds):
        k = 0
        while True:
            t = "%s%s%s" % (TMP_PREFIX, old, "" if k == 0 else chr(ord("A") + k - 1))
            if t.lower() not in used and len(t) <= 12:
                break
            k += 1
            if k > 26:                          # every suffix taken: NGR000, NGR001 ... whichever is free
                n = i
                while True:
                    t = "NGR%03d" % n
                    if t.lower() not in used:
                        break
                    n += 1
                break
        used.add(t.lower())
        out.append(t)
    return out


def plain_name(n):
    """a top-level SD name a journal may hold: no path separators, no '.' / '..', no control characters"""
    return (isinstance(n, str) and 0 < len(n) <= 64 and n not in (".", "..") and not n.startswith(" ")
            and not any(c in '/\\:*?"<>|' or ord(c) < 0x20 for c in n))


def card_mismatch(journal, names, total_bytes=None):
    """does the card look like the one the journal was written for?  -> [(reason, fmt)] ([] = it does):
    ("total", {was, now}) another capacity; ("names", {names}) entries that stayed out of the run are gone.
    A journal without a "card" record (older) gives [("unknown", {})]."""
    card = journal.data.get("card")
    if not isinstance(card, dict):
        return [("unknown", {})]
    out = []
    was = card.get("total_bytes") or 0
    if was and total_bytes and int(was) != int(total_bytes):
        out.append(("total", {"was": int(was), "now": int(total_bytes)}))
    have = {n.lower() for n in names}
    gone = [n for n in card.get("staying") or [] if isinstance(n, str) and n.lower() not in have]
    if gone:
        out.append(("names", {"names": ", ".join(gone[:10]) + (" ..." if len(gone) > 10 else "")}))
    return out


class Journal(object):
    """{"version", "created", "host", "card": {"total_bytes", "staying"}, "direction", "status",
    "steps": [{"old", "tmp", "new", "loc"}]}; card: which card it was written for (the capacity and the root
    names the run does not touch)
    status: running | done | undone | failed (stopped; resume or undo)"""

    def __init__(self, path, data):
        self.path, self.data = path, data

    @property
    def steps(self):
        return self.data["steps"]

    @property
    def status(self):
        return self.data.get("status")

    @property
    def unfinished(self):
        return self.status in ("running", "failed")

    @classmethod
    def create(cls, plan, directory, host="", clock=time.time, total_bytes=0):
        plan.check()
        ch = plan.changes()
        if not ch:
            raise PlanError("nochange")
        tmps = temp_names([f.name for f, _n in ch], plan.names | {n.lower() for _f, n in ch})
        stamp = time.strftime("%Y%m%d-%H%M%S", time.localtime(clock()))
        os.makedirs(directory, exist_ok=True)
        path = os.path.join(directory, "renumber-%s.json" % stamp)
        k = 1
        while os.path.exists(path):
            k += 1
            path = os.path.join(directory, "renumber-%s-%d.json" % (stamp, k))
        moving = {f.name.lower() for f, _n in ch}
        staying = sorted(n for n, _d, _c, _f in plan.root if n.lower() not in moving)
        data = {"version": JOURNAL_VERSION, "created": stamp, "host": host, "direction": "forward",
                "status": "running", "card": {"total_bytes": int(total_bytes or 0), "staying": staying},
                "steps": [{"old": f.name, "tmp": t, "new": n, "loc": "old"} for (f, n), t in zip(ch, tmps)]}
        j = cls(path, data)
        j.save()
        return j

    @classmethod
    def load(cls, path):
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        if not isinstance(data, dict) or data.get("version") != JOURNAL_VERSION or not isinstance(data.get("steps"), list):
            raise ValueError("not a renumber journal: %s" % path)
        for s in data["steps"]:
            if not all(isinstance(s.get(k), str) and s.get(k) for k in ("old", "tmp", "new", "loc")):
                raise ValueError("broken journal step in %s" % path)
            if s["loc"] not in ("old", "tmp", "new") or not all(plain_name(s[k]) for k in ("old", "tmp", "new")):
                raise ValueError("broken journal step in %s" % path)
        return cls(path, data)

    def save(self):
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.data, f, ensure_ascii=False, indent=1)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, self.path)

    def counts(self):
        c = {"old": 0, "tmp": 0, "new": 0}
        for s in self.steps:
            c[s["loc"]] = c.get(s["loc"], 0) + 1
        return c

    def at_tmp(self):
        return [s["tmp"] for s in self.steps if s["loc"] == "tmp"]


def list_journals(directory, unfinished=True):
    """journals in `directory`, newest first (unreadable files are skipped)"""
    try:
        names = sorted((n for n in os.listdir(directory) if n.startswith("renumber-") and n.endswith(".json")),
                       reverse=True)
    except OSError:
        return []
    out = []
    for n in names:
        try:
            j = Journal.load(os.path.join(directory, n))
        except (OSError, ValueError):
            continue
        if not unfinished or j.unfinished:
            out.append(j)
    return out


# ------------------------------------------------------------------------------------------------------- the run

def locate(journal, names):
    """where every step's folder is on the card now -> ['old' | 'tmp' | 'new' | 'missing'].
    names: the card root's current names.  The temporary name is unique, so it decides when present; without it
    the journal's last saved place is taken (or, when that was the temporary name, the next one in the run's
    direction: the rename went through and the PC stopped before saving)."""
    have = {n.lower() for n in names}
    out = []
    for s in journal.steps:
        if s["tmp"].lower() in have:
            out.append("tmp")
            continue
        loc = s["loc"]
        if loc == "tmp":
            loc = "new" if journal.data.get("direction") == "forward" else "old"
        out.append(loc if s[loc].lower() in have else "missing")
    return out


def preflight(journal, names, direction):
    """locate() and refuse a state the run cannot handle -> the places.  Raises PlanError."""
    locs = locate(journal, names)
    missing = [s["old"] for s, l in zip(journal.steps, locs) if l == "missing"]
    if missing:
        raise PlanError("stale", names=", ".join(missing))
    if "old" in locs and "new" in locs:
        raise PlanError("mixed")
    # the names the run will create must be free (or be held by a step that leaves them first)
    have = {n.lower() for n in names}
    dst = "new" if direction == "forward" else "old"
    held = {s[l].lower() for s, l in zip(journal.steps, locs)}
    for s, l in zip(journal.steps, locs):
        if l != dst and s[dst].lower() in have and s[dst].lower() not in held:
            raise PlanError("name_taken", name=s[dst])
    return locs


def run(journal, rename, names, direction="forward", check=None, on_step=None):
    """rename(old_name, new_name) does one rename on the card (top level).  names: the card root's names now.
    check(): called before every rename (raise to stop, e.g. Cancelled).  on_step(done, total, text).
    Stops on the first error: the journal is saved (status failed) and RunError raised."""
    locs = preflight(journal, names, direction)
    journal.data["direction"] = direction
    for s, l in zip(journal.steps, locs):
        s["loc"] = l
    journal.data["status"] = "running"
    try:
        journal.save()
    except OSError as e:
        raise RunError(e, journal, None, saved=False)       # nothing renamed
    src, dst = ("old", "new") if direction == "forward" else ("new", "old")
    work = [(s, src) for s in journal.steps if s["loc"] == src] + \
           [(s, "tmp") for s in journal.steps if s["loc"] in (src, "tmp")]
    total = len(work)
    for i, (s, frm) in enumerate(work):
        to = "tmp" if frm == src else dst
        if on_step:
            on_step(i, total, "%s -> %s" % (s[frm], s[to]))
        try:
            if check:
                check()
            rename(s[frm], s[to])
        except Exception as e:      # noqa: BLE001 - every failure stops the run with the journal saved
            journal.data["status"] = "failed"
            journal.data["error"] = "%s: %s" % (type(e).__name__, e)
            try:
                journal.save()
            except OSError:
                raise RunError(e, journal, s, saved=False)
            raise RunError(e, journal, s)
        s["loc"] = to
        try:
            journal.save()
        except OSError as e:        # the rename went through; the file is one step behind (locate() copes)
            journal.data["status"] = "failed"
            raise RunError(e, journal, None, saved=False)
    journal.data["status"] = "done" if direction == "forward" else "undone"
    journal.data.pop("error", None)
    try:
        journal.save()
    except OSError as e:
        raise RunError(e, journal, None, saved=False)
    if on_step:
        on_step(total, total, "")
    return journal
