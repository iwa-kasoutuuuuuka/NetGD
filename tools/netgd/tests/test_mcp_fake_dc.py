"""The NetGD MCP tools end to end through the real adapter (netgd/mcp/core_adapter.py -> netgd.client / ops) against
tests/fake_dc.py (a fake netgd-mgr over HTTP on 127.0.0.1).  No MCP SDK needed: the tool functions are called
directly.  Run (in tools/netgd):  py -3 -m unittest tests.test_mcp_fake_dc -v"""

import os
import shutil
import sys
import tempfile
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)

from fake_dc import FakeDC  # noqa: E402
from netgd import vmufs  # noqa: E402
from netgd.client import NetgdClient  # noqa: E402
from netgd.mcp.core_adapter import CoreBackend  # noqa: E402
from netgd.mcp.paths import PcRoots  # noqa: E402
from netgd.mcp.tools import NetgdTools, ToolError  # noqa: E402

SECTOR = 2352


class Base(unittest.TestCase):
    dc_kw = {}

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="netgd-mcp-dc-")
        self.root = os.path.join(self.tmp, "root")
        os.makedirs(self.root)
        self.dc = FakeDC(**dict({"mounted": "/05"}, **self.dc_kw)).start()
        c = NetgdClient(self.dc.host, self.dc.port, timeout=10, retries=1)
        c.poll_s = c.backoff_s = 0.02
        self.backend = CoreBackend(host=self.dc.host, port=self.dc.port, client=c)
        self.t = NetgdTools(self.backend, PcRoots([self.root]), approval_wait_s=1.0, tick_s=0.05)

    def tearDown(self):
        try:
            if self.dc.waiting:
                self.dc.press_b()
        finally:
            for j in self.t.jobs.all():
                j.wait(10)
            self.dc.stop()
            shutil.rmtree(self.tmp, ignore_errors=True)

    def pc(self, name, data=None):
        p = os.path.join(self.root, name)
        if data is not None:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(data)
        return p

    def assertCode(self, code, fn, *a, **kw):
        with self.assertRaises(ToolError) as cm:
            fn(*a, **kw)
        self.assertEqual(cm.exception.code, code, str(cm.exception))
        return cm.exception


class TestStatusAndSd(Base):
    def test_status(self):
        st = self.t.netgd_status()
        self.assertTrue(st["connected"])
        self.assertEqual(st["app"], "netgd-mgr")
        self.assertIn("/01", st["guard"]["protected"])

    def test_status_when_dc_is_off(self):
        self.dc.stop()
        st = self.t.netgd_status()
        self.assertFalse(st["connected"])
        self.dc = FakeDC().start()   # for tearDown

    def test_list_stat_statfs(self):
        names = [e["name"] for e in self.t.sd_list("/")["entries"]]
        self.assertIn("01", names)
        self.assertEqual(self.t.sd_stat("/GDEMU.INI")["type"], "file")
        self.assertFalse(self.t.sd_stat("/nothing")["exists"])
        self.assertIn("free_bytes", self.t.sd_statfs())

    def test_mkdir_put_get_verify(self):
        self.t.sd_mkdir("/saves")
        data = os.urandom(300000)
        src = self.pc("blob.bin", data)
        prev = self.t.sd_put(src, "/saves/blob.bin")
        self.assertTrue(prev["dry_run"])
        self.assertFalse(self.dc.exists("/saves/blob.bin"))
        r = self.t.sd_put(src, "/saves/blob.bin", confirm=True, expect=prev["expect"])
        self.assertEqual(r["status"], "done")
        self.assertEqual(self.dc.read("/saves/blob.bin"), data)
        out = self.pc("back.bin")
        self.assertEqual(self.t.sd_get("/saves/blob.bin", out)["status"], "done")
        with open(out, "rb") as f:
            self.assertEqual(f.read(), data)
        v = self.t.sd_verify("/saves/blob.bin", src)
        self.assertTrue(v["result"]["ok"])
        self.dc.corrupt("/saves/blob.bin")
        self.assertFalse(self.t.sd_verify("/saves/blob.bin", src)["result"]["ok"])

    def test_guard_before_sending(self):
        n = len(self.dc.requests)
        self.assertCode("protected", self.t.sd_mkdir, "/01/x")
        self.assertCode("protected", self.t.sd_mkdir, "/05/x")               # mounted (from /api/info guard)
        self.assertCode("readonly", self.t.sd_put, self.pc("g.ini", b"x"), "/GDEMU.INI", overwrite=True)
        self.assertFalse(any(m != "GET" for m, _ in self.dc.requests[n:]))

    def test_rename_and_delete(self):
        self.dc.add_file("/07/disc.gdi", b"gdi")
        self.dc.add_file("/07/track01.bin", b"t" * SECTOR)
        r = self.t.sd_rename("/07", "/08")
        r = self.t.sd_rename("/07", "/08", confirm=True, expect=r["expect"])
        self.assertEqual(r["status"], "done")
        self.assertTrue(self.dc.exists("/08/disc.gdi"))
        r = self.t.sd_delete("/08", recursive=True)
        self.assertEqual(r["will_delete"], ["/08", "/08/disc.gdi", "/08/track01.bin"])
        self.dc.add_file("/08/late.bin", b"x")
        self.assertCode("expect_mismatch", self.t.sd_delete, "/08", recursive=True, confirm=True, expect=r["expect"])
        self.assertTrue(self.dc.exists("/08/late.bin"))
        r = self.t.sd_delete("/08", recursive=True)
        self.assertEqual(self.t.sd_delete("/08", recursive=True, confirm=True, expect=r["expect"])["status"], "done")
        self.assertFalse(self.dc.exists("/08"))

    def test_big_delete_waits_for_a(self):
        self.dc.approval = "manual"
        for i in range(70):
            self.dc.add_file("/09/f%02d.bin" % i, b"")
        r = self.t.sd_delete("/09", recursive=True)
        self.assertIn("approval", r)
        p = self.t.sd_delete("/09", recursive=True, confirm=True, expect=r["expect"])
        self.assertEqual(p["status"], "pending_approval")
        self.assertTrue(self.dc.exists("/09"))
        self.dc.press_a()
        d = self.t.vmu_event_status(p["event_id"], wait_s=10)
        self.assertEqual(d["status"], "done", d)
        self.assertFalse(self.dc.exists("/09"))

    def test_send_image(self):
        gdi = b"1\r\n1 0 4 2352 track01.bin 0\r\n"
        img = self.pc("game/disc.gdi", gdi)
        self.pc("game/track01.bin", os.urandom(SECTOR * 300))
        ticks = []
        r = self.t.sd_send_image(img, slot=6, wait_s=0.0)
        r = self.t.job_status(r["job_id"], wait_s=30, tick=lambda j: ticks.append(j.done_bytes))
        self.assertEqual(r["status"], "done", r)
        self.assertEqual(r["result"]["folder"], "/06")
        self.assertTrue(ticks and ticks[-1] >= SECTOR * 300)
        self.assertTrue(any(n.lower() == "disc.gdi" for n in (e["name"] for e in self.t.sd_list("/06")["entries"])))
        v = self.t.sd_verify("/06")
        self.assertTrue(v["result"]["ok"], v)
        self.assertCode("protected", self.t.sd_send_image, img, slot=5)
        p = self.t.sd_send_image(img, slot=6, mode="overwrite")
        self.assertEqual(p["expect"], ["/06"])

    def test_session_end(self):
        self.t.sd_list("/")
        r = self.t.session_end()
        self.assertEqual(r["session"]["state"], "ended")
        e = self.assertCode("session_ended", self.t.sd_list, "/")
        self.assertIn("session_arm", e.message)
        self.assertEqual(self.t.session_arm()["session"]["state"], "armed")
        self.assertIn("01", [x["name"] for x in self.t.sd_list("/")["entries"]])

    def test_send_image_title_goes_to_name_txt(self):
        """the MCP `name` argument is the menu title (name.txt), not a folder name"""
        img = self.pc("game/disc.gdi", b"1\r\n1 0 4 2352 track01.bin 0\r\n")
        self.pc("game/track01.bin", os.urandom(SECTOR * 4))
        r = self.t.sd_send_image(img, slot=6, name="My Game 2", wait_s=30)
        self.assertEqual(r["status"], "done", r)
        self.assertEqual(self.dc.read("/06/name.txt"), b"My Game 2\n")

    def test_gdi_cannot_pull_files_from_outside_the_roots(self):
        """a .gdi is untrusted text: a track path that leaves NETGD_MCP_ROOTS must not be read or sent"""
        secret = os.path.join(self.tmp, "secret.bin")           # next to the root, not inside it
        with open(secret, "wb") as f:
            f.write(b"S" * (SECTOR * 2))
        self.pc("game/track01.bin", os.urandom(SECTOR * 2))
        n = len(self.dc.requests)
        for ref in ("..\\..\\secret.bin", "../../secret.bin", secret, '"%s"' % secret):
            img = self.pc("game/disc.gdi", ("1\r\n1 0 4 2352 %s 0\r\n" % ref).encode("utf-8"))
            self.assertCode("outside_roots", self.t.sd_send_image, img, slot=7)
        self.assertFalse(any(m != "GET" for m, _ in self.dc.requests[n:]))
        self.assertFalse(self.dc.exists("/07"))

    def test_gdi_swapped_after_the_check_is_caught_by_the_backend(self):
        """the backend checks the files of the plan it really sends (pc_check), not only the first reading"""
        from netgd.mcp.paths import PcRoots as Roots
        img = self.pc("game/disc.gdi", b"1\r\n1 0 4 2352 tracks/track01.bin 0\r\n")
        self.pc("game/tracks/track01.bin", os.urandom(SECTOR * 2))
        self.pc("game/name.txt", b"Title\n")
        # the server may only use game/ itself here, not game/tracks: the first reading is skipped (as if the
        # .gdi had changed after it), so only the backend's check of the plan it sends is left
        t = NetgdTools(self.backend, Roots([os.path.join(self.root, "game", "name.txt"), img]), tick_s=0.05)
        t._image_sources = lambda src: None
        n = len(self.dc.requests)
        e = self.assertCode("outside_roots", t.sd_send_image, img, slot=7, wait_s=30)
        self.assertIn("NETGD_MCP_ROOTS", e.message)
        self.assertIn("track01.bin", e.message)
        self.assertFalse(any(m != "GET" for m, _ in self.dc.requests[n:]))
        self.assertFalse(self.dc.exists("/07"))
        # and netgd-send itself refuses a .gdi whose track climbs out of the image's folder
        img = self.pc("game/disc.gdi", b"1\r\n1 0 4 2352 ..\\..\\secret.bin 0\r\n")
        with open(os.path.join(self.tmp, "secret.bin"), "wb") as f:
            f.write(b"S" * (SECTOR * 2))
        self.t._image_sources = lambda src: None
        self.assertCode("bad_image", self.t.sd_send_image, img, slot=7, wait_s=30)
        self.assertFalse(self.dc.exists("/07"))


class TestInstallMgrAndCue(Base):
    """sd_install_mgr and a .cue through sd_send_image, end to end (LOG R228)"""

    def test_install_mgr_preview_confirm_a(self):
        from test_install_mgr import make_cdi
        self.dc.approval = "manual"
        cdi = self.pc("mgr/netgd-mgr.cdi", make_cdi("NETGD MANAGER"))
        p = self.t.sd_install_mgr(cdi)
        self.assertEqual(p["expect"], ["/02"])
        self.assertFalse(self.dc.exists("/02"))
        r = self.t.sd_install_mgr(cdi, slot=p["slot"], confirm=True, expect=p["expect"], wait_s=1)
        self.assertEqual(r["status"], "pending_approval", r)
        self.assertEqual(r["approval"]["op"], "sd.selftag")
        self.assertTrue(self.dc.exists("/02/DISC.CDI"))
        self.assertFalse(self.dc.exists("/02/NETGD-MGR.TAG"))
        self.dc.press_a()
        d = self.t.vmu_event_status(r["event_id"], wait_s=10)
        self.assertEqual(d["status"], "done", d)
        self.assertEqual((d["result"]["folder"], d["result"]["tagged"]), ("/02", True))
        self.assertTrue(self.dc.exists("/02/NETGD-MGR.TAG"))

    def test_install_mgr_refused_for_a_game(self):
        from test_install_mgr import make_cdi
        cdi = self.pc("g/game.cdi", make_cdi("SOME GAME"))
        p = self.t.sd_install_mgr(cdi, slot=9)
        e = self.assertCode("not_mgr", self.t.sd_install_mgr, cdi, slot=9, confirm=True, expect=p["expect"])
        self.assertEqual(e.detail.get("why"), "title")
        self.assertFalse(self.dc.exists("/09/NETGD-MGR.TAG"))

    def test_send_cue(self):
        from test_cue import write_set
        cue = write_set(os.path.join(self.root, "redump"))
        r = self.t.sd_send_image(cue, slot=6, wait_s=30)
        self.assertEqual(r["status"], "done", r)
        self.assertEqual(r["result"]["kind"], "cue")
        names = sorted(e["name"] for e in self.t.sd_list("/06")["entries"])
        self.assertIn("DISC.CUE", names)                 # a cue image job (LOG R230)
        self.assertIn("Game (Track 3).bin", names)
        self.assertEqual(self.dc.read("/06/name.txt"), b"SYNTH GAME\n")

    def test_cue_names_outside_the_roots_are_refused(self):
        from test_cue import write_set
        outside = os.path.join(self.tmp, "outside")
        cue = write_set(outside)
        self.assertCode("outside_roots", self.t.sd_send_image, cue, slot=7)
        self.assertFalse(self.dc.exists("/07"))

    def test_cue_bin_that_links_outside_the_root_is_refused(self):
        """a .bin inside the root that is a symlink to a file outside it is not read or sent"""
        from test_cue import write_set
        outside = os.path.join(self.tmp, "outside")
        write_set(outside)
        game = os.path.join(self.root, "game")
        cue = write_set(game)
        link = os.path.join(game, "Game (Track 3).bin")
        os.remove(link)
        try:
            os.symlink(os.path.join(outside, "Game (Track 3).bin"), link)
        except (OSError, NotImplementedError, AttributeError):
            self.skipTest("cannot create a file symlink here (Windows without the symlink right)")
        n = len(self.dc.requests)
        self.assertCode("outside_roots", self.t.sd_send_image, cue, slot=7)
        self.assertFalse(any(m != "GET" for m, _ in self.dc.requests[n:]))
        self.assertFalse(self.dc.exists("/07"))

    def test_install_mgr_name_txt_outside_the_roots_is_refused(self):
        """install-mgr reads a name.txt next to the CDI: the backend checks it against the roots too"""
        from test_install_mgr import make_cdi
        from netgd.mcp.paths import PcRoots as Roots
        cdi = self.pc("mgr/netgd-mgr.cdi", make_cdi("NETGD MANAGER"))
        self.pc("mgr/name.txt", b"netgd-mgr\n")
        t = NetgdTools(self.backend, Roots([cdi]), approval_wait_s=1.0, tick_s=0.05)    # the CDI only
        p = t.sd_install_mgr(cdi, slot=8)
        n = len(self.dc.requests)
        e = self.assertCode("outside_roots", t.sd_install_mgr, cdi, slot=8, confirm=True, expect=p["expect"])
        self.assertIn("name.txt", e.message)
        self.assertFalse(any(m != "GET" for m, _ in self.dc.requests[n:]))
        self.assertFalse(self.dc.exists("/08"))


class TestVmu(Base):
    def setUp(self):
        Base.setUp(self)
        self.dc.vmu_add("a1", "SONICADV_INT", b"s" * 1024)

    def test_slots_list_backup_pull(self):
        slots = self.t.vmu_slots()["slots"]
        self.assertEqual(slots[0]["slot"], "A1")
        lst = self.t.vmu_list("A1")
        self.assertEqual([f["name"] for f in lst["files"]], ["SONICADV_INT"])
        b = self.t.vmu_backup("A1", self.pc("a1.bin"))
        self.assertEqual(b["etag"], lst["etag"])
        r = self.t.vmu_pull_file("A1", "SONICADV_INT", self.pc("s.dci"))
        self.assertEqual(r["bytes"], 32 + 1024)
        self.assertCode("no_vmu", self.t.vmu_list, "B1")

    def test_delete_with_backup_and_a(self):
        r = self.t.vmu_delete_file("A1", "SONICADV_INT")
        etag = r["expect"]
        self.assertEqual(etag, "%08x" % (zlib.crc32(bytes(self.dc.vmus["a1"])) & 0xFFFFFFFF))
        d = self.t.vmu_delete_file("A1", "SONICADV_INT", confirm=True, expect=etag)
        self.assertEqual(d["status"], "done", d)
        self.assertEqual(self.t.vmu_list("A1")["files"], [])
        saved = os.listdir(os.path.join(self.root, "netgd-vmu-backup"))
        self.assertEqual(len(saved), 1)
        with open(os.path.join(self.root, "netgd-vmu-backup", saved[0]), "rb") as f:
            self.assertEqual("%08x" % (zlib.crc32(f.read()) & 0xFFFFFFFF), etag)

    def test_pending_then_b(self):
        self.dc.approval = "manual"
        r = self.t.vmu_delete_file("A1", "SONICADV_INT")
        p = self.t.vmu_delete_file("A1", "SONICADV_INT", confirm=True, expect=r["expect"])
        self.assertEqual(p["status"], "pending_approval")
        self.assertTrue(p["approval"]["prompt"])
        self.dc.press_b()
        d = self.t.vmu_event_status(p["event_id"], wait_s=10)
        self.assertEqual(d["status"], "denied", d)
        self.assertEqual(len(self.t.vmu_list("A1")["files"]), 1)

    def test_vmu_changed_after_preview(self):
        r = self.t.vmu_delete_file("A1", "SONICADV_INT")
        self.dc.vmu_add("a1", "OTHER", b"o" * 512)
        self.assertCode("etag_mismatch", self.t.vmu_delete_file, "A1", "SONICADV_INT", confirm=True,
                        expect=r["expect"])

    def test_restore_and_push(self):
        before = self.t.vmu_backup("A1", self.pc("a1.bin"))
        blank = bytes(vmufs.blank())
        img = self.pc("blank.bin", blank)
        r = self.t.vmu_restore("A1", img)
        self.assertEqual(r["replaces_files"], ["SONICADV_INT"])
        self.assertEqual(self.t.vmu_restore("A1", img, confirm=True, expect=r["expect"])["status"], "done")
        self.assertEqual(bytes(self.dc.vmus["a1"]), blank)
        r = self.t.vmu_restore("A1", self.pc("a1.bin"))
        self.t.vmu_restore("A1", self.pc("a1.bin"), confirm=True, expect=r["expect"])
        self.assertEqual(self.t.vmu_list("A1")["etag"], before["etag"])
        self.t.vmu_pull_file("A1", "SONICADV_INT", self.pc("s.dci"))
        # an etag read from vmu_list is not a preview: the confirm needs its own dry-run first
        self.assertCode("preview_required", self.t.vmu_restore, "A1", img, confirm=True,
                        expect=self.t.vmu_list("A1")["etag"])
        r = self.t.vmu_restore("A1", img)
        self.t.vmu_restore("A1", img, confirm=True, expect=r["expect"])
        p = self.t.vmu_push_file("A1", self.pc("s.dci"))
        self.assertEqual((p["name"], p["fmt"], p["blocks"]), ("SONICADV_INT", "dci", 2))
        self.assertEqual(self.t.vmu_push_file("A1", self.pc("s.dci"), confirm=True, expect=p["expect"])["status"],
                         "done")
        self.assertEqual([f["name"] for f in self.t.vmu_list("A1")["files"]], ["SONICADV_INT"])


if __name__ == "__main__":
    unittest.main()
