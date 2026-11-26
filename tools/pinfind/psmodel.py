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
import os
import re
import sys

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


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--real", default=REAL)
    ap.add_argument("--comp", default=COMP)
    ap.add_argument("--table", help="attempt table (default: sweep3.rs, sweep4.rs / sweep5.rs with --sweep 4 / 5)")
    ap.add_argument("--sweep", type=int, choices=(3, 4, 5, 6, 7, 8, 9), default=3,
                    help="3: the five sweep-3 models; 4: the sync model on the sweep-4 table; "
                         "5: the decompressor model on the sweep-5 table; "
                         "6: the frame / CRC model and the 26-group rules on the sweep-6 table; "
                         "7: the frame / CRC model on the sweep-7 table (genuine stream to frame 1268); "
                         "8: the same on the sweep-8 table (EP2C5 stage-0 stream, gated full load); "
                         "9: the sweep-9 gate, the candidate-line measurement and its classification "
                         "(exit 1 on a gate mismatch or missing lines)")
    ap.add_argument("--dec", action="store_true", help="the decompressor model on sweep 4's table (with --sweep 4)")
    ap.add_argument("--sync", action="store_true", help="sweep 3's table under the sync model (e.g. with its --log)")
    ap.add_argument("--cyc", default=CYC, help="OpenGDEMU.rbf (the Cyclone II head sweep 4 copies)")
    ap.add_argument("--log", help="decoded RTT log (defmt-print / probe-rs output)")
    ap.add_argument("--e0", type=int, help="control drop clock (default: #0 of the log, else 580)")
    ap.add_argument("--stg", default=STG, help="stage0.rbf for the EP2C5 (sweep 8; NETGD_STAGE0_EP2C5_RBF)")
    ap.add_argument("--d6", action="store_true", help="sweep 8 with the header patch DE -> D6 (ps-sweep8-d6)")
    ap.add_argument("--dump", type=int, help="print one attempt's first 0x60 bytes (.bin view)")
    args = ap.parse_args(argv)

    if args.sweep == 9:
        log = None
        if args.log:
            with open(args.log, encoding="utf-8", errors="replace") as f:
                log = parse_log9(f.read())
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
