//! The fixer reads the author's pull requests through GitHub CLI and starts one bounded agent run
//! for what each needs.
//!
//! This test binary also plays `gh`. Before any test starts, `main` copies it under that name into
//! a folder of its own, with the built fixer beside it, and each test runs that copy with the
//! folder first on `PATH` (see [`search_path`]). Started as a stand-in, the binary adds the call
//! to the file `calls` in the folder that `PR_FIX_TEST_ANSWERS` names and answers from `<program>.json` there:
//! a list of `[prefix, output, exit code]`, of which it uses the first whose prefix starts the
//! call's arguments joined by spaces. It writes the output to standard output, or to standard error,
//! without the mark, when it starts with `!`, and sleeps for the seconds after `~` when it starts with
//! that. It also plays the agents, Copilot and Claude Code. The fixer's clock is fixed at `NOW`.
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
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::Duration,
};

/// Names the test's folder, where the stand-ins find their answers and record their calls.
const ANSWERS: &str = "PR_FIX_TEST_ANSWERS";

/// The programs this binary plays.
const STAND_INS: [&str; 3] = ["gh", "copilot", "claude"];

/// The time the fixer's clock reads, 2027-01-15T08:00:00Z.
const NOW: u64 = 1_800_000_000;

/// An hour before [`NOW`], so a pull request committed then is quiet.
const QUIET: &str = "2027-01-15T07:00:00Z";

const HEAD: &str = "abc1230000000000000000000000000000000abc";
const BASE: &str = "def4560000000000000000000000000000000def";
const OTHER: &str = "0000000000000000000000000000000000000001";

const TESTS: &[harness::Test] = &[
    (
        "each_pull_request_gets_one_agent_run_for_what_it_needs",
        each_pull_request_gets_one_agent_run_for_what_it_needs,
    ),
    (
        "agent_runs_stop_at_the_cap_until_a_person_acts",
        agent_runs_stop_at_the_cap_until_a_person_acts,
    ),
    (
        "an_agent_run_past_its_time_limit_is_stopped",
        an_agent_run_past_its_time_limit_is_stopped,
    ),
    (
        "a_claude_run_may_not_merge_review_or_use_other_tools",
        a_claude_run_may_not_merge_review_or_use_other_tools,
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
    fn answer(&self, program: &str, answers: &[(String, String, u8)]) {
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
    /// page, and the checks of each `(number, output, exit code)` in `checks`, and each agent
    /// program end at once, or after `~SECONDS`, as `reply` says.
    fn github(&self, pulls: &[Value], checks: &[(u64, String, u8)], reply: &str) {
        let login = json!({ "data": { "viewer": { "login": "author" } } });
        let search = json!([{ "data": { "search": { "nodes": pulls } } }]);
        let mut answers = vec![
            (
                "api graphql --hostname github.com -f query=query { viewer".to_owned(),
                login.to_string(),
                0,
            ),
            (
                "api graphql --paginate --slurp".to_owned(),
                search.to_string(),
                0,
            ),
        ];
        for (number, output, code) in checks {
            answers.push((format!("pr checks {number} "), output.clone(), *code));
        }
        self.answer("gh", &answers);
        self.answer("copilot", &[("-p".to_owned(), reply.to_owned(), 0)]);
        self.answer("claude", &[("--print".to_owned(), reply.to_owned(), 0)]);
    }

    /// Runs the fixer once with the environment variables `vars`, `args`, and Copilot.
    fn fix(&self, vars: &[(&str, &str)], args: &[&str]) -> String {
        self.run(vars, args, "copilot")
    }

    /// Runs the fixer once with the environment variables `vars`, `args`, and `agent`.
    fn run(&self, vars: &[(&str, &str)], args: &[&str], agent: &str) -> String {
        let out = Command::new(programs().join(exe("pr-fix")))
            .current_dir(&self.dir)
            .env("PR_FIX_CLOCK", NOW.to_string())
            .env("PR_FIX_SEED", "7")
            .envs(vars.iter().copied())
            .args(["watch", "--once", "--state", "state"])
            .args(args)
            .args(["--", agent])
            .env("PATH", search_path())
            .env(ANSWERS, self.answers())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{log}");
        log
    }

    /// The calls of `program` that the stand-ins recorded, in order.
    fn calls(&self, program: &str) -> Vec<String> {
        fs::read_to_string(self.answers().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter_map(|call| call.strip_prefix(&format!("{program} ")).map(str::to_owned))
            .collect()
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

/// Open pull request `number` at [`HEAD`], mergeable, last committed at `at`, with the fields of
/// GitHub's GraphQL search that the fixer reads.
fn pull(number: u64, at: &str) -> Value {
    json!({
        "number": number,
        "isDraft": false,
        "headRefOid": HEAD,
        "mergeable": "MERGEABLE",
        "mergeStateStatus": "BLOCKED",
        "commits": { "nodes": [{ "commit": { "committedDate": at } }] },
        "comments": { "nodes": [] },
        "reviews": { "nodes": [] },
    })
}

/// Adds a comment by `login`, whose association with the repository is `association`, to `pull`,
/// or a review in `state` when there is one.
fn note(pull: &mut Value, login: &str, association: &str, state: Option<&str>, body: &str) {
    let mut note = json!({
        "body": body,
        "authorAssociation": association,
        "author": { "login": login },
    });
    let list = if let Some(state) = state {
        note["state"] = json!(state);
        note["submittedAt"] = json!("2027-01-15T07:10:00Z");
        "reviews"
    } else {
        note["createdAt"] = json!("2027-01-15T07:10:00Z");
        "comments"
    };
    pull[list]["nodes"].as_array_mut().unwrap().push(note);
}

/// A contribution report of [`HEAD`] whose result is `result`.
fn report(result: &str) -> String {
    format!(
        "### Contribution review: {result}\n\nReviewed head `{HEAD}` against base `{BASE}`.\n\n\
         ### What to fix\n\n| | Finding |\n|:-:|---|\n| ❌ | Fix it. |\n"
    )
}

/// The checks `(name, bucket)`, as `gh pr checks --json name,bucket` gives them.
fn checks(buckets: &[(&str, &str)]) -> String {
    let checks: Vec<Value> = buckets
        .iter()
        .map(|(name, bucket)| json!({ "name": name, "bucket": bucket }))
        .collect();
    Value::Array(checks).to_string()
}

/// A pull request, the checks `gh` gives for it as `(output, exit code)`, and the line the fixer
/// logs about it.
struct Row {
    pull: Value,
    checks: Option<(String, u8)>,
    line: Option<String>,
}

/// A row whose line says `HEAD` in place of the head.
fn row(pull: Value, checks: Option<(&str, u8)>, line: Option<&str>) -> Row {
    Row {
        pull,
        checks: checks.map(|(output, code)| (output.to_owned(), code)),
        line: line.map(|line| line.replace("HEAD", HEAD)),
    }
}

/// A pull request of each kind, which the fixer runs with `--skip 10`.
fn rows() -> Vec<Row> {
    let failed = checks(&[("Test", "fail"), ("Lint", "pass"), ("Docs", "cancel")]);
    let pending = checks(&[("Test", "pending"), ("Lint", "pass")]);
    let none = "!no checks reported on the 'dblock/topic' branch";
    let gate = format!(
        "Human review required\n\n{}",
        report("ready for maintainer review")
    );
    let mut conflict = pull(1, QUIET);
    conflict["mergeable"] = json!("CONFLICTING");
    let mut findings = pull(5, QUIET);
    note(
        &mut findings,
        "reviewer",
        "MEMBER",
        None,
        &report("changes needed"),
    );
    let mut forged = pull(6, QUIET);
    note(
        &mut forged,
        "stranger",
        "NONE",
        None,
        &report("changes needed"),
    );
    let mut gated = pull(7, QUIET);
    note(
        &mut gated,
        "maintainer",
        "MEMBER",
        Some("CHANGES_REQUESTED"),
        &gate,
    );
    let mut draft = pull(9, QUIET);
    draft["isDraft"] = json!(true);
    let passed = Some(("[]", 0));
    vec![
        row(conflict, None, Some("conflict: starts an agent for HEAD")),
        row(
            pull(2, QUIET),
            Some((&failed, 1)),
            Some("failed-ci (Test, Docs): starts an agent for HEAD"),
        ),
        row(pull(3, QUIET), Some((none, 1)), Some("ok")),
        row(pull(4, QUIET), Some((&pending, 8)), Some("ok")),
        row(findings, passed, Some("findings: starts an agent for HEAD")),
        row(forged, passed, Some("ok")),
        row(gated, passed, Some("ok")),
        row(
            pull(8, "2027-01-15T07:50:00Z"),
            Some((&failed, 1)),
            Some("failed-ci (Test, Docs): waits for 10 minutes of quiet"),
        ),
        row(draft, None, None),
        row(pull(10, QUIET), None, None),
    ]
}

fn each_pull_request_gets_one_agent_run_for_what_it_needs() {
    let case = Case::new("classify");
    let rows = rows();
    let pulls: Vec<Value> = rows.iter().map(|row| row.pull.clone()).collect();
    let answers: Vec<(u64, String, u8)> = rows
        .iter()
        .filter_map(|row| {
            let (output, code) = row.checks.clone()?;
            Some((row.pull["number"].as_u64().unwrap(), output, code))
        })
        .collect();
    case.github(&pulls, &answers, "");
    let log = case.fix(&[], &["--skip", "10"]);
    for row in &rows {
        let number = row.pull["number"].as_u64().unwrap();
        let said = match &row.line {
            Some(line) => log.contains(&format!("#{number}: {line}\n")),
            None => !log.contains(&format!("#{number}:")),
        };
        assert!(said, "#{number}: {log}");
    }
    let gh = case.calls("gh");
    assert!(!gh.iter().any(|call| call.starts_with("pr checks 1 ")));
    let runs = case.calls("copilot");
    let prompts: Vec<&str> = runs.iter().map(|run| &run[..27]).collect();
    assert_eq!(
        prompts,
        [
            "-p Fix pull request #1 in A",
            "-p Fix pull request #2 in A",
            "-p Fix pull request #5 in A"
        ]
    );
    for option in [
        "--allow-tool=shell --allow-tool=write",
        "--disable-builtin-mcps",
        "--max-ai-credits 500",
        "--deny-tool=shell(gh api)",
        "--deny-tool=shell(gh auth)",
    ] {
        assert!(runs[0].contains(option), "{option}: {}", runs[0]);
    }
    assert!(!runs[0].contains("--allow-all"), "{}", runs[0]);
    let conflict = (HEAD.to_owned(), "conflict".to_owned(), NOW);
    assert_eq!(case.recorded(1), Some(vec![conflict]));
    let log = case.fix(&[], &["--skip", "10"]);
    let tried =
        format!("#1: conflict: an agent run already tried head {HEAD}; it needs a person\n");
    assert!(log.contains(&tried), "{log}");
    assert_eq!(case.calls("copilot").len(), 3);
}

fn agent_runs_stop_at_the_cap_until_a_person_acts() {
    let case = Case::new("cap");
    let mut conflict = pull(7, QUIET);
    conflict["mergeable"] = json!("CONFLICTING");
    case.github(&[conflict.clone()], &[], "");
    case.record(
        7,
        &[
            (OTHER, "conflict", NOW - 1800),
            (BASE, "conflict", NOW - 1200),
        ],
    );
    case.record(9, &[(OTHER, "conflict", NOW - 1800)]);
    let log = case.fix(&[], &[]);
    assert!(
        log.contains(
            "#7: conflict: 2 agent run(s) since a person's latest activity; it needs a person"
        ),
        "{log}"
    );
    assert!(
        case.recorded(9).is_none(),
        "a closed pull request's runs are removed"
    );
    note(&mut conflict, "reviewer", "MEMBER", None, "Try again.");
    conflict["comments"]["nodes"][0]["createdAt"] = json!("2027-01-15T07:55:00Z");
    case.github(&[conflict], &[], "");
    let log = case.fix(&[], &[]);
    assert!(
        log.contains("#7: conflict: waits for 15 minutes of quiet"),
        "{log}"
    );
    assert!(case.recorded(7).is_none(), "{log}");
    assert_eq!(case.calls("copilot"), Vec::<String>::new());
}

fn an_agent_run_past_its_time_limit_is_stopped() {
    let case = Case::new("timeout");
    let mut conflict = pull(7, QUIET);
    conflict["mergeable"] = json!("CONFLICTING");
    case.github(&[conflict], &[], "~60");
    let log = case.fix(&[("FACTORY_RUNNER_MINUTE", "1")], &["--timeout", "1"]);
    assert!(
        log.contains("#7: the agent run ended with a stop after 1 minute\n"),
        "{log}"
    );
}

fn a_claude_run_may_not_merge_review_or_use_other_tools() {
    let case = Case::new("claude");
    let mut conflict = pull(7, QUIET);
    conflict["mergeable"] = json!("CONFLICTING");
    case.github(&[conflict], &[], "");
    let log = case.run(&[], &[], "claude");
    assert!(log.contains("#7: conflict: starts an agent"), "{log}");
    let runs = case.calls("claude");
    assert_eq!(runs.len(), 1, "{log}");
    for option in [
        "--safe-mode --strict-mcp-config --no-chrome --no-session-persistence --max-budget-usd 5.00",
        "--tools Read,Glob,Grep,Edit,Write,Bash --permission-mode bypassPermissions",
        "--disallowedTools Bash(gh pr merge:*) Bash(gh pr review:*) Bash(gh auth:*) Bash(gh api:*)",
        "Bash(gh workflow:*)",
    ] {
        assert!(runs[0].contains(option), "{option}: {}", runs[0]);
    }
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

/// The fixer's `PATH`: [`programs`] first, so the stand-ins answer. On Unix the system folders
/// follow it, because stopping an agent past its time limit runs `kill` by name, while Windows
/// runs `taskkill` from the system folder.
fn search_path() -> OsString {
    let mut folders = vec![programs()];
    if cfg!(unix) {
        folders.extend(["/bin", "/usr/bin"].map(PathBuf::from));
    }
    env::join_paths(folders).unwrap()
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
