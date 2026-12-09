"""The interface the GUI needs from the NetGD core, as plain Python (no Qt).

The GUI talks only to a `Backend`.  `adapter.CoreBackend` implements it on top of the core package
(netgd.client / netgd.ops / netgd.vmu / netgd.launch); `fake_backend.FakeBackend` is an in-memory stand-in used by the
tests and by `python -m netgd.gui --demo`.

Every method may block (network, SD card, the Dreamcast's approval prompt), so the GUI calls them from worker threads
only.  Long methods take a `Progress` (report + cancel token).  Failures are `BackendError` subclasses; the GUI turns
them into Japanese / English messages (models.error_message).
"""

import threading
import time

VMU_SLOTS = ("A1", "A2", "B1", "B2", "C1", "C2", "D1", "D2")


# ---------------------------------------------------------------------------------------------------------------- errors

class BackendError(Exception):
    """base class; `key` selects the user-facing message in i18n (err.<key>)"""
    key = "generic"

    def __init__(self, message="", **info):
        Exception.__init__(self, message or self.key)
        self.info = info


class NetworkDown(BackendError):
    """no answer from the Dreamcast (cable, IP, dc-tool-ip not running)"""
    key = "network"


class OpTimeout(BackendError):
    key = "timeout"


class ProtectedError(BackendError):
    """the core's guard refused: the path is protected (menu, firmware, GDEMU.ini ...)"""
    key = "protected"


class RearmNeeded(BackendError):
    """the SD write session is not armed (or was disarmed): ARM again on the Dreamcast"""
    key = "rearm"


class ApprovalDenied(BackendError):
    """the user pressed B (or cancelled) on the Dreamcast's approval prompt"""
    key = "denied"


class ApprovalTimeout(BackendError):
    """nobody answered the Dreamcast's approval prompt in time"""
    key = "approval_timeout"


class Cancelled(BackendError):
    key = "cancelled"


class NotFound(BackendError):
    key = "not_found"


class NoSpace(BackendError):
    key = "no_space"


class Exists(BackendError):
    """the folder / file is already there with other content"""
    key = "exists"


class Busy(BackendError):
    """the Dreamcast is in the middle of a long job (image, verify)"""
    key = "busy_dc"


class LaunchFailed(BackendError):
    """dc-tool-ip could not be started / did not load the app"""
    key = "launch"


# ------------------------------------------------------------------------------------------------------------ data types

class ConnState(object):
    """what the connection bar shows"""
    __slots__ = ("connected", "armed", "host", "app", "detail")

    def __init__(self, connected=False, armed=False, host="", app="", detail=""):
        self.connected, self.armed, self.host, self.app, self.detail = connected, armed, host, app, detail

    def __repr__(self):
        return "ConnState(connected=%r, armed=%r, host=%r, app=%r)" % (self.connected, self.armed, self.host, self.app)


class SdEntry(object):
    """one file or folder on the SD card; `path` is '/'-separated from the card root, without a leading '/'"""
    __slots__ = ("path", "is_dir", "size", "title", "protected", "children")

    def __init__(self, path, is_dir=False, size=0, title=None, protected=False, children=None):
        self.path, self.is_dir, self.size, self.title = path, is_dir, size, title
        self.protected = protected
        self.children = list(children or [])

    @property
    def name(self):
        return self.path.rsplit("/", 1)[-1]

    def total_size(self):
        if not self.is_dir:
            return self.size
        return sum(c.total_size() for c in self.children) or self.size

    def __repr__(self):
        return "SdEntry(%r%s)" % (self.path, "/" if self.is_dir else "")


class SdListing(object):
    __slots__ = ("root", "free", "total")

    def __init__(self, root, free=0, total=0):
        self.root, self.free, self.total = list(root), free, total


class VmuFile(object):
    __slots__ = ("name", "blocks", "copy_protect", "kind", "comment")

    def __init__(self, name, blocks, copy_protect=False, kind="data", comment=""):
        self.name, self.blocks, self.copy_protect, self.kind, self.comment = name, blocks, copy_protect, kind, comment


class VmuSlot(object):
    __slots__ = ("slot", "present", "free_blocks", "files", "etag")

    def __init__(self, slot, present=False, free_blocks=0, files=None, etag=None):
        self.slot, self.present, self.free_blocks, self.files = slot, present, free_blocks, list(files or [])
        self.etag = etag        # the VMU image's ETag from the listing (icons are cached by it), or None


class Progress(object):
    """passed to long operations: `report(done, total, text)` and a cancel flag the operation polls with `check()`.
    `on_report(done, total, text)` and `on_waiting(text)` are set by the caller (the GUI's worker)."""

    def __init__(self, on_report=None, on_waiting=None):
        self._cancel = threading.Event()
        self.on_report = on_report
        self.on_waiting = on_waiting
        self.started = time.monotonic()

    def cancel(self):
        self._cancel.set()

    @property
    def cancelled(self):
        return self._cancel.is_set()

    def check(self):
        if self._cancel.is_set():
            raise Cancelled()

    def report(self, done, total, text=""):
        if self.on_report:
            self.on_report(done, total, text)
        self.check()

    def waiting_approval(self, text=""):
        """the operation now waits for the A button on the Dreamcast"""
        if self.on_waiting:
            self.on_waiting(text)


# ---------------------------------------------------------------------------------------------------------- the backend

class Backend(object):
    """abstract; see the module docstring.  `progress` may be None."""

    # session
    def state(self):
        """-> ConnState (cheap; used for polling)"""
        raise NotImplementedError

    def connect(self, host):
        """-> ConnState; raises NetworkDown"""
        raise NotImplementedError

    def probe_host(self, host):
        """does anything answer at host?  One short request (about 2-3 s at most), no retries, no state change:
        the auto-connect at start must not hang for minutes when the Dreamcast is off"""
        return True

    def launch(self, host, progress=None):
        """start dc-tool-ip with the NetGD app and wait until it answers -> ConnState"""
        raise NotImplementedError

    def rearm(self):
        """ARM the SD write session again after rearm_needed -> ConnState"""
        raise NotImplementedError

    def end_session(self):
        """leave the SD write session cleanly (DISARM, close); the user then resets the Dreamcast"""
        raise NotImplementedError

    # SD card
    def list_sd(self):
        """-> SdListing"""
        raise NotImplementedError

    def folder_title(self, path):
        """the game title of one folder (IP.BIN, else name.txt) or None; raises Busy while the DC runs a job"""
        raise NotImplementedError

    def rename(self, path, new_name):
        raise NotImplementedError

    def delete(self, paths, progress=None):
        raise NotImplementedError

    def mkdir(self, path):
        raise NotImplementedError

    def download(self, path, dest_dir, progress=None):
        """copy a file or folder to dest_dir -> local path"""
        raise NotImplementedError

    def verify(self, path, progress=None):
        """-> (ok, text)"""
        raise NotImplementedError

    def send_image(self, image_path, folder, progress=None, resume=False):
        """write a .gdi/.cdi image, or a Redump .cue with its .bin files (a .ccd / .mds / .iso is converted on the PC
        first), into SD folder `folder` (e.g. '05');
        resume continues a stopped send"""
        raise NotImplementedError

    def send_files(self, paths, folder, progress=None, resume=False):
        raise NotImplementedError

    def install_mgr(self, cdi_path, folder, progress=None):
        """put netgd-mgr.cdi into the top-level folder `folder` (e.g. '02'; resumable, nothing is sent when it is
        there) and have the Dreamcast mark it as netgd-mgr's own (NETGD-MGR.TAG): needs the A button
        (progress.waiting_approval).  -> {"folder", "tagged", "changed"}"""
        raise NotImplementedError

    def next_free_folder(self):
        """-> the first unused number folder name ('02' ...)"""
        raise NotImplementedError

    # VMU
    def vmu_slots(self):
        """-> [VmuSlot] for A1..D2"""
        raise NotImplementedError

    def vmu_backup(self, slot, root, progress=None):
        """save the whole VMU (128 KiB) into the history folder `root` -> the saved path.
        Layout as netgd.vmu: root/vmu_<volume>/<YYYYmmdd_HHMMSS>_<slot>.bin (an unchanged VMU is not saved twice)"""
        raise NotImplementedError

    def vmu_restore(self, slot, image_path, progress=None):
        """write a whole-VMU dump back; needs the Dreamcast's approval (progress.waiting_approval)"""
        raise NotImplementedError

    def vmu_push(self, slot, file_path, progress=None):
        """add one save (.vms/.dci) to the VMU; needs approval"""
        raise NotImplementedError

    def vmu_delete(self, slot, name, progress=None):
        """needs approval"""
        raise NotImplementedError

    # firmware update (gui-fw-vmu): netgd-ogfput under dc-tool-ip, see netgd.ogfrun
    def exit_to_dcload(self):
        """end the netgd-mgr session and let netgd-mgr return to dcload-ip (it must not run during the firmware
        update) -> True when the SD card was written in this session (then the Dreamcast must be reset)"""
        raise NotImplementedError

    def fw_launcher(self):
        """-> an object like netgd.ogfrun.Launcher (find_elf, find_dc_tool, stale, stop, run)"""
        raise NotImplementedError

    # VMU icons (gui-fw-vmu)
    def vmu_icons(self, slot, etag=None):
        """-> {file name: netgd.vmsicon.VmsInfo} for the VMU in `slot` (descriptions and icons from the VMS
        headers).  etag: the listing's ETag; the same ETag as last time may be answered from a cache"""
        raise NotImplementedError
