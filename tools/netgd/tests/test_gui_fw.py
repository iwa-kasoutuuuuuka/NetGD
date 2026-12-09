"""File -> Firmware update...: the Qt-free guide (fwmodel), the controller's netgd-mgr hand-off, the adapter's
exit to dcload-ip, and (offscreen, when PySide6 is there) the dialog driving the fake launcher."""

import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from netgd import ogf                                       # noqa: E402
from netgd.gui import i18n                                  # noqa: E402
from netgd.gui import models as m                           # noqa: E402
from netgd.gui.controller import Controller                 # noqa: E402
from netgd.gui.fake_backend import FakeBackend, FakeOgfLauncher   # noqa: E402
from netgd.gui.fwmodel import FwGuide, check_text           # noqa: E402

from test_gui_models import FakeView                        # noqa: E402

try:
    from PySide6.QtWidgets import QApplication
except ImportError:
    QApplication = None


def play(scenario="ok", pad="A"):
    la = FakeOgfLauncher(scenario=scenario, pad=pad, pad_delay=0)
    g = FwGuide()
    g.start()
    phases = []
    for ln in la.script():
        if ln == "<pad>":
            if pad == "B":
                g.feed("[netgd-ogfput] not applied: the card holds the new file; the next power-on installs it")
                break
            continue
        if ln.startswith("<exit "):
            g.process_ended(int(ln[6:-1]))
            break
        g.feed(ln)
        if not phases or phases[-1] != g.phase:
            phases.append(g.phase)
    return g, phases


class Guide(unittest.TestCase):
    def setUp(self):
        i18n.set_language("ja")

    def test_ok_walks_every_step(self):
        g, phases = play()
        self.assertEqual(phases, ["uploading", "checking", "writing", "confirm", "applying", "done"])
        self.assertEqual((g.result, g.event, g.step), ("ok", "installed", 4))
        self.assertIn("完了", g.message())
        self.assertTrue(g.exit_hint())
        self.assertTrue(g.can_close())

    def test_texts_follow_the_language(self):
        g = FwGuide()
        g.start()
        g.feed("[netgd-ogfput] Writing NETGD.OGF on the card (header last). Do not power off.")
        g.feed("[netgd-ogfput] writing 16 / 223")
        self.assertIn("電源を切らない", g.message())
        self.assertEqual(g.percent(), 7)
        self.assertFalse(g.can_close())
        i18n.set_language("en")
        try:
            self.assertIn("Do not power off", g.message())
            self.assertEqual(g.progress_text(), "Writing (sectors) 16 / 223")
        finally:
            i18n.set_language("ja")

    def test_confirm_phase_asks_for_a(self):
        g = FwGuide()
        g.start()
        for ln in ("Drive: NetGD (x), OGDM 1, features 0x10", "Writing NETGD.OGF on the card (header last). Do not power off.",
                   "Written and verified by the drive (224 sectors).", "Hold A or START to install now (the drive restarts)."):
            g.feed("[netgd-ogfput] " + ln)
        self.assertEqual(g.phase, "confirm")
        self.assertIn("A", g.message())
        self.assertTrue(g.can_close())                       # the card file is complete: after a warning
        self.assertEqual(g.close_warning(), "fw.close.confirm_phase")
        self.assertEqual((g.percent(), g.progress_text()), (100, ""))      # the write is complete

    def test_refused_drive_says_why(self):
        g, _p = play("not_netgd")
        self.assertEqual((g.result, g.event), ("failed", "nothing_written"))
        self.assertIn("not NetGD", g.message())
        self.assertFalse(g.wrote)

    def test_no_dcload(self):
        g, _p = play("no_dcload")
        self.assertEqual((g.result, g.event), ("failed", "exited"))
        self.assertIn("DCLOAD-IP", g.message())

    def test_lost_during_write_is_a_warning(self):
        g, _p = play("lost")
        self.assertEqual((g.result, g.event), ("warn", "lost"))

    def test_b_is_not_now(self):
        g, _p = play(pad="B")
        self.assertEqual((g.result, g.event), ("neutral", "not_applied"))

    def test_error_without_result_line(self):
        g = FwGuide()
        g.start()
        g.feed("[netgd-ogfput] Drive: NetGD (x), OGDM 1, features 0x10")
        g.feed("[netgd-ogfput] the drive found something odd")
        g.feed("[netgd-ogfput] Press START to exit.")
        self.assertEqual((g.result, g.event), ("failed", "failed"))
        self.assertIn("something odd", g.message())

    def test_note_and_check_text(self):
        g = FwGuide("fw.end_session.reset")
        self.assertIn("リセット", g.message())
        d = tempfile.mkdtemp()
        try:
            p = os.path.join(d, "x.ogf")
            with open(p, "wb") as f:
                f.write(ogf.build_image(version=3))
            img, text = check_text(p)
            self.assertEqual(img.version, 3)
            self.assertIn("バージョン 3", text)
            img, text = check_text(p, card_size=1024)
            self.assertEqual(img.card_size_mismatch, 1024)          # a warning: the listing may be old
            self.assertIn("注意", text)
            with open(p, "wb") as f:
                f.write(b"not a firmware image" * 40)
            self.assertIsNone(check_text(p)[0])
            self.assertIsNone(check_text(os.path.join(d, "missing.ogf"))[0])
        finally:
            shutil.rmtree(d, ignore_errors=True)


class ControllerHandOff(unittest.TestCase):
    def setUp(self):
        i18n.set_language("ja")
        self.be = FakeBackend()
        self.view = FakeView()
        self.ctl = Controller(self.be, self.view, settings=m.Settings(os.devnull))

    def test_not_connected_opens_at_once(self):
        got = []
        self.assertTrue(self.ctl.fw_prepare(got.append))
        self.assertEqual(got, [None])
        self.assertNotIn(("exit_to_dcload",), self.be.calls)

    def test_connected_asks_and_ends_netgd_mgr(self):
        self.ctl.connect("192.168.10.2")
        got = []
        self.view.confirms = [False]
        self.assertFalse(self.ctl.fw_prepare(got.append))
        self.assertEqual(got, [])
        self.assertTrue(self.ctl.state.connected)
        self.assertTrue(self.ctl.fw_prepare(got.append))
        self.assertEqual(got, ["fw.end_session.dcload"])
        self.assertIn(("exit_to_dcload",), self.be.calls)
        self.assertFalse(self.ctl.state.connected)
        self.assertIsNone(self.ctl.tree)

    def test_card_size_from_listing(self):
        self.assertIsNone(self.ctl.fw_card_size())
        self.be._files["NETGD.OGF"] = 114688
        self.ctl.connect("192.168.10.2")
        self.assertEqual(self.ctl.fw_card_size(), 114688)


class AdapterExit(unittest.TestCase):
    def test_session_end_with_exit(self):
        from netgd.gui.adapter import CoreBackend

        class C(object):
            def __init__(self):
                self.calls = []

            def session_end(self, **kw):
                self.calls.append(kw)
                return {"reset_required": True}

        be = CoreBackend("192.168.10.2")
        c = be.client = C()
        self.assertTrue(be.exit_to_dcload())
        self.assertEqual(c.calls, [{"abort": True, "exit": True}])
        self.assertIsNone(be.client)
        self.assertFalse(be.exit_to_dcload())           # not connected: nothing to end
        from netgd import ogfrun
        self.assertIsInstance(be.fw_launcher(), ogfrun.Launcher)


@unittest.skipIf(QApplication is None, "PySide6 is not installed")
class Dialog(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        i18n.set_language("ja")
        self.tmp = tempfile.mkdtemp(prefix="netgd-fw-")
        self.ogf = os.path.join(self.tmp, "NETGD_v2.ogf")
        with open(self.ogf, "wb") as f:
            f.write(ogf.build_image(version=2))
        self.settings = m.Settings(os.path.join(self.tmp, "gui.json"))

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def make(self, la, answers=None):
        from netgd.gui.fw_dialog import FirmwareDialog
        answers = list(answers or [])
        asked = []

        def ask(title, text):
            asked.append(text)
            return answers.pop(0) if answers else True
        dlg = FirmwareDialog(la, self.settings, "192.168.10.2", None, None, ask=ask)
        dlg.notify = asked.append
        dlg.set_file(self.ogf)
        return dlg, asked

    def test_full_run(self):
        la = FakeOgfLauncher(pad="A", pad_delay=0)
        dlg, asked = self.make(la)
        self.assertIsNotNone(dlg.image)
        self.assertTrue(dlg.btn_start.isEnabled())
        self.assertTrue(dlg.start())
        self.assertIn("バージョン 2", asked[0])
        dlg.drain()
        self.assertEqual(dlg.guide.result, "ok")
        self.assertIn("Installed:", dlg.log.toPlainText())
        self.assertEqual(dlg.prog.value(), 100)
        self.assertEqual(la.runs[0][1], self.ogf)
        self.assertEqual(self.settings["fw_ogf"], self.ogf)
        self.assertTrue(dlg.btn_close.isEnabled())
        dlg.close()

    def test_fits_a_small_screen(self):
        # the window never grows past the screen's free area; the contents scroll and the buttons stay inside
        la = FakeOgfLauncher(pad="A", pad_delay=0)
        dlg, _asked = self.make(la)
        dlg.show()
        QApplication.processEvents()
        avail = dlg.screen().availableGeometry()
        fg = dlg.frameGeometry()
        self.assertLessEqual(fg.height(), avail.height())
        self.assertLessEqual(fg.width(), avail.width())
        self.assertTrue(avail.contains(fg.topLeft()))
        self.assertLessEqual(dlg.minimumSizeHint().height(), avail.height())
        # made smaller than its contents: the body scrolls and the buttons stay inside the window
        small = max(dlg.minimumSizeHint().height(), 250)
        self.assertLess(small, dlg.scroll.widget().sizeHint().height())
        dlg.resize(dlg.width(), small)
        QApplication.processEvents()
        self.assertEqual(dlg.height(), small)
        self.assertGreater(dlg.scroll.verticalScrollBar().maximum(), 0)
        for b in (dlg.btn_start, dlg.btn_stop, dlg.btn_close):
            self.assertTrue(b.isVisible())
            r = b.geometry()
            r.moveTopLeft(b.mapTo(dlg, b.rect().topLeft()))
            self.assertTrue(dlg.rect().contains(r))
        dlg.close()

    def test_bad_file_cannot_start(self):
        with open(self.ogf, "wb") as f:
            f.write(b"garbage" * 100)
        dlg, _a = self.make(FakeOgfLauncher())
        self.assertIsNone(dlg.image)
        self.assertFalse(dlg.btn_start.isEnabled())
        self.assertFalse(dlg.start())
        self.assertIn("使えません", dlg.info.text())
        dlg.close()

    def test_stale_dc_tool_is_stopped_on_yes_only(self):
        la = FakeOgfLauncher(pad_delay=0)
        la.stale_pids = [4242]
        dlg, asked = self.make(la, [True, False])
        self.assertFalse(dlg.start())
        self.assertIn("4242", asked[-1])
        self.assertEqual(la.stopped, [])
        self.assertEqual(la.runs, [])
        dlg2, _a = self.make(la, [True, True])
        self.assertTrue(dlg2.start())
        self.assertEqual(la.stopped, [4242])
        dlg2.drain()
        dlg.close()
        dlg2.close()

    def _to_confirm(self, answers):
        la = FakeOgfLauncher(pad=None)          # waits for the pad
        dlg, asked = self.make(la, answers)
        dlg.start()
        import time
        end = time.monotonic() + 5
        while dlg.guide.phase != "confirm" and time.monotonic() < end:
            time.sleep(0.01)
            dlg._tick()
        self.assertEqual(dlg.guide.phase, "confirm")
        return la, dlg, asked

    def test_close_in_confirm_needs_the_warning(self):
        la, dlg, asked = self._to_confirm([True, False])     # start: yes; close warning: no
        self.assertTrue(dlg.btn_close.isEnabled())
        dlg.reject()
        self.assertTrue(dlg.run.running)                     # the user said no: not stopped
        self.assertEqual(asked[-1], i18n.tr("fw.close.confirm_phase"))
        la.press("A")
        dlg.drain()
        self.assertEqual(dlg.guide.result, "ok")
        dlg.close()

    def test_stop_in_confirm_after_yes(self):
        la, dlg, asked = self._to_confirm([True, True])
        dlg.stop()
        self.assertEqual(asked[-1], i18n.tr("fw.close.confirm_phase"))
        dlg.drain()
        self.assertFalse(dlg.run.running)
        dlg.close()

    def test_close_refused_while_writing_even_before_the_tick(self):
        la = FakeOgfLauncher(pad=None, delay=0.05)          # ~15 writing lines follow: well inside the write
        dlg, asked = self.make(la)
        dlg.timer.stop()                                     # no ticks: lines wait in the queue
        dlg.start()
        import time
        end = time.monotonic() + 5
        while not any("Do not power off" in x for x in list(dlg._lines)) and time.monotonic() < end:
            time.sleep(0.01)
        self.assertEqual(dlg.guide.phase, "uploading")       # the guide has not seen it yet
        self.assertFalse(dlg._may_close())                   # drained first: now it knows it is writing
        self.assertIn(i18n.tr("fw.close.busy"), asked)
        self.assertTrue(dlg.run.running)
        la.delay = 0
        la.press("A")
        dlg.drain()
        dlg.close()

    def test_nothing_is_stopped_when_the_elf_is_missing(self):
        la = FakeOgfLauncher(scenario="no_elf")
        la.stale_pids = [77]
        dlg, asked = self.make(la)
        self.assertFalse(dlg.start())
        self.assertEqual(la.stopped, [])                     # the stale dc-tool-ip is left alone
        self.assertEqual(asked, [])                          # not even asked
        self.assertIn("netgd-ogfput.elf", dlg.say.text())
        dlg.close()

    def test_file_replaced_after_the_check(self):
        la = FakeOgfLauncher(pad_delay=0)
        dlg, asked = self.make(la)

        def ask(title, text):                                # replaced while the confirm box is open
            with open(self.ogf, "wb") as f:
                f.write(ogf.build_image(version=9))
            return True
        dlg.ask = ask
        self.assertFalse(dlg.start())
        self.assertEqual(la.runs, [])
        self.assertIn(i18n.tr("fw.err.changed", detail="")[:10], dlg.say.text())
        dlg.close()

    def test_retranslate(self):
        dlg, _a = self.make(FakeOgfLauncher())
        i18n.set_language("en")
        try:
            dlg.retranslate()
            self.assertEqual(dlg.btn_start.text(), "Start")
            self.assertIn("version 2", dlg.info.text())
        finally:
            i18n.set_language("ja")
        dlg.close()

    def test_window_menu_entry(self):
        from netgd.gui.window import MainWindow
        win = MainWindow(self.settings)
        win.confirm = lambda t, x: True
        be = FakeBackend()
        from netgd.gui.controller import SyncRunner
        ctl = Controller(be, win, SyncRunner(), self.settings)
        win.attach(ctl)
        ctl.connect("192.168.10.2")
        opened = []
        win.open_fw_dialog = lambda card=None, note=None, modal=True: opened.append((card, note))
        win._fw_update()
        self.assertEqual(opened, [(None, "fw.end_session.dcload")])
        self.assertFalse(ctl.state.connected)
        self.assertEqual(win.act_fw.text(), "ファームウェア更新...")
        win.set_language("en")
        self.assertEqual(win.act_fw.text(), "Firmware update...")
        win.set_language("ja")
        win.close()


if __name__ == "__main__":
    unittest.main()
