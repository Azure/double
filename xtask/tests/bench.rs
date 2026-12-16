//! `cargo xtask bench` takes every measurement against a real `azure-double` and the state
//! store, and prints one summary row for each.
//!
//! The test builds `azure-double` and the store benchmark, so it needs the `bench` feature:
//! `cargo test --locked -p xtask --features bench --test bench`. Continuous integration doesn't
//! enable the feature, so it never runs a benchmark.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

const MEASUREMENTS: [&str; 14] = [
    "startup: ready line",
    "startup: first response",
    "request: portal status",
    "request: authority OpenID configuration",
    "request: authority signing keys",
    "request: Graph without a token",
    "request: Key Vault without a token",
    "request: Resource Manager without a route",
    "request: authority signing keys, first for a tenant",
    "store: put",
    "store: get",
    "store: snapshot",
    "store: restore after one write",
    "store: reset",
];

/// Builds the debug `azure-double`, which starts sooner to build than the optimized one, and
/// returns the path Cargo reports for it, so the target directory's setting never matters.
fn azure_double() -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .args(["build", "--locked", "--package", "azure-double"])
        .args(["--message-format", "json-render-diagnostics"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("cargo starts");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "building azure-double failed: {stderr}"
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["target"]["name"] == "azure-double"
        })
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .expect("cargo reports the azure-double executable")
}

#[test]
fn bench_prints_one_row_for_each_measurement() {
    let executable = azure_double();

    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("bench")
        .arg("--exe")
        .arg(&executable)
        .args(["--samples", "3"])
        .output()
        .expect("the xtask executable starts");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stdout}\n{stderr}");
    let mut lines = stdout.lines();
    let header: Vec<&str> = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    assert_eq!(
        header,
        ["benchmark", "samples", "median", "p90", "min", "max"]
    );
    let rows: Vec<&str> = lines.collect();
    assert_eq!(rows.len(), MEASUREMENTS.len(), "{stdout}");
    for (row, name) in rows.iter().zip(MEASUREMENTS) {
        let rest = row
            .strip_prefix(name)
            .unwrap_or_else(|| panic!("expected {name}: {stdout}"));
        let fields: Vec<&str> = rest.split_whitespace().collect();
        assert_eq!(fields.first(), Some(&"3"), "{row}");
        assert_eq!(fields.len(), 9, "four durations with units: {row}");
    }
}

/// The tenant whose requests the task times, and its signing-keys path.
#[cfg(unix)]
const KEYS: &str = "/00000000-0000-4000-8000-000000000001/discovery/v2.0/keys";

/// The request log of a real `azure-double` shows one more signing-keys request for the
/// tenant than the task samples, each answered 200, and the first one comes before the first
/// request for the tenant's metadata, which is the second request of every timed round.
#[cfg(unix)]
#[test]
fn bench_requests_the_signing_keys_once_before_it_times_a_request() {
    use std::os::unix::fs::PermissionsExt as _;

    let executable = azure_double();
    // The apostrophe checks that the wrapper starts from a path a shell would have to quote.
    let dir = std::env::temp_dir().join(format!("xtask-bench-log-o'clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    let (wrapper, log) = (dir.join("azure-double"), dir.join("azure-double.jsonl"));
    // The wrapper runs the real executable and adds only the request log. It finds both beside
    // itself through its own path, so no path is written into the script, and a path with a
    // quote in it, as this directory's has, needs no escaping.
    std::os::unix::fs::symlink(&executable, dir.join("azure-double.real"))
        .expect("a link to the executable");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nexec \"$0.real\" \"$@\" --request-log \"$0.jsonl\"\n",
    )
    .expect("the wrapper is written");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700))
        .expect("the wrapper is executable");

    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("bench")
        .arg("--exe")
        .arg(&wrapper)
        .args(["--samples", "2"])
        .output()
        .expect("the xtask executable starts");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let entries: Vec<Value> = std::fs::read_to_string(&log)
        .expect("the request log")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON entry"))
        .collect();
    let keys: Vec<usize> = (0..entries.len())
        .filter(|&index| entries[index]["path"] == KEYS)
        .collect();
    let statuses: Vec<&Value> = keys
        .iter()
        .map(|&index| &entries[index]["status"])
        .collect();
    assert_eq!(
        statuses,
        [200, 200, 200],
        "two samples and the request before them"
    );
    let configuration = entries
        .iter()
        .position(|entry| {
            entry["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/v2.0/.well-known/openid-configuration"))
        })
        .expect("a metadata request");
    assert!(keys[0] < configuration, "{entries:?}");
    std::fs::remove_dir_all(dir).expect("the temporary directory is removed");
}
