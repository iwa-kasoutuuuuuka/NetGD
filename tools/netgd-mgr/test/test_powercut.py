"""Power-cut sweeps of netgd-mgr's host build (LOG R233): the card loses power after N sector writes of a plain PUT
(the R231 one-run path and the FIL path) or of a cue image job (R230), the server is killed (what FatFs held in RAM
is lost), and an independent FAT checker (tools/netgd-recv/test/fatcheck.py) looks at the image:
  - no structural error (chains, cross-links, sizes vs cluster counts, LFN checksums), both FAT copies equal;
  - lost clusters only where FatFs itself leaves them (a cut inside an allocation or a truncation), never during
    the data of a one-run upload;
  - the final name is either absent, the complete old file or the complete new file; a visible image folder (DISC.CUE)
    holds the complete set;
then a fresh server finishes the same transfer and the card is checked again.  Then a netgd-mgr restart in the middle of
an upload driven by the PC client (tools/netgd), and the edge sizes of the one-run path on cards of several cluster
sizes.

    python test/test_powercut.py           quick: every write of the metadata phases, ~12 spread over the data
    NETGD_SWEEP=full python test/...       every write
"""
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from urllib.parse import quote

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from test_http import EXE, REPO, Srv, crc, free_port, hx, manifest, pattern   # noqa: E402

sys.path.insert(0, os.path.join(REPO, "tools", "netgd-recv", "test"))
import fatcheck   # noqa: E402

FULL = os.environ.get("NETGD_SWEEP", "").lower() == "full"


class Server(object):
    def __init__(self, img, tmp, tag="srv"):
        self.port = free_port()
        self.log = open(os.path.join(tmp, tag + ".log"), "a")
        self.proc = subprocess.Popen([EXE, "serve", img, "--port", str(self.port), "--mode", "dcload", "--pc-root", tmp,
                                      "--keepalive-ms", "200", "--quiet"], stdout=self.log, stderr=subprocess.STDOUT)
        self.s = Srv(self.port)
        for _ in range(200):
            try:
                self.s.req("GET", "/api/info")
                return
            except OSError:
                time.sleep(0.05)
        raise AssertionError("server did not start")

    def stop(self):
        self.proc.kill()
        self.proc.wait()
        self.log.close()


def copy(src, dst):
    for _ in range(40):
        try:
            shutil.copyfile(src, dst)
            return
        except OSError:
            time.sleep(0.05)
    shutil.copyfile(src, dst)


def writes(s):
    return s.req("GET", "/api/test/sim")[1]["sector_writes"]


def upload(s, path, data, rng=16384, contig=True, marks=None):
    """a plain PUT range by range (as tools/netgd sends it); (status, body) of the last answer, or (None, error) when
    the connection failed.  marks: sector-write counts after the first range and before the last one"""
    off, size = 0, len(data)
    st, b = None, None
    while off < size:
        n = min(rng, size - off)
        last = off + n == size
        if last and marks is not None:
            marks["before_last"] = writes(s)
        q = "/api/sd/file?path=%s&offset=%d&size=%d&overwrite=1" % (quote(path), off, size)
        if off == 0 and contig:
            q += "&contig=1"
        h = {"X-CRC32": hx(crc(data[off:off + n]))}
        if last:
            h["X-File-CRC32"] = hx(crc(data))
        try:
            st, b = s.req("PUT", q, data[off:off + n], h)
        except OSError as e:
            return None, e
        if st not in (200, 201):
            return st, b
        if off == 0 and marks is not None:
            marks["first"] = writes(s)
        off += n
    return st, b


def points(total, phases):
    """cut positions: every write inside the given (lo, hi) phases, plus about a dozen spread over everything"""
    if FULL:
        return list(range(0, total + 1))
    pts = set()
    for lo, hi in phases:
        pts.update(range(max(0, lo), min(total, hi) + 1))
    pts.update(range(0, total + 1, max(1, total // 12)))
    pts.add(total)
    return sorted(pts)


def check(test, img, what, max_lost=0, max_mismatch=None):
    """structure; lost clusters and FAT 1 / FAT 2 differences up to the given counts (FatFs writes FAT 1, then FAT 2,
    so a cut inside a FAT update leaves them different; max_mismatch None: 0 when max_lost is 0, else any)"""
    fc = fatcheck.Fat32(img)
    test.assertEqual(fc.errors, [], what)
    if max_mismatch is None:
        max_mismatch = 0 if max_lost == 0 else 10 ** 9
    test.assertLessEqual(fc.fat_mismatch(), max_mismatch, what + ": FAT copies differ")
    test.assertLessEqual(fc.lost_clusters(), max_lost, what + ": lost clusters")
    return fc


def check_clean(test, img, what):
    """after a clean run: no lost clusters and FSInfo's free count (when known) is the FAT's"""
    fc = check(test, img, what)
    fi = fc.fsinfo_free()
    if fi is not None and fi != 0xFFFFFFFF:
        test.assertEqual(fi, fc.free_clusters(), what + ": FSInfo free count")
    return fc


class PowerCutTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not os.path.exists(EXE):
            raise unittest.SkipTest("build the host server first: make -f Makefile.host")
        cls.tmp = tempfile.mkdtemp(prefix="netgd_cut_")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def card(self, name, mib=40, cluster=512, setup=None):
        """a fresh card image; setup(s) runs on a server first (then the card is checked clean)"""
        img = os.path.join(self.tmp, name)
        subprocess.check_call([EXE, "mkimage", img, str(mib), str(cluster)])
        if setup:
            srv = Server(img, self.tmp)
            try:
                setup(srv.s)
                srv.s.req("POST", "/api/session/end", {})
            finally:
                srv.stop()
        check_clean(self, img, "base card %s" % name)
        return img

    # ------------------------------------------------------------ plain PUT

    def _sweep_put(self, tag, size, old_size, cluster=512, rng=16384, contig=True, expect_path="put_direct", crowd=0):
        old = pattern(old_size, 1) if old_size else None
        new = pattern(size, 2)
        path = "/PC/Game (Track 1).bin"

        def setup(s):
            self.assertEqual(s.req("POST", "/api/sd/mkdir?path=/PC")[0], 201)
            self.assertEqual(upload(s, "/PC/other.bin", pattern(70000, 3))[0], 201)
            if old:
                self.assertEqual(upload(s, path, old)[0], 201)
            self.assertEqual(upload(s, "/PC/after.bin", pattern(5000, 4))[0], 201)
            for k in range(crowd):          # the tmp's entry then lands in another directory sector than the target's
                self.assertEqual(upload(s, "/PC/crowd file %02d.txt" % k, b"c%d" % k)[0], 201)

        base = self.card(tag + ".img", mib={512: 40, 1024: 72, 4096: 280}[cluster], cluster=cluster, setup=setup)
        csz = cluster
        new_cl = (size + csz - 1) // csz
        old_cl = (old_size + csz - 1) // csz if old else 0
        # the reference run: where the phases are
        ref = os.path.join(self.tmp, tag + "-ref.img")
        copy(base, ref)
        srv = Server(ref, self.tmp)
        try:
            srv.s.req("GET", "/api/sd/ls?path=/")
            st0 = srv.s.req("GET", "/api/test/sim")[1]
            w0 = st0["sector_writes"]
            marks = {}
            st, b = upload(srv.s, path, new, rng, contig, marks)
            self.assertEqual(st, 200 if old else 201, b)
            st1 = srv.s.req("GET", "/api/test/sim")[1]
            self.assertEqual(st1[expect_path], st0[expect_path] + 1, (st0, st1))
            total = writes(srv.s) - w0
        finally:
            srv.stop()
        check_clean(self, ref, tag + " reference")
        first, before_last = marks["first"] - w0, marks["before_last"] - w0
        pts = points(total, [(0, first + 2), (before_last - 2, total)])
        stats = {"cuts": 0, "old": 0, "new": 0, "absent": 0, "lost_max": 0, "total": total, "first": first,
                 "before_last": before_last}
        for n in pts:
            img = os.path.join(self.tmp, tag + "-cut.img")
            copy(base, img)
            srv = Server(img, self.tmp)
            try:
                srv.s.req("GET", "/api/sd/ls?path=/")
                srv.s.req("GET", "/api/test/sim?cut_after=%d" % n)
                st, b = upload(srv.s, path, new, rng, contig)
                if n < total:
                    self.assertNotIn(st, (200, 201), "cut %d of %d: the upload cannot have finished" % (n, total))
            finally:
                srv.stop()
            what = "%s cut %d/%d" % (tag, n, total)
            # FatFs leaves lost clusters only inside an allocation (f_expand / FIL growth: the FAT before the entry)
            # or a truncation (the entry before the FAT): the new file's at the start, the old file's at the end
            if expect_path != "put_direct":
                allow = new_cl + old_cl + 2     # FIL: the entry is written only at the end (f_sync)
            elif n <= first:
                allow = new_cl + 2
            elif n >= before_last:
                allow = old_cl + 2
            else:
                allow = 0 if expect_path == "put_direct" else new_cl + 2
            fc = check(self, img, what, allow)
            lost = fc.lost_clusters()
            stats["lost_max"] = max(stats["lost_max"], lost)
            files = {p.lower(): p for p in fc.files}
            p = files.get(path.lower())
            if p is None:
                stats["absent"] += 1
                self.assertIsNone(old if n < before_last else None, what + ": the old file vanished before the end")
            else:
                got = fc.read_file(p)
                if got == new:
                    stats["new"] += 1
                elif old is not None and got == old:
                    stats["old"] += 1
                else:
                    self.fail(what + ": the final name holds neither the old nor the new file (%d bytes)" % len(got))
            for k in ("/pc/other.bin", "/pc/after.bin"):
                self.assertIn(k, files, what)
            self.assertEqual(fc.read_file(files["/pc/other.bin"]), pattern(70000, 3), what)
            # recovery: a fresh netgd-mgr, the whole upload again
            srv = Server(img, self.tmp)
            try:
                st, b = upload(srv.s, path, new, rng, contig)
                self.assertIn(st, (200, 201), "%s recovery: %r" % (what, b))
                srv.s.req("POST", "/api/session/end", {})
            finally:
                srv.stop()
            mm = fc.fat_mismatch()
            fc = check(self, img, what + " after recovery", lost, mm)      # nothing new is lost
            files = {q.lower(): q for q in fc.files}
            self.assertEqual(fc.read_file(files[path.lower()]), new, what + " after recovery")
            self.assertNotIn("/pc/~ngtmp.$$$", files, what + ": leftover after recovery")
            stats["cuts"] += 1
        print("\n%s: %s" % (tag, stats))
        return stats

    def test_1_put_direct_overwrite(self):
        st = self._sweep_put("direct-ow", 1536 * 1024 + 777, 1200 * 1024 + 5)
        self.assertGreater(st["new"], 0)
        self.assertGreater(st["old"], 0)

    def test_2_put_direct_fresh_4k(self):
        st = self._sweep_put("direct-4k", 1024 * 1024 + 3 * 128 * 1024, 0, cluster=4096, rng=10000)
        self.assertGreater(st["new"], 0)

    def test_1b_put_direct_overwrite_crowded_folder(self):
        """the rename of ~NGTMP.$$$ when its entry and the final name's entry are in different directory sectors"""
        self._sweep_put("direct-crowd", 1024 * 1024 + 4096, 600 * 1024, crowd=24)

    def test_3_put_fil_overwrite(self):
        """the FIL path (a file below 1 MiB): the same invariants, except that a cut while the file grows may leave
        its clusters lost (FatFs writes the chain before the entry; pre-existing, not R231)"""
        st = self._sweep_put("fil-ow", 300 * 1024 + 11, 200 * 1024, expect_path="put_fil")
        self.assertGreater(st["new"], 0)

    # ------------------------------------------------------------ cue image job

    def _cue_files(self):
        t1, t2 = "Game (Japan) (Track 1).bin", "Game (Japan) (Track 2).bin"
        cue = ('FILE "%s" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n'
               'FILE "%s" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 01 00:00:00\r\n' % (t1, t2)).encode("ascii")
        return [(t1, pattern(2352 * 150, 7)), (t2, pattern(2352 * 90 + 0, 8)), ("name.txt", b"Game\n"),
                ("disc.cue", cue)]

    def _send_cue(self, s, files, marks=None, rng=64 * 1024):
        """the image job as tools/netgd drives it; the last state, or None when the connection or the card failed"""
        body = {"manifest": manifest("50", files, "disc.cue", "cue"), "mode": "resume"}
        try:
            st, j = s.req("POST", "/api/sd/image", body)
            if st not in (200, 201):
                return None
            if marks is not None:
                marks["begun"] = writes(s)
            jid = j["job"]
            while j["state"] == "transfer":
                i = j["next"]
                f = j["files"][i]
                data = files[i][1]
                off = f["have"]
                n = min(rng, len(data) - off)
                st, j = s.put_range("/api/sd/image/%s/data?index=%d&offset=%d" % (jid, i, off), data[off:off + n])
                if st != 200:
                    return None
            if j["state"] == "complete":
                return j
            if j["state"] != "written":
                return None
            if marks is not None:
                marks["written"] = writes(s)
            st, r = s.req("POST", "/api/sd/image/%s/commit" % jid, {"verify": True})
            if st != 202:
                return None
            j = s.wait_job(jid)
            return j if j["state"] == "complete" else None
        except OSError:
            return None

    def _image_ok(self, fc, files, what):
        got = fc.folder_files("/50")
        names = {k.lower(): k for k in got}
        for name, data in files:
            key = "disc.cue" if name == "disc.cue" else name.lower()
            self.assertIn(key, names, what)
            self.assertEqual(fc.read_file("/50/" + names[key]), data, what + ": " + name)

    def test_4_cue_job(self):
        files = self._cue_files()
        base = self.card("cue.img", setup=lambda s: self.assertEqual(s.req("POST", "/api/sd/mkdir?path=/PC")[0], 201))
        ref = os.path.join(self.tmp, "cue-ref.img")
        copy(base, ref)
        srv = Server(ref, self.tmp)
        try:
            srv.s.req("GET", "/api/sd/ls?path=/")
            w0 = writes(srv.s)
            marks = {}
            j = self._send_cue(srv.s, files, marks)
            self.assertIsNotNone(j)
            self.assertTrue(j["result"]["verified"], j)
            total = writes(srv.s) - w0
        finally:
            srv.stop()
        fc = check_clean(self, ref, "cue reference")
        self._image_ok(fc, files, "cue reference")
        begun, written = marks["begun"] - w0, marks["written"] - w0
        stats = {"cuts": 0, "visible": 0, "invisible": 0, "lost_max": 0, "total": total}
        for n in points(total, [(0, begun + 2), (written - 2, total)]):
            img = os.path.join(self.tmp, "cue-cut.img")
            copy(base, img)
            srv = Server(img, self.tmp)
            try:
                srv.s.req("GET", "/api/sd/ls?path=/")
                srv.s.req("GET", "/api/test/sim?cut_after=%d" % n)
                j = self._send_cue(srv.s, files)
                if n < total:
                    self.assertIsNone(j, "cut %d of %d" % (n, total))
            finally:
                srv.stop()
            what = "cue cut %d/%d" % (n, total)
            fc = check(self, img, what, max_lost=10 ** 6 if n <= begun else 1)
            lost, mm = fc.lost_clusters(), fc.fat_mismatch()
            stats["lost_max"] = max(stats["lost_max"], lost)
            got = fc.folder_files("/50")
            if any(k.lower().endswith(".cue") for k in got):
                stats["visible"] += 1
                self._image_ok(fc, files, what + " (visible)")      # never a visible, incomplete set
            else:
                stats["invisible"] += 1
            # recovery: a restarted netgd-mgr resumes the job from NETGD.CKP (or starts it again)
            srv = Server(img, self.tmp)
            try:
                j = self._send_cue(srv.s, files)
                self.assertIsNotNone(j, what + " recovery")
                srv.s.req("POST", "/api/session/end", {})
            finally:
                srv.stop()
            fc = check(self, img, what + " after recovery", lost, mm)
            self._image_ok(fc, files, what + " after recovery")
            self.assertFalse([k for k in fc.folder_files("/50") if k.lower().endswith((".ngp", ".ckp"))], what)
            stats["cuts"] += 1
        print("\ncue job: %s" % stats)
        self.assertGreater(stats["visible"], 0)

    # ------------------------------------------------------------ restart in the middle (PC client)

    def test_5_restart_mid_upload_client_resends(self):
        """netgd-mgr is restarted while the PC client (tools/netgd) uploads a one-run file: what was gathered in RAM is
        gone (have = 0 after the restart), the client starts the file over and the result is complete and clean"""
        sys.path.insert(0, os.path.join(REPO, "tools", "netgd"))
        from netgd import client as cl
        img = self.card("restart.img", setup=lambda s: self.assertEqual(s.req("POST", "/api/sd/mkdir?path=/PC")[0], 201))
        data = pattern(3 * 1024 * 1024 + 4321, 5)
        srv = Server(img, self.tmp)
        port = srv.port
        c = cl.NetgdClient("127.0.0.1", port, timeout=10, retries=40)
        c.backoff_s = 0.1
        seen = []
        res = {}

        def prog(done, size):
            seen.append(done)

        def run():
            try:
                res["r"] = c.write_file("/PC/r.bin", data, len(data), overwrite=True, progress=prog)
            except Exception as e:     # noqa: BLE001
                res["e"] = e

        t = threading.Thread(target=run)
        t.start()
        while not seen or seen[-1] < 1024 * 1024 + 100000:
            time.sleep(0.01)
            self.assertTrue(t.is_alive(), res)
        srv.stop()
        # a new netgd-mgr on the same port (the PC client keeps retrying)
        log = open(os.path.join(self.tmp, "restart2.log"), "a")
        proc = subprocess.Popen([EXE, "serve", img, "--port", str(port), "--mode", "dcload", "--pc-root", self.tmp,
                                 "--keepalive-ms", "200", "--quiet"], stdout=log, stderr=subprocess.STDOUT)
        try:
            t.join(120)
            self.assertFalse(t.is_alive())
            self.assertNotIn("e", res, res)
            self.assertTrue(res["r"]["complete"])
            self.assertTrue(any(b < a for a, b in zip(seen, seen[1:])), "the client started over after the restart")
            Srv(port).req("POST", "/api/session/end", {})
        finally:
            proc.kill()
            proc.wait()
            log.close()
        fc = check(self, img, "after restart", max_lost=10 ** 6)
        files = {q.lower(): q for q in fc.files}
        self.assertEqual(fc.read_file(files["/pc/r.bin"]), data)
        self.assertNotIn("/pc/~ngtmp.$$$", files)


class EdgeSizeTest(unittest.TestCase):
    """the one-run path at the edges: 1 MiB - 1 (FIL), 1 MiB, 1 MiB + 1, multiples of 128 KiB and of the cluster, a file
    ending mid-sector, ranges that are not multiples of 512 with a short last one, on cards with 512 B .. 16 KiB
    clusters (32 KiB: see test_sizes_by_cluster); a nearly full card; fragmented free space (FIL path); > 4 GiB refused"""

    @classmethod
    def setUpClass(cls):
        if not os.path.exists(EXE):
            raise unittest.SkipTest("build the host server first: make -f Makefile.host")
        cls.tmp = tempfile.mkdtemp(prefix="netgd_edge_")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def _card(self, cluster):
        mib = {512: 40, 1024: 72, 4096: 280, 16384: 1100, 32768: 2200}[cluster]
        img = os.path.join(self.tmp, "c%d.img" % cluster)
        subprocess.check_call([EXE, "mkimage", img, str(mib), str(cluster)])
        return img

    def _put_get(self, s, path, data, rng, expect):
        st0 = s.req("GET", "/api/test/sim")[1]
        st, b = upload(s, path, data, rng)
        self.assertIn(st, (200, 201), (path, len(data), b))
        self.assertEqual(b["crc32"], hx(crc(data)))
        st1 = s.req("GET", "/api/test/sim")[1]
        self.assertEqual(st1[expect], st0[expect] + 1, (path, len(data), expect))
        st, r = s.req("POST", "/api/sd/verify", {"path": path, "crc32": hx(crc(data))})
        self.assertTrue(s.wait_job(r["job"])["result"]["ok"], (path, len(data)))

    def test_sizes_by_cluster(self):
        M, K = 1024 * 1024, 128 * 1024
        # 32 KiB clusters need a card > 2 GiB: the host card (test/dev_file.c) seeks with a 32-bit long on Windows
        clusters = [512, 1024, 4096, 16384] if FULL else [512, 4096]
        for cl in clusters:
            img = self._card(cl)
            srv = Server(img, self.tmp, "edge%d" % cl)
            try:
                self.assertEqual(srv.s.req("POST", "/api/sd/mkdir?path=/E")[0], 201)
                cases = [(M - 1, "put_fil", 16384), (M, "put_direct", 16384), (M + 1, "put_direct", 16384),
                         (M + K, "put_direct", 1 << 20), (2 * M + 511, "put_direct", 10000), (M + cl, "put_direct", 70001),
                         (M + cl - 1, "put_direct", 16384), (M + 3 * K + 1, "put_direct", 131072 + 5),
                         (M + 7, "put_direct", 1 << 20)]
                for i, (size, expect, rng) in enumerate(cases):
                    data = pattern(size, i + cl % 7)
                    self._put_get(srv.s, "/E/f%d.bin" % i, data, rng, expect)
                srv.s.req("POST", "/api/session/end", {})
            finally:
                srv.stop()
            fc = check_clean(self, img, "cluster %d" % cl)
            for i, (size, _e, _r) in enumerate(cases):
                self.assertEqual(fc.read_file("/E/f%d.bin" % i), pattern(size, i + cl % 7), (cl, i))
            os.remove(img)

    def test_nearly_full_and_fragmented(self):
        img = self._card(512)
        srv = Server(img, self.tmp, "full")
        s = srv.s
        try:
            self.assertEqual(s.req("POST", "/api/sd/mkdir?path=/F")[0], 201)
            st, fs = s.req("GET", "/api/sd/statfs?exact=1")
            free = fs["free_bytes"]
            # fill the card with 300 KiB files (FIL path), then free every other one: no 1.2 MiB run is left
            n = 0
            while True:
                st, fs = s.req("GET", "/api/sd/statfs")
                if fs["free_bytes"] < 2 * 300 * 1024:
                    break
                st, b = upload(s, "/F/fill%03d.bin" % n, pattern(300 * 1024, n % 5))
                self.assertEqual(st, 201, b)
                n += 1
            for k in range(0, n, 2):
                self.assertEqual(s.req("DELETE", "/api/sd/file?path=/F/fill%03d.bin" % k)[0], 200)
            st, fs = s.req("GET", "/api/sd/statfs?exact=1")
            self.assertGreater(fs["free_bytes"], 2 * 1024 * 1024)
            data = pattern(1200 * 1024, 9)
            st0 = s.req("GET", "/api/test/sim")[1]
            st, b = upload(s, "/F/frag.bin", data)
            self.assertEqual(st, 201, b)
            st1 = s.req("GET", "/api/test/sim")[1]
            self.assertEqual((st1["put_fil"], st1["put_direct"]), (st0["put_fil"] + 1, st0["put_direct"]))
            # more than the free space: 507 before anything is allocated
            st, fs = s.req("GET", "/api/sd/statfs?exact=1")
            big = fs["free_bytes"] + 1
            st, b = s.req("PUT", "/api/sd/file?path=/F/toobig.bin&offset=0&size=%d&contig=1" % big, b"x", {"X-CRC32": hx(crc(b"x"))})
            self.assertEqual((st, b["error"]), (507, "no_space"))
            # beyond FAT32's 4 GiB - 1
            st, b = s.req("PUT", "/api/sd/file?path=/F/huge.bin&offset=0&size=%d" % (1 << 32), b"x", {"X-CRC32": hx(crc(b"x"))})
            self.assertEqual((st, b["error"]), (400, "bad_param"))
            s.req("POST", "/api/session/end", {})
        finally:
            srv.stop()
        fc = check_clean(self, img, "nearly full")
        self.assertEqual(fc.read_file("/F/frag.bin"), data)
        self.assertGreater(fc.runs("/F/frag.bin"), 1)
        self.assertNotIn("/F/~NGTMP.$$$", fc.files)


if __name__ == "__main__":
    unittest.main(verbosity=2)
