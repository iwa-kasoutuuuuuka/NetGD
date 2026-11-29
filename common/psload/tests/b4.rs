//! `psload::b4`: the pinned v55p image, the SMC registers, the backup
//! register words, the escapes, g1gate_p's health rule, the counters.
//! (`load_keep` against `load_measure`: `tests/sweep10.rs`.)

use psload::b4::*;
use psload::{b1, run4, run6h};

/// The pinned image, when the CI artefact is on this machine (never in the
/// repository): length, POSIX cksum, CRC-32, sha256 is not recomputed here
/// (no hash crate), the header bit count and the 0xFF tail.
#[test]
fn image_file_matches_when_present() {
    let path = std::env::var("NETGD_V55P_RBF")
        .unwrap_or_else(|_| "../../../OpenGDEmu-ep2c5/out-ci/v55p-run1/v55p-ep2c5-rbf/v55p.rbf".into());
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
    assert!(IMAGE.sha256.starts_with("88c19ea6"));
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
    assert_eq!(cfg(0, 100).dir, 1);
    // The folder.
    assert_eq!(cfg(HOST_MAGIC | 12, 1), Cfg { host: true, dir: 12, t2: false, nop_abrt: false });
    assert_eq!(cfg(HOST_MAGIC | 2, 12).dir, 2);
    // 0 = the default; 100..127 are not folders: the whole word is ignored.
    assert_eq!(cfg(HOST_MAGIC, 7), Cfg { host: true, dir: 7, t2: false, nop_abrt: false });
    assert!(!cfg(HOST_MAGIC | 100, 7).host);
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
