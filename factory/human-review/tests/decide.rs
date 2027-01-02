//! Runs the built `human-review` against a stand-in for GitHub CLI.
//!
//! This test binary also plays GitHub CLI. Before any test starts, `main` copies it as `gh` into
//! a folder of its own, copies the built program beside it, and each test runs that copy with the
//! folder as its only `PATH` entry, so no test reaches a `gh` installed on the host. Started as
//! `gh`, the binary records the call in the folder that `HUMAN_REVIEW_TEST_ANSWERS` names and
//! answers from the file that the test wrote there instead of calling GitHub.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
#[expect(dead_code, reason = "these tests report a failed copy themselves")]
#[path = "../../../xtask/tests/support/executable_copy.rs"]
mod executable_copy;
#[path = "../../runner/tests/shared/harness.rs"]
mod harness;
#[expect(dead_code, reason = "these tests let the guard remove its folder")]
#[path = "../../../xtask/tests/support/scratch.rs"]
mod scratch;

use scratch::Scratch;
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
    thread,
    time::Duration,
};

/// Names the test's folder, where the stand-in finds its answers and records its calls.
const ANSWERS: &str = "HUMAN_REVIEW_TEST_ANSWERS";

/// Names the folder that holds the copied programs, for the tests of this process.
const PROGRAMS: &str = "human-review-programs";

const HEAD: &str = "1111111111111111111111111111111111111111";
const MOVED: &str = "2222222222222222222222222222222222222222";

/// The arguments of a decision on pull request 7 as [`pull`] describes it.
const READ: [&str; 6] = ["--head", HEAD, "--base", "main", "--merge-base", FORK];

/// The time the tests' clock starts at, in seconds since the Unix epoch.
const NOW: u64 = 1_000_000;
const DAY: u64 = 24 * 60 * 60;

/// Where the pull request's branch leaves its base branch.
const FORK: &str = "3333333333333333333333333333333333333333";

const OPEN: &str = "api graphql --paginate --slurp ";
const COMPARE: &str = "api repos/Azure/double/compare/";
const COMMENT: &str = "api -X POST repos/Azure/double/issues/7/comments ";
const PULL: &str = "api repos/Azure/double/pulls/7 ";
const REVIEWS: &str = "api --paginate --slurp repos/Azure/double/pulls/7/reviews ";
const SUBMIT: &str = "api -X POST repos/Azure/double/pulls/7/reviews ";
const DISMISS: &str = "api -X PUT repos/Azure/double/pulls/7/reviews/";
const UNLABEL: &str = "api -X DELETE repos/Azure/double/issues/7/labels/needs%20human%20review ";
const POSTED: &str = "https://github.com/Azure/double/pull/7#pullrequestreview-9";

const ANSWERED: &str = "https://github.com/Azure/double/pull/7#issuecomment-9";

const TESTS: &[harness::Test] = &[
    ("wait_lists_the_oldest_first", wait_lists_the_oldest_first),
    (
        "wait_leaves_out_drafts_and_own",
        wait_leaves_out_drafts_and_own,
    ),
    ("wait_leaves_out_dependabot", wait_leaves_out_dependabot),
    (
        "changes_a_person_asked_for_hide_only_that_head",
        changes_a_person_asked_for_hide_only_that_head,
    ),
    (
        "a_skipped_head_returns_after_a_day",
        a_skipped_head_returns_after_a_day,
    ),
    (
        "an_unreadable_skip_time_is_an_error",
        an_unreadable_skip_time_is_an_error,
    ),
    (
        "wait_looks_again_until_one_waits",
        wait_looks_again_until_one_waits,
    ),
    (
        "wait_tries_a_failed_login_again",
        wait_tries_a_failed_login_again,
    ),
    (
        "wait_puts_customers_and_blockers_first",
        wait_puts_customers_and_blockers_first,
    ),
    (
        "wait_brings_unanswered_questions",
        wait_brings_unanswered_questions,
    ),
    (
        "one_maintainers_answer_settles_a_question_to_the_team",
        one_maintainers_answer_settles_a_question_to_the_team,
    ),
    (
        "without_a_state_folder_it_uses_the_cache",
        without_a_state_folder_it_uses_the_cache,
    ),
    (
        "a_failed_comparison_hides_only_its_pull_request",
        a_failed_comparison_hides_only_its_pull_request,
    ),
    (
        "skipping_a_comment_for_good_never_brings_it_back",
        skipping_a_comment_for_good_never_brings_it_back,
    ),
    (
        "an_answer_is_a_comment_and_changes_nothing_else",
        an_answer_is_a_comment_and_changes_nothing_else,
    ),
    (
        "an_answer_that_fails_says_what_happened",
        an_answer_that_fails_says_what_happened,
    ),
    (
        "decisions_posted_at_once_keep_their_own_text",
        decisions_posted_at_once_keep_their_own_text,
    ),
    (
        "wait_once_reports_a_failed_look",
        wait_once_reports_a_failed_look,
    ),
    (
        "an_approval_removes_the_label",
        an_approval_removes_the_label,
    ),
    (
        "asking_for_changes_keeps_the_label_and_dismisses",
        asking_for_changes_keeps_the_label_and_dismisses,
    ),
    (
        "a_decision_that_doesnt_fit_isnt_posted",
        a_decision_that_doesnt_fit_isnt_posted,
    ),
    (
        "a_change_after_the_post_keeps_the_label",
        a_change_after_the_post_keeps_the_label,
    ),
    (
        "a_post_that_fails_may_have_arrived",
        a_post_that_fails_may_have_arrived,
    ),
    (
        "failures_after_the_post_name_each_missing_change",
        failures_after_the_post_name_each_missing_change,
    ),
    (
        "wrong_arguments_show_the_usage",
        wrong_arguments_show_the_usage,
    ),
];

/// A test's folder: the stand-in's answers and calls, the decision's text, and the state.
struct Case {
    dir: Scratch,
    /// The start of each call, the outputs that its first, second, and later calls get, the last
    /// one repeating, and the exit code.
    answers: Vec<(String, Vec<String>, u8)>,
}

impl Case {
    /// Pull request 7 waits for a person, is by `author`, and has no reviews. The signed-in
    /// login is `Person`.
    fn new(name: &str) -> Self {
        let dir = Scratch::new("human-review", name);
        fs::write(dir.path("decision.md"), "\nKeep the rule.\n").unwrap();
        let mut case = Self {
            dir,
            answers: Vec::new(),
        };
        let login = json!({ "data": { "viewer": { "login": "Person" } } });
        case.answer("api graphql", &[login], 0);
        case.answer(OPEN, &[open(&[labeled(7, HEAD)])], 0);
        case.answer(COMPARE, &[compare(FORK)], 0);
        case.answer("api --paginate", &[json!([[]])], 0);
        case.answer(PULL, &[pull(HEAD)], 0);
        case.answer(SUBMIT, &[json!({ "html_url": POSTED })], 0);
        case.answer(COMMENT, &[json!({ "html_url": ANSWERED })], 0);
        case.answer(DISMISS, &[json!({})], 0);
        case.answer(UNLABEL, &[json!([])], 0);
        case
    }

    /// Answers the calls that start with `call`, instead of any earlier answer to them.
    fn answer(&mut self, call: &str, outputs: &[Value], code: u8) {
        let outputs = outputs.iter().map(Value::to_string).collect();
        self.answers.insert(0, (call.to_owned(), outputs, code));
    }

    fn run_at(&self, now: u64, args: &[&str]) -> Output {
        self.command(now, args).output().unwrap()
    }

    fn command(&self, now: u64, args: &[&str]) -> Command {
        let mut command = self.without_state(now, args);
        command.arg("--state").arg(self.dir.path("state"));
        command
    }

    /// The command without `--state`, and without the variables that name a folder to use instead.
    fn without_state(&self, now: u64, args: &[&str]) -> Command {
        let answers = serde_json::to_string(&self.answers).unwrap();
        fs::write(self.dir.path("answers"), answers).unwrap();
        let mut command = Command::new(program("human-review"));
        command
            .args(args)
            .env("PATH", programs())
            .env_remove("XDG_CACHE_HOME")
            .env_remove("HOME")
            .env_remove("LOCALAPPDATA")
            .env(ANSWERS, &self.dir.0)
            .env("HUMAN_REVIEW_CLOCK", now.to_string())
            .env("HUMAN_REVIEW_SEED", "1");
        command
    }

    /// Runs `wait --once` at `now` and returns the numbers of the pull requests it printed.
    fn waiting_at(&self, now: u64) -> Vec<u64> {
        self.list_at(now)
            .iter()
            .map(|pull| pull["number"].as_u64().unwrap())
            .collect()
    }

    /// Runs `wait --once` at `now` and returns the pull requests it printed.
    fn list_at(&self, now: u64) -> Vec<Value> {
        let out = self.run_at(now, &["wait", "--once"]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// Posts `decision` on pull request 7 as [`READ`] describes it.
    fn post(&self, decision: &str, more: &[&str]) -> Output {
        let body = self.dir.path("decision.md");
        let body = body.to_str().unwrap();
        let mut args = vec!["post", "7", "--decision", decision];
        args.extend(READ);
        args.extend(["--body", body]);
        args.extend(more);
        self.run_at(NOW, &args)
    }

    /// The calls that changed something on GitHub.
    fn changes(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|call| call.starts_with("api -X"))
            .collect()
    }

    fn calls(&self) -> Vec<String> {
        calls(&self.dir.0)
    }

    /// The one request body that the stand-in received.
    fn sent(&self) -> Value {
        let sent = self.uploads();
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent[0].clone()
    }

    /// Every request body that the stand-in received, in the order it read them.
    fn uploads(&self) -> Vec<Value> {
        fs::read_to_string(self.dir.path("uploads"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

/// What the query for open pull requests returns: one page for each of `pulls`.
fn open(pulls: &[Value]) -> Value {
    let page = |nodes: Value| {
        json!({ "data": {
            "viewer": { "login": "Person" },
            "repository": { "pullRequests": { "nodes": nodes } },
        }})
    };
    if pulls.is_empty() {
        return json!([page(json!([]))]);
    }
    pulls.iter().map(|pull| page(json!([pull]))).collect()
}

fn compare(merge_base: &str) -> Value {
    json!({ "merge_base_commit": { "sha": merge_base } })
}

fn user(login: &str) -> Value {
    json!({ "__typename": "User", "login": login })
}

/// A comment on pull request 7, whose address ends with `id`.
fn comment(id: &str, author: &str, body: &str) -> Value {
    json!({
        "url": format!("https://github.com/Azure/double/pull/7#{id}"),
        "body": body,
        "author": user(author),
        "authorAssociation": "MEMBER",
    })
}

/// A pull request with the label, as the query for open pull requests returns it.
fn labeled(number: u64, head: &str) -> Value {
    json!({
        "number": number,
        "title": "Add a rule",
        "url": format!("https://github.com/Azure/double/pull/{number}"),
        "author": user("author"),
        "headRefOid": head,
        "headRefName": format!("branch-{number}"),
        "baseRefName": "main",
        "isDraft": false,
        "isCrossRepository": false,
        "labels": { "nodes": [{ "name": "needs human review" }] },
        "closingIssuesReferences": { "nodes": [] },
        "comments": { "nodes": [] },
        "reviews": { "nodes": [] },
        "reviewThreads": { "nodes": [] },
    })
}

/// A pull request that has no label.
fn unlabeled(number: u64) -> Value {
    let mut pull = labeled(number, HEAD);
    pull["labels"]["nodes"] = json!([]);
    pull
}

/// Pull request 7 as the REST API returns it.
fn pull(head: &str) -> Value {
    json!({
        "state": "open",
        "head": { "sha": head },
        "base": { "ref": "main" },
        "user": { "login": "author" },
        "labels": [{ "name": "needs human review" }],
    })
}

/// A review as the REST API returns it.
fn review(id: u64, state: &str) -> Value {
    json!({ "id": id, "state": state })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn wait_lists_the_oldest_first() {
    let mut case = Case::new("oldest");
    case.answer(OPEN, &[open(&[labeled(9, MOVED), labeled(7, HEAD)])], 0);
    let out = case.run_at(NOW, &["wait"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        list[0],
        json!({
            "number": 7,
            "head": HEAD,
            "base": "main",
            "mergeBase": FORK,
            "title": "Add a rule",
            "author": "author",
            "url": "https://github.com/Azure/double/pull/7",
            "review": true,
            "questions": [],
            "customers": 0,
            "blocks": 0,
        })
    );
    assert_eq!(list[1]["number"], 9);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(case.changes(), [] as [String; 0]);
}

fn wait_leaves_out_dependabot() {
    let mut case = Case::new("dependabot");
    let mut update = labeled(7, HEAD);
    update["author"] = json!({ "__typename": "Bot", "login": "dependabot" });
    update["comments"]["nodes"] = json!([comment("issuecomment-1", "other", "@person, take it?")]);
    let mut other_bot = labeled(8, HEAD);
    other_bot["author"] = json!({ "__typename": "Bot", "login": "robot" });
    case.answer(OPEN, &[open(&[update, other_bot])], 0);
    let list = case.list_at(NOW);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["number"], 8);
}

fn wait_leaves_out_drafts_and_own() {
    let mut case = Case::new("left-out");
    let mut draft = labeled(7, HEAD);
    draft["isDraft"] = json!(true);
    let mut own = labeled(8, HEAD);
    own["author"]["login"] = json!("person");
    case.answer(OPEN, &[open(&[draft, own, unlabeled(9)])], 0);
    assert_eq!(case.waiting_at(NOW), [] as [u64; 0]);
}

fn changes_a_person_asked_for_hide_only_that_head() {
    let read = |head: &str, base: &str, merge_base: &str| {
        json!(format!(
            "<!-- human-review -->\nFix it.\n\nHead: {head}\nBase: `{base}`\nMerge base: {merge_base}\n\nPosted."
        ))
    };
    let mut decided = comment("pullrequestreview-1", "other", "");
    decided["body"] = read(HEAD, "main", FORK);
    decided["state"] = json!("CHANGES_REQUESTED");
    let with = |field: &str, value: Value| {
        let mut review = decided.clone();
        review[field] = value;
        review
    };
    for (name, review, waits) in [
        ("decided", decided.clone(), false),
        ("older-head", with("body", read(MOVED, "main", FORK)), true),
        (
            "other-base",
            with("body", read(HEAD, "release", FORK)),
            true,
        ),
        ("other-fork", with("body", read(HEAD, "main", MOVED)), true),
        ("dismissed", with("state", json!("DISMISSED")), true),
        ("approved", with("state", json!("APPROVED")), true),
        (
            "report",
            with("body", json!("### Contribution review")),
            true,
        ),
        ("outsider", with("authorAssociation", json!("NONE")), true),
    ] {
        let mut case = Case::new(name);
        let mut pull = labeled(7, HEAD);
        pull["reviews"]["nodes"] = json!([review]);
        case.answer(OPEN, &[open(&[pull])], 0);
        assert_eq!(!case.waiting_at(NOW).is_empty(), waits, "{name}");
    }
}

fn wait_puts_customers_and_blockers_first() {
    let issue = |login: &str, association: &str| json!({ "author": user(login), "authorAssociation": association });
    let bot = json!({
        "author": { "__typename": "Bot", "login": "robot" },
        "authorAssociation": "NONE",
    });
    let mut pulls = vec![unlabeled(12), unlabeled(11)];
    // 12 is on 11, which is on 6. A fork's branch with the same name isn't the base of either.
    pulls[0]["baseRefName"] = json!("branch-11");
    pulls[1]["baseRefName"] = json!("branch-6");
    let mut fork = labeled(4, HEAD);
    fork["isCrossRepository"] = json!(true);
    fork["headRefName"] = json!("branch-6");
    let mut maintainers = labeled(5, HEAD);
    maintainers["closingIssuesReferences"]["nodes"] = json!([issue("a", "MEMBER"), bot]);
    let mut one = labeled(8, HEAD);
    one["closingIssuesReferences"]["nodes"] = json!([issue("a", "NONE"), issue("a", "NONE")]);
    let mut two = labeled(9, HEAD);
    two["closingIssuesReferences"]["nodes"] =
        json!([issue("a", "NONE"), issue("b", "CONTRIBUTOR")]);
    pulls.extend([fork, maintainers, labeled(6, HEAD), one, two]);
    let mut case = Case::new("order");
    case.answer(OPEN, &[open(&pulls)], 0);
    let order: Vec<_> = case
        .list_at(NOW)
        .iter()
        .map(|pull| {
            let count = |field: &str| pull[field].as_u64().unwrap();
            (count("number"), count("customers"), count("blocks"))
        })
        .collect();
    assert_eq!(
        order,
        [(9, 2, 0), (8, 1, 0), (6, 0, 2), (4, 0, 0), (5, 0, 0)]
    );
}

fn without_a_state_folder_it_uses_the_cache() {
    let skip = [&["skip", "7"][..], &READ].concat();
    let (home, caches) = if cfg!(windows) {
        ("LOCALAPPDATA", "azure-double-cache")
    } else if cfg!(target_os = "macos") {
        ("HOME", "Library/Caches/azure-double")
    } else {
        ("HOME", ".cache/azure-double")
    };
    for (name, cache, caches) in [
        ("absolute", Some("cache"), "../cache/azure-double"),
        ("relative", None, caches),
    ] {
        let case = Case::new(name);
        let cache = cache.map_or_else(|| PathBuf::from("cache"), |cache| case.dir.path(cache));
        let folders = [("XDG_CACHE_HOME", cache), (home, case.dir.path("home"))];
        fs::create_dir(case.dir.path("home")).unwrap();
        let run = |mut command: Command| {
            let out = command.envs(folders.clone()).output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{name}: {}", text(&out.stderr));
            text(&out.stdout)
        };
        // `--state` wins over the cache, so what it skips isn't skipped there.
        run(case.command(NOW, &skip));
        let wait = ["wait", "--once"];
        assert_ne!(run(case.without_state(NOW, &wait)).trim(), "[]", "{name}");
        run(case.without_state(NOW, &skip));
        assert_eq!(run(case.without_state(NOW, &wait)).trim(), "[]", "{name}");
        let state = case.dir.path("home").join(caches);
        assert!(state.join("human-review/skipped/7").is_file(), "{name}");
    }
}

fn wait_brings_unanswered_questions() {
    let mut pull = unlabeled(7);
    pull["author"] = user("person");
    pull["isDraft"] = json!(true);
    pull["comments"]["nodes"] = json!([
        comment("issuecomment-1", "other", "@person, keep the rule?"),
        comment("issuecomment-2", "other", "@person, split it?"),
        comment("issuecomment-3", "person", "Ask @person?"),
        comment("issuecomment-4", "other", "@person, thanks."),
        comment(
            "issuecomment-5",
            "Person",
            "<!-- human-review -->\nYes.\n\nAnswers: https://github.com/Azure/double/pull/7#issuecomment-1",
        ),
        // Only the person's own marked comment is an answer.
        comment(
            "issuecomment-6",
            "other",
            "<!-- human-review -->\nYes.\n\nAnswers: https://github.com/Azure/double/pull/7#issuecomment-2",
        ),
    ]);
    let mut review = comment("pullrequestreview-7", "other", "Is it right, @person?");
    review["state"] = json!("COMMENTED");
    pull["reviews"]["nodes"] = json!([review]);
    let mut deleted = comment("discussion_r8", "", "@person, why?");
    deleted["author"] = Value::Null;
    pull["reviewThreads"]["nodes"] = json!([
        { "isResolved": false, "comments": { "nodes": [deleted] } },
        { "isResolved": true, "comments": { "nodes": [comment("discussion_r9", "other", "@person, why?")] } },
    ]);
    let mut case = Case::new("questions");
    case.answer(OPEN, &[open(&[pull])], 0);
    let list = case.list_at(NOW);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["review"], false);
    assert_eq!(
        list[0]["questions"],
        json!([
            { "comment": "issuecomment-2", "author": "other" },
            { "comment": "pullrequestreview-7", "author": "other" },
            { "comment": "discussion_r8", "author": "ghost" },
        ])
    );
}

fn one_maintainers_answer_settles_a_question_to_the_team() {
    let answer = "<!-- human-review -->\nYes.\n\nAnswers: https://github.com/Azure/double/pull/7#issuecomment-1";
    for (association, marked, waits) in [
        ("MEMBER", true, false),
        ("NONE", true, true),
        ("MEMBER", false, true),
    ] {
        let body = if marked { answer } else { "Yes." };
        let mut reply = comment("issuecomment-2", "other", body);
        reply["authorAssociation"] = json!(association);
        let mut pull = unlabeled(7);
        let asked = "@Azure/double Decision needed: the scope.";
        pull["comments"]["nodes"] = json!([comment("issuecomment-1", "author", asked), reply]);
        let mut case = Case::new(&format!("team-{association}-{marked}"));
        case.answer(OPEN, &[open(&[pull])], 0);
        assert_eq!(!case.waiting_at(NOW).is_empty(), waits, "{body}");
    }
}

fn a_failed_comparison_hides_only_its_pull_request() {
    let mut case = Case::new("compare");
    case.answer(OPEN, &[open(&[labeled(7, HEAD), labeled(8, MOVED)])], 0);
    case.answer(&format!("{COMPARE}main...{HEAD}"), &[json!({})], 1);
    let out = case.run_at(NOW, &["wait", "--once"]);
    assert_eq!(out.status.code(), Some(0));
    let waiting: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["number"], 8);
    assert!(text(&out.stderr).contains("#7 can't be compared"));

    case.answer(OPEN, &[open(&[labeled(7, HEAD)])], 0);
    let out = case.run_at(NOW, &["wait", "--once"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("#7 can't be compared"));
}

fn skipping_a_comment_for_good_never_brings_it_back() {
    let mut pull = unlabeled(7);
    pull["comments"]["nodes"] = json!([comment("issuecomment-1", "other", "@person, keep it?")]);
    let mut case = Case::new("for-good");
    case.answer(OPEN, &[open(&[pull])], 0);
    let skip = ["skip", "7", "--comment", "issuecomment-1", "--for-good"];
    assert_eq!(case.run_at(NOW, &skip[..4]).status.code(), Some(0));
    assert_eq!(case.waiting_at(NOW), [] as [u64; 0]);
    assert_eq!(case.waiting_at(NOW + DAY), [7]);
    assert_eq!(case.run_at(NOW, &skip).status.code(), Some(0));
    assert_eq!(case.waiting_at(NOW + 1000 * DAY), [] as [u64; 0]);
}

fn an_answer_is_a_comment_and_changes_nothing_else() {
    let mut case = Case::new("answer");
    let mut own = pull(HEAD);
    own["user"]["login"] = json!("person");
    case.answer(PULL, &[own], 0);
    let file = case.dir.path("decision.md");
    let mut args = vec!["answer", "7", "--answers", "issuecomment-1"];
    args.extend(READ);
    args.extend(["--answers", "discussion_r2", "--body"]);
    args.push(file.to_str().unwrap());
    let out = case.run_at(NOW, &args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), format!("{ANSWERED}\n"));
    assert_eq!(
        case.sent(),
        json!({
            "body": format!("<!-- human-review -->\nKeep the rule.\n\n\
                     Head: {HEAD}\nBase: `main`\nMerge base: {FORK}\n\
                     Answers: https://github.com/Azure/double/pull/7#issuecomment-1\n\
                     Answers: https://github.com/Azure/double/pull/7#discussion_r2\n\n\
                     Posted by an AI agent on behalf of @Person, who made this decision.")
        })
    );
    let changes = case.changes();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes[0].starts_with(COMMENT));
}

fn an_answer_that_fails_says_what_happened() {
    let mut closed = pull(HEAD);
    closed["state"] = json!("closed");
    for (name, call, output, code, error, sent) in [
        ("answer-closed", PULL, closed, 0, "nothing was posted", 0),
        ("answer-moved", PULL, pull(MOVED), 0, "and is now 2222", 0),
        ("answer-lost", COMMENT, json!({}), 1, "may be posted", 1),
        ("answer-unread", COMMENT, json!([]), 0, "is posted, but", 1),
    ] {
        let mut case = Case::new(name);
        case.answer(call, &[output], code);
        let file = case.dir.path("decision.md");
        let body = file.to_str().unwrap();
        let mut args = vec!["answer", "7", "--answers", "issuecomment-1", "--body", body];
        args.extend(READ);
        let out = case.run_at(NOW, &args);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert!(text(&out.stderr).contains(error), "{}", text(&out.stderr));
        assert_eq!(case.changes().len(), sent, "{name}");
    }
}

/// The stand-in reads neither request before both have arrived, so a file that the two decisions
/// shared would hold the same text for both.
fn decisions_posted_at_once_keep_their_own_text() {
    let case = Case::new("at-once");
    fs::write(case.dir.path("together"), "2").unwrap();
    let started: Vec<_> = ["approve", "request-changes"]
        .into_iter()
        .map(|decision| {
            let file = case.dir.path(decision);
            fs::write(&file, format!("I say {decision}.")).unwrap();
            let mut args = vec!["post", "7", "--decision", decision];
            args.extend(READ);
            args.extend(["--body", file.to_str().unwrap()]);
            case.command(NOW, &args)
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut decision in started {
        assert_eq!(decision.wait().unwrap().code(), Some(0));
    }
    let uploads = case.uploads();
    assert_eq!(uploads.len(), 2, "{uploads:?}");
    for (event, words) in [
        ("APPROVE", "I say approve."),
        ("REQUEST_CHANGES", "I say request-changes."),
    ] {
        let sent = uploads.iter().find(|sent| sent["event"] == event).unwrap();
        assert!(sent["body"].as_str().unwrap().contains(words), "{sent}");
        assert_eq!(sent["commit_id"], HEAD);
    }
}

fn a_skipped_head_returns_after_a_day() {
    let mut case = Case::new("skipped");
    let out = case.run_at(NOW, &[&["skip", "7"][..], &READ].concat());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(case.calls(), [] as [String; 0]);
    assert_eq!(case.waiting_at(NOW + DAY - 1), [] as [u64; 0]);
    assert_eq!(case.waiting_at(NOW + DAY), [7]);
    case.answer(COMPARE, &[compare(MOVED)], 0);
    assert_eq!(case.waiting_at(NOW), [7]);
    case.answer(COMPARE, &[compare(FORK)], 0);
    assert_eq!(case.waiting_at(NOW), [] as [u64; 0]);
    case.answer(OPEN, &[open(&[labeled(7, MOVED), labeled(8, HEAD)])], 0);
    assert_eq!(case.waiting_at(NOW), [7, 8]);
}

fn an_unreadable_skip_time_is_an_error() {
    let case = Case::new("skip-time");
    fs::create_dir_all(case.dir.path("state/skipped")).unwrap();
    fs::write(case.dir.path("state/skipped/7"), "soon").unwrap();
    let out = case.run_at(NOW, &["wait", "--once"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("doesn't hold a time"));
}

fn wait_looks_again_until_one_waits() {
    let mut case = Case::new("again");
    let unreadable = json!("not a list");
    case.answer(OPEN, &[open(&[]), unreadable, open(&[labeled(7, HEAD)])], 0);
    let out = case.run_at(NOW, &["wait", "--interval", "30"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("\"number\":7"));
    assert_eq!(text(&out.stdout).lines().count(), 1);
    assert!(text(&out.stderr).contains("unexpected JSON"));
}

fn wait_tries_a_failed_login_again() {
    let mut case = Case::new("login");
    let mut nobody = open(&[labeled(7, HEAD)]);
    nobody[0]["data"]["viewer"]["login"] = json!("");
    case.answer(OPEN, &[nobody, open(&[labeled(7, HEAD)])], 0);
    let out = case.run_at(NOW, &["wait", "--interval", "30"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("\"number\":7"));
}

fn wait_once_reports_a_failed_look() {
    let mut case = Case::new("failed-look");
    case.answer(OPEN, &[json!([])], 4);
    let out = case.run_at(NOW, &["wait", "--once"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, [] as [u8; 0]);
}

fn an_approval_removes_the_label() {
    let case = Case::new("approve");
    let out = case.post("approve", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), format!("{POSTED}\n"));
    assert_eq!(
        case.sent(),
        json!({
            "commit_id": HEAD,
            "event": "APPROVE",
            "body": format!(
                "<!-- human-review -->\nKeep the rule.\n\nHead: {HEAD}\nBase: `main`\nMerge base: {FORK}\n\n\
                 Posted by an AI agent on behalf of @Person, who made this decision."
            ),
        })
    );
    let changes = case.changes();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(changes[0].starts_with(SUBMIT) && changes[1].starts_with(UNLABEL));

    let mut unlabeled = Case::new("no-label");
    let mut without = pull(HEAD);
    without["labels"] = json!([]);
    unlabeled.answer(PULL, &[without], 0);
    assert_eq!(unlabeled.post("approve", &[]).status.code(), Some(0));
    assert_eq!(unlabeled.changes().len(), 1);
}

fn asking_for_changes_keeps_the_label_and_dismisses() {
    let mut case = Case::new("changes");
    let blocking = review(5, "CHANGES_REQUESTED");
    case.answer(REVIEWS, &[json!([[blocking]])], 0);
    let more = ["--dismiss", "5", "--answers", "issuecomment-1"];
    let out = case.post("request-changes", &more);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let sent = case.sent();
    assert_eq!(sent["event"], "REQUEST_CHANGES");
    let answers = "\nAnswers: https://github.com/Azure/double/pull/7#issuecomment-1\n";
    assert!(sent["body"].as_str().unwrap().contains(answers), "{sent}");
    let changes = case.changes();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(changes[0].starts_with(SUBMIT));
    assert!(changes[1].starts_with(&format!("{DISMISS}5/dismissals ")));
    assert!(changes[1].contains(POSTED));
}

fn a_decision_that_doesnt_fit_isnt_posted() {
    let mut closed = pull(HEAD);
    closed["state"] = json!("closed");
    let mut own = pull(HEAD);
    own["user"]["login"] = json!("person");
    let mut retargeted = pull(HEAD);
    retargeted["base"]["ref"] = json!("release/a#b");
    for (name, answer, merge_base, error) in [
        ("closed", closed, FORK, "is closed"),
        ("moved", pull(MOVED), FORK, "and is now 2222"),
        ("retargeted", retargeted, FORK, "into `release/a#b` from"),
        ("rebased-base", pull(HEAD), MOVED, "into `main` from 2222"),
        ("own", own, FORK, "another maintainer decides"),
    ] {
        let mut case = Case::new(name);
        case.answer(PULL, &[answer], 0);
        case.answer(COMPARE, &[compare(merge_base)], 0);
        case.answer(
            &format!("{COMPARE}release/a%23b...{HEAD}?"),
            &[compare(merge_base)],
            0,
        );
        let out = case.post("approve", &[]);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert!(text(&out.stderr).contains(error), "{}", text(&out.stderr));
        assert!(case.changes().is_empty(), "{name}");
    }

    let mut settled = Case::new("settled");
    settled.answer(REVIEWS, &[json!([[review(5, "DISMISSED")]])], 0);
    let out = settled.post("approve", &["--dismiss", "5"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("review 5 doesn't ask for changes"));
    assert_eq!(settled.changes(), [] as [String; 0]);

    let empty = Case::new("empty");
    fs::write(empty.dir.path("decision.md"), " \n").unwrap();
    let out = empty.post("approve", &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("is empty"));
    assert_eq!(empty.calls(), [] as [String; 0]);
}

fn a_change_after_the_post_keeps_the_label() {
    let mut retargeted = pull(HEAD);
    retargeted["base"]["ref"] = json!("release");
    for (name, later) in [("moves", pull(MOVED)), ("retargets", retargeted)] {
        let mut case = Case::new(name);
        case.answer(REVIEWS, &[json!([[review(5, "CHANGES_REQUESTED")]])], 0);
        case.answer(PULL, &[pull(HEAD), later], 0);
        let out = case.post("approve", &["--dismiss", "5"]);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert_eq!(text(&out.stdout), format!("{POSTED}\n"));
        assert!(text(&out.stderr).contains("is posted, but the pull request is now"));
        assert_eq!(case.changes().len(), 1, "{name}");
    }
}

fn a_post_that_fails_may_have_arrived() {
    let mut case = Case::new("lost-post");
    case.answer(SUBMIT, &[json!({})], 1);
    let out = case.post("approve", &[]);
    assert_eq!(out.status.code(), Some(1));
    let error = text(&out.stderr);
    assert!(error.contains("may be posted"), "{error}");
    assert_eq!(case.changes().len(), 1);
}

fn failures_after_the_post_name_each_missing_change() {
    let mut case = Case::new("failures");
    let blocking = review(5, "CHANGES_REQUESTED");
    case.answer(REVIEWS, &[json!([[blocking]])], 0);
    case.answer(DISMISS, &[json!({})], 1);
    case.answer(UNLABEL, &[json!({})], 1);
    let out = case.post("approve", &["--dismiss", "5"]);
    assert_eq!(out.status.code(), Some(1));
    let error = text(&out.stderr);
    assert!(
        error.contains("is posted, but review 5 wasn't dismissed"),
        "{error}"
    );
    assert!(error.contains("label is still on"), "{error}");

    let mut lost = Case::new("lost-head");
    lost.answer(PULL, &[pull(HEAD), json!([])], 0);
    let out = lost.post("approve", &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), format!("{POSTED}\n"));
    assert!(text(&out.stderr).contains("is posted, but the pull request can't be read again"));
    assert_eq!(lost.changes().len(), 1);

    let mut unread = Case::new("unread-answer");
    unread.answer(SUBMIT, &[json!([])], 0);
    let out = unread.post("approve", &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("is posted, but GitHub's answer can't be read"));
    assert_eq!(unread.changes().len(), 1);
}

fn wrong_arguments_show_the_usage() {
    let case = Case::new("usage");
    for args in [
        "",
        "watch",
        "wait --interval 29",
        "wait --interval soon",
        "wait --head 1111111111111111111111111111111111111111",
        "skip",
        "skip 7",
        "skip 7 --once",
        "skip 7 --head ../../elsewhere",
        "skip 7 --head 1111111111111111111111111111111111111111",
        "skip 7 --comment issuecomment-",
        "skip 7 --comment issuecomment-../x",
        "skip 7 --comment issuecomment-1 --base main",
        "post",
        "post seven",
    ] {
        let args: Vec<&str> = args.split_whitespace().collect();
        rejected(&case, &args);
    }
    let read = [&["7"][..], &READ, &["--body", "b"]].concat();
    let answer = [&["answer"][..], &read, &["--answers", "issuecomment-1"]].concat();
    let whole = [&["post"][..], &read, &["--decision", "approve"]].concat();
    // Without any one of its options, nothing is posted.
    for command in [&answer, &whole] {
        for at in (2..command.len()).step_by(2) {
            rejected(&case, &[&command[..at], &command[at + 2..]].concat());
        }
    }
    for more in [
        ["--decision", "merge"],
        ["--dismiss", "it"],
        ["--answers", "it"],
        ["--merge-base", "main"],
    ] {
        rejected(&case, &[&*whole, &more].concat());
    }
    assert_eq!(case.calls(), [] as [String; 0]);
    // With no `--state` and no folder to use instead, it asks for one.
    let mut command = case.without_state(NOW, &["wait", "--once"]);
    let out = command.env("XDG_CACHE_HOME", "cache").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let error = text(&out.stderr);
    assert!(error.contains("`--state DIR` is missing"), "{error}");
    assert_eq!(case.calls(), [] as [String; 0]);
}

/// Checks that the program refuses `args` before it calls GitHub.
fn rejected(case: &Case, args: &[&str]) {
    let out = case.run_at(NOW, args);
    assert_eq!(out.status.code(), Some(2), "{args:?}");
    let error = text(&out.stderr);
    assert!(error.contains("usage: human-review"), "{args:?}: {error}");
}

/// The folder that holds the copies of the program and the stand-in `gh` for this run.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn programs() -> PathBuf {
    env::temp_dir().join(format!("{PROGRAMS}-{}", std::process::id()))
}

fn program(name: &str) -> PathBuf {
    programs().join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

/// Creates [`programs`], which must not exist yet, and copies the built program and this binary,
/// as `gh`, into it. Dropping what it returns removes the folder.
fn copy_programs() -> io::Result<Scratch> {
    fs::create_dir(programs())?;
    let created = Scratch(programs());
    executable_copy::try_copy_executable(&env::current_exe()?, &program("gh"))?;
    let built = Path::new(env!("CARGO_BIN_EXE_human-review"));
    executable_copy::try_copy_executable(built, &program("human-review"))?;
    Ok(created)
}

/// The stand-in's calls so far, which `dir` records.
fn calls(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let exe = env::current_exe().unwrap();
    if exe.file_stem().is_some_and(|stem| stem == "gh") {
        return gh();
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let _programs = match copy_programs() {
        Ok(created) => created,
        Err(error) => {
            println!("cannot prepare {}: {error}", programs().display());
            return ExitCode::FAILURE;
        }
    };
    harness::main(TESTS, &args)
}

/// Plays GitHub CLI: records the call and gives the first answer whose start matches it.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn gh() -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let args: Vec<String> = env::args().skip(1).collect();
    let call = args.join(" ");
    let earlier = calls(&dir);
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls"))
        .unwrap();
    log.write_all(format!("{call}\n").as_bytes()).unwrap();
    let answers = fs::read(dir.join("answers")).unwrap();
    let answers: Vec<(String, Vec<String>, u8)> = serde_json::from_slice(&answers).unwrap();
    if let Some(at) = args.iter().position(|arg| arg == "--input") {
        wait_for_others(&dir, &call);
        let sent = fs::read_to_string(&args[at + 1]).unwrap();
        let mut uploads = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("uploads"))
            .unwrap();
        uploads.write_all(format!("{sent}\n").as_bytes()).unwrap();
    }
    let (start, outputs, code) = answers
        .into_iter()
        .find(|(start, ..)| call.starts_with(start))
        .unwrap();
    let count = earlier
        .iter()
        .filter(|call| call.starts_with(&start))
        .count();
    println!("{}", outputs[count.min(outputs.len() - 1)]);
    ExitCode::from(code)
}

/// Waits, for up to 10 seconds, until the stand-in has had as many calls like `call` as the file
/// `together` says. Requests differ only in the file they send.
fn wait_for_others(dir: &Path, call: &str) {
    let Ok(together) = fs::read_to_string(dir.join("together")) else {
        return;
    };
    let together: usize = together.parse().unwrap();
    let (request, _) = call.split_once("--input").unwrap();
    for _ in 0..1000 {
        let calls = calls(dir);
        if calls
            .iter()
            .filter(|call| call.starts_with(request))
            .count()
            >= together
        {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the other requests didn't arrive");
}
