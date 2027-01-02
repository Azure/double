//! Declares the verifier-only feature without linking Verus into the product build.

fn main() {
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
}
