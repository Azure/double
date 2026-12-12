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
