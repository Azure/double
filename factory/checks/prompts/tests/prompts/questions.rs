//! A question an agent asks the operator routes back to the step that owns its answer. The
//! dispatcher turns the reply into a question result, the check accepts it from contract 9, the
//! owning step answers it, and the asking step fails naming the question only when the loop
//! couldn't answer it.
use crate::support::{Tree, fixture};
use serde_json::{Value, json};

/// The recorded Subscriptions - List build reply that declined the work and asked the operator
/// whether to go on.
pub(crate) const DECLINED: &str = include_str!(
    "../../../../fixtures/prompts/service-build/recorded/subscriptions-list-decline.md"
);

/// The question that ends [`DECLINED`], as the dispatcher quotes it.
pub(crate) fn declined_question() -> &'static str {
    let at = DECLINED.find("Should I").unwrap();
    DECLINED[at..].trim()
}

/// The question result the dispatcher writes for `question` asked of `owner`.
pub(crate) fn asked(question: &str, owner: &str) -> Value {
    let mut needs = json!({});
    needs[owner] = json!([{ "question": question }]);
    json!({ "reply_question": question, "needs_evidence": needs })
}

/// Under contract 8 or earlier a question result fails as `reply-asks-question` with the
/// question, as the reply it came from did. From contract 9 the build's question result passes,
/// so the run routes it back.
pub(crate) fn question_result_passes_from_contract_9() {
    let tree = Tree::new("question-contract");
    let question = declined_question();
    let build = asked(question, "select-scope");
    for contract in ["7", "8"] {
        let checked = tree.check_under(Some(contract), "build-the-fake", &build, &[]);
        checked.names(&format!("build-the-fake: reply-asks-question: {question}"));
    }
    tree.check_under(Some("9"), "build-the-fake", &build, &[])
        .passes("build-the-fake");
    let scenarios = asked(question, "discover-behavior");
    tree.check_under(Some("7"), "write-and-validate-scenarios", &scenarios, &[])
        .names("write-and-validate-scenarios: reply-asks-question: ");
    tree.check_under(Some("9"), "write-and-validate-scenarios", &scenarios, &[])
        .passes("write-and-validate-scenarios");
}

/// A question result that asks a step the asking step doesn't route back to, adds another field,
/// or asks a different question than it quotes, fails as `question-unroutable`.
pub(crate) fn question_result_must_ask_through_a_route_back() {
    let tree = Tree::new("question-unroutable");
    let question = declined_question();
    let mut extra = asked(question, "select-scope");
    extra["scenarios"] = json!([]);
    let mut other = asked(question, "select-scope");
    other["needs_evidence"]["select-scope"][0]["question"] = json!("Which version?");
    for wrong in [asked(question, "check-and-repair"), extra, other] {
        tree.check_under(Some("9"), "build-the-fake", &wrong, &[])
            .names(&format!("build-the-fake: question-unroutable: {question}"));
    }
}

/// When the step the question routed to recorded a gap, or answered it, asking it again fails as
/// `reply-asks-question` and names the question and what that step found.
pub(crate) fn repeated_question_names_the_gap() {
    let tree = Tree::new("question-gap");
    let question = declined_question();
    let build = asked(question, "select-scope");
    let mut scope = fixture("select-scope");
    scope["evidence_answers"] = json!([{
        "question": question,
        "gap": "No source settles whether to follow the issue comment.",
        "sources": ["docs/design/principles.md"]
    }]);
    let checked = tree.check_under(
        Some("9"),
        "build-the-fake",
        &build,
        &[("select-scope", &scope)],
    );
    checked.names(&format!(
        "build-the-fake: reply-asks-question: {question}: the run routed this question back, \
         and `select-scope` recorded a gap: No source settles"
    ));
    scope["evidence_answers"][0] = json!({
        "question": question,
        "answer": "Build every locked scenario and keep an unsourced requirement unresolved.",
        "sources": ["factory/prompts/service-build/open-choices.md"]
    });
    tree.check_under(
        Some("9"),
        "build-the-fake",
        &build,
        &[("select-scope", &scope)],
    )
    .names("build-the-fake: reply-asks-question: ");
}

/// From contract 9, a question the scenarios step routes back is answered like the build's:
/// scope fails a reply that leaves it out and passes one that answers it. Under contract 8 the
/// scenarios step doesn't route back, so scope doesn't read its questions.
pub(crate) fn scope_answers_a_scenarios_question() {
    let tree = Tree::new("question-scenarios");
    let question = "Does the use case put tenant filtering in scope?";
    let scenarios = asked(question, "select-scope");
    let routed = [("write-and-validate-scenarios", &scenarios)];
    let mut reply = fixture("select-scope");
    tree.check_under(Some("8"), "select-scope", &reply, &routed)
        .passes("select-scope");
    tree.check_under(Some("9"), "select-scope", &reply, &routed)
        .names(&format!("select-scope: question-unanswered: {question}"));
    reply["evidence_answers"] = json!([{
        "question": question,
        "answer": "Yes: the use case lists tenant filtering as a requirement.",
        "sources": ["factory/prompts/service-build/open-choices.md"]
    }]);
    tree.check_under(Some("9"), "select-scope", &reply, &routed)
        .passes("select-scope");
}
