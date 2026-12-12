//! Commands that settle, pin, and revalidate a run, and a run blocked on a changed check
//! program, show as `runner summary` prints them.

use crate::support::{Case, RUN, fails_with, without};
use serde_json::{Value, json};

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
