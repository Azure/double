//! Tests for the version line that `azure-double --version` prints.

use std::process::Command;

#[test]
fn version_matches_package() {
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .arg("--version")
        .output()
        .expect("the azure-double binary starts");

    let stdout = String::from_utf8(output.stdout).expect("standard output is UTF-8");
    assert_eq!(
        stdout,
        format!("azure-double {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(output.status.code(), Some(0));
}
