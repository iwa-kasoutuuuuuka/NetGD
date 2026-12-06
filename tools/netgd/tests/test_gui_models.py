"""GUI logic without Qt: view-models, i18n, and the controller driving the in-memory FakeBackend.

Run from tools/netgd:  py -3 -m unittest discover -s tests -p "test_gui*.py"
"""

import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from netgd.gui import backend as b                      # noqa: E402
from netgd.gui import i18n                              # noqa: E402
from netgd.gui import models as m                       # noqa: E402
from netgd.gui import theme                             # noqa: E402
from netgd.gui.controller import Controller, View        # noqa: E402
from netgd.gui.fake_backend import FakeBackend           # noqa: E402


class FakeView(View):
    """records what the controller shows; answers dialogs from queues"""

    def __init__(self):
        self.log = []
        self.confirms = []          # answers for confirm(), default True
        self.texts = []             # answers for ask_text()
        self.errors, self.infos = [], []
        self.conn = None
        self.tree = None
        self.vmus = None
        self.finished = []
        self.approvals = 0
        self.progress = []
        self.notes = []             # notify(ok, title, text)
        self.plan_edit = None       # renumber_dialog: fn(plan) -> True to run
        self.choices = []           # answers for choose()

    def confirm(self, title, text):
        self.log.append(("confirm", title, text))
        return self.confirms.pop(0) if self.confirms else True

    def info(self, text):
        self.infos.append(text)

    def error(self, text):
        self.errors.append(text)

    def ask_text(self, prompt, default=""):
        self.log.append(("ask", prompt, default))
        return self.texts.pop(0) if self.texts else None

    def show_connection(self, cv):
        self.conn = cv

    def show_sd(self, tree):
        self.tree = tree

    def show_vmu(self, views):
        self.vmus = views

    def transfer_progress(self, tracker):
        self.progress.append(tracker.percent)

    def transfer_finished(self, ok, text, resumable):
        self.finished.append((ok, text, resumable))

    def notify(self, ok, title, text):
        self.notes.append((ok, title, text))

    def renumber_dialog(self, plan, titles):
        self.log.append(("renumber", [r["old"] for r in plan.rows()], dict(titles)))
        return bool(self.plan_edit and self.plan_edit(plan))

    def choose(self, title, text, choices):
        self.log.append(("choose", title, text, [k for k, _l in choices]))
        return self.choices.pop(0) if self.choices else None

    def approval_wait(self, text):
        self.approvals += 1
        self.log.append(("approval", text))


class Base(unittest.TestCase):
    def setUp(self):
        i18n.set_language("ja")
        self.tmp = tempfile.mkdtemp(prefix="netgd-gui-")
        self.be = FakeBackend()
        self.view = FakeView()
        self.settings = m.Settings(os.path.join(self.tmp, "gui.json"))
        self.settings["history_dir"] = os.path.join(self.tmp, "history")
        self.settings["download_dir"] = os.path.join(self.tmp, "dl")
        self.ctl = Controller(self.be, self.view, settings=self.settings, url_probe=lambda u: False,
                              starter=lambda d: None)

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def connect(self):
        self.assertTrue(self.ctl.connect("192.168.10.2"))
        self.assertTrue(self.view.conn.connected)

    def make_image(self, name="Game.gdi", tracks=2, size=10 * 1024 * 1024):
        d = os.path.join(self.tmp, "img")
        os.makedirs(d, exist_ok=True)
        lines = [str(tracks)]
        for i in range(tracks):
            tn = "track%02d.bin" % (i + 1)
            with open(os.path.join(d, tn), "wb") as f:
                f.truncate(size)
            lines.append("%d %d 4 2352 %s 0" % (i + 1, i * 1000, tn))
        p = os.path.join(d, name)
        with open(p, "w") as f:
            f.write("\n".join(lines) + "\n")
        return p


class FormattingTest(unittest.TestCase):
    def test_sizes(self):
        self.assertEqual(m.fmt_size(0), "0 B")
        self.assertEqual(m.fmt_size(1536), "1.5 KiB")
        self.assertEqual(m.fmt_size(3 * 1024 ** 3), "3.0 GiB")

    def test_durations(self):
        i18n.set_language("ja")
        self.assertEqual(m.fmt_duration(42), "42 秒")
        self.assertEqual(m.fmt_duration(139), "2 分 19 秒")
        i18n.set_language("en")
        self.assertEqual(m.fmt_duration(139), "2 min 19 s")
        self.assertEqual(m.fmt_duration(3700), "1 h 01 min")
        i18n.set_language("ja")

    def test_names(self):
        for ok in ("05", "GAME_1", "a.b-c"):
            self.assertTrue(m.valid_sd_name(ok), ok)
        for bad in ("", "..", "a/b", "ゲーム", "a b", "x" * 65):
            self.assertFalse(m.valid_sd_name(bad), bad)


class I18nTest(unittest.TestCase):
    def test_same_keys(self):
        self.assertEqual(set(i18n.JA) - set(i18n.EN), set())
        self.assertEqual(set(i18n.EN) - set(i18n.JA), set())

    def test_restart_notice_gone_theme_keys_present(self):
        for table in (i18n.JA, i18n.EN):
            self.assertNotIn("lang.restart", table)       # the language switches at once now
            for code in theme.THEMES:
                self.assertTrue(table["theme." + code])
                self.assertTrue(table["set.theme." + code])

    def test_no_empty_strings(self):
        for name, table in i18n.TABLES.items():
            for k, v in table.items():
                self.assertTrue(v.strip(), "%s %s" % (name, k))

    def test_switch_and_fallback(self):
        i18n.set_language("en")
        self.assertEqual(i18n.tr("conn.connect"), "Connect")
        i18n.set_language("ja")
        self.assertEqual(i18n.tr("conn.connect"), "接続")
        self.assertEqual(i18n.tr("no.such.key"), "no.such.key")
        self.assertIn("{missing}", i18n.tr("err.generic", detail="{missing}"))
        i18n.set_language("xx")
        self.assertEqual(i18n.language(), "ja")

    def test_error_messages(self):
        i18n.set_language("ja")
        self.assertIn("保護", m.error_message(b.ProtectedError("01", path="01")))
        self.assertIn("01", m.error_message(b.ProtectedError("01", path="01")))
        self.assertIn("ARM", m.error_message(b.RearmNeeded()))
        self.assertIn("192.168.10.2", m.error_message(b.NetworkDown(), "192.168.10.2"))
        self.assertIn("タイムアウト", m.error_message(b.OpTimeout()))
        self.assertIn("A ボタン", m.error_message(b.ApprovalTimeout()))
        self.assertIn("B", m.error_message(b.ApprovalDenied()))
        self.assertIn("192.168.10.2", m.error_message(ConnectionRefusedError(), "192.168.10.2"))
        self.assertIn("PC", m.error_message(FileNotFoundError(2, "x", "C:/x.gdi")))
        self.assertIn("ValueError", m.error_message(ValueError("boom")))


class HistoryTest(Base):
    def test_both_layouts(self):
        root = self.settings["history_dir"]
        for rel in ("vmu_19991231/20261201_100000_a1.bin", "vmu_19991231/20261202_100000_a1_2.bin",
                    "vmu_19991231/20261203_100000_b1.bin", "A1/old.vmu"):
            p = os.path.join(root, *rel.split("/"))
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "wb").close()
        got = [os.path.basename(p) for p in m.list_backups(root, "A1")]
        self.assertEqual(got, ["old.vmu", "20261202_100000_a1_2.bin", "20261201_100000_a1.bin"])
        self.assertEqual(m.list_backups(os.path.join(root, "missing"), "A1"), [])


class SettingsTest(Base):
    def test_roundtrip(self):
        self.settings["host"] = "10.0.0.9"
        self.settings.save()
        s2 = m.Settings(self.settings.path).load()
        self.assertEqual(s2["host"], "10.0.0.9")
        self.assertEqual(s2["language"], "ja")

    def test_bad_file_ignored(self):
        with open(self.settings.path, "w") as f:
            f.write("{not json")
        self.assertEqual(m.Settings(self.settings.path).load()["host"], "192.168.10.2")


class SettingsThemeTest(Base):
    def test_defaults(self):
        s = m.Settings(os.path.join(self.tmp, "none.json")).load()
        self.assertEqual(s["theme"], "system")
        self.assertEqual(s["language"], "ja")

    def test_old_file_without_theme(self):
        import json
        with open(self.settings.path, "w", encoding="utf-8") as f:     # gui.json written before "theme" existed
            json.dump({"host": "10.0.0.7", "language": "en", "dc_tool": r"C:\dc\dc-tool-ip.exe"}, f)
        s = m.Settings(self.settings.path).load()
        self.assertEqual(s["theme"], "system")
        self.assertEqual((s["host"], s["language"]), ("10.0.0.7", "en"))
        s["theme"] = "dark"
        s.save()
        self.assertEqual(m.Settings(self.settings.path).load()["theme"], "dark")

    def test_unknown_values_fall_back(self):
        import json
        with open(self.settings.path, "w", encoding="utf-8") as f:
            json.dump({"theme": "solarized", "language": "fr"}, f)
        s = m.Settings(self.settings.path).load()
        self.assertEqual((s["theme"], s["language"]), ("system", "ja"))


class ThemeLogicTest(unittest.TestCase):
    def test_explicit_setting_wins(self):
        for qt in ("dark", "light", None):
            for reg in (True, False, None):
                self.assertEqual(theme.resolve("dark", qt, reg), "dark")
                self.assertEqual(theme.resolve("light", qt, reg), "light")

    def test_system_follows_qt_then_registry(self):
        self.assertEqual(theme.resolve("system", "dark", False), "dark")      # Qt 6.5+ answer first
        self.assertEqual(theme.resolve("system", "light", True), "light")
        self.assertEqual(theme.resolve("system", None, True), "dark")         # Qt unknown: the registry
        self.assertEqual(theme.resolve("system", None, False), "light")
        self.assertEqual(theme.resolve("system", None, None), "light")        # nothing known: light

    def test_normalize(self):
        self.assertEqual(theme.normalize("dark"), "dark")
        self.assertEqual(theme.normalize("bogus"), "system")
        self.assertEqual(theme.normalize(None), "system")
        self.assertEqual(theme.resolve("bogus", "dark"), "dark")              # treated as "system"

    def test_tables_complete(self):
        self.assertEqual(set(theme.COLORS["light"]), set(theme.COLORS["dark"]))
        self.assertEqual(set(theme.PALETTES["light"]), set(theme.PALETTES["dark"]))
        self.assertEqual(set(theme.DISABLED["light"]), set(theme.DISABLED["dark"]))
        for role in ("AlternateBase", "ToolTipBase", "ToolTipText", "Link", "PlaceholderText"):
            self.assertIn(role, theme.PALETTES["dark"])
        self.assertIn("Text", theme.DISABLED["dark"])

    def test_dark_colors_are_light_enough(self):
        def lum(hexcolor):
            r, g, b_ = (int(hexcolor[i:i + 2], 16) for i in (1, 3, 5))
            return 0.299 * r + 0.587 * g + 0.114 * b_
        base_dark = lum(theme.PALETTES["dark"]["Window"])
        base_light = lum(theme.PALETTES["light"]["Window"])
        for k, c in theme.COLORS["dark"].items():
            self.assertGreater(lum(c) - base_dark, 70, k)
        for k, c in theme.COLORS["light"].items():
            self.assertGreater(base_light - lum(c), 70, k)

    def test_locked_text_contrast(self):
        """protected rows: WCAG AA (4.5:1) against the list background in both themes"""
        def rel(hexcolor):
            def ch(v):
                v /= 255.0
                return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
            r, g, b_ = (int(hexcolor[i:i + 2], 16) for i in (1, 3, 5))
            return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b_)

        def ratio(a, c):
            hi, lo = sorted((rel(a), rel(c)), reverse=True)
            return (hi + 0.05) / (lo + 0.05)
        for name in ("light", "dark"):
            for bg in ("Base", "Window"):
                self.assertGreaterEqual(ratio(theme.COLORS[name]["locked"], theme.PALETTES[name][bg]), 4.5,
                                        (name, bg))
        self.assertGreaterEqual(ratio(theme.COLORS["light"]["locked"], "#ffffff"), 4.5)

    def test_registry_read_does_not_raise(self):
        self.assertIn(theme.registry_dark(), (True, False, None))

    def test_theme_cli_flag(self):
        import contextlib
        import io
        from netgd.gui import app
        self.assertEqual(app._parse(["--theme", "dark"]).theme, "dark")
        self.assertIsNone(app._parse([]).theme)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            app._parse(["--theme", "purple"])


class RetranslateTest(Base):
    def test_language_switch_redoes_texts(self):
        self.connect()
        self.ctl.refresh_vmu()
        self.assertIn("空き", self.view.tree.free_text)
        self.assertIn("接続中", self.view.conn.status)
        tree = self.view.tree
        i18n.set_language("en")
        try:
            self.ctl.retranslate()
            self.assertIs(self.view.tree, tree)                 # same listing, nothing fetched again
            self.assertIn("free of", self.view.tree.free_text)
            self.assertTrue(self.view.conn.status.startswith("Connected"))
            self.assertTrue(self.view.conn.arm.startswith("ARM: "))
            self.assertIn("blocks free", self.view.vmus[0].header)
            locked = [r for r in tree.rows if r.locked]
            self.assertTrue(locked)
            self.assertEqual(locked[0].tooltip, "Protected (cannot be changed)")
        finally:
            i18n.set_language("ja")
        self.ctl.retranslate()
        self.assertIn("空き", self.view.tree.free_text)

    def test_retranslate_offline(self):
        i18n.set_language("en")
        try:
            self.ctl.retranslate()
            self.assertEqual(self.view.conn.status, "Offline")
        finally:
            i18n.set_language("ja")


class SdTreeTest(Base):
    def test_tree_rows(self):
        self.connect()
        t = self.view.tree
        names = [r.name for r in t.rows]
        self.assertEqual(names[:3], ["01", "02", "03"])          # folders first, numeric order
        self.assertIn("GDEMU.ini", names)
        r01 = t.rows[0]
        self.assertTrue(r01.locked)
        self.assertEqual(r01.tooltip, i18n.tr("sd.locked"))
        r02 = t.rows[1]
        self.assertEqual(r02.title, "SAMPLE RACER")
        self.assertFalse(r02.locked)
        self.assertTrue(r02.size_text.endswith("GiB"))
        self.assertIn("空き", t.free_text)
        self.assertEqual([r.name for r in t.game_folders()], ["01", "02", "03"])

    def test_gdmenu_positions(self):
        lst = b.SdListing([
            b.SdEntry("01", True, children=[b.SdEntry("01/disc.gdi", False, 10)]),
            b.SdEntry("05", True, children=[b.SdEntry("05/disc.cdi", False, 10)]),
            b.SdEntry("02", True, children=[b.SdEntry("02/name.txt", False, 10)]),
            b.SdEntry("003", True, children=[b.SdEntry("003/a.cue", False, 10)]),
            b.SdEntry("03", True, children=[b.SdEntry("03/a.gdi", False, 10)]),
            b.SdEntry("GDEMU.ini", False, 5)])
        t = m.SdTree(lst)
        rows = {r.name: r for r in t.rows}
        self.assertEqual((rows["01"].pos_text, rows["01"].pos_state), ("1", "ok"))
        self.assertEqual((rows["02"].pos_text, rows["02"].pos_state), (i18n.tr("sd.pos.skip"), "noimage"))
        self.assertEqual(rows["003"].pos_state, "shift")                  # first in directory order for 3
        self.assertEqual(rows["003"].pos_text, i18n.tr("sd.pos.shift", pos=2, num="003"))
        self.assertEqual(rows["03"].pos_state, "dup")
        self.assertIn("003", rows["03"].pos_tip)
        self.assertEqual(rows["05"].pos_text, i18n.tr("sd.pos.shift", pos=3, num="05"))
        self.assertEqual(rows["GDEMU.ini"].pos_text, "")
        i18n.set_language("en")
        try:
            t.retranslate()
            self.assertEqual(rows["02"].pos_text, "skipped")
            self.assertEqual(rows["03"].pos_text, "duplicate")
        finally:
            i18n.set_language("ja")

    def test_positions_follow_sends(self):
        self.connect()
        self.assertEqual({r.name: r.pos_text for r in self.view.tree.rows if r.pos}, {"01": "1", "02": "2", "03": "3"})

        self.be.mkdir("04")                                   # an empty folder: skipped
        self.ctl.drop([self.make_image()], None)              # into the next free folder (05)
        rows = {r.name: r for r in self.view.tree.rows}
        self.assertEqual(rows["04"].pos_state, "noimage")
        self.assertEqual(rows["05"].pos_text, i18n.tr("sd.pos.shift", pos=4, num="05"))

    def test_numeric_sort(self):
        lst = b.SdListing([b.SdEntry("100", True), b.SdEntry("10", True), b.SdEntry("9", True),
                           b.SdEntry("abc", True), b.SdEntry("z.txt", False, 3)])
        self.assertEqual([r.name for r in m.SdTree(lst).rows], ["9", "10", "100", "abc", "z.txt"])

    def test_delete_plan(self):
        self.connect()
        t = self.view.tree
        e01, e02, e03 = t.find("01"), t.find("02"), t.find("03")
        child = t.find("02/track01.bin")
        ok, locked = m.delete_plan([e01, e02, child, e03])
        self.assertEqual([p for p, _s in ok], ["02", "03"])            # the child of 02 is not listed twice
        self.assertEqual([p for p, _s in locked], ["01"])
        text = m.delete_confirm_text(ok, locked)
        self.assertIn("2 件", text)
        self.assertIn("02", text)
        self.assertIn(i18n.tr("sd.delete.locked"), text)
        ok, locked = m.delete_plan([e01])
        self.assertEqual(ok, [])
        self.assertEqual(m.delete_confirm_text(ok, locked), i18n.tr("sd.delete.none"))

    def test_folder_with_protected_child_is_locked(self):
        e = b.SdEntry("x", True, children=[b.SdEntry("x/NETGD.BIT", False, 1, protected=True)])
        ok, locked = m.delete_plan([e])
        self.assertEqual(ok, [])
        self.assertEqual(locked[0][0], "x")


class DropTest(Base):
    def test_image_to_new_folder(self):
        img = self.make_image()
        plan = m.plan_drop([img], None, lambda: "04")
        self.assertEqual((plan.kind, plan.folder), ("image", "04"))
        self.assertEqual(plan.total, os.path.getsize(img) + 2 * 10 * 1024 * 1024)
        self.assertEqual(plan.nfiles, 3)
        self.assertGreater(plan.eta, 0)
        self.assertIn("04", plan.confirm_text())

    def test_gdi_with_tracks_selected(self):
        img = self.make_image()
        d = os.path.dirname(img)
        plan = m.plan_drop([img, os.path.join(d, "track01.bin"), os.path.join(d, "track02.bin")],
                           b.SdEntry("02/disc.gdi", False, 1), lambda: "04")
        self.assertEqual((plan.kind, plan.folder), ("image", "02"))

    def test_cue_with_its_bins_selected(self):
        d = os.path.join(self.tmp, "redump")
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        from test_cue import write_set
        cue = write_set(d)
        bins = [os.path.join(d, "Game (Track %d).bin" % i) for i in (1, 2, 3)]
        plan = m.plan_drop([cue] + bins, None, lambda: "04")
        self.assertEqual((plan.kind, plan.folder, plan.image), ("image", "04", cue))
        self.assertEqual(plan.nfiles, 4)
        self.assertEqual(plan.total, os.path.getsize(cue) + sum(os.path.getsize(p) for p in bins))

    def test_files_into_folder_and_protected_target(self):
        a = os.path.join(self.tmp, "a.txt")
        with open(a, "wb") as f:
            f.write(b"x" * 100)
        plan = m.plan_drop([a], b.SdEntry("03", True), lambda: "04")
        self.assertEqual((plan.kind, plan.folder, plan.total), ("files", "03", 100))
        plan = m.plan_drop([a], b.SdEntry("01", True, protected=True), lambda: "04")
        self.assertEqual(plan.folder, "04")
        self.assertIsNone(m.plan_drop([os.path.join(self.tmp, "missing")], None, lambda: "04"))

    def test_estimate_uses_netgd_send(self):
        e = m.estimate_seconds(96 * 1024 * 1024, 4)
        self.assertGreater(e, 60)
        self.assertLess(e, 600)


class TrackerTest(unittest.TestCase):
    def test_eta(self):
        now = [0.0]
        t = m.TransferTracker("02", model_eta=100.0, clock=lambda: now[0])
        t.update(0, 1000)
        self.assertEqual(t.eta(), 100.0)                       # model until measured
        now[0] = 1.0
        t.update(100, 1000)
        now[0] = 3.0
        t.update(300, 1000)
        self.assertEqual(t.percent, 30)
        self.assertAlmostEqual(t.eta(), 700 / t.rate)
        self.assertIn("30%", t.label())


class TrackerDetailTest(unittest.TestCase):
    def test_label_parts(self):
        i18n.set_language("ja")
        now = [0.0]
        t = m.TransferTracker("05", clock=lambda: now[0])
        t.update(0, 100 * 1024 * 1024)
        self.assertIn(i18n.tr("xfer.measuring"), t.label())
        for i in range(1, 6):
            now[0] = float(i)
            t.update(i * 2 * 1024 * 1024, 100 * 1024 * 1024)
        lab = t.label()
        self.assertIn("10%", lab)
        self.assertIn("10.0 MiB / 100.0 MiB", lab)
        self.assertIn("2.0 MiB/s", lab)
        self.assertIn(i18n.tr("xfer.eta", eta=m.fmt_duration(45)), lab)
        self.assertIn("2.0 MiB/s", t.summary())
        i18n.set_language("en")
        try:
            self.assertIn("left", t.label())
            self.assertIn("average", t.summary())
        finally:
            i18n.set_language("ja")

    def test_summary_empty_without_measure(self):
        t = m.TransferTracker("05", clock=lambda: 0.0)
        self.assertEqual(t.summary(), "")


class NotifyTest(Base):
    def test_send_notifies_with_stats(self):
        self.connect()
        self.assertTrue(self.ctl.drop([self.make_image()], None))
        self.assertEqual(len(self.view.notes), 1)
        ok, title, _text = self.view.notes[0]
        self.assertTrue(ok)
        self.assertEqual(title, i18n.tr("notify.ok"))

    def test_error_notifies_cancel_does_not(self):
        self.connect()
        self.be.online = False
        self.ctl.drop([self.make_image()], None)
        self.assertEqual([n[0] for n in self.view.notes], [False])
        self.assertEqual(self.view.notes[0][1], i18n.tr("notify.err"))
        self.be.online = True
        self.ctl.connect()
        self.view.notes = []
        orig = self.be._send

        def cancelled(*a, **k):
            raise b.Cancelled()
        self.be._send = cancelled
        self.ctl.resume()
        self.be._send = orig
        self.assertEqual(self.view.notes, [])
        self.assertEqual(self.view.finished[-1][1], i18n.tr("xfer.cancelled"))

    def test_setting_off(self):
        self.connect()
        self.settings["notify"] = "0"
        self.ctl.download(self.ctl.tree.find("03"), os.path.join(self.tmp, "dl"))
        self.assertTrue(self.view.finished[-1][0])
        self.assertEqual(self.view.notes, [])
        self.settings["notify"] = "1"
        self.ctl.download(self.ctl.tree.find("03"), os.path.join(self.tmp, "dl"))
        self.assertEqual(len(self.view.notes), 1)

    def test_setting_saved_as_string(self):
        self.settings["notify"] = "0"
        self.settings.save()
        self.assertEqual(m.Settings(self.settings.path).load()["notify"], "0")
        self.assertEqual(m.Settings(os.path.join(self.tmp, "none.json")).load()["notify"], "1")


class ControllerSdTest(Base):
    def test_connect_shows_everything(self):
        self.connect()
        self.assertIsNotNone(self.view.tree)
        self.assertEqual(len(self.view.vmus), 8)
        self.assertTrue(self.view.conn.can_write)
        self.assertIn("ARM", self.view.conn.arm)

    def test_network_down(self):
        self.be.online = False
        self.ctl.connect("192.168.10.2")
        self.assertFalse(self.view.conn.connected)
        self.assertIn("192.168.10.2", self.view.errors[-1])
        self.assertTrue(self.view.conn.can_connect)

    def test_rename_and_validation(self):
        self.connect()
        e = self.view.tree.find("03")
        self.view.texts = ["ゲーム"]
        self.assertFalse(self.ctl.rename(e))
        self.assertEqual(self.view.errors[-1], i18n.tr("sd.invalid_name"))
        self.view.texts = ["30"]
        self.assertTrue(self.ctl.rename(e))
        self.assertIsNotNone(self.view.tree.find("30"))
        self.assertIsNone(self.view.tree.find("03"))

    def test_rename_protected_refused_locally(self):
        self.connect()
        self.assertFalse(self.ctl.rename(self.view.tree.find("01")))
        self.assertIn("保護", self.view.errors[-1])
        self.assertNotIn(("rename", "01", "x"), self.be.calls)

    def test_guard_refusal_from_backend(self):
        self.connect()
        e = b.SdEntry("GDEMU.ini", False, 1)            # the view thinks it is free; the DC guard says no
        self.view.texts = ["X.ini"]
        self.ctl.rename(e)
        self.assertIn("保護", self.view.errors[-1])

    def test_delete_confirm_and_cancel(self):
        self.connect()
        t = self.view.tree
        self.view.confirms = [False]
        self.assertFalse(self.ctl.delete([t.find("02"), t.find("01")]))
        self.assertIsNotNone(self.view.tree.find("02"))
        title, text = self.view.log[-1][1:]
        self.assertEqual(title, i18n.tr("sd.delete.title"))
        self.assertIn("02", text)
        self.assertIn("01", text.split(i18n.tr("sd.delete.locked"))[1])
        self.assertTrue(self.ctl.delete([t.find("02"), t.find("01")]))
        self.assertIsNone(self.view.tree.find("02"))
        self.assertIsNotNone(self.view.tree.find("01"))

    def test_delete_only_protected(self):
        self.connect()
        self.assertFalse(self.ctl.delete([self.view.tree.find("01")]))
        self.assertEqual(self.view.errors[-1], i18n.tr("sd.delete.none"))

    def test_mkdir(self):
        self.connect()
        self.view.texts = ["04"]
        self.assertTrue(self.ctl.mkdir())
        self.assertEqual(self.view.log[-1][2], "04")         # next free folder offered
        self.assertTrue(self.view.tree.find("04").is_dir)
        self.view.texts = ["sub"]
        self.ctl.mkdir(self.view.tree.find("02/disc.gdi"))
        self.assertIsNotNone(self.view.tree.find("02/sub"))

    def test_rearm_needed_offers_rearm(self):
        self.connect()
        self.be.armed = False
        self.view.texts = ["05"]
        self.view.confirms = [True]
        self.ctl.mkdir()
        self.assertIn(("rearm",), self.be.calls)
        self.assertEqual(self.view.infos[-1], i18n.tr("rearm.done"))
        self.assertTrue(self.view.conn.armed)

    def test_download_and_verify(self):
        self.connect()
        self.ctl.download(self.view.tree.find("03"))
        self.assertTrue(self.view.finished[-1][0])
        self.assertTrue(os.path.isfile(os.path.join(self.settings["download_dir"], "03", "disc.cdi")))
        self.ctl.verify(self.view.tree.find("03"))
        self.assertIn("OK", self.view.infos[-1])

    def test_busy_guard(self):
        self.connect()
        self.ctl.busy = True
        self.assertFalse(self.ctl.refresh_sd())
        self.assertEqual(self.view.errors[-1], i18n.tr("err.busy"))


class ControllerSendTest(Base):
    def test_drop_image_sends_and_refreshes(self):
        self.connect()
        img = self.make_image()
        self.assertTrue(self.ctl.drop([img], None))
        self.assertEqual(self.be.calls[-1][0], "send_image")
        self.assertEqual(self.be.calls[-1][2], "04")
        self.assertEqual(self.view.tree.find("04").title, "GAME")
        self.assertTrue(self.view.finished[-1][0])
        self.assertEqual(self.view.progress[-1], 100)

    def test_drop_declined(self):
        self.connect()
        self.view.confirms = [False]
        self.assertFalse(self.ctl.drop([self.make_image()], None))
        self.assertNotIn("send_image", [c[0] for c in self.be.calls])

    def test_cancel_then_resume(self):
        self.connect()
        img = self.make_image(size=40 * 1024 * 1024)
        self.be.chunk = 8 * 1024 * 1024
        self.be.delay = 0.04                    # progress posts are throttled to 10 per second
        orig = self.view.transfer_progress
        hits = []

        def cancel_midway(tracker):
            hits.append(tracker.done)
            orig(tracker)
            if 0 < tracker.done < tracker.total and len(hits) >= 1:
                self.ctl.cancel()
        self.view.transfer_progress = cancel_midway
        self.ctl.drop([img], None)
        ok, text, resumable = self.view.finished[-1]
        self.assertFalse(ok)
        self.assertTrue(resumable)
        self.assertEqual(text, i18n.tr("xfer.cancelled"))
        self.assertEqual(self.view.errors, [])                    # a cancel is not an error
        self.view.transfer_progress = orig
        self.be.delay = 0
        self.assertTrue(self.ctl.resume())
        self.assertTrue(self.be.calls[-1][3])                    # resume=True
        self.assertTrue(self.view.finished[-1][0])
        self.assertIsNone(self.ctl.last_send)

    def test_link_lost_is_resumable(self):
        self.connect()
        img = self.make_image(size=40 * 1024 * 1024)
        self.be.chunk = 8 * 1024 * 1024
        orig = self.view.transfer_progress

        def drop_link(tracker):
            orig(tracker)
            if tracker.done:
                self.be.online = False
        self.view.transfer_progress = drop_link
        self.ctl.drop([img], None)
        ok, _text, resumable = self.view.finished[-1]
        self.assertFalse(ok)
        self.assertTrue(resumable)
        self.assertFalse(self.view.conn.connected)
        self.assertIn("通信できません", self.view.errors[-1])

    def test_no_space_not_resumable(self):
        self.connect()
        self.be.total = 1
        self.ctl.drop([self.make_image()], None)
        self.assertEqual(self.view.finished[-1][2], False)
        self.assertIn("空き容量", self.view.errors[-1])


class ControllerInstallMgrTest(Base):
    def cdi(self, name="netgd-mgr.cdi"):
        p = os.path.join(self.tmp, name)
        with open(p, "wb") as f:
            f.write(b"c" * 300000)
        return p

    def test_install_asks_folder_confirms_and_waits_for_a(self):
        self.connect()
        self.view.texts = ["07"]
        self.assertTrue(self.ctl.install_mgr(self.cdi()))
        asks = [x for x in self.view.log if x[0] == "ask"]
        self.assertEqual(asks[-1][2], "04")                         # the first free folder is offered
        conf = [x for x in self.view.log if x[0] == "confirm"][-1]
        self.assertIn("07", conf[2])
        self.assertIn("NETGD-MGR.TAG", conf[2])
        self.assertEqual(self.be.calls[-1][0], "install_mgr")
        self.assertEqual(self.view.approvals, 1)                    # "press A on the Dreamcast"
        self.assertTrue(self.view.finished[-1][0])
        self.assertIn("07", self.view.infos[-1])
        self.assertIsNotNone(self.view.tree.find("07/NETGD-MGR.TAG"))
        # again: nothing changes, nothing asked on the Dreamcast
        self.view.texts = ["07"]
        self.ctl.install_mgr(self.cdi())
        self.assertEqual(self.view.approvals, 1)
        self.assertEqual(self.view.infos[-1], i18n.tr("mgr.already", folder="07"))

    def test_declined_bad_folder_and_not_a_cdi(self):
        self.connect()
        self.view.texts = ["07"]
        self.view.confirms = [False]
        self.assertFalse(self.ctl.install_mgr(self.cdi()))
        self.view.texts = ["01x"]
        self.assertFalse(self.ctl.install_mgr(self.cdi()))
        self.assertEqual(self.view.errors[-1], i18n.tr("mgr.folder.bad"))
        self.view.texts = ["01"]
        self.assertFalse(self.ctl.install_mgr(self.cdi()))           # 01 is the menu
        self.assertFalse(self.ctl.install_mgr(self.cdi("game.gdi"), "07"))
        self.assertIn("game.gdi", self.view.errors[-1])
        self.view.texts = []
        self.assertFalse(self.ctl.install_mgr(self.cdi()))           # the folder dialog was cancelled
        self.assertNotIn("install_mgr", [c[0] for c in self.be.calls])

    def test_b_on_the_dreamcast(self):
        self.connect()
        self.be.approval = "deny"
        self.ctl.install_mgr(self.cdi(), "08")
        self.assertFalse(self.view.finished[-1][0])
        self.assertIn("取り消されました", self.view.errors[-1])
        self.assertIsNone(self.view.tree.find("08/NETGD-MGR.TAG") if self.view.tree else None)


class ControllerVmuTest(Base):
    def test_vmu_views(self):
        self.connect()
        a1 = self.view.vmus[0]
        self.assertTrue(a1.present)
        self.assertIn("148", a1.header)
        self.assertEqual([r.name for r in a1.rows], ["DEMO_RACE_01", "SAMPLE_RPG", "MINIGAME_X"])
        self.assertEqual(a1.rows[2].protect, i18n.tr("yes"))
        self.assertFalse(a1.can_delete("MINIGAME_X"))
        self.assertFalse(self.view.vmus[4].present)                # C1
        self.assertIn(i18n.tr("vmu.empty"), self.view.vmus[4].header)

    def test_backup_restore_roundtrip(self):
        self.connect()
        self.ctl.vmu_backup("A1")
        backups = m.list_backups(self.settings["history_dir"], "A1")
        self.assertEqual(len(backups), 1)
        path = backups[0]
        self.assertTrue(path.endswith("_a1.bin"))
        self.assertIn(path, self.view.infos[-1])
        self.assertEqual(m.list_backups(self.settings["history_dir"], "B1"), [])
        self.ctl.vmu_delete("A1", self.view.vmus[0].rows[0].file)
        self.assertEqual(len(self.view.vmus[0].rows), 2)
        self.assertGreaterEqual(self.view.approvals, 1)
        self.assertTrue(any("A を押してください" in x[1] for x in self.view.log if x[0] == "approval"))
        self.ctl.vmu_restore("A1", path)
        self.assertEqual(len(self.view.vmus[0].rows), 3)

    def test_denied_and_timeout(self):
        self.connect()
        f = self.view.vmus[0].rows[0].file
        self.be.approval = "deny"
        self.ctl.vmu_delete("A1", f)
        self.assertIn("取り消されました", self.view.errors[-1])
        self.be.approval = "timeout"
        self.ctl.vmu_delete("A1", f)
        self.assertIn("時間内", self.view.errors[-1])
        self.assertEqual(len(self.view.vmus[0].rows), 3)
        self.assertFalse(self.ctl.busy)

    def test_copy_protected_not_deleted(self):
        self.connect()
        self.assertFalse(self.ctl.vmu_delete("A1", self.view.vmus[0].rows[2].file))
        self.assertIn("保護", self.view.errors[-1])

    def test_push(self):
        self.connect()
        p = os.path.join(self.tmp, "save.vms")
        with open(p, "wb") as f:
            f.write(b"\0" * 1024)
        self.view.confirms = [False]
        self.assertFalse(self.ctl.vmu_push("B1", p))
        self.ctl.vmu_push("B1", p)
        b1 = self.view.vmus[2]
        self.assertEqual([r.name for r in b1.rows], ["SAVE"])
        self.assertIn("198", b1.header)

    def test_workbench(self):
        d =os.path.join(self.tmp, "wb")
        os.makedirs(d)
        open(os.path.join(d, "serve.js"), "w").close()
        self.settings["workbench_dir"] = d
        started, opened = [], []
        self.ctl.starter = started.append
        self.ctl.url_probe = lambda u: bool(started)
        self.view.open_url = opened.append
        self.assertTrue(self.ctl.open_workbench())
        self.assertEqual(started, [d])
        self.assertEqual(opened, ["http://localhost:8765/"])
        self.settings["workbench_dir"] = ""
        self.ctl.url_probe = lambda u: False
        self.assertFalse(self.ctl.open_workbench())
        self.assertEqual(self.view.errors[-1], i18n.tr("vmu.workbench.none"))


class SessionTest(Base):
    def test_end_session_guidance(self):
        self.connect()
        self.view.confirms = [False]
        self.assertFalse(self.ctl.end_session())
        self.assertTrue(self.ctl.end_session())
        self.assertIn(("end_session",), self.be.calls)
        self.assertIn("リセット", self.view.infos[-1])
        self.assertFalse(self.view.conn.connected)
        self.assertTrue(self.view.conn.can_start)

    def test_launch(self):
        self.assertTrue(self.ctl.launch("192.168.10.2"))
        self.assertEqual(self.be.calls[0], ("launch", "192.168.10.2"))
        self.assertTrue(self.view.conn.connected)

    def test_launch_failure_message(self):
        self.be.online = False
        self.ctl.launch()
        self.assertIn("dc-tool-ip", self.view.errors[-1])

    def test_poll_state(self):
        self.connect()
        self.be.online = False
        self.ctl.poll_state()
        self.assertFalse(self.view.conn.connected)


if __name__ == "__main__":
    unittest.main()


class RenumberFlowTest(Base):
    """the renumber dialog's flow end to end on the FakeBackend (synthetic folders)"""

    def setUp(self):
        Base.setUp(self)
        self.be = FakeBackend(populate=False)
        gdi = {"disc.gdi": 100, "track01.bin": 1000}
        self.be._mk("01", "MENU", gdi, protected_folder=True)
        self.be._mk("02", "SAMPLE A", gdi)
        self.be._mk("03", None, {"notes.txt": 5})              # no image
        self.be._mk("05", "SAMPLE B", {"disc.cdi": 1000})
        self.be._mk("09", "SAMPLE C", {"x.cue": 10, "x.bin": 1000})
        self.ctl = Controller(self.be, self.view, settings=self.settings, url_probe=lambda u: False,
                              starter=lambda d: None)
        self.connect()

    def names(self):
        return sorted(r.name for r in self.view.tree.rows)

    def renames(self):
        return [c[1:] for c in self.be.calls if c[0] == "rename"]

    def test_compact_end_to_end(self):
        self.view.plan_edit = lambda p: p.compact() and True
        self.assertTrue(self.ctl.renumber())
        self.assertEqual(self.names(), ["01", "02", "03", "04", "05"])
        rows = {r.name: r for r in self.view.tree.rows}
        self.assertEqual(rows["04"].title, "SAMPLE B")
        self.assertEqual(rows["05"].pos_text, i18n.tr("sd.pos.shift", pos=4, num="05"))
        # two phases: every rename goes to a free name
        self.assertEqual(self.renames(), [("05", "NGRN-05"), ("09", "NGRN-09"), ("NGRN-05", "04"), ("NGRN-09", "05")])
        confirm = [x for x in self.view.log if x[0] == "confirm"][-1]
        self.assertIn("05  ->  04", confirm[2])
        self.assertIn("09  ->  05", confirm[2])
        self.assertIn(self.tmp, confirm[2])                         # the journal folder is named
        js = [n for n in os.listdir(self.tmp) if n.startswith("renumber-")]
        self.assertEqual(len(js), 1)
        self.assertEqual(self.ctl.unfinished_renumber(), [])
        self.assertTrue(self.view.infos and "2" in self.view.infos[-1])

    def test_dialog_declined_or_confirm_declined(self):
        self.view.plan_edit = lambda p: False
        self.assertFalse(self.ctl.renumber())
        self.view.plan_edit = lambda p: p.compact() and True
        self.view.confirms = [False]
        self.assertFalse(self.ctl.renumber())
        self.assertEqual(self.renames(), [])
        self.assertFalse([n for n in os.listdir(self.tmp) if n.startswith("renumber-")])

    def test_dialog_gets_fixed_rows_and_titles(self):
        self.view.plan_edit = lambda p: False
        self.ctl.renumber()
        _k, olds, titles = [x for x in self.view.log if x[0] == "renumber"][0]
        self.assertEqual(olds, ["01", "02", "03", "05", "09"])
        self.assertEqual(titles["05"], "SAMPLE B")

    def test_needs_arm(self):
        self.be.armed = False
        self.ctl.state = self.be.state()
        self.view.plan_edit = lambda p: p.compact() and True
        self.assertFalse(self.ctl.renumber())
        self.assertEqual(self.view.errors[-1], i18n.tr("rn.err.arm"))

    def test_move_up_to_number(self):
        def edit(p):
            p.move("09", -1)                                         # 09 <-> 05
            return True
        self.view.plan_edit = edit
        self.ctl.renumber()
        rows = {r.name: r for r in self.view.tree.rows}
        self.assertEqual(rows["05"].title, "SAMPLE C")
        self.assertEqual(rows["09"].title, "SAMPLE B")

    def test_failure_in_phase_2_then_finish(self):
        orig = self.be.rename
        n = [0]

        def flaky(path, new):
            n[0] += 1
            if n[0] == 3:
                self.be.armed = False
                raise b.RearmNeeded("session not armed")
            return orig(path, new)
        self.be.rename = flaky
        self.view.plan_edit = lambda p: p.compact() and True
        self.ctl.renumber()
        err = self.view.errors[-1]
        self.assertIn(i18n.tr("rn.state", new=0, tmp=2, old=0), err)
        self.assertIn("NGRN-05, NGRN-09", err)
        self.assertIn("NGRN-05", err)
        self.assertFalse(self.view.conn.armed)
        self.assertEqual(sorted(self.be._dirs), ["01", "02", "03", "NGRN-05", "NGRN-09"])
        # the button now offers the unfinished run; ARM again and finish it
        self.be.rename = orig
        self.ctl.rearm()
        self.view.choices = ["forward"]
        self.assertTrue(self.ctl.renumber())
        self.assertEqual([x[3] for x in self.view.log if x[0] == "choose"], [["forward", "undo", "forget"]])
        self.assertEqual(self.names(), ["01", "02", "03", "04", "05"])
        self.assertEqual(self.ctl.unfinished_renumber(), [])

    def test_failure_then_undo(self):
        orig = self.be.rename
        n = [0]

        def flaky(path, new):
            n[0] += 1
            if n[0] == 4:
                raise b.NetworkDown("link lost")
            return orig(path, new)
        self.be.rename = flaky
        self.view.plan_edit = lambda p: p.compact() and True
        self.ctl.renumber()
        self.assertEqual(sorted(self.be._dirs), ["01", "02", "03", "04", "NGRN-09"])
        self.be.rename = orig
        self.connect()
        self.view.choices = ["undo"]
        self.assertTrue(self.ctl.renumber())
        self.assertEqual(self.names(), ["01", "02", "03", "05", "09"])
        self.assertEqual(self.view.infos[-1], i18n.tr("rn.undone", n=2))

    def test_forget(self):
        orig = self.be.rename

        def broken(path, new):
            raise b.ProtectedError(path, path=path)
        self.be.rename = broken
        self.view.plan_edit = lambda p: p.compact() and True
        self.ctl.renumber()
        self.assertEqual(len(self.ctl.unfinished_renumber()), 1)
        self.be.rename = orig
        self.view.choices = ["forget"]
        self.assertTrue(self.ctl.renumber())
        self.assertEqual(self.ctl.unfinished_renumber(), [])
        self.view.choices = [None]
        self.assertFalse(self.ctl.renumber_resume())

    def test_stale_card_nothing_renamed(self):
        def edit(p):
            p.compact()
            self.be.delete(["09"])                                   # changed behind the dialog's back
            return True
        self.view.plan_edit = edit
        self.ctl.renumber()
        self.assertEqual(self.renames(), [])
        self.assertIn("09", self.view.errors[-1])
        self.assertEqual(self.ctl.unfinished_renumber(), [])          # a refused plan is not a run to resume

    def test_netgd_mgr_folder_is_fixed(self):
        self.be._files["05/NETGD-MGR.TAG"] = 0
        orig = self.be._is_protected
        self.be._is_protected = lambda p: p.endswith("NETGD-MGR.TAG") or orig(p)
        self.ctl.refresh_sd()

        def edit(p):
            self.assertTrue(p.folder("05").fixed)
            p.compact()
            return True
        self.view.plan_edit = edit
        self.ctl.renumber()
        self.assertEqual(self.names(), ["01", "02", "03", "04", "05"])
        rows = {r.name: r for r in self.view.tree.rows}
        self.assertEqual(rows["05"].title, "SAMPLE B")              # stayed
        self.assertEqual(rows["04"].title, "SAMPLE C")              # 09 -> 04

    def _stop_in_phase_2(self):
        orig = self.be.rename
        n = [0]

        def flaky(path, new):
            n[0] += 1
            if n[0] == 3:
                raise b.ProtectedError(path, path=path)
            return orig(path, new)
        self.be.rename = flaky
        self.view.plan_edit = lambda p: p.compact() and True
        self.ctl.renumber()
        self.be.rename = orig

    def test_resume_on_another_card_needs_ok(self):
        self._stop_in_phase_2()
        self.be.total = 64 * 10 ** 9                               # "another card": other capacity
        self.be._files["OTHER.TXT"] = 1
        self.be.delete(["02"])                                     # an entry outside the run is gone
        before = list(self.renames())
        self.view.choices = ["forward"]
        self.view.confirms = [False]                               # the warning: No
        self.ctl.renumber()
        warn = [x for x in self.view.log if x[0] == "confirm"][-1][2]
        self.assertIn(i18n.tr("rn.mismatch.head"), warn)
        self.assertIn("02", warn)
        self.assertEqual(self.renames(), before)                   # nothing renamed
        self.assertEqual(len(self.ctl.unfinished_renumber()), 1)
        self.view.choices = ["forward"]
        self.view.confirms = [True]                                # explicit OK: goes on
        self.ctl.renumber()
        self.assertEqual(self.ctl.unfinished_renumber(), [])

    def test_resume_dialog_shows_the_card(self):
        self._stop_in_phase_2()
        self.view.choices = [None]
        self.ctl.renumber()
        text = [x for x in self.view.log if x[0] == "choose"][-1][2]
        self.assertIn("192.168.10.2", text)
        self.assertIn(m.fmt_size(self.be.total), text)

    def test_same_card_resumes_without_warning(self):
        self._stop_in_phase_2()
        n_confirms = len([x for x in self.view.log if x[0] == "confirm"])
        self.view.choices = ["undo"]
        self.ctl.renumber()
        self.assertEqual(len([x for x in self.view.log if x[0] == "confirm"]), n_confirms)
        self.assertEqual(self.names(), ["01", "02", "03", "05", "09"])

    def test_forget_confirm_names_temporary_folders(self):
        self._stop_in_phase_2()
        self.view.choices = ["forget"]
        self.view.confirms = [False]
        self.assertFalse(self.ctl.renumber())
        text = [x for x in self.view.log if x[0] == "confirm"][-1][2]
        self.assertIn("NGRN-05", text)
        self.assertIn("NGRN-09", text)
        self.assertIn("GDmenu", text)
        self.assertEqual(len(self.ctl.unfinished_renumber()), 1)  # declined: kept

    def test_unsaved_journal_reported(self):
        from netgd import renumber as rn
        real = rn.Journal.save
        calls = [0]

        def flaky(j):
            calls[0] += 1
            if calls[0] == 4:
                raise OSError("disk full")
            real(j)
        rn.Journal.save = flaky
        try:
            self.view.plan_edit = lambda p: p.compact() and True
            self.ctl.renumber()
        finally:
            rn.Journal.save = real
        self.assertIn(i18n.tr("rn.state.unsaved"), self.view.errors[-1])
        self.assertIn(i18n.tr("rn.state", new=0, tmp=2, old=0), self.view.errors[-1])

    def test_duplicate_made_behind_the_tree_refused(self):
        def edit(p):
            p.compact()
            self.be.mkdir("004")                                   # 4 made meanwhile (empty): duplicate of the new 04
            return True
        self.view.plan_edit = edit
        self.ctl.renumber()
        self.assertEqual(self.renames(), [])
        self.assertIn("004", self.view.errors[-1])
        self.assertEqual(self.ctl.unfinished_renumber(), [])

    def test_texts_in_both_languages(self):
        for key in [k for k in i18n.JA if k.startswith("rn.")]:
            self.assertIn(key, i18n.EN)
