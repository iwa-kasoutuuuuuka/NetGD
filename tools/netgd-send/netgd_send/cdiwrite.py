"""CD sector forms (ECMA-130 EDC / ECC) and the DiscJuggler CDI writer.

Shared by tools/mksdcard (synthetic test images: its CDI writer moved here, output unchanged) and tools/netgd
(CCD / MDS / ISO -> CDI conversion on the PC, LOG R248).  Standard library only.

CDI layout after mkdcdisc (https://gitlab.com/simulant/mkdcdisc, MIT: src/disc_image/formats/cdi.c): the stored
track data back to back (each track's pregap first, then its sectors, then its postgap), then the descriptor, then
a u32 descriptor length; version word 0x80000006 ("CDI v3.5").  The firmware's reader is
common/discimg/src/cdi.rs (`parse_info`): a track's first data sector is at LBA start_lba + pregap - 150 and its
data at (sum of the earlier tracks' pregap + length + postgap sectors) + pregap, times the stored sector size.
"""

import struct

# ----------------------------------------------------------------------------
# EDC / ECC (ECMA-130 section 14 / annex A)
# ----------------------------------------------------------------------------
_EDC_TABLE = []
for _i in range(256):
    _c = _i
    for _ in range(8):
        _c = (_c >> 1) ^ (0xD8018001 if _c & 1 else 0)
    _EDC_TABLE.append(_c)

_F_LUT = bytes(((i << 1) ^ (0x11D if i & 0x80 else 0)) & 0xFF for i in range(256))
_B_LUT_L = [0] * 256
for _i in range(256):
    _B_LUT_L[_i ^ _F_LUT[_i]] = _i
_B_LUT = bytes(_B_LUT_L)

_EDC_MASKS = {}         # data length -> 32 bit masks (see _edc_masks)
_popcount = getattr(int, "bit_count", None) or (lambda x: bin(x).count("1"))      # int.bit_count: Python 3.10+


def _edc_bytewise(data):
    crc = 0
    t = _EDC_TABLE
    for b in data:
        crc = (crc >> 8) ^ t[(crc ^ b) & 0xFF]
    return crc


def _edc_masks(n):
    """The EDC is linear in the data (init 0, no final xor): bit j of the EDC of n bytes is the parity of the data
    (as one little-endian integer) AND masks[j].  The contribution of a set bit depends only on how many bytes
    follow it, so the masks come from walking one byte's eight contributions back through zero bytes."""
    t = _EDC_TABLE
    cur = [t[1 << b] for b in range(8)]
    contrib = [0] * (8 * n)
    for i in range(n - 1, -1, -1):
        contrib[8 * i:8 * i + 8] = cur
        cur = [(c >> 8) ^ t[c & 0xFF] for c in cur]
    masks = []
    for j in range(32):
        bits = "".join("1" if (c >> j) & 1 else "0" for c in reversed(contrib))
        masks.append(int(bits, 2))
    return masks


def edc(data):
    """EDC: CRC with reflected polynomial 0xD8018001 (x^32+x^31+x^16+x^15+x^4+x^3+x+1), init 0, no final xor.
    The sector lengths (2056, 2064, 2332 bytes) go through precomputed parity masks (about eight times faster than a
    byte loop in Python); anything else byte by byte."""
    n = len(data)
    if n not in (2056, 2064, 2332):
        return _edc_bytewise(data)
    masks = _EDC_MASKS.get(n)
    if masks is None:
        masks = _EDC_MASKS[n] = _edc_masks(n)
    m = int.from_bytes(data, "little")
    crc = 0
    for j, mk in enumerate(masks):
        crc |= (_popcount(m & mk) & 1) << j
    return crc


_IDX0 = [(m >> 1) * 86 + (m & 1) for m in range(52)]


def _qg():
    from operator import itemgetter
    return [itemgetter(*[(i + 88 * k) % 2236 for i in _IDX0]) for k in range(43)]


_QG = _qg()


def _xtime(x, n):
    return int.from_bytes(x.to_bytes(n, 'little').translate(_F_LUT), 'little')


def _finish(a, b, n):
    fa = int.from_bytes(a.to_bytes(n, 'little').translate(_F_LUT), 'little')
    res = int.from_bytes((fa ^ b).to_bytes(n, 'little').translate(_B_LUT), 'little')
    return res.to_bytes(n, 'little'), (res ^ b).to_bytes(n, 'little')


def ecc_p(src):
    """172 P-parity bytes; src = sector[12:] (the first 2064 bytes are read)."""
    a = b = 0
    for k in range(24):
        v = int.from_bytes(src[86 * k:86 * k + 86], 'little')
        a ^= v
        b = _xtime(b ^ v, 86)
    p0, p1 = _finish(a, b, 86)
    return p0 + p1


def ecc_q(src):
    """104 Q-parity bytes; src = sector[12:] (the first 2236 bytes are read, P parity included)."""
    a = b = 0
    for g in _QG:
        v = int.from_bytes(bytes(g(src)), 'little')
        a ^= v
        b = _xtime(b ^ v, 52)
    q0, q1 = _finish(a, b, 52)
    return q0 + q1


def add_ecc(sector):
    """Fill P (0x81C) and Q (0x8C8) of a 2352-byte sector bytearray. The header (12..15) must be
    zero when this is called for Mode 2 (the caller restores it)."""
    sector[0x81C:0x81C + 172] = ecc_p(bytes(sector[12:12 + 2064]))
    sector[0x8C8:0x8C8 + 104] = ecc_q(bytes(sector[12:12 + 2236]))


SYNC = b'\x00' + b'\xff' * 10 + b'\x00'


def bcd(n):
    return ((n // 10) << 4) | (n % 10)


def msf_bytes(lba):
    """MSF of the absolute address lba + 150, BCD."""
    f = lba + 150
    return bytes((bcd(f // 4500), bcd((f % 4500) // 75), bcd(f % 75)))


def raw_mode1(lba, user):
    """2352-byte Mode 1 sector: sync, header, 2048 user bytes, EDC, 8 zero bytes, P, Q."""
    assert len(user) == 2048
    s = bytearray(2352)
    s[0:12] = SYNC
    s[12:15] = msf_bytes(lba)
    s[15] = 1
    s[16:2064] = user
    s[2064:2068] = struct.pack('<I', edc(bytes(s[0:2064])))
    add_ecc(s)
    return bytes(s)


FORM1_SUBHEADER = bytes((0, 0, 0x09, 0, 0, 0, 0x09, 0))   # mkdcdisc raw_sector.c


def stored_form1(user):
    """2336-byte Mode 2 Form 1 sector without sync/header, as a CDI data track stores it."""
    assert len(user) == 2048
    s = bytearray(2352)
    s[16:24] = FORM1_SUBHEADER
    s[24:2072] = user
    s[2072:2076] = struct.pack('<I', edc(bytes(s[16:2072])))
    add_ecc(s)           # header bytes are zero here, as ECMA-130 requires for Mode 2
    return bytes(s[16:])


def raw_xa_form1(lba, user):
    """The 2352-byte raw form of a CDI data sector (sync + header with mode 2 + stored 2336 bytes)."""
    return SYNC + msf_bytes(lba) + b'\x02' + stored_form1(user)


FORM2_SUBHEADER = bytes((1, 1, 0x28, 0, 1, 1, 0x28, 0))   # file 1, channel 1, submode Form 2 | data


def stored_form2(payload):
    """2336-byte Mode 2 Form 2 sector without sync/header: subheader, 2324 payload bytes, EDC (LOG R224)."""
    assert len(payload) == 2324
    body = FORM2_SUBHEADER + payload
    return body + struct.pack('<I', edc(body))


_gap = bytearray(2336)           # mkdcdisc write_mode2_pregap
_gap[0:8] = bytes((0, 0, 0x20, 0, 0, 0, 0x20, 0))
_gap[2332:2336] = bytes((0x3F, 0x13, 0xB0, 0xBE))
FORM2_GAP = bytes(_gap)

# ----------------------------------------------------------------------------
# CDI writer
# ----------------------------------------------------------------------------
LEAD_IN, LEAD_OUT_FIRST, LEAD_OUT_NEXT = 4500, 6750, 2250
PREGAP, DATA_POSTGAP, CDDA_MIN = 150, 2, 302
MODE_AUDIO, MODE_1, MODE_2 = 0, 1, 2      # DiscJuggler track mode (descriptor offset 16; cdi.rs OFF_TRACK_MODE)
CDI_V35 = 0x80000006
MAX_CDI_BYTES = 0xFFFFFFFE                # the firmware's parser takes a u32 file length; FAT32 file size


class CdiTrack(object):
    """One track to write.

    mode: MODE_AUDIO / MODE_1 / MODE_2.  sector_size: stored bytes per sector, 2352 (audio, raw Mode 1) or 2336
    (Mode 2 without sync and header: what the firmware reads as 2336, user data at 8).  count: data sectors.
    sectors: a callable returning an iterable of bytes objects, together exactly count * sector_size bytes (any
    chunking).  lba: LBA of the first data sector; None = straight after the previous track (or, for the first track
    of a session, after the previous session's lead-out and lead-in), as mkdcdisc lays a disc out.
    pregap / postgap: sectors of gap fill written before / after the data (Form 2 gap for 2336, zeros for 2352).
    ctrl: the Q control nibble (default 0 for audio, 4 for data).
    After write_cdi: start (the descriptor's start_lba), lba, file_offset (byte offset of the first data sector)."""

    def __init__(self, mode, sector_size, count, sectors, lba=None, pregap=PREGAP, postgap=0, ctrl=None):
        if mode not in (MODE_AUDIO, MODE_1, MODE_2):
            raise ValueError("track mode %r" % (mode,))
        if sector_size not in (2336, 2352) or (sector_size == 2336 and mode != MODE_2):
            raise ValueError("sector size %r for mode %d" % (sector_size, mode))
        if count < 1 or pregap < 0 or postgap < 0:
            raise ValueError("track lengths")
        self.mode, self.sector_size, self.count, self.sectors = mode, sector_size, count, sectors
        self.lba, self.pregap, self.postgap = lba, pregap, postgap
        self.ctrl = (0 if mode == MODE_AUDIO else 4) if ctrl is None else ctrl
        self.start = None
        self.file_offset = None


def layout(sessions):
    """Place the tracks (sets start, lba, file_offset).  Returns (session lengths, disc length) as the descriptor
    gives them: a session is its lead-in + lead-out (6750 after the first session, 2250 after the others) + its
    tracks' pregap + data + postgap sectors."""
    sess_lens = []
    session_start = 0
    total = 0
    base = 0
    for si, sess in enumerate(sessions):
        if not sess:
            raise ValueError("session %d has no tracks" % (si + 1))
        sl = LEAD_IN + (LEAD_OUT_FIRST if si == 0 else LEAD_OUT_NEXT)
        pos = session_start
        for t in sess:
            if t.lba is None:
                t.start = pos
            else:
                t.start = t.lba + PREGAP - t.pregap
                if t.start < 0 or t.start < pos:
                    raise ValueError("track at LBA %d overlaps the one before it" % t.lba)
            t.lba = t.start + t.pregap - PREGAP
            span = t.pregap + t.count + t.postgap
            pos = t.start + span
            sl += span
            t.file_offset = base + t.pregap * t.sector_size
            base += span * t.sector_size
        sess_lens.append(sl)
        total = sess[0].start + sl
        session_start = total
    return sess_lens, total


def descriptor(sessions, total, volname='disc.cdi'):
    """The descriptor bytes (with the trailing u32 length) for tracks placed by layout()."""
    tracks = [t for s in sessions for t in s]
    name = volname.encode('ascii')[:32].ljust(32, b' ')
    marker = bytes((0, 0, 1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF))

    def track_header():
        return (marker + marker + bytes((0xAB, 0, 0x10, len(tracks), 32)) + name + bytes(11) +
                struct.pack('<IIIII', 2, 0, 0x80000000, 360000, 0x980000))
    d = bytearray(struct.pack('<B', len(sessions)))
    for si, row in enumerate(sessions):
        d += struct.pack('<BHI', 0, len(row), 0)
        for ti, t in enumerate(row):
            d += track_header()
            last = ti == len(row) - 1
            # DiscJuggler: track mode 0 audio / 1 Mode 1 / 2 Mode 2; read mode 0 = 2048, 1 = 2336, 2 = 2352 bytes stored
            track_mode = t.mode
            read_mode = 1 if t.sector_size == 2336 else 2
            tl = t.count + t.postgap
            td = bytearray()
            td += struct.pack('<H', 2)
            td += struct.pack('<II', t.pregap, tl)
            td += bytes(6)
            td += struct.pack('<IIIII', track_mode, 0, si, ti, t.start)
            td += struct.pack('<I', tl + t.pregap)
            td += bytes(16)
            td += struct.pack('<II', read_mode, t.ctrl)
            td += bytes(1)
            td += struct.pack('<II', tl + t.pregap, 0)
            td += bytes(12)
            td += struct.pack('<I', 0)
            td += bytes(1)
            td += b'\xff' * 8
            td += struct.pack('<IIII', 1, 0x80, 2, 0x10)
            td += struct.pack('<I', 44100)
            td += bytes(42)
            td += struct.pack('<I', 0xFFFFFFFF)
            td += bytes(12)
            td += struct.pack('<B', track_mode if last else 0)
            td += bytes(5)
            td += struct.pack('<BB', 0 if last else 1, 0)
            td += struct.pack('<I', t.start)
            assert len(td) == 188, len(td)
            d += td if last else td[:-8]
    d += struct.pack('<BHI', 0, 0, 0)
    d += track_header()
    d += struct.pack('<I', total)
    d += bytes((32,)) + name
    d += bytes(1) + struct.pack('<II', 1, 1) + bytes(13) + struct.pack('<I', 0)
    d += bytes(1) + struct.pack('<II', 0, 0) + bytes(3) + struct.pack('<I', CDI_V35)
    d += struct.pack('<I', len(d) + 4)
    return bytes(d)


def write_cdi(f, sessions, volname='disc.cdi'):
    """Write a CDI to the open binary file f.  sessions: a list of sessions, each a list of CdiTrack.
    Returns {"session_lengths", "disc_length", "data_bytes", "descriptor_bytes"}.  Raises ValueError when a track's
    sectors() does not give exactly count * sector_size bytes or the file would pass MAX_CDI_BYTES."""
    sess_lens, total = layout(sessions)
    data_end = sum((t.pregap + t.count + t.postgap) * t.sector_size for s in sessions for t in s)
    d = descriptor(sessions, total, volname)
    if data_end + len(d) > MAX_CDI_BYTES:
        raise ValueError("the CDI would be %d bytes (at most %d)" % (data_end + len(d), MAX_CDI_BYTES))
    for sess in sessions:
        for t in sess:
            gap = FORM2_GAP if t.sector_size == 2336 else bytes(2352)   # audio / Mode 1 gaps: zero sectors
            f.write(gap * t.pregap)
            want = t.count * t.sector_size
            got = 0
            for chunk in t.sectors():
                got += len(chunk)
                if got > want:
                    break
                f.write(chunk)
            if got != want:
                raise ValueError("track at LBA %d: %d bytes of sector data, %d expected" % (t.lba, got, want))
            if t.postgap:
                f.write(gap * t.postgap)
    f.write(d)
    return {"session_lengths": sess_lens, "disc_length": total, "data_bytes": data_end, "descriptor_bytes": len(d)}
