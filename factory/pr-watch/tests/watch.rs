//! The watcher claims, reviews, and posts through the programs it drives.
//!
//! This test binary also plays `gh`, `runner`, `pr-dispatch`, and `contribution-review`. Before
//! any test starts, `main` copies it under each of those names into a folder of its own, with the
//! built watcher beside it, and each test runs that copy with the folder and Git's folder as its
//! only `PATH` entries, so the watcher finds the stand-ins and the real Git. Started under one of
//! those names, the binary records the call in the folder that `PR_WATCH_TEST_ANSWERS` names and
//! answers from `<program>.json` there: a list of `[prefix, output, exit code, uses]`, of which it
//! uses the first whose prefix starts the call's arguments joined by spaces and that hasn't answered
//! `uses` times yet, where 0 means any number of times. The watcher's clock is fixed at `NOW`.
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
};

/// Names the test's folder, where the stand-ins find their answers and record their calls.
const ANSWERS: &str = "PR_WATCH_TEST_ANSWERS";

/// The programs this binary plays.
const STAND_INS: [&str; 4] = ["gh", "runner", "pr-dispatch", "contribution-review"];

/// Where the stand-in runner's status says the review is, relative to the runner's state.
const OUTPUT: &str = "runs/stand-in/steps/review/1";

/// The time the watcher's clock reads in every test.
const NOW: u64 = 1_800_000_000;

/// The time GitHub gives the watcher's review in every test.
const POSTED: &str = "2027-01-15T08:00:00Z";

/// The repository's own workflow, so a change to its layout that the watcher can't read fails.
const WORKFLOW: &str = include_str!("../../workflows/pr-review.yaml");

/// The calls that list the pull request's comments and its reviews.
const COMMENTS: &str = "api --paginate --slurp repos/Azure/double/issues/7/comments";
const REVIEWS: &str = "api --paginate --slurp repos/Azure/double/pulls/7/reviews";

/// How old a claim is when another watcher takes it over.
const STALE: u64 = 3 * 60 * 60;

const TESTS: &[harness::Test] = &[
    (
        "a_maintainers_answer_updates_the_review_in_place_once",
        a_maintainers_answer_updates_the_review_in_place_once,
    ),
    (
        "only_a_maintainers_own_later_comment_reopens_a_review",
        only_a_maintainers_own_later_comment_reopens_a_review,
    ),
    (
        "a_maintainers_comment_reaches_the_review_input",
        a_maintainers_comment_reaches_the_review_input,
    ),
    (
        "the_authors_answer_counts_except_on_a_change_to_workflows",
        the_authors_answer_counts_except_on_a_change_to_workflows,
    ),
    (
        "a_first_review_claims_the_head_and_edits_the_claim_into_the_review",
        a_first_review_claims_the_head_and_edits_the_claim_into_the_review,
    ),
    (
        "a_head_another_watcher_claimed_or_reviewed_is_skipped",
        a_head_another_watcher_claimed_or_reviewed_is_skipped,
    ),
    (
        "a_failed_run_removes_the_claim_and_counts_the_failure",
        a_failed_run_removes_the_claim_and_counts_the_failure,
    ),
    (
        "a_re_review_sends_the_earlier_review_its_head_and_the_fix",
        a_re_review_sends_the_earlier_review_its_head_and_the_fix,
    ),
    (
        "a_dry_run_prints_the_review_and_posts_nothing",
        a_dry_run_prints_the_review_and_posts_nothing,
    ),
    (
        "watch_reviews_only_heads_whose_checks_passed",
        watch_reviews_only_heads_whose_checks_passed,
    ),
    (
        "a_claim_posted_during_the_wait_is_respected",
        a_claim_posted_during_the_wait_is_respected,
    ),
    (
        "a_pull_request_that_stops_being_ready_while_preparing_isnt_claimed",
        a_pull_request_that_stops_being_ready_while_preparing_isnt_claimed,
    ),
    (
        "watch_skips_an_untrusted_authors_pull_request",
        watch_skips_an_untrusted_authors_pull_request,
    ),
    (
        "watch_skips_an_author_no_longer_trusted_before_the_claim",
        watch_skips_an_author_no_longer_trusted_before_the_claim,
    ),
    (
        "watch_once_fails_when_the_queue_cant_be_read_before_a_claim",
        watch_once_fails_when_the_queue_cant_be_read_before_a_claim,
    ),
    (
        "watch_looks_again_after_a_queue_it_cant_read",
        watch_looks_again_after_a_queue_it_cant_read,
    ),
    (
        "watch_goes_on_after_a_pull_request_fails",
        watch_goes_on_after_a_pull_request_fails,
    ),
    (
        "a_pull_request_pr_dispatch_doesnt_list_isnt_reviewed",
        a_pull_request_pr_dispatch_doesnt_list_isnt_reviewed,
    ),
    (
        "a_trusted_branch_without_the_workflow_is_skipped_before_a_claim",
        a_trusted_branch_without_the_workflow_is_skipped_before_a_claim,
    ),
    (
        "a_workflow_that_cant_be_read_fails_before_a_claim",
        a_workflow_that_cant_be_read_fails_before_a_claim,
    ),
    (
        "a_claim_three_hours_old_is_taken_over",
        a_claim_three_hours_old_is_taken_over,
    ),
    (
        "an_earlier_claim_posted_meanwhile_withdraws_mine",
        an_earlier_claim_posted_meanwhile_withdraws_mine,
    ),
    (
        "a_review_that_cant_be_posted_withdraws_the_claim",
        a_review_that_cant_be_posted_withdraws_the_claim,
    ),
    (
        "a_failed_dry_run_isnt_counted",
        a_failed_dry_run_isnt_counted,
    ),
    (
        "a_pull_request_that_moved_is_skipped_without_a_claim",
        a_pull_request_that_moved_is_skipped_without_a_claim,
    ),
    (
        "a_claim_whose_recheck_fails_is_withdrawn",
        a_claim_whose_recheck_fails_is_withdrawn,
    ),
    (
        "a_pull_request_that_moves_while_preparing_isnt_claimed",
        a_pull_request_that_moves_while_preparing_isnt_claimed,
    ),
    (
        "a_claim_that_cant_be_posted_removes_the_run_and_counts_the_failure",
        a_claim_that_cant_be_posted_removes_the_run_and_counts_the_failure,
    ),
    (
        "a_stacked_pull_request_runs_the_trusted_branchs_workflow",
        a_stacked_pull_request_runs_the_trusted_branchs_workflow,
    ),
    (
        "a_review_with_rules_from_another_branch_is_refused",
        a_review_with_rules_from_another_branch_is_refused,
    ),
    (
        "a_second_run_in_the_same_second_gets_its_own_name",
        a_second_run_in_the_same_second_gets_its_own_name,
    ),
    (
        "a_review_whose_run_names_are_all_taken_fails",
        a_review_whose_run_names_are_all_taken_fails,
    ),
    (
        "a_relative_state_directory_is_resolved_where_the_watcher_starts",
        a_relative_state_directory_is_resolved_where_the_watcher_starts,
    ),
    (
        "a_re_review_keeps_the_earlier_base_after_the_target_is_rewritten",
        a_re_review_keeps_the_earlier_base_after_the_target_is_rewritten,
    ),
    (
        "a_re_review_whose_earlier_head_is_gone_reviews_from_the_start",
        a_re_review_whose_earlier_head_is_gone_reviews_from_the_start,
    ),
    (
        "a_re_review_whose_fix_cant_be_checked_reviews_from_the_start",
        a_re_review_whose_fix_cant_be_checked_reviews_from_the_start,
    ),
    (
        "a_review_that_needs_a_maintainer_adds_the_label",
        a_review_that_needs_a_maintainer_adds_the_label,
    ),
    (
        "a_review_that_needs_no_maintainer_removes_the_label",
        a_review_that_needs_no_maintainer_removes_the_label,
    ),
    (
        "a_label_that_is_already_right_isnt_written",
        a_label_that_is_already_right_isnt_written,
    ),
    (
        "a_pull_request_that_moves_during_the_review_keeps_its_label",
        a_pull_request_that_moves_during_the_review_keeps_its_label,
    ),
    (
        "a_pull_request_that_moves_during_the_run_withdraws_the_claim",
        a_pull_request_that_moves_during_the_run_withdraws_the_claim,
    ),
    (
        "a_pull_request_whose_head_cant_be_read_after_the_run_withdraws_the_claim",
        a_pull_request_whose_head_cant_be_read_after_the_run_withdraws_the_claim,
    ),
    (
        "a_dry_run_doesnt_read_the_head_after_the_run",
        a_dry_run_doesnt_read_the_head_after_the_run,
    ),
    (
        "watch_once_logs_an_unreadable_head_after_the_run",
        watch_once_logs_an_unreadable_head_after_the_run,
    ),
    (
        "a_label_that_cant_be_set_leaves_the_review_posted",
        a_label_that_cant_be_set_leaves_the_review_posted,
    ),
    (
        "a_trusted_branch_with_an_older_contract_keeps_the_label",
        a_trusted_branch_with_an_older_contract_keeps_the_label,
    ),
    (
        "a_newer_review_of_the_same_head_keeps_its_label",
        a_newer_review_of_the_same_head_keeps_its_label,
    ),
];

/// A stand-in's answer: the prefix of the calls it answers, its output, its exit code, and how
/// many times it answers, with 0 for any number.
type Answer = (String, String, u8, u32);

/// A test's folder: the source repository, the watcher's state, and the stand-ins' answers.
struct Case {
    dir: PathBuf,
    base: String,
    earlier: String,
    head: String,
}

impl Case {
    /// A source repository whose `main` holds one commit, with the pr-review workflow, and whose pull request 7 adds two
    /// commits on it: `earlier`, then `head`. The stand-ins answer as GitHub, the runner, and
    /// the dispatcher would for a first review of `head` that passes.
    fn new(name: &str) -> Self {
        let dir = fresh_dir(name);
        let source = dir.join("source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "--quiet", "--initial-branch=main"]);
        let workflows = source.join("factory/workflows");
        fs::create_dir_all(&workflows).unwrap();
        fs::write(workflows.join("pr-review.yaml"), WORKFLOW).unwrap();
        git(&source, &["add", "factory"]);
        let base = commit(&source, "base");
        let earlier = commit(&source, "earlier");
        let head = commit(&source, "head");
        git(&source, &["update-ref", "refs/pull/7/head", &head]);
        git(&source, &["reset", "--quiet", "--hard", &base]);
        fs::create_dir(dir.join("answers")).unwrap();
        let case = Self {
            dir,
            base,
            earlier,
            head,
        };
        case.queue("passed");
        case.comments(&json!([]));
        case.answer(
            "gh",
            &[
                (
                    "api graphql",
                    json!({ "data": { "viewer": { "login": "reviewer" } } }).to_string(),
                    0,
                ),
                (COMMENTS, case.read("comments"), 0),
                (REVIEWS, "[[]]".to_owned(), 0),
                (
                    "pr view 7",
                    json!({
                        "title": "Add a thing",
                        "body": "It adds a thing.",
                        "baseRefName": "main",
                        "headRefOid": case.head,
                        "author": { "login": "author" },
                    })
                    .to_string(),
                    0,
                ),
                ("api repos/Azure/double/issues/7/labels", "[]".to_owned(), 0),
                (
                    "api repos/Azure/double/pulls/",
                    json!({ "user": { "login": "author" }, "author_association": "MEMBER" })
                        .to_string(),
                    0,
                ),
                ("api -X POST", json!({ "id": 55 }).to_string(), 0),
                (
                    "api -X PATCH",
                    json!({ "updated_at": POSTED }).to_string(),
                    0,
                ),
                ("api -X DELETE", String::new(), 0),
            ],
        );
        case.runner(0);
        case.answer(
            "contribution-review",
            &[("--base", "The fix changed `file`.".to_owned(), 1)],
        );
        let review = json!({
            "head": case.head,
            "base": case.base,
            "result": "no problems found",
            "report": "### Contribution review: no problems found\n\nIt adds a thing.",
        });
        let output = case.state().join("runner").join(OUTPUT);
        fs::create_dir_all(output.parent().unwrap()).unwrap();
        fs::write(output, review.to_string()).unwrap();
        case
    }

    fn state(&self) -> PathBuf {
        self.dir.join("state")
    }

    fn answers(&self) -> PathBuf {
        self.dir.join("answers")
    }

    /// Sets what `program` answers, each answer any number of times.
    fn answer(&self, program: &str, answers: &[(&str, String, u8)]) {
        let answers: Vec<Answer> = answers
            .iter()
            .map(|(prefix, output, code)| ((*prefix).to_owned(), output.clone(), *code, 0))
            .collect();
        self.answer_times(program, &answers);
    }

    /// What `program` answers now.
    fn answers_of(&self, program: &str) -> Vec<Answer> {
        serde_json::from_str(&self.read(&format!("{program}.json"))).unwrap()
    }

    /// Sets what `program` answers, each answer at most its last number of times, or any number
    /// of times for 0.
    fn answer_times(&self, program: &str, answers: &[Answer]) {
        let answers: Vec<Value> = answers
            .iter()
            .map(|(prefix, output, code, uses)| json!([prefix, output, code, uses]))
            .collect();
        fs::write(
            self.answers().join(format!("{program}.json")),
            Value::Array(answers).to_string(),
        )
        .unwrap();
    }

    /// Makes the stand-in runner's `run` exit with `code`.
    fn runner(&self, code: u8) {
        let status = json!({
            "status": if code == 0 { "complete" } else { "blocked" },
            "results": [{ "output": OUTPUT, "passed": code == 0 }],
        });
        self.answer(
            "runner",
            &[
                ("isolate", String::new(), 0),
                ("run", "run `stand-in` is complete\n".to_owned(), code),
                ("status", status.to_string(), 0),
            ],
        );
    }

    /// Makes `pr-dispatch` list pull request 7 at its head with `checks`.
    fn queue(&self, checks: &str) {
        let queue = json!([{ "number": 7, "head": self.head, "checks": checks }]);
        self.answer("pr-dispatch", &[("", queue.to_string(), 0)]);
    }

    /// Sets the pull request's comments, as one page.
    fn comments(&self, comments: &Value) {
        fs::write(
            self.answers().join("comments"),
            json!([comments]).to_string(),
        )
        .unwrap();
        if self.answers().join("gh.json").exists() {
            let mut answers: Vec<Value> = serde_json::from_str(&self.read("gh.json")).unwrap();
            answers[1] = json!([COMMENTS, self.read("comments"), 0, 0]);
            fs::write(
                self.answers().join("gh.json"),
                Value::Array(answers).to_string(),
            )
            .unwrap();
        }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.answers().join(name)).unwrap_or_default()
    }

    /// Runs the watcher with `args`, then `-- copilot --allow-tool=write`.
    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.dir, &self.state(), args)
    }

    /// Runs the watcher in `dir` with the state directory `state`, as [`Case::run`] does.
    fn run_in(&self, dir: &Path, state: &Path, args: &[&str]) -> Output {
        self.command(dir, state, args).output().unwrap()
    }

    /// The watcher's command line for [`Case::run_in`].
    fn command(&self, dir: &Path, state: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(programs().join(exe("pr-watch")));
        command
            .current_dir(dir)
            .env("PR_WATCH_CLOCK", NOW.to_string())
            .env("PR_WATCH_SEED", "7")
            .args(args)
            .arg("--state")
            .arg(state)
            .arg("--source")
            .arg(self.dir.join("source"))
            .args(["--", "copilot", "--allow-tool=write"])
            .env("PATH", search_path())
            .env(ANSWERS, self.answers())
            .env_remove("GH_PROMPT_DISABLED")
            .env_remove("GH_TELEMETRY")
            .stdin(Stdio::null());
        command
    }

    /// Makes the review's result `result`, with the maintainer line when `needed`.
    fn reviewed(&self, result: &str, needed: bool) {
        let output = self.state().join("runner").join(OUTPUT);
        let mut review: Value =
            serde_json::from_str(&fs::read_to_string(&output).unwrap()).unwrap();
        let line = if needed {
            "⚠️ **A maintainer needs to review this PR.** It changes a skill.\n\n"
        } else {
            ""
        };
        review["result"] = json!(result);
        review["report"] = json!(format!(
            "### Contribution review: {result}\n\n{line}### Checks\n\n| | Check | Result |\n|:-:|---|---|"
        ));
        fs::write(output, review.to_string()).unwrap();
    }

    /// Makes GitHub list `labels` on the pull request.
    fn labels(&self, labels: &[&str]) {
        let labels: Vec<Value> = labels.iter().map(|name| json!({ "name": name })).collect();
        let mut answers = self.answers_of("gh");
        for answer in &mut answers {
            if answer.0 == "api repos/Azure/double/issues/7/labels" {
                answer.1 = json!(labels).to_string();
            }
        }
        self.answer_times("gh", &answers);
    }

    /// The label changes the watcher asked GitHub for, in order.
    fn label_changes(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter(|call| call.contains(" api -X ") && call.contains("/labels"))
            .map(|call| call.split_once(" api -X ").unwrap().1.to_owned())
            .collect()
    }

    /// The calls the stand-ins recorded, in order, each as the program and its arguments.
    fn calls(&self) -> Vec<String> {
        self.read("calls").lines().map(str::to_owned).collect()
    }

    /// The comment bodies the watcher sent to `gh`, in order.
    fn bodies(&self) -> Vec<String> {
        self.read("bodies")
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).unwrap()["body"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    /// The `pull-request` input the runner received.
    fn input(&self) -> Value {
        serde_json::from_str(&self.read("pull-request")).unwrap()
    }

    fn called(&self, prefix: &str) -> bool {
        self.calls().iter().any(|call| call.starts_with(prefix))
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn a_first_review_claims_the_head_and_edits_the_claim_into_the_review() {
    let case = Case::new("first");
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let head = &case.head;
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert!(
        bodies[0].starts_with(&format!(
            "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewing\",\"at\":"
        )),
        "{}",
        bodies[0]
    );
    assert!(bodies[0].contains("for @reviewer"), "{}", bodies[0]);
    assert!(
        bodies[1].starts_with(&format!(
            "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewed\",\"at\":"
        )),
        "{}",
        bodies[1]
    );
    assert!(
        bodies[1].contains("\n### Contribution review: no problems found\n\nIt adds a thing.\n")
    );
    assert!(bodies[1].contains("An AI agent (copilot"), "{}", bodies[1]);
    assert!(case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X POST repos/Azure/double/issues/7/comments --input "));
    assert!(case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH repos/Azure/double/issues/comments/55 --input "));
    let run = case
        .calls()
        .into_iter()
        .find(|call| call.starts_with("runner run "))
        .unwrap();
    assert!(
        run.ends_with(" -- agent-dispatch copilot --allow-tool=write"),
        "{run}"
    );
    let input = case.input();
    assert_eq!(input["repository"], "Azure/double");
    assert_eq!(input["number"], 7);
    assert_eq!(input["head"], json!(head));
    assert_eq!(input["base"], json!(case.base));
    assert_eq!(input["checks"], "passed");
    assert_eq!(input["description"], "It adds a thing.");
    assert_eq!(input["earlier"], Value::Null);
    assert_eq!(bundle_heads(&case), ["refs/heads/review-7"]);
    assert!(!case.called("contribution-review"));
    let api: Vec<String> = case
        .calls()
        .into_iter()
        .filter(|call| call.contains(" api "))
        .collect();
    assert_eq!(api.len(), 9, "{api:?}");
    for call in api {
        assert!(call.contains(" --hostname github.com"), "{call}");
    }
}

/// The call that adds the label, and the one that removes it.
const ADDS: &str =
    "POST repos/Azure/double/issues/7/labels -f labels[]=needs human review --hostname github.com";
const REMOVES: &str =
    "DELETE repos/Azure/double/issues/7/labels/needs%20human%20review --hostname github.com";

fn a_review_that_needs_a_maintainer_adds_the_label() {
    for result in ["ready for maintainer review", "changes needed"] {
        let case = Case::new("label-add");
        case.reviewed(result, true);
        case.labels(&["bug"]);
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.label_changes(), [ADDS], "{result}");
        assert!(text(&out.stderr).contains("#7: added the `needs human review` label"));
        // The label changes after the review is posted, and right after the watcher reads the
        // head, so a push while it reads the labels is noticed.
        let calls = case.calls();
        let at = |part: &str| calls.iter().position(|call| call.contains(part)).unwrap();
        assert!(at("api -X PATCH") < at("/labels?per_page"), "{calls:?}");
        assert!(at("/labels?per_page") < at(ADDS), "{calls:?}");
        assert!(calls[at(ADDS) - 1].contains("pr view 7"), "{calls:?}");
    }
}

/// A re-review of a new head removes the label that the earlier head's review added.
fn a_review_that_needs_no_maintainer_removes_the_label() {
    for result in ["no problems found", "changes needed"] {
        let case = Case::new("label-remove");
        let marker = format!(
            "<!-- pr-watch {{\"head\":\"{}\",\"state\":\"reviewed\",\"at\":{NOW}}} -->\n### Contribution review: ready for maintainer review",
            case.earlier
        );
        case.comments(&json!([member(1, &marker)]));
        case.reviewed(result, false);
        case.labels(&["bug", "needs human review"]);
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.input()["earlier"]["head"], json!(case.earlier));
        assert_eq!(case.label_changes(), [REMOVES], "{result}");
        assert!(text(&out.stderr).contains("#7: removed the `needs human review` label"));
    }
}

fn a_label_that_is_already_right_isnt_written() {
    for (result, needed, labels) in [
        (
            "ready for maintainer review",
            true,
            &["needs human review"][..],
        ),
        ("no problems found", false, &["needs human decision"][..]),
    ] {
        let case = Case::new("label-right");
        case.reviewed(result, needed);
        case.labels(labels);
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.bodies().len(), 2);
        assert_eq!(case.label_changes(), Vec::<String>::new(), "{result}");
    }
}

fn a_pull_request_that_moves_during_the_review_keeps_its_label() {
    let case = Case::new("label-moved");
    case.reviewed("ready for maintainer review", true);
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    // The reads before the claim and review edit see the head; the label-time read doesn't.
    answers[view].3 = 3;
    let moved = answers[view].1.replace(&case.head, &case.base);
    answers.insert(view + 1, ("pr view 7".to_owned(), moved, 0, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(case.bodies().len(), 2);
    assert!(text(&out.stderr).contains(&format!(
        "left the `needs human review` label alone, the pull request moved to {}",
        case.base
    )));
    assert_eq!(case.label_changes(), Vec::<String>::new());
}

fn a_pull_request_that_moves_during_the_run_withdraws_the_claim() {
    let case = Case::new("run-moved");
    case.reviewed("ready for maintainer review", true);
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    answers[view].3 = 2;
    let moved = answers[view].1.replace(&case.head, &case.base);
    answers.insert(view + 1, ("pr view 7".to_owned(), moved, 0, 0));
    case.answer_times("gh", &answers);

    let out = case.run(&["review", "7"]);
    let calls = case.calls();
    let reads: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter_map(|(index, call)| call.contains(" pr view 7 ").then_some(index))
        .collect();
    assert_eq!(reads.len(), 3, "{calls:?}");
    let run = calls
        .iter()
        .position(|call| call.starts_with("runner run "))
        .unwrap();
    let status = calls
        .iter()
        .position(|call| call.starts_with("runner status "))
        .unwrap();
    assert!(
        reads[1] < run && run < status && status < reads[2],
        "{calls:?}"
    );
    assert!(
        case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"),
        "{calls:?}"
    );
    let deleted = calls
        .iter()
        .position(|call| call.contains("api -X DELETE repos/Azure/double/issues/comments/55"))
        .unwrap();
    assert!(reads[2] < deleted, "{calls:?}");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let log = text(&out.stderr);
    assert!(
        log.contains(&case.head) && log.contains(&case.base) && log.contains("moved"),
        "{log}"
    );
    assert_eq!(case.bodies().len(), 1);
    assert!(
        !case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH"),
        "{calls:?}"
    );
    assert_eq!(case.label_changes(), Vec::<String>::new());
    assert!(!case.state().join("failed").exists());
}

fn a_pull_request_whose_head_cant_be_read_after_the_run_withdraws_the_claim() {
    let case = Case::new("run-unread");
    case.reviewed("ready for maintainer review", true);
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    answers[view].3 = 2;
    answers.insert(view + 1, ("pr view 7".to_owned(), String::new(), 1, 0));
    case.answer_times("gh", &answers);

    let out = case.run(&["review", "7"]);
    let calls = case.calls();
    let reads: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter_map(|(index, call)| call.contains(" pr view 7 ").then_some(index))
        .collect();
    assert_eq!(reads.len(), 3, "{calls:?}");
    let status = calls
        .iter()
        .position(|call| call.starts_with("runner status "))
        .unwrap();
    assert!(status < reads[2], "{calls:?}");
    assert!(
        case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"),
        "{calls:?}"
    );
    let deleted = calls
        .iter()
        .position(|call| call.contains("api -X DELETE repos/Azure/double/issues/comments/55"))
        .unwrap();
    assert!(reads[2] < deleted, "{calls:?}");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(case.bodies().len(), 1);
    assert!(
        !case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH"),
        "{calls:?}"
    );
    assert_eq!(case.label_changes(), Vec::<String>::new());
    assert!(!case.state().join("failed").exists());
    let log = text(&out.stderr);
    assert!(
        log.lines().any(|line| {
            line.contains(&case.head)
                && line.contains("was not posted")
                && line.contains("GitHub CLI failed with exit code 1")
        }),
        "{log}"
    );
}

fn a_dry_run_doesnt_read_the_head_after_the_run() {
    let case = Case::new("dry-run-unread");
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    answers[view].3 = 2;
    answers.insert(view + 1, ("pr view 7".to_owned(), String::new(), 1, 0));
    case.answer_times("gh", &answers);

    let out = case.run(&["review", "7", "--dry-run"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("### Contribution review: no problems found"));
    let calls = case.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.contains(" pr view 7 "))
            .count(),
        2,
        "{calls:?}"
    );
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.state().join("failed").exists());
}

fn watch_once_logs_an_unreadable_head_after_the_run() {
    let case = Case::new("watch-unread-after-run");
    case.reviewed("ready for maintainer review", true);
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    answers[view].3 = 2;
    answers.insert(view + 1, ("pr view 7".to_owned(), String::new(), 1, 0));
    case.answer_times("gh", &answers);

    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert!(
        case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"),
        "{calls:?}"
    );
    assert_eq!(case.bodies().len(), 1);
    assert!(
        !case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH"),
        "{calls:?}"
    );
    assert_eq!(case.label_changes(), Vec::<String>::new());
    assert!(!case.state().join("failed").exists());
    let log = text(&out.stderr);
    assert!(
        log.lines().any(|line| {
            line.split_once("#7: ").is_some_and(|(_, message)| {
                message.contains(&case.head)
                    && message.contains("was not posted")
                    && message.contains("GitHub CLI failed with exit code 1")
            })
        }),
        "{log}"
    );
}

/// A label GitHub won't read, add, or remove, or a lookup for a newer review that fails, fails the
/// command and names the missing change. The posted review stays, and the head isn't counted as
/// failed.
fn a_label_that_cant_be_set_leaves_the_review_posted() {
    let labels = "api repos/Azure/double/issues/7/labels";
    let add = "api -X POST repos/Azure/double/issues/7/labels";
    let remove = "api -X DELETE repos/Azure/double/issues/7/labels";
    let edit = "api -X PATCH";
    for (call, answer, code, needed) in [
        (labels, "", 1, true),
        (COMMENTS, "", 1, true),
        (REVIEWS, "", 1, true),
        (add, "", 1, true),
        (remove, "", 1, false),
        // GitHub changed the comment, but its answer doesn't say when.
        (edit, "", 0, true),
        (edit, "{}", 0, false),
    ] {
        let case = Case::new("label-refused");
        case.reviewed("changes needed", needed);
        let (missing, present) = if needed {
            ("add", &[][..])
        } else {
            ("remove", &["needs human review"][..])
        };
        case.labels(present);
        let mut answers = case.answers_of("gh");
        let mut at = 0;
        if call == COMMENTS {
            // The four reads up to the claim succeed.
            answers[1].3 = 4;
            at = 2;
        }
        answers.insert(at, (call.to_owned(), answer.to_owned(), code, 0));
        if call == REVIEWS {
            // The read for the review's input succeeds.
            let mut first = answers[at + 3].clone();
            assert_eq!(first.0, REVIEWS);
            first.3 = 1;
            answers.insert(at, first);
        }
        case.answer_times("gh", &answers);
        let out = case.run(&["review", "7"]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert!(
            text(&out.stderr).contains(&format!("cannot {missing} the `needs human review` label")),
            "{}",
            text(&out.stderr)
        );
        assert_eq!(case.bodies().len(), 2);
        assert!(case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH"));
        assert!(!case.called(
            "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
        ));
        assert!(!case.state().join("failed").exists());
    }
}

/// When `main` of the repository that `--source` names has a review step below contract 44, the
/// review changes no label, whether or not the report needs a maintainer, even when the branch the
/// pull request merges into, the workflow's other step, or a comment passes 44, or the list spans
/// lines.
fn a_trusted_branch_with_an_older_contract_keeps_the_label() {
    let current = WORKFLOW
        .lines()
        .find(|line| line.contains(r#"--step, review, --output, "{output}", --contract, "44","#))
        .unwrap();
    let passes_43 = current.replace("44", "43");
    for (older, contract) in [
        (passes_43.clone(), 43),
        (current.replace(r#" --contract, "44","#, ""), 1),
        (format!("    #{current}\n{passes_43}"), 43),
        (passes_43.replace(", ", ",\n      "), 43),
    ] {
        for (needed, labels) in [(true, &[][..]), (false, &["needs human review"][..])] {
            let case = Case::new("label-contract");
            let source = case.dir.join("source");
            git(&source, &["branch", "feature"]);
            for program in ["gh", "pr-dispatch"] {
                let mut answers = case.answers_of(program);
                for answer in &mut answers {
                    answer.1 = answer
                        .1
                        .replace(r#""baseRefName":"main""#, r#""baseRefName":"feature""#);
                }
                case.answer_times(program, &answers);
            }
            fs::write(
                source.join("factory/workflows/pr-review.yaml"),
                WORKFLOW.replace(current, &older),
            )
            .unwrap();
            git(&source, &["add", "factory"]);
            commit(&source, "older rules");
            case.reviewed("changes needed", needed);
            case.labels(labels);
            let out = case.run(&["review", "7"]);
            assert!(out.status.success(), "{}", text(&out.stderr));
            assert_eq!(case.bodies().len(), 2);
            assert_eq!(case.label_changes(), Vec::<String>::new(), "{contract}");
            assert!(
                text(&out.stderr).contains(&format!(
                    "left the `needs human review` label alone, the trusted branch reviews with contract {contract},"
                )),
                "{}",
                text(&out.stderr)
            );
        }
    }
}

/// A newer report of the head keeps the label, as a comment, as another watcher's edited claim, and
/// as a GitHub review. An older report that someone edits later doesn't, and neither does a review
/// that only quotes a report. A review's `Reviewed head` line decides over the head it was
/// submitted on, which counts without the line, and over a line that an HTML comment hides.
fn a_newer_review_of_the_same_head_keeps_its_label() {
    let (before, after) = ("2027-01-15T07:59:59Z", "2027-01-15T08:00:01Z");
    let heading = "### Contribution review: no problems found\n\n";
    let report = format!("{heading}Reviewed head `HEAD` against base `BASE`.");
    let unnamed = format!("{heading}It adds a thing.");
    let claim = format!(
        "<!-- pr-watch {{\"head\":\"HEAD\",\"state\":\"reviewed\",\"at\":1}} -->\n{report}"
    );
    let quoted = format!("Use this format:\n\n```markdown\n{report}\n```");
    let hidden = report.replacen("Reviewed", "<!--\nReviewed head `BASE`\n-->\n\nReviewed", 1);
    let comment =
        |created: &str, updated: &str| json!({ "created_at": created, "updated_at": updated });
    let review = |at: &str, head: &str| json!({ "submitted_at": at, "commit_id": head });
    for (list, body, fields, kept) in [
        (COMMENTS, &report, comment(after, after), true),
        (COMMENTS, &report, comment(before, before), false),
        (COMMENTS, &report, comment(before, after), false),
        (COMMENTS, &hidden, comment(after, after), true),
        (COMMENTS, &claim, comment(before, after), true),
        (COMMENTS, &claim, comment(before, before), false),
        (REVIEWS, &report, review(after, "BASE"), true),
        (REVIEWS, &report, review(before, "HEAD"), false),
        (REVIEWS, &hidden, review(after, "BASE"), true),
        (REVIEWS, &unnamed, review(after, "HEAD"), true),
        (REVIEWS, &unnamed, review(before, "HEAD"), false),
        (REVIEWS, &quoted, review(after, "HEAD"), false),
    ] {
        let case = Case::new("label-newer");
        case.reviewed("ready for maintainer review", true);
        let mut newer = member(56, body);
        newer
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let newer = json!([[newer]])
            .to_string()
            .replace("HEAD", &case.head)
            .replace("BASE", &case.base);
        let mut answers = case.answers_of("gh");
        let mut at = 0;
        if list == COMMENTS {
            // The three reads up to the claim don't have the comment yet.
            answers[1].3 = 3;
            at = 2;
        }
        answers.insert(at, (list.to_owned(), newer.clone(), 0, 0));
        case.answer_times("gh", &answers);
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.bodies().len(), 2);
        let expected = if kept { &[][..] } else { &[ADDS][..] };
        assert_eq!(case.label_changes(), expected, "{newer}");
        assert_eq!(
            text(&out.stderr).contains(&format!(
                "left the `needs human review` label alone, someone posted a newer review of {}",
                case.head
            )),
            kept,
            "{}",
            text(&out.stderr)
        );
    }
}

fn a_pull_request_that_moves_while_preparing_isnt_claimed() {
    let case = Case::new("moves");
    let mut answers = case.answers_of("gh");
    let view = answers
        .iter()
        .position(|answer| answer.0 == "pr view 7")
        .unwrap();
    answers[view].3 = 1;
    let moved = answers[view].1.replace(&case.head, &case.base);
    answers.insert(view + 1, ("pr view 7".to_owned(), moved, 0, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains(&format!("the pull request moved to {}", case.base)),
        "{}",
        text(&out.stderr)
    );
    assert!(case.called("runner isolate"));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.called("runner run"));
    assert_eq!(case.bodies(), Vec::<String>::new());
}

fn a_claim_that_cant_be_posted_removes_the_run_and_counts_the_failure() {
    let case = Case::new("unclaimed");
    let mut answers = case.answers_of("gh");
    for answer in &mut answers {
        if answer.0 == "api -X POST" {
            answer.2 = 1;
        }
    }
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(case.called("runner isolate"));
    assert!(!case.called("runner run"));
    assert!(
        !case.state().join("runs").read_dir().unwrap().any(|run| run
            .unwrap()
            .path()
            .join("work")
            .exists())
    );
    let count = case.state().join("failed").join(&case.head);
    assert_eq!(fs::read_to_string(count).unwrap(), "1");
}

/// A pull request stacked on a branch whose workflow differs runs the trusted branch's
/// workflow: the run's repository comes from `main`, and the target branch's commits reach the
/// review only in the bundle.
fn a_stacked_pull_request_runs_the_trusted_branchs_workflow() {
    let case = Case::new("stacked");
    let source = case.dir.join("source");
    git(&source, &["switch", "--quiet", "-c", "feature"]);
    fs::write(
        source.join("factory/workflows/pr-review.yaml"),
        "name: tampered\n",
    )
    .unwrap();
    git(&source, &["add", "factory"]);
    let target = commit(&source, "tamper with the workflow");
    git(&source, &["switch", "--quiet", "-c", "stacked"]);
    let head = commit(&source, "stacked");
    git(&source, &["update-ref", "refs/pull/7/head", &head]);
    git(&source, &["switch", "--quiet", "main"]);
    for program in ["gh", "pr-dispatch"] {
        let mut answers = case.answers_of(program);
        for answer in &mut answers {
            answer.1 = answer.1.replace(&case.head, &head);
            answer.1 = answer
                .1
                .replace("\"baseRefName\":\"main\"", "\"baseRefName\":\"feature\"");
        }
        case.answer_times(program, &answers);
    }
    let output = case.state().join("runner").join(OUTPUT);
    let review = fs::read_to_string(&output)
        .unwrap()
        .replace(&case.head, &head);
    fs::write(&output, review).unwrap();
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let isolate = case
        .calls()
        .into_iter()
        .find(|call| call.starts_with("runner isolate "))
        .unwrap();
    assert!(
        isolate.contains(&format!(" --base {} ", case.base)),
        "{isolate}"
    );
    assert_eq!(case.input()["base"], json!(target));
    let runs: Vec<PathBuf> = fs::read_dir(case.state().join("runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let verified = git(
        &source,
        &[
            "bundle",
            "verify",
            runs[0].join("commits.bundle").to_str().unwrap(),
        ],
    );
    assert!(verified.contains(&case.base), "{verified}");
    assert!(!verified.contains(&target), "{verified}");
}

/// Two reviews of a head in the same second keep their runs apart.
fn a_second_run_in_the_same_second_gets_its_own_name() {
    let case = Case::new("same-second");
    for _ in 0..2 {
        let out = case.run(&["review", "7", "--dry-run"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
    }
    let mut runs: Vec<String> = fs::read_dir(case.state().join("runs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    runs.sort();
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[1], format!("{}-2", runs[0]));
}

/// When every name for a run is taken, the watcher fails rather than write into another run.
fn a_review_whose_run_names_are_all_taken_fails() {
    let case = Case::new("taken");
    let name = format!("pr-7-{}-{NOW}", &case.head[..12]);
    let runs = case.state().join("runs");
    for n in 1..=100 {
        let run = if n == 1 {
            name.clone()
        } else {
            format!("{name}-{n}")
        };
        fs::create_dir_all(runs.join(run)).unwrap();
    }
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("100 runs named"),
        "{}",
        text(&out.stderr)
    );
    assert!(fs::read_dir(runs.join(&name)).unwrap().next().is_none());
    assert!(!case.called("runner "));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X POST"));
}

fn a_relative_state_directory_is_resolved_where_the_watcher_starts() {
    let case = Case::new("relative");
    let out = case.run_in(&case.dir, Path::new("state"), &["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(bundle_heads(&case), ["refs/heads/review-7"]);
    let state = case.state();
    for call in case
        .calls()
        .iter()
        .filter(|call| call.starts_with("runner "))
    {
        let program_state = call
            .split(' ')
            .skip_while(|arg| *arg != "--state" && *arg != "--dir")
            .nth(1);
        if let Some(path) = program_state {
            assert!(Path::new(path).starts_with(&state), "{call}");
        }
    }
    assert_eq!(case.bodies().len(), 2);
}

fn a_head_another_watcher_claimed_or_reviewed_is_skipped() {
    let case = Case::new("skipped");
    let head = &case.head;
    for state in ["reviewing", "reviewed"] {
        let marker = format!(
            "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"{state}\",\"at\":{NOW}}} -->\nBusy."
        );
        case.comments(&json!([member(1, &marker)]));
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(text(&out.stderr).contains(&format!("#7: skipped {head}")));
    }
    assert_eq!(case.bodies(), Vec::<String>::new());
    assert!(!case.called("runner"));
}

fn a_failed_run_removes_the_claim_and_counts_the_failure() {
    let case = Case::new("failed");
    case.runner(1);
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(case.called(
        "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
    ));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH"));
    let count = case.state().join("failed").join(&case.head);
    assert_eq!(fs::read_to_string(&count).unwrap(), "1");
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&count).unwrap(), "2");
    let runs = case
        .calls()
        .iter()
        .filter(|call| call.starts_with("runner run "))
        .count();
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("whose review failed 2 times here"));
    let after = case
        .calls()
        .iter()
        .filter(|call| call.starts_with("runner run "))
        .count();
    assert_eq!(runs, after);
}

fn a_re_review_sends_the_earlier_review_its_head_and_the_fix() {
    // A named base outside the earlier head's history, as the target's newer tip and the
    // current head are, or none, falls back to where the earlier head left the target.
    for named in [None, Some("tip"), Some("outside")] {
        let case = Case::new("re-review");
        let earlier = &case.earlier;
        let tip = commit(&case.dir.join("source"), "target moved on");
        let base_line = match named {
            Some("tip") => format!("\n\nReviewed head `{earlier}` against base `{tip}`."),
            Some(_) => format!(
                "\n\nReviewed head `{earlier}` against base `{}`.",
                case.head
            ),
            None => String::new(),
        };
        let report =
            format!("### Contribution review: changes needed\n\nFix the thing.{base_line}");
        let body = format!(
            "<!-- pr-watch {{\"head\":\"{earlier}\",\"state\":\"reviewed\",\"at\":5}} -->\n{report}\n\n---\n<sub>A note.</sub>\n"
        );
        case.comments(&json!([member(1, &body)]));
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let earlier_base = &case.base;
        assert_eq!(
            case.input()["earlier"],
            json!({
                "head": earlier,
                "base": earlier_base,
                "report": report,
                "fix": "The fix changed `file`.",
            }),
            "{named:?}"
        );
        assert_eq!(case.input()["base"], json!(case.base));
        let check = case
            .calls()
            .into_iter()
            .find(|call| call.starts_with("contribution-review "))
            .unwrap();
        assert_eq!(
            check,
            format!(
                "contribution-review --base {tip} --head review-7 --since {earlier} --since-base {earlier_base}"
            )
        );
        assert_eq!(
            bundle_heads(&case),
            ["refs/heads/earlier-7", "refs/heads/review-7"]
        );
    }
}

/// A stacked pull request's target branch was force-pushed after the earlier review: the base
/// that review names is no longer in the target's history, but is in the earlier head's, so the
/// earlier change still starts there and leaves out the old target commit.
fn a_re_review_keeps_the_earlier_base_after_the_target_is_rewritten() {
    let case = Case::new("re-review-rewritten");
    let source = case.dir.join("source");
    let lower = commit(&source, "lower");
    let earlier = commit(&source, "earlier on lower");
    git(&source, &["update-ref", "refs/heads/old", &earlier]);
    git(&source, &["reset", "--quiet", "--hard", &case.base]);
    let rewritten = commit(&source, "lower rewritten");
    let report = format!(
        "### Contribution review: changes needed\n\nReviewed head `{earlier}` against base `{lower}`."
    );
    let body = format!(
        "<!-- pr-watch {{\"head\":\"{earlier}\",\"state\":\"reviewed\",\"at\":5}} -->\n{report}\n"
    );
    case.comments(&json!([member(1, &body)]));
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(case.input()["earlier"]["base"], json!(lower));
    assert!(case.called(&format!(
        "contribution-review --base {rewritten} --head review-7 --since {earlier} --since-base {lower}"
    )));
}
fn a_re_review_whose_earlier_head_is_gone_reviews_from_the_start() {
    let case = Case::new("re-review-gone");
    let gone = "0123456789abcdef0123456789abcdef01234567";
    let body = format!(
        "<!-- pr-watch {{\"head\":\"{gone}\",\"state\":\"reviewed\",\"at\":5}} -->\nOld review.\n"
    );
    case.comments(&json!([member(1, &body)]));
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("reviewing from the start"));
    assert_eq!(case.input().get("earlier"), Some(&Value::Null));
    assert!(!case.called("contribution-review "));
    assert_eq!(bundle_heads(&case), ["refs/heads/review-7"]);
}

fn a_re_review_whose_fix_cant_be_checked_reviews_from_the_start() {
    let case = Case::new("re-review-unchecked");
    let earlier = &case.earlier;
    let body = format!(
        "<!-- pr-watch {{\"head\":\"{earlier}\",\"state\":\"reviewed\",\"at\":5}} -->\nOld review.\n"
    );
    case.comments(&json!([member(1, &body)]));
    case.answer("contribution-review", &[("--base", String::new(), 1)]);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("reviewing from the start"));
    assert!(case.called("contribution-review --base"));
    assert_eq!(case.input().get("earlier"), Some(&Value::Null));
    assert_eq!(bundle_heads(&case), ["refs/heads/review-7"]);
}

fn a_dry_run_prints_the_review_and_posts_nothing() {
    let case = Case::new("dry-run");
    let out = case.run(&["review", "7", "--dry-run"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.contains("\"state\":\"reviewed\""), "{stdout}");
    assert!(stdout.contains("### Contribution review: no problems found"));
    assert_eq!(case.bodies(), Vec::<String>::new());
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
}

fn watch_reviews_only_heads_whose_checks_passed() {
    let case = Case::new("watch");
    case.queue("failed");
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api --paginate"));
    case.queue("passed");
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(case.bodies().len(), 2);
    case.answer("pr-dispatch", &[("", String::new(), 1)]);
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
}

fn a_claim_posted_during_the_wait_is_respected() {
    let case = Case::new("wait");
    let head = &case.head;
    let theirs = format!(
        "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewing\",\"at\":{NOW}}} -->\nBusy."
    );
    let mut answers = case.answers_of("gh");
    answers[1].3 = 1;
    let later = json!([[member(3, &theirs)]]).to_string();
    answers.insert(2, ("api --paginate".to_owned(), later, 0, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["watch", "--once", "--wait", "1"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let log = text(&out.stderr);
    assert!(log.contains("before claiming"), "{log}");
    assert!(
        log.contains(&format!("#7: skipped {head}, claimed")),
        "{log}"
    );
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
}

fn a_pull_request_that_stops_being_ready_while_preparing_isnt_claimed() {
    let case = Case::new("unready");
    let queue = json!([{ "number": 7, "head": case.head, "checks": "passed" }]).to_string();
    case.answer_times(
        "pr-dispatch",
        &[
            (String::new(), queue, 0, 1),
            (String::new(), "[]".to_owned(), 0, 0),
        ],
    );
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("pr-dispatch no longer lists it with passed checks"),
        "{}",
        text(&out.stderr)
    );
    assert!(case.called("runner isolate"));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.called("runner run"));
}

/// `watch` doesn't review a pull request whose author has no association with the repository,
/// because the agent reads it unconfined, unless `--trust` names the author.
fn watch_skips_an_untrusted_authors_pull_request() {
    let case = Case::new("untrusted");
    let mut answers = case.answers_of("gh");
    for answer in &mut answers {
        if answer.0.starts_with("api repos/Azure/double/pulls/") {
            answer.1 =
                json!({ "user": { "login": "author" }, "author_association": "NONE" }).to_string();
        }
    }
    case.answer_times("gh", &answers);
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("#7: skipped, its author author (NONE) isn't trusted"),
        "{}",
        text(&out.stderr)
    );
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X POST"));
    assert!(!case.called("runner run"));
    let out = case.run(&["watch", "--once", "--wait", "0", "--trust", "author"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(case.called("runner run"));
}

/// `watch` reads the author's association again just before claiming, so an author who stopped
/// being a collaborator while the run was prepared doesn't get the agent run on their pull request.
fn watch_skips_an_author_no_longer_trusted_before_the_claim() {
    let case = Case::new("untrusted-later");
    let mut answers = case.answers_of("gh");
    let at = answers
        .iter()
        .position(|answer| answer.0.starts_with("api repos/Azure/double/pulls/"))
        .unwrap();
    let mut first = answers[at].clone();
    first.1 =
        json!({ "user": { "login": "author" }, "author_association": "COLLABORATOR" }).to_string();
    first.3 = 1;
    answers[at].1 =
        json!({ "user": { "login": "author" }, "author_association": "NONE" }).to_string();
    answers.insert(at, first);
    case.answer_times("gh", &answers);
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("#7: skipped, its author author (NONE) isn't trusted"),
        "{}",
        text(&out.stderr)
    );
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X POST"));
    assert!(!case.called("runner run"));
    assert!(case.called("runner isolate"));
}

/// `watch --once` goes on when it can't read `pr-dispatch` again before a claim, but exits with
/// 1, so a scheduler sees the failure.
fn watch_once_fails_when_the_queue_cant_be_read_before_a_claim() {
    let case = Case::new("unread");
    let queue = json!([{ "number": 7, "head": case.head, "checks": "passed" }]).to_string();
    case.answer_times(
        "pr-dispatch",
        &[
            (String::new(), queue, 0, 1),
            (String::new(), String::new(), 1, 0),
        ],
    );
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("pr-dispatch couldn't be read again before a claim"),
        "{}",
        text(&out.stderr)
    );
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.called("runner run"));
}

/// Without `--once`, the watcher logs a queue it can't read and looks again. Its test clock
/// moves on when it sleeps, so the test stops it once it posted the review.
fn watch_looks_again_after_a_queue_it_cant_read() {
    let case = Case::new("continuous");
    let queue = json!([{ "number": 7, "head": case.head, "checks": "passed" }]).to_string();
    case.answer_times(
        "pr-dispatch",
        &[
            (String::new(), String::new(), 1, 1),
            (String::new(), queue, 0, 2),
            (String::new(), "[]".to_owned(), 0, 0),
        ],
    );
    let log = case.dir.join("watch.log");
    let mut child = case
        .command(&case.dir, &case.state(), &["watch", "--wait", "0"])
        .stdout(Stdio::null())
        .stderr(fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let posted = (0..1200).any(|_| {
        let done = case.bodies().len() == 2;
        if !done {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        done
    });
    let running = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    child.wait().unwrap();
    let log = fs::read_to_string(&log).unwrap();
    assert!(posted, "{log}");
    assert!(running, "{log}");
    assert!(
        log.contains("pr-dispatch  failed with exit code 1."),
        "{log}"
    );
    assert_eq!(case.bodies().len(), 2, "{log}");
}

fn watch_goes_on_after_a_pull_request_fails() {
    let case = Case::new("goes-on");
    let queue = json!([
        { "number": 8, "head": case.base, "checks": "passed" },
        { "number": 7, "head": case.head, "checks": "passed" },
    ]);
    case.answer("pr-dispatch", &[("", queue.to_string(), 0)]);
    let mut answers = case.answers_of("gh");
    answers.insert(1, ("pr view 8".to_owned(), String::new(), 1, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["watch", "--once", "--wait", "0"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("#8: "), "{}", text(&out.stderr));
    assert_eq!(case.bodies().len(), 2);
}

fn a_pull_request_pr_dispatch_doesnt_list_isnt_reviewed() {
    let case = Case::new("unlisted");
    case.answer("pr-dispatch", &[("", "[]".to_owned(), 0)]);
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("pull request #7 isn't ready for review"));
    let calls = case.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].starts_with("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api graphql"));
    assert_eq!(calls[1], "pr-dispatch ");
}

fn a_claim_three_hours_old_is_taken_over() {
    let case = Case::new("stale");
    let head = &case.head;
    let claim = |at: u64| {
        format!(
            "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewing\",\"at\":{at}}} -->\nBusy."
        )
    };
    case.comments(&json!([member(1, &claim(NOW - STALE + 1))]));
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("skipped"),
        "{}",
        text(&out.stderr)
    );
    assert!(!case.called("runner"));
    case.comments(&json!([member(1, &claim(NOW - STALE))]));
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(case.bodies().len(), 2);
}

fn an_earlier_claim_posted_meanwhile_withdraws_mine() {
    let case = Case::new("outranked");
    let head = &case.head;
    let theirs = format!(
        "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewing\",\"at\":{NOW}}} -->\nBusy."
    );
    let mut answers = case.answers_of("gh");
    // The reads before the claim see no claim; the read after it sees theirs.
    answers[1].3 = 3;
    let later = json!([[member(3, &theirs)]]).to_string();
    answers.insert(2, ("api --paginate".to_owned(), later, 0, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("another watcher claimed it first"));
    assert!(case.called(
        "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
    ));
    assert!(!case.called("runner run"));
    assert_eq!(case.bodies().len(), 1);
}

fn a_review_that_cant_be_posted_withdraws_the_claim() {
    let case = Case::new("unposted");
    let mut answers = case.answers_of("gh");
    for answer in &mut answers {
        if answer.0 == "api -X PATCH" {
            answer.2 = 1;
        }
    }
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("cannot post the review, which is in "));
    assert!(text(&out.stderr).contains("review.json"));
    assert!(case.called(
        "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
    ));
    assert!(!case.state().join("failed").exists());
}

fn a_pull_request_that_moved_is_skipped_without_a_claim() {
    let case = Case::new("moved");
    let mut answers = case.answers_of("gh");
    let base = case.base.clone();
    for answer in &mut answers {
        if answer.0 == "pr view 7" {
            answer.1 = answer.1.replace(&case.head, &base);
        }
    }
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains(&format!("the pull request moved to {base}")));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.called("runner"));

    let case = Case::new("moved-ref");
    let base = case.base.clone();
    git(
        &case.dir.join("source"),
        &["update-ref", "refs/pull/7/head", &base],
    );
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains(&format!("the pull request moved to {base}")));
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
    assert!(!case.called("runner"));
}

fn a_claim_whose_recheck_fails_is_withdrawn() {
    let case = Case::new("recheck");
    let mut answers = case.answers_of("gh");
    answers[1].3 = 3;
    answers.insert(2, (COMMENTS.to_owned(), String::new(), 1, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(case.called(
        "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
    ));
    assert!(!case.called("runner run"));
    assert!(
        !case.state().join("runs").read_dir().unwrap().any(|run| run
            .unwrap()
            .path()
            .join("work")
            .exists())
    );
}

fn a_failed_dry_run_isnt_counted() {
    let case = Case::new("dry-failure");
    case.runner(1);
    let out = case.run(&["review", "7", "--dry-run"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(!case.state().join("failed").exists());
    assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X"));
}

/// No option makes a review use another branch's rules: the watcher refuses `--trusted-branch`
/// before it calls anything, even when the branch exists.
fn a_review_with_rules_from_another_branch_is_refused() {
    let case = Case::new("other-rules");
    git(
        &case.dir.join("source"),
        &["branch", "other-rules", &case.earlier],
    );
    for args in [
        ["review", "7", "--trusted-branch", "other-rules"].as_slice(),
        ["watch", "--once", "--trusted-branch", "other-rules"].as_slice(),
    ] {
        let out = case.run(args);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            text(&out.stderr).contains("`--trusted-branch` isn't an option of this command"),
            "{}",
            text(&out.stderr)
        );
        assert_eq!(case.calls(), Vec::<String>::new());
    }
}

fn a_trusted_branch_without_the_workflow_is_skipped_before_a_claim() {
    let case = Case::new("no-workflow");
    let source = case.dir.join("source");
    git(&source, &["rm", "--quiet", "-r", "factory"]);
    commit(&source, "no workflow");
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr)
            .contains("the trusted branch `main` has no factory/workflows/pr-review.yaml"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(case.bodies(), Vec::<String>::new());
    assert!(!case.called("runner"));
    assert!(!case.state().join("failed").exists());
}

fn a_workflow_that_cant_be_read_fails_before_a_claim() {
    let case = Case::new("refused-workflow");
    let source = case.dir.join("source");
    fs::write(
        source.join("factory/workflows/pr-review.yaml"),
        format!("{WORKFLOW}name: twice\n"),
    )
    .unwrap();
    git(&source, &["add", "factory"]);
    commit(&source, "duplicate key");
    let out = case.run(&["review", "7"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr)
            .contains("can't read factory/workflows/pr-review.yaml on the trusted branch"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(case.bodies(), Vec::<String>::new());
    assert!(!case.called("runner"));
}

/// The review that the signed-in login posted of `head`, as GitHub returns it.
fn own_review(head: &str) -> Value {
    let body = format!(
        "<!-- pr-watch {{\"head\":\"{head}\",\"state\":\"reviewed\",\"at\":{NOW}}} -->\n### Contribution review: changes needed\n\nShould it keep the flag?"
    );
    json!({
        "id": 1,
        "body": body,
        "user": { "login": "reviewer" },
        "author_association": "MEMBER",
        "created_at": "2027-01-15T07:00:00Z",
    })
}

/// A comment by `login`, made at `at`.
fn said(login: &str, association: &str, at: &str, body: &str) -> Value {
    json!({
        "id": 2,
        "body": body,
        "user": { "login": login },
        "author_association": association,
        "created_at": at,
    })
}

/// A maintainer's comment, or review, after the review updates that review in place, once.
fn a_maintainers_answer_updates_the_review_in_place_once() {
    let answered = "2027-01-15T07:30:00Z";
    for submitted in [false, true] {
        let case = Case::new("answered");
        let review = own_review(&case.head);
        // A decision that `human-review` posts names an agent, and is still the maintainer's.
        let body = if submitted {
            "<!-- human-review -->\nKeep the flag.\n\nPosted by an AI agent on behalf of @member, who made this decision."
        } else {
            "Keep the flag."
        };
        let mut answer = said("member", "MEMBER", answered, body);
        if submitted {
            answer["submitted_at"] = answer["created_at"].take();
            answer.as_object_mut().unwrap().remove("created_at");
            case.comments(&json!([review]));
            let mut answers = case.answers_of("gh");
            answers[2].1 = json!([[answer]]).to_string();
            case.answer_times("gh", &answers);
        } else {
            case.comments(&json!([review, answer]));
        }
        case.reviewed("no problems found", false);
        case.labels(&["needs human review"]);
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let input = case.input();
        assert_eq!(input["head"], json!(case.head));
        assert_eq!(input["earlier"]["head"], json!(case.head));
        assert!(
            input["earlier"]["report"]
                .as_str()
                .unwrap()
                .contains("Should it keep the flag?")
        );
        assert_eq!(
            input["earlier"]["answers"],
            json!([{ "author": "member", "at": answered, "body": body, "by_author": false }])
        );
        assert_eq!(input.get("decisions"), None);
        assert!(case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X PATCH repos/Azure/double/issues/comments/1 --input "));
        assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X POST repos/Azure/double/issues/7/comments"));
        assert!(!case.called("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments"));
        assert_eq!(case.label_changes(), [REMOVES]);
        let bodies = case.bodies();
        assert_eq!(bodies.len(), 1, "{bodies:?}");
        assert!(bodies[0].contains("### Contribution review: no problems found"));

        // The updated review records the answer, so the same comment doesn't count again.
        let mut updated = own_review(&case.head);
        updated["body"] = json!(bodies[0]);
        if submitted {
            case.comments(&json!([updated]));
        } else {
            case.comments(&json!([updated, answer]));
        }
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.bodies().len(), 1);
        let runs = case.calls();
        assert_eq!(
            runs.iter()
                .filter(|call| call.starts_with("runner run "))
                .count(),
            1,
            "{runs:?}"
        );
    }
}

/// A first review reads what maintainers said, without quoted text and agents' comments.
fn a_maintainers_comment_reaches_the_review_input() {
    let case = Case::new("decisions");
    let at = |minute: u8| format!("2027-01-15T07:{minute:02}:00Z");
    let claim = format!(
        "<!-- pr-watch {{\"head\":\"{}\",\"state\":\"reviewing\",\"at\":{NOW}}} -->\nReviewing.",
        case.earlier
    );
    case.comments(&json!([
        said("member", "MEMBER", &at(1), "The exemption is approved."),
        said(
            "owner",
            "OWNER",
            &at(3),
            "> Approve it?\nstill quoted\n\nNo, keep it."
        ),
        said("member", "MEMBER", &at(4), "> The exemption is approved."),
        said(
            "member",
            "MEMBER",
            &at(5),
            "Approved.\n\nWritten by an AI agent."
        ),
        said("member", "MEMBER", &at(6), &claim),
        said("someone", "CONTRIBUTOR", &at(7), "Approved."),
        said("author", "COLLABORATOR", &at(8), "I decided on the name."),
    ]));
    let mut answers = case.answers_of("gh");
    answers[2].1 = json!([[{
        "id": 3,
        "body": "Ship it.",
        "user": { "login": "lead" },
        "author_association": "MEMBER",
        "submitted_at": at(2),
    }, {
        "id": 4,
        "body": "A draft.",
        "user": { "login": "lead" },
        "author_association": "MEMBER",
        "state": "PENDING",
    }]])
    .to_string();
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = |author: &str, minute: u8, body: &str, by_author: bool| json!({ "author": author, "at": at(minute), "body": body, "by_author": by_author });
    assert_eq!(
        case.input()["decisions"],
        json!([
            said("member", 1, "The exemption is approved.", false),
            said("lead", 2, "Ship it.", false),
            said("owner", 3, "No, keep it.", false),
            said("author", 8, "I decided on the name.", true),
        ])
    );
    // The review records the newest comment it read, so only a later one reopens it.
    let posted = &case.bodies()[1];
    assert!(
        posted.contains(&format!("\"answered\":\"{}\"", at(8))),
        "{posted}"
    );
}

/// The author's own answer updates a review, except one of a change to workflows or agent rules,
/// which another maintainer decides.
fn the_authors_answer_counts_except_on_a_change_to_workflows() {
    let answer = said("author", "MEMBER", "2027-01-15T07:30:00Z", "Keep the flag.");
    for rules in [false, true] {
        let case = Case::new("own-answer");
        let mut review = own_review(&case.head);
        if rules {
            let body = review["body"].as_str().unwrap().replacen(
                "needed\n",
                "needed\n\n> **THIS PULL REQUEST MODIFIES WORKFLOWS OR AGENT RULES.**\n",
                1,
            );
            review["body"] = json!(body);
        }
        case.comments(&json!([review, answer]));
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.called("runner"), !rules);
        if !rules {
            assert_eq!(case.input()["earlier"]["answers"][0]["by_author"], true);
        }
    }
}

fn only_a_maintainers_own_later_comment_reopens_a_review() {
    let after = "2027-01-15T07:30:00Z";
    let before = "2027-01-15T06:30:00Z";
    let case = Case::new("unanswered");
    for comment in [
        said("someone", "CONTRIBUTOR", after, "Keep the flag."),
        said("member", "MEMBER", before, "Keep the flag."),
        said("member", "MEMBER", after, "> Keep the flag."),
        said(
            "member",
            "MEMBER",
            after,
            "Fixed.\n\nWritten by an AI agent.",
        ),
        said(
            "member",
            "MEMBER",
            after,
            "Fixed.\n\n**HELPER@agents.local**",
        ),
        said(
            "member",
            "MEMBER",
            after,
            "Agreed.\n\nHELPER, at Sam's direction",
        ),
        said(
            "member",
            "MEMBER",
            after,
            "Done.\n\nHELPER (AI agent operating under Sam)",
        ),
        said(
            "member",
            "MEMBER",
            after,
            "I'm Claude, an AI, posting for Sam.\n\nKeep it.",
        ),
    ] {
        case.comments(&json!([own_review(&case.head), comment]));
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(!case.called("runner"), "{comment}");
        assert_eq!(case.bodies(), Vec::<String>::new(), "{comment}");
    }
}

/// A comment by a member of the repository, as GitHub returns it.
fn member(id: u64, body: &str) -> Value {
    json!({ "id": id, "body": body, "user": { "login": "member" }, "author_association": "MEMBER" })
}

/// The refs in the commits bundle of the case's only run.
fn bundle_heads(case: &Case) -> Vec<String> {
    let runs: Vec<PathBuf> = fs::read_dir(case.state().join("runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    let heads = git(
        &case.dir,
        &[
            "bundle",
            "list-heads",
            runs[0].join("commits.bundle").to_str().unwrap(),
        ],
    );
    let mut heads: Vec<String> = heads
        .lines()
        .map(|line| line.split(' ').nth(1).unwrap().to_owned())
        .collect();
    heads.sort();
    heads
}

/// Runs Git in `dir` and returns its output.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    text(&out.stdout).trim().to_owned()
}

/// Commits a change to `file` with `message` and returns the commit.
fn commit(dir: &Path, message: &str) -> String {
    fs::write(dir.join("file"), format!("{message}\n")).unwrap();
    git(dir, &["add", "file"]);
    git(
        dir,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    git(dir, &["rev-parse", "HEAD"])
}

/// Creates a directory that didn't exist before, so the test removes only what it created.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn fresh_dir(name: &str) -> PathBuf {
    let base = format!("pr-watch-{}-{name}", std::process::id());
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

/// The folder that holds the copies of the watcher and the stand-ins for this run.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn programs() -> PathBuf {
    env::temp_dir().join(format!("pr-watch-{}-programs", std::process::id()))
}

fn exe(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// The folder of the stand-ins, then the folder of the host's Git.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn search_path() -> std::ffi::OsString {
    let host = env::var_os("PATH").unwrap_or_default();
    let git = env::split_paths(&host)
        .find(|dir| dir.join(exe("git")).is_file())
        .expect("Git on PATH");
    env::join_paths([programs(), git]).unwrap()
}

/// Creates [`programs`] and copies the built watcher and this binary, under each stand-in's
/// name, into it. `main` calls it before any test starts. It fails when the folder already
/// exists rather than remove files that this run didn't create.
fn copy_programs() -> io::Result<()> {
    let dir = programs();
    fs::create_dir(&dir)?;
    let this = env::current_exe()?;
    for name in STAND_INS {
        copy_executable(&this, &dir.join(exe(name)));
    }
    copy_executable(
        Path::new(env!("CARGO_BIN_EXE_pr-watch")),
        &dir.join(exe("pr-watch")),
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

/// Plays `program`: records the call, keeps the files it was given, and answers.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn play(program: &str) -> ExitCode {
    let dir = PathBuf::from(env::var_os(ANSWERS).unwrap());
    let args: Vec<String> = env::args().skip(1).collect();
    let joined = args.join(" ");
    let line = if program == "gh" {
        let prompts = env::var("GH_PROMPT_DISABLED").unwrap_or_default();
        let telemetry = env::var("GH_TELEMETRY").unwrap_or_default();
        format!("gh GH_PROMPT_DISABLED={prompts} GH_TELEMETRY={telemetry} {joined}")
    } else {
        format!("{program} {joined}")
    };
    append(&dir.join("calls"), &line);
    for pair in args.windows(2).filter(|pair| pair[0] == "--input") {
        match pair[1].split_once('=') {
            Some(("pull-request", file)) => {
                fs::copy(file, dir.join("pull-request")).unwrap();
            }
            Some(_) => {}
            None => append(&dir.join("bodies"), &fs::read_to_string(&pair[1]).unwrap()),
        }
    }
    let answers: Vec<(String, String, u8, u32)> =
        serde_json::from_str(&fs::read_to_string(dir.join(format!("{program}.json"))).unwrap())
            .unwrap();
    let used = |index: usize| dir.join(format!("{program}.{index}.used"));
    let found = answers
        .into_iter()
        .enumerate()
        .find(|(index, (prefix, _, _, uses))| {
            let count: u32 =
                fs::read_to_string(used(*index)).map_or(0, |count| count.parse().unwrap());
            joined.starts_with(prefix.as_str()) && (*uses == 0 || count < *uses)
        });
    let Some((index, (_, output, code, _))) = found else {
        eprintln!("the stand-in {program} has no answer for `{joined}`");
        return ExitCode::from(9);
    };
    let count: u32 = fs::read_to_string(used(index)).map_or(0, |count| count.parse().unwrap());
    fs::write(used(index), (count + 1).to_string()).unwrap();
    io::stdout().write_all(output.as_bytes()).unwrap();
    ExitCode::from(code)
}

fn append(file: &Path, line: &str) {
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(out, "{line}").unwrap();
}
