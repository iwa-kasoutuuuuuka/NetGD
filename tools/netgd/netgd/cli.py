# -*- coding: utf-8 -*-
"""`netgd` command (python -m netgd): manage the NetGD SD card and the VMUs over the BBA via netgd-mgr.

Exit codes: 0 success, 1 error, 2 stopped before the end (run the same command again to resume),
3 cancelled (answered no).
"""

import argparse
import json
import os
import sys

from . import DEFAULT_HOST, DEFAULT_PORT, __version__
from . import client as cl
from . import imgconv
from . import launch as launchmod
from . import msg
from . import ops
from . import vmu as vmumod
from . import vmufs
from .msg import human, t

EXIT_OK, EXIT_ERR, EXIT_INCOMPLETE, EXIT_CANCEL = 0, 1, 2, 3


def printable(s):
    """File names, save names and messages come from the card / VMU / Dreamcast: no terminal control sequences
    (ESC, CSI ...) reach the console through them."""
    return "".join(ch if (ch in "\n\t" or (ord(ch) >= 0x20 and not 0x7F <= ord(ch) <= 0x9F)) else "?"
                   for ch in str(s))


class Ctx(object):
    def __init__(self, a, out, err, inp):
        self.a, self.out, self.err, self.inp = a, out, err, inp
        self.client = cl.NetgdClient(a.host, a.port, timeout=a.timeout, retries=a.retries,
                                     put_inflight=getattr(a, "put_inflight", None))

    def p(self, s=""):
        print(printable(s), file=self.out)
        self.out.flush() if hasattr(self.out, "flush") else None

    def j(self, obj):
        self.p(json.dumps(obj, indent=1, ensure_ascii=False))

    def on_approval(self, info):
        print(printable(t("approve", prompt=info.get("prompt", ""))), file=self.err)

    def progress(self):
        if self.a.quiet:
            return None
        state = {"last": -1}

        def cb(done, total, *_):
            pct = int(done * 100 / total) if total else 100
            if pct != state["last"]:
                state["last"] = pct
                print("\r%3d%%  %s / %s   " % (pct, human(done), human(total)), end="", file=self.err)
                if done >= total:
                    print("", file=self.err)
        return cb


# ---------------------------------------------------------------- commands

def cmd_start(c):
    r = launchmod.start(c.a.host, c.a.port, elf=c.a.elf, dc_tool=c.a.dc_tool, wait_s=c.a.wait, cwd=c.a.pc_dir,
                        require_ping=not c.a.no_ping)
    if c.a.json:
        c.j(r.as_dict())
    elif r.started:
        c.p(t("started", pid=r.pid, drive=r.drive, log=r.log))
    else:
        c.p(t("already_running", mode=r.info.get("mode"), version=r.info.get("version")))
    return EXIT_OK


def cmd_info(c):
    i = c.client.info()
    if c.a.json:
        c.j(i)
        return EXIT_OK
    s = i.get("session") or {}
    fw = i.get("firmware") or {}
    c.p("netgd-mgr %s  (%s, %s)" % (i.get("version"), i.get("mode"), i.get("ip", c.a.host)))
    c.p("firmware : %s  sdw=%s" % (fw.get("fwstr", "?"), fw.get("sdw")))
    c.p("session  : %s  left %ss  writes %s  reset_required=%s" % (s.get("state"), s.get("left_s"), s.get("writes"),
                                                                    s.get("reset_required")))
    sd = i.get("sd")
    if sd:
        c.p("sd       : free %s / %s" % (human(sd.get("free_bytes", 0)), human(sd.get("total_bytes", 0))))
    m = i.get("mounted")
    c.p("mounted  : %s" % ((m or {}).get("folder") or "-"))
    g = i.get("guard") or {}
    c.p("protected: %s" % " ".join(g.get("protected", [])))
    vm = [v["slot"] for v in i.get("vmu", []) if v.get("present")]
    c.p("vmu      : %s" % (" ".join(vm) or "-"))
    return EXIT_OK


def cmd_send(c):
    a = c.a
    slot = a.slot if a.slot is not None else ("auto" if a.name is None else None)

    def log(key, kw):
        if key == "send_plan":
            c.p(t("send_plan", folder=kw["folder"], files=kw["files"], size=human(kw["bytes"]), via=kw["via"],
                  pc_files=kw["pc_files"], resume=t("resume_note") if kw.get("resuming") else ""))
        elif key == "estimate":
            c.p(kw["line"])
        elif key == "convert":
            c.p(t("convert", **kw))
        elif key in ("rearm", "commit", "pull"):
            if not a.quiet:
                print("", file=c.err)
            c.p(t(key, **kw) if key == "pull" else t(key))
    try:
        r = ops.send_image(c.client, a.image, slot=slot, name=a.name, title=a.title, art=a.art, mode=a.mode,
                           via=a.via, allow_fragmented=a.allow_fragmented, verify=not a.no_verify,
                           progress=c.progress(), log=log)
    except (cl.JobFailed, cl.ConnectError, cl.RearmNeeded) as e:
        report_error(c, e)
        c.p(t("send_incomplete"))
        return EXIT_INCOMPLETE
    if a.json:
        c.j(r)
    else:
        c.p(t("send_done", folder=r["folder"], size=human(r["bytes"]), sec=r["seconds"]))
    return EXIT_OK


def cmd_convert(c):
    """offline (no Dreamcast): .ccd / .mds / .iso -> disc.cdi or a GD cue set in OUTDIR, for a card reader"""
    a = c.a
    r = imgconv.convert(a.image, a.outdir, force=a.force, log=lambda k, kw: c.p(t(k, **kw)))
    if a.json:
        c.j(r)
    else:
        c.p(t("convert_done", outdir=os.path.abspath(a.outdir), kind=r["kind"], files=" ".join(r["files"]),
              title=r["title"]))
    return EXIT_OK


def cmd_install_mgr(c):
    a = c.a
    if a.untag:
        r = c.client.selftag(a.untag, remove=True, on_approval=c.on_approval)
        c.p(t("mgr_untagged" if r.get("changed") else "mgr_no_tag", folder=r.get("path", a.untag)))
        return EXIT_OK
    cdi = a.cdi or launchmod.find_mgr_cdi()
    if not cdi or not os.path.exists(cdi):
        raise launchmod.LaunchError("no_cdi", "netgd-mgr.cdi not found%s" % ((": " + cdi) if cdi else ""))
    slot = a.slot if a.slot is not None else ("auto" if a.name is None else None)

    def log(key, kw):
        if key == "send_plan":
            c.p(t("send_plan", folder=kw["folder"], files=kw["files"], size=human(kw["bytes"]), via=kw["via"],
                  pc_files=kw["pc_files"], resume=t("resume_note") if kw.get("resuming") else ""))
        elif key in ("rearm", "commit"):
            if not a.quiet:
                print("", file=c.err)
            c.p(t(key))
    try:
        r = ops.install_mgr(c.client, cdi, slot=slot, name=a.name, on_approval=c.on_approval, progress=c.progress(),
                            log=log)
    except (cl.JobFailed, cl.ConnectError, cl.RearmNeeded) as e:
        report_error(c, e)
        c.p(t("send_incomplete"))
        return EXIT_INCOMPLETE
    if a.json:
        c.j(r)
    else:
        c.p(t("mgr_installed" if r["changed"] else "mgr_already", folder=r["folder"]))
    return EXIT_OK


def cmd_ls(c):
    entries = c.client.ls(c.a.path, classify=c.a.long, titles=c.a.titles)
    if c.a.json:
        c.j(entries)
        return EXIT_OK
    for e in entries:
        name = e["name"] + ("/" if e.get("type") == "dir" else "")
        if c.a.titles and e.get("type") == "dir" and e.get("title"):
            name += "  " + e["title"]
        if c.a.long:
            c.p("%-4s %12s  %-19s %-8s %s" % ("dir" if e.get("type") == "dir" else "",
                                              "" if e.get("type") == "dir" else e.get("size", 0),
                                              e.get("mtime") or "", e.get("class", "") or "",
                                              name + ("  [protected]" if e.get("protected") else "")))
        else:
            c.p(name)
    return EXIT_OK


def cmd_get(c):
    local = ops.get(c.client, c.a.remote, c.a.local, progress=c.progress())
    c.p(t("get_done", local=local, size=human(os.path.getsize(local))))
    return EXIT_OK


def cmd_put(c):
    r = ops.put(c.client, c.a.local, c.a.remote, overwrite=c.a.overwrite, force=c.a.force, progress=c.progress(),
                on_approval=c.on_approval)
    c.p(t("put_done", path=r.get("path"), size=human(r.get("size", 0)), crc=r.get("crc32", "-")))
    return EXIT_OK


def _confirm(c, text):
    if c.a.yes:
        return True
    print(text, end="", file=c.err)
    c.err.flush() if hasattr(c.err, "flush") else None
    return _is_yes(_read_answer(c.inp))


def _read_answer(inp):
    """one line of the answer.  Piped input (`echo y | netgd rm ...`, not a TTY) is read as bytes when possible:
    PowerShell 5.1 can pipe a UTF-8 BOM or text in the console code page, which the text layer of sys.stdin
    turns into junk in front of the "y"."""
    try:
        tty = inp.isatty()
    except (AttributeError, ValueError, OSError):
        tty = False
    buf = getattr(inp, "buffer", None)
    try:
        if not tty and buf is not None:
            raw = buf.readline()
            for enc in ("utf-8-sig", "cp932", "latin-1"):
                try:
                    return raw.decode(enc)
                except UnicodeDecodeError:
                    continue
        return inp.readline() or ""
    except (OSError, ValueError):
        return ""


def _is_yes(ans):
    """y / yes / はい, case-insensitive; a BOM, quotes, spaces and control characters around it do not count"""
    ans = ans.replace("\ufeff", "").strip().strip("'\"").strip().lower()
    ans = "".join(ch for ch in ans if ch.isprintable()).strip()
    if ans in ("y", "yes", "はい"):
        return True
    ascii_only = "".join(ch for ch in ans if "a" <= ch <= "z")     # junk from a mis-decoded BOM in front
    return ascii_only in ("y", "yes") and len(ans) - len(ascii_only) <= 3


def cmd_rm(c):
    if not _confirm(c, t("confirm_rm", path=c.a.path, rec=t("confirm_rec") if c.a.recursive else "")):
        c.p(t("cancelled"))
        return EXIT_CANCEL
    r = c.client.delete(c.a.path, recursive=c.a.recursive, force=c.a.force, on_approval=c.on_approval)
    d = r.get("deleted") or {}
    c.p(t("deleted", path=r.get("path", c.a.path), files=d.get("files", 0), dirs=d.get("dirs", 0)))
    return EXIT_OK


def cmd_mv(c):
    r = c.client.rename(c.a.src, c.a.dst, overwrite=c.a.overwrite, force=c.a.force, on_approval=c.on_approval)
    c.p(t("renamed", src=r.get("from", c.a.src), dst=r.get("to", c.a.dst)))
    return EXIT_OK


def cmd_mkdir(c):
    r = c.client.mkdir(c.a.path, parents=c.a.parents)
    c.p(t("mkdir", path=r.get("path", c.a.path)))
    return EXIT_OK


def cmd_verify(c):
    r = c.client.verify(c.a.path, crc32=c.a.crc32)
    if c.a.json:
        c.j(r)
    else:
        for f in r.get("files", []):
            c.p("%-3s %-16s %12s  %s  (manifest %s)" % ("ok" if f.get("ok") else "NG", f.get("name"), f.get("size"),
                                                        f.get("crc32"), f.get("expected")))
        if "files" not in r:
            c.p("%s  %s  CRC32 %s" % (r.get("path"), r.get("size"), r.get("crc32")))
    ok = r.get("ok")
    c.p(t("verify_ok" if ok or ok is None else "verify_ng", path=c.a.path))
    return EXIT_OK if ok or ok is None else EXIT_ERR


def cmd_df(c):
    s = c.client.statfs(exact=c.a.exact)
    if c.a.json:
        c.j(s)
    else:
        c.p(t("df", free=human(s.get("free_bytes", 0)), total=human(s.get("total_bytes", 0)),
              cluster=human(s.get("cluster_bytes", 0)), est=t("df_est") if s.get("free_is_estimate") else ""))
    return EXIT_OK


def cmd_arm(c):
    r = c.client.session_arm()
    if c.a.json:
        c.j(r)
    else:
        c.p(t("armed", left=(r.get("session") or {}).get("left_s", "?")))
    return EXIT_OK


def cmd_end(c):
    r = c.client.session_end(abort=c.a.abort, exit=c.a.exit)
    if c.a.json:
        c.j(r)
    else:
        c.p(t("ended", reset=t("reset_now") if r.get("reset_required") else t("no_reset")))
    return EXIT_OK


def cmd_vmu(c):
    a = c.a
    if a.vop == "ls":
        if a.slot is None:
            slots = vmumod.list_slots(c.client)
            if a.json:
                c.j(slots)
                return EXIT_OK
            present = [s for s in slots if s.get("present")]
            if not present:
                c.p(t("vmu_none"))
            for s in present:
                c.p("%s  free %s blocks  %s files  etag %s" % (s["slot"], s.get("free", "-"), s.get("files", "-"),
                                                               s.get("etag", "-")))
            return EXIT_OK
        j = vmumod.list_files(c.client, a.slot)
        if a.json:
            c.j(j)
            return EXIT_OK
        for f in j.get("files", []):
            c.p("%-12s %-4s %3d blk  %s %s %s" % (f["name"], f.get("type"), f.get("blocks", 0),
                                                 vmufs.display_date(f.get("date")) or "----------",
                                                 "[protected]" if f.get("protected") else "", f.get("desc", "")))
        c.p("free %s blocks" % j.get("free", "-"))
        return EXIT_OK
    if a.vop == "pull":
        p = vmumod.pull(c.client, a.slot, a.name, a.output, a.fmt)
        c.p(t("saved", path=p))
        return EXIT_OK
    if a.vop == "backup":
        res = vmumod.backup(c.client, a.slots or None, a.dir)
        if not res:
            c.p(t("vmu_none"))
        for r in res:
            c.p(t("vmu_backup", slot=r["slot"], path=r["path"], same="" if r["written"] else t("vmu_same")))
        return EXIT_OK
    if a.vop == "restore":
        if not _confirm(c, "%s <- %s [y/N] " % (a.slot, a.image)):
            c.p(t("cancelled"))
            return EXIT_CANCEL
        r = vmumod.restore(c.client, a.slot, a.image, a.dir, on_approval=c.on_approval)
        c.p(t("vmu_written", slot=a.slot, backup=r["backup"]))
        return EXIT_OK
    if a.vop == "push":
        r = vmumod.push_file(c.client, a.slot, a.file, overwrite=a.overwrite, root=a.dir, on_approval=c.on_approval)
        c.p(t("vmu_written", slot=a.slot, backup=r["backup"]))
        return EXIT_OK
    if a.vop == "rm":
        if not _confirm(c, t("confirm_rm", path="%s:%s" % (a.slot, a.name), rec="")):
            c.p(t("cancelled"))
            return EXIT_CANCEL
        r = vmumod.remove(c.client, a.slot, a.name, a.dir, on_approval=c.on_approval)
        c.p(t("vmu_deleted", slot=a.slot, name=a.name, backup=r["backup"]))
        return EXIT_OK
    if a.vop == "copy":
        r = vmumod.copy(c.client, a.slot, a.to, a.names or None, a.dir, on_approval=c.on_approval)

        def n(v):                               # the DC answers a count, the spec's shape is a list of names
            return len(v) if isinstance(v, (list, tuple)) else int(v or 0)
        c.p(t("vmu_copied", src=a.slot, dst=a.to, copied=n(r.get("copied")), skipped=n(r.get("skipped")),
              backup=r["backup"]))
        return EXIT_OK
    raise AssertionError(a.vop)


# ---------------------------------------------------------------- parser

def _slot_arg(v):
    if v == "auto":
        return v
    try:
        return int(v)
    except ValueError:
        raise argparse.ArgumentTypeError("--slot: a number or auto")


def build_parser():
    ap = argparse.ArgumentParser(prog="netgd", description="NetGD manager client (SD card and VMU over the BBA)")
    ap.add_argument("--version", action="version", version="netgd " + __version__)
    ap.add_argument("--host", default=os.environ.get("NETGD_HOST", DEFAULT_HOST), help="DC IP (default %(default)s, env NETGD_HOST)")
    ap.add_argument("--port", type=int, default=int(os.environ.get("NETGD_PORT", DEFAULT_PORT)))
    ap.add_argument("--timeout", type=float, default=30.0, help="network timeout in seconds")
    ap.add_argument("--retries", type=int, default=3, help="retries of a dropped request / bad range (default 3)")
    ap.add_argument("--put-inflight", type=int, default=None, metavar="N",
                    help="upload ranges sent before the first answer is read (default: what the Dreamcast says, "
                         "2; 1 = one at a time as before R238)")
    ap.add_argument("--lang", choices=("ja", "en"), help="message language (default ja, env NETGD_LANG)")
    ap.add_argument("--json", action="store_true", help="machine-readable output where it applies")
    ap.add_argument("-q", "--quiet", action="store_true", help="no progress display")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("start", help="find netgd-mgr, or start it under dcload-ip (dc-tool-ip -x)")
    p.add_argument("--elf", help="netgd-mgr.elf (default: env NETGD_MGR_ELF or tools/netgd-mgr/netgd-mgr.elf)")
    p.add_argument("--dc-tool", help="dc-tool-ip (default: env DC_TOOL_IP, DreamSDK, PATH)")
    p.add_argument("--pc-dir", help="dc-tool-ip's working folder: its drive is /pc/ (default: current folder)")
    p.add_argument("--wait", type=float, default=20.0, help="seconds to wait for netgd-mgr (default 20)")
    p.add_argument("--no-ping", action="store_true", help="skip the ping check")
    p.set_defaults(func=cmd_start)

    p = sub.add_parser("info", help="version, session, mounted image, free space, VMUs")
    p.set_defaults(func=cmd_info)

    p = sub.add_parser("send", help="write a .gdi/.cdi, or a Redump GD-ROM .cue with its .bin files, to the SD card "
                                    "(resumable); a .ccd / .mds / self-boot .iso is converted on the PC first")
    p.add_argument("image")
    g = p.add_mutually_exclusive_group()
    g.add_argument("--slot", type=_slot_arg, help="numbered folder N, or auto (default when no --name)")
    g.add_argument("--name", help="ASCII folder name (up to 3 levels with /)")
    p.add_argument("--title", help="title for name.txt (default: name.txt next to the image, the IP.BIN title, then the image name)")
    p.add_argument("--art", metavar="PICTURE", help="box art (PNG or NETGD.ART) sent as NETGD.ART")
    p.add_argument("--mode", choices=("new", "resume", "overwrite"), default="resume")
    p.add_argument("--via", choices=("auto", "http", "pc"), default="auto",
                   help="auto: /pc/ under dcload, else HTTP (a .cue set always goes over HTTP)")
    p.add_argument("--allow-fragmented", action="store_true")
    p.add_argument("--no-verify", action="store_true", help="skip the read-back before the commit")
    p.set_defaults(func=cmd_send)

    p = sub.add_parser("convert", help="offline, no Dreamcast: convert a .ccd (+.img) / .mds (+.mdf) / self-boot .iso "
                                       "into disc.cdi, or a GD-ROM cue set, in OUTDIR (copy it to the card yourself)")
    p.add_argument("image")
    p.add_argument("outdir")
    p.add_argument("--force", action="store_true", help="replace files of an earlier conversion in OUTDIR")
    p.set_defaults(func=cmd_convert)

    p = sub.add_parser("install-mgr", help="put netgd-mgr.cdi on the SD card and mark its folder as netgd-mgr's own "
                                           "(NETGD-MGR.TAG; the Dreamcast asks for A)")
    p.add_argument("cdi", nargs="?", help="netgd-mgr.cdi (default: env NETGD_MGR_CDI or tools/netgd-mgr/netgd-mgr.cdi)")
    g = p.add_mutually_exclusive_group()
    g.add_argument("--slot", type=_slot_arg, help="numbered folder N, or auto (default)")
    g.add_argument("--name", help="ASCII folder name directly under the root")
    g.add_argument("--untag", metavar="FOLDER", help="remove the mark from FOLDER instead (e.g. /170; the Dreamcast asks for A)")
    p.set_defaults(func=cmd_install_mgr)

    p = sub.add_parser("ls", help="list an SD folder")
    p.add_argument("path", nargs="?", default="/")
    p.add_argument("-l", "--long", action="store_true", help="sizes, dates, image state")
    p.add_argument("--titles", action="store_true",
                   help="game titles of the folders (IP.BIN / name.txt; slow on a full card: the DC reads each image)")
    p.set_defaults(func=cmd_ls)

    p = sub.add_parser("get", help="download an SD file")
    p.add_argument("remote")
    p.add_argument("local", nargs="?")
    p.set_defaults(func=cmd_get)

    p = sub.add_parser("put", help="upload a file to the SD card")
    p.add_argument("local")
    p.add_argument("remote")
    p.add_argument("--overwrite", action="store_true")
    p.add_argument("--force", action="store_true", help="GDEMU.ini only (the Dreamcast asks too)")
    p.set_defaults(func=cmd_put)

    p = sub.add_parser("rm", help="delete a file or folder")
    p.add_argument("path")
    p.add_argument("-r", "--recursive", action="store_true")
    p.add_argument("-y", "--yes", action="store_true", help="do not ask")
    p.add_argument("--force", action="store_true", help="GDEMU.ini only (the Dreamcast asks too)")
    p.set_defaults(func=cmd_rm)

    p = sub.add_parser("mv", help="rename / move on the SD card")
    p.add_argument("src")
    p.add_argument("dst")
    p.add_argument("--overwrite", action="store_true")
    p.add_argument("--force", action="store_true")
    p.set_defaults(func=cmd_mv)

    p = sub.add_parser("mkdir", help="create a folder")
    p.add_argument("path")
    p.add_argument("-p", "--parents", action="store_true")
    p.set_defaults(func=cmd_mkdir)

    p = sub.add_parser("verify", help="check an image folder against NETGD.MF, or a file's CRC32")
    p.add_argument("path")
    p.add_argument("--crc32", help="expected CRC32 of a file (8 hex digits)")
    p.set_defaults(func=cmd_verify)

    p = sub.add_parser("df", help="free space")
    p.add_argument("--exact", action="store_true", help="count the FAT (slow on big cards)")
    p.set_defaults(func=cmd_df)

    p = sub.add_parser("arm", help="start the SD write session again (after `end`, or when it was lost)")
    p.set_defaults(func=cmd_arm)

    p = sub.add_parser("end", help="end the SD session (DISARM); then reset the Dreamcast")
    p.add_argument("--abort", action="store_true", help="stop a running transfer first")
    p.add_argument("--exit", action="store_true", help="under dcload: return to dcload afterwards")
    p.set_defaults(func=cmd_end)

    p = sub.add_parser("vmu", help="VMU saves: ls, pull, backup, restore, push, rm, copy")
    vs = p.add_subparsers(dest="vop", required=True)
    q = vs.add_parser("ls")
    q.add_argument("slot", nargs="?")
    q = vs.add_parser("pull")
    q.add_argument("slot")
    q.add_argument("name", nargs="?", help="one file (default: the whole VMU as .bin)")
    q.add_argument("-o", "--output")
    q.add_argument("--fmt", choices=("dci", "raw"), default="dci")
    q = vs.add_parser("backup")
    q.add_argument("slots", nargs="*")
    q.add_argument("--dir", help="backup folder (default %%LOCALAPPDATA%%\\netgd\\vmu-backup, env NETGD_BACKUP_DIR)")
    q = vs.add_parser("restore")
    q.add_argument("slot")
    q.add_argument("image")
    q.add_argument("-y", "--yes", action="store_true")
    q.add_argument("--dir")
    q = vs.add_parser("push")
    q.add_argument("slot")
    q.add_argument("file", help=".dci, or a raw .vms (written as a data file)")
    q.add_argument("--overwrite", action="store_true")
    q.add_argument("--dir")
    q = vs.add_parser("rm")
    q.add_argument("slot")
    q.add_argument("name")
    q.add_argument("-y", "--yes", action="store_true")
    q.add_argument("--dir")
    q = vs.add_parser("copy", help="VMU to VMU on the Dreamcast (copy-protected saves are refused)")
    q.add_argument("slot", help="source slot")
    q.add_argument("to", help="destination slot")
    q.add_argument("names", nargs="*", help="files to copy (default: everything that may be copied)")
    q.add_argument("--dir")
    p.set_defaults(func=cmd_vmu, dir=None)
    return ap


def report_error(c, e):
    if isinstance(e, cl.ConnectError) and e.status == 0:
        text = t("connect_fail", host="%s:%d" % (c.a.host, c.a.port))
    elif isinstance(e, cl.NetgdError):
        dc = (e.body or {}).get("message") or ""
        if e.code in msg.DC_FIRST:          # the DC's own message first ("not NetGD (52 00)" ...), then the hint
            text = msg.describe_error(e.code, dc, e.body)
        else:
            text = msg.describe_error(e.code, "", e.body) + ((" (%s)" % dc) if dc else "")
        if not e.code:
            text = str(e)
    elif isinstance(e, launchmod.LaunchError):
        text = msg.describe_error(e.code) + "\n" + str(e)
    else:
        text = str(e)
    print(printable(t("error", msg=text)), file=c.err)


def main(argv=None, out=None, err=None, inp=None):
    a = build_parser().parse_args(argv)
    msg.set_lang(a.lang)
    c = Ctx(a, out or sys.stdout, err or sys.stderr, inp or sys.stdin)
    try:
        return a.func(c)
    except (cl.NetgdError, launchmod.LaunchError, ops.ImageError, ops.ManifestError, imgconv.ConvError, OSError,
            ValueError) as e:
        report_error(c, e)
        return EXIT_ERR
    except KeyboardInterrupt:
        print("", file=c.err)
        c.p(t("cancelled"))
        return EXIT_INCOMPLETE if a.cmd == "send" else EXIT_CANCEL


if __name__ == "__main__":
    sys.exit(main())
