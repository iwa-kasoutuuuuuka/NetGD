"""Make a synthetic large GDI for speed tests of netgd-recv on hardware (R217).

Copies a small GDI folder (e.g. H:\\DC\\netgd-images\\gd_b0hello) to OUT and pads its LAST data track (.iso/.bin with
2048- or 2352-byte sectors) with pseudo-random sectors up to about SIZE MiB in total.  The padding lies beyond the
track's file system, so the disc still boots; the files only exist to be written.  Never commit the output.

    python make_big_gdi.py H:\\DC\\netgd-images\\gd_b0hello H:\\netgd-test\\big96 --mib 96
"""
import argparse
import os
import random
import shutil
import sys


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("src", help="folder with disc.gdi")
    ap.add_argument("out", help="new folder (must not exist)")
    ap.add_argument("--mib", type=int, default=96, help="total size in MiB (default 96)")
    ap.add_argument("--seed", type=int, default=217)
    a = ap.parse_args(argv)
    if os.path.exists(a.out):
        sys.exit("%s exists" % a.out)
    shutil.copytree(a.src, a.out)
    gdi = [ln.split() for ln in open(os.path.join(a.out, "disc.gdi")).read().splitlines()[1:] if ln.strip()]
    last = [t for t in gdi if t[2] == "4"][-1]            # the last data track (ctrl 4)
    path, sec = os.path.join(a.out, last[4]), int(last[3])
    total = sum(os.path.getsize(os.path.join(a.out, t[4])) for t in gdi)
    want = a.mib * 1024 * 1024 - total
    rnd = random.Random(a.seed)
    with open(path, "ab") as f:
        while want > 0:
            n = min(4096, max(1, want // sec)) * sec
            f.write(rnd.randbytes(n))
            want -= n
    print("%s: %s is now %d bytes (%d MiB in all)" % (a.out, last[4], os.path.getsize(path),
                                                      sum(os.path.getsize(os.path.join(a.out, t[4])) for t in gdi) >> 20))


if __name__ == "__main__":
    main()
