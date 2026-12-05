"""Smoke test of the Qt window (offscreen).  Skipped when PySide6 is not installed."""

import os
import sys
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

try:
    from PySide6.QtWidgets import QApplication
except ImportError:
    QApplication = None


@unittest.skipIf(QApplication is None, "PySide6 is not installed (py -3 -m pip install PySide6)")
class WindowSmoke(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def make(self, runner=None):
        import tempfile
        from netgd.gui import i18n
        from netgd.gui.controller import Controller, SyncRunner
        from netgd.gui.fake_backend import FakeBackend
        from netgd.gui.models import Settings
        from netgd.gui.window import MainWindow
        i18n.set_language("ja")
        s = Settings(os.path.join(tempfile.mkdtemp(), "gui.json"))
        win = MainWindow(s)
        win.confirm = lambda title, text: True
        win.info = lambda text: None
        errors = []
        win.error = errors.append
        be = FakeBackend()
        ctl = Controller(be, win, runner or SyncRunner(), s)
        win.attach(ctl)
        return win, ctl, be, errors

    def test_connect_fills_tree_and_vmu(self):
        win, ctl, _be, errors = self.make()
        ctl.connect("192.168.10.2")
        self.assertEqual(errors, [])
        self.assertGreaterEqual(win.sd.topLevelItemCount(), 5)
        self.assertEqual(win.sd.topLevelItem(0).text(0), "01")
        self.assertEqual(win.sd.topLevelItem(1).text(1), "CRAZY TAXI")
        self.assertTrue(win.slots.item(0).text().startswith("A1"))
        self.assertEqual(win.vmu_files.topLevelItemCount(), 3)
        self.assertTrue(win.btn_send.isEnabled())
        self.assertFalse(win.btn_start.isEnabled())
        win.close()

    def test_install_mgr_action(self):
        import tempfile
        win, ctl, be, errors = self.make()
        self.assertFalse(win.act_install_mgr.isEnabled())
        ctl.connect("192.168.10.2")
        self.assertTrue(win.act_install_mgr.isEnabled())
        cdi = os.path.join(tempfile.mkdtemp(), "netgd-mgr.cdi")
        with open(cdi, "wb") as f:
            f.write(b"c" * 1000)
        win.ask_text = lambda prompt, default="": default
        ctl.install_mgr(cdi)
        self.assertEqual(errors, [])
        self.assertEqual(be.calls[-1][:3], ("install_mgr", cdi, "04"))
        self.assertIsNone(win._approval)                 # the "press A" box is gone again
        self.assertEqual(win.progress.value(), 100)
        win.close()

    def test_qt_runner_delivers_on_ui_thread(self):
        from netgd.gui.workers import QtRunner
        runner = QtRunner()
        win, ctl, _be, errors = self.make(runner)
        ctl.connect("192.168.10.2")
        end = time.monotonic() + 5
        while (ctl.busy or win.sd.topLevelItemCount() == 0) and time.monotonic() < end:
            self.app.processEvents()
            time.sleep(0.01)
        self.assertFalse(ctl.busy)
        self.assertGreater(win.sd.topLevelItemCount(), 0)
        self.assertEqual(errors, [])
        runner.wait()
        win.close()


if __name__ == "__main__":
    unittest.main()
