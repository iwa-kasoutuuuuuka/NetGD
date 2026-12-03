/* RESIDENT LAYOUT FOR THE GDEMU 6.0 (cargo features `board-v60,resident`,
 * which turn on `bootcore/layout-16k`): the application sits behind the
 * 16 KB resident (mcu/resident), at APP_BASE = 0x00084000, and ends below
 * 0x0009FE00: page 510 (0x9FE00) is a spare and page 511 (0x9FF00) the b4
 * boot / fault record (`psload::b4::FLASH_REC_ADDR`), neither of them the
 * image's (owner decision R211, docs/research/ag16k-b7-resident-plan.md 2-1).
 * Otherwise the same as link/sam3u2e_resident.x (the v5.5 2E, 8 KB
 * resident), plus `.b4keep` from link/sam3u2e.x, and `__eimage`, the end of
 * the image (b4_flash.rs).
 */
MEMORY
{
	/* SAM3U2E has a single 128K flash plane -- there is no 0x00100000
	 * plane to park the bitstream in, so it shares FLASH with the code.
	 * That is the whole reason this part is tight: 4E spends 128K on code
	 * and a second 128K on the bitstream; 2E has to fit both in one bank. */
	FLASH : ORIGIN = 0x00084000, LENGTH = 0x0001BE00 /* Flash0 behind the 16K resident, up to the spare page 0x9FE00 */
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
    __bitstream_addr = .;
    KEEP(*(.flash1 .flash1.*));
    . = ALIGN(4);
  } > FLASH

  /* Closes plane 0, after the bitstream: on 2E the bitstream is part of the
   * image, and the trailer is its last four bytes. */
  .image_pad : ALIGN(4)
  {
    FILL(0xFFFFFFFF);
    . = ALIGN(. + 4, 512) - 4;
  } > FLASH

  .image_crc : ALIGN(4)
  {
    KEEP(*(.image_crc));
  } > FLASH

  .sram1 (NOLOAD) : ALIGN(4)
  {
    *(.sram1 .sram1.*);
    . = ALIGN(4);
  } > sram1

  /* `b4` only: the persistent boot summary at a fixed address (see
   * link/sam3u2e.x and psload::b4::PREV_ADDR). Empty in other builds. */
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

/* The descriptor lives right behind the vector table, the extension block
 * behind the descriptor; .text starts behind the extension block. (Assigned
 * here, before cortex-m-rt's own PROVIDE.) */
_stext = ORIGIN(FLASH) + 0x140;

SECTIONS
{
  .app_desc ORIGIN(FLASH) + 0x100 : { KEEP(*(.app_desc)); } > FLASH
} INSERT AFTER .vector_table;

SECTIONS
{
  .app_ax ORIGIN(FLASH) + 0x120 : { KEEP(*(.app_ax)); } > FLASH
} INSERT AFTER .app_desc;

ASSERT(SIZEOF(.vector_table) <= 0x100, "the vector table does not fit in the 0x100 bytes before .app_desc");
ASSERT(SIZEOF(.app_desc) == 32, ".app_desc must be exactly 32 bytes (src/resident.rs)");
ASSERT(SIZEOF(.app_ax) == 32, ".app_ax must be exactly 32 bytes (src/resident.rs)");
ASSERT(SIZEOF(.image_crc) == 4, ".image_crc must be exactly 4 bytes (src/resident.rs)");
ASSERT((ADDR(.image_crc) + 4) % 512 == 0, "the image (trailer included) must be a multiple of 512 bytes");

ASSERT(SIZEOF(.b4keep) == 0 || ADDR(.b4keep) == 0x20083F00, ".b4keep must sit at psload::b4::PREV_ADDR (0x20083F00): .sram1 grew into it");
ASSERT(ORIGIN(FLASH) == 0x00084000, "APP_BASE of the 16 KB layout (bootcore::app::APP_BASE)");
ASSERT(ADDR(.image_crc) + 4 <= 0x0009FE00, "the image reaches the spare page / the b4 record page");
/* The end of the image (trailer included): b4_flash.rs refuses to write
 * the record page if this ever reached it. */
__eimage = ADDR(.image_crc) + SIZEOF(.image_crc);
