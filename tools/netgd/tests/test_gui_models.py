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
        self.assertEqual(r02.title, "CRAZY TAXI")
        self.assertFalse(r02.locked)
        self.assertTrue(r02.size_text.endswith("GiB"))
        self.assertIn("空き", t.free_text)
        self.assertEqual([r.name for r in t.game_folders()], ["01", "02", "03"])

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
        self.assertEqual([r.name for r in a1.rows], ["CRAZYTAXI", "SOULCALIB", "CHAOGARDEN"])
        self.assertEqual(a1.rows[2].protect, i18n.tr("yes"))
        self.assertFalse(a1.can_delete("CHAOGARDEN"))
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
