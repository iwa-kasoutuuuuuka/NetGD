//! The SD card through the HSMCI, polled, read only, 1-bit bus: just enough
//! for `bootcore::fat` to read `NETGD.OGF`. The command sequence and the
//! register use follow `embassy-atsam3/src/hsmci.rs` and
//! `mcu/netgd/src/sdcard.rs` (HW-proven on the 6.0 with b4): CMD0, CMD8,
//! CMD55 + ACMD41 (HCS), CMD2, CMD3, CMD7, CMD16; CMD17 single blocks.
//! Identification at 400 kHz, reads at 12 MHz (6 MHz after a CRC error).
//!
//! A card that does not answer is retried like b4's `init_recover` (HW
//! 2026-11-29: after a warm reset CMD8 can time out for a while): the HSMCI
//! from scratch, CMD12 and CMD7(0) to leave a transfer the application may
//! have left open, a growing pause, 74+ clocks, CMD0, again.

use crate::hw::{self, rd, wr};

const HSMCI: u32 = 0x4000_0000;
const CR: u32 = HSMCI;
const MR: u32 = HSMCI + 0x04;
const DTOR: u32 = HSMCI + 0x08;
const SDCR: u32 = HSMCI + 0x0C;
const ARGR: u32 = HSMCI + 0x10;
const CMDR: u32 = HSMCI + 0x14;
const BLKR: u32 = HSMCI + 0x18;
const CSTOR: u32 = HSMCI + 0x1C;
const RSPR: u32 = HSMCI + 0x20;
const RDR: u32 = HSMCI + 0x30;
const SR: u32 = HSMCI + 0x40;
const DMA: u32 = HSMCI + 0x50;
const CFG: u32 = HSMCI + 0x54;

const SR_CMDRDY: u32 = 1 << 0;
const SR_RXRDY: u32 = 1 << 1;
const SR_NOTBUSY: u32 = 1 << 5;
const SR_RINDE: u32 = 1 << 16;
const SR_RDIRE: u32 = 1 << 17;
const SR_RCRCE: u32 = 1 << 18;
const SR_RENDE: u32 = 1 << 19;
const SR_RTOE: u32 = 1 << 20;
const SR_DCRCE: u32 = 1 << 21;
const SR_DTOE: u32 = 1 << 22;
const SR_XFRDONE: u32 = 1 << 27;
const SR_OVRE: u32 = 1 << 30;
const SR_UNRE: u32 = 1 << 31;
const SR_DATA_ERR: u32 = SR_DCRCE | SR_DTOE | SR_OVRE | SR_UNRE;

const CMDR_RSP48: u32 = 1 << 6;
const CMDR_RSP136: u32 = 2 << 6;
const CMDR_SPCMD_INIT: u32 = 1 << 8;
const CMDR_OPENDRAIN: u32 = 1 << 11;
const CMDR_MAXLAT: u32 = 1 << 12;
const CMDR_START_DATA: u32 = 1 << 16;
const CMDR_READ: u32 = 1 << 18;

/// PA3..PA8: MCCK, MCCDA, MCDA0..3 (peripheral A).
const SD_PINS: u32 = 0x1F8;

/// `MR.CLKDIV` for 400 kHz, 12 MHz, 6 MHz at MCK 96 MHz (SD clock =
/// MCK / (2 (div + 1))).
const DIV_400K: u32 = 119;
const DIV_12M: u32 = 3;
const DIV_6M: u32 = 7;

/// b4's `RECOVER_MS` (sdcard.rs): the pauses before the 2nd..7th try.
const RECOVER_MS: [u32; 6] = [20, 100, 300, 800, 1500, 3000];

/// Status-register polls per wait (command response, NOTBUSY, XFRDONE):
/// about 0.1-0.2 s. The data phase of one block has its own budget,
/// [`DATA_SPIN`], for all 128 words together. One try of a block read is
/// then bounded well below a second, and each try rewinds the watchdog
/// (R211, Fable F6: with 10 M per word, one bad block could outlast the
/// 16 s watchdog).
const SPIN: u32 = 2_000_000;
const DATA_SPIN: u32 = 8_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rsp {
    None,
    Short,
    Long,
}

fn mr(div: u32) -> u32 {
    // CLKDIV, PWSDIV 7, RDPROOF, WRPROOF
    div | 7 << 8 | 1 << 11 | 1 << 12
}

/// The HSMCI from scratch: peripheral clock off and on, pins, SWRST,
/// 400 kHz, 1-bit, maximum timeouts.
fn controller_init() {
    hw::periph_off(hw::PID_HSMCI);
    hw::delay_us(10);
    hw::periph_on(hw::PID_HSMCI);
    wr(hw::PIOA + hw::PIO_PDR, SD_PINS);
    wr(hw::PIOA + hw::PIO_ABSR, rd(hw::PIOA + hw::PIO_ABSR) & !SD_PINS);
    wr(hw::PIOA + hw::PIO_PUER, SD_PINS);
    wr(CR, 1 << 7); // SWRST
    wr(CR, 1 << 1 | 1 << 3); // MCIDIS, PWSDIS
    wr(CR, 1 << 0 | 1 << 3); // MCIEN, PWSDIS
    wr(MR, mr(DIV_400K));
    wr(DTOR, 0xF | 7 << 4);
    wr(CSTOR, 2 | 7 << 4);
    wr(SDCR, 0); // slot A, 1-bit
    wr(CFG, 1 << 4); // FERRCTRL
    wr(DMA, 0);
}

/// SWRST keeping the configuration (after a failed command).
fn soft_reset() {
    let (m, d, s, c, g) = (rd(MR), rd(DTOR), rd(SDCR), rd(CSTOR), rd(CFG));
    wr(CR, 1 << 7);
    wr(MR, m);
    wr(DTOR, d);
    wr(SDCR, s);
    wr(CSTOR, c);
    wr(CFG, g);
    wr(CR, 1 << 0 | 1 << 3);
}

/// The SD lines back to PIO inputs and the HSMCI off (contract P1/P5).
pub fn off() {
    wr(CR, 1 << 7);
    wr(CR, 1 << 1);
    hw::periph_off(hw::PID_HSMCI);
    wr(hw::PIOA + hw::PIO_ODR, SD_PINS);
    wr(hw::PIOA + hw::PIO_PER, SD_PINS);
}

fn init_clocks() {
    wr(CMDR, CMDR_SPCMD_INIT | CMDR_OPENDRAIN);
    let mut n = 0;
    while rd(SR) & SR_CMDRDY == 0 && n < SPIN {
        n += 1;
    }
}

fn cmd(nb: u32, arg: u32, rsp: Rsp, open_drain: bool, ignore_crc: bool) -> Result<u32, ()> {
    wr(ARGR, arg);
    let t = match rsp {
        Rsp::None => 0,
        Rsp::Short => CMDR_RSP48,
        Rsp::Long => CMDR_RSP136,
    };
    wr(CMDR, nb | t | CMDR_MAXLAT | if open_drain { CMDR_OPENDRAIN } else { 0 });
    let mut n = 0;
    loop {
        let sr = rd(SR);
        if sr & SR_CMDRDY != 0 {
            let bad = if ignore_crc { SR_RTOE } else { SR_RTOE | SR_RCRCE | SR_RINDE | SR_RDIRE | SR_RENDE };
            if rsp != Rsp::None && sr & bad != 0 {
                soft_reset();
                return Err(());
            }
            break;
        }
        n += 1;
        if n == SPIN {
            soft_reset();
            return Err(());
        }
    }
    let r = rd(RSPR);
    if rsp == Rsp::Long {
        // drain the rest of the 4-word response FIFO
        let _ = (rd(RSPR), rd(RSPR), rd(RSPR));
    }
    Ok(r)
}

fn wait_notbusy() -> bool {
    let mut n = 0;
    while rd(SR) & SR_NOTBUSY == 0 {
        n += 1;
        if n == SPIN {
            soft_reset();
            return false;
        }
    }
    true
}

pub struct Card {
    /// SDHC / SDXC: block addresses; SDSC: byte addresses.
    hc: bool,
    slow: bool,
}

fn identify() -> Option<Card> {
    init_clocks();
    let _ = cmd(0, 0, Rsp::None, true, false);
    // CMD8: 2.7-3.6 V, check pattern 0xAA. No answer: a version 1 card.
    let mut v2 = false;
    for _ in 0..5 {
        if let Ok(r) = cmd(8, 0x1AA, Rsp::Short, true, false) {
            v2 = r & 0xFFF == 0x1AA;
            break;
        }
    }
    let arg = if v2 { 0x40FF_8000 } else { 0x00FF_8000 };
    let mut ocr = 0;
    let mut ready = false;
    for _ in 0..400 {
        hw::wdt_rewind();
        if cmd(55, 0, Rsp::Short, true, false).is_err() {
            return None;
        }
        if let Ok(v) = cmd(41, arg, Rsp::Short, true, true) {
            ocr = v;
            if ocr & 1 << 31 != 0 {
                ready = true;
                break;
            }
        }
        hw::delay_ms(5);
    }
    if !ready {
        return None;
    }
    cmd(2, 0, Rsp::Long, true, false).ok()?;
    let rca = cmd(3, 0, Rsp::Short, false, false).ok()? & 0xFFFF_0000;
    cmd(7, rca, Rsp::Short, false, false).ok()?;
    if !wait_notbusy() {
        return None;
    }
    cmd(16, 512, Rsp::Short, false, false).ok()?;
    wr(MR, mr(DIV_12M));
    Some(Card { hc: v2 && ocr & 1 << 30 != 0, slow: false })
}

/// Bring the card up, with b4's retry ladder. `None`: no card answered
/// (result code 2, "no card"). Takes up to ~6 s without a card.
pub fn init() -> Option<Card> {
    controller_init();
    if let Some(c) = identify() {
        return Some(c);
    }
    for &ms in RECOVER_MS.iter() {
        controller_init();
        let _ = cmd(12, 0, Rsp::Short, false, true);
        let _ = cmd(7, 0, Rsp::None, false, false);
        hw::delay_ms(ms);
        for _ in 0..4 {
            init_clocks();
        }
        let _ = cmd(0, 0, Rsp::None, true, false);
        hw::delay_ms(2);
        if let Some(c) = identify() {
            return Some(c);
        }
    }
    None
}

impl Card {
    fn read_once(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), bool> {
        if !wait_notbusy() {
            return Err(false);
        }
        wr(DMA, 0);
        wr(BLKR, 1 | 512 << 16);
        wr(ARGR, if self.hc { lba } else { lba.wrapping_mul(512) });
        wr(CMDR, 17 | CMDR_RSP48 | CMDR_MAXLAT | CMDR_START_DATA | CMDR_READ);
        let mut acc = 0u32;
        let mut n = 0;
        loop {
            let sr = rd(SR);
            acc |= sr;
            if sr & SR_CMDRDY != 0 {
                if sr & (SR_RTOE | SR_RCRCE | SR_RINDE | SR_RDIRE | SR_RENDE) != 0 {
                    soft_reset();
                    return Err(false);
                }
                break;
            }
            n += 1;
            if n == SPIN {
                soft_reset();
                return Err(false);
            }
        }
        let mut n = 0;
        for chunk in buf.chunks_exact_mut(4) {
            loop {
                let sr = rd(SR);
                acc |= sr;
                if sr & SR_RXRDY != 0 {
                    break;
                }
                if sr & SR_DATA_ERR != 0 {
                    soft_reset();
                    return Err(true);
                }
                n += 1;
                if n == DATA_SPIN {
                    soft_reset();
                    return Err(false);
                }
            }
            chunk.copy_from_slice(&rd(RDR).to_le_bytes());
        }
        let mut n = 0;
        loop {
            let sr = rd(SR);
            acc |= sr;
            if sr & SR_XFRDONE != 0 {
                break;
            }
            n += 1;
            if n == SPIN {
                soft_reset();
                return Err(false);
            }
        }
        if acc & SR_DATA_ERR != 0 {
            soft_reset();
            return Err(true);
        }
        Ok(())
    }
}

impl bootcore::fat::BlockRead for Card {
    /// Rewinds the watchdog before every try (`bootcore::flash` docs). Three tries; a
    /// data CRC error drops the clock to 6 MHz for the rest of the run.
    fn read_block(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), ()> {
        for _ in 0..3 {
            hw::wdt_rewind();
            match self.read_once(lba, buf) {
                Ok(()) => return Ok(()),
                Err(crc) => {
                    if crc && !self.slow {
                        self.slow = true;
                        wr(MR, mr(DIV_6M));
                    }
                }
            }
        }
        Err(())
    }
}
