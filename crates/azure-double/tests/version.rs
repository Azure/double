//! Tests for the version line that `azure-double --version` prints.

#[path = "support/build_version.rs"]
mod build_version;

use std::process::Command;

use build_version::build_version;

#[test]
fn version_names_the_build() {
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .arg("--version")
        .output()
        .expect("the azure-double binary starts");

    let stdout = String::from_utf8(output.stdout).expect("standard output is UTF-8");
    assert_eq!(stdout, format!("azure-double {}\n", build_version()));
    assert_eq!(output.status.code(), Some(0));
}

/// A build that `cargo xtask package` didn't make, of a manifest that no release stamped, has no
/// commit to name, so it says it's a development build rather than print a release's version.
#[test]
fn an_unpackaged_build_of_an_unstamped_manifest_is_not_a_release() {
    if option_env!("AZURE_DOUBLE_VERSION").is_some() || !env!("CARGO_PKG_VERSION_PRE").is_empty()
    {
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .arg("--version")
        .output()
        .expect("the azure-double binary starts");

    assert_eq!(
        String::from_utf8(output.stdout).expect("standard output is UTF-8"),
        format!("azure-double {}-dev\n", env!("CARGO_PKG_VERSION"))
    );
}