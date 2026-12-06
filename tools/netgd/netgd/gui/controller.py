"""The presenter: user actions in, backend calls on a worker, results out to a passive view.  No Qt here.

The view (window.MainWindow, or a fake in the tests) implements the methods listed in `View`.  The runner runs a
callable off the UI thread and delivers callbacks on the UI thread (`QtRunner` in workers.py; `SyncRunner` here runs
inline for the tests).  One operation at a time: the Dreamcast serves one request stream, and a second request while
a send runs would only queue behind it.
"""

import os
import threading
import time

from .. import renumber as rn
from . import backend as b
from . import models as m
from .i18n import tr


class View(object):
    """what the controller calls; every method runs on the UI thread"""
    def confirm(self, title, text): return False
    def info(self, text): pass
    def error(self, text): pass
    def ask_text(self, prompt, default=""): return None
    def show_connection(self, cv): pass
    def show_sd(self, tree): pass
    def show_vmu(self, views): pass
    def busy(self, on, text=""): pass
    def transfer_started(self, tracker): pass
    def transfer_progress(self, tracker): pass
    def transfer_finished(self, ok, text, resumable): pass
    def approval_wait(self, text): pass
    def approval_done(self): pass
    def open_url(self, url): pass
    def reset_notice(self, text): self.info(text)
    def show_title(self, path, title): pass
    def retranslate_sd(self, tree): self.show_sd(tree)
    def show_vmu_icons(self, slot, infos): pass      # infos: {name: VmsInfo}, or None while they are fetched
    def notify(self, ok, title, text): pass     # a transfer ended: the window shows a notification if not active
    def renumber_dialog(self, plan, titles): return False   # edit the plan, show the preview; True = run it
    def choose(self, title, text, choices): return None     # choices [(key, label)] -> key or None


class SyncRunner(object):
    """runs jobs inline (tests); `post` calls straight through"""

    def submit(self, fn, on_ok, on_err):
        try:
            r = fn()
        except Exception as e:      # noqa: BLE001 - every failure goes to the view as a message
            on_err(e)
        else:
            on_ok(r)

    def post(self, cb):
        cb()


class ThreadRunner(SyncRunner):
    """plain threads; callbacks run on the worker thread (for scripts; the GUI uses workers.QtRunner)"""

    def submit(self, fn, on_ok, on_err):
        t = threading.Thread(target=SyncRunner.submit, args=(self, fn, on_ok, on_err), daemon=True)
        t.start()
        return t


class Controller(object):
    def __init__(self, backend, view, runner=None, settings=None, url_probe=None, starter=None):
        self.backend = backend
        self.view = view
        self.runner = runner or SyncRunner()
        self.settings = settings or m.Settings(path=os.devnull)
        self.url_probe = url_probe or _probe_url
        self.starter = starter or _start_workbench
        self.state = b.ConnState()
        self.tree = None
        self.vmus = []
        self.busy = False
        self.connecting = False
        self.progress = None            # Progress of the running operation
        self.last_send = None           # (method, args) of a stopped send, for Resume
        self.host = self.settings["host"]
        self._end_after = False
        self._polling = False
        self.hint = None                # "offline" (auto-connect found nothing) / "reset" (session ended)
        self.probing = False            # the auto-connect probe at start is out (buttons stay usable)
        self._probe_gen = 0
        self._titles = {}               # folder -> (signature, title) from GET /api/sd/title
        self._title_queue = []
        self._title_gen = 0
        self._title_inflight = False
        self._icons = {}                # VMU slot -> (etag, {name: VmsInfo}) (gui-fw-vmu)
        self._icon_queue = []
        self._icon_inflight = False

    # ------------------------------------------------------------------------------------------------ plumbing
    def _conn_view(self):
        return m.ConnectionView(self.state, busy=self.busy, connecting=self.connecting, hint=self.hint,
                                probing=self.probing)

    def _refresh_conn(self):
        self.view.show_connection(self._conn_view())

    def retranslate(self):
        """the UI language changed (i18n.set_language): hand the view freshly translated view-models.  Nothing is
        fetched again and a running operation goes on (its progress texts use the new language from now on)."""
        if self.tree is not None:
            self.tree.retranslate()
            self.view.retranslate_sd(self.tree)
        if self.vmus:
            self.vmus = [m.VmuView(v.slot) for v in self.vmus]
            self.view.show_vmu(self.vmus)
        self._refresh_conn()

    def _run(self, fn, on_ok=None, busy_text="", progress=None, on_err=None, quiet=False):
        """run fn() on the runner; False when another operation is running.  quiet: no error dialog"""
        if self.busy:
            self.view.error(tr("err.busy"))
            return False
        self.busy = True
        self.progress = progress
        self.view.busy(True, busy_text)
        self._refresh_conn()

        def ok(r):
            self._finish()
            if on_ok:
                on_ok(r)

        def err(e):
            self._finish()
            if not quiet:
                self._handle_error(e)
            if on_err:
                on_err(e)

        self.runner.submit(fn, ok, err)
        return True

    def _finish(self):
        self.busy = False
        self.progress = None
        self.view.busy(False)
        self.view.approval_done()
        self._refresh_conn()
        if self._end_after:
            self.runner.post(self._end_now)
        elif self._title_queue and not self._title_inflight:
            self.runner.post(self._title_next)
        elif self._icon_queue and not self._icon_inflight:
            self.runner.post(self._icon_next)

    def _handle_error(self, e):
        if isinstance(e, b.NetworkDown):
            self.state = b.ConnState(False, False, self.host)
        elif isinstance(e, b.RearmNeeded):
            self.state = b.ConnState(self.state.connected, False, self.host, self.state.app)
        self._refresh_conn()
        if isinstance(e, b.Cancelled):
            return
        if isinstance(e, b.RearmNeeded) and self.state.connected:
            if self.view.confirm(tr("conn.arm.off"), m.error_message(e, self.host) + "\n\n" + tr("rearm.ask")):
                self.runner.post(self.rearm)
            return
        self.view.error(m.error_message(e, self.host))

    def rearm(self):
        def done(st):
            self.state = st
            self._refresh_conn()
            self.view.info(tr("rearm.done"))
            if self.tree is None:       # the lists were never filled (connected while the session was ended / lost)
                self.runner.post(self.refresh_all)
        return self._run(self.backend.rearm, done)

    def _make_progress(self, tracker=None):
        p = b.Progress()
        post = self.runner.post

        last = [0.0]

        def report(done, total, text):
            now = time.monotonic()
            if tracker is not None and (now - last[0] >= 0.1 or done >= total):
                last[0] = now
                def upd():
                    tracker.update(done, total, text)
                    self.view.transfer_progress(tracker)
                post(upd)

        def waiting(text):
            post(lambda: self.view.approval_wait(tr("vmu.approve.text", what=text)))

        p.on_report, p.on_waiting = report, waiting
        return p

    def cancel(self):
        if self.progress is not None:
            self.progress.cancel()

    def _xfer_end(self, ok, text, resumable=False, tracker=None, cancelled=False):
        """a transfer (send, put, download, install) ended: the bar's last text (with size / time / average speed
        when it went through) and, unless switched off or cancelled here, a notification"""
        stats = tracker.summary() if (ok and tracker is not None) else ""
        self.view.transfer_finished(ok, "%s  %s" % (text, stats) if stats else text, resumable)
        if not cancelled and self.settings["notify"] != "0":
            self.view.notify(ok, tr("notify.ok" if ok else "notify.err"), "%s\n%s" % (text, stats) if stats else text)

    # ------------------------------------------------------------------------------------------------ session
    def set_host(self, host):
        self.host = host.strip() or self.settings["host"]
        self.settings["host"] = self.host

    def _remember_host(self):
        """the last address that answered is the one shown at the next start"""
        self.settings["host"] = self.host
        if getattr(self.settings, "path", os.devnull) == os.devnull:
            return
        try:
            self.settings.save()
        except OSError:
            pass

    def connect(self, host=None, quiet=False):
        """quiet (auto-connect at start): nothing answering is not an error, the status line says what to do"""
        if self.busy and self.connecting:
            return False                # a connect is already on its way: no "busy" dialog for a second click
        if host is not None:
            self.set_host(host)
        if not quiet:
            self._cancel_probe()
        self.connecting = True

        def done(st):
            self.connecting = False
            self.hint = None
            self.state = st
            self._remember_host()
            self._refresh_conn()
            self.refresh_all()

        def failed(e):
            self.connecting = False
            if quiet:
                self.state = b.ConnState(False, False, self.host)
                self.hint = "offline"
            self._refresh_conn()

        return self._run(lambda: self.backend.connect(self.host), done, tr("conn.state.connecting"), on_err=failed,
                         quiet=quiet)

    def auto_connect(self):
        """at start: one short GET /api/info (backend.probe_host, ~2.5 s, no retries) on the saved address in the
        background; only when something answers, the normal connect.  Nothing is blocked meanwhile: 接続 and 起動
        stay usable, and pressing one of them makes the probe's answer be ignored."""
        if self.busy or self.state.connected:
            return False
        self._probe_gen += 1
        gen, host = self._probe_gen, self.host
        self.probing = True
        self._refresh_conn()

        def done(alive):
            if gen != self._probe_gen:
                return                  # the user connected / started meanwhile
            self.probing = False
            if alive and not self.busy and not self.state.connected:
                self.connect(host, quiet=True)
                return
            if not self.state.connected:
                self.state = b.ConnState(False, False, self.host)
                self.hint = "offline"
            self._refresh_conn()

        self.runner.submit(lambda: self.backend.probe_host(host), done, lambda _e: done(False))
        return True

    def _cancel_probe(self):
        self._probe_gen += 1
        self.probing = False

    def launch(self, host=None):
        if host is not None:
            self.set_host(host)
        self._cancel_probe()
        p = self._make_progress()

        def done(st):
            self.hint = None
            self.state = st
            self._remember_host()
            self._refresh_conn()
            self.refresh_all()

        return self._run(lambda: self.backend.launch(self.host, p), done, tr("conn.launching"), progress=p)

    def end_session(self):
        if not self.view.confirm(tr("conn.end"), tr("conn.end.confirm")):
            return False
        if self.busy:       # stop the running operation first; _finish() ends the session after it
            self._end_after = True
            self.cancel()
            return True
        return self._end_now()

    def _end_now(self):
        self._end_after = False

        def done(_r):
            self.state = b.ConnState(False, False, self.host)
            self.tree = None
            self._stop_titles()
            self.hint = "reset"
            self._refresh_conn()
            self.view.reset_notice(tr("conn.end.done"))

        return self._run(self.backend.end_session, done)

    def poll_state(self):
        """status refresh for the timer, on the runner (never blocks the UI); skipped while an operation runs"""
        if self.busy or self._polling or not self.state.connected:
            return False
        self._polling = True

        def ok(st):
            self._polling = False
            if not self.busy:
                self.state = st
                self._refresh_conn()

        def err(_e):
            self._polling = False
            if not self.busy:
                self.state = b.ConnState(False, False, self.host)
                self._refresh_conn()

        self.runner.submit(self.backend.state, ok, err)
        return True

    def refresh_all(self):
        def work():
            return self.backend.list_sd(), self.backend.vmu_slots()

        def done(r):
            listing, slots = r
            self._show_sd(listing)
            self._show_vmu(slots)

        return self._run(work, done)

    # ------------------------------------------------------------------------------------------------ SD
    def _show_sd(self, listing):
        for e in listing.root:          # titles already fetched for an unchanged folder
            got = self._titles.get(e.path)
            if got is not None and got[0] == _folder_sig(e) and got[1]:
                e.title = got[1]
        self.tree = m.SdTree(listing)
        self.view.show_sd(self.tree)
        self._start_titles(listing)

    # ------------------------------------------------------------------------------------------------ titles
    # The game title of each folder (GET /api/sd/title: IP.BIN, else name.txt) costs the DC a .gdi read and a
    # sector read under its SD lock when the folder is not in its cache.  So: one folder at a time, in the
    # background after the listing, never while an operation runs (paused, resumed by _finish), dropped when a new
    # listing comes, and a folder whose contents did not change is not asked again.
    def _start_titles(self, listing):
        self._title_gen += 1
        self._title_queue = [e for e in listing.root if e.is_dir and e.children
                             and self._titles.get(e.path, (None,))[0] != _folder_sig(e)]
        if not self._title_inflight:
            self._title_next()

    def _stop_titles(self):
        self._title_gen += 1
        self._title_queue = []

    def _title_next(self):
        if self._title_inflight or not self._title_queue or self.busy or not self.state.connected:
            if not self._title_inflight and not self._title_queue:
                self._icon_next()           # titles first, then VMU icons: one background request at a time
            return
        entry = self._title_queue.pop(0)
        gen, sig = self._title_gen, _folder_sig(entry)
        self._title_inflight = True

        def ok(title):
            self._title_inflight = False
            self._titles[entry.path] = (sig, title)
            if gen == self._title_gen and title and self.tree is not None:
                entry.title = title
                self.view.show_title(entry.path, title)
            self._title_next()

        def err(e):
            self._title_inflight = False
            if isinstance(e, b.Busy):                   # a job on the DC: try this folder again after it
                if gen == self._title_gen:
                    self._title_queue.insert(0, entry)
                return
            if isinstance(e, NotImplementedError) or isinstance(e, b.NetworkDown):
                self._title_queue = []                  # an older netgd-mgr without the API, or the DC is gone
                return
            self._titles[entry.path] = (sig, None)      # this folder has no readable title: go on
            self._title_next()

        self.runner.submit(lambda: self.backend.folder_title(entry.path), ok, err)

    def refresh_sd(self):
        return self._run(self.backend.list_sd, self._show_sd)

    def _then_refresh(self, fn, busy_text="", progress=None, after=None):
        def work():
            r = fn()
            return r, self.backend.list_sd()

        def done(rr):
            r, listing = rr
            self._show_sd(listing)
            if after:
                after(r)
        return self._run(work, done, busy_text, progress)

    def rename(self, entry):
        if not m.can_modify(entry):
            self.view.error(tr("err.protected", path=entry.path if entry else ""))
            return False
        new = self.view.ask_text(tr("sd.rename.prompt"), entry.name)
        if not new or new == entry.name:
            return False
        if not m.valid_sd_name(new):
            self.view.error(tr("sd.invalid_name"))
            return False
        return self._then_refresh(lambda: self.backend.rename(entry.path, new))

    def mkdir(self, parent=None):
        default = self.backend_next_free() if parent is None else ""
        name = self.view.ask_text(tr("sd.mkdir.prompt"), default)
        if not name:
            return False
        if not m.valid_sd_name(name):
            self.view.error(tr("sd.invalid_name"))
            return False
        if parent is None:
            base = ""
        elif parent.is_dir:
            base = parent.path
        else:
            base = parent.path.rsplit("/", 1)[0] if "/" in parent.path else ""
        path = base + "/" + name if base else name
        return self._then_refresh(lambda: self.backend.mkdir(path))

    def backend_next_free(self):
        try:
            return self.backend.next_free_folder()
        except Exception:       # noqa: BLE001
            return ""

    def delete(self, entries):
        ok, locked = m.delete_plan(entries)
        text = m.delete_confirm_text(ok, locked)
        if not ok:
            self.view.error(text)
            return False
        if not self.view.confirm(tr("sd.delete.title"), text):
            return False
        paths = [p for p, _s in ok]
        p = self._make_progress()
        return self._then_refresh(lambda: self.backend.delete(paths, p), progress=p)

    def download(self, entry, dest_dir=None):
        dest = dest_dir or self.settings["download_dir"]
        os.makedirs(dest, exist_ok=True)
        tr_ = m.TransferTracker(entry.path)
        p = self._make_progress(tr_)
        self.view.transfer_started(tr_)

        def done(local):
            self._xfer_end(True, tr("xfer.done", what=local), False, tr_)

        def failed(e):
            self._xfer_end(False, m.error_message(e, self.host), False, cancelled=isinstance(e, b.Cancelled))

        return self._run(lambda: self.backend.download(entry.path, dest, p), done, progress=p, on_err=failed)

    def verify(self, entry):
        tr_ = m.TransferTracker(entry.path)
        p = self._make_progress(tr_)
        self.view.transfer_started(tr_)

        def done(r):
            good, text = r
            self.view.transfer_finished(good, "", False)
            (self.view.info if good else self.view.error)(
                tr("sd.verify.ok" if good else "sd.verify.bad", path=entry.path, text=text))

        def failed(e):
            self.view.transfer_finished(False, m.error_message(e, self.host), False)

        return self._run(lambda: self.backend.verify(entry.path, p), done, progress=p, on_err=failed)

    # ------------------------------------------------------------------------------------------------ sends
    def drop(self, local_paths, target=None, ask=True):
        """files dropped from Explorer onto the tree (target = SdEntry under the cursor or None)"""
        try:
            plan = m.plan_drop(local_paths, target, self.backend.next_free_folder)
        except Exception as e:      # noqa: BLE001
            self.view.error(m.error_message(e, self.host))
            return False
        if plan is None:
            return False
        text = plan.confirm_text()
        clash = self._would_replace(plan)
        if clash:       # send_files replaces files of the same name: say so before the user agrees
            lines = ["", tr("sd.drop.overwrite")] + ["  " + n for n in clash[:20]] + (["  ..."] if len(clash) > 20 else [])
            text += "\n" + "\n".join(lines)
        if ask and not self.view.confirm(tr("xfer.title"), text):
            return False
        return self.start_send(plan)

    def _would_replace(self, plan):
        """names of dropped plain files that already exist in the target folder (FAT names: case-insensitive)"""
        if plan.kind != "files" or self.tree is None:
            return []
        folder = self.tree.find(plan.folder)
        have = {c.name.lower() for c in folder.children if not c.is_dir} if folder is not None else set()
        return [os.path.basename(p) for p in plan.paths if os.path.basename(p).lower() in have]

    def start_send(self, plan, resume=False):
        if plan.kind == "image":
            call = ("send_image", plan.image)
        else:
            call = ("send_files", list(plan.paths))
        self.last_send = (plan, call)
        tracker = m.TransferTracker(plan.folder, model_eta=plan.eta)
        p = self._make_progress(tracker)
        self.view.transfer_started(tracker)
        fn = getattr(self.backend, call[0])

        def work():
            fn(call[1], plan.folder, p, resume)
            return self.backend.list_sd()

        def done(listing):
            self.last_send = None
            self._show_sd(listing)
            self._xfer_end(True, tr("xfer.done", what=plan.folder), False, tracker)

        def failed(e):
            resumable = isinstance(e, (b.Cancelled, b.NetworkDown, b.OpTimeout, b.RearmNeeded))
            if not resumable:
                self.last_send = None
            text = tr("xfer.cancelled") if isinstance(e, b.Cancelled) else m.error_message(e, self.host)
            self._xfer_end(False, text, resumable, cancelled=isinstance(e, b.Cancelled))

        return self._run(work, done, progress=p, on_err=failed)

    def resume(self):
        if self.last_send is None:
            return False
        return self.start_send(self.last_send[0], resume=True)

    def install_mgr(self, cdi_path, folder=None):
        """put netgd-mgr.cdi on the card (`netgd install-mgr`): pick the folder, confirm, send as a background
        transfer, then the Dreamcast asks for A before it marks the folder (NETGD-MGR.TAG)"""
        if not cdi_path:
            return False
        if not cdi_path.lower().endswith(".cdi") or not os.path.isfile(cdi_path):
            self.view.error(tr("mgr.not_cdi", path=cdi_path))
            return False
        if folder is None:
            folder = self.view.ask_text(tr("mgr.folder.prompt"), self.backend_next_free())
            if not folder:
                return False
        folder = folder.strip()
        if not folder.isdigit() or not 2 <= len(folder) <= 4 or int(folder) < 2:
            self.view.error(tr("mgr.folder.bad"))
            return False
        if not self.view.confirm(tr("mgr.install"), tr("mgr.confirm", name=os.path.basename(cdi_path), folder=folder,
                                                       size=m.fmt_size(os.path.getsize(cdi_path)))):
            return False
        tracker = m.TransferTracker(folder, model_eta=m.estimate_seconds(os.path.getsize(cdi_path), 1))
        p = self._make_progress(tracker)
        self.view.transfer_started(tracker)

        def work():
            r = self.backend.install_mgr(cdi_path, folder, p)
            return r, self.backend.list_sd()

        def done(rr):
            r, listing = rr
            self._show_sd(listing)
            text = tr("mgr.installed" if r.get("changed") else "mgr.already", folder=r.get("folder", folder))
            self._xfer_end(True, text, False, tracker)
            self.view.info(text)

        def failed(e):
            text = tr("xfer.cancelled") if isinstance(e, b.Cancelled) else m.error_message(e, self.host)
            self._xfer_end(False, text, False, cancelled=isinstance(e, b.Cancelled))

        return self._run(work, done, progress=p, on_err=failed)

    # ------------------------------------------------------------------------------------------------ renumber
    # Close gaps / move game folders (netgd.renumber): the plan and its preview in a dialog, an explicit OK, a
    # journal on the PC before the first rename, the renames in two phases, stop at the first error and say where
    # every folder is; an unfinished run is finished or undone from its journal.
    def journal_dir(self):
        path = getattr(self.settings, "path", os.devnull)
        if not path or path == os.devnull:
            return rn.default_dir()
        return os.path.dirname(os.path.abspath(path))

    def unfinished_renumber(self):
        return rn.list_journals(self.journal_dir())

    def renumber(self):
        """the 番号の整理 button: an unfinished run first (finish / undo / forget), else the plan dialog"""
        if self.unfinished_renumber():
            return self.renumber_resume()
        if self.tree is None:
            return False
        if not self._conn_view().can_write:
            self.view.error(tr("rn.err.arm"))
            return False
        plan = rn.Plan.from_entries(self.tree.listing.root, fixed=m.rn_fixed)
        if not plan.movable():
            self.view.error(tr("rn.err.none"))
            return False
        titles = {e.name: e.title or "" for e in self.tree.listing.root if e.is_dir}
        if not self.view.renumber_dialog(plan, titles):
            return False
        return self.renumber_run(plan)

    def renumber_run(self, plan, ask=True):
        try:
            plan.check()
        except rn.PlanError as e:
            self.view.error(m.rn_error(e))
            return False
        if not plan.changes():
            self.view.error(tr("rn.err.nochange"))
            return False
        jdir = self.journal_dir()
        if ask and not self.view.confirm(tr("rn.title"), m.rn_confirm_text(plan, jdir)):
            return False
        host = self.host

        def work():
            listing = self.backend.list_sd()
            names = [e.name for e in listing.root]
            # the plan was made on the tree shown: redo it on the card as it is now (a folder gone, a duplicate
            # number or a name made meanwhile -> refused before anything is written)
            fresh = plan.rebase([(e.name, e.is_dir, [(c.name, c.is_dir) for c in (e.children or ())],
                                  e.is_dir and m.rn_fixed(e)) for e in listing.root])
            try:
                j = rn.Journal.create(fresh, jdir, host=host, total_bytes=listing.total)   # before the 1st rename
            except OSError as e:
                raise _JournalError(e)
            try:
                rn.run(j, self.backend.rename, names)
            except rn.PlanError:
                j.data["status"] = "refused"                    # nothing was renamed: not a run to resume
                j.save()
                raise
            return j, self.backend.list_sd()

        def done(rr):
            j, listing = rr
            self._show_sd(listing)
            self.view.info(tr("rn.done", n=len(j.steps)))

        return self._run(work, done, tr("rn.running"), on_err=self._renumber_failed, quiet=True)

    def _renumber_failed(self, e):
        """a run stopped: what happened and where every folder is now"""
        if isinstance(e, rn.RunError):
            cause = e.cause
            if isinstance(cause, b.NetworkDown):
                self.state = b.ConnState(False, False, self.host)
            elif isinstance(cause, b.RearmNeeded):
                self.state = b.ConnState(self.state.connected, False, self.host, self.state.app)
            self._refresh_conn()
            state = m.rn_state_text(e.journal, e.step)
            if not e.saved:
                state += "\n" + tr("rn.state.unsaved")
            self.view.error(tr("rn.failed", error=m.error_message(cause, self.host), state=state))
            if not isinstance(cause, b.NetworkDown):
                self.runner.post(self.refresh_sd)
        elif isinstance(e, rn.PlanError):
            self.view.error(m.rn_error(e))
        elif isinstance(e, _JournalError):
            self.view.error(tr("rn.err.journal", detail=str(e.cause)))
        else:
            self._handle_error(e)

    def renumber_resume(self, journal=None):
        """an unfinished run: finish it, undo it, or forget its journal"""
        if journal is None:
            js = self.unfinished_renumber()
            if not js:
                self.view.info(tr("rn.resume.none"))
                return False
            journal = js[0]
        text = tr("rn.resume.text", when=journal.data.get("created", "?"), n=len(journal.steps),
                  card=m.rn_card_text(journal), state=m.rn_state_text(journal))
        choice = self.view.choose(tr("rn.resume.title"), text, [
            ("forward", tr("rn.resume.forward")), ("undo", tr("rn.resume.undo")), ("forget", tr("rn.resume.forget"))])
        if choice == "forget":
            return self._renumber_forget(journal)
        if choice not in ("forward", "undo"):
            return False
        if not self._conn_view().can_write:
            self.view.error(tr("rn.err.arm"))
            return False

        def checked(listing):
            """the card is read first: another card than the journal's needs an explicit OK"""
            why = rn.card_mismatch(journal, [e.name for e in listing.root], listing.total)
            if why and not self.view.confirm(tr("rn.resume.title"), m.rn_mismatch_text(why)):
                return
            self.runner.post(lambda: self._renumber_continue(journal, choice))

        return self._run(self.backend.list_sd, checked, tr("rn.running"), on_err=self._renumber_failed, quiet=True)

    def _renumber_continue(self, journal, choice):
        def work():
            names = [e.name for e in self.backend.list_sd().root]
            rn.run(journal, self.backend.rename, names, direction=choice)
            return self.backend.list_sd()

        def done(listing):
            self._show_sd(listing)
            self.view.info(tr("rn.done" if choice == "forward" else "rn.undone", n=len(journal.steps)))

        return self._run(work, done, tr("rn.running"), on_err=self._renumber_failed, quiet=True)

    def _renumber_forget(self, journal):
        """drop an unfinished journal (the card is not touched): folders still at a temporary name are named,
        GDmenu does not see them until they are renamed by hand"""
        tmps = journal.at_tmp()
        text = tr("rn.forget.confirm.tmp", names="\n".join("  " + t for t in tmps)) if tmps else tr("rn.forget.confirm")
        if not self.view.confirm(tr("rn.resume.forget"), text):
            return False
        journal.data["status"] = "abandoned"
        try:
            journal.save()
        except OSError as e:
            self.view.error(tr("rn.err.journal", detail=str(e)))
            return False
        self.view.info(tr("rn.resume.forgotten", path=journal.path))
        return True

    # ------------------------------------------------------------------------------------------------ VMU
    def _show_vmu(self, slots):
        self.vmus = [m.VmuView(s) for s in slots]
        self.view.show_vmu(self.vmus)
        self._start_icons(slots)

    # ------------------------------------------------------------------------------------------------ VMU icons
    # The icons and descriptions come from the VMS headers.  netgd-mgr reads no part of a file, so the backend
    # reads each changed VMU's image once (128 KiB) and caches it by the listing's ETag: in the background after
    # the listing, one VMU at a time, after the folder titles, never while an operation runs.
    def _start_icons(self, slots):
        self._icon_queue = []
        for s in slots:
            if not s.present or not s.files:
                continue
            got = self._icons.get(s.slot)
            if got is not None and s.etag and got[0] == s.etag:
                self.view.show_vmu_icons(s.slot, got[1])
            else:
                self.view.show_vmu_icons(s.slot, None)
                self._icon_queue.append((s.slot, s.etag))
        self._icon_next()

    def _icon_next(self):
        if (self._icon_inflight or not self._icon_queue or self.busy or not self.state.connected
                or self._title_inflight or self._title_queue):
            return
        slot, etag = self._icon_queue.pop(0)
        self._icon_inflight = True

        def ok(infos):
            self._icon_inflight = False
            self._icons[slot] = (etag, infos or {})
            self.view.show_vmu_icons(slot, infos or {})
            self._icon_next()

        def err(e):
            self._icon_inflight = False
            if isinstance(e, (NotImplementedError, b.NetworkDown)):
                self._icon_queue = []           # an older backend, or the DC is gone: no icons
                return
            if isinstance(e, b.Busy):
                self._icon_queue.insert(0, (slot, etag))
                return
            self._icons[slot] = (etag, {})      # unreadable now: the fallback icons, no retry until it changes
            self.view.show_vmu_icons(slot, {})
            self._icon_next()

        self.runner.submit(lambda: self.backend.vmu_icons(slot, etag), ok, err)

    def refresh_vmu(self):
        return self._run(self.backend.vmu_slots, self._show_vmu)

    def _vmu_op(self, fn, after_text=None):
        p = self._make_progress()

        def work():
            r = fn(p)
            return r, self.backend.vmu_slots()

        def done(rr):
            r, slots = rr
            self._show_vmu(slots)
            if after_text:
                self.view.info(after_text(r))

        return self._run(work, done, progress=p)

    def vmu_backup(self, slot):
        root = self.settings["history_dir"]
        return self._vmu_op(lambda p: self.backend.vmu_backup(slot, root, p),
                            lambda r: tr("vmu.backup.done", slot=slot, path=r))

    def vmu_restore(self, slot, image_path):
        if not image_path:
            return False
        if not self.view.confirm(tr("vmu.restore"), tr("vmu.restore.confirm", slot=slot, path=image_path)):
            return False
        return self._vmu_op(lambda p: self.backend.vmu_restore(slot, image_path, p))

    def vmu_push(self, slot, file_path):
        if not file_path:
            return False
        if not self.view.confirm(tr("vmu.push"), tr("vmu.push.confirm", slot=slot,
                                                     name=os.path.basename(file_path))):
            return False
        return self._vmu_op(lambda p: self.backend.vmu_push(slot, file_path, p))

    def vmu_delete(self, slot, vf):
        if vf.copy_protect:
            self.view.error(tr("err.protected", path=vf.name))
            return False
        if not self.view.confirm(tr("vmu.delete"), tr("vmu.delete.confirm", slot=slot, name=vf.name,
                                                       blocks=vf.blocks)):
            return False
        return self._vmu_op(lambda p: self.backend.vmu_delete(slot, vf.name, p))

    def open_workbench(self):
        act = m.workbench_action(self.settings, self.url_probe)
        if act[0] == "open":
            self.view.open_url(act[1])
        elif act[0] == "start":
            def work():                 # off the UI thread: start node serve.js, wait until it answers
                self.starter(act[1])
                for _i in range(20):
                    if self.url_probe(act[2]):
                        break
                    time.sleep(0.25)
                return act[2]

            self.runner.submit(work, self.view.open_url, lambda e: self.view.error(m.error_message(e)))
        else:
            self.view.error(tr("vmu.workbench.none"))
            return False
        return True

    # ------------------------------------------------------------------------------------------------ firmware update
    def fw_card_size(self):
        """the size of NETGD.OGF in the SD root from the last listing, or None"""
        if self.tree is None:
            return None
        for r in self.tree.rows:
            e = getattr(r, "entry", None)
            if e is not None and not e.is_dir and e.path.lower() == "netgd.ogf":
                return e.size
        return None

    def fw_prepare(self, on_ready):
        """before the firmware update dialog: netgd-mgr must not run at the same time.  Not connected:
        on_ready(None) at once.  Connected: ask, end the session with a return to dcload-ip, then
        on_ready(<i18n key of what to tell the user>).  False when the user said no or something runs."""
        if self.busy:
            self.view.error(tr("err.busy"))
            return False
        if not self.state.connected:
            on_ready(None)
            return True
        if not self.view.confirm(tr("fw.title"), tr("fw.end_session.ask")):
            return False

        def done(reset_required):
            self.state = b.ConnState(False, False, self.host)
            self.tree = None
            self._stop_titles()
            self.hint = "reset" if reset_required else None
            self._refresh_conn()
            on_ready("fw.end_session.reset" if reset_required else "fw.end_session.dcload")

        return self._run(self.backend.exit_to_dcload, done)


class _JournalError(Exception):
    """the renumber journal could not be written: nothing was renamed"""

    def __init__(self, cause):
        Exception.__init__(self, str(cause))
        self.cause = cause


def _folder_sig(entry):
    """what changes when a folder's image changes: its file names and sizes"""
    return tuple(sorted((c.name.lower(), c.size) for c in entry.children or ()))


def _probe_url(url):
    if not url.startswith("http"):
        return False
    import urllib.request
    try:
        with urllib.request.urlopen(url, timeout=0.5) as r:
            return r.status < 500
    except Exception:       # noqa: BLE001
        return False


def _start_workbench(d):
    import subprocess
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    subprocess.Popen(["node", "serve.js"], cwd=d, creationflags=flags,
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
