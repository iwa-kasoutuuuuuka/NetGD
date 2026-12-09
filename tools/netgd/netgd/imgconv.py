"""CloneCD (.ccd), Alcohol (.mds) and ISO images, converted on the PC into what the firmware mounts (LOG R248).

The firmware reads .gdi, .cdi and GD-ROM .cue sets only.  Nothing changes there: `netgd send` / `netgd convert`
turn the other formats into one of those first.

- .ccd + .img (2,352 B raw sectors; .sub is ignored) and .mds + .mdf (2,352 B, or 2,448 B with interleaved
  subchannel, which is stripped) -> a DiscJuggler CDI (netgd_send.cdiwrite).  Every track keeps its LBA: a
  Dreamcast CD-R / MIL-CD self-boot disc has its filesystem in the last session (at end of session 1 + 11,400 =
  lead-out 6,750 + lead-in 4,500 + pregap 150) and its LBAs are absolute.  Audio and raw Mode 1 sectors are stored
  2,352 B; Mode 2 sectors lose sync + header and are stored 2,336 B (the firmware takes a 2,352 B data sector as
  Mode 1: user data at 16, so a raw Mode 2 track would be read 8 bytes off).
- .iso (2,048 B user data): where it belongs on the disc comes from its PVD (sector 16).  mkisofs -C a,b writes
  the volume size from LBA 0, so volume size minus the file's sectors is the LBA of the file's first sector,
  unless the file is padded after the volume (cdrtools: 150 sectors).  So the candidates (that, that + 150, 0,
  45,000, 11,702) are checked: one counts only when the root directory's "." record is found where the PVD puts
  it, pointing at itself.  None or more than one -> refused.
  45,000 -> GD-ROM layout homebrew: a GD cue set (track01 300 zero Mode 1 sectors, track02 302 silent audio
  sectors after a 150-sector pregap, REM HIGH-DENSITY AREA, track03 = the .iso unchanged, MODE1/2048).
  11,702 .. 44,999 -> a MIL-CD data session: a CDI with one silent audio track in session 1 (LBA - 11,400
  sectors) and the .iso as session 2, Mode 2 Form 1 (EDC / ECC computed, mkdcdisc's 2-sector postgap).
  Anything else (0 = a plain CD image) is refused: NetGD does not guess.
- Both layouts need an IP.BIN ("SEGA SEGAKATANA") in the first sector of the boot track (the .iso's sector 0, the
  first track of the last session): without it the Dreamcast would not boot the disc, so it is refused.

Refused: scrambled CloneCD data, an .img / .mdf that does not match its descriptor (size, the header of the first
sector of a data track), MDS other than version 1.x, DVD media, 2,448 B tracks without the subchannel flag (and the
other way round), cooked (2,048 B) MDS tracks, more than one .mdf.
"""

import atexit
import os
import shutil
import struct
import sys
import tempfile

_SEND_DIR = os.environ.get("NETGD_SEND_PATH") or os.path.join(
    os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "netgd-send")
if _SEND_DIR not in sys.path:
    sys.path.insert(0, _SEND_DIR)

from netgd_send import cdiwrite as cw  # noqa: E402

EXTS = (".ccd", ".mds", ".iso")
RAW = 2352
SUB = 96
ISO_SECTOR = 2048
HD_LBA = 45000
SESSION_GAP = cw.LEAD_OUT_FIRST + cw.LEAD_IN + cw.PREGAP      # 11,400: end of session 1 to the next session's data
MIL_MIN_LBA = SESSION_GAP + cw.CDDA_MIN                        # 11,702: a session-1 audio track of 302 sectors
ISO_PAD = 150                       # cdrtools mkisofs pads 150 sectors after the volume (not in its size)
IP_MAGIC = b"SEGA SEGAKATANA "
DESC_MAX = 1 << 20                                             # a .ccd / .mds is a few KB
CHUNK = 256                                                    # sectors per read
GD_T1_SECTORS, GD_T2_SECTORS = 300, 302


class ConvError(ValueError):
    pass


def convertible(path):
    return str(path).lower().endswith(EXTS)


# ---------------------------------------------------------------------------------------------------- model

class SrcTrack(object):
    """number, session (1-based), audio (bool), lba (INDEX 01), count (sectors to the next track / lead-out),
    path / offset (byte offset of the INDEX 01 sector) / stride (2352 or 2448) in the source file;
    mode: 0 audio, 1 or 2 (from the sector header), set by _check_data"""
    __slots__ = ("number", "session", "audio", "lba", "count", "path", "offset", "stride", "mode")

    def __init__(self, number, session, audio, lba, count, path=None, offset=0, stride=RAW):
        self.number, self.session, self.audio, self.lba, self.count = number, session, audio, lba, count
        self.path, self.offset, self.stride = path, offset, stride
        self.mode = 0 if audio else None

    def __repr__(self):
        return "SrcTrack(%d, s%d, %s, lba=%d, n=%d, off=%d/%d)" % (
            self.number, self.session, "audio" if self.audio else "mode%s" % self.mode, self.lba, self.count,
            self.offset, self.stride)


class Disc(object):
    """sessions: list of lists of SrcTrack, in disc order; sources: the PC files the conversion reads"""

    def __init__(self, fmt, path, sessions, sources):
        self.fmt, self.path, self.sessions, self.sources = fmt, path, sessions, sources

    def tracks(self):
        return [t for s in self.sessions for t in s]

    def boot_track(self):
        """the first track of the last session: where the Dreamcast reads IP.BIN"""
        return self.sessions[-1][0]


def _find_sibling(path, ext):
    """path's stem + ext in the same folder, any case (Windows dumps write .IMG / .img freely)"""
    d = os.path.dirname(os.path.abspath(path))
    stem = os.path.splitext(os.path.basename(path))[0]
    want = (stem + ext).lower()
    try:
        names = sorted(os.listdir(d))
    except OSError:
        return None
    for n in names:
        if n.lower() == want and os.path.isfile(os.path.join(d, n)):
            return os.path.join(d, n)
    return None


def _read_desc(path):
    try:
        with open(path, "rb") as f:
            raw = f.read(DESC_MAX + 1)
    except OSError as e:
        raise ConvError("cannot read %s: %s" % (path, e))
    if len(raw) > DESC_MAX:
        raise ConvError("%s is larger than %d bytes: not a disc descriptor" % (os.path.basename(path), DESC_MAX))
    return raw


def _read_at(path, off, n):
    with open(path, "rb") as f:
        f.seek(off)
        return f.read(n)


def _header_ok(sector, lba):
    """(mode or None): a raw data sector at lba has sync, the BCD address lba + 150 and mode 1 or 2"""
    if len(sector) < 16 or sector[:12] != cw.SYNC or sector[12:15] != cw.msf_bytes(lba) or sector[15] not in (1, 2):
        return None
    return sector[15]


def _check_data(t):
    """read the first sector of a data track: its header must say LBA t.lba; sets t.mode"""
    mode = _header_ok(_read_at(t.path, t.offset, RAW), t.lba)
    if mode is None:
        raise ConvError("track %d: the sector at its start is not a raw data sector for LBA %d (the image file "
                        "does not match its descriptor, or it is not stored raw)" % (t.number, t.lba))
    t.mode = mode


def _check_sizes(disc, size_of):
    for t in disc.tracks():
        if t.count < 1:
            raise ConvError("track %d has no sectors" % t.number)
        end = t.offset + t.count * t.stride
        if end > size_of(t.path):
            raise ConvError("%s is truncated: track %d needs %d bytes, the file has %d"
                            % (os.path.basename(t.path), t.number, end, size_of(t.path)))


# ---------------------------------------------------------------------------------------------------- CCD

def _ini(text):
    """CloneCD's INI: [Section] then key=value; names compared without case"""
    out, cur = {}, None
    for line in text.splitlines():
        s = line.strip()
        if not s or s.startswith((";", "#")):
            continue
        if s.startswith("[") and s.endswith("]"):
            cur = out.setdefault(s[1:-1].strip().lower(), {})
        elif "=" in s and cur is not None:
            k, v = s.split("=", 1)
            cur[k.strip().lower()] = v.strip()
    return out


def _int(v, what):
    s = str(v).strip()
    try:
        return int(s, 0)            # 0xa2, -150, 11702
    except (TypeError, ValueError):
        pass
    try:
        return int(s, 10)           # 01 (a leading zero, which base 0 refuses)
    except (TypeError, ValueError):
        raise ConvError("bad value for %s: %r" % (what, v))


def read_ccd(path):
    """Parse a .ccd and place its tracks in the .img.  Returns Disc."""
    path = os.path.abspath(path)
    ini = _ini(_read_desc(path).decode("latin-1"))
    disc = ini.get("disc")
    if disc is None:
        raise ConvError("%s is not a CloneCD descriptor (no [Disc] section)" % os.path.basename(path))
    if _int(disc.get("datatracksscrambled", "0"), "DataTracksScrambled"):
        raise ConvError("%s: the data tracks are stored scrambled (DataTracksScrambled=1): not supported"
                        % os.path.basename(path))
    img = _find_sibling(path, ".img")
    if img is None:
        raise ConvError("%s: the .img next to it is missing" % os.path.basename(path))
    tracks, leadout = {}, {}
    for name, e in ini.items():
        if not name.startswith("entry "):
            continue
        if _int(e.get("adr", "1"), "ADR") != 1:
            continue                                # mode-5 pointers (B0, C0): next session / ATIP
        point = _int(e.get("point"), "Point")
        sess = _int(e.get("session"), "Session")
        plba = _int(e.get("plba"), "PLBA")
        if point == 0xA2:
            leadout[sess] = plba
        elif 1 <= point <= 99:
            tracks[point] = (sess, _int(e.get("control", "0"), "Control"), plba)
    if not tracks:
        raise ConvError("%s lists no tracks" % os.path.basename(path))
    nsess = _int(disc.get("sessions", "1"), "Sessions")
    sessions = {}
    for n in sorted(tracks):
        sess, ctrl, plba = tracks[n]
        sec = ini.get("track %d" % n, {})
        idx1 = _int(sec.get("index 1", plba), "INDEX 1")
        idx0 = _int(sec["index 0"], "INDEX 0") if "index 0" in sec else None
        mode = _int(sec.get("mode", "0" if not ctrl & 4 else "1"), "MODE")
        audio = not (ctrl & 4)
        if audio != (mode == 0):
            raise ConvError("track %d: Control 0x%02x and MODE=%d disagree" % (n, ctrl, mode))
        sessions.setdefault(sess, []).append((n, audio, idx1, idx0))
    if sorted(sessions) != list(range(1, len(sessions) + 1)) or len(sessions) != nsess:
        raise ConvError("%s: the sessions of the tracks (%s) do not match Sessions=%d"
                        % (os.path.basename(path), ",".join(str(s) for s in sorted(sessions)), nsess))
    rows = []
    for s in range(1, nsess + 1):
        if s not in leadout:
            raise ConvError("%s: session %d has no lead-out entry (Point=0xa2)" % (os.path.basename(path), s))
        ts = sessions[s]
        row = []
        for i, (n, audio, idx1, idx0) in enumerate(ts):
            end = ts[i + 1][2] if i + 1 < len(ts) else leadout[s]
            row.append(SrcTrack(n, s, audio, idx1, end - idx1, img))
        rows.append((row, ts[0][3], leadout[s]))
    size = os.path.getsize(img)
    if size % RAW:
        raise ConvError("%s is %d bytes: not whole 2,352-byte sectors" % (os.path.basename(img), size))
    # The .img holds the sessions one after the other, without the lead-out / lead-in between them.  Whether a
    # session's first pregap is in the file is not written anywhere: the layouts that give the .img's exact size
    # are tried, and the header of each data track's first sector decides between them.
    have = size // RAW

    def place(rule):
        acc, spans = 0, 0
        out = []
        for si, (row, idx0, lead) in enumerate(rows):
            first = row[0].lba
            if rule == "index0" and idx0 is not None:
                first = min(first, idx0)
            elif rule == "pregap" and si > 0:
                first -= cw.PREGAP
            if first < 0 or first > row[0].lba:
                return None
            out.append([(t, (acc + t.lba - first) * RAW) for t in row])
            acc += lead - first
            spans += lead - first
        return out if spans == have else None

    placed = []
    for rule in ("plain", "index0", "pregap"):
        p = place(rule)
        if p is not None and p not in placed:
            placed.append(p)
    if not placed:
        want = sum(lead - row[0].lba for row, _i, lead in rows)
        raise ConvError("%s has %d sectors, %s describes %d: truncated, or not this descriptor's image"
                        % (os.path.basename(img), have, os.path.basename(path), want))
    err = None
    for p in placed:
        for pairs in p:
            for t, off in pairs:
                t.offset = off
        d = Disc("ccd", path, [r for r, _i, _l in rows], [path, img])
        try:
            for t in d.tracks():
                if not t.audio:
                    _check_data(t)
            return d
        except ConvError as e:
            err = err or e
    raise err


# ---------------------------------------------------------------------------------------------------- MDS

def read_mds(path):
    """Parse an Alcohol 120% .mds (version 1.x) and its .mdf.  Returns Disc."""
    path = os.path.abspath(path)
    b = _read_desc(path)
    base = os.path.basename(path)
    if len(b) < 88 or b[:16] != b"MEDIA DESCRIPTOR":
        raise ConvError("%s is not an Alcohol .mds (no MEDIA DESCRIPTOR signature)" % base)
    if b[16] != 1:
        raise ConvError("%s: MDS version %d.%d is not supported (only Alcohol 120%% version 1.x; v2 / .mdx images "
                        "may be encrypted)" % (base, b[16], b[17]))
    medium, nsess = struct.unpack_from("<HH", b, 18)
    if medium >= 0x10:
        raise ConvError("%s is a DVD image (medium type 0x%02x): the Dreamcast reads CDs only" % (base, medium))
    sess_off = struct.unpack_from("<I", b, 80)[0]

    def need(off, n, what):
        if off < 0 or off + n > len(b):
            raise ConvError("%s: %s lies outside the file" % (base, what))

    mdf = None
    rows = []
    number = 0
    for si in range(nsess):
        need(sess_off + 24 * si, 24, "session %d" % (si + 1))
        _s_start, _s_end, _s_no, n_all, _n_non, _first, _last, _u, toff = struct.unpack_from(
            "<iiHBBHHII", b, sess_off + 24 * si)
        row = []
        for k in range(n_all):
            at = toff + 80 * k
            need(at, 80, "a track block")
            mode, sub, _adr_ctl, _tno, point = struct.unpack_from("<5B", b, at)
            if point >= 0xA0 or point == 0:
                continue                            # lead-in entries (A0, A1, A2)
            extra, ssize = struct.unpack_from("<IH", b, at + 12)
            start_sector, start_offset, nfiles, footer = struct.unpack_from("<iQII", b, at + 36)
            number += 1
            if sub and ssize != RAW + SUB or not sub and ssize != RAW:
                if ssize == RAW + SUB and not sub:
                    raise ConvError("%s: track %d has 2,448-byte sectors but no subchannel flag" % (base, number))
                if ssize == RAW and sub:
                    raise ConvError("%s: track %d has the subchannel flag but 2,352-byte sectors" % (base, number))
                raise ConvError("%s: track %d is stored %d bytes per sector (only raw 2,352 / 2,448 is supported)"
                                % (base, number, ssize))
            if nfiles != 1:
                raise ConvError("%s: track %d is split over %d files (not supported)" % (base, number, nfiles))
            need(extra, 8, "track %d's extra block" % number)
            pregap, length = struct.unpack_from("<II", b, extra)
            f = _mdf_name(b, footer, path)
            if mdf is None:
                mdf = f
            elif os.path.normcase(f) != os.path.normcase(mdf):
                raise ConvError("%s: the tracks are in more than one file (not supported)" % base)
            t = SrcTrack(number, si + 1, (mode & 0x0F) == 0x09, start_sector, length, mdf, start_offset, ssize)
            t.offset = (start_offset, pregap)       # resolved below
            row.append(t)
        if not row:
            raise ConvError("%s: session %d has no tracks" % (base, si + 1))
        rows.append(row)
    if not rows:
        raise ConvError("%s lists no sessions" % base)
    if not os.path.isfile(mdf):
        raise ConvError("%s: the image file %s is missing" % (base, os.path.basename(mdf)))
    size = os.path.getsize(mdf)
    for t in [t for r in rows for t in r]:
        start_offset, pregap = t.offset
        # A track's pregap is in the .mdf in front of its start_offset, except for track 1 (as libmirage reads
        # the format); for a data track the header of its first sector settles it either way.
        cands = [start_offset + pregap * t.stride, start_offset] if t.number > 1 and pregap else [start_offset]
        t.offset = cands[0]
        if not t.audio:
            for off in cands:
                if off + RAW <= size and _header_ok(_read_at(mdf, off, RAW), t.lba):
                    t.offset = off
                    break
    d = Disc("mds", path, rows, [path, mdf])
    _check_sizes(d, os.path.getsize)
    for t in d.tracks():
        if not t.audio:
            _check_data(t)
    return d


def _mdf_name(b, footer, mds_path):
    """the image file a track block's footer names ("*.mdf" = the .mds's own name), as a path next to the .mds"""
    stem = os.path.splitext(os.path.abspath(mds_path))[0]
    name = "*.mdf"
    if footer and footer + 8 <= len(b):
        fn_off, wide = struct.unpack_from("<II", b, footer)
        if 0 < fn_off < len(b):
            if wide:
                end = fn_off
                while end + 1 < len(b) and b[end:end + 2] != b"\0\0":
                    end += 2
                name = b[fn_off:end].decode("utf-16-le", "replace")
            else:
                end = b.find(b"\0", fn_off)
                name = b[fn_off:end if end >= 0 else len(b)].decode("latin-1")
    if name.startswith("*"):
        # "*.mdf": the .mds's own name with this extension; the extension must not lead out of the folder
        ext = name[1:]
        if not ext.startswith(".") or not _plain_name(os.path.basename(stem) + ext):
            raise ConvError("%s names the image file %r: not a plain file name" % (os.path.basename(mds_path), name))
        return _find_sibling(mds_path, ext) or (stem + ext)
    if not _plain_name(name):
        raise ConvError("%s names the image file %r: not a plain file name" % (os.path.basename(mds_path), name))
    p = os.path.join(os.path.dirname(os.path.abspath(mds_path)), name)
    return p


def _plain_name(name):
    """a file name in the same folder: no folder part, drive, '..' or characters Windows does not allow"""
    if not name or ".." in name or name.endswith(".") or name != name.strip():
        return False
    return not any(c in '\\/:*?"<>|' or ord(c) < 0x20 for c in name)


def read_disc(path):
    low = str(path).lower()
    if low.endswith(".ccd"):
        return read_ccd(path)
    if low.endswith(".mds"):
        return read_mds(path)
    raise ConvError("%s: expected a .ccd or .mds file" % path)


def source_files(path):
    """the PC files a conversion of `path` reads (the descriptor first), without reading the image data;
    raises ConvError when the descriptor cannot say"""
    path = os.path.abspath(path)
    low = path.lower()
    if low.endswith(".iso"):
        return [path]
    if low.endswith(".ccd"):
        img = _find_sibling(path, ".img")
        return [path] + ([img] if img else [])
    if low.endswith(".mds"):
        b = _read_desc(path)
        if len(b) < 88 or b[:16] != b"MEDIA DESCRIPTOR":
            raise ConvError("%s is not an Alcohol .mds" % os.path.basename(path))
        out = [path]
        try:
            sess_off = struct.unpack_from("<I", b, 80)[0]
            _a, _b, _c, n_all, _d, _e, _f, _g, toff = struct.unpack_from("<iiHBBHHII", b, sess_off)
            for k in range(n_all):
                at = toff + 80 * k
                if b[at + 4] < 0xA0 and b[at + 4]:
                    out.append(_mdf_name(b, struct.unpack_from("<I", b, at + 52)[0], path))
                    break
        except (struct.error, IndexError):
            raise ConvError("%s: damaged descriptor" % os.path.basename(path))
        return out
    raise ConvError("%s: expected a .ccd, .mds or .iso file" % path)


# ---------------------------------------------------------------------------------------------------- CCD/MDS -> CDI

def _sectors(t):
    """the track's sectors as the CDI stores them: audio / Mode 1 2,352 B, Mode 2 2,336 B (sync + header off);
    subchannel bytes of a 2,448 B source dropped"""
    strip = 16 if t.mode == 2 else 0

    def gen():
        left = t.count
        with open(t.path, "rb") as f:
            f.seek(t.offset)
            while left:
                n = min(CHUNK, left)
                buf = f.read(n * t.stride)
                if len(buf) != n * t.stride:
                    raise ConvError("%s: unexpected end of file in track %d" % (os.path.basename(t.path), t.number))
                if t.stride == RAW and not strip:
                    yield buf
                else:
                    mv = memoryview(buf)
                    yield b"".join(mv[i * t.stride + strip:i * t.stride + RAW] for i in range(n))
                left -= n
    return gen


def cdi_tracks(disc):
    """CdiTrack sessions for a Disc: every track at its own LBA; a 150-sector pregap (gap fill) in front of the
    first track of each session, none in front of the others (their pregap sectors stay in the track before, as
    in the source)"""
    out = []
    for sess in disc.sessions:
        row = []
        for i, t in enumerate(sess):
            mode = cw.MODE_AUDIO if t.audio else (cw.MODE_1 if t.mode == 1 else cw.MODE_2)
            ss = 2336 if mode == cw.MODE_2 else RAW
            row.append(cw.CdiTrack(mode, ss, t.count, _sectors(t), lba=t.lba, pregap=cw.PREGAP if i == 0 else 0))
        out.append(row)
    return out


def boot_sector(disc):
    """2,352 raw bytes of the first sector of the boot track, or None for an audio boot track"""
    t = disc.boot_track()
    if t.audio:
        return None
    return _read_at(t.path, t.offset, RAW)


def ip_user(raw):
    """the 2,048 user bytes of a raw data sector (Mode 1 at 16, Mode 2 Form 1 at 24)"""
    return raw[24:24 + 2048] if raw[15] == 2 else raw[16:16 + 2048]


def ip_title(user):
    """the software name of an IP.BIN (offset 0x80, 128 bytes), or None"""
    if not user or not user.startswith(IP_MAGIC):
        return None
    text = "".join(chr(c) if 0x20 <= c < 0x7F else " " for c in user[0x80:0x100])
    return " ".join(text.split()) or None


def _require_ip(user, what):
    if not user or not user.startswith(IP_MAGIC):
        raise ConvError("%s has no IP.BIN (SEGA SEGAKATANA) in its first sector: the Dreamcast would not boot it"
                        % what)


def write_cdi_from_disc(disc, out_path):
    raw = boot_sector(disc)
    _require_ip(ip_user(raw) if raw else None, "the first track of the last session")
    rows = cdi_tracks(disc)
    _write(out_path, rows)
    return ip_title(ip_user(raw))


def _write(out_path, rows):
    tmp = out_path + ".part"
    try:
        with open(tmp, "wb") as f:
            cw.write_cdi(f, rows)
        os.replace(tmp, out_path)
    except ValueError as e:
        raise ConvError(str(e))
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)


# ---------------------------------------------------------------------------------------------------- ISO

class IsoInfo(object):
    """layout "gd" (LBA 45000) or "mil" (a MIL-CD data session at lba); sectors; title (IP.BIN)"""

    def __init__(self, path, layout, lba, sectors, title):
        self.path, self.layout, self.lba, self.sectors, self.title = path, layout, lba, sectors, title


def inspect_iso(path):
    path = os.path.abspath(path)
    base = os.path.basename(path)
    try:
        size = os.path.getsize(path)
    except OSError as e:
        raise ConvError("cannot read %s: %s" % (path, e))
    if size % ISO_SECTOR or size < 17 * ISO_SECTOR:
        raise ConvError("%s is %d bytes: not an ISO of whole 2,048-byte sectors" % (base, size))
    n = size // ISO_SECTOR
    pvd = _read_at(path, 16 * ISO_SECTOR, ISO_SECTOR)
    if pvd[0] != 1 or pvd[1:6] != b"CD001":
        raise ConvError("%s has no ISO 9660 primary volume descriptor at sector 16" % base)
    vss = struct.unpack_from("<I", pvd, 80)[0]
    root = struct.unpack_from("<I", pvd, 156 + 2)[0]
    where = "volume size %d, %d sectors in the file, root directory at %d" % (vss, n, root)
    # The LBA of the file's first sector: the volume size counts from LBA 0 (mkisofs -C a,b), but the file may
    # carry padding after the volume (cdrtools: 150 sectors) and the size alone would then be off.  A candidate
    # counts only when the root directory's first record (".") is found where it puts it and points at itself.
    cands = sorted(set(c for c in (vss - n, vss - n + ISO_PAD, 0, HD_LBA, MIL_MIN_LBA) if c >= 0))
    good = [c for c in cands if _root_ok(path, n, c, root, vss)]
    if not good:
        raise ConvError("%s: the root directory is not where the volume descriptor puts it for any start LBA "
                        "tried (%s; tried %s)" % (base, where, ", ".join(str(c) for c in cands)))
    if len(good) > 1:
        raise ConvError("%s: the start LBA is ambiguous (%s fit; %s): refused rather than guessed"
                        % (base, " and ".join(str(c) for c in good), where))
    lba = good[0]
    if lba == 0:
        raise ConvError("%s is a plain ISO (it starts at LBA 0; %s): not a Dreamcast self-boot layout. "
                        "NetGD does not guess where its data belongs; build the image for LBA 45000 (GD) or for a "
                        "second session (MIL-CD)" % (base, where))
    if lba == HD_LBA:
        layout = "gd"
    elif MIL_MIN_LBA <= lba < HD_LBA:
        layout = "mil"
    else:
        raise ConvError("%s starts at LBA %d (%s): neither the GD-ROM high-density area (45000) nor a MIL-CD "
                        "data session (%d or later)" % (base, lba, where, MIL_MIN_LBA))
    user = _read_at(path, 0, ISO_SECTOR)
    _require_ip(user, base)
    return IsoInfo(path, layout, lba, n, ip_title(user))


def _root_ok(path, n, lba, root, vss):
    """does the file, read as starting at `lba`, hold the volume (vss - lba sectors, padding allowed) and at
    root - lba a directory whose first record is "." with extent `root` and the directory flag"""
    k = root - lba
    if lba >= vss or vss - lba > n or not 16 < k < vss - lba:
        return False
    rec = _read_at(path, k * ISO_SECTOR, 34)
    if len(rec) < 34 or rec[0] < 34:
        return False
    ext_le, ext_be = struct.unpack_from("<I", rec, 2)[0], struct.unpack_from(">I", rec, 6)[0]
    return ext_le == root and ext_be == root and rec[25] & 0x02 and rec[32] == 1 and rec[33] == 0


GD_CUE = ("REM SINGLE-DENSITY AREA\r\n"
          "FILE \"track01.bin\" BINARY\r\n"
          "  TRACK 01 MODE1/2352\r\n"
          "    INDEX 01 00:00:00\r\n"
          "FILE \"track02.raw\" BINARY\r\n"
          "  TRACK 02 AUDIO\r\n"
          "    INDEX 00 00:00:00\r\n"
          "    INDEX 01 00:02:00\r\n"
          "REM HIGH-DENSITY AREA\r\n"
          "FILE \"track03.iso\" BINARY\r\n"
          "  TRACK 03 MODE1/2048\r\n"
          "    INDEX 01 00:00:00\r\n")
GD_ISO_NAME = "track03.iso"


def gd_small_tracks():
    """(track01.bin, track02.raw) of the GD cue set: 300 raw Mode 1 sectors of zeros at LBA 0 (valid sync,
    header, EDC / ECC), then 150 + 302 silent audio sectors (the pregap is in the file, INDEX 00, as Redump writes
    it), so track 2 starts at LBA 450 as in the usual homebrew GDI"""
    zero = bytes(2048)
    t1 = b"".join(cw.raw_mode1(lba, zero) for lba in range(GD_T1_SECTORS))
    t2 = bytes(RAW * (cw.PREGAP + GD_T2_SECTORS))
    return t1, t2


def mil_cdi_tracks(info):
    """session 1: one silent audio track (LBA 0, info.lba - 11,400 sectors); session 2: the .iso as Mode 2
    Form 1 at info.lba with mkdcdisc's 2-sector postgap"""
    audio = info.lba - SESSION_GAP

    def silence():
        left = audio
        while left:
            n = min(CHUNK, left)
            yield bytes(RAW * n)
            left -= n

    def data():
        with open(info.path, "rb") as f:
            left = info.sectors
            while left:
                n = min(CHUNK, left)
                buf = f.read(n * ISO_SECTOR)
                if len(buf) != n * ISO_SECTOR:
                    raise ConvError("%s: unexpected end of file" % os.path.basename(info.path))
                yield b"".join(cw.stored_form1(buf[i * ISO_SECTOR:(i + 1) * ISO_SECTOR]) for i in range(n))
                left -= n
    return [[cw.CdiTrack(cw.MODE_AUDIO, RAW, audio, silence, lba=0)],
            [cw.CdiTrack(cw.MODE_2, 2336, info.sectors, data, lba=info.lba, postgap=cw.DATA_POSTGAP)]]


# ---------------------------------------------------------------------------------------------------- results

class Converted(object):
    """kind "cdi" (path = the CDI) or "cue" (cue_text, files = [(card name, path or None, bytes or None)]);
    title: the IP.BIN software name or None; sources: the PC files read; tmpdir: removed by cleanup()"""

    def __init__(self, kind, title, sources, path=None, cue_text=None, files=None, tmpdir=None):
        self.kind, self.title, self.sources = kind, title, sources
        self.path, self.cue_text, self.files, self.tmpdir = path, cue_text, files, tmpdir

    def cleanup(self):
        if self.tmpdir:
            _rmtree(self.tmpdir)
            self.tmpdir = None


_TMP_DIRS = set()


def _rmtree(d):
    shutil.rmtree(d, ignore_errors=True)
    _TMP_DIRS.discard(d)


@atexit.register
def _cleanup_all():
    for d in list(_TMP_DIRS):
        _rmtree(d)


def prepare(path, log=None):
    """For a send: convert `path` (.ccd / .mds / .iso) into a temporary folder under the system temp folder (a
    GD-layout .iso needs none: its cue and the two small tracks are held in memory and the .iso itself goes up as
    track03.iso).  Returns Converted; call cleanup() when the send is over (also done at exit)."""
    path = os.path.abspath(path)
    low = path.lower()
    if low.endswith(".iso"):
        info = inspect_iso(path)
        if info.layout == "gd":
            if log:
                log("convert", {"image": path, "to": "cue", "tmp": "-"})
            t1, t2 = gd_small_tracks()
            return Converted("cue", info.title, [path], cue_text=GD_CUE,
                             files=[("track01.bin", None, t1), ("track02.raw", None, t2), (GD_ISO_NAME, path, None)])
        rows, disc = mil_cdi_tracks(info), None
        title, sources = info.title, [path]
    else:
        disc = read_disc(path)
        rows = None
        sources = disc.sources
        title = None
    tmpdir = tempfile.mkdtemp(prefix="netgd-conv-")
    _TMP_DIRS.add(tmpdir)
    out = os.path.join(tmpdir, "disc.cdi")
    if log:
        log("convert", {"image": path, "to": "cdi", "tmp": tmpdir})
    try:
        if disc is not None:
            title = write_cdi_from_disc(disc, out)
        else:
            _write(out, rows)
    except BaseException:
        _rmtree(tmpdir)
        raise
    return Converted("cdi", title, sources, path=out, tmpdir=tmpdir)


def convert(path, outdir, force=False, log=None):
    """`netgd convert`: write the converted image into outdir (created if missing) for a card reader: disc.cdi, or
    disc.cue + track01.bin + track02.raw + track03.iso (a copy of the .iso), and name.txt (the IP.BIN title, else
    the image's name).  Refuses to replace files unless force.  Returns {"kind", "files", "title"}."""
    path = os.path.abspath(path)
    low = path.lower()
    disc = info = None
    if low.endswith(".iso"):                    # the input is checked before anything is created
        info = inspect_iso(path)
        kind = "cue" if info.layout == "gd" else "cdi"
    elif low.endswith((".ccd", ".mds")):
        disc = read_disc(path)
        kind = "cdi"
    else:
        raise ConvError("%s: expected a .ccd, .mds or .iso file" % path)
    os.makedirs(outdir, exist_ok=True)
    names = ["disc.cue", "track01.bin", "track02.raw", GD_ISO_NAME] if kind == "cue" else ["disc.cdi"]
    names.append("name.txt")
    clash = [n for n in names if os.path.exists(os.path.join(outdir, n))]
    if clash and not force:
        raise ConvError("%s already holds %s (use --force to replace)" % (outdir, ", ".join(clash)))
    # another image descriptor in the folder would change what the firmware mounts (.gdi, .cdi, .cue order)
    other = [n for n in os.listdir(outdir) if n.lower().endswith((".gdi", ".cdi", ".cue")) and n not in names]
    if other:
        raise ConvError("%s already holds another image (%s): use an empty folder" % (outdir, ", ".join(other)))
    if log:
        log("convert", {"image": path, "to": kind, "tmp": outdir})
    if kind == "cue":
        _write_gd_set(path, outdir)
        title = info.title
    elif info is not None:
        _write(os.path.join(outdir, "disc.cdi"), mil_cdi_tracks(info))
        title = info.title
    else:
        title = write_cdi_from_disc(disc, os.path.join(outdir, "disc.cdi"))
    if not title:
        title = os.path.splitext(os.path.basename(path))[0]
    text = "".join(c if 0x20 <= ord(c) < 0x7F else "?" for c in " ".join(title.split()))[:64]
    with open(os.path.join(outdir, "name.txt"), "wb") as f:
        f.write((text + "\n").encode("ascii"))
    return {"kind": kind, "files": names, "title": title}


def _write_gd_set(iso, outdir):
    """the GD cue set into outdir: every file as NAME.part first, then renamed, disc.cue last (an older disc.cue
    goes first, so a stop half-way never leaves a sheet over a mixed set); the .part files go on any error"""
    old_cue = os.path.join(outdir, "disc.cue")
    if os.path.exists(old_cue):
        os.remove(old_cue)
    t1, t2 = gd_small_tracks()
    parts = []
    try:
        for n, data in (("track01.bin", t1), ("track02.raw", t2), (GD_ISO_NAME, None),
                        ("disc.cue", GD_CUE.encode("ascii"))):
            tmp = os.path.join(outdir, n + ".part")
            parts.append((tmp, os.path.join(outdir, n)))
            if data is None:
                shutil.copyfile(iso, tmp)
            else:
                with open(tmp, "wb") as f:
                    f.write(data)
        for tmp, final in parts:
            os.replace(tmp, final)
    finally:
        for tmp, _final in parts:
            if os.path.exists(tmp):
                os.remove(tmp)
