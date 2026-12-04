/* The GDEMU 6.0 resident: lock regions 0 and 1 of the SAM3U2E's flash
 * (16 KB at 0x80000), owner decision R211 (docs/research/ag16k-b7-resident-
 * plan.md 2-1). The application starts at 0x84000 (bootcore::app::APP_BASE).
 *
 * The ELF loads the whole 16 KB: what the code does not use is 0xFF (.pad),
 * and the last 16 bytes are the information block "NGRS" (bootcore::info),
 * whose last word is the CRC-32 of the region before it (`fwimage --layout
 * 16k seal-resident ... --elf-out`). Loading every byte matters: the CRC
 * covers the whole region, and an ELF that left gaps would keep whatever an
 * earlier firmware had there.
 *
 * RAM: no .data, no .bss (the resident has no writable statics). SRAM0
 * holds the one RAM routine (.ramfunc, copied by Reset) at its bottom and the
 * stack at its top; SRAM1 (and with it b4's .b4keep at 0x20083F00) is never
 * touched. */
MEMORY
{
  FLASH : ORIGIN = 0x00080000, LENGTH = 16K
  RAM   : ORIGIN = 0x20000000, LENGTH = 16K
}

ENTRY(Reset)

SECTIONS
{
  .vector_table ORIGIN(FLASH) : { KEEP(*(.vector_table)) } > FLASH

  .text : ALIGN(4) { *(.text .text.*) FILL(0xFF); . = ALIGN(4); } > FLASH
  .rodata : ALIGN(4) { *(.rodata .rodata.*) . = ALIGN(4); } > FLASH

  .ramfunc : ALIGN(4)
  {
    _sramfunc = .;
    *(.ramfunc .ramfunc.*)
    . = ALIGN(4);
    _eramfunc = .;
  } > RAM AT > FLASH
  _siramfunc = LOADADDR(.ramfunc);

  .pad : ALIGN(4)
  {
    BYTE(0xFF);
    FILL(0xFF);
    . = ORIGIN(FLASH) + LENGTH(FLASH) - 16;
  } > FLASH

  .resident_info ORIGIN(FLASH) + LENGTH(FLASH) - 16 : { KEEP(*(.resident_info)) } > FLASH

  .data : { *(.data .data.*) } > RAM
  .bss (NOLOAD) : { *(.bss .bss.* COMMON) } > RAM

  /DISCARD/ : { *(.ARM.exidx .ARM.exidx.*) *(.ARM.extab*) }
}

ASSERT(SIZEOF(.data) == 0 && SIZEOF(.bss) == 0, "the resident has no writable statics");
ASSERT(SIZEOF(.resident_info) == 16, "the information block is 16 bytes");
ASSERT(_eramfunc <= ORIGIN(RAM) + 0x1000, ".ramfunc is bigger than 4 KB");
