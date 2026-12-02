"""CDDA digital audio output.

The GD-ROM hands the AICA a serial PCM stream on three pins: SCK (bit
clock), LRCK (channel select) and SDAT (data), with CDCLK (33.8688 MHz)
alongside as the audio master clock. The bit format below is the one the
iceGDROM project reverse-engineered from a real drive and ships in
`digital_sound_output.v`:

  * SCK = 64 x 44.1 kHz = 2.8224 MHz, i.e. the 11.2896 MHz audio xtal / 4
  * one 64-bit frame per stereo sample pair; LRCK is high for the first 32
    bits (left) and low for the last 32 (right)
  * each 32-bit half is 16 zero bits followed by the 16-bit sample, MSB
    first (right-justified in the slot)
  * SDAT and LRCK change on the falling edge of SCK

Samples arrive from the MCU as 16-bit words in a small FIFO in the 48 MHz
`sync` domain, in the order they sit in a raw 2352-byte audio sector: left,
right, left, right ... (little-endian words, so the SMC halfword write
carries a whole sample). The serialiser lives in the `audio` domain
(CLK_11_2896_MHz); a toggle handshake carries one stereo pair across per
frame. When the FIFO cannot supply a pair, the frame is sent as silence and
a sticky underflow flag (plus a counter) is raised for the firmware to log.

MCU window (primary device, decoded in ide_device.py):

  slot 29  control/status
             write: bit 0 = enable output, bit 1 = clear underflow flag and
                    counter, bit 2 = flush the FIFO
             read:  bit 0 = enable, bit 1 = underflow (sticky),
                    bits 15:8 = silent frames inserted since last clear
                    (saturating)
  slot 30  FIFO level in words (read only)
  slot 31  sample push (write only): one PCM word per write, L then R
  slot 33  serial format (read / write, v55q; 0 at reset = the format
           above, so a firmware that never writes it gets v55p's stream)
             bits 1:0  justification
                         0 = right-justified, 16 zero bits then the sample
                             (64 SCK a frame; iceGDROM's format)
                         1 = left-justified, the sample then 16 zero bits
                         2 = I2S, as 1 but one SCK later (the MSB on the
                             second bit after the LRCK edge)
                         3 = 16-bit slots: 32 SCK a frame, no padding,
                             SCK = 1.4112 MHz (xtal / 8)
             bit 2     LRCK inverted (1 = low for left)
             bit 3     SCK inverted (1 = SDAT / LRCK change on the rising
                       edge)
             bit 4     LSB first
             bit 5     test tone: a 441 Hz square at -12 dBFS on both
                       channels instead of the FIFO's samples. Needs no
                       enable; with the output enabled the FIFO is still
                       drained (and underflows counted) at the usual
                       rate, so the firmware's position keeps moving
             bits 7:6  EMPH: 0 = driven low, 1 = driven high, 2 / 3 = not
                       driven (hi-Z)
             bits 9:8, 11:10, 13:12, 15:14
                       what the SCK / SDAT / LRCK / EMPH ball carries:
                       the 2-bit signal number (0 SCK, 1 SDAT, 2 LRCK,
                       3 EMPH) XOR the ball's own number, so 0 = every
                       ball its own signal. `fmt_sel(order)` below.

           The "SCK ball" here is the core's io_DC_SCK port, i.e. g1gate
           ball 20 in v55q and ball 21 in v55r (below): the selectors are
           relative to the wrapper's order.

The GDEMU 6.0 board (HW 2026-12-02, docs/research/ag16k-ps-runs-20261124.md
section 45): the v5.5 T144 table's SCK ball (A3, g1gate ball 20) is wired to
the AICA's SDAT and its SDAT ball (B3, ball 21) to the AICA's SCK. v55q
(fpga/v55q-ep2c5) feeds ball 20 + n from the core's ball n, so it plays only
with slot 33 = 0x0500 (SCK / SDAT selectors swapped). v55r (fpga/v55r-ep2c5)
feeds ball 20 from ball[1] and ball 21 from ball[0] (value and enable), so
slot 33 = 0 plays. `BOARD_AICA`, `WRAP_V55Q`, `WRAP_V55R` below; the core is
the same for both.

SCK and LRCK free-run regardless of enable, like a real drive; with the
output disabled SDAT carries zeros.

The format bits are written in the `sync` domain and read by the
serialiser in the `audio` domain without a synchroniser: they are levels
the firmware changes a few times a run; a frame or two around a change
may be garbage.
"""

from amaranth import *

from .fifo import make_fifo, resolve_target


# 3 M4Ks worth of 16-bit words (768 x 16 = 12288 bits): 384 stereo pairs,
# 8.7 ms of audio. The rest of the block RAM is taken by the IDE FIFOs; the
# firmware keeps this topped up from a SysTick hook so the deadline is soft.
AUDIO_FIFO_DEPTH = 768

# Slot 33 fields.
FMT_JUST_RIGHT = 0
FMT_JUST_LEFT = 1
FMT_JUST_I2S = 2
FMT_JUST_SLOT16 = 3
FMT_LRCK_INV = 1 << 2
FMT_SCK_INV = 1 << 3
FMT_LSB_FIRST = 1 << 4
FMT_TONE = 1 << 5
FMT_EMPH_HIGH = 1 << 6
FMT_EMPH_Z = 2 << 6
# Signal / ball numbers of the selector fields.
SIG_SCK, SIG_SDAT, SIG_LRCK, SIG_EMPH = range(4)
# The test tone: +-0x2000, toggling every 50 frames (441 Hz).
TONE_HALF_FRAMES = 50
TONE_HI = 0x2000
TONE_LO = 0xE000


# The 6.0 board: which g1gate audio ball (0 = ball 20 / A3, 1 = 21 / B3,
# 2 = 22 / F3, 3 = 23 / D8) each AICA input is wired to (HW 2026-12-02).
BOARD_AICA = {"sck": 1, "sdat": 0, "lrck": 2}
# The wrappers: for each g1gate audio ball (0..3 as above), the core ball
# port (`ball` bit / io_DC_SCK, SDAT, LRCK, EMPH) that drives it.
WRAP_V55Q = (0, 1, 2, 3)
WRAP_V55R = (1, 0, 2, 3)


def fmt_sel(order) -> int:
    """Bits 15:8 of slot 33 for `order`: the signal each ball carries, in
    ball order (SCK, SDAT, LRCK, EMPH). `fmt_sel((0, 1, 2, 3))` is 0."""
    v = 0
    for ball, sig in enumerate(order):
        v |= ((sig ^ ball) & 3) << (8 + 2 * ball)
    return v


class CDDAOutput(Elaboratable):
    def __init__(self, depth: int = AUDIO_FIFO_DEPTH,
                 target: str | None = None):
        self.depth = depth
        # FIFO memory style; see hw/fifo.py. None = $NETGD_FPGA_TARGET.
        self.target = resolve_target(target)

        # MCU side (sync domain).
        self.ctrl_we = Signal()
        self.ctrl_wdata = Signal(16)
        self.ctrl_rdata = Signal(16)
        self.level = Signal(16)
        self.push = Signal()
        self.push_data = Signal(16)

        # Slot 33 (sync domain).
        self.fmt_we = Signal()
        self.fmt_rdata = Signal(16)

        # Dreamcast side (audio domain): the three signals as generated ...
        self.sck = Signal()
        self.sdat = Signal()
        self.lrck = Signal()
        # ... and what goes to the SCK / SDAT / LRCK / EMPH balls (bit 0..3)
        # after slot 33's selectors, with each ball's output enable (off
        # only for the ball carrying an undriven EMPH).
        self.ball = Signal(4)
        self.ball_oe = Signal(4)

        # Simulation visibility: frames handed to the serialiser.
        self.frames = Signal(16)

    def elaborate(self, platform):
        m = Module()

        # ----- MCU-facing state (sync) ------------------------------------
        enable = Signal()
        underflow = Signal()
        uf_count = Signal(8)
        clear = Signal()

        fifo = make_fifo(m, "fifo", width=16, depth=self.depth,
                         clear=clear, target=self.target)
        m.d.comb += [
            fifo.w_en.eq(self.push),
            fifo.w_data.eq(self.push_data),
            fifo.r_en.eq(0),
            self.level.eq(fifo.level),
            self.ctrl_rdata[0].eq(enable),
            self.ctrl_rdata[1].eq(underflow),
            self.ctrl_rdata[8:].eq(uf_count),
            clear.eq(self.ctrl_we & self.ctrl_wdata[2]),
        ]
        with m.If(self.ctrl_we):
            m.d.sync += enable.eq(self.ctrl_wdata[0])
            with m.If(self.ctrl_wdata[1]):
                m.d.sync += [underflow.eq(0), uf_count.eq(0)]

        # Slot 33. The data bus is shared with slot 29's.
        fmt = Signal(16)
        with m.If(self.fmt_we):
            m.d.sync += fmt.eq(self.ctrl_wdata)
        m.d.comb += self.fmt_rdata.eq(fmt)
        just = fmt[0:2]
        lrck_inv = fmt[2]
        sck_inv = fmt[3]
        lsb_first = fmt[4]
        tone = fmt[5]
        emph_hi = fmt[6]
        emph_z = fmt[7]

        # Next stereo pair, prefetched from the FIFO so it is ready the
        # moment the serialiser asks. Low half = left, high half = right.
        pair = Signal(32)
        pair_valid = Signal()
        fetch_second = Signal()
        # Register the serialiser reads at frame start. It is rewritten
        # within a few sync cycles of the request and then sits still for
        # the remaining ~22 us of the frame, so the audio side always
        # samples a long-settled value.
        pair_out = Signal(32)

        # Frame-start request from the audio domain: a toggle, synchronised.
        req_a = Signal()
        req_sync = Signal(3)
        m.d.sync += req_sync.eq(Cat(req_a, req_sync[:-1]))
        req_edge = req_sync[1] ^ req_sync[2]

        with m.If(req_edge):
            m.d.sync += [
                pair_out.eq(Mux(pair_valid, pair, 0)),
                pair_valid.eq(0),
                fetch_second.eq(0),
                self.frames.eq(self.frames + 1),
            ]
            with m.If(enable & ~pair_valid):
                m.d.sync += underflow.eq(1)
                with m.If(uf_count != 0xFF):
                    m.d.sync += uf_count.eq(uf_count + 1)
        with m.Elif(enable & ~pair_valid):
            with m.If(~fetch_second):
                # Only start once both words are there so left/right never
                # get out of step across an underflow.
                with m.If(fifo.level >= 2):
                    m.d.comb += fifo.r_en.eq(1)
                    m.d.sync += [
                        pair[:16].eq(fifo.r_data),
                        fetch_second.eq(1),
                    ]
            with m.Else():
                m.d.comb += fifo.r_en.eq(1)
                m.d.sync += [
                    pair[16:].eq(fifo.r_data),
                    pair_valid.eq(1),
                    fetch_second.eq(0),
                ]
        with m.If(~enable):
            m.d.sync += [pair_valid.eq(0), fetch_second.eq(0)]

        # ----- Serialiser (audio) -----------------------------------------
        # A frame is always 256 xtal ticks (44.1 kHz). With 64 SCK a frame
        # phase[1:0] divides the xtal by 4 for SCK and phase[7:2] is the
        # bit index; with 32 (16-bit slots) phase[2:0] divides by 8 and
        # phase[7:3] is the bit index.
        # Starts at -1 so the very first edge is a proper frame start.
        phase = Signal(8, init=0xFF)
        nxt = Signal(8)
        # The pair going out: low half = left, high half = right.
        cur = Signal(32)
        m.d.comb += nxt.eq(phase + 1)

        slot16 = Signal()
        bit_ev = Signal()       # SCK's (uninverted) falling edge
        chan = Signal()         # 1 = right
        k = Signal(5)           # bit within the channel's half
        frame_start = Signal()
        m.d.comb += slot16.eq(just == FMT_JUST_SLOT16)
        with m.If(slot16):
            m.d.comb += [
                bit_ev.eq(nxt[:3] == 0),
                chan.eq(nxt[7]),
                k.eq(nxt[3:7]),
            ]
        with m.Else():
            m.d.comb += [
                bit_ev.eq(nxt[:2] == 0),
                chan.eq(nxt[7]),
                k.eq(nxt[2:7]),
            ]
        m.d.comb += frame_start.eq(nxt == 0)
        m.d.audio += [
            phase.eq(nxt),
            self.sck.eq(Mux(slot16, nxt[2], nxt[1]) ^ sck_inv),
        ]

        # Test tone (audio domain): a square, both channels.
        tone_cnt = Signal(range(TONE_HALF_FRAMES))
        tone_hi = Signal()
        tone_word = Signal(16)
        m.d.comb += tone_word.eq(Mux(tone_hi, TONE_HI, TONE_LO))

        # The frame's pair: latched at the frame start, and used from that
        # same edge on (left-justified and 16-bit-slot frames put the first
        # sample bit there).
        new = Signal(32)
        src = Signal(32)
        sample = Signal(16)
        m.d.comb += [
            new.eq(Mux(tone, Cat(tone_word, tone_word), pair_out)),
            src.eq(Mux(frame_start, new, cur)),
            sample.eq(Mux(chan, src[16:], src[:16])),
        ]
        # Which sample bit (0 = the first one out) this SCK carries, if any.
        idx = Signal(4)
        valid = Signal()
        km1 = Signal(5)
        m.d.comb += km1.eq(k - 1)
        with m.Switch(just):
            with m.Case(FMT_JUST_RIGHT):
                m.d.comb += [idx.eq(k[:4]), valid.eq(k[4])]
            with m.Case(FMT_JUST_LEFT):
                m.d.comb += [idx.eq(k[:4]), valid.eq(~k[4])]
            with m.Case(FMT_JUST_I2S):
                m.d.comb += [idx.eq(km1[:4]), valid.eq((k != 0) & ~km1[4])]
            with m.Case(FMT_JUST_SLOT16):
                m.d.comb += [idx.eq(k[:4]), valid.eq(1)]
        pick = Signal(4)
        m.d.comb += pick.eq(Mux(lsb_first, idx, ~idx))

        # Everything below lands on the same edge SCK falls on.
        with m.If(bit_ev):
            m.d.audio += [
                self.lrck.eq(~chan ^ lrck_inv),
                self.sdat.eq(valid & sample.bit_select(pick, 1)),
            ]
            with m.If(frame_start):
                # Frame start: latch the pair and ask for the next.
                m.d.audio += [
                    cur.eq(new),
                    req_a.eq(~req_a),
                ]
                with m.If(tone_cnt == TONE_HALF_FRAMES - 1):
                    m.d.audio += [tone_cnt.eq(0), tone_hi.eq(~tone_hi)]
                with m.Else():
                    m.d.audio += tone_cnt.eq(tone_cnt + 1)

        # ----- The balls ---------------------------------------------------
        # Ball b carries signal (selector b) ^ b; EMPH is a level.
        sigs = Array([self.sck, self.sdat, self.lrck, emph_hi])
        for b in range(4):
            sel = Signal(2, name=f"ball_sig{b}")
            m.d.comb += [
                sel.eq(fmt[8 + 2 * b:10 + 2 * b] ^ b),
                self.ball[b].eq(sigs[sel]),
                self.ball_oe[b].eq(~(emph_z & (sel == SIG_EMPH))),
            ]

        return m
