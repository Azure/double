//! Tests for the contribution review workflow's `diff_access` gate.
//!
//! The gate decides whether the review agent may start. These tests run its
//! policy step as the compiled lock file defines it, under the command GitHub
//! Actions uses for the step's shell, with a stand-in `gh`, and check the output
//! the agent job's condition reads.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

use yaml_rust2::{Yaml, YamlLoader};

const LOCK: &str = ".github/workflows/contribution-review-command.lock.yml";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn workflow() -> Yaml {
    let text = fs::read_to_string(root().join(LOCK)).expect("the lock file reads");
    YamlLoader::load_from_str(&text)
        .expect("the lock file parses")
        .into_iter()
        .next()
        .expect("the lock file has a document")
}

/// The shell and script of the `diff_access` job's `policy` step.
fn policy_step() -> (String, String) {
    let workflow = workflow();
    let step = workflow["jobs"]["diff_access"]["steps"]
        .as_vec()
        .expect("diff_access has steps")
        .iter()
        .find(|step| step["id"].as_str() == Some("policy"))
        .expect("diff_access has a policy step")
        .clone();
    (
        step["shell"].as_str().unwrap_or_default().to_owned(),
        step["run"]
            .as_str()
            .expect("the policy step runs a script")
            .to_owned(),
    )
}

/// The command GitHub Actions runs a Linux `run` step's script with, as
/// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idstepsshell>
/// documents.
fn actions_shell(shell: &str) -> &'static [&'static str] {
    match shell {
        "" => &["bash", "-e"],
        "bash" => &["bash", "--noprofile", "--norc", "-eo", "pipefail"],
        other => panic!("the policy step uses an unexpected shell: {other}"),
    }
}

/// A folder this test run created, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir();
        for attempt in 0.. {
            let dir = base.join(format!("review-gate-{name}-{}-{attempt}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create {}: {error}", dir.display()),
            }
        }
        unreachable!("some attempt finds a free name")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs the policy step with a `gh` whose body is `gh_body`, and returns the
/// step's result and the `readable` value it wrote, if any.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn run_policy_step(name: &str, gh_body: &str) -> (Output, Option<String>) {
    let scratch = Scratch::new(name);
    let bin = scratch.path("bin");
    fs::create_dir(&bin).expect("the stand-in folder is created");
    let gh = bin.join("gh");
    fs::write(&gh, format!("#!/usr/bin/env bash\n{gh_body}\n")).expect("the stand-in is written");
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755))
        .expect("the stand-in is executable");
    let (shell, script) = policy_step();
    let script_file = scratch.path("step.sh");
    fs::write(&script_file, script).expect("the step script is written");
    let output_file = scratch.path("output");
    let path = std::env::var("PATH").unwrap_or_default();
    let command = actions_shell(&shell);
    let output = Command::new(command[0])
        .args(&command[1..])
        .arg(&script_file)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("GH_TOKEN", "token")
        .env("LOCK", "repos/owner/repo/contents/lock.yml?ref=0000")
        .env("GITHUB_OUTPUT", &output_file)
        .env("GITHUB_STEP_SUMMARY", scratch.path("summary"))
        .env("REVIEW_GATE_LOCK", root().join(LOCK))
        .output()
        .expect("bash runs");
    let readable = fs::read_to_string(&output_file).ok().and_then(|text| {
        text.lines()
            .rev()
            .find_map(|line| line.strip_prefix("readable="))
            .map(str::to_owned)
    });
    (output, readable)
}

#[test]
fn a_failed_fetch_fails_the_step_and_leaves_the_gate_closed() {
    let (output, readable) =
        run_policy_step("fetch-fails", "echo 'HTTP 502: Bad Gateway' >&2\nexit 1");
    assert!(
        !output.status.success(),
        "the step succeeded after the fetch failed: {output:?}"
    );
    assert_ne!(
        readable.as_deref(),
        Some("true"),
        "the gate opened after the fetch failed"
    );
}

#[test]
fn the_compiled_policy_keeps_the_gate_closed() {
    let (output, readable) = run_policy_step("approved", "cat \"$REVIEW_GATE_LOCK\"");
    assert!(output.status.success(), "the step failed: {output:?}");
    assert_eq!(readable.as_deref(), Some("false"));
}

#[test]
fn a_none_policy_opens_the_gate() {
    let (output, readable) = run_policy_step(
        "none",
        "printf '%s\\n' '{' '  \"min-integrity\": \"none\",' '}'",
    );
    assert!(output.status.success(), "the step failed: {output:?}");
    assert_eq!(readable.as_deref(), Some("true"));
}

/// GitHub Actions skips a job when a job it needs fails, unless the job's
/// condition calls a status function, so a failed policy step skips the agent.
#[test]
fn the_agent_needs_the_gate_and_runs_only_when_it_opens() {
    let workflow = workflow();
    let agent = &workflow["jobs"]["agent"];
    let needs: Vec<&str> = agent["needs"]
        .as_vec()
        .expect("the agent job lists what it needs")
        .iter()
        .filter_map(Yaml::as_str)
        .collect();
    assert!(
        needs.contains(&"diff_access"),
        "the agent doesn't need diff_access: {needs:?}"
    );
    let condition = agent["if"].as_str().expect("the agent job has a condition");
    assert!(
        condition.contains("needs.diff_access.outputs.readable == 'true'"),
        "the agent's condition doesn't read the gate: {condition}"
    );
    for status in ["always()", "failure()", "cancelled()", "success()"] {
        assert!(
            !condition.contains(status),
            "the agent's condition calls {status}: {condition}"
        );
    }
}
