"""`netgd install-mgr` and POST /api/sd/selftag (spec 9.3) against the fake DC: netgd-mgr's own folder gets its
NETGD-MGR.TAG only through this route, only for a folder that holds netgd-mgr alone, and only after the A button."""

import io
import os
import struct
import unittest

from support import DcTest

from netgd import cli, client as cl, launch, msg, ops, vmufs


def ip_bin(title):
    head = bytearray(b" " * 256)
    head[0:16] = b"SEGA SEGAKATANA "
    head[0x10:0x20] = b"SEGA ENTERPRISES"
    head[0x80:0x80 + len(title)] = title.encode("ascii")
    return bytes(head)


def make_cdi(title):
    """a DiscJuggler v3.5 CDI as mkdcdisc lays out a selfboot disc: session 1 one audio track (2352), session 2 one
    data track (Mode 2, 2336 stored bytes: IP.BIN after the 8-byte subheader); the same as netgd-mgr's test_unit.c"""
    f = bytearray(2 * 2352 + 2 * 2336 + 1024)
    pos = 2 * 2352
    f[pos + 8:pos + 8 + 256] = ip_bin(title)
    pos += 2 * 2336
    desc = pos
    f[pos] = 2
    pos += 1
    for s in range(2):
        f[pos + 1] = 1
        pos += 7
        f[pos + 24] = 4
        f[pos + 25:pos + 29] = b"x.ab"
        pos += 25 + 4 + 31
        for off, v in ((2, 0), (6, 2), (16, s), (32, 6000 if s else 0), (36, 2), (56, (2, 1)[s]), (60, (0, 4)[s])):
            struct.pack_into("<I", f, pos + off, v)
        pos += 188
    struct.pack_into("<II", f, pos, 0x80000006, pos + 8 - desc)
    return bytes(f[:pos + 8])


class InstallMgrTest(DcTest):
    dc_kwargs = {"approval": "manual"}

    def setUp(self):
        super(InstallMgrTest, self).setUp()
        self.cdi = self.write("mgr/netgd-mgr.cdi", make_cdi("NETGD MANAGER"))

    def answer(self, a=True, seen=None):
        """an on_approval callback: the button is pressed once the question is on the (fake) Dreamcast screen"""
        def cb(info):
            if seen is not None:
                seen.append(info)
            (self.dc.press_a if a else self.dc.press_b)()
        return cb

    def test_install_sends_and_tags_after_a(self):
        seen = []
        r = ops.install_mgr(self.c, self.cdi, slot=170, on_approval=self.answer(seen=seen))
        self.assertEqual((r["folder"], r["tagged"], r["changed"]), ("/170", True, True))
        self.assertEqual(seen[0]["op"], "sd.selftag")
        self.assertIn("/170", seen[0]["prompt"])
        self.assertLessEqual(len(seen[0]["prompt"]), 100)       # two rows of the DC screen
        self.assertEqual(self.dc.read("/170/NETGD-MGR.TAG"), b"")
        self.assertEqual(self.dc.read("/170/DISC.CDI"), make_cdi("NETGD MANAGER"))
        self.assertEqual(self.dc.read("/170/name.txt"), b"netgd-mgr\n")
        # standalone: guarded from now on
        self.assertEqual(self.c.info()["guard"]["self"], "/170")
        with self.assertRaises(cl.Protected) as e:
            self.c.delete("/170", recursive=True)
        self.assertEqual(e.exception.body["reason"], "self")
        # again: nothing is sent, nothing is asked, nothing changes
        r = ops.install_mgr(self.c, self.cdi, slot=170, on_approval=seen.append)
        self.assertEqual((r["folder"], r["tagged"], r["changed"], r["sent"]), ("/170", True, False, None))
        self.assertEqual(len(seen), 1)

    def test_b_leaves_no_tag(self):
        with self.assertRaises(cl.Denied):
            ops.install_mgr(self.c, self.cdi, slot=170, on_approval=self.answer(a=False))
        self.assertTrue(self.dc.exists("/170/DISC.CDI"))
        self.assertFalse(self.dc.exists("/170/NETGD-MGR.TAG"))
        self.assertIsNone(self.c.info()["guard"]["self"])

    def test_allow_all_does_not_skip_the_question(self):
        self.dc.allow_all = True
        seen = []
        ops.install_mgr(self.c, self.cdi, slot=170, on_approval=self.answer(seen=seen))
        self.assertEqual(len(seen), 1)

    def test_refused_for_anything_but_netgd_mgr(self):
        # a game; a folder with something else beside the CDI; a nested folder; the menu
        ops.send_image(self.c, self.write("g/game.cdi", make_cdi("SOME GAME")), slot=3)
        with self.assertRaises(cl.Conflict) as e:
            self.c.selftag("/03")
        self.assertEqual((e.exception.code, e.exception.body["why"]), ("not_mgr", "title"))
        ops.send_image(self.c, self.cdi, slot=4)
        self.c.write_file("/04/other.bin", b"x", 1)
        with self.assertRaises(cl.Conflict) as e:
            self.c.selftag("/04")
        self.assertEqual((e.exception.body["why"], e.exception.body["name"]), ("extra", "other.bin"))
        with self.assertRaises(cl.BadRequest):
            self.c.selftag("/04/sub")
        with self.assertRaises(cl.Protected):
            self.c.selftag("/01")
        with self.assertRaises(cl.NotFound):
            self.c.selftag("/99")
        self.assertIsNone(self.dc.waiting)                      # none of them reached the DC screen
        # and the plain ways to the tag stay shut
        with self.assertRaises(cl.Protected) as e:
            self.c.write_file("/04/NETGD-MGR.TAG", b"", 0)
        self.assertEqual(e.exception.body["reason"], "tag")

    def test_the_folder_is_checked_again_after_the_a(self):
        ops.send_image(self.c, self.cdi, slot=5)
        j = self.c.request("POST", "/api/sd/selftag", {"path": "/05"}, wait_approval=False)
        self.assertEqual(j["pending"], "approval")
        self.c.write_file("/05/late.bin", b"x", 1)
        self.dc.press_a()
        with self.assertRaises(cl.Conflict):
            self.c.wait_approval(j["approval"])
        self.assertFalse(self.dc.exists("/05/NETGD-MGR.TAG"))

    def test_untag(self):
        ops.install_mgr(self.c, self.cdi, slot=170, on_approval=self.answer())
        r = self.c.selftag("/170", remove=True, on_approval=self.answer())
        self.assertEqual((r["tagged"], r["changed"]), (False, True))
        self.assertFalse(self.dc.exists("/170/NETGD-MGR.TAG"))
        self.assertIsNone(self.c.info()["guard"]["self"])
        self.c.delete("/170", recursive=True)
        self.assertFalse(self.dc.exists("/170"))

    def test_under_dcload_the_tag_is_made_but_nothing_is_guarded_yet(self):
        self.dc.mode = "dcload"
        self.dc.pc_sources = False
        r = ops.install_mgr(self.c, self.cdi, slot=170, on_approval=self.answer())
        self.assertTrue(r["changed"])
        self.assertTrue(self.dc.exists("/170/NETGD-MGR.TAG"))
        self.assertIsNone(self.c.info()["guard"]["self"])


class InstallMgrCliTest(DcTest):
    dc_kwargs = {"approval": "approve"}

    def run_cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q"] + list(args), out=out, err=err,
                        inp=io.StringIO(""))
        msg.set_lang(None)
        return code, out.getvalue(), err.getvalue()

    def test_cli_install_and_untag(self):
        cdi = self.write("mgr/netgd-mgr.cdi", make_cdi("NETGD MANAGER"))
        code, out, err = self.run_cli("install-mgr", cdi, "--slot", "170")
        self.assertEqual(code, 0, out + err)
        self.assertIn("/170", out)
        self.assertIn("NETGD-MGR.TAG", out)
        self.assertIn("A で許可", err)                          # the PC says to look at the Dreamcast
        self.assertTrue(self.dc.exists("/170/NETGD-MGR.TAG"))
        code, out, err = self.run_cli("install-mgr", cdi, "--slot", "170")
        self.assertEqual(code, 0, out + err)
        self.assertIn("何も変えていません", out)
        code, out, err = self.run_cli("install-mgr", "--untag", "/170")
        self.assertEqual(code, 0, out + err)
        self.assertFalse(self.dc.exists("/170/NETGD-MGR.TAG"))
        code, out, err = self.run_cli("install-mgr", "--untag", "/170")
        self.assertIn("ありません", out)

    def test_cli_default_cdi_from_env_and_missing(self):
        cdi = self.write("mgr/netgd-mgr.cdi", make_cdi("NETGD MANAGER"))
        old = os.environ.get("NETGD_MGR_CDI")
        self.addCleanup(lambda: os.environ.pop("NETGD_MGR_CDI", None) if old is None
                        else os.environ.__setitem__("NETGD_MGR_CDI", old))
        os.environ["NETGD_MGR_CDI"] = cdi
        self.assertEqual(launch.find_mgr_cdi(), cdi)
        code, out, err = self.run_cli("install-mgr")
        self.assertEqual(code, 0, out + err)
        self.assertTrue(self.dc.exists("/02/NETGD-MGR.TAG"))    # --slot auto: the first free number
        os.environ["NETGD_MGR_CDI"] = self.path("nope.cdi")
        code, out, err = self.run_cli("install-mgr")
        self.assertEqual(code, 1)
        self.assertIn("netgd-mgr.cdi", err)

    def test_cli_refusal_is_explained(self):
        game = self.write("g/game.cdi", make_cdi("SOME GAME"))
        code, out, err = self.run_cli("install-mgr", game, "--slot", "9")
        self.assertEqual(code, 1)
        self.assertIn("目印", err)
        self.assertFalse(self.dc.exists("/09/NETGD-MGR.TAG"))

    def test_end_without_writes_says_no_reset(self):
        self.run_cli("ls", "/")
        code, out, err = self.run_cli("end")
        self.assertIn("SD には書いていません", out)
        r = self.c.session_arm()
        self.assertFalse(r["session"]["reset_required"])


class VmuCopyCliTest(DcTest):
    """`netgd vmu copy` (the HW test procedure's copy-protected step)"""
    dc_kwargs = {"approval": "approve", "vmus": ("a1", "b1")}

    def run_cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q"] + list(args), out=out, err=err,
                        inp=io.StringIO(""))
        msg.set_lang(None)
        return code, out.getvalue(), err.getvalue()

    def test_copy_and_copy_protected(self):
        self.dc.vmu_add("a1", "FREE", vmufs.make_vms("FREE", b"f" * 10))
        self.dc.vmu_add("a1", "LOCKED", vmufs.make_vms("LOCKED", b"l" * 10), protected=True)
        bdir = self.path("bk")
        before = bytes(self.dc.vmus["b1"])
        code, out, err = self.run_cli("vmu", "copy", "a1", "b1", "LOCKED", "--dir", bdir)
        self.assertEqual(code, 1)
        self.assertIn("コピー禁止", err)
        self.assertEqual(bytes(self.dc.vmus["b1"]), before)     # nothing written, nothing asked
        self.assertEqual(self.dc.appr_seq, 0)
        code, out, err = self.run_cli("vmu", "copy", "a1", "b1", "FREE", "--dir", bdir)
        self.assertEqual(code, 0, out + err)
        self.assertIsNotNone(vmufs.find(self.dc.vmus["b1"], "FREE"))
        self.assertIn("1 個コピー", out)
        code, out, err = self.run_cli("vmu", "copy", "a1", "b1", "--dir", bdir)     # whole VMU: LOCKED is skipped
        self.assertIsNone(vmufs.find(self.dc.vmus["b1"], "LOCKED"))


if __name__ == "__main__":
    unittest.main()
