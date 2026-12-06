"""Stand-in for dc-tool-ip in the netgd-ogfput tests: `fake_ogf_tool.py -t HOST -x ELF` prints what the real
dc-tool-ip + netgd-ogfput would, after checking that /pc/NETGD.OGF (here: NETGD.OGF in the current folder, the
tests use ogfrun.PlainMapper) is there.  NETGD_FAKE_OGF=bad: the Dreamcast refuses the drive."""

import os
import sys

if __name__ == "__main__":
    P = "[netgd-ogfput] "
    out = sys.stdout
    out.write("dc-tool-ip (fake) args: %s\n" % " ".join(sys.argv[1:]))
    out.flush()
    if not os.path.isfile("NETGD.OGF"):
        out.write(P + "Cannot open /pc/NETGD.OGF\n" + P + "Press START to exit.\n")
        sys.exit(1)
    size = os.path.getsize("NETGD.OGF")
    out.write(P + "NetGD firmware update over the BBA  v0.1\n")
    if os.environ.get("NETGD_FAKE_OGF") == "bad":
        out.write(P + "Drive: not NetGD (a stock GDEMU?): nothing was sent to it\n" + P + "Nothing was written.\n"
                  + P + "Press START to exit.\n")
        sys.exit(1)
    out.write(P + "Drive: NetGD (fake), OGDM 1, features 0x10\n")
    out.write(P + "File /pc/NETGD.OGF: %d bytes, version 1, CRC 00000000\r\n" % size)
    out.write(P + "Writing NETGD.OGF on the card (header last). Do not power off.\n")
    out.write(P + "writing %d / %d\n" % (size // 512 - 1, size // 512 - 1))
    out.write(P + "Written and verified by the drive (%d sectors).\n" % (size // 512))
    out.write(P + "Hold A or START to install now (the drive restarts).\n")
    out.write(P + "applying\n" + P + "Installed: the drive runs the new firmware (%d bytes).\n" % (size - 512))
    out.write(P + "Press START to exit.")       # no newline at the very end: the reader keeps it
    out.flush()
