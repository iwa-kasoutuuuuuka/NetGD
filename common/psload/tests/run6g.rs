//! `psload::run6g`: E3's variant bits, the plan of a DMA CD_READ (the
//! run6f2 hardware CDB first), the data-phase guard, the refresh rules, the
//! chunks, the byte count, the sector pattern on all 16 lines, the aborts.

use psload::run6g::*;

fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
const D3: u32 = 3 << VAR_E2_DISC_SHIFT;
const D2: u32 = 2 << VAR_E2_DISC_SHIFT;
/// run6f2 (2026-11-29, variant 0x00301000, D3 GD-like): the BIOS's boot
/// read, FEATURES 0x01, byte count 408 left from the last GET_TOC.
const RUN6F2_CDB: [u8; 12] = [0x30, 0x24, 0x00, 0xb0, 0x5e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00];
const RUN6F2_VAR: u32 = 0x0030_1000;

fn g(d: &mut Drv, v: u32, ndone: u8, nserved: u8, feat: u8, bc: u16, p: [u8; 12]) -> GAct {
    plan_g(d, v, ndone, nserved, PACKET, feat, bc, &p, 1_000)
}

#[test]
fn variant_bits() {
    assert_eq!(VAR_KNOWN_G, VAR_KNOWN_E2 | 1 << 18 | 1 << 19);
    for v in [0, VAR_G_DMA_OFF, VAR_G_FAST, 6 << VAR_E2_STAGE_SHIFT, RUN6F2_VAR, RUN6F2_VAR | VAR_G_FAST] {
        assert!(variant_ok_g(v), "{v:#x}");
    }
    for v in [7 << VAR_E2_STAGE_SHIFT, 1 << 17, 1 << 23, 2 << 12, 5 << VAR_E2_DISC_SHIFT, u32::MAX] {
        assert!(!variant_ok_g(v), "{v:#x}");
    }
    // ps-run6e refuses what only ps-run6g knows; every E2 variant is a G one.
    for v in [VAR_G_DMA_OFF, VAR_G_FAST, 6 << VAR_E2_STAGE_SHIFT] {
        assert!(!variant_ok_e2(v), "{v:#x}");
    }
    for v in [0u32, 1, 3 << 4, 5 << 8, 1 << 12, 1 << 14, 1 << 15, 1 << 16, D2, D3, 7 << 20] {
        assert!(variant_ok_e2(v) && variant_ok_g(v), "{v:#x}");
    }
    assert!(dma_on(0) && !dma_on(VAR_G_DMA_OFF) && !fast_wanted(0) && fast_wanted(VAR_G_FAST));
}

#[test]
fn run6f2_boot_read_is_served_by_dma() {
    let mut d = drv_new(RUN6F2_VAR);
    assert_eq!(disc(&d).d, 3);
    assert_eq!(g(&mut d, RUN6F2_VAR, 0, 0, 0x01, 408, RUN6F2_CDB), GAct::Dma { fad: 45150, cnt: 7 });
    // The fall-back bit: E2's answer (stop, or CHECK with bit 16).
    let mut d = drv_new(RUN6F2_VAR);
    assert_eq!(g(&mut d, RUN6F2_VAR | VAR_G_DMA_OFF, 0, 0, 1, 408, RUN6F2_CDB), GAct::E2(Act::Stop(WHY_DMA)));
    let v = RUN6F2_VAR | VAR_G_DMA_OFF | VAR_E2_DMA_CHECK;
    assert!(matches!(g(&mut d, v, 0, 0, 1, 408, RUN6F2_CDB), GAct::E2(Act::Done { st: ST_CHECK, .. })));
    // Without the DMA bit it is E2's PIO read, and E2's byte-count rule.
    let mut d = drv_new(RUN6F2_VAR);
    assert_eq!(g(&mut d, RUN6F2_VAR, 0, 0, 0, 408, RUN6F2_CDB), GAct::E2(Act::Stop(WHY_FORM)));
    assert_eq!(g(&mut d, RUN6F2_VAR, 0, 0, 0, 0, RUN6F2_CDB), GAct::E2(Act::Read { fad: 45150, cnt: 7 }));
}

#[test]
fn dma_plan_rules() {
    let mut d = drv_new(D3);
    // The second IP.BIN read (9 sectors), PVD, 16 sectors: DMA; 17: E2's stop.
    for (fad, cnt) in [(45157u32, 9u32), (45166, 1), (45150, 16)] {
        let p = pkt(&[0x30, 0x24, (fad >> 16) as u8, (fad >> 8) as u8, fad as u8, 0, 0, 0, 0, 0, cnt as u8]);
        assert_eq!(g(&mut d, D3, 0, 0, 1, 0, p), GAct::Dma { fad, cnt: cnt as u16 });
    }
    let p17 = pkt(&[0x30, 0x24, 0x00, 0xb0, 0x5e, 0, 0, 0, 0, 0, 17]);
    assert_eq!(g(&mut d, D3, 0, 0, 1, 0, p17), GAct::E2(Act::Stop(WHY_LONG)));
    // D2 (MIL-CD-like, Mode 2 Form 1 at 11850), the CD form of flycast's trace.
    let mut d2 = drv_new(D2);
    let p = pkt(&[0x30, 0x28, 0x00, 0x2E, 0x4A, 0, 0, 0, 0, 0, 7]);
    assert_eq!(g(&mut d2, D2, 0, 0, 1, 0, p), GAct::Dma { fad: 11850, cnt: 7 });
    // Type mismatch: E2's CHECK 5/64/00, no data phase.
    let pm = pkt(&[0x30, 0x28, 0x00, 0xb0, 0x5e, 0, 0, 0, 0, 0, 7]);
    assert!(matches!(g(&mut d, D3, 0, 0, 1, 0, pm), GAct::E2(Act::Done { st: ST_CHECK, .. })));
    assert_eq!(d.sense, [SENSE_ILLEGAL, ASC_BAD_MODE, 0]);
    // CD_READ2 by DMA is not served (E2's stop).
    let mut c2 = RUN6F2_CDB;
    c2[0] = 0x31;
    assert_eq!(g(&mut d, D3, 0, 0, 1, 0, c2), GAct::E2(Act::Stop(WHY_DMA)));
    // At most NDMA_MAX per run.
    assert_eq!(g(&mut d, D3, 3, NDMA_MAX, 1, 0, RUN6F2_CDB), GAct::E2(Act::Stop(WHY_DMA_MAX)));
    assert!(matches!(g(&mut d, D3, 3, NDMA_MAX - 1, 1, 0, RUN6F2_CDB), GAct::Dma { .. }));
    // Stop stages: 4 (at CD_READ) and 1 (before a data phase) stop it too;
    // 6 stops the command after a drained DMA read, any command.
    assert_eq!(g(&mut d, D3 | 4 << 8, 0, 0, 1, 0, RUN6F2_CDB), GAct::E2(Act::Stop(WHY_STAGE)));
    assert_eq!(g(&mut d, D3 | 1 << 8, 0, 0, 1, 0, RUN6F2_CDB), GAct::E2(Act::Stop(WHY_STAGE)));
    assert!(matches!(g(&mut d, D3 | 6 << 8, 0, 0, 1, 0, RUN6F2_CDB), GAct::Dma { .. }));
    assert_eq!(g(&mut d, D3 | 6 << 8, 1, 1, 0, 0, pkt(&[0])), GAct::E2(Act::Stop(WHY_STAGE)));
    // Every other command: E2's plan, unchanged.
    for p in [pkt(&[0]), pkt(&[0x11, 0, 0x12, 0, 8]), pkt(&[0x14, 1, 0, 1, 0x98]), pkt(&[0x71, 0x1F])] {
        let (mut a, mut b) = (drv_new(D3 | 1 << 12), drv_new(D3 | 1 << 12));
        assert_eq!(g(&mut a, D3 | 1 << 12, 0, 0, 0, 0x198, p), GAct::E2(plan(&mut b, D3 | 1 << 12, PACKET, 0, 0x198, &p, 1_000)));
        assert_eq!(a, b);
    }
}

#[test]
fn data_phase_guard() {
    assert!(!cmd_allowed_g(0xBA, false) && cmd_allowed_g(0xBA, true));
    for dp in [false, true] {
        for a in [0xB0u8, 0xB1, 0xBB, 0xBE, 0x40, 0xC0, 0xFF] {
            assert!(!cmd_allowed_g(a, dp), "{a:#x}");
            assert!(!access_ok_g(MODE_WRAP, ACC_CMD, a, dp), "{a:#x}");
        }
        for a in [0xB2u8, 0xB3, 0xB4, 0xB5, 0xB8, 0xB9, 0xBC, 0xBD] {
            assert!(cmd_allowed_g(a, dp), "{a:#x}");
        }
        // 0xBA is a wrapper command: never in core mode, never as a read.
        assert!(!access_ok_g(MODE_CORE, ACC_CMD, 0xBA, dp) && !access_ok_g(MODE_WRAP, ACC_WRD, 0xBA, dp));
        // Slot 19: off and PIO read always; DMA read only in the data
        // phase; DMA write (2), both, and other bits never.
        assert!(write_value_ok_g(SL_XFER, XFER_OFF, dp) && write_value_ok_g(SL_XFER, XFER_PIO_RD, dp));
        for v in [0x0F02u16, 0x0F03, 0x0001, 0x0F09, 0x1F01, 0x0F05] {
            assert!(!write_value_ok_g(SL_XFER, v, dp), "{v:#x}");
        }
        // The slots a run writes are E1's.
        for a in 0..=255u8 {
            assert_eq!(access_ok_g(MODE_CORE, ACC_CWR, a, dp), access_ok_e1(MODE_CORE, ACC_CWR, a), "{a}");
        }
    }
    assert!(access_ok_g(MODE_WRAP, ACC_CMD, 0xBA, true) && !access_ok_g(MODE_WRAP, ACC_CMD, 0xBA, false));
    assert!(!write_value_ok_g(SL_XFER, XFER_DMA_RD, false) && write_value_ok_g(SL_XFER, XFER_DMA_RD, true));
}

#[test]
fn refresh_rules() {
    let base = grp_want(STAGE_G);
    assert_eq!(base, 1 << 1 | 1 << 4 | 1 << 5);
    let g2 = 1 << 2;
    assert!(grp_ok_g(base | g2, true) && !grp_ok_g(base, true));
    // Outside: group 2 still expiring or gone, both fine; the others must be on.
    assert!(grp_ok_g(base, false) && grp_ok_g(base | g2, false) && !grp_ok_g(base & !(1 << 5), false));
    assert!(!grp_ok_g(base | 1 << 3, false) && !grp_ok_g(base | g2 | 1 << 6, true));
    assert_eq!((lv1_mask_g(true), lv1_mask_g(false)), (0x0001, 0x8003));
    // DMACK: anything in the phase; outside, the count as left and DMACKn high.
    assert!(dmack_ok_g(500, 0x0000, 0, true));
    assert!(dmack_ok_g(448, 0x8000, 448, false) && !dmack_ok_g(449, 0x8000, 448, false) && !dmack_ok_g(448, 0, 448, false));
    assert!(dmack_ok_g(0, 0x8000, 0, false) && !dmack_ok_g(1, 0x8000, 0, false));
    assert!(dmarq_bad_g(0x8002, false) && !dmarq_bad_g(0x8002, true) && !dmarq_bad_g(0x8001, false));
}

#[test]
fn chunks_and_byte_count() {
    for cnt in 1..=MAX_SECTORS {
        let nw = cnt * 1024;
        let (mut done, mut n) = (0u32, 0u32);
        while done < nw {
            let c = chunk_words(nw - done);
            assert!(c > 0 && c <= PREFILL_WORDS && c % BURST_WORDS == 0, "{cnt}: {c}");
            assert!(c < FIFO_WORDS);
            done += c;
            n += 1;
        }
        assert_eq!(done, nw);
        assert_eq!(n, if cnt <= 3 { 1 } else { (nw + PREFILL_WORDS - 1) / PREFILL_WORDS });
    }
    assert_eq!((chunk_words(7168), chunk_words(7168 - 4080)), (4080, 3088));
    assert_eq!(dma_bc(7 * 2048), 14336);
    assert_eq!((dma_bc(16 * 2048), dma_bc(32 * 2048)), (32768, 0xFFFE));
    assert_eq!(dma_bc(9 * 2048) & 1, 0);
}

#[test]
fn sector_pattern_moves_every_line() {
    for fad in [45150u32, 45156, 11850, 150] {
        let (mut ones, mut zeros) = (0u16, 0u16);
        for i in 0..1024 {
            let w = sector_word(fad, i);
            ones |= w;
            zeros |= !w;
        }
        assert_eq!((ones, zeros), (0xFFFF, 0xFFFF), "FAD {fad}");
    }
    // E2's pattern (no stock data): the tag first.
    assert_eq!(sector_word(45150, 0), u16::from_le_bytes([b'N', b'E']));
}

#[test]
fn aborts_and_records() {
    let e3 = [AB_E3_PUSH, AB_E3_START, AB_E3_STALL, AB_E3_LEVEL, AB_E3_DMARQ, AB_E3_HOST2, AB_E3_XFER];
    assert_eq!(e3, [63, 64, 65, 66, 67, 68, 69]);
    for a in [AB_E2_PUSH, AB_E2_DRAIN, AB_E2_OUT, AB_E2_TAB, AB_E2_SECNR, AB_E1, AB_CORE_RST, AB_DMACK, AB_REFRESH, AB_GUARD] {
        assert!(!e3.contains(&a), "{a}");
    }
    assert!(NQ == Q_NCHUNK + 1 && Q_K == 0 && ACT_DMA == 6 && WHY_DMA_MAX == 12);
    assert_eq!(STAGE_G, 4);
    assert_eq!(C_DMARQ_ON, 0xBA);
}
