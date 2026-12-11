//! Tests for `cargo xtask lint-map`, which compares the guideline-to-lint map in the
//! contribution-review Rust reference with `[workspace.lints]` and the review
//! checklist.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const CONFIGURED: &str = "`clippy::unwrap_used`";
const MAP_SOURCE: &str = "https://rust-lang.github.io/rust-clippy/stable/index.html#unwrap_used";
const CHECKLIST_SOURCE: &str = "[Precise names](https://microsoft.github.io/rust-guidelines/guidelines/universal/#M-WEASEL-WORDS) |";

fn reference() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits in the workspace root")
        .join(".github/skills/contribution-review/references/rust-conventions.md");
    fs::read_to_string(path).expect("the reference is readable")
}

fn lint_map(reference: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("lint-map").args(reference);
    command.output().expect("xtask starts")
}

/// Runs the check on a fixture copy of the reference edited by `edit`, then
/// removes the copy. The edit must change the copy.
fn lint_map_on_copy(name: &str, edit: impl FnOnce(&str) -> String) -> Output {
    let original = reference();
    let contents = edit(&original);
    assert_ne!(
        contents, original,
        "the {name} fixture edit changed nothing"
    );
    let copy: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("lint-map-{name}-{}.md", process::id()));
    fs::write(&copy, contents).expect("the fixture copy is written");
    let output = lint_map(Some(&copy));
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
fn lint_map_matches_workspace() {
    let output = lint_map(None);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn lint_map_rejects_omitted_lint() {
    let output = lint_map_on_copy("omitted", |map| {
        map.lines()
            .filter(|line| !line.contains(CONFIGURED))
            .flat_map(|line| [line, "\n"])
            .collect()
    });

    assert_rejected_naming(&output, "clippy::unwrap_used");
}

#[test]
fn lint_map_rejects_unconfigured_lint() {
    let output = lint_map_on_copy("unconfigured", |map| {
        map.replacen(
            CONFIGURED,
            "`clippy::unwrap_used`, `clippy::expect_used`",
            1,
        )
    });

    assert_rejected_naming(&output, "clippy::expect_used");
}

#[test]
fn lint_map_accepts_map_source_in_checklist_review_cell() {
    let output = lint_map_on_copy("review-cell", |map| {
        map.replacen(
            "Can a stalled owner block another operation?",
            &format!("Can a stalled owner block another operation? See [unwrap]({MAP_SOURCE})."),
            1,
        )
    });

    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("no link in the review checklist's Source column also appears in the map's Source column"),
        "the success line overstates the check:\n{stdout}"
    );
}

#[test]
fn lint_map_rejects_checklist_citing_enforced_source() {
    let output = lint_map_on_copy("shared", |map| {
        map.replacen(
            CHECKLIST_SOURCE,
            &format!(
                "{}, [unwrap]({MAP_SOURCE}) |",
                CHECKLIST_SOURCE.trim_end_matches(" |")
            ),
            1,
        )
    });

    assert_rejected_naming(&output, MAP_SOURCE);
}
