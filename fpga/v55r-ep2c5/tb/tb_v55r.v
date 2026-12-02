// v55r: tb_v55q.v with the SCK edge counter moved to the B3 ball (port
// DC_SDAT: the AICA's SCK on the 6.0 board, v55r.v) and a counter on A3
// (port DC_SCK, the AICA's SDAT); new checks: slot 33 = 0 puts the bit
// clock on B3 and nothing clock-like on A3, the test tone's data comes out
// on A3, and 0x0500 (v55q's working value) moves the clock back to A3.
// v55p top-level check (Icarus Verilog), with the real v5.5 core:
//   iverilog -g2005 -o tbp.out fpga/v55r-ep2c5/tb/tb_v55r.v \
//       fpga/v55r-ep2c5/tb/audio_pll_stub.v fpga/v55r-ep2c5/v55r.v \
//       fpga/v55r-ep2c5/g1gate_p.v fpga/amaranth/out/OpenGDEMUCore.v && vvp -n tbp.out
// and the 3 s group-survival run, with a core stub (the real core costs
// ~5 s of simulation time per simulated ms):
//   iverilog -g2005 -DLONG -o tbl.out fpga/v55r-ep2c5/tb/tb_v55r.v \
//       fpga/v55r-ep2c5/tb/audio_pll_stub.v fpga/v55r-ep2c5/v55r.v \
//       fpga/v55r-ep2c5/g1gate_p.v fpga/v55r-ep2c5/tb/core_stub.v && vvp -n tbl.out
// Both print "TB PASS".
//
// MCU side: a model of the SAM3U SMC at MCK = 96 MHz, phase-locked 2:1 to
// H16 (PCK0) with the phase swept over a whole H16 period, NCS3 timed as
// NWE / NRD, cycles back to back (no idle MCK between them), ADDR and NBS
// valid for the whole cycle, write data only from the NWE fall to the end
// of the cycle (the inverted value during setup), each control and data
// edge delayed by a random 0..4 ns (pad / routing skew). Read data must be
// valid RD_SETUP (20 ns: MCU setup + FPGA clock-to-pad, which this
// zero-delay simulation does not have) before NRD rises and stay valid to
// the rise. Timing in MCK from plusargs (default = README recommendation):
//   +ws= +wp= +wc=  write NWE setup / pulse / cycle    (2 / 8 / 16)
//   +rs= +rp= +rc=  read  NRD setup / pulse / cycle    (2 / 16 / 24)
//   +nb=            mixed-burst cycles per phase       (64)
//
// Checks (full run):
//  * power-up: no G1 ball driven, core in reset;
//  * wrapper ID / version at the SMC read timing; core_run;
//  * MCU port: per phase (16 phases) a random back-to-back mix of slot-9
//    writes (FIFO push), slot-4 writes, slot 4 / 10 / 11 / 12 reads and
//    slot-9 reads (pops of words the host wrote with PIO); then a
//    256-word back-to-back slot-9 write burst per phase. Every push is
//    checked at the FIFO's write port (exactly one per write, the written
//    value, in order), every read value against the model;
//  * a group enable without R14 is refused; enables given while DC_RSTn
//    is low are kept (nothing driven) and take effect when it rises;
//  * groups 1..6 on (wrapper commands at the SMC timing): INTRQ / DMARQ /
//    IORDY / audio driven, DATA only inside host reads; the old engine
//    commands (ball / mode / N / long / ARM / STOP) change nothing;
//  * DC_RSTn pulses (2 us, 30 ns): everything off at once, groups kept,
//    back by themselves after the rise; a host read drives DATA again;
//  * groups still on 2 ms later (the 2.8 s run is -DLONG);
//  * H16 stopped: everything off within ~1.1 us, back when it runs;
//  * a forced collision on INTRQ: fault[0], INTRQ off for good, the other
//    balls unaffected;
//  * R14 released: everything off at once, groups cleared, nothing comes
//    back when R14 is low again until re-enabled; 0xB8 and 0xB2;
//  * continuous: no pin_oe without R14 low and DC_RSTn high (raw); DATA
//    only inside a host read strobe; MCU_DATA driven by the FPGA only
//    inside a raw read and never while the MCU drives D.
// -DLONG: groups on, then 3.0 s (> 2.8 s) with the enables checked every
// 1 us, a DC_RSTn pulse at 2.9 s and recovery, R14 drop at the end.
`timescale 1ns/1ps
module tb;
    reg CLK_48 = 0, CLK_11 = 0;
    reg h16_run = 1;
    always #10.4165 if (h16_run) CLK_48 = ~CLK_48;
    always #44.2885 CLK_11 = ~CLK_11;

    reg MCU_RSTn = 0, MCU_NCS = 1, MCU_NRE = 1, MCU_NWE = 1;
    reg [1:0] MCU_NBS = 2'b11;
    reg [8:1] MCU_ADDR = 0;
    tri1 [15:0] MCU_DATA;           // MCU pull-ups: released D reads 1
    reg [15:0] d_drv = 16'h0000;
    reg d_en = 1'b0;
    assign MCU_DATA = d_en ? d_drv : 16'hzzzz;
    wire MCU_IRQn;
    wire DC_CDCLK, DC_SCK, DC_SDAT, DC_LRCK, DC_EMPH;
    reg DC_RSTn = 1, DC_WRn = 1, DC_RDn = 1, DC_DMACKn = 1;
    reg [1:0] DC_CSn = 2'b11;
    reg [2:0] DC_ADDR = 0;
    wire [15:0] DC_DATA;
    reg [15:0] h_val = 0;
    reg h_en = 0;
    assign DC_DATA = h_en ? h_val : 16'hzzzz;
    wire DC_DMARQ, DC_IORDY, DC_INTRQ;
    reg coll = 0;
    assign (supply0, supply1) DC_INTRQ = coll ? ~dut.pin_val[0] : 1'bz;
    reg G_MASTERn = 1, G_WRAPn = 1;

    v55r dut (
        .CLK_11_2896_MHz(CLK_11), .CLK_48_MHz(CLK_48),
        .MCU_RSTn(MCU_RSTn), .MCU_NCS(MCU_NCS), .MCU_NRE(MCU_NRE), .MCU_NWE(MCU_NWE),
        .MCU_NBS(MCU_NBS), .MCU_ADDR(MCU_ADDR), .MCU_DATA(MCU_DATA), .MCU_IRQn(MCU_IRQn),
        .DC_CDCLK(DC_CDCLK), .DC_SCK(DC_SCK), .DC_SDAT(DC_SDAT), .DC_LRCK(DC_LRCK),
        .DC_EMPH(DC_EMPH), .DC_RSTn(DC_RSTn), .DC_CSn(DC_CSn), .DC_WRn(DC_WRn),
        .DC_RDn(DC_RDn), .DC_ADDR(DC_ADDR), .DC_DATA(DC_DATA), .DC_DMARQ(DC_DMARQ),
        .DC_DMACKn(DC_DMACKn), .DC_IORDY(DC_IORDY), .DC_INTRQ(DC_INTRQ),
        .G_MASTERn(G_MASTERn), .G_WRAPn(G_WRAPn));

    integer errs = 0;
    // v55q: rising edges on the SCK / LRCK pads while q_on
    // v55r: q_sck counts the B3 ball (port DC_SDAT), the AICA's SCK on the
    // 6.0 board; q_a3 the A3 ball (port DC_SCK), the AICA's SDAT.
    integer q_sck = 0, q_lrck = 0, q_a3 = 0;
    reg q_on = 0;
    always @(posedge DC_SDAT) if (q_on) q_sck = q_sck + 1;
    always @(posedge DC_SCK) if (q_on) q_a3 = q_a3 + 1;
    always @(posedge DC_LRCK) if (q_on) q_lrck = q_lrck + 1;
    task fail(input [8*80-1:0] msg);
        begin
            errs = errs + 1;
            if (errs < 40) $display("FAIL @%0t: %0s", $time, msg);
        end
    endtask

    localparam [23:0] M_DATA = 24'h07FFF8;
    localparam [23:0] M_NODATA = ~M_DATA;      // INTRQ DMARQ IORDY audio
    wire [23:0] oe = dut.pin_oe;

    // ------------------------------------------------ continuous checks --
    wire fpga_oe = dut.MCU_READ & dut.rd_ok;
    wire host_rd = (~DC_RDn & (~DC_CSn[0] | ~DC_CSn[1])) | (~DC_DMACKn & ~DC_RDn);
    reg chk_on = 1;
`ifndef LONG
    initial #0.5 forever #1 if (chk_on) begin
        if ((G_MASTERn !== 1'b0 || DC_RSTn !== 1'b1) && oe !== 24'd0)
            fail("pin_oe without R14 low and DC_RSTn high");
        if ((oe & M_DATA) !== 24'd0 && !host_rd)
            fail("DATA driven outside a host read");
        if (!(~MCU_NCS & ~MCU_NRE) && fpga_oe) fail("MCU_DATA driven outside a read");
        if (d_en && fpga_oe) fail("FPGA drives MCU_DATA while the MCU drives D");
    end
`endif

    // ----------------------------------------------------- SMC model --
    localparam real MCK = 20.833333 / 2.0;
    real RD_SETUP = 20.0;
    integer WS = 2, WP = 8, WC = 16, RS = 2, RP = 16, RC = 24, NB = 64;
    integer seed = 32'h5EED;
    function real jit(input integer dummy);   // 0 .. 4 ns
        jit = ($random(seed) & 255) / 64.0;
    endfunction
    function [15:0] rnd16(input integer dummy);
        rnd16 = $random(seed);
    endfunction

    // one write cycle, starting at the cycle boundary
    task smc_wr(input [7:0] a, input [15:0] v);
        begin
            MCU_ADDR <= #(jit(0)) a;
            MCU_NBS  <= #(jit(0)) 2'b00;
            d_drv    <= #(jit(0)) ~v;          // not yet valid
            d_en     <= #(jit(0)) 1'b1;
            #(WS * MCK);
            MCU_NCS <= #(jit(0)) 1'b0;
            MCU_NWE <= #(jit(0)) 1'b0;
            d_drv   <= #(jit(0)) v;
            #(WP * MCK);
            MCU_NCS <= #(jit(0)) 1'b1;
            MCU_NWE <= #(jit(0)) 1'b1;
            #((WC - WS - WP) * MCK);
        end
    endtask
    reg [15:0] rv;
    reg rd_bad;
    task smc_rd(input [7:0] a, output [15:0] r);
        reg [15:0] r1;
        begin
            d_en     <= #(jit(0)) 1'b0;        // D released
            MCU_ADDR <= #(jit(0)) a;
            MCU_NBS  <= #(jit(0)) 2'b00;
            #(RS * MCK);
            MCU_NCS <= #(jit(0)) 1'b0;
            MCU_NRE <= #(jit(0)) 1'b0;
            #(RP * MCK - RD_SETUP);
            r1 = MCU_DATA;
            #(RD_SETUP - 0.5);
            r = MCU_DATA;
            rd_bad = (r1 !== r);
            #0.5;
            MCU_NCS <= #(jit(0)) 1'b1;
            MCU_NRE <= #(jit(0)) 1'b1;
            #((RC - RS - RP) * MCK);
        end
    endtask
    task smc_idle;
        begin
            d_en    <= #(jit(0)) 1'b0;
            MCU_NBS <= #(jit(0)) 2'b11;
            #200;
        end
    endtask
    task chk_rd(input [7:0] a, input [15:0] want, input [8*24-1:0] what);
        begin
            smc_rd(a, rv);
            if (rv !== want || rd_bad) begin
                errs = errs + 1;
                if (errs < 40)
                    $display("FAIL @%0t: read %0s slot %h: %h, expected %h%0s", $time,
                             what, a, rv, want, rd_bad ? " (not stable)" : "");
            end
        end
    endtask
    // wrapper command / read (N8 low around it)
    task wcmd(input [7:0] a);
        begin
            G_WRAPn = 0; #100;
            smc_rd(a, rv);
            smc_idle;
            G_WRAPn = 1; #100;
        end
    endtask
    task wread(input [7:0] a, output [15:0] r);
        begin
            G_WRAPn = 0; #100;
            smc_rd(a, r);
            smc_idle;
            G_WRAPn = 1; #100;
        end
    endtask

    // ------------------------------------------------------ host side --
    task host_wr(input [2:0] a, input [15:0] v);
        begin
            DC_ADDR = a; DC_CSn = 2'b10; h_val = v; h_en = 1;
            #40 DC_WRn = 0;
            #120 DC_WRn = 1;
            #20 DC_CSn = 2'b11; h_en = 0;
            #100;
        end
    endtask
    reg [15:0] hv;
    task host_rd_status(output [15:0] v);
        begin
            DC_ADDR = 3'd7; DC_CSn = 2'b10;
            #40 DC_RDn = 0;
            #100 v = DC_DATA;
            DC_RDn = 1;
            #15 DC_CSn = 2'b11;
            #100;
        end
    endtask

    // ------------------------------------------------- FIFO models --
`ifndef LONG
    reg [15:0] pushq [0:4095];
    integer pw = 0, npush = 0;
    always @(posedge CLK_48)
        if (dut.core.dev0.read_fifo.w_en === 1'b1) begin
            if (npush >= pw)
                fail("FIFO push without a write");
            else if (dut.core.dev0.read_fifo.w_port__data !== pushq[npush]) begin
                errs = errs + 1;
                if (errs < 40)
                    $display("FAIL @%0t: push %0d = %h, expected %h", $time, npush,
                             dut.core.dev0.read_fifo.w_port__data, pushq[npush]);
            end
            npush = npush + 1;
        end
    reg [15:0] wq [0:63];
    integer wq_w = 0, wq_r = 0;
    reg [15:0] s4 = 16'h0000;
`endif

    integer i, k, op, ph, nb0;
    reg [15:0] v;
    real phase;

    task phase_align(input integer p);
        begin
            @(posedge CLK_48);
            phase = p * 20.833333 / 16.0;
            #(phase);
        end
    endtask

    task wait_oe(input [23:0] want, input [8*40-1:0] what);
        begin
            #200;
            if ((oe & M_NODATA) !== want) begin
                errs = errs + 1;
                $display("FAIL @%0t: %0s: pin_oe %h, expected %h", $time, what,
                         oe & M_NODATA, want);
            end
        end
    endtask

    initial begin
        if ($value$plusargs("ws=%d", WS)) ;
        if ($value$plusargs("wp=%d", WP)) ;
        if ($value$plusargs("wc=%d", WC)) ;
        if ($value$plusargs("rs=%d", RS)) ;
        if ($value$plusargs("rp=%d", RP)) ;
        if ($value$plusargs("rc=%d", RC)) ;
        if ($value$plusargs("nb=%d", NB)) ;
        $display("SMC write %0d/%0d/%0d read %0d/%0d/%0d MCK, %0d cycles/phase",
                 WS, WP, WC, RS, RP, RC, NB);
        #2000;
        if (oe !== 24'd0) fail("G1 driven after configuration");

        // ---------------------------------------- wrapper, core_run --
        wread(8'h00, rv); if (rv !== 16'h5C55) fail("wrapper ID");
        wread(8'h01, rv); if (rv !== 16'h0002) fail("wrapper version");
        wcmd(8'hB4);
        MCU_RSTn = 1;
        #500;
`ifndef LONG
        if (dut.core.rst !== 1'b0) fail("core did not leave reset");
        phase_align(0);
        chk_rd(8'd12, 16'hC0DE, "ID");
        smc_idle;

        // --------------------------------------------- MCU port tests --
        for (ph = 0; ph < 16; ph = ph + 1) begin
            // the host writes 8 words for the slot-9 pops (write FIFO <= 32)
            if (wq_r == wq_w) begin
                wq_w = 0; wq_r = 0;
                for (i = 0; i < 8; i = i + 1) begin
                    v = rnd16(0);
                    host_wr(3'd0, v);
                    wq[wq_w] = v; wq_w = wq_w + 1;
                end
            end
            phase_align(ph);
            for (k = 0; k < NB; k = k + 1) begin
                op = $random(seed) & 7;
                case (op)
                    0, 1, 2: begin
                        v = rnd16(0);
                        pushq[pw] = v; pw = pw + 1;
                        smc_wr(8'd9, v);
                    end
                    3: begin
                        v = rnd16(0);
                        s4 = v;
                        smc_wr(8'd4, v);
                    end
                    4: chk_rd(8'd4, s4, "slot4");
                    5: chk_rd(8'd10, pw, "rfifo level");
                    6: if (wq_r != wq_w) begin
                           chk_rd(8'd9, wq[wq_r], "pop");
                           wq_r = wq_r + 1;
                       end else
                           chk_rd(8'd11, 16'd0, "wfifo level");
                    default: chk_rd(8'd12, 16'hC0DE, "ID");
                endcase
            end
            chk_rd(8'd11, wq_w - wq_r, "wfifo level");
            smc_idle;
        end
        #500;
        if (npush != pw) begin
            errs = errs + 1;
            $display("FAIL: %0d pushes for %0d slot-9 writes", npush, pw);
        end
        $display("mixed bursts: %0d slot-9 writes, %0d pushes", pw, npush);
        // pure back-to-back write bursts (the DMAC path), 4 phases x 256
        for (ph = 0; ph < 16; ph = ph + 4) begin
            phase_align(ph + 2);
            for (k = 0; k < 256; k = k + 1) begin
                v = rnd16(0);
                pushq[pw] = v; pw = pw + 1;
                smc_wr(8'd9, v);
            end
            chk_rd(8'd10, pw, "rfifo level after burst");
            smc_idle;
        end
        #500;
        if (npush != pw) begin
            errs = errs + 1;
            $display("FAIL: %0d pushes for %0d slot-9 writes", npush, pw);
        end
        $display("after write bursts: %0d slot-9 writes, %0d pushes", pw, npush);
`endif

        // ---------------------------------------------------- groups --
`ifndef LONG
        // a group enable with R14 released is refused
        wcmd(8'hB9);
        G_MASTERn = 0;
        #500;
        if (dut.gate.grp_en !== 6'd0 || oe !== 24'd0) fail("group enable taken without R14");
        // enables given while DC_RSTn is low are kept and take effect
        // when it rises
        DC_RSTn = 0;
        #200;
        wcmd(8'hB9); wcmd(8'hBA); wcmd(8'hBB); wcmd(8'hBC); wcmd(8'hBD); wcmd(8'hBE);
        if (dut.gate.grp_en !== 6'h3F) fail("group enables refused while DC_RSTn low");
        if (oe !== 24'd0) fail("driven while DC_RSTn low");
        DC_RSTn = 1;
`else
        G_MASTERn = 0;
        #200;
        wcmd(8'hB9); wcmd(8'hBA); wcmd(8'hBB); wcmd(8'hBC); wcmd(8'hBD); wcmd(8'hBE);
`endif
        wread(8'h1A, rv);
        if ((rv & 16'h007E) !== 16'h007E) begin fail("groups not all on"); $display("  0x1A %h", rv); end
        wread(8'h1B, rv);
        if (rv !== 16'h00FE) begin fail("live groups (0x1B)"); $display("  0x1B %h", rv); end
        wait_oe(M_NODATA, "groups on");
        if (DC_INTRQ === 1'bz || DC_IORDY === 1'bz || DC_CDCLK === 1'bz)
            fail("INTRQ / IORDY / CDCLK not driven");
`ifndef LONG
        host_rd_status(hv);
        if (^hv === 1'bx) begin fail("host status read: DATA not driven"); $display("  %h", hv); end
        if (DC_DATA !== 16'hzzzz) fail("DATA driven after the host read");
        // the old engine commands do nothing: ball 1, mode 2, N, ARM, STOP
        wcmd(8'h81); wcmd(8'hA2); wcmd(8'hC3); wcmd(8'hAB); wcmd(8'hB0);
        wait_oe(M_NODATA, "after engine commands");
        wread(8'h02, rv);
        if ((rv & 16'hF00F) !== 16'd0) begin fail("status: engine bits"); $display("  %h", rv); end
        wread(8'h0C, rv); if (rv !== 16'd0) fail("0x0C (engine timer) not 0");
        wcmd(8'hB1);
        wait_oe(M_NODATA, "after 0xB1");

        // --------------------------------------------------- DC_RSTn --
        DC_RSTn = 0;
        #1 if (oe !== 24'd0) fail("DC_RSTn low: not off at once");
        #2000;
        if (dut.gate.grp_en !== 6'h3F) fail("DC_RSTn low cleared the groups");
        DC_RSTn = 1;
        wait_oe(M_NODATA, "after DC_RSTn pulse");
        #2000;
        host_rd_status(hv);
        if (^hv === 1'bx) fail("DATA not back after DC_RSTn");
        // a 30 ns pulse
        DC_RSTn = 0; #1 if (oe !== 24'd0) fail("short DC_RSTn: not off");
        #29 DC_RSTn = 1;
        wait_oe(M_NODATA, "after a 30 ns DC_RSTn pulse");
        wread(8'h02, rv);
        if (rv[10] !== 1'b1) fail("status: DC_RSTn fall not seen");
        wread(8'h16, rv);
        if (rv !== 16'd3) begin fail("DC_RSTn fall count"); $display("  %0d", rv); end
        // still on 2 ms later (the >2.8 s run is -DLONG)
        #2000000;
        wait_oe(M_NODATA, "2 ms later");
        if (dut.gate.fault !== 24'd0) fail("fault during normal drive");

        // ------------------------------------------- v55r: slot 33 --
        // The CD-DA format register through the SMC port; the audio balls
        // follow it, still only as group 6 allows.
        chk_rd(8'd33, 16'h0000, "fmt reset"); smc_idle;
        if (DC_EMPH !== 1'b0) fail("EMPH not low at slot 33 = 0");
        smc_wr(8'd33, 16'h0040); smc_idle;              // EMPH high
        chk_rd(8'd33, 16'h0040, "fmt"); smc_idle;
        wait_oe(M_NODATA, "EMPH high");
        if (DC_EMPH !== 1'b1) fail("EMPH not high");
        smc_wr(8'd33, 16'h0080); smc_idle;              // EMPH undriven
        wait_oe(M_NODATA & ~24'h800000, "EMPH released");
        if (DC_EMPH !== 1'bz) fail("EMPH still driven");
        if (DC_SCK === 1'bz || DC_SDAT === 1'bz || DC_LRCK === 1'bz || DC_CDCLK === 1'bz)
            fail("an audio ball released with EMPH");
        // SCK on the LRCK ball, LRCK on the SCK ball (selectors 2 ^ 0, 0 ^ 2)
        smc_wr(8'd33, 16'h2200); smc_idle;
        wait_oe(M_NODATA, "balls swapped");
        q_sck = 0; q_lrck = 0; q_on = 1;
        #(256 * 88.577 * 4);                            // 4 frames
        q_on = 0;
        if (q_lrck < 250 || q_lrck > 262) begin fail("SCK not on the LRCK ball"); $display("  %0d edges", q_lrck); end
        if (q_sck < 3 || q_sck > 5) begin fail("LRCK not on the SCK ball"); $display("  %0d edges", q_sck); end
        // 16-bit slots: 32 SCK a frame
        smc_wr(8'd33, 16'h0003); smc_idle;
        #(256 * 88.577 * 2);
        q_sck = 0; q_lrck = 0; q_on = 1;
        #(256 * 88.577 * 4);
        q_on = 0;
        if (q_sck < 124 || q_sck > 132) begin fail("16-bit slots: SCK rate"); $display("  %0d edges", q_sck); end
        if (q_lrck < 3 || q_lrck > 5) begin fail("16-bit slots: LRCK rate"); $display("  %0d edges", q_lrck); end
        smc_wr(8'd33, 16'h0000); smc_idle;
        chk_rd(8'd33, 16'h0000, "fmt back"); smc_idle;
        #(256 * 88.577 * 2);
        q_sck = 0; q_lrck = 0; q_on = 1;
        #(256 * 88.577 * 4);
        q_on = 0;
        if (q_sck < 250 || q_sck > 262 || q_lrck < 3 || q_lrck > 5) begin
            fail("slot 33 = 0: not the v55p stream"); $display("  %0d / %0d edges", q_sck, q_lrck);
        end
        // v55r: at 0 the bit clock is on B3 and A3 carries the (silent) data
        if (q_a3 > 8) begin fail("slot 33 = 0: A3 toggles like a clock"); $display("  %0d edges", q_a3); end
        // the test tone (bit 5): its data on A3, the clock still on B3
        smc_wr(8'd33, 16'h0020); smc_idle;
        #(256 * 88.577 * 2);
        q_sck = 0; q_lrck = 0; q_a3 = 0; q_on = 1;
        #(256 * 88.577 * 4);
        q_on = 0;
        if (q_a3 < 2 || q_a3 > 16 || q_sck < 250 || q_sck > 262) begin
            fail("tone: data not on A3 / clock not on B3"); $display("  A3 %0d / B3 %0d edges", q_a3, q_sck);
        end
        // 0x0500 (v55q's working value): SCK back on A3, SDAT on B3
        smc_wr(8'd33, 16'h0520); smc_idle;
        #(256 * 88.577 * 2);
        q_sck = 0; q_lrck = 0; q_a3 = 0; q_on = 1;
        #(256 * 88.577 * 4);
        q_on = 0;
        if (q_a3 < 250 || q_a3 > 262 || q_sck < 2 || q_sck > 16) begin
            fail("0x0500: SCK not back on A3"); $display("  A3 %0d / B3 %0d edges", q_a3, q_sck);
        end
        smc_wr(8'd33, 16'h0000); smc_idle;
        chk_rd(8'd33, 16'h0000, "fmt back 2"); smc_idle;
        wait_oe(M_NODATA, "after the slot 33 checks");
        if (dut.gate.fault !== 24'd0) fail("fault during the slot 33 checks");

        // ------------------------------------------------ H16 stopped --
        chk_on = 0;
        @(negedge CLK_48) h16_run = 0;
        #1200;
        if (oe !== 24'd0) fail("H16 stopped: still driving");
        h16_run = 1;
        chk_on = 1;
        #500;
        wait_oe(M_NODATA, "H16 running again");

        // ------------------------------------------------- collision --
        coll = 1;
        #100;
        coll = 0;
        if (dut.gate.fault !== 24'h000001) begin fail("collision: fault"); $display("  %h", dut.gate.fault); end
        wait_oe(M_NODATA & ~24'h1, "after INTRQ fault");
        wread(8'h03, rv);
        if (rv !== 16'h0001) fail("fault word");
`endif

`ifdef LONG
        // ------------------------------------------ 3 s with groups on --
        for (i = 0; i < 3000000; i = i + 1) begin
            #1000;
            if ((oe & M_NODATA) !== M_NODATA) begin
                fail("group lost during the 3 s run");
                $display("  at %0d us: %h", i, oe);
                i = 3000000;
            end
            if (i == 2900000) begin
                DC_RSTn = 0;
                #1 if (oe !== 24'd0) fail("DC_RSTn low: not off at once");
                #999 DC_RSTn = 1;
                #200;
            end
            if (i % 500000 == 0) $display("  %0d ms: pin_oe %h", i / 1000, oe);
        end
        $display("3.0 s with groups on, DC_RSTn pulse at 2.9 s: ok");
`endif

        // --------------------------------------------------- R14 drop --
        G_MASTERn = 1;
        #1 if (oe !== 24'd0) fail("R14 released: not off at once");
        #300;
        G_MASTERn = 0;
        #1000;
        if (oe !== 24'd0) fail("R14 back low: groups came back without a command");
        wread(8'h1A, rv);
        if ((rv & 16'h007E) !== 16'd0) fail("R14 drop did not clear the groups");
        wread(8'h02, rv);
        if (rv[11] !== 1'b1) fail("status: master drop not seen");
        wcmd(8'hBB);
        wait_oe(24'h000004, "IORDY re-enabled");
        wcmd(8'hBE); wcmd(8'hBA);
        wait_oe(24'hF80006, "audio + DMARQ re-enabled");
`ifndef LONG
        // v55r: an undriven EMPH is still inside group 6; with the group
        // off (0xB8 below) slot 33 drives nothing
        smc_wr(8'd33, 16'h0080); smc_idle;
        wait_oe(24'h780006, "audio + DMARQ, EMPH released");
        smc_wr(8'd33, 16'h0000); smc_idle;
        wait_oe(24'hF80006, "audio + DMARQ again");
`endif
        wcmd(8'hB8);
        wait_oe(24'd0, "0xB8");
        wcmd(8'hB9);
        wcmd(8'hB2);
        wait_oe(24'd0, "0xB2");
`ifndef LONG
        if (dut.core.rst !== 1'b1) fail("0xB2 did not stop the core");
`endif
        G_MASTERn = 1;
        #1000;
        if (errs == 0) $display("TB PASS");
        else $display("TB FAIL %0d", errs);
        $finish;
    end
endmodule
