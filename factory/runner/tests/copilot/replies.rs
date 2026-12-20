//! An agent's reply ends with the step's result as JSON. A reply whose JSON doesn't parse fails
//! the attempt with `reply-not-json`, the parse error, and where it is, rather than giving the
//! step an object that happens to parse inside it.
use crate::support::{Scratch, options, started_then_spent, text};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// Runs `copilot-dispatch` on an order whose agent replies as `answer` says, and returns its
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

/// The failure the dispatch program reported: it exits 1, still reports the call's spending,
/// writes no output, and says `reply-not-json` on standard error.
fn not_json(order: &Value, out: &Output) -> String {
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-not-json"), "{stderr}");
    stderr
}

/// A reply cut off inside its result, after a sentence that holds a complete example object,
/// fails at the end of the reply instead of keeping the example.
pub(crate) fn truncated_reply_is_not_json() {
    let answer = json!({ "output": "{\"plan\": {\"steps\": [1, 2", "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("truncated", &answer);
    let stderr = not_json(&order, &out);
    assert!(stderr.contains("line 5"), "{stderr}");
}

/// A result with a malformed value, such as a string with no opening quote, fails where the
/// value is, although objects nested in the result parse. The step gets none of them.
pub(crate) fn malformed_reply_keeps_no_nested_object() {
    let reply = "{\n  \"service\": \"vault\",\n  \"version\":ccefdee\",\n  \"operations\": [\n    \
                 {\"name\": \"list\"}\n  ]\n}\n";
    let answer = json!({ "reply": reply, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("malformed", &answer);
    let stderr = not_json(&order, &out);
    assert!(stderr.contains("line 3, column 13"), "{stderr}");
    assert!(stderr.contains("\"version\":ccefdee\","), "{stderr}");
}

/// A reply whose notes hold a `{` that no `}` closes, such as a path cut short, still keeps the
/// object that ends it.
pub(crate) fn unmatched_brace_in_notes_keeps_the_result() {
    let reply = "I will call `/items/{id` next.\n\n```json\n{\"plan\": {\"steps\": [1]}}\n```\n";
    let answer = json!({ "reply": reply, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("unmatched", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, "{\"plan\": {\"steps\": [1]}}\n");
}

/// A reply that ends in an array of objects has no object of its own to keep: the last object is
/// an element of the array.
pub(crate) fn array_reply_is_not_json() {
    let answer = json!({ "reply": "[{\"a\": 1}, {\"b\": 2}]\n", "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("array", &answer);
    let stderr = not_json(&order, &out);
    assert!(
        stderr.contains("followed by `]` at line 1, column 20"),
        "{stderr}"
    );
}

/// A recorded build-step reply that declined to implement and ended with a question to the
/// operator, with no result.
const DECLINED: &str = "The workflow passed scope, discovery, and scenario validation, but the \
                        build agent declined to implement because the tenant filtering, \
                        empty-list, missing-version/token, and paging expectations remain open \
                        against Microsoft sources. The repository is still clean; budget is \
                        209/280 spent. Should I treat the issue comment's explicit requirements \
                        as authoritative for implementation while leaving Azure validation open, \
                        continue searching for independent Microsoft evidence first, or stop?\n";

/// No one answers during a run, so a reply that ends by asking the operator a question fails the
/// attempt with `reply-asks-question` and the question, rather than as a reply that merely
/// lacks JSON.
pub(crate) fn question_reply_fails_as_a_question() {
    let answer = json!({ "reply": DECLINED, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("question", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-asks-question"), "{stderr}");
    assert!(stderr.contains("or stop?"), "{stderr}");
}

/// A result followed by a question to the operator is a result the agent hasn't settled, so the
/// step keeps no output from it.
pub(crate) fn question_after_the_result_keeps_no_output() {
    let reply = "```json\n{\"plan\": 1}\n```\n\nShould I also add paging, or stop here?\n";
    let answer = json!({ "reply": reply, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("question-after", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-asks-question"), "{stderr}");
}

/// Through the runner, the recorded question fails the attempt: the step's result doesn't pass,
/// and the repair task names the question, so a retry or the run's report says why.
pub(crate) fn question_reply_fails_the_attempt() {
    let scratch = Scratch::new("question-run");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "reply": DECLINED, "nano": 30_000_000_000_u64 }));
    let out = scratch.run("question", &["--credits-per-unit", "10"]);
    assert!(!out.status.success(), "{}", text(&out.stdout));
    let status = scratch.status("question");
    assert_eq!(status["status"], "blocked", "{status}");
    assert_eq!(status["results"][0]["passed"], false, "{status}");
    let actual = status["repairs"][0]["actual"].as_str().unwrap_or_default();
    assert!(actual.contains("reply-asks-question"), "{status}");
}
