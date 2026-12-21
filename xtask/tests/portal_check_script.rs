//! Tests for `xtask/ci/portal-check.sh`.
//!
//! Each test runs the script as the CI workflow does, with a stand-in `podman` first on `PATH`.
//! The stand-in records the command it was given, prints a line, and fails when the command holds
//! the text in `FAIL`, so no test needs a container engine or the portal check image.
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const SCRIPT: &str = "xtask/ci/portal-check.sh";

/// Runs the script with a stand-in `podman` that fails each command holding `fail`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn run(name: &str, fail: &str) -> (Scratch, Output) {
    let scratch = Scratch::new("portal-check-script", name);
    let bin = scratch.path("bin");
    fs::create_dir_all(&bin).expect("the stand-in folder is created");
    let podman = bin.join("podman");
    fs::write(
        &podman,
        "#!/usr/bin/env bash\n\
         set -eu\n\
         command=${*: -1}\n\
         echo \"$*\" >> \"$SCRATCH/podman-calls\"\n\
         echo \"ran: $command\"\n\
         echo \"a warning from: $command\" >&2\n\
         if [[ -n $FAIL && $command == *\"$FAIL\"* ]]; then exit 7; fi\n",
    )
    .expect("the stand-in is written");
    fs::set_permissions(&podman, fs::Permissions::from_mode(0o755)).expect("it is executable");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace");
    let inherited = std::env::var("PATH").unwrap_or_default();
    let output = Command::new("bash")
        .current_dir(root)
        .env_clear()
        .env("PATH", format!("{}:{inherited}", bin.display()))
        .env("SCRATCH", &scratch.0)
        .env("FAIL", fail)
        .arg(SCRIPT)
        .arg("localhost/portal-check:test")
        .arg(scratch.path("logs"))
        .output()
        .expect("bash runs");
    (scratch, output)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn calls(scratch: &Scratch) -> Vec<String> {
    let mut calls: Vec<String> = fs::read_to_string(scratch.path("podman-calls"))
        .expect("the stand-in ran")
        .lines()
        .map(str::to_owned)
        .collect();
    calls.sort();
    calls
}

#[test]
fn every_group_runs_in_a_container_of_its_own_without_a_network() {
    let (scratch, output) = run("pass", "");
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    let start =
        "run --rm --pull=never --network none --user dev localhost/portal-check:test sh -ec";
    assert_eq!(
        calls(&scratch),
        [
            format!(
                "{start} npm run build && node --test --test-concurrency=1 $(ls tests/management/*.test.mjs | grep -v /accessibility.test.mjs)"
            ),
            format!(
                "{start} npm run build && node --test --test-concurrency=1 tests/management/accessibility.test.mjs"
            ),
            format!("{start} npm run build && npm run test:extensions"),
            format!("{start} npm run check:extensions-dist && npm run build && npm test"),
        ]
    );
    for name in ["pages", "management", "accessibility", "extensions"] {
        assert!(
            stdout.contains(&format!("The {name} group passed.")),
            "{stdout}"
        );
        // Each group's lines, from both streams, appear as they come, under its name.
        assert!(
            stdout.contains(&format!("[{name}] ran: npm run ")),
            "{stdout}"
        );
        assert!(
            stdout.contains(&format!("[{name}] a warning from: npm run ")),
            "{stdout}"
        );
        let log = fs::read_to_string(scratch.path(&format!("logs/portal-{name}.log")))
            .expect("the group's log");
        assert!(log.starts_with("ran: npm run "), "{log}");
    }
    assert!(!stdout.contains("::group::"), "{stdout}");
}

#[test]
fn one_failing_group_fails_the_script_and_the_others_still_report() {
    for (fail, failed) in [
        ("npm test", "pages"),
        ("grep -v", "management"),
        ("management/accessibility.test.mjs", "accessibility"),
        ("test:extensions", "extensions"),
    ] {
        let (scratch, output) = run(&format!("fail-{failed}"), fail);
        let stdout = text(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{stdout}");
        assert_eq!(calls(&scratch).len(), 4, "{stdout}");
        for name in ["pages", "management", "accessibility", "extensions"] {
            let result = if name == failed { "failed" } else { "passed" };
            assert!(
                stdout.contains(&format!("The {name} group {result}.")),
                "{stdout}"
            );
        }
        // Only the failed group's log prints again, whole, after the results.
        let (_, again) = stdout
            .split_once(&format!("::group::The {failed} group's log\n"))
            .expect("the failed group's log");
        assert!(again.starts_with("ran: npm run "), "{stdout}");
        assert_eq!(stdout.matches("::group::").count(), 1, "{stdout}");
    }
}
