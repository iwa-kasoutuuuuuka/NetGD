"""Minimal VMU file system (128 KiB, 256 blocks of 512 bytes): list, read, write, delete, DCI.

Used by the fake DC (tests/fake_dc.py) and by netgd.vmu for offline listings of backups.  The reference for the
format is vmu-workbench src/vmu.js and dc/savemgr vmucore.c; this is a small subset (no defrag, no check beyond
the obvious).
"""

import time
import zlib

BLOCK = 512
BLOCKS = 256
IMAGE_SIZE = BLOCK * BLOCKS
ROOT, FAT, DIR_FIRST, DIR_BLOCKS, USER_BLOCKS = 255, 254, 253, 13, 200
FREE, END = 0xFFFC, 0xFFFA
TYPE_DATA, TYPE_GAME = 0x33, 0xCC
ENTRY = 32
MAX_FILES = DIR_BLOCKS * BLOCK // ENTRY
SLOTS = ("a1", "a2", "b1", "b2", "c1", "c2", "d1", "d2")


class VmuError(Exception):
    def __init__(self, code, message):
        Exception.__init__(self, message)
        self.code = code


def etag(img):
    return "%08x" % (zlib.crc32(bytes(img)) & 0xFFFFFFFF)


def _bcd(n):
    return ((n // 10) << 4) | (n % 10)


def _unbcd(b):
    return (b >> 4) * 10 + (b & 15)


def bcd_time(t=None):
    tm = time.localtime(t)
    return bytes([_bcd(tm.tm_year // 100), _bcd(tm.tm_year % 100), _bcd(tm.tm_mon), _bcd(tm.tm_mday),
                  _bcd(tm.tm_hour), _bcd(tm.tm_min), _bcd(tm.tm_sec), tm.tm_wday])


def iso_date(b):
    """the 8-byte BCD time stamp of a VMU entry as YYYY-MM-DDTHH:MM:SS; None when it is not a valid date
    (a nibble above 9 or a field out of range, e.g. a blank or garbled entry -- never "19fe")"""
    try:
        if len(b) < 7 or any((x >> 4) > 9 or (x & 15) > 9 for x in b[:7]):
            return None
        return valid_date("%02d%02d-%02d-%02dT%02d:%02d:%02d" % tuple(_unbcd(x) for x in b[:7]))
    except Exception:
        return None


_DATE_RE = None


def valid_date(text):
    """text when it is a sane YYYY-MM-DDTHH:MM:SS (or YYYY-MM-DD HH:MM:SS) date, else None"""
    global _DATE_RE
    if _DATE_RE is None:
        import re
        _DATE_RE = re.compile(r"(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2}):(\d{2})")
    m = _DATE_RE.fullmatch(text) if isinstance(text, str) else None
    if not m:
        return None
    y, mo, d, h, mi, sec = (int(x) for x in m.groups())
    if not (1980 <= y <= 2099 and 1 <= mo <= 12 and 1 <= d <= 31 and h <= 23 and mi <= 59 and sec <= 59):
        return None
    return text


def display_date(text):
    """a VMU date from the Dreamcast for people / tools: the date, or "" when it is missing or invalid"""
    return valid_date(text) or ""


def _fat_get(img, blk):
    o = FAT * BLOCK + 2 * blk
    return img[o] | (img[o + 1] << 8)


def _fat_set(img, blk, v):
    o = FAT * BLOCK + 2 * blk
    img[o], img[o + 1] = v & 0xFF, v >> 8


def blank(stamp=None):
    """a freshly formatted VMU image"""
    img = bytearray(IMAGE_SIZE)
    r = ROOT * BLOCK
    img[r:r + 16] = b"\x55" * 16
    img[r + 0x30:r + 0x38] = stamp if stamp is not None else bcd_time()
    for off, v in ((0x46, FAT), (0x48, 1), (0x4A, DIR_FIRST), (0x4C, DIR_BLOCKS), (0x50, USER_BLOCKS)):
        img[r + off], img[r + off + 1] = v & 0xFF, v >> 8
    for b in range(BLOCKS):
        _fat_set(img, b, FREE)
    _fat_set(img, ROOT, END)
    _fat_set(img, FAT, END)
    for b in range(DIR_FIRST, DIR_FIRST - DIR_BLOCKS, -1):
        _fat_set(img, b, b - 1 if b > DIR_FIRST - DIR_BLOCKS + 1 else END)
    return img


def is_formatted(img):
    return len(img) == IMAGE_SIZE and bytes(img[ROOT * BLOCK:ROOT * BLOCK + 16]) == b"\x55" * 16


def volume(img):
    return bytes(img[ROOT * BLOCK + 0x30:ROOT * BLOCK + 0x38]).hex()


def free_blocks(img):
    return sum(1 for b in range(USER_BLOCKS) if _fat_get(img, b) == FREE)


class Entry(object):
    __slots__ = ("slot", "type", "protected", "first", "name", "date", "blocks", "header")

    def __init__(self, raw, slot):
        self.slot = slot
        self.type = raw[0]
        self.protected = raw[1] == 0xFF
        self.first = raw[2] | (raw[3] << 8)
        self.name = bytes(raw[4:16]).rstrip(b"\x00 ").decode("latin-1")
        self.date = bytes(raw[16:24])
        self.blocks = raw[24] | (raw[25] << 8)
        self.header = raw[26] | (raw[27] << 8)

    def raw(self):
        out = bytearray(ENTRY)
        out[0], out[1] = self.type, 0xFF if self.protected else 0
        out[2], out[3] = self.first & 0xFF, self.first >> 8
        out[4:16] = self.name.encode("latin-1").ljust(12, b"\x00")[:12]
        out[16:24] = self.date
        out[24], out[25] = self.blocks & 0xFF, self.blocks >> 8
        out[26], out[27] = self.header & 0xFF, self.header >> 8
        return bytes(out)


def _entry_off(i):
    return (DIR_FIRST - i // (BLOCK // ENTRY)) * BLOCK + (i % (BLOCK // ENTRY)) * ENTRY


def entries(img):
    if not is_formatted(img):
        return []
    out = []
    for i in range(MAX_FILES):
        o = _entry_off(i)
        if img[o] in (TYPE_DATA, TYPE_GAME):
            out.append(Entry(img[o:o + ENTRY], i))
    return out


def find(img, name):
    for e in entries(img):
        if e.name == name:
            return e
    return None


def chain(img, first, limit=BLOCKS):
    out, b = [], first
    while b < BLOCKS and len(out) < limit:
        out.append(b)
        b = _fat_get(img, b)
        if b == END:
            return out
    raise VmuError("io_error", "broken FAT chain")


def read_file(img, e):
    return b"".join(bytes(img[b * BLOCK:(b + 1) * BLOCK]) for b in chain(img, e.first, e.blocks))


def check_name(name):
    if not name or len(name) > 12 or any(not 0x20 <= ord(c) <= 0x7E for c in name):
        raise VmuError("bad_name", "VMU file names are 1..12 printable ASCII characters")


def delete_file(img, name):
    e = find(img, name)
    if e is None:
        raise VmuError("not_found", "no such file: %s" % name)
    for b in chain(img, e.first, e.blocks):
        _fat_set(img, b, FREE)
    o = _entry_off(e.slot)
    img[o:o + ENTRY] = bytes(ENTRY)


def write_file(img, name, data, type_=TYPE_DATA, protected=False, date=None, overwrite=False):
    """Add a file (data: allocated from block 199 down; game: from block 0, contiguous)."""
    check_name(name)
    if not is_formatted(img):
        raise VmuError("io_error", "the VMU is not formatted")
    if len(data) % BLOCK or not data:
        raise VmuError("bad_param", "file data must be a non-zero multiple of 512 bytes")
    n = len(data) // BLOCK
    old = find(img, name)
    if old is not None and not overwrite:
        raise VmuError("exists", "%s already exists" % name)
    work = bytearray(img)
    if old is not None:
        delete_file(work, name)
    if type_ == TYPE_GAME:
        if any(e.type == TYPE_GAME for e in entries(work)):
            raise VmuError("game_exists", "the VMU already has a mini game")
        blocks = list(range(n))
        if n > USER_BLOCKS or any(_fat_get(work, b) != FREE for b in blocks):
            raise VmuError("vmu_full", "no room for the game at block 0")
    else:
        blocks = [b for b in range(USER_BLOCKS - 1, -1, -1) if _fat_get(work, b) == FREE][:n]
        if len(blocks) < n:
            raise VmuError("vmu_full", "need %d blocks, %d free" % (n, free_blocks(work)))
    used = set(e.slot for e in entries(work))
    slot = next((i for i in range(MAX_FILES) if i not in used), None)
    if slot is None:
        raise VmuError("vmu_full", "the directory is full")
    for i, b in enumerate(blocks):
        work[b * BLOCK:(b + 1) * BLOCK] = data[i * BLOCK:(i + 1) * BLOCK]
        _fat_set(work, b, blocks[i + 1] if i + 1 < n else END)
    e = Entry(bytes(ENTRY), slot)
    e.type, e.protected, e.first, e.name = type_, bool(protected), blocks[0], name
    e.date = date if date is not None else bcd_time()
    e.blocks, e.header = n, 1 if type_ == TYPE_GAME else 0
    o = _entry_off(slot)
    work[o:o + ENTRY] = e.raw()
    img[:] = work
    return e


def _swap4(data):
    out = bytearray(data)
    for i in range(0, len(out) - len(out) % 4, 4):
        out[i:i + 4] = out[i:i + 4][::-1]
    return bytes(out)


def to_dci(e, data):
    return e.raw() + _swap4(data)


def from_dci(dci):
    """-> (Entry, data)"""
    if len(dci) < ENTRY + BLOCK or (len(dci) - ENTRY) % BLOCK:
        raise VmuError("bad_param", "not a DCI file")
    e = Entry(dci[:ENTRY], 0)
    if e.type not in (TYPE_DATA, TYPE_GAME):
        raise VmuError("bad_param", "not a DCI file (type byte 0x%02x)" % e.type)
    return e, _swap4(dci[ENTRY:])


def _vms_crc(buf):
    n = 0
    for b in buf:
        n ^= b << 8
        for _ in range(8):
            n = ((n << 1) ^ 0x1021) if n & 0x8000 else n << 1
            n &= 0xFFFF
    return n


_EYECATCH = {0: 0, 1: 8064, 2: 4544, 3: 2048}


def _text(b):
    return "".join(chr(c) if 0x20 <= c < 0x7F else "?" for c in b.rstrip(b"\x00 "))


def describe(img, e):
    """one file of the listing (spec 10.2, the savemgr shape)"""
    d = {"dirSlot": e.slot, "name": e.name, "type": {TYPE_DATA: "data", TYPE_GAME: "game"}.get(e.type, "other"),
         "typeByte": e.type, "protected": e.protected, "firstBlock": e.first, "blocks": e.blocks,
         "headerOffset": e.header, "date": iso_date(e.date)}
    try:
        bl = chain(img, e.first, e.blocks)
        data = read_file(img, e)
    except VmuError:
        d.update(fragmented=False, readable=False)
        return d
    d["fragmented"] = any(bl[i + 1] != bl[i] - 1 and bl[i + 1] != bl[i] + 1 for i in range(len(bl) - 1))
    d["readable"] = True
    h = e.header * BLOCK
    if len(data) < h + 128:
        d["header"] = False
        return d
    hd = data[h:h + 128]
    icons, eye = hd[64] | (hd[65] << 8), hd[68] | (hd[69] << 8)
    crc, dlen = hd[70] | (hd[71] << 8), int.from_bytes(hd[72:76], "little")
    total = 128 + 512 * icons + _EYECATCH.get(eye, 0) + dlen
    if total <= len(data) - h and e.type == TYPE_DATA:
        buf = bytearray(data[h:h + total])
        buf[70:72] = b"\x00\x00"
        crc_state = "ok" if _vms_crc(buf) == crc else "bad"
    else:
        crc_state = "none"
    d.update(header=True, desc=_text(hd[0:16]), descHex=hd[0:16].rstrip(b"\x00").hex(), longDesc=_text(hd[16:48]),
             longDescHex=hd[16:48].rstrip(b"\x00").hex(), appId=_text(hd[48:64]), icons=icons, animSpeed=hd[66],
             crc=crc_state)
    return d


def make_vms(desc, data=b"", long_desc="", app_id="NETGD"):
    """a small valid data save (header + 1 icon + data), padded to blocks: handy for tests"""
    hd = bytearray(128)
    hd[0:16] = desc.encode("ascii")[:16].ljust(16, b" ")
    hd[16:48] = long_desc.encode("ascii")[:32].ljust(32, b" ")
    hd[48:64] = app_id.encode("ascii")[:16].ljust(16, b"\x00")
    hd[64], hd[66] = 1, 8
    hd[72:76] = len(data).to_bytes(4, "little")
    body = bytearray(hd + bytes(512) + data)
    crc = _vms_crc(body)
    body[70], body[71] = crc & 0xFF, crc >> 8
    pad = (-len(body)) % BLOCK
    return bytes(body) + bytes(pad)
