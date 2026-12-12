//! Commands that settle, pin, and revalidate a run, and a run blocked on a changed check
//! program, show as `runner summary` prints them.

use crate::support::{BLOCKED_BODY, BLOCKED_RECORD, Case, RUN, fails_with, without};
use serde_json::{Value, json};

/// A `settle` command, which ends work a stopped runner left pending, shows as the summary prints
/// it, and a description without it fails.
#[test]
fn a_settled_attempt_shows_as_the_summary_prints_it() {
    let case = Case::new("settle");
    let settled = "3. Settled attempt 1 of step `build-the-fake`, charging 120 units at 2026-12-14T09:48:40Z:\n   `runner settle --state STATE --run queue-messages-1`";
    assert!(case.body().contains(settled));

    fails_with(
        &case.check(&without(&case.body(), "3. Settled"), "base", "HEAD"),
        "command",
        "command 3",
        &[settled],
    );
}

/// The state directory shows as `STATE`, the working directory and each path under it as
/// `WORKDIR`, and any other absolute path as `<path>`, whether it is a whole argument or the
/// value after an argument's `=`, so a description never names a folder on the machine that ran
/// the factory. A description that shows one of those paths fails.
#[test]
fn paths_show_as_state_workdir_or_a_placeholder() {
    let case = Case::new("placeholder");
    case.save(11, &serde_json::from_str(BLOCKED_RECORD).unwrap());
    let (code, report) = case.check(BLOCKED_BODY, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(
        (&report["state"], &report["commands"], &report["actions"]),
        (&json!("blocked"), &json!(2), &json!(0))
    );

    let started = "`runner start --state STATE --run queue-messages-1 --workflow WORKDIR/factory/workflows/service-build.yaml --budget 600 --input service=<path> --input use-case=<path>`";
    let resumed =
        "`runner run --state STATE --run queue-messages-1 -- <path> (2 arguments not shown)`";
    let named = [
        (
            "-- <path>",
            "-- /opt/factory/bin/dispatch",
            "command 2",
            resumed,
        ),
        (
            "run --state STATE",
            "run --state /srv/factory/state",
            "command 2",
            resumed,
        ),
        ("WORKDIR/", "/srv/factory/double/", "command 1", started),
        (
            "service=<path>",
            "service=/srv/factory/inputs/queue-messages-1/service.md",
            "command 1",
            started,
        ),
    ];
    for (shown, path, subject, line) in named {
        let body = BLOCKED_BODY.replace(shown, path);
        assert_ne!(body, BLOCKED_BODY);
        fails_with(
            &case.check(&body, "base", "HEAD"),
            "command",
            subject,
            &[line],
        );
    }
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
            "2026-12-14T11:41:40Z",
            &[],
            &json!({ "pin": { "checks": [
                { "from": program("prompts", 'a'), "to": program("prompts", 'b') },
                { "to": program("scope-check", 'c') },
            ] } }),
        ),
        runner(
            "revalidate",
            "2026-12-14T11:41:45Z",
            &[],
            &json!({ "revalidate": { "steps": [failed], "reset": ["build-the-fake"] } }),
        ),
        runner(
            "pin",
            "2026-12-14T11:41:50Z",
            &[],
            &json!({ "pin": { "checks": [] } }),
        ),
        runner(
            "revalidate",
            "2026-12-14T11:41:55Z",
            &["--step", "build-the-fake"],
            &json!({ "revalidate": { "steps": [
                rechecked("select-scope", 2, program("prompts", 'b'), true),
                blocking,
            ] } }),
        ),
    ];
    let invocations = record["invocations"].as_array_mut().unwrap();
    for (offset, invocation) in inserted.into_iter().enumerate() {
        invocations.insert(7 + offset, invocation);
    }
    case.save(11, &record);
    let b = "b".repeat(64);
    let c = "c".repeat(64);
    let back = "   - Back to pending: `build-the-fake`\n";
    let blocked = format!(
        "   - `build-the-fake`, attempt 1: failed with `scope-check` at `<path>`, SHA-256 `{c}`, and blocked the run\n"
    );
    let shown = format!(
        "8. Pinned `prompts` to SHA-256 `{b}`, `scope-check` to SHA-256 `{c}` at 2026-12-14T11:41:40Z:\n   \
         `runner pin --state STATE --run queue-messages-1`\n\
         9. Checked 1 passing step again at 2026-12-14T11:41:45Z:\n   \
         `runner revalidate --state STATE --run queue-messages-1`\n   \
         - `select-scope`, attempt 1: failed with `prompts` at `<path>`, SHA-256 `{b}`, and went back to `select-scope`\n\
         {back}\
         10. Kept every check program's pin at 2026-12-14T11:41:50Z:\n   \
         `runner pin --state STATE --run queue-messages-1`\n\
         11. Checked 2 passing steps again at 2026-12-14T11:41:55Z:\n   \
         `runner revalidate --state STATE --run queue-messages-1 --step build-the-fake`\n   \
         - `select-scope`, attempt 2: passed with `prompts` at `<path>`, SHA-256 `{b}`\n\
         {blocked}"
    );
    let body = case.body().replace(
        "8. Resumed the run at 2026-12-14T11:42:05Z:",
        &format!("{shown}12. Resumed the run at 2026-12-14T11:42:05Z:"),
    );
    assert_ne!(body, case.body());

    let (code, report) = case.check(&body, "base", "HEAD");
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(
        (&report["version"], &report["commands"]),
        (&json!(11), &json!(12))
    );

    fails_with(
        &case.check(&body.replace(back, ""), "base", "HEAD"),
        "command",
        "command 9",
        &["9. Checked 1 passing step again", back.trim_end()],
    );
    fails_with(
        &case.check(&body.replace(&blocked, ""), "base", "HEAD"),
        "command",
        "command 11",
        &["11. Checked 2 passing steps again", blocked.trim_end()],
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
