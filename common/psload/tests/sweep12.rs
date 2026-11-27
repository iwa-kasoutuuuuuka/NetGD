//! `psload::sweep12`: the variant table, the v0 + delta rebuild, the g1x
//! map, the item layout and the verdict rule.

use psload::sweep12::*;

#[test]
fn the_variant_table() {
    assert_eq!(NVAR, 3);
    assert_eq!(VARIANTS[0].len, 84_146);
    assert_eq!(VARIANTS[1].hdr_bits, VARIANTS[1].len as u32 * 8 - 4, "v1 ends in half a byte of padding");
    for (k, v) in VARIANTS.iter().enumerate() {
        assert_eq!(v.done_clk, v.hdr_bits - 17);
        assert!(done_ok(k, v.done_clk) && done_ok(k, v.done_clk + DONE_TOL) && !done_ok(k, v.done_clk + DONE_TOL + 1));
    }
    assert_eq!(MAX_LEN, 84_178);
}

struct Bytes(std::vec::IntoIter<u8>);
impl Iterator for Bytes {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        self.0.next()
    }
}
impl psload::PsSource for Bytes {}

fn nibbles(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|&x| [x & 15, x >> 4]).collect()
}
fn pack(n: &[u8]) -> Vec<u8> {
    n.chunks(2).map(|c| c[0] | c.get(1).copied().unwrap_or(0) << 4).collect()
}

fn leak(v: Vec<u8>) -> &'static [u8] {
    Box::leak(v.into_boxed_slice())
}

#[test]
fn patched_is_the_identity_for_v0() {
    let base: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
    let v = Variant { len: 1000, pre_nibs: 0, base_nib: 0, ..VARIANTS[0] };
    let out: Vec<u8> = Patched::new(Bytes(base.clone().into_iter()), &[], &v).collect();
    assert_eq!(out, base);
}

#[test]
fn patched_odd_and_even_shifts_and_the_pad() {
    let base: Vec<u8> = (0..500u32).map(|i| (i * 37 + 11) as u8).collect();
    let bn = nibbles(&base);
    for (pre, skip, len) in [(7u32, 10u32, 498usize), (8, 3, 503), (13, 13, 500), (0, 5, 498), (2, 0, 501)] {
        let prefix: Vec<u8> = (0..pre).map(|i| (i * 5 + 3) as u8 & 15).collect();
        let mut want: Vec<u8> = prefix.clone();
        want.extend_from_slice(&bn[skip as usize..]);
        while want.len() < 2 * len {
            want.push(PAD_NIB);
        }
        want.truncate(2 * len);
        let v = Variant { len, pre_nibs: pre, base_nib: skip, ..VARIANTS[1] };
        let mut p = Patched::new(Bytes(base.clone().into_iter()), leak(pack(&prefix)), &v);
        let out: Vec<u8> = (&mut p).collect();
        assert_eq!(out, pack(&want), "pre {pre} skip {skip} len {len}");
        assert_eq!(psload::PsSource::produced(&p), len as u32);
        assert_eq!(p.padded(), 2 * len > pre as usize + bn.len() - skip as usize);
    }
}

/// The real files, when they are there (gitignored; set
/// `NETGD_SCAN2_DIR` to the folder holding `scan2-ep2c5-v<v>-rbf/`): v1 and
/// v2 rebuilt from v0 and their prefixes are the files, byte for byte.
#[test]
fn patched_rebuilds_the_real_files() {
    let dir = std::env::var("NETGD_SCAN2_DIR").unwrap_or_else(|_| "../../../OpenGDEmu-ep2c5/out-ci/scan2-run1".into());
    let rd = |v: usize| std::fs::read(format!("{dir}/scan2-ep2c5-v{v}-rbf/scan2_v{v}.rbf")).ok();
    let Some(v0) = rd(0) else {
        eprintln!("scan2 files not found under {dir}: skipped");
        return;
    };
    assert_eq!(v0.len(), VARIANTS[0].len);
    for k in 1..NVAR {
        let vk = rd(k).expect("v1 / v2 next to v0");
        let var = VARIANTS[k];
        assert_eq!(vk.len(), var.len);
        let prefix = leak(vk[..(var.pre_nibs as usize + 1) / 2].to_vec());
        let out: Vec<u8> = Patched::new(Bytes(v0.clone().into_iter()), prefix, &var).collect();
        assert!(out == vk, "v{k} rebuilt differs");
    }
}

#[test]
fn the_g1x_map() {
    for a in 0x41..=0x4Eu8 {
        assert_eq!(is_g1x(a), a != 0x44);
    }
    assert!(!is_g1x(0x40) && !is_g1x(0x4F) && !is_g1x(0x81));
    for &a in T0_ADDRS.iter() {
        assert!(!is_g1x(a));
    }
    assert_eq!(GST_RUNNING, GS_TAG | GS_ARM | GS_RUN | GS_ARM_SEEN);
    assert_eq!(GST_FROZEN, GS_TAG | GS_ARM | GS_DONE | GS_FROZEN | GS_ARM_SEEN);
    assert_eq!(G_WIN_MS, 5_592);
}

#[test]
fn the_item_layout() {
    assert_eq!(NITEMS, 142);
    assert_eq!(i_rise(0), 0);
    assert_eq!(i_fall(1), 9);
    assert_eq!(i_lvl(3), 19);
    assert_eq!(I_W4, 20);
    assert_eq!(idx(1, 0), 22);
    assert_eq!(idx(6, 7), 22 + 6 * 8 - 1);
    assert_eq!(idx(7, 22), 70 + 22);
    assert_eq!(idx(8, 0), 102);
    assert_eq!(I_TICKS, 134);
    assert_eq!(I_WIN, 141);
}

fn items_with(f: impl Fn(&mut [u32; NITEMS])) -> [u32; NITEMS] {
    let mut it = [0u32; NITEMS];
    it[I_TICKS] = 1 << 28;
    it[i_lvl(0)] = 1 << 27;
    it[i_lvl(1)] = 1 << 27;
    it[i_fall(1)] = 9_000_000;
    it[idx(R_RD_BIN, BIN_ALTSTATUS as u8)] = 9_000_000;
    f(&mut it);
    it
}

#[test]
fn the_verdict_rule() {
    assert_eq!(summarize(&items_with(|_| {})).verdict, V_NONE);
    // H1: short pulses right after RDn edges.
    let h1 = items_with(|it| {
        it[i_rise(0)] = 100;
        it[idx(R_W_B4, 0)] = 60;
        it[idx(R_W_B4, 1)] = 40;
        it[idx(R_AGE_RDF, 1)] = 50;
        it[idx(R_AGE_RDR, 2)] = 45;
        it[idx(R_AGE_RDF, 7)] = 5;
        it[i_lvl(2)] = 150;
    });
    let s = summarize(&h1);
    assert_eq!((s.verdict, s.short, s.coin_rd), (V_H1, 100, 95));
    // 89 % coincident: H3.
    let h3 = items_with(|it| {
        it[i_rise(0)] = 100;
        it[idx(R_W_B4, 0)] = 100;
        it[idx(R_AGE_RDF, 0)] = 89;
        it[i_lvl(2)] = 100;
    });
    assert_eq!(summarize(&h3).verdict, V_H3);
    // H2: B4 never equal to RDn.
    let h2 = items_with(|it| {
        it[i_lvl(0)] = 0;
        it[i_lvl(3)] = 0;
        it[i_lvl(2)] = 1 << 27;
        it[i_rise(0)] = 9_000_000;
    });
    assert_eq!(summarize(&h2).verdict, V_H2);
    // other protocol bins are counted apart
    let o = items_with(|it| {
        it[idx(R_RD_BIN, 15)] = 3;
        it[idx(R_WR_BIN, 15)] = 2;
    });
    let s = summarize(&o);
    assert_eq!((s.rd_alt, s.rd_other, s.wr_all), (9_000_000, 3, 2));
}

#[test]
fn the_budget() {
    assert!(TESTS_MS < HOLD_HARD_MS as u64);
    assert!(BUDGET_MS < LOAD_LIMIT_MS as u64);
    // three loads of ~2.7 s and three windows of 5.6 s
    assert!(BUDGET_FULL_MS > 3 * (2_600 + G_WIN_MS as u64));
}
