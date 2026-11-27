//! `psload::sweep11`: the scan core's file and prediction, the bus pins and
//! masks, the decode model of scan_core.v and the T0 / T1 tables.

use psload::sweep11::*;

#[test]
fn the_scan_file() {
    assert_eq!(SCAN.len, 68_796);
    assert_eq!(SCAN.hdr_bits, 550_368);
    assert_eq!(SCAN.done_clk, 550_351);
    assert!(done_ok(SCAN.done_clk) && done_ok(SCAN.done_clk - DONE_TOL) && done_ok(SCAN.done_clk + DONE_TOL));
    assert!(!done_ok(SCAN.done_clk + DONE_TOL + 1) && !done_ok(SCAN.done_clk - DONE_TOL - 1));
}

#[test]
fn data_and_address_lines() {
    // D_i on its PIOB bit and nothing else.
    for (i, &p) in DATA_PINS.iter().enumerate() {
        assert_eq!(p / 32, 1);
        assert_eq!(data_of(1 << (p % 32)), 1 << i, "D{i}");
    }
    assert_eq!(data_of(!DATA_MASK[1]), 0);
    assert_eq!(data_of(u32::MAX), 0xFFFF);
    // addr 0xFF: nothing low; 0x00: all eight low.
    assert_eq!(addr_low_mask(0xFF), [0, 0, 0]);
    let all = addr_low_mask(0x00);
    assert_eq!(all, [0, 1 << 8, 0x7F]);
    // A1 = PB8, A8 = PC6.
    assert_eq!(addr_low_mask(0xFE), [0, 1 << 8, 0]);
    assert_eq!(addr_low_mask(0x7F), [0, 0, 1 << 6]);
    for p in 0..3 {
        assert_eq!(BUS_MASK[p] & DATA_MASK[p], 0);
        assert_eq!(TEST_MASK[p] & DATA_MASK[p], 0);
    }
}

#[test]
fn the_decode_model() {
    assert_eq!(model(0x00), Some(0xC0DE));
    assert_eq!(model(0x03), Some(0x3F21));
    assert_eq!(model(0x05), Some(0x5CA1));
    assert_eq!(model(0x07), Some(22));
    assert_eq!(model(0x06), None);
    for lo in 0..16u8 {
        assert_eq!(model(0x30 | lo), Some(1 << lo));
        assert_eq!(model(0x50 | lo), Some(!(1u16 << lo)));
    }
    // The one-hot override wins wherever it applies.
    let oh = [0xB001, 0xB102, 0xB204, 0xB308, 0xB410, 0xB520, 0xB640, 0xB780];
    for b in 0..8 {
        assert_eq!(model(1 << b), Some(oh[b]));
    }
    // Unmapped: the echo.
    for a in [0x0B, 0x11, 0x2F, 0x69, 0x7F, 0x99, 0xB1, 0xF8, 0xFF] {
        assert_eq!(model(a), Some(0xA500 | a as u16), "{a:#x}");
    }
    // Dynamic words.
    for a in [0x60, 0x68, 0x70, 0x98, 0xA0, 0xAF, 0xB0, 0xC0, 0xDF, 0xE7, 0xF0, 0xF7] {
        assert_eq!(model(a), None, "{a:#x}");
    }
}

#[test]
fn the_t0_table() {
    assert_eq!(T0_ADDRS[0], A_ID);
    assert_eq!(T0_ADDRS[NT0 - 1], A_ID);
    // Every data bit is 0 and 1 in some expected word.
    let mut ones = 0u16;
    let mut zeros = 0u16;
    for &a in T0_ADDRS.iter() {
        let w = model(a).unwrap();
        ones |= w;
        zeros |= !w;
    }
    assert_eq!((ones, zeros), (0xFFFF, 0xFFFF));
}

#[test]
fn the_test_lines() {
    let names: Vec<_> = TEST_LINES.iter().map(|t| t.name).collect();
    assert_eq!(names, ["PB7", "PB23", "PC15", "PA22", "PA30", "PA21", "PA28", "PA26", "PB18"]);
    assert_eq!(TEST_LINES[7].raw, 37); // PA26 on N8
    assert_eq!(TEST_LINES[8].raw, NO_RAW); // PB18 on no ball
    for t in TEST_LINES.iter() {
        assert!(t.raw == NO_RAW || (t.raw as usize) < NRAW_BITS);
    }
}

#[test]
fn bus_balls_in_the_raw_words() {
    // Word 1 at 0x61: A8 (raw 29) 0, A7 (30) 1, A6 (31) 1.
    let mut w1: Vec<_> = bus_raw_expect(1).collect();
    w1.sort();
    assert_eq!(w1, [(13, false), (14, true), (15, true)]);
    // Word 2 at 0x62: A1 (47) 0, A2 (35) 1, A3..A5 0, NCS3 (41) 0.
    let w2: Vec<_> = bus_raw_expect(2).collect();
    assert!(w2.contains(&(15, false)) && w2.contains(&(3, true)) && w2.contains(&(9, false)));
    assert_eq!(w2.len(), 6);
    // Word 3 at 0x63: NRD (61) 0.
    assert_eq!(bus_raw_expect(3).collect::<Vec<_>>(), [(13, false)]);
    assert_eq!(bus_raw_expect(0).count() + bus_raw_expect(4).count(), 0);
}

#[test]
fn the_clock_counters() {
    assert_eq!(CLOCKS[REF_CI], "H16");
    assert_eq!(CLOCKS[J2_CI], "J2");
    assert_eq!((fc_addr(0, false), fc_addr(5, false), fc_addr(5, true), fc_addr(7, true)), (0xC0, 0xCA, 0xCB, 0xCF));
    assert_eq!((wc_addr(3, false), wc_addr(3, true)), (0xD6, 0xD7));
    for ci in 0..8 {
        assert_eq!(model(fc_addr(ci, false)), None);
        assert_eq!(model(wc_addr(ci, true)), None);
    }
    // Window: H16's own count -> 48 MHz; J2 at 11.2896 MHz -> 2^22 x 0.2352.
    assert_eq!(win_hz(1 << 22), PCK0_HZ);
    let wc_j2 = ((J2_HZ as u64) << 22) / PCK0_HZ as u64;
    assert!((win_hz(wc_j2 as u32) as i64 - J2_HZ as i64).abs() < 20);
    assert_eq!(hz(1_128_960, 9_600_000, 96_000_000), J2_HZ);
    assert_eq!(hz(5, 0, 96_000_000), 0);
    assert_eq!(st_cap_n(0x5A3F), 10);
}

#[test]
fn the_g1_tables() {
    assert_eq!(NDC, 33);
    assert_eq!(DC[22], ("WRn", 126));
    assert_eq!(DC[19], ("CSn0", 135));
    for &j in DC_OUT_ONLY.iter() {
        assert!(["INTRQ", "DMARQ", "IORDY", "SCK", "SDAT", "LRCK", "EMPH"].contains(&DC[j].0));
    }
    // Packing: counter 2n low byte, 2n+1 high byte of 0xA0 + n; 32 in 0xB0.
    let mut w = [0u16; NTOG_WORDS];
    w[0] = 0x0201;
    w[12] = 0x1A19;
    w[16] = 0x0021;
    assert_eq!((tog_of(&w, 0), tog_of(&w, 1), tog_of(&w, 24), tog_of(&w, 25), tog_of(&w, 32)), (1, 2, 0x19, 0x1A, 0x21));
    assert_eq!((tog_addr(0), tog_addr(15), tog_addr(16)), (0xA0, 0xAF, 0xB0));
    assert!(TESTS_MS < HOLD_HARD_MS as u64 / 2 * 2);
}
