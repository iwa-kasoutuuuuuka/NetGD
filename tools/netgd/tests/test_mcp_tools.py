"""Tests of the NetGD MCP tools (netgd/mcp/tools.py) against an in-memory Backend: the safety rules (dry-run,
confirm + expect, PC roots, guard), jobs and the A-button wait.  No MCP SDK and no network needed.
Run (in tools/netgd):  py -3 -m unittest discover -s tests -p "test_mcp*.py" -v"""

import os
import shutil
import sys
import tempfile
import threading
import time
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

from netgd.mcp.backend import Backend, BackendError  # noqa: E402
from netgd.mcp.paths import PcRoots, norm_sd  # noqa: E402
from netgd.mcp.tools import NetgdTools, ToolError  # noqa: E402

VMU_BYTES = 128 * 1024


def _crc(b):
    return "%08x" % (zlib.crc32(b) & 0xFFFFFFFF)


class MemBackend(object):
    """Just enough of netgd-mgr: an SD tree, one VMU per slot as (image, files), and an A-button switch."""

    def __init__(self):
        self.sd = {"/": {"type": "dir"}}
        for p in ("/01", "/02", "/03"):
            self.sd[p] = {"type": "dir"}
        self.sd["/01/GDMENU.CDI"] = {"type": "file", "data": b"menu"}
        self.sd["/02/disc.gdi"] = {"type": "file", "data": b"gdi"}
        self.sd["/02/track01.bin"] = {"type": "file", "data": b"x" * 2352}
        self.sd["/GDEMU.INI"] = {"type": "file", "data": b"open_time = 150\n"}
        self.sd["/NETGD.BIT"] = {"type": "file", "data": b"bit"}
        self.guard_info = {"protected": ["/", "/NETGD.BIT", "/NETGD.OGF", "/01", "/03"],
                           "readonly": ["/GDEMU.INI", "/GDEMU.CFG"], "mounted": "/03", "self": None}
        self.vmu = {"A1": bytearray(b"\x11" * VMU_BYTES)}
        self.vmu_files = {"A1": {"SONICADV_INT": b"s" * 1024}}
        self.hold = threading.Event()   # sd_send_image finishes only once this is set
        self.hold.set()
        self.approve = "auto"   # "auto" | "deny" | threading.Event to wait on
        self.calls = []

    # connection
    def status(self):
        return {"connected": True, "host": "fake", "app": "netgd-mgr", "session": {"state": "idle"}}

    def start(self, host=None, timeout_s=60.0):
        return self.status()

    def session_end(self, abort=False):
        return {"session": {"state": "ended"}, "reset_required": True}

    def guard(self):
        return self.guard_info

    # SD
    def _children(self, path):
        pre = path.rstrip("/") + "/"
        return [p for p in self.sd if p != path and p.startswith(pre) and "/" not in p[len(pre):]]

    def sd_list(self, path):
        if path not in self.sd:
            raise BackendError("not_found", path)
        out = []
        for p in sorted(self._children(path)):
            e = self.sd[p]
            out.append({"name": p.rsplit("/", 1)[1], "path": p, "type": e["type"],
                        "size": len(e.get("data", b""))})
        return out

    def sd_stat(self, path):
        e = self.sd.get(path)
        if e is None:
            return None
        return {"path": path, "type": e["type"], "size": len(e.get("data", b""))}

    def sd_statfs(self, exact=False):
        return {"fs": "FAT32", "free_bytes": 10 ** 9, "total_bytes": 2 * 10 ** 9}

    def sd_mkdir(self, path, parents=False):
        self.sd[path] = {"type": "dir"}
        return {"path": path}

    def _approval(self, on_approval, op):
        if self.approve == "auto":
            return
        if on_approval:
            on_approval({"pending": "approval", "approval": "a1", "op": op, "prompt": op, "expires_s": 60})
        if self.approve == "deny":
            raise BackendError("denied", "B was pressed")
        if not self.approve.wait(10):
            raise BackendError("expired", "no answer")

    def sd_rename(self, src, dst, force=False, on_approval=None):
        self.calls.append(("rename", src, dst))
        for p in sorted([p for p in self.sd if p == src or p.startswith(src + "/")]):
            self.sd[dst + p[len(src):]] = self.sd.pop(p)
        return {"from": src, "to": dst}

    def sd_delete(self, path, recursive=False, force=False, on_approval=None):
        victims = [p for p in self.sd if p == path or p.startswith(path + "/")]
        if len(victims) > 65:
            self._approval(on_approval, "sd.delete")
        self.calls.append(("delete", path, recursive))
        for p in victims:
            del self.sd[p]
        return {"path": path, "deleted": {"files": len(victims)}}

    def sd_get(self, path, local_path, progress=None):
        data = self.sd[path]["data"]
        with open(local_path, "wb") as f:
            f.write(data)
        if progress:
            progress(len(data), len(data))
        return {"path": path, "local_path": local_path, "bytes": len(data)}

    def sd_put(self, local_path, path, overwrite=False, force=False, progress=None, on_approval=None):
        if force:
            self._approval(on_approval, "sd.put")
        with open(local_path, "rb") as f:
            data = f.read()
        self.calls.append(("put", path))
        self.sd[path] = {"type": "file", "data": data}
        if progress:
            progress(len(data), len(data))
        return {"path": path, "size": len(data), "complete": True}

    def sd_send_image(self, image_path, slot="auto", name=None, mode="resume", progress=None):
        folder = "/%02d" % (4 if slot == "auto" else slot)
        total = 4 * 1024 * 1024
        for done in range(0, total + 1, 1024 * 1024):
            if progress:
                progress(done, total, "track01.bin")
            time.sleep(0.02)
        self.hold.wait(10)
        self.sd[folder] = {"type": "dir"}
        self.sd[folder + "/disc.gdi"] = {"type": "file", "data": b"gdi"}
        return {"folder": folder, "files": 1, "bytes": total}

    def sd_verify(self, path, crc32=None, progress=None):
        data = self.sd[path]["data"]
        got = "%08X" % (zlib.crc32(data) & 0xFFFFFFFF)
        return {"path": path, "crc32": got, "ok": None if crc32 is None else got == crc32}

    # VMU
    def vmu_slots(self):
        return [{"slot": "a1", "present": True, "etag": _crc(self.vmu["A1"]), "free": 190}] + \
               [{"slot": s, "present": False} for s in ("a2", "b1")]

    def vmu_list(self, slot):
        if slot not in self.vmu:
            raise BackendError("no_vmu", slot)
        files = [{"name": n, "blocks": len(d) // 512} for n, d in self.vmu_files[slot].items()]
        return {"slot": slot.lower(), "etag": _crc(self.vmu[slot]), "free": 190, "files": files}

    def vmu_image(self, slot):
        return bytes(self.vmu[slot])

    def vmu_file(self, slot, name, fmt="dci"):
        return self.vmu_files[slot][name]

    def _vmu_change(self, slot, etag, on_approval, op):
        self._approval(on_approval, op)
        if etag != _crc(self.vmu[slot]):
            raise BackendError("etag_mismatch", "VMU changed", etag=_crc(self.vmu[slot]))

    def vmu_put_image(self, slot, data, etag, on_approval=None):
        self._vmu_change(slot, etag, on_approval, "vmu.put_image")
        self.vmu[slot] = bytearray(data)
        return {"slot": slot, "etag": _crc(data)}

    def vmu_put_file(self, slot, name, data, etag, fmt="dci", overwrite=False, on_approval=None):
        self._vmu_change(slot, etag, on_approval, "vmu.put_file")
        self.vmu_files[slot][name] = data
        self.vmu[slot][0] ^= 0xFF
        return {"slot": slot, "etag": _crc(self.vmu[slot]), "name": name}

    def vmu_delete(self, slot, name, etag, on_approval=None):
        self._vmu_change(slot, etag, on_approval, "vmu.delete")
        del self.vmu_files[slot][name]
        self.vmu[slot][1] ^= 0xFF
        return {"slot": slot, "etag": _crc(self.vmu[slot]), "name": name}


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="netgd-mcp-")
        self.root = os.path.join(self.tmp, "root")
        os.makedirs(self.root)
        self.outside = os.path.join(self.tmp, "outside")
        os.makedirs(self.outside)
        self.b = MemBackend()
        self.t = NetgdTools(self.b, PcRoots([self.root]), approval_wait_s=1.0, tick_s=0.05)
        self.t.busy_wait_s = 0.2

    def tearDown(self):
        self.b.hold.set()
        if isinstance(self.b.approve, threading.Event):
            self.b.approve.set()
        for j in self.t.jobs.all():
            j.wait(5)
        shutil.rmtree(self.tmp, ignore_errors=True)

    def pc(self, name, data=None):
        p = os.path.join(self.root, name)
        if data is not None:
            with open(p, "wb") as f:
                f.write(data)
        return p

    def assertCode(self, code, fn, *a, **kw):
        with self.assertRaises(ToolError) as cm:
            fn(*a, **kw)
        self.assertEqual(cm.exception.code, code, str(cm.exception))
        return cm.exception


class TestProtocol(unittest.TestCase):
    def test_mem_backend_matches_protocol(self):
        self.assertIsInstance(MemBackend(), Backend)

    def test_core_adapter_matches_protocol(self):
        from netgd.mcp.core_adapter import CoreBackend
        self.assertIsInstance(CoreBackend(host="127.0.0.1", port=9), Backend)

    def test_norm_sd(self):
        self.assertEqual(norm_sd("02\\disc.gdi"), "/02/disc.gdi")
        self.assertEqual(norm_sd("sd:/02//x/"), "/02/x")
        self.assertEqual(norm_sd("/"), "/")
        for bad in ("/a/../b", "/a?b", "/日本"):
            with self.assertRaises(Exception):
                norm_sd(bad)


class TestPcRoots(Base):
    def test_no_roots_refuses(self):
        t = NetgdTools(self.b, PcRoots([]))
        self.assertCode("outside_roots", t.vmu_backup, "A1", self.pc("a.bin"))

    def test_outside_and_relative(self):
        self.assertCode("outside_roots", self.t.sd_get, "/02/disc.gdi", os.path.join(self.outside, "x"))
        self.assertCode("outside_roots", self.t.sd_get, "/02/disc.gdi", "x.bin")
        self.assertCode("outside_roots", self.t.sd_get, "/02/disc.gdi", os.path.join(self.root, "..", "outside", "x"))

    def test_env_separator(self):
        r = PcRoots.from_env({"NETGD_MCP_ROOTS": os.pathsep.join([self.root, "", self.outside])})
        self.assertEqual(len(r.roots), 2)

    def test_link_out_of_root(self):
        """a symlink (or, on Windows without the symlink right, a junction) inside a root that points outside"""
        link = os.path.join(self.root, "link")
        try:
            os.symlink(self.outside, link, target_is_directory=True)
        except (OSError, NotImplementedError, AttributeError):
            if os.name != "nt":
                self.skipTest("cannot create symlinks here")
            import subprocess
            subprocess.run(["cmd", "/c", "mklink", "/J", link, self.outside], capture_output=True)
            if not os.path.isdir(link):
                self.skipTest("cannot create a junction here")
        self.assertCode("outside_roots", self.t.sd_get, "/02/disc.gdi", os.path.join(link, "x.bin"))

    def test_get_no_overwrite(self):
        dst = self.pc("disc.gdi", b"old")
        self.assertCode("exists", self.t.sd_get, "/02/disc.gdi", dst)
        r = self.t.sd_get("/02/disc.gdi", dst, overwrite=True)
        self.assertEqual(r["status"], "done")
        with open(dst, "rb") as f:
            self.assertEqual(f.read(), b"gdi")


class TestSd(Base):
    def test_list_stat(self):
        names = [e["name"] for e in self.t.sd_list("/")["entries"]]
        self.assertIn("02", names)
        self.assertFalse(self.t.sd_stat("/nope")["exists"])
        self.assertTrue(self.t.sd_stat("02")["exists"])

    def test_guard_refused_before_sending(self):
        self.assertCode("protected", self.t.sd_mkdir, "/01/x")
        self.assertCode("protected", self.t.sd_delete, "/NETGD.BIT")
        self.assertCode("protected", self.t.sd_delete, "/03/anything")        # mounted
        self.assertCode("protected", self.t.sd_delete, "/")
        self.assertCode("readonly", self.t.sd_put, self.pc("g.ini", b"x"), "/GDEMU.INI", overwrite=True)
        self.assertCode("bad_path", self.t.sd_put, self.pc("g.ini", b"x"), "/02/~NGTMP.$$$")
        self.assertEqual(self.b.calls, [])

    def test_delete_dry_run_then_confirm(self):
        r = self.t.sd_delete("/02", recursive=True)
        self.assertTrue(r["dry_run"])
        self.assertEqual(r["will_delete"], ["/02", "/02/disc.gdi", "/02/track01.bin"])
        self.assertIn("/02", self.b.sd)
        self.assertCode("expect_required", self.t.sd_delete, "/02", recursive=True, confirm=True)
        self.assertCode("expect_mismatch", self.t.sd_delete, "/02", recursive=True, confirm=True,
                        expect=["/02", "/02/disc.gdi"])
        self.assertIn("/02", self.b.sd)
        d = self.t.sd_delete("/02", recursive=True, confirm=True, expect=r["expect"])
        self.assertEqual(d["status"], "done")
        self.assertNotIn("/02/disc.gdi", self.b.sd)

    def test_delete_changed_since_preview(self):
        r = self.t.sd_delete("/02", recursive=True)
        self.b.sd["/02/new.bin"] = {"type": "file", "data": b"n"}
        e = self.assertCode("expect_mismatch", self.t.sd_delete, "/02", recursive=True, confirm=True,
                            expect=r["expect"])
        self.assertIn("/02/new.bin", e.detail["actual"])
        self.assertIn("/02/disc.gdi", self.b.sd)

    def test_delete_needs_recursive(self):
        self.assertCode("not_empty", self.t.sd_delete, "/02")

    def test_delete_many_waits_for_a(self):
        for i in range(70):
            self.b.sd["/02/f%02d.bin" % i] = {"type": "file", "data": b""}
        r = self.t.sd_delete("/02", recursive=True)
        self.assertIn("approval", r)
        self.b.approve = threading.Event()
        d = self.t.sd_delete("/02", recursive=True, confirm=True, expect=r["expect"])
        self.assertEqual(d["status"], "pending_approval")
        self.assertCode("busy", self.t.sd_list, "/")
        self.b.approve.set()
        d = self.t.vmu_event_status(d["event_id"], wait_s=1)
        self.assertEqual(d["status"], "done")
        self.assertNotIn("/02", self.b.sd)

    def test_rename(self):
        self.b.sd["/05"] = {"type": "dir"}
        self.assertCode("exists", self.t.sd_rename, "/02", "/05")
        self.assertCode("protected", self.t.sd_rename, "/02", "/03")     # mounted
        del self.b.sd["/05"]
        r = self.t.sd_rename("/02", "/05")
        self.assertTrue(r["dry_run"])
        self.assertCode("expect_mismatch", self.t.sd_rename, "/02", "/05", confirm=True, expect=["/02", "/06"])
        r = self.t.sd_rename("/02", "/05", confirm=True, expect=r["expect"])
        self.assertEqual(r["status"], "done")
        self.assertIn("/05/disc.gdi", self.b.sd)

    def test_put(self):
        src = self.pc("save.bin", b"hello")
        r = self.t.sd_put(src, "/02/save.bin")
        self.assertEqual((r["dry_run"], r["overwrites"], r["expect"]), (True, False, ["/02/save.bin"]))
        self.assertNotIn("/02/save.bin", self.b.sd)
        r = self.t.sd_put(src, "/02/save.bin", confirm=True, expect=r["expect"])
        self.assertEqual(r["status"], "done")
        self.assertEqual(self.b.sd["/02/save.bin"]["data"], b"hello")
        self.assertCode("exists", self.t.sd_put, src, "/02/save.bin")
        self.assertCode("not_found", self.t.sd_put, src, "/09/save.bin")

    def test_put_gdemu_ini_force(self):
        src = self.pc("GDEMU.INI", b"open_time = 100\n")
        r = self.t.sd_put(src, "/GDEMU.INI", overwrite=True, force=True)
        self.assertIn("approval", r)
        self.b.approve = "deny"
        self.assertCode("denied", self.t.sd_put, src, "/GDEMU.INI", overwrite=True, force=True, confirm=True,
                        expect=["/GDEMU.INI"])

    def test_verify_against_pc_file(self):
        src = self.pc("disc.gdi", b"gdi")
        self.assertTrue(self.t.sd_verify("/02/disc.gdi", src)["result"]["ok"])
        src2 = self.pc("other", b"zzz")
        self.assertFalse(self.t.sd_verify("/02/disc.gdi", src2)["result"]["ok"])

    def test_send_image_job_and_progress(self):
        img = self.pc("game.gdi", b"1 1 0 4 2352 track01.bin 0\n")
        ticks = []
        self.b.hold.clear()
        r = self.t.sd_send_image(img, wait_s=0.05, tick=lambda j: ticks.append(j.done_bytes))
        self.assertEqual(r["status"], "running")
        self.assertCode("busy", self.t.sd_statfs)
        st = self.t.netgd_status()
        self.assertTrue(st["busy"])
        self.b.hold.set()
        r = self.t.job_status(r["job_id"], wait_s=5, tick=lambda j: ticks.append(j.done_bytes))
        self.assertEqual(r["status"], "done")
        self.assertEqual(r["result"]["folder"], "/04")
        self.assertEqual(ticks[-1], 4 * 1024 * 1024)
        self.assertCode("bad_param", self.t.sd_send_image, self.pc("x.iso", b"x"))

    def test_send_image_overwrite_is_destructive(self):
        img = self.pc("game.cdi", b"cdi")
        self.assertCode("bad_param", self.t.sd_send_image, img, mode="overwrite")
        self.assertCode("protected", self.t.sd_send_image, img, slot=1, mode="overwrite")
        r = self.t.sd_send_image(img, slot=2, mode="overwrite")
        self.assertTrue(r["dry_run"])
        self.assertEqual(r["expect"], ["/02"])
        r = self.t.sd_send_image(img, slot=2, mode="overwrite", confirm=True, expect=["/02"], wait_s=5)
        self.assertEqual(r["status"], "done")

    def test_status_and_session_end(self):
        st = self.t.netgd_status()
        self.assertTrue(st["connected"])
        self.assertEqual(st["pc_roots"], PcRoots([self.root]).roots)
        self.assertTrue(self.t.session_end()["reset_required"])


class TestVmu(Base):
    def test_slots_and_list(self):
        self.assertEqual(self.t.vmu_slots()["slots"][0]["slot"], "A1")
        lst = self.t.vmu_list("a1")
        self.assertEqual(lst["slot"], "A1")
        self.assertEqual(lst["etag"], _crc(self.b.vmu["A1"]))
        self.assertCode("bad_param", self.t.vmu_list, "E1")

    def test_backup_and_pull(self):
        r = self.t.vmu_backup("A1", self.pc("a1.bin"))
        self.assertEqual(r["bytes"], VMU_BYTES)
        r = self.t.vmu_pull_file("A1", "SONICADV_INT", self.pc("s.dci"))
        self.assertEqual(r["bytes"], 1024)
        self.assertCode("not_found", self.t.vmu_pull_file, "A1", "NOPE", self.pc("n.dci"))

    def test_delete_dry_run_confirm_backup(self):
        r = self.t.vmu_delete_file("A1", "SONICADV_INT")
        self.assertTrue(r["dry_run"])
        self.assertIn("SONICADV_INT", self.b.vmu_files["A1"])
        self.assertCode("etag_mismatch", self.t.vmu_delete_file, "A1", "SONICADV_INT", confirm=True,
                        expect="deadbeef")
        d = self.t.vmu_delete_file("A1", "SONICADV_INT", confirm=True, expect=r["expect"])
        self.assertEqual(d["status"], "done")
        self.assertNotIn("SONICADV_INT", self.b.vmu_files["A1"])
        backups = os.listdir(os.path.join(self.root, "netgd-vmu-backup"))
        self.assertEqual(len(backups), 1)
        self.assertTrue(backups[0].startswith("A1-") and backups[0].endswith(r["expect"] + ".bin"))

    def test_pending_approval_then_done(self):
        self.b.approve = threading.Event()
        img = self.pc("new.bin", b"\x22" * VMU_BYTES)
        r = self.t.vmu_restore("A1", img)
        self.assertEqual(r["expect"], _crc(self.b.vmu["A1"]))
        t0 = time.monotonic()
        p = self.t.vmu_restore("A1", img, confirm=True, expect=r["expect"])
        self.assertGreaterEqual(time.monotonic() - t0, 0.9)          # waited approval_wait_s
        self.assertEqual(p["status"], "pending_approval")
        self.assertEqual(p["approval"]["op"], "vmu.put_image")
        self.assertEqual(self.t.vmu_event_status(p["event_id"])["status"], "pending_approval")
        self.b.approve.set()
        d = self.t.vmu_event_status(p["event_id"], wait_s=1)
        self.assertEqual(d["status"], "done")
        self.assertEqual(bytes(self.b.vmu["A1"]), b"\x22" * VMU_BYTES)

    def test_denied(self):
        self.b.approve = "deny"
        r = self.t.vmu_delete_file("A1", "SONICADV_INT")
        self.assertCode("denied", self.t.vmu_delete_file, "A1", "SONICADV_INT", confirm=True, expect=r["expect"])
        self.assertIn("SONICADV_INT", self.b.vmu_files["A1"])

    def test_push_file(self):
        dci = bytearray(32 + 1024)
        dci[0] = 0x33
        dci[4:16] = b"MYSAVE\0\0\0\0\0\0"
        src = self.pc("mysave.dci", bytes(dci))
        r = self.t.vmu_push_file("A1", src)
        self.assertEqual((r["name"], r["blocks"], r["fmt"]), ("MYSAVE", 2, "dci"))
        d = self.t.vmu_push_file("A1", src, confirm=True, expect=r["expect"])
        self.assertEqual(d["status"], "done")
        self.assertIn("MYSAVE", self.b.vmu_files["A1"])
        self.assertCode("exists", self.t.vmu_push_file, "A1", src)
        self.assertCode("bad_param", self.t.vmu_push_file, "A1", self.pc("odd.bin", b"123"), name="X")
        self.assertCode("bad_name", self.t.vmu_push_file, "A1", self.pc("r.bin", b"\0" * 512),
                        name="日本語")

    def test_restore_size_checked(self):
        self.assertCode("bad_param", self.t.vmu_restore, "A1", self.pc("short.bin", b"\0" * 100))


if __name__ == "__main__":
    unittest.main()
