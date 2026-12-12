//! The evidence check reads a run's record and a pull request description, and passes only when
//! the description shows each command the record keeps, the state the run ended in, and each
//! action taken after it ended with a commit the pull request adds. Each test builds a Git
//! repository and a state directory, and runs the check from the repository.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

/// A completed run in the runner's record format. `<fix-commit>` and `<docs-commit>` stand for
/// the commits its two actions produced.
const RECORD: &str = include_str!("fixtures/record.json");

/// A pull request description with the run's summary, as `runner summary` prints it.
const BODY: &str = include_str!("fixtures/body.md");

const RUN: &str = "queue-messages-1";

/// The home directory the check runs with, so the summary writes it as `~` on every platform.
const HOME: &str = "/home/operator";

/// A Git repository whose last two commits are the run's actions, and a state directory.
struct Case {
    root: PathBuf,
    repo: PathBuf,
    state: PathBuf,
    base: String,
    fix: String,
    docs: String,
}

impl Case {
    /// The repository, with the completed run saved as version 10 of its record and the same
    /// run, still going, as version 9. The check reads version 10, the newest.
    fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-evidence-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(root.join("gitconfig"), "").unwrap();
        let mut case = Self {
            state: root.join("state"),
            root,
            repo,
            base: String::new(),
            fix: String::new(),
            docs: String::new(),
        };
        case.git(&["init", "--quiet", "--initial-branch=main"]);
        case.base = case.commit("README.md", "# Queue messages\n", "Add the service");
        case.git(&["tag", "base"]);
        case.fix = case.commit("scenarios/peek-lock.md", "One queue.\n", "Narrow peek-lock");
        case.docs = case.commit(
            "docs/visibility.md",
            "Thirty seconds.\n",
            "Document timeout",
        );
        let mut earlier = case.record();
        earlier["status"] = json!("running");
        earlier["actions"] = json!([]);
        case.save(9, &earlier);
        case.save(10, &case.record());
        case
    }

    /// A Git command in the repository that ignores the user's and the system's settings.
    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.repo)
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self
            .command(Path::new("git"))
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Commits one file on the current branch and returns the commit's full ID.
    fn commit(&self, path: &str, text: &str, message: &str) -> String {
        let file = self.repo.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// A commit on a branch that `main` doesn't contain.
    fn elsewhere(&self) -> String {
        self.git(&["switch", "--quiet", "--create", "side", "base"]);
        let side = self.commit("notes.md", "Elsewhere.\n", "Add a note elsewhere");
        self.git(&["switch", "--quiet", "main"]);
        side
    }

    /// The completed run, with its actions' commits.
    fn record(&self) -> Value {
        serde_json::from_str(&self.filled(RECORD)).unwrap()
    }

    /// The description of the completed run, with its actions' commits.
    fn body(&self) -> String {
        self.filled(BODY)
    }

    fn filled(&self, text: &str) -> String {
        text.replace("<fix-commit>", &self.fix)
            .replace("<docs-commit>", &self.docs)
    }

    /// Saves `record` as `record/<version>.json` in the run's directory.
    fn save(&self, version: u32, record: &Value) {
        let dir = self.state.join("runs").join(RUN).join("record");
        fs::create_dir_all(&dir).unwrap();
        let text = serde_json::to_vec_pretty(record).unwrap();
        fs::write(dir.join(format!("{version}.json")), text).unwrap();
    }

    /// Runs the check on `body` against the pull request from `base` to `head`. Returns the exit
    /// code and the report.
    fn check(&self, body: &str, base: &str, head: &str) -> (Option<i32>, Value) {
        let file = self.root.join("body.md");
        fs::write(&file, body).unwrap();
        let mut command = self.invoke();
        command
            .arg("--body")
            .arg(&file)
            .arg("--state")
            .arg(&self.state);
        command.args(["--run", RUN, "--base", base, "--head", head]);
        let out = command.output().unwrap();
        let report = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
            json!({
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
            })
        });
        (out.status.code(), report)
    }

    /// The check, from the repository, with `HOME` as the home directory on every platform.
    fn invoke(&self) -> Command {
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_evidence")));
        command.env("HOME", HOME).env("USERPROFILE", HOME);
        command
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// `body` without the list item whose first line starts with `first`, and its indented lines.
fn without(body: &str, first: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping = false;
    for line in body.split_inclusive('\n') {
        if line.starts_with(first) {
            skipping = true;
        } else if !(skipping && line.starts_with("   ")) {
            skipping = false;
            kept.push(line);
        }
    }
    let kept = kept.concat();
    assert_ne!(kept, body, "no line starts with `{first}`");
    kept
}

/// The report's problems as their kind, subject, and message.
fn problems(report: &Value) -> Vec<(String, String, String)> {
    let Some(problems) = report["problems"].as_array() else {
        panic!("the report has no problems list: {report:#}");
    };
    problems
        .iter()
        .map(|problem| {
            let field = |name: &str| problem[name].as_str().unwrap_or_default().to_owned();
            (field("kind"), field("subject"), field("message"))
        })
        .collect()
}

/// Asserts that the check failed with one problem, of `kind` and about `subject`, whose message
/// contains each of `parts`.
fn fails_with(result: &(Option<i32>, Value), kind: &str, subject: &str, parts: &[&str]) {
    let (code, report) = result;
    assert_eq!(*code, Some(1), "{report:#}");
    let problems = problems(report);
    let [(found_kind, found_subject, message)] = problems.as_slice() else {
        panic!("expected one problem: {report:#}");
    };
    assert_eq!(
        (found_kind.as_str(), found_subject.as_str()),
        (kind, subject)
    );
    for part in parts {
        assert!(message.contains(part), "`{part}` isn't in: {message}");
    }
}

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
            "commands": 5,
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
    let body = without(&case.body(), "4. Raised the spending authorization");
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "command",
        "command 4",
        &[
            "4. Raised the spending authorization from 600 to 900 units at 2026-12-14T11:41:27Z:",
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
        "command 3",
        &[
            "3. Changed input `use-case` from version 1 to version 2 at 2026-12-14T11:40:03Z:",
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

/// An action whose commit the base already contains isn't part of the pull request.
#[test]
fn an_action_commit_in_the_base_fails() {
    let case = Case::new("in-base");
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(case.base);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &case.base);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 2",
        &[&case.base, "base `base` already contains it"],
    );
}

/// An action whose commit the head doesn't contain isn't part of the pull request.
#[test]
fn an_action_commit_outside_the_head_fails() {
    let case = Case::new("outside");
    let side = case.elsewhere();
    let mut record = case.record();
    record["actions"][1]["commit"] = json!(side);
    case.save(11, &record);
    let body = case.body().replace(&case.docs, &side);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 2",
        &[&side, "head `HEAD` doesn't contain it"],
    );
}

/// An action whose commit this repository doesn't have fails.
#[test]
fn an_action_commit_missing_from_the_repository_fails() {
    let case = Case::new("unknown");
    let unknown = "0123456789abcdef0123456789abcdef01234567";
    let mut record = case.record();
    record["actions"][0]["commit"] = json!(unknown);
    case.save(11, &record);
    let body = case.body().replace(&case.fix, unknown);
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "commit",
        "action 1",
        &[unknown, "isn't a commit in this repository"],
    );
}

/// Evidence under another run's heading doesn't count for this run.
#[test]
fn another_runs_evidence_does_not_count() {
    let case = Case::new("other-run");
    let other = "### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// Another run's heading ends this run's section even when it's indented, so the evidence under
/// it doesn't count.
#[test]
fn evidence_under_an_indented_heading_does_not_count() {
    let case = Case::new("indented-heading");
    let other = "  ### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A heading underlined with `-` ends the run's section too, so the evidence under it doesn't
/// count.
#[test]
fn evidence_under_an_underlined_heading_does_not_count() {
    let case = Case::new("underlined-heading");
    let other = "Notes on run `queue-messages-2`\n---\n\nTerminal state: completed.\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// Another run's heading ends this run's section even inside a fenced code block.
#[test]
fn evidence_under_another_runs_heading_in_a_code_block_does_not_count() {
    let case = Case::new("fenced-heading");
    let other =
        "```markdown\n### Workflow run `queue-messages-2`\n\nTerminal state: completed.\n```\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace("## Checklist", &format!("{other}## Checklist"));
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A `#` comment inside a fenced code block isn't a heading, so the run's evidence after it still
/// counts.
#[test]
fn a_comment_in_a_code_block_keeps_the_section() {
    let case = Case::new("code-comment");
    let block = "```sh\n# printed with\nrunner summary --state \"~/factory state\" --run queue-messages-1\n```\n\n";
    let body = case.body().replace(
        "Commands, in the order they ran:",
        &format!("{block}Commands, in the order they ran:"),
    );
    assert_ne!(body, case.body());
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
}

/// A fence left open inside a list item ends with the item, so a heading after it still ends the
/// run's section, and the run's evidence under that heading doesn't count.
#[test]
fn evidence_after_an_unclosed_fence_in_a_list_does_not_count() {
    let case = Case::new("unclosed-fence");
    let list = "- Printed with:\n  ```sh\n  runner summary --state \"~/factory state\" --run queue-messages-1\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{list}## Checklist\n\nTerminal state: completed.\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A fence closed by a line indented less than its opening line still ends there, so a heading
/// after it ends the run's section, and the run's evidence under that heading doesn't count.
#[test]
fn evidence_after_a_less_indented_closing_fence_does_not_count() {
    let case = Case::new("outdented-close");
    let fence =
        " ```sh\n runner summary --state \"~/factory state\" --run queue-messages-1\n```\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{fence}## Checklist\n\nTerminal state: completed.\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A fence that opens on a list item's first line still belongs to the item, so a heading later
/// in the item ends the run's section, and the run's evidence under it doesn't count.
#[test]
fn evidence_after_a_fence_on_a_list_item_line_does_not_count() {
    let case = Case::new("item-fence");
    let item = "- ```sh\n  runner summary --state \"~/factory state\" --run queue-messages-1\n  ```\n\n  ## Checklist\n\n";
    let body = case
        .body()
        .replace("Terminal state: completed.\n\n", "")
        .replace(
            "## Checklist\n\n",
            &format!("{item}Terminal state: completed.\n\n## Checklist\n\n"),
        );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "terminal",
        "terminal state",
        &["Terminal state: completed."],
    );
}

/// A `settle` command, which ends work a stopped runner left pending, shows as the summary prints
/// it, and a description without it fails.
#[test]
fn a_settled_attempt_shows_as_the_summary_prints_it() {
    let case = Case::new("settle");
    let mut record = case.record();
    let settle = json!({
        "command": [
            "/home/operator/src/double/target/release/runner",
            "settle",
            "--state",
            "/home/operator/factory state",
            "--run",
            RUN,
        ],
        "at": "2026-12-14T11:41:50Z",
        "changed": { "settled": { "step": "build", "attempt": 3, "spent": 40 } },
    });
    record["invocations"]
        .as_array_mut()
        .unwrap()
        .insert(4, settle);
    case.save(11, &record);
    let settled = "5. Settled attempt 3 of step `build`, charging 40 units at 2026-12-14T11:41:50Z:\n   `runner settle --state \"~/factory state\" --run queue-messages-1`\n";
    let resumed = "Resumed the run at 2026-12-14T11:42:05Z:";
    let body = case
        .body()
        .replace(&format!("5. {resumed}"), &format!("{settled}6. {resumed}"));
    assert_ne!(body, case.body());

    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(
        (&report["version"], &report["commands"]),
        (&json!(11), &json!(6))
    );

    fails_with(
        &case.check(&without(&body, "5. Settled"), "base", "HEAD"),
        "command",
        "command 5",
        &[settled.trim_end()],
    );
}

/// The runner command `name` with `args`, as the record keeps it.
fn runner(name: &str, at: &str, args: &[&str], changed: &Value) -> Value {
    let mut command = vec![
        "/home/operator/src/double/target/release/runner",
        name,
        "--state",
        "/home/operator/factory state",
        "--run",
        RUN,
    ];
    command.extend_from_slice(args);
    json!({ "command": command, "at": at, "changed": changed })
}

/// A check program's file as the record keeps it, with a SHA-256 of 64 `digit`s.
fn program(name: &str, digit: char) -> Value {
    json!({
        "program": name,
        "path": format!("/home/operator/bin/{name}"),
        "sha256": digit.to_string().repeat(64),
    })
}

/// `pin` and `revalidate` commands show as the summary prints them, each step `revalidate`
/// checked and the steps it sent back to pending on lines of their own under the command. A
/// description without one of those lines fails and names the command. The expected text is
/// what `runner summary` printed for this record.
#[test]
fn pin_and_revalidate_commands_show_as_the_summary_prints_them() {
    let case = Case::new("rechecked");
    let mut record = case.record();
    let rechecked = |step: &str, attempt: u32, check: Value, passed: bool| {
        json!({
            "step": step,
            "attempt": attempt,
            "output": format!("runs/{RUN}/steps/{step}/{attempt}"),
            "check": check,
            "passed": passed,
        })
    };
    let mut failed = rechecked("select-scope", 1, program("prompts", 'b'), false);
    failed["next"] = json!("select-scope");
    let mut blocking = rechecked("build-the-fake", 1, program("scope-check", 'c'), false);
    blocking["next"] = json!("blocked");
    let inserted = [
        runner(
            "pin",
            "2026-12-14T11:41:30Z",
            &[],
            &json!({ "pin": { "checks": [
                { "from": program("prompts", 'a'), "to": program("prompts", 'b') },
                { "to": program("scope-check", 'c') },
            ] } }),
        ),
        runner(
            "revalidate",
            "2026-12-14T11:41:35Z",
            &[],
            &json!({ "revalidate": { "steps": [failed], "reset": ["build-the-fake"] } }),
        ),
        runner(
            "pin",
            "2026-12-14T11:41:40Z",
            &[],
            &json!({ "pin": { "checks": [] } }),
        ),
        runner(
            "revalidate",
            "2026-12-14T11:41:45Z",
            &["--step", "build-the-fake"],
            &json!({ "revalidate": { "steps": [
                rechecked("select-scope", 2, program("prompts", 'b'), true),
                blocking,
            ] } }),
        ),
    ];
    let invocations = record["invocations"].as_array_mut().unwrap();
    for (offset, invocation) in inserted.into_iter().enumerate() {
        invocations.insert(4 + offset, invocation);
    }
    case.save(11, &record);
    let b = "b".repeat(64);
    let c = "c".repeat(64);
    let back = "   - Back to pending: `build-the-fake`\n";
    let blocked = format!(
        "   - `build-the-fake`, attempt 1: failed with `scope-check` at `~/bin/scope-check`, SHA-256 `{c}`, and blocked the run\n"
    );
    let shown = format!(
        "5. Pinned `prompts` to SHA-256 `{b}`, `scope-check` to SHA-256 `{c}` at 2026-12-14T11:41:30Z:\n   \
         `runner pin --state \"~/factory state\" --run queue-messages-1`\n\
         6. Checked 1 passing step again at 2026-12-14T11:41:35Z:\n   \
         `runner revalidate --state \"~/factory state\" --run queue-messages-1`\n   \
         - `select-scope`, attempt 1: failed with `prompts` at `~/bin/prompts`, SHA-256 `{b}`, and went back to `select-scope`\n\
         {back}\
         7. Kept every check program's pin at 2026-12-14T11:41:40Z:\n   \
         `runner pin --state \"~/factory state\" --run queue-messages-1`\n\
         8. Checked 2 passing steps again at 2026-12-14T11:41:45Z:\n   \
         `runner revalidate --state \"~/factory state\" --run queue-messages-1 --step build-the-fake`\n   \
         - `select-scope`, attempt 2: passed with `prompts` at `~/bin/prompts`, SHA-256 `{b}`\n\
         {blocked}"
    );
    let body = case.body().replace(
        "5. Resumed the run at 2026-12-14T11:42:05Z:",
        &format!("{shown}9. Resumed the run at 2026-12-14T11:42:05Z:"),
    );
    assert_ne!(body, case.body());

    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(
        (&report["version"], &report["commands"]),
        (&json!(11), &json!(9))
    );

    fails_with(
        &case.check(&body.replace(back, ""), "base", "HEAD"),
        "command",
        "command 6",
        &["6. Checked 1 passing step again", back.trim_end()],
    );
    fails_with(
        &case.check(&body.replace(&blocked, ""), "base", "HEAD"),
        "command",
        "command 8",
        &["8. Checked 2 passing steps again", blocked.trim_end()],
    );
}

/// A run blocked because a check program is now a different file from its pin shows that cause
/// in its terminal state, as the summary prints it.
#[test]
fn a_run_blocked_on_a_changed_check_program_shows_its_cause() {
    let case = Case::new("changed-check");
    let mut record = case.record();
    record["status"] = json!("blocked");
    record["blocked"] = json!({
        "step": "build-the-fake",
        "cause": "check-binary-changed",
        "resume_when": "an operator confirms the `prompts` found now and runs `runner pin`",
        "role": null,
        "decision": null,
        "check": { "pinned": program("prompts", 'a'), "found": program("prompts", 'b') },
    });
    case.save(11, &record);
    let changed = "Terminal state: blocked at step `build-the-fake` (`check-binary-changed`). The run continues after an operator confirms the `prompts` found now and runs `runner pin`.";
    let body = case.body().replace("Terminal state: completed.", changed);
    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(report["state"], "blocked", "{report:#}");

    fails_with(
        &case.check(&case.body(), "base", "HEAD"),
        "terminal",
        "terminal state",
        &[changed, "Terminal state: completed."],
    );
}

/// A command shown before one that ran ahead of it fails, naming both.
#[test]
fn commands_out_of_order_fail() {
    let case = Case::new("command-order");
    let resumed = "5. Resumed the run at 2026-12-14T11:42:05Z:\n   `runner run --state \"~/factory state\" --run queue-messages-1 -- ~/bin/dispatch`\n";
    let body = case.body().replace(resumed, "").replace(
        "1. Started the run",
        &format!("{resumed}1. Started the run"),
    );
    assert_ne!(body, case.body());
    fails_with(
        &case.check(&body, "base", "HEAD"),
        "command",
        "command 5",
        &["before command 4", resumed.trim_end()],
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
