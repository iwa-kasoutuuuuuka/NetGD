#!/usr/bin/env python3
"""ps-sweep3 host model: build the attempt streams, predict the drop, compare
with a run's log.

    python tools/pinfind/psmodel.py                       # predictions
    python tools/pinfind/psmodel.py --log run.txt         # + the run
    python tools/pinfind/psmodel.py --e0 581 --dump 5     # one attempt's bytes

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
      7: "decode", 8: "deadline"}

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

    def __init__(self, src):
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


def build(a, real, comp):
    st = Stream(comp if a["src"] == "Comp" else real)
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

# ---- the log -----------------------------------------------------------------


LINE_RE = re.compile(
    r"PF s3 a=(\d+) r=(\d+) clk=(\d+) us=(\d+) w=(\d+) pw=(\d+) pb2=(\w+) pb1=(\w+) pa23=(\w+) f=(\d+)")
GATE_RE = re.compile(r"PF s3 gate ctl=(\w+) pick=(\d+) full=(\d+) left_ms=(\d+)")
END_RE = re.compile(r"PF s3 end (.*?) ms=(\d+) tripped=(\w+) ncfg_low=(\w+)")
HDR_RE = re.compile(r"PF s3 hdr rc=(\d+) cc=(\d+) n=(\d+) cut=(\d+) ns=(\d+)")


def parse_log(text):
    runs = {}
    out = {"attempts": runs, "gate": None, "end": None, "hdr": None}
    for line in text.splitlines():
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
            continue
        m = END_RE.search(line)
        if m:
            out["end"] = {"why": m.group(1), "ms": int(m.group(2)), "tripped": m.group(3) == "true",
                          "ncfg_low": m.group(4) == "true"}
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
    ap.add_argument("--table", default=TABLE)
    ap.add_argument("--log", help="decoded RTT log (defmt-print / probe-rs output)")
    ap.add_argument("--e0", type=int, help="control drop clock (default: #0 of the log, else 580)")
    ap.add_argument("--dump", type=int, help="print one attempt's first 0x60 bytes (.bin view)")
    args = ap.parse_args(argv)

    attempts = parse_table(args.table)
    real, comp = load(args.real), load(args.comp)
    log = None
    if args.log:
        with open(args.log, encoding="utf-8", errors="replace") as f:
            log = parse_log(f.read())
    e0 = args.e0
    if e0 is None and log and log["attempts"].get(0, {}).get("r") == 0:
        e0 = log["attempts"][0]["clk"]
    e0 = e0 or E0_NOMINAL

    if args.dump is not None:
        st = build(attempts[args.dump], real, comp)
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
