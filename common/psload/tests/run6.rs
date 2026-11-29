//! `psload::run6`: the Run E whitelist (wrapper and core), the access guard
//! by bus mode, the refresh timetable, the STATUS / ack words with CMD_SEQ,
//! the write test and the small helpers.

use psload::run4 as r4;
use psload::run6::*;

#[test]
fn wrapper_whitelist_is_exactly_the_plan() {
    let want = |stage: u8| -> Vec<u8> {
        let mut v = vec![0xB2, 0xB3, 0xB4, 0xB5, 0xB8, 0xBC];
        if stage >= E0B {
            v.push(0xB9);
        }
        if stage >= E1 {
            v.push(0xBD);
        }
        v.sort();
        v
    };
    for stage in [E0A, E0B, E1] {
        let got: Vec<u8> = (0u8..=255).filter(|&a| cmd_allowed6(a, stage)).collect();
        assert_eq!(got, want(stage), "stage {stage}");
        for a in [0xB0, 0xB1, 0xBA, 0xBB, 0xBE, 0xBF, 0x40, 0x7F, 0x80, 0xAF, 0xC0, 0xFF] {
            assert!(!cmd_allowed6(a, stage), "{a:#x} never in Run E");
        }
    }
    // E0a: group 4 only.
    assert_eq!(GRP_CMDS, [0xBC]);
    assert_eq!(c_grp_on(GRP_DATA_LO), 0xBC);
    assert_eq!(grp_want(E0A), 0x0010);
    assert_eq!(grp_want(E0B), 0x0012);
    assert_eq!(grp_want(E1), 0x0032);
    assert_eq!(STAGE, E0A);
    // Run B's own list still has none of the Run E commands.
    for a in [0xB2, 0xB4, 0xB5, 0xB8, 0xBC] {
        assert!(!r4::cmd_allowed(a, false) && !r4::cmd_allowed(a, true));
    }
}

#[test]
fn core_whitelist() {
    let rd: Vec<u8> = (0u8..=255).filter(|&a| core_read_ok(a)).collect();
    let mut want: Vec<u8> = (0u8..32).filter(|&a| a != 9).collect();
    want.extend([0x80, 0x81, 0x82, 0x8C]);
    assert_eq!(rd, want);
    let wr = |stage: u8, epre: bool| -> Vec<u8> { (0u8..=255).filter(|&a| core_write_ok(a, stage, epre)).collect() };
    for stage in [E0A, E0B, E1] {
        assert_eq!(wr(stage, true), vec![0, 3, 4, 6], "E-pre: IRQn test, ERROR, write test, SECNR");
    }
    assert_eq!(wr(E0A, false), vec![0, 1, 6], "E0a: RESET_SEEN clear, end BSY, SECNR");
    assert_eq!(wr(E0B, false), vec![0, 1, 3, 5, 6, 13]);
    assert_eq!(wr(E1, false), vec![0, 1, 3, 5, 6, 9, 13, 19]);
    // E0a never raises INTRQ: no STATUS value with bit 8.
    for v in 0u16..=0xFFFF {
        assert_eq!(write_value_ok(SL_STATUS, v, E0A), v & 0x0100 == 0);
        assert!(write_value_ok(SL_STATUS, v, E0B));
    }
    assert!(write_value_ok(SL_STATUS, END_BSY, E0A));
    assert!(write_value_ok(SL_HW, 0x0100, E0A), "only slot 1 bit 8 is INTRQ");
    assert!(!write_value_ok(SL_STATUS, status_word(0x11, true, 0x8100), E0A));
    // Never dev1, never the CDDA push.
    for a in 0x80u8..=0xFF {
        assert!(!core_write_ok(a, E1, true));
    }
    assert!(!core_write_ok(31, E1, true));
}

#[test]
fn a_wrong_mode_never_passes_the_guard() {
    let kinds = [ACC_WRD, ACC_CMD, ACC_CRD, ACC_POP, ACC_CWR, ACC_CWR_EPRE];
    for stage in [E0A, E0B, E1] {
        for a in 0u8..=255 {
            for &k in &kinds {
                let w = access_ok(MODE_WRAP, k, a, stage);
                let c = access_ok(MODE_CORE, k, a, stage);
                assert!(!(w && c), "{a:#x} kind {k} allowed in both modes");
                if matches!(k, ACC_WRD | ACC_CMD) {
                    assert!(!c, "a wrapper access in core mode: {a:#x}");
                } else {
                    assert!(!w, "a core access in wrapper mode: {a:#x}");
                }
            }
            // A core register read never lands on a g1gate command in the
            // wrapper map by mode confusion: the guard refuses it there.
            if core_read_ok(a) {
                assert!(!access_ok(MODE_WRAP, ACC_CRD, a, stage));
            }
        }
        // The examples of the plan.
        assert!(!access_ok(MODE_WRAP, ACC_CRD, 0x89, stage));
        assert!(!access_ok(MODE_CORE, ACC_CMD, 0xB0, stage));
        assert!(!access_ok(MODE_CORE, ACC_CRD, 0xB0, stage));
        assert!(!access_ok(MODE_CORE, ACC_CRD, SL_FIFO, stage), "slot 9 only as the popping read");
        assert!(access_ok(MODE_CORE, ACC_POP, SL_FIFO, stage));
        assert!(!access_ok(MODE_CORE, ACC_POP, 8, stage));
        assert!(access_ok(MODE_WRAP, ACC_WRD, 0x3F, stage) && !access_ok(MODE_WRAP, ACC_WRD, 0x40, stage));
        assert!(!access_ok(9, ACC_WRD, 0, stage) && !access_ok(MODE_WRAP, 9, 0, stage));
    }
}

#[test]
fn refresh_timetable_keeps_the_limit() {
    assert!(refresh_due(500, 0) && !refresh_due(499, 0));
    assert!(!refresh_late(1500, 0) && refresh_late(1501, 0));
    assert!(refresh_due(10, u32::MAX - 489), "wraps");
    // Simulate the service loop: each pass takes 0.5 ms, some passes take
    // the longest step; a refresh happens whenever one is due. The gap
    // between refreshes never exceeds the limit, and the group (2.797 s)
    // never expires between two of them.
    let mut now = 0u32;
    let mut last = 0u32;
    let mut worst = 0u32;
    for pass in 0..40_000u32 {
        now += 1; // 0.5 ms, counted in half ms below
        let step = if pass % 997 == 0 { MAX_STEP_MS * 2 } else { 0 };
        now += step;
        let ms = now / 2;
        if refresh_due(ms, last) {
            assert!(!refresh_late(ms, last), "late at {ms} (last {last})");
            worst = worst.max(ms - last);
            last = ms;
        }
    }
    assert!(worst <= REFRESH_MS + MAX_STEP_MS && worst < REFRESH_MAX_MS && worst < r4::E_LONG_MS);
    assert!(REFRESH_MS * 5 <= r4::E_LONG_MS);
}

#[test]
fn status_and_ack_words_carry_cmd_seq() {
    // Slot 0 read 0x8502: ACK_BY_SEQ, CMD_SEQ 5, COMMAND_PEND.
    let hw = 0x8502u16;
    let tok = hw & HW_TOKEN;
    assert_eq!(cmd_seq(hw), 5);
    // CHECK CONDITION (0x11) with INTRQ for command 5: bit 15, 5 << 9, bit 8.
    assert_eq!(status_word(0x11, true, tok), 0x8000 | 5 << 9 | 0x100 | 0x11);
    assert_eq!(status_word(0x50, false, tok), 0x8000 | 5 << 9 | 0x50);
    // Only the low six bits of CMD_SEQ go into 14..9.
    assert_eq!(status_word(0, false, 0x8000 | 0x45 << 8), 0x8000 | 0x05 << 9);
    // An old bitstream (token 0): the plain form.
    assert_eq!(status_word(0x51, true, 0), 0x0151);
    assert_eq!(ack_word(tok), 0x8500);
    assert_eq!(ack_word(hw) & HW_CMD_PEND, 0);
    assert_eq!(clear_reset_seen_word(0x8506 | HW_IN_RESET), 0x8506);
    assert_eq!(clear_reset_seen_word(0x8504), 0x8504);
    assert_eq!(IRQ_TEST_ON & HW_ACK_BY_SEQ, 0, "the IRQn test uses the plain form");
    assert_eq!(END_BSY, 0x0080);
}

#[test]
fn write_test_and_data_mask() {
    assert_eq!(WTEST.len(), 35);
    assert_eq!((WTEST[0], WTEST[1], WTEST[34]), (0, 0xFFFF, 0));
    for k in 0..16 {
        assert_eq!(WTEST[2 + k], 1 << k);
        assert_eq!(WTEST[18 + k], !(1u16 << k));
    }
    // Every D line both 0 and 1 in the test.
    for b in 0..16 {
        assert!(WTEST.iter().any(|w| w >> b & 1 == 0) && WTEST.iter().any(|w| w >> b & 1 == 1));
    }
    assert_eq!(data_low_mask(0xFFFF), 0);
    assert_eq!(data_low_mask(0), DATA_MASK[1]);
    for k in 0..16 {
        assert_eq!(data_low_mask(!(1u16 << k)), 1 << (DATA_PINS[k] % 32));
        // data_of reads back what the mask leaves high.
        let pdsr = !data_low_mask(1 << k);
        assert_eq!(data_of(pdsr), 1 << k);
    }
    assert_eq!(SECNR_WORD, 0x1407);
}

#[test]
fn helpers() {
    assert!(alt_agree(30, 28) && alt_agree(28, 30) && !alt_agree(30, 27) && alt_agree(0, 0));
    assert!(pop_ok(6, 6, 6) && pop_ok(6, 7, 1) == false);
    assert!(!pop_ok(5, 6, 6) && pop_ok(5, 6, 5) && !pop_ok(0, 0, 0));
    // The idle bus from g1gate's words: 0x19 bits 15..11 high, RSTn high.
    assert_eq!(bus_from_g1(0xF800 | 0x06FC, 0x8000), BUS_IDLE);
    // An AltStatus read in progress: CSn1 low, RDn low.
    assert_eq!(bus_from_g1(0xC800 | 0x0600, 0x8000), 0x01 | 0x02 | 0x08);
    assert!(dmackn_high(0xFEFC) && !dmackn_high(0x7EFC));
    assert_eq!(NREF_W, 16);
    assert_eq!(health6(ST_RUN, ST_RUN), None);
    assert_eq!(health6(ST_RUN | ST_FAULT, ST_RUN), Some(AB_FAULT6));
    assert_eq!(health6(ST_RUN & !ST_RSTN, ST_RUN), Some(AB_RSTFALL));
    assert_eq!(health6(ST_RUN | ST_RST_FELL, ST_RUN), Some(AB_RSTFALL));
    assert_eq!(health6(ST_HELD, ST_RUN), Some(AB_WSTATE));
    assert_eq!(health6(ST_RUN | ST_MDROP, ST_RUN), Some(AB_WSTATE));
    assert_eq!(health6(ST_RUN | ST_ARMED, ST_RUN), Some(AB_WSTATE));
    assert_eq!(FIN6.len(), 34);
    assert_eq!((FIN6[0], FIN6[24], FIN6[25], FIN6[32], FIN6[33]), (0x02, 0x1A, 0x20, 0x27, 0x00));
    assert!(FIN6.iter().all(|&a| a < 0x40));
    let codes = [
        AB_INTRQ, AB_WSTATE, AB_FAULT6, AB_RSTFALL, AB_DMACK, AB_REFRESH, AB_WPATH, AB_WTEST, AB_IRQ, AB_CORE,
        AB_INTRQ_LONG, AB_PKT, AB_DEV1, AB_MODE, AB_SECNR, AB_GUARD, AB_ALTCNT, AB_CORE_RST,
    ];
    assert_eq!(codes, [31, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56]);
}

#[test]
fn run6d_tables() {
    assert_eq!(NDW, 86);
    assert_eq!(dword(0), (0, 0));
    assert_eq!(dword(7), (0, 0x0020));
    assert_eq!(dword(NWT + 7), (1, 0x0020));
    assert_eq!(dword(2 * NWT), (2, 0x0010));
    assert_eq!(dword(2 * NWT + 1), (2, 0x0020));
    assert_eq!(dword(NDW - 1), (2, 0x0020));
    // Every word written is one ps-run6 may write to slot 4 in E-pre.
    for k in 0..NDW {
        let (_, v) = dword(k);
        assert!(write_value_ok(SL_CMD, v, STAGE));
    }
    assert!(core_write_ok(SL_CMD, STAGE, true) && core_read_ok(SL_FREE) && core_read_ok(SL_CMD));
    assert_eq!(DSETTLE_US[0], WR_SETTLE_US);
    assert_eq!(DNWE_US[2], NWE_LOW_US);
    assert_eq!(DR_FR1 + 1, DREC_W);
    // ps-run6d's E-pre writes (slots 0, 3, 4, 6) pass as ACC_CWR_EPRE; slot 3
    // (ERROR) does NOT pass as ACC_CWR in E0a (ps-run6's `epre` writes it so:
    // it would stop with ab 54 after a passed write test).
    for a in [SL_HW, SL_ERROR, SL_CMD, SL_SECNR] {
        assert!(access_ok(MODE_CORE, ACC_CWR_EPRE, a, STAGE));
    }
    assert!(!access_ok(MODE_CORE, ACC_CWR, SL_ERROR, STAGE));
}

#[test]
fn every_epre_write_passes_the_guard() {
    for &(a, v) in EPRE_WRITES.iter() {
        assert!(access_ok(MODE_CORE, ACC_CWR_EPRE, a, STAGE), "slot {a}");
        assert!(write_value_ok(a, v, STAGE), "slot {a} {v:#06x}");
        // Never in wrapper mode.
        assert!(!access_ok(MODE_WRAP, ACC_CWR_EPRE, a, STAGE));
    }
    assert_eq!(EPRE_WRITES[NWT + 3], (SL_ERROR, 0));
    for &a in EV_SLOTS.iter() {
        assert!(access_ok(MODE_CORE, ACC_CRD, a, STAGE));
    }
    assert!(access_ok(MODE_CORE, ACC_CRD, SL_FREE, STAGE));
    assert_eq!(EV_W, 7);
}

#[test]
fn e0a_secnr_check_reads_are_core_reads() {
    for a in [SL_SECNR, SL_HW, SL_LBAH, SL_FREE] {
        assert!(access_ok(MODE_CORE, ACC_CRD, a, STAGE) && !access_ok(MODE_WRAP, ACC_CRD, a, STAGE));
    }
    assert_eq!(SECNR_WORD & 0xFF, DRIVE_NODISC as u16);
    assert_eq!(AB_CORE_RST, 56);
}

#[test]
fn e0b_answer_words_and_guards() {
    // The CHECK STATUS word carries INTRQ and the number (`status_word`).
    assert_eq!(check_word(0x8100), 0x8000 | 0x0200 | 0x0100 | 0x11);
    assert_eq!(check_word(0x8500) & 0x7E00, 5 << 9);
    assert_eq!(ack_word(0x8500), 0x8500);
    // Every E0b write passes the guard in core mode only, with E0b's stage.
    for (a, v) in [(SL_IRR, IRR_CHECK), (SL_ERROR, ERR_NOT_READY), (SL_STATUS, check_word(0x8100)),
                   (SL_HW, ack_word(0x8100)), (SL_INTRQ, 0), (SL_STATUS, END_BSY)] {
        assert!(access_ok(MODE_CORE, ACC_CWR, a, STAGE_B) && write_value_ok(a, v, STAGE_B), "slot {a}");
        assert!(!access_ok(MODE_WRAP, ACC_CWR, a, STAGE_B));
    }
    // E0a's build still refuses them (slot 3 / 5 / 13, STATUS with INTRQ).
    assert!(!access_ok(MODE_CORE, ACC_CWR, SL_IRR, E0A) && !access_ok(MODE_CORE, ACC_CWR, SL_INTRQ, E0A));
    assert!(!write_value_ok(SL_STATUS, check_word(0x8100), E0A));
    for &c in GRP_CMDS_B.iter() {
        assert!(access_ok(MODE_WRAP, ACC_CMD, c, STAGE_B) && !access_ok(MODE_CORE, ACC_CMD, c, STAGE_B));
    }
    assert!(!access_ok(MODE_WRAP, ACC_CMD, 0xB9, E0A));
    assert!(pkt_no_data(0x00) && !pkt_no_data(0x13) && !pkt_no_data(0x10) && !pkt_no_data(0x30));
    assert!(NPKT_B == 8 && BSTOP_DATA == 3);
}

#[test]
fn retry_and_e0b_retry_writes_pass_the_guard() {
    assert!(access_ok(MODE_CORE, ACC_CWR_EPRE, SL_CMD, STAGE) && access_ok(MODE_CORE, ACC_CWR_EPRE, SL_CMD, STAGE_B));
    assert!(access_ok(MODE_CORE, ACC_CWR, SL_INTRQ, STAGE_B) && write_value_ok(SL_INTRQ, 1, STAGE_B));
    for a in [SL_IRR, SL_ERROR, SL_STATUS, SL_HW, SL_INTRQ, SL_CMD, SL_FREE] {
        assert!(access_ok(MODE_CORE, ACC_CRD, a, STAGE_B));
    }
    assert_eq!(EV_SLOTS[1], SL_STATUS);
    assert_eq!((RT_SETTLE_US, RT_NWE_US, RT_W), (100, 10, 11));
}

#[test]
fn run6b2_long_write_timing() {
    // The long timing is run6d pass 1 (35 / 35); ps-run6d keeps Run E timing.
    assert_eq!((WR_SETTLE2_US, NWE2_US), (DSETTLE_US[1], DNWE_US[1]));
    assert_eq!((WR_SETTLE_US, NWE_LOW_US), (10, 2));
    assert_eq!(BRT_ST_NOIRQ, 32);
    // E0b: the ack goes first, numbered (bit 15 set, bit 1 clear).
    assert_eq!(ack_word(0x8300) & 0x8002, 0x8000);
    // The STATUS retry without INTRQ keeps the number.
    assert_eq!(status_word(ST_CHECK, false, 0x8300), check_word(0x8300) & !0x0100);
}

#[test]
fn e1_tables_and_guard() {
    assert_eq!(SENSE_NODISC, [0xF0, 0, 0x02, 0, 0, 0, 0, 0, 0x3A, 0]);
    assert_eq!(sense_word(&SENSE_NODISC, 10, 0), 0x00F0);
    assert_eq!(sense_word(&SENSE_NODISC, 10, 1), 0x0002);
    assert_eq!(sense_word(&SENSE_NODISC, 10, 4), 0x003A);
    assert_eq!(sense_word(&SENSE_NODISC, 9, 4), 0x003A);
    assert_eq!(sense_word(&SENSE_NODISC, 3, 1), 0x0002);
    for (a, v) in [(SL_FIFO, 0x00F0), (SL_SECNR, 0x0A07), (SL_LBAH, 0x0000), (SL_IRR, IRR_DATA_IN),
                   (SL_STATUS, status_word(ST_DATA_IN, true, 0x8200)), (SL_ERROR, 0), (SL_INTRQ, 0)] {
        assert!(access_ok_e1(MODE_CORE, ACC_CWR, a) && write_value_ok(a, v, STAGE_C), "slot {a}");
        assert!(!access_ok_e1(MODE_WRAP, ACC_CWR, a));
    }
    // Slot 7 and 9 are not E0b writes.
    assert!(!access_ok(MODE_CORE, ACC_CWR, SL_LBAH, STAGE_B) && !access_ok(MODE_CORE, ACC_CWR, SL_FIFO, STAGE_B));
    for &c in GRP_CMDS_C.iter() {
        assert!(access_ok_e1(MODE_WRAP, ACC_CMD, c));
    }
    assert!(access_ok_e1(MODE_CORE, ACC_CRD, SL_RLVL) && access_ok_e1(MODE_CORE, ACC_CRD, SL_HOSTRD_PREV));
    assert_eq!(AB_E1, 57);
}

#[test]
fn variant_word() {
    assert_eq!(VARIANT_ADDR, 0x400E_1298, "GPBR2 (GPBR3 is the arm word, GPBR0/1 the resident's)");
    assert!(variant_ok(0) && variant_ok(1));
    for v in [2u32, 3, 4, 0x10, 0x8000_0000, 0x4F47_4650, u32::MAX] {
        assert!(!variant_ok(v), "{v:#x}");
    }
    assert_eq!(obs_ms(0), OBS_MS);
    assert_eq!((obs_ms(0), obs_ms(1)), (11_500, 2_000));
    for v in 0..4 {
        assert!(obs_ms(v) < E0A_MS, "the cap stays E0A_MS");
    }
}
