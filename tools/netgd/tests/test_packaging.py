"""The PyInstaller build (packaging/): lookups next to netgd.exe / netgd-gui.exe, the GUI's --version and the
windowed-exe stdio guard.  The build itself is not run here (packaging/build_exe.ps1 does that)."""

import io
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd import __version__, launch  # noqa: E402


class Frozen(object):
    """pretend to be a PyInstaller program living in folder `d`"""

    def __init__(self, d):
        self.d = d

    def __enter__(self):
        self.old_exe = sys.executable
        self.old_env = {k: os.environ.pop(k, None) for k in ("DC_TOOL_IP", "NETGD_MGR_CDI", "NETGD_MGR_ELF")}
        sys.frozen = True
        sys.executable = os.path.join(self.d, "netgd-gui.exe")
        return self

    def __exit__(self, *exc):
        del sys.frozen
        sys.executable = self.old_exe
        for k, v in self.old_env.items():
            if v is not None:
                os.environ[k] = v


def _touch(path, data=b"x"):
    with open(path, "wb") as f:
        f.write(data)
    return path


class FrozenLookups(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="netgd-frozen-")

    def test_exe_dir_only_when_frozen(self):
        self.assertIsNone(launch.exe_dir())
        with Frozen(self.d):
            self.assertEqual(launch.exe_dir(), self.d)

    def test_cdi_and_dc_tool_next_to_the_exe(self):
        cdi = _touch(os.path.join(self.d, "netgd-mgr.cdi"))
        tool = _touch(os.path.join(self.d, "dc-tool-ip.exe"), b"MZ")
        with Frozen(self.d):
            self.assertEqual(launch.find_mgr_cdi(), cdi)
            self.assertEqual(launch.find_dc_tool_ip(), tool)

    def test_env_still_wins_over_the_exe_folder(self):
        _touch(os.path.join(self.d, "dc-tool-ip.exe"), b"MZ")
        other = _touch(os.path.join(tempfile.mkdtemp(prefix="netgd-env-"), "dc-tool-ip.exe"), b"MZ")
        with Frozen(self.d):
            os.environ["DC_TOOL_IP"] = other
            try:
                self.assertEqual(launch.find_dc_tool_ip(), other)
            finally:
                del os.environ["DC_TOOL_IP"]

    def test_a_py_dc_tool_is_refused_when_frozen(self):
        """sys.executable is netgd.exe then, which cannot run a script: say so instead of starting garbage"""
        tool = _touch(os.path.join(self.d, "fake_tool.py"), b"print(1)\n")
        elf = _touch(os.path.join(self.d, "netgd-mgr.elf"), b"\x7fELF")
        orig = launch.probe
        launch.probe = lambda *a, **k: None
        try:
            with Frozen(self.d):
                with self.assertRaises(launch.LaunchError) as cm:
                    launch.start("127.0.0.1", dc_tool=tool, elf=elf, require_ping=False)
            self.assertEqual(cm.exception.code, "no_dc_tool")
        finally:
            launch.probe = orig


class GuiEntry(unittest.TestCase):
    def test_version(self):
        from netgd.gui import app as guiapp
        out, old = io.StringIO(), sys.stdout
        sys.stdout = out
        try:
            self.assertEqual(guiapp.main(["--version"]), 0)
        finally:
            sys.stdout = old
        self.assertIn(__version__, out.getvalue())

    def test_windowed_exe_gets_a_null_stdio(self):
        """console=False: sys.stdout/stderr are None and argparse would crash on --help or a bad argument"""
        from netgd.gui import app as guiapp
        old = sys.stdout, sys.stderr, guiapp._NO_CONSOLE
        try:
            sys.stdout = sys.stderr = None
            guiapp._windowed_stdio()
            self.assertIsNotNone(sys.stdout)
            self.assertIsNotNone(sys.stderr)
            self.assertTrue(guiapp._NO_CONSOLE)
            sys.stdout.write("swallowed\n")
            sys.stdout.close()
            sys.stderr.close()
        finally:
            sys.stdout, sys.stderr, guiapp._NO_CONSOLE = old


if __name__ == "__main__":
    unittest.main()
