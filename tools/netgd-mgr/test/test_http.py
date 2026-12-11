"""HTTP test of netgd-mgr's host build (build/netgd-mgr-host): a FAT32 image made from tools/mksdcard's --small
card, the server started on 127.0.0.1 in dcload mode (/pc/ = a temp folder), and the API exercised with plain
http.client (one request per connection, as the DC answers).  Python 3 standard library only.

    python test/test_http.py            (after: make -f Makefile.host)
"""
import http.client
import io
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import zlib
from urllib.parse import quote

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.dirname(HERE)
REPO = os.path.dirname(os.path.dirname(TOOL))
EXE = os.path.join(TOOL, "build", "netgd-mgr-host" + (".exe" if os.name == "nt" else ""))
MKSD = os.path.join(REPO, "tools", "mksdcard", "mksdcard.py")
sys.path.insert(0, os.path.join(REPO, "tools", "netgd-recv", "test"))
import fatcheck   # noqa: E402  (LOG R233: the card is checked after every test)


def crc(b, v=0):
    return zlib.crc32(b, v) & 0xFFFFFFFF


def hx(v):
    return "%08X" % v


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def pattern(n, seed):
    base = bytes((i * 7 + seed) & 0xFF for i in range(251))
    return (base * (n // 251 + 1))[:n]


class Srv(object):
    def __init__(self, port):
        self.port = port

    def req(self, method, path, body=None, headers=None, raw=False):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        h = dict(headers or {})
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
            h["Content-Type"] = "application/json"
        c.request(method, path, body=body, headers=h)
        r = c.getresponse()
        data = r.read()
        hdrs = dict((k.lower(), v) for k, v in r.getheaders())
        c.close()
        if raw:
            return r.status, data, hdrs
        try:
            return r.status, json.loads(data.decode("ascii")) if data else None
        except ValueError:
            return r.status, data

    def put_range(self, path, data, **hdr):
        h = {"X-CRC32": hx(crc(data))}
        h.update(hdr)
        return self.req("PUT", path, data, h)

    def wait_job(self, jid, timeout=60):
        t0 = time.time()
        while time.time() - t0 < timeout:
            st, j = self.req("GET", "/api/jobs/" + jid)
            if j["state"] not in ("running", "pulling", "verifying"):
                return j
            time.sleep(0.05)
        raise AssertionError("job %s did not finish" % jid)

    def wait_approval(self, aid, timeout=20):
        t0 = time.time()
        while time.time() - t0 < timeout:
            st, a = self.req("GET", "/api/approvals/" + aid)
            if a["state"] not in ("waiting", "approved"):
                return a
            time.sleep(0.05)
        raise AssertionError("approval %s did not finish" % aid)


def manifest(image, files, desc, typ="gdi"):
    lines = ["NETGD-MANIFEST 1", "image " + image, "type " + typ, "descriptor " + desc]
    for name, data in files:
        lines.append("file %d %s %s" % (len(data), hx(crc(data)), name))
    lines.append("end")
    return "\n".join(lines) + "\n"


class HttpTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not os.path.exists(EXE):
            raise unittest.SkipTest("build the host server first: make -f Makefile.host")
        cls.tmp = tempfile.mkdtemp(prefix="netgd_mgr_")
        cls.pc = os.path.join(cls.tmp, "pc")
        os.makedirs(cls.pc)
        card = os.path.join(cls.tmp, "card")
        subprocess.check_call([sys.executable, MKSD, card, "--small"], stdout=subprocess.DEVNULL)
        cls.img = os.path.join(cls.tmp, "sd.img")
        subprocess.check_call([EXE, "mkimage", cls.img, "96", "1024"])
        subprocess.check_call([EXE, "import", cls.img, card])
        cls.port = free_port()
        cls.log = open(os.path.join(cls.tmp, "server.log"), "w")
        cls.proc = subprocess.Popen([EXE, "serve", cls.img, "--port", str(cls.port), "--mode", "dcload", "--pc-root",
                                     cls.pc, "--keepalive-ms", "200"], stdout=cls.log, stderr=subprocess.STDOUT)
        cls.s = Srv(cls.port)
        for _ in range(100):
            try:
                cls.s.req("GET", "/api/info")
                break
            except OSError:
                time.sleep(0.1)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "proc", None):
            cls.proc.kill()
            cls.proc.wait()
            cls.log.close()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def tearDown(self):
        """LOG R233: after every test the card (as the server left it on disk) passes an independent FAT check: no
        structural error, both FAT copies equal, no lost clusters.  Tests that leave an upload in flight end it."""
        fc = fatcheck.Fat32(self.img)
        self.assertEqual(fc.errors, [], "FAT check after %s" % self.id())
        self.assertEqual(fc.fat_mismatch(), 0, "FAT copies differ after %s" % self.id())
        self.assertEqual(fc.lost_clusters(), 0, "lost clusters after %s" % self.id())

    # the tests run in name order on one server and one card

    def test_00_info_idle(self):
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(st, 200)
        self.assertEqual(i["app"], "netgd-mgr")
        self.assertEqual(i["mode"], "dcload")
        self.assertTrue(i["pc_sources"])
        self.assertEqual(i["session"]["state"], "idle")
        self.assertIsNone(i["sd"])
        self.assertEqual(i["limits"]["max_range_bytes"], 1 << 20)
        self.assertEqual([v["present"] for v in i["vmu"]], [False] * 8)
        st, _ = self.s.req("OPTIONS", "/api/sd/file")
        self.assertEqual(st, 204)

    def test_00b_debug_boot(self):
        # the G1 bus protection (2 = failed, as after a MIL-CD boot) is lifted at start-up, before any thread
        st, d = self.s.req("GET", "/api/debug")
        self.assertEqual(st, 200, d)
        self.assertEqual(d["bus"]["now"], 3)
        self.assertEqual((d["bus"]["boot"]["before"], d["bus"]["boot"]["after"]), (2, 3))
        self.assertIsNone(d["bus"]["arm"])
        self.assertIsNone(d["last_fail"])
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertTrue(any("G1 bus (3=ok): boot 2->3" in l for l in scr["lines"]), scr)

    def test_01_ls_arms(self):
        st, ls = self.s.req("GET", "/api/sd/ls?path=/&classify=1")
        self.assertEqual(st, 200, ls)
        names = {e["name"]: e for e in ls["entries"]}
        for n in ("01", "02", "03", "04", "05", "06", "07"):
            self.assertIn(n, names)
        self.assertTrue(names["01"]["protected"])
        self.assertEqual(names["03"]["class"], "complete")
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(i["session"]["state"], "armed")
        self.assertEqual(i["sd"]["fs"], "FAT32")
        self.assertIn("/01", i["guard"]["protected"])
        st, sim = self.s.req("GET", "/api/test/sim")
        self.assertEqual(sim["session"], 1)

    def test_01c_titles(self):
        # mksdcard's IP.BIN titles: GDI track 3 (03), a GDI whose high-density area starts at track 6 (06), CDIs with
        # an audio session then the data session (04, 05; Mode 2 stored as 2336 bytes)
        st, ls = self.s.req("GET", "/api/sd/ls?path=/&titles=1")
        self.assertEqual(st, 200, ls)
        names = {e["name"]: e for e in ls["entries"]}
        for n in ("03", "04", "05", "06"):
            self.assertEqual(names[n]["title"], "NETGD PROBE " + n, names[n])
        self.assertTrue(all("title" not in e for e in ls["entries"] if e["type"] == "file"))
        st, t = self.s.req("GET", "/api/sd/title?path=/04")
        self.assertEqual(st, 200, t)
        self.assertEqual((t["title"], t["source"], t["kind"]), ("NETGD PROBE 04", "ip.bin", "cdi"))
        self.assertEqual((t["ipbin"]["product"], t["ipbin"]["version"], t["ipbin"]["region"], t["ipbin"]["date"]),
                         ("T-NETGD", "V1.000", "JUE", "20260101"))
        st, t = self.s.req("GET", "/api/sd/title?path=/03")
        self.assertEqual((t["title"], t["kind"], t["image"]), ("NETGD PROBE 03", "gdi", "disc.gdi"))
        st, b = self.s.req("GET", "/api/sd/title?path=/nope")
        self.assertEqual((st, b["error"]), (404, "not_found"))

    def test_01b_debug_after_arm(self):
        st, d = self.s.req("GET", "/api/debug")
        self.assertEqual(st, 200, d)
        self.assertEqual((d["bus"]["arm"]["before"], d["bus"]["arm"]["after"]), (3, 3))
        self.assertGreaterEqual(d["version"]["tries"], 1)
        self.assertEqual(d["version"]["fails"], 0)
        ver = [t for t in d["trace"] if t["pkt"].startswith("E0 03")]
        self.assertTrue(ver, d)
        self.assertEqual((ver[0]["step"], ver[0]["rc"]), ("done", 0))
        self.assertLessEqual(len(d["trace"]), 8)
        self.assertEqual(d["trace"][-1]["seq"], d["seq"])

    def test_02_guard(self):
        st, b = self.s.req("DELETE", "/api/sd/file?path=/01&recursive=1")
        self.assertEqual((st, b["error"], b["reason"]), (403, "protected", "menu"))
        st, b = self.s.req("DELETE", "/api/sd/file?path=/")
        self.assertEqual((st, b["reason"]), (403, "root"))
        st, b = self.s.put_range("/api/sd/file?path=/NETGD.OGF&offset=0&size=1", b"x")
        self.assertEqual((st, b["reason"]), (403, "system_file"))
        st, b = self.s.req("GET", "/api/sd/ls?path=" + quote("/a/../b"))
        self.assertEqual((st, b["error"]), (400, "bad_path"))
        st, b = self.s.req("POST", "/api/sd/rename", {"from": "/03", "to": "/01/x"})
        self.assertEqual((st, b["error"]), (403, "protected"))

    def test_03_upload_ranges(self):
        data = pattern(700 * 1024 + 123, 3)
        path = "/03/big.bin"
        rng = 256 * 1024
        off = 0
        while off < len(data):
            chunk = data[off:off + rng]
            hdr = {"X-File-CRC32": hx(crc(data))} if off + len(chunk) == len(data) else {}
            st, b = self.s.put_range("/api/sd/file?path=%s&offset=%d&size=%d" % (quote(path), off, len(data)), chunk, **hdr)
            self.assertIn(st, (200, 201), b)
            off += len(chunk)
            if off == rng:      # a resume at the wrong place is refused with where the DC is
                st, b2 = self.s.put_range("/api/sd/file?path=%s&offset=%d&size=%d" % (quote(path), 0 + 512, len(data)), b"z")
                self.assertEqual((st, b2["error"], b2["have"]), (409, "offset_mismatch", rng))
        self.assertEqual(st, 201)
        self.assertTrue(b["complete"])
        self.assertEqual(b["crc32"], hx(crc(data)))
        got = b""
        while len(got) < len(data):
            st, body, h = self.s.req("GET", "/api/sd/file?path=%s&offset=%d&length=%d" % (quote(path), len(got), 300000), raw=True)
            self.assertEqual(st, 200)
            self.assertEqual(h["x-crc32"], hx(crc(body)))
            self.assertEqual(int(h["x-file-size"]), len(data))
            got += body
        self.assertEqual(got, data)
        st, b = self.s.put_range("/api/sd/file?path=/03/c.bin&offset=0&size=4", b"abcd", **{"X-CRC32": "00000000"})
        self.assertEqual((st, b["error"]), (422, "crc_mismatch"))

    def _put(self, path, data, off, n, **hdr):
        return self.s.put_range("/api/sd/file?path=%s&offset=%d&size=%d&overwrite=1" % (quote(path), off, len(data)),
                                data[off:off + n], **hdr)

    def test_03b_upload_large_direct(self):
        """LOG R231: a file of 1 MiB or more is allocated as one run at its first range and written by sector, the
        ranges gathered into 128 KiB card writes.  Ranges of any size (not multiples of 512), the resume answer, the
        X-File-CRC32 check and the ~NGTMP.$$$ rename work as on the FIL path; a smaller file still takes the FIL path."""
        st, _ = self.s.req("POST", "/api/sd/mkdir?path=/30")
        self.assertEqual(st, 201)
        data = pattern(3 * 1024 * 1024 + 777, 9)
        path = "/30/Some Game (Japan) (Track 3).bin"
        st, sim0 = self.s.req("GET", "/api/test/sim")
        sizes = [16384, 10000, 70001, 131072 + 5, 512, 1 << 20]
        off, k, mismatch_done = 0, 0, False
        while off < len(data):
            n = min(sizes[k % len(sizes)], len(data) - off)
            k += 1
            last = off + n == len(data)
            if last and not mismatch_done:
                # a wrong whole-file CRC drops the upload: nothing is renamed, the next range is told to start over
                st, b = self._put(path, data, off, n, **{"X-File-CRC32": hx(crc(data) ^ 1)})
                self.assertEqual((st, b["error"]), (422, "file_crc_mismatch"), b)
                self.assertEqual(self.s.req("GET", "/api/sd/stat?path=%s" % quote(path))[0], 404)
                st, b = self._put(path, data, off, n)
                self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 0))
                mismatch_done, off, k = True, 0, 0
                continue
            hdr = {"X-File-CRC32": hx(crc(data))} if last else {}
            st, b = self._put(path, data, off, n, **hdr)
            self.assertIn(st, (200, 201), b)
            off += n
            if k == 3 and not mismatch_done:
                st, sim = self.s.req("GET", "/api/test/sim")
                self.assertEqual(sim["put_direct"], sim0["put_direct"] + 1, sim)
                # the target does not exist until the last range (ls never lists ~NGTMP.$$$)
                st, ls = self.s.req("GET", "/api/sd/ls?path=/30")
                self.assertEqual(ls["entries"], [])
                # the resume answer counts what is gathered in RAM too
                st, b2 = self._put(path, data, 512, 1)
                self.assertEqual((st, b2["error"], b2["have"]), (409, "offset_mismatch", off))
        self.assertEqual(st, 201, b)
        self.assertEqual((b["crc32"], b["size"]), (hx(crc(data)), len(data)))
        st, ls = self.s.req("GET", "/api/sd/ls?path=/30")
        self.assertEqual([e["name"] for e in ls["entries"]], ["Some Game (Japan) (Track 3).bin"])
        got = b""
        while len(got) < len(data):
            st, body, h = self.s.req("GET", "/api/sd/file?path=%s&offset=%d&length=%d" % (quote(path), len(got), 1 << 20),
                                     raw=True)
            self.assertEqual(st, 200)
            got += body
        self.assertEqual(got, data)
        st, r = self.s.req("POST", "/api/sd/verify", {"path": path, "crc32": hx(crc(data))})
        self.assertEqual(st, 202, r)
        v = self.s.wait_job(r["job"])
        self.assertTrue(v["result"]["ok"], v)
        # 16 KiB ranges of a 2 MiB file: after the first range (the allocation) only data sectors are written, in
        # 128 KiB commands, until the rename
        data2 = pattern(2 * 1024 * 1024, 4)
        st, sim0 = self.s.req("GET", "/api/test/sim")
        st, b = self._put("/30/b.bin", data2, 0, 16384)
        st, sim1 = self.s.req("GET", "/api/test/sim")
        for off in range(16384, len(data2) - 16384, 16384):
            st, b = self._put("/30/b.bin", data2, off, 16384)
            self.assertEqual(st, 200, b)
        st, sim2 = self.s.req("GET", "/api/test/sim")
        self.assertEqual(sim1["put_direct"], sim0["put_direct"] + 1)
        self.assertEqual(sim2["sector_writes"] - sim1["sector_writes"], (len(data2) - 128 * 1024) // 512)
        self.assertEqual(sim2["cmd_writes"] - sim1["cmd_writes"], len(data2) // (128 * 1024) - 1)
        st, b = self._put("/30/b.bin", data2, len(data2) - 16384, 16384, **{"X-File-CRC32": hx(crc(data2))})
        self.assertEqual(st, 201, b)
        # a file below 1 MiB keeps the FIL path
        small = pattern(300000, 5)
        st, b = self._put("/30/small.bin", small, 0, len(small), **{"X-File-CRC32": hx(crc(small))})
        self.assertEqual(st, 201, b)
        st, sim3 = self.s.req("GET", "/api/test/sim")
        self.assertEqual((sim3["put_fil"], sim3["put_direct"]), (sim2["put_fil"] + 1, sim2["put_direct"]))
        # a file spanning more than 128 FAT sectors (16 MiB on this card's 1 KiB clusters) is allocated in one run only
        # for a client that says it waits for the allocation (contig=1); otherwise the FIL path
        big = pattern(17 * 1024 * 1024 + 3, 2)
        for flag, path_used in (("", "put_fil"), ("&contig=1", "put_direct")):
            st, s0 = self.s.req("GET", "/api/test/sim")
            off = 0
            while off < len(big):
                n = min(1 << 20, len(big) - off)
                hdr = {"X-File-CRC32": hx(crc(big))} if off + n == len(big) else {}
                st, b = self.s.put_range("/api/sd/file?path=/30/big.bin&offset=%d&size=%d&overwrite=1%s"
                                         % (off, len(big), flag if off == 0 else ""), big[off:off + n], **hdr)
                self.assertIn(st, (200, 201), b)
                off += n
            self.assertEqual(b["crc32"], hx(crc(big)))
            st, s1 = self.s.req("GET", "/api/test/sim")
            self.assertEqual(s1[path_used], s0[path_used] + 1, (flag, s0, s1))
        st, r = self.s.req("POST", "/api/sd/verify", {"path": "/30/big.bin", "crc32": hx(crc(big))})
        self.assertTrue(self.s.wait_job(r["job"])["result"]["ok"])
        self.assertEqual(self.s.req("DELETE", "/api/sd/file?path=/30&recursive=1")[0], 200)

    def test_03c_image_job_drops_upload_in_its_folder(self):
        """an image job that empties a folder forgets a plain upload into it first (its ~NGTMP.$$$ is written by
        sector: the freed clusters must not be written afterwards)"""
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/31")[0], 201)
        data = pattern(1536 * 1024, 6)
        st, b = self._put("/31/x.bin", data, 0, 16384)
        self.assertEqual(st, 200, b)
        files = [("disc.cdi", pattern(4096, 1))]
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("31", files, "disc.cdi", "cdi"),
                                                     "mode": "overwrite"})
        self.assertIn(st, (200, 201), j)
        st, b = self._put("/31/x.bin", data, 16384, 16384)
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 0))
        self.s.req("DELETE", "/api/jobs/%s" % j["job"])
        self.assertEqual(self.s.req("DELETE", "/api/sd/file?path=/31&recursive=1")[0], 200)

    def test_03d_dropped_fil_upload_loses_no_clusters(self):
        """LOG R233: a FIL-path upload (below 1 MiB) that is dropped without its tmp being removed at once (DELETE of
        the tmp itself, an image job emptying the folder) is closed first: FatFs writes the tmp's entry (size, first
        cluster) only at f_sync, so its chain was lost for good (tearDown's FAT check counts lost clusters)"""
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/33")[0], 201)
        data = pattern(500 * 1024, 7)
        for off in (0, 16384, 32768):
            st, b = self._put("/33/x.bin", data, off, 16384)
            self.assertEqual(st, 200, b)
        # R233: the resume answer of the same name with another size is 0 (a changed file starts over)
        st, b = self.s.put_range("/api/sd/file?path=/33/x.bin&offset=1&size=%d" % (len(data) + 1), b"z")
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 0))
        st, b = self.s.put_range("/api/sd/file?path=/33/x.bin&offset=1&size=%d" % len(data), b"z")
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 49152))
        st, b = self.s.req("DELETE", "/api/sd/file?path=/33/~NGTMP.$$$")
        self.assertEqual(st, 200, b)
        st, b = self._put("/33/x.bin", data, 49152, 16384)
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 0))
        fc = fatcheck.Fat32(self.img)
        self.assertEqual(fc.lost_clusters(), 0)
        for off in (0, 16384, 32768):
            st, b = self._put("/33/x.bin", data, off, 16384)
            self.assertEqual(st, 200, b)
        files = [("disc.cdi", pattern(4096, 1))]
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("33", files, "disc.cdi", "cdi"),
                                                     "mode": "overwrite"})
        self.assertIn(st, (200, 201), j)
        self.s.req("DELETE", "/api/jobs/%s" % j["job"])
        fc = fatcheck.Fat32(self.img)
        self.assertEqual(fc.lost_clusters(), 0)
        self.assertEqual(self.s.req("DELETE", "/api/sd/file?path=/33&recursive=1")[0], 200)

    def test_04_mkdir_rename_delete(self):
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/w/x/y&parents=1")[0], 201)
        self.assertEqual(self.s.put_range("/api/sd/file?path=/w/x/f.txt&offset=0&size=3", b"abc")[0], 201)
        st, b = self.s.req("POST", "/api/sd/rename", {"from": "/w/x/f.txt", "to": "/w/g.txt"})
        self.assertEqual(st, 200, b)
        st, b = self.s.req("GET", "/api/sd/stat?path=/w/g.txt")
        self.assertEqual((st, b["size"]), (200, 3))
        st, b = self.s.req("DELETE", "/api/sd/file?path=/w")
        self.assertEqual((st, b["error"]), (409, "not_empty"))
        st, b = self.s.req("DELETE", "/api/sd/file?path=/w&recursive=1")
        self.assertEqual(st, 200, b)
        self.assertEqual(b["deleted"], {"files": 1, "dirs": 3})
        self.assertEqual(self.s.req("GET", "/api/sd/stat?path=/w")[0], 404)

    def _send_image(self, folder, files, desc, sources=None, mode="resume", stop_after=None, typ="gdi"):
        m = manifest(folder, files, desc, typ)
        body = {"manifest": m, "mode": mode}
        if sources:
            body["sources"] = sources
        st, j = self.s.req("POST", "/api/sd/image", body)
        self.assertIn(st, (200, 201), j)
        jid = j["job"]
        sent = 0
        while j["state"] in ("transfer", "pulling"):
            if j["state"] == "pulling":
                j = self.s.wait_job(jid)
                continue
            i = j["next"]
            f = j["files"][i]
            if f["src"] == "pc":
                st, r = self.s.req("POST", "/api/sd/image/%s/pull" % jid)
                self.assertEqual(st, 202, r)
                j = self.s.wait_job(jid)
                continue
            data = files[i][1]
            off = f["have"]
            n = min(64 * 1024, len(data) - off)
            st, j = self.s.put_range("/api/sd/image/%s/data?index=%d&offset=%d" % (jid, i, off), data[off:off + n])
            self.assertEqual(st, 200, j)
            sent += 1
            if stop_after is not None and sent >= stop_after:
                return jid, j
        self.assertEqual(j["state"], "written", j)
        st, r = self.s.req("POST", "/api/sd/image/%s/commit" % jid, {"verify": True})
        self.assertEqual(st, 202, r)
        j = self.s.wait_job(jid)
        return jid, j

    def test_05_image_http(self):
        files = [("disc.gdi", b"3\n1 0 4 2352 track01.bin 0\n"), ("track01.bin", pattern(300000, 1)),
                 ("track02.raw", pattern(2352 * 40, 2)), ("empty.txt", b"")]
        jid, j = self._send_image("20", files, "disc.gdi")
        self.assertEqual(j["state"], "complete", j)
        self.assertTrue(j["result"]["verified"])
        st, ls = self.s.req("GET", "/api/sd/ls?path=/20")
        names = sorted(e["name"] for e in ls["entries"])
        self.assertIn("DISC.GDI", names)
        self.assertNotIn("NETGD.CKP", names)
        st, p = self.s.req("GET", "/api/sd/probe?path=/20")
        self.assertEqual((p["class"], p["has_mf"], p["ckp"]), ("complete", True, None))
        st, r = self.s.req("POST", "/api/sd/verify", {"path": "/20"})
        self.assertEqual(st, 202)
        v = self.s.wait_job(r["job"])
        self.assertEqual(v["state"], "done", v)
        self.assertTrue(v["result"]["ok"], v)
        st, sim = self.s.req("GET", "/api/test/sim")
        self.assertGreater(sim["verify_calls"], 0)      # contiguous files were checked by the firmware's VERIFY
        self.assertEqual(sim["violations"], 0)
        # the same image again: already complete
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("20", files, "disc.gdi")})
        self.assertEqual((st, j["state"]), (200, "complete"))
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("20", files, "disc.gdi"), "mode": "new"})
        self.assertEqual((st, j["error"]), (409, "exists"))

    def test_05c_image_cue(self):
        """a Redump cue/bin set as an image job (LOG R230): long .bin names kept, the .cue written as DISC.NGP and
        renamed to DISC.CUE only at the commit, NETGD.MF for resume and the folder verify"""
        st, i = self.s.req("GET", "/api/info")
        self.assertIn("cue", i["image_types"])
        t1, t2 = "Game (Japan) (Track 1).bin", "Game (Japan) (Track 2).bin"
        cue = ('FILE "%s" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n'
               'FILE "%s" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 01 00:00:00\r\n' % (t1, t2)).encode("ascii")
        files = [(t1, pattern(2352 * 100, 7)), (t2, pattern(2352 * 60, 8)), ("name.txt", b"Game\n"), ("disc.cue", cue)]
        jid, j = self._send_image("22", files, "disc.cue", typ="cue", stop_after=2)
        self.assertEqual(j["state"], "transfer", j)
        st, ls = self.s.req("GET", "/api/sd/ls?path=/22")
        names = sorted(e["name"] for e in ls["entries"])
        self.assertIn("DISC.NGP", names)
        self.assertNotIn("DISC.CUE", names)         # the firmware sees no image while the set is incomplete
        st, j2 = self.s.req("DELETE", "/api/jobs/" + jid)
        st, p = self.s.req("GET", "/api/sd/probe?path=/22")
        self.assertEqual((p["class"], p["has_mf"]), ("partial", True))
        jid, j = self._send_image("22", files, "disc.cue", typ="cue")
        self.assertEqual(j["state"], "complete", j)
        self.assertTrue(j["resumed"])
        self.assertTrue(j["result"]["verified"])
        st, ls = self.s.req("GET", "/api/sd/ls?path=/22")
        names = sorted(e["name"] for e in ls["entries"])
        self.assertEqual(names, sorted(["DISC.CUE", t1, t2, "NETGD.MF", "name.txt"]))
        st, body, h = self.s.req("GET", "/api/sd/file?path=/22/DISC.CUE", raw=True)
        self.assertEqual(body, cue)
        st, p = self.s.req("GET", "/api/sd/probe?path=/22")
        self.assertEqual((p["class"], p["has_mf"], p["ckp"]), ("complete", True, None))
        st, r = self.s.req("POST", "/api/sd/verify", {"path": "/22"})
        v = self.s.wait_job(r["job"])
        self.assertTrue(v["result"]["ok"], v)
        st, t = self.s.req("GET", "/api/sd/title?path=/22")
        self.assertEqual(t["kind"], "cue", t)
        # the same set again: already complete; a manifest with an alias-shaped name is refused
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("22", files, "disc.cue", "cue")})
        self.assertEqual((st, j["state"]), (200, "complete"))
        bad = files[:1] + [("TRACK0~1.BIN", b"x")] + files[3:]
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("23", bad, "disc.cue", "cue")})
        self.assertEqual((st, j["error"]), (422, "bad_manifest"))

    def test_06_image_pc_and_resume(self):
        a, b = pattern(500000, 5), pattern(200000, 6)
        os.makedirs(os.path.join(self.pc, "g"), exist_ok=True)
        with open(os.path.join(self.pc, "g", "t1.bin"), "wb") as f:
            f.write(a)
        files = [("game.gdi", b"2\n"), ("t1.bin", a), ("t2.bin", b)]
        src = ["http", "pc:/pc/g/t1.bin", "http"]
        jid, j = self._send_image("21", files, "game.gdi", sources=src, stop_after=1)
        self.assertEqual((j["state"], j["next"]), ("transfer", 1))
        st, j2 = self.s.req("DELETE", "/api/jobs/" + jid)
        self.assertEqual(j2["state"], "stopped")
        st, p = self.s.req("GET", "/api/sd/probe?path=/21")
        self.assertEqual((p["class"], p["ckp"]["state"], p["ckp"]["files_done"]), ("partial", 2, 1))
        jid, j = self._send_image("21", files, "game.gdi", sources=src)
        self.assertEqual(j["state"], "complete", j)
        st, body, h = self.s.req("GET", "/api/sd/file?path=/21/t1.bin", raw=True)
        self.assertEqual(body, a[:1 << 20])
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": manifest("01", files, "game.gdi")})
        self.assertEqual((st, j["error"]), (403, "protected"))
        st, j = self.s.req("POST", "/api/sd/image", {"manifest": "NETGD-MANIFEST 1\nimage x\nend\n"})
        self.assertEqual((st, j["error"]), (422, "bad_manifest"))

    def test_07_gdemu_ini_approval(self):
        data = b"reset_goto = 0\n"
        st, b = self.s.put_range("/api/sd/file?path=/GDEMU.INI&offset=0&size=%d" % len(data), data)
        self.assertEqual((st, b["error"]), (403, "readonly"))
        st, ev = self.s.req("GET", "/api/events")
        seq = ev["seq"]
        st, b = self.s.put_range("/api/sd/file?path=/GDEMU.INI&offset=0&size=%d&force=1" % len(data), data)
        self.assertEqual((st, b["pending"]), (202, "approval"))
        aid = b["approval"]
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertTrue(any("APPROVAL" in l for l in scr["lines"]), scr)
        self.s.req("POST", "/api/test/button?b=A")
        a = self.s.wait_approval(aid)
        self.assertEqual((a["state"], a["status"]), ("done", 201), a)
        self.assertTrue(a["result"]["complete"])
        st, ev = self.s.req("GET", "/api/events?since=%d&timeout=2" % seq)
        self.assertTrue(any(e["type"] == "approval" and e["approval"] == aid and e["state"] == "done" for e in ev["events"]), ev)
        st, body, h = self.s.req("GET", "/api/sd/file?path=/GDEMU.INI", raw=True)
        self.assertEqual(body, data)
        st, b = self.s.req("DELETE", "/api/sd/file?path=/GDEMU.INI&force=1")
        self.assertEqual(st, 202)
        self.s.req("POST", "/api/test/button?b=B")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["state"], a["status"], a["error"]["error"]), ("denied", 403, "denied"))

    def test_08_big_delete_needs_a(self):
        self.s.req("POST", "/api/sd/mkdir?path=/many")
        for i in range(66):
            self.assertEqual(self.s.put_range("/api/sd/file?path=/many/f%02d&offset=0&size=1" % i, b"x")[0], 201)
        st, b = self.s.req("DELETE", "/api/sd/file?path=/many&recursive=1")
        self.assertEqual((st, b["pending"]), (202, "approval"), b)
        self.s.req("POST", "/api/test/button?b=A")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["status"], a["result"]["deleted"]["files"]), (200, 66), a)

    def test_09_lost_and_rearm(self):
        st, b = self.s.req("POST", "/api/test/lose_arm")
        self.assertEqual(b["state"], "lost")
        st, b = self.s.req("GET", "/api/sd/ls?path=/")
        self.assertEqual((st, b["error"]), (409, "rearm_needed"))
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(i["session"]["lost_reason"], "not_armed")
        st, b = self.s.req("POST", "/api/session/arm")
        self.assertEqual((st, b["session"]["state"]), (200, "armed"))
        self.assertEqual(self.s.req("GET", "/api/sd/stat?path=/20")[0], 200)

    def test_10_vmu(self):
        st, ev = self.s.req("GET", "/api/events")
        seq = ev["seq"]
        self.s.req("POST", "/api/test/vmu?slot=a1")
        self.s.req("POST", "/api/test/vmu?slot=b1")
        st, ev = self.s.req("GET", "/api/events?since=%d&timeout=2" % seq)
        self.assertTrue(any(e["type"] == "vmu" and e["slot"] == "a1" and e["present"] for e in ev["events"]), ev)
        st, v = self.s.req("GET", "/api/vmu")
        slots = {x["slot"]: x for x in v["slots"]}
        self.assertTrue(slots["a1"]["present"] and slots["a1"]["formatted"])
        self.assertFalse(slots["c1"]["present"])
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(len(i["vmu"]), 8)
        st, body, h = self.s.req("GET", "/api/vmu/a1", raw=True)
        self.assertEqual(st, 200)
        etag = h["etag"].strip('"')
        self.assertEqual(json.loads(body)["files"], [])
        data = pattern(1024, 4)
        st, b = self.s.req("PUT", "/api/vmu/a1/file/TESTSAVE?fmt=raw", data)
        self.assertEqual((st, b["error"]), (428, "if_match_required"))
        st, b = self.s.req("PUT", "/api/vmu/a1/file/TESTSAVE?fmt=raw", data, {"If-Match": '"00000000"'})
        self.assertEqual((st, b["error"]), (412, "etag_mismatch"))
        st, b = self.s.req("PUT", "/api/vmu/a1/file/TESTSAVE?fmt=raw", data, {"If-Match": '"%s"' % etag})
        self.assertEqual((st, b["pending"], b["op"]), (202, "approval", "vmu.put_file"), b)
        # the DC screen of a VMU write: the countdown, the question whole, the two buttons; nothing too wide
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertRegex(scr["lines"][7], r"^APPROVAL NEEDED \((\d+) s left\):$")
        self.assertEqual(scr["lines"][8] + scr["lines"][9], "Write to VMU a1 file TESTSAVE (4 blocks)?")
        self.assertIn("A: approve", scr["lines"][10])
        self.assertIn("B: deny", scr["lines"][10])
        self.assertEqual(scr["overflow"], 0, scr)
        self.s.req("POST", "/api/test/button?b=A")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["state"], a["status"]), ("done", 200), a)
        self.assertEqual((a["result"]["slot"], a["result"]["name"], a["result"]["blocks"] > 0), ("a1", "TESTSAVE", True))
        etag2 = a["result"]["etag"]
        st, body, h = self.s.req("GET", "/api/vmu/a1/file/TESTSAVE?fmt=raw", raw=True)
        self.assertEqual((st, body[:len(data)]), (200, data))
        self.assertEqual(h["etag"].strip('"'), etag2)
        st, b = self.s.req("PUT", "/api/vmu/a1/file/TESTSAVE?fmt=raw", data, {"If-Match": etag2})
        self.assertEqual((st, b["error"]), (409, "exists"))
        st, b = self.s.req("DELETE", "/api/vmu/a1/file/TESTSAVE", None, {"If-Match": etag2})
        self.assertEqual(st, 202)
        self.s.req("POST", "/api/test/button?b=B")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["state"], a["error"]["error"]), ("denied", "denied"))
        st, body, h = self.s.req("GET", "/api/vmu/b1", raw=True)
        self.s.req("POST", "/api/test/button?b=START")              # allow all this boot
        try:
            st, b = self.s.req("POST", "/api/vmu/a1/copy", {"to": "b1", "names": ["TESTSAVE"]},
                               {"If-Match": h["etag"]})
            self.assertEqual(st, 200, b)
            self.assertEqual((b["slot"], b["copied"]), ("b1", 1))
        finally:
            self.s.req("POST", "/api/test/button?b=START")
        st, b = self.s.req("GET", "/api/vmu/d2")
        self.assertEqual((st, b["error"], b["slot"]), (404, "no_vmu", "d2"))

    def test_10b_vmu_hotplug_and_bad_vmu(self):
        # HW 2026-12-05: a VMU plugged into A2 while running; an odd VMU.  Nobody asks: the worker's own look (twice
        # a second) finds a VMU plugged in later, says so in an event and on the screen's VMU row
        st, ev = self.s.req("GET", "/api/events")
        seq = ev["seq"]
        self.s.req("POST", "/api/test/vmu?slot=a2&quiet=1")
        st, ev = self.s.req("GET", "/api/events?since=%d&timeout=5" % seq)
        self.assertTrue(any(e["type"] == "vmu" and e["slot"] == "a2" and e["present"] for e in ev["events"]), ev)
        st, v = self.s.req("GET", "/api/vmu")
        self.assertTrue({x["slot"]: x for x in v["slots"]}["a2"]["present"])
        # a VMU that cannot be read: present, not readable, 503 for its contents; the others are not disturbed
        seq = ev["seq"]
        self.s.req("POST", "/api/test/vmu?slot=c1&op=bad&quiet=1")
        st, ev = self.s.req("GET", "/api/events?since=%d&timeout=5" % seq)
        self.assertTrue(any(e["type"] == "vmu" and e["slot"] == "c1" and e["present"] and e["etag"] is None
                            for e in ev["events"]), ev)
        t0 = time.time()
        st, v = self.s.req("GET", "/api/vmu")
        slots = {x["slot"]: x for x in v["slots"]}
        self.assertEqual((slots["c1"]["present"], slots["c1"]["readable"]), (True, False), slots["c1"])
        self.assertTrue(slots["a1"]["readable"] and slots["a2"]["readable"])
        st, b = self.s.req("GET", "/api/vmu/c1")
        self.assertEqual((st, b["error"], b["slot"]), (503, "vmu_unreadable", "c1"), b)
        st, b = self.s.req("PUT", "/api/vmu/c1/file/X?fmt=raw", pattern(512, 1), {"If-Match": '"00000000"'})
        self.assertEqual((st, b["error"]), (503, "vmu_unreadable"), b)
        self.assertEqual(self.s.req("GET", "/api/info")[0], 200)
        self.assertEqual(self.s.req("GET", "/api/vmu/a1")[0], 200)
        self.assertLess(time.time() - t0, 5)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertEqual(scr["lines"][17], "VMU: A1 A2 B1 C1! (!=bad)", scr)
        self.assertEqual(scr["overflow"], 0, scr)
        # pulled out again: gone from the list and from the row
        seq = ev["seq"]
        self.s.req("POST", "/api/test/vmu?slot=c1&op=remove&quiet=1")
        self.s.req("POST", "/api/test/vmu?slot=a2&op=remove&quiet=1")
        st, ev = self.s.req("GET", "/api/events?since=%d&timeout=5" % seq)
        time.sleep(1.2)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertEqual(scr["lines"][17], "VMU: A1 B1", scr)

    def test_11_end(self):
        st, b = self.s.req("POST", "/api/session/end", {"abort": False, "exit": False})
        self.assertEqual(st, 200, b)
        self.assertEqual(b["session"]["state"], "ended")
        self.assertTrue(b["reset_required"])
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertTrue(any("RESET" in l for l in scr["lines"]), scr)
        # the card was written: the red notice, and every line of it fits the 50 columns of the DC screen
        self.assertTrue(scr["banner"], scr)
        self.assertEqual(scr["overflow"], 0, scr)
        self.assertTrue(all(len(l) <= 50 for l in scr["lines"][2:]), scr)
        st, b = self.s.req("GET", "/api/sd/ls?path=/")
        self.assertEqual((st, b["error"]), (409, "session_ended"))
        st, sim = self.s.req("GET", "/api/test/sim")
        self.assertEqual(sim["session"], 0)

    def test_11b_version_failure_diagnostics(self):
        # no firmware answers E0 03: 503 with the failing step and registers, one recover + retry, the screen says so
        st, sim = self.s.req("GET", "/api/test/sim?fw_dead=1")
        try:
            rec0 = sim["recover_calls"]
            st, b = self.s.req("POST", "/api/session/arm")
            self.assertEqual((st, b["error"]), (503, "no_sdw"), b)
            self.assertEqual(b["bus"], 3)
            self.assertEqual(b["step"], "drq")
            self.assertEqual(b["trace"]["status"], "FF")
            st, d = self.s.req("GET", "/api/debug")
            self.assertEqual(d["last_fail"]["pkt"][:5], "E0 03")
            self.assertEqual(d["last_fail"]["timeout"], "step")
            self.assertIsNotNone(d["recover"])
            self.assertGreaterEqual(d["version"]["fails"], 1)
            st, sim = self.s.req("GET", "/api/test/sim")
            self.assertEqual(sim["recover_calls"], rec0 + 1)
            st, scr = self.s.req("GET", "/api/test/screen")
            self.assertTrue(any("E0 03 x2 drq? stFF" in l for l in scr["lines"]), scr)
        finally:
            self.s.req("GET", "/api/test/sim?fw_dead=0")
        # the bus protection back on (a drive reset): the next ARM lifts it again and goes on
        self.s.req("GET", "/api/test/sim?bus=2")
        st, b = self.s.req("POST", "/api/session/arm")
        self.assertEqual(st, 200, b)
        st, d = self.s.req("GET", "/api/debug")
        self.assertEqual((d["bus"]["arm"]["before"], d["bus"]["arm"]["after"]), (2, 3))
        st, b = self.s.req("POST", "/api/session/end", {"abort": False, "exit": False})
        self.assertEqual(st, 200, b)


    # ---- who may ask, and connections that misbehave (spec 3.1) ----

    def raw(self, data, read=True, timeout=30, src=None):
        """Send bytes on a new connection; the whole answer (b"" if the server just closed)."""
        c = socket.socket()
        c.settimeout(timeout)
        if src:
            c.bind((src, 0))
        c.connect(("127.0.0.1", self.port))
        try:
            if data:
                c.sendall(data)
            if not read:
                return b""
            out = b""
            while True:
                try:
                    d = c.recv(65536)
                except (ConnectionResetError, ConnectionAbortedError):
                    break
                if not d:
                    break
                out += d
            return out
        finally:
            c.close()

    def test_12_origin_and_host(self):
        # a page of another site in the PC's browser: refused, and no CORS header lets it read anything
        for method, path in (("GET", "/api/info"), ("POST", "/api/sd/mkdir?path=/csrf"), ("OPTIONS", "/api/sd/file"),
                             ("POST", "/api/session/arm")):
            st, body, h = self.s.req(method, path, None, {"Origin": "https://evil.example"}, raw=True)
            self.assertEqual(st, 403, (method, path))
            self.assertEqual(json.loads(body)["reason"], "origin")
            self.assertNotIn("access-control-allow-origin", h)
        st, body, h = self.s.req("POST", "/api/sd/mkdir?path=/csrf", b"{}", {"Origin": "null", "Content-Type": "text/plain"}, raw=True)
        self.assertEqual(st, 403)
        st, body, h = self.s.req("GET", "/api/info", None, {"Sec-Fetch-Site": "cross-site"}, raw=True)
        self.assertEqual(st, 403)
        # DNS rebinding: the request names the page's host
        st, b = self.s.req("GET", "/api/info", None, {"Host": "rebind.evil.example"})
        self.assertEqual((st, b["error"], b["reason"]), (403, "forbidden", "host"))
        st, b = self.s.req("GET", "/api/info", None, {"Host": "127.0.0.1.evil.example:%d" % self.port})
        self.assertEqual(st, 403)
        # the PC tools (no Origin) and a local page: served; only the local page gets CORS, and never "*"
        st, body, h = self.s.req("GET", "/api/info", raw=True)
        self.assertEqual(st, 200)
        self.assertNotIn("access-control-allow-origin", h)
        self.assertEqual(json.loads(body)["client"], "127.0.0.1")
        st, body, h = self.s.req("GET", "/api/info", None, {"Origin": "http://localhost:5173"}, raw=True)
        self.assertEqual((st, h.get("access-control-allow-origin"), h.get("vary")), (200, "http://localhost:5173", "Origin"))
        st, body, h = self.s.req("OPTIONS", "/api/sd/file", None, {"Origin": "http://127.0.0.1:8000",
                                                                  "Access-Control-Request-Method": "PUT"}, raw=True)
        self.assertEqual((st, h.get("access-control-allow-origin")), (204, "http://127.0.0.1:8000"))
        self.assertIn("PUT", h["access-control-allow-methods"])

    def test_13_second_client_refused(self):
        try:
            out = self.raw(b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", src="127.0.0.2")
        except OSError as e:
            self.skipTest("cannot connect from 127.0.0.2: %s" % e)
        self.assertTrue(out.startswith(b"HTTP/1.1 403 "), out[:200])
        b = json.loads(out.split(b"\r\n\r\n", 1)[1])
        self.assertEqual((b["error"], b["reason"], b["owner"]), ("forbidden", "client", "127.0.0.1"))
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertTrue(any("PC: 127.0.0.1" in l for l in scr["lines"]), scr)
        self.assertTrue(any("hold X" in l for l in scr["lines"]), scr)
        # the owner is released with the DC's pad only (X held 2 s): nothing on the network does it
        for method, path in (("POST", "/api/test/button?b=X"), ("POST", "/api/session/end"), ("DELETE", "/api/client"),
                             ("POST", "/api/client/release")):
            self.s.req(method, path)
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(i["client"], "127.0.0.1")
        out = self.raw(b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", src="127.0.0.2")
        self.assertTrue(out.startswith(b"HTTP/1.1 403 "), out[:200])

    def test_14_broken_requests(self):
        for _ in range(30):
            self.raw(b"", read=False)                                   # connect, say nothing, go away
        for junk in (b"G", b"GET /api/info HTTP/1.1\r\nHost: x", b"\r\n", b"\x00" * 64, b"PUT /api/sd/file HTTP/1.1\r\nContent-Length: 100\r\n\r\nabc"):
            self.raw(junk, read=False)
        self.assertTrue(self.raw(b"GET /api/info\x00 HTTP/1.1\r\n\r\n").startswith(b"HTTP/1.1 400 "))
        self.assertTrue(self.raw(b"GET /" + b"a" * 5000 + b" HTTP/1.1\r\n\r\n").startswith(b"HTTP/1.1 431 "))
        self.assertTrue(self.raw(b"GET /api/info HTTP/1.1\r\nX: " + b"b" * 5000 + b"\r\n\r\n").startswith(b"HTTP/1.1 431 "))
        self.assertTrue(self.raw(b"GET /api/info?" + b"q" * 2000 + b" HTTP/1.1\r\n\r\n").startswith(b"HTTP/1.1 414 "))
        self.assertTrue(self.raw(b"PUT /api/sd/file?path=/x&offset=0&size=1 HTTP/1.1\r\n\r\n").startswith(b"HTTP/1.1 411 "))
        self.assertTrue(self.raw(b"PUT /api/sd/file HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").startswith(b"HTTP/1.1 411 "))
        for cl in (b"-1", b"1e3", b"0x10", b"99999999999999999999999999", b"4294967296", b""):
            out = self.raw(b"PUT /api/sd/file HTTP/1.1\r\nContent-Length: " + cl + b"\r\n\r\n")
            self.assertIn(out[:12], (b"HTTP/1.1 400", b"HTTP/1.1 413"), (cl, out[:100]))
        # too large: answered at once (nothing is allocated), and the client that keeps sending still reads it
        big = b"PUT /api/sd/file?path=/big&offset=0&size=3000000 HTTP/1.1\r\nContent-Length: 3000000\r\n\r\n" + b"z" * 3000000
        out = self.raw(big)
        self.assertTrue(out.startswith(b"HTTP/1.1 413 "), out[:100])
        self.assertEqual(json.loads(out.split(b"\r\n\r\n", 1)[1])["max"], 1024 * 1024 + 128 * 1024)
        out = self.raw(b"POST /api/sd/rename HTTP/1.1\r\nContent-Length: 4000000000\r\n\r\n")
        self.assertTrue(out.startswith(b"HTTP/1.1 413 "))
        # JSON bodies that are not what they say
        for body in (b"", b"{", b"[]", b'{"from":1,"to":2}', b'{"from":"/a\\u0000b","to":"/c"}', b'{"from":"/a","to":"/' + b"x" * 600 + b'"}',
                     b"{" + b'"a":{' * 100 + b"}" * 101, b'{"from":"/a","to":"/b"}\x00trailing'):
            st, b = self.s.req("POST", "/api/sd/rename", body)
            self.assertIn(st, (400, 409), (body[:40], b))               # 409: the session has ended (a valid body)
        st, b = self.s.req("GET", "/api/info")
        self.assertEqual(st, 200)

    def test_15_long_polls_leave_a_thread(self):
        import threading
        st, e = self.s.req("GET", "/api/events")
        seq = e["seq"]
        done = []

        def poll():
            t0 = time.time()
            self.s.req("GET", "/api/events?since=%d&timeout=4" % seq)
            done.append(time.time() - t0)

        th = [threading.Thread(target=poll) for _ in range(5)]
        for t in th:
            t.start()
        time.sleep(0.5)
        t0 = time.time()
        for _ in range(5):
            st, b = self.s.req("GET", "/api/info")
            self.assertEqual(st, 200)
        self.assertLess(time.time() - t0, 2.0)                           # not queued behind the polls
        for t in th:
            t.join()
        self.assertEqual(len(done), 5)
        self.assertGreaterEqual(sum(1 for d in done if d > 3.0), 2)      # two of them really waited

    def test_16_silent_connections_time_out(self):
        # more silent connections than handler threads: the server is back as soon as their head times out (10 s)
        idle = []
        for i in range(5):
            c = socket.socket()
            c.connect(("127.0.0.1", self.port))
            if i % 2:
                c.sendall(b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\n")     # a head that never ends
            idle.append(c)
        try:
            time.sleep(0.3)
            t0 = time.time()
            st, b = self.s.req("GET", "/api/info")
            self.assertEqual(st, 200)
            self.assertLess(time.time() - t0, 25.0)
        finally:
            for c in idle:
                c.close()
        st, b = self.s.req("GET", "/api/info")
        self.assertEqual(st, 200)


    def test_17_keep_alive(self):
        # HTTP/1.1 keep-alive: 16 KiB PUT ranges one after the other on ONE connection (the KOS window stays open)
        st, b = self.s.req("POST", "/api/session/arm")
        self.assertEqual(st, 200, b)
        st, info = self.s.req("GET", "/api/info")
        self.assertEqual(info["limits"]["put_range_bytes"], 16384)
        self.assertTrue(info["limits"]["keep_alive"])
        data = pattern(5 * 16384 + 77, 17)
        path = "/17/ka.bin"
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/17")[0], 201)
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            sock = None
            off = 0
            while off < len(data):
                chunk = data[off:off + 16384]
                h = {"X-CRC32": hx(crc(chunk))}
                c.request("PUT", "/api/sd/file?path=%s&offset=%d&size=%d" % (quote(path), off, len(data)), body=chunk, headers=h)
                r = c.getresponse()
                body = json.loads(r.read().decode())
                self.assertIn(r.status, (200, 201), body)
                self.assertEqual(r.getheader("Connection"), "keep-alive")
                if sock is None:
                    sock = c.sock
                self.assertIs(c.sock, sock)                 # the same TCP connection all along
                off += len(chunk)
            self.assertTrue(body["complete"])
            self.assertEqual(body["crc32"], hx(crc(data)))
            # an error answer keeps the connection too (offset_mismatch), and the next request works on it
            c.request("PUT", "/api/sd/file?path=%s&offset=5&size=9" % quote(path), body=b"x", headers={"X-CRC32": hx(crc(b"x"))})
            r = c.getresponse()
            r.read()
            self.assertEqual(r.status, 409)
            c.request("GET", "/api/sd/stat?path=%s" % quote(path))
            r = c.getresponse()
            self.assertEqual(json.loads(r.read().decode())["size"], len(data))
            self.assertIs(c.sock, sock)
        finally:
            c.close()
        # two requests in one send (pipelined): both answered, in order; then Connection: close ends it
        two = (b"GET /api/sd/stat?path=/17/ka.bin HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
               b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        out = self.raw(two)
        self.assertEqual(out.count(b"HTTP/1.1 200 "), 2, out[:300])
        self.assertIn(b"Connection: keep-alive", out)
        self.assertTrue(out.rstrip().endswith(b"}"))
        # HTTP/1.0 without keep-alive: closed after the answer
        out = self.raw(b"GET /api/info HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
        self.assertIn(b"Connection: close", out)
        # an idle keep-alive connection gives its handler thread up as soon as another connection waits
        idle = []
        try:
            for i in range(6):
                k = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
                k.request("GET", "/api/info")
                k.getresponse().read()
                idle.append(k)
            t0 = time.time()
            st, b = self.s.req("GET", "/api/info")
            self.assertEqual(st, 200)
            self.assertLess(time.time() - t0, 3.0)
        finally:
            for k in idle:
                k.close()
        st, b = self.s.req("POST", "/api/session/end", {"abort": False, "exit": False})
        self.assertEqual(st, 200, b)

    def test_17b_pipelined_put(self):
        """LOG R238: PUT ranges pipelined (2 in flight on one connection): answered in order, a bad range mid-pipeline
        (the one behind it gets offset_mismatch with the DC's have), a connection cut with a range and a half sent
        (the whole range is taken, the half is not), resume from `have`; the routine range answers are not logged;
        and the PC client (tools/netgd) end to end with its pipeline on the direct (>= 1 MiB) and the FIL path."""
        st, b = self.s.req("POST", "/api/session/arm")
        self.assertEqual(st, 200, b)
        st, info = self.s.req("GET", "/api/info")
        self.assertEqual(info["limits"]["put_inflight"], 2)
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/38")[0], 201)
        R = 16384
        data = pattern(70 * R + 777, 38)                # > 1 MiB: the direct path (R231)
        path = "/38/pipe.bin"

        class Pipe(object):
            def __init__(self, port):
                self.sock = socket.create_connection(("127.0.0.1", port), timeout=30)
                self.rf = self.sock.makefile("rb")

            def put(self, off, n=None, bad=False, cut=None):
                n = R if n is None else n
                chunk = data[off:off + n]
                c = crc(chunk) ^ (1 if bad else 0)
                fc = "X-File-CRC32: %s\r\n" % hx(crc(data)) if off + len(chunk) == len(data) else ""
                head = ("PUT /api/sd/file?path=%s&offset=%d&size=%d HTTP/1.1\r\nHost: 127.0.0.1\r\nX-CRC32: %s\r\n%s"
                        "Content-Length: %d\r\n\r\n" % (quote(path), off, len(data), hx(c), fc, len(chunk))).encode()
                msg = head + chunk
                self.sock.sendall(msg if cut is None else msg[:len(head) + cut])

            def answer(self):
                line = self.rf.readline()
                st = int(line.split()[1])
                n = 0
                while True:
                    h = self.rf.readline()
                    if h in (b"\r\n", b""):
                        break
                    k, _, v = h.decode().partition(":")
                    if k.lower() == "content-length":
                        n = int(v)
                return st, json.loads(self.rf.read(n).decode())

            def close(self):
                self.rf.close()
                self.sock.close()

        p = Pipe(self.port)
        p.put(0)
        st, b = p.answer()
        self.assertEqual((st, b["have"]), (200, R))
        p.put(R)
        p.put(2 * R)                                    # two in flight
        self.assertEqual(p.answer()[1]["have"], 2 * R)
        self.assertEqual(p.answer()[1]["have"], 3 * R)
        p.put(3 * R, bad=True)                          # a bad range, one behind it
        p.put(4 * R)
        st, b = p.answer()
        self.assertEqual((st, b["error"]), (422, "crc_mismatch"))
        st, b = p.answer()
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 3 * R))
        p.put(3 * R)                                    # the same connection goes on
        p.put(4 * R)
        self.assertEqual(p.answer()[1]["have"], 4 * R)
        self.assertEqual(p.answer()[1]["have"], 5 * R)
        p.put(5 * R)
        p.put(6 * R, cut=R // 2)                        # a range and half of the next, then the PC is gone
        time.sleep(0.3)
        p.close()
        time.sleep(0.3)
        p = Pipe(self.port)
        p.put(1, n=1)                                   # where does the DC stand (the resume question)
        st, b = p.answer()
        self.assertEqual((st, b["error"], b["have"]), (409, "offset_mismatch", 6 * R))
        off = 6 * R
        out = []
        while off < len(data):                          # the rest, always 2 in flight
            p.put(off, min(R, len(data) - off))
            out.append(off)
            off += R
            if len(out) >= 2:
                out.pop(0)
                st, b = p.answer()
                self.assertEqual(st, 200, b)
        st, b = p.answer()
        self.assertEqual((st, b["complete"], b["crc32"]), (201, True, hx(crc(data))), b)
        p.close()
        got = b""
        while len(got) < len(data):
            st, body, h = self.s.req("GET", "/api/sd/file?path=%s&offset=%d&length=%d" % (quote(path), len(got), 1 << 20), raw=True)
            self.assertEqual(st, 200)
            got += body
        self.assertEqual(got, data)
        # routine answers are not logged; the next logged line says how many
        self.log.flush()
        with open(self.log.name) as f:
            text = f.read()
        self.assertIn("range answers not logged)", text)
        self.assertNotIn("path=%s&offset=%d&" % (quote(path), 20 * R), text)
        self.assertIn("path=%s&offset=0&" % quote(path), text)
        # the PC client: put_depth from /api/info, 2 in flight, direct and FIL path, both read back
        sys.path.insert(0, os.path.join(REPO, "tools", "netgd"))
        try:
            from netgd import client as ncl
        finally:
            sys.path.pop(0)
        c = ncl.NetgdClient("127.0.0.1", self.port, timeout=30, retries=2)
        made = []
        orig = c.put_pipeline

        def spy(depth=None):
            pp = orig(depth)
            made.append(pp)
            return pp
        c.put_pipeline = spy
        self.assertEqual(c.put_depth(), 2)
        for name, d in (("cl-big.bin", pattern(2 * 1024 * 1024 + 5, 39)), ("cl-small.bin", pattern(200 * 1024 + 9, 40))):
            r = c.write_file("/38/" + name, d, len(d), file_crc=crc(d))
            self.assertTrue(r["complete"])
            self.assertEqual(made[-1].most, 2)
            buf = io.BytesIO()
            c.read_file("/38/" + name, buf)
            self.assertEqual(buf.getvalue(), d)
        c.close()
        st, b = self.s.req("POST", "/api/session/end", {"abort": False, "exit": False})
        self.assertEqual(st, 200, b)

    def test_17c_pipelined_framing(self):
        """LOG R241: the request framing with pipelined PUTs: whole requests (head + small body) arriving in one recv
        behind another (the next request's start and body sit in the head buffer), a stream cut into 1..7-byte
        pieces (heads split anywhere), a bad range with a range and a GET behind it in the same send (the stream stays
        in step: the body of the bad range is read before its answer), and the file read back."""
        st, b = self.s.req("POST", "/api/session/arm")
        self.assertEqual(st, 200, b)
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/39")[0], 201)
        R = 700
        data = pattern(9 * R + 33, 41)
        path = "/39/frame.bin"

        def put(off, bad=False):
            chunk = data[off:off + R]
            c = crc(chunk) ^ (1 if bad else 0)
            fc = "X-File-CRC32: %s\r\n" % hx(crc(data)) if off + len(chunk) == len(data) else ""
            return ("PUT /api/sd/file?path=%s&offset=%d&size=%d HTTP/1.1\r\nHost: 127.0.0.1\r\nX-CRC32: %s\r\n%s"
                    "Content-Length: %d\r\n\r\n" % (quote(path), off, len(data), hx(c), fc, len(chunk))).encode() + chunk

        def answers(sock, n):
            rf = sock.makefile("rb")
            out = []
            for _ in range(n):
                line = rf.readline()
                self.assertTrue(line.startswith(b"HTTP/1.1 "), line)
                ln = 0
                while True:
                    h = rf.readline()
                    if h in (b"\r\n", b""):
                        break
                    k, _, v = h.decode().partition(":")
                    if k.lower() == "content-length":
                        ln = int(v)
                out.append((int(line.split()[1]), json.loads(rf.read(ln).decode())))
            rf.close()
            return out

        s = socket.create_connection(("127.0.0.1", self.port), timeout=30)
        try:
            s.sendall(put(0))
            self.assertEqual(answers(s, 1)[0][1]["have"], R)
            s.sendall(put(R) + put(2 * R) + put(3 * R))         # three whole requests in one send
            got = answers(s, 3)
            self.assertEqual([(a, b["have"]) for a, b in got], [(200, 2 * R), (200, 3 * R), (200, 4 * R)])
            msg = put(4 * R) + put(5 * R)                       # in 1..7-byte pieces: heads split anywhere
            i, k = 0, 0
            while i < len(msg):
                n = 1 + k % 7
                s.sendall(msg[i:i + n])
                i += n
                k += 1
                if k % 50 == 0:
                    time.sleep(0.002)
            got = answers(s, 2)
            self.assertEqual([(a, b["have"]) for a, b in got], [(200, 5 * R), (200, 6 * R)])
            s.sendall(put(6 * R, bad=True) + put(7 * R) + b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            got = answers(s, 3)
            self.assertEqual((got[0][0], got[0][1]["error"]), (422, "crc_mismatch"))
            self.assertEqual((got[1][0], got[1][1]["error"], got[1][1]["have"]), (409, "offset_mismatch", 6 * R))
            self.assertEqual(got[2][0], 200)
            s.sendall(put(6 * R) + put(7 * R) + put(8 * R) + put(9 * R))
            got = answers(s, 4)
            self.assertEqual([a for a, _ in got], [200, 200, 200, 201], got)
            self.assertEqual(got[3][1]["crc32"], hx(crc(data)))
        finally:
            s.close()
        st, body, h = self.s.req("GET", "/api/sd/file?path=%s&offset=0&length=%d" % (quote(path), len(data)), raw=True)
        self.assertEqual((st, body), (200, data))
        st, b = self.s.req("POST", "/api/session/end", {"abort": False, "exit": False})
        self.assertEqual(st, 200, b)

    def test_99_screen_width(self):
        # nothing drawn by any of the tests above was wider than the Dreamcast screen (50 columns of 12 pixels)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertEqual(scr["overflow"], 0, scr)


MGR_CDI = os.path.join(TOOL, "netgd-mgr.cdi")
TOOLS_CDI = os.path.join(os.path.dirname(TOOL), "netgd-menu", "DC-Toolbox.cdi")     # make toolsdisc


class StandaloneTest(unittest.TestCase):
    """A fresh server in standalone mode: the end of a session that wrote nothing, and POST /api/sd/selftag with the
    real netgd-mgr.cdi (build.ps1 -Cdi)."""

    @classmethod
    def setUpClass(cls):
        if not os.path.exists(EXE):
            raise unittest.SkipTest("build the host server first: make -f Makefile.host")
        cls.tmp = tempfile.mkdtemp(prefix="netgd_mgr_sa_")
        card = os.path.join(cls.tmp, "card")
        subprocess.check_call([sys.executable, MKSD, card, "--small"], stdout=subprocess.DEVNULL)
        cls.img = os.path.join(cls.tmp, "sd.img")
        subprocess.check_call([EXE, "mkimage", cls.img, "96", "1024"])
        subprocess.check_call([EXE, "import", cls.img, card])
        cls.port = free_port()
        cls.log = open(os.path.join(cls.tmp, "server.log"), "w")
        cls.proc = subprocess.Popen([EXE, "serve", cls.img, "--port", str(cls.port), "--mode", "standalone",
                                     "--keepalive-ms", "200"], stdout=cls.log, stderr=subprocess.STDOUT)
        cls.s = Srv(cls.port)
        for _ in range(100):
            try:
                cls.s.req("GET", "/api/info")
                break
            except OSError:
                time.sleep(0.1)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "proc", None):
            cls.proc.kill()
            cls.proc.wait()
            cls.log.close()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_1_end_without_writes_is_calm(self):
        # ls + df only: the session ends with nothing written -> no reset, no red screen, a calm note
        self.assertEqual(self.s.req("GET", "/api/sd/ls?path=/")[0], 200)
        self.assertEqual(self.s.req("GET", "/api/sd/statfs")[0], 200)
        st, b = self.s.req("POST", "/api/session/end", {})
        self.assertEqual((st, b["session"]["state"], b["session"]["writes"], b["reset_required"]), (200, "ended", 0, False), b)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertFalse(scr["banner"], scr)
        self.assertIn("SD session closed (nothing written, no reset)", scr["lines"])
        self.assertFalse(any("RESET" in l for l in scr["lines"]), scr)
        self.assertIn("SD session: ended", scr["lines"])
        self.assertEqual(scr["overflow"], 0, scr)
        # lost without writes: the normal screen as well
        self.assertEqual(self.s.req("POST", "/api/session/arm")[0], 200)
        self.assertEqual(self.s.req("POST", "/api/test/lose_arm")[1]["state"], "lost")
        st, b = self.s.req("GET", "/api/sd/ls?path=/")
        self.assertEqual((st, b["error"]), (409, "rearm_needed"), b)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertFalse(scr["banner"], scr)
        self.assertEqual(self.s.req("POST", "/api/session/arm")[0], 200)

    def test_2_selftag_real_cdi(self):
        if not os.path.exists(MGR_CDI):
            self.skipTest("no netgd-mgr.cdi (build.ps1 -Cdi)")
        with open(MGR_CDI, "rb") as f:
            cdi = f.read()
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/170")[0], 201)
        off = 0
        while off < len(cdi):                       # the host build takes 1 MiB ranges
            chunk = cdi[off:off + (1 << 20)]
            st, b = self.s.put_range("/api/sd/file?path=/170/netgd-mgr.cdi&offset=%d&size=%d" % (off, len(cdi)), chunk)
            self.assertIn(st, (200, 201), b)
            off += len(chunk)
        self.assertEqual(self.s.put_range("/api/sd/file?path=/170/name.txt&offset=0&size=10", b"netgd-mgr\n")[0], 201)
        st, b = self.s.req("GET", "/api/sd/title?path=/170")
        self.assertEqual((b["title"], b["source"], b["kind"]), ("NETGD MANAGER", "ip.bin", "cdi"), b)
        # still not through a plain PUT
        st, b = self.s.put_range("/api/sd/file?path=/170/NETGD-MGR.TAG&offset=0&size=0", b"")
        self.assertEqual((st, b["reason"]), (403, "tag"))
        # a game folder is refused before anything is asked on the DC
        st, b = self.s.req("POST", "/api/sd/selftag?path=/02")
        self.assertEqual((st, b["error"]), (409, "not_mgr"), b)
        st, b = self.s.req("POST", "/api/sd/selftag?path=/170")
        self.assertEqual((st, b["pending"], b["op"]), (202, "approval", "sd.selftag"), b)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertEqual(scr["lines"][8] + " " + scr["lines"][9],
                         "Protect /170 as netgd-mgr's own folder (NETGD-MGR.TAG)?")
        self.s.req("POST", "/api/test/button?b=A")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["state"], a["status"], a["result"]["tagged"], a["result"]["guarded"]), ("done", 201, True, True), a)
        st, i = self.s.req("GET", "/api/info")
        self.assertIn("/170", i["guard"]["self_folders"])
        st, b = self.s.req("DELETE", "/api/sd/file?path=/170&recursive=1")
        self.assertEqual((st, b["reason"]), (403, "self"), b)
        # the tag is found again by the next ARM's scan
        self.assertEqual(self.s.req("POST", "/api/session/end", {})[0], 200)
        st, scr = self.s.req("GET", "/api/test/screen")
        self.assertTrue(scr["banner"], scr)         # this time the card was written
        self.assertEqual(self.s.req("POST", "/api/session/arm")[0], 200)
        st, i = self.s.req("GET", "/api/info")
        self.assertEqual(i["guard"]["self_folders"], ["/170"])
        self.assertEqual(scr["overflow"], 0, scr)

    def test_3_selftag_tools_disc(self):
        # the DC TOOLBOX disc (IP.BIN title "DC TOOLBOX") starts netgd-mgr too: its folder can be marked the same way
        if not os.path.exists(TOOLS_CDI):
            self.skipTest("no DC-Toolbox.cdi (tools/netgd-menu: make toolsdisc)")
        with open(TOOLS_CDI, "rb") as f:
            cdi = f.read()
        self.assertEqual(self.s.req("POST", "/api/sd/mkdir?path=/171")[0], 201)
        off = 0
        while off < len(cdi):
            chunk = cdi[off:off + (1 << 20)]
            st, b = self.s.put_range("/api/sd/file?path=/171/DC-Toolbox.cdi&offset=%d&size=%d" % (off, len(cdi)), chunk)
            self.assertIn(st, (200, 201), b)
            off += len(chunk)
        st, b = self.s.req("GET", "/api/sd/title?path=/171")
        self.assertEqual((b["title"], b["source"], b["kind"]), ("DC TOOLBOX", "ip.bin", "cdi"), b)
        st, b = self.s.req("POST", "/api/sd/selftag?path=/171")
        self.assertEqual((st, b["pending"], b["op"]), (202, "approval", "sd.selftag"), b)
        self.s.req("POST", "/api/test/button?b=A")
        a = self.s.wait_approval(b["approval"])
        self.assertEqual((a["state"], a["status"], a["result"]["tagged"]), ("done", 201, True), a)
        st, b = self.s.req("DELETE", "/api/sd/file?path=/171&recursive=1")
        self.assertEqual((st, b["reason"]), (403, "self"), b)


def ipbin(product, title):
    p = bytearray(b" " * 256)
    p[0:32] = b"SEGA SEGAKATANA SEGA ENTERPRISES"
    p[0x30:0x33] = b"JUE"
    p[0x40:0x40 + len(product)] = product.encode()
    p[0x4A:0x50] = b"V1.005"
    p[0x50:0x58] = b"19990909"
    p[0x80:0x80 + len(title)] = title.encode()
    return bytes(p)


def mk_cdi(ip):
    """test_unit.c mk_cdi: a DiscJuggler v3.5 CDI as mkdcdisc lays out a selfboot disc (audio session, then a Mode 2 data
    track whose first sector holds IP.BIN after the 8-byte subheader)."""
    f = bytearray(2 * 2352 + 2 * 2336 + 1024)
    pos = 2 * 2352
    f[pos + 8:pos + 8 + 256] = ip
    pos += 2 * 2336
    desc = pos
    f[pos] = 2
    pos += 1
    for s in range(2):
        f[pos + 1] = 1
        pos += 7
        f[pos + 24] = 4
        f[pos + 25:pos + 29] = b"x.ab"
        pos += 25 + 4 + 31
        for off, v in ((2, 0), (6, 2), (16, s), (32, 6000 if s else 0), (36, 2), (56, (2, 1)[s]), (60, (0, 4)[s])):
            f[pos + off:pos + off + 4] = v.to_bytes(4, "little")
        pos += 188
    f[pos:pos + 4] = (0x80000006).to_bytes(4, "little")
    f[pos + 4:pos + 8] = (pos + 8 - desc).to_bytes(4, "little")
    return bytes(f[:pos + 8])


TOOLBOX = mk_cdi(ipbin("T-0000", "DC TOOLBOX"))
MANAGER = mk_cdi(ipbin("T-0000", "NETGD MANAGER"))
GAME = mk_cdi(ipbin("T-1234", "SOME GAME"))


class BackTest(unittest.TestCase):
    """"back" to the DC Toolbox menu (mgr_back.c), run as the UI thread runs it after Y was held (/api/test/back), against
    the NetGD b4 model: which folder, its position for `52 82 n`, the order (the session ends before `52 82`, the
    restart only after a GOOD), and the refusals.  A fresh card and server for every test.  Folders: 01 GDmenu, 03 the
    standalone netgd-mgr (tagged), 04 no image, 05 a game, 07 DC TOOLBOX (tagged): b4's list is 01 03 05 07, so the
    Toolbox is n = 4."""

    def start(self, extra=None, toolbox_tag=True, mode="standalone", fw_list="1,3,5,7", stock=False):
        tmp = tempfile.mkdtemp(prefix="netgd_mgr_back_")
        self.addCleanup(shutil.rmtree, tmp, True)
        folders = {
            "01": {"gdmenu.cdi": GAME},
            "03": {"netgd-mgr.cdi": MANAGER, "NETGD-MGR.TAG": b"tag\r\n"},
            "04": {"readme.txt": b"no image here\r\n"},
            "05": {"game.cdi": GAME},
            "07": {"DC-Toolbox.cdi": TOOLBOX, "name.txt": b"DC TOOLBOX\r\n"},
        }
        if toolbox_tag:
            folders["07"]["NETGD-MGR.TAG"] = b"tag\r\n"
        folders.update(extra or {})
        card = os.path.join(tmp, "card")
        for name, files in folders.items():
            os.makedirs(os.path.join(card, name))
            for fn, data in files.items():
                with open(os.path.join(card, name, fn), "wb") as f:
                    f.write(data)
        img = os.path.join(tmp, "sd.img")
        subprocess.check_call([EXE, "mkimage", img, "96", "1024"], stdout=subprocess.DEVNULL)
        subprocess.check_call([EXE, "import", img, card], stdout=subprocess.DEVNULL)
        port = free_port()
        log = open(os.path.join(tmp, "server.log"), "w")
        proc = subprocess.Popen([EXE, "serve", img, "--port", str(port), "--mode", mode, "--keepalive-ms", "200"]
                                + (["--stock"] if stock else []), stdout=log, stderr=subprocess.STDOUT)

        def stop():
            proc.kill()
            proc.wait()
            log.close()
        self.addCleanup(stop)
        s = Srv(port)
        for _ in range(100):
            try:
                s.req("GET", "/api/info")
                break
            except OSError:
                time.sleep(0.1)
        self.assertEqual(s.req("POST", "/api/test/sim?fw_list=" + fw_list)[0], 200)
        return s

    @classmethod
    def setUpClass(cls):
        if not os.path.exists(EXE):
            raise unittest.SkipTest("build the host server first: make -f Makefile.host")

    def assert_idle_again(self, s):
        # review: a failed "back" that armed the session itself leaves it idle (not "ended": the PC's next SD request
        # would get 409 session_ended), and nothing was written
        st, i = s.req("GET", "/api/info")
        self.assertEqual((st, i["session"]["state"], i["session"]["writes"], i["session"]["reset_required"]),
                         (200, "idle", 0, False), i)
        st, b = s.req("GET", "/api/sd/ls?path=/")
        self.assertEqual(st, 200, b)

    def back(self, s):
        st, b = s.req("POST", "/api/test/back")
        self.assertEqual(st, 200, b)
        return b

    def screen(self, s):
        st, scr = s.req("GET", "/api/test/screen")
        self.assertEqual(scr["overflow"], 0, scr)
        return scr

    def test_1_from_idle(self):
        s = self.start()
        self.assertIn("hold Y 1 s: back to the DC Toolbox menu", self.screen(s)["lines"])
        b = self.back(s)
        # the PC's connections ended first, armed by "back" itself (nothing written), the session ended BEFORE `52 82`,
        # the network down before `52 82` too (nothing slow inside rstgrace's 8 s), interrupts off right after the GOOD,
        # then the restart
        self.assertEqual((b["result"], b["steps"]), ("ok", "quiesce lock arm find end bus netdown mount irqoff reboot"), b)
        self.assertEqual((b["netdowns"], b["irqoffs"]), (1, 1), b)
        self.assertEqual((b["folder"], b["number"], b["pos"]), ("/07", 7, 4), b)
        self.assertEqual((b["mounted_number"], b["gdemu_mounts"], b["mount_in_session"], b["session"]), (7, 1, 0, 0), b)
        self.assertEqual((b["reboots"], b["leaving"]), (1, True), b)
        # the PC is told while the Dreamcast restarts; a second "back" does nothing
        st, e = s.req("GET", "/api/info")
        self.assertEqual((st, e["error"]), (503, "leaving"), e)
        scr = self.screen(s)["lines"]
        self.assertIn("Back to the DC Toolbox (/07) ...", scr)
        self.assertNotIn("hold Y 1 s: back to the DC Toolbox menu", scr)
        b = self.back(s)
        # (on the Dreamcast nothing runs any more; the host: the network is "off", the API answers 503)
        self.assertEqual((b["result"], b["reboots"], b["gdemu_mounts"], b["netdowns"]), ("netdown", 1, 1, 1), b)
        st, i = s.req("GET", "/api/sd/ls?path=/")
        self.assertEqual(st, 503)
        self.assertIn("Network is off: press RESET", self.screen(s)["lines"])
        s.req("POST", "/api/test/back?clear=1")
        st, i = s.req("GET", "/api/info")
        self.assertEqual((st, i["session"]["state"], i["session"]["writes"]), (200, "ended", 0), i)

    def test_2_armed_by_the_pc(self):
        s = self.start()
        self.assertEqual(s.req("GET", "/api/sd/ls?path=/")[0], 200)        # the PC's session (reads only)
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["pos"], b["mounted_number"]), ("ok", "quiesce lock find end bus netdown mount irqoff reboot", 4, 7), b)
        self.assertEqual((b["mount_in_session"], b["session"], b["reboots"]), (0, 0, 1), b)

    def test_3_not_while_a_question_waits(self):
        s = self.start()
        st, b = s.req("POST", "/api/sd/selftag?path=/03&remove=1")       # a question on the DC (A / B), nothing written
        self.assertEqual((st, b["pending"]), (202, "approval"), b)
        r = self.back(s)
        self.assertEqual((r["result"], r["steps"], r["gdemu_mounts"], r["session"], r["leaving"]), ("prompt", "", 0, 1, False), r)
        self.assertIn("Back refused: answer the question (A / B) first", self.screen(s)["lines"])
        s.req("POST", "/api/test/button?b=B")
        self.assertEqual(s.wait_approval(b["approval"])["state"], "denied")
        r = self.back(s)
        self.assertEqual((r["result"], r["mounted_number"], r["reboots"]), ("ok", 7, 1), r)

    def test_4_not_after_a_write(self):
        s = self.start()
        self.assertEqual(s.put_range("/api/sd/file?path=/05/new.txt&offset=0&size=3", b"new")[0], 201)
        b = self.back(s)
        # nothing touched: still armed, no `52 82`, no restart; the PC goes on
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["session"], b["reboots"], b["leaving"]),
                         ("written", "", 0, 1, 0, False), b)
        self.assertIn("Back refused: SD written, press RESET instead", self.screen(s)["lines"])
        self.assertEqual(s.req("GET", "/api/sd/ls?path=/05")[0], 200)
        # ended: the red RESET screen as before, and "back" still refuses
        self.assertEqual(s.req("POST", "/api/session/end", {})[0], 200)
        b = self.back(s)
        self.assertEqual((b["result"], b["gdemu_mounts"]), ("written", 0), b)
        self.assertTrue(self.screen(s)["banner"])

    def test_5_two_toolbox_folders(self):
        s = self.start(extra={"09": {"DC-Toolbox.cdi": TOOLBOX, "NETGD-MGR.TAG": b"tag\r\n"}}, fw_list="1,3,5,7,9")
        b = self.back(s)
        # which copy runs cannot be told: nothing is mounted, the session this run armed is ended again
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["session"], b["reboots"], b["leaving"]),
                         ("many", "quiesce lock arm find!", 0, 0, 0, False), b)
        self.assertEqual((b["netdowns"], b["http_hold"], b["net_down"]), (0, False, False), b)   # the network kept
        self.assertIn("Back failed: 2 DC TOOLBOX folders: press RESET", self.screen(s)["lines"])
        self.assert_idle_again(s)

    def test_6_untagged_toolbox(self):
        s = self.start(toolbox_tag=False)
        b = self.back(s)
        self.assertEqual((b["result"], b["gdemu_mounts"], b["session"], b["reboots"], b["netdowns"]), ("none", 0, 0, 0, 0), b)
        self.assertIn("Back failed: no tagged DC TOOLBOX folder", self.screen(s)["lines"])
        self.assert_idle_again(s)

    def test_7_firmware_refuses_52_82(self):
        s = self.start(fw_list="1,3,5")                 # the model knows no 4th image: CHECK, the disc stays
        b = self.back(s)
        # the only step that can fail after the network went down: no restart, no interrupts off; the screen says RESET
        # (the network cannot come back: no second net_init in KOS 2.3) and "back" stays off
        self.assertEqual((b["result"], b["steps"], b["pos"], b["gdemu_mounts"], b["session"], b["reboots"], b["irqoffs"]),
                         ("mount", "quiesce lock arm find end bus netdown mount!", 4, 0, 0, 0, 0), b)
        self.assertEqual((b["netdowns"], b["net_down"], b["leaving"]), (1, True, True), b)
        scr = self.screen(s)["lines"]
        self.assertIn("Back failed (52 82 4 refused): press RESET", scr)
        self.assertIn("Network off after a failed back: press RESET", scr)
        self.assertNotIn("hold Y 1 s: back to the DC Toolbox menu", scr)
        b = self.back(s)
        self.assertEqual((b["result"], b["gdemu_mounts"], b["netdowns"], b["reboots"]), ("netdown", 0, 1, 0), b)
        self.assertIn("Network is off: press RESET", self.screen(s)["lines"])

    def test_8_no_session(self):
        s = self.start()
        s.req("POST", "/api/test/sim?refuse_arm=1")
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["reboots"], b["leaving"]), ("noarm", "quiesce lock", 0, 0, False), b)
        self.assertEqual((b["netdowns"], b["http_hold"]), (0, False), b)
        st, i = s.req("GET", "/api/info")
        self.assertEqual(i["session"]["state"], "idle", i)

    def test_9_dcload(self):
        s = self.start(mode="dcload")
        self.assertIn("dcload: 'netgd end --exit' on the PC ends it", self.screen(s)["lines"])
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["session"]), ("dcload", "", 0, 0), b)

    def test_11_not_during_a_vmu_write_with_allow_all(self):
        # review: with "allow all" (START) a VMU write runs at once on the HTTP thread, without an approval: "back" must
        # wait for it (arch_menu in the middle of a VMU write would corrupt the VMU)
        import threading
        s = self.start()
        s.req("POST", "/api/test/vmu?slot=a1")
        st, b = s.req("POST", "/api/test/button?b=START")
        self.assertTrue(b["allow_all"], b)
        st, body, h = s.req("GET", "/api/vmu/a1", raw=True)
        etag = h["etag"]
        s.req("POST", "/api/test/sim?vmu_delay=1500")
        out = {}

        def put():
            out["r"] = s.req("PUT", "/api/vmu/a1/file/TESTSAVE?fmt=raw", pattern(1024, 4), {"If-Match": etag})
        t = threading.Thread(target=put)
        t.start()
        for _ in range(100):                        # the write has started (it holds the VMU for 1.5 s)
            st, scr = s.req("POST", "/api/test/back?clear=1")
            if scr["vmu_writes"]:
                break
            time.sleep(0.02)
        self.assertEqual(scr["vmu_writes"], 1, scr)
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["reboots"], b["leaving"]), ("busy", "", 0, 0, False), b)
        self.assertIn("Back refused: an SD job or VMU write is running", self.screen(s)["lines"])
        t.join(10)
        self.assertEqual(out["r"][0], 200, out)     # the write finished whole
        s.req("POST", "/api/test/sim?vmu_delay=0")
        b = self.back(s)
        self.assertEqual((b["result"], b["vmu_writes"], b["reboots"]), ("ok", 0, 1), b)
        # once "back" is under way a VMU write is not started (the API answers 503 leaving before it gets there)
        st, e = s.req("PUT", "/api/vmu/a1/file/TESTSAV2?fmt=raw", pattern(512, 5), {"If-Match": etag})
        self.assertEqual((st, e["error"]), (503, "leaving"), e)

    def test_12_pc_connections_end_first(self):
        # an idle keep-alive connection of the PC ends at once; a PC in the middle of a request (its head not all sent)
        # keeps "back" from going on: refused after MGR_BACK_QUIESCE_MS, nothing touched, the PC served again
        s = self.start()
        ka = socket.create_connection(("127.0.0.1", s.port), timeout=10)
        ka.sendall(b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive\r\n\r\n")
        self.assertIn(b"200", ka.recv(4096).split(b"\r\n")[0])
        half = socket.create_connection(("127.0.0.1", s.port), timeout=10)
        half.sendall(b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\n")         # no end of the head
        time.sleep(0.2)
        t0 = time.time()
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["netdowns"], b["leaving"], b["http_hold"]),
                         ("pcbusy", "", 0, 0, False, False), b)
        self.assertGreaterEqual(time.time() - t0, 2.5)
        self.assertIn("Back refused: the PC is still busy, try again", self.screen(s)["lines"])
        half.close()
        self.assertEqual(s.req("GET", "/api/sd/ls?path=/")[0], 200)
        self.assertEqual(ka.recv(4096), b"")                   # the keep-alive one was closed by the hold
        ka.close()
        time.sleep(0.2)
        b = self.back(s)
        self.assertEqual((b["result"], b["reboots"]), ("ok", 1), b)

    def test_13_stock_gdemu(self):
        # the project rule: a stock GDEMU gets 52 00 and nothing else, from the pad as well.  52 00 at start said 5.20.5:
        # the hint does not offer "back", and Y sends nothing (no E0 03 / E0 10, not even 52 00 again)
        s = self.start(stock=True)
        scr = self.screen(s)["lines"]
        self.assertIn("no back here (NetGD not found): RESET to leave", scr)
        self.assertNotIn("hold Y 1 s: back to the DC Toolbox menu", scr)
        st, before = s.req("POST", "/api/test/back?clear=1")
        self.assertEqual((before["e0_packets"], before["packets"]), (0, 1), before)          # the one 52 00 at start
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["e0_packets"], b["packets"], b["gdemu_mounts"], b["reboots"]),
                         ("notnetgd", "", 0, 1, 0, 0), b)
        self.assertEqual((b["netdowns"], b["http_hold"], b["leaving"]), (0, False, False), b)
        self.assertIn("Back refused: GDEMU 5.20.5 is not NetGD", self.screen(s)["lines"])
        self.assertEqual(s.req("GET", "/api/info")[0], 200)                                  # the PC still served

    def test_13b_stock_gdemu_pc_requests(self):
        # review (stage 0): the PC's ARM and SD requests send a stock GDEMU no E0 packet either, standalone (52 00 at
        # start) and under dcload (52 00 at the first ARM); the answer is 503 no_sdw
        for mode in ("standalone", "dcload"):
            s = self.start(stock=True, mode=mode)
            st, b = s.req("POST", "/api/session/arm")
            self.assertEqual((st, b["error"]), (503, "no_sdw"), b)
            self.assertIn("52 00", b["message"], b)
            st, b = s.req("GET", "/api/sd/ls?path=/")
            self.assertEqual((st, b["error"]), (503, "no_sdw"), b)
            st, b = s.req("POST", "/api/session/arm")
            self.assertEqual(st, 503, b)
            s.req("POST", "/api/session/end", {})
            st, info = s.req("GET", "/api/info")
            self.assertEqual((st, info["firmware"]["netgd"]), (200, False), info)
            st, r = s.req("POST", "/api/test/back?clear=1")
            self.assertEqual((r["e0_packets"], r["packets"], r["session"]), (0, 1, 0), (mode, r))   # one 52 00 in all

    def test_13c_timed_out_52_00_is_recovered(self):
        # review (Fable, stage 0): a 52 00 that times out leaving DRQ set made every later ARM fail until a reset.  The
        # probe now drains it (fw_xfer_recover, no command) and sends 52 00 once more - and nothing else to a stock one
        s = self.start(mode="dcload")                   # dcload: no 52 00 at start, the first ARM asks
        st, r = s.req("POST", "/api/test/sim?stuck52=1")
        rec0 = r["recover_calls"]
        st, b = s.req("POST", "/api/session/arm")
        self.assertEqual(st, 200, b)
        st, r = s.req("POST", "/api/test/sim")
        self.assertEqual((r["recover_calls"] - rec0, r["drq_stuck"], r["session"]), (1, 0, 1), r)
        s.req("POST", "/api/session/end", {})
        s = self.start(mode="dcload", stock=True)
        s.req("POST", "/api/test/sim?stuck52=1")
        st, b = s.req("POST", "/api/session/arm")
        self.assertEqual((st, b["error"]), (503, "no_sdw"), b)
        self.assertIn("not NetGD", b["message"], b)
        st, r = s.req("POST", "/api/test/back?clear=1")
        self.assertEqual((r["e0_packets"], r["packets"]), (0, 2), r)                       # 52 00 twice, nothing else
        st, r = s.req("POST", "/api/test/sim")
        self.assertEqual((r["recover_calls"], r["drq_stuck"]), (1, 0), r)

    def test_14_no_info_after_the_session_end(self):
        # review (R254): INFO unanswered after DISARM is not "ended": refused before `52 82`, the network kept
        s = self.start()
        s.req("POST", "/api/test/sim?info_fail_unarmed=1")
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["reboots"], b["netdowns"], b["leaving"]),
                         ("disarm", "quiesce lock arm find end!", 0, 0, 0, False), b)
        self.assertIn("Back failed: no INFO after the session end", self.screen(s)["lines"])
        s.req("POST", "/api/test/sim?info_fail_unarmed=0")
        self.assert_idle_again(s)

    def test_15_more_tagged_folders_than_kept(self):
        # review (R254): past MGR_SELF_MAX (32) tagged folders the rest is not seen: "exactly one" cannot be told
        extra = dict(("%02d" % n, {"readme.txt": b"x\r\n", "NETGD-MGR.TAG": b"tag\r\n"}) for n in range(10, 43))
        s = self.start(extra=extra)
        b = self.back(s)
        self.assertEqual((b["result"], b["steps"], b["gdemu_mounts"], b["reboots"], b["netdowns"]),
                         ("many", "quiesce lock arm find!", 0, 0, 0), b)
        self.assertIn("Back failed: 35 tagged folders (max 32)", self.screen(s)["lines"])
        self.assert_idle_again(s)

    def test_16_long_poll_does_not_hold_back(self):
        # review (R255): a GET /api/events long poll (up to 25 s) answers as soon as "back" holds the server, instead
        # of making it refuse with "the PC is still busy"
        import threading
        s = self.start()
        st, ev = s.req("GET", "/api/events")
        out = {}

        def poll():
            t0 = time.time()
            out["r"] = s.req("GET", "/api/events?since=%d&timeout=20" % ev["seq"])
            out["t"] = time.time() - t0
        t = threading.Thread(target=poll)
        t.start()
        time.sleep(0.3)                             # the poll is waiting in its handler
        b = self.back(s)
        t.join(10)
        self.assertEqual((b["result"], b["reboots"]), ("ok", 1), b)
        self.assertEqual(out["r"][0], 200, out)
        self.assertLess(out["t"], 5, out)

    def test_10_real_toolbox_cdi(self):
        # the DC-Toolbox.cdi of make toolsdisc (mkdcdisc's layout, not the test's): found by its IP.BIN title too
        if not os.path.exists(TOOLS_CDI):
            self.skipTest("no DC-Toolbox.cdi (tools/netgd-menu: make toolsdisc)")
        with open(TOOLS_CDI, "rb") as f:
            cdi = f.read()
        s = self.start(extra={"07": {"DC-Toolbox.cdi": cdi, "name.txt": b"DC TOOLBOX\r\n", "NETGD-MGR.TAG": b"tag\r\n"}})
        b = self.back(s)
        self.assertEqual((b["result"], b["folder"], b["pos"], b["mounted_number"], b["reboots"]), ("ok", "/07", 4, 7, 1), b)


if __name__ == "__main__":
    unittest.main(verbosity=2)
