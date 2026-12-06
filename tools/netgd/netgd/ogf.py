"""NETGD.OGF checks on the PC, before netgd-ogfput is started (no Qt, no network).

A Python port of the file checks netgd-ogfput makes on the Dreamcast: tools/netgd-ogfput/src/ogfput.c
ogp_check_image on top of tools/netgd-fwupd/fwcore.c fw_parse_file_ex(FW_ACCEPT_3) built with FW_LAYOUT_16K
(GDEMU 6.0).  When this file and those disagree, those are right (and the drive, mcu/netgd/src/b4_ogf.rs, is the
final word).

What is checked here, as there:
  OGFW header (magic, format 3, header CRC over bytes 0..31 + the layout word, kind), target SAM3U2E,
  layout 0x4000, code at 0x84000, length a multiple of 512 and at most 0x1BE00, payload CRC, vector table,
  the NGAP descriptor at +0x100, the image CRC in the last 4 bytes, exactly one image, and the image fills the
  file (size == 512 + length).
What only the Dreamcast can check: the file's size against NETGD.OGF on the card (pass card_size when it is
known, e.g. from the SD listing), and whether the drive already runs this image.
"""

import struct
import zlib

BLOCK = 512
MAGIC = 0x5746474F                  # "OGFW"
FORMAT_3 = 3
KIND_CODE, KIND_BITSTREAM = 0, 1
LAYOUT_16K = 0x4000
APP_BASE = 0x00084000
APP_MAX = 0x0009FE00 - APP_BASE     # 0x1BE00 (ogfput.h OGP_APP_MAX)
FILE_MAX = BLOCK + APP_MAX          # OGP_FILE_MAX
PLANE_LEN = 0x00020000
DESC_OFFSET, DESC_LEN, DESC_VERSION = 0x100, 32, 1
CIDR_2E, CIDR_4E, CIDR_VERSION_MASK = 0x281A0761, 0x28100961, 0x1F
PART_NONE, PART_2E, PART_4E = 0, 1, 2

# error codes (fw_verr + ogp_rc): the GUI shows i18n "fw.err.<code>"
ERRORS = ("empty", "too_big", "short", "magic", "format", "hdr_crc", "kind", "target", "dest", "len", "trunc",
          "payload_crc", "vector", "desc", "unsealed", "trailer", "images", "not_filled", "size")


class OgfError(Exception):
    """code: one of ERRORS; detail: an English line like ogp_check_image's `why`"""

    def __init__(self, code, detail=""):
        Exception.__init__(self, "%s: %s" % (code, detail) if detail else code)
        self.code = code
        self.detail = detail


class OgfImage(object):
    """a checked NETGD.OGF (ogp_image)"""
    __slots__ = ("size", "len", "crc", "tail", "version", "target", "layout", "header_crc", "card_size_mismatch")

    def __init__(self, size, len_, crc, tail, version, target, layout, header_crc):
        self.size, self.len, self.crc, self.tail = size, len_, crc, tail
        self.version, self.target, self.layout, self.header_crc = version, target, layout, header_crc
        self.card_size_mismatch = None      # NETGD.OGF's size from the SD listing when it differs (a warning)

    @property
    def sectors(self):
        return self.size // BLOCK

    def as_dict(self):
        return {k: getattr(self, k) for k in self.__slots__}


def crc32(data, value=0):
    return zlib.crc32(data, value) & 0xFFFFFFFF


def _le32(b, off):
    return struct.unpack_from("<I", b, off)[0]


def part_from_cidr(cidr):
    c = cidr & ~CIDR_VERSION_MASK & 0xFFFFFFFF
    if c == CIDR_2E & ~CIDR_VERSION_MASK:
        return PART_2E
    if c == CIDR_4E & ~CIDR_VERSION_MASK:
        return PART_4E
    return PART_NONE


def _sram0_end(part):
    return 0x20000000 + (0x4000 if part == PART_2E else 0x8000)


def _vectors_ok(v, dest, length, part):
    """fwcore.c fw_check_vectors (logic.rs check_vectors)"""
    sp, end = v[0], min(dest + length, 0xFFFFFFFF)
    if sp % 4 != 0 or sp <= 0x20000000 or sp > _sram0_end(part):
        return False
    for h in v[1:4]:
        a = h & ~1
        if not (h & 1) or a < dest or a >= end:
            return False
    return True


def parse_header(block):
    """fw_header_parse_ex(FW_ACCEPT_3): -> dict; raises OgfError"""
    w = struct.unpack_from("<10I", block, 0)
    if w[0] != MAGIC:
        raise OgfError("magic", "not an OGFW image (magic 0x%08x)" % w[0])
    if w[1] != FORMAT_3:
        raise OgfError("format", "format %d (netgd-ogfput takes format 3 only)" % w[1])
    c = crc32(bytes(block[36:40]), crc32(bytes(block[0:32])))
    if c != w[8]:
        raise OgfError("hdr_crc", "header CRC 0x%08x, computed 0x%08x" % (w[8], c))
    if w[2] not in (KIND_CODE, KIND_BITSTREAM):
        raise OgfError("kind", "image kind %d" % w[2])
    return {"kind": w[2], "target": w[3], "dest": w[4], "len": w[5], "crc": w[6], "version": w[7],
            "header_crc": w[8], "layout": w[9]}


def _check_header(h, part):
    """fw_header_check for a format-3 header, FW_LAYOUT_16K"""
    limit = APP_MAX if h["kind"] == KIND_CODE else PLANE_LEN
    if part == PART_NONE:
        raise OgfError("target", "target CIDR 0x%08x is not a SAM3U2E / SAM3U4E" % h["target"])
    if h["layout"] != LAYOUT_16K:
        raise OgfError("dest", "built for layout 0x%x, GDEMU 6.0 needs 0x%x" % (h["layout"], LAYOUT_16K))
    if h["kind"] == KIND_CODE:
        if h["dest"] != APP_BASE:
            raise OgfError("dest", "code at 0x%08x, not 0x%08x" % (h["dest"], APP_BASE))
    elif not (h["dest"] == 0x00100000 and part == PART_4E):
        raise OgfError("dest", "bitstream at 0x%08x" % h["dest"])
    if h["len"] == 0 or h["len"] % BLOCK or h["len"] > limit:
        raise OgfError("len", "payload length %d" % h["len"])


def _check_descriptor(d, image_len):
    """fw_check_descriptor"""
    if d[0:4] != b"NGAP" or _le32(d, 4) != DESC_VERSION:
        raise OgfError("desc", "no NGAP descriptor at +0x100")
    length = _le32(d, 8)
    if length == 0:
        raise OgfError("unsealed", "the descriptor has no length (unsealed image)")
    if crc32(bytes(d[0:28])) != _le32(d, 28):
        raise OgfError("desc", "descriptor CRC mismatch")
    if length != image_len or length % BLOCK:
        raise OgfError("desc", "descriptor length %d, image %d" % (length, image_len))


def check_image(data, card_size=None, strict_size=False):
    """ogp_check_image: -> OgfImage, or raises OgfError.  card_size: the size of NETGD.OGF on the SD card, when
    known (None / 0: not checked).  A different size is only a warning (img.card_size_mismatch): the SD listing
    may be old, and netgd-ogfput checks it again against the drive's INFO before writing anything.
    strict_size=True raises OgfError("size") instead (ogp_check_image's own behaviour)."""
    data = bytes(data)
    n = len(data)
    if n == 0:
        raise OgfError("empty", "the file is empty")
    if n > FILE_MAX:
        raise OgfError("too_big", "%d bytes, at most %d" % (n, FILE_MAX))
    if n < BLOCK:
        raise OgfError("short", "%d bytes: shorter than a header" % n)
    h = parse_header(data[:BLOCK])
    part = part_from_cidr(h["target"])
    _check_header(h, part)
    if n - BLOCK < h["len"]:
        raise OgfError("trunc", "the file ends before the payload (%d of %d bytes)" % (n - BLOCK, h["len"]))
    payload = data[BLOCK:BLOCK + h["len"]]
    c = crc32(payload)
    if c != h["crc"]:
        raise OgfError("payload_crc", "payload CRC 0x%08x, header says 0x%08x" % (c, h["crc"]))
    if h["kind"] == KIND_CODE:
        if not _vectors_ok(struct.unpack_from("<4I", payload, 0), h["dest"], h["len"], part):
            raise OgfError("vector", "the vector table does not fit the part")
        _check_descriptor(payload[DESC_OFFSET:DESC_OFFSET + DESC_LEN], h["len"])
        if crc32(payload[:-4]) != _le32(payload, len(payload) - 4):
            raise OgfError("trailer", "the image CRC in the last 4 bytes does not match")
    # ogfput: one SAM3U2E application image, and nothing after it (the resident refuses bytes after the image)
    if h["kind"] != KIND_CODE or part != PART_2E:
        raise OgfError("images", "not one SAM3U2E application image")
    if n != BLOCK + h["len"]:
        if n - BLOCK - h["len"] >= BLOCK:
            raise OgfError("images", "more than one image in the file")
        raise OgfError("not_filled", "image %d bytes in a file of %d" % (h["len"], n))
    if card_size and card_size != n and strict_size:
        raise OgfError("size", "file %d bytes, NETGD.OGF on the card %d" % (n, card_size))
    img = OgfImage(n, h["len"], h["crc"], _le32(payload, len(payload) - 4), h["version"], h["target"],
                   h["layout"], h["header_crc"])
    if card_size and card_size != n:
        img.card_size_mismatch = card_size
    return img


def check_file(path, card_size=None, strict_size=False):
    with open(path, "rb") as f:
        data = f.read(FILE_MAX + 1)
    return check_image(data, card_size, strict_size)


def build_image(app_len=APP_MAX, version=1, fill=0xFF, seed=0):
    """A synthetic, valid format-3 NETGD.OGF (header + one filled SAM3U2E app image), for the tests and the
    GUI's --demo.  It is NOT firmware: the code is a vector table and filler bytes."""
    if app_len % BLOCK or not BLOCK <= app_len <= APP_MAX:
        raise ValueError("app_len must be a multiple of 512, at most 0x%x" % APP_MAX)
    p = bytearray([fill]) * app_len
    for i in range(0x200, min(app_len - 4, 0x600)):
        p[i] = (i * 7 + seed) & 0xFF
    struct.pack_into("<4I", p, 0, 0x20004000, APP_BASE + 0x41, APP_BASE + 0x81, APP_BASE + 0x81)
    desc = bytearray(DESC_LEN)
    desc[0:4] = b"NGAP"
    struct.pack_into("<II", desc, 4, DESC_VERSION, app_len)
    struct.pack_into("<I", desc, 28, crc32(bytes(desc[0:28])))
    p[DESC_OFFSET:DESC_OFFSET + DESC_LEN] = desc
    struct.pack_into("<I", p, app_len - 4, crc32(bytes(p[:-4])))
    hdr = bytearray(BLOCK)
    struct.pack_into("<8I", hdr, 0, MAGIC, FORMAT_3, KIND_CODE, CIDR_2E, APP_BASE, app_len, crc32(bytes(p)), version)
    struct.pack_into("<I", hdr, 36, LAYOUT_16K)
    struct.pack_into("<I", hdr, 32, crc32(bytes(hdr[36:40]), crc32(bytes(hdr[0:32]))))
    return bytes(hdr + p)


def reseal_header(data):
    """recompute the header CRC after a test changed header words (tests only)"""
    b = bytearray(data)
    struct.pack_into("<I", b, 32, crc32(bytes(b[36:40]), crc32(bytes(b[0:32]))))
    return bytes(b)
