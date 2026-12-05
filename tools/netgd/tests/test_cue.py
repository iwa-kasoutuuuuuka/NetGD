"""Redump GD-ROM .cue + .bin sets on the PC side (LOG R228/R230): the cue checks of netgd/cue.py (the firmware's
common/discimg/src/cue.rs rules), the IP.BIN title, and `send` of a cue set against the fake DC: an image job of type
cue when the DC lists it in image_types (R230), else plain files, the .cue last, resumable (R228).  Synthetic cue
sheets and patterned bytes only: no game data."""

import io
import os
import unittest

from support import DcTest, pattern

from netgd import cli, client as cl, cue, msg, ops

SS = 2352


def ip_sector(title):
    """one raw MODE1/2352 sector whose user data starts with an IP.BIN"""
    head = bytearray(b" " * 256)
    head[0:16] = b"SEGA SEGAKATANA "
    head[0x80:0x80 + len(title)] = title.encode("ascii")
    raw = bytearray(SS)
    raw[0:12] = b"\x00" + b"\xff" * 10 + b"\x00"
    raw[15] = 1
    raw[16:16 + 256] = head
    return bytes(raw)


REDUMP = """REM SINGLE-DENSITY AREA
FILE "{n} (Track 1).bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
FILE "{n} (Track 2).bin" BINARY
  TRACK 02 AUDIO
    INDEX 00 00:00:00
    INDEX 01 00:02:00
REM HIGH-DENSITY AREA
FILE "{n} (Track 3).bin" BINARY
  TRACK 03 MODE1/2352
    INDEX 01 00:00:00
"""


def write_set(root, name="Game", text=None, sizes=(20, 160, 30), title="SYNTH GAME", cue_name=None):
    """a 3-file Redump-style GD set in `root`; returns the .cue path"""
    os.makedirs(root, exist_ok=True)
    for i, n in enumerate(sizes, 1):
        data = bytearray(pattern(n * SS, i))
        if i == 3 and title:
            data[0:SS] = ip_sector(title)
        with open(os.path.join(root, "%s (Track %d).bin" % (name, i)), "wb") as f:
            f.write(data)
    p = os.path.join(root, cue_name or (name + ".cue"))
    with open(p, "w", newline="\r\n") as f:
        f.write(text if text is not None else REDUMP.format(n=name))
    return p


class CueParseTest(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.td = tempfile.TemporaryDirectory(prefix="netgd-cue-")
        self.addCleanup(self.td.cleanup)
        self.root = self.td.name

    def parse(self, text, sizes):
        return cue.parse(text, lambda n: sizes.get(n))

    def test_redump_layout_matches_a_gdi_conversion(self):
        sheet = cue.read_cue(write_set(self.root))
        self.assertTrue(sheet.hd)
        self.assertEqual([f.name for f in sheet.files], ["Game (Track %d).bin" % i for i in (1, 2, 3)])
        t1, t2, t3 = sheet.tracks
        self.assertEqual((t1.lba, t1.count, t1.offset), (0, 20, 0))
        # track 2: the 150-sector INDEX 00 pregap is skipped, the LBA moves to INDEX 01
        self.assertEqual((t2.ctrl, t2.lba, t2.count, t2.offset), (0, 20 + 150, 10, 150 * SS))
        self.assertEqual((t3.lba, t3.count, t3.offset), (45000, 30, 0))
        self.assertIs(sheet.boot_track(), t3)

    def test_single_bin_pregap_and_noise(self):
        text = ("﻿CATALOG 0000000000000\r\nREM HIGH-DENSITY AREA\r\n\tfile one.bin binary\r\n"
                "  track 01 mode1/2048\r\n  FLAGS DCP\r\n  index 01 00:00:00\r\n"
                "  TRACK 02 MODE1/2048\r\n  PREGAP 00:00:10\r\n  INDEX 00 00:00:20\r\n  INDEX 01 00:00:30\r\n")
        rows, hd, files = self.parse(text, {"one.bin": 50 * 2048})
        self.assertTrue(hd)
        self.assertEqual(files, ["one.bin"])
        self.assertEqual([(r["lba"], r["count"], r["offset"]) for r in rows],
                         [(45000, 20, 0), (45000 + 10 + 30, 20, 30 * 2048)])

    def test_refusals(self):
        ok = {"a.bin": 100 * SS, "b.bin": 100 * SS}
        bad = [
            'FILE "a.bin" BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\n',          # other mode
            'FILE "a.bin" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',                # other file type
            'FILE "a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nPOSTGAP 00:02:00\n',
            'FILE "a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 00 00:00:00\n',              # no INDEX 01
            'FILE "a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:05:00\n',              # past the file's end
            'FILE "a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 MODE1/2048\nINDEX 01 00:00:10\n',
            'TRACK 01 AUDIO\nINDEX 01 00:00:00\n',                                    # no FILE
            'REM nothing\n',                                                          # no tracks
            'FILE "a.bin" BINARY\nPREGAP 00:02:00\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',
            'FILE "a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:60:00\n',              # bad MSF
            'FILE "sub/a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',          # a folder part
            'FILE "..\\a.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',
            'FILE "été.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',  # not ASCII
            'FILE "name.txt" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',           # NetGD's own name
            'FILE "x.gdi" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',              # a second descriptor
            'FILE "missing.bin" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n',
        ]
        for text in bad:
            with self.assertRaises(cue.CueError, msg=text):
                self.parse(text, dict(ok, **{"sub/a.bin": SS, "..\\a.bin": SS, "été.bin": SS,
                                            "name.txt": SS, "x.gdi": SS}))

    def test_cd_cue_and_size_limits_refused(self):
        p = write_set(self.root, text='FILE "Game (Track 1).bin" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n')
        with self.assertRaises(cue.CueError) as e:
            cue.read_cue(p)
        self.assertIn("HIGH-DENSITY", str(e.exception))
        big = REDUMP.format(n="Game") + "REM " + "x" * cue.CUE_MAX_BYTES + "\n"
        with self.assertRaises(cue.CueError):
            cue.read_cue(write_set(self.root, text=big))
        long_name = "N" * 124
        with self.assertRaises(cue.CueError):
            cue.check_name(long_name + ".bin")

    def test_title_and_plan(self):
        p = write_set(self.root)
        self.assertEqual(ops.ip_bin_title(p), "SYNTH GAME")
        plan = ops.plan_image(p, slot=7)
        self.assertEqual((plan.kind, plan.descriptor, plan.folder), ("cue", "disc.cue", "07"))
        names = [f.name for f in plan.files]
        self.assertEqual(names, ["Game (Track 1).bin", "Game (Track 2).bin", "Game (Track 3).bin", "name.txt",
                                 "disc.cue"])
        self.assertEqual(plan.files[3].data, b"SYNTH GAME\n")
        self.assertEqual(plan.files[-1].path, os.path.abspath(p))     # the .cue goes up unchanged
        with self.assertRaises(ops.ImageError):
            ops.plan_image(write_set(self.root, name="Bad", text='FILE "zz.bin" BINARY\n'), slot=8)
        # no IP.BIN in the boot track: the file name is the title
        q = write_set(os.path.join(self.root, "untitled"), name="Other Disc", title=None)
        self.assertIsNone(ops.ip_bin_title(q))
        self.assertEqual(ops.default_title(q), "Other Disc")


class CueSendTest(DcTest):
    """an older netgd-mgr (no image_types in /api/info, LOG R228): the set goes up as plain files"""
    dc_kwargs = {"image_types": None}

    def make(self, sub="cueset", **kw):
        return write_set(self.path(sub), **kw)

    def folder_names(self, folder):
        return sorted(e["name"] for e in self.c.ls(folder))

    def test_send_puts_every_file_under_its_cue_name(self):
        p = self.make()
        log = []
        r = ops.send_image(self.c, p, slot=12, log=lambda k, kw: log.append(k))
        self.assertEqual((r["folder"], r["kind"], r["files"], r["via"]), ("/12", "cue", 5, "http"))
        self.assertEqual(self.folder_names("/12"), sorted(["Game (Track 1).bin", "Game (Track 2).bin",
                                                           "Game (Track 3).bin", "disc.cue", "name.txt"]))
        with open(p, "rb") as f:
            self.assertEqual(self.dc.read("/12/disc.cue"), f.read())
        with open(self.path("cueset", "Game (Track 3).bin"), "rb") as f:
            self.assertEqual(self.dc.read("/12/Game (Track 3).bin"), f.read())
        self.assertEqual(self.dc.read("/12/name.txt"), b"SYNTH GAME\n")
        self.assertIn("send_plan", log)
        self.assertIn("commit", log)                     # read back and compared
        # again: nothing is sent
        r = ops.send_image(self.c, p, slot=12)
        self.assertEqual((r["sent_files"], r["resumed"]), (0, True))

    def test_the_cue_goes_last(self):
        p = self.make()
        order = []
        real = self.c.write_file

        def spy(path, *a, **kw):
            order.append(path.rsplit("/", 1)[1])
            # until the last file, the folder holds no descriptor the firmware would mount
            self.assertFalse(self.dc.exists("/13/disc.cue"))
            return real(path, *a, **kw)
        self.c.write_file = spy
        ops.send_image(self.c, p, slot=13)
        self.assertEqual(order[-1], "disc.cue")

    def test_interrupted_send_resumes(self):
        p = self.make()
        seen = []

        def stop(done, total, name):
            seen.append(done)
            if name == "Game (Track 2).bin" and done > 3 * SS * 10:
                raise KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            ops.send_image(self.c, p, slot=14, progress=stop)
        self.assertTrue(self.dc.exists("/14/Game (Track 1).bin"))
        self.assertFalse(self.dc.exists("/14/disc.cue"))
        offsets = []
        real = self.c._put_range

        def spy(path, offset, *a, **kw):
            offsets.append((path.rsplit("/", 1)[1], offset))
            return real(path, offset, *a, **kw)
        self.c._put_range = spy
        r = ops.send_image(self.c, p, slot="auto")       # the unfinished folder is found again
        self.assertEqual(r["folder"], "/14")
        self.assertTrue(r["resumed"])
        self.assertNotIn("Game (Track 1).bin", [n for n, _o in offsets])     # complete: not sent again
        t2 = [o for n, o in offsets if n == "Game (Track 2).bin"]
        self.assertEqual(t2[0], 1)                       # the probe, then on from what the DC holds
        self.assertGreater(t2[1], 0)
        with open(self.path("cueset", "Game (Track 2).bin"), "rb") as f:
            self.assertEqual(self.dc.read("/14/Game (Track 2).bin"), f.read())
        self.assertTrue(self.dc.exists("/14/disc.cue"))

    def test_foreign_folder_new_and_overwrite(self):
        p = self.make()
        self.c.mkdir("/15")
        self.c.write_file("/15/disc.gdi", b"1\n", 2)
        with self.assertRaises(cl.Exists):
            ops.send_image(self.c, p, slot=15)
        with self.assertRaises(cl.Exists):
            ops.send_image(self.c, p, slot=15, mode="new")
        ops.send_image(self.c, p, slot=15, mode="overwrite")
        self.assertFalse(self.dc.exists("/15/disc.gdi"))
        self.assertTrue(self.dc.exists("/15/disc.cue"))
        # auto never picks a folder that holds something else
        r = ops.send_image(self.c, self.make("other", name="Other"), slot="auto")
        self.assertNotIn(r["folder"], ("/01", "/15"))

    def test_changed_bin_is_not_replaced_without_overwrite(self):
        p = self.make()
        ops.send_image(self.c, p, slot=16)
        with open(self.path("cueset", "Game (Track 1).bin"), "r+b") as f:
            f.write(b"\xaa\xbb")
        before = self.dc.read("/16/Game (Track 1).bin")
        with self.assertRaises(cl.Exists) as e:
            ops.send_image(self.c, p, slot=16)
        self.assertEqual(e.exception.body["detail"], "different_disc")
        self.assertIn("--mode overwrite", str(e.exception))
        self.assertEqual(self.dc.read("/16/Game (Track 1).bin"), before)
        self.assertTrue(self.dc.exists("/16/disc.cue"))
        ops.send_image(self.c, p, slot=16, mode="overwrite")
        with open(self.path("cueset", "Game (Track 1).bin"), "rb") as f:
            self.assertEqual(self.dc.read("/16/Game (Track 1).bin"), f.read())

    def generic_disc(self, sub, seed):
        """a disc whose files have generic names (track01.bin ...) and its own bytes"""
        root = self.path(sub)
        os.makedirs(root)
        text = REDUMP.replace('"{n} (Track 1).bin"', "track01.bin").replace('"{n} (Track 2).bin"', "track02.bin") \
                     .replace('"{n} (Track 3).bin"', "track03.bin")
        for i, n in enumerate((20, 160, 30), 1):
            with open(os.path.join(root, "track%02d.bin" % i), "wb") as f:
                f.write(pattern(n * SS, seed * 7 + i))
        p = os.path.join(root, "disc.cue")
        with open(p, "w") as f:
            f.write(text)
        return p

    def test_two_discs_with_generic_bin_names(self):
        a, b = self.generic_disc("a", 1), self.generic_disc("b", 2)
        ops.send_image(self.c, a, slot=20)
        before = {n: self.dc.read("/20/" + n) for n in ("track01.bin", "track02.bin", "track03.bin")}
        # an explicit folder in resume mode: refused, nothing of disc A touched
        with self.assertRaises(cl.Exists) as e:
            ops.send_image(self.c, b, slot=20)
        self.assertEqual(e.exception.body["detail"], "different_disc")
        self.assertEqual({n: self.dc.read("/20/" + n) for n in before}, before)
        # auto: disc A's finished folder is not taken for disc B, although the two disc.cue are the same text
        r = ops.send_image(self.c, b, slot="auto")
        self.assertNotEqual(r["folder"], "/20")
        self.assertEqual({n: self.dc.read("/20/" + n) for n in before}, before)
        # an unfinished folder of disc A (no disc.cue) is not taken for disc B either: B finds its own finished one
        self.c.delete("/20/disc.cue")
        r2 = ops.send_image(self.c, b, slot="auto")
        self.assertEqual((r2["folder"], r2["sent_files"]), (r["folder"], 0))
        self.assertEqual({n: self.dc.read("/20/" + n) for n in before}, before)
        # but disc A finds its own unfinished folder again and sends only what is missing
        r3 = ops.send_image(self.c, a, slot="auto")
        self.assertEqual((r3["folder"], r3["sent_files"]), ("/20", 1))

    def test_resumed_upload_with_a_bad_whole_file_crc_starts_over(self):
        data = pattern(50000, 3)
        c = self.c
        # the DC holds an upload of /big.bin whose received data does not add up to this file
        c._put_range("/big.bin", 0, len(data), data[:4096], False, False, None, None)
        self.dc.upload["crc"] ^= 1
        offsets = []
        real = c._put_range

        def spy(path, offset, *a, **kw):
            offsets.append(offset)
            return real(path, offset, *a, **kw)
        c._put_range = spy
        c.write_file("/big.bin", data, len(data), file_crc=__import__("zlib").crc32(data), resume=True)
        self.assertEqual(self.dc.read("/big.bin"), data)
        self.assertEqual(offsets[:2], [1, 4096])        # probe, then on from the DC's position ...
        self.assertIn(0, offsets[2:])                   # ... and once more from the start after the CRC failure

    def test_guard_and_via_pc(self):
        p = self.make()
        with self.assertRaises(cl.Protected):
            ops.send_image(self.c, p, slot=1)
        with self.assertRaises(ops.ImageError):
            ops.send_image(self.c, p, slot=17, via="pc")
        self.dc.mode = "dcload"                          # auto under dcload: still plain HTTP for a cue
        r = ops.send_image(self.c, p, slot=17)
        self.assertEqual(r["via"], "http")

    def test_cli_send_cue(self):
        p = self.make()
        out, err = io.StringIO(), io.StringIO()
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q", "send", p, "--slot", "18"],
                        out=out, err=err, inp=io.StringIO(""))
        msg.set_lang(None)
        self.assertEqual(code, 0, out.getvalue() + err.getvalue())
        self.assertIn("/18", out.getvalue())
        self.assertTrue(self.dc.exists("/18/disc.cue"))
        bad = write_set(self.path("cd"), text='FILE "Game (Track 1).bin" BINARY\nTRACK 01 MODE1/2352\n'
                                              'INDEX 01 00:00:00\n')
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q", "send", bad, "--slot", "19"],
                        out=out, err=err, inp=io.StringIO(""))
        msg.set_lang(None)
        self.assertEqual(code, 1)
        self.assertIn("HIGH-DENSITY", err.getvalue())
        self.assertFalse(self.dc.exists("/19"))


class CueJobTest(DcTest):
    """a netgd-mgr that takes cue manifests (/api/info image_types, LOG R230): the set is one image job"""

    def make(self, sub="cueset", **kw):
        return write_set(self.path(sub), **kw)

    def folder_names(self, folder):
        return sorted(e["name"] for e in self.c.ls(folder))

    def test_send_is_an_image_job(self):
        p = self.make()
        r = ops.send_image(self.c, p, slot=12)
        self.assertEqual((r["folder"], r["kind"], r["files"], r["via"]), ("/12", "cue", 5, "http"))
        self.assertIsNotNone(r["job"])
        self.assertFalse(any(m == "PUT" and "/api/sd/file" in u for m, u in self.dc.requests))
        self.assertEqual(self.folder_names("/12"), sorted(["Game (Track 1).bin", "Game (Track 2).bin",
                                                           "Game (Track 3).bin", "DISC.CUE", "name.txt", "NETGD.MF"]))
        with open(p, "rb") as f:
            self.assertEqual(self.dc.read("/12/DISC.CUE"), f.read())
        with open(self.path("cueset", "Game (Track 3).bin"), "rb") as f:
            self.assertEqual(self.dc.read("/12/Game (Track 3).bin"), f.read())
        self.assertTrue(self.c.verify("/12")["ok"])         # folder-level verify through NETGD.MF
        mf = self.dc.read("/12/NETGD.MF").decode("ascii")
        self.assertIn("type cue\n", mf)
        self.assertIn("descriptor disc.cue\n", mf)
        # again: the job finds the image complete, nothing is sent
        n = len(self.dc.requests)
        r = ops.send_image(self.c, p, slot=12)
        self.assertTrue(r["resumed"])
        self.assertFalse(any(m == "PUT" for m, _u in self.dc.requests[n:]))

    def test_no_cue_until_the_commit_and_resume(self):
        p = self.make()

        def stop(done, total, name):
            self.assertFalse(self.dc.exists("/14/DISC.CUE"))
            if done > 40 * SS:                          # inside Track 2 (Track 1 is 20 sectors)
                raise KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            ops.send_image(self.c, p, slot=14, progress=stop)
        self.assertTrue(self.dc.exists("/14/DISC.NGP"))
        self.assertEqual(self.c.probe("/14")["class"], "partial")
        r = ops.send_image(self.c, p, slot="auto")         # the unfinished job folder is found by its manifest
        self.assertEqual((r["folder"], r["resumed"]), ("/14", True))
        self.assertTrue(self.dc.exists("/14/DISC.CUE"))
        self.assertFalse(self.dc.exists("/14/DISC.NGP"))
        with open(self.path("cueset", "Game (Track 2).bin"), "rb") as f:
            self.assertEqual(self.dc.read("/14/Game (Track 2).bin"), f.read())

    def test_auto_slot_skips_a_finished_cue_folder(self):
        ops.send_image(self.c, self.make(), slot=2)
        self.assertEqual(self.c.probe("/02")["class"], "complete")
        r = ops.send_image(self.c, self.make("other", name="Other"), slot="auto")
        self.assertEqual(r["folder"], "/03")

    def test_names_the_dc_would_refuse_go_as_plain_files(self):
        root = self.path("alias")
        os.makedirs(root)
        text = REDUMP.replace('"{n} (Track 1).bin"', "TRACK0~1.BIN").format(n="Game")
        p = write_set(root, text=text)
        os.rename(os.path.join(root, "Game (Track 1).bin"), os.path.join(root, "TRACK0~1.BIN"))
        log = []
        r = ops.send_image(self.c, p, slot="auto", log=lambda k, kw: log.append(k))
        self.assertIn("cue_plain", log)
        self.assertIsNone(r["job"])
        self.assertTrue(self.dc.exists(r["folder"] + "/disc.cue"))
        self.assertEqual(self.c.probe(r["folder"])["class"], "complete")
        # again with auto: the finished plain-file folder (class "complete" on this DC) is found, nothing is sent
        r2 = ops.send_image(self.c, p, slot="auto")
        self.assertEqual((r2["folder"], r2["sent_files"]), (r["folder"], 0))
        with self.assertRaises(ops.ImageError) as e:
            ops.send_image(self.c, p, slot=22, via="pc")
        self.assertIn("plain files", str(e.exception))

    def test_folder_started_as_plain_files_goes_on_as_plain_files(self):
        p = self.make()
        with open(self.path("cueset", "Game (Track 1).bin"), "rb") as f:
            t1 = f.read()
        self.c.mkdir("/15")                                 # what an interrupted R228 send leaves: a .bin, no NETGD.MF
        self.c.write_file("/15/Game (Track 1).bin", t1, len(t1))
        log = []
        r = ops.send_image(self.c, p, slot=15, log=lambda k, kw: log.append(k))
        self.assertIn("cue_plain", log)
        self.assertEqual((r["job"], r["sent_files"]), (None, 4))
        self.assertTrue(self.dc.exists("/15/disc.cue"))
        self.assertFalse(self.dc.exists("/15/NETGD.MF"))
        # a folder of something else: still refused, nothing written
        self.c.mkdir("/16")
        self.c.write_file("/16/x.gdi", b"1\n", 2)
        with self.assertRaises(cl.Exists):
            ops.send_image(self.c, p, slot=16)
        self.assertEqual(self.folder_names("/16"), ["x.gdi"])

    def test_other_manifest_errors_are_not_hidden(self):
        p = self.make()
        plan = ops.plan_image(p, slot=12)
        plan.files = plan.files * 30                        # more than 128 file lines (and duplicates)
        with self.assertRaises(ops.ManifestError) as e:
            ops.send_image(self.c, p, slot=12, plan=plan)
        self.assertNotIsInstance(e.exception, ops.CueNameError)
        self.assertFalse(self.dc.exists("/12"))

    def test_via_pc_under_dcload(self):
        self.dc.mode = "dcload"
        p = self.make()
        r = ops.send_image(self.c, p, slot=17, via="http")
        self.assertEqual((r["via"], r["kind"]), ("http", "cue"))
        # a cue job may pull from /pc/ (here the names have spaces, so every file still goes over HTTP)
        r = ops.send_image(self.c, self.make("pcset", name="Pc"), slot=18, via="pc",
                           pc_drive=os.path.splitdrive(p)[0])
        self.assertEqual(r["via"], "pc")
        self.assertTrue(self.dc.exists("/18/DISC.CUE"))

    def test_manifest_rules(self):
        from netgd_send.manifest import FileEntry, Manifest, ManifestError
        ok = Manifest("02", "cue", [FileEntry(1, 0, "Game (Track 1).bin"), FileEntry(1, 0, "disc.cue")], "disc.cue")
        ok.validate()
        for files in (["x.gdi"], ["other.cue"], ["TRACK0~1.BIN"], ["a.NGP"]):
            m = Manifest("02", "cue", [FileEntry(1, 0, n) for n in files + ["disc.cue"]], "disc.cue")
            with self.assertRaises(ManifestError):
                m.validate()
        Manifest("02", "gdi", [FileEntry(1, 0, "TRACK0~1.BIN"), FileEntry(1, 0, "disc.gdi")], "disc.gdi").validate()


if __name__ == "__main__":
    unittest.main()
