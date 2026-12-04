"""Background jobs for the NetGD MCP server: long SD transfers (sd_send_image) and VMU writes that wait for the
A-press on the Dreamcast.  A job runs the blocking backend call on a thread; tools wait on it for a while and
otherwise hand back an id to poll."""

from __future__ import annotations

import itertools
import threading
import time
from typing import Any, Callable, Dict, Optional

from .backend import BackendError
from .sanitize import clean, clean_str


class Job(object):
    def __init__(self, job_id: str, kind: str, summary: Dict[str, Any]):
        self.id = job_id
        self.kind = kind
        self.summary = summary
        self.state = "running"  # running -> done | failed
        self.done_bytes = 0
        self.total_bytes: Optional[int] = None
        self.message = ""
        self.result: Optional[Dict[str, Any]] = None
        self.error: Optional[Dict[str, Any]] = None
        self.approval: Optional[Dict[str, Any]] = None  # the DC's A/B prompt, while one is shown
        self.started = time.time()
        self.finished: Optional[float] = None
        self._event = threading.Event()

    def progress(self, done: int, total: Optional[int], message: str = "") -> None:
        self.done_bytes = int(done)
        if total is not None:
            self.total_bytes = int(total)
        if message:
            self.message = clean_str(str(message), 256)

    def on_approval(self, info: Dict[str, Any]) -> None:
        self.approval = clean(dict(info or {}))
        self.approval.setdefault("asked_at", time.time())

    def wait(self, timeout_s: float) -> bool:
        return self._event.wait(max(0.0, timeout_s))

    @property
    def finished_flag(self) -> bool:
        return self._event.is_set()

    def to_dict(self) -> Dict[str, Any]:
        d: Dict[str, Any] = {
            "job_id": self.id,
            "kind": self.kind,
            "state": self.state,
            "done_bytes": self.done_bytes,
            "total_bytes": self.total_bytes,
            "message": self.message,
            "elapsed_s": round((self.finished or time.time()) - self.started, 1),
        }
        d.update(self.summary)
        if self.total_bytes:
            d["percent"] = round(100.0 * self.done_bytes / self.total_bytes, 1)
        if self.approval is not None:
            d["approval"] = {k: v for k, v in self.approval.items() if k != "asked_at"}
        if self.result is not None:
            d["result"] = self.result
        if self.error is not None:
            d["error"] = self.error
        return d


class JobManager(object):
    def __init__(self, link_lock: threading.Lock, keep: int = 64):
        self._jobs: Dict[str, Job] = {}
        self._order = []
        self._ids = itertools.count(1)
        self._lock = threading.Lock()
        self._link = link_lock  # one DC link: a running job holds it
        self._keep = keep

    def start(self, kind: str, summary: Dict[str, Any], fn: Callable[[Job], Dict[str, Any]],
              prefix: str = "job") -> Job:
        if not self._link.acquire(timeout=0.5):
            raise BackendError("busy", "another NetGD operation is running; poll job_status / vmu_event_status "
                                        "(別の操作が実行中)")
        with self._lock:
            job = Job("%s-%d" % (prefix, next(self._ids)), kind, summary)
            self._jobs[job.id] = job
            self._order.append(job.id)
            while len(self._order) > self._keep:
                old = self._jobs.get(self._order[0])
                if old is not None and not old.finished_flag:
                    break
                self._jobs.pop(self._order.pop(0), None)

        def run():
            try:
                job.result = clean(fn(job) or {})
                job.state = "done"
            except BackendError as e:
                job.state = "failed"
                job.error = clean(dict(e.info, code=e.code, message=e.message))
            except Exception as e:  # keep the server alive; report it
                job.state = "failed"
                job.error = clean({"code": "internal", "message": "%s: %s" % (type(e).__name__, e)})
            finally:
                job.finished = time.time()
                self._link.release()
                job._event.set()

        threading.Thread(target=run, name=job.id, daemon=True).start()
        return job

    def get(self, job_id: str) -> Job:
        with self._lock:
            job = self._jobs.get(job_id)
        if job is None:
            raise BackendError("not_found", "unknown job / event id: %s" % job_id)
        return job

    def running(self):
        with self._lock:
            return [j for j in self._jobs.values() if not j.finished_flag]

    def all(self):
        with self._lock:
            return [self._jobs[i] for i in self._order if i in self._jobs]
