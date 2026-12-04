//! R212: firmware update over the BBA, b4's side
//! (`docs/research/ag16k-b8-bba-update-plan.md`; the pure part, the rules
//! and their tests: `psload::b8ogf`). Only behind the resident (feature
//! `resident`) and with `NETGD_B4_OGFW` not 0.
//!
//! NetGD's vendor packet `0xE0` (`IMAGE_CTL`, the main firmware's `ide.rs`),
//! answered before every table of the service:
//!
//! - `E0 03` VERSION: "OGDM", protocol 3, feature bit `FEATURE_OGFW` (the
//!   tool's second identification step after `52 00`);
//! - `E0 0A` INFO: the session, the file the boot mapped, the running
//!   application's length / trailer;
//! - `E0 0B` OPEN, `E0 0C` WRITE (one 512-byte data-out, PIO write flow
//!   control, CMD24 then CMD17 and a compare), `E0 0D` VERIFY (the payload
//!   read back from the card, CRC-32), `E0 0E` APPLY (the file checked from
//!   the card, GOOD, then `ogfw_apply_reset`).
//!
//! Only sectors inside `NETGD.OGF`'s extents as the boot mapped them are
//! ever written (`b8ogf::Sess::write` gives the LBA, `lba_in_file` checks it
//! again). Every refusal is CHECK 5/24/00; INFO says why. A host that breaks
//! the data-out (more words than the byte count, no words) ends the exchange
//! without a completion, as a SET_MODE data-out that never came: no stop.
//! Logged as `PF b4 ogfw ...`.

use super::{
    ack, card, check, complete, count, cpop, crd, cwr, data_in, gone, irq_wait, lvl2, lvl2_live, post, s, wait_ms, wr_rb,
    byte_count, Pkt, Src, HOST_WAIT_MS, R, X, X0,
};
use super::super::{dwt, ms};
use bootcore::ogfw;
use defmt::{info, warn};
use psload::b4 as t;
use psload::b8ogf as b8;
use psload::run6 as r6;
use psload::run6e as e;

/// Written at the first `0xE0` (`sess`): uninit, so it is .bss, not .data.
static mut SESS: core::mem::MaybeUninit<b8::Sess> = core::mem::MaybeUninit::uninit();
static mut MAPPED: bool = false;
/// The sector of a WRITE (the data-out lands here; SRAM0 .bss).
static mut WBUF: [u8; 512] = [0; 512];

fn sess() -> &'static mut b8::Sess {
    let p = unsafe { &mut *core::ptr::addr_of_mut!(SESS) };
    // the boot's map, once (b4_card.rs `ogf_check` ran before the service)
    if !unsafe { MAPPED } {
        unsafe { MAPPED = true };
        let sv = p.write(b8::Sess::new());
        sv.set_map(card::ogfw_map(), card::OGFW_MAX_FILE);
    }
    unsafe { p.assume_init_mut() }
}

/// The running application's descriptor length and trailer word.
fn own() -> (u32, u32) {
    use bootcore::app::{APP_BASE, DESC_OFF};
    let len = unsafe { core::ptr::read_volatile((APP_BASE + DESC_OFF + 8) as *const u32) };
    let tr = if (4..=bootcore::app::APP_MAX_LEN).contains(&len) {
        unsafe { core::ptr::read_volatile((APP_BASE + len - 4) as *const u32) }
    } else {
        0
    };
    (len, tr)
}

fn allowed() -> bool {
    crate::resident::request_allowed(crate::resident::boot_report())
}

/// bootcore takes `b` as this board's application header.
fn header_ok(b: &[u8; 512]) -> bool {
    match ogfw::parse_header(b) {
        Ok(h) => h.kind == ogfw::KIND_APP && ogfw::check_header(&h, bootcore::part::Part::Sam3u2e).is_ok(),
        Err(_) => false,
    }
}

/// CRC-32 of file sectors `1..n` as the card holds them now.
fn card_crc(m: &b8::Map, n: u32) -> R<Option<u32>> {
    let mut c = b8::PayloadCrc::new();
    let mut b = [0u8; 512];
    for i in 1..n {
        let ok = b8::lba_of(m, i).is_some_and(|l| card::ogfw_read(l, &mut b));
        if !ok {
            return Ok(None);
        }
        c.feed(&b);
        if i % 16 == 0 {
            check()?;
        }
    }
    Ok(Some(c.finish()))
}

/// APPLY's look at the card (`b8ogf::OnCard`).
fn on_card(m: &b8::Map) -> R<b8::OnCard> {
    let mut head = [0u8; 512];
    let mut last = [0u8; 512];
    let n = m.sectors();
    let rd = b8::lba_of(m, 0).is_some_and(|l| card::ogfw_read(l, &mut head))
        && b8::lba_of(m, n - 1).is_some_and(|l| card::ogfw_read(l, &mut last));
    let (len, hdr_crc) = b8::header_fields(&head).unwrap_or((0, 0));
    let tail = u32::from_le_bytes([last[508], last[509], last[510], last[511]]);
    let (own_len, own_tr) = own();
    let hdr = if rd {
        ogfw::app_differs(&head, tail, own_len, own_tr, bootcore::part::Part::Sam3u2e).map_err(|_| ())
    } else {
        Err(())
    };
    // the payload CRC only for a file the image fills exactly
    let crc = if hdr.is_ok() && len.checked_add(512) == Some(m.size) { card_crc(m, n)? } else { None };
    let page = super::super::flash::memo_page();
    let memo = crc.is_some_and(|c| t::ogf_memo_holds(&page, len, tail, c));
    Ok(b8::OnCard { hdr, len, hdr_crc, card_crc: crc, memo, allowed: allowed() })
}

/// WRITE's data-out: 256 words in one DRQ block, PIO write flow control on
/// (the host sees DRQ only while the 32-word FIFO has room; the core raises
/// BSY after the 256th word), popped while the host writes. Ok(false): the
/// host broke it off, or a newer command came.
fn data_out_512(tok: u16, x: &mut X) -> R<bool> {
    let seq = r6::cmd_seq(tok);
    let dst = unsafe { &mut *core::ptr::addr_of_mut!(WBUF) };
    let mut crc = e::CRC_INIT;
    cwr(r6::SL_XFER, b8::XFER_PIO_WR)?;
    wr_rb(r6::SL_IRR, 0, 0x00FF, r6::BRT_IRR, &mut x.rt)?;
    byte_count(512, &mut x.rt)?;
    wr_rb(r6::SL_ERROR, 0, 0x00FF, r6::BRT_ERR, &mut x.rt)?;
    let st0 = crd(r6::SL_HOSTRD)? & 0xFF;
    let c0 = dwt::now();
    let ok = 'out: {
        if post(tok, r6::ST_DATA_IN, st0, &mut x.rt)?.1 {
            break 'out false;
        }
        x.irq = irq_wait(c0)?;
        let mut got = 0u16;
        let mut t_last = ms();
        while got < b8::SECTOR_WORDS {
            let left = b8::SECTOR_WORDS - got;
            let lv = lvl2_live()?;
            let pop = match lv {
                Some((_, hi)) if hi > b8::FIFO_WORDS || hi > left => {
                    x.nd = t::ND_OUT;
                    break 'out false;
                }
                Some((lo, _)) => lo,
                None => 0,
            };
            if pop == 0 {
                if gone(seq)? {
                    break 'out false;
                }
                if ms().wrapping_sub(t_last) > HOST_WAIT_MS {
                    count(t::C_NHOST, 1);
                    x.nd = t::ND_OUT;
                    break 'out false;
                }
                check()?;
                continue;
            }
            for _ in 0..pop {
                let (l1, l2) = lvl2()?;
                if !b8::pop_stream_ok(l1, l2, b8::SECTOR_WORDS - got) {
                    x.nd = t::ND_OUT;
                    break 'out false;
                }
                let w = cpop()?;
                crc = super::crc1(crc, w);
                dst[2 * got as usize] = w as u8;
                dst[2 * got as usize + 1] = (w >> 8) as u8;
                got += 1;
            }
            t_last = ms();
        }
        true
    };
    if ok {
        super::bsy(tok)?;
    }
    cwr(r6::SL_XFER, r6::XFER_OFF)?;
    x.n = 512;
    x.crc = !crc;
    Ok(ok)
}

/// One `0xE0` packet (out of line: the service loop stays as it was).
#[inline(never)]
pub(super) fn serve(k: u32, p: &Pkt, pk: &[u8; 12]) -> R<()> {
    let c = b8::decode(pk).unwrap_or(b8::Cmd::Bad);
    let mut x = X0;
    let tok = p.tok;
    if !ack(tok, &mut x.rt)? {
        warn!("PF b4 ogfw sub=0x{=u8:02x} dropped (ack)", pk[1]);
        return Ok(());
    }
    x.st |= t::XS_ACK;
    let ss = sess();
    let mut apply = false;
    let r: Result<(), b8::Why> = match c {
        b8::Cmd::Version | b8::Cmd::Info => {
            let buf = &mut s().buf;
            let n = if c == b8::Cmd::Version {
                let gf = crate::resident::ogdm_gen_flags();
                buf[..b8::VERSION_LEN].copy_from_slice(&b8::version_reply(gf, b"netgd-b4 ogfw"));
                // R215: the SD write session (`E0 10..13`)
                if super::super::SDW {
                    buf[5] |= psload::sdw::FEATURE_SDW;
                }
                b8::VERSION_LEN
            } else {
                let (ol, ot) = own();
                let fl = if allowed() { b8::INFO_F_ALLOWED } else { 0 } | if card::card_in() { b8::INFO_F_CARD } else { 0 };
                buf[..b8::INFO_LEN].copy_from_slice(&ss.info(fl, ol, ot));
                b8::INFO_LEN
            };
            if !data_in(tok, Src::Buf(0, n as u16), n as u32, &mut x)? {
                x.st |= t::XS_DROP;
                warn!("PF b4 ogfw sub=0x{=u8:02x} dropped nd={=u8}", pk[1], x.nd);
                return Ok(());
            }
            x.st |= t::XS_DATA;
            Ok(())
        }
        b8::Cmd::Open => ss.open(card::ogfw_now()),
        b8::Cmd::Write(idx) => {
            if !data_out_512(tok, &mut x)? {
                x.st |= t::XS_DROP;
                warn!("PF b4 ogfw write idx={=u32} dropped nd={=u8}", idx, x.nd);
                return Ok(());
            }
            x.st |= t::XS_DATA;
            let d = unsafe { &*core::ptr::addr_of!(WBUF) };
            let hok = idx == 0 && b8::header_fields(d).is_some() && header_ok(d);
            match ss.write(idx, d, hok, card::card_in()) {
                Ok(lba) => {
                    let ok = card::ogfw_write(lba, d);
                    ss.write_done(ok);
                    if idx == 0 || !ok {
                        info!("PF b4 ogfw write idx={=u32} lba={=u32} ok={=bool}", idx, lba, ok);
                    }
                    if ok {
                        Ok(())
                    } else {
                        Err(b8::Why::Io)
                    }
                }
                Err(w) => Err(w),
            }
        }
        b8::Cmd::Verify(want) => match ss.verify(want) {
            Ok(()) => {
                let m = ss.map.unwrap_or(b8::Map::EMPTY);
                super::bsy(tok)?;
                let got = card_crc(&m, m.sectors())?;
                info!("PF b4 ogfw verify want=0x{=u32:08x} card={=?}", want, got);
                ss.verify_done(got)
            }
            Err(w) => Err(w),
        },
        b8::Cmd::Apply(want) => match ss.apply_allowed() {
            Ok(()) => {
                let m = ss.map.unwrap_or(b8::Map::EMPTY);
                super::bsy(tok)?;
                let oc = on_card(&m)?;
                let v = b8::apply_verdict(m.size, want, &oc);
                info!("PF b4 ogfw apply want=0x{=u32:08x} len={=u32} card={=?} memo={=bool}", want, oc.len, oc.card_crc, oc.memo);
                apply = v.is_ok();
                if let Err(w) = v {
                    ss.err = w;
                }
                v
            }
            Err(w) => Err(w),
        },
        b8::Cmd::Bad => {
            ss.err = b8::Why::BadCmd;
            Err(b8::Why::BadCmd)
        }
    };
    let sv = s();
    let a = match r {
        Ok(()) => e::GOOD,
        Err(_) => e::check(&mut sv.d, e::SENSE_ILLEGAL, e::ASC_BAD_FIELD, 0),
    };
    let (err, st) = match a {
        e::Act::Done { err, st, .. } => (err, st),
        _ => (0, r6::ST_ATA_IDLE),
    };
    complete(tok, err, st, false, &mut x)?;
    if !matches!(c, b8::Cmd::Write(_)) || r.is_err() {
        info!("PF b4 ogfw k={=u32} sub=0x{=u8:02x} why={=u8} st={=u8}", k, pk[1], if r.is_ok() { 0 } else { ss.err as u8 }, ss.st as u8);
    }
    if apply && x.st & t::XS_DONE != 0 {
        // the host has its GOOD; give it a moment to read it, then reset
        wait_ms(200)?;
        super::super::ogfw_apply_reset();
    }
    Ok(())
}
