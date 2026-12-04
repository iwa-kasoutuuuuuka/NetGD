"""netgd.ops against the fake DC: image send (HTTP and /pc/), slot auto, resume, rearm, guard; file get/put."""

import os
import unittest

from support import DcTest, pattern

from netgd import client as cl
from netgd import ops


def sd_names(dc, folder):
    return sorted(dc.node(folder).kids[k].name for k in dc.node(folder).kids)


class SendTest(DcTest):
    def test_gdi_over_http(self):
        img = self.make_gdi()
        seen = []
        r = ops.send_image(self.c, img, progress=lambda d, t, n: seen.append((d, t)))
        self.assertEqual(r["folder"], "/02")
        self.assertEqual(r["via"], "http")
        self.assertEqual(sd_names(self.dc, "/02"), ["DISC.GDI", "NETGD.MF", "name.txt", "track01.bin", "track02.raw",
                                                    "track03.bin"])
        self.assertEqual(self.dc.read("/02/track01.bin"), pattern(30 * 2352, 1))
        self.assertEqual(self.dc.read("/02/name.txt"), b"Game\n")
        self.assertIn(b'track01.bin', self.dc.read("/02/DISC.GDI"))
        self.assertEqual(seen[-1][0], seen[-1][1])
        res = self.c.verify("/02")
        self.assertTrue(res["ok"])
        self.assertEqual(len(res["files"]), 5)
        # a second send of the same image to the same folder: already complete, nothing sent
        self.dc.requests.clear()
        r2 = ops.send_image(self.c, img, slot=2)
        self.assertTrue(r2["resumed"])
        self.assertFalse(any(m == "PUT" for m, _p in self.dc.requests))
        # auto picks the next free number
        self.assertEqual(ops.send_image(self.c, self.make_cdi(), title="Skies")["folder"], "/03")
        self.assertEqual(sd_names(self.dc, "/03"), ["DISC.CDI", "NETGD.MF", "name.txt"])

    def test_resume_after_interruption(self):
        img = self.make_gdi(sizes=(40, 30, 20))

        class Stop(Exception):
            pass

        def boom(done, total, name):
            if done > 60000:
                raise Stop()
        with self.assertRaises(Stop):
            ops.send_image(self.c, img, progress=boom)
        pr = self.c.probe("/02")
        self.assertEqual(pr["class"], "partial")
        self.assertEqual(pr["ckp"]["state"], 2)
        # the interrupted send told the DC to stop its job: the same command again resumes (no `busy`)
        self.assertEqual([j.state for j in self.dc.jobs.values() if j.kind == "image"], ["stopped"])
        self.dc.requests.clear()
        r = ops.send_image(self.c, img)                                     # slot auto finds the partial folder
        self.assertEqual(r["folder"], "/02")
        self.assertTrue(r["resumed"])
        first = [p for m, p in self.dc.requests if m == "PUT"]
        self.assertLess(len(first), (40 * 2352 + 30 * 2352 + 20 * 2048) // 4096)
        self.assertTrue(self.c.verify("/02")["ok"])
        self.assertFalse(self.dc.exists("/02/NETGD.CKP"))

    def test_job_left_open_by_a_killed_sender(self):
        """the sender died without a word (no DELETE): its open job would answer every later send with `busy`"""
        img = self.make_gdi(sizes=(40, 30, 20))
        plan = ops.plan_image(img, slot=2)
        j = self.c.image_begin(plan.manifest().render(), None, "resume")
        self.assertEqual(j["state"], "transfer")
        # another image into another folder: that job is not ours to stop
        with self.assertRaises(cl.Busy):
            ops.send_image(self.c, self.make_cdi(), slot=3)
        self.assertEqual(self.dc.jobs[j["job"]].state, "transfer")
        # the same image into the same folder: the stale job is stopped and the send goes on
        logs = []
        r = ops.send_image(self.c, img, slot=2, log=lambda k, kw: logs.append(k))
        self.assertIn("stale_job", logs)
        self.assertTrue(r["resumed"])
        self.assertTrue(self.c.verify("/02")["ok"])

    def test_keyboard_interrupt_stops_the_dc_job(self):
        img = self.make_gdi(sizes=(40, 30, 20))

        def ctrl_c(done, total, name):
            if done > 60000:
                raise KeyboardInterrupt()
        with self.assertRaises(KeyboardInterrupt):
            ops.send_image(self.c, img, progress=ctrl_c)
        self.assertEqual([j.state for j in self.dc.jobs.values() if j.kind == "image"], ["stopped"])
        self.assertTrue(ops.send_image(self.c, img)["resumed"])

    def test_rearm_once(self):
        img = self.make_gdi()
        self.dc.lose_arm_after_bytes = 50000
        logs = []
        r = ops.send_image(self.c, img, log=lambda k, kw: logs.append(k))
        self.assertIn("rearm", logs)
        self.assertEqual(r["folder"], "/02")
        self.assertTrue(self.c.verify("/02")["ok"])

    def test_corrupt_ranges_and_readback(self):
        img = self.make_gdi()
        self.dc.corrupt_puts = 3
        ops.send_image(self.c, img, slot=7)
        self.assertTrue(self.c.verify("/07")["ok"])

    def test_guard_and_space(self):
        img = self.make_gdi()
        with self.assertRaises(cl.Protected):
            ops.send_image(self.c, img, slot=1)
        self.dc.mounted = "/GAMES/X"
        with self.assertRaises(cl.Protected):
            ops.send_image(self.c, img, name="GAMES/X")
        self.dc.fragmented = True
        with self.assertRaises(cl.Fragmented):
            ops.send_image(self.c, img, slot=4)
        self.assertFalse(self.dc.exists("/04"))
        self.assertEqual(ops.send_image(self.c, img, slot=4, allow_fragmented=True)["folder"], "/04")
        self.dc.total_bytes = 100000
        with self.assertRaises(cl.NoSpace):
            ops.send_image(self.c, img, slot=5)

    def test_new_refuses_other_content(self):
        self.dc.add_file("/09/OTHER.TXT", b"x")
        with self.assertRaises(cl.Exists):
            ops.send_image(self.c, self.make_gdi(), slot=9)
        with self.assertRaises(cl.Exists):
            ops.send_image(self.c, self.make_gdi(), slot=9, mode="new")
        ops.send_image(self.c, self.make_gdi(), slot=9, mode="overwrite")
        self.assertFalse(self.dc.exists("/09/OTHER.TXT"))

    def test_bad_image(self):
        bad = self.write("x/bad.gdi", b"1\r\n1 0 4 2352 missing.bin 0\r\n")
        with self.assertRaises(ops.ImageError):
            ops.send_image(self.c, bad)

    def test_http_only_when_standalone(self):
        with self.assertRaises(cl.NoDcload):
            ops.send_image(self.c, self.make_gdi(), via="pc")


class PcOffTest(DcTest):
    """dcload, but the DC's KOS network owns the BBA: no /pc/ reads (pc_sources: false)"""
    dc_kwargs = {"mode": "dcload", "pc_sources": False}

    def test_auto_falls_back_to_http(self):
        r = ops.send_image(self.c, self.make_gdi())
        self.assertEqual(r["via"], "http")
        self.assertFalse([p for m, p in self.dc.requests if m == "POST" and p.endswith("/pull")])
        self.assertTrue(self.c.verify(r["folder"])["ok"])

    def test_pc_refused(self):
        with self.assertRaises(cl.NoDcload):
            ops.send_image(self.c, self.make_gdi(), via="pc")


class PcSendTest(DcTest):
    dc_kwargs = {"mode": "dcload"}

    def test_pull_from_pc(self):
        img = self.make_gdi(names=("track01.bin", "track02.raw", "track03.bin"))   # /pc/ paths: no spaces
        drive = os.path.splitdrive(img)[0]
        r = ops.send_image(self.c, img, pc_drive=drive)
        self.assertEqual(r["via"], "pc")
        pulls = [p for m, p in self.dc.requests if m == "POST" and p.endswith("/pull")]
        self.assertEqual(len(pulls), 1)                    # the 3 tracks in one pull; disc.gdi and name.txt over HTTP
        puts = [p for m, p in self.dc.requests if m == "PUT"]
        self.assertEqual(len(puts), 2)
        self.assertTrue(self.c.verify("/02")["ok"])
        self.assertEqual(self.dc.read("/02/track02.raw"), pattern(20 * 2352, 2))

    def test_spaces_and_other_drive_falls_back_to_http(self):
        r = ops.send_image(self.c, self.make_gdi(), pc_drive="q:")
        self.assertFalse(any(p.endswith("/pull") for _m, p in self.dc.requests))
        self.assertEqual(r["folder"], "/02")


class FileOpsTest(DcTest):
    def test_put_get(self):
        src = self.write("up/hello.bin", pattern(7000, 4))
        self.c.mkdir("/DOCS")
        r = ops.put(self.c, src, "/DOCS")
        self.assertEqual(r["path"], "/DOCS/hello.bin")
        with self.assertRaises(cl.NotFound):               # no folder /NEW
            ops.put(self.c, src, "/NEW/")
        self.assertEqual(ops.put(self.c, src, "/DOCS/h2.bin")["path"], "/DOCS/h2.bin")
        out = ops.get(self.c, "/DOCS/hello.bin", self.tmp)
        with open(out, "rb") as f:
            self.assertEqual(f.read(), pattern(7000, 4))
        self.assertFalse(os.path.exists(out + ".part"))
        with self.assertRaises(cl.NotFound):
            ops.get(self.c, "/DOCS/none.bin", self.path("none.bin"))
        self.assertFalse(os.path.exists(self.path("none.bin")))


if __name__ == "__main__":
    unittest.main()
