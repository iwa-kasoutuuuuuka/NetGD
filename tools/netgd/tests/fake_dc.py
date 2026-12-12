"""Fake netgd-mgr: a pure-Python HTTP server implementing docs/design/netgd-manager.md over an in-memory FAT-like
tree and fake VMUs.  The reference implementation of the API for tests (PC core, MCP, GUI).

    dc = FakeDC(mode="dcload", mounted="/05").start()
    client = NetgdClient(dc.host, dc.port)
    ...
    dc.stop()

Test hooks (all thread-safe):
  approval policy:  dc.approval = "approve" | "deny" | "manual" (then dc.press_a() / dc.press_b()); dc.allow_all
  session:          dc.lose_arm(reason), dc.lose_arm_after_bytes = N (image data), dc.fw_sdw = False
  wire faults:      dc.corrupt_puts = N (flip a byte of the next N PUT bodies), dc.drop_responses = N (do the work but
                    close without answering the next N requests), dc.fragmented = True,
                    dc.cut_puts_after = N (read N more PUT bodies, then close at the next one without doing it),
                    dc.swallow_answers = N (do the next N requests, answer none of them, keep the connection)
  keep-alive (R238): dc.keep_alive = True keeps connections open (pipelined requests are read and answered in order,
                    as netgd-mgr does) and says limits.keep_alive; dc.put_inflight = N adds limits.put_inflight
  card:             dc.add_file(path, data), dc.read(path), dc.exists(path), dc.corrupt(path)
  VMU:              dc.vmus[slot] (bytearray or None), dc.vmu_add(slot, name, data, protected=False)
  log:              dc.requests: [(method, path)]
Run alone:  py -3 tests/fake_dc.py [port]   (serves on 127.0.0.1; Ctrl+C stops)
"""

import json
import os
import re
import struct
import sys
import threading
import time
import traceback
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlsplit

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
for p in (ROOT, os.path.join(os.path.dirname(ROOT), "netgd-send")):
    if p not in sys.path:
        sys.path.insert(0, p)

from netgd import paths, vmufs  # noqa: E402
from netgd_send.manifest import ManifestError, parse_manifest  # noqa: E402

CHUNK = 16384
MAX_RANGE = 1 << 20
MIB = 1024 * 1024
LIMITS = {"chunk_bytes": CHUNK, "max_range_bytes": MAX_RANGE, "default_range_bytes": 262144, "put_range_bytes": 16384,
          "max_path_bytes": paths.MAX_PATH_BYTES, "max_name_bytes": paths.MAX_NAME_BYTES, "ls_page": 512,
          "delete_confirm_files": paths.DELETE_CONFIRM_FILES, "approval_timeout_s": 60, "events_timeout_s": 30,
          "arm_timeout_s": 600, "keepalive_s": 30, "ckp_bytes": 8 * MIB, "space_margin_bytes": 16 * MIB}
ACTIVE = ("transfer", "pulling", "written", "verifying")


def crc32(b, v=0):
    return zlib.crc32(b, v) & 0xFFFFFFFF


def hx(v):
    return "%08X" % v


class ApiError(Exception):
    def __init__(self, status, code, message, **extra):
        Exception.__init__(self, message)
        self.status, self.code, self.extra = status, code, extra

    def body(self):
        d = {"error": self.code, "message": str(self)}
        d.update(self.extra)
        return d


class Node(object):
    __slots__ = ("name", "dir", "data", "kids", "mtime")

    def __init__(self, name, is_dir, data=b""):
        self.name, self.dir = name, is_dir
        self.data = None if is_dir else bytearray(data)
        self.kids = {} if is_dir else None
        self.mtime = time.time()

    def child(self, name):
        return self.kids.get(name.lower()) if self.dir else None

    def add(self, node):
        self.kids[node.name.lower()] = node
        return node

    def count(self):
        """(files, dirs) inside, not counting self"""
        f = d = 0
        for k in self.kids.values():
            if k.dir:
                a, b = k.count()
                f, d = f + a, d + b + 1
            else:
                f += 1
        return f, d


def ckp_pack(state, mf_crc, files_done, offset, crc):
    b = struct.pack("<4sHHIHHQI", b"NGCK", 1, state, mf_crc, files_done, 0, offset, crc).ljust(508, b"\0")
    return b + struct.pack("<I", crc32(b))


def ckp_unpack(b):
    if len(b) != 512 or b[:4] != b"NGCK" or struct.unpack("<I", b[508:])[0] != crc32(bytes(b[:508])):
        return None
    _m, _v, state, mf, done, _r, off, crc = struct.unpack("<4sHHIHHQI", bytes(b[:28]))
    return {"state": state, "mf_crc": mf, "files_done": done, "offset": off, "crc": crc}


def iso(t):
    return time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(t))


class ImageJob(object):
    kind = "image"

    def __init__(self, jid, folder, m, text, sources):
        self.id, self.folder, self.m, self.text = jid, folder, m, text
        self.mf_crc = crc32(text.encode("utf-8"))
        self.files = [{"index": i, "name": f.name, "size": f.size, "crc": f.crc, "src": "http" if s == "http" else "pc",
                       "path": None if s == "http" else s[3:], "have": 0, "done": False, "contiguous": True}
                      for i, (f, s) in enumerate(zip(m.files, sources))]
        self.nodes = {}
        self.next = 0
        self.cur_crc = 0
        self.state = "transfer"
        self.error = self.result = None
        self.resumed = self.fragmented = False
        self.cancel = False

    def json(self):
        done = sum(f["have"] for f in self.files)
        return {"job": self.id, "kind": "image", "state": self.state, "folder": self.folder, "resumed": self.resumed,
                "fragmented": self.fragmented, "next": self.next if self.next < len(self.files) else None,
                "files": [{"index": f["index"], "name": f["name"], "size": f["size"], "crc32": hx(f["crc"]),
                           "src": f["src"], "have": f["have"], "done": f["done"], "contiguous": f["contiguous"]}
                          for f in self.files],
                "progress": {"done": done, "total": sum(f["size"] for f in self.files)},
                "error": self.error, "result": self.result}


class VerifyJob(object):
    kind = "verify"

    def __init__(self, jid, path):
        self.id, self.path = jid, path
        self.state, self.error, self.result, self.cancel = "running", None, None, False
        self.done = self.total = 0

    def json(self):
        return {"job": self.id, "kind": "verify", "state": self.state, "progress": {"done": self.done, "total": self.total},
                "error": self.error, "result": self.result}


class FakeDC(object):
    def __init__(self, mode="standalone", total_bytes=256 * MIB, cluster=4096, mounted=None, self_folder=None,
                 ckp_bytes=8 * MIB, space_margin=MIB, approval="approve", approval_delay=0.02, pc_root=None,
                 vmus=("a1",), clock=time.monotonic, pc_sources=None, image_types=("gdi", "cdi", "cue")):
        self.mode, self.total_bytes, self.cluster = mode, total_bytes, cluster
        # /api/info pc_sources: None = the field is left out (an older DC build)
        self.pc_sources = pc_sources
        # /api/info image_types (LOG R230): None = left out, as a netgd-mgr before R230: gdi/cdi image jobs only, and a
        # folder with a .cue is class "other"
        self.image_types = image_types
        self.mounted, self.self_folder = mounted, self_folder
        self.ckp_bytes, self.space_margin = ckp_bytes, space_margin
        self.approval, self.approval_delay, self.allow_all = approval, approval_delay, False
        self.pc_root = pc_root or (os.path.splitdrive(os.getcwd())[0] + os.sep)
        self.clock = clock
        self.lock = threading.RLock()
        self.cond = threading.Condition(self.lock)
        self.root = Node("", True)
        self.root.add(Node("01", True)).add(Node("1ST_READ.BIN", False, b"menu"))
        self.root.add(Node("NETGD.BIT", False, b"bitstream"))
        self.root.add(Node("GDEMU.INI", False, b"open_time = 150\n"))
        self.state, self.lost_reason, self.armed_at = "idle", None, None
        self.writes, self.reset_required, self.fw_sdw = 0, False, True
        self.upload = None
        self.jobs, self.job_seq = {}, 0
        self.approvals, self.appr_seq, self.waiting = {}, 0, None
        self.events, self.seq = [], 0
        self.corrupt_puts = self.drop_responses = 0
        self.cut_puts_after = None
        self.cut_every_put = False
        self.swallow_answers = 0
        self.keep_alive, self.put_inflight = False, None
        self.fragmented = False
        self.lose_arm_after_bytes = None
        self._img_bytes = 0
        self.requests = []
        self.vmus = dict((s, None) for s in vmufs.SLOTS)
        for s in vmus:
            self.vmus[s] = vmufs.blank()
        self.server = None

    # ------------------------------------------------------------ server

    def start(self, port=0):
        self.server = ThreadingHTTPServer(("127.0.0.1", port), _Handler)
        self.server.daemon_threads = True
        self.server.dc = self
        self.host, self.port = self.server.server_address[:2]
        threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True).start()
        return self

    def stop(self):
        if self.server:
            self.server.shutdown()
            self.server.server_close()
            self.server = None

    # ------------------------------------------------------------ test helpers

    def _mk(self, path, is_dir):
        parent = self.root
        parts = [p for p in path.split("/") if p]
        for p in parts[:-1]:
            parent = parent.child(p) or parent.add(Node(p, True))
        n = parent.child(parts[-1])
        if n is None:
            n = parent.add(Node(parts[-1], is_dir))
        return n

    def add_file(self, path, data=b""):
        with self.lock:
            n = self._mk(paths.norm_path(path), False)
            n.data = bytearray(data)
            return n

    def add_dir(self, path):
        with self.lock:
            return self._mk(paths.norm_path(path), True)

    def node(self, path):
        n = self.root
        for p in [x for x in path.split("/") if x]:
            n = n.child(p) if n and n.dir else None
            if n is None:
                return None
        return n

    def exists(self, path):
        with self.lock:
            return self.node(path) is not None

    def read(self, path):
        with self.lock:
            n = self.node(path)
            return None if n is None or n.dir else bytes(n.data)

    def corrupt(self, path, at=0):
        with self.lock:
            n = self.node(path)
            n.data[at] ^= 0xFF

    def vmu_add(self, slot, name, data, protected=False, game=False):
        with self.lock:
            vmufs.write_file(self.vmus[slot], name, data, vmufs.TYPE_GAME if game else vmufs.TYPE_DATA, protected)

    def lose_arm(self, reason="timeout"):
        with self.lock:
            if self.state != "armed":
                return
            self.state, self.lost_reason = "lost", reason
            self._drop_upload(keep_tmp=True)
            for j in self.jobs.values():
                if j.kind == "image" and j.state in ACTIVE:
                    j.cancel = True
                    j.state, j.error = "stopped", {"error": "rearm_needed", "message": "ARM lost (%s)" % reason}
            self._event(type="session", state="lost", reason=reason)

    def press_a(self):
        self._resolve(self.waiting, True)

    def press_b(self):
        self._resolve(self.waiting, False)

    # ------------------------------------------------------------ plumbing

    def _event(self, **kw):
        with self.cond:
            self.seq += 1
            kw["seq"] = self.seq
            self.events.append(kw)
            del self.events[:-64]
            self.cond.notify_all()

    def _used(self, n=None):
        n = n or self.root
        tot = 0
        for k in n.kids.values():
            tot += self.cluster + self._used(k) if k.dir else -(-len(k.data) // self.cluster) * self.cluster
        return tot

    def _free(self):
        return max(0, self.total_bytes - self._used())

    def _session(self):
        armed = self.state == "armed" and self.armed_at is not None
        age = int(self.clock() - self.armed_at) if armed else 0
        return {"state": self.state, "timeout_s": 600, "armed_for_s": age, "left_s": 600 if armed else 0,
                "writes": self.writes, "reset_required": self.reset_required, "lost_reason": self.lost_reason}

    def _statfs(self):
        return {"fs": "FAT32", "free_bytes": self._free(), "total_bytes": self.total_bytes,
                "cluster_bytes": self.cluster, "free_is_estimate": False}

    def _guard_info(self):
        prot = ["/"] + [p for p, _r in paths.protected_roots(self.mounted, self.self_folder)]
        return {"protected": prot, "readonly": list(paths.READONLY_FILES), "mounted": self.mounted, "self": self.self_folder,
                "self_folders": [self.self_folder] if self.self_folder else [], "self_overflow": False}

    def _arm(self):
        if not self.fw_sdw:
            raise ApiError(503, "no_sdw", getattr(self, "no_sdw_message", "the firmware has no SD write session"),
                           fw="stock")
        if self.state != "armed":
            self.state, self.lost_reason, self.armed_at = "armed", None, self.clock()
            self._event(type="session", state="armed")

    def _sd_gate(self):
        if self.state == "lost":
            raise ApiError(409, "rearm_needed", "the SD write session was lost", reason=self.lost_reason)
        if self.state == "ended":
            raise ApiError(409, "session_ended", "the session has ended")
        self._arm()

    def _busy(self):
        for j in self.jobs.values():
            if j.state in ("pulling", "verifying", "running"):
                raise ApiError(409, "busy", "job %s is running" % j.id, job=j.id)

    def _wrote(self):
        self.writes += 1
        self.reset_required = True

    def _path(self, q, name="path"):
        v = q.get(name)
        if v is None:
            raise ApiError(400, "bad_request", "%s is missing" % name)
        try:
            return paths.norm_path(v)
        except paths.PathError as e:
            raise ApiError(400, "bad_path", str(e), path=v)

    def _guard(self, path, action, force=False):
        """None: allowed; "approve": readonly + force (always the A button)"""
        if action in ("write", "mkdir") and path.rsplit("/", 1)[-1].upper() == SELF_TAG:
            raise ApiError(403, "protected", "%s is not written through the API" % SELF_TAG, path=path, reason="tag")
        hit = paths.guard(path, action, self.mounted, self.self_folder)
        if hit is None:
            return None
        if hit[0] == "protected":
            raise ApiError(403, "protected", "%s is protected" % path, path=path, reason=hit[1])
        if not force:
            raise ApiError(403, "readonly", "%s is read-only (force=1 and the A button)" % path, path=path)
        return "approve"

    def _parent(self, path):
        par, name = paths.split(path)
        pn = self.node(par)
        if pn is None:
            raise ApiError(404, "not_found", "no folder %s" % par, path=par)
        if not pn.dir:
            raise ApiError(409, "not_a_dir", "%s is not a folder" % par, path=par)
        return pn, name

    def _approval(self, op, prompt, fn, bypass=True):
        if bypass and self.allow_all:
            return fn()
        if self.waiting:
            raise ApiError(409, "busy", "another approval is waiting on the Dreamcast")
        self.appr_seq += 1
        aid = "a%d" % self.appr_seq
        self.approvals[aid] = {"approval": aid, "op": op, "prompt": prompt, "state": "waiting", "status": None,
                               "result": None, "error": None, "fn": fn, "created": self.clock()}
        self.waiting = aid
        if self.approval in ("approve", "deny"):
            t = threading.Timer(self.approval_delay, self._resolve, (aid, self.approval == "approve"))
            t.daemon = True
            t.start()
        return 202, {"pending": "approval", "approval": aid, "op": op, "prompt": prompt, "expires_s": 60}

    def _resolve(self, aid, ok):
        with self.lock:
            a = self.approvals.get(aid)
            if not a or a["state"] != "waiting":
                return
            self.waiting = None
            if not ok:
                a.update(state="denied", status=403, error={"error": "denied", "message": "refused on the Dreamcast",
                                                             "approval": aid})
            else:
                a["state"] = "approved"
                try:
                    st, body = a["fn"]()[:2]
                    a.update(state="done", status=st, result=body)
                except ApiError as e:
                    a.update(state="done", status=e.status, error=e.body())
            self._event(type="approval", approval=aid, state=a["state"], status=a["status"], result=a["result"],
                        error=a["error"])

    def _expire(self):
        a = self.approvals.get(self.waiting) if self.waiting else None
        if a and self.clock() - a["created"] > 60:
            self.waiting = None
            a.update(state="expired", status=403, error={"error": "expired", "message": "no answer in 60 s",
                                                          "approval": a["approval"]})
            self._event(type="approval", approval=a["approval"], state="expired", status=403, result=None,
                        error=a["error"])

    def _drop_upload(self, keep_tmp=False):
        up, self.upload = self.upload, None
        if up and not keep_tmp:
            pn = self.node(up["parent"])
            if pn and pn.child(paths.TMP_NAME):
                del pn.kids[paths.TMP_NAME.lower()]

    # ------------------------------------------------------------ dispatch

    def dispatch(self, method, path, q, headers, body):
        with self.lock:
            self.requests.append((method, path))
            self._expire()
            if method == "PUT" and body and self.corrupt_puts > 0:
                self.corrupt_puts -= 1
                body = bytearray(body)
                body[len(body) // 2] ^= 0x55
                body = bytes(body)
        if method == "GET" and path == "/api/events":
            return self.r_events(q)
        for m, rx, fn in ROUTES:
            if m != method:
                continue
            mo = re.fullmatch(rx, path)
            if mo:
                with self.lock:
                    return fn(self, q, headers, body, *[unquote(g) for g in mo.groups()])
        if any(re.fullmatch(rx, path) for _m, rx, _f in ROUTES):
            raise ApiError(405, "method_not_allowed", "%s %s" % (method, path))
        raise ApiError(404, "not_found", "no route %s" % path)

    # ------------------------------------------------------------ info / session / jobs / events

    def r_info(self, q, h, b):
        vm = self.r_vmu_slots(q, h, b)[1]["slots"]
        return 200, {"app": "netgd-mgr", "version": "0.1.0-fake", "api": 1, "mode": self.mode, "ip": "192.168.10.2",
                     "mac": "00:d0:f1:00:00:01",
                     **({} if self.pc_sources is None else {"pc_sources": self.pc_sources}),
                     **({} if self.image_types is None else {"image_types": list(self.image_types)}),
                     "firmware": {"netgd": True, "proto": 1, "caps": 0x20 if self.fw_sdw else 0, "fwstr": "fake",
                                  "sdw": self.fw_sdw},
                     "session": self._session(), "sd": self._statfs() if self.state == "armed" else None,
                     "mounted": {"folder": self.mounted, "how": "default_cfg"} if self.mounted else None,
                     "guard": self._guard_info(), "approval": {"allow_all": self.allow_all, "waiting": self.waiting},
                     "busy": next((j.id for j in self.jobs.values() if j.state in ("pulling", "verifying", "running")),
                                  None),
                     "limits": self._limits(), "vmu": vm}

    def _limits(self):
        lim = dict(LIMITS, ckp_bytes=self.ckp_bytes)
        if self.keep_alive:
            lim["keep_alive"] = True
        if self.put_inflight is not None:
            lim["put_inflight"] = self.put_inflight
        return lim

    def r_arm(self, q, h, b):
        self._arm()
        return 200, {"session": self._session(), "sd": self._statfs()}

    def r_end(self, q, h, b):
        opts = _json(b) if b else {}
        running = [j for j in self.jobs.values() if j.state in ("pulling", "verifying", "running")]
        if running and not opts.get("abort"):
            raise ApiError(409, "busy", "job %s is running" % running[0].id, job=running[0].id)
        for j in running:
            j.cancel = True
            j.state, j.error = "stopped", {"error": "stopped", "message": "session ended"}
        if self.state == "armed":
            self._drop_upload()
            self.state = "ended"
            self._event(type="session", state="ended")
        return 200, {"session": self._session(), "reset_required": self.reset_required,
                     "message": "Reset the Dreamcast so that GDEMU reads the SD card again" if self.reset_required
                     else "Nothing was written to the SD card: no reset is needed"}

    def _job(self, jid):
        j = self.jobs.get(jid)
        if j is None:
            raise ApiError(404, "not_found", "no job %s" % jid)
        return j

    def r_job(self, q, h, b, jid):
        return 200, self._job(jid).json()

    def r_job_cancel(self, q, h, b, jid):
        j = self._job(jid)
        if j.state in ACTIVE or j.state == "running":
            j.cancel = True
            j.state, j.error = "stopped", {"error": "stopped", "message": "cancelled"}
            self._event(type="job", job=j.id, kind=j.kind, state=j.state)
        return 200, j.json()

    def r_approval(self, q, h, b, aid):
        a = self.approvals.get(aid)
        if a is None:
            raise ApiError(404, "not_found", "no approval %s" % aid)
        return 200, dict((k, v) for k, v in a.items() if k not in ("fn", "created"))

    def r_events(self, q):
        since = q.get("since")
        with self.cond:
            if since is None:
                return 200, {"seq": self.seq, "reset": False, "events": []}
            since = int(since)
            timeout = min(30.0, float(q.get("timeout", 25)))
            self.cond.wait_for(lambda: self.seq > since, timeout)
            ev = [e for e in self.events if e["seq"] > since]
            reset = bool(self.events) and since < self.events[0]["seq"] - 1
            return 200, {"seq": self.seq, "reset": reset, "events": ev}

    # ------------------------------------------------------------ SD: reading

    def _entry(self, path, n, classify, titles=False):
        e = {"name": n.name, "type": "dir" if n.dir else "file", "size": 0 if n.dir else len(n.data),
             "mtime": iso(n.mtime), "protected": paths.guard(path, "delete", self.mounted, self.self_folder) is not None}
        if classify and n.dir:
            e["class"] = self._classify(n)
        if titles and n.dir:
            e["title"] = folder_title(n)["title"]
        return e

    def _classify(self, n):
        names = [k.upper() for k in n.kids]
        if any(x.endswith(".NGP") or x == "NETGD.CKP" for x in names):
            return "partial"
        exts = (".GDI", ".CDI") + ((".CUE",) if self.image_types and "cue" in self.image_types else ())
        if any(x.endswith(exts) for x in names):
            return "complete"
        return "other"

    def r_ls(self, q, h, b):
        self._sd_gate()
        path = self._path(q)
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        if not n.dir:
            raise ApiError(409, "not_a_dir", "%s is a file" % path, path=path)
        start, limit = int(q.get("start", 0)), max(1, min(512, int(q.get("limit", 512))))
        kids = list(n.kids.values())
        cls = q.get("classify") in ("1", "true")
        titles = q.get("titles") in ("1", "true", "yes")
        return 200, {"path": path, "start": start, "total": len(kids),
                     "entries": [self._entry(paths.join(path, k.name), k, cls, titles) for k in kids[start:start + limit]]}

    def r_title(self, q, h, b):
        self._sd_gate()
        self._busy()
        path = self._path(q)
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        if not n.dir:
            raise ApiError(409, "not_a_dir", "%s is a file" % path, path=path)
        out = {"path": path}
        out.update(folder_title(n))
        return 200, out

    def r_stat(self, q, h, b):
        self._sd_gate()
        path = self._path(q)
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        hit = paths.guard(path, "delete", self.mounted, self.self_folder)
        return 200, {"path": path, "name": n.name, "type": "dir" if n.dir else "file",
                     "size": 0 if n.dir else len(n.data), "mtime": iso(n.mtime), "protected": hit is not None,
                     "reason": (hit[1] or hit[0]) if hit else None}

    def r_statfs(self, q, h, b):
        self._sd_gate()
        return 200, self._statfs()

    def r_probe(self, q, h, b):
        self._sd_gate()
        path = self._path(q)
        n = self.node(path)
        if n is None or not n.dir:
            return 200, {"path": path, "exists": n is not None, "nfiles": 0, "has_subdir": False, "class": None,
                         "has_mf": False, "mf_crc": None, "mf_valid": False, "ckp": None}
        mf, ck = n.child("NETGD.MF"), n.child("NETGD.CKP")
        valid = False
        if mf:
            try:
                parse_manifest(mf.data.decode("utf-8"))
                valid = True
            except (ManifestError, UnicodeDecodeError, ValueError):
                pass
        ckp = None
        if ck:
            c = ckp_unpack(ck.data)
            ckp = {"state": -1} if c is None else {"state": c["state"], "files_done": c["files_done"],
                                                   "offset": c["offset"], "crc": hx(c["crc"]), "mf_crc": hx(c["mf_crc"])}
        return 200, {"path": path, "exists": True, "nfiles": sum(1 for k in n.kids.values() if not k.dir),
                     "has_subdir": any(k.dir for k in n.kids.values()), "class": self._classify(n),
                     "has_mf": mf is not None, "mf_crc": hx(crc32(bytes(mf.data))) if mf else None, "mf_valid": valid,
                     "ckp": ckp}

    def r_file_get(self, q, h, b):
        self._sd_gate()
        path = self._path(q)
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        if n.dir:
            raise ApiError(409, "is_a_dir", "%s is a folder" % path, path=path)
        off = int(q.get("offset", 0))
        ln = min(int(q.get("length", MAX_RANGE)), MAX_RANGE)
        if off < 0 or off > len(n.data) or ln < 0:
            raise ApiError(400, "bad_param", "offset %d outside 0..%d" % (off, len(n.data)), param="offset")
        data = bytes(n.data[off:off + ln])
        return 200, data, {"X-CRC32": hx(crc32(data)), "X-File-Size": str(len(n.data)), "X-Offset": str(off)}

    # ------------------------------------------------------------ SD: writing

    def _check_crc(self, h, body):
        want = h.get("x-crc32")
        if want is None:
            raise ApiError(400, "bad_request", "X-CRC32 is required")
        got = crc32(body)
        if int(want, 16) != got:
            raise ApiError(422, "crc_mismatch", "range CRC mismatch", expected=want.upper(), actual=hx(got))

    def r_file_put(self, q, h, body):
        self._sd_gate()
        path = self._path(q)
        if paths.is_reserved(path):
            raise ApiError(400, "bad_path", "%s is reserved" % paths.TMP_NAME, path=path)
        try:
            off, size = int(q["offset"]), int(q["size"])
        except (KeyError, ValueError):
            raise ApiError(400, "bad_request", "offset and size are required")
        if len(body) > MAX_RANGE:
            raise ApiError(413, "too_large", "range larger than %d" % MAX_RANGE, max=MAX_RANGE)
        if off + len(body) > size:
            raise ApiError(400, "bad_param", "range ends past size", param="size")
        self._busy()
        fcrc = h.get("x-file-crc32")
        if off == 0:
            need = self._guard(path, "write", q.get("force") == "1")
            pn, name = self._parent(path)
            tn = pn.child(name)
            if tn is not None and tn.dir:
                raise ApiError(409, "is_a_dir", "%s is a folder" % path, path=path)
            if tn is not None and q.get("overwrite") != "1":
                raise ApiError(409, "exists", "%s exists" % path, path=path)
            if -(-size // self.cluster) * self.cluster > self._free():
                raise ApiError(507, "no_space", "not enough space", need=size, free=self._free())
            self._check_crc(h, body)

            def begin():
                self._drop_upload()
                pn2, _ = self._parent(path)
                pn2.add(Node(paths.TMP_NAME, False))
                self.upload = {"path": path, "parent": paths.split(path)[0], "size": size, "have": 0, "crc": 0}
                return self._apply(body, fcrc)
            if need == "approve":
                return self._approval("sd.put", "Write %s (%d bytes)?" % (path, size), begin, bypass=False)
            return begin()
        up = self.upload
        if not up or not paths.same(up["path"], path) or up["size"] != size or up["have"] != off:
            have = up["have"] if up and paths.same(up["path"], path) else 0
            raise ApiError(409, "offset_mismatch", "the DC has %d bytes" % have, have=have)
        self._check_crc(h, body)
        return self._apply(body, fcrc)

    def _apply(self, body, fcrc):
        up = self.upload
        pn = self.node(up["parent"])
        tmp = pn.child(paths.TMP_NAME)
        tmp.data += body
        up["have"] += len(body)
        up["crc"] = crc32(body, up["crc"])
        if up["have"] < up["size"]:
            return 200, {"path": up["path"], "size": up["size"], "have": up["have"], "complete": False}
        if fcrc is not None and int(fcrc, 16) != up["crc"]:
            self._drop_upload()
            raise ApiError(422, "file_crc_mismatch", "whole-file CRC mismatch", path=up["path"])
        name = paths.split(up["path"])[1]
        old = pn.child(name)
        if old is not None:
            del pn.kids[name.lower()]
        del pn.kids[paths.TMP_NAME.lower()]
        tmp.name, tmp.mtime = name, time.time()
        pn.add(tmp)
        self.upload = None
        self._wrote()
        return (200 if old is not None else 201), {"path": up["path"], "size": up["size"], "crc32": hx(up["crc"]),
                                                   "complete": True}

    def r_mkdir(self, q, h, b):
        self._sd_gate()
        path = self._path(q)
        self._guard(path, "mkdir")
        if self.node(path) is not None:
            if q.get("parents") == "1" and self.node(path).dir:
                return 200, {"path": path}
            raise ApiError(409, "exists", "%s exists" % path, path=path)
        if q.get("parents") != "1":
            self._parent(path)
        self._mk(path, True)
        self._wrote()
        return 201, {"path": path}

    def r_selftag(self, q, h, b):
        """POST /api/sd/selftag (spec 9.3): the one way to NETGD-MGR.TAG, always behind the A button"""
        self._sd_gate()
        self._busy()
        path = self._path(q)
        if path == "/" or path.count("/") != 1:
            raise ApiError(400, "bad_path", "a folder directly under the root (/NAME)", path=path)
        remove = q.get("remove") == "1"
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        if not n.dir:
            raise ApiError(409, "not_a_dir", "%s is not a folder" % path, path=path)
        has_tag = n.child(SELF_TAG) is not None

        def check():
            if paths.under(path, "/01"):
                raise ApiError(403, "protected", "%s is protected" % path, path=path, reason="menu")
            if remove or n.child(SELF_TAG) is not None:
                return
            hit = paths.guard(path, "delete", self.mounted, self.self_folder)
            if hit is not None and hit[0] == "protected":
                raise ApiError(403, "protected", "%s is protected" % path, path=path, reason=hit[1])
            kids = list(n.kids.values())
            extra = [k for k in kids if k.dir or not (k.name.lower() in ("name.txt", "netgd.mf")
                                                      or k.name.lower().endswith(".cdi"))]
            if extra:
                unfinished = any(k.name.lower() == "netgd.ckp" or k.name.lower().endswith(".ngp") for k in extra)
                raise ApiError(409, "not_mgr", "the folder holds something else", path=path,
                               why="unfinished" if unfinished else "extra", name=extra[0].name)
            if sum(1 for k in kids if k.name.lower().endswith(".cdi")) != 1:
                raise ApiError(409, "not_mgr", "exactly one .cdi", path=path, why="no_cdi")
            ti = folder_title(n)
            if not ti["ipbin"] or ti["ipbin"]["title"] != "NETGD MANAGER":
                raise ApiError(409, "not_mgr", "the .cdi is not netgd-mgr", path=path, why="title",
                               title=(ti["ipbin"] or {}).get("title"))
        check()
        if remove and not has_tag:
            return 200, {"path": path, "tagged": False, "changed": False}
        if not remove and has_tag:
            return 200, {"path": path, "tagged": True, "changed": False}

        def run():
            check()                                     # again after the A: the folder may have changed
            if remove:
                n.kids.pop(SELF_TAG.lower(), None)
                if self.self_folder and paths.same(self.self_folder, path):
                    self.self_folder = None
                self._wrote()
                return 200, {"path": path, "tagged": False, "changed": True}
            n.add(Node(SELF_TAG, False))
            guarded = self.mode == "standalone"
            if guarded:
                self.self_folder = path
            self._wrote()
            return 201, {"path": path, "tagged": True, "changed": True, "guarded": guarded}
        prompt = ("Unprotect %s (remove its NETGD-MGR.TAG)?" if remove
                  else "Protect %s as netgd-mgr's own folder (NETGD-MGR.TAG)?") % path
        return self._approval("sd.selftag", prompt, run, bypass=False)

    def r_rename(self, q, h, b):
        self._sd_gate()
        self._busy()
        o = _json(b)
        try:
            src, dst = paths.norm_path(o["from"]), paths.norm_path(o["to"])
        except KeyError:
            raise ApiError(400, "bad_request", "from and to are required")
        except paths.PathError as e:
            raise ApiError(400, "bad_path", str(e))
        if paths.is_reserved(dst):
            raise ApiError(400, "bad_path", "%s is reserved" % paths.TMP_NAME, path=dst)
        force = bool(o.get("force"))
        need = [self._guard(src, "rename", force), self._guard(dst, "write", force)]
        n = self.node(src)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % src, path=src)
        if paths.under(dst, src) and not paths.same(dst, src):
            raise ApiError(400, "bad_path", "cannot move a folder into itself", path=dst)
        dpn, dname = self._parent(dst)
        old = dpn.child(dname)
        if old is not None and old is not n:
            if old.dir or not o.get("overwrite") or n.dir:
                raise ApiError(409, "exists", "%s exists" % dst, path=dst)

        def run():
            spn, sname = self._parent(src)
            node = spn.kids.pop(sname.lower())
            dpn2, _ = self._parent(dst)
            if old is not None and old is not node:
                del dpn2.kids[dname.lower()]
            node.name = dname
            dpn2.add(node)
            self._wrote()
            return 200, {"from": src, "to": dst}
        if "approve" in need:
            return self._approval("sd.rename", "Rename %s to %s?" % (src, dst), run, bypass=False)
        return run()

    def r_delete(self, q, h, b):
        self._sd_gate()
        self._busy()
        path = self._path(q)
        need = self._guard(path, "delete", q.get("force") == "1")
        n = self.node(path)
        if n is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        files, dirs = (n.count() if n.dir else (1, 0))
        if n.dir:
            dirs += 1
            if n.kids and q.get("recursive") != "1":
                raise ApiError(409, "not_empty", "%s is not empty" % path, path=path, files=files)

        def run():
            pn, name = self._parent(path)
            pn.kids.pop(name.lower(), None)
            if self.upload and paths.under(self.upload["path"], path):
                self.upload = None
            self._wrote()
            return 200, {"path": path, "deleted": {"files": files, "dirs": dirs}}
        if need == "approve":
            return self._approval("sd.delete", "Delete %s?" % path, run, bypass=False)
        if files > paths.DELETE_CONFIRM_FILES:
            return self._approval("sd.delete", "Delete %s (%d files)?" % (path, files), run, bypass=True)
        return run()

    def _new_job(self, cls, *a):
        self.job_seq += 1
        j = cls("j%d" % self.job_seq, *a)
        self.jobs[j.id] = j
        for old in sorted(self.jobs, key=lambda k: int(k[1:]))[:-8]:
            if self.jobs[old].state not in ACTIVE + ("running",):
                del self.jobs[old]
        return j

    def r_verify(self, q, h, b):
        self._sd_gate()
        self._busy()
        o = _json(b)
        try:
            path = paths.norm_path(o.get("path", ""))
        except paths.PathError as e:
            raise ApiError(400, "bad_path", str(e))
        if self.node(path) is None:
            raise ApiError(404, "not_found", "%s not found" % path, path=path)
        j = self._new_job(VerifyJob, path)
        want = o.get("crc32")
        threading.Thread(target=self._run_verify, args=(j, want), daemon=True).start()
        return 202, {"pending": "job", "job": j.id, "kind": "verify", "state": "running"}

    def _run_verify(self, j, want):
        with self.lock:
            n = self.node(j.path)
            try:
                if n.dir:
                    mf = n.child("NETGD.MF")
                    if mf is None:
                        raise ApiError(404, "not_found", "%s has no NETGD.MF" % j.path)
                    m = parse_manifest(mf.data.decode("utf-8"))
                    res, ok = [], True
                    j.total = m.total_bytes()
                    for f in m.files:
                        fn = n.child(f.name) or (n.child(_final_desc(m)) if f.name == m.descriptor else None)
                        c = crc32(bytes(fn.data)) if fn is not None else None
                        good = fn is not None and c == f.crc and len(fn.data) == f.size
                        ok = ok and good
                        res.append({"name": f.name, "size": len(fn.data) if fn else None,
                                    "crc32": hx(c) if c is not None else None, "expected": hx(f.crc), "ok": good})
                        j.done += f.size
                    j.result = {"path": j.path, "ok": ok, "files": res}
                else:
                    c = crc32(bytes(n.data))
                    j.total = j.done = len(n.data)
                    j.result = {"path": j.path, "size": len(n.data), "crc32": hx(c),
                                "ok": None if want is None else int(want, 16) == c}
                j.state = "done"
            except ApiError as e:
                j.state, j.error = "failed", e.body()
            self._event(type="job", job=j.id, kind="verify", state=j.state)

    # ------------------------------------------------------------ SD: images

    def r_image_begin(self, q, h, b):
        self._sd_gate()
        o = _json(b)
        for j in self.jobs.values():
            if j.kind == "image" and j.state in ACTIVE:
                raise ApiError(409, "busy", "image job %s is not finished" % j.id, job=j.id)
        text = o.get("manifest")
        try:
            m = parse_manifest(text)
            m.validate()
        except (ManifestError, TypeError, AttributeError, ValueError) as e:
            raise ApiError(422, "bad_manifest", str(e))
        if m.type not in (self.image_types or ("gdi", "cdi")):
            raise ApiError(422, "bad_manifest", "type must be gdi or cdi")
        if crc32(text.encode("utf-8")) != m.crc():
            raise ApiError(422, "bad_manifest", "the manifest is not in its canonical form")
        sources = o.get("sources") or ["http"] * len(m.files)
        if len(sources) != len(m.files):
            raise ApiError(400, "bad_param", "sources must have one entry per file", param="sources")
        for s in sources:
            if s != "http" and not (isinstance(s, str) and s.startswith("pc:/pc/")):
                raise ApiError(400, "bad_param", "bad source %r" % (s,), param="sources")
            if s != "http" and (self.mode != "dcload" or self.pc_sources is False):
                raise ApiError(409, "no_dcload", "pc: sources need netgd-mgr under dcload (and pc_sources)")
        mode = o.get("mode", "resume")
        if mode not in ("new", "resume", "overwrite"):
            raise ApiError(400, "bad_param", "mode", param="mode")
        try:
            folder = paths.norm_path("/" + m.image)
        except paths.PathError as e:
            raise ApiError(400, "bad_path", str(e))
        self._guard(folder, "write")
        if any(f.name.upper() == SELF_TAG for f in m.files):
            raise ApiError(403, "protected", "%s is not written through the API" % SELF_TAG, path=folder, reason="tag")
        j = self._new_job(ImageJob, folder, m, text, sources)
        try:
            return self._image_setup(j, folder, m, text, mode, o)
        except ApiError:
            del self.jobs[j.id]
            raise

    def _image_setup(self, j, folder, m, text, mode, o):
        fn = self.node(folder)
        status = 201
        if fn is not None and not fn.dir:
            raise ApiError(409, "exists", "%s is a file" % folder, path=folder)
        if fn is not None and fn.kids:
            mf = fn.child("NETGD.MF")
            same = mf is not None and crc32(bytes(mf.data)) == j.mf_crc
            if mode == "overwrite":
                fn.kids.clear()
            elif mode == "resume" and same:
                status = 200
                j.resumed = True
                ck = ckp_unpack(fn.child("NETGD.CKP").data) if fn.child("NETGD.CKP") else None
                if ck is None and fn.child(_final_desc(m)) is not None:
                    for f in j.files:
                        f["have"], f["done"] = f["size"], True
                    j.next, j.state = len(j.files), "complete"
                    j.result = {"folder": folder, "files": len(j.files), "bytes": m.total_bytes(), "verified": False}
                    return 200, j.json()
                if ck and ck["state"] == 2 and ck["mf_crc"] == j.mf_crc and self._attach(j, fn):
                    for f in j.files[:ck["files_done"]]:
                        f["have"], f["done"] = f["size"], True
                    j.next = ck["files_done"]
                    if j.next < len(j.files):
                        j.files[j.next]["have"], j.cur_crc = ck["offset"], ck["crc"]
                    self._advance(j)
                    return 200, j.json()
                fn.kids.clear()
                j.resumed = False
            else:
                raise ApiError(409, "exists", "%s already holds something else" % folder, path=folder,
                               detail="foreign" if not same else "same")
        need = sum(-(-f.size // self.cluster) * self.cluster for f in m.files) + self.space_margin
        if need > self._free():
            raise ApiError(507, "no_space", "not enough space", need=need, free=self._free())
        if self.fragmented and not o.get("allow_fragmented"):
            raise ApiError(409, "fragmented", "no contiguous free run large enough")
        j.fragmented = self.fragmented
        fn = fn or self._mk(folder, True)
        fn.add(Node("NETGD.MF", False, text.encode("utf-8")))
        fn.add(Node("NETGD.CKP", False, ckp_pack(1, j.mf_crc, 0, 0, 0)))
        for f, mf_f in zip(j.files, m.files):
            nm = _ngp_name(m) if mf_f.name == m.descriptor else mf_f.name
            j.nodes[f["index"]] = fn.add(Node(nm, False, bytes(mf_f.size)))
            f["contiguous"] = not self.fragmented
        fn.child("NETGD.CKP").data[:] = ckp_pack(2, j.mf_crc, 0, 0, 0)
        self._wrote()
        self._advance(j)
        return status, j.json()

    def _attach(self, j, fn):
        for f in j.files:
            nm = _ngp_name(j.m) if f["name"] == j.m.descriptor else f["name"]
            n = fn.child(nm)
            if n is None or len(n.data) != f["size"]:
                return False
            j.nodes[f["index"]] = n
        return True

    def _ckp(self, j, files_done, offset, crc):
        fn = self.node(j.folder)
        fn.child("NETGD.CKP").data[:] = ckp_pack(2, j.mf_crc, files_done, offset, crc)

    def _advance(self, j):
        while j.next < len(j.files) and j.files[j.next]["size"] == 0:
            j.files[j.next]["done"] = True
            j.next += 1
            self._ckp(j, j.next, 0, 0)
        if j.next >= len(j.files) and j.state in ("transfer", "pulling"):
            j.state = "written"
            self._event(type="job", job=j.id, kind="image", state=j.state)

    def _write(self, j, data):
        f = j.files[j.next]
        node = j.nodes[f["index"]]
        pos, mv = f["have"], memoryview(data)
        while len(mv):
            n = min(len(mv), (pos // self.ckp_bytes + 1) * self.ckp_bytes - pos)
            node.data[pos:pos + n] = mv[:n]
            j.cur_crc = crc32(mv[:n], j.cur_crc)
            pos += n
            mv = mv[n:]
            if pos % self.ckp_bytes == 0 and pos < f["size"]:
                self._ckp(j, j.next, pos, j.cur_crc)
        f["have"] = pos
        self._img_bytes += len(data)
        if pos == f["size"]:
            if j.cur_crc != f["crc"]:
                bad, f["have"], j.cur_crc = j.cur_crc, 0, 0
                self._ckp(j, j.next, 0, 0)
                raise ApiError(422, "file_crc_mismatch", "%s: CRC %08X, manifest %08X" % (f["name"], bad, f["crc"]),
                               index=f["index"])
            f["done"] = True
            j.next += 1
            j.cur_crc = 0
            self._ckp(j, j.next, 0, 0)
            self._advance(j)
        if self.lose_arm_after_bytes is not None and self._img_bytes >= self.lose_arm_after_bytes:
            self.lose_arm_after_bytes = None
            self.lose_arm("timeout")

    def r_image_data(self, q, h, body, jid):
        self._sd_gate()
        j = self._job(jid)
        if j.kind != "image" or j.state != "transfer":
            raise ApiError(409, "job_state", "job %s is %s" % (jid, j.state), state=j.state)
        idx, off = int(q.get("index", -1)), int(q.get("offset", -1))
        f = j.files[j.next] if j.next < len(j.files) else None
        if f is None or idx != j.next or off != f["have"]:
            raise ApiError(409, "offset_mismatch", "expected index %s offset %s" % (j.next, f and f["have"]),
                           index=j.next, have=f["have"] if f else 0)
        if f["src"] != "http":
            raise ApiError(409, "job_state", "file %d comes from /pc/: POST pull" % idx, state=j.state)
        if len(body) > MAX_RANGE:
            raise ApiError(413, "too_large", "range larger than %d" % MAX_RANGE, max=MAX_RANGE)
        if off + len(body) > f["size"] or (len(body) % 512 and off + len(body) != f["size"]):
            raise ApiError(400, "bad_param", "range must be a multiple of 512 inside the file", param="offset")
        self._check_crc(h, body)
        self._write(j, body)
        return 200, j.json()

    def r_image_pull(self, q, h, b, jid):
        self._sd_gate()
        j = self._job(jid)
        if self.mode != "dcload" or self.pc_sources is False:
            raise ApiError(409, "no_dcload", "not running under dcload (or pc_sources off)")
        if j.kind != "image" or j.state != "transfer" or j.files[j.next]["src"] != "pc":
            raise ApiError(409, "job_state", "nothing to pull", state=j.state)
        j.state = "pulling"
        self._event(type="job", job=j.id, kind="image", state=j.state)
        threading.Thread(target=self._run_pull, args=(j,), daemon=True).start()
        return 202, {"pending": "job", "job": j.id, "kind": "image", "state": "pulling"}

    def _run_pull(self, j):
        while True:
            with self.lock:
                if j.cancel or j.state != "pulling":
                    return
                if j.next >= len(j.files) or j.files[j.next]["src"] != "pc":
                    j.state = "written" if j.next >= len(j.files) else "transfer"
                    self._event(type="job", job=j.id, kind="image", state=j.state)
                    return
                f = j.files[j.next]
                local = os.path.join(self.pc_root, *f["path"][len("/pc/"):].split("/"))
                try:
                    with open(local, "rb") as fh:
                        fh.seek(f["have"])
                        data = fh.read(min(256 * 1024, f["size"] - f["have"]))
                    if not data:
                        raise OSError("short file")
                    self._write(j, data)
                except OSError as e:
                    j.state, j.error = "stopped", {"error": "src_io", "message": "%s: %s" % (f["path"], e)}
                    self._event(type="job", job=j.id, kind="image", state=j.state)
                    return
                except ApiError as e:
                    j.state, j.error = "stopped", e.body()
                    return
            time.sleep(0)

    def r_image_commit(self, q, h, b, jid):
        self._sd_gate()
        j = self._job(jid)
        if j.kind != "image" or j.state != "written":
            raise ApiError(409, "job_state", "job %s is %s" % (jid, j.state), state=j.state)
        verify = (_json(b) if b else {}).get("verify", True)
        j.state = "verifying"
        threading.Thread(target=self._run_commit, args=(j, verify), daemon=True).start()
        return 202, {"pending": "job", "job": j.id, "kind": "image", "state": "verifying"}

    def _run_commit(self, j, verify):
        with self.lock:
            if j.state != "verifying":
                return
            fn = self.node(j.folder)
            if verify:
                for f in j.files:
                    if crc32(bytes(j.nodes[f["index"]].data)) != f["crc"]:
                        j.state = "failed"
                        j.error = {"error": "verify_mismatch", "message": "%s: read-back CRC mismatch" % f["name"],
                                   "index": f["index"]}
                        self._event(type="job", job=j.id, kind="image", state=j.state)
                        return
            ngp = fn.kids.pop(_ngp_name(j.m).lower())
            ngp.name = _final_desc(j.m)
            fn.add(ngp)
            fn.kids.pop("netgd.ckp", None)
            self._wrote()
            j.state = "complete"
            j.result = {"folder": j.folder, "files": len(j.files), "bytes": j.m.total_bytes(), "verified": bool(verify)}
            self._event(type="job", job=j.id, kind="image", state=j.state)

    # ------------------------------------------------------------ VMU

    def _vslot(self, slot):
        s = slot.lower()
        if s not in self.vmus:
            raise ApiError(404, "not_found", "slot must be a1..d2")
        if self.vmus[s] is None:
            raise ApiError(404, "no_vmu", "no VMU in this slot", slot=s)
        return s, self.vmus[s]

    def _ifmatch(self, h, img):
        v = h.get("if-match")
        if v is None:
            raise ApiError(428, "if_match_required", "If-Match is required")
        if v.strip('"').lower() != vmufs.etag(img):
            raise ApiError(412, "etag_mismatch", "the VMU changed", etag=vmufs.etag(img))

    def r_vmu_slots(self, q, h, b):
        out = []
        for s in vmufs.SLOTS:
            img = self.vmus[s]
            if img is None:
                out.append({"slot": s, "present": False})
                continue
            d = {"slot": s, "present": True, "readable": True, "formatted": vmufs.is_formatted(img),
                 "etag": vmufs.etag(img), "volume": vmufs.volume(img)}
            if d["formatted"]:
                d.update(free=vmufs.free_blocks(img), files=len(vmufs.entries(img)))
            out.append(d)
        return 200, {"slots": out}

    def r_vmu_list(self, q, h, b, slot):
        s, img = self._vslot(slot)
        et = vmufs.etag(img)
        d = {"slot": s, "etag": et, "formatted": vmufs.is_formatted(img), "files": []}
        if d["formatted"]:
            d["free"] = vmufs.free_blocks(img)
            d["files"] = [vmufs.describe(img, e) for e in vmufs.entries(img)]
        return 200, d, {"ETag": '"%s"' % et}

    def r_vmu_image(self, q, h, b, slot):
        s, img = self._vslot(slot)
        return 200, bytes(img), {"ETag": '"%s"' % vmufs.etag(img)}

    def r_vmu_check(self, q, h, b, slot):
        s, img = self._vslot(slot)
        probs = [] if vmufs.is_formatted(img) else [{"code": "not_formatted", "dirSlot": -1, "a": 0, "b": 0}]
        return 200, {"slot": s, "etag": vmufs.etag(img), "count": len(probs), "problems": probs}

    def r_vmu_put_image(self, q, h, body, slot):
        s, img = self._vslot(slot)
        self._ifmatch(h, img)
        if len(body) != vmufs.IMAGE_SIZE:
            raise ApiError(400, "bad_param", "a VMU image is %d bytes" % vmufs.IMAGE_SIZE, param="body")

        def run():
            _s, cur = self._vslot(s)
            self._ifmatch(h, cur)
            cur[:] = body
            self._event(type="vmu", slot=s, present=True, etag=vmufs.etag(cur))
            return 200, {"slot": s, "etag": vmufs.etag(cur)}
        return self._approval("vmu.put_image", "Write VMU %s (128 KiB image)?" % s.upper(), run)

    def r_vmu_file_get(self, q, h, b, slot, name):
        s, img = self._vslot(slot)
        e = vmufs.find(img, name)
        if e is None:
            raise ApiError(404, "not_found", "no such file")
        data = vmufs.read_file(img, e)
        fmt = q.get("fmt", "raw")
        if fmt not in ("raw", "dci"):
            raise ApiError(400, "bad_param", "fmt must be raw or dci", param="fmt")
        return 200, vmufs.to_dci(e, data) if fmt == "dci" else data, {"ETag": '"%s"' % vmufs.etag(img)}

    def r_vmu_file_put(self, q, h, body, slot, name):
        s, img = self._vslot(slot)
        self._ifmatch(h, img)
        fmt = q.get("fmt", "dci")
        try:
            vmufs.check_name(name)
            if fmt == "dci":
                e, data = vmufs.from_dci(body)
                type_, prot, date = e.type, e.protected, e.date if q.get("keep_date") == "1" else None
            elif fmt == "raw":
                data, type_ = body, vmufs.TYPE_GAME if q.get("type") == "game" else vmufs.TYPE_DATA
                prot, date = q.get("protected") == "1", None
            else:
                raise ApiError(400, "bad_param", "fmt must be raw or dci", param="fmt")
            vmufs.write_file(bytearray(img), name, data, type_, prot, date, q.get("overwrite") == "1")  # dry run
        except vmufs.VmuError as e:
            raise _vmu_err(e)

        def run():
            _s, cur = self._vslot(s)
            self._ifmatch(h, cur)
            try:
                e2 = vmufs.write_file(cur, name, data, type_, prot, date, q.get("overwrite") == "1")
            except vmufs.VmuError as e:
                raise _vmu_err(e)
            self._event(type="vmu", slot=s, present=True, etag=vmufs.etag(cur))
            return 200, {"slot": s, "etag": vmufs.etag(cur), "name": name, "blocks": e2.blocks,
                         "free": vmufs.free_blocks(cur)}
        return self._approval("vmu.put_file", "Write %s to VMU %s?" % (name, s.upper()), run)

    def r_vmu_file_delete(self, q, h, b, slot, name):
        s, img = self._vslot(slot)
        self._ifmatch(h, img)
        if vmufs.find(img, name) is None:
            raise ApiError(404, "not_found", "no such file")

        def run():
            _s, cur = self._vslot(s)
            self._ifmatch(h, cur)
            try:
                vmufs.delete_file(cur, name)
            except vmufs.VmuError as e:
                raise _vmu_err(e)
            self._event(type="vmu", slot=s, present=True, etag=vmufs.etag(cur))
            return 200, {"slot": s, "etag": vmufs.etag(cur), "name": name, "free": vmufs.free_blocks(cur)}
        return self._approval("vmu.delete", "Delete %s from VMU %s?" % (name, s.upper()), run)

    def r_vmu_copy(self, q, h, b, slot):
        s, img = self._vslot(slot)
        o = _json(b)
        t, timg = self._vslot(o.get("to", ""))
        self._ifmatch(h, timg)
        names = o.get("names")
        ents = vmufs.entries(img)
        if names is not None:
            prot = [e.name for e in ents if e.protected and e.name in names]
            if prot:
                raise ApiError(403, "copy_protected", "copy-protected saves cannot be copied", names=prot)
            missing = [n for n in names if vmufs.find(img, n) is None]
            if missing:
                raise ApiError(404, "not_found", "no such file: %s" % ", ".join(missing))

        def run():
            _t, cur = self._vslot(t)
            self._ifmatch(h, cur)
            copied, skipped = [], []
            try:
                if names is None:
                    cur[:] = img
                    for e in vmufs.entries(cur):
                        if e.protected:
                            vmufs.delete_file(cur, e.name)
                            skipped.append(e.name)
                        else:
                            copied.append(e.name)
                else:
                    work = bytearray(cur)
                    for n in names:
                        e = vmufs.find(img, n)
                        vmufs.write_file(work, n, vmufs.read_file(img, e), e.type, False, e.date)
                        copied.append(n)
                    cur[:] = work
            except vmufs.VmuError as e:
                raise _vmu_err(e)
            self._event(type="vmu", slot=t, present=True, etag=vmufs.etag(cur))
            return 200, {"slot": t, "etag": vmufs.etag(cur), "copied": copied, "skipped": skipped}
        return self._approval("vmu.copy", "Copy VMU %s to %s?" % (s.upper(), t.upper()), run)


def _vmu_err(e):
    st = {"exists": 409, "game_exists": 409, "vmu_full": 507, "not_found": 404, "bad_name": 400, "bad_param": 400}
    return ApiError(st.get(e.code, 500), e.code, str(e))


def _ngp_name(m):
    return m.descriptor.rsplit(".", 1)[0][:8].upper() + ".NGP"


def _final_desc(m):
    return m.descriptor.rsplit(".", 1)[0][:8].upper() + "." + m.type.upper()


def _json(b):
    try:
        o = json.loads(b.decode("utf-8")) if b else {}
    except (ValueError, UnicodeDecodeError):
        raise ApiError(400, "bad_request", "the body is not JSON")
    if not isinstance(o, dict):
        raise ApiError(400, "bad_request", "the body must be a JSON object")
    return o

SELF_TAG = "NETGD-MGR.TAG"      # the marker of netgd-mgr's own folder (spec 9.2): never written through the API


# ---------------------------------------------------------------- game titles (spec 11.1 GET /api/sd/title)

def _clean(b):
    """printable ASCII, runs of blanks folded, trimmed (netgd-menu's nm_text_clean)"""
    t = "".join(chr(c) if 0x20 <= c < 0x7F else ("?" if c >= 0x80 else " ") for c in b)
    return " ".join(t.split())


def ipbin_parse(sec):
    """the IP.BIN fields of a data sector as stored (user data at 0, 8, 16 or 24), or None"""
    for off in (0, 16, 24, 8):
        p = sec[off:off + 0x100]
        if len(p) == 0x100 and p[:16] == b"SEGA SEGAKATANA ":
            return {"title": _clean(p[0x80:0x100]), "product": _clean(p[0x40:0x4A]), "version": _clean(p[0x4A:0x50]),
                    "date": _clean(p[0x50:0x58]), "region": _clean(p[0x30:0x38])}
    return None


def gdi_boot_track(text):
    """(file name, sector size) of the data track at LBA 45000, else data track 3, else the first data track"""
    best, rank_best = None, 0
    for i, line in enumerate(text.splitlines()):
        if i == 0:
            continue
        m = re.match(r'\s*(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+("([^"]*)"?|\S+)', line)
        if not m:
            continue
        track, lba, typ, size = (int(m.group(k)) for k in range(1, 5))
        name = m.group(6) if m.group(6) is not None else m.group(5)
        if typ != 4 or size not in (2048, 2352) or not name:
            continue
        rank = 3 if lba == 45000 else 2 if track == 3 else 1
        if rank > rank_best:
            best, rank_best = (name, size), rank
    return best


def cdi_boot(data):
    """(offset, sector size) of the first track of the last session (the boot track) of a DiscJuggler v3 / v3.5 CDI,
    or None"""
    n = len(data)
    try:
        if n < 16:
            return None
        ver, o = struct.unpack_from("<II", data, n - 8)
        if ver == 0x80000006:
            if o < 16 or o > n:
                return None
            cur = n - o
        elif ver == 0x80000005:
            if o == 0 or o > n or n - o < 16:
                return None
            cur = o
        else:
            return None
        sessions = data[cur]
        cur += 1
        base, pick, tracks = 0, None, 0
        for _s in range(sessions):
            tc = struct.unpack_from("<H", data, cur + 1)[0]
            cur += 7
            for ti in range(tc):
                tracks += 1
                if tracks > 99:
                    return None
                td = cur + 25 + data[cur + 24] + 31
                if td + 188 > n:
                    return None
                pregap, total, rmode = (struct.unpack_from("<I", data, td + k)[0] for k in (2, 36, 56))
                ss = {0: 2048, 1: 2336, 2: 2352}.get(rmode)
                if ss is None:
                    return None
                foff = base + pregap * ss
                if ti == 0:
                    pick = (foff, ss) if foff + ss <= n else None
                base += total * ss
                cur = td + (188 if ti + 1 == tc else 180)
        return pick
    except (IndexError, struct.error):
        return None


def folder_title(n):
    """the GET /api/sd/title fields of a folder node (IP.BIN, else name.txt)"""
    kids = list(n.kids.values())
    files = [k for k in kids if not k.dir]
    gdi = next((k for k in files if k.name.lower().endswith(".gdi")), None)
    cdi = next((k for k in files if k.name.lower().endswith(".cdi")), None)
    ntxt = next((k for k in files if k.name.lower() == "name.txt"), None)
    img, kind, ip = (gdi, "gdi", None) if gdi else (cdi, "cdi", None) if cdi else (None, None, None)
    if gdi:
        text = bytes(gdi.data[:8192])
        if len(gdi.data) > 8192:                # only whole lines
            text = text[:max(text.rfind(b"\n"), text.rfind(b"\r")) + 1]
        bt = gdi_boot_track(text.decode("latin-1"))
        tr = n.child(bt[0]) if bt and not re.search(r'[/\\:]', bt[0]) else None
        if tr is not None and not tr.dir and len(tr.data) >= bt[1]:
            ip = ipbin_parse(bytes(tr.data[:bt[1]]))
    elif cdi:
        bt = cdi_boot(bytes(cdi.data))
        if bt:
            ip = ipbin_parse(bytes(cdi.data[bt[0]:bt[0] + bt[1]]))
    name_txt = None
    if ntxt is not None:
        d = bytes(ntxt.data[:512])
        if d.startswith(b"\xef\xbb\xbf"):
            d = d[3:]
        name_txt = _clean(re.split(rb"[\r\n]", d)[0]) or None
    if ip and ip["title"]:
        title, source = ip["title"], "ip.bin"
    elif name_txt:
        title, source = name_txt, "name.txt"
    else:
        title, source = None, None
    return {"title": title, "source": source, "image": img.name if img else None, "kind": kind, "ipbin": ip,
            "name_txt": name_txt}


ROUTES = [
    ("GET", r"/api/info", FakeDC.r_info),
    ("POST", r"/api/session/arm", FakeDC.r_arm),
    ("POST", r"/api/session/end", FakeDC.r_end),
    ("GET", r"/api/jobs/(\w+)", FakeDC.r_job),
    ("DELETE", r"/api/jobs/(\w+)", FakeDC.r_job_cancel),
    ("GET", r"/api/approvals/(\w+)", FakeDC.r_approval),
    ("GET", r"/api/sd/ls", FakeDC.r_ls),
    ("GET", r"/api/sd/stat", FakeDC.r_stat),
    ("GET", r"/api/sd/statfs", FakeDC.r_statfs),
    ("GET", r"/api/sd/probe", FakeDC.r_probe),
    ("GET", r"/api/sd/title", FakeDC.r_title),
    ("GET", r"/api/sd/file", FakeDC.r_file_get),
    ("PUT", r"/api/sd/file", FakeDC.r_file_put),
    ("DELETE", r"/api/sd/file", FakeDC.r_delete),
    ("POST", r"/api/sd/mkdir", FakeDC.r_mkdir),
    ("POST", r"/api/sd/selftag", FakeDC.r_selftag),
    ("POST", r"/api/sd/rename", FakeDC.r_rename),
    ("POST", r"/api/sd/verify", FakeDC.r_verify),
    ("POST", r"/api/sd/image", FakeDC.r_image_begin),
    ("GET", r"/api/sd/image/(\w+)", FakeDC.r_job),
    ("PUT", r"/api/sd/image/(\w+)/data", FakeDC.r_image_data),
    ("POST", r"/api/sd/image/(\w+)/pull", FakeDC.r_image_pull),
    ("POST", r"/api/sd/image/(\w+)/commit", FakeDC.r_image_commit),
    ("GET", r"/api/vmu", FakeDC.r_vmu_slots),
    ("GET", r"/api/vmu/([A-Za-z]\d)", FakeDC.r_vmu_list),
    ("GET", r"/api/vmu/([A-Za-z]\d)/image", FakeDC.r_vmu_image),
    ("PUT", r"/api/vmu/([A-Za-z]\d)/image", FakeDC.r_vmu_put_image),
    ("GET", r"/api/vmu/([A-Za-z]\d)/check", FakeDC.r_vmu_check),
    ("GET", r"/api/vmu/([A-Za-z]\d)/file/([^/]+)", FakeDC.r_vmu_file_get),
    ("PUT", r"/api/vmu/([A-Za-z]\d)/file/([^/]+)", FakeDC.r_vmu_file_put),
    ("DELETE", r"/api/vmu/([A-Za-z]\d)/file/([^/]+)", FakeDC.r_vmu_file_delete),
    ("POST", r"/api/vmu/([A-Za-z]\d)/copy", FakeDC.r_vmu_copy),
]


class _Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "netgd-mgr-fake"

    def log_message(self, *a):
        pass

    def _go(self):
        dc = self.server.dc
        self.close_connection = True
        u = urlsplit(self.path)
        q = dict((k, v[-1]) for k, v in parse_qs(u.query, keep_blank_values=True).items())
        hdr = dict((k.lower(), v) for k, v in self.headers.items())
        body = b""
        body_read = self.command not in ("PUT", "POST", "PATCH")
        try:
            if self.command in ("PUT", "POST", "PATCH"):
                if "content-length" not in hdr:
                    raise ApiError(411, "length_required", "Content-Length is required")
                left = int(hdr["content-length"])
                if left > MAX_RANGE + vmufs.IMAGE_SIZE:
                    raise ApiError(413, "too_large", "body too large", max=MAX_RANGE)
                parts = []
                while left > 0:
                    piece = self.rfile.read(min(CHUNK, left))
                    if not piece:
                        break
                    parts.append(piece)
                    left -= len(piece)
                body = b"".join(parts)
                body_read = left == 0
            if self.command == "PUT":
                with dc.lock:
                    if dc.cut_every_put:
                        return
                    if dc.cut_puts_after is not None:
                        if dc.cut_puts_after <= 0:
                            dc.cut_puts_after = None
                            return              # closed (close_connection) without doing it
                        dc.cut_puts_after -= 1
            res = dc.dispatch(self.command, u.path, q, hdr, body)
        except ApiError as e:
            res = (e.status, e.body())
        except Exception as e:  # a bug in the fake: say so loudly
            res = (500, {"error": "internal", "message": "%s\n%s" % (e, traceback.format_exc())})
        with dc.lock:
            if dc.drop_responses > 0:
                dc.drop_responses -= 1
                return
            if dc.swallow_answers > 0:      # done, no answer, the connection stays (for the next pipelined one)
                dc.swallow_answers -= 1
                self.close_connection = not dc.keep_alive
                return
        status, payload = res[0], res[1]
        extra = res[2] if len(res) > 2 else {}
        if isinstance(payload, (bytes, bytearray)):
            data, ctype = bytes(payload), "application/octet-stream"
        else:
            data, ctype = json.dumps(payload).encode("utf-8"), "application/json"
        keep = dc.keep_alive and body_read and hdr.get("connection", "").lower() != "close"
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Connection", "keep-alive" if keep else "close")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Expose-Headers", "ETag, X-CRC32, X-File-Size, X-Offset")
        for k, v in extra.items():
            self.send_header(k, v)
        self.end_headers()
        for i in range(0, len(data), CHUNK):
            self.wfile.write(data[i:i + CHUNK])
        self.close_connection = not keep

    def do_OPTIONS(self):
        self.close_connection = True
        self.send_response(204)
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Allow-Methods", "GET, PUT, POST, PATCH, DELETE, OPTIONS")
        self.send_header("Access-Control-Allow-Headers", "Content-Type, If-Match, X-CRC32, X-File-CRC32")
        self.send_header("Content-Length", "0")
        self.send_header("Connection", "close")
        self.end_headers()

    do_GET = do_PUT = do_POST = do_DELETE = do_PATCH = _go


if __name__ == "__main__":
    dc = FakeDC(mode="dcload", approval="approve").start(int(sys.argv[1]) if len(sys.argv) > 1 else 8080)
    print("fake netgd-mgr on http://%s:%d  (Ctrl+C stops)" % (dc.host, dc.port))
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        dc.stop()
