"""Tests for fwimage.py.   python -m unittest discover -s tools/fwimage -v

Real-ELF tests run when these point at ELFs built with the commands in
CLAUDE.md (each build overwrites the previous one, so copy them aside):

    FWIMAGE_ELF_4E=...  cargo build --release
    FWIMAGE_ELF_2E=...  DEFMT_LOG=off cargo build --release --features sam3u2e
"""

import contextlib
import io
import os
import struct
import sys
import tempfile
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import fwimage as F  # noqa: E402


def vector_lines(name):
    with open(os.path.join(HERE, "vectors", name), encoding="utf-8") as f:
        return [l.split() for l in f if l.strip() and not l.startswith("#")]


def make_elf(segments, sections=()):
    """Minimal ELF32-LE/ARM with one PT_LOAD per (paddr, bytes), and optional
    section headers: `sections` is [(name, addr, size)], each lying inside one
    of the segments (the section's file bytes are the segment's)."""
    n = len(segments)
    phoff = 52
    data_off = phoff + 32 * n
    ph = b""
    body = b""
    seg_off = []
    for paddr, data in segments:
        seg_off.append(data_off + len(body))
        ph += struct.pack("<8I", F.PT_LOAD, data_off + len(body), paddr, paddr, len(data), len(data), 5, 4)
        body += data
    shoff = shnum = shstrndx = 0
    tail = b""
    if sections:
        names = b"\0"
        shdrs = [bytes(40)]
        for name, addr, size in sections:
            off = next(so + (addr - pa) for (pa, d), so in zip(segments, seg_off) if pa <= addr < pa + len(d))
            shdrs.append(struct.pack("<10I", len(names), 1, 2, addr, off, size, 0, 0, 4, 0))
            names += name.encode() + b"\0"
        names += b".shstrtab\0"
        str_off = data_off + len(body)
        shdrs.append(struct.pack("<10I", len(names) - 10, 3, 0, 0, str_off, len(names), 0, 0, 1, 0))
        tail = names
        shoff = str_off + len(names)
        shnum = len(shdrs)
        shstrndx = shnum - 1
        tail += b"".join(shdrs)
    ehdr = b"\x7fELF" + bytes([1, 1, 1, 0]) + bytes(8)
    ehdr += struct.pack("<HHIIIIIHHHHHH", 2, F.EM_ARM, 1, 0, phoff, shoff, 0x05000000, 52, 32, n, 40, shnum, shstrndx)
    return ehdr + ph + body + tail


def vtable(sp=0x20004000, reset=0x80101, nmi=0x80103, hf=0x80105):
    return struct.pack("<4I", sp, reset, nmi, hf)


class SharedVectors(unittest.TestCase):
    def test_crc32(self):
        rows = vector_lines("crc32.txt")
        self.assertGreaterEqual(len(rows), 4)
        for data, want in rows:
            d = b"" if data == "-" else bytes.fromhex(data)
            self.assertEqual(F.crc32(d), int(want, 16), data)
        # the one everybody knows
        self.assertEqual(F.crc32(b"123456789"), 0xCBF43926)

    def test_vtable(self):
        rows = vector_lines("vtable.txt")
        self.assertGreaterEqual(len(rows), 10)
        for part, dest, ln, sp, rs, nmi, hf, want in rows:
            w = [int(x, 16) for x in (sp, rs, nmi, hf)]
            try:
                F.check_vectors(w, int(dest, 16), int(ln, 16), part)
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (part, dest, ln, sp, rs, nmi, hf))

    def test_header(self):
        rows = vector_lines("header.txt")
        self.assertGreaterEqual(len(rows), 10)
        for part, hexs, want in rows:
            blk = bytes.fromhex(hexs)
            try:
                F.check_header(F.parse_header(blk, (2,)), part)
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (part, hexs))

    def test_header3(self):
        rows = vector_lines("header3.txt")
        self.assertGreaterEqual(len(rows), 20)
        for part, hexs, want in rows:
            blk = bytes.fromhex(hexs)
            try:
                F.check_header(F.parse_header(blk, (3,)), part)
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (part, hexs))

    def test_descriptor(self):
        rows = vector_lines("desc.txt")
        self.assertGreaterEqual(len(rows), 10)
        for desc, n, want in rows:
            try:
                F.check_descriptor(bytes.fromhex(desc), int(n, 16))
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (desc, n))

    def test_trailer(self):
        rows = vector_lines("trailer.txt")
        self.assertGreaterEqual(len(rows), 8)
        for data, want in rows:
            try:
                F.check_trailer(b"" if data == "-" else bytes.fromhex(data))
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, data)

    def test_report(self):
        rows = vector_lines("report.txt")
        self.assertGreaterEqual(len(rows), 20)
        for r in rows:
            if r[0] == "E":
                b, rq, w, l, sl, u, k = (x == "1" for x in r[1:8])
                word = int(r[9], 16)
                self.assertEqual(F.pack_report(b, rq, w, l, sl, u, int(r[8]), lock_unknown=k), word, r)
                self.assertEqual(F.parse_report(word), (b, rq, w, l, sl, u, k, int(r[8])), r)
            elif r[0] == "R":
                self.assertEqual(F.parse_report(int(r[1], 16)),
                                 tuple([x == "1" for x in r[2:9]] + [int(r[9])]), r)
            else:
                self.assertEqual(r[0], "N")
                self.assertIsNone(F.parse_report(int(r[1], 16)), r)

    def test_info(self):
        rows = vector_lines("info.txt")
        self.assertGreaterEqual(len(rows), 10)
        for r in rows:
            got = F.parse_info(bytes.fromhex(r[1]))
            if r[0] == "I":
                gen, flags, lay, ver, crc = (int(x, 16) for x in r[2:7])
                self.assertEqual(got, F.Info(gen, flags, lay, ver, crc), r)
            else:
                self.assertEqual(r[0], "N")
                self.assertIsNone(got, r)

    def test_ax(self):
        rows = vector_lines("ax.txt")
        self.assertGreaterEqual(len(rows), 20)
        for blk, tail, want in rows:
            try:
                F.check_ax(bytes.fromhex(blk), int(tail, 16))
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (blk, tail))

    def test_image3(self):
        rows = vector_lines("image3.txt")
        self.assertGreaterEqual(len(rows), 10)
        for part, hexs, want in rows:
            try:
                F.validate_file(list(F.iter_images(bytes.fromhex(hexs), (3,))), part)
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (part, hexs[:80]))


class Images(unittest.TestCase):
    def code(self, n=0x2000, **kw):
        body = bytearray(vtable(**kw).ljust(n, b"\xa5"))
        return bytes(body)

    def test_header_roundtrip(self):
        h = F.Header(F.KIND_CODE, 0x281A0761, 0x80000, 0x20000, 0xDEADBEEF, 42)
        blk = h.pack()
        self.assertEqual(len(blk), 512)
        self.assertEqual(blk[:4], b"OGFW")
        self.assertEqual(F.parse_header(blk), h)
        self.assertEqual(blk[36:], bytes(512 - 36))

    def test_make_image_pads_and_crcs(self):
        img = F.make_image(F.KIND_CODE, "2e", F.PLANE0_BASE, self.code(0x2001))
        self.assertEqual(img.header.length, 0x2200)
        self.assertEqual(img.payload[0x2001:], b"\xff" * 0x1FF)
        self.assertEqual(img.header.payload_crc, zlib.crc32(img.payload))
        self.assertEqual(img.header.target_cidr, 0x281A0761)

    def test_file_roundtrip_and_tamper(self):
        a = F.make_image(F.KIND_CODE, "4e", F.PLANE0_BASE, self.code())
        b = F.make_image(F.KIND_BITSTREAM, "4e", F.PLANE1_BASE, b"\x01\x02\x03" * 700)
        data = a.pack() + b.pack()
        got = list(F.iter_images(data))
        self.assertEqual(got, [a, b])
        F.validate_file(got, "4e")
        bad = bytearray(data)
        bad[512 + 100] ^= 1  # payload
        with self.assertRaises(F.FwImageError) as cm:
            list(F.iter_images(bytes(bad)))
        self.assertEqual(cm.exception.kind, "CrcMismatch")
        bad = bytearray(data)
        bad[9] ^= 1  # header
        with self.assertRaises(F.FwImageError) as cm:
            list(F.iter_images(bytes(bad)))
        self.assertEqual(cm.exception.kind, "BadHeader")
        with self.assertRaises(F.FwImageError):
            list(F.iter_images(data[:-512]))  # truncated payload
        with self.assertRaises(F.FwImageError):
            list(F.iter_images(b""))

    def test_wrong_part_refused(self):
        a = F.make_image(F.KIND_CODE, "4e", F.PLANE0_BASE, self.code())
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_image(a, "2e")
        self.assertEqual(cm.exception.kind, "BadTarget")

    def test_bad_vectors_refused(self):
        a = F.make_image(F.KIND_CODE, "2e", F.PLANE0_BASE, self.code(sp=0x20008000))
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_image(a, "2e")
        self.assertEqual(cm.exception.kind, "BadVector")

    def test_duplicate_kind_refused(self):
        a = F.make_image(F.KIND_CODE, "2e", F.PLANE0_BASE, self.code())
        with self.assertRaises(F.FwImageError):
            F.validate_file([a, a], "2e")


class FromElf(unittest.TestCase):
    def test_two_planes(self):
        code = vtable() + b"\x11" * 0x300
        elf = make_elf([
            (0x20000000, b"\xee" * 64),  # RAM load (not part of the image)
            (0x80000, code),
            (0x80000 + 0x400, b"\x22" * 100),  # gap before it must be 0xFF
            (0x100000, b"\x33" * 1000),
        ])
        imgs = F.images_from_elf(elf, "4e", 9)
        self.assertEqual([i.header.kind for i in imgs], [F.KIND_CODE, F.KIND_BITSTREAM])
        c = imgs[0].payload
        self.assertEqual(len(c), 0x600)  # 0x464 rounded up to 512
        self.assertEqual(c[:len(code)], code)
        self.assertEqual(c[len(code):0x400], b"\xff" * (0x400 - len(code)))
        self.assertEqual(c[0x400:0x464], b"\x22" * 100)
        self.assertEqual(imgs[1].header.dest, F.PLANE1_BASE)
        self.assertEqual(imgs[1].payload[:1000], b"\x33" * 1000)
        self.assertEqual(imgs[0].header.image_version, 9)

    def test_2e_rejects_plane1(self):
        elf = make_elf([(0x80000, vtable()), (0x100000, b"x" * 8)])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "2e")
        self.assertEqual(cm.exception.kind, "BadDest")

    def test_4e_elf_with_2e_sp_is_fine_but_2e_with_4e_sp_is_not(self):
        # the updater's rule (and so `images_from_elf`): a 2E stack pointer is
        # inside a 4E's SRAM0. `build` is stricter, see BuildForTheRightPart.
        F.images_from_elf(make_elf([(0x80000, vtable(sp=0x20004000))]), "4e")
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(make_elf([(0x80000, vtable(sp=0x20008000))]), "2e")
        self.assertEqual(cm.exception.kind, "BadVector")

    def test_not_an_elf(self):
        for junk in (b"", b"MZ" + bytes(100), b"\x7fELF\x02\x01\x01" + bytes(100)):
            with self.assertRaises(F.FwImageError):
                F.elf_load_segments(junk)

    def test_overlap_and_straddle(self):
        with self.assertRaises(F.FwImageError):
            F.images_from_elf(make_elf([(0x80000, vtable() + bytes(64)), (0x80010, b"z" * 8)]), "2e")
        with self.assertRaises(F.FwImageError):
            F.images_from_elf(make_elf([(0x80000 + 0x1FF00, vtable() + bytes(0x200))]), "2e")

    def test_cli(self):
        with tempfile.TemporaryDirectory() as d:
            elf = os.path.join(d, "x.elf")
            out = os.path.join(d, "x.ogfw")
            with open(elf, "wb") as f:
                f.write(make_elf([(0x80000, vtable() + bytes(0x300))]))
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                self.assertEqual(F.main(["build", "--elf", elf, "--target", "2e", "-o", out]), 0)
                self.assertEqual(F.main(["inspect", out]), 0)
                self.assertEqual(F.main(["inspect", out, "--target", "2e"]), 0)
            self.assertIn("OK for SAM3U2E", buf.getvalue())
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(F.main(["inspect", out, "--target", "4e"]), 1)  # BadTarget


class BuildForTheRightPart(unittest.TestCase):
    """R89 B1: `build --target 4e` used to take a SAM3U2E ELF (its SP is valid
    on a 4E, and the missing plane 1 was only a warning). Written to a
    format-2 4E board that leaves the FPGA without a bitstream."""

    SP = {"2e": 0x20004000, "4e": 0x20008000}

    def elf_2e(self, base=0x80000):
        return make_elf([(base, vtable(self.SP["2e"], base + 0x101, base + 0x103, base + 0x105) + bytes(0x300))])

    def elf_4e(self, base=0x80000, bits=True):
        segs = [(base, vtable(self.SP["4e"], base + 0x101, base + 0x103, base + 0x105) + bytes(0x300))]
        if bits:
            segs.append((0x100000, b"\x33" * 900))
        return make_elf(segs)

    def kind(self, elf, target, **kw):
        try:
            F.check_built_for(F.images_from_elf(elf, target), target, **kw)
            return "OK"
        except F.FwImageError as e:
            return e.kind

    def test_a_2e_elf_is_refused_for_4e(self):
        # both reasons apply; the stack pointer is reported first
        self.assertEqual(self.kind(self.elf_2e(), "4e"), "BadTarget")
        # each override alone is not enough for a real 2E build
        self.assertEqual(self.kind(self.elf_2e(), "4e", any_sp=True), "NoBitstream")
        self.assertEqual(self.kind(self.elf_2e(), "4e", code_only=True), "BadTarget")
        # only both, said explicitly, get it through
        self.assertEqual(self.kind(self.elf_2e(), "4e", any_sp=True, code_only=True), "OK")

    def test_the_right_part_passes(self):
        self.assertEqual(self.kind(self.elf_2e(), "2e"), "OK")
        self.assertEqual(self.kind(self.elf_4e(), "4e"), "OK")

    def test_4e_without_plane1_needs_code_only(self):
        self.assertEqual(self.kind(self.elf_4e(bits=False), "4e"), "NoBitstream")
        self.assertEqual(self.kind(self.elf_4e(bits=False), "4e", code_only=True), "OK")
        # a 2E never has plane 1: nothing to ask for
        self.assertEqual(self.kind(self.elf_2e(), "2e", code_only=False), "OK")

    def test_sp_must_be_the_end_of_sram0(self):
        # a 4E ELF whose SP is valid but not the end (e.g. the 2E's end + something)
        for sp in (0x20004000, 0x20007FFC, 0x20000004, 0x20006000):
            elf = make_elf([(0x80000, vtable(sp) + bytes(0x300)), (0x100000, b"\x33" * 900)])
            self.assertEqual(self.kind(elf, "4e"), "BadTarget", hex(sp))
            self.assertEqual(self.kind(elf, "4e", any_sp=True), "OK", hex(sp))
        for sp in (0x20003FFC, 0x20002000):
            elf = make_elf([(0x80000, vtable(sp) + bytes(0x300))])
            self.assertEqual(self.kind(elf, "2e"), "BadTarget", hex(sp))
            self.assertEqual(self.kind(elf, "2e", any_sp=True), "OK", hex(sp))
        # the message names the part the ELF looks like
        with self.assertRaises(F.FwImageError) as cm:
            F.check_built_for(F.images_from_elf(self.elf_2e(), "4e"), "4e")
        self.assertIn("SAM3U2E", str(cm.exception))
        self.assertIn("0x20008000", str(cm.exception))

    def test_format3_too(self):
        app2 = make_elf([(AB, app_blob(0x800, sp=self.SP["2e"]))])
        app4 = make_elf([(AB, app_blob(0x800, sp=self.SP["4e"])), (0x100000, b"\x33" * 700)])
        app4_code = make_elf([(AB, app_blob(0x800, sp=self.SP["4e"]))])
        for elf, target, kw, want in (
            (app2, "2e", {}, "OK"),
            (app4, "4e", {}, "OK"),
            (app2, "4e", {}, "BadTarget"),
            (app4_code, "4e", {}, "NoBitstream"),
            (app4_code, "4e", {"code_only": True}, "OK"),
        ):
            try:
                F.check_built_for(F.images_from_elf(elf, target, fmt=3), target, **kw)
                got = "OK"
            except F.FwImageError as e:
                got = e.kind
            self.assertEqual(got, want, (target, kw))

    def test_cli(self):
        with tempfile.TemporaryDirectory() as d:
            e2, e4, e4c = (os.path.join(d, n) for n in ("2e.elf", "4e.elf", "4e_code.elf"))
            out = os.path.join(d, "x.ogfw")
            for path, elf in ((e2, self.elf_2e()), (e4, self.elf_4e()), (e4c, self.elf_4e(bits=False))):
                with open(path, "wb") as f:
                    f.write(elf)

            def run(*argv):
                err = io.StringIO()
                with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                    rc = F.main(["build", "-o", out, *argv])
                return rc, err.getvalue()

            # the finding: a 2E ELF built as a 4E image
            rc, err = run("--elf", e2, "--target", "4e")
            self.assertEqual(rc, 1)
            self.assertIn("BadTarget", err)
            self.assertFalse(os.path.exists(out), "a refused build must not leave a file")
            rc, err = run("--elf", e2, "--target", "4e", "--any-sp")
            self.assertEqual(rc, 1)
            self.assertIn("NoBitstream", err)
            self.assertFalse(os.path.exists(out))
            # the right ones
            self.assertEqual(run("--elf", e2, "--target", "2e")[0], 0)
            self.assertEqual(run("--elf", e4, "--target", "4e")[0], 0)
            rc, err = run("--elf", e4c, "--target", "4e")
            self.assertEqual(rc, 1)
            self.assertIn("NoBitstream", err)
            rc, err = run("--elf", e4c, "--target", "4e", "--code-only")
            self.assertEqual(rc, 0)
            self.assertIn("code image only", err)
            # and the other way round is refused as before (BadVector, by the updater's own rule)
            rc, err = run("--elf", e4, "--target", "2e")
            self.assertEqual(rc, 1)


AB = F.APP_BASE


def app_blob(size, sp=0x20004000, base=AB, desc=True):
    """An app as linked: vectors, an unsealed NGAP descriptor at +0x100."""
    b = bytearray(b"\xa5" * size)
    b[:16] = struct.pack("<4I", sp, base + 0x101, base + 0x103, base + 0x105)
    if desc:
        b[0x100:0x120] = F.pack_descriptor(0)
    return bytes(b)


class Format3(unittest.TestCase):
    def test_build_seals_and_roundtrips(self):
        elf = make_elf([(AB, app_blob(0x1234)), (0x100000, b"\x33" * 700)])
        imgs = F.images_from_elf(elf, "4e", 5, fmt=3)
        code, bits = imgs
        self.assertEqual((code.header.format, code.header.layout, code.header.dest), (3, 0x2000, AB))
        self.assertEqual(code.header.length, 0x1400)  # 0x1234 + 4 rounded up to 512
        self.assertEqual(code.payload[0x1234:0x13FC], b"\xff" * (0x13FC - 0x1234))
        d = struct.unpack_from("<8I", code.payload, 0x100)
        self.assertEqual(d[0], 0x5041474E)  # "NGAP" read as a little-endian word
        self.assertEqual(d[2], 0x1400)
        self.assertEqual(d[7], F.crc32(code.payload[0x100:0x11C]))
        self.assertEqual(struct.unpack_from("<I", code.payload, 0x13FC)[0], F.crc32(code.payload[:0x13FC]))
        self.assertEqual(bits.header.format, 3)
        self.assertEqual(bits.header.length, 1024)
        data = b"".join(i.pack() for i in imgs)
        again = list(F.iter_images(data, (3,)))
        self.assertEqual(again, imgs)
        F.validate_file(again, "4e")
        with self.assertRaises(F.FwImageError) as cm:  # a format-2 reader refuses it
            list(F.iter_images(data, (2,)))
        self.assertEqual(cm.exception.kind, "BadHeader")

    def test_default_is_format_2(self):
        elf = make_elf([(0x80000, vtable() + bytes(0x300))])
        self.assertEqual(F.images_from_elf(elf, "2e")[0].header.format, 2)

    def test_old_link_address_refused(self):
        elf = make_elf([(0x80000, app_blob(0x400, base=0x80000))])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "2e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadDest")
        self.assertIn("APP_BASE", str(cm.exception))
        # content straddling the boundary is refused too
        elf = make_elf([(AB - 0x100, app_blob(0x800))])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "2e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadDest")

    def test_missing_descriptor_refused(self):
        elf = make_elf([(AB, app_blob(0x400, desc=False))])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "2e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadDescriptor")

    def test_length_limit(self):
        top = 0x20000 - 0x2000
        F.images_from_elf(make_elf([(AB, app_blob(top - 4))]), "2e", fmt=3)  # fills the area exactly
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(make_elf([(AB, app_blob(top - 3))]), "2e", fmt=3)  # trailer no longer fits
        self.assertEqual(cm.exception.kind, "BadLength")
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(make_elf([(AB, app_blob(top + 0x200))]), "2e", fmt=3)  # runs past the flash
        self.assertEqual(cm.exception.kind, "BadElf")

    def test_tampering_is_caught(self):
        img = F.images_from_elf(make_elf([(AB, app_blob(0x800))]), "2e", fmt=3)[0]
        for off, kind in ((0x300, "BadTrailer"), (0x11C, "BadDescriptor"), (0x108, "BadDescriptor")):
            p = bytearray(img.payload)
            p[off] ^= 1
            bad = F.Image(F.Header(0, img.header.target_cidr, AB, len(p), F.crc32(bytes(p)), 0, 3, 0x2000), bytes(p))
            with self.assertRaises(F.FwImageError) as cm:
                F.validate_image(bad, "2e")
            self.assertEqual(cm.exception.kind, kind, hex(off))

    def test_mixed_formats_refused(self):
        a = F.make_image(F.KIND_CODE, "4e", AB, app_blob(0x400), fmt=3)
        b = F.make_image(F.KIND_BITSTREAM, "4e", F.PLANE1_BASE, b"x" * 512, fmt=2)
        with self.assertRaises(F.FwImageError):
            F.validate_file([a, b], "4e")

    def test_header_roundtrip_and_layout_under_crc(self):
        h = F.Header(F.KIND_CODE, 0x281A0761, AB, 0x400, 0xDEADBEEF, 42, 3, 0x2000)
        blk = h.pack()
        self.assertEqual(struct.unpack_from("<2I", blk, 32), (F.header_crc3(blk[:32], 0x2000), 0x2000))
        self.assertEqual(F.parse_header(blk), h)
        self.assertEqual(blk[40:], bytes(512 - 40))
        bad = bytearray(blk)
        bad[36] ^= 1
        with self.assertRaises(F.FwImageError):
            F.parse_header(bytes(bad))

    # --- seal -------------------------------------------------------------

    def sealable_elf(self, n=0x800):
        app = bytearray(app_blob(n))
        app[n - 4:] = bytes(4)
        return make_elf([(AB, bytes(app)), (0x20000000, b"\xee" * 16)],
                        [(".app_desc", AB + 0x100, 32), (".image_crc", AB + n - 4, 4)])

    def test_seal(self):
        elf = self.sealable_elf()
        self.assertEqual(set(F.elf_sections(elf)), {".app_desc", ".image_crc", ".shstrtab"})
        sealed = F.seal_elf(elf)
        self.assertEqual(len(sealed), len(elf))
        # only the descriptor length/CRC and the trailer changed
        diff = [i for i in range(len(elf)) if elf[i] != sealed[i]]
        self.assertTrue(all(0 <= i - F.elf_sections(elf)[".app_desc"][1] < 32 or
                            0 <= i - F.elf_sections(elf)[".image_crc"][1] < 4 for i in diff))
        # the sealed ELF builds an image whose own checks pass, and that
        # image's payload equals what the ELF holds
        img = F.images_from_elf(sealed, "2e", fmt=3)[0]
        self.assertEqual(img.header.length, 0x800)
        F.validate_image(img, "2e")
        segs = F.elf_load_segments(sealed)
        self.assertEqual(img.payload, [d for a, d in segs if a == AB][0])
        # idempotent
        self.assertEqual(F.seal_elf(sealed), sealed)
        # and `build` of the unsealed ELF gives the same payload as the sealed one
        self.assertEqual(F.images_from_elf(elf, "2e", fmt=3)[0].payload, img.payload)

    def test_seal_refuses(self):
        for elf in (
            make_elf([(AB, app_blob(0x800))]),  # no sections
            make_elf([(AB, app_blob(0x800))], [(".app_desc", AB + 0x100, 32)]),  # no .image_crc
            make_elf([(AB, app_blob(0x800))], [(".app_desc", AB + 0x100, 32), (".image_crc", AB + 0x7FC, 3)]),
            make_elf([(AB, app_blob(0x800))], [(".app_desc", AB + 0x104, 32), (".image_crc", AB + 0x7FC, 4)]),
            make_elf([(AB, app_blob(0x7F0))], [(".app_desc", AB + 0x100, 32), (".image_crc", AB + 0x7EC, 4)]),  # 0x7F0 long
            make_elf([(AB, app_blob(0x800, desc=False))], [(".app_desc", AB + 0x100, 32), (".image_crc", AB + 0x7FC, 4)]),
        ):
            with self.assertRaises(F.FwImageError):
                F.seal_elf(elf)

    def test_cli_format3_and_seal(self):
        with tempfile.TemporaryDirectory() as d:
            elf = os.path.join(d, "x.elf")
            sealed = os.path.join(d, "s.elf")
            out = os.path.join(d, "x.ogfw")
            old = os.path.join(d, "old.elf")
            with open(elf, "wb") as f:
                f.write(self.sealable_elf())
            with open(old, "wb") as f:
                f.write(make_elf([(0x80000, vtable() + bytes(0x300))]))
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                self.assertEqual(F.main(["seal", elf, "-o", sealed]), 0)
                self.assertEqual(F.main(["build", "--elf", sealed, "--target", "2e", "--format", "3", "-o", out]), 0)
                self.assertEqual(F.main(["inspect", out]), 0)
            self.assertIn("fmt=3 layout=0x2000", buf.getvalue())
            self.assertIn("descriptor and trailer", buf.getvalue())
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(F.main(["build", "--elf", old, "--target", "2e", "--format", "3", "-o", out]), 1)
                self.assertEqual(F.main(["seal", old, "-o", sealed]), 1)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(F.main(["build", "--elf", old, "--target", "2e", "-o", out]), 0)  # default: format 2
                self.assertEqual(F.main(["inspect", out]), 0)


class Contract(unittest.TestCase):
    """GPBR1 report, resident info block, NGAX, V3 bitstream stamp, seal-resident."""

    def test_constants_are_the_documented_ones(self):
        self.assertEqual(F.GPBR_RECOVER_MAGIC, struct.unpack("<I", b"NGRC")[0])
        self.assertEqual(F.INFO_OFFSET + F.RESIDENT_BASE, 0x00081FF0)
        self.assertEqual(struct.unpack("<I", F.INFO_MAGIC)[0], 0x5352474E)
        self.assertEqual(F.AX_OFFSET, 0x120)
        self.assertEqual(F.pack_report(), 0x4EB10000)
        # the resident's "in progress" word in GPBR0, the LOCK_UNKNOWN flag, result 10
        self.assertEqual(F.GPBR_RECOVER_BUSY, 0xBCADB8B1)
        self.assertEqual(F.GPBR_RECOVER_BUSY ^ F.GPBR_RECOVER_MAGIC, 0xFFFFFFFF)
        self.assertIsNone(F.parse_report(F.GPBR_RECOVER_BUSY))
        self.assertEqual(F.REPORT_LOCK_UNKNOWN, 0x4000)
        self.assertEqual(F.RESULT_INTERRUPTED, 10)
        self.assertEqual(F.pack_report(request=True, locked=True, result=F.RESULT_INTERRUPTED), 0x4EB10A0A)
        # unknown wins over locked, both ways
        self.assertEqual(F.pack_report(locked=True, lock_unknown=True), 0x4EB14000)
        self.assertEqual(F.parse_report(0x4EB14800)[3], False)
        self.assertEqual(F.parse_report(0x4EB14800)[6], True)

    def test_info_and_ax_roundtrip(self):
        b = F.pack_info(1, 0x1E, 0x2000, 0x010203, 0xDEADBEEF)
        self.assertEqual(len(b), 16)
        self.assertEqual(F.parse_info(b), F.Info(1, 0x1E, 0x20, 0x010203, 0xDEADBEEF))
        self.assertEqual(F.parse_info(b).layout, 0x2000)
        ax = F.pack_ax(1, 0xCAFE1234, 0)
        self.assertEqual(len(ax), 32)
        self.assertEqual(F.parse_ax(ax), (32, 1, 0xCAFE1234, 0))

    # --- V3 ----------------------------------------------------------------

    def app_with_ax(self, n=0x800, stamp=0):
        app = bytearray(app_blob(n))
        app[F.AX_OFFSET:F.AX_OFFSET + 32] = F.pack_ax(1, stamp, 0)
        app[n - 4:] = bytes(4)
        return bytes(app)

    def v3_elf(self, bs_len=1024, with_ax=True, stamp=0, n=0x800):
        app = self.app_with_ax(n, stamp) if with_ax else bytes(app_blob(n)[:n - 4]) + bytes(4)
        bits = bytes(range(251)) * 8
        bits = (bits + b"\x77" * bs_len)[:bs_len - 4] + bytes(4)
        secs = [(".app_desc", AB + 0x100, 32), (".image_crc", AB + n - 4, 4),
                (".bs_crc", 0x100000 + bs_len - 4, 4)]
        if with_ax:
            secs.append((".app_ax", AB + F.AX_OFFSET, 32))
        return make_elf([(AB, app), (0x100000, bits)], secs), bits

    def test_build_stamps_both_images(self):
        elf, bits = self.v3_elf()
        code, bs = F.images_from_elf(elf, "4e", fmt=3)
        stamp = F.crc32(bits[:-4])
        self.assertEqual(bs.payload[:-4], bits[:-4])
        self.assertEqual(struct.unpack_from("<I", bs.payload, len(bs.payload) - 4)[0], stamp)
        self.assertEqual(F.parse_ax(code.payload[0x120:0x140])[2], stamp)
        # the app's trailer covers the stamp
        F.validate_file([code, bs], "4e")
        F.check_trailer(code.payload)
        data = b"".join(i.pack() for i in (code, bs))
        F.validate_file(list(F.iter_images(data, (3,))), "4e")

    def test_stamp_pair_is_checked(self):
        elf, bits = self.v3_elf()
        code, bs = F.images_from_elf(elf, "4e", fmt=3)
        # a different bitstream (self-consistent) with the old code: the combination is refused
        other = bytes(bits[:-4]).replace(b"\x77", b"\x78") + bytes(4)
        other = other[:-4] + struct.pack("<I", F.crc32(other[:-4]))
        self.assertNotEqual(other, bs.payload)
        bad = F.make_image(F.KIND_BITSTREAM, "4e", F.PLANE1_BASE, other, 0, F.FORMAT_3)
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_file([code, bad], "4e")
        self.assertEqual(cm.exception.kind, "StampMismatch")
        # a damaged bitstream image (its trailer is not its CRC)
        dam = bytearray(bs.payload)
        dam[10] ^= 1
        dmg = F.make_image(F.KIND_BITSTREAM, "4e", F.PLANE1_BASE, bytes(dam), 0, F.FORMAT_3)
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_file([code, dmg], "4e")
        self.assertEqual(cm.exception.kind, "BadTrailer")
        # code alone is fine: the board's own bitstream is checked at boot
        F.validate_file([code], "4e")

    def test_stamp_needs_ax_and_a_4e(self):
        elf, _ = self.v3_elf(with_ax=False)
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "4e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadAx")
        elf, _ = self.v3_elf(stamp=0x1234)  # the ELF already holds a different stamp
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "4e", fmt=3)
        self.assertEqual(cm.exception.kind, "StampMismatch")
        # a code image with a stamp on a part without plane 1
        code = F.make_image(F.KIND_CODE, "2e", AB, self.app_with_ax(0x800, 0x1234), 0, F.FORMAT_3)
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_file([code], "2e")
        self.assertEqual(cm.exception.kind, "BadAx")

    def test_bs_crc_must_end_the_plane1_image(self):
        app = self.app_with_ax()
        base = [(".app_desc", AB + 0x100, 32), (".image_crc", AB + 0x7FC, 4)]
        # the section is not at the end of the plane-1 content
        elf = make_elf([(AB, app), (0x100000, bytes(2048))], base + [(".bs_crc", 0x100000 + 1020, 4)])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "4e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadElf")
        # it is, but the image is not a multiple of 512
        elf = make_elf([(AB, app), (0x100000, bytes(1000))], base + [(".bs_crc", 0x100000 + 996, 4)])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(elf, "4e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadLength")

    def test_seal_stamps_the_elf_and_is_idempotent(self):
        elf, bits = self.v3_elf()
        sealed = F.seal_elf(elf)
        self.assertEqual(F.seal_elf(sealed), sealed)
        secs = F.elf_sections(sealed)
        stamp = F.crc32(bits[:-4])
        off = secs[".bs_crc"][1]
        self.assertEqual(struct.unpack_from("<I", sealed, off)[0], stamp)
        aoff = secs[".app_ax"][1]
        self.assertEqual(F.parse_ax(sealed[aoff:aoff + 32])[2], stamp)
        # sealed and unsealed ELFs build the same file
        a = [i.pack() for i in F.images_from_elf(elf, "4e", fmt=3)]
        b = [i.pack() for i in F.images_from_elf(sealed, "4e", fmt=3)]
        self.assertEqual(a, b)
        # only the intended bytes changed
        diff = [i for i in range(len(elf)) if elf[i] != sealed[i]]
        ok = [(secs[n][1], secs[n][1] + secs[n][2]) for n in (".app_desc", ".image_crc", ".bs_crc", ".app_ax")]
        self.assertTrue(all(any(lo <= i < hi for lo, hi in ok) for i in diff))

    def test_inspect_prints_ax_and_checks(self):
        elf, _ = self.v3_elf()
        with tempfile.TemporaryDirectory() as d:
            e, o = os.path.join(d, "x.elf"), os.path.join(d, "x.ogfw")
            with open(e, "wb") as f:
                f.write(elf)
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                # the synthetic app has the 2E's stack pointer: say so (`build` checks, R89 B1)
                self.assertEqual(
                    F.main(["build", "--elf", e, "--target", "4e", "--format", "3", "--any-sp", "-o", o]), 0)
                self.assertEqual(F.main(["inspect", o]), 0)
            self.assertIn("NGAX: len=32 min_gen=1 bs_stamp=0x", buf.getvalue())

    # --- the resident ------------------------------------------------------

    def resident_elf(self, flags=F.INFO_F_SELF_LOCK | F.INFO_F_BUTTON, gen=1, layout=0x2000, size=0x1800,
                     sp=0x20004000, base=0x80000):
        b = bytearray(b"\xa5" * size)
        b[:16] = struct.pack("<4I", sp, base + 0x41, base + 0x43, base + 0x45)
        info = F.pack_info(gen, flags, layout, 0x000102, 0)
        return make_elf([(0x80000, bytes(b)), (0x80000 + 0x1FF0, info)])

    def test_seal_resident(self):
        region = F.seal_resident(self.resident_elf())
        self.assertEqual(len(region), 8192)
        self.assertEqual(region[0x1800:0x1FF0], b"\xff" * (0x1FF0 - 0x1800))
        F.check_region(region)
        self.assertEqual(struct.unpack_from("<I", region, 8188)[0], F.crc32(region[:8188]))
        info = F.inspect_resident(region)
        self.assertEqual((info.gen, info.version), (1, 0x102))
        self.assertEqual(info.crc, F.crc32(region[:8188]))
        # twice gives the same bytes; the application's trailer rule accepts it
        self.assertEqual(F.seal_resident(self.resident_elf()), region)
        F.check_trailer(region)

    def test_seal_resident_refusals(self):
        for elf, kind in (
            (self.resident_elf(gen=0), "BadResident"),
            (self.resident_elf(gen=2), "BadResident"),
            (self.resident_elf(layout=0x4000), "BadResident"),
            (self.resident_elf(sp=0x20008000), "BadVector"),  # 4E SP does not fit a 2E
            (make_elf([(0x80000, struct.pack("<4I", 0x20004000, 0x80081, 0x80083, 0x80085) + bytes(100))]), "BadResident"),
            (make_elf([(0x80000, bytes(16)), (0x82000, bytes(16))]), "BadDest"),  # runs into the app
            (make_elf([(0x80000, bytes(16)), (0x100000, bytes(16))]), "BadDest"),  # plane 1
        ):
            with self.assertRaises(F.FwImageError, msg=kind) as cm:
                F.seal_resident(elf)
            self.assertEqual(cm.exception.kind, kind)
        # an oversized resident
        big = bytearray(b"\xa5" * 0x2100)
        big[:16] = struct.pack("<4I", 0x20004000, 0x81, 0x83, 0x85)
        with self.assertRaises(F.FwImageError):
            F.seal_resident(make_elf([(0x80000, bytes(big))]))

    def test_distribution_refuses_a_dev_build(self):
        dev = self.resident_elf(flags=F.INFO_F_DEV | F.INFO_F_BUTTON)
        F.seal_resident(dev)  # fine for development
        for elf in (dev, self.resident_elf(flags=F.INFO_F_BUTTON),
                    self.resident_elf(flags=F.INFO_F_SELF_LOCK | F.INFO_F_WDT_MR)):
            with self.assertRaises(F.FwImageError) as cm:
                F.seal_resident(elf, distribution=True)
            self.assertEqual(cm.exception.kind, "BadResident")
        F.seal_resident(self.resident_elf(), distribution=True)

    def test_inspect_reads_a_resident_binary(self):
        region = F.seal_resident(self.resident_elf())
        with tempfile.TemporaryDirectory() as d:
            elf, out = os.path.join(d, "r.elf"), os.path.join(d, "r.bin")
            with open(elf, "wb") as f:
                f.write(self.resident_elf())
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                self.assertEqual(F.main(["seal-resident", elf, "-o", out, "--distribution"]), 0)
                self.assertEqual(F.main(["inspect", out]), 0)
            with open(out, "rb") as f:
                self.assertEqual(f.read(), region)
            self.assertIn("resident: gen=1", buf.getvalue())
            bad = bytearray(region)
            bad[100] ^= 1
            with open(out, "wb") as f:
                f.write(bad)
            with contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(F.main(["inspect", out]), 1)


class Layout16k(unittest.TestCase):
    """GDEMU 6.0 (`--layout 16k`, LOG R211): resident 0x80000..0x84000, app
    0x84000..0x9FE00 (0x9FE00 spare, 0x9FF00 the b4 record page). The same
    constants as mcu/bootcore with `layout-16k` (tests/layout16k.rs)."""

    B = 0x84000

    def setUp(self):
        F.set_layout("16k")

    def tearDown(self):
        F.set_layout("8k")

    def test_constants(self):
        self.assertEqual((F.LAYOUT, F.APP_BASE, F.APP_END, F.app_max_len()), (0x4000, 0x84000, 0x9FE00, 0x1BE00))
        self.assertEqual((F.RESIDENT_LEN, F.INFO_OFFSET), (0x4000, 0x3FF0))

    def test_build_at_0x84000(self):
        elf = make_elf([(self.B, app_blob(0x1234, base=self.B))])
        (code,) = F.images_from_elf(elf, "2e", 0, fmt=3)
        self.assertEqual((code.header.format, code.header.layout, code.header.dest, code.header.length),
                         (3, 0x4000, self.B, 0x1400))
        data = code.pack()
        F.validate_file(list(F.iter_images(data, (3,))), "2e")
        # an app linked for the 8 KB layout is refused
        old = make_elf([(0x82000, app_blob(0x400, base=0x82000))])
        with self.assertRaises(F.FwImageError) as cm:
            F.images_from_elf(old, "2e", fmt=3)
        self.assertEqual(cm.exception.kind, "BadDest")

    def test_length_reaches_the_spare_page_not_beyond(self):
        cidr = F.PARTS["2e"].cidr
        for length, ok in ((0x1BE00, True), (0x1C000, False), (0x1E000, False)):
            h = F.Header(F.KIND_CODE, cidr, self.B, length, 0, format=3, layout=0x4000)
            if ok:
                F.check_header(h, "2e")
            else:
                with self.assertRaises(F.FwImageError) as cm:
                    F.check_header(h, "2e")
                self.assertEqual(cm.exception.kind, "BadLength")

    def test_an_8k_file_is_refused_by_a_16k_check(self):
        F.set_layout("8k")
        elf = make_elf([(0x82000, app_blob(0x400, base=0x82000))])
        (code,) = F.images_from_elf(elf, "2e", 0, fmt=3)
        F.set_layout("16k")
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_file(list(F.iter_images(code.pack(), (3,))), "2e")
        self.assertEqual(cm.exception.kind, "BadDest")

    def resident_elf(self, gap=False):
        b = bytearray(b"\xff" * 0x4000)
        b[:16] = struct.pack("<4I", 0x20004000, 0x80041, 0x80043, 0x80045)
        b[0x3FF0:] = F.pack_info(1, F.INFO_F_DEV | F.INFO_F_BUTTON | F.INFO_F_LED, 0x4000, 0x000100, 0)
        if gap:
            return make_elf([(0x80000, bytes(b[:0x100])), (0x80200, bytes(b[0x200:]))],
                            sections=[(".resident_info", 0x83FF0, 16)])
        return make_elf([(0x80000, bytes(b))], sections=[(".resident_info", 0x83FF0, 16)])

    def test_seal_resident_16k_and_the_sealed_elf(self):
        elf = self.resident_elf()
        region = F.seal_resident(elf)
        self.assertEqual(len(region), 0x4000)
        F.check_region(region)
        sealed = F.seal_resident_elf(elf, region)
        segs = F.elf_load_segments(sealed)
        self.assertEqual(F.flash_plane_bytes(segs, 0x80000, 0x84000), region)
        with self.assertRaises(F.FwImageError) as cm:
            F.seal_resident_elf(self.resident_elf(gap=True), region)
        self.assertEqual(cm.exception.kind, "BadElf")
        # an 8 KB-layout information block is refused
        b = bytearray(region)
        b[0x3FF0:] = F.pack_info(1, F.INFO_F_DEV, 0x2000, 0, 0)
        with self.assertRaises(F.FwImageError):
            F.seal_resident(make_elf([(0x80000, bytes(b))]))


class Fill16k(unittest.TestCase):
    """R212 (BBA update in place): `fill` / `build --fill` grow the code image
    inside, so the file always has the same size and the 6.0 resident, which
    reads image after image to the end of the file, accepts it."""

    B = 0x84000

    def setUp(self):
        F.set_layout("16k")

    def tearDown(self):
        F.set_layout("8k")

    def small(self):
        elf = make_elf([(self.B, app_blob(0x1234, base=self.B))])
        (code,) = F.images_from_elf(elf, "2e", 9, fmt=3)
        return code

    def test_fill_keeps_the_app_and_reseals(self):
        code = self.small()
        (f,) = F.fill_file([code])
        self.assertEqual(f.header.length, 0x1BE00)
        self.assertEqual(len(f.pack()), 512 + 0x1BE00)
        n = code.header.length
        # the application's bytes are unchanged, the gap is erased flash
        self.assertEqual(f.payload[:0x100], code.payload[:0x100])
        self.assertEqual(f.payload[0x120:n - 4], code.payload[0x120:n - 4])
        self.assertEqual(f.payload[n - 4:0x1BE00 - 4], b"\xff" * (0x1BE00 - n))
        F.check_descriptor(f.payload[0x100:0x120], 0x1BE00)
        F.check_trailer(f.payload)
        self.assertEqual((f.header.image_version, f.header.layout, f.header.dest), (9, 0x4000, self.B))
        F.validate_file(list(F.iter_images(f.pack(), (3,))), "2e")
        # filling twice is the same file
        self.assertEqual(F.fill_file([f])[0].pack(), f.pack())

    def test_fill_sizes(self):
        code = self.small()
        (f,) = F.fill_file([code], 0x8000)
        self.assertEqual(f.header.length, 0x8000)
        for bad in (0x1BE00 + 512, 0x1C000, 0x1000 - 512, 0x8000 + 4):
            with self.assertRaises(F.FwImageError) as cm:
                F.fill_file([code], bad)
            self.assertEqual(cm.exception.kind, "BadLength")

    def test_fill_refuses_other_files(self):
        code = self.small()
        bits = F.make_image(F.KIND_BITSTREAM, "2e", F.PLANE1_BASE, b"\x11" * 512, 0, 3)
        for imgs in ([code, bits], [bits], []):
            with self.assertRaises(F.FwImageError):
                F.fill_file(imgs)

    def test_cli_build_fill_and_fill(self):
        elf = make_elf([(self.B, app_blob(0x1234, base=self.B))])
        with tempfile.TemporaryDirectory() as d:
            e = os.path.join(d, "a.elf")
            o1 = os.path.join(d, "a.ogf")
            o2 = os.path.join(d, "b.ogf")
            o3 = os.path.join(d, "c.ogf")
            with open(e, "wb") as f:
                f.write(elf)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(F.main(["--layout", "16k", "build", "--elf", e, "--target", "2e", "--format", "3",
                                         "-o", o1, "--image-version", "3"]), 0)
                self.assertEqual(F.main(["--layout", "16k", "build", "--elf", e, "--target", "2e", "--format", "3",
                                         "-o", o2, "--image-version", "3", "--fill"]), 0)
                self.assertEqual(F.main(["--layout", "16k", "fill", o1, "-o", o3]), 0)
            b2, b3 = open(o2, "rb").read(), open(o3, "rb").read()
            self.assertEqual(len(b2), 114688)
            self.assertEqual(b2, b3)


class SealFillsGaps(unittest.TestCase):
    """R211 / Fable F5: `seal` leaves no unloaded byte inside the image."""

    def covered(self, elf, lo, hi):
        c = bytearray(hi - lo)
        for a, d in F.elf_load_segments(elf):
            for i in range(max(a, lo), min(a + len(d), hi)):
                c[i - lo] = 1
        return all(c)

    def test_fill_gaps(self):
        elf = make_elf([(0x1000, b"\x11" * 16), (0x1020, b"\x22" * 8)])
        self.assertFalse(self.covered(elf, 0x1000, 0x1030))
        out = F.fill_gaps(elf, 0x1000, 0x1030)
        self.assertTrue(self.covered(out, 0x1000, 0x1030))
        img = F.flash_plane_bytes(F.elf_load_segments(out), 0x1000, 0x1030)
        self.assertEqual(img, b"\x11" * 16 + b"\xff" * 16 + b"\x22" * 8 + b"\xff" * 8)
        self.assertEqual(F.fill_gaps(out, 0x1000, 0x1030), out, "no gap left: unchanged")

    def test_seal_output_has_no_gap(self):
        # an app with a hole between "text" and "data", sealed: every byte of
        # the image is loaded and the image passes the checks
        blob = bytearray(app_blob(0x800))
        tail = AB + 0x800 + 0x10
        crc_at = (tail + 4 + 511) // 512 * 512 - 4
        elf = make_elf([(AB, bytes(blob)), (tail, b"\x77" * 12), (crc_at, bytes(4))],
                       sections=[(F.SEC_DESC, AB + 0x100, 32), (F.SEC_CRC, crc_at, 4)])
        sealed = F.seal_elf(elf)
        n = crc_at + 4 - AB
        self.assertTrue(self.covered(sealed, AB, AB + n))
        app = F.flash_plane_bytes(F.elf_load_segments(sealed), AB, AB + n)
        self.assertEqual(len(app), n)
        F.check_trailer(app)


def real(env):
    p = os.environ.get(env)
    return p if p and os.path.exists(p) else None


class RealElfs(unittest.TestCase):
    def check(self, env, target, planes):
        path = real(env)
        if not path:
            self.skipTest(f"{env} not set")
        with open(path, "rb") as f:
            imgs = F.images_from_elf(f.read(), target, 1)
        self.assertEqual(len(imgs), planes)
        # round trip through a file image
        again = list(F.iter_images(b"".join(i.pack() for i in imgs)))
        self.assertEqual(again, imgs)
        F.validate_file(again, target)
        code = imgs[0]
        sp, reset = struct.unpack_from("<2I", code.payload)
        self.assertEqual(code.header.target_cidr, F.PARTS[target].cidr)
        self.assertEqual(sp, F.PARTS[target].sram0_end)
        self.assertEqual(reset & 1, 1)
        # `build` accepts it for its own part without any override ...
        F.check_built_for(imgs, target)
        self.assertLessEqual(code.header.length, F.PLANE_LEN)
        # the other part must refuse it
        other = "4e" if target == "2e" else "2e"
        with self.assertRaises(F.FwImageError) as cm:
            F.validate_file(imgs, other)
        self.assertEqual(cm.exception.kind, "BadTarget")
        return imgs

    def test_real_4e(self):
        imgs = self.check("FWIMAGE_ELF_4E", "4e", 2)
        self.assertEqual(imgs[1].header.dest, F.PLANE1_BASE)

    def test_real_2e(self):
        self.check("FWIMAGE_ELF_2E", "2e", 1)

    def test_real_2e_elf_is_refused_as_a_4e_build(self):
        # R89 B1 with the real thing: the updater's checks let it through
        # (`images_from_elf`), `build` does not.
        path = real("FWIMAGE_ELF_2E")
        if not path:
            self.skipTest("FWIMAGE_ELF_2E not set")
        with open(path, "rb") as f:
            imgs = F.images_from_elf(f.read(), "4e", 1)
        with self.assertRaises(F.FwImageError) as cm:
            F.check_built_for(imgs, "4e")
        self.assertEqual(cm.exception.kind, "BadTarget")
        with self.assertRaises(F.FwImageError) as cm:
            F.check_built_for(imgs, "4e", any_sp=True)
        self.assertEqual(cm.exception.kind, "NoBitstream")

    def test_real_elfs_not_yet_format3(self):
        # Until stage S2 relinks the app at APP_BASE the shipped ELFs must be
        # refused for format 3, and say why.
        for env, tgt in (("FWIMAGE_ELF_2E", "2e"), ("FWIMAGE_ELF_4E", "4e")):
            path = real(env)
            if not path:
                continue
            with open(path, "rb") as f:
                elf = f.read()
            try:
                F.images_from_elf(elf, tgt, 1, fmt=3)
            except F.FwImageError as e:
                self.assertIn(e.kind, ("BadDest", "BadDescriptor"), env)
                if e.kind == "BadDest":
                    self.assertIn("APP_BASE", str(e))
            else:
                self.fail(f"{env}: format 3 accepted an ELF linked at 0x80000")


if __name__ == "__main__":
    unittest.main()
