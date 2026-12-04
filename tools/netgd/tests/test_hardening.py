"""Hardening tests: answers of a broken / fake Dreamcast, odd names, the dc-tool-ip launcher's arguments, and the
GUI showing card / VMU strings as plain text.  Run (in tools/netgd):  py -3 -m unittest tests.test_hardening -v"""

import io
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from netgd import cli, client as cl, launch  # noqa: E402

try:
    from PySide6.QtCore import Qt
    from PySide6.QtWidgets import QApplication, QMessageBox
except ImportError:
    QApplication = None

EVIL_NAMES = ("..", ".", "", "..\\..\\x.bin", "a/b", "/abs", "C:x", "a\\b", "x\ny", "x\x00", None, 5, "n" * 300)


def listing_client(entries, total=None):
    c = cl.NetgdClient("127.0.0.1", 9)
    c.request = lambda method, path, query=None, **kw: {"entries": entries,
                                                         "total": len(entries) if total is None else total}
    return c


class ClientAnswers(unittest.TestCase):
    def test_listing_names_that_cannot_be_file_names(self):
        for name in EVIL_NAMES:
            with self.assertRaises(cl.ProtocolError, msg=repr(name)):
                listing_client([{"name": "ok.bin", "type": "file"}, {"name": name, "type": "file"}]).ls("/02")
        with self.assertRaises(cl.ProtocolError):
            listing_client(["not a dict"]).ls("/")
        self.assertEqual(len(listing_client([{"name": "Game (Disc 1).gdi"}, {"name": "日本語.txt"}]).ls("/")), 2)

    def test_endless_listing_stops(self):
        c = listing_client([{"name": "f%03d" % i} for i in range(512)], total=10 ** 9)
        with self.assertRaises(cl.ProtocolError):
            c.ls("/")

    def _range_client(self, body, headers):
        c = cl.NetgdClient("127.0.0.1", 9, retries=0)
        c.backoff_s = 0
        c.raw = lambda *a, **kw: cl.Response(200, headers, body)
        return c

    def test_range_longer_than_asked_or_bad_headers(self):
        with self.assertRaises(cl.ProtocolError):
            self._range_client(b"x" * 100, {}).read_range("/a", 0, 10)
        with self.assertRaises(cl.ProtocolError):
            self._range_client(b"x", {"x-crc32": "zz"}).read_range("/a", 0, 10)
        with self.assertRaises(cl.ProtocolError):
            self._range_client(b"x", {"x-file-size": "big"}).read_range("/a", 0, 10)
        data, size = self._range_client(b"abc", {"x-crc32": "%08X" % cl.crc32(b"abc"), "x-file-size": "3"}) \
            .read_range("/a", 0, 10)
        self.assertEqual((data, size), (b"abc", 3))

    def test_expires_is_bounded(self):
        self.assertEqual(cl._expires(None), 60.0)
        self.assertEqual(cl._expires("soon"), 60.0)
        self.assertEqual(cl._expires(1e12), 600.0)
        self.assertEqual(cl._expires(-5), 1.0)
        self.assertEqual(cl._expires(float("nan")), 60.0)
        self.assertEqual(cl._expires(45), 45.0)


class GuiDownload(unittest.TestCase):
    def test_download_never_leaves_the_chosen_folder(self):
        """names of a folder listing become PC paths: a listing with `..` names is refused, nothing is written"""
        from netgd.gui import adapter
        from netgd.gui import backend as gb
        top = tempfile.mkdtemp(prefix="netgd-dl-")
        dest = os.path.join(top, "dest")
        os.makedirs(dest)

        class C(cl.NetgdClient):
            def request(self, method, path, query=None, **kw):
                if path == "/api/sd/stat":
                    return {"path": "/07", "type": "dir"}
                return {"entries": [{"name": "..\\..\\evil.bin", "type": "file", "size": 4}], "total": 1}

            def get_file(self, path, local, progress=None):
                with open(local, "wb") as f:
                    f.write(b"evil")

        be = adapter.CoreBackend(client_factory=lambda host: C(host, 9))
        be.client = C("127.0.0.1", 9)
        with self.assertRaises((cl.ProtocolError, gb.BackendError)):
            be.download("07", dest)
        found = [os.path.join(d, f) for d, _s, fs in os.walk(top) for f in fs]
        self.assertEqual(found, [])


class Launcher(unittest.TestCase):
    def test_host_is_an_address_not_an_option(self):
        for bad in ("-t", "--help", "1.2.3.4 -x a.elf", "a;b", "", "x" * 300, "host/..", "1.2.3.4:80", ".x", "a\nb"):
            with self.assertRaises(launch.LaunchError, msg=repr(bad)) as cm:
                launch.start(bad, 9, require_ping=False, wait_s=0.1)
            self.assertEqual(cm.exception.code, "bad_host")
        self.assertEqual(launch.check_host("192.168.10.2"), "192.168.10.2")
        self.assertEqual(launch.check_host("dreamcast.lan"), "dreamcast.lan")

    def test_cli_reports_a_bad_host(self):
        out, err = io.StringIO(), io.StringIO()
        rc = cli.main(["--host=-x", "--lang", "en", "start", "--no-ping", "--wait", "0.1"], out=out, err=err)
        self.assertEqual(rc, cli.EXIT_ERR)
        self.assertIn("not a valid Dreamcast address", err.getvalue())

    def test_cli_output_has_no_terminal_escapes(self):
        self.assertEqual(cli.printable("a\x1b[2J\x07b\x9b1m\tc\nd"), "a?[2J?b?1m\tc\nd")
        self.assertEqual(cli.printable("セーブ 01"), "セーブ 01")

    def test_path_search_skips_the_current_folder(self):
        """a dc-tool-ip.exe lying in the working folder is not picked up (only PATH folders are)"""
        work = tempfile.mkdtemp(prefix="netgd-cwd-")
        pathdir = tempfile.mkdtemp(prefix="netgd-path-")
        name = "dc-tool-ip.exe" if sys.platform == "win32" else "dc-tool-ip"
        with open(os.path.join(work, name), "wb") as f:
            f.write(b"MZ")
        os.chmod(os.path.join(work, name), 0o755)
        old = {k: os.environ.get(k) for k in ("PATH", "DC_TOOL_IP", "DREAMSDK_HOME")}
        cwd = os.getcwd()
        try:
            os.chdir(work)
            os.environ.pop("DC_TOOL_IP", None)
            os.environ["DREAMSDK_HOME"] = os.path.join(work, "no-sdk")
            os.environ["PATH"] = os.pathsep.join(["", ".", pathdir])
            self.assertIsNone(launch.find_dc_tool_ip())
            with open(os.path.join(pathdir, name), "wb") as f:
                f.write(b"MZ")
            os.chmod(os.path.join(pathdir, name), 0o755)
            self.assertEqual(os.path.normcase(launch.find_dc_tool_ip()), os.path.normcase(os.path.join(pathdir, name)))
        finally:
            os.chdir(cwd)
            for k, v in old.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v


class DemoAndPackagedApp(unittest.TestCase):
    def test_demo_keeps_out_of_the_real_folders(self):
        """--demo writes made-up VMU dumps: not into the real backup history, and its settings are not saved
        over the user's"""
        from netgd.gui import app as guiapp
        from netgd.gui.models import Settings
        real = os.path.join(tempfile.mkdtemp(prefix="netgd-set-"), "gui.json")
        s = Settings(real)
        before = (s["history_dir"], s["download_dir"])
        base = guiapp.use_demo_folders(s)
        self.assertTrue(s["history_dir"].startswith(base) and s["download_dir"].startswith(base))
        self.assertNotIn(s["history_dir"], before)
        self.assertNotEqual(os.path.normcase(s.path), os.path.normcase(real))
        self.assertTrue(os.path.normcase(base).startswith(os.path.normcase(tempfile.gettempdir())))

    def test_packaged_app_finds_the_elf_next_to_the_exe(self):
        d = tempfile.mkdtemp(prefix="netgd-frozen-")
        elf = os.path.join(d, "netgd-mgr.elf")
        with open(elf, "wb") as f:
            f.write(b"\x7fELF")
        old_env = os.environ.pop("NETGD_MGR_ELF", None)
        old_exe = sys.executable
        try:
            sys.frozen = True
            sys.executable = os.path.join(d, "netgd.exe")
            self.assertEqual(launch.find_mgr_elf(), elf)
        finally:
            del sys.frozen
            sys.executable = old_exe
            if old_env is not None:
                os.environ["NETGD_MGR_ELF"] = old_env


@unittest.skipIf(QApplication is None, "PySide6 is not installed")
class GuiPlainText(unittest.TestCase):
    """strings from the Dreamcast are shown as text: Qt must not read them as HTML (an <img src=\\\\host\\x> in a
    save comment or an error message would make Qt open that path)"""

    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def make(self):
        from netgd.gui import backend as gb
        from netgd.gui import i18n
        from netgd.gui.controller import Controller, SyncRunner
        from netgd.gui.fake_backend import FakeBackend
        from netgd.gui.models import Settings
        from netgd.gui.window import MainWindow
        i18n.set_language("en")
        win = MainWindow(Settings(os.path.join(tempfile.mkdtemp(), "gui.json")))
        be = FakeBackend()
        be._mk("09", "<img src='file:///C:/x.png'><b>T</b>", {"<b>x</b>.bin": 10})
        be.vmu["A1"].files.append(gb.VmuFile("<img src=a>", 1, False, "data", "<img src=\\\\h\\s\\a>"))
        ctl = Controller(be, win, SyncRunner(), win.settings)
        win.attach(ctl)
        return win, ctl, be

    def test_labels_and_boxes_are_plain_text(self):
        from netgd.gui import backend as gb
        win, ctl, _be = self.make()
        shown = []
        old = QMessageBox.exec
        QMessageBox.exec = lambda box: shown.append((box.textFormat(), box.text())) or QMessageBox.No
        try:
            ctl.connect("192.168.10.2")
            for lbl in (win.lbl_status, win.lbl_arm, win.lbl_xfer, win.lbl_free):
                self.assertEqual(lbl.textFormat(), Qt.PlainText)
            win.error("<img src='\\\\host\\share\\a.png'>")
            win.info("<b>x</b>")
            win.confirm("t", "<i>delete</i> <img src=x>")
            ctl._handle_error(gb.BackendError("<img src=\\\\h\\s\\a.png>"))
            win.approval_wait("<img src=x>")
            self.assertEqual(win._approval.textFormat(), Qt.PlainText)
            win.approval_done()
        finally:
            QMessageBox.exec = old
        self.assertGreaterEqual(len(shown), 4)
        for fmt, _text in shown:
            self.assertEqual(fmt, Qt.PlainText)
        win.close()

    def test_tooltips_are_escaped(self):
        win, ctl, _be = self.make()
        ctl.connect("192.168.10.2")
        tips = []
        for i in range(win.sd.topLevelItemCount()):
            it = win.sd.topLevelItem(i)
            tips.append(it.toolTip(0))
            tips.extend(it.child(k).toolTip(0) for k in range(it.childCount()))
        hit = [t for t in tips if "x&lt;/b&gt;.bin" in t]
        self.assertTrue(hit, tips)
        self.assertFalse(any("<b>" in t or "<img" in t for t in tips), tips)
        win.close()


if __name__ == "__main__":
    unittest.main()
