"""Rough time model of one netgd-recv put into NetGD b4's SD write session over dcload-ip /pc/ (R217).

The constants are the first hardware numbers (R215 T1, 2026-12-04: GDEMU 6.0 b4, 128 GB card, 32 KiB clusters) and
dc-tool-ip's own pacing; they are for planning a run and for comparing with the app's NGD:TIME line, not promises.
Every phase of netgd-recv runs one after the other (no overlap):

  mount   fast mount (FSInfo): a few metadata sectors; full scan (fullscan.req, or no usable FSInfo): every FAT
          sector read twice at the device-1 read rate
  alloc   per file: f_expand writes the FAT chain (both copies) a sector at a time, plus the lazy scan / claims
  src     /pc/ reads: one dcload transfer per read (256 KiB), each with dc-tool-ip's ~25 ms pause without -f
  crc     CRC-32 of the received bytes on the SH-4
  dev     device-1 PIO writes: the card's CMD25 rate (b4 overlaps the host's PIO with the card)
  verify  NetGD's VERIFY (the MCU reads the card and computes the CRC-32)
"""

KIB = 1024
MIB = 1024 * KIB

READ_BYTES = 256 * KIB          # netgd-recv's /pc/ read size in an SD write session
PC_PAUSE_S = 0.025              # dc-tool-ip send_data: PACKET_TIMEOUT / 10 before DONEBIN (none with -f)
PC_ROUNDTRIP_S = 0.002          # the read request, LOADBIN, DONEBIN and RETVAL exchanges
PC_WIRE_BPS = 4.5e6             # 10 x 1440-byte packets, then 1.8 ms (BBA_RX_FIFO_DELAY_*); -f: no pause
PC_WIRE_FAST_BPS = 8.0e6
CRC_BPS = 20e6                  # table CRC-32, one byte per step, SH-4 at 200 MHz (estimate)
CARD_WRITE_BPS = 1.2e6          # b4 CMD25 (R215 T1: wr_kbps 1224)
VERIFY_BPS = 2.2e6              # b4 VERIFY (R215 T1)
DEV1_READ_BPS = 1.65e6          # device-1 READ SECTORS, 256-sector commands (R215 T1: rd_kbps 1650)
META_CMD_S = 0.002              # one single-sector metadata command (read pair or write) incl. the DC side
FIXED_S = 3.0                   # ARM, IDENTIFY, folder, NETGD.MF/.CKP, commit, DISARM, prints


def fat_sectors(card_bytes, cluster):
    return int((card_bytes // cluster + 2) * 4 + 511) // 512


def estimate(total_bytes, nfiles=1, card_bytes=128 * 10 ** 9, cluster=32 * KIB, fast_mount=True, dcload_fast=False):
    """Seconds per phase (dict) for one put of total_bytes in nfiles files, plus 'total' and 'rate' (bytes/s)."""
    t = {}
    fs = fat_sectors(card_bytes, cluster)
    t["mount"] = 0.05 if fast_mount else 2 * fs * 512 / DEV1_READ_BPS
    clusters = total_bytes // cluster + nfiles
    chain = clusters // 128 + nfiles                    # FAT sectors of the new chains
    lazy = 0 if not fast_mount else 2 * 256 * 512 / DEV1_READ_BPS
    t["alloc"] = lazy + chain * (2 * 2 + 2) * META_CMD_S       # f_expand: read pair + 2 FAT copies written; check
    reads = -(-total_bytes // READ_BYTES) + nfiles
    wire = PC_WIRE_FAST_BPS if dcload_fast else PC_WIRE_BPS
    t["src"] = reads * (PC_ROUNDTRIP_S + (0 if dcload_fast else PC_PAUSE_S)) + total_bytes / wire
    t["crc"] = total_bytes / CRC_BPS
    t["dev"] = total_bytes / CARD_WRITE_BPS
    t["verify"] = total_bytes / VERIFY_BPS + nfiles * 0.01
    t["fixed"] = FIXED_S
    t["total"] = sum(t.values())
    t["rate"] = total_bytes / max(t["src"] + t["crc"] + t["dev"], 1e-9)
    return t


def format_estimate(total_bytes, nfiles=1, **kw):
    """Two lines for `prepare`: the fast default, and what fullscan.req / dc-tool-ip -f change."""
    e = estimate(total_bytes, nfiles, **kw)
    full = estimate(total_bytes, nfiles, **dict(kw, fast_mount=False))
    fast = estimate(total_bytes, nfiles, **dict(kw, dcload_fast=True))
    return [
        "estimate   : NetGD b4 over dcload /pc/: about %s (mount %.1f s, alloc %.1f s, write %.0f s at %.2f MiB/s, "
        "verify %.0f s)" % (_dur(e["total"]), e["mount"], e["alloc"], e["src"] + e["crc"] + e["dev"], e["rate"] / MIB,
                            e["verify"]),
        "             (fullscan.req: +%.0f s on a 128 GB card; dc-tool-ip -f: about %s)"
        % (full["mount"] - e["mount"], _dur(fast["total"])),
    ]


def _dur(s):
    s = int(round(s))
    return "%d s" % s if s < 120 else "%d min %02d s" % (s // 60, s % 60)


def time_note(kv):
    """One line from the app's NGD:TIME <num> key=value fields (ms, KiB, KiB/s), for `collect`."""
    def g(k):
        try:
            return int(kv.get(k, 0))
        except ValueError:
            return 0
    parts = ["total %.1f s" % (g("total_ms") / 1000.0)]
    for k, name in (("prep_ms", "prep"), ("alloc_ms", "alloc"), ("open_ms", "open"), ("src_ms", "/pc/"),
                    ("crc_ms", "crc"), ("dev_ms", "card"), ("ckp_ms", "ckp"), ("ui_ms", "ui"), ("verify_ms", "verify"),
                    ("commit_ms", "commit")):
        if g(k):
            parts.append("%s %.1f s" % (name, g(k) / 1000.0))
    rates = []
    if g("src_kibps"):
        rates.append("/pc/ %d KiB/s in %d reads" % (g("src_kibps"), g("src_calls")))
    if g("dev_kibps"):
        rates.append("card %d KiB/s, %d sectors in %d commands" % (g("dev_kibps"), g("dev_sectors"), g("dev_cmds")))
    if g("verify_kibps"):
        rates.append("verify %d KiB/s" % g("verify_kibps"))
    if g("rate_kibps"):
        rates.append("overall %d KiB/s" % g("rate_kibps"))
    return "time: " + ", ".join(parts) + ("; " + ", ".join(rates) if rates else "")
