# -*- mode: python ; coding: utf-8 -*-
# PyInstaller spec: one-folder build of the NetGD Manager GUI -> dist\netgd\netgd.exe
# Build with build_exe.ps1 (needs: py -3 -m pip install PySide6 pyinstaller).  Not run in CI.
import os

HERE = os.path.abspath(SPECPATH)                      # tools/netgd/packaging
NETGD = os.path.dirname(HERE)                         # tools/netgd
SEND = os.path.join(os.path.dirname(NETGD), "netgd-send")

a = Analysis(
    [os.path.join(HERE, "netgd_gui_entry.py")],
    pathex=[NETGD, SEND],
    binaries=[],
    datas=[],
    hiddenimports=[
        "netgd.client", "netgd.ops", "netgd.vmu", "netgd.launch", "netgd.paths", "netgd.vmufs",
        "netgd.gui.adapter", "netgd.gui.fake_backend",
        "netgd_send", "netgd_send.estimate", "netgd_send.image", "netgd_send.job", "netgd_send.manifest",
        "netgd_send.push", "netgd_send.art", "netgd_send.ngtp",
    ],
    hookspath=[],
    runtime_hooks=[],
    excludes=["tkinter", "PySide6.QtWebEngineCore", "PySide6.Qt3DCore", "PySide6.QtQuick", "PySide6.QtQml",
              "PySide6.QtMultimedia", "PySide6.QtCharts", "PySide6.QtDataVisualization"],
    noarchive=False,
)
pyz = PYZ(a.pure)
exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="netgd",
    debug=False,
    strip=False,
    upx=False,
    console=False,
)
coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name="netgd")
