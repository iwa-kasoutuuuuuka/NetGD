//! CD_READ's other forms for the b4 firmware (B7 §2.6, LOG R224), as pure
//! logic. `run6h::plan_h`'s `rd` serves FAD addressing, user data
//! (`0x2_`), DMA or up to 16 sectors of PIO, inside one track's data. This
//! file plans every CD_READ / CD_READ2 of a b4 build ([`plan_x`]):
//!
//! - the reads `rd` serves stay the same acts (`HAct::Dma`, `Act::Read`),
//!   so the firmware's paths for them are the ones proven on hardware; a
//!   PIO read may now be longer than 16 sectors;
//! - MSF addressing (byte 1 bit 0), CD_READ2 (0x31: the count in bytes
//!   6..7);
//! - the other data selects and expected types, an audio track's sectors,
//!   and a start in a track's pregap: [`HAct::Var`] with a [`VRd`], a
//!   stream of sectors each a byte range of the 2352-byte raw sector
//!   ([`lay`]), after `zeros` pregap sectors of zeros.
//!
//! The firmware builds each raw sector from what the track file stores
//! ([`canon`]: 2352 as it is; 2336 = Mode 2 without sync + header; 2048 =
//! user data only) and sends the range. Stock GDEMU 6.0's answers where
//! measured (LOG R119 / R120 / R144 / R174..R181) are noted; the rest
//! follows the GD-ROM packet format and is not measured on stock.

use crate::run6h::*;

/// Bytes of a raw sector.
pub const RAW: u32 = 2352;
/// A DMA read ([`VRd::fl`]).
pub const V_DMA: u8 = 1;
/// The data length follows the first data sector's form (an untyped read
/// of a Mode 2 track stored with its subheader): planned as Form 1,
/// [`resolve`]d by the firmware after it read that sector.
pub const V_FORM: u8 = 2;
/// What a Form 2 sector's data has more than a Form 1 sector's.
pub const FORM2_MORE: u16 = 2324 - 2048;
/// Words of one FIFO chunk of a [`VRd`] DMA read: whole bursts, and the
/// window (`WIN_SECTORS` * 2048 bytes) holds it next to [`VR_BYTES`].
pub const VCHUNK_WORDS: u32 = 3584;
/// The window's tail that holds one raw sector.
pub const VR_BYTES: u32 = 3072;
const _: () = assert!(
    VCHUNK_WORDS % BURST_WORDS == 0
        && VCHUNK_WORDS <= PREFILL_WORDS
        && VCHUNK_WORDS * 2 + VR_BYTES == WIN_SECTORS * SECTOR_BYTES
        && RAW <= VR_BYTES
);

/// One read outside `rd`'s form: `cnt` sectors from FAD `fad`, the first
/// `zeros` in the track's pregap (`zb` zero bytes each), the others bytes
/// `off .. off + len` of the raw sector of track `ti` (index in the disc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VRd {
    pub fad: u32,
    pub cnt: u32,
    pub zeros: u32,
    pub zb: u16,
    pub off: u16,
    pub len: u16,
    /// PIO: the most bytes of one DRQ block (the PACKET byte count, even;
    /// a longer sector goes in several blocks).
    pub blk: u16,
    pub ti: u8,
    pub fl: u8,
}
impl VRd {
    /// Bytes of sector `i` of the read.
    pub const fn sec_bytes(&self, i: u32) -> u32 {
        if i < self.zeros {
            self.zb as u32
        } else {
            self.len as u32
        }
    }
    pub const fn bytes(&self) -> u32 {
        self.zeros * self.zb as u32 + (self.cnt - self.zeros) * self.len as u32
    }
    pub const fn words(&self) -> u32 {
        self.bytes() / 2
    }
    /// Byte `pos` of the stream: (the sector, the byte in it).
    pub const fn at(&self, pos: u32) -> (u32, u32) {
        let z = self.zeros * self.zb as u32;
        if pos < z {
            (pos / self.zb as u32, pos % self.zb as u32)
        } else {
            let q = pos - z;
            (self.zeros + q / self.len as u32, q % self.len as u32)
        }
    }
    pub const fn dma(&self) -> bool {
        self.fl & V_DMA != 0
    }
    /// The PIO block at byte `pos` of the stream: (the sector, the byte in
    /// it, the block's bytes): to the sector's end, [`VRd::blk`] at most.
    pub const fn pio_block(&self, pos: u32) -> (u32, u32, u32) {
        let (i, so) = self.at(pos);
        let n = self.sec_bytes(i) - so;
        (i, so, if n < self.blk as u32 { n } else { self.blk as u32 })
    }
}

/// Zero words after the last chunk of a DMA read of `nw` words: the core
/// grants DMARQ for whole bursts only (`ide_device.py`), so a tail shorter
/// than one would never leave. They are not counted (byte count, head);
/// the host takes them or stops at its own length (LOG R191).
pub const fn dma_pad_words(nw: u32) -> u32 {
    nw.wrapping_neg() & (BURST_WORDS - 1)
}

/// The FIFO level standing at the pad's words this long ends a padded
/// read: every data word has left (the level only passes there inside the
/// last burst, ~2 us at Holly's pace), the host stopped at its own length
/// (`discimg::atapi::DmaPadDrain`, LOG R191).
pub const PAD_SETTLE_US: u32 = 2_000;

/// `NETGD_CDRD_PAD` at build time. Unset / `1`: a DMA read whose bytes are
/// not a multiple of 32 is padded ([`dma_pad_words`]). `0`: such a read is
/// refused 5/24/00 (the fallback, should the padded tail not end cleanly
/// on hardware); the host reads those by PIO.
pub const PAD: bool = match option_env!("NETGD_CDRD_PAD") {
    None => true,
    Some(v) => match v.as_bytes() {
        b"" | b"1" => true,
        b"0" => false,
        _ => panic!("NETGD_CDRD_PAD: 1 or 0"),
    },
};
/// May a DMA read of `x` go out with padding policy `pad`?
pub const fn dma_len_ok(x: &VRd, pad: bool) -> bool {
    pad || !x.dma() || x.bytes() % 32 == 0
}

/// Where a track's stored sector goes in the raw sector: 0 (2352), 16
/// (2336: after sync + header), else the user data's place (16 Mode 1, 24
/// Mode 2).
pub const fn canon_at(ss: u16, tm: u8) -> u32 {
    match ss {
        2352 => 0,
        2336 => 16,
        _ => {
            if tm == TM_MODE2 {
                24
            } else {
                16
            }
        }
    }
}
const fn bcd(v: u32) -> u8 {
    ((v / 10 % 10) << 4 | v % 10) as u8
}
/// A raw sector's first 16 bytes: sync, the address `fad` as BCD minute /
/// second / frame, the mode (`discimg::atapi::mode2_raw_header`; stock's
/// `0x10` reads of a 2336-byte CDI track carry the same, R119).
pub const fn raw_head(fad: u32, mode: u8) -> [u8; 16] {
    let mut h = [0xFFu8; 16];
    h[0] = 0;
    h[11] = 0;
    h[12] = bcd(fad / 4500);
    h[13] = bcd(fad / 75 % 60);
    h[14] = bcd(fad % 75);
    h[15] = mode;
    h
}
/// The raw sector at `r[..2352]` once the stored sector of `ss` bytes is
/// at [`canon_at`] in it: the 16 bytes in front made up unless stored.
/// Bytes the track does not store (a 2048-byte track's EDC / ECC, its
/// subheader) are left as they are: [`lay`] never sends them.
pub fn canon(r: &mut [u8], ss: u16, tm: u8, fad: u32) {
    if ss != 2352 {
        r[..16].copy_from_slice(&raw_head(fad, if tm == TM_MODE2 { 2 } else { 1 }));
    }
}

/// Byte 1 of CD_READ: bit 0 MSF addressing, bits 3..1 the expected sector
/// type, bits 7..4 the data select.
pub const SEL_OTHER: u8 = 1;
pub const SEL_DATA: u8 = 2;
pub const SEL_SUBH: u8 = 4;
pub const SEL_HEAD: u8 = 8;
pub const TY_ANY: u8 = 0;
pub const TY_CDDA: u8 = 1;
pub const TY_MODE1: u8 = 2;
pub const TY_MODE2: u8 = 3;
pub const TY_FORM1: u8 = 4;
pub const TY_FORM2: u8 = 5;

/// Does expected type `ty` fit a track of mode `tm`? Stock: Mode 1 takes
/// any / Mode 1, Mode 2 any / Form 1, audio any only (5/64/00 otherwise,
/// R119 / R144). CD-DA, Mode 2 without form and Form 2 are not measured:
/// they fit their own kind of track.
pub const fn type_fits(ty: u8, tm: u8) -> bool {
    match ty {
        TY_ANY => true,
        TY_CDDA => tm == TM_AUDIO,
        TY_MODE1 => tm == TM_MODE1,
        TY_MODE2 | TY_FORM1 | TY_FORM2 => tm == TM_MODE2,
        _ => false,
    }
}

/// The bytes of the raw sector a read with byte 1 `fl` sends from a track
/// of mode `tm` stored `ss` bytes a sector: `(off, len)`; None: the select
/// does not exist for that sector, or the track does not store the bytes.
/// `form2`: a Mode 2 sector read with no expected type is Form 2.
///
/// - `0x1_`: the whole sector, 2352 (stock: GDI and CDI data tracks, R119).
/// - audio: `0x2_` 2352 (stock, R144).
/// - Mode 1: header 4 (12..16), data 2048 (16..2064), both 2052.
/// - Mode 2, expected type 3 (no form): header 4, data 2336 (16..2352, the
///   subheader is part of it), both 2340 (Flycast's `0xE6`).
/// - Mode 2 Form 1 / Form 2: header 4, subheader 8 (16..24), data 2048 /
///   2324 from 24 (stock: `0x20` on a Form 2 sector 2324, R120);
///   contiguous combinations only (header + data without the subheader is
///   refused).
pub const fn lay(fl: u8, tm: u8, ss: u16, form2: bool) -> Option<(u16, u16)> {
    let sel = fl >> 4;
    let ty = (fl >> 1) & 7;
    let (head, subh, data) = (sel & SEL_HEAD != 0, sel & SEL_SUBH != 0, sel & SEL_DATA != 0);
    let (off, end): (u16, u16) = if sel == SEL_OTHER {
        (0, RAW as u16)
    } else if sel & SEL_OTHER != 0 || sel == 0 {
        return None;
    } else if tm == TM_AUDIO {
        if sel != SEL_DATA {
            return None;
        }
        (0, RAW as u16)
    } else if tm == TM_MODE1 {
        if subh {
            return None;
        }
        (if head { 12 } else { 16 }, if data { 2064 } else { 16 })
    } else if ty == TY_MODE2 {
        (if head { 12 } else { 16 }, if data { RAW as u16 } else if subh { 24 } else { 16 })
    } else {
        if head && data && !subh {
            return None;
        }
        let d = if ty == TY_FORM2 || (ty == TY_ANY && form2) { 2324 } else { 2048 };
        (if head { 12 } else if subh { 16 } else { 24 }, if data { 24 + d } else if subh { 24 } else { 16 })
    };
    // What the track stores: 2352 everything; 2336 all but the 16 bytes
    // made up; 2048 the user data (and the header made up), audio nothing
    // but whole sectors.
    let ok = match ss {
        2352 => true,
        2336 => tm == TM_MODE2,
        _ => {
            let d0 = canon_at(ss, tm) as u16;
            tm != TM_AUDIO && off >= 12 && end <= d0 + 2048 && (tm != TM_MODE2 || off >= 24 || end <= 16)
        }
    };
    if ok {
        Some((off, end - off))
    } else {
        None
    }
}
/// `rd`'s own form: the 2048 user bytes.
const fn plain(off: u16, len: u16, tm: u8) -> bool {
    len == 2048 && off == if tm == TM_MODE2 { 24 } else { 16 }
}

/// A PIO read of at most this many sectors (`Act::Read`'s count; one DRQ
/// block a sector, each bounded by the host's own waits).
pub const MAX_SECTORS_PIO_X: u32 = 0xFFFF;

/// The track a read from `fad` belongs to (`discimg::atapi::
/// track_of_start`): the one whose sectors hold it, else the next one when
/// `fad` is in its pregap (150 sectors before its first; stock serves
/// zeros there, R174 / R176 / R179).
pub fn track_of(hd: &HDisc, fad: u32) -> Option<usize> {
    if let Some(i) = hd.index_at(fad) {
        return Some(i);
    }
    let i = hd.tracks().iter().position(|t| t.fad() > fad)?;
    (hd.t[i].fad() - fad <= 150).then_some(i)
}

/// CD_READ (0x30) / CD_READ2 (0x31) of a b4 build.
pub fn rd_x(d: &mut Drv, hd: &HDisc, v: u32, feat: u8, bc: u16, p: &[u8; 12]) -> HAct {
    rd_xp(d, hd, v, feat, bc, p, PAD)
}
/// [`rd_x`] with the padding policy given (`pad`: [`PAD`]).
#[inline(always)]
pub fn rd_xp(d: &mut Drv, hd: &HDisc, v: u32, feat: u8, bc: u16, p: &[u8; 12], pad: bool) -> HAct {
    let ck = |d: &mut Drv, asc: u8| HAct::E2(check(d, SENSE_ILLEGAL, asc, 0));
    let fl = p[1];
    // MSF (binary minute / second / frame of the absolute address) or FAD.
    let fad = if fl & 1 != 0 {
        p[2] as u32 * 4500 + p[3] as u32 * 75 + p[4] as u32
    } else {
        (p[2] as u32) << 16 | (p[3] as u32) << 8 | p[4] as u32
    };
    // CD_READ2: the transfer length in bytes 6..7 (bytes 8..10 name the
    // sector the host will ask for next: nothing to do with it here).
    let cnt = if p[0] == OP_CD_READ2 {
        (p[6] as u32) << 8 | p[7] as u32
    } else {
        (p[8] as u32) << 16 | (p[9] as u32) << 8 | p[10] as u32
    };
    if cnt == 0 {
        return HAct::E2(GOOD);
    }
    let (sel, ty) = (fl >> 4, (fl >> 1) & 7);
    if sel == 0 || (sel & SEL_OTHER != 0 && sel != SEL_OTHER) || ty > TY_FORM2 {
        return ck(d, ASC_BAD_FIELD);
    }
    // A read refused for its range or its sector type still moves the
    // head to its start (`run6h::rd`).
    let (ti, t) = match track_of(hd, fad) {
        Some(i) if fad + cnt <= hd.t[i].end_fad() => (i, hd.t[i]),
        _ => {
            d.head = fad;
            return ck(d, ASC_RANGE);
        }
    };
    let tm = t.tmode();
    if !type_fits(ty, tm) {
        d.head = fad;
        return ck(d, ASC_BAD_MODE);
    }
    let form = ty == TY_ANY && tm == TM_MODE2 && t.ss != 2048 && sel & SEL_DATA != 0;
    let Some((off, len)) = lay(fl, tm, t.ss, false) else {
        // `rd` refused an audio track's sectors 5/64/00 before it looked
        // at anything else: kept for the selects it knew.
        if tm == TM_AUDIO && sel == SEL_DATA {
            d.head = fad;
            return ck(d, ASC_BAD_MODE);
        }
        return ck(d, ASC_BAD_FIELD);
    };
    let zeros = t.fad().saturating_sub(fad).min(cnt);
    // A pregap sector is as long as the track's own (stock: 2048 Mode 1,
    // 2352 audio, 2324 on a CDI's Mode 2 track read untyped, R181).
    let zb = if form { len + FORM2_MORE } else { len };
    let dma = feat & 1 != 0;
    if dma {
        if v & VH_DMA_OFF != 0 {
            return HAct::E2(Act::Stop(WHY_DMA));
        }
        if cnt > MAX_SECTORS_DMA {
            return ck(d, ASC_BAD_FIELD);
        }
    } else if cnt > MAX_SECTORS_PIO_X || bc == 1 {
        return ck(d, ASC_BAD_FIELD);
    }
    let blk = if dma || bc == 0 { 0xFFFE } else { bc & !1 };
    let x = VRd { fad, cnt, zeros, zb, off, len, blk, ti: ti as u8, fl: (dma as u8) * V_DMA | (form as u8) * V_FORM };
    // `rd`'s read (by PIO: a sector a block, so only with a byte count
    // that holds one; `rd` refused a smaller one, here it is a `VRd`).
    if zeros == 0 && !form && plain(off, len, tm) && (dma || blk as u32 >= SECTOR_BYTES) {
        return plain_act(&x);
    }
    // (A read waiting for its form is judged once resolved: `act_ok_x`.)
    if !form && !dma_len_ok(&x, pad) {
        return ck(d, ASC_BAD_FIELD);
    }
    HAct::Var(x)
}
/// `rd`'s act of a read in its form.
const fn plain_act(x: &VRd) -> HAct {
    if x.dma() {
        HAct::Dma { fad: x.fad, cnt: x.cnt }
    } else {
        HAct::E2(Act::Read { fad: x.fad, cnt: x.cnt as u16 })
    }
}
/// A [`V_FORM`] read once the firmware knows its first data sector's form
/// (the submode byte, bit 5): Form 1 with no pregap part is `rd`'s read
/// (2048 bytes of every sector, as before); Form 2 sends 2324 a sector.
/// The whole read takes the first sector's form (stock sizes each sector
/// by its own).
pub const fn resolve(x: &VRd, form2: bool) -> HAct {
    let mut y = *x;
    y.fl &= !V_FORM;
    if form2 {
        y.len += FORM2_MORE;
    } else if y.zeros == 0 && plain(y.off, y.len, TM_MODE2) && (y.dma() || y.blk as u32 >= SECTOR_BYTES) {
        return plain_act(&y);
    }
    HAct::Var(y)
}
/// Is a stored Mode 2 sector Form 2? `sub` = the raw sector's bytes from
/// 16 (the subheader: file, channel, submode, coding, twice).
pub const fn form2_of(submode: u8) -> bool {
    submode & 0x20 != 0
}

/// [`run6h::plan_h`] with every CD_READ / CD_READ2 planned by [`rd_x`]
/// (the stop stages and the empty folder's answer come first, as there).
pub fn plan_x(d: &mut Drv, hd: &HDisc, v: u32, ndone: u32, cmd: u8, feat: u8, bc: u16, p: &[u8; 12], now: u32) -> HAct {
    plan_with(d, hd, v, ndone, cmd, feat, bc, p, now, true)
}
/// [`run6h::act_ok_h`] for [`plan_x`]'s acts.
pub fn act_ok_x(a: &HAct) -> bool {
    match a {
        HAct::E2(Act::Read { cnt, .. }) => *cnt >= 1,
        HAct::Var(x) => {
            // (`lay` keeps every range even and inside the raw sector.)
            x.cnt >= 1 && x.zeros <= x.cnt && x.blk >= 2 && (x.fl & V_FORM != 0 || dma_len_ok(x, PAD))
        }
        a => act_ok_h(a),
    }
}

/// The pieces of bytes `pos .. pos + n` of the stream, in order:
/// `sec(i, so, o, k)` = `k` bytes from byte `so` of sector `i` go to byte
/// `o` of the destination.
pub fn pieces<E>(x: &VRd, pos: u32, n: u32, mut sec: impl FnMut(u32, u32, u32, u32) -> Result<(), E>) -> Result<(), E> {
    let mut o = 0;
    while o < n {
        let (i, so) = x.at(pos + o);
        let k = (x.sec_bytes(i) - so).min(n - o);
        sec(i, so, o, k)?;
        o += k;
    }
    Ok(())
}
