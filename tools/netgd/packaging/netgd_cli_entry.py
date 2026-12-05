"""PyInstaller entry point for netgd.exe (the console CLI)."""
import sys

from netgd.cli import main

if __name__ == "__main__":
    sys.exit(main())
