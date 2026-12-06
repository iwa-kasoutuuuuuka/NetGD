"""netgd.renumber: plans (gaps, moves, width rules, fixed folders), the journal and the two-phase run with failures,
resume and undo.  Synthetic folder names only."""

import json
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd import renumber as rn     # noqa: E402

IMG = [("disc.gdi", False)]


def card(*names, fixed=(), empty=(), files=()):
    root = [(n, True, [] if n in empty else list(IMG), n in fixed) for n in names]
    return root + [(f, False, [], False) for f in files]


def targets(plan):
    return {f.name: plan.new_name(f) for f in plan.folders}


class NameTest(unittest.TestCase):
    def test_canonical(self):
        self.assertEqual([rn.folder_name(n) for n in (2, 9, 10, 99, 100, 999, 1000, 9999)],
                         ["02", "09", "10", "99", "100", "999", "1000", "9999"])

    def test_width_follows_the_card(self):
        self.assertEqual(rn.card_width(["01", "02", "100"]), 0)
        self.assertEqual(rn.card_width(["0001", "0002", "0151"]), 4)
        self.assertEqual(rn.card_width(["001", "002", "010"]), 3)
        self.assertEqual(rn.card_width(["01", "02", "03", "008"]), 0)      # one stray padded name: GDmenu style
        self.assertEqual(rn.folder_name(5, 4), "0005")
        self.assertEqual(rn.folder_name(151, 4), "0151")
        self.assertEqual(rn.folder_name(1500, 3), "1500")
        with self.assertRaises(rn.PlanError):
            rn.folder_name(10000)

    def test_temp_names(self):
        t = rn.temp_names(["05", "09"], {"ngrn-05"})
        self.assertEqual(t, ["NGRN-05A", "NGRN-09"])
        for x in t:
            self.assertIsNone(rn.gdpos.folder_number(x))


class PlanTest(unittest.TestCase):
    def test_compact(self):
        p = rn.Plan(card("01", "02", "03", "05", "09")).compact().check()
        self.assertEqual(targets(p), {"01": "01", "02": "02", "03": "03", "05": "04", "09": "05"})
        self.assertEqual([(f.name, n) for f, n in p.changes()], [("05", "04"), ("09", "05")])

    def test_compact_keeps_fixed_and_01(self):
        p = rn.Plan(card("01", "03", "04", "07", "12", fixed=("04",))).compact().check()
        self.assertEqual(targets(p), {"01": "01", "03": "02", "04": "04", "07": "03", "12": "05"})

    def test_compact_without_01_starts_at_02(self):
        p = rn.Plan(card("03", "05")).compact()
        self.assertEqual(targets(p), {"03": "02", "05": "03"})

    def test_compact_4_digit_card(self):
        p = rn.Plan(card("0001", "0002", "0005", "0151")).compact().check()
        self.assertEqual(targets(p), {"0001": "0001", "0002": "0002", "0005": "0003", "0151": "0004"})

    def test_compact_across_100(self):
        names = ["01"] + ["%02d" % n for n in range(2, 100)] + ["105", "120"]
        p = rn.Plan(card(*names)).compact().check()
        self.assertEqual(targets(p)["105"], "100")
        self.assertEqual(targets(p)["120"], "101")

    def test_compact_resolves_duplicates(self):
        p = rn.Plan(card("01", "08", "008", "09")).compact().check()
        t = targets(p)
        self.assertEqual(sorted(t.values()), ["01", "02", "03", "04"])

    def test_nothing_numbered_or_no_change(self):
        p = rn.Plan(card("01", "02", "03")).compact()
        self.assertEqual(p.changes(), [])
        with self.assertRaises(rn.PlanError) as c:
            rn.Journal.create(p, tempfile.gettempdir())
        self.assertEqual(c.exception.key, "nochange")

    def test_move_up_down(self):
        p = rn.Plan(card("01", "02", "03", "05"))
        p.move("05", -1)
        self.assertEqual(targets(p), {"01": "01", "02": "02", "03": "05", "05": "03"})
        p.move("05", -1)
        self.assertEqual(targets(p)["05"], "02")
        with self.assertRaises(rn.PlanError) as c:
            p.move("05", -1)                                  # 01 is not movable: the top
        self.assertEqual(c.exception.key, "edge")
        p.move("02", 1)
        self.assertEqual(targets(p), {"01": "01", "02": "05", "03": "03", "05": "02"})

    def test_move_skips_fixed(self):
        p = rn.Plan(card("01", "02", "03", "04", fixed=("03",)))
        p.move("04", -1)
        self.assertEqual(targets(p), {"01": "01", "02": "04", "03": "03", "04": "02"})

    def test_fixed_never_moves(self):
        p = rn.Plan(card("01", "02", "03", fixed=("02",)))
        for fn in (lambda: p.move("01", 1), lambda: p.move("02", 1), lambda: p.move_to("01", 5),
                   lambda: p.move_to("02", 5)):
            with self.assertRaises(rn.PlanError) as c:
                fn()
            self.assertEqual(c.exception.key, "fixed")
        with self.assertRaises(rn.PlanError) as c:
            p.move_to("03", 2)                                 # a fixed folder's number
        self.assertEqual(c.exception.key, "taken")
        with self.assertRaises(rn.PlanError) as c:
            p.move_to("03", 1)
        self.assertEqual(c.exception.key, "range")

    def test_move_to_free_number(self):
        p = rn.Plan(card("01", "02", "03"))
        p.move_to("02", 10).check()
        self.assertEqual(targets(p), {"01": "01", "02": "10", "03": "03"})

    def test_move_to_taken_ripples_until_a_gap(self):
        p = rn.Plan(card("01", "02", "03", "04", "06", "07"))
        p.move_to("07", 3).check()                             # 03 -> 04, 04 -> 05 (free): 06 stays
        self.assertEqual(targets(p), {"01": "01", "02": "02", "03": "04", "04": "05", "06": "06", "07": "03"})
        p = rn.Plan(card("01", "02", "03", "04", "05"))
        p.move_to("02", 4).check()                             # downwards: 04 -> 03, 03 -> 02 (freed)
        self.assertEqual(targets(p), {"01": "01", "02": "04", "03": "02", "04": "03", "05": "05"})

    def test_move_to_ripple_jumps_over_fixed(self):
        p = rn.Plan(card("01", "02", "03", "04", "05", fixed=("03",)))
        p.move_to("05", 2).check()                             # 02 -> 04 (03 fixed), 04 -> 05 (freed)
        self.assertEqual(targets(p), {"01": "01", "02": "04", "03": "03", "04": "05", "05": "02"})

    def test_move_to_range(self):
        p = rn.Plan(card("01", "02"))
        for bad in (0, 1, 10000, "x", None):
            with self.assertRaises(rn.PlanError):
                p.move_to("02", bad)
        p.move_to("02", 9999)
        self.assertEqual(targets(p)["02"], "9999")

    def test_new_name_hits_a_file(self):
        p = rn.Plan(card("01", "02", "05", files=("03",)))
        p.compact()
        with self.assertRaises(rn.PlanError) as c:
            p.check()
        self.assertEqual(c.exception.key, "name_taken")

    def test_preview_positions(self):
        p = rn.Plan(card("01", "02", "03", "05", empty=("03",)))
        p.move_to("05", 3)                                     # 03 (empty) -> 04
        rows = {r["old"]: r for r in p.rows()}
        self.assertEqual((rows["05"]["pos_before"], rows["05"]["pos_after"]), (3, 3))
        self.assertEqual(rows["05"]["new"], "03")
        self.assertIsNone(rows["03"]["pos_after"])
        self.assertTrue(rows["01"]["fixed"])
        self.assertEqual([r["target"] for r in p.rows()], [1, 2, 3, 4])
        p = rn.Plan(card("01", "02", "04"))
        p.move_to("04", 2)
        rows = {r["old"]: r for r in p.rows()}
        self.assertEqual((rows["04"]["pos_before"], rows["04"]["pos_after"]), (3, 2))
        self.assertEqual((rows["02"]["pos_before"], rows["02"]["pos_after"]), (2, 3))

    def test_reset(self):
        p = rn.Plan(card("01", "03")).compact()
        p.reset()
        self.assertEqual(p.changes(), [])


class FakeCard(object):
    """top-level names; rename like netgd-mgr (refuses an existing destination); fail_at: the n-th rename raises"""

    def __init__(self, names, fail_at=None):
        self.names = list(names)
        self.fail_at = fail_at
        self.count = 0
        self.log = []

    def rename(self, a, b):
        self.count += 1
        if self.fail_at is not None and self.count == self.fail_at:
            raise IOError("link lost")
        low = [n.lower() for n in self.names]
        if a.lower() not in low:
            raise KeyError("no %s" % a)
        if b.lower() in low:
            raise FileExistsError(b)
        self.names[low.index(a.lower())] = b
        self.log.append((a, b))


class RunTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="netgd-rn-")

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def journal(self, names, edit):
        p = rn.Plan(card(*names))
        edit(p)
        return rn.Journal.create(p, self.dir, host="test")

    def test_two_phase_swap_needs_no_free_name(self):
        j = self.journal(["01", "02", "03"], lambda p: p.move("03", -1))
        c = FakeCard(["01", "02", "03"])
        rn.run(j, c.rename, c.names)
        self.assertEqual(sorted(c.names), ["01", "02", "03"])
        self.assertEqual(c.log, [("02", "NGRN-02"), ("03", "NGRN-03"), ("NGRN-02", "03"), ("NGRN-03", "02")])
        self.assertEqual(rn.Journal.load(j.path).status, "done")
        self.assertEqual(rn.list_journals(self.dir), [])

    def test_journal_written_before_first_rename(self):
        j = self.journal(["01", "02", "05"], lambda p: p.compact())
        self.assertTrue(os.path.isfile(j.path))
        self.assertEqual(rn.Journal.load(j.path).steps, [{"old": "05", "tmp": "NGRN-05", "new": "03", "loc": "old"}])
        self.assertEqual(os.path.basename(j.path)[:9], "renumber-")

    def test_stop_in_phase_1_then_resume(self):
        names = ["01", "02", "04", "06", "08"]
        j = self.journal(names, lambda p: p.compact())          # 04->03 06->04 08->05
        c = FakeCard(names, fail_at=2)
        with self.assertRaises(rn.RunError) as e:
            rn.run(j, c.rename, c.names)
        self.assertEqual(e.exception.step["old"], "06")
        st = rn.Journal.load(j.path)
        self.assertEqual(st.status, "failed")
        self.assertEqual(st.counts(), {"old": 2, "tmp": 1, "new": 0})
        self.assertEqual(st.at_tmp(), ["NGRN-04"])
        self.assertEqual([x.path for x in rn.list_journals(self.dir)], [j.path])
        c.fail_at = None
        rn.run(st, c.rename, c.names)
        self.assertEqual(sorted(c.names), ["01", "02", "03", "04", "05"])

    def test_stop_in_phase_2_then_undo(self):
        names = ["01", "02", "04", "06"]
        j = self.journal(names, lambda p: p.compact())          # 04->03 06->04
        c = FakeCard(names, fail_at=4)                          # 2 renames in phase 1, the 2nd of phase 2 fails
        with self.assertRaises(rn.RunError):
            rn.run(j, c.rename, c.names)
        self.assertEqual(sorted(c.names), ["01", "02", "03", "NGRN-06"])
        st = rn.Journal.load(j.path)
        self.assertEqual(st.counts(), {"old": 0, "tmp": 1, "new": 1})
        c.fail_at = None
        rn.run(st, c.rename, c.names, direction="undo")
        self.assertEqual(sorted(c.names), names)
        self.assertEqual(rn.Journal.load(j.path).status, "undone")

    def test_undo_a_finished_run(self):
        names = ["01", "02", "03", "04"]
        j = self.journal(names, lambda p: p.move_to("04", 2))
        c = FakeCard(names)
        rn.run(j, c.rename, c.names)
        self.assertNotEqual(c.log, [])
        rn.run(rn.Journal.load(j.path), c.rename, c.names, direction="undo")
        self.assertEqual(sorted(c.names), names)

    def test_crash_after_rename_before_save(self):
        """the PC died between a rename and the journal save: the card decides"""
        names = ["01", "02", "05"]
        j = self.journal(names, lambda p: p.compact())          # 05 -> 03
        c = FakeCard(names)
        c.rename("05", "NGRN-05")                               # journal still says loc=old
        self.assertEqual(rn.locate(j, c.names), ["tmp"])
        c.rename("NGRN-05", "03")
        j.steps[0]["loc"] = "tmp"                               # saved after phase 1, not after phase 2
        self.assertEqual(rn.locate(j, c.names), ["new"])
        rn.run(j, c.rename, c.names)                            # nothing left to do
        self.assertEqual(sorted(c.names), ["01", "02", "03"])

    def test_stale_card_refused_before_any_rename(self):
        j = self.journal(["01", "02", "05"], lambda p: p.compact())
        c = FakeCard(["01", "02"])                              # 05 gone meanwhile
        with self.assertRaises(rn.PlanError) as e:
            rn.run(j, c.rename, c.names)
        self.assertEqual(e.exception.key, "stale")
        c = FakeCard(["01", "02", "05", "03"])                  # someone made 03 meanwhile
        with self.assertRaises(rn.PlanError) as e:
            rn.run(j, c.rename, c.names)
        self.assertEqual(e.exception.key, "name_taken")
        self.assertEqual(c.log, [])

    def test_cancel_as_exception_saves_state(self):
        names = ["01", "03", "05"]
        j = self.journal(names, lambda p: p.compact())
        c = FakeCard(names)
        n = [0]

        def check():
            n[0] += 1
            if n[0] == 3:
                raise RuntimeError("cancelled")
        with self.assertRaises(rn.RunError):
            rn.run(j, c.rename, c.names, check=check)
        self.assertEqual(rn.Journal.load(j.path).counts(), {"old": 0, "tmp": 2, "new": 0})

    def test_broken_journal_ignored(self):
        with open(os.path.join(self.dir, "renumber-20000101-000000.json"), "w") as f:
            f.write("{not json")
        with open(os.path.join(self.dir, "renumber-20000101-000001.json"), "w") as f:
            f.write('{"version": 1, "steps": [{"old": "02", "tmp": "", "new": "03", "loc": "old"}]}')
        self.assertEqual(rn.list_journals(self.dir), [])


class ReviewFixTest(unittest.TestCase):
    """Sonnet review: card fingerprint, journal save errors, temp-name fallback, rebase, journal name checks"""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="netgd-rn-")

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_temp_name_fallback_checks_used(self):
        taken = {"ngrn-05"} | {"ngrn-05" + chr(ord("a") + k) for k in range(26)} | {"ngr000", "ngr001"}
        t = rn.temp_names(["05"], taken)
        self.assertEqual(t, ["NGR002"])
        self.assertNotIn(t[0].lower(), taken)

    def test_rebase_on_fresh_listing(self):
        p = rn.Plan(card("01", "02", "05", "09")).compact()
        fresh = p.rebase(card("01", "02", "05", "09", "20"))      # a new folder appeared: keeps its number
        self.assertEqual([(f.name, n) for f, n in fresh.changes()], [("05", "03"), ("09", "04")])
        with self.assertRaises(rn.PlanError) as c:
            p.rebase(card("01", "02", "05"))                       # 09 gone
        self.assertEqual(c.exception.key, "stale")
        with self.assertRaises(rn.PlanError) as c:
            p.rebase(card("01", "02", "05", "09", "003"))          # "003" = 3, made meanwhile: duplicate
        self.assertEqual(c.exception.key, "dup")
        with self.assertRaises(rn.PlanError) as c:
            p.rebase(card("01", "02", "05", "09", files=("04",)))  # a file named like a new folder
        self.assertEqual(c.exception.key, "name_taken")
        with self.assertRaises(rn.PlanError) as c:
            p.rebase(card("01", "02", "05", "09", fixed=("05",)))  # protected meanwhile
        self.assertEqual(c.exception.key, "fixed")

    def test_journal_records_the_card(self):
        p = rn.Plan(card("01", "02", "05", files=("GDEMU.ini",))).compact()
        j = rn.Journal.create(p, self.dir, host="h", total_bytes=1000)
        self.assertEqual(j.data["card"], {"total_bytes": 1000, "staying": ["01", "02", "GDEMU.ini"]})
        self.assertEqual(rn.card_mismatch(j, ["01", "02", "05", "GDEMU.ini"], 1000), [])
        self.assertEqual(rn.card_mismatch(j, ["01", "02", "05", "GDEMU.ini"], 0), [])     # capacity unknown
        why = rn.card_mismatch(j, ["01", "05"], 2000)
        self.assertEqual([k for k, _f in why], ["total", "names"])
        self.assertIn("GDEMU.ini", why[1][1]["names"])
        del j.data["card"]
        self.assertEqual(rn.card_mismatch(j, [], 1), [("unknown", {})])

    def test_journal_names_must_be_plain(self):
        for bad in ("../02", "a/b", "a\\b", "..", "", "C:x", " 02"):
            path = os.path.join(self.dir, "renumber-20000101-000000.json")
            with open(path, "w", encoding="utf-8") as f:
                json.dump({"version": 1, "steps": [{"old": "02", "tmp": "NGRN-02", "new": bad, "loc": "old"}]}, f)
            with self.assertRaises(ValueError, msg=bad):
                rn.Journal.load(path)
        self.assertTrue(rn.plain_name("NGRN-05"))

    def test_save_error_mid_run_is_a_run_error(self):
        names = ["01", "02", "04", "06"]
        p = rn.Plan(card(*names)).compact()
        j = rn.Journal.create(p, self.dir)
        c = FakeCard(names)
        saves = [0]
        real = j.save

        def flaky_save():
            saves[0] += 1
            if saves[0] == 3:                                      # after the 2nd rename
                raise OSError("disk full")
            real()
        j.save = flaky_save
        with self.assertRaises(rn.RunError) as e:
            rn.run(j, c.rename, c.names)
        self.assertFalse(e.exception.saved)
        self.assertIsInstance(e.exception.cause, OSError)
        self.assertEqual(e.exception.journal.counts(), {"old": 0, "tmp": 2, "new": 0})   # in memory: exact
        on_disk = rn.Journal.load(j.path)
        self.assertEqual(on_disk.counts(), {"old": 1, "tmp": 1, "new": 0})              # one step behind
        self.assertEqual(rn.locate(on_disk, c.names), ["tmp", "tmp"])                   # the card settles it
        rn.run(on_disk, c.rename, c.names)
        self.assertEqual(sorted(c.names), ["01", "02", "03", "04"])

    def test_first_save_error_renames_nothing(self):
        p = rn.Plan(card("01", "03")).compact()
        j = rn.Journal.create(p, self.dir)
        c = FakeCard(["01", "03"])

        def broken():
            raise OSError("read-only")
        j.save = broken
        with self.assertRaises(rn.RunError) as e:
            rn.run(j, c.rename, c.names)
        self.assertFalse(e.exception.saved)
        self.assertEqual(c.log, [])


if __name__ == "__main__":
    unittest.main()
