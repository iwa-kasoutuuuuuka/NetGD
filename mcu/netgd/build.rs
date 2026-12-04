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
/// `ps-sweep8`: the do-nothing, all-input EP2C5F256C8 stage-0 stream
/// (`stage0.rbf`, built in CI on another branch), embedded whole (LZMA,
/// `bitstream_stg8.lzma` in OUT_DIR, never in the repository). Read from
/// `NETGD_STAGE0_EP2C5_RBF`, else [`RBF_STG8`]. Only the one file the table
/// was worked out against is accepted: length, SHA-256 and POSIX cksum
/// (`psload::sweep8`'s `STG_FILE_LEN` / `STG_FILE_CKSUM`), header option
/// bytes DE, the ff tail where psmodel put it. An older file of the same
/// name (out-ci/stage0-ep2c5-rbf, 48,363 bytes, sha256 9bbdb274...) is
/// DANGEROUS and fails all three.
const RBF_STG8: &str = "../../../OpenGDEmu-ep2c5/out-ci/run3/stage0-ep2c5-rbf/stage0.rbf";
const SWEEP8_FILE_LEN: usize = 48_342;
const SWEEP8_FILE_SHA256: &str = "ad0325fa25c1c040bb5f464e5d42aebbc2983cdd4f711988bf72077ec461c775";
const SWEEP8_FILE_CKSUM: u32 = 1_021_383_474;
const SWEEP8_FRAME1268_END: usize = 48_230;
const SWEEP8_FRAME1269_END: usize = 48_263;
const SWEEP8_FF_TAIL: usize = 48_295;

/// `ps-sweep10`: the ten EP2C5F256 pull-up code bitstreams
/// (`pullcode_k<k>.rbf`, k = 0..9, ep2c5 branch, CI run 45825036847, every
/// variant's gate PASS), each embedded whole (LZMA,
/// `bitstream_pc<k>.lzma` in OUT_DIR, never in the repository). Read from
/// `NETGD_PULLCODE_DIR` (the folder holding `pullcode-ep2c5-k<k>-rbf/`),
/// else [`PULLCODE_DIR`]. Only these exact files are accepted: length,
/// SHA-256 and POSIX cksum per variant, as `psload::sweep10::VARIANTS`
/// (the firmware checks the two tables agree), header option byte DE, the
/// header bit count and the ff tail where psmodel put them. The first CI
/// run (45824026037, `pullcode-run1`) failed its fit and has no valid
/// bitstream: a path under `pullcode-run1` is refused outright, and any
/// file from it would fail the hashes.
const PULLCODE_DIR: &str = "../../../OpenGDEmu-ep2c5/out-ci/pullcode-run2";
/// (k, length, sha256, cksum, header bit count, ff tail).
#[rustfmt::skip]
const PULLCODE: [(usize, usize, &str, u32, u32, usize); 10] = [
    (0, 48461, "20b07d4c527c24bae7ecf00176179867587c60c7c56b136c2edc3f98b48b3bd3", 1874650490, 387688, 48414),
    (1, 48465, "236b96853f37dd79a8949b18e2edc79f89c6659c6b23b13ce82934c14f2f0678", 2051154250, 387720, 48418),
    (2, 48479, "cc9e6fa46d17bb8105c5d3bb08a4ecec10fa853831f86cd7e7ac60376bc822a9", 1019143715, 387832, 48432),
    (3, 48497, "ee1fec391f944f6e5ec652c95fdb0de0cca25564943fe543aef5f0a410d3f9aa", 1627023617, 387972, 48449),
    (4, 48505, "5edaaf2ddb2c293016ab490ddf89b610acdf06cff1a06ee6c28c25aebba695ac", 3382079180, 388036, 48457),
    (5, 48481, "742eff4c07e39e5f707a50ba9acb635102a579c21ddfc98ba761d77af0e8580a", 4160030189, 387844, 48433),
    (6, 48497, "4d83e01ef9dbb88da630deb9d701e15fb4c01c17f2efe3e8e15c13dad2350186", 3242024358, 387976, 48450),
    (7, 48485, "85bcc9317c28380b8c144d4c4c2fdaa5cf1613c3e7debcb04c6a9dfe66633a0a", 3487395727, 387880, 48438),
    (8, 48483, "e750e5e4bb419d84e9e47dec4df6d232a69d165a5258717be11451aef12ce8f6", 973662208, 387860, 48435),
    (9, 48499, "e11d0dd18ddc2685ff6e467262ab0c8681b188ea7155090df37098e47818ebf7", 871014907, 387992, 48452),
];

/// `ps-sweep11`: the EP2C5F256 scan core (`scan.rbf`, ep2c5 branch
/// 49e1192c, CI run 45855092435, gate PASS), embedded whole (LZMA,
/// `bitstream_scan.lzma` in OUT_DIR, never in the repository). Read from
/// `NETGD_SCAN_RBF`, else [`SCAN_RBF`]. Only this exact file is accepted:
/// length, SHA-256 and POSIX cksum as `psload::sweep11::SCAN` (the firmware
/// checks the two agree), header option byte DE, the header bit count and
/// the ff tail.
const SCAN_RBF: &str = "../../../OpenGDEmu-ep2c5/out-ci/scan-run1/scan-ep2c5-rbf/scan.rbf";
/// (length, sha256, cksum, header bit count, ff tail).
const SCAN: (usize, &str, u32, u32, usize) =
    (68796, "600fced48f13100c986d32ab96be151d10ac6b26f4575ff6885d35c8cdb216c1", 2365140708, 550368, 68749);

/// `ps-sweep12`: the three EP2C5F256 scan2 variants (`scan2_v<v>.rbf`,
/// ep2c5 branch baca4a29, CI run 46019207933, gate PASS for each). Read
/// from `NETGD_SCAN2_DIR` (the folder holding `scan2-ep2c5-v<v>-rbf/`),
/// else [`SCAN2_DIR`]. Only these exact files: length, SHA-256 and POSIX
/// cksum per variant, as `psload::sweep12::VARIANTS` (the firmware checks
/// that the two tables agree), header option byte DE, header bit count, ff
/// tail. v0 is embedded whole (LZMA, `bitstream_scan2_v0.lzma`); v1 and v2
/// as their compressed prefix up to the first zero-nibble group after the
/// last group that differs from v0 (`scan2_pre<v>.bin`, raw), the rest being
/// v0's nibbles from `base_nib` on (`psload::sweep12::Patched`). Nothing of
/// it is ever written into the repository.
const SCAN2_DIR: &str = "../../../OpenGDEmu-ep2c5/out-ci/scan2-run1";
/// (v, length, sha256, cksum, header bit count, ff tail, prefix nibbles,
/// base nibble).
type Scan2Row = (usize, usize, &'static str, u32, u32, usize, usize, usize);
#[rustfmt::skip]
const SCAN2: [Scan2Row; 3] = [
    (0, 84146, "d36c10dd661a7568f0463086312d20817fc277eee60c7e228ef3b7a4a1208c4d", 2164389627, 673168, 84099, 0, 0),
    (1, 84135, "d85c9e386ed678b3b915c415112c2a7a990686c8abea48a034d29b50cc48e450", 1949716470, 673076, 84088, 3077, 3100),
    (2, 84178, "96b534e572daf35bb15722b9ad99ec63be02c733605cd04aa7c1cb10fbdebae4", 424708, 673424, 84131, 3164, 3100),
];
/// Bytes before the first zero-nibble group (16 x ff, three header copies).
const SCAN2_HEAD: usize = 43;

/// `ps-run4`: the EP2C5F256 v55g image (`v55g.rbf`, ep2c5 branch 2a0bf0c3,
/// CI run 46038161175, `ep2c5gate.py --v55g` PASS), embedded whole (LZMA,
/// `bitstream_v55g.lzma` in OUT_DIR, never in the repository). Read from
/// `NETGD_V55G_RBF`, else [`V55G_RBF`]. Only this exact file: length,
/// SHA-256 and POSIX cksum as `psload::run4::V55G` (the firmware checks the
/// two agree), header option byte DE, header bit count, ff tail.
const V55G_RBF: &str = "../../../OpenGDEmu-ep2c5/out-ci/v55g-run1/v55g-ep2c5-rbf/v55g.rbf";
/// (length, sha256, cksum, header bit count, ff tail).
const V55G: (usize, &str, u32, u32, usize) =
    (86999, "e1af92f4a56ed3147a67b399ac22ca15200c0bdeb73e42a4964600ef930ed526", 3406778782, 695988, 86952);

/// `ps-v55s`: the v55s image in v55g's place (same output files), as
/// `psload::run4::V55S` (ep2c5 a7975427, CI run 46161495120).
const V55S_RBF: &str = "../../../OpenGDEmu-ep2c5/out-ci/v55s-run1/v55s-ep2c5-rbf/v55s.rbf";
const V55S: (usize, &str, u32, u32, usize) =
    (87019, "7a09df72b0b0fd3667146fe47106290fe09a81d0fdad10949410b27557cf9fcc", 3296333318, 696152, 86972);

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
    // `ps-b1` reads its bitstream (v55s) from the SD card: embed nothing.
    let b1 = std::env::var_os("CARGO_FEATURE_PS_B1").is_some();
    if b1 {
        b1_rtt();
    }
    // `b4` (boot stage B4) reads its image (v55p; v55q since b6v4; v55r since b6v7) from NETGD.BIT on the SD card: embed
    // nothing. Its log is the only view of a run: the same RTT rule as B1.
    let b4 = std::env::var_os("CARGO_FEATURE_B4").is_some();
    if b4 {
        b1_rtt();
    }
    println!("cargo:rerun-if-env-changed=DEFMT_LOG");
    if census && std::env::var("DEFMT_LOG").as_deref() == Ok("off") {
        println!("cargo:warning=census: DEFMT_LOG=off drops every log line, and the census's only output is its RTT log; build without it");
    }
    let raw = match std::fs::read(rbf) {
        _ if census || b1 || b4 => None,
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
        None if b1 => {
            println!("cargo:warning=ps-b1: no FPGA bitstream embedded (v55s comes from NETGD.BIT on the SD card)");
            (Vec::new(), 0)
        }
        None if b4 => {
            println!("cargo:warning=b4: no FPGA bitstream embedded (psload::b4::IMAGE comes from NETGD.BIT on the SD card)");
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
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP9").is_some() {
        sweep9_rtt();
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP8").is_some() {
        stg8_stream(&out_dir);
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP10").is_some() {
        pullcode_streams(&out_dir);
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP11").is_some() {
        scan_stream(&out_dir);
    }
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP12").is_some() {
        scan2_streams(&out_dir);
    }
    if std::env::var_os("CARGO_FEATURE_PS_RUN6H").is_some() {
        // `ps-run6h` (B3) reads v55s from NETGD.BIT on the SD card: no image
        // embedded, only its constants (checked against psload::run4::V55S).
        let rs = format!(
            "// ps-run6h: v55s comes from the SD card (NETGD.BIT); generated by build.rs.
pub const V55G_LEN: usize = {};
pub const V55G_CKSUM: u32 = {};
pub const V55G_FF_TAIL: usize = {};
",
            V55S.0, V55S.2, V55S.4
        );
        std::fs::write(out_dir.join("pinfind_run4.rs"), rs).expect("write pinfind_run4.rs");
        std::fs::write(out_dir.join("bitstream_v55g.lzma"), []).expect("write bitstream_v55g.lzma");
        println!("cargo:warning=ps-run6h: no FPGA bitstream embedded (v55s comes from NETGD.BIT on the SD card)");
    } else if std::env::var_os("CARGO_FEATURE_PS_RUN4").is_some() {
        if std::env::var_os("CARGO_FEATURE_PS_V55S").is_some() {
            v55g_stream(&out_dir, "ps-v55s", "NETGD_V55S_RBF", V55S_RBF, V55S);
        } else {
            v55g_stream(&out_dir, "ps-run4", "NETGD_V55G_RBF", V55G_RBF, V55G);
        }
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

    // `ps-sweep12`: the compressed stream is never sent nor checked (the
    // sweep-9 gate uses the real stream and stage0.rbf only): it is not
    // embedded, which leaves room for the three scan2 variants. Its heads
    // and constants below stay (the attempt builder's tables).
    if std::env::var_os("CARGO_FEATURE_PS_SWEEP12").is_some() || std::env::var_os("CARGO_FEATURE_PS_RUN4").is_some() {
        println!("cargo:warning=ps-sweep12 / ps-run4: compressed stage-0 stream not embedded (never used by this run)");
        std::fs::write(out_dir.join("bitstream_comp.lzma"), []).expect("write bitstream_comp.lzma");
    } else {
        let out = Command::new("xz")
            .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c", RBF_PINFIND_COMP])
            .output()
            .expect("`xz` must be on PATH to build the firmware");
        assert!(out.status.success(), "xz failed: {}", String::from_utf8_lossy(&out.stderr));
        println!("cargo:warning=ps-sweep3: compressed stream {} -> {} bytes LZMA", comp.len(), out.stdout.len());
        std::fs::write(out_dir.join("bitstream_comp.lzma"), &out.stdout).expect("write bitstream_comp.lzma");
    }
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

/// RTT budget of `ps-sweep9` (docs/research/ag16k-ps-plan-sweep9.md 6):
/// at most ~2.9 KB of log, written mostly after the run, which the 1 KB
/// default of defmt-rtt would drop if no host reads during the run.
const SWEEP9_RTT_MIN: usize = 4096;

/// `ps-sweep9`: refuse a build whose RTT buffer cannot hold the run's log.
/// `ps-b1`: the run logs ~3 KB in bursts; refuse the 1 KB default buffer,
/// and DEFMT_LOG=off (the log is the run's only output). `b4` the same.
fn b1_rtt() {
    println!("cargo:rerun-if-env-changed=DEFMT_RTT_BUFFER_SIZE");
    let v = std::env::var("DEFMT_RTT_BUFFER_SIZE").unwrap_or_default();
    let n: usize = v.trim().parse().unwrap_or(0);
    assert!(n >= SWEEP9_RTT_MIN, "ps-b1: set DEFMT_RTT_BUFFER_SIZE={SWEEP9_RTT_MIN} (or more); got {v:?}");
    assert!(
        std::env::var("DEFMT_LOG").as_deref() != Ok("off"),
        "ps-b1: DEFMT_LOG=off drops the run's only output; build without it"
    );
}

fn sweep9_rtt() {
    println!("cargo:rerun-if-env-changed=DEFMT_RTT_BUFFER_SIZE");
    let v = std::env::var("DEFMT_RTT_BUFFER_SIZE").unwrap_or_default();
    let n: usize = v.trim().parse().unwrap_or(0);
    assert!(
        n >= SWEEP9_RTT_MIN,
        "ps-sweep9: set DEFMT_RTT_BUFFER_SIZE={SWEEP9_RTT_MIN} (or more); got {v:?}: the run logs ~2.9 KB"
    );
}

/// `ps-sweep8`: stage0.rbf, whole, as a third LZMA source
/// (`bitstream_stg8.lzma`) and its constants (`pinfind_sweep8.rs`). Hard
/// checks first: a wrong file fails the build.
fn stg8_stream(out_dir: &Path) {
    const FEAT: &str = "ps-sweep8";
    println!("cargo:rerun-if-env-changed=NETGD_STAGE0_EP2C5_RBF");
    let path = std::env::var("NETGD_STAGE0_EP2C5_RBF").unwrap_or_else(|_| RBF_STG8.to_string());
    println!("cargo:rerun-if-changed={path}");
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{FEAT}: cannot read the EP2C5 stage-0 stream {path} ({e}); set NETGD_STAGE0_EP2C5_RBF to out-ci/run3/stage0-ep2c5-rbf/stage0.rbf")
    });
    // Length, then SHA-256, then cksum: any one wrong fails the build.
    assert_eq!(data.len(), SWEEP8_FILE_LEN, "{FEAT}: {path} is not the stage0.rbf of the sweep-8 table (length)");
    let sha = sha256_hex(&data);
    assert_eq!(sha, SWEEP8_FILE_SHA256, "{FEAT}: {path} is not the stage0.rbf of the sweep-8 table (sha256)");
    let cksum = posix_cksum(&data);
    assert_eq!(cksum, SWEEP8_FILE_CKSUM, "{FEAT}: {path} is not the stage0.rbf of the sweep-8 table (cksum)");
    // The shape psload::sweep8 relies on.
    assert!(data[..16].iter().all(|&b| b == 0xff), "{FEAT}: no 16 x ff head");
    for at in [0x10, 0x19, 0x22] {
        assert!(data[at] == 0x6a && data[at..at + 9] == data[0x10..0x19], "{FEAT}: no header copy at {at:#x}");
        assert_eq!(data[at + 1], 0xde, "{FEAT}: header option byte at {:#x} is not DE", at + 1);
    }
    assert_eq!(
        u32::from_le_bytes([data[0x15], data[0x16], data[0x17], data[0x18]]) as usize,
        SWEEP8_FILE_LEN * 8,
        "{FEAT}: the header's bit count"
    );
    assert!(SWEEP8_FRAME1268_END < SWEEP8_FRAME1269_END && SWEEP8_FRAME1269_END < SWEEP8_FF_TAIL);
    assert!(
        data[SWEEP8_FF_TAIL..].iter().all(|&b| b == 0xff) && data[SWEEP8_FF_TAIL - 1] != 0xff,
        "{FEAT}: the trailing ff run does not start at {SWEEP8_FF_TAIL}"
    );
    // Through stdin: the stream is never written out as a plain file.
    let mut child = Command::new("xz")
        .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("`xz` must be on PATH to build the firmware");
    let mut stdin = child.stdin.take().expect("xz stdin");
    let feed = data.clone();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        stdin.write_all(&feed).expect("feed xz");
    });
    let out = child.wait_with_output().expect("run xz");
    writer.join().expect("feed xz");
    assert!(out.status.success(), "xz failed: {}", String::from_utf8_lossy(&out.stderr));
    println!(
        "cargo:warning={FEAT}: EP2C5 stage-0 {} bytes (sha256 {sha}) from {path} -> {} bytes LZMA",
        data.len(),
        out.stdout.len()
    );
    std::fs::write(out_dir.join("bitstream_stg8.lzma"), &out.stdout).expect("write bitstream_stg8.lzma");
    std::fs::write(
        out_dir.join("pinfind_sweep8.rs"),
        format!(
            concat!(
                "// From {}, generated by build.rs (not in the repository).\n",
                "pub const STG8_LEN: usize = {};\n",
                "pub const STG8_CKSUM: u32 = {};\n",
                "pub const STG8_FRAME1268_END: usize = {};\n",
                "pub const STG8_FRAME1269_END: usize = {};\n",
                "pub const STG8_FF_TAIL: usize = {};\n",
            ),
            path,
            data.len(),
            cksum,
            SWEEP8_FRAME1268_END,
            SWEEP8_FRAME1269_END,
            SWEEP8_FF_TAIL
        ),
    )
    .expect("write pinfind_sweep8.rs");
}

/// LZMA of `data` through xz's stdin (the stream is never written out as a
/// plain file).
fn xz_stdin(data: &[u8]) -> Vec<u8> {
    let mut child = Command::new("xz")
        .args(["--format=raw", &format!("--lzma1={XZ_FILTER}"), "-c"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("`xz` must be on PATH to build the firmware");
    let mut stdin = child.stdin.take().expect("xz stdin");
    let feed = data.to_vec();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        stdin.write_all(&feed).expect("feed xz");
    });
    let out = child.wait_with_output().expect("run xz");
    writer.join().expect("feed xz");
    assert!(out.status.success(), "xz failed: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// `ps-sweep10`: the ten pull-up code variants as LZMA sources
/// (`bitstream_pc<k>.lzma`) and their constants (`pinfind_sweep10.rs`).
/// Hard checks first: any wrong file fails the build.
fn pullcode_streams(out_dir: &Path) {
    const FEAT: &str = "ps-sweep10";
    println!("cargo:rerun-if-env-changed=NETGD_PULLCODE_DIR");
    let dir = std::env::var("NETGD_PULLCODE_DIR").unwrap_or_else(|_| PULLCODE_DIR.to_string());
    assert!(
        !dir.replace('\\', "/").contains("pullcode-run1"),
        "{FEAT}: {dir} is the first CI run (45824026037), whose fit failed: use out-ci/pullcode-run2"
    );
    let mut rs = format!("// From {dir}, generated by build.rs (not in the repository).\n");
    let mut lens = Vec::new();
    let mut cks = Vec::new();
    let mut tails = Vec::new();
    let mut total = 0usize;
    for &(k, len, want_sha, want_ck, hdr_bits, ff_tail) in PULLCODE.iter() {
        let path = format!("{dir}/pullcode-ep2c5-k{k}-rbf/pullcode_k{k}.rbf");
        println!("cargo:rerun-if-changed={path}");
        let data = std::fs::read(&path).unwrap_or_else(|e| {
            panic!("{FEAT}: cannot read pull-up code variant k{k} at {path} ({e}); set NETGD_PULLCODE_DIR to out-ci/pullcode-run2")
        });
        // Length, then SHA-256, then cksum: any one wrong fails the build.
        assert_eq!(data.len(), len, "{FEAT}: {path} is not pullcode_k{k} of the sweep-10 table (length)");
        let sha = sha256_hex(&data);
        assert_eq!(sha, want_sha, "{FEAT}: {path} is not pullcode_k{k} of the sweep-10 table (sha256)");
        let cksum = posix_cksum(&data);
        assert_eq!(cksum, want_ck, "{FEAT}: {path} is not pullcode_k{k} of the sweep-10 table (cksum)");
        // The stage-0 shape (sweep 8's checks), with this file's numbers.
        assert!(data[..16].iter().all(|&b| b == 0xff), "{FEAT}: k{k}: no 16 x ff head");
        for at in [0x10, 0x19, 0x22] {
            assert!(data[at] == 0x6a && data[at..at + 9] == data[0x10..0x19], "{FEAT}: k{k}: no header copy at {at:#x}");
            assert_eq!(data[at + 1], 0xde, "{FEAT}: k{k}: header option byte at {:#x} is not DE", at + 1);
        }
        assert_eq!(
            u32::from_le_bytes([data[0x15], data[0x16], data[0x17], data[0x18]]),
            hdr_bits,
            "{FEAT}: k{k}: the header's bit count"
        );
        assert!(
            data[ff_tail..].iter().all(|&b| b == 0xff) && data[ff_tail - 1] != 0xff,
            "{FEAT}: k{k}: the trailing ff run does not start at {ff_tail}"
        );
        let packed = xz_stdin(&data);
        println!("cargo:warning={FEAT}: k{k} {} bytes (sha256 {sha}) -> {} bytes LZMA", data.len(), packed.len());
        total += packed.len();
        std::fs::write(out_dir.join(format!("bitstream_pc{k}.lzma")), &packed).expect("write bitstream_pc.lzma");
        lens.push(len.to_string());
        cks.push(cksum.to_string());
        tails.push(ff_tail.to_string());
    }
    println!("cargo:warning={FEAT}: ten variants, {total} bytes LZMA in all");
    rs += &format!("pub const PC_LEN: [usize; 10] = [{}];\n", lens.join(", "));
    rs += &format!("pub const PC_CKSUM: [u32; 10] = [{}];\n", cks.join(", "));
    rs += &format!("pub const PC_FF_TAIL: [usize; 10] = [{}];\n", tails.join(", "));
    std::fs::write(out_dir.join("pinfind_sweep10.rs"), rs).expect("write pinfind_sweep10.rs");
}

/// `ps-sweep11`: the scan core as an LZMA source (`bitstream_scan.lzma`)
/// and its constants (`pinfind_sweep11.rs`). Hard checks first: a wrong
/// file fails the build.
fn scan_stream(out_dir: &Path) {
    const FEAT: &str = "ps-sweep11";
    println!("cargo:rerun-if-env-changed=NETGD_SCAN_RBF");
    let path = std::env::var("NETGD_SCAN_RBF").unwrap_or_else(|_| SCAN_RBF.to_string());
    println!("cargo:rerun-if-changed={path}");
    let (len, want_sha, want_ck, hdr_bits, ff_tail) = SCAN;
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{FEAT}: cannot read the scan core {path} ({e}); set NETGD_SCAN_RBF to out-ci/scan-run1/scan-ep2c5-rbf/scan.rbf")
    });
    assert_eq!(data.len(), len, "{FEAT}: {path} is not the scan.rbf of the sweep-11 table (length)");
    let sha = sha256_hex(&data);
    assert_eq!(sha, want_sha, "{FEAT}: {path} is not the scan.rbf of the sweep-11 table (sha256)");
    let cksum = posix_cksum(&data);
    assert_eq!(cksum, want_ck, "{FEAT}: {path} is not the scan.rbf of the sweep-11 table (cksum)");
    assert!(data[..16].iter().all(|&b| b == 0xff), "{FEAT}: no 16 x ff head");
    for at in [0x10, 0x19, 0x22] {
        assert!(data[at] == 0x6a && data[at..at + 9] == data[0x10..0x19], "{FEAT}: no header copy at {at:#x}");
        assert_eq!(data[at + 1], 0xde, "{FEAT}: header option byte at {:#x} is not DE", at + 1);
    }
    assert_eq!(u32::from_le_bytes([data[0x15], data[0x16], data[0x17], data[0x18]]), hdr_bits, "{FEAT}: the header's bit count");
    assert!(
        data[ff_tail..].iter().all(|&b| b == 0xff) && data[ff_tail - 1] != 0xff,
        "{FEAT}: the trailing ff run does not start at {ff_tail}"
    );
    let packed = xz_stdin(&data);
    println!("cargo:warning={FEAT}: scan.rbf {} bytes (sha256 {sha}) -> {} bytes LZMA", data.len(), packed.len());
    std::fs::write(out_dir.join("bitstream_scan.lzma"), &packed).expect("write bitstream_scan.lzma");
    let rs = format!(
        "// From {path}, generated by build.rs (not in the repository).
pub const SCAN_LEN: usize = {len};
pub const SCAN_CKSUM: u32 = {cksum};
pub const SCAN_FF_TAIL: usize = {ff_tail};
"
    );
    std::fs::write(out_dir.join("pinfind_sweep11.rs"), rs).expect("write pinfind_sweep11.rs");
}

/// The Quartus zero-nibble groups of a Cyclone II .rbf from byte
/// [`SCAN2_HEAD`] on: (all nibbles, nibble index of each group's mask, the
/// group's 4 output nibbles). Nibbles in wire order (low half first).
fn nib_groups(data: &[u8]) -> (Vec<u8>, Vec<usize>, Vec<[u8; 4]>) {
    let n: Vec<u8> = data.iter().flat_map(|&b| [b & 15, b >> 4]).collect();
    let (mut pos, mut out) = (Vec::new(), Vec::new());
    let mut i = 2 * SCAN2_HEAD;
    while i < n.len() {
        let m = n[i];
        if i + 1 + m.count_ones() as usize > n.len() {
            break;
        }
        pos.push(i);
        let mut j = i + 1;
        let mut g = [0u8; 4];
        for (t, v) in g.iter_mut().enumerate() {
            if m >> t & 1 != 0 {
                *v = n[j];
                j += 1;
            }
        }
        out.push(g);
        i = j;
    }
    (n, pos, out)
}

/// `ps-sweep12`: the scan2 variants (v0 LZMA, v1 / v2 as prefixes over v0)
/// and their constants (`pinfind_sweep12.rs`). Hard checks first; then the
/// delta is worked out, must equal the table's, and the rebuilt v1 / v2
/// must be the files byte for byte (SHA-256).
fn scan2_streams(out_dir: &Path) {
    const FEAT: &str = "ps-sweep12";
    println!("cargo:rerun-if-env-changed=NETGD_SCAN2_DIR");
    let dir = std::env::var("NETGD_SCAN2_DIR").unwrap_or_else(|_| SCAN2_DIR.to_string());
    let mut files = Vec::new();
    for &(v, len, want_sha, want_ck, hdr_bits, ff_tail, _, _) in SCAN2.iter() {
        let path = format!("{dir}/scan2-ep2c5-v{v}-rbf/scan2_v{v}.rbf");
        println!("cargo:rerun-if-changed={path}");
        let data = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{FEAT}: cannot read scan2 v{v} at {path} ({e}); set NETGD_SCAN2_DIR to out-ci/scan2-run1"));
        assert_eq!(data.len(), len, "{FEAT}: {path} is not scan2 v{v} of the sweep-12 table (length)");
        let sha = sha256_hex(&data);
        assert_eq!(sha, want_sha, "{FEAT}: {path} is not scan2 v{v} of the sweep-12 table (sha256)");
        assert_eq!(posix_cksum(&data), want_ck, "{FEAT}: {path} is not scan2 v{v} of the sweep-12 table (cksum)");
        assert!(data[..16].iter().all(|&b| b == 0xff), "{FEAT}: v{v}: no 16 x ff head");
        for at in [0x10, 0x19, 0x22] {
            assert!(data[at] == 0x6a && data[at..at + 9] == data[0x10..0x19], "{FEAT}: v{v}: no header copy at {at:#x}");
            assert_eq!(data[at + 1], 0xde, "{FEAT}: v{v}: header option byte at {:#x} is not DE", at + 1);
        }
        assert_eq!(u32::from_le_bytes([data[0x15], data[0x16], data[0x17], data[0x18]]), hdr_bits, "{FEAT}: v{v}: the header's bit count");
        assert!(
            data[ff_tail..].iter().all(|&b| b == 0xff) && data[ff_tail - 1] != 0xff,
            "{FEAT}: v{v}: the trailing ff run does not start at {ff_tail}"
        );
        files.push(data);
    }
    let (n0, p0, g0) = nib_groups(&files[0]);
    let mut rs = format!("// From {dir}, generated by build.rs (not in the repository).\n");
    let mut pre_total = 0;
    for &(v, len, want_sha, _, _, _, want_pre, want_base) in SCAN2.iter().skip(1) {
        let (nk, pk, gk) = nib_groups(&files[v]);
        let last = (0..g0.len().min(gk.len())).rev().find(|&i| g0[i] != gk[i]).expect("v differs from v0");
        let g = last + 1;
        let (pre, base) = (pk[g], p0[g]);
        assert_eq!((pre, base), (want_pre, want_base), "{FEAT}: v{v}: the delta is not psload::sweep12's");
        // Rebuild: prefix nibbles, v0 from `base`, F pad, to the length.
        let mut r: Vec<u8> = nk[..pre].to_vec();
        r.extend_from_slice(&n0[base..]);
        r.resize(2 * len, 0xF);
        let bytes: Vec<u8> = r.chunks(2).map(|c| c[0] | c[1] << 4).collect();
        assert_eq!(sha256_hex(&bytes), want_sha, "{FEAT}: v{v}: v0 + prefix does not rebuild the file");
        let pb = &files[v][..pre.div_ceil(2)];
        pre_total += pb.len();
        std::fs::write(out_dir.join(format!("scan2_pre{v}.bin")), pb).expect("write scan2_pre.bin");
        println!(
            "cargo:warning={FEAT}: v{v} = {} prefix bytes ({pre} nibbles, last differing group {last}) + v0 from nibble {base}",
            pb.len()
        );
    }
    let packed = xz_stdin(&files[0]);
    println!(
        "cargo:warning={FEAT}: v0 {} bytes -> {} bytes LZMA; v1 + v2 prefixes {pre_total} bytes",
        files[0].len(),
        packed.len()
    );
    std::fs::write(out_dir.join("bitstream_scan2_v0.lzma"), &packed).expect("write bitstream_scan2_v0.lzma");
    let col = |f: &dyn Fn(&Scan2Row) -> String| SCAN2.iter().map(f).collect::<Vec<_>>().join(", ");
    rs += &format!("pub const S2_LEN: [usize; 3] = [{}];\n", col(&|e| e.1.to_string()));
    rs += &format!("pub const S2_CKSUM: [u32; 3] = [{}];\n", col(&|e| e.3.to_string()));
    rs += &format!("pub const S2_FF_TAIL: [usize; 3] = [{}];\n", col(&|e| e.5.to_string()));
    rs += &format!("pub const S2_PRE_NIBS: [u32; 3] = [{}];\n", col(&|e| e.6.to_string()));
    rs += &format!("pub const S2_BASE_NIB: [u32; 3] = [{}];\n", col(&|e| e.7.to_string()));
    std::fs::write(out_dir.join("pinfind_sweep12.rs"), rs).expect("write pinfind_sweep12.rs");
}

/// `ps-run4`: the v55g image as an LZMA source (`bitstream_v55g.lzma`) and
/// its constants (`pinfind_run4.rs`). Hard checks first: a wrong file fails
/// the build. Nothing of it is written into the repository.
/// (`ps-v55s`: the same for the v55s image, written under the same names.)
fn v55g_stream(out_dir: &Path, feat: &str, env: &str, default: &str, img: (usize, &str, u32, u32, usize)) {
    #[allow(non_snake_case)]
    let FEAT = feat;
    println!("cargo:rerun-if-env-changed={env}");
    let path = std::env::var(env).unwrap_or_else(|_| default.to_string());
    println!("cargo:rerun-if-changed={path}");
    let (len, want_sha, want_ck, hdr_bits, ff_tail) = img;
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{FEAT}: cannot read the FPGA image {path} ({e}); set {env} to {default}")
    });
    assert_eq!(data.len(), len, "{FEAT}: {path} is not the v55g.rbf of the run-4 table (length)");
    let sha = sha256_hex(&data);
    assert_eq!(sha, want_sha, "{FEAT}: {path} is not the v55g.rbf of the run-4 table (sha256)");
    let cksum = posix_cksum(&data);
    assert_eq!(cksum, want_ck, "{FEAT}: {path} is not the v55g.rbf of the run-4 table (cksum)");
    assert!(data[..16].iter().all(|&b| b == 0xff), "{FEAT}: no 16 x ff head");
    for at in [0x10, 0x19, 0x22] {
        assert!(data[at] == 0x6a && data[at..at + 9] == data[0x10..0x19], "{FEAT}: no header copy at {at:#x}");
        assert_eq!(data[at + 1], 0xde, "{FEAT}: header option byte at {:#x} is not DE", at + 1);
    }
    assert_eq!(u32::from_le_bytes([data[0x15], data[0x16], data[0x17], data[0x18]]), hdr_bits, "{FEAT}: the header's bit count");
    assert!(
        data[ff_tail..].iter().all(|&b| b == 0xff) && data[ff_tail - 1] != 0xff,
        "{FEAT}: the trailing ff run does not start at {ff_tail}"
    );
    let packed = xz_stdin(&data);
    println!("cargo:warning={FEAT}: v55g.rbf {} bytes (sha256 {sha}) -> {} bytes LZMA", data.len(), packed.len());
    std::fs::write(out_dir.join("bitstream_v55g.lzma"), &packed).expect("write bitstream_v55g.lzma");
    let rs = format!(
        "// From {path}, generated by build.rs (not in the repository).
pub const V55G_LEN: usize = {len};
pub const V55G_CKSUM: u32 = {cksum};
pub const V55G_FF_TAIL: usize = {ff_tail};
"
    );
    std::fs::write(out_dir.join("pinfind_run4.rs"), rs).expect("write pinfind_run4.rs");
}

/// SHA-256 (FIPS 180-4) as lower-case hex, for the one-file check above
/// (no build dependency for it).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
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
    // GDEMU 6.0 (`board-v60`, bootcore `layout-16k`): the 16 KB resident,
    // the app at 0x84000 (link/sam3u2e_resident16.x, owner decision R211).
    let v60 = std::env::var_os("CARGO_FEATURE_BOARD_V60").is_some();
    let src = match (resident, v60) {
        (true, true) => format!("link/{part}_resident16.x"),
        (true, false) => format!("link/{part}_resident.x"),
        _ => format!("link/{part}.x"),
    };
    println!("cargo:rerun-if-changed={src}");
    let script = std::fs::read(&src).unwrap_or_else(|e| panic!("cannot read {src}: {e}"));
    std::fs::write(out_dir.join("memory.x"), script).expect("write memory.x");
    println!("cargo:rustc-link-search={}", out_dir.display());
    println!(
        "cargo:warning=part: {part}{}",
        match (resident, v60) {
            (true, true) => " (16 KB resident layout, app at 0x00084000)",
            (true, false) => " (resident layout, app at 0x00082000)",
            _ => "",
        }
    );

    // defmt's formatting is not free on a part with 28 KB less flash, and
    // DEFMT_LOG is read by defmt's own build script, so it cannot be set from
    // here -- it has to be in the environment of the whole build.
    // The pin-finder reports over RTT only, and is small: keep its logging.
    if part == "sam3u2e"
        && std::env::var_os("CARGO_FEATURE_PINFIND").is_none()
        && std::env::var_os("CARGO_FEATURE_PS_B1").is_none()
        && std::env::var_os("CARGO_FEATURE_B4").is_none()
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
