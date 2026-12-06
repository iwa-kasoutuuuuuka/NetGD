#!/usr/bin/env python3
"""Helpers for the NetGD hardware test kit (build-hwkit.ps1 / hw-session.ps1).  Windows: py -3 hwkit_util.py ...

  gen OUT SIZE_MIB [--seed N]      synthetic test file (seeded pseudo-random bytes, no game data); kept when it is
                                    already there with the right size and seed tag.  Prints size / crc32 / sha256.
  sums FILE...                      size, CRC32 and SHA-256 of files (one JSON object per line)
  scan [--host H]                   read-only card overview through netgd-mgr: every root folder, its image kind,
                                    title, and for a .gdi the high-density audio tracks (CD-DA) and 2352-byte data
                                    tracks (the MvC2 shape).  Nothing is written.
  firstrange PATH SIZE_MIB [--host H] [--timeout S]
                                    the R231 old-PC check: one PUT range at offset 0 for a file of SIZE_MIB, sent like a
                                    PC from before R231 (no contig=1, a 30 s timeout), and how long the answer took.
                                    The rest of the file is never sent; the half upload is dropped by netgd-mgr at the
                                    next upload / delete / session end.
  positions [--host H] [--save OUT.json] [--titles]
                                    read-only: the card root in directory order and the GDmenu position of every
                                    numbered folder as NetGD b4 counts it (netgd/gdpos.py, the GUI's "GDmenu #"
                                    column and netgd-menu's nm_fwpos.c use the same rule).  --save keeps the listing
                                    (root entries and the children of every root folder) for `diffsnap`.
  diffsnap BEFORE.json AFTER.json [--allow NAME,NAME]
                                    compares two `positions --save` listings: exit 1 when anything outside the
                                    allowed top-level names changed (a folder renamed, added, removed, a file
                                    changed size).  The safety check around the GUI renumber test.

Read-only towards the card except `firstrange` (one 16 KiB range into PATH, which must be under /NGHWTEST/).
"""
import argparse
import hashlib
import json
import os
import random
import sys
import time
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))          # tools/netgd -> import netgd

MIB = 1 << 20


def sums(path):
    crc, h, n = 0, hashlib.sha256(), 0
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(4 * MIB), b""):
            crc = zlib.crc32(b, crc)
            h.update(b)
            n += len(b)
    return {"file": path, "size": n, "crc32": "%08X" % (crc & 0xFFFFFFFF), "sha256": h.hexdigest()}


def cmd_gen(a):
    size = a.size_mib * MIB
    tag = a.out + ".seed"
    want_tag = "seed=%d size=%d v1" % (a.seed, size)
    if os.path.exists(a.out) and os.path.getsize(a.out) == size and os.path.exists(tag):
        with open(tag) as f:
            if f.read().strip() == want_tag:
                print(json.dumps(dict(sums(a.out), kept=True)))
                return 0
    rng = random.Random(a.seed)
    tmp = a.out + ".part"
    with open(tmp, "wb") as f:
        for i in range(a.size_mib):
            blk = bytearray(rng.randbytes(MIB))
            # a readable marker at the start of every MiB (offset, seed): easy to spot a misplaced block in a dump
            mark = ("NGHW %08X seed %d " % (i * MIB, a.seed)).encode("ascii")
            blk[:len(mark)] = mark
            f.write(blk)
    os.replace(tmp, a.out)
    with open(tag, "w") as f:
        f.write(want_tag + "\n")
    print(json.dumps(dict(sums(a.out), kept=False)))
    return 0


def cmd_sums(a):
    for p in a.files:
        print(json.dumps(sums(p)))
    return 0


def _client(a):
    from netgd import client as cl
    return cl, cl.NetgdClient(a.host, a.port, timeout=a.timeout, retries=1)


def parse_gdi(text):
    """-> list of (track, lba, type, sector_size) from a .gdi (type 0 audio, 4 data)"""
    out = []
    for line in text.splitlines()[1:]:
        p = line.split()
        if len(p) >= 5 and p[0].isdigit():
            try:
                out.append((int(p[0]), int(p[1]), int(p[2]), int(p[3])))
            except ValueError:
                pass
    return out


def cmd_scan(a):
    cl, c = _client(a)
    info = c.info()
    print("netgd-mgr %s mode=%s image_types=%s" % (info.get("version"), info.get("mode"), info.get("image_types")))
    rows = []
    for e in c.ls("/"):
        if e.get("type") != "dir":
            continue
        name = e["name"]
        folder = "/" + name
        row = {"folder": name, "kind": "-", "title": "", "hd_audio": "", "data2352": "", "files": 0}
        try:
            ents = c.ls(folder)
        except cl.NetgdError as ex:
            row["title"] = "(ls failed: %s)" % ex
            rows.append(row)
            continue
        row["files"] = len(ents)
        names = {x["name"].lower(): x for x in ents if x.get("type") != "dir"}
        gdi = [n for n in names if n.endswith(".gdi")]
        if gdi:
            row["kind"] = "gdi"
        elif any(n.endswith(".cdi") for n in names):
            row["kind"] = "cdi"
        elif any(n.endswith(".cue") for n in names):
            row["kind"] = "cue"
        if "netgd-mgr.tag" in names:
            row["kind"] += "+mgrtag"
        try:
            row["title"] = (c.sd_title(folder, timeout=20) or {}).get("title") or ""
        except cl.NetgdError:
            pass
        if gdi and (names[gdi[0]].get("size") or 0) <= 8192:
            try:
                data, _ = c.read_range(folder + "/" + names[gdi[0]]["name"], 0, 8192)
                tr = parse_gdi(data.decode("latin-1"))
                row["hd_audio"] = ",".join(str(t[0]) for t in tr if t[2] == 0 and t[1] >= 45000)
                row["data2352"] = ",".join(str(t[0]) for t in tr if t[2] == 4 and t[3] == 2352 and t[1] >= 45000)
            except cl.NetgdError:
                pass
        rows.append(row)
    print("%-6s %-10s %-5s %-14s %-10s %s" % ("folder", "kind", "files", "HD audio trk", "HD 2352", "title"))
    for r in rows:
        print("%-6s %-10s %-5d %-14s %-10s %s" % (r["folder"], r["kind"], r["files"], r["hd_audio"] or "-",
                                                  r["data2352"] or "-", r["title"]))
    cdda = [r["folder"] for r in rows if r["hd_audio"]]
    raw = [r["folder"] for r in rows if r["data2352"]]
    print("candidates: CD-DA (H3) = %s ; HD 2352-byte data tracks (H2, MvC2 shape) = %s" % (" ".join(cdda) or "none",
                                                                                         " ".join(raw) or "none"))
    return 0


def cmd_firstrange(a):
    if not a.path.upper().startswith("/NGHWTEST/"):
        print("refused: firstrange writes only under /NGHWTEST/", file=sys.stderr)
        return 2
    cl, c = _client(a)
    size = a.size_mib * MIB
    data = random.Random(7).randbytes(cl.PUT_RANGE)
    q = {"path": a.path, "offset": 0, "size": size, "overwrite": 1}     # no contig=1: a PC from before R231
    h = {"X-CRC32": "%08X" % (zlib.crc32(data) & 0xFFFFFFFF), "Content-Type": "application/octet-stream"}
    t0 = time.time()
    try:
        r = c.request("PUT", "/api/sd/file", q, data, h, timeout=a.timeout, retry=False)
        dt = time.time() - t0
        print(json.dumps({"path": a.path, "size_mib": a.size_mib, "answer_s": round(dt, 2), "ok": True,
                          "have": r.get("have"), "answer": r}))
        return 0 if dt < 30.0 else 1
    except Exception as ex:                                              # timeout or refusal: report it
        dt = time.time() - t0
        print(json.dumps({"path": a.path, "size_mib": a.size_mib, "answer_s": round(dt, 2), "ok": False,
                          "error": "%s: %s" % (type(ex).__name__, ex)}))
        return 1


def snapshot(c, cl):
    """the root in directory order: [{name, type, size, children: [{name, type, size}] | None}]"""
    out = []
    for e in c.ls("/"):
        row = {"name": e.get("name"), "type": e.get("type"), "size": e.get("size"), "children": None}
        if e.get("type") == "dir":
            try:
                row["children"] = [{"name": x.get("name"), "type": x.get("type"), "size": x.get("size")}
                                   for x in c.ls("/" + e["name"])]
            except cl.NetgdError as ex:
                row["error"] = str(ex)
        out.append(row)
    return out


def snap_positions(snap):
    """gdpos.positions over a snapshot -> [FolderPos] in folder-number order"""
    from netgd import gdpos
    root = [(r["name"], r["type"] == "dir", [(x["name"], x["type"] == "dir") for x in (r.get("children") or [])])
            for r in snap]
    pos = gdpos.positions(root)
    return sorted(pos.values(), key=lambda p: (p.number, p.name))


def position_rows(snap):
    from netgd import gdpos
    rows = []
    for p in snap_positions(snap):
        if p.status == gdpos.OK:
            note = "" if p.position == p.number else "(shifted: folder %s is position %d)" % (p.name, p.position)
            rows.append((p.name, p.number, str(p.position), note))
        elif p.status == gdpos.NOIMAGE:
            rows.append((p.name, p.number, "skip", "no GDI/CDI/CUE inside: not counted"))
        else:
            rows.append((p.name, p.number, "dup", "another folder with this number comes first: never booted"))
    return rows


def diff_snap(before, after, allow=()):
    """-> list of human-readable differences outside the allowed top-level names (case-insensitive)"""
    allow = {a.lower() for a in allow}
    b = {r["name"].lower(): r for r in before if r["name"].lower() not in allow}
    a = {r["name"].lower(): r for r in after if r["name"].lower() not in allow}
    out = []
    for k in sorted(set(b) - set(a)):
        out.append("gone: /%s" % b[k]["name"])
    for k in sorted(set(a) - set(b)):
        out.append("new: /%s" % a[k]["name"])
    for k in sorted(set(a) & set(b)):
        x, y = b[k], a[k]
        if x["name"] != y["name"] or x["type"] != y["type"]:
            out.append("changed: /%s -> /%s (%s -> %s)" % (x["name"], y["name"], x["type"], y["type"]))
        elif x["type"] != "dir" and x.get("size") != y.get("size"):
            out.append("size: /%s %s -> %s" % (x["name"], x.get("size"), y.get("size")))
        elif x["type"] == "dir":
            cx = sorted((c["name"], c["type"], c.get("size")) for c in (x.get("children") or []))
            cy = sorted((c["name"], c["type"], c.get("size")) for c in (y.get("children") or []))
            if cx != cy:
                out.append("content: /%s (%d -> %d entries)" % (x["name"], len(cx), len(cy)))
    return out


def cmd_positions(a):
    cl, c = _client(a)
    snap = snapshot(c, cl)
    if a.save:
        with open(a.save, "w", encoding="utf-8") as f:
            json.dump(snap, f, indent=1)
    titles = {}
    if a.titles:
        for r in snap:
            if r["type"] == "dir":
                try:
                    titles[r["name"]] = (c.sd_title("/" + r["name"], timeout=20) or {}).get("title") or ""
                except cl.NetgdError:
                    titles[r["name"]] = ""
    print("%-6s %-6s %-8s %s" % ("folder", "number", "GDmenu#", "note / title"))
    n = 0
    for name, num, pos, note in position_rows(snap):
        print("%-6s %-6d %-8s %s" % (name, num, pos, (note + "  " + titles.get(name, "")).strip()))
        n += pos.isdigit()
    print("booted positions: %d (the firmware's 52 82 n counts only folders with an image, in number order)" % n)
    return 0


def cmd_diffsnap(a):
    with open(a.before, encoding="utf-8") as f:
        before = json.load(f)
    with open(a.after, encoding="utf-8") as f:
        after = json.load(f)
    allow = [x for x in (a.allow or "").split(",") if x]
    d = diff_snap(before, after, allow)
    for line in d:
        print("DIFF " + line)
    print("diffsnap: %d difference(s) outside %s" % (len(d), ",".join(allow) or "(nothing allowed)"))
    return 1 if d else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("out")
    g.add_argument("size_mib", type=int)
    g.add_argument("--seed", type=int, default=20261205)
    s = sub.add_parser("sums")
    s.add_argument("files", nargs="+")
    d = sub.add_parser("diffsnap")
    d.add_argument("before")
    d.add_argument("after")
    d.add_argument("--allow", default="")
    for name in ("scan", "firstrange", "positions"):
        p = sub.add_parser(name)
        if name == "firstrange":
            p.add_argument("path")
            p.add_argument("size_mib", type=int)
        if name == "positions":
            p.add_argument("--save", default="")
            p.add_argument("--titles", action="store_true")
        p.add_argument("--host", default=os.environ.get("NETGD_HOST", "192.168.10.2"))
        p.add_argument("--port", type=int, default=80)
        p.add_argument("--timeout", type=float, default=30.0)
    a = ap.parse_args(argv)
    return {"gen": cmd_gen, "sums": cmd_sums, "scan": cmd_scan, "firstrange": cmd_firstrange,
            "positions": cmd_positions, "diffsnap": cmd_diffsnap}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
