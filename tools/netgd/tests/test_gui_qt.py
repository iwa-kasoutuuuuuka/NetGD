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
COL_POS, COL_TITLE = 1, 2         # window.COL_POS / COL_TITLE (window.py imports PySide6)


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
        self.assertEqual(win.sd.topLevelItem(1).text(COL_TITLE), "SAMPLE RACER")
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

    def test_language_switches_without_restart(self):
        from netgd.gui import i18n
        win, ctl, _be, errors = self.make()
        infos = []
        win.info = infos.append
        ctl.connect("192.168.10.2")
        self.assertEqual(win.btn_connect.text(), "接続")
        tip_ja = win.sd.topLevelItem(0).toolTip(0)
        try:
            win.lang_actions["en"].trigger()
            self.assertEqual(i18n.language(), "en")
            self.assertEqual(infos, [])                              # no "restart the app" notice any more
            self.assertEqual(win.settings["language"], "en")
            self.assertEqual(win.btn_connect.text(), "Connect")
            self.assertEqual(win.btn_backup.text(), "Back up to PC")
            self.assertEqual(win.sd.headerItem().text(COL_TITLE), "Game")
            self.assertEqual(win.sd.headerItem().text(COL_POS), "GDmenu #")
            self.assertEqual(win.vmu_files.headerItem().text(2), "Copy protect")
            self.assertEqual(win.menuBar().actions()[0].text(), "File")
            self.assertEqual(win.menuBar().actions()[1].text(), "View")
            self.assertTrue(win.windowTitle().startswith("NetGD Manager"))
            self.assertTrue(win.lbl_status.text().startswith("Connected"))
            self.assertIn("free of", win.lbl_free.text())
            self.assertIn("blocks free", win.slots.item(0).text())
            self.assertIn("Drag & drop", win.lbl_hint.text())
            self.assertEqual(win.lbl_xfer.text(), "Idle")
            self.assertEqual(win.sd.topLevelItem(1).text(COL_TITLE), "SAMPLE RACER")   # tree kept, titles kept
            self.assertTrue(win.lang_actions["en"].isChecked())
            win.set_language("ja")
            self.assertEqual(win.btn_connect.text(), "接続")
            self.assertEqual(win.sd.topLevelItem(0).toolTip(0), tip_ja)
        finally:
            i18n.set_language("ja")
        self.assertEqual(errors, [])
        win.close()

    def test_language_switch_during_transfer(self):
        from netgd.gui import i18n
        from netgd.gui.models import TransferTracker
        win, _ctl, _be, _errors = self.make()
        tracker = TransferTracker("01", model_eta=100)
        tracker.update(50, 100)
        win.transfer_started(tracker)
        try:
            win.set_language("en")
            self.assertIn("left", win.lbl_xfer.text())               # the tracker's label, now in English
            self.assertTrue(win.btn_cancel.isEnabled())             # the running job is untouched
            win.transfer_finished(True, "Done: 01", False)
            win.set_language("ja")
            self.assertEqual(win.lbl_xfer.text(), "Done: 01")        # a result text is not replaced
        finally:
            i18n.set_language("ja")
        win.close()

    def test_theme_switch(self):
        from netgd.gui import theme
        from netgd.gui.models import Settings
        win, ctl, _be, errors = self.make()
        ctl.connect("192.168.10.2")
        try:
            win.theme_actions["dark"].trigger()
            self.assertEqual(theme.current(), "dark")
            self.assertEqual(win.settings["theme"], "dark")
            self.assertEqual(Settings(win.settings.path).load()["theme"], "dark")   # saved at once
            pal = self.app.palette()
            self.assertLess(pal.window().color().lightness(), 100)
            self.assertGreater(pal.text().color().lightness(), 180)
            self.assertEqual(self.app.style().name().lower(), "fusion")
            self.assertIn(theme.COLORS["dark"]["ok"], win.lbl_arm.styleSheet())
            self.assertIn(theme.COLORS["dark"]["muted"], win.lbl_hint.styleSheet())
            from netgd.gui.window import ROLE_ENTRY
            locked = [it for it in win._all_sd_items()
                      if it.data(0, ROLE_ENTRY) is not None and it.data(0, ROLE_ENTRY).protected]
            self.assertTrue(locked)
            self.assertEqual(locked[0].foreground(0).color().name(), theme.COLORS["dark"]["locked"])
            win.set_theme("light")
            self.assertGreater(self.app.palette().window().color().lightness(), 200)
            self.assertIn(theme.COLORS["light"]["ok"], win.lbl_arm.styleSheet())
            self.assertTrue(win.theme_actions["light"].isChecked())
            win.set_theme("system")
            self.assertIn(theme.effective(), ("light", "dark"))
        finally:
            theme.apply("light")
        self.assertEqual(errors, [])
        win.close()

    def test_settings_dialog_has_theme_and_applies_at_once(self):
        from netgd.gui import i18n, theme
        from netgd.gui.window import SettingsDialog
        win, _ctl, _be, _errors = self.make()
        dlg = SettingsDialog(win.settings, win)
        self.assertEqual(dlg.theme.currentData(), "system")
        dlg.theme.setCurrentIndex(theme.THEMES.index("dark"))
        dlg.lang.setCurrentIndex(1)
        dlg.apply()
        self.assertEqual((win.settings["theme"], win.settings["language"]), ("dark", "en"))
        try:
            win._settings = lambda: None
            win._apply_language(win.settings["language"])
            win._apply_theme(win.settings["theme"])
            self.assertEqual(win.btn_start.text(), "Start (dc-tool-ip)")
            self.assertTrue(win.theme_actions["dark"].isChecked())
        finally:
            i18n.set_language("ja")
            theme.apply("light")
        dlg.deleteLater()
        win.close()

    def test_settings_ok_keeps_cli_overrides(self):
        """--lang en --theme dark with ja / system saved: OK without touching the combos keeps both"""
        from netgd.gui import i18n, theme
        from netgd.gui.window import SettingsDialog
        win, _ctl, _be, _errors = self.make()
        try:
            win._apply_language("en")           # what app.main does for --lang en / --theme dark
            win._apply_theme("dark")
            self.assertEqual((win.settings["language"], win.settings["theme"]), ("ja", "system"))
            dlg = SettingsDialog(win.settings, win)
            win._settings_accepted(dlg)         # OK, nothing changed
            self.assertEqual(i18n.language(), "en")
            self.assertEqual(theme.current(), "dark")
            self.assertEqual(win.btn_connect.text(), "Connect")
            dlg.deleteLater()
            dlg = SettingsDialog(win.settings, win)     # now really change the theme only
            dlg.theme.setCurrentIndex(theme.THEMES.index("light"))
            win._settings_accepted(dlg)
            self.assertEqual(theme.current(), "light")
            self.assertEqual(i18n.language(), "en")     # language combo untouched: override kept
            dlg.deleteLater()
        finally:
            i18n.set_language("ja")
            theme.apply("light")
        win.close()


if __name__ == "__main__":
    unittest.main()


@unittest.skipIf(QApplication is None, "PySide6 is not installed")
class SdPositionColumn(unittest.TestCase):
    setUpClass = WindowSmoke.__dict__["setUpClass"]
    make = WindowSmoke.make

    def test_gdmenu_column_marks_skip_and_shift(self):
        from netgd.gui import i18n
        from netgd.gui.window import COL_POS
        win, ctl, be, errors = self.make()
        be._mk("04", None, {})                                  # no image: skipped
        be._mk("06", "SAMPLE DISC", {"disc.cdi": 4096})         # after a skip and a gap: booted as entry 4
        ctl.connect("192.168.10.2")
        rows = {win.sd.topLevelItem(i).text(0): win.sd.topLevelItem(i) for i in range(win.sd.topLevelItemCount())}
        self.assertEqual(rows["01"].text(COL_POS), "1")
        self.assertEqual(rows["03"].text(COL_POS), "3")
        self.assertEqual(rows["04"].text(COL_POS), i18n.tr("sd.pos.skip"))
        self.assertEqual(rows["06"].text(COL_POS), i18n.tr("sd.pos.shift", pos=4, num="06"))
        self.assertTrue(rows["06"].font(COL_POS).bold())
        self.assertIn("4", rows["06"].toolTip(COL_POS))
        self.assertEqual(rows["GDEMU.ini"].text(COL_POS), "")
        i18n.set_language("en")
        try:
            win.retranslate()
            rows = {win.sd.topLevelItem(i).text(0): win.sd.topLevelItem(i) for i in range(win.sd.topLevelItemCount())}
            self.assertEqual(rows["04"].text(COL_POS), "skipped")
            self.assertIn("GDmenu", rows["06"].toolTip(COL_POS))
        finally:
            i18n.set_language("ja")
        # live: deleting the image-less folder moves 06 back to "its" place in the count (entry 4 is still not 6)
        ctl.delete([ctl.tree.find("04")])
        rows = {win.sd.topLevelItem(i).text(0): win.sd.topLevelItem(i) for i in range(win.sd.topLevelItemCount())}
        self.assertNotIn("04", rows)
        self.assertEqual(rows["06"].text(COL_POS), i18n.tr("sd.pos.shift", pos=4, num="06"))
        win.ask_text = lambda prompt, default="": "04"
        ctl.rename(ctl.tree.find("06"))
        rows = {win.sd.topLevelItem(i).text(0): win.sd.topLevelItem(i) for i in range(win.sd.topLevelItemCount())}
        self.assertEqual(rows["04"].text(COL_POS), "4")
        self.assertEqual(errors, [])
        win.close()

    def test_notification_only_when_not_in_front(self):
        win, ctl, be, errors = self.make()
        sent = []
        win._tray_message = lambda ok, title, text: sent.append((ok, title, text)) or True
        win.isActiveWindow = lambda: True
        win.isMinimized = lambda: False
        self.assertFalse(win.notify(True, "t", "x"))
        win.isActiveWindow = lambda: False
        self.assertTrue(win.notify(False, "t", "x"))
        self.assertEqual(sent, [(False, "t", "x")])
        win._tray_hide()                        # no tray yet: nothing to hide, no error
        win.close()

    def test_settings_notify_checkbox(self):
        from netgd.gui.window import SettingsDialog
        win, ctl, be, errors = self.make()
        dlg = SettingsDialog(win.settings, win)
        self.assertTrue(dlg.notify.isChecked())
        dlg.notify.setChecked(False)
        dlg.apply()
        self.assertEqual(win.settings["notify"], "0")
        dlg.close()
        win.close()

    def test_renumber_dialog_end_to_end(self):
        """the real dialog on the --demo backend: close gaps, move a folder, run, the tree shows the new numbers"""
        from netgd.gui import i18n
        from PySide6.QtWidgets import QDialogButtonBox
        from netgd.gui.window import COL_POS, RenumberDialog
        win, ctl, be, errors = self.make()
        be._mk("04", None, {"notes.txt": 5})
        be._mk("07", "SAMPLE DISC", {"disc.cdi": 4096})
        t02 = be._titles["02"]
        ctl.connect("192.168.10.2")
        self.assertTrue(win.btn_renumber.isEnabled())
        seen = {}

        def drive(plan, titles):
            dlg = RenumberDialog(plan, titles, win._colors, win._lock, win)
            dlg._error = dlg.errors.append                      # no modal box in the test
            ok = dlg.bb.button(QDialogButtonBox.Ok)
            self.assertFalse(ok.isEnabled())                    # nothing changes yet
            self.assertEqual(dlg.lbl_summary.text(), i18n.tr("rn.summary.none"))
            self.assertFalse(dlg.btn_up.isEnabled())
            dlg.btn_compact.click()
            texts = {dlg.table.topLevelItem(i).text(0): dlg.table.topLevelItem(i) for i in range(dlg.table.topLevelItemCount())}
            self.assertEqual(texts["07"].text(1), "05")
            self.assertIn(i18n.tr("rn.fixed"), texts["01"].text(1))
            self.assertEqual(texts["07"].text(2), "4")           # GDmenu # before
            self.assertEqual(texts["07"].text(3), "4")           # and after: 04 has no image either way
            self.assertTrue(ok.isEnabled())
            self.assertEqual(dlg.lbl_summary.text(), i18n.tr("rn.summary", n=1))
            self.assertFalse(dlg.select("01"))                  # fixed rows cannot be selected
            self.assertFalse(dlg.btn_up.isEnabled())            # nothing selected
            self.assertFalse(dlg.btn_to.isEnabled())
            self.assertTrue(dlg.select("07"))
            dlg.btn_up.click()                                  # 07 (now 05) <-> 04 (empty)
            texts = {dlg.table.topLevelItem(i).text(0): dlg.table.topLevelItem(i) for i in range(dlg.table.topLevelItemCount())}
            self.assertEqual((texts["07"].text(1), texts["04"].text(1)), ("04", "05"))
            self.assertEqual(dlg.selected(), "07")              # the selection follows the folder
            dlg.ask_number = lambda name, cur: 2
            dlg.btn_to.click()                                  # 07 -> 02: 02 -> 03, 03 -> 04 ripple
            texts = {dlg.table.topLevelItem(i).text(0): dlg.table.topLevelItem(i) for i in range(dlg.table.topLevelItemCount())}
            self.assertEqual([texts[n].text(1) for n in ("02", "03", "07")], ["03", "04", "02"])
            self.assertEqual(texts["07"].text(3), "2")
            i18n.set_language("en")
            try:
                dlg.retranslate()
                self.assertEqual(dlg.btn_compact.text(), "Close gaps")
                self.assertEqual(dlg.table.headerItem().text(2), "GDmenu # before")
            finally:
                i18n.set_language("ja")
                dlg.retranslate()
            self.assertEqual(dlg.errors, [])
            seen["rows"] = len(plan.rows())
            dlg.accept()
            return True

        win.renumber_dialog = drive
        win.btn_renumber.click()
        self.assertEqual(errors, [])
        rows = {win.sd.topLevelItem(i).text(0): win.sd.topLevelItem(i) for i in range(win.sd.topLevelItemCount())}
        self.assertEqual(rows["02"].text(2), "SAMPLE DISC")
        self.assertEqual(rows["02"].text(COL_POS), "2")
        self.assertEqual(rows["03"].text(2), t02)                 # the old 02 moved up by one
        self.assertNotIn("07", rows)
        self.assertEqual(seen["rows"], 5)
        win.close()

    def test_choose_box_returns_key(self):
        from PySide6.QtCore import QTimer
        from PySide6.QtWidgets import QMessageBox
        win, ctl, be, errors = self.make()

        def click():
            box = next(w for w in QApplication.topLevelWidgets() if isinstance(w, QMessageBox) and w.isVisible())
            btn = next(b_ for b_ in box.buttons() if b_.text() == "B")
            btn.click()
        QTimer.singleShot(50, click)
        self.assertEqual(win.choose("t", "x", [("a", "A"), ("b", "B")]), "b")
        win.close()
