"""netgd.client against the fake DC: transport, ranges, retries, errors, guard, approvals, session."""

import io
import threading
import time
import unittest

from support import DcTest, pattern

from netgd import client as cl


class SessionTest(DcTest):
    def test_lazy_arm_and_info(self):
        self.assertEqual(self.c.info()["session"]["state"], "idle")
        self.assertIsNone(self.c.info()["sd"])
        self.c.ls("/")
        i = self.c.info()
        self.assertEqual(i["session"]["state"], "armed")
        self.assertEqual(i["sd"]["fs"], "FAT32")
        self.assertEqual(i["limits"]["chunk_bytes"], 16384)

    def test_rearm_needed(self):
        self.c.ls("/")
        self.dc.lose_arm("timeout")
        with self.assertRaises(cl.RearmNeeded) as cm:
            self.c.stat("/01")
        self.assertEqual(cm.exception.body["reason"], "timeout")
        self.assertEqual(self.c.session_arm()["session"]["state"], "armed")
        self.assertEqual(self.c.stat("/01")["type"], "dir")

    def test_end(self):
        self.c.mkdir("/X")
        r = self.c.session_end()
        self.assertTrue(r["reset_required"])
        self.assertEqual(r["session"]["state"], "ended")
        with self.assertRaises(cl.SessionEnded):
            self.c.ls("/")
        self.c.session_arm()
        self.assertTrue(self.c.exists("/X"))

    def test_no_sdw(self):
        self.dc.fw_sdw = False
        with self.assertRaises(cl.Unavailable) as cm:
            self.c.ls("/")
        self.assertEqual(cm.exception.code, "no_sdw")

    def test_connect_error(self):
        self.dc.stop()
        c = self.client(retries=0)
        with self.assertRaises(cl.ConnectError):
            c.info()
        self.assertFalse(c.ping(timeout=0.5))


class FileTest(DcTest):
    def test_roundtrip_multi_range(self):
        data = pattern(10000, 3)
        r = self.c.write_file("/A.BIN", data, len(data))
        self.assertTrue(r["complete"])
        self.assertEqual(r["crc32"], "%08X" % cl.crc32(data))
        self.assertEqual(self.dc.read("/A.BIN"), data)
        puts = [p for m, p in self.dc.requests if m == "PUT"]
        self.assertEqual(len(puts), 3)                       # 4096-byte ranges
        out = io.BytesIO()
        self.assertEqual(self.c.read_file("/A.BIN", out), len(data))
        self.assertEqual(out.getvalue(), data)
        out = io.BytesIO()
        self.c.read_file("/A.BIN", out, offset=5000, length=3000)
        self.assertEqual(out.getvalue(), data[5000:8000])

    def test_empty_and_overwrite(self):
        self.c.write_file("/E.TXT", b"", 0)
        self.assertEqual(self.dc.read("/E.TXT"), b"")
        with self.assertRaises(cl.Exists):
            self.c.write_file("/E.TXT", b"x", 1)
        self.c.write_file("/E.TXT", b"xy", 2, overwrite=True)
        self.assertEqual(self.dc.read("/E.TXT"), b"xy")
        self.assertFalse(self.dc.exists("/~NGTMP.$$$"))

    def test_crc_retry(self):
        self.dc.corrupt_puts = 2
        data = pattern(9000, 5)
        self.c.write_file("/C.BIN", data, len(data))
        self.assertEqual(self.dc.read("/C.BIN"), data)

    def test_lost_answer_mid_and_last(self):
        data = pattern(9000, 7)
        self.dc.drop_responses = 1          # the first range is written, its answer lost
        self.c.write_file("/D1.BIN", data, len(data))
        self.assertEqual(self.dc.read("/D1.BIN"), data)
        self.dc.requests.clear()
        small = pattern(100, 1)
        self.dc.drop_responses = 1          # the only (last) range: the file is finished but the answer lost
        self.c.write_file("/D2.BIN", small, len(small))
        self.assertEqual(self.dc.read("/D2.BIN"), small)

    def test_temp_name_hides_partial(self):
        data = pattern(9000, 2)
        h = {"X-CRC32": "%08X" % cl.crc32(data[:4096])}
        self.c.request("PUT", "/api/sd/file", {"path": "/P.BIN", "offset": 0, "size": 9000}, data[:4096], h)
        self.assertFalse(self.dc.exists("/P.BIN"))
        self.assertTrue(self.dc.exists("/~NGTMP.$$$"))
        with self.assertRaises(cl.OffsetMismatch) as cm:
            self.c.request("PUT", "/api/sd/file", {"path": "/P.BIN", "offset": 8192, "size": 9000}, b"x",
                           {"X-CRC32": "%08X" % cl.crc32(b"x")})
        self.assertEqual(cm.exception.body["have"], 4096)
        with self.assertRaises(cl.BadRequest):
            self.c.write_file("/~NGTMP.$$$", b"x", 1)

    def test_mkdir_rename_delete(self):
        self.c.mkdir("/G/H", parents=True)
        self.c.write_file("/G/H/f.txt", b"hi", 2)
        with self.assertRaises(cl.NotEmpty):
            self.c.delete("/G")
        self.c.rename("/G", "/K")
        self.assertTrue(self.dc.exists("/K/H/f.txt"))
        with self.assertRaises(cl.BadRequest):
            self.c.rename("/K", "/K/H/Z")
        r = self.c.delete("/K", recursive=True)
        self.assertEqual(r["deleted"], {"files": 1, "dirs": 2})
        self.assertFalse(self.dc.exists("/K"))
        with self.assertRaises(cl.NotFound):
            self.c.stat("/K")

    def test_ls_paging_and_verify(self):
        for i in range(5):
            self.dc.add_file("/M/F%d.BIN" % i, pattern(10 + i, i))
        names = [e["name"] for e in self.c.ls("/M")]
        self.assertEqual(names, ["F%d.BIN" % i for i in range(5)])
        res = self.c.verify("/M/F2.BIN", crc32=cl.crc32(pattern(12, 2)))
        self.assertTrue(res["ok"])
        self.assertFalse(self.c.verify("/M/F2.BIN", crc32=0)["ok"])
        with self.assertRaises(cl.NotFound):
            self.c.verify("/M")                          # no NETGD.MF

    def test_bad_paths(self):
        for p in ("/a/../b", "/日本", "/a:b", "relative"):
            with self.assertRaises(cl.BadRequest, msg=p):
                self.c.stat(p)


class GuardTest(DcTest):
    dc_kwargs = {"mounted": "/GAMES/05"}

    def test_protected(self):
        self.dc.add_file("/GAMES/05/DISC.GDI", b"x")
        cases = [(lambda: self.c.delete("/01", recursive=True), "menu"),
                 (lambda: self.c.write_file("/01/X", b"", 0), "menu"),
                 (lambda: self.c.rename("/NETGD.BIT", "/OLD.BIT"), "system_file"),
                 (lambda: self.c.write_file("/NETGD.OGF", b"", 0), "system_file"),
                 (lambda: self.c.delete("/GAMES/05/DISC.GDI"), "mounted"),
                 (lambda: self.c.delete("/GAMES", recursive=True, force=True), "ancestor"),
                 (lambda: self.c.delete("/"), "root"),
                 (lambda: self.c.mkdir("/01/NEW"), "menu")]
        for fn, reason in cases:
            with self.assertRaises(cl.Protected, msg=reason) as cm:
                fn()
            self.assertEqual(cm.exception.body["reason"], reason)
        self.assertTrue(self.dc.exists("/01/1ST_READ.BIN"))
        self.assertTrue(self.c.stat("/01")["protected"])
        self.assertIn("/GAMES/05", self.c.info()["guard"]["protected"])

    def test_gdemu_ini_needs_force_and_a(self):
        with self.assertRaises(cl.ReadOnly):
            self.c.write_file("/GDEMU.INI", b"x", 1, overwrite=True)
        self.dc.allow_all = True                          # does not cover GDEMU.ini
        seen = []
        self.c.write_file("/GDEMU.INI", b"open_time = 1\n", 14, overwrite=True, force=True, on_approval=seen.append)
        self.assertEqual(len(seen), 1)
        self.assertEqual(self.dc.read("/GDEMU.INI"), b"open_time = 1\n")
        self.dc.approval = "deny"
        with self.assertRaises(cl.Denied):
            self.c.delete("/GDEMU.INI", force=True)
        self.assertTrue(self.dc.exists("/GDEMU.INI"))


class ApprovalTest(DcTest):
    dc_kwargs = {"approval": "manual"}

    def _many(self):
        for i in range(70):
            self.dc.add_file("/BIG/F%02d" % i, b"x")

    def test_big_delete_waits_for_a(self):
        self._many()
        seen = []
        t = threading.Timer(0.2, self.dc.press_a)
        t.start()
        r = self.c.delete("/BIG", recursive=True, on_approval=seen.append)
        t.join()
        self.assertEqual(r["deleted"]["files"], 70)
        self.assertEqual(seen[0]["op"], "sd.delete")
        self.assertFalse(self.dc.exists("/BIG"))
        ev = self.c.events(since=0, timeout=1)
        self.assertTrue(any(e["type"] == "approval" and e["state"] == "done" for e in ev["events"]))

    def test_b_refuses(self):
        self._many()
        threading.Timer(0.2, self.dc.press_b).start()
        with self.assertRaises(cl.Denied):
            self.c.delete("/BIG", recursive=True)
        self.assertTrue(self.dc.exists("/BIG/F00"))

    def test_no_wait_returns_pending(self):
        self._many()
        j = self.c.request("DELETE", "/api/sd/file", {"path": "/BIG", "recursive": 1}, wait_approval=False)
        self.assertEqual(j["pending"], "approval")
        self.assertEqual(self.c.approval(j["approval"])["state"], "waiting")
        with self.assertRaises(cl.Busy):                   # one approval at a time
            self.c.request("DELETE", "/api/sd/file", {"path": "/BIG", "recursive": 1})
        self.dc.press_a()
        a = self.c.approval(j["approval"])
        self.assertEqual((a["state"], a["status"]), ("done", 200))

    def test_allow_all_skips(self):
        self._many()
        self.dc.allow_all = True
        t0 = time.monotonic()
        self.c.delete("/BIG", recursive=True)
        self.assertLess(time.monotonic() - t0, 5)
        self.assertEqual(self.dc.approvals, {})


if __name__ == "__main__":
    unittest.main()
