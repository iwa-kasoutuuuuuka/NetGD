//! Does an `.ogfw` / `NETGD.OGF` pass the resident's first pass (header,
//! target, layout, destination, length, payload CRC, vectors, descriptor,
//! trailer)? The same `ogfw` code the resident runs on the card's file.
//!
//! ```text
//! cargo run --example check_ogf --features layout-16k -- NETGD.OGF [2e|4e]   (in mcu/bootcore)
//! ```

use bootcore::ogfw::{check_header, parse_header, ImageStream};
use bootcore::part::Part;

fn main() {
    let mut a = std::env::args().skip(1);
    let path = a.next().expect("usage: check_ogf <file> [2e|4e]");
    let part = if a.next().as_deref() == Some("4e") { Part::Sam3u4e } else { Part::Sam3u2e };
    let file = std::fs::read(&path).unwrap();
    let mut off = 0usize;
    let mut n = 0;
    while off < file.len() {
        let blk: &[u8; 512] = file[off..off + 512].try_into().expect("truncated header");
        let h = parse_header(blk).unwrap_or_else(|e| panic!("image {n}: header {e:?}"));
        check_header(&h, part).unwrap_or_else(|e| panic!("image {n}: {e:?}"));
        let mut st = ImageStream::new(&h, part);
        let body = &file[off + 512..off + 512 + h.len as usize];
        for ch in body.chunks(512) {
            let mut b = [0xFFu8; 512];
            b[..ch.len()].copy_from_slice(ch);
            st.feed(&b).unwrap_or_else(|e| panic!("image {n}: {e:?}"));
        }
        st.finish().unwrap_or_else(|e| panic!("image {n}: {e:?}"));
        println!(
            "OK: image {n} kind {} dest {:#x} len {} layout {:#x} (bootcore APP_BASE {:#x}, APP_MAX_LEN {:#x})",
            h.kind,
            h.dest,
            h.len,
            h.layout,
            bootcore::app::APP_BASE,
            bootcore::app::APP_MAX_LEN
        );
        off += 512 + h.len as usize;
        n += 1;
    }
}
