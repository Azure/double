//! An agent writes its result to the file its prompt names, so a result the reply can't hold
//! still reaches the step. The file decides the output when it exists; the end of the reply
//! decides it only when the file is absent.
use crate::support::{PLAN, Scratch, options, started_then_spent, text};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// Runs `copilot-dispatch` on an order whose agent behaves as `answer` says, and returns its
/// result with the order.
fn dispatched(test: &str, answer: &Value) -> (Scratch, Value, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(answer);
    let order = scratch.order(Some(&prompt));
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
