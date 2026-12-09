"""Higher-level operations on top of NetgdClient: send a game image, copy files.

Image checks, 8.3 names, name.txt / NETGD.ART and the manifest come from tools/netgd-send (netgd_send), imported
here, never copied: a folder written by `netgd send` is byte-identical to one written by netgd-recv / the menu.
"""

import os
import re
import sys
import time

from . import client as cl
from . import cue as cuemod
from . import imgconv
from . import paths

_SEND_DIR = os.environ.get("NETGD_SEND_PATH") or os.path.join(
    os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "netgd-send")
if _SEND_DIR not in sys.path:
    sys.path.insert(0, _SEND_DIR)

from netgd_send import estimate as estmod  # noqa: E402
from netgd_send import image as imgmod  # noqa: E402
from netgd_send import job as jobmod  # noqa: E402
from netgd_send import push as pushmod  # noqa: E402
from netgd_send.manifest import CueNameError, FileEntry, Manifest, ManifestError  # noqa: E402

ImageError = imgmod.ImageError
__all__ = ["ImagePlan", "plan_image", "choose_slot", "send_image", "get", "put", "estimate_lines", "ImageError",
           "ManifestError"]


class ImagePlan(object):
    """What goes onto the card: kind ("gdi"/"cdi"/"cue"), descriptor name and the netgd_send.push.PushFile list
    (path = a local file, or data = bytes held in memory: the rewritten .gdi, name.txt, NETGD.ART).
    A "cue" plan goes up as an image job of type cue when the DC lists "cue" in /api/info image_types (LOG R230:
    NETGD.MF, 8 MiB checkpoints, the .cue committed last as DISC.CUE); an older netgd-mgr gets its files as plain
    files, the .cue last (_send_cue).
    A .ccd / .mds / .iso is converted on the PC first (netgd.imgconv, LOG R248): `converted` then holds the result
    (a temporary CDI, or a GD cue set held in memory around the .iso); cleanup() removes the temporary files."""

    def __init__(self, image, kind, descriptor, files, folder=None, converted=None):
        self.image, self.kind, self.descriptor, self.files, self.folder = image, kind, descriptor, files, folder
        self.converted = converted

    def cleanup(self):
        if self.converted is not None:
            self.converted.cleanup()

    def pc_files(self):
        """the PC files this send reads from the user's folders (for a converted image: the source image files and
        a name.txt next to them, not the temporary CDI)"""
        if self.converted is None:
            return [f.path for f in self.files if f.path]
        tmp = self.converted.tmpdir
        own = [f.path for f in self.files
               if f.path and not (tmp and os.path.abspath(f.path).startswith(os.path.abspath(tmp) + os.sep))]
        return list(self.converted.sources) + [p for p in own if p not in self.converted.sources]

    def manifest(self, folder=None):
        m = Manifest(folder or self.folder, self.kind, [FileEntry(f.size, f.crc, f.name) for f in self.files],
                     self.descriptor)
        m.validate()
        return m

    def total_bytes(self):
        return sum(f.size for f in self.files)


IP_BIN_MAGIC = b"SEGA SEGAKATANA "
IP_BIN_TITLE = 0x80     # "software name", 128 bytes of space-padded ASCII
GENERIC_STEMS = ("disc", "disk", "image", "gdrom", "gd-rom", "cd", "cdrom", "dc", "track01", "track03")


def ip_bin_title(image):
    """The game title from IP.BIN, read on the PC: sector 0 of the data track at LBA 45000 (the start of the
    high-density area; else track 3 or later, else the first data track) of a .gdi, or of a Redump .cue's first data
    track after REM HIGH-DENSITY AREA (at its INDEX 01), offset 0x80.  None for a .cdi, when the track cannot be read
    or is not a Dreamcast IP.BIN."""
    low = image.lower()
    if low.endswith(".cue"):
        try:
            where = cuemod.boot_sector(cuemod.read_cue(image))
        except (cuemod.CueError, OSError):
            return None
        if where is None:
            return None
        path, off, sector = where
    elif low.endswith(".gdi"):
        try:
            gdi = imgmod.check_gdi(image)
        except (ImageError, OSError):
            return None
        data = [t for t in gdi.tracks if t.ctrl == 4]     # like netgd-mgr: the data track at LBA 45000 (the start
        data = ([t for t in data if t.lba == 45000]        # of the high-density area), else track 3 or later,
                or [t for t in data if t.number >= 3] or data)    # else the first data track
        if not data:
            return None
        path, off, sector = data[0].path, 0, data[0].sector
    else:
        return None
    try:
        with open(path, "rb") as f:
            f.seek(off)
            raw = f.read(sector)
    except OSError:
        return None
    return _ip_bin_text(raw, sector)


def _ip_bin_text(raw, sector):
    if sector == 2048:
        user = raw
    elif sector == 2336:      # mode 2 without sync + header: 8-byte subheader, then the data
        user = raw[8:]
    else:                       # raw 2352: sync + header, then mode 1 data at 16, mode 2 (form 1) at 24
        user = raw[24:] if len(raw) > 15 and raw[15] == 2 else raw[16:]
    if len(user) < IP_BIN_TITLE + 128 or not user.startswith(IP_BIN_MAGIC):
        return None
    text = "".join(chr(b) if 0x20 <= b < 0x7F else " " for b in user[IP_BIN_TITLE:IP_BIN_TITLE + 128])
    text = " ".join(text.split())
    return text or None


def default_title(image):
    """name.txt when nothing else gives one: the IP.BIN title, else the image's file name, or its folder name
    when the file name says nothing (`disc.gdi`, `game.cdi`, ...)"""
    t = ip_bin_title(image)
    if t:
        return t
    path = os.path.abspath(image)
    stem = os.path.splitext(os.path.basename(path))[0]
    folder = os.path.basename(os.path.dirname(path))
    if folder and stem.lower() in GENERIC_STEMS:
        return folder
    return stem


def plan_image(image, slot=None, name=None, title=None, art=None, log=None):
    """Check the image and hash its files (nothing is sent).  slot: int, "auto" or None; name: ASCII folder.
    art: a picture path (PNG) or a finished NETGD.ART; None = no box art.  folder is None for slot="auto".
    title: name.txt; None = a name.txt next to the image, else default_title().
    A .ccd / .mds / .iso is converted first (_plan_converted; log(key, fields) gets "convert")."""
    art_bytes = None
    if art:
        from netgd_send import art as artmod
        art_bytes = artmod.make_art(art)
    if imgconv.convertible(image):
        return _plan_converted(image, slot, name, title, art_bytes, log)
    if title is None and not pushmod.sibling_name_txt(image) and os.path.isfile(image):
        title = default_title(image)
    if str(image).lower().endswith(".cue"):
        kind, desc, files = plan_cue(image, title=title, art=art_bytes)
    else:
        kind, desc, files = pushmod.plan_push(image, title=title, art=art_bytes)
    folder = None
    if slot != "auto":
        folder = imgmod.folder_name(slot, name, image)
    elif name is not None:
        raise ImageError("use either --slot or --name, not both")
    return ImagePlan(os.path.abspath(image), kind, desc, files, folder)


CUE_DESCRIPTOR = "disc.cue"


def _title_default(image, conv_title):
    if conv_title:
        return conv_title
    path = os.path.abspath(image)
    stem = os.path.splitext(os.path.basename(path))[0]
    folder = os.path.basename(os.path.dirname(path))
    return folder if folder and stem.lower() in GENERIC_STEMS else stem


def _plan_converted(image, slot, name, title, art, log):
    """A .ccd / .mds / .iso (LOG R248): converted on the PC (netgd.imgconv.prepare), then planned like a .cdi
    (kind "cdi": the temporary disc.cdi) or a GD cue set (kind "cue": track01.bin / track02.raw / disc.cue from
    memory, the .iso itself as track03.iso).  The conversion is deterministic, so a send that stopped resumes
    against the same NETGD.MF.  name.txt: title, else a name.txt next to the image, else the IP.BIN title, else
    the image's name."""
    if not os.path.isfile(image):
        raise ImageError("%s not found" % image)
    try:
        conv = imgconv.prepare(image, log=log)
    except imgconv.ConvError as e:
        raise ImageError(str(e))
    try:
        own = pushmod.sibling_name_txt(image)
        if title is None and not own:
            title = _title_default(image, conv.title)
        name_file = (pushmod.PushFile(pushmod.NAME_TXT, None, (pushmod.ascii_title(title) + "\n").encode("ascii"))
                     if title is not None else pushmod.PushFile(pushmod.NAME_TXT, own, None))
        if conv.kind == "cdi":
            kind, desc, files = pushmod.plan_push(conv.path, title="-", art=art)
            files = [f for f in files if f.name != pushmod.NAME_TXT] + [name_file]
        else:
            files = [pushmod.PushFile(n, p, d) for n, p, d in conv.files]
            sizes = dict((f.name, f.size) for f in files)
            try:
                _rows, hd, _names = cuemod.parse(conv.cue_text, sizes.get)
            except cuemod.CueError as e:          # the generated sheet always parses; kept as a guard
                raise ImageError(str(e))
            assert hd
            if any(f.size > cuemod.MAX_FILE_SIZE for f in files):
                raise ImageError("%s is larger than %d bytes (FAT32 limit)" % (image, cuemod.MAX_FILE_SIZE))
            if art is not None:
                from netgd_send import art as artmod
                files.append(pushmod.PushFile(artmod.FILE_NAME, None, art))
            files.append(name_file)
            files.append(pushmod.PushFile(CUE_DESCRIPTOR, None, conv.cue_text.encode("ascii")))
            kind, desc = "cue", CUE_DESCRIPTOR
        folder = None
        if slot != "auto":
            folder = imgmod.folder_name(slot, name, image)
        elif name is not None:
            raise ImageError("use either --slot or --name, not both")
    except BaseException:
        conv.cleanup()
        raise
    return ImagePlan(os.path.abspath(image), kind, desc, files, folder, converted=conv)


def plan_cue(image, title=None, art=None):
    """A Redump GD-ROM .cue: (kind "cue", descriptor, [PushFile]) in upload order -- every .bin under the very name the
    cue gives it (the firmware looks the FILE names up in the folder, 8.3 first, then the long name), name.txt,
    NETGD.ART, then the .cue itself as disc.cue, unchanged, last (so the firmware sees an image only when every file is
    there: as an image job the .cue is DISC.NGP until the commit renames it DISC.CUE)."""
    try:
        sheet = cuemod.read_cue(image)
    except cuemod.CueError as e:
        raise ImageError(str(e))
    files = [pushmod.PushFile(f.name, f.path, None) for f in sheet.files]
    if art is not None:
        from netgd_send import art as artmod
        files.append(pushmod.PushFile(artmod.FILE_NAME, None, art))
    if title is not None:
        files.append(pushmod.PushFile(pushmod.NAME_TXT, None, (pushmod.ascii_title(title) + "\n").encode("ascii")))
    else:
        own = pushmod.sibling_name_txt(image)
        if own:
            files.append(pushmod.PushFile(pushmod.NAME_TXT, own, None))
        else:
            stem = os.path.splitext(os.path.basename(image))[0]
            files.append(pushmod.PushFile(pushmod.NAME_TXT, None, (pushmod.ascii_title(stem) + "\n").encode("ascii")))
    files.append(pushmod.PushFile(CUE_DESCRIPTOR, os.path.abspath(image), None))
    return "cue", CUE_DESCRIPTOR, files


def cue_jobs(info):
    """does this netgd-mgr take cue manifests in POST /api/sd/image (/api/info image_types, LOG R230)"""
    return "cue" in (info.get("image_types") or ())


def choose_slot(client, plan, cue_job=False):
    """--slot auto: an unfinished numbered folder holding this same manifest is resumed first, otherwise the lowest
    free number from 02 (01 is the menu).  Returns (folder, resuming).  A cue plan sent as plain files (cue_job
    False: an older netgd-mgr) has no manifest: _choose_cue_slot."""
    if plan.kind == "cue" and not cue_job:
        return _choose_cue_slot(client, plan)
    entries = client.ls("/", classify=True)
    used = set()
    partial = []
    for e in entries:
        if e.get("type") == "dir" and re.fullmatch(r"\d{2,4}", e["name"]) and int(e["name"]) >= 1:
            used.add(int(e["name"]))
            if e.get("class") == "partial" and int(e["name"]) >= 2:
                partial.append(e["name"])
    for nm in sorted(partial, key=int):
        try:
            pr = client.probe("/" + nm)
        except cl.NetgdError:
            continue
        mf = pr.get("mf_crc")
        if mf and int(mf, 16) == plan.manifest(nm).crc():
            return nm, True
    return imgmod.slot_folder(pushmod.first_free_slot(used)), False


def _choose_cue_slot(client, plan, cue_complete=False):
    """--slot auto for a cue set: a numbered folder (class "other": no .gdi/.cdi, no unfinished image job) that holds
    nothing but files of this very set -- an earlier send that stopped, or a finished one -- is used again; otherwise
    the lowest free number from 02.  cue_complete: the DC classes a folder with a .cue "complete" (R230), so finished
    sets are looked for there too (an older DC classes them "other"; its "complete" folders hold a .gdi/.cdi)."""
    entries = client.ls("/", classify=True)
    used, cand = set(), []
    classes = ("other", "complete") if cue_complete else ("other",)
    for e in entries:
        if e.get("type") == "dir" and re.fullmatch(r"\d{2,4}", e["name"]) and int(e["name"]) >= 1:
            used.add(int(e["name"]))
            if e.get("class", "other") in classes and int(e["name"]) >= 2:
                cand.append(e["name"])
    want = {f.name.lower(): f for f in plan.files}
    for nm in sorted(cand, key=int):
        folder = "/" + nm
        try:
            ents = [e for e in client.ls(folder)]
        except cl.NetgdError:
            continue
        have = {e["name"].lower(): e for e in ents if e["name"].lower() != paths.TMP_NAME.lower()}
        if not have or any(k not in want or e.get("type") == "dir" for k, e in have.items()):
            continue
        # a finished set or an unfinished one (a half-written file is only ~NGTMP.$$$): every file there must be
        # exactly ours -- disc.cue too, but an identical disc.cue alone is not enough (cue sheets with generic
        # names like track01.bin are the same text for different discs).  The disc.cue (small) is compared first.
        hard = sorted((k for k in have if k not in _SOFT_NAMES), key=lambda k: k != CUE_DESCRIPTOR.lower())
        if hard and all(_same_file(client, folder, want[k], have[k]) for k in hard):
            plan.verified = set(hard)
            return nm, True
    return imgmod.slot_folder(pushmod.first_free_slot(used)), False


# files of a cue folder that belong to NetGD, not to the disc: replaced freely when they differ
_SOFT_NAMES = ("name.txt", "netgd.art")


def _same_file(client, folder, f, e):
    """is the card file (listing entry e in folder) exactly the planned file f: same size and CRC32 (read on the DC)"""
    if e is None or e.get("type") == "dir" or int(e.get("size", -1)) != f.size:
        return False
    try:
        return bool(client.verify(paths.join(folder, f.name), crc32=f.crc).get("ok"))
    except cl.NetgdError:
        return False


def default_pc_drive(default=None):
    """The drive dc-tool-ip serves as /pc/ (from netgd.launch's state file, else the current drive)."""
    from . import launch
    st = launch.read_state() or {}
    d = st.get("drive") or default or os.path.splitdrive(os.getcwd())[0]
    return d.lower()


def _pc_source(path, drive):
    if os.path.splitdrive(os.path.abspath(path))[0].lower() != drive:
        return None
    try:
        return "pc:" + jobmod.to_pc_path(path)
    except jobmod.JobError:
        return None


def estimate_lines(plan, via):
    if via == "pc":
        return estmod.format_estimate(plan.total_bytes(), len(plan.files))
    return []


def _emit(log, key, **kw):
    if log:
        log(key, kw)


def send_image(client, image, slot="auto", name=None, title=None, art=None, mode="resume", via="auto",
               allow_fragmented=False, verify=True, pc_drive=None, progress=None, log=None, plan=None):
    """Write a .gdi/.cdi to the SD card (spec 11.3), or a Redump GD-ROM .cue with its .bin files: an image job of
    type cue when the DC takes one (cue_jobs, LOG R230), else plain files (_send_cue, LOG R228).  Resumable: running
    it again continues.

    via: "http" (the PC sends everything), "pc" (files on the /pc/ drive are pulled by the DC under dcload;
    in-memory files still go over HTTP), "auto" (pc under dcload unless /api/info says pc_sources: false, else http).
    progress(done_bytes, total_bytes, file_name); log(key, fields) for messages.
    Returns {"folder", "files", "bytes", "resumed", "via", "seconds", "job"}.  Raises client errors."""
    t0 = time.monotonic()
    if name is not None and slot == "auto":
        slot = None
    elif slot is None and name is None:
        slot = "auto"
    plan = plan or plan_image(image, slot=slot, name=name, title=title, art=art, log=log)
    try:
        return _send_plan(client, plan, mode, via, allow_fragmented, verify, pc_drive, progress, log, t0)
    finally:
        plan.cleanup()          # a converted image's temporary files (LOG R248); the next send converts again


def _send_plan(client, plan, mode, via, allow_fragmented, verify, pc_drive, progress, log, t0):
    info = client.info()
    if plan.kind == "cue":
        job = cue_jobs(info)
        why = "this netgd-mgr takes a .cue set over HTTP only (use --via http or auto)"
        if job:
            try:
                plan.manifest(plan.folder or "02")      # names the DC's cue rules refuse: plain files, as before
            except CueNameError as e:                   # (any other manifest error is raised as for a .gdi)
                job = False
                why = "%s: this cue set goes as plain files, over HTTP only (use --via http or auto)" % e
                _emit(log, "cue_plain", reason=str(e))
        if job and plan.folder is not None and mode == "resume" and _legacy_cue_folder(client, plan.folder):
            job = False                                 # a folder an R228 send filled with plain files: go on so
            why = "/%s was started as plain files: it goes on over HTTP only (use --via http or auto)" % plan.folder
            _emit(log, "cue_plain", reason="plain-file folder")
        if not job:
            if via == "pc":
                raise ImageError(why)
            return _send_cue(client, plan, info, mode, verify, progress, log, t0)
    dcload = info.get("mode") == "dcload"
    # pc_sources false: started from dcload-ip, but KOS networking owns the BBA, so the DC cannot read /pc/
    # (netgd-mgr 2026-12-04); an older DC build has no such field
    pc_ok = dcload and info.get("pc_sources", True) is not False
    if via == "auto":
        via = "pc" if pc_ok else "http"
    if via == "pc" and not pc_ok:
        if dcload:
            raise cl.NoDcload("netgd-mgr cannot read /pc/ (pc_sources: false): use --via http", 409, "no_dcload")
        raise cl.NoDcload("netgd-mgr is not running under dcload: use --via http", 409, "no_dcload")
    resuming = False
    if plan.folder is None:
        folder, resuming = choose_slot(client, plan, cue_job=True)
        plan.folder = folder
    m = plan.manifest()
    folder_path = paths.norm_path("/" + m.image)
    g = info.get("guard") or {}
    hit = paths.guard(folder_path, "write", g.get("mounted"), g.get("self"))
    if hit and hit[0] == "protected":
        raise cl.Protected("%s is protected (%s)" % (folder_path, hit[1]), 403, "protected",
                           {"error": "protected", "path": folder_path, "reason": hit[1]})
    drive = (pc_drive or default_pc_drive()).lower()
    sources = []
    for f in plan.files:
        src = _pc_source(f.path, drive) if (via == "pc" and f.path) else None
        sources.append(src or "http")
    _emit(log, "send_plan", folder=folder_path, files=len(plan.files), bytes=plan.total_bytes(), via=via,
          resuming=resuming, pc_files=sum(1 for s in sources if s != "http"))
    for ln in estimate_lines(plan, via if any(s != "http" for s in sources) else "http"):
        _emit(log, "estimate", line=ln)
    text = m.render()
    total = plan.total_bytes()
    rearms = 0
    stale = 0
    while True:
        try:
            try:
                j = client.image_begin(text, sources, mode, allow_fragmented)
            except cl.Busy as e:
                # The Dreamcast keeps one image job.  One left open by an interrupted send into this same folder
                # (the program was closed or killed, the connection dropped) is stopped here, and the send goes on
                # from its checkpoint; any other unfinished job stays a `busy` error.
                stale += 1
                if stale > 1 or not _stop_own_stale_job(client, (e.body or {}).get("job"), folder_path):
                    raise
                _emit(log, "stale_job", job=(e.body or {}).get("job"))
                resuming = True
                continue
            resumed = bool(j.get("resumed")) or resuming
            j = _drive_job(client, j, plan, total, progress, verify, log)
            return {"folder": folder_path, "files": len(plan.files), "bytes": total, "resumed": resumed, "via": via,
                    "seconds": round(time.monotonic() - t0, 2), "job": j.get("job"), "kind": plan.kind}
        except cl.RearmNeeded:
            rearms += 1
            if rearms > 1:
                raise
            _emit(log, "rearm")
            client.session_arm()
            mode = "resume"


def _legacy_cue_folder(client, folder):
    """does the folder hold files but no NETGD.MF (a cue set sent as plain files before R230, or anything else):
    the image job would refuse it in resume mode, _send_cue goes on with it or names what is foreign"""
    try:
        pr = client.probe(paths.norm_path("/" + folder))
    except cl.NetgdError:
        return False
    return bool(pr.get("exists")) and int(pr.get("nfiles") or 0) > 0 and not pr.get("has_mf") \
        and not pr.get("has_subdir")


def _send_cue(client, plan, info, mode, verify, progress, log, t0):
    """A cue/bin set as plain files (PUT /api/sd/file, CRC-checked, range by range), for a netgd-mgr whose image job
    takes only gdi/cdi manifests (no "cue" in /api/info image_types).  The .bin files, name.txt and NETGD.ART first, disc.cue last: the firmware sees an image in the
    folder only once every file is there.  Resumable: a file already on the card with the same size and CRC32
    (POST /api/sd/verify) is not sent again, and a file the Dreamcast still holds half-written goes on from there.
    mode: "resume" (the folder may hold only files of this set), "new" (the folder must be missing or empty),
    "overwrite" (the folder is deleted first).  verify: read every written file back and compare its CRC32."""
    resuming = False
    if plan.folder is None:
        if mode == "resume":
            plan.folder, resuming = _choose_cue_slot(client, plan, cue_complete=cue_jobs(info))
        else:
            used = set()
            for e in client.ls("/"):
                if e.get("type") == "dir" and re.fullmatch(r"\d{2,4}", e["name"]) and int(e["name"]) >= 1:
                    used.add(int(e["name"]))
            plan.folder = imgmod.slot_folder(pushmod.first_free_slot(used))
    imgmod.validate_image_path(plan.folder)
    folder_path = paths.norm_path("/" + plan.folder)
    g = info.get("guard") or {}
    hit = paths.guard(folder_path, "write", g.get("mounted"), g.get("self"))
    if hit and hit[0] == "protected":
        raise cl.Protected("%s is protected (%s)" % (folder_path, hit[1]), 403, "protected",
                           {"error": "protected", "path": folder_path, "reason": hit[1]})
    total = plan.total_bytes()
    rearms = 0
    while True:
        try:
            r = _send_cue_once(client, plan, folder_path, mode, verify, progress, log, total, resuming)
            r["seconds"] = round(time.monotonic() - t0, 2)
            return r
        except cl.RearmNeeded:
            rearms += 1
            if rearms > 1:
                raise
            _emit(log, "rearm")
            client.session_arm()
            mode = "resume"
            resuming = True


def _send_cue_once(client, plan, folder_path, mode, verify, progress, log, total, resuming):
    want = {f.name.lower(): f for f in plan.files}
    have = {}
    try:
        st = client.stat(folder_path)
    except cl.NotFound:
        st = None
    if st is not None and st.get("type") != "dir":
        raise cl.Exists("%s is a file" % folder_path, 409, "exists", {"error": "exists", "path": folder_path})
    if st is not None:
        for e in client.ls(folder_path):
            have[e["name"].lower()] = e
        have.pop(paths.TMP_NAME.lower(), None)
        foreign = sorted(e["name"] for k, e in have.items() if k not in want or e.get("type") == "dir")
        if have and mode == "overwrite":
            _emit(log, "cue_clear", folder=folder_path)
            client.delete(folder_path, recursive=True)
            st, have = None, {}
        elif have and mode == "new":
            raise cl.Exists("%s is not empty" % folder_path, 409, "exists",
                            {"error": "exists", "path": folder_path, "detail": "not_empty"})
        elif foreign:
            raise cl.Exists("%s already holds something else (%s)" % (folder_path, ", ".join(foreign[:4])), 409,
                            "exists", {"error": "exists", "path": folder_path, "detail": "foreign",
                                       "names": foreign[:16]})
    resumed = resuming or bool(have)
    _emit(log, "send_plan", folder=folder_path, files=len(plan.files), bytes=total, via="http", resuming=resumed,
          pc_files=0)
    if st is None:
        client.mkdir(folder_path)
    # which files are already there, complete.  A file under its own name is always a finished one (the DC writes
    # an upload as ~NGTMP.$$$ and renames it only when it is complete), so one that differs belongs to another disc
    # (generic names like track01.bin) or to an older dump: never replaced in resume mode.
    verified = getattr(plan, "verified", None) or set()
    todo, differ = [], []
    for f in plan.files:
        k = f.name.lower()
        e = have.get(k)
        if e is not None and (k in verified and int(e.get("size", -1)) == f.size
                              or _same_file(client, folder_path, f, e)):
            continue
        if e is not None and k not in _SOFT_NAMES:
            differ.append(e["name"])
        todo.append(f)
    if differ:
        raise cl.Exists("%s holds a different disc: %s differ from this set; nothing was written. Choose another "
                        "folder, or replace the folder with --mode overwrite" % (folder_path, ", ".join(differ[:4])),
                        409, "exists", {"error": "exists", "path": folder_path, "detail": "different_disc",
                                        "names": differ[:16]})
    desc = want[CUE_DESCRIPTOR.lower()]
    if todo and desc not in todo and any(f is not desc for f in todo):
        todo.append(desc)               # a .bin changes: the .cue goes away first and comes back last
    if desc in todo and CUE_DESCRIPTOR.lower() in have:
        client.delete(paths.join(folder_path, have[CUE_DESCRIPTOR.lower()]["name"]))
    todo_set = set(id(f) for f in todo)
    done = sum(f.size for f in plan.files if id(f) not in todo_set)
    if progress:
        progress(done, total, None)
    for f in plan.files:
        if id(f) not in todo_set:
            continue
        target = paths.join(folder_path, f.name)
        start = done

        def cb(d, _t, start=start, name=f.name):
            if progress:
                progress(start + d, total, name)
        src = f.data if f.data is not None else open(f.path, "rb")
        try:
            client.write_file(target, src, f.size, overwrite=True, progress=cb, file_crc=f.crc, resume=True)
        finally:
            if f.data is None:
                src.close()
        done += f.size
    if verify and todo:
        _emit(log, "commit", verify=True)
        for f in todo:
            r = client.verify(paths.join(folder_path, f.name), crc32=f.crc)
            if not r.get("ok"):
                raise cl.FileCrcMismatch("%s: CRC32 on the card differs" % f.name, 422, "file_crc_mismatch",
                                         {"error": "file_crc_mismatch", "path": paths.join(folder_path, f.name)})
    if progress:
        progress(total, total, None)
    return {"folder": folder_path, "files": len(plan.files), "bytes": total, "resumed": resumed, "via": "http",
            "job": None, "kind": "cue", "sent_files": len(todo)}


def install_mgr(client, cdi, slot="auto", name=None, on_approval=None, progress=None, log=None, plan=None):
    """Put netgd-mgr itself on the SD card so that GDmenu can start it, and have the Dreamcast mark the folder as its
    own (NETGD-MGR.TAG, spec 9.3): send `cdi` like any image (resumable; nothing is sent when the folder already
    holds it), then POST /api/sd/selftag, which the Dreamcast asks its A button for.  The DC refuses the mark unless
    the folder holds the netgd-mgr CDI and nothing else.  A folder that is marked already (and so guarded when
    netgd-mgr runs from the card) is left as it is.
    Returns {"folder", "sent" (the send_image result or None), "tagged", "changed"}."""
    if not str(cdi).lower().endswith(".cdi"):
        raise ImageError("install-mgr takes netgd-mgr.cdi, not %s" % os.path.basename(str(cdi)))
    sent = None
    try:
        sent = send_image(client, cdi, slot=slot, name=name, progress=progress, log=log, plan=plan)
        folder = sent["folder"]
    except cl.Protected as e:
        # only "this very folder is netgd-mgr's own already" goes on to the (idempotent) mark
        folder = (e.body or {}).get("path")
        if (e.body or {}).get("reason") != "self" or not folder:
            raise
    r = client.selftag(folder, on_approval=on_approval)
    return {"folder": folder, "sent": sent, "tagged": bool(r.get("tagged")), "changed": bool(r.get("changed"))}


def _stop_own_stale_job(client, jid, folder_path):
    """True when job `jid` was an image job for folder_path that nobody feeds (state `transfer`) and is now stopped"""
    if not jid:
        return False
    try:
        st = client.job(jid)
    except cl.NetgdError:
        return False
    if st.get("kind", "image") != "image" or st.get("state") != "transfer" \
            or not paths.same(str(st.get("folder") or ""), folder_path):
        return False
    try:
        client.cancel_job(jid)
    except cl.NetgdError:
        return False
    return True


def _quiet_cancel(client, jid):
    """best effort: tell the Dreamcast that this send has stopped (DELETE /api/jobs/{id}; the card keeps its
    checkpoint, the next send resumes).  Without it the open job answers the next send with `busy`."""
    try:
        client.raw("DELETE", "/api/jobs/%s" % cl.quote(str(jid)), timeout=5)
    except Exception:       # noqa: BLE001 - the send is already failing with its own error
        pass


def _drive_job(client, j, plan, total, progress, verify, log):
    try:
        return _drive_job_inner(client, j, plan, total, progress, verify, log)
    except cl.ConnectError:
        raise                       # no answer from the Dreamcast: nothing to tell it
    except BaseException:
        # stopped from this side (Cancel in the GUI, Ctrl+C, a local file error, a progress callback that raised)
        # or a job error from the DC (then this is a no-op)
        _quiet_cancel(client, j.get("job"))
        raise


def _drive_job_inner(client, j, plan, total, progress, verify, log):
    jid = j["job"]
    crc_fails = 0
    readers = {}
    # R238: a file's ranges pipelined on a connection of their own (client.put_depth(); None = one at a time)
    mk = getattr(client, "put_pipeline", None)
    pipe = mk() if mk is not None else None

    def done_bytes(job):
        return sum(int(f.get("have", 0)) for f in job.get("files", []))

    try:
        while True:
            st = j.get("state")
            if progress:
                progress(done_bytes(j), total, None)
            if st == "complete":
                return j
            if st in ("stopped", "failed"):
                err = j.get("error") or {"error": st}
                raise cl.error_from(422 if st == "failed" else 409, err, "image %s" % plan.folder)
            if st in ("pulling", "verifying"):
                j = client.wait_job(jid, (lambda x: progress(done_bytes(x), total, None)) if progress else None)
                continue
            if st == "written":
                _emit(log, "commit", verify=verify)
                client.image_commit(jid, verify)
                j = client.wait_job(jid, (lambda x: progress(done_bytes(x), total, None)) if progress else None)
                continue
            # transfer: the next file needs data
            idx = j.get("next")
            fj = j["files"][idx]
            if fj.get("src") != "http":
                _emit(log, "pull", name=fj["name"])
                client.image_pull(jid)
                j = client.wait_job(jid, (lambda x: progress(done_bytes(x), total, fj["name"])) if progress else None)
                continue
            pf = plan.files[idx]
            rd = readers.get(idx)
            if rd is None:
                rd = readers[idx] = _Reader(pf)
            off, size = int(fj.get("have", 0)), int(fj["size"])
            try:
                if pipe is not None:
                    def make(o, idx=idx, size=size, rd=rd):
                        d = rd.read(o, min(client.upload_bytes, size - o))
                        p, q, h = client.image_query(jid, idx, o, d)
                        return p, q, h, d
                    j = pipe.result((jid, idx), off, size, make)
                else:
                    n = min(client.upload_bytes, size - off)
                    data = rd.read(off, n)
                    j = client.image_put(jid, idx, off, data)
                crc_fails = 0
            except cl.OffsetMismatch:
                j = client.job(jid)
            except (cl.CrcMismatch, cl.ConnectError, cl.FileCrcMismatch) as e:
                crc_fails += 1
                if crc_fails > client.retries:
                    raise
                if isinstance(e, cl.ConnectError):
                    time.sleep(client.backoff_s)
                j = client.job(jid)
    finally:
        if pipe is not None:
            pipe.close()
        for r in readers.values():
            r.close()


class _Reader(object):
    def __init__(self, pf):
        self.pf, self.fh = pf, None

    def read(self, off, n):
        if self.pf.data is not None:
            return bytes(self.pf.data[off:off + n])
        if self.fh is None:
            self.fh = open(self.pf.path, "rb")
        self.fh.seek(off)
        data = self.fh.read(n)
        if len(data) != n:
            raise cl.NetgdError("%s changed while sending" % self.pf.path)
        return data

    def close(self):
        if self.fh:
            self.fh.close()


# ---------------------------------------------------------------- plain files

def remote_target(client, local, remote):
    """put: a remote folder (existing, or ending in '/') gets the local file name"""
    if remote.endswith("/"):
        return paths.join(paths.norm_path(remote), os.path.basename(local))
    remote = paths.norm_path(remote)
    try:
        if client.stat(remote).get("type") == "dir":
            return paths.join(remote, os.path.basename(local))
    except cl.NotFound:
        pass
    return remote


def put(client, local, remote, overwrite=False, force=False, progress=None, on_approval=None):
    target = remote_target(client, local, remote)
    return client.put_file(local, target, overwrite, force, progress, on_approval)


def get(client, remote, local=None, progress=None):
    """Download an SD file.  local: a file path, a folder, or None (current folder).  Returns the local path.
    A partial download is removed."""
    remote = paths.norm_path(remote)
    name = paths.split(remote)[1]
    if local is None:
        local = name
    elif os.path.isdir(local):
        local = os.path.join(local, name)
    tmp = local + ".part"
    try:
        client.get_file(remote, tmp, progress)
        os.replace(tmp, local)
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)
    return local
