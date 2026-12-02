#!/usr/bin/env python3
"""Simulation tests for the CDDA serialiser (hw/cdda.py).

Run from the fpga/amaranth directory:

    amaranth_env/bin/python3 test_cdda.py

Two clocks: `sync` at 48 MHz for the MCU-facing FIFO, `audio` at
11.2896 MHz for the serialiser. The receiver model below samples SDAT on
each SCK rising edge, exactly as the AICA would, and reassembles frames.
"""

import os
import sys

from amaranth import *
from amaranth.sim import Simulator

from hw.fifo import resolve_target
from hw import cdda as C
from hw.cdda import CDDAOutput
from hw.OpenGDEMU import OpenGDEMUCore


class Harness(Elaboratable):
    """CDDAOutput with the `audio` domain created for it."""

    def __init__(self):
        self.dut = CDDAOutput(depth=16)

    def elaborate(self, platform):
        m = Module()
        m.domains.audio = ClockDomain("audio", reset_less=True)
        m.submodules.dut = self.dut
        return m


async def ctrl_write(ctx, dut, value):
    ctx.set(dut.ctrl_wdata, value)
    ctx.set(dut.ctrl_we, 1)
    await ctx.tick()
    await ctx.tick()
    ctx.set(dut.ctrl_we, 0)
    await ctx.tick()


async def push(ctx, dut, word):
    ctx.set(dut.push_data, word)
    ctx.set(dut.push, 1)
    await ctx.tick()
    ctx.set(dut.push, 0)
    await ctx.tick()


async def capture_frame(ctx, dut):
    """Wait for the next LRCK rising edge, then collect 64 SDAT bits
    (sampled on SCK rising edges). Returns (left, right, lrck_bits)."""
    # Align to the start of a frame: LRCK low -> high.
    while ctx.get(dut.lrck):
        await ctx.tick("audio")
    while not ctx.get(dut.lrck):
        await ctx.tick("audio")
    bits = []
    lrcks = []
    prev_sck = ctx.get(dut.sck)
    while len(bits) < 64:
        await ctx.tick("audio")
        sck = ctx.get(dut.sck)
        if sck and not prev_sck:
            bits.append(ctx.get(dut.sdat))
            lrcks.append(ctx.get(dut.lrck))
        prev_sck = sck
    # Frame is [16 zero][16 left][16 zero][16 right], MSB first.
    assert bits[0:16] == [0] * 16, f"left pad not zero: {bits[0:16]}"
    assert bits[32:48] == [0] * 16, f"right pad not zero: {bits[32:48]}"
    left = int("".join(str(b) for b in bits[16:32]), 2)
    right = int("".join(str(b) for b in bits[48:64]), 2)
    return left, right, lrcks


async def tb_serialiser(ctx, dut):
    # Disabled: clocks run, data is silence.
    l, r, lrcks = await capture_frame(ctx, dut)
    assert (l, r) == (0, 0), f"silence expected while disabled, got {l:#x} {r:#x}"
    assert lrcks[:32] == [1] * 32 and lrcks[32:] == [0] * 32, "LRCK: high for left, low for right"

    # Enable, queue two stereo pairs.
    await ctrl_write(ctx, dut, 0x01)
    for w in (0x1234, 0xABCD, 0x8000, 0x7FFF):
        await push(ctx, dut, w)
    assert ctx.get(dut.level) in (2, 3, 4)  # the prefetch may already have taken a pair

    frames = []
    for _ in range(4):
        l, r, _ = await capture_frame(ctx, dut)
        frames.append((l, r))
    # The first captured frame may still be the silent one that was in
    # flight when we pushed; the two data pairs must follow in order.
    i = frames.index((0x1234, 0xABCD))
    assert frames[i + 1] == (0x8000, 0x7FFF), f"frames: {[(hex(a), hex(b)) for a, b in frames]}"
    # Then the FIFO is dry: silence, and the underflow flag/counter say so.
    assert frames[i + 2] == (0, 0), f"frames: {[(hex(a), hex(b)) for a, b in frames]}"
    await ctx.tick()
    st = ctx.get(dut.ctrl_rdata)
    assert st & 0x03 == 0x03, f"expected enable|underflow, got {st:#x}"
    assert (st >> 8) >= 1, f"underflow count missing: {st:#x}"
    assert ctx.get(dut.level) == 0

    # Clearing the flag resets the counter; disabling silences.
    await ctrl_write(ctx, dut, 0x03)
    await ctx.tick()
    assert ctx.get(dut.ctrl_rdata) == 0x0001, f"got {ctx.get(dut.ctrl_rdata):#x}"
    await push(ctx, dut, 0x0101)
    await push(ctx, dut, 0x0202)
    await ctrl_write(ctx, dut, 0x04)  # flush: enable bit written 0 too
    await ctx.tick()
    assert ctx.get(dut.level) == 0, "flush should empty the FIFO"
    assert ctx.get(dut.ctrl_rdata) & 1 == 0


async def tb_odd_word_waits_for_pair(ctx, dut):
    """A lone left word must not be sent until its right word arrives."""
    await ctrl_write(ctx, dut, 0x01)
    await push(ctx, dut, 0x4444)
    l, r, _ = await capture_frame(ctx, dut)
    l2, r2, _ = await capture_frame(ctx, dut)
    assert (l, r) == (0, 0) and (l2, r2) == (0, 0)
    assert ctx.get(dut.level) == 1
    await push(ctx, dut, 0x5555)
    got = [await capture_frame(ctx, dut) for _ in range(3)]
    assert any(g[:2] == (0x4444, 0x5555) for g in got), got


# -- Slot 33: the serial format (v55q) -----------------------------------------

async def fmt_write(ctx, dut, value):
    ctx.set(dut.ctrl_wdata, value)
    ctx.set(dut.fmt_we, 1)
    await ctx.tick()
    await ctx.tick()
    ctx.set(dut.fmt_we, 0)
    await ctx.tick()


async def capture_fmt(ctx, dut, fmt, sck=None, sdat=None, lrck=None):
    """One frame as a receiver built for `fmt` sees it: SDAT sampled on the
    SCK edge it does not change on, from the LRCK edge that starts the left
    half. Returns (bits, lrck_bits). `sck` / `sdat` / `lrck` pick the wires
    (default: the generated signals)."""
    sck = dut.sck if sck is None else sck
    sdat = dut.sdat if sdat is None else sdat
    lrck = dut.lrck if lrck is None else lrck
    left = 0 if fmt & C.FMT_LRCK_INV else 1
    edge = 0 if fmt & C.FMT_SCK_INV else 1       # level after the sampling edge
    n = 32 if fmt & 3 == C.FMT_JUST_SLOT16 else 64
    while ctx.get(lrck) == left:
        await ctx.tick("audio")
    while ctx.get(lrck) != left:
        await ctx.tick("audio")
    bits, lrcks = [], []
    prev = ctx.get(sck)
    while len(bits) < n:
        await ctx.tick("audio")
        v = ctx.get(sck)
        if v == edge and prev != edge:
            bits.append(ctx.get(sdat))
            lrcks.append(ctx.get(lrck))
        prev = v
    return bits, lrcks


def decode_fmt(bits, fmt):
    """(left, right) and the padding bits of a frame captured for `fmt`."""
    just = fmt & 3
    half = len(bits) // 2
    first = {C.FMT_JUST_RIGHT: 16, C.FMT_JUST_LEFT: 0, C.FMT_JUST_I2S: 1, C.FMT_JUST_SLOT16: 0}[just]
    out, pad = [], []
    for h in (0, 1):
        b = bits[h * half:(h + 1) * half]
        d = b[first:first + 16]
        if fmt & C.FMT_LSB_FIRST:
            d = d[::-1]
        out.append(int("".join(str(x) for x in d), 2))
        pad += b[:first] + b[first + 16:]
    return out[0], out[1], pad


async def frames_fmt(ctx, dut, fmt, count, **wires):
    got = []
    for _ in range(count):
        bits, lrcks = await capture_fmt(ctx, dut, fmt, **wires)
        l, r, pad = decode_fmt(bits, fmt)
        assert not any(pad), f"fmt {fmt:#x}: padding not zero: {bits}"
        half = len(bits) // 2
        left = 0 if fmt & C.FMT_LRCK_INV else 1
        assert lrcks == [left] * half + [1 - left] * half, f"fmt {fmt:#x}: LRCK {lrcks}"
        got.append((l, r))
    return got


FMT_CASES = [
    just | (C.FMT_LRCK_INV if li else 0) | (C.FMT_SCK_INV if si else 0) | (C.FMT_LSB_FIRST if lsb else 0)
    for just in range(4) for li in (0, 1) for si in (0, 1) for lsb in (0, 1)
]


async def tb_formats(ctx, dut):
    """Every justification / LRCK / SCK edge / bit order: a receiver built
    for the format gets the pushed pairs, in order, padding zero."""
    assert ctx.get(dut.fmt_rdata) == 0
    await ctrl_write(ctx, dut, 0x01)
    for n, fmt in enumerate(FMT_CASES):
        await fmt_write(ctx, dut, fmt)
        assert ctx.get(dut.fmt_rdata) == fmt
        # Let the frame in flight at the change go by.
        await frames_fmt_settle(ctx, dut, fmt)
        a = (0x8001 + 0x1357 * n) & 0xFFFF
        pairs = [(a, a ^ 0xFFFF), (0x4000 | n, 0x0002 + n), (0xFFFE - n, 0x8000)]
        for l, r in pairs:
            await push(ctx, dut, l)
            await push(ctx, dut, r)
        got = await frames_fmt(ctx, dut, fmt, 6)
        assert pairs[0] in got, f"fmt {fmt:#x}: {[(hex(x), hex(y)) for x, y in got]}"
        i = got.index(pairs[0])
        assert got[i:i + 3] == pairs, f"fmt {fmt:#x}: {[(hex(x), hex(y)) for x, y in got]}"
        await ctrl_write(ctx, dut, 0x03)


async def frames_fmt_settle(ctx, dut, fmt):
    for _ in range(2):
        await capture_fmt(ctx, dut, fmt)


async def tb_format_rates(ctx, dut):
    """SCK periods a frame: 64 (xtal / 4), 32 with 16-bit slots (xtal / 8);
    the frame is 256 xtal ticks either way."""
    for fmt, per in ((0, 4), (C.FMT_JUST_LEFT, 4), (C.FMT_JUST_I2S, 4), (C.FMT_JUST_SLOT16, 8)):
        await fmt_write(ctx, dut, fmt)
        await frames_fmt_settle(ctx, dut, fmt)
        ticks = rises = lr = 0
        prev_s, prev_l = ctx.get(dut.sck), ctx.get(dut.lrck)
        for _ in range(256 * 4):
            await ctx.tick("audio")
            s, l = ctx.get(dut.sck), ctx.get(dut.lrck)
            rises += s and not prev_s
            lr += l and not prev_l
            prev_s, prev_l = s, l
            ticks += 1
        assert rises == 4 * 256 // per, f"fmt {fmt:#x}: {rises} SCK in 4 frames"
        assert lr == 4, f"fmt {fmt:#x}: {lr} LRCK periods in 1024 ticks"


async def tb_format_default_is_v55p(ctx, dut):
    """Slot 33 never written: the stream is iceGDROM's, bit for bit (the
    old receiver), the balls carry their own signals, EMPH low and driven."""
    await ctrl_write(ctx, dut, 0x01)
    for w in (0x1234, 0xABCD):
        await push(ctx, dut, w)
    got = [(await capture_frame(ctx, dut))[:2] for _ in range(3)]
    assert (0x1234, 0xABCD) in got, got
    for _ in range(600):
        await ctx.tick("audio")
        b = ctx.get(dut.ball)
        assert b & 1 == ctx.get(dut.sck) and (b >> 1) & 1 == ctx.get(dut.sdat)
        assert (b >> 2) & 1 == ctx.get(dut.lrck) and (b >> 3) & 1 == 0
        assert ctx.get(dut.ball_oe) == 0xF


async def tb_ball_orders(ctx, dut):
    """All 24 orders of the four signals on the four balls: each ball
    carries the signal the selector names; a receiver wired to the balls
    that carry SCK / SDAT / LRCK gets the data; EMPH's level and enable
    follow its ball."""
    import itertools
    await ctrl_write(ctx, dut, 0x01)
    for n, order in enumerate(itertools.permutations(range(4))):
        emph = (0, C.FMT_EMPH_HIGH, C.FMT_EMPH_Z)[n % 3]
        fmt = C.fmt_sel(order) | emph | (C.FMT_JUST_LEFT if n & 1 else 0)
        if order == (0, 1, 2, 3):
            assert fmt & 0xFF00 == 0
        await fmt_write(ctx, dut, fmt)
        for _ in range(40):
            await ctx.tick("audio")
            b = ctx.get(dut.ball)
            sig = [ctx.get(dut.sck), ctx.get(dut.sdat), ctx.get(dut.lrck), 1 if emph == C.FMT_EMPH_HIGH else 0]
            for ball in range(4):
                assert (b >> ball) & 1 == sig[order[ball]], f"order {order} ball {ball}"
            oe = ctx.get(dut.ball_oe)
            want = 0xF & ~(1 << order.index(C.SIG_EMPH)) if emph == C.FMT_EMPH_Z else 0xF
            assert oe == want, f"order {order} emph {emph:#x}: oe {oe:#x}"
        wires = {name: dut.ball[order.index(sig)]
                 for name, sig in (("sck", C.SIG_SCK), ("sdat", C.SIG_SDAT), ("lrck", C.SIG_LRCK))}
        pair = (0x9000 + n, 0x0A00 + n)
        await push(ctx, dut, pair[0])
        await push(ctx, dut, pair[1])
        got = await frames_fmt(ctx, dut, fmt, 4, **wires)
        assert pair in got, f"order {order}: {got}"
        await ctrl_write(ctx, dut, 0x03)


async def tb_tone(ctx, dut):
    """The test tone: +-0x2000 on both channels, 50 frames a half period,
    with the output disabled and the FIFO untouched; no underflow counted."""
    await push(ctx, dut, 0x1111)
    await push(ctx, dut, 0x2222)
    for fmt in (C.FMT_TONE, C.FMT_TONE | C.FMT_JUST_I2S | C.FMT_LRCK_INV):
        await fmt_write(ctx, dut, fmt)
        await frames_fmt_settle(ctx, dut, fmt)
        got = await frames_fmt(ctx, dut, fmt, 2 * C.TONE_HALF_FRAMES + 20)
        assert set(got) == {(C.TONE_HI, C.TONE_HI), (C.TONE_LO, C.TONE_LO)}, set(got)
        runs, prev, n = [], got[0], 0
        for g in got:
            if g == prev:
                n += 1
            else:
                runs.append(n)
                prev, n = g, 1
        assert runs[1:] and all(r == C.TONE_HALF_FRAMES for r in runs[1:]), runs
    assert ctx.get(dut.level) == 2
    assert ctx.get(dut.ctrl_rdata) == 0, f"got {ctx.get(dut.ctrl_rdata):#x}"
    # Tone off: silence again (disabled), then the queued pair once enabled.
    await fmt_write(ctx, dut, 0)
    await frames_fmt_settle(ctx, dut, 0)
    assert (await frames_fmt(ctx, dut, 0, 1)) == [(0, 0)]
    await ctrl_write(ctx, dut, 0x01)
    got = await frames_fmt(ctx, dut, 0, 3)
    assert (0x1111, 0x2222) in got, got


# -- The 6.0 board: v55q / v55r wrappers ---------------------------------------

async def tb_board_v55r(ctx, dut):
    """A receiver wired as the AICA is on the 6.0 board (`C.BOARD_AICA`,
    HW 2026-12-02) behind each wrapper (`C.WRAP_V55Q` / `C.WRAP_V55R`): v55r
    plays at slot 33 = 0 (reset, the firmware's default from b6v7), v55q at
    0x0500 (b6v5 / b6v6); the crossed pairs put data, not the bit clock, on
    the AICA's SCK."""
    assert C.fmt_sel((C.SIG_SDAT, C.SIG_SCK, C.SIG_LRCK, C.SIG_EMPH)) == 0x0500
    await ctrl_write(ctx, dut, 0x01)
    cases = [("v55r", C.WRAP_V55R, 0x0000, True), ("v55q", C.WRAP_V55Q, 0x0500, True),
             ("v55r", C.WRAP_V55R, 0x0500, False), ("v55q", C.WRAP_V55Q, 0x0000, False)]
    for n, (name, wrap, sel, plays) in enumerate(cases):
        wires = {sig: dut.ball[wrap[ball]] for sig, ball in C.BOARD_AICA.items()}
        # Bit clock check with the test tone (data never all-zero): 64 rises
        # a frame on the AICA's SCK only when the pairing is right.
        await fmt_write(ctx, dut, sel | C.FMT_TONE)
        await frames_fmt_settle(ctx, dut, 0)
        rises, prev = 0, ctx.get(wires["sck"])
        for _ in range(256 * 4):
            await ctx.tick("audio")
            v = ctx.get(wires["sck"])
            rises += v and not prev
            prev = v
        if plays:
            assert rises == 4 * 64, f"{name} {sel:#06x}: {rises} SCK rises in 4 frames"
        else:
            assert rises <= 16, f"{name} {sel:#06x}: {rises} rises on the AICA's SCK (a clock?)"
            continue
        # The FIFO's samples, decoded by the AICA-wired receiver.
        await fmt_write(ctx, dut, sel)
        await frames_fmt_settle(ctx, dut, 0)
        pair = (0x7A00 + n, 0x85FF - n)
        await push(ctx, dut, pair[0])
        await push(ctx, dut, pair[1])
        got = await frames_fmt(ctx, dut, sel, 4, **wires)
        assert pair in got, f"{name} {sel:#06x}: {got}"
        await ctrl_write(ctx, dut, 0x03)


# -- Top-level register decode ------------------------------------------------

async def top_mcu_write(ctx, core, addr, data):
    ctx.set(core.io_MCU_CS, 1)
    ctx.set(core.io_MCU_ADDR, addr)
    ctx.set(core.io_MCU_DATA_IN, data)
    ctx.set(core.io_MCU_WR, 1)
    await ctx.tick()
    await ctx.tick()
    ctx.set(core.io_MCU_WR, 0)
    await ctx.tick()
    ctx.set(core.io_MCU_CS, 0)
    await ctx.tick()


async def top_mcu_read(ctx, core, addr):
    ctx.set(core.io_MCU_CS, 1)
    ctx.set(core.io_MCU_ADDR, addr)
    ctx.set(core.io_MCU_RD, 1)
    await ctx.tick()
    await ctx.tick()
    value = ctx.get(core.io_MCU_DATA_OUT)
    ctx.set(core.io_MCU_RD, 0)
    await ctx.tick()
    ctx.set(core.io_MCU_CS, 0)
    await ctx.tick()
    return value


async def tb_top_level_slots(ctx, core):
    ctx.set(core.io_MCU_BS, 0b11)
    ctx.set(core.io_IDE_CSn, 0b11)
    # Let the post-reset counters settle (they don't matter here).
    for _ in range(40):
        await ctx.tick()
    assert await top_mcu_read(ctx, core, 29) == 0
    assert await top_mcu_read(ctx, core, 30) == 0
    # Pushes land in the audio FIFO, not the IDE read FIFO.
    for w in (1, 2, 3, 4):
        await top_mcu_write(ctx, core, 31, w)
    assert await top_mcu_read(ctx, core, 30) == 4, "audio level"
    assert await top_mcu_read(ctx, core, 10) == 0, "IDE read FIFO must be untouched"
    # Secondary window (addr bit 7) does not reach the audio block.
    await top_mcu_write(ctx, core, 0x80 | 31, 9)
    assert await top_mcu_read(ctx, core, 30) == 4
    await top_mcu_write(ctx, core, 29, 0x01)
    assert await top_mcu_read(ctx, core, 29) & 1 == 1
    # Prefetch takes one pair as soon as enabled.
    for _ in range(4):
        await ctx.tick()
    assert await top_mcu_read(ctx, core, 30) == 2
    await top_mcu_write(ctx, core, 29, 0x04)
    assert await top_mcu_read(ctx, core, 30) == 0
    # Slot 33: the format register, primary window only; the ball ports
    # and the enables follow it.
    assert await top_mcu_read(ctx, core, 33) == 0
    assert ctx.get(core.io_DC_AUDIO_OE) == 0xF and ctx.get(core.io_DC_EMPH) == 0
    await top_mcu_write(ctx, core, 0x80 | 33, 0xFFFF)
    assert await top_mcu_read(ctx, core, 33) == 0
    assert await top_mcu_read(ctx, core, 0x80 | 33) == 0
    v = C.FMT_JUST_I2S | C.FMT_LRCK_INV | C.FMT_EMPH_HIGH
    await top_mcu_write(ctx, core, 33, v)
    assert await top_mcu_read(ctx, core, 33) == v
    assert await top_mcu_read(ctx, core, 29) == 0, "slot 33 must not write slot 29"
    assert ctx.get(core.io_DC_EMPH) == 1 and ctx.get(core.io_DC_AUDIO_OE) == 0xF
    await top_mcu_write(ctx, core, 33, C.FMT_EMPH_Z)
    assert ctx.get(core.io_DC_AUDIO_OE) == 0x7
    # EMPH undriven and moved to the SCK ball: that ball's enable goes.
    await top_mcu_write(ctx, core, 33, C.FMT_EMPH_Z | C.fmt_sel((3, 1, 2, 0)))
    assert ctx.get(core.io_DC_AUDIO_OE) == 0xE
    await top_mcu_write(ctx, core, 29, 0x01)
    assert await top_mcu_read(ctx, core, 33) == C.FMT_EMPH_Z | C.fmt_sel((3, 1, 2, 0)), "slot 29 must not write slot 33"
    await top_mcu_write(ctx, core, 33, 0)
    assert ctx.get(core.io_DC_AUDIO_OE) == 0xF


def run_harness(name, tb):
    h = Harness()
    sim = Simulator(h)
    sim.add_clock(1 / 48e6, domain="sync")
    sim.add_clock(1 / 11.2896e6, domain="audio")

    async def wrapper(ctx):
        await tb(ctx, h.dut)

    sim.add_testbench(wrapper)
    os.makedirs("vcd", exist_ok=True)
    with sim.write_vcd(f"vcd/{name}.vcd"):
        sim.run()


def run_top(name, tb):
    core = OpenGDEMUCore()
    sim = Simulator(core)
    sim.add_clock(1 / 48e6, domain="sync")

    # The core's audio domain is clocked from a port, so toggle that.
    async def audio_clock(ctx):
        while True:
            ctx.set(core.io_AUDIO_CLK, 1)
            await ctx.delay(0.5 / 11.2896e6)
            ctx.set(core.io_AUDIO_CLK, 0)
            await ctx.delay(0.5 / 11.2896e6)

    sim.add_process(audio_clock)

    async def wrapper(ctx):
        await tb(ctx, core)

    sim.add_testbench(wrapper)
    os.makedirs("vcd", exist_ok=True)
    with sim.write_vcd(f"vcd/{name}.vcd"):
        sim.run()


TESTS = [
    ("cdda_serialiser", run_harness, tb_serialiser),
    ("cdda_odd_word_waits_for_pair", run_harness, tb_odd_word_waits_for_pair),
    ("cdda_format_default_is_v55p", run_harness, tb_format_default_is_v55p),
    ("cdda_formats", run_harness, tb_formats),
    ("cdda_format_rates", run_harness, tb_format_rates),
    ("cdda_ball_orders", run_harness, tb_ball_orders),
    ("cdda_tone", run_harness, tb_tone),
    ("cdda_board_v55r", run_harness, tb_board_v55r),
    ("cdda_top_level_slots", run_top, tb_top_level_slots),
]


def main() -> None:
    # Which FIFO memory style is under test: set NETGD_FPGA_TARGET=ag16k
    # to run the same suite against the block-RAM build (hw/fifo.py).
    print(f"FPGA target: {resolve_target()}")
    failures = 0
    for name, runner, tb in TESTS:
        try:
            runner(name, tb)
            print(f"  ok    {name}")
        except AssertionError as e:
            print(f"  FAIL  {name}: {e}")
            failures += 1
    if failures:
        print(f"\n{failures} test(s) failed")
        sys.exit(1)
    print(f"\nall {len(TESTS)} test(s) passed")


if __name__ == "__main__":
    main()
