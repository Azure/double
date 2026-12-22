//! Copilot prints the agent's reply from a stream of events. When its log says it dropped events
//! from that stream, the printed reply can be missing parts and still parse, so the dispatch
//! program keeps no output from it and fails the attempt with the call's spending, unless
//! Copilot's own record of the session shows the reply whole.
use crate::support::{PLAN, Scratch, options, started_then_spent, text};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// The warning Copilot 1.0.125 writes to its process log when it drops events from a session's
/// stream. Copilot 1.0.129 writes the same warning.
const DROPPED: &str = "2026-12-12T15:08:29.988Z [WARNING] [rust:copilot_sdk::router] dropped \
                       events held for an unregistered session: too many events or bytes held \
                       for unregistered sessions {\"session_id\":\"\
                       00000000-0000-4000-8000-000000000001\",\"dropped\":8192,\
                       \"dropped_bytes\":4470787,\"request_ids\":\"[]\"}\n";

/// A warning from the same log about Copilot's own analytics, which carry none of the reply.
const ANALYTICS: &str = "2026-12-12T15:04:30.672Z [WARNING] [rust:task_analytics::service] Task \
                         analytics lost input to backpressure or a lagged subscription \
                         {\"dropped\":1}\n";

/// The session the dropped-events warning names.
const SESSION: &str = "00000000-0000-4000-8000-000000000001";

/// The reply the stand-in prints for the passing plan, in the two assistant messages Copilot
/// records for it: the agent's notes, then the result.
const NOTES: &str = "A result looks like {\"example\": {}}.";
const RESULT: &str = "```json\n{\"plan\": 1}\n```";

/// Runs `copilot-dispatch` on an order whose agent replies with the passing plan while Copilot
/// writes `log` to its process log, and returns its result with the order.
fn dispatched(test: &str, log: &str) -> (Scratch, Value, Output) {
    recorded(test, log, None)
}

/// Runs `copilot-dispatch` as [`dispatched`] does, with Copilot keeping `events`, when given, as
/// its record of the session the warning names.
fn recorded(test: &str, log: &str, events: Option<&str>) -> (Scratch, Value, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let mut answer = json!({ "output": PLAN, "nano": 1_000_000_000_u64, "log": log });
    if let Some(events) = events {
        answer["session"] = json!({ "id": SESSION, "events": events });
    }
    scratch.answer(&answer);
    let order = scratch.order(Some(&prompt));
    let out = scratch.dispatch(&order, &options());
    (scratch, order, out)
}

/// A session record as Copilot 1.0.129 keeps it, one JSON event per line, trimmed to the fields
/// the dispatch program reads: the session's start, an assistant message for each of
/// `messages`, and its shutdown when `shutdown` is true.
fn events(messages: &[&str], shutdown: bool) -> String {
    let start = json!({
        "type": "session.start",
        "data": { "sessionId": SESSION, "producer": "copilot-agent", "copilotVersion": "1.0.129" },
    });
    let mut lines = vec![start];
    lines.extend(messages.iter().map(|content| {
        json!({ "type": "assistant.message", "data": { "model": "model", "content": content } })
    }));
    if shutdown {
        let snapshot = json!({ "aiCreditsStatus": "complete" });
        lines.push(
            json!({ "type": "session.shutdown", "data": { "accountingSnapshot": snapshot } }),
        );
    }
    lines.iter().fold(String::new(), |mut record, line| {
        record.push_str(&line.to_string());
        record.push('\n');
        record
    })
}

/// Asserts that the dispatch program failed the call as `reply-incomplete` for `why`, kept no
/// output, and still reported the call's spending.
fn incomplete(order: &Value, out: &Output, why: &str) {
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-incomplete"), "{stderr}");
    assert!(stderr.contains(why), "{stderr}");
}

/// Copilot logs a drop for the reply's own session, and its record of that session shut down
/// and ends with the printed reply, so the step keeps its result.
pub(crate) fn recorded_session_keeps_the_reply() {
    let record = events(&[NOTES, RESULT], true);
    let (_scratch, order, out) = recorded("recorded", DROPPED, Some(&record));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}

/// The reply Copilot prints after it dropped the middle of the result from the stream: its start
/// and end, which still parse, without the fields between them.
const GAPPED: &str = "A result looks like {\"example\": {}}.\n\n```json\n{}\n```\n";

/// A printed reply that lost events from the middle of the result still ends in an object that
/// parses, but Copilot's record of the session shut down and holds the last assistant message
/// whole, so the step keeps the result from the record, and `reply.md` holds that message.
pub(crate) fn reply_that_lost_events_keeps_its_record() {
    let scratch = Scratch::new("gapped");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let record = events(&[NOTES, RESULT], true);
    scratch.answer(&json!({
        "reply": GAPPED,
        "nano": 1_000_000_000_u64,
        "log": DROPPED,
        "session": { "id": SESSION, "events": record },
    }));
    let order = scratch.order(Some(&prompt));
    let out = scratch.dispatch(&order, &options());
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
    assert_eq!(scratch.reply(), format!("{RESULT}\n"));
    assert!(stderr.contains("8192 events"), "{stderr}");
    assert!(stderr.contains("events.jsonl"), "{stderr}");
}

/// The question the session record holds and the printed reply lost.
const ASKED: &str = "Which requirements are in scope?";

/// Runs `copilot-dispatch` on an order with a route back, whose agent wrote a valid result file
/// and printed a reply without a question, while Copilot logged a drop for `session` and kept
/// `events`, when given, as its record.
fn written_with_a_lost_question(test: &str, events: Option<&str>) -> (Scratch, Value, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let mut answer = json!({
        "reply": "I wrote the plan.",
        "file": PLAN,
        "nano": 1_000_000_000_u64,
        "log": DROPPED,
    });
    if let Some(events) = events {
        answer["session"] = json!({ "id": SESSION, "events": events });
    }
    scratch.answer(&answer);
    let mut order = scratch.order(Some(&prompt));
    order["route_back"] = json!([{ "to": "select-scope", "when": "/needs_evidence/select-scope" }]);
    let out = scratch.dispatch(&order, &options());
    (scratch, order, out)
}

/// A valid result file doesn't hide a closing question that only Copilot's record of the session
/// holds: the recovered reply decides, so the question routes back.
pub(crate) fn question_only_in_the_record_routes_back_despite_the_file() {
    let record = events(
        &["I wrote the plan.", &format!("I wrote the plan. {ASKED}")],
        true,
    );
    let (scratch, order, out) = written_with_a_lost_question("file-lost-question", Some(&record));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let kept: Value =
        serde_json::from_str(&fs::read_to_string(order["output"].as_str().unwrap()).unwrap())
            .unwrap();
    let expected = json!({
        "reply_question": ASKED,
        "needs_evidence": { "select-scope": [{ "question": ASKED }] }
    });
    assert_eq!(kept, expected);
    assert!(scratch.reply().contains(ASKED), "{}", scratch.reply());
}

/// When the record can't supply the reply, a valid result file stands and the step succeeds.
pub(crate) fn valid_file_stands_without_a_usable_record() {
    let (_scratch, order, out) = written_with_a_lost_question("file-no-record", None);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("the result file stands"), "{stderr}");
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}
/// A recorded reply that doesn't end in a result fails as the printed reply would, so the record
/// can't turn a reply without a result into one.
pub(crate) fn recorded_reply_without_a_result_keeps_no_output() {
    let record = events(&[NOTES, "The plan covers every widget."], true);
    let (_scratch, order, out) = recorded("prose", DROPPED, Some(&record));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-not-json"), "{stderr}");
}

/// A record without the session's shutdown, or with a line that isn't JSON, can't show the
/// reply whole, so the step keeps no output.
pub(crate) fn unfinished_or_unreadable_record_keeps_no_output() {
    let record = events(&[NOTES, RESULT], false);
    let (_scratch, order, out) = recorded("unfinished", DROPPED, Some(&record));
    incomplete(&order, &out, "has no `session.shutdown` event");
    let record = format!("{{\"type\":\n{}", events(&[NOTES, RESULT], true));
    let (_scratch, order, out) = recorded("unreadable", DROPPED, Some(&record));
    incomplete(&order, &out, "line 1 of");
}

/// A blank line inside a record isn't a JSON event, so the record can't show the reply whole and
/// the step keeps no output.
pub(crate) fn record_with_a_blank_line_keeps_no_output() {
    let whole = events(&[NOTES, RESULT], true);
    let (start, rest) = whole.split_once('\n').unwrap();
    let record = format!("{start}\n\n{rest}");
    let (_scratch, order, out) = recorded("blank", DROPPED, Some(&record));
    incomplete(&order, &out, "line 2 of");
}

/// When the session's last assistant message has no text, the printed reply can't be checked
/// against it, even though the reply matches an earlier message, so the step keeps no output.
pub(crate) fn record_ending_in_a_message_without_text_keeps_no_output() {
    let whole = events(&[NOTES, RESULT], true);
    let (head, shutdown) = whole.trim_end().rsplit_once('\n').unwrap();
    for (case, data) in [
        ("empty", json!({ "model": "model", "content": "" })),
        ("blank", json!({ "model": "model", "content": " \n" })),
        ("missing", json!({ "model": "model" })),
        ("number", json!({ "model": "model", "content": 1 })),
    ] {
        let later = json!({ "type": "assistant.message", "data": data });
        let record = format!("{head}\n{later}\n{shutdown}\n");
        let (_scratch, order, out) = recorded(&format!("textless-{case}"), DROPPED, Some(&record));
        incomplete(
            &order,
            &out,
            "ends with an assistant message that has no text",
        );
    }
}

/// A drop whose warning names no session can't be checked against a record, so the step keeps
/// no output.
pub(crate) fn drop_without_a_session_keeps_no_output() {
    let unnamed = DROPPED.replace(&format!("\"session_id\":\"{SESSION}\","), "");
    let record = events(&[NOTES, RESULT], true);
    let (_scratch, order, out) = recorded("unnamed", &unnamed, Some(&record));
    incomplete(&order, &out, "the warning names no session");
}

/// A warning whose session name holds anything but letters, digits, and hyphens can't name a
/// session's folder, so its record isn't read and the step keeps no output.
pub(crate) fn drop_with_a_path_for_a_session_keeps_no_output() {
    let escaping = DROPPED.replace(SESSION, "../escape");
    let record = events(&[NOTES, RESULT], true);
    let (_scratch, order, out) = recorded("escaping", &escaping, Some(&record));
    incomplete(
        &order,
        &out,
        "the warning names no session whose name holds only letters, digits, and hyphens",
    );
}

/// Without `COPILOT_HOME` or a home directory, nothing locates the session's record, so the
/// step keeps no output.
pub(crate) fn drop_without_a_home_keeps_no_output() {
    let scratch = Scratch::new("homeless");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64, "log": DROPPED }));
    let order = scratch.order(Some(&prompt));
    let out = scratch
        .dispatcher(&order, &options())
        .env_remove("COPILOT_HOME")
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .output()
        .unwrap();
    incomplete(
        &order,
        &out,
        "neither `COPILOT_HOME` nor a home directory locates its record",
    );
}

/// A record that shut down without an assistant message holds no reply to compare, so the step
/// keeps no output.
pub(crate) fn record_without_a_message_keeps_no_output() {
    let record = events(&[], true);
    let (_scratch, order, out) = recorded("silent", DROPPED, Some(&record));
    incomplete(&order, &out, "has no assistant message");
}

/// A reply printed after Copilot dropped events gives the step no output when Copilot kept no
/// record of the session, although it ends in an object that parses. The dispatch program
/// still reports the call's spending, exits 1, and names the dropped events and the log that
/// reports them.
pub(crate) fn dropped_events_keep_no_output() {
    let (_scratch, order, out) = dispatched("dropped", DROPPED);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-incomplete"), "{stderr}");
    assert!(stderr.contains("8192 events"), "{stderr}");
    assert!(stderr.contains("process-1-1.log"), "{stderr}");
}

/// A warning about events Copilot dropped elsewhere, such as from its analytics, leaves the
/// reply whole, so the step keeps its result.
pub(crate) fn other_dropped_events_keep_the_reply() {
    let (_scratch, order, out) = dispatched("analytics", ANALYTICS);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}

/// Only the logs of the call itself count. A drop that an earlier call in the same folder
/// logged leaves a later call's reply whole.
pub(crate) fn earlier_drops_leave_a_later_reply() {
    let (scratch, order, out) = dispatched("earlier", DROPPED);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let out = scratch.dispatch(&order, &options());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, PLAN);
}

/// Through the runner, a reply printed after dropped events fails the attempt, although it
/// would pass the step's check. The step keeps no output, the attempt is charged what Copilot
/// spent, and the repair task names the incomplete reply.
pub(crate) fn dropped_events_fail_the_attempt() {
    let scratch = Scratch::new("dropped-run");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "output": PLAN, "nano": 30_000_000_000_u64, "log": DROPPED }));
    let out = scratch.run("dropped", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stdout));
    let status = scratch.status("dropped");
    assert_eq!(status["status"], "blocked", "{status}");
    assert_eq!(status["results"][0]["passed"], false, "{status}");
    let actual = status["repairs"][0]["actual"].as_str().unwrap_or_default();
    assert!(actual.contains("reply-incomplete"), "{status}");
    let budget = json!({ "authorized": 20, "spent": 3, "reserved": 0 });
    assert_eq!(status["budget"], budget);
}

/// Through the runner, a reply that lost events from Copilot's stream passes its step on its
/// first attempt when Copilot's record of the session holds the result whole.
pub(crate) fn recorded_reply_passes_the_attempt() {
    let scratch = Scratch::new("gapped-run");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    let record = events(&[NOTES, RESULT], true);
    scratch.answer(&json!({
        "reply": GAPPED,
        "nano": 30_000_000_000_u64,
        "log": DROPPED,
        "session": { "id": SESSION, "events": record },
    }));
    let out = scratch.run("gapped", &["--credits-per-unit", "10"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("gapped");
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(status["results"][0]["passed"], true, "{status}");
    assert_eq!(
        status["results"].as_array().map(Vec::len),
        Some(1),
        "{status}"
    );
}
