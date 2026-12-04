//! `psload::cdrd` (LOG R224): every CD_READ `run6h::plan_h` serves is
//! planned the same by `plan_x`; MSF addressing, CD_READ2, long PIO reads;
//! the data selects and expected types against a table; pregap starts; and
//! the bytes of a stream built the firmware's way (`canon` + `pieces` over
//! a simulated card with 2352 / 2336 / 2048-byte track files) against
//! sectors built here and `discimg::atapi`'s raw form. All synthetic.

use psload::cdrd::*;
use psload::run6h::*;

fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
fn rd_cdb(fl: u8, fad: u32, cnt: u32) -> [u8; 12] {
    pkt(&[0x30, fl, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8, 0, 0, 0, (cnt >> 16) as u8, (cnt >> 8) as u8, cnt as u8, 0])
}
/// A GD: T1 Mode 1 2048 at 0, T2 audio at 450, T3 Mode 1 2352 at 45000,
/// T4 Mode 1 2048 at 45100.
fn gd() -> HDisc {
    let mut hd = HDISC0;
    for (no, ctrl, ss, lba, count) in [(1, 4, 2048, 0, 300), (2, 0, 2352, 450, 300), (3, 4, 2352, 45000, 100), (4, 4, 2048, 45100, 64)] {
        hd.push(HTrk { no, ctrl, ss, lba, count, ..HTRK0 }).unwrap();
    }
    hd
}
/// A CDI: T1 audio at 0 (302), T2 Mode 2 2336 at 11702 (200), session 2.
fn cd() -> HDisc {
    let mut hd = hdisc_cdi(2, 2);
    hd.push(HTrk::cd(1, 0, 2352, 0, 302, TM_AUDIO, 1)).unwrap();
    hd.push(HTrk::cd(2, 4, 2336, 11702, 200, TM_MODE2, 2)).unwrap();
    hd
}
/// A CDI whose data track is Mode 1 stored raw, and a Mode 2 one stored 2352.
fn cd1() -> HDisc {
    let mut hd = hdisc_cdi(2, 2);
    hd.push(HTrk::cd(1, 4, 2352, 0, 100, TM_MODE2, 1)).unwrap();
    hd.push(HTrk::cd(2, 4, 2352, 11702, 200, TM_MODE1, 2)).unwrap();
    hd
}
fn var_of(hd: &HDisc) -> u32 {
    let _ = hd;
    0
}
fn plan(hd: &HDisc, feat: u8, bc: u16, p: &[u8; 12]) -> (HAct, [u8; 3], u32) {
    let mut d = drv_new(eff_variant_hd(var_of(hd), hd));
    let a = plan_x(&mut d, hd, var_of(hd), 0, PACKET, feat, bc, p, 0);
    (a, d.sense, d.head)
}
fn plan_old(hd: &HDisc, feat: u8, bc: u16, p: &[u8; 12]) -> (HAct, [u8; 3], u32) {
    let mut d = drv_new(eff_variant_hd(var_of(hd), hd));
    let a = plan_h(&mut d, hd, var_of(hd), 0, PACKET, feat, bc, p, 0);
    (a, d.sense, d.head)
}
fn var(a: HAct) -> VRd {
    match a {
        HAct::Var(x) => x,
        a => panic!("not a var read: {a:?}"),
    }
}
const CK: fn(u8) -> [u8; 3] = |asc| [SENSE_ILLEGAL, asc, 0];

/// Every read `plan_h` serves is the same act; what it refused for the
/// range or the type inside a data track is refused the same.
#[test]
fn served_reads_are_unchanged() {
    let mut same = 0;
    for hd in [gd(), cd(), cd1()] {
        for fl in [0x20u8, 0x24, 0x28] {
            for t in hd.tracks() {
                for fad in [t.fad(), t.fad() + 1, t.fad() + 7, t.end_fad() - 16, t.end_fad() - 1] {
                    for cnt in [0u32, 1, 2, 7, 15, 16] {
                        for (feat, bc) in [(0u8, 0u16), (0, 2048), (0, 0xFFFF), (0, 2046), (1, 0), (1, 0xFFFE)] {
                            let p = rd_cdb(fl, fad, cnt);
                            let (old, new) = (plan_old(&hd, feat, bc, &p), plan(&hd, feat, bc, &p));
                            match old.0 {
                                HAct::Dma { .. } | HAct::E2(Act::Read { .. }) | HAct::E2(Act::Done { st: ST_ATA_IDLE, .. }) => {
                                    // An untyped read of a Mode 2 track stored with its subheader waits
                                    // for the first sector's form; Form 1 is the old act.
                                    let new_a = match new.0 {
                                        HAct::Var(x) if x.fl & V_FORM != 0 => {
                                            assert!(fl == 0x20 && t.tmode() == TM_MODE2 && t.ss != 2048);
                                            resolve(&x, false)
                                        }
                                        a => a,
                                    };
                                    assert_eq!(new_a, old.0, "fl {fl:#x} fad {fad} cnt {cnt} feat {feat} bc {bc}");
                                    assert!(act_ok_x(&new_a));
                                    same += 1;
                                }
                                // A PIO byte count below a sector was 5/24/00: now blocks of that size.
                                _ if t.data() && feat == 0 && bc == 2046 && old.1 == CK(ASC_BAD_FIELD) => {
                                    assert_eq!(var(new.0).blk, 2046)
                                }
                                _ if t.data() => assert_eq!(new, old, "fl {fl:#x} fad {fad} cnt {cnt} feat {feat} bc {bc}"),
                                // An audio track: 0x24 / 0x28 stay 5/64/00, untyped is now read (below).
                                _ if fl != 0x20 && fad + cnt <= t.end_fad() => assert_eq!(new, old),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(same > 1000, "{same}");
}

#[test]
fn long_pio_msf_read2() {
    let hd = gd();
    // 17 sectors and more by PIO: was 5/24/00.
    for cnt in [17u32, 64, 100] {
        let p = rd_cdb(0x24, 45150, cnt);
        assert_eq!(plan_old(&hd, 0, 0, &p).1, CK(ASC_BAD_FIELD));
        let a = plan(&hd, 0, 0, &p).0;
        assert_eq!(a, HAct::E2(Act::Read { fad: 45150, cnt: cnt as u16 }));
        assert!(act_ok_x(&a) && !act_ok_h(&a));
    }
    // Past the track's end: 5/21/00 as before.
    assert_eq!(plan(&hd, 0, 0, &rd_cdb(0x24, 45150, 101)).1, CK(ASC_RANGE));
    // MSF: 10:02:00 = FAD 45150, 10:03:74 = 45299.
    for (m, s, f, fad) in [(10u8, 2u8, 0u8, 45150u32), (10, 3, 74, 45299), (0, 2, 0, 150)] {
        let p = pkt(&[0x30, 0x25, m, s, f, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(plan(&hd, 1, 0, &p).0, HAct::Dma { fad, cnt: 1 }, "{m}:{s}:{f}");
        assert_eq!(plan(&hd, 0, 0, &p).0, HAct::E2(Act::Read { fad, cnt: 1 }));
    }
    // CD_READ2: the count in bytes 6..7, bytes 8..10 (the next address) unused.
    let p = pkt(&[0x31, 0x24, 0x00, 0xB0, 0x5E, 0, 0x00, 0x09, 0x00, 0xB0, 0x67, 0]);
    assert_eq!(plan_old(&hd, 1, 0, &p).1, CK(ASC_BAD_OP));
    assert_eq!(plan(&hd, 1, 0, &p).0, HAct::Dma { fad: 45150, cnt: 9 });
    let p0 = pkt(&[0x31, 0x24, 0x00, 0xB0, 0x5E, 0, 0, 0, 0, 0, 5, 0]);
    assert_eq!(plan(&hd, 1, 0, &p0).0, HAct::E2(GOOD));
    // The stop stages and an empty folder come first, as in plan_h.
    let mut d = drv_new(eff_variant_hd(4 << 8, &hd));
    assert_eq!(plan_x(&mut d, &hd, 4 << 8, 0, PACKET, 0, 0, &rd_cdb(0x25, 45150, 1), 0), HAct::E2(Act::Stop(WHY_STAGE)));
    let mut d = drv_new(eff_variant_empty(0));
    let a = plan_x(&mut d, &hd, 0, 0, PACKET, 0, 0, &rd_cdb(0x25, 45150, 1), 0);
    assert_eq!((a, d.sense), (HAct::E2(Act::Done { err: 0x20, st: ST_CHECK, ata: false }), [SENSE_NOT_READY, ASC_NO_MEDIUM, 0]));
}

#[test]
fn layouts() {
    // (flags, mode, stored, form2) -> (off, len)
    let t: &[(u8, u8, u16, bool, Option<(u16, u16)>)] = &[
        (0x10, TM_MODE1, 2352, false, Some((0, 2352))),
        (0x10, TM_MODE2, 2336, false, Some((0, 2352))),
        (0x10, TM_AUDIO, 2352, false, Some((0, 2352))),
        (0x10, TM_MODE1, 2048, false, None),
        (0x20, TM_AUDIO, 2352, false, Some((0, 2352))),
        (0x22, TM_AUDIO, 2352, false, Some((0, 2352))),
        (0x40, TM_AUDIO, 2352, false, None),
        (0x20, TM_AUDIO, 2048, false, None),
        (0x24, TM_MODE1, 2352, false, Some((16, 2048))),
        (0x24, TM_MODE1, 2048, false, Some((16, 2048))),
        (0x84, TM_MODE1, 2352, false, Some((12, 4))),
        (0x84, TM_MODE1, 2048, false, Some((12, 4))),
        (0xA4, TM_MODE1, 2048, false, Some((12, 2052))),
        (0x44, TM_MODE1, 2352, false, None),
        (0x64, TM_MODE1, 2352, false, None),
        (0x28, TM_MODE2, 2336, false, Some((24, 2048))),
        (0x2A, TM_MODE2, 2336, false, Some((24, 2324))),
        (0x20, TM_MODE2, 2336, true, Some((24, 2324))),
        (0x20, TM_MODE2, 2336, false, Some((24, 2048))),
        (0x48, TM_MODE2, 2336, false, Some((16, 8))),
        (0x68, TM_MODE2, 2336, false, Some((16, 2056))),
        (0x6A, TM_MODE2, 2336, false, Some((16, 2332))),
        (0x88, TM_MODE2, 2336, false, Some((12, 4))),
        (0xC8, TM_MODE2, 2336, false, Some((12, 12))),
        (0xE8, TM_MODE2, 2352, false, Some((12, 2060))),
        (0xEA, TM_MODE2, 2336, false, Some((12, 2336))),
        (0xA8, TM_MODE2, 2336, false, None),
        (0x26, TM_MODE2, 2336, false, Some((16, 2336))),
        (0xE6, TM_MODE2, 2336, false, Some((12, 2340))),
        (0xA6, TM_MODE2, 2352, false, Some((12, 2340))),
        (0x46, TM_MODE2, 2336, false, Some((16, 8))),
        (0x28, TM_MODE2, 2048, false, Some((24, 2048))),
        (0x88, TM_MODE2, 2048, false, Some((12, 4))),
        (0x68, TM_MODE2, 2048, false, None),
        (0x00, TM_MODE1, 2352, false, None),
        (0x30, TM_MODE1, 2352, false, None),
    ];
    for &(fl, tm, ss, f2, want) in t {
        assert_eq!(lay(fl, tm, ss, f2), want, "fl {fl:#x} tm {tm} ss {ss}");
        if let Some((off, len)) = want {
            assert!(off as u32 + len as u32 <= RAW && len % 2 == 0 && off % 2 == 0);
        }
    }
    for (ty, tm, ok) in [(0, 0, true), (1, 0, true), (2, 0, false), (4, 0, false), (2, 1, true), (4, 1, false), (1, 1, false), (3, 2, true), (4, 2, true), (5, 2, true), (2, 2, false), (6, 2, false), (7, 1, false)] {
        assert_eq!(type_fits(ty, tm), ok, "ty {ty} tm {tm}");
    }
}

#[test]
fn plans_of_the_new_forms() {
    let (g, c) = (gd(), cd());
    // Whole sectors of a GDI's 2352-byte track, PIO and DMA.
    let x = var(plan(&g, 1, 0, &rd_cdb(0x10, 45150, 7)).0);
    assert_eq!(x, VRd { fad: 45150, cnt: 7, zeros: 0, zb: 2352, off: 0, len: 2352, blk: 0xFFFE, ti: 2, fl: V_DMA });
    assert_eq!((x.bytes(), x.words(), dma_pad_words(x.words())), (16464, 8232, 8));
    assert_eq!(dma_pad_words(2 * 1176), 0);
    let x = var(plan(&g, 0, 0, &rd_cdb(0x10, 45150, 1)).0);
    assert_eq!((x.len, x.fl), (2352, 0));
    // A byte count below a sector (gdprobe's 0x800): the sector in blocks of that at most.
    let y = var(plan(&g, 0, 2048, &rd_cdb(0x10, 45150, 2)).0);
    assert_eq!((y.blk, y.pio_block(0), y.pio_block(2048), y.pio_block(2352), y.pio_block(4400)), (2048, (0, 0, 2048), (0, 2048, 304), (1, 0, 2048), (1, 2048, 304)));
    assert_eq!(var(plan(&g, 0, 2353, &rd_cdb(0x10, 45150, 1)).0).pio_block(0), (0, 0, 2352));
    assert_eq!(x.pio_block(0), (0, 0, 2352));
    assert_eq!(var(plan(&g, 0, 7, &rd_cdb(0x84, 45150, 2)).0).pio_block(4), (1, 0, 4));
    assert_eq!(plan(&g, 0, 1, &rd_cdb(0x10, 45150, 1)).1, CK(ASC_BAD_FIELD));
    // A 2048-byte track has no whole sector; its header is made up.
    assert_eq!(plan(&g, 0, 0, &rd_cdb(0x10, 45250, 1)).1, CK(ASC_BAD_FIELD));
    assert_eq!(var(plan(&g, 0, 0, &rd_cdb(0xA4, 45250, 2)).0).len, 2052);
    // Audio: untyped 2352 (stock R144), typed 5/64/00 as before.
    let x = var(plan(&g, 0, 0, &rd_cdb(0x20, 600, 3)).0);
    assert_eq!((x.off, x.len, x.ti), (0, 2352, 1));
    assert_eq!(plan(&g, 0, 0, &rd_cdb(0x24, 600, 3)).1, CK(ASC_BAD_MODE));
    assert_eq!(var(plan(&g, 0, 0, &rd_cdb(0x22, 600, 3)).0).len, 2352);
    assert_eq!(plan(&g, 0, 0, &rd_cdb(0x22, 45150, 1)).1, CK(ASC_BAD_MODE));
    // A CDI's Mode 2 track: Form 2, subheader, no form.
    assert_eq!(var(plan(&c, 0, 0, &rd_cdb(0x2A, 11852, 4)).0), VRd { fad: 11852, cnt: 4, zeros: 0, zb: 2324, off: 24, len: 2324, blk: 0xFFFE, ti: 1, fl: 0 });
    assert_eq!(var(plan(&c, 1, 0, &rd_cdb(0x48, 11852, 100)).0).bytes(), 800);
    assert_eq!(var(plan(&c, 0, 0, &rd_cdb(0xE6, 11852, 1)).0).len, 2340);
    assert_eq!(plan(&c, 0, 0, &rd_cdb(0x24, 11852, 1)).1, CK(ASC_BAD_MODE));
    assert_eq!(plan(&c, 0, 0, &rd_cdb(0xA8, 11852, 1)).1, CK(ASC_BAD_FIELD));
    assert_eq!(plan(&c, 0, 0, &rd_cdb(0x2C, 11852, 1)).1, CK(ASC_BAD_FIELD));
    assert_eq!(plan(&c, 0, 0, &rd_cdb(0x30, 11852, 1)).1, CK(ASC_BAD_FIELD));
    // Untyped: the form of the first sector decides.
    let x = var(plan(&c, 1, 0, &rd_cdb(0x20, 11852, 4)).0);
    assert_eq!((x.fl, x.len, x.zb), (V_DMA | V_FORM, 2048, 2324));
    assert_eq!(resolve(&x, false), HAct::Dma { fad: 11852, cnt: 4 });
    let y = var(resolve(&x, true));
    assert_eq!((y.fl, y.off, y.len, y.bytes()), (V_DMA, 24, 2324, 4 * 2324));
    assert!(form2_of(0x20) && form2_of(0x64) && !form2_of(0x09) && !form2_of(0x89));
    // A subheader read needs no form.
    assert_eq!(var(plan(&c, 0, 0, &rd_cdb(0x40, 11852, 1)).0).fl, 0);
    for a in [plan(&c, 0, 0, &rd_cdb(0x40, 11852, 1)).0, HAct::Var(y)] {
        assert!(act_ok_x(&a) && !act_ok_h(&a));
    }
    assert!(psload::cdda::stops(&HAct::Var(y)));
}

#[test]
fn pregap_starts() {
    let (g, c) = (gd(), cd());
    // Track 1's pregap (FAD 0..149), track 3's (45000..45149): zeros, then the track (stock R176 / R179).
    let x = var(plan(&g, 0, 0, &rd_cdb(0x20, 140, 16)).0);
    assert_eq!(x, VRd { fad: 140, cnt: 16, zeros: 10, zb: 2048, off: 16, len: 2048, blk: 0xFFFE, ti: 0, fl: 0 });
    assert_eq!(x.bytes(), 16 * 2048);
    let x = var(plan(&g, 1, 0, &rd_cdb(0x24, 45000, 3)).0);
    assert_eq!((x.zeros, x.zb, x.ti, x.bytes()), (3, 2048, 2, 3 * 2048));
    // The audio track's pregap: 2352 each (R179: 756..905).
    let x = var(plan(&g, 0, 0, &rd_cdb(0x20, 599, 2)).0);
    assert_eq!((x.zeros, x.zb, x.len, x.ti), (1, 2352, 2352, 1));
    // A gap no pregap reaches, the lead-out: 5/21/00, the head at the start.
    for fad in [1000u32, 44999, 45314, 45400, 600_000] {
        let (a, s, h) = plan(&g, 0, 0, &rd_cdb(0x20, fad, 1));
        assert_eq!((s, h), (CK(ASC_RANGE), fad), "{fad} {a:?}");
    }
    // The type is the next track's (R181): Mode 2 Form 1 on the GD's track 3.
    assert_eq!(plan(&g, 0, 0, &rd_cdb(0x28, 45100, 60)).1, CK(ASC_BAD_MODE));
    // Past the track's end from its pregap: 5/21/00.
    assert_eq!(plan(&g, 0, 0, &rd_cdb(0x20, 45100, 151)).1, CK(ASC_RANGE));
    // A CDI's Mode 2 track read untyped: 2324-byte zeros, then 2048 (stock XPRE2: 10 x 2324 + 6 x 2048).
    let x = var(plan(&c, 0, 0, &rd_cdb(0x20, 11842, 16)).0);
    assert_eq!((x.zeros, x.zb, x.len, x.fl), (10, 2324, 2048, V_FORM));
    let y = var(resolve(&x, false));
    assert_eq!((y.bytes(), y.fl), (35_528, 0));
    assert_eq!((y.at(0), y.at(2323), y.at(2324), y.at(23_240), y.at(23_240 + 2047), y.at(35_527)), ((0, 0), (0, 2323), (1, 0), (10, 0), (10, 2047), (15, 2047)));
    assert_eq!((y.sec_bytes(9), y.sec_bytes(10)), (2324, 2048));
    // Untyped with a byte count below 2048: Form 1 is not `rd`'s read then (it refused that), blocks of the limit.
    let z = var(plan(&c, 0, 1024, &rd_cdb(0x20, 11852, 2)).0);
    assert_eq!(var(resolve(&z, false)).pio_block(1024), (0, 1024, 1024));
    assert_eq!(var(plan(&c, 0, 1024, &rd_cdb(0x28, 11852, 2)).0).pio_block(3072), (1, 1024, 1024));
    // Typed: zeros as long as the track's own sectors.
    assert_eq!(var(plan(&c, 0, 0, &rd_cdb(0x28, 11842, 16)).0).zb, 2048);
    // All in the pregap.
    let x = var(plan(&c, 0, 0, &rd_cdb(0x20, 11702, 150)).0);
    assert_eq!((x.zeros, x.bytes()), (150, 150 * 2324));
}

// ---- the stream's bytes -------------------------------------------------------------------------

fn user(seed: u32, fad: u32, n: usize) -> Vec<u8> {
    (0..n).map(|i| (seed.wrapping_mul(2_654_435_761).wrapping_add(fad.wrapping_mul(40_503)).wrapping_add(i as u32 * 7) >> 5) as u8).collect()
}
fn bcd(v: u32) -> u8 {
    ((v / 10) << 4 | v % 10) as u8
}
/// The raw sector at `fad` of a synthetic track of mode `tm` (`f2`: a
/// Form 2 sector).
fn raw(tm: u8, fad: u32, f2: bool) -> Vec<u8> {
    let mut s = vec![0u8; 2352];
    if tm == TM_AUDIO {
        return user(9, fad, 2352);
    }
    s[1..11].fill(0xFF);
    s[12..16].copy_from_slice(&[bcd(fad / 4500), bcd(fad / 75 % 60), bcd(fad % 75), tm]);
    if tm == TM_MODE1 {
        s[16..2064].copy_from_slice(&user(1, fad, 2048));
        s[2064..].copy_from_slice(&user(2, fad, 288));
    } else {
        let sub = [1, (fad & 7) as u8, if f2 { 0x64 } else { 0x09 }, 0];
        s[16..20].copy_from_slice(&sub);
        s[20..24].copy_from_slice(&sub);
        s[24..].copy_from_slice(&user(3, fad, 2328));
    }
    s
}
/// What the track file stores of it.
fn stored(t: &HTrk, fad: u32, f2: bool) -> Vec<u8> {
    let r = raw(t.tmode(), fad, f2);
    let at = canon_at(t.ss, t.tmode()) as usize;
    r[at..at + t.ss as usize].to_vec()
}
/// The firmware's way: the stored sector read to its place in the raw
/// sector, `canon`, then the range; zeros in the pregap.
fn stream(hd: &HDisc, x: &VRd, f2: &dyn Fn(u32) -> bool, pos: u32, n: u32) -> Vec<u8> {
    let t = hd.t[x.ti as usize];
    let mut out = vec![0xEEu8; n as usize];
    pieces::<()>(x, pos, n, |i, so, o, k| {
        let fad = x.fad + i;
        let mut r = vec![0x5Au8; VR_BYTES as usize];
        if i < x.zeros {
            r[..2352].fill(0);
        } else {
            let a = canon_at(t.ss, t.tmode()) as usize;
            r[a..a + t.ss as usize].copy_from_slice(&stored(&t, fad, f2(fad)));
            canon(&mut r, t.ss, t.tmode(), fad);
        }
        out[o as usize..(o + k) as usize].copy_from_slice(&r[(x.off as u32 + so) as usize..][..k as usize]);
        Ok(())
    })
    .unwrap();
    out
}

#[test]
fn stream_bytes() {
    let (g, c, c1) = (gd(), cd(), cd1());
    let f1 = |_: u32| false;
    let f2 = |fad: u32| (11900..11932).contains(&fad);
    // (disc, flags, fad, cnt, form2 of the first sector, the range of the raw sector)
    let cases: &[(&HDisc, u8, u32, u32, (usize, usize))] = &[
        (&g, 0x10, 45150, 5, (0, 2352)),
        (&g, 0x84, 45150, 40, (12, 16)),
        (&g, 0xA4, 45199, 1, (12, 2064)),
        (&g, 0xA4, 45250, 3, (12, 2064)),
        (&g, 0x84, 45250, 3, (12, 16)),
        (&g, 0x20, 600, 4, (0, 2352)),
        (&g, 0x10, 600, 4, (0, 2352)),
        (&c, 0x10, 11852, 3, (0, 2352)),
        (&c, 0x2A, 11900, 9, (24, 2348)),
        (&c, 0x6A, 11900, 2, (16, 2348)),
        (&c, 0x48, 11890, 30, (16, 24)),
        (&c, 0xC8, 11852, 6, (12, 24)),
        (&c, 0xE8, 11852, 2, (12, 2072)),
        (&c, 0xE6, 11899, 3, (12, 2352)),
        (&c, 0x26, 11899, 3, (16, 2352)),
        (&c1, 0x10, 11852, 2, (0, 2352)),
        (&c1, 0x10, 150, 2, (0, 2352)),
        (&c1, 0x6A, 160, 2, (16, 2348)),
    ];
    for &(hd, fl, fad, cnt, (a, b)) in cases {
        let x = var(plan(hd, 1, 0, &rd_cdb(fl, fad, cnt)).0);
        let t = hd.t[x.ti as usize];
        let want: Vec<u8> = (fad..fad + cnt).flat_map(|f| raw(t.tmode(), f, f2(f))[a..b].to_vec()).collect();
        assert_eq!(x.bytes() as usize, want.len(), "fl {fl:#x} fad {fad}");
        assert_eq!(stream(hd, &x, &f2, 0, x.bytes()), want, "fl {fl:#x} fad {fad}");
        // In chunks of any size (the DMA path's are VCHUNK_WORDS, a PIO block is a sector).
        for ch in [VCHUNK_WORDS * 2, 2, 1000, x.len as u32] {
            let mut got = Vec::new();
            let mut pos = 0;
            while pos < x.bytes() {
                let n = ch.min(x.bytes() - pos);
                got.extend(stream(hd, &x, &f2, pos, n));
                pos += n;
            }
            assert_eq!(got, want, "fl {fl:#x} fad {fad} chunk {ch}");
        }
    }
    // A 2336-byte track's raw sector is `discimg`'s (stock's 0x10 form, R119).
    let t = c.t[1];
    let mut d = [0u8; 2352];
    discimg::atapi::raw_sector(&stored(&t, 11860, false), 11860 - 150, &mut d);
    let x = var(plan(&c, 0, 0, &rd_cdb(0x10, 11860, 1)).0);
    assert_eq!(stream(&c, &x, &f1, 0, 2352), d);
    // Untyped on Form 2 sectors (stock R120: 2324 each), and a pregap start (zeros of 2324, then Form 1 2048).
    let x = var(resolve(&var(plan(&c, 0, 0, &rd_cdb(0x20, 11900, 2)).0), true));
    let want: Vec<u8> = (11900..11902).flat_map(|f| raw(TM_MODE2, f, true)[24..2348].to_vec()).collect();
    assert_eq!(stream(&c, &x, &f2, 0, x.bytes()), want);
    let x = var(resolve(&var(plan(&c, 0, 0, &rd_cdb(0x20, 11842, 16)).0), false));
    let mut want = vec![0u8; 10 * 2324];
    want.extend((11852..11858).flat_map(|f| raw(TM_MODE2, f, false)[24..2072].to_vec()));
    assert_eq!(stream(&c, &x, &f1, 0, x.bytes()), want);
    assert_eq!(stream(&c, &x, &f1, 23_000, 2000), want[23_000..25_000]);
    // The header made up for a 2048-byte track is the stored one of a 2352-byte track.
    assert_eq!(raw_head(45150, 1), raw(TM_MODE1, 45150, false)[..16]);
    assert_eq!(raw_head(11852, 2), discimg::atapi::mode2_raw_header(11852 - 150));
    assert_eq!(raw_head(449_999, 1)[12..15], [0x99, 0x59, 0x74]);
}

/// `NETGD_CDRD_PAD=0`: a DMA read whose bytes are not a multiple of 32 is refused; PIO and whole-burst DMA reads stay.
#[test]
fn pad_off_refuses_odd_dma() {
    let (g, c) = (gd(), cd());
    let go = |hd: &HDisc, feat: u8, p: &[u8; 12], pad: bool| {
        let mut d = drv_new(eff_variant_hd(0, hd));
        let a = rd_xp(&mut d, hd, 0, feat, 0, p, pad);
        (a, d.sense)
    };
    for (hd, fl, fad, cnt, odd) in [(&g, 0x10u8, 45150u32, 1u32, true), (&g, 0x10, 45150, 7, true), (&g, 0x10, 45150, 2, false), (&g, 0x10, 45150, 16, false), (&c, 0xC8, 11852, 4, true), (&c, 0x2A, 11852, 3, true), (&c, 0x2A, 11852, 8, false), (&c, 0x26, 11852, 2, false), (&g, 0xA4, 45150, 8, false)] {
        let p = rd_cdb(fl, fad, cnt);
        let x = var(go(hd, 1, &p, true).0);
        assert_eq!(x.bytes() % 32 != 0, odd, "fl {fl:#x} cnt {cnt}");
        assert_eq!(dma_len_ok(&x, false), !odd);
        if odd {
            assert_eq!(go(hd, 1, &p, false).1, CK(ASC_BAD_FIELD));
        } else {
            assert_eq!(go(hd, 1, &p, false).0, HAct::Var(x));
        }
        // PIO is never refused for its length.
        assert!(matches!(go(hd, 0, &p, false).0, HAct::Var(_)));
    }
    // The 2048-byte reads are untouched; an untyped Mode 2 read is judged after its form is known.
    assert_eq!(go(&g, 1, &rd_cdb(0x24, 45150, 3), false).0, HAct::Dma { fad: 45150, cnt: 3 });
    let x = var(go(&c, 1, &rd_cdb(0x20, 11852, 3), false).0);
    assert!(x.fl & V_FORM != 0 && !dma_len_ok(&var(resolve(&x, true)), false) && dma_len_ok(&var(resolve(&x, true)), true));
    // A DMA read's PIO block size does not follow the byte count.
    let mut d = drv_new(eff_variant_hd(0, &g));
    assert_eq!(var(rd_x(&mut d, &g, 0, 1, 2048, &rd_cdb(0x10, 45150, 2))).blk, 0xFFFE);
    assert!(PAD);
}
