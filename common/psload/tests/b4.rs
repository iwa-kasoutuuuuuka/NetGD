//! `psload::b4`: the pinned image (v55q since b6v4, v55r since b6v7), the SMC registers, the backup
//! register words, the escapes, g1gate_p's health rule, the counters.
//! (`load_keep` against `load_measure`: `tests/sweep10.rs`.)

use psload::b4::*;
use psload::{b1, run4, run6, run6h};

/// The pinned image, when the build's output is on this machine (never in the
/// repository): length, POSIX cksum, CRC-32, sha256 is not recomputed here
/// (no hash crate), the header bit count and the 0xFF tail.
#[test]
fn image_file_matches_when_present() {
    // b6v7: v55r, the local build kept at out/v55r/NETGD.BIT of this tree.
    let path = std::env::var("NETGD_V55R_RBF").unwrap_or_else(|_| "../../out/v55r/NETGD.BIT".into());
    let Ok(d) = std::fs::read(&path) else {
        eprintln!("skip: {path} not here");
        return;
    };
    assert_eq!(d.len(), IMAGE.len);
    assert_eq!(b1::crc32(&d), IMAGE_CRC32);
    let mut ck = psload::guarded::Cksum::new();
    for &b in &d {
        ck.update(b);
    }
    assert_eq!(ck.finish(), IMAGE.cksum);
    assert_eq!(SECTORS, d.chunks(512).count());
    assert_eq!(u32::from_le_bytes([d[0x15], d[0x16], d[0x17], d[0x18]]), IMAGE.hdr_bits);
    let mut ff = d.len();
    while ff > 0 && d[ff - 1] == 0xFF {
        ff -= 1;
    }
    assert_eq!(ff, IMAGE.ff_tail);
}

#[test]
fn image_is_not_v55s() {
    assert_ne!(IMAGE.len, run4::V55S.len);
    assert_ne!(IMAGE.cksum, run4::V55S.cksum);
    assert_ne!(IMAGE_CRC32, b1::IMAGE_CRC32);
    assert!(IMAGE.sha256.starts_with("e44dc0bb"));
}

/// b6v7: v55r, not v55q (b6v4..b6v6's image, the fallback pair with b6v6).
#[test]
fn image_is_not_v55q() {
    assert_ne!(IMAGE.len, 82_944);
    assert_ne!(IMAGE.cksum, 1_706_807_244);
    assert_ne!(IMAGE_CRC32, 0xFF75_FF24);
    assert!(!IMAGE.sha256.starts_with("dc17807b"));
    assert_eq!(IMAGE.done_clk + 17, IMAGE.hdr_bits);
    assert_eq!(IMAGE.hdr_bits as usize, IMAGE.len * 8);
}

#[test]
fn smc_registers() {
    // SETUP: NWE 5:0, NCS_WR 13:8, NRD 21:16, NCS_RD 29:24.
    assert_eq!(SMC_P.setup, 0x0202_0202);
    // PULSE: NWE 6:0, NCS_WR 14:8, NRD 22:16, NCS_RD 30:24.
    assert_eq!(SMC_P.pulse, 0x1010_0808);
    // CYCLE: NWE 8:0, NRD 24:16.
    assert_eq!(SMC_P.cycle, 0x0018_0010);
    assert_eq!(SMC_P.mode, 1 | 2 | 1 << 12 | 2 << 16);
    // T2 is B1's.
    let t = &b1::SMC[2];
    assert_eq!(SMC_T2.setup, b1::setup_reg(t));
    assert_eq!(SMC_T2.pulse, b1::pulse_reg(t));
    assert_eq!(SMC_T2.cycle, b1::cycle_reg(t));
    assert_eq!(SMC_T2.mode, b1::mode_reg(t));
    // The bounds of tb_v55p: the README's failing examples fail.
    assert!(p_timing_ok(1, 5, 10, 2, 12, 18));
    assert!(!p_timing_ok(1, 4, 10, 2, 12, 18)); // write pulse 4
    assert!(!p_timing_ok(1, 8, 12, 2, 12, 18)); // write gap 4
    assert!(!p_timing_ok(2, 5, 10, 2, 12, 18)); // D held 8
    assert!(!p_timing_ok(1, 5, 10, 1, 11, 17)); // read pulse 11
    assert!(!p_timing_ok(1, 5, 10, 1, 13, 17)); // read gap 4
    // The old main-firmware values fail (README: push lost, reads garbled).
    assert!(!p_timing_ok(1, 8, 12, 1, 8, 12));
}

#[test]
fn markers_are_ascii() {
    assert_eq!(&MARK_RUN.to_le_bytes(), b"B4RN");
    assert_eq!(&MARK_FAULT.to_le_bytes(), b"B4FL");
    assert_eq!(&MARK_STOP.to_le_bytes(), b"B4SP");
    // Not the harness's arm words (GPBR3).
    for m in [MARK_RUN, MARK_FAULT, MARK_STOP] {
        assert_ne!(m, psload::guarded::ARM_MAGIC);
        assert_ne!(m, psload::guarded::RAN_MAGIC);
    }
}

#[test]
fn host_override() {
    // Power-on (0) and garbage: the build's default.
    for w in [0u32, 0xFFFF_FFFF, 0x0000_000C, 0xB5_00_00_0C, psload::guarded::ARM_MAGIC] {
        let c = cfg(w, 12);
        assert_eq!(c, Cfg { host: false, dir: 12, t2: false, nop_abrt: false }, "0x{w:08x}");
    }
    assert_eq!(cfg(0, 1).dir, 1);
    // A bad default falls back to 01.
    assert_eq!(cfg(0, 0).dir, 1);
    assert_eq!(cfg(0, 10_000).dir, 1);
    // B7 §2.5: three and four digits.
    assert_eq!(cfg(0, 100).dir, 100);
    assert_eq!(cfg(0, 9999).dir, 9999);
    // The folder.
    assert_eq!(cfg(HOST_MAGIC | 12, 1), Cfg { host: true, dir: 12, t2: false, nop_abrt: false });
    assert_eq!(cfg(HOST_MAGIC | 2, 12).dir, 2);
    // 0 = the default; B7 §2.5: 100..127 are folders too (b7v6 ignored the
    // word).
    assert_eq!(cfg(HOST_MAGIC, 7), Cfg { host: true, dir: 7, t2: false, nop_abrt: false });
    assert_eq!(cfg(HOST_MAGIC | 100, 7), Cfg { host: true, dir: 100, t2: false, nop_abrt: false });
    assert_eq!(cfg(HOST_MAGIC | 127, 7).dir, 127);
    // Options.
    let c = cfg(HOST_MAGIC | HOST_T2 | HOST_NOP_ABRT | 3, 1);
    assert!(c.host && c.t2 && c.nop_abrt && c.dir == 3);
    // An unknown bit: ignored as a whole.
    assert!(!cfg(HOST_MAGIC | 1 << 12 | 3, 1).host);
    // The plan's variant.
    assert_eq!(plan_var(&cfg(0, 1)), 0);
    assert_eq!(plan_var(&c), run6h::VH_NOP_ABRT);
    assert!(run6h::variant_ok_h(plan_var(&c)));
}

#[test]
fn escapes_at_boot() {
    assert_eq!(escape_at_boot(0, false), ESC_NONE);
    assert_eq!(escape_at_boot(MARK_STOP, false), ESC_NONE);
    assert_eq!(escape_at_boot(0x1234_5678, false), ESC_NONE);
    assert_eq!(escape_at_boot(MARK_RUN, false), ESC_MARK_RUN);
    assert_eq!(escape_at_boot(MARK_FAULT, false), ESC_MARK_FAULT);
    // The marker wins over the button (both escape anyway).
    assert_eq!(escape_at_boot(MARK_RUN, true), ESC_MARK_RUN);
    assert_eq!(escape_at_boot(0, true), ESC_BUTTON);
    assert!(button_held(BTN_SAMPLES));
    assert!(!button_held(BTN_SAMPLES - 1));
    // Every escape code is distinct and non-zero.
    let all = [
        ESC_MARK_RUN, ESC_MARK_FAULT, ESC_BUTTON, ESC_SD, ESC_FAT, ESC_BIT, ESC_PS, ESC_DIR, ESC_GDI, ESC_TRK, ESC_UP,
    ];
    for (i, a) in all.iter().enumerate() {
        assert_ne!(*a, ESC_NONE);
        for b in &all[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn health_rule() {
    use run4::{ST_ALIVE, ST_ARMED, ST_CORE_RUN, ST_FAULT, ST_HELD, ST_MASTER, ST_MDROP, ST_RSTN, ST_RST_FELL, ST_WRAP};
    let run = ST_HELD | ST_CORE_RUN;
    assert_eq!(health_p(run), None);
    // DC_RSTn low / fell: fine.
    assert_eq!(health_p(run & !ST_RSTN), None);
    assert_eq!(health_p(run | ST_RST_FELL), None);
    assert_eq!(health_p(run | ST_FAULT), Some(AB_FAULT));
    assert_eq!(health_p(run & !ST_MASTER), Some(AB_MASTER));
    assert_eq!(health_p(run | ST_MDROP), Some(AB_MASTER));
    assert_eq!(health_p(run & !ST_ALIVE), Some(AB_H16));
    assert_eq!(health_p(run & !ST_CORE_RUN), Some(AB_CORE_RUN));
    assert_eq!(health_p(run & !ST_WRAP), Some(AB_MODE));
    // g1gate_p's engine bits read 0; if they did not, still healthy.
    assert_eq!(health_p(run | ST_ARMED), None);
}

#[test]
fn groups() {
    assert!(grp_ok_p(GRP_BASE, false));
    assert!(grp_ok_p(GRP_BASE | 0x8000, false));
    assert!(!grp_ok_p(GRP_BASE | GRP_DMARQ, false));
    assert!(grp_ok_p(GRP_BASE | GRP_DMARQ, true));
    assert!(!grp_ok_p(GRP_BASE, true));
    // Never IORDY (3) or audio (6).
    assert_eq!(GRP_BASE & (1 << 3 | 1 << 6), 0);
    assert_eq!(GRP_BASE, psload::run6::grp_want(psload::run6::E1));
}

#[test]
fn counter_layout() {
    let c = [
        C_NCMD, C_NREAD, C_NREAD_OK, C_NSEC, C_NHOST, C_NNOP, C_NDEVRST, C_NSRST, C_NRSTN, C_NSDERR, C_NPUSHBAD,
        C_NCHECK, C_NPIO, C_NEF, C_NTOC, C_NINTRQ_LATE, C_NDROP, C_NDEV1, C_NHEALTH, C_NSECNR, C_NDMACK, C_NSTOP,
        C_T_MS,
    ];
    assert_eq!(c.len(), NC);
    for (i, &k) in c.iter().enumerate() {
        assert_eq!(k, i);
    }
}

#[test]
fn prev_record() {
    let junk = [0xA5A5_A5A5u32; P_NW];
    assert_eq!(prev_check(&junk), (false, false));
    let mut w = prev_new(&junk, 0x0000_0400, MARK_RUN, 0);
    assert_eq!(prev_check(&w), (true, true));
    assert_eq!(w[P_BOOT], 1);
    assert_eq!(w[P_PHASE], PH_BOOT);
    prev_phase(&mut w, PH_UP, PF_TOC);
    prev_phase(&mut w, PH_CARD, PF_IP);
    assert_eq!(w[P_PHASE], PH_UP | PF_TOC | PF_IP);
    // Unsealed: the CRC no longer holds.
    assert_eq!(prev_check(&w), (true, false));
    prev_seal(&mut w);
    assert_eq!(prev_check(&w), (true, true));
    prev_end(&mut w, END_STOP, 0, 13, 8);
    prev_end(&mut w, END_ESC, 4, 0, 0);
    assert_eq!(w[P_END], 13 << 8 | 8 << 16 | END_STOP << 24);
    prev_seal(&mut w);
    let w2 = prev_new(&w, 0, 0, 0);
    assert_eq!(w2[P_BOOT], 2);
    assert_eq!(w2[P_END], 0);
    // A torn record restarts the count.
    let mut t = w2;
    t[P_NCMD] = 5;
    assert_eq!(prev_new(&t, 0, 0, 0)[P_BOOT], 1);
    // The same CRC as zlib (psmodel.py --b4-prev, tests/test_psmodel.py B4Prev).
    assert_eq!(prev_new(&junk, 0x0000_0400, MARK_RUN, 0)[P_CRC], 0x4F39_536B);
    assert_eq!((PREV_ADDR, PREV_RUN_ADDR), (0x2008_3F00, 0x2008_3F80));
    // The last run is kept only past the card mount.
    assert!(!prev_keep(&w2));
    let mut r = w2;
    prev_phase(&mut r, PH_CARD, 0);
    assert!(!prev_keep(&r));
    prev_seal(&mut r);
    assert!(prev_keep(&r));
    assert_eq!(PREV_MAGIC, 0x5650_3442);
}

#[test]
fn big_read() {
    let boot = 45_150;
    assert!(!is_big_read(boot, boot, 7));
    assert!(!is_big_read(boot, boot + 7, 9));
    assert!(!is_big_read(boot, boot + 16, 1));
    assert!(is_big_read(boot, 500_000, 207));
    assert!(is_big_read(11_852, 0x04F9B4, 1990));
    assert!(is_ip_read(boot, boot + 15) && !is_ip_read(boot, boot + 16));
}

// ---- b4v4 --------------------------------------------------------------------------------------------

#[test]
fn button_debounce_either_polarity() {
    // Idle high (v5.5's pull-down button): 5 lows 10 ms apart.
    let mut b = Btn::new(0);
    assert!(b.idle_high);
    let mut t = 100;
    for k in 0..BTN_SAMPLES {
        assert_eq!(b.poll(t, false), k + 1 == BTN_SAMPLES, "k {k}");
        // Looks closer than the gap do not count.
        assert!(!b.poll(t + 1, false) || k + 1 == BTN_SAMPLES);
        t += BTN_GAP_MS;
    }
    // A bounce resets the run.
    let mut b = Btn::new(0);
    assert!(!b.poll(100, false) && !b.poll(110, false) && !b.poll(120, true));
    for k in 0..BTN_SAMPLES {
        assert_eq!(b.poll(130 + k * 10, false), k + 1 == BTN_SAMPLES);
    }
    // Idle low at boot (4 lows of 5 is no escape): pressed = high.
    let mut b = Btn::new(4);
    assert!(!b.idle_high);
    assert!(!(0..BTN_SAMPLES).any(|k| b.poll(100 + k * 10, false)));
    assert!((0..BTN_SAMPLES).map(|k| b.poll(200 + k * 10, true)).last().unwrap());
    // Idle ms wrap.
    let mut b = Btn::new(0);
    b.t_last = u32::MAX - 5;
    assert!(!b.poll(u32::MAX - 2, false) && b.run == 0);
    assert!(!b.poll(6, false) && b.run == 1);
}

#[test]
fn autoq() {
    assert!(!autoq_due(100_000, 0, 0));
    assert!(!autoq_due(19_999, 0, 20));
    assert!(autoq_due(20_000, 0, 20));
    assert!(autoq_due(5, u32::MAX - 19_994, 20));
    assert_eq!((AB_QUIESCE, AB_AUTOQ), (17, 18));
    assert!(AB_QUIESCE > AB_PIO);
}

#[test]
fn flash_record() {
    assert_eq!(FLASH_PAGE_NO, 511);
    assert_eq!(eefc_fcr(511, EEFC_EWP), 0x5A01_FF03);
    assert!(fr_page_free(0x0008_0000 + 54 * 1024) && fr_page_free(FLASH_REC_ADDR) && !fr_page_free(FLASH_REC_ADDR + 4));
    let blank = [0xFFFF_FFFFu32; FR_NW];
    assert_eq!(fr_check(&blank), None);
    let rec = prev_new(&[0; P_NW], 0x0300, MARK_RUN, 0);
    let w = fr_build(&blank, &rec, &[(FR_WHY, FW_QUIESCE | (AB_QUIESCE as u32) << 16 | 1 << 24), (FR_T, 1234), (FR_CRC, 7), (FR_SEQ, 99)]);
    assert_eq!(fr_check(&w), Some(1));
    assert_eq!(&w[..P_NW], &rec[..]);
    assert_eq!(prev_check(&rec), (true, true));
    assert_eq!((w[FR_WHY] & 0xFF, w[FR_T], w[FR_C1_A0]), (FW_QUIESCE, 1234, 0xFFFF_FFFF));
    let w2 = fr_build(&w, &rec, &[]);
    assert_eq!(fr_check(&w2), Some(2));
    let mut bad = w2;
    bad[FR_T] ^= 1;
    assert_eq!(fr_check(&bad), None);
    assert_eq!(fr_check(&fr_build(&bad, &rec, &[])), Some(1));
    // The trailer fits after the record, before the CRC; psmodel's
    // decode_b4_flash reads these indices.
    assert!(P_NW == FR_MAGIC && FR_GPBR4 < FR_CRC);
    assert_eq!(
        (FR_MAGIC, FR_VER, FR_SEQ, FR_WHY, FR_T, FR_C1_A0, FR_C1_B0, FR_C1_A1, FR_C1_B1, FR_BTN, FR_GPBR4, FR_CRC),
        (32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 63)
    );
}

/// b6v3: the progress word, the pad summary, the new record reasons
/// (psmodel's PG_B4 / FW_B4 / decode_b4_prog read these values).
#[test]
fn b6v3_progress() {
    assert_eq!(P_PROG, 30);
    let mut w = prev_new(&[0; P_NW], 0, 0, 0);
    assert_eq!(w[P_PROG], 0);
    prev_prog(&mut w, PG_GRP, PGF_AUDIO_EARLY);
    prev_prog(&mut w, PG_BOOT, PGF_AUDIO_EARLY);
    assert_eq!(w[P_PROG], PG_GRP | PGF_AUDIO_EARLY);
    // CDCLK / SCK / LRCK move, SDAT low, EMPH low: a healthy idle check.
    prev_pads(&mut w, [30, 33, 0, 32, 0], 64);
    assert_eq!(w[P_PROG] >> 16, 0x8000 | 0b01011);
    prev_prog(&mut w, PG_PADS, PGF_AUDIO_EARLY);
    assert_eq!(w[P_PROG], (0x800B << 16) | PGF_AUDIO_EARLY | PG_PADS);
    // b6v4: the format step (+ 1) in bits 15:9; the other fields stay.
    prev_fmt(&mut w, 0 + 1);
    assert_eq!(w[P_PROG], (0x800B << 16) | 1 << 9 | PGF_AUDIO_EARLY | PG_PADS);
    prev_fmt(&mut w, 83 + 1);
    prev_prog(&mut w, PG_SERVE, PGF_AUDIO_EARLY);
    prev_pads(&mut w, [30, 33, 20, 32, 0], 64);
    assert_eq!(w[P_PROG], (0x800F << 16) | 84 << 9 | PGF_AUDIO_EARLY | PG_SERVE);
    prev_fmt(&mut w, PROG_FMT_PIN);
    assert_eq!(w[P_PROG] & PROG_FMT_MASK, 127 << 9);
    prev_fmt(&mut w, 1);
    // Nothing moves, EMPH stuck high.
    assert_eq!(pg_pads([0, 0, 0, 0, 64], 64), 0x8000 | 1 << 9);
    assert_eq!(
        [PG_BOOT, PG_CARD, PG_PS, PG_BUS, PG_WRAP, PG_CORE, PG_R14, PG_GRP, PG_EARLY_REC, PG_AUDIO_CMD, PG_AUDIO_OK, PG_PADS, PG_SERVE, PG_HEALTH1, PG_CMD1],
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
    );
    assert_eq!((FW_UP, FW_FAULT, FW_TRIP, FW_RSTRUN), (5, 6, 7, 8));
    // The page is left alone only while it is being read back.
    assert!(esc_readout(ESC_BUTTON) && esc_readout(ESC_MARK_FAULT));
    assert!(!esc_readout(ESC_MARK_RUN) && !esc_readout(ESC_SD) && !esc_readout(ESC_NONE));
    assert!(FR_MAX_PER_BOOT >= 3); // the early record, a late trip, the end
}

#[test]
fn led_patterns() {
    let blinks = |k: u8, n: u32, span: u32| (1..span).filter(|&t| led_lit(k, n, t) && !led_lit(k, n, t - 1)).count();
    assert_eq!(blinks(LED_BOOT, 0, 5_000), 2); // t = 0 is lit already: 3 with it
    assert!(led_lit(LED_BOOT, 0, 0) && !led_lit(LED_BOOT, 0, 2_000));
    assert_eq!(blinks(LED_ESC, 4, 3_000), 3);
    assert_eq!(blinks(LED_QUIESCE, 0, 3_000), 2);
    assert_eq!(blinks(LED_STOP, 0, 1_000), 4);
    assert!(!(0..10_000).any(|t| led_lit(LED_OFF, 0, t)));
}

/// B5: NOP per disc type, the GDEMU command on, the auto-quiesce floor.
#[test]
fn b5_variant_and_autoq() {
    let c0 = cfg(0, 1);
    let ch = cfg(HOST_MAGIC | HOST_NOP_ABRT, 1);
    // b7v2: auto ABRTs every NOP, on a GDI too (`nop_abrt_for`).
    assert_eq!(plan_var_disc(&c0, NOP_AUTO), run6h::VH_GDEMU | run6h::VH_NOP_ABRT);
    assert_eq!(plan_var_disc(&c0, NOP_GOOD), run6h::VH_GDEMU);
    assert_eq!(plan_var_disc(&c0, NOP_ABRT), run6h::VH_GDEMU | run6h::VH_NOP_ABRT);
    assert_eq!(plan_var_disc(&ch, NOP_GOOD), run6h::VH_GDEMU | run6h::VH_NOP_ABRT);
    for v in [plan_var_disc(&c0, NOP_AUTO), plan_var_disc(&c0, NOP_GOOD)] {
        assert!(run6h::variant_ok_h(v));
    }
    assert!(autoq_ok(0) && autoq_ok(90) && autoq_ok(180));
    assert!(!autoq_ok(20) && !autoq_ok(89));
}

/// B5v1 / B5v2: the command trace in the flash page's free words.
#[test]
fn flash_trace() {
    assert_eq!((FR_TR, TR_NW, FR_TR + TR_NW), (43, 20, FR_CRC));
    assert_eq!((TR_AFTER, TR_RING, TR_C52, TR_COPS, TR_CN, TR_TW), (1, 5, 16, 17, 18, 19));
    assert_eq!([len_class(0), len_class(1), len_class(2), len_class(3), len_class(10)], [0, 1, 2, 3, 5]);
    assert_eq!([len_class(2048), len_class(2049), len_class(8192), len_class(8193), len_class(u32::MAX)], [12, 13, 14, 15, 15]);
    let e = tr_entry(true, 0x52, 0x81, 0x55, TK_GOOD, 0);
    assert_eq!(e, 0x8055_8152);
    assert_eq!(tr_unentry(e), (true, 0x52, 0x81, 0x55, TK_GOOD, 0));
    assert_eq!(tr_unentry(tr_entry(false, 0x00, 0, 0, TK_ATAERR, 4)), (false, 0, 0, 0, TK_ATAERR, 4));

    let mut tr = Trace::new();
    // Before the big read: ring and counters only.
    tr.cmd(true, 0x00, 0, TK_GOOD, 0, 0, 3);
    tr.cmd(true, 0x30, 0x20, TK_DMA, len_class(292 * 2048), 0, dt_code(40));
    tr.arm();
    tr.cmd(true, 0x52, 0x00, TK_PIO, len_class(8), 0, dt_code(1_000_000));
    tr.cmd(true, 0x71, 0x1F, TK_CHECK, 5, 0x20, dt_code(45));
    tr.event(TE_SRST, DT_MAX);
    tr.cmd(true, 0x70, 0x1F, TK_NODONE, ND_POSTED, 0, 4);
    for _ in 0..20 {
        tr.cmd(true, 0x40, 0x01, TK_PIO, len_class(14), 0, 0x30);
    }
    tr.cmd(false, 0x00, 0, TK_ATAERR, 4, 0, 1);
    tr.sw_ms = 70_000;
    tr.irq_race();
    tr.rm_fail(11, 11);
    tr.rm_fail(11, 11);
    let w = tr.pack(600, NOP_AUTO);
    assert_eq!(w[TR_HDR], 0x7EB0_1258);
    assert_eq!(tr_unentry(w[TR_AFTER]), (true, 0x52, 0x00, dt_code(1_000_000), TK_PIO, 4));
    // A CHECK: the ASC in byte 1, the time in byte 2.
    assert_eq!(tr_unentry(w[TR_AFTER + 1]), (true, 0x71, 0x20, dt_code(45), TK_CHECK, 5));
    assert_eq!(tr_unentry(w[TR_AFTER + 2]), (false, TE_SRST, 0, DT_MAX, TK_EVENT, 0));
    assert_eq!(tr_unentry(w[TR_AFTER + 3]), (true, 0x70, 0x1F, 4, TK_NODONE, ND_POSTED));
    // The ring, oldest first: ten GET_SCDs, then the NOP abort.
    assert!((0..10).all(|i| tr_unentry(w[TR_RING + i]).1 == 0x40));
    assert_eq!(tr_unentry(w[TR_RING + 10]), (false, 0, 0, 1, TK_ATAERR, 4));
    // B5v3: GET_SCD is no longer counted; byte 3 = the last failed folder.
    assert_eq!(w[TR_C52], 1 | 11 << 24);
    assert_eq!(w[TR_COPS], 1);
    assert_eq!(w[TR_CN], 25 | 2 << 8);
    assert_eq!(w[TR_TW], 0xFFFF | 1 << 16 | 11 << 24);

    // Into the page: CRC holds, an older page (no trace) stays ours.
    let blank = [0xFFFF_FFFFu32; FR_NW];
    let rec = prev_new(&[0; P_NW], 0x0300, MARK_RUN, 0);
    let old = fr_build(&blank, &rec, &[(FR_WHY, FW_AUTOQ)]);
    assert!(fr_check(&old).is_some() && !fr_has_trace(&old));
    let mut ex = [(0usize, 0u32); 8 + TR_NW];
    ex[..8].copy_from_slice(&[(FR_WHY, FW_AUTOQ), (FR_T, 1), (FR_C1_A0, 0), (FR_C1_B0, 0), (FR_C1_A1, 0), (FR_C1_B1, 0), (FR_BTN, 0), (FR_GPBR4, 0)]);
    ex[8..].copy_from_slice(&tr.extra(600, NOP_AUTO));
    let pg = fr_build(&old, &rec, &ex);
    assert_eq!(fr_check(&pg), Some(2));
    assert!(fr_has_trace(&pg));
    assert_eq!(&pg[FR_TR..FR_CRC], &w[..]);
    // A B5v1 page still counts as a trace.
    let mut v1 = pg;
    v1[FR_TR] = TR_MAGIC_V1 << 24;
    assert!(fr_has_trace(&v1));
    v1[FR_TR] = TR_MAGIC_V2 << 24;
    assert!(fr_has_trace(&v1));

    // A short boot: the ring holds what came, the rest stays erased.
    let mut t2 = Trace::new();
    t2.cmd(false, 0xEF, 0, TK_GOOD, 0, 0, 0);
    let w2 = t2.pack(0, NOP_ABRT);
    assert_eq!(w2[TR_HDR], 0x7E12_0000);
    assert_eq!(w2[TR_RING], tr_entry(false, 0xEF, 0, 0, TK_GOOD, 0));
    assert!(w2[TR_AFTER..TR_RING].iter().chain(&w2[TR_RING + 1..TR_C52]).all(|&x| x == u32::MAX));
    assert_eq!(w2[TR_CN], 0);
    assert_eq!(w2[TR_TW], 0);
}

/// B5v2: the entry time code.
#[test]
fn trace_dt_code() {
    assert_eq!([dt_code(0), dt_code(8), dt_code(40), dt_code(127)], [0, 1, 5, 15]);
    // Monotonic, and the decoded time within 1/16 below the true one.
    let mut last = 0u8;
    for us in (0..5_000_000u32).step_by(997) {
        let c = dt_code(us);
        assert!(c >= last, "us {us}");
        last = c;
        if c != DT_MAX {
            let lo = dt_us(c);
            assert!(lo <= us && us - lo <= us / 16 + DT_UNIT_US, "us {us} code {c:#x} lo {lo}");
        }
    }
    assert_eq!([dt_code(4_063_232), dt_code(4_300_000)], [DT_MAX, DT_MAX]);
    assert!(dt_code(4_063_231) < DT_MAX);
}

/// B5v2: the late-INTRQ rule (b5-2's REQ_ERROR after 0x71: a host that read
/// Status and wrote its next command between the post's reads).
#[test]
fn late_irq_rule() {
    // The status took, INTRQ low, no Status read, same command: raise.
    assert!(late_irq(true, false, 0, 0, true));
    // INTRQ up, or the host read Status: no.
    assert!(!late_irq(true, true, 0, 0, true));
    assert!(!late_irq(true, false, 1, 0, true));
    // A newer command (its Command write cleared INTRQ and reset the count
    // to 0 = st0): the number decides, read after the other two.
    assert!(!late_irq(true, false, 0, 0, false));
    // The status write did not take: never by hand.
    assert!(!late_irq(false, false, 0, 0, true));
    // B5v3: a saturated Status-read count (0xFF) is judged as B5v1 did.
    assert!(late_irq(true, false, 0xFF, 0xFF, true));
    assert!(late_irq(true, false, 0xFE, 0xFE, true));
    // ... but a newer command still refuses, saturated or not.
    assert!(!late_irq(true, false, 0xFF, 0xFF, false));
}

#[test]
fn btn_recheck_byte() {
    assert_eq!(btn_rec(5, 0), 0x85);
    assert_eq!(btn_rec(5, 5), 0xD5);
    assert!(btn_rec(5, 5) <= 0xFF);
    assert!(BTN_RECHECK_MS >= 500 && BTN_RECHECK_MS < 3000);
}

// ---- b6v6: ab 5 (reads that must agree) ------------------------------------------------------------

/// Slot 24 as the host's polling moves it: the Status-read count (low byte)
/// fixed, the AltStatus-read count (high byte) +1 every `every` MCU reads
/// (1: the host polls AltStatus at least as fast as the SMC reads, 250 ns).
struct HostRd {
    st: u8,
    alt: u8,
    n: u32,
    every: u32,
}
impl HostRd {
    fn read(&mut self) -> u16 {
        self.n += 1;
        if self.n % self.every == 0 {
            self.alt = self.alt.wrapping_add(1);
        }
        (self.alt as u16) << 8 | self.st as u16
    }
}

#[test]
fn b6v6_full_word_read_of_slot24_races_altstatus_polling() {
    // B4 (5 reads) and B5 (17 reads) compared all 16 bits: with the host
    // spinning on AltStatus every read differs -> no agreement -> AB_MODE.
    for tries in [4, AGREE_TRIES] {
        let mut h = HostRd { st: 3, alt: 0, n: 0, every: 1 };
        assert_eq!(agree_by(|| h.read(), 0xFFFF, tries), None, "tries {tries}");
    }
    // b6v6: only the Status-read byte is compared: agrees on the first pair.
    let mut h = HostRd { st: 3, alt: 0, n: 0, every: 1 };
    let v = agree_by(|| h.read(), crd_mask(run6::SL_HOSTRD), AGREE_TRIES).expect("masked read agrees");
    assert_eq!(v & 0xFF, 3);
    assert_eq!(h.n, 2);
}

#[test]
fn b6v6_retries_help_only_when_the_host_is_slower_than_the_reads() {
    // A change every 2nd read: some pair agrees, the retries find it.
    let mut h = HostRd { st: 0, alt: 0, n: 1, every: 2 };
    assert!(agree_by(|| h.read(), 0xFFFF, 4).is_some());
    // A change on every read: no retry count finds a pair (B5's 5 -> 17
    // reads could not fix this; the mask does).
    let mut h = HostRd { st: 0, alt: 0, n: 0, every: 1 };
    assert!(agree_by(|| h.read(), 0xFFFF, 1000).is_none());
}

#[test]
fn b6v6_masks() {
    assert_eq!(crd_mask(run6::SL_HOSTRD), 0x00FF);
    assert_eq!(crd_mask(run6::SL_HOSTDATA), 0);
    for a in [run6::SL_HW, run6::SL_STATUS, run6::SL_SECNR, run6::SL_ID, run6::SL_INTRQ, run6::SL_RLVL, run6::SL_WLVL] {
        assert_eq!(crd_mask(a), 0xFFFF, "slot {a}");
    }
    assert!(crd_is_level(run6::SL_RLVL) && crd_is_level(run6::SL_WLVL) && crd_is_level(psload::cdda::SL_LEVEL));
    assert!(!crd_is_level(run6::SL_HW) && !crd_is_level(run6::SL_HOSTRD) && !crd_is_level(run6::SL_ID));
    // m = 0: one read, whatever it is.
    let mut n = 0u16;
    assert_eq!(agree_by(|| { n += 1; n }, 0, AGREE_TRIES), Some(1));
}

#[test]
fn b6v6_pio_drain_level_is_read_again_not_stopped() {
    // The host pops one word per MCU read until the FIFO is empty: a strict
    // read of the level never agrees while it drains (B4 / B5: ab 5); the
    // b6v6 loop reads again (a soft miss) and ends when 0 holds.
    let mut lv = 40u16;
    let mut rd = || {
        let v = lv;
        lv = lv.saturating_sub(1);
        v
    };
    assert_eq!(agree_by(&mut rd, 0xFFFF, AGREE_TRIES), None);
    let mut me = 0u32;
    let mut loops = 0;
    loop {
        loops += 1;
        match agree_by(&mut rd, 0xFFFF, AGREE_TRIES) {
            Some(0) => break,
            Some(_) => {}
            None => me = modeerr_soft(me, run6::SL_RLVL),
        }
        assert!(loops < 10);
    }
    assert_eq!(me & 0xFF, MS_SOFT);
    assert_eq!(me >> 8 & 0xFF, run6::SL_RLVL as u32);
    assert!(me >> 16 >= 1);
}

#[test]
fn b6v6_modeerr_soft_tally() {
    let me = modeerr_soft(0, run6::SL_RLVL);
    assert_eq!(me, MS_SOFT | (run6::SL_RLVL as u32) << 8 | 1 << 16);
    let me = modeerr_soft(me, run6::SL_WLVL);
    assert_eq!(me, MS_SOFT | (run6::SL_WLVL as u32) << 8 | 2 << 16);
    // Saturates.
    let full = MS_SOFT | 0xFFFF << 16;
    assert_eq!(modeerr_soft(full, 10) >> 16, 0xFFFF);
    // A hard ab 5 site is never overwritten by a soft miss.
    let hard = MS_CRD | (run6::SL_HOSTRD as u32) << 8 | 0x1203 << 16;
    assert_eq!(modeerr_soft(hard, run6::SL_RLVL), hard);
    let sw = MS_CORE_ID | 12 << 8;
    assert_eq!(modeerr_soft(sw, run6::SL_RLVL), sw);
    // The sites stay distinct.
    assert!(![MS_WRAP_ID, MS_WRAP_VER, MS_CORE_ID, MS_WRD, MS_WLIVE, MS_CRD].contains(&MS_SOFT));
}

// ---- b6v7 -------------------------------------------------------------------------------------

/// The CD-DA FIFO level (slot 30) drained by the audio clock under the
/// reads: `crd_live` rounds (soft misses counted) give the level; the strict
/// read is only the last resort and is not called when a round agrees.
#[test]
fn b6v7_cdda_level_is_read_live() {
    use psload::cdda::{level_read, LEVEL_MASK, LEVEL_ROUNDS, SL_LEVEL};
    assert!(crd_is_level(SL_LEVEL));
    // Moves on every read for the first 25 reads (more than one round of
    // AGREE_TRIES + 1 = 17), then holds: b6v6's strict crd stopped (ab 5).
    let drain = |moves: u32| {
        let mut lv = 700u16;
        let mut n = 0u32;
        move || {
            let v = lv | 0xFC00; // bits above the level are not part of it
            n += 1;
            if n <= moves {
                lv -= 1;
            }
            v
        }
    };
    let mut strict = drain(25);
    assert_eq!(agree_by(&mut strict, 0xFFFF, AGREE_TRIES), None, "b6v6's strict read stops here");
    let mut rd = drain(25);
    let mut me = 0u32;
    let mut strict_called = false;
    let r: Result<u32, u8> = level_read(
        || {
            let v = agree_by(&mut rd, 0xFFFF, AGREE_TRIES);
            if v.is_none() {
                me = modeerr_soft(me, SL_LEVEL);
            }
            Ok(v)
        },
        || {
            strict_called = true;
            Err(AB_MODE)
        },
    );
    assert_eq!(r, Ok(700 - 25));
    assert!(!strict_called);
    assert_eq!(me & 0xFF, MS_SOFT);
    assert_eq!(me >> 8 & 0xFF, SL_LEVEL as u32);
    assert_eq!(me >> 16, 1, "one round of 17 moving reads missed, the second agreed");
    assert!(r.unwrap() <= LEVEL_MASK as u32);
    // Never agreeing: LEVEL_ROUNDS live rounds, then the strict read decides
    // (b6v6's path: its ab 5 and recorded cause).
    let mut rounds = 0;
    let r: Result<u32, u8> = level_read(
        || {
            rounds += 1;
            Ok(None)
        },
        || Err(AB_MODE),
    );
    assert_eq!((r, rounds), (Err(AB_MODE), LEVEL_ROUNDS));
    let r: Result<u32, u8> = level_read(|| Ok(None), || Ok(0xFC12));
    assert_eq!(r, Ok(0x012));
    // A guard error from a round is returned as is, no further reads.
    let mut rounds = 0;
    let r: Result<u32, u8> = level_read(
        || {
            rounds += 1;
            Err(AB_GUARD)
        },
        || Ok(0),
    );
    assert_eq!((r, rounds), (Err(AB_GUARD), 1));
}

/// The three ab 5 returns that left no cause before b6v7 now have sites.
#[test]
fn b6v7_ab5_sites() {
    use run4::{ST_ALIVE, ST_CORE_RUN, ST_FAULT, ST_MASTER, ST_MDROP, ST_WRAP};
    let sites = [MS_WRAP_ID, MS_WRAP_VER, MS_CORE_ID, MS_WRD, MS_WLIVE, MS_CRD, MS_SOFT, MS_ST_WRAP, MS_UP_ID, MS_UP_READY];
    for (i, a) in sites.iter().enumerate() {
        assert!(*a < 0x100 && *a != 0);
        for b in &sites[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(modeerr_word(MS_CRD, 0x18, 0x1203), MS_CRD | 0x18 << 8 | 0x1203 << 16);
    // health_p's ST_WRAP case.
    let ok = ST_MASTER | ST_ALIVE | ST_CORE_RUN | ST_WRAP;
    assert_eq!(health_p(ok), None);
    assert_eq!(health_modeerr(ok), None);
    let st = ok & !ST_WRAP;
    assert_eq!(health_p(st), Some(AB_MODE));
    assert_eq!(health_modeerr(st), Some(MS_ST_WRAP | (run4::W_ST as u32) << 8 | (st as u32) << 16));
    // The other verdicts keep their own ab and record nothing.
    for bad in [ok | ST_FAULT, ok & !ST_MASTER, ok | ST_MDROP, ok & !ST_ALIVE, ok & !ST_CORE_RUN] {
        assert!(health_p(bad).is_some() && health_p(bad) != Some(AB_MODE));
        assert_eq!(health_modeerr(bad), None);
        assert_eq!(health_modeerr(bad & !ST_WRAP), None, "a fault etc. wins over ST_WRAP");
    }
    // up(): the core's IDs.
    let hw = run6::HW_ACK_BY_SEQ;
    let hw1 = run6::HW_DEV_ID;
    assert_eq!(up_id_check(hw, hw1, run6::CORE_ID), None);
    assert_eq!(up_id_check(hw, hw1, 0xFFFF), Some(MS_UP_ID | (run6::DEV1_ID as u32) << 8 | 0xFFFF << 16));
    assert_eq!(up_id_check(hw | run6::HW_DEV_ID, hw1, run6::CORE_ID), Some(modeerr_word(MS_UP_ID, run6::SL_HW, hw | run6::HW_DEV_ID)));
    assert_eq!(up_id_check(0, hw1, run6::CORE_ID), Some(modeerr_word(MS_UP_ID, run6::SL_HW, 0)));
    assert_eq!(up_id_check(hw, 0, run6::CORE_ID), Some(modeerr_word(MS_UP_ID, run6::DEV1, 0)));
    // The ID wins when several are wrong (the first the firmware logs).
    assert_eq!(up_id_check(0, 0, 0).map(|w| w >> 8 & 0xFF), Some(run6::DEV1_ID as u32));
    // up(): the post-reset Status wait.
    assert_eq!(up_ready_modeerr(0x80), MS_UP_READY | (run6::SL_STATUS as u32) << 8 | 0x80 << 16);
    // A soft miss never overwrites the new hard sites.
    for w in [health_modeerr(st).unwrap(), up_ready_modeerr(0x80), up_id_check(0, hw1, run6::CORE_ID).unwrap()] {
        assert_eq!(modeerr_soft(w, run6::SL_RLVL), w);
    }
}

#[test]
fn r211_button_after_the_resident() {
    // no BTN in the report: b4's own samples, unchanged
    assert_eq!(after_resident(true, 5, false, false), (true, 5));
    assert_eq!(after_resident(false, 1, false, false), (false, 1));
    // BTN, nothing written: the escape, whatever b4 reads now
    assert_eq!(after_resident(false, 0, true, false).0, true);
    // BTN and written (F2): no escape, idle high although the button may
    // still be down (5 lows)
    assert_eq!(after_resident(true, 5, true, true), (false, 0));
    let b = Btn::new(after_resident(true, 5, true, true).1);
    assert!(b.idle_high);
    // the release of a still-held button is then no press
    let mut b = b;
    let mut t = 0;
    for _ in 0..20 {
        t += BTN_GAP_MS;
        assert!(!b.poll(t, true));
    }
    // whereas calibrating on the held level would take the release as one
    let mut wrong = Btn::new(5);
    assert!(!wrong.idle_high);
    let mut pressed = false;
    for _ in 0..20 {
        t += BTN_GAP_MS;
        pressed |= wrong.poll(t, true);
    }
    assert!(pressed);
}

#[test]
fn r211_ogf_memo_and_action() {
    assert_eq!((OGF_MEMO_ADDR, OGF_MEMO_PAGE), (0x9FE00, 510));
    let w = ogf_memo_build(88576, 0x38f5_4de9, 0x1234_5678);
    assert!(ogf_memo_holds(&w, 88576, 0x38f5_4de9, 0x1234_5678));
    assert!(ogf_memo_may_hold(&w, 88576, 0x38f5_4de9));
    assert!(!ogf_memo_holds(&w, 88576, 0x38f5_4de8, 0x1234_5678));
    assert!(!ogf_memo_holds(&w, 88064, 0x38f5_4de9, 0x1234_5678));
    assert!(!ogf_memo_holds(&w, 88576, 0x38f5_4de9, 0x1234_5679));
    assert!(ogf_memo_page_ours(&w));
    assert!(ogf_memo_page_ours(&[u32::MAX; FR_NW]));
    let mut bad = w;
    bad[1] ^= 1;
    assert!(!ogf_memo_may_hold(&bad, bad[1], bad[2]), "CRC");
    assert!(!ogf_memo_page_ours(&bad));
    assert!(!ogf_memo_page_ours(&[0; FR_NW]));
    for r in 0..=10u8 {
        assert_eq!(ogf_refused_for_content(r), r == 5 || r == 8, "{r}");
    }
    use OgfAction::*;
    // same image: nothing, whatever else
    for (req, res, memo, al) in [(false, 0, false, true), (true, 8, false, false), (false, 0, true, true)] {
        assert_eq!(ogf_action(false, req, res, memo, al), None);
    }
    // a new file, first time: ask
    assert_eq!(ogf_action(true, false, 0, false, true), Request);
    // ... not allowed (no resident report / already a request this boot)
    assert_eq!(ogf_action(true, false, 0, false, false), None);
    // the resident refused it for its content: remember, once
    assert_eq!(ogf_action(true, true, 8, false, false), Remember);
    assert_eq!(ogf_action(true, true, 5, false, false), Remember);
    assert_eq!(ogf_action(true, true, 8, true, false), None);
    // later cold boots: the memo names it, no request
    assert_eq!(ogf_action(true, false, 0, true, true), None);
    // a failure that may pass (no card, read error, write): asked again later
    for r in [2u8, 3, 4, 6, 7, 9] {
        assert_eq!(ogf_action(true, true, r, false, false), None, "{r}");
        assert_eq!(ogf_action(true, false, 0, false, true), Request);
    }
    // another file after a refused one: the memo does not name it -> ask
    let w = ogf_memo_build(88576, 1, 7);
    assert!(!ogf_memo_holds(&w, 88576, 2, 7));
}

/// Sonnet S2: a copy that went wrong is remembered; the right file copied
/// again has the same length, header and trailer but another payload CRC,
/// so it is asked for.
#[test]
fn r211_memoized_bad_copy_then_the_good_file_is_requested() {
    let (len, tr) = (90112u32, 0x139f_835fu32);
    let (crc_bad, crc_good) = (0xDEAD_BEEFu32, 0x0BAD_F00Du32);
    // boot after the refusal: remember the bad copy
    let memo = ogf_memo_holds(&[u32::MAX; FR_NW], len, tr, crc_bad);
    assert_eq!(ogf_action(true, true, 8, memo, false), OgfAction::Remember);
    let page = ogf_memo_build(len, tr, crc_bad);
    // later cold boot, same bad copy: nothing
    let memo = ogf_memo_holds(&page, len, tr, crc_bad);
    assert_eq!(ogf_action(true, false, 0, memo, true), OgfAction::None);
    // the right file copied again: same len and trailer, the cheap look
    // matches, the CRC does not -> request
    assert!(ogf_memo_may_hold(&page, len, tr));
    let memo = ogf_memo_holds(&page, len, tr, crc_good);
    assert!(!memo);
    assert_eq!(ogf_action(true, false, 0, memo, true), OgfAction::Request);
}
