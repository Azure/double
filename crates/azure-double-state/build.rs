//! The same source serves two manifests. Only the proof manifest defines the `verus` feature.

fn main() {
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
}
