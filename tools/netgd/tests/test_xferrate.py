"""netgd.xferrate: moving-average speed and remaining time."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd.xferrate import RateMeter     # noqa: E402


class Clock(object):
    def __init__(self):
        self.t = 100.0

    def __call__(self):
        return self.t


class RateMeterTest(unittest.TestCase):
    def setUp(self):
        self.c = Clock()
        self.m = RateMeter(window=8.0, clock=self.c)

    def feed(self, *points):
        for dt, done in points:
            self.c.t += dt
            self.m.update(done, 1000)

    def test_no_rate_before_min_span(self):
        self.m.update(0, 1000)
        self.assertIsNone(self.m.rate)
        self.assertIsNone(self.m.eta())
        self.feed((0.5, 50))
        self.assertIsNone(self.m.rate)
        self.feed((0.5, 100))
        self.assertAlmostEqual(self.m.rate, 100.0)
        self.assertAlmostEqual(self.m.eta(), 9.0)
        self.assertEqual(self.m.percent, 10)

    def test_moving_window_forgets_a_stall(self):
        self.m.update(0, 10 ** 6)
        for _ in range(4):                       # 4 s stalled (the DC waits for A)
            self.c.t += 1
            self.m.update(0, 10 ** 6)
        self.assertEqual(self.m.rate, 0.0)
        self.assertIsNone(self.m.eta())          # no estimate at 0 B/s
        for i in range(1, 21):                   # then 1000 B/s for 20 s
            self.c.t += 1
            self.m.update(i * 1000, 10 ** 6)
        self.assertAlmostEqual(self.m.rate, 1000.0)
        self.assertAlmostEqual(self.m.eta(), (10 ** 6 - 20000) / 1000.0)
        self.assertLess(self.m.average, 1000.0)  # the overall average still has the stall
        self.assertAlmostEqual(self.m.elapsed, 24.0)

    def test_resume_counts_only_what_moves(self):
        self.m.update(900, 1000)                 # a resumed send starts at 90 %
        self.feed((1, 910), (1, 920))
        self.assertAlmostEqual(self.m.rate, 10.0)
        self.assertAlmostEqual(self.m.eta(), 8.0)
        self.assertAlmostEqual(self.m.average, 10.0)

    def test_new_pass_starts_over(self):
        self.feed((0, 0), (1, 500), (1, 1000))
        self.assertAlmostEqual(self.m.rate, 500.0)
        self.feed((1, 0))                        # verify after write: progress starts again at 0
        self.assertIsNone(self.m.rate)
        self.feed((1, 200), (1, 400))
        self.assertAlmostEqual(self.m.rate, 200.0)

    def test_same_instant_and_bad_values(self):
        self.m.update(0, 1000)
        self.m.update(10, 1000)                  # same clock reading: replaces
        self.assertEqual(len(self.m.samples), 1)
        self.m.update(None, None)                # treated as 0 (a new pass), total kept
        self.assertEqual(self.m.total, 1000)
        m = RateMeter(clock=self.c)
        self.assertEqual(m.percent, 0)
        self.assertIsNone(m.average)
        m.update(5, 0)
        self.assertEqual(m.percent, 0)           # unknown total
        self.c.t += 2
        m.update(10, 0)
        self.assertIsNone(m.eta())

    def test_done_past_total(self):
        self.feed((0, 0), (1, 1200))
        self.assertEqual(self.m.percent, 100)
        self.assertEqual(self.m.eta(), 0)


if __name__ == "__main__":
    unittest.main()
