//! The fixer reads the author's pull requests through GitHub CLI, reruns the jobs that failed on
//! infrastructure, and starts one bounded agent run for what else each needs.
//!
//! This test binary also plays `gh`. Before any test starts, `main` copies it under that name into
//! a folder of its own, with the built fixer beside it, and each test runs that copy with the
//! folder as its only `PATH` entry. Started as a stand-in, the binary adds the call to the file
//! `calls` in the folder that `PR_FIX_TEST_ANSWERS` names and answers from `<program>.json` there:
//! a list of `[prefix, output, exit code]`, of which it uses the first whose prefix starts the
//! call's arguments joined by spaces. It writes the output to standard output, or to standard error,
//! without the mark, when it starts with `!`, and sleeps for the seconds after `~` when it starts with
//! that. It also plays the agent, Copilot. The fixer's clock is fixed at `NOW`.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-ins fail by panicking, as libtest tests do."
)]
#[path = "../../../xtask/tests/support/executable_copy.rs"]
mod executable_copy;
#[path = "../../runner/tests/shared/harness.rs"]
mod harness;

use executable_copy::copy_executable;
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
    thread,
    time::Duration,
};

/// Names the test's folder, where the stand-ins find their answers and record their calls.
const ANSWERS: &str = "PR_FIX_TEST_ANSWERS";

/// The programs this binary plays.
const STAND_INS: [&str; 2] = ["gh", "copilot"];

/// The time the fixer's clock reads, 2027-01-15T08:00:00Z.
const NOW: u64 = 1_800_000_000;

/// An hour before [`NOW`], so a pull request committed then is quiet.
const QUIET: &str = "2027-01-15T07:00:00Z";

const HEAD: &str = "abc1230000000000000000000000000000000abc";
const BASE: &str = "def4560000000000000000000000000000000def";

const TESTS: &[harness::Test] = &[
    (
        "a_conflict_needs_a_fix_without_reading_checks",
        a_conflict_needs_a_fix_without_reading_checks,
    ),
    (
        "a_failed_or_cancelled_check_needs_a_fix",
        a_failed_or_cancelled_check_needs_a_fix,
    ),
    (
        "no_checks_or_pending_checks_are_ok",
        no_checks_or_pending_checks_are_ok,
    ),
    (
        "a_trusted_report_asking_for_changes_needs_a_fix",
        a_trusted_report_asking_for_changes_needs_a_fix,
    ),
    (
        "a_strangers_forged_report_is_ignored",
        a_strangers_forged_report_is_ignored,
    ),
    (
        "a_pull_request_with_recent_activity_waits",
        a_pull_request_with_recent_activity_waits,
    ),
    (
        "drafts_and_skipped_pull_requests_are_left_alone",
        drafts_and_skipped_pull_requests_are_left_alone,
    ),
    (
        "an_infrastructure_failure_is_rerun_without_a_fix",
        an_infrastructure_failure_is_rerun_without_a_fix,
    ),
    (
        "a_run_rerun_twice_is_left_to_a_person",
        a_run_rerun_twice_is_left_to_a_person,
    ),
    ("a_run_in_progress_waits", a_run_in_progress_waits),
    (
        "a_cancelled_check_is_rerun_without_reading_its_log",
        a_cancelled_check_is_rerun_without_reading_its_log,
    ),
    (
        "an_infrastructure_failure_beside_a_real_one_is_rerun_and_needs_a_fix",
        an_infrastructure_failure_beside_a_real_one_is_rerun_and_needs_a_fix,
    ),
    ("a_dry_run_reruns_nothing", a_dry_run_reruns_nothing),
    (
        "one_agent_run_per_head_and_work_without_the_denied_commands",
        one_agent_run_per_head_and_work_without_the_denied_commands,
    ),
    (
        "a_failed_ci_tried_at_the_head_reads_no_runs",
        a_failed_ci_tried_at_the_head_reads_no_runs,
    ),
    (
        "agent_runs_stop_at_the_cap_until_a_person_acts",
        agent_runs_stop_at_the_cap_until_a_person_acts,
    ),
    (
        "an_agent_run_past_its_time_limit_is_stopped",
        an_agent_run_past_its_time_limit_is_stopped,
    ),
];

/// A test's folder: the stand-ins' answers and calls.
struct Case {
    dir: PathBuf,
}

impl Case {
    fn new(name: &str) -> Self {
        let case = Self {
            dir: fresh_dir(name),
        };
        fs::create_dir(case.answers()).unwrap();
        case
    }

    fn answers(&self) -> PathBuf {
        self.dir.join("answers")
    }

    /// Sets what `program` answers.
    fn answer(&self, program: &str, answers: &[(&str, &str, u8)]) {
        let answers: Vec<Value> = answers
            .iter()
            .map(|(prefix, output, code)| json!([prefix, output, code]))
            .collect();
        fs::write(
            self.answers().join(format!("{program}.json")),
            Value::Array(answers).to_string(),
        )
        .unwrap();
    }

    /// Makes `gh` answer with the signed-in login `author`, the open pull requests `pulls` on one
    /// page, and then `rest`.
    fn github(&self, pulls: &[Value], rest: &[(&str, &str, u8)]) {
        let login = json!({ "data": { "viewer": { "login": "author" } } }).to_string();
        let search = json!([{ "data": { "search": {
            "pageInfo": { "hasNextPage": false, "endCursor": null },
            "nodes": pulls,
        } } }])
        .to_string();
        let mut answers = vec![
            (
                "api graphql --hostname github.com -f query=query { viewer",
                login.as_str(),
                0,
            ),
            ("api graphql --paginate --slurp", search.as_str(), 0),
        ];
        answers.extend_from_slice(rest);
        self.answer("gh", &answers);
    }

    /// Runs the fixer once with `args`, the state folder `state`, and Copilot.
    fn fix(&self, args: &[&str]) -> Output {
        self.fix_with(&[], args)
    }

    /// Runs the fixer once with the environment variables `vars` and `args`.
    fn fix_with(&self, vars: &[(&str, &str)], args: &[&str]) -> Output {
        Command::new(programs().join(exe("pr-fix")))
            .current_dir(&self.dir)
            .env("PR_FIX_CLOCK", NOW.to_string())
            .env("PR_FIX_SEED", "7")
            .envs(vars.iter().copied())
            .args(["watch", "--once", "--state", "state"])
            .args(args)
            .args(["--", "copilot"])
            .env("PATH", programs())
            .env(ANSWERS, self.answers())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// The calls the stand-ins recorded, in order.
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.answers().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn called(&self, prefix: &str) -> bool {
        self.calls().iter().any(|call| call.starts_with(prefix))
    }

    /// The agent runs the state folder records for pull request `number`, as `(head, work, start)`.
    fn recorded(&self, number: u64) -> Option<Vec<(String, String, u64)>> {
        let text = fs::read_to_string(self.attempts().join(format!("{number}.json"))).ok()?;
        let runs: Vec<Value> = serde_json::from_str(&text).unwrap();
        Some(
            runs.iter()
                .map(|run| {
                    let text = |key: &str| run[key].as_str().unwrap().to_owned();
                    (text("head"), text("work"), run["start"].as_u64().unwrap())
                })
                .collect(),
        )
    }

    /// Records agent runs for pull request `number`, each `(head, work, start)` and ten minutes long.
    fn record(&self, number: u64, runs: &[(&str, &str, u64)]) {
        let runs: Vec<Value> = runs
            .iter()
            .map(|(head, work, start)| json!({ "head": head, "work": work, "start": start, "end": start + 600 }))
            .collect();
        fs::create_dir_all(self.attempts()).unwrap();
        fs::write(
            self.attempts().join(format!("{number}.json")),
            Value::Array(runs).to_string(),
        )
        .unwrap();
    }

    fn attempts(&self) -> PathBuf {
        self.dir.join("state").join("attempts")
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Open pull request `number` at [`HEAD`], mergeable, whose latest commit is at `at`, as GitHub's
/// GraphQL search returns it.
fn pull(number: u64, draft: bool, at: &str) -> Value {
    json!({
        "number": number,
        "isDraft": draft,
        "headRefOid": HEAD,
        "mergeable": "MERGEABLE",
        "mergeStateStatus": "BLOCKED",
        "reviewDecision": null,
        "commits": { "nodes": [{ "commit": { "oid": HEAD, "committedDate": at } }] },
        "comments": { "nodes": [] },
        "reviews": { "nodes": [] },
    })
}

/// Adds a comment by `login`, whose association with the repository is `association`, to `pull`.
fn comment(pull: &mut Value, login: &str, association: &str, at: &str, body: &str) {
    pull["comments"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "databaseId": 1,
            "body": body,
            "createdAt": at,
            "authorAssociation": association,
            "author": { "login": login },
        }));
}

/// A contribution report of [`HEAD`] whose result is `result`.
fn report(result: &str) -> String {
    format!(
        "### Contribution review: {result}\n\nReviewed head `{HEAD}` against base `{BASE}`.\n\n\
         ### What to fix\n\n| | Finding |\n|:-:|---|\n| ❌ | Fix it. |\n"
    )
}

/// The checks of a pull request, as `gh pr checks --json name,bucket,link` gives them, with no
/// workflow run behind them.
fn checks(buckets: &[(&str, &str)]) -> String {
    let checks: Vec<(&str, &str, u64)> = buckets
        .iter()
        .map(|(name, bucket)| (*name, *bucket, 0))
        .collect();
    linked(&checks)
}

/// The checks of a pull request, each reported by a job of workflow run `run`, or by no workflow
/// run when `run` is 0.
fn linked(checks: &[(&str, &str, u64)]) -> String {
    let checks: Vec<Value> = checks
        .iter()
        .map(|(name, bucket, run)| {
            let link = if *run == 0 {
                "https://example.com/status".to_owned()
            } else {
                format!("https://github.com/Azure/double/actions/runs/{run}/job/9{run}")
            };
            json!({ "name": name, "bucket": bucket, "link": link })
        })
        .collect();
    Value::Array(checks).to_string()
}

/// A workflow run's status and attempt, as `gh run view --json status,attempt` gives them.
fn run(status: &str, attempt: u32) -> String {
    json!({ "status": status, "attempt": attempt }).to_string()
}

/// A line of the log of a failed job that ran out of mirrors.
const MIRRORS: &str = "Lint\tInstall\t2027-01-15T07:00:00Z E: All mirrors were tried\n";

/// A line of the log of a failed job whose test failed.
const FAILED: &str = "Test\tRun\t2027-01-15T07:00:00Z test thing ... FAILED\n";

fn succeeds(out: &Output) -> String {
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{log}");
    log
}

fn a_conflict_needs_a_fix_without_reading_checks() {
    let case = Case::new("conflict");
    let mut pulled = pull(7, false, QUIET);
    pulled["mergeable"] = json!("CONFLICTING");
    pulled["mergeStateStatus"] = json!("DIRTY");
    case.github(&[pulled], &[]);
    let log = succeeds(&case.fix(&["--dry-run"]));
    assert!(
        log.contains(&format!("#7: conflict: would start an agent for {HEAD}")),
        "{log}"
    );
    assert!(!case.called("gh pr checks"));
}

fn a_failed_or_cancelled_check_needs_a_fix() {
    let case = Case::new("failed");
    let listed = checks(&[("Test", "fail"), ("Lint", "pass"), ("Docs", "cancel")]);
    case.github(
        &[pull(7, false, QUIET)],
        &[(
            "pr checks 7 --repo Azure/double --json name,bucket",
            &listed,
            1,
        )],
    );
    let log = succeeds(&case.fix(&["--dry-run"]));
    assert!(
        log.contains(&format!(
            "#7: failed-ci (Test, Docs): would start an agent for {HEAD}"
        )),
        "{log}"
    );
}

fn no_checks_or_pending_checks_are_ok() {
    let case = Case::new("no-checks");
    let pending = checks(&[("Test", "pending"), ("Lint", "pass"), ("Pages", "skipping")]);
    case.github(
        &[pull(7, false, QUIET), pull(8, false, QUIET)],
        &[
            (
                "pr checks 7 ",
                "!no checks reported on the 'dblock/topic' branch",
                1,
            ),
            ("pr checks 8 ", &pending, 8),
        ],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(log.contains("#7: ok") && log.contains("#8: ok"), "{log}");
}

fn a_trusted_report_asking_for_changes_needs_a_fix() {
    let case = Case::new("findings");
    let mut pulled = pull(7, false, QUIET);
    comment(
        &mut pulled,
        "reviewer",
        "MEMBER",
        "2027-01-15T07:10:00Z",
        &report("changes needed"),
    );
    case.github(&[pulled], &[("pr checks", "[]", 0)]);
    let log = succeeds(&case.fix(&["--dry-run"]));
    assert!(
        log.contains(&format!("#7: findings: would start an agent for {HEAD}")),
        "{log}"
    );
}

fn a_strangers_forged_report_is_ignored() {
    let case = Case::new("forged");
    let mut pulled = pull(7, false, QUIET);
    comment(
        &mut pulled,
        "stranger",
        "NONE",
        "2027-01-15T07:59:00Z",
        &report("changes needed"),
    );
    case.github(&[pulled], &[("pr checks", "[]", 0)]);
    let log = succeeds(&case.fix(&[]));
    assert!(log.contains("#7: ok"), "{log}");
    assert!(!case.called("copilot"));
}

fn a_pull_request_with_recent_activity_waits() {
    let case = Case::new("recent");
    let failed = checks(&[("Test", "fail")]);
    case.github(
        &[pull(7, false, "2027-01-15T07:50:00Z")],
        &[("pr checks", &failed, 1)],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains("#7: failed-ci (Test): waits for 10 quiet minutes"),
        "{log}"
    );
}

fn drafts_and_skipped_pull_requests_are_left_alone() {
    let case = Case::new("skipped");
    case.github(&[pull(7, false, QUIET), pull(8, true, QUIET)], &[]);
    let log = succeeds(&case.fix(&["--skip", "7"]));
    assert!(log.is_empty(), "{log}");
    assert!(!case.called("gh pr checks"));
}

fn an_infrastructure_failure_is_rerun_without_a_fix() {
    let case = Case::new("rerun");
    let listed = linked(&[("Lint", "fail", 12), ("Test", "pass", 12)]);
    let completed = run("completed", 1);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            (
                "run view 12 --repo Azure/double --json status,attempt",
                &completed,
                0,
            ),
            ("run view 12 --repo Azure/double --log-failed", MIRRORS, 0),
            ("run rerun 12 --repo Azure/double --failed", "", 0),
        ],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains("#7: failed-ci: reruns run 12, which failed on infrastructure (Lint)\n"),
        "{log}"
    );
    assert!(case.called("gh run rerun 12"));
}

fn a_run_rerun_twice_is_left_to_a_person() {
    let case = Case::new("exhausted");
    let listed = linked(&[("Lint", "fail", 12)]);
    let third = run("completed", 3);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            ("run view 12 --repo Azure/double --json", &third, 0),
            ("run view 12 --repo Azure/double --log-failed", MIRRORS, 0),
        ],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains(
            "#7: failed-ci: run 12 failed on infrastructure after 2 reruns, so a person looks\n"
        ),
        "{log}"
    );
    assert!(!case.called("gh run rerun"));
}

fn a_run_in_progress_waits() {
    let case = Case::new("in-progress");
    let listed = linked(&[("Test", "fail", 12)]);
    let running = run("in_progress", 1);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            ("run view 12 --repo Azure/double --json", &running, 0),
        ],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains("#7: failed-ci: waits for run 12 to end\n"),
        "{log}"
    );
    assert!(!case.called("gh run view 12 --repo Azure/double --log-failed"));
    assert!(!case.called("gh run rerun"));
}

fn a_cancelled_check_is_rerun_without_reading_its_log() {
    let case = Case::new("cancelled");
    let listed = linked(&[("Lint", "cancel", 12)]);
    let completed = run("completed", 1);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            ("run view 12 --repo Azure/double --json", &completed, 0),
            ("run rerun 12 --repo Azure/double --failed", "", 0),
        ],
    );
    let log = succeeds(&case.fix(&[]));
    assert!(log.contains("#7: failed-ci: reruns run 12"), "{log}");
    assert!(!case.called("gh run view 12 --repo Azure/double --log-failed"));
}

fn an_infrastructure_failure_beside_a_real_one_is_rerun_and_needs_a_fix() {
    let case = Case::new("mixed");
    let listed = linked(&[
        ("Lint", "fail", 12),
        ("Test", "fail", 13),
        ("Sign", "fail", 0),
    ]);
    let completed = run("completed", 1);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            ("run view 12 --repo Azure/double --json", &completed, 0),
            ("run view 12 --repo Azure/double --log-failed", MIRRORS, 0),
            ("run view 13 --repo Azure/double --json", &completed, 0),
            ("run view 13 --repo Azure/double --log-failed", FAILED, 0),
            ("run rerun 12 --repo Azure/double --failed", "", 0),
        ],
    );
    case.answer("copilot", &[("-p", "", 0)]);
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains(&format!(
            "#7: failed-ci: reruns run 12, which failed on infrastructure (Lint); \
             failed-ci (Sign, Test): starts an agent for {HEAD}\n"
        )),
        "{log}"
    );
    assert!(log.contains("#7: the agent run ended with exit"), "{log}");
    assert!(!case.called("gh run rerun 13"));
}

fn a_dry_run_reruns_nothing() {
    let case = Case::new("dry-run");
    let listed = linked(&[("Lint", "fail", 12)]);
    let completed = run("completed", 1);
    case.github(
        &[pull(7, false, QUIET)],
        &[
            ("pr checks 7 ", &listed, 1),
            ("run view 12 --repo Azure/double --json", &completed, 0),
            ("run view 12 --repo Azure/double --log-failed", MIRRORS, 0),
        ],
    );
    let log = succeeds(&case.fix(&["--dry-run"]));
    assert!(
        log.contains("#7: failed-ci: would rerun run 12 (Lint)\n"),
        "{log}"
    );
    assert!(!case.called("gh run rerun"));
}

fn conflicted() -> Value {
    let mut pulled = pull(7, false, QUIET);
    pulled["mergeable"] = json!("CONFLICTING");
    pulled
}

fn one_agent_run_per_head_and_work_without_the_denied_commands() {
    let case = Case::new("agent");
    case.github(&[conflicted()], &[]);
    case.answer("copilot", &[("-p", "", 0)]);
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains(&format!("#7: conflict: starts an agent for {HEAD}\n")),
        "{log}"
    );
    assert!(log.contains("#7: the agent run ended with exit"), "{log}");
    let runs: Vec<String> = case
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("copilot "))
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(runs[0].starts_with("copilot -p Fix pull request #7 in Azure/double."));
    for denied in ["--deny-tool=shell(gh api)", "--deny-tool=shell(gh auth)"] {
        assert!(runs[0].contains(denied), "{denied}");
    }
    assert_eq!(
        case.recorded(7),
        Some(vec![(HEAD.to_owned(), "conflict".to_owned(), NOW)])
    );
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains(&format!(
            "#7: conflict: an agent run tried {HEAD} already, so a person looks"
        )),
        "{log}"
    );
    let again = case
        .calls()
        .iter()
        .filter(|call| call.starts_with("copilot "))
        .count();
    assert_eq!(again, 1);
}

fn a_failed_ci_tried_at_the_head_reads_no_runs() {
    let case = Case::new("tried");
    let listed = linked(&[("Test", "fail", 12)]);
    case.github(&[pull(7, false, QUIET)], &[("pr checks 7 ", &listed, 1)]);
    case.record(7, &[(HEAD, "failed-ci", NOW - 600)]);
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains(&format!(
            "#7: failed-ci: an agent run tried {HEAD} already, so a person looks"
        )),
        "{log}"
    );
    assert!(!case.called("gh run"));
}

fn agent_runs_stop_at_the_cap_until_a_person_acts() {
    let case = Case::new("cap");
    let other = "0000000000000000000000000000000000000001";
    case.github(&[conflicted()], &[]);
    case.record(
        7,
        &[
            (other, "conflict", NOW - 1800),
            (BASE, "conflict", NOW - 1200),
        ],
    );
    case.record(9, &[(other, "conflict", NOW - 1800)]);
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains("#7: conflict: needs a person after 2 agent run(s)"),
        "{log}"
    );
    assert!(
        case.recorded(9).is_none(),
        "a closed pull request's runs are removed"
    );
    let mut pulled = conflicted();
    comment(
        &mut pulled,
        "reviewer",
        "MEMBER",
        "2027-01-15T07:55:00Z",
        "Try again.",
    );
    case.github(&[pulled], &[]);
    let log = succeeds(&case.fix(&[]));
    assert!(
        log.contains("#7: conflict: waits for 15 quiet minutes"),
        "{log}"
    );
    assert!(case.recorded(7).is_none(), "{log}");
    assert!(!case.called("copilot"));
}

fn an_agent_run_past_its_time_limit_is_stopped() {
    let case = Case::new("timeout");
    case.github(&[conflicted()], &[]);
    case.answer("copilot", &[("-p", "~60", 0)]);
    let log = succeeds(&case.fix_with(&[("FACTORY_RUNNER_MINUTE", "1")], &["--timeout", "1"]));
    assert!(
        log.contains("#7: the agent run ended with a stop after 1 minute\n"),
        "{log}"
    );
}

/// Creates a directory that didn't exist before, so the test removes only what it created.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn fresh_dir(name: &str) -> PathBuf {
    let base = format!("pr-fix-{}-{name}", std::process::id());
    for attempt in 0.. {
        let dir = env::temp_dir().join(format!("{base}-{attempt}"));
        match fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => panic!("cannot create {}: {error}", dir.display()),
        }
    }
    unreachable!("the attempts never end")
}

/// The folder that holds the copies of the fixer and the stand-ins for this run.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn programs() -> PathBuf {
    env::temp_dir().join(format!("pr-fix-{}-programs", std::process::id()))
}

fn exe(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// Creates [`programs`] and copies the built fixer and this binary, under each stand-in's name,
/// into it. It fails when the folder already exists rather than remove files that this run didn't
/// create.
fn copy_programs() -> io::Result<()> {
    let dir = programs();
    fs::create_dir(&dir)?;
    let this = env::current_exe()?;
    for name in STAND_INS {
        copy_executable(&this, &dir.join(exe(name)));
    }
    copy_executable(
        Path::new(env!("CARGO_BIN_EXE_pr-fix")),
        &dir.join(exe("pr-fix")),
    );
    Ok(())
}

fn main() -> ExitCode {
    if let Some(program) = stand_in() {
        return play(&program);
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(error) = copy_programs() {
        println!(
            "cannot prepare {}: {error}. Remove it if no test run is using it.",
            programs().display()
        );
        return ExitCode::FAILURE;
    }
    let code = harness::main(TESTS, &args);
    let _ = fs::remove_dir_all(programs());
    code
}

/// The stand-in this process was started as, if any.
fn stand_in() -> Option<String> {
    let exe = env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_str()?;
    STAND_INS.contains(&stem).then(|| stem.to_owned())
}

/// Plays `program`: records the call and answers.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn play(program: &str) -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let joined = env::args().skip(1).collect::<Vec<_>>().join(" ");
    let mut calls = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls"))
        .unwrap();
    writeln!(calls, "{program} {joined}").unwrap();
    let answers: Vec<(String, String, u8)> =
        serde_json::from_str(&fs::read_to_string(dir.join(format!("{program}.json"))).unwrap())
            .unwrap();
    let Some((_, output, code)) = answers
        .into_iter()
        .find(|(prefix, _, _)| joined.starts_with(prefix.as_str()))
    else {
        eprintln!("the stand-in {program} has no answer for `{joined}`");
        return ExitCode::from(9);
    };
    if let Some(seconds) = output.strip_prefix('~') {
        thread::sleep(Duration::from_secs(seconds.parse().unwrap()));
    } else if let Some(error) = output.strip_prefix('!') {
        io::stderr().write_all(error.as_bytes()).unwrap();
    } else {
        io::stdout().write_all(output.as_bytes()).unwrap();
    }
    ExitCode::from(code)
}
