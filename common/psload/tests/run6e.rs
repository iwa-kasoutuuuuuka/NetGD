//! `psload::run6e`: E2's variant fields, the fake discs, the plan of every
//! opcode (length rules, stop stages, first-TUR modes), the replies against
//! the main firmware's builders (`discimg::atapi`, byte for byte), the
//! sector pattern and the CRC.

use discimg::atapi as da;
use discimg::TrackInfo;
use psload::run6e::*;

struct T(Trk);
impl TrackInfo for T {
    fn number(&self) -> u8 {
        self.0.no
    }
    fn start_lba(&self) -> u32 {
        self.0.fad - 150
    }
    fn ctrl(&self) -> u8 {
        self.0.ctrl()
    }
    fn sector_count(&self) -> u32 {
        self.0.len
    }
    fn session(&self) -> u8 {
        self.0.ses
    }
    fn mode(&self) -> u8 {
        self.0.mode
    }
}
fn tracks(dk: &Disc) -> Vec<T> {
    dk.t[..dk.nt as usize].iter().map(|&t| T(t)).collect()
}
fn var_d(code: u32) -> u32 {
    code << VAR_E2_DISC_SHIFT
}
const D1: u32 = 0;
fn v_d0() -> u32 {
    var_d(1)
}
fn v_d2() -> u32 {
    var_d(2)
}
fn v_d3() -> u32 {
    var_d(3)
}
fn v_d7() -> u32 {
    var_d(7)
}
fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
fn run(d: &mut Drv, v: u32, p: [u8; 12]) -> Act {
    plan(d, v, PACKET, 0, 0xEB14, &p, 1_000)
}
fn bytes(d: &Drv, a: &Act, p: &[u8; 12]) -> Vec<u8> {
    let Act::In { gen, off, n } = *a else { panic!("{a:?}") };
    let mut o = [0u8; REPLY_MAX];
    let full = reply(d, gen, p, &mut o);
    assert!(off as usize + n as usize <= full);
    (0..in_words(n as u32) as u16).flat_map(|i| in_word(&o, off, n, i).to_le_bytes()).collect()
}

#[test]
fn variant_fields() {
    assert!(variant_ok_e2(0));
    assert_eq!(VAR_KNOWN_E2, 0x0071_FF33);
    // Every single known bit / field value accepted, the reserved ones not.
    for v in [1u32, 1 << 4, 2 << 4, 3 << 4, 5 << 8, 1 << 12, 1 << 14, 1 << 15, 1 << 16, var_d(1), var_d(2), var_d(3), var_d(7)] {
        assert!(variant_ok_e2(v), "{v:#x}");
        assert!(!variant_ok(v) || v == 1, "{v:#x}: E2 bits are refused by the other builds");
    }
    for v in [2u32, 3, 1 << 2, 1 << 3, 6 << 8, 15 << 8, 2 << 12, 3 << 12, 1 << 17, 1 << 18, var_d(4), var_d(5), var_d(6), 1 << 23, 1 << 24, 0x4F47_4650, u32::MAX] {
        assert!(!variant_ok_e2(v), "{v:#x}");
    }
    // 0 = the sensible default: D1 CD-ROM, first TUR GOOD, no stage, stop at 0x71.
    assert_eq!((disc_idx(0), var_tur(0), var_stage(0), var_sec(0)), (1, 0, 0, 0));
    assert_eq!(DISCS[disc_idx(0)].d, 1);
    assert_eq!([disc_idx(var_d(1)), disc_idx(var_d(2)), disc_idx(var_d(3)), disc_idx(var_d(7))].map(|i| DISCS[i].d), [0, 2, 3, 7]);
    assert_eq!(obs_ms(1 | var_d(3)), OBS_SHORT_MS);
}

#[test]
fn secnr_per_disc() {
    assert_eq!(secnr_word(&drv_new(D1)), 0x1412);
    assert_eq!(secnr_word(&drv_new(v_d0())), 0x1402);
    assert_eq!(secnr_word(&drv_new(v_d2())), 0x1422);
    assert_eq!(secnr_word(&drv_new(v_d3())), 0x1482);
    assert_eq!(secnr_word(&drv_new(v_d7())), 0x1407);
    for (k, dk) in DISCS.iter().enumerate().take(4) {
        let ts = tracks(dk);
        let fmt = da::disc_format(&ts, dk.hd == 0);
        // discimg's rule for an image (a GDI is GD-ROM, a CDI with Mode 2 is XA,
        // else CD-ROM); D0 (audio only) is CD-DA here on purpose (a pressed audio CD).
        if k != 0 {
            assert_eq!(fmt, dk.fmt, "D{}", dk.d);
        }
    }
}

#[test]
fn toc_matches_discimg() {
    for dk in DISCS.iter().take(4) {
        let ts = tracks(dk);
        let d = Drv { di: DISCS.iter().position(|x| x.d == dk.d).unwrap() as u8, ..drv_new(0) };
        for area in 0..2u8 {
            let mut want = [0u8; 408];
            let boot_lba = if dk.hd != 0 { dk.hd - 150 } else { 0 };
            da::build_toc(&ts, dk.hd == 0, boot_lba, area, &mut want);
            let p = pkt(&[OP_GET_TOC, area, 0, 0x01, 0x98]);
            let mut o = [0u8; REPLY_MAX];
            assert_eq!(reply(&d, GEN_TOC, &p, &mut o), 408);
            assert_eq!(o.to_vec(), want.to_vec(), "D{} area {area}", dk.d);
        }
    }
    // D3: area 0 = tracks 1..2, area 1 = track 3 at 45150, lead-out its end.
    let d = drv_new(v_d3());
    let mut o = [0u8; REPLY_MAX];
    reply(&d, GEN_TOC, &pkt(&[OP_GET_TOC, 1]), &mut o);
    assert_eq!(&o[8..12], &[0x41, 0x00, 0xB0, 0x5E]);
    assert_eq!(&o[396..408], &[0x41, 3, 0, 0, 0x41, 3, 0, 0, 0x41, 0x00, 0xB8, 0x2E]);
    assert_eq!(o[0], 0xFF);
}

#[test]
fn req_ses_and_stat_match_discimg() {
    for dk in DISCS.iter().take(4) {
        let ts = tracks(dk);
        let di = DISCS.iter().position(|x| x.d == dk.d).unwrap() as u8;
        let mut d = Drv { di, ..drv_new(0) };
        let is_cdi = dk.hd == 0;
        let boot_lba = if is_cdi { dk.boot.saturating_sub(150) } else { dk.hd - 150 };
        // discimg defines session 0 and 1 for both, 2 for a two-session CDI.
        let defined: &[u8] = if is_cdi && dk.nses == 2 { &[0, 1, 2] } else { &[0, 1] };
        for &s in defined {
            let want = da::req_ses_reply(&ts, is_cdi, boot_lba, dk.nses, s, d.drv).unwrap();
            let mut o = [0u8; REPLY_MAX];
            assert_eq!(reply(&d, GEN_SES, &pkt(&[OP_REQ_SES, 0, s, 0, 6]), &mut o), 6);
            assert_eq!(&o[..6], &want, "D{} session {s}", dk.d);
        }
        // REQ_STAT at the power-on head (150) and mid-track after a read.
        for head in [150u32, dk.t[dk.nt as usize - 1].fad + 7] {
            d.head = head;
            d.drv = if head == 150 { DRIVE_STANDBY } else { DRIVE_PAUSE };
            let state = da::AudioState::Standby;
            let tr = ts.iter().find(|t| head >= t.0.fad && head < t.0.end());
            let want = da::req_stat_reply(state, d.drv, dk.fmt, 0, head, tr);
            let mut o = [0u8; REPLY_MAX];
            assert_eq!(reply(&d, GEN_STAT, &pkt(&[OP_REQ_STAT, 0, 0, 0, 10]), &mut o), 10);
            assert_eq!(&o[..10], &want, "D{} head {head}", dk.d);
        }
    }
}

#[test]
fn sense_and_mode() {
    let mut d = drv_new(0);
    let a = check(&mut d, 6, 0x28, 0);
    assert_eq!(a, Act::Done { err: 0x60, st: 0x11, ata: false });
    let p = pkt(&[OP_REQ_ERROR, 0, 0, 0, 10]);
    let a = run(&mut d, 0, p);
    assert_eq!(a, Act::In { gen: GEN_SENSE, off: 0, n: 10 });
    assert_eq!(bytes(&d, &a, &p), da::req_error_reply(6, 0x28, 0).to_vec());
    after(&mut d, &a, &p, 0);
    assert_eq!(d.sense, [0; 3], "sent sense is cleared");
    // REQ_MODE: our own name, never the stock block's strings (D-2).
    let p = pkt(&[OP_REQ_MODE, 0, 0, 0, 32]);
    let a = run(&mut d, 0, p);
    let b = bytes(&d, &a, &p);
    assert_eq!(&b[10..], b"NETGD   Rev 5.00E21129");
    assert_ne!(&b[10..32], &da::REQ_MODE_BLOCK[10..32]);
    assert_ne!(&b[18..26], &da::REQ_MODE_BLOCK[18..26]);
    // The window the BIOS reads (18, 8): the version field.
    let p = pkt(&[OP_REQ_MODE, 0, 18, 0, 8]);
    let a = run(&mut d, 0, p);
    assert_eq!(a, Act::In { gen: GEN_MODE, off: 18, n: 8 });
    assert_eq!(bytes(&d, &a, &p), b"Rev 5.00".to_vec());
}

#[test]
fn length_rules() {
    let mut d = drv_new(0);
    // 0 -> GOOD without data; past the window -> CHECK 5/24/00; odd -> padded.
    assert_eq!(run(&mut d, 0, pkt(&[OP_REQ_STAT, 0, 0, 0, 0])), GOOD);
    assert_eq!(run(&mut d, 0, pkt(&[OP_REQ_STAT, 0, 4, 0, 7])), Act::Done { err: 0x50, st: 0x11, ata: false });
    assert_eq!(d.sense, [5, 0x24, 0]);
    let p = pkt(&[OP_REQ_STAT, 0, 1, 0, 9]);
    let a = run(&mut d, 0, p);
    assert_eq!(a, Act::In { gen: GEN_STAT, off: 1, n: 9 });
    let b = bytes(&d, &a, &p);
    assert_eq!(b.len(), 10);
    assert_eq!(b[9], 0, "pad byte");
    // Fixed replies are cut to the allocation length, never grown.
    assert_eq!(run(&mut d, 0, pkt(&[OP_GET_TOC, 0, 0, 0x01, 0x98])), Act::In { gen: GEN_TOC, off: 0, n: 408 });
    assert_eq!(run(&mut d, 0, pkt(&[OP_GET_TOC, 0, 0, 0xFF, 0xFF])), Act::In { gen: GEN_TOC, off: 0, n: 408 });
    assert_eq!(run(&mut d, 0, pkt(&[OP_GET_TOC, 0, 0, 0, 0])), GOOD);
    assert_eq!(run(&mut d, 0, pkt(&[OP_REQ_SES, 0, 0, 0, 4])), Act::In { gen: GEN_SES, off: 0, n: 4 });
    assert_eq!(run(&mut d, 0, pkt(&[OP_REQ_ERROR, 0, 0, 0, 12])), Act::In { gen: GEN_SENSE, off: 0, n: 10 });
    // And to the PACKET byte count.
    let a = plan(&mut d, 0, PACKET, 0, 100, &pkt(&[OP_GET_TOC, 0, 0, 0x01, 0x98]), 0);
    assert_eq!(a, Act::In { gen: GEN_TOC, off: 0, n: 100 });
    // REQ_SES past the sessions: CHECK 5/24/00.
    assert!(matches!(run(&mut d, 0, pkt(&[OP_REQ_SES, 0, 2, 0, 6])), Act::Done { st: 0x11, .. }));
    let mut d2 = drv_new(v_d2());
    assert!(matches!(run(&mut d2, v_d2(), pkt(&[OP_REQ_SES, 0, 2, 0, 6])), Act::In { .. }));
    // Every In stays inside the reply buffer.
    for op in [OP_REQ_STAT, OP_REQ_MODE, OP_REQ_ERROR, OP_GET_TOC, OP_REQ_SES] {
        for off in [0u8, 1, 9, 31, 255] {
            for len in [0u8, 1, 2, 9, 10, 32, 255] {
                let a = run(&mut d, 0, pkt(&[op, 0, off, len, len]));
                assert!(act_ok(&a), "{op:#x} {off} {len}: {a:?}");
                if let Act::In { gen, off, n } = a {
                    let mut o = [0u8; REPLY_MAX];
                    let full = reply(&d, gen, &pkt(&[op]), &mut o);
                    assert!(off as usize + n as usize <= full, "{op:#x}");
                }
            }
        }
    }
}

#[test]
fn table_rows() {
    let mut d = drv_new(0);
    let v = 0;
    assert_eq!(run(&mut d, v, pkt(&[OP_TUR])), GOOD);
    assert_eq!(run(&mut d, v, pkt(&[OP_SYS70])), GOOD);
    assert_eq!(run(&mut d, v, pkt(&[OP_SYS71, 0, 0, 0, 0x0A])), Act::Stop(WHY_SEC));
    assert!(matches!(run(&mut d, 1 << 12, pkt(&[OP_SYS71])), Act::Done { err: 0x50, st: 0x11, .. }));
    assert_eq!(d.sense, [5, 0x20, 0]);
    assert_eq!(run(&mut d, v, pkt(&[OP_GET_SCD, 1, 0, 0, 14])), Act::In { gen: GEN_SCD, off: 0, n: 14 });
    let p = pkt(&[OP_GET_SCD, 0, 0, 0, 100]);
    let a = run(&mut d, v, p);
    assert_eq!(a, Act::In { gen: GEN_SCD, off: 0, n: 100 });
    let b = bytes(&d, &a, &p);
    assert_eq!((b.len(), b[1], b[3], b[4..].iter().all(|&x| x == 0)), (100, 0x15, 100, true));
    assert_eq!(run(&mut d, v, pkt(&[0x16])), Act::Stop(WHY_UNKNOWN));
    assert!(matches!(run(&mut d, 1 << 14, pkt(&[0x16])), Act::Done { st: 0x11, .. }));
    assert_eq!(run(&mut d, v, pkt(&[OP_SET_MODE, 0, 0, 0, 10])), Act::Out { off: 0, n: 10 });
    assert_eq!(run(&mut d, 1 << 15, pkt(&[OP_SET_MODE, 0, 0, 0, 10])), Act::Stop(WHY_OUT));
    assert!(matches!(run(&mut d, v, pkt(&[OP_SET_MODE, 0, 8, 0, 4])), Act::Done { st: 0x11, .. }));
    assert_eq!(run(&mut d, v, pkt(&[OP_CD_PLAY])), GOOD);
    assert_eq!(d.drv, DRIVE_PLAY);
    assert_eq!(run(&mut d, v, pkt(&[OP_CD_SEEK])), GOOD);
    assert_eq!(d.drv, DRIVE_PAUSE);
    // ATA commands.
    assert_eq!(plan(&mut d, v, ATA_SET_FEATURES, 3, 0, &[0; 12], 0), Act::Done { err: 0, st: 0x50, ata: true });
    assert_eq!(plan(&mut d, v, ATA_IDENTIFY_PACKET, 0, 0, &[0; 12], 0), Act::Stop(WHY_IDENT));
    assert_eq!(plan(&mut d, v, 0xEC, 0, 0, &[0; 12], 0), Act::Stop(WHY_ATA));
    assert_eq!(plan(&mut d, v, 0x08, 0, 0, &[0; 12], 0), Act::Stop(WHY_ATA));
    // SET_MODE's data lands in the settings, REQ_MODE shows it.
    apply_out(&mut d, 2, &[0xAA, 0xBB]);
    assert_eq!(&d.mode[..4], &[0, 0, 0xAA, 0xBB]);
    apply_out(&mut d, 9, &[1, 2]);
    assert_eq!(d.mode[9], 1);
    // D7: no disc, as E1: everything CHECK 2/3A/00 but REQ_ERROR.
    let mut n = drv_new(v_d7());
    for op in [OP_TUR, OP_REQ_STAT, OP_GET_TOC, OP_CD_READ, OP_SYS71] {
        assert_eq!(run(&mut n, v_d7(), pkt(&[op])), Act::Done { err: 0x20, st: 0x11, ata: false }, "{op:#x}");
    }
    let p = pkt(&[OP_REQ_ERROR, 0, 0, 0, 10]);
    let a = run(&mut n, v_d7(), p);
    assert_eq!(bytes(&n, &a, &p), SENSE_NODISC.to_vec(), "the E1 sense");
}

#[test]
fn first_tur_modes() {
    let ua = |m: u32, asc: u8| {
        let v = m << VAR_E2_TUR_SHIFT;
        let mut d = drv_new(v);
        assert_eq!(plan(&mut d, v, PACKET, 0, 0, &pkt(&[OP_TUR]), 800), Act::Done { err: 0x60, st: 0x11, ata: false });
        assert_eq!(d.sense, [6, asc, 0]);
        assert_eq!(plan(&mut d, v, PACKET, 0, 0, &pkt(&[OP_TUR]), 900), GOOD);
        assert_eq!(plan(&mut d, v, PACKET, 0, 0, &pkt(&[OP_TUR]), 99_000), GOOD);
    };
    ua(1, 0x28);
    ua(2, 0x29);
    // D: NOT READY for 1 s after the first TUR, then 6/28/00 once, then GOOD.
    let v = 3 << VAR_E2_TUR_SHIFT;
    let mut d = drv_new(v);
    let t = |d: &mut Drv, now: u32| plan(d, v, PACKET, 0, 0, &pkt(&[OP_TUR]), now);
    assert_eq!(t(&mut d, 800), Act::Done { err: 0x20, st: 0x11, ata: false });
    assert_eq!(d.sense, [2, 4, 1]);
    assert_eq!(t(&mut d, 1_700), Act::Done { err: 0x20, st: 0x11, ata: false });
    assert_eq!(t(&mut d, 1_800), Act::Done { err: 0x60, st: 0x11, ata: false });
    assert_eq!(d.sense, [6, 0x28, 0]);
    assert_eq!(t(&mut d, 1_900), GOOD);
    // A: GOOD from the first.
    let mut d = drv_new(0);
    assert_eq!(plan(&mut d, 0, PACKET, 0, 0, &pkt(&[OP_TUR]), 800), GOOD);
    assert_eq!(d.sense, [0; 3]);
}

#[test]
fn cd_read_rules() {
    let rd = |fl: u8, fad: u32, cnt: u32| pkt(&[OP_CD_READ, fl, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8, 0, 0, 0, (cnt >> 16) as u8, (cnt >> 8) as u8, cnt as u8]);
    let mut d = drv_new(0);
    assert_eq!(run(&mut d, 0, rd(0x20, 150, 16)), Act::Read { fad: 150, cnt: 16 });
    assert_eq!(run(&mut d, 0, rd(0x24, 150, 1)), Act::Read { fad: 150, cnt: 1 });
    assert!(matches!(run(&mut d, 0, rd(0x28, 150, 1)), Act::Done { err: 0x50, st: 0x11, .. }), "Mode 2 on Mode 1: 5/64");
    assert_eq!(d.sense, [5, 0x64, 0]);
    assert_eq!(run(&mut d, 0, rd(0x20, 150, 17)), Act::Stop(WHY_LONG));
    assert_eq!(run(&mut d, 0, rd(0x20, 150, 0)), GOOD);
    assert_eq!(run(&mut d, 0, rd(0x10, 150, 1)), Act::Stop(WHY_FORM), "raw 2352");
    assert_eq!(run(&mut d, 0, rd(0x21, 150, 1)), Act::Stop(WHY_FORM), "MSF");
    assert_eq!(run(&mut d, 0, rd(0x26, 150, 1)), Act::Stop(WHY_FORM), "Mode 2 formless");
    assert_eq!(run(&mut d, 0, rd(0x20, 1145, 6)), Act::Stop(WHY_RANGE));
    assert_eq!(run(&mut d, 0, rd(0x20, 149, 1)), Act::Stop(WHY_RANGE));
    assert_eq!(run(&mut d, 0, rd(0x20, 1144, 6)), Act::Read { fad: 1144, cnt: 6 });
    // DMA (features bit 0): stop, or CHECK by bit 16.
    assert_eq!(plan(&mut d, 0, PACKET, 1, 0xEB14, &rd(0x20, 150, 7), 0), Act::Stop(WHY_DMA));
    assert!(matches!(plan(&mut d, 1 << 16, PACKET, 1, 0xEB14, &rd(0x20, 150, 7), 0), Act::Done { st: 0x11, .. }));
    // A byte count below a sector.
    assert_eq!(plan(&mut d, 0, PACKET, 0, 512, &rd(0x20, 150, 1), 0), Act::Stop(WHY_FORM));
    // D2: Mode 2 Form 1 at 11850 reads; Mode 1 there is 5/64; the audio session stops.
    let mut d2 = drv_new(v_d2());
    assert_eq!(run(&mut d2, v_d2(), rd(0x28, 11850, 16)), Act::Read { fad: 11850, cnt: 16 });
    assert!(matches!(run(&mut d2, v_d2(), rd(0x24, 11850, 1)), Act::Done { st: 0x11, .. }));
    assert_eq!(run(&mut d2, v_d2(), rd(0x20, 150, 1)), Act::Stop(WHY_FORM));
    // D3: the high density boot area.
    let mut d3 = drv_new(v_d3());
    assert_eq!(run(&mut d3, v_d3(), rd(0x24, 45150, 7)), Act::Read { fad: 45150, cnt: 7 });
    // After a read: head past the sectors sent, pause.
    let a = Act::Read { fad: 45150, cnt: 7 };
    after(&mut d3, &a, &rd(0x24, 45150, 7), 7);
    assert_eq!((d3.head, d3.drv, d3.nsec), (45157, DRIVE_PAUSE, 7));
    assert_eq!(secnr_lo(&d3), 0x81);
    // CD_READ2 (0x31) takes the same CDB.
    let mut p = rd(0x20, 150, 2);
    p[0] = OP_CD_READ2;
    assert_eq!(run(&mut drv_new(0), 0, p), Act::Read { fad: 150, cnt: 2 });
}

#[test]
fn stop_stages() {
    let s = |n: u32| n << VAR_E2_STAGE_SHIFT;
    let mut d = drv_new(s(1));
    assert_eq!(run(&mut d, s(1), pkt(&[OP_TUR])), GOOD, "stage 1: no-data commands go on");
    assert_eq!(run(&mut d, s(1), pkt(&[OP_REQ_STAT, 0, 0, 0, 10])), Act::Stop(WHY_STAGE));
    let mut d = drv_new(s(2));
    let p = pkt(&[OP_GET_TOC, 0, 0, 1, 0x98]);
    let a = run(&mut d, s(2), p);
    assert!(matches!(a, Act::In { .. }));
    after(&mut d, &a, &p, 0);
    assert_eq!(run(&mut d, s(2), pkt(&[OP_TUR])), Act::Stop(WHY_STAGE));
    let mut d = drv_new(s(3));
    let p = pkt(&[OP_SYS70]);
    let a = run(&mut d, s(3), p);
    after(&mut d, &a, &p, 0);
    assert_eq!(run(&mut d, s(3), pkt(&[OP_TUR])), Act::Stop(WHY_STAGE));
    let mut d = drv_new(s(4));
    assert_eq!(run(&mut d, s(4), pkt(&[OP_CD_READ, 0x20, 0, 0, 150, 0, 0, 0, 0, 0, 1])), Act::Stop(WHY_STAGE));
    assert!(stop_after_block(s(5), 1) && !stop_after_block(s(5), 2) && !stop_after_block(0, 1));
}

#[test]
fn sector_pattern_and_crc() {
    let b: Vec<u8> = (0..2048).map(|i| sector_byte(150, i)).collect();
    assert_eq!(&b[..16], b"NETGD E2 SECTOR ");
    assert_eq!(&b[16..20], &[0, 0, 0, 150]);
    assert_eq!(b[20], (20 + 150) as u8);
    assert_eq!(b[2047], ((2047 + 150) & 0xFF) as u8);
    for i in 0..1024 {
        assert_eq!(sector_word(150, i), b[2 * i as usize] as u16 | (b[2 * i as usize + 1] as u16) << 8);
    }
    // CRC-32 check value.
    let c = b"123456789".iter().fold(CRC_INIT, |c, &x| crc_byte(c, x));
    assert_eq!(!c, 0xCBF4_3926);
    assert_eq!(!crc_word(crc_word(CRC_INIT, 0x3231), 0x3433), !b"1234".iter().fold(CRC_INIT, |c, &x| crc_byte(c, x)));
}

#[test]
fn slot19_values_only() {
    for v in [XFER_OFF, XFER_PIO_RD] {
        assert!(write_value_ok(SL_XFER, v, E2));
    }
    for v in [0u16, 1, 2, 0x0F01, 0x0F02, 0x0F04, 0x0F0C, 0x0008, 0xFFFF] {
        assert!(!write_value_ok(SL_XFER, v, E2), "{v:#x}: no DMA mode, no write flow control");
    }
    assert!(access_ok_e1(MODE_CORE, ACC_CWR, SL_XFER));
}
