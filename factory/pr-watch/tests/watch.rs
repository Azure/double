//! The watcher claims, reviews, and posts through the programs it drives.
//!
//! This test binary also plays `gh`, `runner`, `agent-dispatch`, `pr-dispatch`, and
//! `contribution-review`. Before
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
const STAND_INS: [&str; 5] = [
    "gh",
    "runner",
    "agent-dispatch",
    "pr-dispatch",
    "contribution-review",
];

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

/// A contribution report that no watcher posted.
const REPORT: &str = "Human review required.\n\n### Contribution review: changes needed\n\nReviewed head `HEAD` against base `BASE`.";

/// The stand-in GitHub's comparison of a base with a head.
const COMPARE: &str = "api repos/Azure/double/compare/";

/// How old a claim is when another watcher takes it over.
const STALE: u64 = 3 * 60 * 60;

const TESTS: &[harness::Test] = &[
    (
        "the_files_text_says_what_it_leaves_out",
        the_files_text_says_what_it_leaves_out,
    ),
    (
        "the_files_text_says_which_files_are_too_long_together",
        the_files_text_says_which_files_are_too_long_together,
    ),
    (
        "the_diff_ignores_the_operators_attributes",
        the_diff_ignores_the_operators_attributes,
    ),
    (
        "a_re_reviews_fix_holds_a_merge_fix_and_not_the_target_change",
        a_re_reviews_fix_holds_a_merge_fix_and_not_the_target_change,
    ),
    (
        "a_re_reviews_fix_lists_conflicting_paths",
        a_re_reviews_fix_lists_conflicting_paths,
    ),
    (
        "an_older_dispatcher_starts_no_review",
        an_older_dispatcher_starts_no_review,
    ),
    (
        "the_diffs_name_the_files_they_dont_show",
        the_diffs_name_the_files_they_dont_show,
    ),
    (
        "the_commit_comparison_names_binary_files_changed_back",
        the_commit_comparison_names_binary_files_changed_back,
    ),
    (
        "a_workflow_that_doesnt_only_read_is_skipped_before_the_claim",
        a_workflow_that_doesnt_only_read_is_skipped_before_the_claim,
    ),
    (
        "an_agent_argument_that_sets_permissions_is_refused",
        an_agent_argument_that_sets_permissions_is_refused,
    ),
    (
        "a_first_review_claims_the_head_and_edits_the_claim_into_the_review",
        a_first_review_claims_the_head_and_edits_the_claim_into_the_review,
    ),
    (
        "a_maintainer_answer_updates_the_watchers_review_in_place",
        a_maintainer_answer_updates_the_watchers_review_in_place,
    ),
    (
        "a_second_watch_once_does_not_repeat_an_answered_review",
        a_second_watch_once_does_not_repeat_an_answered_review,
    ),
    (
        "a_second_refresh_receives_the_prior_answer_cutoff_and_full_discussion",
        a_second_refresh_receives_the_prior_answer_cutoff_and_full_discussion,
    ),
    (
        "a_newer_excluded_comment_does_not_refresh_a_review",
        a_newer_excluded_comment_does_not_refresh_a_review,
    ),
    (
        "a_first_review_receives_only_maintainer_discussion",
        a_first_review_receives_only_maintainer_discussion,
    ),
    (
        "a_maintainer_answer_does_not_update_another_logins_review",
        a_maintainer_answer_does_not_update_another_logins_review,
    ),
    (
        "an_answer_between_the_recorded_answer_and_the_edit_updates_again",
        an_answer_between_the_recorded_answer_and_the_edit_updates_again,
    ),
    (
        "a_submitted_review_answer_updates_the_review_again",
        a_submitted_review_answer_updates_the_review_again,
    ),
    (
        "a_comment_missed_before_a_delivered_review_refreshes_next_time",
        a_comment_missed_before_a_delivered_review_refreshes_next_time,
    ),
    (
        "a_comment_after_an_empty_comment_read_refreshes_next_time",
        a_comment_after_an_empty_comment_read_refreshes_next_time,
    ),
    (
        "a_refresh_with_both_streams_answered_does_not_repeat",
        a_refresh_with_both_streams_answered_does_not_repeat,
    ),
    (
        "a_review_without_eligible_discussion_receives_an_empty_list",
        a_review_without_eligible_discussion_receives_an_empty_list,
    ),
    (
        "a_failed_refresh_leaves_the_review_and_counts_toward_the_limit",
        a_failed_refresh_leaves_the_review_and_counts_toward_the_limit,
    ),
    (
        "a_rejected_refresh_edit_keeps_the_review",
        a_rejected_refresh_edit_keeps_the_review,
    ),
    (
        "an_answer_during_the_run_is_refreshed_next_time",
        an_answer_during_the_run_is_refreshed_next_time,
    ),
    (
        "a_first_answer_during_an_empty_review_refreshes_it_next_time",
        a_first_answer_during_an_empty_review_refreshes_it_next_time,
    ),
    (
        "a_refresh_does_not_publish_when_the_head_moves",
        a_refresh_does_not_publish_when_the_head_moves,
    ),
    (
        "a_refresh_whose_comment_changed_during_the_run_is_not_published",
        a_refresh_whose_comment_changed_during_the_run_is_not_published,
    ),
    (
        "a_refresh_does_not_adopt_a_newer_comment_version_during_preparation",
        a_refresh_does_not_adopt_a_newer_comment_version_during_preparation,
    ),
    ("a_refresh_corrects_the_label", a_refresh_corrects_the_label),
    (
        "a_refresh_does_not_change_the_label_after_its_comment_is_edited_again",
        a_refresh_does_not_change_the_label_after_its_comment_is_edited_again,
    ),
    (
        "a_dry_run_refresh_neither_writes_nor_counts_failures",
        a_dry_run_refresh_neither_writes_nor_counts_failures,
    ),
    (
        "a_head_another_watcher_claimed_or_reviewed_is_skipped",
        a_head_another_watcher_claimed_or_reviewed_is_skipped,
    ),
    (
        "a_head_someone_else_reviewed_is_skipped",
        a_head_someone_else_reviewed_is_skipped,
    ),
    (
        "a_head_reviewed_against_another_base_is_reviewed_again",
        a_head_reviewed_against_another_base_is_reviewed_again,
    ),
    (
        "a_base_that_cant_be_compared_starts_no_review",
        a_base_that_cant_be_compared_starts_no_review,
    ),
    (
        "a_review_someone_else_posts_during_the_run_withdraws_the_claim",
        a_review_someone_else_posts_during_the_run_withdraws_the_claim,
    ),
    (
        "a_re_review_starts_from_someone_elses_report",
        a_re_review_starts_from_someone_elses_report,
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
        "a_new_head_re_review_receives_the_maintainer_discussion",
        a_new_head_re_review_receives_the_maintainer_discussion,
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
                (COMPARE, merge_base(&case.base), 0),
            ],
        );
        case.runner(0);
        case.answer(
            "agent-dispatch",
            &[("--supports read-only", "read-only\n".to_owned(), 0)],
        );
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

    /// Makes pull request 7's head `head`, for GitHub, the dispatcher, and the review.
    fn moves_to(&mut self, head: &str) {
        let source = self.dir.join("source");
        git(&source, &["update-ref", "refs/pull/7/head", head]);
        for program in ["gh", "pr-dispatch"] {
            let mut answers = self.answers_of(program);
            for answer in &mut answers {
                answer.1 = answer.1.replace(&self.head, head);
            }
            self.answer_times(program, &answers);
        }
        let output = self.state().join("runner").join(OUTPUT);
        let review = fs::read_to_string(&output).unwrap();
        fs::write(&output, review.replace(&self.head, head)).unwrap();
        head.clone_into(&mut self.head);
    }

    /// Makes GitHub list a review of `earlier` by a member.
    fn reviewed_earlier(&self) {
        let body = format!(
            "<!-- pr-watch {{\"head\":\"{}\",\"state\":\"reviewed\",\"at\":5}} -->\nOld review.\n",
            self.earlier
        );
        self.comments(&json!([member(1, &body)]));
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

    /// Runs the watcher with `args`, then `-- copilot --model stand-in`.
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
            .args(["--", "copilot", "--model", "stand-in"])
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

    /// Makes GitHub's `list`, the comments or the reviews, hold a member's review of the head after
    /// `reads` reads without it. `body` can name the head as `HEAD` and the base as `BASE`.
    fn theirs(&self, list: &str, body: &str, state: &str, reads: u32) {
        let body = body.replace("HEAD", &self.head).replace("BASE", &self.base);
        let mut found = member(56, &body);
        if list == REVIEWS {
            let fields = found.as_object_mut().unwrap();
            fields.insert("state".to_owned(), json!(state));
            fields.insert("commit_id".to_owned(), json!(self.head));
        }
        let mut answers = self.answers_of("gh");
        let index = answers.iter().position(|answer| answer.0 == list).unwrap();
        let answer = (list.to_owned(), json!([[found]]).to_string(), 0, 0);
        if reads == 0 {
            answers[index] = answer;
        } else {
            answers[index].3 = reads;
            answers.insert(index + 1, answer);
        }
        self.answer_times("gh", &answers);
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
        run.ends_with(" -- agent-dispatch copilot --model stand-in"),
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
    for name in ["diff", "files", "commits", "fix"] {
        assert!(run.contains(&format!(" --input {name}=")), "{run}");
    }
    let diff = evidence(&case, "diff");
    assert!(
        diff.starts_with(&format!(
            "## This is the diff from {} to {head}\n\nComplete.\n",
            case.base
        )),
        "{diff}"
    );
    assert!(diff.contains("\n+head\n"), "{diff}");
    let files = evidence(&case, "files");
    assert!(files.contains("\n1|head\n"), "{files}");
    let commits = evidence(&case, "commits");
    let order = [&case.earlier, head].map(|sha| commits.find(&format!("commit {sha}")).unwrap());
    assert!(order[0] < order[1], "{commits}");
    assert!(evidence(&case, "fix").starts_with("This is a first review"));
    assert!(!case.called("contribution-review"));
    let api: Vec<String> = case
        .calls()
        .into_iter()
        .filter(|call| call.contains(" api "))
        .collect();
    // The watcher reads the comments and the reviews before the claim, twice, after it, and before
    // it posts the review.
    assert_eq!(api.len(), 12, "{api:?}");
    for call in api {
        assert!(call.contains(" --hostname github.com"), "{call}");
    }
}

const ANSWER_CREATED: &str = "2027-01-15T07:00:00Z";

/// The fix text a review receives when only the maintainers' discussion changed since the
/// watcher's own review of the same head and base.
const NO_CODE_CHANGED: &str =
    "No code changed since the earlier review; the maintainers' discussion changed.";

const CAPTURE_FIX: &str = "PR_WATCH_TEST_CAPTURE_FIX";
const GH_AFTER_INPUT: &str = "PR_WATCH_TEST_GH_AFTER_INPUT";
const REFRESH_PATCH: &str = "PATCH repos/Azure/double/issues/comments/42";

/// The arguments of one look at the queue.
const WATCH_ONCE: [&str; 4] = ["watch", "--once", "--wait", "0"];

fn answered_review_comments(case: &Case, login: &str) -> (Value, String) {
    let report = format!(
        "### Contribution review: changes needed\n\nReviewed head `{}` against base `{}`.\n\nWhy is this check needed?",
        case.head, case.base
    );
    let marker = json!({"head": case.head, "base": case.base, "state": "reviewed", "at": NOW});
    let body = format!(
        "<!-- pr-watch {marker} -->\n{report}\n\n---\n<sub>Earlier review by the watcher.</sub>\n"
    );
    (
        json!([
            {"id": 42, "user": {"login": login}, "author_association": "MEMBER", "body": body,
             "created_at": "2027-01-15T05:00:00Z", "updated_at": "2027-01-15T06:00:00Z"},
            {"id": 43, "user": {"login": "maintainer"}, "author_association": "OWNER",
             "body": "The check is required.", "created_at": ANSWER_CREATED}
        ]),
        report,
    )
}

fn comment_writes(calls: &[String]) -> Vec<&str> {
    calls
        .iter()
        .filter_map(|call| {
            let (_, write) = call.split_once(" api -X ")?;
            let (method, rest) = write.split_once(' ')?;
            let path = rest.split_whitespace().next()?;
            (matches!(method, "POST" | "PATCH" | "DELETE")
                && (path.ends_with("/comments") || path.contains("/issues/comments/")))
            .then(|| write.split_once(" --").unwrap().0)
        })
        .collect()
}

fn runner_runs(calls: &[String]) -> usize {
    calls
        .iter()
        .filter(|call| call.starts_with("runner run "))
        .count()
}

fn review_marker(body: &str) -> Value {
    let line = body.lines().next().unwrap();
    let marker = line
        .strip_prefix("<!-- pr-watch ")
        .unwrap()
        .strip_suffix(" -->")
        .unwrap();
    serde_json::from_str(marker).unwrap()
}

fn a_maintainer_answer_updates_the_watchers_review_in_place() {
    let case = Case::new("answer-in-place");
    let (comments, old_report) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let delivered = case.answers().join("delivered-fix");
    let out = case
        .command(&case.dir, &case.state(), &WATCH_ONCE)
        .env(CAPTURE_FIX, &delivered)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let input = case.input();
    assert_eq!(input["head"], case.head);
    assert_eq!(input["base"], case.base);
    assert_eq!(
        input["earlier"],
        json!({"head": case.head, "base": case.base, "report": old_report, "fix": ""})
    );
    assert_eq!(
        input["discussion"],
        json!([{"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."}])
    );
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("contribution-review "))
    );
    assert_eq!(
        comment_writes(&calls),
        ["PATCH repos/Azure/double/issues/comments/42"]
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    let marker = review_marker(&bodies[0]);
    assert_eq!(marker["head"], case.head);
    assert_eq!(marker["base"], case.base);
    assert_eq!(marker["state"], "reviewed");
    assert_eq!(marker["answered"], ANSWER_CREATED);
    let runner_review: Value = serde_json::from_str(
        &fs::read_to_string(case.state().join("runner").join(OUTPUT)).unwrap(),
    )
    .unwrap();
    let (_, after_marker) = bodies[0].split_once('\n').unwrap();
    let (posted_report, _) = after_marker.rsplit_once("\n\n---\n").unwrap();
    assert_eq!(posted_report, runner_review["report"], "{}", bodies[0]);
    assert_eq!(
        fs::read(&delivered).expect("the runner stand-in captured its fix input"),
        NO_CODE_CHANGED.as_bytes(),
        "{}",
        delivered.display()
    );
    let fix = evidence(&case, "fix");
    assert_eq!(fix, NO_CODE_CHANGED);
    assert!(!fix.contains("first review"), "{fix}");
    let runs: Vec<_> = fs::read_dir(case.state().join("runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(!runs[0].join("claim.json").exists());
}

/// Refreshes the signed-in watcher's review 42 once, requiring one runner run and one PATCH whose
/// marker records the answer's exact creation time. Then feeds the PATCH body back as comment 42,
/// with its original creation time and the PATCH response's `updated_at`, beside the same answer.
/// Returns those comments, the number of calls so far, and the bodies so far.
fn refresh_then_replay(case: &Case) -> (Value, usize, Vec<String>) {
    let (mut comments, _) = answered_review_comments(case, "reviewer");
    case.comments(&comments);
    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    assert_eq!(
        comment_writes(&first_calls),
        ["PATCH repos/Azure/double/issues/comments/42"]
    );
    let first_bodies = case.bodies();
    assert_eq!(first_bodies.len(), 1, "{first_bodies:?}");
    assert_eq!(review_marker(&first_bodies[0])["answered"], ANSWER_CREATED);
    comments[0]["body"] = json!(first_bodies[0]);
    comments[0]["updated_at"] = json!(POSTED);
    (comments, first_calls.len(), first_bodies)
}

fn a_second_watch_once_does_not_repeat_an_answered_review() {
    let case = Case::new("answer-once");
    let (comments, first_calls, first_bodies) = refresh_then_replay(&case);
    case.comments(&comments);

    let out = case.run(&WATCH_ONCE);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(
        log.contains(&format!("#7: skipped {}, reviewed", case.head)),
        "{log}"
    );
    let calls = case.calls();
    let second_calls = &calls[first_calls..];
    assert!(
        !second_calls.iter().any(|call| call.starts_with("runner ")),
        "{second_calls:?}"
    );
    assert!(comment_writes(second_calls).is_empty(), "{second_calls:?}");
    assert_eq!(case.bodies(), first_bodies);
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
}

fn a_second_refresh_receives_the_prior_answer_cutoff_and_full_discussion() {
    let case = Case::new("prior-answer-cutoff");
    let (mut comments, _) = answered_review_comments(&case, "reviewer");
    let before = "2027-01-15T06:30:00Z";
    comments.as_array_mut().unwrap().push(json!({
        "id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "Why is the check needed?", "created_at": before
    }));
    case.comments(&comments);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    assert_eq!(comment_writes(&first_calls), [REFRESH_PATCH]);
    let first_input = case.input();
    assert!(first_input.get("answered").is_none(), "{first_input}");
    let bodies = case.bodies();
    let marker = review_marker(&bodies[0]);
    assert_eq!(marker["answered"], ANSWER_CREATED);

    comments[0]["body"] = json!(bodies[0]);
    comments[0]["updated_at"] = json!(POSTED);
    let after = "2027-01-15T07:30:00Z";
    comments.as_array_mut().unwrap().push(json!({
        "id": 45, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "It also runs on main.", "created_at": after
    }));
    case.comments(&comments);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(comment_writes(second_calls), [REFRESH_PATCH]);
    let second_input = case.input();
    assert_eq!(
        second_input["discussion"],
        json!([
            {"author": "maintainer", "at": before, "body": "Why is the check needed?"},
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": after, "body": "It also runs on main."}
        ])
    );
    assert!(
        second_input["earlier"].get("answered").is_none(),
        "{second_input}"
    );
    assert_eq!(second_input.get("answered"), marker.get("answered"));
}

fn a_newer_excluded_comment_does_not_refresh_a_review() {
    let case = Case::new("excluded-after-answer");
    let (mut comments, report) = answered_review_comments(&case, "reviewer");
    let marker = json!({
        "head": case.head, "base": case.base, "state": "reviewed", "at": NOW,
        "answered": ANSWER_CREATED
    });
    comments[0]["body"] = json!(format!(
        "<!-- pr-watch {marker} -->\n{report}\n\n---\n<sub>Earlier review by the watcher.</sub>\n"
    ));
    comments[0]["updated_at"] = json!(POSTED);
    let newer = "2027-01-15T09:00:00Z";
    let unrelated = json!({"head": case.earlier, "state": "reviewing", "at": NOW});
    let unmarked_report = REPORT
        .replace("HEAD", &case.earlier)
        .replace("BASE", &case.base);
    comments.as_array_mut().unwrap().extend([
        json!({"id": 44, "body": "Author comment", "user": {"login": "AuThOr"},
               "author_association": "MEMBER", "created_at": newer}),
        json!({"id": 45, "body": "Watcher comment", "user": {"login": "ReViEwEr"},
               "author_association": "MEMBER", "created_at": newer}),
        json!({"id": 46, "body": "Outsider comment", "user": {"login": "outsider"},
               "author_association": "CONTRIBUTOR", "created_at": newer}),
        json!({"id": 47, "body": format!("<!-- pr-watch {unrelated} -->\nReviewing another head."),
               "user": {"login": "maintainer"}, "author_association": "MEMBER", "created_at": newer}),
        json!({"id": 48, "body": unmarked_report, "user": {"login": "maintainer"},
               "author_association": "MEMBER", "created_at": newer}),
    ]);
    case.comments(&comments);
    let reviews = json!([[
        {"id": 49, "body": "Draft answer", "user": {"login": "maintainer"},
         "author_association": "MEMBER", "state": "PENDING", "commit_id": case.head,
         "submitted_at": newer},
        {"id": 50, "body": "", "user": {"login": "maintainer"},
         "author_association": "MEMBER", "state": "COMMENTED", "commit_id": case.head,
         "submitted_at": newer}
    ]]);
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = reviews.to_string();
    case.answer_times("gh", &answers);

    let out = case.run(&["watch", "--once", "--wait", "0", "--trust", "outsider"]);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(
        log.contains(&format!("#7: skipped {}, reviewed", case.head)),
        "{log}"
    );
    let calls = case.calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("runner ")),
        "{calls:?}"
    );
    assert!(comment_writes(&calls).is_empty(), "{calls:?}");
    assert_eq!(case.bodies(), Vec::<String>::new());
}

fn a_rejected_refresh_edit_keeps_the_review() {
    let case = Case::new("answer-edit-rejected");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let mut answers = case.answers_of("gh");
    let patch = answers
        .iter()
        .position(|answer| answer.0 == "api -X PATCH")
        .unwrap();
    answers.insert(
        patch,
        (format!("api -X {REFRESH_PATCH}"), String::new(), 1, 0),
    );
    case.answer_times("gh", &answers);

    let out = case.run(&WATCH_ONCE);
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    assert_eq!(comment_writes(&calls), [REFRESH_PATCH], "{calls:?}");
    let log = text(&out.stderr);
    assert!(log.contains("GitHub CLI failed with exit code 1"), "{log}");
}

/// Gives GitHub a different answer as soon as the runner has copied its pull request input.
fn watch_with_github_change(case: &Case, prefix: &str, output: String) -> Output {
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == prefix)
        .unwrap()
        .1 = output;
    let later = case.answers().join("gh-during-run.json");
    fs::write(&later, serde_json::to_vec(&answers).unwrap()).unwrap();
    case.command(&case.dir, &case.state(), &WATCH_ONCE)
        .env(GH_AFTER_INPUT, later)
        .output()
        .unwrap()
}

fn an_answer_during_the_run_is_refreshed_next_time() {
    let case = Case::new("answer-during-run");
    let (mut comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let later = "2027-01-15T07:30:00Z";
    comments.as_array_mut().unwrap().push(json!({
        "id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "It also runs on main.", "created_at": later
    }));
    let out = watch_with_github_change(&case, COMMENTS, json!([comments]).to_string());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    assert_eq!(comment_writes(&first_calls), [REFRESH_PATCH]);
    let first_discussion = json!([
        {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."}
    ]);
    assert_eq!(case.input()["discussion"], first_discussion);
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(review_marker(&bodies[0])["answered"], ANSWER_CREATED);

    comments[0]["body"] = json!(bodies[0]);
    comments[0]["updated_at"] = json!(POSTED);
    case.comments(&comments);
    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(comment_writes(second_calls), [REFRESH_PATCH]);
    assert_eq!(
        case.input()["discussion"],
        json!([
            first_discussion[0],
            {"author": "maintainer", "at": later, "body": "It also runs on main."}
        ])
    );
}

fn a_first_answer_during_an_empty_review_refreshes_it_next_time() {
    let case = Case::new("first-answer-during-empty-review");
    let mut comments = json!([{
        "id": 56, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "The check is required.", "created_at": ANSWER_CREATED
    }]);
    let out = watch_with_github_change(&case, COMMENTS, json!([comments]).to_string());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    let first_input = case.input();
    assert_eq!(first_input.get("earlier"), Some(&Value::Null));
    assert_eq!(first_input["discussion"], json!([]));
    let patch = "PATCH repos/Azure/double/issues/comments/55";
    assert_eq!(
        comment_writes(&first_calls),
        ["POST repos/Azure/double/issues/7/comments", patch]
    );
    let bodies = case.bodies();
    assert_eq!(review_marker(&bodies[0])["state"], "reviewing");
    let marker = review_marker(&bodies[1]);
    assert_eq!(marker["state"], "reviewed");

    comments.as_array_mut().unwrap().push(json!({
        "id": 55, "user": {"login": "reviewer"}, "author_association": "MEMBER",
        "body": bodies[1], "created_at": "2027-01-15T06:00:00Z", "updated_at": POSTED
    }));
    case.comments(&comments);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(marker["answered"], "");
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(comment_writes(second_calls), [patch]);
    let second_input = case.input();
    assert_eq!(second_input["answered"], "");
    assert_eq!(
        second_input["discussion"],
        json!([{"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."}])
    );
}

fn a_refresh_does_not_publish_when_the_head_moves() {
    let case = Case::new("answer-head-moved");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let view = case
        .answers_of("gh")
        .into_iter()
        .find(|answer| answer.0 == "pr view 7")
        .unwrap();
    let moved = view.1.replace(&case.head, &case.base);

    let out = watch_with_github_change(&case, &view.0, moved);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let run = calls
        .iter()
        .position(|call| call.starts_with("runner run "))
        .unwrap();
    assert!(
        calls[run + 1..]
            .iter()
            .any(|call| call.contains(" pr view 7 ")),
        "{calls:?}"
    );
    assert!(comment_writes(&calls).is_empty(), "{calls:?}");
}

fn a_refresh_whose_comment_changed_during_the_run_is_not_published() {
    let case = Case::new("answer-comment-changed");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    case.labels(&["bug"]);
    case.reviewed("ready for maintainer review", true);
    let mut changed = comments;
    changed[0]["updated_at"] = json!("2027-01-15T07:50:00Z");

    let out = watch_with_github_change(&case, COMMENTS, json!([changed]).to_string());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let run = calls
        .iter()
        .position(|call| call.starts_with("runner run "))
        .unwrap();
    assert!(
        calls[run + 1..].iter().any(|call| call.contains(COMMENTS)),
        "{calls:?}"
    );
    assert!(comment_writes(&calls).is_empty(), "{calls:?}");
    assert!(case.label_changes().is_empty(), "{calls:?}");
    assert_eq!(case.bodies(), Vec::<String>::new());
    assert!(!case.state().join("failed").exists());
}

fn a_refresh_does_not_adopt_a_newer_comment_version_during_preparation() {
    let case = Case::new("answer-comment-changed-during-preparation");
    let (mut comments, _) = answered_review_comments(&case, "reviewer");
    comments.as_array_mut().unwrap().push(json!({
        "id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "It also runs on main.", "created_at": "2027-01-15T07:30:00Z"
    }));
    case.comments(&comments);
    case.labels(&["bug"]);
    case.reviewed("ready for maintainer review", true);

    let mut changed = comments;
    let body = changed[0]["body"].as_str().unwrap();
    let mut marker = review_marker(body);
    marker["answered"] = json!(ANSWER_CREATED);
    marker["answered_reviews"] = json!("");
    let (_, report) = body.split_once('\n').unwrap();
    changed[0]["body"] = json!(format!("<!-- pr-watch {marker} -->\n{report}"));
    changed[0]["updated_at"] = json!("2027-01-15T07:50:00Z");
    let mut answers = case.answers_of("gh");
    let index = answers
        .iter()
        .position(|answer| answer.0 == COMMENTS)
        .unwrap();
    answers[index].3 = 1;
    answers.insert(
        index + 1,
        (COMMENTS.to_owned(), json!([changed]).to_string(), 0, 0),
    );
    case.answer_times("gh", &answers);

    let out = case.run(&WATCH_ONCE);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    let calls = case.calls();
    let mut reads = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| call.contains(COMMENTS));
    let (input, _) = reads.next().unwrap();
    let (confirmation, _) = reads.next().unwrap();
    assert!(
        calls[input + 1..confirmation]
            .iter()
            .any(|call| call.starts_with("runner isolate ")),
        "{calls:?}"
    );
    assert_eq!(comment_writes(&calls), Vec::<&str>::new(), "{calls:?}");
    assert_eq!(runner_runs(&calls), 0, "{calls:?}");
    assert!(case.bodies().is_empty(), "{calls:?}");
    assert!(case.label_changes().is_empty(), "{calls:?}");
    assert!(!case.state().join("failed").exists());
    assert!(
        log.lines().any(|line| line.contains("#7:")
            && line.contains("skipped")
            && line.contains("comment 42 changed during preparation")),
        "{log}"
    );
}

fn a_refresh_corrects_the_label() {
    let case = Case::new("answer-label-add");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    case.labels(&["bug"]);
    case.reviewed("ready for maintainer review", true);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    assert_eq!(comment_writes(&calls), [REFRESH_PATCH]);
    assert_eq!(case.label_changes(), [ADDS]);
    let at = |part: &str| calls.iter().position(|call| call.contains(part)).unwrap();
    assert!(at(REFRESH_PATCH) < at(ADDS), "{calls:?}");
}

fn a_refresh_does_not_change_the_label_after_its_comment_is_edited_again() {
    let case = Case::new("answer-comment-changed-after-edit");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    case.labels(&["bug"]);
    case.reviewed("ready for maintainer review", true);

    let mut changed = comments;
    changed[0]["updated_at"] = json!("2027-01-15T08:00:01Z");
    let mut answers = case.answers_of("gh");
    let index = answers
        .iter()
        .position(|answer| answer.0 == COMMENTS)
        .unwrap();
    answers[index].3 = 3;
    answers.insert(
        index + 1,
        (COMMENTS.to_owned(), json!([changed]).to_string(), 0, 0),
    );
    case.answer_times("gh", &answers);

    let out = case.run(&WATCH_ONCE);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    assert_eq!(comment_writes(&calls), [REFRESH_PATCH]);
    assert_eq!(case.bodies().len(), 1, "{calls:?}");
    let mut reads = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| call.contains(COMMENTS));
    let (before_edit, _) = reads.nth(2).unwrap();
    let (after_edit, _) = reads.next().unwrap();
    let patch = calls
        .iter()
        .position(|call| call.contains(REFRESH_PATCH))
        .unwrap();
    assert!(before_edit < patch && patch < after_edit, "{calls:?}");
    assert!(!case.state().join("failed").exists());
    assert_eq!(case.label_changes(), Vec::<String>::new(), "{calls:?}");
    assert!(
        log.lines().any(
            |line| line.contains("left the `needs human review` label alone")
                && line.contains("comment 42 changed")
        ),
        "{log}"
    );
}

/// An answer newer than the recorded `answered` time but older than the refreshed comment's
/// `updated_at` still refreshes the review, so the cutoff is `answered`, not the edit time.
fn an_answer_between_the_recorded_answer_and_the_edit_updates_again() {
    let case = Case::new("answer-between");
    let (mut comments, first_calls, first_bodies) = refresh_then_replay(&case);
    let between = "2027-01-15T07:30:00Z";
    assert!(ANSWER_CREATED < between && between < POSTED);
    comments.as_array_mut().unwrap().push(json!({
        "id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "It also runs on main.", "created_at": between
    }));
    case.comments(&comments);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(
        comment_writes(second_calls),
        ["PATCH repos/Azure/double/issues/comments/42"]
    );
    let runner_review: Value = serde_json::from_str(
        &fs::read_to_string(case.state().join("runner").join(OUTPUT)).unwrap(),
    )
    .unwrap();
    let input = case.input();
    let earlier = json!({
        "head": case.head, "base": case.base, "report": runner_review["report"], "fix": ""
    });
    assert_eq!(input["earlier"], earlier);
    assert_eq!(
        input["discussion"],
        json!([
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": between, "body": "It also runs on main."}
        ])
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert_eq!(bodies[0], first_bodies[0]);
    let marker = review_marker(&bodies[1]);
    assert_eq!(marker["head"], case.head);
    assert_eq!(marker["base"], case.base);
    assert_eq!(marker["state"], "reviewed");
    assert_eq!(marker["answered"], between);
}

fn a_submitted_review_answer_updates_the_review_again() {
    let case = Case::new("submitted-review-answer");
    let (comments, first_calls, first_bodies) = refresh_then_replay(&case);
    let submitted = "2027-01-15T07:30:00Z";
    assert!(ANSWER_CREATED < submitted && submitted < POSTED);
    case.comments(&comments);
    let reviews = json!([[
        {"id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
         "body": "It also runs on main.", "state": "COMMENTED", "commit_id": case.head,
         "submitted_at": submitted}
    ]]);
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = reviews.to_string();
    case.answer_times("gh", &answers);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(
        comment_writes(second_calls),
        ["PATCH repos/Azure/double/issues/comments/42"]
    );
    let runner_review: Value = serde_json::from_str(
        &fs::read_to_string(case.state().join("runner").join(OUTPUT)).unwrap(),
    )
    .unwrap();
    let input = case.input();
    let earlier = json!({
        "head": case.head, "base": case.base, "report": runner_review["report"], "fix": ""
    });
    assert_eq!(input["earlier"], earlier);
    assert_eq!(
        input["discussion"],
        json!([
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": submitted, "body": "It also runs on main."}
        ])
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert_eq!(bodies[0], first_bodies[0]);
    let marker = review_marker(&bodies[1]);
    assert_eq!(marker["head"], case.head);
    assert_eq!(marker["base"], case.base);
    assert_eq!(marker["state"], "reviewed");
    assert_eq!(marker["answered"], ANSWER_CREATED);
    assert_eq!(marker["answered_reviews"], submitted);
}

fn a_comment_missed_before_a_delivered_review_refreshes_next_time() {
    let case = Case::new("comment-missed-before-review");
    let (mut comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let reviewed_at = "2027-01-15T07:45:00Z";
    let review = json!({
        "id": 46, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "Please explain the check.", "state": "COMMENTED", "commit_id": case.head,
        "submitted_at": reviewed_at
    });
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = json!([[review]]).to_string();
    case.answer_times("gh", &answers);
    let missed = "2027-01-15T07:30:00Z";
    let comment = json!({
        "id": 44, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "It also runs on main.", "created_at": missed
    });

    let during = json!([[comments[0], comments[1], comment]]);
    let out = watch_with_github_change(&case, COMMENTS, during.to_string());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    assert_eq!(comment_writes(&first_calls), [REFRESH_PATCH]);
    let first_input = case.input();
    assert!(first_input.get("answered").is_none(), "{first_input}");
    assert_eq!(
        first_input["discussion"],
        json!([
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": reviewed_at, "body": "Please explain the check."}
        ])
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    let first_marker = review_marker(&bodies[0]);
    assert_eq!(first_marker["answered"], ANSWER_CREATED);
    assert_eq!(first_marker["answered_reviews"], reviewed_at);

    comments[0]["body"] = json!(bodies[0]);
    comments[0]["updated_at"] = json!(POSTED);
    case.comments(&json!([comments[0], comments[1], comment]));
    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(comment_writes(second_calls), [REFRESH_PATCH]);
    let second_input = case.input();
    assert_eq!(second_input["answered"], ANSWER_CREATED);
    assert!(
        missed > second_input["answered"].as_str().unwrap(),
        "{second_input}"
    );
    assert_eq!(
        second_input["discussion"],
        json!([
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": missed, "body": "It also runs on main."},
            {"author": "maintainer", "at": reviewed_at, "body": "Please explain the check."}
        ])
    );
    assert!(
        second_input["earlier"].get("answered").is_none(),
        "{second_input}"
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    let second_marker = review_marker(&bodies[1]);
    assert_eq!(second_marker["answered"], missed);
    assert_eq!(second_marker["answered_reviews"], reviewed_at);
}

fn a_comment_after_an_empty_comment_read_refreshes_next_time() {
    let case = Case::new("comment-after-empty-read");
    let reviewed_at = "2027-01-15T07:45:00Z";
    let review = json!({
        "id": 46, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "Please explain the check.", "state": "COMMENTED", "commit_id": case.head,
        "submitted_at": reviewed_at
    });
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = json!([[review]]).to_string();
    case.answer_times("gh", &answers);
    let comment = json!({
        "id": 56, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "The check is required.", "created_at": ANSWER_CREATED
    });

    let out = watch_with_github_change(&case, COMMENTS, json!([[comment]]).to_string());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    let patch = "PATCH repos/Azure/double/issues/comments/55";
    assert_eq!(
        comment_writes(&first_calls),
        ["POST repos/Azure/double/issues/7/comments", patch]
    );
    let first_input = case.input();
    assert_eq!(first_input.get("earlier"), Some(&Value::Null));
    assert_eq!(
        first_input["discussion"],
        json!([{"author": "maintainer", "at": reviewed_at, "body": "Please explain the check."}])
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    let marker = review_marker(&bodies[1]);
    assert_eq!(marker["state"], "reviewed");
    assert_eq!(marker["answered"], "");
    assert_eq!(marker["answered_reviews"], reviewed_at);

    case.comments(&json!([
        comment,
        {"id": 55, "user": {"login": "reviewer"}, "author_association": "MEMBER",
         "body": bodies[1], "created_at": "2027-01-15T06:00:00Z", "updated_at": POSTED}
    ]));
    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert_eq!(runner_runs(second_calls), 1, "{second_calls:?}");
    assert_eq!(comment_writes(second_calls), [patch]);
    let second_input = case.input();
    assert_eq!(second_input["answered"], "");
    assert_eq!(
        second_input["discussion"],
        json!([
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."},
            {"author": "maintainer", "at": reviewed_at, "body": "Please explain the check."}
        ])
    );
}

fn a_refresh_with_both_streams_answered_does_not_repeat() {
    let case = Case::new("both-streams-answered");
    let (mut comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let reviewed_at = "2027-01-15T07:45:00Z";
    let review = json!({
        "id": 46, "user": {"login": "maintainer"}, "author_association": "OWNER",
        "body": "Please explain the check.", "state": "COMMENTED", "commit_id": case.head,
        "submitted_at": reviewed_at
    });
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = json!([[review]]).to_string();
    case.answer_times("gh", &answers);

    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let first_calls = case.calls();
    assert_eq!(runner_runs(&first_calls), 1, "{first_calls:?}");
    assert_eq!(comment_writes(&first_calls), [REFRESH_PATCH]);
    let first_bodies = case.bodies();
    assert_eq!(first_bodies.len(), 1, "{first_bodies:?}");
    let marker = review_marker(&first_bodies[0]);
    assert_eq!(marker["answered"], ANSWER_CREATED);
    assert_eq!(marker["answered_reviews"], reviewed_at);

    comments[0]["body"] = json!(first_bodies[0]);
    comments[0]["updated_at"] = json!(POSTED);
    case.comments(&comments);
    let out = case.run(&WATCH_ONCE);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(
        log.contains(&format!("#7: skipped {}, reviewed", case.head)),
        "{log}"
    );
    let calls = case.calls();
    let second_calls = &calls[first_calls.len()..];
    assert!(
        !second_calls.iter().any(|call| call.starts_with("runner ")),
        "{second_calls:?}"
    );
    assert!(comment_writes(second_calls).is_empty(), "{second_calls:?}");
    assert_eq!(case.bodies(), first_bodies);
}

/// A review whose pull request has no eligible discussion still receives `discussion: []`.
fn a_review_without_eligible_discussion_receives_an_empty_list() {
    let case = Case::new("empty-discussion");
    case.comments(&json!([
        {"id": 1, "body": "Outsider comment", "user": {"login": "outsider"},
         "author_association": "CONTRIBUTOR", "created_at": "2027-01-15T07:01:00Z"},
        {"id": 2, "body": "Author comment", "user": {"login": "author"},
         "author_association": "MEMBER", "created_at": "2027-01-15T07:02:00Z"},
        {"id": 3, "body": "Watcher comment", "user": {"login": "reviewer"},
         "author_association": "MEMBER", "created_at": "2027-01-15T07:03:00Z"}
    ]));
    let out = case.run(&WATCH_ONCE);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(runner_runs(&case.calls()), 1, "{:?}", case.calls());
    let input = case.input();
    assert_eq!(input.get("earlier"), Some(&Value::Null));
    assert_eq!(input.get("discussion"), Some(&json!([])));
}

/// A refresh whose run fails leaves comment 42 as it was, with no PATCH, DELETE, or new comment,
/// and counts toward the limit of two failures per head, after which the head is skipped.
fn a_failed_refresh_leaves_the_review_and_counts_toward_the_limit() {
    let case = Case::new("answer-failed");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    case.runner(1);
    let count = case.state().join("failed").join(&case.head);
    for failures in 1..=2 {
        case.run(&WATCH_ONCE);
        let calls = case.calls();
        assert_eq!(runner_runs(&calls), failures, "{calls:?}");
        assert_eq!(
            fs::read_to_string(&count).ok().as_deref(),
            Some(failures.to_string().as_str()),
            "{calls:?}"
        );
    }
    let out = case.run(&WATCH_ONCE);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(log.contains("whose review failed 2 times here"), "{log}");
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 2, "{calls:?}");
    assert!(comment_writes(&calls).is_empty(), "{calls:?}");
    assert_eq!(case.bodies(), Vec::<String>::new());
}

/// A dry-run refresh runs the review and prints it, but writes no comment, and its failures
/// don't count.
fn a_dry_run_refresh_neither_writes_nor_counts_failures() {
    let case = Case::new("answer-dry-run");
    let (comments, _) = answered_review_comments(&case, "reviewer");
    case.comments(&comments);
    let args = ["watch", "--once", "--wait", "0", "--dry-run"];
    let out = case.run(&args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let stdout = text(&out.stdout);
    assert!(stdout.contains("\"state\":\"reviewed\""), "{stdout}");
    assert!(
        stdout.contains("### Contribution review: no problems found"),
        "{stdout}"
    );

    case.runner(1);
    for _ in 0..3 {
        case.run(&args);
    }
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 4, "{calls:?}");
    assert!(!case.state().join("failed").exists());
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X")),
        "{calls:?}"
    );
    assert_eq!(case.bodies(), Vec::<String>::new());
}

fn a_first_review_receives_only_maintainer_discussion() {
    let case = Case::new("first-discussion");
    let unrelated = json!({"head": case.earlier, "state": "reviewing", "at": NOW});
    case.comments(&json!([
        {"id": 1, "body": "The check is required.", "user": {"login": "maintainer"},
         "author_association": "MEMBER", "created_at": ANSWER_CREATED},
        {"id": 2, "body": "Outsider comment", "user": {"login": "outsider"},
         "author_association": "CONTRIBUTOR", "created_at": "2027-01-15T07:01:00Z"},
        {"id": 3, "body": "Author comment", "user": {"login": "author"},
         "author_association": "MEMBER", "created_at": "2027-01-15T07:02:00Z"},
        {"id": 4, "body": "Watcher comment", "user": {"login": "reviewer"},
         "author_association": "MEMBER", "created_at": "2027-01-15T07:03:00Z"},
        {"id": 5, "body": format!("<!-- pr-watch {unrelated} -->\nReviewing another head."),
         "user": {"login": "other-reviewer"}, "author_association": "MEMBER",
         "created_at": "2027-01-15T07:04:00Z"}
    ]));
    let submitted = "2027-01-15T06:59:00Z";
    let reviews = json!([[
        {"id": 6, "body": "Please explain the check.", "user": {"login": "owner"},
         "author_association": "OWNER", "state": "COMMENTED", "commit_id": case.head,
         "submitted_at": submitted},
        {"id": 7, "body": "Draft answer", "user": {"login": "owner"},
         "author_association": "OWNER", "state": "PENDING", "commit_id": case.head,
         "submitted_at": "2027-01-15T07:05:00Z"},
        {"id": 8, "body": "", "user": {"login": "owner"},
         "author_association": "OWNER", "state": "COMMENTED", "commit_id": case.head,
         "submitted_at": "2027-01-15T07:06:00Z"}
    ]]);
    let mut answers = case.answers_of("gh");
    answers
        .iter_mut()
        .find(|answer| answer.0 == REVIEWS)
        .unwrap()
        .1 = reviews.to_string();
    case.answer_times("gh", &answers);
    let out = case.run(&["watch", "--once", "--wait", "0", "--trust", "outsider"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let input = case.input();
    assert_eq!(input.get("earlier"), Some(&Value::Null));
    assert_eq!(
        input["discussion"],
        json!([
            {"author": "owner", "at": submitted, "body": "Please explain the check."},
            {"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."}
        ])
    );
    assert_eq!(
        comment_writes(&calls),
        [
            "POST repos/Azure/double/issues/7/comments",
            "PATCH repos/Azure/double/issues/comments/55"
        ]
    );
    let bodies = case.bodies();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    let marker = review_marker(&bodies[1]);
    assert_eq!(marker["state"], "reviewed");
    assert_eq!(marker["answered"], ANSWER_CREATED);
}

fn a_maintainer_answer_does_not_update_another_logins_review() {
    let foreign = Case::new("answer-foreign");
    let (comments, _) = answered_review_comments(&foreign, "other-reviewer");
    foreign.comments(&comments);
    let args = ["watch", "--once", "--wait", "0"];
    let out = foreign.run(&args);
    let log = text(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(
        log.contains(&format!("#7: skipped {}, reviewed", foreign.head)),
        "{log}"
    );
    let calls = foreign.calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("runner ")),
        "{calls:?}"
    );
    assert!(comment_writes(&calls).is_empty(), "{calls:?}");
    assert_eq!(foreign.bodies(), Vec::<String>::new());

    let own = Case::new("answer-own");
    let (comments, _) = answered_review_comments(&own, "reviewer");
    own.comments(&comments);
    let out = own.run(&args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = own.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    assert_eq!(
        comment_writes(&calls),
        ["PATCH repos/Azure/double/issues/comments/42"]
    );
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
        if let Some(list) = [COMMENTS, REVIEWS].iter().position(|list| *list == call) {
            // The four reads up to the review succeed.
            answers[list + 1].3 = 4;
            at = list + 2;
        }
        answers.insert(at, (call.to_owned(), answer.to_owned(), code, 0));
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
/// that only quotes a report, one whose report names no head, or a dismissed one. A review's
/// `Reviewed head` line decides, whatever head it was submitted on, and over a line that an HTML
/// comment hides.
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
    let dismissed = json!({ "submitted_at": after, "commit_id": "HEAD", "state": "DISMISSED" });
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
        (REVIEWS, &unnamed, review(after, "HEAD"), false),
        (REVIEWS, &report, dismissed, false),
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
        // The four reads up to the review don't have the newer one yet.
        let index = if list == COMMENTS { 1 } else { 2 };
        answers[index].3 = 4;
        answers.insert(index + 1, (list.to_owned(), newer.clone(), 0, 0));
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
/// review only as text.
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
    let diff = evidence(&case, "diff");
    assert!(!diff.contains("tampered"), "{diff}");
    let files = evidence(&case, "files");
    let (own, below) = files
        .split_once("## Files that only the branches below this pull request change")
        .unwrap();
    assert!(own.contains(" file\n"), "{files}");
    assert!(
        below.contains(" M factory/workflows/pr-review.yaml\n")
            && below.contains("\n1|name: tampered\n"),
        "{files}"
    );
}

/// The files text names each changed file, and says why it doesn't hold the content of some.
fn the_files_text_says_what_it_leaves_out() {
    let mut case = Case::new("files");
    let source = case.dir.join("source");
    git(&source, &["switch", "--quiet", "-c", "work"]);
    fs::write(source.join("gone"), "gone\n").unwrap();
    fs::write(source.join("gone-binary"), [0, 1]).unwrap();
    fs::write(source.join("old"), "a line\nanother line\nthe last line\n").unwrap();
    git(&source, &["add", "gone", "gone-binary", "old"]);
    // Git records a link and a submodule from the index alone, so this works on every system.
    let link = |target: &str| {
        fs::write(case.dir.join("target"), target).unwrap();
        let target = case.dir.join("target");
        let blob = git(
            &source,
            &[
                "hash-object",
                "-w",
                "--no-filters",
                target.to_str().unwrap(),
            ],
        );
        let entry = format!("120000,{blob},link");
        git(&source, &["update-index", "--add", "--cacheinfo", &entry]);
    };
    link("gone");
    commit(&source, "below");
    git(&source, &["update-ref", "refs/heads/main", "HEAD"]);
    git(&source, &["rm", "--quiet", "gone", "gone-binary"]);
    git(&source, &["mv", "old", "new"]);
    link("new");
    let module = format!("160000,{},module", case.base);
    git(&source, &["update-index", "--add", "--cacheinfo", &module]);
    fs::write(source.join("a name é"), "named\n").unwrap();
    fs::write(source.join("binary"), [0, 1, 2]).unwrap();
    fs::write(source.join("latin"), [b'a', 0xe9, b'\n']).unwrap();
    fs::write(source.join("long"), "x\n".repeat(300_000)).unwrap();
    fs::write(source.join("wide"), format!("{}\n", "y".repeat(1_500))).unwrap();
    git(
        &source,
        &["add", "a name é", "binary", "latin", "long", "wide"],
    );
    case.moves_to(&commit(&source, "change files"));
    git(&source, &["switch", "--quiet", "--force", "main"]);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let files = evidence(&case, "files");
    for line in [
        "- A binary: not shown: a binary file",
        "- D gone: deleted",
        "- D gone-binary: deleted, a binary file whose content isn't shown",
        &format!(
            "- A module (mode 160000): not shown: a submodule at commit {}",
            case.base
        ),
        "## M link (mode 120000)",
        "1|new",
        "## A a name é",
        "- A latin: not shown: its text isn't UTF-8",
        "- A long: not shown: too long, with 600000 bytes",
        "## R new (was old)",
        "3|the last line",
    ] {
        assert!(files.lines().any(|found| found == line), "{line}: {files}");
    }
    assert!(
        files.contains(&format!(
            "\n1|{}\n~{}\n",
            "y".repeat(1_000),
            "y".repeat(500)
        )),
        "{files}"
    );
}

/// Files that are too long together are named without their content, and the ones before them keep
/// theirs.
fn the_files_text_says_which_files_are_too_long_together() {
    let mut case = Case::new("files-together");
    let source = case.dir.join("source");
    git(&source, &["switch", "--quiet", "-c", "work"]);
    for number in 0..9 {
        let name = format!("part{number}");
        fs::write(source.join(&name), format!("{number}\n").repeat(250_000)).unwrap();
        git(&source, &["add", &name]);
    }
    case.moves_to(&commit(&source, "add parts"));
    git(&source, &["switch", "--quiet", "main"]);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let files = evidence(&case, "files");
    let found = |line: &str| files.lines().any(|found| found == line);
    assert!(found("## A part7"));
    assert!(found(
        "- A part8: not shown: the changed files are too long together"
    ));
    assert!(evidence(&case, "diff").contains("\n\nNot complete: "));
}

/// The attributes file of whoever runs the watcher doesn't change what the diff shows.
fn the_diff_ignores_the_operators_attributes() {
    let case = Case::new("attributes");
    let config = case.dir.join("config");
    fs::create_dir_all(config.join("git")).unwrap();
    fs::write(config.join("git/attributes"), "* -diff\n").unwrap();
    let out = case
        .command(&case.dir, &case.state(), &["review", "7"])
        .env("XDG_CONFIG_HOME", &config)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let diff = evidence(&case, "diff");
    assert!(diff.contains("\n+head\n"), "{diff}");
}

/// When the pull request merged the target branch and made a fix in the merge commit, the fix
/// diff holds that fix and leaves out what the target changed.
fn a_re_reviews_fix_holds_a_merge_fix_and_not_the_target_change() {
    let mut case = Case::new("fix-merged");
    let source = case.dir.join("source");
    fs::write(source.join("target"), "target only\n").unwrap();
    git(&source, &["add", "target"]);
    commit(&source, "target only");
    git(&source, &["switch", "--quiet", "-c", "work", &case.earlier]);
    git(
        &source,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            "--no-commit",
            "-X",
            "ours",
            "main",
        ],
    );
    fs::write(source.join("merged"), "fixed in the merge\n").unwrap();
    git(&source, &["add", "merged"]);
    git(&source, &["commit", "--quiet", "-m", "merge main and fix"]);
    case.moves_to(&git(&source, &["rev-parse", "HEAD"]));
    git(&source, &["switch", "--quiet", "main"]);
    case.reviewed_earlier();
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let fix = evidence(&case, "fix");
    assert!(fix.contains("\n+fixed in the merge\n"), "{fix}");
    assert!(!fix.contains("+target only"), "{fix}");
}

/// Paths that the earlier change and the target branch both changed are listed, with their diff
/// from the earlier head.
fn a_re_reviews_fix_lists_conflicting_paths() {
    let mut case = Case::new("fix-conflict");
    let source = case.dir.join("source");
    fs::write(source.join("file"), "target\n").unwrap();
    git(&source, &["add", "file"]);
    git(&source, &["commit", "--quiet", "-m", "target"]);
    git(&source, &["switch", "--quiet", "-c", "work"]);
    fs::write(source.join("file"), "resolved\n").unwrap();
    git(&source, &["commit", "--quiet", "-a", "-m", "resolved"]);
    case.moves_to(&git(&source, &["rev-parse", "HEAD"]));
    git(&source, &["switch", "--quiet", "main"]);
    case.reviewed_earlier();
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let fix = evidence(&case, "fix");
    let (_, conflicts) = fix.split_once("## Conflicting paths\n").unwrap();
    assert!(conflicts.contains("\n- file\n"), "{fix}");
    assert!(conflicts.contains("\n-earlier\n+resolved\n"), "{fix}");
}

/// A trusted branch whose workflow doesn't take the prepared files, or whose review step isn't
/// read-only, is skipped before the watcher claims the head.
fn a_workflow_that_doesnt_only_read_is_skipped_before_the_claim() {
    for (name, from, to) in [
        ("old-inputs", "diff, files, commits, fix", "commits"),
        ("old-step", "    read_only: true\n", ""),
    ] {
        let mut case = Case::new(name);
        let source = case.dir.join("source");
        let changed = WORKFLOW.replace(from, to);
        assert_ne!(changed, WORKFLOW);
        fs::write(source.join("factory/workflows/pr-review.yaml"), changed).unwrap();
        git(&source, &["add", "factory"]);
        commit(&source, "another workflow");
        git(&source, &["switch", "--quiet", "-c", "work"]);
        case.moves_to(&commit(&source, "work"));
        git(&source, &["switch", "--quiet", "main"]);
        let out = case.run(&["review", "7"]);
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("doesn't take the files that this watcher prepares"),
            "{stderr}"
        );
        assert_eq!(case.bodies(), Vec::<String>::new());
        assert!(!case.called("runner "));
    }
}

/// An `agent-dispatch` that doesn't say it supports steps that only read gets no review, and the
/// watcher claims nothing. An older one refuses the question with exit code 2.
fn an_older_dispatcher_starts_no_review() {
    let refused = json!({ "started": false, "reason": "`--supports` isn't an agent program" });
    for (name, answer, code) in [
        ("older-dispatcher", refused.to_string(), 2),
        ("silent-dispatcher", String::new(), 0),
    ] {
        let case = Case::new(name);
        case.answer("agent-dispatch", &[("--supports read-only", answer, code)]);
        let out = case.run(&["review", "7"]);
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains("doesn't support steps that only read"),
            "{stderr}"
        );
        assert_eq!(case.bodies(), Vec::<String>::new());
        assert!(!case.called("runner "));
    }
}

/// The diff and the fix diff name a binary file that became text, and a file whose text isn't
/// UTF-8, because neither shows all of what changed there.
fn the_diffs_name_the_files_they_dont_show() {
    let mut case = Case::new("unshown");
    let source = case.dir.join("source");
    git(&source, &["switch", "--quiet", "-c", "work"]);
    fs::write(source.join("data"), [0, 1]).unwrap();
    fs::write(source.join("latin"), "cafe\n").unwrap();
    git(&source, &["add", "data", "latin"]);
    commit(&source, "below");
    git(&source, &["update-ref", "refs/heads/main", "HEAD"]);
    case.earlier = commit(&source, "first try");
    fs::write(source.join("data"), "text\n").unwrap();
    fs::write(source.join("latin"), b"caf\xe9\n").unwrap();
    git(&source, &["add", "data", "latin"]);
    case.moves_to(&commit(&source, "second try"));
    git(&source, &["switch", "--quiet", "--force", "main"]);
    case.reviewed_earlier();
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(evidence(&case, "files").contains("\n1|text\n"));
    for name in ["diff", "fix"] {
        let diff = evidence(&case, name);
        assert!(
            diff.contains(
                "\n\nNot complete: it doesn't show all of what changed in these files:\n\n\
                 - a/data b/data: a binary file\n\
                 - a/latin b/latin: its text isn't UTF-8\n\n"
            ),
            "{name}: {diff}"
        );
    }
}

/// The comparison of the commits names a binary file that one commit changed and a later one changed
/// back, which no diff between two heads shows, whether the earlier change or the current one did.
fn the_commit_comparison_names_binary_files_changed_back() {
    for in_earlier in [true, false] {
        let mut case = Case::new("changed-back");
        let source = case.dir.join("source");
        git(&source, &["switch", "--quiet", "-c", "work"]);
        fs::write(source.join("data"), [0, 1]).unwrap();
        git(&source, &["add", "data"]);
        commit(&source, "below");
        git(&source, &["update-ref", "refs/heads/main", "HEAD"]);
        let plain = commit(&source, "one try");
        git(&source, &["switch", "--quiet", "--detach", "main"]);
        fs::write(source.join("data"), [0, 2]).unwrap();
        git(&source, &["add", "data"]);
        commit(&source, "change the data");
        fs::write(source.join("data"), [0, 1]).unwrap();
        git(&source, &["add", "data"]);
        let back = commit(&source, "change it back");
        let head = if in_earlier {
            case.earlier = back;
            plain
        } else {
            case.earlier = plain;
            back
        };
        case.moves_to(&head);
        git(&source, &["switch", "--quiet", "--force", "main"]);
        case.reviewed_earlier();
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let fix = evidence(&case, "fix");
        let (diff, comparison) = fix
            .split_once("## This is how the commits changed")
            .unwrap();
        assert!(!diff.contains("data"), "{fix}");
        assert!(
            comparison.contains(
                "\n\nNot complete: it doesn't show all of what changed in these files:\n\n\
                 - data: a binary file\n\n"
            ),
            "{fix}"
        );
    }
}

/// An agent argument that sets permissions is refused before the watcher asks GitHub anything.
fn an_agent_argument_that_sets_permissions_is_refused() {
    let case = Case::new("permissions");
    let out = case
        .command(&case.dir, &case.state(), &["review", "7"])
        .arg("--allow-tool=write")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = text(&out.stderr);
    assert!(stderr.contains("remove `--allow-tool=write`"), "{stderr}");
    assert!(case.calls().is_empty(), "{:?}", case.calls());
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
    assert!(evidence(&case, "fix").starts_with("This is a first review"));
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

/// `watch` skips a head that someone approved, requested changes on, or posted a contribution report
/// of, although no watcher posted it. `review` skips only a head with a report, because merging needs
/// one. A review with a report's heading that names no head is no report, and a dismissed report
/// counts for neither.
fn a_head_someone_else_reviewed_is_skipped() {
    let unnamed = "### Contribution review: changes needed\n\nFix the thing.";
    for (list, body, state) in [
        (REVIEWS, "", "APPROVED"),
        (REVIEWS, "Fix the thing.", "CHANGES_REQUESTED"),
        (REVIEWS, unnamed, "CHANGES_REQUESTED"),
        (REVIEWS, REPORT, "COMMENTED"),
        (COMMENTS, REPORT, ""),
    ] {
        let case = Case::new("someone-else");
        case.theirs(list, body, state, 0);
        let why = if body == REPORT {
            "reviewed"
        } else {
            "decided"
        };
        let out = case.run(&["watch", "--once", "--wait", "0"]);
        let log = text(&out.stderr);
        assert!(out.status.success(), "{log}");
        let expected = format!("#7: skipped {}, {why}", case.head);
        assert!(log.contains(&expected), "{log}");
        assert_eq!(case.bodies(), Vec::<String>::new());
        assert!(!case.called("runner"));
        let out = case.run(&["review", "7"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let posted = if body == REPORT { 0 } else { 2 };
        assert_eq!(case.bodies().len(), posted, "{}", text(&out.stderr));
    }
    for command in [&["watch", "--once", "--wait", "0"][..], &["review", "7"]] {
        let case = Case::new("someone-else-dismissed");
        case.theirs(REVIEWS, REPORT, "DISMISSED", 0);
        let out = case.run(command);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(case.bodies().len(), 2, "{}", text(&out.stderr));
    }
}

/// A report of the head holds off a review only when the head left the base it names where it left
/// the target branch: that commit or a newer tip fits, and another base or one GitHub doesn't know
/// doesn't. The watcher's own marker records the base, so its fresh review ends the re-reviews.
fn a_head_reviewed_against_another_base_is_reviewed_again() {
    let tip = "0123456789abcdef0123456789abcdef01234567";
    for command in [&["watch", "--once", "--wait", "0"][..], &["review", "7"]] {
        for (named, answer, code, fits) in [
            (Some(tip), None, 0, true),
            (Some(tip), Some(r#"{"status":"404"}"#), 1, false),
            (None, Some("earlier"), 0, false),
        ] {
            let case = Case::new("another-base");
            let named = named.unwrap_or(&case.earlier);
            let mut answers = case.answers_of("gh");
            if let Some(answer) = answer {
                let answer = if code == 0 {
                    merge_base(named)
                } else {
                    answer.to_owned()
                };
                answers.insert(0, (format!("{COMPARE}{named}..."), answer, code, 0));
                // `Case::comments` finds the comments by their place.
                answers.swap(0, 1);
                case.answer_times("gh", &answers);
            }
            let body = REPORT.replace("BASE", named);
            case.theirs(REVIEWS, &body, "COMMENTED", 0);
            let out = case.run(command);
            let log = text(&out.stderr);
            assert!(out.status.success(), "{log}");
            let bodies = case.bodies();
            if fits {
                assert!(
                    log.contains(&format!("skipped {}, reviewed", case.head)),
                    "{log}"
                );
                assert_eq!(bodies, Vec::<String>::new());
                continue;
            }
            assert_eq!(bodies.len(), 2, "{log}");
            let marker = format!(
                "<!-- pr-watch {{\"head\":\"{}\",\"state\":\"reviewed\",\"at\":{NOW},\"base\":\"{}\",\"answered\":\"\",\"answered_reviews\":\"\"}} -->\n",
                case.head, case.base
            );
            assert!(bodies[1].starts_with(&marker), "{}", bodies[1]);
            let earlier = &case.input()["earlier"];
            if answer == Some("earlier") {
                assert_eq!(earlier["base"], json!(case.earlier));
            } else {
                // A base outside the head's history leaves nothing to compare.
                assert_eq!(*earlier, Value::Null);
                assert!(log.contains("it read another base"), "{log}");
                continue;
            }
            assert_eq!(earlier["head"], json!(case.head));
            assert_eq!(earlier["report"], json!(body.replace("HEAD", &case.head)));
            case.theirs(COMMENTS, &bodies[1], "", 0);
            let out = case.run(command);
            assert!(out.status.success(), "{}", text(&out.stderr));
            assert_eq!(case.bodies().len(), 2, "{}", text(&out.stderr));
        }
    }
}

/// A base that GitHub can't compare fails the look instead of starting a second review.
fn a_base_that_cant_be_compared_starts_no_review() {
    let case = Case::new("base-unreadable");
    let mut answers = case.answers_of("gh");
    for answer in &mut answers {
        if answer.0 == COMPARE {
            r#"{"status":"502"}"#.clone_into(&mut answer.1);
            answer.2 = 1;
        }
    }
    case.answer_times("gh", &answers);
    case.theirs(REVIEWS, REPORT, "COMMENTED", 0);
    let out = case.run(&["review", "7"]);
    let log = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(log.contains("GitHub couldn't compare main with"), "{log}");
    assert_eq!(case.bodies(), Vec::<String>::new());
}

/// The watcher looks again right before it posts. A report of the head from someone else, or lists
/// it can't read, remove the claim, change no label, and don't count as a failed review.
fn a_review_someone_else_posts_during_the_run_withdraws_the_claim() {
    for (list, state, readable) in [
        (REVIEWS, "CHANGES_REQUESTED", true),
        (COMMENTS, "", true),
        (REVIEWS, "", false),
        (COMMENTS, "", false),
    ] {
        let case = Case::new("reviewed-meanwhile");
        case.reviewed("changes needed", true);
        // The reads before the claim, twice, and after it don't have the review yet.
        case.theirs(list, REPORT, state, 3);
        if !readable {
            let mut answers = case.answers_of("gh");
            let last = answers.iter().rposition(|answer| answer.0 == list).unwrap();
            answers[last].1 = String::new();
            answers[last].2 = 1;
            case.answer_times("gh", &answers);
        }
        let out = case.run(&["review", "7"]);
        let log = text(&out.stderr);
        assert_eq!(out.status.success(), readable, "{log}");
        let expected = if readable {
            format!(
                "#7: skipped {}, someone else posted a report of it during the run",
                case.head
            )
        } else {
            format!("the review of {} was not posted", case.head)
        };
        assert!(log.contains(&expected), "{log}");
        assert!(case.called("runner run"));
        assert!(case.called(
            "gh GH_PROMPT_DISABLED=1 GH_TELEMETRY=0 api -X DELETE repos/Azure/double/issues/comments/55"
        ));
        assert_eq!(case.bodies().len(), 1);
        assert_eq!(case.label_changes(), Vec::<String>::new());
        assert!(!case.state().join("failed").exists());
    }
}

/// After a push, someone else's report of the older head is the earlier review.
fn a_re_review_starts_from_someone_elses_report() {
    let case = Case::new("re-review-someone-else");
    let report = REPORT
        .replace("HEAD", &case.earlier)
        .replace("BASE", &case.base);
    case.theirs(REVIEWS, &report, "CHANGES_REQUESTED", 0);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let earlier = &case.input()["earlier"];
    assert_eq!(earlier["head"], json!(case.earlier));
    assert_eq!(earlier["base"], json!(case.base));
    assert_eq!(earlier["report"], json!(report));
    assert_eq!(case.bodies().len(), 2);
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
        let fix = evidence(&case, "fix");
        assert!(fix.contains("\n-earlier\n+head\n"), "{fix}");
        assert!(fix.contains("## This is how the commits changed"), "{fix}");
    }
}

fn a_new_head_re_review_receives_the_maintainer_discussion() {
    let case = Case::new("re-review-discussion");
    let earlier = &case.earlier;
    let tip = commit(&case.dir.join("source"), "target moved on");
    let report = format!(
        "### Contribution review: changes needed\n\nFix the thing.\n\nReviewed head `{earlier}` against base `{}`.",
        case.base
    );
    let body = format!(
        "<!-- pr-watch {{\"head\":\"{earlier}\",\"state\":\"reviewed\",\"at\":5}} -->\n{report}\n\n---\n<sub>A note.</sub>\n"
    );
    case.comments(&json!([
        {"id": 1, "body": body, "user": {"login": "reviewer"}, "author_association": "MEMBER"},
        {"id": 2, "body": "The check is required.", "user": {"login": "maintainer"},
         "author_association": "OWNER", "created_at": ANSWER_CREATED},
        {"id": 3, "body": "Author comment", "user": {"login": "author"},
         "author_association": "MEMBER", "created_at": POSTED}
    ]));

    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let calls = case.calls();
    assert_eq!(runner_runs(&calls), 1, "{calls:?}");
    let input = case.input();
    let earlier_base = &case.base;
    assert_eq!(
        input["earlier"],
        json!({
            "head": earlier,
            "base": earlier_base,
            "report": report,
            "fix": "The fix changed `file`.",
        })
    );
    assert_eq!(input["base"], json!(case.base));
    let check = calls
        .iter()
        .find(|call| call.starts_with("contribution-review "))
        .unwrap();
    assert_eq!(
        check,
        &format!(
            "contribution-review --base {tip} --head review-7 --since {earlier} --since-base {earlier_base}"
        )
    );
    let fix = evidence(&case, "fix");
    assert!(fix.contains("\n-earlier\n+head\n"), "{fix}");
    assert!(fix.contains("## This is how the commits changed"), "{fix}");
    assert_eq!(
        input["discussion"],
        json!([{"author": "maintainer", "at": ANSWER_CREATED, "body": "The check is required."}])
    );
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
    assert!(evidence(&case, "fix").starts_with("This is a first review"));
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
    assert!(evidence(&case, "fix").starts_with("This is a first review"));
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
    answers.insert(2, (COMMENTS.to_owned(), later, 0, 0));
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
    answers[1].3 = 2;
    let later = json!([[member(3, &theirs)]]).to_string();
    answers.insert(2, (COMMENTS.to_owned(), later, 0, 0));
    case.answer_times("gh", &answers);
    let out = case.run(&["review", "7"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("someone else claimed or reviewed it first"));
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
    answers[1].3 = 2;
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

/// GitHub's comparison of two commits whose merge base is `commit`.
fn merge_base(commit: &str) -> String {
    json!({ "merge_base_commit": { "sha": commit } }).to_string()
}

/// A comment by a member of the repository, as GitHub returns it.
fn member(id: u64, body: &str) -> Value {
    json!({ "id": id, "body": body, "user": { "login": "member" }, "author_association": "MEMBER" })
}

/// The text file `name` of the case's only run.
fn evidence(case: &Case, name: &str) -> String {
    let runs: Vec<PathBuf> = fs::read_dir(case.state().join("runs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    fs::read_to_string(runs[0].join(format!("{name}.txt"))).unwrap()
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
    if program == "runner"
        && args.first().is_some_and(|arg| arg == "run")
        && let Some(capture) = env::var_os(CAPTURE_FIX)
    {
        let mut files = args
            .split(|arg| arg == "--")
            .next()
            .unwrap()
            .windows(2)
            .filter(|pair| pair[0] == "--input")
            .filter_map(|pair| pair[1].strip_prefix("fix="));
        let file = files.next().expect("the runner got no fix input");
        assert!(files.next().is_none(), "the runner got multiple fix inputs");
        fs::copy(file, capture).expect("copy the runner's fix input");
    }
    for pair in args.windows(2).filter(|pair| pair[0] == "--input") {
        match pair[1].split_once('=') {
            Some(("pull-request", file)) => {
                fs::copy(file, dir.join("pull-request")).unwrap();
                if program == "runner"
                    && args.first().is_some_and(|arg| arg == "run")
                    && let Some(later) = env::var_os(GH_AFTER_INPUT)
                {
                    fs::copy(later, dir.join("gh.json")).unwrap();
                }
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
