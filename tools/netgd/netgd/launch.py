"""Find netgd-mgr on the BBA, or start it under dcload-ip (dc-tool-ip -t <ip> -x netgd-mgr.elf).

dc-tool-ip keeps running after the upload: it is the console and the /pc/ file server of the DC program, so it is
started as a detached background process with its output in a log file, and remembered in a small state file
(%LOCALAPPDATA%\\netgd\\launch.json) so that `netgd send` knows which drive /pc/ serves.
"""

import json
import os
import shutil
import subprocess
import sys
import time

from . import DEFAULT_HOST, DEFAULT_PORT
from .client import NetgdClient, NetgdError

_HERE = os.path.dirname(os.path.abspath(__file__))
REPO_TOOLS = os.path.dirname(os.path.dirname(_HERE))


class LaunchError(Exception):
    def __init__(self, code, message, log=None):
        Exception.__init__(self, message)
        self.code = code
        self.log = log


class LaunchResult(object):
    def __init__(self, info, started, pid=None, log=None, drive=None):
        self.info, self.started, self.pid, self.log, self.drive = info, started, pid, log, drive

    def as_dict(self):
        return {"started": self.started, "pid": self.pid, "log": self.log, "drive": self.drive,
                "mode": (self.info or {}).get("mode"), "version": (self.info or {}).get("version")}


def state_dir():
    base = os.environ.get("NETGD_STATE_DIR") or os.path.join(
        os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), ".local", "share"), "netgd")
    return base


def read_state():
    try:
        with open(os.path.join(state_dir(), "launch.json"), "r", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def _write_state(d):
    os.makedirs(state_dir(), exist_ok=True)
    with open(os.path.join(state_dir(), "launch.json"), "w", encoding="utf-8") as f:
        json.dump(d, f, indent=1)


def exe_dir():
    """The folder of netgd.exe / netgd-gui.exe when frozen by PyInstaller, else None."""
    if getattr(sys, "frozen", False):
        return os.path.dirname(os.path.abspath(sys.executable))
    return None


def find_dc_tool_ip():
    """Like dc-bba-tools scripts/_common.ps1: $env:DC_TOOL_IP, then (frozen exe only) dc-tool-ip.exe next to the
    program, then DreamSDK ($env:DREAMSDK_HOME or C:\\DreamSDK) opt\\toolchains\\dc\\bin\\dc-tool-ip.exe, then PATH.
    None if not found."""
    env = os.environ.get("DC_TOOL_IP")
    if env:
        return env if os.path.exists(env) else None
    d = exe_dir()
    if d and os.path.isfile(os.path.join(d, "dc-tool-ip.exe")):
        return os.path.join(d, "dc-tool-ip.exe")
    sdk = os.environ.get("DREAMSDK_HOME") or r"C:\DreamSDK"
    p = os.path.join(sdk, "opt", "toolchains", "dc", "bin", "dc-tool-ip.exe")
    if os.path.exists(p):
        return p
    return _which_on_path("dc-tool-ip")


def _which_on_path(name):
    """shutil.which without the Windows habit of looking in the current folder first: the program that gets the
    Dreamcast's console and serves the PC's files must not be whatever `dc-tool-ip.exe` lies in the folder the
    tool happened to be started in (a downloaded game folder, a project checkout)."""
    dirs = [d.strip('"') for d in (os.environ.get("PATH") or "").split(os.pathsep)]
    dirs = [d for d in dirs if d and d != os.curdir and os.path.isabs(d)]
    if not dirs:
        return None
    if sys.platform != "win32":
        return shutil.which(name, path=os.pathsep.join(dirs))
    exts = [e for e in (os.environ.get("PATHEXT") or ".COM;.EXE;.BAT;.CMD").split(os.pathsep) if e]
    for d in dirs:
        for ext in exts:
            p = os.path.join(d, name + ext)
            if os.path.isfile(p):
                return p
    return None


_HOST_OK = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-")


def check_host(host):
    """An IPv4 address or host name.  It becomes an argument of ping and dc-tool-ip: nothing that starts with
    '-' (an option), no spaces, no other characters."""
    h = str(host or "")
    if not h or len(h) > 253 or h[0] in "-." or any(c not in _HOST_OK for c in h):
        raise LaunchError("bad_host", "not an IP address or host name: %r" % (h[:80],))
    return h


def find_mgr_elf():
    """$env:NETGD_MGR_ELF, else tools/netgd-mgr/netgd-mgr.elf in this repository."""
    env = os.environ.get("NETGD_MGR_ELF")
    if env:
        return env if os.path.exists(env) else None
    cands = [os.path.join(REPO_TOOLS, "netgd-mgr", "netgd-mgr.elf")]
    if exe_dir():       # netgd.exe / netgd-gui.exe (PyInstaller): netgd-mgr.elf next to the program
        cands.insert(0, os.path.join(exe_dir(), "netgd-mgr.elf"))
    for p in cands:
        if os.path.exists(p):
            return p
    return None


def find_mgr_cdi():
    """$env:NETGD_MGR_CDI, else tools/netgd-mgr/netgd-mgr.cdi in this repository (build.ps1 -Cdi), else None."""
    env = os.environ.get("NETGD_MGR_CDI")
    if env:
        return env if os.path.exists(env) else None
    cands = [os.path.join(REPO_TOOLS, "netgd-mgr", "netgd-mgr.cdi")]
    if exe_dir():       # netgd.exe / netgd-gui.exe (PyInstaller): netgd-mgr.cdi next to the program
        cands.insert(0, os.path.join(exe_dir(), "netgd-mgr.cdi"))
    for p in cands:
        if os.path.exists(p):
            return p
    return None


def ping(host, timeout=1.0):
    """ICMP echo with the system ping (dcload-ip and KOS answer it).  True if the host answered."""
    if sys.platform == "win32":
        cmd = ["ping", "-n", "1", "-w", str(int(timeout * 1000)), host]
    else:
        cmd = ["ping", "-c", "1", "-W", str(max(1, int(timeout))), host]
    try:
        # CREATE_NO_WINDOW: from the windowed netgd-gui.exe a console ping would flash a black window
        r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                           timeout=timeout + 5, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    except (OSError, subprocess.TimeoutExpired):
        return False
    # Windows ping returns 0 for "Destination host unreachable" replies from the PC itself: look for a TTL
    return r.returncode == 0 and b"TTL=" in r.stdout.upper()


def probe(host=DEFAULT_HOST, port=DEFAULT_PORT, timeout=2.0):
    """GET /api/info -> dict, or None if netgd-mgr does not answer."""
    try:
        c = NetgdClient(host, port, timeout=timeout, retries=0)
        info = c.info()
        return info if info.get("app") == "netgd-mgr" else None
    except NetgdError:
        return None


def _tail(path, n=20):
    try:
        with open(path, "rb") as f:
            return b"".join(f.readlines()[-n:]).decode("latin-1", "replace")
    except OSError:
        return ""


def start(host=DEFAULT_HOST, port=DEFAULT_PORT, elf=None, dc_tool=None, wait_s=20.0, log_dir=None, cwd=None,
          require_ping=True, extra_args=()):
    """Return the running netgd-mgr, or start it under dcload-ip and wait up to wait_s for /api/info.

    cwd: dc-tool-ip's working folder (its drive becomes /pc/; default: the current folder).
    Raises LaunchError(code): bad_host, no_dc (no ping answer), no_dc_tool, no_elf, exited (dc-tool-ip ended),
    timeout."""
    host = check_host(host)
    info = probe(host, port)
    if info:
        st = read_state() or {}
        return LaunchResult(info, False, st.get("pid"), st.get("log"), st.get("drive"))
    if require_ping and not ping(host):
        raise LaunchError("no_dc", "%s does not answer a ping" % host)
    tool = dc_tool or find_dc_tool_ip()
    if not tool or not os.path.exists(tool):
        raise LaunchError("no_dc_tool", "dc-tool-ip not found (set DC_TOOL_IP or DREAMSDK_HOME)")
    if tool.lower().endswith(".py") and exe_dir():
        # frozen: sys.executable is netgd.exe, not a Python that could run the script
        raise LaunchError("no_dc_tool", "a .py dc-tool needs Python; use dc-tool-ip.exe with netgd.exe")
    elf = elf or find_mgr_elf()
    if not elf or not os.path.exists(elf):
        raise LaunchError("no_elf", "netgd-mgr.elf not found (set NETGD_MGR_ELF or build tools/netgd-mgr)")
    cwd = os.path.abspath(cwd or os.getcwd())
    log_dir = log_dir or os.path.join(state_dir(), "logs")
    os.makedirs(log_dir, exist_ok=True)
    log = os.path.join(log_dir, "dc-tool-ip_%s.log" % time.strftime("%Y%m%d_%H%M%S"))
    argv = ([sys.executable, tool] if tool.lower().endswith(".py") else [tool]) + \
        ["-t", host, "-x", os.path.abspath(elf)] + list(extra_args)
    flags = 0
    if sys.platform == "win32":
        flags = subprocess.CREATE_NEW_PROCESS_GROUP | getattr(subprocess, "DETACHED_PROCESS", 0x8)
    logf = open(log, "ab")
    try:
        proc = subprocess.Popen(argv, cwd=cwd, stdout=logf, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                creationflags=flags, close_fds=True)
    finally:
        logf.close()
    drive = os.path.splitdrive(cwd)[0].lower()
    _write_state({"pid": proc.pid, "log": log, "cwd": cwd, "drive": drive, "elf": os.path.abspath(elf),
                  "host": host, "started": time.strftime("%Y-%m-%dT%H:%M:%S")})
    end = time.monotonic() + wait_s
    while time.monotonic() < end:
        info = probe(host, port, timeout=1.0)
        if info:
            return LaunchResult(info, True, proc.pid, log, drive)
        if proc.poll() is not None:
            info = probe(host, port, timeout=1.0)
            if info:
                return LaunchResult(info, True, proc.pid, log, drive)
            raise LaunchError("exited", "dc-tool-ip ended (exit %s):\n%s" % (proc.returncode, _tail(log)), log)
        time.sleep(0.5)
    raise LaunchError("timeout", "netgd-mgr did not answer within %s s (log: %s)\n%s" % (wait_s, log, _tail(log)), log)
