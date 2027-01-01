//! A disposable checkout for the input checks and the live proof.

#[path = "scratch.rs"]
mod scratch;

use std::fs;
use std::path::Path;
use std::process::Command;

pub(super) use scratch::Scratch;

pub(super) const SOURCE: &str = "crates/azure-double-state/src/lib.rs";
pub(super) const PINS: &str = "xtask/ci/verus.toml";

/// A second production crate and its proof package, which only the disposable checkout has.
pub(super) const SAMPLE: &str = "crates/proof-sample/src/lib.rs";
pub(super) const SAMPLE_PROOF: &str = "crates/proof-sample/verus/Cargo.toml";
pub(super) const SAMPLE_TARGET: &str = "proof_sample::larger";
pub(super) const SAMPLE_LIST: &str = r#"
[[proofs]]
manifest = "crates/proof-sample/verus/Cargo.toml"
package = "proof-sample-proof"
production = "proof-sample"
source = "crates/proof-sample/src/lib.rs"
functions = ["proof_sample::larger"]
"#;

const SAMPLE_MANIFEST: &str = r#"[package]
name = "proof-sample"
version = "0.1.0"
edition.workspace = true
license.workspace = true
publish.workspace = true
"#;

const SAMPLE_LIBRARY: &str = r#"//! Returns the larger of two numbers.

#[cfg(feature = "verus")]
use vstd::prelude::*;

/// Returns the larger of `a` and `b`.
#[cfg_attr(feature = "verus", vstd::prelude::verus_spec(result =>
    ensures
        result >= a && result >= b,
        result == a || result == b,
))]
#[must_use]
pub fn larger(a: u64, b: u64) -> u64 {
    if a < b { b } else { a }
}
"#;

const SAMPLE_PROOF_MANIFEST: &str = r#"[package]
name = "proof-sample-proof"
version = "0.1.0"
edition = "2024"
license = "MIT"
publish = false

[package.metadata.verus]
verify = true

[lib]
name = "proof_sample"
path = "../src/lib.rs"

[features]
default = ["verus"]
verus = ["dep:vstd"]

[dependencies]
vstd = { version = "=0.0.0-2026-12-13-1030", optional = true }

[workspace]
"#;

const PACKAGE: &str = "\n\n[[package]]\n";

impl Scratch {
    pub(super) fn pilot(name: &str) -> Self {
        let dir = Self::new("xtask-verus", name);
        let git = Command::new("git")
            .args(["clone", "--quiet", "--no-local", "--depth=1", "--no-tags"])
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
            .arg(dir.as_ref())
            .output()
            .expect("git starts");
        assert!(
            git.status.success(),
            "{}",
            String::from_utf8_lossy(&git.stderr)
        );
        dir
    }

    /// Adds a second proof target to the checkout. The sample's locked dependencies are the
    /// state store proof's, without the state store's own dependencies.
    pub(super) fn pair(name: &str) -> Self {
        let pair = Self::pilot(name);
        pair.write("crates/proof-sample/Cargo.toml", SAMPLE_MANIFEST);
        pair.write(SAMPLE, SAMPLE_LIBRARY);
        pair.write(SAMPLE_PROOF, SAMPLE_PROOF_MANIFEST);
        let lock = pair.read("crates/azure-double-state/verus/Cargo.lock");
        let (header, packages) = lock.split_once(PACKAGE).expect("a locked package");
        // `arc-swap` brings `rustversion`, and `immutable-chunkmap` brings `arrayvec`.
        let own = ["arc-swap", "rustversion", "immutable-chunkmap", "arrayvec"];
        let packages: Vec<_> = packages
            .split(PACKAGE)
            .filter(|p| {
                !own.iter()
                    .any(|name| p.starts_with(&format!("name = \"{name}\"\n")))
            })
            .map(|p| {
                p.replace(
                    "name = \"azure-double-state-proof\"",
                    "name = \"proof-sample-proof\"",
                )
                .replace(" \"arc-swap\",\n", "")
                .replace(" \"immutable-chunkmap\",\n", "")
            })
            .collect();
        pair.write(
            "crates/proof-sample/verus/Cargo.lock",
            &format!("{header}{PACKAGE}{}", packages.join(PACKAGE)),
        );
        let lock = pair.read("Cargo.lock");
        let (header, packages) = lock.split_once(PACKAGE).expect("a locked package");
        let mut packages: Vec<_> = packages.split(PACKAGE).collect();
        let at = packages
            .iter()
            .position(|p| *p > "name = \"proof-sample\"")
            .expect("a later package");
        packages.insert(at, "name = \"proof-sample\"\nversion = \"0.1.0\"");
        pair.write(
            "Cargo.lock",
            &format!("{header}{PACKAGE}{}", packages.join(PACKAGE)),
        );
        let pins = pair.read(PINS);
        pair.write(PINS, &format!("{pins}{SAMPLE_LIST}"));
        pair
    }

    pub(super) fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).expect("read the disposable checkout")
    }

    pub(super) fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).expect("create the folder");
        fs::write(path, text).expect("write the disposable checkout");
    }

    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command.current_dir(self).arg("verus");
        command
    }

    pub(super) fn rejects(&self, file: &str, from: &str, to: &str, expected: &str) -> String {
        let path = self.path(file);
        let original = fs::read_to_string(&path).expect("read the pilot input");
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original, "no {from} in {file}");
        fs::write(&path, changed).expect("change the disposable copy");
        let output = self.command().output().expect("xtask starts");
        fs::write(path, original).expect("restore the input for the next case");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(1), "{from}: {stderr}");
        assert!(stderr.contains(expected), "expected {expected}: {stderr}");
        stderr
    }
}
