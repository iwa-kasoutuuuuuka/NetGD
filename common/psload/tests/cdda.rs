//! `psload::cdda` (B6): the stream walk, the CD_PLAY / CD_SEEK / CD_SCAN
//! plans, the replies against `discimg::atapi` (GET_SCD byte for byte), and
//! a model run of the firmware's producer / consumer over a whole play.
//! The discs are generated here (layouts only, no disc data).

use discimg::atapi;
use psload::cdda::*;
use psload::run6h::{self as h, HDisc, HTrk, HAct, HDISC0, HTRK0};

/// A GD with CD-DA: T1 data 0 (33), T2 audio 450 (300), T3 data 45000 (32),
/// T4 audio 45182 (750, after a 150 pregap), T5 audio 46082 (75), T6 data
/// 449850 (99). Counts as the files' sizes give them.
fn gdi_text() -> (String, [u32; 6]) {
    let s = "6\r\n1 0 4 2048 track01.iso 0\r\n2 450 0 2352 track02.raw 0\r\n3 45000 4 2048 track03.iso 0\r\n4 45182 0 2352 track04.raw 0\r\n5 46082 0 2352 track05.raw 0\r\n6 449850 4 2048 track06.iso 0\r\n"
        .to_string();
    (s, [33, 300, 32, 750, 75, 99])
}
fn disc() -> (HDisc, heapless::Vec<discimg::TrackDesc, { discimg::MAX_TRACKS }>) {
    let (txt, counts) = gdi_text();
    let mut v = discimg::gdi::parse_vec(txt.as_bytes()).expect("gdi parses");
    let mut hd = HDISC0;
    for (i, t) in v.iter_mut().enumerate() {
        t.sector_count = counts[i];
        hd.push(HTrk { no: t.number, ctrl: t.ctrl, ss: t.sector_size, lba: t.start_lba, count: counts[i], ..HTRK0 }).unwrap();
    }
    assert_eq!(hd.check(), h::GDI_OK);
    (hd, v)
}
/// An audio-only CDI as folder 11's (two audio tracks, one session).
fn cdi_audio() -> HDisc {
    let mut hd = h::hdisc_cdi(1, 1);
    hd.push(HTrk::cd(1, 0, 2352, 0, 1500, h::TM_AUDIO, 1)).unwrap();
    hd.push(HTrk::cd(2, 0, 2352, 1650, 900, h::TM_AUDIO, 1)).unwrap();
    assert_eq!(hd.check(), h::GDI_OK);
    hd
}
fn pkt(b: &[u8]) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[..b.len()].copy_from_slice(b);
    p
}
fn play_fad(start: u32, end: u32, rep: u8) -> [u8; 12] {
    pkt(&[0x20, PT_FAD, (start >> 16) as u8, (start >> 8) as u8, start as u8, 0, rep, 0, (end >> 16) as u8, (end >> 8) as u8, end as u8, 0])
}
fn drv_gd() -> h::Drv {
    h::drv_new(h::eff_variant(0))
}
fn state(a: Au) -> atapi::AudioState {
    match a {
        Au::Standby => atapi::AudioState::Standby,
        Au::Playing => atapi::AudioState::Playing,
        Au::Paused => atapi::AudioState::Paused,
        Au::Finished => atapi::AudioState::Finished,
        Au::Error => atapi::AudioState::Error,
    }
}

#[test]
fn step_laps() {
    let lap = 10 * SEC;
    // No repeat: stops at the lap's end.
    let (mut r, mut o) = (0u8, 0u32);
    assert_eq!(step(&mut r, &mut o, lap, 100), 100);
    assert_eq!(step(&mut r, &mut o, lap, lap), lap - 100);
    assert_eq!((r, o), (0, lap));
    assert_eq!(step(&mut r, &mut o, lap, 4), 0);
    // Two repeats: three laps in all, the exact end wraps while one is owed.
    let (mut r, mut o) = (2u8, 0u32);
    assert_eq!(step(&mut r, &mut o, lap, lap), lap);
    assert_eq!((r, o), (1, 0));
    assert_eq!(step(&mut r, &mut o, lap, lap + 8), lap + 8);
    assert_eq!((r, o), (0, 8));
    assert_eq!(step(&mut r, &mut o, lap, 3 * lap), lap - 8);
    assert_eq!((r, o), (0, lap));
    // Forever: whole laps skipped at once, never ends.
    let (mut r, mut o) = (REP_FOREVER, 0u32);
    assert_eq!(step(&mut r, &mut o, lap, 1000 * lap + 6), 1000 * lap + 6);
    assert_eq!((r, o), (REP_FOREVER, 6));
    // A zero lap moves nothing.
    let (mut r, mut o) = (3u8, 0u32);
    assert_eq!(step(&mut r, &mut o, 0, 10), 0);
    assert_eq!((r, o), (3, 0));
}

#[test]
fn stream_pieces() {
    let (hd, _) = disc();
    // From the last 10 sectors of T4 over the pregap of T5 into T5: T4's
    // file, then (T5 follows T4 directly here: 45182 + 750 + 150 = 46082)
    // nothing between, then T5's file.
    let t4 = hd.t[3];
    let start = t4.end_fad() - 10;
    let end = hd.t[4].fad() + 5;
    let lap = (end - start) * SEC;
    let mut off = 0;
    let mut zero = 0;
    let mut files: Vec<(usize, u32, u32)> = vec![];
    while off < lap {
        let s = src(&hd, start, lap, off);
        let n = match s {
            Src::Zero(n) => {
                zero += n;
                n
            }
            Src::File { ti, foff, n } => {
                // Pieces of one track are contiguous in its file.
                if let Some(l) = files.last_mut() {
                    if l.0 == ti {
                        assert_eq!(l.1 + l.2, foff);
                        l.2 += n;
                        off += n;
                        continue;
                    }
                }
                files.push((ti, foff, n));
                n
            }
        };
        assert!(n > 0);
        off += n;
    }
    assert_eq!(off, lap);
    assert_eq!(files, vec![(3, 740 * SEC, 10 * SEC), (4, 0, 5 * SEC)]);
    assert_eq!(zero, 150 * SEC);
    // A data track and a gap are silence, a sector at a time.
    assert_eq!(src(&hd, 45_150, 4 * SEC, SEC + 7), Src::Zero(SEC - 7));
    assert_eq!(src(&hd, 1_000, 2 * SEC, 0), Src::Zero(SEC));
    // The lap's end cuts a file piece.
    assert_eq!(src(&hd, 600, 3 * SEC, 4), Src::File { ti: 1, foff: 4, n: 3 * SEC - 4 });
    // A CDI: the audio tracks of the one file.
    let c = cdi_audio();
    assert_eq!(src(&c, 150, 1500 * SEC, 0), Src::File { ti: 0, foff: 0, n: 1500 * SEC });
    assert_eq!(src(&c, 1800, 10 * SEC, 2 * SEC), Src::File { ti: 1, foff: 2 * SEC, n: 8 * SEC });
}

#[test]
fn play_commands() {
    let (hd, _) = disc();
    let mut d = drv_gd();
    let mut pl = PLAY0;
    let good = HAct::E2(h::GOOD);
    // Not ours: other packets, ATA commands, the empty drive.
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x10, 0, 0, 0, 10])), None);
    assert_eq!(plan_au(&mut pl, &mut d, &hd, 0xEF, &play_fad(600, 700, 0)), None);
    let mut d7 = h::drv_new(h::eff_variant_empty(0));
    assert_eq!(plan_au(&mut pl, &mut d7, &hd, h::PACKET, &play_fad(600, 700, 0)), None);
    // By FAD.
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(600, 700, 3)), Some((good, Ev::Start)));
    assert_eq!(pl, Play { au: Au::Playing, start: 600, end: 700, rep: 3, out: 0 });
    assert_eq!(d.drv, h::DRIVE_PLAY);
    assert_eq!(h::secnr_lo(&d), 0x83);
    // By MSF (binary): 00:08:00 .. 00:09:00 = FAD 600 .. 675.
    let msf = pkt(&[0x20, PT_MSF, 0, 8, 0, 0, 0x1F, 0, 0, 9, 0, 0]);
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &msf), Some((good, Ev::Start)));
    assert_eq!((pl.start, pl.end, pl.rep), (600, 675, 15));
    // End 0 / past the lead-out: the lead-out.
    let lead = hd.leadout_lba() + 150;
    plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(45_332, 0, 0)).unwrap();
    assert_eq!(pl.end, lead);
    plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(45_332, 0xFF_FFFF, 0)).unwrap();
    assert_eq!(pl.end, lead);
    // Refused: start at / past the lead-out (5/21), start >= end (5/24), an
    // unknown type; the play is untouched.
    let before = pl;
    for (p, asc) in [(play_fad(lead, 0, 0), h::ASC_RANGE), (play_fad(700, 700, 0), h::ASC_BAD_FIELD), (pkt(&[0x20, 5]), h::ASC_BAD_FIELD)] {
        let (a, ev) = plan_au(&mut pl, &mut d, &hd, h::PACKET, &p).unwrap();
        assert_eq!(ev, Ev::None);
        assert!(matches!(a, HAct::E2(h::Act::Done { st: h::ST_CHECK, .. })));
        assert_eq!(d.sense, [h::SENSE_ILLEGAL, asc, 0]);
        assert_eq!(pl, before);
    }
    // Pause, resume, scan.
    pl.out = 5 * SEC + 2;
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x21, PT_PAUSE])), Some((good, Ev::Pause)));
    assert_eq!((pl.au, d.drv, pl.fad()), (Au::Paused, h::DRIVE_PAUSE, 45_337));
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x21, PT_PAUSE])), Some((good, Ev::None)));
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x22, 0])), Some((good, Ev::None)));
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x20, PT_RESUME])), Some((good, Ev::Resume)));
    assert_eq!((pl.au, d.drv), (Au::Playing, h::DRIVE_PLAY));
    // Resume while playing: nothing.
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x20, PT_RESUME])), Some((good, Ev::None)));
    // Seek to a FAD inside the play: paused there.
    let seek = pkt(&[0x21, PT_FAD, 0, 0xB1, 0x30]);
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &seek), Some((good, Ev::Pause)));
    assert_eq!((pl.au, pl.start, pl.out, pl.fad()), (Au::Paused, 0xB130, 0, 0xB130));
    // Seek past the end: standby there.
    let seek2 = pkt(&[0x21, PT_FAD, 0x07, 0, 0]);
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &seek2), Some((good, Ev::Stop)));
    assert_eq!((pl.au, d.head, d.drv), (Au::Standby, 0x070000, h::DRIVE_PAUSE));
    // Stop: standby, home.
    plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(600, 700, 0)).unwrap();
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x21, PT_STOP])), Some((good, Ev::Stop)));
    assert_eq!((pl.au, d.head, d.drv), (Au::Standby, 150, h::DRIVE_STANDBY));
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x21, PT_STOP])), Some((good, Ev::None)));
    // A resume in standby does nothing.
    assert_eq!(plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x20, PT_RESUME])), Some((good, Ev::None)));
    assert_eq!(pl.au, Au::Standby);
}

#[test]
fn reads_and_resets_stop() {
    assert!(stops(&HAct::Dma { fad: 45_150, cnt: 7 }));
    assert!(stops(&HAct::E2(h::Act::Read { fad: 45_150, cnt: 1 })));
    assert!(stops(&HAct::DevReset));
    assert!(stops(&HAct::Gdemu(h::Gd::Next)));
    assert!(!stops(&HAct::E2(h::GOOD)));
    assert!(!stops(&HAct::E2(h::Act::In { gen: h::GEN_SCD, off: 0, n: 14 })));
    let mut pl = Play { au: Au::Playing, start: 600, end: 700, rep: 0, out: 0 };
    let mut d = drv_gd();
    d.drv = h::DRIVE_PLAY;
    assert!(stop(&mut pl, &mut d));
    assert_eq!((pl.au, d.drv), (Au::Standby, h::DRIVE_PAUSE));
    assert!(!stop(&mut pl, &mut d));
    // A standby drive stays standby.
    let mut d2 = drv_gd();
    assert!(!stop(&mut pl, &mut d2));
    assert_eq!(d2.drv, h::DRIVE_STANDBY);
}

#[test]
fn scd_matches_discimg() {
    let (hd, v) = disc();
    let c = cdi_audio();
    let fads = [150u32, 151, 300, 449, 600, 899, 900, 1000, 45_150, 45_181, 45_182, 45_250, 45_332, 46_081, 46_082, 46_231, 46_232, 46_300, 449_999, 450_098, 450_099, 0, 1, 100];
    for au in [Au::Playing, Au::Paused, Au::Finished, Au::Error, Au::Standby] {
        for &fad in fads.iter() {
            for fmt in [0u8, 1] {
                let mut want = [0u8; 100];
                let wn = atapi::get_scd_reply(fmt, state(au), fad, atapi::head_track(&v[..], fad), &mut want);
                let mut got = [0u8; 100];
                let gn = scd(au, fad, &hd, fmt, &mut got);
                assert_eq!(gn, wn, "{au:?} {fad} {fmt}");
                assert_eq!(got[..gn], want[..wn], "{au:?} {fad} {fmt}");
            }
        }
    }
    // Head tracks agree on the CDI too.
    for fad in [0u32, 150, 1649, 1650, 1799, 1800, 2699, 2700, 5000] {
        let a = head_track(&c, fad).map(|t| t.no);
        let want = c.tracks().iter().find(|t| t.fad() > fad).or(c.tracks().last()).map(|t| t.no);
        if c.index_at(fad).is_some() {
            assert_eq!(a, c.track_at(fad).map(|t| t.no), "{fad}");
        } else {
            assert_eq!(a, want, "{fad}");
        }
    }
    // Format 1 while playing T2 at FAD 610: audio, track 2, index 1, rel 10.
    let mut o = [0u8; 100];
    assert_eq!(scd(Au::Playing, 610, &hd, 1, &mut o), 14);
    assert_eq!(&o[..14], &[0, 0x11, 0, 14, 0x01, 0x02, 0x01, 0, 0, 10, 0, 0, 0x02, 0x62]);
}

#[test]
fn replies_follow_the_play() {
    let (hd, _) = disc();
    let mut d = drv_gd();
    let stat = pkt(&[0x10, 0, 0, 0, 10]);
    let scd1 = pkt(&[0x40, 1, 0, 0, 14]);
    // Standby: REQ_SES / REQ_MODE run6h's; B7: GET_SCD the Q of the head
    // (0x15), REQ_STAT's CTRL / track / index by the head rules -- both as
    // `discimg::atapi` builds them (stock R130 / R172-R179).
    let pl = PLAY0;
    for (gen, p) in [(h::GEN_SES, pkt(&[0x15, 0, 0, 0, 6])), (h::GEN_MODE, pkt(&[0x11, 0, 0, 0, 32]))] {
        let (mut a, mut b) = ([0u8; h::REPLY_MAX], [0u8; h::REPLY_MAX]);
        let na = reply_c(&pl, &d, &hd, gen, &p, &mut a);
        let nb = h::reply_h(&d, &hd, gen, &p, &mut b);
        assert_eq!(a[..na], b[..nb]);
    }
    let (_, v) = disc();
    let d0 = d;
    for fad in [150u32, 160, 182, 183, 300, 449, 600, 905, 1506, 23_328, 45_000, 45_149, 45_150, 45_181, 45_250, 46_082, 449_850, 449_999, 450_098, 450_099, 450_200] {
        let mut d = d0;
        d.head = fad;
        let tr = atapi::head_track(&v[..], fad);
        for fmt in [0u8, 1] {
            let mut want = [0u8; 100];
            let wn = atapi::get_scd_reply(fmt, atapi::AudioState::Standby, fad, tr, &mut want);
            let mut o = [0u8; h::REPLY_MAX];
            let n = reply_c(&pl, &d, &hd, h::GEN_SCD, &pkt(&[0x40, fmt, 0, 0, 100]), &mut o);
            assert_eq!(o[..n], want[..wn], "scd {fad} {fmt}");
        }
        let want = atapi::req_stat_reply(atapi::AudioState::Standby, d.drv, 0x80, 0, fad, tr);
        let mut o = [0u8; h::REPLY_MAX];
        assert_eq!(reply_c(&pl, &d, &hd, h::GEN_STAT, &stat, &mut o), 10);
        assert_eq!(o[1..10], want[1..10], "stat {fad}");
        assert_eq!(o[0], d.drv);
    }
    // After a switch to a GDI (stock R130): REQ_STAT `01 8f 41 03 01 00 b0
    // 5e`, GET_SCD_1 `00 15 00 0e 41 03 01 00 00 00 00 00 b0 5e`.
    {
        let mut d = d0;
        d.head = 45_150;
        d.drv = h::DRIVE_PAUSE;
        let mut o = [0u8; h::REPLY_MAX];
        reply_c(&pl, &d, &hd, h::GEN_STAT, &stat, &mut o);
        assert_eq!(&o[..10], &[0x01, 0x8F, 0x41, 0x03, 0x01, 0x00, 0xB0, 0x5E, 0, 0]);
        reply_c(&pl, &d, &hd, h::GEN_SCD, &scd1, &mut o);
        assert_eq!(&o[..14], &[0x00, 0x15, 0x00, 0x0E, 0x41, 0x03, 0x01, 0, 0, 0, 0, 0x00, 0xB0, 0x5E]);
        // In track 3's pregap: index 0, CTRL 4, counting down.
        d.head = 45_100;
        reply_c(&pl, &d, &hd, h::GEN_STAT, &stat, &mut o);
        assert_eq!(&o[2..5], &[0x41, 0x03, 0x00]);
    }
    // Playing T4 (FAD 45332..46082), 3 repeats, 2 sectors out.
    let mut pl = PLAY0;
    plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(45_332, 46_082, 3)).unwrap();
    pl.out = 2 * SEC + 100;
    let mut o = [0u8; h::REPLY_MAX];
    assert_eq!(reply_c(&pl, &d, &hd, h::GEN_STAT, &stat, &mut o), 10);
    assert_eq!(&o[..10], &[0x03, 0x83, 0x01, 4, 1, 0x00, 0xB1, 0x16, 0, 0]);
    assert_eq!(reply_c(&pl, &d, &hd, h::GEN_SCD, &scd1, &mut o), 14);
    assert_eq!(&o[..14], &[0, 0x11, 0, 14, 0x01, 0x04, 0x01, 0, 0, 2, 0, 0x00, 0xB1, 0x16]);
    assert_eq!(reply_c(&pl, &d, &hd, h::GEN_SES, &pkt(&[0x15, 0, 0, 0, 6]), &mut o), 6);
    assert_eq!(o[0], h::DRIVE_PLAY);
    // Paused: PAUSE, 0x12, the repeat nibble back to 0xF.
    plan_au(&mut pl, &mut d, &hd, h::PACKET, &pkt(&[0x21, PT_PAUSE])).unwrap();
    reply_c(&pl, &d, &hd, h::GEN_STAT, &stat, &mut o);
    assert_eq!(&o[..3], &[0x01, 0x8F, 0x01]);
    reply_c(&pl, &d, &hd, h::GEN_SCD, &scd1, &mut o);
    assert_eq!(o[1], 0x12);
    // Finished: PAUSE at the last sector, 0x13.
    finish(&mut pl, &mut d);
    assert_eq!((pl.fad(), d.head, d.drv), (46_081, 46_081, h::DRIVE_PAUSE));
    reply_c(&pl, &d, &hd, h::GEN_SCD, &scd1, &mut o);
    assert_eq!(o[1], 0x13);
    assert_eq!(&o[11..14], &[0x00, 0xB4, 0x01]);
    // Error: 0x14, PAUSE.
    let mut pl2 = Play { au: Au::Playing, start: 600, end: 700, rep: 0, out: SEC };
    fail(&mut pl2, &mut d);
    reply_c(&pl2, &d, &hd, h::GEN_SCD, &scd1, &mut o);
    assert_eq!((o[1], d.drv, d.head), (0x14, h::DRIVE_PAUSE, 601));
}

/// The firmware's loop in a model: a producer fills a 4 KB ring from the
/// stream (`src` + `step`), the pump tops a 768-word FIFO up from it, the
/// serialiser takes 176.4 bytes a ms, the position comes from
/// `consumed(pushed, level)`. Every byte of the play goes out once, in
/// order, and the play finishes at the end of the last lap.
#[test]
fn model_run() {
    let (hd, _) = disc();
    for (start, end, rep) in [(45_920u32, 46_090u32, 1u8), (600, 610, 0), (449, 452, 2)] {
        let mut d = drv_gd();
        let mut pl = PLAY0;
        plan_au(&mut pl, &mut d, &hd, h::PACKET, &play_fad(start, end, rep)).unwrap();
        let lap = pl.lap();
        let total = lap as u64 * (rep as u64 + 1);
        let (mut prep, mut poff, mut pdone) = (pl.rep, 0u32, false);
        let (mut head, mut tail) = (0u64, 0u64);
        let mut fifo: u64 = 0;
        let mut out: u64 = 0;
        let mut last = 0u32;
        let mut ms = 0u32;
        // The stream's bytes as (track, file offset) or silence, in order.
        let mut ring_src: std::collections::VecDeque<Option<(usize, u32)>> = Default::default();
        let mut seen: Vec<Option<(usize, u32)>> = vec![];
        while pl.au == Au::Playing {
            ms += 1;
            assert!(ms < 200_000);
            // Serialiser: 44.1 frames (176.4 bytes) a ms, from the FIFO.
            let want = (ms as u64 * 1764 / 10) - out;
            let take = want.min(fifo * 2) & !3;
            for _ in 0..take {
                seen.push(ring_src.pop_front().unwrap());
            }
            fifo -= take / 2;
            out += take;
            // Producer: two blocks' worth a pump at most.
            let mut budget = PUMP_BLOCKS * 512;
            while !pdone && budget > 0 && head - tail < RING_BYTES as u64 {
                let free = (RING_BYTES as u64 - (head - tail)) as u32;
                let k = match src(&hd, pl.start, lap, poff) {
                    Src::Zero(n) => {
                        let k = n.min(free);
                        for _ in 0..k {
                            ring_src.push_back(None);
                        }
                        k
                    }
                    Src::File { ti, foff, n } => {
                        let k = n.min(free).min(512 - foff % 512).min(budget);
                        budget -= k;
                        for j in 0..k {
                            ring_src.push_back(Some((ti, foff + j)));
                        }
                        k
                    }
                };
                head += k as u64;
                step(&mut prep, &mut poff, lap, k);
                pdone = poff == lap && prep == 0;
            }
            // Feed: the FIFO up to FILL_WORDS from the ring.
            let room = (FILL_WORDS as u64 - fifo) * 2;
            let n = room.min(head - tail) & !1;
            tail += n;
            fifo += n / 2;
            // The position.
            let c = consumed(tail as u32, fifo as u32);
            let delta = c.wrapping_sub(last);
            last = c;
            step(&mut pl.rep, &mut pl.out, lap, delta);
            assert!(pl.fad() >= pl.start && pl.fad() < pl.end);
            if pdone && head == tail && fifo == 0 {
                assert!(pl.done());
                finish(&mut pl, &mut d);
            }
        }
        assert_eq!(out, total);
        assert_eq!(seen.len() as u64, total);
        // Lap by lap: the same bytes in file order.
        let per = lap as usize;
        for l in 0..=rep as usize {
            assert_eq!(seen[l * per..(l + 1) * per], seen[..per]);
        }
        let files: Vec<(usize, u32)> = seen[..per].iter().flatten().copied().collect();
        for w in files.windows(2) {
            assert!(w[1].0 > w[0].0 || (w[1].0 == w[0].0 && w[1].1 == w[0].1 + 1), "{w:?}");
        }
        assert_eq!((pl.au, d.drv, pl.fad()), (Au::Finished, h::DRIVE_PAUSE, end - 1));
    }
}

#[test]
fn helpers() {
    assert_eq!(addr(0, 0xB1, 0x30, false), 0xB130);
    assert_eq!(addr(10, 2, 3, true), (10 * 60 + 2) * 75 + 3);
    assert_eq!(consumed(1000, 100), 800);
    assert_eq!(consumed(10, 100), 10u32.wrapping_sub(200));
    assert_eq!(frame_floor(4711), 4708);
    // Output on at half a FIFO, or at whatever a short rest of a play has.
    assert!(!arm_now(0, false) && !arm_now(2, false) && !arm_now(LOW_WORDS - 1, false) && arm_now(LOW_WORDS, false));
    assert!(arm_now(2, true) && !arm_now(0, true));
    assert!(psload::b4::grp_ok_pa(psload::b4::GRP_BASE | GRP_AUDIO, false, true));
    assert!(!psload::b4::grp_ok_pa(psload::b4::GRP_BASE | GRP_AUDIO, false, false));
    assert!(!psload::b4::grp_ok_p(psload::b4::GRP_BASE | GRP_AUDIO, false));
    assert!(psload::b4::grp_ok_p(psload::b4::GRP_BASE | psload::b4::GRP_DMARQ, true));
    // b6v2: the bring-up's group word (1 / 4 / 5 and the audio group).
    assert_eq!(psload::b4::GRP_BASE | GRP_AUDIO, 0x0072);
    // The pad check: wrapper 0x19's bits 7..3 = EMPH LRCK SDAT SCK CDCLK
    // (g1gate_p.v `lvl`), a moving pad is neither never nor always high.
    let mut hi = [0u8; 5];
    for k in 0..PAD_READS as u16 {
        let w = if k & 1 != 0 { LV1_CDCLK } else { 0 } | if k & 2 != 0 { LV1_SCK } else { 0 } | if k < 32 { LV1_LRCK } else { 0 } | 0x8007;
        pad_tally(&mut hi, w);
    }
    assert_eq!(hi, [32, 32, 0, 32, 0]);
    assert!(pad_moves(hi[0]) && pad_moves(hi[1]) && pad_moves(hi[3]) && !pad_moves(hi[2]) && !pad_moves(hi[4]));
    assert!(!pad_moves(PAD_READS) && pad_moves(1) && pad_moves(PAD_READS - 1));
    assert_eq!((LV1_CDCLK, LV1_SCK, LV1_SDAT, LV1_LRCK, LV1_EMPH), (0x08, 0x10, 0x20, 0x40, 0x80));
    assert_eq!(audio_status(Au::Standby), 0x15);
    let t = HTrk { no: 2, ctrl: 0, ss: 2352, lba: 450, count: 300, ..HTRK0 };
    assert!(is_audio(&t) && !is_audio(&HTrk { ctrl: 4, ..t }) && !is_audio(&HTrk { ss: 2048, ..t }));
}

// ---- a port of the firmware's pump (`mcu/netgd/src/b4_cdda.rs`) ---------------------------------------

/// The byte of track `ti`'s stored audio at `foff` (a pattern, no disc data).
fn pat(ti: usize, foff: u32) -> u8 {
    (foff.wrapping_mul(2_654_435_761).wrapping_add(ti as u32 * 97) >> 13) as u8
}
/// `b4_cdda.rs`'s state and the card / FPGA it talks to, on the host: the
/// same statements as `feed` / `produce` / `account` / `pump` / `restart` /
/// `halt` (ring wrap, the one-block cache, `PUMP_BLOCKS`), a card whose
/// track files start at `base[ti]` bytes into a block (a CDI's odd
/// `file_offset`), and `hw/cdda.py`'s FIFO with its prefetched pair.
struct Port<'a> {
    hd: &'a HDisc,
    base: [u32; 8],
    pl: Play,
    d: h::Drv,
    prep: u8,
    poff: u32,
    pdone: bool,
    head: u32,
    tail: u32,
    last: u32,
    armed: bool,
    blk: u32,
    ablk: [u8; 512],
    ring: Vec<u8>,
    // The FPGA.
    fifo: std::collections::VecDeque<u16>,
    enable: bool,
    pair: Option<(u16, u16)>,
    uf: u32,
    /// Bytes the Dreamcast heard since the last (re)start, and all of them.
    heard: Vec<u8>,
    n_blk: u32,
    /// Frames a card block read lasts (the FPGA plays on meanwhile), and
    /// the frames spent so.
    read_frames: u32,
    spent: u64,
}
impl<'a> Port<'a> {
    fn new(hd: &'a HDisc, base: [u32; 8]) -> Self {
        Port {
            hd,
            base,
            pl: PLAY0,
            d: drv_gd(),
            prep: 0,
            poff: 0,
            pdone: true,
            head: 0,
            tail: 0,
            last: 0,
            armed: false,
            blk: u32::MAX,
            ablk: [0; 512],
            ring: vec![0xEE; RING_BYTES as usize],
            fifo: Default::default(),
            enable: false,
            pair: None,
            uf: 0,
            heard: vec![],
            n_blk: 0,
            read_frames: 0,
            spent: 0,
        }
    }
    // -- the FPGA (hw/cdda.py) --
    fn ctrl(&mut self, w: u16) {
        self.enable = w & CTRL_ENABLE != 0;
        if w & CTRL_FLUSH != 0 {
            self.fifo.clear();
        }
        if !self.enable {
            self.pair = None;
        }
    }
    fn push(&mut self, w: u16) {
        assert!(self.fifo.len() < FIFO_WORDS as usize, "FIFO overflow: a word lost, L / R swapped");
        self.fifo.push_back(w);
    }
    /// The prefetch (a few sync cycles after the conditions hold).
    fn prefetch(&mut self) {
        if self.enable && self.pair.is_none() && self.fifo.len() >= 2 {
            let l = self.fifo.pop_front().unwrap();
            let r = self.fifo.pop_front().unwrap();
            self.pair = Some((l, r));
        }
    }
    /// One 44.1 kHz frame start.
    fn frame(&mut self) {
        self.prefetch();
        match self.pair.take() {
            Some((l, r)) => {
                self.heard.extend_from_slice(&l.to_le_bytes());
                self.heard.extend_from_slice(&r.to_le_bytes());
            }
            None if self.enable => self.uf += 1,
            None => {}
        }
        self.prefetch();
    }
    // -- the card (b4_card.rs audio_at / audio_block) --
    fn audio_at(&self, ti: usize, foff: u32) -> (u32, u32) {
        let at = self.base[ti] + foff;
        ((ti as u32) << 24 | at / 512, at % 512)
    }
    fn audio_block(&mut self, lba: u32) {
        let ti = (lba >> 24) as usize;
        for i in 0..512u32 {
            let at = (lba & 0xFF_FFFF) * 512 + i;
            self.ablk[i as usize] = if at >= self.base[ti] { pat(ti, at - self.base[ti]) } else { 0x55 };
        }
        self.n_blk += 1;
        for _ in 0..self.read_frames {
            self.frame();
        }
        self.spent += self.read_frames as u64;
    }
    // -- b4_cdda.rs --
    fn level(&self) -> u32 {
        self.fifo.len() as u32
    }
    fn account(&mut self) -> u32 {
        let lv = self.level();
        let cons = consumed(self.tail, lv);
        let delta = cons.wrapping_sub(self.last);
        if delta != 0 && (delta as i32) > 0 {
            let lap = self.pl.lap();
            step(&mut self.pl.rep, &mut self.pl.out, lap, delta);
            self.last = cons;
        }
        lv
    }
    fn feed(&mut self) -> u32 {
        let lv = self.level();
        let room = FILL_WORDS.saturating_sub(lv);
        let have = self.head.wrapping_sub(self.tail) / 2;
        let n = room.min(have);
        for _ in 0..n {
            let i = self.tail as usize % RING_BYTES as usize;
            let w = u16::from_le_bytes([self.ring[i], self.ring[i + 1]]);
            self.push(w);
            self.tail = self.tail.wrapping_add(2);
        }
        if !self.armed && arm_now(lv + n, self.pdone && self.head == self.tail) {
            self.ctrl(CTRL_ENABLE | CTRL_CLEAR_UF);
            self.armed = true;
        }
        lv + n
    }
    fn produce(&mut self) -> bool {
        let lap = self.pl.lap();
        let mut read = false;
        while !self.pdone {
            let used = self.head.wrapping_sub(self.tail);
            let free = RING_BYTES - used.min(RING_BYTES);
            if free == 0 {
                break;
            }
            let idx = self.head as usize % RING_BYTES as usize;
            let contig = RING_BYTES - idx as u32;
            let k = match src(self.hd, self.pl.start, lap, self.poff) {
                Src::Zero(n) => {
                    let k = n.min(free).min(contig);
                    self.ring[idx..idx + k as usize].fill(0);
                    k
                }
                Src::File { ti, foff, n } => {
                    let (lba, bo) = self.audio_at(ti, foff);
                    if self.blk != lba {
                        if read {
                            break;
                        }
                        self.audio_block(lba);
                        self.blk = lba;
                        read = true;
                    }
                    let k = n.min(512 - bo).min(free).min(contig);
                    self.ring[idx..idx + k as usize].copy_from_slice(&self.ablk[bo as usize..(bo + k) as usize]);
                    k
                }
            };
            assert!(k != 0);
            self.head = self.head.wrapping_add(k);
            step(&mut self.prep, &mut self.poff, lap, k);
            self.pdone = self.poff >= lap && self.prep == 0;
        }
        read
    }
    /// True: finished.
    fn pump(&mut self) -> bool {
        if self.pl.au != Au::Playing {
            return false;
        }
        self.feed();
        for _ in 0..PUMP_BLOCKS {
            let read = self.produce();
            let lv = self.feed();
            if !read || lv >= LOW_WORDS {
                break;
            }
        }
        let lv = self.account();
        if self.pdone && self.head == self.tail && lv == 0 {
            self.halt();
            finish(&mut self.pl, &mut self.d);
            return true;
        }
        false
    }
    fn restart(&mut self) {
        self.ctrl(CTRL_CLEAR_UF | CTRL_FLUSH);
        self.pl.out = frame_floor(self.pl.out);
        self.prep = self.pl.rep;
        self.poff = self.pl.out;
        self.pdone = self.pl.done();
        (self.head, self.tail, self.last) = (0, 0, 0);
        self.armed = false;
        self.blk = u32::MAX;
    }
    fn halt(&mut self) {
        self.ctrl(CTRL_CLEAR_UF | CTRL_FLUSH);
        self.armed = false;
        (self.head, self.tail, self.last) = (0, 0, 0);
        self.pl.out = frame_floor(self.pl.out);
    }
    /// `b4_srv.rs` `serve` for a CD_PLAY / CD_SEEK packet.
    fn cmd(&mut self, p: &[u8; 12]) -> Ev {
        if self.pl.au == Au::Playing {
            self.account();
        }
        let (_, ev) = plan_au(&mut self.pl, &mut self.d, self.hd, h::PACKET, p).unwrap();
        match ev {
            Ev::None => {}
            Ev::Start | Ev::Resume => self.restart(),
            Ev::Pause | Ev::Stop => self.halt(),
        }
        ev
    }
}
/// The stream a play of `[start, end)` from byte `off` of a lap with `rep`
/// repeats owed sends, `n` bytes of it.
fn expect(hd: &HDisc, start: u32, end: u32, mut rep: u8, mut off: u32, n: usize) -> Vec<u8> {
    let lap = (end - start) * SEC;
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        if off >= lap {
            assert!(rep != 0, "past the play's end");
            if rep != REP_FOREVER {
                rep -= 1;
            }
            off = 0;
        }
        let fad = start + off / SEC;
        v.push(match hd.index_at(fad) {
            Some(i) if is_audio(&hd.t[i]) => pat(i, (fad - hd.t[i].fad()) * SEC + off % SEC),
            _ => 0,
        });
        off += 1;
    }
    v
}

/// The firmware's pump, statement for statement, against the FIFO of
/// `hw/cdda.py`: pumps at irregular times (0 .. 4 ms apart: two blocks a pump are 5.8 ms
/// of audio, the tolerance of a busy service loop; see `pump_gaps`), pauses and resumes at random points, a seek, repeats, an
/// odd file base. Every stretch between a (re)start and the next halt must
/// be exactly the play's bytes from the reported position (whole frames, L
/// first), a resume may lose at most the frame the FPGA had prefetched, no
/// frame is ever silent, the FIFO never overflows, and the play finishes at
/// the end of the last lap having sent all of it.
#[test]
fn pump_port() {
    let (gd, _) = disc();
    let cd = cdi_audio();
    let mut seed = 0x1234_5678u32;
    let mut rnd = |m: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % m
    };
    // (disc, file bases, start, end, repeats)
    let cases: [(&HDisc, [u32; 8], u32, u32, u8); 5] = [
        (&gd, [0; 8], 45_920, 46_090, 1),             // T4's end, T5's pregap, T5
        (&gd, [0; 8], 598, 640, 2),                   // a data track's end into T2
        (&gd, [0; 8], 45_332, 45_340, 15),            // forever (cut by the test)
        (&cd, [0, 0x15_0001, 0, 0, 0, 0, 0, 0], 1_640, 1_830, 1), // T1's end, the gap, T2 at an odd file offset
        (&cd, [0x12B, 0x12B + 1650 * SEC, 0, 0, 0, 0, 0, 0], 150, 190, 3),
    ];
    for (hd, base, start, end, rep) in cases {
        let mut p = Port::new(hd, base);
        // A CMD17 of 0.6 ms (26 frames).
        p.read_frames = 26;
        assert_eq!(p.cmd(&play_fad(start, end, rep)), Ev::Start);
        // The lap being played (a seek moves its start) and the position
        // the running stretch began at.
        let mut cur = start;
        let mut lap = (end - start) * SEC;
        let (mut s_rep, mut s_off) = (p.pl.rep, 0u32);
        let mut total_heard = 0u64;
        let mut frames = 0u64; // 44.1 kHz frames since t = 0
        let mut t_us = 0u64;
        let mut finished = false;
        let mut pauses = 0;
        // Close a stretch: what was heard is the stream from (s_rep, s_off).
        let check = |p: &mut Port, cur: u32, s_rep: u8, s_off: u32, total: &mut u64| {
            let n = p.heard.len();
            assert_eq!(n % 4, 0);
            let want = expect(hd, cur, p.pl.end, s_rep, s_off, n);
            let bad = p.heard.iter().zip(&want).position(|(a, b)| a != b);
            assert!(bad.is_none(), "stretch from rep {s_rep} off {s_off}: {n} bytes, differs at {bad:?}");
            *total += n as u64;
            p.heard.clear();
        };
        for round in 0..400_000u32 {
            // The next pump 0 .. 4 ms on (mostly 1 ms).
            let dt = if rnd(8) == 0 { rnd(4_000) } else { 1_000 } as u64;
            t_us += dt;
            let f = t_us * 441 / 10_000;
            // Frames after the stream's last (FIFO and ring empty, the
            // pump about to see it) are silent by right, not underflows.
            let (uf0, tail_end) = (p.uf, p.pdone && p.head == p.tail);
            while frames < f {
                p.frame();
                frames += 1;
            }
            if tail_end && p.fifo.is_empty() {
                p.uf = uf0;
            }
            let spent0 = p.spent;
            let fin = p.pump();
            // The card reads' time (their frames went out inside the pump).
            frames += p.spent - spent0;
            t_us += (p.spent - spent0) * 10_000 / 441 + 1;
            if fin {
                finished = true;
                break;
            }
            if p.pl.au == Au::Playing {
                assert!(p.pl.fad() >= p.pl.start && p.pl.fad() < p.pl.end);
            }
            // A pause and a resume now and then; a seek once.
            if p.pl.au == Au::Playing && rnd(300) == 0 && pauses < 40 {
                pauses += 1;
                let heard = p.heard.len() as u32;
                let seek = pauses == 7;
                let ev = if seek {
                    let f = start + (end - start) / 2;
                    p.cmd(&pkt(&[0x21, PT_FAD, (f >> 16) as u8, (f >> 8) as u8, f as u8]))
                } else {
                    p.cmd(&pkt(&[0x21, PT_PAUSE]))
                };
                assert_eq!(ev, Ev::Pause);
                check(&mut p, cur, s_rep, s_off, &mut total_heard);
                if seek {
                    assert_eq!((p.pl.start, p.pl.out), (start + (end - start) / 2, 0));
                    cur = p.pl.start;
                    lap = p.pl.lap();
                } else {
                    // The reported position: what was heard, or one
                    // prefetched frame more (dropped by the pause).
                    let (mut r, mut o) = (s_rep, s_off);
                    step(&mut r, &mut o, lap, heard);
                    let (mut r4, mut o4) = (r, o);
                    step(&mut r4, &mut o4, lap, 4);
                    assert!((p.pl.rep, p.pl.out) == (r, o) || (p.pl.rep, p.pl.out) == (r4, o4), "pause position");
                }
                assert_eq!(p.d.drv, h::DRIVE_PAUSE);
                // Silence while paused, no underflow counted.
                for _ in 0..rnd(500) {
                    p.frame();
                }
                assert!(p.heard.is_empty() && p.uf == 0);
                if p.pl.done() {
                    break;
                }
                assert_eq!(p.cmd(&pkt(&[0x20, PT_RESUME])), Ev::Resume);
                (s_rep, s_off) = (p.pl.rep, p.pl.out);
            }
            if rep == REP_FOREVER && round > 20_000 {
                assert_eq!(p.cmd(&pkt(&[0x21, PT_STOP])), Ev::Stop);
                check(&mut p, cur, s_rep, s_off, &mut total_heard);
                assert!(total_heard > 15 * 8 * SEC as u64);
                break;
            }
        }
        assert_eq!(p.uf, 0, "an underflow with pumps at most 4 ms apart");
        if rep != REP_FOREVER && finished {
            check(&mut p, cur, s_rep, s_off, &mut total_heard);
            assert_eq!((p.pl.au, p.d.drv, p.pl.fad()), (Au::Finished, h::DRIVE_PAUSE, p.pl.end - 1));
            if pauses < 7 {
                // No seek: everything but the frames the pauses dropped.
                let all = lap as u64 * (rep as u64 + 1);
                assert!(total_heard <= all && total_heard + 4 * pauses as u64 >= all, "{total_heard} of {all}");
            }
        }
        assert!(finished || rep == REP_FOREVER || p.pl.done());
        assert!(p.n_blk > 0);
    }
}

// ---- b6v4: the serial format sweep ---------------------------------------------------------------------

#[test]
fn fmt_order_fields() {
    assert_eq!(fmt_order([0, 1, 2, 3]), 0, "the identity is v55p's balls");
    // SCK's ball carries LRCK, LRCK's ball SCK (the value fpga/v55q-ep2c5's tb writes).
    assert_eq!(fmt_order([2, 1, 0, 3]), 0x2200);
    // EMPH's ball carries SCK, SCK's ball EMPH (cdda.py's `fmt_sel((3, 1, 2, 0))`).
    assert_eq!(fmt_order([3, 1, 2, 0]), 0xC300);
    for a in 0..4u8 {
        for b in 0..4u8 {
            for c in 0..4u8 {
                for d in 0..4u8 {
                    let v = fmt_order([a, b, c, d]);
                    assert_eq!(v & 0xFF, 0);
                    assert_eq!(fmt_balls(v), [a, b, c, d]);
                }
            }
        }
    }
}

#[test]
fn fmt_table_shape() {
    let t = &FMT_TABLE;
    assert_eq!(t.len(), 84);
    // Step 0 is v55p's stream; the next ones the likely fixes, v55p's balls.
    assert_eq!(&t[..8], &[0x0000, 0x0001, 0x0006, 0x0002, 0x0005, 0x0003, 0x0007, 0x0004]);
    for i in 0..8 {
        assert_eq!(t[8 + i], t[i] | FMT_SCK_INV);
    }
    assert_eq!(&t[16..20], &[0x0020, 0x0021, 0x0026, 0x0023]);
    assert_eq!(&t[20..24], &[0x0010, 0x0011, 0x0016, 0x0013]);
    assert_eq!(&t[24..28], &[0x0040, 0x0041, 0x0080, 0x0081]);
    // Anchors psmodel.py's mirror (`fmt_table_b6`) is tested against too.
    assert_eq!((t[28], t[47], t[48], t[83]), (0x3C20, 0x2223, 0x5020, 0xFF21));
    // No value twice; every one a real order of the four signals.
    for (i, &a) in t.iter().enumerate() {
        assert!(!t[..i].contains(&a), "step {i} repeats 0x{a:04x}");
        let mut seen = [false; 4];
        for s in fmt_balls(a) {
            seen[s as usize] = true;
        }
        assert_eq!(seen, [true; 4], "step {i}: 0x{a:04x} is not an order");
        // Only the steps before 28 keep v55p's balls; the rest play the tone.
        assert_eq!(a & 0xFF00 == 0, i < 28, "step {i}");
        if i >= 28 {
            assert_ne!(a & FMT_TONE, 0, "step {i}");
            assert_eq!(a & (FMT_EMPH_HI | FMT_EMPH_Z | FMT_LSB | FMT_SCK_INV), 0, "step {i}");
        }
        // 28..47 keep EMPH on its ball, 48..83 move it.
        if i >= 28 {
            assert_eq!(fmt_balls(a)[3] == SIG_EMPH, i < 48, "step {i}");
        }
    }
    // All 23 other orders appear, each with v55p's format and the left-justified one.
    let mut orders = std::collections::BTreeSet::new();
    for &a in &t[28..] {
        orders.insert(fmt_balls(a));
        let base = a & 0xFF00;
        assert!(t.contains(&(base | FMT_TONE | FMT_RJ)) && t.contains(&(base | FMT_TONE | FMT_LJ)));
    }
    assert_eq!(orders.len(), 23);
}

#[test]
fn fmt_step_clock() {
    assert_eq!(FMT_STEP_BYTES, 705_600);
    assert_eq!(fmt_step(0, 0), 0);
    assert_eq!(fmt_step(0, FMT_STEP_BYTES - 4), 0);
    assert_eq!(fmt_step(0, FMT_STEP_BYTES), 1);
    assert_eq!(fmt_step(0, 83 * FMT_STEP_BYTES + 100), 83);
    assert_eq!(fmt_step(0, 84 * FMT_STEP_BYTES), 0, "round again");
    assert_eq!(fmt_step(28, 0), 28);
    assert_eq!(fmt_step(80, 5 * FMT_STEP_BYTES), 1);
    // A second of audio is 176400 bytes: second 17 of a play is step 4.
    assert_eq!(fmt_step(0, 17 * 176_400), 4);
}

/// b6v7: with v55r the default is 0 (the core's reset value, every ball its
/// own signal); v55q's HW-verified 0x0500 (2026-12-02) is kept as `FMT_V55Q`.
#[test]
fn fmt_default_b6v7() {
    assert_eq!(FMT_DEFAULT, 0x0000);
    assert_eq!(fmt_balls(FMT_DEFAULT), [SIG_SCK, SIG_SDAT, SIG_LRCK, SIG_EMPH], "v55r: every ball its own");
    assert_eq!(FMT_V55Q, 0x0500);
    assert_eq!(fmt_balls(FMT_V55Q), [SIG_SDAT, SIG_SCK, SIG_LRCK, SIG_EMPH], "v55q: SCK / SDAT swapped");
    // v55r's A3 / B3 swap composed with FMT_DEFAULT is v55q with FMT_V55Q:
    // A3 (v55q's "SCK ball") gets SDAT, B3 gets SCK either way.
    let v55r_wrap = [1usize, 0, 2, 3];
    let r = fmt_balls(FMT_DEFAULT);
    let q = fmt_balls(FMT_V55Q);
    for ball in 0..4 {
        assert_eq!(r[v55r_wrap[ball]], q[ball], "ball {ball}");
    }
    for code in [FMT_DEFAULT, FMT_V55Q] {
        assert_eq!(code & 3, FMT_RJ);
        let flags = FMT_LRCK_INV | FMT_SCK_INV | FMT_LSB | FMT_TONE | FMT_EMPH_HI | FMT_EMPH_Z;
        assert_eq!(code & flags, 0, "no inversion, MSB first, FIFO samples, EMPH low");
    }
    // The sweep tried 0x0500 with the FPGA tone (one of its ball orders).
    assert!(FMT_TABLE.contains(&(FMT_V55Q | FMT_TONE)));
    // No sweep, no pin: the same value at the bring-up and every CD_PLAY,
    // whatever step / start the caller passes.
    for idx in 0..=255u8 {
        assert_eq!(fmt_code(None, false, idx), FMT_DEFAULT);
    }
    assert!(fmt_fixed(None, false));
    // The sweep only when asked for; a pin wins over both.
    for idx in 0..FMT_STEPS as u8 {
        assert_eq!(fmt_code(None, true, idx), FMT_TABLE[idx as usize]);
    }
    assert_eq!(fmt_code(None, true, FMT_STEPS as u8), FMT_TABLE[0], "round again");
    assert!(!fmt_fixed(None, true));
    for sweep in [false, true] {
        assert_eq!(fmt_code(Some(0x0020), sweep, 7), 0x0020);
        assert!(fmt_fixed(Some(0x0020), sweep));
    }
}

/// The table for the report (cargo test -- --nocapture fmt_table_print).
#[test]
fn fmt_table_print() {
    let sig = ["SCK", "SDAT", "LRCK", "EMPH"];
    for (i, &a) in FMT_TABLE.iter().enumerate() {
        let j = ["RJ", "LJ", "I2S", "S16"][(a & 3) as usize];
        let o = fmt_balls(a);
        println!(
            "{:3} {:4}-{:<4} 0x{:04x} {}{}{}{}{}{}{} balls SCK={} SDAT={} LRCK={} EMPH={}",
            i,
            i as u32 * FMT_STEP_S,
            (i as u32 + 1) * FMT_STEP_S,
            a,
            j,
            if a & FMT_LRCK_INV != 0 { " lrck-inv" } else { "" },
            if a & FMT_SCK_INV != 0 { " sck-inv" } else { "" },
            if a & FMT_LSB != 0 { " lsb-first" } else { "" },
            if a & FMT_TONE != 0 { " TONE" } else { "" },
            if a & FMT_EMPH_HI != 0 { " emph-high" } else { "" },
            if a & FMT_EMPH_Z != 0 { " emph-z" } else { "" },
            sig[o[0] as usize],
            sig[o[1] as usize],
            sig[o[2] as usize],
            sig[o[3] as usize],
        );
    }
}
