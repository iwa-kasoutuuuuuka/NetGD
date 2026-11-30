MEMORY
{
	FLASH : ORIGIN = 0x00080000, LENGTH = 0x00020000 /* Flash0, 128K */
	flash1 (W!RX) : ORIGIN = 0x00100000, LENGTH = 0x00020000 /* Flash1, 128K */
	RAM   : ORIGIN = 0x20000000, LENGTH = 0x00008000 /* Sram0, 32K */
	sram1  (W!RX) : ORIGIN = 0x20080000, LENGTH = 0x00004000 /* Sram1, 16K */
	nfc    (W!RX) : ORIGIN = 0x20100000, LENGTH = 0x00001080 /* NFC SRAM, 4224 */
}

/* SRAM1 is a second, non-contiguous 16K bank (SRAM0 ends at 0x20008000,
 * SRAM1 starts at 0x20080000), so the RAM region cannot simply be made
 * longer. Giving it its own output section lets the big staging buffers move
 * off SRAM0, where they were crowding the stack: statics had grown to 19,904
 * of the 32K bank, leaving under 13K for the stack, and a 4K buffer in a deep
 * FAT call chain was enough to run off the end of it -- which shows up as a
 * HardFault on an undefined instruction inside memset.
 *
 * Stack headroom now (measured 2026-11-20 as _stack_start - __sheap in the
 * release ELF, default features): statics are 0x3260 = 12,896 bytes of SRAM0,
 * so the stack has 32,768 - 12,896 = 19,872 bytes (about 19 KB). The "under
 * 13K" above is the state before the buffers moved to SRAM1.
 *
 * NOLOAD: nothing zero-initialises this, so only put buffers here that are
 * always written before they are read.
 */
SECTIONS
{
  /* The FPGA bitstream is ~64K of a 128K flash bank, and the bank is not
   * where the code has to live: SAM3U4E has a second 128K plane at 0x00100000
   * that nothing used, so parking the bitstream there roughly halves flash
   * pressure on the code. Not contiguous with FLASH (which ends at 0x000A0000)
   * so, as with SRAM1, it needs its own region rather than a longer one. */
  .flash1 : ALIGN(4)
  {
    KEEP(*(.flash1 .flash1.*));
    . = ALIGN(4);
  } > flash1

  .sram1 (NOLOAD) : ALIGN(4)
  {
    *(.sram1 .sram1.*);
    . = ALIGN(4);
  } > sram1

  /* `b4` only: the persistent boot summary (psload::b4::PREV_ADDR), the
   * last 256 bytes of SRAM1 (two records) at a fixed address so the host can read it over
   * SWD without the ELF. NOLOAD, and outside `__sbss..__ebss` (see the
   * INSERT note below; before b4v2 Reset did zero it): it survives an MCU
   * reset without power loss. Empty (discarded) in every other build. If .sram1
   * ever grows into it, the link fails with an overlap. */
  /* Fixed at 0x20083F00 only when non-empty (b4): an empty .b4keep sits
   * behind .sram1 so the other builds keep all of SRAM1 (ps-run6h needs it). */
  .b4keep MAX(., 0x20083F00) (NOLOAD) : ALIGN(4)
  {
    KEEP(*(.b4keep .b4keep.*));
  } > sram1

  /* The NAND flash controller's SRAM, unused by this firmware. Empty on 4E,
   * where SRAM0 is not tight enough to be worth the NOLOAD caveat; it is
   * declared here only so both linker scripts stay the same shape. */
  .nfc (NOLOAD) : ALIGN(4)
  {
    *(.nfc .nfc.*);
    . = ALIGN(4);
  } > nfc
} INSERT AFTER .uninit;

/* Why AFTER .uninit and not AFTER .bss (fixed 2026-11-29, b4v2): cortex-m-rt
 * 0.7.3 sets `__ebss = .` right behind .bss, and `Reset` zeroes
 * `__sbss..__ebss` word by word. Inserted AFTER .bss, these sections moved
 * the location counter first, so `__ebss` became the end of the last one
 * (.nfc, 0x20100000): Reset zeroed everything from .bss up to the NFC SRAM --
 * the rest of SRAM0, the unmapped gap and its mirrors, all of SRAM1 (the
 * `.b4keep` record included) -- about 262,000 stores at the 4 MHz reset
 * clock (~0.4 s of boot). Behind .uninit (whose end only feeds
 * `__sheap = __euninit`), `__ebss` is the real end of .bss again. Nothing in
 * .sram1/.nfc is zeroed by the runtime any more (it never was on purpose:
 * every user writes before it reads, cdda::init zeroes RING). */
ASSERT(__ebss <= ORIGIN(RAM) + LENGTH(RAM), "__ebss is outside SRAM0: a section inserted after .bss moved it (Reset would zero up to it)");
ASSERT(SIZEOF(.b4keep) == 0 || ADDR(.b4keep) == 0x20083F00, ".b4keep must sit at psload::b4::PREV_ADDR (0x20083F00): .sram1 grew into it");
