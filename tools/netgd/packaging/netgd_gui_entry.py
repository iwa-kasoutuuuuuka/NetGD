"""PyInstaller entry point for netgd.exe (the GUI)."""
import sys

from netgd.gui.app import main

if __name__ == "__main__":
    sys.exit(main())
