"""Entry point: `python -m netgd.gui` (or netgd-gui.exe from PyInstaller, see packaging/).

  --demo        an in-memory Dreamcast (no network): try the window without hardware
  --lang ja|en  UI language for this run (default: the saved setting, Japanese at first)
  --theme system|light|dark
                colors for this run (default: the saved setting, "system" = follow Windows' light / dark mode)
  --host IP     the Dreamcast's address (default: the saved setting, 192.168.10.2)
  --version     show the version and exit
  --selftest    open the window on the in-memory Dreamcast, close it after a moment (packaging check, exit 0)
"""

import argparse
import os
import sys

from . import i18n, theme
from .models import Settings

INSTALL_HINT = {
    "ja": "PySide6 がインストールされていません。次のコマンドで入れてから、もう一度起動してください:\n"
          "  py -3 -m pip install PySide6",
    "en": "PySide6 is not installed. Install it, then start again:\n  py -3 -m pip install PySide6",
}

SELFTEST_MS = 1500
_NO_CONSOLE = False     # set when netgd-gui.exe runs without a console (stdout went to the null device)


def _windowed_stdio():
    """netgd-gui.exe (PyInstaller, console=False) has no console: sys.stdout / sys.stderr are None and any write
    (argparse --help, a warning) would raise.  Send them to the null device instead."""
    global _NO_CONSOLE
    for name in ("stdout", "stderr"):
        if getattr(sys, name) is None:
            setattr(sys, name, open(os.devnull, "w", encoding="utf-8"))
            _NO_CONSOLE = True


def _parse(argv):
    ap = argparse.ArgumentParser(prog="netgd-gui", description="NetGD Manager")
    ap.add_argument("--version", action="store_true", help="show the version and exit")
    ap.add_argument("--selftest", action="store_true",
                    help="open the window on the in-memory Dreamcast, close it after a moment, exit 0")
    ap.add_argument("--demo", action="store_true", help="in-memory Dreamcast (no hardware)")
    ap.add_argument("--lang", choices=("ja", "en"))
    ap.add_argument("--theme", choices=theme.THEMES)
    ap.add_argument("--host")
    ap.add_argument("--settings", help="settings file (default %%APPDATA%%\\netgd\\gui.json)")
    return ap.parse_args(argv)


def _show_version():
    from .. import __version__
    text = "NetGD Manager %s" % __version__
    if _NO_CONSOLE:     # windowed exe started from Explorer / a shortcut: nobody would see stdout
        try:
            from PySide6.QtWidgets import QApplication, QMessageBox
            app = QApplication.instance() or QApplication(sys.argv[:1])  # noqa: F841
            QMessageBox.information(None, "NetGD Manager", text)
            return 0
        except ImportError:
            pass
    sys.stdout.write(text + "\n")
    return 0


def use_demo_folders(settings):
    """--demo writes made-up VMU dumps and downloads: keep them (and the settings it saves on exit) out of the
    real backup history, where the restore dialog would offer them for a real VMU."""
    import tempfile
    base = os.path.join(tempfile.gettempdir(), "netgd-demo")
    settings["history_dir"] = os.path.join(base, "vmu-history")
    settings["download_dir"] = os.path.join(base, "download")
    settings.path = os.path.join(base, "gui.json")
    return base


def make_backend(settings, demo=False):
    if demo:
        from .fake_backend import FakeBackend
        return FakeBackend(delay=0.05, chunk=16 * 1024 * 1024)
    from .adapter import CoreBackend
    return CoreBackend(settings["host"], history_dir=settings["history_dir"], dc_tool=settings["dc_tool"] or None)


def main(argv=None):
    _windowed_stdio()
    args = _parse(sys.argv[1:] if argv is None else argv)
    if args.version:
        return _show_version()
    if args.selftest:
        args.demo = True
    settings = Settings(args.settings).load()
    lang = args.lang or os.environ.get("NETGD_LANG") or settings["language"]
    i18n.set_language(lang)
    if args.host:
        settings["host"] = args.host
    if args.demo:
        use_demo_folders(settings)
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError:
        sys.stderr.write(INSTALL_HINT[i18n.language()] + "\n")
        return 2

    from .controller import Controller
    from .window import MainWindow
    from .workers import QtRunner

    app = QApplication.instance() or QApplication(sys.argv[:1])
    app.setApplicationName("NetGD Manager")
    if sys.platform == "win32":
        f = app.font()
        f.setFamily("Yu Gothic UI")
        app.setFont(f)
    theme.apply(args.theme or os.environ.get("NETGD_THEME") or settings["theme"], app)
    win = MainWindow(settings)
    errors = []
    if args.selftest:       # an error box would wait for a click: count it and let the timer close everything
        win.error = errors.append
    try:
        backend = make_backend(settings, args.demo)
    except Exception as e:      # noqa: BLE001
        from .models import error_message
        win.error(error_message(e))
        return 1
    ctl = Controller(backend, win, QtRunner(), settings)
    win.attach(ctl)
    win.show()
    if args.demo:
        ctl.connect(settings["host"])
    else:
        ctl.auto_connect()      # GET /api/info on the saved address in the background; silent when nothing answers
    if args.selftest:
        from PySide6.QtCore import QTimer
        QTimer.singleShot(SELFTEST_MS, win.close)
        QTimer.singleShot(SELFTEST_MS + 200, app.quit)
        # a modal box other than error() (info, question) would wait for a click forever: give up hard
        QTimer.singleShot(SELFTEST_MS + 10000, lambda: os._exit(3))
        rc = app.exec()
        sys.stdout.write("selftest: %s (%d error(s))\n" % ("ok" if rc == 0 and not errors else "FAILED", len(errors)))
        return 0 if rc == 0 and not errors else 1
    return app.exec()


if __name__ == "__main__":
    sys.exit(main())
