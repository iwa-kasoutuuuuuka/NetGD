"""Shared test fixtures: a fake DC per test, a fast client, temp folders with ASCII paths (for /pc/)."""

import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
if HERE not in sys.path:
    sys.path.insert(0, HERE)

from fake_dc import FakeDC  # noqa: E402
from netgd.client import NetgdClient  # noqa: E402


def pattern(n, seed):
    base = bytes(range(256))
    base = base[seed % 256:] + base[:seed % 256]
    return (base * (n // 256 + 1))[:n]


class DcTest(unittest.TestCase):
    dc_kwargs = {}

    def setUp(self):
        self._td = tempfile.TemporaryDirectory(dir=HERE, prefix="_work_")   # /pc/ paths: ASCII, no spaces
        self.addCleanup(self._td.cleanup)
        self.tmp = self._td.name
        env = {"NETGD_STATE_DIR": os.path.join(self.tmp, "state"), "NETGD_BACKUP_DIR": os.path.join(self.tmp, "backup"),
               "NETGD_LANG": "ja"}
        self._old_env = dict((k, os.environ.get(k)) for k in env)
        os.environ.update(env)
        self.addCleanup(self._restore_env)
        kw = dict(ckp_bytes=4096, cluster=512)
        kw.update(self.dc_kwargs)
        self.dc = FakeDC(**kw).start()
        self.addCleanup(self.dc.stop)
        self.c = self.client()

    def _restore_env(self):
        for k, v in self._old_env.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    def client(self, **kw):
        c = NetgdClient(self.dc.host, self.dc.port, timeout=10, **dict({"range_bytes": 4096}, **kw))
        c.poll_s = 0.01
        c.backoff_s = 0.01
        return c

    def path(self, *p):
        return os.path.join(self.tmp, *p)

    def write(self, rel, data):
        p = self.path(*rel.split("/"))
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(data)
        return p

    def make_gdi(self, subdir="src", sizes=(30, 20, 25), names=("Game (Track 1).bin", "Game (Track 2).raw",
                                                                "Game (Track 3).bin")):
        """3 tracks (sector counts given): data 2352, audio 2352, data 2048; long names get 8.3 names"""
        specs = [(1, 0, 4, 2352, names[0], sizes[0] * 2352), (2, 150, 0, 2352, names[1], sizes[1] * 2352),
                 (3, 45000, 4, 2048, names[2], sizes[2] * 2048)]
        lines = [str(len(specs))]
        for num, lba, ctrl, sec, nm, size in specs:
            self.write("%s/%s" % (subdir, nm), pattern(size, num))
            lines.append(('%d %d %d %d "%s" 0' if " " in nm else "%d %d %d %d %s 0") % (num, lba, ctrl, sec, nm))
        return self.write("%s/Game.gdi" % subdir, ("\r\n".join(lines) + "\r\n").encode("ascii"))

    def make_cdi(self, subdir="cdi", size=20000):
        data = bytearray(pattern(size, 9))
        data[-8:] = (0x80000005).to_bytes(4, "little") + (size - 100).to_bytes(4, "little")
        return self.write("%s/Skies.cdi" % subdir, bytes(data))
