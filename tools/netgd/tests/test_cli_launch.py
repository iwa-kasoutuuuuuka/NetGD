# -*- coding: utf-8 -*-
"""The `netgd` CLI against the fake DC (messages ja/en, exit codes, confirmations) and netgd.launch."""

import io
import json
import os
import signal
import socket
import sys
import unittest

from support import HERE, DcTest

from netgd import cli, launch, msg, vmufs


class CliTest(DcTest):
    def run_cli(self, *args, inp=""):
        out, err = io.StringIO(), io.StringIO()
        code = cli.main(["--host", self.dc.host, "--port", str(self.dc.port), "-q"] + list(args), out=out, err=err,
                        inp=io.StringIO(inp))
        msg.set_lang(None)
        return code, out.getvalue(), err.getvalue()

    def test_info_ls_df_json(self):
        code, out, _ = self.run_cli("--json", "info")
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out)["app"], "netgd-mgr")
        code, out, _ = self.run_cli("ls", "/")
        self.assertEqual(out.split(), ["01/", "NETGD.BIT", "GDEMU.INI"])
        code, out, _ = self.run_cli("ls", "-l", "/")
        self.assertIn("[protected]", out)
        code, out, _ = self.run_cli("df")
        self.assertIn("空き", out)
        code, out, _ = self.run_cli("--lang", "en", "df")
        self.assertIn("free", out)

    def test_send_and_end(self):
        img = self.make_gdi()
        code, out, err = self.run_cli("send", img, "--title", "My Game")
        self.assertEqual(code, 0, err)
        self.assertIn("/02", out)
        self.assertIn("完了", out)
        self.assertEqual(self.dc.read("/02/name.txt"), b"My Game\n")
        code, out, _ = self.run_cli("verify", "/02")
        self.assertEqual(code, 0)
        self.assertIn("検証 OK", out)
        code, out, _ = self.run_cli("end")
        self.assertIn("リセット", out)

    def test_send_stopped_is_exit_2(self):
        self.dc.lose_arm_after_bytes = 1
        self.dc.fw_sdw = True
        img = self.make_gdi()
        orig = self.dc.lose_arm

        def lose_always(reason="timeout"):
            orig(reason)
            self.dc.lose_arm_after_bytes = 1
        self.dc.lose_arm = lose_always
        code, out, err = self.run_cli("send", img)
        self.assertEqual(code, 2, out + err)
        self.assertIn("再開", out)

    def test_put_get_mv_mkdir_rm(self):
        src = self.write("a/file.txt", b"hello netgd")
        self.assertEqual(self.run_cli("mkdir", "/DOCS")[0], 0)
        code, out, _ = self.run_cli("put", src, "/DOCS/")
        self.assertIn("/DOCS/file.txt", out)
        code, out, err = self.run_cli("put", src, "/DOCS/file.txt")
        self.assertEqual(code, 1)
        self.assertIn("既にあります", err)
        self.assertEqual(self.run_cli("mv", "/DOCS/file.txt", "/DOCS/f2.txt")[0], 0)
        dst = self.path("dl.txt")
        self.assertEqual(self.run_cli("get", "/DOCS/f2.txt", dst)[0], 0)
        with open(dst, "rb") as f:
            self.assertEqual(f.read(), b"hello netgd")
        code, out, _ = self.run_cli("rm", "-r", "/DOCS", inp="")        # no answer (stdin closed) is a no
        self.assertEqual(code, 3)
        self.assertEqual(self.run_cli("end")[0], 0)                      # after `end`, `arm` starts the session again
        code, _out, err = self.run_cli("ls", "/DOCS")
        self.assertEqual(code, 1)
        self.assertIn("netgd arm", err)
        code, out, _ = self.run_cli("arm")
        self.assertEqual(code, 0, out)
        self.assertEqual(self.run_cli("ls", "/DOCS")[0], 0)
        code, out, _ = self.run_cli("rm", "-r", "/DOCS", inp="n\n")
        self.assertEqual(code, 3)
        self.assertTrue(self.dc.exists("/DOCS"))
        code, out, _ = self.run_cli("rm", "-r", "/DOCS", inp="y\n")
        self.assertEqual(code, 0)
        self.assertFalse(self.dc.exists("/DOCS"))

    def test_errors(self):
        code, _out, err = self.run_cli("rm", "-y", "-r", "/01")
        self.assertEqual(code, 1)
        self.assertIn("保護", err)
        self.assertIn("メニュー", err)
        code, _out, err = self.run_cli("--lang", "en", "rm", "-y", "/GDEMU.INI")
        self.assertIn("read-only", err)
        self.dc.stop()
        code, _out, err = self.run_cli("--timeout", "1", "--retries", "0", "info")
        self.assertEqual(code, 1)
        self.assertIn("つながりません", err)

    def test_no_sdw_leads_with_the_dreamcast_message(self):
        """R262 N3: the DC says why ARM was refused; the CLI must not claim the firmware lacks SDW instead"""
        self.dc.fw_sdw = False
        self.dc.no_sdw_message = "no answer to 52 00 (GDEMU version): no E0 command sent"
        for lang, hint in (("ja", "SD 書き込みセッションを始められません"), ("en", "cannot start the SD write session")):
            code, _out, err = self.run_cli("--lang", lang, "ls", "/")
            self.assertEqual(code, 1)
            line = err.strip()
            self.assertIn(hint, line)
            self.assertLess(line.index("no answer to 52 00"), line.index(hint), line)
            self.assertNotIn("対応していません", line)
            self.assertNotIn("has no SD write session", line)
            self.assertEqual(line.count("no answer to 52 00"), 1, line)

    def test_vmu_commands(self):
        self.dc.vmu_add("a1", "SAVE1", vmufs.make_vms("SAVE ONE", b"x" * 20))
        code, out, _ = self.run_cli("vmu", "ls")
        self.assertIn("a1", out)
        code, out, _ = self.run_cli("vmu", "ls", "a1")
        self.assertIn("SAVE1", out)
        bdir = self.path("bk")
        code, out, _ = self.run_cli("vmu", "backup", "--dir", bdir)
        self.assertEqual(code, 0)
        self.assertTrue(os.listdir(bdir))
        p = self.path("save1.dci")
        self.assertEqual(self.run_cli("vmu", "pull", "a1", "SAVE1", "-o", p)[0], 0)
        code, out, _ = self.run_cli("vmu", "rm", "-y", "a1", "SAVE1", "--dir", bdir)
        self.assertEqual(code, 0)
        self.assertIsNone(vmufs.find(self.dc.vmus["a1"], "SAVE1"))
        code, out, _ = self.run_cli("vmu", "push", "a1", p, "--dir", bdir)
        self.assertEqual(code, 0)
        self.assertIsNotNone(vmufs.find(self.dc.vmus["a1"], "SAVE1"))


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class LaunchTest(DcTest):
    def test_already_running(self):
        r = launch.start("127.0.0.1", self.dc.port, require_ping=False)
        self.assertFalse(r.started)
        self.assertEqual(r.info["app"], "netgd-mgr")
        self.assertIsNotNone(launch.probe("127.0.0.1", self.dc.port))

    def test_start_under_fake_dcload(self):
        port = free_port()
        elf = self.write("netgd-mgr.elf", b"\x7fELF")
        os.environ["NETGD_FAKE_PORT"] = str(port)
        self.addCleanup(os.environ.pop, "NETGD_FAKE_PORT", None)
        r = launch.start("127.0.0.1", port, elf=elf, dc_tool=os.path.join(HERE, "fake_dc_tool.py"), wait_s=20,
                         cwd=self.tmp, require_ping=False)
        self.addCleanup(_kill, r.pid)
        self.assertTrue(r.started)
        self.assertEqual(r.info["mode"], "dcload")
        st = launch.read_state()
        self.assertEqual((st["pid"], st["drive"]), (r.pid, os.path.splitdrive(self.tmp)[0].lower()))
        with open(r.log, "rb") as f:
            self.assertIn(b"-x", f.read())

    def test_tool_exits(self):
        os.environ["NETGD_FAKE_EXIT"] = "1"
        self.addCleanup(os.environ.pop, "NETGD_FAKE_EXIT", None)
        elf = self.write("netgd-mgr.elf", b"\x7fELF")
        with self.assertRaises(launch.LaunchError) as cm:
            launch.start("127.0.0.1", free_port(), elf=elf, dc_tool=os.path.join(HERE, "fake_dc_tool.py"), wait_s=20,
                         require_ping=False)
        self.assertEqual(cm.exception.code, "exited")
        self.assertIn("no answer", str(cm.exception))

    def test_find_tools(self):
        tool = self.write("bin/dc-tool-ip.exe", b"")
        old = os.environ.get("DC_TOOL_IP")
        os.environ["DC_TOOL_IP"] = tool
        try:
            self.assertEqual(launch.find_dc_tool_ip(), tool)
            os.environ["DC_TOOL_IP"] = tool + ".missing"
            self.assertIsNone(launch.find_dc_tool_ip())
        finally:
            if old is None:
                os.environ.pop("DC_TOOL_IP")
            else:
                os.environ["DC_TOOL_IP"] = old
        with self.assertRaises(launch.LaunchError) as cm:
            launch.start("127.0.0.1", free_port(), elf=self.path("none.elf"), dc_tool=tool, require_ping=False)
        self.assertEqual(cm.exception.code, "no_elf")


def _kill(pid):
    try:
        os.kill(pid, signal.SIGTERM)
    except OSError:
        pass


if __name__ == "__main__":
    unittest.main()
