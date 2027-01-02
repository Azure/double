//! Declares the verifier-only feature without enabling it in product builds.

fn main() {
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
}
