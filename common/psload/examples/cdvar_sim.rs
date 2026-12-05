//! What a b4 firmware sends for a CD_READ of a GDI / CDI on disk, from the
//! pure logic it runs (`psload::cdrd`: the plan, the first sector's form,
//! the raw sector's place and made-up header, the stream's pieces; the
//! stored sector read as `b7::gather` would, from the track file):
//!
//!     cargo run --example cdvar_sim -- IMAGE(.gdi|.cdi) CASES
//!
//! CASES: lines `name dma(0|1) byte_count 24-hex-digit-packet`. Output: one
//! line each, `name ok len=N crc=XXXXXXXX` or `name check sense=KKAAQQ`.
//! `tools/mksdcard/tests/test_cdvar.py` compares it with the expectations
//! of `cdvar_cases.py` (written from the specification, in Python).

use discimg::{cdi, gdi, TrackDesc};
use psload::cdrd::*;
use psload::run6h::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

struct Img {
    hd: HDisc,
    /// Per track: its file, the byte offset of its first stored sector.
    files: Vec<(PathBuf, u64)>,
}

fn load(path: &str) -> Img {
    let p = Path::new(path);
    let dir = p.parent().unwrap_or(Path::new("."));
    let mut files = Vec::new();
    if path.to_ascii_lowercase().ends_with(".gdi") {
        let mut hd = HDISC0;
        for t in gdi::parse_vec(&std::fs::read(p).expect("read gdi")).expect("gdi parses").iter() {
            let f = dir.join(t.filename.as_str());
            let size = std::fs::metadata(&f).expect("track file").len() as u32;
            hd.push(HTrk { no: t.number, ctrl: t.ctrl, ss: t.sector_size, lba: t.start_lba, count: size / t.sector_size as u32, ..HTRK0 })
                .expect("track");
            files.push((f, 0));
        }
        return Img { hd, files };
    }
    let mut f = File::open(p).expect("open cdi");
    let len = f.metadata().unwrap().len() as u32;
    let mut sink = discimg::VecSink::new();
    let info = cdi::parse_info(
        len,
        |off, buf| {
            f.seek(SeekFrom::Start(off as u64)).map_err(|_| ())?;
            f.read_exact(buf).map_err(|_| ())
        },
        &mut sink,
    )
    .expect("cdi parses");
    let mut hd = hdisc_cdi(info.sessions, info.boot_track);
    for t in sink.0.iter() {
        let t: &TrackDesc = t;
        hd.push(HTrk::cd(t.number, t.ctrl, t.sector_size, t.start_lba, t.sector_count, t.mode, t.session)).expect("track");
        files.push((p.to_path_buf(), t.file_offset as u64));
    }
    Img { hd, files }
}

/// The raw sector of `fad` for read `x`, as `b4_card::var_load` holds it.
fn raw(img: &Img, x: &VRd, fad: u32) -> Vec<u8> {
    let t = img.hd.t[x.ti as usize];
    let mut r = vec![0xA5u8; VR_BYTES as usize];
    if fad < t.fad() {
        r[..RAW as usize].fill(0);
        return r;
    }
    let (path, base) = &img.files[x.ti as usize];
    let at = canon_at(t.ss, t.tmode()) as usize;
    let mut f = File::open(path).expect("track file");
    f.seek(SeekFrom::Start(base + (fad - t.fad()) as u64 * t.ss as u64)).unwrap();
    f.read_exact(&mut r[at..at + t.ss as usize]).expect("stored sector");
    canon(&mut r, t.ss, t.tmode(), fad);
    r
}

/// `rd`'s read: the 2048 user bytes at `run6h::locate` of each sector.
fn plain(img: &Img, fad: u32, n: u32) -> Vec<u8> {
    let mut o = Vec::new();
    for s in fad..fad + n {
        let (ti, off) = locate(&img.hd, s).expect("in a track");
        let (path, base) = &img.files[ti];
        let mut f = File::open(path).unwrap();
        f.seek(SeekFrom::Start(base + off as u64)).unwrap();
        let mut b = [0u8; 2048];
        f.read_exact(&mut b).unwrap();
        o.extend_from_slice(&b);
    }
    o
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 3 {
        eprintln!("usage: cdvar_sim IMAGE(.gdi|.cdi) CASES");
        std::process::exit(2);
    }
    let img = load(&a[1]);
    for line in std::fs::read_to_string(&a[2]).expect("cases").lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() != 4 {
            continue;
        }
        let (dma, bc): (u8, u16) = (w[1].parse().unwrap(), w[2].parse().unwrap());
        let mut p = [0u8; 12];
        for (i, b) in p.iter_mut().enumerate() {
            *b = u8::from_str_radix(&w[3][2 * i..2 * i + 2], 16).unwrap();
        }
        let mut d = drv_new(eff_variant_hd(0, &img.hd));
        let mut act = plan_x(&mut d, &img.hd, 0, 0, PACKET, dma, bc, &p, 0);
        assert!(act_ok_x(&act), "{}: {act:?}", w[0]);
        // The firmware's `serve`: an untyped read of a Mode 2 track takes its first data sector's form.
        if let HAct::Var(x) = act {
            if x.fl & V_FORM != 0 {
                let f2 = x.zeros < x.cnt && form2_of(raw(&img, &x, x.fad + x.zeros)[18]);
                act = resolve(&x, f2);
            }
        }
        let out: Vec<u8> = match act {
            HAct::E2(Act::Done { st: ST_CHECK, .. }) => {
                println!("{} check sense={:02x}{:02x}{:02x}", w[0], d.sense[0], d.sense[1], d.sense[2]);
                continue;
            }
            HAct::E2(Act::Done { .. }) => Vec::new(),
            HAct::Dma { fad, cnt } => plain(&img, fad, cnt),
            HAct::E2(Act::Read { fad, cnt }) => plain(&img, fad, cnt as u32),
            HAct::Var(x) => {
                let mut o = vec![0u8; x.bytes() as usize];
                if x.dma() {
                    // Chunks of VCHUNK_WORDS, the last padded to a whole burst (not counted).
                    let (nw, mut done) = (x.words(), 0);
                    while done < nw {
                        let n = (nw - done).min(VCHUNK_WORDS);
                        pieces::<()>(&x, done * 2, n * 2, |i, so, k0, k| {
                            let r = raw(&img, &x, x.fad + i);
                            let at = (done * 2 + k0) as usize;
                            o[at..at + k as usize].copy_from_slice(&r[(x.off as u32 + so) as usize..][..k as usize]);
                            Ok(())
                        })
                        .unwrap();
                        done += n;
                        assert!(done < nw || (n + dma_pad_words(n)) % 16 == 0 && n + dma_pad_words(n) <= VCHUNK_WORDS);
                    }
                } else {
                    // DRQ blocks: to the sector's end, the byte count at most.
                    let mut pos = 0;
                    while pos < x.bytes() {
                        let (i, so, n) = x.pio_block(pos);
                        assert!(n >= 2 && n % 2 == 0 && n <= x.blk as u32);
                        let r = raw(&img, &x, x.fad + i);
                        o[pos as usize..(pos + n) as usize].copy_from_slice(&r[(x.off as u32 + so) as usize..][..n as usize]);
                        pos += n;
                    }
                }
                o
            }
            a => panic!("{}: {a:?}", w[0]),
        };
        println!("{} ok len={} crc={:08x}", w[0], out.len(), !psload::b7::crc_words(0xFFFF_FFFF, &out.chunks(2).map(|c| c[0] as u16 | (c[1] as u16) << 8).collect::<Vec<_>>()));
    }
}
