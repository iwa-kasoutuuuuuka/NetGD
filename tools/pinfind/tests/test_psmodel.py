"""Tests for tools/pinfind/psmodel.py (ps-sweep3 / 4 / 5 / 6 / 7 / 8 / 9 / 10 / 11 / 12 host model, ps-run4).

Run B (ps-run4): the tables of common/psload/src/run4.rs (V55G, WALK,
PRE_ADDRS), the step verdict in the firmware's order, and synthetic Run-B
logs: a perfect walk with the sourcing groups off / on, a fault, a
non-follow, a mismatch, a refusal, a ball off its rest level, init / pre /
G0 / final faults and the --strict exit code.

Sweep 12: the tables of common/psload/src/sweep12.rs, the verdict rule on the
g1x items of the four tb_scan2.v scenarios (sweep12_tb_items.txt: quiet, H1,
H2, H3) and synthetic sweep-12 logs built from them: the decision table, the
v1 load signature, run faults and the --strict exit code.

Sweep 11: the tables of common/psload/src/sweep11.rs, the decode model of
scan_core.v, and synthetic sweep-11 logs: pass / fail per expectation and
the --strict exit code.

Sweep 10: the variant and expected-code tables of common/psload/src/sweep10.rs
(with the ep2c5 code table when it is there), the decode bit, and synthetic
sweep-10 logs: the per-line decode classes and the exit code (1 on an
incomplete run).

Sweep 9: the gate (sweep 8's #0 and #2), the candidate lines of
common/psload/src/sweep9.rs, and synthetic sweep-9 logs: the per-line
classification and the exit code (1 on a gate mismatch or missing lines).

Sweep 7: the table of common/psload/src/sweep7.rs against sweep7_golden.txt,
the bounds (never the final frames), a log with a CONFDONE_TRIP line, and,
with OpenGDEMU.rbf in the working tree, the cut points, the flipped bits and
SPEC7.

Sweep 6: the table of common/psload/src/sweep6.rs (lengths included) against
sweep6_golden.txt, the CRC-16 and the frame / CRC model on synthetic bits,
and, with OpenGDEMU.rbf in the working tree, the frame layout, SPEC6 and
sweep 5's run (PSMODEL_SWEEP5_LOG) under the models.

Sweep 5: the table of common/psload/src/sweep5.rs against sweep5_golden.txt,
the zero-nibble compressor and the decompressor model on synthetic bits
(golden values), and, with the files in the working tree, SPEC5 and the
sweep-4 run (PSMODEL_SWEEP4_LOG) under that model.

Sweep 4: the table of common/psload/src/sweep4.rs against sweep4_golden.txt
(synthetic sources, the Cyclone II head included), the sync model on
synthetic bits, and, only where the files are in the working tree (skipped
otherwise), the model on the real streams, OpenGDEMU.rbf and the sweep-3 run
log (PSMODEL_SWEEP3_LOG overrides its path).

    python -m unittest discover -s tools/pinfind/tests

The Rust table (common/psload/src/sweep3.rs) is parsed as the firmware's
definition; the build is checked against the CRCs the Rust tests write to
sweep3_golden.txt from the same synthetic sources. No bitstream is in the
repository: the model tests use a stand-in whose first 0x30 bytes are the
stage-0 header as docs/research/ag16k-ps-runs-20261124.md lists it (.bin
view) and whose rest is a fixed pattern with short zero runs.
"""
import os
import re
import sys
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))

import psmodel  # noqa: E402

GOLDEN = os.path.join(HERE, "sweep3_golden.txt")
GOLDEN4 = os.path.join(HERE, "sweep4_golden.txt")
GOLDEN5 = os.path.join(HERE, "sweep5_golden.txt")
GOLDEN6 = os.path.join(HERE, "sweep6_golden.txt")
SWEEP5_LOG = os.environ.get("PSMODEL_SWEEP5_LOG", r"H:\PicoSWD\census\sweep5_20261125.log")
SWEEP4_LOG = os.environ.get("PSMODEL_SWEEP4_LOG", r"H:\PicoSWD\census\sweep4_20261125.log")
SWEEP3_LOG = os.environ.get("PSMODEL_SWEEP3_LOG", r"H:\PicoSWD\census\sweep3_20261125.log")

# .bin 0x00..0x2f, the run record's table (section 2.4).
HEADER_BIN = bytes.fromhex(
    "967e3c5a" "01500010" "0000ffff" "00030000" + "00" * 16
    + "2200fc06" "00000022" "a2000020" "006ab720")


def synth():
    """The synthetic sources of common/psload/tests/sweep3.rs."""
    r = bytes(((((i * 7) ^ ((i >> 3) * 13)) + 0x5A) & 0xFF) for i in range(1024))
    c = bytes(((i * 11) ^ 0xA5) & 0xFF for i in range(1024))
    return r, c


def standin():
    """rbf view: the header, then bytes that are never 00 (no long zero run)."""
    body = bytes(0x11 + (i % 0x5D) for i in range(1024 - len(HEADER_BIN)))
    return bytes(psmodel.rev8(b) for b in HEADER_BIN + body)


class Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table()
        self.assertEqual([a["id"] for a in t], list(range(23)))
        self.assertEqual((t[3]["ncfg"], t[3]["post"]), (1000, 1_000_000))
        self.assertEqual((t[4]["ncfg"], t[4]["post"]), (100_000, 100_000))
        self.assertEqual(t[17]["src"], "Comp")
        self.assertEqual(t[5]["ops"], [("Cut", {"at": 0x30}), ("InsertBytes", {"at": 0x20, "n": 32, "fill": 0})])
        self.assertEqual(t[19]["ops"], [("InsertBits", {"bit": 256, "n": 5})])
        self.assertEqual(t[20]["ops"], [("ReverseWords", {})])
        self.assertEqual(set(psmodel.SPEC), set(range(23)))

    def test_build_matches_the_rust_golden_crcs(self):
        r, c = synth()
        want = {}
        with open(GOLDEN, encoding="utf-8") as f:
            for line in f:
                i, crc = line.split()
                want[int(i)] = int(crc, 16)
        t = psmodel.parse_table()
        self.assertEqual(len(want), len(t))
        for a in t:
            got = psmodel.crc32(psmodel.build(a, r, c).data())
            self.assertEqual(got, want[a["id"]], f"attempt {a['id']}")

    def test_views(self):
        # .bin 0x18 = 0x80 is the first wire bit of that byte.
        t = psmodel.parse_table()
        st = psmodel.build(t[14], bytes(1024), bytes(1024))
        self.assertEqual(st.data()[0x18], 0x01)
        self.assertEqual(st.s.index(1), 0x18 * 8)


class Models(unittest.TestCase):
    def setUp(self):
        self.t = psmodel.parse_table()
        self.real = standin()
        self.comp = bytes(1024)
        self.e0 = 580
        self.real_st = psmodel.Stream(self.real)

    def pred(self, i):
        st = psmodel.build(self.t[i], self.real, self.comp)
        return psmodel.predict(self.t[i], st, self.real_st, self.e0)

    def test_hunt_real_trigger_is_bit_258(self):
        # Zeros from wire bit 112 (after .bin 0x0d = 03) to 257; 0x20 = 22.
        for n in (74, 100, 146):
            self.assertEqual(psmodel.hunt_trigger(self.real_st.s, 0, n), 258)
        self.assertIsNone(psmodel.hunt_trigger(self.real_st.s, 0, 147))

    def test_control_and_waits(self):
        p = self.pred(0)
        for m in psmodel.MODELS:
            self.assertEqual(p[m], [580], m)
        self.assertEqual(self.pred(3)["T"], [("wait", 580)])
        self.assertEqual(self.pred(3)["Rel"], [580])

    def test_shifts(self):
        self.assertEqual(self.pred(5)["Rel"], [580 + 256])
        self.assertEqual(self.pred(5)["Hunt"], [580 + 256])
        self.assertEqual(self.pred(5)["Fix"], [580])
        self.assertEqual(self.pred(6)["Fix"], [("not", 580)])
        self.assertEqual(self.pred(7)["Rel"], [580 + 64])
        self.assertEqual(self.pred(7)["Hunt"], [580 + 62])
        self.assertEqual(self.pred(11)["Rel"], ["none"])
        self.assertEqual(self.pred(13)["Rel"], ["?"])
        self.assertEqual(self.pred(14)["Hunt"], [580 - 66, "none"])
        for i in (15, 16):
            for m in psmodel.MODELS:
                self.assertEqual(self.pred(i)[m], [580 + 896 * 8], (i, m))
        self.assertEqual(self.pred(18)["T"], [581])
        self.assertEqual(self.pred(18)["D2"], [582])
        self.assertEqual(self.pred(19)["T"], [585])
        self.assertEqual(self.pred(19)["D2"], [590])
        self.assertEqual(self.pred(19)["Fix"], [580])
        self.assertEqual(self.pred(19)["Rel"], ["?"])

    def test_spec_agreement_flags(self):
        ok = psmodel.spec_ok
        self.assertTrue(ok("73", [583], 580))
        self.assertFalse(ok("73", [580 + 320], 580))
        self.assertTrue(ok("105", [580 + 256], 580))
        self.assertTrue(ok("+5", [585], 580))
        self.assertTrue(ok("!73", [("not", 580)], 580))
        self.assertTrue(ok("none?", [("wait", 580)], 580))
        self.assertTrue(ok("~65", [514, "none"], 580))


class Log(unittest.TestCase):
    LOG = "\n".join([
        "INFO  PF s3 hdr rc=2379527099 cc=1464191408 n=24 cut=1024 ns=2281",
        "INFO  PF s3 a=0 r=0 clk=581 us=1330 w=161 pw=1500 pb2=true pb1=false pa23=true f=24",
        "INFO  PF s3 a=1 r=1 clk=8192 us=18800 w=5110 pw=4294967295 pb2=true pb1=false pa23=true f=16",
        "INFO  PF s3 a=5 r=0 clk=837 us=1900 w=160 pw=1490 pb2=true pb1=false pa23=true f=24",
        "INFO  PF s3 a=22 r=0 clk=581 us=1330 w=161 pw=1500 pb2=true pb1=false pa23=true f=24",
        "INFO  PF s3 gate ctl=true pick=1 full=1 left_ms=26000",
        "INFO  PF s3 end Configured { at: 23 } ms=14000 tripped=false ncfg_low=true",
    ])

    def test_parse_and_compare(self):
        log = psmodel.parse_log(self.LOG)
        self.assertEqual(sorted(log["attempts"]), [0, 1, 5, 22])
        self.assertEqual(log["attempts"][0]["clk"], 581)
        self.assertEqual(log["gate"], {"ctl": True, "pick": 1, "full": 1, "left_ms": 26000})
        self.assertEqual(log["hdr"]["ns"], 2281)
        self.assertTrue(log["end"]["ncfg_low"])
        t = psmodel.parse_table()
        rows = {r["id"]: r for r in psmodel.table_rows(t, standin(), bytes(1024), 581, log)}
        self.assertEqual(rows[1]["meas"], "none")
        self.assertTrue(rows[1]["match"]["T"], "a clean wait is T's 'none if ready'")
        self.assertFalse(rows[1]["match"]["Rel"])
        self.assertTrue(rows[5]["match"]["Rel"] and rows[5]["match"]["Hunt"])
        self.assertFalse(rows[5]["match"]["Fix"])
        self.assertTrue(all(rows[0]["match"].values()))


def synth_cyc():
    """The synthetic Cyclone II head of common/psload/tests/sweep4.rs."""
    return bytes(((i * 29) ^ 0x3C) & 0xFF for i in range(psmodel.CYC_LEN))


def have(*paths):
    return all(os.path.exists(p) for p in paths)


class Sweep4Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table(psmodel.TABLE4)
        self.assertEqual([a["id"] for a in t], list(range(16)))
        self.assertTrue(all((a["ncfg"], a["post"]) == (1000, 50) for a in t))
        self.assertEqual(t[14]["src"], "Comp")
        self.assertEqual(t[4]["ops"], [("Fill", {"fill": 0}), ("SetRbf", {"at": 64, "rbf": 0x6A}),
                                       ("InsertBits", {"bit": 512, "n": 3})])
        self.assertEqual(t[13]["ops"], [("Prefix", {"fill": 0, "n": 43}), ("PutCyc", {"at": 0, "from": 0, "n": 43})])
        self.assertEqual(set(psmodel.SPEC4), set(range(16)))

    def test_build_matches_the_rust_golden_crcs(self):
        r, c = synth()
        y = synth_cyc()
        want = {}
        with open(GOLDEN4, encoding="utf-8") as f:
            for line in f:
                i, crc = line.split()
                want[int(i)] = int(crc, 16)
        t = psmodel.parse_table(psmodel.TABLE4)
        self.assertEqual(len(want), len(t))
        for a in t:
            got = psmodel.crc32(psmodel.build(a, r, c, y).data())
            self.assertEqual(got, want[a["id"]], f"attempt {a['id']}")


class SyncModel(unittest.TestCase):
    def bits(self, rbf_bytes):
        return psmodel.to_bits(bytes(rbf_bytes))

    def test_variants(self):
        names = [v[0] for v in psmodel.SYNC_VARIANTS]
        self.assertEqual(names, ["8:01010110", "7:0101011", "7:1010110", "6:101011"])
        self.assertEqual(len(psmodel.SYNC_ALL), 6)

    def test_whole_byte_in_zeros_and_ones(self):
        for fill in (0x00, 0xFF):
            d = [fill] * 128
            d[64] = 0x6A
            p = psmodel.sync_predict(self.bits(d))
            self.assertEqual(set(p.values()), {512 + 217}, fill)

    def test_flipped_ends(self):
        d = [0] * 128
        d[64] = 0xEA  # last sync bit 1
        p = psmodel.sync_predict(self.bits(d))
        self.assertEqual(p, {"8:01010110": "none", "7:0101011": 729, "7:1010110": "none", "6:101011": 729})
        d[64] = 0x6B  # first sync bit 1
        p = psmodel.sync_predict(self.bits(d))
        self.assertEqual(p, {"8:01010110": "none", "7:0101011": "none", "7:1010110": 729, "6:101011": 729})

    def test_drop_past_the_cut_is_none(self):
        d = [0] * 128
        d[127] = 0x6A
        self.assertEqual(set(psmodel.sync_predict(self.bits(d)).values()), {"none"})


@unittest.skipUnless(have(psmodel.REAL, psmodel.COMP, psmodel.CYC),
                     "the stage-0 streams / OpenGDEMU.rbf are not in the working tree")
class SyncReal(unittest.TestCase):
    def setUp(self):
        self.real, self.comp = psmodel.load(psmodel.REAL), psmodel.load(psmodel.COMP)

    def test_real_streams(self):
        self.assertEqual(psmodel.sync_anchor(psmodel.Stream(self.real).s, "01010110", 0), 365)
        self.assertEqual(psmodel.sync_anchor(psmodel.Stream(self.comp).s, "01010110", 0), 403)

    def test_spec4_is_what_the_model_computes(self):
        cyc = psmodel.load_cyc()
        t = psmodel.parse_table(psmodel.TABLE4)
        for row in psmodel.sync_rows(t, self.real, self.comp, cyc):
            got = [row["pred"][v[0]] for v in psmodel.SYNC_VARIANTS]
            self.assertEqual(got, psmodel.SPEC4[row["id"]], f"#{row['id']}")

    @unittest.skipUnless(os.path.exists(SWEEP3_LOG), "sweep-3 run log not here")
    def test_sweep3_run_fits_exactly_the_four_variants(self):
        with open(SWEEP3_LOG, encoding="utf-8", errors="replace") as f:
            log = psmodel.parse_log(f.read())
        t = psmodel.parse_table()
        self.assertEqual(len(log["attempts"]), 23)
        fits = {v[0]: True for v in psmodel.SYNC_ALL}
        for a in t:
            st = psmodel.build(a, self.real, self.comp)
            m = psmodel.measured(log["attempts"][a["id"]])
            for k, v in psmodel.sync_predict(st.s, psmodel.SYNC_ALL).items():
                fits[k] &= v == m
        self.assertEqual({k for k, ok in fits.items() if ok}, {v[0] for v in psmodel.SYNC_VARIANTS})


def synth_cyc5():
    """The synthetic Cyclone II head of common/psload/tests/sweep5.rs."""
    return bytes(((i * 29) ^ 0x3C) & 0xFF for i in range(psmodel.CYC_LEN5))


def golden(path):
    want = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            i, crc = line.split()
            want[int(i)] = int(crc, 16)
    return want


def z_header(at=32):
    d = bytearray(1024)
    for k in (at, at + 9, at + 18):
        d[k] = psmodel.SYNC_RBF
    return d


class Sweep5Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table(psmodel.TABLE5)
        self.assertEqual([a["id"] for a in t], list(range(20)))
        self.assertTrue(all((a["ncfg"], a["post"]) == (1000, 50) and a["src"] == "Real" for a in t))
        self.assertEqual(t[17]["ops"], [("Range", {"from": 0, "to": 16, "fill": 0xFF}),
                                        ("PutCyc", {"at": 16, "from": 16, "n": 27}), ("PutNib", {"at": 43})])
        self.assertEqual(t[0]["ops"], [])
        self.assertEqual(t[19]["ops"], [])
        self.assertEqual(set(psmodel.SPEC5), set(range(20)))

    def test_build_matches_the_rust_golden_crcs(self):
        r, c = synth()
        y = synth_cyc5()
        want = golden(GOLDEN5)
        t = psmodel.parse_table(psmodel.TABLE5)
        self.assertEqual(len(want), len(t))
        for a in t:
            got = psmodel.crc32(psmodel.build(a, r, c, y).data())
            self.assertEqual(got, want[a["id"]], f"attempt {a['id']}")

    def test_repeats_of_sweep4(self):
        w4, w5 = golden(GOLDEN4), golden(GOLDEN5)
        self.assertEqual((w5[1], w5[2]), (w4[9], w4[13]))
        self.assertEqual(w5[0], w5[19])


class NibCompress(unittest.TestCase):
    def test_scheme(self):
        # Same cases as nib_compress_scheme in common/psload/tests/sweep5.rs.
        self.assertEqual(psmodel.nib_compress(bytes([0xAB, 0, 0, 0xC0]), 4), bytes([0xB3, 0x8A, 0x0C, 0]))
        self.assertEqual(psmodel.nib_compress(bytes(8), 4), bytes(4))
        self.assertEqual(psmodel.nib_compress(bytes([0xFF] * 8), 4), bytes([0xFF] * 4))
        self.assertEqual(psmodel.nib_compress(bytes([0x10]), 2), bytes([0x12, 0]))
        self.assertEqual(psmodel.nib_compress(bytes([0x22] * 4), 2), bytes([0x2F, 0x22]))

    def test_round_trip_through_the_model(self):
        # Z + nib(src): the model's 26 output groups are src's first 52 bytes.
        r, _ = synth()
        d = z_header()
        d[59:] = psmodel.nib_compress(r, 1024 - 59)
        t = psmodel.dec_trace(psmodel.to_bits(bytes(d)))
        self.assertTrue(t["ok"])
        self.assertEqual(psmodel.from_bits(t["out"]), r[:52])


class DecModel(unittest.TestCase):
    """Golden values on synthetic streams (no bitstream byte)."""

    def p(self, d):
        return psmodel.dec_predict(psmodel.to_bits(bytes(d)))

    def test_zero_header_and_zeros(self):
        self.assertEqual(self.p(z_header()), {"dec": 579, "dec-1": 578})   # sweep 4 #12
        self.assertEqual(self.p(z_header(34)), {"dec": 595, "dec-1": 594})

    def test_group_lengths(self):
        d = z_header()
        d[59:] = bytes([0xFF] * (1024 - 59))
        self.assertEqual(self.p(d)["dec"], 472 + 26 * 20 + 3)
        d = z_header()
        d[59:64] = bytes([0xFF] * 5)
        self.assertEqual(self.p(d)["dec"], 611)
        for v, want in ((0x0F, 595), (0x69, 587), (0x96, 587)):
            d = z_header()
            d[59] = v
            self.assertEqual(self.p(d)["dec"], want, hex(v))

    def test_copies_that_differ_fall_back_to_the_sync_model(self):
        d = z_header()
        d[45] = 1
        self.assertEqual(self.p(d), {"dec": 256 + 217, "dec-1": 256 + 217})
        d = bytearray(1024)
        d[64] = 0x6A
        self.assertEqual(self.p(d)["dec"], 729)                            # sweep 4 #3

    def test_no_sync_and_past_the_cut(self):
        self.assertEqual(self.p(bytes(1024)), {"dec": "none", "dec-1": "none"})
        d = bytearray(1024)
        for k in (990, 999, 1008):
            d[k] = 0x6A
        self.assertEqual(self.p(d)["dec"], "none")                         # 26 groups do not fit


@unittest.skipUnless(have(psmodel.REAL, psmodel.COMP, psmodel.CYC),
                     "the stage-0 streams / OpenGDEMU.rbf are not in the working tree")
class DecReal(unittest.TestCase):
    def setUp(self):
        self.real, self.comp = psmodel.load(psmodel.REAL), psmodel.load(psmodel.COMP)

    def test_spec5_is_what_the_model_computes(self):
        cyc = psmodel.load_cyc(n=psmodel.CYC_LEN5)
        for a in psmodel.parse_table(psmodel.TABLE5):
            st = psmodel.build(a, self.real, self.comp, cyc)
            p = psmodel.dec_predict(st.s)
            self.assertEqual([p[v[0]] for v in psmodel.DEC_VARIANTS], psmodel.SPEC5[a["id"]], f"#{a['id']}")

    def test_sweep4_under_the_model(self):
        cyc = psmodel.load_cyc()
        miss = []
        for a in psmodel.parse_table(psmodel.TABLE4):
            p = psmodel.dec_predict(psmodel.build(a, self.real, self.comp, cyc).s)
            if p["dec"] != psmodel.RUN4[a["id"]]:
                miss.append((a["id"], p["dec"], p["dec-1"]))
        self.assertEqual(miss, [(13, 515, 514)])

    @unittest.skipUnless(os.path.exists(SWEEP4_LOG), "sweep-4 run log not here")
    def test_run4_is_the_log(self):
        with open(SWEEP4_LOG, encoding="utf-8", errors="replace") as f:
            log = psmodel.parse_log(f.read())
        self.assertEqual({i: psmodel.measured(r) for i, r in log["attempts"].items()}, psmodel.RUN4)


def synth_cyc6():
    """The synthetic Cyclone II head of common/psload/tests/sweep6.rs."""
    return bytes(((i * 29) ^ 0x3C) & 0xFF for i in range(psmodel.CYC_LEN6))


class Sweep6Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table6()
        self.assertEqual([a["id"] for a in t], list(range(21)))
        self.assertTrue(all((a["ncfg"], a["post"]) == (1000, 50) and a["src"] == "Real" for a in t))
        self.assertEqual([a["id"] for a in t if a["cut"] != 1024], [1, 2, 3])
        self.assertTrue(all(a["cut"] == psmodel.CUT6_MAX for a in t if a["cut"] != 1024))
        self.assertEqual(t[2]["ops"], [("PutCyc", {"at": 0, "from": 0, "n": 2304}), ("XorRbf", {"at": 0x8A5, "x": 8})])
        self.assertEqual(set(psmodel.SPEC6), set(range(21)))

    def test_build_matches_the_rust_golden_crcs(self):
        r, c = synth()
        y = synth_cyc6()
        want = golden(GOLDEN6)
        t = psmodel.parse_table6()
        self.assertEqual(len(want), len(t))
        for a in t:
            d = psmodel.build6(a, r, c, y)
            self.assertEqual(len(d), a["cut"])
            self.assertEqual(psmodel.crc32(d), want[a["id"]], f"attempt {a['id']}")

    def test_repeats_of_sweep5(self):
        w5, w6 = golden(GOLDEN5), golden(GOLDEN6)
        self.assertEqual((w6[18], w6[19]), (w5[7], w5[9]))
        self.assertEqual(w6[0], w6[20])


class CrcModel(unittest.TestCase):
    """The CRC-16 and the frame model on synthetic bits (no bitstream byte)."""

    def test_crc16(self):
        self.assertEqual(psmodel.crc16([1], 0), 0x8005)
        data = [int((k * 7) % 5 < 2) for k in range(40)]
        c = psmodel.crc16(data)
        crc_bits = [(c >> k) & 1 for k in range(15, -1, -1)]
        self.assertEqual(psmodel.crc16(data + crc_bits), 0)
        # The augmented form with 0xCCE8 is the same check.
        self.assertEqual(psmodel.crc16_aug(data + crc_bits), 0)
        self.assertNotEqual(psmodel.crc16_aug(data + crc_bits[:-1] + [1 - crc_bits[-1]]), 0)

    def synth_stream(self, flip=None):
        """C (a synthetic header) + 0^32 1^256 + block 1 (random-ish data
        and its CRC) + ones, zero-nibble compressed with every group full."""
        out = [0] * 32 + [1] * 256
        data = [int((k * 5) % 7 < 3) for k in range(632 - 288 - 16)]
        c = psmodel.crc16(data)
        out += data + [(c >> k) & 1 for k in range(15, -1, -1)]
        out += [1] * (16 * 40)
        if flip is not None:
            out[flip] ^= 1
        bits = [0] * 128
        hdr = [int(ch) for ch in psmodel.SYNC_BYTE] + [1, 0] * 32
        bits += hdr * 3
        for g in range(0, len(out), 16):
            bits += [1, 1, 1, 1] + out[g:g + 16]
        return bits

    def test_block1(self):
        bits = self.synth_stream()
        t = psmodel.crc_trace(bits)
        self.assertTrue(t["ok"])
        self.assertIsNone(t["fail"])
        self.assertEqual(psmodel.crc_predict(bits), {"crc": "none"})
        # A flip in block 1: groups are 20 wire bits from H = 344; the CRC's
        # last bit (631) is in group 39, the drop at group 41's mask + 2.
        for f in (300, 500, 631):
            p = psmodel.crc_predict(self.synth_stream(flip=f))
            self.assertEqual(p, {"crc": 344 + 41 * 20 + 2}, f)
        # Outside block 1: nothing is checked.
        self.assertEqual(psmodel.crc_predict(self.synth_stream(flip=100))["crc"], "none")
        self.assertEqual(psmodel.crc_predict(self.synth_stream(flip=700))["crc"], "none")

    def test_dec_z(self):
        d = z_header()
        d[59:64] = bytes([0xFF] * 5)
        self.assertEqual(psmodel.decz_predict(psmodel.to_bits(bytes(d))), 619)     # sweep 5 #7
        d = z_header()
        d[59:] = bytes([0xFF] * (1024 - 59))
        self.assertEqual(psmodel.decz_predict(psmodel.to_bits(bytes(d))), "none")  # sweep 5 #3
        self.assertEqual(psmodel.decz_predict(psmodel.to_bits(bytes(z_header()))), 579)


@unittest.skipUnless(have(psmodel.REAL, psmodel.COMP, psmodel.CYC),
                     "the stage-0 streams / OpenGDEMU.rbf are not in the working tree")
class CrcReal(unittest.TestCase):
    def setUp(self):
        self.real, self.comp = psmodel.load(psmodel.REAL), psmodel.load(psmodel.COMP)

    def test_whole_file_layout(self):
        with open(psmodel.CYC, "rb") as f:
            d = f.read()
        bits = psmodel.to_bits(d)
        t = psmodel.dec_trace(bits, groups=0)
        self.assertEqual((t["S"], t["H"], t["ok"]), (128, 344, True))
        out, _, _ = psmodel.decompress(bits, t["H"])
        n = psmodel.FRAME0 + psmodel.FRAME_BITS * psmodel.N_FRAMES
        self.assertEqual(len(out), n + 288)
        self.assertEqual(out[:288], [0] * 32 + [1] * 256)
        self.assertEqual(out[n:], [1] * 288)
        bl = psmodel.blocks(out)
        self.assertEqual(len(bl), 1 + psmodel.N_UNITS + psmodel.N_FRAMES)
        self.assertEqual(bl[1][:2], (1264, 1264 + 3904))
        self.assertEqual(bl[psmodel.N_UNITS][1], psmodel.FRAME0)
        for a, e, st in bl:
            bits_ = psmodel.block_bits(out, a, e, st)
            self.assertEqual(len(bits_), 976 if st == 4 else e - a)
            self.assertEqual(psmodel.crc16(bits_), 0)
            self.assertEqual(psmodel.crc16_aug(bits_), 0)
        # 632..1264: 0x80 x 79; each unit repeats every byte 4 times.
        self.assertEqual(out[632:1264], [1, 0, 0, 0, 0, 0, 0, 0] * 79)
        for a, e, st in bl[1:1 + psmodel.N_UNITS]:
            for p in range(a, e, 32):
                self.assertEqual(out[p:p + 8], out[p + 8:p + 16])
                self.assertEqual(out[p:p + 8], out[p + 16:p + 24])
                self.assertEqual(out[p:p + 8], out[p + 24:p + 32])
        # A flipped 0x80 byte (sweep 6 #7) starts a unit early and fails.
        out2 = list(out)
        out2[888] = 0
        self.assertEqual(psmodel.blocks(out2)[1][:2], (888, 888 + 3904))

    def test_spec6_is_what_the_model_computes(self):
        cyc = psmodel.load_cyc(n=psmodel.CYC_LEN6)
        for a in psmodel.parse_table6():
            p = psmodel.predict6(psmodel.to_bits(psmodel.build6(a, self.real, self.comp, cyc)))
            self.assertEqual([p[c] for c in psmodel.PRED6_COLS], psmodel.SPEC6[a["id"]], f"#{a['id']}")

    def test_sweep5_run_under_the_models(self):
        cyc = psmodel.load_cyc(n=psmodel.CYC_LEN5)
        genuine = {12, 13, 14}
        miss = []
        for a in psmodel.parse_table(psmodel.TABLE5):
            p = psmodel.predict6(psmodel.build(a, self.real, self.comp, cyc).s)
            col = "crc" if a["id"] in genuine else "dec-z"
            if p[col] != psmodel.RUN5[a["id"]]:
                miss.append(a["id"])
        self.assertEqual(miss, [2, 8, 9, 10, 16, 17, 18])

    @unittest.skipUnless(os.path.exists(SWEEP5_LOG), "sweep-5 run log not here")
    def test_run5_is_the_log(self):
        with open(SWEEP5_LOG, encoding="utf-8", errors="replace") as f:
            log = psmodel.parse_log(f.read())
        self.assertEqual({i: psmodel.measured(r) for i, r in log["attempts"].items()}, psmodel.RUN5)


GOLDEN7 = os.path.join(HERE, "sweep7_golden.txt")


def synth_cyc7():
    """The synthetic Cyclone II prefix of common/psload/tests/sweep7.rs."""
    return bytes(((i * 29) ^ 0x3C) & 0xFF for i in range(psmodel.CYC_LEN7))


class Sweep7Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table7()
        self.assertEqual([a["id"] for a in t], list(range(7)))
        self.assertTrue(all((a["ncfg"], a["post"]) == (1000, 50) for a in t))
        self.assertEqual([a["src"] for a in t], ["Real", "Cyc", "Cyc", "Cyc", "Cyc", "Cyc", "Real"])
        self.assertEqual([a["cut"] for a in t], [1024, 74574, 74574, 74574, 1024, 1024, 1024])
        self.assertEqual([a["flips"] for a in t],
                         [[], [], [(0x117F8, 2)], [(0x8E15, 0x40)], [(0x79, 0x10)], [(0xC2, 2)], []])
        self.assertEqual(set(psmodel.SPEC7), set(range(7)))

    def test_never_the_final_frames(self):
        t = psmodel.parse_table7()
        top = max(a["cut"] for a in t)
        self.assertEqual(top, psmodel.CYC_LEN7)
        self.assertLessEqual(top, psmodel.FRAME1269_END)
        self.assertLess(top, psmodel.FF_TAIL)
        self.assertLess(top, psmodel.CYC_FILE_LEN)
        for a in t:
            self.assertTrue(all(x and x & (x - 1) == 0 and at < a["cut"] for at, x in a["flips"]), a["id"])

    def test_build_matches_the_rust_golden_crcs(self):
        r, _ = synth()
        y = synth_cyc7()
        want = golden(GOLDEN7)
        t = psmodel.parse_table7()
        self.assertEqual(len(want), len(t))
        for a in t:
            d = psmodel.build7(a, r, y)
            self.assertEqual(len(d), a["cut"])
            self.assertEqual(psmodel.crc32(d), want[a["id"]], f"attempt {a['id']}")
        self.assertEqual(want[0], golden(GOLDEN6)[0], "the control is sweep 6's")

    def test_log_with_a_confdone_trip(self):
        text = "\n".join([
            "INFO  PF s7 hdr rc=2379527099 cc=1464191408 n=8 cut=74574 ns=2281 yc=1 fc=468522095",
            "INFO  PF s7 a=0 r=0 clk=582 us=1700 w=161 pw=2251 pb2=false pb1=false pa23=true f=24",
            "ERROR PF s7 CONFDONE_TRIP at clk 412345 a=1 bit=true (DCLK stopped, nCONFIG low, run ends)",
            "INFO  PF s7 a=1 r=9 clk=412345 us=1200000 w=161 pw=4294967295 pb2=false pb1=true pa23=true f=81",
            "INFO  PF s7 end Tripped { at: 1 } ms=1500 tripped=true ncfg_low=true cdtrip=true",
        ])
        log = psmodel.parse_log(text)
        self.assertEqual(log["hdr"]["cut"], 74574)
        self.assertEqual(log["cdtrip"], {"clk": 412345, "a": 1, "bit": True})
        self.assertEqual(psmodel.measured(log["attempts"][1]), "confdone-trip")
        self.assertEqual(psmodel.measured(log["attempts"][0]), 582)
        self.assertTrue(log["end"]["cdtrip"] and log["end"]["tripped"])
        # sweep 6's end line (no cdtrip) still reads.
        e = psmodel.parse_log("PF s6 end Done ms=1312 tripped=false ncfg_low=true")["end"]
        self.assertNotIn("cdtrip", e)
        self.assertEqual(e["ms"], 1312)

    def test_cksum(self):
        self.assertEqual(psmodel.posix_cksum(b""), 4294967295)
        self.assertEqual(psmodel.posix_cksum(b"123456789"), 930766865)


@unittest.skipUnless(have(psmodel.REAL, psmodel.CYC),
                     "the stage-0 stream / OpenGDEMU.rbf are not in the working tree")
class Sweep7Real(unittest.TestCase):
    def setUp(self):
        self.real = psmodel.load(psmodel.REAL)
        with open(psmodel.CYC, "rb") as f:
            self.file = f.read()
        self.cyc = self.file[:psmodel.CYC_LEN7]

    def test_file_and_cut_points(self):
        self.assertEqual((len(self.file), psmodel.posix_cksum(self.file)),
                         (psmodel.CYC_FILE_LEN, psmodel.CYC_FILE_CKSUM))
        cp = psmodel.cut_points(self.file)
        self.assertEqual(cp[1268], psmodel.FRAME1268_END)
        self.assertEqual(cp[1269], psmodel.FRAME1269_END)
        self.assertEqual(cp[1270], psmodel.FF_TAIL)
        self.assertEqual(cp["ff"], psmodel.FF_TAIL)
        # The prefix holds frames 0..1268 whole and no more.
        t = psmodel.crc_trace(psmodel.to_bits(self.cyc))
        self.assertIsNone(t["fail"])
        self.assertEqual(len(t["out"]), psmodel.FRAME0 + psmodel.FRAME_BITS * 1269)

    def test_flips_are_literals_where_the_plan_says(self):
        want = {2: (1_196_001, "frame 1200"), 3: (645_446, "frame 636"), 4: (696, "0x80 run"), 5: (1_873, "unit 0")}
        for a in psmodel.parse_table7():
            for at, x in a["flips"]:
                _, o, blk = psmodel.flip_info(self.cyc, at, x)
                self.assertEqual((o, blk), want[a["id"]], a["id"])

    def test_spec7_is_what_the_model_computes(self):
        for a in psmodel.parse_table7():
            p = psmodel.predict7(psmodel.to_bits(psmodel.build7(a, self.real, self.cyc)))
            self.assertEqual([p[c] for c in psmodel.PRED7_COLS], psmodel.SPEC7[a["id"]], f"#{a['id']}")


class Sweep8Table(unittest.TestCase):
    def test_parses_every_attempt(self):
        t = psmodel.parse_table8()
        self.assertEqual([a["id"] for a in t], list(range(7)))
        self.assertTrue(all((a["ncfg"], a["post"]) == (1000, 50) for a in t))
        self.assertEqual([a["src"] for a in t], ["Real", "Stg", "Stg", "Stg", "Stg", "Stg", "Real"])
        self.assertEqual([a["cut"] for a in t], [1024, 2304, 2304, 48230, 48230, 48230, 1024])
        self.assertEqual([a["flips"] for a in t], [[], [], [(0x603, 1)], [], [(0x5E5E, 1)], [(0xBBD5, 1)], []])
        self.assertEqual([a["expect"] for a in t], [582, "none", 12707, "none", 193535, 385067, 582])

    def test_never_the_final_frames(self):
        t = psmodel.parse_table8()
        self.assertEqual(max(a["cut"] for a in t), psmodel.STG_FRAME1268_END)
        self.assertLess(psmodel.STG_FRAME1268_END, psmodel.STG_FRAME1269_END)
        self.assertLess(psmodel.STG_FRAME1269_END, psmodel.STG_FF_TAIL)
        for a in t:
            self.assertTrue(all(x and x & (x - 1) == 0 and at < a["cut"] and at not in psmodel.HDR_OPT_AT
                                for at, x in a["flips"]), a["id"])

    def test_build_and_d6(self):
        r, _ = synth()
        y = bytearray(((i * 29) ^ 0x3C) & 0xFF for i in range(psmodel.STG_FILE_LEN))
        for at in psmodel.HDR_OPT_AT:
            y[at] = psmodel.HDR_OPT_FILE
        y = bytes(y)
        for a in psmodel.parse_table8():
            for d6 in (False, True):
                d = psmodel.build8(a, r, y, d6)
                self.assertEqual(len(d), a["cut"])
                if a["src"] == "Real":
                    self.assertEqual(d, r)
                    continue
                diff = [i for i in range(len(d)) if d[i] != y[i]]
                want = sorted([at for at, _ in a["flips"]] + (list(psmodel.HDR_OPT_AT) if d6 else []))
                self.assertEqual(diff, want, (a["id"], d6))
        with self.assertRaises(ValueError):
            psmodel.d6_patch(bytes(0x30))

    def test_gate_on_a_log(self):
        t = psmodel.parse_table8()
        lines = []
        for a in t:
            if a["expect"] == "none":
                lines.append(f"PF s8 a={a['id']} r=1 clk={a['cut'] * 8} us=1 w=1 pw=4294967295 pb2=true pb1=false pa23=true f=24")
            else:
                lines.append(f"PF s8 a={a['id']} r=0 clk={a['expect']} us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24")
        lines += [
            "PF s8 gate ctl=true pick=7 full=1 left_ms=24000 fail=0 need_ms=4758",
            "WARN  PF s8 CONF_DONE high at clk 386737 (bytes 48342, pad 1, lines 3): DCLK stopped",
            "INFO  PF s8 full r=1 clk=386737 bytes=48342 pad=1 stop=3 tripped=false ms=2300 hold=[3, 3, 3, 3, 3] post=[0, 0, 0, 0]",
            "PF s8 end Done ms=9000 tripped=false ncfg_low=true cdtrip=false full=1",
        ]
        log = psmodel.parse_log("\n".join(lines))
        self.assertEqual(psmodel.gate8(t, log["attempts"]), 0)
        self.assertEqual(log["gate"]["fail"], 0)
        self.assertEqual(log["done"], {"clk": 386737})
        self.assertEqual(log["full"]["hold"], [3] * 5)
        self.assertEqual(log["full"]["post"], [0] * 4)
        self.assertEqual(log["end"]["full"], 1)
        # One clock off on #4 closes the gate on bit 4; a missing #1 on bit 1.
        log["attempts"][4]["clk"] += 1
        del log["attempts"][1]
        self.assertEqual(psmodel.gate8(t, log["attempts"]), (1 << 4) | (1 << 1))


@unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "the stage-0 streams are not here")
class Sweep8Real(unittest.TestCase):
    def setUp(self):
        self.real = psmodel.load(psmodel.REAL)
        self.stg = psmodel.load_stg()

    def test_file_and_cut_points(self):
        self.assertEqual(psmodel.sha256(self.stg), psmodel.STG_FILE_SHA256)
        self.assertEqual([self.stg[at] for at in psmodel.HDR_OPT_AT], [0xDE] * 3)
        cp = psmodel.cut_points(self.stg)
        self.assertEqual((cp[1268], cp[1269], cp[1270], cp["ff"]),
                         (psmodel.STG_FRAME1268_END, psmodel.STG_FRAME1269_END, psmodel.STG_FF_TAIL,
                          psmodel.STG_FF_TAIL))
        for d in (self.stg, psmodel.d6_patch(self.stg)):
            t = psmodel.crc_trace(psmodel.to_bits(d))
            self.assertIsNone(t["fail"])
            self.assertEqual(len(psmodel.blocks(t["out"])), 1278)
        t = psmodel.crc_trace(psmodel.to_bits(self.stg[:psmodel.STG_FRAME1268_END]))
        self.assertIsNone(t["fail"])
        self.assertEqual(len(t["out"]), psmodel.FRAME0 + psmodel.FRAME_BITS * 1269)

    def test_flips_are_literals_where_the_plan_says(self):
        want = {2: (33_500, "frame 9"), 4: (630_836, "frame 621"), 5: (1_259_376, "frame 1265")}
        for a in psmodel.parse_table8():
            for at, x in a["flips"]:
                _, o, blk = psmodel.flip_info(self.stg, at, x)
                self.assertEqual((o, blk), want[a["id"]], a["id"])

    def test_table_is_what_the_model_computes(self):
        for d6 in (False, True):
            for a in psmodel.parse_table8():
                p = psmodel.predict7(psmodel.to_bits(psmodel.build8(a, self.real, self.stg, d6)))
                self.assertEqual(p[psmodel.MODEL8[a["src"]]], a["expect"], f"#{a['id']} d6={d6}")

    def test_refuses_another_file(self):
        # The older, dangerous file of the same name (any renamed copy of it).
        import glob
        bad = os.path.join(os.path.dirname(os.path.dirname(psmodel.STG)), "..", "stage0-ep2c5-rbf")
        for path in glob.glob(os.path.join(bad, "stage0.rbf*")):
            with self.assertRaises(ValueError):
                psmodel.load_stg(path)
        with self.assertRaises(ValueError):
            psmodel.load_stg(psmodel.REAL)


def log9(lv_by_phase=None, coll=None, gate_clks=(582, 12707), ran=31, drop=None, skip=False,
         full=None, ph_tail=None, end=None, mcfg=True, tb=0):
    """A synthetic sweep-9(b) log. lv_by_phase(ph, i) -> lv; coll = (ph, i).
    full: {field: value} overrides of the full line; ph_tail(ph) -> the text
    after drive= of a phase line; end: overrides of the end line."""
    pins = psmodel.parse_pins9()
    codes = ", ".join(str(c) for c, _, _ in pins)
    lines = [
        "PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=2302 sc=1021383474 sl=48342 d6=false",
        f"PF s9 pins n=33 p=[{codes}] touch=[1, 2, 3] psr=[0, 0, 0] osr=[0, 0, 0] mdsr=[0, 0, 0] pusr=[0, 0, 0] odsr=[0, 0, 0]",
    ]
    if mcfg:
        lines.append("PF s9 mcfg mhz=96 drive=144 settle=48 cp=[19, 96, 480, 1920, 9600, 96000] gap=4800 unmask_cp=3 "
                     "hold_cap_us=900000 hold_hard_ms=1000 extra=512")
    lines += [
        "PF tb at=0 demcr=0x00000000 ctrl=0x40000000 lsr=0x0 d=260 ok=true syst=true",
        "PF tb at=1 demcr=0x00000000 ctrl=0x40000001 lsr=0x0 d=260 ok=true syst=true",
        f"PF s9 a=0 r=0 clk={gate_clks[0]} us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24",
        f"PF s9 a=1 r=0 clk={gate_clks[1]} us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24",
    ]
    fail = sum(1 << i for i, (c, w) in enumerate(zip(gate_clks, (582, 12707))) if c != w)
    lines.append(f"PF s9 gate ctl=true pick={2 if not fail else 255} full={1 if not fail else 0} left_ms=24000 fail={fail} need_ms=5000")
    if skip:
        lines.append("PF s9 full skipped: gate=0 sweep_done=true tripped=false (no measurement, nothing after the gate)")
        lines.append("PF s9 end Done ms=9000 tripped=false ncfg_low=true cdtrip=false full=0 restored=true")
        return "\n".join(lines)
    fl = {"r": 1, "rc": 1, "xc": 1, "tripped": "false", "htrip": "false"}
    fl.update(full or {})
    lines.append(f"PF s9 full r={fl['r']} clk=386719 bytes=48339 pad=0 stop=3 rest=17 rc={fl['rc']} extra=512 "
                 f"xc={fl['xc']} hold_us=110000 tripped={fl['tripped']} htrip={fl['htrip']} ms=3000 ran={ran} "
                 "lines=[0, 3, 3, 3, 0] at=[0, 0, 35069, 70120, 0] post=[3, 0, 0, 0]")
    for ph in range(5):
        if not ran >> ph & 1:
            continue
        tail = ph_tail(ph) if ph_tail else f"dead=false tb={tb}"
        lines.append(f"PF s9 ph={ph} pdsr=[1, 2, 3] us=35000 n=33 late=40 drive=150 {tail}")
        for i in range(33):
            if drop == (ph, i):
                continue
            f = 8
            lv = lv_by_phase(ph, i) if lv_by_phase else 0x3F
            if coll == (ph, i):
                f |= 1
            elif coll and coll[1] == i and ph > coll[0]:
                f |= 2
            if tb == 1:
                f |= 128
            lines.append(f"INFO  PF s9 m ph={ph} i={i} f={f} lv={lv} up=3")
    el = {"tripped": "false", "ncfg_low": "true", "restored": "true"}
    el.update(end or {})
    lines.append(f"PF s9 end Done ms=9000 tripped={el['tripped']} ncfg_low={el['ncfg_low']} cdtrip=false full=1 "
                 f"restored={el['restored']}")
    return "\n".join(lines)


class Sweep9(unittest.TestCase):
    def test_gate_is_sweep8s_0_and_2(self):
        t9 = psmodel.parse_table8(psmodel.TABLE9)
        t8 = psmodel.parse_table8()
        self.assertEqual(len(t9), 2)
        for a, k in zip(t9, (0, 2)):
            b = dict(t8[k], id=a["id"])
            self.assertEqual(a, b)

    def test_pins(self):
        pins = psmodel.parse_pins9()
        names = [n for _, n, _ in pins]
        want = ([f"PB{b}" for b in range(9, 17)] + [f"PB{b}" for b in range(25, 32)] + ["PB6", "PB7", "PB8"]
                + [f"PC{b}" for b in range(7)] + ["PB19", "PB23", "PC17", "PC15", "PA22", "PA30", "PA21", "PA28"])
        self.assertEqual(names, want)
        for f in ("PA0", "PA1", "PA3", "PA4", "PA5", "PA6", "PA7", "PA8", "PA11", "PA12", "PA20", "PB18",
                  "PA23", "PA24", "PA25", "PB1", "PB2"):
            self.assertNotIn(f, names)
        # pins2asf's v5.5 map agrees on every SMC / IRQn / RSTn line.
        sys.path.insert(0, os.path.join(HERE, ".."))
        import pins2asf
        for n in names:
            if n not in ("PA21", "PA28"):
                self.assertIn(n, pins2asf.MCU_MAP, n)

    def run9(self, text):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--sweep", "9", "--log", path])
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 9 loads the stage-0 streams")
    def test_classes(self):
        pins = psmodel.parse_pins9()

        def lv(ph, i):
            if i < 10:      # FPGA I/O, user mode at CONF_DONE: held in every C phase
                return 0x3F if ph in (0, 4) else 0x00
            if i < 15:      # FPGA I/O, user mode only after the extra clocks
                return 0x3F if ph != 3 else 0x00
            if i < 20:      # FPGA I/O, never user mode
                return 0x3E
            if i < 25:      # no FPGA pull-up: slow everywhere
                return 0x00
            if i < 28:      # rises late (20 us..1 ms) in U: not counted as an FPGA pull-up
                return 0x30
            return 0x3F if ph != 2 else 0x00   # first held in C1
        log = psmodel.parse_log9(log9(lv, coll=(0, 32)))
        self.assertEqual(psmodel.check9(psmodel.parse_table8(psmodel.TABLE9), pins, log), [])
        v = psmodel.classify9(pins, log)
        self.assertEqual([c for c, _, _ in v[:10]], ["fpga-io+usermode"] * 10)
        self.assertEqual({i for _, i, _ in v[:10]}, {"C0"})
        self.assertEqual({(c, i) for c, i, _ in v[10:15]}, {("fpga-io+usermode", "C2")})
        self.assertEqual({c for c, _, _ in v[15:20]}, {"no-usermode"})
        self.assertEqual({c for c, _, _ in v[20:28]}, {"not-fpga-or-clock"})
        self.assertEqual({(c, i) for c, i, _ in v[28:32]}, {("fpga-io+usermode", "C1")})
        self.assertEqual(v[32][0], "collision")
        rc, out = self.run9(log9(lv, coll=(0, 32)))
        self.assertEqual(rc, 0, out)
        self.assertIn("classes: fpga-io+usermode=19, no-usermode=5, not-fpga-or-clock=8, collision=1, "
                      "not-measured=0", out)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 9 loads the stage-0 streams")
    def test_exit_codes(self):
        rc, out = self.run9(log9())
        self.assertEqual(rc, 0, out)
        # Gate: one clock off, or a skipped full load.
        rc, out = self.run9(log9(gate_clks=(582, 12708)))
        self.assertEqual(rc, 1)
        self.assertIn("gate mismatch", out)
        rc, out = self.run9(log9(gate_clks=(583, 12707), skip=True))
        self.assertEqual(rc, 1)
        # A missing m line, a missing phase.
        rc, out = self.run9(log9(drop=(2, 7)))
        self.assertEqual(rc, 1)
        self.assertIn("m lines missing", out)
        rc, out = self.run9(log9(ran=0b01111))
        self.assertEqual(rc, 1)
        # No full line at all.
        text = "\n".join(l for l in log9().splitlines() if "s9 full" not in l)
        rc, out = self.run9(text)
        self.assertEqual(rc, 1)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 9 loads the stage-0 streams")
    def test_check9_strict(self):
        """sweep9b: every incomplete or unsafe-looking run exits 1 (Fable's check9 list)."""
        cases = [
            (dict(full={"r": 3}), "full r=3"),
            (dict(full={"r": 2}), "full r=2"),
            (dict(ran=0b11011), "not all five phases"),
            (dict(full={"rc": 2}), "rest of the file rc=2"),
            (dict(full={"rc": 6}), "rest of the file rc=6"),
            (dict(full={"xc": 6}), "extra clocks xc=6"),
            (dict(full={"xc": 0}), "extra clocks xc=0"),
            (dict(full={"tripped": "true"}), "full load tripped"),
            (dict(full={"htrip": "true"}), "htrip"),
            (dict(ph_tail=lambda ph: "dead=true tb=2" if ph == 2 else "dead=false tb=0"), "C1: dead=true"),
            (dict(ph_tail=lambda ph: "dead=true"), "U: dead=true"),           # the sweep-9 format
            (dict(ph_tail=lambda ph: "dead=false tb=2" if ph == 4 else "dead=false tb=0"), "U2: tb=2"),
            (dict(end={"restored": "false"}), "restored=False"),
            (dict(end={"ncfg_low": "false"}), "ncfg_low=false"),
            (dict(end={"tripped": "true"}), "end tripped"),
            (dict(mcfg=False), "no mcfg line"),
        ]
        for kw, want in cases:
            rc, out = self.run9(log9(**kw))
            self.assertEqual(rc, 1, (kw, out[-400:]))
            self.assertIn(want, out, kw)
        # The end line without restored= (not a sweep-9 firmware).
        text = log9().replace(" restored=true", "")
        rc, out = self.run9(text)
        self.assertEqual(rc, 1)
        self.assertIn("restored=None", out)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 9 loads the stage-0 streams")
    def test_sweep9_dead_run_fails(self):
        """The two real sweep-9 runs (2026-11-27): every phase dead=true, us=0; exit 1, not-measured."""
        log = log9(ph_tail=lambda ph: "dead=true").replace("us=1 w=1 pw=10", "us=0 w=0 pw=0")
        log = "\n".join(l for l in log.splitlines() if not l.startswith("PF tb"))
        log = "\n".join(l.replace(" f=8 lv=63 up=3", " f=24 lv=0 up=65535") for l in log.splitlines())
        rc, out = self.run9(log)
        self.assertEqual(rc, 1)
        self.assertIn("not-measured=33", out)
        parsed = psmodel.parse_log9(log)
        self.assertEqual({s["tb"] for s in parsed["ph"].values()}, {None})

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 9 loads the stage-0 streams")
    def test_systick_fallback_is_a_note(self):
        rc, out = self.run9(log9(tb=1))
        self.assertEqual(rc, 0, out)
        self.assertIn("timed on SysTick", out)
        self.assertIn("tb=systick", out)
        log = psmodel.parse_log9(log9(tb=1))
        self.assertEqual(log["tb"][1]["ok"], True)
        self.assertEqual({s["tb"] for s in log["ph"].values()}, {1})


def log10(code_of=None, gate_clks=(582, 12707), v=None, ran=None, drop_slot=None, short_slot=None, tail=None,
          end=None, run=None, cfg=True, coll=None, skip=False):
    """A synthetic sweep-10 log. code_of(i) -> the line's ten-char code
    (default: the expected one); a '?' gives lv 0x30 (back between 20 us and
    1 ms). v: {k: {field: value}} overrides of the v lines; tail(slot) -> the
    text after drive= of a ph line; coll = (slot, i)."""
    pins = psmodel.parse_pins9()
    variants = psmodel.parse_variants10()
    expect = psmodel.parse_expect10()
    codes = ", ".join(str(c) for c, _, _ in pins)
    lines = [
        "PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=2302 sc=1021383474 sl=48342 d6=false",
        f"PF s9 pins n=33 p=[{codes}] touch=[1, 2, 3] psr=[0, 0, 0] osr=[0, 0, 0] mdsr=[0, 0, 0] pusr=[0, 0, 0] odsr=[0, 0, 0]",
        "PF s9 mcfg mhz=96 drive=144 settle=48 cp=[19, 96, 480, 1920, 9600, 96000] gap=4800 unmask_cp=3 "
        "hold_cap_us=900000 hold_hard_ms=1000 extra=512",
    ]
    if cfg:
        j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
        lines.append(f"PF s10 cfg nv=10 len=[{j(w['len'] for w in variants)}] ck=[{j(w['cksum'] for w in variants)}] "
                     f"pred=[{j(w['done_clk'] for w in variants)}] tol=8 lz=[{j([4400] * 10)}] slots=12 "
                     "var_ms=1825 budget_ms=18670")
    lines += [
        "PF tb at=0 demcr=0x00000000 ctrl=0x40000001 lsr=0x0 d=388 ok=true syst=true",
        "PF tb at=1 demcr=0x00000000 ctrl=0x40000001 lsr=0x0 d=388 ok=true syst=true",
        f"PF s9 a=0 r=0 clk={gate_clks[0]} us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24",
        f"PF s9 a=1 r=0 clk={gate_clks[1]} us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24",
    ]
    fail = sum(1 << i for i, (c, w) in enumerate(zip(gate_clks, (582, 12707))) if c != w)
    lines.append(f"PF s9 gate ctl=true pick={2 if not fail else 255} full={1 if not fail else 0} left_ms=29800 "
                 f"fail={fail} need_ms=20670")
    if skip:
        lines.append("PF s9 full skipped: gate=0 sweep_done=true tripped=false (no measurement, nothing after the gate)")
        lines.append("PF s9 end Done ms=9000 tripped=false ncfg_low=true cdtrip=false full=0 restored=true")
        return "\n".join(lines)
    ran = (1 << 12) - 1 if ran is None else ran

    def code(i):
        if code_of:
            return code_of(i)
        c = expect[i][1]
        return c or "0" * 10

    def slot_lines(slot):
        if drop_slot == slot:
            return []
        t = tail(slot) if tail else "dead=false tb=0"
        out = [f"PF s10 ph={slot} pdsr=[1, 2, 3] us=36000 n=33 late=73 drive=191 {t}"]
        f, lv, up = [], [], []
        n = 32 if short_slot == slot else 33
        for i in range(n):
            ff = 8
            if slot in (0, 11):
                bit = "1"
            else:
                bit = code(i)[slot - 1]
            if coll == (slot, i):
                ff |= 1
            f.append(ff)
            lv.append({"1": 0x3F, "0": 0x00, "?": 0x30}[bit])
            up.append({"1": 2, "0": 255, "?": 254}[bit])
        j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
        out.append(f"INFO  PF s10 m ph={slot} f=[{j(f)}] lv=[{j(lv)}] up=[{j(up)}]")
        return out

    if ran & 1:
        pass
    vlines = []
    for w in variants:
        k = w["k"]
        if not ran >> (k + 1) & 1:
            continue
        fl = {"r": 1, "clk": w["done_clk"], "dok": "true", "rc": 1, "xc": 1, "tripped": "false", "htrip": "false",
              "meas": "true", "line": 3, "pred": w["done_clk"]}
        fl.update((v or {}).get(k, {}))
        vlines.append(f"PF s10 v k={k} r={fl['r']} clk={fl['clk']} pred={fl['pred']} dok={fl['dok']} bytes=48458 "
                      f"pad=0 stop=3 rest=17 rc={fl['rc']} extra=512 xc={fl['xc']} hold_us=40000 "
                      f"tripped={fl['tripped']} htrip={fl['htrip']} ms=1450 meas={fl['meas']} line={fl['line']} "
                      "post=[3, 0, 0, 0]")
        vlines += slot_lines(k + 1)
    lines += vlines
    for slot in (0, 11):
        if ran >> slot & 1:
            lines += slot_lines(slot)
    rl = {"ran": ran, "nvar": 10, "nmeas": bin(ran >> 1 & 0x3FF).count("1"), "stop": 0, "at": 10,
          "tripped": "false", "htrip": "false"}
    rl.update(run or {})
    lines.append(f"PF s10 run ran={rl['ran']} nvar={rl['nvar']} nmeas={rl['nmeas']} stop={rl['stop']} at={rl['at']} "
                 f"tripped={rl['tripped']} htrip={rl['htrip']} ms=15000")
    el = {"tripped": "false", "ncfg_low": "true", "restored": "true"}
    el.update(end or {})
    lines.append(f"PF s9 end Done ms=25000 tripped={el['tripped']} ncfg_low={el['ncfg_low']} cdtrip=false "
                 f"full={rl['nmeas']} restored={el['restored']}")
    return "\n".join(lines)


BOOT = "[INFO ] CPU Booted!!!\n (netgd netgd/src/main.rs:57)\n"


class Sweep10(unittest.TestCase):
    def test_tables(self):
        variants = psmodel.parse_variants10()
        self.assertEqual([v["done_clk"] for v in variants],
                         [387671, 387703, 387815, 387955, 388019, 387827, 387959, 387863, 387843, 387975])
        for v in variants:
            self.assertEqual(v["done_clk"], v["hdr_bits"] - 17)
        expect = psmodel.parse_expect10()
        self.assertEqual(len(expect), 33)
        self.assertEqual(expect[0], ("M11", "1101000011"))
        self.assertEqual(expect[31], ("H16", None))
        self.assertEqual(expect[32], ("R14", "0010111010"))
        for b, c in expect:
            if c is not None:
                self.assertEqual(c.count("1"), 5, b)
        self.assertEqual(len({c for _, c in expect if c}), 32, "one code per ball")

    @unittest.skipUnless(os.path.exists(psmodel.CODE_CSV), "the code table is on the ep2c5 branch")
    def test_expected_codes_are_the_code_tables(self):
        codes, uncoded = psmodel.load_codes10()
        by_ball = {b: c for c, b in codes.items()}
        for b, c in psmodel.parse_expect10():
            if c is None:
                self.assertIn(b, uncoded)
            else:
                self.assertEqual(by_ball[b], c, b)

    def test_code_bit(self):
        cb = psmodel.code_bit10
        self.assertIs(cb({"f": 8, "lv": 0x3F, "up": 2}), True)
        self.assertIs(cb({"f": 8, "lv": 0x00, "up": 0xFFFF}), False)
        self.assertIsNone(cb({"f": 8, "lv": 0x30, "up": 254}))
        self.assertIsNone(cb({"f": 8, "lv": 0x0F, "up": 2}))
        for f in (1, 2, 4, 16):
            self.assertIsNone(cb({"f": f | 8, "lv": 0x3F, "up": 2}))
        self.assertIs(cb({"f": 8 | 128, "lv": 0, "up": 0xFFFF}), False)
        self.assertIsNone(cb(None))

    def test_decode(self):
        pins = psmodel.parse_pins9()
        expect = psmodel.parse_expect10()
        codes = {c: b for b, c in expect if c}

        def code_of(i):
            if i == 0:
                return "1111111111"            # all-1
            if i == 1:
                return "0000000000"            # all-0
            if i == 2:
                return "1100000000"            # weight 2
            if i == 3:
                return "11010000?1"            # no bit in k8
            if i == 4:
                return expect[5][1]            # PB13 decodes as N12 (a swap)
            if i == 5:
                return "1111100000"            # weight 5, not a v5.5 candidate code
            return expect[i][1] or "0" * 10
        log = psmodel.parse_log10(log10(code_of))
        self.assertEqual(psmodel.check10(psmodel.parse_table8(psmodel.TABLE9), pins, psmodel.parse_variants10(), log), [])
        d = psmodel.decode10(expect, log, dict(codes, **{"1111100000": "C3"}))
        self.assertEqual([x["cls"] for x in d[:6]], ["all-1", "all-0", "weight", "ambiguous", "ball", "ball"])
        self.assertEqual(d[4]["ball"], "N12")
        self.assertFalse(d[4]["match"])
        self.assertEqual(d[5]["ball"], "C3")
        self.assertIn("k8", d[3]["note"])
        self.assertTrue(all(x["match"] and x["cls"] == "ball" for x in d[6:31]))
        self.assertEqual((d[31]["cls"], d[31]["match"]), ("all-0", True), "PA21 on the clock ball H16")
        self.assertEqual((d[32]["ball"], d[32]["match"]), ("R14", True))
        self.assertEqual([x["u"] for x in d], [[True, True]] * 33)

    def run10(self, text):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--sweep", "10", "--log", path, "--pcdir", os.path.join(HERE, "no-such-dir")])
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 10 loads the stage-0 streams")
    def test_complete_run(self):
        rc, out = self.run10(log10())
        self.assertEqual(rc, 0, out)
        self.assertIn("classes: ball=32, all-0=1, all-1=0, weight=0, ambiguous=0, not-measured=0; match 33/33", out)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 10 loads the stage-0 streams")
    def test_exit_codes(self):
        cases = [
            (dict(gate_clks=(582, 12708)), "gate mismatch"),
            (dict(skip=True), "variants skipped"),
            (dict(v={3: {"clk": 387955 + 9}}), "k3: CONF_DONE at clk 387964"),
            (dict(v={3: {"clk": 387955 + 9, "dok": "false"}}), "off by +9"),
            (dict(v={4: {"dok": "false"}}), "k4: firmware dok=False"),
            (dict(v={2: {"r": 3}}), "k2: r=3"),
            (dict(v={2: {"rc": 2}}), "k2: rest of the file rc=2"),
            (dict(v={2: {"xc": 6}}), "k2: extra clocks xc=6"),
            (dict(v={5: {"htrip": "true"}}), "k5: tripped=False htrip=True"),
            (dict(v={5: {"line": 1}}), "k5: lines before M = 1"),
            (dict(ran=(1 << 12) - 1 - (1 << 7)), "not every slot"),
            (dict(ran=(1 << 12) - 1 - (1 << 11)), "not every slot"),
            (dict(drop_slot=4), "k3: no ph line"),
            (dict(short_slot=9), "k8: m line has 32 lines"),
            (dict(tail=lambda s: "dead=true tb=2" if s == 6 else "dead=false tb=0"), "k5: dead=true"),
            (dict(tail=lambda s: "dead=false tb=2" if s == 0 else "dead=false tb=0"), "M_U: tb=2"),
            (dict(end={"restored": "false"}), "restored=False"),
            (dict(end={"ncfg_low": "false"}), "ncfg_low=false"),
            (dict(end={"tripped": "true"}), "end tripped"),
            (dict(run={"nvar": 6, "stop": 1, "at": 6}), "6 variants started"),
            (dict(run={"tripped": "true"}), "run tripped"),
            (dict(cfg=False), "no s10 cfg line"),
            # No line held in a variant: that variant is not in user mode.
            (dict(code_of=lambda i: "1111111111"), "no line held low"),
        ]
        for kw, want in cases:
            rc, out = self.run10(log10(**kw))
            self.assertEqual(rc, 1, (kw, out[-600:]))
            self.assertIn(want, out, kw)
        # Ambiguous lines, a mismatch, a collision: reported, not an error.
        rc, out = self.run10(log10(code_of=lambda i: "1111100000" if i == 0 else "0" * 9 + "?", coll=(3, 5)))
        self.assertEqual(rc, 0, out[-600:])
        self.assertIn("MISMATCH", out)
        self.assertIn("collision in k2", out)

    def test_select_run(self):
        one = BOOT + log10() + chr(10)
        self.assertEqual(psmodel.select_run(one), one)
        warns = []
        twice = one + one
        self.assertEqual(twice.count("CPU Booted"), 2)
        got = psmodel.select_run(twice, warns.append)
        self.assertEqual(got.strip(), one.strip())
        self.assertEqual(len(warns), 1)
        self.assertIn("same run", warns[0])
        with self.assertRaises(ValueError):
            psmodel.select_run(one + BOOT + log10(gate_clks=(583, 12707)), warns.append)

    @unittest.skipUnless(have(psmodel.REAL, psmodel.STG), "main --sweep 10 loads the stage-0 streams")
    def test_duplicated_log(self):
        one = BOOT + log10() + chr(10)
        rc1, out1 = self.run10(one)
        rc2, out2 = self.run10(one + one)
        self.assertEqual((rc1, rc2), (0, 0))
        self.assertEqual(out1, out2)
        rc3, out3 = self.run10(one + BOOT + log10(gate_clks=(583, 12707)))
        self.assertEqual(rc3, 2)


def log11(word=None, t1=None, j2_hz=11_289_600, tog=None, t2a_fc=4096, ab=0, drop=(), unst=23, clock=True):
    """A synthetic sweep-11 log of a perfect run. word(addr, want) -> the
    T0 word read; t1(k, raw) -> the raw index line k moved (None: none);
    tog: {DC name: toggles}; drop: line keys left out."""
    tab = psmodel.parse_table11()
    scan = tab["scan"]
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    L = {}
    L["hdr"] = "PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=2302 sc=1021383474 sl=48342 d6=false"
    L["cfg"] = (f"PF s11 cfg len={scan['len']} ck={scan['cksum']} pred={scan['done_clk']} tol=8 lz=42394 "
                f"hold_ms=8000 tests_ms=4500 budget_ms=12000 t0n={len(tab['t0'])} ntest={len(tab['tl'])}")
    L["bus"] = ("PF s11 bus addr=[40, 64, 65, 66, 67, 68, 69, 70] ncs=81 nrd=51 data=[41] test=[39] "
                "drive=[1, 2, 3] touch=[1, 2, 3] cyc=[384, 96, 288, 48, 384, 192] t1=[1920, 9600]")
    L["tb"] = "PF tb at=1 demcr=0x00000000 ctrl=0x40000001 lsr=0x0 d=388 ok=true syst=true"
    L["a0"] = "PF s9 a=0 r=0 clk=582 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["a1"] = "PF s9 a=1 r=0 clk=12707 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["gate"] = "PF s9 gate ctl=true pick=2 full=1 left_ms=29800 fail=0 need_ms=14000"
    L["load"] = (f"PF s11 load r=1 clk={scan['done_clk']} pred={scan['done_clk']} dok=true bytes=68794 pad=0 stop=3 "
                 "rest=17 rc=1 extra=512 xc=1 hold_us=3700000 tripped=false htrip=false ms=6000 meas=true line=3 "
                 "post=[3, 0, 0, 0]")
    words = []
    for a in tab["t0"]:
        want = psmodel.model11(a)
        words.append(word(a, want) if word else want)
    nbad = sum(w != psmodel.model11(a) for a, w in zip(tab["t0"], words))
    L["t0"] = (f"PF s11 t0 n={len(words)} nbad={nbad} dbits=0x0000 unst=0 id={'true' if nbad == 0 else 'false'} "
               f"a=[{j(tab['t0'])}] w=[{j(words)}]")
    base = [0xFFFF] * 9
    for i, what in psmodel.BUS_RAW11.items():
        n = i // 16
        lvl = ((0x60 + n) >> what & 1) if what < 8 else 0
        if not lvl:
            base[n] &= ~(1 << (i % 16))
    L["t1base"] = f"PF s11 t1 base=[{j(base)}] unst={unst}"
    for k, t in enumerate(tab["tl"]):
        raw = t1(k, t["raw"]) if t1 else t["raw"]
        d = [0] * 9
        if raw is not None:
            d[raw // 16] |= 1 << (raw % 16)
        if t1 is None and t["name"] == "PA21":
            d[79 // 16] |= 1 << (79 % 16)       # PA21 reaches H15 and H16
        if clock and t["name"] == "PB23":
            d[0] |= 0x8000                      # J2 / J1: the free-running clock
            d[1] |= 1
        L[f"t1_{k}"] = f"PF s11 t1 l={k} pin={t['pin']} d=[{j(d)}] b=[{j([0] * 9)}]"
    L["t2a"] = f"PF s11 t2a n=4096 fc={t2a_fc} wc=4091 st=0x500a want_fc=4096 want_wc=4091"
    d = [0, 0, 0, j2_hz // 10, 0, 0, 0, 0]
    for r in range(3):
        L[f"t2b{r}"] = (f"PF s11 t2b r={r} d=[{j(d)}] cyc=[{j([9_600_000] * 8)}] "
                        f"hz=[{j([x * 10 for x in d])}]")
    wc = [0, 0, 0, (j2_hz << 22) // 48_000_000, 0, 1 << 22, 0, 0]
    L["t2c"] = (f"PF s11 t2c done=true wc=[{j(wc)}] hz=[{j([(x * 48_000_000) >> 22 for x in wc])}] cyc=8388608 "
                "ref_hz=48000000 st=0x5010 fc=4194400")
    names = [n for n, _ in tab["dc"]]
    togs = [(tog or {}).get(n, 0) for n in names]
    L["t3"] = f"PF s11 t3 st=0x5000 ot=144000000 cyc=288000000 wcnt=0 tog=[{j(togs)}]"
    s0 = [0] * 9
    s1 = [0xFFFF] * 9
    for n, ri in tab["dc"]:
        if (tog or {}).get(n):
            s0[ri // 16] |= 1 << (ri % 16)
    L["t3s"] = f"PF s11 t3 s0=[{j(s0)}] s1=[{j(s1)}]"
    L["t3c"] = f"PF s11 t3 cap=[{j([0] * 16)}] raw=[{j(base)}]"
    L["sum"] = ("PF s11 sum ab=0 done=15 id=true t0bad=0 t1match=9/9 t2a_fc=4096 j2_hz=11289600 "
                "t3_ot=144000000 quiet_bad=0")
    L["tests"] = f"PF s11 tests ab={ab} done=15 id=true tb=true us=3700000 restored=true"
    L["end9"] = "PF s9 end Done ms=9000 tripped=false ncfg_low=true cdtrip=false full=1 restored=true"
    L["end"] = "PF s11 end restored=true"
    return "\n".join("[INFO ] " + v for k, v in L.items() if k not in drop)


class Sweep11(unittest.TestCase):
    def run11(self, text, strict=True):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--sweep", "11", "--log", path] + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_tables(self):
        tab = psmodel.parse_table11()
        self.assertEqual(tab["scan"]["done_clk"], 550351)
        self.assertEqual(len(tab["t0"]), 63)
        self.assertEqual([t["name"] for t in tab["tl"]][-2:], ["PA26", "PB18"])
        self.assertEqual((tab["tl"][-2]["raw"], tab["tl"][-1]["raw"]), (37, None))
        self.assertEqual(tab["dc"][22], ("WRn", 126))
        for a in tab["t0"]:
            self.assertIsNotNone(psmodel.model11(a))

    def test_model_matches_the_rust_test_values(self):
        m = psmodel.model11
        self.assertEqual((m(0x00), m(0x03), m(0x05), m(0x07), m(0x06)), (0xC0DE, 0x3F21, 0x5CA1, 22, None))
        self.assertEqual((m(0x10), m(0x80), m(0x33), m(0x5F), m(0x0B), m(0xFF)),
                         (0xB410, 0xB780, 0x0008, 0x7FFF, 0xA50B, 0xA5FF))
        self.assertEqual((m(0x60), m(0x69), m(0xB0), m(0xB1), m(0xF7), m(0xF8)),
                         (None, 0xA569, None, 0xA5B1, None, 0xA5F8))

    def test_perfect_run(self):
        rc, out = self.run11(log11())
        self.assertEqual(rc, 0, out)
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS T1: PA26 -> N8", out)
        self.assertIn("PASS T1: PB18 -> no ball", out)
        self.assertIn("PASS T2b: 11.2896 MHz on J2 or J1: on J2", out)
        self.assertIn("PASS T1: PA21 -> H16: changed: 79 (", out)
        self.assertIn("INFO T1: clock bits J2 (15) / J1 (16) excluded", out)
        self.assertNotIn("T1: samples stable", out)

    def test_pa21_needs_both_and_no_clock_means_stable_check(self):
        rc, out = self.run11(log11(t1=lambda k, raw: raw))      # PA21 on H16 only
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL T1: PA21 -> H16", out)
        # no clock bit anywhere: unstable reads are a FAIL again
        rc, out = self.run11(log11(unst=3, clock=False))
        self.assertIn("unstable reads 3", out)

    def test_faults(self):
        def a3_stuck_1(a, w):
            m = psmodel.model11(a | 0x04)
            return w if m is None else m
        cases = [
            (dict(word=lambda a, w: w & ~(1 << 3)), "FAIL T0: D3: stuck 0"),
            (dict(word=a3_stuck_1), "A3 stuck 1"),
            (dict(t1=lambda k, raw: 36 if raw == 37 else raw), "FAIL T1: PA26 -> N8: changed: 36"),
            (dict(t1=lambda k, raw: 12 if raw is None else raw), "FAIL T1: PB18 -> no ball"),
            (dict(j2_hz=11_000_000), "FAIL T2b: 11.2896 MHz on J2 or J1: on no clock"),
            (dict(t2a_fc=4097), "FAIL T2a: H16 free-running count"),
            (dict(tog={"INTRQ": 3}), "FAIL T3: INTRQ quiet"),
            (dict(ab=2), "FAIL tests: no abort"),
            (dict(drop=("load",)), "FAIL load: no s11 load line"),
            (dict(drop=("end",)), "FAIL end: drive lines restored"),
        ]
        for kw, want in cases:
            rc, out = self.run11(log11(**kw))
            self.assertEqual(rc, 1, (kw, out[-800:]))
            self.assertIn(want, out, kw)
            rc, out = self.run11(log11(**kw), strict=False)
            self.assertEqual(rc, 0, kw)

    def test_missing_tests_are_skipped_not_failed(self):
        rc, out = self.run11(log11(drop=("t2a", "t2c", "t3", "t3s", "t3c")))
        self.assertEqual(rc, 0, out)
        self.assertIn("SKIP T3", out)


# ---- sweep 12 -------------------------------------------------------------------------

TB12 = os.path.join(os.path.dirname(os.path.abspath(__file__)), "sweep12_tb_items.txt")


def tb_items12():
    """{scenario: [320 g1x items]} from the tb_scan2.v dump."""
    out = {}
    with open(TB12, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            name, vals = line.split(":", 1)
            out[name] = [int(x) for x in vals.split()]
    return out


def log12(scen=("H1", "quiet", "quiet"), levels=None, t0=None, drop=(), g1x=None, nvar=3, tests_ab=0):
    """A synthetic sweep-12 log: variant k's g1x items are the tb_scan2.v
    scenario scen[k] (window 2^14). levels(k) -> {DC name: '0' / '1' / 'T'}
    overrides of the scan T3 levels; t0(k, addr, want) -> the T0 word;
    g1x: {field: value} overrides of every g1x line; drop: line keys."""
    tab = psmodel.parse_table12()
    tab11 = psmodel.parse_table11()
    items = tb_items12()
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    L = {}
    L["hdr"] = "PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=2302 sc=1021383474 sl=48342 d6=false"
    for v in tab["var"]:
        L[f"cfg{v['v']}"] = (f"PF s12 cfg v={v['v']} len={v['len']} ck={v['cksum']} pred={v['done_clk']} tol=8 "
                             f"pre={v['pre_nibs']} base={v['base_nib']}")
    L["cfg"] = ("PF s12 cfg lz=63353 pre1=1539 pre2=1582 hold_ms=9000 tests_ms=7592 var_ms=10400 budget_ms=31300 "
                "limit_ms=45000 win_log2=14 t0n=63 nitems=142")
    L["bus"] = ("PF s11 bus addr=[40, 64, 65, 66, 67, 68, 69, 70] ncs=81 nrd=51 data=[41] test=[39] "
                "drive=[1, 2, 3] touch=[1, 2, 3] cyc=[384, 96, 288, 48, 384, 192] t1=[1920, 9600]")
    L["tb"] = "PF tb at=1 demcr=0x00000000 ctrl=0x40000001 lsr=0x0 d=388 ok=true syst=true"
    L["a0"] = "PF s9 a=0 r=0 clk=582 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["a1"] = "PF s9 a=1 r=0 clk=12707 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["gate"] = "PF s9 gate ctl=true pick=2 full=1 left_ms=44800 fail=0 need_ms=33300"
    names = [n for n, _ in tab11["dc"]]
    for k in range(nvar):
        v = tab["var"][k]
        L[f"load{k}"] = (f"PF s12 load v={k} r=1 clk={v['done_clk']} pred={v['done_clk']} dok=true "
                         f"bytes={v['len'] - 3} pad=0 stop=3 rest=17 rc=1 extra=512 xc=1 hold_us=5700000 "
                         "tripped=false htrip=false ms=8500 meas=true line=3 post=[3, 0, 0, 0]")
        words = [(t0(k, a, psmodel.model11(a)) if t0 else psmodel.model11(a)) for a in tab11["t0"]]
        nbad = sum(w != psmodel.model11(a) for a, w in zip(tab11["t0"], words))
        L[f"t0{k}"] = (f"PF s12 t0 v={k} n={len(words)} nbad={nbad} dbits=0x0000 unst=0 "
                       f"id={'true' if nbad == 0 else 'false'} w=[{j(words)}]")
        if nbad:
            L[f"tests{k}"] = f"PF s12 tests v={k} ab=6 done=1 id=false tb=true us=1000 restored=true"
            continue
        g = items[scen[k]]
        win = 1 << 14
        gx = {"id": "0x5c21", "win": 14, "st0": "0xa000", "clr": "0xa009", "rdy": "0xa000", "arm": "0xa000",
              "run": "0xa092", "frz": "0xa0e2", "polls": 1, "cyc": win * 2 + 9_600, "stopped": "false",
              "ptr": 296, "unst": 0}
        gx.update(g1x or {})
        L[f"g1x{k}"] = f"PF s12 g1x v={k} " + " ".join(f"{a}={b}" for a, b in gx.items())
        for region, n in tab["plan"]:
            L[f"g{k}_{region}"] = f"PF s12 g v={k} reg={region} w=[{j(g[region * 32:region * 32 + n])}]"
        lv = {n: "1" for n in names}
        lv.update({"INTRQ": "0", "DMARQ": "0", "ADDR0": "0", "RDn": "T", "CSn1": "T"})
        lv.update(levels(k) if levels else {})
        s0, s1 = [0] * 9, [0] * 9
        for n, ri in tab11["dc"]:
            if lv[n] in "0T":
                s0[ri // 16] |= 1 << (ri % 16)
            if lv[n] in "1T":
                s1[ri // 16] |= 1 << (ri % 16)
        tog = [255 if lv[n] == "T" else 0 for n in names]
        L[f"t3{k}"] = f"PF s12 t3 v={k} st=0x5000 ot=268500000 cyc=537000000 wcnt=0 tog=[{j(tog)}]"
        L[f"t3s{k}"] = f"PF s12 t3 v={k} s0=[{j(s0)}] s1=[{j(s1)}]"
        L[f"t3c{k}"] = f"PF s12 t3 v={k} cap=[{j([0] * 16)}] raw=[{j([0xFFFF] * 9)}]"
        L[f"sum{k}"] = f"PF s12 sum v={k} verdict=0 b4r=0"
        L[f"tests{k}"] = f"PF s12 tests v={k} ab={tests_ab} done=31 id=true tb=true us=5700000 restored=true"
    L["run"] = f"PF s12 run nvar={nvar} nmeas={nvar} stop={0 if nvar == 3 else 1} tripped=false htrip=false ms=26000"
    L["end9"] = "PF s9 end Done ms=26500 tripped=false ncfg_low=true cdtrip=false full=3 restored=true"
    L["end"] = "PF s12 end restored=true"
    return "\n".join("[INFO ] " + v for k, v in L.items() if k not in drop)


class Sweep12(unittest.TestCase):
    def run12(self, text, strict=True, win=14):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--sweep", "12", "--log", path, "--win-log2", str(win)]
                                  + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_tables(self):
        tab = psmodel.parse_table12()
        self.assertEqual([v["len"] for v in tab["var"]], [84146, 84135, 84178])
        self.assertEqual([v["done_clk"] for v in tab["var"]], [673151, 673059, 673407])
        self.assertEqual([(v["pre_nibs"], v["base_nib"]) for v in tab["var"]], [(0, 0), (3077, 3100), (3164, 3100)])
        self.assertEqual(sum(n for _, n in tab["plan"]), 142)
        self.assertEqual(tab["plan"][-1], (9, 8))

    def test_summary_matches_the_testbench(self):
        # tb_scan2.v's printed numbers and verdicts
        items = tb_items12()
        want = {"quiet": (0, 0, 0, 0, 569, 0), "H1": (678, 1138, 678, 678, 569, 1),
                "H2": (569, 569, 0, 569, 569, 2), "H3": (14, 12, 0, 6, 565, 3)}
        for name, (nb, na, short, coin, rdf, verdict) in want.items():
            g = dict(enumerate(items[name]))
            s = psmodel.summary12(g)
            self.assertEqual((s["b4_rises"], s["b4_async"], s["short"], s["coin_rd"], s["rd_falls"], s["verdict"]),
                             (nb, na, short, coin, rdf, verdict), name)
            self.assertEqual(s["rd_alt"], g[psmodel.R_GR12 + 22])

    def test_h1(self):
        rc, out = self.run12(log12())
        self.assertEqual(rc, 0, out)
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS B4 verdict: H1", out)
        self.assertIn("INFO verdict per variant: v0 H1, v1 none, v2 none", out)
        self.assertIn("INFO v0 (b) async vs sampled: B4 rises async 1138 vs sampled 678 (async > sampled", out)
        self.assertIn("INFO v1 signature INTRQ: v0/v1/v2 0/0/0: solid 0 in all", out)
        self.assertIn("[as expected]", out)
        self.assertIn("INFO v0 (h) RDn timing: low 12..12 half-ticks (125..125 ns), period 57..58", out)
        self.assertIn("AltStatus bin (CSn0=1 CSn1=0 A=6) 569, other bins 0", out)

    def test_quiet(self):
        rc, out = self.run12(log12(scen=("quiet",) * 3))
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS B4 verdict: quiet", out)

    def test_h2_h3_undecided_fail_strict(self):
        for scen, want in ((("H2", "H2", "H2"), "FAIL B4 verdict: H2"),
                           (("H3", "H3", "H3"), "FAIL B4 verdict: H3"),
                           (("H1", "H1", "quiet"), "FAIL B4 verdict: undecided")):
            rc, out = self.run12(log12(scen=scen))
            self.assertEqual(rc, 1, (scen, out[-600:]))
            self.assertIn(want, out)
            rc, _ = self.run12(log12(scen=scen), strict=False)
            self.assertEqual(rc, 0)

    def test_h3_new_bins_are_logged(self):
        rc, out = self.run12(log12(scen=("H3", "H3", "H3")))
        self.assertIn("INFO v0 (g) NEW write bin 15 (CSn0=0 CSn1=1 A=7): 3 writes", out)
        self.assertIn("C4 5/5", out)

    def test_v1_signature_not_proven(self):
        rc, out = self.run12(log12(levels=lambda k: {"CSn0": "0"} if k == 1 else {}))
        self.assertIn("INFO v1 signature CSn0: v0/v1/v2 1/0/1: follows the FPGA pull (v0 1, v1 0): no driver seen "
                      "[NOT PROVEN: a driven net is expected]", out)
        self.assertEqual(rc, 0, out)       # information, not a failed run

    def test_t0_fault_aborts_the_variant(self):
        rc, out = self.run12(log12(t0=lambda k, a, w: w ^ 0x0008 if k == 1 else w))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL v1 T0: all 63 words as modelled", out)
        self.assertIn("FAIL v1 tests: no abort: ab=6 (T0 did not match", out)
        self.assertIn("FAIL B4 verdict: incomplete", out)

    def test_run_faults(self):
        cases = [
            (dict(g1x={"frz": "0xa0e0"}), "FAIL v0 g1x: status frz = 0xa0e2"),
            (dict(g1x={"stopped": "true"}), "FAIL v0 g1x: window ran to its end"),
            (dict(drop=("g0_7",)), "FAIL v0 g1x items: regions logged"),
            (dict(drop=("load2",)), "FAIL v2 load: no s12 load line"),
            (dict(drop=("end",)), "FAIL end: drive lines restored"),
            (dict(tests_ab=8), "FAIL v0 tests: no abort: ab=8 (PCK0"),
        ]
        for kw, want in cases:
            rc, out = self.run12(log12(**kw))
            self.assertEqual(rc, 1, (kw, out[-800:]))
            self.assertIn(want, out, kw)

    def test_the_window_must_be_the_tables(self):
        rc, out = self.run12(log12(), win=28)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL cfg: win_log2=14 (want 28)", out)
        self.assertIn("FAIL v0 items: ticks = 2^28", out)


def log_r4(src=False, stop=None, step_over=None, snap_over=None, drop=(), init=None, g0_alt=30, fin=None,
           tests=None, pre_word=None, h16=False, restore=None, old_b=False, so=False):
    """A synthetic Run-B log of a perfect walk. stop=(walk index, ab, nsteps
    done): the walk stops in that ball (its step nsteps has the failure
    of step_over). step_over(i, k, [st_arm, st, pulses, follow, mis]) ->
    the same list; snap_over(i, k, snap) -> snap; init / fin / tests:
    field overrides; drop: line keys; restore(i) -> (rs flags, 10 words)
    for the b line (default: none needed); old_b: no rs / r fields; so: Run D
    (ps-run4-srconly: IORDY, INTRQ, DMARQ only, so=true on the tests line)."""
    tab = psmodel.parse_table_r4()
    img, walk = tab["img"], tab["walk"]
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    L = {}
    L["hdr"] = "PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=2302 sc=1021383474 sl=48342 d6=false"
    L["cfg"] = (f"PF r4 cfg len={img['len']} ck={img['cksum']} pred={img['done_clk']} tol=8 lz=67348 hold_ms=23314 "
                f"tests_ms=20314 walk_ms=12876 budget_ms=24600 limit_ms=45000 nball=24 "
                f"src={'true' if src else 'false'} npre={len(tab['pre'])}")
    L["bus"] = ("PF s11 bus addr=[40, 64, 65, 66, 67, 68, 69, 70] ncs=81 nrd=51 data=[41] test=[39] "
                "drive=[1, 2, 3] touch=[1, 2, 3] cyc=[384, 96, 288, 48, 384, 192] t1=[1920, 9600]")
    L["a0"] = "PF s9 a=0 r=0 clk=582 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["a1"] = "PF s9 a=1 r=0 clk=12707 us=1 w=1 pw=10 pb2=false pb1=false pa23=true f=24"
    L["gate"] = "PF s9 gate ctl=true pick=2 full=1 left_ms=44800 fail=0 need_ms=26600"
    L["load"] = (f"PF r4 load r=1 clk={img['done_clk']} pred={img['done_clk']} dok=true bytes={img['len'] - 3} "
                 "pad=0 stop=3 rest=17 rc=1 extra=512 xc=1 hold_us=12500000 tripped=false htrip=false ms=15400 "
                 "meas=true line=3 post=[3, 0, 0, 0]")
    pre = [psmodel.pre_model_r4(a) for a in tab["pre"]]
    if pre_word:
        pre = [pre_word(a, w) for a, w in zip(tab["pre"], pre)]
    L["pre"] = f"PF r4 pre n={len(pre)} bad=0 unst=0 h16={'true' if h16 else 'false'} w=[{j(pre)}]"
    iv = {"st_on": "0x01c0", "st_clr": "0x01c0", "stage": "0x001f", "seq": "0x0000", "lv2": "0x8000",
          "flt": "0x0000", "held": "0x01e0"}
    iv.update(init or {})
    L["init"] = "PF r4 init " + " ".join(f"{a}={b}" for a, b in iv.items())
    lv0, lv1 = 0xFFFF, 0xFEFC
    cnt = {"alt": 0, "valid": 0, "intrq": 0}

    def snap():
        return [cnt["alt"], 0, 0, 0, 0, cnt["intrq"], 0, cnt["valid"] & 0xFFFF, lv0, lv1]

    a = snap()
    cnt["alt"] += g0_alt
    L["g0"] = f"PF r4 g0 a=[{j(a)}] b=[{j(snap())}]"
    nball, stop_ix = 0, 0
    for i, e in enumerate(walk):
        if e["source"] and not src or so and e["b"] > 2:
            continue
        snaps, steps = [snap()], []
        cnt["alt"] += 6
        snaps.append(snap())
        ab, ns = 0, 3
        for k, (mode, w, n) in enumerate(psmodel.steps_r4(e)):
            st = [0x01E1, 0x01E4, n + 1, n + 1, 0]
            if step_over:
                st = step_over(i, k, st)
            steps.append(st)
            cnt["alt"] += n + 2 if psmodel.is_data_r4(e["b"]) else 1
            cnt["valid"] += 4 * (n + 1)
            if e["b"] == 0 and k > 0:
                cnt["intrq"] += n + 1
            if stop and stop[0] == i and stop[2] == k + 1:
                ab, ns = stop[1], k + 1
                break
            snaps.append(snap())
        if ab == 0:
            cnt["alt"] += 6
            snaps.append(snap())
        if snap_over:
            snaps = [snap_over(i, k, list(x)) for k, x in enumerate(snaps)]
        rs, rw = restore(i) if restore else (0, [0] * 10)
        L[f"b{i}"] = (f"PF r4 b i={i} ball={e['b']} ab={ab} ns={ns} st=[{j(sum(steps, []))}] "
                      f"s=[{j(sum(snaps, []))}]" + ("" if old_b else f" rs={rs} r=[{j(rw)}]"))
        if ab:
            stop_ix = i + 1
            break
        nball += 1
    fv = dict(zip(psmodel.FIN_R4, [0x01E0, 0, 0, 0, 0, 0, 0, 0, cnt["alt"], 0, 0, 0, 0, cnt["intrq"], 0,
                                   cnt["valid"] & 0xFFFF, cnt["valid"] >> 16, 0x8000, 0x5C55]))
    fv.update(fin or {})
    L["fin"] = f"PF r4 fin n={len(fv)} w=[{j(fv.values())}]"
    tv = {"ab": stop[1] if stop else 0, "done": 15 if stop else 31, "nball": nball, "stop": stop_ix,
          "src": "true" if src else "false", "unst": 0, "tb": "true", "us": 12500000, "restored": "true"}
    if so:
        tv["so"] = "true"
    tv.update(tests or {})
    L["tests"] = "PF r4 tests " + " ".join(f"{a}={b}" for a, b in tv.items())
    L["end9"] = "PF s9 end Done ms=26500 tripped=false ncfg_low=true cdtrip=false full=1 restored=true"
    L["end"] = "PF r4 end restored=true"
    return "\n".join("[INFO ] " + v for k, v in L.items() if k not in drop)


class Run4(unittest.TestCase):
    def run_r4(self, text, strict=True):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--run4", "--log", path] + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_tables(self):
        tab = psmodel.parse_table_r4()
        self.assertEqual(tab["img"]["len"], 86999)
        self.assertEqual(tab["img"]["done_clk"], 695971)
        walk = tab["walk"]
        self.assertEqual([e["name"] for e in walk][:2], ["IORDY", "DATA0"])
        self.assertEqual([e["name"] for e in walk][-2:], ["INTRQ", "DMARQ"])
        self.assertEqual([e["f256"] for e in walk if e["name"] in ("INTRQ", "DMARQ", "IORDY")], ["A6", "B4", "D11"])
        self.assertEqual(sum(e["source"] for e in walk), 2)
        self.assertEqual(psmodel.rest_words_r4(walk), (0xFFFF, 0x00FC))
        self.assertEqual(len(tab["pre"]), 30)
        for a in tab["pre"]:
            self.assertIsNotNone(psmodel.pre_model_r4(a))

    def test_judge_matches_the_rust_order(self):
        j = psmodel.judge_r4
        self.assertEqual(j(0x01E1, 0x01E4, 16, 16, 0, 15), 0)
        self.assertEqual(j(0x01E1, 0x01F4, 16, 16, 0, 15), 20)
        self.assertEqual(j(0x51E0, 0x01E0, 0, 0, 0, 15), 19)
        self.assertEqual(j(0x01E1, 0x0164 | 0x400, 16, 16, 0, 15), 15)
        self.assertEqual(j(0x01E1, 0x01C4, 16, 16, 0, 15), 12)
        self.assertEqual(j(0x01E1, 0x01E8, 5, 5, 0, 15), 21)
        self.assertEqual(j(0x01E1, 0x01E4, 15, 15, 0, 15), 22)
        self.assertEqual(j(0x01E1, 0x01E4, 16, 14, 0, 15), 23)
        self.assertEqual(j(0x01E1, 0x01E4, 16, 16, 1, 15), 24)

    def test_perfect_walk_source_off(self):
        rc, out = self.run_r4(log_r4())
        self.assertEqual(rc, 0, out)
        self.assertNotIn("FAIL", out)
        self.assertIn("INFO sourcing groups (G1 INTRQ, G2 DMARQ): OFF", out)
        self.assertIn("PASS ball 0 IORDY (A6, G3): probe 0.25 us step (4 pulses of 0.25 us)", out)
        self.assertIn("PASS ball 0 IORDY (A6, G3): full step (16 pulses of 0.5 us)", out)
        self.assertIn("PASS ball 8 DATA7 (D16, G4): full step (16 reads)", out)
        self.assertIn("PASS tests: every walked ball passed: nball=22 of 22", out)
        self.assertNotIn("ball 22 INTRQ", out)

    def test_perfect_walk_source_on(self):
        rc, out = self.run_r4(log_r4(src=True))
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS ball 22 INTRQ (B4, G1): full step (16 pulses of 1 us)", out)
        self.assertIn("PASS ball 23 DMARQ (D11, G2): passed", out)
        self.assertIn("nball=24 of 24", out)

    def test_run_d_source_walk(self):
        # Run D (ps-run4-source): all 24 balls, INTRQ / DMARQ last. INTRQ
        # (rest 0) kept the driven high after the probe and was restored by
        # one 0.25 us LOW pulse; a DMACK fall after the DMARQ probe is a
        # visible reaction (WARN), not a stop.
        ok = [0x01E1, 0x01E4, 1, 1, 0]
        rs = lambda i: (0x11, ok + [0] * 5) if i == 22 else (0, [0] * 10)  # noqa: E731

        def dm(i, k, x):
            return x[:3] + [1] + x[4:] if i == 23 and k >= 3 else x
        rc, out = self.run_r4(log_r4(src=True, restore=rs, snap_over=dm), strict=False)
        self.assertIn("PASS ball 22 INTRQ (B4, G1): probe 0.25 us step (4 pulses of 0.25 us)", out)
        self.assertIn("PASS ball 22 INTRQ (B4, G1): restore after the probe 0.25 us step (kept the driven level; "
                      "one pulse of 0.25 us at the rest level)", out)
        self.assertIn("INFO balls that kept the driven level (no pull back to rest: restored): INTRQ", out)
        self.assertIn("WARN ball 23 DMARQ (D11, G2): probe 0.25 us step: the Dreamcast reacted", out)
        self.assertIn("DMACK +1", out)
        self.assertIn("PASS ball 23 DMARQ (D11, G2): passed", out)
        self.assertIn("nball=24 of 24", out)
        self.assertEqual(rc, 0)

    def test_run_d_srconly(self):
        # Run D second build: IORDY, INTRQ, DMARQ only; DATA[15:8] drift
        # (the first Run D stop: DATA10 low) is INFO, DATA[7:0] still judged.
        drift = lambda i, k, x: x[:8] + [x[8] & ~(1 << 10), x[9]] if (i, k) == (22, 5) else x  # noqa: E731
        rc, out = self.run_r4(log_r4(src=True, so=True, snap_over=drift))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("INFO Run D (ps-run4-srconly)", out)
        self.assertIn("PASS ball 0 IORDY (A6, G3): passed", out)
        self.assertIn("PASS ball 22 INTRQ (B4, G1): passed", out)
        self.assertIn("PASS ball 23 DMARQ (D11, G2): passed", out)
        self.assertNotIn("DATA0 (G10", out)
        self.assertIn("nball=3 of 3", out)
        self.assertIn("INFO DATA[15:8] in the snapshots (not judged in Run D): INTRQ s5 0xfb", out)
        # Without so the same drift is a FAIL (the Run B rule).
        rc, out = self.run_r4(log_r4(src=True, snap_over=drift))
        self.assertEqual(rc, 1)
        self.assertIn("not at rest: DATA10", out)
        # DATA[7:0] and INTRQ are still judged in Run D.
        for bit, lv, name in ((0, 8, "DATA0"), (0, 9, "INTRQ")):
            ov = lambda i, k, x, bit=bit, lv=lv: (  # noqa: E731
                x[:lv] + [x[lv] ^ 1 << bit] + x[lv + 1:] if (i, k) == (23, 5) else x)
            rc, out = self.run_r4(log_r4(src=True, so=True, snap_over=ov))
            self.assertEqual(rc, 1, name)
            self.assertIn(f"not at rest: {name}", out)
        # A DATA ball in a so=true log fails; G0 drift of the upper byte passes.
        rc, out = self.run_r4(log_r4(src=True, tests={"so": "true"}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ball 1 DATA0: not walked in this build: a DATA / audio ball ran in Run D", out)
        g0 = log_r4(src=True, so=True).replace("b=[30, 0, 0, 0, 0, 0, 0, 0, 65535,", "b=[30, 0, 0, 0, 0, 0, 0, 0, 52479,")
        self.assertIn("52479", g0)
        rc, out = self.run_r4(g0)
        self.assertEqual(rc, 0, out[-800:])

    def test_source_ball_in_an_off_build_fails(self):
        text = log_r4(src=True).replace("src=true", "src=false")
        rc, out = self.run_r4(text)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ball 22 INTRQ: not walked in this build", out)

    def test_fault_stops_the_walk(self):
        def so(i, k, st):
            return [st[0], st[1] | 0x10, st[2], st[3], st[4]] if (i, k) == (3, 1) else st
        text = log_r4(stop=(3, 20, 2), step_over=so, fin={"f_lo": 1 << 5, "f0": 0x8000 | 2 << 13 | 5 << 8 | 7})
        rc, out = self.run_r4(text)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ball 3 DATA2 (A14, G4): probe 0.25 us step (2 reads)", out)
        self.assertIn("ab=20 (FAULT latched)", out)
        self.assertIn("FAIL WALK STOPPED: DATA2 (ab=20 (FAULT latched))", out)
        self.assertIn("INFO ball 4 DATA3 (C12, G4): not walked: the walk stopped at DATA2", out)
        self.assertIn("FAIL final: no fault latched: DATA2", out)
        self.assertIn("INFO first fault: ball 5 DATA2 mode 2 ARM seq 7", out)
        rc, _ = self.run_r4(text, strict=False)
        self.assertEqual(rc, 0)

    def test_non_follow_and_mismatch_and_refusal(self):
        for so, ab, want in (
            (lambda i, k, st: st[:3] + [st[3] - 1, 0] if (i, k) == (0, 2) else st, 23, "pad did not follow"),
            (lambda i, k, st: st[:4] + [2] if (i, k) == (0, 2) else st, 24, "mismatching sample"),
            (lambda i, k, st: [0x51E0, 0x51E0, 0, 0, 0] if (i, k) == (0, 2) else st, 19, "ARM refused"),
        ):
            rc, out = self.run_r4(log_r4(stop=(0, ab, 3), step_over=so))
            self.assertEqual(rc, 1, out[-500:])
            self.assertIn(f"FAIL ball 0 IORDY (A6, G3): full step (16 pulses of 0.5 us)", out)
            self.assertIn(want, out)

    def test_not_at_rest_and_reaction(self):
        rc, out = self.run_r4(log_r4(snap_over=lambda i, k, x: x[:8] + [x[8] & ~(1 << 7), x[9]]
                                      if (i, k) == (5, 5) else x))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ball 5 DATA4 (F15, G4): snapshot 5 (rest levels, no DC_RSTn fall, no mismatch): "
                      "not at rest: DATA7", out)

    def test_restores(self):
        # Every DATA ball kept the driven level after both opposite steps
        # (Run B 2026-11-28) and was restored by one read.
        ok = [0x01E1, 0x01E4, 1, 1, 0]
        rc, out = self.run_r4(log_r4(restore=lambda i: (0x33, ok + ok) if 1 <= i <= 16 else (0, [0] * 10)))
        self.assertEqual(rc, 0, out[-800:])
        self.assertIn("PASS ball 1 DATA0 (G10, G4): restore after the probe 0.25 us step (kept the driven level; "
                      "one read at the rest level)", out)
        self.assertIn("PASS ball 16 DATA15 (G11, G5): restore after the full step", out)
        self.assertIn("INFO ball 0 IORDY (A6, G3): after the full step: back at rest by itself", out)
        self.assertIn("INFO balls that kept the driven level (no pull back to rest: restored): DATA0, DATA1,", out)
        # A refused restore (level mismatch) fails.
        rc, out = self.run_r4(log_r4(restore=lambda i: (0x01, [0x51E0, 0x51E0, 0, 0, 0] + [0] * 5) if i == 1
                                     else (0, [0] * 10)))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ball 1 DATA0 (G10, G4): restore after the probe 0.25 us step", out)
        self.assertIn("ARM refused", out)
        # Logs of the 2026-11-28 firmware (no rs / r) still parse.
        rc, out = self.run_r4(log_r4(old_b=True))
        self.assertEqual(rc, 0, out[-800:])
        self.assertIn("restores: not in this log", out)

    def test_init_pre_g0_faults(self):
        cases = [
            (dict(init={"held": "0x01c0"}), "FAIL status with R14 held = 0x01e0: 0x01c0"),
            (dict(init={"stage": "0x0000"}), "FAIL configuration words"),
            (dict(pre_word=lambda a, w: w ^ 1 if a == 0x33 else w), "FAIL pre-H16 words"),
            (dict(g0_alt=0), "FAIL G0: AltStatus polling"),
            (dict(h16=True), "FAIL status 0 (H16 stopped) before every pre read of 0x40..0xFF"),
            (dict(drop=("load",)), "FAIL load: no r4 load line"),
            (dict(drop=("end",)), "FAIL end: drive lines restored: no r4 end line"),
            (dict(fin={"rst": 1}), "FAIL final: no DC_RSTn fall"),
            (dict(tests={"restored": "false"}), "FAIL tests: drive lines restored"),
        ]
        for kw, want in cases:
            rc, out = self.run_r4(log_r4(**kw))
            self.assertEqual(rc, 1, (kw, out[-800:]))
            self.assertIn(want, out, kw)


def log_r5(react=None, stop=None, st_over=None, lv_over=None, ready=None, cps=None, end_cp=None, drop=(), tests=None,
           d7_over=None, fin=None, snap_over=None, rk_over=None, fr_over=None, dwell=None, end_fr=0xFF00,
           end_rn=0, stop_react=None):
    """A synthetic Run-C log (the run-5e table: walk0 x8, bsy x2, walk1 DATA7,
    ready (gated), walk1 DATA6 5 4 2 1 0, walk1 DATA3 = DRQ last).
    react(i) -> (rdo, wr) added in step i's passive window; stop=(i, ab):
    the run stops in step i (no restore / passive snapshots;
    stop_react=(rdo, wr) adds the firmware's post-stop snapshot with those
    deltas); st_over(i, st) / lv_over(i, lv0): the step words / the DATA
    word right after step i; snap_over(i, snaps) -> snaps; ready: force the
    ready step on / off (default: psload's gate); cps(i) -> the step's 9
    capture words; end_cp: the exit capture; d7_over / fin / tests: field
    overrides; drop: line keys ("r5 cfg", "r4 end", ...)."""
    tab5 = psmodel.parse_table_r5()
    steps, rix = tab5["steps"], tab5["ready_ix"]
    keep = ("s9 hdr", "r4 cfg", "s11 bus", "s9 a=", "s9 gate", "r4 load", "r4 pre", "r4 init", "r4 g0")
    head = [ln for ln in log_r4().splitlines() if any(f"PF {k}" in ln for k in keep)]
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    L = list(head)
    L.append(f"[INFO ] PF r5 cfg nsteps={len(steps)} run_ms=11246 max_lows=7 slack=1 ready_ix={rix} bsy_ix=9 hyp=7")
    cnt = {"alt": 30, "rdo": 0, "wr": 0, "valid": 0}

    def snap(lv0=0xFFFF):
        return [cnt["alt"], cnt["rdo"], cnt["wr"], 0, 0, 0, 0, cnt["valid"] & 0xFFFF, lv0, 0xFEFC]

    react_f = [False] * len(steps)
    ran = [False] * len(steps)
    stopped = None
    rd = False
    done = 15
    for i, p in enumerate(steps):
        if i == rix:
            allowed = psmodel.ready_allowed_r5(react_f, ran, rix)
            rd = allowed if ready is None else ready
            if not rd:
                continue
        ran[i] = True
        n = p["n"] + 1
        s0 = snap()
        cnt["alt"] += n
        cnt["valid"] += 4 * n
        st = [0x01E1, 0x01E4, n, n, 0, n]
        if st_over:
            st = st_over(i, st)
        lv0 = psmodel.pat_lv0_r5(p)
        if lv_over:
            lv0 = lv_over(i, lv0)
        sn = [s0, snap(lv0)]
        ab = 0
        lows = p["mask"] & ~p["pat"] & 0xFF
        rn = rc = 0
        if stop and stop[0] == i:
            ab = stop[1]
            if stop_react:
                cnt["rdo"] += stop_react[0]
                cnt["wr"] += stop_react[1]
                sn.append(snap(0))
        else:
            rn, rc = lows, bin(lows).count("1")
            cnt["alt"] += rc
            sn.append(snap())
            cnt["alt"] += 6
            rdo, wr = react(i) if react else (0, 0)
            cnt["rdo"] += rdo
            cnt["wr"] += wr
            sn.append(snap())
        if snap_over:
            sn = snap_over(i, sn)
        re_ = bool(sn[-1][1] != sn[0][1] or sn[-1][2] != sn[0][2])
        react_f[i] = re_
        cp = cps(i) if cps else [0x8000] + [0] * 8
        L.append(f"[INFO ] PF r5 s i={i} kind={p['kind']} j={p['j']} mask=0x{p['mask']:02x} pat=0x{p['pat']:02x} "
                 f"ab={ab} st=[{j(st)}] s=[{j(sum(sn, []))}] rn=0x{rn:04x} "
                 f"rk=0x{rk_over(i, rn) if rk_over else rn:04x} rc={rc} "
                 f"rl=[0, 0, 0, 0, 0, 0] re={'true' if re_ else 'false'} "
                 f"fr=0x{0xFF00 if psmodel.lows_r5(p) >= 2 and not (fr_over and fr_over(i)) else 0:04x} cp=[{j(cp)}]")
        if ab:
            stopped = i
            break
        if i == max(k for k, q in enumerate(steps) if q["kind"] == p["kind"]):
            done |= {0: 16, 1: 32, 2: 64, 3: 128}[p["kind"]]
    code, jj = psmodel.d7_decide_r5(steps, react_f, ran)
    dv = {"code": code, "j": jj, "re": f"0x{sum(x << k for k, x in enumerate(react_f)):05x}",
          "ran": f"0x{sum(x << k for k, x in enumerate(ran)):05x}", "ready": "true" if rd else "false"}
    dv.update(d7_over or {})
    L.append("[INFO ] PF r5 d7 " + " ".join(f"{a}={b}" for a, b in dv.items()))
    low = 0xFFFF if stopped is None else 0x0000
    dw = dwell if dwell is not None else sum(([cnt["alt"], low] for _ in range(6)), [])
    ec = end_cp if end_cp is not None else [0x8000] + [0] * 8
    L.append(f"[INFO ] PF r5 end fr=0x{end_fr if stopped is None else 0:04x} rn=0x{end_rn:04x} rl=[0, 0, 0, 0, 0, 0] "
             f"dn={len(dw) // 2} dw=[{j(dw)}] cp=[{j(ec)}]")
    fv = dict(zip(psmodel.FIN_R4, [0x01E0, 0, 0, 0, 0, 0, 0, 0, cnt["alt"], cnt["rdo"], cnt["wr"], 0, 0, 0, 0,
                                   cnt["valid"] & 0xFFFF, cnt["valid"] >> 16, 0x8000, 0x5C55]))
    fv.update(fin or {})
    L.append(f"[INFO ] PF r4 fin n={len(fv)} w=[{j(fv.values())}]")
    nrun = sum(ran)
    tv = {"ab": stop[1] if stop else 0, "done": done, "nstep": (stopped + 1) if stopped is not None else len(steps),
          "stop": (stopped + 1) if stopped is not None else 0, "d7": dv["code"], "ready": "true" if rd else "false",
          "unst": 0, "tb": "true", "us": 6000000 + nrun, "restored": "true"}
    tv.update(tests or {})
    L.append("[INFO ] PF r5 tests " + " ".join(f"{a}={b}" for a, b in tv.items()))
    L.append("[INFO ] PF s9 end Done ms=20000 tripped=false ncfg_low=true cdtrip=false full=1 restored=true")
    L.append("[INFO ] PF r4 end restored=true")
    return "\n".join(x for x in L if not any(f"PF {d}" in x for d in drop))


# The captures of run 5e as expected: the PACKET command, then the packet words.
CAP_CMD = [0x8000 | 1 << 10, 0x6F, 0x00A0] + [0] * 6
CAP_PKT = [0x8000 | 4 << 10, 0x61, 0x0070, 0x61, 0x0000, 0x61, 0x0000, 0x61, 0x0000]


class Run5(unittest.TestCase):
    def run_r5(self, text, strict=True):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--run5", "--log", path] + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_table(self):
        t5 = psmodel.parse_table_r5()
        st = t5["steps"]
        self.assertEqual(len(st), 19)
        self.assertEqual([p["kind"] for p in st], [0] * 8 + [1] * 2 + [2, 3] + [2] * 7)
        self.assertEqual([p["j"] for p in st if p["kind"] == 2], [7, 6, 5, 4, 2, 1, 0, 3])
        self.assertEqual(t5["ready_ix"], 11)
        self.assertEqual(max(psmodel.lows_r5(p) for p in st), 7)
        self.assertEqual(psmodel.pat_lv0_r5(st[11]), 0xFF50)
        self.assertEqual(psmodel.status_name(0x50), "0x50 (DRDY|DSC)")
        self.assertEqual(psmodel.cap_text(0x6F, 0xA0), "WR CS0 A=7 COMMAND = 0x00a0")
        self.assertEqual(psmodel.cap_text(0x61, 0x70), "WR CS0 A=0 DATA = 0x0070")

    def test_d7_rule_matches_rust(self):
        steps = psmodel.parse_table_r5()["steps"]
        d = lambda r, ran=None: psmodel.d7_decide_r5(steps, [i in r for i in range(19)], ran or [True] * 19)  # noqa
        self.assertEqual(d(set()), (1, 8))
        self.assertEqual(d({11, 18}), (0, 7))
        self.assertEqual(d({12}), (0, 7))
        self.assertEqual(d({8}), (1, 8))
        self.assertEqual(d({10}), (2, 8))
        self.assertEqual(d({3}), (0, 3))
        self.assertEqual(d({3, 5}), (2, 8))
        self.assertEqual(d({12}, [i != 10 for i in range(19)]), (1, 8))
        ra = psmodel.ready_allowed_r5
        self.assertTrue(ra([False] * 19, [True] * 19, 11))
        self.assertTrue(ra([i == 12 for i in range(19)], [True] * 19, 11))
        self.assertFalse(ra([i == 10 for i in range(19)], [True] * 19, 11))

    def test_quiet_bios(self):
        rc, out = self.run_r5(log_r5())
        self.assertEqual(rc, 0, out[-1500:])
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS step 9 bsy (bus reads 0x80 (BSY), 7 low): engine (4 window(s))", out)
        self.assertIn("PASS step 11 ready (bus reads 0x50 (DRDY|DSC), 6 low): passed", out)
        self.assertIn("PASS ready step ran iff nothing reacted before it: ready=True allowed=True", out)
        self.assertIn("INFO D7 (BSY) ball: none", out)

    def test_expected_packet_run(self):
        # ready (0x50): the PACKET command write; DRQ (step 18): 6 words,
        # then the BIOS goes quiet (no AltStatus read): ab 28, a result.
        react = lambda i: (0, 1) if i == 11 else (0, 0)  # noqa: E731
        cps = lambda i: CAP_CMD if i == 11 else [0x8000] + [0] * 8  # noqa: E731
        st = lambda i, s: [0x01E1, 0x01E1, 1, 1, 0, 1] if i == 18 else s  # noqa: E731
        rc, out = self.run_r5(log_r5(react=react, cps=cps, stop=(18, 28), stop_react=(0, 6), st_over=st,
                                     end_cp=CAP_PKT))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("WARN captured bus cycles in step 11 ready (1): WR CS0 A=7 COMMAND = 0x00a0", out)
        self.assertIn("WARN captured bus cycles after the last step (exit) (4, more not recorded): WR CS0 A=0 DATA = "
                      "0x0070; WR CS0 A=0 DATA = 0x0000", out)
        self.assertIn("WARN step 18 walk1 DATA3 (bus reads 0x08 (DRQ), 7 low): the run ended after a BIOS reaction", out)
        self.assertIn("INFO D7 (BSY) ball: DATA7 (D16): the v5.5 DATA7, as hypothesised", out)
        self.assertIn("WARN end dwell (after a stop): DATA[7:0] not at 1", out)
        self.assertNotIn("RUN STOPPED", out)

    def test_ready_skipped_after_an_early_reaction(self):
        react = lambda i: (1, 0) if i == 10 else (0, 0)  # noqa: E731
        rc, out = self.run_r5(log_r5(react=react))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("PASS ready step ran iff nothing reacted before it: ready=False allowed=False", out)
        self.assertIn("PASS step 18 walk1 DATA3 (bus reads 0x08 (DRQ), 7 low): passed", out)
        self.assertIn("INFO D7 (BSY) ball: inconsistent", out)

    def test_ready_without_permission_fails(self):
        react = lambda i: (1, 0) if i == 10 else (0, 0)  # noqa: E731
        rc, out = self.run_r5(log_r5(react=react, ready=True))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL ready step ran iff nothing reacted before it: ready=True allowed=False", out)

    def test_fault_stops(self):
        so = lambda i, st: [st[0], st[1] | 0x10] + st[2:] if i == 9 else st  # noqa: E731
        rc, out = self.run_r5(log_r5(stop=(9, 20), st_over=so, fin={"f_lo": 1 << 10, "f0": 0x8000 | 3 << 13 | 10 << 8}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL step 9 bsy (bus reads 0x80 (BSY), 7 low): engine (4 window(s))", out)
        self.assertIn("FAIL RUN STOPPED: bsy (ab=20 (FAULT latched))", out)
        self.assertIn("INFO step 10 walk1 DATA7 (bus reads 0x80 (BSY), 7 low): not run: the run stopped at bsy", out)
        self.assertIn("FAIL final: no fault latched: DATA7", out)

    def test_pattern_and_window_failures(self):
        rc, out = self.run_r5(log_r5(stop=(4, 29), lv_over=lambda i, lv: lv | 0x10 if i == 4 else lv))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL step 4 walk0 DATA4 (bus reads 0xef (BSY|DRDY|DF|DRQ|CORR|IDX|ERR), 1 low): DATA[7:0] held",
                      out)
        rc, out = self.run_r5(log_r5(stop=(12, 27), st_over=lambda i, st: st[:5] + [st[2] + 3] if i == 12 else st))
        self.assertEqual(rc, 1)
        self.assertIn("ab=27 (AltStatus reads != windows", out)

    def test_window_slack_is_one(self):
        rc, out = self.run_r5(log_r5(st_over=lambda i, st: st[:5] + [st[2] + 1] if i == 12 else st))
        self.assertEqual(rc, 0, out[-1500:])
        rc, out = self.run_r5(log_r5(stop=(12, 27), st_over=lambda i, st: st[:5] + [st[2] + 2] if i == 12 else st))
        self.assertEqual(rc, 1)

    def test_walk0_write_stops_before_multi_low(self):
        def so(i, sn):
            if i == 3:
                sn[1] = list(sn[1])
                sn[1][2] += 1
            return sn
        rc, out = self.run_r5(log_r5(stop=(3, 33), snap_over=so, lv_over=lambda i, lv: 0xFF00 if i == 3 else lv))
        self.assertEqual(rc, 1)
        self.assertIn("(Holly wrote: not checked)", out)
        self.assertIn("FAIL RUN STOPPED: walk0 DATA3 (ab=33 (a walk0 step saw a Dreamcast write", out)

    def test_restore_skipped_after_a_holly_write(self):
        react = lambda i: (1, 2) if i == 11 else (0, 0)  # noqa: E731
        rk = lambda i, rn: rn & ~1 if i == 11 else rn  # noqa: E731
        rc, out = self.run_r5(log_r5(react=react, rk_over=rk))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("INFO step 11 ready (bus reads 0x50 (DRDY|DSC), 6 low): back at 1 without a restore: DATA0 "
                      "(after a Holly write)", out)
        rk2 = lambda i, rn: rn & ~2 if i == 12 else rn  # noqa: E731
        rc, out = self.run_r5(log_r5(rk_over=rk2))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL step 12 walk1 DATA6 (bus reads 0x40 (DRDY), 7 low): restores", out)

    def test_level_stop_after_ready_writes_is_a_reaction(self):
        def so(i, sn):
            if i == 11:
                sn = sn + [list(sn[1])]
                sn[2][2] += 2
            return sn
        rc, out = self.run_r5(log_r5(stop=(11, 16), snap_over=so))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("WARN step 11 ready (bus reads 0x50 (DRDY|DSC), 6 low): the run ended after a BIOS reaction: "
                      "ab=16", out)
        self.assertNotIn("RUN STOPPED", out)

    def test_upper_byte_drift(self):
        rk = lambda i, rn: rn | 0x3300 if i == 9 else rn  # noqa: E731
        text = log_r5(lv_over=lambda i, lv: 0xCC80 if i == 9 else lv, rk_over=rk)
        lines = [ln.replace("rn=0x007f", "rn=0x337f") if "PF r5 s i=9 " in ln else ln for ln in text.splitlines()]
        rc, out = self.run_r5("\n".join(lines))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("INFO step 9 bsy (bus reads 0x80 (BSY), 7 low): DATA[15:8] (not driven) drifted: 0xcc: DATA8 "
                      "DATA9 DATA12 DATA13 low; restored", out)
        rc, out = self.run_r5(log_r5(stop=(2, 34), lv_over=lambda i, lv: 0xFEFB if i == 2 else lv))
        self.assertEqual(rc, 1)
        self.assertIn("ab=34 (DATA[15:8] changed in a 1-low walk0 step", out)
        rc, out = self.run_r5(log_r5(fr_over=lambda i: i == 12))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL step 12 walk1 DATA6 (bus reads 0x40 (DRDY), 7 low): DATA8..15 driven to 1", out)

    def test_upper_byte_drifts_by_itself(self):
        def so(i, sn):
            if i == 9:
                sn[3] = list(sn[3])
                sn[3][8] = 0xEEFF
            return sn
        dw = [300, 0xFFFF, 306, 0xFFFF, 312, 0xEFFF, 318, 0xEEFF, 324, 0xEEFF, 330, 0xCCFF]
        rc, out = self.run_r5(log_r5(snap_over=so, dwell=dw, end_rn=0x1100))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("INFO step 9 bsy (bus reads 0x80 (BSY), 7 low): DATA[15:8] drifted (not judged): snapshot 3", out)
        self.assertIn("PASS end: DATA8..15 driven back to 1: fr=0xff00, found low: 0xee: DATA8 DATA12 low", out)
        self.assertIn("INFO end dwell: DATA[15:8] drift with DATA[7:0] at rest: first low at 200 ms", out)
        rc, out = self.run_r5(log_r5(dwell=[300, 0xFFFE, 306, 0xFFFF]))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL end dwell: DATA[7:0] at 1", out)

    def test_window_stop_after_a_reaction_is_bios_ended(self):
        # Run 5e: ready (0x50) -> the PACKET write, then the BIOS polled
        # faster (3 AltStatus reads around 1 window): ab 27 is a result.
        def so(i, sn):
            if i == 11:
                sn = [list(x) for x in sn]
                sn[1][2] += 1
                sn[1][8] = 0x00A0
                sn = sn + [list(sn[1])]
            return sn
        st = lambda i, s: [0x01E1, 0x01E4, 1, 1, 0, 3] if i == 11 else s  # noqa: E731
        cps = lambda i: CAP_CMD if i == 11 else [0x8000] + [0] * 8  # noqa: E731
        rc, out = self.run_r5(log_r5(stop=(11, 27), st_over=st, snap_over=so, cps=cps, end_cp=CAP_CMD))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("WARN step 11 ready (bus reads 0x50 (DRDY|DSC), 6 low): the run ended after a BIOS reaction: "
                      "ab=27", out)
        self.assertIn("WARN captured bus cycles in step 11 ready (1): WR CS0 A=7 COMMAND = 0x00a0", out)
        self.assertNotIn("RUN STOPPED", out)
        self.assertIn("PASS tests: no abort (or ended by a BIOS reaction): ab=27", out)
        # The same ab 27 without any reaction stays a failure.
        rc, out = self.run_r5(log_r5(stop=(11, 27), st_over=st))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL RUN STOPPED: ready (ab=27", out)

    def test_missing_lines(self):
        for drop, want in ((("r5 cfg",), "FAIL r5 cfg"), (("r5 d7",), "FAIL D7 decision: no r5 d7 line"),
                           (("r5 tests",), "FAIL tests: no r5 tests line"), (("r4 end",), "FAIL end:"),
                           (("r5 end",), "FAIL end refresh + dwell: no r5 end line")):
            rc, out = self.run_r5(log_r5(drop=drop))
            self.assertEqual(rc, 1, drop)
            self.assertIn(want, out, drop)


# ---- Run E (ps-run6): E-pre and E0a ---------------------------------------------------

# A plausible first packet (REQ_MODE-like words; any 6 words do).
PKT_R6 = [0x0011, 0x0000, 0x000A, 0x0000, 0x0000, 0x0000]


def log_r6(epre=None, wt_over=None, refs=None, ref_over=None, cmds="packet", caps=None, end=None, fin=None,
           tests=None, drop=(), stop_epre=None, evd=None):
    """A synthetic Run-E log: E-pre passes, group 4 refreshed every 500 ms,
    the BIOS writes PACKET (0xA0) and its 6 words at 40 ms, BSY left on
    DATA[7:0] at the end. epre / end / fin / tests: field overrides (fin by
    address); wt_over(words) -> words; refs: the number of records;
    ref_over(k, rec) -> rec; cmds: "packet", "none", or a list of command
    dicts; caps: [(meta, data)] the 4 capture slots (default: the COMMAND
    write and three packet words); stop_epre: an abort code in E-pre (no
    E0a lines)."""
    keep = ("s9 hdr", "r4 cfg", "s11 bus", "s9 a=", "s9 gate", "r4 load", "r4 pre", "r4 init", "r4 g0")
    head = [ln for ln in log_r4().splitlines() if any(f"PF {k}" in ln for k in keep)]
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    L = list(head)
    L.append("[INFO ] PF r6 cfg stage=0 run_ms=11801 ref_ms=500 ref_max=1500 e0a_ms=8000 obs_ms=2000 nwt=35 "
             "secnr=0x1407 grp=0x0010")
    ev = {"ok": "true", "st": "0x03e0", "hw": "0x8000", "hw1": "0x8001", "id1": "0xc0de", "s1": "[128, 80]",
          "rdy_ms": 176, "a": "[40, 58]", "c": "[0, 4608]", "bus": "[7, 65276, 32768]", "nwt": 35,
          "hwwt": "0x8000", "irq": "[1, 0, 0]", "hwirq": "0x8000", "secnr": "0x1407", "err": "0x0000",
          "ctr": "[992, 0, 0, 0, 0, 0, 0, 32769, 65276]"}
    if stop_epre:
        ev["ok"] = "false"
    ev.update(epre or {})
    L.append("[INFO ] PF r6 epre " + " ".join(f"{a}={b}" for a, b in ev.items()))
    wt = list(psmodel.WTEST_R6)
    if wt_over:
        wt = wt_over(wt)
    L.append(f"[INFO ] PF r6 wt w=[{j(wt)}]")
    evv = {"rdy0_ms": 176, "s1": "0x0050", "st": 2, "w": "[0, 0, 0, 0, 0, 0]",
           "e": "[1000, 32768, 4608, 0, 0, 4600]", "nk": 16000, "k": "[0, 0, 0, 0]"}
    evv.update(evd or {})
    L.append("[INFO ] PF r6 ev " + " ".join(f"{a}={b}" for a, b in evv.items()))
    done = 15 | 16 | 32 | 128
    ncmd = 0
    if not stop_epre:
        if cmds == "packet":
            cmds = [{"t": 1240, "tok": 0x8100, "tries": 1, "w": [0x00A0, 0x0001, 0x0007, 0x0000, 0x0000], "lvl": 6,
                     "pk": PKT_R6, "pu": 0, "lend": 0, "s1": 0x00D0}]
        elif cmds == "none":
            cmds = []
        nref = refs if refs is not None else 21
        valid = 100
        for k in range(nref):
            alt = 2 + 30 * k
            rec = {"t": 1200 + 500 * k, "st": 0x03E0, "alt": alt, "rdo": 0, "wr": 7 if cmds else 0, "dmack": 0,
                   "rst": 0, "intrq": 0, "vlo": (valid + 60 * k) & 0xFFFF, "vhi": 0, "lv2": 0x8010 | (4 << 10),
                   "hw": 0x8102, "s1": 0x00D0, "c24": 0, "c26": 0, "lv1": 0xFEFC}
            if k == 0:
                rec.update({"wr": 0, "lv2": 0x8010, "hw": 0x8000, "s1": 0x50})
            if ref_over:
                rec = ref_over(k, rec)
            L.append(f"[INFO ] PF r6 ref k={k} w=[{j(rec[f] for f in psmodel.REF_W_R6)}]")
        for k, c in enumerate(cmds):
            L.append(f"[INFO ] PF r6 cmd k={k} t={c['t']} tok=0x{c['tok']:04x} tries={c['tries']} w=[{j(c['w'])}] "
                     f"lvl={c['lvl']} pk=[{j(c['pk'])}] pu=0x{c['pu']:02x} lend={c['lend']} s1=0x{c['s1']:04x}")
        ncmd = len(cmds)
        if ncmd:
            done |= 64
    else:
        nref = 0
        done = 15
    endv = {"endb": 2 if not stop_epre else 0, "alt": 2, "srst": 0, "secnr": "0x0000", "core": "[33026, 208, 0, 0]"}
    endv.update(end or {})
    L.append("[INFO ] PF r6 end " + " ".join(f"{a}={b}" for a, b in endv.items()))
    if caps is None:
        caps = [(0x6F, 0x00A0)] + [(0x61, w) for w in PKT_R6[:3]] if ncmd else []
    fv = {a: 0 for a in psmodel.FIN6_R6}
    fv.update({0x02: 0x09C0, 0x00: 0x5C55, 0x12: 2 + 30 * nref, 0x14: 7 if ncmd else 0,
               0x10: 100 + 60 * nref, 0x18: 0xFF80, 0x19: 0xFEFC, 0x1A: 0x8000 | len(caps) << 10})
    for i, (m, d) in enumerate(caps):
        fv[0x20 + 2 * i], fv[0x21 + 2 * i] = m, d
    fv.update(fin or {})
    L.append(f"[INFO ] PF r6 fin n={len(fv)} w=[{j(fv[a] for a in psmodel.FIN6_R6)}]")
    tv = {"ab": stop_epre or 0, "done": done, "stage": 0, "ncmd": ncmd, "nref": nref, "werr": 0, "wslot": 0,
          "wval": "0x0000", "wseen": "0x0000", "mode": 0, "unst": 0, "tb": "true", "us": 11500000,
          "restored": "true"}
    tv.update(tests or {})
    L.append("[INFO ] PF r6 tests " + " ".join(f"{a}={b}" for a, b in tv.items()))
    L.append("[INFO ] PF s9 end Done ms=20000 tripped=false ncfg_low=true cdtrip=false full=1 restored=true")
    L.append("[INFO ] PF r4 end restored=true")
    return "\n".join(x for x in L if not any(f"PF {d}" in x for d in drop))


class Run6(unittest.TestCase):
    def run_r6(self, text, strict=True):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--run6", "--log", path] + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_table(self):
        t6 = psmodel.parse_table_r6()
        self.assertEqual((t6["ref_ms"], t6["ref_max"], t6["e0a_ms"], t6["obs_ms"], t6["nwt"]), (500, 1500, 12000, 11500, 35))
        self.assertEqual(len(psmodel.WTEST_R6), 35)
        self.assertEqual(len(psmodel.FIN6_R6), 34)
        self.assertEqual(psmodel.ST_RUN_R6, 0x03E0)
        self.assertEqual(psmodel.bus_from_g1_r6(0xFEFC, 0x8000), 0x07)
        self.assertEqual(psmodel.pkt_bytes([0x0011, 0x0A00]), [0x11, 0x00, 0x00, 0x0A])
        self.assertEqual(psmodel.opcode_name(0x11), "0x11 REQ_MODE")

    def test_perfect_run(self):
        rc, out = self.run_r6(log_r6())
        self.assertEqual(rc, 0, out[-2500:])
        self.assertNotIn("FAIL", out)
        self.assertNotIn("WARN", out)
        self.assertIn("PASS E-pre: slot-4 write test (35 words written, each read back)", out)
        self.assertIn("PASS E-pre: the core counts Holly's AltStatus reads as g1gate does", out)
        self.assertIn("PASS command 0 (0xa0 at 1240 ms, CMD_SEQ 1): CMD_SEQ = E-pre + 1", out)
        self.assertIn("opcode 0x11 REQ_MODE; bytes 11 00 00 00 0a 00 00 00 00 00 00 00", out)
        self.assertIn("PASS capture: the DATA (CS0 A=0) writes = the FIFO words", out)
        self.assertIn("PASS capture: the COMMAND write = the core's command register", out)
        self.assertIn("PASS end: BSY (0x80) left on DATA[7:0]", out)
        self.assertIn("summary:", out)
        self.assertIn("E-pre passed, packet 0x11 REQ_MODE", out)

    def test_variant(self):
        t6 = psmodel.parse_table_r6()
        self.assertEqual((t6["obs_short_ms"], t6["var_obs_mask"], t6["var_obs_short"], t6["var_addr"]),
                         (2000, 3, 1, 0x400E1298))
        self.assertTrue(psmodel.variant_ok_r6(t6, 0) and psmodel.variant_ok_r6(t6, 1))
        for v in (2, 3, 4, 0x80000000, 0x4F474650):
            self.assertFalse(psmodel.variant_ok_r6(t6, v), hex(v))
        self.assertEqual((psmodel.obs_ms_r6(t6, 0), psmodel.obs_ms_r6(t6, 1)), (11500, 2000))
        old = "e0a_ms=8000 obs_ms=2000 nwt=35 secnr=0x1407 grp=0x0010"

        def with_var(v, obs, e0a=12000, pf=True):
            text = log_r6().replace(old, f"e0a_ms={e0a} obs_ms={obs} nwt=35 secnr=0x1407 grp=0x0010 var=0x{v:08x}")
            return (f"[INFO ] PF var=0x{v:08x}\n" if pf else "") + text
        # No var field (an older firmware): INFO only, the run passes.
        rc, out = self.run_r6(log_r6())
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("INFO r6 variant: no var field", out)
        rc, out = self.run_r6(with_var(0, 11500))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("PASS r6 variant 0x00000000 (E0a/E0b observe 11500 ms, default)", out)
        self.assertIn("This run: variant 0x00000000", out)
        rc, out = self.run_r6(with_var(1, 2000))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("PASS r6 variant 0x00000001 (E0a/E0b observe 2000 ms)", out)
        for text in (with_var(1, 11500), with_var(0, 2000), with_var(0, 11500, e0a=8000), with_var(2, 11500),
                     with_var(1, 2000).replace("PF var=0x00000001", "PF var=0x00000000")):
            rc, out = self.run_r6(text)
            self.assertEqual(rc, 1, out[-2500:])
            self.assertIn("FAIL r6 variant", out)

    def test_fault_in_a_refresh(self):
        def ro(k, r):
            if k == 5:
                r["st"] |= 0x10
            return r
        rc, out = self.run_r6(log_r6(refs=6, ref_over=ro, fin={0x03: 1 << 3, 0x05: 0x8000 | 3 << 8},
                                     tests={"ab": 41}, end={"endb": 0}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: every refresh healthy", out)
        self.assertIn("FAIL final: no fault latched", out)
        self.assertIn("FAIL tests: no abort: ab=41 (fault / mismatching sample)", out)

    def test_refresh_late_and_wrong_group(self):
        def ro(k, r):
            if k >= 3:
                r["t"] += 1100
            if k == 4:
                r["lv2"] |= 1 << 1
            return r
        rc, out = self.run_r6(log_r6(refs=6, ref_over=ro, tests={"ab": 44}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: refresh intervals <= 1500 ms: max 1600 ms", out)
        self.assertIn("FAIL E0a: grp_en = group 4 only after every refresh: #4", out)

    def test_capture_fifo_mismatch(self):
        caps = [(0x6F, 0x00A0), (0x61, PKT_R6[0]), (0x61, 0x1234), (0x61, PKT_R6[2])]
        rc, out = self.run_r6(log_r6(caps=caps))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL capture: the DATA (CS0 A=0) writes = the FIFO words", out)
        rc, out = self.run_r6(log_r6(caps=[(0x6F, 0x00A1)]))
        self.assertIn("FAIL capture: the COMMAND write = the core's command register", out)

    def test_intrq_rise_and_other_traffic(self):
        def ro(k, r):
            if k == 2:
                r["intrq"] = 1
            return r
        rc, out = self.run_r6(log_r6(refs=3, ref_over=ro, fin={0x17: 1}, tests={"ab": 31}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: every refresh healthy", out)
        self.assertIn("FAIL final: no DC_RSTn fall, no DMACK, no INTRQ rise, no mismatch", out)

    def test_no_packet_is_a_warning(self):
        rc, out = self.run_r6(log_r6(cmds="none"))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("WARN E0a: no command from the BIOS", out)
        self.assertIn("WARN tests: E0a ran to its end without a command", out)
        self.assertIn("packet none", out)

    def test_packet_faults(self):
        c = {"t": 40, "tok": 0x8100, "tries": 1, "w": [0x00A0, 1, 7, 0, 0], "lvl": 4, "pk": [], "pu": 0, "lend": 4,
             "s1": 0x0058}
        rc, out = self.run_r6(log_r6(cmds=[c], caps=[(0x6F, 0xA0)], tests={"ab": 50}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL command 0 (0xa0 at 40 ms, CMD_SEQ 1): PACKET, 6 words in the FIFO", out)
        self.assertIn("FAIL command 0 (0xa0 at 40 ms, CMD_SEQ 1): BSY up, DRQ down", out)
        # Another command first: recorded, not answered.
        c2 = {"t": 40, "tok": 0x8100, "tries": 1, "w": [0x00EF, 1, 7, 0, 0], "lvl": 0, "pk": [], "pu": 0, "lend": 0,
              "s1": 0x0080}
        rc, out = self.run_r6(log_r6(cmds=[c2], caps=[(0x6F, 0xEF)]))
        self.assertIn("WARN command 0 (0xef at 40 ms, CMD_SEQ 1): not PACKET", out)

    def test_epre_failures(self):
        def bad(w):
            w = list(w)
            w[7] ^= 0x0100
            return w
        rc, out = self.run_r6(log_r6(epre={"nwt": 6}, wt_over=lambda w: bad(w)[:6], stop_epre=46))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E-pre: slot-4 write test (35 words written, each read back): 6 written", out)
        self.assertIn("FAIL E-pre passed: ab=46", out)
        self.assertNotIn("E0a: every refresh", out)
        rc, out = self.run_r6(log_r6(epre={"c": "[0, 3072]"}))
        self.assertIn("FAIL E-pre: the core counts Holly's AltStatus reads as g1gate does (+-2, nothing driven): "
                      "g1gate 0x12 +18, core slot 24 high byte +12", out)
        rc, out = self.run_r6(log_r6(epre={"irq": "[1, 65535, 0]"}))
        self.assertIn("FAIL E-pre: MCU_IRQn high, low on COMMAND_PEND", out)
        rc, out = self.run_r6(log_r6(epre={"bus": "[15, 65276, 32768]"}))
        self.assertIn("WARN E-pre: core slot 17 (bus state)", out)
        rc, out = self.run_r6(log_r6(tests={"werr": 2, "wslot": 4, "wval": "0xffff", "wseen": "0xfeff", "ab": 45}))
        self.assertIn("FAIL tests: write path: a released D line low (FPGA driving MCU_DATA?): slot 4 value 0xffff "
                      "read 0xfeff", out)

    def test_repeat_and_stop_polling(self):
        c = {"t": 40, "tok": 0x8100, "tries": 1, "w": [0x00A0, 1, 7, 0, 0], "lvl": 6, "pk": PKT_R6, "pu": 0,
             "lend": 0, "s1": 0x00D0}
        c2 = dict(c, t=1500, tok=0x8200)

        def ro(k, r):
            if k >= 19:
                r["alt"] = 2 + 30 * 18
            return r
        rc, out = self.run_r6(log_r6(cmds=[c, c2], ref_over=ro, end={"endb": 1}))
        self.assertIn("WARN E0a: the BIOS repeated the same packet: 1460 ms later", out)
        self.assertIn("WARN E0a: the BIOS stopped polling AltStatus", out)
        self.assertIn("INFO end: BSY on DATA[7:0]: skipped", out)

    def test_dmackn_low(self):
        def ro(k, r):
            if k == 4:
                r["lv1"] &= 0x7FFF
            return r
        rc, out = self.run_r6(log_r6(refs=5, ref_over=ro, tests={"ab": 43}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: every refresh healthy (status 0x03e0, no DC_RSTn fall, no DMACK fall, DMACKn high, "
                      "no INTRQ rise): #4", out)
        self.assertIn("FAIL tests: no abort: ab=43", out)
        rc, out = self.run_r6(log_r6(epre={"bus": "[7, 32508, 32768]"}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E-pre: DMACKn (0x19 bit 15) high at the window start and end", out)
        rc, out = self.run_r6(log_r6(epre={"ctr": "[992, 0, 0, 0, 0, 0, 0, 32769, 32508]"}))
        self.assertIn("FAIL E-pre: DMACKn (0x19 bit 15) high at the window start and end", out)
        rc, out = self.run_r6(log_r6())
        self.assertIn("PASS E-pre: DMACKn (0x19 bit 15) high at the window start and end (no stuck-low A8): "
                      "0xfefc 0xfefc", out)

    def test_final_master_released(self):
        rc, out = self.run_r6(log_r6())
        self.assertIn("PASS final: master (status bit 5) = 0: R14 released before PCK0 stopped: status 0x09c0", out)
        self.assertIn("INFO final: master dropped (status bit 11): 1", out)
        rc, out = self.run_r6(log_r6(fin={0x02: 0x09E0}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL final: master (status bit 5) = 0", out)
        # bit 11 clear is not a failure (e.g. E-pre stopped before any group).
        rc, out = self.run_r6(log_r6(fin={0x02: 0x01C0}))
        self.assertEqual(rc, 0, out[-1500:])

    def test_ready_wait_and_evidence(self):
        rc, out = self.run_r6(log_r6())
        self.assertIn("PASS E-pre: core 0x50 (post-reset BSY over) before the slot-4 test, within 500 ms: "
                      "0x50 (DRDY|DSC) after 176 ms", out)
        self.assertIn("INFO E-pre end evidence: no counter restart seen", out)
        # Still BSY at 500 ms: the run stops (ab 48) before the write test.
        rc, out = self.run_r6(log_r6(evd={"rdy0_ms": 501, "s1": "0x0080", "st": 0}, epre={"nwt": 0},
                                     wt_over=lambda w: [], stop_epre=48))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E-pre: core 0x50 (post-reset BSY over) before the slot-4 test", out)
        bad = lambda w: w[:7] + [0]  # noqa: E731
        for evw, fin, want in (("[1000, 32768, 4608, 0, 0, 6000]", None, "(input)"),
                               ("[1000, 32768, 0, 0, 0, 300]", None, "(core)"),
                               ("[1000, 32784, 4608, 0, 0, 6000]", None, "(host): host activity: IN_RESET"),
                               ("[1000, 32768, 4608, 0, 0, 6000]", {0x14: 2}, "host writes 0x14=2")):
            rc, out = self.run_r6(log_r6(evd={"st": 1, "w": evw}, epre={"nwt": 8}, wt_over=bad, stop_epre=46,
                                         fin=fin))
            self.assertEqual(rc, 1)
            self.assertIn("FAIL E-pre: slot-4 write test", out)
            self.assertIn(want, out, evw)
        rc, out = self.run_r6(log_r6(drop=("r6 ev",)))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E-pre: core 0x50 (post-reset BSY over) before the slot-4 test: no r6 ev line", out)
        self.assertIn("not proof of no core reset", self.run_r6(log_r6())[1])
        # E-pre stopped before the wait (ab 48 on the core ID): one FAIL for it, the wait not judged.
        rc, out = self.run_r6(log_r6(evd={"rdy0_ms": 0, "s1": "0x0000", "st": 0}, epre={"nwt": 0, "id1": "0x0000"},
                                     wt_over=lambda w: [], stop_epre=48))
        self.assertEqual(rc, 1)
        self.assertIn("INFO E-pre: core 0x50 before the slot-4 test: not reached", out)
        self.assertNotIn("FAIL E-pre: core 0x50", out)

    def test_slot4_retry(self):
        ev7 = {"st": 3, "w": "[32718, 32768, 80, 2816, 0, 0, 47590]", "e": "[1000, 32768, 80, 4608, 0, 0, 9000]"}
        # The write lost the bit, the rewrite at the long timing took: recovered, the run goes on.
        rt = "[INFO ] PF r6 rt n=0 nw=1 a=[4, 0, 0, 30000, 0, 65535, 4, 4, 4, 4, 47000]"
        text = log_r6(evd=ev7).replace("[INFO ] PF r6 ref k=0", rt + "\n[INFO ] PF r6 ref k=0")
        rc, out = self.run_r6(text)
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("PASS E-pre: slot-4 write test (35 words written, each read back)", out)
        self.assertIn("WARN E-pre: slot-4 retry 0 (word 4, 0x0004; first read 0x0000): slot 4 re-read 0x0000 "
                      "(the write had latched it), the rewrite at 100 us / 10 us took: the WRITE path lost it", out)
        # The re-read shows the word: the read path.
        rc, out = self.run_r6(text.replace("a=[4, 0, 0, 30000, 0, 65535", "a=[4, 0, 4, 30000, 0, 0"))
        self.assertIn("the READ path lost it", out)
        # Not recovered: ab 46 stays, the retry is logged.
        rt2 = "[INFO ] PF r6 rt n=0 nw=0 a=[4, 0, 0, 30000, 0, 65535, 4, 4, 4, 4, 47000]"
        rt2 = rt2.replace("4, 4, 4, 4, 47000]", "4, 4, 4, 0, 47000]")
        text = log_r6(evd={**ev7, "st": 1}, epre={"nwt": 5}, wt_over=lambda w: w[:4] + [0], stop_epre=46)
        rc, out = self.run_r6(text.replace("[INFO ] PF r6 end ", rt2 + "\n[INFO ] PF r6 end "))
        self.assertEqual(rc, 1)
        self.assertIn("INFO E-pre: slot-4 retry 0 (word 4, 0x0004; first read 0x0000): the rewrite read back 0x0000 too",
                      out)
        self.assertIn("(input): no counter restart seen", out)
        # Slot 1 not 0x50 at the mismatch: a core reset (no retry in the firmware).
        text = log_r6(evd={**ev7, "st": 1, "w": "[32718, 32768, 128, 0, 0, 0, 47590]"}, epre={"nwt": 5},
                      wt_over=lambda w: w[:4] + [0], stop_epre=46)
        rc, out = self.run_r6(text)
        self.assertIn("(core): core reset likely (slot 1 not 0x50", out)

    def test_wdn(self):
        base = log_r6()
        rc, out = self.run_r6(base.replace("[INFO ] PF r6 ref k=0", "[INFO ] PF r6 wdn n=0 val=0x0000 dn=0x0000\n"
                                           "[INFO ] PF r6 ref k=0"))
        self.assertEqual(rc, 0, out[-1500:])
        self.assertIn("PASS core writes: D under NWE = the value in every write", out)
        rc, out = self.run_r6(base.replace("[INFO ] PF r6 ref k=0", "[INFO ] PF r6 wdn n=2 val=0x0004 dn=0x0000\n"
                                           "[INFO ] PF r6 ref k=0"))
        self.assertEqual(rc, 0)
        self.assertIn("WARN core writes: D under NWE differed", out)
        self.assertIn("2 write(s); last wrote 0x0004, saw 0x0000 (bits 0x0004)", out)

    def test_e0a_secnr(self):
        rc, out = self.run_r6(log_r6())
        self.assertIn("PASS E0a: SECNR (slot 6 low byte 0x07) held in every service pass (no core reset seen): "
                      "16000 check(s)", out)
        for k, want in (("[5249, 235, 1234, 32768]", "core reset (LBA_LOW back to its 0x81"),
                        ("[5129, 1989, 1234, 32768]", "the host wrote the Sector Number register")):
            rc, out = self.run_r6(log_r6(evd={"st": 6, "nk": 900, "k": k}, tests={"ab": 56}, cmds="none"))
            self.assertEqual(rc, 1)
            self.assertIn("FAIL E0a: SECNR (slot 6 low byte 0x07) held in every service pass: " + want, out)
            self.assertIn("ab=56 (E0a: SECNR", out)

    def test_missing_lines(self):
        for drop, want in ((("r6 cfg",), "FAIL r6 cfg"), (("r6 epre",), "FAIL E-pre: no r6 epre line"),
                           (("r6 tests",), "FAIL tests: no r6 tests line"), (("r6 fin",), "FAIL final words"),
                           (("r6 end",), "FAIL r6 end: no r6 end line"), (("r4 end",), "FAIL end: drive lines")):
            rc, out = self.run_r6(log_r6(drop=drop))
            self.assertEqual(rc, 1, drop)
            self.assertIn(want, out, drop)


# ---- ps-run6d: the write-path diagnostic -----------------------------------------------------------


def log_r6d(rec_over=None, end=None, tests=None, n=None):
    """A synthetic ps-run6d log: Run E's set-up, the E-pre preamble, the 86
    records (every word read back, free counter steps 2000 / 11000 / 2000),
    the end line. rec_over(k, p, v, rec) -> rec."""
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    base = log_r6(epre={"ok": "false", "s1": "[128, 0]", "nwt": 0}, refs=0, cmds="none", drop=("r6 wt",),
                  fin={0x02: 0x01C0, 0x1A: 0x8000, 0x12: 3},
                  tests={"done": 31, "us": 600000, **(tests or {})}).splitlines()
    L = []
    for ln in base:
        if "PF r6 end " in ln:
            L.append("[INFO ] PF r6d cfg n=[35, 35, 16] settle_us=[10, 100, 10] nwe_us=[2, 10, 2] early_us=1 rec=9")
            fr, prev = 1000, 0
            for k in range(n if n is not None else 86):
                p, v = psmodel.dword_r6d(k)
                step = 11000 if p == 1 else 2000
                rec = {"pre": prev, "fr0": fr & 0xFFFF, "kind": 0, "d0": 0xFFFF, "de": v, "d1": v, "dn": v, "rb": v,
                       "fr1": (fr + step) & 0xFFFF}
                if rec_over:
                    rec = rec_over(k, p, v, rec)
                prev = rec["rb"]
                fr = rec["fr1"] + 700
                L.append(f"[INFO ] PF r6d w k={k} p={p} v=0x{v:04x} r=[{j(rec[f] for f in psmodel.DREC_R6D)}]")
            ev = {"st": 31, "n": 86, "hw": "0x8000", "s1": "0x0080", "s1r": "0x0050", "rdy_ms": 176,
                  "irq": "[1, 0, 0]", "hwirq": "0x8000", "secnr": "0x1407", "err": "0x0000",
                  "ctr": "[992, 0, 0, 0, 0, 0, 0, 32769, 65276]"}
            ev.update(end or {})
            L.append("[INFO ] PF r6d end " + " ".join(f"{a}={b}" for a, b in ev.items()))
        L.append(ln)
    return "\n".join(L)


class Run6d(unittest.TestCase):
    run_r6 = Run6.run_r6

    def test_table(self):
        t = psmodel.parse_table_r6d()
        self.assertEqual((t["n"], t["settle"], t["nwe"]), ([35, 35, 16], [10, 100, 10], [2, 10, 2]))
        self.assertEqual([psmodel.dword_r6d(k) for k in (0, 7, 42, 70, 71, 85)],
                         [(0, 0), (0, 0x20), (1, 0x20), (2, 0x10), (2, 0x20), (2, 0x20)])

    def test_clean(self):
        rc, out = self.run_r6(log_r6d())
        self.assertEqual(rc, 0, out[-2500:])
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS r6d pass 1 (long (settle 100 us, NWE 10 us)): every word read back", out)
        self.assertIn("did not repeat", out)
        self.assertIn("[host: writes 0x14=0, DC_RSTn falls 0x16=0: none", out)
        self.assertIn("ps-run6d 86 records, 0 bad", out)

    def test_bit5_lost_everywhere(self):
        def ro(k, p, v, rec):
            if v == 0x0020:
                rec["rb"] = 0
            return rec
        rc, out = self.run_r6(log_r6d(ro))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL r6d pass 0", out)
        self.assertIn("FAIL r6d pass 1", out)
        self.assertIn("wrote 0x0020 read 0x0000 (lost D5, extra -)", out)
        self.assertIn("PASS r6d: the free counter (slot 14) never restarted", out)
        self.assertIn("the FPGA does not latch D5 high", out)

    def test_timing(self):
        def ro(k, p, v, rec):
            if v & 0x0020 and v != 0xFFFF and p != 1:
                rec["rb"] = v & ~0x20
                rec["de"] = v & ~0x20
            return rec
        rc, out = self.run_r6(log_r6d(ro))
        self.assertEqual(rc, 1)
        self.assertIn("PASS r6d pass 1", out)
        self.assertIn("timing: D5 lost at Run E timing", out)
        self.assertIn("slow rise", out)

    def test_core_reset(self):
        def ro(k, p, v, rec):
            if k == 7:
                rec["rb"] = 0
                rec["fr1"] = 300
            return rec
        rc, out = self.run_r6(log_r6d(ro, end={"rdy_ms": 182, "ctr": "[992, 0, 0, 3, 0, 1, 0, 32769, 65276]"}))
        self.assertIn("writes 0x14=3, DC_RSTn falls 0x16=1: the host touched the bus", out)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL r6d: the free counter (slot 14) never restarted inside a record", out)
        self.assertIn("core reset: every bad read-back coincides", out)

    def test_intermittent(self):
        # run6e0's own failure once (word 7), nothing else, no counter restart.
        def ro(k, p, v, rec):
            if k == 7:
                rec["rb"] = 0
            return rec
        rc, out = self.run_r6(log_r6d(ro))
        self.assertEqual(rc, 1)
        self.assertIn("PASS r6d: the free counter (slot 14) never restarted", out)
        self.assertIn("intermittent: 1 word(s) lost D5", out)

    def test_mcu_side_and_short(self):
        def ro(k, p, v, rec):
            if k == 9:
                rec.update({"kind": 3, "d1": v & ~0x80, "dn": 0, "rb": rec["pre"]})
            return rec
        rc, out = self.run_r6(log_r6d(ro))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL r6d: every released D line read high", out)
        self.assertIn("MCU side", out)
        rc, out = self.run_r6(log_r6d(n=40, end={"st": 0}, tests={"ab": 1, "done": 15}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL r6d: every record logged (86): 40 record(s)", out)
        self.assertIn("FAIL r6d end: passes", out)


# ---- ps-run6b: E0b (INTRQ + CHECK CONDITION) -------------------------------------------------------

TUR_B = [0x0000] * 6
SENSE_B = [0x0013, 0x0000, 0x000A, 0x0000, 0x0000, 0x0000]


def log_r6b(pkts, stop, ab=0, irq_us=150, e1=False, sns_over=None):
    """A synthetic ps-run6b log. pkts: the 6-word packets in order (the ones
    with a no-data opcode before `stop` answered); stop: BSTOP code."""
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    nodata = {0x00, 0x20, 0x21, 0x22}
    recs, nstat = [], 0
    for k, pk in enumerate(pkts):
        op = pk[0] & 0xFF
        ans = 1 if op in nodata and k < 8 and not (k == len(pkts) - 1 and stop in (1, 3)) else 0
        if e1 and op == 0x13 and k < 8 and not (k == len(pkts) - 1 and stop in (1, 3)):
            ans = 3
        nstat += {0: 0, 1: 1, 3: 2}[ans]
        seq = k + 1
        recs.append({"t": 822 + 300 * k, "tok": 0x8000 | seq << 8, "pk": pk, "ans": ans,
                     "s1a": (0x8050 if ans == 3 else 0x8011) | (seq << 9) if ans else 0, "hwa": 0x8000 | seq << 8,
                     "irq_us": (irq_us if k == len(pkts) - 1 else 150) if ans == 1 else 0,
                     "c24": 0x0301 if ans else 0})
    nref = 5
    text = log_r6(cmds="none", refs=nref,
                  ref_over=lambda k, rec: {**rec, "intrq": nstat if k else 0,
                                           "lv2": (0x8032 if e1 else 0x8012) | (rec["lv2"] & 0x1C00)},
                  caps=[(0x6F, 0x00A0)] + [(0x61, w) for w in pkts[0][:3]] if pkts else [],
                  fin={0x17: nstat, 0x1A: 0x8000 | 4 << 10}, tests={"stage": 2 if e1 else 1, "ab": ab, "ncmd": 0,
                                                                   "done": 255 if not ab else 127})
    text = text.replace("PF r6 cfg stage=0", f"PF r6 cfg stage={2 if e1 else 1}").replace(
        "grp=0x0010", "grp=0x0032" if e1 else "grp=0x0012")
    L = []
    for ln in text.splitlines():
        if "PF r6 end " in ln:
            for k, r in enumerate(recs):
                L.append(f"[INFO ] PF r6b pkt k={k} t={r['t']} tok=0x{r['tok']:04x} tries=1 w=[160, 1, 5127, 235, 0] "
                         f"lvl=6 pk=[{j(r['pk'])}] pu=0x00 lend=0 s1=0x00d0 ans={r['ans']} s1a=0x{r['s1a']:04x} "
                         f"hwa=0x{r['hwa']:04x} irq_us={r['irq_us']} c24=0x{r['c24']:04x}")
            for k, r in enumerate(recs):
                if r["ans"] == 3:
                    q = {"k": k, "n": 10, "st": "0x7f", "rt": "0x00", "lv": "[0, 5, 0]", "irq": "[40, 35]",
                         "drain_us": 120, "rds": 5, "prev": "0x0100", "s1": "[33368, 33360]"}
                    q.update(sns_over or {})
                    L.append("[INFO ] PF r6c sns " + " ".join(f"{a}={b}" for a, b in q.items()))
            L.append(f"[INFO ] PF r6b end stop={stop} n={len(recs)} nstat={nstat} drop=0 t0=800 "
                     f"t_last={recs[-1]['t'] if recs else 0} max=8")
        L.append(ln)
    return "\n".join(L)


class Run6b(unittest.TestCase):
    run_r6 = Run6.run_r6

    def test_check_then_request_sense(self):
        rc, out = self.run_r6(log_r6b([TUR_B, SENSE_B], stop=3))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("PASS r6 cfg (stage E0b", out)
        self.assertIn("PASS E0b packet 0 (0x00 TEST_UNIT at 822 ms): CHECK / NOT READY taken", out)
        self.assertIn("PASS E0b packet 0 (0x00 TEST_UNIT at 822 ms): INTRQ down (Holly read Status) within 50 ms: "
                      "150 us", out)
        self.assertIn("INFO E0b: after the answer to packet 0: REQUEST SENSE 300 ms later", out)
        self.assertIn("INFO E0b: the data-phase packet (not answered): 0x13 REQ_SENSE", out)
        self.assertIn("PASS E0b: INTRQ rises (0x17) between the answers taken and the STATUS / INTRQ writes made: "
                      "0x17 1, taken 1, writes 1", out)
        self.assertIn("PASS E0a: grp_en = group 4 + 1 (INTRQ) after every refresh", out)
        self.assertIn("E0b 1 CHECK answer(s), stop: a packet with a data phase", out)

    def test_repeated_test_unit_ready(self):
        rc, out = self.run_r6(log_r6b([TUR_B] * 9, stop=1))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("WARN E0b: after the CHECK for packet 0: the same packet again", out)
        self.assertIn("0x17 8, taken 8, writes 8", out)
        self.assertIn("stop: 8 packets answered", out)

    def test_intrq_stuck(self):
        rc, out = self.run_r6(log_r6b([TUR_B], stop=0, ab=49, irq_us=0xFFFF))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0b packet 0 (0x00 TEST_UNIT at 822 ms): INTRQ down (Holly read Status) within 50 ms: "
                      "stuck", out)
        self.assertIn("FAIL tests: no abort: ab=49", out)

    def test_no_response(self):
        rc, out = self.run_r6(log_r6b([TUR_B], stop=0))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("WARN E0b: after the CHECK for packet 0: no further command", out)
        # Too many INTRQ rises for the answers: a fail.
        rc, out = self.run_r6(log_r6b([TUR_B], stop=0).replace("nstat=1", "nstat=0"))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0b: INTRQ rises (0x17) between the answers taken", out)

    def test_answer_retries_and_intrq_pad(self):
        text = log_r6b([TUR_B], stop=0).replace("c24=0x0301", "c24=0x0301 rt=0x0c")
        rc, out = self.run_r6(text.replace("nstat=1", "nstat=3"))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("WARN E0b: answer writes retried (a read-back differed): packet 0: STATUS,INTRQ", out)
        # INTRQ high (0x19 bit 0) at a refresh: unhealthy.
        bad = "\n".join(ln.replace("65276]", "65277]") if "PF r6 ref k=3" in ln else ln for ln in text.splitlines())
        rc, out = self.run_r6(bad)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: every refresh healthy", out)
        # run6b2: a STATUS retry without INTRQ (it had risen already).
        rc, out = self.run_r6(log_r6b([TUR_B], stop=0).replace("c24=0x0301", "c24=0x0301 rt=0x30"))
        self.assertEqual(rc, 0, out[-2000:])
        self.assertIn("packet 0: ack,STATUS without INTRQ", out)

    def test_e1_sense_served_then_tur(self):
        rc, out = self.run_r6(log_r6b([TUR_B, SENSE_B, TUR_B], stop=0, e1=True))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("PASS r6 cfg (stage E1", out)
        self.assertIn("PASS E0a: grp_en = group 4 + 1 (INTRQ) + 5 (DATA[15:8]) after every refresh", out)
        self.assertIn("PASS E0b packet 1 (0x13 REQ_SENSE): answered: REQUEST SENSE served", out)
        self.assertIn("PASS E1 REQUEST SENSE (packet 1, 10 bytes): every step", out)
        self.assertIn("PASS E1 REQUEST SENSE (packet 1, 10 bytes): the host drained the FIFO with 5 Data reads", out)
        self.assertIn("INFO E1 REQUEST SENSE (packet 1, 10 bytes): bytes sent: f0 00 02 00 00 00 00 00 3a 00", out)
        self.assertIn("(served by E1)", out)
        self.assertIn("0x17 4, taken 4, writes 4", out)
        self.assertIn("PASS tests: stage E1", out)

    def test_e1_fifo_push_retry_and_intrq_count(self):
        text = log_r6b([TUR_B, SENSE_B, TUR_B], stop=0, e1=True)
        lines = [ln.replace("rt=0x00", "") + " rt=0x80" if "PF r6b pkt k=1 " in ln else ln for ln in text.splitlines()]
        rc, out = self.run_r6("\n".join(lines))
        self.assertEqual(rc, 0, out[-2000:])
        self.assertIn("packet 1: FIFO push", out)
        # A sense exchange that stopped after the ack posted no INTRQ: 0x17 counts only the TUR.
        text = log_r6b([TUR_B, SENSE_B], stop=0, ab=57, e1=True, sns_over={"st": "0x01", "lv": "[0, 2, 0]"})
        text = text.replace("nstat=3", "nstat=1")
        text = "\n".join(ln.replace("intrq=3", "intrq=1") if "PF r6 ref" in ln else ln for ln in text.splitlines())
        rc, out = self.run_r6(text)
        self.assertIn("FAIL tests: no abort: ab=57", out)

    def test_v55s_image(self):
        t4 = psmodel.parse_table_r4()
        self.assertEqual(t4["imgs"]["v55s"]["sha256"][:8], "7a09df72")
        self.assertEqual((t4["imgs"]["v55s"]["len"], t4["imgs"]["v55s"]["done_clk"]), (87019, 696135))
        text = log_r6b([TUR_B, SENSE_B, TUR_B], stop=0, e1=True)
        text = text.replace("len=86999 ck=3406778782 pred=695971", "len=87019 ck=3296333318 pred=696135")
        text = text.replace("clk=695971 pred=695971", "clk=696135 pred=696135")
        rc, out = self.run_r6(text)
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("Run E (ps-run6): v55s sha256 7a09df72", out)
        self.assertIn("INFO FPGA image: v55s (sha256 7a09df72, 87019 bytes)", out)
        self.assertIn("PASS load: CONF_DONE: r=1 clk=696135 pred=696135 (+0)", out)
        # A v55g log stays v55g.
        rc, out = self.run_r6(log_r6b([TUR_B], stop=0))
        self.assertIn("Run E (ps-run6): v55g sha256 e1af92f4", out)

    def test_e1_drain_timeout_and_other_data(self):
        rc, out = self.run_r6(log_r6b([TUR_B, SENSE_B], stop=0, ab=57, e1=True,
                                      sns_over={"st": "0x0f", "lv": "[0, 5, 5]", "rds": 0, "drain_us": 100010}))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E1 REQUEST SENSE (packet 1, 10 bytes): every step", out)
        self.assertIn("FAIL tests: no abort: ab=57 (E1: read FIFO staging", out)
        # REQ_STAT (0x10) after the sense: recorded, not served, a normal end.
        rc, out = self.run_r6(log_r6b([TUR_B, SENSE_B, [0x0010, 0, 0x000A, 0, 0, 0]], stop=3, e1=True))
        self.assertEqual(rc, 0, out[-2500:])
        self.assertIn("INFO E0b: the data-phase packet (not answered): 0x10 REQ_STAT", out)

    def test_no_end_line(self):
        rc, out = self.run_r6("\n".join(ln for ln in log_r6b([TUR_B], stop=0).splitlines() if "r6b end" not in ln))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0b: r6b end line", out)


# ---- E2 (ps-run6e) ----------------------------------------------------------------------------------

def e2_cmd(op, *b, feat=0, bc=0xEB14, cmd=0xA0):
    """One BIOS command: (command, features, byte count, the 12 packet bytes)."""
    return (cmd, feat, bc, ([op] + list(b) + [0] * 12)[:12])


def e2_read(fad, cnt, fl=0x20, feat=0):
    return e2_cmd(0x30, fl, fad >> 16 & 0xFF, fad >> 8 & 0xFF, fad & 0xFF, 0, 0, 0, cnt >> 16 & 0xFF,
                  cnt >> 8 & 0xFF, cnt & 0xFF, feat=feat)


def log_r6e(cmds, var=0, x_over=None, ab=0, g=False, q_over=None, dmack=None):
    """A synthetic ps-run6e log: the firmware's records made by the Python
    model itself (psmodel.DrvE2) for the BIOS commands `cmds`; x_over(k, x)
    -> x edits a PF e2 x record (a firmware that answered otherwise).
    g: a ps-run6g log (stage 4, DMA reads served, PF e3 lines); q_over(i, q)
    -> q edits a PF e3 d record; dmack(nw) -> the DMACK falls of a read."""
    j = lambda xs: ", ".join(str(x) for x in xs)  # noqa: E731
    d = psmodel.DrvE2(var, g)
    qs, falls = [], 0
    secnr0 = 0x1400 | d.secnr_lo()
    recs, xs, nstat, stop = [], [], 0, 0
    for k, (cmd, feat, bc, p) in enumerate(cmds):
        seq = k + 1
        t = 822 + 100 * k
        pk = [p[2 * i] | p[2 * i + 1] << 8 for i in range(6)] if cmd == 0xA0 else []
        rec = {"t": t, "tok": 0x8000 | seq << 8, "w": [cmd | feat << 8, 1, (bc & 0xFF) << 8 | d.secnr_lo(), bc >> 8, 0],
               "pk": pk, "ans": 0, "s1a": 0, "hwa": 0x8000 | seq << 8, "irq_us": 0, "c24": 0}
        a = d.plan(cmd, feat, bc, p, t)
        x = {"a": psmodel.act_code_e2(a), "why": 0, "st": 0, "rt": 0, "blk": 0, "n": 0, "ck": 0, "crc": 0,
             "hd": [0] * 5, "irq": 0, "sec": 0, "push_us": 0, "drain_us": 0, "rds": 0}
        if a[0] == "stop":
            x["why"] = a[1]
            recs.append(rec)
            xs.append(x)
            stop = 4
            break
        x["st"] = 1 | 4 | 8
        rec["ans"] = 1
        sent = 0
        if a[0] in ("good", "check"):
            x["ck"] = a[2] << 24 | d.sense[0] << 16 | d.sense[1] << 8 | d.sense[2]
        else:
            x["st"] |= 2
            rec["ans"] = 3
        if a[0] == "dma":
            want = psmodel.data_in_e2(d, a, p)
            nw = a[2] * 1024
            ch = psmodel.chunks_g(nw)
            n15 = dmack(nw) if dmack else nw // 16
            q = dict.fromkeys(psmodel.Q_G, 0)
            q.update({"k": k, "st": 0x3F, "fad": a[1], "cnt": a[2], "pre": ch[0], "pushed": nw, "lv0": ch[0],
                      "fill_us": 260 * ch[0], "first_us": 900, "empty_us": 260 * (nw - ch[0]) + 2000, "done_us": 1400,
                      "d15a": falls, "d15b": falls + n15, "tarm": t + 5, "tend": t + 60, "h24a": 0x0301,
                      "h24b": 0x0901, "nchunk": len(ch)})
            falls += n15
            d.nserved += 1
            d.ndone += 1
            qs.append(q)
            x.update({"n": len(want), "crc": psmodel.zlib.crc32(want), "hd": (psmodel.words_le(want) + [0] * 5)[:5],
                      "blk": a[2], "rds": 0, "push_us": q["fill_us"], "drain_us": q["empty_us"]})
            sent = a[2]
        if a[0] in ("in", "read"):
            want = psmodel.data_in_e2(d, a, p)
            x.update({"n": len(want), "crc": psmodel.zlib.crc32(want), "hd": (psmodel.words_le(want) + [0] * 5)[:5],
                      "blk": (len(want) + 2047) // 2048, "rds": len(want) // 2,
                      "push_us": 130000 if a[0] == "read" else 25000, "drain_us": 300})
            nstat += x["blk"]
            sent = x["blk"] if a[0] == "read" else 0
        if a[0] == "out":
            n = (a[2] + 1) // 2 * 2
            x.update({"n": n, "blk": 1, "hd": [0x0102 * (i + 1) for i in range(n // 2)] + [0] * (5 - n // 2)})
            nstat += 1
        nstat += 1
        d.after(a, p, sent)
        x["sec"] = (bc & 0xFF) << 8 | d.secnr_lo()
        x["irq"] = 40
        rec["s1a"] = 0x8050 | seq << 9
        rec["irq_us"] = 40
        rec["c24"] = 0x0301
        recs.append(rec)
        xs.append(x)
    for k, x in enumerate(xs):
        if x_over:
            xs[k] = x_over(k, x)
    for i, q in enumerate(qs):
        if q_over:
            qs[i] = q_over(i, q)
    nref = 5
    v_obs = 2000 if var & 3 == 1 else 11500
    stage = 4 if g else 3

    def ref_g(k, rec):
        rec = {**rec, "intrq": nstat if k else 0, "lv2": 0x8032 | (rec["lv2"] & 0x1C00)}
        done = [q for q in qs if q["tend"] < rec["t"]]
        if done:
            # After a data phase: its falls, group 2 still expiring (bit 2).
            rec.update({"dmack": done[-1]["d15b"], "lv2": rec["lv2"] | 4})
        return rec
    text = log_r6(cmds="none", refs=nref, ref_over=ref_g,
                  caps=[(0x6F, 0x00A0)] + [(0x61, w) for w in recs[0]["pk"][:3]] if recs and recs[0]["pk"] else [],
                  fin={0x17: nstat, 0x1A: 0x8000 | 4 << 10, 0x15: falls},
                  epre={"secnr": f"0x{secnr0:04x}"},
                  tests={"stage": stage, "ab": ab, "ncmd": 0, "done": 255 if not ab else 127})
    text = text.replace("PF r6 cfg stage=0", f"PF r6 cfg stage={stage}").replace(
        "e0a_ms=8000 obs_ms=2000 nwt=35 secnr=0x1407 grp=0x0010",
        f"e0a_ms=12000 obs_ms={v_obs} nwt=35 secnr=0x{secnr0:04x} grp=0x0032 var=0x{var:08x}")
    L = [f"[INFO ] PF var=0x{var:08x}"]
    for ln in text.splitlines():
        if "PF r6 end " in ln:
            for k, r in enumerate(recs):
                L.append(f"[INFO ] PF r6b pkt k={k} t={r['t']} tok=0x{r['tok']:04x} tries=1 w=[{j(r['w'])}] "
                         f"lvl=6 pk=[{j(r['pk'])}] pu=0x00 lend=0 s1=0x00d0 ans={r['ans']} s1a=0x{r['s1a']:04x} "
                         f"hwa=0x{r['hwa']:04x} irq_us={r['irq_us']} c24=0x{r['c24']:04x} rt=0x00")
            L.append(f"[INFO ] PF r6b end stop={stop} n={len(recs)} nstat={nstat} drop=0 t0=800 "
                     f"t_last={recs[-1]['t'] if recs else 0} max=64")
            for k, x in enumerate(xs):
                L.append(f"[INFO ] PF e2 x k={k} a={x['a']} why={x['why']} st=0x{x['st']:02x} rt=0x{x['rt']:02x} "
                         f"blk={x['blk']} n={x['n']} ck=0x{x['ck']:08x} crc=0x{x['crc']:08x} hd=[{j(x['hd'])}] "
                         f"irq={x['irq']} sec=0x{x['sec']:04x} push_us={x['push_us']} drain_us={x['drain_us']} "
                         f"rds={x['rds']}")
            why = xs[-1]["why"] if stop else 0
            L.append(f"[INFO ] PF e2 sum var=0x{var:08x} d={d.dk['d']} n={len(xs)} why={why} "
                     f"k={len(xs) - 1 if stop else 0} nsec={d.nsec} secnr=0x{0x1400 | d.secnr_lo():04x} "
                     f"head={d.head} seen=0x00 ntur={d.ntur}")
            if g:
                for q in qs:
                    L.append(f"[INFO ] PF e3 d w=[{j(q[f] for f in psmodel.Q_G)}]")
                L.append(f"[INFO ] PF e3 sum w=[{len(qs)}, {len(qs)}, 0, {var >> 19 & 1}]")
        L.append(ln)
    return "\n".join(L)


# A plausible BIOS order for a CD (plan section 2.1; not yet seen on hardware).
BIOS_CD = [e2_cmd(0x00), e2_cmd(0x10, 0, 0, 0, 10), e2_cmd(0x11, 0, 0, 0, 10), e2_cmd(0x11, 0, 18, 0, 8),
           e2_cmd(0x14, 0, 0, 0x01, 0x98), e2_cmd(0x15, 0, 0, 0, 6), e2_cmd(0x15, 0, 1, 0, 6), e2_cmd(0x70),
           e2_cmd(0x71, 0, 0, 0, 0x0A)]


class Run6e(unittest.TestCase):
    run_r6 = Run6.run_r6

    def test_model_matches_rust_constants(self):
        self.assertEqual(psmodel.parse_table_r6e()["npkt"], 64)
        self.assertTrue(psmodel.variant_ok_e2(0))
        t6 = psmodel.parse_table_r6()
        for v in (1 << 4, 3 << 20, 1 << 12):
            self.assertTrue(psmodel.variant_ok_e2(v))
            self.assertFalse(psmodel.variant_ok_r6(t6, v), "an E1 build refuses E2 bits")
        for v in (2 << 12, 6 << 8, 4 << 20, 1 << 17, 1 << 18, 1 << 24):
            self.assertFalse(psmodel.variant_ok_e2(v), hex(v))
        # The sector pattern, the TOC of D3's HD area (as the Rust host test).
        b = psmodel.sector_bytes_e2(150)
        self.assertEqual((b[:16], b[16:20], b[20], len(b)), (b"NETGD E2 SECTOR ", bytes([0, 0, 0, 150]), 170, 2048))
        d3 = psmodel.DrvE2(3 << 20)
        toc = d3.reply("toc", [0x14, 1] + [0] * 10)
        self.assertEqual(toc[8:12], [0x41, 0x00, 0xB0, 0x5E])
        self.assertEqual(toc[396:408], [0x41, 3, 0, 0, 0x41, 3, 0, 0, 0x41, 0x00, 0xB8, 0x2E])
        self.assertEqual(psmodel.DrvE2(0).reply("mode", [0x11] + [0] * 11)[10:], list(b"NETGD   Rev 5.00E21129"))

    def test_default_cd_flow_stops_at_0x71(self):
        rc, out = self.run_r6(log_r6e(BIOS_CD))
        self.assertEqual(rc, 0, out[-4000:])
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS r6 cfg (stage E2, 35 write words, SECNR 0x1412, group 4 + 1 + 5", out)
        self.assertIn("PASS E-pre: SECNR 0x1412 (the disc, ready) and ERROR 0 read back", out)
        self.assertIn("PASS r6 variant 0x00000000 (E2: D1, first TUR A GOOD", out)
        self.assertIn("PASS E2 command 0 (0x00 TEST_UNIT at 822 ms): answered as the table says (GOOD)", out)
        self.assertIn("PASS E2 command 4 (0x14 GET_TOC at 1222 ms): 408 bytes sent, CRC-32 and first words as the "
                      "model", out)
        self.assertIn("PASS E2 command 8 (0x71 SYS_0x71 (security) at 1622 ms): answered as the table says (stop "
                      "(0x71", out)
        self.assertIn("INFO E2 M1: a disc-only command came (GET_TOC / REQ_SES / 0x70 / 0x71 / CD_READ): yes", out)
        self.assertIn("M1 yes, M2 no", out)
        self.assertIn("INFO E2 M2: a PIO CD_READ sector read and completed: no", out)
        self.assertIn("PASS E2: INTRQ rises (0x17) between the STATUS posts taken", out)
        self.assertIn("stop: E2: a command recorded and not answered (stop and log) (0x71", out)

    def test_pio_read_after_0x71_rejected(self):
        v = 1 << 12
        cmds = BIOS_CD[:-1] + [e2_cmd(0x71, 0, 0, 0, 0x0A), e2_cmd(0x13, 0, 0, 0, 10), e2_read(150, 16)]
        rc, out = self.run_r6(log_r6e(cmds, var=v))
        self.assertEqual(rc, 0, out[-4000:])
        self.assertNotIn("FAIL", out)
        self.assertIn("answered as the table says (CHECK err 0x50)", out)
        self.assertIn("sense 5/20/00 kept", out)
        self.assertIn("PASS E2 command 10 (0x30 CD_READ at 1822 ms): 32768 bytes sent, CRC-32 and first words as "
                      "the model", out)
        self.assertIn("PASS E2 command 10 (0x30 CD_READ at 1822 ms): 16 block(s) drained", out)
        self.assertIn("PASS E2 command 10 (0x30 CD_READ at 1822 ms): SECNR low byte = the drive (0x11)", out)
        self.assertIn("INFO E2 M2: a PIO CD_READ sector read and completed: yes", out)
        self.assertIn("PASS E2: sum = the model (sectors, head, SECNR): nsec 16 (model 16), head 166", out)
        self.assertIn("M2 yes", out)

    def test_wrong_crc_and_length(self):
        bad = lambda k, x: {**x, "crc": x["crc"] ^ 1} if k == 4 else x  # noqa: E731
        rc, out = self.run_r6(log_r6e(BIOS_CD, x_over=bad))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 4 (0x14 GET_TOC at 1222 ms): 408 bytes sent, CRC-32", out)
        # An odd REQ_STAT window: 9 bytes padded to 10 (the byte count is even).
        cmds = [e2_cmd(0x00), e2_cmd(0x10, 0, 1, 0, 9)]
        rc, out = self.run_r6(log_r6e(cmds))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("PASS E2 command 1 (0x10 REQ_STAT at 922 ms): 10 bytes sent", out)
        rc, out = self.run_r6(log_r6e(cmds, x_over=lambda k, x: {**x, "n": 9} if k == 1 else x))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 1 (0x10 REQ_STAT at 922 ms): 10 bytes sent", out)

    def test_dma_read_stops(self):
        rc, out = self.run_r6(log_r6e([e2_cmd(0x00), e2_cmd(0x14, 0, 0, 1, 0x98), e2_read(150, 7, feat=1)]))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("answered as the table says (stop (a DMA read (E3)))", out)
        self.assertIn("INFO E2 command 2 (0x30 CD_READ at 1022 ms): DMA read: FAD 150, 7 sector(s)", out)

    def test_block_left_undrained(self):
        cmds = [e2_cmd(0x00), e2_read(150, 2)]

        def bad(k, x):
            return {**x, "st": 0x03, "blk": 1, "rds": 1024, "n": 2048, "drain_us": 100010} if k == 1 else x
        rc, out = self.run_r6(log_r6e(cmds, x_over=bad, ab=59))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 1 (0x30 CD_READ at 922 ms): every step", out)
        self.assertIn("FAIL tests: no abort: ab=59 (E2: a block not drained in 100 ms)", out)

    def test_gd_disc_first_tur_unit_attention(self):
        v = 3 << 20 | 1 << 4
        cmds = [e2_cmd(0x00), e2_cmd(0x13, 0, 0, 0, 10), e2_cmd(0x00), e2_cmd(0x14, 1, 0, 1, 0x98),
                e2_read(45150, 7, fl=0x24)]
        rc, out = self.run_r6(log_r6e(cmds, var=v))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertNotIn("FAIL", out)
        self.assertIn("SECNR 0x1482", out)
        self.assertIn("PASS E2 command 0 (0x00 TEST_UNIT at 822 ms): answered as the table says (CHECK err 0x60)", out)
        self.assertIn("sense 6/28/00 kept", out)
        self.assertIn("SECNR low byte = the drive (0x81)", out)
        # The model's boot area for D3 is 45150: a read elsewhere is a WARN.
        rc, out = self.run_r6(log_r6e(cmds[:4] + [e2_read(45200, 1, fl=0x24)], var=v))
        self.assertIn("WARN E2 command 4 (0x30 CD_READ at 1222 ms): CD_READ start: FAD 45200", out)

    def test_firmware_answered_otherwise(self):
        # The firmware stopped where the table says answer: FAIL.
        rc, out = self.run_r6(log_r6e(BIOS_CD[:3], x_over=lambda k, x: {**x, "a": 0, "why": 1} if k == 2 else x))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 2 (0x11 REQ_MODE at 1022 ms): answered as the table says", out)


# run6f2 (2026-11-29, variant 0x00301000, D3): the init set, then the GD boot read by DMA.
RUN6F2_BIOS = [e2_cmd(0x00), e2_cmd(0x11, 0, 0x12, 0, 8), e2_cmd(0x00), e2_cmd(0x70, 0x1F), e2_cmd(0x00),
               e2_cmd(0x71, 0x1F, bc=0x400), e2_cmd(0x13, 0, 0, 0, 10), e2_cmd(0x14, 0, 0, 1, 0x98, bc=408),
               e2_cmd(0x14, 1, 0, 1, 0x98, bc=408),
               e2_cmd(0x30, 0x24, 0x00, 0xB0, 0x5E, 0, 0, 0, 0, 0, 7, feat=1, bc=408)]
RUN6F2_VAR = 0x00301000


class Run6g(unittest.TestCase):
    run_r6 = Run6.run_r6

    def test_model_matches_rust_constants(self):
        self.assertEqual(psmodel.parse_table_r6g()["ndma"], 4)
        for v in (0, 1 << 18, 1 << 19, 6 << 8, RUN6F2_VAR):
            self.assertTrue(psmodel.variant_ok_g(v), hex(v))
        for v in (7 << 8, 1 << 17, 1 << 23):
            self.assertFalse(psmodel.variant_ok_g(v), hex(v))
        self.assertFalse(psmodel.variant_ok_e2(1 << 18) or psmodel.variant_ok_e2(6 << 8))
        self.assertEqual(psmodel.chunks_g(7 * 1024), [4080, 3088])
        self.assertEqual(psmodel.chunks_g(3 * 1024), [3072])
        d = psmodel.DrvE2(RUN6F2_VAR, True)
        c, f, bc, p = RUN6F2_BIOS[-1]
        self.assertEqual(d.plan(c, f, bc, p, 2000), ("dma", 45150, 7))
        self.assertEqual(psmodel.DrvE2(RUN6F2_VAR | 1 << 18, True).plan(c, f, bc, p, 2000), ("stop", 3))
        self.assertEqual(psmodel.DrvE2(RUN6F2_VAR).plan(c, f, bc, p, 2000), ("stop", 3))
        d.nserved = 4
        self.assertEqual(d.plan(c, f, bc, p, 2000), ("stop", 12))

    def test_run6f2_boot_read_by_dma(self):
        rc, out = self.run_r6(log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR, g=True))
        self.assertEqual(rc, 0, out[-5000:])
        self.assertNotIn("FAIL", out)
        self.assertIn("PASS r6 cfg (stage E3", out)
        self.assertIn("PASS r6 variant 0x00301000 (E3: D3", out)
        self.assertIn("DMA read by G1 DMA (E3)", out)
        tag = "E2 command 9 (0x30 CD_READ at 1722 ms)"
        self.assertIn(f"PASS {tag}: answered as the table says (DMA read FAD 45150 x7)", out)
        self.assertIn(f"PASS {tag}: E3 every step", out)
        self.assertIn(f"PASS {tag}: E3 7168 words pushed in 2 chunk(s)", out)
        self.assertIn(f"PASS {tag}: 14336 bytes sent by DMA, CRC-32 and first words as the model", out)
        self.assertIn(f"PASS {tag}: DMACK falls (0x15) = words / 16 (448", out)
        self.assertIn(f"PASS {tag}: completion STATUS within 5000 us", out)
        self.assertIn(f"PASS {tag}: SECNR low byte = the drive (0x81)", out)
        self.assertIn("INFO E3 M3: a DMA CD_READ drained by Holly's G1 DMA and completed (INTRQ down): yes", out)
        self.assertIn("PASS E0a: every refresh healthy", out)
        self.assertIn("PASS final: no DC_RSTn fall, DMACK falls = the last data phase's", out)
        self.assertIn("M3 yes", out)

    def test_dmack_count_differs_is_warn(self):
        rc, out = self.run_r6(log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR, g=True, dmack=lambda nw: nw // 32))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("WARN E2 command 9 (0x30 CD_READ at 1722 ms): DMACK falls (0x15) = words / 16 (448", out)

    def test_dma_never_started(self):
        q = lambda i, q: {**q, "st": 0x03, "pushed": 4080, "d15b": q["d15a"]}  # noqa: E731
        x = lambda k, x: {**x, "st": 0x01, "n": 0, "blk": 0} if k == 9 else x  # noqa: E731
        rc, out = self.run_r6(log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR, g=True, q_over=q, x_over=x, ab=64,
                                      dmack=lambda nw: 0))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 9 (0x30 CD_READ at 1722 ms): E3 every step", out)
        self.assertIn("FAIL tests: no abort: ab=64 (E3: no word left the FIFO in 300 ms)", out)
        self.assertIn("E3 M3: a DMA CD_READ drained by Holly's G1 DMA and completed (INTRQ down): no", out)

    def test_late_completion_and_pio_reads(self):
        q = lambda i, q: {**q, "done_us": 120000, "h25b": 4}  # noqa: E731
        x = lambda k, x: {**x, "rds": 4} if k == 9 else x  # noqa: E731
        rc, out = self.run_r6(log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR, g=True, q_over=q, x_over=x))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E2 command 9 (0x30 CD_READ at 1722 ms): completion STATUS within 5000 us", out)
        self.assertIn("FAIL E2 command 9 (0x30 CD_READ at 1722 ms): no PIO Data read in the DMA read", out)

    def test_dmack_outside_the_data_phase_fails(self):
        # A fall after the data phase (the last refresh shows one more).
        import re
        text = log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR, g=True)

        def bump(m):
            w = [int(x) for x in m.group(2).split(", ")]
            w[5] += 1
            return m.group(1) + ", ".join(str(x) for x in w) + "]"
        text = re.sub(r"(PF r6 ref k=4 w=\[)([^\]]*)\]", bump, text)
        rc, out = self.run_r6(text)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL E0a: every refresh healthy (status 0x03e0, no DC_RSTn fall, DMACK falls only in a data "
                      "phase", out)
        # The E2 fall-back (bit 18): the DMA read stops as in E2.
        rc, out = self.run_r6(log_r6e(RUN6F2_BIOS, var=RUN6F2_VAR | 1 << 18, g=True))
        self.assertEqual(rc, 0, out[-3000:])
        self.assertIn("answered as the table says (stop (a DMA read (E3)))", out)
        self.assertIn("M3 no", out)


B1_FW = os.path.join(HERE, "..", "..", "..", "mcu", "netgd", "src", "b1.rs")
B1_RBF = os.path.join(psmodel.REPO, "..", "OpenGDEmu-ep2c5", "out-ci", "v55s-run1", "v55s-ep2c5-rbf", "v55s.rbf")
B1_WALK = [1 << k for k in range(16)]
B1_WRAP = [0x5C55, 1, 0x03C0] + B1_WALK + [0x5C55]


def b1_pass(how, n, dn=0, bad=0, lv=None, dlv=None, wt_bad=0, wrap=None, hwr=(3, 3)):
    lv = lv if lv is not None else [0, n]
    dlv = dlv if dlv is not None else ([0, dn] if dn else [65535, 65535])
    w = wrap or B1_WRAP
    return [
        f"[INFO ] PF b1 wrap how={how} w=[{', '.join(map(str, w))}]",
        f"[INFO ] PF b1 pass how={how} bad=0x{bad:04x} ab=0 grp=0x8000 id0=0xc0de id1=0xc0de hw=0x8000 rdy=175 "
        f"nwt=35 wt_bad={wt_bad} wt_k={255 if not wt_bad else 7} wt_got=0x0000 lv=[{lv[0]}, {lv[1]}] n={n} "
        f"dlv=[{dlv[0]}, {dlv[1]}] dn={dn} hwr=[{hwr[0]}, {hwr[1]}] hrst=[0, 0]",
        f"[INFO ] PF b1 speed how={how} wrap_us=400 wrap_wps=50000 wt_us=9000 wt_wps=7777 push_us=100 "
        f"push_wps={4000 if how == 255 else 2000000} dma_us=0 dma_wps={2900000 if dn else 0}",
    ]


def b1_log(var=0x24, stages=None, best=None, passes=None, bus=None, end_why=0, bit_crc=0xafef43f9,
           smc_best=2, fallback=0, rstn=True, extra_lines=()):
    stages = stages if stages is not None else [(k, True) for k in range((var & 7) + 1)]
    if best is None:
        best = max([k for k, ok in stages if ok] or [-1])
    nops = [[12, 12, 25], [6, 6, 12], [3, 3, 6], [1, 1, 2], [0, 0, 0]]
    lines = [
        "[INFO ] CPU Booted!!!",
        "[INFO ] PF b1 cfg len=87019 ck=3296333318 crc=0xafef43f9 done=696135 tol=8 nstage=5 nsmc=3 sd_hz=12000000 limit_ms=120000",
        f"[INFO ] PF var=0x{var:08x}",
        "[INFO ] PF armed: GPBR3 was PFGO, now PFRN (0x4e524650); one run",
        f"[INFO ] PF b1 var ps_max={var & 7} sd_hz={24000000 if var & 8 else 12000000} smc_max={(var >> 4) & 3} "
        f"no_smc={'true' if var & 0x40 else 'false'} ps_only={'true' if var & 0x80 else 'false'} "
        f"no_dmac={'true' if var & 0x100 else 'false'}",
        "[INFO ] PF b1 wait ms=2000 lines=1",
        "[INFO ] PF b1 cd pa1=false",
        "[INFO ] PF b1 sd r=0 hc=true rca=0xaaaa blocks=15523840 bus4=true hz=12000000 ms=180 "
        "cid=[1, 2, 3, 4] csd=[5, 6, 7, 8]",
        "[INFO ] PF b1 fat r=0 fat=8222 spf=15138 data=38498 spc=64 root=2 clusters=241946",
        "[INFO ] PF b1 dir i=0 name=NETGD.BIT size=87019 dir=false attr=0x20",
        "[INFO ] PF b1 dir i=1 name=01 size=0 dir=true attr=0x10",
        "[INFO ] PF b1 dirs n=2 ok=true",
        f"[INFO ] PF b1 bit found=true size=87019 ext=1 mapped=true read=true ck=3296333318 crc=0x{bit_crc:08x} us=40000 "
        f"ok={'true' if bit_crc == 0xafef43f9 else 'false'}",
        "[INFO ] PF b1 rate blocks=2048 us=500000 kbs=2097 bad=0",
        "[INFO ] PF b1 gdi r=0 name=DISC.GDI size=80 crc=0x12345678 ntrk=3",
        "[INFO ] PF b1 trk n=1 lba=0 ctrl=4 ss=2352 found=true size=705600 ext=1 file=track01.bin",
        "[INFO ] PF b1 sec n=1 i=0 r=0 crc=0x0000beef",
        "[INFO ] PF b1 sec n=1 i=1 r=0 crc=0x0000cafe",
    ]
    if bit_crc != 0xafef43f9:
        lines += [f"[INFO ] PF b1 end why=6 tripped=false ncfg_low=false cd=false ns=true restored=true",
                  "[ERROR] PF stop: SD: NETGD.BIT is not the v55s image. PA23/PA24/PA25 all inputs, nothing driven. Power off."]
        return "\n".join(lines) + "\n"
    ns = [2600, 1500, 900, 400, 160]
    for k, ok in stages:
        lines.append(f"[INFO ] PF b1 ps k={k} nops=[{', '.join(map(str, nops[k]))}] r={1 if ok else 2} "
                     f"clk={696135 if ok else 12000} pred=696135 dok={'true' if ok else 'false'} bytes=87016 pad=0 "
                     f"stop=3 rest={21 if ok else 0} rc={1 if ok else 0} extra={512 if ok else 0} xc={1 if ok else 0} "
                     f"hold_us=3000 meas={'true' if ok else 'false'} ms=1900 rd_us=30000 ns_bit={ns[k]} post=[0, 0, 0, 0] "
                     f"tripped=false ok={'true' if ok else 'false'}")
    lines.append(f"[INFO ] PF b1 stages max={var & 7} best={best}")
    if not var & 0x80 and best >= 0:
        lines.append(f"[INFO ] PF b1 ps k={best} nops=[{', '.join(map(str, nops[best]))}] r=1 clk=696135 pred=696135 "
                     f"dok=true bytes=87016 pad=0 stop=3 rest=21 rc=1 extra=512 xc=1 hold_us=3000 meas=true ms=4000 "
                     f"rd_us=30000 ns_bit={ns[best]} post=[0, 0, 0, 0] tripped=false ok=true")
        if passes is None:
            passes = [b1_pass(255, 64)]
            if not var & 0x40:
                for k in range(smc_best + 1):
                    passes.append(b1_pass(k, 4080, 0 if var & 0x100 else 4080))
        st0 = 0x01C0 if rstn else 0x0140
        lines.append(bus or f"[INFO ] PF b1 bus ran=true ab=0 st0=0x{st0:04x} st_run=0x{st0 | 0x200:04x} st_end=0x{st0:04x} "
                     f"rstn={'true' if rstn else 'false'} npass={len(passes)} smc_best={smc_best if not var & 0x40 else -1} "
                     f"fallback={fallback} dma={'false' if var & 0x140 else 'true'}")
        lines.append(f"[INFO ] PF b1 pre w=[{', '.join(map(str, [0x5C55, 1, 0x01C0] + B1_WALK + [0x5C55]))}]")
        for p in passes:
            lines += p
    lines += list(extra_lines)
    lines.append(f"[INFO ] PF b1 end why={end_why} tripped=false ncfg_low=true cd=false ns=false restored=true")
    lines.append("[ERROR] PF stop: done. DCLK/DATA0 inputs, FPGA held in reset (nCONFIG low). Power off.")
    return "\n".join(lines) + "\n"


class B1(unittest.TestCase):
    def run_b1(self, text, extra=(), strict=True):
        import io
        import tempfile
        from contextlib import redirect_stdout
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8") as f:
            f.write(text)
            path = f.name
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = psmodel.main(["--b1", "--log", path] + list(extra) + (["--strict"] if strict else []))
            return rc, buf.getvalue()
        finally:
            os.unlink(path)

    def test_table(self):
        t = psmodel.parse_table_b1()
        self.assertEqual(t["crc"], 0xAFEF43F9)
        self.assertEqual(t["img"]["len"], 87019)
        self.assertEqual(t["img"]["done_clk"], 696135)
        self.assertEqual(t["nops"][0], [12, 12, 25])
        self.assertEqual(len(t["smc"]), 3)
        for s in t["smc"]:
            self.assertTrue(psmodel.smc_ok_b1(t, s), s)
        # The independent model refuses what v55s.v cannot take.
        s0 = dict(t["smc"][0])
        self.assertFalse(psmodel.smc_ok_b1(t, dict(s0, setup=9)))
        self.assertFalse(psmodel.smc_ok_b1(t, dict(s0, pulse=13)))
        self.assertFalse(psmodel.smc_ok_b1(t, dict(s0, cycle=s0["pulse"] + 15, ncs_pulse=s0["pulse"] + 14, setup=0)))
        for v in (0, 0x24, 0x1EC, 4, 0x40, 0x80):
            self.assertTrue(psmodel.variant_ok_b1(t, v), hex(v))
        for v in (5, 0x30, 1 << 9):
            self.assertFalse(psmodel.variant_ok_b1(t, v), hex(v))
        self.assertTrue(psmodel.st_ok_b1(0x01C0, False))
        self.assertFalse(psmodel.st_ok_b1(0x01E0, False), "R14 held")
        self.assertTrue(psmodel.st_ok_b1(0x03C0, True))
        self.assertEqual(psmodel.posix_cksum_b1(b"123456789"), 930766865)

    def test_rbf(self):
        if not os.path.exists(B1_RBF):
            self.skipTest("v55s.rbf not here")
        rc, out = self.run_b1(b1_log(), ["--rbf", B1_RBF])
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS rbf v55s.rbf is the v55s image", out)

    def test_firmware_lines_carry_the_keys(self):
        """Every PF b1 format string of the firmware, with sample values,
        parses to the keys psmodel reads."""
        with open(B1_FW, encoding="utf-8") as f:
            src = f.read()
        fmts = {}
        for tag, f in re.findall(r'"PF b1 (\w+) ([^"]*)"', src):
            fmts[tag] = fmts.get(tag, "") + " " + f
        need = {
            "cfg": {"len", "ck", "crc", "done"}, "var": {"ps_max", "sd_hz", "smc_max", "no_smc", "ps_only", "no_dmac"},
            "cd": {"pa1"}, "sd": {"r", "hc", "rca", "blocks", "bus4", "hz", "cid", "csd"},
            "fat": {"r", "spc"}, "dir": {"name", "size", "dir"}, "dirs": {"n", "ok"},
            "bit": {"found", "size", "ext", "mapped", "read", "ck", "crc", "us", "ok"},
            "rate": {"blocks", "kbs", "bad"}, "gdi": {"r", "name", "size", "crc", "ntrk"},
            "trk": {"n", "lba", "ss", "found", "size", "file"}, "sec": {"n", "i", "r"},
            "ps": {"k", "nops", "r", "clk", "dok", "rc", "extra", "xc", "ms", "rd_us", "ns_bit", "post", "tripped", "ok"},
            "stages": {"max", "best"}, "bus": {"ran", "ab", "st0", "st_run", "st_end", "rstn", "smc_best", "fallback"},
            "pre": {"w"}, "wrap": {"how", "w"},
            "pass": {"how", "bad", "grp", "id0", "id1", "rdy", "nwt", "wt_bad", "lv", "n", "dlv", "dn", "hwr", "hrst"},
            "speed": {"how", "wrap_wps", "wt_wps", "push_wps", "dma_wps"},
            "end": {"why", "tripped", "ncfg_low", "cd", "restored"},
        }
        for tag, keys in need.items():
            self.assertIn(tag, fmts, tag)
            sample = re.sub(r"\{=\[[^}]*\]\}", "[1, 2]", fmts[tag])
            sample = re.sub(r"\{=bool\}", "true", sample)
            sample = re.sub(r"\{=str\}", "name", sample)
            sample = re.sub(r"\{=[^}]*\}", "1", sample)
            kv = psmodel._kv_b1(sample)
            self.assertTrue(keys <= set(kv), f"{tag}: {keys - set(kv)}")

    def test_good_run(self):
        rc, out = self.run_b1(b1_log())
        self.assertEqual(rc, 0, out)
        self.assertNotIn("FAIL", out)
        self.assertIn("This run: variant 0x00000024: PS stages 0..4, SD 12 MHz, SMC T0..T2 + DMAC", out)
        self.assertIn("PASS NETGD.BIT is v55s (length, POSIX cksum, CRC-32)", out)
        self.assertIn("PASS PS stages run up to the variant's maximum or the first failure: best stage 4 of 0..4", out)
        self.assertIn("PASS PS k=4 nops=[0, 0, 0] (the bus test's load)", out)
        self.assertIn("PASS SMC T2: DMAC fill, level 0 -> 4080", out)
        self.assertIn("PASS SMC: every timing T0..T2 matched the bit-banged bus", out)
        self.assertIn("(500x the bit-banged pushes)", out)
        self.assertIn("PASS end: the run's own verdict: ok (done)", out)
        self.assertIn("PASS root directory listed: 2 entries: NETGD.BIT, 01", out)

    def test_stage_failure_stops_the_climb(self):
        rc, out = self.run_b1(b1_log(stages=[(0, True), (1, True), (2, False)]))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL PS k=2 nops=[3, 3, 6]", out)
        self.assertIn("PASS PS stages run up to the variant's maximum or the first failure: best stage 1 of 0..4", out)
        self.assertIn("PASS PS k=1 nops=[6, 6, 12] (the bus test's load)", out)

    def test_wrong_best_is_caught(self):
        rc, out = self.run_b1(b1_log(stages=[(0, True), (1, True), (2, False)], best=2))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL PS stages run up to the variant's maximum", out)

    def test_wrong_bitstream(self):
        rc, out = self.run_b1(b1_log(bit_crc=0x12345678))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL NETGD.BIT is v55s", out)
        self.assertIn("FAIL end: the run's own verdict: NETGD.BIT not v55s", out)

    def test_smc_mismatch_and_fallback(self):
        bad_wrap = list(B1_WRAP)
        bad_wrap[3 + 5] = 0
        passes = [b1_pass(255, 64), b1_pass(0, 4080, 4080), b1_pass(1, 4080, 4080, bad=0x41, wrap=bad_wrap),
                  b1_pass(255, 0)]
        rc, out = self.run_b1(b1_log(passes=passes, smc_best=0, fallback=1))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL SMC T1: wrapper words", out)
        self.assertIn("FAIL SMC T1: the same wrapper words as bit-banged", out)
        self.assertIn("WARN SMC: stopped after T0: fallback: the bit-banged bus still works", out)
        self.assertIn("PASS SMC fallback: the bit-banged bus still works", out)
        self.assertIn("bit-banged fallback", out)

    def test_fifo_and_write_test(self):
        passes = [b1_pass(255, 64), b1_pass(0, 4080, 4080, bad=0x18, lv=[0, 4079], wt_bad=1)]
        rc, out = self.run_b1(b1_log(var=0x04, passes=passes, smc_best=-1, fallback=1))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL SMC T0: core ID 0xC0DE on dev0 / dev1, slot-4 write test 35/35: first bad word 7", out)
        self.assertIn("FAIL SMC T0: read FIFO level 0 -> 4080 after 4080 pushes: lv=[0, 4079]", out)

    def test_dc_off_is_not_judged(self):
        passes = [b1_pass(255, 64, lv=[0, 0]), b1_pass(0, 4080, 4080, lv=[0, 0], dlv=[0, 0])]
        rc, out = self.run_b1(b1_log(var=0x04, passes=passes, smc_best=0, rstn=False))
        self.assertEqual(rc, 0, out)
        self.assertIn("WARN DC_RSTn low at the start", out)
        self.assertIn("WARN bit-banged: read FIFO level 0 -> 64 after 64 pushes (not judged: DC_RSTn low)", out)

    def test_r14_held_fails(self):
        bus = ("[INFO ] PF b1 bus ran=true ab=0 st0=0x01e0 st_run=0x03e0 st_end=0x01c0 rstn=true npass=4 "
               "smc_best=2 fallback=0 dma=true")
        rc, out = self.run_b1(b1_log(bus=bus))
        self.assertEqual(rc, 1)
        self.assertIn("FAIL g1gate before: alive, wrapper mode, R14 NOT held, no core_run: 0x01e0", out)

    def test_ps_only_and_no_smc(self):
        rc, out = self.run_b1(b1_log(var=0x84))
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS no bus test (ps-only variant)", out)
        rc, out = self.run_b1(b1_log(var=0x44, smc_best=-1))
        self.assertEqual(rc, 0, out)
        self.assertNotIn("SMC T0:", out)
        self.assertNotIn("SMC: every timing", out)

    def test_gdi_copy(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            sec0 = bytes(range(256)) * 9 + bytes(48)
            sec1 = bytes([7]) * 2352
            with open(os.path.join(d, "Track01.bin"), "wb") as f:
                f.write(sec0 + sec1)
            c0, c1 = zlib.crc32(sec0), zlib.crc32(sec1)
            log = b1_log().replace("crc=0x0000beef", f"crc=0x{c0:08x}").replace("crc=0x0000cafe", f"crc=0x{c1:08x}")
            rc, out = self.run_b1(log, ["--gdi", d])
            self.assertEqual(rc, 0, out)
            self.assertIn("PASS track 1: first 2 sector CRC(s) = the local copy's", out)
            rc, out = self.run_b1(log.replace(f"crc=0x{c1:08x}", "crc=0x00000001"), ["--gdi", d])
            self.assertEqual(rc, 1)
            self.assertIn("FAIL track 1: first 2 sector CRC(s) = the local copy's: differ at [1]", out)

    def test_no_gdi_in_01_is_a_warning(self):
        """The user's card: 01 holds only GDmenu's CDI."""
        import tempfile
        head = bytes((i * 13) & 0xFF for i in range(64 * 512))
        crc = zlib.crc32(head)
        log = b1_log()
        old = log[log.index("[INFO ] PF b1 gdi"):log.index("[INFO ] PF b1 ps k=0")]
        new = ("[INFO ] PF b1 gdi r=2 (no .GDI in 01)" + chr(10)
               + f"[INFO ] PF b1 cdi r=0 name=GDMENU~1.CDI size=1234567 blocks=64 crc=0x{crc:08x}" + chr(10))
        log = log.replace(old, new)
        rc, out = self.run_b1(log)
        self.assertEqual(rc, 0, out)
        self.assertNotIn("FAIL", out)
        self.assertIn("WARN GDI in 01: no .GDI in 01 (GDI sector CRCs skipped)", out)
        self.assertIn("INFO CDI in 01: GDMENU~1.CDI 1234567 B, first 64 blocks", out)
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "GDMENU~1.CDI"), "wb") as f:
                f.write(head + bytes(1000))
            rc, out = self.run_b1(log, ["--gdi", d])
            self.assertEqual(rc, 0, out)
            self.assertIn("PASS CDI GDMENU~1.CDI: first 64 blocks = the local copy's", out)

    def test_refused_arm(self):
        text = ("[INFO ] CPU Booted!!!\n[ERROR] PF not armed (GPBR3=0x00000000): write PFGO over SWD and reset\n"
                "[INFO ] PF b1 end why=1 tripped=false ncfg_low=false cd=false ns=true restored=true\n")
        rc, out = self.run_b1(text)
        self.assertEqual(rc, 1)
        self.assertIn("FAIL arm consumed", out)
        self.assertIn("FAIL end: the run's own verdict: not armed", out)


# ---- ps-run6h (B3): a GDI served from the SD card ----------------------------------------------

B3_FW = [os.path.join(HERE, "..", "..", "..", "mcu", "netgd", "src", n) for n in ("pinfind_run6h.rs", "pinfind_run6h_dma.rs")]


def b3_make_gdi(d):
    """A tiny GDI with the B0 layout (made here: patterns only, no disc data): T1 data 2048 at 0, T2 audio
    at 450, T3 data 2352 raw at 45000 (Mode 1 header + data), T4 audio, T5 data 2048 ending at LBA 549150."""
    t5 = 549150 - 5
    trk = [(1, 0, 4, 2048, "track01.iso", 4), (2, 450, 0, 2352, "track02.raw", 2), (3, 45000, 4, 2352, "track 03.bin", 20),
           (4, t5 - 151, 0, 2352, "track04.raw", 1), (5, t5, 4, 2048, "TRACK05.ISO", 5)]
    with open(os.path.join(d, "disc.gdi"), "w", encoding="latin-1", newline="\r\n") as f:
        f.write(f"{len(trk)}\n")
        for no, lba, ctrl, ss, name, n in trk:
            q = f'"{name}"' if " " in name else name
            f.write(f"{no} {lba} {ctrl} {ss} {q} 0\n")
    for no, lba, ctrl, ss, name, n in trk:
        with open(os.path.join(d, name), "wb") as f:
            for k in range(n):
                body = bytes(((no * 7 + k * 13 + i) & 0xFF) for i in range(2048))
                if ss == 2352:
                    f.write(b"\x00" + b"\xff" * 10 + b"\x00" + bytes([0, 2, k & 0xFF, 1]) + body + b"\x55" * 288)
                else:
                    f.write(body)
    return trk


def b3_log(gdi_dir, bad_crc=False, res=0, smc_bad=0):
    t = psmodel.parse_table_b3()
    R, C = t["R"], t["C"]
    trk = psmodel.gdi_local_b3(gdi_dir)
    lines = ["[INFO ] CPU Booted!!!", "[INFO ] PF var=0x00000000", "[INFO ] PF armed: GPBR3 was PFGO, now PFRN (0x4e524650); one run",
             "[INFO ] PF b3 var raw=0x00000000 eff=0x00305000 dir=1 ps=4 smc=true",
             "[INFO ] PF b3 sd r=0 cd=false hc=true blocks=249737216 bus4=true hz=12000000 ms=420",
             "[INFO ] PF b3 fat r=0 spc=64 root=2",
             "[INFO ] PF b3 bit found=true size=87019 ext=1 mapped=true ck=1 crc=0xafef43f9 ok=true"]
    for x in trk:
        lines.append(f"[INFO ] PF b3 trk n={x['no']} lba={x['lba']} ctrl={x['ctrl']} ss={x['ss']} found=true size={x['size']} "
                     f"count={x['count']} file={x['file']}")
    lines.append(f"[INFO ] PF b3 gdi r=0 dir=1 size=150 ntrk=5 nt=5 boot=45000 lead=549150")
    lines.append("[INFO ] PF r4 load r=1 clk=696135 pred=696135 dok=true bytes=87019 pad=0 stop=0 rest=0 rc=1 extra=512 "
                 "xc=1 hold_us=1 tripped=false htrip=false ms=760 meas=true line=3 post=[0]")
    lines.append("[INFO ] PF r6 tests ab=0 done=255 stage=4 ncmd=0 nref=24 werr=0 wslot=0 wval=0x0000 wseen=0x0000 mode=1 "
                 "unst=0 tb=true us=1")
    # GET_TOC area 1 as command 7, its reply's CRC.
    toc = psmodel.gdi_toc_b3(trk, 1)
    lines.append("[INFO ] PF r6b pkt k=7 t=100 tok=0x0700 tries=1 w=[160, 0, 0, 0, 0] lvl=6 pk=[276, 408, 0, 0, 0, 0] pu=0x00 "
                 "lend=0 s1=0x0080 ans=2 s1a=0x0058 hwa=0x0700 irq_us=14000 c24=0x0010 rt=0x00")
    lines.append(f"[INFO ] PF e2 x k=7 a=3 why=0 st=0x0f rt=0x00 blk=1 n=408 ck=0x00000000 crc=0x{zlib.crc32(toc):08x} "
                 "hd=[0, 0, 0, 0, 0] irq=14000 sec=0x0082 push_us=1 drain_us=1 rds=204")
    reads = [(45150, 7), (45157, 9), (45166, 1), (549150 - 5 + 150, 5)]
    for i, (fad, cnt) in enumerate(reads):
        w = [0] * t["NR"]
        w[R["K"]], w[R["FAD"]], w[R["CNT"]], w[R["PUSHED"]] = 10 + i, fad, cnt, cnt * 1024
        w[R["NCHUNK"]] = (cnt * 1024 + 4079) // 4080
        w[R["NSMC"]] = w[R["NCHUNK"]]
        data = psmodel.gdi_sectors_b3(trk, fad, cnt)
        w[R["CRC"]] = zlib.crc32(data) ^ (1 if bad_crc and i == 3 else 0)
        w[R["W0"]] = data[0] | data[1] << 8
        w[R["RES"]] = res if i == 3 else 0
        lines.append(f"[INFO ] PF b3 rd k={10 + i} fad={fad} cnt={cnt} res={w[R['RES']]} t=1 ms=2 smc=1 bb=0")
        lines.append(f"[INFO ] PF b3 r i={i} w=[{', '.join(map(str, w))}]")
    c = [0] * t["NC"]
    c[C["NCMD"]], c[C["NREAD"]], c[C["NREAD_OK"]], c[C["WHY"]], c[C["NPUSHBAD"]] = 40, 4, 4, 2, smc_bad
    lines.append(f"[INFO ] PF b3 sum var=0x00000000 c=[{', '.join(map(str, c))}]")
    return "\n".join(lines) + "\n"


class B3(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = self.tmp.name
        b3_make_gdi(self.dir)

    def tearDown(self):
        self.tmp.cleanup()

    def run_b3(self, text, strict=True, gdi=True):
        import io
        from contextlib import redirect_stdout
        path = os.path.join(self.dir, "run.log")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = psmodel.main(["--run6", "--log", path] + (["--gdi", self.dir] if gdi else []) + (["--strict"] if strict else []))
        return rc, buf.getvalue()

    def test_table_and_variant(self):
        t = psmodel.parse_table_b3()
        self.assertEqual(t["VH_KNOWN"], 0x7F7FFF33)  # B5: bit 13 VH_GDEMU
        self.assertEqual(t["NR"], 23)
        self.assertEqual(psmodel.variant_b3(t, 0), (True, 1, 4, True, 0x00305000))
        ok, d, ps, smc, e = psmodel.variant_b3(t, 42 << 24 | 2 << 20 | 1 << 17 | 1 << 12)
        self.assertEqual((ok, d, ps, smc, e & (1 << 12)), (True, 42, 2, False, 0))
        for v in (2, 100 << 24, 5 << 20, 1 << 7, 1 << 31):
            self.assertFalse(psmodel.variant_b3(t, v)[0], hex(v))

    def test_gdi_model(self):
        trk = psmodel.gdi_local_b3(self.dir)
        self.assertEqual([x["count"] for x in trk], [4, 2, 20, 1, 5])
        # T3 (2352): the data after the 16-byte header; T5 at FAD >= 450000.
        d = psmodel.gdi_sectors_b3(trk, 45151, 1)
        self.assertEqual(d[:3], bytes(((3 * 7 + 13 + i) & 0xFF) for i in range(3)))
        self.assertIsNone(psmodel.gdi_sectors_b3(trk, 45170, 1))
        self.assertIsNone(psmodel.gdi_sectors_b3(trk, 45168, 3))
        self.assertEqual(len(psmodel.gdi_sectors_b3(trk, 549295, 5)), 5 * 2048)
        toc = psmodel.gdi_toc_b3(trk, 1)
        self.assertEqual(toc[8:12], bytes([0x41, 0x00, 0xB0, 0x5E]))
        self.assertEqual(toc[404:408], bytes([0x41, 0x08, 0x61, 0xB4]))
        self.assertEqual(psmodel.gdi_toc_b3(trk, 0)[396:402], bytes([0x41, 1, 0, 0, 0x01, 2]))

    def test_run_passes(self):
        rc, out = self.run_b3(b3_log(self.dir))
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS B3 M4: a read at FAD >= 450000 (1ST_READ) served: yes", out)
        self.assertIn("PASS tracks = the local copy (--gdi)", out)
        self.assertIn("PASS cmd 7 GET_TOC area 1: CRC-32 = the GDI's TOC", out)
        self.assertIn("CRC-32 = the local GDI's sectors", out)
        self.assertNotIn("FAIL", out)

    def test_bad_crc_fails(self):
        rc, out = self.run_b3(b3_log(self.dir, bad_crc=True))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL read 3", out)

    def test_ended_read_and_smc_fallback(self):
        rc, out = self.run_b3(b3_log(self.dir, res=1, smc_bad=1))
        self.assertEqual(rc, 0, out)
        self.assertIn("WARN read 3", out)
        self.assertIn("WARN SMC push mismatch", out)
        self.assertIn("INFO B3 M4", out)
        rc, out = self.run_b3(b3_log(self.dir, res=2))
        self.assertEqual(rc, 1, out)
        self.assertIn("SD read failed", out)

    def test_without_gdi(self):
        rc, out = self.run_b3(b3_log(self.dir), gdi=False)
        self.assertEqual(rc, 0, out)
        self.assertNotIn("CRC-32 = the local", out)

    def test_firmware_lines_carry_the_keys(self):
        src = ""
        for p in B3_FW:
            with open(p, encoding="utf-8") as f:
                src += f.read()
        fmts = {}
        for tag, f in re.findall(r'"PF b3 (\w+) ([^"]*)"', src):
            fmts[tag] = fmts.get(tag, "") + " " + f
        need = {"var": ("raw", "eff", "dir", "ps", "smc"), "sd": ("r", "hc", "bus4", "hz"), "fat": ("r",),
                "bit": ("ok", "size", "crc"), "trk": ("n", "lba", "ctrl", "ss", "found", "count", "file"),
                "gdi": ("r", "dir", "nt", "boot", "lead"), "rd": ("fad", "cnt", "res"), "r": ("i", "w"),
                "sum": ("c",)}
        pin = os.path.join(HERE, "..", "..", "..", "mcu", "netgd", "src", "pinfind.rs")
        with open(pin, encoding="utf-8") as f:
            for tag, fm in re.findall(r'"PF b3 (\w+) ([^"]*)"', f.read()):
                fmts[tag] = fmts.get(tag, "") + " " + fm
        for tag, keys in need.items():
            self.assertIn(tag, fmts, tag)
            for k in keys:
                self.assertRegex(fmts[tag], rf"(^|\s){k}=", f"{tag}: {k}")


B4_FW = [os.path.join(HERE, "..", "..", "..", "mcu", "netgd", "src", n) for n in ("b4.rs", "b4_card.rs", "b4_srv.rs")]


def b4_log(gdi_dir, bad_crc=False, res=0, esc=0, stop=None, toc_bad=False):
    """A synthetic B4 boot log in the firmware's formats (b4*.rs): the card, v55p, up, commands, reads."""
    t = psmodel.parse_table_b4()
    t3 = psmodel.parse_table_b3()
    R, C, img = t3["R"], t["C"], t["IMAGE"]
    trk = psmodel.gdi_local_b3(gdi_dir)
    lines = ["[INFO ] CPU Booted!!!",
             f"[INFO ] PF b4 cfg len={img['len']} ck={img['cksum']} crc=0x{t['IMAGE_CRC32']:08x} done={img['done_clk']} "
             "dir=12 def=12 host=false t2=false nop_abrt=false gpbr4=0x00000000 gpbr5=0x00000000",
             f"[INFO ] PF b4 boot btn_lows=0 esc={1 if esc == 1 else 0}"]
    if esc == 1:
        lines.append("[INFO ] PF b4 end esc=1 ab=0 trip=0 tripped=false ncfg_low=false cd=false ns=true gpbr4=0x4e523442 t=60")
        return "\n".join(lines) + "\n"
    lines += ["[INFO ] PF b4 sd r=0 cd=false hc=true blocks=249737216 bus4=true hz=12000000 ms=420",
              "[INFO ] PF b4 fat r=0 spc=64 root=2",
              f"[INFO ] PF b4 bit found=true size={img['len']} ext=1 mapped=true ck={img['cksum']} "
              f"crc=0x{t['IMAGE_CRC32']:08x} ok=true"]
    for x in trk:
        lines.append(f"[INFO ] PF b4 trk n={x['no']} lba={x['lba']} ctrl={x['ctrl']} ss={x['ss']} found=true "
                     f"size={x['size']} count={x['count']} file={x['file']}")
    lines.append("[INFO ] PF b4 gdi r=0 dir=12 size=150 ntrk=5 nt=5 boot=45000 lead=549150")
    lines.append(f"[INFO ] PF b4 ps r=1 clk={img['done_clk']} pred={img['done_clk']} dok=true bytes={img['len']} pad=0 "
                 "rest=25 rc=1 extra=512 xc=1 line=3 tripped=false ms=730 ok=true")
    lines.append("[INFO ] PF b4 up ms=190 rdy=176 st=0x03b0 lv2=0x0032 act=0x00b2 secnr=0x1482 d15=0 rst=0 mis=0")
    toc = psmodel.gdi_toc_b3(trk, 1)
    crc = zlib.crc32(toc) ^ (1 if toc_bad else 0)
    lines.append("[INFO ] PF b4 x k=0 t=2100 w0=0x00a0 pk=[0, 0, 0, 0, 0, 0] a=0 st=0x0f rt=0x00 n=0 "
                 "ck=0x50000000 crc=0x00000000 irq=40 sec=0x1482")
    lines.append(f"[INFO ] PF b4 x k=1 t=2200 w0=0x00a0 pk=[276, 408, 0, 0, 0, 0] a=3 st=0x0f rt=0x00 n=408 "
                 f"ck=0x00000000 crc=0x{crc:08x} irq=40 sec=0x1482")
    reads = [(45150, 7), (45157, 9), (549150 - 5 + 150, 5)]
    for i, (fad, cnt) in enumerate(reads):
        w = [0] * t3["NR"]
        w[R["K"]], w[R["FAD"]], w[R["CNT"]], w[R["PUSHED"]] = 2 + i, fad, cnt, cnt * 1024
        w[R["NCHUNK"]] = (cnt * 1024 + 4079) // 4080
        w[R["NSMC"]] = w[R["NCHUNK"]]
        data = psmodel.gdi_sectors_b3(trk, fad, cnt)
        w[R["CRC"]] = zlib.crc32(data) ^ (1 if bad_crc and i == 2 else 0)
        w[R["RES"]] = res if i == 2 else 0
        lines.append(f"[INFO ] PF b4 x k={2 + i} t=3000 w0=0x01a0 pk=[36, 0, 0, 0, 0, 0] a=6 st=0x0f rt=0x00 "
                     f"n={cnt * 2048} ck=0x00000000 crc=0x{w[R['CRC']]:08x} irq=40 sec=0x1481")
        lines.append(f"[INFO ] PF b4 r i={i} w=[{', '.join(map(str, w))}]")
    c = [0] * t["NC"]
    c[C["NCMD"]], c[C["NREAD"]], c[C["NREAD_OK"]] = 5, 3, 3
    lines.append(f"[INFO ] PF b4 sum ntot=5 reads=3 done=3 dmarq=true secnr=0x1481 head=549315 c=[{', '.join(map(str, c))}]")
    if stop is not None:
        lines.append(f"[ERROR] PF b4 stop ab={stop} trip=0 mode=1 dphase=false t=9000")
        lines.append("[INFO ] PF b4 end esc=0 ab=1 trip=0 tripped=false ncfg_low=true cd=false ns=false gpbr4=0x4c463442 t=9001")
    return "\n".join(lines) + "\n"


class B4(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = self.tmp.name
        b3_make_gdi(self.dir)

    def tearDown(self):
        self.tmp.cleanup()

    def run_b4(self, text, strict=True, gdi=True):
        import io
        from contextlib import redirect_stdout
        path = os.path.join(self.dir, "run.log")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = psmodel.main(["--b4", "--log", path] + (["--gdi", self.dir] if gdi else []) + (["--strict"] if strict else []))
        return rc, buf.getvalue()

    def test_table(self):
        t = psmodel.parse_table_b4()
        self.assertEqual(t["IMAGE"]["len"], 82818)
        self.assertEqual(t["IMAGE"]["cksum"], 373157603)
        self.assertEqual(t["IMAGE_CRC32"], 0xBD73A0C7)
        self.assertEqual(t["IMAGE"]["done_clk"], t["IMAGE"]["hdr_bits"] - 17)
        self.assertEqual(t["NC"], 23)
        self.assertEqual(t["MARK_RUN"].to_bytes(4, "little"), b"B4RN")
        self.assertEqual(t["GPBR_STATE"], 0x400E12A0)
        self.assertEqual(t["GPBR_HOST"], 0x400E12A4)
        # The escape / stop names cover every code.
        for k, v in t.items():
            if k.startswith("ESC_") and v:
                self.assertIn(v, psmodel.ESC_B4, k)
            if k.startswith("AB_") and v:
                self.assertIn(v, psmodel.AB_B4, k)

    def test_boot_passes(self):
        rc, out = self.run_b4(b4_log(self.dir))
        self.assertEqual(rc, 0, out)
        self.assertIn("PASS B4: a read at FAD >= 450000 (1ST_READ) served: yes", out)
        self.assertIn("PASS cmd 1 GET_TOC area 1: CRC-32 = the GDI's TOC", out)
        self.assertIn("PASS tracks = the local copy (--gdi)", out)
        self.assertIn("PASS g1gate_p up", out)
        self.assertNotIn("FAIL", out)

    def test_bad_crc_and_toc_fail(self):
        rc, out = self.run_b4(b4_log(self.dir, bad_crc=True))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL read 2", out)
        rc, out = self.run_b4(b4_log(self.dir, toc_bad=True))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL cmd 1 GET_TOC", out)

    def test_host_end_is_a_warning(self):
        rc, out = self.run_b4(b4_log(self.dir, res=1))
        self.assertEqual(rc, 0, out)
        self.assertIn("WARN read 2", out)
        self.assertIn("INFO B4: a read", out)

    def test_escape_and_stop_fail(self):
        rc, out = self.run_b4(b4_log(self.dir, esc=1))
        self.assertEqual(rc, 1, out)
        self.assertIn("B4RN", out)
        rc, out = self.run_b4(b4_log(self.dir, stop=1))
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL the service did not stop: ab=1 (g1gate_p fault", out)

    def test_firmware_lines_carry_the_keys(self):
        src = ""
        for p in B4_FW:
            with open(p, encoding="utf-8") as f:
                src += f.read()
        fmts = {}
        for tag, f in re.findall(r'"PF b4 (\w+) ([^"]*)"', src):
            fmts[tag] = fmts.get(tag, "") + " " + f
        need = {"cfg": ("len", "ck", "crc", "done", "dir", "def", "host", "t2", "nop_abrt", "gpbr4"),
                "boot": ("btn_lows", "esc"), "sd": ("r", "hc", "bus4", "hz", "blocks", "ms"), "fat": ("r",),
                "bit": ("ok", "size", "crc"), "trk": ("n", "lba", "ctrl", "ss", "found", "count", "file"),
                "gdi": ("r", "dir", "nt", "boot", "lead"), "ps": ("r", "clk", "dok", "ok", "ms"),
                "up": ("ms", "st", "lv2", "act", "secnr"), "x": ("k", "w0", "pk", "a", "st", "n", "crc", "irq"),
                "r": ("i", "w"), "sum": ("c",), "stop": ("ab", "trip", "t"), "end": ("esc", "ab", "gpbr4"),
                "rstn": ("n", "t")}
        for tag, keys in need.items():
            self.assertIn(tag, fmts, tag)
            for k in keys:
                self.assertRegex(fmts[tag], rf"(^|\s){k}=", f"{tag}: {k}")

class B4Prev(unittest.TestCase):
    """--b4-prev: the record a fresh boot writes (psload tests/b4.rs prev_record: CRC 0x4f39536b)."""

    def test_decode(self):
        t = psmodel.parse_table_b4()
        self.assertEqual(t["PREV_ADDR"], 0x20083F00)
        w = [0] * t["P_NW"]
        w[0] = int.from_bytes(b"B4PV", "little")
        w[1] = 1 | t["P_NW"] << 16
        w[t["P_BOOT"]], w[t["P_RSTC"]], w[t["P_GPBR4"]], w[t["P_PHASE"]] = 1, 0x400, t["MARK_RUN"], 1
        w[-1] = 0x4F39536B
        txt = "0x20083f00: " + " ".join(f"{x:08x}" for x in w)
        r = dict(psmodel.decode_b4_prev(t, psmodel.prev_words_b4(txt)))
        self.assertTrue(r["crc"].startswith("ok"))
        self.assertIn("user (NRST)", r["reset cause (RSTC_SR)"])
        self.assertIn("MARK_RUN", r["GPBR4 / GPBR5 at boot"])
        w[5] ^= 1
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertTrue(r["crc"].startswith("BAD"))
        log = "PF b4 prev w=[" + ", ".join(str(x) for x in w) + "]"
        self.assertEqual(psmodel.prev_words_b4(log), w)

    def test_b7v13_recovery_stack_and_sd(self):
        """b7v13 (B7 §2.8): the recovery reset's GPBR4 word and end, the stack mark (P_PHASE 31:16), the SD
        recoveries (P_SD 31:16). Words as psload tests/b7rob.rs builds them."""
        import zlib
        t = psmodel.parse_table_b4()
        self.assertEqual((t["END_REC"], t["FW_REC"], t["REC_MAX"], t["RSTTYP_SOFT"]), (6, 9, 3, 3))
        self.assertEqual(psmodel.REC_MAX_B4, t["REC_MAX"])
        w = [0] * t["P_NW"]
        w[0] = int.from_bytes(b"B4PV", "little")
        w[1] = 1 | t["P_NW"] << 16
        mark = 0xC4 << 24 | (~2 & 0xF) << 20 | 2 << 16 | 151  # rec_mark(2, 151)
        w[t["P_BOOT"]], w[t["P_RSTC"]], w[t["P_GPBR4"]] = 3, 3 << 8, mark
        w[t["P_PHASE"]] = 4 | 1 << 10 | 5512 << 16
        w[t["P_SD"]] = 1 | 3 << 16 | 7 << 24
        w[t["P_END"]] = 8 << 8 | 8 << 16 | 6 << 24
        w[-1] = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in w[:-1])) & 0xFFFFFFFF
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertTrue(r["crc"].startswith("ok"))
        self.assertIn("recovery reset 2 of 3, folder 151", r["GPBR4 / GPBR5 at boot"])
        self.assertNotIn("NOT taken", r["GPBR4 / GPBR5 at boot"])
        self.assertEqual(r["stack high-water (b7v13)"], "5512 bytes used")
        self.assertIn("serving (R14 low, groups on); GET_TOC answered", r["phase"])
        self.assertEqual(r["SD recovery (b7v13)"], "re-inits 3, read retries 7")
        self.assertIn("SD init", r)
        self.assertTrue(r["end"].startswith("b7v13 recovery reset"))
        self.assertIn("ab=8", r["end"])
        # A power-on boot that found the word: not taken.
        self.assertIn("NOT taken", psmodel.decode_b4_rec_mark(mark, 0))
        # Malformed words are not recovery words.
        for v in (0, 0xFFFFFFFF, mark ^ 1 << 20, mark ^ 1 << 16, 0xC4 << 24 | 0xF << 20, t["MARK_RUN"],
                  0xC4 << 24 | (~4 & 0xF) << 20 | 4 << 16 | 5):
            self.assertIsNone(psmodel.decode_b4_rec_mark(v))
        # An older record (bits 31:16 zero) still reads as before.
        w[t["P_PHASE"]], w[t["P_SD"]] = 4, 1
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertEqual(r["stack high-water (b7v13)"], "not measured")
        self.assertEqual(r["SD recovery (b7v13)"], "re-inits 0, read retries 0")

    def test_flash_page(self):
        """b4v4's flash page (psload::b4::FR_*, indices pinned in tests/b4.rs flash_record)."""
        t = psmodel.parse_table_b4()
        self.assertEqual((t["AB_QUIESCE"], t["AB_AUTOQ"], t["FR_NW"]), (17, 18, 64))
        w = [0] * t["P_NW"]
        w[0] = int.from_bytes(b"B4PV", "little")
        w[1] = 1 | t["P_NW"] << 16
        w[t["P_BOOT"]], w[t["P_RSTC"]], w[t["P_GPBR4"]], w[t["P_PHASE"]] = 1, 0x400, t["MARK_RUN"], 1
        w[-1] = 0x4F39536B
        tr = [0xFFFFFFFF] * 32
        tr[0], tr[1], tr[2] = psmodel.FR_MAGIC_B4, 1 | 64 << 16, 3
        tr[3] = 3 | 0 << 8 | 17 << 16 | 1 << 24
        tr[4], tr[5], tr[6], tr[7], tr[8], tr[9], tr[10] = 61234, 0x2, 0x6, 0x0, 0x0, 0x100, 0x4C463442
        page = w + tr
        page[63] = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in page[:63])) & 0xFFFFFFFF
        r = dict(psmodel.decode_b4_flash(page))
        self.assertIn("crc ok", r["flash trailer"])
        self.assertIn("quiesce (button)", r["written because"])
        self.assertEqual(r["flash seq (writes ever)"], "3")
        self.assertIn("PA1=1", r["C-1 before nCONFIG low"])
        self.assertIn("CONF_DONE=0", r["C-1 100 ms after"])
        self.assertIn("idle high", r["button"])
        self.assertNotIn("GDEMU.INI (b7v4)", r)
        # b7v4: FR_BTN bits 24..31 (psload::b7ini::fr_ini).
        p2 = list(page)
        p2[41] = 0x100 | 1 << 24 | 1 << 25 | 1 << 26 | 1 << 27 | 2 << 28
        p2[63] = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in p2[:63])) & 0xFFFFFFFF
        g = dict(psmodel.decode_b4_flash(p2))["GDEMU.INI (b7v4)"]
        for s_ in ("found", "armed", "= reset_goto", "fallback", "reset switches 2"):
            self.assertIn(s_, g)
        txt = "0x0009ff00: " + " ".join(f"{x:08x}" for x in page)
        self.assertEqual(psmodel.prev_words_b4(txt), page)
        self.assertEqual(psmodel.main_b4_prev(t, page), 0)

    def test_b6v6_modeerr_decode(self):
        """b6v6: word 29 = an ab 5 site, or the soft-miss tally (MS_SOFT) of live FIFO-level reads."""
        t = psmodel.parse_table_b4()
        self.assertEqual(t["MS_SOFT"], psmodel.MS_SOFT_B4)
        for k in ("MS_WRAP_ID", "MS_WRAP_VER", "MS_CORE_ID", "MS_WRD", "MS_WLIVE", "MS_CRD"):
            self.assertIn(t[k], psmodel.MS_SITE_B4, k)
        self.assertEqual(psmodel.decode_b4_modeerr(0), "none")
        r = psmodel.decode_b4_modeerr(t["MS_CRD"] | 0x18 << 8 | 0x1203 << 16)
        self.assertEqual(r, "core read at slot 0x18 (host Status / AltStatus reads), last value 0x1203")
        r = psmodel.decode_b4_modeerr(t["MS_SOFT"] | 0x0A << 8 | 37 << 16)
        self.assertIn("no ab 5 stop", r)
        self.assertIn(": 37, the last at slot 0x0a (read FIFO level)", r)
        w = [0] * t["P_NW"]
        w[0] = int.from_bytes(b"B4PV", "little")
        w[1] = 1 | t["P_NW"] << 16
        w[t["P_END"]] = 2 << 24 | 18 << 8
        w[t["P_MODEERR"]] = t["MS_SOFT"] | 0x0B << 8 | 2 << 16
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertIn("2, the last at slot 0x0b (write FIFO level)", r["B5 ab 5 cause"])

    def test_b6v7_modeerr_sites(self):
        """b6v7: the three ab 5 returns that recorded nothing before have sites (MS_ST_WRAP / MS_UP_ID / MS_UP_READY)."""
        t = psmodel.parse_table_b4()
        self.assertEqual((t["MS_ST_WRAP"], t["MS_UP_ID"], t["MS_UP_READY"]), (8, 9, 10))
        for k in ("MS_ST_WRAP", "MS_UP_ID", "MS_UP_READY"):
            self.assertIn(t[k], psmodel.MS_SITE_B4, k)
        self.assertNotIn(t["MS_SOFT"], psmodel.MS_SITE_B4)
        self.assertEqual(psmodel.decode_b4_modeerr(t["MS_ST_WRAP"] | 0x02 << 8 | 0x003E << 16),
                         "health: wrapper status without ST_WRAP at wrapper 0x02 (status), last value 0x003e")
        self.assertEqual(psmodel.decode_b4_modeerr(t["MS_UP_ID"] | 0x8C << 8 | 0xFFFF << 16),
                         "up: core ID check at slot 0x8c (device 1 ID), last value 0xffff")
        self.assertEqual(psmodel.decode_b4_modeerr(t["MS_UP_ID"] | 0x00 << 8 | 0x0001 << 16),
                         "up: core ID check at slot 0x00 (HW), last value 0x0001")
        self.assertEqual(psmodel.decode_b4_modeerr(t["MS_UP_READY"] | 0x01 << 8 | 0x0080 << 16),
                         "up: post-reset Status wait at slot 0x01 (STATUS), last value 0x0080")
        # The CD-DA level's soft misses (b6v7 reads slot 30 live).
        r = psmodel.decode_b4_modeerr(t["MS_SOFT"] | 0x1E << 8 | 3 << 16)
        self.assertIn(": 3, the last at slot 0x1e (CD-DA FIFO level)", r)

    def test_b6v3_progress_and_reasons(self):
        """b6v3: P_PROG (word 30), the HardFault PC, FW_UP / FW_FAULT / FW_TRIP / FW_RSTRUN."""
        t = psmodel.parse_table_b4()
        self.assertEqual((t["P_PROG"], t["FW_UP"], t["FW_FAULT"], t["FW_TRIP"], t["FW_RSTRUN"]), (30, 5, 6, 7, 8))
        for k, v in t.items():
            if k.startswith("PG_"):
                self.assertIn(v, psmodel.PG_B4, k)
        w = [0] * t["P_NW"]
        w[0] = int.from_bytes(b"B4PV", "little")
        w[1] = 1 | t["P_NW"] << 16
        w[t["P_PROG"]] = t["PG_PADS"] | 1 << 8 | (0x8000 | 0b01011) << 16
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertIn("step 12: up: pad check done", r["b6v3 progress"])
        self.assertIn("from the bring-up", r["b6v3 progress"])
        self.assertIn("CDCLK moves, SCK moves, SDAT low, LRCK moves, EMPH low", r["b6v3 progress"])
        self.assertIn("B5 ab 5 cause", r)
        w[t["P_PROG"]] = t["PG_GRP"]
        w[t["P_END"]] = 4 << 24 | 13 << 8
        w[t["P_MODEERR"]] = 0x00081234
        r = dict(psmodel.decode_b4_prev(t, w))
        self.assertEqual(r["HardFault PC (b6v3)"], "0x00081234")
        self.assertIn("at the first CD_PLAY; no pad check", r["b6v3 progress"])
        self.assertIn("none", psmodel.decode_b4_prog(0))
        # b6v4: the CD-DA format step (bits 15:9 = step + 1); anchors as common/psload/tests/cdda.rs.
        tab = psmodel.fmt_table_b6()
        self.assertEqual(len(tab), 84)
        self.assertEqual(len(set(tab)), 84)
        self.assertEqual(tab[:8], [0x0000, 0x0001, 0x0006, 0x0002, 0x0005, 0x0003, 0x0007, 0x0004])
        self.assertEqual((tab[16], tab[23], tab[27], tab[28], tab[47], tab[48], tab[83]),
                         (0x0020, 0x0013, 0x0081, 0x3C20, 0x2223, 0x5020, 0xFF21))
        self.assertEqual((t["PROG_FMT_SHIFT"], t["PROG_FMT_PIN"]), (9, 127))
        self.assertNotIn("CD-DA format", psmodel.decode_b4_prog(t["PG_PADS"] | 1 << 8))
        r = psmodel.decode_b4_prog(t["PG_CMD1"] | 1 << 8 | (2 + 1) << 9 | 0x800F << 16)
        self.assertIn("step 15: first command taken", r)
        self.assertIn("CD-DA format step 2 (seconds 8..12 of a play from step 0): 0x0006 I2S, LRCK inverted", r)
        self.assertIn("SDAT moves", r)
        r = psmodel.decode_b4_prog(t["PG_CMD1"] | (44 + 1) << 9)
        self.assertIn("step 44 (seconds 176..180", r)
        self.assertIn("0x2220 right-justified (v55p), FPGA tone; balls SCK<-LRCK SDAT<-SDAT LRCK<-SCK EMPH<-EMPH", r)
        self.assertIn("pinned", psmodel.decode_b4_prog(t["PG_CMD1"] | 127 << 9))
        # b6v7: the default format (psload::cdda::FMT_DEFAULT, asserted 0x0000 there, v55r);
        # b6v5 / b6v6's 0x0500 (FMT_V55Q, v55q).
        with open(os.path.join(HERE, "..", "..", "..", "common", "psload", "src", "cdda.rs"), encoding="utf-8") as f:
            src = f.read()
        self.assertIn(f"assert!(FMT_DEFAULT == 0x{psmodel.FMT_DEFAULT_B6:04x})", src)
        self.assertIn(f"assert!(FMT_V55Q == 0x{psmodel.FMT_V55Q_B6:04x})", src)
        self.assertEqual(psmodel.FMT_DEFAULT_B6, 0)
        self.assertEqual(psmodel.describe_fmt_b6(psmodel.FMT_DEFAULT_B6), "right-justified (v55p)")
        self.assertEqual(psmodel.describe_fmt_b6(psmodel.FMT_V55Q_B6),
                         "right-justified (v55p); balls SCK<-SDAT SDAT<-SCK LRCK<-LRCK EMPH<-EMPH")
        self.assertIn(psmodel.FMT_V55Q_B6 | 0x20, tab, "the sweep tried it with the FPGA tone")
        r = psmodel.decode_b4_prog(t["PG_CMD1"] | 127 << 9)
        self.assertIn("b6v7+: 0x0000 right-justified (v55p) on v55r", r)
        self.assertIn("b6v5 / b6v6: 0x0500 right-justified (v55p); balls SCK<-SDAT", r)
        tr = [0xFFFFFFFF] * 32
        tr[0], tr[1], tr[2] = psmodel.FR_MAGIC_B4, 1 | 64 << 16, 9
        tr[3] = 8 | 1 << 8 | 1 << 24
        tr[4], tr[5], tr[6], tr[7], tr[8], tr[9], tr[10] = 1040, 0x200, int.from_bytes(b"RSTC", "little"), 0, 0, 0x100, t["MARK_RUN"]
        page = w + tr
        page[63] = zlib.crc32(b"".join(x.to_bytes(4, "little") for x in page[:63])) & 0xFFFFFFFF
        r = dict(psmodel.decode_b4_flash(page))
        self.assertIn("reset while a run was going", r["written because"])
        self.assertIn("watchdog", r["the reset that cut the run"])
        for fw, s in ((5, "early record"), (6, "fault"), (7, "trip")):
            page[35] = fw | 1 << 24
            self.assertIn(s, dict(psmodel.decode_b4_flash(page))["written because"])



if __name__ == "__main__":
    unittest.main()
