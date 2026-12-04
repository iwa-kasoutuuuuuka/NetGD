"""Entry point: `python -m netgd.gui` (or netgd.exe from PyInstaller).

  --demo        an in-memory Dreamcast (no network): try the window without hardware
  --lang ja|en  UI language for this run (default: the saved setting, Japanese at first)
  --host IP     the Dreamcast's address (default: the saved setting, 192.168.10.2)
"""

import argparse
import os
import sys

from . import i18n
from .models import Settings

INSTALL_HINT = {
    "ja": "PySide6 がインストールされていません。次のコマンドで入れてから、もう一度起動してください:\n"
          "  py -3 -m pip install PySide6",
    "en": "PySide6 is not installed. Install it, then start again:\n  py -3 -m pip install PySide6",
}


def _parse(argv):
    ap = argparse.ArgumentParser(prog="netgd-gui", description="NetGD Manager")
    ap.add_argument("--demo", action="store_true", help="in-memory Dreamcast (no hardware)")
    ap.add_argument("--lang", choices=("ja", "en"))
    ap.add_argument("--host")
    ap.add_argument("--settings", help="settings file (default %%APPDATA%%\\netgd\\gui.json)")
    return ap.parse_args(argv)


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
    args = _parse(sys.argv[1:] if argv is None else argv)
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
    win = MainWindow(settings)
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
    return app.exec()


if __name__ == "__main__":
    sys.exit(main())
