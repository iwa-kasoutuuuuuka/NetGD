//! `psload::b1`: the CRC-32, the variant word, the PS stages, the SMC timings
//! against v55s.v's port, the register encodings, the pin masks against the
//! harness's pin tables, the access guard, the wrapper expectations.

use psload::b1::*;
use psload::{run4, run6, sweep11};

#[test]
fn crc32_matches_zlib() {
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    // Incremental = whole.
    let data: Vec<u8> = (0..2000u32).map(|i| (i * 7 + 3) as u8).collect();
    let mut c = CRC_INIT;
    for ch in data.chunks(37) {
        c = crc32_update(c, ch);
    }
    assert_eq!(crc32_finish(c), crc32(&data));
}

/// The pinned image, when the CI artefact is on this machine (never in the
/// repository): length, POSIX cksum and CRC-32.
#[test]
fn image_file_matches_when_present() {
    let path = std::env::var("NETGD_V55S_RBF")
        .unwrap_or_else(|_| "../../../OpenGDEmu-ep2c5/out-ci/v55s-run1/v55s-ep2c5-rbf/v55s.rbf".into());
    let Ok(d) = std::fs::read(&path) else {
        eprintln!("skip: {path} not here");
        return;
    };
    assert_eq!(d.len(), IMAGE.len);
    assert_eq!(crc32(&d), IMAGE_CRC32);
    let mut ck = psload::guarded::Cksum::new();
    for &b in &d {
        ck.update(b);
    }
    assert_eq!(ck.finish(), IMAGE.cksum);
    assert_eq!(SECTORS, d.chunks(512).count());
}

#[test]
fn variant_word() {
    for v in [0, VAR_FIRST_RUN, 4, 1 << 4, 2 << 4, VAR_SD_FAST, VAR_NO_SMC, VAR_PS_ONLY, VAR_NO_DMAC, 0x1EC] {
        assert!(variant_ok(v), "{v:#x}");
    }
    for v in [5, 7, 3 << 4, 1 << 9, 1 << 31, u32::MAX] {
        assert!(!variant_ok(v), "{v:#x}");
    }
    assert_eq!(var_ps_max(VAR_FIRST_RUN), 4);
    assert_eq!(var_smc_max(VAR_FIRST_RUN), 2);
    assert_eq!(var_sd_hz(0), 12_000_000);
    assert_eq!(var_sd_hz(VAR_SD_FAST), 24_000_000);
    // Never the harness's GPBR3 arm word's address.
    assert_eq!(VARIANT_ADDR, 0x400E_1298);
}

#[test]
fn ps_stages() {
    // Stage 0 is the harness's ps-slow bit time (psload AG16K_NOPS with
    // ps-slow: 12 / 12 / 25); the last stage has no no-ops at all.
    assert_eq!(STAGE_NOPS[0], [12, 12, 25]);
    assert_eq!(STAGE_NOPS[NSTAGE - 1], [0, 0, 0]);
    for k in 0..NSTAGE {
        let p = profile(k);
        assert_eq!([p.nops_clk_low, p.nops_data, p.nops_clk_high], STAGE_NOPS[k]);
        // The harness's full load: no padding or trailing clocks of the
        // profile's own, the AG16K's waits and bit order.
        assert_eq!(p.pad_cap_clocks, 0);
        assert_eq!(p.extra_clocks, 0);
        assert_eq!(p.bit_order, psload::AG16K.bit_order);
        assert_eq!(p.ncfg_low_us, psload::AG16K.ncfg_low_us);
        assert_eq!(p.nstatus_low_wait_us, psload::AG16K.nstatus_low_wait_us);
        assert_eq!(p.nstatus_high_timeout_us, psload::AG16K.nstatus_high_timeout_us);
    }
    use psload::sweep8::{FR_DONE, FR_DROP};
    use psload::sweep9::{RS_DROP, RS_OK};
    assert!(stage_ok(FR_DONE, true, RS_OK, RS_OK, false));
    assert!(!stage_ok(FR_DONE, false, RS_OK, RS_OK, false));
    assert!(!stage_ok(FR_DROP, true, RS_OK, RS_OK, false));
    assert!(!stage_ok(FR_DONE, true, RS_DROP, RS_OK, false));
    assert!(!stage_ok(FR_DONE, true, RS_OK, RS_OK, true));
    // A stage's budget covers stage 0 at the worst bit time seen (3.1 us).
    assert!((IMAGE.len as u64 * 8 * 3_100 / 1_000_000) < STAGE_LIMIT_MS as u64 / 2);
}

#[test]
fn smc_timings_meet_v55s() {
    for t in SMC {
        assert!(timing_ok(&t), "{t:?}");
        // In ns: setup >= 100, strobe >= 145, gap >= 150, NCS high a cycle
        // between accesses.
        assert!(ns(t.setup as u32) >= 100);
        assert!(ns(t.pulse as u32) >= 145);
        assert!(ns((t.cycle - t.pulse) as u32) >= 150);
        assert!(t.ncs_pulse < t.cycle);
    }
    // Too short a setup, strobe or gap is refused.
    let base = SMC[0];
    assert!(!timing_ok(&SmcTiming { setup: 9, ..base }));
    assert!(!timing_ok(&SmcTiming { pulse: 13, ..base }));
    assert!(!timing_ok(&SmcTiming { cycle: base.pulse + 14, ncs_pulse: base.pulse + 13, setup: 0, ..base }));
    assert!(!timing_ok(&SmcTiming { ncs_pulse: base.setup + base.pulse + 1, ..base }));
    assert!(!timing_ok(&SmcTiming { ncs_pulse: base.cycle, ..base }));
    assert!(!timing_ok(&SmcTiming { cycle: 128, ..base }));
    // The plan's estimate (~0.4 us a word) is T1.
    assert!(ns(SMC[1].cycle as u32) > 400 && ns(SMC[1].cycle as u32) < 480);
    assert_eq!(words_per_s(&SMC[2]), 3_000_000);
}

#[test]
fn smc_registers() {
    let t = SmcTiming { setup: 10, pulse: 16, ncs_pulse: 28, cycle: 32, tdf: 2 };
    assert_eq!(setup_reg(&t), 0x000A_000A);
    assert_eq!(pulse_reg(&t), 0x1C10_1C10);
    assert_eq!(cycle_reg(&t), 0x0020_0020);
    assert_eq!(mode_reg(&t), 0x0002_1003);
    // The main firmware's smc.rs values in the same encoding (setup 1,
    // pulse 8, cycle 12): only to pin the field positions.
    let m = SmcTiming { setup: 1, pulse: 8, ncs_pulse: 8, cycle: 12, tdf: 0 };
    assert_eq!(setup_reg(&m) & 0x3F, 1);
    assert_eq!(setup_reg(&m) >> 16 & 0x3F, 1);
    assert_eq!(setup_reg(&m) >> 8 & 0x3F, 0);
    assert_eq!(pulse_reg(&m) >> 24 & 0x3F, 8);
    assert_eq!(cycle_reg(&m) >> 16 & 0x1FF, 12);
}

fn mask(pins: &[u8], port: u8) -> u32 {
    pins.iter().filter(|&&p| p / 32 == port).fold(0, |m, &p| m | 1 << (p % 32))
}

#[test]
fn smc_pins_are_the_harness_bus() {
    let mut pins: Vec<u8> = sweep11::DATA_PINS.to_vec();
    pins.extend_from_slice(&sweep11::ADDR_PINS);
    pins.extend_from_slice(&[sweep11::NCS_PIN, sweep11::NRD_PIN, run6::NWE_PIN, run6::NBS0_PIN, run6::NBS1_PIN]);
    assert_eq!(pins.len(), 16 + 8 + 5);
    assert_eq!(mask(&pins, 0), 0, "no SMC line on PIOA");
    assert_eq!(mask(&pins, 1), SMC_PIOB);
    assert_eq!(mask(&pins, 2), SMC_PIOC);
    // Never a PS line, R14, MCU_IRQn, the wrapper / reset lines, PCK0 or
    // an HSMCI line.
    let never = [
        23, 24, 25, // PA23..PA25
        32 + 1, 32 + 2, // PB1, PB2
        run4::MASTER_PIN, run6::IRQ_PIN, run4::WRAP_PIN, run4::CORE_RST_PIN, sweep11::PA21_PIN,
        1, 3, 4, 5, 6, 7, 8, // PA1, PA3..PA8
    ];
    for p in never {
        assert!(!pins.contains(&p), "pin {p}");
    }
    // D15, NBS0 and A1 are the peripheral-B lines.
    assert_eq!(SMC_PIOB_B, mask(&[sweep11::DATA_PINS[15], run6::NBS0_PIN, sweep11::ADDR_PINS[0]], 1));
}

#[test]
fn access_guard() {
    for a in 0..=255u8 {
        for smc in [false, true] {
            // Wrapper table reads below 0x40 only; nothing above through the SMC.
            assert_eq!(access_ok(MODE_WRAP, K_WRD, a, smc), a < 0x40);
            assert!(!access_ok(MODE_CORE, K_WRD, a, smc));
            // Commands bit-banged only, and only the four.
            let cmd = access_ok(MODE_WRAP, K_CMD, a, smc);
            assert_eq!(cmd, !smc && matches!(a, 0xB2 | 0xB3 | 0xB4 | 0xB5), "{a:#x} smc={smc}");
            assert!(!access_ok(MODE_CORE, K_CMD, a, smc));
            // Never a group command, ARM or STOP.
            if (0xB8..=0xBF).contains(&a) || a == 0xB0 || a == 0xB1 {
                assert!(!cmd);
            }
            // Core: never in wrapper mode; never a FIFO pop; writes to 4 / 9.
            assert!(!access_ok(MODE_WRAP, K_CRD, a, smc) && !access_ok(MODE_WRAP, K_CWR, a, smc));
            assert_eq!(access_ok(MODE_CORE, K_CRD, a, smc), matches!(a, 0 | 1 | 4 | 10 | 12 | 0x8C));
            assert_eq!(access_ok(MODE_CORE, K_CWR, a, smc), matches!(a, 4 | 9));
            assert!(!access_ok(MODE_CORE, 7, a, smc));
        }
    }
}

#[test]
fn wrapper_expectations() {
    assert_eq!(WRAP_ADDRS[0], 0x00);
    assert_eq!(WRAP_ADDRS[NWRAP - 1], 0x00);
    for &a in &WRAP_ADDRS {
        assert!(a < 0x40);
        assert!(access_ok(MODE_WRAP, K_WRD, a, true));
    }
    assert_eq!(wrap_expect(0x00), Some(0x5C55));
    assert_eq!(wrap_expect(0x01), Some(0x0001));
    assert_eq!(wrap_expect(0x02), None);
    for n in 0..16u8 {
        assert_eq!(wrap_expect(0x30 + n), Some(1 << n));
    }
    // Every data line both 0 and 1 across the walking words.
    let or = (0..16u8).fold(0u16, |m, n| m | wrap_expect(0x30 + n).unwrap());
    assert_eq!(or, 0xFFFF);
    // Status: alive + wrapper, R14 not held; core_run as asked.
    let idle = run4::ST_ALIVE | run4::ST_WRAP | run4::ST_RSTN;
    assert!(st_ok(idle, false) && !st_ok(idle, true));
    assert!(st_ok(idle | run4::ST_CORE_RUN, true) && !st_ok(idle | run4::ST_CORE_RUN, false));
    assert!(st_ok(idle & !run4::ST_RSTN, false), "DC_RSTn low is reported, not judged");
    assert!(!st_ok(idle | run4::ST_MASTER, false), "R14 held must never read in B1");
    assert!(!st_ok(idle | run4::ST_FAULT, false));
    assert!(!st_ok(run4::ST_WRAP, false), "H16 dead");
    assert!(!st_ok(run4::ST_PRE, false));
    assert!(dc_rstn_high(idle) && !dc_rstn_high(idle & !run4::ST_RSTN));
}

#[test]
fn fifo_plan() {
    assert_eq!(DMA_PUSH, SMC_PUSH);
    assert!(BB_PUSH + SMC_PUSH > FIFO_WORDS, "each push test starts from an emptied FIFO");
    assert_eq!(WTEST, run6::WTEST);
    assert_eq!(NWT, 35);
    // The words differ from one push to the next.
    assert_ne!(push_word(0), push_word(1));
}
