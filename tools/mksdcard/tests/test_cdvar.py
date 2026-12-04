#!/usr/bin/env python3
"""Tests for the CD_READ variant set (LOG R224): mksdcard --set cdvar, cdvar_cases.py, the committed
tools/cdvar/cases.h, and (when cargo is there) the firmware's own planning and sector building
(common/psload examples/cdvar_sim) against the expectations, byte for byte through the CRC.

    python tests/test_cdvar.py
"""
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..'))
import mksdcard as m  # noqa: E402
import cdvar_cases as cc  # noqa: E402

REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..'))
CASES_H = os.path.join(REPO, 'tools', 'cdvar', 'cases.h')
PSLOAD = os.path.join(REPO, 'common', 'psload')


class CdVar(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix='cdvar')
        cls.man = m.make_cdvar(cls.tmp)
        cls.images = cc.load(os.path.join(cls.tmp, m.MANIFEST_NAME))
        cls.rows = cc.table(cls.images)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_images(self):
        g, c = self.images[20], self.images[21]
        self.assertEqual([(t['form'], t['start_lba'], t['sector_count'], t['sector_size']) for t in g],
                         [('gd_mode1_2352', 0, 300, 2352), ('audio_2352', 756, 302, 2352),
                          ('gd_mode1_2352', 45000, 200, 2352), ('gd_mode1_2048', 45350, 100, 2048)])
        self.assertEqual([(t['form'], t['start_lba'], t['sector_count'], t['sector_size']) for t in c],
                         [('audio_2352', 0, 302, 2352), ('cdi_xa_mixed_2336', 11702, 400, 2336)])
        self.assertEqual(c[1]['form2'], [64, 32])
        # the 2048-byte track file holds the user data only; the GDI names its size
        with open(os.path.join(self.tmp, '20', 'track04.iso'), 'rb') as f:
            self.assertEqual(f.read(2048), m.user_data(20, 4, 45350))
        with open(os.path.join(self.tmp, '20', 'disc.gdi')) as f:
            self.assertIn('4 45350 4 2048 track04.iso 0', f.read())
        # the CDI stores Form 1 and Form 2 sectors where the manifest says
        t = c[1]
        with open(os.path.join(self.tmp, '21', 'disc.cdi'), 'rb') as f:
            for n, f2 in ((0, False), (63, False), (64, True), (95, True), (96, False), (399, False)):
                f.seek(t['file_offset'] + n * 2336)
                s = f.read(2336)
                self.assertEqual(bool(s[2] & 0x20), f2, n)
                self.assertEqual(s, m.stored_sector(t, t['start_lba'] + n), n)
                if f2:
                    self.assertEqual(s[8:2332], m.form2_payload(21, 2, t['start_lba'] + n))
                    self.assertEqual(s[2332:], m.edc(s[:2332]).to_bytes(4, 'little'))
                    self.assertEqual(m.sector_for(t, t['start_lba'] + n, 2324)[0], s[8:2332])
            f.seek(t['file_offset'] + 400 * 2336)
            self.assertEqual(f.read(2 * 2336), m.FORM2_GAP * 2)      # the postgap

    def test_folders(self):
        d = tempfile.mkdtemp(prefix='cdvar')
        try:
            man = m.make_cdvar(d, [170, 171])
            self.assertEqual(sorted(man['images']), ['170', '171'])
            for a, b in (('170', '20'), ('171', '21')):
                self.assertEqual(man['images'][a]['file_crc32'], self.man['images'][b]['file_crc32'])
            with self.assertRaises(SystemExit):
                m.make_cdvar(d, [170, 170], force=True)
            with self.assertRaises(SystemExit):
                m.make_cdvar(d, [170, 171])                          # not empty
        finally:
            shutil.rmtree(d, ignore_errors=True)

    def test_expectations(self):
        by = {r[0]: r for r in self.rows}
        self.assertEqual(len(by), len(self.rows))
        g3 = self.images[20][2]
        # the reference reads are the generator's user data
        want = b''.join(m.user_data(20, 3, 45000 + n, 'NETGD CDVAR 20' if n == 0 else None) for n in range(16))
        self.assertEqual(by['G_PLAIN_16'][5:7], (32768, zlib.crc32(want)))
        # a whole sector of the GDI is the stored one
        self.assertEqual(by['G_RAW_PIO_1'][6], zlib.crc32(m.stored_sector(g3, 45000)))
        # PIO and DMA of one read agree
        for a, b in (('G_PIO_64', 'G_DMA_64'), ('G_MSF_PIO', 'G_MSF_DMA'), ('C_PIO_32', 'C_DMA_32'),
                     ('G_AUD_PIO', 'G_AUD_RAW_DMA'), ('C_HEAD_SUBH', 'C_HEAD_SUBH_DMA')):
            self.assertEqual(by[a][5:7], by[b][5:7])
        # stock's records: 2324 zero bytes on the postgap (R176 d0912a98), XPRE2 = 10 x 2324 + 6 x 2048 (R181)
        self.assertEqual(by['C_POSTGAP'][5:7], (2324, 0xd0912a98))
        self.assertEqual(by['C_PRE_ANY'][5], 35528)
        self.assertEqual(by['G_PRE_AUD'][5], 8 * 2352)
        self.assertEqual({n: '%06x' % by[n][7] for n in by if not by[n][4]},
                         {'G_SUBH_M1': '052400', 'G_FORM1_M1': '056400', 'G_AUD_M1': '056400', 'G_2048_RAW': '052400',
                          'G_GAP': '052100', 'C_MODE1': '056400', 'C_HEAD_DATA': '052400'})
        # lengths by select
        self.assertEqual([by[n][5] for n in ('G_HEAD_8', 'G_HEAD_DATA', 'C_SUBH_8', 'C_SUBH_DATA_F1', 'C_SUBH_DATA_F2',
                                             'C_ALL_F1', 'C_HEAD_SUBH', 'C_M2_2340', 'C_M2_2336_DMA', 'C_F2_PIO')],
                         [32, 3 * 2052, 64, 2 * 2056, 2 * 2332, 2060, 48, 2 * 2340, 2 * 2336, 2 * 2324])
        # MSF: the packet carries minute / second / frame of the same FAD
        self.assertEqual(by['G_MSF_PIO'][3][1:5], bytes((0x25, 10, 2, 7)))

    def test_late_cases(self):
        names = [r[0] for r in self.rows]
        self.assertEqual(tuple(names[-len(cc.LATE):]), cc.LATE)
        by = {r[0]: r for r in self.rows}
        # every DMA read whose length is not a multiple of 32 bytes is among the last four
        odd = [n for n in names if by[n][2] and by[n][5] % 32]
        self.assertEqual(odd, list(cc.LATE[-4:]))
        self.assertTrue(all(by[n][2] for n in cc.LATE))

    def test_committed_header(self):
        with open(CASES_H, newline='') as f:
            self.assertEqual(f.read().replace('\r\n', '\n'), cc.header(self.rows),
                             'tools/cdvar/cases.h is stale: python tools/mksdcard/cdvar_cases.py MANIFEST -o tools/cdvar/cases.h')

    def test_firmware_logic(self):
        """The plan and the sector building the firmware runs (psload::cdrd) give the expected bytes, with no
        byte count limit, gdprobe's 0x800 and an odd small one."""
        if not shutil.which('cargo'):
            self.skipTest('cargo not found')
        r = subprocess.run(['cargo', 'build', '-q', '--example', 'cdvar_sim'], cwd=PSLOAD, capture_output=True, text=True)
        if r.returncode != 0:
            self.skipTest('cargo build failed here: ' + r.stderr.strip()[-300:])
        exe = os.path.join(PSLOAD, 'target', 'debug', 'examples', 'cdvar_sim' + ('.exe' if os.name == 'nt' else ''))
        for bc in (0, 0x800, 0xFFFF, 302):
            for img, path in ((20, os.path.join('20', 'disc.gdi')), (21, os.path.join('21', 'disc.cdi'))):
                rows = [r for r in self.rows if r[1] == img]
                cases = os.path.join(self.tmp, 'cases_%d_%d.txt' % (img, bc))
                with open(cases, 'w') as f:
                    for r in rows:
                        f.write('%s %d %d %s\n' % (r[0], r[2], 0 if r[2] else bc, r[3].hex()))
                out = subprocess.run([exe, os.path.join(self.tmp, path), cases], capture_output=True, text=True)
                self.assertEqual(out.returncode, 0, out.stderr)
                got = dict(l.split(' ', 1) for l in out.stdout.splitlines())
                for r in rows:
                    want = 'ok len=%d crc=%08x' % (r[5], r[6]) if r[4] else 'check sense=%06x' % r[7]
                    self.assertEqual(got.get(r[0]), want, '%s bc=%d' % (r[0], bc))


if __name__ == '__main__':
    unittest.main()
