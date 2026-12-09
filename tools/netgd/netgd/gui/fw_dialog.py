"""File -> Firmware update...: NETGD.OGF over the BBA with netgd-ogfput (needs PySide6).

The checks of the file (netgd.ogf), the run of dc-tool-ip (netgd.ogfrun, or the backend's fake launcher in
--demo and the tests) and the step-by-step texts (fwmodel.FwGuide) are Qt-free; this is only the window.
There is deliberately nothing here for ERASE or resident / bootloader writes.
"""

import collections
import os
import time

from PySide6.QtCore import Qt, QTimer
from PySide6.QtGui import QFont, QGuiApplication
from PySide6.QtWidgets import (
    QDialog, QFileDialog, QFormLayout, QFrame, QHBoxLayout, QLabel, QLineEdit, QMessageBox, QPlainTextEdit,
    QProgressBar, QPushButton, QScrollArea, QVBoxLayout, QWidget,
)

from netgd import ogfrun

from . import fwmodel, theme
from .fwmodel import FwGuide, fmt_crc
from .i18n import tr


def _plain(label):
    label.setTextFormat(Qt.PlainText)
    return label


class FirmwareDialog(QDialog):
    TICK_MS = 100

    def __init__(self, launcher, settings, host, card_size=None, note_key=None, parent=None, ask=None):
        QDialog.__init__(self, parent)
        self.launcher, self.settings, self.host, self.card_size = launcher, settings, host, card_size
        self.guide = FwGuide(note_key)
        self.image = None
        self.run = None
        self._lines = collections.deque()
        self._binds = []
        # confirm(title, text) -> bool; tests replace it (a modal box would wait for a click)
        self.ask = ask or self._ask
        self.notify = self._notify
        self.setMinimumWidth(720)
        self._build()
        self.timer = QTimer(self)
        self.timer.timeout.connect(self._tick)
        self.timer.start(self.TICK_MS)
        self.retranslate()

    # ------------------------------------------------------------------------------------------------ layout
    def _bind(self, setter, key):
        self._binds.append((setter, key))

    def _build(self):
        col = theme.colors()
        # everything above the buttons scrolls, so the window can be made smaller than its contents on a
        # low-resolution screen (or a screen partly covered by the taskbar) and the buttons stay visible
        outer = QVBoxLayout(self)
        self.scroll = QScrollArea()
        self.scroll.setWidgetResizable(True)
        self.scroll.setFrameShape(QFrame.NoFrame)
        self.scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAsNeeded)   # only on screens under 720 px wide
        body = QWidget()
        v = QVBoxLayout(body)
        v.setContentsMargins(0, 0, 0, 0)
        self.scroll.setWidget(body)
        outer.addWidget(self.scroll, 1)
        self.setSizeGripEnabled(True)
        self.warn = _plain(QLabel())
        self.warn.setWordWrap(True)
        f = self.warn.font()
        f.setBold(True)
        f.setPointSizeF((f.pointSizeF() if f.pointSizeF() > 0 else 10) * 1.3)
        self.warn.setFont(f)
        self.warn.setStyleSheet("color: %s; border: 2px solid %s; padding: 8px" % (col["error"], col["error"]))
        self._bind(lambda t: self.warn.setText("⚠ " + t), "fw.warning")
        v.addWidget(self.warn)

        form = QFormLayout()
        self.lbl_file, self.lbl_elf, self.lbl_tool = QLabel(), QLabel(), QLabel()
        self._bind(self.lbl_file.setText, "fw.file")
        self._bind(self.lbl_elf.setText, "fw.elf")
        self._bind(self.lbl_tool.setText, "fw.dctool")
        self.ed_file = QLineEdit(self.settings["fw_ogf"] or "")
        self.btn_file = QPushButton()
        self._bind(self.btn_file.setText, "fw.browse")
        form.addRow(self.lbl_file, self._row(self.ed_file, self.btn_file))
        self.info = _plain(QLabel())
        self.info.setWordWrap(True)
        form.addRow("", self.info)
        self.card = _plain(QLabel())
        self.card.setStyleSheet("color: %s" % col["muted"])
        form.addRow("", self.card)
        elf = self.settings["ogfput_elf"] or self.launcher.find_elf() or ""
        self.ed_elf = QLineEdit(elf)
        self.btn_elf = QPushButton()
        self._bind(self.btn_elf.setText, "fw.browse")
        form.addRow(self.lbl_elf, self._row(self.ed_elf, self.btn_elf))
        self.tool = _plain(QLabel())
        form.addRow(self.lbl_tool, self.tool)
        v.addLayout(form)

        line = QFrame()
        line.setFrameShape(QFrame.HLine)
        v.addWidget(line)
        self.lbl_steps = QLabel()
        self._bind(lambda t: self.lbl_steps.setText("<b>%s</b>" % t), "fw.steps")
        v.addWidget(self.lbl_steps)
        self.step_labels = []
        for _k in fwmodel.STEPS:
            lb = _plain(QLabel())
            v.addWidget(lb)
            self.step_labels.append(lb)
        self.say = _plain(QLabel())
        self.say.setWordWrap(True)
        f = self.say.font()
        f.setBold(True)
        f.setPointSizeF((f.pointSizeF() if f.pointSizeF() > 0 else 10) * 1.15)
        self.say.setFont(f)
        self.say.setMinimumHeight(64)
        self.say.setFrameShape(QFrame.StyledPanel)
        self.say.setMargin(8)
        v.addWidget(self.say)
        self.exit_hint = _plain(QLabel())
        v.addWidget(self.exit_hint)
        ph = QHBoxLayout()
        self.prog_label = _plain(QLabel())
        self.prog = QProgressBar()
        self.prog.setRange(0, 100)
        ph.addWidget(self.prog_label, 1)
        ph.addWidget(self.prog, 2)
        v.addLayout(ph)
        self.lbl_log = QLabel()
        self._bind(self.lbl_log.setText, "fw.log")
        v.addWidget(self.lbl_log)
        self.log = QPlainTextEdit()
        self.log.setReadOnly(True)
        self.log.setMaximumBlockCount(5000)
        mono = QFont("Consolas")
        mono.setStyleHint(QFont.Monospace)
        self.log.setFont(mono)
        self.log.setMinimumHeight(160)
        v.addWidget(self.log, 1)

        bh = QHBoxLayout()
        bh.addStretch(1)
        self.btn_start, self.btn_stop, self.btn_close = QPushButton(), QPushButton(), QPushButton()
        for b_, key in ((self.btn_start, "fw.start"), (self.btn_stop, "fw.stop"), (self.btn_close, "fw.close")):
            self._bind(b_.setText, key)
            bh.addWidget(b_)
        outer.addLayout(bh)

        self.btn_file.clicked.connect(self._pick_file)
        self.btn_elf.clicked.connect(self._pick_elf)
        self.ed_file.editingFinished.connect(self._check)
        self.btn_start.clicked.connect(self.start)
        self.btn_stop.clicked.connect(self.stop)
        self.btn_close.clicked.connect(self.reject)

    def showEvent(self, event):
        QDialog.showEvent(self, event)
        if not getattr(self, "_fitted", False):
            self._fitted = True
            self.fit_to_screen()

    def fit_to_screen(self):
        """Size the window for all its contents, but never larger than the screen's free area (without the
        taskbar), and move it fully onto that area; what does not fit scrolls"""
        screen = self.screen() or QGuiApplication.primaryScreen()
        if screen is None:
            return
        avail = screen.availableGeometry()
        body = self.scroll.widget()
        # the title bar and borders (not known yet before the first paint on some platforms: assume Windows')
        frame_w = self.frameGeometry().width() - self.geometry().width()
        frame_h = self.frameGeometry().height() - self.geometry().height()
        if frame_h <= 0:
            frame_w, frame_h = 16, 40
        # the whole body plus what is outside the scroll area (margins, buttons, a scroll bar)
        extra_w = self.sizeHint().width() - self.scroll.sizeHint().width()
        extra_h = self.sizeHint().height() - self.scroll.sizeHint().height()
        want_w = max(self.minimumWidth(), body.sizeHint().width() + extra_w
                     + self.scroll.verticalScrollBar().sizeHint().width())
        w = min(want_w, avail.width() - frame_w)
        # the wrapped labels' height at the width the body will really get
        bw = max(1, w - extra_w - self.scroll.verticalScrollBar().sizeHint().width())
        lay = body.layout()
        want_h = ((lay.totalHeightForWidth(bw) if lay.hasHeightForWidth() else body.sizeHint().height())
                  + extra_h)
        h = min(want_h, avail.height() - frame_h)
        self.setMinimumWidth(min(self.minimumWidth(), w))
        self.resize(w, h)
        x = min(max(self.x(), avail.left()), avail.right() + 1 - w - frame_w)
        y = min(max(self.y(), avail.top()), avail.bottom() + 1 - h - frame_h)
        self.move(max(x, avail.left()), max(y, avail.top()))

    def _row(self, edit, button):
        w = QWidget()
        h = QHBoxLayout(w)
        h.setContentsMargins(0, 0, 0, 0)
        h.addWidget(edit, 1)
        h.addWidget(button)
        return w

    def retranslate(self):
        self.setWindowTitle(tr("fw.title"))
        for setter, key in self._binds:
            setter(tr(key))
        self._check()
        self._show()

    # ------------------------------------------------------------------------------------------------ inputs
    def _pick_file(self):
        start = self.ed_file.text() or self.settings["download_dir"] or ""
        path, _f = QFileDialog.getOpenFileName(self, tr("fw.pick_ogf"), start,
                                               "NetGD firmware (*.ogf *.OGF);;All files (*.*)")
        if path:
            self.set_file(path)

    def _pick_elf(self):
        path, _f = QFileDialog.getOpenFileName(self, tr("fw.pick_elf"), self.ed_elf.text(),
                                               "netgd-ogfput (*.elf);;All files (*.*)")
        if path:
            self.ed_elf.setText(os.path.normpath(path))

    def set_file(self, path):
        self.ed_file.setText(os.path.normpath(path))
        self._check()

    def _check(self):
        path = self.ed_file.text().strip()
        col = theme.colors()
        if not path:
            self.image = None
            self.info.setText(tr("fw.nofile"))
            self.info.setStyleSheet("color: %s" % col["muted"])
        else:
            self.image, text = fwmodel.check_text(path, self.card_size)
            self.info.setText(text)
            self.info.setStyleSheet("color: %s" % (col["error"] if not self.image else
                                                   col["warn"] if self.image.card_size_mismatch else col["ok"]))
        self.card.setText(tr("fw.card", size="{:,}".format(self.card_size)) if self.card_size
                          else tr("fw.card.unknown"))
        tool = self.launcher.find_dc_tool()
        self.tool.setText(tool or tr("fw.dctool.none"))
        self._buttons()

    # ------------------------------------------------------------------------------------------------ the run
    @staticmethod
    def _ask(title, text):
        box = QMessageBox(QMessageBox.Warning, title, text, QMessageBox.Yes | QMessageBox.No)
        box.setTextFormat(Qt.PlainText)
        box.button(QMessageBox.Yes).setText(tr("yes"))
        box.button(QMessageBox.No).setText(tr("no"))
        box.setDefaultButton(QMessageBox.No)
        return box.exec() == QMessageBox.Yes

    def _say_error(self, text):
        self.say.setText(text)
        self.say.setStyleSheet("color: %s" % theme.colors()["error"])

    def start(self):
        if self.run is not None and self.run.running:
            return False
        self._check()
        if self.image is None:
            return False
        elf = self.ed_elf.text().strip()
        if not elf:
            self._say_error(tr("fw.err.no_elf"))
            return False
        path = self.ed_file.text().strip()
        # everything the run needs first: nothing is stopped when the ELF, dc-tool-ip or the address is wrong
        try:
            self.launcher.check(self.host, path, elf)
        except Exception as e:      # noqa: BLE001 - OgfRunError, LaunchError (bad host)
            code = getattr(e, "code", "")
            key = "fw.err." + code if code in ("no_elf", "no_dc_tool") else "fw.err.run"
            self._say_error(tr(key, detail=str(e)))
            return False
        img = self.image
        if not self.ask(tr("fw.title"), tr("fw.confirm", name=os.path.basename(path), version=img.version,
                                           crc=fmt_crc(img.crc))):
            return False
        stale = self.launcher.stale()
        if stale:
            if not self.ask(tr("fw.title"), tr("fw.stale.ask", pids=", ".join(str(p) for p, _n in stale))):
                return False
            for pid, _n in stale:
                try:
                    self.launcher.stop(pid)
                except Exception:       # noqa: BLE001 - it may have ended on its own
                    pass
            time.sleep(0.3)
        self.settings["fw_ogf"] = path
        self.settings["ogfput_elf"] = elf
        try:
            self.settings.save()
        except (OSError, AttributeError):
            pass
        self.log.clear()
        self._lines.clear()
        self.guide.start()
        try:
            # the staged copy must still be what the user confirmed (version, CRC)
            self.run = self.launcher.run(self.host, path, elf, self._lines.append, expect=(img.version, img.crc))
        except ogfrun.OgfRunError as e:
            self.guide.__init__(self.guide.note_key)
            key = "fw.err." + e.code if e.code in ("no_elf", "no_dc_tool", "no_drive", "changed") else "fw.err.run"
            self._say_error(tr(key, detail=str(e)))
            self._buttons()
            return False
        except Exception as e:      # noqa: BLE001 - bad host, OSError from Popen ...
            self.guide.__init__(self.guide.note_key)
            self._say_error(tr("fw.err.run", detail=str(e)))
            self._buttons()
            return False
        self._show()
        return True

    def stop(self):
        """the Stop button: same rules as closing"""
        if self.run is not None and self.run.running and self._may_stop():
            self.run.stop()

    def _may_stop(self):
        """drain the lines that arrived since the last tick first: a "Do not power off" may be among them"""
        self._tick()
        if self.run is None or not self.run.running:
            return True
        if not self.guide.can_close():
            self.notify(tr("fw.close.busy"))
            return False
        warn = self.guide.close_warning()
        if warn and not self.ask(tr("fw.title"), tr(warn)):
            return False
        # the answer took time: a line may have come in meanwhile (A pressed: the install started)
        self._tick()
        if self.run.running and not self.guide.can_close():
            self.notify(tr("fw.close.busy"))
            return False
        return True

    def _tick(self):
        """drain the reader thread's lines, notice the end of dc-tool-ip"""
        changed = False
        while self._lines:
            line = self._lines.popleft()
            self.log.appendPlainText(line)
            self.guide.feed(line)
            changed = True
        if self.run is not None and not self.run.running and self.guide.running:
            self.guide.process_ended(self.run.returncode)
            changed = True
        if changed:
            self._show()

    def drain(self, timeout=5.0):
        """tests: wait for the run to end, then process everything"""
        end = time.monotonic() + timeout
        while self.run is not None and self.run.running and time.monotonic() < end:
            time.sleep(0.01)
        self._tick()

    def _show(self):
        g = self.guide
        col = theme.colors()
        for i, (lb, key) in enumerate(zip(self.step_labels, fwmodel.STEPS)):
            # JIS symbols (the Japanese UI fonts have them): current, done, to come
            if i == g.step and g.phase != "done":
                mark = "▶ "
            elif i < g.step or (g.phase == "done" and g.result == "ok"):
                mark = "● "
            else:
                mark = "○ "
            lb.setText(mark + tr("fw.step." + key))
            f = lb.font()
            f.setBold(i == g.step)
            lb.setFont(f)
        self.say.setText(g.message())
        color = {"ok": col["ok"], "failed": col["error"], "warn": col["warn"]}.get(g.result, "")
        if g.phase in ("writing", "applying", "confirm"):
            color = col["warn"]
        self.say.setStyleSheet(("color: %s" % color) if color else "")
        self.exit_hint.setText(g.exit_hint())
        self.prog_label.setText(g.progress_text())
        pc = g.percent()
        if pc is not None:
            self.prog.setValue(pc)
        elif g.phase == "done":
            self.prog.setValue(100 if g.result == "ok" else self.prog.value())
        elif not g.running:
            self.prog.setValue(0)
        self._buttons()

    def _buttons(self):
        running = self.run is not None and self.run.running
        self.btn_start.setEnabled(not running and self.image is not None)
        self.btn_stop.setEnabled(running and self.guide.can_close())
        self.btn_close.setEnabled(not running or self.guide.can_close())
        for w in (self.ed_file, self.btn_file, self.ed_elf, self.btn_elf):
            w.setEnabled(not running)

    def _may_close(self):
        if self.run is not None and self.run.running:
            if not self._may_stop():
                return False
            if self.run.running:
                self.run.stop()
        return True

    def _notify(self, text):
        QMessageBox.warning(self, tr("fw.title"), text)

    def reject(self):           # Esc, the close button, the window's X (through closeEvent)
        if self._may_close():
            self.timer.stop()
            QDialog.reject(self)

    def closeEvent(self, ev):
        if not self._may_close():
            ev.ignore()
            return
        QDialog.closeEvent(self, ev)
