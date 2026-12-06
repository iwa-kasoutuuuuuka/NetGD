"""netgd.gdpos: the b4 firmware's `52 82 n` positions from an SD listing (cases after tools/netgd-menu nm_fwpos.c,
mcu/netgd/src/b4_card.rs and common/discimg/tests/slot.rs).  Folder and file names are synthetic."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd import gdpos as g     # noqa: E402

GDI = [("disc.gdi", False), ("track01.bin", False)]
CDI = [("disc.cdi", False)]
CUE = [("game.cue", False), ("game (track 1).bin", False)]
EMPTY = []


def d(name, children=GDI):
    return (name, True, children)


class NumberTest(unittest.TestCase):
    def test_two_to_four_digits(self):           # slot.rs number_of_accepts_two_to_four_digits
        for name, v in (("01", 1), ("99", 99), ("100", 100), ("999", 999), ("1000", 1000), ("9999", 9999)):
            self.assertEqual(g.folder_number(name), v)

    def test_leading_zeros(self):
        self.assertEqual(g.folder_number("001"), 1)
        self.assertEqual(g.folder_number("0012"), 12)
        self.assertEqual(g.folder_number("0151"), 151)

    def test_everything_else(self):              # slot.rs number_of_rejects_everything_else
        for name in ("", "1", "00", "000", "0000", "12345", "0A", "A1", "1 ", "-1", "1.5", "01 5", "０１", None):
            self.assertIsNone(g.folder_number(name), name)

    def test_sfn_extension(self):
        self.assertEqual(g.sfn_ext("disc.gdi"), "GDI")
        self.assertEqual(g.sfn_ext("DISC.Cdi"), "CDI")
        self.assertEqual(g.sfn_ext("a.b.cue"), "CUE")
        self.assertEqual(g.sfn_ext("disc.gdix"), "GDI")        # the short name keeps 3 characters
        self.assertEqual(g.sfn_ext("disc.gdi.bak"), "BAK")
        self.assertEqual(g.sfn_ext(".gdi"), "")                # a leading dot is not an extension
        self.assertEqual(g.sfn_ext("gdi"), "")
        self.assertEqual(g.sfn_ext("disc.iso"), "ISO")
        self.assertFalse(g.is_image_name("disc.iso"))          # b4 mounts GDI / CDI / CUE only


class PositionTest(unittest.TestCase):
    def test_plain_card(self):
        p = g.positions([d("01"), d("02"), d("03", CDI), d("04", CUE)])
        self.assertEqual([p[n].position for n in ("01", "02", "03", "04")], [1, 2, 3, 4])
        self.assertFalse(any(f.shifted for f in p.values()))

    def test_folder_without_image_is_skipped(self):
        p = g.positions([d("01"), d("02"), d("03", EMPTY), d("04"), d("05", [("name.txt", False)])])
        self.assertEqual(p["03"].status, g.NOIMAGE)
        self.assertIsNone(p["03"].position)
        self.assertEqual(p["04"].position, 3)
        self.assertTrue(p["04"].shifted)
        self.assertEqual(p["05"].status, g.NOIMAGE)
        self.assertEqual(g.position_list([d("01"), d("02"), d("03", EMPTY), d("04")]), [1, 2, 4])

    def test_ascending_number_not_directory_order(self):
        p = g.positions([d("10"), d("01"), d("0151"), d("02"), d("100")])
        self.assertEqual([p[n].position for n in ("01", "02", "10", "100", "0151")], [1, 2, 3, 4, 5])

    def test_gaps_shift_nothing_but_the_count(self):
        p = g.positions([d("01"), d("02"), d("05"), d("09")])
        self.assertEqual([p[n].position for n in ("01", "02", "05", "09")], [1, 2, 3, 4])
        self.assertTrue(p["05"].shifted and p["09"].shifted)

    def test_duplicate_number_first_in_directory_order(self):
        """b4_card.rs find_folder: "08" and "008" both stand for 8; the first in directory order is booted"""
        p = g.positions([d("01"), d("008"), d("08"), d("09")])
        self.assertEqual(p["008"].position, 2)
        self.assertEqual(p["08"].status, g.DUP)
        self.assertIsNone(p["08"].position)
        self.assertEqual(p["09"].position, 3)
        # the first one has no image: the number is still taken by it (the firmware does not look further)
        p = g.positions([d("01"), d("008", EMPTY), d("08"), d("09")])
        self.assertEqual(p["008"].status, g.NOIMAGE)
        self.assertEqual(p["08"].status, g.DUP)
        self.assertEqual(p["09"].position, 2)

    def test_image_rules(self):
        p = g.positions([
            d("01"),
            d("02", [("disc.gdi", True)]),                     # a FOLDER called disc.gdi is not an image
            d("03", [("sub", True)]),                          # images in a subfolder do not count
            d("04", [("DISC.GDI", False)]),                    # case-insensitive
            d("05", [("readme.txt", False), ("x.CUE", False)]),
            d("06", [("disc.iso", False)]),                    # not mounted by b4
        ])
        self.assertEqual([p[n].status for n in ("02", "03", "04", "05", "06")],
                         [g.NOIMAGE, g.NOIMAGE, g.OK, g.OK, g.NOIMAGE])
        self.assertEqual((p["04"].position, p["05"].position), (2, 3))

    def test_files_and_other_folders_ignored(self):
        p = g.positions([("GDEMU.ini", False, None), ("07", False, None), d("01"), d("menu_data"), d("1"),
                         d("12345"), d("02.x"), d("02")])
        self.assertEqual(sorted(p), ["01", "02"])
        self.assertEqual(p["02"].position, 2)

    def test_no_folder_01(self):
        """01 (the menu) is position 1 only because it has an image; without it everything moves down by one"""
        p = g.positions([d("02"), d("03")])
        self.assertEqual((p["02"].position, p["03"].position), (1, 2))
        p = g.positions([d("01", EMPTY), d("02")])
        self.assertEqual(p["02"].position, 1)

    def test_r240_case_as_the_pc_sees_it(self):
        """nm_fwpos test_entries_fatfs_reads_otherwise, minus what a listing cannot show (raw "01 5", attribute
        0x18, cluster 0): 01 02 03 04 05 with images, 06 empty, a root file X.GDI, 07 -> 07 is the 6th"""
        root = [d("01"), d("02"), d("03"), d("04"), d("05"), d("06", EMPTY), ("X.GDI", False, None), d("07")]
        p = g.positions(root)
        self.assertEqual(p["07"].position, 6)
        self.assertEqual(p["06"].status, g.NOIMAGE)

    def test_from_entries(self):
        class E(object):
            def __init__(self, name, is_dir, children=()):
                self.name, self.is_dir, self.children = name, is_dir, list(children)
        ents = [E("01", True, [E("disc.gdi", False)]), E("03", True, [E("a.cdi", False)]), E("02", True, [])]
        p = g.from_entries(ents)
        self.assertEqual((p["01"].position, p["02"].position, p["03"].position), (1, None, 2))


if __name__ == "__main__":
    unittest.main()
