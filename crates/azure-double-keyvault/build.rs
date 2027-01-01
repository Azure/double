//! The proof manifest builds `src/paging/range.rs` with a `verus` feature that production omits.

fn main() {
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
}
