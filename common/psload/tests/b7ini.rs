//! `psload::b7ini` (b7v4): GDEMU.INI text through `gamecfg::ini` (the
//! firmware's parser, its bounded reader) into the window lengths, the
//! power-on folder and the Dreamcast reset's target.

use gamecfg::ini::Ini;
use psload::b4;
use psload::b7ini::*;

/// The firmware's path: a bounded read (`READ_MAX`, `LINE_MAX`), then the
/// conversion `ini_in`.
fn from_text(data: Option<&[u8]>) -> IniIn {
    let Some(data) = data else { return NO_INI };
    let lim = data.len().min(READ_MAX as usize);
    let cut = data.len() > lim;
    let mut buf = [0u8; LINE_MAX];
    let mut pos = 0;
    let (i, d) = Ini::parse_reader_diag(
        &mut buf,
        |b| {
            // 512-byte blocks, as the card hands them out.
            let n = b.len().min(512 - pos % 512).min(lim - pos);
            b[..n].copy_from_slice(&data[pos..pos + n]);
            pos += n;
            n
        },
        !cut,
    );
    assert!(d.bytes as usize == lim);
    ini_in(true, i.open_time_set, i.open_time, i.detect_time_set, i.detect_time, i.reset_goto)
}

fn win(build: (Option<u32>, Option<u32>), ini: &IniIn) -> (u32, u32) {
    let ((o, _), (d, _)) = window(build.0, build.1, ini);
    (o, d)
}

#[test]
fn no_file_is_b7v3() {
    let i = from_text(None);
    assert_eq!(i, NO_INI);
    assert_eq!(window(None, None, &i), ((500, Src::Stock), (250, Src::Stock)));
    // b7v3's build overrides still work.
    assert_eq!(window(Some(600), Some(300), &i), ((600, Src::Build), (300, Src::Build)));
    for build in 1..=99u16 {
        assert_eq!(boot(None, i.reset_goto, build), Boot { first: build, fallback: None, src: BootSrc::Build });
        assert_eq!(reset_target(true, i.reset_goto, BootSrc::Build), None);
    }
}

#[test]
fn file_without_keys_is_b7v3() {
    for t in [&b""[..], b"\r\n", b"# only a comment\n[GDEMU]\nimage_tests=1\nfoo=bar\n", b"\xEF\xBB\xBF\n"] {
        let i = from_text(Some(t));
        assert!(i.found);
        assert_eq!(win((None, None), &i), (500, 250));
        assert_eq!(boot(None, i.reset_goto, 1).first, 1);
        assert_eq!(reset_target(true, i.reset_goto, BootSrc::Build), None);
    }
}

#[test]
fn stock_records_window() {
    // R119 (GDmenu's template), R129, R135.
    let i = from_text(Some(b"open_time = 150\r\ndetect_time = 150\r\nreset_goto = 1\r\n"));
    assert_eq!(window(None, None, &i), ((150, Src::Ini), (150, Src::Ini)));
    let i = from_text(Some(b"open_time = 600\ndetect_time = 300\nreset_goto = 2\n"));
    assert_eq!(win((None, None), &i), (600, 300));
    let i = from_text(Some(b"reset_goto = 2\n"));
    assert_eq!(window(None, None, &i), ((500, Src::Stock), (250, Src::Stock)));
    // One key alone.
    let i = from_text(Some(b"detect_time=400\n"));
    assert_eq!(window(None, None, &i), ((500, Src::Stock), (400, Src::Ini)));
}

#[test]
fn window_clamps_and_build_wins() {
    let i = from_text(Some(b"open_time=1\ndetect_time=999999\n"));
    assert_eq!(win((None, None), &i), (150, 5000));
    let i = from_text(Some(b"open_time=-20\ndetect_time=abc\n"));
    assert_eq!(window(None, None, &i), ((150, Src::Ini), (250, Src::Stock)));
    // Build override beats the file, and is clamped too.
    let i = from_text(Some(b"open_time=700\ndetect_time=700\n"));
    assert_eq!(window(Some(0), None, &i), ((150, Src::Build), (700, Src::Ini)));
    assert_eq!(len_ms(Some(60_000), None, 500), (5000, Src::Build));
}

#[test]
fn boot_precedence() {
    // reset_goto names the power-on folder, the build's is the fallback.
    let i = from_text(Some(b"reset_goto=16\n"));
    assert_eq!(boot(None, i.reset_goto, 1), Boot { first: 16, fallback: Some(1), src: BootSrc::Ini });
    // Same as the build's: no second try.
    assert_eq!(boot(None, 1, 1), Boot { first: 1, fallback: None, src: BootSrc::Ini });
    // 0, absent, > 9999 (gamecfg: 0): the build's. B7 §2.5: 100..9999 are
    // folders (b7v4..b7v6 served 01..99 only).
    for t in [&b"reset_goto=0"[..], b"reset_goto=10000", b"reset_goto=x"] {
        let i = from_text(Some(t));
        assert_eq!(boot(None, i.reset_goto, 5), Boot { first: 5, fallback: None, src: BootSrc::Build }, "{t:?}");
        assert_eq!(reset_target(true, i.reset_goto, BootSrc::Build), None);
    }
    assert_eq!(boot(None, 99, 1).first, 99);
    for (t, n) in [(&b"reset_goto=100"[..], 100u16), (b"reset_goto=0150", 150), (b"reset_goto=9999", 9999)] {
        let i = from_text(Some(t));
        assert_eq!(boot(None, i.reset_goto, 5), Boot { first: n, fallback: Some(5), src: BootSrc::Ini }, "{t:?}");
        assert_eq!(reset_target(true, i.reset_goto, BootSrc::Build), Some(n));
    }
    // GPBR5's explicit folder wins and has no fallback; GPBR5 with folder 0
    // is the build's folder (and reset_goto still applies).
    let w12 = b4::HOST_MAGIC | 12;
    assert_eq!(host_dir(w12), Some(12));
    assert_eq!(boot(host_dir(w12), 16, b4::cfg(w12, 1).dir), Boot { first: 12, fallback: None, src: BootSrc::Host });
    let w0 = b4::HOST_MAGIC | b4::HOST_T2;
    assert_eq!(host_dir(w0), None);
    assert_eq!(boot(host_dir(w0), 16, b4::cfg(w0, 3).dir), Boot { first: 16, fallback: Some(3), src: BootSrc::Ini });
    // Not an override word (power-on 0, junk, unknown bits); B7 §2.5: the
    // field's 100..127 are folders.
    assert_eq!(host_dir(b4::HOST_MAGIC | 100), Some(100));
    for w in [0u32, 0xDEAD_BEEF, b4::HOST_MAGIC | 1 << 20] {
        assert_eq!(host_dir(w), None, "0x{w:08x}");
    }
}

#[test]
fn boot_never_empty_because_of_the_file() {
    let b = boot(None, 7, 1);
    // 07 does not mount: 01 does.
    let mut tried = Vec::new();
    assert_eq!(boot_mount(&b, |n| { tried.push(n); n == 1 }), Some((1, true)));
    assert_eq!(tried, [7, 1]);
    // 07 mounts: no second read.
    let mut tried = Vec::new();
    assert_eq!(boot_mount(&b, |n| { tried.push(n); true }), Some((7, false)));
    assert_eq!(tried, [7]);
    // Neither: the caller's escape (as before b7v4 when 01 is bad).
    assert_eq!(boot_mount(&b, |_| false), None);
    // No fallback (GPBR5, or reset_goto = the build's folder): one try.
    let mut n_try = 0;
    assert_eq!(boot_mount(&boot(Some(12), 7, 1), |_| { n_try += 1; false }), None);
    assert_eq!(n_try, 1);
}

#[test]
fn dc_reset_target() {
    // Armed only with the build switch, a usable reset_goto, a boot not
    // chosen by GPBR5.
    assert_eq!(reset_target(true, 1, BootSrc::Ini), Some(1));
    assert_eq!(reset_target(true, 1, BootSrc::Build), Some(1));
    assert_eq!(reset_target(false, 1, BootSrc::Ini), None);
    assert_eq!(reset_target(true, 1, BootSrc::Host), None);
    assert_eq!(reset_target(true, 0, BootSrc::Build), None);
    assert_eq!(reset_target(true, 150, BootSrc::Build), Some(150));
    assert_eq!(reset_target(true, 10_000, BootSrc::Build), None);
    // Already there: nothing; elsewhere, or empty there: switch.
    assert_eq!(reset_act(Some(1), 1, false), RstAct::Same);
    assert_eq!(reset_act(Some(1), 16, false), RstAct::Go(1));
    assert_eq!(reset_act(Some(1), 1, true), RstAct::Go(1));
    assert_eq!(reset_act(None, 16, false), RstAct::Off);
}

#[test]
fn any_content_is_safe() {
    // Big files (cut at READ_MAX, a cut last line dropped), binary junk,
    // lines longer than the buffer: never a panic, values in range.
    let mut big = Vec::new();
    while big.len() < READ_MAX as usize - 6 {
        big.extend_from_slice(b"# padding padding padding\r\n");
    }
    big.truncate(READ_MAX as usize - 6);
    big.extend_from_slice(b"reset_goto=12\n"); // cut inside: "reset_" ...
    let i = from_text(Some(&big));
    assert_eq!(i.reset_goto, 0, "a cut line is dropped, not read as a shorter number");
    let mut big2 = Vec::new();
    while big2.len() + 27 <= READ_MAX as usize - 14 {
        big2.extend_from_slice(b"# padding padding padding\r\n");
    }
    big2.resize(READ_MAX as usize - 14, b'\n');
    big2.extend_from_slice(b"reset_goto=12\n"); // ends exactly at READ_MAX
    big2.extend_from_slice(&[b'x'; 5000]);
    assert_eq!(from_text(Some(&big2)).reset_goto, 12);
    let mut long = vec![b'A'; 3000];
    long.extend_from_slice(b"\nopen_time=700\n");
    assert_eq!(from_text(Some(&long)).open_ms, Some(700));
    let mut x = 7u32;
    for len in [1usize, 100, 511, 512, 513, 4096, 9000] {
        let data: Vec<u8> = (0..len)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as u8
            })
            .collect();
        let i = from_text(Some(&data));
        let ((o, _), (d, _)) = window(None, None, &i);
        assert!((TIME_MIN..=TIME_MAX).contains(&o) && (TIME_MIN..=TIME_MAX).contains(&d));
        assert!(boot(None, i.reset_goto, 1).first >= 1);
    }
}

#[test]
fn flash_word_bits() {
    assert_eq!(fr_ini(false, false, false, false, 0), 0);
    assert_eq!(fr_ini(true, true, true, true, 3), 0xF << 24 | 3 << 28);
    assert_eq!(fr_ini(true, false, false, false, 99) >> 28, 15);
    // b7v3's bits stay below 24.
    assert_eq!(psload::b7sw::fr_btn_sw(63, 0x7F, true) >> 24, 0);
}

/// R242: the host's `52 82` handoff reset does not go back to `reset_goto`.
#[test]
fn rst_skip_after_host_switch() {
    let g = Some(1u16);
    // inside the window (the fall right after, and just before its end)
    assert!(rst_skip(g, Some(1_000), 1_000));
    assert!(rst_skip(g, Some(1_000), 1_900));
    assert!(rst_skip(g, Some(1_000), 1_000 + GD_GRACE_MS - 1));
    // outside
    assert!(!rst_skip(g, Some(1_000), 1_000 + GD_GRACE_MS));
    assert!(!rst_skip(g, Some(1_000), 600_000));
    // the ms counter wraps between the switch and the fall
    assert!(rst_skip(g, Some(u32::MAX - 999), 3_000));
    assert!(!rst_skip(g, Some(u32::MAX - 999), GD_GRACE_MS));
    // the second reset: the first fall cleared the mark
    assert!(!rst_skip(g, None, 1_500));
    // no host switch this boot
    assert!(!rst_skip(g, None, 0));
    // reset_goto not armed: nothing to skip
    assert!(!rst_skip(None, Some(1_000), 1_500));
    assert!(!rst_skip(None, None, 1_500));
}
