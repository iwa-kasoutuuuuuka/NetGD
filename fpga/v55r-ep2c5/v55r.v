// v55r: v55q (fpga/v55q-ep2c5/v55q.v) with the SCK / SDAT balls put right,
// 2026-12-02. One difference from v55q.v, nothing else (README.md here):
//  * HW 2026-12-02 (v55q + slot 33 = 0x0500, docs/research/
//    ag16k-ps-runs-20261124.md section 45): on the GDEMU 6.0 board the ball
//    the v5.5 T144 table calls SCK (A3, port DC_SCK, g1gate ball 20) is
//    wired to the AICA's SDAT and the one it calls SDAT (B3, port DC_SDAT,
//    ball 21) to the AICA's SCK. v55r feeds g1gate's ball 20 from the core's
//    SDAT output (io_DC_SDAT, value and enable) and ball 21 from its SCK
//    output, so slot 33 = 0 (reset) puts the bit clock on B3 and the data on
//    A3 and plays. The port names, the qsf (balls, IO standard, pull-ups,
//    bus hold, drive strengths) and g1gate_p.v are v55q's, byte for byte:
//    the same 24 balls are driven under the same guards; the collision
//    monitor still compares each ball's own pad with its own value. Slot
//    33's selectors (bits 15:8) are relative to the corrected order: the
//    core's "SCK ball" is now B3. 0x0500 (v55q's working value) swaps them
//    back and is silent on v55r. Module names v55q / v55q_sync -> v55r /
//    v55r_sync.
//
// --- v55q header (still true unless noted above) ---------------------
// v55q: v55p (branch fpga/v55p, fpga/v55p-ep2c5/v55p.v) for the B6 CD-DA
// format sweep, 2026-12-01. Differences from v55p.v, nothing else
// (README.md in this folder):
//  * the core is fpga/amaranth/out/OpenGDEMUCore.v with slot 33, the CD-DA
//    serial format register (fpga/amaranth/hw/cdda.py): justification,
//    LRCK / SCK polarity, bit order, a test tone, the EMPH level and which
//    of the four signals each of the SCK / SDAT / LRCK / EMPH balls
//    carries. The selection is made inside the core; its io_DC_SCK /
//    SDAT / LRCK / EMPH outputs are "what goes to that ball". Slot 33 = 0
//    (reset) is v55p's stream on v55p's balls;
//  * the core's io_DC_AUDIO_OE[3:0] replaces the constant 1s of the SCK /
//    SDAT / LRCK / EMPH balls in core_oe: all 1 unless slot 33 asks for an
//    undriven EMPH (then the ball carrying EMPH is released). CDCLK's
//    enable is the constant 1 it was.
// g1gate_p.v is v55p's file, byte for byte: the audio balls are driven
// only through group 6 (0xBE) under the same guards (R14, DC_RSTn, H16,
// the collision monitor on balls 19..23), VERSION stays 0x0002. Pins,
// pull-ups, drive strengths: v55p.qsf with the names changed.
//
// --- v55p header (still true unless noted above) ---------------------
// v55p: the production image of the v5.5 OpenGDEMU core on the GDEMU 6.0
// FPGA (EP2C5F256), boot phase B0 / B4 of docs/research/ag16k-boot-plan.md
// (stage0 tree), user decision U4 (2026-11-29). Differences from
// fpga/v55s-ep2c5/v55s.v, nothing else (README.md in this folder):
//  * g1gate.v -> g1gate_p.v: same guards (R14 master, DC_RSTn gating, H16
//    watchdog, collision monitor), no test pulse engine, no ~2.8 s group
//    expiry; groups survive a DC_RSTn pulse and come back when DC_RSTn is
//    high again (the MCU's enables are kept; R14 release clears them);
//  * MCU port: ADDR / D are frozen from the filtered strobe's first clock
//    through ONE clock after it ends (v55s: two). The core's FIFO push /
//    pop and slot writes all happen by then (push at the edge ending that
//    clock, which still samples the old value). With the extra clock gone
//    the next access's ADDR / D can be taken whenever the filter has seen
//    the gap between two strobes, so back-to-back SMC cycles work (v55s
//    needed >= ~3 clocks of filtered idle). The synchroniser and the
//    2-sample filter are v55s's, unchanged;
//  * pins, pull-ups and drive strengths: v55s.qsf unchanged
//    (tools/pinfind/ep2c5_v55s.csv).
//
// MCU SMC timing this image needs (MCK = 96 MHz, H16 = 48 MHz; derivation
// and the simulated floors in README.md, checked by tb/tb_v55p.v):
//  * NCS3 timed as NWE / NRD (same setup / pulse), cycles back to back OK;
//  * write: NWE low >= 5 MCK, NWE high between strobes (hold + next
//    setup) >= 5 MCK, D valid from the NWE fall to >= 9 MCK after it;
//    recommended NWE_SETUP 2 / NWE_PULSE 8 / NWE_CYCLE 16 (167 ns/word);
//  * read: NRD low >= 12 MCK, NRD high between strobes >= 6 MCK;
//    recommended NRD_SETUP 2 / NRD_PULSE 16 / NRD_CYCLE 24 (250 ns);
//  * the firmware's old 1 / 8 / 12 (83 ns / 125 ns) does NOT work: the
//    4-MCK gap is at the 2-sample filter's edge (pushes lost in tb) and
//    an 8-MCK read is too short;
//  * wrapper-mode command reads (N8 low): NRD low >= 3 H16 ticks with a
//    stable address, as v55g (the read timing above satisfies it).
//
// --- v55s header (still true unless noted above) ---------------------
// v55g: the v5.5 OpenGDEMU core on the GDEMU 6.0 FPGA (EP2C5F256), with
// every Dreamcast G1 output behind g1gate.v. Run B / C image of
// docs/research/ag16k-ps-plan-run4.md; map and safety design in
// docs/research/ep2c5-v55g.md. Pins: v55g.qsf, generated from
// tools/pinfind/ep2c5_padmap.csv by tools/pinfind/mk_v55g.py.
//
// Differences from fpga/src/OpenGDEMU.v (the v5.5 top), nothing else:
//  * every G1 output / bidir goes through g1gate (off at configuration);
//    the outputs are bidirectional so the pad input buffer gives readback;
//  * two new inputs (weak pull-up on): G_MASTERn (R14, MCU PA28; low =
//    outputs allowed) and G_WRAPn (N8, PA26; low = wrapper mode);
//  * in wrapper mode the MCU reads g1gate's read-only map and the core
//    never sees CS (no collision with the core map);
//  * the core is held in reset unless MCU_RSTn is high AND g1gate's
//    core_run bit (0 at configuration, set only by a command) is set;
//  * MCU_IRQn is driven only while core_run and not in wrapper mode;
//  * core_pll is gone (its output was unused in v5.5, Quartus removed it).
// The Amaranth core (fpga/amaranth/out/OpenGDEMUCore.v) is unchanged.
//
// v55s = v55g (fpga/v55g-ep2c5/v55g.v) with a hardened MCU -> core port;
// g1gate.v, every G1 path, pins and drive strengths are v55g's. v55g gave
// the core the raw, unsynchronised MCU pads: register slots latched D on
// every clock of cs & wr, and a slot-9 FIFO push fired on the clock after
// the (raw) strobe ended, using whatever ADDR / D the pads had then.
// Bit-banged writes were seen as 0x0000 or not at all. Here:
//  * NCS / NWE / NRE / G_WRAPn / MCU_RSTn: 2-FF synchroniser + one more
//    flop; the filtered level changes only when two successive
//    synchronised samples agree (a pulse < 1 clock, 20.8 ns, is never
//    seen; latency 3-4 clocks, 63-83 ns);
//  * ADDR / D are registered from the pads on every idle clock and frozen
//    from the clock the filtered strobe starts until two clocks after it
//    ends: the core only ever sees the values that were on the pads
//    ~3 clocks after NWE / NRE fell;
//  * a write is one clock of core cs & wr, on the clock after the filtered
//    write strobe ends (NWE high again), with the frozen ADDR / D; the
//    core's own FIFO push (wr falling edge) follows on the next clock,
//    still with the frozen values. A read is the filtered NRE level; the
//    FIFO pop at its end also uses the frozen ADDR;
//  * in core mode MCU_DATA is driven only while the raw read (~NCS & ~NRE)
//    AND the filtered core read are both on: a glitch on NRE during a
//    write cannot make the FPGA drive D (turn-on +3-4 clocks, turn-off
//    immediate). Wrapper-mode reads (g1gate) are unchanged;
//  * weak pull-ups on MCU_ADDR[8:1] and MCU_RSTn (v55s.qsf).
// MCU timing assumptions: ADDR / D stable >= ~100 ns before NWE / NRE
// fall and NWE / NRE low >= ~100 ns (the firmware's bit-banged cycles use
// microseconds); >= ~150 ns between strobes; core read data is valid
// ~5 clocks (~105 ns) after NRE falls.
module v55r (
    input  wire        CLK_11_2896_MHz,
    input  wire        CLK_48_MHz,

    input  wire        MCU_RSTn,
    input  wire        MCU_NCS,
    input  wire        MCU_NRE,
    input  wire        MCU_NWE,
    input  wire [1:0]  MCU_NBS,
    input  wire [8:1]  MCU_ADDR,
    inout  wire [15:0] MCU_DATA,
    output wire        MCU_IRQn,

    inout  wire        DC_CDCLK,
    inout  wire        DC_SCK,
    inout  wire        DC_SDAT,
    inout  wire        DC_LRCK,
    inout  wire        DC_EMPH,

    input  wire        DC_RSTn,
    input  wire [1:0]  DC_CSn,
    input  wire        DC_WRn,
    input  wire        DC_RDn,
    input  wire [2:0]  DC_ADDR,
    inout  wire [15:0] DC_DATA,

    inout  wire        DC_DMARQ,
    input  wire        DC_DMACKn,
    inout  wire        DC_IORDY,
    inout  wire        DC_INTRQ,

    input  wire        G_MASTERn,
    input  wire        G_WRAPn
);
    wire wrap = ~G_WRAPn;
    wire core_run;

    // ------------------------------------------- MCU port (v55p) --
    // Filtered, synchronised control levels (pad polarity, active low).
    wire f_ncs, f_nwe, f_nre, f_wrapn, f_rstn;
    v55r_sync #(.INIT(1'b1)) s_ncs   (.clk(CLK_48_MHz), .d(MCU_NCS),  .q(f_ncs));
    v55r_sync #(.INIT(1'b1)) s_nwe   (.clk(CLK_48_MHz), .d(MCU_NWE),  .q(f_nwe));
    v55r_sync #(.INIT(1'b1)) s_nre   (.clk(CLK_48_MHz), .d(MCU_NRE),  .q(f_nre));
    v55r_sync #(.INIT(1'b1)) s_wrapn (.clk(CLK_48_MHz), .d(G_WRAPn),  .q(f_wrapn));
    v55r_sync #(.INIT(1'b0)) s_rstn  (.clk(CLK_48_MHz), .d(MCU_RSTn), .q(f_rstn));

    wire c_cs   = ~f_ncs & f_wrapn;         // core selected (not wrapper)
    wire wr_win = c_cs & ~f_nwe;
    wire c_rd   = c_cs & ~f_nre;
    wire strobe = wr_win | c_rd;
    reg  wr_d = 1'b0, h1 = 1'b0;
    always @(posedge CLK_48_MHz) begin
        wr_d <= wr_win;
        h1   <= strobe;
    end
    // One clock after the filtered write strobe ends.
    wire wr_pulse = wr_d & ~wr_win;
    // ADDR / D: follow the pads while idle, frozen from the strobe's first
    // filtered clock through the clock after it (v55p: one, v55s: two).
    // Clock F = first clock with the filtered strobe off: wr_pulse is on
    // in F (core slot write at the end of F, read FIFO pop at the end of
    // F for a read); the core's write-edge FIFO push is on in F + 1 and
    // takes the value at the edge ending F + 1, which is also the first
    // edge that may load a new ADDR / D (the flop's old value is pushed).
    reg [7:0]  a_q = 8'd0;
    reg [15:0] d_q = 16'd0;
    always @(posedge CLK_48_MHz)
        if (~(strobe | h1)) begin
            a_q <= MCU_ADDR;
            d_q <= MCU_DATA;
        end

    wire MCU_READ = ~MCU_NCS & ~MCU_NRE;
    wire [15:0] MCU_DATA_OUT;   // core
    wire [15:0] w_rdata;        // g1gate
    wire [15:0] mdo = wrap ? w_rdata : MCU_DATA_OUT;
    // Core mode: drive only once the filtered read agrees (raw turn-off).
    wire rd_ok = wrap | c_rd;
    assign MCU_DATA[15:8] = (MCU_READ & rd_ok & (wrap | ~MCU_NBS[1])) ? mdo[15:8] : 8'hzz;
    assign MCU_DATA[7:0]  = (MCU_READ & rd_ok & (wrap | ~MCU_NBS[0])) ? mdo[7:0]  : 8'hzz;

    wire mcuIRQ;
    assign MCU_IRQn = (core_run & ~wrap) ? ~mcuIRQ : 1'bz;

    // ---------------------------------------------------- v5.5 glue --
    reg [15:0] audio_div = 16'd0;
    always @(posedge CLK_11_2896_MHz)
        audio_div <= audio_div + 1'b1;
    wire audio_tick = audio_div[15];

    wire DC_CS = ~DC_CSn[0] | ~DC_CSn[1];
    wire DC_RD = DC_CS & ~DC_RDn;
    wire DC_DMA_RD = ~DC_DMACKn & ~DC_RDn;

    reg dc_rd_half = 1'b0;
    always @(negedge CLK_48_MHz)
        dc_rd_half <= ~DC_RDn;
    reg dc_wr_half = 1'b0;
    always @(negedge CLK_48_MHz)
        dc_wr_half <= ~DC_WRn;

    wire cdclk;
    Audio_PLL audio_pll_inst (
        .inclk0 ( CLK_11_2896_MHz ),
        .c0 ( cdclk )
    );

    wire core_intrq, core_dmarq, core_iordy;
    wire core_sck, core_sdat, core_lrck, core_emph;
    wire [3:0] core_aoe;        // v55q: SCK / SDAT / LRCK / EMPH ball enables
    wire [15:0] DC_DATA_OUT;

    OpenGDEMUCore core (
        .clk(CLK_48_MHz),
        .rst(~f_rstn | ~core_run),

        .io_MCU_CS(c_cs | wr_pulse),
        .io_MCU_BS(~MCU_NBS),           // unused by the core
        .io_MCU_RD(~f_nre),
        .io_MCU_WR(wr_pulse),
        .io_MCU_ADDR(a_q),
        .io_MCU_DATA_IN(d_q),
        .io_MCU_DATA_OUT(MCU_DATA_OUT),
        .io_MCU_IRQ(mcuIRQ),

        .io_AUDIO_CLK(CLK_11_2896_MHz),
        .io_DC_CDCLK(),
        .io_DC_SCK(core_sck),
        .io_DC_SDAT(core_sdat),
        .io_DC_LRCK(core_lrck),
        .io_DC_EMPH(core_emph),
        .io_DC_AUDIO_OE(core_aoe),
        .io_audio_tick(audio_tick),

        .io_IDE_RSTn(DC_RSTn),
        .io_IDE_CSn(DC_CSn),
        .io_IDE_WR(~DC_WRn),
        .io_IDE_RD(~DC_RDn),
        .io_IDE_RD_H(dc_rd_half),
        .io_IDE_WR_H(dc_wr_half),
        .io_IDE_ADDR(DC_ADDR),
        .io_IDE_DATA_IN(DC_DATA),
        .io_IDE_DATA_OUT(DC_DATA_OUT),

        .io_IDE_DMARQ(core_dmarq),
        .io_IDE_DMACKn(DC_DMACKn),
        .io_IDE_IORDY(core_iordy),
        .io_IDE_INTRQ(core_intrq)
    );

    // ------------------------------------------------------- g1gate --
    // ball index: 0 INTRQ, 1 DMARQ, 2 IORDY, 3..18 DATA0..15,
    //             19 CDCLK, 20 SCK, 21 SDAT, 22 LRCK, 23 EMPH
    //             (v5.5 table names; v55r: 20 = A3 carries SDAT, 21 = B3 SCK)
    // v5.5 enables: INTRQ / DMARQ / IORDY and the audio lines always (the
    // v5.5 DC_RSTn gating is part of g1gate's 'allow'), DATA on a read.
    wire data_oe = DC_RD | DC_DMA_RD;
    // v55q: the SCK / SDAT / LRCK / EMPH enables come from the core (slot
    // 33; all 1 unless EMPH is left undriven).
    // v55r: balls 20 (A3, port DC_SCK) and 21 (B3, port DC_SDAT) take the
    // core's SDAT and SCK (value and enable): A3 is the AICA's SDAT and B3
    // its SCK on the 6.0 board (HW 2026-12-02). pad_in stays per ball.
    wire [23:0] core_oe  = {core_aoe[3], core_aoe[2], core_aoe[0], core_aoe[1], 1'b1,
                            {16{data_oe}}, 3'b111};
    wire [23:0] core_val = {core_emph, core_lrck, core_sck, core_sdat, cdclk,
                            DC_DATA_OUT, core_iordy, core_dmarq, core_intrq};
    wire [23:0] pad_in   = {DC_EMPH, DC_LRCK, DC_SDAT, DC_SCK, DC_CDCLK,
                            DC_DATA, DC_IORDY, DC_DMARQ, DC_INTRQ};
    wire [23:0] pin_oe, pin_val;

    g1gate_p gate (
        .clk(CLK_48_MHz),
        .clk_x(CLK_11_2896_MHz),
        .mcu_ncs(MCU_NCS),
        .mcu_nre(MCU_NRE),
        .mcu_addr(MCU_ADDR),
        .wrap_n(G_WRAPn),
        .master_n(G_MASTERn),
        .w_rdata(w_rdata),
        .core_run(core_run),
        .dc_rstn(DC_RSTn),
        .dc_rdn(DC_RDn),
        .dc_wrn(DC_WRn),
        .dc_dmackn(DC_DMACKn),
        .dc_csn(DC_CSn),
        .dc_addr(DC_ADDR),
        .pad_in(pad_in),
        .core_oe(core_oe),
        .core_val(core_val),
        .pin_oe(pin_oe),
        .pin_val(pin_val)
    );

    assign DC_INTRQ = pin_oe[0] ? pin_val[0] : 1'bz;
    assign DC_DMARQ = pin_oe[1] ? pin_val[1] : 1'bz;
    assign DC_IORDY = pin_oe[2] ? pin_val[2] : 1'bz;
    genvar i;
    generate
        for (i = 0; i < 16; i = i + 1) begin : g_data
            assign DC_DATA[i] = pin_oe[3 + i] ? pin_val[3 + i] : 1'bz;
        end
    endgenerate
    assign DC_CDCLK = pin_oe[19] ? pin_val[19] : 1'bz;
    assign DC_SCK   = pin_oe[20] ? pin_val[20] : 1'bz;
    assign DC_SDAT  = pin_oe[21] ? pin_val[21] : 1'bz;
    assign DC_LRCK  = pin_oe[22] ? pin_val[22] : 1'bz;
    assign DC_EMPH  = pin_oe[23] ? pin_val[23] : 1'bz;
endmodule

// 2-FF synchroniser + glitch filter: q follows d only after two successive
// synchronised samples agree (s[1] == s[2]). s[0] may go metastable; s[1]
// is the synchronised copy. A pulse shorter than one clock is never taken.
module v55r_sync #(parameter INIT = 1'b1) (
    input  wire clk,
    input  wire d,
    output reg  q
);
    reg [2:0] s = {3{INIT}};
    initial q = INIT;
    always @(posedge clk) begin
        s <= {s[1:0], d};
        if (s[1] == s[2])
            q <= s[1];
    end
endmodule
