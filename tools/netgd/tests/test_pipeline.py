"""R238: pipelined PUT ranges (client.PutPipeline) against the fake DC in keep-alive mode: the depth from /api/info,
the data, and the faults in the middle of a pipeline (a bad range, a cut connection, a lost answer, the last answer
lost), resume, and image jobs."""

import os
import unittest

from support import DcTest, pattern

from netgd import client as cl
from netgd import ops


def spy(c):
    """the pipelines the client makes, kept for a look afterwards"""
    made = []
    orig = c.put_pipeline

    def pp(depth=None):
        p = orig(depth)
        made.append(p)
        return p
    c.put_pipeline = pp
    return made


def put_offsets(dc):
    return [p for m, p in dc.requests if m == "PUT"]


class DepthTest(DcTest):
    def test_depth_from_limits(self):
        self.assertEqual(self.client().put_depth(), 1)          # an older DC: no keep_alive in the limits
        self.dc.keep_alive = True
        self.assertEqual(self.client().put_depth(), 2)          # keep_alive, no put_inflight: 2
        self.dc.put_inflight = 3
        self.assertEqual(self.client().put_depth(), 3)
        self.dc.put_inflight = 1
        self.assertEqual(self.client().put_depth(), 1)
        self.dc.put_inflight = 99
        self.assertEqual(self.client().put_depth(), cl.PUT_INFLIGHT_MAX)
        self.assertEqual(self.client(put_inflight=1).put_depth(), 1)
        self.assertEqual(self.client(keep_alive=False).put_depth(), 1)
        old = os.environ.get("NETGD_PUT_INFLIGHT")
        os.environ["NETGD_PUT_INFLIGHT"] = "1"
        try:
            self.assertEqual(self.client().put_depth(), 1)
        finally:
            if old is None:
                del os.environ["NETGD_PUT_INFLIGHT"]
            else:
                os.environ["NETGD_PUT_INFLIGHT"] = old

    def test_depth_not_kept_when_info_fails(self):
        c = self.client(retries=0)
        self.dc.keep_alive = True
        self.dc.stop()
        self.assertEqual(c.put_depth(), 1)
        self.assertIsNone(c._depth)

    def test_old_dc_sends_one_at_a_time(self):
        made = spy(self.c)
        data = pattern(10 * 4096 + 7, 2)
        self.c.write_file("/OLD.BIN", data, len(data))
        self.assertEqual(self.dc.read("/OLD.BIN"), data)
        self.assertEqual(made, [None])


class PipelineTest(DcTest):
    def setUp(self):
        DcTest.setUp(self)
        self.dc.keep_alive = True
        self.dc.put_inflight = 2
        self.c = self.client()
        self.made = spy(self.c)

    def test_roundtrip(self):
        data = pattern(20 * 4096 + 123, 4)
        r = self.c.write_file("/P.BIN", data, len(data))
        self.assertTrue(r["complete"])
        self.assertEqual(self.dc.read("/P.BIN"), data)
        self.assertEqual(self.made[0].most, 2)
        self.assertEqual(len(put_offsets(self.dc)), 21)         # no range twice

    def test_small_file_is_not_pipelined(self):
        data = pattern(2 * 4096, 4)
        self.c.write_file("/S.BIN", data, len(data))
        self.assertEqual(self.dc.read("/S.BIN"), data)
        self.assertEqual(self.made, [])

    def _hook_at(self, at, fn):
        """progress callback that runs fn() once, when the upload has passed `at` bytes"""
        state = {"done": False}

        def cb(done, total):
            if not state["done"] and done >= at:
                state["done"] = True
                fn()
        return cb

    def test_bad_range_mid_pipeline(self):
        data = pattern(16 * 4096, 5)

        def bad():
            self.dc.corrupt_puts = 1        # the next range the DC reads (one already sent behind the answered one)
        self.c.write_file("/C.BIN", data, len(data), progress=self._hook_at(5 * 4096, bad))
        self.assertEqual(self.dc.read("/C.BIN"), data)
        self.assertGreater(len(put_offsets(self.dc)), 16)        # the bad range and the one behind it went again

    def test_cut_connection_mid_pipeline(self):
        data = pattern(16 * 4096 + 1, 6)

        def cut():
            self.dc.cut_puts_after = 1      # one more range is taken, then the connection is closed at the next
        self.c.write_file("/K.BIN", data, len(data), progress=self._hook_at(6 * 4096, cut))
        self.assertEqual(self.dc.read("/K.BIN"), data)

    def test_lost_answer_mid_pipeline(self):
        data = pattern(16 * 4096, 7)

        def drop():
            self.dc.drop_responses = 1      # a range is written but its answer lost; the one behind it is cut
        self.c.write_file("/L.BIN", data, len(data), progress=self._hook_at(4 * 4096, drop))
        self.assertEqual(self.dc.read("/L.BIN"), data)

    def test_last_answer_lost(self):
        data = pattern(8 * 4096 + 10, 8)

        def drop():
            self.dc.drop_responses = 1      # the last range: written, file renamed, the answer lost
        self.c.write_file("/Z.BIN", data, len(data), progress=self._hook_at(8 * 4096, drop))
        self.assertEqual(self.dc.read("/Z.BIN"), data)

    def test_answers_to_the_last_two_lost(self):
        # review of R238: the range before the last and the last both taken, both answers lost (the connection
        # dropped): the resend of the one before the last finds no upload (have 0) and must find the file complete,
        # not start again from 0 (Exists without overwrite)
        data = pattern(8 * 4096 + 10, 12)
        orig = self.dc.dispatch
        once = set()

        def dispatch(method, path, q, h, b):
            for o, what in ((7 * 4096, "swallow_answers"), (8 * 4096, "drop_responses")):
                if method == "PUT" and q.get("offset") == str(o) and o not in once:
                    once.add(o)
                    setattr(self.dc, what, 1)
            return orig(method, path, q, h, b)
        self.dc.dispatch = dispatch
        r = self.c.write_file("/T.BIN", data, len(data), file_crc=cl.crc32(data))
        self.assertTrue(r["complete"])
        self.assertEqual(self.dc.read("/T.BIN"), data)

    def test_reused_idle_connection_closed_by_the_dc(self):
        img_like = pattern(12 * 4096, 13)
        self.c.write_file("/I1.BIN", img_like, len(img_like))
        pipe = self.c.put_pipeline()
        self.addCleanup(pipe.close)
        key = ("/I2.BIN", len(img_like))

        def make(o):
            d = img_like[o:o + 4096]
            q, h, _ = self.c._put_query("/I2.BIN", o, len(img_like), d, False, False, None)
            return "/api/sd/file", q, h, d
        self.c._put_range("/I2.BIN", 0, len(img_like), img_like[:4096], False, False, None, None)
        pipe.result(key, 4096, 3 * 4096, make)          # the window [4096, 12288): two ranges, then nothing in flight
        pipe.result(key, 8192, 3 * 4096, make)
        self.assertEqual(pipe.inflight, [])
        pipe.conn.sock.shutdown(2)                      # as if the DC had closed it
        r = pipe.result(key, 12288, len(img_like), make)    # no ConnectError: opened again once
        self.assertEqual(r["have"], 16384)

    def test_whole_file_crc_mismatch_restarts_a_resume(self):
        good = pattern(12 * 4096, 9)
        bad = bytearray(good)
        bad[100] ^= 1                       # the DC holds a start that is not this file's

        class Stop(Exception):
            pass

        def stop():
            raise Stop()
        with self.assertRaises(Stop):
            self.c.write_file("/W.BIN", bytes(bad), len(bad), progress=self._hook_at(5 * 4096, stop))
        held = self.dc.upload["have"]
        self.assertGreater(held, 0)
        r = self.c.write_file("/W.BIN", good, len(good), resume=True, file_crc=cl.crc32(good))
        self.assertTrue(r["complete"])
        self.assertEqual(self.dc.read("/W.BIN"), good)

    def test_resume_after_a_stop(self):
        data = pattern(30 * 4096, 10)

        class Stop(Exception):
            pass

        def stop():
            raise Stop()
        with self.assertRaises(Stop):
            self.c.write_file("/R.BIN", data, len(data), progress=self._hook_at(10 * 4096, stop))
        held = self.dc.upload["have"]
        self.assertGreaterEqual(held, 10 * 4096)
        self.dc.requests.clear()
        r = self.c.write_file("/R.BIN", data, len(data), resume=True)
        self.assertTrue(r["complete"])
        self.assertEqual(self.dc.read("/R.BIN"), data)
        # the resume question + what was missing (+ at most the range that was in flight behind the stop)
        self.assertLessEqual(len(put_offsets(self.dc)), 1 + (len(data) - held) // 4096 + 1)

    def test_gives_up_after_the_retries(self):
        c = self.client(retries=1)
        made = spy(c)
        data = pattern(10 * 4096, 11)

        def cut_all():
            self.dc.cut_every_put = True    # every PUT from here on is cut: the upload must give up, not spin
        with self.assertRaises(cl.ConnectError):
            c.write_file("/G.BIN", data, len(data), progress=self._hook_at(3 * 4096, cut_all))
        self.assertEqual(made[0].inflight, [])


class PipelineImageTest(DcTest):
    def setUp(self):
        DcTest.setUp(self)
        self.dc.keep_alive = True
        self.c = self.client()
        self.made = spy(self.c)

    def test_gdi_over_http_pipelined(self):
        img = self.make_gdi(sizes=(60, 20, 45))
        r = ops.send_image(self.c, img)
        self.assertEqual(r["via"], "http")
        self.assertEqual(self.dc.read("/02/track01.bin"), pattern(60 * 2352, 1))
        self.assertEqual(self.made[0].most, 2)
        self.assertTrue(self.c.verify("/02")["ok"])

    def test_cut_mid_image_resumes(self):
        img = self.make_gdi(sizes=(60, 20, 45))
        self.dc.cut_puts_after = 9
        r = ops.send_image(self.c, img)
        self.assertEqual(r["via"], "http")
        self.assertEqual(self.dc.read("/02/track01.bin"), pattern(60 * 2352, 1))
        self.assertTrue(self.c.verify("/02")["ok"])

    def test_bad_range_mid_image(self):
        img = self.make_gdi(sizes=(60, 20, 45))
        orig = self.dc.dispatch
        n = {"puts": 0}

        def dispatch(method, path, q, h, b):
            if method == "PUT" and "/data" in path:
                n["puts"] += 1
                if n["puts"] == 7:
                    self.dc.corrupt_puts = 1
            return orig(method, path, q, h, b)
        self.dc.dispatch = dispatch
        ops.send_image(self.c, img)
        self.assertTrue(self.c.verify("/02")["ok"])


if __name__ == "__main__":
    unittest.main()
