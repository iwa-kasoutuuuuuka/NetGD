//! Compress the FPGA bitstream into the firmware image.
//!
//! Which bitstream depends on the board feature: the Cyclone II `.rbf` for
//! `board-v55`, the AG16K `.rbf` for `board-v60` (optional -- see `RBF_V60`).
//! What follows was written for the Cyclone II.
//!
//! The .rbf is already Quartus-compressed about 2:1 (the EP2C5's raw
//! configuration stream is 158,224 bytes), but it is still the single
//! largest thing in flash. Running LZMA over it takes it from ~73.8 KB to
//! ~49.6 KB; `main_task` unpacks it through the `lzma` crate on the fly while
//! clocking it into the FPGA, so the decompressed form never exists anywhere.
//!
//! Quartus compression stays *on* deliberately. Turning it off and letting
//! LZMA work on the raw stream lands about 5 KB smaller, but then the passive
//! serial stream we bit-bang doubles in length (590 kbit -> 1.27 Mbit), and
//! FPGA-ready time is the one thing `main_task` is built around: the board is
//! powered by the Dreamcast, and every millisecond before the FPGA is alive is
//! a millisecond the console sees a dead GD-ROM bus.
//!
//! Compression is done by shelling out to `xz` rather than pulling in an
//! encoder crate: the decoder is fixed to `lc=0 lp=0 pb=0` with a 4 KiB
//! dictionary, and those have to agree exactly on both sides.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Must match `lzma::DICT_SIZE` and the constants baked into the decoder.
const XZ_FILTER: &str = "preset=9e,dict=4KiB,lc=0,lp=0,pb=0";

/// board-v55 (Cyclone II). Required: a missing file fails the build.
const RBF_V55: &str = "../../fpga/Quartus/output_files/OpenGDEMU.rbf";

/// board-v60 (AG16K). Optional: until the first AG16K bitstream exists the
/// firmware is built without one and the loader reports `NoBitstream` at
/// boot. Must be the `.rbf` (bit 0 first on the wire, the loader's default),
/// not the `.bin` -- see `ps-msb-first` in Cargo.toml.
const RBF_V60: &str = "../../fpga/agm/output/OpenGDEMU_ag16k.rbf";

/// `pinfind` (implies board-v60): the AG16K pin-finder bitstream instead of
/// the NetGD core (fpga/pinfind/build.sh). Optional like `RBF_V60`.
const RBF_PINFIND: &str = "../../fpga/pinfind/output/pinfind_ag16k.rbf";
/// The parameters that bitstream was generated with (gen.py's params.txt plus
/// the .rbf's size and POSIX cksum, written by build.sh next to it). Required
/// whenever the .rbf is there: the firmware's behaviour depends on them (see
/// `pinfind_params`).
const PARAMS_PINFIND: &str = "../../fpga/pinfind/output/pinfind_ag16k.params";
/// `ps-sweep3` only: the same stage-0 design built with Supra's compression
/// on (gen.py --compressed, exp/pinfind-compressed fb64c545: 272,727 bytes,
/// sha256 7b42e69a...), copied here by hand, with its params file. Required
/// by that feature; its params must match `PARAMS_PINFIND` in every key but
/// `compressed` and the `rbf_*` ones (the same design).
const RBF_PINFIND_COMP: &str = "../../fpga/pinfind/output/pinfind_ag16k_compressed.rbf";
const PARAMS_PINFIND_COMP: &str = "../../fpga/pinfind/output/pinfind_ag16k_compressed.params";
/// Bytes of each stream's head the sweep-3 attempts are built from.
const SWEEP3_HEAD: usize = 1024;
/// `ps-sweep4` only: the Cyclone II stream (the same file as `RBF_V55`,
/// = H:\OpenGDEmu\fpga\Quartus\output_files\OpenGDEMU.rbf in the main
/// worktree), whose first [`SWEEP4_CYC`] bytes (16 x ff and the three 9-byte
/// header copies) some sweep-4 attempts send. Read here into OUT_DIR, never
/// written into the repository. `NETGD_CYC_RBF` overrides the path.
const RBF_CYC: &str = "../../fpga/Quartus/output_files/OpenGDEMU.rbf";
/// `psload::sweep4::CYC_LEN`.
const SWEEP4_CYC: usize = 43;
/// `ps-sweep5`: `psload::sweep5::CYC_LEN` bytes of the same file (the
/// head and the start of its compressed data), same rules, same override.
const SWEEP5_CYC: usize = 1024;
/// `ps-sweep6`: `psload::sweep6::CYC_LEN` bytes of the same file (the head
/// and its first eight CRC frames), same rules, same override.
const SWEEP6_CYC: usize = 2304;
/// `ps-sweep7`: `psload::sweep7::CYC_LEN` bytes of the same file, up to the
/// end of frame 1268, LZMA-packed into flash (`bitstream_cyc7.lzma`); the
/// rest of the file is never embedded. The file must be the one the table
/// was worked out against (length and POSIX cksum, `psload::sweep7`'s
/// `CYC_FILE_LEN` / `CYC_FILE_CKSUM`), and the prefix must stop short of
/// frame 1269's end and of the trailing ff run (checked here on the file and
/// in the firmware against psload's constants).
const SWEEP7_CYC: usize = 74_574;
const SWEEP7_FILE_LEN: usize = 74_685;
const SWEEP7_FILE_CKSUM: u32 = 468_522_095;
const SWEEP7_FRAME1269_END: usize = 74_607;
const SWEEP7_FF_TAIL: usize = 74_640;

/// The one target both this firmware and the updater are built for.
const TARGET: &str = "thumbv7m-none-eabi";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));

    select_linker_script(&out_dir);

    let v60 = std::env::var_os("CARGO_FEATURE_BOARD_V60").is_some();
    let pinfind = std::env::var_os("CARGO_FEATURE_PINFIND").is_some();
    let rbf = if pinfind {
        RBF_PINFIND
    } else if v60 {
        RBF_V60
    } else {
        RBF_V55
    };
    // Also for a file that does not exist (yet): cargo then reruns this
    // script on every build, which is how the AG16K bitstream gets picked up
    // the moment it appears.
    println!("cargo:rerun-if-changed={rbf}");

    // `census` never configures the FPGA: embed nothing, whatever is there.
    let census = std::env::var_os("CARGO_FEATURE_CENSUS").is_some();
    println!("cargo:rerun-if-env-changed=DEFMT_LOG");
    if census && std::env::var("DEFMT_LOG").as_deref() == Ok("off") {
        println!("cargo:warning=census: DEFMT_LOG=off drops every log line, and the census's only output is its RTT log; build without it");
    }
    let raw = match std::fs::read(rbf) {
        _ if census => None,
        Ok(raw) => Some(raw),
        Err(e) if v60 && e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("cannot read {rbf}: {e} -- build the FPGA project first"),
    };

    let (packed, raw_len) = match raw {
        Some(raw) => {
            if v60 && raw.starts_with(&[0xff, 0x55]) {
                println!(
                    "cargo:warning=board-v60: {rbf} starts with ff 55, which is how a .bin starts (a .rbf has the bits of each byte reversed: ff aa). The loader sends LSB first; use the .rbf, or build with `ps-msb-first` for a .bin"
                );
            }
            let out = Command::new("xz")
                .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c", rbf])
                .output()
                .expect("`xz` must be on PATH to build the firmware");
            assert!(
                out.status.success(),
                "xz failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            println!(
                "cargo:warning=bitstream: {} -> {} bytes LZMA ({:.2}:1)",
                raw.len(),
                out.stdout.len(),
                raw.len() as f64 / out.stdout.len() as f64
            );
            (out.stdout, raw.len())
        }
        None if census => {
            println!("cargo:warning=census: no FPGA bitstream embedded (the census never configures the FPGA)");
            (Vec::new(), 0)
        }
        None => {
            println!(
                "cargo:warning=board-v60: no FPGA bitstream at {rbf}; building a firmware that reports `NoBitstream` at boot (LED: 5 blinks) instead of configuring the FPGA"
            );
            (Vec::new(), 0)
        }
    };

    if pinfind {
        pinfind_params(&out_dir, raw_len != 0);
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP3").is_some() {
        sweep3_sources(&out_dir);
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP4").is_some() {
        cyc_head(&out_dir, "ps-sweep4", SWEEP4_CYC, "pinfind_sweep4.rs");
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP5").is_some() {
        cyc_head(&out_dir, "ps-sweep5", SWEEP5_CYC, "pinfind_sweep5.rs");
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP6").is_some() {
        cyc_head(&out_dir, "ps-sweep6", SWEEP6_CYC, "pinfind_sweep6.rs");
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP7").is_some() {
        cyc7_prefix(&out_dir);
    }

    std::fs::write(out_dir.join("bitstream.lzma"), &packed).expect("write bitstream.lzma");
    std::fs::write(
        out_dir.join("bitstream_len.rs"),
        format!(
            concat!(
                "/// Decompressed size of the bitstream, in bytes. The LZMA1 stream is raw\n",
                "/// (no container, no length field), so the decoder is told when to stop.\n",
                "pub const BITSTREAM_RAW_LEN: usize = {};\n",
                "/// False only for a board-v60 build with no bitstream file (see `RBF_V60`).\n",
                "pub const BITSTREAM_PRESENT: bool = {};\n",
            ),
            raw_len,
            raw_len != 0
        ),
    )
    .expect("write bitstream_len.rs");

    // The format-2 updater writes from 0x80000, which is the resident in the
    // resident layout: it is not linked there (src/fwupdate.rs), so it is not
    // built either (docs/design/resident-app-contract.md N5).
    if std::env::var_os("CARGO_FEATURE_RESIDENT").is_none() {
        build_updater(&out_dir);
    }
}

/// `pinfind`: turn the bitstream's parameters into constants
/// (`pinfind_params.rs`). The firmware toggles DCLK after configuration only
/// for a design clocked from G1 (`toggle_dclk`), runs stage 0 (no scan) for a
/// stage-0 bitstream, and never prints the long summary while a `ball:`
/// clock depends on its loop (LOG R143 items 2 and 4). A params file that
/// does not belong to the .rbf beside it (size or cksum) fails the build.
fn pinfind_params(out_dir: &Path, present: bool) {
    println!("cargo:rerun-if-changed={PARAMS_PINFIND}");
    let mut kv = std::collections::HashMap::new();
    let mut rbf_cksum = 0u32;
    // The first bytes of the .rbf, for the diagnostic sweeps' const asserts
    // on the header bytes their patterns are worked out against.
    let mut rbf_head = [0u8; 64];
    if present {
        let text = std::fs::read_to_string(PARAMS_PINFIND).unwrap_or_else(|e| {
            panic!("pinfind: {RBF_PINFIND} is there but {PARAMS_PINFIND} is not ({e}); build the bitstream with fpga/pinfind/build.sh")
        });
        for line in text.lines() {
            if let Some((k, v)) = line.trim().split_once(' ') {
                kv.insert(k.to_string(), v.trim().to_string());
            }
        }
        let raw = std::fs::read(RBF_PINFIND).expect("read the pin-finder bitstream");
        rbf_cksum = posix_cksum(&raw);
        let n = raw.len().min(rbf_head.len());
        rbf_head[..n].copy_from_slice(&raw[..n]);
        let want = format!("{} {}", rbf_cksum, raw.len());
        let got = format!(
            "{} {}",
            kv.get("rbf_cksum").map(String::as_str).unwrap_or("?"),
            kv.get("rbf_bytes").map(String::as_str).unwrap_or("?")
        );
        assert_eq!(
            want, got,
            "pinfind: {PARAMS_PINFIND} does not belong to {RBF_PINFIND} (cksum/size); rebuild with build.sh"
        );
        assert_eq!(kv.get("format").map(String::as_str), Some("2"), "pinfind: params from an older gen.py");
    }
    let get = |k: &str| kv.get(k).cloned().unwrap_or_default();
    let flag = |k: &str| get(k) == "1";
    let num = |k: &str| get(k).parse::<u32>().unwrap_or(0);
    let stage0 = flag("stage0");
    let toggle = flag("toggle_dclk");
    let ball_clock = present && get("clock").starts_with("ball:");
    let loops = num("max_loops");
    if present {
        assert!((1..=8).contains(&loops), "pinfind: max_loops {loops} is not 1..8");
        assert!(stage0 || !get("clock").is_empty(), "pinfind: params without a clock");
    }
    std::fs::write(
        out_dir.join("pinfind_params.rs"),
        format!(
            concat!(
                "// From {}, generated by build.rs.
",
                "pub const STAGE0: bool = {};
",
                "pub const TOGGLE_DCLK: bool = {};
",
                "pub const BALL_CLOCK: bool = {};
",
                "pub const MAX_LOOPS: u32 = {};
",
                "pub const FRAMES: u32 = {};
",
                "pub const PRESCALE: u32 = {};
",
                "pub const N_DRIVE: u32 = {};
",
                "pub const RBF_SHA256: &str = {:?};
",
                "pub const RBF_CKSUM: u32 = {};
",
                "pub const RBF_HEAD: [u8; 64] = {:?};
",
            ),
            PARAMS_PINFIND, stage0, toggle, ball_clock, loops, num("frames"), num("prescale"), num("n_drive"), get("rbf_sha256"), rbf_cksum, rbf_head
        ),
    )
    .expect("write pinfind_params.rs");
    println!(
        "cargo:warning=pinfind: {}",
        if !present {
            "no bitstream".to_string()
        } else if stage0 {
            "STAGE 0 bitstream (no outputs)".to_string()
        } else {
            format!("clock {}, toggle DCLK {toggle}, {loops} loop(s), {} frame(s)", get("clock"), num("frames"))
        }
    );
}

fn read_params(path: &str) -> std::collections::HashMap<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    text.lines()
        .filter_map(|l| l.trim().split_once(' '))
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
}

/// `ps-sweep3`: the compressed stage-0 stream as a second LZMA source
/// (`bitstream_comp.lzma`), and the first [`SWEEP3_HEAD`] bytes of both
/// streams as constants (`pinfind_sweep3.rs`), from which the cut attempts
/// are built (`psload::sweep3`). The firmware checks at run time that both
/// LZMA streams decode to these heads before anything is driven.
fn sweep3_sources(out_dir: &Path) {
    println!("cargo:rerun-if-changed={RBF_PINFIND_COMP}");
    println!("cargo:rerun-if-changed={PARAMS_PINFIND_COMP}");
    let real = std::fs::read(RBF_PINFIND).expect("ps-sweep3: read the stage-0 bitstream");
    let comp = std::fs::read(RBF_PINFIND_COMP).unwrap_or_else(|e| {
        panic!("ps-sweep3: cannot read {RBF_PINFIND_COMP} ({e}); copy the compressed stage-0 .rbf and .params there (exp/pinfind-compressed, gen.py --compressed)")
    });
    let (pr, pc) = (read_params(PARAMS_PINFIND), read_params(PARAMS_PINFIND_COMP));
    let cksum = posix_cksum(&comp);
    assert_eq!(
        (pc.get("rbf_cksum").cloned(), pc.get("rbf_bytes").cloned()),
        (Some(cksum.to_string()), Some(comp.len().to_string())),
        "ps-sweep3: {PARAMS_PINFIND_COMP} does not belong to {RBF_PINFIND_COMP}"
    );
    assert_eq!(pc.get("compressed").map(String::as_str), Some("1"), "ps-sweep3: not a compressed build");
    assert_eq!(pc.get("stage0").map(String::as_str), Some("1"), "ps-sweep3: not a stage-0 build");
    let design = |m: &std::collections::HashMap<String, String>| {
        let mut v: Vec<(String, String)> = m
            .iter()
            .filter(|(k, _)| !k.starts_with("rbf_") && k.as_str() != "compressed")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(design(&pr), design(&pc), "ps-sweep3: the compressed stream is not the same design");
    assert!(real.len() >= SWEEP3_HEAD && comp.len() >= SWEEP3_HEAD);

    let out = Command::new("xz")
        .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c", RBF_PINFIND_COMP])
        .output()
        .expect("`xz` must be on PATH to build the firmware");
    assert!(out.status.success(), "xz failed: {}", String::from_utf8_lossy(&out.stderr));
    println!("cargo:warning=ps-sweep3: compressed stream {} -> {} bytes LZMA", comp.len(), out.stdout.len());
    std::fs::write(out_dir.join("bitstream_comp.lzma"), &out.stdout).expect("write bitstream_comp.lzma");
    std::fs::write(
        out_dir.join("pinfind_sweep3.rs"),
        format!(
            concat!(
                "// From {} and {}, generated by build.rs.
",
                "pub const COMP_RAW_LEN: usize = {};
",
                "pub const COMP_CKSUM: u32 = {};
",
                "pub const COMP_SHA256: &str = {:?};
",
                "pub const REAL_HEAD: [u8; {}] = {:?};
",
                "pub const COMP_HEAD: [u8; {}] = {:?};
",
            ),
            RBF_PINFIND,
            RBF_PINFIND_COMP,
            comp.len(),
            cksum,
            pc.get("rbf_sha256").cloned().unwrap_or_default(),
            SWEEP3_HEAD,
            &real[..SWEEP3_HEAD],
            SWEEP3_HEAD,
            &comp[..SWEEP3_HEAD],
        ),
    )
    .expect("write pinfind_sweep3.rs");
}

/// `ps-sweep4` / `ps-sweep5` / `ps-sweep6`: the first `len` bytes of the
/// Cyclone II stream as constants (`CYC_HEAD`, `CYC_CKSUM` in `file` in
/// OUT_DIR): 43 for sweep 4, 1024 for sweep 5, 2304 for sweep 6. A missing or different file fails the build:
/// the tables' Cyclone II attempts are built from it.
fn cyc_head(out_dir: &Path, feat: &str, len: usize, file: &str) {
    println!("cargo:rerun-if-env-changed=NETGD_CYC_RBF");
    let path = std::env::var("NETGD_CYC_RBF").unwrap_or_else(|_| RBF_CYC.to_string());
    println!("cargo:rerun-if-changed={path}");
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{feat}: cannot read the Cyclone II stream {path} ({e}); it is fpga/Quartus/output_files/OpenGDEMU.rbf (H:\\OpenGDEmu), or set NETGD_CYC_RBF")
    });
    assert!(data.len() >= len, "{feat}: {path} is shorter than {len} bytes");
    let head = &data[..len];
    // The shape the tables rely on: 16 x ff, then three equal 9-byte header
    // copies, each starting with the sync byte 6A (rbf view).
    assert!(head[..16].iter().all(|&b| b == 0xff), "{feat}: {path} does not start with 16 x ff");
    for at in [0x10, 0x19, 0x22] {
        assert!(
            head[at] == 0x6a && head[at..at + 9] == head[0x10..0x19],
            "{feat}: {path} has no Cyclone II header copy at {at:#x}"
        );
    }
    println!("cargo:warning={feat}: Cyclone II head ({len} bytes) from {path}");
    std::fs::write(
        out_dir.join(file),
        format!(
            "// From {}, generated by build.rs (not in the repository).\npub const CYC_CKSUM: u32 = {};\npub const CYC_HEAD: [u8; {}] = {:?};\n",
            path,
            posix_cksum(head),
            len,
            head
        ),
    )
    .unwrap_or_else(|e| panic!("write {file}: {e}"));
}

/// `ps-sweep7`: OpenGDEMU.rbf[0..SWEEP7_CYC) as a third LZMA source
/// (`bitstream_cyc7.lzma` in OUT_DIR, never in the repository) and its
/// constants (`pinfind_sweep7.rs`: the prefix's length and cksum, the
/// file's, and where frame 1269 ends and the ff tail starts). Only the prefix
/// is compressed: the bytes after it are not in the firmware at all.
fn cyc7_prefix(out_dir: &Path) {
    const FEAT: &str = "ps-sweep7";
    println!("cargo:rerun-if-env-changed=NETGD_CYC_RBF");
    let path = std::env::var("NETGD_CYC_RBF").unwrap_or_else(|_| RBF_CYC.to_string());
    println!("cargo:rerun-if-changed={path}");
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{FEAT}: cannot read the Cyclone II stream {path} ({e}); it is fpga/Quartus/output_files/OpenGDEMU.rbf (H:\\OpenGDEmu), or set NETGD_CYC_RBF")
    });
    let file_cksum = posix_cksum(&data);
    assert_eq!(
        (data.len(), file_cksum),
        (SWEEP7_FILE_LEN, SWEEP7_FILE_CKSUM),
        "{FEAT}: {path} is not the OpenGDEMU.rbf the sweep-7 table was worked out against (length, cksum)"
    );
    // Never the final frames: the prefix ends at or before frame 1269's end,
    // before the trailing ff run (which is really there) and the file's end.
    assert!(SWEEP7_CYC <= SWEEP7_FRAME1269_END && SWEEP7_CYC < SWEEP7_FF_TAIL && SWEEP7_CYC < data.len());
    assert!(
        data[SWEEP7_FF_TAIL..].iter().all(|&b| b == 0xff) && data[SWEEP7_FF_TAIL - 1] != 0xff,
        "{FEAT}: the trailing ff run does not start at {SWEEP7_FF_TAIL}"
    );
    let head = &data[..SWEEP7_CYC];
    assert!(head[..16].iter().all(|&b| b == 0xff), "{FEAT}: {path} does not start with 16 x ff");
    for at in [0x10, 0x19, 0x22] {
        assert!(head[at] == 0x6a && head[at..at + 9] == head[0x10..0x19], "{FEAT}: no header copy at {at:#x}");
    }
    // Through stdin: the prefix is never written out as a plain file.
    let mut child = Command::new("xz")
        .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("`xz` must be on PATH to build the firmware");
    let mut stdin = child.stdin.take().expect("xz stdin");
    let feed = head.to_vec();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        stdin.write_all(&feed).expect("feed xz");
    });
    let out = child.wait_with_output().expect("run xz");
    writer.join().expect("feed xz");
    assert!(out.status.success(), "xz failed: {}", String::from_utf8_lossy(&out.stderr));
    println!(
        "cargo:warning={FEAT}: Cyclone II prefix {SWEEP7_CYC} of {} bytes from {path} -> {} bytes LZMA",
        data.len(),
        out.stdout.len()
    );
    std::fs::write(out_dir.join("bitstream_cyc7.lzma"), &out.stdout).expect("write bitstream_cyc7.lzma");
    std::fs::write(
        out_dir.join("pinfind_sweep7.rs"),
        format!(
            concat!(
                "// From {}, generated by build.rs (not in the repository).\n",
                "pub const CYC7_LEN: usize = {};\n",
                "pub const CYC7_CKSUM: u32 = {};\n",
                "pub const CYC7_FILE_LEN: usize = {};\n",
                "pub const CYC7_FILE_CKSUM: u32 = {};\n",
                "pub const CYC7_FRAME1269_END: usize = {};\n",
                "pub const CYC7_FF_TAIL: usize = {};\n",
            ),
            path,
            SWEEP7_CYC,
            posix_cksum(head),
            data.len(),
            file_cksum,
            SWEEP7_FRAME1269_END,
            SWEEP7_FF_TAIL
        ),
    )
    .expect("write pinfind_sweep7.rs");
}

/// The CRC of POSIX `cksum` (polynomial 0x04C11DB7, MSB first, length
/// appended, complemented), so build.sh can write it with a stock tool.
fn posix_cksum(data: &[u8]) -> u32 {
    fn step(mut crc: u32, b: u8) -> u32 {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
        }
        crc
    }
    let mut crc = data.iter().fold(0u32, |c, &b| step(c, b));
    let mut n = data.len() as u64;
    while n != 0 {
        crc = step(crc, (n & 0xff) as u8);
        n >>= 8;
    }
    !crc
}

/// Put the right `memory.x` where `link.x` will find it.
///
/// The two SAM3U parts differ enough in memory map that it is a whole linker
/// script each rather than a couple of defines -- see `link/`. Generating it
/// here instead of checking a single `memory.x` in at the crate root means the
/// part is chosen by a cargo feature and the budget is enforced at link time:
/// pick 2E and the bitstream has to fit the one plane alongside the code, or
/// the build fails with a region overflow instead of the board failing later.
///
/// GNU ld resolves `INCLUDE memory.x` against the current directory before the
/// -L paths, so there must be no `memory.x` at the crate root to shadow this.
fn select_linker_script(out_dir: &Path) {
    let part = if std::env::var_os("CARGO_FEATURE_SAM3U2E").is_some() {
        "sam3u2e"
    } else {
        "sam3u4e"
    };
    // `resident`: the application behind the resident boot region, see
    // link/<part>_resident.x. A different file, so the default layout cannot
    // be touched by it.
    let resident = std::env::var_os("CARGO_FEATURE_RESIDENT").is_some();
    let src = if resident { format!("link/{part}_resident.x") } else { format!("link/{part}.x") };
    println!("cargo:rerun-if-changed={src}");
    let script = std::fs::read(&src).unwrap_or_else(|e| panic!("cannot read {src}: {e}"));
    std::fs::write(out_dir.join("memory.x"), script).expect("write memory.x");
    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:warning=part: {part}{}", if resident { " (resident layout, app at 0x00082000)" } else { "" });

    // defmt's formatting is not free on a part with 28 KB less flash, and
    // DEFMT_LOG is read by defmt's own build script, so it cannot be set from
    // here -- it has to be in the environment of the whole build.
    // The pin-finder reports over RTT only, and is small: keep its logging.
    if part == "sam3u2e"
        && std::env::var_os("CARGO_FEATURE_PINFIND").is_none()
        && std::env::var("DEFMT_LOG").as_deref() != Ok("off")
    {
        println!(
            "cargo:warning=sam3u2e: DEFMT_LOG is not `off`; \
             build with `DEFMT_LOG=off cargo build --release --features sam3u2e` \
             to drop the logging code"
        );
    }
}

/// Build `mcu/fwupdater` and drop its flat binary next to the bitstream.
///
/// It is a separate program rather than a `#[link_section = ".data"]` module
/// so that the flash writer cannot possibly reference anything in flash: it
/// links its own `compiler_builtins`, and its linker script maps SRAM1 and
/// nothing else, so a stray call is a link error instead of a hard fault
/// half-way through erasing the plane it was running from.
fn build_updater(out_dir: &Path) {
    const CRATE: &str = "../fwupdater";
    for f in ["src/main.rs", "src/logic.rs", "updater.x", "Cargo.toml", ".cargo/config.toml"] {
        println!("cargo:rerun-if-changed={CRATE}/{f}");
    }

    let target_dir = out_dir.join("fwupdater");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(CRATE) // so the crate's own .cargo/config.toml applies
        .args(["build", "--release", "--target", TARGET])
        .arg("--target-dir")
        .arg(&target_dir);
    // Cargo exports the *parent* build's flags to build scripts. Inheriting
    // them here would apply this crate's linker script to the updater and
    // produce something that is not a flat SRAM1 image.
    for leak in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_BUILD_TARGET",
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_TARGET_DIR",
    ] {
        cmd.env_remove(leak);
    }

    let status = cmd.status().expect("failed to run cargo for fwupdater");
    assert!(status.success(), "building {CRATE} failed");

    let blob_path = target_dir.join(TARGET).join("release").join("fwupdater");
    let blob = std::fs::read(&blob_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", blob_path.display()));

    // The blob is copied to the base of SRAM1 and branched into at offset 0.
    assert!(!blob.is_empty(), "fwupdater produced an empty binary");
    assert!(
        blob.len() <= 16 * 1024,
        "fwupdater is {} bytes, larger than SRAM1",
        blob.len()
    );
    // Nothing further to check here: that the updater calls nothing in flash
    // is enforced by its link, not by inspection. `updater.x` maps SRAM1 and
    // nothing else, and the program has no dependencies, so an unresolved
    // call fails the build above rather than reaching this point.

    std::fs::write(out_dir.join("fwupdater.bin"), &blob).expect("write fwupdater.bin");
    println!("cargo:warning=fwupdater: {} bytes", blob.len());
}
