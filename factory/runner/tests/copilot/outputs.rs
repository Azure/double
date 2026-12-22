//! An agent writes its result to the file its prompt names, so a result the reply can't hold
//! still reaches the step. The file decides the output when it exists; the end of the reply
//! decides it only when the file is absent.
use crate::support::{PLAN, Scratch, options, started_then_spent, text};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// Runs `copilot-dispatch` on an order whose agent behaves as `answer` says, and returns its
/// result with the order.
fn dispatched(test: &str, answer: &Value) -> (Scratch, Value, Output) {
    dispatched_with(test, answer, None, None)
}

/// Runs `copilot-dispatch` as [`dispatched`] does, on an order that lists `routes` as its route
/// backs when given, after leaving `stale` as the attempt's `result/result.json` when given.
fn dispatched_with(
    test: &str,
    answer: &Value,
    routes: Option<Value>,
    stale: Option<&str>,
) -> (Scratch, Value, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(answer);
    let mut order = scratch.order(Some(&prompt));
    if let Some(routes) = routes {
        order["route_back"] = routes;
    }
    if let Some(stale) = stale {
        let dir = scratch.root.join("order").join("result");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("result.json"), stale).unwrap();
    }
    let out = scratch.dispatch(&order, &options());
    (scratch, order, out)
}

/// What the order's output file holds.
fn kept(order: &Value) -> String {
    fs::read_to_string(order["output"].as_str().unwrap()).unwrap()
}

/// A valid result of about 100 KB, which no reply holds whole.
fn large() -> String {
    let steps: Vec<String> = (0..2_000)
        .map(|number| format!("step {number} of the plan, written out in full detail"))
        .collect();
    let text = json!({ "plan": steps }).to_string();
    assert!(text.len() > 100_000);
    text
}

/// An agent that writes a 100 KB result to its file and replies with prose only gives the step
/// exactly that result.
pub(crate) fn large_output_file_is_the_output() {
    let file = large();
    let answer = json!({ "reply": "I wrote the plan.", "file": file, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("large", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert_eq!(kept(&order), format!("{file}\n"));
}

/// A reply cut off inside its result would fail as `reply-not-json`, but the file holds the
/// result whole, so the attempt passes with the file's object.
pub(crate) fn output_file_beats_a_cut_off_reply() {
    let answer = json!({
        "reply": "```json\n{\"plan\": {\"steps\": [1, 2",
        "file": PLAN,
        "nano": 1_000_000_000_u64,
    });
    let (_scratch, order, out) = dispatched("cut-off", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(kept(&order), PLAN);
}

/// Copilot logged dropped events for the session, and its record of the session ends in a
/// compaction rather than the result, which would fail the attempt as `reply-incomplete`. The
/// file holds the result, so the attempt passes.
pub(crate) fn output_file_beats_a_reply_that_lost_events() {
    let session = "00000000-0000-4000-8000-000000000001";
    let log = format!(
        "2026-12-12T15:08:29.988Z [WARNING] [rust:copilot_sdk::router] dropped events held for \
         an unregistered session: too many events or bytes held for unregistered sessions \
         {{\"session_id\":\"{session}\",\"dropped\":8192,\"dropped_bytes\":4470787,\
         \"request_ids\":\"[]\"}}\n"
    );
    let start = json!({ "type": "session.start", "data": { "sessionId": session } });
    let compaction = json!({ "type": "session.compaction_complete", "data": {} });
    let events = format!("{start}\n{compaction}\n");
    let answer = json!({
        "reply": "Working.",
        "file": PLAN,
        "log": log,
        "session": { "id": session, "events": events },
        "nano": 1_000_000_000_u64,
    });
    let (_scratch, order, out) = dispatched("lost-events", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(kept(&order), PLAN);
}

/// A file that doesn't parse fails the attempt with a message that names the file and the
/// position of the error, and the reply's own result isn't used in its place.
pub(crate) fn malformed_output_file_fails_at_its_position() {
    let file = "{\n  \"plan\": [1, 2,\n  \"version\":ccefdee\"\n}\n";
    let answer = json!({ "output": PLAN, "file": file, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("malformed-file", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("result.json"), "{stderr}");
    assert!(stderr.contains("line 3, column 12"), "{stderr}");
    assert!(stderr.contains("byte offset 30"), "{stderr}");
}

/// An agent that writes no file still gives the step the object that ends its reply.
pub(crate) fn reply_result_is_used_without_an_output_file() {
    let answer = json!({ "output": PLAN, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("no-file", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(kept(&order), PLAN);
}

/// The question that ends a reply in the tests below, which asks about scope.
const QUESTION: &str = "Which requirements are in scope?";

/// A reply that ends with a question still routes back when the agent wrote its file, because the
/// result it holds is one the agent still asks about.
pub(crate) fn question_after_the_file_routes_back() {
    let routes = json!([{ "to": "select-scope", "when": "/needs_evidence/select-scope" }]);
    let answer = json!({
        "reply": format!("I wrote the plan. {QUESTION}"),
        "file": PLAN,
        "nano": 1_000_000_000_u64,
    });
    let (_scratch, order, out) = dispatched_with("file-question", &answer, Some(routes), None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let asked: Value = serde_json::from_str(&kept(&order)).unwrap();
    let expected = json!({
        "reply_question": QUESTION,
        "needs_evidence": { "select-scope": [{ "question": QUESTION }] }
    });
    assert_eq!(asked, expected);
}

/// Without a route back, a reply that ends with a question fails as `reply-asks-question` and
/// keeps no output, although the agent wrote its file.
pub(crate) fn question_after_the_file_fails_without_a_route_back() {
    let answer = json!({
        "reply": format!("I wrote the plan. {QUESTION}"),
        "file": PLAN,
        "nano": 1_000_000_000_u64,
    });
    let (_scratch, order, out) = dispatched("file-question-unrouted", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(stderr.contains("reply-asks-question"), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// A valid file left in the attempt's folder by an earlier call is not this call's result: when
/// the agent writes no file, the reply decides the output, or fails the attempt.
pub(crate) fn stale_output_file_is_not_the_output() {
    let stale = "{\"plan\": \"stale\"}\n";
    let answer = json!({ "output": PLAN, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched_with("stale", &answer, None, Some(stale));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(kept(&order), PLAN);

    let answer = json!({ "reply": "Done.", "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched_with("stale-no-reply", &answer, None, Some(stale));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("reply-not-json"), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// An earlier result the dispatcher can't delete could pass for this call's result, so the call is
/// refused before Copilot starts.
pub(crate) fn undeletable_earlier_result_refuses_the_call() {
    let scratch = Scratch::new("stale-undeletable");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN, "nano": 1_000_000_000_u64 }));
    let order = scratch.order(Some(&prompt));
    let held = scratch
        .root
        .join("order")
        .join("result")
        .join("result.json");
    fs::create_dir_all(&held).unwrap();
    fs::write(held.join("keep"), "x").unwrap();
    let out = scratch.dispatch(&order, &options());
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("cannot remove the earlier result"),
        "{stderr}"
    );
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// A file that isn't UTF-8 fails, naming the file and the first invalid byte, with no output.
pub(crate) fn non_utf8_output_file_fails() {
    let answer =
        json!({ "output": PLAN, "file_bytes": [123, 34, 255, 125], "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("non-utf8", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("output-file-not-json"), "{stderr}");
    assert!(stderr.contains("isn't UTF-8"), "{stderr}");
    assert!(stderr.contains("byte offset 2"), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// A file that holds JSON but not an object fails, naming the file, with no output.
pub(crate) fn non_object_output_file_fails() {
    let answer = json!({ "output": PLAN, "file": "[1]", "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("non-object", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("output-file-not-json"), "{stderr}");
    assert!(stderr.contains("result.json"), "{stderr}");
    assert!(stderr.contains("isn't an object"), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
}

/// Windows PowerShell 5.1 writes a byte order mark at the start of a UTF-8 file. The file still
/// gives the step its result, and a parse error after the mark counts the mark in its offset.
pub(crate) fn output_file_with_a_byte_order_mark_is_the_output() {
    let file = format!("\u{feff}{PLAN}");
    let answer = json!({ "reply": "Done.", "file": file, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("bom", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(kept(&order), PLAN);

    let answer = json!({ "file": "\u{feff}{\"plan\": }", "nano": 1_000_000_000_u64 });
    let (_scratch, _order, out) = dispatched("bom-malformed", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("line 1, column 10, byte offset 12"),
        "{stderr}"
    );
}
