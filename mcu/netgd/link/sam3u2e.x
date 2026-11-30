MEMORY
{
	/* SAM3U2E has a single 128K flash plane -- there is no 0x00100000
	 * plane to park the bitstream in, so it shares FLASH with the code.
	 * That is the whole reason this part is tight: 4E spends 128K on code
	 * and a second 128K on the bitstream; 2E has to fit both in one bank. */
	FLASH : ORIGIN = 0x00080000, LENGTH = 0x00020000 /* Flash0, 128K */
	RAM   : ORIGIN = 0x20000000, LENGTH = 0x00004000 /* Sram0, 16K */
	sram1 (W!RX) : ORIGIN = 0x20080000, LENGTH = 0x00004000 /* Sram1, 16K */
	nfc   (W!RX) : ORIGIN = 0x20100000, LENGTH = 0x00001080 /* NFC SRAM, 4224 */
}

/* Stack headroom (computed 2026-11-20 as _stack_start - __sheap in the
 * `board-v60,resident` release ELF): SRAM0 is 16K, statics (.data + .bss +
 * .uninit) take 0x2268 = 8,808 bytes, so the stack has 16,384 - 8,808 = 7,576
 * bytes, about 7.4 KB (not "about 2 KB"). .sram1 and .nfc are separate banks
 * and do not count against it. The number moves with the feature set. */

/* See link/sam3u4e.x for what each of these sections is for; the only
 * difference here is that .flash1 has no second plane to go to. */
SECTIONS
{
  .flash1 : ALIGN(4)
  {
    KEEP(*(.flash1 .flash1.*));
    . = ALIGN(4);
  } > FLASH

  .sram1 (NOLOAD) : ALIGN(4)
  {
    *(.sram1 .sram1.*);
    . = ALIGN(4);
  } > sram1

  /* `b4` only: the persistent boot summary at a fixed address (see
   * link/sam3u4e.x and psload::b4::PREV_ADDR). Empty in other builds. */
  /* Fixed at 0x20083F00 only when non-empty (b4): an empty .b4keep sits
   * behind .sram1 so the other builds keep all of SRAM1 (ps-run6h needs it). */
  .b4keep MAX(., 0x20083F00) (NOLOAD) : ALIGN(4)
  {
    KEEP(*(.b4keep .b4keep.*));
  } > sram1

  /* The NAND flash controller's SRAM. Nothing in this firmware drives the
   * NFC, so on 2E its 4,224 bytes are the one block of RAM available for
   * free -- which is exactly enough for cdda::RING. NOLOAD, so anything
   * put here must be written before it is read (cdda::init zeroes it). */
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
