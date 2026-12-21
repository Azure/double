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
const DECLINED: &str =
    include_str!("../../../fixtures/prompts/service-build/recorded/subscriptions-list-decline.md");

/// The question that ends [`DECLINED`].
fn declined_question() -> &'static str {
    let at = DECLINED.find("Should I").unwrap();
    DECLINED[at..].trim()
}

/// The service-build build step's route backs, as the runner lists them in a work order.
fn route_backs() -> Value {
    json!([
        { "to": "select-scope", "when": "/needs_evidence/select-scope" },
        { "to": "discover-behavior", "when": "/needs_evidence/discover-behavior" },
    ])
}

/// Runs `copilot-dispatch` on an order with the build's route backs, whose agent replies with
/// `reply`, and returns the output it kept.
fn routed(test: &str, reply: &str) -> Value {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Build.\n").unwrap();
    scratch.answer(&json!({ "reply": reply, "nano": 1_000_000_000_u64 }));
    let mut order = scratch.order(Some(&prompt));
    order["route_back"] = route_backs();
    let out = scratch.dispatch(&order, &options());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(1));
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    serde_json::from_str(&kept).unwrap()
}

/// The recorded reply asks whether to follow the use case's stated requirements, so its question
/// routes back to scope, which owns requirement authority, instead of failing the attempt.
pub(crate) fn declined_question_routes_back_to_scope() {
    let question = declined_question();
    let kept = routed("question-scope", DECLINED);
    let expected = json!({
        "reply_question": question,
        "needs_evidence": { "select-scope": [{ "question": question }] }
    });
    assert_eq!(kept, expected);
}

/// A question about service behavior routes back to discovery, the last route back.
pub(crate) fn behavior_question_routes_back_to_discovery() {
    let question = "What does the list return when the tenant has no subscriptions?";
    let kept = routed(
        "question-discovery",
        &format!("Paging is next. {question}\n"),
    );
    let expected = json!({
        "reply_question": question,
        "needs_evidence": { "discover-behavior": [{ "question": question }] }
    });
    assert_eq!(kept, expected);
}

/// Scope phrases match whole words: questions about the `Authorization` header, an OAuth token's
/// scopes, and `$select` ask about service behavior, so they route back to discovery.
pub(crate) fn header_scope_and_select_questions_route_to_discovery() {
    for (test, question) in [
        (
            "question-authorization",
            "Does the service reject a request whose Authorization header has an expired token?",
        ),
        (
            "question-token-scopes",
            "Which OAuth token scopes does the client request for this audience?",
        ),
        (
            "question-select",
            "Does the list honor `$select` when it names a property the resource lacks?",
        ),
    ] {
        let kept = routed(test, &format!("Paging is next. {question}\n"));
        let expected = json!({
            "reply_question": question,
            "needs_evidence": { "discover-behavior": [{ "question": question }] }
        });
        assert_eq!(kept, expected, "{question}");
    }
}

/// A step with no route back has nowhere to send a question, so a reply that ends by asking the
/// operator one fails the attempt with `reply-asks-question` and the question, rather than as a
/// reply that merely lacks JSON.
pub(crate) fn question_without_a_route_back_fails_as_a_question() {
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
/// step keeps none of it: without a route back the attempt fails, and with one the step keeps
/// only the question.
pub(crate) fn question_after_the_result_keeps_no_output() {
    let reply = "```json\n{\"plan\": 1}\n```\n\nShould I also add paging, or stop here?\n";
    let answer = json!({ "reply": reply, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("question-after", &answer);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(!Path::new(order["output"].as_str().unwrap()).exists());
    assert!(stderr.contains("reply-asks-question"), "{stderr}");
    let kept = routed("question-after-routed", reply);
    assert!(kept.get("plan").is_none(), "{kept}");
    assert_eq!(
        kept["reply_question"],
        "Should I also add paging, or stop here?"
    );
}

/// Through the runner, a step with no route back fails the attempt on the recorded question: the
/// step's result doesn't pass, and the repair task names the question, so a retry or the run's
/// report says why.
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

/// A reply that says it is blocked, in the emphasis agents write it with, reports the block with
/// the rest of that line between its start and its spending, and still keeps the result that
/// ends the reply.
pub(crate) fn blocked_reply_reports_the_block() {
    let reply = "Tests pass.\n\n**Blocked:** `target-base` includes prose after its commit.\n\n\
                 ```json\n{\"plan\": 1}\n```\n";
    let answer = json!({ "reply": reply, "nano": 1_000_000_000_u64 });
    let (_scratch, order, out) = dispatched("blocked", &answer);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let reported = json!({ "blocked": "`target-base` includes prose after its commit." });
    let lines: Vec<String> = text(&out.stdout).lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            json!({ "started": true }).to_string(),
            reported.to_string(),
            json!({ "spent": 1 }).to_string(),
        ]
    );
    let kept = fs::read_to_string(order["output"].as_str().unwrap()).unwrap();
    assert_eq!(kept, "{\"plan\": 1}\n");
}
