//! A question result: the output `agent-dispatch` writes when an agent's reply ends by asking
//! the operator a question and the step can route back. It holds the question in
//! `reply_question` and asks it of the step that owns the answer, such as
//! `{"reply_question": Q, "needs_evidence": {"select-scope": [{"question": Q}]}}`, so the run
//! routes back, that step researches the question, and the asking step runs again with the
//! answer in its inputs.
use crate::{
    Defect, defect, schema,
    scope::{self, items, text},
    workflow,
};
use serde_json::{Value, json};
use std::path::Path;

/// The defect code that names a question the run can't answer.
const QUESTION: &str = "reply-asks-question";

pub(crate) const RECOVERY: u8 = 7;

/// The step contract from which a failed scenarios check asks for evidence with [`RECOVERY`].
/// A run pinned to an earlier contract keeps the ordinary failure.
pub(crate) const RECOVERY_FROM: u8 = 65;

/// A failed scenarios check can certify just the evidence questions, without certifying the
/// scenarios. Use their existing schema, and don't ask again about an answer or gap.
pub(crate) fn recovery(
    step: &str,
    draft: bool,
    output: &Value,
    schema: &Path,
    contract: u8,
    defects: &[Defect],
) -> Result<Option<Value>, String> {
    if step != "write-and-validate-scenarios"
        || draft
        || contract < RECOVERY_FROM
        || defects.is_empty()
        || defects.iter().any(|found| found.code == QUESTION)
        || output.get("reply_question").is_some()
        // Evidence can't fix a run input or a machine that couldn't run a task.
        || defects.iter().any(|found| {
            crate::INPUT_ONLY.iter().any(|(code, _)| *code == found.code)
        })
        || defects.iter().all(|found| found.code == crate::operations::UNPROVISIONED)
    {
        return Ok(None);
    }
    let Some(needs) = output.get("needs_evidence") else {
        return Ok(None);
    };
    if !needs.as_object().is_some_and(|targets| {
        targets.values().any(|items| {
            items
                .as_array()
                .is_some_and(|questions| !questions.is_empty())
        })
    }) || !schema::validate_at(schema, "/properties/needs_evidence", needs, contract)?.is_empty()
    {
        return Ok(None);
    }
    Ok(Some(json!({ "needs_evidence": needs })))
}

/// The defects of `output` when it is a question result, or `None` when it isn't one. Before
/// contract 9, and under any contract for a step with no route back, a question result fails as
/// `reply-asks-question`, as the reply it came from did. From contract 9 a step that routes back
/// passes a question result when it asks its one question through one of its route backs, and
/// fails it as `reply-asks-question` when a step it routes back to already answered the
/// question or recorded a gap for it, so a repeated question names what the loop found.
/// Discovery's route back to scope asks only about a client it names, not a question, so a
/// discovery question result fails as `reply-asks-question` as it would with no route back.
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
    let unanswered = || {
        Ok(Some(vec![defect(
            QUESTION,
            format!(
                "{question}: no one answers during a run, so decide from the step's inputs and \
                 instructions, and return the step's result"
            ),
        )]))
    };
    if contract < 9 {
        return unanswered();
    }
    // Discovery asks scope only about a named client, so its route back to scope takes no
    // question from a reply.
    let routes: Vec<(String, String)> = workflow::route_backs(workflow, step)?
        .into_iter()
        .filter(|(_, when)| !(step == scope::CLIENT_ASKER && when == scope::CLIENT_QUESTIONS))
        .collect();
    if routes.is_empty() {
        return unanswered();
    }
    let asks_one = routes
        .iter()
        .any(|(_, when)| !question.is_empty() && asks_at(output, question, when));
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

/// Whether `output` is the question result that asks `question` at the output pointer `when`:
/// besides `reply_question`, it holds one key at each level down to `[{"question": question}]`,
/// and `when` reads that value as the runner reads a branch's pointer, with `~1` and `~0` decoded.
fn asks_at(output: &Value, question: &str, when: &str) -> bool {
    let mut rest = output.clone();
    let Some(fields) = rest.as_object_mut() else {
        return false;
    };
    fields.remove("reply_question");
    let mut node = &rest;
    while let Some(fields) = node.as_object() {
        let mut values = fields.values();
        match (values.next(), values.next()) {
            (Some(value), None) => node = value,
            _ => return false,
        }
    }
    let asked = json!([{ "question": question }]);
    *node == asked && output.pointer(when) == Some(&asked)
}

#[cfg(test)]
mod tests {
    use super::asks_at;
    use serde_json::json;

    const QUESTION: &str = "Does List page?";

    #[test]
    fn escaped_pointer_names_the_decoded_key() {
        let decoded = json!({
            "reply_question": QUESTION,
            "questions": { "service/behavior": [{ "question": QUESTION }] }
        });
        assert!(asks_at(&decoded, QUESTION, "/questions/service~1behavior"));
        let literal = json!({
            "reply_question": QUESTION,
            "questions": { "service~1behavior": [{ "question": QUESTION }] }
        });
        assert!(!asks_at(&literal, QUESTION, "/questions/service~1behavior"));
        let tilde = json!({
            "reply_question": QUESTION,
            "questions": { "a~1b": [{ "question": QUESTION }] }
        });
        assert!(asks_at(&tilde, QUESTION, "/questions/a~01b"));
        assert!(!asks_at(&tilde, QUESTION, "/questions/a~1b"));
    }

    #[test]
    fn question_result_holds_only_the_question() {
        let when = "/needs_evidence/select-scope";
        let asked = json!({
            "reply_question": QUESTION,
            "needs_evidence": { "select-scope": [{ "question": QUESTION }] }
        });
        assert!(asks_at(&asked, QUESTION, when));
        assert!(!asks_at(&asked, "Another?", when));
        let mut extra = asked.clone();
        extra["scenarios"] = json!([]);
        assert!(!asks_at(&extra, QUESTION, when));
        let mut sibling = asked.clone();
        sibling["needs_evidence"]["discover-behavior"] = json!([]);
        assert!(!asks_at(&sibling, QUESTION, when));
    }
}
