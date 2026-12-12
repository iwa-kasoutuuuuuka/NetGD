"""netgd.client against the fake DC: transport, ranges, retries, errors, guard, approvals, session."""

import io
import re
import threading
import time
import unittest

from support import DcTest, pattern

from netgd import client as cl
from netgd import msg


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

    def test_first_range_of_a_large_file_waits_longer(self):
        # R231: netgd-mgr allocates a file of 1 MiB or more in one run at offset 0, so that range gets
        # IMAGE_BEGIN_TIMEOUT; the other ranges (and small files) keep the client's timeout
        seen = []
        real = self.c.request

        def spy(method, path, query=None, body=None, headers=None, json_body=None, timeout=None, **kw):
            if method == "PUT":
                seen.append((query["offset"], query["size"], timeout, query.get("contig")))
            return real(method, path, query, body, headers, json_body, timeout, **kw)
        self.c.request = spy
        big = pattern(cl.PUT_CONTIG_MIN + 5000, 4)
        self.c.write_file("/BIG.BIN", big, len(big))
        self.c.write_file("/SMALL.BIN", big[:9000], 9000)
        self.assertEqual(self.dc.read("/BIG.BIN"), big)
        self.assertEqual(seen[0], (0, len(big), max(self.c.timeout, cl.IMAGE_BEGIN_TIMEOUT), 1))
        self.assertTrue(all(t is None and c is None for o, s, t, c in seen[1:]), seen)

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


class MessageTest(unittest.TestCase):
    """R262 N3: every DC error code has a ja/en pair, the pairs take the same arguments"""

    def tearDown(self):
        msg.set_lang(None)

    def test_pairs_take_the_same_arguments(self):
        pat = re.compile(r"%\((\w+)\)")
        for table in (msg.M, msg.E, msg.REASONS):
            for key, pair in table.items():
                self.assertEqual(len(pair), 2, key)
                self.assertEqual(sorted(pat.findall(pair[0])), sorted(pat.findall(pair[1])), key)

    def test_every_client_error_code_has_a_message(self):
        for code in cl.ERRORS:
            self.assertIn(code, msg.E, code)

    def test_every_netgd_mgr_error_code_has_a_message(self):
        import os
        src = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "netgd-mgr", "src")
        if not os.path.isdir(src):
            self.skipTest("tools/netgd-mgr/src not here")
        pat = re.compile(r'(?:rs_err|error_json|early)\([^,()]*,\s*(?:\d+\s*,\s*)?"([a-z_]+)"')
        codes = set()
        for name in os.listdir(src):
            if name.endswith(".c"):
                with open(os.path.join(src, name), encoding="utf-8", errors="replace") as f:
                    codes.update(pat.findall(f.read()))
        self.assertIn("leaving", codes)
        self.assertIn("no_sdw", codes)
        self.assertEqual(sorted(c for c in codes if c not in msg.E), [])

    def test_leaving(self):
        self.assertIs(cl.error_from(503, {"error": "leaving", "message": "x"}).__class__, cl.Unavailable)
        for lang, word in (("ja", "DC Toolbox"), ("en", "going back to the DC Toolbox menu")):
            msg.set_lang(lang)
            self.assertIn(word, msg.describe_error("leaving", "", {"message": "x"}))
        msg.set_lang("ja")
        self.assertNotEqual(msg.describe_error("leaving"), "leaving")

    def test_no_sdw_leads_with_the_dc_message(self):
        for lang in ("ja", "en"):
            msg.set_lang(lang)
            s = msg.describe_error("no_sdw", "not NetGD: 52 00 reports another GDEMU firmware")
            self.assertTrue(s.startswith("not NetGD: 52 00"), s)
            s = msg.describe_error("no_sdw", "", {"message": "no answer to 52 00"})
            self.assertTrue(s.startswith("no answer to 52 00"), s)
            self.assertEqual(msg.describe_error("no_sdw"), msg.E["no_sdw"][lang == "en"])


if __name__ == "__main__":
    unittest.main()


class KeepAliveTest(unittest.TestCase):
    """The transport against a keep-alive server (netgd-mgr since 2026-12-04): one connection per thread, 16 KiB PUT
    ranges, and a kept connection the server has closed in the meantime is reopened without an error."""

    def setUp(self):
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        test = self
        self.nconn, self.puts, self.close_after = 0, [], 0

        class H(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *a):
                pass

            def setup(self):
                BaseHTTPRequestHandler.setup(self)
                test.nconn += 1

            def _answer(self, body):
                data = body.encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                self.wfile.flush()
                if test.close_after:                   # an idle limit: closed without saying so
                    test.close_after -= 1
                    self.close_connection = True

            def do_GET(self):
                self._answer('{"ok": true}')

            def do_PUT(self):
                n = int(self.headers["Content-Length"])
                body = self.rfile.read(n)
                test.puts.append(len(body))
                q = self.path.split("?", 1)[1]
                kv = dict(p.split("=", 1) for p in q.split("&"))
                have = int(kv["offset"]) + len(body)
                self._answer('{"have": %d, "complete": %s}' % (have, "true" if have == int(kv["size"]) else "false"))

        self.srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.th = threading.Thread(target=self.srv.serve_forever, daemon=True)
        self.th.start()
        self.c = cl.NetgdClient("127.0.0.1", self.srv.server_address[1], timeout=10, retries=0)

    def tearDown(self):
        self.c.close()
        self.srv.shutdown()
        self.srv.server_close()

    def test_one_connection_and_16k_ranges(self):
        data = pattern(5 * 16384 + 100, 9)
        r = self.c.write_file("/ka.bin", data, len(data))
        self.assertTrue(r["complete"])
        self.assertEqual(self.puts, [16384] * 5 + [100])
        for _ in range(3):
            self.c.request("GET", "/api/info")
        self.assertEqual(self.nconn, 1)            # nine requests, one TCP connection

    def test_stale_connection_is_reopened(self):
        self.c.request("GET", "/api/info")
        self.close_after = 1                            # the next answer, then the server closes
        self.c.request("GET", "/api/info")
        time.sleep(0.2)
        self.assertEqual(self.c.request("GET", "/api/info"), {"ok": True})     # no ConnectError
        self.assertEqual(self.nconn, 2)

    def test_keep_alive_off(self):
        c = cl.NetgdClient("127.0.0.1", self.srv.server_address[1], timeout=10, retries=0, keep_alive=False)
        for _ in range(3):
            c.request("GET", "/api/info")
        self.assertEqual(self.nconn, 3)
