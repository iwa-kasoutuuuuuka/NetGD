"""Transfer speed and remaining time from progress reports (no Qt): a moving average over the last seconds.

  m = RateMeter()                 # window 8 s
  m.update(done, total)           # every progress report (bytes); a smaller `done` starts over (a new pass)
  m.rate                          # bytes/s over the window, None until it has seen MIN_SPAN seconds of progress
  m.eta()                         # seconds left at that rate, None while unknown
  m.average                       # bytes/s since the first report (for the summary at the end)

A resumed send starts at a large `done`: only what moves while we watch counts.  A pause (the Dreamcast waits for A,
verifies, the link stalls) drags the moving average down, as it should for the time left: the window forgets it
after `window` seconds of steady progress again.
"""

import time
from collections import deque


class RateMeter(object):
    MIN_SPAN = 1.0          # seconds of samples before a rate is given

    def __init__(self, window=8.0, clock=time.monotonic):
        self.window, self.clock = float(window), clock
        self.reset()

    def reset(self):
        self.samples = deque()      # (t, done)
        self.first = None           # (t, done) of the first report of this pass
        self.done = self.total = 0

    def update(self, done, total=None, now=None):
        now = self.clock() if now is None else now
        done = max(0, int(done or 0))
        if self.samples and done < self.samples[-1][1]:
            keep = self.total
            self.reset()                    # the operation started a new pass (verify after write, a new file)
            self.total = keep
        if total is not None:
            self.total = max(0, int(total or 0))
        self.done = done
        if self.first is None:
            self.first = (now, done)
        if self.samples and now <= self.samples[-1][0]:
            self.samples[-1] = (self.samples[-1][0], done)  # same instant: keep the newest count
        else:
            self.samples.append((now, done))
        while len(self.samples) > 2 and now - self.samples[1][0] >= self.window:
            self.samples.popleft()

    @property
    def span(self):
        return self.samples[-1][0] - self.samples[0][0] if len(self.samples) > 1 else 0.0

    @property
    def rate(self):
        if self.span < self.MIN_SPAN:
            return None
        (t0, d0), (t1, d1) = self.samples[0], self.samples[-1]
        return max(0.0, (d1 - d0) / (t1 - t0))

    @property
    def average(self):
        if self.first is None or not self.samples:
            return None
        t0, d0 = self.first
        t1, d1 = self.samples[-1]
        if t1 - t0 < self.MIN_SPAN:
            return None
        return max(0.0, (d1 - d0) / (t1 - t0))

    @property
    def elapsed(self):
        return (self.samples[-1][0] - self.first[0]) if self.first is not None and self.samples else 0.0

    @property
    def percent(self):
        return min(100, int(100 * self.done / self.total)) if self.total else 0

    def eta(self):
        r = self.rate
        if not r or not self.total:
            return None
        return max(0, self.total - self.done) / r
