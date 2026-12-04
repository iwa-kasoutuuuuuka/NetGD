"""netgd.vmufs (offline) and netgd.vmu against the fake DC: backup before writes, ETag, approvals, copy rules."""

import os
import threading
import unittest

from support import DcTest

from netgd import client as cl
from netgd import vmu, vmufs


class VmuFsTest(unittest.TestCase):
    def test_write_read_delete_dci(self):
        img = vmufs.blank()
        self.assertEqual(vmufs.free_blocks(img), 200)
        data = vmufs.make_vms("HELLO", b"\x01" * 600, "long text")
        e = vmufs.write_file(img, "SAVE_A", data)
        self.assertEqual(e.first, 199)
        self.assertEqual(vmufs.read_file(img, vmufs.find(img, "SAVE_A")), data)
        d = vmufs.describe(img, e)
        self.assertEqual((d["desc"], d["crc"], d["blocks"]), ("HELLO", "ok", len(data) // 512))
        dci = vmufs.to_dci(e, data)
        e2, back = vmufs.from_dci(dci)
        self.assertEqual((e2.name, back), ("SAVE_A", data))
        with self.assertRaises(vmufs.VmuError) as cm:
            vmufs.write_file(img, "SAVE_A", data)
        self.assertEqual(cm.exception.code, "exists")
        g = vmufs.write_file(img, "GAME", bytes(512 * 3), vmufs.TYPE_GAME)
        self.assertEqual((g.first, g.header), (0, 1))
        with self.assertRaises(vmufs.VmuError) as cm:
            vmufs.write_file(img, "GAME2", bytes(512), vmufs.TYPE_GAME)
        self.assertEqual(cm.exception.code, "game_exists")
        with self.assertRaises(vmufs.VmuError) as cm:
            vmufs.write_file(img, "BIG", bytes(512 * 200))
        self.assertEqual(cm.exception.code, "vmu_full")
        vmufs.delete_file(img, "SAVE_A")
        self.assertIsNone(vmufs.find(img, "SAVE_A"))
        self.assertEqual(vmufs.free_blocks(img), 197)


class VmuTest(DcTest):
    dc_kwargs = {"vmus": ("a1", "b1")}

    def setUp(self):
        DcTest.setUp(self)
        self.dc.vmu_add("a1", "SONIC_SAVE", vmufs.make_vms("SONIC", b"s" * 100))
        self.dc.vmu_add("a1", "LOCKED", vmufs.make_vms("LOCKED", b"l" * 10), protected=True)
        self.root = self.path("backup")

    def test_list_and_pull(self):
        slots = vmu.list_slots(self.c)
        self.assertEqual([s["slot"] for s in slots if s["present"]], ["a1", "b1"])
        j = vmu.list_files(self.c, "A1")
        self.assertEqual([f["name"] for f in j["files"]], ["SONIC_SAVE", "LOCKED"])
        self.assertEqual(j["files"][0]["desc"], "SONIC")
        self.assertTrue(j["files"][1]["protected"])
        p = vmu.pull(self.c, "a1", out=self.tmp)
        self.assertEqual(os.path.getsize(p), vmufs.IMAGE_SIZE)
        p = vmu.pull(self.c, "a1", "SONIC_SAVE", out=self.tmp)
        self.assertTrue(p.endswith("SONIC_SAVE.dci"))
        with self.assertRaises(cl.NotFound):
            vmu.pull(self.c, "c1", out=self.tmp)
        with self.assertRaises(ValueError):
            vmu.normalize_slot("e1")

    def test_backup_dedup(self):
        r = vmu.backup(self.c, root=self.root)
        self.assertEqual([x["slot"] for x in r], ["a1", "b1"])
        self.assertTrue(all(x["written"] for x in r))
        r2 = vmu.backup(self.c, ["a1"], root=self.root)
        self.assertFalse(r2[0]["written"])
        self.assertEqual(r2[0]["path"], r[0]["path"])

    def test_push_remove_restore_backup_first(self):
        before = bytes(self.dc.vmus["a1"])
        dci = self.write("x/NEW.dci", vmufs.to_dci(_entry("NEWSAVE"), vmufs.make_vms("NEW", b"n" * 50)))
        seen = []
        r = vmu.push_file(self.c, "a1", dci, root=self.root, on_approval=seen.append)
        self.assertEqual(seen[0]["op"], "vmu.put_file")
        with open(r["backup"], "rb") as f:
            self.assertEqual(f.read(), before)                       # the image as it was before the write
        self.assertIsNotNone(vmufs.find(self.dc.vmus["a1"], "NEWSAVE"))
        r = vmu.remove(self.c, "a1", "SONIC_SAVE", root=self.root)
        self.assertIsNone(vmufs.find(self.dc.vmus["a1"], "SONIC_SAVE"))
        img = self.write("x/old.bin", before)
        vmu.restore(self.c, "a1", img, root=self.root)
        self.assertEqual(bytes(self.dc.vmus["a1"]), before)
        self.assertEqual(len(os.listdir(os.path.dirname(r["backup"]))), 3)

    def test_deny_and_swap(self):
        self.dc.approval = "deny"
        with self.assertRaises(cl.Denied):
            vmu.remove(self.c, "a1", "SONIC_SAVE", root=self.root)
        self.assertIsNotNone(vmufs.find(self.dc.vmus["a1"], "SONIC_SAVE"))
        # the VMU changes while the DC waits for A: the write is refused with 412
        self.dc.approval = "manual"

        def swap_then_a():
            self.dc.vmu_add("a1", "OTHER", vmufs.make_vms("OTHER"))
            self.dc.press_a()
        threading.Timer(0.2, swap_then_a).start()
        with self.assertRaises(cl.PreconditionFailed):
            vmu.remove(self.c, "a1", "SONIC_SAVE", root=self.root)
        self.assertIsNotNone(vmufs.find(self.dc.vmus["a1"], "SONIC_SAVE"))
        with self.assertRaises(cl.PreconditionFailed):           # stale ETag straight away
            self.c.vmu_delete("a1", "SONIC_SAVE", "00000000")

    def test_copy_rules(self):
        with self.assertRaises(cl.CopyProtected):
            vmu.copy(self.c, "a1", "b1", ["LOCKED"], root=self.root)
        r = vmu.copy(self.c, "a1", "b1", root=self.root)
        self.assertEqual((r["copied"], r["skipped"]), (["SONIC_SAVE"], ["LOCKED"]))
        self.assertIsNone(vmufs.find(self.dc.vmus["b1"], "LOCKED"))
        self.dc.vmus["b1"][:] = vmufs.blank()
        _et = vmu.backup_one(self.c, "b1", self.root)[1]
        r = self.c.vmu_copy("a1", "b1", _et, ["SONIC_SAVE"])
        self.assertEqual(r["copied"], ["SONIC_SAVE"])


def _entry(name):
    e = vmufs.Entry(bytes(vmufs.ENTRY), 0)
    e.type, e.name, e.date = vmufs.TYPE_DATA, name, vmufs.bcd_time()
    return e


if __name__ == "__main__":
    unittest.main()
