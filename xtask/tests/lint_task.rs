//! `cargo xtask lint` runs the lint steps of `cargo xtask ci`, in the same order and with the
//! same commands. Its only argument is `--staged`, which `xtask/tests/lint_content.rs` tests.
//!
//! Each test gives the task a Cargo that doesn't exist, so every step fails to start and no
//! check runs. The task still prints the command of each step it tries.

use std::process::{Command, Output};

const LINT_STEPS: [&str; 9] = [
    "fmt",
    "clippy",
    "doc",
    "lint-fixtures",
    "lint-map",
    "content",
    "release-notes",
    "coverage",
    "deny",
];

fn xtask(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .env("CARGO", "nonexistent-cargo-for-lint-test")
        .env_remove("DOUBLE_TEST_CI_STEPS")
        .output()
        .expect("the xtask executable starts")
}

/// Returns the `==> <step>: <command>` lines of a task's standard output.
fn step_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with("==> "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn lint_runs_only_the_lint_steps_in_order() {
    let out = xtask(&["lint"]);

    let names: Vec<String> = step_lines(&out)
        .iter()
        .map(|line| line["==> ".len()..line.find(':').unwrap()].to_owned())
        .collect();
    assert_eq!(names, LINT_STEPS);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(
            "9 of 9 steps failed: fmt, clippy, doc, lint-fixtures, lint-map, content, release-notes, coverage, deny"
        ),
        "{stderr}"
    );
}

#[test]
fn lint_runs_each_step_with_the_command_ci_runs() {
    let ci = step_lines(&xtask(&["ci"]));
    let lint = step_lines(&xtask(&["lint"]));

    assert_eq!(ci.len(), 14, "{ci:?}");
    assert_eq!(lint.len(), LINT_STEPS.len(), "{lint:?}");
    let shared: Vec<&String> = ci.iter().filter(|line| lint.contains(line)).collect();
    assert_eq!(shared, lint.iter().collect::<Vec<_>>());
}

#[test]
fn lint_rejects_arguments_without_starting_a_step() {
    for args in [vec!["lint", "extra"], vec!["lint", "--runtime", "podman"]] {
        let out = xtask(&args);

        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("Usage: cargo xtask lint"), "{stderr}");
        assert_eq!(out.stdout, Vec::<u8>::new());
    }
}
