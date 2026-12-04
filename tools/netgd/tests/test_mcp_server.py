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


if __name__ == "__main__":
    unittest.main()
