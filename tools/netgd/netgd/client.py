"""HTTP client for netgd-mgr (docs/design/netgd-manager.md).

Keep-alive: each thread keeps one connection and sends its requests one after the other on it (a stale one is
reopened once); uploads go in 16 KiB ranges (PUT_RANGE), one request each, because KOS TCP never reopens a full
receive window by itself (R175/R178: a body larger than the DC's 20 KiB window crawls at 4-6 KB/s, 16 KiB pieces
answered one by one run at about 2 MB/s).  Bodies are sent in 16 KiB pieces, a CRC-32 on every range, retries on
dropped connections and CRC errors, typed exceptions keyed by the API's `error` code, and the DC A-press approval
flow (202 -> /api/approvals/{id} + /api/events).

R238: the ranges of a file upload (and of an image job's files) are pipelined: up to `put_inflight` ranges (2, from
the DC's /api/info limits) are on one keep-alive connection of their own before the first one's answer is read, so
the next range is on its way while the Dreamcast checks and writes the one before.  The answers come in order; any
answer that is not "the next range is welcome" (an error, a `have` other than expected, a dropped connection) closes
that connection and the upload goes on exactly as before from that range: the ranges behind it were sent for offsets
the DC no longer expects, so they come back as offset_mismatch or not at all, and change nothing.
"""

import http.client
import json
import os
import socket
import threading
import time
import zlib
from urllib.parse import quote, urlencode

from . import DEFAULT_HOST, DEFAULT_PORT, __version__

CHUNK = 16384                 # KOS TCP: frames >= 32 KiB broke; never send more than this at once
DEFAULT_RANGE = 256 * 1024   # GET ranges (the DC sends; the PC's window is large)
PUT_RANGE = 16384             # PUT ranges: head + body fit in the DC's 20 KiB receive window (R178)
MAX_RANGE = 1 << 20
IMAGE_BEGIN_TIMEOUT = 180.0   # contiguous allocation may read the FAT
PUT_CONTIG_MIN = 1 << 20      # netgd-mgr (R231) allocates a file this large in one run at its first range: give that
                              # range IMAGE_BEGIN_TIMEOUT (an older netgd-mgr just answers sooner)
PUT_INFLIGHT = 2              # R238: PUT ranges in flight when the DC's limits do not say (keep_alive builds read
                              # pipelined requests in order; the 20 KiB window holds one range, see netgd-mgr mgr.h)
PUT_INFLIGHT_MAX = 4
PIPE_DRAIN_S = 5.0            # the answers behind an error are waited for this long each
PIPE_IDLE_S = 2.0             # a pipeline connection idle longer is not used again (the DC closes after 5 s)


def crc32(data, value=0):
    return zlib.crc32(data, value) & 0xFFFFFFFF


def crc_hex(v):
    return "%08X" % v


# ---------------------------------------------------------------- errors

class NetgdError(Exception):
    """Base class.  status: HTTP status (0 = no answer); code: the API `error` code; body: the error JSON."""

    def __init__(self, message, status=0, code=None, body=None):
        Exception.__init__(self, message)
        self.status = status
        self.code = code
        self.body = body or {}


class ConnectError(NetgdError):
    """No answer: cable, IP, netgd-mgr not running, connection dropped."""


class ProtocolError(NetgdError):
    """The answer is not what the API says (bad JSON, CRC of a downloaded range wrong after retries)."""


class BadRequest(NetgdError): pass
class Forbidden(NetgdError): pass
class Protected(Forbidden): pass
class ReadOnly(Forbidden): pass
class Denied(Forbidden): pass
class Expired(Forbidden): pass
class CopyProtected(Forbidden): pass
class NotFound(NetgdError): pass
class Conflict(NetgdError): pass
class Exists(Conflict): pass
class NotEmpty(Conflict): pass
class Busy(Conflict): pass
class RearmNeeded(Conflict): pass
class SessionEnded(Conflict): pass
class OffsetMismatch(Conflict): pass
class JobState(Conflict): pass
class NoDcload(Conflict): pass
class Fragmented(Conflict): pass
class PreconditionFailed(NetgdError): pass
class CrcMismatch(NetgdError): pass
class FileCrcMismatch(NetgdError): pass
class Unavailable(NetgdError): pass
class NoSpace(NetgdError): pass
class ApprovalTimeout(NetgdError): pass
class JobFailed(NetgdError): pass


ERRORS = {
    "bad_request": BadRequest, "bad_param": BadRequest, "bad_path": BadRequest, "bad_name": BadRequest,
    "bad_manifest": BadRequest, "length_required": BadRequest, "too_large": BadRequest,
    "protected": Protected, "readonly": ReadOnly, "denied": Denied, "expired": Expired, "copy_protected": CopyProtected,
    "not_found": NotFound, "no_vmu": NotFound,
    "exists": Exists, "not_empty": NotEmpty, "not_a_dir": Conflict, "is_a_dir": Conflict, "busy": Busy,
    "rearm_needed": RearmNeeded, "session_ended": SessionEnded, "offset_mismatch": OffsetMismatch,
    "job_state": JobState, "no_dcload": NoDcload, "fragmented": Fragmented, "game_exists": Conflict,
    "not_mgr": Conflict,
    "etag_mismatch": PreconditionFailed, "if_match_required": PreconditionFailed,
    "crc_mismatch": CrcMismatch, "file_crc_mismatch": FileCrcMismatch, "verify_mismatch": FileCrcMismatch,
    "no_sdw": Unavailable, "arm_failed": Unavailable, "vmu_unreadable": Unavailable,
    "leaving": Unavailable,
    "no_space": NoSpace, "vmu_full": NoSpace,
    "src_io": JobFailed, "stopped": JobFailed,
}
_BY_STATUS = {400: BadRequest, 403: Forbidden, 404: NotFound, 409: Conflict, 412: PreconditionFailed,
              422: BadRequest, 428: PreconditionFailed, 503: Unavailable, 507: NoSpace}


def error_from(status, body, where=""):
    body = body if isinstance(body, dict) else {}
    code = body.get("error")
    cls = ERRORS.get(code) or _BY_STATUS.get(status) or NetgdError
    msg = body.get("message") or code or ("HTTP %d" % status)
    return cls("%s%s" % (where + ": " if where else "", msg), status, code, body)


# ---------------------------------------------------------------- responses

class Response(object):
    __slots__ = ("status", "headers", "body")

    def __init__(self, status, headers, body):
        self.status, self.headers, self.body = status, headers, body

    def json(self):
        try:
            return json.loads(self.body.decode("utf-8")) if self.body else {}
        except (ValueError, UnicodeDecodeError):
            raise ProtocolError("the answer is not JSON (HTTP %d)" % self.status, self.status)

    def header(self, name, default=None):
        return self.headers.get(name.lower(), default)


MAX_DIR_ENTRIES = 65536       # FAT: at most 65536 entries in one folder
_NAME_BAD = set('/\\:')


def check_entry_name(name, where=""):
    """A name in a folder listing becomes part of SD paths and, on a download, of PC paths.  A real card cannot
    hold these names; an answer that has one (a broken or fake server) is refused instead of being joined into
    a path (`..\\..\\x`, `C:x`, `/abs`)."""
    if (not isinstance(name, str) or not name or name in (".", "..") or any(c in _NAME_BAD or ord(c) < 0x20 for c in name)
            or len(name) > 255):
        raise ProtocolError("%s: the listing has a name that cannot be a file name: %r" % (where, name))
    return name


def _source_reader(src):
    """bytes / bytearray / seekable binary file -> read(offset, n)"""
    if isinstance(src, (bytes, bytearray, memoryview)):
        mv = memoryview(src)
        return lambda off, n: bytes(mv[off:off + n])

    def rd(off, n):
        src.seek(off)
        return src.read(n)
    return rd


# ---------------------------------------------------------------- client

class NetgdClient(object):
    def __init__(self, host=DEFAULT_HOST, port=DEFAULT_PORT, timeout=30.0, retries=3, range_bytes=DEFAULT_RANGE,
                 put_bytes=PUT_RANGE, keep_alive=True, put_inflight=None):
        self.host = host
        self.port = int(port)
        self.timeout = timeout
        self.retries = retries
        self.range_bytes = min(int(range_bytes), MAX_RANGE)
        self.put_bytes = min(int(put_bytes), MAX_RANGE)
        self.keep_alive = keep_alive
        # R238: PUT ranges in flight; None = what the DC's /api/info says (NETGD_PUT_INFLIGHT overrides, 1 = off)
        if put_inflight is None and os.environ.get("NETGD_PUT_INFLIGHT", "").strip():
            try:
                put_inflight = int(os.environ["NETGD_PUT_INFLIGHT"])
            except ValueError:
                put_inflight = None
        self.put_inflight = put_inflight
        self._depth = None
        self.poll_s = 0.5          # job polling interval
        self.backoff_s = 0.5
        self._local = threading.local()

    def __repr__(self):
        return "NetgdClient(%s:%d)" % (self.host, self.port)

    @property
    def upload_bytes(self):
        """the size of one PUT range: range_bytes, at most put_bytes (16 KiB: see the top)"""
        return max(1, min(self.range_bytes, self.put_bytes))

    def put_depth(self):
        """R238: how many PUT ranges go on one connection before the first answer is read (1 = one at a time, as
        before).  put_inflight if given, else the DC's limits.put_inflight, else 2 for a DC that keeps connections
        (limits.keep_alive: every such build reads pipelined requests in order), else 1.  Asked once per client."""
        if self._depth is None:
            if not self.keep_alive:
                d = 1
            elif self.put_inflight is not None:
                d = self.put_inflight
            else:
                try:
                    lim = self.info().get("limits") or {}
                except NetgdError:
                    return 1                # asked again next time
                if not isinstance(lim, dict):
                    lim = {}
                d = lim.get("put_inflight")
                if not isinstance(d, int) or isinstance(d, bool):
                    d = PUT_INFLIGHT if lim.get("keep_alive") is True else 1
            self._depth = max(1, min(int(d), PUT_INFLIGHT_MAX))
        return self._depth

    # ---- transport

    def close(self):
        """close this thread's kept connection (the others close when their threads end)"""
        conn = getattr(self._local, "conn", None)
        self._local.conn = None
        if conn is not None:
            conn.close()

    def _conn(self, timeout):
        """this thread's connection (new or kept) and whether it was kept from an earlier request"""
        conn = getattr(self._local, "conn", None) if self.keep_alive else None
        if conn is not None and conn.sock is not None:
            conn.timeout = timeout
            conn.sock.settimeout(timeout)
            return conn, True
        if conn is not None:
            conn.close()
        conn = http.client.HTTPConnection(self.host, self.port, timeout=timeout)
        conn.connect()
        try:
            conn.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)    # each range answered at once
        except OSError:
            pass
        if self.keep_alive:
            self._local.conn = conn
        return conn, False

    def _once(self, method, path, query=None, body=None, headers=None, timeout=None):
        url = path + ("?" + urlencode(query) if query else "")
        for attempt in (0, 1):
            conn = None
            got_answer = False
            try:
                conn, kept = self._conn(timeout or self.timeout)
                conn.putrequest(method, url, skip_accept_encoding=True)
                hdrs = {"Connection": "keep-alive" if self.keep_alive else "close", "User-Agent": "netgd/" + __version__}
                if headers:
                    hdrs.update(headers)
                if body is not None or method in ("PUT", "POST", "PATCH"):
                    hdrs["Content-Length"] = str(len(body) if body is not None else 0)
                for k, v in hdrs.items():
                    conn.putheader(k, v)
                if body and len(body) <= CHUNK:
                    conn.endheaders(bytes(body))        # head and a 16 KiB range in one send
                else:
                    conn.endheaders()
                    if body:
                        mv = memoryview(body)
                        for i in range(0, len(mv), CHUNK):
                            conn.send(mv[i:i + CHUNK])
                resp = conn.getresponse()
                got_answer = True
                data = resp.read()
                if resp.will_close or not self.keep_alive:
                    self._drop(conn)
                return Response(resp.status, dict((k.lower(), v) for k, v in resp.getheaders()), data)
            except (OSError, http.client.HTTPException) as e:
                if conn is not None:
                    self._drop(conn)
                # a kept connection the DC had already closed (its idle limit): once more on a new one.  Nothing
                # answered, so the DC either never saw the request or a range comes back as offset_mismatch.
                if (attempt == 0 and conn is not None and kept and not got_answer
                        and isinstance(e, (http.client.RemoteDisconnected, ConnectionResetError, ConnectionAbortedError,
                                           BrokenPipeError))):
                    continue
                raise ConnectError("%s:%d %s %s: %s" % (self.host, self.port, method, path, e or type(e).__name__))

    def _drop(self, conn):
        conn.close()
        if getattr(self._local, "conn", None) is conn:
            self._local.conn = None

    def raw(self, method, path, query=None, body=None, headers=None, timeout=None, retry=False):
        """One request; retried on ConnectError when retry=True.  Returns Response (any status)."""
        tries = self.retries + 1 if retry else 1
        for n in range(tries):
            try:
                return self._once(method, path, query, body, headers, timeout)
            except ConnectError:
                if n + 1 >= tries:
                    raise
                time.sleep(self.backoff_s * (2 ** n))

    def request(self, method, path, query=None, body=None, headers=None, json_body=None, timeout=None, retry=None,
                on_approval=None, wait_approval=True):
        """Request -> parsed JSON (or Response for binary answers).  Raises the typed error for 4xx/5xx and
        settles a 202 approval (calls on_approval(info) once, then waits for the DC)."""
        if json_body is not None:
            body = json.dumps(json_body).encode("utf-8")
            headers = dict(headers or {}, **{"Content-Type": "application/json"})
        if retry is None:
            retry = method == "GET"
        r = self.raw(method, path, query, body, headers, timeout, retry)
        return self._answer(r, method, path, on_approval, wait_approval)

    def _answer(self, r, method, path, on_approval=None, wait_approval=True):
        """an answer as request() returns it: the typed error raised, a 202 approval settled"""
        if r.status >= 400:
            raise error_from(r.status, _safe_json(r), "%s %s" % (method, path))
        if (r.header("content-type") or "").startswith("application/json"):
            j = r.json()
            if r.status == 202 and j.get("pending") == "approval" and wait_approval:
                if on_approval:
                    on_approval(j)
                return self.wait_approval(j.get("approval"), timeout=_expires(j.get("expires_s")) + 30)
            return j
        return r

    # ---- info / session

    def info(self, timeout=None, retry=None):
        return self.request("GET", "/api/info", timeout=timeout, retry=retry)

    def ping(self, timeout=2.0):
        try:
            self._once("GET", "/api/info", timeout=timeout)
            return True
        except (NetgdError, OSError):
            return False

    def session_arm(self):
        return self.request("POST", "/api/session/arm", retry=True, timeout=60)

    def session_end(self, abort=False, exit=False):
        return self.request("POST", "/api/session/end", json_body={"abort": bool(abort), "exit": bool(exit)})

    # ---- jobs, approvals, events

    def job(self, job_id):
        return self.request("GET", "/api/jobs/%s" % quote(str(job_id)))

    def cancel_job(self, job_id):
        return self.request("DELETE", "/api/jobs/%s" % quote(str(job_id)))

    def wait_job(self, job_id, progress=None, timeout=None):
        """Poll until the job leaves running/pulling/verifying.  progress(job) is called on every poll."""
        end = time.monotonic() + timeout if timeout else None
        while True:
            j = self.job(job_id)
            if progress:
                progress(j)
            if j.get("state") not in ("running", "pulling", "verifying"):
                return j
            if end and time.monotonic() > end:
                raise JobFailed("job %s: still %s after %ss" % (job_id, j.get("state"), timeout), 0, "timeout", j)
            time.sleep(self.poll_s)

    def approval(self, approval_id):
        return self.request("GET", "/api/approvals/%s" % quote(str(approval_id)))

    def events(self, since=None, timeout=25):
        q = {} if since is None else {"since": since, "timeout": timeout}
        return self.request("GET", "/api/events", query=q, timeout=(timeout or 0) + 15)

    def wait_approval(self, approval_id, timeout=None, on_approval=None):
        """Wait for the DC A/B press.  Returns the operation's result; raises Denied / Expired / its error."""
        end = time.monotonic() + (timeout or 120)
        seq = self.events().get("seq", 0)
        while True:
            a = self.approval(approval_id)
            st = a.get("state")
            if st in ("done", "denied", "expired"):
                if a.get("error") or (a.get("status") or 200) >= 400:
                    raise error_from(a.get("status") or 403, a.get("error") or {"error": st}, "approval %s" % approval_id)
                return a.get("result") or {}
            left = end - time.monotonic()
            if left <= 0:
                raise ApprovalTimeout("no answer from the Dreamcast for approval %s" % approval_id, 0, "timeout", a)
            ev = self.events(since=seq, timeout=max(1, min(25, int(left))))
            seq = ev.get("seq", seq)

    # ---- SD: reading

    def ls(self, path="/", classify=False, titles=False):
        """All entries of a folder (pages joined).  titles=True adds the game title (IP.BIN / name.txt, or null) to
        every folder: costly on the DC (a .gdi read + a sector per uncached folder, under the SD lock), so only for
        an explicit request (`netgd ls --titles`); the GUI asks sd_title() folder by folder in the background."""
        out, start = [], 0
        while True:
            q = {"path": path, "start": start, "limit": 512, "classify": int(bool(classify))}
            if titles:
                q["titles"] = 1
            j = self.request("GET", "/api/sd/ls", q)
            page = j.get("entries") or []
            for e in page:
                check_entry_name(e.get("name") if isinstance(e, dict) else None, path)
            out.extend(page)
            start += len(page)
            if not page or start >= j.get("total", 0):
                return out
            if start > MAX_DIR_ENTRIES:
                raise ProtocolError("%s: more than %d entries in one folder" % (path, MAX_DIR_ENTRIES))

    def stat(self, path):
        return self.request("GET", "/api/sd/stat", {"path": path})

    def sd_title(self, path, timeout=None, retry=None):
        """GET /api/sd/title: {"path", "title", "source", "image", "kind", "ipbin", "name_txt"} of one folder"""
        return self.request("GET", "/api/sd/title", {"path": path}, timeout=timeout, retry=retry)

    def exists(self, path):
        try:
            self.stat(path)
            return True
        except NotFound:
            return False

    def statfs(self, exact=False):
        return self.request("GET", "/api/sd/statfs", {"exact": int(bool(exact))}, timeout=120 if exact else None)

    def probe(self, path):
        return self.request("GET", "/api/sd/probe", {"path": path})

    def read_range(self, path, offset, length):
        """-> (data, file_size).  The range CRC is checked; a bad range is fetched again."""
        last = None
        for n in range(self.retries + 1):
            r = self.raw("GET", "/api/sd/file", {"path": path, "offset": offset, "length": length}, retry=True)
            if r.status >= 400:
                raise error_from(r.status, _safe_json(r), "GET %s" % path)
            want = r.header("x-crc32")
            try:
                want_crc = None if want is None else int(want, 16)
                size = int(r.header("x-file-size", offset + len(r.body)))
            except ValueError:
                raise ProtocolError("GET %s: bad X-CRC32 / X-File-Size header" % path, r.status)
            if len(r.body) > length:
                raise ProtocolError("GET %s: %d bytes answered, %d asked for" % (path, len(r.body), length), r.status)
            if want_crc is None or want_crc == crc32(r.body):
                return r.body, size
            last = "range %d+%d of %s: CRC %08X, expected %s" % (offset, length, path, crc32(r.body), want)
            time.sleep(self.backoff_s)
        raise ProtocolError(last)

    def read_file(self, path, out, offset=0, length=None, progress=None):
        """Copy [offset, offset+length) of an SD file into the binary file object `out`.  Returns bytes copied."""
        done, pos, size = 0, offset, None
        while True:
            want = self.range_bytes if length is None else min(self.range_bytes, length - done)
            if want <= 0 and length is not None:
                break
            data, size = self.read_range(path, pos, want)
            out.write(data)
            done += len(data)
            pos += len(data)
            if progress:
                progress(done, (size - offset) if length is None else length)
            if not data or pos >= size:
                break
        return done

    def get_file(self, path, local, progress=None):
        with open(local, "wb") as f:
            return self.read_file(path, f, progress=progress)

    # ---- SD: writing

    def _put_query(self, path, offset, size, data, overwrite, force, file_crc):
        q = {"path": path, "offset": offset, "size": size}
        timeout = None
        if offset == 0 and size >= PUT_CONTIG_MIN:
            q["contig"] = 1         # "I wait for the allocation" (an older netgd-mgr ignores it)
            timeout = max(self.timeout, IMAGE_BEGIN_TIMEOUT)
        if overwrite:
            q["overwrite"] = 1
        if force:
            q["force"] = 1
        h = {"X-CRC32": crc_hex(crc32(data)), "Content-Type": "application/octet-stream"}
        if file_crc is not None:
            h["X-File-CRC32"] = crc_hex(file_crc)
        return q, h, timeout

    def _put_range(self, path, offset, size, data, overwrite, force, file_crc, on_approval):
        q, h, timeout = self._put_query(path, offset, size, data, overwrite, force, file_crc)
        return self.request("PUT", "/api/sd/file", q, data, h, timeout=timeout, retry=False, on_approval=on_approval)

    def put_pipeline(self, depth=None):
        """R238: a pipeline for PUT ranges on a connection of its own (close() it when done); None when the
        depth is 1"""
        depth = self.put_depth() if depth is None else depth
        return PutPipeline(self, depth) if depth > 1 else None

    def write_file(self, path, src, size, overwrite=False, force=False, progress=None, on_approval=None, file_crc=None,
                   resume=False):
        """Upload `size` bytes from src (bytes or a seekable binary file) to the SD path, resumable range by range.
        resume: first ask where an upload of this same path and size that the Dreamcast still holds stopped (one
        1-byte range at offset 1: the DC answers offset_mismatch with its `have`, 0 when it holds none) and go on
        from there.  Returns the final JSON ({"path","size","crc32","complete": true}).
        R238: from offset 1 on, the ranges are pipelined (put_depth); offset 0 (the allocation, a G7 approval) and
        the resume question always go alone.  Every answer is handled as if its range had been sent alone."""
        read = _source_reader(src)
        pipe = self.put_pipeline() if size > 2 * self.upload_bytes else None
        try:
            return self._write_file(path, read, size, overwrite, force, progress, on_approval, file_crc, resume, pipe)
        finally:
            if pipe is not None:
                pipe.close()

    def _write_file(self, path, read, size, overwrite, force, progress, on_approval, file_crc, resume, pipe):
        off, fails = 0, 0
        restart = False         # a resumed upload that fails its whole-file CRC goes again once from 0
        key = (path, size)

        def make(o):
            n = min(self.upload_bytes, size - o)
            data = read(o, n)
            if len(data) != n:
                raise NetgdError("the local file changed while sending (short read at %d)" % o)
            q, h, _ = self._put_query(path, o, size, data, overwrite, force, file_crc if o + n >= size else None)
            return "/api/sd/file", q, h, data

        if resume and size > self.upload_bytes:
            try:
                r = self._put_range(path, 1, size, read(1, 1), overwrite, force, None, on_approval)
                off = int(r.get("have", 0))
            except OffsetMismatch as e:
                off = int(e.body.get("have", 0))
            except (CrcMismatch, ConnectError):
                off = 0
            if not 0 <= off < size:
                off = 0
            if off and progress:
                progress(off, size)
            restart = off > 0
        while True:
            n = min(self.upload_bytes, size - off)
            last = off + n >= size
            try:
                if pipe is not None and off > 0:
                    r = pipe.result(key, off, size, make, on_approval)
                else:
                    data = read(off, n)
                    if len(data) != n:
                        raise NetgdError("the local file changed while sending (short read at %d)" % off)
                    r = self._put_range(path, off, size, data, overwrite, force, file_crc if last else None,
                                        on_approval)
            except OffsetMismatch as e:
                have = int(e.body.get("have", 0))
                # the DC holds no upload: the file may be complete with the answer lost.  Pipelined, that lost
                # answer may be one of the ranges before the last (the last one went in behind it)
                near_end = last or (pipe is not None and off + pipe.depth * self.upload_bytes >= size)
                if have == 0 and near_end and off > 0 and self._already_there(path, size, file_crc, read):
                    return {"path": path, "size": size, "complete": True}
                fails += 1
                if fails > self.retries + 2:
                    raise
                off = have if have <= size else 0
                continue
            except Exists:
                # a retried single-range upload whose first answer was lost: the file may already be complete
                if fails and last and off == 0 and self._already_there(path, size, file_crc, read):
                    return {"path": path, "size": size, "complete": True}
                raise
            except (CrcMismatch, ConnectError):
                fails += 1
                if fails > self.retries:
                    raise
                time.sleep(self.backoff_s)
                continue
            except FileCrcMismatch:
                # the part the DC held from before was not this file's data (the DC has dropped it): once more
                # from the start
                if not restart:
                    raise
                restart = False
                off, fails = 0, 0
                if progress:
                    progress(0, size)
                continue
            fails = 0
            if r.get("complete"):
                if progress:
                    progress(size, size)
                return r
            off = int(r.get("have", off + n))
            if progress:
                progress(off, size)

    def _already_there(self, path, size, file_crc, read):
        """after a lost answer to the last range: is the finished file on the card?"""
        try:
            st = self.stat(path)
        except NotFound:
            return False
        if st.get("size") != size:
            return False
        if file_crc is None:
            c = 0
            for o in range(0, size, 1 << 20):
                c = crc32(read(o, min(1 << 20, size - o)), c)
            file_crc = c
        res = self.verify(path, crc32=file_crc)
        return bool(res.get("ok"))

    def put_file(self, local, path, overwrite=False, force=False, progress=None, on_approval=None):
        size = os.path.getsize(local)
        with open(local, "rb") as f:
            c = 0
            for chunk in iter(lambda: f.read(1 << 20), b""):
                c = crc32(chunk, c)
            return self.write_file(path, f, size, overwrite, force, progress, on_approval, file_crc=c)

    def mkdir(self, path, parents=False):
        return self.request("POST", "/api/sd/mkdir", {"path": path, "parents": int(bool(parents))})

    def rename(self, src, dst, overwrite=False, force=False, on_approval=None):
        return self.request("POST", "/api/sd/rename", json_body={"from": src, "to": dst, "overwrite": bool(overwrite),
                                                                  "force": bool(force)}, on_approval=on_approval)

    def selftag(self, path, remove=False, on_approval=None):
        """POST /api/sd/selftag (spec 9.3): mark the folder `path` (directly under the root, holding netgd-mgr.cdi and
        nothing else) as netgd-mgr's own with NETGD-MGR.TAG, or remove=True: take the mark away.  The Dreamcast asks
        for the A button every time.  Returns {"path", "tagged", "changed", ...}."""
        q = {"path": path}
        if remove:
            q["remove"] = 1
        return self.request("POST", "/api/sd/selftag", q, on_approval=on_approval)

    def delete(self, path, recursive=False, force=False, on_approval=None):
        q = {"path": path}
        if recursive:
            q["recursive"] = 1
        if force:
            q["force"] = 1
        return self.request("DELETE", "/api/sd/file", q, on_approval=on_approval)

    def verify(self, path, crc32=None, progress=None, timeout=None):
        """Start POST /api/sd/verify and wait.  Returns the job's result (raises JobFailed if the job failed)."""
        body = {"path": path}
        if crc32 is not None:
            body["crc32"] = crc_hex(crc32) if isinstance(crc32, int) else crc32
        j = self.request("POST", "/api/sd/verify", json_body=body)
        j = self.wait_job(j["job"], progress, timeout)
        if j.get("state") != "done":
            err = j.get("error") or {"error": "stopped"}
            raise error_from(404 if err.get("error") == "not_found" else 422, err, "verify %s" % path)
        return j.get("result") or {}

    # ---- SD: images (spec 11.3)

    def image_begin(self, manifest_text, sources=None, mode="resume", allow_fragmented=False):
        body = {"manifest": manifest_text, "mode": mode, "allow_fragmented": bool(allow_fragmented)}
        if sources is not None:
            body["sources"] = list(sources)
        return self.request("POST", "/api/sd/image", json_body=body, timeout=IMAGE_BEGIN_TIMEOUT)

    def image_query(self, job_id, index, offset, data):
        """-> (path, query, headers) of PUT .../data for this range"""
        return ("/api/sd/image/%s/data" % quote(str(job_id)), {"index": index, "offset": offset},
                {"X-CRC32": crc_hex(crc32(data)), "Content-Type": "application/octet-stream"})

    def image_put(self, job_id, index, offset, data):
        path, q, h = self.image_query(job_id, index, offset, data)
        return self.request("PUT", path, q, data, h, retry=False)

    def image_pull(self, job_id):
        return self.request("POST", "/api/sd/image/%s/pull" % quote(str(job_id)))

    def image_commit(self, job_id, verify=True):
        return self.request("POST", "/api/sd/image/%s/commit" % quote(str(job_id)), json_body={"verify": bool(verify)})

    # ---- VMU (spec 10)

    def vmu_slots(self):
        return self.request("GET", "/api/vmu").get("slots", [])

    def vmu_list(self, slot):
        """the listing; a file "date" that is not a valid date (a blank or garbled VMU entry, or an older
        netgd-mgr that printed undecodable BCD such as "19fe-..") becomes null (the raw text is kept in dateRaw)"""
        j = self.request("GET", "/api/vmu/%s" % slot)
        if isinstance(j, dict):
            from .vmufs import valid_date
            for f in j.get("files") or []:
                if isinstance(f, dict) and f.get("date") is not None and not valid_date(f.get("date")):
                    f["dateRaw"], f["date"] = f["date"], None
        return j

    def vmu_check(self, slot):
        return self.request("GET", "/api/vmu/%s/check" % slot)

    def _vmu_bytes(self, path, query=None):
        r = self.request("GET", path, query)
        if isinstance(r, dict):
            raise ProtocolError("%s: expected binary data" % path)
        return r.body, (r.header("etag") or "").strip('"')

    def vmu_image(self, slot):
        """-> (128 KiB bytes, etag)"""
        return self._vmu_bytes("/api/vmu/%s/image" % slot)

    def vmu_file(self, slot, name, fmt="dci"):
        """-> (bytes, etag)"""
        return self._vmu_bytes("/api/vmu/%s/file/%s" % (slot, quote(name, safe="")), {"fmt": fmt})

    def vmu_put_image(self, slot, data, etag, on_approval=None):
        return self.request("PUT", "/api/vmu/%s/image" % slot, None, bytes(data),
                            {"If-Match": '"%s"' % etag, "Content-Type": "application/octet-stream"},
                            on_approval=on_approval)

    def vmu_put_file(self, slot, name, data, etag, fmt="dci", overwrite=False, type_="data", protected=False,
                     keep_date=False, on_approval=None):
        q = {"fmt": fmt, "overwrite": int(bool(overwrite)), "keep_date": int(bool(keep_date))}
        if fmt == "raw":
            q.update(type=type_, protected=int(bool(protected)))
        return self.request("PUT", "/api/vmu/%s/file/%s" % (slot, quote(name, safe="")), q, bytes(data),
                            {"If-Match": '"%s"' % etag, "Content-Type": "application/octet-stream"},
                            on_approval=on_approval)

    def vmu_delete(self, slot, name, etag, on_approval=None):
        return self.request("DELETE", "/api/vmu/%s/file/%s" % (slot, quote(name, safe="")), None, None,
                            {"If-Match": '"%s"' % etag}, on_approval=on_approval)

    def vmu_copy(self, slot, to, etag, names=None, on_approval=None):
        body = {"to": to}
        if names is not None:
            body["names"] = list(names)
        return self.request("POST", "/api/vmu/%s/copy" % slot, json_body=body, headers={"If-Match": '"%s"' % etag},
                            on_approval=on_approval)


# ---------------------------------------------------------------- R238: pipelined PUT ranges

class _PipeConn(object):
    """One raw HTTP/1.1 keep-alive connection that may have several requests out before their answers are read
    (http.client refuses that).  One buffered reader for the connection's whole life, so bytes of a later answer
    are never lost between two answers."""

    def __init__(self, host, port, timeout):
        self.sock = socket.create_connection((host, port), timeout=timeout)
        try:
            self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        except OSError:
            pass
        self.rf = self.sock.makefile("rb")
        h = "[%s]" % host if ":" in host and not host.startswith("[") else host
        self.host_hdr = h if int(port) == 80 else "%s:%d" % (h, int(port))

    def send(self, method, url, headers, body):
        lines = ["%s %s HTTP/1.1" % (method, url), "Host: " + self.host_hdr]
        lines += ["%s: %s" % kv for kv in headers.items()]
        lines.append("Content-Length: %d" % len(body))
        head = ("\r\n".join(lines) + "\r\n\r\n").encode("latin-1")
        if len(body) <= CHUNK:
            self.sock.sendall(head + bytes(body))          # head and a 16 KiB range in one send, as _once
        else:
            self.sock.sendall(head)
            mv = memoryview(body)
            for i in range(0, len(mv), CHUNK):
                self.sock.sendall(mv[i:i + CHUNK])

    def read(self):
        """-> (Response, the DC closes after it).  OSError / ValueError when the answer is cut or not HTTP."""
        line = self.rf.readline(4096)
        if not line:
            raise ConnectionAbortedError("connection closed before the answer")
        parts = line.decode("latin-1").split(None, 2)
        if len(parts) < 2 or not parts[0].startswith("HTTP/1."):
            raise ValueError("not an HTTP answer: %r" % line[:40])
        status = int(parts[1])
        headers = {}
        for _ in range(100):
            h = self.rf.readline(8192)
            if not h:
                raise ConnectionAbortedError("connection closed in the answer's head")
            if h in (b"\r\n", b"\n"):
                break
            k, _, v = h.decode("latin-1").partition(":")
            headers[k.strip().lower()] = v.strip()
        else:
            raise ValueError("answer head too long")
        n = int(headers.get("content-length", "0"))
        if n < 0 or n > MAX_RANGE + (1 << 20):
            raise ValueError("bad Content-Length %d" % n)
        body = self.rf.read(n) if n else b""
        if len(body) != n:
            raise ConnectionAbortedError("connection closed in the answer's body")
        close = headers.get("connection", "").lower() == "close" or parts[0] == "HTTP/1.0"
        return Response(status, headers, body), close

    def close(self):
        for c in (self.rf, self.sock):
            try:
                c.close()
            except OSError:
                pass


class PutPipeline(object):
    """R238: PUT ranges of one upload with up to `depth` of them sent before the first one's answer is read.

    result(key, off, end, make) returns the answer to the range at `off` exactly as client.request() would for that
    range alone (the typed error raised, JSON returned), after sending it and the ranges behind it up to `end` if they
    are not on their way yet.  make(o) -> (path, query, headers, body) builds the range at o; the ranges are
    contiguous (the next starts where the body before ends).  The ranges in flight belong to `key` (one upload / one
    image file) and start at `off`; when that does not hold (another key, an offset the DC asked for after an error,
    a `have` other than expected) the connection is closed first and sending starts again from `off`.  Any answer
    other than a success (an error, a dropped or cut connection, a 202) also closes it: what was sent behind that
    range was meant for the offsets after it, which the DC then answers with offset_mismatch, ignores (closed), or
    has already taken (a lost answer: the caller's next range comes back as offset_mismatch with the DC's `have`)."""

    def __init__(self, client, depth):
        self.client = client
        self.depth = max(1, int(depth))
        self.conn = None
        self.key = None
        self.inflight = []          # [(offset, length, path)] in the order sent
        self.next_off = 0
        self.idle_at = 0.0          # when the connection last had nothing in flight
        self.most = 0               # the most ranges that were in flight at once (tests, diagnostics)

    def close(self):
        if self.conn is not None:
            self.conn.close()
        self.conn = None
        self.inflight = []

    def result(self, key, off, end, make, on_approval=None):
        c = self.client
        if key != self.key or (self.inflight and self.inflight[0][0] != off):
            if self.inflight:
                self.close()
            self.key = key
        # a kept connection with nothing in flight that the DC has closed meanwhile (idle, or its handler given to a
        # waiting connection) is opened again once without an error, as _once does
        reused = False
        if not self.inflight:
            self.next_off = off
            if self.conn is not None and time.monotonic() - self.idle_at > PIPE_IDLE_S:
                self.close()        # the DC drops a connection idle for 5 s (MGR_KEEPALIVE_IDLE_MS): a new one
            reused = self.conn is not None
        while True:
            try:
                while len(self.inflight) < self.depth and self.next_off < end:
                    o = self.next_off
                    path, q, h, body = make(o)
                    if not body:
                        break
                    if self.conn is None:
                        self.conn = _PipeConn(c.host, c.port, c.timeout)
                    hdrs = {"Connection": "keep-alive", "User-Agent": "netgd/" + __version__}
                    hdrs.update(h)
                    self.conn.send("PUT", path + "?" + urlencode(q), hdrs, body)
                    self.inflight.append((o, len(body), path))
                    self.next_off = o + len(body)
                    self.most = max(self.most, len(self.inflight))
                if not self.inflight:
                    raise NetgdError("nothing to send at %d" % off)
                path = self.inflight.pop(0)[2]
                r, closing = self.conn.read()
                break
            except (ConnectionError, EOFError) as e:
                self.close()
                if reused:
                    # nothing answered on the old connection: the DC took none of it, or (closed after taking a
                    # range) answers the resend with offset_mismatch and its have
                    reused = False
                    self.next_off = off
                    continue
                raise ConnectError("%s:%d PUT (pipelined): %s" % (c.host, c.port, e or type(e).__name__))
            except (OSError, ValueError) as e:
                self.close()
                raise ConnectError("%s:%d PUT (pipelined): %s" % (c.host, c.port, e or type(e).__name__))
            except BaseException:
                self.close()
                raise
        if r.status not in (200, 201) and not closing:
            # the answers to the ranges behind it: the DC may have taken one of them (the range it asked for after
            # an error, or the next one after a lost answer).  The last success among them is where the DC is; with
            # none, this range's error stands.  Throwing them away unread made every resend after a lost answer
            # meet its own "behind" range (offset_mismatch, again and again).
            later = None
            try:
                self.conn.sock.settimeout(min(c.timeout, PIPE_DRAIN_S))   # a DC that never answers them
            except OSError:
                pass
            while self.inflight:
                o = self.inflight.pop(0)
                try:
                    a, closing = self.conn.read()
                except (OSError, ValueError):
                    break
                if a.status in (200, 201):
                    later, path = a, o[2]
                if closing:
                    break
            if later is not None:
                r = later
            closing = True
        if closing or r.status not in (200, 201):
            self.close()
        elif not self.inflight:
            self.idle_at = time.monotonic()
        try:
            return c._answer(r, "PUT", path, on_approval)
        except BaseException:
            self.close()
            raise


def _expires(v, default=60.0, most=600.0):
    """`expires_s` of a 202 answer, kept inside sane limits (a wrong value must not block the caller for hours)"""
    try:
        v = float(v)
    except (TypeError, ValueError):
        return default
    return min(max(v, 1.0), most) if v == v else default


def _safe_json(r):
    try:
        return r.json()
    except ProtocolError:
        return {"message": r.body[:200].decode("latin-1", "replace")}


__all__ = ["NetgdClient", "NetgdError", "ConnectError", "ProtocolError", "ERRORS", "error_from", "crc32", "crc_hex",
           "CHUNK", "DEFAULT_RANGE", "MAX_RANGE"] + [c.__name__ for c in set(ERRORS.values())]
