"""VMU save icons for the window (needs PySide6): VmsInfo frames -> QPixmap, and a drawn fallback icon for a
file without a usable VMS header (or while the icons are being read)."""

from PySide6.QtCore import QRectF, Qt
from PySide6.QtGui import QColor, QFont, QImage, QPainter, QPen, QPixmap

_cache = {}


def frame_pixmap(info, frame=0, size=32):
    """the icon frame scaled to size x size without smoothing (pixel art), or None"""
    if info is None or not getattr(info, "has_icon", False):
        return None
    key = (id(info), frame % len(info.frames), size)
    pm = _cache.get(key)
    if pm is not None and pm[0] is info:
        return pm[1]
    raw = info.rgba(frame)
    img = QImage(raw, 32, 32, 32 * 4, QImage.Format_RGBA8888).copy()     # copy: own the pixels
    if size != 32:
        img = img.scaled(size, size, Qt.IgnoreAspectRatio, Qt.FastTransformation)
    p = QPixmap.fromImage(img)
    if len(_cache) > 512:
        _cache.clear()
    _cache[key] = (info, p)
    return p


def fallback_pixmap(size=32, loading=False, color="#808080"):
    """a VMU-shaped outline with "?" (no header) or "..." (being read)"""
    key = ("fallback", size, loading, color)
    pm = _cache.get(key)
    if pm is not None:
        return pm[1]
    p = QPixmap(size, size)
    p.fill(Qt.transparent)
    g = QPainter(p)
    g.setRenderHint(QPainter.Antialiasing)
    c = QColor(color)
    g.setPen(QPen(c, max(1.0, size / 20)))
    m = size * 0.12
    g.drawRoundedRect(QRectF(m, m * 0.6, size - 2 * m, size - 1.2 * m), size * 0.12, size * 0.12)
    f = QFont()
    f.setPixelSize(int(size * 0.5))
    f.setBold(True)
    g.setFont(f)
    g.drawText(QRectF(0, 0, size, size), Qt.AlignCenter, "…" if loading else "?")
    g.end()
    _cache[key] = (None, p)
    return p
