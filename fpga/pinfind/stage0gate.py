#!/usr/bin/env python3
"""Stage-0 gate: every pad cell of the routed netlist must be output-free.

build.sh runs this for a stage-0 design (params.txt `stage0 1`) after checkpnr.
It reads Supra's routed netlist (<work>/PinFind_routed.v) and fails unless
  - the number of alta_dio cells equals --pins, and no other cell has a .padio,
  - every alta_dio has .oe(gnd), .datain(gnd), .datainh(gnd),
  - every alta_dio has OE_POWERUP 0, CFG_OPEN_DRAIN 0, CFG_LVDS_OUT_EN 0,
    CFG_SSTL_OUT_EN 0 and CFG_ROCT_EN 0 (each defparam present and 0).
A stage-0 image runs where the board's lines may be driven by the Dreamcast,
so a pad that could drive must never get through (Fable audit, 2026-11-24).
Pure text check: it proves what Supra wrote, not what the silicon does.
"""
import argparse
import re
import sys

PORTS_GND = ("oe", "datain", "datainh")
PARAMS_ZERO = ("OE_POWERUP", "CFG_OPEN_DRAIN", "CFG_LVDS_OUT_EN", "CFG_SSTL_OUT_EN", "CFG_ROCT_EN")

CELL_RE = re.compile(r"^\s*(\w+)\s+([\w.\\\[\]]+)\s*\((.*?)\);", re.S | re.M)
PORT_RE = re.compile(r"\.(\w+)\(([^()]*)\)")
PARAM_RE = re.compile(r"^\s*defparam\s+([\w.\\\[\]]+?)\.(\w+)\s*=\s*([^;]+);", re.M)


def zero(value):
    v = value.strip()
    if "'" in v:
        v = v.split("'", 1)[1][1:]
    return v != "" and set(v) <= {"0"}


def check(text, pins):
    errors = []
    cells = {}
    for kind, name, body in CELL_RE.findall(text):
        if kind in ("module", "defparam", "assign", "input", "output", "inout", "wire"):
            continue
        ports = dict(PORT_RE.findall(body))
        if kind == "alta_dio":
            cells[name] = ports
        elif "padio" in ports:
            errors.append(f"{kind} {name} has a .padio but is not alta_dio")
    if len(cells) != pins:
        errors.append(f"{len(cells)} alta_dio cells, expected {pins}")
    params = {}
    for name, key, value in PARAM_RE.findall(text):
        params.setdefault(name, {})[key] = value
    for name, ports in cells.items():
        for p in PORTS_GND:
            if ports.get(p, "").strip() != "gnd":
                errors.append(f"{name}: .{p}({ports.get(p, 'missing')}) is not gnd")
        got = params.get(name, {})
        for k in PARAMS_ZERO:
            if k not in got:
                errors.append(f"{name}: defparam {k} missing")
            elif not zero(got[k]):
                errors.append(f"{name}: {k} = {got[k].strip()}")
    return len(cells), errors


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--netlist", required=True)
    ap.add_argument("--pins", type=int, required=True)
    a = ap.parse_args(argv)
    with open(a.netlist, encoding="utf-8", errors="replace") as f:
        n, errors = check(f.read(), a.pins)
    for e in errors[:40]:
        print("STAGE0GATE FAIL", e)
    if errors:
        print(f"STAGE0GATE FAIL {len(errors)} problem(s)")
        return 1
    print(f"STAGE0GATE PASS {n} pad cells, all oe/datain gnd, no output enables")
    return 0


if __name__ == "__main__":
    sys.exit(main())
