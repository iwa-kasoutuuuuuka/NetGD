"""Run netgd-ogfput (the BBA firmware update, tools/netgd-ogfput) under dc-tool-ip from the PC (no Qt).

netgd-ogfput reads /pc/NETGD.OGF.  dc-tool-ip on Windows serves /pc/<path> as <current drive>:\\<path> (it has
no chroot option; dc-bba-tools scripts/dc_run.ps1 cds to the folder whose DRIVE becomes /pc/).  So the chosen
.ogf is copied into a fresh temp folder as NETGD.OGF and that folder is given a drive letter of its own with
`subst` (per user, gone at log-off, removed again when the run ends): dc-tool-ip runs in X:\\ and /pc/NETGD.OGF is
the copy.  Nothing is written to the root of a real drive.

The console lines of the Dreamcast program ("[netgd-ogfput] ...") come back through dc-tool-ip's stdout;
`classify(line)` turns them into events for the GUI's step-by-step guide.

Never offered here: ERASE, resident / bootloader writes.  netgd-ogfput only rewrites NETGD.OGF on the card;
the drive's resident installs it after APPLY.
"""

import os
import shutil
import string
import subprocess
import sys
import tempfile
import threading
import time

from . import launch

PREFIX = "[netgd-ogfput]"
PC_PATH = "/pc/NETGD.OGF"           # main_kos.c OGF_PATH (make OGF_PATH=... builds another)


class OgfRunError(Exception):
    def __init__(self, code, message=""):
        Exception.__init__(self, message or code)
        self.code = code


def find_ogfput_elf():
    """$env:NETGD_OGFPUT_ELF, else netgd-ogfput.elf next to netgd-gui.exe (frozen), else
    tools/netgd-ogfput/netgd-ogfput.elf in this repository (like launch.find_mgr_elf)."""
    env = os.environ.get("NETGD_OGFPUT_ELF")
    if env:
        return env if os.path.exists(env) else None
    cands = [os.path.join(launch.REPO_TOOLS, "netgd-ogfput", "netgd-ogfput.elf")]
    if launch.exe_dir():
        cands.insert(0, os.path.join(launch.exe_dir(), "netgd-ogfput.elf"))
    for p in cands:
        if os.path.exists(p):
            return p
    return None


# ------------------------------------------------------------------------------------------------ console lines

# (event, substring) in the order they are tested; the texts are main_kos.c's drawf() lines and ogfput.c's
# ogp_rc_text().  Event names: the GUI's fw.ev.<event> texts.
_RULES = (
    ("installed", "Installed:"),
    ("unconfirmed", "did not answer in time"),
    ("not_applied", "not applied: the card holds the new file"),
    ("same", "already runs this firmware"),
    ("nothing_written", "Nothing was written"),
    ("not_mapped", "no usable NETGD.OGF at boot"),
    ("write_failed", "The running firmware is unchanged"),
    ("confirm", "Hold A or START"),
    ("written", "Written and verified by the drive"),
    ("writing", "Do not power off"),
    ("apply_refused", "APPLY refused"),
    ("no_file", "Cannot open "),
    ("exit_prompt", "Press START to exit"),
    ("drive_ok", "Drive: NetGD"),
    ("file_ok", "File /pc/"),
    ("progress", "writing "),
    ("progress", "verifying"),
    ("progress", "applying"),
    ("progress", "waiting for the new firmware"),
    ("progress", "invalidating the header"),
)

# events that end the run (the program then waits for START and exits): ok / failed / neutral
RESULT = {"installed": "ok", "same": "neutral", "not_applied": "neutral", "unconfirmed": "warn",
          "nothing_written": "failed", "write_failed": "failed", "apply_refused": "failed", "no_file": "failed",
          "not_mapped": "failed"}
# events after which a power cut is no longer harmless until a result arrives
WRITING = ("writing",)


def classify(line):
    """one console line -> (event, text) or None.  text: the line without the "[netgd-ogfput] " prefix.
    Lines of dc-tool-ip itself (upload, errors) -> ("tool", line)."""
    s = (line or "").rstrip("\r\n")
    if not s.strip():
        return None
    if PREFIX not in s:
        low = s.lower()
        if "error" in low or "could not" in low or "no response" in low or "timeout" in low:
            return ("tool_error", s.strip())
        return ("tool", s.strip())
    text = s.split(PREFIX, 1)[1].strip()
    low = text.lower()
    for ev, needle in _RULES:
        if needle in text:
            if ev == "progress" and not text.startswith(needle.strip()):
                continue
            if ev == "progress" and ("failed" in low or "failure" in low):
                # "writing a sector failed: ..." (ogp_rc_text) is an error, not the write's progress
                return ("error", text)
            return (ev, text)
    if "failed" in low or "failure" in low:
        return ("error", text)
    return ("info", text)


# ------------------------------------------------------------------------------------------------ the /pc/ folder

def _subst(args):
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    return subprocess.run(["subst"] + args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          stdin=subprocess.DEVNULL, timeout=15, creationflags=flags)


class SubstMapper(object):
    """gives a folder a free drive letter (Z: downwards) with `subst`, and takes it away again"""

    def map(self, folder):
        for letter in reversed(string.ascii_uppercase[3:]):     # Z .. D
            drive = letter + ":"
            if os.path.exists(drive + "\\"):
                continue
            try:
                r = _subst([drive, folder])
            except (OSError, subprocess.SubprocessError) as e:
                # the letter was free before: if subst made it after all, take it away again
                self._undo(drive)
                raise OgfRunError("no_drive", "subst %s failed: %s" % (drive, e))
            if r.returncode == 0:
                if os.path.isdir(drive + "\\"):
                    return drive + "\\"
                self._undo(drive)
                raise OgfRunError("no_drive", "subst %s reported success but the drive is not there" % drive)
        raise OgfRunError("no_drive", "no free drive letter for the /pc/ folder (subst)")

    @staticmethod
    def _undo(drive):
        try:
            _subst([drive, "/D"])
        except (OSError, subprocess.SubprocessError):
            pass

    def unmap(self, root):
        if root and len(root) >= 2 and root[1] == ":":
            try:
                _subst([root[:2], "/D"])
            except (OSError, subprocess.SubprocessError):
                pass


class PlainMapper(object):
    """no drive letter: the folder itself (tests, and dc-tool stand-ins that take the path from the cwd)"""

    def map(self, folder):
        return folder

    def unmap(self, root):
        pass


def stage(ogf_path, pc_path=PC_PATH, base=None):
    """copy the .ogf into a new temp folder at the place pc_path names (/pc/NETGD.OGF -> <dir>/NETGD.OGF)
    -> the folder"""
    if not pc_path.startswith("/pc/"):
        raise OgfRunError("bad_pc_path", "the ELF's file path must start with /pc/: %r" % pc_path)
    rel = [p for p in pc_path[4:].split("/") if p]
    if not rel or any(p in (".", "..") for p in rel):
        raise OgfRunError("bad_pc_path", "bad /pc/ path %r" % pc_path)
    d = tempfile.mkdtemp(prefix="netgd-ogf-", dir=base)
    try:
        dest = os.path.join(d, *rel)
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        shutil.copyfile(ogf_path, dest)
    except Exception:
        shutil.rmtree(d, ignore_errors=True)
        raise
    return d


def verify_staged(folder, pc_path, expect):
    """the copy dc-tool-ip will serve must be the image the user confirmed: (version, crc)"""
    from . import ogf
    p = os.path.join(folder, *[x for x in pc_path[4:].split("/") if x])
    try:
        img = ogf.check_file(p)
    except (OSError, ogf.OgfError) as e:
        raise OgfRunError("changed", "the file changed after it was checked: %s" % e)
    if (img.version, img.crc) != tuple(expect):
        raise OgfRunError("changed", "the file changed after it was checked (version %d, CRC %08X)"
                          % (img.version, img.crc))
    return img


# ------------------------------------------------------------------------------------------------ dc-tool-ip

def running_dc_tools():
    """[(pid, image name)] of dc-tool-ip processes now running (Windows tasklist; [] elsewhere / on error)"""
    if sys.platform != "win32":
        return []
    try:
        r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                           stdin=subprocess.DEVNULL, timeout=15,
                           creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    except (OSError, subprocess.SubprocessError):
        return []
    out = []
    for raw in r.stdout.decode("mbcs" if sys.platform == "win32" else "utf-8", "replace").splitlines():
        cols = [c.strip('"') for c in raw.split('","')]
        if len(cols) >= 2 and cols[0].lower().startswith("dc-tool-ip"):
            try:
                out.append((int(cols[1].strip('"')), cols[0]))
            except ValueError:
                pass
    return out


def stop_pid(pid):
    """end one process (the user agreed in the GUI)"""
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/PID", str(int(pid)), "/F"], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL, timeout=15,
                       creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    else:
        import signal
        os.kill(int(pid), signal.SIGTERM)


def _spawn(argv, cwd):
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    return subprocess.Popen(argv, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            stdin=subprocess.DEVNULL, creationflags=flags, bufsize=0)


class Launcher(object):
    """what the GUI asks for: the stale-process list, the stop, and one run.  Tests and --demo pass another
    object with the same methods (fake_backend.FakeOgfLauncher)."""

    def __init__(self, dc_tool=None, mapper=None, spawn=None, log_dir=None):
        self.dc_tool = dc_tool or None
        self.mapper = mapper or (SubstMapper() if sys.platform == "win32" else PlainMapper())
        self.spawn = spawn or _spawn
        self.log_dir = log_dir

    def find_elf(self):
        return find_ogfput_elf()

    def find_dc_tool(self):
        return self.dc_tool if (self.dc_tool and os.path.exists(self.dc_tool)) else launch.find_dc_tool_ip()

    def stale(self):
        return running_dc_tools()

    def stop(self, pid):
        stop_pid(pid)

    def check(self, host, ogf_path, elf):
        """everything run() needs, before anything is stopped or copied -> (host, dc-tool path, elf);
        raises OgfRunError (or launch.LaunchError for a bad host)"""
        host = launch.check_host(host)
        tool = self.find_dc_tool()
        if not tool:
            raise OgfRunError("no_dc_tool", "dc-tool-ip not found (Settings, DC_TOOL_IP or DREAMSDK_HOME)")
        if not elf or not os.path.isfile(elf):
            raise OgfRunError("no_elf", "netgd-ogfput.elf not found: %s" % (elf or "-"))
        if not os.path.isfile(ogf_path):
            raise OgfRunError("no_ogf", "not a file: %s" % ogf_path)
        return host, tool, elf

    def run(self, host, ogf_path, elf, on_line, pc_path=PC_PATH, expect=None):
        """start dc-tool-ip -t host -x elf with /pc/ = a copy of ogf_path; on_line(str) for every console line
        (from a reader thread).  expect: (version, crc) the user confirmed; the STAGED copy is checked again
        and must match (the file may have changed since it was checked).  -> OgfRun"""
        host, tool, elf = self.check(host, ogf_path, elf)
        folder = root = None
        try:
            folder = stage(ogf_path, pc_path)
            if expect is not None:
                verify_staged(folder, pc_path, expect)
            root = self.mapper.map(folder)
            argv = ([sys.executable, tool] if tool.lower().endswith(".py") else [tool]) + \
                ["-t", host, "-x", os.path.abspath(elf)]
            proc = self.spawn(argv, root)
        except Exception:
            self.mapper.unmap(root)
            if folder:
                shutil.rmtree(folder, ignore_errors=True)
            raise
        return OgfRun(proc, on_line, lambda: (self.mapper.unmap(root), shutil.rmtree(folder, ignore_errors=True)),
                      argv, root, self.log_dir)


class OgfRun(object):
    """one running dc-tool-ip: reads its output line by line, cleans the /pc/ folder up when it ends"""

    def __init__(self, proc, on_line, cleanup, argv=(), root="", log_dir=None):
        self.proc, self.on_line, self._cleanup = proc, on_line, cleanup
        self.argv, self.root = list(argv), root
        self.returncode = None
        self.done = threading.Event()
        self.log = None
        if log_dir:
            try:
                os.makedirs(log_dir, exist_ok=True)
                self.log = os.path.join(log_dir, "ogfput_%s.log" % time.strftime("%Y%m%d_%H%M%S"))
            except OSError:
                self.log = None
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self):
        logf = None
        try:
            if self.log:
                try:
                    logf = open(self.log, "a", encoding="utf-8")
                    logf.write("# %s\n" % " ".join(self.argv))
                except OSError:
                    logf = None
            buf = b""
            # a raw pipe (bufsize=0) returns what is there; a buffered one must not wait for 4 KiB
            rd = getattr(self.proc.stdout, "read1", None) or self.proc.stdout.read
            while True:
                chunk = rd(4096)
                if not chunk:
                    break
                buf += chunk
                while b"\n" in buf:
                    raw, buf = buf.split(b"\n", 1)
                    self._emit(raw, logf)
            if buf:
                self._emit(buf, logf)
            self.returncode = self.proc.wait()
        finally:
            try:
                self.proc.stdout.close()
            except (OSError, AttributeError):
                pass
            if logf:
                logf.close()
            try:
                self._cleanup()
            finally:
                self.done.set()

    def _emit(self, raw, logf):
        line = raw.decode("utf-8", "replace").rstrip("\r")
        if logf:
            logf.write(line + "\n")
            logf.flush()
        try:
            self.on_line(line)
        except Exception:       # noqa: BLE001 - the GUI's callback must not stop the reader
            pass

    @property
    def running(self):
        return not self.done.is_set()

    def stop(self):
        """end dc-tool-ip (only before the writing started or after a result: see the GUI)"""
        try:
            self.proc.kill()
        except OSError:
            pass

    def wait(self, timeout=None):
        return self.done.wait(timeout)
