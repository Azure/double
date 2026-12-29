//! Tests for `cargo xtask dev-container-pins`, which compares the rustup and
//! cargo-deny pins in the dev container's, the acceptance tools image's, and the
//! sample's Containerfiles with `xtask/ci/prepare.sh`, which CI installs them from.

use std::fs;
use std::path::Path;
use std::process::{self, Command, Output};

const DEV_CONTAINER: &str = ".devcontainer/Containerfile";
const ACCEPTANCE: &str = "factory/checks/acceptance/Containerfile";
const SAMPLE: &str = "samples/contoso-dotnet/.devcontainer/Containerfile";

fn dev_container_pins(containerfile: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("dev-container-pins").args(containerfile);
    command.output().expect("xtask starts")
}

fn workspace_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits in the workspace root")
        .join(relative);
    fs::read_to_string(path).expect("the Containerfile is readable")
}

/// Runs the check on a copy of the workspace's Containerfile at `relative`, at a
/// path that ends with `relative`, then removes the copy. With an `edit`, the
/// copy has each line that starts with its prefix replaced by its replacement.
fn pins_on_copy(relative: &str, name: &str, edit: Option<(&str, &str)>) -> Output {
    let original = workspace_file(relative);
    let contents: String = original
        .lines()
        .map(|line| match edit {
            Some((prefix, replacement)) if line.starts_with(prefix) => replacement,
            _ => line,
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    if edit.is_some() {
        assert_ne!(
            contents.trim_end(),
            original.trim_end(),
            "the {name} fixture edit changed nothing"
        );
    }
    pins_for_contents(relative, name, &contents)
}

fn pins_for_contents(relative: &str, name: &str, contents: &str) -> Output {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("dev-container-{name}-{}", process::id()));
    let copy = directory.join(relative);
    fs::create_dir_all(copy.parent().expect("the copy has a folder"))
        .expect("the fixture folder is created");
    fs::write(&copy, contents).expect("the fixture copy is written");
    let output = dev_container_pins(Some(&copy));
    fs::remove_dir_all(&directory).expect("the fixture copy is removed");
    output
}

/// Runs the check on a copy of the dev container's Containerfile with the line
/// that starts with `prefix` replaced by `replacement`.
fn dev_container_pins_on_copy(name: &str, prefix: &str, replacement: &str) -> Output {
    pins_on_copy(DEV_CONTAINER, name, Some((prefix, replacement)))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Asserts that the check failed with one finding, which names `name`.
fn assert_rejected_naming(output: &Output, name: &str) {
    let stderr = stderr(output);
    assert!(!output.status.success(), "the check passed:\n{stderr}");
    assert!(
        stderr.contains(name),
        "the error doesn't name {name}:\n{stderr}"
    );
    assert!(
        stderr.ends_with("\n1 dev container pin findings\n"),
        "the error doesn't have exactly one finding:\n{stderr}"
    );
}

#[test]
fn dev_container_pins_match_workspace() {
    let output = dev_container_pins(None);

    assert!(output.status.success(), "{}", stderr(&output));
    for containerfile in [DEV_CONTAINER, ACCEPTANCE, SAMPLE] {
        assert!(
            stdout(&output).contains(containerfile),
            "the check doesn't name {containerfile}:\n{}",
            stdout(&output)
        );
    }
}

#[test]
fn dev_container_pins_match_acceptance_copy() {
    let output = pins_on_copy(ACCEPTANCE, "acceptance", None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn dev_container_pins_reject_acceptance_and_dev_container_aarch64_rustup_hash() {
    for (containerfile, name) in [
        (ACCEPTANCE, "acceptance-aarch64-rustup-hash"),
        (DEV_CONTAINER, "aarch64-rustup-hash"),
    ] {
        let output = pins_on_copy(
            containerfile,
            name,
            Some((
                "ARG RUSTUP_AARCH64_SHA256=",
                "ARG RUSTUP_AARCH64_SHA256=0000000000000000000000000000000000000000000000000000000000000000",
            )),
        );

        assert_rejected_naming(&output, "RUSTUP_AARCH64_SHA256");
    }
}

#[test]
fn dev_container_pins_match_sample_copy() {
    let output = pins_on_copy(SAMPLE, "sample", None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn dev_container_pins_reject_other_sample_rustup_hash() {
    let output = pins_on_copy(
        SAMPLE,
        "sample-rustup-hash",
        Some((
            "ARG RUSTUP_SHA256=",
            "ARG RUSTUP_SHA256=0000000000000000000000000000000000000000000000000000000000000000",
        )),
    );

    assert_rejected_naming(&output, "RUSTUP_SHA256");
}

#[test]
fn dev_container_pins_reject_other_sample_aarch64_rustup_hash() {
    let output = pins_on_copy(
        SAMPLE,
        "sample-aarch64-rustup-hash",
        Some((
            "ARG RUSTUP_AARCH64_SHA256=",
            "ARG RUSTUP_AARCH64_SHA256=0000000000000000000000000000000000000000000000000000000000000000",
        )),
    );

    assert_rejected_naming(&output, "RUSTUP_AARCH64_SHA256");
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
