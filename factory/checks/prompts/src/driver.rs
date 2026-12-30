//! From contract 43, the build routes a defect in a locked scenario's driver, its comparison,
//! back to the scenarios step, at `/needs_evidence/write-and-validate-scenarios`. The scenarios
//! step answers each defect in `evidence_answers` with the sources it read. It corrects the
//! `comparison_rules` of the cases a defect names, and changes such a case's `expected_result`
//! only when an answer cites a source. It changes nothing else in a case, and keeps every case
//! with its ID.
use crate::{
    Defect, defect,
    scope::{self, items, text},
};
use serde_json::Value;
use std::collections::BTreeSet;

/// The contract from which the build may route a driver defect back to the scenarios step.
pub(crate) const FROM: u8 = 43;

/// The step that owns the driver.
const OWNER: &str = "write-and-validate-scenarios";

/// The defect a build result under an earlier contract fails for naming a driver defect: the
/// workflow that run is pinned to has no route back for it.
pub(crate) fn unrouted(build: &Value, contract: u8) -> Vec<Defect> {
    if contract >= FROM || items(&build["needs_evidence"], OWNER).is_empty() {
        return Vec::new();
    }
    vec![defect(
        "driver-defect-unrouted",
        "a run on a contract before 43 has no route back to the scenarios step",
    )]
}

/// The defects of the scenarios step's reply to the build's driver defects: each is answered or
/// recorded as a gap with located sources, and each case differs from `prior`, the set this
/// reply replaces, only in the `comparison_rules` of a case a defect names, or in its
/// `expected_result` when an answer to a defect that names it cites a source.
pub(crate) fn answered(
    output: &Value,
    build: Option<&Value>,
    prior: Option<&Value>,
) -> Vec<Defect> {
    let Some(build) = build else {
        return Vec::new();
    };
    let asked = items(&build["needs_evidence"], OWNER);
    if asked.is_empty() {
        return Vec::new();
    }
    let mut defects = scope::answered(output, Some(build), OWNER, true);
    let named = |id: &str| {
        asked
            .iter()
            .filter(|defect| items(defect, "scenarios").iter().any(|case| case == id))
            .collect::<Vec<_>>()
    };
    let settled = |id: &str| {
        items(output, "evidence_answers").iter().any(|answer| {
            answer.get("answer").is_some()
                && named(id)
                    .iter()
                    .any(|defect| text(defect, "question") == text(answer, "question"))
        })
    };
    let earlier_set = prior.map_or(&[][..], |prior| items(prior, "scenarios"));
    let ids = |set: &[Value]| -> BTreeSet<String> {
        set.iter()
            .map(|entry| text(&entry["case"], "id").to_owned())
            .collect()
    };
    if prior.is_some() {
        let (before, after) = (ids(earlier_set), ids(items(output, "scenarios")));
        for id in before.difference(&after) {
            defects.push(defect(
                "driver-case-changed",
                format!(
                    "{id}: a reply to a driver defect keeps every case of the set it replaces, \
                     with its ID, so restore the case"
                ),
            ));
        }
        for id in after.difference(&before) {
            defects.push(defect(
                "driver-case-changed",
                format!(
                    "{id}: a reply to a driver defect adds no case and renames none, so remove \
                     the case or restore its earlier ID"
                ),
            ));
        }
    }
    for entry in items(output, "scenarios") {
        let id = text(&entry["case"], "id");
        let Some(before) = earlier_set
            .iter()
            .find(|earlier| text(&earlier["case"], "id") == id)
        else {
            continue;
        };
        let (now, then) = (&entry["case"], &before["case"]);
        let keys: BTreeSet<&String> = [now, then]
            .iter()
            .filter_map(|case| case.as_object())
            .flat_map(|case| case.keys())
            .collect();
        for key in keys
            .into_iter()
            .filter(|key| now[key.as_str()] != then[key.as_str()])
        {
            if named(id).is_empty()
                || !["comparison_rules", "expected_result"].contains(&key.as_str())
            {
                defects.push(defect(
                    "driver-case-changed",
                    format!(
                        "{id}: {key}: a driver defect lets the scenarios step correct only the \
                         `comparison_rules` of a case it names, so restore the field"
                    ),
                ));
            } else if key == "expected_result" && !settled(id) {
                defects.push(defect(
                    "expected-result-uncited",
                    format!(
                        "{id}: answer a defect that names the scenario, with the sources that \
                         show the result, or restore the expected result"
                    ),
                ));
            }
        }
    }
    defects
}
