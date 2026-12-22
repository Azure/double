//! The run record survives restarts, and only checks advance a run.
#![cfg(test)]

#[cfg(unix)]
#[path = "../../../xtask/tests/support/pipe.rs"]
mod pipe;

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A run's private directories under the system temporary directory, outside every repository.
struct Scratch {
    root: PathBuf,
    state: PathBuf,
    work: PathBuf,
}

/// The variable that sets how many seconds a minute of a step's time limit lasts.
const MINUTE: &str = "FACTORY_RUNNER_MINUTE";

/// The seconds a minute lasts in the tests of the time limit.
#[cfg(unix)]
const SHORT_MINUTE: &str = "10";

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

const RESULT_SCHEMA: &str = r#"{"type":"object","properties":{"expectation":{"type":"boolean"}}}"#;

/// One agent step checked against `expected.json`, then a command step that reads its output.
const SAMPLE: &str = r#"
name: sample
inputs: [scope]
required_checks: [scenarios]
start: write
steps:
  - id: write
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: record, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
  - id: record
    kind: command
    command: [git, hash-object, "{input:write}"]
    inputs: [write]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(test: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-runner-{test}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let (state, work) = (root.join("state"), root.join("work"));
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("result.schema.json"), RESULT_SCHEMA).unwrap();
        fs::write(work.join("expected.json"), "{\"scenarios\": 1}\n").unwrap();
        fs::write(work.join("scope.txt"), "widgets\n").unwrap();
        fs::write(root.join("gitconfig"), "").unwrap();
        Self { root, state, work }
    }

    /// Runs the runner in the work directory. The Git commands its steps run read no user or
    /// system configuration, so a setting such as line-ending conversion adds no warnings.
    fn runner(&self, args: &[&str]) -> Output {
        self.runner_with(args, &[])
    }

    /// Like [`Self::runner`], with the extra environment variables `vars`.
    fn runner_with(&self, args: &[&str], vars: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(args)
            .envs(vars.iter().copied())
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove(MINUTE)
            .envs(self.minute())
            .current_dir(&self.work)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Makes a minute of a step's time limit last `SHORT_MINUTE` seconds in the commands that
    /// follow.
    #[cfg(unix)]
    fn shorten(&self) {
        fs::write(self.root.join("minute"), "").unwrap();
    }

    /// The short minute for a scratch folder that holds the file `minute`, which a test of the
    /// time limit writes, and no setting for any other.
    #[cfg_attr(
        not(unix),
        expect(clippy::unused_self, reason = "only Unix reads the folder")
    )]
    fn minute(&self) -> Option<(&'static str, &'static str)> {
        #[cfg(unix)]
        if self.root.join("minute").exists() {
            return Some((MINUTE, SHORT_MINUTE));
        }
        None
    }

    /// Runs a record command against `run` and returns its standard output.
    fn ok(&self, run: &str, command: &str, rest: &[&str]) -> String {
        let state = self.state.to_str().unwrap();
        let mut args = vec![command, "--state", state, "--run", run];
        args.extend_from_slice(rest);
        let out = self.runner(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "runner {args:?} failed: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn start(&self, run: &str, workflow: &str, budget: &str, inputs: &[&str]) {
        let file = format!("{run}.yaml");
        fs::write(self.work.join(&file), workflow).unwrap();
        let mut rest = vec!["--workflow", &file, "--budget", budget];
        for input in inputs {
            rest.extend(["--input", input]);
        }
        self.ok(run, "start", &rest);
    }

    fn next(&self, run: &str) -> Value {
        let out = self.ok(run, "next", &[]);
        serde_json::from_str(&out).unwrap_or_else(|_| Value::String(out.trim().to_owned()))
    }

    fn submit(&self, run: &str, step: &str, output: &str, spent: &str) -> String {
        let file = self.root.join(format!("{run}-{step}-output.json"));
        fs::write(&file, output).unwrap();
        let file = file.to_str().unwrap();
        self.ok(
            run,
            "submit",
            &["--step", step, "--output", file, "--spent", spent],
        )
    }

    fn status(&self, run: &str) -> Value {
        serde_json::from_str(&self.ok(run, "status", &[])).unwrap()
    }

    fn results(&self, run: &str, step: &str) -> Vec<Value> {
        let status = self.status(run);
        let results = status["results"].as_array().unwrap();
        results
            .iter()
            .filter(|r| r["step"] == step)
            .cloned()
            .collect()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=runner",
            "-c",
            "user.email=runner@example.invalid",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn assert_usage_error(out: &Output, usage: &str) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("usage: {usage}\n")
    );
}

#[test]
fn start_rejects_undefined_options() {
    let s = Scratch::new("start-option");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
        "--workflw",
        "r.yaml",
    ]);
    assert_usage_error(
        &out,
        "runner start --state <dir> --run <id> --workflow <file> [--budget <units>] [--workdir <dir>] [--input <name>=<file>]...",
    );
    assert!(s.state.read_dir().unwrap().next().is_none());
}

#[test]
fn supply_rejects_undefined_options() {
    let s = Scratch::new("supply-option");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let before = s.status("r");
    fs::write(s.work.join("changed.txt"), "gadgets\n").unwrap();
    let out = s.runner(&[
        "supply",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--input",
        "scope=changed.txt",
        "--workflow",
        "r.yaml",
    ]);
    assert_usage_error(
        &out,
        "runner supply --state <dir> --run <id> --input <name>=<file>",
    );
    assert_eq!(s.status("r"), before);
    assert!(!s.state.join("runs/r/inputs/scope/2").exists());
}

#[test]
fn status_rejects_undefined_options() {
    let s = Scratch::new("status-option");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let out = s.runner(&[
        "status",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--input",
        "scope=scope.txt",
    ]);
    assert_usage_error(&out, "runner status --state <dir> --run <id>");
}

#[test]
fn start_rejects_repeated_workdir() {
    let s = Scratch::new("workdir-option");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
        "--workdir",
        ".",
        "--workdir",
        ".",
    ]);
    assert_usage_error(
        &out,
        "runner start --state <dir> --run <id> --workflow <file> [--budget <units>] [--workdir <dir>] [--input <name>=<file>]...",
    );
    assert!(s.state.read_dir().unwrap().next().is_none());
}

#[test]
fn next_rejects_undefined_options() {
    let s = Scratch::new("next-option");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let before = s.status("r");
    let state = s.state.to_str().unwrap();
    let out = s.runner(&["next", "--state", state, "--run", "r", "--step", "write"]);
    assert_usage_error(&out, "runner next --state <dir> --run <id>");
    assert_eq!(s.status("r"), before);
}

#[test]
fn submit_rejects_undefined_options() {
    let s = Scratch::new("submit-option");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    let before = s.status("r");
    let state = s.state.to_str().unwrap();
    let out = s.runner(&[
        "submit",
        "--state",
        state,
        "--run",
        "r",
        "--step",
        "write",
        "--outptu",
        "expected.json",
        "--spent",
        "1",
    ]);
    assert_usage_error(
        &out,
        "runner submit --state <dir> --run <id> --step <step> --output <file> --spent <units>",
    );
    assert_eq!(s.status("r"), before);
}

#[test]
fn authorize_rejects_undefined_options() {
    let s = Scratch::new("authorize-option");
    s.start("r", SAMPLE, "1", &["scope=scope.txt"]);
    let before = s.status("r");
    let state = s.state.to_str().unwrap();
    let out = s.runner(&[
        "authorize",
        "--state",
        state,
        "--run",
        "r",
        "--amount",
        "3",
        "--budget",
        "3",
    ]);
    assert_usage_error(
        &out,
        "runner authorize --state <dir> --run <id> --amount <units>",
    );
    assert_eq!(s.status("r"), before);
}

#[test]
fn record_outside_repository() {
    let s = Scratch::new("outside");
    git(&s.work, &["init", "--quiet"]);
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    git(&s.work, &["add", "--all"]);
    git(&s.work, &["commit", "--quiet", "--message", "fixture"]);

    let inside = s.work.join("state");
    let args = ["start", "--state", inside.to_str().unwrap(), "--run", "r"];
    let refused = s.runner(&[&args[..], &["--workflow", "r.yaml", "--budget", "9"]].concat());
    assert_eq!(refused.status.code(), Some(1));
    assert!(!inside.exists());

    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert!(s.state.join("runs/r/record").read_dir().unwrap().count() > 1);
    assert_eq!(git(&s.work, &["status", "--porcelain", "--ignored"]), "");
}

#[test]
fn outputs_stored_by_run() {
    let s = Scratch::new("outputs");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n", "2");
    s.next("r");
    let write = fs::read_to_string(s.state.join("runs/r/steps/write/1")).unwrap();
    assert_eq!(write, "{\"scenarios\": 1}\n");
    let hash = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
    assert_eq!(
        hash.trim(),
        git(&s.work, &["hash-object", "expected.json"]).trim()
    );
    for (step, output) in [
        ("write", "runs/r/steps/write/1"),
        ("record", "runs/r/steps/record/1"),
    ] {
        assert_eq!(s.results("r", step)[0]["output"], output);
    }

    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schemas/examples/inventory.json");
    let mut pack: Value = serde_json::from_slice(&fs::read(examples).unwrap()).unwrap();
    pack["scenarios"][0]["implementation"] =
        json!({ "result": "passed", "artifact": "runs/r/steps/record/1" });
    let matrix = check_pack(&pack);
    assert_eq!(matrix[0]["level"], "implemented");
}

/// Checks a pack with the specification pack checker, built from this workspace.
fn check_pack(pack: &Value) -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schemas/Cargo.toml");
    let mut child = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--locked", "--manifest-path"])
        .arg(manifest)
        .args(["--", "validate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), pack).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn agent_success_claim_does_not_advance() {
    let s = Scratch::new("claim");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("write"), Some("Sage"))
    );
    let verdict = s.submit(
        "r",
        "write",
        r#"{"status":"success","summary":"all checks pass"}"#,
        "2",
    );
    assert_eq!(verdict.trim(), "step `write` failed its check");

    let status = s.status("r");
    assert_eq!(status["current"], "write");
    assert_eq!(s.results("r", "record"), Vec::<Value>::new());
    let repair = &status["repairs"][0];
    assert_eq!(repair["role"], "Sage");
    assert_eq!(repair["inputs"]["scope"], "runs/r/inputs/scope/1");
    assert!(
        repair["expected"]
            .as_str()
            .unwrap()
            .contains("expected.json")
    );
    // The status line comes first; the validator's own output, such as a git warning, follows.
    let actual = repair["actual"].as_str().unwrap();
    let ended = actual.lines().next().unwrap();
    assert!(ended.ends_with("` exited with status 1"), "{actual}");
    assert_eq!(repair["artifacts"][0], "runs/r/steps/write/1");

    let retry = s.next("r");
    assert_eq!(
        (retry["step"].as_str(), retry["attempt"].as_u64()),
        (Some("write"), Some(2))
    );
}

#[test]
fn decision_only_on_budget() {
    let s = Scratch::new("decision");
    let failing = SAMPLE.replace(
        r#"[git, hash-object, "{input:write}"]"#,
        "[git, hash-object, absent.txt]",
    );
    let once = SAMPLE.replace("attempts: 2", "attempts: 1");
    s.start("missing", SAMPLE, "9", &[]);
    s.start("attempts", &once, "9", &["scope=scope.txt"]);
    s.next("attempts");
    s.submit("attempts", "write", "{}", "1");
    s.start("failure", &failing, "9", &["scope=scope.txt"]);
    s.next("failure");
    s.submit("failure", "write", "{\"scenarios\": 1}\n", "1");
    // `start` refuses a definition with a path that skips a required check, so this run's
    // recorded workflow loses the check afterwards, as an edit to the state directory would.
    s.start("checks", SAMPLE, "9", &["scope=scope.txt"]);
    let record = s.state.join("runs/checks/record");
    let latest = record.read_dir().unwrap().count();
    let saved = fs::read(record.join(format!("{latest}.json"))).unwrap();
    let mut saved: Value = serde_json::from_slice(&saved).unwrap();
    let workflow = saved["workflow"].as_str().unwrap();
    saved["workflow"] = workflow.replace("    checks: [scenarios]\n", "").into();
    let edited = serde_json::to_vec(&saved).unwrap();
    fs::write(record.join(format!("{}.json", latest + 1)), edited).unwrap();
    s.next("checks");
    s.submit("checks", "write", "{\"scenarios\": 1}\n", "1");
    s.start("budget", SAMPLE, "2", &["scope=scope.txt"]);
    let unstartable = SAMPLE.replace(
        r#"[git, hash-object, "{input:write}"]"#,
        "[no-such-program-for-runner-tests]",
    );
    s.start("unstartable", &unstartable, "9", &["scope=scope.txt"]);
    s.next("unstartable");
    s.submit("unstartable", "write", "{\"scenarios\": 1}\n", "1");

    let blocks = [
        ("missing", "write", "missing-input"),
        ("attempts", "write", "attempts"),
        ("failure", "record", "failure-transition"),
        ("checks", "record", "missing-checks"),
        ("budget", "write", "spending"),
    ];
    let continues = [
        "`scope` has a checked value",
        "a corrected input after diagnosis",
        "a corrected input",
        "passing results for `scenarios`",
        "an operator authorizes at least 1 more",
    ];
    for ((run, step, cause), when) in blocks.into_iter().zip(continues) {
        let block = &s.next(run)["blocked"];
        assert_eq!(
            (&block["step"], &block["cause"], &block["resume_when"]),
            (&json!(step), &json!(cause), &json!(when)),
            "{run}"
        );
        let decision = &block["decision"];
        if cause == "spending" {
            assert_eq!(decision, &json!({ "needed": 3, "remaining": 2 }));
        } else {
            assert!(decision.is_null(), "{run} requested a decision");
        }
    }
    let block = &s.next("unstartable")["blocked"];
    let when = block["resume_when"].as_str().unwrap();
    assert_eq!(
        (&block["step"], &block["cause"]),
        (&json!("record"), &json!("failure-transition"))
    );
    assert!(
        when.starts_with(
            "a new run whose step programs start: cannot start `no-such-program-for-runner-tests`: "
        ),
        "{when}"
    );
}

/// A step that reads an output the run can't have produced yet never starts: `start` refuses
/// the definition, so no run blocks waiting for that output.
#[test]
fn start_refuses_a_read_before_its_step_passes() {
    let s = Scratch::new("unproduced");
    // `write` reads the output of `record`, which runs only after `write` passes.
    let unproduced = SAMPLE.replacen("    inputs: [scope]\n", "    inputs: [scope, record]\n", 1);
    fs::write(s.work.join("unproduced.yaml"), unproduced).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "unproduced.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "step `write` reads the output of `record`, but a path from the start step reaches \
             `write` before `record` passes"
        ),
        "{stderr}"
    );
    assert!(!s.state.join("runs/r").exists());
}

/// Starts run `r` with `--workdir dir` and `rest` after the workflow, from the working tree.
fn command_in(s: &Scratch, verb: &str, dir: &Path, rest: &[&str]) -> Output {
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let mut args = vec![
        verb,
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
        "--workdir",
        dir.to_str().unwrap(),
    ];
    args.extend_from_slice(rest);
    s.runner(&args)
}

fn start_in(s: &Scratch, dir: &Path) -> Output {
    command_in(s, "start", dir, &[])
}

/// `start` refuses a run directory unless it is outside every repository, or a repository of its
/// own with no remote, no ref beyond one local branch, and a parent outside every repository. A
/// linked worktree, a repository with alternates, the main checkout with a remote, an ordinary
/// clone, and an isolated directory inside another checkout are refused with the name of
/// `runner isolate`, and `run --workflow` refuses them the same way. A directory
/// `runner isolate` made outside every repository starts the run.
#[test]
fn start_refuses_a_workdir_that_shares_a_repository() {
    let s = Scratch::new("shared-workdir");
    let source = s.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("a.txt"), "a").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "base"]);
    let source_arg = source.to_str().unwrap();

    let worktree = s.root.join("worktree");
    git(
        &source,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            worktree.to_str().unwrap(),
        ],
    );
    let alternates = s.root.join("alternates");
    git(
        &s.root,
        &[
            "clone",
            "--quiet",
            "--shared",
            source_arg,
            alternates.to_str().unwrap(),
        ],
    );
    let inside = worktree.join("sub");
    fs::create_dir_all(&inside).unwrap();

    let clone = s.root.join("clone");
    git(
        &s.root,
        &["clone", "--quiet", source_arg, clone.to_str().unwrap()],
    );
    let nested = source.join("nested");
    let made = s.runner(&[
        "isolate",
        "--source",
        source_arg,
        "--base",
        "HEAD",
        "--branch",
        "factory/n",
        "--dir",
        s.root.join("moved").to_str().unwrap(),
    ]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    fs::rename(s.root.join("moved"), &nested).unwrap();
    git(&source, &["remote", "add", "origin", source_arg]);

    let out = command_in(&s, "run", &worktree, &["--", "true"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("runner isolate"));
    assert!(s.state.read_dir().unwrap().next().is_none());

    for shared in [&worktree, &alternates, &inside, &clone, &source, &nested] {
        let out = start_in(&s, shared);
        assert_eq!(out.status.code(), Some(1), "{}", shared.display());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("runner isolate"), "{stderr}");
        assert!(s.state.read_dir().unwrap().next().is_none());
    }

    let isolated = s.root.join("isolated");
    let made = s.runner(&[
        "isolate",
        "--source",
        source_arg,
        "--base",
        "HEAD",
        "--branch",
        "factory/r",
        "--dir",
        isolated.to_str().unwrap(),
    ]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let out = start_in(&s, &isolated);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository with one branch and no remote still holds another run's work when an object no
/// ref reaches is in its store, such as the commit of a deleted branch. `start` refuses it and
/// records nothing; a directory `runner isolate` made starts the run.
#[test]
fn start_refuses_a_store_with_unreachable_objects() {
    let s = Scratch::new("stray-objects");
    let source = s.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("a.txt"), "a").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "base"]);
    let isolate = |name: &str| {
        let dir = s.root.join(name);
        let made = s.runner(&[
            "isolate",
            "--source",
            source.to_str().unwrap(),
            "--base",
            "HEAD",
            "--branch",
            "factory/r",
            "--dir",
            dir.to_str().unwrap(),
        ]);
        assert!(made.status.success());
        dir
    };
    let stray = isolate("stray");
    let own = git(&stray, &["branch", "--show-current"]);
    git(&stray, &["checkout", "--quiet", "-b", "other"]);
    fs::write(stray.join("b.txt"), "another run's work").unwrap();
    git(&stray, &["add", "--all"]);
    git(&stray, &["commit", "--quiet", "--message", "other"]);
    git(&stray, &["checkout", "--quiet", own.trim()]);
    git(
        &stray,
        &["branch", "--quiet", "--delete", "--force", "other"],
    );

    let out = start_in(&s, &stray);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no ref reaches"), "{stderr}");
    assert!(stderr.contains("runner isolate"), "{stderr}");
    assert!(s.state.read_dir().unwrap().next().is_none());

    let out = start_in(&s, &isolate("fresh"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The Git variables that redirect a command are removed from the environment of the commands a
/// run launches, so a step finds the repository `start` approved and not another one named by
/// the variable: here the source, which holds a commit the isolated directory doesn't.
#[cfg(unix)]
#[test]
fn steps_do_not_inherit_git_redirects() {
    let s = Scratch::new("redirects");
    let source = s.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("a.txt"), "a").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "base"]);
    let isolated = s.root.join("isolated");
    let made = s.runner(&[
        "isolate",
        "--source",
        source.to_str().unwrap(),
        "--base",
        "HEAD",
        "--branch",
        "factory/r",
        "--dir",
        isolated.to_str().unwrap(),
    ]);
    assert!(made.status.success());
    fs::write(source.join("b.txt"), "b").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "parked"]);
    let parked = git(&source, &["rev-parse", "HEAD"]);

    let workflow = r#"
name: redirects
inputs: [scope]
required_checks: [scenarios]
start: look
steps:
  - id: look
    kind: command
    command: [sh, -c, 'git cat-file -t PARKED > seen.txt 2>&1; cat "$0"', "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: write, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: write
    kind: agent
    agent: Sage
    inputs: [look]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
"#
    .replace("PARKED", parked.trim());
    fs::write(s.work.join("r.yaml"), workflow).unwrap();
    let redirected = |args: &[&str]| {
        s.runner_with(
            args,
            &[
                ("GIT_DIR", source.join(".git").to_str().unwrap()),
                (
                    "GIT_OBJECT_DIRECTORY",
                    source.join(".git/objects").to_str().unwrap(),
                ),
            ],
        )
    };
    let state = s.state.to_str().unwrap();
    let started = redirected(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
        "--workdir",
        isolated.to_str().unwrap(),
    ]);
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let next = redirected(&["next", "--state", state, "--run", "r"]);
    assert!(
        next.status.success(),
        "{}",
        String::from_utf8_lossy(&next.stderr)
    );
    let seen = fs::read_to_string(isolated.join("seen.txt")).unwrap();
    assert!(
        !seen.starts_with("commit"),
        "the step saw the source's commit: {seen}"
    );
}

/// The dispatch program the runner launches for an agent step finds the repository `start`
/// approved too, whatever `GIT_DIR` and `GIT_WORK_TREE` name.
#[cfg(unix)]
#[test]
fn dispatch_program_does_not_inherit_git_redirects() {
    let s = Scratch::new("dispatch-redirects");
    let source = s.root.join("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet"]);
    fs::write(source.join("a.txt"), "a").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "base"]);
    let isolated = s.root.join("isolated");
    let made = s.runner(&[
        "isolate",
        "--source",
        source.to_str().unwrap(),
        "--base",
        "HEAD",
        "--branch",
        "factory/r",
        "--dir",
        isolated.to_str().unwrap(),
    ]);
    assert!(made.status.success());
    fs::write(source.join("b.txt"), "b").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "--message", "parked"]);
    let parked = git(&source, &["rev-parse", "HEAD"]);

    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let script = format!(
        "env | grep -E '^GIT_(DIR|WORK_TREE)=' > seen-vars.txt; git cat-file -t {} > seen-git.txt 2>&1",
        parked.trim()
    );
    let ran = s.runner_with(
        &[
            "run",
            "--state",
            s.state.to_str().unwrap(),
            "--run",
            "r",
            "--workflow",
            "r.yaml",
            "--budget",
            "9",
            "--input",
            "scope=scope.txt",
            "--workdir",
            isolated.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            &script,
            "sh",
        ],
        &[
            ("GIT_DIR", source.join(".git").to_str().unwrap()),
            ("GIT_WORK_TREE", source.to_str().unwrap()),
        ],
    );
    let vars = fs::read_to_string(isolated.join("seen-vars.txt"))
        .unwrap_or_else(|why| panic!("the dispatch program did not run: {why}\n{ran:?}"));
    assert_eq!(vars, "", "the dispatch program inherited a Git redirect");
    let seen = fs::read_to_string(isolated.join("seen-git.txt")).unwrap();
    assert!(
        !seen.starts_with("commit"),
        "the dispatch program saw the source's commit: {seen}"
    );
}
/// A work directory that does not exist, or that can't be inspected, is refused before the run
/// is recorded, so the state directory stays empty.
#[test]
fn start_refuses_a_missing_work_directory() {
    let s = Scratch::new("missing-workdir");
    let out = start_in(&s, &s.root.join("absent"));
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("can't inspect"), "{stderr}");
    assert!(s.state.read_dir().unwrap().next().is_none());
}

/// A run of a workflow that sets no budget needs `--budget`; without it, `start` refuses the
/// run and leaves the state directory empty.
#[test]
fn start_without_any_budget_is_refused() {
    let s = Scratch::new("no-budget");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--input",
        "scope=scope.txt",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "the workflow sets no budget, so give the run's budget with --budget <units>"
        ),
        "{stderr}"
    );
    assert!(s.state.read_dir().unwrap().next().is_none());
}

/// Prepares from the scope, then calls the `checking` workflow, which `checking.yaml` beside it
/// defines, with the prepared output.
const CALLER: &str = r#"
name: caller
inputs: [scope]
required_checks: [scenarios]
start: prepare
steps:
  - id: prepare
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: call, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: call
    kind: workflow
    workflow: checking
    inputs: [prepare]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
"#;

/// Reviews the output its caller passes as `prepare` with the `notes` the run supplies, and
/// checks the review with the `VALIDATION` the test sets.
const CHECKING: &str = r"
name: checking
inputs: [prepare, notes]
required_checks: [reviewed]
start: review
steps:
  - id: review
    kind: agent
    agent: Sage
    inputs: [prepare, notes]
    output_schema: result.schema.json
    validation: VALIDATION
    checks: [reviewed]
    transitions: { success: complete, failure: review }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
";

/// The called workflow, checked by `program` with its output as the argument.
fn checking(program: &str) -> String {
    let validation = serde_json::to_string(&[program, "{output}"]).unwrap();
    CHECKING.replace("VALIDATION", &validation)
}

/// Runs `runner start` for run `r` of `caller.yaml` with `inputs`.
fn start_caller(s: &Scratch, inputs: &[&str]) -> Output {
    fs::write(s.work.join("caller.yaml"), CALLER).unwrap();
    let state = s.state.to_str().unwrap();
    let mut args = vec!["start", "--state", state, "--run", "r"];
    args.extend(["--workflow", "caller.yaml", "--budget", "9"]);
    for input in inputs {
        args.extend(["--input", input]);
    }
    s.runner(&args)
}

/// `start` keeps the text of each workflow a call step runs, beside the run's own, and pins its
/// check programs. An input the called workflow takes and its call step doesn't pass belongs to
/// the run, so `start` and `supply` take it; one the call step passes doesn't.
#[test]
fn start_keeps_each_called_workflow_with_its_inputs_and_checks() {
    let s = Scratch::new("called");
    let runner = env!("CARGO_BIN_EXE_runner");
    let called = checking(runner);
    fs::write(s.work.join("checking.yaml"), &called).unwrap();
    fs::write(s.work.join("notes.txt"), "notes\n").unwrap();

    let passed = start_caller(&s, &["scope=scope.txt", "prepare=scope.txt"]);
    assert_eq!(passed.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&passed.stderr),
        "`prepare` is not an input of workflow `caller` or an input a workflow it calls takes \
         from the run\n"
    );
    assert!(!s.state.join("runs/r").exists());

    let out = start_caller(&s, &["scope=scope.txt", "notes=notes.txt"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let status = s.status("r");
    assert_eq!(status["children"], json!({ "checking": called }));
    assert_eq!(status["inputs"], json!({ "notes": 1, "scope": 1 }));
    let pinned = status["checks"][runner]["sha256"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(pinned.len(), 64, "{status}");

    let notes = s.root.join("notes.txt");
    fs::write(&notes, "more notes\n").unwrap();
    let input = format!("notes={}", notes.display());
    let said = s.ok("r", "supply", &["--input", &input]);
    assert_eq!(said.trim(), "input `notes` changed");
}

/// A run whose first step is a call step, and whose called start step also completes that
/// workflow, can stop after that step passes and before the call step takes its output. A
/// changed input supplied then starts a new walk, so `next` runs the called step again on the
/// new input instead of returning the output of the old one.
#[test]
fn a_changed_input_after_a_stop_runs_the_called_step_again() {
    let s = Scratch::new("returned-changed");
    let (head, call) = CALLER.split_once("  - id: prepare").unwrap();
    let call = &call[call.find("  - id: call").unwrap()..];
    let caller = format!("{head}{call}")
        .replace("start: prepare", "start: call")
        .replace("    inputs: [prepare]\n", "    inputs: [scope]\n");
    let workflow = CHECKING
        .replace("[prepare, notes]", "[scope, notes]")
        .replace("VALIDATION", r#"[git, hash-object, "{output}"]"#);
    fs::write(s.work.join("caller.yaml"), caller).unwrap();
    fs::write(s.work.join("checking.yaml"), workflow).unwrap();
    let notes = s.root.join("notes.txt");
    fs::write(&notes, "notes\n").unwrap();
    let state = s.state.to_str().unwrap();
    let notes_input = format!("notes={}", notes.display());
    let out = s.runner(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "caller.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
        "--input",
        &notes_input,
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(s.next("r")["step"], "call/review");
    let output = s.root.join("review-output.json");
    fs::write(&output, "{\"scenarios\": 1}\n").unwrap();
    let output = output.to_str().unwrap();
    s.ok(
        "r",
        "submit",
        &["--step", "call/review", "--output", output, "--spent", "1"],
    );
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));

    // Stop the run where `call/review` has reached `complete` and `call` has no result yet.
    let records = s.state.join("runs/r/record");
    let mut versions: Vec<(u64, PathBuf)> = fs::read_dir(&records)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (
                path.file_stem().unwrap().to_str().unwrap().parse().unwrap(),
                path,
            )
        })
        .collect();
    versions.sort();
    let stopped = versions
        .iter()
        .rposition(|(_, path)| {
            let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            let moved = record["transitions"].as_array().unwrap().last();
            record["current"] == "call/review"
                && moved.is_some_and(|moved| {
                    moved["from"] == "call/review" && moved["to"] == "complete"
                })
        })
        .expect("no saved record between the called step and its call step");
    for (_, path) in &versions[stopped + 1..] {
        fs::remove_file(path).unwrap();
    }

    fs::write(&notes, "more notes\n").unwrap();
    let said = s.ok("r", "supply", &["--input", &notes_input]);
    assert_eq!(said.trim(), "input `notes` changed");
    let work = s.next("r");
    assert_eq!(work["step"], "call/review", "{work}");
    let cited = work["inputs"]["notes"].as_str().unwrap_or_default();
    assert!(cited.ends_with("inputs/notes/2"), "{work}");
}

/// `start` refuses a call step whose names would cite two files: one that derives a name its
/// workflow doesn't take, and one that passes an input a workflow it calls takes from the run.
/// Each refusal leaves no run behind.
#[test]
fn start_refuses_a_call_step_whose_inputs_do_not_match() {
    let s = Scratch::new("unmatched");
    let called = checking("git");
    let inner = r#"
name: inner
inputs: [prepare]
required_checks: [looked]
start: look
steps:
  - id: look
    kind: agent
    agent: Sage
    inputs: [prepare]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [looked]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
"#;
    fs::write(s.work.join("inner.yaml"), inner).unwrap();
    let cases = [
        (
            CALLER.replace(
                "    inputs: [prepare]\n    output_schema",
                "    inputs: [prepare]\n    derived_inputs: { extra: { from: prepare, at: /expectation } }\n    output_schema",
            ),
            called.clone(),
            "step `call` derives `extra`, which is not an input of workflow `checking`\n",
        ),
        (
            CALLER.to_owned(),
            called.replace(
                "kind: agent\n    agent: Sage\n    inputs: [prepare, notes]",
                "kind: workflow\n    workflow: inner\n    inputs: [notes]",
            ),
            "step `call` passes `prepare`, and a workflow it calls takes `prepare` from the run; \
             pass it on at each call step instead\n",
        ),
    ];
    let state = s.state.to_str().unwrap();
    for (caller, checking, refusal) in cases {
        fs::write(s.work.join("caller.yaml"), caller).unwrap();
        fs::write(s.work.join("checking.yaml"), checking).unwrap();
        let out = s.runner(&[
            "start",
            "--state",
            state,
            "--run",
            "r",
            "--workflow",
            "caller.yaml",
            "--budget",
            "9",
            "--input",
            "scope=scope.txt",
            "--input",
            "notes=scope.txt",
        ]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert_eq!(stderr, refusal);
        assert!(!s.state.join("runs/r").exists(), "{refusal}");
    }
}

/// `start` refuses a call step whose workflow it can't run: one missing beside the definition,
/// an invalid one, a file that defines another workflow, and a workflow that calls itself
/// through another. Each refusal leaves no run behind.
#[test]
fn start_refuses_a_called_workflow_it_cannot_run() {
    let s = Scratch::new("uncallable");
    let called = checking("git");
    let cases = [
        (
            None,
            "cannot read workflow `checking`, which step `call` calls, from `",
        ),
        (
            Some(called.replace("start: review", "start: missing")),
            "workflow `checking`, which step `call` calls, is invalid:\n\
             start step `missing` does not exist",
        ),
        (
            Some(called.replace("name: checking", "name: other")),
            "checking.yaml` defines workflow `other`, but step `call` calls `checking`",
        ),
        (
            Some(called.replace(
                "kind: agent\n    agent: Sage",
                "kind: workflow\n    workflow: caller",
            )),
            "step `review` calls workflow `caller`, which is already running: `caller` calls \
             `checking` calls `caller`",
        ),
    ];
    for (text, refusal) in cases {
        if let Some(text) = &text {
            fs::write(s.work.join("checking.yaml"), text).unwrap();
        }
        let out = start_caller(&s, &["scope=scope.txt"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(refusal), "{refusal}: {stderr}");
        assert!(!s.state.join("runs/r").exists(), "{refusal}");
    }
}

/// Prepares from the scope, then needs a client package before Sage writes scenarios.
const PACKAGED: &str = r#"
name: packaged
inputs: [scope, client]
required_checks: [scenarios]
start: prepare
steps:
  - id: prepare
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: write, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: write
    kind: agent
    agent: Sage
    inputs: [prepare, client]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn blocked_step_resumes_same_run() {
    let s = Scratch::new("resume");
    s.start("blocked", PACKAGED, "9", &["scope=scope.txt"]);
    s.start("ready", SAMPLE, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("blocked")["blocked"]["step"], "write");
    let before = s.status("blocked");

    s.next("ready");
    s.submit("ready", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("ready"), "run `ready` is complete");
    assert_eq!(s.next("blocked")["blocked"]["cause"], "missing-input");
    let after = s.status("blocked");
    assert_eq!(
        (&after["budget"], &after["results"]),
        (&before["budget"], &before["results"])
    );

    fs::write(s.work.join("client.txt"), "example-client 1.0\n").unwrap();
    s.ok("blocked", "supply", &["--input", "client=client.txt"]);
    let order = s.next("blocked");
    assert_eq!(
        (order["step"].as_str(), order["attempt"].as_u64()),
        (Some("write"), Some(1))
    );
    assert_eq!(s.results("blocked", "prepare").len(), 1);
    s.submit("blocked", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("blocked"), "run `blocked` is complete");
}

/// `write` reads the output of `extra` when the run went through it, and runs without it when
/// `choose` sent the run straight to `write`.
const OPTIONAL: &str = r#"
name: optional
inputs: [scope]
required_checks: [scenarios]
start: choose
steps:
  - id: choose
    kind: agent
    agent: Linden
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: write
      failure: choose
      branches:
        - when: /expectation
          to: extra
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: extra
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: write, failure: extra }
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: write
    kind: agent
    agent: Sage
    inputs: [scope]
    optional_inputs: [extra]
    output_schema: result.schema.json
    validation: [git, rev-parse, --sq-quote, "{input:extra}"]
    checks: [scenarios]
    transitions: { success: complete, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// An optional input is the step's output file on a path that passed that step, and is absent
/// from the work order and empty in the prompt and validation arguments on a path that didn't.
#[test]
fn an_optional_input_is_empty_until_its_step_passes() {
    let s = Scratch::new("optional-input");
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("write.md"), "Extra: [{input:extra}]\n").unwrap();
    let mut seen = Vec::new();
    for (run, through) in [("without", false), ("with", true)] {
        s.start(run, OPTIONAL, "9", &["scope=scope.txt"]);
        s.next(run);
        let chosen = format!("{{\"expectation\": {through}}}\n");
        s.submit(run, "choose", &chosen, "1");
        if through {
            assert_eq!(s.next(run)["step"], "extra");
            s.submit(run, "extra", "{}\n", "1");
        }
        let order = s.next(run);
        assert_eq!(order["step"], "write", "{run}");
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        s.submit(run, "write", "{}\n", "1");
        assert_eq!(s.next(run), format!("run `{run}` is complete"));
        let checked = s.results(run, "write")[0]["validation"][3].clone();
        seen.push((order["inputs"].get("extra").cloned(), prompt, checked));
    }

    let (input, prompt, argument) = &seen[0];
    assert_eq!(input, &None);
    assert!(prompt.starts_with("Extra: []\n"), "{prompt}");
    assert_eq!(argument, "");
    let (input, prompt, argument) = &seen[1];
    let file = input.as_ref().and_then(Value::as_str).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "{}\n");
    assert!(
        prompt.starts_with(&format!("Extra: [{file}]\n")),
        "{prompt}"
    );
    assert_eq!(argument, file);
}

/// After `supply` of a changed input sends the run past `extra`, `write` doesn't read the result
/// `extra` passed on the earlier walk: its work order omits the file, and the prompt and
/// validation argument are empty.
#[test]
fn an_optional_input_reads_only_the_current_walk() {
    let s = Scratch::new("optional-walk");
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("write.md"), "Extra: [{input:extra}]\n").unwrap();
    s.start("r", OPTIONAL, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"expectation\": true}\n", "1");
    assert_eq!(s.next("r")["step"], "extra");
    s.submit("r", "extra", "{}\n", "1");
    assert!(s.next("r")["inputs"].get("extra").is_some());
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    s.submit("r", "choose", "{\"expectation\": false}\n", "1");
    let order = s.next("r");
    assert_eq!(order["step"], "write");
    assert_eq!(order["inputs"].get("extra"), None);
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with("Extra: []\n"), "{prompt}");
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert_eq!(s.results("r", "write")[1]["validation"][3], "");
}

/// `write` also reads `notes`, which `choose` and `extra` don't. After `supply` of a new `notes`,
/// the walk reuses `choose` and `extra` without new work, and `write`, which runs again, reads the
/// output `extra` passed on the earlier walk: a reused result passes its step on the current walk.
#[test]
fn an_optional_input_reads_a_result_reused_on_the_current_walk() {
    let s = Scratch::new("optional-reused");
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("write.md"), "Extra: [{input:extra}]\n").unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let workflow = OPTIONAL
        .replace("\ninputs: [scope]\n", "\ninputs: [scope, notes]\n")
        .replace(
            "[scope]\n    optional_inputs",
            "[scope, notes]\n    optional_inputs",
        );
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"expectation\": true}\n", "1");
    assert_eq!(s.next("r")["step"], "extra");
    s.submit("r", "extra", "{}\n", "1");
    let extra = s.next("r")["inputs"]["extra"].clone();
    let file = extra.as_str().unwrap().to_owned();
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    let order = s.next("r");
    assert_eq!(order["step"], "write");
    assert_eq!(s.results("r", "choose").len(), 1);
    assert_eq!(s.results("r", "extra").len(), 1);
    assert_eq!(order["inputs"]["extra"], extra);
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    assert!(
        prompt.starts_with(&format!("Extra: [{file}]\n")),
        "{prompt}"
    );
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert_eq!(s.results("r", "write")[1]["validation"][3], extra);
}

/// A walk that reuses every step up to `complete` leaves the next walk free to reuse them again:
/// each `supply` of a new `notes`, which only `extra` reads and this path skips, completes the run
/// again with no new work, charge, or attempt.
#[test]
fn a_walk_reused_to_complete_is_reused_again_on_each_later_walk() {
    let s = Scratch::new("optional-again");
    fs::write(s.work.join("notes.txt"), "0\n").unwrap();
    let workflow = OPTIONAL
        .replace("\ninputs: [scope]\n", "\ninputs: [scope, notes]\n")
        .replace(
            "Rowan\n    inputs: [scope]",
            "Rowan\n    inputs: [scope, notes]",
        );
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"expectation\": false}\n", "1");
    assert_eq!(s.next("r")["step"], "write");
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
    let budget = s.status("r")["budget"].clone();
    for walk in 1..=3 {
        fs::write(s.work.join("notes.txt"), format!("{walk}\n")).unwrap();
        s.ok("r", "supply", &["--input", "notes=notes.txt"]);
        assert_eq!(s.next("r"), "run `r` is complete", "walk {walk}");
        assert_eq!(s.status("r")["budget"], budget, "walk {walk}");
        let results = (
            s.results("r", "choose").len(),
            s.results("r", "write").len(),
        );
        assert_eq!(results, (1, 1), "walk {walk}");
    }
}

/// `OPTIONAL`, where `extra` routes back to `choose` when it asks something, and `choose` also
/// declares `extra` an optional input that its validation reads.
const OPTIONAL_ROUTED: &str = r#"
name: optional
inputs: [scope]
required_checks: [scenarios]
start: choose
steps:
  - id: choose
    kind: agent
    agent: Linden
    inputs: [scope]
    optional_inputs: [extra]
    output_schema: result.schema.json
    validation: [git, rev-parse, --sq-quote, "{input:extra}"]
    transitions:
      success: write
      failure: choose
      branches:
        - when: /expectation
          to: extra
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: extra
    kind: agent
    agent: Rowan
    inputs: [scope, choose]
    output_schema: asks.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: write
      failure: extra
      branches:
        - when: /needs_evidence
          to: choose
          route_back: 1
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: write
    kind: agent
    agent: Sage
    inputs: [scope]
    optional_inputs: [extra]
    output_schema: result.schema.json
    validation: [git, rev-parse, --sq-quote, "{input:extra}"]
    checks: [scenarios]
    transitions: { success: complete, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// A declared optional input whose step takes part in a route back is empty, not `none`, until
/// that step passes: when `choose` sends the run straight to `write`, `extra` is empty in the
/// prompt and validation argument of `choose`, the step it routes back to, and of `write`. While
/// its route back is active, `choose` reads the question `extra` asked.
#[test]
fn an_optional_input_that_routes_back_is_empty_until_its_step_passes() {
    let s = Scratch::new("optional-routed");
    let asks = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("asks.schema.json"), asks).unwrap();
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    for step in ["choose", "write"] {
        fs::write(
            prompts.join(format!("{step}.md")),
            "Extra: [{input:extra}]\n",
        )
        .unwrap();
    }
    let first_line = |order: &Value| {
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        prompt.lines().next().unwrap_or_default().to_owned()
    };

    s.start("skipped", OPTIONAL_ROUTED, "9", &["scope=scope.txt"]);
    let mut seen = Vec::new();
    for step in ["choose", "write"] {
        let order = s.next("skipped");
        assert_eq!(order["step"], step, "{order}");
        s.submit("skipped", step, "{\"expectation\": false}\n", "1");
        let checked = s.results("skipped", step)[0]["validation"][3].clone();
        seen.push((first_line(&order), checked));
    }
    assert_eq!(s.next("skipped"), "run `skipped` is complete");
    let empty = ("Extra: []".to_owned(), json!(""));
    assert_eq!(seen, [empty.clone(), empty]);

    s.start("asked", OPTIONAL_ROUTED, "9", &["scope=scope.txt"]);
    s.next("asked");
    s.submit("asked", "choose", "{\"expectation\": true}\n", "1");
    assert_eq!(s.next("asked")["step"], "extra");
    s.submit(
        "asked",
        "extra",
        r#"{"needs_evidence": ["Which scope?"]}"#,
        "1",
    );
    let order = s.next("asked");
    assert_eq!(order["step"], "choose", "{order}");
    let asking = order["inputs"]["extra"].as_str().unwrap().to_owned();
    s.submit("asked", "choose", "{\"expectation\": true}\n", "1");
    let checked = s.results("asked", "choose")[1]["validation"][3].clone();
    assert_eq!(
        (first_line(&order), checked),
        (format!("Extra: [{asking}]"), json!(asking))
    );
}

/// `write` also reads `notes`. `choose` answers the question `extra` asked, and a `supply` of a
/// new `notes` then walks the run again before `extra` passes on the new walk. `choose`'s answer
/// read `extra`, which `choose` declares an optional input and which is absent now, so the walk
/// reuses the result `choose` passed before `extra` asked. `extra` reads that result, not the
/// later answer, so the walk reuses `extra`'s question too, and `choose` answers it again. Under
/// its own name `choose` reads the result `extra` read when it asked, result 0, not its later
/// answer, so the question and the step's own output come from one walk.
#[test]
fn a_walk_reuses_no_answer_that_read_an_optional_input_absent_now() {
    let s = Scratch::new("optional-routed-walk");
    let asks = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("asks.schema.json"), asks).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let workflow = OPTIONAL_ROUTED
        .replace("\ninputs: [scope]\n", "\ninputs: [scope, notes]\n")
        .replace(
            "Sage\n    inputs: [scope]",
            "Sage\n    inputs: [scope, notes]",
        );
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"expectation\": true}\n", "1");
    assert_eq!(s.next("r")["step"], "extra");
    s.submit("r", "extra", r#"{"needs_evidence": ["Which scope?"]}"#, "1");
    assert_eq!(s.next("r")["step"], "choose");
    s.submit("r", "choose", "{\"expectation\": false}\n", "1");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    let order = s.next("r");
    assert_eq!(order["step"], "choose", "{order}");
    let asked = fs::read_to_string(order["inputs"]["extra"].as_str().unwrap()).unwrap();
    assert_eq!(asked, r#"{"needs_evidence": ["Which scope?"]}"#);
    assert_eq!(s.status("r")["walked"], json!({"choose": 0, "extra": 1}));
    let choose = s.results("r", "choose");
    assert_eq!(choose.len(), 2);
    let own = order["inputs"]["choose"].as_str().unwrap();
    assert!(
        Path::new(own).ends_with(choose[0]["output"].as_str().unwrap()),
        "{order}"
    );
    assert_eq!(
        fs::read_to_string(own).unwrap(),
        "{\"expectation\": true}\n"
    );
}

/// `extra` also reads `notes`. `choose` answers the question `extra` asked, and the run
/// completes. A `supply` of a new `notes` walks the run again: it reuses the result `choose`
/// passed before `extra` asked, and `extra` and `write` run again on it. `revalidate` checks that
/// result, which the steps after it read, and not `choose`'s later answer, which nothing on the
/// walk read.
#[test]
fn revalidate_checks_the_result_the_walk_took() {
    let s = Scratch::new("optional-routed-recheck");
    let asks = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("asks.schema.json"), asks).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let workflow = OPTIONAL_ROUTED
        .replace("\ninputs: [scope]\n", "\ninputs: [scope, notes]\n")
        .replace(
            "Rowan\n    inputs: [scope, choose]",
            "Rowan\n    inputs: [scope, choose, notes]",
        );
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    for (step, output) in [
        ("choose", "{\"expectation\": true}\n"),
        ("extra", r#"{"needs_evidence": ["Which scope?"]}"#),
        ("choose", "{\"expectation\": false}\n"),
        ("extra", "{}"),
        ("write", "{\"expectation\": true}\n"),
    ] {
        assert_eq!(s.next("r")["step"], step);
        s.submit("r", step, output, "1");
    }
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    for step in ["extra", "write"] {
        assert_eq!(s.next("r")["step"], step);
        s.submit("r", step, "{}", "1");
    }
    assert_eq!(s.next("r"), "run `r` is complete");
    let choose = s.results("r", "choose");
    assert_eq!(s.status("r")["walked"]["choose"], 0);

    let revalidated = s.ok("r", "revalidate", &[]);
    let printed: Value = serde_json::from_str(&revalidated).unwrap();
    let checked: Vec<(&Value, &Value)> = printed["revalidate"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (&step["step"], &step["output"]))
        .collect();
    let extra = s.results("r", "extra");
    let write = s.results("r", "write");
    assert_eq!(
        checked,
        [
            (&json!("choose"), &choose[0]["output"]),
            (&json!("extra"), &extra[2]["output"]),
            (&json!("write"), &write[1]["output"]),
        ]
    );
}

/// `TWO_WAYS`, where `scope` also reads `discover` as an optional input, the build may route
/// back twice, and `publish` reads `notes` after the build. The first build asks only `scope`;
/// the second asks both. A `supply` of a new `notes` walks the run again: `scope`'s answers read
/// `discover`, absent now, so the walk reuses the first `scope`, `discover`, and build results.
/// The reused first question routes back to `scope`, which reads that question, not the second,
/// and under its own name the `scope` result the first build read, not a later answer, and its
/// answer returns to the build, not on to `discover`, which only the second build asked.
#[test]
fn a_walk_answers_the_reused_question_and_no_later_one() {
    let s = Scratch::new("route-back-reused");
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let needs =
        r#"{"type":"object","properties":{"scope":{"type":"array"},"discover":{"type":"array"}}}"#;
    let build = format!(r#"{{"type":"object","properties":{{"needs_evidence":{needs}}}}}"#);
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    fs::write(s.work.join("request.txt"), "widgets\n").unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let publish = r#"
  - id: publish
    kind: agent
    agent: Sage
    inputs: [notes]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: publish }
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;
    let workflow = TWO_WAYS
        .replace("\ninputs: [request]\n", "\ninputs: [request, notes]\n")
        .replace(
            "Linden\n    inputs: [request]\n",
            "Linden\n    inputs: [request]\n    optional_inputs: [discover]\n",
        )
        .replace("route_back: 1", "route_back: 2")
        .replace(
            "success: complete\n      failure: build",
            "success: publish\n      failure: build",
        )
        + publish.trim_start_matches('\n');
    let first = r#"{"needs_evidence": {"scope": [{"question": "Which API version?"}]}}"#;
    s.start(
        "r",
        &workflow,
        "100",
        &["request=request.txt", "notes=notes.txt"],
    );
    for (step, output) in [
        ("scope", "{}"),
        ("discover", "{}"),
        ("build", first),
        ("scope", r#"{"answered": 1}"#),
        ("build", BOTH),
        ("scope", r#"{"answered": 2}"#),
        ("discover", r#"{"answered": 2}"#),
    ] {
        assert_eq!(s.next("r")["step"], step);
        s.submit("r", step, output, "1");
    }

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    let order = s.next("r");
    assert_eq!(order["step"], "scope", "{order}");
    let asked = fs::read_to_string(order["inputs"]["build"].as_str().unwrap()).unwrap();
    assert_eq!(asked, first);
    let own = order["inputs"]["scope"].as_str().unwrap();
    let scope = s.results("r", "scope");
    assert!(
        Path::new(own).ends_with(scope[0]["output"].as_str().unwrap()),
        "{order}"
    );
    s.submit("r", "scope", r#"{"answered": 3}"#, "1");
    let order = s.next("r");
    assert_eq!(order["step"], "build", "{order}");
}

/// A step's own repair tasks count only on the inputs of the attempt that failed. `write` fails
/// an attempt that read `extra`; after `supply` of a new `notes` sends the run past `extra`,
/// `write` starts a new count of attempts without `extra`, and its work order carries no task
/// from the attempt that read it. `choose` alone reads `notes`.
#[test]
fn an_attempt_without_an_optional_input_gets_no_task_from_one_with_it() {
    let s = Scratch::new("optional-repair");
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    fs::write(s.work.join("written.json"), "{\"written\": 1}\n").unwrap();
    let workflow = OPTIONAL
        .replace("\ninputs: [scope]\n", "\ninputs: [scope, notes]\n")
        .replace(
            "Linden\n    inputs: [scope]",
            "Linden\n    inputs: [scope, notes]",
        )
        .replace(
            r#"[git, rev-parse, --sq-quote, "{input:extra}"]"#,
            r#"[git, diff, --no-index, --quiet, written.json, "{output}"]"#,
        );
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"expectation\": true}\n", "1");
    assert_eq!(s.next("r")["step"], "extra");
    s.submit("r", "extra", "{}\n", "1");
    assert!(s.next("r")["inputs"].get("extra").is_some());
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.status("r")["repairs"][0]["step"], "write");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    s.submit("r", "choose", "{\"expectation\": false}\n", "1");
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["attempt"].as_u64()),
        (Some("write"), Some(1))
    );
    assert_eq!(order["inputs"].get("extra"), None);
    assert_eq!(
        order["repairs"],
        json!([]),
        "the task was for the attempt that read `extra`"
    );
}

/// `choose` holds the run with the block in its checked output. `record` reads `notes`, which
/// `choose` doesn't read.
const HELD: &str = r#"
name: held
inputs: [scope, notes]
required_checks: [scenarios]
start: choose
steps:
  - id: choose
    kind: agent
    agent: Linden
    inputs: [scope]
    output_schema: held.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions:
      success: record
      failure: choose
      branches:
        - when: /held
          to: blocked
          hold: /block
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: record
    kind: command
    command: [git, hash-object, "{input:notes}"]
    inputs: [notes]
    output_schema: held.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

const HELD_SCHEMA: &str =
    r#"{"type":"object","properties":{"held":{"type":"boolean"},"block":{"type":"object"}}}"#;

/// A branch to `blocked` that names its output's block shows the whole block: its cause, the items
/// that need a decision, the input whose new version resumes the run, and what clears it, also when
/// `supply` walks the run again and reuses the holding result. A block that names no input
/// resumes on a corrected input.
#[test]
fn a_held_branch_shows_the_checked_block() {
    let s = Scratch::new("held");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    let block = json!({
        "cause": "The request names no outcome.",
        "items": [{ "id": "outcome", "needs": "an outcome" }],
        "input": "scope",
        "clears": "One `Outcome:` line in the scope.",
    });
    s.next("r");
    s.submit(
        "r",
        "choose",
        &json!({ "held": true, "block": block }).to_string(),
        "1",
    );
    let expected = json!({
        "step": "choose",
        "cause": "failure-transition",
        "resume_when": "a new `scope` input",
        "role": null,
        "decision": null,
        "hold": block,
    });
    assert_eq!(s.next("r")["blocked"], expected);

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    assert_eq!(s.next("r")["blocked"], expected);
    assert_eq!(s.results("r", "choose").len(), 1);

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    let unnamed = json!({
        "cause": "The package can't run offline.",
        "clears": "A package that runs offline.",
    });
    let output = json!({ "held": true, "block": unnamed }).to_string();
    s.submit("r", "choose", &output, "1");
    let blocked = &s.next("r")["blocked"];
    assert_eq!(
        (&blocked["resume_when"], &blocked["hold"]),
        (&json!("a corrected input"), &unnamed)
    );
}

/// A branch that holds the run with a block its checked output lacks, or with a block that has no
/// `clears`, blocks the run on a corrected output and says what is wrong with the block.
#[test]
fn a_held_branch_without_its_block_asks_for_a_corrected_output() {
    let s = Scratch::new("held-missing");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    s.submit("r", "choose", "{\"held\": true}\n", "1");
    let blocked = s.next("r")["blocked"].clone();
    let missing = "a corrected output: the checked output has no block at `/block`";
    assert_eq!(
        (&blocked["resume_when"], &blocked["hold"]),
        (&json!(missing), &Value::Null)
    );

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    let output = json!({ "held": true, "block": { "cause": "No outcome." } }).to_string();
    s.submit("r", "choose", &output, "1");
    let malformed =
        "a corrected output: the block at `/block` is malformed: missing field `clears`";
    assert_eq!(s.next("r")["blocked"]["resume_when"], malformed);
}

/// A block resumes the run only through a workflow input that the holding step reads. A block
/// that names `notes`, which `choose` doesn't read, asks for a corrected output, because a new
/// `notes` would reuse the same result and block again. A block that names `scope` holds the run
/// until a new `scope` runs `choose` again.
#[test]
fn a_held_branch_resumes_only_on_an_input_its_step_reads() {
    let s = Scratch::new("held-unread");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    let held = |input: &str| {
        let block = json!({ "cause": "No outcome.", "input": input, "clears": "An outcome." });
        json!({ "held": true, "block": block }).to_string()
    };
    s.next("r");
    s.submit("r", "choose", &held("notes"), "1");
    let blocked = s.next("r")["blocked"].clone();
    let unread = "a corrected output: the block at `/block` names input `notes`, which isn't a \
                  workflow input that step `choose` reads, so a new version of it can't resume \
                  the run";
    assert_eq!(
        (&blocked["resume_when"], &blocked["hold"]),
        (&json!(unread), &Value::Null)
    );

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    s.submit("r", "choose", &held("scope"), "1");
    assert_eq!(s.next("r")["blocked"]["resume_when"], "a new `scope` input");

    fs::write(s.work.join("scope.txt"), "sprockets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "choose");
    s.submit("r", "choose", "{\"held\": false}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert_eq!(s.results("r", "choose").len(), 3);
}

/// A `hold` pointer names a property whose name holds `/` or `~` with the JSON Pointer escapes
/// `~1` and `~0`, decoded in that order: `runner validate` finds `review/block` through
/// `/review~1block` and `notes~1draft` through `/notes~01draft`, and the run holds with the block
/// the pointer names.
#[test]
fn a_hold_pointer_decodes_escaped_property_names() {
    let s = Scratch::new("held-escaped");
    let schema = json!({
        "type": "object",
        "properties": {
            "held": { "type": "boolean" },
            "review/block": { "type": "object" },
            "notes~1draft": { "type": "object" },
        },
    });
    fs::write(s.work.join("held.schema.json"), schema.to_string()).unwrap();
    for pointer in ["/review~1block", "/notes~01draft"] {
        let workflow = HELD.replace("hold: /block", &format!("hold: {pointer}"));
        fs::write(s.work.join("escaped.yaml"), workflow).unwrap();
        let out = s.runner(&["validate", "--workflow", "escaped.yaml"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{pointer}: {stderr}");
    }

    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let workflow = HELD.replace("hold: /block", "hold: /review~1block");
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    let block = json!({ "cause": "No outcome.", "input": "scope", "clears": "An outcome." });
    let output = json!({ "held": true, "review/block": block }).to_string();
    s.submit("r", "choose", &output, "1");
    let blocked = s.next("r")["blocked"].clone();
    assert_eq!(
        (&blocked["resume_when"], &blocked["hold"]),
        (&json!("a new `scope` input"), &block)
    );
}

/// `hold` repeats the block exactly as the checked output wrote it: an `input` written as null
/// stays null, and an `input` left out stays absent. Neither names an input, so each run resumes
/// on a corrected input.
#[test]
fn a_held_branch_repeats_a_null_input_as_written() {
    let s = Scratch::new("held-null");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let absent = json!({ "cause": "No outcome.", "clears": "An outcome." });
    let null = json!({ "cause": "No outcome.", "input": null, "clears": "An outcome." });
    for (run, block) in [("absent", &absent), ("null", &null)] {
        s.start(run, HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
        s.next(run);
        let output = json!({ "held": true, "block": block }).to_string();
        s.submit(run, "choose", &output, "1");
        let blocked = s.next(run)["blocked"].clone();
        let expected = (&json!("a corrected input"), block);
        assert_eq!(
            (&blocked["resume_when"], &blocked["hold"]),
            expected,
            "{run}"
        );
    }
}

/// `hold` keeps the block's numbers as the checked output wrote them, beyond what a 64-bit integer
/// or a double holds, when `next` prints it, in the record, and when the record is read again.
/// A block written over several lines prints on one line.
#[test]
fn a_held_branch_keeps_the_numbers_of_its_block_as_written() {
    let s = Scratch::new("held-digits");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    let fields = [
        r#""cause": "No outcome.""#,
        r#""count": 123456789012345678901"#,
        r#""ratio": 0.12345678901234567891"#,
        r#""clears": "An outcome.""#,
    ];
    let written = format!(
        "{{\n  \"held\": true,\n  \"block\": {{\n    {}\n  }}\n}}\n",
        fields.join(",\n    ")
    );
    s.submit("r", "choose", &written, "1");
    let block = format!("{{{}}}", fields.join(",").replace("\": ", "\":"));
    for walk in ["first", "again"] {
        let line = s.ok("r", "next", &[]);
        assert_eq!(line.lines().count(), 1, "{walk}: {line}");
        let ends = format!(r#""hold":{block}}}}}"#);
        assert!(line.trim_end().ends_with(&ends), "{walk}: {line}");
    }
    let status = s.ok("r", "status", &[]);
    assert!(status.contains(&format!(r#""hold": {block}"#)), "{status}");
}

/// Each `supply` of a new `notes`, which `choose` doesn't read, walks the run again and reuses
/// the hold once more: a walk that ended on a reused hold doesn't make the next walk dispatch the
/// start step again, charge it, or use up its attempts.
#[test]
fn a_reused_hold_is_reused_again_on_each_later_walk() {
    let s = Scratch::new("held-again");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "0\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    let block = json!({ "cause": "No outcome.", "input": "scope", "clears": "An outcome." });
    let output = json!({ "held": true, "block": block }).to_string();
    s.submit("r", "choose", &output, "1");
    let blocked = s.next("r")["blocked"].clone();
    assert_eq!(blocked["hold"], block);
    let budget = s.status("r")["budget"].clone();
    for walk in 1..=3 {
        fs::write(s.work.join("notes.txt"), format!("{walk}\n")).unwrap();
        s.ok("r", "supply", &["--input", "notes=notes.txt"]);
        assert_eq!(s.next("r")["blocked"], blocked, "walk {walk}");
        let status = s.status("r");
        let after = (&status["budget"], &status["pending"]);
        assert_eq!(after, (&budget, &Value::Null), "walk {walk}");
        assert_eq!(s.results("r", "choose").len(), 1, "walk {walk}");
    }
}

/// An output that passes its check but isn't JSON can't take a branch: one that starts with a
/// byte-order mark, holds a second value, holds a number past the range of a double, or holds a
/// lone surrogate blocks the run on a corrected output, and never takes `success` to `record`.
#[test]
fn a_checked_output_that_isnt_json_blocks_a_step_with_branches() {
    let s = Scratch::new("held-unread-json");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let block = r#""block":{"cause":"No outcome.","input":"scope","clears":"An outcome."}"#;
    let held = format!("{{\"held\":true,{block}}}");
    let outputs = [
        ("bom", format!("\u{feff}{held}")),
        ("second", format!("{held}\n{held}\n")),
        ("range", format!("{{\"held\":true,\"n\":1e400,{block}}}")),
        ("surrogate", held.replace("No outcome.", r"\ud800")),
    ];
    let unread = "a corrected output: the checked output isn't JSON: ";
    let (mut seen, mut printed) = (Vec::new(), Vec::new());
    for (run, output) in &outputs {
        s.start(run, HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
        s.next(run);
        s.submit(run, "choose", output, "1");
        let next = s.next(run);
        let blocked = &next["blocked"];
        let when = blocked["resume_when"].as_str().unwrap_or_default();
        let recorded = s.results(run, "record").len();
        seen.push((
            *run,
            blocked["step"].clone(),
            when.starts_with(unread),
            recorded,
        ));
        printed.push(next);
    }
    let expected: Vec<_> = outputs
        .iter()
        .map(|(run, _)| (*run, json!("choose"), true, 0))
        .collect();
    assert_eq!(seen, expected, "{printed:#?}");
    assert!(
        printed.iter().all(|next| next["blocked"]["hold"].is_null()),
        "{printed:#?}"
    );
}

/// `choose` reads the output of the command step `note` as well as `scope`, and its branch holds
/// the run with the block in its checked output.
const HELD_AFTER_A_STEP: &str = r#"
name: held-after-a-step
inputs: [scope, notes]
required_checks: [scenarios]
start: note
steps:
  - id: note
    kind: command
    command: [git, hash-object, "{input:notes}"]
    inputs: [notes]
    output_schema: held.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: choose, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: choose
    kind: agent
    agent: Linden
    inputs: [scope, note]
    output_schema: held.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions:
      success: complete
      failure: choose
      branches:
        - when: /held
          to: blocked
          hold: /block
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// A block resumes the run only through a workflow input. A block that names `note`, a step whose
/// output `choose` reads, asks for a corrected output, because `supply` takes no step output.
#[test]
fn a_held_branch_resumes_only_on_a_workflow_input_not_a_step() {
    let s = Scratch::new("held-step");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start(
        "r",
        HELD_AFTER_A_STEP,
        "9",
        &["scope=scope.txt", "notes=notes.txt"],
    );
    assert_eq!(s.next("r")["step"], "choose");
    let block = json!({ "cause": "No outcome.", "input": "note", "clears": "An outcome." });
    let output = json!({ "held": true, "block": block }).to_string();
    s.submit("r", "choose", &output, "1");
    let blocked = s.next("r")["blocked"].clone();
    let unread = "a corrected output: the block at `/block` names input `note`, which isn't a \
                  workflow input that step `choose` reads, so a new version of it can't resume \
                  the run";
    assert_eq!(
        (&blocked["resume_when"], &blocked["hold"]),
        (&json!(unread), &Value::Null)
    );
}

/// An output that fails its check takes the failure transition and never holds the run, even
/// when it chooses a branch that holds with a well-formed block.
#[test]
fn a_failed_check_never_holds_the_run() {
    let s = Scratch::new("held-failed");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let checked = "validation: [git, diff, --no-index, --quiet, expected.json, \"{output}\"]";
    let workflow = HELD
        .replacen("validation: [git, hash-object, \"{output}\"]", checked, 1)
        .replace("failure: choose", "failure: blocked");
    s.start("r", &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    let block = json!({ "cause": "No outcome.", "input": "scope", "clears": "An outcome." });
    let output = json!({ "held": true, "block": block }).to_string();
    s.submit("r", "choose", &output, "1");
    let blocked = s.next("r")["blocked"].clone();
    assert_eq!(
        (&blocked["step"], &blocked["cause"], &blocked["hold"]),
        (&json!("choose"), &json!("failure-transition"), &Value::Null),
        "{blocked:#}"
    );
    assert_eq!(s.results("r", "choose")[0]["passed"], false);
}

/// `hold` keeps the strings of its block as the checked output wrote them: the whitespace inside
/// a string that holds an escaped quote stays.
#[test]
fn a_held_branch_keeps_the_strings_of_its_block_as_written() {
    let s = Scratch::new("held-quoted");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.next("r");
    let block = json!({
        "cause": "The request says \"no outcome\" twice, and \\ once.",
        "clears": "An \"Outcome:\" line in the scope.",
    });
    let output = json!({ "held": true, "block": block }).to_string();
    s.submit("r", "choose", &output, "1");
    assert_eq!(s.next("r")["blocked"]["hold"], block);
}

/// A hold path reads only objects: JSON Schema applies `properties` to an object alone, so a
/// pointer token into an array reads an item that no `properties` describes. `start` refuses a
/// hold whose way to its block passes through a schema that allows an array, and creates no run.
#[test]
fn start_refuses_a_hold_pointer_through_an_array() {
    let s = Scratch::new("held-array");
    let schema = json!({
        "type": "object",
        "properties": {
            "held": { "type": "boolean" },
            "blocks": { "type": "array", "properties": { "0": { "type": "object" } } },
        },
    });
    fs::write(s.work.join("held.schema.json"), schema.to_string()).unwrap();
    let workflow = HELD.replace("hold: /block", "hold: /blocks/0");
    fs::write(s.work.join("indexed.yaml"), workflow).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "indexed.yaml",
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "step `choose`: branch hold `/blocks/0` passes through \
             `held.schema.json#/properties/blocks`, which allows an array"
        ),
        "{stderr}"
    );
    assert!(!s.state.join("runs/r").exists());
}

/// A check can pass an output that writes an array where its schema names an object. A `hold`
/// pointer then reads an array's item by its index as JSON Pointer does: `/blocks/0` reads the
/// first item, and `/blocks/00`, an index with a leading zero, reads nothing, so the run blocks
/// on a corrected output.
#[test]
fn a_hold_pointer_reads_an_array_item_only_by_its_plain_index() {
    let s = Scratch::new("held-index");
    let schema = json!({
        "type": "object",
        "properties": {
            "held": { "type": "boolean" },
            "blocks": {
                "type": "object",
                "properties": { "0": { "type": "object" }, "00": { "type": "object" } },
            },
        },
    });
    fs::write(s.work.join("held.schema.json"), schema.to_string()).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let block = json!({ "cause": "No outcome.", "input": "scope", "clears": "An outcome." });
    let output = json!({ "held": true, "blocks": [block] }).to_string();
    let mut seen = Vec::new();
    for (run, pointer) in [("plain", "/blocks/0"), ("leading", "/blocks/00")] {
        let workflow = HELD.replace("hold: /block", &format!("hold: {pointer}"));
        s.start(run, &workflow, "9", &["scope=scope.txt", "notes=notes.txt"]);
        s.next(run);
        s.submit(run, "choose", &output, "1");
        let blocked = s.next(run)["blocked"].clone();
        seen.push((blocked["resume_when"].clone(), blocked["hold"].clone()));
    }
    let missing = "a corrected output: the checked output has no block at `/blocks/00`";
    let expected = vec![
        (json!("a new `scope` input"), block),
        (json!(missing), Value::Null),
    ];
    assert_eq!(seen, expected);
}

/// `check` sends a failure to `advise`, which reads only `scope`, and then checks again.
const ADVISED: &str = r#"
name: advised
inputs: [scope, notes]
required_checks: [scenarios]
start: build
steps:
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: check, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: check
    kind: agent
    agent: Ellis
    inputs: [build, notes]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: advise }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: advise
    kind: agent
    agent: Hazel
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: check, failure: advise }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// A failure from a step that ran asks its target for new work, also when the target hasn't run
/// on the current walk and passed on the same inputs on an earlier one: after a new `notes`, a
/// failed `check` sends a work order to `advise` instead of reusing its earlier advice.
#[test]
fn a_failure_asks_its_target_for_new_work_on_a_later_walk() {
    let s = Scratch::new("advised");
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start("r", ADVISED, "20", &["scope=scope.txt", "notes=notes.txt"]);
    let (passing, failing) = ("{\"scenarios\": 1}\n", "{\"scenarios\": 0}\n");
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", "{}\n", "1");
    assert_eq!(s.next("r")["step"], "check");
    s.submit("r", "check", failing, "1");
    assert_eq!(s.next("r")["step"], "advise");
    s.submit("r", "advise", "{}\n", "1");
    assert_eq!(s.next("r")["step"], "check");
    s.submit("r", "check", passing, "1");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    assert_eq!(s.next("r")["step"], "check");
    s.submit("r", "check", failing, "1");
    assert_eq!(s.next("r")["step"], "advise");
}

/// A prompt template keeps, from each section, the part the run's own workflow routes: the
/// first part when one of the step's branches takes the section's pointer, and the `else` part
/// otherwise, without the marker lines. A section that no `end if` closes, a section opened
/// inside another, a second `else` in one section, an opening, dividing, or closing marker
/// without its closing `-->`, a marker line of none of those forms, or a condition whose branch
/// pointer or input name the workflow syntax doesn't allow stops the dispatch and names the
/// lines; each such case reports on its own.
#[test]
fn a_prompt_keeps_the_sections_its_workflow_routes() {
    let s = Scratch::new("prompt-sections");
    fs::write(s.work.join("held.schema.json"), HELD_SCHEMA).unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    let template = "Scope: {input:scope}\n<!-- if branch /held -->\nHold with a block.\n\
                    <!-- else -->\nRecord no block.\n<!-- end if -->\nDone.\n";
    for workflow in ["held", "optional"] {
        let prompts = s.work.join("factory/prompts").join(workflow);
        fs::create_dir_all(&prompts).unwrap();
        fs::write(prompts.join("choose.md"), template).unwrap();
    }
    s.start("held", HELD, "9", &["scope=scope.txt", "notes=notes.txt"]);
    s.start("optional", OPTIONAL, "9", &["scope=scope.txt"]);
    for (run, kept) in [
        ("held", "Hold with a block."),
        ("optional", "Record no block."),
    ] {
        let order = s.next(run);
        assert_eq!(order["step"], "choose", "{run}");
        let scope = order["inputs"]["scope"].as_str().unwrap();
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        let expected = format!("Scope: {scope}\n{kept}\nDone.\n");
        assert!(prompt.starts_with(&expected), "{run}: {prompt}");
    }

    let prompts = s.work.join("factory/prompts/optional");
    let state = s.state.to_str().unwrap();
    let mut failures = Vec::new();
    for (run, template, error) in [
        (
            "open",
            "Scope.\n<!-- if branch /held -->\nHold.\n",
            "line 2 opens a section that no `<!-- end if -->` closes",
        ),
        (
            "nested",
            "<!-- if branch /held -->\n<!-- if input scope -->\nHold.\n<!-- end if -->\n\
             <!-- end if -->\n",
            "line 2 opens a section inside the one line 1 opens",
        ),
        (
            "twice",
            "<!-- if branch /held -->\nHold.\n<!-- else -->\nRecord.\n<!-- else -->\n\
             Again.\n<!-- end if -->\n",
            "line 5 has a second `<!-- else -->` in the section line 1 opens",
        ),
        (
            "unfinished",
            "Scope.\n<!-- if branch /outcome_needed\nHold.\n",
            "line 2 has `<!-- if branch /outcome_needed`, an opening marker without its closing \
             ` -->`",
        ),
        (
            "unfinished-else",
            "<!-- if input scope -->\nScope.\n<!-- else\nNo scope.\n<!-- end if -->\n",
            "line 3 has `<!-- else`, a dividing marker without its closing ` -->`",
        ),
        (
            "unfinished-end",
            "<!-- if input scope -->\nScope.\n<!-- end if\nDone.\n<!-- if input scope -->\n\
             Again.\n<!-- end if -->\n",
            "line 3 has `<!-- end if`, a closing marker without its closing ` -->`",
        ),
        (
            "misspelled",
            "<!-- if input scope -->\nScope.\n<!-- end -->\nDone.\n",
            "line 3 has `<!-- end -->`, a section marker that is none of \
             `<!-- if CONDITION -->`, `<!-- else -->`, and `<!-- end if -->`",
        ),
        (
            "pointer-typo",
            "Scope.\n<!-- if branch held -->\nHold.\n<!-- else -->\nRecord.\n<!-- end if -->\n",
            "line 2 opens a section on `branch held`, whose `held` isn't a JSON pointer: it \
             doesn't start with `/`",
        ),
        (
            "name-typo",
            "Scope.\n<!-- if input scope extra -->\nRead.\n<!-- else -->\nSkip.\n\
             <!-- end if -->\n",
            "line 2 opens a section on `input scope extra`, whose `scope extra` isn't an input \
             name: lowercase ASCII letters, digits, and hyphens, starting with a letter",
        ),
    ] {
        fs::write(prompts.join("choose.md"), template).unwrap();
        s.start(run, OPTIONAL, "9", &["scope=scope.txt"]);
        let out = s.runner(&["next", "--state", state, "--run", run]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || !stderr.contains(error) {
            failures.push(format!("{run}: {stderr}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A section whose condition is a well-formed branch pointer or input name that the run's own
/// workflow doesn't have keeps its `else` part, as a run pinned to an older definition needs.
#[test]
fn a_prompt_keeps_the_else_part_for_a_condition_its_workflow_lacks() {
    let s = Scratch::new("prompt-lacks");
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    for (run, template) in [
        (
            "pointer-absent",
            "Scope.\n<!-- if branch /not_routed -->\nHold.\n<!-- else -->\nRecord.\n\
             <!-- end if -->\n",
        ),
        (
            "name-absent",
            "Scope.\n<!-- if input unread-input -->\nHold.\n<!-- else -->\nRecord.\n\
             <!-- end if -->\n",
        ),
    ] {
        fs::write(prompts.join("choose.md"), template).unwrap();
        s.start(run, OPTIONAL, "9", &["scope=scope.txt"]);
        let order = s.next(run);
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        assert!(prompt.starts_with("Scope.\nRecord.\n"), "{run}: {prompt}");
    }
}

/// A section that opens with `<!-- if input NAME -->` keeps its first part when the step reads
/// input `NAME` in the run's own workflow, required or optional, and its `else` part otherwise,
/// so a run pinned to a definition whose step doesn't read the input gets neither the input's
/// placeholder nor its instructions. A section whose condition is neither `branch` nor `input`
/// stops the dispatch and names its line.
#[test]
fn a_prompt_keeps_the_sections_for_the_inputs_its_step_reads() {
    let s = Scratch::new("prompt-inputs");
    let prompts = s.work.join("factory/prompts/optional");
    fs::create_dir_all(&prompts).unwrap();
    let template = "<!-- if input scope -->\nScope: {input:scope}\n<!-- end if -->\n\
                    <!-- if input extra -->\nExtra: [{input:extra}]\n<!-- else -->\n\
                    No extra.\n<!-- end if -->\nDone.\n";
    fs::write(prompts.join("write.md"), template).unwrap();
    let pinned = OPTIONAL
        .replace("    optional_inputs: [extra]\n", "")
        .replace("--sq-quote, \"{input:extra}\"", "--sq-quote, \"{output}\"");
    s.start("current", OPTIONAL, "9", &["scope=scope.txt"]);
    s.start("older", &pinned, "9", &["scope=scope.txt"]);
    for (run, kept) in [("current", "Extra: []"), ("older", "No extra.")] {
        s.next(run);
        s.submit(run, "choose", "{\"expectation\": false}\n", "1");
        let order = s.next(run);
        assert_eq!(order["step"], "write", "{run}");
        let scope = order["inputs"]["scope"].as_str().unwrap();
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        let expected = format!("Scope: {scope}\n{kept}\nDone.\n");
        assert!(prompt.starts_with(&expected), "{run}: {prompt}");
    }

    fs::write(
        prompts.join("choose.md"),
        "Scope.\n<!-- if step write -->\nWrite.\n<!-- end if -->\n",
    )
    .unwrap();
    s.start("unknown", OPTIONAL, "9", &["scope=scope.txt"]);
    let state = s.state.to_str().unwrap();
    let out = s.runner(&["next", "--state", state, "--run", "unknown"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    let unknown = "line 2 opens a section on `step write`, which is neither `branch POINTER` nor \
                   `input NAME`";
    assert!(stderr.contains(unknown), "{stderr}");
}

#[test]
fn authorization_increase_keeps_spending() {
    let s = Scratch::new("authorize");
    let reviewed = SAMPLE
        .replace(
            "kind: command\n    command: [git, hash-object, \"{input:write}\"]",
            "kind: agent\n    agent: Ellis",
        )
        .replace("spending: 0", "spending: 5");
    s.start("r", &reviewed, "3", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["reserved"], 3);
    s.submit("r", "write", "{\"scenarios\": 1}\n", "3");
    let block = s.next("r")["blocked"].clone();
    assert_eq!(block["decision"], json!({ "needed": 5, "remaining": 0 }));

    let out = s.ok("r", "authorize", &["--amount", "5"]);
    let budget: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        budget["budget"],
        json!({ "authorized": 8, "spent": 3, "reserved": 0 })
    );
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["reserved"].as_u64()),
        (Some("record"), Some(5))
    );
}

#[test]
fn failed_write_blocks_paid_dispatch() {
    let s = Scratch::new("write");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let record = s.state.join("runs/r/record");
    let versions = record.read_dir().unwrap().count();
    let obstruction = record.join(format!("{}.json", versions + 1));
    fs::create_dir(&obstruction).unwrap();
    let state = s.state.to_str().unwrap();
    let failed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        failed.stdout.is_empty(),
        "dispatched without a durable reservation"
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("cannot write the run record"), "{stderr}");

    fs::remove_dir(&obstruction).unwrap();
    let status = s.status("r");
    assert_eq!(
        (status["budget"]["reserved"].as_u64(), &status["pending"]),
        (Some(0), &Value::Null)
    );
    let order = s.next("r");
    assert_eq!(
        (order["attempt"].as_u64(), order["reserved"].as_u64()),
        (Some(1), Some(3))
    );
}

/// Two command steps, each reading one input.
const TWO_INPUTS: &str = r#"
name: two-inputs
inputs: [first, second]
required_checks: [hashed]
start: one
steps:
  - id: one
    kind: command
    command: [git, hash-object, "{input:first}"]
    inputs: [first]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: two, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: two
    kind: command
    command: [git, hash-object, "{input:second}"]
    inputs: [second]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [hashed]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// Only files are versions of the record, so a stray directory with a version's name
/// doesn't stop the run from being read or advanced.
#[test]
fn stray_directory_is_not_a_record_version() {
    let s = Scratch::new("stray");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    fs::create_dir(s.state.join("runs/r/record/99.json")).unwrap();
    assert_eq!(s.status("r")["run"], "r");
    assert_eq!(s.next("r")["step"], "write");
}

/// A symbolic link at the next version's name blocks the write for good, so the command says
/// it cannot write the record instead of asking for a retry that fails the same way.
#[cfg(unix)]
#[test]
fn symbolic_link_at_the_next_record_version_is_a_write_error() {
    let s = Scratch::new("version-link");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let record = s.state.join("runs/r/record");
    let latest = fs::read_dir(&record).unwrap().count();
    let blocked = record.join(format!("{}.json", latest + 1));
    std::os::unix::fs::symlink(record.join("1.json"), &blocked).unwrap();
    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();

    let state = s.state.to_str().unwrap();
    let out = s.runner(&[
        "supply",
        "--state",
        state,
        "--run",
        "r",
        "--input",
        "scope=scope.txt",
    ]);

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("cannot write the run record"), "{stderr}");
}

/// A `supply` whose file matches the latest input version keeps no new version of the input,
/// and editing the workflow file after `start` doesn't change the run.
#[test]
fn unchanged_supply_and_later_workflow_edit_leave_the_run_alone() {
    let s = Scratch::new("unchanged");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let kept = || {
        let dir = s.state.join("runs/r/inputs/scope");
        fs::read_dir(dir).unwrap().count()
    };
    let before = s.status("r");

    let same = s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(same.trim(), "input `scope` is unchanged");
    let after = s.status("r");
    assert_eq!((kept(), &after["inputs"]), (1, &before["inputs"]));
    assert_eq!(after["current"], before["current"]);

    let edited = SAMPLE.replace("start: write", "start: record");
    fs::write(s.work.join("r.yaml"), edited).unwrap();
    assert_eq!(s.status("r")["workflow"], SAMPLE);
    assert_eq!(s.next("r")["step"], "write");
}

#[test]
fn reuse_checks_inputs() {
    let s = Scratch::new("reuse");
    fs::write(s.work.join("first.txt"), "one\n").unwrap();
    fs::write(s.work.join("second.txt"), "two\n").unwrap();
    s.start(
        "r",
        TWO_INPUTS,
        "9",
        &["first=first.txt", "second=second.txt"],
    );
    assert_eq!(s.next("r"), "run `r` is complete");

    let same = s.ok("r", "supply", &["--input", "first=first.txt"]);
    assert_eq!(same.trim(), "input `first` is unchanged");
    fs::write(s.work.join("second.txt"), "changed\n").unwrap();
    s.ok("r", "supply", &["--input", "second=second.txt"]);
    assert_eq!(s.next("r"), "run `r` is complete");

    assert_eq!(s.results("r", "one").len(), 1);
    let two = s.results("r", "two");
    assert_eq!(two.len(), 2);
    assert_eq!(two[1]["inputs"]["second"], "runs/r/inputs/second/2");
    let status = s.status("r");
    let reused: Vec<(&str, bool)> = status["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .skip(2)
        .map(|t| (t["from"].as_str().unwrap(), t["reused"].as_bool().unwrap()))
        .collect();
    assert_eq!(reused, [("one", true), ("two", false)]);
    assert_eq!(status["budget"]["spent"], 3);
}

/// A failed check that leads back to an earlier step sends the repair to that step's agent as a
/// new attempt instead of reusing the step's earlier pass.
#[test]
fn failure_routed_back_dispatches_the_earlier_step() {
    let s = Scratch::new("routed-back");
    let routed = SAMPLE
        .replace(
            r#"[git, hash-object, "{input:write}"]"#,
            "[git, hash-object, absent.txt]",
        )
        .replace(
            "transitions: { success: complete, failure: blocked }",
            "transitions: { success: complete, failure: write }",
        );
    s.start("r", &routed, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n", "1");

    let order = s.next("r");
    assert_eq!(
        (&order["step"], &order["agent"], &order["attempt"]),
        (&json!("write"), &json!("Sage"), &json!(2)),
        "{order}"
    );
    let status = s.status("r");
    let repair = &status["repairs"][0];
    assert_eq!(
        (&repair["step"], &repair["role"], &repair["expected"]),
        (
            &json!("record"),
            &json!("Sage"),
            &json!("`git hash-object absent.txt` exits with status 0")
        )
    );
    let reused = status["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["reused"] == true);
    assert!(!reused, "{}", status["transitions"]);
}
/// Sage writes, a command stamps the scope, and Ellis reviews. A failed review, and a passing
/// review that finds a wrong expectation, both send the run back to the stamp.
const REWORK: &str = r#"
name: rework
inputs: [scope]
required_checks: [review]
start: write
steps:
  - id: write
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: stamp, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: stamp
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: review, failure: blocked }
    limits: { attempts: 3, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: review
    kind: agent
    agent: Ellis
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [review]
    transitions:
      success: complete
      failure: stamp
      branches:
        - when: /expectation
          to: stamp
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// A command step that a failure or a branch routes back to runs again instead of reusing its
/// earlier pass.
#[test]
fn routed_back_command_step_runs_again() {
    let s = Scratch::new("routed-command");
    fs::write(s.work.join("expected.json"), "{\"expectation\": true}\n").unwrap();
    s.start("r", REWORK, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{}\n", "1");
    assert_eq!(s.next("r")["attempt"], 1);
    // The review fails, and its failure transition leads to `stamp`.
    s.submit("r", "review", "{\"expectation\": false}\n", "1");
    let order = s.next("r");
    assert_eq!(
        (&order["step"], &order["attempt"]),
        (&json!("review"), &json!(2))
    );
    // The review passes, and its branch leads to `stamp`.
    s.submit("r", "review", "{\"expectation\": true}\n", "1");
    let order = s.next("r");
    assert_eq!(
        (&order["step"], &order["attempt"]),
        (&json!("review"), &json!(3))
    );

    let attempts: Vec<Value> = s
        .results("r", "stamp")
        .iter()
        .map(|r| r["attempt"].clone())
        .collect();
    assert_eq!(attempts, [json!(1), json!(2), json!(3)]);
    let status = s.status("r");
    let reused = status["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["reused"] == true);
    assert!(!reused, "{}", status["transitions"]);
}

#[test]
fn changed_input_keeps_cited_outputs() {
    let s = Scratch::new("cited");
    let any_output = SAMPLE.replace(
        r#"[git, diff, --no-index, --quiet, expected.json, "{output}"]"#,
        r#"[git, hash-object, "{output}"]"#,
    );
    s.start("r", &any_output, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "first\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["attempt"], 1);
    s.submit("r", "write", "second\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    let records = s.results("r", "record");
    assert_eq!(
        records.len(),
        2,
        "the dependent step was reused with a stale input"
    );
    let writes = s.results("r", "write");
    let cited: Vec<&str> = writes
        .iter()
        .map(|r| r["output"].as_str().unwrap())
        .collect();
    assert_eq!(writes[1]["attempt"], 1);
    assert_ne!(cited[0], cited[1], "a new result replaced a cited output");
    assert_eq!(
        fs::read_to_string(s.state.join(cited[0])).unwrap(),
        "first\n"
    );
    assert_eq!(records[1]["inputs"]["write"], cited[1]);
}

/// A check whose failure sends the run back to the step that built the checked output.
const REPAIR_LOOP: &str = r#"
name: repair-loop
inputs: [scope]
required_checks: [scenarios]
start: build
steps:
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: check, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: check
    kind: agent
    agent: Ellis
    inputs: [build]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn failed_check_sends_the_repair_to_the_builder() {
    let s = Scratch::new("repair-loop");
    s.start("r", REPAIR_LOOP, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", "{\"expectation\": false}\n", "1");
    let first = s.next("r");
    assert_eq!(first["step"], "check");
    s.submit("r", "check", "{\"scenarios\": 0}\n", "1");

    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("build"), Some("Rowan")),
        "the check ran again on the output it rejected"
    );
    assert_eq!(order["attempt"], 2);
    let repairs = s.status("r")["repairs"].clone();
    assert_eq!(repairs[0]["role"], "Rowan");
    assert_eq!(
        order["repairs"].as_array().map(Vec::len),
        Some(1),
        "the builder's work order lacks the check's repair task"
    );
    let given = &order["repairs"][0];
    assert_eq!(
        (&given["step"], &given["role"]),
        (&json!("check"), &json!("Rowan"))
    );
    assert_eq!(given["expected"], repairs[0]["expected"]);
    assert_eq!(given["actual"], repairs[0]["actual"]);
    assert!(
        !given["actual"].as_str().unwrap().is_empty(),
        "the task says nothing about what happened"
    );

    s.submit("r", "build", "{\"expectation\": true}\n", "1");
    let second = s.next("r");
    assert_eq!(second["step"], "check");
    assert_ne!(
        second["inputs"]["build"], first["inputs"]["build"],
        "the check did not read the rebuilt output"
    );
    s.submit("r", "check", "{\"scenarios\": 1}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
}

/// Acceptance failures go to Ellis for triage, which routes a wrong expectation to Sage.
const TRIAGE: &str = r#"
name: triage
inputs: [scope]
required_checks: [acceptance]
start: acceptance
steps:
  - id: acceptance
    kind: command
    command: [git, hash-object, absent.txt]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [acceptance]
    transitions: { success: complete, failure: triage }
    limits: { attempts: 2, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: triage
    kind: agent
    agent: Ellis
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: repair
      failure: blocked
      branches:
        - when: /expectation
          to: scenario-review
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: scenario-review
    kind: agent
    agent: Sage
    inputs: [triage]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: acceptance, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: repair
    kind: agent
    agent: Rowan
    inputs: [triage]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: acceptance, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn test_expectation_failure_goes_to_scenario_review() {
    let s = Scratch::new("expectation");
    s.start("r", TRIAGE, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["agent"], "Ellis");
    s.submit("r", "triage", r#"{"expectation": true}"#, "1");
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("scenario-review"), Some("Sage"))
    );
    let status = s.status("r");
    let roles: Vec<&str> = status["repairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["Ellis"]);
}

/// A command step that stops its own runner the first time it runs, as a crash would. Each run
/// of the command appends a line to `runs.log`.
#[cfg(unix)]
const CRASH: &str = r#"
name: crash
inputs: [scope]
required_checks: [scenarios]
start: record
steps:
  - id: record
    kind: command
    command: [sh, -c, 'echo run >> runs.log; test -e crashed || { touch crashed; kill -9 $PPID; exit 0; }; cat "$0"', "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 2, minutes: 1, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// Checks whether the interrupted command took effect: prints the scope and exits with the
/// status written in `verdict`.
#[cfg(unix)]
const VERIFY: &str =
    r#"{ mode: verify, command: [sh, -c, 'cat "$0"; exit $(cat verdict)', "{input:scope}"] }"#;

/// Starts a run of `CRASH` with `after_interruption` set to `after`, stops its runner during the
/// command step, and returns the run's directories and what the next `next` printed.
#[cfg(unix)]
fn interrupted(test: &str, after: &str, verdict: &str) -> (Scratch, Value) {
    interrupted_in(
        Scratch::new(&format!("interrupted-{test}")),
        test,
        after,
        verdict,
    )
}

/// What `interrupted` does, in the scratch folder `s`.
#[cfg(unix)]
fn interrupted_in(s: Scratch, test: &str, after: &str, verdict: &str) -> (Scratch, Value) {
    use std::os::unix::process::ExitStatusExt;

    fs::write(s.work.join("verdict"), verdict).unwrap();
    s.start(
        "r",
        &CRASH.replace("{ mode: rerun }", after),
        "9",
        &["scope=scope.txt"],
    );
    let state = s.state.to_str().unwrap();
    let crashed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(crashed.status.signal(), Some(9), "{test}");
    let status = s.status("r");
    assert_eq!(
        (&status["pending"]["step"], &status["budget"]["reserved"]),
        (&json!("record"), &json!(1)),
        "{test}"
    );
    let next = s.next("r");
    (s, next)
}

#[cfg(unix)]
#[test]
fn interrupted_command_step_follows_its_mode() {
    let runs = |s: &Scratch| fs::read_to_string(s.work.join("runs.log")).unwrap();

    // `rerun`, and a verification that finds the action didn't take effect, charge the
    // interrupted attempt's reservation and run the command again as attempt 2.
    for (test, after) in [("rerun", "{ mode: rerun }"), ("not-applied", VERIFY)] {
        let (s, next) = interrupted(test, after, "1");
        assert_eq!(next, "run `r` is complete", "{test}");
        let attempts: Vec<(Value, Value)> = s
            .results("r", "record")
            .iter()
            .map(|r| (r["attempt"].clone(), r["passed"].clone()))
            .collect();
        assert_eq!(
            attempts,
            [(json!(1), json!(false)), (json!(2), json!(true))],
            "{test}"
        );
        assert_eq!(s.status("r")["budget"]["spent"], 2, "{test}");
        assert_eq!(runs(&s), "run\nrun\n", "{test}");
    }

    // A verification that finds the action took effect supplies the step's output, which is
    // checked like any other, and the command doesn't run again.
    let (s, next) = interrupted("applied", VERIFY, "0");
    assert_eq!(next, "run `r` is complete");
    let results = s.results("r", "record");
    assert_eq!((results.len(), &results[0]["passed"]), (1, &json!(true)));
    let output = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
    assert_eq!(output, "widgets\n");
    assert_eq!(s.status("r")["budget"]["spent"], 1);
    assert_eq!(runs(&s), "run\n");

    // Any other verification status leaves the outcome unknown, so the step blocks for
    // diagnosis instead of running again.
    let (s, next) = interrupted("unknown", VERIFY, "3");
    let block = &next["blocked"];
    assert_eq!(
        (&block["cause"], &block["role"], &block["decision"]),
        (&json!("unknown-outcome"), &json!("Noor"), &Value::Null)
    );
    let status = s.status("r");
    assert_eq!(
        (&status["pending"], &status["budget"]["spent"]),
        (&Value::Null, &json!(1))
    );
    assert_eq!(s.results("r", "record"), Vec::<Value>::new());
    assert_eq!(runs(&s), "run\n");
}

/// `supply` of a changed input lifts an `unknown-outcome` block, as the guide says, and the step
/// then runs again on the changed input; an unchanged file doesn't lift it.
#[cfg(unix)]
#[test]
fn changed_input_continues_an_unknown_outcome() {
    let (s, next) = interrupted("unknown-supply", VERIFY, "3");
    assert_eq!(next["blocked"]["cause"], "unknown-outcome");

    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.status("r")["blocked"]["cause"], "unknown-outcome");

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.status("r")["blocked"], Value::Null);
    assert_eq!(s.next("r"), "run `r` is complete");
    let runs = fs::read_to_string(s.work.join("runs.log")).unwrap();
    assert_eq!(runs, "run\nrun\n");
}

/// `supply` while a stopped command step is pending names `next`, which settles that step.
#[cfg(unix)]
#[test]
fn supply_names_next_for_an_interrupted_command() {
    use std::os::unix::process::ExitStatusExt;

    let s = Scratch::new("supply-interrupted");
    s.start("r", CRASH, "9", &["scope=scope.txt"]);
    let state = s.state.to_str().unwrap();
    let crashed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(crashed.status.signal(), Some(9));
    let supply = s.runner(&[
        "supply",
        "--state",
        state,
        "--run",
        "r",
        "--input",
        "scope=scope.txt",
    ]);
    assert_eq!(supply.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&supply.stderr);
    assert!(
        stderr.contains("step `record` is awaiting its result; run `next` to settle it"),
        "{stderr}"
    );
}
/// A command step that copies its input. `TICK` in its command or validation makes that program
/// start a background process that appends a line to `ticks` five times a second and ends after 750.
#[cfg(unix)]
const SLOW: &str = r#"
name: slow
inputs: [scope]
required_checks: [scenarios]
start: record
steps:
  - id: record
    kind: command
    command: [sh, -c, 'cat "$0"; COMMAND', "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [sh, -c, 'VALIDATION']
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 1, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[cfg(unix)]
const TICK: &str =
    "(i=0; while [ $i -lt 750 ]; do echo tick >> ticks; i=$((i+1)); sleep 0.2; done) & wait";

/// A started `next`. Dropping it waits for the command, which stops its step's process group at
/// the time limit. Killing it instead would leave that group running.
#[cfg(unix)]
struct Reaped(std::process::Child);

#[cfg(unix)]
impl Reaped {
    /// Starts `next` for run `r` without waiting, with the scratch folder's short minute.
    fn next(s: &Scratch) -> Self {
        let next = Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(["next", "--state", s.state.to_str().unwrap(), "--run", "r"])
            .env_remove(MINUTE)
            .envs(s.minute())
            .current_dir(&s.work)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Self(next)
    }
}

#[cfg(unix)]
impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
#[test]
fn step_stops_at_time_limit() {
    use std::{thread, time::Duration};

    let ticks = |s: &Scratch| {
        let ticks = fs::read_to_string(s.work.join("ticks")).unwrap();
        ticks.lines().count()
    };
    // An interrupted step's verification command that runs past the limit leaves the outcome
    // unknown.
    let verify = VERIFY.replace("exit $(cat verdict)", TICK);
    let verifying = thread::spawn(move || {
        let s = Scratch::new("interrupted-slow-verify");
        s.shorten();
        interrupted_in(s, "slow-verify", &verify, "0")
    });
    let runs = [
        ("COMMAND", "VALIDATION", ""),
        ("VALIDATION", "COMMAND", "widgets\n"),
    ]
    .map(|(slow, quick, output)| {
        let s = Scratch::new(&format!("time-limit-{slow}"));
        s.shorten();
        let workflow = SLOW.replace(slow, TICK).replace(quick, "true");
        s.start("r", &workflow, "9", &["scope=scope.txt"]);
        // The command comes first, so it ends before its scratch folder goes.
        (Reaped::next(&s), s, output, slow)
    });
    let (verified, next) = verifying.join().unwrap();
    assert_eq!(next["blocked"]["cause"], "unknown-outcome");
    let verify_ticks = ticks(&verified);
    assert!((15..100).contains(&verify_ticks), "{verify_ticks} ticks");
    for (mut next, s, output, slow) in runs {
        assert!(next.0.wait().unwrap().success());
        let stopped = ticks(&s);
        assert!((15..100).contains(&stopped), "{stopped} ticks");
        thread::sleep(Duration::from_secs(3));
        assert_eq!(ticks(&s), stopped);
        let status = s.status("r");
        assert_eq!(
            (&status["status"], &status["blocked"]["cause"]),
            (&json!("blocked"), &json!("failure-transition"))
        );
        assert_eq!(s.results("r", "record")[0]["passed"], false);
        let actual = status["repairs"][0]["actual"].as_str().unwrap();
        let stopped = "` ran past the step's time limit and was stopped";
        assert!(actual.ends_with(stopped), "{actual}");
        // The repair task expects success from the program that ran past the limit.
        let expected = status["repairs"][0]["expected"].as_str().unwrap();
        let command = expected.contains(r#"cat "$0""#);
        assert_eq!(command, slow == "COMMAND", "{expected}");
        let retained = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
        assert_eq!(retained, output);
    }
    assert_eq!(ticks(&verified), verify_ticks);
}

/// What the forced-failure test unwinds with, so it can tell its own failure from any other.
#[cfg(unix)]
struct Injected;

/// A test that fails while `next` runs a step leaves nothing running: the drop waits for `next`,
/// which stops the step at its time limit.
#[cfg(unix)]
#[test]
fn failed_test_waits_for_next_to_stop_its_step() {
    use std::{panic, thread, time::Duration};

    let s = Scratch::new("time-limit-unwound");
    s.shorten();
    let workflow = SLOW.replace("COMMAND", TICK).replace("VALIDATION", "true");
    s.start("r", &workflow, "9", &["scope=scope.txt"]);
    let ticks = s.work.join("ticks");
    let lines = || {
        fs::read_to_string(&ticks)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let failed = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        let mut next = Reaped::next(&s);
        // About sixty seconds of polls for the step's first tick.
        for poll in 0.. {
            assert!(poll < 1200, "the step never ran");
            assert_eq!(next.0.try_wait().unwrap(), None, "`next` ended");
            if lines() > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        // This unwinds like a failed assertion and prints no message.
        panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(
        failure.is::<Injected>(),
        "the test failed before its step ran"
    );
    let stopped = lines();
    thread::sleep(Duration::from_secs(3));
    assert_eq!(lines(), stopped, "the step still runs");
    assert_eq!(s.status("r")["status"], "blocked");
}

#[test]
fn failed_start_can_be_retried_with_the_same_id() {
    let s = Scratch::new("retry");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let state = s.state.to_str().unwrap();
    let start = [
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
    ];
    let bogus = s.runner(&[&start[..], &["--input", "bogus=scope.txt"]].concat());
    assert_eq!(bogus.status.code(), Some(1));
    let unreadable = s.runner(&[&start[..], &["--input", "scope=missing.txt"]].concat());
    assert_eq!(unreadable.status.code(), Some(1));

    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    assert_eq!(s.status("r")["inputs"]["scope"], 1);

    // A start that stopped after it created the run directory and before it wrote version 1.
    fs::create_dir_all(s.state.join("runs/q/record")).unwrap();
    s.start("q", SAMPLE, "9", &["scope=scope.txt"]);
    assert_eq!(s.status("q")["current"], "write");

    let again = s.runner(&[&start[..], &["--input", "scope=scope.txt"]].concat());
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "run `r` already exists\n"
    );
}

/// `start` validates and stores one read of the workflow file. The file here is a pipe that
/// yields a valid workflow on its first open and one the validator rejects on its second.
#[cfg(unix)]
#[test]
fn start_stores_the_text_it_validated() {
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        os::unix::fs::OpenOptionsExt,
        thread,
        time::Duration,
    };

    let s = Scratch::new("single-read");
    let fifo = s.work.join("workflow.yaml");
    let _pipe = pipe::Pipe::make(fifo.clone());
    let invalid = SAMPLE.replace(
        "    inputs: [scope]\n    output_schema",
        "    inputs: [missing]\n    output_schema",
    );
    let writer = {
        let (fifo, texts) = (fifo.clone(), [SAMPLE.to_owned(), invalid]);
        thread::spawn(move || {
            for text in texts {
                let mut pipe = OpenOptions::new().write(true).open(&fifo).unwrap();
                let _ = pipe.write_all(text.as_bytes());
                drop(pipe);
                // The first reader reaches end of file before the second open.
                thread::sleep(Duration::from_secs(1));
            }
        })
    };
    let state = s.state.to_str().unwrap();
    let started = s.runner(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        fifo.to_str().unwrap(),
        "--budget",
        "9",
        "--input",
        "scope=scope.txt",
    ]);
    // Release a writer that waits for a second reader.
    let mut drain = OpenOptions::new()
        .read(true)
        .custom_flags(0o4000)
        .open(&fifo)
        .unwrap();
    while !writer.is_finished() {
        let _ = drain.read(&mut [0; 4096]);
        thread::sleep(Duration::from_millis(10));
    }
    writer.join().unwrap();

    let stderr = String::from_utf8_lossy(&started.stderr);
    assert!(started.status.success(), "{stderr}");
    assert_eq!(s.status("r")["workflow"], SAMPLE);
}

#[test]
fn supply_never_replaces_an_input_version_another_writer_kept() {
    let s = Scratch::new("kept-input");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    // Another `supply` kept version 2 of the input and hasn't written its record yet.
    let other = s.state.join("runs/r/inputs/scope/2");
    fs::write(&other, "other\n").unwrap();

    let changed = s.root.join("scope.txt");
    fs::write(&changed, "gadgets\n").unwrap();
    let input = format!("scope={}", changed.to_str().unwrap());
    s.ok("r", "supply", &["--input", &input]);

    assert_eq!(fs::read_to_string(&other).unwrap(), "other\n");
    let cited = s.status("r")["inputs"]["scope"].as_u64().unwrap();
    let kept = s.state.join(format!("runs/r/inputs/scope/{cited}"));
    assert_eq!(fs::read_to_string(kept).unwrap(), "gadgets\n");
}

#[test]
fn submit_never_replaces_an_output_another_writer_kept() {
    let s = Scratch::new("kept-output");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    // Another `submit` for the same step kept its output and hasn't written its record yet.
    let other = s.state.join("runs/r/steps/write/1");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "other\n").unwrap();

    s.submit("r", "write", "{\"scenarios\": 1}\n", "2");

    assert_eq!(fs::read_to_string(&other).unwrap(), "other\n");
    let cited = s.results("r", "write")[0]["output"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(cited, "runs/r/steps/write/1");
    let kept = fs::read_to_string(s.state.join(&cited)).unwrap();
    assert_eq!(kept, "{\"scenarios\": 1}\n");
}

/// A result cites a location no earlier result cites, even after a skipped number: the next
/// result starts after the highest number the step's results cite.
#[test]
fn identical_output_after_a_skipped_number_cites_a_new_location() {
    let s = Scratch::new("skipped");
    let any_output = SAMPLE.replace(
        r#"[git, diff, --no-index, --quiet, expected.json, "{output}"]"#,
        r#"[git, hash-object, "{output}"]"#,
    );
    s.start("r", &any_output, "9", &["scope=scope.txt"]);
    s.next("r");
    // Another `submit` for the step kept location 1 with other bytes and never recorded it.
    let other = s.state.join("runs/r/steps/write/1");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "other\n").unwrap();
    s.submit("r", "write", "same\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "same\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    let cited: Vec<String> = s
        .results("r", "write")
        .iter()
        .map(|r| r["output"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(cited, ["runs/r/steps/write/2", "runs/r/steps/write/3"]);
    assert_eq!(
        s.results("r", "record").len(),
        2,
        "the dependent step ran again"
    );
}

/// Starts run `r` with the state directory given exactly as `state`, from the working tree.
fn start_with_state(s: &Scratch, state: &str) -> Output {
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    s.runner(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--budget",
        "9",
    ])
}

#[test]
fn state_outside_the_tree_through_a_parent_component_is_accepted() {
    let s = Scratch::new("parent");
    git(&s.work, &["init", "--quiet"]);
    let out = start_with_state(&s, "../outside");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(s.root.join("outside/runs/r/record/1.json").is_file());
}

#[cfg(unix)]
#[test]
fn state_inside_the_tree_through_a_symbolic_link_is_refused() {
    let s = Scratch::new("link");
    git(&s.work, &["init", "--quiet"]);
    fs::create_dir(s.work.join("inner")).unwrap();
    let link = s.root.join("link");
    std::os::unix::fs::symlink(s.work.join("inner"), &link).unwrap();
    let out = start_with_state(&s, link.join("state").to_str().unwrap());
    assert_eq!(out.status.code(), Some(1));
    assert!(!s.work.join("inner/state").exists());
}

/// Discovery, scenarios that also read the references, and a build that routes back to discovery
/// with the questions it can't settle, at most three times in a run.
const ROUTED: &str = r#"
name: routed
inputs: [scope, references]
required_checks: [built]
start: discover
steps:
  - id: discover
    kind: agent
    agent: Marin
    inputs: [scope]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: scenarios, failure: discover }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: scenarios
    kind: agent
    agent: Sage
    inputs: [discover, references]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: build, failure: scenarios }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scenarios, discover]
    output_schema: build.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [built]
    transitions:
      success: complete
      failure: build
      branches:
        - when: /needs_evidence
          to: discover
          route_back: 3
    limits: { attempts: 4, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// What a build asks when the scope and discovery it read leave a list's behavior open.
const ASKED: &str = r#"{"needs_evidence": [{"question": "What does the list return when the tenant has no subscriptions?", "scenarios": ["list-empty"]}]}"#;

/// Discovery's answer to `ASKED`.
const ANSWERED: &str = r#"{"found": 1, "evidence_answers": [{"question": "What does the list return when the tenant has no subscriptions?", "answer": "An empty value array", "sources": ["spec"]}]}"#;

/// A scratch folder for the `ROUTED` workflow, with a discovery prompt that cites the build's
/// questions, started and run through discovery and scenarios to the build's first dispatch.
fn routed(test: &str) -> Scratch {
    routed_in(test, ROUTED)
}

/// `routed` for a variant of the `ROUTED` workflow.
fn routed_in(test: &str, workflow: &str) -> Scratch {
    let s = Scratch::new(test);
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let build = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    let prompts = s.work.join("factory/prompts/routed");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("discover.md"), "Answer `{input:build}`.\n").unwrap();
    fs::write(s.work.join("references.txt"), "none recorded\n").unwrap();
    let inputs = ["scope=scope.txt", "references=references.txt"];
    s.start("r", workflow, "100", &inputs);
    let first = s.next("r");
    assert_eq!(first["step"], "discover", "{first}");
    let prompt = fs::read_to_string(first["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with("Answer `none`."), "{prompt}");
    s.submit("r", "discover", r#"{"found": 0}"#, "1");
    assert_eq!(s.next("r")["step"], "scenarios");
    s.submit("r", "scenarios", r#"{"locked": ["list-empty"]}"#, "1");
    assert_eq!(s.next("r")["step"], "build");
    s
}

/// A build that needs evidence routes back to discovery, which reads the build's questions as
/// an input. When discovery answers, the run returns to the build without writing the
/// scenarios again, and the build runs with the answer in its inputs.
#[test]
fn needs_evidence_routes_back_and_resumes_the_build() {
    let s = routed("route-back");
    s.submit("r", "build", ASKED, "1");

    let asked = s.next("r");
    assert_eq!(asked["step"], "discover", "{asked}");
    let questions = asked["inputs"]["build"].as_str().unwrap();
    assert_eq!(fs::read_to_string(questions).unwrap(), ASKED);
    let prompt = fs::read_to_string(asked["prompt"].as_str().unwrap()).unwrap();
    assert_eq!(prompt.trim(), format!("Answer `{questions}`."));
    let earlier = asked["inputs"]["discover"].as_str().unwrap();
    assert_eq!(fs::read_to_string(earlier).unwrap(), r#"{"found": 0}"#);

    let answer = ANSWERED;
    s.submit("r", "discover", answer, "1");
    let resumed = s.next("r");
    assert_eq!(resumed["step"], "build", "{resumed}");
    let discovered = resumed["inputs"]["discover"].as_str().unwrap();
    assert_eq!(fs::read_to_string(discovered).unwrap(), answer);

    s.submit("r", "build", r#"{"implemented": ["list-empty"]}"#, "1");
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));
    assert_eq!(s.results("r", "scenarios").len(), 1);
    assert_eq!(s.results("r", "discover").len(), 2);
}

/// Each route back counts toward the branch's limit of three. The fourth time the build asks,
/// the run blocks on attempts with the questions named, instead of routing back again.
#[test]
fn route_back_limit_blocks_with_the_questions() {
    let s = routed("route-back-limit");
    for answered in 1..=3 {
        s.submit("r", "build", ASKED, "1");
        assert_eq!(s.next("r")["step"], "discover", "route back {answered}");
        s.submit("r", "discover", &format!(r#"{{"found": {answered}}}"#), "1");
        assert_eq!(s.next("r")["step"], "build", "return {answered}");
    }
    s.submit("r", "build", ASKED, "1");
    let next = s.next("r");
    let blocked = &next["blocked"];
    assert_eq!(
        (blocked["step"].as_str(), blocked["cause"].as_str()),
        (Some("build"), Some("attempts")),
        "{next}"
    );
    let when = blocked["resume_when"].as_str().unwrap();
    assert!(when.contains("after 3 route backs"), "{when}");
    assert!(
        when.contains("What does the list return when the tenant has no subscriptions?"),
        "{when}"
    );
    assert_eq!(s.results("r", "discover").len(), 4);
    assert_eq!(s.results("r", "scenarios").len(), 1);
}

/// A changed input that leaves the build's inputs as they were replays the build's result at
/// the route back limit, and the run blocks on attempts with the same questions, not on the
/// build's failure transition.
#[test]
fn route_back_limit_survives_a_changed_input() {
    let workflow = ROUTED
        .replace(
            "inputs: [scope, references]",
            "inputs: [scope, references, notes]",
        )
        .replace("inputs: [discover, references]", "inputs: [references]");
    let s = routed_in("route-back-limit-replay", &workflow);
    for answered in 1..=3 {
        s.submit("r", "build", ASKED, "1");
        assert_eq!(s.next("r")["step"], "discover", "route back {answered}");
        s.submit("r", "discover", &format!(r#"{{"found": {answered}}}"#), "1");
        assert_eq!(s.next("r")["step"], "build", "return {answered}");
    }
    s.submit("r", "build", ASKED, "1");
    let before = s.next("r")["blocked"].clone();
    assert_eq!(before["cause"], "attempts", "{before}");
    fs::write(s.work.join("notes.txt"), "read by no step\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    let next = s.next("r");
    assert_eq!(next["blocked"], before, "{next}");
    let when = next["blocked"]["resume_when"].as_str().unwrap();
    assert!(
        when.contains("What does the list return when the tenant has no subscriptions?"),
        "{when}"
    );
    assert_eq!(s.results("r", "build").len(), 4);
}

/// Runs the `ROUTED` build through one route back to discovery and its answer, to completion.
fn answered(test: &str) -> Scratch {
    let s = routed(test);
    s.submit("r", "build", ASKED, "1");
    assert_eq!(s.next("r")["step"], "discover");
    s.submit("r", "discover", ANSWERED, "1");
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", r#"{"implemented": ["list-empty"]}"#, "1");
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));
    s
}

/// After a route back, a changed input that only the scenarios read runs the scenarios again.
/// The walk reuses discovery's answer, but takes discovery's ordinary transition instead of
/// following its old return straight to the build.
#[test]
fn changed_input_after_a_route_back_keeps_the_step_order() {
    let s = answered("route-back-walk");
    fs::write(s.work.join("references.txt"), "recorded\n").unwrap();
    s.ok("r", "supply", &["--input", "references=references.txt"]);

    let order = s.next("r");
    assert_eq!(order["step"], "scenarios", "{order}");
    let discovered = order["inputs"]["discover"].as_str().unwrap();
    assert_eq!(fs::read_to_string(discovered).unwrap(), ANSWERED);
    assert_eq!(s.results("r", "discover").len(), 2);
}

/// A changed input ends a route back to the start step. Discovery runs again on the new scope
/// without the build's old questions, and when it passes the run goes on to the scenarios
/// instead of returning to the build.
#[test]
fn changed_input_ends_a_route_back_to_the_start_step() {
    let s = answered("route-back-restart");
    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);

    let rerun = s.next("r");
    assert_eq!(rerun["step"], "discover", "{rerun}");
    assert!(rerun["inputs"].get("build").is_none(), "{rerun}");
    let prompt = fs::read_to_string(rerun["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with("Answer `none`."), "{prompt}");
    s.submit("r", "discover", r#"{"found": 2}"#, "1");
    assert_eq!(s.next("r")["step"], "scenarios");
}

/// A changed input that the start step doesn't read, supplied after the build routes back to the
/// start step but before its answer is dispatched, ends that route back: the walk reuses the
/// start step's result and goes on to the step that reads the changed input.
#[test]
fn changed_input_before_the_answer_reuses_the_start_step() {
    let s = routed("route-back-pending");
    s.submit("r", "build", ASKED, "1");
    fs::write(s.work.join("references.txt"), "the list reference\n").unwrap();
    s.ok("r", "supply", &["--input", "references=references.txt"]);
    let next = s.next("r");
    assert_eq!(next["step"], "scenarios", "{next}");
    assert_eq!(s.results("r", "discover").len(), 1);
}

/// A step with `reads_own_output` reads `none` for its own output the first time it runs. When a
/// changed input runs it again, it reads its latest passing output under its own name, in its
/// prompt and its validation, and a walk whose inputs it doesn't read still reuses its result.
#[test]
fn rerun_reads_its_own_earlier_output() {
    let workflow = ROUTED
        .replace(
            "inputs: [scope, references]",
            "inputs: [scope, references, notes]",
        )
        .replace(
            "    inputs: [discover, references]\n    output_schema: any.schema.json\n    validation: [git, hash-object, \"{output}\"]",
            "    inputs: [discover, references]\n    reads_own_output: true\n    output_schema: any.schema.json\n    validation: [git, hash-object, \"{output}\", \"{input:scenarios}\"]",
        );
    assert!(workflow.contains("reads_own_output"));
    let s = Scratch::new("own-output");
    fs::write(s.work.join("none"), "").unwrap();
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let build = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    let prompts = s.work.join("factory/prompts/routed");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(
        prompts.join("scenarios.md"),
        "Replace `{input:scenarios}`.\n",
    )
    .unwrap();
    fs::write(s.work.join("references.txt"), "none recorded\n").unwrap();
    fs::write(s.work.join("notes.txt"), "read by no step\n").unwrap();
    let inputs = [
        "scope=scope.txt",
        "references=references.txt",
        "notes=notes.txt",
    ];
    s.start("r", &workflow, "100", &inputs);
    s.next("r");
    s.submit("r", "discover", r#"{"found": 0}"#, "1");
    let first = s.next("r");
    assert_eq!(first["step"], "scenarios", "{first}");
    assert!(first["inputs"].get("scenarios").is_none(), "{first}");
    let prompt = fs::read_to_string(first["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with("Replace `none`."), "{prompt}");
    let earlier = r#"{"locked": ["list-empty", "list-paged"]}"#;
    s.submit("r", "scenarios", earlier, "1");
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", "{}", "1");
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));

    fs::write(s.work.join("notes.txt"), "still read by no step\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));
    assert_eq!(s.results("r", "scenarios").len(), 1);

    fs::write(s.work.join("references.txt"), "recorded\n").unwrap();
    s.ok("r", "supply", &["--input", "references=references.txt"]);
    let rerun = s.next("r");
    assert_eq!(rerun["step"], "scenarios", "{rerun}");
    let own = rerun["inputs"]["scenarios"].as_str().unwrap();
    assert_eq!(fs::read_to_string(own).unwrap(), earlier);
    let prompt = fs::read_to_string(rerun["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with(&format!("Replace `{own}`.")), "{prompt}");
    s.submit("r", "scenarios", r#"{"locked": ["list-empty"]}"#, "1");
    assert_eq!(s.next("r")["step"], "build");
    let results = s.results("r", "scenarios");
    assert_eq!(results.len(), 2);
    assert_eq!(results[1]["inputs"]["scenarios"], results[0]["output"]);
}

/// A run pinned to a workflow whose step doesn't read its own output, dispatching a newer prompt
/// that names that output, reads `none` for it rather than the placeholder.
#[test]
fn pinned_step_reads_none_for_its_own_output() {
    let s = Scratch::new("own-output-pinned");
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let build = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    fs::write(s.work.join("references.txt"), "none recorded\n").unwrap();
    s.start(
        "r",
        ROUTED,
        "100",
        &["scope=scope.txt", "references=references.txt"],
    );
    s.next("r");
    s.submit("r", "discover", r#"{"found": 0}"#, "1");
    let prompts = s.work.join("factory/prompts/routed");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(
        prompts.join("scenarios.md"),
        "Replace `{input:scenarios}`.\n",
    )
    .unwrap();
    let next = s.next("r");
    assert_eq!(next["step"], "scenarios", "{next}");
    let prompt = fs::read_to_string(next["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.starts_with("Replace `none`."), "{prompt}");
}

/// `scope` routes back to `intake` when it needs evidence, and holds the run with its block when
/// it says `held`. `build` routes back to `scope`, and only `build` reads `notes`.
const ANSWER_HOLDS: &str = r#"
name: answer-holds
inputs: [request, notes]
required_checks: [built]
start: intake
steps:
  - id: intake
    kind: agent
    agent: Marin
    inputs: [request]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: scope, failure: intake }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: scope
    kind: agent
    agent: Sage
    inputs: [intake, request]
    output_schema: scope.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: build
      failure: scope
      branches:
        - when: /needs_evidence
          to: intake
          route_back: 2
        - when: /held
          to: blocked
          hold: /block
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope, notes]
    output_schema: build.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [built]
    transitions:
      success: complete
      failure: build
      branches:
        - when: /needs_evidence
          to: scope
          route_back: 2
    limits: { attempts: 4, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// An answer to a route back that a later walk reuses outside that route back takes the step's
/// ordinary transition, which passes over route backs, and holds the run with the block of the
/// branch that transition takes. Here `scope` answers the build with a question of its own and a
/// hold. After `supply` of new `notes`, which only the build reads, the walk reuses that answer,
/// and the run blocks with the hold and the input that resumes it.
#[test]
fn a_reused_answer_holds_with_the_branch_its_move_takes() {
    let s = Scratch::new("route-back-hold");
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let asks = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("build.schema.json"), asks).unwrap();
    let scope = json!({
        "type": "object",
        "properties": {
            "needs_evidence": { "type": "array" },
            "held": { "type": "boolean" },
            "block": { "type": "object" },
        },
    });
    fs::write(s.work.join("scope.schema.json"), scope.to_string()).unwrap();
    fs::write(s.work.join("request.txt"), "widgets\n").unwrap();
    fs::write(s.work.join("notes.txt"), "first\n").unwrap();
    s.start(
        "r",
        ANSWER_HOLDS,
        "9",
        &["request=request.txt", "notes=notes.txt"],
    );
    let block = json!({
        "cause": "The request names no outcome.",
        "input": "request",
        "clears": "One `Outcome:` line in the request.",
    });
    let answer = json!({ "needs_evidence": ["Which outcome?"], "held": true, "block": block });
    let walk = [
        ("intake", json!({})),
        ("scope", json!({})),
        (
            "build",
            json!({ "needs_evidence": ["What does the request ask?"] }),
        ),
        ("scope", answer),
    ];
    for (step, output) in walk {
        let order = s.next("r");
        assert_eq!(order["step"], step, "{order}");
        s.submit("r", step, &output.to_string(), "1");
    }
    assert_eq!(s.status("r")["current"], "build");

    fs::write(s.work.join("notes.txt"), "second\n").unwrap();
    s.ok("r", "supply", &["--input", "notes=notes.txt"]);
    let blocked = s.next("r")["blocked"].clone();
    assert_eq!(
        (&blocked["step"], &blocked["resume_when"], &blocked["hold"]),
        (&json!("scope"), &json!("a new `request` input"), &block),
        "{blocked:#}"
    );
    assert_eq!(s.results("r", "scope").len(), 2);
}

/// A build whose ordinary success goes to discovery, the same step its route back goes to.
/// Discovery finishes the run when it reports `done`.
const SHARED: &str = r#"
name: shared
inputs: [scope]
required_checks: [found]
start: discover
steps:
  - id: discover
    kind: agent
    agent: Marin
    inputs: [scope]
    output_schema: discover.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [found]
    transitions:
      success: build
      failure: discover
      branches:
        - when: /done
          to: complete
    limits: { attempts: 9, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [discover]
    output_schema: build.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: discover
      failure: build
      branches:
        - when: /needs_evidence
          to: discover
          route_back: 1
    limits: { attempts: 9, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// An ordinary success to the step a route back also goes to is not a route back: the step
/// takes its own transitions instead of returning, and the move doesn't count toward the limit.
#[test]
fn ordinary_success_to_the_route_back_target_is_not_a_route_back() {
    let s = Scratch::new("route-back-shared");
    let discover = r#"{"type":"object","properties":{"done":{"type":"boolean"}}}"#;
    fs::write(s.work.join("discover.schema.json"), discover).unwrap();
    let build = r#"{"type":"object","properties":{"needs_evidence":{"type":"array"}}}"#;
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    let asked_nothing = r#"{"needs_evidence": []}"#;

    s.start("a", SHARED, "100", &["scope=scope.txt"]);
    s.next("a");
    s.submit("a", "discover", "{}", "1");
    assert_eq!(s.next("a")["step"], "build");
    s.submit("a", "build", asked_nothing, "1");
    assert_eq!(s.next("a")["step"], "discover");
    s.submit("a", "discover", r#"{"done": true}"#, "1");
    assert_eq!(s.next("a"), Value::String("run `a` is complete".into()));

    s.start("b", SHARED, "100", &["scope=scope.txt"]);
    s.next("b");
    s.submit("b", "discover", "{}", "1");
    assert_eq!(s.next("b")["step"], "build");
    s.submit("b", "build", asked_nothing, "1");
    assert_eq!(s.next("b")["step"], "discover");
    s.submit("b", "discover", "{}", "1");
    assert_eq!(s.next("b")["step"], "build");
    s.submit("b", "build", ASKED, "1");
    let asked = s.next("b");
    assert_eq!(asked["step"], "discover", "{asked}");
    assert!(asked["inputs"]["build"].is_string(), "{asked}");
    s.submit("b", "discover", ANSWERED, "1");
    assert_eq!(s.next("b")["step"], "build");
}

/// Scope, discovery, and a build that may route back once to either of them.
const TWO_WAYS: &str = r#"
name: two-ways
inputs: [request]
required_checks: [built]
start: scope
steps:
  - id: scope
    kind: agent
    agent: Linden
    inputs: [request]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: discover, failure: scope }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: discover
    kind: agent
    agent: Marin
    inputs: [scope]
    output_schema: any.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: build, failure: discover }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope, discover]
    output_schema: build.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [built]
    transitions:
      success: complete
      failure: build
      branches:
        - when: /needs_evidence/scope
          to: scope
          route_back: 1
        - when: /needs_evidence/discover
          to: discover
          route_back: 1
    limits: { attempts: 4, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// Questions for both scope and discovery in one `TWO_WAYS` build result.
const BOTH: &str = r#"{"needs_evidence": {"scope": [{"question": "Which API version lists subscriptions?"}], "discover": [{"question": "Does the list page?"}]}}"#;

/// A scratch folder for the `TWO_WAYS` workflow, run through scope and discovery to the build's
/// first dispatch.
fn two_ways(test: &str) -> Scratch {
    two_ways_under(test, TWO_WAYS)
}

fn two_ways_under(test: &str, workflow: &str) -> Scratch {
    let s = Scratch::new(test);
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let needs =
        r#"{"type":"object","properties":{"scope":{"type":"array"},"discover":{"type":"array"}}}"#;
    let build = format!(r#"{{"type":"object","properties":{{"needs_evidence":{needs}}}}}"#);
    fs::write(s.work.join("build.schema.json"), build).unwrap();
    fs::write(s.work.join("request.txt"), "widgets\n").unwrap();
    s.start("r", workflow, "100", &["request=request.txt"]);
    s.next("r");
    s.submit("r", "scope", "{}", "1");
    s.next("r");
    s.submit("r", "discover", "{}", "1");
    assert_eq!(s.next("r")["step"], "build");
    s
}

/// A build result that asks both scope and discovery runs each in workflow order, each reading
/// the build's questions, and returns to the build once the last has answered, with both
/// answers in its inputs.
#[test]
fn route_back_visits_every_step_asked() {
    let s = two_ways("route-back-each");
    s.submit("r", "build", BOTH, "1");

    for (step, answer) in [
        ("scope", r#"{"answered": "scope"}"#),
        ("discover", r#"{"answered": "discover"}"#),
    ] {
        let asked = s.next("r");
        assert_eq!(asked["step"], step, "{asked}");
        let questions = asked["inputs"]["build"].as_str().unwrap();
        assert_eq!(fs::read_to_string(questions).unwrap(), BOTH, "{asked}");
        s.submit("r", step, answer, "1");
    }

    let resumed = s.next("r");
    assert_eq!(resumed["step"], "build", "{resumed}");
    for step in ["scope", "discover"] {
        let answer = fs::read_to_string(resumed["inputs"][step].as_str().unwrap()).unwrap();
        assert_eq!(answer, format!(r#"{{"answered": "{step}"}}"#));
    }
    s.submit("r", "build", "{}", "1");
    assert_eq!(s.next("r"), Value::String("run `r` is complete".into()));
}

#[cfg(unix)]
#[test]
fn failed_recovery_route_is_pinned_bounded_and_revoked_with_its_inputs() {
    let s = Scratch::new("route-back-failed-check");
    fs::write(s.work.join("any.schema.json"), r#"{"type":"object"}"#).unwrap();
    let schema = json!({"type": "object", "properties": {
        "needs_evidence": {"type": "object", "properties": {
            "scope": {"type": "array"}, "discover": {"type": "array"}
        }}
    }});
    fs::write(s.work.join("build.schema.json"), schema.to_string()).unwrap();
    let workflow = TWO_WAYS
        .replace(
            "inputs: [scope]\n    output_schema: any.schema.json\n    validation: [git, hash-object, \"{output}\"]",
            "inputs: [scope]\n    output_schema: any.schema.json\n    validation: [git, diff, --no-index, --quiet, expected.json, \"{output}\"]",
        )
        .replace(
            "output_schema: build.schema.json\n    validation: [git, hash-object, \"{output}\"]",
            "output_schema: build.schema.json\n    validation: [sh, -c, 'cat request.json; exit 7']",
        )
        .replace("        - when: /needs_evidence/discover\n          to: discover\n          route_back: 1\n", "");
    fs::write(s.work.join("expected.json"), "{}").unwrap();
    let request = s.work.join("request.json");
    fs::write(
        &request,
        r#"{"needs_evidence":{"discover":[{"question":"Does it page?"}]}}"#,
    )
    .unwrap();
    s.start("r", &workflow, "100", &["request=scope.txt"]);
    for step in ["scope", "discover", "build"] {
        assert_eq!(s.next("r")["step"], step);
        s.submit("r", step, "{}", "1");
    }
    assert_eq!(s.next("r")["step"], "build");
    let configured = json!({"needs_evidence": {"scope": [{"question": "Which version?"}]}});
    fs::write(request, configured.to_string()).unwrap();
    s.submit("r", "build", "{}", "1");
    let asking = s.next("r");
    assert_eq!(asking["step"], "scope");
    let envelope = fs::read(asking["inputs"]["build"].as_str().unwrap()).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&envelope).unwrap(),
        configured
    );
    s.submit("r", "scope", "{}", "1");
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", "{}", "1");
    assert_eq!(s.next("r")["blocked"]["cause"], "attempts");

    fs::write(s.work.join("expected.json"), r#"{"updated":true}"#).unwrap();
    let state = s.state.to_str().unwrap();
    let out = s.runner(&[
        "revalidate",
        "--state",
        state,
        "--run",
        "r",
        "--step",
        "discover",
    ]);
    assert_eq!(
        out.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(s.results("r", "scope")[1]["revalidated"], "reset");
}

#[cfg(unix)]
#[test]
fn losing_submit_cannot_replace_the_winning_recovery_route_back() {
    let check = r#"read -r answer; if [ "$answer" = slow ]; then touch waiting; while [ ! -f resume ]; do sleep 0.02; done; fi; printf '{"needs_evidence":{"scope":[{"question":"%s"}]}}' "$answer"; exit 7"#;
    let workflow = TWO_WAYS.replace(
        "output_schema: build.schema.json\n    validation: [git, hash-object, \"{output}\"]",
        &format!(
            "output_schema: build.schema.json\n    validation: [sh, -c, {}]",
            json!(check)
        ),
    );
    let s = two_ways_under("route-back-competing", &workflow);
    let slow = s.root.join("slow.json");
    let fast = s.root.join("fast.json");
    fs::write(&slow, "slow\n").unwrap();
    fs::write(&fast, "fast\n").unwrap();
    let state = s.state.to_str().unwrap();
    let submit = |path: &Path| {
        s.runner(&[
            "submit",
            "--state",
            state,
            "--run",
            "r",
            "--step",
            "build",
            "--output",
            path.to_str().unwrap(),
            "--spent",
            "1",
        ])
    };
    std::thread::scope(|threads| {
        let loser = threads.spawn(|| submit(&slow));
        for _ in 0..500 {
            if s.work.join("waiting").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let ready = s.work.join("waiting").exists();
        let winner = ready.then(|| submit(&fast));
        fs::write(s.work.join("resume"), "").unwrap();
        let winner = winner.expect("the competing check never started");
        assert!(winner.status.success(), "{winner:?}");
        let output = loser.join().unwrap();
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("the run record changed"),
            "{output:?}"
        );
    });
    let order = s.next("r");
    let bytes = fs::read(order["inputs"]["build"].as_str().unwrap()).unwrap();
    let request: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(request["needs_evidence"]["scope"][0]["question"], "fast");
}

/// At the limit, the blocked run names the open questions for every step the build asked, not
/// only the first. A result that asks both steps counts as one route back.
#[test]
fn route_back_limit_names_the_questions_for_every_step() {
    let s = two_ways("route-back-both");
    s.submit("r", "build", BOTH, "1");
    assert_eq!(s.next("r")["step"], "scope");
    s.submit("r", "scope", "{}", "1");
    assert_eq!(s.next("r")["step"], "discover");
    s.submit("r", "discover", "{}", "1");
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", BOTH, "1");

    let next = s.next("r");
    let blocked = &next["blocked"];
    assert_eq!(blocked["cause"], "attempts", "{next}");
    let when = blocked["resume_when"].as_str().unwrap();
    assert!(
        when.contains("from `scope`: Which API version lists subscriptions?"),
        "{when}"
    );
    assert!(
        when.contains("from `discover`: Does the list page?"),
        "{when}"
    );
}
