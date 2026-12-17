//! `cargo xtask bench` takes every measurement against a real `azure-double` and the state
//! store, and prints one summary row for each.
//!
//! The tests build `azure-double` and the optimized store benchmark, so they need the `bench`
//! feature: `cargo test --locked -p xtask --features bench --test bench`. Continuous integration
//! doesn't enable the feature, so it never runs a benchmark.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

const MEASUREMENTS: [&str; 7] = [
    "startup: ready line",
    "startup: first response",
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
