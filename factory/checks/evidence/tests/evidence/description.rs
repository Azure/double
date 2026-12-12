//! What the description must show: the run's heading, each command, the terminal state, and each
//! action, in order.

use crate::support::{Case, RUN, fails_with, problems, without};
use serde_json::json;
use std::fs;

/// A description that shows every command, the terminal state, and both actions passes, and the
/// report names the run, the record version it read, and what it checked.
#[test]
fn a_complete_description_passes() {
    let case = Case::new("complete");
    let (code, report) = case.check(&case.body(), "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(
        report,
        json!({
            "run": RUN,
            "version": 10,
            "state": "completed",
            "base": case.base,
            "head": case.docs,
            "commands": 8,
            "actions": 2,
            "problems": [],
        })
    );
}

/// A description saved with Windows line endings reads the same.
#[test]
fn windows_line_endings_pass() {
    let case = Case::new("crlf");
    let (code, report) = case.check(&case.body().replace('\n', "\r\n"), "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
}

/// An empty description lists everything the run's evidence needs.
#[test]
fn an_empty_description_lists_everything_missing() {
    let case = Case::new("empty");
    let (code, report) = case.check("## Description\n", "base", "HEAD");
    assert_eq!(code, Some(1), "{report:#}");
    let subjects: Vec<String> = problems(&report)
        .into_iter()
        .map(|(_, subject, _)| subject)
        .collect();
    let expected = [
        "heading",
        "command 1",
        "command 2",
        "command 3",
        "command 4",
        "command 5",
        "command 6",
        "command 7",
        "command 8",
        "terminal state",
        "action 1",
        "action 2",
    ];
    assert_eq!(subjects, expected, "{report:#}");
}

/// Leaving out the `authorize` command fails and names it, with the text the description needs.
#[test]
fn a_missing_authorize_command_fails() {
    let case = Case::new("authorize");
    let body = without(&case.body(), "5. Raised the spending authorization");
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "command",
        "command 5",
        &[
            "5. Raised the spending authorization from 600 to 900 units at 2026-12-14T11:41:27Z:",
            "`runner authorize --state \"~/factory state\" --run queue-messages-1 --amount 300`",
        ],
    );
}

/// A `supply` command that differs from the recorded one by one argument fails and names the
/// recorded command.
#[test]
fn a_changed_supply_command_fails() {
    let case = Case::new("supply");
    let body = case.body().replace("use-case-2.md\"`", "use-case.md\"`");
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "command",
        "command 4",
        &[
            "4. Changed input `use-case` from version 1 to version 2 at 2026-12-14T11:40:03Z:",
            "--input \"use-case=~/factory state/inputs/queue-messages-1/use-case-2.md\"`",
        ],
    );
}

/// A record that keeps no commands can't show how the run started, so the check fails.
#[test]
fn a_record_without_commands_fails() {
    let case = Case::new("no-commands");
    let mut record = case.record();
    record["invocations"] = json!([]);
    case.save(11, &record);
    fails_with(
        &case.check(&case.body(), "base", "HEAD"),
        "command",
        "commands",
        &["record version 11 keeps no runner commands"],
    );
}

/// A terminal state other than the record's fails, with the expected state and the one shown.
#[test]
fn a_wrong_terminal_state_fails() {
    let case = Case::new("terminal");
    let failed = "Terminal state: failed at step `build-the-fake` (`attempts`). The run continues after a corrected input after diagnosis.";
    let body = case.body().replace("Terminal state: completed.", failed);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed.", failed],
    );
}

/// A run stopped over budget shows the step it stopped at, why, and what lets it continue.
#[test]
fn a_run_stopped_over_budget_shows_where_it_stopped() {
    let case = Case::new("budget");
    let mut record = case.record();
    record["status"] = json!("blocked");
    record["blocked"] = json!({
        "step": "build-the-fake",
        "cause": "spending",
        "resume_when": "an operator authorizes at least 40 more",
        "role": null,
        "decision": null,
    });
    case.save(11, &record);
    let stopped = "Terminal state: stopped over budget at step `build-the-fake` (`spending`). The run continues after an operator authorizes at least 40 more.";
    let body = case.body().replace("Terminal state: completed.", stopped);
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(report["state"], "stopped over budget", "{report:#}");

    fails_with(
        &case.check(&case.body(), "base", "HEAD"),
        "terminal",
        "terminal state",
        &[stopped, "Terminal state: completed."],
    );
}

/// A record whose run is still marked running hasn't reached a terminal state, so the check
/// fails even when the description shows everything else.
#[test]
fn a_run_that_has_not_ended_fails() {
    let case = Case::new("running");
    let mut record = case.record();
    record["status"] = json!("running");
    record["pending"] = json!({
        "step": "build-the-fake",
        "attempt": 2,
        "inputs": {},
        "reserved": 60,
    });
    case.save(11, &record);
    let result = case.check(&case.body(), "base", "HEAD");
    assert_eq!(result.1["state"], "interrupted", "{:#}", result.1);
    fails_with(
        &result,
        "terminal",
        "status",
        &[
            "hasn't reached a terminal state",
            "record version 11",
            "`build-the-fake`",
        ],
    );
}

/// Leaving out an action fails and names it, with its commit.
#[test]
fn a_missing_action_fails() {
    let case = Case::new("action");
    let body = without(&case.body(), "2. Reviewer, after the run completed:");
    let commit = format!("   - Commit: {}", case.docs);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "action",
        "action 2",
        &[
            "2. Reviewer, after the run completed:",
            "   - Action: Documented the visibility timeout",
            &commit,
        ],
    );
}

/// A run that keeps no actions after it ended passes only when the description says so with the
/// line the summary prints for it.
#[test]
fn a_run_without_actions_says_none() {
    let case = Case::new("no-actions");
    let mut record = case.record();
    record["actions"] = json!([]);
    case.save(11, &record);
    let none = "Actions after the run ended: none.";
    let full = case.body();
    let (start, end) = (
        full.find("Actions after the run ended:").unwrap(),
        full.find("## Checklist").unwrap(),
    );
    let body = format!("{}{none}\n\n{}", &full[..start], &full[end..]);
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(report["actions"], 0, "{report:#}");

    fails_with(
        &case.check(&body.replace(&format!("{none}\n"), ""), "base", "HEAD"),
        "action",
        "actions",
        &[none],
    );
}

/// A command shown before one that ran ahead of it fails, naming both.
#[test]
fn commands_out_of_order_fail() {
    let case = Case::new("command-order");
    let resumed = "8. Resumed the run at 2026-12-14T11:42:05Z:\n   `runner run --state \"~/factory state\" --run queue-messages-1 -- ~/bin/dispatch`\n";
    let body = case.body().replace(resumed, "").replace(
        "1. Started the run",
        &format!("{resumed}1. Started the run"),
    );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "command",
        "command 8",
        &["before command 7", resumed.trim_end()],
    );
}

/// An action shown before one taken ahead of it fails, naming both.
#[test]
fn actions_out_of_order_fail() {
    let case = Case::new("action-order");
    let first = format!(
        "1. Operator, after the run failed:\n   - Action: Narrowed the peek-lock scenarios to one queue\n   - Why: The build step used all its attempts on cross-queue locks\n   - Commit: {}\n",
        case.fix
    );
    let last = format!("   - Commit: {}\n", case.docs);
    let body = case
        .body()
        .replace(&first, "")
        .replace(&last, &format!("{last}{first}"));
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "action",
        "action 2",
        &["before action 1", "2. Reviewer, after the run completed:"],
    );
}

/// A description without the run's heading fails and names the heading.
#[test]
fn a_missing_heading_fails() {
    let case = Case::new("heading");
    let body = case
        .body()
        .replace("### Workflow run `queue-messages-1`", "### Workflow run");
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "heading",
        "heading",
        &["### Workflow run `queue-messages-1`"],
    );
}

/// A revision the repository doesn't have is an error, not a report.
#[test]
fn an_unknown_base_is_an_error() {
    let case = Case::new("unknown-base");
    let (code, report) = case.check(&case.body(), "no-such-branch", "HEAD");
    assert_eq!(code, Some(1), "{report:#}");
    let error = report["error"].as_str().unwrap_or_default();
    assert!(error.contains("no-such-branch"), "{report:#}");
}

/// A missing or repeated option is a usage error.
#[test]
fn usage_errors_exit_with_two() {
    let case = Case::new("usage");
    let body = case.root.join("body.md");
    fs::write(&body, case.body()).unwrap();
    let mut missing = case.invoke();
    missing
        .arg("--body")
        .arg(&body)
        .arg("--state")
        .arg(&case.state);
    missing.args(["--run", RUN, "--base", "base"]);
    assert_eq!(missing.output().unwrap().status.code(), Some(2));
    let mut repeated = case.invoke();
    repeated
        .arg("--body")
        .arg(&body)
        .arg("--state")
        .arg(&case.state);
    repeated.args([
        "--run", RUN, "--run", RUN, "--base", "base", "--head", "HEAD",
    ]);
    assert_eq!(repeated.output().unwrap().status.code(), Some(2));
}
