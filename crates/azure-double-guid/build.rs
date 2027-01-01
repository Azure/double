//! Declares the feature that enables the separate Verus proof package.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
}
