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
    // Standby: exactly run6h's (GET_SCD E2's zeros, 0x15).
    let pl = PLAY0;
    for (gen, p) in [(h::GEN_STAT, stat), (h::GEN_SCD, scd1), (h::GEN_SCD, pkt(&[0x40, 0, 0, 0, 100])), (h::GEN_SES, pkt(&[0x15, 0, 0, 0, 6]))] {
        let (mut a, mut b) = ([0u8; h::REPLY_MAX], [0u8; h::REPLY_MAX]);
        let na = reply_c(&pl, &d, &hd, gen, &p, &mut a);
        let nb = h::reply_h(&d, &hd, gen, &p, &mut b);
        assert_eq!(a[..na], b[..nb]);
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
    assert!(psload::b4::grp_ok_pa(psload::b4::GRP_BASE | GRP_AUDIO, false, true));
    assert!(!psload::b4::grp_ok_pa(psload::b4::GRP_BASE | GRP_AUDIO, false, false));
    assert!(!psload::b4::grp_ok_p(psload::b4::GRP_BASE | GRP_AUDIO, false));
    assert!(psload::b4::grp_ok_p(psload::b4::GRP_BASE | psload::b4::GRP_DMARQ, true));
    assert_eq!(audio_status(Au::Standby), 0x15);
    let t = HTrk { no: 2, ctrl: 0, ss: 2352, lba: 450, count: 300, ..HTRK0 };
    assert!(is_audio(&t) && !is_audio(&HTrk { ctrl: 4, ..t }) && !is_audio(&HTrk { ss: 2048, ..t }));
}
