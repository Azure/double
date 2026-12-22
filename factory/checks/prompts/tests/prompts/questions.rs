//! A question an agent asks the operator routes back to the step that owns its answer. The
//! dispatcher turns the reply into a question result, the check accepts it from contract 9, the
//! owning step answers it, and the asking step fails naming the question only when the loop
//! couldn't answer it.
use crate::{
    support::{BEFORE_CLIENT_ROUTE, CLIENT_ROUTE, Tree, fixture},
    version,
};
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

/// A step with no route back has no step to ask, so under every contract its question result
/// fails as `reply-asks-question` and tells the agent to decide from its inputs: a service-build
/// step from contract 9, and a version-update step under the contract its workflow passes.
pub(crate) fn question_without_route_back_decides_from_inputs() {
    let question = declined_question();
    let output = json!({ "reply_question": question });
    let decide = "no one answers during a run, so decide from the step's inputs";
    let tree = Tree::new("question-no-route");
    for contract in ["9", "12"] {
        tree.check_under(Some(contract), "check-and-repair", &output, &[])
            .names(&format!(
                "check-and-repair: reply-asks-question: {question}: {decide}"
            ));
    }
    let tree = version::tree("question-version");
    for step in ["compare-versions", "prepare-candidate", "record-coverage"] {
        version::check(&tree, step, &output, &[]).names(&format!(
            "{step}: reply-asks-question: {question}: {decide}"
        ));
    }
}

/// Discovery routes back to scope only to ask about a client it names, so a question its reply
/// ends with still has no step to ask: the question result fails as `reply-asks-question` and
/// tells the agent to decide from its inputs, and the run doesn't route back to scope. A run on
/// contract 27 fails it the same way, as it did before the route back.
pub(crate) fn discovery_question_decides_from_inputs() {
    discovery_question_fails_under(CLIENT_ROUTE);
}

/// A discovery question result fails as `reply-asks-question` under contract 27, as it did
/// before discovery routed back to scope.
pub(crate) fn discovery_question_keeps_its_verdict_before_the_client_route() {
    discovery_question_fails_under(BEFORE_CLIENT_ROUTE);
}

/// Checks that a discovery question result under `contract` fails as `reply-asks-question` and
/// tells the agent to decide from its inputs.
fn discovery_question_fails_under(contract: &str) {
    let tree = Tree::new(&format!("question-discovery-{contract}"));
    let question = declined_question();
    let discovery = asked(question, "select-scope");
    tree.check_under(Some(contract), "discover-behavior", &discovery, &[])
        .names(&format!(
            "discover-behavior: reply-asks-question: {question}: no one answers during a run, so \
             decide from the step's inputs"
        ));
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

/// From contract 9, a structured question in `needs_evidence` that repeats one the step it asks
/// already answered, or recorded a gap for, fails as `reply-asks-question` and names the question
/// and what that step found, for the scenarios step and the build alike. Under contract 8 the same
/// output passes and routes back as before.
pub(crate) fn repeated_structured_question_names_the_answer() {
    let tree = Tree::new("question-structured");
    let question = "Does List return deleted resource groups while they delete?";
    let mut discovery = fixture("discover-behavior");
    let found = [
        (
            json!({
                "question": question,
                "answer": "No: List omits a group once its delete is accepted.",
                "sources": ["docs/design/principles.md"]
            }),
            "`discover-behavior` answered it: No: List omits",
        ),
        (
            json!({
                "question": question,
                "gap": "No source shows List during a delete.",
                "sources": ["docs/design/principles.md"]
            }),
            "`discover-behavior` recorded a gap: No source shows",
        ),
    ];
    for step in ["write-and-validate-scenarios", "build-the-fake"] {
        let mut output = fixture(step);
        output["needs_evidence"] = json!({ "discover-behavior": [{ "question": question }] });
        for (entry, named) in &found {
            discovery["evidence_answers"] = json!([entry]);
            let inputs = [("discover-behavior", &discovery)];
            tree.check_under(Some("9"), step, &output, &inputs)
                .names(&format!(
                    "{step}: reply-asks-question: {question}: the run routed this question back, \
                     and {named}"
                ));
            assert!(
                !tree
                    .check_under(Some("8"), step, &output, &inputs)
                    .stderr
                    .contains("reply-asks-question"),
                "{step} under contract 8 reads the structured question as before"
            );
        }
    }
}
