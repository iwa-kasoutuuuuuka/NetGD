"""adapter.CoreBackend: error mapping and the JSON -> GUI types translation, with a stub client that answers like
docs/design/netgd-manager.md; plus an end-to-end run against tests/fake_dc.py when it is there.

Run from tools/netgd:  py -3 -m unittest discover -s tests -p "test_gui*.py"
"""

import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd import client as cl                          # noqa: E402
from netgd.gui import adapter                           # noqa: E402
from netgd.gui import backend as b                      # noqa: E402


def err(cls, code, status, **body):
    return cls("x", status, code, dict(body, error=code))


class StubClient(object):
    """the subset of NetgdClient the adapter uses, answering with the spec's JSON shapes"""

    def __init__(self):
        self.calls = []
        self.fail = {}
        self.tree = {
            "/": [{"name": "01", "type": "dir", "protected": True, "class": "complete"},
                  {"name": "02", "type": "dir", "protected": False, "class": "complete"},
                  {"name": "05", "type": "dir", "protected": False, "class": "partial"},
                  {"name": "GDEMU.INI", "type": "file", "size": 120, "protected": True}],
            "/01": [{"name": "disc.gdi", "type": "file", "size": 90, "protected": True}],
            "/02": [{"name": "disc.gdi", "type": "file", "size": 92, "protected": False},
                    {"name": "name.txt", "type": "file", "size": 11, "protected": False}],
            "/05": [{"name": "NETGD.CKP", "type": "file", "size": 512, "protected": False}],
        }
        self.vmu = bytes(128 * 1024)

    def _hit(self, name, *a, **kw):
        self.calls.append((name,) + a)
        if name in self.fail:
            raise self.fail[name]

    def info(self):
        self._hit("info")
        return {"app": "netgd-mgr", "version": "0.1.0", "mode": "dcload",
                "firmware": {"fwstr": "NetGD b7v14"}, "session": {"state": "idle"}, "busy": "j1"}

    def ls(self, path="/", classify=False):
        self._hit("ls", path)
        return self.tree[path]

    def statfs(self, exact=False):
        return {"free_bytes": 1000, "total_bytes": 5000}

    def read_range(self, path, offset, length):
        self._hit("read_range", path)
        return b"CRAZY TAXI\n", 11

    def stat(self, path):
        for parent, ents in self.tree.items():
            for e in ents:
                if (parent.rstrip("/") + "/" + e["name"]) == path:
                    return dict(e, path=path)
        if path in self.tree:
            return {"type": "dir", "path": path}
        raise err(cl.NotFound, "not_found", 404)

    def rename(self, src, dst, **kw):
        self._hit("rename", src, dst)

    def delete(self, path, recursive=False, force=False, on_approval=None):
        self._hit("delete", path, recursive)
        if on_approval and path == "/02":
            on_approval({"pending": "approval", "prompt": "Delete /02 (70 files)?"})

    def mkdir(self, path, parents=False):
        self._hit("mkdir", path)

    def get_file(self, path, local, progress=None):
        self._hit("get_file", path)
        with open(local, "wb") as f:
            f.write(b"z" * 10)
        if progress:
            progress(10, 10)

    def cancel_job(self, job):
        self._hit("cancel_job", job)

    def vmu_slots(self):
        return [{"slot": "a1", "present": True, "readable": True, "free": 180},
                {"slot": "b1", "present": False}]

    def vmu_list(self, slot):
        return {"slot": slot, "free": 180, "files": [
            {"name": "SONICADV_INT", "blocks": 10, "protected": False, "type": "data", "desc": "SONIC ADVENTURE"},
            {"name": "CHAO", "blocks": 128, "protected": True, "type": "game"}]}

    def vmu_image(self, slot):
        self._hit("vmu_image", slot)
        return self.vmu, "1a2b3c4d"

    def vmu_delete(self, slot, name, etag, on_approval=None):
        self._hit("vmu_delete", slot, name, etag)
        if on_approval:
            on_approval({"prompt": "Delete %s?" % name})
        return {"slot": slot, "name": name}

    def vmu_put_image(self, slot, data, etag, on_approval=None):
        self._hit("vmu_put_image", slot, len(data), etag)
        return {"slot": slot, "etag": "0"}

    def session_end(self, abort=False, exit=False):
        self._hit("session_end", abort)

    def session_arm(self):
        self._hit("session_arm")
        return {"session": {"state": "armed"}}


class MapErrorTest(unittest.TestCase):
    def test_codes(self):
        cases = [
            (err(cl.ConnectError, None, 0), b.NetworkDown),
            (err(cl.Protected, "protected", 403, path="/01", reason="menu"), b.ProtectedError),
            (err(cl.ReadOnly, "readonly", 403, path="/GDEMU.INI"), b.ProtectedError),
            (err(cl.CopyProtected, "copy_protected", 403, names=["CHAO"]), b.ProtectedError),
            (err(cl.RearmNeeded, "rearm_needed", 409, reason="timeout"), b.RearmNeeded),
            (err(cl.SessionEnded, "session_ended", 409), b.RearmNeeded),
            (err(cl.Denied, "denied", 403), b.ApprovalDenied),
            (err(cl.Expired, "expired", 403), b.ApprovalTimeout),
            (cl.ApprovalTimeout("x", 0, "timeout"), b.ApprovalTimeout),
            (err(cl.NotFound, "not_found", 404, path="/09"), b.NotFound),
            (err(cl.NoSpace, "no_space", 507), b.NoSpace),
            (err(cl.Exists, "exists", 409, path="/02"), b.Exists),
            (err(cl.Busy, "busy", 409), b.Busy),
            (cl.JobFailed("x", 0, "timeout"), b.OpTimeout),
            (TimeoutError("t"), b.OpTimeout),
            (err(cl.BadRequest, "bad_path", 400), b.BackendError),
        ]
        for exc, want in cases:
            self.assertIsInstance(adapter.map_error(exc), want, exc)
        self.assertEqual(adapter.map_error(err(cl.Protected, "protected", 403, path="/01")).info["path"], "01")
        e = ValueError("v")
        self.assertIs(adapter.map_error(e), e)


class CoreBackendTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="netgd-gui-ad-")
        self.c = StubClient()
        self.be = adapter.CoreBackend(history_dir=os.path.join(self.tmp, "hist"), client_factory=lambda h: self.c)
        self.st = self.be.connect("192.168.10.2")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_state(self):
        self.assertTrue(self.st.connected)
        self.assertTrue(self.st.armed)                     # idle arms on the first SD request
        self.assertIn("dcload", self.st.app)
        self.assertIn("b7v14", self.st.app)

    def test_not_connected(self):
        be = adapter.CoreBackend(client_factory=lambda h: self.c)
        with self.assertRaises(b.NetworkDown):
            be.list_sd()

    def test_list_sd(self):
        lst = self.be.list_sd()
        names = [e.path for e in lst.root]
        self.assertEqual(names, ["01", "02", "05", "GDEMU.INI"])
        e01, e02, e05, ini = lst.root
        self.assertTrue(e01.protected and ini.protected)
        self.assertEqual(e02.title, "CRAZY TAXI")
        self.assertEqual(e05.title, "(partial)")
        self.assertEqual([c.path for c in e02.children], ["02/disc.gdi", "02/name.txt"])
        self.assertEqual((lst.free, lst.total), (1000, 5000))
        self.assertEqual(self.be.next_free_folder(), "03")

    def test_paths_and_errors(self):
        self.be.rename("02", "07")
        self.assertIn(("rename", "/02", "/07"), self.c.calls)
        self.be.rename("02/disc.gdi", "x.gdi")
        self.assertIn(("rename", "/02/disc.gdi", "/02/x.gdi"), self.c.calls)
        self.c.fail["rename"] = err(cl.Protected, "protected", 403, path="/01", reason="menu")
        with self.assertRaises(b.ProtectedError) as cm:
            self.be.rename("01", "x")
        self.assertEqual(cm.exception.info["path"], "01")

    def test_delete_with_approval(self):
        seen = []
        p = b.Progress(on_waiting=seen.append)
        self.be.delete(["02", "05"], p)
        self.assertIn(("delete", "/02", True), self.c.calls)
        self.assertEqual(seen, ["Delete /02 (70 files)?"])

    def test_download_folder(self):
        out = self.be.download("02", self.tmp)
        self.assertEqual(out, os.path.join(self.tmp, "02"))
        self.assertTrue(os.path.isfile(os.path.join(self.tmp, "02", "name.txt")))
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "02", "name.txt.part")))

    def test_vmu(self):
        slots = self.be.vmu_slots()
        self.assertEqual([s.slot for s in slots], list(b.VMU_SLOTS))
        a1 = slots[0]
        self.assertTrue(a1.present)
        self.assertEqual(a1.free_blocks, 180)
        self.assertEqual([(f.name, f.blocks, f.copy_protect) for f in a1.files],
                         [("SONICADV_INT", 10, False), ("CHAO", 128, True)])
        self.assertFalse(slots[2].present)

    def test_vmu_write_saves_first(self):
        seen = []
        self.be.vmu_delete("A1", "SONICADV_INT", b.Progress(on_waiting=seen.append))
        self.assertIn(("vmu_delete", "a1", "SONICADV_INT", "1a2b3c4d"), self.c.calls)
        kept = [f for _d, _s, fs in os.walk(os.path.join(self.tmp, "hist")) for f in fs]
        self.assertEqual(len(kept), 1)                     # netgd.vmu saved the image before the delete
        self.assertTrue(kept[0].endswith("_a1.bin"))
        self.assertEqual(seen, ["Delete SONICADV_INT?"])

    def test_vmu_backup_restore(self):
        dest = self.be.vmu_backup("A1", os.path.join(self.tmp, "hist"))
        self.assertEqual(os.path.getsize(dest), 128 * 1024)
        self.assertTrue(dest.endswith("_a1.bin"))
        self.be.vmu_restore("A1", dest)
        self.assertIn(("vmu_put_image", "a1", 131072, "1a2b3c4d"), self.c.calls)
        bad = os.path.join(self.tmp, "short.vmu")
        with open(bad, "wb") as f:
            f.write(b"x")
        with self.assertRaises(b.BackendError):
            self.be.vmu_restore("A1", bad)

    def test_session(self):
        self.be.end_session()
        self.assertIn(("session_end", True), self.c.calls)
        self.assertTrue(self.be.rearm().armed)

    def test_cancel_stops_dc_job(self):
        self.be._stop_running_job()
        self.assertIn(("cancel_job", "j1"), self.c.calls)


def _fake_dc():
    here = os.path.dirname(os.path.abspath(__file__))
    if not os.path.isfile(os.path.join(here, "fake_dc.py")):
        return None
    if here not in sys.path:
        sys.path.insert(0, here)
    try:
        import fake_dc
    except Exception:       # noqa: BLE001
        return None
    return fake_dc if hasattr(fake_dc, "FakeDC") else None


@unittest.skipIf(_fake_dc() is None, "tests/fake_dc.py is not there")
class FakeDcEndToEnd(unittest.TestCase):
    """the GUI's controller + CoreBackend over HTTP against the reference fake DC"""

    def setUp(self):
        from netgd.gui import i18n
        from netgd.gui import models as m
        from netgd.gui.controller import Controller
        from test_gui_models import FakeView
        i18n.set_language("ja")
        self.tmp = tempfile.mkdtemp(prefix="netgd-gui-e2e-")
        self.dc = _fake_dc().FakeDC(mode="standalone", mounted="/05").start()
        dc = self.dc
        self.be = adapter.CoreBackend(history_dir=os.path.join(self.tmp, "hist"),
                                      client_factory=lambda h: _fast(cl.NetgdClient(dc.host, dc.port, timeout=10)))
        self.view = FakeView()
        s = m.Settings(os.path.join(self.tmp, "gui.json"))
        s["history_dir"] = os.path.join(self.tmp, "hist")
        s["download_dir"] = os.path.join(self.tmp, "dl")
        self.ctl = Controller(self.be, self.view, settings=s)
        self.assertTrue(self.ctl.connect("127.0.0.1"))
        self.assertEqual(self.view.errors, [])

    def tearDown(self):
        self.dc.stop()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def image(self):
        d = os.path.join(self.tmp, "img")
        os.makedirs(d)
        for i, n in enumerate((1, 2)):
            with open(os.path.join(d, "track%02d.bin" % n), "wb") as f:
                f.write(bytes([i + 1]) * (2352 * 300))
        p = os.path.join(d, "Test Game.gdi")
        with open(p, "w") as f:
            f.write("2\n1 0 4 2352 track01.bin 0\n2 600 4 2352 track02.bin 0\n")
        return p

    def test_tree_and_guards(self):
        t = self.view.tree
        self.assertTrue(t.find("01").protected)
        self.assertTrue(t.find("NETGD.BIT").protected)
        self.view.texts = ["07"]
        self.assertTrue(self.ctl.mkdir())
        self.assertTrue(self.dc.exists("/07"))
        # the DC guard refuses even when the view did not know the folder was protected
        self.view.texts = ["x"]
        self.ctl.rename(b.SdEntry("01", True))
        self.assertIn("保護", self.view.errors[-1])

    def test_send_image_verify_download(self):
        self.assertTrue(self.ctl.drop([self.image()], None))
        self.assertEqual(self.view.errors, [])
        self.assertTrue(self.view.finished[-1][0], self.view.finished)
        folder = self.ctl.tree.find("02")
        self.assertIsNotNone(folder)
        self.assertEqual(folder.title, "Test Game")
        self.ctl.verify(folder)
        self.assertIn("OK", self.view.infos[-1])
        self.ctl.download(self.ctl.tree.find("02/track01.bin"))
        self.assertEqual(os.path.getsize(os.path.join(self.tmp, "dl", "track01.bin")), 2352 * 300)

    def test_rearm_needed(self):
        self.dc.lose_arm("timeout")
        self.view.texts = ["08"]
        self.view.confirms = [True]
        self.ctl.mkdir()
        self.assertEqual(self.view.infos[-1], __import__("netgd.gui.i18n", fromlist=["tr"]).tr("rearm.done"))
        self.view.texts = ["08"]
        self.assertTrue(self.ctl.mkdir())
        self.assertTrue(self.dc.exists("/08"))

    def test_vmu_delete_denied_then_approved(self):
        self.dc.vmu_add("a1", "SAVE1", b"\x01" * 1024)
        self.ctl.refresh_vmu()
        a1 = self.view.vmus[0]
        self.assertEqual([r.name for r in a1.rows], ["SAVE1"])
        self.dc.approval = "deny"
        self.ctl.vmu_delete("A1", a1.rows[0].file)
        self.assertIn("取り消されました", self.view.errors[-1])
        self.assertGreaterEqual(self.view.approvals, 1)
        self.dc.approval = "approve"
        self.ctl.vmu_delete("A1", a1.rows[0].file)
        self.assertEqual(self.view.vmus[0].rows, [])
        self.ctl.vmu_backup("A1")
        self.assertRegex(self.view.infos[-1], r"_a1(_\d+)?\.bin$")

    def test_install_mgr_and_a_refusal(self):
        from test_install_mgr import make_cdi
        cdi = os.path.join(self.tmp, "netgd-mgr.cdi")
        with open(cdi, "wb") as f:
            f.write(make_cdi("NETGD MANAGER"))
        self.view.texts = ["09"]
        self.assertTrue(self.ctl.install_mgr(cdi))
        self.assertEqual(self.view.errors, [])
        self.assertGreaterEqual(self.view.approvals, 1)              # the A-button wait was shown
        self.assertTrue(self.dc.exists("/09/NETGD-MGR.TAG"))
        self.assertEqual(self.view.infos[-1], __import__("netgd.gui.i18n", fromlist=["tr"]).tr(
            "mgr.installed", folder="09"))
        game = os.path.join(self.tmp, "game.cdi")
        with open(game, "wb") as f:
            f.write(make_cdi("SOME GAME"))
        self.ctl.install_mgr(game, "10")
        self.assertIn("netgd-mgr", self.view.errors[-1])
        self.assertFalse(self.dc.exists("/10/NETGD-MGR.TAG"))

    def test_drop_a_cue_set(self):
        from test_cue import write_set
        cue = write_set(os.path.join(self.tmp, "redump"))
        self.assertTrue(self.ctl.drop([cue], None))
        self.assertEqual(self.view.errors, [])
        self.assertTrue(self.view.finished[-1][0], self.view.finished)
        self.assertIsNotNone(self.ctl.tree.find("02/DISC.CUE"))     # a cue image job (LOG R230)
        self.assertIsNotNone(self.ctl.tree.find("02/Game (Track 3).bin"))

    def test_end_session(self):
        self.assertTrue(self.ctl.end_session())
        self.assertIn("リセット", self.view.infos[-1])
        self.assertEqual(self.dc.state, "ended")

    def test_cancel_then_resume_of_an_image_and_of_files(self):
        """Cancel leaves no open job on the DC (Resume is not answered with `busy`); a resumed file send does
        not mistake an old file of the same size for the new one"""
        img = self.image()
        orig = self.view.transfer_progress
        state = {"armed": True}

        def cancel_once(tracker):
            orig(tracker)
            if state["armed"] and tracker.done > 0:
                state["armed"] = False
                self.ctl.cancel()
        self.view.transfer_progress = cancel_once
        self.ctl.drop([img], None)
        ok, _text, resumable = self.view.finished[-1]
        self.assertEqual((ok, resumable), (False, True))
        self.assertFalse([j for j in self.dc.jobs.values() if j.kind == "image" and j.state == "transfer"])
        self.assertTrue(self.ctl.resume())
        self.assertTrue(self.view.finished[-1][0], self.view.finished[-1])
        self.assertTrue(self.be.client.verify("/02")["ok"])
        # plain files: a.bin is done, b.bin is cancelled midway; an old b.bin of the same size is on the card
        a, b_ = os.path.join(self.tmp, "a.bin"), os.path.join(self.tmp, "b.bin")
        for path, fill in ((a, b"A"), (b_, b"B")):
            with open(path, "wb") as f:
                f.write(fill * 600000)
        self.dc.add_file("/07/b.bin", b"x" * 600000)
        self.ctl.refresh_sd()
        state["armed"] = False
        self.view.transfer_progress = orig
        client = self.be.client
        client.range_bytes = client.put_bytes = 65536
        put_range = client._put_range

        def cancel_in_b(path, offset, *a_, **kw):
            if path.endswith("/b.bin") and offset >= 131072 and not state.get("done"):
                state["done"] = True
                self.ctl.cancel()               # seen at the next progress report
            return put_range(path, offset, *a_, **kw)
        client._put_range = cancel_in_b
        self.ctl.drop([a, b_], self.ctl.tree.find("07"))
        self.assertEqual(self.view.finished[-1][0], False)
        self.assertEqual(self.dc.read("/07/a.bin"), b"A" * 600000)
        self.assertEqual(self.dc.read("/07/b.bin"), b"x" * 600000)
        n = len([1 for m_, p in self.dc.requests if m_ == "PUT"])
        self.assertTrue(self.ctl.resume())
        self.assertTrue(self.view.finished[-1][0], self.view.finished[-1])
        self.assertEqual(self.dc.read("/07/b.bin"), b"B" * 600000)
        self.assertEqual(self.dc.read("/07/a.bin"), b"A" * 600000)
        # b.bin alone is at most 10 ranges of 64 KiB; a.bin (10 more) was not sent again
        self.assertLessEqual(len([1 for m_, p in self.dc.requests if m_ == "PUT"]) - n, 10)

    def test_connect_after_end_rearms_and_fills_the_lists(self):
        """connecting while the session is ended: the re-ARM question, then the tree is filled without a Refresh"""
        self.ctl.end_session()
        self.assertIsNone(self.ctl.tree)
        self.view.confirms = [True]
        self.ctl.connect(self.dc.host)
        self.assertIsNotNone(self.ctl.tree)
        self.assertIsNotNone(self.ctl.tree.find("01"))
        self.assertTrue(self.view.conn.can_write)

    def test_dropping_a_file_that_exists_warns_before_replacing(self):
        src = os.path.join(self.tmp, "save.bin")
        with open(src, "wb") as f:
            f.write(b"new")
        self.dc.add_file("/07/SAVE.BIN", b"old")
        self.dc.add_file("/07/other.bin", b"x")
        self.ctl.refresh_sd()
        self.view.confirms = [False]
        self.assertFalse(self.ctl.drop([src], self.ctl.tree.find("07")))
        text = self.view.log[-1][2]
        self.assertIn("上書き", text)
        self.assertIn("save.bin", text)
        self.assertEqual(self.dc.read("/07/SAVE.BIN"), b"old")
        self.view.confirms = [True]
        self.assertTrue(self.ctl.drop([src], self.ctl.tree.find("07/other.bin")))     # dropped on a file: its folder
        self.assertEqual(self.dc.read("/07/SAVE.BIN"), b"new")
        self.ctl.drop([src], None)                                                    # a new folder: nothing to warn
        self.assertNotIn("上書き", self.view.log[-1][2])

    def test_verify_text_follows_the_language(self):
        from netgd.gui import i18n
        self.dc.add_file("/07/a.bin", b"abc")
        self.ctl.refresh_sd()
        self.ctl.verify(self.ctl.tree.find("07/a.bin"))
        self.assertIn("サイズ 3", self.view.infos[-1])
        i18n.set_language("en")
        try:
            self.ctl.verify(self.ctl.tree.find("07/a.bin"))
            self.assertIn("size 3, CRC-32", self.view.infos[-1])
        finally:
            i18n.set_language("ja")


def _fast(c):
    c.poll_s = c.backoff_s = 0.01
    return c


if __name__ == "__main__":
    unittest.main()
