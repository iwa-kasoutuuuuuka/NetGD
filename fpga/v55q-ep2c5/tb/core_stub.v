// Testbench-only stand-in for OpenGDEMUCore, used by tb_v55q.v -DLONG (the
// 3 s group-survival run): the real core costs ~5 s of Icarus time per
// simulated ms. Same ports as fpga/amaranth/out/OpenGDEMUCore.v; outputs
// are fixed levels (INTRQ / DMARQ low, IORDY high, audio lines low).
`timescale 1ns/1ps
module OpenGDEMUCore (
    input  wire        clk,
    input  wire        rst,
    input  wire        io_MCU_CS,
    input  wire [1:0]  io_MCU_BS,
    input  wire        io_MCU_RD,
    input  wire        io_MCU_WR,
    input  wire [7:0]  io_MCU_ADDR,
    input  wire [15:0] io_MCU_DATA_IN,
    output wire [15:0] io_MCU_DATA_OUT,
    output wire        io_MCU_IRQ,
    input  wire        io_AUDIO_CLK,
    output wire        io_DC_CDCLK,
    output wire        io_DC_SCK,
    output wire        io_DC_SDAT,
    output wire        io_DC_LRCK,
    output wire        io_DC_EMPH,
    output wire [3:0]  io_DC_AUDIO_OE,
    input  wire        io_audio_tick,
    input  wire        io_IDE_RSTn,
    input  wire [1:0]  io_IDE_CSn,
    input  wire        io_IDE_WR,
    input  wire        io_IDE_RD,
    input  wire        io_IDE_RD_H,
    input  wire        io_IDE_WR_H,
    input  wire [2:0]  io_IDE_ADDR,
    input  wire [15:0] io_IDE_DATA_IN,
    output wire [15:0] io_IDE_DATA_OUT,
    output wire        io_IDE_DMARQ,
    input  wire        io_IDE_DMACKn,
    output wire        io_IDE_IORDY,
    output wire        io_IDE_INTRQ
);
    assign io_MCU_DATA_OUT = 16'h0000;
    assign io_MCU_IRQ = 1'b0;
    assign io_DC_CDCLK = 1'b0;
    assign io_DC_SCK = 1'b0;
    assign io_DC_SDAT = 1'b0;
    assign io_DC_LRCK = 1'b0;
    assign io_DC_EMPH = 1'b0;
    assign io_DC_AUDIO_OE = 4'hF;
    assign io_IDE_DATA_OUT = 16'h0050;
    assign io_IDE_DMARQ = 1'b0;
    assign io_IDE_IORDY = 1'b1;
    assign io_IDE_INTRQ = 1'b0;
endmodule
