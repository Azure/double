//! `cargo xtask client-endpoints` drives a stand-in `podman` on `PATH`: it stops without Podman,
//! passes when the suites report what `cases.json` expects, fails on a difference, and removes
//! the pod after a failed step, reporting each error.

#![cfg(unix)]

#[path = "support/executable.rs"]
mod executable;
#[path = "support/process_group.rs"]
mod process_group;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};

use serde_json::{Value, json};

/// What the stand-in `podman` does differently from a passing run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// The boundary check finds Resource Manager reachable.
    Boundary,
    /// `podman pod rm` fails.
    Remove,
    /// The stand-in's log can't be saved, because a directory has its name.
    Log,
    /// The Python suite reports `accepted` for its first probe.
    Outcome,
    /// Every image already exists.
    Images,
    /// `podman pod create` fails, because another pod has the name.
    Create,
    /// `DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS` is empty, so the boundary check tries the name only.
    NoAddress,
    /// The address variable holds a host name instead of an IPv4 address.
    BadAddress,
    /// The stand-in never reports ready, and `podman logs` waits.
    Hang,
}

/// The ID that the stand-in `podman` gives the pod a run creates.
const POD_ID: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";
/// The ID of a pod that exists before the run and has the name the run asks for.
const OTHER_POD: &str = "aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999";

struct Run {
    output: Output,
    stdout: String,
    stderr: String,
    /// One line per Podman command, with its arguments.
    calls: String,
    directory: PathBuf,
}

/// The pods the stand-in `podman` has after a run whose output directory is `directory`.
fn pods(directory: &Path) -> Vec<String> {
    let mut pods: Vec<String> = fs::read_dir(directory.with_file_name("pods"))
        .expect("the test setup succeeds")
        .map(|entry| {
            entry
                .expect("the test setup succeeds")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    pods.sort();
    pods
}

fn cases() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/acceptance/client-endpoints/cases.json");
    serde_json::from_str(&fs::read_to_string(path).expect("the test setup succeeds"))
        .expect("the test setup succeeds")
}

/// The output of one suite: its versions, then one result per case, as `cases.json` expects.
fn suite_output(cases: &Value, suite: &str, wrong_outcome: bool) -> String {
    let mut versions = cases["versions"][suite].clone();
    if suite == "dotnet" {
        for version in versions
            .as_object_mut()
            .expect("the test setup succeeds")
            .values_mut()
        {
            *version = json!(format!(
                "{}+0123abcd",
                version.as_str().expect("the test setup succeeds")
            ));
        }
    }
    let mut lines = vec![
        "a line that isn't JSON".to_owned(),
        json!({ "versions": versions }).to_string(),
    ];
    for case in cases["cases"].as_array().expect("the test setup succeeds") {
        if case["suite"] == suite {
            let outcome = if wrong_outcome && lines.len() == 2 {
                json!("accepted")
            } else {
                case["expect"].clone()
            };
            let detail = format!(
                "Error: {}",
                case["detail"].as_str().expect("the test setup succeeds")
            );
            lines.push(
                json!({ "id": case["id"], "outcome": outcome, "detail": detail }).to_string(),
            );
        }
    }
    lines.join("\n") + "\n"
}

/// The value of `DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS` for a run with `faults`.
fn address(faults: &[Fault]) -> &'static str {
    if faults.contains(&Fault::NoAddress) {
        ""
    } else if faults.contains(&Fault::BadAddress) {
        "management.azure.com"
    } else {
        "192.0.2.10"
    }
}

/// The command that runs the task against a stand-in `podman`, with the file of Podman calls and
/// the output directory.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn prepare(name: &str, faults: &[Fault]) -> (Command, PathBuf, PathBuf) {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("client-endpoints-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let bin = scratch.join("bin");
    let directory = scratch.join("out");
    fs::create_dir_all(&bin).expect("the test setup succeeds");
    fs::create_dir_all(&directory).expect("the test setup succeeds");
    if faults.contains(&Fault::Log) {
        fs::create_dir_all(directory.join("stand-in.log")).expect("the test setup succeeds");
    }
    let cases = cases();
    for suite in ["python", "dotnet", "azure-cli"] {
        let wrong = faults.contains(&Fault::Outcome) && suite == "python";
        fs::write(
            scratch.join(format!("{suite}.out")),
            suite_output(&cases, suite, wrong),
        )
        .expect("the test setup succeeds");
    }
    // Each file in `pods` stands for a pod that Podman has, named by the pod's ID.
    let pods = scratch.join("pods");
    fs::create_dir_all(&pods).expect("the test setup succeeds");
    if faults.contains(&Fault::Create) {
        fs::write(pods.join(OTHER_POD), "another run's pod").expect("the test setup succeeds");
    }
    let calls = scratch.join("calls.log");
    let s = scratch.display();
    let boundary = if faults.contains(&Fault::Boundary) {
        "echo 'management.azure.com reachable' >&2; exit 1"
    } else {
        "echo 'management.azure.com unreachable: gaierror'"
    };
    let remove = if faults.contains(&Fault::Remove) {
        "echo 'pod is busy' >&2; exit 125"
    } else {
        &format!("rm -f '{s}/pods/'\"$5\"")
    };
    let create = if faults.contains(&Fault::Create) {
        "echo 'Error: pod name is in use' >&2; exit 125".to_owned()
    } else {
        format!("echo \"$4\" > '{s}/pods/{POD_ID}'; echo {POD_ID}")
    };
    let logs = if faults.contains(&Fault::Hang) {
        "sleep 30"
    } else {
        "echo '{\"ready\": true, \"port\": 1}'; echo 'GET /msi/token 200' >&2"
    };
    let image = if faults.contains(&Fault::Images) {
        "exit 0"
    } else {
        "exit 1"
    };
    let engine = format!(
        r#"#!/bin/sh
echo "$*" >> '{s}/calls.log'
case "$1" in
  --version) echo 'podman version 5.0.0' ;;
  image) {image} ;;
  build|pull) echo built ;;
  pod) if [ "$2" = rm ]; then {remove}; fi; if [ "$2" = create ]; then {create}; fi ;;
  logs) {logs} ;;
  run)
    case "$*" in
      *--detach*) echo started ;;
      *" -c "*) echo 'stand-in reachable'; {boundary} ;;
      */probes/probes.sh*) cat '{s}/azure-cli.out' ;;
      */probes/probes.py*) cat '{s}/python.out' ;;
      *) cat '{s}/dotnet.out' ;;
    esac ;;
  *) exit 2 ;;
esac
"#
    );
    let podman = bin.join("podman");
    executable::write_executable(&podman, &engine);
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").expect("the test setup succeeds"),
    )))
    .expect("the test setup succeeds");
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command
        .args([
            "client-endpoints",
            "--build-option",
            "--pull=never",
            "--output-directory",
        ])
        .arg(&directory)
        .env("PATH", path)
        .env("DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS", address(faults));
    (command, calls, directory)
}

fn run(name: &str, faults: &[Fault]) -> Run {
    let (mut command, calls, directory) = prepare(name, faults);
    let output = command.output().expect("the test setup succeeds");
    Run {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        calls: fs::read_to_string(calls).unwrap_or_default(),
        output,
        directory,
    }
}

fn assert_pod_removed(run: &Run) {
    let created = run
        .calls
        .lines()
        .find(|line| line.starts_with("pod create --name "))
        .expect("the test setup succeeds");
    assert!(
        created
            .split(' ')
            .nth(3)
            .is_some_and(|name| name.starts_with("client-endpoints-")),
        "{created}"
    );
    assert!(
        run.calls
            .lines()
            .any(|line| line == format!("pod rm --force --ignore {POD_ID}")),
        "{}",
        run.calls
    );
    assert_eq!(pods(&run.directory), Vec::<String>::new());
}

/// The boundary check's call, which ends with the script's arguments.
fn boundary_call(calls: &str) -> &str {
    calls
        .lines()
        .map(str::trim_start)
        .find(|line| line.starts_with("sys.exit(f'{target[0]} reachable')"))
        .expect("the test setup succeeds")
}

#[test]
fn without_podman_on_path_the_task_stops_before_it_builds() {
    let empty = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("client-endpoints-no-podman-{}", std::process::id()));
    fs::create_dir_all(&empty).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("client-endpoints")
        .env("PATH", &empty)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "client-endpoints needs Podman on PATH\n"
    );
    assert_eq!(output.stdout, Vec::<u8>::new());
}

#[test]
fn a_run_whose_reports_match_cases_json_passes_and_removes_its_pod() {
    let run = run("pass", &[]);
    assert_eq!(
        run.output.status.code(),
        Some(0),
        "{}{}",
        run.stdout,
        run.stderr
    );
    let count = cases()["cases"].as_array().unwrap().len();
    assert!(
        run.stdout
            .starts_with("Building localhost/client-endpoints-python:"),
        "{}",
        run.stdout
    );
    for line in [
        "Boundary: stand-in reachable",
        "Boundary: management.azure.com unreachable: gaierror",
        "Running python probes",
        "Running dotnet probes",
        "Running azure-cli probes",
    ] {
        assert!(
            run.stdout.lines().any(|out| out == line),
            "{line}\n{}",
            run.stdout
        );
    }
    assert!(run.stdout.contains("\nProbe "), "{}", run.stdout);
    assert!(
        run.stdout.ends_with(&format!(
            "Results: {}\nAll {count} probes matched cases.json, and every client reported the expected versions.\n",
            run.directory.display()
        )),
        "{}",
        run.stdout
    );
    assert!(
        run.calls.lines().any(|line| line
            .starts_with("build --quiet --tag localhost/client-endpoints-dotnet:")
            && line.contains("--pull=never")),
        "{}",
        run.calls
    );
    assert!(
        run.calls
            .lines()
            .any(|line| line.starts_with("pull --quiet mcr.microsoft.com/azure-cli:")),
        "{}",
        run.calls
    );
    assert!(
        run.calls.contains("pod create --name client-endpoints-")
            && run.calls.contains("--network none --no-hosts"),
        "{}",
        run.calls
    );
    assert_pod_removed(&run);
    for file in [
        "hosts",
        "boundary.log",
        "python.log",
        "dotnet.log",
        "azure-cli.log",
        "stand-in.log",
    ] {
        assert!(run.directory.join(file).is_file(), "{file}");
    }
    assert_eq!(
        fs::read_to_string(run.directory.join("hosts")).unwrap(),
        "127.0.0.1 localhost double.test\n::1 localhost\n"
    );
    let results: Value =
        serde_json::from_str(&fs::read_to_string(run.directory.join("results.json")).unwrap())
            .unwrap();
    assert_eq!(results["results"].as_array().unwrap().len(), count);
    let port = results["port"].as_u64().unwrap();
    assert!((20_000..60_000).contains(&port), "{port}");
    assert!(
        run.calls.contains(" -c import socket, sys"),
        "{}",
        run.calls
    );
    assert_eq!(
        boundary_call(&run.calls),
        format!("sys.exit(f'{{target[0]}} reachable') {port} 192.0.2.10")
    );
}

#[test]
fn a_different_outcome_prints_a_fail_line_and_exits_with_status_1() {
    let run = run("outcome", &[Fault::Outcome]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    let fails: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.starts_with("FAIL "))
        .collect();
    assert_eq!(fails.len(), 1, "{}", run.stdout);
    assert!(
        fails[0].contains(": expected refused with '"),
        "{}",
        fails[0]
    );
    assert!(
        run.stdout.ends_with("1 check(s) failed.\n"),
        "{}",
        run.stdout
    );
    assert_pod_removed(&run);
}

#[test]
fn a_failed_boundary_check_stops_the_run_and_removes_the_pod() {
    let run = run("boundary", &[Fault::Boundary]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(
        run.stderr
            .starts_with("The pod's network boundary check failed: "),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("management.azure.com reachable"),
        "{}",
        run.stderr
    );
    assert!(!run.stdout.contains("Running"), "{}", run.stdout);
    assert_pod_removed(&run);
}

#[test]
fn the_pod_is_removed_when_the_stand_in_log_cannot_be_saved() {
    let run = run("log", &[Fault::Log]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(!run.stdout.contains("Results:"), "{}", run.stdout);
    assert_pod_removed(&run);
}

#[test]
fn a_pod_that_cannot_be_removed_is_reported() {
    let run = run("remove", &[Fault::Remove]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(
        run.stderr
            .starts_with("could not remove pod client-endpoints-"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("pod is busy"), "{}", run.stderr);
}

#[test]
fn a_failed_step_and_a_failed_removal_are_both_reported() {
    let run = run("both", &[Fault::Boundary, Fault::Remove]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(
        run.stderr
            .contains("The pod's network boundary check failed: "),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("could not remove pod client-endpoints-"),
        "{}",
        run.stderr
    );
}

#[test]
fn existing_images_are_reused_without_a_build_or_a_pull() {
    let run = run("images", &[Fault::Images]);
    assert_eq!(
        run.output.status.code(),
        Some(0),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(!run.stdout.contains("Building"), "{}", run.stdout);
    assert!(
        !run.calls
            .lines()
            .any(|line| line.starts_with("build ") || line.starts_with("pull ")),
        "{}",
        run.calls
    );
}

#[test]
fn a_failed_create_leaves_the_other_pod_with_that_name_alone() {
    let run = run("create", &[Fault::Create]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(
        run.stderr
            .contains("podman pod failed with exit status: 125"),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains("could not remove pod"),
        "{}",
        run.stderr
    );
    assert!(!run.calls.contains("pod rm"), "{}", run.calls);
    assert_eq!(pods(&run.directory), [OTHER_POD]);
}

#[test]
fn without_a_resource_manager_address_the_boundary_check_tries_the_name_only() {
    let run = run("no-address", &[Fault::NoAddress]);
    assert_eq!(
        run.output.status.code(),
        Some(0),
        "{}{}",
        run.stdout,
        run.stderr
    );
    let results: Value =
        serde_json::from_str(&fs::read_to_string(run.directory.join("results.json")).unwrap())
            .unwrap();
    let port = results["port"].as_u64().unwrap();
    assert_eq!(
        boundary_call(&run.calls),
        format!("sys.exit(f'{{target[0]}} reachable') {port}")
    );
    assert!(
        run.calls.contains(
            "[('management.azure.com', 443)] + [(address, 443) for address in sys.argv[2:]]"
        ),
        "{}",
        run.calls
    );
}

#[test]
fn a_passing_run_removes_its_pod_once() {
    let run = run("once", &[]);
    assert_eq!(
        run.output.status.code(),
        Some(0),
        "{}{}",
        run.stdout,
        run.stderr
    );
    let removals = run
        .calls
        .lines()
        .filter(|line| line.starts_with("pod rm "))
        .count();
    assert_eq!(removals, 1, "{}", run.calls);
}

/// Waits up to 10 seconds for a line in the Podman calls that starts with `prefix`.
fn wait_for_call(calls: &Path, prefix: &str) -> bool {
    for _ in 0..100 {
        let text = fs::read_to_string(calls).unwrap_or_default();
        if text.lines().any(|line| line.starts_with(prefix)) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// A task started in its own process group. Dropping it while the task still runs stops every
/// process in the group, so a failed assertion leaves neither the task nor its stand-in
/// `podman` behind.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        // A reaped task's group ID may already name another group.
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = rustix::process::kill_process_group(
                rustix::process::Pid::from_child(&self.0),
                rustix::process::Signal::KILL,
            );
            let _ = self.0.wait();
        }
    }
}

/// What the forced-failure test unwinds with, so it can tell its own failure from any other.
struct Injected;

#[test]
fn a_failed_test_stops_the_task_and_its_stand_in_podman() {
    use std::os::unix::process::CommandExt;

    let (mut command, calls, _) = prepare("unwound", &[Fault::Hang]);
    command.process_group(0);
    let mut group = None;
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let child = Group(command.spawn().unwrap());
        group = Some(child.0.id());
        // The stand-in `podman` sleeps in this call.
        assert!(
            wait_for_call(&calls, "logs client-endpoints-"),
            "{}",
            fs::read_to_string(&calls).unwrap_or_default()
        );
        // This unwinds like a failed assertion and prints no message.
        std::panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(
        failure.is::<Injected>(),
        "the task never reached the stand-in `podman` that sleeps"
    );
    let group = group.unwrap();
    // A killed process can take a moment to exit, so poll for up to 10 seconds. It then stays in
    // its group as a zombie until its new parent collects it, which the first process of a
    // container may never do.
    let mut emptied = false;
    for _ in 0..100 {
        emptied = !process_group::has_live_member(group).unwrap();
        if emptied {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(emptied, "a process in the task's group still runs");
}

#[test]
fn an_interrupt_after_the_pod_starts_removes_the_pod() {
    use std::os::unix::process::CommandExt;

    let (mut command, calls, directory) = prepare("interrupt", &[Fault::Hang]);
    // Its own process group stands in for the terminal's foreground group, which Ctrl+C
    // interrupts as a whole.
    command.process_group(0);
    let mut child = Group(command.spawn().unwrap());
    assert!(
        wait_for_call(&calls, "logs client-endpoints-"),
        "{}",
        fs::read_to_string(&calls).unwrap_or_default()
    );
    let group = format!("-{}", child.0.id());
    let kill = Command::new("kill")
        .args(["-INT", "--", &group])
        .status()
        .unwrap();
    assert!(kill.success());
    let status = child.0.wait().unwrap();
    assert!(!status.success(), "{status}");
    assert!(
        wait_for_call(&calls, &format!("pod rm --force --ignore {POD_ID}")),
        "{}",
        fs::read_to_string(&calls).unwrap_or_default()
    );
    // The watcher removes the pod after it writes the call, so wait for the pod to go.
    for _ in 0..100 {
        if pods(&directory).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(pods(&directory), Vec::<String>::new());
}

#[test]
fn an_address_that_is_not_ipv4_stops_the_task_before_it_builds() {
    let run = run("bad-address", &[Fault::BadAddress]);
    assert_eq!(
        run.output.status.code(),
        Some(1),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert_eq!(
        run.stderr,
        "DOUBLE_TEST_RESOURCE_MANAGER_ADDRESS takes an IPv4 address or an empty value, not 'management.azure.com'\n"
    );
    assert_eq!(run.calls, "--version\n");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness reads its own PATH to find the tools the stand-in needs"
)]
fn without_sh_on_path_the_task_runs_the_probes_and_removes_the_pod_itself() {
    let (mut command, calls, directory) = prepare("no-sh", &[]);
    // `PATH` holds the stand-in `podman`, which starts through `/bin/sh` by its full path, and the
    // tools it runs, but no `sh`, so the task has no cleanup watcher.
    let bin = calls.with_file_name("bin");
    let path = std::env::var_os("PATH").unwrap();
    for tool in ["cat", "rm"] {
        let found = std::env::split_paths(&path)
            .map(|folder| folder.join(tool))
            .find(|candidate| candidate.is_file())
            .unwrap();
        std::os::unix::fs::symlink(found, bin.join(tool)).unwrap();
    }
    assert!(!bin.join("sh").exists());
    let output = command.env("PATH", &bin).output().unwrap();
    let run = Run {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        calls: fs::read_to_string(calls).unwrap_or_default(),
        output,
        directory,
    };
    assert_eq!(
        run.output.status.code(),
        Some(0),
        "{}{}",
        run.stdout,
        run.stderr
    );
    for suite in ["python", "dotnet", "azure-cli"] {
        let line = format!("Running {suite} probes");
        assert!(
            run.stdout.lines().any(|out| out == line),
            "{line}\n{}",
            run.stdout
        );
    }
    assert_pod_removed(&run);
}
