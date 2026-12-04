"""NetGD Manager desktop GUI (PySide6).  Run: python -m netgd.gui [--demo] [--lang en] [--host IP]

Layers: backend.py (interface + errors) <- adapter.py (core netgd.*) / fake_backend.py (in-memory demo);
models.py + controller.py (plain Python, unit-tested); window.py + workers.py (Qt only).
"""
