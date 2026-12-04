"""Qt runner: backend calls on a QThreadPool, callbacks delivered on the UI thread through a queued signal."""

from PySide6.QtCore import QObject, QRunnable, QThreadPool, Qt, Signal, Slot


class _Bridge(QObject):
    """lives on the UI thread; `call.emit(cb)` from any thread runs cb() on the UI thread"""
    call = Signal(object)

    def __init__(self):
        QObject.__init__(self)
        self.call.connect(self._run, Qt.QueuedConnection)

    @Slot(object)
    def _run(self, cb):
        cb()


class _Job(QRunnable):
    def __init__(self, fn, on_ok, on_err, bridge):
        QRunnable.__init__(self)
        self.fn, self.on_ok, self.on_err, self.bridge = fn, on_ok, on_err, bridge
        self.setAutoDelete(True)

    def run(self):
        try:
            r = self.fn()
        except Exception as e:      # noqa: BLE001 - shown to the user by the controller
            self.bridge.call.emit(lambda e=e: self.on_err(e))
        else:
            self.bridge.call.emit(lambda r=r: self.on_ok(r))


class QtRunner(object):
    def __init__(self):
        self.bridge = _Bridge()
        self.pool = QThreadPool()
        self.pool.setMaxThreadCount(2)

    def submit(self, fn, on_ok, on_err):
        self.pool.start(_Job(fn, on_ok, on_err, self.bridge))

    def post(self, cb):
        self.bridge.call.emit(cb)

    def wait(self, ms=3000):
        return self.pool.waitForDone(ms)
