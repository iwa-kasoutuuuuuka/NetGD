"""hwtest/hwkit_util.py: the positions table and the snapshot diff used by hw-session-next.ps1 (GUI renumber guard)."""

import importlib.util
import io
import json
import os
import sys
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from support import DcTest, HERE  # noqa: E402

_spec = importlib.util.spec_from_file_location("hwkit_util", os.path.join(os.path.dirname(HERE), "hwtest", "hwkit_util.py"))
hw = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(hw)


def d(name, *children):
    return {"name": name, "type": "dir", "size": 0,
            "children": [{"name": c, "type": "file", "size": 10} for c in children]}


class TestPure(unittest.TestCase):
    def test_positions_skip_and_dup(self):
        snap = [d("01", "MENU.GDI"), d("02", "DISC.GDI"), d("03", "NAME.TXT"), d("05", "DISC.CUE"),
                d("08", "X.CDI"), d("008", "Y.GDI"), d("NGHWTEST", "A.BIN"),
                {"name": "GDEMU.ini", "type": "file", "size": 20, "children": None}]
        rows = {r[0]: r for r in hw.position_rows(snap)}
        self.assertEqual(rows["01"][2], "1")
        self.assertEqual(rows["02"][2], "2")
        self.assertEqual(rows["03"][2], "skip")
        self.assertEqual(rows["05"][2], "3")          # 03 has no image: 05 is the 3rd
        self.assertIn("shifted", rows["05"][3])
        self.assertEqual(rows["08"][2], "4")
        self.assertEqual(rows["008"][2], "dup")
        self.assertNotIn("NGHWTEST", rows)

    def test_diff_allows_only_named_folders(self):
        before = [d("01", "MENU.GDI"), d("16", "DISC.GDI"), d("900", "NAME.TXT"), d("905", "NAME.TXT")]
        after = [d("01", "MENU.GDI"), d("16", "DISC.GDI"), d("900", "NAME.TXT"), d("903", "NAME.TXT")]
        self.assertEqual(hw.diff_snap(before, after, ["900", "903", "905"]), [])
        self.assertEqual(hw.diff_snap(before, after, ["900"]), ["gone: /905", "new: /903"])

    def test_diff_sees_a_renamed_or_changed_game_folder(self):
        before = [d("16", "DISC.GDI"), d("17", "DISC.GDI")]
        renamed = [d("16", "DISC.GDI"), d("18", "DISC.GDI")]
        self.assertEqual(hw.diff_snap(before, renamed, ["900"]), ["gone: /17", "new: /18"])
        touched = [d("16", "DISC.GDI"), d("17", "DISC.GDI", "EXTRA.BIN")]
        self.assertEqual(hw.diff_snap(before, touched), ["content: /17 (1 -> 2 entries)"])
        case = [d("16", "DISC.GDI"), {"name": "17", "type": "file", "size": 1, "children": None}]
        self.assertEqual(len(hw.diff_snap(before, case)), 1)


class TestAgainstFakeDc(DcTest):
    def test_positions_save_and_diffsnap(self):
        self.dc.add_file("/02/DISC.GDI", b"1\n")
        self.dc.add_file("/03/NAME.TXT", b"x")
        self.dc.add_file("/05/DISC.CDI", b"x")
        snap1 = os.path.join(self.tmp, "s1.json")
        snap2 = os.path.join(self.tmp, "s2.json")
        common = ["--host", self.dc.host, "--port", str(self.dc.port), "--timeout", "10"]
        out = io.StringIO()
        with redirect_stdout(out):
            self.assertEqual(hw.main(["positions", "--save", snap1] + common), 0)
        text = out.getvalue()
        self.assertIn("skip", text)
        self.assertIn("booted positions: 2", text)
        with open(snap1, encoding="utf-8") as f:
            self.assertEqual([r["name"] for r in json.load(f) if r["name"] in ("02", "03", "05")], ["02", "03", "05"])
        self.dc.add_file("/905/NAME.TXT", b"B")
        with redirect_stdout(io.StringIO()):
            self.assertEqual(hw.main(["positions", "--save", snap2] + common), 0)
            self.assertEqual(hw.main(["diffsnap", snap1, snap2, "--allow", "900,903,905"]), 0)
            self.assertEqual(hw.main(["diffsnap", snap1, snap2]), 1)


if __name__ == "__main__":
    unittest.main()
