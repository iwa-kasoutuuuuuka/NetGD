"""Fixes for the leftovers of the first hardware run (LOG R219), PC side:
1 MCP error text is clean UTF-8 (stderr was cp932 -> mojibake), 2 GUI auto-connect / IP.BIN title / reset dialog,
3 `netgd rm` reads a piped "y", 4 `send` takes the title from IP.BIN, 5 invalid VMU dates are not printed."""

import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

from support import HERE, ROOT, DcTest

from netgd import cli, msg, ops, vmufs
from netgd import client as cl

try:
    import mcp  # noqa: F401
    HAVE_MCP = True
except ImportError:
    HAVE_MCP = False


def ip_bin(title):
    """the first 256 bytes of a Dreamcast IP.BIN with `title` at 0x80"""
    head = bytearray(b" " * 256)
    head[0:16] = b"SEGA SEGAKATANA "
    head[0x10:0x20] = b"SEGA ENTERPRISES"
    t = title.encode("ascii")
    head[0x80:0x80 + len(t)] = t
    return bytes(head)


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)
    return path


def make_gdi(folder, stem="disc", title=None, sector3=2048, mode=1):
    """track 1 data, track 2 audio, track 3 data (IP.BIN in sector 0 when title is given)"""
    write(os.path.join(folder, "track01.bin"), bytes(2352 * 10))
    write(os.path.join(folder, "track02.raw"), bytes(2352 * 10))
    user = ip_bin(title) + bytes(2048 - 256) if title else bytes(2048)
    if sector3 == 2048:
        sec = user
    else:
        hdr = b"\x00" + b"\xff" * 10 + b"\x00" + b"\x00\x02\x00" + bytes([mode])
        sec = hdr + (bytes(8) if mode == 2 else b"") + user
        sec = sec + bytes(2352 - len(sec))
    write(os.path.join(folder, "track03.bin"), sec + bytes(sector3 * 9))
    gdi = "3\r\n1 0 4 2352 track01.bin 0\r\n2 600 0 2352 track02.raw 0\r\n3 45000 4 %d track03.bin 0\r\n" % sector3
    return write(os.path.join(folder, stem + ".gdi"), gdi.encode("ascii"))


# ------------------------------------------------------------------------------------------------ 1 MCP UTF-8
class McpUtf8Test(unittest.TestCase):
    def test_error_text_is_one_line_of_valid_utf8(self):
        from netgd.mcp.tools import ToolError
        from netgd.mcp_server import error_text
        e = ToolError("protected", "/X\udcff is protected\n(保護対象: system_file)", path="/X‮")
        text = error_text(e)
        text.encode("utf-8")        # strict: no lone surrogate left
        self.assertNotIn("\n", text)
        self.assertNotIn("‮", text)
        self.assertIn("保護対象", text)
        self.assertTrue(text.startswith("protected: "))

    @unittest.skipUnless(HAVE_MCP, "MCP SDK not installed")
    def test_stdio_is_utf8_even_on_a_cp932_console(self):
        """the server with PYTHONIOENCODING=cp932 (a Japanese Windows console): the tool result on stdout and the
        SDK's log line on stderr are both UTF-8"""
        from fake_dc import FakeDC
        dc = FakeDC().start()
        tmp = tempfile.mkdtemp(prefix="netgd-mcp-utf8-")
        env = dict(os.environ, PYTHONPATH=ROOT, NETGD_MCP_ROOTS=tmp, NETGD_HOST="127.0.0.1", NETGD_PORT=str(dc.port),
                   PYTHONIOENCODING="cp932")
        env.pop("PYTHONUTF8", None)
        env.pop("NETGD_MCP_HOSTS", None)
        msgs = [{"jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                            "clientInfo": {"name": "netgd-test", "version": "0"}}},
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                {"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                 "params": {"name": "sd_delete", "arguments": {"path": "/01", "recursive": True}}}]
        p = subprocess.Popen([sys.executable, "-m", "netgd.mcp"], cwd=tmp, env=env, stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            p.stdin.write("".join(json.dumps(m) + "\n" for m in msgs).encode("utf-8"))
            p.stdin.flush()
            reply = None
            while reply is None:
                line = p.stdout.readline()
                self.assertTrue(line, "the server closed its output")
                m = json.loads(line.decode("utf-8"))
                if m.get("id") == 2:
                    reply = m
            p.stdin.close()
            p.wait(timeout=20)
            err = p.stderr.read()
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            for f in (p.stdin, p.stdout, p.stderr):
                f.close()
            dc.stop()
            shutil.rmtree(tmp, ignore_errors=True)
        res = reply["result"]
        self.assertTrue(res["isError"])
        self.assertIn("protected", res["content"][0]["text"])
        self.assertIn("保護対象", res["content"][0]["text"])
        text = err.decode("utf-8")      # strict: raises on cp932 bytes
        self.assertIn("保護対象", text)


# ------------------------------------------------------------------------------------------------ 2 GUI
class GuiTest(unittest.TestCase):
    def setUp(self):
        from netgd.gui import i18n
        from netgd.gui import models as m
        from netgd.gui.controller import Controller
        from netgd.gui.fake_backend import FakeBackend
        from test_gui_models import FakeView
        i18n.set_language("ja")
        self.tmp = tempfile.mkdtemp(prefix="netgd-r219-gui-")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.m = m
        self.be = FakeBackend()
        self.view = FakeView()
        self.view.resets = []
        self.view.reset_notice = self.view.resets.append
        self.settings = m.Settings(os.path.join(self.tmp, "gui.json"))
        self.settings["history_dir"] = os.path.join(self.tmp, "history")
        self.ctl = Controller(self.be, self.view, settings=self.settings)

    def test_auto_connect_with_nothing_answering_is_quiet(self):
        self.be.online = False
        self.ctl.auto_connect()
        self.assertEqual(self.view.errors, [])
        self.assertFalse(self.view.conn.connected)
        self.assertIn("未接続", self.view.conn.status)
        self.assertIn("起動", self.view.conn.status)
        self.assertTrue(self.view.conn.can_start)
        self.be.online = True                   # a later connect clears the hint
        self.ctl.connect()
        self.assertTrue(self.view.conn.connected)
        self.assertNotIn("起動", self.view.conn.status)

    def test_a_manual_connect_still_reports_errors(self):
        self.be.online = False
        self.ctl.connect("192.168.10.9")
        self.assertEqual(len(self.view.errors), 1)

    def test_auto_connect_uses_and_remembers_the_last_ip(self):
        self.settings["host"] = "192.168.10.7"
        self.settings.save()
        s2 = self.m.Settings(self.settings.path).load()
        from netgd.gui.controller import Controller
        ctl = Controller(self.be, self.view, settings=s2)
        ctl.auto_connect()
        self.assertEqual(self.be.calls[0], ("connect", "192.168.10.7"))
        self.assertTrue(self.view.conn.connected)
        ctl.connect("192.168.10.8")
        self.assertEqual(self.m.Settings(self.settings.path).load()["host"], "192.168.10.8")

    def test_end_session_shows_the_reset_dialog(self):
        self.ctl.connect("192.168.10.2")
        self.assertTrue(self.ctl.end_session())
        self.assertEqual(len(self.view.resets), 1)
        self.assertIn("リセット", self.view.resets[0])
        self.assertIn("リセット", self.view.conn.status)
        self.assertEqual(self.view.conn.hint, "reset")

    def test_title_from_the_api_wins_over_name_txt(self):
        from netgd.gui import adapter
        from test_gui_adapter import StubClient
        stub = StubClient()
        stub.tree["/"][1]["title"] = "SONIC ADVENTURE 2\x07"
        be = adapter.CoreBackend("10.0.0.1", history_dir=self.tmp, client_factory=lambda h: stub)
        be.connect("10.0.0.1")
        listing = be.list_sd()
        by = {e.name: e for e in listing.root}
        self.assertEqual(by["02"].title, "SONIC ADVENTURE 2")
        self.assertNotIn(("read_range", "/02/name.txt"), stub.calls)     # name.txt is not read then
        del stub.tree["/"][1]["title"]
        by = {e.name: e for e in be.list_sd().root}
        self.assertEqual(by["02"].title, "CRAZY TAXI")                   # fallback: name.txt as before


try:
    from PySide6.QtWidgets import QApplication
except ImportError:
    QApplication = None


@unittest.skipIf(QApplication is None, "PySide6 is not installed")
class GuiQtTest(unittest.TestCase):
    def test_offline_hint_in_the_window(self):
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        app = QApplication.instance() or QApplication([])   # noqa: F841
        from netgd.gui import i18n
        from netgd.gui.controller import Controller
        from netgd.gui.fake_backend import FakeBackend
        from netgd.gui.models import Settings
        from netgd.gui.window import MainWindow
        i18n.set_language("ja")
        tmp = tempfile.mkdtemp(prefix="netgd-r219-qt-")
        self.addCleanup(shutil.rmtree, tmp, True)
        win = MainWindow(Settings(os.path.join(tmp, "gui.json")))
        errors = []
        win.error = errors.append
        be = FakeBackend()
        be.online = False
        ctl = Controller(be, win, settings=win.settings)
        win.attach(ctl)
        ctl.auto_connect()
        self.assertEqual(errors, [])
        self.assertIn("起動", win.lbl_status.text())
        self.assertTrue(win.btn_start.isEnabled())
        self.assertTrue(callable(win.reset_notice))
        win.timer.stop()
        win.close()


# ------------------------------------------------------------------------------------------------ 3 CLI rm
class PipedAnswerTest(unittest.TestCase):
    def piped(self, raw):
        return io.TextIOWrapper(io.BytesIO(raw), encoding="cp932", errors="replace")

    def test_yes_forms(self):
        for raw in (b"y\r\n", b"Y\n", b"yes\r\n", b"\xef\xbb\xbfy\r\n", b"y", b"  y  \r\n",
                    "はい\r\n".encode("utf-8")):
            self.assertTrue(cli._is_yes(cli._read_answer(self.piped(raw))), raw)
        for raw in (b"", b"n\r\n", b"no\n", b"yy\n", b"\r\n"):
            self.assertFalse(cli._is_yes(cli._read_answer(self.piped(raw))), raw)

    def test_bom_read_through_the_text_layer(self):
        self.assertTrue(cli._is_yes("﻿y\n"))
        self.assertTrue(cli._is_yes("縺ｿy\n"))      # a UTF-8 BOM read as cp932
        self.assertTrue(cli._is_yes('"y"'))

    def test_tty_reads_text(self):
        class Tty(io.StringIO):
            def isatty(self):
                return True
        self.assertTrue(cli._is_yes(cli._read_answer(Tty("y\n"))))


class CliRmPipedTest(DcTest):
    def run_cli(self, *args, raw=b""):
        out, err = io.StringIO(), io.StringIO()
        inp = io.TextIOWrapper(io.BytesIO(raw), encoding="cp932", errors="replace")
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q"] + list(args), out=out, err=err,
                        inp=inp)
        msg.set_lang(None)
        return code, out.getvalue(), err.getvalue()

    def test_piped_y_deletes(self):
        self.assertEqual(self.run_cli("mkdir", "/DOCS")[0], 0)
        code, out, err = self.run_cli("rm", "-r", "/DOCS", raw=b"\xef\xbb\xbfy\r\n")
        self.assertEqual(code, 0, out + err)
        self.assertFalse(self.dc.exists("/DOCS"))
        self.assertEqual(self.run_cli("mkdir", "/DOCS")[0], 0)
        self.assertEqual(self.run_cli("rm", "-r", "/DOCS", raw=b"n\r\n")[0], 3)
        self.assertTrue(self.dc.exists("/DOCS"))
        self.assertEqual(self.run_cli("rm", "-y", "-r", "/DOCS")[0], 0)


# ------------------------------------------------------------------------------------------------ 4 send title
class IpBinTitleTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="netgd_r219_", dir=HERE)
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def name_txt(self, image, **kw):
        plan = ops.plan_image(image, slot=None, **kw)
        return [f.data for f in plan.files if f.name == "name.txt"][0]

    def test_title_from_track_3(self):
        for sector, mode in ((2048, 1), (2352, 1), (2352, 2)):
            d = os.path.join(self.tmp, "g%d_%d" % (sector, mode))
            img = make_gdi(d, title="SOUL CALIBUR", sector3=sector, mode=mode)
            self.assertEqual(ops.ip_bin_title(img), "SOUL CALIBUR", (sector, mode))
        self.assertEqual(self.name_txt(img), b"SOUL CALIBUR\n")
        self.assertEqual(self.name_txt(img, title="Mine"), b"Mine\n")

    def test_no_ip_bin_falls_back_to_the_folder_for_disc_gdi(self):
        img = make_gdi(os.path.join(self.tmp, "Crazy Taxi (USA)"))
        self.assertIsNone(ops.ip_bin_title(img))
        self.assertEqual(self.name_txt(img), b"Crazy Taxi (USA)\n")
        img2 = make_gdi(os.path.join(self.tmp, "x"), stem="Power Stone")
        self.assertEqual(self.name_txt(img2), b"Power Stone\n")

    def test_name_txt_next_to_the_image_still_wins(self):
        d = os.path.join(self.tmp, "own")
        img = make_gdi(d, title="FROM IPBIN")
        write(os.path.join(d, "name.txt"), b"From the user\n")
        plan = ops.plan_image(img, slot=None)
        nt = [f for f in plan.files if f.name == "name.txt"][0]
        self.assertEqual(nt.path, os.path.join(d, "name.txt"))


# ------------------------------------------------------------------------------------------------ 5 VMU dates
class VmuDateTest(unittest.TestCase):
    def test_iso_date(self):
        self.assertEqual(vmufs.iso_date(bytes([0x20, 0x26, 0x12, 0x04, 0x21, 0x30, 0x05, 4])), "2026-12-04T21:30:05")
        self.assertIsNone(vmufs.iso_date(bytes([0x19, 0xfe, 0x01, 0x01, 0, 0, 0, 0])))
        self.assertIsNone(vmufs.iso_date(bytes(8)))                    # 0000-00-00: blank
        self.assertIsNone(vmufs.iso_date(bytes([0x20, 0x26, 0x13, 0x01, 0, 0, 0, 0])))    # month 13

    def test_display_date(self):
        self.assertEqual(vmufs.display_date("2026-10-12T21:30:05"), "2026-10-12T21:30:05")
        for bad in ("19fe-01-01T00:00:00", "", None, "2026-00-01T00:00:00", "1999-01-01T25:00:00", 5):
            self.assertEqual(vmufs.display_date(bad), "")

    def test_client_listing_drops_invalid_dates(self):
        c = cl.NetgdClient("127.0.0.1", 9)
        c.request = lambda *a, **kw: {"slot": "A1", "files": [
            {"name": "OK", "date": "2026-10-12T21:30:05"}, {"name": "BAD", "date": "19fe-0a-01T00:00:00"},
            {"name": "NONE"}]}
        files = {f["name"]: f for f in c.vmu_list("A1")["files"]}
        self.assertEqual(files["OK"]["date"], "2026-10-12T21:30:05")
        self.assertIsNone(files["BAD"]["date"])
        self.assertEqual(files["BAD"]["dateRaw"], "19fe-0a-01T00:00:00")
        self.assertNotIn("date", files["NONE"])

    def test_cli_vmu_ls_does_not_print_19fe(self):
        from netgd import vmu as vmumod
        orig = vmumod.list_files
        vmumod.list_files = lambda client, slot: {"files": [
            {"name": "SAVE", "type": "data", "blocks": 3, "date": "19fe-01-01T00:00:00"}], "free": 100}
        try:
            out, err = io.StringIO(), io.StringIO()
            code = cli.main(["--host", "127.0.0.1", "--port", "9", "vmu", "ls", "A1"], out=out, err=err,
                            inp=io.StringIO(""))
        finally:
            vmumod.list_files = orig
            msg.set_lang(None)
        self.assertEqual(code, 0, err.getvalue())
        self.assertNotIn("19fe", out.getvalue())
        self.assertIn("SAVE", out.getvalue())


if __name__ == "__main__":
    unittest.main()
