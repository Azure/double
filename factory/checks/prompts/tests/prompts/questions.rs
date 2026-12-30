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

/// From contract 43, the scenarios step answers a driver defect the build routed back: a reply
/// that leaves it out fails, an answer with sources passes, a named case may change its
/// `comparison_rules`, and its `expected_result` only when an answer cites a source. Any other
/// change to a case, and any change to a case no defect names, fails as `driver-case-changed`.
/// A build result that names a driver defect under an earlier contract fails as
/// `driver-defect-unrouted`.
pub(crate) fn scenarios_step_answers_a_driver_defect() {
    let tree = Tree::new("question-driver");
    let question = "The driver compares the message text whole, tracking ID included.";
    let prior = fixture("write-and-validate-scenarios");
    let id = prior["scenarios"][0]["case"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut build = fixture("build-the-fake");
    build["needs_evidence"] = json!({ "write-and-validate-scenarios": [{
        "question": question,
        "scenarios": [id],
        "assertion": "tests/drivers/groups.rs::create",
        "actual": "message ends with a tracking ID",
        "expected": "message equals the recorded text",
        "sources": ["docs/design/principles.md"]
    }] });
    let inputs = [
        ("build-the-fake", &build),
        ("write-and-validate-scenarios", &prior),
    ];
    let step = "write-and-validate-scenarios";
    let mut reply = prior.clone();
    tree.check_under(Some("43"), step, &reply, &inputs)
        .names(&format!("{step}: question-unanswered: {question}"));
    reply["evidence_answers"] = json!([{
        "question": question,
        "answer": "The driver now compares the error code and the message prefix.",
        "sources": ["docs/design/principles.md"]
    }]);
    tree.check_under(Some("43"), step, &reply, &inputs)
        .passes(step);
    let other = reply["scenarios"][1]["case"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    reply["scenarios"][1]["case"]["expected_result"] = json!("Status 404 with a different body.");
    tree.check_under(Some("43"), step, &reply, &inputs)
        .names(&format!(
            "{step}: driver-case-changed: {other}: expected_result"
        ));
    reply["scenarios"][1]["case"] = prior["scenarios"][1]["case"].clone();
    reply["scenarios"][1]["case"]["comparison_rules"] = json!("Compare the whole message.");
    tree.check_under(Some("43"), step, &reply, &inputs)
        .names(&format!(
            "{step}: driver-case-changed: {other}: comparison_rules"
        ));
    reply["scenarios"][1]["case"] = prior["scenarios"][1]["case"].clone();
    reply["scenarios"][0]["case"]["action"] = json!("Send a different request.");
    tree.check_under(Some("43"), step, &reply, &inputs)
        .names(&format!("{step}: driver-case-changed: {id}: action"));
    reply["scenarios"][0]["case"] = prior["scenarios"][0]["case"].clone();
    reply["scenarios"][0]["case"]["comparison_rules"] =
        json!("Compare the error code and the message up to its first tracking ID.");
    tree.check_under(Some("43"), step, &reply, &inputs)
        .passes(step);
    reply["scenarios"][0]["case"]["expected_result"] = json!("Status 404 with a different body.");
    tree.check_under(Some("43"), step, &reply, &inputs)
        .passes(step);
    reply["evidence_answers"] = json!([{
        "question": question,
        "gap": "No source shows the driver is at fault.",
        "sources": ["docs/design/principles.md"]
    }]);
    tree.check_under(Some("43"), step, &reply, &inputs)
        .names(&format!("{step}: expected-result-uncited: {id}"));
    tree.check_under(Some("42"), "build-the-fake", &build, &[])
        .names("build-the-fake: driver-defect-unrouted: ");
}

/// A reply to a driver defect keeps every case of the set it replaces: renaming a case, removing
/// one, or adding one fails as `driver-case-changed` and names the case.
pub(crate) fn driver_defect_reply_keeps_every_case() {
    let tree = Tree::new("question-driver-ids");
    let question = "The driver compares the message text whole, tracking ID included.";
    let prior = fixture("write-and-validate-scenarios");
    let id = |index: usize| {
        prior["scenarios"][index]["case"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (first, second) = (id(0), id(1));
    let mut build = fixture("build-the-fake");
    build["needs_evidence"] = json!({ "write-and-validate-scenarios": [{
        "question": question,
        "scenarios": [first],
        "assertion": "tests/drivers/groups.rs::create",
        "actual": "message ends with a tracking ID",
        "expected": "message equals the recorded text",
        "sources": ["docs/design/principles.md"]
    }] });
    let inputs = [
        ("build-the-fake", &build),
        ("write-and-validate-scenarios", &prior),
    ];
    let step = "write-and-validate-scenarios";
    let mut answered = prior.clone();
    answered["evidence_answers"] = json!([{
        "question": question,
        "answer": "The driver now compares the error code and the message prefix.",
        "sources": ["docs/design/principles.md"]
    }]);
    tree.check_under(Some("43"), step, &answered, &inputs)
        .passes(step);

    let mut renamed = answered.clone();
    renamed["scenarios"][1]["case"]["id"] = json!(format!("{second}-renamed"));
    tree.check_under(Some("43"), step, &renamed, &inputs)
        .names(&format!("{step}: driver-case-changed: {second}: "));
    tree.check_under(Some("43"), step, &renamed, &inputs)
        .names(&format!("{step}: driver-case-changed: {second}-renamed: "));

    let mut removed = answered.clone();
    removed["scenarios"].as_array_mut().unwrap().remove(1);
    tree.check_under(Some("43"), step, &removed, &inputs)
        .names(&format!("{step}: driver-case-changed: {second}: "));

    let mut added = answered.clone();
    let mut extra = prior["scenarios"][1].clone();
    extra["case"]["id"] = json!(format!("{second}-extra"));
    added["scenarios"].as_array_mut().unwrap().push(extra);
    tree.check_under(Some("43"), step, &added, &inputs)
        .names(&format!("{step}: driver-case-changed: {second}-extra: "));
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
