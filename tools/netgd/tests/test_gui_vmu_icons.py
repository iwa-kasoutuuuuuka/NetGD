"""VMU icons in the GUI: the controller's background fetch and ETag cache, CoreBackend.vmu_icons against the
reference fake DC (one image read per changed VMU), and the window's icon column / preview (offscreen).
Synthetic saves only."""

import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from netgd import vmsicon                                   # noqa: E402
from netgd.gui import backend as b                          # noqa: E402
from netgd.gui import i18n                                  # noqa: E402
from netgd.gui import models as m                           # noqa: E402
from netgd.gui.controller import Controller                 # noqa: E402
from netgd.gui.fake_backend import FakeBackend              # noqa: E402

from test_gui_models import FakeView                        # noqa: E402

try:
    from PySide6.QtWidgets import QApplication
except ImportError:
    QApplication = None


class IconView(FakeView):
    def __init__(self):
        FakeView.__init__(self)
        self.icons = []

    def show_vmu_icons(self, slot, infos):
        self.icons.append((slot, None if infos is None else sorted(infos)))


class ControllerIcons(unittest.TestCase):
    def setUp(self):
        i18n.set_language("ja")
        self.be = FakeBackend()
        self.view = IconView()
        self.ctl = Controller(self.be, self.view, settings=m.Settings(os.devnull))

    def fetched(self):
        return [c[1] for c in self.be.calls if c[0] == "vmu_icons"]

    def test_fetch_once_per_etag(self):
        self.ctl.connect("192.168.10.2")
        self.assertEqual(self.fetched(), ["A1", "D1"])          # B1 is empty: nothing to read
        self.assertIn(("A1", ["DEMO_RACE_01", "MINIGAME_X", "SAMPLE_RPG"]), self.view.icons)
        self.assertIn(("A1", None), self.view.icons)            # "being read" first
        self.view.icons = []
        self.ctl.refresh_vmu()
        self.assertEqual(self.fetched(), ["A1", "D1"])          # unchanged ETags: from the cache
        self.assertIn(("A1", ["DEMO_RACE_01", "MINIGAME_X", "SAMPLE_RPG"]), self.view.icons)
        self.ctl.vmu_delete("A1", self.view.vmus[0].rows[0].file)
        self.assertEqual(self.fetched(), ["A1", "D1", "A1"])    # A1 changed: read again, D1 not

    def test_not_while_busy_and_after_titles(self):
        calls = []
        orig = self.be.vmu_icons
        self.be.vmu_icons = lambda slot, etag=None: (calls.append((slot, self.ctl.busy, self.ctl._title_inflight)),
                                                     orig(slot, etag))[1]
        self.ctl.connect("192.168.10.2")
        self.assertTrue(calls)
        self.assertTrue(all(not busy and not title for _s, busy, title in calls))

    def test_backend_without_icons(self):
        def nope(slot, etag=None):
            raise NotImplementedError
        self.be.vmu_icons = nope
        self.ctl.connect("192.168.10.2")
        self.assertEqual(self.view.errors, [])
        self.assertEqual(self.ctl._icon_queue, [])

    def test_read_error_gives_fallback_without_retry_loop(self):
        n = []

        def bad(slot, etag=None):
            n.append(slot)
            raise b.BackendError("vmu_unreadable")
        self.be.vmu_icons = bad
        self.ctl.connect("192.168.10.2")
        self.assertEqual(n, ["A1", "D1"])
        self.assertIn(("A1", []), self.view.icons)
        self.assertEqual(self.view.errors, [])                  # background: no error box
        self.ctl.refresh_vmu()
        self.assertEqual(n, ["A1", "D1"])


class AdapterIcons(unittest.TestCase):
    def setUp(self):
        from fake_dc import FakeDC
        from netgd import client as cl
        from netgd.gui import adapter
        self.dc = FakeDC(mode="standalone").start()
        dc = self.dc
        self.reads = []
        orig = cl.NetgdClient.vmu_image

        def counted(c, slot):
            self.reads.append(slot)
            return orig(c, slot)
        self._orig, cl.NetgdClient.vmu_image = orig, counted
        self.addCleanup(lambda: setattr(cl.NetgdClient, "vmu_image", self._orig))
        dc.vmu_add("a1", "SAVE_ONE", vmsicon.build("SAVE ONE", "テスト", frames=[[1] * 1024, [2] * 1024]))
        dc.vmu_add("a1", "MINI", vmsicon.build("MINI", game=True), game=True)
        self.be = adapter.CoreBackend("127.0.0.1", client_factory=lambda h: cl.NetgdClient(dc.host, dc.port,
                                                                                          timeout=10, retries=0))
        self.be.connect("127.0.0.1")

    def tearDown(self):
        self.dc.stop()

    def test_icons_and_cache(self):
        slots = {s.slot: s for s in self.be.vmu_slots()}
        a1 = slots["A1"]
        self.assertTrue(a1.etag)
        infos = self.be.vmu_icons("A1", a1.etag)
        self.assertEqual(infos["SAVE_ONE"].dc_desc, "テスト")
        self.assertEqual(len(infos["SAVE_ONE"].frames), 2)
        self.assertEqual(infos["MINI"].desc, "MINI")
        self.assertEqual(self.reads, ["a1"])
        self.assertIs(self.be.vmu_icons("A1", a1.etag), infos)    # same ETag: no second read
        self.assertEqual(self.reads, ["a1"])
        self.dc.vmu_add("a1", "SAVE_TWO", vmsicon.build("SAVE TWO"))
        a1 = {s.slot: s for s in self.be.vmu_slots()}["A1"]
        self.assertIn("SAVE_TWO", self.be.vmu_icons("A1", a1.etag))
        self.assertEqual(self.reads, ["a1", "a1"])


@unittest.skipIf(QApplication is None, "PySide6 is not installed")
class WindowIcons(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        from netgd.gui.controller import SyncRunner
        from netgd.gui.window import MainWindow, ROLE_VMS
        i18n.set_language("ja")
        self.ROLE_VMS = ROLE_VMS
        self.tmp = tempfile.mkdtemp(prefix="netgd-vmu-")
        s = m.Settings(os.path.join(self.tmp, "gui.json"))
        self.win = MainWindow(s)
        self.win.error = lambda t: self.fail(t)
        self.be = FakeBackend()
        self.ctl = Controller(self.be, self.win, SyncRunner(), s)
        self.win.attach(self.ctl)
        self.ctl.connect("192.168.10.2")

    def tearDown(self):
        self.win.close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_rows_and_preview(self):
        w = self.win
        self.assertEqual(w.vmu_files.topLevelItemCount(), 3)
        it = w.vmu_files.topLevelItem(1)
        self.assertEqual(it.text(0), "SAMPLE_RPG")
        self.assertEqual(it.text(3), "サンプルRPG")                # from the VMS header (Shift-JIS)
        self.assertFalse(it.icon(0).isNull())
        self.assertTrue(it.data(0, self.ROLE_VMS).has_icon)
        self.assertFalse(w.vmu_files.topLevelItem(2).icon(2).isNull())      # copy protect: the lock
        self.assertIn(i18n.tr("vmu.info.none"), w.vmu_info.text())
        w.vmu_files.setCurrentItem(it)
        self.assertIn("サンプルRPG", w.vmu_info.text())
        self.assertIn("NETGD-DEMO", w.vmu_info.text())
        self.assertIn(i18n.tr("vmu.info.crc.ok"), w.vmu_info.text())
        self.assertIsNotNone(w.vmu_big.pixmap())
        self.assertTrue(w._vmu_anim.isActive())                 # 3 frames: animated while selected
        w._vmu_animate()
        self.assertEqual(w._vmu_frame, 1)
        w.vmu_files.setCurrentItem(w.vmu_files.topLevelItem(0))
        self.assertEqual(w._vmu_frame, 0)

    def test_broken_header_falls_back(self):
        w = self.win
        w.slots.setCurrentRow(6)                                # D1
        it = w.vmu_files.topLevelItem(0)
        self.assertEqual(it.text(0), "BROKEN_SAVE")
        self.assertFalse(it.icon(0).isNull())                   # the drawn "?" icon
        w.vmu_files.setCurrentItem(it)
        self.assertIn(i18n.tr("vmu.info.noheader"), w.vmu_info.text())
        self.assertFalse(w._vmu_anim.isActive())
        w.vmu_files.setCurrentItem(w.vmu_files.topLevelItem(1))     # one frame, speed 0: still
        self.assertFalse(w._vmu_anim.isActive())

    def test_loading_and_selection_kept(self):
        w = self.win
        w.vmu_files.setCurrentItem(w.vmu_files.topLevelItem(1))
        w.show_vmu_icons("A1", None)
        self.assertEqual(w.vmu_files.currentItem().text(0), "SAMPLE_RPG")
        self.assertIn(i18n.tr("vmu.info.loading"), w.vmu_info.text())
        w.show_vmu_icons("A1", self.be.vmu_icons("A1"))
        self.assertIn("サンプルRPG", w.vmu_info.text())

    def test_retranslate(self):
        w = self.win
        w.vmu_files.setCurrentItem(w.vmu_files.topLevelItem(0))
        w.set_language("en")
        try:
            self.assertEqual(w.vmu_files.headerItem().text(3), "Description")
            self.assertIn("VMS description: DEMO RACE", w.vmu_info.text())
            self.assertEqual(w.vmu_files.currentItem().text(0), "DEMO_RACE_01")
        finally:
            w.set_language("ja")

    def test_theme_change_keeps_icons(self):
        from netgd.gui import theme
        w = self.win
        before = theme.current()
        w._apply_theme("dark")
        try:
            self.assertFalse(w.vmu_files.topLevelItem(0).icon(0).isNull())
        finally:
            w._apply_theme(before)


if __name__ == "__main__":
    unittest.main()
