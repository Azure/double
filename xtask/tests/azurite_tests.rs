//! `cargo xtask azurite-tests` drives a stand-in `podman` on `PATH`: it stops without Podman,
//! passes when Mocha reports what `expected.toml` expects, fails on a regression, a new pass, a
//! new test file or a missing report, and removes its pod.

#![cfg(unix)]

#[path = "support/executable.rs"]
mod executable;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::json;

/// What the stand-in reports differently from a run that matches `expected.toml`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// A test that `expected.toml` lists as passing fails.
    Regression,
    /// A test that `expected.toml` doesn't list passes.
    NewPass,
    /// The tests image has a test file that `expected.toml` doesn't name.
    NewFile,
    /// Mocha writes no report for any file.
    NoReport,
    /// The server can't start.
    Server,
}

struct Run {
    output: Output,
    stdout: String,
    stderr: String,
    /// One line per Podman command, with its arguments.
    calls: String,
}

fn list() -> toml::Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/acceptance/storage/azurite-tests/expected.toml");
    fs::read_to_string(path)
        .expect("the test setup succeeds")
        .parse()
        .expect("expected.toml is TOML")
}

/// The first test file that lists a passing test, and that test.
fn listed() -> (String, String) {
    list()
        .iter()
        .find_map(|(file, value)| {
            let title = value.get("pass")?.as_array()?.first()?.as_str()?;
            Some((file.clone(), title.to_owned()))
        })
        .expect("expected.toml lists a passing test")
}

/// A Mocha report in which the listed tests of `file` pass, and one other test fails.
fn report(file: &str, entries: &toml::Value, faults: &[Fault]) -> String {
    let (changed_file, changed) = listed();
    let mut passes = Vec::new();
    let mut failures = vec![json!({ "fullTitle": "stand-in fails", "err": { "message": "501" } })];
    for title in entries["pass"].as_array().expect("pass is an array") {
        let test = json!({ "fullTitle": title.as_str(), "err": { "message": "broken" } });
        let regressed = faults.contains(&Fault::Regression)
            && file == changed_file
            && title.as_str() == Some(&changed);
        if regressed {
            failures.push(test);
        } else {
            passes.push(test);
        }
    }
    for title in entries
        .get("unproven")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        passes.push(json!({ "fullTitle": title.as_str() }));
    }
    if faults.contains(&Fault::NewPass) && file == changed_file {
        passes.push(json!({ "fullTitle": "stand-in starts passing" }));
    }
    json!({ "passes": passes, "failures": failures, "pending": [] }).to_string()
}

/// Runs the task against a stand-in `podman`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn run(name: &str, faults: &[Fault]) -> Run {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("azurite-tests-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let bin = scratch.join("bin");
    let reports = scratch.join("reports");
    fs::create_dir_all(&bin).expect("the test setup succeeds");
    fs::create_dir_all(&reports).expect("the test setup succeeds");
    let mut files = Vec::new();
    for (file, entries) in &list() {
        if file == "not_run" {
            for file in entries.as_array().expect("not_run is an array") {
                files.push(format!("tests/{}", file.as_str().expect("a file name")));
            }
            continue;
        }
        files.push(format!("tests/{file}"));
        fs::write(
            reports.join(file.replace('/', "_")),
            report(file, entries, faults),
        )
        .expect("the test setup succeeds");
    }
    if faults.contains(&Fault::NewFile) {
        files.push("tests/blob/added.test.ts".to_owned());
    }
    fs::write(scratch.join("files"), files.join("\n") + "\n").expect("the test setup succeeds");
    let executable = scratch.join("azure-double");
    fs::write(&executable, "a Linux executable").expect("the test setup succeeds");

    let s = scratch.display();
    let server = if faults.contains(&Fault::Server) {
        "echo 'Error: no such executable' >&2; exit 125"
    } else {
        "echo started"
    };
    let cat = if faults.contains(&Fault::NoReport) {
        "echo 'No such file or directory' >&2; exit 1".to_owned()
    } else {
        format!("cat '{s}/reports/'\"$(cat '{s}/current')\"")
    };
    let engine = format!(
        r#"#!/bin/sh
echo "$*" >> '{s}/calls.log'
for last in "$@"; do :; done
case "$1" in
  image) exit 1 ;;
  run)
    case "$*" in
      *" find "*) cat '{s}/files' ;;
      *--blob-port*) {server} ;;
      *) echo started ;;
    esac ;;
  exec)
    case "$*" in
      *oauth2*) echo '{{"access_token": "token"}}' ;;
      *listKeys*) echo '{{"keys": [{{"value": "synthetic-key"}}]}}' ;;
      *node_modules/.bin/mocha*) echo "${{last#tests/}}" | tr / _ > '{s}/current' ;;
      *results.json) {cat} ;;
    esac ;;
  pod) if [ "$2" = create ]; then echo 0f1e2d3c4b5a; fi ;;
esac
"#
    );
    executable::write_executable(&bin.join("podman"), &engine);

    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path)))
        .expect("the test setup succeeds");
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["azurite-tests", "--azure-double"])
        .arg(&executable)
        .arg("--output-directory")
        .arg(scratch.join("out"))
        .env("PATH", path)
        .output()
        .expect("xtask starts");
    Run {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        calls: fs::read_to_string(PathBuf::from(&scratch).join("calls.log")).unwrap_or_default(),
        output,
    }
}

impl Run {
    fn assert_fails_with(&self, message: &str) {
        assert_eq!(self.output.status.code(), Some(1), "{}", self.stderr);
        assert!(self.stdout.contains(message), "{}", self.stdout);
    }

    fn assert_removes_its_pod(&self) {
        assert!(
            self.calls
                .contains("pod rm --force --time 0 0f1e2d3c4b5a\n"),
            "{}",
            self.calls
        );
    }
}

#[test]
fn a_run_that_matches_the_list_passes_with_no_network_and_a_fresh_server_per_file() {
    let run = run("matches", &[]);
    assert!(run.output.status.success(), "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("The results match expected.toml."));
    assert!(run.calls.contains("--network none\n"), "{}", run.calls);
    assert!(run.calls.contains("AZURE_DOUBLE_ACCOUNT_KEY=synthetic-key"));
    let servers = run.calls.matches("--blob-port 10000").count();
    assert_eq!(servers, list().len() - 1, "{}", run.calls);
    run.assert_removes_its_pod();
}

#[test]
fn a_listed_test_that_fails_fails_the_run() {
    let (file, title) = listed();
    let run = run("regression", &[Fault::Regression]);
    run.assert_fails_with(&format!(
        "FAIL {file}: \"{title}\" is listed as passing, but it failed: broken"
    ));
    run.assert_fails_with("1 check(s) failed.");
}

#[test]
fn a_test_that_starts_passing_fails_the_run() {
    run("new-pass", &[Fault::NewPass])
        .assert_fails_with("\"stand-in starts passing\" passes and is not listed. Add it to pass");
}

#[test]
fn a_test_file_the_list_does_not_name_fails_the_run() {
    run("new-file", &[Fault::NewFile]).assert_fails_with("FAIL blob/added.test.ts:");
}

#[test]
fn a_file_without_a_report_fails_the_run() {
    let run = run("no-report", &[Fault::NoReport]);
    run.assert_fails_with("Mocha wrote no results");
    run.assert_removes_its_pod();
}

#[test]
fn a_server_that_does_not_start_stops_the_run_and_removes_the_pod() {
    let run = run("server", &[Fault::Server]);
    assert_eq!(run.output.status.code(), Some(1));
    assert!(run.stderr.contains("no such executable"), "{}", run.stderr);
    run.assert_removes_its_pod();
}

#[test]
fn the_task_needs_podman_and_an_executable() {
    for (args, message) in [
        (&["azurite-tests"][..], "Usage: cargo xtask azurite-tests"),
        (
            &["azurite-tests", "--azure-double", "azure-double"],
            "azurite-tests needs Podman on PATH",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .env("PATH", env!("CARGO_TARGET_TMPDIR"))
            .output()
            .expect("xtask starts");
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{stderr}");
    }
}
