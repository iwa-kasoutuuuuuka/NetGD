"""Redump GD-ROM cue sheets on the PC side (`netgd send disc.cue`).

The firmware (b4, LOG R222) serves a folder's `.cue` + `.bin` set directly; its parser is
common/discimg/src/cue.rs.  This module reads a cue the same way and refuses what the firmware would refuse, before
anything is sent:

- `FILE "name" BINARY` (quoted or not), `TRACK nn AUDIO | MODE1/2352 | MODE1/2048`, `INDEX 00/01 mm:ss:ff`,
  `PREGAP` inside a track, `REM HIGH-DENSITY AREA`; keywords in any case, blank and unknown lines skipped, UTF-8 BOM.
- refused: other track modes (MODE2/...), other file types (WAVE ...), POSTGAP, a track without INDEX 01, a track
  that does not fit its file, two sector sizes in one file, no tracks, and (b4 mounts cues only in the GD-ROM
  layout, r=3) a sheet without `REM HIGH-DENSITY AREA` followed by a track.
- the firmware looks each FILE name up in the image's own folder (8.3 first, then the long name, ASCII
  case-insensitively), so the .bin files go onto the card under exactly the names the cue writes.  A name must be a
  plain file name (no folder part), printable ASCII and FAT-safe (the netgd-mgr API paths are ASCII), at most
  MAX_NAME bytes; the .cue text at most CUE_MAX_BYTES (the firmware reads 5 sectors of it, like a .gdi).
"""

import os

HD_LBA = 45000
MAX_NAME = 128              # discimg::MAX_NAME (bytes of a track file name)
CUE_MAX_BYTES = 5 * 2352    # the firmware's .gdi / .cue read window (R222)
MAX_TRACKS = 99
MAX_FILE_SIZE = 0xFFFFFFFE  # netgd-send manifest bound (FAT32 file size, u32 in the firmware)
_BAD = set('\\/:*?"<>|')
# names the folder already uses for itself: a .bin may not take them
RESERVED = ("name.txt", "netgd.art", "netgd.mf", "netgd.ckp", "netgd-mgr.tag", "~ngtmp.$$$")
# a second image descriptor would change what the firmware mounts (its order: .gdi, .cdi, .cue)
_DESC_EXT = (".gdi", ".cdi", ".cue", ".ngp")


class CueError(ValueError):
    pass


class CueTrack(object):
    __slots__ = ("number", "ctrl", "sector", "lba", "count", "offset", "file")

    def __init__(self, number, ctrl, sector, lba, count, offset, file):
        self.number, self.ctrl, self.sector, self.lba = number, ctrl, sector, lba
        self.count, self.offset, self.file = count, offset, file

    def __repr__(self):
        return "CueTrack(%d, ctrl=%d, ss=%d, lba=%d, count=%d, off=%d, %r)" % (
            self.number, self.ctrl, self.sector, self.lba, self.count, self.offset, self.file.name)


class CueFile(object):
    __slots__ = ("name", "path", "size")

    def __init__(self, name, path, size):
        self.name, self.path, self.size = name, path, size


class CueSheet(object):
    """path: the .cue; files: the distinct FILE entries in cue order; tracks: in cue order; hd: GD-ROM layout"""

    def __init__(self, path, files, tracks, hd):
        self.path, self.files, self.tracks, self.hd = path, files, tracks, hd

    def boot_track(self):
        """the track IP.BIN is on: the first data track of the high-density area (as netgd-mgr's mgr_title.c),
        else None"""
        for t in self.tracks:
            if t.ctrl == 4 and t.lba >= HD_LBA:
                return t
        return None


def _tokens(line):
    """split on spaces / tabs; a token starting with '"' runs to the next '"' (like discimg's next_name)"""
    out, i, n = [], 0, len(line)
    while i < n:
        while i < n and line[i] in " \t":
            i += 1
        if i >= n:
            break
        if line[i] == '"':
            j = line.find('"', i + 1)
            if j < 0:
                j = n
            out.append(line[i + 1:j])
            i = j + 1
        else:
            j = i
            while j < n and line[j] not in " \t":
                j += 1
            out.append(line[i:j])
            i = j
    return out


def _nums(tok):
    parts = tok.split(":")
    if not 1 <= len(parts) <= 3 or any(not p.isdigit() or not p.isascii() or len(p) > 5 for p in parts):
        return None
    return [int(p) for p in parts]


def _msf(tok):
    v = _nums(tok or "")
    if v is None or len(v) != 3 or v[1] >= 60 or v[2] >= 75:
        return None
    return (v[0] * 60 + v[1]) * 75 + v[2]


def _dec(tok):
    v = _nums(tok or "")
    return v[0] if v is not None and len(v) == 1 else None


def check_name(name):
    """a FILE name the card can hold under exactly that spelling and the firmware can find in the folder"""
    if not name:
        raise CueError("a FILE line has no file name")
    try:
        raw = name.encode("ascii")
    except UnicodeEncodeError:
        raise CueError("the cue names the file %r: not ASCII. Rename the .bin files and the FILE lines to ASCII "
                       "names" % name)
    if len(raw) > MAX_NAME - 1:
        raise CueError("the cue names the file %r: longer than %d bytes" % (name, MAX_NAME - 1))
    if any(c in _BAD or ord(c) < 0x20 or ord(c) > 0x7E for c in name):
        raise CueError("the cue names the file %r: it must be a plain file name in the same folder as the .cue "
                       "(no folder part, no \\ / : * ? \" < > |)" % name)
    if name != name.strip(" ") or name.endswith(".") or name in (".", ".."):
        raise CueError("the cue names the file %r: leading/trailing space or dot" % name)
    low = name.lower()
    if low in RESERVED or low.endswith(_DESC_EXT):
        raise CueError("the cue names the file %r, which NetGD uses for itself: rename it" % name)
    return name


def parse(text, file_size):
    """Parse cue text like discimg::cue::parse.  file_size(name) -> bytes or None (missing).
    Returns (tracks as dicts, hd, [names in FILE order]); raises CueError."""
    if text.startswith("﻿"):
        text = text[1:]
    tracks = []
    files = []
    d = None                    # the open track (dict), file_offset in sectors while open
    have_file = False
    fbytes = 0
    file_ss = 0
    base = 0
    cur = None
    cur_ctrl = 0
    idx0 = None
    hd = False
    hd_next = False
    fname = None
    lines = text.split("\n")
    lines.append(None)          # EOF
    for lineno, line in enumerate(lines, 1):
        eof = line is None
        tok = _tokens((line or "").strip("\r").strip(" \t"))
        key = tok[0].upper() if tok else ""
        is_file = key == "FILE"
        end = None              # where the open track ends (0: its file's end)
        nxt = 0
        where = "line %d" % lineno
        if eof or is_file:
            if cur is not None:
                raise CueError("%s: track %d has no INDEX 01" % (where, cur))
            end = 0
        elif key == "REM":
            hd_next |= len(tok) > 1 and tok[1].upper() == "HIGH-DENSITY"
        elif key == "TRACK":
            no = _dec(tok[1] if len(tok) > 1 else None)
            mode = tok[2].upper() if len(tok) > 2 else ""
            if no is None or no > 255:
                raise CueError("%s: bad track number" % where)
            if mode not in ("AUDIO", "MODE1/2352", "MODE1/2048"):
                raise CueError("%s: track mode %r is not one the firmware serves (AUDIO, MODE1/2352, MODE1/2048)"
                               % (where, tok[2] if len(tok) > 2 else ""))
            ss = 2048 if mode == "MODE1/2048" else 2352
            if not have_file:
                raise CueError("%s: TRACK before any FILE" % where)
            if cur is not None:
                raise CueError("%s: track %d has no INDEX 01" % (where, cur))
            if file_ss and file_ss != ss:
                raise CueError("%s: two sector sizes in one file" % where)
            cur_ctrl = 0 if mode == "AUDIO" else 4
            if hd_next and file_ss == 0:
                base = max(base, HD_LBA)
                hd_next = False
                hd = True
            file_ss = ss
            cur = no
            idx0 = None
        elif key == "PREGAP" and cur is not None:
            g = _msf(tok[1] if len(tok) > 1 else None)
            if g is None:
                raise CueError("%s: bad PREGAP" % where)
            base += g
        elif key in ("PREGAP", "POSTGAP"):
            raise CueError("%s: %s is not supported here" % (where, key))
        elif key == "INDEX":
            n = _dec(tok[1] if len(tok) > 1 else None)
            t = _msf(tok[2] if len(tok) > 2 else None)
            if n is None or t is None:
                raise CueError("%s: bad INDEX line" % where)
            if n <= 1:
                if cur is None:
                    raise CueError("%s: INDEX outside a track" % where)
                if n == 0:
                    idx0 = t
                else:
                    end = idx0 if idx0 is not None else t
                    nxt = t
        if end is not None:
            if d is not None:
                ss = d["sector"]
                fsec = fbytes // ss
                start = d["offset"]
                if end == 0:
                    end = fsec
                if end > fsec or end <= start:
                    raise CueError("track %d does not fit its file %s (%d bytes)" % (d["number"], d["file"], fbytes))
                d["count"] = end - start
                d["offset"] = start * ss
                tracks.append(d)
                d = None
            if cur is not None:
                d = {"number": cur, "ctrl": cur_ctrl, "sector": file_ss, "lba": base + nxt, "offset": nxt,
                     "file": fname, "count": 0}
                cur = None
        if eof:
            break
        if is_file:
            if file_ss:
                base += fbytes // file_ss
            file_ss = 0
            if len(tok) < 3 or tok[2].upper() != "BINARY":
                raise CueError("%s: only FILE \"name\" BINARY is supported" % where)
            fname = check_name(tok[1])
            size = file_size(fname)
            if size is None:
                raise CueError("the cue names %s, which is not next to the .cue" % fname)
            fbytes = size
            files.append(fname)
            have_file = True
    if not tracks:
        raise CueError("the cue has no tracks")
    return tracks, hd, files


def read_cue(path):
    """Check a .cue and the .bin files next to it.  Returns CueSheet; raises CueError."""
    path = os.path.abspath(path)
    try:
        with open(path, "rb") as f:
            raw = f.read(CUE_MAX_BYTES + 1)
    except OSError as e:
        raise CueError("cannot read %s: %s" % (path, e))
    if len(raw) > CUE_MAX_BYTES:
        raise CueError("%s is larger than %d bytes (the firmware reads at most that much of a .cue)"
                       % (path, CUE_MAX_BYTES))
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = raw.decode("latin-1")    # the names are checked to be ASCII anyway
    base = os.path.dirname(path)
    sizes = {}

    def file_size(name):
        p = os.path.join(base, name)
        if not os.path.isfile(p):
            return None
        sizes[name] = (p, os.path.getsize(p))
        return sizes[name][1]

    rows, hd, names = parse(text, file_size)
    if not hd:
        raise CueError("%s is a CD cue sheet (no REM HIGH-DENSITY AREA): the firmware serves only GD-ROM cue/bin "
                       "sets (Redump); use a .gdi or .cdi for this disc" % os.path.basename(path))
    if len(rows) > MAX_TRACKS:
        raise CueError("the cue has %d tracks (1..%d allowed)" % (len(rows), MAX_TRACKS))
    files, by = [], {}
    for nm in names:
        k = nm.lower()
        if k in by:
            if by[k].name != nm:
                raise CueError("the cue names %s and %s: the same file on a FAT card" % (by[k].name, nm))
            continue
        p, size = sizes[nm]
        if size > MAX_FILE_SIZE:
            raise CueError("%s is larger than %d bytes (FAT32 limit)" % (nm, MAX_FILE_SIZE))
        by[k] = CueFile(nm, p, size)
        files.append(by[k])
    tracks = [CueTrack(r["number"], r["ctrl"], r["sector"], r["lba"], r["count"], r["offset"], by[r["file"].lower()])
              for r in rows]
    return CueSheet(path, files, tracks, hd)


def boot_sector(sheet):
    """(path, byte offset, sector size) of the first sector of the boot track, or None"""
    t = sheet.boot_track()
    if t is None:
        return None
    return t.file.path, t.offset, t.sector
