//! `psload::run6h` (B3): the variant, the GDI disc against `discimg`'s
//! GDI answers (TOC areas 0 / 1, REQ_SES), the sector map (2048 / 2352
//! files), the plan of the BIOS's boot reads (F0 §9: IP 7 + 9, PVD, root,
//! 1ST_READ in one CD_READ of 99..207 sectors at FAD >= 450000), ATA NOP /
//! DEVICE RESET, the chunk window. The GDI is generated here (a layout like
//! the B0 images: no disc data).

use discimg::atapi;
use psload::run6h::*;

/// A compact GD layout as the B0 images (`mkgd_compact.py`): T1 data 0,
/// T2 audio 450, T3 data 45000 (32 sectors), T4 audio T5 - 151, T5 data =
/// 1ST_READ of `n5` sectors ending at LBA 549150. `ss3`: T3's file sector
/// size (2048 or 2352).
fn gdi_text(n5: u32, ss3: u32) -> (String, [u32; 5]) {
    let t5 = 549_150 - n5;
    let t4 = t5 - 151;
    let s = format!(
        "5\r\n1 0 4 2048 track01.iso 0\r\n2 450 0 2352 track02.raw 0\r\n3 45000 4 {ss3} \"track 03.bin\" 0\r\n4 {t4} 0 2352 track04.raw 0\r\n5 {t5} 4 2048 track05.iso 0\r\n"
    );
    (s, [33, 300, 32, 151, n5])
}

fn disc(n5: u32, ss3: u32) -> (HDisc, heapless::Vec<discimg::TrackDesc, { discimg::MAX_TRACKS }>) {
    let (txt, counts) = gdi_text(n5, ss3);
    let mut v = discimg::gdi::parse_vec(txt.as_bytes()).expect("gdi parses");
    let mut hd = HDISC0;
    for (i, t) in v.iter_mut().enumerate() {
        t.sector_count = counts[i];
        hd.push(HTrk { no: t.number, ctrl: t.ctrl, ss: t.sector_size, lba: t.start_lba, count: counts[i], ..HTRK0 }).unwrap();
    }
    assert_eq!(v[2].filename.as_str(), "track 03.bin");
    (hd, v)
}

fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
fn rd_cdb(fl: u8, fad: u32, cnt: u32) -> [u8; 12] {
    pkt(&[0x30, fl, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8, 0, 0, 0, (cnt >> 16) as u8, (cnt >> 8) as u8, cnt as u8, 0])
}

#[test]
fn variant() {
    assert!(variant_ok_h(0));
    assert_eq!(eff_variant(0), 0x0030_5000);
    assert!(variant_ok_g(eff_variant(0)));
    // 0x71 / unknown stop on request.
    assert_eq!(var_sec(eff_variant(VH_SEC_STOP)), 0);
    assert_eq!(eff_variant(VH_UNK_STOP) & VAR_E2_UNK_CHECK, 0);
    // Folder, PS stage.
    assert_eq!(vh_dir(0), 1);
    assert_eq!(vh_dir(42 << VH_DIR_SHIFT), 42);
    assert!(variant_ok_h(99 << VH_DIR_SHIFT) && !variant_ok_h(100 << VH_DIR_SHIFT));
    for s in 0..=4u32 {
        assert_eq!(vh_ps_stage(s << VH_PS_SHIFT), 4 - s as usize);
    }
    for v in [2u32, 3, 5 << VH_PS_SHIFT, 7 << 8, 1 << 7, 1 << 23, 1 << 31] {
        assert!(!variant_ok_h(v), "{v:#x}");
    }
    // Every known field maps to an E3 variant the shared code accepts.
    for v in [VH_KNOWN & !VH_STAGE_MASK & !VH_OBS_MASK & !VH_DIR_MASK & !VH_PS_MASK, 6 << 8, 1, 3 << 4] {
        assert!(variant_ok_h(v) && variant_ok_g(eff_variant(v)), "{v:#x}");
    }
    assert!(vh_smc(0) && !vh_smc(VH_NO_SMC));
    assert_eq!((run_ms(0), quiet_ms(0), run_ms(1), quiet_ms(1)), (RUN_MS, QUIET_MS, RUN_SHORT_MS, QUIET_SHORT_MS));
}

#[test]
fn toc_and_sessions_match_discimg() {
    for (n5, ss3) in [(99, 2048), (207, 2352), (1, 2048)] {
        let (hd, v) = disc(n5, ss3);
        let boot = atapi::gdi_boot_area_lba(&v[..]);
        assert_eq!(hd.boot_lba(), boot);
        assert_eq!(boot, 45_000);
        assert_eq!(hd.leadout_lba(), atapi::leadout_lba(&v[..], false));
        assert_eq!(hd.leadout_lba(), 549_150);
        for area in 0..2u8 {
            let mut want = [0u8; 408];
            atapi::build_toc(&v[..], false, boot, area, &mut want);
            let mut got = [0u8; 408];
            toc_h(&hd, area, &mut got);
            assert_eq!(got[..], want[..], "area {area}");
        }
        for s in 0..4u8 {
            assert_eq!(ses_h(&hd, s, 0x02), atapi::req_ses_reply(&v[..], false, boot, NSES_GD, s, 0x02), "ses {s}");
        }
        // The HD area: tracks 3..5, lead-out FAD 549300.
        let mut o = [0u8; 408];
        toc_h(&hd, 1, &mut o);
        assert_eq!(&o[8..12], &[0x41, 0x00, 0xB0, 0x5E]);
        assert_eq!(&o[396..408], &[0x41, 3, 0, 0, 0x41, 5, 0, 0, 0x41, 0x08, 0x61, 0xB4]);
    }
}

#[test]
fn sectors() {
    let (hd, _) = disc(99, 2352);
    // T3 (2352 raw): the data after the 16-byte header.
    assert_eq!(locate(&hd, 45_150), Some((2, 16)));
    assert_eq!(locate(&hd, 45_151), Some((2, 2352 + 16)));
    // T5 (2048): 1ST_READ at FAD 549201.
    let t5 = 549_150 - 99 + 150;
    assert_eq!(locate(&hd, t5), Some((4, 0)));
    assert_eq!(locate(&hd, t5 + 98), Some((4, 98 * 2048)));
    assert_eq!(locate(&hd, t5 + 99), None);
    // The gap between T3 and T4 (sparse layout, high LBAs) holds nothing.
    assert_eq!(locate(&hd, 45_182), None);
    assert_eq!(locate(&hd, 300_000), None);
    assert!(hd.track_at(t5).unwrap().fad() >= 450_000);
}

#[test]
fn boot_reads() {
    let (hd, _) = disc(207, 2048);
    let mut d = drv_new(eff_variant(0));
    assert_eq!(secnr_word(&d), 0x1482);
    let p = |d: &mut Drv, feat: u8, cdb: [u8; 12]| plan_h(d, &hd, 0, 0, PACKET, feat, 408, &cdb, 1_000);
    // The BIOS's GD boot (F0 §9.2): 0x24 = data only, Mode 1, DMA.
    assert_eq!(p(&mut d, 1, rd_cdb(0x24, 45_150, 7)), HAct::Dma { fad: 45_150, cnt: 7 });
    assert_eq!(p(&mut d, 1, rd_cdb(0x24, 45_157, 9)), HAct::Dma { fad: 45_157, cnt: 9 });
    assert_eq!(p(&mut d, 1, rd_cdb(0x24, 45_166, 1)), HAct::Dma { fad: 45_166, cnt: 1 });
    let t5 = 549_150 - 207 + 150;
    assert_eq!(p(&mut d, 1, rd_cdb(0x24, t5, 207)), HAct::Dma { fad: t5, cnt: 207 });
    // Any type (0x20) is fine; Mode 2 Form 1 (0x28) on a GDI is CHECK 5/64.
    assert_eq!(p(&mut d, 1, rd_cdb(0x20, t5, 1)), HAct::Dma { fad: t5, cnt: 1 });
    assert!(matches!(p(&mut d, 1, rd_cdb(0x28, t5, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, 0x64, 0]);
    // Past the track, in the gap, on audio, MSF, raw: CHECK.
    assert!(matches!(p(&mut d, 1, rd_cdb(0x24, t5, 208)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_RANGE, 0]);
    assert!(matches!(p(&mut d, 1, rd_cdb(0x24, 300_000, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert!(matches!(p(&mut d, 1, rd_cdb(0x24, 600, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_BAD_MODE, 0]);
    assert!(matches!(p(&mut d, 1, rd_cdb(0x25, t5, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert!(matches!(p(&mut d, 1, rd_cdb(0x34, t5, 1)), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    // cnt 0: GOOD; PIO: E2's read up to 16 sectors (byte count >= a sector).
    assert_eq!(p(&mut d, 1, rd_cdb(0x24, t5, 0)), HAct::E2(GOOD));
    assert_eq!(plan_h(&mut d, &hd, 0, 0, PACKET, 0, 0, &rd_cdb(0x24, t5, 16), 0), HAct::E2(Act::Read { fad: t5, cnt: 16 }));
    assert!(matches!(plan_h(&mut d, &hd, 0, 0, PACKET, 0, 0, &rd_cdb(0x24, t5, 17), 0), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    // 0x31: CHECK 5/20/00.
    assert!(matches!(p(&mut d, 1, pkt(&[0x31, 0x24])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [5, ASC_BAD_OP, 0]);
    // DMA off (bit 18): E2's stop.
    assert_eq!(plan_h(&mut d, &hd, VH_DMA_OFF, 0, PACKET, 1, 0, &rd_cdb(0x24, 45_150, 7), 0), HAct::E2(Act::Stop(WHY_DMA)));
    // Stop stage 6 after a drained DMA read; stage 4 at a read.
    assert_eq!(plan_h(&mut d, &hd, 6 << 8, 1, PACKET, 0, 0, &pkt(&[0]), 0), HAct::E2(Act::Stop(WHY_STAGE)));
    assert_eq!(plan_h(&mut d, &hd, 4 << 8, 0, PACKET, 1, 0, &rd_cdb(0x24, 45_150, 7), 0), HAct::E2(Act::Stop(WHY_STAGE)));
}

#[test]
fn other_commands() {
    let (hd, _) = disc(99, 2048);
    let mut d = drv_new(eff_variant(0));
    let a = |d: &mut Drv, v: u32, cmd: u8, p: [u8; 12]| plan_h(d, &hd, v, 0, cmd, 0, 0, &p, 0);
    // ATA: SET FEATURES GOOD, NOP GOOD (bit 16: ABRT), DEVICE RESET,
    // anything else ABRT.
    assert_eq!(a(&mut d, 0, 0xEF, [0; 12]), HAct::E2(Act::Done { err: 0, st: 0x50, ata: true }));
    assert_eq!(a(&mut d, 0, ATA_NOP, [0; 12]), HAct::E2(Act::Done { err: 0, st: 0x50, ata: true }));
    assert_eq!(a(&mut d, VH_NOP_ABRT, ATA_NOP, [0; 12]), HAct::E2(Act::Done { err: 4, st: 0x51, ata: true }));
    assert_eq!(a(&mut d, 0, ATA_DEVICE_RESET, [0; 12]), HAct::DevReset);
    assert_eq!(a(&mut d, 0, 0xA1, [0; 12]), HAct::E2(Act::Done { err: 4, st: 0x51, ata: true }));
    // 0x71: CHECK by default, stop with bit 12; unknown likewise.
    assert!(matches!(a(&mut d, 0, PACKET, pkt(&[0x71, 0x1F])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(a(&mut d, VH_SEC_STOP, PACKET, pkt(&[0x71, 0x1F])), HAct::E2(Act::Stop(WHY_SEC)));
    assert!(matches!(a(&mut d, 0, PACKET, pkt(&[0x16])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(a(&mut d, VH_UNK_STOP, PACKET, pkt(&[0x16])), HAct::E2(Act::Stop(WHY_UNKNOWN)));
    // GET_TOC: 408 bytes (cut to the byte count), REQ_SES 0/1, 2 CHECK.
    assert_eq!(
        plan_h(&mut d, &hd, 0, 0, PACKET, 0, 0x198, &pkt(&[0x14, 1, 0, 1, 0x98]), 0),
        HAct::E2(Act::In { gen: GEN_TOC, off: 0, n: 408 })
    );
    assert_eq!(a(&mut d, 0, PACKET, pkt(&[0x15, 0, 0, 0, 6])), HAct::E2(Act::In { gen: GEN_SES, off: 0, n: 6 }));
    assert!(matches!(a(&mut d, 0, PACKET, pkt(&[0x15, 0, 2, 0, 6])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    // REQ_MODE "Rev 5.00" (E2's table), TUR GOOD.
    assert_eq!(a(&mut d, 0, PACKET, pkt(&[0x11, 0, 0x12, 0, 8])), HAct::E2(Act::In { gen: GEN_MODE, off: 0x12, n: 8 }));
    let mut o = [0u8; REPLY_MAX];
    reply_h(&d, &hd, GEN_MODE, &pkt(&[0x11]), &mut o);
    assert_eq!(&o[0x12..0x1A], b"Rev 5.00");
    assert_eq!(a(&mut d, 0, PACKET, [0; 12]), HAct::E2(GOOD));
    // Replies from the GDI.
    let n = reply_h(&d, &hd, GEN_SES, &pkt(&[0x15, 0, 0]), &mut o);
    assert_eq!(&o[..n], &[0x02, 0, 2, 0x08, 0x61, 0xB4]);
    reply_h(&d, &hd, GEN_STAT, &pkt(&[0x10]), &mut o);
    assert_eq!(&o[..4], &[0x02, 0x8F, 0x41, 1]);
}

#[test]
fn disc_rules() {
    let mut hd = HDISC0;
    assert_eq!(hd.check(), GDI_EMPTY);
    hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: 0, count: 100, ..HTRK0 }).unwrap();
    hd.t[0].lba = 100;
    assert_eq!(hd.push(HTrk { no: 2, ctrl: 0, ss: 2352, lba: 50, count: 10, ..HTRK0 }), Err(GDI_ORDER));
    assert_eq!(hd.push(HTrk { no: 1, ctrl: 0, ss: 2352, lba: 450, count: 10, ..HTRK0 }), Err(GDI_ORDER));
    hd.t[0].lba = 0;
    assert_eq!(hd.push(HTrk { no: 2, ctrl: 0, ss: 2336, lba: 450, count: 10, ..HTRK0 }), Err(GDI_SIZE));
    assert_eq!(hd.push(HTrk { no: 0, ctrl: 0, ss: 2352, lba: 450, count: 10, ..HTRK0 }), Err(GDI_NUMBER));
    for i in 2..=NTRK_H as u32 {
        hd.push(HTrk { no: i as u8, ctrl: 0, ss: 2352, lba: 1000 * i, count: 10, ..HTRK0 }).unwrap();
    }
    assert_eq!(hd.push(HTrk { no: 99, ctrl: 0, ss: 2352, lba: 900_000, count: 10, ..HTRK0 }), Err(GDI_MANY));
    assert_eq!(hd.check(), GDI_OK);
    // A file running into the next track: the later track holds the overlap.
    let mut o = HDISC0;
    o.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: 0, count: 600, ..HTRK0 }).unwrap();
    o.push(HTrk { no: 2, ctrl: 0, ss: 2352, lba: 450, count: 300, ..HTRK0 }).unwrap();
    assert_eq!(o.index_at(150 + 449), Some(0));
    assert_eq!(o.index_at(150 + 450), Some(1));
    assert_eq!(o.index_at(150 + 750), None);
}

#[test]
fn chunks() {
    // 207 sectors = 211968 words: 51 chunks of 4080 and a tail of 3888.
    let nw = 207 * 1024u32;
    let mut done = 0;
    let mut n = 0;
    while done < nw {
        let c = chunk_words(nw - done);
        assert!(c % BURST_WORDS == 0 && c <= PREFILL_WORDS);
        let (s, off, ns) = window(done, c);
        assert_eq!(s, done / 1024);
        assert!(ns <= WIN_SECTORS && off + c <= ns * 1024);
        done += c;
        n += 1;
    }
    assert_eq!((done, n), (nw, 52));
    assert_eq!(window(4080, 4080), (3, 1008, 5));
    assert_eq!(window(0, 3 * 1024), (0, 0, 3));
    assert!(h_max_ms(207) > 207 * 258 / 1000 * 4);
}

#[test]
fn reset_rule() {
    // health6 stops at any DC_RSTn fall; B3's rule rides through up to
    // NRSTN_MAX of them (the sticky seen_rst bit excused), RSTn low only in
    // the grace, and never a fault or a lost core_run.
    assert_eq!(health6(ST_RUN | ST_RST_FELL, ST_RUN), Some(AB_RSTFALL));
    assert_eq!(health_h(ST_RUN, ST_RUN, true, false), None);
    assert_eq!(health_h(ST_RUN | ST_RST_FELL, ST_RUN, true, false), None);
    assert_eq!(health_h(ST_RUN | ST_RST_FELL, ST_RUN, false, false), Some(AB_RSTFALL));
    assert_eq!(health_h((ST_RUN & !ST_RSTN) | ST_RST_FELL, ST_RUN, true, true), None);
    assert_eq!(health_h((ST_RUN & !ST_RSTN) | ST_RST_FELL, ST_RUN, true, false), Some(AB_RSTFALL));
    assert_eq!(health_h(ST_RUN & !ST_CORE_RUN, ST_RUN, true, true), Some(AB_WSTATE));
    assert_eq!(health_h(ST_RUN | ST_FAULT, ST_RUN, true, true), Some(AB_FAULT6));
    assert!(SRST_WAIT_H_MS + 100 < REFRESH_MAX_MS * 3);
}

#[test]
fn gdi_fad_range() {
    let mut hd = HDISC0;
    assert_eq!(hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: u32::MAX - 10, count: 1, ..HTRK0 }), Err(GDI_RANGE));
    assert_eq!(hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: 0, count: u32::MAX, ..HTRK0 }), Err(GDI_RANGE));
    assert_eq!(hd.push(HTrk { no: 1, ctrl: 4, ss: 2048, lba: FAD_MAX - 151, count: 1, ..HTRK0 }), Ok(()));
}

/// B5: the GDEMU-compatible `0x52` (only with VH_GDEMU; B3 / B4 keep CHECK).
#[test]
fn gdemu_menu_command() {
    let (hd, _) = disc(99, 2048);
    let mut d = drv_new(eff_variant(0));
    let a = |d: &mut Drv, v: u32, bc: u16, p: [u8; 12]| plan_h(d, &hd, v, 0, PACKET, 0, bc, &p, 0);
    // Off: an unknown opcode (CHECK 5/20/00), as B4 answered on HW.
    assert!(matches!(a(&mut d, 0, 0x198, pkt(&[0x52])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [SENSE_ILLEGAL, ASC_BAD_OP, 0]);
    // On: 52 00 = 8 bytes (GDmenu's CDB: allocation 0 = all of it).
    assert_eq!(a(&mut d, VH_GDEMU, 0x198, pkt(&[0x52])), HAct::E2(Act::In { gen: GEN_GDVER, off: 0, n: 8 }));
    assert_eq!(a(&mut d, VH_GDEMU, 0x198, pkt(&[0x52, 0, 0, 0, 4])), HAct::E2(Act::In { gen: GEN_GDVER, off: 0, n: 4 }));
    let mut o = [0u8; REPLY_MAX];
    assert_eq!(reply_h(&d, &hd, GEN_GDVER, &pkt(&[0x52]), &mut o), 8);
    // Bootloader 0.0.0, firmware 5.20.0 (>= 5.13.0, GDmenu v0.6's minimum).
    assert_eq!(&o[..8], &[0, 0, 0, 0, 0x00, 0x00, 0x20, 0x05]);
    assert!(u32::from_le_bytes([o[4], o[5], o[6], o[7]]) >= gdemu_word((5, 13, 0)));
    // Mount / step (GDmenu: 52 81 55 to scan, 52 82 NN to select).
    assert_eq!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x82, 3, 0])), HAct::Gdemu(Gd::Mount(3)));
    assert_eq!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x82, 0x2C, 1])), HAct::Gdemu(Gd::Mount(300)));
    assert_eq!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x81, 0x55])), HAct::Gdemu(Gd::Next));
    assert_eq!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x81, 0x44])), HAct::Gdemu(Gd::Prev));
    assert!(matches!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x81, 0x01])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [SENSE_ILLEGAL, ASC_BAD_FIELD, 0]);
    assert!(matches!(a(&mut d, VH_GDEMU, 0, pkt(&[0x52, 0x10])), HAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert!(act_ok_h(&HAct::Gdemu(Gd::Next)));
    // Other commands do not change with the bit.
    assert_eq!(a(&mut d, VH_GDEMU, 0, pkt(&[0x15, 0, 0, 0, 6])), HAct::E2(Act::In { gen: GEN_SES, off: 0, n: 6 }));
    assert!(variant_ok_h(VH_GDEMU | VH_NOP_ABRT) && variant_ok_g(eff_variant(VH_GDEMU)));
    assert_eq!(eff_variant(VH_GDEMU), eff_variant(0));
}

/// B5..b7v6's `gd_target` over a card whose folders 01..99 exist exactly
/// when `has(n)` (the old search asked `has` number by number): the root
/// walk offers them in a scrambled directory order.
fn tg(g: Gd, cur: u16, dir0: u16, has: impl Fn(u16) -> bool) -> Option<u16> {
    let order: Vec<u16> = (1..=99u16).map(|k| (k * 37) % 99 + 1).collect();
    gd_target(
        g,
        cur,
        dir0,
        |b| {
            for &n in &order {
                if has(n) {
                    b.offer(n, 1000 + n as u32);
                }
            }
        },
        |n, cl| {
            assert_eq!(cl, 1000 + n as u32, "has() gets the folder's cluster");
            has(n)
        },
    )
}

#[test]
fn gdemu_targets() {
    let set = [1u16, 2, 5, 12];
    let has = |n: u16| set.contains(&n);
    // B5v5: 52 82 n = the n-th image (1-based, ascending), 0 = the boot folder.
    assert_eq!(tg(Gd::Mount(1), 5, 1, has), Some(1));
    assert_eq!(tg(Gd::Mount(3), 1, 1, has), Some(5));
    assert_eq!(tg(Gd::Mount(4), 1, 1, has), Some(12));
    assert_eq!(tg(Gd::Mount(5), 1, 1, has), None);
    assert_eq!(tg(Gd::Mount(0), 5, 1, has), Some(1));
    assert_eq!(tg(Gd::Mount(0), 5, 3, has), None);
    assert_eq!(tg(Gd::Mount(99), 1, 1, |_| true), Some(99));
    assert_eq!(tg(Gd::Mount(100), 1, 1, |_| true), None);
    // b5-7's card: 01..06, 08..12 (07 empty): list row 11 is folder 12, and
    // stepping visits the rows in the same order.
    let card = |n: u16| (1..=12).contains(&n) && n != 7;
    assert_eq!(tg(Gd::Mount(11), 1, 1, card), Some(12));
    assert_eq!(tg(Gd::Mount(7), 1, 1, card), Some(8));
    let mut cur = 1u16;
    for row in 2..=11u16 {
        cur = tg(Gd::Next, cur, 1, card).unwrap();
        assert_eq!(tg(Gd::Mount(row), 1, 1, card), Some(cur));
    }
    assert_eq!(tg(Gd::Next, cur, 1, card), Some(1));
    assert_eq!(tg(Gd::Next, 1, 1, has), Some(2));
    assert_eq!(tg(Gd::Next, 2, 1, has), Some(5));
    assert_eq!(tg(Gd::Next, 12, 1, has), Some(1));
    assert_eq!(tg(Gd::Prev, 1, 1, has), Some(12));
    assert_eq!(tg(Gd::Prev, 5, 1, has), Some(2));
    assert_eq!(tg(Gd::Next, 7, 1, |n| n == 7), Some(7));
    assert_eq!(tg(Gd::Next, 7, 1, |_| false), None);
    // GDmenu's scan from the menu (01): 02, 05, 12, then back to 01.
    let mut cur = 1;
    let mut seen = vec![];
    loop {
        cur = tg(Gd::Next, cur, 1, has).unwrap();
        if cur == 1 {
            break;
        }
        seen.push(cur);
    }
    assert_eq!(seen, [2, 5, 12]);
}

/// B5v4: an audio-only CDI mounts (stock mounts folder 11, SECNR format 1);
/// a CDI with data whose boot track is not data still does not.
#[test]
fn cdi_audio_only_mounts() {
    let mut a = hdisc_cdi(1, 1);
    assert_eq!(a.check(), GDI_EMPTY);
    a.push(HTrk::cd(1, 0, 2352, 0, 302, psload::run6e::TM_AUDIO, 1)).unwrap();
    a.push(HTrk::cd(2, 0, 2352, 452, 402, psload::run6e::TM_AUDIO, 1)).unwrap();
    assert_eq!(a.check(), GDI_OK);
    assert_eq!(a.fmt(), 0x10);
    let mut b = hdisc_cdi(2, 1);
    b.push(HTrk::cd(1, 0, 2352, 0, 302, psload::run6e::TM_AUDIO, 1)).unwrap();
    b.push(HTrk::cd(2, 4, 2336, 11702, 4000, psload::run6e::TM_MODE2, 2)).unwrap();
    assert_eq!(b.check(), GDI_EMPTY);
}

/// B5v4: a `0x52` step onto a folder that does not mount serves an empty
/// drive: SECNR 0x07, NOT READY / MEDIUM NOT PRESENT for every packet but
/// REQ_ERROR and `0x52` (which keeps stepping).
#[test]
fn empty_folder_drive() {
    let hd = HDISC0;
    let v = VH_GDEMU;
    let mut d = drv_new(eff_variant_empty(v));
    assert_eq!(secnr_word(&d), 0x1407);
    for op in [0x00u8, 0x11, 0x14, 0x15, 0x30, 0x70, 0x71] {
        let a = plan_h(&mut d, &hd, v, 0, PACKET, 0, 0x198, &pkt(&[op]), 0);
        assert_eq!(a, HAct::E2(Act::Done { err: SENSE_NOT_READY << 4, st: ST_CHECK, ata: false }), "op {op:#x}");
        assert_eq!(d.sense, [SENSE_NOT_READY, ASC_NO_MEDIUM, 0]);
    }
    assert!(matches!(plan_h(&mut d, &hd, v, 0, PACKET, 0, 10, &pkt(&[0x13, 0, 0, 0, 10]), 0), HAct::E2(Act::In { .. })));
    assert_eq!(plan_h(&mut d, &hd, v, 0, PACKET, 0, 0, &pkt(&[0x52, 0x81, 0x55]), 0), HAct::Gdemu(Gd::Next));
    assert_eq!(plan_h(&mut d, &hd, v, 0, PACKET, 0, 0, &pkt(&[0x52, 0x82, 0x01]), 0), HAct::Gdemu(Gd::Mount(1)));
    // ATA commands as before.
    assert!(matches!(plan_h(&mut d, &hd, v, 0, 0xEF, 0, 0, &[0; 12], 0), HAct::E2(Act::Done { ata: true, .. })));
}

/// B7 §2.5: a card's root as `(name, has an image)`, walked in this order;
/// folder numbers by `discimg::slot::number_of` (2..4 digits), as the
/// firmware's root walk does. The cluster is the entry's index.
fn tg_card(root: &[(&str, bool)], g: Gd, cur: u16, dir0: u16, walks: &mut u32) -> Option<u16> {
    gd_target(
        g,
        cur,
        dir0,
        |b| {
            *walks += 1;
            for (i, &(name, _)) in root.iter().enumerate() {
                if let Some(n) = discimg::slot::number_of(name.as_bytes()) {
                    b.offer(n, i as u32);
                }
            }
        },
        |_, cl| root[cl as usize].1,
    )
}

#[test]
fn gdemu_targets_three_and_four_digit_folders() {
    let root = [
        ("0100", true),
        ("01", true),
        ("GAMES", true),
        ("150", false), // no image: skipped
        ("02", true),
        ("9999", true),
        ("1", true),     // one digit: not a numbered folder
        ("12345", true), // five digits: neither
        ("099", true),
        ("001", false), // a second folder 1: the first one (`01`) counts
        ("200", true),
        ("0000", true), // 0: not a slot
    ];
    let mut w = 0;
    let mut t = |g, cur, dir0| tg_card(&root, g, cur, dir0, &mut w);
    // the list: 1, 2, 99, 100, 200, 9999
    let list: Vec<u16> = (1..=7).filter_map(|r| t(Gd::Mount(r), 1, 1)).collect();
    assert_eq!(list, [1, 2, 99, 100, 200, 9999]);
    assert_eq!(t(Gd::Mount(0), 5, 100), Some(100));
    assert_eq!(t(Gd::Mount(0), 5, 150), None, "no image in 150");
    assert_eq!(t(Gd::Mount(0), 5, 3), None);
    assert_eq!(t(Gd::Mount(10_000), 1, 1), None);
    // steps visit the list in order and wrap both ways
    let mut cur = 1u16;
    let mut seen = vec![];
    for _ in 0..6 {
        cur = t(Gd::Next, cur, 1).unwrap();
        seen.push(cur);
    }
    assert_eq!(seen, [2, 99, 100, 200, 9999, 1]);
    let mut seen = vec![];
    for _ in 0..6 {
        cur = t(Gd::Prev, cur, 1).unwrap();
        seen.push(cur);
    }
    assert_eq!(seen, [9999, 200, 100, 99, 2, 1]);
    // from a folder with no image (an empty drive on 150)
    assert_eq!(t(Gd::Next, 150, 1), Some(200));
    assert_eq!(t(Gd::Prev, 150, 1), Some(100));
}

#[test]
fn gdemu_targets_many_folders_batch_by_batch() {
    // 300 folders 001..300 (three digits), every third without an image,
    // in a scrambled directory order.
    let names: Vec<(String, bool)> = (1..=300u16).map(|k| (k * 7) % 300 + 1).map(|n| (format!("{n:03}"), n % 3 != 0)).collect();
    let root: Vec<(&str, bool)> = names.iter().map(|(s, b)| (s.as_str(), *b)).collect();
    let with: Vec<u16> = (1..=300).filter(|n| n % 3 != 0).collect();
    let mut w = 0;
    for (row, &f) in with.iter().enumerate() {
        assert_eq!(tg_card(&root, Gd::Mount(row as u16 + 1), 1, 1, &mut w), Some(f));
    }
    assert_eq!(tg_card(&root, Gd::Mount(with.len() as u16 + 1), 1, 1, &mut w), None);
    // the last row costs one root walk a batch of 16 folders
    w = 0;
    tg_card(&root, Gd::Mount(with.len() as u16), 1, 1, &mut w);
    assert_eq!(w, (300u32).div_ceil(GD_BATCH as u32));
    // a step costs one walk here (the next folder with an image is near)
    w = 0;
    assert_eq!(tg_card(&root, Gd::Next, 299, 1, &mut w), Some(1));
    assert_eq!(w, 2, "300 has no image: one walk past 299, one from the start");
    w = 0;
    assert_eq!(tg_card(&root, Gd::Prev, 4, 1, &mut w), Some(2));
    assert_eq!(w, 1);
    assert_eq!(tg_card(&root, Gd::Prev, 1, 1, &mut w), Some(299));
}

#[test]
fn gd_near_keeps_the_nearest_in_step_order() {
    let mut b = GdNear::above(10);
    for n in [50u16, 11, 10, 9, 0, 10_000, 30, 11, 12] {
        b.offer(n, n as u32);
    }
    assert_eq!(b.items(), &[(11, 11), (12, 12), (30, 30), (50, 50)]);
    let mut b = GdNear::below(GD_DIR_MAX as u32 + 1);
    for n in 1..=100u16 {
        b.offer(n, 0);
    }
    let got: Vec<u16> = b.items().iter().map(|x| x.0).collect();
    assert_eq!(got, (85..=100).rev().collect::<Vec<u16>>());
    // a duplicate number keeps the first offered
    let mut b = GdNear::above(0);
    b.offer(1, 5);
    b.offer(1, 6);
    assert_eq!(b.items(), &[(1, 5)]);
}
