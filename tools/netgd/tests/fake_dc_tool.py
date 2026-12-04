"""Stand-in for dc-tool-ip in the launch tests: `fake_dc_tool.py -t HOST -x ELF` serves a fake netgd-mgr
(dcload mode) on 127.0.0.1:$NETGD_FAKE_PORT until killed.  NETGD_FAKE_EXIT=1: exit at once (a failed upload)."""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

if __name__ == "__main__":
    print("dc-tool-ip (fake) args: %s" % " ".join(sys.argv[1:]), flush=True)
    if os.environ.get("NETGD_FAKE_EXIT") == "1":
        print("Error: no answer from the Dreamcast", flush=True)
        sys.exit(3)
    from fake_dc import FakeDC
    time.sleep(0.3)
    FakeDC(mode="dcload").start(int(os.environ["NETGD_FAKE_PORT"]))
    while True:
        time.sleep(1)
