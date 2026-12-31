//! The dispatcher reads GitHub only through two GitHub CLI calls and prints the queue as JSON.
//!
//! This test binary also plays GitHub CLI. Before any test starts, `main` copies it as `gh` into
//! a folder of its own, copies the built dispatcher beside it, and each test runs that copy with
//! the folder as its only `PATH` entry. On Windows, Rust looks for a program in the running
//! program's own folder before the system folders and `PATH`; elsewhere, it searches only `PATH`.
//! Either way the stand-in is the first `gh` the dispatcher finds, never one installed on the
//! host. Started as `gh`, the binary records the call in the folder that
//! `PR_DISPATCH_TEST_ANSWERS` names and answers from files that the test wrote there instead of
//! calling GitHub. A plain harness lets one binary be both the tests and the stand-in.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
#[expect(dead_code, reason = "these tests report a failed copy themselves")]
#[path = "../../../../xtask/tests/support/executable_copy.rs"]
mod executable_copy;
#[path = "../../../runner/tests/shared/harness.rs"]
mod harness;
#[expect(dead_code, reason = "these tests let the guard remove its folder")]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
    thread,
    time::Duration,
};

/// Names the test's folder, where the stand-in finds its answers and records its calls.
const ANSWERS: &str = "PR_DISPATCH_TEST_ANSWERS";

const LOGIN_CALL: &str = "GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 [api] [graphql] [--hostname] [github.com] [-f] [query=query { viewer { login } }]";

const PULLS_CALL: &str = "GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 [pr] [list] [--repo] [github.com/Azure/double] [--state] [open] [--limit] [100] [--json] [author,headRefOid,isDraft,number,statusCheckRollup]";

const ISOLATED_QUEUE_TEST: &str = "--isolated-queue-write-test";

/// A directory that holds the stand-in `gh`, its answers, and its call log.
struct GitHub {
    dir: PathBuf,
}

impl GitHub {
    fn new(name: &str) -> Self {
        let dir = fresh_dir(name);
        let github = Self { dir };
        github.answer("api", r#"{"data":{"viewer":{"login":"reviewer"}}}"#);
        github.answer("pr", "[]");
        github
    }

    fn answer(&self, command: &str, json: &str) {
        fs::write(self.dir.join(format!("{command}.json")), json).unwrap();
    }

    fn fail(&self, command: &str) {
        fs::write(self.dir.join(format!("{command}.exit")), "4").unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        dispatcher(&self.dir).args(args).output().unwrap()
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for GitHub {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Creates a directory that didn't exist before, so the test removes only what it created.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn fresh_dir(name: &str) -> PathBuf {
    let base = format!("pr-dispatch-{}-{name}", std::process::id());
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

/// The folder that holds the copies of the dispatcher and the stand-in `gh` for this run.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn programs() -> PathBuf {
    env::temp_dir().join(format!("pr-dispatch-{}-programs", std::process::id()))
}

/// Creates [`programs`] and copies the built dispatcher and this binary, as `gh`, into it. `main`
/// calls it before any test starts. Dropping what it returns removes the folder, also when the
/// run panics.
fn copy_programs() -> io::Result<Scratch> {
    copy_programs_into(programs(), Path::new(env!("CARGO_BIN_EXE_pr-dispatch")))
}

/// Creates `dir` and copies this binary, as `gh`, and then `dispatcher` into it. It fails when
/// the folder already exists rather than remove files that this run didn't create. When a copy
/// fails, the folder is removed again.
fn copy_programs_into(dir: PathBuf, dispatcher: &Path) -> io::Result<Scratch> {
    fs::create_dir(&dir)?;
    let created = Scratch(dir);
    let exe = |name: &str| created.path(&format!("{name}{}", env::consts::EXE_SUFFIX));
    executable_copy::try_copy_executable(&env::current_exe()?, &exe("gh"))?;
    executable_copy::try_copy_executable(dispatcher, &exe("pr-dispatch"))?;
    Ok(created)
}

/// The copy of the dispatcher, with [`programs`] as its only `PATH` folder, the test's folder
/// `answers` for the stand-in, and the GitHub CLI settings it should set removed from its
/// environment.
fn dispatcher(answers: &Path) -> Command {
    let dir = programs();
    let mut command = Command::new(dir.join(format!("pr-dispatch{}", env::consts::EXE_SUFFIX)));
    command
        .env("PATH", &dir)
        .env(ANSWERS, answers)
        .env_remove("GH_PROMPT_DISABLED")
        .env_remove("GH_TELEMETRY");
    command
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn the_queue_comes_from_the_login_and_the_open_pull_requests_with_only_those_two_reads() {
    let github = GitHub::new("queue");
    let head = |number: u32| format!("{number:040x}");
    github.answer(
        "pr",
        &format!(
            r#"[
              {{"number":1,"isDraft":false,"author":{{"login":"contributor"}},"headRefOid":"{}",
                "statusCheckRollup":[{{"status":"COMPLETED","conclusion":"SUCCESS"}}]}},
              {{"number":2,"isDraft":false,"author":{{"login":"contributor"}},"headRefOid":"{}",
                "statusCheckRollup":[{{"state":"FAILURE"}}]}},
              {{"number":3,"isDraft":false,"author":{{"login":"Reviewer"}},"headRefOid":"{}",
                "statusCheckRollup":[{{"state":"SUCCESS"}}]}},
              {{"number":4,"isDraft":true,"author":{{"login":"contributor"}},"headRefOid":"{}",
                "statusCheckRollup":[{{"state":"SUCCESS"}}]}}
            ]"#,
            head(1),
            head(2),
            head(3),
            head(4)
        ),
    );
    let out = github.run(&[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!(
            "[{{\"number\":1,\"head\":\"{}\",\"checks\":\"passed\"}},{{\"number\":2,\"head\":\"{}\",\"checks\":\"failed\"}}]\n",
            head(1),
            head(2)
        )
    );
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

fn an_empty_queue_prints_an_empty_json_array() {
    let github = GitHub::new("empty");
    let out = github.run(&[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "[]\n");
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

fn an_argument_is_rejected_before_any_github_call() {
    let github = GitHub::new("arguments");
    for args in [&["--repo", "example/project"][..], &["example/project"]] {
        let out = github.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(text(&out.stdout), "", "{args:?}");
        assert_eq!(
            text(&out.stderr),
            "usage: pr-dispatch [--waiting | --triage-report WAITING SORTED CONFIRMED]\n",
            "{args:?}"
        );
    }
    assert_eq!(github.calls(), [""; 0]);
}

fn a_failed_login_read_stops_with_an_error_and_no_queue() {
    let github = GitHub::new("login-fails");
    github.fail("api");
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), "GitHub CLI failed with exit code 4.\n");
    assert_eq!(github.calls(), [LOGIN_CALL]);
}

fn a_failed_pull_request_read_stops_with_an_error_and_no_queue() {
    let github = GitHub::new("list-fails");
    github.fail("pr");
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), "GitHub CLI failed with exit code 4.\n");
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

fn a_missing_login_stops_with_an_error_before_reading_pull_requests() {
    let github = GitHub::new("no-login");
    github.answer("api", r#"{"data":{"viewer":{"login":""}}}"#);
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(
        text(&out.stderr),
        "GitHub did not return the signed-in login.\n"
    );
    assert_eq!(github.calls(), [LOGIN_CALL]);
}

fn output_that_isnt_json_stops_with_an_error_and_no_queue() {
    let github = GitHub::new("not-json");
    github.answer("pr", "not json");
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let stderr = text(&out.stderr);
    assert!(
        stderr.starts_with("GitHub CLI returned unexpected JSON: "),
        "{stderr}"
    );
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

fn the_programs_folder_is_never_reused() {
    let dir = programs();
    let before: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    let error = copy_programs().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    let after: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(after, before);
}

/// A program that can't be copied is an error that names both paths, which `main` reports. It
/// doesn't panic.
fn a_failed_copy_is_an_error_that_names_both_paths() {
    let dir = Scratch::new("pr-dispatch", "failed-copy");
    let (from, to) = (dir.path("missing"), dir.path("copy"));
    let error = executable_copy::try_copy_executable(&from, &to).unwrap_err();
    let message = error.to_string();
    assert!(message.contains(&from.display().to_string()), "{message}");
    assert!(message.contains(&to.display().to_string()), "{message}");
    assert!(!to.exists());
}

/// When the second copy fails, the folder that already holds `gh` is removed again.
fn a_failed_dispatcher_copy_removes_the_new_programs_folder() {
    let parent = Scratch::new("pr-dispatch", "failed-dispatcher-copy");
    let dir = parent.path("programs");
    let gh = dir.join(format!("gh{}", env::consts::EXE_SUFFIX));

    // With a dispatcher to copy, the same call creates the folder and both copies.
    let built = Path::new(env!("CARGO_BIN_EXE_pr-dispatch"));
    let created = copy_programs_into(dir.clone(), built).unwrap();
    assert!(gh.is_file());
    drop(created);
    assert!(!dir.exists());

    // Only the dispatcher differs, so the copy of `gh` succeeds and the second copy fails.
    let missing = parent.path("no-dispatcher");
    let error = copy_programs_into(dir.clone(), &missing).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains(&missing.display().to_string()),
        "{message}"
    );
    assert!(!dir.exists());
    assert!(parent.as_ref().is_dir());
}

fn a_queue_that_cant_be_written_stops_with_an_error() {
    // A concurrent spawn can inherit a pipe reader until close-on-exec takes effect.
    let out = Command::new(env::current_exe().unwrap())
        .arg(ISOLATED_QUEUE_TEST)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
}

fn check_unwritable_queue() {
    let github = GitHub::new("closed-output");
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let out = dispatcher(&github.dir).stdout(writer).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.starts_with("cannot write the queue: "), "{stderr}");
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

fn a_warning_that_cant_be_written_still_leaves_the_queue() {
    let github = GitHub::new("closed-error");
    github.answer("pr", &format!("[{}]", finished_pull(7, 100)));
    fs::write(github.dir.join("pr.hold"), "").unwrap();
    let mut child = dispatcher(&github.dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stderr.take());
    fs::write(github.dir.join("pr.release"), "").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "[]\n");
    assert_eq!(github.calls(), [LOGIN_CALL, PULLS_CALL]);
}

/// A pull request from another author whose head has `checks` successful checks.
fn finished_pull(number: u32, checks: usize) -> String {
    let check = r#"{"status":"COMPLETED","conclusion":"SUCCESS"}"#;
    format!(
        r#"{{"number":{number},"isDraft":false,"author":{{"login":"contributor"}},"headRefOid":"{number:040x}","statusCheckRollup":[{}]}}"#,
        vec![check; checks].join(",")
    )
}

fn a_full_window_of_pull_requests_is_warned_about_beside_the_queue() {
    let github = GitHub::new("full-window");
    let pulls: Vec<String> = (1..=100).map(|number| finished_pull(number, 1)).collect();
    github.answer("pr", &format!("[{}]", pulls.join(",")));
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(0));
    let queue: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(queue.len(), 100);
    assert_eq!(
        text(&out.stderr),
        "warning: the command reads at most 100 open pull requests, so older pull requests may be missing from the queue.\n"
    );
}

fn a_head_skipped_at_the_check_limit_is_warned_about_beside_the_queue() {
    let github = GitHub::new("check-limit");
    github.answer(
        "pr",
        &format!("[{},{}]", finished_pull(7, 100), finished_pull(8, 99)),
    );
    let out = github.run(&[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout),
        format!(
            "[{{\"number\":8,\"head\":\"{:040x}\",\"checks\":\"passed\"}}]\n",
            8
        )
    );
    assert_eq!(
        text(&out.stderr),
        "warning: pull request #7 has 100 or more checks, the most GitHub CLI reports, so it isn't in the queue.\n"
    );
}

const WAITING_CALL: &str = "GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 [pr] [list] [--repo] [github.com/Azure/double] [--state] [open] [--limit] [100] [--json] [author,baseRefName,body,comments,headRefName,headRefOid,isDraft,labels,number,reviewDecision,reviews,title]";

/// Only the pull requests that ask for a person wait, and what a maintainer wrote on the others
/// stays as context.
fn the_waiting_list_holds_only_pull_requests_that_ask_for_a_person() {
    let github = GitHub::new("waiting");
    let pull = |number: u32, draft: bool, decision: &str, body: &str| {
        let labels = if number == 6 {
            r#"{"name":"needs human review"}"#
        } else {
            ""
        };
        format!(
            r#"{{"number":{number},"title":"t","body":"d","author":{{"login":"contributor"}},"labels":[{labels}],
                "headRefName":"h","headRefOid":"{number:040x}","baseRefName":"main",
                "isDraft":{draft},"reviewDecision":"{decision}","reviews":[],
                "comments":[{{"id":"c{number}","author":{{"login":"keeper"}},
                    "authorAssociation":"MEMBER","body":"{body}","createdAt":"2030-01-01T00:00:00Z"}}]}}"#
        )
    };
    let asks = "### Contribution review: ready for maintainer review";
    let pulls = [
        pull(1, false, "REVIEW_REQUIRED", asks),
        pull(2, false, "", "Human review required: pick a name."),
        pull(3, true, "", asks),
        pull(4, false, "APPROVED", "Keep the name."),
        pull(5, false, "", "### Contribution review: changes needed"),
        pull(6, false, "APPROVED", "Keep the name."),
        pull(
            7,
            false,
            "",
            "### Contribution review: changes needed\\n⚠️ **A maintainer needs to review this PR.**",
        ),
        pull(
            8,
            false,
            "",
            "### Contribution review: changes needed\\n| ⚠️ **A maintainer needs to review this PR.** |",
        ),
    ];
    github.answer("pr", &format!("[{}]", pulls.join(",")));
    github.answer("permission-keeper", r#"{"permission":"write"}"#);
    let out = github.run(&["--waiting"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let numbers = |name: &str| -> Vec<u64> {
        list[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["number"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(numbers("items"), [1, 2, 6, 7]);
    assert_eq!(numbers("context"), [4]);
    assert_eq!(github.calls(), [WAITING_CALL, &permission_call("keeper")]);
}

/// Reports posted as reviews are ordered by when they were submitted: the latest one decides
/// whether the pull request waits, and it's the only report the list keeps.
fn the_latest_contribution_review_decides_whether_a_pull_request_waits() {
    let github = GitHub::new("reviews");
    let remark = |id: &str, login: &str, association: &str, field: &str, day: u32, body: &str| {
        serde_json::json!({ "id": id, "author": { "login": login },
            "authorAssociation": association, "body": body,
            field: format!("2030-01-0{day}T00:00:00Z") })
    };
    let review = |id: &str, day: u32, result: &str| {
        let body = format!("### Contribution review: {result}\r\n\r\nDetails.");
        remark(id, "bot", "NONE", "submittedAt", day, &body)
    };
    let kept =
        |id: &str, day: u32| remark(id, "keeper", "MEMBER", "createdAt", day, "Keep the name.");
    let pull = |number: u32, comments: Vec<serde_json::Value>, reviews: [serde_json::Value; 2]| {
        serde_json::json!({ "number": number, "title": "t", "body": "d",
            "author": { "login": "contributor" }, "labels": [], "headRefName": "h",
            "headRefOid": format!("{number:040x}"), "baseRefName": "main", "isDraft": false,
            "reviewDecision": "", "comments": comments, "reviews": reviews })
    };
    let pulls = serde_json::json!([
        pull(
            1,
            vec![kept("c1", 3)],
            [
                review("r1-new", 2, "no problems found"),
                review("r1-old", 1, "ready for maintainer review"),
            ],
        ),
        pull(
            2,
            vec![
                kept("c2", 3),
                remark("c2-other", "passer", "NONE", "createdAt", 4, "Nice."),
            ],
            [
                review("r2-new", 2, "ready for maintainer review"),
                review("r2-old", 1, "no problems found"),
            ],
        ),
        // A line that only starts like a report isn't one, so the earlier report still stands.
        pull(
            3,
            vec![remark(
                "c3",
                "passer",
                "NONE",
                "createdAt",
                3,
                "Contribution review: no problems found\n### Contribution review: pending",
            )],
            [
                review("r3-old", 1, "changes needed"),
                review("r3-new", 2, "ready for maintainer review"),
            ],
        ),
    ]);
    github.answer("pr", &pulls.to_string());
    github.answer("permission-keeper", r#"{"permission":"write"}"#);
    let out = github.run(&["--waiting"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let entries = |name: &str| -> Vec<(u64, Vec<String>)> {
        list[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                let ids = item["entries"].as_array().unwrap().iter();
                (
                    item["number"].as_u64().unwrap(),
                    ids.map(|entry| entry["id"].as_str().unwrap().to_owned())
                        .collect(),
                )
            })
            .collect()
    };
    let ids = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        entries("items"),
        [(2, ids(&["r2-new", "c2"])), (3, ids(&["r3-new"]))]
    );
    assert_eq!(entries("context"), [(1, ids(&["c1"]))]);
}

/// A question shared by a stack is open on each pull request it names, so none of them is
/// reported as ready to lose its label.
fn a_decision_stays_open_on_every_pull_request_that_waits_for_it() {
    let github = GitHub::new("shared-question");
    let write = |name: &str, json: &str| {
        let path = github.dir.join(name);
        fs::write(&path, json).unwrap();
        path.display().to_string()
    };
    let waiting = write(
        "waiting",
        r#"{"repository":"Azure/double","items":[{"number":1,"labelled":true},{"number":2,"labelled":true}],"context":[]}"#,
    );
    let sorted = write(
        "sorted",
        r#"{"items":[
            {"id":1,"pull_request":1,"also_waiting":[2],"head":"h","question":"Which name?",
                "outcome":"human","reason":"r","citation":"docs/a.md"},
            {"id":2,"pull_request":2,"head":"h","question":"Fix the typo.",
                "outcome":"fix","reason":"r","citation":"docs/a.md"}]}"#,
    );
    let confirmed = write(
        "confirmed",
        r#"{"verdicts":[{"id":2,"agrees":true,"reason":"yes"}]}"#,
    );
    let out = github.run(&["--triage-report", &waiting, &sorted, &confirmed]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let body = report["report"].as_str().unwrap();
    assert!(body.contains("| #1 | yes | Which name? |"), "{body}");
    assert!(body.contains("| #2 | yes | Which name? |"), "{body}");
    assert_eq!(report["human"], 1);
}

/// A question that tags a maintainer keeps even a draft or approved pull request waiting until a
/// maintainer it tags writes, with or without words. Quoted, coded, team, and link text ask
/// nothing, and the maintainers are read once.
fn an_unanswered_question_to_a_maintainer_waits() {
    let github = GitHub::new("tagged");
    let comment = |id: &str, login: &str, day: u32, body: &str| {
        serde_json::json!({ "id": id, "author": { "login": login }, "authorAssociation": "NONE",
            "body": body, "createdAt": format!("2030-01-0{day}T00:00:00Z") })
    };
    let pull = |number: u32, comments: Vec<serde_json::Value>| {
        serde_json::json!({ "number": number, "title": "t", "body": "d",
            "author": { "login": "keeper" }, "labels": [], "headRefName": "h",
            "headRefOid": format!("{number:040x}"), "baseRefName": "main", "isDraft": true,
            "reviewDecision": "APPROVED", "comments": comments, "reviews": [] })
    };
    let ask = |id: &str, body: &str| comment(id, "passer", 1, body);
    let pulls = serde_json::json!([
        pull(1, vec![ask("c1", "@Keeper this needs you.\n\nWhich name?")]),
        pull(
            2,
            vec![
                ask("c2", "@keeper, which name?"),
                comment("r2", "keeper", 2, "")
            ]
        ),
        pull(
            3,
            vec![ask("c3", "> @keeper which name?\n\nSee `@keeper?`.")]
        ),
        pull(
            4,
            vec![ask(
                "c4",
                "```\n@keeper which?\n```\n@Azure/keeper a@keeper ok?"
            )]
        ),
        pull(5, vec![ask("c5", "@keeper done: https://x.test/?q=1")]),
        pull(6, vec![ask("c6", "@stranger, which name?")]),
        pull(7, vec![comment("c7", "keeper", 1, "@keeper which name?")]),
        // An agent's report or the watcher's marker from the maintainer's account answers nothing.
        pull(
            8,
            vec![
                ask("c8", "@Azure/double, which name?"),
                comment("r8", "keeper", 2, "### Contribution review: changes needed"),
                comment("m8", "keeper", 3, "<!-- pr-watch {} -->"),
            ]
        ),
    ]);
    github.answer("pr", &pulls.to_string());
    github.answer("collaborators", r#"[{"login":"keeper"}]"#);
    let out = github.run(&["--waiting"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{list}");
    assert_eq!(items[0]["number"], 1);
    assert_eq!(items[1]["number"], 8);
    assert_eq!(items[0]["entries"][0]["id"], "c1");
    assert_eq!(
        github.calls(),
        [
            WAITING_CALL,
            "GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 [api] [repos/Azure/double/collaborators?permission=push&per_page=100] [--hostname] [github.com]",
        ]
    );
}

fn permission_call(login: &str) -> String {
    format!(
        "GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 [api] [repos/Azure/double/collaborators/{login}/permission] [--hostname] [github.com]"
    )
}

/// A `MEMBER` of the organization without write access isn't a maintainer, an author with no
/// association isn't looked up, and a failed lookup stops the command.
fn only_an_author_with_write_access_is_a_maintainer() {
    let github = GitHub::new("access");
    let comments: Vec<String> = [
        ("keeper", "MEMBER"),
        ("reader", "MEMBER"),
        ("outsider", "CONTRIBUTOR"),
        ("admin", "COLLABORATOR"),
        ("keeper", "MEMBER"),
    ]
    .iter()
    .enumerate()
    .map(|(id, (login, association))| {
        format!(
            r#"{{"id":"c{id}","author":{{"login":"{login}"}},"authorAssociation":"{association}",
                "body":"Human review required","createdAt":"2030-01-0{}T00:00:00Z"}}"#,
            id + 1
        )
    })
    .collect();
    github.answer(
        "pr",
        &format!(
            r#"[{{"number":1,"title":"t","body":"d","author":{{"login":"contributor"}},"labels":[],
                "headRefName":"h","headRefOid":"{1:040x}","baseRefName":"main","isDraft":false,
                "reviewDecision":"","reviews":[],"comments":[{0}]}}]"#,
            comments.join(","),
            1
        ),
    );
    for (login, permission) in [
        ("keeper", "write"),
        ("reader", "read"),
        ("outsider", "write"),
        ("admin", "admin"),
    ] {
        github.answer(
            &format!("permission-{login}"),
            &format!(r#"{{"permission":"{permission}"}}"#),
        );
    }
    let out = github.run(&["--waiting"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let maintainers: Vec<bool> = list["items"][0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["maintainer"].as_bool().unwrap())
        .collect();
    assert_eq!(maintainers, [true, false, false, true, true]);
    assert_eq!(
        github.calls(),
        [
            WAITING_CALL.to_owned(),
            permission_call("keeper"),
            permission_call("reader"),
            permission_call("admin"),
        ]
    );

    github.fail("permission-reader");
    let out = github.run(&["--waiting"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), "GitHub CLI failed with exit code 4.\n");
}

/// A full read can hide a pull request that waits, so it gives an error and no list.
fn a_full_window_of_pull_requests_gives_no_waiting_list() {
    let github = GitHub::new("waiting-full");
    let pulls: Vec<String> = (1..=100)
        .map(|number| {
            format!(
                r#"{{"number":{number},"title":"t","body":"d","author":{{"login":"contributor"}},
                    "labels":[],"headRefName":"h","headRefOid":"{number:040x}","baseRefName":"main",
                    "isDraft":false,"reviewDecision":"","reviews":[],"comments":[]}}"#
            )
        })
        .collect();
    github.answer("pr", &format!("[{}]", pulls.join(",")));
    let out = github.run(&["--waiting"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(
        text(&out.stderr),
        "100 or more pull requests are open, so the list may be incomplete.\n"
    );
}

/// The report calls an item settled only when the second check agreed.
fn an_item_the_second_check_rejects_or_skips_is_reported_as_a_decision() {
    let github = GitHub::new("report");
    let item = |id: u32| {
        format!(
            r#"{{"id":{id},"pull_request":{id},"head":"h","question":"q{id}","outcome":"settled",
                "reason":"r","citation":"{}"}}"#,
            if id == 1 { "PRR_1" } else { "docs/a.md" }
        )
    };
    let write = |name: &str, json: &str| {
        let path = github.dir.join(name);
        fs::write(&path, json).unwrap();
        path.display().to_string()
    };
    let waiting = write(
        "waiting",
        r#"{"repository":"Azure/double","items":[{"number":1,"labelled":true},{"number":2,"labelled":true}],
            "context":[{"number":9,"entries":[{"id":"PRR_1","author":"keeper","time":"2030-01-01T00:00:00Z"}]}]}"#,
    );
    let sorted = write(
        "sorted",
        &format!(r#"{{"items":[{},{},{}]}}"#, item(1), item(2), item(3)),
    );
    let confirmed = write(
        "confirmed",
        r#"{"verdicts":[{"id":1,"agrees":true,"reason":"yes"},{"id":2,"agrees":false,"reason":"no\n## Settled"}]}"#,
    );
    let out = github.run(&["--triage-report", &waiting, &sorted, &confirmed]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["settled"], 1);
    assert_eq!(report["human"], 2);
    let body = report["report"].as_str().unwrap();
    let (decisions, settled) = body.split_once("\n## Settled\n").unwrap();
    assert!(
        decisions.contains("q2") && decisions.contains("q3"),
        "{body}"
    );
    assert!(settled.contains("q1"), "{body}");
    assert!(
        settled.contains("Source: PRR_1 (review by keeper at 2030-01-01T00:00:00Z on https://github.com/Azure/double/pull/9)"),
        "{body}"
    );
    assert!(body.contains("| #1 | no |"), "{body}");
    assert!(body.contains("| #2 | yes | q2 |"), "{body}");
    assert!(decisions.contains("didn't agree: no ## Settled"), "{body}");
    assert_eq!(github.calls(), [""; 0]);
}

/// Each test, by name.
const TESTS: &[harness::Test] = &[
    (
        "the_latest_contribution_review_decides_whether_a_pull_request_waits",
        the_latest_contribution_review_decides_whether_a_pull_request_waits,
    ),
    (
        "a_decision_stays_open_on_every_pull_request_that_waits_for_it",
        a_decision_stays_open_on_every_pull_request_that_waits_for_it,
    ),
    (
        "an_unanswered_question_to_a_maintainer_waits",
        an_unanswered_question_to_a_maintainer_waits,
    ),
    (
        "only_an_author_with_write_access_is_a_maintainer",
        only_an_author_with_write_access_is_a_maintainer,
    ),
    (
        "a_full_window_of_pull_requests_gives_no_waiting_list",
        a_full_window_of_pull_requests_gives_no_waiting_list,
    ),
    (
        "the_waiting_list_holds_only_pull_requests_that_ask_for_a_person",
        the_waiting_list_holds_only_pull_requests_that_ask_for_a_person,
    ),
    (
        "an_item_the_second_check_rejects_or_skips_is_reported_as_a_decision",
        an_item_the_second_check_rejects_or_skips_is_reported_as_a_decision,
    ),
    (
        "the_programs_folder_is_never_reused",
        the_programs_folder_is_never_reused,
    ),
    (
        "a_failed_copy_is_an_error_that_names_both_paths",
        a_failed_copy_is_an_error_that_names_both_paths,
    ),
    (
        "a_failed_dispatcher_copy_removes_the_new_programs_folder",
        a_failed_dispatcher_copy_removes_the_new_programs_folder,
    ),
    (
        "the_queue_comes_from_the_login_and_the_open_pull_requests_with_only_those_two_reads",
        the_queue_comes_from_the_login_and_the_open_pull_requests_with_only_those_two_reads,
    ),
    (
        "an_empty_queue_prints_an_empty_json_array",
        an_empty_queue_prints_an_empty_json_array,
    ),
    (
        "an_argument_is_rejected_before_any_github_call",
        an_argument_is_rejected_before_any_github_call,
    ),
    (
        "a_failed_login_read_stops_with_an_error_and_no_queue",
        a_failed_login_read_stops_with_an_error_and_no_queue,
    ),
    (
        "a_failed_pull_request_read_stops_with_an_error_and_no_queue",
        a_failed_pull_request_read_stops_with_an_error_and_no_queue,
    ),
    (
        "a_missing_login_stops_with_an_error_before_reading_pull_requests",
        a_missing_login_stops_with_an_error_before_reading_pull_requests,
    ),
    (
        "output_that_isnt_json_stops_with_an_error_and_no_queue",
        output_that_isnt_json_stops_with_an_error_and_no_queue,
    ),
    (
        "a_full_window_of_pull_requests_is_warned_about_beside_the_queue",
        a_full_window_of_pull_requests_is_warned_about_beside_the_queue,
    ),
    (
        "a_head_skipped_at_the_check_limit_is_warned_about_beside_the_queue",
        a_head_skipped_at_the_check_limit_is_warned_about_beside_the_queue,
    ),
    (
        "a_warning_that_cant_be_written_still_leaves_the_queue",
        a_warning_that_cant_be_written_still_leaves_the_queue,
    ),
    (
        "a_queue_that_cant_be_written_stops_with_an_error",
        a_queue_that_cant_be_written_stops_with_an_error,
    ),
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    if started_as_gh() {
        return gh();
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let _programs = match copy_programs() {
        Ok(created) => created,
        Err(error) => {
            println!(
                "cannot prepare {}: {error}. Remove it if no test run is using it.",
                programs().display()
            );
            return ExitCode::FAILURE;
        }
    };
    if args == [ISOLATED_QUEUE_TEST] {
        harness::main(&[("queue write", check_unwritable_queue)], &[])
    } else {
        harness::main(TESTS, &args)
    }
}

/// Whether this process was started under the name `gh`.
fn started_as_gh() -> bool {
    env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "gh")
}

/// Plays GitHub CLI: appends the call and the values of `GH_PROMPT_DISABLED` and `GH_TELEMETRY`
/// to `calls` in the folder that [`ANSWERS`] names, prints `<command>.json`, and exits with the code in `<command>.exit`,
/// or 0. When `<command>.hold` exists, it waits for `<command>.release` before it answers. The
/// command of a permission read is `permission-<login>`, and of the maintainer list
/// `collaborators`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn gh() -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let dir = dir.as_path();
    let args: Vec<String> = env::args().skip(1).collect();
    let prompts = env::var("GH_PROMPT_DISABLED").unwrap_or_default();
    let telemetry = env::var("GH_TELEMETRY").unwrap_or_default();
    let mut line = format!("GH_PROMPT_DISABLED={prompts} GH_TELEMETRY={telemetry}");
    for arg in &args {
        line.push_str(" [");
        line.push_str(arg);
        line.push(']');
    }
    let mut calls = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls"))
        .unwrap();
    writeln!(calls, "{line}").unwrap();
    let permission = args
        .get(1)
        .and_then(|path| path.strip_prefix("repos/Azure/double/collaborators/"))
        .and_then(|rest| rest.strip_suffix("/permission"))
        .map(|login| format!("permission-{login}"));
    let collaborators = args
        .get(1)
        .filter(|path| path.starts_with("repos/Azure/double/collaborators?"))
        .map(|_| "collaborators".to_owned());
    let command = permission
        .or(collaborators)
        .unwrap_or_else(|| args[0].clone());
    if dir.join(format!("{command}.hold")).exists() {
        wait_for(&dir.join(format!("{command}.release")));
    }
    let answer = fs::read(dir.join(format!("{command}.json"))).unwrap();
    io::stdout().write_all(&answer).unwrap();
    let code = fs::read_to_string(dir.join(format!("{command}.exit")))
        .map_or(0, |code| code.trim().parse().unwrap());
    ExitCode::from(code)
}

/// Waits until `file` exists, checking every 10 milliseconds for at most a minute.
fn wait_for(file: &Path) {
    for _ in 0..6000 {
        if file.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{} never appeared", file.display());
}
