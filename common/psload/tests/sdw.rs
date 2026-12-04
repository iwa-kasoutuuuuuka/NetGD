//! `psload::sdw` (R215): the `E0` decode, device 1's command plan and
//! IDENTIFY, the allow list (fixed areas, protected chains), the session
//! (ARM / DISARM / timeout / reset, counters, VERIFY's chaining), and a card
//! model that cuts a CMD25 stream at every block.

use psload::b1;
use psload::b8ogf::Vol;
use psload::sdw::*;

fn pkt(sub: u8, key: bool, rest: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = 0xE0;
    p[1] = sub;
    if key {
        p[2..6].copy_from_slice(b"NGSW");
        p[6..6 + rest.len()].copy_from_slice(rest);
    } else {
        p[2..2 + rest.len()].copy_from_slice(rest);
    }
    p
}

#[test]
fn decode_subs_and_keys() {
    assert_eq!(decode(&pkt(SUB_ARM, true, &[30, 0])), Some(Cmd::Arm { timeout_s: 30 }));
    assert_eq!(decode(&pkt(SUB_ARM, false, &[])), Some(Cmd::Bad));
    assert_eq!(decode(&pkt(SUB_DISARM, true, &[])), Some(Cmd::Disarm));
    assert_eq!(decode(&pkt(SUB_DISARM, false, &[])), Some(Cmd::Bad));
    let mut v = [0u8; 9];
    v[..4].copy_from_slice(&1000u32.to_le_bytes());
    v[4..8].copy_from_slice(&4096u32.to_le_bytes());
    v[8] = 1;
    assert_eq!(decode(&pkt(SUB_VERIFY, false, &v)), Some(Cmd::Verify { lba: 1000, bytes: 4096, cont: true }));
    assert_eq!(decode(&pkt(SUB_INFO, false, &[])), Some(Cmd::Info));
    // b8ogf's sub-commands and other packets are not ours
    for s in [3u8, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x14, 9] {
        assert_eq!(decode(&pkt(s, true, &[])), None, "sub {s:#x}");
        assert!(!is_ours(&pkt(s, true, &[])));
    }
    let mut p = pkt(SUB_ARM, true, &[]);
    p[0] = 0x52;
    assert_eq!(decode(&p), None);
    // numbers next to R212's 03 / 0A..0E, not ide.rs's 02 / 05..09
    assert!(SUB_ARM > psload::b8ogf::SUB_APPLY);
}

#[test]
fn timeouts_clamp() {
    assert_eq!(timeout_ms(0), TIMEOUT_DEF_S as u32 * 1000);
    assert_eq!(timeout_ms(1), TIMEOUT_MIN_S as u32 * 1000);
    assert_eq!(timeout_ms(60), 60_000);
    assert_eq!(timeout_ms(u16::MAX), TIMEOUT_MAX_S as u32 * 1000);
}

fn regs(cmd: u8, sc: u16, lba: u64, dev: u8) -> Regs {
    // as the core latches them: current bytes low, the previous ones high
    let b = |k: u32| ((lba >> (8 * k)) & 0xFF) as u16;
    Regs { cmd: cmd as u16, sc, s6: b(0) | b(1) << 8, s7: b(2) | b(3) << 8, s8: b(4) | b(5) << 8, dev }
}

#[test]
fn plan_lba28_lba48_and_range() {
    let cap = 62_333_952; // a 32 GB card
    // LBA28: bits 24..27 in the device register, count 0 = 256
    let r = Regs { cmd: ATA_WRITE_SECTORS as u16, sc: 0, s6: 0x3412, s7: 0x0056, s8: 0, dev: 0xE3 };
    assert_eq!(plan(&r, cap), Op::Write { lba: 0x0356_3412, n: 256 });
    // CHS refused
    let r = Regs { dev: 0xA0, ..r };
    assert_eq!(plan(&r, cap), Op::Fail(ERR_ABRT, Why::Chs));
    // LBA48 (count 0 = 65536)
    let r = regs(ATA_READ_SECTORS_EXT, 0, 0x01_0203_0405, 0xE0);
    // (an address at or above 2^32 sectors is past any card b4 serves)
    assert_eq!(plan(&r, u32::MAX), Op::Fail(ERR_IDNF, Why::Range));
    let r = regs(ATA_READ_SECTORS_EXT, 0, 0x0203_0405, 0xE0);
    assert_eq!(plan(&r, u32::MAX), Op::Read { lba: 0x0203_0405, n: 65536 });
    let r = regs(ATA_READ_SECTORS_EXT, 8, 5000, 0x40);
    assert_eq!(plan(&r, cap), Op::Read { lba: 5000, n: 8 });
    let r = regs(ATA_WRITE_SECTORS_EXT, 0, 7, 0x40);
    assert_eq!(plan(&r, cap), Op::Fail(ERR_ABRT, Why::BadCmd), "a 65536-sector write is more than one CMD25");
    let r = regs(ATA_WRITE_SECTORS_EXT, 0xFFFF, 7, 0x40);
    assert_eq!(plan(&r, cap), Op::Write { lba: 7, n: 0xFFFF });
    let r = regs(ATA_WRITE_SECTORS_EXT, 0x0102, 7, 0x40);
    assert_eq!(plan(&r, cap), Op::Write { lba: 7, n: 0x0102 });
    // past the end: IDNF; the last sector is fine
    let r = regs(ATA_READ_SECTORS_EXT, 2, cap as u64 - 1, 0x40);
    assert_eq!(plan(&r, cap), Op::Fail(ERR_IDNF, Why::Range));
    let r = regs(ATA_READ_SECTORS_EXT, 1, cap as u64 - 1, 0x40);
    assert_eq!(plan(&r, cap), Op::Read { lba: cap - 1, n: 1 });
    // the rest
    assert_eq!(plan(&regs(ATA_IDENTIFY, 0, 0, 0), cap), Op::Identify);
    for c in [ATA_SET_FEATURES, ATA_FLUSH, ATA_FLUSH_EXT, ATA_INIT_PARAMS] {
        assert_eq!(plan(&regs(c, 0, 0, 0), cap), Op::Good);
    }
    for c in [0x00u8, 0x08, 0xA0, 0xA1, 0xC8, 0xCA, 0x25, 0x35, 0x90, 0xC4, 0xC5] {
        assert_eq!(plan(&regs(c, 1, 0, 0x40), cap), Op::Fail(ERR_ABRT, Why::BadCmd), "cmd {c:#x}");
    }
}

#[test]
fn identify_words() {
    let s = 62_333_952u32;
    let w: Vec<u16> = (0..256).map(|i| identify_word(i, s)).collect();
    assert_eq!(w[0], 0x0040);
    assert_eq!(w[49] & 0x0200, 0x0200);
    assert_eq!(w[49] & 0x0100, 0, "no DMA: device 1 is PIO only");
    assert_eq!(w[63], 0);
    assert_eq!((w[60] as u32) | (w[61] as u32) << 16, s);
    assert_eq!((w[100] as u32) | (w[101] as u32) << 16, s);
    assert_eq!(w[83] & 0xC400, 0x4400);
    assert_eq!(w[86] & 0x0400, 0x0400);
    let model: Vec<u8> = w[27..47].iter().flat_map(|x| [(x >> 8) as u8, *x as u8]).collect();
    assert_eq!(&model[..], b"NetGD SD                                ");
    let serial: Vec<u8> = w[10..20].iter().flat_map(|x| [(x >> 8) as u8, *x as u8]).collect();
    assert_eq!(&serial[..8], b"NETGD-SD");
    // the integrity word: signature A5, all 512 bytes sum to 0 mod 256
    assert_eq!(w[255] & 0xFF, 0xA5);
    let sum: u32 = w.iter().map(|x| (x & 0xFF) as u32 + (x >> 8) as u32).sum();
    assert_eq!(sum & 0xFF, 0);
    // LBA28's words cap at 2^28 - 1 on a big card
    let big = 0x1D1C_0000u32; // ~250 GB
    assert_eq!((identify_word(60, big) as u32) | (identify_word(61, big) as u32) << 16, LBA28_MAX - 1);
    assert_eq!((identify_word(100, big) as u32) | (identify_word(101, big) as u32) << 16, big);
    assert_eq!(identify_word(1, big), 16383);
}

fn vol() -> Vol {
    Vol { part_lba: 8192, fat_lba: 8224, data_lba: 16384, spc: 64, clusters: 900_000, root_cluster: 2, vol_id: 1 }
}
fn fixed() -> Fixed {
    Fixed { cap: 62_333_952, part_lba: 8192, bk_boot: 6, vol_end: 8192 + 62_000_000 }
}

#[test]
fn fixed_areas() {
    let f = fixed();
    let mut t = [0u32; 8];
    let p = Prot::new(&mut t);
    // MBR, gap, VBR, backup VBR
    for lba in [0u32, 1, 63, 2048, 8191, 8192, 8198] {
        assert_eq!(write_ok(&f, &p, lba, 1), Err(Why::Protected), "lba {lba}");
    }
    // a range that only ends on the VBR
    assert_eq!(write_ok(&f, &p, 8190, 4), Err(Why::Protected));
    // FSInfo (part + 1), the other reserved sectors, the FAT, data
    for lba in [8193u32, 8194, 8197, 8199, 8224, 16384, 1_000_000] {
        assert_eq!(write_ok(&f, &p, lba, 1), Ok(()), "lba {lba}");
    }
    // past the volume / the card
    assert_eq!(write_ok(&f, &p, f.vol_end - 1, 1), Ok(()));
    assert_eq!(write_ok(&f, &p, f.vol_end - 1, 2), Err(Why::Protected));
    assert_eq!(write_ok(&f, &p, f.cap - 1, 2), Err(Why::Range));
    assert_eq!(write_ok(&f, &p, 20_000, 0), Err(Why::Range));
    // no backup boot sector
    let f0 = Fixed { bk_boot: 0, ..f };
    assert_eq!(write_ok(&f0, &p, 8198, 1), Ok(()));
}

/// A FAT as a map: cluster -> next (0x0FFFFFFF = end).
fn fat_next(chain: &[(u32, u32)]) -> impl FnMut(u32) -> Option<u32> + '_ {
    move |c| chain.iter().find(|e| e.0 == c).map(|e| e.1)
}

#[test]
fn chains_to_runs() {
    let v = vol();
    let mut t = [0u32; 16];
    let mut p = Prot::new(&mut t);
    // a contiguous file of 3 clusters at 100, one of 2 clusters 200 -> 500,
    // one ending inside a cluster
    let fat = [(100, 101), (101, 102), (102, 0x0FFF_FFFF), (200, 500), (500, 0x0FFF_FFFF), (700, 0x0FFF_FFFF)];
    let cb = 64 * 512;
    p.add_chain(&v, 100, 3 * cb, &mut fat_next(&fat)).unwrap();
    p.add_chain(&v, 200, cb + 1, &mut fat_next(&fat)).unwrap();
    p.add_chain(&v, 700, 1, &mut fat_next(&fat)).unwrap();
    p.add_chain(&v, 999, 0, &mut fat_next(&fat)).unwrap();
    let cl = |c: u32| v.cluster_lba(c).unwrap();
    assert_eq!(p.len(), 4);
    assert_eq!(p.run(0), (cl(100), 3 * 64));
    assert_eq!(p.run(1), (cl(200), 64));
    assert_eq!(p.run(2), (cl(500), 64));
    assert_eq!(p.run(3), (cl(700), 64));
    let f = fixed();
    assert_eq!(write_ok(&f, &p, cl(100), 1), Err(Why::Protected));
    assert_eq!(write_ok(&f, &p, cl(103) - 1, 1), Err(Why::Protected));
    assert_eq!(write_ok(&f, &p, cl(103), 64), Ok(()));
    assert_eq!(write_ok(&f, &p, cl(99), 65), Err(Why::Protected));
    assert_eq!(write_ok(&f, &p, cl(201), 64 * 299), Ok(()));
    assert_eq!(write_ok(&f, &p, cl(201), 64 * 299 + 1), Err(Why::Protected));
    // a short chain, a chain out of the data area, a read error: ProtIo
    let mut t2 = [0u32; 16];
    let mut q = Prot::new(&mut t2);
    assert_eq!(q.add_chain(&v, 100, 4 * cb, &mut fat_next(&fat)), Err(Why::ProtIo));
    assert_eq!(q.add_chain(&v, 1, cb, &mut fat_next(&fat)), Err(Why::ProtIo));
    assert_eq!(q.add_chain(&v, 100, 2 * cb, &mut |_| None), Err(Why::ProtIo));
    // a loop is caught by the cluster count (never more than the volume)
    let looping = [(300, 301), (301, 300)];
    let small = Vol { clusters: 10, ..v };
    assert_eq!(q.add_chain(&small, 300, 11 * cb, &mut fat_next(&looping)), Err(Why::ProtIo));
}

#[test]
fn table_full_is_refused() {
    let v = vol();
    let mut t = [0u32; 4]; // two runs
    let mut p = Prot::new(&mut t);
    let fat = [(10, 20), (20, 30), (30, 0x0FFF_FFFF)];
    assert_eq!(p.add_chain(&v, 10, 3 * 64 * 512, &mut fat_next(&fat)), Err(Why::ProtFull));
    // adjacent runs join and take no room
    let mut t = [0u32; 2];
    let mut p = Prot::new(&mut t);
    p.add(100, 10).unwrap();
    p.add(110, 5).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p.run(0), (100, 15));
    assert_eq!(p.add(200, 1), Err(Why::ProtFull));
}

#[test]
fn session_arm_disarm_timeout_reset() {
    let f = fixed();
    let mut t = [0u32; 4];
    let p = Prot::new(&mut t);
    let mut s = Sess::new();
    // nothing before ARM
    assert_eq!(s.write(&f, &p, 20_000, 1), Err(Why::NotArmed));
    assert_eq!(s.verify(20_000, 512, false, f.cap), Err(Why::NotArmed));
    // ARM refused without a card / an allow list
    assert_eq!(s.arm(0, 60, false, Ok(())), Err(Why::NoCard));
    assert!(!s.armed);
    assert_eq!(s.arm(0, 60, true, Err(Why::ProtFull)), Err(Why::ProtFull));
    assert!(!s.armed);
    s.arm(1000, 30, true, Ok(())).unwrap();
    assert!(s.armed);
    assert_eq!(s.n_arm, 1);
    assert_eq!(s.write(&f, &p, 20_000, 8), Ok(()));
    s.write_done(8, true);
    // refusals are counted with the first LBA
    assert_eq!(s.write(&f, &p, 0, 1), Err(Why::Protected));
    assert_eq!(s.write(&f, &p, 8192, 1), Err(Why::Protected));
    assert_eq!((s.refused, s.first_refused), (2, 0));
    // the timeout: traffic keeps it away
    assert!(!s.timed_out(1000 + 30_000));
    s.touch(31_000);
    assert!(!s.timed_out(60_000));
    assert!(s.timed_out(61_001));
    assert!(!s.armed);
    assert_eq!(s.end, End::Timeout);
    assert!(!s.timed_out(200_000), "once");
    // ARM again: counters start again, the old end is kept until then
    s.arm(300_000, 0, true, Ok(())).unwrap();
    assert_eq!((s.n_arm, s.wr_sectors, s.refused), (2, 0, 0));
    assert_eq!(s.end, End::None);
    s.disarm(End::Reset);
    assert_eq!(s.end, End::Reset);
    s.disarm(End::Disarm);
    assert_eq!(s.end, End::Reset, "an unarmed session keeps its end");
    // the timer wraps
    s.arm(u32::MAX - 5, 10, true, Ok(())).unwrap();
    assert!(!s.timed_out(4000));
    assert!(s.timed_out(10_000));
}

#[test]
fn verify_chain() {
    let cap = 1_000_000;
    let mut s = Sess::new();
    s.arm(0, 60, true, Ok(())).unwrap();
    // a file of 3.5 sectors as three VERIFYs: 1 + 2 sectors, then 256 bytes
    let data: Vec<u8> = (0..1792u32).map(|i| (i * 7 + 3) as u8).collect();
    let want = b1::crc32(&data);
    let st = s.verify(5000, 512, false, cap).unwrap();
    assert_eq!(st, b1::CRC_INIT);
    let st = b1::crc32_update(st, &data[..512]);
    s.verify_done(5000, 512, Some(st));
    let st = s.verify(5001, 1024, true, cap).unwrap();
    let st = b1::crc32_update(st, &data[512..1536]);
    s.verify_done(5001, 1024, Some(st));
    let st = s.verify(5003, 256, true, cap).unwrap();
    let st = b1::crc32_update(st, &data[1536..]);
    s.verify_done(5003, 256, Some(st));
    let r = verify_reply(st, 256);
    assert_eq!(&r[..4], b"NGSV");
    assert_eq!(u32::from_le_bytes([r[4], r[5], r[6], r[7]]), want);
    // a partial last sector ends the chain
    assert_eq!(s.verify(5004, 512, true, cap), Err(Why::VerifyCont));
    // a chain must start where the last ended
    s.verify(10, 512, false, cap).unwrap();
    s.verify_done(10, 512, Some(1));
    assert_eq!(s.verify(12, 512, true, cap), Err(Why::VerifyCont));
    // a write in between breaks it
    s.verify(10, 512, false, cap).unwrap();
    s.verify_done(10, 512, Some(1));
    s.write_done(1, true);
    assert_eq!(s.verify(11, 512, true, cap), Err(Why::VerifyCont));
    // a card error breaks it and is counted
    s.verify(10, 512, false, cap).unwrap();
    s.verify_done(10, 512, None);
    assert_eq!(s.io_err, 1);
    assert_eq!(s.verify(11, 512, true, cap), Err(Why::VerifyCont));
    // lengths and range
    assert_eq!(s.verify(0, 0, false, cap), Err(Why::VerifyLen));
    assert_eq!(s.verify(0, VERIFY_MAX + 1, false, cap), Err(Why::VerifyLen));
    assert!(s.verify(0, VERIFY_MAX, false, cap).is_ok());
    assert_eq!(s.verify(cap - 1, 513, false, cap), Err(Why::Range));
    // a DISARM drops the chain
    s.verify(10, 512, false, cap).unwrap();
    s.verify_done(10, 512, Some(1));
    s.disarm(End::Disarm);
    s.arm(0, 60, true, Ok(())).unwrap();
    assert_eq!(s.verify(11, 512, true, cap), Err(Why::VerifyCont));
}

#[test]
fn info_layout() {
    let f = fixed();
    let mut s = Sess::new();
    s.arm(1000, 30, true, Ok(())).unwrap();
    s.write_done(16, true);
    s.read_done(4, false);
    let o = s.info(INFO_F_CARD, Some(&f), 7, 11_000);
    let w = |i: usize| u32::from_le_bytes([o[8 + 4 * i], o[9 + 4 * i], o[10 + 4 * i], o[11 + 4 * i]]);
    assert_eq!(&o[..4], b"NGSW");
    assert_eq!(o[4], INFO_PROTO);
    assert_eq!(o[5], INFO_F_CARD | INFO_F_ARMED);
    assert_eq!(o[6], Why::Io as u8);
    assert_eq!((w(0), w(1), w(2)), (f.cap, f.part_lba, f.vol_end));
    assert_eq!((w(3), w(4), w(5), w(8)), (1, 16, 4, 1));
    assert_eq!((o[44], o[45]), (1, 7));
    assert_eq!(u16::from_le_bytes([o[46], o[47]]), 20);
    s.disarm(End::Disarm);
    let o = s.info(0, None, 0, 12_000);
    assert_eq!((o[5], o[7]), (0, End::Disarm as u8));
    assert_eq!(u16::from_le_bytes([o[46], o[47]]), 0);
}

#[test]
fn rates_and_drq() {
    assert_eq!(kbps(1024 * 1024, 1_000_000), 1024);
    assert_eq!(kbps(512, 0), 0);
    assert!(drq_next(0, 2) && !drq_next(1, 2) && !drq_next(0, 1));
}

/// A card that takes a CMD25 stream block by block; the power is cut after
/// `cut` blocks (the card keeps what it programmed). The session's numbers
/// after the abort say what reached the card, and a VERIFY of the range
/// tells the tool that the file is not whole.
#[test]
fn cmd25_cut_at_every_block() {
    let n = 8u32;
    let old: Vec<u8> = vec![0xEE; (n * 512) as usize];
    let new: Vec<u8> = (0..n * 512).map(|i| (i % 251) as u8).collect();
    let want = b1::crc32(&new);
    for cut in 0..=n {
        let mut card = old.clone();
        let mut s = Sess::new();
        s.arm(0, 60, true, Ok(())).unwrap();
        let f = fixed();
        let mut t = [0u32; 2];
        let p = Prot::new(&mut t);
        s.write(&f, &p, 20_000, n).unwrap();
        let mut done = 0;
        for k in 0..n {
            if k == cut {
                break;
            }
            card[(k * 512) as usize..((k + 1) * 512) as usize].copy_from_slice(&new[(k * 512) as usize..((k + 1) * 512) as usize]);
            done += 1;
        }
        let ok = done == n;
        s.write_done(done, ok);
        assert_eq!(s.wr_sectors, done);
        assert_eq!(s.io_err, (!ok) as u32);
        let st = s.verify(20_000, n * 512, false, f.cap).unwrap();
        let st = b1::crc32_update(st, &card);
        s.verify_done(20_000, n * 512, Some(st));
        assert_eq!(b1::crc32_finish(st) == want, cut == n, "cut {cut}");
    }
}
