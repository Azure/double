//! The source-similarity check reports matching spans with both locations and decides nothing.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/source-similarity")
}

/// Returns an empty directory under the system temporary directory for one test.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scratch(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("factory-similarity-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

/// Returns `text` followed by a code unit that isn't valid Unicode, so it can't become a `String`.
#[cfg(unix)]
fn not_utf8(text: &str) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0xff);
    OsString::from_vec(bytes)
}

/// Returns `text` followed by a code unit that isn't valid Unicode, so it can't become a `String`.
#[cfg(windows)]
fn not_utf8(text: &str) -> OsString {
    use std::os::windows::ffi::OsStringExt;
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0xd800);
    OsString::from_wide(&units)
}

/// Runs the check with `args` from `directory` and returns its output.
fn run(directory: &Path, args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_source-similarity"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

/// Runs the check on the fixture trees and returns its output and the report it wrote.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn check(name: &str, extra: &[&str]) -> (Output, Value) {
    let report = std::env::temp_dir().join(format!(
        "factory-similarity-report-{}-{name}.json",
        std::process::id()
    ));
    let out = Command::new(env!("CARGO_BIN_EXE_source-similarity"))
        .arg("--source")
        .arg(fixtures().join("source"))
        .arg("--references")
        .arg(fixtures().join("references"))
        .arg("--report")
        .arg(&report)
        .args(extra)
        .output()
        .unwrap();
    let value = fs::read(&report)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    let _ = fs::remove_file(&report);
    (out, value)
}

fn keys(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("not an object: {value:#}"))
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn similarity_reports_spans() {
    let (out, report) = check("spans", &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report:#}");
    let matches = report["matches"]
        .as_array()
        .unwrap_or_else(|| panic!("{report:#}"));
    assert_eq!(
        matches,
        &[
            json!({
                "kind": "exact",
                "lines": 8,
                "source": {"file": "src/backoff.rs", "start": 10, "end": 18},
                "reference": {"file": "sdk/retry.rs", "start": 7, "end": 15},
            }),
            json!({
                "kind": "normalized",
                "lines": 6,
                "source": {"file": "src/operation.rs", "start": 9, "end": 14},
                "reference": {"file": "sdk/poller.rs", "start": 10, "end": 15},
            }),
        ],
        "{report:#}"
    );
    // The report locates spans and nothing more: no field could carry a copying verdict.
    assert_eq!(
        keys(&report),
        BTreeSet::from(["matches", "min_lines", "references", "skipped", "source"]),
        "{report:#}"
    );
    for found in matches {
        assert_eq!(
            keys(found),
            BTreeSet::from(["kind", "lines", "reference", "source"])
        );
    }
}

#[test]
fn similarity_reports_shorter_spans_on_request() {
    let (out, report) = check("shorter", &["--min-lines", "5"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report:#}");
    assert_eq!(report["min_lines"], 5, "{report:#}");
    let states = json!({
        "kind": "exact",
        "lines": 5,
        "source": {"file": "src/states.rs", "start": 3, "end": 7},
        "reference": {"file": "sdk/poller.rs", "start": 3, "end": 7},
    });
    let matches = report["matches"]
        .as_array()
        .unwrap_or_else(|| panic!("{report:#}"));
    assert_eq!(matches.len(), 3, "{report:#}");
    assert_eq!(matches[2], states, "{report:#}");
}

/// Runs the check from `directory` on its `source` and `references` trees, reporting to standard
/// output, with `extra` arguments after the others.
fn run_trees(directory: &Path, extra: &[&str]) -> Output {
    let trees = [
        "--source",
        "source",
        "--references",
        "references",
        "--report",
        "-",
    ];
    let args: Vec<&OsStr> = trees.iter().chain(extra).map(OsStr::new).collect();
    run(directory, &args)
}

#[test]
fn similarity_lists_skipped_files_and_leaves_out_git() {
    let directory = scratch("skipped");
    for tree in ["source", "references"] {
        fs::create_dir_all(directory.join(tree).join(".git")).unwrap();
        fs::write(directory.join(tree).join("image.bin"), [0xff, 0xfe, 0x00]).unwrap();
        fs::write(directory.join(tree).join(".git").join("data.bin"), [0xff]).unwrap();
    }
    let lines = "let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\nlet e = 5;\nlet f = 6;\n";
    fs::write(directory.join("source").join("copy.rs"), lines).unwrap();
    fs::write(directory.join("source").join(".git").join("copy.rs"), lines).unwrap();
    fs::write(directory.join("references").join("lib.rs"), lines).unwrap();
    let out = run_trees(&directory, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        report["skipped"],
        json!({"source": ["image.bin"], "references": ["image.bin"]}),
        "{report:#}"
    );
    let matches = report["matches"]
        .as_array()
        .unwrap_or_else(|| panic!("{report:#}"));
    assert_eq!(matches.len(), 1, "{report:#}");
    assert_eq!(matches[0]["source"]["file"], "copy.rs", "{report:#}");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn similarity_writes_the_report_to_standard_output() {
    let directory = scratch("stdout");
    fs::create_dir_all(directory.join("source")).unwrap();
    fs::create_dir_all(directory.join("references")).unwrap();
    let out = run_trees(&directory, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["matches"], json!([]), "{report:#}");
    assert_eq!(report["min_lines"], 6, "{report:#}");
    assert!(!directory.join("-").exists());
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn similarity_fails_on_a_missing_tree() {
    let directory = scratch("missing");
    fs::create_dir_all(directory.join("references")).unwrap();
    let out = run_trees(&directory, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn similarity_rejects_zero_min_lines() {
    let directory = scratch("zero");
    fs::create_dir_all(directory.join("source")).unwrap();
    fs::create_dir_all(directory.join("references")).unwrap();
    let out = run_trees(&directory, &["--min-lines", "0"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.starts_with("usage: "), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn similarity_rejects_an_argument_that_is_not_unicode() {
    let directory = scratch("argument");
    let source = not_utf8("source");
    let args = [
        OsStr::new("--source"),
        &source,
        OsStr::new("--references"),
        OsStr::new("references"),
        OsStr::new("--report"),
        OsStr::new("-"),
    ];
    let out = run(&directory, &args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.starts_with("usage: "), "{stderr}");
    let _ = fs::remove_dir_all(&directory);
}

/// A tree path that isn't Unicode can't appear in the JSON report, so the check fails rather than
/// writing an empty report. macOS refuses to create a path that isn't Unicode, so no tree there
/// can have one.
#[cfg(not(target_os = "macos"))]
#[test]
fn similarity_fails_when_the_report_cannot_be_written_as_json() {
    let directory = scratch("json");
    let inner = directory.join(not_utf8("tree"));
    fs::create_dir_all(inner.join("source")).unwrap();
    fs::create_dir_all(inner.join("references")).unwrap();
    let out = run_trees(&inner, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("cannot write the report"), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let _ = fs::remove_dir_all(&directory);
}
