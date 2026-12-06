"""netgd.ogf (NETGD.OGF checks, a port of netgd-ogfput's ogp_check_image) and netgd.ogfrun (staging, the
console-line classifier, a run with a stand-in dc-tool-ip).  Synthetic images only (ogf.build_image)."""

import os
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

from netgd import ogf, ogfrun     # noqa: E402

FWIMAGE = os.path.join(os.path.dirname(os.path.dirname(HERE)), "fwimage", "fwimage.py")


def word(data, i, v, reseal=True):
    b = bytearray(data)
    struct.pack_into("<I", b, 4 * i, v)
    return ogf.reseal_header(bytes(b)) if reseal else bytes(b)


class OgfCheck(unittest.TestCase):
    def setUp(self):
        self.img = ogf.build_image(version=7)

    def code(self, data, **kw):
        with self.assertRaises(ogf.OgfError) as cm:
            ogf.check_image(data, **kw)
        return cm.exception.code

    def test_good_image(self):
        i = ogf.check_image(self.img)
        self.assertEqual(i.size, 114688)                # README: the filled 6.0 image is 114,688 bytes
        self.assertEqual(i.len, ogf.APP_MAX)
        self.assertEqual(i.version, 7)
        self.assertEqual(i.crc, ogf.crc32(self.img[512:]))
        self.assertEqual(i.tail, struct.unpack("<I", self.img[-4:])[0])
        self.assertEqual(i.sectors, 224)
        self.assertEqual(ogf.check_image(self.img, card_size=114688).size, 114688)

    def test_small_image_fills_its_file(self):
        d = ogf.build_image(4096)
        self.assertEqual(ogf.check_image(d).len, 4096)

    def test_header_errors(self):
        self.assertEqual(self.code(b""), "empty")
        self.assertEqual(self.code(self.img[:100]), "short")
        self.assertEqual(self.code(self.img + bytes(512 * 300)), "too_big")
        self.assertEqual(self.code(word(self.img, 0, 0x12345678)), "magic")
        self.assertEqual(self.code(word(self.img, 1, 2)), "format")
        self.assertEqual(self.code(word(self.img, 7, 8, reseal=False)), "hdr_crc")     # version changed, CRC not
        self.assertEqual(self.code(word(self.img, 2, 5)), "kind")
        self.assertEqual(self.code(word(self.img, 3, 0x12345678)), "target")
        self.assertEqual(self.code(word(self.img, 9, 0x2000)), "dest")                  # an 8 KB layout image
        self.assertEqual(self.code(word(self.img, 4, 0x82000)), "dest")
        self.assertEqual(self.code(word(self.img, 5, 1000)), "len")
        self.assertEqual(self.code(word(self.img, 5, ogf.APP_MAX + 512)), "len")

    def test_payload_errors(self):
        self.assertEqual(self.code(self.img[:-512]), "trunc")
        b = bytearray(self.img)
        b[5000] ^= 1
        self.assertEqual(self.code(bytes(b)), "payload_crc")

        def payload_fix(mut):
            b = bytearray(self.img)
            mut(b)
            b[512:] = b[512:]
            struct.pack_into("<I", b, 24, ogf.crc32(bytes(b[512:])))
            return ogf.reseal_header(bytes(b))
        self.assertEqual(self.code(payload_fix(lambda b: struct.pack_into("<I", b, 512, 0x30000000))), "vector")
        self.assertEqual(self.code(payload_fix(lambda b: struct.pack_into("<I", b, 516, 0x00084040))), "vector")
        self.assertEqual(self.code(payload_fix(lambda b: b.__setitem__(slice(512 + 0x100, 512 + 0x104), b"XXXX"))),
                         "desc")
        self.assertEqual(self.code(payload_fix(lambda b: struct.pack_into("<I", b, 512 + 0x108, 0))), "unsealed")
        self.assertEqual(self.code(payload_fix(lambda b: b.__setitem__(-1, b[-1] ^ 0xFF))), "trailer")

    def test_filled_and_card_size(self):
        self.assertEqual(self.code(self.img + bytes(100)), "too_big")
        self.assertEqual(self.code(ogf.build_image(4096) + bytes(100)), "not_filled")
        small = ogf.build_image(4096)
        self.assertEqual(self.code(small + small), "images")
        self.assertEqual(self.code(self.img, card_size=4096 + 512, strict_size=True), "size")
        i = ogf.check_image(self.img, card_size=4096 + 512)        # default: only a warning (listing may be old)
        self.assertEqual(i.card_size_mismatch, 4096 + 512)
        self.assertIsNone(ogf.check_image(self.img, card_size=114688).card_size_mismatch)

    def test_garbage_never_crashes(self):
        import random
        rnd = random.Random(1)
        for n in (1, 511, 512, 513, 4096, 114688):
            for _ in range(20):
                data = bytes(rnd.getrandbits(8) for _ in range(n))
                with self.assertRaises(ogf.OgfError):
                    ogf.check_image(data)

    @unittest.skipUnless(os.path.isfile(FWIMAGE), "tools/fwimage not in this tree")
    def test_fwimage_inspect_agrees(self):
        """the synthetic image passes the reference checker (fwimage.py inspect, 16 KB layout)"""
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "t.ogf")
            with open(p, "wb") as f:
                f.write(self.img)
            r = subprocess.run([sys.executable, FWIMAGE, "--layout", "16k", "inspect", p], stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT)
            self.assertEqual(r.returncode, 0, r.stdout)
            self.assertIn(b"OK for SAM3U2E", r.stdout)


class OgfRun(unittest.TestCase):
    def test_classify(self):
        P = "[netgd-ogfput] "
        c = lambda s: (ogfrun.classify(s) or (None,))[0]    # noqa: E731
        self.assertIsNone(c(""))
        self.assertEqual(c("Sending execute command"), "tool")
        self.assertEqual(c("Error: no response"), "tool_error")
        self.assertEqual(c(P + "Drive: NetGD (b4), OGDM 1, features 0x10"), "drive_ok")
        self.assertEqual(c(P + "Writing NETGD.OGF on the card (header last). Do not power off."), "writing")
        self.assertEqual(c(P + "writing 16 / 223"), "progress")
        self.assertEqual(c(P + "Written and verified by the drive (224 sectors)."), "written")
        self.assertEqual(c(P + "Hold A or START to install now (the drive restarts)."), "confirm")
        self.assertEqual(c(P + "B: not now (the next power-on installs it)."), "info")
        self.assertEqual(c(P + "Installed: the drive runs the new firmware (114176 bytes)."), "installed")
        self.assertEqual(c(P + "Nothing was written."), "nothing_written")
        self.assertEqual(c(P + "The running firmware is unchanged. Run this program again."), "write_failed")
        self.assertEqual(c(P + "The drive already runs this firmware. Nothing to do."), "same")
        self.assertEqual(c(P + "not applied: the card holds the new file; the next power-on installs it"), "not_applied")
        self.assertEqual(c(P + "APPLY accepted, but the new firmware did not answer in time"), "unconfirmed")
        self.assertEqual(c(P + "Press START to exit."), "exit_prompt")
        self.assertEqual(c(P + "the drive found no usable NETGD.OGF at boot: copy a filled one"), "not_mapped")
        self.assertEqual(c(P + "writing a sector failed: the card's NETGD.OGF is invalid now; run again"), "error")
        self.assertEqual(c(P + "WRITE of sector 5 of 224 failed"), "error")
        self.assertEqual(c(P + "INFO after the failure: why 9 state 5"), "error")

    def test_stage(self):
        with tempfile.TemporaryDirectory() as base:
            src = os.path.join(base, "fw v2.ogf")
            with open(src, "wb") as f:
                f.write(b"x" * 10)
            d = ogfrun.stage(src, base=base)
            self.assertTrue(os.path.isfile(os.path.join(d, "NETGD.OGF")))
            d2 = ogfrun.stage(src, "/pc/work/x/NETGD.OGF", base=base)
            self.assertTrue(os.path.isfile(os.path.join(d2, "work", "x", "NETGD.OGF")))
            for bad in ("/cd/NETGD.OGF", "/pc/../x", "/pc/"):
                with self.assertRaises(ogfrun.OgfRunError):
                    ogfrun.stage(src, bad, base=base)

    def _run(self, env=None):
        tool = os.path.join(HERE, "fake_ogf_tool.py")
        lines = []
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "a.ogf")
            with open(src, "wb") as f:
                f.write(ogf.build_image(4096))
            elf = os.path.join(d, "netgd-ogfput.elf")
            with open(elf, "wb") as f:
                f.write(b"\x7fELF")
            old = dict(os.environ)
            os.environ.update(env or {})
            try:
                la = ogfrun.Launcher(dc_tool=tool, mapper=ogfrun.PlainMapper(), log_dir=os.path.join(d, "logs"))
                run = la.run("192.168.10.2", src, elf, lines.append)
                self.assertTrue(run.wait(20))
                staged = run.root
            finally:
                os.environ.clear()
                os.environ.update(old)
            self.assertFalse(os.path.exists(staged))        # the /pc/ folder is removed after the run
            with open(run.log, encoding="utf-8") as f:
                logged = f.read()
        return run, lines, logged

    def test_run_with_stand_in_tool(self):
        run, lines, logged = self._run()
        self.assertEqual(run.returncode, 0)
        self.assertIn("-t 192.168.10.2 -x", lines[0])
        kinds = [(ogfrun.classify(x) or ("-",))[0] for x in lines]
        self.assertIn("drive_ok", kinds)
        self.assertIn("installed", kinds)
        self.assertEqual(kinds[-1], "exit_prompt")          # the last line without a newline arrives too
        self.assertTrue(all(not x.endswith("\r") for x in lines))
        self.assertIn("Installed:", logged)

    def test_run_refused(self):
        run, lines, _l = self._run({"NETGD_FAKE_OGF": "bad"})
        self.assertEqual(run.returncode, 1)
        self.assertIn("nothing_written", [(ogfrun.classify(x) or ("-",))[0] for x in lines])

    def test_stage_cleans_up_a_failed_copy(self):
        with tempfile.TemporaryDirectory() as base:
            with self.assertRaises(OSError):
                ogfrun.stage(os.path.join(base, "missing.ogf"), base=base)
            self.assertEqual(os.listdir(base), [])

    def test_staged_copy_must_match_the_confirmed_image(self):
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "a.ogf")
            with open(src, "wb") as f:
                f.write(ogf.build_image(4096, version=5))
            elf = os.path.join(d, "x.elf")
            with open(elf, "wb") as f:
                f.write(b"\x7fELF")
            spawned = []
            la = ogfrun.Launcher(dc_tool=os.path.join(HERE, "fake_ogf_tool.py"), mapper=ogfrun.PlainMapper(),
                                 spawn=lambda argv, cwd: spawned.append(cwd))
            img = ogf.check_file(src)
            with open(src, "wb") as f:                          # replaced after the check
                f.write(ogf.build_image(4096, version=6))
            before = set(os.listdir(tempfile.gettempdir()))
            with self.assertRaises(ogfrun.OgfRunError) as cm:
                la.run("192.168.10.2", src, elf, print, expect=(img.version, img.crc))
            self.assertEqual(cm.exception.code, "changed")
            self.assertEqual(spawned, [])                       # never launched
            self.assertEqual({n for n in set(os.listdir(tempfile.gettempdir())) - before
                              if n.startswith("netgd-ogf-")}, set())

    def test_subst_failures_undo_the_letter(self):
        import subprocess as sp
        calls = []
        old = ogfrun._subst
        exists = os.path.exists

        class R(object):
            returncode = 0
        try:
            ogfrun.os.path.exists = lambda p: False if p.endswith(":\\") and len(p) == 3 else exists(p)

            def ok_but_missing(args):
                calls.append(args)
                return R()
            ogfrun._subst = ok_but_missing
            with self.assertRaises(ogfrun.OgfRunError):
                ogfrun.SubstMapper().map("C:\\x")
            self.assertEqual(calls, [["Z:", "C:\\x"], ["Z:", "/D"]])
            calls[:] = []

            def timeout(args):
                calls.append(args)
                if args[-1] != "/D":
                    raise sp.TimeoutExpired("subst", 15)
                return R()
            ogfrun._subst = timeout
            with self.assertRaises(ogfrun.OgfRunError) as cm:
                ogfrun.SubstMapper().map("C:\\x")
            self.assertEqual(cm.exception.code, "no_drive")
            self.assertEqual(calls, [["Z:", "C:\\x"], ["Z:", "/D"]])
        finally:
            ogfrun._subst = old
            ogfrun.os.path.exists = exists

    def test_run_errors(self):
        la = ogfrun.Launcher(dc_tool=os.path.join(HERE, "nope.exe"), mapper=ogfrun.PlainMapper())
        la.find_dc_tool = lambda: None
        with self.assertRaises(ogfrun.OgfRunError) as cm:
            la.run("192.168.10.2", __file__, __file__, print)
        self.assertEqual(cm.exception.code, "no_dc_tool")
        la = ogfrun.Launcher(dc_tool=os.path.join(HERE, "fake_ogf_tool.py"), mapper=ogfrun.PlainMapper())
        with self.assertRaises(ogfrun.OgfRunError) as cm:
            la.run("192.168.10.2", __file__, os.path.join(HERE, "missing.elf"), print)
        self.assertEqual(cm.exception.code, "no_elf")
        with self.assertRaises(Exception):
            la.run("-x evil", __file__, __file__, print)

    def test_find_elf_env(self):
        old = os.environ.get("NETGD_OGFPUT_ELF")
        try:
            os.environ["NETGD_OGFPUT_ELF"] = __file__
            self.assertEqual(ogfrun.find_ogfput_elf(), __file__)
            os.environ["NETGD_OGFPUT_ELF"] = os.path.join(HERE, "missing.elf")
            self.assertIsNone(ogfrun.find_ogfput_elf())
        finally:
            if old is None:
                os.environ.pop("NETGD_OGFPUT_ELF", None)
            else:
                os.environ["NETGD_OGFPUT_ELF"] = old


if __name__ == "__main__":
    unittest.main()
