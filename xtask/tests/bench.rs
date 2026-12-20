//! `cargo xtask bench` takes every measurement against a real `azure-double` and the state
//! store, and prints one summary row for each.
//!
//! The tests build `azure-double` and the optimized store benchmark, so they need the `bench`
//! feature: `cargo test --locked -p xtask --features bench --test bench`. Continuous integration
//! doesn't enable the feature, so it never runs a benchmark.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

const MEASUREMENTS: [&str; 18] = [
    "startup: ready line",
    "startup: first response",
    "request: portal status",
    "request: authority OpenID configuration",
    "request: authority signing keys",
    "request: Graph without a token",
    "request: Key Vault without a token",
    "request: Resource Manager without a route",
    "request: authority signing keys, first for a new tenant",
    "request: Key Vault with a token, first",
    "request: Key Vault with a token, second",
    "request: Graph with a token, first",
    "request: Graph with a token, second",
    "store: put",
    "store: get",
    "store: snapshot",
    "store: restore after one write",
    "store: reset",
];

/// Builds the debug `azure-double`, which takes less time to build than the optimized one.
fn azure_double() -> PathBuf {
    built(&["build", "--package", "azure-double"], "azure-double")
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

/// Runs a Cargo command that builds `target` and returns the executable path Cargo reports for
/// it, so the target directory's setting never matters.
fn built(args: &[&str], target: &str) -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .args(args)
        .args(["--locked", "--message-format", "json-render-diagnostics"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .expect("cargo starts");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "building {target} failed: {stderr}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["target"]["name"] == target
        })
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| panic!("cargo reports the {target} executable"))
}

/// Leaving out an operation makes the check after it fail. The benchmark then exits with
/// status 1 and the check's error before it prints any timing.
#[test]
fn a_failed_check_ends_the_store_benchmark_before_it_prints_a_timing() {
    let benchmark = built(
        &[
            "bench",
            "--package",
            "azure-double-state",
            "--bench",
            "store",
            "--no-run",
        ],
        "store",
    );

    for (omitted, error) in [
        ("load", "the get left no entry"),
        ("put", "the put left another value in the entry"),
        ("restore", "the restore left another value in the entry"),
        ("reset", "the reset left entries in the store"),
    ] {
        let out = Command::new(&benchmark)
            .args(["2", "--omit", omitted])
            .output()
            .expect("the benchmark starts");

        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{omitted}: {stderr}");
        assert_eq!(stderr.trim(), format!("Error: {error:?}"), "{omitted}");
        assert_eq!(out.stdout, Vec::<u8>::new(), "{omitted}");
    }
}

/// A directory that no earlier run created. Dropping it removes the directory, also when an
/// assertion fails.
#[cfg(unix)]
struct Scratch(PathBuf);

#[cfg(unix)]
impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        for index in 0.. {
            let dir = std::env::temp_dir()
                .join(format!("xtask-bench-{}-{name}-{index}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create {}: {error}", dir.display()),
            }
        }
        unreachable!("an unused directory name")
    }

    /// Writes an executable shell script in the directory.
    fn script(&self, name: &str, text: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;

        let path = self.0.join(name);
        std::fs::write(&path, text).expect("the script is written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("the script is executable");
        path
    }
}

#[cfg(unix)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A store benchmark whose first sample succeeds and whose second fails makes the task exit
/// with status 1 and print no summary, after the startup rows succeeded. A stand-in for Cargo
/// reports a stand-in benchmark, which prints one complete sample and then fails as a failed
/// check does.
#[cfg(unix)]
#[test]
fn a_benchmark_that_fails_after_a_complete_sample_fails_the_task_without_a_summary() {
    let scratch = Scratch::new("late-failure");
    let benchmark = scratch.script(
        "store",
        &format!(
            "#!/bin/sh\nprintf '{}'\necho 'Error: \"the reset left entries in the store\"' >&2\nexit 1\n",
            MEASUREMENTS
                .iter()
                .filter(|row| row.starts_with("store: "))
                .fold(String::new(), |rows, row| rows + row + "\\t7\\n")
        ),
    );
    std::fs::write(
        scratch.0.join("cargo.json"),
        serde_json::json!({
            "reason": "compiler-artifact",
            "target": {"name": "store"},
            "executable": benchmark,
        })
        .to_string()
            + "\n",
    )
    .expect("the message is written");
    let cargo = scratch.script("cargo", "#!/bin/sh\ncat \"$0.json\"\n");

    let executable = azure_double();

    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("bench")
        .arg("--exe")
        .arg(&executable)
        .args(["--samples", "2"])
        .env("CARGO", &cargo)
        .output()
        .expect("the xtask executable starts");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(out.stdout, Vec::<u8>::new(), "no summary");
    assert!(
        stderr.contains("the reset left entries in the store")
            && stderr.contains("the store benchmark failed: exit status: 1"),
        "{stderr}"
    );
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
    let dir = Scratch::new("log-o'clock");
    let (wrapper, log) = (dir.0.join("azure-double"), dir.0.join("azure-double.jsonl"));
    // The wrapper runs the real executable and adds only the request log. It finds both beside
    // itself through its own path, so no path is written into the script, and a path with a
    // quote in it, as this directory's has, needs no escaping.
    std::os::unix::fs::symlink(&executable, dir.0.join("azure-double.real"))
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
}
