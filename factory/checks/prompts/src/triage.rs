//! The rules a schema can't state for the review-triage workflow: every waiting pull request is
//! sorted at its head, every item cites something the reader can open, and the second check
//! judges every item that isn't left to a person.
use crate::{Defect, defect};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

/// Where the repository keeps the rules and decisions that can settle an item.
const RULES: [&str; 4] = ["docs/", ".github/", "CONTRIBUTING.md", "AGENTS.md"];

/// The defects in a step's output. A missing input skips the rules that compare with it.
pub(crate) fn check<'v>(
    step: &str,
    output: &Value,
    root: &Path,
    input: &impl Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    if step == "sort-waiting" {
        input("waiting").map_or_else(Vec::new, |waiting| sorted(output, waiting, root))
    } else {
        input("sort-waiting").map_or_else(Vec::new, |sorted| confirmed(output, sorted))
    }
}

fn sorted(output: &Value, waiting: &Value, root: &Path) -> Vec<Defect> {
    let mut defects = Vec::new();
    let items = list(&output["items"]);
    let pulls = list(&waiting["items"]);
    let mut ids = BTreeSet::new();
    for item in items {
        let id = &item["id"];
        if !ids.insert(id.as_u64()) {
            defects.push(defect("triage-id", format!("two items have the id {id}")));
        }
        let number = &item["pull_request"];
        let pull = pulls.iter().find(|pull| &pull["number"] == number);
        let Some(pull) = pull else {
            defects.push(defect(
                "triage-pull-request",
                format!("#{number} isn't waiting"),
            ));
            continue;
        };
        if item["head"] != pull["head"] {
            defects.push(defect(
                "triage-head",
                format!("item {id} doesn't name the head of #{number}"),
            ));
        }
        let outcome = item["outcome"].as_str().unwrap_or_default();
        let citation = item["citation"].as_str().unwrap_or_default();
        if !cited(citation, outcome, &pull["author"], waiting, root) {
            defects.push(defect(
                "triage-citation",
                format!(
                    "item {id} cites `{citation}`: cite a rules file in this repository or the id of an entry in the input; settled and follow-up need a rules file or an entry by a maintainer who wrote neither the item's pull request nor the entry's"
                ),
            ));
        }
        for other in list(&item["also_waiting"]) {
            if outcome != "human"
                || other == number
                || !pulls.iter().any(|pull| &pull["number"] == other)
            {
                defects.push(defect(
                    "triage-also-waiting",
                    format!(
                        "item {id} names #{other} in `also_waiting`: only a `human` item names other waiting pull requests"
                    ),
                ));
            }
        }
        for (needs, field) in [("human", "brief"), ("follow-up", "follow_up")] {
            if outcome == needs && !item[field].is_object() {
                defects.push(defect(
                    "triage-detail",
                    format!("item {id} is `{needs}`, so it gives `{field}`"),
                ));
            }
        }
    }
    for pull in pulls {
        if !items.iter().any(|item| {
            item["pull_request"] == pull["number"]
                || list(&item["also_waiting"]).contains(&pull["number"])
        }) {
            defects.push(defect(
                "triage-missing",
                format!("#{} has no item", pull["number"]),
            ));
        }
    }
    defects
}

/// Whether `citation` is a rules file, with an optional `#anchor`, or an entry of the input. An
/// author's own words settle nothing. That an agent's words, such as a contribution review
/// report, settle nothing is for the second agent's prompt to check. `author` wrote the item's
/// pull request.
fn cited(citation: &str, outcome: &str, author: &Value, waiting: &Value, root: &Path) -> bool {
    let path = citation.split('#').next().unwrap_or_default();
    if RULES.iter().any(|rules| path.starts_with(rules)) && !path.contains("..") {
        return root.join(path).is_file();
    }
    let decides = matches!(outcome, "settled" | "follow-up");
    ["items", "context"]
        .iter()
        .flat_map(|name| list(&waiting[*name]))
        .any(|pull| {
            list(&pull["entries"]).iter().any(|entry| {
                entry["id"] == citation
                    && (!decides
                        || entry["maintainer"] == true
                            && entry["author"] != pull["author"]
                            && entry["author"] != *author)
            })
        })
}

fn confirmed(output: &Value, sorted: &Value) -> Vec<Defect> {
    let proposed: BTreeSet<Option<u64>> = list(&sorted["items"])
        .iter()
        .filter(|item| item["outcome"] != "human")
        .map(|item| item["id"].as_u64())
        .collect();
    let mut judged = BTreeSet::new();
    let mut defects = Vec::new();
    for verdict in list(&output["verdicts"]) {
        let id = &verdict["id"];
        if !proposed.contains(&id.as_u64()) || !judged.insert(id.as_u64()) {
            defects.push(defect(
                "triage-verdict",
                format!("item {id} takes no verdict, or has two"),
            ));
        }
    }
    for id in proposed.difference(&judged).flatten() {
        defects.push(defect(
            "triage-unjudged",
            format!("item {id} has no verdict"),
        ));
    }
    defects
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
