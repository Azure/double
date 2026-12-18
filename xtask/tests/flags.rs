//! Tests for `cargo xtask flags`, which checks the feature flag declaration against the workspace
//! version and the code that reads each flag.
//!
//! Each fixture is a folder laid out like the workspace: `crates/azure-double/Cargo.toml` holds
//! the workspace version, and the check reads the Rust sources under `crates`. The fixtures share
//! the workspace's declaration, which `cargo xtask flags` is built with, so a fixture is at a
//! version where every declared flag exists, and one that should pass reads each flag but `test`.

use std::fs;
use std::path::Path;
use std::process::{self, Command, Output};

use azure_double_flags::{FLAGS, Flag, ReleaseVersion, TEST};

fn test_flag() -> &'static Flag {
    FLAGS
        .iter()
        .find(|flag| flag.name == TEST)
        .expect("the declaration has the test flag")
}

fn flags(root: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("flags").args(root);
    command.output().expect("xtask starts")
}

/// The latest version that adds a flag or turns one on by default, the earliest version at which
/// every declared flag exists.
fn declared_version() -> ReleaseVersion {
    FLAGS
        .iter()
        .flat_map(|flag| [Some(flag.added), flag.on_by_default])
        .flatten()
        .max()
        .expect("the declaration has a flag")
}

/// A read of each declared flag but `test`, which no code needs to read, one per line.
fn reads_of_each_flag() -> String {
    FLAGS
        .iter()
        .filter(|flag| flag.name != TEST)
        .flat_map(|flag| ["    let _ = flags.is_on(\"", flag.name, "\");\n"])
        .collect()
}

/// Runs the check on a fixture workspace at [`declared_version`] whose one source file holds
/// `source`.
fn flags_on_fixture(name: &str, source: &str) -> Output {
    flags_on_fixture_at(name, &declared_version().to_string(), source)
}

/// Runs the check on a fixture workspace at `version` whose one source file holds `source`, then
/// removes the fixture.
fn flags_on_fixture_at(name: &str, version: &str, source: &str) -> Output {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flags-{name}-{}", process::id()));
    let product = root.join("crates/azure-double");
    fs::create_dir_all(product.join("src")).expect("the fixture folders are created");
    fs::write(
        product.join("Cargo.toml"),
        format!("[package]\nname = \"azure-double\"\nversion = \"{version}\"\n"),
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

const NO_READ: &str = "fn main() {}\n";

#[test]
fn flags_match_workspace() {
    let output = flags(None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn flags_accept_a_fixture_before_every_remove_by_version() {
    let output = flags_on_fixture(
        "before",
        &format!("fn main() {{\n{}}}\n", reads_of_each_flag()),
    );

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn flags_reject_a_flag_at_its_remove_by_version() {
    let remove_by = test_flag().remove_by.to_string();

    let output = flags_on_fixture_at("at", &remove_by, NO_READ);

    assert_rejected_naming(
        &output,
        &["flag test:", &format!("remove-by version {remove_by}")],
    );
}

#[test]
fn flags_reject_a_prerelease_of_the_remove_by_version() {
    let remove_by = test_flag().remove_by.to_string();

    let output = flags_on_fixture_at("prerelease", &format!("{remove_by}-rc.1"), NO_READ);

    assert_rejected_naming(
        &output,
        &["flag test:", &format!("remove-by version {remove_by}")],
    );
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
fn flags_reject_a_computed_argument_starting_with_a_declared_literal() {
    let output = flags_on_fixture(
        "computed",
        &format!(
            "fn main() {{\n    let _ = flags.is_on(\"test\".trim());\n{}}}\n",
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
        ("extra-argument", r#""test", "test""#),
        ("extra-comma", r#""test",,"#),
        ("suffixed", r#""test"suffix"#),
        ("bytes", r#"b"test""#),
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
fn flags_accept_equivalent_plain_escaped_and_raw_arguments() {
    let output = flags_on_fixture(
        "literal-spellings",
        &format!(
            r##"fn main() {{
    let _ = flags.is_on("test");
    let _ = flags.is_on("\x74e\u{{73}}t");
    let _ = flags.is_on(r#"test"#,);
{}}}
"##,
            reads_of_each_flag()
        ),
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let expected_reads = FLAGS.iter().filter(|flag| flag.name != TEST).count() + 3;
    assert!(
        stdout.contains(&format!("flag reads: {expected_reads};")),
        "{stdout}"
    );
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
