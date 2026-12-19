//! Tests for `cargo xtask flags`, which checks the feature flag declaration against the workspace
//! version and the code that reads each flag.
//!
//! Each fixture is a folder laid out like the workspace: `crates/azure-double/Cargo.toml` holds
//! the workspace version, and the check reads the Rust sources under `crates`. The fixtures share
//! the workspace's declaration, which `cargo xtask flags` is built with. The unit tests in
//! `xtask/src/flags.rs` use synthetic declarations for the lifetime and literal-spelling rules.

use std::fs;
use std::path::Path;
use std::process::{self, Command, Output};

use azure_double_flags::{FLAGS, ReleaseVersion};

fn flags(root: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("flags").args(root);
    command.output().expect("xtask starts")
}

/// The latest version that adds a flag or turns one on by default, the earliest version at which
/// every declared flag exists. With no flags, any version works.
fn declared_version() -> ReleaseVersion {
    FLAGS
        .iter()
        .flat_map(|flag| [Some(flag.added), flag.on_by_default])
        .flatten()
        .max()
        .unwrap_or(ReleaseVersion::new(0, 0, 0))
}

/// A read of each declared flag, one per line.
fn reads_of_each_flag() -> String {
    FLAGS
        .iter()
        .flat_map(|flag| ["    let _ = flags.is_on(\"", flag.name, "\");\n"])
        .collect()
}

/// Runs the check on a fixture workspace at [`declared_version`] whose one source file holds
/// `source`, then removes the fixture.
fn flags_on_fixture(name: &str, source: &str) -> Output {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flags-{name}-{}", process::id()));
    let product = root.join("crates/azure-double");
    fs::create_dir_all(product.join("src")).expect("the fixture folders are created");
    fs::write(
        product.join("Cargo.toml"),
        format!(
            "[package]\nname = \"azure-double\"\nversion = \"{}\"\n",
            declared_version()
        ),
    )
    .expect("the fixture manifest is written");
    fs::write(product.join("src/main.rs"), source).expect("the fixture source is written");
    let output = flags(Some(&root));
    fs::remove_dir_all(&root).expect("the fixture is removed");
    output
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_rejected_naming(output: &Output, expected: &[&str]) {
    let stderr = stderr(output);
    assert!(!output.status.success(), "the check passed:\n{stderr}");
    for text in expected {
        assert!(
            stderr.contains(text),
            "the error doesn't name {text}:\n{stderr}"
        );
    }
}

#[test]
fn flags_match_workspace() {
    let output = flags(None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn flags_reject_a_read_of_an_undeclared_flag() {
    let output = flags_on_fixture(
        "undeclared",
        "fn guarded(flags: &Flags) -> bool {\n    flags.is_on(\"no-such-flag\")\n}\n",
    );

    assert_rejected_naming(
        &output,
        &["crates/azure-double/src/main.rs:2", "no-such-flag"],
    );
}

#[test]
fn flags_reject_a_raw_method_read_of_an_undeclared_flag() {
    let output = flags_on_fixture(
        "raw-method",
        "fn guarded(flags: &Flags) -> bool {\n    flags.r#is_on(\"no-such-flag\")\n}\n",
    );

    assert_rejected_naming(
        &output,
        &[
            "crates/azure-double/src/main.rs:2: reads the flag no-such-flag, which FLAGS in crates/azure-double-flags doesn't declare",
        ],
    );
}

#[test]
fn flags_reject_a_read_without_a_string_literal() {
    let output = flags_on_fixture(
        "variable",
        "fn guarded(flags: &Flags, name: &str) -> bool {\n    flags.is_on(name)\n}\n",
    );

    assert_rejected_naming(
        &output,
        &["crates/azure-double/src/main.rs:2", "string literal"],
    );
}

#[test]
fn flags_reject_a_computed_argument_starting_with_a_string_literal() {
    let output = flags_on_fixture(
        "computed",
        &format!(
            "fn main() {{\n    let _ = flags.is_on(\"preview\".trim());\n{}}}\n",
            reads_of_each_flag()
        ),
    );

    assert_rejected_naming(
        &output,
        &["crates/azure-double/src/main.rs:2", "string literal"],
    );
}

#[test]
fn flags_require_one_string_literal_with_at_most_one_trailing_comma() {
    for (name, arguments) in [
        ("extra-argument", r#""preview", "preview""#),
        ("extra-comma", r#""preview",,"#),
        ("suffixed", r#""preview"suffix"#),
        ("bytes", r#"b"preview""#),
        ("empty", ""),
    ] {
        let output = flags_on_fixture(
            name,
            &format!(
                "fn main() {{\n    let _ = flags.is_on({arguments});\n{}}}\n",
                reads_of_each_flag()
            ),
        );

        assert_rejected_naming(
            &output,
            &["crates/azure-double/src/main.rs:2", "string literal"],
        );
    }
}

#[test]
fn flags_accept_prose_that_mentions_a_read() {
    let output = flags_on_fixture(
        "prose",
        &format!(
            "/// Handlers check a flag with flags.is_on(name).\nfn main() {{\n{}    // was flags.is_on(\"no-such-flag\")\n    let _ = \"flags.is_on(NAME)\";\n}}\n",
            reads_of_each_flag()
        ),
    );

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn flags_reject_a_source_they_cant_tokenize() {
    let output = flags_on_fixture("tokens", "fn main() {\n    let text = \"unterminated;\n}\n");

    assert_rejected_naming(
        &output,
        &["crates/azure-double/src/main.rs:2", "can't tokenize"],
    );
}
