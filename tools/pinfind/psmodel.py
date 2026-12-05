#!/usr/bin/env python3
"""ps-sweep3 / 4 / 5 host model: build the attempt streams, predict the
drop, compare with a run's log.

    python tools/pinfind/psmodel.py                       # predictions
    python tools/pinfind/psmodel.py --log run.txt         # + the run
    python tools/pinfind/psmodel.py --e0 581 --dump 5     # one attempt's bytes
    python tools/pinfind/psmodel.py --sync --log s3.txt   # sweep 3 under the sync model
    python tools/pinfind/psmodel.py --sweep 4 [--log s4.txt]   # sweep 4 (sync model)
    python tools/pinfind/psmodel.py --sweep 4 --dec            # sweep 4 under the decompressor model
    python tools/pinfind/psmodel.py --sweep 5 [--log s5.txt]   # sweep 5 (decompressor model)
    python tools/pinfind/psmodel.py --sweep 6 [--log s6.txt]   # sweep 6 (frame / CRC model)
    python tools/pinfind/psmodel.py --sweep 7 [--log s7.txt]   # sweep 7 (genuine stream to frame 1268)
    python tools/pinfind/psmodel.py --sweep 8 [--d6] [--log s8.txt]   # sweep 8 (EP2C5 stage-0, gated full load)
    python tools/pinfind/psmodel.py --sweep 9 [--log s9.txt]   # sweep 9 (user mode: candidate-line measurement)
    python tools/pinfind/psmodel.py --sweep 10 [--model] [--log s10.txt]   # sweep 10 (pull-up code: ball per line)
    python tools/pinfind/psmodel.py --sweep 11 [--strict] [--log s11.txt]  # sweep 11 (scan core tests T0..T3)
    python tools/pinfind/psmodel.py --sweep 12 [--strict] [--log s12.txt]  # sweep 12 (Run A: scan2 v0..v2, B4 verdict)
    python tools/pinfind/psmodel.py --b1 [--strict] [--rbf v55s.rbf] [--gdi 01-copy] [--log b1.txt]  # boot phase B1
    python tools/pinfind/psmodel.py --b4 [--strict] [--rbf v55p.rbf] [--gdi NN-copy] [--log b4.txt]  # boot stage B4

Sweep 4 (docs/research/ag16k-ps-plan-sweep4.md): the table is read from
common/psload/src/sweep4.rs (golden file tools/pinfind/tests/sweep4_golden.txt)
and its Cyclone II head from fpga/Quartus/output_files/OpenGDEMU.rbf (--cyc).
The sync model: the FPGA hunts for the sync byte 0x6A on the wire (0 1 0 1 0
1 1 0), clocks a 216-bit header and drops nSTATUS: clk = first sync bit + 217,
for each pattern variant in SYNC_VARIANTS.

Sweep 5 (docs/research/ag16k-ps-plan-sweep5.md): table common/psload/src/
sweep5.rs (golden tools/pinfind/tests/sweep5_golden.txt), Cyclone II head
OpenGDEMU.rbf[0..1024). The decompressor model (dec_predict): three equal
72-bit header copies after the sync byte, then zero-nibble groups (4-bit
mask, 4 literal bits per mask bit 1, 16 output bits each); the drop comes
at the first bit of the 27th mask + 3 ("dec"; "dec-1": + 2). Copies that
differ: the sync model's clk.

Sweep 6 (docs/research/ag16k-ps-plan-sweep6.md): table common/psload/src/
sweep6.rs (an attempt also has its length, `cut`; golden tools/pinfind/
tests/sweep6_golden.txt), Cyclone II head OpenGDEMU.rbf[0..2304). The frame
/ CRC model (crc_predict): the decompressed EP2C5 layout (block 1 at output
bits 288..632 with a CRC-16, 976-bit frames with a CRC-16 from bit 24,688;
CRC-16 0x8005, preset 0x2A7F direct / 0xCCE8 augmented) and where a failed
check drops; next to it sweep 5's 26-group rule (dec) and the same counted
from the first zero mask (dec-z).

Sweep 7 (docs/research/ag16k-ps-plan-sweep7.md): table common/psload/src/
sweep7.rs (Src7::Real = the AG16K control, Src7::Cyc = OpenGDEMU.rbf from
byte 0 with single-bit flips, `cut` up to the end of frame 1268, 74,574
bytes; golden tools/pinfind/tests/sweep7_golden.txt). The frame / CRC model
(crc_predict, with the stretched units and the +2 / +3 drop lag of b1cad3f0)
for the genuine attempts, the 26-group rule (dec) for the controls; the
cut points are checked against the file (cut_points), and a log's
CONFDONE_TRIP line (the firmware's CONF_DONE guard) is reported.

Plan: docs/research/ag16k-ps-plan-sweep3.md section 4. The attempt table is
read from the firmware's own definition (common/psload/src/sweep3.rs,
`ATTEMPTS`), and the build below is checked against the Rust one through
tools/pinfind/tests/sweep3_golden.txt (tests/test_psmodel.py), so the
streams here are the streams the firmware sends.

Views. The firmware streams the .rbf (each byte = the Supra .bin byte with
its bits reversed), bit 0 first. Wire bit k is bit k % 8 of rbf byte k // 8
(= bit 7 - k % 8 of .bin byte k // 8). Byte offsets are the same in both
views; `SetBin` takes a .bin value. --real / --comp take .rbf files
(fpga/pinfind/output/pinfind_ag16k.rbf and ..._compressed.rbf); a .bin is
converted if its name ends in .bin.

Clocks. `clk` in the log is the 1-based DCLK count after which the per-bit
sample first read nSTATUS low. E0 is that count for the control (#0); the
runs so far put it in byte 73, clocks 577..584. Predictions are E0 + d.

Models (computed from each attempt's bits; s = output wire bits, o = for
each output bit the source wire bit it came from, or None if zeroed, set or
inserted; A = inserted bits in front of the source's first byte, the header
start):

  T     not ready at the first DCLK: the error is tied to the content the
        control errs on: drop after the output position of source bit E0-1
        (if that bit was zeroed, at E0 + A); no drop if nothing after A+256
        is 1. A wait at least the FPGA's ready time: no drop.
  Rel   counted from the first nonzero 32-bit word after the header (words
        at A+256+32k): drop at E0 + A + 32k; header all zero: none; marker
        and ID zero, or the word misaligned by inserted bits: '?'.
  Hunt  armed at A, counts zeros; the first 1 after >= N zeros (74 <= N <=
        146) starts a fixed count: drop at E0 + (t_N - t_N(real)).
  Fix   a fixed block A+0x20..A+0x47 from the header is checked at 0x48: drop
        at E0 + A if the block has a 1, else not at E0 + A ('!').
  D2    every DCLK counted twice by the FPGA, as the plan's table defines it:
        T, with every bit inserted by InsertBits before the drop point
        counted twice.

The plan's own table ("spec") is printed next to each model; '*' marks a
computed prediction that does not agree with it (at byte level).
"""
import argparse
import csv
import os
import re
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
TABLE = os.path.join(REPO, "common", "psload", "src", "sweep3.rs")
TABLE4 = os.path.join(REPO, "common", "psload", "src", "sweep4.rs")
TABLE5 = os.path.join(REPO, "common", "psload", "src", "sweep5.rs")
# The Cyclone II stream; sweep 4 copies its head (CYC_LEN bytes). Never
# committed anywhere else: read here, or skipped.
CYC = os.path.join(REPO, "fpga", "Quartus", "output_files", "OpenGDEMU.rbf")
CYC_LEN = 43
CYC_LEN5 = 1024
REAL = os.path.join(REPO, "fpga", "pinfind", "output", "pinfind_ag16k.rbf")
COMP = os.path.join(REPO, "fpga", "pinfind", "output", "pinfind_ag16k_compressed.rbf")

CUT = 1024
CUT_BITS = CUT * 8
E0_NOMINAL = 580          # byte 73 = clocks 577..584
HUNT_N = range(74, 147)
MODELS = ("T", "Rel", "Hunt", "Fix", "D2")

# The plan's table, section 4, verbatim in meaning. Numbers are bytes
# (73 = the control), "+k" is k bits after the control, "!73" not 73,
# "none" no drop, "none?" no drop if the wait is at least the ready time,
# "?" open, "~65" about byte 65 (Hunt with N <= 80), "" not given.
SPEC = {
    0: ["73", "73", "73", "73", "73"],
    1: ["none?", "73", "73", "73", "73"],
    2: ["none?", "73", "73", "73", "73"],
    3: ["none?", "73", "73", "73", "73"],
    4: ["none", "73", "73", "73", "73"],
    5: ["73", "105", "105", "73", "73"],
    6: ["73", "113", "113", "!73", "73"],
    7: ["73", "81", "81", "73", "73"],
    8: ["73", "73", "73", "73", "73"],
    9: ["73", "73", "73", "73", "73"],
    10: ["73", "73", "73", "73", "73"],
    11: ["73", "none", "73", "73", "73"],
    12: ["73", "73", "73", "73", "73"],
    13: ["73", "?", "73", "73", "73"],
    14: ["73", "73", "~65", "73", "73"],
    15: ["969", "969", "969", "969", "969"],
    16: ["969", "969", "969", "969", "969"],
    17: ["73", "73", "73", "73", "73"],
    18: ["+1", "+1", "+1", "+1", "+2"],
    19: ["+5", "!73", "+5", "73", "+10"],
    20: ["", "", "", "", ""],
    21: ["", "", "", "", ""],
    22: ["73", "73", "73", "73", "73"],
}

RC = {0: "drop", 1: "clean", 2: "configured", 3: "no-done", 4: "drop@check", 5: "early", 6: "short",
      7: "decode", 8: "deadline", 9: "confdone-trip"}

# ---- the table, from the Rust source --------------------------------------

ATT_RE = re.compile(
    r"Attempt \{ id: (\d+), src: Src::(\w+), ncfg_low_us: ([\d_]+), post_nstatus_us: ([\d_]+), ops: &\[(.*?)\] \},")
OP_RE = re.compile(r"Op::(\w+)(?: \{ (.*?) \})?")


def num(t):
    t = t.replace("_", "")
    return int(t, 16) if t.lower().startswith("0x") else int(t)


def parse_table(path=TABLE):
    """[{id, src, ncfg, post, ops: [(name, {field: int})]}] in table order."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const ATTEMPTS"):]
    body = body[:body.index("];")]
    out = []
    for m in ATT_RE.finditer(body):
        ops = []
        for om in OP_RE.finditer(m.group(5)):
            fields = {}
            if om.group(2):
                for kv in om.group(2).split(","):
                    k, v = kv.split(":")
                    fields[k.strip()] = num(v.strip())
            ops.append((om.group(1), fields))
        out.append({"id": int(m.group(1)), "src": m.group(2), "ncfg": num(m.group(3)),
                    "post": num(m.group(4)), "ops": ops})
    if [a["id"] for a in out] != list(range(len(out))) or body.count("Attempt {") != len(out):
        raise ValueError(f"{path}: could not read every attempt of ATTEMPTS")
    return out


def describe(a):
    parts = []
    if a["src"] == "Comp":
        parts.append("compressed")
    if (a["ncfg"], a["post"]) != (1000, 50):
        parts.append(f"ncfg {a['ncfg']}us wait {a['post']}us")
    for name, f in a["ops"]:
        if name == "Zero":
            parts.append(f"zero {f['from']:#x}..{f['to']:#x}")
        elif name == "Cut":
            parts.append(f"R[..{f['at']:#x}]+Z")
        elif name == "SetBin":
            parts.append(f"bin[{f['at']:#x}]={f['bin']:#04x}")
        elif name == "InsertBytes":
            parts.append(f"+{f['n']}x{f['fill']:02x}@{f['at']:#x}")
        elif name == "Prefix":
            parts.append(f"{f['n']}x{f['fill']:02x} first")
        elif name == "InsertBits":
            parts.append(f"+{f['n']} zero bit(s)@bit {f['bit']}")
        elif name == "ReverseWords":
            parts.append("bytes reversed per word")
        elif name == "Fill":
            parts.append(f"all {f['fill']:02x}")
        elif name == "SetRbf":
            parts.append(f"rbf[{f['at']:#x}]={f['rbf']:#04x}")
        elif name == "XorRbf":
            parts.append(f"rbf[{f['at']:#x}]^={f['x']:#04x}")
        elif name == "PutCyc":
            parts.append(f"cyc[{f['from']}..{f['from'] + f['n']}]@{f['at']}")
        elif name == "Range":
            parts.append(f"{f['from']}..{f['to']}={f['fill']:02x}")
        elif name == "PutNib":
            parts.append(f"nib(real)@{f['at']}")
        else:
            parts.append(name)
    return ", ".join(parts) or ("real (control)" if a["id"] in (0, 22) else "real")

# ---- building, with where each bit came from ---------------------------------


def to_bits(data):
    return [(data[k >> 3] >> (k & 7)) & 1 for k in range(len(data) * 8)]


def from_bits(bits):
    out = bytearray(len(bits) // 8)
    for k, b in enumerate(bits):
        if b:
            out[k >> 3] |= 1 << (k & 7)
    return bytes(out)


def rev8(b):
    return int(f"{b:08b}"[::-1], 2)


class Stream:
    """1024 bytes as wire bits, each with its origin (source wire bit index,
    or None) and whether InsertBits put it there."""

    def __init__(self, src, cyc=None, real=None):
        self.cyc = cyc
        self.real = real
        self.s = to_bits(src[:CUT])
        self.o = list(range(CUT_BITS))
        self.ib = [False] * CUT_BITS
        self.ins = [False] * CUT_BITS

    def _insert(self, at, vals, from_bits_op=False):
        n = len(vals)
        self.s = (self.s[:at] + vals + self.s[at:])[:CUT_BITS]
        self.o = (self.o[:at] + [None] * n + self.o[at:])[:CUT_BITS]
        self.ib = (self.ib[:at] + [from_bits_op] * n + self.ib[at:])[:CUT_BITS]
        self.ins = (self.ins[:at] + [True] * n + self.ins[at:])[:CUT_BITS]

    def _set_bytes(self, a, b, byte):
        for k in range(a * 8, min(b, CUT) * 8):
            self.s[k] = (byte >> (k & 7)) & 1
            self.o[k] = None

    def apply(self, name, f):
        if name == "Zero":
            self._set_bytes(min(f["from"], CUT), f["to"], 0)
        elif name == "Cut":
            self._set_bytes(min(f["at"], CUT), CUT, 0)
        elif name == "SetBin":
            if f["at"] < CUT:
                self._set_bytes(f["at"], f["at"] + 1, rev8(f["bin"]))
        elif name in ("InsertBytes", "Prefix"):
            at = f.get("at", 0)
            n = min(f["n"], CUT - min(at, CUT))
            self._insert(min(at, CUT) * 8, to_bits(bytes([f["fill"]]) * n))
        elif name == "InsertBits":
            if f["bit"] < CUT_BITS:
                self._insert(f["bit"], [0] * min(f["n"], 7), True)
        elif name == "Fill":
            self._set_bytes(0, CUT, f["fill"])
        elif name == "SetRbf":
            if f["at"] < CUT:
                self._set_bytes(f["at"], f["at"] + 1, f["rbf"])
        elif name == "XorRbf":
            at = f["at"]
            if at < CUT:
                for k in range(8):
                    if (f["x"] >> k) & 1:
                        self.s[at * 8 + k] ^= 1
                        self.o[at * 8 + k] = None
        elif name == "PutCyc":
            if self.cyc is None:
                raise ValueError("PutCyc needs the Cyclone II head (cyc)")
            at, fr = f["at"], f["from"]
            n = max(0, min(f["n"], len(self.cyc) - fr, CUT - at))
            for i in range(n):
                self._set_bytes(at + i, at + i + 1, self.cyc[fr + i])
        elif name == "Range":
            if f["from"] < f["to"]:
                self._set_bytes(min(f["from"], CUT), f["to"], f["fill"])
        elif name == "PutNib":
            if self.real is None:
                raise ValueError("PutNib needs the real stream")
            at = min(f["at"], CUT)
            data = nib_compress(self.real[:CUT], CUT - at)
            for i, byte in enumerate(data):
                self._set_bytes(at + i, at + i + 1, byte)
        elif name == "ReverseWords":
            perm = []
            for w in range(CUT // 4):
                for k in range(4):
                    perm.append(4 * w + 3 - k)
            old = (self.s, self.o, self.ib, self.ins)
            new = ([], [], [], [])
            for byte in perm:
                for b in range(8):
                    for src, dst in zip(old, new):
                        dst.append(src[byte * 8 + b])
            self.s, self.o, self.ib, self.ins = new
        else:
            raise ValueError(name)

    def data(self):
        return from_bits(self.s)


def build(a, real, comp, cyc=None):
    st = Stream(comp if a["src"] == "Comp" else real, cyc, real)
    for name, f in a["ops"]:
        st.apply(name, f)
    return st


def crc32(d):
    import zlib
    return zlib.crc32(bytes(d)) & 0xFFFFFFFF

# ---- models ------------------------------------------------------------------


def anchor(st):
    """Inserted bits before the first bit that is not inserted: where the
    source's byte 0 starts (prefixes and insertions at 0 move it; zeroing,
    setting and reordering bytes do not)."""
    for j, inserted in enumerate(st.ins):
        if not inserted:
            return j
    return CUT_BITS


def any_one(st, a, b):
    return any(st.s[max(a, 0):min(b, CUT_BITS)])


def hunt_trigger(bits, start, n):
    run = 0
    for j in range(start, len(bits)):
        if bits[j]:
            if run >= n:
                return j
            run = 0
        else:
            run += 1
    return None


def predict(a, st, real_st, e0):
    """{model: list of outcomes}; an outcome is a clock (int), 'none', '?',
    ('not', clock) or ('wait', clock) (no drop if the wait is long enough,
    else that clock)."""
    A = anchor(st)
    waits = (a["ncfg"], a["post"]) != (1000, 50)
    out = {}

    # T and D2: tied to the control's content.
    def content_clock(double):
        if not any_one(st, A + 256, CUT_BITS):
            return "none"
        if a["src"] == "Real" and (e0 - 1) in st.o:
            q = st.o.index(e0 - 1)
        else:
            q = e0 - 1 + A
        extra = sum(st.ib[:q + 1]) if double else 0
        return q + 1 + extra
    t = content_clock(False)
    out["T"] = [("wait", t)] if waits else [t]
    out["D2"] = [content_clock(True)]

    # Rel
    if not any_one(st, A, A + 256):
        out["Rel"] = ["none"]
    elif not any_one(st, A, A + 64):
        out["Rel"] = ["?"]
    else:
        r = "none"
        for k in range((CUT_BITS - A - 256) // 32):
            w = A + 256 + 32 * k
            if any_one(st, w, w + 32):
                q = w + st.s[w:w + 32].index(1)
                org = st.o[q]
                if org is not None and (q - A - org) % 32 != 0:
                    r = "?"
                else:
                    r = e0 + A + 32 * k
                break
        out["Rel"] = [r]

    # Hunt: one outcome per distinct trigger shift, over N
    hunt = []
    for n in HUNT_N:
        t_real = hunt_trigger(real_st.s, 0, n)
        t_n = hunt_trigger(st.s, A, n)
        v = "none" if t_n is None or t_real is None else e0 + (t_n - t_real)
        if v not in hunt:
            hunt.append(v)
    out["Hunt"] = hunt

    # Fix
    out["Fix"] = [e0 + A if any_one(st, A + 0x20 * 8, A + 0x48 * 8) else ("not", e0 + A)]
    return out


def hunt_ranges(a, st, real_st, e0):
    """For printing: [(outcome, Nmin, Nmax)]."""
    A = anchor(st)
    res = []
    for n in HUNT_N:
        t_real = hunt_trigger(real_st.s, 0, n)
        t_n = hunt_trigger(st.s, A, n)
        v = "none" if t_n is None or t_real is None else e0 + (t_n - t_real)
        if res and res[-1][0] == v:
            res[-1] = (v, res[-1][1], n)
        else:
            res.append((v, n, n))
    return res


def byte_of(clk):
    return (clk + 7) // 8


def fmt_outcome(v, e0):
    if isinstance(v, int):
        d = v - e0
        return f"{byte_of(v)}({d:+d})" if d else f"{byte_of(v)}"
    if isinstance(v, tuple):
        kind, c = v
        if kind == "not":
            return f"!{byte_of(c)}"
        return f"none?|{byte_of(c)}"
    return v


def spec_ok(spec, outcomes, e0):
    """Does a computed prediction agree with the plan's entry (byte level)?"""
    if spec in ("", "?"):
        return True
    vals = outcomes
    if spec == "none?":
        return all(isinstance(v, tuple) and v[0] == "wait" for v in vals)
    if spec == "none":
        return all(v == "none" or (isinstance(v, tuple) and v[0] == "wait") for v in vals)
    if spec == "!73":
        return all(v == "none" or (isinstance(v, tuple) and v[0] == "not")
                   or (isinstance(v, int) and byte_of(v) != byte_of(e0)) or v == "?" for v in vals)
    if spec.startswith("+"):
        want = e0 + int(spec[1:])
        return all(v == want for v in vals)
    if spec.startswith("~"):
        want = int(spec[1:])
        return any(isinstance(v, int) and abs(byte_of(v) - want) <= 1 for v in vals)
    want = int(spec)
    def ok(v):
        if isinstance(v, tuple):
            v = v[1]
        return isinstance(v, int) and abs((v - e0) - 8 * (want - 73)) < 8
    return all(ok(v) for v in vals)

# ---- sweep 4: the sync model ---------------------------------------------------

# The AG16K hunts bit-serially for the Cyclone sync byte on the wire (rbf
# 0x6A sent bit 0 first = 0 1 0 1 0 1 1 0), then clocks a 216-bit header
# (3 x 72 bits) and drops nSTATUS: logged clk = (wire index of the first
# sync bit) + 217. A variant matches only part of the byte: (name, pattern,
# offset of the pattern in the byte); the anchor is match - offset.
SYNC_BYTE = "01010110"
SYNC_RBF = 0x6A
SYNC_AFTER = 217
SYNC_ALL = [(f"{len(SYNC_BYTE[i:i + n])}:{SYNC_BYTE[i:i + n]}", SYNC_BYTE[i:i + n], i)
            for n in (8, 7, 6) for i in range(0, 9 - n)]
# The variants that fit all 23 attempts of sweep 3 (test_psmodel checks it
# on the real streams): the whole byte, its first 7, its last 7, and the
# middle 6 bits.
SYNC_VARIANTS = [v for v in SYNC_ALL if v[1] in ("01010110", "0101011", "1010110", "101011")]


def sync_anchor(bits, pattern, offset):
    """Wire index of the sync byte's first bit for the first match, or None."""
    pb = [int(c) for c in pattern]
    n = len(pb)
    for j in range(len(bits) - n + 1):
        if bits[j:j + n] == pb:
            return j - offset
    return None


def sync_predict(bits, variants=None):
    """{variant name: drop clk, or 'none'} under the sync model (header
    rejected: the drop comes 217 clocks after the first sync bit; a drop past
    the cut is 'none')."""
    out = {}
    for name, pat, off in variants or SYNC_VARIANTS:
        a = sync_anchor(bits, pat, off)
        out[name] = "none" if a is None or a + SYNC_AFTER > len(bits) else a + SYNC_AFTER
    return out


# The plan's predictions for sweep 4 (docs/research/ag16k-ps-plan-sweep4.md
# section 3), per variant in SYNC_VARIANTS order (8:01010110, 7:0101011,
# 7:1010110, 6:101011), header rejected. psmodel computes them from the
# streams; the test checks that the two agree.
SPEC4 = {
    0: [582, 582, 582, 582],
    1: [582, 582, 582, 582],
    2: ["none", "none", "none", "none"],
    3: [729, 729, 729, 729],
    4: [732, 732, 732, 732],
    5: [729, 729, 729, 729],
    6: ["none", 729, "none", 729],
    7: ["none", "none", 729, 729],
    8: ["none", "none", "none", 729],
    9: [345, 345, 345, 345],
    10: [345, 345, 345, 345],
    11: [345, 345, 345, 345],
    12: [473, 473, 473, 473],
    13: [345, 345, 345, 345],
    14: [803, 692, 620, 620],
    15: [582, 582, 582, 582],
}
# What a header accepted would change (the sync model does not say when the
# drop comes then, only that it is not at the rejected clock).
ACCEPT4 = {
    9: "later/none if the Cyclone II values are accepted",
    10: "if #9 accepted: 345 here = copy 3 is checked",
    11: "if #9 accepted: 345 here = that bit of copy 2 is checked",
    12: "473 = rejected (zero header); later/none = only the sync and the copies count",
    13: "if accepted: the real stream's own sync follows at byte 43 (709 + 217 = 926)",
}


def sync_rows(attempts, real, comp, cyc, log=None, spec=SPEC4):
    rows = []
    for a in attempts:
        st = build(a, real, comp, cyc)
        p = sync_predict(st.s)
        row = {"id": a["id"], "desc": describe(a), "pred": p, "spec": (spec or {}).get(a["id"])}
        if log is not None and a["id"] in log["attempts"]:
            m = measured(log["attempts"][a["id"]])
            row["meas"] = m
            row["match"] = {k: v == m for k, v in p.items()}
        rows.append(row)
    return rows


def main_sync(attempts, real, comp, cyc, log, spec=SPEC4):
    names = [v[0] for v in SYNC_VARIANTS]
    print(f"sync model: drop clk = first sync bit + {SYNC_AFTER}, header rejected; spec|computed, * = differs, = matches the run")
    head = f"{'#':>2} {'attempt':<44}" + "".join(f" {n:>17}" for n in names)
    if log:
        head += "  measured"
    print(head)
    for row in sync_rows(attempts, real, comp, cyc, log, spec):
        cells = []
        for k, n in enumerate(names):
            v = row["pred"][n]
            spec = row["spec"][k] if row["spec"] else None
            flag = "" if spec is None or spec == v else "*"
            if log and "match" in row:
                flag += "=" if row["match"][n] else ""
            cells.append(f" {('-' if spec is None else str(spec)) + '|' + str(v) + flag:>17}")
        line = f"{row['id']:>2} {row['desc'][:44]:<44}" + "".join(cells)
        if log and "meas" in row:
            line += f"  {row['meas']}"
        print(line)
    if spec is SPEC4:
        for i, note in ACCEPT4.items():
            print(f"  #{i}: {note}")
    if log and log["gate"]:
        g = log["gate"]
        print(f"gate: controls agree={g['ctl']} pick={g['pick']} full={g['full']}")
    if log and log["end"]:
        print(f"end: {log['end']}")
    return 0

# ---- sweep 5: header copies + zero-nibble decompressor ------------------------

# Fitted to the sweep-4 run (docs/research/ag16k-ps-runs-20261124.md section
# 11): after the first whole-byte sync match at wire bit S the AG16K reads a
# 216-bit header, three 72-bit copies (each starting with the sync byte).
# Copies that differ: drop at S + 217 (the sync model). Copies that agree:
# the bits from H = S + 216 on go through an Altera-style zero-nibble
# decompressor -- a 4-bit mask (wire order), then 4 literal bits for each
# mask bit 1 (a 0 is the nibble 0000), 16 output bits per group -- and the
# engine errors after DEC_GROUPS groups: drop clk = (wire index of the first
# bit of mask DEC_GROUPS + 1) + lag. "dec" (lag 3) fits sweep 4's #9 (803)
# and #12 (579); "dec-1" (lag 2) fits #13 (514) instead of 515.
HDR_BITS = 216
COPY_BITS = 72
DEC_GROUPS = 26
DEC_VARIANTS = (("dec", 3), ("dec-1", 2))


def nib_compress(src, cap):
    """The zero-nibble compression of psload::sweep5::nib_compress: `src`
    (rbf bytes, wire order) into at most `cap` bytes (00 after the end)."""
    nibs = []
    for g in range(0, len(src), 2):
        lo = src[g]
        hi = src[g + 1] if g + 1 < len(src) else 0
        n = [lo & 15, lo >> 4, hi & 15, hi >> 4]
        nibs.append(sum(1 << j for j in range(4) if n[j]))
        nibs += [x for x in n if x]
        if len(nibs) >= 2 * cap:
            break
    nibs = nibs[:2 * cap]
    out = bytearray(cap)
    for k, v in enumerate(nibs):
        out[k // 2] |= v << (4 * (k % 2))
    return bytes(out)


def dec_trace(bits, groups=DEC_GROUPS):
    """{S, H, ok, masks, out}: the sync match S (or None), the header's end H,
    whether the three copies agree, the wire index of each mask's first bit
    read (up to mask groups + 1, while it is inside `bits`), and the
    decompressed output bits of the whole groups."""
    S = sync_anchor(bits, SYNC_BYTE, 0)
    res = {"S": S, "H": None, "ok": False, "masks": [], "out": []}
    if S is None or S + HDR_BITS > len(bits):
        return res
    c = [bits[S + COPY_BITS * i:S + COPY_BITS * (i + 1)] for i in range(3)]
    res["H"] = S + HDR_BITS
    res["ok"] = c[0] == c[1] == c[2]
    if not res["ok"]:
        return res
    i = res["H"]
    for _ in range(groups + 1):
        if i + 4 > len(bits):
            break
        res["masks"].append(i)
        m = bits[i:i + 4]
        lit = i + 4
        o = []
        for b in m:
            if b:
                o += bits[lit:lit + 4]
                lit += 4
            else:
                o += [0, 0, 0, 0]
        if len(res["masks"]) <= groups and lit <= len(bits):
            res["out"] += o
        i = lit
    return res


def dec_predict(bits, variants=DEC_VARIANTS, groups=DEC_GROUPS):
    """{variant: drop clk or 'none'} under the decompressor model."""
    t = dec_trace(bits, groups)
    out = {}
    for name, lag in variants:
        if t["S"] is None or t["H"] is None:
            v = "none"
        elif not t["ok"]:
            v = t["S"] + SYNC_AFTER
        elif len(t["masks"]) <= groups:
            v = "none"
        else:
            v = t["masks"][groups] + lag
        out[name] = v if v == "none" or v <= len(bits) else "none"
    return out


# Sweep 4's run (sweep4_20261125.log), for the tests:
# what the decompressor model has to reproduce.
RUN4 = {0: 582, 1: 582, 2: "none", 3: 729, 4: 732, 5: 729, 6: "none", 7: "none", 8: "none",
        9: 803, 10: 345, 11: 345, 12: 579, 13: 514, 14: 803, 15: 582}

# RUN4 as a spec table for main_dec (the run, not a prediction).
RUN4_SPEC = {i: [v, v] for i, v in RUN4.items()}

# The predictions for sweep 5 (docs/research/ag16k-ps-plan-sweep5.md section
# 3) per DEC_VARIANTS ("dec", "dec-1"); psmodel computes them from the
# streams and the test checks that the two agree.
SPEC5 = {
    0: [582, 582],
    1: [803, 802],
    2: [515, 514],
    3: [995, 994],
    4: [451, 450],
    5: [555, 554],
    6: [555, 554],
    7: [611, 610],
    8: [595, 594],
    9: [587, 586],
    10: [587, 586],
    11: [595, 594],
    12: [759, 758],
    13: [759, 758],
    14: [759, 758],
    15: [803, 802],
    16: [803, 802],
    17: [583, 582],
    18: [711, 710],
    19: [582, 582],
}
# Where the reviewers' predictors (scratch, 2026-11-25) differ from "dec" or
# say more than it does.
ALT5 = {
    2: "sweep 4 measured 514 here (dec-1); a repeat tells noise from a content-dependent check",
    5: "with #6: the one literal is the first / last of its group; dec says no difference (555 both)",
    7: "an input-count model (104 input bits after the header) would say 579",
    12: "759 = the block is not checked against its content; later/none = Cyclone II data accepted",
    13: "a literal bit of group 3 flipped (wire bit 356): if #12 > 759, drop here = content checked",
    14: "flipped bit at wire 772, after the 26 groups: as #12",
    15: "with #16: the options word not looked at; an uncompressed mode would give H + 416 + 3 = 763",
    17: "later/none = an AGM parser behind the wrapper reads the decompressed stream",
    18: "as #17, behind the zero header",
}


def main_dec(attempts, real, comp, cyc, log, spec=None):
    names = [v[0] for v in DEC_VARIANTS]
    spec = SPEC5 if spec is None else spec
    print(f"decompressor model: header copies agree -> {DEC_GROUPS} groups, drop at the next mask + lag; "
          "spec|computed, * = differs, = matches the run")
    head = f"{'#':>2} {'attempt':<52} {'S':>4} {'H':>4} hdr" + "".join(f" {n:>11}" for n in names)
    if log:
        head += "  measured"
    print(head)
    for a in attempts:
        st = build(a, real, comp, cyc)
        t = dec_trace(st.s)
        p = dec_predict(st.s)
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        cells = []
        for k, n in enumerate(names):
            sp = spec.get(a["id"], [None] * len(names))[k]
            flag = "" if sp is None or sp == p[n] else "*"
            if m is not None and p[n] == m:
                flag += "="
            cells.append(f" {('-' if sp is None else str(sp)) + '|' + str(p[n]) + flag:>11}")
        hdr = "-" if t["H"] is None else ("ok" if t["ok"] else "bad")
        line = (f"{a['id']:>2} {describe(a)[:52]:<52} {str(t['S']):>4} {str(t['H']):>4} {hdr:>3}"
                + "".join(cells))
        if m is not None:
            line += f"  {m}"
        print(line)
    for i, note in (ALT5 if spec is SPEC5 else {}).items():
        print(f"  #{i}: {note}")
    if log and log["gate"]:
        g = log["gate"]
        print(f"gate: controls agree={g['ctl']} pick={g['pick']} full={g['full']}")
    if log and log["end"]:
        print(f"end: {log['end']}")
    return 0

# ---- sweep 6: the frame / CRC model -------------------------------------------
#
# The decompressed Cyclone II (EP2C5) stream, after the 216-bit header and
# the zero-nibble decompressor (dec_trace's groups), output bits:
#   0..288        32 zeros, 256 ones
#   288..632      block 1 (41 data bytes + CRC-16)
#   632..1264     0x80 x 79 (every byte starts with a 1 bit)
#   1264..24688   6 units of 3,904 bits. Each unit is a 976-bit frame (960
#                 data + CRC-16) stretched 4x: every byte of it written 4
#                 times in a row (verified: all four copies are equal, and
#                 taking every 4th byte, from any of the four phases, gives
#                 a frame whose CRC-16 passes)
#   24688..       976-bit frames x 1,271, each ending in a CRC-16
#   last          288 ones
# (the sweep-5 reading "632..24688 carry no CRC" was wrong: sweep 6 #7.) A
# unit starts at the first byte of the run after 632 whose first bit is 0 (a
# flipped 0x80 byte starts one early: #7). The CRC: polynomial 0x8005, the
# first output bit the highest degree, data + CRC leave 0 from the preset
# (direct form 0x2A7F = augmented 0xCCE8).
# A failed check drops nSTATUS at a time set by the failing block's end e
# (output bit): g = the first group starting at or after e, c = the clock
# its last bit arrives (= the mask of the group after it): clk = c + 3 when
# e is a group boundary, c + 2 when it is inside a group (the CRC_LAG pair).
# Fits 942 (x4), 3294 (#7), 16511 (#3), 17887 (#2).

TABLE6 = os.path.join(REPO, "common", "psload", "src", "sweep6.rs")
CYC_LEN6 = 2304
CUT6_MAX = 2304
CRC_POLY = 0x8005
CRC_INIT = 0x2A7F            # direct form; augmented 0xCCE8
CRC_AUG_INIT = 0xCCE8
PREAMBLE = 288
BLOCK1 = (288, 632)
FRAME0 = 24688
FRAME_BITS = 976
N_FRAMES = 1271
UNIT0 = 1264
UNIT_BITS = 3904
N_UNITS = 6
CRC_VARIANTS = ("crc",)
# clk = the mask of the group after the first group at/after the block's end
# + CRC_LAG[end is a group boundary] (sweep 5 #14: mask 41 at wire 940 -> 942).
CRC_LAG = {False: 2, True: 3}

ATT6_RE = re.compile(
    r"Attempt \{ id: (\d+), src: Src::(\w+), ncfg_low_us: ([\d_]+), post_nstatus_us: ([\d_]+), cut: ([\d_]+), ops: &\[(.*?)\] \},")


def parse_table6(path=TABLE6):
    """sweep6.rs's ATTEMPTS: as parse_table, plus 'cut' (bytes sent)."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const ATTEMPTS"):]
    body = body[:body.index("];")]
    out = []
    for m in ATT6_RE.finditer(body):
        ops = []
        for om in OP_RE.finditer(m.group(6)):
            fields = {}
            if om.group(2):
                for kv in om.group(2).split(","):
                    k, v = kv.split(":")
                    fields[k.strip()] = num(v.strip())
            ops.append((om.group(1), fields))
        out.append({"id": int(m.group(1)), "src": m.group(2), "ncfg": num(m.group(3)),
                    "post": num(m.group(4)), "cut": num(m.group(5)), "ops": ops})
    if [a["id"] for a in out] != list(range(len(out))) or body.count("Attempt {") != len(out):
        raise ValueError(f"{path}: could not read every attempt of ATTEMPTS")
    return out


def build6(a, real, comp, cyc):
    """psload::sweep6::build: the attempt's `cut` bytes (rbf view)."""
    buf = bytearray(CUT6_MAX)
    src = comp if a["src"] == "Comp" else real
    buf[:CUT] = src[:CUT]
    for name, f in a["ops"]:
        if name == "Fill":
            buf[:] = bytes([f["fill"]]) * CUT6_MAX
        elif name == "Range":
            lo, hi = min(f["from"], CUT6_MAX), min(f["to"], CUT6_MAX)
            if lo < hi:
                buf[lo:hi] = bytes([f["fill"]]) * (hi - lo)
        elif name == "SetRbf":
            if f["at"] < CUT6_MAX:
                buf[f["at"]] = f["rbf"]
        elif name == "XorRbf":
            if f["at"] < CUT6_MAX:
                buf[f["at"]] ^= f["x"]
        elif name == "PutCyc":
            at, fr = f["at"], f["from"]
            n = max(0, min(f["n"], len(cyc) - fr, CUT6_MAX - at))
            buf[at:at + n] = cyc[fr:fr + n]
        else:
            raise ValueError(name)
    return bytes(buf[:a["cut"]])


def describe6(a):
    parts = []
    for name, f in a["ops"]:
        if name == "PutCyc" and (f["at"], f["from"]) == (0, 0):
            parts.append(f"cyc[..{f['n']}]")
        elif name == "XorRbf":
            parts.append(f"rbf[{f['at']:#x}]^={f['x']:#04x}")
        else:
            parts.append(describe({"src": "Real", "ncfg": 1000, "post": 50, "ops": [(name, f)], "id": -1}))
    if a["cut"] != CUT:
        parts.append(f"cut {a['cut']}")
    return ", ".join(parts) or "real (control)"


def decompress(bits, H):
    """The zero-nibble groups from wire bit H to the end of `bits` (whole
    groups only): (out bits, source wire bit of each out bit or None,
    groups as (mask wire bit, first out bit))."""
    out, src, groups = [], [], []
    i = H
    while i + 4 <= len(bits):
        m = bits[i:i + 4]
        need = 4 + 4 * sum(m)
        if i + need > len(bits):
            break
        groups.append((i, len(out)))
        lit = i + 4
        for b in m:
            if b:
                out += bits[lit:lit + 4]
                src += list(range(lit, lit + 4))
                lit += 4
            else:
                out += [0, 0, 0, 0]
                src += [None] * 4
        i = lit
    return out, src, groups


def crc16(bits, init=CRC_INIT):
    r = init
    for b in bits:
        top = (r >> 15) & 1
        r = (r << 1) & 0xFFFF
        if top ^ b:
            r ^= CRC_POLY
    return r


def crc16_aug(bits, init=CRC_AUG_INIT):
    """The augmented form (bit shifted in at the bottom): 0 over data + CRC."""
    r = init
    for b in bits:
        top = (r >> 15) & 1
        r = ((r << 1) | b) & 0xFFFF
        if top:
            r ^= CRC_POLY
    return r


def blocks(out):
    """(start, end, stride) of the checked blocks (output bits) that lie in
    `out`. stride 4:
    a stretched unit (every 4th byte, from its start, is the frame)."""
    n_out = len(out)
    res = [(BLOCK1[0], BLOCK1[1], 1)] if BLOCK1[1] <= n_out else []
    a = BLOCK1[1]
    while a + 8 <= n_out and out[a] == 1:        # the 0x80 run
        a += 8
    for _ in range(N_UNITS):
        if a + UNIT_BITS > n_out:
            break
        res.append((a, a + UNIT_BITS, 4))
        a += UNIT_BITS
    for k in range(N_FRAMES):
        s0 = FRAME0 + FRAME_BITS * k
        if s0 + FRAME_BITS > n_out:
            break
        res.append((s0, s0 + FRAME_BITS, 1))
    return res


def block_bits(out, a, e, stride):
    if stride == 1:
        return out[a:e]
    bits = []
    for p in range(a, e, 8 * stride):
        bits += out[p:p + 8]
    return bits


def crc_trace(bits):
    """{H, ok, fail: (start, end) of the first block whose check fails, or
    None, out, src, groups}; ok False: the header copies differ / no sync."""
    t = dec_trace(bits, groups=0)
    res = {"H": t["H"], "ok": t["ok"], "fail": None, "out": [], "src": [], "groups": []}
    if not t["ok"]:
        return res
    out, src, groups = decompress(bits, t["H"])
    res.update(out=out, src=src, groups=groups)
    for a, e, st in blocks(out):
        if crc16(block_bits(out, a, e, st)) != 0:
            res["fail"] = (a, e)
            break
    return res


def crc_predict(bits):
    """{crc: drop clk or 'none'} under the frame / CRC model."""
    t = crc_trace(bits)
    if not t["ok"] or t["fail"] is None:
        return {v: "none" for v in CRC_VARIANTS}
    e = t["fail"][1]
    starts = [o for _, o in t["groups"]]
    g_last = max(k for k, o in enumerate(starts) if o <= e - 1)
    g = g_last + 2           # the mask after the first group starting >= e
    if g >= len(starts):
        return {"crc": "none"}
    clk = t["groups"][g][0] + CRC_LAG[starts[g_last + 1] == e]
    return {"crc": clk if clk <= len(bits) else "none"}


def decz_predict(bits, groups=DEC_GROUPS, lag=3):
    """"dec-z": sweep 5's rule with the 26 groups counted from the first
    group whose mask is 0000 (fits sweep 5 #7, 619): drop at that group +
    26's mask + 3, or 'none'."""
    t = dec_trace(bits, groups=0)
    if t["S"] is None or t["H"] is None:
        return "none"
    if not t["ok"]:
        return t["S"] + SYNC_AFTER
    _, _, gs = decompress(bits, t["H"])
    z = next((k for k, (w, _) in enumerate(gs) if bits[w:w + 4] == [0, 0, 0, 0]), None)
    if z is None or z + groups >= len(gs) or gs[z + groups][0] + lag > len(bits):
        return "none"
    return gs[z + groups][0] + lag


def predict6(bits):
    """All sweep-6 columns: crc, crc+1 (the frame / CRC model), dec (sweep
    5's 26 groups), dec-z (26 groups from the first zero mask)."""
    p = crc_predict(bits)
    p["dec"] = dec_predict(bits)["dec"]
    p["dec-z"] = decz_predict(bits)
    return p


PRED6_COLS = ("crc", "dec", "dec-z")

# Sweep 5's run (sweep5_20261125.log), for the tests and the dec-z column.
RUN5 = {0: 582, 1: 803, 2: 514, 3: "none", 4: 451, 5: "none", 6: "none", 7: 619, 8: 583, 9: 586,
        10: 587, 11: 595, 12: "none", 13: "none", 14: 942, 15: 803, 16: "none", 17: 631, 18: 759,
        19: 582}

# The predictions for sweep 6 (docs/research/ag16k-ps-plan-sweep6.md section
# 3) per PRED6_COLS; psmodel computes them and the test checks the two agree.
# The frame / CRC columns are the model for the genuine head (#1..#7, #15);
# dec / dec-z for the synthetic streams (#8..#14, #16..#19) and the controls.
SPEC6 = {
    0: ["none", 582, 582],
    1: ["none", 759, 759],
    2: [17887, 759, 759],
    3: [16511, 759, 759],
    4: [942, 759, 759],
    5: [942, 759, 759],
    6: [942, 759, 759],
    7: [3294, 759, 759],
    8: [910, 611, 611],
    9: [510, 451, 451],
    10: [654, 595, 599],
    11: [642, 583, 587],
    12: [642, 583, 587],
    13: [702, 643, 659],
    14: [734, 675, 699],
    15: ["none", 759, 759],
    16: [1102, 803, 803],
    17: [1102, 803, 803],
    18: [670, 611, 619],
    19: [646, 587, 591],
    20: ["none", 582, 582],
}
# The reviewers' own numbers (scratch, 2026-11-26) where they differ from
# the columns, and what each outcome says.
ALT6 = {
    1: "a drop before 18,432 = something other than the CRC frames is checked",
    2: "frame 30 (the first CRC frame with data; 25..29 are all zero): measured 17887 (= frame end; crc lag +3 at a group boundary)",
    3: "frame 25's CRC field: measured 16511 (the old lag +2 gave 16510)",
    4: "output bit 288 is a zero nibble: the flip is at 304, the first literal of block 1",
    6: "with #7: the drop stays at 942 for any flip inside block 1",
    7: "632..24688 is not CRC-free: a flipped 0x80 byte starts a stretched unit early, its CRC fails at 888 + 3904; measured 3294",
    8: "Fable: 795 or 835 (two counting rules)",
    9: "Fable: 811 or 771",
    10: "Opus (dec): 595",
    11: "Opus (dec): 583; with #12: does the literal's value matter (sweep 5 #8 0F: 583, dec 595)",
    13: "dec 643 vs dec-z 659",
    14: "dec 675 vs dec-z 699",
    15: "options bit 0: none = ignored; an uncompressed read would fail block 1 near wire 976 + ~24",
    16: "sweep 5 #16 (all four option bytes ff) gave none: 803 here = byte 4 is not it",
    17: "803 here = byte 3 is not it (sweep 5 #1 with 7f: 803)",
    18: "repeat of sweep 5 #7 (619)",
    19: "repeat of sweep 5 #9 (586)",
}


def main_dec6(attempts, real, comp, cyc, log):
    print("sweep 6: frame / CRC model (crc) and the 26-group rules (dec, dec-z); "
          "spec|computed, * = differs, = matches the run")
    head = f"{'#':>2} {'attempt':<46} {'cut':>4}" + "".join(f" {n:>13}" for n in PRED6_COLS)
    if log:
        head += "  measured"
    print(head)
    for a in attempts:
        bits = to_bits(build6(a, real, comp, cyc))
        p = predict6(bits)
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        cells = []
        for k, n in enumerate(PRED6_COLS):
            sp = SPEC6.get(a["id"], [None] * len(PRED6_COLS))[k]
            flag = "" if sp is None or sp == p[n] else "*"
            if m is not None and p[n] == m:
                flag += "="
            cells.append(f" {('-' if sp is None else str(sp)) + '|' + str(p[n]) + flag:>13}")
        line = f"{a['id']:>2} {describe6(a)[:46]:<46} {a['cut']:>4}" + "".join(cells)
        if m is not None:
            line += f"  {m}"
        print(line)
    for i, note in ALT6.items():
        print(f"  #{i}: {note}")
    if log and log["gate"]:
        g = log["gate"]
        print(f"gate: controls agree={g['ctl']} pick={g['pick']} full={g['full']}")
    if log and log["end"]:
        print(f"end: {log['end']}")
    return 0


# ---- sweep 7: the genuine stream to the end of frame 1268 -------------------

TABLE7 = os.path.join(REPO, "common", "psload", "src", "sweep7.rs")
CYC_FILE_LEN = 74_685
CYC_FILE_CKSUM = 468_522_095
FRAME1268_END = 74_574           # bytes: all groups of frames 0..1268
FRAME1269_END = 74_607
FF_TAIL = 74_640                 # the trailing ff x 45 (output 1 x 288)
CYC_LEN7 = FRAME1268_END         # the embedded prefix = the longest attempt
# Bit time the plan's timing uses (sweep 6: 2.93 us over whole bytes).
NS_PER_BIT7 = 2_930

ATT7_RE = re.compile(
    r"Attempt \{ id: (\d+), src: Src7::(\w+), ncfg_low_us: ([\d_]+), post_nstatus_us: ([\d_]+), "
    r"cut: ([\d_]+), flips: &\[(.*?)\] \},")
FLIP_RE = re.compile(r"Flip \{ at: (\w+), x: (\w+) \}")


def parse_table7(path=TABLE7):
    """sweep7.rs's ATTEMPTS: id, src ('Real' / 'Cyc'), ncfg, post, cut,
    flips [(at, x)]."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const ATTEMPTS"):]
    body = body[:body.index("];")]
    out = []
    for m in ATT7_RE.finditer(body):
        flips = [(num(a), num(x)) for a, x in FLIP_RE.findall(m.group(6))]
        out.append({"id": int(m.group(1)), "src": m.group(2), "ncfg": num(m.group(3)),
                    "post": num(m.group(4)), "cut": num(m.group(5)), "flips": flips})
    if [a["id"] for a in out] != list(range(len(out))) or body.count("Attempt {") != len(out):
        raise ValueError(f"{path}: could not read every attempt of ATTEMPTS")
    return out


def build7(a, real, cyc):
    """psload::sweep7::sent: the attempt's `cut` bytes (rbf view)."""
    if a["src"] == "Real":
        return bytes(real[:CUT])
    d = bytearray(cyc[:a["cut"]])
    if len(d) != a["cut"]:
        raise ValueError(f"#{a['id']}: the Cyclone II source is shorter than {a['cut']} bytes")
    for at, x in a["flips"]:
        d[at] ^= x
    return bytes(d)


def describe7(a):
    if a["src"] == "Real":
        return "AG16K stage-0 1024 B (control)"
    s = f"genuine {a['cut']:,} B"
    for at, x in a["flips"]:
        s += f", rbf[{at:#x}]^={x:#04x}"
    return s


def posix_cksum(data):
    """POSIX cksum (build.rs posix_cksum)."""
    def step(c, b):
        c ^= b << 24
        for _ in range(8):
            c = ((c << 1) ^ 0x04C11DB7) if c & 0x80000000 else (c << 1)
            c &= 0xFFFFFFFF
        return c
    crc = 0
    for b in data:
        crc = step(crc, b)
    n = len(data)
    while n:
        crc = step(crc, n & 0xFF)
        n >>= 8
    return ~crc & 0xFFFFFFFF


def cut_points(d):
    """{frame k: bytes that hold every group up to frame k's end} for the
    last frames, and 'ff': where the trailing ff run starts, from the whole
    file `d`."""
    import bisect
    t = crc_trace(to_bits(d))
    gs = t["groups"]
    starts = [o for _, o in gs]
    res = {}
    for k in (1267, 1268, 1269, 1270):
        e = FRAME0 + FRAME_BITS * (k + 1)
        g = bisect.bisect_right(starts, e - 1) - 1
        res[k] = (gs[g + 1][0] + 7) // 8
    i = len(d)
    while i > 0 and d[i - 1] == 0xFF:
        i -= 1
    res["ff"] = i
    return res


def flip_info(cyc, at, x):
    """(wire bit, output bit or None if not a literal, block name) of the
    single bit `x` of rbf byte `at` of the Cyclone II stream `cyc`."""
    w = at * 8 + (x.bit_length() - 1)
    t = crc_trace(to_bits(cyc))
    o = next((k for k, s in enumerate(t["src"]) if s == w), None)
    if o is None:
        return w, None, "not a literal"
    if o >= FRAME0:
        blk = f"frame {(o - FRAME0) // FRAME_BITS}"
    elif o >= UNIT0:
        blk = f"unit {(o - UNIT0) // UNIT_BITS}"
    elif o >= BLOCK1[1]:
        blk = "0x80 run"
    else:
        blk = "block 1 / preamble"
    return w, o, blk


def predict7(bits):
    """{crc, dec} for one attempt's wire bits."""
    return {"crc": crc_predict(bits)["crc"], "dec": dec_predict(bits)["dec"]}


PRED7_COLS = ("crc", "dec")
# Which column is the model for each attempt kind.
MODEL7 = {"Cyc": "crc", "Real": "dec"}

# The predictions for sweep 7 (docs/research/ag16k-ps-plan-sweep7.md
# section 3) per PRED7_COLS; psmodel computes them and the test checks the
# two agree. crc is the model for the genuine attempts, dec for the controls
# (the other column is for reference: sweep 6 #1 had dec 759 and no drop).
SPEC7 = {
    0: ["none", 582],
    1: ["none", 759],
    2: [573703, 759],
    3: [291439, 759],
    4: [3214, 759],
    5: [3483, 759],
    6: ["none", 582],
}
ALT7 = {
    1: "a drop before 596,592 = a frame (or check) the chip does not take like an EP2C5 (the clock gives the place); "
       "CONF_DONE must stay low (the guard ends the run if PB1 reads high)",
    2: "frame 1200's data (output 1,196,001); the frame ends at 1,196,864 on a group boundary: lag +3 (Fable 573703, the same)",
    3: "frame 636 (output 645,446); ends at 646,400 on a group boundary: +3 (Fable 291439, the same)",
    4: "the 0x80 run (output 696): the unit starts at 696, its CRC fails at 4,600, inside a group: +2 (Fable 3214, the same)",
    5: "stretched unit 0, copy 0 (output 1,873), unit end 5,168 on a boundary: +3; 3483 = the chip checks copy 0, none = another copy (Fable 3483)",
}


def main_dec7(attempts, real, cyc, log):
    print("sweep 7: frame / CRC model (crc) for the genuine stream, 26-group rule (dec) for the controls; "
          "spec|computed, * = differs, = matches the run, [ ] = the model for that attempt")
    total = 0
    head = f"{'#':>2} {'attempt':<40} {'cut':>6} {'ms':>5}" + "".join(f" {n:>15}" for n in PRED7_COLS)
    if log:
        head += "  measured"
    print(head)
    for a in attempts:
        p = predict7(to_bits(build7(a, real, cyc)))
        ms = a["cut"] * 8 * NS_PER_BIT7 // 1_000_000
        total += ms
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        cells = []
        for k, n in enumerate(PRED7_COLS):
            sp = SPEC7.get(a["id"], [None] * len(PRED7_COLS))[k]
            flag = "" if sp is None or sp == p[n] else "*"
            if m is not None and p[n] == m:
                flag += "="
            v = ('-' if sp is None else str(sp)) + '|' + str(p[n]) + flag
            if MODEL7[a["src"]] == n:
                v = f"[{v}]"
            cells.append(f" {v:>15}")
        line = f"{a['id']:>2} {describe7(a)[:40]:<40} {a['cut']:>6} {ms:>5}" + "".join(cells)
        if m is not None:
            run = log["attempts"][a["id"]]
            ns = run["us"] * 1000 // run["clk"] if run["clk"] else 0
            line += f"  {m} clk={run['clk']} pb1={run['pb1']} ns/bit={ns}"
        print(line)
    print(f"streaming ~{total} ms at {NS_PER_BIT7} ns/bit (load limit 30,000 ms)")
    for i, note in ALT7.items():
        print(f"  #{i}: {note}")
    if log:
        if log.get("cdtrip"):
            c = log["cdtrip"]
            print(f"CONFDONE_TRIP at clk {c['clk']} in #{c['a']} (per-DCLK sample={c['bit']}): "
                  "CONF_DONE rose; the firmware ended the run")
        if log["gate"]:
            g = log["gate"]
            print(f"gate: controls agree={g['ctl']} pick={g['pick']} full={g['full']}")
        if log["end"]:
            print(f"end: {log['end']}")
    return 0


# ---- sweep 8: the EP2C5 stage-0 stream, cut and (gated) whole -------------
#
# stage0.rbf: a do-nothing, all-input design for the EP2C5F256C8, built in
# CI on another branch (never in this repository). The same frame layout as
# OpenGDEMU.rbf (block 1, the 0x80 run, 6 stretched units, 1,271 frames:
# 1,278 CRC blocks, all passing); only the header's option byte differs
# (DE here, D6 in OpenGDEMU.rbf). The cut attempts end at frame 1268's end;
# the full load (firmware, gated) sends it all.

TABLE8 = os.path.join(REPO, "common", "psload", "src", "sweep8.rs")
# Default: the CI artefact in the sibling worktree. Never the older file of
# the same name in out-ci/stage0-ep2c5-rbf (48,363 bytes, sha256 9bbdb274...):
# load_stg refuses anything but the one below.
STG = os.environ.get("NETGD_STAGE0_EP2C5_RBF") or os.path.abspath(
    os.path.join(REPO, "..", "OpenGDEmu-ep2c5", "out-ci", "run3", "stage0-ep2c5-rbf", "stage0.rbf"))
STG_FILE_LEN = 48_342
STG_FILE_SHA256 = "ad0325fa25c1c040bb5f464e5d42aebbc2983cdd4f711988bf72077ec461c775"
STG_FILE_CKSUM = 1_021_383_474
STG_FRAME1268_END = 48_230
STG_FRAME1269_END = 48_263
STG_FF_TAIL = 48_295
HDR_OPT_AT = (0x11, 0x1A, 0x23)
HDR_OPT_FILE, HDR_OPT_V55 = 0xDE, 0xD6
FULL_PAD_CAP = 64
NS_PER_BIT8 = NS_PER_BIT7

ATT8_RE = re.compile(
    r"Attempt \{ id: (\d+), src: Src8::(\w+), ncfg_low_us: ([\d_]+), post_nstatus_us: ([\d_]+), "
    r"cut: ([\d_]+), flips: &\[(.*?)\], expect: (None|Some\(([\d_]+)\)) \},")
MODEL8 = {"Stg": "crc", "Real": "dec"}
FR = {1: "conf-done", 2: "drop", 3: "no-done", 4: "decode", 5: "short", 6: "rearm", 7: "tripped",
      8: "done-at-start", 10: "guard"}
ALT8 = {
    1: "the stage-0 stream to 2304 bytes (frames 0..32 as sweep 6 #1 with OpenGDEMU.rbf): no drop",
    2: "frame 9's data (0x603 bit 0, output 33,500): drop at 12707; the frame ends on a group boundary (+3)",
    3: "frames 0..1268 whole: no drop, CONF_DONE low (the guard ends the run if PB1 reads high)",
    4: "frame 621 (0x5e5e bit 0, output 630,836): 193535; ends on a group boundary (+3)",
    5: "frame 1265 (0xbbd5 bit 0, output 1,259,376): 385067; ends on a group boundary (+3)",
}


def parse_table8(path=TABLE8):
    """sweep8.rs's ATTEMPTS: id, src ('Real' / 'Stg'), ncfg, post, cut,
    flips [(at, x)], expect (clk or 'none')."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const ATTEMPTS"):]
    body = body[:body.index("];")]
    out = []
    for m in ATT8_RE.finditer(body):
        flips = [(num(a), num(x)) for a, x in FLIP_RE.findall(m.group(6))]
        out.append({"id": int(m.group(1)), "src": m.group(2), "ncfg": num(m.group(3)),
                    "post": num(m.group(4)), "cut": num(m.group(5)), "flips": flips,
                    "expect": "none" if m.group(7) == "None" else num(m.group(8))})
    if [a["id"] for a in out] != list(range(len(out))) or body.count("Attempt {") != len(out):
        raise ValueError(f"{path}: could not read every attempt of ATTEMPTS")
    return out


def sha256(data):
    import hashlib
    return hashlib.sha256(data).hexdigest()


def load_stg(path=STG):
    """stage0.rbf, whole; refuses any other file (length, sha256, cksum)."""
    with open(path, "rb") as f:
        d = f.read()
    if len(d) != STG_FILE_LEN or sha256(d) != STG_FILE_SHA256 or posix_cksum(d) != STG_FILE_CKSUM:
        raise ValueError(f"{path}: not the stage0.rbf of the sweep-8 table "
                         f"(len {len(d)}, sha256 {sha256(d)[:16]}...)")
    return d


def d6_patch(d):
    """The ps-sweep8-d6 header patch: DE -> D6 at 0x11, 0x1a, 0x23."""
    d = bytearray(d)
    for at in HDR_OPT_AT:
        if at < len(d):
            if d[at] != HDR_OPT_FILE:
                raise ValueError(f"byte {at:#x} is {d[at]:#04x}, not DE")
            d[at] = HDR_OPT_V55
    return bytes(d)


def build8(a, real, stg, d6=False):
    """psload::sweep8::sent: the attempt's `cut` bytes (rbf view)."""
    if a["src"] == "Real":
        return bytes(real[:CUT])
    d = bytearray(stg[:a["cut"]])
    if len(d) != a["cut"]:
        raise ValueError(f"#{a['id']}: the stage-0 source is shorter than {a['cut']} bytes")
    for at, x in a["flips"]:
        d[at] ^= x
    return d6_patch(d) if d6 else bytes(d)


def describe8(a):
    if a["src"] == "Real":
        return "AG16K stage-0 1024 B (control)"
    s = f"stage0 {a['cut']:,} B"
    for at, x in a["flips"]:
        s += f", rbf[{at:#x}]^={x:#04x}"
    return s


def gate8(attempts, runs):
    """psload::sweep8::gate on a log: the fail mask (bit i = attempt i off)."""
    fail = 0
    for a in attempts:
        r = runs.get(a["id"])
        if a["expect"] == "none":
            ok = r is not None and r["r"] == 1 and r["pb2"] and r["clk"] == a["cut"] * 8
        else:
            ok = r is not None and r["r"] == 0 and r["clk"] == a["expect"]
        if not ok:
            fail |= 1 << a["id"]
    return fail


def main_dec8(attempts, real, stg, log, d6=False):
    print("sweep 8: frame / CRC model (crc) for the EP2C5 stage-0 stream, 26-group rule (dec) for the controls; "
          "table|computed, * = differs, = matches the run, [ ] = the model for that attempt"
          + (" (d6: header DE -> D6)" if d6 else ""))
    total = 0
    head = f"{'#':>2} {'attempt':<40} {'cut':>6} {'ms':>5}" + "".join(f" {n:>15}" for n in PRED7_COLS)
    if log:
        head += "  measured"
    print(head)
    for a in attempts:
        p = predict7(to_bits(build8(a, real, stg, d6)))
        ms = a["cut"] * 8 * NS_PER_BIT8 // 1_000_000
        total += ms
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        cells = []
        for n in PRED7_COLS:
            v = str(p[n])
            if MODEL8[a["src"]] == n:
                v = f"[{a['expect']}|{p[n]}{'' if a['expect'] == p[n] else '*'}{'=' if m == p[n] else ''}]"
            cells.append(f" {v:>15}")
        line = f"{a['id']:>2} {describe8(a)[:40]:<40} {a['cut']:>6} {ms:>5}" + "".join(cells)
        if m is not None:
            run = log["attempts"][a["id"]]
            ns = run["us"] * 1000 // run["clk"] if run["clk"] else 0
            line += f"  {m} clk={run['clk']} pb1={run['pb1']} ns/bit={ns}"
        print(line)
    for a in attempts:
        for at, x in a["flips"]:
            w, o, blk = flip_info(stg, at, x)
            print(f"  #{a['id']}: rbf[{at:#x}] bit {x.bit_length() - 1}: wire {w}, output {o}, {blk}")
    full = d6_patch(stg) if d6 else stg
    t = crc_trace(to_bits(full))
    nb = len(blocks(t["out"]))
    ms_full = (len(full) * 8 + FULL_PAD_CAP) * NS_PER_BIT8 // 1_000_000
    print(f"full load: {len(full):,} B = {len(full) * 8:,} clocks (+ <= {FULL_PAD_CAP} DATA=1), ~{ms_full} ms, "
          f"{nb} CRC blocks, first failing: {t['fail']} (model: none; CONF_DONE is outside the model)")
    print(f"streaming ~{total + ms_full} ms at {NS_PER_BIT8} ns/bit, + 1 s hold (load limit 30,000 ms)")
    for i, note in ALT8.items():
        print(f"  #{i}: {note}")
    if log:
        if log.get("cdtrip"):
            c = log["cdtrip"]
            print(f"CONFDONE_TRIP at clk {c['clk']} in #{c['a']} (per-DCLK sample={c['bit']}): "
                  "CONF_DONE rose in a cut attempt; the firmware ended the run")
        if log["gate"]:
            g = log["gate"]
            print(f"gate (firmware): controls agree={g['ctl']} pick={g['pick']} full={g['full']} "
                  f"fail={g.get('fail')}; recomputed from the attempt lines: fail={gate8(attempts, log['attempts'])}")
        for miss in log.get("miss", []):
            print(f"  gate miss: {miss}")
        if log.get("full"):
            f = log["full"]
            print(f"full load: r={f['r']} ({FR.get(f['r'], f['r'])}) clk={f['clk']} bytes={f['bytes']} pad={f['pad']} "
                  f"stop={f['stop']} tripped={f['tripped']} ms={f['ms']} hold={f['hold']} post={f['post']} "
                  f"(lines: bit 0 nSTATUS, bit 1 CONF_DONE)")
        if log.get("done"):
            print(f"CONF_DONE high at clk {log['done']['clk']} (data clocks {len(stg) * 8})")
        if log.get("skip"):
            print(f"full load skipped: {log['skip']}")
        if log["end"]:
            print(f"end: {log['end']}")
    return 0


# ---- sweep 9 --------------------------------------------------------------------
#
# Sweep 9 (docs/research/ag16k-ps-plan-sweep9.md, Fable's "Run 1"): the gate
# is sweep 8's #0 and #2 (common/psload/src/sweep9.rs ATTEMPTS, the same
# table format), then one phased full load of stage0.rbf with measurement M
# on the 33 candidate MCU lines (sweep9.rs CANDIDATES): pull-up off,
# open-drain low ~1.5 us, released, read at CP_NS9; phases M_U (nCONFIG
# low), M_C0 (at CONF_DONE), M_C1 (after the rest of the file), M_C2 (after
# 512 DATA = 1 clocks), M_U2 (nCONFIG low again).

TABLE9 = os.path.join(REPO, "common", "psload", "src", "sweep9.rs")
PIN9_RE = re.compile(r"pin\(([ABC]), (\d+)\), // (\S+)")
PH9 = ("U", "C0", "C1", "C2", "U2")
PH9_U, PH9_C = (0, 4), (1, 2, 3)
CP_NS9 = (200, 1_000, 5_000, 20_000, 100_000, 1_000_000)
# fast: high by the 20 us read; held: still low at the 1 ms read.
FAST_CP9, HELD_CP9 = 3, 5
MF9 = {"collision": 1, "skip_coll": 2, "skip_state": 4, "pre_high": 8, "skip_trip": 16, "restore_bad": 32,
       "watch_cap": 64, "systick": 128}
MF9_NOT_DRIVEN = MF9["collision"] | MF9["skip_coll"] | MF9["skip_state"] | MF9["skip_trip"]
RS9 = {0: "not-run", 1: "ok", 2: "nstatus-low", 3: "refused", 4: "decode", 5: "short", 6: "hold-cap", 7: "tripped"}
INIT9 = {"C0": "user mode at CONF_DONE: no initialisation clocks needed",
         "C1": "user mode after the file's last clocks (the rest of the ff tail)",
         "C2": f"user mode only after up to 512 extra DATA=1 clocks (initialisation clocks)"}
CLASSES9 = ("fpga-io+usermode", "no-usermode", "not-fpga-or-clock", "collision", "not-measured")
# sweep9b: tb= of a phase line (sweep9.rs TB_*): the DWT cycle counter, SysTick, none.
TB9 = {0: "dwt", 1: "systick", 2: "none"}
PRED9 = (
    "FPGA user I/O (weak pull-up while unconfigured / configuring): high within us in M_U and M_U2 "
    "(the 20 us read high).",
    "If the stage-0 (all inputs, no pull-up) entered user mode: low for >= 1 ms (the 1000 us read low) in "
    "M_C0/M_C1/M_C2 from the phase on which it entered; the first such phase is the init style.",
    "Lines with no FPGA pull-up (not on an FPGA I/O, or a dedicated clock input): slow in every phase "
    "(low at 20 us in M_U too).",
    "A high read while the MCU pulls low is a collision: something drives the line; it is released at once "
    "and skipped for the rest of the run.",
)


def parse_pins9(path=TABLE9):
    """sweep9.rs CANDIDATES: [(code, 'PB9', 'D0')], in table order."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const CANDIDATES"):]
    body = body[:body.index("];")]
    out = []
    for port, bit, nm in PIN9_RE.findall(body):
        code = "ABC".index(port) * 32 + int(bit)
        out.append((code, f"P{port}{int(bit)}", nm))
    if len(out) != 33 or body.count("pin(") != len(out):
        raise ValueError(f"{path}: could not read every line of CANDIDATES")
    return out


def gate9(attempts, runs):
    """psload::sweep9::gate on a log (both attempts drop exactly at expect)."""
    fail = 0
    for a in attempts:
        r = runs.get(a["id"])
        if not (r is not None and r["r"] == 0 and r["clk"] == a["expect"]):
            fail |= 1 << a["id"]
    return fail


def ints(s):
    return [int(v, 0) for v in re.split(r"[,\s]+", s.strip()) if v]


PINS9_LOG_RE = re.compile(r"PF s9 pins n=(\d+) p=\[(.*?)\] touch=\[(.*?)\]")
FULL9_RE = re.compile(
    r"PF s9 full r=(\d+) clk=(\d+) bytes=(\d+) pad=(\d+) stop=(\d+) rest=(\d+) rc=(\d+) extra=(\d+) xc=(\d+) "
    r"hold_us=(\d+) tripped=(\w+) htrip=(\w+) ms=(\d+) ran=(\d+) lines=\[(.*?)\] at=\[(.*?)\] post=\[(.*?)\]")
PH9_LOG_RE = re.compile(r"PF s9 ph=(\d+) pdsr=\[(.*?)\] us=(\d+) n=(\d+) late=(\d+) drive=(\d+) dead=(\w+)"
                        r"(?: tb=(\d+))?")
MCFG9_RE = re.compile(r"PF s9 mcfg mhz=(\d+)")
TB9_RE = re.compile(r"PF tb at=(\d+) demcr=0x([0-9a-fA-F]+) ctrl=0x([0-9a-fA-F]+) lsr=0x([0-9a-fA-F]+) d=(\d+) "
                    r"ok=(\w+) syst=(\w+)")
M9_RE = re.compile(r"PF s9 m ph=(\d+) i=(\d+) f=(\d+) lv=(\d+) up=(\d+)")
SKIP9_RE = re.compile(r"PF s9 full skipped: (.*)")
MISS9_RE = re.compile(r"PF s9 gate miss (.*)")
COLL9_RE = re.compile(r"PF s9 collisions")


def parse_log9(text):
    """parse_log plus the sweep-9 lines."""
    out = parse_log(text)
    out.update({"pins": None, "full9": None, "ph": {}, "m": {}, "skip9": None, "miss9": [], "dup": [],
                "mcfg": None, "tb": {}})
    for line in text.splitlines():
        m = M9_RE.search(line)
        if m:
            ph, i, f, lv, up = (int(v) for v in m.groups())
            if (ph, i) in out["m"]:
                out["dup"].append((ph, i))
            out["m"][(ph, i)] = {"f": f, "lv": lv, "up": up}
            continue
        m = PH9_LOG_RE.search(line)
        if m:
            g = m.groups()
            out["ph"][int(g[0])] = {"pdsr": ints(g[1]), "us": int(g[2]), "n": int(g[3]), "late": int(g[4]),
                                    "drive": int(g[5]), "dead": g[6] == "true",
                                    "tb": int(g[7]) if g[7] is not None else None}
            continue
        m = MCFG9_RE.search(line)
        if m:
            out["mcfg"] = {"mhz": int(m.group(1))}
            continue
        m = TB9_RE.search(line)
        if m:
            g = m.groups()
            out["tb"][int(g[0])] = {"demcr": int(g[1], 16), "ctrl": int(g[2], 16), "lsr": int(g[3], 16),
                                    "d": int(g[4]), "ok": g[5] == "true", "syst": g[6] == "true"}
            continue
        m = FULL9_RE.search(line)
        if m:
            g = m.groups()
            out["full9"] = {"r": int(g[0]), "clk": int(g[1]), "bytes": int(g[2]), "pad": int(g[3]),
                            "stop": int(g[4]), "rest": int(g[5]), "rc": int(g[6]), "extra": int(g[7]),
                            "xc": int(g[8]), "hold_us": int(g[9]), "tripped": g[10] == "true",
                            "htrip": g[11] == "true", "ms": int(g[12]), "ran": int(g[13]),
                            "lines": ints(g[14]), "at": ints(g[15]), "post": ints(g[16])}
            continue
        m = PINS9_LOG_RE.search(line)
        if m:
            out["pins"] = {"n": int(m.group(1)), "p": ints(m.group(2)), "touch": ints(m.group(3))}
            continue
        m = SKIP9_RE.search(line)
        if m:
            out["skip9"] = m.group(1)
            continue
        m = MISS9_RE.search(line)
        if m:
            out["miss9"].append(m.group(1))
    return out


def fast9(r):
    return r is not None and not r["f"] & MF9_NOT_DRIVEN and bool(r["lv"] >> FAST_CP9 & 1)


def held9(r):
    return r is not None and not r["f"] & MF9_NOT_DRIVEN and not r["lv"] >> HELD_CP9 & 1


def classify9(pins, log):
    """One verdict per line: (class, init phase or None, note)."""
    ran = log["full9"]["ran"] if log.get("full9") else 0
    out = []
    for i, (code, name, nm) in enumerate(pins):
        res = {ph: log["m"].get((ph, i)) for ph in range(5) if ran >> ph & 1}
        if res and all(r is None or (r["f"] & MF9_NOT_DRIVEN and not r["f"] & MF9["collision"])
                       for r in res.values()):
            out.append(("not-measured", None, "never driven (skipped in every phase)"))
            continue
        coll = [PH9[ph] for ph, r in res.items() if r and r["f"] & MF9["collision"]]
        if coll:
            out.append(("collision", None, "collided in " + "/".join(coll)))
            continue
        us = [ph for ph in PH9_U if ph in res]
        cs = [ph for ph in PH9_C if ph in res]
        if not us or not all(fast9(res[ph]) for ph in us):
            slow = [PH9[ph] for ph in us if not fast9(res[ph])]
            out.append(("not-fpga-or-clock", None, "slow in " + ("/".join(slow) or "no U phase")))
            continue
        held = [ph for ph in cs if held9(res[ph])]
        if held:
            out.append(("fpga-io+usermode", PH9[held[0]], "held low >= 1 ms in " + "/".join(PH9[p] for p in held)))
        else:
            mid = [PH9[ph] for ph in cs if not fast9(res[ph])]
            note = "fast in every C phase" if cs and not mid else ("no C phase" if not cs else "C rise 20 us..1 ms in " + "/".join(mid))
            out.append(("no-usermode", None, note))
    return out


def check9(attempts, pins, log):
    """The run's completeness: a list of problems (empty = complete)."""
    bad = []
    fail = gate9(attempts, log["attempts"])
    if fail:
        bad.append(f"gate mismatch: fail={fail} (recomputed from the attempt lines)")
    g = log.get("gate")
    if g is None:
        bad.append("no gate line")
    elif g.get("fail") != fail:
        bad.append(f"gate line fail={g.get('fail')} != recomputed {fail}")
    if log.get("skip9") is not None:
        bad.append(f"full load skipped: {log['skip9']}")
    if log.get("pins") is None:
        bad.append("no pins line")
    elif log["pins"]["p"] != [c for c, _, _ in pins]:
        bad.append("the firmware's pin list differs from sweep9.rs CANDIDATES")
    if log.get("mcfg") is None:
        bad.append("no mcfg line")
    f = log.get("full9")
    if f is None:
        bad.append("no full line")
        return bad
    if not f["ran"] >> 0 & 1 or not f["ran"] >> 4 & 1:
        bad.append(f"ran={f['ran']}: M_U or M_U2 missing")
    # sweep9b strictness (Fable): a run is complete only if the whole plan ran.
    if f["r"] != 1:
        bad.append(f"full r={f['r']} ({FR.get(f['r'], f['r'])}), not 1 (CONF_DONE)")
    if f["ran"] != 31:
        bad.append(f"ran={f['ran']:05b}b, not all five phases (31)")
    if f["rc"] != 1:
        bad.append(f"rest of the file rc={f['rc']} ({RS9.get(f['rc'], f['rc'])}), not 1 (ok)")
    if f["xc"] != 1:
        bad.append(f"extra clocks xc={f['xc']} ({RS9.get(f['xc'], f['xc'])}), not 1 (ok)")
    if f["tripped"]:
        bad.append("full load tripped")
    if f["htrip"]:
        bad.append("the hold's SysTick cap tripped (htrip)")
    for ph, s in sorted(log["ph"].items()):
        if s["dead"]:
            bad.append(f"phase {PH9[ph]}: dead=true (no time base: nothing driven)")
        elif s.get("tb") == 2:
            bad.append(f"phase {PH9[ph]}: tb=2 (time base lost: lines skipped)")
    for ph in range(5):
        if not f["ran"] >> ph & 1:
            continue
        if ph not in log["ph"]:
            bad.append(f"phase {PH9[ph]}: no ph line")
        missing = [i for i in range(len(pins)) if (ph, i) not in log["m"]]
        if missing:
            bad.append(f"phase {PH9[ph]}: {len(missing)} m lines missing ({missing[:5]}...)")
    for ph, i in log["m"]:
        if not f["ran"] >> ph & 1:
            bad.append(f"m line for phase {ph} that did not run")
            break
    if log["dup"]:
        bad.append(f"{len(log['dup'])} duplicated m lines")
    e = log.get("end")
    if e is None:
        bad.append("no end line")
    else:
        if e.get("restored") is not True:
            bad.append(f"end restored={e.get('restored')}: a candidate line is not as at boot")
        if not e.get("ncfg_low"):
            bad.append("end ncfg_low=false")
        if e.get("tripped"):
            bad.append("end tripped=true")
    return bad


def fmt_lv9(r):
    if r is None:
        return "-"
    if r["f"] & MF9["collision"]:
        return "COLL"
    if r["f"] & MF9_NOT_DRIVEN:
        return "skip"
    s = "".join("1" if r["lv"] >> k & 1 else "0" for k in range(6))
    up = "-" if r["up"] == 0xFFFF else f"{r['up'] / 10:g}"
    return f"{s}/{up}"


def main_sweep9(attempts, pins, real, stg, log):
    print("sweep 9 (Run 1): gate = sweep 8's #0 and #2 (crc for the stage-0, dec for the control); "
          "table|computed, * = differs, = matches the run")
    for a in attempts:
        p = predict7(to_bits(build8(a, real, stg)))
        mdl = MODEL8[a["src"]]
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        flag = ("" if a["expect"] == p[mdl] else "*") + ("=" if m == p[mdl] else "")
        print(f"{a['id']:>2} {describe8(a)[:40]:<40} {a['cut']:>6} {mdl} [{a['expect']}|{p[mdl]}{flag}]"
              + (f"  measured {m}" if m is not None else ""))
    print(f"full load: {len(stg):,} B to CONF_DONE (sweep 8: clk 386,719, 17 short of {len(stg) * 8:,}), "
          f"then the rest of the file, then 512 DATA=1 clocks")
    print("measurement M per line: MCU pull-up off, open-drain low 1.5 us (collision check 0.5..1.5 us), released, "
          "reads at " + ", ".join(f"{c / 1000:g} us" for c in CP_NS9) + "; phases " + " ".join(PH9))
    print("lines (sweep9.rs CANDIDATES, the v5.5 mapping): " + " ".join(f"{i}:{n}={nm}" for i, (_, n, nm) in enumerate(pins)))
    print("predictions:")
    for s in PRED9:
        print("  - " + s)
    for k, v in INIT9.items():
        print(f"  - first held phase {k}: {v}")
    if not log:
        return 0
    bad = check9(attempts, pins, log)
    if log["gate"]:
        g = log["gate"]
        print(f"gate (firmware): ctl={g['ctl']} pick={g['pick']} full={g['full']} fail={g.get('fail')}; "
              f"recomputed fail={gate9(attempts, log['attempts'])}")
    for miss in log["miss9"]:
        print(f"  gate miss: {miss}")
    f = log.get("full9")
    if f:
        print(f"full load: r={f['r']} ({FR.get(f['r'], f['r'])}) clk={f['clk']} bytes={f['bytes']} pad={f['pad']} "
              f"stop={f['stop']} | rest={f['rest']} ({RS9.get(f['rc'], f['rc'])}) | extra={f['extra']} "
              f"({RS9.get(f['xc'], f['xc'])}) | hold_us={f['hold_us']} htrip={f['htrip']} tripped={f['tripped']} "
              f"ms={f['ms']} ran={f['ran']:05b}b lines={f['lines']} post={f['post']}")
        for ph, s in sorted(log["ph"].items()):
            tbn = "-" if s.get("tb") is None else TB9.get(s["tb"], s["tb"])
            print(f"  {PH9[ph]:>2}: pdsr={[hex(v) for v in s['pdsr']]} us={s['us']} n={s['n']} late={s['late']} cyc "
                  f"drive={s['drive']} cyc dead={s['dead']} tb={tbn}")
            if s.get("tb") == 1:
                print(f"  NOTE: phase {PH9[ph]} timed on SysTick (the DWT cycle counter did not count)")
        verdicts = classify9(pins, log)
        print(f"{'i':>2} {'line':<5} {'signal':<12} " + " ".join(f"{p:>12}" for p in PH9) + "  class")
        for i, ((code, name, nm), (cls, init, note)) in enumerate(zip(pins, verdicts)):
            cells = " ".join(f"{fmt_lv9(log['m'].get((ph, i)) if f['ran'] >> ph & 1 else None):>12}" for ph in range(5))
            print(f"{i:>2} {name:<5} {nm:<12} {cells}  {cls}" + (f" ({init})" if init else "") + f"  {note}")
        counts = {c: sum(1 for v in verdicts if v[0] == c) for c in CLASSES9}
        print("classes: " + ", ".join(f"{c}={n}" for c, n in counts.items()))
        inits = {}
        for cls, init, _ in verdicts:
            if init:
                inits[init] = inits.get(init, 0) + 1
        for k, n in sorted(inits.items()):
            print(f"init style: {n} line(s) first held in M_{k}: {INIT9[k]}")
        bad_restore = [(PH9[ph], i) for (ph, i), r in log["m"].items() if r["f"] & MF9["restore_bad"]]
        if bad_restore:
            print(f"WARNING: restore mismatch on {bad_restore}")
    for at, t in sorted(log.get("tb", {}).items()):
        print(f"time base at={at} ({'boot' if at == 0 else 'run start'}): DEMCR before=0x{t['demcr']:08x} "
              f"DWT_CTRL before=0x{t['ctrl']:08x} LSR=0x{t['lsr']:x} moved {t['d']} cyc ok={t['ok']} "
              f"systick={t['syst']}")
    if log["end"]:
        print(f"end: {log['end']}")
    if bad:
        for b in bad:
            print(f"ERROR: {b}")
        return 1
    return 0


# ---- sweep 10 -------------------------------------------------------------------
#
# Sweep 10 (docs/research/ag16k-ps-plan-sweep10.md, Fable's "Run 2"): the
# sweep-9 gate, then the ten pull-up code variants (common/psload/src/
# sweep10.rs VARIANTS), each loaded to CONF_DONE, the rest of the file and
# 512 DATA = 1 clocks, then measurement M on the 33 candidate lines; M_U
# before and M_U2 after. A line's bit k is 1 if it came back fast (pull-up
# on its ball) in variant k, 0 if it stayed low >= 1 ms (no pull-up, user
# mode); the ten bits are its ball's code (tools/pinfind/ep2c5_pullcode.csv
# on the ep2c5 branch).

TABLE10 = os.path.join(REPO, "common", "psload", "src", "sweep10.rs")
PULLCODE_DIR = os.path.join(REPO, "..", "OpenGDEmu-ep2c5", "out-ci", "pullcode-run2")
CODE_CSV = os.path.join(REPO, "..", "OpenGDEmu-ep2c5", "tools", "pinfind", "ep2c5_pullcode.csv")
NVAR10 = 10
SLOT10_U, SLOT10_U2 = 0, NVAR10 + 1
DONE_TOL10 = 8
DONE_BEFORE_END10 = 17
VAR10_RE = re.compile(r'Variant \{ k: (\d+), len: (\d+), cksum: (\d+), sha256: "([0-9a-f]{64})", '
                      r'hdr_bits: (\d+), ff_tail: (\d+), done_clk: (\d+) \}')
EXP10_RE = re.compile(r'Expect \{ ball: "(\w+)", code: (?:Some\("([01]{10})"\)|None) \}')
CLASSES10 = ("ball", "all-0", "all-1", "weight", "ambiguous", "not-measured")


def parse_variants10(path=TABLE10):
    """sweep10.rs VARIANTS: [{k, len, cksum, sha256, hdr_bits, ff_tail, done_clk}]."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const VARIANTS"):]
    body = body[:body.index("];")]
    out = []
    for g in VAR10_RE.findall(body):
        out.append({"k": int(g[0]), "len": int(g[1]), "cksum": int(g[2]), "sha256": g[3],
                    "hdr_bits": int(g[4]), "ff_tail": int(g[5]), "done_clk": int(g[6])})
    if len(out) != NVAR10 or body.count("Variant {") != NVAR10 or [v["k"] for v in out] != list(range(NVAR10)):
        raise ValueError(f"{path}: could not read every entry of VARIANTS")
    return out


def parse_expect10(path=TABLE10):
    """sweep10.rs EXPECT: [(ball, code or None)], in CANDIDATES order."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    body = text[text.index("pub const EXPECT"):]
    body = body[:body.index("];")]
    out = [(b, c or None) for b, c in EXP10_RE.findall(body)]
    if len(out) != 33 or body.count("Expect {") != 33:
        raise ValueError(f"{path}: could not read every entry of EXPECT")
    return out


def load_codes10(path=CODE_CSV):
    """ep2c5_pullcode.csv: {code: ball} of the coded balls, and the uncoded
    (dedicated clock) balls; ({}, []) if the file is not there."""
    import csv
    if not os.path.exists(path):
        return {}, []
    codes, uncoded = {}, []
    with open(path, encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            if row.get("in_code") == "yes" and row.get("code"):
                codes[row["code"]] = row["ball"]
            else:
                uncoded.append(row["ball"])
    return codes, uncoded


def variant_files10(variants, pcdir):
    """{k: (data or None, note)}: each file under pcdir, checked against the table."""
    out = {}
    for v in variants:
        p = os.path.join(pcdir, f"pullcode-ep2c5-k{v['k']}-rbf", f"pullcode_k{v['k']}.rbf")
        if not os.path.exists(p):
            out[v["k"]] = (None, "missing")
            continue
        with open(p, "rb") as f:
            d = f.read()
        ok = len(d) == v["len"] and sha256(d) == v["sha256"] and posix_cksum(d) == v["cksum"]
        hdr = int.from_bytes(d[0x15:0x19], "little") if len(d) > 0x19 else None
        ff = len(d)
        while ff > 0 and d[ff - 1] == 0xFF:
            ff -= 1
        ok = ok and hdr == v["hdr_bits"] and ff == v["ff_tail"]
        out[v["k"]] = (d if ok else None, "ok" if ok else "DIFFERS from sweep10.rs")
    return out


def model_done10(d, ref_out_bit=None):
    """Frame-model CONF_DONE clock: the wire bit of decompressed output bit
    `ref_out_bit` (stage0.rbf's, at its measured 386,719), and whether every
    CRC block passes."""
    t = crc_trace(to_bits(d))
    src = t["src"]
    w = src[ref_out_bit] if ref_out_bit is not None and ref_out_bit < len(src) else None
    return w, t["fail"] is None


def code_bit10(r):
    """psload::sweep10::code_bit: True fast, False held, None neither / not driven."""
    if r is None or r["f"] & MF9_NOT_DRIVEN:
        return None
    fast = bool(r["lv"] >> FAST_CP9 & 1)
    held = not r["lv"] >> HELD_CP9 & 1
    if fast and not held:
        return True
    if held and not fast:
        return False
    return None


CFG10_RE = re.compile(r"PF s10 cfg nv=(\d+) len=\[(.*?)\] ck=\[(.*?)\] pred=\[(.*?)\] tol=(\d+) lz=\[(.*?)\] "
                      r"slots=(\d+) var_ms=(\d+) budget_ms=(\d+)")
V10_RE = re.compile(
    r"PF s10 v k=(\d+) r=(\d+) clk=(\d+) pred=(\d+) dok=(\w+) bytes=(\d+) pad=(\d+) stop=(\d+) rest=(\d+) "
    r"rc=(\d+) extra=(\d+) xc=(\d+) hold_us=(\d+) tripped=(\w+) htrip=(\w+) ms=(\d+) meas=(\w+) line=(\d+) "
    r"post=\[(.*?)\]")
VNS10_RE = re.compile(r"PF s10 v k=(\d+) not started: left_ms=(\d+) need_ms=(\d+)")
PH10_RE = re.compile(r"PF s10 ph=(\d+) pdsr=\[(.*?)\] us=(\d+) n=(\d+) late=(\d+) drive=(\d+) dead=(\w+) tb=(\d+)")
M10_RE = re.compile(r"PF s10 m ph=(\d+) f=\[(.*?)\] lv=\[(.*?)\] up=\[(.*?)\]")
RUN10_RE = re.compile(r"PF s10 run ran=(\d+) nvar=(\d+) nmeas=(\d+) stop=(\d+) at=(\d+) tripped=(\w+) "
                      r"htrip=(\w+) ms=(\d+)")


def parse_log10(text):
    """parse_log9 (the gate, header, pins, end) plus the sweep-10 lines.
    `m`: {(slot, i): {f, lv, up}} with up in 100 ns (0xFFFF: never high;
    the log's 254 = 25.4 us or later)."""
    out = parse_log9(text)
    out.update({"cfg": None, "v": {}, "vns": {}, "ph10": {}, "m10": {}, "dup10": [], "run10": None, "bad10": []})
    for line in text.splitlines():
        m = M10_RE.search(line)
        if m:
            slot = int(m.group(1))
            f, lv, up = ints(m.group(2)), ints(m.group(3)), ints(m.group(4))
            if not len(f) == len(lv) == len(up):
                out["bad10"].append(f"m line for slot {slot}: arrays of different lengths")
            if slot in out["m10"]:
                out["dup10"].append(slot)
            out["m10"][slot] = len(f)
            for i, (a, b, c) in enumerate(zip(f, lv, up)):
                out["m"][(slot, i)] = {"f": a, "lv": b, "up": 0xFFFF if c == 255 else c}
            continue
        m = PH10_RE.search(line)
        if m:
            g = m.groups()
            out["ph10"][int(g[0])] = {"pdsr": ints(g[1]), "us": int(g[2]), "n": int(g[3]), "late": int(g[4]),
                                      "drive": int(g[5]), "dead": g[6] == "true", "tb": int(g[7])}
            continue
        m = V10_RE.search(line)
        if m:
            g = m.groups()
            k = int(g[0])
            out["v"][k] = {"r": int(g[1]), "clk": int(g[2]), "pred": int(g[3]), "dok": g[4] == "true",
                           "bytes": int(g[5]), "pad": int(g[6]), "stop": int(g[7]), "rest": int(g[8]),
                           "rc": int(g[9]), "extra": int(g[10]), "xc": int(g[11]), "hold_us": int(g[12]),
                           "tripped": g[13] == "true", "htrip": g[14] == "true", "ms": int(g[15]),
                           "meas": g[16] == "true", "line": int(g[17]), "post": ints(g[18])}
            continue
        m = VNS10_RE.search(line)
        if m:
            out["vns"][int(m.group(1))] = {"left_ms": int(m.group(2)), "need_ms": int(m.group(3))}
            continue
        m = CFG10_RE.search(line)
        if m:
            g = m.groups()
            out["cfg"] = {"nv": int(g[0]), "len": ints(g[1]), "ck": ints(g[2]), "pred": ints(g[3]),
                          "tol": int(g[4]), "lz": ints(g[5]), "slots": int(g[6]), "var_ms": int(g[7]),
                          "budget_ms": int(g[8])}
            continue
        m = RUN10_RE.search(line)
        if m:
            g = m.groups()
            out["run10"] = {"ran": int(g[0]), "nvar": int(g[1]), "nmeas": int(g[2]), "stop": int(g[3]),
                            "at": int(g[4]), "tripped": g[5] == "true", "htrip": g[6] == "true", "ms": int(g[7])}
    return out


def decode10(expect, log, codes=None):
    """One verdict per line: {code, cls, ball, want, match, u, note}.

    code: ten chars, '1' fast / '0' held / '?' neither or not driven, char k
    = variant k. cls: 'ball' (a weight-5 codeword), 'all-0', 'all-1',
    'weight' (any other weight), 'ambiguous' (a '?'), 'not-measured'."""
    codes = codes or {}
    out = []
    for i, (want_ball, want_code) in enumerate(expect):
        bits = [code_bit10(log["m"].get((k + 1, i))) for k in range(NVAR10)]
        code = "".join("?" if b is None else ("1" if b else "0") for b in bits)
        want = want_code or "0" * NVAR10
        u = [code_bit10(log["m"].get((s, i))) for s in (SLOT10_U, SLOT10_U2)]
        note = []
        if all(log["m"].get((k + 1, i)) is None for k in range(NVAR10)):
            cls, ball = "not-measured", None
        elif "?" in code:
            cls, ball = "ambiguous", None
            mids = [f"k{k}" for k, b in enumerate(bits) if b is None]
            note.append("no bit in " + "/".join(mids))
        elif code == "0" * NVAR10:
            cls, ball = "all-0", "(no pull-up in any variant: a dedicated clock ball, or not a coded ball)"
        elif code == "1" * NVAR10:
            cls, ball = "all-1", "(fast in every variant: an outside pull-up / driver, or no user mode)"
        elif code.count("1") == 5:
            cls, ball = "ball", codes.get(code, "unknown codeword" if codes else "?")
        else:
            cls, ball = "weight", f"(weight {code.count('1')})"
        if u != [True, True]:
            note.append("not fast in " + "/".join(n for n, b in zip(("U", "U2"), u) if b is not True))
        coll = [k for k in range(NVAR10) if (log["m"].get((k + 1, i)) or {}).get("f", 0) & MF9["collision"]]
        if coll:
            note.append("collision in " + "/".join(f"k{k}" for k in coll))
        out.append({"code": code, "cls": cls, "ball": ball, "want": want, "want_ball": want_ball,
                    "match": code == want, "u": u, "note": "; ".join(note)})
    return out


def check10(attempts, pins, variants, log):
    """The run's completeness: a list of problems (empty = complete)."""
    bad = []
    fail = gate9(attempts, log["attempts"])
    if fail:
        bad.append(f"gate mismatch: fail={fail} (recomputed from the attempt lines)")
    g = log.get("gate")
    if g is None:
        bad.append("no gate line")
    elif g.get("fail") != fail:
        bad.append(f"gate line fail={g.get('fail')} != recomputed {fail}")
    if log.get("skip9") is not None:
        bad.append(f"variants skipped: {log['skip9']}")
    if log.get("pins") is None:
        bad.append("no pins line")
    elif log["pins"]["p"] != [c for c, _, _ in pins]:
        bad.append("the firmware's pin list differs from sweep9.rs CANDIDATES")
    if log.get("mcfg") is None:
        bad.append("no mcfg line")
    c = log.get("cfg")
    if c is None:
        bad.append("no s10 cfg line")
    else:
        if c["len"] != [v["len"] for v in variants] or c["ck"] != [v["cksum"] for v in variants]:
            bad.append("the firmware's variants (len / cksum) differ from sweep10.rs VARIANTS")
        if c["pred"] != [v["done_clk"] for v in variants]:
            bad.append("the firmware's CONF_DONE predictions differ from sweep10.rs VARIANTS")
    bad += log.get("bad10", [])
    run = log.get("run10")
    if run is None:
        bad.append("no s10 run line")
        if log.get("skip9") is None:
            return bad
    else:
        if run["nvar"] != NVAR10 or run["stop"] != 0:
            bad.append(f"run: {run['nvar']} variants started, stop={run['stop']} at k{run['at']} (not all ten)")
        if run["nmeas"] != NVAR10:
            bad.append(f"run: {run['nmeas']} variants measured, not ten")
        if run["ran"] != (1 << (NVAR10 + 2)) - 1:
            bad.append(f"run: ran={run['ran']:012b}b, not every slot")
        if run["tripped"]:
            bad.append("run tripped")
        if run["htrip"]:
            bad.append("the hold's SysTick cap tripped (htrip)")
    for k in log.get("vns", {}):
        bad.append(f"variant k{k} not started (time): {log['vns'][k]}")
    for v in variants:
        k = v["k"]
        r = log["v"].get(k)
        if r is None:
            if run is not None:
                bad.append(f"k{k}: no v line")
            continue
        if r["r"] != 1:
            bad.append(f"k{k}: r={r['r']} ({FR.get(r['r'], r['r'])}), not 1 (CONF_DONE)")
            continue
        dok = abs(r["clk"] - v["done_clk"]) <= DONE_TOL10
        if not dok:
            bad.append(f"k{k}: CONF_DONE at clk {r['clk']}, predicted {v['done_clk']} (+-{DONE_TOL10}): "
                       f"off by {r['clk'] - v['done_clk']:+d}")
        if r["dok"] != dok:
            bad.append(f"k{k}: firmware dok={r['dok']} != recomputed {dok}")
        if r["pred"] != v["done_clk"]:
            bad.append(f"k{k}: firmware pred={r['pred']} != table {v['done_clk']}")
        if r["rc"] != 1:
            bad.append(f"k{k}: rest of the file rc={r['rc']} ({RS9.get(r['rc'], r['rc'])}), not 1 (ok)")
        if r["xc"] != 1:
            bad.append(f"k{k}: extra clocks xc={r['xc']} ({RS9.get(r['xc'], r['xc'])}), not 1 (ok)")
        if r["tripped"] or r["htrip"]:
            bad.append(f"k{k}: tripped={r['tripped']} htrip={r['htrip']}")
        if not r["meas"]:
            bad.append(f"k{k}: not measured")
        elif r["line"] != 3:
            bad.append(f"k{k}: lines before M = {r['line']} (not nSTATUS and CONF_DONE high)")
    ran = run["ran"] if run else 0
    for slot in range(NVAR10 + 2):
        if not ran >> slot & 1:
            continue
        s = log["ph10"].get(slot)
        name = slot_name10(slot)
        if s is None:
            bad.append(f"{name}: no ph line")
        elif s["dead"]:
            bad.append(f"{name}: dead=true (no time base: nothing driven)")
        elif s["tb"] == 2:
            bad.append(f"{name}: tb=2 (time base lost: lines skipped)")
        n = log["m10"].get(slot)
        if n is None:
            bad.append(f"{name}: no m line")
        elif n != len(pins):
            bad.append(f"{name}: m line has {n} lines, not {len(pins)}")
    for slot in log["m10"]:
        if not ran >> slot & 1:
            bad.append(f"m line for slot {slot} that did not run")
    if log["dup10"]:
        bad.append(f"duplicated m lines for slots {log['dup10']}")
    # Each variant is its own user-mode control: some line must be held low.
    for k in range(NVAR10):
        if ran >> (k + 1) & 1 and log["m10"].get(k + 1):
            held = [i for i in range(len(pins)) if code_bit10(log["m"].get((k + 1, i))) is False]
            if not held:
                bad.append(f"k{k}: no line held low >= 1 ms (not in user mode?)")
    e = log.get("end")
    if e is None:
        bad.append("no end line")
    else:
        if e.get("restored") is not True:
            bad.append(f"end restored={e.get('restored')}: a candidate line is not as at boot")
        if not e.get("ncfg_low"):
            bad.append("end ncfg_low=false")
        if e.get("tripped"):
            bad.append("end tripped=true")
    return bad


def slot_name10(slot):
    return "M_U" if slot == SLOT10_U else "M_U2" if slot == SLOT10_U2 else f"k{slot - 1}"


def main_sweep10(attempts, pins, variants, expect, real, stg, log, pcdir=PULLCODE_DIR, code_csv=CODE_CSV,
                 model=False):
    print("sweep 10 (Run 2): gate = sweep 9's (sweep 8's #0 and #2); table|computed, * = differs, = matches the run")
    for a in attempts:
        p = predict7(to_bits(build8(a, real, stg)))
        mdl = MODEL8[a["src"]]
        m = measured(log["attempts"][a["id"]]) if log and a["id"] in log["attempts"] else None
        flag = ("" if a["expect"] == p[mdl] else "*") + ("=" if m == p[mdl] else "")
        print(f"{a['id']:>2} {describe8(a)[:40]:<40} {a['cut']:>6} {mdl} [{a['expect']}|{p[mdl]}{flag}]"
              + (f"  measured {m}" if m is not None else ""))
    files = variant_files10(variants, pcdir)
    ref = None
    if model:
        t = crc_trace(to_bits(stg))
        ref = max(o for o, s in enumerate(t["src"]) if s is not None and s <= 386_719)
    print(f"variants (sweep10.rs VARIANTS; files in {pcdir}): CONF_DONE predicted = header bit count - "
          f"{DONE_BEFORE_END10} (stage0: 386,719 of 386,736), +-{DONE_TOL10}"
          + ("; model = the wire bit of stage0's CONF_DONE output bit" if model else ""))
    print(f"{'k':>2} {'len':>6} {'sha256':<10} {'hdr_bits':>8} {'pred':>7} {'file':<8}" + (" model crc" if model else "")
          + ("  measured" if log else ""))
    for v in variants:
        d, note = files[v["k"]]
        line = (f"{v['k']:>2} {v['len']:>6} {v['sha256'][:8]:<10} {v['hdr_bits']:>8} {v['done_clk']:>7} "
                f"{note[:8]:<8}")
        if model:
            if d is not None:
                w, ok = model_done10(d, ref)
                line += f" {w}{'' if w == v['done_clk'] else '*'} {'pass' if ok else 'FAIL'}"
            else:
                line += " - -"
        if log and v["k"] in log["v"]:
            r = log["v"][v["k"]]
            line += f"  clk={r['clk']} ({r['clk'] - v['done_clk']:+d}) r={r['r']}"
        print(line)
    codes, uncoded = load_codes10(code_csv)
    print(f"code table: {code_csv} ({len(codes)} coded balls, uncoded {uncoded})" if codes
          else f"code table: {code_csv} not found (balls of unexpected codewords are not looked up)")
    if codes:
        by_ball = {bl: c for c, bl in codes.items()}
        off = [(n, b, c) for (_, n, _), (b, c) in zip(pins, expect)
               if (c is None and b not in uncoded) or (c is not None and by_ball.get(b) != c)]
        print("expected codes vs the code table: " + ("all agree" if not off else f"DIFFER {off}"))
    print("decode: bit k = 1 if the line was high by the 20 us read in variant k (pull-up), 0 if still low at "
          "1 ms (no pull-up, user mode), else no bit ('?'); only a weight-5 codeword is a ball; all-0, all-1 and "
          "other weights are classified apart")
    print("expected (sweep10.rs EXPECT, v5.5 / Fable): " + " ".join(
        f"{n}={b}" for (_, n, _), (b, _) in zip(pins, expect)))
    if not log:
        return 0
    bad = check10(attempts, pins, variants, log)
    if log["gate"]:
        g = log["gate"]
        print(f"gate (firmware): ctl={g['ctl']} pick={g['pick']} full={g['full']} fail={g.get('fail')}; "
              f"recomputed fail={gate9(attempts, log['attempts'])}")
    for miss in log["miss9"]:
        print(f"  gate miss: {miss}")
    for v in variants:
        r = log["v"].get(v["k"])
        if r:
            print(f"  k{v['k']}: r={r['r']} clk={r['clk']} pred={r['pred']} dok={r['dok']} rest={r['rest']} "
                  f"({RS9.get(r['rc'], r['rc'])}) extra={r['extra']} ({RS9.get(r['xc'], r['xc'])}) "
                  f"hold_us={r['hold_us']} ms={r['ms']} meas={r['meas']} line={r['line']} post={r['post']}")
    for slot, s in sorted(log["ph10"].items()):
        print(f"  {slot_name10(slot):>4}: pdsr={[hex(x) for x in s['pdsr']]} us={s['us']} n={s['n']} "
              f"late={s['late']} drive={s['drive']} dead={s['dead']} tb={TB9.get(s['tb'], s['tb'])}")
    if log.get("run10"):
        print(f"run: {log['run10']}")
    verdicts = decode10(expect, log, codes)
    print(f"{'i':>2} {'line':<5} {'signal':<12} {'U':>1} {'code k0..k9':<10} {'U2':>2}  {'class':<12} "
          f"{'ball':<10} {'expected':<16} ok")
    for i, ((_, name, nm), v) in enumerate(zip(pins, verdicts)):
        u = ["?" if b is None else ("f" if b else "h") for b in v["u"]]
        print(f"{i:>2} {name:<5} {nm:<12} {u[0]:>1} {v['code']:<10} {u[1]:>2}  {v['cls']:<12} "
              f"{str(v['ball'])[:10]:<10} {v['want_ball'] + ' ' + v['want']:<16} "
              f"{'=' if v['match'] else 'MISMATCH'}" + (f"  {v['note']}" if v["note"] else ""))
    counts = {c: sum(1 for v in verdicts if v["cls"] == c) for c in CLASSES10}
    print("classes: " + ", ".join(f"{c}={n}" for c, n in counts.items())
          + f"; match {sum(v['match'] for v in verdicts)}/{len(verdicts)}")
    balls = [v["ball"] for v in verdicts if v["cls"] == "ball"]
    dupes = sorted({b for b in balls if balls.count(b) > 1})
    if dupes:
        print(f"WARNING: one ball for more than one line: {dupes}")
    bad_restore = [(slot_name10(s), i) for (s, i), r in log["m"].items() if r["f"] & MF9["restore_bad"]]
    if bad_restore:
        print(f"WARNING: restore mismatch on {bad_restore}")
    for at, t in sorted(log.get("tb", {}).items()):
        print(f"time base at={at}: DEMCR before=0x{t['demcr']:08x} ok={t['ok']} systick={t['syst']}")
    if log["end"]:
        print(f"end: {log['end']}")
    if bad:
        for b in bad:
            print(f"ERROR: {b}")
        return 1
    return 0


# ---- the log -----------------------------------------------------------------


LINE_RE = re.compile(
    r"PF s[3-9] a=(\d+) r=(\d+) clk=(\d+) us=(\d+) w=(\d+) pw=(\d+) pb2=(\w+) pb1=(\w+) pa23=(\w+) f=(\d+)")
GATE_RE = re.compile(r"PF s[3-9] gate ctl=(\w+) pick=(\d+) full=(\d+) left_ms=(\d+)(?: fail=(\d+))?")
END_RE = re.compile(r"PF s[3-9] end (.*?) ms=(\d+) tripped=(\w+) ncfg_low=(\w+)(?: cdtrip=(\w+))?(?: full=(\d+))?(?: restored=(\w+))?")
HDR_RE = re.compile(r"PF s[3-9] hdr rc=(\d+) cc=(\d+) n=(\d+) cut=(\d+) ns=(\d+)")
CDTRIP_RE = re.compile(r"PF s[789] CONFDONE_TRIP at clk (\d+) a=(\d+) bit=(\w+)")
# sweep 8's full load
FULL_RE = re.compile(r"PF s8 full r=(\d+) clk=(\d+) bytes=(\d+) pad=(\d+) stop=(\d+) tripped=(\w+) ms=(\d+) "
                     r"hold=\[(.*?)\] post=\[(.*?)\]")
DONE_RE = re.compile(r"PF s8 CONF_DONE high at clk (\d+)")
MISS_RE = re.compile(r"PF s8 gate miss (.*)")
SKIP_RE = re.compile(r"PF s8 full skipped: (.*)")


def select_run(text, warn=None):
    """A log that holds the same run twice (a host-side RTT re-read) is
    analysed as its last complete run. More than one "CPU Booted" block:
    identical blocks -> a warning, differing blocks -> ValueError. A block is
    complete when it has an "end" line (else the last block is used)."""
    warn = warn or (lambda m: print("WARNING: " + m, file=sys.stderr))
    parts = re.split(r"(?=^\[INFO \s*\] CPU Booted)", text, flags=re.M)
    blocks = [b for b in parts if "CPU Booted" in b[:60]]
    if len(blocks) <= 1:
        return text
    norm = [b.strip() for b in blocks]
    if any(n != norm[0] for n in norm[1:]):
        raise ValueError(f"the log has {len(blocks)} 'CPU Booted' blocks and they differ "
                         "(several real boots; split the log and analyse one run)")
    warn(f"the log holds the same run {len(blocks)} times (identical 'CPU Booted' blocks); analysing the last")
    done = [b for b in blocks if END_RE.search(b)]
    return (done or blocks)[-1]


def parse_log(text):
    runs = {}
    out = {"attempts": runs, "gate": None, "end": None, "hdr": None, "cdtrip": None,
           "full": None, "done": None, "miss": [], "skip": None}
    for line in text.splitlines():
        m = FULL_RE.search(line)
        if m:
            g = m.groups()
            out["full"] = {"r": int(g[0]), "clk": int(g[1]), "bytes": int(g[2]), "pad": int(g[3]),
                           "stop": int(g[4]), "tripped": g[5] == "true", "ms": int(g[6]),
                           "hold": [int(v) for v in g[7].split(",") if v.strip()],
                           "post": [int(v) for v in g[8].split(",") if v.strip()]}
            continue
        m = DONE_RE.search(line)
        if m:
            out["done"] = {"clk": int(m.group(1))}
            continue
        m = MISS_RE.search(line)
        if m:
            out["miss"].append(m.group(1))
            continue
        m = SKIP_RE.search(line)
        if m:
            out["skip"] = m.group(1)
            continue
        m = CDTRIP_RE.search(line)
        if m:
            out["cdtrip"] = {"clk": int(m.group(1)), "a": int(m.group(2)), "bit": m.group(3) == "true"}
            continue
        m = LINE_RE.search(line)
        if m:
            g = m.groups()
            runs[int(g[0])] = {
                "r": int(g[1]), "clk": int(g[2]), "us": int(g[3]), "w": int(g[4]), "pw": int(g[5]),
                "pb2": g[6] == "true", "pb1": g[7] == "true", "pa23": g[8] == "true", "f": int(g[9])}
            continue
        m = GATE_RE.search(line)
        if m:
            out["gate"] = {"ctl": m.group(1) == "true", "pick": int(m.group(2)), "full": int(m.group(3)),
                           "left_ms": int(m.group(4))}
            if m.group(5) is not None:
                out["gate"]["fail"] = int(m.group(5))
            continue
        m = END_RE.search(line)
        if m:
            out["end"] = {"why": m.group(1), "ms": int(m.group(2)), "tripped": m.group(3) == "true",
                          "ncfg_low": m.group(4) == "true"}
            if m.group(5) is not None:
                out["end"]["cdtrip"] = m.group(5) == "true"
            if m.group(6) is not None:
                out["end"]["full"] = int(m.group(6))
            if m.group(7) is not None:
                out["end"]["restored"] = m.group(7) == "true"
            continue
        m = HDR_RE.search(line)
        if m:
            out["hdr"] = {k: int(v) for k, v in zip(("rc", "cc", "n", "cut", "ns"), m.groups())}
    return out


def measured(run):
    """The outcome of a logged attempt: a clock, 'none' (clean), or a code."""
    if run["r"] == 0:
        return run["clk"]
    if run["r"] == 1:
        return "none"
    return RC.get(run["r"], f"r{run['r']}")


def matches(m, outcomes):
    for v in outcomes:
        if v == "?":
            return True
        if isinstance(v, tuple):
            kind, c = v
            if kind == "wait" and m in ("none", c):
                return True
            if kind == "not" and m != c:
                return True
        elif v == m:
            return True
    return False

# ---- main --------------------------------------------------------------------


def load(path):
    with open(path, "rb") as f:
        data = f.read()
    if path.lower().endswith(".bin"):
        data = bytes(rev8(b) for b in data)
    return data


def load_cyc(path=CYC, n=CYC_LEN):
    """The Cyclone II head sweep 4 (n = CYC_LEN) or 5 (CYC_LEN5) copies:
    OpenGDEMU.rbf[0..n)."""
    with open(path, "rb") as f:
        d = f.read(n)
    if len(d) != n:
        raise ValueError(f"{path}: shorter than {n} bytes")
    return d


def table_rows(attempts, real, comp, e0, log=None):
    real_st = Stream(real)
    rows = []
    for a in attempts:
        st = build(a, real, comp)
        p = predict(a, st, real_st, e0)
        row = {"id": a["id"], "desc": describe(a), "pred": p, "spec": SPEC.get(a["id"]),
               "hunt": hunt_ranges(a, st, real_st, e0)}
        if log is not None and a["id"] in log["attempts"]:
            m = measured(log["attempts"][a["id"]])
            row["meas"] = m
            row["match"] = {k: matches(m, p[k]) for k in MODELS}
        rows.append(row)
    return rows


# ---- sweep 11: the scan core tests ------------------------------------------------


TABLE11 = os.path.join(REPO, "common", "psload", "src", "sweep11.rs")
SCAN_CSV = os.path.join(REPO, "..", "OpenGDEmu-ep2c5", "tools", "pinfind", "ep2c5_scan.csv")
SCAN11_RE = re.compile(r"pub const SCAN: Scan = Scan \{\s*len: (\d+),\s*cksum: (\d+),\s*sha256: \"([0-9a-f]+)\",\s*"
                       r"hdr_bits: (\d+),\s*ff_tail: (\d+),\s*done_clk: (\d+),")
TLINE11_RE = re.compile(r"TestLine \{ pin: pin\(([ABC]), (\d+)\), name: \"(\w+)\", ball: \"([\w-]+)\", raw: (\w+) \}")
DC11_RE = re.compile(r"\(\"(\w+)\", (\d+)\)")
# The firmware's tolerances for a pass (psmodel's, not the firmware's).
J2_HZ11 = 11_289_600
PCK0_HZ11 = 48_000_000
FREQ_TOL11 = 0.01        # T2b / T2c: J2 within 1 %
REF_TOL11 = 0.01         # T2c: H16 (PCK0) by the DWT within 1 %
OT_TOL11 = 0.02          # T3: oticks within 2 % of 3 s x 48 MHz
T2A_PULSES11, T2A_LAG11 = 4096, 5
WIN11 = 1 << 22
T3_OBS_MS11 = 3000
DC_OUT_ONLY11 = ("INTRQ", "DMARQ", "IORDY", "SCK", "SDAT", "LRCK", "EMPH")
BUS_RAW11 = {47: 0, 35: 1, 34: 2, 33: 3, 32: 4, 31: 5, 30: 6, 29: 7, 41: 8, 61: 9}
RAW0_11, NRAW11 = 0x60, 9
# Raw bits 15 / 16 (J2 / J1) carry the free-running 11.2896 MHz clock: not a T1
# change, not an unstable read (INFO). PA21 reaches both H15 and H16 (board fact:
# both counted exactly 48 MHz in T2c, H15 wc = H16 wc = 2^22).
CLOCK_RAW11 = (15, 16)
RAW_EXTRA11 = {"PA21": [79, 80]}
CLOCKS11 = ("H1", "H2", "J1", "J2", "H15", "H16", "J15", "J16")


def model11(addr):
    """scan_core.v's read mux for the words that depend on neither time nor
    pins (None otherwise); the one-hot override first, as in the Verilog
    (it is the last assignment there)."""
    onehot = {0x01: 0xB001, 0x02: 0xB102, 0x04: 0xB204, 0x08: 0xB308,
              0x10: 0xB410, 0x20: 0xB520, 0x40: 0xB640, 0x80: 0xB780}
    if addr in onehot:
        return onehot[addr]
    echo = 0xA500 | addr
    hi, lo = addr >> 4, addr & 15
    if hi == 0:
        return {0: 0xC0DE, 3: 0x3F21, 5: 0x5CA1, 6: None, 7: 22}.get(lo, echo)
    if hi == 3:
        return 1 << lo
    if hi == 5:
        return ~(1 << lo) & 0xFFFF
    if hi in (6, 7, 9):
        return None if lo <= 8 else echo
    if hi in (0xA, 0xC, 0xD, 0xE):
        return None
    if hi == 0xB:
        return None if lo == 0 else echo
    if hi == 0xF:
        return None if lo <= 7 else echo
    return echo


def parse_table11(path=TABLE11):
    """sweep11.rs: SCAN, T0_ADDRS, TEST_LINES, DC."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    m = SCAN11_RE.search(text)
    if not m:
        raise ValueError(f"{path}: no SCAN")
    g = m.groups()
    scan = {"len": int(g[0]), "cksum": int(g[1]), "sha256": g[2], "hdr_bits": int(g[3]), "ff_tail": int(g[4]),
            "done_clk": int(g[5])}
    body = text[text.index("pub const T0_ADDRS"):]
    body = body[body.index("= [") + 3:body.index("];")]
    t0 = ints(body)
    body = text[text.index("pub const TEST_LINES"):]
    body = body[:body.index("];")]
    tl = []
    for port, bit, name, ball, raw in TLINE11_RE.findall(body):
        tl.append({"pin": "ABC".index(port) * 32 + int(bit), "name": name, "ball": ball,
                   "raw": None if raw == "NO_RAW" else int(raw)})
    if body.count("TestLine {") != len(tl):
        raise ValueError(f"{path}: could not read every TEST_LINES entry")
    body = text[text.index("pub const DC: [(&str, u8); 33]"):]
    body = body[body.index("= [") + 3:body.index("];")]
    dc = [(n, int(r)) for n, r in DC11_RE.findall(body)]
    if len(dc) != 33:
        raise ValueError(f"{path}: could not read DC")
    return {"scan": scan, "t0": t0, "tl": tl, "dc": dc}


def load_balls11(path=SCAN_CSV):
    """raw index -> ball (ep2c5_scan.csv), or {} if the file is not there."""
    if not os.path.exists(path):
        return {}
    out = {}
    with open(path, encoding="utf-8") as f:
        for r in csv.DictReader(f):
            if r["raw"] != "":
                out[int(r["raw"])] = r["ball"]
    return out


def bits_of(words):
    """Raw indices of the set bits of a 9-word raw vector."""
    return [16 * n + b for n, w in enumerate(words) for b in range(16) if w >> b & 1]


S11 = {
    "cfg": re.compile(r"PF s11 cfg len=(\d+) ck=(\d+) pred=(\d+) tol=(\d+) lz=(\d+) hold_ms=(\d+) tests_ms=(\d+) "
                      r"budget_ms=(\d+) t0n=(\d+) ntest=(\d+)"),
    "bus": re.compile(r"PF s11 bus addr=\[(.*?)\] ncs=(\d+) nrd=(\d+) data=\[(.*?)\] test=\[(.*?)\] drive=\[(.*?)\] "
                      r"touch=\[(.*?)\]"),
    "load": re.compile(r"PF s11 load r=(\d+) clk=(\d+) pred=(\d+) dok=(\w+) bytes=(\d+) pad=(\d+) stop=(\d+) "
                       r"rest=(\d+) rc=(\d+) extra=(\d+) xc=(\d+) hold_us=(\d+) tripped=(\w+) htrip=(\w+) ms=(\d+) "
                       r"meas=(\w+) line=(\d+) post=\[(.*?)\]"),
    "t0": re.compile(r"PF s11 t0 n=(\d+) nbad=(\d+) dbits=0x([0-9a-fA-F]+) unst=(\d+) id=(\w+) a=\[(.*?)\] "
                     r"w=\[(.*?)\]"),
    "t1base": re.compile(r"PF s11 t1 base=\[(.*?)\] unst=(\d+)"),
    "t1": re.compile(r"PF s11 t1 l=(\d+) pin=(\d+) d=\[(.*?)\] b=\[(.*?)\]"),
    "t2a": re.compile(r"PF s11 t2a n=(\d+) fc=(\d+) wc=(\d+) st=0x([0-9a-fA-F]+)"),
    "t2b": re.compile(r"PF s11 t2b r=(\d+) d=\[(.*?)\] cyc=\[(.*?)\] hz=\[(.*?)\]"),
    "t2c": re.compile(r"PF s11 t2c done=(\w+) wc=\[(.*?)\] hz=\[(.*?)\] cyc=(\d+) ref_hz=(\d+) "
                      r"st=0x([0-9a-fA-F]+) fc=(\d+)"),
    "t3": re.compile(r"PF s11 t3 st=0x([0-9a-fA-F]+) ot=(\d+) cyc=(\d+) wcnt=(\d+) tog=\[(.*?)\]"),
    "t3s": re.compile(r"PF s11 t3 s0=\[(.*?)\] s1=\[(.*?)\]"),
    "t3c": re.compile(r"PF s11 t3 cap=\[(.*?)\] raw=\[(.*?)\]"),
    "tests": re.compile(r"PF s11 tests ab=(\d+) done=(\d+) id=(\w+) tb=(\w+) us=(\d+) restored=(\w+)"),
    "sum": re.compile(r"PF s11 sum (.*)"),
    "end": re.compile(r"PF s11 end restored=(\w+)"),
}
AB11 = {0: "none", 1: "trip", 2: "lines (nSTATUS / CONF_DONE not high)", 3: "dead (every T0 word 0xFFFF)",
        4: "time base", 5: "a drive line was not a plain PIO input at boot"}


def parse_log11(text):
    """parse_log9 (gate, header, end) plus the sweep-11 lines."""
    out = parse_log9(text)
    s = {"t1": {}, "t2b": {}}
    for line in text.splitlines():
        for key, rx in S11.items():
            m = rx.search(line)
            if not m:
                continue
            g = m.groups()
            if key == "cfg":
                s[key] = dict(zip(("len", "ck", "pred", "tol", "lz", "hold_ms", "tests_ms", "budget_ms", "t0n",
                                   "ntest"), (int(v) for v in g)))
            elif key == "bus":
                s[key] = {"addr": ints(g[0]), "ncs": int(g[1]), "nrd": int(g[2]), "data": ints(g[3]),
                          "test": ints(g[4]), "drive": ints(g[5]), "touch": ints(g[6])}
            elif key == "load":
                s[key] = {"r": int(g[0]), "clk": int(g[1]), "pred": int(g[2]), "dok": g[3] == "true",
                          "rc": int(g[8]), "xc": int(g[10]), "hold_us": int(g[11]), "tripped": g[12] == "true",
                          "htrip": g[13] == "true", "ms": int(g[14]), "meas": g[15] == "true", "line": int(g[16]),
                          "post": ints(g[17])}
            elif key == "t0":
                s[key] = {"n": int(g[0]), "nbad": int(g[1]), "dbits": int(g[2], 16), "unst": int(g[3]),
                          "id": g[4] == "true", "a": ints(g[5]), "w": ints(g[6])}
            elif key == "t1base":
                s[key] = {"base": ints(g[0]), "unst": int(g[1])}
            elif key == "t1":
                s["t1"][int(g[0])] = {"pin": int(g[1]), "d": ints(g[2]), "b": ints(g[3])}
            elif key == "t2a":
                s[key] = {"n": int(g[0]), "fc": int(g[1]), "wc": int(g[2]), "st": int(g[3], 16)}
            elif key == "t2b":
                s["t2b"][int(g[0])] = {"d": ints(g[1]), "cyc": ints(g[2]), "hz": ints(g[3])}
            elif key == "t2c":
                s[key] = {"done": g[0] == "true", "wc": ints(g[1]), "hz": ints(g[2]), "cyc": int(g[3]),
                          "ref_hz": int(g[4]), "st": int(g[5], 16), "fc": int(g[6])}
            elif key == "t3":
                s[key] = {"st": int(g[0], 16), "ot": int(g[1]), "cyc": int(g[2]), "wcnt": int(g[3]),
                          "tog": ints(g[4])}
            elif key == "t3s":
                s[key] = {"s0": ints(g[0]), "s1": ints(g[1])}
            elif key == "t3c":
                s[key] = {"cap": ints(g[0]), "raw": ints(g[1])}
            elif key == "tests":
                s[key] = {"ab": int(g[0]), "done": int(g[1]), "id": g[2] == "true", "tb": g[3] == "true",
                          "us": int(g[4]), "restored": g[5] == "true"}
            elif key == "sum":
                s[key] = g[0]
            elif key == "end":
                s[key] = {"restored": g[0] == "true"}
            break
    out["s11"] = s
    return out


def t0_diagnose11(addrs, words):
    """T0: mismatches [(addr, got, want)], per-bit data faults, and the
    address-line explanations that fit every mismatch."""
    bad = [(a, w, model11(a)) for a, w in zip(addrs, words) if model11(a) is not None and w != model11(a)]
    data = {}
    for i in range(16):
        ones = [w >> i & 1 for a, w in zip(addrs, words) if model11(a) is not None]
        want = [model11(a) >> i & 1 for a in addrs if model11(a) is not None]
        if ones == want:
            continue
        if all(v == 0 for v in ones):
            data[i] = "stuck 0"
        elif all(v == 1 for v in ones):
            data[i] = "stuck 1"
        else:
            data[i] = f"{sum(o != x for o, x in zip(ones, want))} wrong"
    # Data swaps: bits i, j exchanged in every mismatching word.
    swaps = []
    if bad:
        for i in range(16):
            for j in range(i + 1, 16):
                def sw(v):
                    bi, bj = v >> i & 1, v >> j & 1
                    return v & ~((1 << i) | (1 << j)) | bi << j | bj << i
                if all(sw(want) == got for _, got, want in bad):
                    swaps.append(f"D{i}<->D{j}")
    # Address faults: A(b+1) stuck at v, or A(b1+1) <-> A(b2+1), fitting
    # every read (the good ones too).
    addr = []
    if bad:
        for b in range(8):
            for v in (0, 1):
                def f(a):
                    return a & ~(1 << b) | v << b
                if all(model11(f(a)) == w for a, w in zip(addrs, words) if model11(f(a)) is not None) \
                        and all(model11(f(a)) is not None for a, _, _ in bad):
                    addr.append(f"A{b + 1} stuck {v}")
        for b1 in range(8):
            for b2 in range(b1 + 1, 8):
                def g(a):
                    x, y = a >> b1 & 1, a >> b2 & 1
                    return a & ~((1 << b1) | (1 << b2)) | x << b2 | y << b1
                if all(model11(g(a)) == w for a, w in zip(addrs, words) if model11(g(a)) is not None) \
                        and all(model11(g(a)) is not None for a, _, _ in bad):
                    addr.append(f"A{b1 + 1}<->A{b2 + 1}")
    return bad, data, swaps, addr


def check11(attempts, tab, log, balls=None):
    """[(name, verdict, detail)], verdict PASS / FAIL / INFO / SKIP."""
    balls = balls or {}
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    def skip(name, detail):
        res.append((name, "SKIP", detail))

    s = log["s11"]
    fail = gate9(attempts, log["attempts"])
    g = log.get("gate")
    add("gate", fail == 0 and g is not None and g.get("fail") == 0,
        f"recomputed fail={fail}, line fail={None if g is None else g.get('fail')}")
    scan = tab["scan"]
    c = s.get("cfg")
    add("cfg", c is not None and c["len"] == scan["len"] and c["ck"] == scan["cksum"] and c["pred"] == scan["done_clk"]
        and c["t0n"] == len(tab["t0"]) and c["ntest"] == len(tab["tl"]),
        "firmware SCAN / T0 / TEST_LINES = sweep11.rs" if c else "no s11 cfg line")
    b = s.get("bus")
    if b:
        add("bus touch", b["touch"] == b["drive"], f"drive={b['drive']} touch={b['touch']}")
    ld = s.get("load")
    if ld is None:
        add("load", False, "no s11 load line" + (f" (skipped: {log['skip9']})" if log.get("skip9") else ""))
    else:
        add("load: CONF_DONE", ld["r"] == 1 and ld["dok"] and abs(ld["clk"] - scan["done_clk"]) <= 8,
            f"r={ld['r']} clk={ld['clk']} pred={scan['done_clk']} ({ld['clk'] - scan['done_clk']:+d})")
        add("load: rest + extra clocks", ld["rc"] == 1 and ld["xc"] == 1, f"rc={ld['rc']} xc={ld['xc']}")
        add("load: tests ran", ld["meas"] and ld["line"] == 3, f"meas={ld['meas']} line={ld['line']}")
        add("load: no trip", not ld["tripped"] and not ld["htrip"],
            f"tripped={ld['tripped']} htrip={ld['htrip']} hold_us={ld['hold_us']}")
    ts = s.get("tests")
    if ts:
        add("tests: no abort", ts["ab"] == 0, f"ab={ts['ab']} ({AB11.get(ts['ab'], '?')}) done={ts['done']:#x}")
        add("tests: lines restored", ts["restored"], "")
        add("time base (DWT)", ts["tb"], "")
    elif ld and ld["meas"]:
        add("tests line", False, "no s11 tests line")

    # T0
    t0 = s.get("t0")
    if t0 is None:
        skip("T0", "no t0 line")
    else:
        add("T0: address table", t0["a"] == tab["t0"][:t0["n"]] and t0["n"] == len(tab["t0"]),
            f"n={t0['n']} of {len(tab['t0'])}")
        bad, data, swaps, addr = t0_diagnose11(t0["a"], t0["w"])
        add("T0: ID words (0x00, 0x05)", t0["id"], "")
        add("T0: every word as modelled", not bad,
            "; ".join(f"{a:#04x} got {w:#06x} want {x:#06x}" for a, w, x in bad[:12])
            + (f" (+{len(bad) - 12})" if len(bad) > 12 else ""))
        for i in range(16):
            add(f"T0: D{i}", i not in data, data.get(i, ""))
        if swaps:
            info("T0: data swaps that explain it", ", ".join(swaps))
        if bad:
            info("T0: address faults that explain it", ", ".join(addr) or "none of the single faults")
        add("T0: samples stable", t0["unst"] == 0, f"unstable reads {t0['unst']}")

    # T1
    tb = s.get("t1base")
    if tb is None:
        skip("T1", "no t1 base line")
    else:
        base = tb["base"]
        clk_seen = set()
        for n in range(NRAW11):
            addr = RAW0_11 + n
            for i, what in BUS_RAW11.items():
                if i // 16 != n:
                    continue
                want = (addr >> what & 1) if what < 8 else 0
                nm = f"A{what + 1}" if what < 8 else ("NCS3" if what == 8 else "NRD")
                got = base[n] >> (i % 16) & 1
                add(f"T1: {nm} on raw {i} ({balls.get(i, '?')}) during the read of {addr:#04x}", got == want,
                    f"read {got}, want {want}")
        for k, t in enumerate(tab["tl"]):
            r = s["t1"].get(k)
            if r is None:
                add(f"T1: {t['name']}", False, "not measured")
                continue
            bits = [i for i in bits_of([d & ~b & 0xFFFF for d, b in zip(r["d"], r["b"])]) if i not in CLOCK_RAW11]
            noise = [i for i in bits_of(r["b"]) if i not in CLOCK_RAW11]
            clk = [i for i in bits_of([d | b for d, b in zip(r["d"], r["b"])]) if i in CLOCK_RAW11]
            if clk:
                clk_seen.update(clk)
            want = RAW_EXTRA11.get(t["name"], [] if t["raw"] is None else [t["raw"]])
            where = ", ".join(f"{i} ({balls.get(i, '?')})" for i in bits) or "no ball"
            add(f"T1: {t['name']} -> {t['ball'] if t['raw'] is not None else 'no ball'}", bits == want,
                f"changed: {where}" + (f"; noise (changed back too): {noise}" if noise else "")
                + ("; PA21 reaches both H15 and H16 (board fact, T2c)" if t["name"] in RAW_EXTRA11 else ""))
        if clk_seen:
            info("T1: clock bits J2 (15) / J1 (16) excluded", f"free-running 11.2896 MHz seen on raw {sorted(clk_seen)}; "
                 f"unstable reads {tb['unst']} counted as clock noise")
        else:
            add("T1: samples stable", tb["unst"] == 0, f"unstable reads {tb['unst']}")

    # T2
    a = s.get("t2a")
    if a is None:
        skip("T2a", "not run (ID not read, or aborted)")
    else:
        add("T2a: H16 free-running count", a["n"] == T2A_PULSES11 and a["fc"] == T2A_PULSES11,
            f"pulses {a['n']}, fc {a['fc']} (want {T2A_PULSES11})")
        add("T2a: H16 windowed count", T2A_PULSES11 - 8 <= a["wc"] <= T2A_PULSES11,
            f"wc {a['wc']} (model {T2A_PULSES11 - T2A_LAG11})")
        add("T2a: window running, not done", a["st"] & 0x18 == 0x08 and a["st"] & 0xF000 == 0x5000,
            f"status {a['st']:#06x}")
    if not s["t2b"]:
        skip("T2b", "no t2b lines")
    else:
        hz = {ci: sorted(r["hz"][ci] for r in s["t2b"].values()) for ci in range(8)}
        med = {ci: v[len(v) // 2] for ci, v in hz.items()}
        info("T2b: free-running Hz (median of reps)", ", ".join(f"{CLOCKS11[ci]} {med[ci]}" for ci in range(8)))
        j = [ci for ci in range(8) if abs(med[ci] - J2_HZ11) <= J2_HZ11 * FREQ_TOL11]
        add("T2b: 11.2896 MHz on J2 or J1", any(CLOCKS11[ci] in ("J2", "J1") for ci in j),
            "on " + (", ".join(CLOCKS11[ci] for ci in j) or "no clock"))
        add("T2b: H16 idle (PA21 not clocked)", med[5] == 0, f"H16 {med[5]} Hz")
    c2 = s.get("t2c")
    if c2 is None:
        skip("T2c", "not run")
    else:
        add("T2c: window done", c2["done"], f"status {c2['st']:#06x}")
        add("T2c: H16 windowed count = 2^22", c2["wc"][5] == WIN11, f"wc {c2['wc'][5]}")
        add("T2c: PCK0 by the DWT = 48 MHz", abs(c2["ref_hz"] - PCK0_HZ11) <= PCK0_HZ11 * REF_TOL11,
            f"ref_hz {c2['ref_hz']}")
        info("T2c: windowed Hz", ", ".join(f"{CLOCKS11[ci]} {c2['hz'][ci]}" for ci in range(8)))
        j = [ci for ci in range(8) if abs(c2["hz"][ci] - J2_HZ11) <= J2_HZ11 * FREQ_TOL11]
        add("T2c: 11.2896 MHz on J2 or J1", any(CLOCKS11[ci] in ("J2", "J1") for ci in j),
            "on " + (", ".join(CLOCKS11[ci] for ci in j) or "no clock"))

    # T3
    t3 = s.get("t3")
    if t3 is None:
        skip("T3", "not run")
    else:
        want = T3_OBS_MS11 * PCK0_HZ11 // 1000
        add("T3: oticks = 3 s x 48 MHz", abs(t3["ot"] - want) <= want * OT_TOL11, f"oticks {t3['ot']} (want ~{want})")
        add("T3: observation off at the reads", t3["st"] & 0x24 == 0, f"status {t3['st']:#06x}")
        names = [n for n, _ in tab["dc"]]
        tog = dict(zip(names, t3["tog"]))
        for n in DC_OUT_ONLY11:
            add(f"T3: {n} quiet (drive output)", tog.get(n) == 0, f"toggles {tog.get(n)}")
        info("T3: toggles", ", ".join(f"{n} {v}" for n, v in tog.items() if v) or "none")
        info("T3: CS0 WRn falls (wcnt)", f"{t3['wcnt']} (captures {t3['st'] >> 8 & 15})")
        cap_n = t3["st"] >> 8 & 15
        add("T3: captures = min(wcnt, 8)", cap_n == min(t3["wcnt"], 8), f"cap_n {cap_n} wcnt {t3['wcnt']}")
        ss = s.get("t3s")
        if ss:
            lv = []
            for n, ri in tab["dc"]:
                s0 = ss["s0"][ri // 16] >> (ri % 16) & 1
                s1 = ss["s1"][ri // 16] >> (ri % 16) & 1
                lv.append(f"{n}={'T' if s0 and s1 else ('0' if s0 else ('1' if s1 else '-'))}")
            info("T3: DC levels while armed (0 / 1 / T both)", " ".join(lv))
            for n in DC_OUT_ONLY11:
                ri = dict(tab["dc"])[n]
                both = ss["s0"][ri // 16] >> (ri % 16) & 1 and ss["s1"][ri // 16] >> (ri % 16) & 1
                add(f"T3: {n} one level only", not both, "")
        cc = s.get("t3c")
        if cc and cap_n:
            info("T3: captures (data, {CSn1,A2..0})",
                 ", ".join(f"{cc['cap'][2 * k]:#06x}/{cc['cap'][2 * k + 1] & 15:x}" for k in range(cap_n)))
    e = s.get("end")
    add("end: drive lines restored", e is not None and e["restored"], "" if e else "no s11 end line")
    end = log.get("end")
    add("end: nCONFIG low, restored", end is not None and end.get("ncfg_low") and end.get("restored"),
        "" if end else "no end line")
    return res


def main_sweep11(attempts, tab, log, strict=False, scan_csv=SCAN_CSV):
    scan = tab["scan"]
    print(f"sweep 11 (Run 3): the scan core, len {scan['len']} sha256 {scan['sha256'][:8]} "
          f"CONF_DONE predicted {scan['done_clk']} (header bits {scan['hdr_bits']} - 17)")
    print(f"T0: {len(tab['t0'])} reads; T1: {len(tab['tl'])} test lines: "
          + ", ".join(f"{t['name']}->{t['ball']}" for t in tab["tl"]))
    if log is None:
        return 0
    balls = load_balls11(scan_csv)
    res = check11(attempts, tab, log, balls)
    for name, v, detail in res:
        print(f"{v:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    print(f"summary: {npass} pass, {nfail} fail, {sum(v == 'SKIP' for _, v, _ in res)} skipped"
          + (f"; firmware: {log['s11']['sum']}" if log["s11"].get("sum") else ""))
    return 1 if strict and nfail else 0


# ---- sweep 12: Run A, the scan2 variants (input only) ------------------------------


TABLE12 = os.path.join(REPO, "common", "psload", "src", "sweep12.rs")
VAR12_RE = re.compile(r"Variant \{ v: (\d+), len: (\d+), cksum: (\d+), sha256: \"([0-9a-f]+)\", hdr_bits: (\d+), "
                      r"ff_tail: (\d+), done_clk: (\d+), pre_nibs: (\d+), base_nib: (\d+) \}")
PLAN12_RE = re.compile(r"pub const READ_PLAN: \[\(u8, u8\); \d+\] = \[(.*?)\];")
G_ID12 = 0x5C21
G_WIN_LOG2_12 = 28
GST12 = {"clr": 0xA009, "rdy": 0xA000, "run": 0xA092, "frz": 0xA0E2}
SIG12 = ("B4", "RDn", "CSn1", "CSn0", "WRn", "DMACKn", "RSTn", "C4")
AGE_BINS12 = ("0", "1", "2", "3", "4-7", "8-15", "16-63", ">=64")
WIDTH_BINS12 = ("1", "2", "3-4", "5-8", "9-16", "17-64", "65-1024", ">1024")
BIN_ALTSTATUS12 = 22
# Item pointers (region * 32 + entry), as tb_scan2.v.
R_H12, R_E12, R_DB12, R_DR12, R_GR12, R_GW12, R_X12 = 0, (32, 64, 96, 128), 160, 192, 224, 256, 288
H1_SHORT_PCT12, H1_COIN_PCT12 = 90, 90
HALF_TICK_NS12 = 1e9 / 96e6
TICK_NS12 = 1e9 / 48e6
MCK12 = 96_000_000
V12 = {0: "none", 1: "H1", 2: "H2", 3: "H3"}
AB12 = {**AB11, 6: "T0 did not match (variant not tested further)", 7: "g1x ID / status not as modelled",
        8: "PCK0 did not come up", 9: "the g1x window did not freeze in time"}
# Run 4 plan 2.2: the levels expected in v1 (no FPGA pull) from the host side.
EXPECT_V1_12 = {"INTRQ": "0", "DMARQ": "0", "IORDY": "1"}
DRIVEN12 = ("ADDR0", "ADDR1", "ADDR2", "CSn0", "CSn1", "RDn", "WRn", "DMACKn", "RSTn")


def parse_table12(path=TABLE12):
    """sweep12.rs: VARIANTS, READ_PLAN."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    var = []
    for g in VAR12_RE.findall(text):
        v = [int(x) if i != 3 else x for i, x in enumerate(g)]
        var.append(dict(zip(("v", "len", "cksum", "sha256", "hdr_bits", "ff_tail", "done_clk", "pre_nibs",
                             "base_nib"), v)))
    if len(var) != 3 or [v["v"] for v in var] != [0, 1, 2]:
        raise ValueError(f"{path}: could not read VARIANTS")
    m = PLAN12_RE.search(text)
    if not m:
        raise ValueError(f"{path}: no READ_PLAN")
    plan = [(int(a), int(b)) for a, b in re.findall(r"\((\d+), (\d+)\)", m.group(1))]
    return {"var": var, "plan": plan}


def r12(name, *fields):
    return re.compile(rf"PF s12 {name} " + " ".join(fields))


_N, _B, _X, _L = r"(\d+)", r"(\w+)", r"0x([0-9a-fA-F]+)", r"\[(.*?)\]"
S12 = {
    "cfgv": r12("cfg", f"v={_N}", f"len={_N}", f"ck={_N}", f"pred={_N}", f"tol={_N}", f"pre={_N}", f"base={_N}"),
    "cfg": r12("cfg", f"lz={_N}", f"pre1={_N}", f"pre2={_N}", f"hold_ms={_N}", f"tests_ms={_N}", f"var_ms={_N}",
               f"budget_ms={_N}", f"limit_ms={_N}", f"win_log2={_N}", f"t0n={_N}", f"nitems={_N}"),
    "load": r12("load", f"v={_N}", f"r={_N}", f"clk={_N}", f"pred={_N}", f"dok={_B}", f"bytes={_N}", f"pad={_N}",
                f"stop={_N}", f"rest={_N}", f"rc={_N}", f"extra={_N}", f"xc={_N}", f"hold_us={_N}",
                f"tripped={_B}", f"htrip={_B}", f"ms={_N}", f"meas={_B}", f"line={_N}", f"post={_L}"),
    "nostart": re.compile(r"PF s12 v v=(\d+) not started: left_ms=(\d+) need_ms=(\d+)"),
    "t0": r12("t0", f"v={_N}", f"n={_N}", f"nbad={_N}", f"dbits={_X}", f"unst={_N}", f"id={_B}", f"w={_L}"),
    "g1x": r12("g1x", f"v={_N}", f"id={_X}", f"win={_N}", f"st0={_X}", f"clr={_X}", f"rdy={_X}", f"arm={_X}",
               f"run={_X}", f"frz={_X}", f"polls={_N}", f"cyc={_N}", f"stopped={_B}", f"ptr={_N}", f"unst={_N}"),
    "g": r12("g", f"v={_N}", f"reg={_N}", f"w={_L}"),
    "t3": r12("t3", f"v={_N}", f"st={_X}", f"ot={_N}", f"cyc={_N}", f"wcnt={_N}", f"tog={_L}"),
    "t3s": r12("t3", f"v={_N}", f"s0={_L}", f"s1={_L}"),
    "t3c": r12("t3", f"v={_N}", f"cap={_L}", f"raw={_L}"),
    "sum": re.compile(r"PF s12 sum v=(\d+) (.*)"),
    "tests": r12("tests", f"v={_N}", f"ab={_N}", f"done={_N}", f"id={_B}", f"tb={_B}", f"us={_N}",
                 f"restored={_B}"),
    "run": r12("run", f"nvar={_N}", f"nmeas={_N}", f"stop={_N}", f"tripped={_B}", f"htrip={_B}", f"ms={_N}"),
    "end": re.compile(r"PF s12 end restored=(\w+)"),
}


def parse_log12(text):
    """parse_log9 (gate, header, end), sweep 11's bus line, the sweep-12
    lines per variant (g1x items keyed by pointer)."""
    out = parse_log9(text)
    s = {"cfgv": {}, "v": {}}
    for line in text.splitlines():
        m = S11["bus"].search(line)
        if m:
            g = m.groups()
            s["bus"] = {"drive": ints(g[5]), "touch": ints(g[6])}
            continue
        for key, rx in S12.items():
            m = rx.search(line)
            if not m:
                continue
            g = m.groups()
            tf = lambda x: x == "true"  # noqa: E731
            if key == "cfgv":
                s["cfgv"][int(g[0])] = dict(zip(("len", "ck", "pred", "tol", "pre", "base"), map(int, g[1:])))
            elif key == "cfg":
                s["cfg"] = dict(zip(("lz", "pre1", "pre2", "hold_ms", "tests_ms", "var_ms", "budget_ms", "limit_ms",
                                     "win_log2", "t0n", "nitems"), map(int, g)))
            elif key in ("run", "end"):
                if key == "run":
                    s["run"] = {"nvar": int(g[0]), "nmeas": int(g[1]), "stop": int(g[2]), "tripped": tf(g[3]),
                                "htrip": tf(g[4]), "ms": int(g[5])}
                else:
                    s["end"] = {"restored": tf(g[0])}
            else:
                v = s["v"].setdefault(int(g[0]), {"g": {}})
                g = g[1:]
                if key == "load":
                    v["load"] = {"r": int(g[0]), "clk": int(g[1]), "pred": int(g[2]), "dok": tf(g[3]),
                                 "rc": int(g[8]), "xc": int(g[10]), "hold_us": int(g[11]), "tripped": tf(g[12]),
                                 "htrip": tf(g[13]), "ms": int(g[14]), "meas": tf(g[15]), "line": int(g[16]),
                                 "post": ints(g[17])}
                elif key == "nostart":
                    v["nostart"] = {"left_ms": int(g[0]), "need_ms": int(g[1])}
                elif key == "t0":
                    v["t0"] = {"n": int(g[0]), "nbad": int(g[1]), "dbits": int(g[2], 16), "unst": int(g[3]),
                               "id": tf(g[4]), "w": ints(g[5])}
                elif key == "g1x":
                    v["g1x"] = {"id": int(g[0], 16), "win": int(g[1]), "st0": int(g[2], 16), "clr": int(g[3], 16),
                                "rdy": int(g[4], 16), "arm": int(g[5], 16), "run": int(g[6], 16),
                                "frz": int(g[7], 16), "polls": int(g[8]), "cyc": int(g[9]), "stopped": tf(g[10]),
                                "ptr": int(g[11]), "unst": int(g[12])}
                elif key == "g":
                    v["g"][int(g[0])] = ints(g[1])
                elif key == "t3":
                    v["t3"] = {"st": int(g[0], 16), "ot": int(g[1]), "cyc": int(g[2]), "wcnt": int(g[3]),
                               "tog": ints(g[4])}
                elif key == "t3s":
                    v["t3s"] = {"s0": ints(g[0]), "s1": ints(g[1])}
                elif key == "t3c":
                    v["t3c"] = {"cap": ints(g[0]), "raw": ints(g[1])}
                elif key == "sum":
                    v["sum"] = g[0]
                elif key == "tests":
                    v["tests"] = {"ab": int(g[0]), "done": int(g[1]), "id": tf(g[2]), "tb": tf(g[3]),
                                  "us": int(g[4]), "restored": tf(g[5])}
            break
    out["s12"] = s
    return out


def items12(regions, plan):
    """{ptr: value} from the per-region lines (None if a region is missing
    or short)."""
    g = {}
    for region, n in plan:
        w = regions.get(region)
        if w is None or len(w) != n:
            return None
        for e, x in enumerate(w):
            g[region * 32 + e] = x
    return g


def summary12(g):
    """psload::sweep12::summarize on {ptr: value}."""
    def h(base):
        return [g.get(base + i, 0) for i in range(8)]
    w = h(R_DB12)
    nb = g[R_H12 + 0]
    s = {"b4_rises": nb, "b4_async": g[R_X12 + 1], "short": w[0] + w[1], "long": w[6] + w[7],
         "coin_rd": sum(h(R_E12[0])[:4]) + sum(h(R_E12[1])[:4]),
         "coin_cs": sum(h(R_E12[2])[:4]) + sum(h(R_E12[3])[:4]),
         "rd_falls": g[R_H12 + 9],
         "rd_alt": g[R_GR12 + BIN_ALTSTATUS12],
         "rd_other": sum(g[R_GR12 + e] for e in range(32) if e != BIN_ALTSTATUS12),
         "wr_all": sum(g[R_GW12 + e] for e in range(32))}
    if nb == 0:
        v = 0
    elif g[R_H12 + 16] == 0 and g[R_H12 + 19] == 0:
        v = 2
    elif s["short"] * 100 >= nb * H1_SHORT_PCT12 and s["coin_rd"] * 100 >= nb * H1_COIN_PCT12:
        v = 1
    else:
        v = 3
    s["verdict"] = v
    return s


def bin_name12(e):
    """{CSn0, CSn1, A2, A1, A0} of a protocol bin."""
    return f"CSn0={e >> 4 & 1} CSn1={e >> 3 & 1} A={e & 7}"


def dc_levels12(tab11, v):
    """{DC name: '0' / '1' / 'T' (both) / '-'} from the scan T3 seen words."""
    ss = v.get("t3s")
    if not ss:
        return None
    lv = {}
    for n, ri in tab11["dc"]:
        s0 = ss["s0"][ri // 16] >> (ri % 16) & 1
        s1 = ss["s1"][ri // 16] >> (ri % 16) & 1
        lv[n] = "T" if s0 and s1 else ("0" if s0 else ("1" if s1 else "-"))
    return lv


def check12(attempts, tab, tab11, log, win_log2=G_WIN_LOG2_12):
    """[(name, verdict, detail)] and the B4 verdict; verdict PASS / FAIL /
    INFO / SKIP."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    s = log["s12"]
    fail = gate9(attempts, log["attempts"])
    g9 = log.get("gate")
    add("gate", fail == 0 and g9 is not None and g9.get("fail") == 0,
        f"recomputed fail={fail}, line fail={None if g9 is None else g9.get('fail')}")
    for var in tab["var"]:
        c = s["cfgv"].get(var["v"])
        add(f"cfg v{var['v']}", c is not None and c["len"] == var["len"] and c["ck"] == var["cksum"]
            and c["pred"] == var["done_clk"] and c["pre"] == var["pre_nibs"] and c["base"] == var["base_nib"],
            "firmware VARIANTS = sweep12.rs" if c else "no s12 cfg line")
    c = s.get("cfg")
    add("cfg", c is not None and c["win_log2"] == win_log2 and c["t0n"] == len(tab11["t0"])
        and c["nitems"] == sum(n for _, n in tab["plan"]),
        f"win_log2={c['win_log2']} (want {win_log2}) budget_ms={c['budget_ms']} limit_ms={c['limit_ms']}" if c
        else "no s12 cfg line")
    b = s.get("bus")
    if b:
        add("bus touch", b["touch"] == b["drive"], f"drive={b['drive']} touch={b['touch']}")
    win = 1 << win_log2
    win_s = win / 48e6
    names = [n for n, _ in tab11["dc"]]
    per = {}
    for var in tab["var"]:
        k = var["v"]
        tag = f"v{k}"
        v = s["v"].get(k)
        if v is None or "load" not in v:
            why = f"not started (left_ms={v['nostart']['left_ms']})" if v and "nostart" in v else "no s12 load line"
            add(f"{tag} load", False, why + (f" (gate: {log['skip9']})" if log.get("skip9") else ""))
            continue
        ld = v["load"]
        add(f"{tag} load: CONF_DONE", ld["r"] == 1 and ld["dok"] and abs(ld["clk"] - var["done_clk"]) <= 8,
            f"r={ld['r']} clk={ld['clk']} pred={var['done_clk']} ({ld['clk'] - var['done_clk']:+d})")
        add(f"{tag} load: rest + extra clocks", ld["rc"] == 1 and ld["xc"] == 1, f"rc={ld['rc']} xc={ld['xc']}")
        add(f"{tag} load: tests ran", ld["meas"] and ld["line"] == 3, f"meas={ld['meas']} line={ld['line']}")
        add(f"{tag} load: no trip", not ld["tripped"] and not ld["htrip"],
            f"tripped={ld['tripped']} htrip={ld['htrip']} hold_us={ld['hold_us']} ms={ld['ms']}")
        ts = v.get("tests")
        if ts is None:
            add(f"{tag} tests line", False, "no s12 tests line")
        else:
            add(f"{tag} tests: no abort", ts["ab"] == 0, f"ab={ts['ab']} ({AB12.get(ts['ab'], '?')}) "
                f"done={ts['done']:#x}")
            add(f"{tag} tests: lines restored", ts["restored"], "")
        t0 = v.get("t0")
        if t0 is None:
            add(f"{tag} T0", False, "no t0 line")
            continue
        addrs = tab11["t0"][:t0["n"]]
        bad, data, swaps, addr = t0_diagnose11(addrs, t0["w"])
        add(f"{tag} T0: all {len(tab11['t0'])} words as modelled (ID, walking 1 / 0, one-hot, echo)",
            not bad and t0["n"] == len(tab11["t0"]) and t0["id"],
            f"n={t0['n']}; " + "; ".join(f"{a:#04x} got {w:#06x} want {x:#06x}" for a, w, x in bad[:8])
            + (f" (+{len(bad) - 8})" if len(bad) > 8 else ""))
        if data:
            info(f"{tag} T0: data bits", ", ".join(f"D{i} {d}" for i, d in sorted(data.items())))
        if swaps or (bad and addr):
            info(f"{tag} T0: faults that explain it", ", ".join(swaps + addr))
        add(f"{tag} T0: samples stable", t0["unst"] == 0, f"unstable reads {t0['unst']}")
        gx = v.get("g1x")
        if gx is None:
            info(f"{tag} g1x", "not reached (variant aborted before)")
            continue
        add(f"{tag} g1x: ID 0x5C21, WIN_LOG2", gx["id"] == G_ID12 and gx["win"] == win_log2,
            f"id {gx['id']:#06x} win {gx['win']}")
        for key in ("clr", "rdy", "run", "frz"):
            add(f"{tag} g1x: status {key} = {GST12[key]:#06x}", gx[key] == GST12[key], f"read {gx[key]:#06x}")
        add(f"{tag} g1x: window ran to its end", not gx["stopped"], f"polls {gx['polls']}")
        sec = gx["cyc"] / MCK12
        add(f"{tag} g1x: arm to frozen ~ the window", win_s * 0.99 <= sec <= win_s + 0.35,
            f"{sec:.3f} s (window {win_s:.3f} s, polled every 100 ms)")
        add(f"{tag} g1x: ptr after the readout", gx["ptr"] == tab["plan"][-1][0] * 32 + tab["plan"][-1][1],
            f"ptr {gx['ptr']}")
        add(f"{tag} g1x: item reads stable", gx["unst"] == 0, f"unstable {gx['unst']}")
        g = items12(v["g"], tab["plan"])
        if g is None:
            add(f"{tag} g1x items", False, f"regions logged: {sorted(v['g'])}")
            continue
        # consistency (the testbench's invariants)
        ticks = g[R_X12 + 0]
        add(f"{tag} items: ticks = 2^{win_log2}", ticks == win, f"{ticks}")
        add(f"{tag} items: WIN_LOG2 item", g[R_X12 + 7] == win_log2, f"{g[R_X12 + 7]}")
        lvl = [g[R_H12 + 16 + c] for c in range(4)]
        add(f"{tag} items: level table sums to ticks", sum(lvl) == ticks, f"{lvl}")
        lv_w = g[R_X12 + 6]
        start = [lv_w >> i & 1 for i in range(8)]
        end = [lv_w >> (8 + i) & 1 for i in range(8)]
        rises = [g[R_H12 + i] for i in range(8)]
        falls = [g[R_H12 + 8 + i] for i in range(8)]
        add(f"{tag} items: rises - falls = end - start", all(r - f == e - st for r, f, e, st in
                                                          zip(rises, falls, end, start)),
            ", ".join(f"{n} {r}/{f} {st}->{e}" for n, r, f, st, e in zip(SIG12, rises, falls, start, end)))
        nb = rises[0]
        ages = [[g[base + i] for i in range(8)] for base in R_E12]
        add(f"{tag} items: each coincidence histogram sums to the B4 rises",
            all(sum(a) == nb for a in ages), f"sums {[sum(a) for a in ages]}, rises {nb}")
        wb = [g[R_DB12 + i] for i in range(8)]
        wr = [g[R_DR12 + i] for i in range(8)]
        add(f"{tag} items: B4 / RDn width histograms ~ edges", abs(sum(wb) - nb) <= 1 and abs(sum(wr) - falls[1]) <= 1,
            f"B4 {sum(wb)} vs {nb} rises, RDn {sum(wr)} vs {falls[1]} falls")
        rbins = [g[R_GR12 + e] for e in range(32)]
        wbins = [g[R_GW12 + e] for e in range(32)]
        add(f"{tag} items: read bins = RDn falls, write bins = WRn falls",
            abs(sum(rbins) - falls[1]) <= 1 and abs(sum(wbins) - falls[4]) <= 1,
            f"read bins {sum(rbins)} / {falls[1]}, write bins {sum(wbins)} / {falls[4]}")
        add(f"{tag} items: async RDn falls = sampled +-2", abs(g[R_X12 + 2] - falls[1]) <= 2,
            f"async {g[R_X12 + 2]} sampled {falls[1]}")
        # the measurements (plan 2.1 a..h)
        sm = summary12(g)
        info(f"{tag} (a) edge rates (rises / falls, Hz)",
             ", ".join(f"{n} {r}/{f} ({r / win_s:.0f} Hz)" for n, r, f in zip(SIG12, rises, falls)))
        info(f"{tag} (b) async vs sampled", f"B4 rises async {g[R_X12 + 1]} vs sampled {nb}"
             f" ({'async > sampled: sub-tick glitches' if g[R_X12 + 1] > nb + 2 else 'about equal'}); "
             f"RDn falls async {g[R_X12 + 2]} vs sampled {falls[1]}")
        b4hi, rdlo = lvl[2] + lvl[3], lvl[0] + lvl[2]
        info(f"{tag} (c) duty", f"B4 high {b4hi} ticks ({100 * b4hi / ticks:.4f} %, "
             f"{b4hi / nb if nb else 0:.2f} per rise); RDn low {rdlo} ticks ({100 * rdlo / ticks:.3f} %)")
        info(f"{tag} (d) B4 high width (ticks)", ", ".join(f"{b}:{x}" for b, x in zip(WIDTH_BINS12, wb)))
        info(f"{tag} (d) RDn low width (ticks)", ", ".join(f"{b}:{x}" for b, x in zip(WIDTH_BINS12, wr)))
        for nm, a in zip(("RDn fall", "RDn rise", "CSn1 fall", "CSn1 rise"), ages):
            info(f"{tag} (e) B4 rise age since {nm} (ticks)", ", ".join(f"{b}:{x}" for b, x in zip(AGE_BINS12, a)))
        info(f"{tag} (e) RDn falls with a B4 rise within 4 ticks", f"{g[R_H12 + 20]} of {falls[1]}")
        info(f"{tag} (f) level table {{B4, RDn}} 00 / 01 / 10 / 11", " / ".join(str(x) for x in lvl))
        info(f"{tag} (g) reads (RDn fall + 2 ticks)", f"AltStatus bin ({bin_name12(BIN_ALTSTATUS12)}) "
             f"{sm['rd_alt']}, other bins {sm['rd_other']}; still low at +2: {g[R_H12 + 21]}")
        for e in range(32):
            if e != BIN_ALTSTATUS12 and rbins[e]:
                info(f"{tag} (g) NEW read bin {e} ({bin_name12(e)})", f"{rbins[e]} reads")
            if wbins[e]:
                info(f"{tag} (g) NEW write bin {e} ({bin_name12(e)})", f"{wbins[e]} writes")
        d = g[R_X12 + 5]
        info(f"{tag} (g) DATA during reads AND / OR", f"{d & 0xFFFF:#06x} / {d >> 16:#06x}"
             + (" (no read)" if d == 0x0000FFFF else ""))
        lo, per_ = g[R_X12 + 3], g[R_X12 + 4]
        if lo & 0xFFFF != 0xFFFF:
            info(f"{tag} (h) RDn timing", f"low {lo & 0xFFFF}..{lo >> 16} half-ticks "
                 f"({(lo & 0xFFFF) * HALF_TICK_NS12:.0f}..{(lo >> 16) * HALF_TICK_NS12:.0f} ns), period "
                 f"{per_ & 0xFFFF}..{per_ >> 16} half-ticks ({(per_ & 0xFFFF) * HALF_TICK_NS12:.0f}.."
                 f"{(per_ >> 16) * HALF_TICK_NS12:.0f} ns)")
        else:
            info(f"{tag} (h) RDn timing", "no RDn pulse in the window")
        info(f"{tag} verdict (B4 alone)", f"{V12[sm['verdict']]}: rises {nb}, short {sm['short']}, long "
             f"{sm['long']}, coincident with RDn {sm['coin_rd']}, with CSn1 {sm['coin_cs']}")
        info(f"{tag} signal levels start / end", " ".join(f"{n}={st}/{e}" for n, st, e in zip(SIG12, start, end)))
        # scan T3 over the same window
        t3 = v.get("t3")
        lv = dc_levels12(tab11, v)
        if t3:
            want = t3["cyc"] // 2
            add(f"{tag} T3: oticks = the observation at 48 MHz", abs(t3["ot"] - want) <= max(want // 100, 100),
                f"oticks {t3['ot']} (MCU cycles / 2 = {want})")
            add(f"{tag} T3: observation off at the reads", t3["st"] & 0x24 == 0, f"status {t3['st']:#06x}")
            tog = dict(zip(names, t3["tog"]))
            info(f"{tag} T3: toggles", ", ".join(f"{n} {x}" for n, x in tog.items() if x) or "none")
        if lv:
            info(f"{tag} T3: DC levels (0 / 1 / T both)", " ".join(f"{n}={x}" for n, x in lv.items()))
        per[k] = {"g": g, "sum": sm, "start": start, "end": end, "lv": lv,
                  "tog": dict(zip(names, t3["tog"])) if t3 else {}}
    run = s.get("run")
    add("run: every variant measured", run is not None and run["nmeas"] == len(tab["var"]) and run["stop"] == 0,
        f"nvar={run['nvar']} nmeas={run['nmeas']} stop={run['stop']} ms={run['ms']}" if run else "no s12 run line")
    e = s.get("end")
    add("end: drive lines restored", e is not None and e["restored"], "" if e else "no s12 end line")
    end = log.get("end")
    add("end: nCONFIG low, restored", end is not None and end.get("ncfg_low") and end.get("restored"),
        "" if end else "no end line")

    # The decision table (Run 4 plan 2.3).
    verdict, why = "incomplete", "not all three variants measured"
    if all(k in per for k in (0, 1, 2)):
        vs = [per[k]["sum"]["verdict"] for k in (0, 1, 2)]
        s1 = per[1]
        v1_solid0 = s1["sum"]["b4_rises"] == 0 and s1["start"][0] == 0 and s1["end"][0] == 0
        v1_quiet = s1["sum"]["b4_rises"] == 0
        if 2 in vs:
            verdict, why = "H2", f"B4 = ~RDn in v{vs.index(2)}: B4 is not INTRQ"
        elif vs[0] == 1 and v1_solid0:
            verdict, why = "H1", "v0 short pulses at RDn edges, v1 (no pull-up) solid 0: INTRQ net, threshold artefact"
        elif vs[0] == 0 and v1_solid0:
            verdict, why = "quiet", "B4 never toggled (not even with the pull-up); rests 0 in v1"
        elif not v1_quiet and vs[1] == 3:
            verdict, why = "H3", f"long / uncorrelated B4 pulses survive v1 ({s1['sum']['b4_rises']} rises): real or foreign"
        elif not v1_quiet:
            verdict, why = "undecided", (f"B4 still pulses in v1 ({V12[vs[1]]}-shaped, {s1['sum']['b4_rises']} rises) "
                                         "without the FPGA pull-up")
        else:
            verdict, why = "undecided", f"v0 {V12[vs[0]]}, v1 B4 rests at {s1['end'][0]}"
        info("verdict per variant", ", ".join(f"v{k} {V12[x]}" for k, x in enumerate(vs)))
        # The v1 load signature of every G1 ball.
        if all(per[k]["lv"] for k in (0, 1, 2)):
            for n in names:
                l0, l1, l2 = (per[k]["lv"][n] for k in (0, 1, 2))
                if l0 == l1 == l2 and l1 in "01":
                    cls = f"solid {l1} in all (driven or pulled by the board)"
                elif l1 == "T":
                    cls = "moves in v1 (driven, or floating)"
                elif l1 in "01" and l0 != l1:
                    cls = f"follows the FPGA pull (v0 {l0}, v1 {l1}): no driver seen"
                else:
                    cls = f"v0 {l0} v1 {l1} v2 {l2}"
                note = ""
                if n in EXPECT_V1_12:
                    note = " [as expected]" if l1 == EXPECT_V1_12[n] else f" [expected {EXPECT_V1_12[n]} in v1]"
                elif n in DRIVEN12 and l1 in "01" and l0 != l1:
                    note = " [NOT PROVEN: a driven net is expected]"
                info(f"v1 signature {n}", f"v0/v1/v2 {l0}/{l1}/{l2}: {cls}{note}")
    ok = verdict in ("H1", "quiet")
    res.append(("B4 verdict", "PASS" if ok else "FAIL", f"{verdict}: {why}"))
    return res, verdict


def main_sweep12(attempts, tab, tab11, log, strict=False, win_log2=G_WIN_LOG2_12):
    print("sweep 12 (Run A): scan2 v0 / v1 / v2, input only; "
          + "; ".join(f"v{v['v']} len {v['len']} sha256 {v['sha256'][:8]} CONF_DONE {v['done_clk']}"
                      for v in tab["var"]))
    if log is None:
        return 0
    res, verdict = check12(attempts, tab, tab11, log, win_log2)
    for name, v, detail in res:
        print(f"{v:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    print(f"summary: {npass} pass, {nfail} fail, {sum(v == 'SKIP' for _, v, _ in res)} skipped; B4 verdict {verdict}")
    return 1 if strict and nfail else 0


# ---- Run B (ps-run4): the v55g load and the gated G1 walk --------------------------

TABLE_R4 = os.path.join(REPO, "common", "psload", "src", "run4.rs")
IMG_R4_RE = re.compile(r"pub const (V55[GS]): Image = Image \{\s*len: (\d+),\s*cksum: (\d+),\s*sha256: \"([0-9a-f]+)\","
                       r"\s*hdr_bits: (\d+),\s*ff_tail: (\d+),\s*done_clk: (\d+),")
WALK_R4_RE = re.compile(r"Ball \{ b: (\d+), name: \"(\w+)\", f256: \"(\w+)\", group: (\d+), rest: (true|false), "
                        r"w: (\w+), n_lvl: (\d+), n_probe: (\d+), n_opp: (\d+), long: (true|false), "
                        r"source: (true|false) \}")
PRE_R4_RE = re.compile(r"pub const PRE_ADDRS: \[u8; (\d+)\] = \[(.*?)\];", re.S)
WCODE_R4 = {"W_0US25": 0, "W_0US5": 1, "W_1US": 2}
# psload::run4 constants (checked against the file in parse_table_r4).
ST_R4 = {"armed": 1 << 0, "driving": 1 << 1, "done": 1 << 2, "expired": 1 << 3, "fault": 1 << 4,
         "master": 1 << 5, "wrap": 1 << 6, "rstn": 1 << 7, "alive": 1 << 8, "core_run": 1 << 9,
         "rst_fell": 1 << 10, "mdrop": 1 << 11}
ST_IDLE_R4 = ST_R4["wrap"] | ST_R4["rstn"] | ST_R4["alive"]
ST_HELD_R4 = ST_IDLE_R4 | ST_R4["master"]
ST_HEALTH_MASK_R4 = 0x0FF0
STAGE_RESET_R4 = 0x001F
LV2_IDLE_R4, LV2_MASK_R4 = 0x8000, 0xFFFE
ID_R4, VER_R4 = 0x5C55, 0x0001
W_PROBE_R4 = 0
NSNAP_W_R4, NSNAP_R4, NSTEP_R4, NSTEP_W_R4 = 10, 6, 3, 5
SN_R4 = {"alt": 0, "rdo": 1, "wr": 2, "dmack": 3, "rst": 4, "intrq": 5, "mis": 6, "valid": 7, "lv0": 8, "lv1": 9}
FIN_R4 = ["st", "f_lo", "f_hi", "f0", "flv0", "flv1", "flv2", "seq", "alt", "rdo", "wr", "dmack", "rst", "intrq",
          "mis", "valid_lo", "valid_hi", "lv2", "id"]
STEP_NAMES_R4 = ["level", "probe 0.25 us", "full"]
# psload::run4 NRESTORE / RS_NEEDED / RS_PASSED: restore j after opposite step j + 1.
NRESTORE_R4, RS_NEEDED_R4, RS_PASSED_R4 = 2, 1, 1 << 4
AB_R4 = {0: "none", 1: "deadline / hold cap tripped", 2: "nSTATUS / CONF_DONE not high", 3: "dead bus (all 0xFFFF)",
         4: "time base", 5: "a drive line was not a plain input at boot", 10: "pre-H16 word wrong",
         11: "PCK0 did not come up", 12: "status / configuration word not as expected", 13: "unstable read",
         14: "ID / version changed", 15: "DC_RSTn low or fell", 16: "a ball not at its rest level",
         17: "G0: no AltStatus polling, or other bus traffic", 18: "staging / active words wrong",
         19: "ARM refused", 20: "FAULT latched", 21: "engine expired before N", 22: "pulse count != N",
         23: "pad did not follow every pulse", 24: "mismatching sample", 25: "engine hang (STOP sent)",
         26: "command not whitelisted"}
REF_R4 = {0: "ok", 1: "no master", 2: "DC_RSTn low", 3: "bad ball / empty mask", 4: "ball faulted",
          5: "level mismatch", 6: "already armed", 7: "H16 not alive"}


def parse_table_r4(path=TABLE_R4):
    """run4.rs: V55G, WALK, PRE_ADDRS."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    imgs = {}
    for m in IMG_R4_RE.finditer(text):
        g = m.groups()
        imgs[g[0].lower()] = dict(zip(("len", "cksum", "sha256", "hdr_bits", "ff_tail", "done_clk"),
                                      [int(x) if i != 2 else x for i, x in enumerate(g[1:])]))
        imgs[g[0].lower()]["name"] = g[0].lower()
    if "v55g" not in imgs:
        raise ValueError(f"{path}: could not read V55G")
    img = imgs["v55g"]
    walk = []
    for g in WALK_R4_RE.findall(text):
        walk.append({"b": int(g[0]), "name": g[1], "f256": g[2], "group": int(g[3]), "rest": g[4] == "true",
                     "w": WCODE_R4[g[5]], "n_lvl": int(g[6]), "n_probe": int(g[7]), "n_opp": int(g[8]),
                     "long": g[9] == "true", "source": g[10] == "true"})
    if len(walk) != 24 or sorted(e["b"] for e in walk) != list(range(24)):
        raise ValueError(f"{path}: could not read WALK (24 balls)")
    m = PRE_R4_RE.search(text)
    if not m:
        raise ValueError(f"{path}: no PRE_ADDRS")
    pre = [int(x, 16) for x in re.findall(r"0x([0-9A-Fa-f]+)", m.group(2))]
    for name, want in (("ST_HEALTH_MASK", "0x0FF0"), ("STAGE_RESET", "0x001F"), ("ID_WORD", "0x5C55")):
        if not re.search(rf"pub const {name}: u16 = {want};", text):
            raise ValueError(f"{path}: {name} is not {want} (update psmodel)")
    return {"img": img, "imgs": imgs, "walk": walk, "pre": pre}


def img_of_log_r4(tab, log):
    """The FPGA image a run loaded, from its PF r4 cfg line (len, cksum):
    v55g, or v55s (ps-v55s); v55g if there is no such line."""
    c = (log or {}).get("r4", {}).get("cfg") if log else None
    for im in (tab.get("imgs") or {}).values():
        if c and c["len"] == im["len"] and c["ck"] == im["cksum"]:
            return im
    return tab["img"]


def pre_model_r4(a):
    if a == 0x00:
        return ID_R4
    if a == 0x01:
        return VER_R4
    if a == 0x02 or a >= 0x40:
        return 0
    if 0x1D <= a <= 0x1F or 0x28 <= a <= 0x2F:
        return 0xA500 | a
    if 0x30 <= a <= 0x3F:
        return 1 << (a & 15)
    return None


def lvl_bit_r4(b):
    return 16 + b if b <= 2 else (b - 3 if b <= 18 else b)


def is_data_r4(b):
    return 3 <= b <= 18


def steps_r4(e):
    """(mode, W, N-1) of the level, probe and full steps."""
    return [(1, e["w"], e["n_lvl"]), (2, W_PROBE_R4, e["n_probe"]), (2, e["w"], e["n_opp"])]


def rest_words_r4(walk):
    v = 0
    for e in walk:
        if e["rest"]:
            v |= 1 << lvl_bit_r4(e["b"])
    return v & 0xFFFF, v >> 16


def health_r4(st):
    if st & ST_R4["fault"]:
        return 20
    if not st & ST_R4["rstn"] or st & ST_R4["rst_fell"]:
        return 15
    if st & ST_HEALTH_MASK_R4 != ST_HELD_R4 & ST_HEALTH_MASK_R4:
        return 12
    return None


def judge_r4(st_arm, st, pulses, follow, mis, n):
    """psload::run4::judge (faults come from the final words)."""
    if st & ST_R4["fault"] or st_arm & ST_R4["fault"]:
        return 20
    if (st_arm >> 12) != 0 or not st_arm & (ST_R4["armed"] | ST_R4["done"]):
        return 19
    h = health_r4(st)
    if h is not None:
        return h
    if st & ST_R4["expired"] or not st & ST_R4["done"] or st & ST_R4["armed"]:
        return 21
    if pulses != n + 1:
        return 22
    if follow != pulses:
        return 23
    if mis != 0:
        return 24
    return 0


def r4re(name, *fields):
    return re.compile(rf"PF r4 {name} " + " ".join(fields))


SR4 = {
    "cfg": r4re("cfg", f"len={_N}", f"ck={_N}", f"pred={_N}", f"tol={_N}", f"lz={_N}", f"hold_ms={_N}",
                f"tests_ms={_N}", f"walk_ms={_N}", f"budget_ms={_N}", f"limit_ms={_N}", f"nball={_N}",
                f"src={_B}", f"npre={_N}"),
    "load": r4re("load", f"r={_N}", f"clk={_N}", f"pred={_N}", f"dok={_B}", f"bytes={_N}", f"pad={_N}",
                 f"stop={_N}", f"rest={_N}", f"rc={_N}", f"extra={_N}", f"xc={_N}", f"hold_us={_N}",
                 f"tripped={_B}", f"htrip={_B}", f"ms={_N}", f"meas={_B}", f"line={_N}", f"post={_L}"),
    "pre": r4re("pre", f"n={_N}", f"bad={_N}", f"unst={_N}", f"h16={_B}", f"w={_L}"),
    "init": r4re("init", f"st_on={_X}", f"st_clr={_X}", f"stage={_X}", f"seq={_X}", f"lv2={_X}", f"flt={_X}",
                 f"held={_X}"),
    "g0": r4re("g0", f"a={_L}", f"b={_L}"),
    # rs / r (the restores) since 2026-11-28; older logs have neither.
    "b": re.compile(r4re("b", f"i={_N}", f"ball={_N}", f"ab={_N}", f"ns={_N}", f"st={_L}", f"s={_L}").pattern
                    + rf"(?: rs={_N} r={_L})?"),
    "fin": r4re("fin", f"n={_N}", f"w={_L}"),
    # so (Run D, ps-run4-srconly) since 2026-11-28; older logs have none.
    "tests": re.compile(r4re("tests", f"ab={_N}", f"done={_N}", f"nball={_N}", f"stop={_N}", f"src={_B}", f"unst={_N}",
                  f"tb={_B}", f"us={_N}", f"restored={_B}").pattern + rf"(?: so={_B})?"),
    "end": re.compile(r"PF r4 end restored=(\w+)"),
}


def parse_log_r4(text):
    """parse_log9 (gate, header, s9 end) and the run-4 lines."""
    out = parse_log9(text)
    s = {"b": {}}
    tf = lambda x: x == "true"  # noqa: E731
    for line in text.splitlines():
        for key, rx in SR4.items():
            m = rx.search(line)
            if not m:
                continue
            g = m.groups()
            if key == "cfg":
                c = dict(zip(("len", "ck", "pred", "tol", "lz", "hold_ms", "tests_ms", "walk_ms", "budget_ms",
                              "limit_ms", "nball"), map(int, g[:11])))
                c["src"] = tf(g[11])
                c["npre"] = int(g[12])
                s["cfg"] = c
            elif key == "load":
                s["load"] = {"r": int(g[0]), "clk": int(g[1]), "pred": int(g[2]), "dok": tf(g[3]), "rc": int(g[8]),
                             "xc": int(g[10]), "hold_us": int(g[11]), "tripped": tf(g[12]), "htrip": tf(g[13]),
                             "ms": int(g[14]), "meas": tf(g[15]), "line": int(g[16]), "post": ints(g[17])}
            elif key == "pre":
                s["pre"] = {"n": int(g[0]), "bad": int(g[1]), "unst": int(g[2]), "h16": tf(g[3]), "w": ints(g[4])}
            elif key == "init":
                s["init"] = dict(zip(("st_on", "st_clr", "stage", "seq", "lv2", "flt", "held"),
                                     (int(x, 16) for x in g)))
            elif key == "g0":
                s["g0"] = (ints(g[0]), ints(g[1]))
            elif key == "b":
                i = int(g[0])
                if i in s["b"]:
                    raise ValueError(f"two PF r4 b lines for walk entry {i}")
                s["b"][i] = {"ball": int(g[1]), "ab": int(g[2]), "ns": int(g[3]), "st": ints(g[4]),
                             "s": ints(g[5]), "rs": None if g[6] is None else int(g[6]),
                             "r": None if g[7] is None else ints(g[7])}
            elif key == "fin":
                w = ints(g[1])
                s["fin"] = dict(zip(FIN_R4, w)) if int(g[0]) == len(w) else {}
                s["fin_n"] = int(g[0])
            elif key == "tests":
                s["tests"] = {"ab": int(g[0]), "done": int(g[1]), "nball": int(g[2]), "stop": int(g[3]),
                              "src": tf(g[4]), "unst": int(g[5]), "tb": tf(g[6]), "us": int(g[7]),
                              "restored": tf(g[8]), "so": g[9] is not None and tf(g[9])}
            elif key == "end":
                s["end"] = {"restored": tf(g[0])}
            break
    out["r4"] = s
    return out


def ab_name_r4(ab):
    return f"ab={ab} ({AB_R4.get(ab, '?')})"


def srconly_r4(log):
    """Run D (ps-run4-srconly, `so=true` on the tests line): only IORDY,
    INTRQ, DMARQ walked; rest checks on the non-DATA balls and DATA[7:0]."""
    return bool((log["r4"].get("tests") or {}).get("so"))


def walked_r4(walk, src, so):
    """psload::run4::walked_in: the WALK indices this build walks."""
    return [i for i, e in enumerate(walk) if (not e["source"] or src) and (not so or e["b"] <= 2)]


def rest_fns_r4(walk, so):
    """(at_rest, not_rest) of psload::run4::rest_ok: with `so` DATA[15:8]
    is not judged."""
    rest0, rest1 = rest_words_r4(walk)
    m0 = 0x00FF if so else 0xFFFF
    judged = [e for e in walk if not (so and 11 <= e["b"] <= 18)]

    def at_rest(sn):
        return sn[SN_R4["lv0"]] & m0 == rest0 & m0 and sn[SN_R4["lv1"]] & 0xFF == rest1

    def not_rest(sn):
        lv = sn[SN_R4["lv1"]] << 16 | sn[SN_R4["lv0"]]
        want = rest1 << 16 | rest0
        return [e["name"] for e in judged if (lv >> lvl_bit_r4(e["b"]) & 1) != (want >> lvl_bit_r4(e["b"]) & 1)]
    return at_rest, not_rest


def check_r4_head(res, attempts, tab, log, nball=None):
    """Run B / C common part: the gate, `PF r4 cfg`, load, pre-H16 words,
    init words, G0 (appends to res). Returns the cfg's src flag."""

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    s = log["r4"]
    img, walk = img_of_log_r4(tab, log), tab["walk"]
    if img.get("name", "v55g") != "v55g":
        info("FPGA image", f"{img['name']} (sha256 {img['sha256'][:8]}, {img['len']} bytes)")
    fail = gate9(attempts, log["attempts"])
    g9 = log.get("gate")
    add("gate", fail == 0 and g9 is not None and g9.get("fail") == 0,
        f"recomputed fail={fail}, line fail={None if g9 is None else g9.get('fail')}")
    c = s.get("cfg")
    add("cfg", c is not None and c["len"] == img["len"] and c["ck"] == img["cksum"] and c["pred"] == img["done_clk"]
        and c["nball"] == (len(walk) if nball is None else nball) and c["npre"] == len(tab["pre"]),
        f"len={c['len']} ck={c['ck']} pred={c['pred']} lz={c['lz']} hold_ms={c['hold_ms']} walk_ms={c['walk_ms']} "
        f"limit_ms={c['limit_ms']}" if c else "no r4 cfg line")
    src = bool(c and c["src"])
    if c:
        info("sourcing groups (G1 INTRQ, G2 DMARQ)", "ON (ps-run4-source)" if src else
             "OFF: not walked in this build (ps-run4-source off)")
    ld = s.get("load")
    if ld is None:
        add("load", False, "no r4 load line" + (f" (gate: {log['skip9']})" if log.get("skip9") else ""))
    else:
        add("load: CONF_DONE", ld["r"] == 1 and ld["dok"] and abs(ld["clk"] - img["done_clk"]) <= 8,
            f"r={ld['r']} clk={ld['clk']} pred={img['done_clk']} ({ld['clk'] - img['done_clk']:+d})")
        add("load: rest + extra clocks", ld["rc"] == 1 and ld["xc"] == 1, f"rc={ld['rc']} xc={ld['xc']}")
        add("load: walk ran", ld["meas"] and ld["line"] == 3, f"meas={ld['meas']} line={ld['line']}")
        add("load: no trip", not ld["tripped"] and not ld["htrip"],
            f"tripped={ld['tripped']} htrip={ld['htrip']} hold_us={ld['hold_us']} ms={ld['ms']}")
    p = s.get("pre")
    if p is None:
        add("pre-H16 words", False, "no r4 pre line")
    else:
        bad = [f"{a:#04x}={w:#06x} (want {pre_model_r4(a):#06x})" for a, w in zip(tab["pre"], p["w"])
               if w != pre_model_r4(a)]
        add("pre-H16 words (ID, version, status 0, walking 1, echo, commands -> status)",
            p["n"] == len(tab["pre"]) and not bad and p["bad"] == 0, f"n={p['n']} " + (", ".join(bad) or "all as modelled"))
        add("pre-H16 reads stable", p["unst"] == 0, f"unst={p['unst']}")
        add("status 0 (H16 stopped) before every pre read of 0x40..0xFF", not p["h16"],
            "status was not 0: those reads were not issued" if p["h16"] else "yes")
    ini = s.get("init")
    if ini is None:
        add("init words", False, "no r4 init line")
    else:
        add("status after PCK0 = 0x01c0 (wrapper, DC_RSTn, alive)", ini["st_on"] == ST_IDLE_R4, f"{ini['st_on']:#06x}")
        add("status after clear = 0x01c0", ini["st_clr"] == ST_IDLE_R4, f"{ini['st_clr']:#06x}")
        add("configuration words (staging 0x001f, seq 0, 0x1A = 0x8000, no fault)",
            ini["stage"] == STAGE_RESET_R4 and ini["seq"] == 0 and ini["lv2"] & LV2_MASK_R4 == LV2_IDLE_R4
            and ini["flt"] == 0,
            f"stage={ini['stage']:#06x} seq={ini['seq']:#06x} lv2={ini['lv2']:#06x} flt={ini['flt']:#06x}")
        add("status with R14 held = 0x01e0", ini["held"] == ST_HELD_R4, f"{ini['held']:#06x}")
    at_rest, not_rest = rest_fns_r4(walk, srconly_r4(log))

    g0 = s.get("g0")
    if g0 is None:
        add("G0 baseline", False, "no r4 g0 line")
    else:
        a, b = g0
        add("G0: every ball at rest", at_rest(a) and at_rest(b), ", ".join(not_rest(a) + not_rest(b)) or "all at rest")
        add("G0: AltStatus polling, no other CS read / write / DMACK",
            b[SN_R4["alt"]] > a[SN_R4["alt"]] and b[SN_R4["rdo"]] == b[SN_R4["wr"]] == b[SN_R4["dmack"]] == 0,
            f"alt {a[0]}->{b[0]} rdo={b[1]} wr={b[2]} dmack={b[3]}")
        add("G0: no DC_RSTn fall, no mismatch, nothing compared",
            b[SN_R4["rst"]] == 0 and b[SN_R4["mis"]] == 0 and b[SN_R4["valid"]] == 0,
            f"rst={b[4]} mis={b[6]} valid={b[7]}")
    return src


def check_r4(attempts, tab, log):
    """[(name, verdict, detail)]; verdict PASS / FAIL / INFO / WARN."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    s = log["r4"]
    walk = tab["walk"]
    src = check_r4_head(res, attempts, tab, log)
    so = srconly_r4(log)
    at_rest, not_rest = rest_fns_r4(walk, so)
    if so:
        info("Run D (ps-run4-srconly)", "only IORDY, INTRQ, DMARQ walked; DATA never driven; DATA[15:8] "
             "not judged (floats, drifts)")
        if not src:
            add("Run D: sourcing on", False, "so=true needs src=true")
    upper = []

    # The walk.
    walked = walked_r4(walk, src, so)
    kept = []
    ts = s.get("tests")
    stopped_at = None
    for i in walked:
        e = walk[i]
        tag = f"ball {i} {e['name']} ({e['f256']}, G{e['group']})"
        bl = s["b"].get(i)
        if bl is None:
            if stopped_at is None:
                add(tag, False, "not walked (no r4 b line)")
            else:
                info(tag, f"not walked: the walk stopped at {stopped_at}")
            continue
        add(f"{tag}: g1gate ball index", bl["ball"] == e["b"], f"ball={bl['ball']} (table {e['b']})")
        st, sn = bl["st"], bl["s"]
        snaps = [sn[k:k + NSNAP_W_R4] for k in range(0, len(sn), NSNAP_W_R4)]
        stp = [st[k:k + NSTEP_W_R4] for k in range(0, len(st), NSTEP_W_R4)]
        for k, ((mode, w, n), name) in enumerate(zip(steps_r4(e), STEP_NAMES_R4)):
            if k >= len(stp):
                break
            st_arm, st_end, pulses, follow, mis = stp[k]
            j = judge_r4(st_arm, st_end, pulses, follow, mis, n)
            what = (f"{n + 1} {'reads' if is_data_r4(e['b']) else 'ms' if mode == 1 else 'pulses'}"
                    + ("" if mode == 1 or is_data_r4(e["b"]) else f" of {[0.25, 0.5, 1][w]} us"))
            ref = st_arm >> 12
            add(f"{tag}: {name} step ({what})", j == 0 and len(stp[k]) == NSTEP_W_R4,
                f"arm={st_arm:#06x} ({REF_R4.get(ref, '?')}) end={st_end:#06x} pulses={pulses} follow={follow} "
                f"mis={mis}" + ("" if j == 0 else f": {ab_name_r4(j)}"))
            if k + 2 < len(snaps):
                d0, d1 = snaps[k + 1], snaps[k + 2]
                info(f"{tag}: {name} step bus",
                     f"AltStatus reads +{d1[0] - d0[0]}, other CS reads +{d1[1] - d0[1]}, writes +{d1[2] - d0[2]}, "
                     f"DMACK +{d1[3] - d0[3]}, INTRQ rises +{d1[5] - d0[5]}, compared samples +"
                     f"{(d1[7] - d0[7]) & 0xFFFF}")
                if d1[1] != d0[1] or d1[2] != d0[2] or d1[3] != d0[3]:
                    res.append((f"{tag}: {name} step", "WARN",
                                "the Dreamcast reacted (new CS reads / writes / DMACK): look at the TV"))
        rs, rw = bl.get("rs"), bl.get("r")
        if rs is None:
            info(f"{tag}: restores", "not in this log (firmware before 2026-11-28)")
        else:
            for jx in range(NRESTORE_R4):
                after = STEP_NAMES_R4[jx + 1]
                if not rs & RS_NEEDED_R4 << jx:
                    if len(snaps) > jx + 3:
                        info(f"{tag}: after the {after} step", "back at rest by itself (no restore)")
                    continue
                kept.append(e["name"])
                st_arm, st_end, pulses, follow, mis = (rw or [0] * 10)[jx * NSTEP_W_R4:(jx + 1) * NSTEP_W_R4]
                jj = judge_r4(st_arm, st_end, pulses, follow, mis, 0)
                passed = bool(rs & RS_PASSED_R4 << jx)
                add(f"{tag}: restore after the {after} step (kept the driven level; one "
                    f"{'read' if is_data_r4(e['b']) else 'pulse of 0.25 us'} at the rest level)",
                    jj == 0 and passed,
                    f"arm={st_arm:#06x} ({REF_R4.get(st_arm >> 12, '?')}) end={st_end:#06x} pulses={pulses} "
                    f"follow={follow} mis={mis}" + ("" if jj == 0 else f": {ab_name_r4(jj)}")
                    + ("" if passed else " (not passed)"))
        for k, x in enumerate(snaps):
            if so and len(x) == NSNAP_W_R4 and x[SN_R4["lv0"]] >> 8 != 0xFF:
                upper.append(f"{e['name']} s{k} {x[SN_R4['lv0']] >> 8:#04x}")
            ok = len(x) == NSNAP_W_R4 and at_rest(x) and x[SN_R4["rst"]] == 0 and x[SN_R4["mis"]] == snaps[0][SN_R4["mis"]]
            if not ok:
                add(f"{tag}: snapshot {k} (rest levels, no DC_RSTn fall, no mismatch)", False,
                    f"not at rest: {', '.join(not_rest(x)) or '-'} rst={x[SN_R4['rst']]} mis={x[SN_R4['mis']]}")
        complete = bl["ab"] == 0 and bl["ns"] == NSTEP_R4 and len(snaps) == NSNAP_R4
        add(f"{tag}: passed", complete, "all steps, both passive windows" if complete else
            f"{ab_name_r4(bl['ab'])} after {bl['ns']} step(s), {len(snaps)} snapshot(s)")
        if not complete and stopped_at is None:
            stopped_at = f"{e['name']} ({ab_name_r4(bl['ab'])})"
    for i, e in enumerate(walk):
        if i not in walked and i in s["b"]:
            add(f"ball {i} {e['name']}: not walked in this build", False,
                "a DATA / audio ball ran in Run D (so=true)" if so and src else "a sourcing ball ran with src=false")
    if so:
        info("DATA[15:8] in the snapshots (not judged in Run D)",
             ", ".join(upper) or "0xff in every snapshot")
    if kept:
        info("balls that kept the driven level (no pull back to rest: restored)",
             ", ".join(dict.fromkeys(kept)))
    if stopped_at:
        res.append(("WALK STOPPED", "FAIL", stopped_at))
    fin = s.get("fin")
    if not fin:
        add("final words", False, "no / short r4 fin line")
    else:
        faults = fin["f_hi"] << 16 | fin["f_lo"]
        names = [e["name"] for e in sorted(walk, key=lambda e: e["b"]) if faults >> e["b"] & 1]
        add("final: no fault latched", faults == 0 and not fin["f0"] & 0x8000,
            ", ".join(names) or "fault words 0")
        if fin["f0"] & 0x8000:
            fb = fin["f0"] >> 8 & 31
            nm = next((e["name"] for e in walk if e["b"] == fb), "?")
            info("first fault", f"ball {fb} {nm} mode {fin['f0'] >> 13 & 3} ARM seq {fin['f0'] & 255}; "
                 f"levels {fin['flv1']:#06x}{fin['flv0']:04x} RSTn {fin['flv2'] >> 8 & 1}, pulse {fin['flv2'] & 255}")
        add("final: ID word", fin["id"] == ID_R4, f"{fin['id']:#06x}")
        add("final: no DC_RSTn fall", fin["rst"] == 0, f"rst={fin['rst']}")
        mis_ok = fin["mis"] == 0
        add("final: no mismatching sample", mis_ok, f"mis={fin['mis']}")
        info("final counters", f"AltStatus {fin['alt']}, other CS reads {fin['rdo']}, writes {fin['wr']}, "
             f"DMACK {fin['dmack']}, INTRQ rises {fin['intrq']}, compared samples "
             f"{fin['valid_hi'] << 16 | fin['valid_lo']}, ARM seq {fin['seq'] >> 8}, status {fin['st']:#06x}")
    if ts is None:
        add("tests", False, "no r4 tests line")
    else:
        add("tests: no abort", ts["ab"] == 0, ab_name_r4(ts["ab"]))
        add("tests: every stage ran (done = 31)", ts["done"] == 31, f"done={ts['done']}")
        add("tests: every walked ball passed", ts["nball"] == len(walked) and ts["stop"] == 0,
            f"nball={ts['nball']} of {len(walked)}, stop={ts['stop']}")
        add("tests: src flag = cfg", ts["src"] == src, f"src={ts['src']}")
        add("tests: drive lines restored", ts["restored"], f"restored={ts['restored']}")
        info("tests", f"unstable re-reads {ts['unst']}, {ts['us'] / 1e6:.2f} s, tb={ts['tb']}")
    e9 = log.get("end")
    add("s9 end: nCONFIG low, not tripped, restored",
        e9 is not None and e9.get("ncfg_low") and not e9.get("tripped") and e9.get("restored"),
        "no PF s9 end line" if e9 is None else
        f"ncfg_low={e9.get('ncfg_low')} tripped={e9.get('tripped')} restored={e9.get('restored')}")
    add("end: drive lines restored", s.get("end", {}).get("restored") is True,
        "no r4 end line" if "end" not in s else f"restored={s['end']['restored']}")
    return res


def main_run4(attempts, tab, log, strict=False):
    img = tab["img"]
    print(f"Run B (ps-run4): v55g len {img['len']} sha256 {img['sha256'][:8]} CONF_DONE {img['done_clk']}; "
          f"walk {' '.join(e['name'] for e in tab['walk'])}")
    if log is None:
        return 0
    res = check_r4(attempts, tab, log)
    for name, v, detail in res:
        print(f"{v:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    ts = log["r4"].get("tests") or {}
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; walked {ts.get('nball', 0)} ball(s), "
          f"{'complete' if nfail == 0 else 'NOT complete / failed'}")
    return 1 if strict and nfail else 0


# ---- Run C (ps-run5): status answers on DATA[7:0] (g1gate mode 3) -------------------

TABLE_R5 = os.path.join(REPO, "common", "psload", "src", "run5.rs")
STEP_R5_RE = re.compile(r"Pat \{ kind: (K_\w+), j: (\d+), mask: 0x([0-9A-Fa-f]{2}), pat: 0x([0-9A-Fa-f]{2}), "
                        r"n: (\d+) \}")
KIND_R5 = {"K_WALK0": 0, "K_BSY": 1, "K_WALK1": 2, "K_READY": 3}
KIND_NAME_R5 = {0: "walk0", 1: "bsy", 2: "walk1", 3: "ready"}
# psload::run5 constants (checked against the file in parse_table_r5).
ALT_SLACK_R5 = 1
D7_FOUND, D7_NONE, D7_INCONSISTENT, D7_NOT_RUN = 0, 1, 2, 3
D7_NAME_R5 = {0: "found", 1: "none (no pattern named a ball)", 2: "inconsistent", 3: "not reached"}
D7_HYP_R5 = 7
J_NONE_R5 = 8
RESTORE_ORDER_R5 = [7, 0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15]
DONE_R5 = {"walk0": 16, "bsy": 32, "walk1": 64, "ready": 128}
AB_R5 = dict(AB_R4)
AB_R5.update({27: "AltStatus reads != windows (merged windows / poll changed)", 28: "step too slow (STOP sent)",
              29: "DATA did not hold the pattern", 30: "DATA not back at 1 after the restores",
              31: "INTRQ rose (never driven)", 32: "no AltStatus read for a restore (the BIOS left its poll)",
              33: "a walk0 step saw a Dreamcast write: ball not proven, no multi-low step",
              34: "DATA[15:8] changed in a 1-low walk0 step (possible bridge)"})
NST_R5, NSN_R5 = 6, 4
# Stops that end a run after a visible BIOS reaction (a result, WARN): the
# window count (27: the BIOS changed its poll right after the write), too
# slow (28), no AltStatus read for a restore (32).
BIOS_END_AB_R5 = (27, 28, 32)
# ATA status bits (what the BIOS reads in AltStatus).
ATA_BITS = ["ERR", "IDX", "CORR", "DRQ", "DSC", "DF", "DRDY", "BSY"]
# Task-file registers by A2..A0.
REG_CS0_RD = ["DATA", "ERROR", "SECCNT/IREASON", "SECTOR", "BCNT_LO", "BCNT_HI", "DRVSEL", "STATUS"]
REG_CS0_WR = ["DATA", "FEATURES", "SECCNT", "SECTOR", "BCNT_LO", "BCNT_HI", "DRVSEL", "COMMAND"]


def parse_table_r5(path=TABLE_R5):
    """run5.rs: STEPS (and the constants psmodel mirrors)."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    steps = [{"kind": KIND_R5[g[0]], "j": int(g[1]), "mask": int(g[2], 16), "pat": int(g[3], 16), "n": int(g[4])}
             for g in STEP_R5_RE.findall(text)]
    m = re.search(r"pub const STEPS: \[Pat; (\d+)\]", text)
    if not m or int(m.group(1)) != len(steps) or not steps:
        raise ValueError(f"{path}: could not read STEPS")
    for name, want in (("ALT_SLACK", "u16 = 1"), ("D7_HYP", "u8 = 7"), ("AB_NOPOLL", "u8 = 32"),
                       ("BSY_IX", "usize = 9"), ("READY_IX", "usize = 11")):
        if not re.search(rf"pub const {name}: {re.escape(want)};", text):
            raise ValueError(f"{path}: {name} is not {want} (update psmodel)")
    ready = [i for i, p in enumerate(steps) if p["kind"] == 3]
    if ready != [11]:
        raise ValueError(f"{path}: the ready step must be step 11")
    return {"steps": steps, "bsy_ix": 9, "ready_ix": 11}


def lows_r5(p):
    return bin(p["mask"] & ~p["pat"] & 0xFF).count("1")


def pat_lv0_r5(p):
    return 0xFF00 | (p["mask"] & p["pat"] | ~p["mask"] & 0xFF)


def status_name(v):
    bits = [ATA_BITS[k] for k in range(7, -1, -1) if v >> k & 1]
    return f"{v:#04x} ({'|'.join(bits) or 'none'})"


def d7_decide_r5(steps, react, ran):
    """psload::run5::d7_decide over the steps in run order."""
    a = [p["j"] for i, p in enumerate(steps) if p["kind"] == 0 and ran[i] and react[i]]
    if len(a) >= 2:
        return D7_INCONSISTENT, J_NONE_R5
    if len(a) == 1:
        return D7_FOUND, a[0]
    cand = 0
    for i, p in enumerate(steps):
        if not ran[i]:
            return D7_NONE, J_NONE_R5
        if p["kind"] == 0:
            continue
        if react[i]:
            if cand == 0:
                return D7_NONE, J_NONE_R5
            if bin(cand).count("1") != 1 or p["pat"] & cand:
                return D7_INCONSISTENT, J_NONE_R5
            return D7_FOUND, cand.bit_length() - 1
        if p["kind"] in (1, 2):
            cand |= p["pat"]
    return D7_NONE, J_NONE_R5


def ready_allowed_r5(react, ran, ready_ix):
    """psload::run5::ready_allowed."""
    return all(ran[i] and not react[i] for i in range(ready_ix))


def judge5_r5(st, p, lv0, wrote):
    """psload::run5::judge5 on [st_arm, st, pulses, follow, mis, alt_d]."""
    st_arm, st_end, pulses, follow, mis, alt_d = st
    j = judge_r4(st_arm, st_end, pulses, follow, mis, p["n"])
    if j:
        return j
    if alt_d < pulses or alt_d > pulses + ALT_SLACK_R5:
        return 27
    if not wrote and lv0 & 0xFF != pat_lv0_r5(p) & 0xFF:
        return 29
    if not wrote and p["kind"] == 0 and lv0 >> 8 != 0xFF:
        return 34
    return 0


def cap_text(meta, data):
    """One g1gate capture: meta {WR, CSn1, CSn0, A2..A0, 1}, DATA."""
    if not meta & 1:
        return "-"
    wr, csn1, csn0, a = meta >> 6 & 1, meta >> 5 & 1, meta >> 4 & 1, meta >> 1 & 7
    if not csn0 and csn1:
        cs, reg = "CS0", (REG_CS0_WR if wr else REG_CS0_RD)[a]
    elif not csn1 and csn0:
        cs, reg = "CS1", ("DEVCTL" if wr else "ALTSTATUS") if a == 6 else f"reg{a}"
    else:
        cs, reg = f"CSn1={csn1} CSn0={csn0}", f"reg{a}"
    return f"{'WR' if wr else 'RD'} {cs} A={a} {reg}" + (f" = {data:#06x}" if wr else f" (bus {data:#06x})")


def r5re(name, *fields):
    return re.compile(rf"PF r5 {name} " + " ".join(fields))


SR5 = {
    "cfg": r5re("cfg", f"nsteps={_N}", f"run_ms={_N}", f"max_lows={_N}", f"slack={_N}", f"ready_ix={_N}",
                f"bsy_ix={_N}", f"hyp={_N}"),
    "s": r5re("s", f"i={_N}", f"kind={_N}", f"j={_N}", f"mask={_X}", f"pat={_X}", f"ab={_N}", f"st={_L}",
              f"s={_L}", f"rn={_X}", f"rk={_X}", f"rc={_N}", f"rl={_L}", f"re={_B}", r"?(?:fr=0x([0-9a-fA-F]+))?", r"?(?:cp=\[(.*?)\])?"),
    "d7": r5re("d7", f"code={_N}", f"j={_N}", f"re={_X}", f"ran={_X}", f"ready={_B}"),
    "end": r5re("end", f"fr={_X}", f"rn={_X}", f"rl={_L}", f"dn={_N}", f"dw={_L}", r"?(?:cp=\[(.*?)\])?"),
    "tests": r5re("tests", f"ab={_N}", f"done={_N}", f"nstep={_N}", f"stop={_N}", f"d7={_N}", f"ready={_B}",
                  f"unst={_N}", f"tb={_B}", f"us={_N}", f"restored={_B}"),
}


def parse_log_r5(text):
    """parse_log_r4 (gate, load, pre, init, g0, fin, end) and the run-5 lines."""
    out = parse_log_r4(text)
    s = {"s": {}}
    tf = lambda x: x == "true"  # noqa: E731
    for line in text.splitlines():
        for key, rx in SR5.items():
            m = rx.search(line)
            if not m:
                continue
            g = m.groups()
            if key == "cfg":
                s["cfg"] = dict(zip(("nsteps", "run_ms", "max_lows", "slack", "ready_ix", "bsy_ix", "hyp"),
                                    map(int, g)))
            elif key == "s":
                i = int(g[0])
                if i in s["s"]:
                    raise ValueError(f"two PF r5 s lines for step {i}")
                s["s"][i] = {"kind": int(g[1]), "j": int(g[2]), "mask": int(g[3], 16), "pat": int(g[4], 16),
                             "ab": int(g[5]), "st": ints(g[6]), "s": ints(g[7]), "rn": int(g[8], 16),
                             "rk": int(g[9], 16), "rc": int(g[10]), "rl": ints(g[11]), "re": tf(g[12]),
                             "fr": None if g[13] is None else int(g[13], 16),
                             "cp": None if g[14] is None else ints(g[14])}
            elif key == "d7":
                s["d7"] = {"code": int(g[0]), "j": int(g[1]), "re": int(g[2], 16), "ran": int(g[3], 16),
                           "ready": tf(g[4])}
            elif key == "end":
                s["end"] = {"fr": int(g[0], 16), "rn": int(g[1], 16), "rl": ints(g[2]), "dn": int(g[3]),
                            "dw": ints(g[4]), "cp": None if g[5] is None else ints(g[5])}
            elif key == "tests":
                s["tests"] = {"ab": int(g[0]), "done": int(g[1]), "nstep": int(g[2]), "stop": int(g[3]),
                              "d7": int(g[4]), "ready": tf(g[5]), "unst": int(g[6]), "tb": tf(g[7]),
                              "us": int(g[8]), "restored": tf(g[9])}
            break
    out["r5"] = s
    return out


def ab_name_r5(ab):
    return f"ab={ab} ({AB_R5.get(ab, '?')})"


def check_r5(attempts, tab, tab5, log):
    """[(name, verdict, detail)]; verdict PASS / FAIL / INFO / WARN."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    def warn(name, detail):
        res.append((name, "WARN", detail))

    walk, steps = tab["walk"], tab5["steps"]
    src = check_r4_head(res, attempts, tab, log)
    add("Run C never drives INTRQ / DMARQ (src=false)", not src, f"src={src}")
    s5 = log["r5"]
    c = s5.get("cfg")
    add("r5 cfg (steps, ready / bsy index, D7 hypothesis, slack, max lows)",
        c is not None and c["nsteps"] == len(steps) and c["ready_ix"] == tab5["ready_ix"]
        and c["bsy_ix"] == tab5["bsy_ix"] and c["hyp"] == D7_HYP_R5 and c["slack"] == ALT_SLACK_R5
        and c["max_lows"] == max(lows_r5(p) for p in steps),
        "no r5 cfg line" if c is None else f"nsteps={c['nsteps']} run_ms={c['run_ms']} max_lows={c['max_lows']}")
    rest0, rest1 = rest_words_r4(walk)

    def not_rest(sn):
        """psload::run5::at_rest5: DATA[15:8] (they drift by themselves) not judged."""
        lv = sn[SN_R4["lv1"]] << 16 | sn[SN_R4["lv0"]]
        want = rest1 << 16 | rest0
        return [e["name"] for e in walk if not 11 <= e["b"] <= 18
                and (lv >> lvl_bit_r4(e["b"]) & 1) != (want >> lvl_bit_r4(e["b"]) & 1)]

    def upper_text(lv):
        return f"{lv >> 8:#04x}: " + " ".join(f"DATA{d}" for d in range(8, 16) if not lv >> d & 1) + " low"

    ts = s5.get("tests") or {}
    d7 = s5.get("d7")
    ended_by_bios = None
    stopped = None
    reacts = {}
    for i, p in enumerate(steps):
        kind = KIND_NAME_R5[p["kind"]]
        jn = f" DATA{p['j']}" if p["j"] < 8 else ""
        tag = f"step {i} {kind}{jn} (bus reads {status_name(pat_lv0_r5(p) & 0xFF)}, {lows_r5(p)} low)"
        sl = s5["s"].get(i)
        if sl is None:
            if stopped is not None or ended_by_bios is not None:
                info(tag, f"not run: the run stopped at {stopped or ended_by_bios}")
            elif i == tab5["ready_ix"]:
                if d7 and d7["ready"]:
                    add(tag, False, "ready=true but no step line")
                else:
                    info(tag, "not run (gated: needs one consistent D7 = DATA7)")
            else:
                add(tag, False, "not run (no r5 s line)")
            continue
        add(f"{tag}: table entry",
            (sl["kind"], sl["j"], sl["mask"], sl["pat"]) == (p["kind"], p["j"], p["mask"], p["pat"]),
            f"kind={sl['kind']} j={sl['j']} mask={sl['mask']:#04x} pat={sl['pat']:#04x}")
        snaps = [sl["s"][k:k + NSNAP_W_R4] for k in range(0, len(sl["s"]), NSNAP_W_R4)]
        st = sl["st"]
        wrote = len(snaps) >= 2 and snaps[1][SN_R4["wr"]] != snaps[0][SN_R4["wr"]]
        r_any = len(snaps) >= 2 and any(snaps[-1][SN_R4[k]] != snaps[0][SN_R4[k]] for k in ("rdo", "wr", "dmack"))
        bios_end_early = sl["ab"] in BIOS_END_AB_R5 and r_any
        if bios_end_early:
            info(f"{tag}: engine", f"st={st}: the BIOS left its poll after a reaction (not judged)")
        elif len(st) == NST_R5 and len(snaps) >= 2:
            jj = judge5_r5(st, p, snaps[1][SN_R4["lv0"]], wrote)
            add(f"{tag}: engine ({p['n'] + 1} window(s))", jj == 0,
                f"arm={st[0]:#06x} ({REF_R4.get(st[0] >> 12, '?')}) end={st[1]:#06x} windows={st[2]} follow={st[3]} "
                f"mis={st[4]} AltStatus reads={st[5]}" + ("" if jj == 0 else f": {ab_name_r5(jj)}"))
            lv = snaps[1][SN_R4["lv0"]]
            add(f"{tag}: DATA[7:0] held the pattern right after the step",
                wrote or lv & 0xFF == pat_lv0_r5(p) & 0xFF,
                f"DATA={lv:#06x} want {pat_lv0_r5(p) & 0xFF:#04x} in [7:0]"
                + (" (Holly wrote: not checked)" if wrote else ""))
            if lv >> 8 != 0xFF:
                lowu = " ".join(f"DATA{d}" for d in range(8, 16) if not lv >> d & 1)
                if p["kind"] == 0 and not wrote:
                    add(f"{tag}: DATA[15:8] unchanged in a 1-low step (no bridge)", False,
                        f"DATA[15:8]={lv >> 8:#04x}: {lowu} low")
                else:
                    info(f"{tag}: DATA[15:8] (not driven) drifted", f"{lv >> 8:#04x}: {lowu} low; restored")
        elif sl["ab"] == 0:
            add(f"{tag}: engine", False, f"short st / snapshots ({len(st)} / {len(snaps)})")
        if sl.get("fr") is not None and lows_r5(p) >= 2:
            add(f"{tag}: DATA8..15 driven to 1 before the step", sl["fr"] == 0xFF00 or sl["ab"] != 0,
                f"fr={sl['fr']:#06x}")
        if sl["rn"]:
            order = [d for d in RESTORE_ORDER_R5 if sl["rn"] >> d & 1]
            # A ball found low can go high by itself after a Holly write (the
            # firmware's restore is then skipped, AB_SOFT); fine if the step
            # passed (DATA checked 0xFFFF) and the Dreamcast wrote in it.
            wr_any = len(snaps) >= 2 and snaps[-1][SN_R4["wr"]] != snaps[0][SN_R4["wr"]]
            # DATA[15:8] drifts both ways by itself: only DATA[7:0] must be restored.
            self_high = sl["rn"] & ~sl["rk"]
            add(f"{tag}: restores (DATA driven back to 1, DATA{RESTORE_ORDER_R5[0]} first)",
                not sl["rk"] & ~sl["rn"] and (not self_high & 0xFF or sl["ab"] != 0 or wr_any),
                f"needed {' '.join(f'DATA{d}' for d in order)}; restored {sl['rk']:#06x}, {sl['rc']} step(s)")
            if self_high and sl["ab"] == 0 and (wr_any or not self_high & 0xFF):
                info(f"{tag}: back at 1 without a restore",
                     " ".join(f"DATA{d}" for d in RESTORE_ORDER_R5 if self_high >> d & 1)
                     + (" (after a Holly write)" if wr_any else " (upper byte, drifts by itself)"))
            if sl["rk"] != sl["rn"]:
                rl = sl["rl"]
                info(f"{tag}: last restore", f"ball {rl[0]} arm={rl[1]:#06x} end={rl[2]:#06x} pulses={rl[3]} "
                     f"follow={rl[4]} mis={rl[5]}")
        drift = [(k, (x[SN_R4["alt"]] - snaps[0][SN_R4["alt"]]) & 0xFFFF, x[SN_R4["lv0"]])
                 for k, x in enumerate(snaps) if k != 1 and x[SN_R4["lv0"]] >> 8 != 0xFF]
        if drift:
            info(f"{tag}: DATA[15:8] drifted (not judged)", "; ".join(
                f"snapshot {k} (+{n} AltStatus reads ~ {n * 1000 // 60} ms after the step start) {upper_text(lv)}"
                for k, n, lv in drift))
        for k, x in enumerate(snaps):
            if k == 1 or (k >= 2 and sl["ab"]):
                continue  # right after the step DATA holds the pattern; after a stop nothing was restored
            ok = not not_rest(x) and x[SN_R4["rst"]] == 0 and x[SN_R4["mis"]] == snaps[0][SN_R4["mis"]]
            if not ok:
                add(f"{tag}: snapshot {k} (rest levels, no DC_RSTn fall, no mismatch)", False,
                    f"not at rest: {', '.join(not_rest(x)) or '-'} rst={x[SN_R4['rst']]} mis={x[SN_R4['mis']]}")
        if len(snaps) >= 2:
            a, b = snaps[0], snaps[-1]
            d = {k: (b[SN_R4[k]] - a[SN_R4[k]]) & 0xFFFF for k in ("alt", "rdo", "wr", "dmack", "intrq")}
            r = bool(d["rdo"] or d["wr"] or d["dmack"])
            reacts[i] = r
            text = (f"AltStatus +{d['alt']}, other CS reads +{d['rdo']}, writes +{d['wr']}, DMACK +{d['dmack']}, "
                    f"INTRQ +{d['intrq']}")
            if r:
                warn(f"{tag}: the BIOS REACTED", text + "; ask what the TV shows")
            else:
                info(f"{tag}: bus", text)
            if len(snaps) == NSN_R5 and sl["ab"] == 0 and r != sl["re"]:
                add(f"{tag}: reaction flag", False, f"re={sl['re']} recomputed {r}")
        if p["kind"] == 0 and wrote and sl["ab"] == 0 and any(k > i for k in s5["s"]):
            add(f"{tag}: no multi-low step after a walk0 write (ball not proven)", False,
                "the run went on after a walk0 step whose pattern check was skipped")
        if sl["ab"]:
            bios_end = (sl["ab"] in BIOS_END_AB_R5 or (sl["ab"] == 16 and p["kind"] == 3)) and reacts.get(i, False)
            if bios_end:
                ended_by_bios = f"{kind}{jn} ({ab_name_r5(sl['ab'])})"
                warn(f"{tag}: the run ended after a BIOS reaction", ab_name_r5(sl["ab"])
                     + "; R14 released; DATA may keep the pattern / Holly's levels until the power-off")
            else:
                stopped = f"{kind}{jn} ({ab_name_r5(sl['ab'])})"
                add(f"{tag}: passed", False, ab_name_r5(sl["ab"]))
        elif len(snaps) == NSN_R5:
            add(f"{tag}: passed", True, "step, restores, passive window")
    if stopped:
        res.append(("RUN STOPPED", "FAIL", stopped))
    # The D7 decision (steps up to the first reaction) and the ready gate.
    react = [reacts.get(i, False) for i in range(len(steps))]
    ran = [i in s5["s"] for i in range(len(steps))]
    if d7 is None:
        add("D7 decision", False, "no r5 d7 line")
    else:
        code, j = d7_decide_r5(steps, react, ran)
        add("D7 decision recomputed = log", (code, j) == (d7["code"], d7["j"]),
            f"log code={d7['code']} j={d7['j']}, recomputed {code} {j}")
        add("D7 reaction / ran masks = steps",
            sum(x << k for k, x in enumerate(react)) == d7["re"] and sum(x << k for k, x in enumerate(ran)) == d7["ran"],
            f"re={d7['re']:#07x} ran={d7['ran']:#07x}")
        if code == D7_FOUND and j < 8:
            ball = walk[1 + j]
            res.append(("D7 (BSY) ball", "INFO" if j == D7_HYP_R5 else "WARN",
                        f"DATA{j} ({ball['f256']})" + (": the v5.5 DATA7, as hypothesised" if j == D7_HYP_R5 else
                                                       ": NOT the v5.5 DATA7: the DATA map differs")))
        else:
            info("D7 (BSY) ball", D7_NAME_R5.get(code, "?"))
        rix = tab5["ready_ix"]
        if all(ran[i] for i in range(rix)) and (rix in s5["s"] or any(i > rix for i in s5["s"])):
            allowed = ready_allowed_r5(react, ran, rix)
            add("ready step ran iff nothing reacted before it", d7["ready"] == allowed and (rix in s5["s"]) == allowed,
                f"ready={d7['ready']} allowed={allowed}")
        for i, p in enumerate(steps):
            if p["kind"] in (2, 3) and react[i]:
                info(f"step {i} {KIND_NAME_R5[p['kind']]} reaction",
                     f"the BIOS acted on {status_name(pat_lv0_r5(p) & 0xFF)} (names as in the v5.5 map)")

    def show_caps(tagc, w):
        if not w or len(w) != 9:
            return
        n = w[0] >> 10 & 7
        if n:
            items = [cap_text(w[1 + 2 * k], w[2 + 2 * k]) for k in range(min(n, 4))]
            warn(f"captured bus cycles {tagc} ({n}{', more not recorded' if n >= 4 else ''})", "; ".join(items))

    for i in sorted(s5["s"]):
        show_caps(f"in step {i} {KIND_NAME_R5[steps[i]['kind']]}", s5["s"][i].get("cp"))
    if s5.get("end"):
        show_caps("after the last step (exit)", s5["end"].get("cp"))
    en = s5.get("end")
    if en is None:
        add("end refresh + dwell", False, "no r5 end line")
    else:
        if not ts or ts.get("ab") == 0:
            add("end: DATA8..15 driven back to 1", en["fr"] == 0xFF00,
                f"fr={en['fr']:#06x}" + (f", found low: {upper_text(~en['rn'] & 0xFFFF)}" if en["rn"] else ""))
        dw = en["dw"]
        if len(dw) == 2 * en["dn"] and en["dn"]:
            a0 = dw[0]
            text = ", ".join(f"{k * 100} ms (+{(dw[2 * k] - a0) & 0xFFFF} reads) {dw[2 * k + 1]:#06x}"
                             for k in range(en["dn"]))
            low_ok = all(dw[2 * k + 1] & 0xFF == 0xFF for k in range(en["dn"]))
            if not ts or ts.get("ab") == 0:
                add("end dwell: DATA[7:0] at 1 (R14 released, nothing driven)", low_ok, text)
            elif low_ok:
                info("end dwell (after a stop)", text)
            else:
                warn("end dwell (after a stop): DATA[7:0] not at 1", text + "; the pattern or Holly's last write "
                     "stays on the bus until the next write or the power-off")
            first = next((k for k in range(en["dn"]) if dw[2 * k + 1] >> 8 != 0xFF), None)
            info("end dwell: DATA[15:8] drift with DATA[7:0] at rest",
                 "stayed 0xff" if first is None else f"first low at {first * 100} ms: {upper_text(dw[2 * first + 1])}; "
                 f"last {upper_text(dw[2 * en['dn'] - 1])}")
        else:
            add("end dwell samples", False, f"dn={en['dn']} words={len(dw)}")
    fin = log["r4"].get("fin")
    if not fin:
        add("final words", False, "no / short r4 fin line")
    else:
        faults = fin["f_hi"] << 16 | fin["f_lo"]
        names = [e["name"] for e in sorted(walk, key=lambda e: e["b"]) if faults >> e["b"] & 1]
        add("final: no fault latched", faults == 0 and not fin["f0"] & 0x8000, ", ".join(names) or "fault words 0")
        add("final: ID word", fin["id"] == ID_R4, f"{fin['id']:#06x}")
        add("final: no DC_RSTn fall", fin["rst"] == 0, f"rst={fin['rst']}")
        add("final: no mismatching sample", fin["mis"] == 0, f"mis={fin['mis']}")
        info("final counters (since the last clear)", f"AltStatus {fin['alt']}, other CS reads {fin['rdo']}, "
             f"writes {fin['wr']}, DMACK {fin['dmack']}, INTRQ rises {fin['intrq']}, ARM seq {fin['seq'] >> 8}, "
             f"status {fin['st']:#06x}")
    if not ts:
        add("tests", False, "no r5 tests line")
    else:
        add("tests: no abort (or ended by a BIOS reaction)",
            ts["ab"] == 0 or (ended_by_bios is not None and ts["ab"] in (16,) + BIOS_END_AB_R5), ab_name_r5(ts["ab"]))
        want = 1 | 2 | 4 | 8 | DONE_R5["walk0"] | DONE_R5["bsy"] | DONE_R5["walk1"]
        want |= DONE_R5["ready"] if ts["ready"] else 0
        if ended_by_bios is None:
            add("tests: every stage ran", ts["done"] == want, f"done={ts['done']} want {want}")
            add("tests: stop = 0", ts["stop"] == 0, f"stop={ts['stop']} nstep={ts['nstep']}")
        else:
            info("tests: stages", f"done={ts['done']} stop={ts['stop']} nstep={ts['nstep']} (ended by the BIOS)")
        add("tests: drive lines restored", ts["restored"], f"restored={ts['restored']}")
        info("tests", f"unstable re-reads {ts['unst']}, {ts['us'] / 1e6:.2f} s, tb={ts['tb']}")
    e9 = log.get("end")
    add("s9 end: nCONFIG low, not tripped, restored",
        e9 is not None and e9.get("ncfg_low") and not e9.get("tripped") and e9.get("restored"),
        "no PF s9 end line" if e9 is None else
        f"ncfg_low={e9.get('ncfg_low')} tripped={e9.get('tripped')} restored={e9.get('restored')}")
    add("end: drive lines restored", log["r4"].get("end", {}).get("restored") is True,
        "no r4 end line" if "end" not in log["r4"] else f"restored={log['r4']['end']['restored']}")
    return res


def step_label_r5(p):
    """kind[j]=pattern/mask xN."""
    j = f"[{p['j']}]" if p["j"] < 8 else ""
    return f"{KIND_NAME_R5[p['kind']]}{j}={p['pat']:02x}/{p['mask']:02x}x{p['n'] + 1}"


def main_run5(attempts, tab, tab5, log, strict=False):
    print(f"Run C (ps-run5): v55g sha256 {tab['img']['sha256'][:8]}; steps "
          + " ".join(step_label_r5(p) for p in tab5["steps"]))
    if log is None:
        return 0
    res = check_r5(attempts, tab, tab5, log)
    for name, v, detail in res:
        print(f"{v:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    d = log["r5"].get("d7") or {}
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; D7 {D7_NAME_R5.get(d.get('code'), '?')}"
          + (f" DATA{d['j']}" if d.get("code") == D7_FOUND else "")
          + f", ready {'ran' if d.get('ready') else 'not run'}")
    return 1 if strict and nfail else 0


# ---- Run E (ps-run6): E-pre and E0a, the v5.5 core behind g1gate ---------------------

TABLE_R6 = os.path.join(REPO, "common", "psload", "src", "run6.rs")
# psload::run6 constants (checked against the file in parse_table_r6).
ST_RUN_R6 = ST_HELD_R4 | ST_R4["core_run"]
CORE_ID_R6 = 0xC0DE
SECNR_R6 = 0x1407
GRP4_R6 = 1 << 4
LV2_GRP_R6 = 0x007E
PACKET_R6 = 0xA0
ALT_TOL_R6 = 2
BUS_IDLE_R6 = 0x07
WTEST_R6 = [0, 0xFFFF] + [1 << k for k in range(16)] + [0xFFFF ^ (1 << k) for k in range(16)] + [0]
FIN6_R6 = list(range(0x02, 0x1B)) + list(range(0x20, 0x28)) + [0x00]
# The refresh record: t, status, 0x12..0x17, 0x10 / 0x11, 0x1A, core slot 0 / 1 / 24 / 26, 0x19.
REF_W_R6 = ["t", "st", "alt", "rdo", "wr", "dmack", "rst", "intrq", "vlo", "vhi", "lv2", "hw", "s1", "c24", "c26",
            "lv1"]
# 0x19 bit 15: DMACKn (must stay high: v55g's data_oe has ~DMACKn & ~RDn without CS).
DMACKN_R6 = 0x8000
DONE_R6 = {"epre": 16, "grp": 32, "cmd": 64, "e0a": 128}
WERR_R6 = {0: "none", 1: "NRD / NCS3 not high", 2: "a released D line low (FPGA driving MCU_DATA?)",
           3: "the D lines did not take the value before NWE"}
ENDB_R6 = {0: "not tried (the run stopped)", 1: "skipped (the BIOS was not polling AltStatus)",
           2: "BSY written, two AltStatus reads", 3: "BSY written, fewer than two AltStatus reads"}
AB_R6 = dict(AB_R4)
AB_R6.update({31: "INTRQ rose (group 1 never on)", 40: "wrapper status not as expected",
              41: "fault / mismatching sample", 42: "DC_RSTn fell or low", 43: "DMACKn fell (DMARQ never driven)",
              44: "refresh late (> 1.5 s) or grp_en wrong", 45: "write path (D line / NWE / NRD / NCS)",
              46: "write test / SECNR / ERROR read-back", 47: "MCU_IRQn did not follow COMMAND_PEND",
              48: "core ID / DEV_ID / CMD_SEQ bit / not 0x50 in 0.5 s", 49: "INTRQ high too long",
              50: "packet: 6 words not in the FIFO in 50 ms / more / not empty after",
              51: "dev1 COMMAND_PEND", 52: "mode check after a PA26 change", 53: "SECNR rewrite after a reset",
              54: "access outside the whitelist / wrong mode (firmware bug)",
              55: "core AltStatus count disagrees with g1gate's",
              57: "E1: read FIFO staging, or the host did not drain it in 100 ms",
              56: "E0a: SECNR (slot 6 low byte 0x07) lost without RESET_SEEN (core reset / host Sector Number write)"})
# GD-ROM packet opcodes (names only).
OPCODE_R6 = {0x00: "TEST_UNIT", 0x10: "REQ_STAT", 0x11: "REQ_MODE", 0x12: "SET_MODE", 0x13: "REQ_SENSE",
             0x14: "GET_TOC", 0x15: "REQ_SES", 0x16: "CD_OPEN", 0x20: "CD_PLAY", 0x21: "CD_SEEK", 0x22: "CD_SCAN",
             0x30: "CD_READ", 0x31: "CD_READ2", 0x40: "GET_SCD", 0x70: "SYS_0x70 (security)",
             0x71: "SYS_0x71 (security)"}


def parse_table_r6(path=TABLE_R6):
    """run6.rs: the constants psmodel mirrors."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    got = {}
    for name, ty in (("REFRESH_MS", "u32"), ("REFRESH_MAX_MS", "u32"), ("E0A_MS", "u32"), ("OBS_MS", "u32"),
                     ("NWT", "usize"), ("ALT_TOL", "u16"), ("READY_WAIT_MS", "u32"), ("PKT_WORDS", "u16"),
                     ("STAGE", "u8"), ("E0A", "u8")):
        m = re.search(rf"pub const {name}: {ty} = ([0-9_]+|E0A);", text)
        if not m:
            raise ValueError(f"{path}: no {name}")
        got[name] = m.group(1)
    for name in ("OBS_SHORT_MS", "VAR_OBS_MASK", "VAR_OBS_SHORT", "VARIANT_ADDR"):
        m = re.search(rf"pub const {name}: u32 = (0x[0-9A-Fa-f_]+|[0-9_]+);", text)
        if not m:
            raise ValueError(f"{path}: no {name}")
        got[name] = m.group(1)
    if not re.search(r"pub const VAR_KNOWN: u32 = VAR_OBS_MASK;", text):
        raise ValueError(f"{path}: VAR_KNOWN is not VAR_OBS_MASK (update psmodel)")
    for name, want in (("ALT_TOL", "2"), ("NWT", "35"), ("PKT_WORDS", "6"), ("STAGE", "E0A"), ("E0A", "0")):
        if got[name] != want:
            raise ValueError(f"{path}: {name} is not {want} (update psmodel)")
    for pat in (r"pub const PACKET: u8 = 0xA0;", r"pub const LBA_MID_SIG: u8 = 0x14;",
                r"pub const DRIVE_NODISC: u8 = 0x07;", r"pub const CORE_ID: u16 = 0xC0DE;",
                r"pub const BUS_IDLE: u16 = 0x07;", r"pub const GRP_CMDS: \[u8; 1\] = \[c_grp_on\(GRP_DATA_LO\)\];"):
        if not re.search(pat, text):
            raise ValueError(f"{path}: '{pat}' not found (update psmodel)")
    num = lambda k: int(got[k].replace("_", ""), 0)  # noqa: E731
    return {"ref_ms": num("REFRESH_MS"), "ref_max": num("REFRESH_MAX_MS"), "e0a_ms": num("E0A_MS"),
            "obs_ms": num("OBS_MS"), "ready_ms": num("READY_WAIT_MS"), "nwt": 35, "stage": 0,
            "obs_short_ms": num("OBS_SHORT_MS"), "var_obs_mask": num("VAR_OBS_MASK"),
            "var_obs_short": num("VAR_OBS_SHORT"), "var_addr": num("VARIANT_ADDR")}


def variant_ok_r6(tab6, v):
    """psload::run6::variant_ok: only bits 1:0, value 0 or 1."""
    m = tab6["var_obs_mask"]
    return v & ~m & 0xFFFFFFFF == 0 and v & m <= tab6["var_obs_short"]


def obs_ms_r6(tab6, v):
    """psload::run6::obs_ms: the observation after a command for variant v."""
    return tab6["obs_short_ms"] if v & tab6["var_obs_mask"] == tab6["var_obs_short"] else tab6["obs_ms"]


def variant_desc_r6(tab6, v):
    """The variant word, decoded (bit layout of psload::run6)."""
    if not variant_ok_r6(tab6, v):
        return f"{v:#010x} (unknown bits: the firmware refuses it)"
    return f"{v:#010x} (E0a/E0b observe {obs_ms_r6(tab6, v)} ms{', default' if v == 0 else ''})"


def bus_from_g1_r6(lv1, lv2):
    """psload::run6::bus_from_g1: core slot 17 from g1gate 0x19 / 0x1A."""
    return ((lv2 >> 15 & 1) | (lv1 >> 11 & 1) << 1 | (lv1 >> 12 & 1) << 2 | (~lv1 >> 13 & 1) << 3
            | (~lv1 >> 14 & 1) << 4)


def opcode_name(op):
    return f"{op:#04x} {OPCODE_R6.get(op, '?')}"


def pkt_bytes(words):
    """The 12 packet bytes, low byte of each word first."""
    out = []
    for w in words:
        out += [w & 0xFF, w >> 8 & 0xFF]
    return out


def r6re(name, *fields):
    return re.compile(rf"PF r6 {name} " + " ".join(fields))


SR6 = {
    # var= (the run-time variant word, GPBR2) since build/pinfind-variant; older logs have none.
    "cfg": re.compile(r6re("cfg", f"stage={_N}", f"run_ms={_N}", f"ref_ms={_N}", f"ref_max={_N}", f"e0a_ms={_N}",
                           f"obs_ms={_N}", f"nwt={_N}", f"secnr={_X}", f"grp={_X}").pattern + f"(?: var={_X})?"),
    "var": re.compile(rf"PF var={_X}"),
    "epre": r6re("epre", f"ok={_B}", f"st={_X}", f"hw={_X}", f"hw1={_X}", f"id1={_X}", f"s1={_L}", f"rdy_ms={_N}",
                 f"a={_L}", f"c={_L}", f"bus={_L}", f"nwt={_N}", f"hwwt={_X}", f"irq={_L}", f"hwirq={_X}",
                 f"secnr={_X}", f"err={_X}", f"ctr={_L}"),
    "wt": r6re("wt", f"w={_L}"),
    "rt": re.compile(rf"PF r6 rt n={_N} nw={_N} a={_L}"),
    "wdn": re.compile(rf"PF r6 wdn n={_N} val={_X} dn={_X}"),
    "ev": re.compile(rf"PF r6 ev rdy0_ms={_N} s1={_X} st={_N} w={_L} e={_L}(?: nk={_N} k={_L})?"),
    "ref": r6re("ref", f"k={_N}", f"w={_L}"),
    "bpkt": re.compile(rf"PF r6b pkt k={_N} t={_N} tok={_X} tries={_N} w={_L} lvl={_N} pk={_L} pu={_X} lend={_N} "
                       rf"s1={_X} ans={_N} s1a={_X} hwa={_X} irq_us={_N} c24={_X}(?: rt={_X})?"),
    "sns": re.compile(rf"PF r6c sns k={_N} n={_N} st={_X} rt={_X} lv={_L} irq={_L} drain_us={_N} rds={_N} "
                      rf"prev={_X} s1={_L}"),
    "bend": re.compile(rf"PF r6b end stop={_N} n={_N} nstat={_N} drop={_N} t0={_N} t_last={_N} max={_N}"),
    "cmd": r6re("cmd", f"k={_N}", f"t={_N}", f"tok={_X}", f"tries={_N}", f"w={_L}", f"lvl={_N}", f"pk={_L}",
                f"pu={_X}", f"lend={_N}", f"s1={_X}"),
    "end": r6re("end", f"endb={_N}", f"alt={_N}", f"srst={_N}", f"secnr={_X}", f"core={_L}"),
    "fin": r6re("fin", f"n={_N}", f"w={_L}"),
    "tests": r6re("tests", f"ab={_N}", f"done={_N}", f"stage={_N}", f"ncmd={_N}", f"nref={_N}", f"werr={_N}",
                  f"wslot={_N}", f"wval={_X}", f"wseen={_X}", f"mode={_N}", f"unst={_N}", f"tb={_B}", f"us={_N}",
                  f"restored={_B}"),
}


def parse_log_r6(text):
    """parse_log_r4 (gate, load, pre, init, g0, end) and the run-6 lines."""
    out = parse_log_r4(text)
    s = {"ref": {}, "cmd": {}, "bpkt": {}}
    tf = lambda x: x == "true"  # noqa: E731
    hx = lambda x: int(x, 16)  # noqa: E731
    for line in text.splitlines():
        for key, rx in SR6.items():
            m = rx.search(line)
            if not m:
                continue
            g = m.groups()
            if key == "cfg":
                s["cfg"] = {"stage": int(g[0]), "run_ms": int(g[1]), "ref_ms": int(g[2]), "ref_max": int(g[3]),
                            "e0a_ms": int(g[4]), "obs_ms": int(g[5]), "nwt": int(g[6]), "secnr": hx(g[7]),
                            "grp": hx(g[8]), "var": None if g[9] is None else hx(g[9])}
            elif key == "var":
                s["var"] = hx(g[0])
            elif key == "epre":
                s["epre"] = {"ok": tf(g[0]), "st": hx(g[1]), "hw": hx(g[2]), "hw1": hx(g[3]), "id1": hx(g[4]),
                             "s1": ints(g[5]), "rdy_ms": int(g[6]), "a": ints(g[7]), "c": ints(g[8]),
                             "bus": ints(g[9]), "nwt": int(g[10]), "hwwt": hx(g[11]), "irq": ints(g[12]),
                             "hwirq": hx(g[13]), "secnr": hx(g[14]), "err": hx(g[15]), "ctr": ints(g[16])}
            elif key == "wdn":
                s["wdn"] = {"n": int(g[0]), "val": hx(g[1]), "dn": hx(g[2])}
            elif key == "rt":
                s.setdefault("rt", {})[int(g[0])] = {"nw": int(g[1]), "a": ints(g[2])}
            elif key == "ev":
                s["ev"] = {"rdy0_ms": int(g[0]), "s1": hx(g[1]), "st": int(g[2]), "w": ints(g[3]), "e": ints(g[4]),
                           "nk": int(g[5]) if g[5] is not None else None, "k": ints(g[6]) if g[6] else []}
            elif key == "wt":
                s["wt"] = ints(g[0])
            elif key == "ref":
                k = int(g[0])
                if k in s["ref"]:
                    raise ValueError(f"two PF r6 ref lines for record {k}")
                w = ints(g[1])
                if len(w) != len(REF_W_R6):
                    raise ValueError(f"PF r6 ref {k}: {len(w)} words")
                s["ref"][k] = dict(zip(REF_W_R6, w))
            elif key == "bpkt":
                k = int(g[0])
                s["bpkt"][k] = {"t": int(g[1]), "tok": hx(g[2]), "tries": int(g[3]), "w": ints(g[4]), "lvl": int(g[5]),
                                "pk": ints(g[6]), "pu": hx(g[7]), "lend": int(g[8]), "s1": hx(g[9]), "ans": int(g[10]),
                                "s1a": hx(g[11]), "hwa": hx(g[12]), "irq_us": int(g[13]), "c24": hx(g[14]),
                                "rt": hx(g[15]) if g[15] else 0}
            elif key == "sns":
                s.setdefault("sns", []).append({"k": int(g[0]), "n": int(g[1]), "st": hx(g[2]), "rt": hx(g[3]),
                                                "lv": ints(g[4]), "irq": ints(g[5]), "drain_us": int(g[6]),
                                                "rds": int(g[7]), "prev": hx(g[8]), "s1": ints(g[9])})
            elif key == "bend":
                s["bend"] = {"stop": int(g[0]), "n": int(g[1]), "nstat": int(g[2]), "drop": int(g[3]), "t0": int(g[4]),
                             "t_last": int(g[5]), "max": int(g[6])}
            elif key == "cmd":
                k = int(g[0])
                s["cmd"][k] = {"t": int(g[1]), "tok": hx(g[2]), "tries": int(g[3]), "w": ints(g[4]),
                               "lvl": int(g[5]), "pk": ints(g[6]), "pu": hx(g[7]), "lend": int(g[8]), "s1": hx(g[9])}
            elif key == "end":
                s["end"] = {"endb": int(g[0]), "alt": int(g[1]), "srst": int(g[2]), "secnr": hx(g[3]),
                            "core": ints(g[4])}
            elif key == "fin":
                w = ints(g[1])
                s["fin"] = dict(zip(FIN6_R6, w)) if int(g[0]) == len(w) == len(FIN6_R6) else {}
                s["fin_n"] = int(g[0])
            elif key == "tests":
                s["tests"] = {"ab": int(g[0]), "done": int(g[1]), "stage": int(g[2]), "ncmd": int(g[3]),
                              "nref": int(g[4]), "werr": int(g[5]), "wslot": int(g[6]), "wval": hx(g[7]),
                              "wseen": hx(g[8]), "mode": int(g[9]), "unst": int(g[10]), "tb": tf(g[11]),
                              "us": int(g[12]), "restored": tf(g[13])}
            break
    s["d"] = parse_log_r6d(text)
    s["e2"] = parse_log_e2(text)
    s["e3"] = parse_log_e3(text)
    out["r6"] = s
    return out


# PF r6 ev evidence: free counter, slot 0, slots 24 / 25 / 26, free counter. The free counter
# (48 MHz, 16 bit) steps ~3500..5500 ticks over the reads; outside this range it restarted.
EV_STEP_R6 = (1000, 30000)


def ev_class_r6(w, host_wr=None, rst_fall=None, end=False):
    """(kind, text) of an evidence record: kind "core" (free counter
    restarted: core reset), "host" (host reset / host accesses beyond
    AltStatus polling), "input" (neither: the D input path)."""
    # 7 words from run6b1 on (slot 1 after slot 0), 6 before.
    if len(w) == 7:
        fr0, hw, s1, c24, c25, c26, fr1 = w
    else:
        (fr0, hw, c24, c25, c26, fr1), s1 = w, None
    step = (fr1 - fr0) & 0xFFFF
    host = []
    if hw & 0x10:
        host.append("IN_RESET (host reset / SRST)")
    if c24 & 0xFF:
        host.append(f"host Status reads {c24 & 0xFF}")
    if c25:
        host.append(f"host Data reads {c25}")
    if c26 >> 8:
        host.append(f"Device Control writes {c26 >> 8} (last {c26 & 0xFF:#04x})")
    if host_wr:
        host.append(f"host writes 0x14={host_wr} (final counter; the run stopped here)")
    if rst_fall:
        host.append(f"DC_RSTn falls 0x16={rst_fall} (final counter; the run stopped here)")
    base = (f"free counter {fr0}->{fr1} (+{step}), slot 0 {hw:#06x}, AltStatus {c24 >> 8}, Status {c24 & 0xFF}, "
            f"Data {c25}, DevCtl {c26 >> 8}")
    if s1 is not None:
        base = f"slot 1 {s1:#06x}, " + base
        if s1 != 0x50:
            return "core", f"core reset likely (slot 1 not 0x50: the post-reset BSY); {base}"
    if not EV_STEP_R6[0] <= step <= EV_STEP_R6[1]:
        return "core", f"core reset (free counter restarted); {base}"
    if host:
        return "host", "host activity: " + ", ".join(host) + f"; {base}"
    quiet = ("no counter restart seen (the 16-bit counter can miss one: not proof of no core reset), no host "
             "access beyond AltStatus")
    return "input", (f"{quiet}; {base}" if end else f"{quiet}: the D input path is the likelier cause; {base}")


# ---- E0b (ps-run6b): INTRQ + CHECK CONDITION answers ------------------------------------------------

STAGE_E0B = 1
STAGE_E1 = 2
GRP5_R6 = 1 << 5
SENSE_R6C = [0xF0, 0, 0x02, 0, 0, 0, 0, 0, 0x3A, 0]
E1_DRAIN_US_R6C = 100_000
GRP1_R6 = 1 << 1
ST_CHECK_R6B = 0x11
INTRQ_MAX_US_R6B = 50_000
NPKT_R6B = 8
NODATA_R6B = {0x00, 0x20, 0x21, 0x22}
BSTOP_R6B = {0: "time (2 s after the last command, or 8 s)", 1: "8 packets answered, the next one ended E0b",
             2: "a command that is not PACKET (recorded, not answered)",
             3: "a packet with a data phase (recorded, not answered: E1)",
             4: "E2: a command recorded and not answered (stop and log)"}
ANS_R6B = {0: "not answered", 1: "CHECK taken",
           2: "a newer command came (seen at the ack: nothing answered; or the STATUS dropped)",
           3: "REQUEST SENSE served (E1 data-in)"}


def check_e0b(add, info, warn, s, ran, pkts, bend):
    """E0b: every packet without a data phase answered CHECK / NOT READY,
    INTRQ down in 50 ms, the BIOS's reaction, the stop reason, 0x17 = the
    STATUS writes with INTRQ."""
    if not ran:
        return
    if not bend:
        add("E0b: r6b end line", False, "no PF r6b end line")
        return
    add("E0b: every command logged", len(pkts) == bend["n"] and sorted(s["bpkt"]) == list(range(bend["n"])),
        f"{len(pkts)} of {bend['n']}")
    if not pkts:
        warn("E0b: no command from the BIOS", "groups 4 + 1 on, no PACKET came")
    for k, p in enumerate(pkts):
        op = p["pk"][0] & 0xFF if p["pk"] else None
        e1 = (s.get("cfg") or {}).get("stage") == STAGE_E1
        if p["w"][0] & 0xFF == PACKET_R6 and op is not None and k < NPKT_R6B and (op in NODATA_R6B
                                                                                 or e1 and op == 0x13):
            add(f"E0b packet {k} ({opcode_name(op)}): answered", p["ans"] != 0, ANS_R6B.get(p["ans"], "?"))
    answered = [(k, p) for k, p in enumerate(pkts) if p["ans"]]
    for k, p in answered:
        op = p["pk"][0] & 0xFF if p["pk"] else -1
        tag = f"E0b packet {k} ({opcode_name(op)} at {p['t']} ms)"
        if p["ans"] == 2:
            warn(f"{tag}: a newer command came before / during the answer", f"slot 0 {p['hwa']:#06x}")
        elif p["ans"] == 3:
            pass
        else:
            add(f"{tag}: CHECK / NOT READY taken (slot 1 = 0x11 after the write)", p["s1a"] & 0xFF == ST_CHECK_R6B,
                f"slot 1 {p['s1a']:#06x}, slot 0 {p['hwa']:#06x}")
        if p["ans"] != 3:
            add(f"{tag}: INTRQ down (Holly read Status) within 50 ms", p["irq_us"] <= INTRQ_MAX_US_R6B,
                "stuck: cleared by the MCU after 50 ms (ab 49)" if p["irq_us"] == 0xFFFF else
                f"{p['irq_us']} us; host Status reads {p['c24'] & 0xFF}, AltStatus {p['c24'] >> 8}")
        # Slot 24 counts since the last Command write: a BIOS that reads
        # Status and writes its next command at once leaves it 0 (run6b3).
        if p["ans"] == 1 and p["irq_us"] != 0xFFFF and not p["c24"] & 0xFF:
            info(f"{tag}: slot 24 shows no Status read", f"slot 24 {p['c24']:#06x}: it counts since the last "
                 "Command write, so the next command's write had cleared it (not a missing read)")
    # The BIOS's reaction after each answer.
    for k, p in answered:
        op = p["pk"][0] & 0xFF if p["pk"] else -1
        if k + 1 < len(pkts):
            q = pkts[k + 1]
            qop = q["pk"][0] & 0xFF if q["w"][0] & 0xFF == PACKET_R6 and q["pk"] else None
            dt = q["t"] - p["t"]
            if qop is None:
                info(f"E0b: after the CHECK for packet {k}",
                     f"command {q['w'][0] & 0xFF:#04x} (not PACKET) {dt} ms later")
            elif qop == 0x13:
                info(f"E0b: after the answer to packet {k}", f"REQUEST SENSE {dt} ms later"
                     + (" (served by E1)" if (s.get("cfg") or {}).get("stage") == STAGE_E1 else
                        " (asks for the sense data: a data phase, not served in E0b -> E1)"))
            elif qop == op:
                warn(f"E0b: after the CHECK for packet {k}: the same packet again",
                     f"{opcode_name(qop)} {dt} ms later")
            else:
                info(f"E0b: after the CHECK for packet {k}", f"{opcode_name(qop)} {dt} ms later")
        else:
            warn(f"E0b: after the CHECK for packet {k}: no further command",
                 f"the BIOS sent nothing more (stop: {BSTOP_R6B.get(bend['stop'], '?')})")
    info("E0b: stop", BSTOP_R6B.get(bend["stop"], "?") + f"; {bend['n']} command(s), {bend['nstat']} STATUS "
         f"write(s) with INTRQ, {bend['drop']} overtaken")
    if bend["stop"] == 3 and pkts and pkts[-1]["pk"]:
        info("E0b: the data-phase packet (not answered)", opcode_name(pkts[-1]["pk"][0] & 0xFF))
    fin = s.get("fin") or {}
    if fin:
        # E1: one rise per STATUS the sense exchange really posted (DRQ, completion).
        n_ok = sum(1 for p in pkts if p["ans"] == 1) + sum(
            bool(q["st"] & 4) + bool(q["st"] & 32) for q in s.get("sns") or [])
        add("E0b: INTRQ rises (0x17) between the answers taken and the STATUS / INTRQ writes made",
            n_ok <= fin[0x17] <= bend["nstat"],
            f"0x17 {fin[0x17]}, taken {n_ok}, writes {bend['nstat']} ({bend['drop']} overtaken)")
        rtp = [(k, p["rt"]) for k, p in enumerate(pkts) if p.get("rt")]
        if rtp:
            warn("E0b: answer writes retried (a read-back differed)",
                 "; ".join(f"packet {k}: " + ",".join(n for b, n in ((1, "IRR"), (2, "ERROR"), (4, "STATUS"),
                                                                    (8, "INTRQ"), (16, "ack"),
                                                                    (32, "STATUS without INTRQ"),
                                                                    (64, "byte count"), (128, "FIFO push"))
                                    if m & b)
                           for k, m in rtp))
    for q in s.get("sns") or []:
        nw = (q["n"] + 1) // 2
        tag = f"E1 REQUEST SENSE (packet {q['k']}, {q['n']} bytes)"
        lv, irq, s1 = q["lv"], q["irq"], q["s1"]
        if q["st"] & 128:
            warn(f"{tag}: a newer command or a reset ended the exchange", f"st={q['st']:#04x}")
        add(f"{tag}: every step (ack, staged, DRQ STATUS, INTRQ, drained, completion, INTRQ)",
            q["st"] == 0x7F, f"st={q['st']:#04x}")
        if q["st"] & 2:
            add(f"{tag}: read FIFO empty before, {nw} words after the pushes", lv[0] == 0 and lv[1] == nw,
                f"levels {lv[0]} -> {lv[1]}")
        if q["st"] & 4:
            add(f"{tag}: data-in STATUS 0x58 (DRDY|DSC|DRQ) taken", s1[0] & 0xFF == 0x58, f"slot 1 {s1[0]:#06x}")
        if q["st"] & 8:
            add(f"{tag}: INTRQ (DRQ) down within 50 ms", irq[0] <= INTRQ_MAX_US_R6B, f"{irq[0]} us")
        if q["st"] & 16:
            add(f"{tag}: the host drained the FIFO with {nw} Data reads within 100 ms",
                lv[2] == 0 and q["rds"] == nw and q["drain_us"] <= E1_DRAIN_US_R6C,
                f"{q['rds']} Data reads in {q['drain_us']} us")
            info(f"{tag}: bytes sent", " ".join(f"{x:02x}" for x in SENSE_R6C[:q["n"]])
                 + " (F0, sense key 2 NOT READY, ASC 3A MEDIUM NOT PRESENT)")
        if q["st"] & 32:
            add(f"{tag}: completion STATUS 0x50 taken", s1[1] & 0xFF == 0x50, f"slot 1 {s1[1]:#06x}")
        if q["st"] & 64:
            add(f"{tag}: INTRQ (completion) down within 50 ms", irq[1] <= INTRQ_MAX_US_R6B, f"{irq[1]} us")



# ---- E2 (ps-run6e): the table-driven PIO responder (psload::run6e, mirrored) ------------------------
#
# A second implementation of psload::run6e in Python: the fake discs, the drive state, the plan of
# every command, the replies, the sector pattern. check_e2 replays the logged packets through it and
# compares what the firmware says it sent (byte count, CRC-32, first words) with what it should
# have. parse_table_r6e checks the shared constants against run6e.rs.

TABLE_R6E = os.path.join(REPO, "common", "psload", "src", "run6e.rs")
STAGE_E2 = 3
NPKT_E2 = 64
MAX_SECTORS_E2 = 16
NOTREADY_MS_E2 = 1000
E2_DRAIN_US = 100_000
MODE_INIT_E2 = [0] * 9 + [8]
MODE_ID_E2 = b"NETGD   Rev 5.00E21129"
SECTOR_TAG_E2 = b"NETGD E2 SECTOR "
VAR_KNOWN_E2 = 0x0071FF33
TM_AUDIO, TM_MODE1, TM_MODE2 = 0, 1, 2
# Tracks: (no, fad, len, mode, session).
DISCS_E2 = [
    {"d": 0, "fmt": 0x00, "t": [(1, 150, 4500, TM_AUDIO, 1)], "nses": 1, "hd": 0},
    {"d": 1, "fmt": 0x10, "t": [(1, 150, 1000, TM_MODE1, 1)], "nses": 1, "hd": 0},
    {"d": 2, "fmt": 0x20, "t": [(1, 150, 300, TM_AUDIO, 1), (2, 11850, 1000, TM_MODE2, 2)], "nses": 2, "hd": 0},
    {"d": 3, "fmt": 0x80, "t": [(1, 150, 300, TM_MODE1, 1), (2, 750, 300, TM_AUDIO, 1), (3, 45150, 2000, TM_MODE1, 2)],
     "nses": 2, "hd": 45150},
    {"d": 7, "fmt": 0x00, "t": [], "nses": 0, "hd": 0},
]
# The CD_READ start the boot-area rule predicts for each disc.
BOOT_E2 = {1: 150, 2: 11850, 3: 45150}
WHY_E2 = {0: "none", 1: "unknown opcode", 2: "0x71 (security, D-1: never answered with data)",
          3: "a DMA read (E3)", 4: "a CD_READ form not served (MSF / raw / type / audio / byte count)",
          5: "a CD_READ outside the data track", 6: "a CD_READ of more than 16 sectors",
          7: "SET_MODE (variant bit 15)", 8: "IDENTIFY PACKET DEVICE (D-3)", 9: "64 commands",
          10: "the variant's stop stage", 11: "an ATA command (not SET FEATURES / IDENTIFY)"}
ACT_E2 = {0: "stop", 1: "GOOD", 2: "CHECK", 3: "data-in", 4: "PIO read", 5: "data-out"}
TUR_E2 = {0: "A GOOD", 1: "B UA 6/28 then GOOD", 2: "C UA 6/29 then GOOD", 3: "D NOT READY 1 s, 6/28, GOOD"}
STAGE_NAME_E2 = {0: "none", 1: "before the first data phase", 2: "after GET_TOC", 3: "after 0x70",
                 4: "at CD_READ", 5: "after the first sector"}
# Commands that come only with a disc (milestone M1).
DISC_OPS_E2 = {0x14, 0x15, 0x70, 0x71, 0x30, 0x31}
AB_R6.update({58: "E2: a block's pushes (read FIFO level / 400 ms)", 59: "E2: a block not drained in 100 ms",
              60: "E2: SET_MODE data-out words", 61: "E2: table guard (firmware bug)",
              62: "E2: SECNR rewrite did not read back"})
OPCODE_R6.update({0xEF: "SET_FEATURES (ATA)", 0xA1: "IDENTIFY_PACKET (ATA)"})
GOOD_E2 = ("good", 0, 0x50)


def parse_table_r6e(path=TABLE_R6E):
    """run6e.rs / run6.rs: the constants this mirror depends on."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    with open(TABLE_R6, encoding="utf-8") as f:
        t6 = f.read()
    for pat in (r'pub const MODE_ID: \[u8; 22\] = \*b"NETGD   Rev 5\.00E21129";',
                r'pub const SECTOR_TAG: \[u8; 16\] = \*b"NETGD E2 SECTOR ";',
                r"pub const MODE_INIT: \[u8; MODE_SET\] = \[0, 0, 0, 0, 0, 0, 0, 0, 0, 8\];",
                r"pub const NPKT_E2: usize = 64;", r"pub const MAX_SECTORS: u32 = 16;",
                r"pub const NOTREADY_MS: u32 = 1_000;", r"pub const E2_DRAIN_MS: u32 = 100;",
                r"trk\(1, 150, 1000, TM_MODE1, 1\)", r"trk\(2, 11850, 1000, TM_MODE2, 2\)",
                r"trk\(3, 45150, 2000, TM_MODE1, 2\)", r"trk\(1, 150, 4500, TM_AUDIO, 1\)"):
        if not re.search(pat, text):
            raise ValueError(f"{path}: '{pat}' not found (update psmodel)")
    if "VAR_KNOWN_E2 == 0x0071_FF33" not in t6:
        raise ValueError(f"{TABLE_R6}: VAR_KNOWN_E2 is not 0x0071_FF33 (update psmodel)")
    return {"npkt": NPKT_E2}


def var_e2(v):
    return {"obs": v & 3, "tur": v >> 4 & 3, "stage": v >> 8 & 0xF, "sec": v >> 12 & 3, "unk": v >> 14 & 1,
            "setmode_stop": v >> 15 & 1, "dma": v >> 16 & 1, "disc": v >> 20 & 7,
            "dma_off": v >> 18 & 1, "fast": v >> 19 & 1}


def variant_ok_e2(v):
    f = var_e2(v)
    return (v & ~VAR_KNOWN_E2 & 0xFFFFFFFF == 0 and f["obs"] <= 1 and f["stage"] <= 5 and f["sec"] <= 1
            and (f["disc"] <= 3 or f["disc"] == 7))


def disc_idx_e2(v):
    return {0: 1, 1: 0, 2: 2, 3: 3}.get(var_e2(v)["disc"], 4)


def variant_desc_e2(v, g=False):
    if not (variant_ok_g(v) if g else variant_ok_e2(v)):
        return f"{v:#010x} (unknown bits: ps-run6{'g' if g else 'e'} refuses it)"
    f = var_e2(v)
    d = DISCS_E2[disc_idx_e2(v)]["d"]
    e2dma = "DMA read " + ("CHECK" if f["dma"] else "stop")
    if g:
        e2dma = ("DMA read by G1 DMA (E3)" + (", fast pushes" if f["fast"] else "")) if not f["dma_off"] else (
            e2dma + " (E3 off)")
    parts = [f"D{d}", f"first TUR {TUR_E2[f['tur']]}", f"stop stage {STAGE_NAME_E2[f['stage']]}",
             "0x71 " + ("CHECK 5/20/00" if f["sec"] else "stop"), "unknown " + ("CHECK" if f["unk"] else "stop"),
             "SET_MODE " + ("stop" if f["setmode_stop"] else "accept"), e2dma,
             f"observe {2000 if f['obs'] else 11500} ms"]
    return f"{v:#010x} ({'E3' if g else 'E2'}: " + ", ".join(parts) + (", default" if v == 0 else "") + ")"


# ---- E3 (ps-run6g): a DMA CD_READ served by G1 DMA (psload::run6g, mirrored) ------------------------

TABLE_R6G = os.path.join(REPO, "common", "psload", "src", "run6g.rs")
STAGE_E3 = 4
VAR_KNOWN_G = 0x007DFF33
NDMA_MAX_G = 4
PREFILL_G = 4080
E3_DONE_US = 5000
Q_G = ["k", "st", "fad", "cnt", "pre", "pushed", "lv0", "fill_us", "first_us", "empty_us", "done_us", "d15a", "d15b",
       "tarm", "tend", "h24a", "h24b", "h25a", "h25b", "nref", "nskip", "nslow", "nchunk"]
QS_G = {"filled": 1, "armed": 2, "moved": 4, "pushed": 8, "empty": 16, "off": 32, "host": 64, "fast": 128}
QS_FULL_G = 0x3F
WHY_E2[12] = "more than 4 DMA reads in a run (E3)"
ACT_E2[6] = "DMA read (E3)"
STAGE_NAME_E2[6] = "after a drained DMA read"
AB_R6.update({63: "E3: a chunk's pushes (read FIFO level / 6.6 s)", 64: "E3: no word left the FIFO in 300 ms",
              65: "E3: the FIFO stood still 300 ms (or 6.6 s in all)", 66: "E3: the level rose with DMA on",
              67: "E3: DMARQ pad high outside the data phase", 68: "E3: the host ended a second data phase",
              69: "E3: slot 19 (DMA mode) did not read back"})
SE3 = {"d": re.compile(rf"PF e3 d w={_L}"), "sum": re.compile(rf"PF e3 sum w={_L}")}


def parse_table_r6g(path=TABLE_R6G):
    """run6g.rs: the constants this mirror depends on."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    for pat in (r"VAR_KNOWN_G == 0x007D_FF33", r"pub const VAR_G_DMA_OFF: u32 = 1 << 18;",
                r"pub const VAR_G_FAST: u32 = 1 << 19;", r"pub const STAGE_AFTER_DMA: u8 = 6;",
                r"pub const NDMA_MAX: u8 = 4;", r"pub const WHY_DMA_MAX: u8 = 12;", r"pub const ACT_DMA: u8 = 6;",
                r"PREFILL_WORDS == 4080", r"pub const E3_DONE_US: u32 = 5_000;", r"pub const NQ: usize = 23;",
                r"pub const Q_TARM: usize = 13;", r"pub const Q_NCHUNK: usize = 22;", r"pub const QS_OFF: u16 = 32;",
                r"pub const AB_E3_PUSH: u8 = 63;", r"pub const AB_E3_XFER: u8 = 69;",
                r"let _ = bc;\s+match plan\(d, v, cmd, feat & !1, 0, p, now\)"):
        if not re.search(pat, text):
            raise ValueError(f"{path}: '{pat}' not found (update psmodel)")
    return {"ndma": NDMA_MAX_G}


def variant_ok_g(v):
    f = var_e2(v)
    return (v & ~VAR_KNOWN_G & 0xFFFFFFFF == 0 and f["obs"] <= 1 and f["stage"] <= 6 and f["sec"] <= 1
            and (f["disc"] <= 3 or f["disc"] == 7))


def chunks_g(nw):
    """psload::run6g::chunk_words over a read of nw words."""
    out = []
    while nw > sum(out):
        out.append(min(nw - sum(out), PREFILL_G))
    return out


def parse_log_e3(text):
    out = {"d": [], "sum": None}
    for line in text.splitlines():
        m = SE3["d"].search(line)
        if m:
            w = ints(m.group(1))
            if len(w) == len(Q_G):
                out["d"].append(dict(zip(Q_G, w)))
            continue
        m = SE3["sum"].search(line)
        if m:
            w = ints(m.group(1))
            if len(w) == 4:
                out["sum"] = {"n": w[0], "done": w[1], "host": w[2], "fast": w[3]}
    return out


def ctl_e2(t):
    return (0 if t[3] == TM_AUDIO else 4) << 4 | 1


def b24_e2(x):
    return [x >> 16 & 0xFF, x >> 8 & 0xFF, x & 0xFF]


class DrvE2:
    """psload::run6e::Drv and its functions (plan, after, reply)."""

    def __init__(self, v, g=False):
        self.v = v
        self.g = g
        self.ndone = 0
        self.nserved = 0
        self.di = disc_idx_e2(v)
        self.dk = DISCS_E2[self.di]
        self.drv = 7 if self.di == 4 else 2
        self.head = 150
        self.sense = (0, 0, 0)
        self.mode = list(MODE_INIT_E2)
        self.ntur = 0
        self.t_tur0 = 0
        self.seen = set()
        self.nsec = 0

    def secnr_lo(self):
        return self.dk["fmt"] | self.drv

    def check(self, key, asc, ascq):
        self.sense = (key, asc, ascq)
        return ("check", key << 4, 0x11)

    def track_at(self, fad):
        return next((t for t in self.dk["t"] if t[1] <= fad < t[1] + t[2]), None)

    def plan(self, cmd, feat, bc, p, now):
        """plan (E2), or psload::run6g::plan_g for a ps-run6g log."""
        if self.g:
            f = var_e2(self.v)
            if f["stage"] == 6 and self.ndone >= 1:
                return ("stop", 10)
            if not f["dma_off"] and cmd == PACKET_R6 and p[0] == 0x30 and feat & 1:
                a = self.plan_e2(cmd, feat & ~1, 0, p, now)
                if a[0] == "read":
                    return ("stop", 12) if self.nserved >= NDMA_MAX_G else ("dma", a[1], a[2])
                return a
        return self.plan_e2(cmd, feat, bc, p, now)

    def plan_e2(self, cmd, feat, bc, p, now):
        f = var_e2(self.v)
        rd = cmd == PACKET_R6 and p[0] in (0x30, 0x31)
        if (f["stage"] == 2 and "toc" in self.seen) or (f["stage"] == 3 and "70" in self.seen) or (
                f["stage"] == 4 and rd):
            return ("stop", 10)
        a = self.plan0(cmd, feat, bc, p, now, f)
        if f["stage"] == 1 and a[0] in ("in", "read", "out"):
            return ("stop", 10)
        return a

    @staticmethod
    def cut(gen, off, n, bc):
        n = min(n, bc) if bc else n
        return GOOD_E2 if n == 0 else ("in", gen, off, n)

    def window(self, gen, size, off, ln, bc):
        if ln == 0:
            return GOOD_E2
        if off + ln > size:
            return self.check(5, 0x24, 0)
        return self.cut(gen, off, ln, bc)

    def plan0(self, cmd, feat, bc, p, now, f):
        if cmd != PACKET_R6:
            return {0xEF: ("good", 0, 0x50, "ata"), 0xA1: ("stop", 8)}.get(cmd, ("stop", 11))
        op = p[0]
        if self.di == 4 and op != 0x13:
            return self.check(2, 0x3A, 0)
        if op == 0x00:
            if self.ntur == 0:
                self.t_tur0 = now
            self.ntur += 1
            if f["tur"] == 3 and (now - self.t_tur0) & 0xFFFFFFFF < NOTREADY_MS_E2:
                return self.check(2, 4, 1)
            if f["tur"] and "ua" not in self.seen:
                self.seen.add("ua")
                return self.check(6, 0x29 if f["tur"] == 2 else 0x28, 0)
            return GOOD_E2
        if op == 0x10:
            return self.window("stat", 10, p[2], p[4], bc)
        if op == 0x11:
            return self.window("mode", 32, p[2], p[4], bc)
        if op == 0x12:
            if f["setmode_stop"]:
                return ("stop", 7)
            if p[4] == 0:
                return GOOD_E2
            if p[2] + p[4] > 10:
                return self.check(5, 0x24, 0)
            return ("out", p[2], p[4])
        if op == 0x13:
            return self.cut("sense", 0, min(p[4], 10), bc)
        if op == 0x14:
            return self.cut("toc", 0, min(p[3] << 8 | p[4], 408), bc)
        if op == 0x15:
            return self.check(5, 0x24, 0) if p[2] > self.dk["nses"] else self.cut("ses", 0, min(p[4], 6), bc)
        if op in (0x20, 0x22):
            self.drv = 3
            return GOOD_E2
        if op == 0x21:
            self.drv = 1
            return GOOD_E2
        if op == 0x40:
            return self.cut("scd", 0, min(p[3] << 8 | p[4], 100 if p[1] & 0xF == 0 else 14), bc)
        if op in (0x30, 0x31):
            return self.read(f, feat, bc, p)
        if op == 0x70:
            return GOOD_E2
        if op == 0x71:
            return self.check(5, 0x20, 0) if f["sec"] == 1 else ("stop", 2)
        return self.check(5, 0x20, 0) if f["unk"] else ("stop", 1)

    def read(self, f, feat, bc, p):
        if feat & 1:
            return self.check(5, 0x24, 0) if f["dma"] else ("stop", 3)
        fl = p[1]
        fad = p[2] << 16 | p[3] << 8 | p[4]
        cnt = p[8] << 16 | p[9] << 8 | p[10]
        if cnt == 0:
            return GOOD_E2
        if fl & 1 or fl & 0xF0 != 0x20 or (bc and bc < 2048):
            return ("stop", 4)
        if cnt > MAX_SECTORS_E2:
            return ("stop", 6)
        t = self.track_at(fad)
        if t is None or fad + cnt > t[1] + t[2]:
            return ("stop", 5)
        if t[3] == TM_AUDIO:
            return ("stop", 4)
        want = {0: t[3], 2: TM_MODE1, 4: TM_MODE2}.get(fl >> 1 & 7)
        if want is None:
            return ("stop", 4)
        if want != t[3]:
            return self.check(5, 0x64, 0)
        return ("read", fad, cnt)

    def after(self, a, p, sent):
        if a[0] == "dma":
            a = ("read", a[1], a[2])
        if a[0] == "in" and a[1] == "sense":
            self.sense = (0, 0, 0)
        elif a[0] == "in" and a[1] == "toc":
            self.seen.add("toc")
        elif a[0] == "read":
            self.head = a[1] + sent
            self.drv = 1
            self.nsec += sent
        elif a == GOOD_E2 and p[0] == 0x70:
            self.seen.add("70")

    def leadout(self):
        t = self.dk["t"]
        return t[-1][1] + t[-1][2] if t else 0

    def reply(self, gen, p):
        dk = self.dk
        if gen == "stat":
            t = self.track_at(self.head)
            if t:
                ca, no = ctl_e2(t), t[0]
            else:
                prev = [x for x in dk["t"] if x[1] <= self.head]
                ca, no = 0x41, (prev[-1][0] if prev else 1)
            return [self.drv, dk["fmt"] | 0x0F, ca, no, 1] + b24_e2(self.head) + [0, 0]
        if gen == "mode":
            return self.mode + list(MODE_ID_E2)
        if gen == "sense":
            k, a, q = self.sense
            return [0xF0, 0, k & 0x0F, 0, 0, 0, 0, 0, a, q]
        if gen == "scd":
            n = 100 if p[1] & 0xF == 0 else 14
            o = [0] * n
            o[1], o[3] = 0x15, n
            return o
        if gen == "toc":
            o = [0xFF] * 408
            area = p[1] & 1
            sel = [t for t in dk["t"] if not dk["hd"] or (t[1] >= dk["hd"]) == bool(area)]
            for t in sel:
                o[(t[0] - 1) * 4:(t[0] - 1) * 4 + 4] = [ctl_e2(t)] + b24_e2(t[1])
            if sel:
                f, la = sel[0], sel[-1]
                o[396:408] = [ctl_e2(f), f[0], 0, 0, ctl_e2(la), la[0], 0, 0, ctl_e2(la)] + b24_e2(la[1] + la[2])
            return o
        o = [self.drv, 0, 0, 0, 0, 0]
        if p[2] == 0:
            o[2:6] = [dk["nses"]] + b24_e2(self.leadout())
        else:
            t = next((x for x in dk["t"] if x[4] == p[2]), None)
            if t:
                o[2:6] = [t[0]] + b24_e2(t[1])
        return o


def sector_bytes_e2(fad):
    """psload::run6e::sector_byte for one 2048-byte sector."""
    return SECTOR_TAG_E2 + fad.to_bytes(4, "big") + bytes((i + fad) & 0xFF for i in range(20, 2048))


def data_in_e2(d, a, p, blocks=None):
    """The bytes a data-in act pushes (an odd tail padded 0): In -> the
    reply window, Read -> the sectors (the first `blocks` only)."""
    if a[0] in ("read", "dma"):
        n = a[2] if blocks is None else blocks
        return b"".join(sector_bytes_e2(a[1] + i) for i in range(n))
    full = d.reply(a[1], p)
    _, _, off, n = a
    return bytes(full[off:off + n]) + b"\0" * (n & 1)


def words_le(b):
    return [b[i] | b[i + 1] << 8 for i in range(0, len(b) - 1, 2)]


SE2 = {
    "x": re.compile(rf"PF e2 x k={_N} a={_N} why={_N} st={_X} rt={_X} blk={_N} n={_N} ck={_X} crc={_X} hd={_L} "
                    rf"irq={_N} sec={_X} push_us={_N} drain_us={_N} rds={_N}"),
    "sum": re.compile(rf"PF e2 sum var={_X} d={_N} n={_N} why={_N} k={_N} nsec={_N} secnr={_X} head={_N} "
                      rf"seen={_X} ntur={_N}"),
}


def parse_log_e2(text):
    out = {"x": {}, "sum": None}
    hx = lambda x: int(x, 16)  # noqa: E731
    for line in text.splitlines():
        m = SE2["x"].search(line)
        if m:
            g = m.groups()
            out["x"][int(g[0])] = {"a": int(g[1]), "why": int(g[2]), "st": hx(g[3]), "rt": hx(g[4]),
                                   "blk": int(g[5]), "n": int(g[6]), "ck": hx(g[7]), "crc": hx(g[8]),
                                   "hd": ints(g[9]), "irq": int(g[10]), "sec": hx(g[11]), "push_us": int(g[12]),
                                   "drain_us": int(g[13]), "rds": int(g[14])}
            continue
        m = SE2["sum"].search(line)
        if m:
            g = m.groups()
            out["sum"] = {"var": hx(g[0]), "d": int(g[1]), "n": int(g[2]), "why": int(g[3]), "k": int(g[4]),
                          "nsec": int(g[5]), "secnr": hx(g[6]), "head": int(g[7]), "seen": hx(g[8]),
                          "ntur": int(g[9])}
    return out


def act_code_e2(a):
    return {"dma": 6, "stop": 0, "good": 1, "check": 2, "in": 3, "read": 4, "out": 5}[a[0]]


def act_text_e2(a):
    if a[0] == "stop":
        return f"stop ({WHY_E2.get(a[1], '?')})"
    if a[0] in ("good", "check"):
        return "GOOD" if a[0] == "good" else f"CHECK err {a[1]:#04x}"
    if a[0] == "in":
        return f"data-in {a[1]} [{a[2]}:{a[2] + a[3]}]"
    if a[0] == "read":
        return f"PIO read FAD {a[1]} x{a[2]}"
    if a[0] == "dma":
        return f"DMA read FAD {a[1]} x{a[2]}"
    return f"data-out [{a[1]}:{a[1] + a[2]}]"


# run6e::XS_*: ack, data, completion posted, its INTRQ down, dropped, stopped after a block.
XS_E2 = {"ack": 1, "data": 2, "done": 4, "irq": 8, "drop": 16, "stop": 32}


def check_e2(add, info, warn, s, ran, pkts, bend, var, g=False):
    """E2: replay every logged command through the Python model: each
    answer as the table says (act, stop reason), the data sent (bytes,
    CRC-32, first words), every step of the exchange, SECNR, the INTRQ
    count; the flow; milestones M1 / M2."""
    if not ran:
        return
    if not bend:
        add("E2: r6b end line", False, "no PF r6b end line")
        return
    e2 = s.get("e2") or {"x": {}, "sum": None}
    sm = e2["sum"]
    add("E2: e2 sum line", sm is not None, "no PF e2 sum line" if sm is None else
        f"D{sm['d']}, {sm['n']} record(s), why {sm['why']} ({WHY_E2.get(sm['why'], '?')})")
    if var is None:
        var = sm["var"] if sm else 0
    add(f"E2: variant {variant_desc_e2(var, g)}", (variant_ok_g(var) if g else variant_ok_e2(var))
        and (sm is None or sm["var"] == var),
        "" if sm is None or sm["var"] == var else f"sum var {sm['var']:#010x}")
    add("E2: every command logged", len(pkts) == bend["n"] and sorted(s["bpkt"]) == list(range(bend["n"])),
        f"{len(pkts)} of {bend['n']}")
    d = DrvE2(var, g)
    flow, m1, m2, posts = [], False, False, 0
    e3 = s.get("e3") or {"d": [], "sum": None}
    e3q = {q["k"]: q for q in e3["d"]}
    m3 = False
    prev_op, rep, stopped = None, 0, False
    for k, pr in enumerate(pkts):
        x = e2["x"].get(k)
        cmd = pr["w"][0] & 0xFF
        feat = pr["w"][0] >> 8
        bc = (pr["w"][2] >> 8) | (pr["w"][3] & 0xFF) << 8
        p = (pkt_bytes(pr["pk"]) + [0] * 12)[:12] if pr["pk"] else [0] * 12
        name = opcode_name(p[0]) if cmd == PACKET_R6 else opcode_name(cmd)
        tag = f"E2 command {k} ({name} at {pr['t']} ms)"
        if stopped:
            add(f"{tag}: no command taken after a stop", False, "")
            continue
        if k >= NPKT_E2:
            info(tag, "the 65th command: E2's budget, recorded and not answered")
            flow.append(f"{name} budget stop")
            continue
        if x is None:
            add(f"{tag}: PF e2 x record", False, "missing")
            continue
        a = d.plan(cmd, feat, bc, p, pr["t"])
        add(f"{tag}: answered as the table says ({act_text_e2(a)})",
            x["a"] == act_code_e2(a) and x["why"] == (a[1] if a[0] == "stop" else x["why"]),
            f"firmware a={x['a']} ({ACT_E2.get(x['a'], '?')}) why={x['why']}")
        info(f"{tag}: packet", f"bytes {' '.join(f'{b:02x}' for b in p)}, features {feat:#04x} (DMA {feat & 1}), "
             f"byte count {bc}" if cmd == PACKET_R6 else f"ATA command {cmd:#04x}, features {feat:#04x}")
        if cmd == PACKET_R6 and p[0] == prev_op:
            rep += 1
            if rep == 2:
                warn(f"{tag}: the same opcode a third time in a row", "the BIOS may dislike the answer before")
        else:
            prev_op, rep = (p[0] if cmd == PACKET_R6 else None), 0
        if cmd == PACKET_R6 and p[0] in DISC_OPS_E2 and d.di != 4:
            m1 = True
        if a[0] == "stop":
            stopped = True
            flow.append(f"{name} STOP ({WHY_E2.get(a[1], '?')})")
            if a[1] == 2:
                info(f"{tag}: 0x71 length field", f"bytes 3..4 = {p[3] << 8 | p[4]}")
            if a[1] == 3:
                info(f"{tag}: DMA read", f"FAD {p[2] << 16 | p[3] << 8 | p[4]}, {p[8] << 16 | p[9] << 8 | p[10]} "
                     "sector(s): the boot area by DMA (E3)")
            continue
        data = a[0] in ("in", "read", "out", "dma")
        full = XS_E2["ack"] | (XS_E2["data"] if data else 0) | XS_E2["done"] | XS_E2["irq"]
        st = x["st"]
        if st & XS_E2["drop"]:
            warn(f"{tag}: a newer command or a reset ended the exchange", f"st={st:#04x}")
        elif st & XS_E2["stop"]:
            info(f"{tag}: stopped after the first sector (stop stage 5)", f"st={st:#04x}")
            stopped = True
        else:
            add(f"{tag}: every step (ack, data, completion, INTRQ)", st == full, f"st={st:#04x} want {full:#04x}")
        if a[0] in ("good", "check"):
            sk = d.sense[0] << 16 | d.sense[1] << 8 | d.sense[2]
            add(f"{tag}: STATUS {a[2]:#04x}" + (f", sense {d.sense[0]}/{d.sense[1]:02x}/{d.sense[2]:02x} kept"
                                                if a[0] == "check" else ""),
                x["ck"] >> 24 == a[2] and (a[0] == "good" or x["ck"] & 0xFFFFFF == sk), f"ck={x['ck']:#010x}")
        sent = 0
        if a[0] == "dma":
            if st & XS_E2["ack"]:
                d.nserved += 1
            q = e3q.get(k)
            m3 = check_e3_read(add, info, warn, tag, a, p, x, q) or m3
            if q is not None and q["st"] & QS_G["empty"]:
                d.ndone += 1
            if st & XS_E2["data"]:
                sent = x["blk"]
                exp = BOOT_E2.get(d.dk["d"])
                if exp is not None and a[1] != exp:
                    warn(f"{tag}: CD_READ start", f"FAD {a[1]}, the boot-area rule says {exp}")
        elif a[0] in ("in", "read") and (st & XS_E2["data"] or st & XS_E2["stop"]):
            want = data_in_e2(d, a, p, x["blk"] if a[0] == "read" else None)
            add(f"{tag}: {len(want)} bytes sent, CRC-32 and first words as the model",
                x["n"] == len(want) and x["crc"] == zlib.crc32(want) and x["hd"][:min(5, len(want) // 2)]
                == words_le(want)[:5],
                f"n={x['n']} (want {len(want)}) crc={x['crc']:#010x} (want {zlib.crc32(want):#010x}) hd={x['hd']}")
            nw = len(want) // 2
            add(f"{tag}: the host read every word (slot 25 = {nw}) and drained each block in 100 ms",
                x["rds"] == nw and x["drain_us"] <= E2_DRAIN_US, f"rds={x['rds']} drain {x['drain_us']} us")
            if not st & XS_E2["stop"]:
                nblk = (len(want) + 2047) // 2048
                add(f"{tag}: {nblk} block(s) drained", x["blk"] == nblk, f"blk={x['blk']}")
            info(f"{tag}: data", " ".join(f"{b:02x}" for b in want[:16]) + (" ..." if len(want) > 16 else "")
                 + f"; push {x['push_us']} us max a block")
            posts += x["blk"]
            if a[0] == "read":
                sent = x["blk"]
                m2 = m2 or (x["blk"] >= 1 and st & XS_E2["irq"] != 0)
                exp = BOOT_E2.get(d.dk["d"])
                if exp is not None and a[1] != exp:
                    warn(f"{tag}: CD_READ start", f"FAD {a[1]}, the boot-area rule says {exp}")
        if a[0] == "out" and st & XS_E2["data"]:
            n = (a[2] + 1) // 2 * 2
            add(f"{tag}: data-out {n} bytes taken", x["n"] == n and x["blk"] == 1, f"n={x['n']}")
            b = b"".join(w.to_bytes(2, "little") for w in x["hd"][:n // 2])
            info(f"{tag}: SET_MODE data", " ".join(f"{c:02x}" for c in b))
            off = a[1]
            d.mode[off:off + a[2]] = list(b[:a[2]])
            d.mode = d.mode[:10]
            posts += 1
        if st & XS_E2["done"]:
            posts += 1
        if not st & XS_E2["drop"]:
            d.after(a, p, sent)
        if st & XS_E2["done"]:
            add(f"{tag}: SECNR low byte = the drive ({d.secnr_lo():#04x})", x["sec"] & 0xFF == d.secnr_lo(),
                f"slot 6 {x['sec']:#06x}")
            add(f"{tag}: INTRQ down within 50 ms", st & XS_E2["irq"] != 0 and x["irq"] <= INTRQ_MAX_US_R6B,
                f"{x['irq']} us")
        flow.append(f"{name} {act_text_e2(a)} @{pr['t']}")
    if pkts and not stopped and bend["stop"] == 0:
        warn("E2: after the last answer the BIOS sent nothing more", f"last: {flow[-1] if flow else '-'}")
    if len(pkts) > 1 and all(pr["pk"] and pr["pk"][0] & 0xFF == 0 for pr in pkts):
        warn("E2: only TEST UNIT READY", f"{len(pkts)} TURs: the BIOS did not take the disc")
    if not pkts:
        warn("E2: no command from the BIOS", "groups 4 + 1 + 5 on, no command came")
    info("E2: flow", "; ".join(flow) or "no command")
    (info if m1 or d.di == 4 else warn)("E2 M1: a disc-only command came (GET_TOC / REQ_SES / 0x70 / 0x71 / CD_READ)",
                                       "D7 (no disc): not expected" if d.di == 4 else ("yes" if m1 else "no"))
    info("E2 M2: a PIO CD_READ sector read and completed", "yes" if m2 else "no")
    if g:
        info("E3 M3: a DMA CD_READ drained by Holly's G1 DMA and completed (INTRQ down)", "yes" if m3 else "no")
        es = e3["sum"]
        add("E3: e3 sum line = the DMA records", es is not None and es["n"] == len(e3["d"]),
            "no PF e3 sum line" if es is None else f"{es['n']} served, {es['done']} drained, {es['host']} ended by "
            f"the host, fast pushes {es['fast']}; {len(e3['d'])} PF e3 d record(s)")
    if sm:
        add("E2: sum = the model (sectors, head, SECNR)",
            sm["nsec"] == d.nsec and sm["head"] == d.head and sm["secnr"] & 0xFF == d.secnr_lo(),
            f"nsec {sm['nsec']} (model {d.nsec}), head {sm['head']} (model {d.head}), secnr {sm['secnr']:#06x}")
        if bend["stop"] == 4:
            info("E2: stop", f"command {sm['k']}: {WHY_E2.get(sm['why'], '?')}")
    fin = s.get("fin") or {}
    if fin:
        add("E2: INTRQ rises (0x17) between the STATUS posts taken and the STATUS / INTRQ writes made",
            posts <= fin[0x17] <= bend["nstat"], f"0x17 {fin[0x17]}, taken {posts}, writes {bend['nstat']}")


def check_e3_read(add, info, warn, tag, a, p, x, q):
    """One DMA CD_READ (E3): the bytes / CRC / first words as the model, no
    PIO Data read, every step of the data phase, the chunks, DMACK's falls
    against the bursts, the completion within 5 ms of the FIFO empty.
    True = M3 (drained, completion INTRQ down)."""
    st = x["st"]
    _, fad, cnt = a
    nw = cnt * 1024
    if q is None:
        add(f"{tag}: PF e3 d record", not st & XS_E2["ack"], "missing" if st & XS_E2["ack"] else "not acked")
        return False
    qs = q["st"]
    if qs & QS_G["host"]:
        warn(f"{tag}: the host wrote a new command / reset in the exchange (no completion, back to E2)",
             f"st={qs:#04x}, {q['pushed']} of {nw} words pushed")
        return False
    add(f"{tag}: E3 every step (filled, armed, words left, all pushed, FIFO empty, DMA off)", qs & QS_FULL_G == QS_FULL_G,
        f"st={qs:#04x} want {QS_FULL_G:#04x}")
    ch = chunks_g(nw)
    add(f"{tag}: E3 {nw} words pushed in {len(ch)} chunk(s) of <= {PREFILL_G} (DMA off for each), first chunk "
        f"{ch[0]} counted", q["pushed"] == nw and q["nchunk"] == len(ch) and q["pre"] == ch[0] == q["lv0"],
        f"pushed {q['pushed']}, chunks {q['nchunk']}, first {q['pre']} (level {q['lv0']})")
    if st & XS_E2["data"]:
        want = data_in_e2(None, a, p)
        add(f"{tag}: {len(want)} bytes sent by DMA, CRC-32 and first words as the model",
            x["n"] == len(want) and x["crc"] == zlib.crc32(want) and x["hd"][:5] == words_le(want)[:5]
            and x["blk"] == cnt,
            f"n={x['n']} (want {len(want)}) crc={x['crc']:#010x} (want {zlib.crc32(want):#010x}) hd={x['hd']} "
            f"blk={x['blk']}")
        add(f"{tag}: no PIO Data read in the DMA read (slot 25 = 0)", x["rds"] == 0 and q["h25b"] == 0,
            f"slot 25 {q['h25a']} -> {q['h25b']}")
    if qs & QS_G["empty"]:
        dm = (q["d15b"] - q["d15a"]) & 0xFFFF
        dname = f"{tag}: DMACK falls (0x15) = words / 16 ({nw // 16}: one per 32-byte burst)"
        if dm == nw // 16:
            add(dname, True, f"{dm} falls ({q['d15a']} -> {q['d15b']})")
        else:
            warn(dname, f"{dm} falls ({q['d15a']} -> {q['d15b']}): Holly does not release DMACK after every burst?")
        add(f"{tag}: completion STATUS within {E3_DONE_US} us of the FIFO empty (the BIOS resets a drive BSY ~100 ms "
            f"after the data)", q["done_us"] <= E3_DONE_US, f"{q['done_us']} us")
        info(f"{tag}: E3 timing", f"prefill {q['fill_us']} us ({q['fill_us'] / max(q['pre'], 1):.1f} us/word"
             f"{', fast' if qs & QS_G['fast'] else ''}), first word out {q['first_us']} us after the arming, empty "
             f"{q['empty_us']} us, completion {q['done_us']} us later; data phase {q['tarm']}..{q['tend']} ms, "
             f"{q['nref']} refresh(es) in it, {q['nskip']} unstable level read(s), {q['nslow']} fast push(es) redone")
        info(f"{tag}: host reads in the data phase (core slot 24)",
             f"AltStatus +{(q['h24b'] >> 8) - (q['h24a'] >> 8)}, Status +{(q['h24b'] & 0xFF) - (q['h24a'] & 0xFF)}")
    return bool(qs & QS_G["empty"]) and bool(st & XS_E2["irq"])


def ab_name_r6(ab):
    return f"ab={ab} ({AB_R6.get(ab, '?')})"


def check_r6(attempts, tab, tab6, log):
    """[(name, verdict, detail)]; verdict PASS / FAIL / INFO / WARN. A
    ps-run6d log (PF r6d lines) is judged by check_r6d instead."""
    if log["r6"].get("d"):
        return check_r6d(attempts, tab, tab6, log)[0]
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    def warn(name, detail):
        res.append((name, "WARN", detail))

    src = check_r4_head(res, attempts, tab, log)
    add("Run E never walks INTRQ / DMARQ in the engine (src=false)", not src, f"src={src}")
    s = log["r6"]
    ts = s.get("tests") or {}
    c = s.get("cfg")
    g3 = c is not None and c["stage"] == STAGE_E3
    e2 = c is not None and c["stage"] in (STAGE_E2, STAGE_E3)
    e1 = c is not None and c["stage"] in (STAGE_E1, STAGE_E2, STAGE_E3)
    e0b = c is not None and c["stage"] in (STAGE_E0B, STAGE_E1, STAGE_E2, STAGE_E3)
    grp_want = GRP4_R6 | GRP1_R6 | (GRP5_R6 if e1 else 0) if e0b else GRP4_R6
    stg = c["stage"] if e0b else tab6["stage"]
    sname = "E3" if g3 else "E2" if e2 else "E1" if e1 else "E0b" if e0b else "E0a"
    var = c.get("var") if c is not None else None
    if var is None:
        var = s.get("var")
    # E2: SECNR is the variant's disc, ready (psload::run6e::secnr_word), not NO DISC.
    if e2:
        parse_table_r6e()
    if g3:
        parse_table_r6g()
    secnr_want = (0x1400 | DrvE2(var or 0).secnr_lo()) if e2 else SECNR_R6
    add(f"r6 cfg (stage {sname}, 35 write words, SECNR {secnr_want:#06x}, group "
        f"{'4 + 1 + 5' if e1 else '4 + 1' if e0b else '4'}, refresh 500 / 1500 ms)",
        c is not None and c["stage"] == stg and c["nwt"] == tab6["nwt"] and c["secnr"] == secnr_want
        and c["grp"] == grp_want and c["ref_ms"] == tab6["ref_ms"] and c["ref_max"] == tab6["ref_max"],
        "no r6 cfg line" if c is None else
        f"stage={c['stage']} nwt={c['nwt']} secnr={c['secnr']:#06x} grp={c['grp']:#06x} ref={c['ref_ms']}/"
        f"{c['ref_max']} run_ms={c['run_ms']}")
    # The run-time variant (GPBR2): latched with the arm (PF var=), echoed in
    # r6 cfg var= with the observation it chose (obs_ms) and the cap (e0a_ms).
    if c is not None and c.get("var") is not None:
        v = c["var"]
        add(f"r6 variant {variant_desc_e2(v, g3) if e2 else variant_desc_r6(tab6, v)}",
            ((variant_ok_g(v) if g3 else variant_ok_e2(v)) if e2 else variant_ok_r6(tab6, v)) and c["obs_ms"] == obs_ms_r6(tab6, v)
            and c["e0a_ms"] == tab6["e0a_ms"]
            and s.get("var", v) == v,
            f"cfg obs_ms={c['obs_ms']} (want {obs_ms_r6(tab6, v)}) e0a_ms={c['e0a_ms']} (want {tab6['e0a_ms']})"
            + ("" if s.get("var", v) == v else f"; PF var={s['var']:#010x} differs"))
    elif s.get("var") is not None:
        info("r6 variant", f"PF var={variant_desc_r6(tab6, s['var'])}; no r6 cfg var= field")
    else:
        info("r6 variant", "no var field (firmware before the variant word): the compiled-in run")

    # ---- E-pre
    e = s.get("epre")
    seq0 = None
    if e is None:
        add("E-pre", False, "no r6 epre line" + (f" ({ab_name_r6(ts['ab'])})" if ts else ""))
    else:
        add("E-pre: wrapper status with core_run = 0x03e0", e["st"] == ST_RUN_R6, f"{e['st']:#06x}")
        add("E-pre: core ID 0xc0de on dev1 (slot 0x8C; dev0 slot 12 at every mode change)",
            e["id1"] == CORE_ID_R6, f"{e['id1']:#06x}")
        add("E-pre: dev0 slot 0: DEV_ID 0, CMD_SEQ present (bit 15)", e["hw"] & 1 == 0 and e["hw"] & 0x8000 != 0,
            f"{e['hw']:#06x}")
        add("E-pre: dev1 slot 0x80: DEV_ID 1", e["hw1"] & 1 == 1, f"{e['hw1']:#06x}")
        seq0 = e["hw"] >> 8 & 0x7F
        info("E-pre: CMD_SEQ after the core reset", f"{seq0}")
        if e["ok"] or len(e["s1"]) == 2:
            add("E-pre: status right after the reset release = 0x80 (BSY)", e["s1"][0] == 0x80,
                status_name(e["s1"][0] & 0xFF))
        nwt = e["nwt"]
        wt = s.get("wt") or []
        bad = [(k, WTEST_R6[k], w) for k, w in enumerate(wt) if k < len(WTEST_R6) and w != WTEST_R6[k]]
        add(f"E-pre: slot-4 write test ({len(WTEST_R6)} words written, each read back)",
            nwt == len(WTEST_R6) and len(wt) == nwt and not bad,
            f"{nwt} written; " + ("; ".join(f"word {k}: wrote {a:#06x} read {b:#06x} (bits {a ^ b:#06x})"
                                            for k, a, b in bad[:3]) or "all read back"))
        rts = [s["rt"][n] for n in sorted(s.get("rt") or {})]
        for n, rt in enumerate(rts):
            a = rt["a"]
            if len(a) != 11:
                continue
            k, b0, rr, fr0, kind, d0, de, d1, dn, rb, fr1 = a
            v = WTEST_R6[k] if k < len(WTEST_R6) else -1
            if rr == v:
                how = "the re-read shows the word: the READ path lost it (slot 4 held it)"
            elif kind:
                how = f"the rewrite did not strobe ({WERR_R6.get(kind, '?')})"
            elif rb == v:
                how = (f"slot 4 re-read {rr:#06x} (the write had latched it), the rewrite at 100 us / 10 us took: the "
                       "WRITE path lost it")
            else:
                how = f"the rewrite read back {rb:#06x} too"
            (warn if rb == v else info)(
                f"E-pre: slot-4 retry {n} (word {k}, {v:#06x}; first read {b0:#06x})",
                f"{how}; D released {d0:#06x} early {de:#06x} settled {d1:#06x} under NWE {dn:#06x}; "
                f"free counter {fr0}->{fr1} (+{(fr1 - fr0) & 0xFFFF})")
        if rts:
            info("E-pre: slot-4 words recovered by a retry", f"{rts[-1]['nw']}")
        wd = s.get("wdn")
        if wd is not None:
            if wd["n"]:
                warn("core writes: D under NWE differed from the value (run6b3 keeps NBS high on writes, so the "
                     "FPGA cannot drive MCU_DATA: a line dip under the strobe)",
                     f"{wd['n']} write(s); last wrote {wd['val']:#06x}, saw {wd['dn']:#06x} (bits "
                     f"{wd['val'] ^ wd['dn']:#06x})")
            else:
                add("core writes: D under NWE = the value in every write (no FPGA drive, no dip)", True, "0 differed")
        ev = s.get("ev")
        fin0 = s.get("fin") or {}
        # The wait runs right before the slot-4 test: judged only if E-pre got there (no double count of
        # an earlier abort).
        reached = ev is not None and (ev["rdy0_ms"] or ev["s1"])
        if ev is None and e["nwt"] == 0:
            info("E-pre: core 0x50 before the slot-4 test", "no r6 ev line; E-pre stopped before it")
        elif ev is None:
            add("E-pre: core 0x50 (post-reset BSY over) before the slot-4 test", False, "no r6 ev line")
        elif not reached:
            info("E-pre: core 0x50 before the slot-4 test", "not reached (E-pre stopped earlier)")
        else:
            add(f"E-pre: core 0x50 (post-reset BSY over) before the slot-4 test, within {tab6['ready_ms']} ms",
                ev["s1"] == 0x50 and ev["rdy0_ms"] <= tab6["ready_ms"],
                f"{status_name(ev['s1'] & 0xFF)} after {ev['rdy0_ms']} ms (model 175 ms)")
            if ev["st"] & 1:
                # The final 0x14 / 0x16 describe the mismatch only if the run stopped there (ab 46).
                stopped = ts.get("ab") == 46
                kind, txt = ev_class_r6(ev["w"], fin0.get(0x14) if stopped else None,
                                        fin0.get(0x16) if stopped else None)
                info(f"E-pre: write-test mismatch evidence ({kind})", txt)
            if ev["st"] & 2:
                kind, txt = ev_class_r6(ev["e"], end=True)
                (info if kind == "input" else warn)("E-pre end evidence", txt)
        if nwt == len(WTEST_R6):
            add("E-pre: the slot-4 writes left COMMAND_PEND clear", e["hwwt"] & 2 == 0, f"slot 0 {e['hwwt']:#06x}")
            irq = e["irq"]
            add("E-pre: MCU_IRQn high, low on COMMAND_PEND, high again (within 100 us)",
                len(irq) == 3 and irq[0] == 1 and irq[1] != 0xFFFF and irq[2] != 0xFFFF and e["hwirq"] & 2 == 0,
                f"high before={irq[0]} low after {irq[1]} us, high after {irq[2]} us, slot 0 {e['hwirq']:#06x}"
                if len(irq) == 3 else f"irq={irq}")
            if irq and irq[1] != 0xFFFF:
                add(f"E-pre: SECNR {secnr_want:#06x} ({'the disc, ready' if e2 else 'NO DISC'}) and ERROR 0 read back",
                    e["secnr"] == secnr_want and e["err"] == 0,
                    f"slot 6 {e['secnr']:#06x}, slot 3 {e['err']:#06x}")
        if e["ok"] or e["s1"][1] == 0x50:
            add(f"E-pre: status 0x50 (DRDY|DSC) within {tab6['ready_ms']} ms of the reset release",
                e["s1"][1] == 0x50 and e["rdy_ms"] <= tab6["ready_ms"],
                f"{status_name(e['s1'][1] & 0xFF)} after {e['rdy_ms']} ms (model: 2^23 ticks = 175 ms)")
        if e["ok"]:
            da = (e["a"][1] - e["a"][0]) & 0xFFFF
            c0, c1 = e["c"][0] >> 8, e["c"][1] >> 8
            dc = c1 - c0
            add(f"E-pre: the core counts Holly's AltStatus reads as g1gate does (+-{ALT_TOL_R6}, nothing driven)",
                da > 0 and c1 < 0xFF and abs(da - dc) <= ALT_TOL_R6,
                f"g1gate 0x12 +{da}, core slot 24 high byte +{dc} ({c0} -> {c1})")
            b17, lv1, lv2 = e["bus"]
            want = bus_from_g1_r6(lv1, lv2)
            if b17 & 0x1F == want == BUS_IDLE_R6:
                add("E-pre: core slot 17 (bus state) = g1gate 0x19 / 0x1A, idle", True, f"{b17 & 0x1F:#04x}")
            else:
                warn("E-pre: core slot 17 (bus state) vs g1gate 0x19 / 0x1A",
                     f"core {b17 & 0x1F:#04x}, g1gate {want:#04x} (idle {BUS_IDLE_R6:#04x}; a read in flight?)")
            ct = e["ctr"]
            dm = [lv1] + ct[8:9]
            add("E-pre: DMACKn (0x19 bit 15) high at the window start and end (no stuck-low A8)",
                len(dm) == 2 and all(x & DMACKN_R6 for x in dm), " ".join(f"{x:#06x}" for x in dm)
                + ("" if len(dm) == 2 else " (no end sample)"))
            add("E-pre end: healthy, no fault / mismatch, no other CS read / write / DMACK / DC_RSTn / INTRQ, "
                "no dev1 command",
                len(ct) >= 8 and ct[0] == ST_RUN_R6 and ct[1] == 0 and ct[2:7] == [0] * 5 and ct[7] & 2 == 0,
                f"st={ct[0]:#06x} flt|mis={ct[1]} rdo={ct[2]} wr={ct[3]} dmack={ct[4]} rst={ct[5]} intrq={ct[6]} "
                f"dev1={ct[7]:#06x}")
        add("E-pre passed", e["ok"], "yes" if e["ok"] else ab_name_r6(ts.get("ab", -1)))

    # ---- E0a: the refreshes
    refs = [s["ref"][k] for k in sorted(s["ref"])]
    ran_e0a = bool(e and e["ok"])
    if ran_e0a:
        add("E0a: group 4 enabled (refresh records)", len(refs) >= 1, f"{len(refs)} record(s)")
    elif refs:
        add("E0a: no refresh without a passed E-pre", False, f"{len(refs)} record(s)")
    bend = s.get("bend") or {}
    nstat = bend.get("nstat", 0) if e0b else 0
    # E3: the data phases (arming refresh .. DMA off, ms) and the DMACK falls allowed after each.
    wins = [((q["tarm"] - 20) & 0xFFFF, q["tend"] & 0xFFFF, q["d15b"]) for q in (s.get("e3") or {}).get("d", [])
            if q["st"] & QS_G["armed"]] if g3 else []

    def in_win(t):
        return any(a <= t <= b for a, b, _ in wins)

    def dmack_ok(r):
        if in_win(r["t"]):
            return True
        allowed = max([n for a, b, n in wins if b < r["t"]], default=0)
        return r["dmack"] == allowed and r["lv1"] & DMACKN_R6 and not r["lv1"] & 2

    if refs:
        sick = [f"#{k} st={r['st']:#06x} rst={r['rst']} dmack={r['dmack']} intrq={r['intrq']} 0x19={r['lv1']:#06x}"
                for k, r in enumerate(refs)
                if r["st"] != ST_RUN_R6 or r["rst"] or r["intrq"] > nstat or e0b and r["lv1"] & 1
                or (not dmack_ok(r) if g3 else (r["dmack"] or not r["lv1"] & DMACKN_R6))]
        add("E0a: every refresh healthy (status 0x03e0, no DC_RSTn fall, "
            + ("DMACK falls only in a data phase, DMACKn high and DMARQ low outside, " if g3 else
               "no DMACK fall, DMACKn high, ")
            + ("INTRQ rises <= the CHECK answers)" if e0b else "no INTRQ rise)"),
            not sick,
            "; ".join(sick[:3]) or f"{len(refs)} records")
        grp = [f"#{k} 0x1A={r['lv2']:#06x}" for k, r in enumerate(refs)
               if ((r["lv2"] & LV2_GRP_R6 != grp_want | 4 if in_win(r["t"]) else
                    r["lv2"] & LV2_GRP_R6 & ~4 != grp_want) if g3 else r["lv2"] & LV2_GRP_R6 != grp_want)]
        add("E0a: grp_en = group 4 " + ("+ 1 (INTRQ) + 5 (DATA[15:8])" if e1 else "+ 1 (INTRQ)" if e0b else "only")
            + (" (+ 2 DMARQ in a data phase)" if g3 else "") + " after every refresh", not grp,
            "; ".join(grp[:3]) or ("bits 4, 1 and 5" if e1 else "bits 4 and 1" if e0b else "bit 4 only"))
        gaps = [(refs[k]["t"] - refs[k - 1]["t"]) & 0xFFFF for k in range(1, len(refs))]
        add(f"E0a: refresh intervals <= {tab6['ref_max']} ms", all(g <= tab6["ref_max"] for g in gaps),
            f"max {max(gaps)} ms over {len(gaps)} interval(s)" if gaps else "one record")
        v0 = refs[0]["vhi"] << 16 | refs[0]["vlo"]
        v1 = refs[-1]["vhi"] << 16 | refs[-1]["vlo"]
        fin1 = s.get("fin") or {}
        if len(refs) == 1 and fin1:
            # One refresh (at the group's enable): judge against the final words.
            v1 = fin1[0x11] << 16 | fin1[0x10]
        if v1 > v0:
            add("E0a: compared samples grew after group 4 (the core's drive was monitored)", True, f"{v0} -> {v1}")
        else:
            warn("E0a: compared samples did not grow after group 4",
                 f"{v0} -> {v1}: the core may not have driven DATA[7:0]")
        alt = [r["alt"] for r in refs]
        info("E0a: per refresh (t ms: AltStatus, other CS reads, writes)",
             ", ".join(f"{r['t']}: {r['alt']}/{r['rdo']}/{r['wr']}" for r in refs))
        if len(alt) >= 2 and alt[-1] == alt[-2]:
            warn("E0a: the BIOS stopped polling AltStatus", f"0x12 {alt[-2]} -> {alt[-1]} in the last interval")
        devctl = refs[-1]["c26"] >> 8
        info("E0a: Device Control writes (core slot 26)", f"{devctl} (last byte {refs[-1]['c26'] & 0xFF:#04x})")

    # ---- the commands (E0b: its packet records)
    cmds = [s["bpkt"][k] for k in sorted(s["bpkt"])] if e0b else [s["cmd"][k] for k in sorted(s["cmd"])]
    pk_words = None
    if e2:
        check_e2(add, info, warn, s, ran_e0a, cmds, bend, var, g3)
    elif e0b:
        check_e0b(add, info, warn, s, ran_e0a, cmds, bend)
    elif ran_e0a and not cmds:
        warn("E0a: no command from the BIOS", "the core showed its status but no PACKET came")
    for k, cm in enumerate(cmds):
        w = cm["w"]
        op, feat = w[0] & 0xFF, w[0] >> 8
        bc = (w[2] >> 8) | (w[3] & 0xFF) << 8
        seq = cm["tok"] >> 8 & 0x7F
        tag = f"command {k} ({op:#04x} at {cm['t']} ms, CMD_SEQ {seq})"
        info(tag, f"features {feat:#04x} (DMA {feat & 1}), byte count {bc}, device {w[4]:#04x}, "
             f"IRR {w[1] & 0xFF:#04x}, token reads {cm['tries']}")
        if k == 0 and seq0 is not None:
            if seq == (seq0 + 1) & 0x7F:
                add(f"{tag}: CMD_SEQ = E-pre + 1 (the first command)", True, f"{seq0} -> {seq}")
            else:
                warn(f"{tag}: CMD_SEQ", f"{seq0} -> {seq}: other commands came first")
        if op != PACKET_R6:
            warn(f"{tag}: not PACKET", "recorded, not answered (BSY stays)")
            continue
        pk = cm["pk"]
        add(f"{tag}: PACKET, 6 words in the FIFO, read, FIFO empty after",
            cm["lvl"] == 6 and len(pk) == 6 and cm["lend"] == 0,
            f"level {cm['lvl']}, {len(pk)} popped, level after {cm['lend']}")
        add(f"{tag}: every pop read stable", cm["pu"] == 0, f"unstable mask {cm['pu']:#04x}")
        add(f"{tag}: BSY up, DRQ down after the 6th word (the core's packet end)",
            cm["s1"] & 0x80 != 0 and cm["s1"] & 0x08 == 0, status_name(cm["s1"] & 0xFF))
        if len(pk) == 6:
            b = pkt_bytes(pk)
            info(f"{tag}: packet", f"opcode {opcode_name(b[0])}; bytes " + " ".join(f"{x:02x}" for x in b))
            if pk_words is None:
                pk_words = pk
    if len(cmds) >= 2 and cmds[0]["w"][0] & 0xFF == cmds[1]["w"][0] & 0xFF == PACKET_R6:
        if cmds[0]["pk"] == cmds[1]["pk"]:
            warn("E0a: the BIOS repeated the same packet", f"{cmds[1]['t'] - cmds[0]['t']} ms later")
        else:
            info("E0a: a second packet", f"{cmds[1]['t'] - cmds[0]['t']} ms later")

    # ---- the captures (cleared at the end of E-pre: the first 4 non-AltStatus cycles of E0a)
    fin = s.get("fin") or {}
    if fin:
        ncap = fin[0x1A] >> 10 & 7
        caps = [(fin[0x20 + 2 * i], fin[0x21 + 2 * i]) for i in range(min(ncap, 4))]
        info("captures (first non-AltStatus cycles of E0a)", "; ".join(cap_text(m, d) for m, d in caps) or "none")
        cmd_caps = [d for m, d in caps if m & 1 and m >> 6 & 1 and not m >> 4 & 1 and m >> 5 & 1 and m >> 1 & 7 == 7]
        dat_caps = [d for m, d in caps if m & 1 and m >> 6 & 1 and not m >> 4 & 1 and m >> 5 & 1 and m >> 1 & 7 == 0]
        if cmds and cmd_caps:
            add("capture: the COMMAND write = the core's command register",
                cmd_caps[0] & 0xFF == cmds[0]["w"][0] & 0xFF,
                f"captured {cmd_caps[0]:#06x}, core {cmds[0]['w'][0] & 0xFF:#04x}")
        if dat_caps and pk_words:
            n = min(len(dat_caps), 6)
            add("capture: the DATA (CS0 A=0) writes = the FIFO words, in order (A=0 write and 16-bit write path)",
                dat_caps[:n] == pk_words[:n],
                " ".join(f"{a:#06x}/{b:#06x}" for a, b in zip(dat_caps[:n], pk_words[:n])) + " (capture/FIFO)")
        elif dat_caps:
            info("capture: DATA writes", "no FIFO words to compare")

    # ---- E0a: SECNR kept (a core reset reloads LBA_LOW 0x81 and clears RESET_SEEN)
    ev = s.get("ev")
    if ran_e0a and ev is not None and ev.get("nk") is not None:
        k = ev["k"]
        if ev["st"] & 4 and len(k) == 4:
            s6, s7, fr, hw = k
            if s7 >> 8 == SECNR_R6 & 0xFF:
                why = "the host wrote the Sector Number register (LBA_LOW_PREV = 0x07)"
            elif s6 & 0xFF == 0x81 and s7 >> 8 == 0:
                why = "core reset (LBA_LOW back to its 0x81 signature, LBA_LOW_PREV 0, RESET_SEEN clear)"
            else:
                why = "unclassified"
            add("E0a: SECNR (slot 6 low byte 0x07) held in every service pass", False,
                f"{why}: slot 6 {s6:#06x}, slot 7 {s7:#06x}, slot 14 {fr}, slot 0 {hw:#06x} after {ev['nk']} check(s)")
        else:
            add("E0a: SECNR (slot 6 low byte 0x07) held in every service pass (no core reset seen)",
                ev["nk"] > 0 and not ev["st"] & 4, f"{ev['nk']} check(s)")
    elif ran_e0a:
        add("E0a: SECNR check", False, "no nk / k in the r6 ev line")

    # ---- the end
    en = s.get("end")
    if en is None:
        add("r6 end", False, "no r6 end line")
    else:
        if en["endb"] == 2:
            add("end: BSY (0x80) left on DATA[7:0]", True, ENDB_R6[2] + f" (+{en['alt']})")
        elif en["endb"] == 3:
            warn("end: BSY (0x80) left on DATA[7:0]", ENDB_R6[3] + f" (+{en['alt']})")
        else:
            info("end: BSY on DATA[7:0]", ENDB_R6.get(en["endb"], "?"))
        if en["srst"] and e2:
            # The drive's status at that reset (standby / pause / play) with the disc's format nibble.
            fmt = DrvE2(var or 0).dk["fmt"]
            add("RESET_SEEN: SECNR (the drive) written again and read back",
                en["secnr"] >> 8 == 0x14 and (en["secnr"] & 0xFF == 0x07 if fmt == 0 and DrvE2(var or 0).di == 4
                                              else en["secnr"] & 0xF0 == fmt and en["secnr"] & 0x0F in (1, 2, 3)),
                f"{en['srst']} reset(s), slot 6 {en['secnr']:#06x}")
        elif en["srst"]:
            add("RESET_SEEN: SECNR 0x1407 written again and read back", en["secnr"] == SECNR_R6,
                f"{en['srst']} reset(s), slot 6 {en['secnr']:#06x}")
        else:
            info("RESET_SEEN (SRST / RSTn)", "none")
    if not fin:
        add("final words", False, f"no / short r6 fin line (n={s.get('fin_n')})")
    else:
        flt = fin[0x04] << 16 | fin[0x03]
        add("final: no fault latched", flt == 0 and not fin[0x05] & 0x8000,
            f"fault {flt:#08x} first {fin[0x05]:#06x}")
        if fin[0x05] & 0x8000:
            info("first fault", f"ball {fin[0x05] >> 8 & 31}; levels {fin[0x07]:#06x}{fin[0x06]:04x}")
        add("final: ID word", fin[0x00] == ID_R4, f"{fin[0x00]:#06x}")
        add("final: no DC_RSTn fall, " + ("DMACK falls = the last data phase's, " if g3 else "no DMACK, ") + ("INTRQ rises <= the CHECK answers" if e0b else "no INTRQ rise")
            + ", no mismatch",
            fin[0x16] == 0 and fin[0x15] == (wins[-1][2] if wins else 0) and fin[0x17] <= nstat
            and fin[0x0F] == 0,
            f"rst={fin[0x16]} dmack={fin[0x15]} intrq={fin[0x17]} mis={fin[0x0F]}")
        add("final: core_run off, no group (0xB2 after R14)", not fin[0x02] & ST_R4["core_run"]
            and fin[0x1A] & LV2_GRP_R6 == 0, f"status {fin[0x02]:#06x}, 0x1A {fin[0x1A]:#06x}")
        # R14 was released before PCK0 stopped (the synced master bit is 0);
        # "master dropped" (bit 11) is expected after the groups were on.
        add("final: master (status bit 5) = 0: R14 released before PCK0 stopped", not fin[0x02] & ST_R4["master"],
            f"status {fin[0x02]:#06x}")
        info("final: master dropped (status bit 11)", f"{fin[0x02] >> 11 & 1} (expected 1 once group 4 was on)")
        info("final counters", f"AltStatus {fin[0x12]}, other CS reads {fin[0x13]}, writes {fin[0x14]}, compared "
             f"samples {fin[0x11] << 16 | fin[0x10]}, DATA {fin[0x18]:#06x}")
    if not ts:
        add("tests", False, "no r6 tests line")
    else:
        add("tests: no abort", ts["ab"] == 0, ab_name_r6(ts["ab"]))
        if ts["werr"]:
            add("tests: write path", False, f"{WERR_R6.get(ts['werr'], '?')}: slot {ts['wslot']} value "
                f"{ts['wval']:#06x} read {ts['wseen']:#06x}")
        full = 255
        if ts["done"] == full:
            add("tests: every stage ran, a command was taken (done = 255)", True, "")
        elif ts["ab"] == 0 and ts["done"] == full & ~DONE_R6["cmd"]:
            warn("tests: E0a ran to its end without a command", f"done={ts['done']}")
        else:
            add("tests: every stage ran (done = 255)", False, f"done={ts['done']}")
        add(f"tests: stage {sname}", ts["stage"] == stg, f"stage={ts['stage']}")
        add("tests: drive lines restored", ts["restored"], f"restored={ts['restored']}")
        info("tests", f"commands {ts['ncmd']}, refreshes {ts['nref']}, unstable re-reads {ts['unst']}, "
             f"{ts['us'] / 1e6:.2f} s, tb={ts['tb']}")
    e9 = log.get("end")
    add("s9 end: nCONFIG low, not tripped, restored",
        e9 is not None and e9.get("ncfg_low") and not e9.get("tripped") and e9.get("restored"),
        "no PF s9 end line" if e9 is None else
        f"ncfg_low={e9.get('ncfg_low')} tripped={e9.get('tripped')} restored={e9.get('restored')}")
    add("end: drive lines restored", log["r4"].get("end", {}).get("restored") is True,
        "no r4 end line" if "end" not in log["r4"] else f"restored={log['r4']['end']['restored']}")
    return res


# ---- ps-run6d: the Run E write-path diagnostic -----------------------------------------------------

# psload::run6 (checked against the file in parse_table_r6d).
WREP_R6D = [0x0010, 0x0020] * 8
DPASS_N_R6D = [35, 35, 16]
DSETTLE_R6D = [10, 100, 10]
DNWE_R6D = [2, 10, 2]
DREC_R6D = ["pre", "fr0", "kind", "d0", "de", "d1", "dn", "rb", "fr1"]
DK_RB_UNST, DK_PRE_UNST = 0x10, 0x20
DONE_R6D = 31
DPASS_NAME_R6D = ["Run E timing (settle 10 us, NWE 2 us)", "long (settle 100 us, NWE 10 us)",
                  "0x0010 -> 0x0020 x8 (Run E timing)"]
SR6D = {
    "cfg": re.compile(rf"PF r6d cfg n={_L} settle_us={_L} nwe_us={_L} early_us={_N} rec={_N}"),
    "w": re.compile(rf"PF r6d w k={_N} p={_N} v={_X} r={_L}"),
    "end": re.compile(rf"PF r6d end st={_N} n={_N} hw={_X} s1={_X} s1r={_X} rdy_ms={_N} irq={_L} hwirq={_X} "
                      rf"secnr={_X} err={_X} ctr={_L}"),
}


def parse_table_r6d(path=TABLE_R6):
    """run6.rs: the ps-run6d constants psmodel mirrors."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    for pat in (r"pub const DPASS_N: \[usize; DPASSES\] = \[NWT, NWT, NWREP\];", r"pub const NWREP: usize = 16;",
                r"pub const DSETTLE_US: \[u32; DPASSES\] = \[WR_SETTLE_US, 100, WR_SETTLE_US\];",
                r"pub const DNWE_US: \[u32; DPASSES\] = \[NWE_LOW_US, 10, NWE_LOW_US\];",
                r"w\[k\] = if k % 2 == 0 \{ 0x0010 \} else \{ 0x0020 \};", r"pub const DREC_W: usize = 9;",
                r"pub const DK_RB_UNST: u16 = 0x10;", r"pub const DK_PRE_UNST: u16 = 0x20;",
                r"pub const WR_SETTLE_US: u32 = 10;", r"pub const NWE_LOW_US: u32 = 2;"):
        if not re.search(pat, text):
            raise ValueError(f"{path}: '{pat}' not found (update psmodel's ps-run6d tables)")
    return {"n": DPASS_N_R6D, "settle": DSETTLE_R6D, "nwe": DNWE_R6D}


def dword_r6d(k):
    """psload::run6::dword: (pass, value) of record k."""
    if k < 35:
        return 0, WTEST_R6[k]
    if k < 70:
        return 1, WTEST_R6[k - 35]
    return 2, WREP_R6D[k - 70]


def parse_log_r6d(text):
    """The PF r6d lines (None if there are none)."""
    d = {"w": {}}
    hx = lambda x: int(x, 16)  # noqa: E731
    seen = False
    for line in text.splitlines():
        for key, rx in SR6D.items():
            m = rx.search(line)
            if not m:
                continue
            seen = True
            g = m.groups()
            if key == "cfg":
                d["cfg"] = {"n": ints(g[0]), "settle": ints(g[1]), "nwe": ints(g[2]), "early": int(g[3]),
                            "rec": int(g[4])}
            elif key == "w":
                k = int(g[0])
                if k in d["w"]:
                    raise ValueError(f"two PF r6d w lines for record {k}")
                r = ints(g[3])
                if len(r) != len(DREC_R6D):
                    raise ValueError(f"PF r6d w {k}: {len(r)} words")
                rec = dict(zip(DREC_R6D, r))
                rec.update({"k": k, "p": int(g[1]), "v": hx(g[2])})
                d["w"][k] = rec
            else:
                d["end"] = {"st": int(g[0]), "n": int(g[1]), "hw": hx(g[2]), "s1": hx(g[3]), "s1r": hx(g[4]),
                            "rdy_ms": int(g[5]), "irq": ints(g[6]), "hwirq": hx(g[7]), "secnr": hx(g[8]),
                            "err": hx(g[9]), "ctr": ints(g[10])}
            break
    return d if seen else None


def bits_text(m):
    return ",".join(f"D{b}" for b in range(16) if m >> b & 1) or "-"


def analyse_r6d(d):
    """Per record: the write error, the D samples, the read-back, the free
    counter (a step back = a core reset). Returns a dict of findings."""
    recs = [d["w"][k] for k in sorted(d["w"])]
    out = {"recs": recs, "bad": [], "reset": [], "slow": [], "pre": [], "werr": [], "unst": [],
           "lost": [0] * 16, "extra": [0] * 16, "lost_p": [[0] * 16 for _ in range(3)], "strobed": [0, 0, 0],
           "fail_p": [0, 0, 0]}
    # Free-counter steps inside a record (fr0 -> fr1) by pass: the median is the normal step.
    steps = {}
    for r in recs:
        r["step"] = (r["fr1"] - r["fr0"]) & 0xFFFF
        steps.setdefault(r["p"], []).append(r["step"])
    med = {p: sorted(v)[len(v) // 2] for p, v in steps.items()}
    prev = None
    for r in recs:
        k, p, v = r["k"], r["p"], r["v"]
        kind = r["kind"] & 0x0F
        if r["kind"] & DK_RB_UNST:
            out["unst"].append((k, "read-back"))
        if r["kind"] & DK_PRE_UNST:
            out["unst"].append((k, "pre-read"))
        # Slot 4 before the write = what the last read-back showed (0 at the first: the core's reset value).
        want_pre = 0 if prev is None else prev["rb"]
        if r["pre"] != want_pre:
            out["pre"].append((k, want_pre, r["pre"]))
        # A core reset between fr0 and fr1 restarts the counter at 0: the step (mod 2^16) is then
        # unrelated to the normal one (off by more than a quarter, at least 10 us = 480 ticks).
        if med.get(p) and abs(r["step"] - med[p]) > max(med[p] // 4, 480):
            out["reset"].append((k, r["fr0"], r["fr1"], r["step"], med[p]))
        if kind:
            out["werr"].append((k, v, kind, r["d0"], r["d1"]))
            prev = r
            continue
        out["strobed"][p] += 1
        slow = v & ~r["de"] & 0xFFFF
        if slow:
            out["slow"].append((k, v, slow))
        if r["d1"] != v or r["dn"] != v:
            out["werr"].append((k, v, 9, r["d1"], r["dn"]))
        if r["rb"] != v:
            out["fail_p"][p] += 1
            lost, extra = v & ~r["rb"] & 0xFFFF, r["rb"] & ~v & 0xFFFF
            out["bad"].append((k, p, v, r["rb"], lost, extra))
            for b in range(16):
                if lost >> b & 1:
                    out["lost"][b] += 1
                    out["lost_p"][p][b] += 1
                if extra >> b & 1:
                    out["extra"][b] += 1
        prev = r
    # The same between records (fr1 of one -> fr0 of the next, same pass): a reset there restarts it too.
    gaps = {}
    for r0, r1 in zip(recs, recs[1:]):
        if r0["p"] == r1["p"] and r1["k"] == r0["k"] + 1:
            gaps.setdefault(r1["p"], []).append((r1["k"], (r1["fr0"] - r0["fr1"]) & 0xFFFF))
    for p, v in gaps.items():
        gm = sorted(g for _, g in v)[len(v) // 2]
        for k, g in v:
            if abs(g - gm) > max(gm // 4, 480):
                out["reset"].append((k, -1, -1, g, gm))
    out["med"] = med
    return out


def verdict_r6d(a, ctr=None):
    """The reading of the diagnostic (one line), with the host's writes
    (0x14 = ctr[3]) and DC_RSTn falls (0x16 = ctr[5]) of the E-pre end."""
    v = verdict_r6d_core(a)
    if ctr and len(ctr) == 9:
        v += (f" [host: writes 0x14={ctr[3]}, DC_RSTn falls 0x16={ctr[5]}"
              + (": the host touched the bus -- check before blaming the write path]" if ctr[3] or ctr[5]
                 else ": none, the host did not cause it]"))
    return v


def verdict_r6d_core(a):
    if not a["recs"]:
        return "no records: the diagnostic did not reach the write passes"
    if a["werr"]:
        return "MCU side: a write cycle did not get the D lines right (released line low / value not on D before NWE)"
    if not a["bad"]:
        return ("every word read back: the run6e0 failure did not repeat (intermittent: a glitch, e.g. on the "
                "unsynchronised MCU_RSTn, or something before E-pre)")
    resets = {x[0] for x in a["reset"]}
    zero = [b for b in a["bad"] if b[3] == 0 and b[2] != 0]
    if resets and all(b[0] in resets for b in a["bad"]):
        return ("core reset: every bad read-back coincides with the free counter restarting (MCU_RSTn glitch / "
                "core_run) -> filter or pull up MCU_RSTn, not a D-line problem")
    if zero and len(zero) == len(a["bad"]) and resets:
        return "read-back 0 with free-counter restarts: core reset likely (see resets)"
    lost = [b for b in range(16) if a["lost"][b]]
    extra = [b for b in range(16) if a["extra"][b]]
    lp, fp = a["lost_p"], a["fail_p"]
    if lost and not extra:
        lt = bits_text(sum(1 << b for b in lost))
        if fp[1] == 0 and fp[0] and fp[2] and fp[0] + fp[2] >= 2:
            return (f"timing: {lt} lost at Run E timing (passes 0 and 2) but not with the long settle / NWE -> "
                    "lengthen the settle / NWE (slow rise of the released line at the FPGA)")
        if any(lp[0][b] and lp[1][b] for b in lost):
            return (f"the FPGA does not latch {lt} high at either timing (the MCU saw it high before and under "
                    "NWE): input path of that MCU_DATA ball (pin map / board / level), not timing")
        return (f"intermittent: {len(a['bad'])} word(s) lost {lt}, not repeatable by pass, no counter restart "
                "(a glitch on NWE / NCS / the address?)")
    return f"mixed: lost {bits_text(sum(1 << b for b in lost))}, extra {bits_text(sum(1 << b for b in extra))}"


def check_r6d(attempts, tab, tab6, log):
    """ps-run6d: [(name, verdict, detail)]."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail):
        res.append((name, "INFO", detail))

    def warn(name, detail):
        res.append((name, "WARN", detail))

    src = check_r4_head(res, attempts, tab, log)
    add("Run E never walks INTRQ / DMARQ in the engine (src=false)", not src, f"src={src}")
    s = log["r6"]
    d = s["d"]
    t6d = parse_table_r6d()
    ts = s.get("tests") or {}
    c = d.get("cfg")
    add("r6d cfg (passes 35 / 35 / 16 words, settle 10 / 100 / 10 us, NWE 2 / 10 / 2 us)",
        c is not None and c["n"] == t6d["n"] and c["settle"] == t6d["settle"] and c["nwe"] == t6d["nwe"]
        and c["rec"] == len(DREC_R6D),
        "no r6d cfg line" if c is None else f"n={c['n']} settle={c['settle']} nwe={c['nwe']} early={c['early']} us")
    e = s.get("epre")
    if e is None:
        add("E-pre preamble", False, "no r6 epre line")
    else:
        add("E-pre preamble: wrapper status with core_run = 0x03e0", e["st"] == ST_RUN_R6, f"{e['st']:#06x}")
        add("E-pre preamble: core ID 0xc0de on dev1, DEV_ID 0 / 1, CMD_SEQ bit",
            e["id1"] == CORE_ID_R6 and e["hw"] & 1 == 0 and e["hw"] & 0x8000 != 0 and e["hw1"] & 1 == 1,
            f"id1={e['id1']:#06x} hw={e['hw']:#06x} hw1={e['hw1']:#06x}")
        if e["s1"]:
            info("E-pre preamble: core status right after the reset release", status_name(e["s1"][0] & 0xFF))
    a = analyse_r6d(d)
    n = len(a["recs"])
    add(f"r6d: every record logged ({sum(DPASS_N_R6D)})", n == sum(DPASS_N_R6D) and sorted(d["w"]) == list(range(n)),
        f"{n} record(s)")
    for k, r in d["w"].items():
        if (r["p"], r["v"]) != dword_r6d(k):
            add(f"r6d record {k}: pass / value as psload::run6::dword", False, f"p={r['p']} v={r['v']:#06x}")
            break
    add("r6d: every released D line read high, the value on D before NWE and while NWE low (MCU side)",
        not a["werr"], "; ".join(f"#{k} {v:#06x} kind {kd} ({WERR_R6.get(kd, 'D changed under NWE')}) "
                                 f"{x:#06x}/{y:#06x}" for k, v, kd, x, y in a["werr"][:4]) or "all words")
    for p in range(3):
        bad = [b for b in a["bad"] if b[1] == p]
        add(f"r6d pass {p} ({DPASS_NAME_R6D[p]}): every word read back from slot 4", not bad,
            f"{a['strobed'][p]} strobed; " + ("; ".join(f"#{k} wrote {v:#06x} read {rb:#06x} (lost {bits_text(lo)}"
                                                         f", extra {bits_text(ex)})"
                                                         for k, _, v, rb, lo, ex in bad[:4])
                                               + (f"; +{len(bad) - 4} more" if len(bad) > 4 else "")
                                               if bad else "all read back"))
    if a["bad"]:
        info("r6d: bits lost (written 1, read 0) per bit D0..D15", " ".join(str(x) for x in a["lost"]))
        info("r6d: bits extra (written 0, read 1) per bit D0..D15", " ".join(str(x) for x in a["extra"]))
    add("r6d: the free counter (slot 14) never restarted inside a record (no core reset)", not a["reset"],
        "; ".join((f"#{k} {f0}->{f1} step {st}" if f0 >= 0 else f"before #{k}: gap {st}") + f" (normal {m})"
                  for k, f0, f1, st, m in a["reset"][:4])
        or f"normal steps {a['med']}")
    add("r6d: slot 4 before each write = the last read-back (nothing changed it between)", not a["pre"],
        "; ".join(f"#{k} want {w:#06x} read {g:#06x}" for k, w, g in a["pre"][:4]) or "all")
    if a["slow"]:
        info(f"r6d: released lines still low {c['early'] if c else 1} us after the 0 bits went low (slow rise)",
             "; ".join(f"#{k} {v:#06x}: {bits_text(m)}" for k, v, m in a["slow"][:6])
             + (f"; +{len(a['slow']) - 6} more" if len(a["slow"]) > 6 else ""))
    else:
        info("r6d: every released line already high at the early sample", "")
    if a["unst"]:
        warn("r6d: unstable slot-4 reads (two samples differed 4 times)", "; ".join(f"#{k} {w}" for k, w in a["unst"][:6]))
    en = d.get("end")
    if en is None:
        add("r6d end", False, "no r6d end line" + (f" ({ab_name_r6(ts['ab'])})" if ts else ""))
    else:
        add("r6d end: passes, IRQn, SECNR, ready wait and wrapper words all reached (st = 31)", en["st"] == 31,
            f"st={en['st']}")
        if en["st"] & 2:
            irq = en["irq"]
            add("r6d: MCU_IRQn high, low on COMMAND_PEND, high again (slot 0 bit 1 write)",
                len(irq) == 3 and irq[0] == 1 and irq[1] != 0xFFFF and irq[2] != 0xFFFF and en["hwirq"] & 2 == 0,
                f"irq={irq} slot 0 {en['hwirq']:#06x}")
        if en["st"] & 4:
            add("r6d: SECNR 0x1407 and ERROR 0 read back (slot 6 / 3 writes)",
                en["secnr"] == SECNR_R6 and en["err"] == 0, f"slot 6 {en['secnr']:#06x}, slot 3 {en['err']:#06x}")
        if en["st"] & 8:
            ok = en["rdy_ms"] <= tab6["ready_ms"] and en["s1r"] == 0x50
            add(f"r6d: core 0x50 within {tab6['ready_ms']} ms of its reset release (no restart of the 175 ms counter)",
                ok, f"{status_name(en['s1r'] & 0xFF)} after "
                + ("> 1000" if en["rdy_ms"] >= 0xFFFFFFFF else str(en["rdy_ms"])) + " ms")
        if en["st"] & 16:
            ct = en["ctr"]
            add("r6d end: wrapper healthy, no fault / mismatch, no CS read / write / DMACK / DC_RSTn / INTRQ",
                len(ct) == 9 and ct[0] == ST_RUN_R6 and ct[1] == 0 and ct[2:7] == [0] * 5,
                f"st={ct[0]:#06x} flt|mis={ct[1]} rdo={ct[2]} wr={ct[3]} dmack={ct[4]} rst={ct[5]} intrq={ct[6]}"
                if len(ct) == 9 else f"ctr={ct}")
    info("r6d verdict", verdict_r6d(a, (en or {}).get("ctr")))
    fin = s.get("fin") or {}
    if not fin:
        add("final words", False, f"no / short r6 fin line (n={s.get('fin_n')})")
    else:
        flt = fin[0x04] << 16 | fin[0x03]
        add("final: no fault latched", flt == 0 and not fin[0x05] & 0x8000, f"fault {flt:#08x} first {fin[0x05]:#06x}")
        add("final: ID word", fin[0x00] == ID_R4, f"{fin[0x00]:#06x}")
        add("final: no DC_RSTn fall, no DMACK, no INTRQ rise, no mismatch",
            fin[0x16] == 0 and fin[0x15] == 0 and fin[0x17] == 0 and fin[0x0F] == 0,
            f"rst={fin[0x16]} dmack={fin[0x15]} intrq={fin[0x17]} mis={fin[0x0F]}")
        add("final: core_run off, no group ever (0x1A grp_en 0, master dropped bit 11 = 0)",
            not fin[0x02] & ST_R4["core_run"] and fin[0x1A] & LV2_GRP_R6 == 0 and not fin[0x02] >> 11 & 1,
            f"status {fin[0x02]:#06x}, 0x1A {fin[0x1A]:#06x}")
        add("final: master (status bit 5) = 0: R14 released before PCK0 stopped", not fin[0x02] & ST_R4["master"],
            f"status {fin[0x02]:#06x}")
    if not ts:
        add("tests", False, "no r6 tests line")
    else:
        add("tests: no abort", ts["ab"] == 0, ab_name_r6(ts["ab"]))
        add(f"tests: set-up, G0 and the diagnostic ran (done = {DONE_R6D})", ts["done"] == DONE_R6D,
            f"done={ts['done']}")
        add("tests: no group, no command (nref = ncmd = 0)", ts["nref"] == 0 and ts["ncmd"] == 0,
            f"nref={ts['nref']} ncmd={ts['ncmd']}")
        add("tests: drive lines restored", ts["restored"], f"restored={ts['restored']}")
    e9 = log.get("end")
    add("s9 end: nCONFIG low, not tripped, restored",
        e9 is not None and e9.get("ncfg_low") and not e9.get("tripped") and e9.get("restored"),
        "no PF s9 end line" if e9 is None else
        f"ncfg_low={e9.get('ncfg_low')} tripped={e9.get('tripped')} restored={e9.get('restored')}")
    add("end: drive lines restored", log["r4"].get("end", {}).get("restored") is True,
        "no r4 end line" if "end" not in log["r4"] else f"restored={log['r4']['end']['restored']}")
    return res, a


def main_run6(attempts, tab, tab6, log, strict=False):
    im = img_of_log_r4(tab, log)
    print(f"Run E (ps-run6): {im.get('name', 'v55g')} sha256 {im['sha256'][:8]}; E-pre + E0a (group 4) / E0b (groups 4 + 1, ps-run6b), refresh "
          f"{tab6['ref_ms']} ms (stop at {tab6['ref_max']} ms), E0a {tab6['e0a_ms']} ms, observe {tab6['obs_ms']} ms "
          f"(variant bits 1:0 = {tab6['var_obs_short']}: {tab6['obs_short_ms']} ms)")
    if log is None:
        return 0
    c6 = log["r6"].get("cfg") or {}
    v = c6.get("var", log["r6"].get("var"))
    if v is not None:
        print(f"This run: variant {variant_desc_e2(v, c6.get('stage') == STAGE_E3) if c6.get('stage') in (STAGE_E2, STAGE_E3) else variant_desc_r6(tab6, v)}")
    res = check_r6(attempts, tab, tab6, log)
    for name, v, detail in res:
        print(f"{v:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    s = log["r6"]
    if s.get("d"):
        a = analyse_r6d(s["d"])
        print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; ps-run6d {len(a['recs'])} records, "
              f"{len(a['bad'])} bad read-back(s), {len(a['reset'])} counter restart(s); "
              f"{verdict_r6d(a, (s['d'].get('end') or {}).get('ctr'))}")
        return 1 if strict and nfail else 0
    e = s.get("epre") or {}
    if s.get("bend") and (s.get("cfg") or {}).get("stage") in (STAGE_E2, STAGE_E3):
        b = s["bend"]
        sm = (s.get("e2") or {}).get("sum") or {}
        ops = [opcode_name(c["pk"][0] & 0xFF) if c["pk"] else opcode_name(c["w"][0] & 0xFF)
               for _, c in sorted(s["bpkt"].items())]
        m1 = any("E2 M1" in n and d.endswith("yes") for n, _, d in res)
        m2 = any("E2 M2" in n and d.endswith("yes") for n, _, d in res)
        m3 = any("E3 M3" in n and d.endswith("yes") for n, _, d in res)
        print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; E-pre {'passed' if e.get('ok') else 'NOT passed'}, "
              f"E2 D{sm.get('d', '?')} {len(ops)} command(s), {sm.get('nsec', 0)} sector(s), M1 {'yes' if m1 else 'no'}, "
              f"M2 {'yes' if m2 else 'no'}"
              + (f", M3 {'yes' if m3 else 'no'}" if (s.get("cfg") or {}).get("stage") == STAGE_E3 else "") + ", stop: "
              f"{'64 commands answered' if b['stop'] == 1 else BSTOP_R6B.get(b['stop'], '?')}"
              + (f" ({WHY_E2.get(sm.get('why'), '?')})" if b["stop"] == 4 else "") + "; commands: "
              + (", ".join(ops) or "none"))
        return 1 if strict and nfail else 0
    if s.get("bend"):
        b = s["bend"]
        ops = [opcode_name(c["pk"][0] & 0xFF) for _, c in sorted(s["bpkt"].items()) if c["pk"]]
        print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; E-pre {'passed' if e.get('ok') else 'NOT passed'}, "
              f"E0b {b['nstat']} CHECK answer(s), stop: {BSTOP_R6B.get(b['stop'], '?')}; packets: "
              + (", ".join(ops) or "none"))
        return 1 if strict and nfail else 0
    pk = next((c["pk"] for k, c in sorted(s["cmd"].items()) if c["w"] and c["w"][0] & 0xFF == PACKET_R6
               and len(c["pk"]) == 6), None)
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn; E-pre {'passed' if e.get('ok') else 'NOT passed'}, "
          f"packet {opcode_name(pk[0] & 0xFF) if pk else 'none'}")
    return 1 if strict and nfail else 0


# ---- ps-b1: boot phase B1 (docs/research/ag16k-b1-plan.md, psload/src/b1.rs) ----------------

TABLE_B1 = os.path.join(REPO, "common", "psload", "src", "b1.rs")
# psload::sweep8 / sweep9 result codes the B1 load reports (r=, rc=, xc=).
FR_DONE_B1 = 1
RS_OK_B1 = 1
EXTRA_B1 = 512
# g1gate status bits (psload::run4).
ST_ARMED_B1, ST_DRIVING_B1, ST_FAULT_B1, ST_MASTER_B1 = 1 << 0, 1 << 1, 1 << 4, 1 << 5
ST_WRAP_B1, ST_RSTN_B1, ST_ALIVE_B1, ST_CORE_RUN_B1 = 1 << 6, 1 << 7, 1 << 8, 1 << 9
ID_WORD_B1, VERSION_B1, CORE_ID_B1 = 0x5C55, 0x0001, 0xC0DE
END_B1 = {0: "ok", 1: "not armed", 2: "variant", 3: "SD", 4: "FAT", 5: "no NETGD.BIT", 6: "NETGD.BIT not v55s",
          7: "PS", 8: "bus", 9: "time limit", 10: "bus lines not inputs at boot"}
BUS_AB_B1 = {0: "none", 1: "trip", 2: "guard", 3: "setup", 4: "PCK0", 5: "wrapper words", 6: "core_run",
             7: "core", 8: "write", 9: "group enabled", 10: "DMAC did not finish"}


def parse_table_b1(path=TABLE_B1):
    """b1.rs: the constants psmodel --b1 mirrors."""
    with open(path, encoding="utf-8") as f:
        text = f.read()

    def num(name, ty="u32"):
        m = re.search(rf"pub const {name}: {ty} = (0x[0-9A-Fa-f_]+|[0-9_]+);", text)
        if not m:
            raise ValueError(f"{path}: no {name}")
        return int(m.group(1).replace("_", ""), 0)

    t = {"crc": num("IMAGE_CRC32"), "sd_hz": num("SD_HZ"), "sd_hz_fast": num("SD_HZ_FAST"),
         "nstage": num("NSTAGE", "usize"), "nsmc": num("NSMC", "usize"), "ntrk": num("NTRK", "usize"),
         "trk_sectors": num("TRK_SECTORS"), "bb_push": num("BB_PUSH"), "smc_push": num("SMC_PUSH"),
         "dma_chunk": num("DMA_CHUNK"), "rate_blocks": num("RATE_BLOCKS"), "how_bb": num("HOW_BB", "u8"),
         "mck_mhz": num("MCK_MHZ"), "setup_ns": num("V55S_SETUP_NS"), "pulse_ns": num("V55S_PULSE_NS"),
         "gap_ns": num("V55S_GAP_NS"), "rd_ns": num("V55S_RD_VALID_NS"), "rd_margin": num("RD_MARGIN_NS"),
         "ncs_hold": num("NCS_HOLD_MIN", "u8")}
    if num("VAR_PS_MASK") != 0x7 or num("VAR_SMC_SHIFT") != 4:
        raise ValueError(f"{path}: the variant's PS / SMC fields moved (update psmodel)")
    m = re.search(r"pub const STAGE_NOPS: \[\[u32; 3\]; NSTAGE\] = \[(.*?)\];", text)
    if not m:
        raise ValueError(f"{path}: no STAGE_NOPS")
    t["nops"] = [[int(x) for x in g.split(",")] for g in re.findall(r"\[([0-9, ]+)\]", m.group(1))]
    t["smc"] = [dict(zip(("setup", "pulse", "ncs_pulse", "cycle", "tdf"), map(int, g))) for g in re.findall(
        r"SmcTiming \{ setup: (\d+), pulse: (\d+), ncs_pulse: (\d+), cycle: (\d+), tdf: (\d+) \}", text)]
    for name, bit in (("VAR_SD_FAST", 3), ("VAR_NO_SMC", 6), ("VAR_PS_ONLY", 7), ("VAR_NO_DMAC", 8)):
        if not re.search(rf"pub const {name}: u32 = 1 << {bit};", text):
            raise ValueError(f"{path}: {name} is not bit {bit} (update psmodel)")
    if not re.search(r"pub const VAR_SMC_MASK: u32 = 0x3 << VAR_SMC_SHIFT;", text):
        raise ValueError(f"{path}: VAR_SMC_MASK changed (update psmodel)")
    if not re.search(r"pub const IMAGE: Image = run4::V55S;", text):
        raise ValueError(f"{path}: IMAGE is not run4::V55S (update psmodel)")
    if not re.search(r"pub const DMA_PUSH: u32 = 8 \* DMA_CHUNK;", text):
        raise ValueError(f"{path}: DMA_PUSH changed (update psmodel)")
    if len(t["nops"]) != t["nstage"] or len(t["smc"]) != t["nsmc"]:
        raise ValueError(f"{path}: STAGE_NOPS / SMC do not match NSTAGE / NSMC")
    t["dma_push"] = 8 * t["dma_chunk"]
    t["var_known"] = 0x1FF
    t["img"] = parse_table_r4()["imgs"]["v55s"]
    t["wrap_addrs"] = [0x00, 0x01, 0x02] + [0x30 + k for k in range(16)] + [0x00]
    return t


def variant_ok_b1(t, v):
    return (v & ~t["var_known"]) == 0 and (v & 7) < t["nstage"] and ((v >> 4) & 3) < t["nsmc"]


def variant_desc_b1(t, v):
    return (f"0x{v:08x}: PS stages 0..{v & 7}, SD {'24' if v & 8 else '12'} MHz, "
            + ("no SMC" if v & 0x40 else f"SMC T0..T{(v >> 4) & 3}" + ("" if v & 0x100 else " + DMAC"))
            + (", PS only (no bus test)" if v & 0x80 else ""))


def ns_b1(t, cycles):
    return cycles * 1000 // t["mck_mhz"]


def smc_ok_b1(t, s):
    """psload::b1::timing_ok, independently: v55s.v's port and the register ranges."""
    def ns(c):
        return ns_b1(t, c)
    return (s["setup"] < 32 and s["pulse"] < 64 and s["ncs_pulse"] < 64 and s["cycle"] < 128 and s["tdf"] <= 15
            and ns(s["setup"]) >= t["setup_ns"] and ns(s["pulse"]) >= t["pulse_ns"]
            and ns(s["pulse"]) >= t["rd_ns"] + t["rd_margin"] and s["cycle"] > s["setup"] + s["pulse"]
            and ns(s["cycle"] - s["pulse"]) >= t["gap_ns"]
            and s["setup"] + s["pulse"] + t["ncs_hold"] <= s["ncs_pulse"] < s["cycle"])


def wrap_expect_b1(a):
    if a == 0x00:
        return ID_WORD_B1
    if a == 0x01:
        return VERSION_B1
    if 0x30 <= a <= 0x3F:
        return 1 << (a & 15)
    return None


def st_ok_b1(st, run):
    must = ST_ALIVE_B1 | ST_WRAP_B1 | (ST_CORE_RUN_B1 if run else 0)
    never = ST_MASTER_B1 | ST_FAULT_B1 | ST_DRIVING_B1 | ST_ARMED_B1 | (0 if run else ST_CORE_RUN_B1)
    return st & must == must and st & never == 0


def posix_cksum_b1(d):
    def step(crc, b):
        crc ^= b << 24
        for _ in range(8):
            crc = ((crc << 1) ^ 0x04C11DB7) & 0xFFFFFFFF if crc & 0x80000000 else (crc << 1) & 0xFFFFFFFF
        return crc
    crc = 0
    for b in d:
        crc = step(crc, b)
    n = len(d)
    while n:
        crc = step(crc, n & 0xFF)
        n >>= 8
    return ~crc & 0xFFFFFFFF


def _kv_b1(s):
    """'a=1 b=0x10 c=[1, 2] d=true e=name' -> dict (ints, lists, bools, strings)."""
    out = {}
    for k, v in re.findall(r"(\w+)=(\[[^\]]*\]|\S+)", s):
        if k in ("name", "file"):
            out[k] = v
        elif v.startswith("["):
            out[k] = [int(x, 0) for x in re.findall(r"-?(?:0x[0-9A-Fa-f]+|[0-9]+)", v)]
        elif v in ("true", "false"):
            out[k] = v == "true"
        elif re.fullmatch(r"-?[0-9]+", v):
            out[k] = int(v)
        elif re.fullmatch(r"0x[0-9A-Fa-f]+", v):
            out[k] = int(v, 16)
        else:
            out[k] = v
    return out


B1_LINE_RE = re.compile(r"PF b1 (\w+) (.*?)\s*$")
B1_VAR_RE = re.compile(r"PF var=0x([0-9A-Fa-f]+)")
B1_ARMED_RE = re.compile(r"PF armed: GPBR3 was PFGO")
B1_STOP_RE = re.compile(r"PF stop: (.*?)\. ")
B1_ONE = ("cfg", "var", "cd", "sd", "fat", "bit", "rate", "gdi", "cdi", "stages", "bus", "end")


def parse_log_b1(text):
    """The PF b1 lines of one run."""
    lg = {"var": None, "armed": False, "vardec": None, "dirs": [], "ndirs": None, "trk": [], "sec": {}, "ps": [],
          "pre": None, "wrap": [], "pass": [], "speed": [], "stop": None, "guard": []}
    for k in B1_ONE:
        lg.setdefault(k, None)
    for line in text.splitlines():
        if B1_ARMED_RE.search(line):
            lg["armed"] = True
            continue
        m = B1_STOP_RE.search(line)
        if m:
            lg["stop"] = m.group(1)
            continue
        m = B1_LINE_RE.search(line)
        if not m:
            m = B1_VAR_RE.search(line)
            if m:
                lg["var"] = int(m.group(1), 16)
            continue
        tag, rest = m.groups()
        if tag == "ps" and rest.startswith("guard"):
            lg["guard"].append(rest)
            continue
        kv = _kv_b1(rest)
        if tag == "var":
            lg["vardec"] = kv
        elif tag in B1_ONE:
            lg[tag] = kv
        elif tag == "dir":
            lg["dirs"].append(kv)
        elif tag == "dirs":
            lg["ndirs"] = kv
        elif tag == "trk":
            lg["trk"].append(kv)
        elif tag == "sec":
            lg["sec"].setdefault(kv.get("n"), {})[kv.get("i")] = kv
        elif tag == "ps":
            lg["ps"].append(kv)
        elif tag == "pre":
            lg["pre"] = kv.get("w")
        elif tag in ("wrap", "pass", "speed"):
            lg[tag].append(kv)
    return lg


def gdi_expect_b1(gdi_dir, trk, n_sec):
    """CRC-32 of the first raw sectors of a track file in the local copy of
    folder 01 (`gdi_dir`): {i: crc}, or None if the file is not there."""
    name = trk.get("file")
    if not name or not os.path.isdir(gdi_dir):
        return None
    lower = {f.lower(): f for f in os.listdir(gdi_dir)}
    if name.lower() not in lower:
        return None
    ss = trk["ss"]
    out = {}
    with open(os.path.join(gdi_dir, lower[name.lower()]), "rb") as f:
        for i in range(n_sec):
            d = f.read(ss)
            if len(d) < ss:
                break
            out[i] = zlib.crc32(d) & 0xFFFFFFFF
    return out


def check_b1(t, lg, rbf=None, gdi_dir=None):
    """[(name, PASS / FAIL / WARN / INFO, detail)]."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def warn(name, detail=""):
        res.append((name, "WARN", detail))

    def info(name, detail=""):
        res.append((name, "INFO", detail))

    def judged(on, name, ok, detail=""):
        """A check that only counts with DC_RSTn high (else a warning)."""
        if on:
            add(name, ok, detail)
        elif not ok:
            warn(name + " (not judged: DC_RSTn low)", detail)

    img = t["img"]
    # The table on its own.
    for k, s in enumerate(t["smc"]):
        add(f"table: SMC T{k} meets v55s.v ({ns_b1(t, s['setup'])} ns setup, {ns_b1(t, s['pulse'])} ns strobe, "
            f"{ns_b1(t, s['cycle'] - s['pulse'])} ns gap, {ns_b1(t, s['cycle'])} ns cycle)", smc_ok_b1(t, s))
    add("table: PS stage 0 is the harness's ps-slow bit time (12/12/25)", t["nops"][0] == [12, 12, 25])
    if rbf:
        with open(rbf, "rb") as f:
            d = f.read()
        crc = zlib.crc32(d) & 0xFFFFFFFF
        add(f"rbf {os.path.basename(rbf)} is the v55s image (len {len(d)}, CRC-32 0x{crc:08x})",
            len(d) == img["len"] and crc == t["crc"] and posix_cksum_b1(d) == img["cksum"])
    if lg is None:
        return res

    c = lg["cfg"] or {}
    add("cfg line (image len / cksum / CRC-32 / done clock as psload::b1)",
        c.get("len") == img["len"] and c.get("ck") == img["cksum"] and c.get("crc") == t["crc"]
        and c.get("done") == img["done_clk"])
    v = lg["var"]
    add("arm consumed (GPBR3 PFGO -> PFRN)", lg["armed"])
    add("variant known", v is not None and variant_ok_b1(t, v),
        variant_desc_b1(t, v) if v is not None else "no PF var= line")
    if v is None:
        v = 0
    vd = lg["vardec"] or {}
    if vd:
        add("variant decoded as psmodel decodes it",
            vd.get("ps_max") == v & 7 and vd.get("smc_max") == (v >> 4) & 3 and vd.get("no_smc") == bool(v & 0x40)
            and vd.get("ps_only") == bool(v & 0x80) and vd.get("no_dmac") == bool(v & 0x100)
            and vd.get("sd_hz") == (t["sd_hz_fast"] if v & 8 else t["sd_hz"]))
    end = lg["end"] or {}
    # (a) the card
    if lg["cd"] is not None:
        info("card detect PA1", f"level {'high' if lg['cd'].get('pa1') else 'low'} "
             "(which level means 'inserted' is not known yet)")
    sd = lg["sd"]
    if sd is None:
        add("SD init", False, "no PF b1 sd line")
    else:
        add("SD init (CMD0 .. CMD7, SDHC / SDXC)", sd.get("r") == 0 and sd.get("hc") is True,
            f"rca=0x{sd.get('rca', 0):04x}, {sd.get('blocks', 0) * 512 // 1_000_000} MB, CID "
            + " ".join(f"{x:08x}" for x in sd.get("cid", [])))
        add("SD 4-bit at the variant's clock",
            sd.get("bus4") is True and 0 < sd.get("hz", 0) <= (t["sd_hz_fast"] if v & 8 else t["sd_hz"]),
            f"{sd.get('hz', 0)} Hz")
    if lg["fat"] is not None:
        add("FAT32 volume", lg["fat"].get("r") == 0, f"{lg['fat'].get('spc')} blocks a cluster")
    if lg["ndirs"] is not None:
        names = ", ".join(str(e.get("name")) for e in lg["dirs"])
        add("root directory listed", lg["ndirs"].get("ok") is True, f"{lg['ndirs'].get('n')} entries: {names}")
    b = lg["bit"]
    if b is not None:
        add("NETGD.BIT found, mapped, read", b.get("found") is True and b.get("mapped") is True
            and b.get("read") is True, f"size {b.get('size')}, {b.get('ext')} run(s), {b.get('us')} us")
        add("NETGD.BIT is v55s (length, POSIX cksum, CRC-32)",
            b.get("ok") is True and b.get("size") == img["len"] and b.get("ck") == img["cksum"]
            and b.get("crc") == t["crc"], f"CRC-32 0x{b.get('crc', 0):08x}")
    r = lg["rate"]
    if r is not None:
        add("SD read rate test: no read error / CRC mismatch",
            r.get("bad") == 0 and r.get("blocks") == t["rate_blocks"], f"{r.get('kbs')} KB/s (CMD17, one block at a time)")
    g = lg["gdi"]
    if g is not None:
        if g.get("r") == 0:
            info("GDI in 01", f"{g.get('name')} {g.get('size')} B, {g.get('ntrk')} track(s), "
                 f"CRC-32 0x{g.get('crc', 0):08x}")
        else:
            warn("GDI in 01", {1: "no folder 01", 2: "no .GDI in 01 (GDI sector CRCs skipped)",
                               3: "unreadable / did not parse"}.get(g.get("r"), "?"))
    cd = lg["cdi"]
    if cd is not None:
        if cd.get("r") != 0:
            warn("CDI in 01", f"{cd.get('name')}: could not be read")
        else:
            info("CDI in 01", f"{cd.get('name')} {cd.get('size')} B, first {cd.get('blocks')} blocks CRC-32 "
                 f"0x{cd.get('crc', 0):08x}")
            local = None
            if gdi_dir and os.path.isdir(gdi_dir):
                lower = {f.lower(): f for f in os.listdir(gdi_dir)}
                if str(cd.get("name")).lower() in lower:
                    local = os.path.join(gdi_dir, lower[str(cd.get("name")).lower()])
            if local:
                with open(local, "rb") as f:
                    want = zlib.crc32(f.read(cd.get("blocks", 0) * 512)) & 0xFFFFFFFF
                add(f"CDI {cd.get('name')}: first {cd.get('blocks')} blocks = the local copy's", want == cd.get("crc"),
                    f"local 0x{want:08x}")
            elif gdi_dir:
                warn(f"CDI {cd.get('name')} against {gdi_dir}", "file not in the local copy (8.3 name)")
    for tr in lg["trk"]:
        secs = lg["sec"].get(tr.get("n"), {})
        nok = sum(1 for s in secs.values() if s.get("r") == 0)
        add(f"track {tr.get('n')} ({tr.get('file')}, {tr.get('ss')} B sectors, LBA {tr.get('lba')}) read",
            tr.get("found") is True and nok > 0, f"{nok} sector CRC(s)")
        if gdi_dir and tr.get("found"):
            want = gdi_expect_b1(gdi_dir, tr, t["trk_sectors"])
            if want is None:
                warn(f"track {tr.get('n')} against {gdi_dir}", "file not in the local copy")
            else:
                got = {i: s.get("crc") for i, s in secs.items() if s.get("r") == 0}
                diff = sorted(i for i in got if want.get(i) != got[i])
                add(f"track {tr.get('n')}: first {len(got)} sector CRC(s) = the local copy's", bool(got) and not diff,
                    f"differ at {diff}" if diff else "")
    # (b) the PS stages
    ps = lg["ps"]
    pmax = v & 7
    ok_ks = []
    for j, p in enumerate(ps):
        k = p.get("k")
        good = (p.get("r") == FR_DONE_B1 and p.get("dok") is True and p.get("rc") == RS_OK_B1
                and p.get("xc") == RS_OK_B1 and p.get("extra") == EXTRA_B1 and p.get("tripped") is False
                and abs(p.get("clk", 0) - img["done_clk"]) <= 8)
        last = j == len(ps) - 1 and lg["bus"] is not None
        nsb = p.get("ns_bit") or 0
        add(f"PS k={k} nops={p.get('nops')}" + (" (the bus test's load)" if last else "")
            + ": CONF_DONE at the predicted clock, the rest + 512 clocks with nSTATUS high", good and p.get("ok") is True,
            f"clk {p.get('clk')} (pred {img['done_clk']}), {p.get('ms')} ms, {nsb} ns/bit"
            + (f" (~{1_000_000 // nsb} kHz DCLK)" if nsb else "") + f", SD reads {p.get('rd_us')} us")
        if good != (p.get("ok") is True):
            warn(f"PS k={k}: the firmware's ok= disagrees with psmodel")
        post = p.get("post", [])
        if post and post[-1] != 0:
            warn(f"PS k={k}: status lines after nCONFIG low", f"post={post} (expect nSTATUS and CONF_DONE low)")
        if good and not last:
            ok_ks.append(k)
    st = lg["stages"]
    if st is not None:
        want_best = -1
        for k in range(pmax + 1):
            if k in ok_ks:
                want_best = k
            else:
                break
        add("PS stages run up to the variant's maximum or the first failure",
            st.get("max") == pmax and st.get("best") == want_best, f"best stage {st.get('best')} of 0..{pmax}")
        speeds = [p.get("ns_bit") for p in ps[:len(ok_ks)] if p.get("ns_bit")]
        if any(b2 >= b1 for b1, b2 in zip(speeds, speeds[1:])):
            warn("PS: bit time did not fall stage by stage", str(speeds))
    if lg["guard"]:
        warn("PS guard", "; ".join(lg["guard"]))
    # (c) the bus
    bus = lg["bus"]
    if v & 0x80:
        add("no bus test (ps-only variant)", bus is None)
    elif bus is not None:
        rstn = bus.get("rstn") is True
        add("bus test ran to its end", bus.get("ran") is True and bus.get("ab") == 0,
            f"ab={BUS_AB_B1.get(bus.get('ab'), bus.get('ab'))}")
        add("g1gate before: alive, wrapper mode, R14 NOT held, no core_run", st_ok_b1(bus.get("st0", 0), False),
            f"0x{bus.get('st0', 0):04x}")
        add("g1gate after 0xB4: core_run, R14 still not held", st_ok_b1(bus.get("st_run", 0), True),
            f"0x{bus.get('st_run', 0):04x}")
        if bus.get("st_end", 0xFFFF) != 0xFFFF:
            add("g1gate at the end: core_run off (0xB5, 0xB2), R14 not held, no fault",
                bus.get("st_end", 0) & (ST_CORE_RUN_B1 | ST_MASTER_B1 | ST_FAULT_B1) == 0, f"0x{bus.get('st_end'):04x}")
        if not rstn:
            warn("DC_RSTn low at the start", "the Dreamcast is off or in reset: the core is held in reset; "
                 "core results not judged")
        pre = lg["pre"] or []
        add("wrapper words before core_run (ID, version, walking 1)",
            len(pre) == len(t["wrap_addrs"]) and all(wrap_expect_b1(a) is None or pre[i] == wrap_expect_b1(a)
                                                     for i, a in enumerate(t["wrap_addrs"])), str(pre))
        bbw = None
        for j, p in enumerate(lg["pass"]):
            how = p.get("how")
            bb = how == t["how_bb"]
            tag = ("bit-banged" if j == 0 else "bit-banged fallback") if bb else f"SMC T{how}"
            w = lg["wrap"][j].get("w") if j < len(lg["wrap"]) else None
            if bb and bbw is None:
                bbw = w
            bad = p.get("bad", 0)
            add(f"{tag}: wrapper words (ID 0x5C55, version, walking 1), status, no group enabled",
                bad & 0x83 == 0 and p.get("grp", 0) & 0x7E == 0, f"bad=0x{bad:04x}")
            judged(rstn, f"{tag}: core ID 0xC0DE on dev0 / dev1, slot-4 write test {p.get('nwt')}/35",
                   bad & 0x0C == 0 and p.get("id0") == CORE_ID_B1 and p.get("id1") == CORE_ID_B1
                   and p.get("nwt") == 35 and p.get("wt_bad") == 0,
                   f"first bad word {p.get('wt_k')} read 0x{p.get('wt_got', 0):04x}" if p.get("wt_bad")
                   else f"core ready {p.get('rdy')} ms")
            n = p.get("n", 0)
            if n:
                judged(rstn, f"{tag}: read FIFO level 0 -> {n} after {n} pushes", p.get("lv") == [0, n], f"lv={p.get('lv')}")
            if p.get("dn"):
                judged(rstn, f"{tag}: DMAC fill, level 0 -> {p.get('dn')}", p.get("dlv") == [0, p.get("dn")],
                       f"dlv={p.get('dlv')}")
            if not bb and bbw is not None and w is not None:
                same = len(w) == len(bbw) and all(w[i] == bbw[i] for i in range(len(w)) if i != 2)
                add(f"{tag}: the same wrapper words as bit-banged", same and bad & 0x40 == 0)
            hw, hr = p.get("hwr", [0, 0]), p.get("hrst", [0, 0])
            if len(hw) == 2 and hw[0] != hw[1] or len(hr) == 2 and hr[0] != hr[1]:
                warn(f"{tag}: Dreamcast activity during the pass", f"writes {hw}, DC_RSTn falls {hr}")
        # Speeds.
        base = next((s for s in lg["speed"] if s.get("how") == t["how_bb"]), None)
        for j, s in enumerate(lg["speed"]):
            how = s.get("how")
            tag = ("bit-banged" if j == 0 else "bit-banged fallback") if how == t["how_bb"] else f"SMC T{how}"
            x = ""
            if base and how != t["how_bb"] and base.get("push_wps"):
                x = f" ({s.get('push_wps', 0) / base['push_wps']:.0f}x the bit-banged pushes)"
            info(f"speed {tag}", f"wrapper reads {s.get('wrap_wps')} w/s, slot-4 write+read {s.get('wt_wps')} w/s, "
                 f"FIFO pushes {s.get('push_wps')} w/s" + (f", DMAC {s.get('dma_wps')} w/s" if s.get("dma_wps") else "") + x)
        smax = -1 if v & 0x40 else (v >> 4) & 3
        best = bus.get("smc_best")
        fb = bus.get("fallback")
        if smax >= 0 and bus.get("ab") == 0:
            if best == smax:
                add(f"SMC: every timing T0..T{smax} matched the bit-banged bus", fb == 0)
            else:
                warn(f"SMC: stopped after T{best}" if best >= 0 else "SMC: T0 already failed",
                     {1: "fallback: the bit-banged bus still works", 2: "fallback: the bit-banged bus ALSO failed"}.get(fb, "?"))
                add("SMC fallback: the bit-banged bus still works", fb == 1)
    elif lg["stages"] is not None and end.get("why") != 0:
        add("bus test", False, "no PF b1 bus line")
    if end:
        add("end: the run's own verdict", end.get("why") == 0,
            END_B1.get(end.get("why"), str(end.get("why"))) + (f" ({lg['stop']})" if lg["stop"] else ""))
        add("end: nCONFIG low (FPGA in reset), CONF_DONE low, bus lines as at boot, no trip",
            end.get("ncfg_low") is True and end.get("cd") is False and end.get("restored") is True
            and end.get("tripped") is False)
    else:
        add("end line", False, "no PF b1 end line")
    return res


def main_b1(t, lg, rbf=None, gdi_dir=None, strict=False):
    img = t["img"]
    print(f"B1 (ps-b1): NETGD.BIT = v55s ({img['len']} B, cksum {img['cksum']}, CRC-32 0x{t['crc']:08x}, sha256 "
          f"{img['sha256'][:8]}), CONF_DONE at clock {img['done_clk']}; PS stages "
          + ", ".join(f"{k}:{'/'.join(map(str, n))}" for k, n in enumerate(t["nops"]))
          + "; SMC " + ", ".join(f"T{k} {ns_b1(t, s['cycle'])} ns" for k, s in enumerate(t["smc"])))
    if lg is not None and lg["var"] is not None:
        print("This run: variant " + variant_desc_b1(t, lg["var"]))
    res = check_b1(t, lg, rbf, gdi_dir)
    for name, verdict, detail in res:
        print(f"{verdict:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn")
    return 1 if strict and nfail else 0


# ---- ps-run6h: boot stage B3 (docs/research/ag16k-b3-plan.md, psload/src/run6h.rs) -------------

TABLE_B3 = os.path.join(REPO, "common", "psload", "src", "run6h.rs")
B3_LINE_RE = re.compile(r"PF (b3 \w+|r4 load|r6 tests|r6b pkt|r6b end|e2 x|e2 sum) (.*?)\s*$")
RES_B3 = {0: "ok", 1: "ended by the host (new command / reset / NOP)", 2: "SD read failed", 3: "SMC push mismatch",
          4: "no word left within the start limit", 5: "stalled", 6: "past the read's time limit",
          7: "FIFO not empty at the start", 8: "the run's end came during the read"}
END_B3 = {1: "run time", 2: "quiet", 3: "stopped (variant stop stage)"}
MNT_B3 = {1: "SD init / not SDHC", 2: "no FAT32", 3: "NETGD.BIT missing or not v55s", 4: "no folder",
          5: "no .GDI / GDI not usable", 6: "a track file is missing"}


def parse_table_b3(path=TABLE_B3):
    """run6h.rs: the variant bits, the record and counter layouts, the limits."""
    with open(path, encoding="utf-8") as f:
        src = f.read()
    t = {}
    for name, val in re.findall(r"pub const (\w+): (?:u8|u16|u32|usize) = ((?:0x)?[0-9A-Fa-f_]+);", src):
        t[name] = int(val.replace("_", ""), 0)
    for name, sh in re.findall(r"pub const (\w+): u32 = 1 << (\d+);", src):
        t[name] = 1 << int(sh)
    m = re.search(r"VH_KNOWN == (0x[0-9A-Fa-f_]+)", src)
    t["VH_KNOWN"] = int(m.group(1).replace("_", ""), 16)
    t["R"] = {k[2:]: v for k, v in t.items() if re.fullmatch(r"R_[A-Z0-9_]+", k)}
    t["C"] = {k[2:]: v for k, v in t.items() if re.fullmatch(r"C_[A-Z0-9_]+", k)}
    if t["NR"] != len(t["R"]) or t["NC"] != len(t["C"]):
        raise ValueError("run6h.rs: the R_ / C_ layouts do not match NR / NC")
    return t


def variant_b3(t, v):
    """The B3 variant word: (ok, folder, PS stage, smc, the E3 variant it maps to)."""
    ok = (v & ~t["VH_KNOWN"] & 0xFFFFFFFF) == 0 and v & 3 <= 1 and (v >> 8) & 0xF <= 6 and (v >> 20) & 7 <= 4 \
        and (v >> 24) & 0x7F <= 99
    d = (v >> 24) & 0x7F or 1
    e = v & (0x3 | 0x30 | 0xF00 | (1 << 15) | (1 << 18) | (1 << 19))
    if not v & (1 << 12):
        e |= 1 << 12
    if not v & (1 << 14):
        e |= 1 << 14
    e |= 3 << 20
    return ok, d, 4 - ((v >> 20) & 7), not v & (1 << 17), e


def gdi_local_b3(gdi_dir):
    """The local copy of folder NN: [{no, lba, ctrl, ss, file, path, size, count}] from its .gdi."""
    names = [f for f in os.listdir(gdi_dir) if f.lower().endswith(".gdi")]
    if not names:
        raise ValueError(f"--gdi {gdi_dir}: no .gdi there")
    with open(os.path.join(gdi_dir, sorted(names)[0]), encoding="latin-1") as f:
        lines = [ln.strip() for ln in f if ln.strip()]
    lower = {f.lower(): f for f in os.listdir(gdi_dir)}
    trk = []
    for ln in lines[1:int(lines[0]) + 1]:
        m = re.match(r'(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s+("[^"]*"|\S+)\s+(-?\d+)', ln)
        if not m:
            raise ValueError(f"--gdi: cannot read the line {ln!r}")
        name = m.group(5).strip('"')
        path = os.path.join(gdi_dir, lower.get(name.lower(), name))
        ss = int(m.group(4))
        size = os.path.getsize(path) if os.path.exists(path) else None
        trk.append({"no": int(m.group(1)), "lba": int(m.group(2)), "ctrl": int(m.group(3)), "ss": ss, "file": name,
                    "path": path, "size": size, "count": (size // ss) if size is not None else 0})
    return trk


def gdi_track_at_b3(trk, fad):
    for t in reversed(trk):
        if fad >= t["lba"] + 150:
            return t if fad < t["lba"] + t["count"] + 150 else None
    return None


def gdi_sectors_b3(trk, fad, cnt):
    """The user data the firmware sends for a read: 2048 bytes a sector (a 2352 file: after the 16-byte
    header). None if outside one track's file."""
    t = gdi_track_at_b3(trk, fad)
    if t is None or fad + cnt > t["lba"] + t["count"] + 150 or not t["size"]:
        return None
    out = bytearray()
    with open(t["path"], "rb") as f:
        for k in range(cnt):
            f.seek((fad + k - t["lba"] - 150) * t["ss"] + (16 if t["ss"] == 2352 else 0))
            out += f.read(2048)
    return bytes(out)


def gdi_toc_b3(trk, area):
    """GET_TOC (408 bytes) as psload::run6h::toc_h / discimg::atapi::build_toc for a GDI."""
    o = bytearray([0xFF] * 408)
    boot = next((t["lba"] for t in trk if t["no"] >= 3), 45000)
    sel = [t for t in trk if (t["lba"] >= boot) == (area & 1 == 1)]
    for t in sel:
        f = t["lba"] + 150
        o[(t["no"] - 1) * 4:(t["no"] - 1) * 4 + 4] = bytes([t["ctrl"] << 4 | 1, f >> 16 & 0xFF, f >> 8 & 0xFF, f & 0xFF])
    if sel:
        a, b = sel[0], sel[-1]
        lo = b["lba"] + b["count"] + 150
        o[396:408] = bytes([a["ctrl"] << 4 | 1, a["no"], 0, 0, b["ctrl"] << 4 | 1, b["no"], 0, 0, b["ctrl"] << 4 | 1,
                            lo >> 16 & 0xFF, lo >> 8 & 0xFF, lo & 0xFF])
    return bytes(o)


def parse_log_b3(text):
    lg = {"var": None, "armed": "PF armed: GPBR3 was PFGO" in text, "trk": [], "rd": [], "r": [], "pkt": {}, "x": {},
          "stop": None}
    m = re.search(r"PF stop: (.*?)\. ", text)
    if m:
        lg["stop"] = m.group(1)
    for line in text.splitlines():
        m = B3_LINE_RE.search(line)
        if not m:
            continue
        tag, rest = m.groups()
        kv = _kv_b1(rest)
        if tag == "b3 trk":
            lg["trk"].append(kv)
        elif tag == "b3 rd":
            lg["rd"].append(kv)
        elif tag == "b3 r":
            lg["r"].append(kv)
        elif tag == "r6b pkt":
            lg["pkt"][kv["k"]] = kv
        elif tag == "e2 x":
            lg["x"][kv["k"]] = kv
        else:
            lg[tag.replace(" ", "_")] = kv
    return lg


def check_b3(t, lg, gdi_dir=None):
    """[(name, PASS / FAIL / WARN / INFO, detail)] of one B3 run."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail=""):
        res.append((name, "INFO", detail))

    def warn(name, detail=""):
        res.append((name, "WARN", detail))

    R, C = t["R"], t["C"]
    add("armed (GPBR3 PFGO -> PFRN)", lg["armed"])
    var = lg.get("b3_var")
    if var is None:
        add("b3 var line", False, "none" + (f" (stop: {lg['stop']})" if lg["stop"] else ""))
        return res
    ok, d, ps, smc, eff = variant_b3(t, var["raw"])
    add("variant known (psload::run6h::variant_ok_h)", ok, f"0x{var['raw']:08x}: folder {d:02d}, PS stage {ps}, "
        + ("SMC + DMAC" if smc else "bit-banged pushes"))
    add("E3 variant as the model maps it", var.get("eff") == eff, f"0x{var.get('eff', 0):08x}")
    add("firmware's folder / stage / smc", (var.get("dir"), var.get("ps"), var.get("smc")) == (d, ps, smc))
    if lg.get("b3_mnt"):
        r = lg["b3_mnt"].get("r")
        add("mount", False, f"r={r} ({MNT_B3.get(r, '?')})")
    sd = lg.get("b3_sd") or {}
    add("SD: init, SDHC / SDXC, 4-bit", sd.get("r") == 0 and sd.get("hc") is True and sd.get("bus4") is True,
        f"{sd.get('blocks', 0)} blocks, {sd.get('hz', 0)} Hz, {sd.get('ms', '?')} ms")
    add("FAT32", (lg.get("b3_fat") or {}).get("r") == 0)
    bit = lg.get("b3_bit") or {}
    add("NETGD.BIT = v55s (length, cksum, CRC-32)", bit.get("ok") is True,
        f"size {bit.get('size')}, crc 0x{bit.get('crc', 0):08x}")
    g = lg.get("b3_gdi") or {}
    add("GDI parsed, every track file found", g.get("r") == 0, f"folder {g.get('dir')}, {g.get('nt')} tracks, boot LBA "
        f"{g.get('boot')}, lead-out LBA {g.get('lead')}")
    for k in lg["trk"]:
        if not k.get("found"):
            add(f"track {k.get('n')} file", False, k.get("file", "?"))
    trk = gdi_local_b3(gdi_dir) if gdi_dir else None
    if trk is not None:
        same = [(x["no"], x["lba"], x["ctrl"], x["ss"], x["count"]) for x in trk] == \
               [(k.get("n"), k.get("lba"), k.get("ctrl"), k.get("ss"), k.get("count")) for k in lg["trk"]]
        add("tracks = the local copy (--gdi)", same, ", ".join(f"T{x['no']} {x['lba']}+{x['count']}x{x['ss']}" for x in trk))
        if not [x for x in trk if x["ctrl"] & 4 and x["lba"] + 150 >= 450000]:
            warn("1ST_READ track", "no data track at FAD >= 450000: the BIOS reads a GD 1ST_READ only there (F0 9.1)")
    ld = lg.get("r4_load") or {}
    add("v55s from NETGD.BIT: CONF_DONE at the predicted clock", ld.get("r") == 1 and ld.get("dok") is True,
        f"r={ld.get('r')} clk={ld.get('clk')} ms={ld.get('ms')}")
    tst = lg.get("r6_tests") or {}
    ab = tst.get("ab")
    add("tests ended without an abort", ab == 0, ab_name_r6(ab) if ab else f"done={tst.get('done')}")
    sm = lg.get("b3_sum") or {}
    c = sm.get("c") or []

    def cv(n):
        return c[C[n]] if len(c) > C[n] else 0
    if c:
        info("counters", ", ".join(f"{n.lower()}={cv(n)}" for n in sorted(C, key=C.get)))
        info("end", END_B3.get(cv("WHY"), f"why={cv('WHY')}"))
        add("no SD read error", cv("NSDERR") == 0, f"{cv('NSDERR')}")
        if cv("NPUSHBAD"):
            warn("SMC push mismatch (bit-banged pushes after it)", f"{cv('NPUSHBAD')}")
        else:
            add("every SMC chunk landed whole", True)
        if cv("NINTRQ_LATE"):
            info("completions whose INTRQ waited > 50 ms (host Status read late)", str(cv("NINTRQ_LATE")))
        if cv("NRSTN"):
            warn("DC_RSTn falls ridden through", str(cv("NRSTN")))
    else:
        add("b3 sum line", False)
    served_1st = False
    for q in lg["r"]:
        w = q.get("w") or []
        if len(w) != t["NR"]:
            add(f"read {q.get('i')} record", False, f"{len(w)} words")
            continue
        fad, cnt, rs = w[R["FAD"]], w[R["CNT"]], w[R["RES"]]
        tag = f"read {q.get('i')} (cmd {w[R['K']]}, FAD {fad} x{cnt})"
        if rs == 0:
            add(tag + ": every word taken by G1 DMA", w[R["PUSHED"]] == cnt * 1024,
                f"{w[R['NCHUNK']]} chunk(s) ({w[R['NSMC']]} SMC, {w[R['NBB']]} bit-banged), SD {w[R['SD_US']]} us, "
                f"push {w[R['PUSH_US']]} us, first word {w[R['FIRST_US']]} us, empty {w[R['EMPTY_US']]} us")
            if fad >= 450000:
                served_1st = True
            if trk is not None:
                data = gdi_sectors_b3(trk, fad, cnt)
                if data is None:
                    add(tag + ": in the local GDI", False)
                else:
                    want = zlib.crc32(data) & 0xFFFFFFFF
                    add(tag + ": CRC-32 = the local GDI's sectors", w[R["CRC"]] == want,
                        f"0x{w[R['CRC']]:08x} / 0x{want:08x}")
        elif rs in (1, 8):
            warn(tag + f": res={rs} ({RES_B3[rs]})")
        else:
            add(tag + f": res={rs} ({RES_B3.get(rs, '?')})", False)
    info("DMA reads", f"{len(lg['rd'])} live line(s): " + ", ".join(
        f"{x.get('fad')}x{x.get('cnt')}:{x.get('res')}" for x in lg["rd"]))
    res.append(("B3 M4: a read at FAD >= 450000 (1ST_READ) served", "PASS" if served_1st else "INFO",
                "yes" if served_1st else "no"))
    if trk is not None:
        for k, x in sorted(lg["x"].items()):
            p = lg["pkt"].get(k)
            if not p or x.get("a") != 3 or not p.get("pk") or p["pk"][0] & 0xFF != 0x14 or not x.get("n"):
                continue
            area = p["pk"][0] >> 8 & 1
            want = zlib.crc32(gdi_toc_b3(trk, area)[:x["n"]]) & 0xFFFFFFFF
            add(f"cmd {k} GET_TOC area {area}: CRC-32 = the GDI's TOC", x.get("crc") == want,
                f"0x{x.get('crc', 0):08x} / 0x{want:08x}")
    ops = []
    for k, p in sorted(lg["pkt"].items()):
        w0 = (p.get("w") or [0])[0] & 0xFF
        ops.append(opcode_name(p["pk"][0] & 0xFF) if w0 == PACKET_R6 and p.get("pk") else f"ATA 0x{w0:02x}")
    info("last commands", f"{len(ops)} kept: " + ", ".join(ops))
    return res


def main_b3(t, lg, gdi_dir=None, strict=False):
    print(f"B3 (ps-run6h): a GDI from the SD card; run {t['RUN_MS']} ms / quiet {t['QUIET_MS']} ms "
          f"(variant bit 0: {t['RUN_SHORT_MS']} / {t['QUIET_SHORT_MS']}), {t['NRING']} commands and {t['NRD']} reads kept")
    res = check_b3(t, lg, gdi_dir)
    for name, verdict, detail in res:
        print(f"{verdict:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn")
    return 1 if strict and nfail else 0


# ---- boot stage B4 (feature b4: the production-style power-on firmware) ---------------------------------

TABLE_B4 = os.path.join(REPO, "common", "psload", "src", "b4.rs")
B4_LINE_RE = re.compile(r"PF b4 (\w+) (.*?)\s*$")
B4_ONE = ("cfg", "boot", "sd", "fat", "bit", "gdi", "ps", "up", "stop", "end")
B4_MANY = ("trk", "x", "r", "rstn", "sum", "hl")
ESC_B4 = {1: "GPBR4 = B4RN (the last run was reset while it may have been driving)",
          2: "GPBR4 = B4FL (the last run stopped on a fault)", 3: "the button (PA20) held at power-on",
          4: "SD init / not SDHC", 5: "no FAT32", 6: "NETGD.BIT missing or not v55p",
          7: "the PS load did not configure v55p", 8: "no folder",
          9: "no usable .GDI, or (no .GDI) no usable .CDI in the folder", 10: "a track file is missing",
          11: "the bus / g1gate_p set-up before any group"}
AB_B4 = {1: "g1gate_p fault (a ball's collision)", 2: "R14 / the groups lost", 3: "H16 not alive",
         4: "core_run gone", 5: "a register read never agreed or a mode switch did not read back (site: B5 ab 5 cause)", 6: "bus guard",
         7: "a core write did not take", 8: "the heartbeat (the service hung)", 9: "SRST",
         10: "a core reset without RESET_SEEN", 11: "DMACKn low / DMARQ high outside a data phase",
         12: "the FIFO level rose in a DMA drain", 13: "tripped", 14: "a packet's words did not count",
         15: "a SET_MODE data-out did not count", 16: "a PIO data-in push did not land",
         17: "quiesce: the board button pressed while serving (b4v4; from b7v3 held 3 s, a short press switches the disc)",
         18: "auto-quiesce: no CD_READ for NETGD_B4_AUTOQ_S seconds (b4v4 diagnostic)"}


def parse_table_b4(path=TABLE_B4):
    """b4.rs: the image, the counters, the escape / stop codes, the x-record bits, the markers."""
    with open(path, encoding="utf-8") as f:
        src = f.read()
    t = {}
    for name, val in re.findall(r"pub const (\w+): (?:u8|u16|u32|usize) = ((?:0x)?[0-9A-Fa-f_]+);", src):
        t[name] = int(val.replace("_", ""), 0)
    m = re.search(r"pub const IMAGE: Image = Image \{\s*len: ([\d_]+),\s*cksum: ([\d_]+),\s*sha256: \"([0-9a-f]+)\",\s*"
                  r"hdr_bits: ([\d_]+),\s*ff_tail: ([\d_]+),\s*done_clk: ([\d_]+),", src)
    if not m:
        raise ValueError("b4.rs: IMAGE not found")
    g = m.groups()
    t["IMAGE"] = {"len": int(g[0].replace("_", "")), "cksum": int(g[1].replace("_", "")), "sha256": g[2],
                  "hdr_bits": int(g[3].replace("_", "")), "ff_tail": int(g[4].replace("_", "")),
                  "done_clk": int(g[5].replace("_", ""))}
    for name in ("MARK_RUN", "MARK_FAULT", "MARK_STOP"):
        mm = re.search(r"pub const " + name + r": u32 = u32::from_le_bytes\(\*b\"(....)\"\);", src)
        t[name] = int.from_bytes(mm.group(1).encode(), "little")
    t["C"] = {k[2:]: v for k, v in t.items() if re.fullmatch(r"C_[A-Z0-9_]+", k)}
    if t["NC"] != len(t["C"]):
        raise ValueError("b4.rs: the C_ layout does not match NC")
    return t


def parse_log_b4(text):
    """The PF b4 lines of one boot."""
    lg = {k: None for k in B4_ONE}
    lg.update({k: [] for k in B4_MANY})
    lg.update({"other": [], "panic": None})
    m = re.search(r"PF b4 panic at (\S+)", text)
    if m:
        lg["panic"] = m.group(1)
    for line in text.splitlines():
        m = B4_LINE_RE.search(line)
        if not m:
            continue
        tag, rest = m.groups()
        kv = _kv_b1(rest)
        if tag == "up" and "ms" not in kv:
            lg["other"].append((tag, rest))
        elif tag in B4_ONE:
            lg[tag] = kv
        elif tag in B4_MANY:
            lg[tag].append(kv)
        else:
            lg["other"].append((tag, rest))
    return lg


RSTTYP_B4 = {0: "general (power-on)", 1: "backup", 2: "watchdog", 3: "software", 4: "user (NRST)"}
END_B4 = {0: "none (the run was still going: cut by a reset or a power loss)", 1: "escape", 2: "stop",
          3: "panic", 4: "HardFault", 5: "trip (SysTick / fault path)",
          6: "b7v13 recovery reset (class 'recover' stop: R14 / bus / FPGA released, MCU reset, the next boot serves again)"}
PH_B4 = {0: "-", 1: "boot", 2: "card mounted", 3: "PS loaded", 4: "serving (R14 low, groups on)"}
PF_B4 = {8: "big read ok", 9: "big read ended by the host (NOP abort)", 10: "GET_TOC answered",
         11: "IP.BIN read ok"}


def prev_words_b4(text):
    """The record's words from probe-rs output ('0x20083f00: 5650.. ..' or bare hex), or a 'PF b4 prev w=[..]'
    log line."""
    m = re.search(r"PF b4 prev w=\[([^\]]*)\]", text)
    if m:
        return [int(x.strip(), 0) for x in m.group(1).split(",") if x.strip()]
    out = []
    for tok in re.split(r"[\s,\[\]]+", text):
        if not tok or tok.endswith(":"):
            continue
        try:
            out.append(int(tok, 16))
        except ValueError:
            continue
    return out


def decode_b4_prev(t, w):
    """[(field, value text)] of a persistent summary record (psload::b4::P_*)."""
    import zlib
    nw = t["P_NW"]
    if len(w) < nw:
        raise ValueError(f"--b4-prev: {len(w)} words, the record has {nw}")
    w = w[:nw]
    crc_i = nw - 1
    magic = int.from_bytes(b"B4PV", "little")
    ver = 1 | nw << 16
    crc = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in w[:crc_i])) & 0xFFFFFFFF
    P = {k[2:]: v for k, v in t.items() if re.fullmatch(r"P_[A-Z0-9_]+", k) and k != "P_NW"}
    g = lambda n: w[P[n]]
    r = [("magic / layout", f"{'ok' if w[0] == magic and w[1] == ver else 'NOT a B4 record'} "
                            f"(0x{w[0]:08x} / 0x{w[1]:08x})"),
         ("crc", f"{'ok' if crc == w[crc_i] else 'BAD (torn or stale; fields below may be mixed)'} "
                 f"(stored 0x{w[crc_i]:08x}, computed 0x{crc:08x})")]
    rst = g("RSTC")
    r.append(("boot count", str(g("BOOT"))))
    r.append(("reset cause (RSTC_SR)", f"0x{rst:08x}: {RSTTYP_B4.get(rst >> 8 & 7, '?')}"))
    def mark(v):
        for n in ("MARK_RUN", "MARK_FAULT", "MARK_STOP"):
            if t.get(n) == v:
                return n
        rec = decode_b4_rec_mark(v, rst)
        if rec:
            return rec
        return "0" if v == 0 else "?"
    r.append(("GPBR4 / GPBR5 at boot", f"0x{g('GPBR4'):08x} ({mark(g('GPBR4'))}) / 0x{g('GPBR5'):08x}"))
    ph = g("PHASE")
    flags = [d for b, d in PF_B4.items() if ph >> b & 1 and b < 16]
    r.append(("phase", f"{PH_B4.get(ph & 0xFF, ph & 0xFF)}; " + (", ".join(flags) if flags else "no flags")))
    # b7v13: bits 31:16 the stack's high-water mark (bytes).
    r.append(("stack high-water (b7v13)", "not measured" if ph >> 16 == 0 else f"{ph >> 16} bytes used"))
    e = g("END")
    how = e >> 24
    det = ""
    if how == 1:
        det = f": esc={e & 0xFF} {ESC_B4.get(e & 0xFF, '')}"
    elif how:
        det = f": ab={e >> 8 & 0xFF} {AB_B4.get(e >> 8 & 0xFF, '')}, trip ab={e >> 16 & 0xFF}"
    r.append(("end", END_B4.get(how, str(how)) + det))
    d = g("DISC")
    # B7 §2.5: a folder past 255 keeps its bits 8..13 in 9..14 (psload::b4::p_disc).
    r.append(("disc", f"folder {(d & 0xFF) | (d >> 9 & 0x3F) << 8:02d}, {'CDI' if d >> 8 & 1 else 'GDI'}, {d >> 16 & 0xFF} tracks"))
    sd = g("SD")
    r.append(("SD init", f"attempts {sd & 0xFF}, result {sd >> 8 & 0xFF} (0 ok)"))
    # b7v13: the SD recoveries while serving (each saturating at 255).
    r.append(("SD recovery (b7v13)", f"re-inits {sd >> 16 & 0xFF}, read retries {sd >> 24 & 0xFF}"))
    r.append(("commands", f"{g('NCMD')} (checks {g('NCHECK')}); last cmd 0x{g('LAST') & 0xFF:02x} "
                          f"op 0x{g('LAST') >> 8 & 0xFF:02x}, taken {g('LAST') >> 16}"))
    r.append(("DMA reads", f"{g('NREAD_OK')} of {g('NREAD')} completed, {g('NSEC')} sectors"))
    r.append(("CD_READ first / last", f"FAD {g('FAD0')} / FAD {g('FADL')} x {g('CNTL')}"))
    r.append(("errors", f"SD {g('ERR') & 0xFFFF}, host-side ends {g('ERR') >> 16}"))
    r.append(("resets", f"DC_RSTn falls {g('RST') & 0xFFFF}, SRST served {g('RST') >> 16}"))
    br = g("BIG_RES")
    r.append(("big read (1ST_READ)", "none" if g("T_BIG") == 0 else
              f"FAD {g('BIG_FAD')} x {g('BIG_CNT')}, res {br & 0xFF}, {br >> 8} sectors pushed, ended t={g('T_BIG')} ms"))
    r.append(("times (ms since boot)", f"up {g('T_UP')}, first CD_READ {g('T_RD0')}, big read end {g('T_BIG')}, "
                                       f"last write {g('T_LAST')}"))
    if "GD" in P:
        gd = g("GD")
        r.append(("B5 0x52 (menu)", "no switch" if gd == 0 else
                  f"folder now {gd & 0xFF:02d}{'+' if gd & 0xFF == 255 else ''}, switches {gd >> 8 & 0xFFF}, refused {gd >> 20}"))
    if "MODEERR" in P:
        me = g("MODEERR")
        if how == 4:
            r.append(("HardFault PC (b6v3)", f"0x{me:08x}"))
        else:
            r.append(("B5 ab 5 cause", decode_b4_modeerr(me)))
    if "PROG" in P:
        r.append(("b6v3 progress", decode_b4_prog(g("PROG"))))
    return r


MS_SITE_B4 = {1: "to_wrap ID", 2: "to_wrap VERSION", 3: "to_core 0xC0DE", 4: "wrapper read", 5: "wrapper live read",
              6: "core read",
              # b6v7: the ab 5 returns that recorded nothing before (psload::b4::MS_ST_WRAP / MS_UP_ID / MS_UP_READY).
              8: "health: wrapper status without ST_WRAP", 9: "up: core ID check", 10: "up: post-reset Status wait"}
# b6v7: sites whose slot is a wrapper address (g1gate_p's map), not a core slot.
MS_WRAPPER_SITES_B4 = {8: {0x02: "status"}}
# b6v6: psload::b4::MS_SOFT -- no stop; live FIFO-level reads that never
# agreed and were read again (slot = the last one, value = how many).
MS_SOFT_B4 = 7
SLOT_NAME_B4 = {0x00: "HW", 0x01: "STATUS", 0x06: "SECNR", 0x0a: "read FIFO level", 0x0b: "write FIFO level",
                0x0c: "ID", 0x0d: "INTRQ", 0x18: "host Status / AltStatus reads",
                0x19: "host Data reads", 0x1d: "CD-DA control", 0x1e: "CD-DA FIFO level",
                0x80: "device 1 HW", 0x8c: "device 1 ID"}


def decode_b4_modeerr(me):
    """P_MODEERR (word 29): an ab 5 stop's site, or (b6v6) the soft-miss tally."""
    if me == 0:
        return "none"
    site, slot, val = me & 0xFF, me >> 8 & 0xFF, me >> 16
    if site in MS_WRAPPER_SITES_B4:
        name = MS_WRAPPER_SITES_B4[site].get(slot, "")
        sl = f"wrapper 0x{slot:02x}" + (f" ({name})" if name else "")
    else:
        name = SLOT_NAME_B4.get(slot, "")
        sl = f"slot 0x{slot:02x}" + (f" ({name})" if name else "")
    if site == MS_SOFT_B4:
        return (f"no ab 5 stop; b6v6 live level reads that never agreed (read again, not a stop): {val}, "
                f"the last at {sl}")
    return f"{MS_SITE_B4.get(site, site)} at {sl}, last value 0x{val:04x}"


# b7v13 (psload::b4::rec_mark / rec_of): GPBR4 of a recovery reset.
REC_TAG_B4 = 0xC4
REC_MAX_B4 = 3
RSTTYP_SOFT_B4 = 3


def decode_b4_rec_mark(v, rstc=None):
    """'recovery reset n of max, folder d' for a well-formed GPBR4 recovery word, else None. With `rstc`
    (RSTC_SR at that boot) also whether the firmware took it (a software reset only)."""
    n, dir_ = v >> 16 & 0xF, v & 0xFFFF
    if v >> 24 != REC_TAG_B4 or (v >> 20 & 0xF) != (~n & 0xF) or not 1 <= n <= REC_MAX_B4 or not 1 <= dir_ <= 9999:
        return None
    txt = f"b7v13 recovery reset {n} of {REC_MAX_B4}, folder {dir_:02d}"
    if rstc is not None and (rstc >> 8 & 7) != RSTTYP_SOFT_B4:
        txt += "; NOT taken: not a software reset"
    return txt


FR_MAGIC_B4 = int.from_bytes(b"B4FS", "little")
FW_B4 = {1: "escape (after the card checks)", 2: "stop", 3: "quiesce (button)", 4: "auto-quiesce",
         5: "b6v3 early record (up: groups 1 / 4 / 5 on, before the audio group; the run went on)",
         6: "b6v3 fault (panic / HardFault / unhandled exception)",
         7: "b6v3 trip that never reached its end (written from the tick)",
         8: "b6v3 reset while a run was going (found B4RN at boot; the record is the cut run's)",
         9: "b7v13 recovery reset (class 'recover' stop; the next boot served again)"}
PG_B4 = {0: "none", 1: "past the boot escapes", 2: "card mounted", 3: "v55p loaded", 4: "SMC bus set up",
         5: "up: g1gate_p alive", 6: "up: core ready, SECNR written", 7: "up: R14 low, healthy",
         8: "up: groups 1 / 4 / 5 on and checked (b6v1's bring-up)", 9: "up: early flash record written",
         10: "up: 0xBE (audio group) issued", 11: "up: audio group and health checked", 12: "up: pad check done",
         13: "service loop entered", 14: "first health check passed", 15: "first command taken"}
PG_PADS_B4 = ("CDCLK", "SCK", "SDAT", "LRCK", "EMPH")


def fmt_table_b6():
    """psload::cdda::FMT_TABLE (b6v4): the CD-DA format sweep's register values (v55q slot 33), by step."""
    import itertools
    RJ, LJ, I2S, S16, LI, SI, LSB, TONE, EH, EZ = 0, 1, 2, 3, 4, 8, 0x10, 0x20, 0x40, 0x80
    order = lambda o: sum(((sig ^ ball) & 3) << (8 + 2 * ball) for ball, sig in enumerate(o))
    base = [RJ, LJ, I2S | LI, I2S, LJ | LI, S16, S16 | LI, RJ | LI]
    four = [RJ, LJ, I2S | LI, S16]
    t = base + [b | SI for b in base] + [f | TONE for f in four] + [f | LSB for f in four]
    t += [EH | RJ, EH | LJ, EZ | RJ, EZ | LJ]
    perms = list(itertools.permutations(range(4)))
    t += [order(o) | f | TONE for o in perms if o[3] == 3 and o != (0, 1, 2, 3) for f in four]
    t += [order(o) | f | TONE for o in perms if o[3] != 3 for f in (RJ, LJ)]
    return t


# psload::cdda::FMT_DEFAULT (b6v7): 0, the core's reset value -- v55r puts the core's SCK on B3 and SDAT on
# A3, as the 6.0 board is wired. The firmware's default unless a build sets NETGD_B6_SWEEP=1 or NETGD_B6_FMT.
FMT_DEFAULT_B6 = 0x0000
# psload::cdda::FMT_V55Q (b6v5 / b6v6's default): the value HW-verified on 2026-12-02 with v55q (A3 / B3 as the
# v5.5 table has them, so SCK / SDAT swapped in the core). Silent on v55r.
FMT_V55Q_B6 = 0x0500


def describe_fmt_b6(code):
    """A slot 33 value (psload::cdda::FMT_*) as text."""
    sig = ("SCK", "SDAT", "LRCK", "EMPH")
    s = ("right-justified (v55p)", "left-justified", "I2S", "16-bit slots")[code & 3]
    for bit, name in ((4, "LRCK inverted"), (8, "SCK inverted"), (0x10, "LSB first"), (0x20, "FPGA tone"),
                      (0x40, "EMPH high"), (0x80, "EMPH undriven")):
        if code & bit:
            s += ", " + name
    if code & 0xFF00:
        s += "; balls " + " ".join(f"{sig[b]}<-{sig[(code >> (8 + 2 * b) & 3) ^ b]}" for b in range(4))
    return s


def decode_b4_prog(v):
    """psload::b4::P_PROG (b6v3, b6v4's format step) as text."""
    if v == 0:
        return "none (a build before b6v3, or before the boot escapes)"
    s = f"step {v & 0xFF}: {PG_B4.get(v & 0xFF, '?')}; audio group {'from the bring-up' if v >> 8 & 1 else 'at the first CD_PLAY'}"
    f = v >> 9 & 0x7F
    if f == 127:
        s += (f"; CD-DA format pinned, no sweep (b6v7+: 0x{FMT_DEFAULT_B6:04x} {describe_fmt_b6(FMT_DEFAULT_B6)} "
              f"on v55r; b6v5 / b6v6: 0x{FMT_V55Q_B6:04x} {describe_fmt_b6(FMT_V55Q_B6)} on v55q; "
              "unless NETGD_B6_FMT; b6v4: NETGD_B6_FMT)")
    elif f:
        tab = fmt_table_b6()
        code = tab[f - 1] if f <= len(tab) else None
        s += (f"; CD-DA format step {f - 1} (seconds {4 * (f - 1)}..{4 * f} of a play from step 0)"
              + (f": 0x{code:04x} {describe_fmt_b6(code)}" if code is not None else ": outside the table"))
    pd = v >> 16
    if pd & 0x8000:
        st = lambda i: "moves" if pd >> i & 1 else ("high" if pd >> (5 + i) & 1 else "low")
        s += "; last pad check: " + ", ".join(f"{n} {st(i)}" for i, n in enumerate(PG_PADS_B4))
    else:
        s += "; no pad check"
    return s


def decode_b4_flash(w):
    """[(field, text)] of b4v4's flash trailer (psload::b4::FR_*, words 32..63 of the page at 0x9FF00)."""
    import zlib
    crc = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in w[:63])) & 0xFFFFFFFF
    why = w[35]
    r = [("flash trailer", f"magic {'ok' if w[32] == FR_MAGIC_B4 else 'BAD'}, layout 0x{w[33]:08x}, "
                           f"crc {'ok' if crc == w[63] else 'BAD'} (0x{w[63]:08x} / 0x{crc:08x})"),
         ("flash seq (writes ever)", str(w[34])),
         ("written because", f"{FW_B4.get(why & 0xFF, why & 0xFF)}; esc={why >> 8 & 0xFF} "
                             f"{ESC_B4.get(why >> 8 & 0xFF, '')}; ab={why >> 16 & 0xFF} {AB_B4.get(why >> 16 & 0xFF, '')}; "
                             f"write {why >> 24} of this boot"),
         ("written at (ms since boot)", str(w[36]))]
    a0, b0, a1, b1 = w[37], w[38], w[39], w[40]
    if why & 0xFF == 8 and b0 == int.from_bytes(b"RSTC", "little"):
        r.append(("the reset that cut the run", f"RSTC_SR 0x{a0:08x}: {RSTTYP_B4.get(a0 >> 8 & 7, '?')} "
                                                "(of the boot that found B4RN; the record above is the run's)"))
    elif (a0, b0, a1, b1) == (0, 0, 0, 0):
        r.append(("C-1 (warm boot)", "not run (CONF_DONE low at boot)"))
    else:
        pads = lambda a: f"PA1={a >> 1 & 1} PA3..8=0x{a >> 3 & 0x3F:02x}"
        r.append(("C-1 before nCONFIG low", f"{pads(a0)} CONF_DONE={b0 >> 1 & 1} nSTATUS={b0 >> 2 & 1}"))
        r.append(("C-1 100 ms after", f"{pads(a1)} CONF_DONE={b1 >> 1 & 1} nSTATUS={b1 >> 2 & 1}"))
    bt = w[41]
    bl = bt & 0xFF
    bls = f"{bl & 0xF} (rechecked at 1 s: lows {bl >> 4 & 7})" if bl & 0x80 else f"{bl}"
    r.append(("button", f"boot lows {bls}, idle {'high' if bt >> 8 & 1 else 'low'}, "
                        f"quiesce by the button {'yes' if bt >> 9 & 1 else 'no'}"))
    # b7v3 (psload::b7sw::fr_btn_sw): bits 10..15 button switches, 16..22 the last one's folder, 23 it ended empty.
    if bt >> 10 & 0x3FFF:
        r.append(("button switches (b7v3)", f"{bt >> 10 & 0x3F}{'+' if bt >> 10 & 0x3F == 63 else ''}, "
                                           f"last to folder {bt >> 16 & 0x7F:02d}{' (no image: empty drive)' if bt >> 23 & 1 else ''}"))
    # b7v4 (psload::b7ini::fr_ini): 24 GDEMU.INI found, 25 reset switch armed, 26 boot folder = reset_goto,
    # 27 reset_goto's folder did not mount (fallback served), 28..31 Dreamcast-reset switches (15 = 15 or more).
    if bt >> 24 & 0xFF:
        r.append(("GDEMU.INI (b7v4)", f"{'found' if bt >> 24 & 1 else 'absent'}, "
                                      f"reset switch {'armed' if bt >> 25 & 1 else 'off'}, "
                                      f"boot folder {'= reset_goto' if bt >> 26 & 1 else 'the build / GPBR5 one'}"
                                      f"{' (reset_goto did not mount: fallback)' if bt >> 27 & 1 else ''}, "
                                      f"reset switches {bt >> 28 & 0xF}{'+' if bt >> 28 & 0xF == 15 else ''}"))
    rec = decode_b4_rec_mark(w[42])
    r.append(("GPBR4 at the write", f"0x{w[42]:08x}" + (f" ({rec})" if rec else "")))
    return r


# B5v1 / B5v2: the command trace in the flash page's free words 43..62 (psload::b4::FR_TR, TR_*, Trace).
# B5v1 (magic 0x7C): 12 after, 4 ring, byte 2 = packet byte 2, NODONE detail = XS_* bits.
# B5v2 (magic 0x7D): 4 after, 11 ring, byte 2 = time since the previous entry (dt_code), CHECK's ASC in
# byte 1, NODONE detail = ND_*, word 19 = last 0x52 switch ms | ND_POSTED count << 16 | INTRQ races << 24.
FR_TR_B4 = 43
TR_MAGIC_B4 = 0x7C
TR_MAGIC_B4V2 = 0x7D
# B5v3 (magic 0x7E, b5v4 builds): the B5v2 layout but header bits 15..12 = INTRQ races (AUTOQ 12 bits),
# word 16 byte 3 = the last failed 0x52 remount's folder (was GET_SCD), word 18 = after count (8 bits) |
# failed remounts << 8 | PIO CD_READs << 16, word 19 byte 3 = that failure's reason (b4_card gdi / cdi r).
TR_MAGIC_B4V3 = 0x7E
RMFAIL_R_B4 = {1: "no folder", 2: "no .GDI / .CDI", 3: "parse error", 4: "CDI not mapped (> 32 pieces)",
               11: "no usable track (GDI_EMPTY)", 12: "too many tracks", 13: "track order", 14: "sector size",
               15: "track number", 16: "track file missing", 17: "FAD range"}
GD_OPS_B4 = {0x00: "TUR", 0x10: "REQ_STAT", 0x11: "REQ_MODE", 0x12: "SET_MODE", 0x13: "REQ_ERROR",
             0x14: "GET_TOC", 0x15: "REQ_SES", 0x16: "CD_OPEN", 0x20: "CD_PLAY", 0x21: "CD_SEEK",
             0x22: "CD_SCAN", 0x30: "CD_READ", 0x31: "CD_READ2", 0x40: "GET_SCD", 0x52: "GDEMU",
             0x70: "SYS_70", 0x71: "SYS_71"}
ATA_OPS_B4 = {0x00: "ATA NOP", 0x08: "ATA DEVICE RESET", 0xA0: "ATA PACKET", 0xA1: "ATA IDENTIFY PACKET",
              0xEF: "ATA SET FEATURES"}
TR_EVENTS_B4 = {1: "RESET_SEEN (SRST / DC_RSTn) served", 2: "packet dropped at the take (never came whole)"}
NOP_DEF_B4 = {0: "auto", 1: "good", 2: "abrt"}
ND_B4 = {0: "unknown", 1: "a newer command / reset before the ack",
         2: "acked, a newer command / reset before the completion",
         3: "posted, the host's next command came at once (it got the status)",
         4: "data-in: the host never read Status, not drained (host-side end)",
         5: "data-in: Status read, not drained in 2 s (host-side end)",
         6: "data-in: a newer command / reset in the data phase", 7: "data-in: SD read error",
         8: "data-in: read FIFO not empty", 9: "DMA read ended (see the PF b4 r record)",
         10: "data-out: the host's words did not come", 11: "data-in: a newer command right after DATA_IN"}


def tr_len_b4(c):
    return "0 B" if c == 0 else ("> 8 KB" if c >= 15 else f"<= {1 << (c - 1)} B")


def tr_dt_us_b4(c):
    """psload::b4::dt_us: the smallest time (us) of an entry's time code."""
    e, m = c >> 4, c & 0xF
    return m * 8 if e == 0 else ((16 + m) << (e - 1)) * 8


def tr_dt_b4(c):
    if c == 0xFF:
        return "+>=4.06 s (or the first)"
    us = tr_dt_us_b4(c)
    return f"+{us} us" if us < 1000 else (f"+{us / 1000:.1f} ms" if us < 1_000_000 else f"+{us / 1e6:.2f} s")


def tr_entry_b4(e, v2=False):
    """One trace entry (psload::b4::tr_entry) as text."""
    pkt, op, b1, b2, det, kind = e >> 31, e & 0xFF, e >> 8 & 0xFF, e >> 16 & 0xFF, e >> 24 & 0xF, e >> 28 & 7
    dt = f"{tr_dt_b4(b2):>14s}  " if v2 else ""
    if kind == 7:
        return f"{dt}event: {TR_EVENTS_B4.get(op, f'code {op}')}"
    asc = b1 if v2 else b2
    if pkt:
        name = f"{GD_OPS_B4.get(op, 'op')} 0x{op:02x}"
        if op == 0x52:
            if v2:
                args = f" sub 0x{b1:02x}" + (f" arg nibble 0x{det:x}" if kind == 0 else "")
            else:
                args = f" sub 0x{b1:02x}" + ("" if kind == 4 else f" arg 0x{b2:02x}")
        elif v2:
            args = "" if kind == 4 else f" [1]=0x{b1:02x}"
        else:
            args = f" [1]=0x{b1:02x}" + ("" if kind == 4 else f" [2]=0x{b2:02x}")
    else:
        name = f"{ATA_OPS_B4.get(op, 'ATA cmd')} 0x{op:02x}"
        args = f" feat=0x{b1:02x}"
    if kind == 6:
        nd = (f"no completion: {ND_B4.get(det, det)}" if v2 else
              "no completion (reached:" + "".join(f" {n}" for i, n in enumerate(("ack", "data", "done", "irq"))
                                                  if det >> i & 1) + ")")
    res = {0: "GOOD",
           1: f"GOOD, PIO data-in {tr_len_b4(det)}",
           2: f"GOOD, DMA {tr_len_b4(det)}",
           3: f"GOOD, data-out {tr_len_b4(det)}",
           4: f"CHECK {det:X}/{asc:02X}",
           5: f"ATA ERR 0x{det:x}{' (ABRT)' if det == 4 else ''}",
           6: nd if kind == 6 else ""}[kind]
    return f"{dt}{name}{args} -> {res}"


def decode_b4_trace(w):
    """[(field, text)] of the B5v1 / B5v2 trace (words FR_TR..62 of the flash page); [] for an older page."""
    if len(w) < 64:
        return []
    tr = w[FR_TR_B4:63]
    hdr = tr[0]
    if hdr >> 24 not in (TR_MAGIC_B4, TR_MAGIC_B4V2, TR_MAGIC_B4V3):
        return [("command trace", "none (an older page: words 43..62 are 0x%08x ...)" % hdr)]
    v3 = hdr >> 24 == TR_MAGIC_B4V3
    v2 = hdr >> 24 == TR_MAGIC_B4V2 or v3
    nafter, nring_max = (4, 11) if v2 else (12, 4)
    ring0 = 1 + nafter
    cw = ring0 + nring_max
    nring = hdr >> 20 & 0xF
    nop = hdr >> 16 & 0xF
    aq = hdr & (0xFFF if v3 else 0xFFFF)
    r = [("build", f"NETGD_B4_AUTOQ_S={aq} ({'off' if aq == 0 else 'auto-quiesce on'}), "
                   f"NETGD_B4_NOP={NOP_DEF_B4.get(nop, nop)}; trace {'B5v3' if v3 else 'B5v2' if v2 else 'B5v1'}")]
    c52, cops, cn = tr[cw], tr[cw + 1], tr[cw + 2]
    n_after, npio = (cn & 0xFF, cn >> 16) if v3 else (cn & 0xFFFF, cn >> 16)
    b = lambda x, i: x >> (8 * i) & 0xFF
    sat = lambda v: f"{v}{'+' if v == 255 else ''}"
    r.append(("0x52 counts", f"52 00 (version) {sat(b(c52, 0))}, 52 81 (step) {sat(b(c52, 1))}, "
                             f"52 82 (mount) {sat(b(c52, 2))}"))
    scd = "" if v3 else f"GET_SCD 0x40 {sat(b(c52, 3))}, "
    r.append(("op counts", f"{scd}TUR {sat(b(cops, 0))}, REQ_STAT {sat(b(cops, 1))}, "
                           f"REQ_ERROR {sat(b(cops, 2))}, GET_TOC {sat(b(cops, 3))}, PIO CD_READs {npio}"))
    if v2:
        tw = tr[cw + 3]
        r.append(("last 0x52 switch", f"{tw & 0xFFFF} ms (remount){'+' if tw & 0xFFFF == 0xFFFF else ''}"))
        races = (f"{hdr >> 12 & 0xF}{'+' if hdr >> 12 & 0xF == 15 else ''}" if v3 else sat(b(tw, 3)))
        r.append(("post races", f"host answered at once {sat(b(tw, 2))}, hand-raised INTRQ taken back {races}"))
    if v3:
        nf, fd, fr = b(cn, 1), b(c52, 3), b(tw, 3)
        r.append(("0x52 remount failures", f"{sat(nf)}" + (f"; the last: folder {fd:02d}, r={fr} "
                                                           f"({RMFAIL_R_B4.get(fr, '?')})" if nf else "")))
    na = min(n_after, nafter)
    r.append(("after the big read", f"{sat(n_after) if v3 else n_after} entries (the first {na} below)" if n_after else
              "nothing (no command after the first big DMA read, or it never ended / never came)"))
    for i in range(na):
        r.append((f"  after[{i}]", f"0x{tr[1 + i]:08x} {tr_entry_b4(tr[1 + i], v2)}"))
    r.append(("last commands", f"{nring} (oldest first{', time since the previous entry first' if v2 else ''})"))
    for i in range(nring):
        r.append((f"  last[{i}]", f"0x{tr[ring0 + i]:08x} {tr_entry_b4(tr[ring0 + i], v2)}"))
    return r


def main_b4_prev(t, words):
    nw = t["P_NW"]
    print(f"B4 persistent summary (psload::b4::PREV_ADDR 0x{t['PREV_ADDR']:08x}, {nw} words; "
          f"the last run kept at 0x{t['PREV_ADDR'] + 4 * nw:08x})")
    parts = [("this boot's record (PREV_ADDR)", words[:nw])]
    if len(words) >= 2 * nw and words[nw] == FR_MAGIC_B4:
        # b4v4's flash page (0x9FF00): the record, then the trailer.
        print("(the words are the flash copy at 0x0009FF00: record + trailer)")
        print("flash record (this boot's record when it was written)")
        for k, v in decode_b4_prev(t, words[:nw]):
            print(f"  {k:24s} {v}")
        for k, v in decode_b4_flash(words[:2 * nw]):
            print(f"  {k:24s} {v}")
        for k, v in decode_b4_trace(words[:2 * nw]):
            print(f"  {k:24s} {v}")
        return 0
    if len(words) >= 2 * nw:
        parts.append(("the last run kept (PREV_RUN_ADDR: the last record past the card mount)", words[nw:2 * nw]))
    for title, w in parts:
        print(title)
        for k, v in decode_b4_prev(t, w):
            print(f"  {k:24s} {v}")
    return 0


def check_b4(t, t3, lg, gdi_dir=None, rbf=None):
    """[(name, PASS / FAIL / WARN / INFO, detail)] of one B4 boot."""
    res = []

    def add(name, ok, detail=""):
        res.append((name, "PASS" if ok else "FAIL", detail))

    def info(name, detail=""):
        res.append((name, "INFO", detail))

    def warn(name, detail=""):
        res.append((name, "WARN", detail))

    R, C, img = t3["R"], t["C"], t["IMAGE"]
    cfg = lg["cfg"]
    if cfg is None:
        add("b4 cfg line", False, "none (not a b4 log?)")
        return res
    add("image numbers = psload::b4::IMAGE",
        (cfg.get("len"), cfg.get("ck"), cfg.get("crc"), cfg.get("done")) ==
        (img["len"], img["cksum"], t["IMAGE_CRC32"], img["done_clk"]),
        f"len {cfg.get('len')}, crc 0x{cfg.get('crc', 0):08x}")
    src = "GPBR5 override" if cfg.get("host") else f"build default {cfg.get('def')}"
    info("folder", f"{cfg.get('dir', 0):02d} ({src}), SMC {'T2 (B1)' if cfg.get('t2') else 'v55p'}, "
         f"NOP {'ABRT' if cfg.get('nop_abrt') else 'GOOD'}")
    g4 = cfg.get("gpbr4", 0)
    names = {t["MARK_RUN"]: "B4RN", t["MARK_FAULT"]: "B4FL", t["MARK_STOP"]: "B4SP", 0: "0"}
    info("GPBR4 at boot", f"0x{g4:08x} ({names.get(g4) or decode_b4_rec_mark(g4) or 'other'})")
    if rbf:
        with open(rbf, "rb") as f:
            d = f.read()
        crc = zlib.crc32(d) & 0xFFFFFFFF
        add("--rbf = psload::b4::IMAGE (length, CRC-32)", len(d) == img["len"] and crc == t["IMAGE_CRC32"],
            f"{len(d)} bytes, crc 0x{crc:08x}")
    boot = lg["boot"] or {}
    end = lg["end"] or {}
    esc = end.get("esc", boot.get("esc", 0)) or 0
    if esc:
        add("no escape", False, f"esc={esc} ({ESC_B4.get(esc, '?')}); nothing was driven on G1")
    else:
        add("no escape at boot (marker, button)", boot.get("esc") == 0, f"button lows {boot.get('btn_lows')}")
    sd = lg["sd"] or {}
    add("SD: init, SDHC / SDXC, 4-bit", sd.get("r") == 0 and sd.get("hc") is True and sd.get("bus4") is True,
        f"{sd.get('blocks', 0)} blocks, {sd.get('hz', 0)} Hz, {sd.get('ms', '?')} ms")
    add("FAT32", (lg["fat"] or {}).get("r") == 0)
    bit = lg["bit"] or {}
    add("NETGD.BIT = v55p (length, cksum, CRC-32)",
        bit.get("ok") is True and bit.get("size") == img["len"] and bit.get("crc") == t["IMAGE_CRC32"],
        f"size {bit.get('size')}, crc 0x{bit.get('crc', 0):08x}")
    g = lg["gdi"] or {}
    add("GDI parsed, every track file found", g.get("r") == 0,
        f"folder {g.get('dir')}, {g.get('nt')} tracks, boot LBA {g.get('boot')}, lead-out LBA {g.get('lead')}")
    for k in lg["trk"]:
        if not k.get("found"):
            add(f"track {k.get('n')} file", False, k.get("file", "?"))
    trk = gdi_local_b3(gdi_dir) if gdi_dir else None
    if trk is not None:
        same = [(x["no"], x["lba"], x["ctrl"], x["ss"], x["count"]) for x in trk] == \
               [(k.get("n"), k.get("lba"), k.get("ctrl"), k.get("ss"), k.get("count")) for k in lg["trk"]]
        add("tracks = the local copy (--gdi)", same,
            ", ".join(f"T{x['no']} {x['lba']}+{x['count']}x{x['ss']}" for x in trk))
        if not [x for x in trk if x["ctrl"] & 4 and x["lba"] + 150 >= 450000]:
            warn("1ST_READ track", "no data track at FAD >= 450000: the BIOS reads a GD 1ST_READ only there (F0 9.1)")
    ps = lg["ps"] or {}
    if not esc or esc == 7 or ps:
        add("v55p from NETGD.BIT: CONF_DONE at the predicted clock, whole file",
            ps.get("ok") is True and ps.get("dok") is True,
            f"r={ps.get('r')} clk={ps.get('clk')} / {img['done_clk']} ms={ps.get('ms')}")
    up = lg["up"]
    if not esc or esc == 11:
        # b6v2 on: the audio group (6, CDCLK = the AICA's clock) comes up with them.
        add("g1gate_p up: core ready, R14, groups 1 / 4 / 5 (and 6 from b6v2)",
            up is not None and (up.get("lv2", 0) & 0x7E) in (0x32, 0x72),
            "none" if up is None else f"{up.get('ms')} ms, st 0x{up.get('st', 0):04x}, lv2 0x{up.get('lv2', 0):04x}, "
            f"act 0x{up.get('act', 0):04x}, secnr 0x{up.get('secnr', 0):04x}")
    for tag, rest in lg["other"]:
        if tag in ("up", "push", "secnr", "srst", "mis", "dmack", "note", "ps", "v4", "v5", "gd", "c1", "flash", "quiesce", "au", "early", "b6", "sdm", "b7", "btn", "ini", "rst", "sdt", "tp"):
            info(f"PF b4 {tag}", rest)
    # b7v5: one PF b4 rt line per big DMA read (>= 16 sectors): how many, the last.
    rts = [r_ for tg, r_ in lg["other"] if tg == "rt"]
    if rts:
        info("PF b4 rt (big DMA reads: us, KiB/s, sd / push / wait / crc split)", f"{len(rts)} lines; last: {rts[-1]}")
    for h in lg["hl"]:
        info("health line", " ".join(f"{k}={v}" for k, v in h.items()))
    # The commands.
    ops = []
    for x in lg["x"]:
        w0 = x.get("w0", 0) & 0xFF
        pk = x.get("pk") or [0]
        ops.append(opcode_name(pk[0] & 0xFF) if w0 == PACKET_R6 else f"ATA 0x{w0:02x}")
        if trk is not None and w0 == PACKET_R6 and pk[0] & 0xFF == 0x14 and x.get("n") and x.get("st", 0) & t["XS_DATA"]:
            area = pk[0] >> 8 & 1
            want = zlib.crc32(gdi_toc_b3(trk, area)[:x["n"]]) & 0xFFFFFFFF
            add(f"cmd {x.get('k')} GET_TOC area {area}: CRC-32 = the GDI's TOC", x.get("crc") == want,
                f"0x{x.get('crc', 0):08x} / 0x{want:08x}")
    info("commands", f"{len(ops)}: " + ", ".join(ops[:80]) + (" ..." if len(ops) > 80 else ""))
    dropped = [x.get("k") for x in lg["x"] if x.get("st", 0) & t["XS_DROP"]]
    if dropped:
        info("commands replaced / reset / timed out on the host side (no completion)", str(dropped))
    late = [x.get("k") for x in lg["x"] if x.get("irq") == 0xFFFF]
    if late:
        info("completions whose INTRQ waited > 50 ms (host Status read late)", str(late))
    # The DMA reads. R223: a `NETGD_B8_RD=v7n` build computes no CRC for
    # them (the record's word is 0): nothing to compare.
    no_crc = any(tg in ("v5", "b7", "tp") and re.search(r"\brd=v7n\b", rest) for tg, rest in lg["other"])
    if no_crc:
        info("DMA read CRCs", "rd=v7n: not computed by this build (check the data with a v7 build)")
    served_1st = False
    for q in lg["r"]:
        w = q.get("w") or []
        if len(w) != t3["NR"]:
            add(f"read {q.get('i')} record", False, f"{len(w)} words")
            continue
        fad, cnt, rs = w[R["FAD"]], w[R["CNT"]], w[R["RES"]]
        tag = f"read {q.get('i')} (cmd {w[R['K']]}, FAD {fad} x{cnt})"
        if rs == 0:
            add(tag + ": every word taken by G1 DMA", w[R["PUSHED"]] == cnt * 1024,
                f"{w[R['NCHUNK']]} chunk(s), SD {w[R['SD_US']]} us, push {w[R['PUSH_US']]} us, "
                f"first word {w[R['FIRST_US']]} us, empty {w[R['EMPTY_US']]} us, {w[R['TEND']] - w[R['T']]} ms")
            if fad >= 450000:
                served_1st = True
            if trk is not None and not no_crc:
                data = gdi_sectors_b3(trk, fad, cnt)
                if data is None:
                    add(tag + ": in the local GDI", False)
                else:
                    want = zlib.crc32(data) & 0xFFFFFFFF
                    add(tag + ": CRC-32 = the local GDI's sectors", w[R["CRC"]] == want,
                        f"0x{w[R['CRC']]:08x} / 0x{want:08x}")
        elif rs in (1, 4, 5, 6, 7):
            warn(tag + f": res={rs} ({RES_B3.get(rs, '?')}; no completion, the BIOS asks again)")
        else:
            add(tag + f": res={rs} ({RES_B3.get(rs, '?')})", False)
    res.append(("B4: a read at FAD >= 450000 (1ST_READ) served", "PASS" if served_1st else "INFO",
                "yes" if served_1st else "no"))
    for r_ in lg["rstn"]:
        info("DC_RSTn falls", f"{r_.get('n')} at {r_.get('t')} ms")
    if lg["sum"]:
        c = lg["sum"][-1].get("c") or []

        def cv(n):
            return c[C[n]] if len(c) > C[n] else 0
        info("counters (last PF b4 sum)", ", ".join(f"{n.lower()}={cv(n)}" for n in sorted(C, key=C.get)))
        add("no SD read error", cv("NSDERR") == 0, str(cv("NSDERR")))
        add("every SMC chunk landed whole", cv("NPUSHBAD") == 0, str(cv("NPUSHBAD")))
        for n, what in (("NSTOP", "plan stops answered CHECK 5/24/00"), ("NDEV1", "commands to device 1 (not answered)"),
                        ("NSECNR", "SECNR lost without RESET_SEEN (rewritten)"),
                        ("NDMACK", "DMACK falls outside a data phase")):
            if cv(n):
                warn(what, str(cv(n)))
    elif not esc:
        info("PF b4 sum", "none yet (one every 10 s while serving)")
    if lg["panic"]:
        add("no panic", False, lg["panic"])
    st = lg["stop"]
    if st and st.get("ab") in (17, 18):
        info("the service quiesced (b4v4: R14 released, then idle)",
             f"ab={st.get('ab')} ({AB_B4.get(st.get('ab'), '?')}), t={st.get('t')} ms")
    elif st:
        add("the service did not stop", False,
            f"ab={st.get('ab')} ({AB_B4.get(st.get('ab'), '?')}), trip={st.get('trip')}, t={st.get('t')} ms")
    elif not esc:
        info("the service", "still serving at the end of the log" if not end else f"ended: {end}")
    return res


def main_b4(t, t3, lg, gdi_dir=None, rbf=None, strict=False):
    print(f"B4 (feature b4): power-on boot, v55p {t['IMAGE']['len']} B from NETGD.BIT, the GDI of one folder")
    if lg is None:
        print(f"no --log: image len {t['IMAGE']['len']} cksum {t['IMAGE']['cksum']} crc 0x{t['IMAGE_CRC32']:08x} "
              f"CONF_DONE at {t['IMAGE']['done_clk']}; {t['NC']} counters")
        return 0
    res = check_b4(t, t3, lg, gdi_dir, rbf)
    for name, verdict, detail in res:
        print(f"{verdict:<4} {name}" + (f": {detail}" if detail else ""))
    nfail = sum(v == "FAIL" for _, v, _ in res)
    npass = sum(v == "PASS" for _, v, _ in res)
    nwarn = sum(v == "WARN" for _, v, _ in res)
    print(f"summary: {npass} pass, {nfail} fail, {nwarn} warn")
    return 1 if strict and nfail else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--real", default=REAL)
    ap.add_argument("--comp", default=COMP)
    ap.add_argument("--table", help="attempt table (default: sweep3.rs, sweep4.rs / sweep5.rs with --sweep 4 / 5)")
    ap.add_argument("--sweep", type=int, choices=(3, 4, 5, 6, 7, 8, 9, 10, 11, 12), default=3,
                    help="3: the five sweep-3 models; 4: the sync model on the sweep-4 table; "
                         "5: the decompressor model on the sweep-5 table; "
                         "6: the frame / CRC model and the 26-group rules on the sweep-6 table; "
                         "7: the frame / CRC model on the sweep-7 table (genuine stream to frame 1268); "
                         "8: the same on the sweep-8 table (EP2C5 stage-0 stream, gated full load); "
                         "9: the sweep-9 gate, the candidate-line measurement and its classification "
                         "(exit 1 on a gate mismatch or missing lines); "
                         "10: the sweep-10 gate, the ten pull-up code variants and the decode of each line's ball "
                         "(exit 1 on an incomplete run); "
                         "11: the sweep-11 scan core tests T0..T3, pass / fail per expectation "
                         "(exit 1 with --strict on any fail); "
                         "12: Run A, the three scan2 variants: T0, g1x measurements, the v1 load signature "
                         "and the B4 verdict (exit 1 with --strict on any fail, H2 / H3 / undecided included)")
    ap.add_argument("--dec", action="store_true", help="the decompressor model on sweep 4's table (with --sweep 4)")
    ap.add_argument("--sync", action="store_true", help="sweep 3's table under the sync model (e.g. with its --log)")
    ap.add_argument("--cyc", default=CYC, help="OpenGDEMU.rbf (the Cyclone II head sweep 4 copies)")
    ap.add_argument("--log", help="decoded RTT log (defmt-print / probe-rs output)")
    ap.add_argument("--e0", type=int, help="control drop clock (default: #0 of the log, else 580)")
    ap.add_argument("--stg", default=STG, help="stage0.rbf for the EP2C5 (sweep 8; NETGD_STAGE0_EP2C5_RBF)")
    ap.add_argument("--d6", action="store_true", help="sweep 8 with the header patch DE -> D6 (ps-sweep8-d6)")
    ap.add_argument("--dump", type=int, help="print one attempt's first 0x60 bytes (.bin view)")
    ap.add_argument("--pcdir", default=PULLCODE_DIR, help="sweep 10: out-ci/pullcode-run2 (the ten variant files)")
    ap.add_argument("--code", default=CODE_CSV, help="sweep 10: ep2c5_pullcode.csv (ball of each codeword)")
    ap.add_argument("--model", action="store_true",
                    help="sweep 10: recompute each variant's CONF_DONE with the frame model (~1.5 s a file)")
    ap.add_argument("--strict", action="store_true", help="sweep 11 / 12 / run4 / run5 / run6: exit 1 on any failed expectation")
    ap.add_argument("--run4", action="store_true",
                    help="Run B (ps-run4): the v55g load and the gated G1 walk of run4.rs WALK, pass / fail per "
                         "check and step (exit 1 with --strict on any fail; the --sweep value is ignored)")
    ap.add_argument("--run5", action="store_true",
                    help="Run C (ps-run5): the v55g load and the mode-3 status answers of run5.rs STEPS, pass / fail "
                         "per check, the BIOS reactions, the D7 decision and the captured cycles (exit 1 with --strict "
                         "on any fail)")
    ap.add_argument("--run6", action="store_true",
                    help="Run E (ps-run6, stages E-pre and E0a; a ps-run6d log is judged by its PF r6d lines): the v55g load, the core checks and the write path "
                         "of E-pre, the group-4 refreshes, the PACKET command and its 12 bytes, the captures "
                         "(exit 1 with --strict on any fail)")
    ap.add_argument("--b1", action="store_true",
                    help="boot phase B1 (ps-b1): the SD card, NETGD.BIT, the PS stages and the bus test (bit-banged vs "
                         "SMC), pass / fail per check (exit 1 with --strict on any fail); --rbf: the file copied to "
                         "the card as NETGD.BIT, --gdi: the local copy of the card's folder 01")
    ap.add_argument("--b4", action="store_true",
                    help="boot stage B4 (feature b4, the power-on firmware): the escapes, the card, NETGD.BIT = v55p, "
                         "the PS load, g1gate_p up, every command and DMA read (--gdi: CRC-32 of each read and GET_TOC "
                         "against the local copy of the folder), the counters, a stop (exit 1 with --strict on any fail)")
    ap.add_argument("--b4-prev", nargs="*", metavar="WORD",
                    help="B4's persistent boot summary: the 64 words read over SWD (probe-rs read @P b32 0x20083F00 64: "
                         "this boot's record, then the last run kept; 32 words for the first only), as hex words on the command line, or none with --log FILE holding the "
                         "probe-rs output or a 'PF b4 prev w=[..]' line")
    ap.add_argument("--rbf", help="--b1: the file copied to the card as NETGD.BIT (checked against psload::b1); "
                                  "--b4: the same against psload::b4 (v55p)")
    ap.add_argument("--gdi", help="--b1: the local copy of folder 01 (each logged track's first sector CRCs); "
                                   "--run6 with a ps-run6h (B3) log: the local copy of folder NN (tracks, every "
                                   "read's CRC-32, the GET_TOC replies)")
    ap.add_argument("--scan-csv", default=SCAN_CSV, help="sweep 11: ep2c5_scan.csv (ball of each raw index)")
    ap.add_argument("--win-log2", type=int, default=G_WIN_LOG2_12,
                    help="sweep 12: the g1x window the log must show (28; 14 for logs built from tb_scan2.v)")
    args = ap.parse_args(argv)

    try:
        return main_run(args)
    except ValueError as e:
        print("ERROR: " + str(e), file=sys.stderr)
        return 2


def main_run(args):
    if args.b4_prev is not None:
        text = " ".join(args.b4_prev)
        if not args.b4_prev and args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                text = f.read()
        return main_b4_prev(parse_table_b4(), prev_words_b4(text))
    if args.b4:
        lg = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                lg = parse_log_b4(select_run(f.read()))
        return main_b4(parse_table_b4(), parse_table_b3(), lg, args.gdi, args.rbf, args.strict)
    if args.b1:
        lg = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                lg = parse_log_b1(select_run(f.read()))
        return main_b1(parse_table_b1(), lg, args.rbf, args.gdi, args.strict)
    if args.run6:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                text = select_run(f.read())
            # ps-run6h (B3): its own checks (the GDI, the reads, the counters).
            if "PF b3 " in text:
                return main_b3(parse_table_b3(), parse_log_b3(text), args.gdi, args.strict)
            log = parse_log_r6(text)
        return main_run6(parse_table8(args.table or TABLE9), parse_table_r4(), parse_table_r6(), log, args.strict)
    if args.run5:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log_r5(select_run(f.read()))
        return main_run5(parse_table8(args.table or TABLE9), parse_table_r4(), parse_table_r5(), log, args.strict)
    if args.run4:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log_r4(select_run(f.read()))
        return main_run4(parse_table8(args.table or TABLE9), parse_table_r4(), log, args.strict)
    if args.sweep == 12:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log12(select_run(f.read()))
        return main_sweep12(parse_table8(args.table or TABLE9), parse_table12(), parse_table11(), log, args.strict,
                            args.win_log2)
    if args.sweep == 11:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log11(select_run(f.read()))
        return main_sweep11(parse_table8(args.table or TABLE9), parse_table11(), log, args.strict, args.scan_csv)
    if args.sweep == 10:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log10(select_run(f.read()))
        return main_sweep10(parse_table8(args.table or TABLE9), parse_pins9(), parse_variants10(), parse_expect10(),
                            load(args.real), load_stg(args.stg), log, args.pcdir, args.code, args.model)

    if args.sweep == 9:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log9(select_run(f.read()))
        return main_sweep9(parse_table8(args.table or TABLE9), parse_pins9(), load(args.real), load_stg(args.stg), log)
    if args.sweep == 8:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log(f.read())
        return main_dec8(parse_table8(args.table or TABLE8), load(args.real), load_stg(args.stg), log, args.d6)
    if args.sweep == 7:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log(f.read())
        return main_dec7(parse_table7(args.table or TABLE7), load(args.real), load_cyc(args.cyc, CYC_LEN7), log)
    real, comp = load(args.real), load(args.comp)
    if args.sweep == 6:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log(f.read())
        return main_dec6(parse_table6(args.table or TABLE6), real, comp, load_cyc(args.cyc, CYC_LEN6), log)
    attempts = parse_table(args.table or {3: TABLE, 4: TABLE4, 5: TABLE5}[args.sweep])
    cyc = load_cyc(args.cyc, CYC_LEN5 if args.sweep == 5 else CYC_LEN) if args.sweep in (4, 5) else None
    log = None
    if args.log:
        with open(args.log, encoding="utf-8", errors="replace") as f:
            log = parse_log(f.read())
    e0 = args.e0
    if e0 is None and log and log["attempts"].get(0, {}).get("r") == 0:
        e0 = log["attempts"][0]["clk"]
    e0 = e0 or E0_NOMINAL

    if args.dump is None and args.sweep == 5:
        return main_dec(attempts, real, comp, cyc, log)
    if args.dump is None and args.sweep == 4 and args.dec:
        return main_dec(attempts, real, comp, cyc, log, spec=RUN4_SPEC)
    if args.dump is None and args.sweep == 4:
        return main_sync(attempts, real, comp, cyc, log)
    if args.dump is None and args.sync:
        return main_sync(attempts, real, comp, None, log, spec=None)

    if args.dump is not None:
        st = build(attempts[args.dump], real, comp, cyc)
        d = st.data()
        print(f"#{args.dump} {describe(attempts[args.dump])} (.bin view, first 0x60 bytes)")
        for off in range(0, 0x60, 16):
            print(f"  {off:03x}: " + " ".join(f"{rev8(b):02x}" for b in d[off:off + 16]))
        return 0

    print(f"E0 = {e0} (byte {byte_of(e0)}); values: byte(+bits from E0); spec | computed, * = differs")
    head = f"{'#':>2} {'attempt':<34}" + "".join(f" {m:>17}" for m in MODELS)
    if log:
        head += "  measured"
    print(head)
    for row in table_rows(attempts, real, comp, e0, log):
        cells = []
        for k, m in enumerate(MODELS):
            vals = row["pred"][m]
            comp_s = "/".join(fmt_outcome(v, e0) for v in vals)
            spec = row["spec"][k] if row["spec"] else ""
            flag = "" if spec_ok(spec, vals, e0) else "*"
            if log and "match" in row:
                flag += "=" if row["match"][m] else ""
            cells.append(f" {(spec or '-') + '|' + comp_s + flag:>17}")
        line = f"{row['id']:>2} {row['desc'][:34]:<34}" + "".join(cells)
        if log and "meas" in row:
            run = log["attempts"][row["id"]]
            mv = row["meas"]
            ns = run["us"] * 1000 // run["clk"] if run["clk"] else 0
            line += f"  {fmt_outcome(mv, e0) if isinstance(mv, int) else mv} clk={run['clk']} pw={run['pw'] if run['pw'] != 0xFFFFFFFF else '-'} ns/bit={ns}"
        print(line)
    print("Hunt by N:")
    for row in table_rows(attempts, real, comp, e0):
        if len(row["hunt"]) > 1:
            print(f"  #{row['id']}: " + ", ".join(f"N {a}..{b}: {fmt_outcome(v, e0)}" for v, a, b in row["hunt"]))
    if log:
        if log["gate"]:
            g = log["gate"]
            print(f"gate: controls agree={g['ctl']} pick={g['pick']} full={g['full']} left_ms={g['left_ms']}")
        if 23 in log["attempts"]:
            r = log["attempts"][23]
            print(f"full load: r={r['r']} ({RC.get(r['r'], r['r'])}) clk={r['clk']} us={r['us']}")
        if log["end"]:
            print(f"end: {log['end']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
