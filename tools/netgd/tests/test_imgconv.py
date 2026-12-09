"""CCD / MDS / ISO images converted on the PC (netgd/imgconv.py, LOG R248): parsing, placement of session 2, the CDI
the firmware's parser reads (a Python mirror of common/discimg/src/cdi.rs, and the Rust parser itself through
`cargo run --example inspect` when cargo is there), the GD cue set, refusals, and `send` / `convert` / MCP against
the fake DC.  Every image is synthetic: tools/mksdcard's sector generator (the same layout as its CDI images), no
game data."""

import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

from support import DcTest, HERE, ROOT

TOOLS = os.path.dirname(ROOT)
REPO = os.path.dirname(TOOLS)
if os.path.join(TOOLS, "mksdcard") not in sys.path:
    sys.path.insert(0, os.path.join(TOOLS, "mksdcard"))

import mksdcard as m  # noqa: E402
from netgd import cli, cue as cuemod, imgconv, msg, ops  # noqa: E402
from netgd_send import cdiwrite as cw  # noqa: E402

IMG = 40
DATA = 400
RAW = 2352
SUB = 96
S2 = 302 + 11400            # session 2 starts at 11702 (one 302-sector audio track in session 1)


# ------------------------------------------------------------------------------------------------ synthetic discs

def direct_cdi(folder, data=DATA):
    """mksdcard's own CDI (audio session, then a Mode 2 Form 1 data session): the reference"""
    e = m.build_cdi(folder, IMG, [[("audio", 302, None)], [("data", data, "NETGD CONV")]])
    return os.path.join(folder, "disc.cdi"), e["tracks"]


def raw_sessions(tracks):
    """the raw 2,352-byte sectors of each session of mksdcard's CDI layout as a CD drive reads them (the data
    track's 2-sector postgap included)"""
    t1, t2 = tracks
    s1 = [m.stored_sector(t1, lba) for lba in range(t1["start_lba"], t1["start_lba"] + t1["sector_count"])]
    s2 = []
    for n in range(t2["sector_count"] + t2["postgap"]):
        lba = t2["start_lba"] + n
        body = m.stored_sector(t2, lba) if n < t2["sector_count"] else m.FORM2_GAP
        s2.append(m.SYNC + m.msf_bytes(lba) + b"\x02" + body)
    return s1, s2


def gap_raw(lba0, n):
    """raw Mode 2 gap sectors (what a drive reads in a session's first pregap)"""
    return [m.SYNC + m.msf_bytes(lba0 + i) + b"\x02" + m.FORM2_GAP for i in range(n)]


def write_ccd(folder, tracks, stem="Game", pregap_in_img=False, scrambled=0, extra=b"", cut=0):
    os.makedirs(folder, exist_ok=True)
    s1, s2 = raw_sessions(tracks)
    lead1, lead2 = len(s1), S2 + len(s2)
    img = b"".join(s1) + (b"".join(gap_raw(S2 - 150, 150)) if pregap_in_img else b"") + b"".join(s2) + extra
    if cut:
        img = img[:-cut]
    with open(os.path.join(folder, stem + ".img"), "wb") as f:
        f.write(img)
    with open(os.path.join(folder, stem + ".sub"), "wb") as f:
        f.write(bytes(SUB * (len(img) // RAW)))
    entries = [(1, 0xA0, 1, 0, 1 * 4500 - 150), (1, 0xA1, 1, 0, 1 * 4500 - 150), (1, 0xA2, 1, 0, lead1),
               (1, 0x01, 1, 0, 0), (1, 0xB0, 5, 0, 0),
               (2, 0xA0, 1, 4, 2 * 4500), (2, 0xA1, 1, 4, 2 * 4500), (2, 0xA2, 1, 4, lead2),
               (2, 0x02, 1, 4, S2)]
    lines = ["[CloneCD]", "Version=3", "[Disc]", "TocEntries=%d" % len(entries), "Sessions=2",
             "DataTracksScrambled=%d" % scrambled, "CDTextLength=0", "[Session 1]", "PreGapMode=0", "PreGapSubC=0",
             "[Session 2]", "PreGapMode=2", "PreGapSubC=0"]
    for i, (sess, point, adr, ctrl, plba) in enumerate(entries):
        lines += ["[Entry %d]" % i, "Session=%d" % sess, "Point=0x%02x" % point, "ADR=0x%02x" % adr,
                  "Control=0x%02x" % ctrl, "TrackNo=0", "AMin=0", "ASec=0", "AFrame=0", "ALBA=-150", "Zero=0",
                  "PMin=0", "PSec=0", "PFrame=0", "PLBA=%d" % plba]
    lines += ["[TRACK 1]", "MODE=0", "INDEX 1=0", "[TRACK 2]", "MODE=2", "INDEX 1=%d" % S2]
    p = os.path.join(folder, stem + ".ccd")
    with open(p, "w", newline="\r\n") as f:
        f.write("\n".join(lines) + "\n")
    return p


def write_mds(folder, tracks, stride=RAW, pregap_in_file=True, stem="Game", version=1, sub_flag=None, cut=0):
    os.makedirs(folder, exist_ok=True)
    s1, s2 = raw_sessions(tracks)

    def store(secs):
        if stride == RAW:
            return b"".join(secs)
        return b"".join(s + bytes((i * 7 + j) & 0xFF for j in range(SUB)) for i, s in enumerate(secs))
    t1 = store(s1)
    t2 = (store(gap_raw(S2 - 150, 150)) if pregap_in_file else b"") + store(s2)
    mdf = t1 + t2
    if cut:
        mdf = mdf[:-cut]
    with open(os.path.join(folder, stem + ".mdf"), "wb") as f:
        f.write(mdf)
    sub = (8 if stride != RAW else 0) if sub_flag is None else sub_flag
    sess_off, tb = 88, 88 + 48
    extra_at = tb + 8 * 80
    footer_at = extra_at + 16
    name_at = footer_at + 16
    hdr = bytearray(88)
    hdr[0:16] = b"MEDIA DESCRIPTOR"
    hdr[16:18] = bytes((version, 5))
    struct.pack_into("<HH", hdr, 18, 1, 2)
    struct.pack_into("<I", hdr, 80, sess_off)
    sess = struct.pack("<iiHBBHHII", -150, len(s1), 1, 4, 3, 1, 1, 0, tb) + \
        struct.pack("<iiHBBHHII", S2 - 150, S2 + len(s2), 2, 4, 3, 2, 2, 0, tb + 4 * 80)
    blocks = b""
    rows = [(0xA9, 0x10, 1, 0, 0, 0), (0xAC, 0x14, 2, S2, len(t1), 1)]
    for si, (mode, adr_ctl, point, lba, off, k) in enumerate(rows):
        for p in (0xA0, 0xA1, 0xA2):
            b = bytearray(80)
            b[2], b[4] = adr_ctl, p
            blocks += bytes(b)
        b = bytearray(80)
        b[0], b[1], b[2], b[4] = mode, sub, adr_ctl, point
        struct.pack_into("<IH", b, 12, extra_at + 8 * k, stride)
        struct.pack_into("<iQII", b, 36, lba, off, 1, footer_at)
        blocks += bytes(b)
    extra = struct.pack("<II", 150, len(s1)) + struct.pack("<II", 150, len(s2))
    footer = struct.pack("<IIII", name_at, 0, 0, 0) + b"*.mdf\0"
    p = os.path.join(folder, stem + ".mds")
    with open(p, "wb") as f:
        f.write(bytes(hdr) + sess + blocks + extra + footer)
    return p


def pvd(vss, root):
    s = bytearray(2048)
    s[0:7] = b"\x01CD001\x01"
    s[40:72] = b"NETGD_CONV".ljust(32)
    struct.pack_into("<I", s, 80, vss)
    struct.pack_into(">I", s, 84, vss)
    s[156] = 34
    struct.pack_into("<I", s, 158, root)
    struct.pack_into(">I", s, 162, root)
    return bytes(s)


def root_dir(extent):
    """a directory sector whose first record is "." (extent = itself, directory flag)"""
    s = bytearray(2048)
    s[0] = 34
    struct.pack_into("<I", s, 2, extent)
    struct.pack_into(">I", s, 6, extent)
    struct.pack_into("<I", s, 10, 2048)
    struct.pack_into(">I", s, 14, 2048)
    s[25], s[32], s[33] = 2, 1, 0
    return bytes(s)


def write_iso(path, lba, n=64, ip="NETGD CONV ISO", vss=None, pad=0, fake_root_at=None):
    """an ISO whose sector k is mksdcard's user data of LBA lba + k (IP.BIN in sector 0), sector 16 a PVD,
    sector 18 the root directory; pad: zero sectors after the volume (not in its size, as cdrtools pads);
    fake_root_at: another file sector that also looks like the root directory"""
    secs = [m.user_data(IMG, 2, lba + k, ip if k == 0 and ip else None) for k in range(n)]
    secs[16] = pvd(lba + n if vss is None else vss, lba + 18)
    secs[18] = root_dir(lba + 18)
    secs += [bytes(2048)] * pad
    if fake_root_at is not None:
        secs[fake_root_at] = root_dir(lba + 18)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(b"".join(secs))
    return path


# ------------------------------------------------------------------------------------------------ CDI reader

def parse_cdi(path):
    """common/discimg/src/cdi.rs parse_info, line for line: (sessions, boot_track, [(number, session, lba, ctrl,
    ssize, count, offset, mode)])"""
    with open(path, "rb") as f:
        data = f.read()
    n = len(data)
    version, off = struct.unpack_from("<II", data, n - 8)
    assert version == 0x80000006, hex(version)
    start = n - off
    sessions = data[start]
    cur = start + 1
    base, number, boot, sess_no, out = 0, 1, 1, 0, []
    for _ in range(sessions):
        count = struct.unpack_from("<H", data, cur + 1)[0]
        cur += 7
        if count:
            sess_no += 1
        for ti in range(count):
            if ti == 0:
                boot = number
            name_len = data[cur + 24]
            td = cur + 25 + name_len + 31
            pregap, scount = struct.unpack_from("<II", data, td + 2)
            mode = struct.unpack_from("<I", data, td + 16)[0]
            slba, total = struct.unpack_from("<II", data, td + 32)
            read_mode, control = struct.unpack_from("<II", data, td + 56)
            ss = {0: 2048, 1: 2336, 2: 2352}[read_mode]
            out.append((number, sess_no, slba + pregap - 150, control & 0xF, ss, scount, base + pregap * ss, mode))
            base += total * ss
            number += 1
            cur = td + (188 if ti + 1 == count else 180)
    return sessions, boot, out


def rust_inspect(path):
    """the firmware's parser (common/discimg examples/inspect) on the file, or None without cargo"""
    if not shutil.which("cargo") or os.environ.get("NETGD_TEST_CARGO") == "0":
        return None
    d = os.path.join(REPO, "common", "discimg")
    r = subprocess.run(["cargo", "run", "-q", "--example", "inspect", "--", path], cwd=d, capture_output=True,
                       text=True)
    if r.returncode != 0:
        raise AssertionError("inspect failed: " + r.stdout + r.stderr[-500:])
    return r.stdout.splitlines()


class Tmp(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="_conv_", dir=HERE)
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def p(self, *a):
        return os.path.join(self.tmp, *a)


class CdiConversionTest(Tmp):
    @classmethod
    def setUpClass(cls):
        cls.ref_dir = tempfile.mkdtemp(prefix="_conv_ref_", dir=HERE)
        cls.ref, cls.tracks = direct_cdi(cls.ref_dir)
        with open(cls.ref, "rb") as f:
            cls.ref_bytes = f.read()

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.ref_dir, True)

    def convert(self, src):
        out = self.p("out")
        r = imgconv.convert(src, out)
        self.assertEqual(r["kind"], "cdi")
        with open(os.path.join(out, "disc.cdi"), "rb") as f:
            return f.read(), r

    def test_ccd_gives_the_direct_cdi(self):
        for pre in (False, True):           # session 2's pregap in the .img or not: the data headers decide
            with self.subTest(pregap_in_img=pre):
                src = write_ccd(self.p("ccd%d" % pre), self.tracks, pregap_in_img=pre)
                d = imgconv.read_ccd(src)
                self.assertEqual([(t.number, t.session, t.lba, t.count, t.mode) for t in d.tracks()],
                                 [(1, 1, 0, 302, 0), (2, 2, S2, DATA + 2, 2)])
                self.assertEqual(d.tracks()[1].offset, (302 + (150 if pre else 0)) * RAW)
                data, r = self.convert(src)
                self.assertEqual(data, self.ref_bytes)
                self.assertEqual(r["title"], "NETGD CONV")
                shutil.rmtree(self.p("out"))

    def test_mds_gives_the_direct_cdi(self):
        for stride in (RAW, RAW + SUB):
            for pre in (True, False):
                with self.subTest(stride=stride, pregap_in_file=pre):
                    src = write_mds(self.p("mds%d%d" % (stride, pre)), self.tracks, stride, pre)
                    d = imgconv.read_mds(src)
                    t2 = d.tracks()[1]
                    self.assertEqual((t2.session, t2.lba, t2.count, t2.mode, t2.stride), (2, S2, DATA + 2, 2, stride))
                    self.assertEqual(t2.offset, (302 + (150 if pre else 0)) * stride)
                    data, _r = self.convert(src)
                    self.assertEqual(data, self.ref_bytes)
                    shutil.rmtree(self.p("out"))

    def test_the_firmware_parser_reads_it(self):
        src = write_ccd(self.p("ccd"), self.tracks)
        self.convert(src)
        out = self.p("out", "disc.cdi")
        sessions, boot, rows = parse_cdi(out)
        self.assertEqual((sessions, boot), (2, 2))
        self.assertEqual(rows, [(1, 1, 0, 0, 2352, 302, 150 * 2352, 0),
                                (2, 2, S2, 4, 2336, DATA + 2, (150 + 302) * 2352 + 150 * 2336, 2)])
        # the data sector at LBA 11702 holds the IP.BIN, 8 bytes in (the subheader)
        with open(out, "rb") as f:
            f.seek(rows[1][6])
            self.assertTrue(f.read(2336)[8:].startswith(b"SEGA SEGAKATANA "))
        lines = rust_inspect(out)
        if lines is None:
            self.skipTest("cargo not found")
        self.assertEqual(lines[0], "format=cdi sessions=2 tracks=2")
        self.assertEqual(lines[1:], ["track %d lba=%d ctrl=%d ssize=%d count=%d offset=%d file=-" % (
            n, lba, ctrl, ss, cnt, off) for n, _s, lba, ctrl, ss, cnt, off, _m in rows])

    def test_refusals(self):
        cases = [
            ("truncated .img", lambda d: write_ccd(d, self.tracks, cut=RAW), "truncated"),
            ("odd .img", lambda d: write_ccd(d, self.tracks, cut=100), "2,352-byte"),
            ("bigger .img", lambda d: write_ccd(d, self.tracks, extra=bytes(RAW * 3)), "truncated"),
            ("scrambled", lambda d: write_ccd(d, self.tracks, scrambled=1), "scrambled"),
            ("mds v2", lambda d: write_mds(d, self.tracks, version=2), "version 2"),
            ("2448 no flag", lambda d: write_mds(d, self.tracks, RAW + SUB, sub_flag=0), "no subchannel flag"),
            ("flag 2352", lambda d: write_mds(d, self.tracks, RAW, sub_flag=8), "subchannel flag but"),
            ("mdf cut", lambda d: write_mds(d, self.tracks, cut=RAW), "truncated"),
        ]
        for what, make, text in cases:
            with self.subTest(what):
                src = make(self.p(what.replace(" ", "_")))
                with self.assertRaises(imgconv.ConvError) as cm:
                    imgconv.convert(src, self.p("o_" + what.replace(" ", "_")))
                self.assertIn(text, str(cm.exception))
                self.assertFalse(os.path.exists(self.p("o_" + what.replace(" ", "_"), "disc.cdi")))
        # the .img that belongs to another .ccd (data headers at other LBAs)
        src = write_ccd(self.p("moved"), self.tracks)
        with open(src) as f:
            text = f.read()
        with open(src, "w") as f:
            lead2 = S2 + DATA + 2               # the whole of session 2 one sector later
            f.write(text.replace("INDEX 1=%d" % S2, "INDEX 1=%d" % (S2 + 1)).replace(
                "PLBA=%d" % S2, "PLBA=%d" % (S2 + 1)).replace("PLBA=%d" % lead2, "PLBA=%d" % (lead2 + 1)))
        with self.assertRaises(imgconv.ConvError) as cm:
            imgconv.read_ccd(src)
        self.assertIn("not a raw data sector", str(cm.exception))
        os.remove(self.p("moved", "Game.img"))
        with self.assertRaises(imgconv.ConvError):
            imgconv.read_ccd(src)


class IsoTest(Tmp):
    def test_gd_layout_gives_a_cue_set(self):
        iso = write_iso(self.p("src", "game.iso"), 45000)
        info = imgconv.inspect_iso(iso)
        self.assertEqual((info.layout, info.lba, info.sectors, info.title), ("gd", 45000, 64, "NETGD CONV ISO"))
        r = imgconv.convert(iso, self.p("out"))
        self.assertEqual(r["kind"], "cue")
        sheet = cuemod.read_cue(self.p("out", "disc.cue"))         # the firmware's cue rules (cue.rs mirror)
        self.assertTrue(sheet.hd)
        self.assertEqual([(t.number, t.ctrl, t.sector, t.lba, t.count, t.offset, t.file.name) for t in sheet.tracks],
                         [(1, 4, 2352, 0, 300, 0, "track01.bin"), (2, 0, 2352, 450, 302, 150 * 2352, "track02.raw"),
                          (3, 4, 2048, 45000, 64, 0, "track03.iso")])
        with open(iso, "rb") as a, open(self.p("out", "track03.iso"), "rb") as b:
            self.assertEqual(a.read(), b.read())
        with open(self.p("out", "track01.bin"), "rb") as f:
            t1 = f.read()
        self.assertEqual(t1[RAW * 7:RAW * 8], m.raw_mode1(7, bytes(2048)))     # valid headers, EDC / ECC
        with open(self.p("out", "name.txt"), "rb") as f:
            self.assertEqual(f.read(), b"NETGD CONV ISO\n")
        self.assertEqual(ops.ip_bin_title(self.p("out", "disc.cue")), "NETGD CONV ISO")
        # again without --force: refused, with it: the same files
        with self.assertRaises(imgconv.ConvError):
            imgconv.convert(iso, self.p("out"))
        imgconv.convert(iso, self.p("out"), force=True)

    def test_padded_isos(self):
        """cdrtools pads 150 sectors after the volume, outside its size: the root directory decides the LBA"""
        for lba, layout in ((45000, "gd"), (S2, "mil")):
            with self.subTest(layout):
                iso = write_iso(self.p(layout, "pad.iso"), lba, pad=150)
                info = imgconv.inspect_iso(iso)
                self.assertEqual((info.layout, info.lba, info.sectors), (layout, lba, 64 + 150))
                r = imgconv.convert(iso, self.p("out_" + layout))
                if layout == "gd":
                    sheet = cuemod.read_cue(self.p("out_gd", "disc.cue"))
                    self.assertEqual((sheet.tracks[2].lba, sheet.tracks[2].count), (45000, 64 + 150))
                else:
                    self.assertEqual(parse_cdi(self.p("out_mil", "disc.cdi"))[2][1][2], S2)
                self.assertEqual(r["kind"], "cue" if layout == "gd" else "cdi")

    def test_mil_layout_gives_the_direct_cdi_layout(self):
        n = 64
        iso = write_iso(self.p("src", "selfboot.iso"), S2, n, ip="NETGD CONV")
        self.assertEqual(imgconv.inspect_iso(iso).layout, "mil")
        r = imgconv.convert(iso, self.p("out"))
        self.assertEqual(r["kind"], "cdi")
        ref, _tracks = direct_cdi(self.p("ref"), data=n)
        with open(ref, "rb") as f:
            want = f.read()
        with open(self.p("out", "disc.cdi"), "rb") as f:
            got = f.read()
        self.assertEqual(len(got), len(want))
        self.assertEqual(parse_cdi(self.p("out", "disc.cdi")), parse_cdi(ref))
        # the data session is byte for byte mksdcard's, but for sector 16 (the PVD); the audio is silence here
        d0 = (150 + 302) * RAW + 150 * 2336
        pvd_at = d0 + 16 * 2336
        self.assertEqual(got[d0:pvd_at], want[d0:pvd_at])
        self.assertEqual(got[pvd_at + 3 * 2336:], want[pvd_at + 3 * 2336:])     # 16 PVD, 18 root directory
        with open(iso, "rb") as f:
            f.seek(16 * 2048)
            self.assertEqual(got[pvd_at:pvd_at + 2336], cw.stored_form1(f.read(2048)))
        self.assertEqual(got[150 * RAW:452 * RAW], bytes(302 * RAW))
        lines = rust_inspect(self.p("out", "disc.cdi"))
        if lines is not None:
            self.assertEqual(lines, rust_inspect(ref))

    def test_refusals(self):
        cases = [("plain", dict(lba=0, vss=64), "plain ISO"),
                 ("no ip", dict(lba=45000, ip=None), "no IP.BIN"),
                 ("odd lba", dict(lba=5000), "neither"),
                 ("bad vss", dict(lba=45000, vss=45000 + 1000), "root directory is not where"),
                 ("ambiguous", dict(lba=45000, pad=150, fake_root_at=18 + 150), "ambiguous")]
        for what, kw, text in cases:
            with self.subTest(what):
                lba = kw.pop("lba")
                iso = write_iso(self.p(what.replace(" ", "_"), "x.iso"), lba, **kw)
                with self.assertRaises(imgconv.ConvError) as cm:
                    imgconv.inspect_iso(iso)
                self.assertIn(text, str(cm.exception))
        bad = self.p("short.iso")
        with open(bad, "wb") as f:
            f.write(bytes(2048 * 20 + 5))
        self.assertRaises(imgconv.ConvError, imgconv.inspect_iso, bad)
        with open(bad, "wb") as f:
            f.write(bytes(2048 * 20))
        with self.assertRaises(imgconv.ConvError) as cm:
            imgconv.inspect_iso(bad)
        self.assertIn("primary volume descriptor", str(cm.exception))


class GuiDropTest(Tmp):
    def test_drop_ccd_with_its_files(self):
        from netgd.gui import i18n, models
        i18n.set_language("en")
        _ref, tracks = direct_cdi(self.p("ref"))
        src = write_ccd(self.p("g"), tracks)
        files = [src, self.p("g", "Game.img"), self.p("g", "Game.sub")]
        plan = models.plan_drop(files, None, lambda: "05")
        self.assertEqual((plan.kind, plan.image, plan.folder), ("image", src, "05"))
        self.assertEqual(models.image_files(src), [src, self.p("g", "Game.img")])
        self.assertIn("converted on the PC", plan.confirm_text())
        i18n.set_language("ja")


class InputTest(Tmp):
    def test_mds_name_must_stay_in_its_folder(self):
        _ref, tracks = direct_cdi(self.p("ref"))
        for evil in (b"*\\..\\..\\evil.bin\0", b"*/../evil.bin\0", b"..\\evil.mdf\0", b"*.\0", b"x.mdf\0"):
            with self.subTest(evil):
                src = write_mds(self.p("m"), tracks)
                with open(src, "rb") as f:
                    b = f.read()
                at = b.index(b"*.mdf\0")
                with open(src, "wb") as f:
                    f.write(b[:at] + evil)
                if evil == b"x.mdf\0":        # a plain other name: looked up next to the .mds (missing here)
                    with self.assertRaises(imgconv.ConvError) as cm:
                        imgconv.read_mds(src)
                    self.assertIn("missing", str(cm.exception))
                    continue
                with self.assertRaises(imgconv.ConvError) as cm:
                    imgconv.read_mds(src)
                self.assertIn("not a plain file name", str(cm.exception))
                with self.assertRaises(imgconv.ConvError):
                    imgconv.source_files(src)

    def test_leading_zero_numbers_in_ccd(self):
        _ref, tracks = direct_cdi(self.p("ref"))
        src = write_ccd(self.p("c"), tracks)
        with open(src) as f:
            text = f.read()
        with open(src, "w") as f:
            f.write(text.replace("Session=1", "Session=01").replace("Session=2", "Session=02"))
        self.assertEqual([t.session for t in imgconv.read_ccd(src).tracks()], [1, 2])

    def test_bad_input_creates_no_folder(self):
        iso = write_iso(self.p("p", "plain.iso"), 0, vss=64)
        with self.assertRaises(imgconv.ConvError):
            imgconv.convert(iso, self.p("never"))
        self.assertFalse(os.path.exists(self.p("never")))

    def test_gd_set_write_leaves_no_part_files(self):
        iso = write_iso(self.p("g", "game.iso"), 45000)
        real = shutil.copyfile

        def boom(a, b):
            real(a, b)
            raise KeyboardInterrupt
        imgconv.shutil.copyfile = boom
        try:
            with self.assertRaises(KeyboardInterrupt):
                imgconv.convert(iso, self.p("o"))
        finally:
            imgconv.shutil.copyfile = real
        self.assertEqual(sorted(os.listdir(self.p("o"))), [])
        imgconv.convert(iso, self.p("o"))
        self.assertEqual(sorted(os.listdir(self.p("o"))), sorted(["disc.cue", "name.txt", "track01.bin",
                                                                    "track02.raw", "track03.iso"]))


class WriterTest(unittest.TestCase):
    def test_fast_edc_matches_the_byte_loop(self):
        import random
        rnd = random.Random(5)
        for n in (2056, 2064, 2332, 7, 0):
            data = bytes(rnd.getrandbits(8) for _ in range(n))
            self.assertEqual(cw.edc(data), cw._edc_bytewise(data), n)

    def test_overlap_and_short_track_are_refused(self):
        t1 = cw.CdiTrack(cw.MODE_AUDIO, RAW, 302, lambda: [bytes(RAW * 302)], lba=0)
        t2 = cw.CdiTrack(cw.MODE_2, 2336, 4, lambda: [bytes(2336 * 4)], lba=1000)    # inside session 1's lead-out
        with self.assertRaises(ValueError):
            cw.write_cdi(io.BytesIO(), [[t1], [t2]])
        t2 = cw.CdiTrack(cw.MODE_2, 2336, 4, lambda: [bytes(2336 * 3)], lba=S2)
        with self.assertRaises(ValueError):
            cw.write_cdi(io.BytesIO(), [[t1], [t2]])


# ------------------------------------------------------------------------------------------------ send / convert

class SendTest(DcTest):
    def setUp(self):
        super(SendTest, self).setUp()
        ref_dir = self.path("ref")
        self.ref, self.tracks = direct_cdi(ref_dir)
        with open(self.ref, "rb") as f:
            self.ref_bytes = f.read()
        # temporary conversions go into a folder of this test: it must be empty after every send
        self.conv_tmp = self.path("systemp")
        os.makedirs(self.conv_tmp)
        old = tempfile.tempdir
        tempfile.tempdir = self.conv_tmp
        self.addCleanup(setattr, tempfile, "tempdir", old)

    def assertNoTemp(self):
        self.assertEqual(os.listdir(self.conv_tmp), [])

    def test_send_ccd_and_resume(self):
        src = write_ccd(self.path("game"), self.tracks)
        log = []

        def stop(done, total, name):
            if done > len(self.ref_bytes) // 2:
                raise KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            ops.send_image(self.c, src, slot=7, progress=stop, log=lambda k, kw: log.append(k))
        self.assertIn("convert", log)
        self.assertNoTemp()
        self.assertEqual(self.c.probe("/07")["class"], "partial")
        r = ops.send_image(self.c, src, slot="auto")          # converted again, the same bytes: resumes
        self.assertEqual((r["folder"], r["kind"], r["resumed"]), ("/07", "cdi", True))
        self.assertEqual(self.dc.read("/07/DISC.CDI"), self.ref_bytes)
        self.assertEqual(self.dc.read("/07/name.txt"), b"NETGD CONV\n")
        self.assertNoTemp()

    def test_send_mds_with_own_name_txt(self):
        src = write_mds(self.path("mds"), self.tracks, RAW + SUB)
        self.write("mds/name.txt", b"My Title\n")
        r = ops.send_image(self.c, src, slot=8)
        self.assertEqual(r["kind"], "cdi")
        self.assertEqual(self.dc.read("/08/DISC.CDI"), self.ref_bytes)
        self.assertEqual(self.dc.read("/08/name.txt"), b"My Title\n")
        self.assertNoTemp()

    def test_send_gd_iso_as_cue_job_and_as_plain_files(self):
        iso = write_iso(self.path("iso", "game.iso"), 45000)
        r = ops.send_image(self.c, iso, slot=9)
        self.assertEqual((r["kind"], r["files"]), ("cue", 5))
        names = sorted(e["name"] for e in self.c.ls("/09"))
        self.assertEqual(names, sorted(["track01.bin", "track02.raw", "track03.iso", "DISC.CUE", "name.txt",
                                        "NETGD.MF"]))
        with open(iso, "rb") as f:
            self.assertEqual(self.dc.read("/09/track03.iso"), f.read())
        self.assertEqual(self.dc.read("/09/DISC.CUE"), imgconv.GD_CUE.encode("ascii"))
        self.assertEqual(self.dc.read("/09/name.txt"), b"NETGD CONV ISO\n")
        self.assertTrue(self.c.verify("/09")["ok"])
        r = ops.send_image(self.c, iso, slot=9)                # complete: nothing to send
        self.assertTrue(r["resumed"])
        self.assertNoTemp()
        self.dc.image_types = None                               # an older netgd-mgr: plain files, the .cue last
        r = ops.send_image(self.c, iso, slot=10)
        self.assertEqual((r["kind"], r["job"]), ("cue", None))
        self.assertEqual(self.dc.read("/10/disc.cue"), imgconv.GD_CUE.encode("ascii"))

    def test_send_mil_iso(self):
        iso = write_iso(self.path("mil", "selfboot.iso"), S2)
        r = ops.send_image(self.c, iso, slot=11, title="Self Boot")
        self.assertEqual(r["kind"], "cdi")
        got = self.write("got/disc.cdi", self.dc.read("/11/DISC.CDI"))
        sessions, boot, rows = parse_cdi(got)
        self.assertEqual((sessions, boot, rows[1][2], rows[1][5]), (2, 2, S2, 64 + 2))
        self.assertEqual(self.dc.read("/11/name.txt"), b"Self Boot\n")
        self.assertNoTemp()

    def test_refused_image_sends_nothing(self):
        iso = write_iso(self.path("plain", "x.iso"), 0, vss=64)
        n = len(self.dc.requests)
        with self.assertRaises(ops.ImageError):
            ops.send_image(self.c, iso, slot=12)
        self.assertFalse(any(meth != "GET" for meth, _u in self.dc.requests[n:]))
        self.assertFalse(self.dc.exists("/12"))
        self.assertNoTemp()

    def cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "--lang", "en", "-q"] + list(args),
                        out=out, err=err, inp=io.StringIO(""))
        msg.set_lang(None)
        return code, out.getvalue(), err.getvalue()

    def test_cli_send_and_convert(self):
        src = write_ccd(self.path("game"), self.tracks)
        code, out, err = self.cli("send", src, "--slot", "13")
        self.assertEqual(code, 0, out + err)
        self.assertIn("converting", out)
        self.assertEqual(self.dc.read("/13/DISC.CDI"), self.ref_bytes)
        n = len(self.dc.requests)
        code, out, err = self.cli("convert", src, self.path("card", "05"))
        self.assertEqual(code, 0, out + err)
        self.assertEqual(len(self.dc.requests), n)              # offline: no request to the Dreamcast
        with open(self.path("card", "05", "disc.cdi"), "rb") as f:
            self.assertEqual(f.read(), self.ref_bytes)
        code, out, err = self.cli("convert", src, self.path("card", "05"))
        self.assertEqual(code, 1)
        self.assertIn("--force", err)
        code, out, err = self.cli("convert", write_iso(self.path("p", "p.iso"), 0, vss=64), self.path("card", "06"))
        self.assertEqual(code, 1)
        self.assertIn("plain ISO", err)
        self.assertNoTemp()


class McpTest(Tmp):
    def setUp(self):
        super(McpTest, self).setUp()
        from fake_dc import FakeDC
        from netgd.client import NetgdClient
        from netgd.mcp.core_adapter import CoreBackend
        from netgd.mcp.paths import PcRoots
        from netgd.mcp.tools import NetgdTools
        self.root = self.p("root")
        os.makedirs(self.root)
        self.dc = FakeDC().start()
        self.addCleanup(self.dc.stop)
        c = NetgdClient(self.dc.host, self.dc.port, timeout=10, retries=1)
        c.poll_s = c.backoff_s = 0.02
        self.backend = CoreBackend(host=self.dc.host, port=self.dc.port, client=c)
        self.Tools, self.Roots = NetgdTools, PcRoots
        self.t = NetgdTools(self.backend, PcRoots([self.root]), approval_wait_s=1.0, tick_s=0.05)
        self.addCleanup(lambda: [j.wait(10) for j in self.t.jobs.all()])
        ref, self.tracks = direct_cdi(self.p("ref"))
        with open(ref, "rb") as f:
            self.ref_bytes = f.read()

    def test_send_ccd(self):
        src = write_ccd(os.path.join(self.root, "game"), self.tracks)
        r = self.t.sd_send_image(src, slot=6, wait_s=60)
        self.assertEqual(r["status"], "done", r)
        self.assertEqual(r["result"]["kind"], "cdi")
        self.assertEqual(self.dc.read("/06/DISC.CDI"), self.ref_bytes)

    def test_img_outside_the_roots_is_refused(self):
        from netgd.mcp.tools import ToolError
        src = write_ccd(os.path.join(self.root, "game"), self.tracks)
        t = self.Tools(self.backend, self.Roots([src]), tick_s=0.05)        # the .ccd only, not its .img
        with self.assertRaises(ToolError) as cm:
            t.sd_send_image(src, slot=7)
        self.assertEqual(cm.exception.code, "outside_roots")
        self.assertFalse(self.dc.exists("/07"))
        with open(os.path.join(self.root, "x.bin"), "wb") as f:
            f.write(b"x")
        with self.assertRaises(ToolError) as cm:
            self.t.sd_send_image(os.path.join(self.root, "x.bin"), slot=7)
        self.assertEqual(cm.exception.code, "bad_param")


if __name__ == "__main__":
    unittest.main()
