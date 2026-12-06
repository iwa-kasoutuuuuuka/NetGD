"""The Qt main window: a passive view for controller.Controller (needs PySide6)."""

import html
import os

from PySide6.QtCore import QSize, Qt, QTimer, QUrl, Signal
from PySide6.QtGui import QAction, QActionGroup, QColor, QDesktopServices, QIcon, QPainter, QPen, QPixmap
from PySide6.QtWidgets import (
    QAbstractItemView, QComboBox, QDialog, QDialogButtonBox, QFileDialog, QFormLayout, QHBoxLayout, QHeaderView,
    QInputDialog, QLabel, QLineEdit, QListWidget, QListWidgetItem, QMainWindow, QMenu, QMessageBox, QProgressBar,
    QPushButton, QSplitter, QStyle, QTreeWidget, QTreeWidgetItem, QVBoxLayout, QWidget,
)

from .. import __version__
from . import i18n
from . import models as m
from . import theme
from .backend import VMU_SLOTS
from .controller import View
from .i18n import tr

ROLE_ENTRY = Qt.UserRole + 1
ROLE_VMS = Qt.UserRole + 2          # a VMU row's netgd.vmsicon.VmsInfo (gui-fw-vmu)


def plain_tip(text):
    """Tool tips are rich text when they look like it; names from the card / VMU must stay plain."""
    return ("<qt>%s</qt>" % html.escape(text).replace("\n", "<br>")) if text else ""


def _plain(label):
    """QLabel / QMessageBox guess "rich text" from the content.  Their texts carry strings from the Dreamcast
    (version, file and save names, name.txt titles, error messages): shown as HTML, an `<img src=...>` in one of
    them would make Qt fetch that file or network path.  Plain text only."""
    label.setTextFormat(Qt.PlainText)
    return label


def lock_icon(size=16):
    """a small padlock, drawn so no image files are needed"""
    pm = QPixmap(size, size)
    pm.fill(Qt.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.Antialiasing)
    p.setPen(QPen(QColor(110, 110, 110), 1.6))
    p.drawArc(int(size * 0.28), int(size * 0.08), int(size * 0.44), int(size * 0.5), 0, 180 * 16)
    p.setBrush(QColor(150, 150, 150))
    p.drawRoundedRect(int(size * 0.18), int(size * 0.42), int(size * 0.64), int(size * 0.5), 2, 2)
    p.end()
    return QIcon(pm)


class SdTreeWidget(QTreeWidget):
    """the SD card tree; accepts files dragged from Explorer"""
    filesDropped = Signal(list, object)     # local paths, SdEntry under the cursor (or None)

    def __init__(self, parent=None):
        QTreeWidget.__init__(self, parent)
        self.setAcceptDrops(True)
        self.setDropIndicatorShown(True)
        self.setDragDropMode(QAbstractItemView.DropOnly)

    def _accept(self, ev):
        if ev.mimeData().hasUrls() and any(u.isLocalFile() for u in ev.mimeData().urls()):
            ev.acceptProposedAction()
            return True
        ev.ignore()
        return False

    def dragEnterEvent(self, ev):
        self._accept(ev)

    def dragMoveEvent(self, ev):
        if self._accept(ev):
            item = self.itemAt(ev.position().toPoint())
            if item is not None:
                self.setCurrentItem(item)

    def dropEvent(self, ev):
        if not ev.mimeData().hasUrls():
            ev.ignore()
            return
        paths = [u.toLocalFile() for u in ev.mimeData().urls() if u.isLocalFile()]
        item = self.itemAt(ev.position().toPoint())
        entry = item.data(0, ROLE_ENTRY) if item is not None else None
        ev.acceptProposedAction()
        self.filesDropped.emit(paths, entry)


class SettingsDialog(QDialog):
    KEYS = ("host", "dc_tool", "history_dir", "download_dir", "workbench_dir", "workbench_url")

    def __init__(self, settings, parent=None):
        QDialog.__init__(self, parent)
        self.setWindowTitle(tr("set.title"))
        self.settings = settings
        form = QFormLayout(self)
        self.edits = {}
        labels = {"host": "set.host", "dc_tool": "set.dctool", "history_dir": "set.history",
                  "download_dir": "set.download", "workbench_dir": "set.workbench", "workbench_url": "set.workbench_url"}
        for k in self.KEYS:
            e = QLineEdit(settings[k])
            e.setMinimumWidth(360)
            self.edits[k] = e
            form.addRow(tr(labels[k]), e)
        self.lang = QComboBox()
        self.lang.addItem(tr("lang.ja"), "ja")
        self.lang.addItem(tr("lang.en"), "en")
        self.lang.setCurrentIndex(0 if settings["language"] != "en" else 1)
        form.addRow(tr("set.language"), self.lang)
        self.theme = QComboBox()
        for code in theme.THEMES:
            self.theme.addItem(tr("set.theme." + code), code)
        self.theme.setCurrentIndex(theme.THEMES.index(theme.normalize(settings["theme"])))
        form.addRow(tr("set.theme"), self.theme)
        self.initial = {"language": self.lang.currentData(), "theme": self.theme.currentData()}
        bb = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        bb.accepted.connect(self.accept)
        bb.rejected.connect(self.reject)
        form.addRow(bb)

    def apply(self):
        for k, e in self.edits.items():
            self.settings[k] = e.text().strip()
        self.settings["language"] = self.lang.currentData()
        self.settings["theme"] = self.theme.currentData()


class MainWindow(QMainWindow, View):
    def __init__(self, settings):
        QMainWindow.__init__(self)
        self.settings = settings
        self.ctl = None                 # set by attach()
        self.tree_model = None
        self.vmu_views = []
        self._approval = None
        self._tracker = None            # the running transfer (its label is redone on a language change)
        self._xfer_idle = True          # lbl_xfer shows the "idle" text
        self._binds = []                # (setter, key, fmt): texts redone by retranslate()
        self._colors = theme.colors()
        self._lock = lock_icon()
        st = self.style()
        self._dir_icon = st.standardIcon(QStyle.SP_DirIcon)
        self._file_icon = st.standardIcon(QStyle.SP_FileIcon)
        self.setWindowTitle("%s %s" % (tr("app.title"), __version__))
        self.resize(1180, 720)
        self._build()
        theme.add_listener(self._theme_changed)     # "system" and the OS switched between light and dark

    def attach(self, ctl):
        self.ctl = ctl
        self.show_connection(ctl._conn_view())
        self.timer = QTimer(self)
        self.timer.timeout.connect(ctl.poll_state)
        self.timer.start(3000)

    # ------------------------------------------------------------------------------------------------ layout
    def _bind(self, setter, key, fmt=None):
        """set a widget text now and again after every language change"""
        self._binds.append((setter, key, fmt))
        setter(fmt % tr(key) if fmt else tr(key))

    def _build(self):
        self._build_menu()
        central = QWidget()
        root = QVBoxLayout(central)

        # connection bar
        bar = QHBoxLayout()
        lbl_ip = QLabel()
        self._bind(lbl_ip.setText, "conn.ip")
        bar.addWidget(lbl_ip)
        self.ip = QLineEdit(self.settings["host"])
        self.ip.setFixedWidth(130)
        bar.addWidget(self.ip)
        self.btn_connect = QPushButton()
        self._bind(self.btn_connect.setText, "conn.connect")
        self.btn_start = QPushButton()
        self._bind(self.btn_start.setText, "conn.start")
        self.lbl_status = _plain(QLabel(tr("conn.state.offline")))
        self.lbl_arm = _plain(QLabel(tr("conn.arm.unknown")))
        self.btn_end = QPushButton()
        self._bind(self.btn_end.setText, "conn.end")
        for w in (self.btn_connect, self.btn_start):
            bar.addWidget(w)
        bar.addSpacing(12)
        bar.addWidget(self.lbl_status)
        bar.addSpacing(12)
        bar.addWidget(self.lbl_arm)
        bar.addStretch(1)
        bar.addWidget(self.btn_end)
        root.addLayout(bar)
        self.btn_connect.clicked.connect(lambda: self.ctl.connect(self.ip.text()))
        self.btn_start.clicked.connect(lambda: self.ctl.launch(self.ip.text()))
        self.btn_end.clicked.connect(lambda: self.ctl.end_session())

        split = QSplitter(Qt.Horizontal)
        split.addWidget(self._build_sd())
        split.addWidget(self._build_vmu())
        split.setStretchFactor(0, 3)
        split.setStretchFactor(1, 2)
        root.addWidget(split, 1)

        # transfer bar
        xb = QHBoxLayout()
        self.lbl_xfer = _plain(QLabel(tr("xfer.idle")))
        self.progress = QProgressBar()
        self.progress.setRange(0, 100)
        self.progress.setValue(0)
        self.btn_cancel = QPushButton()
        self._bind(self.btn_cancel.setText, "xfer.cancel")
        self.btn_resume = QPushButton()
        self._bind(self.btn_resume.setText, "xfer.resume")
        self.btn_cancel.setEnabled(False)
        self.btn_resume.setEnabled(False)
        self.btn_cancel.clicked.connect(lambda: self.ctl.cancel())
        self.btn_resume.clicked.connect(lambda: self.ctl.resume())
        xb.addWidget(self.lbl_xfer, 2)
        xb.addWidget(self.progress, 3)
        xb.addWidget(self.btn_cancel)
        xb.addWidget(self.btn_resume)
        root.addLayout(xb)
        self.setCentralWidget(central)

    def _build_menu(self):
        mb = self.menuBar()
        mf = mb.addMenu("")
        self._bind(mf.setTitle, "menu.file")
        a = QAction(self)
        self._bind(a.setText, "menu.settings")
        a.triggered.connect(self._settings)
        mf.addAction(a)
        self.act_install_mgr = QAction(self)
        self._bind(self.act_install_mgr.setText, "mgr.install")
        self.act_install_mgr.triggered.connect(self._install_mgr)
        self.act_install_mgr.setEnabled(False)
        mf.addAction(self.act_install_mgr)
        self.act_fw = QAction(self)     # gui-fw-vmu
        self._bind(self.act_fw.setText, "fw.menu")
        self.act_fw.triggered.connect(self._fw_update)
        mf.addAction(self.act_fw)
        mf.addSeparator()
        a = QAction(self)
        self._bind(a.setText, "menu.quit")
        a.triggered.connect(self.close)
        mf.addAction(a)
        mv = mb.addMenu("")
        self._bind(mv.setTitle, "menu.view")
        group = QActionGroup(self)
        group.setExclusive(True)
        self.theme_actions = {}
        for code in theme.THEMES:
            a = QAction(self, checkable=True)
            self._bind(a.setText, "theme." + code)
            group.addAction(a)
            a.setChecked(theme.current() == code)
            a.triggered.connect(lambda _c=False, code=code: self.set_theme(code))
            mv.addAction(a)
            self.theme_actions[code] = a
        ml = mb.addMenu("")
        self._bind(ml.setTitle, "menu.language")
        group = QActionGroup(self)
        group.setExclusive(True)
        self.lang_actions = {}
        for code in ("ja", "en"):
            a = QAction(tr("lang." + code), self, checkable=True)      # each language's own name: never changes
            group.addAction(a)
            a.setChecked(i18n.language() == code)
            a.triggered.connect(lambda _c=False, code=code: self.set_language(code))
            ml.addAction(a)
            self.lang_actions[code] = a

    def _build_sd(self):
        w = QWidget()
        v = QVBoxLayout(w)
        v.setContentsMargins(0, 0, 0, 0)
        top = QHBoxLayout()
        lbl = QLabel()
        self._bind(lbl.setText, "sd.title", "<b>%s</b>")
        top.addWidget(lbl)
        self.lbl_free = _plain(QLabel(""))
        top.addWidget(self.lbl_free)
        top.addStretch(1)
        self.btn_send = QPushButton()
        self._bind(self.btn_send.setText, "sd.send")
        self.btn_sd_refresh = QPushButton()
        self._bind(self.btn_sd_refresh.setText, "sd.refresh")
        top.addWidget(self.btn_send)
        top.addWidget(self.btn_sd_refresh)
        v.addLayout(top)
        self.sd = SdTreeWidget()
        self.sd.setColumnCount(3)
        self._bind(lambda _t: self.sd.setHeaderLabels([tr("sd.col.name"), tr("sd.col.title"), tr("sd.col.size")]),
                   "sd.col.name")
        self.sd.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.sd.setContextMenuPolicy(Qt.CustomContextMenu)
        self.sd.customContextMenuRequested.connect(self._sd_menu)
        self.sd.filesDropped.connect(lambda paths, entry: self.ctl.drop(paths, entry))
        self.sd.header().setSectionResizeMode(1, QHeaderView.Stretch)
        self.sd.setIconSize(QSize(16, 16))
        v.addWidget(self.sd, 1)
        self.lbl_hint = hint = QLabel()
        self._bind(hint.setText, "sd.drop.hint")
        hint.setStyleSheet("color: %s" % self._colors["muted"])
        hint.setWordWrap(True)
        v.addWidget(hint)
        self.btn_sd_refresh.clicked.connect(lambda: self.ctl.refresh_sd())
        self.btn_send.clicked.connect(self._send_dialog)
        return w

    def _build_vmu(self):
        w = QWidget()
        v = QVBoxLayout(w)
        v.setContentsMargins(0, 0, 0, 0)
        top = QHBoxLayout()
        lbl = QLabel()
        self._bind(lbl.setText, "vmu.title", "<b>%s</b>")
        top.addWidget(lbl)
        top.addStretch(1)
        self.btn_vmu_refresh = QPushButton()
        self._bind(self.btn_vmu_refresh.setText, "vmu.refresh")
        top.addWidget(self.btn_vmu_refresh)
        v.addLayout(top)
        h = QHBoxLayout()
        self.slots = QListWidget()
        self.slots.setFixedWidth(170)
        for s in VMU_SLOTS:
            self.slots.addItem(QListWidgetItem("%s  %s" % (s, tr("vmu.empty"))))
        self.slots.currentRowChanged.connect(self._vmu_slot_changed)
        h.addWidget(self.slots)
        self.vmu_files = QTreeWidget()
        self.vmu_files.setColumnCount(4)
        self._bind(lambda _t: self.vmu_files.setHeaderLabels(
            [tr("vmu.col.name"), tr("vmu.col.blocks"), tr("vmu.col.protect"), tr("vmu.col.desc")]), "vmu.col.name")
        self.vmu_files.setRootIsDecorated(False)
        self.vmu_files.setIconSize(QSize(32, 32))       # the saves' own icons (gui-fw-vmu)
        self.vmu_files.currentItemChanged.connect(lambda *_a: self._vmu_preview())
        h.addWidget(self.vmu_files, 1)
        v.addLayout(h, 1)
        v.addWidget(self._build_vmu_preview())
        btns = QHBoxLayout()
        self.btn_backup = QPushButton()
        self.btn_restore = QPushButton()
        self.btn_push = QPushButton()
        self.btn_vdel = QPushButton()
        for b_, key in ((self.btn_backup, "vmu.backup"), (self.btn_restore, "vmu.restore"),
                        (self.btn_push, "vmu.push"), (self.btn_vdel, "vmu.delete")):
            self._bind(b_.setText, key)
            btns.addWidget(b_)
        v.addLayout(btns)
        self.btn_workbench = QPushButton()
        self._bind(self.btn_workbench.setText, "vmu.workbench")
        v.addWidget(self.btn_workbench)
        self.btn_vmu_refresh.clicked.connect(lambda: self.ctl.refresh_vmu())
        self.btn_backup.clicked.connect(lambda: self.ctl.vmu_backup(self._slot()))
        self.btn_restore.clicked.connect(self._vmu_restore)
        self.btn_push.clicked.connect(self._vmu_push)
        self.btn_vdel.clicked.connect(self._vmu_delete)
        self.btn_workbench.clicked.connect(lambda: self.ctl.open_workbench())
        self.slots.setCurrentRow(0)
        return w

    # ------------------------------------------------------------------------------------------------ SD actions
    def _selected_entries(self):
        return [it.data(0, ROLE_ENTRY) for it in self.sd.selectedItems() if it.data(0, ROLE_ENTRY) is not None]

    def _sd_menu(self, pos):
        item = self.sd.itemAt(pos)
        entry = item.data(0, ROLE_ENTRY) if item is not None else None
        sel = self._selected_entries() or ([entry] if entry else [])
        menu = QMenu(self)
        writable = self.ctl._conn_view().can_write
        a = menu.addAction(tr("sd.rename"), lambda: self.ctl.rename(entry))
        a.setEnabled(writable and m.can_modify(entry) and len(sel) <= 1)
        a = menu.addAction(tr("sd.delete"), lambda: self.ctl.delete(sel))
        a.setEnabled(writable and bool(sel))
        a = menu.addAction(tr("sd.mkdir"), lambda: self.ctl.mkdir(entry))
        a.setEnabled(writable and (entry is None or m.can_modify(entry)))
        menu.addSeparator()
        a = menu.addAction(tr("sd.download"), lambda: self._download(entry))
        a.setEnabled(entry is not None)
        a = menu.addAction(tr("sd.verify"), lambda: self.ctl.verify(entry))
        a.setEnabled(entry is not None)
        menu.addSeparator()
        a = menu.addAction(tr("mgr.install"), self._install_mgr)
        a.setEnabled(writable)
        if entry is not None and entry.protected:
            menu.addSeparator()
            info = menu.addAction(self._lock, tr("sd.locked"))
            info.setEnabled(False)
        menu.exec(self.sd.viewport().mapToGlobal(pos))

    def _download(self, entry):
        d = QFileDialog.getExistingDirectory(self, tr("sd.download"), self.settings["download_dir"])
        if d:
            self.ctl.download(entry, d)

    def _install_mgr(self):
        start = ""
        try:
            from netgd import launch
            start = launch.find_mgr_cdi() or ""
        except Exception:       # noqa: BLE001 - only the dialog's starting point
            pass
        path, _f = QFileDialog.getOpenFileName(self, tr("mgr.pick"), start, "netgd-mgr (*.cdi);;All files (*.*)")
        if path:
            self.ctl.install_mgr(path)

    def _send_dialog(self):
        paths, _f = QFileDialog.getOpenFileNames(self, tr("sd.send"), "",
                                                 "GD-ROM images (*.gdi *.cdi *.cue);;All files (*.*)")
        if paths:
            sel = self._selected_entries()
            self.ctl.drop(paths, sel[0] if sel else None)

    # ------------------------------------------------------------------------------------------------ VMU actions
    def _slot(self):
        r = self.slots.currentRow()
        return VMU_SLOTS[r if r >= 0 else 0]

    def _vmu_restore(self):
        slot = self._slot()
        backups = m.list_backups(self.settings["history_dir"], slot)
        start = backups[0] if backups else os.path.join(self.settings["history_dir"], slot)
        path, _f = QFileDialog.getOpenFileName(self, tr("vmu.restore"), start, "VMU dump (*.vmu *.bin);;All (*.*)")
        self.ctl.vmu_restore(slot, path)

    def _vmu_push(self):
        path, _f = QFileDialog.getOpenFileName(self, tr("vmu.push"), "", "VMU save (*.vms *.dci *.bin);;All (*.*)")
        self.ctl.vmu_push(self._slot(), path)

    def _vmu_delete(self):
        it = self.vmu_files.currentItem()
        if it is None:
            return
        self.ctl.vmu_delete(self._slot(), it.data(0, ROLE_ENTRY))

    def _vmu_slot_changed(self, row):
        cur = self.vmu_files.currentItem()
        keep = cur.text(0) if cur is not None else None
        self.vmu_files.clear()
        if 0 <= row < len(self.vmu_views):
            v = self.vmu_views[row]
            infos = self._vmu_icons.get(VMU_SLOTS[row]) if row < len(VMU_SLOTS) else None
            for r in v.rows:
                info = infos.get(r.name) if infos else None
                desc = info.desc if info is not None and info.valid else r.file.comment
                it = QTreeWidgetItem([r.name, r.blocks, r.protect, desc])
                it.setData(0, ROLE_ENTRY, r.file)
                it.setData(0, ROLE_VMS, info)
                it.setIcon(0, self._vmu_icon(info, infos is None))
                it.setTextAlignment(1, Qt.AlignRight | Qt.AlignVCenter)
                if info is not None and info.dc_desc:
                    it.setToolTip(0, plain_tip(info.dc_desc))
                if r.file.copy_protect:
                    it.setIcon(2, self._lock)
                    it.setToolTip(2, tr("sd.locked"))
                self.vmu_files.addTopLevelItem(it)
                if r.name == keep:
                    self.vmu_files.setCurrentItem(it)
            self.vmu_files.resizeColumnToContents(0)
        self._vmu_preview()
        self._update_vmu_buttons()

    # ---- VMU icons and the preview (gui-fw-vmu)
    def _build_vmu_preview(self):
        self._vmu_icons = {}            # slot -> {name: VmsInfo}, or None while they are read
        self._vmu_frame = 0
        self._vmu_anim = QTimer(self)
        self._vmu_anim.timeout.connect(self._vmu_animate)
        box = QWidget()
        hb = QHBoxLayout(box)
        hb.setContentsMargins(0, 4, 0, 4)
        self.vmu_big = QLabel()
        self.vmu_big.setFixedSize(100, 100)
        self.vmu_big.setAlignment(Qt.AlignCenter)
        self.vmu_big.setStyleSheet("border: 1px solid %s" % self._colors["muted"])
        hb.addWidget(self.vmu_big)
        self.vmu_info = _plain(QLabel())
        self.vmu_info.setWordWrap(True)
        self.vmu_info.setAlignment(Qt.AlignLeft | Qt.AlignTop)
        self.vmu_info.setTextInteractionFlags(Qt.TextSelectableByMouse)
        hb.addWidget(self.vmu_info, 1)
        return box

    def _vmu_icon(self, info, loading=False, frame=0, size=32):
        from .vmu_icons_qt import fallback_pixmap, frame_pixmap
        pm = frame_pixmap(info, frame, size)
        return QIcon(pm if pm is not None else fallback_pixmap(size, loading, self._colors["muted"]))

    def show_vmu_icons(self, slot, infos):
        """the VMS headers of one VMU arrived (controller, in the background), or None: being read"""
        self._vmu_icons[slot] = infos
        if 0 <= self.slots.currentRow() < len(VMU_SLOTS) and VMU_SLOTS[self.slots.currentRow()] == slot:
            self._vmu_slot_changed(self.slots.currentRow())

    def _vmu_preview(self):
        from .vmu_icons_qt import fallback_pixmap, frame_pixmap
        self._vmu_anim.stop()
        self._vmu_frame = 0
        it = self.vmu_files.currentItem()
        if it is None:
            self.vmu_big.clear()
            self.vmu_info.setText(tr("vmu.info.none"))
            return
        info = it.data(0, ROLE_VMS)
        vf = it.data(0, ROLE_ENTRY)
        row = self.slots.currentRow()
        loading = 0 <= row < len(VMU_SLOTS) and self._vmu_icons.get(VMU_SLOTS[row]) is None
        pm = frame_pixmap(info, 0, 96)
        self.vmu_big.setPixmap(pm if pm is not None else fallback_pixmap(96, loading, self._colors["muted"]))
        kind = tr("vmu.info.kind." + ("game" if vf is not None and vf.kind == "game" else "data"))
        lines = ["%s  (%s, %s)" % (it.text(0), kind, tr("vmu.info.blocks", n=it.text(1)))]
        if loading:
            lines.append(tr("vmu.info.loading"))
        elif info is None or not info.valid:
            lines.append(tr("vmu.info.noheader"))
        else:
            lines.append(tr("vmu.info.desc", text=info.desc or "-"))
            lines.append(tr("vmu.info.dcdesc", text=info.dc_desc or "-"))
            lines.append(tr("vmu.info.app", text=info.app_id or "-"))
            lines.append(tr("vmu.info.icons", n=info.icon_count, speed=info.anim_speed) + "   " +
                         tr("vmu.info.crc." + info.crc_state))
            if info.has_icon and len(info.frames) > 1 and info.frame_interval_ms():
                self._vmu_anim.start(info.frame_interval_ms())
        self.vmu_info.setText("\n".join(lines))

    def _vmu_animate(self):
        """the selected save's icon frames, in the preview and in its row"""
        it = self.vmu_files.currentItem()
        info = it.data(0, ROLE_VMS) if it is not None else None
        if info is None or not info.has_icon or len(info.frames) < 2:
            self._vmu_anim.stop()
            return
        from .vmu_icons_qt import frame_pixmap
        self._vmu_frame = (self._vmu_frame + 1) % len(info.frames)
        self.vmu_big.setPixmap(frame_pixmap(info, self._vmu_frame, 96))
        it.setIcon(0, self._vmu_icon(info, frame=self._vmu_frame))

    def _update_vmu_buttons(self):
        cv = self.ctl._conn_view() if self.ctl else m.ConnectionView()
        row = self.slots.currentRow()
        present = 0 <= row < len(self.vmu_views) and self.vmu_views[row].present
        for b_ in (self.btn_backup, self.btn_restore, self.btn_push, self.btn_vdel):
            b_.setEnabled(cv.can_read and present)

    # ------------------------------------------------------------------------------------------------ menu actions
    def _fw_update(self):
        """File -> Firmware update... (gui-fw-vmu): netgd-mgr is ended first when connected (the controller asks)"""
        if self.ctl is None:
            return False
        card = self.ctl.fw_card_size()
        return self.ctl.fw_prepare(lambda note: self.open_fw_dialog(card, note))

    def open_fw_dialog(self, card_size=None, note_key=None, modal=True):
        from .fw_dialog import FirmwareDialog
        dlg = FirmwareDialog(self.ctl.backend.fw_launcher(), self.settings, self.ip.text().strip() or
                             self.settings["host"], card_size, note_key, self)
        self._fw_dialog = dlg
        if not modal:
            dlg.show()
            return dlg
        try:
            dlg.exec()
        finally:
            self._fw_dialog = None
        return dlg

    def _settings(self):
        dlg = SettingsDialog(self.settings, self)
        if dlg.exec() == QDialog.Accepted:
            self._settings_accepted(dlg)

    def _settings_accepted(self, dlg):
        dlg.apply()
        self.ip.setText(self.settings["host"])
        self._save_settings()
        # language / theme apply at once, but only when changed in the dialog: OK with the combos untouched keeps
        # a --lang / --theme (or NETGD_LANG / NETGD_THEME) override of this run
        if dlg.lang.currentData() != dlg.initial["language"] and self.settings["language"] != i18n.language():
            self._apply_language(self.settings["language"])
        if dlg.theme.currentData() != dlg.initial["theme"] and self.settings["theme"] != theme.current():
            self._apply_theme(self.settings["theme"])

    def set_language(self, code):
        """menu Language: switch now and remember it"""
        if code != self.settings["language"]:
            self.settings["language"] = code
            self._save_settings()
        if code != i18n.language():
            self._apply_language(code)

    def _apply_language(self, code):
        i18n.set_language(code)
        self.retranslate()

    def set_theme(self, code):
        """menu View: switch now and remember it"""
        code = theme.normalize(code)
        if code != self.settings["theme"]:
            self.settings["theme"] = code
            self._save_settings()
        self._apply_theme(code)

    def _apply_theme(self, code):
        theme.apply(code)
        self._theme_changed(theme.effective())

    def _theme_changed(self, _effective=None):
        """the palette changed (menu, settings, or the OS while on "system"): redo the colors set in code"""
        self._colors = theme.colors()
        for c, a in self.theme_actions.items():
            a.setChecked(c == theme.current())
        self.lbl_hint.setStyleSheet("color: %s" % self._colors["muted"])
        self.vmu_big.setStyleSheet("border: 1px solid %s" % self._colors["muted"])
        self._vmu_slot_changed(self.slots.currentRow())     # the fallback icons' color
        self.show_connection(self.ctl._conn_view() if self.ctl else m.ConnectionView())
        locked = QColor(self._colors["locked"])
        for it in self._all_sd_items():
            e = it.data(0, ROLE_ENTRY)
            if e is not None and e.protected:
                for c in range(3):
                    it.setForeground(c, locked)

    def retranslate(self):
        """the language changed (i18n.set_language): redo every text the window shows.  A running transfer or
        an open dialog is left alone; their next update uses the new language."""
        self.setWindowTitle("%s %s" % (tr("app.title"), __version__))
        for setter, key, fmt in self._binds:
            setter(fmt % tr(key) if fmt else tr(key))
        for c, a in self.lang_actions.items():
            a.setChecked(c == i18n.language())
        if self._tracker is not None:
            self.lbl_xfer.setText(self._tracker.label())
        elif self._xfer_idle:
            self.lbl_xfer.setText(tr("xfer.idle"))
        if self._approval is not None:
            self._approval.setWindowTitle(tr("vmu.approve.title"))
            self._approval.button(QMessageBox.Cancel).setText(tr("cancel"))
        if getattr(self, "_fw_dialog", None) is not None:
            self._fw_dialog.retranslate()
        if self.ctl is not None:
            self.ctl.retranslate()          # status / ARM labels, SD tree tool tips and free space, VMU texts
        else:
            self.show_connection(m.ConnectionView())
            for i, s in enumerate(VMU_SLOTS):
                self.slots.item(i).setText("%s  %s" % (s, tr("vmu.empty")))

    def _all_sd_items(self):
        stack = [self.sd.topLevelItem(i) for i in range(self.sd.topLevelItemCount())]
        while stack:
            it = stack.pop()
            yield it
            stack.extend(it.child(i) for i in range(it.childCount()))

    def _save_settings(self):
        try:
            self.settings.save()
        except OSError as e:
            self.error(m.error_message(e))

    def closeEvent(self, ev):
        self.settings["host"] = self.ip.text().strip() or self.settings["host"]
        try:
            self.settings.save()
        except OSError:
            pass
        if self.ctl is not None and self.ctl.busy:
            self.ctl.cancel()
        theme.remove_listener(self._theme_changed)
        QMainWindow.closeEvent(self, ev)

    # ------------------------------------------------------------------------------------------------ View
    def confirm(self, title, text):
        box = _plain(QMessageBox(QMessageBox.Question, title, text, QMessageBox.Yes | QMessageBox.No, self))
        box.button(QMessageBox.Yes).setText(tr("yes"))
        box.button(QMessageBox.No).setText(tr("no"))
        box.setDefaultButton(QMessageBox.No)
        return box.exec() == QMessageBox.Yes

    def info(self, text):
        _plain(QMessageBox(QMessageBox.Information, tr("app.title"), text, QMessageBox.Ok, self)).exec()

    def error(self, text):
        _plain(QMessageBox(QMessageBox.Warning, tr("err.title"), text, QMessageBox.Ok, self)).exec()

    def reset_notice(self, text):
        """after End session: a dialog that cannot be missed -- the card is only re-read after a reset"""
        box = _plain(QMessageBox(QMessageBox.Warning, tr("conn.end.reset"), tr("conn.end.reset"), QMessageBox.Ok,
                                 self))
        f = box.font()
        f.setPointSizeF(f.pointSizeF() * 1.4 if f.pointSizeF() > 0 else 14)
        f.setBold(True)
        box.setFont(f)
        box.setInformativeText(text)
        box.exec()

    def ask_text(self, prompt, default=""):
        text, ok = QInputDialog.getText(self, tr("app.title"), prompt, QLineEdit.Normal, default)
        return text.strip() if ok else None

    def show_connection(self, cv):
        self.lbl_status.setText(cv.status)
        col = self._colors
        hint = getattr(cv, "hint", None)
        self.lbl_status.setStyleSheet(("color: %s; font-weight: bold" % col["error"]) if hint == "reset"
                                      else (("color: %s" % col["warn"]) if hint else ""))
        self.lbl_arm.setText(cv.arm)
        self.lbl_arm.setStyleSheet(("color: %s; font-weight: bold" % col["ok"]) if cv.armed
                                   else ("color: %s" % col["warn"]))
        self.btn_connect.setEnabled(cv.can_connect)
        self.btn_start.setEnabled(cv.can_start)
        self.btn_end.setEnabled(cv.can_end)
        self.btn_send.setEnabled(cv.can_write)
        self.act_install_mgr.setEnabled(cv.can_write)
        self.btn_sd_refresh.setEnabled(cv.can_read)
        self.btn_vmu_refresh.setEnabled(cv.can_read)
        self.sd.setAcceptDrops(cv.can_write)
        self._update_vmu_buttons()

    def _item(self, row):
        it = QTreeWidgetItem([row.name, row.title, row.size_text])
        it.setData(0, ROLE_ENTRY, row.entry)
        it.setTextAlignment(2, Qt.AlignRight | Qt.AlignVCenter)
        it.setToolTip(0, plain_tip(row.tooltip))
        if row.locked:
            it.setIcon(0, self._lock)
            for c in range(3):
                it.setForeground(c, QColor(self._colors["locked"]))
        else:
            it.setIcon(0, self._dir_icon if row.is_dir else self._file_icon)
        for ch in row.children:
            it.addChild(self._item(ch))
        return it

    def show_sd(self, tree):
        self.tree_model = tree
        self.sd.clear()
        for r in tree.rows:
            self.sd.addTopLevelItem(self._item(r))
        self.lbl_free.setText(tree.free_text)
        for c in (0, 2):
            self.sd.resizeColumnToContents(c)

    def retranslate_sd(self, tree):
        """language change: the free space and the tool tips; the tree itself (expanded folders, selection,
        titles fetched so far) stays"""
        self.tree_model = tree
        self.lbl_free.setText(tree.free_text)
        for it in self._all_sd_items():
            e = it.data(0, ROLE_ENTRY)
            if e is not None:
                it.setToolTip(0, plain_tip(m.sd_tooltip(e)))

    def show_title(self, path, title):
        """a folder's game title arrived (fetched in the background after the listing)"""
        for i in range(self.sd.topLevelItemCount()):
            it = self.sd.topLevelItem(i)
            e = it.data(0, ROLE_ENTRY)
            if e is not None and e.path == path:
                it.setText(1, title)
                return

    def show_vmu(self, views):
        self.vmu_views = views
        for i, v in enumerate(views[:self.slots.count()]):
            self.slots.item(i).setText(v.header)
        self._vmu_slot_changed(self.slots.currentRow())

    def busy(self, on, text=""):
        if on:
            self.statusBar().showMessage(text)
        else:
            self.statusBar().clearMessage()

    def transfer_started(self, tracker):
        self._tracker, self._xfer_idle = tracker, False
        self.progress.setValue(0)
        self.lbl_xfer.setText(tracker.label())
        self.btn_cancel.setEnabled(True)
        self.btn_resume.setEnabled(False)

    def transfer_progress(self, tracker):
        self.progress.setValue(tracker.percent)
        self.lbl_xfer.setText(tracker.label())

    def transfer_finished(self, ok, text, resumable):
        if ok:
            self.progress.setValue(100)
        self._tracker, self._xfer_idle = None, not text
        self.lbl_xfer.setText(text or (tr("xfer.idle")))
        self.btn_cancel.setEnabled(False)
        self.btn_resume.setEnabled(resumable)

    def approval_wait(self, text):
        if self._approval is None:
            box = _plain(QMessageBox(QMessageBox.Information, tr("vmu.approve.title"), text, QMessageBox.Cancel, self))
            box.button(QMessageBox.Cancel).setText(tr("cancel"))
            box.setWindowModality(Qt.WindowModal)
            box.rejected.connect(lambda: self.ctl.cancel())
            self._approval = box
        self._approval.setText(text)
        self._approval.show()

    def approval_done(self):
        if self._approval is not None:
            box, self._approval = self._approval, None
            box.blockSignals(True)
            box.hide()
            box.deleteLater()

    def open_url(self, url):
        QDesktopServices.openUrl(QUrl(url))
