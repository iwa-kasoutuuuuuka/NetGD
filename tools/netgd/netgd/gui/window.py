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
from .backend import VMU_SLOTS
from .controller import View
from .i18n import tr

ROLE_ENTRY = Qt.UserRole + 1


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
        bb = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        bb.accepted.connect(self.accept)
        bb.rejected.connect(self.reject)
        form.addRow(bb)

    def apply(self):
        for k, e in self.edits.items():
            self.settings[k] = e.text().strip()
        self.settings["language"] = self.lang.currentData()


class MainWindow(QMainWindow, View):
    def __init__(self, settings):
        QMainWindow.__init__(self)
        self.settings = settings
        self.ctl = None                 # set by attach()
        self.tree_model = None
        self.vmu_views = []
        self._approval = None
        self._lock = lock_icon()
        st = self.style()
        self._dir_icon = st.standardIcon(QStyle.SP_DirIcon)
        self._file_icon = st.standardIcon(QStyle.SP_FileIcon)
        self.setWindowTitle("%s %s" % (tr("app.title"), __version__))
        self.resize(1180, 720)
        self._build()

    def attach(self, ctl):
        self.ctl = ctl
        self.show_connection(ctl._conn_view())
        self.timer = QTimer(self)
        self.timer.timeout.connect(ctl.poll_state)
        self.timer.start(3000)

    # ------------------------------------------------------------------------------------------------ layout
    def _build(self):
        self._build_menu()
        central = QWidget()
        root = QVBoxLayout(central)

        # connection bar
        bar = QHBoxLayout()
        bar.addWidget(QLabel(tr("conn.ip")))
        self.ip = QLineEdit(self.settings["host"])
        self.ip.setFixedWidth(130)
        bar.addWidget(self.ip)
        self.btn_connect = QPushButton(tr("conn.connect"))
        self.btn_start = QPushButton(tr("conn.start"))
        self.lbl_status = _plain(QLabel(tr("conn.state.offline")))
        self.lbl_arm = _plain(QLabel(tr("conn.arm.unknown")))
        self.btn_end = QPushButton(tr("conn.end"))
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
        self.btn_cancel = QPushButton(tr("xfer.cancel"))
        self.btn_resume = QPushButton(tr("xfer.resume"))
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
        mf = mb.addMenu(tr("menu.file"))
        a = QAction(tr("menu.settings"), self)
        a.triggered.connect(self._settings)
        mf.addAction(a)
        self.act_install_mgr = QAction(tr("mgr.install"), self)
        self.act_install_mgr.triggered.connect(self._install_mgr)
        self.act_install_mgr.setEnabled(False)
        mf.addAction(self.act_install_mgr)
        mf.addSeparator()
        a = QAction(tr("menu.quit"), self)
        a.triggered.connect(self.close)
        mf.addAction(a)
        ml = mb.addMenu(tr("menu.language"))
        group = QActionGroup(self)
        group.setExclusive(True)
        for code in ("ja", "en"):
            a = QAction(tr("lang." + code), self, checkable=True)
            group.addAction(a)
            a.setChecked(i18n.language() == code)
            a.triggered.connect(lambda _c=False, code=code: self._set_language(code))
            ml.addAction(a)

    def _build_sd(self):
        w = QWidget()
        v = QVBoxLayout(w)
        v.setContentsMargins(0, 0, 0, 0)
        top = QHBoxLayout()
        top.addWidget(QLabel("<b>%s</b>" % tr("sd.title")))
        self.lbl_free = _plain(QLabel(""))
        top.addWidget(self.lbl_free)
        top.addStretch(1)
        self.btn_send = QPushButton(tr("sd.send"))
        self.btn_sd_refresh = QPushButton(tr("sd.refresh"))
        top.addWidget(self.btn_send)
        top.addWidget(self.btn_sd_refresh)
        v.addLayout(top)
        self.sd = SdTreeWidget()
        self.sd.setColumnCount(3)
        self.sd.setHeaderLabels([tr("sd.col.name"), tr("sd.col.title"), tr("sd.col.size")])
        self.sd.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.sd.setContextMenuPolicy(Qt.CustomContextMenu)
        self.sd.customContextMenuRequested.connect(self._sd_menu)
        self.sd.filesDropped.connect(lambda paths, entry: self.ctl.drop(paths, entry))
        self.sd.header().setSectionResizeMode(1, QHeaderView.Stretch)
        self.sd.setIconSize(QSize(16, 16))
        v.addWidget(self.sd, 1)
        hint = QLabel(tr("sd.drop.hint"))
        hint.setStyleSheet("color: gray")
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
        top.addWidget(QLabel("<b>%s</b>" % tr("vmu.title")))
        top.addStretch(1)
        self.btn_vmu_refresh = QPushButton(tr("vmu.refresh"))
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
        self.vmu_files.setColumnCount(3)
        self.vmu_files.setHeaderLabels([tr("vmu.col.name"), tr("vmu.col.blocks"), tr("vmu.col.protect")])
        self.vmu_files.setRootIsDecorated(False)
        h.addWidget(self.vmu_files, 1)
        v.addLayout(h, 1)
        btns = QHBoxLayout()
        self.btn_backup = QPushButton(tr("vmu.backup"))
        self.btn_restore = QPushButton(tr("vmu.restore"))
        self.btn_push = QPushButton(tr("vmu.push"))
        self.btn_vdel = QPushButton(tr("vmu.delete"))
        for b_ in (self.btn_backup, self.btn_restore, self.btn_push, self.btn_vdel):
            btns.addWidget(b_)
        v.addLayout(btns)
        self.btn_workbench = QPushButton(tr("vmu.workbench"))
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
        self.vmu_files.clear()
        if 0 <= row < len(self.vmu_views):
            v = self.vmu_views[row]
            for r in v.rows:
                it = QTreeWidgetItem([r.name, r.blocks, r.protect])
                it.setData(0, ROLE_ENTRY, r.file)
                if r.file.copy_protect:
                    it.setIcon(0, self._lock)
                    it.setToolTip(0, tr("sd.locked"))
                self.vmu_files.addTopLevelItem(it)
        self._update_vmu_buttons()

    def _update_vmu_buttons(self):
        cv = self.ctl._conn_view() if self.ctl else m.ConnectionView()
        row = self.slots.currentRow()
        present = 0 <= row < len(self.vmu_views) and self.vmu_views[row].present
        for b_ in (self.btn_backup, self.btn_restore, self.btn_push, self.btn_vdel):
            b_.setEnabled(cv.can_read and present)

    # ------------------------------------------------------------------------------------------------ menu actions
    def _settings(self):
        dlg = SettingsDialog(self.settings, self)
        if dlg.exec() == QDialog.Accepted:
            old_lang = self.settings["language"]
            dlg.apply()
            self.ip.setText(self.settings["host"])
            self._save_settings()
            if self.settings["language"] != old_lang:
                self.info(tr("lang.restart"))

    def _set_language(self, code):
        if code != self.settings["language"]:
            self.settings["language"] = code
            self._save_settings()
            self.info(tr("lang.restart"))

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
        self.lbl_status.setStyleSheet("color: #cf222e; font-weight: bold" if getattr(cv, "hint", None) == "reset"
                                      else ("color: #9a6700" if getattr(cv, "hint", None) else ""))
        self.lbl_arm.setText(cv.arm)
        self.lbl_arm.setStyleSheet("color: #1a7f37; font-weight: bold" if cv.armed else "color: #9a6700")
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
                it.setForeground(c, QColor(140, 140, 140))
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
