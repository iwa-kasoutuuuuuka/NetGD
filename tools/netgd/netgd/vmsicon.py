"""VMS file headers: descriptions and icons of Dreamcast saves (no Qt).

The header (128 bytes) is at the start of a data file and at block 1 (offset 0x200) of a game file (VMS_GAME);
the directory entry's "header offset" (in blocks) says where.  Layout:
  0x00  VMS description, 16 bytes (Shift-JIS)       0x10  DC (boot ROM file manager) description, 32 bytes
  0x30  application id, 16 bytes                    0x40  icon count (u16)
  0x42  animation speed (u16)                       0x44  eyecatch type (u16: 0 none, 1 ARGB, 2 256 colours,
  0x46  CRC (u16, data files)                                                      3 16 colours)
  0x48  data size (u32)                             0x60  palette: 16 x ARGB4444 (u16 LE)
  0x80  icon bitmaps: 32 x 32, 4 bits per pixel (high nibble = left pixel), 512 bytes each

Everything here is defensive: the bytes come from a VMU, and a broken or foreign file must give a fallback icon,
never an exception.  `parse()` returns a VmsInfo with `valid` False when there is no usable header.
"""

import struct

HEADER_LEN = 0x80
ICON_W = ICON_H = 32
ICON_BYTES = ICON_W * ICON_H // 2       # 512
PALETTE_OFF = 0x60
ICONS_OFF = 0x80
MAX_ICONS = 16                          # the format allows a u16; real saves have 1-3
EYECATCH_BYTES = {0: 0, 1: 8064, 2: 4544, 3: 2048}


def decode_text(b):
    """Shift-JIS description -> str (NULs and trailing blanks dropped, control characters removed)"""
    raw = bytes(b).split(b"\x00", 1)[0]
    try:
        s = raw.decode("shift_jis")
    except UnicodeDecodeError:
        s = raw.decode("shift_jis", "replace")
    return "".join(ch for ch in s if ch >= " " and ch != "\x7f").rstrip()


def _crc_table():
    t = []
    for i in range(256):
        n = i << 8
        for _ in range(8):
            n = ((n << 1) ^ 0x1021) if n & 0x8000 else n << 1
            n &= 0xFFFF
        t.append(n)
    return tuple(t)


_CRC_TABLE = _crc_table()


def _crc(buf):
    """CRC-16/XMODEM (poly 0x1021, init 0), the VMS header CRC; table-driven"""
    n = 0
    t = _CRC_TABLE
    for b in buf:
        n = ((n << 8) & 0xFFFF) ^ t[(n >> 8) ^ b]
    return n


def argb4444(v):
    """u16 -> (r, g, b, a), 0..255 each"""
    a, r, g, b = (v >> 12) & 15, (v >> 8) & 15, (v >> 4) & 15, v & 15
    return (r * 17, g * 17, b * 17, a * 17)


class VmsInfo(object):
    __slots__ = ("valid", "desc", "dc_desc", "app_id", "icon_count", "anim_speed", "eyecatch", "crc", "data_len",
                 "crc_state", "palette", "frames", "problem")

    def __init__(self):
        self.valid = False
        self.desc = self.dc_desc = self.app_id = ""
        self.icon_count = self.anim_speed = self.eyecatch = self.crc = self.data_len = 0
        self.crc_state = "none"         # ok | bad | none (not checkable: a game file, or the data is cut off)
        self.palette = []               # 16 x (r, g, b, a)
        self.frames = []                # each 1024 palette indexes (row by row)
        self.problem = ""               # why there is no (complete) icon, English, for the tool tip / tests

    @property
    def has_icon(self):
        return bool(self.frames) and len(self.palette) == 16

    def frame_interval_ms(self):
        """time per icon frame: the speed is in 1/30 s (0 = still)"""
        if self.anim_speed <= 0:
            return 0
        return max(33, min(2000, self.anim_speed * 1000 // 30))

    def rgba(self, frame=0):
        """frame -> 32*32*4 bytes RGBA (row by row), or None"""
        if not self.has_icon:
            return None
        idx = self.frames[frame % len(self.frames)]
        pal = [bytes(c) for c in self.palette]
        return b"".join(pal[i] for i in idx)

    def bgra(self, frame=0):
        """frame -> 32*32*4 bytes in the byte order of QImage.Format_ARGB32 on a little-endian PC (B, G, R, A)"""
        if not self.has_icon:
            return None
        idx = self.frames[frame % len(self.frames)]
        pal = [bytes((c[2], c[1], c[0], c[3])) for c in self.palette]
        return b"".join(pal[i] for i in idx)


def parse(data, header_offset=0, is_game=False):
    """data: the file's bytes (or at least its first blocks); header_offset: in BYTES (a game file: 0x200, or
    pass is_game=True with header_offset 0).  -> VmsInfo (never raises for bad bytes)"""
    info = VmsInfo()
    try:
        data = bytes(data or b"")
        off = int(header_offset or 0) + (0x200 if is_game and not header_offset else 0)
    except (TypeError, ValueError):
        info.problem = "bad input"
        return info
    if off < 0 or len(data) < off + HEADER_LEN:
        info.problem = "no header (file too short)"
        return info
    h = data[off:off + HEADER_LEN]
    count, speed, eye, crc = struct.unpack_from("<4H", h, 0x40)
    dlen = struct.unpack_from("<I", h, 0x48)[0]
    info.desc, info.dc_desc, info.app_id = decode_text(h[0:16]), decode_text(h[16:48]), decode_text(h[48:64])
    info.icon_count, info.anim_speed, info.eyecatch, info.crc, info.data_len = count, speed, eye, crc, dlen
    if count == 0 or count > MAX_ICONS or eye not in EYECATCH_BYTES:
        info.problem = "implausible header (icons %d, eyecatch %d)" % (count, eye)
        info.desc = info.dc_desc = info.app_id = ""     # garbage, not text
        return info
    info.valid = True
    info.palette = [argb4444(v) for v in struct.unpack_from("<16H", h, PALETTE_OFF)]
    frames = []
    for i in range(count):
        o = off + ICONS_OFF + i * ICON_BYTES
        if len(data) < o + ICON_BYTES:
            info.problem = "icon %d cut off" % i
            break
        px = bytearray(ICON_W * ICON_H)
        for j, byte in enumerate(data[o:o + ICON_BYTES]):
            px[2 * j], px[2 * j + 1] = byte >> 4, byte & 15
        frames.append(bytes(px))
    info.frames = frames
    total = HEADER_LEN + ICON_BYTES * count + EYECATCH_BYTES[eye] + dlen
    if not is_game and not header_offset and total <= len(data) - off:
        buf = bytearray(data[off:off + total])
        buf[0x46:0x48] = b"\x00\x00"
        info.crc_state = "ok" if _crc(buf) == crc else "bad"
    return info


def build(desc, dc_desc="", app_id="NETGD", frames=None, palette=None, speed=8, data=b"", eyecatch=0,
          game=False):
    """A synthetic VMS file (tests, --demo).  desc / dc_desc are str (encoded to Shift-JIS) or bytes.
    frames: lists of 1024 palette indexes; palette: 16 ARGB4444 u16.  game=True puts the header at 0x200
    (block 0 then holds filler where a game's code would be)."""
    frames = frames or [[(x // 4 + y // 4) % 16 for y in range(32) for x in range(32)]]
    palette = palette or [0xF000 | (i * 0x111) for i in range(16)]

    def enc(t, n):
        b = t if isinstance(t, bytes) else t.encode("shift_jis")
        return b[:n].ljust(n, b" ")

    h = bytearray(HEADER_LEN)
    h[0:16] = enc(desc, 16)
    h[16:48] = enc(dc_desc, 32)
    h[48:64] = (app_id.encode("ascii") if isinstance(app_id, str) else app_id)[:16].ljust(16, b"\x00")
    struct.pack_into("<4HI", h, 0x40, len(frames), speed, eyecatch, 0, len(data))
    struct.pack_into("<16H", h, PALETTE_OFF, *palette)
    icons = bytearray()
    for fr in frames:
        for j in range(0, 1024, 2):
            icons.append(((fr[j] & 15) << 4) | (fr[j + 1] & 15))
    body = bytearray(h + icons + bytes(EYECATCH_BYTES.get(eyecatch, 0)) + data)
    if not game:
        struct.pack_into("<H", body, 0x46, _crc(body))
    else:
        body = bytearray(b"\x00" * 0x200) + body
    body += bytes((-len(body)) % 512)
    return bytes(body)


def from_image(img):
    """a whole 128 KiB VMU image -> {file name: VmsInfo} (one entry per file of the directory; a file whose
    blocks cannot be followed gets an invalid VmsInfo).  All in memory: the image is already on the PC."""
    from . import vmufs
    out = {}
    try:
        entries = vmufs.entries(img)
    except Exception:       # noqa: BLE001 - a garbled directory: no icons, no crash
        return out
    for e in entries:
        try:
            info = parse(vmufs.read_file(img, e), e.header * 512, e.type == vmufs.TYPE_GAME)
        except Exception as ex:     # noqa: BLE001
            info = VmsInfo()
            info.problem = "unreadable (%s)" % ex
        out[e.name] = info
    return out
