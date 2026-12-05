"""Light / dark theme.  The setting is "system" | "light" | "dark" (gui.json "theme", --theme, View menu).

The decision logic (resolve, colors, the palette tables) is plain Python and unit-tested without Qt; apply() and
the OS-change hook import PySide6 lazily.

  dark                  Fusion style + a dark QPalette
  light, OS is dark     Fusion style + a light QPalette (the native style would follow the OS and stay dark)
  light, OS is light    the style and palette Qt started with (windows11 / windowsvista)
  system                dark or light from the OS: Qt 6.5+ QStyleHints.colorScheme(), else the Windows registry
                        (HKCU ...\\Themes\\Personalize AppsUseLightTheme); follows a live OS change (Qt 6.5+)
"""

import sys

THEMES = ("system", "light", "dark")

# text colors the window sets itself (status label, ARM label, drop hint, protected rows), readable on each base
COLORS = {
    "light": {"error": "#cf222e", "warn": "#9a6700", "ok": "#1a7f37", "muted": "#6e7781", "locked": "#6a6a6a"},
    "dark": {"error": "#ff7b72", "warn": "#e3b341", "ok": "#3fb950", "muted": "#9da5ae", "locked": "#8b949e"},
}

# QPalette roles (active / inactive) and the disabled group, by role name
PALETTES = {
    "dark": {
        "Window": "#2b2b2b", "WindowText": "#e6e6e6", "Base": "#1f1f1f", "AlternateBase": "#2a2a2a",
        "ToolTipBase": "#3a3a3a", "ToolTipText": "#f0f0f0", "PlaceholderText": "#8a8a8a", "Text": "#e6e6e6",
        "Button": "#353535", "ButtonText": "#e6e6e6", "BrightText": "#ff5555", "Light": "#4a4a4a",
        "Midlight": "#3e3e3e", "Mid": "#2f2f2f", "Dark": "#1a1a1a", "Shadow": "#000000",
        "Highlight": "#2f6fc4", "HighlightedText": "#ffffff", "Link": "#6cb6ff", "LinkVisited": "#c297ff",
    },
    "light": {
        "Window": "#f0f0f0", "WindowText": "#1f1f1f", "Base": "#ffffff", "AlternateBase": "#f5f5f5",
        "ToolTipBase": "#ffffdc", "ToolTipText": "#1f1f1f", "PlaceholderText": "#7a7a7a", "Text": "#1f1f1f",
        "Button": "#f0f0f0", "ButtonText": "#1f1f1f", "BrightText": "#ffffff", "Light": "#ffffff",
        "Midlight": "#e3e3e3", "Mid": "#a0a0a0", "Dark": "#a0a0a0", "Shadow": "#696969",
        "Highlight": "#0063b1", "HighlightedText": "#ffffff", "Link": "#0b5cad", "LinkVisited": "#6f42c1",
    },
}
DISABLED = {
    "dark": {"WindowText": "#7a7a7a", "Text": "#7a7a7a", "ButtonText": "#7a7a7a", "HighlightedText": "#a0a0a0",
             "Highlight": "#3a3a3a", "Base": "#262626", "PlaceholderText": "#5c5c5c"},
    "light": {"WindowText": "#a0a0a0", "Text": "#a0a0a0", "ButtonText": "#a0a0a0", "HighlightedText": "#ffffff",
              "Highlight": "#c8c8c8", "Base": "#f0f0f0", "PlaceholderText": "#b8b8b8"},
}

_current = "system"         # the setting in effect (what the View menu shows)
_effective = "light"        # what it resolved to
_listeners = []             # fn(effective) after a live OS change re-applied the theme
_orig_style = None          # the style Qt started with
_orig_palette = None        # and its palette, when Qt started in light mode (else None: Fusion + light palette)
_hooked = False


def normalize(value):
    return value if value in THEMES else "system"


def current():
    return _current


def effective():
    return _effective


def resolve(setting, qt_scheme=None, registry_dark=None):
    """-> "light" | "dark".  qt_scheme: "dark" / "light" / None (unknown, or Qt older than 6.5);
    registry_dark: True / False / None (not Windows, or no value)."""
    s = normalize(setting)
    if s != "system":
        return s
    if qt_scheme in ("dark", "light"):
        return qt_scheme
    if registry_dark is not None:
        return "dark" if registry_dark else "light"
    return "light"


def registry_dark():
    """True when Windows apps use the dark mode, False for light, None when unknown"""
    if sys.platform != "win32":
        return None
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") as k:
            value, _t = winreg.QueryValueEx(k, "AppsUseLightTheme")
        return not bool(value)
    except (OSError, ImportError):
        return None


def colors(eff=None):
    return dict(COLORS[eff or _effective])


# ------------------------------------------------------------------------------------------------------- Qt part

def qt_scheme(app=None):
    """the OS color scheme as Qt reports it (Qt 6.5+): "dark" / "light" / None"""
    try:
        from PySide6.QtCore import Qt
        from PySide6.QtGui import QGuiApplication
        app = app or QGuiApplication.instance()
        cs = app.styleHints().colorScheme()
    except (ImportError, AttributeError):
        return None
    if cs == Qt.ColorScheme.Dark:
        return "dark"
    if cs == Qt.ColorScheme.Light:
        return "light"
    return None


def os_dark(app=None):
    return resolve("system", qt_scheme(app), registry_dark()) == "dark"


def make_palette(name):
    from PySide6.QtGui import QColor, QPalette
    pal = QPalette()
    for role, color in PALETTES[name].items():
        r = getattr(QPalette.ColorRole, role, None)
        if r is None:
            continue
        for group in (QPalette.ColorGroup.Active, QPalette.ColorGroup.Inactive, QPalette.ColorGroup.Disabled):
            pal.setColor(group, r, QColor(color))       # disabled: the same, then the greyed-out roles below
    for role, color in DISABLED[name].items():
        r = getattr(QPalette.ColorRole, role, None)
        if r is not None:
            pal.setColor(QPalette.ColorGroup.Disabled, r, QColor(color))
    return pal


def apply(setting, app=None):
    """switch the running application to this theme setting; returns "light" / "dark"."""
    global _current, _effective, _orig_style, _orig_palette
    from PySide6.QtGui import QPalette
    from PySide6.QtWidgets import QApplication, QToolTip
    app = app or QApplication.instance()
    _current = normalize(setting)
    dark_os = os_dark(app)
    if _orig_style is None:
        st = app.style()
        _orig_style = (st.name() if hasattr(st, "name") else st.objectName()) or "Fusion"
        # style.standardPalette() of windows11 is the old grey one: keep the palette Qt really started with
        _orig_palette = None if dark_os else QPalette(app.palette())
    _effective = resolve(_current, "dark" if dark_os else "light")
    if _effective == "dark":
        app.setStyle("Fusion")
        pal = make_palette("dark")
    elif dark_os or _orig_palette is None:
        app.setStyle("Fusion")
        pal = make_palette("light")
    else:
        app.setStyle(_orig_style)
        pal = QPalette(_orig_palette)
    app.setPalette(pal)
    QToolTip.setPalette(pal)
    _hook_os_changes(app)
    return _effective


def add_listener(fn):
    if fn not in _listeners:
        _listeners.append(fn)


def remove_listener(fn):
    if fn in _listeners:
        _listeners.remove(fn)


def _hook_os_changes(app):
    global _hooked
    if _hooked:
        return
    _hooked = True
    try:
        app.styleHints().colorSchemeChanged.connect(lambda _scheme: _os_changed(app))
    except AttributeError:          # Qt older than 6.5: only the registry, read at start / on a theme change
        pass


def _os_changed(app):
    if _current != "system":
        return
    apply(_current, app)
    for fn in list(_listeners):
        try:
            fn(_effective)
        except RuntimeError:        # the window is gone
            remove_listener(fn)
