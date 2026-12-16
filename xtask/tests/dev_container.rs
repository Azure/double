//! Tests for `cargo xtask dev-container-pins`, which compares the version pins in
//! the dev container's Containerfile with the files CI reads them from.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

fn containerfile() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits in the workspace root")
        .join(".devcontainer/Containerfile");
    fs::read_to_string(path).expect("the Containerfile is readable")
}

fn dev_container_pins(containerfile: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("dev-container-pins").args(containerfile);
    command.output().expect("xtask starts")
}

/// Runs the check on a copy of the Containerfile with the line that starts with
/// `prefix` replaced by `replacement`, then removes the copy.
fn dev_container_pins_on_copy(name: &str, prefix: &str, replacement: &str) -> Output {
    let original = containerfile();
    let contents: String = original
        .lines()
        .map(|line| {
            if line.starts_with(prefix) {
                replacement
            } else {
                line
            }
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    assert_ne!(
        contents.trim_end(),
        original.trim_end(),
        "the {name} fixture edit changed nothing"
    );
    let copy: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "dev-container-{name}-{}.Containerfile",
        process::id()
    ));
    fs::write(&copy, contents).expect("the fixture copy is written");
    let output = dev_container_pins(Some(&copy));
    fs::remove_file(&copy).expect("the fixture copy is removed");
    output
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_rejected_naming(output: &Output, name: &str) {
    let stderr = stderr(output);
    assert!(!output.status.success(), "the check passed:\n{stderr}");
    assert!(
        stderr.contains(name),
        "the error doesn't name {name}:\n{stderr}"
    );
}

#[test]
fn dev_container_pins_match_workspace() {
    let output = dev_container_pins(None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn dev_container_pins_reject_other_base_image() {
    let output = dev_container_pins_on_copy(
        "image",
        "FROM ",
        "FROM mcr.microsoft.com/azurelinux/core:4-2026010101@sha256:0000000000000000000000000000000000000000000000000000000000000000",
    );

    assert_rejected_naming(&output, "FROM");
}

#[test]
fn dev_container_pins_reject_other_toolchain() {
    let output = dev_container_pins_on_copy(
        "toolchain",
        "ARG RUST_TOOLCHAIN=",
        "ARG RUST_TOOLCHAIN=1.0.0",
    );

    assert_rejected_naming(&output, "RUST_TOOLCHAIN");
}

#[test]
fn dev_container_pins_reject_other_rustup_version() {
    let output =
        dev_container_pins_on_copy("rustup", "ARG RUSTUP_VERSION=", "ARG RUSTUP_VERSION=1.0.0");

    assert_rejected_naming(&output, "RUSTUP_VERSION");
}

#[test]
fn dev_container_pins_reject_other_rustup_hash() {
    let output = dev_container_pins_on_copy(
        "rustup-hash",
        "ARG RUSTUP_SHA256=",
        "ARG RUSTUP_SHA256=0000000000000000000000000000000000000000000000000000000000000000",
    );

    assert_rejected_naming(&output, "RUSTUP_SHA256");
}

#[test]
fn dev_container_pins_reject_other_cargo_deny_version() {
    let output = dev_container_pins_on_copy(
        "cargo-deny",
        "ARG CARGO_DENY_VERSION=",
        "ARG CARGO_DENY_VERSION=0.0.1",
    );

    assert_rejected_naming(&output, "CARGO_DENY_VERSION");
}

#[test]
fn dev_container_pins_reject_missing_pin() {
    let output = dev_container_pins_on_copy("missing", "ARG CARGO_DENY_VERSION=", "");

    assert_rejected_naming(&output, "CARGO_DENY_VERSION");
}
