"""The MCP SDK wiring (netgd/mcp_server.py, MCPServer on mcp 2.x / FastMCP on 1.x): every tool is registered with a
schema, calls reach NetgdTools, errors come back as MCP tool errors, and `py -3 -m netgd.mcp` answers initialize +
tools/list over stdio.  Skipped when the SDK is not installed (py -3 -m pip install "mcp>=2").
Also checks the example config files under tools/netgd/mcp/."""

import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
TOP = os.path.dirname(HERE)
sys.path.insert(0, TOP)
sys.path.insert(0, HERE)

from netgd.mcp.paths import PcRoots  # noqa: E402
from netgd.mcp.tools import NetgdTools  # noqa: E402
from netgd.mcp_server import TOOL_NAMES, load_sdk  # noqa: E402

try:
    SDK = load_sdk()
    HAVE_MCP = True
except ImportError:
    SDK = None
    HAVE_MCP = False
from test_mcp_tools import MemBackend  # noqa: E402


class TestConfigExamples(unittest.TestCase):
    def test_examples_parse_and_run_the_module(self):
        for name in ("antigravity.mcp.json", "claude-code.mcp.json"):
            with open(os.path.join(TOP, "mcp", name), encoding="utf-8") as f:
                cfg = json.load(f)
            s = cfg["mcpServers"]["netgd"]
            self.assertEqual(s["args"][-2:], ["-m", "netgd.mcp"])
            self.assertIn("NETGD_MCP_ROOTS", s["env"])
            self.assertIn("PYTHONPATH", s["env"])

    def test_main_without_sdk_explains(self):
        from unittest import mock
        from netgd import mcp_server

        def no_sdk():
            raise ImportError("no mcp")
        with mock.patch.object(mcp_server, "load_sdk", no_sdk), mock.patch("sys.stderr") as err:
            self.assertEqual(mcp_server.main([]), 2)
        self.assertIn("mcp>=2", "".join(c.args[0] for c in err.write.call_args_list))


@unittest.skipUnless(HAVE_MCP, "MCP SDK not installed")
class TestServer(unittest.TestCase):
    def setUp(self):
        from netgd.mcp_server import build_server
        self.tmp = tempfile.mkdtemp(prefix="netgd-mcp-")
        self.b = MemBackend()
        self.server = build_server(NetgdTools(self.b, PcRoots([self.tmp]), approval_wait_s=1.0, tick_s=0.05))

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_async(self, coro):
        return asyncio.run(coro)

    @staticmethod
    def schema(tool):
        return getattr(tool, "input_schema", None) or tool.inputSchema   # 2.x / 1.x

    def test_tools_registered(self):
        tools = self.run_async(self.server.list_tools())
        self.assertEqual(sorted(t.name for t in tools), sorted(TOOL_NAMES))
        by = {t.name: t for t in tools}
        self.assertIn("confirm", self.schema(by["sd_delete"])["properties"])
        self.assertIn("expect", self.schema(by["vmu_restore"])["properties"])
        self.assertNotIn("ctx", self.schema(by["sd_get"])["properties"])
        ann = by["sd_delete"].annotations
        self.assertTrue(getattr(ann, "destructive_hint", None) or getattr(ann, "destructiveHint", None))
        self.assertTrue(all(t.description for t in tools))

    def test_call_and_error(self):
        McpToolError = SDK[2]
        res = self.run_async(self.server.call_tool("sd_delete", {"path": "/02", "recursive": True}))
        if hasattr(res, "model_dump_json"):
            text = res.model_dump_json()
        else:
            text = json.dumps(res, default=lambda o: getattr(o, "text", str(o)))
        self.assertIn("will_delete", text)
        with self.assertRaises(McpToolError) as cm:
            self.run_async(self.server.call_tool("sd_delete", {"path": "/01"}))
        self.assertIn("protected", str(cm.exception))

    def test_progress_notifications(self):
        """job_status(wait_s) turns the job's bytes into ctx.report_progress calls from the worker thread"""
        import anyio
        Context = SDK[1]
        seen = []

        class Ctx(Context):
            def __init__(self):
                pass

            async def report_progress(self, progress, total=None, message=None):
                seen.append((progress, total))

        t = self.server.netgd_tools
        img = os.path.join(self.tmp, "game.gdi")
        with open(img, "wb") as f:
            f.write(b"1\n1 0 4 2352 track01.bin 0\n")
        with open(os.path.join(self.tmp, "track01.bin"), "wb") as f:
            f.write(b"t" * 2352)
        job = t.sd_send_image(img, wait_s=0)
        fn = self.server._tool_manager.get_tool("job_status").fn
        res = anyio.run(lambda: fn(job_id=job["job_id"], wait_s=10, ctx=Ctx()))
        self.assertEqual(res["status"], "done")
        self.assertTrue(seen)
        self.assertEqual(seen[-1], (float(4 * 1024 * 1024), float(4 * 1024 * 1024)))


@unittest.skipUnless(HAVE_MCP, "MCP SDK not installed")
class TestStdio(unittest.TestCase):
    """`python -m netgd.mcp` as an MCP client starts it: initialize, initialized, tools/list over stdin/stdout."""

    def test_initialize_and_list_tools(self):
        tmp = tempfile.mkdtemp(prefix="netgd-mcp-stdio-")
        env = dict(os.environ, PYTHONPATH=TOP, NETGD_MCP_ROOTS=tmp, NETGD_HOST="127.0.0.1",
                   PYTHONIOENCODING="utf-8")
        msgs = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize",
             "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                        "clientInfo": {"name": "netgd-test", "version": "0"}}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call",
             "params": {"name": "job_status", "arguments": {"job_id": "nope"}}},
        ]
        stdin = "".join(json.dumps(m) + "\n" for m in msgs)
        try:
            p = subprocess.Popen([sys.executable, "-m", "netgd.mcp"], cwd=tmp, env=env, stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            p.stdin.write(stdin.encode("utf-8"))
            p.stdin.flush()
            replies = {}
            while len(replies) < 3:
                line = p.stdout.readline()
                if not line:
                    break
                m = json.loads(line)
                if "id" in m:
                    replies[m["id"]] = m
            p.stdin.close()
            p.wait(timeout=20)
            err = p.stderr.read().decode("utf-8", "replace")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            for f in (p.stdin, p.stdout, p.stderr):
                f.close()
            shutil.rmtree(tmp, ignore_errors=True)
        self.assertIn(1, replies, err)
        self.assertEqual(replies[1]["result"]["serverInfo"]["name"], "netgd")
        self.assertIn("confirm=true", replies[1]["result"].get("instructions", ""))
        self.assertIn(2, replies, err)
        names = sorted(t["name"] for t in replies[2]["result"]["tools"])
        self.assertEqual(names, sorted(TOOL_NAMES))
        call = replies[3]["result"]
        self.assertTrue(call["isError"])
        self.assertIn("not_found", json.dumps(call["content"]))

    def test_tools_end_to_end_against_the_fake_dc(self):
        """the real server process over stdio, the real client over HTTP (NETGD_PORT -> tests/fake_dc.py):
        list, put with preview + confirm, get, send an image with progress, the refusals, session end"""
        from fake_dc import FakeDC
        dc = FakeDC().start()
        tmp = tempfile.mkdtemp(prefix="netgd-mcp-e2e-")
        env = dict(os.environ, PYTHONPATH=TOP, NETGD_MCP_ROOTS=tmp, NETGD_HOST="127.0.0.1", NETGD_PORT=str(dc.port),
                   PYTHONIOENCODING="utf-8")
        env.pop("NETGD_MCP_HOSTS", None)
        p = subprocess.Popen([sys.executable, "-m", "netgd.mcp"], cwd=tmp, env=env, stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        ids, notes = [0], []

        def rpc(method, params=None, notify=False):
            m = {"jsonrpc": "2.0", "method": method}
            if params is not None:
                m["params"] = params
            if not notify:
                ids[0] += 1
                m["id"] = ids[0]
            p.stdin.write((json.dumps(m) + "\n").encode("utf-8"))
            p.stdin.flush()
            while not notify:
                line = p.stdout.readline()
                self.assertTrue(line, "the server closed its output")
                r = json.loads(line)
                if r.get("id") == ids[0]:
                    return r
                notes.append(r)

        def call(name, args, token=None):
            params = {"name": name, "arguments": args}
            if token:
                params["_meta"] = {"progressToken": token}
            res = rpc("tools/call", params)["result"]
            text = res["content"][0]["text"]
            return ("error", text) if res.get("isError") else json.loads(text)

        def write(rel, data):
            path = os.path.join(tmp, *rel.split("/"))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
            return path

        try:
            rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                               "clientInfo": {"name": "netgd-test", "version": "0"}})
            rpc("notifications/initialized", notify=True)
            st = call("netgd_status", {})
            self.assertTrue(st["connected"])
            self.assertIn("untrusted data", st["data_note"])
            self.assertIn("01", [e["name"] for e in call("sd_list", {"path": "/"})["entries"]])
            self.assertEqual(call("sd_mkdir", {"path": "/E2E"})["path"], "/E2E")
            data = os.urandom(200000)
            src = write("blob.bin", data)
            put = {"local_path": src, "path": "/E2E/blob.bin"}
            r = call("sd_put", dict(put, confirm=True, expect=["/E2E/blob.bin"]))
            self.assertIn("preview_required", r[1])
            self.assertFalse(dc.exists("/E2E/blob.bin"))
            pv = call("sd_put", put)
            self.assertTrue(pv["dry_run"])
            self.assertEqual(call("sd_put", dict(put, confirm=True, expect=pv["expect"]))["status"], "done")
            self.assertEqual(dc.read("/E2E/blob.bin"), data)
            back = os.path.join(tmp, "back.bin")
            self.assertEqual(call("sd_get", {"path": "/E2E/blob.bin", "local_path": back})["status"], "done")
            with open(back, "rb") as f:
                self.assertEqual(f.read(), data)
            self.assertIn("outside_roots", call("sd_get", {"path": "/E2E/blob.bin",
                                                           "local_path": os.path.join(tmp, "..", "x.bin")})[1])
            self.assertIn("unsafe_name", call("sd_get", {"path": "/E2E/blob.bin",
                                                         "local_path": os.path.join(tmp, "x.bat")})[1])
            self.assertIn("host_not_allowed", call("netgd_start", {"host": "10.1.2.3"})[1])
            img = write("game/disc.gdi", b"1\r\n1 0 4 2352 track01.bin 0\r\n")
            write("game/track01.bin", os.urandom(2352 * 300))
            j = call("sd_send_image", {"image_path": img, "slot": 7, "name": "E2E Game", "wait_s": 0})
            r = call("job_status", {"job_id": j["job_id"], "wait_s": 60}, token="t1")
            self.assertEqual(r["status"], "done", r)
            self.assertEqual(r["result"]["folder"], "/07")
            self.assertEqual(dc.read("/07/name.txt"), b"E2E Game\n")
            self.assertTrue(call("sd_verify", {"path": "/07"})["result"]["ok"])
            evil = write("game/evil.gdi", b"1\r\n1 0 4 2352 ..\\..\\secret.bin 0\r\n")
            self.assertIn("outside_roots", call("sd_send_image", {"image_path": evil})[1])
            pv = call("sd_delete", {"path": "/E2E", "recursive": True})
            self.assertEqual(pv["will_delete"], ["/E2E", "/E2E/blob.bin"])
            r = call("sd_delete", {"path": "/E2E", "recursive": True, "confirm": True, "expect": pv["expect"]})
            self.assertEqual(r["status"], "done")
            self.assertFalse(dc.exists("/E2E"))
            self.assertIn("protected", call("sd_delete", {"path": "/01", "recursive": True})[1])
            self.assertTrue(call("session_end", {})["reset_required"])
            p.stdin.close()
            p.wait(timeout=20)
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            for f in (p.stdin, p.stdout):
                f.close()
            dc.stop()
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()
