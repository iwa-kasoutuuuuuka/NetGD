//! The resident's own linker script (no cortex-m-rt): resident.ld.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-search={dir}");
    println!("cargo:rustc-link-arg=-Tresident.ld");
    println!("cargo:rerun-if-changed=resident.ld");
}
