//! A question result: the output `copilot-dispatch` writes when an agent's reply ends by asking
//! the operator a question and the step can route back. It holds the question in
//! `reply_question` and asks it of the step that owns the answer, such as
//! `{"reply_question": Q, "needs_evidence": {"select-scope": [{"question": Q}]}}`, so the run
//! routes back, that step researches the question, and the asking step runs again with the
//! answer in its inputs.
use crate::{
    Defect, defect,
    scope::{items, text},
    workflow,
};
use serde_json::{Map, Value, json};
use std::path::Path;

/// The defect code that names a question the run can't answer.
const QUESTION: &str = "reply-asks-question";

/// The defects of `output` when it is a question result, or `None` when it isn't one. Before
/// contract 9 a question result fails as `reply-asks-question`, as the reply it came from did.
/// From contract 9 it passes when it asks its one question through one of the step's route backs,
/// and fails as `reply-asks-question` when a step it routes back to already answered the
/// question or recorded a gap for it, so a repeated question names what the loop found.
pub(crate) fn asked<'v>(
    output: &Value,
    step: &str,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Option<Vec<Defect>>, String> {
    let Some(asked) = output.get("reply_question") else {
        return Ok(None);
    };
    let question = asked.as_str().unwrap_or_default().trim();
    if contract < 9 {
        return Ok(Some(vec![defect(
            QUESTION,
            format!(
                "{question}: no one answers during a run, so decide from the step's inputs and \
                 instructions, and return the step's result"
            ),
        )]));
    }
    let routes = workflow::route_backs(workflow, step)?;
    let asks_one = routes
        .iter()
        .any(|(_, when)| !question.is_empty() && expected(question, when) == *output);
    if !asks_one {
        let listed: Vec<String> = routes
            .iter()
            .map(|(to, when)| format!("`{when}` for `{to}`"))
            .collect();
        return Ok(Some(vec![defect(
            "question-unroutable",
            format!(
                "{question}: a question result holds only `reply_question` and the same question \
                 at one of the step's route backs: {}",
                listed.join(", ")
            ),
        )]));
    }
    Ok(Some(repeats(&[question], &routes, input)))
}

/// The defects of a step's structured questions: from contract 9, each question in one of the
/// step's route backs, such as `/needs_evidence/discover-behavior`, fails as
/// `reply-asks-question` when the step it asks already answered it or recorded a gap for it, so a
/// question the loop has settled is not routed back again.
pub(crate) fn repeated<'v>(
    output: &Value,
    step: &str,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    if contract < 9 {
        return Ok(Vec::new());
    }
    let routes = workflow::route_backs(workflow, step)?;
    let mut defects = Vec::new();
    for (to, when) in &routes {
        let Some(asked) = output.pointer(when) else {
            continue;
        };
        let questions: Vec<&str> = asked
            .as_array()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|entry| text(entry, "question").trim())
            .filter(|question| !question.is_empty())
            .collect();
        let route = [(to.clone(), when.clone())];
        defects.extend(repeats(&questions, &route, input));
    }
    Ok(defects)
}

/// A `reply-asks-question` defect for each of `questions` that a step in `routes` already
/// answered or recorded a gap for in its `evidence_answers`.
fn repeats<'v>(
    questions: &[&str],
    routes: &[(String, String)],
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    for question in questions {
        for (to, _) in routes {
            let Some(entry) = input(to).and_then(|answers| {
                items(answers, "evidence_answers")
                    .iter()
                    .find(|entry| text(entry, "question") == *question)
            }) else {
                continue;
            };
            let found = match entry.get("gap") {
                Some(gap) => format!("`{to}` recorded a gap: {}", gap.as_str().unwrap_or("")),
                None => format!("`{to}` answered it: {}", text(entry, "answer")),
            };
            defects.push(defect(
                QUESTION,
                format!(
                    "{question}: the run routed this question back, and {found}; settle the \
                     choice from that entry, the step's inputs, and the open-choice rules, and \
                     return the step's result"
                ),
            ));
        }
    }
    defects
}

/// The question result that asks `question` at the output pointer `when`.
fn expected(question: &str, when: &str) -> Value {
    let mut value = json!([{ "question": question }]);
    for key in when.trim_start_matches('/').rsplit('/') {
        value = Value::Object(Map::from_iter([(key.to_owned(), value)]));
    }
    value["reply_question"] = json!(question);
    value
}
