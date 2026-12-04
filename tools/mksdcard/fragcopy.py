#!/usr/bin/env python3
"""Copy a game folder onto a FAT32 card deliberately fragmented (NetGD B7 2.5 HW test).

Every file of SRC is written to DST in CHUNK-byte pieces, and after each
piece a small filler file is written under the card's FILL folder and
flushed. A FAT32 driver hands out free clusters in order, so the pieces of a
track file and the fillers interleave: a file of N pieces ends up in about N
runs (the firmware logs `PF b4 map cl=.. runs=..`). The fillers are deleted
at the end (the gaps they leave do not change the track's cluster chain)
unless --keep-fill.

--long-names: the track files are renamed to long names (over 32 bytes, VFAT
long names) and the .gdi is rewritten to match (quoted names).

Standard library only. Writes only under DST and FILL (both must not exist
yet, or be empty), never anything else on the card. Nothing about the source
data is assumed: SRC may be a commercial game folder the user owns (it is
never copied anywhere but DST).

usage: fragcopy.py SRC DST [--chunk BYTES] [--fill BYTES] [--fill-dir DIR]
                         [--long-names] [--keep-fill]
example (card E:, 3-digit folder):
  python fragcopy.py D:\\games\\gd_b0hello E:\\150 --chunk 65536
"""
import argparse
import hashlib
import os
import re
import sys

LONG_FMT = 'NetGD fragmented long track name test (Track {:02d}){}'


def long_name(no, ext):
    """A long (VFAT) name for track `no`, over 32 bytes."""
    n = LONG_FMT.format(no, ext)
    assert len(n) > 32
    return n


def rewrite_gdi(text, renames):
    """The .gdi `text` with every track file name replaced by `renames[name]`
    (quoted). Lines: `no lba ctrl ss name offset`, the name quoted or not."""
    out = []
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if i == 0 or not line.strip():
            out.append(line)
            continue
        m = re.match(r'^(\s*\d+\s+\d+\s+\d+\s+\d+\s+)("[^"]*"|\S+)(\s+.*)?$', line)
        if not m:
            out.append(line)
            continue
        name = m.group(2).strip('"')
        new = renames.get(name, name)
        out.append(m.group(1) + '"' + new + '"' + (m.group(3) or ''))
    return '\r\n'.join(out) + '\r\n'


def gdi_tracks(text):
    """{file name: track number} from a .gdi's text."""
    tr = {}
    for line in text.splitlines()[1:]:
        m = re.match(r'^\s*(\d+)\s+\d+\s+\d+\s+\d+\s+("[^"]*"|\S+)', line)
        if m:
            tr[m.group(2).strip('"')] = int(m.group(1))
    return tr


def must_be_empty(path):
    if os.path.exists(path) and os.listdir(path):
        sys.exit('fragcopy: %s exists and is not empty' % path)
    os.makedirs(path, exist_ok=True)


def copy_fragmented(src_path, dst_path, chunk, fill, fill_dir, counter):
    """Copy one file in `chunk` pieces, a flushed filler file after each.
    Returns (pieces, sha256 of the data)."""
    h = hashlib.sha256()
    pieces = 0
    filler = b'\xA5' * fill
    with open(src_path, 'rb') as fi, open(dst_path, 'wb') as fo:
        while True:
            b = fi.read(chunk)
            if not b:
                break
            fo.write(b)
            fo.flush()
            os.fsync(fo.fileno())
            h.update(b)
            pieces += 1
            counter[0] += 1
            fp = os.path.join(fill_dir, 'F%07d.BIN' % counter[0])
            with open(fp, 'wb') as ff:
                ff.write(filler)
                ff.flush()
                os.fsync(ff.fileno())
    return pieces, h.hexdigest()


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for b in iter(lambda: f.read(1 << 20), b''):
            h.update(b)
    return h.hexdigest()


def main(argv=None):
    ap = argparse.ArgumentParser(description='Copy a game folder onto a FAT32 card, deliberately fragmented')
    ap.add_argument('src')
    ap.add_argument('dst', help='the numbered folder on the card, e.g. E:\\150 (must not exist or be empty)')
    ap.add_argument('--chunk', type=int, default=65536, help='bytes a piece (default 65536; at least the cluster size)')
    ap.add_argument('--fill', type=int, default=4096, help='bytes a filler file (default 4096: one cluster or more)')
    ap.add_argument('--fill-dir', help='filler folder (default: NETGD-FRAG-FILL next to DST)')
    ap.add_argument('--long-names', action='store_true', help='rename the tracks to long names and rewrite the .gdi')
    ap.add_argument('--keep-fill', action='store_true', help='leave the filler files on the card')
    a = ap.parse_args(argv)
    if a.chunk < 512 or a.fill < 1:
        sys.exit('fragcopy: --chunk >= 512, --fill >= 1')
    fill_dir = a.fill_dir or os.path.join(os.path.dirname(os.path.abspath(a.dst)), 'NETGD-FRAG-FILL')
    must_be_empty(a.dst)
    must_be_empty(fill_dir)
    names = sorted(os.listdir(a.src))
    gdis = [n for n in names if n.lower().endswith('.gdi')]
    renames = {}
    if a.long_names:
        if len(gdis) != 1:
            sys.exit('fragcopy: --long-names needs exactly one .gdi in SRC')
        with open(os.path.join(a.src, gdis[0]), 'r', encoding='latin-1') as f:
            text = f.read()
        for name, no in gdi_tracks(text).items():
            renames[name] = long_name(no, os.path.splitext(name)[1])
    counter = [0]
    total = 0
    for n in names:
        sp = os.path.join(a.src, n)
        if not os.path.isfile(sp):
            continue
        if a.long_names and n in gdis:
            with open(sp, 'r', encoding='latin-1') as f:
                new = rewrite_gdi(f.read(), renames)
            with open(os.path.join(a.dst, n), 'w', encoding='latin-1', newline='') as f:
                f.write(new)
            print('%-60s rewritten (%d track names)' % (n, len(renames)))
            continue
        dn = renames.get(n, n)
        dp = os.path.join(a.dst, dn)
        pieces, digest = copy_fragmented(sp, dp, a.chunk, a.fill, fill_dir, counter)
        ok = sha256_file(dp) == digest == sha256_file(sp)
        total += pieces
        print('%-60s %10d B %6d pieces sha256 %s %s' % (dn, os.path.getsize(dp), pieces, digest[:16], 'OK' if ok else 'MISMATCH'))
        if not ok:
            sys.exit('fragcopy: %s differs after the copy' % dp)
    if not a.keep_fill:
        for f in os.listdir(fill_dir):
            os.remove(os.path.join(fill_dir, f))
        os.rmdir(fill_dir)
    print('done: %d pieces, %d filler files %s' % (total, counter[0], 'kept in ' + fill_dir if a.keep_fill else 'deleted'))
    return 0


if __name__ == '__main__':
    sys.exit(main())
