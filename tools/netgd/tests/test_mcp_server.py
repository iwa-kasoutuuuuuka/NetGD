"""The FastMCP wiring (netgd/mcp_server.py): every tool is registered with a schema, calls reach NetgdTools and
errors come back as MCP tool errors.  Skipped when the MCP SDK is not installed (py -3 -m pip install "mcp>=1.10").
Also checks the example config files under tools/netgd/mcp/."""

import asyncio
import json
import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
TOP = os.path.dirname(HERE)
sys.path.insert(0, TOP)
sys.path.insert(0, HERE)

try:
    from mcp.server.fastmcp import FastMCP  # noqa: F401  (tools/netgd/mcp/ is only a namespace dir)
    HAVE_MCP = True
except ImportError:
    HAVE_MCP = False

from netgd.mcp.paths import PcRoots  # noqa: E402
from netgd.mcp.tools import NetgdTools  # noqa: E402
from netgd.mcp_server import TOOL_NAMES  # noqa: E402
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
        if HAVE_MCP:
            self.skipTest("SDK installed")
        from netgd import mcp_server
        self.assertEqual(mcp_server.main([]), 2)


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

    def test_tools_registered(self):
        tools = self.run_async(self.server.list_tools())
        self.assertEqual(sorted(t.name for t in tools), sorted(TOOL_NAMES))
        by = {t.name: t for t in tools}
        self.assertIn("confirm", by["sd_delete"].inputSchema["properties"])
        self.assertIn("expect", by["vmu_restore"].inputSchema["properties"])
        self.assertNotIn("ctx", by["sd_get"].inputSchema["properties"])

    def test_call_and_error(self):
        from mcp.server.fastmcp.exceptions import ToolError
        res = self.run_async(self.server.call_tool("sd_delete", {"path": "/02", "recursive": True}))
        text = json.dumps(res, default=lambda o: getattr(o, "text", str(o)))
        self.assertIn("will_delete", text)
        with self.assertRaises(ToolError):
            self.run_async(self.server.call_tool("sd_delete", {"path": "/01"}))


if __name__ == "__main__":
    unittest.main()
