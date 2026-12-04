#!/usr/bin/env python3
"""Tests for fragcopy (python tests/test_fragcopy.py). On the host's file
system the copy is not fragmented; these check the data, the names, the .gdi
rewrite and the fillers."""
import contextlib
import io
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..'))
import fragcopy as f  # noqa: E402

GDI = '3\r\n1 0 4 2352 track01.bin 0\r\n2 756 0 2352 "track02.raw" 0\r\n3 45000 4 2352 track03.bin 0\r\n'


class FragCopy(unittest.TestCase):
    def make_src(self, root):
        src = os.path.join(root, 'src')
        os.makedirs(src)
        with open(os.path.join(src, 'disc.gdi'), 'w', newline='') as fh:
            fh.write(GDI)
        data = {}
        for i, n in enumerate(['track01.bin', 'track02.raw', 'track03.bin']):
            d = bytes((k * 7 + i) & 0xFF for k in range(5000 + i * 3001))
            data[n] = d
            with open(os.path.join(src, n), 'wb') as fh:
                fh.write(d)
        return src, data

    def run_main(self, argv):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = f.main(argv)
        return rc, out.getvalue()

    def test_plain_copy_is_exact_and_fillers_go(self):
        with tempfile.TemporaryDirectory() as t:
            src, data = self.make_src(t)
            dst = os.path.join(t, 'card', '150')
            rc, out = self.run_main([src, dst, '--chunk', '1024', '--fill', '10'])
            self.assertEqual(rc, 0)
            for n, d in data.items():
                with open(os.path.join(dst, n), 'rb') as fh:
                    self.assertEqual(fh.read(), d)
            self.assertFalse(os.path.exists(os.path.join(t, 'card', 'NETGD-FRAG-FILL')))
            # the .gdi, then 5000 / 8001 / 11002 bytes in 1024-byte pieces
            self.assertIn('done: %d pieces' % (1 + 5 + 8 + 11), out)

    def test_long_names_and_gdi(self):
        with tempfile.TemporaryDirectory() as t:
            src, data = self.make_src(t)
            dst = os.path.join(t, 'card', '0150')
            rc, _ = self.run_main([src, dst, '--chunk', '4096', '--long-names', '--keep-fill'])
            self.assertEqual(rc, 0)
            with open(os.path.join(dst, 'disc.gdi'), newline='') as fh:
                g = fh.read()
            tracks = f.gdi_tracks(g)
            self.assertEqual(sorted(tracks.values()), [1, 2, 3])
            for name, no in tracks.items():
                self.assertGreater(len(name), 32)
                self.assertIn('(Track %02d)' % no, name)
            self.assertIn('"' + f.long_name(2, '.raw') + '"', g)
            with open(os.path.join(dst, f.long_name(3, '.bin')), 'rb') as fh:
                self.assertEqual(fh.read(), data['track03.bin'])
            self.assertTrue(os.listdir(os.path.join(t, 'card', 'NETGD-FRAG-FILL')))

    def test_refuses_a_non_empty_destination(self):
        with tempfile.TemporaryDirectory() as t:
            src, _ = self.make_src(t)
            dst = os.path.join(t, 'card', '150')
            os.makedirs(dst)
            open(os.path.join(dst, 'x'), 'w').close()
            with self.assertRaises(SystemExit):
                self.run_main([src, dst])

    def test_rewrite_keeps_other_fields(self):
        g = f.rewrite_gdi(GDI, {'track03.bin': 'A long name (Track 03).bin'})
        self.assertIn('3 45000 4 2352 "A long name (Track 03).bin" 0', g)
        self.assertIn('1 0 4 2352 "track01.bin" 0', g)


if __name__ == '__main__':
    unittest.main()
