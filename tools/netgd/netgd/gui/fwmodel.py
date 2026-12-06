"""The firmware update guide (menu File -> Firmware update...): what to tell the user, step by step, from the
console lines of netgd-ogfput (netgd.ogfrun.classify).  No Qt; fw_dialog.py shows it.

Phases:  ready -> uploading (dc-tool-ip sends the ELF) -> checking (drive + file on the Dreamcast)
         -> writing (NETGD.OGF on the card, header last) -> confirm (hold A / START on the pad)
         -> applying (the drive restarts, the resident installs) -> done (result: ok / neutral / warn / failed)
Messages are looked up with tr() each time they are shown, so a language change applies at once.
"""

import re

from netgd import ogf, ogfrun

from .i18n import tr

PHASES = ("ready", "uploading", "checking", "writing", "confirm", "applying", "done")
# the five steps of the guide (fw.step.<key>) and the phase each one belongs to
STEPS = ("dcload", "upload", "write", "confirm", "done")
_STEP_OF = {"ready": 0, "uploading": 1, "checking": 1, "writing": 2, "confirm": 3, "applying": 3, "done": 4}

_PROGRESS = re.compile(r"^(writing|waiting for the new firmware) (\d+) / (\d+)$")


def fmt_crc(v):
    return "%08X" % (v & 0xFFFFFFFF)


def describe_image(img):
    return tr("fw.info", version=img.version, crc=fmt_crc(img.crc), size="{:,}".format(img.size),
              sectors=img.sectors)


def check_text(path, card_size=None):
    """-> (OgfImage or None, text) for the file chosen in the dialog"""
    try:
        img = ogf.check_file(path, card_size)
    except OSError as e:
        return None, tr("fw.bad", why=str(e))
    except ogf.OgfError as e:
        return None, tr("fw.bad", why=tr("fw.err." + e.code) + ("  (%s)" % e.detail if e.detail else ""))
    text = describe_image(img)
    if img.card_size_mismatch:
        text += "\n" + tr("fw.card.mismatch", card="{:,}".format(img.card_size_mismatch),
                           size="{:,}".format(img.size))
    return img, text


class FwGuide(object):
    def __init__(self, note_key=None):
        self.phase = "ready"
        self.result = None              # ok | neutral | warn | failed
        self.event = None               # the event that decided the result
        self.line = ""                  # the console text that came with it
        self.note_key = note_key        # shown in front of the "ready" text (session ended / reset needed)
        self.progress = None            # (done, total) while writing / waiting
        self.progress_what = ""
        self.bar = None                 # what the progress bar keeps between progress lines (0..100)
        self.last_red = ""              # the last plain console text (for a failure without its own message)
        self.wrote = False              # writing started: a power cut now needs another run

    @property
    def step(self):
        return _STEP_OF[self.phase]

    @property
    def running(self):
        return self.phase not in ("ready", "done")

    def can_close(self):
        """closing ends dc-tool-ip: not while the card is written or the drive installs.  While the program
        waits for A / B (confirm) the file on the card is complete and verified: closing is allowed after the
        warning of close_warning()"""
        return self.phase not in ("writing", "applying")

    def close_warning(self):
        """i18n key of the warning to confirm before closing now, or None"""
        return "fw.close.confirm_phase" if self.phase == "confirm" else None

    def start(self):
        self.__init__(self.note_key)
        self.phase = "uploading"

    def feed(self, line):
        """one console line -> (event, text) or None"""
        ev = ogfrun.classify(line)
        if ev is None:
            return None
        kind, text = ev
        if self.phase == "done":
            return ev
        if kind in ("tool", "tool_error"):
            if kind == "tool_error":
                self.last_red = text
            return ev
        if self.phase == "uploading":
            self.phase = "checking"
        if kind in ogfrun.RESULT:
            # "Nothing was written." follows the line that says why (drive, file): show that one
            self._result(ogfrun.RESULT[kind], kind, self.last_red if kind == "nothing_written" and self.last_red
                         else text)
        elif kind == "writing":
            self.phase, self.wrote = "writing", True
        elif kind == "confirm":
            self.phase, self.progress, self.progress_what, self.bar = "confirm", None, "", 100
        elif kind == "progress":
            m = _PROGRESS.match(text)
            if text.startswith(("applying", "waiting")):
                self.phase = "applying"
            if m:
                self.progress_what, self.progress = m.group(1), (int(m.group(2)), int(m.group(3)))
                self.bar = self.percent()
            else:
                # verifying / writing the header: the sectors are all sent; applying: a new bar starts
                self.progress_what, self.progress = text, None
                self.bar = 0 if text.startswith("applying") else 100
        elif kind == "exit_prompt":
            # the program waits for START: without a result line before, it stopped on an error it showed in red
            self._result("failed", "failed", self.last_red)
        elif kind in ("info", "error"):
            self.last_red = text
        return ev

    def _result(self, result, event, text):
        self.phase, self.result, self.event, self.line, self.progress = "done", result, event, text, None

    def process_ended(self, code):
        """dc-tool-ip ended (the program exited, the upload failed, or it was stopped)"""
        if self.phase == "done" or self.phase == "ready":
            return
        if self.wrote:
            self._result("warn", "lost", "")
        else:
            self._result("failed", "exited", self.last_red or str(code))
        self.code = code

    def message(self):
        if self.phase == "ready":
            text = tr("fw.say.ready")
            return (tr(self.note_key) + "\n\n" + text) if self.note_key else text
        if self.phase == "done":
            return tr("fw.res." + self.event, line=self.line, code=getattr(self, "code", ""))
        return tr("fw.say." + self.phase)

    def progress_text(self):
        if not self.progress:
            if not self.running or not self.progress_what:
                return ""
            key = "fw.prog." + self.progress_what
            t = tr(key)
            return self.progress_what if t == key else t
        d, t = self.progress
        what = tr("fw.prog.write") if self.progress_what == "writing" else tr("fw.prog.wait")
        if self.progress_what != "writing":
            d, t = d // 1000, t // 1000
        return "%s %d / %d" % (what, d, t)

    def percent(self):
        if not self.progress or not self.progress[1]:
            return self.bar if self.running else None
        return max(0, min(100, self.progress[0] * 100 // self.progress[1]))

    def exit_hint(self):
        """after a result the Dreamcast program waits for START"""
        return tr("fw.exit_hint") if self.phase == "done" and self.event not in ("exited", "lost") else ""
