# -*- mode: python ; coding: utf-8 -*-
# PyInstaller spec: one-folder build with two programs sharing one runtime folder
#   tools\netgd\dist\netgd\netgd-gui.exe   NetGD Manager GUI (PySide6, windowed, no console)
#   tools\netgd\dist\netgd\netgd.exe       the `netgd` command line (console, no Qt)
# Build with build_exe.ps1 (needs PySide6 + PyInstaller).  Not run in CI.
#
# One folder, not one file: a one-file Qt program unpacks tens of MB into %TEMP% on every start (seconds, and
# virus scanners look at every file again), and two one-file programs would each carry their own Python and Qt.
import os
import re

from PyInstaller.utils.win32.versioninfo import (
    FixedFileInfo, StringFileInfo, StringStruct, StringTable, VarFileInfo, VarStruct, VSVersionInfo,
)

HERE = os.path.abspath(SPECPATH)                      # tools/netgd/packaging
NETGD = os.path.dirname(HERE)                         # tools/netgd
SEND = os.path.join(os.path.dirname(NETGD), "netgd-send")

with open(os.path.join(NETGD, "netgd", "__init__.py"), encoding="utf-8") as f:
    VERSION = re.search(r'^__version__ = "([^"]+)"', f.read(), re.M).group(1)

NETGD_SEND = ["netgd_send", "netgd_send.estimate", "netgd_send.image", "netgd_send.job", "netgd_send.manifest",
              "netgd_send.push", "netgd_send.art", "netgd_send.ngtp", "netgd_send.cdiwrite"]
CORE = ["netgd.client", "netgd.ops", "netgd.vmu", "netgd.launch", "netgd.paths", "netgd.vmufs", "netgd.cue",
        "netgd.msg", "netgd.ogf", "netgd.ogfrun", "netgd.vmsicon",
        "netgd.gdpos", "netgd.xferrate", "netgd.renumber", "netgd.imgconv"]

# The GUI uses QtCore, QtGui and QtWidgets only: leave every other PySide6 module (and its Qt DLLs) out.
import PySide6                                        # noqa: E402
_QT_KEEP = {"QtCore", "QtGui", "QtWidgets"}
QT_EXCLUDES = ["PySide6." + n[:-4] for n in os.listdir(os.path.dirname(PySide6.__file__))
               if n.startswith("Qt") and n.endswith(".pyd") and n[:-4] not in _QT_KEEP]
# ssl/_hashlib: the Dreamcast speaks plain HTTP (drops libcrypto/libssl); numpy: Pillow (optional, NETGD.ART from
# JPG and other formats) would pull it in for nothing.
COMMON_EXCLUDES = ["tkinter", "unittest", "pydoc", "pdb", "doctest", "lib2to3", "sqlite3", "xmlrpc",
                   "ssl", "_ssl", "_hashlib", "numpy", "PIL.ImageQt", "PIL.AvifImagePlugin", "PIL.ImageTk"]

# Qt files the window never needs (the hooks add them for QtGui): software OpenGL and QtOpenGL (only the
# Direct2D platform plugin, also dropped, would use them), the PDF engine, Quick/QML,
# image formats other than the built-in PNG/BMP (ICO kept), and Qt's own translations (the GUI has its own
# ja/en strings).
_DROP = re.compile(r"(?i)(opengl32sw\.dll|qt6(pdf|quick|qml|network|virtualkeyboard|svg|opengl)\w*\.dll|qdirect2d\.dll"
                   r"|[\\/]PIL[\\/]_avif\w*\.pyd"
                   r"|[\\/]translations[\\/]|[\\/]imageformats[\\/]q(?!ico)\w+\.dll"
                   r"|[\\/](platforminputcontexts|networkinformation|tls|generic|iconengines)[\\/])")


def _keep(toc):
    return [e for e in toc if not _DROP.search(e[0])]


def _version(desc, internal):
    v = tuple(int(x) for x in (VERSION.split(".") + ["0", "0", "0"])[:4])
    return VSVersionInfo(
        ffi=FixedFileInfo(filevers=v, prodvers=v),
        kids=[StringFileInfo([StringTable("040904B0", [
            StringStruct("ProductName", "NetGD"),
            StringStruct("FileDescription", desc),
            StringStruct("FileVersion", VERSION),
            StringStruct("ProductVersion", VERSION),
            StringStruct("InternalName", internal),
            StringStruct("OriginalFilename", internal + ".exe"),
        ])]), VarFileInfo([VarStruct("Translation", [0x0409, 1200])])])


gui = Analysis(
    [os.path.join(HERE, "netgd_gui_entry.py")],
    pathex=[NETGD, SEND],
    hiddenimports=CORE + NETGD_SEND + ["netgd.gui.adapter", "netgd.gui.fake_backend", "netgd.gui.fw_dialog",
                                       "netgd.gui.vmu_icons_qt"],
    excludes=COMMON_EXCLUDES + QT_EXCLUDES,
    noarchive=False,
)
cli = Analysis(
    [os.path.join(HERE, "netgd_cli_entry.py")],
    pathex=[NETGD, SEND],
    hiddenimports=CORE + NETGD_SEND,
    excludes=COMMON_EXCLUDES + ["PySide6", "shiboken6", "netgd.gui"],
    noarchive=False,
)

gui_exe = EXE(
    PYZ(gui.pure), gui.scripts, [],
    exclude_binaries=True, name="netgd-gui", debug=False, strip=False, upx=False,
    console=False, version=_version("NetGD Manager", "netgd-gui"),
)
cli_exe = EXE(
    PYZ(cli.pure), cli.scripts, [],
    exclude_binaries=True, name="netgd", debug=False, strip=False, upx=False,
    console=True, version=_version("NetGD command line", "netgd"),
)
coll = COLLECT(
    gui_exe, _keep(gui.binaries), _keep(gui.datas),
    cli_exe, _keep(cli.binaries), _keep(cli.datas),
    strip=False, upx=False, name="netgd",
)
