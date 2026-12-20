//! Tests for the version line that `azure-double --version` prints.

use std::process::Command;

#[path = "support/version.rs"]
mod version;

#[test]
fn version_is_the_build_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .arg("--version")
        .output()
        .expect("the azure-double binary starts");

    let stdout = String::from_utf8(output.stdout).expect("standard output is UTF-8");
    assert_eq!(stdout, format!("azure-double {}\n", version::expected()));
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn an_unstamped_build_without_a_version_is_a_development_build() {
    let manifest = env!("CARGO_PKG_VERSION");
    if manifest.contains(['-', '+'])
        || option_env!("AZURE_DOUBLE_VERSION").is_some_and(|version| !version.is_empty())
    {
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .arg("--version")
        .output()
        .expect("the azure-double binary starts");

    assert_eq!(
        String::from_utf8(output.stdout).expect("standard output is UTF-8"),
        format!("azure-double {manifest}-dev\n"),
        "a build that no release names doesn't claim the release's version"
    );
}
