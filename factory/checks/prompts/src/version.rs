//! The rules a schema can't state for the version-update workflow's steps: each output against
//! the versions it was given, the tested run's published result, and the candidate run.
use crate::{
    Defect, coverage, defect, schema,
    scope::{items, text},
};
use serde_json::{Map, Value, json};
use std::path::Path;

/// The steps this module checks.
pub(crate) const STEPS: &[&str] = &[
    "compare-versions",
    "prepare-candidate",
    "exercise-candidate",
    "resolve-difference",
    "record-coverage",
];

/// The defects in `step`'s output. `input` finds a step input by name.
pub(crate) fn check<'v>(
    step: &str,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let none = Value::Null;
    let comparison = input("compare-versions").unwrap_or(&none);
    let tested = input("tested").unwrap_or(&none);
    Ok(match step {
        "compare-versions" => {
            let candidate = input("candidate").unwrap_or(&none);
            let mut defects = candidate_input(candidate, workflow, contract)?;
            defects.extend(compare(output, candidate, tested));
            defects
        }
        "prepare-candidate" => prepare(output, comparison, tested),
        "exercise-candidate" => exercise(
            output,
            input("prepare-candidate").unwrap_or(&none),
            comparison,
            contract >= 12,
        ),
        "resolve-difference" => resolved(output, comparison),
        "record-coverage" => record(
            output,
            comparison,
            input("prepare-candidate").unwrap_or(&none),
            input("exercise-candidate").unwrap_or(&none),
            tested,
        ),
        _ => Vec::new(),
    })
}

/// The `candidate` workflow input against `schemas/version.schema.json` beside the workflow.
fn candidate_input(
    candidate: &Value,
    workflow: &Path,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    if candidate.is_null() {
        return Ok(Vec::new());
    }
    let schema = workflow
        .parent()
        .unwrap_or(Path::new("."))
        .join("schemas/version.schema.json");
    Ok(schema::validate(&schema, candidate, contract)?
        .into_iter()
        .map(|found| defect("input-invalid", format!("candidate: {}", found.detail)))
        .collect())
}

/// The API versions and clients of a versions object.
fn versions(value: &Value) -> Value {
    json!({ "api": value["api"], "clients": value["clients"] })
}

/// The ids of the scenarios a published result required.
fn required_ids(tested: &Value) -> Vec<&str> {
    items(tested, "outcomes")
        .iter()
        .filter(|outcome| outcome["required"] == true)
        .map(|outcome| text(outcome, "id"))
        .collect()
}

fn compare(output: &Value, candidate: &Value, tested: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !tested.is_null() {
        if versions(&output["tested"]) != versions(&tested["versions"]) {
            defects.push(defect(
                "version-mismatch",
                "tested versions differ from the tested run's",
            ));
        }
        if output["tested"]["commit"] != tested["commit"] {
            defects.push(defect(
                "version-mismatch",
                "tested commit differs from the tested run's",
            ));
        }
        let known: Vec<&str> = items(tested, "outcomes")
            .iter()
            .map(|o| text(o, "id"))
            .collect();
        for id in items(output, "affected").iter().filter_map(Value::as_str) {
            if !known.contains(&id) {
                defects.push(defect("unknown-scenario", id));
            }
        }
    }
    if !candidate.is_null() && versions(&output["candidate"]) != versions(candidate) {
        defects.push(defect(
            "version-mismatch",
            "candidate versions differ from the input",
        ));
    }
    let changed = items(output, "changes")
        .iter()
        .any(|change| change["behavior_change"] == true);
    if output["behavior_changed"].as_bool() != Some(changed) {
        defects.push(defect(
            "behavior-flag-mismatch",
            format!("behavior_changed must be {changed}, as the changes say"),
        ));
    }
    if changed {
        match output.get("resolve") {
            None => defects.push(defect(
                "resolve-missing",
                "a behavior change needs `resolve`",
            )),
            Some(resolve) => {
                let clients: Map<String, Value> = items(&output["candidate"], "clients")
                    .iter()
                    .map(|client| {
                        (
                            text(client, "package").to_owned(),
                            client["version"].clone(),
                        )
                    })
                    .collect();
                let wanted = json!({ "api": output["candidate"]["api"], "clients": clients });
                if resolve["versions"] != wanted {
                    defects.push(defect(
                        "resolve-version-mismatch",
                        "resolve.versions must be the candidate versions",
                    ));
                }
            }
        }
    }
    for side in ["tested", "candidate"] {
        for kind in ["contract", "client"] {
            let cited: Vec<&Value> = items(output, "sources")
                .iter()
                .filter(|entry| text(entry, "side") == side && text(entry, "kind") == kind)
                .collect();
            if cited.is_empty() {
                defects.push(defect("source-missing", format!("{side} {kind}")));
            }
            for entry in cited {
                let source = &entry["source"];
                if source.get("commit").is_none() && source.get("version").is_none() {
                    defects.push(defect("source-unpinned", format!("{side} {kind}")));
                }
            }
        }
    }
    defects
}

fn prepare(output: &Value, comparison: &Value, tested: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !comparison.is_null() && versions(output) != versions(&comparison["candidate"]) {
        defects.push(defect(
            "version-mismatch",
            "the candidate versions differ from the comparison's",
        ));
    }
    let listed: Vec<&str> = items(output, "scenarios")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let affected = items(comparison, "affected")
        .iter()
        .filter_map(Value::as_str);
    let mut needed: Vec<&str> = required_ids(tested).into_iter().chain(affected).collect();
    needed.sort_unstable();
    needed.dedup();
    for id in needed {
        if !listed.contains(&id) {
            defects.push(defect("required-scenario-dropped", id));
        }
    }
    if text(&output["package"], "result") != "passed" {
        defects.push(defect(
            "package-failed",
            "the candidate package didn't build",
        ));
    }
    defects
}

/// Whether a traced case ran at a candidate API version. From contract 12 (`listed`) a case's
/// `api_version` lists each version its request sends, and any one of them counts; before it
/// the whole `api_version` is one version.
fn ran_at(traced: &Value, apis: &[&Value], listed: bool) -> bool {
    if listed {
        coverage::listed(traced).any(|version| apis.iter().any(|api| *api == version))
    } else {
        apis.contains(&&traced["api_version"])
    }
}

/// The defect a traced case's API versions show: none was traced, from contract 12 its list is
/// malformed as the scenarios check refuses one, or none of its versions is a candidate's.
fn api_defect(id: &str, traced: &Value, apis: &[&Value], listed: bool) -> Option<Defect> {
    if traced.is_null() {
        return Some(defect("candidate-api-not-run", id));
    }
    if let Some(reason) = coverage::malformed(traced).filter(|_| listed) {
        let given = text(traced, "api_version");
        return Some(defect(
            "api-version-malformed",
            format!("{id}: `{given}`: {reason}"),
        ));
    }
    (!ran_at(traced, apis, listed)).then(|| defect("candidate-api-not-run", id))
}

fn exercise(output: &Value, prepared: &Value, comparison: &Value, listed: bool) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !prepared.is_null() && output["product"] != prepared["package"]["image"] {
        defects.push(defect(
            "product-mismatch",
            "the run's product isn't the prepared image",
        ));
    }
    let candidate = &comparison["candidate"];
    for client in items(candidate, "clients") {
        let (package, version) = (text(client, "package"), text(client, "version"));
        let ran = items(output, "clients")
            .iter()
            .any(|used| used["versions"][package] == version);
        if !ran {
            defects.push(defect(
                "candidate-client-not-run",
                format!("{package} {version}"),
            ));
        }
    }
    let apis: Vec<&Value> = items(candidate, "api").iter().collect();
    let scenarios: Vec<&str> = items(prepared, "scenarios")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for id in &scenarios {
        let traced = &output["trace"][id];
        defects.extend(api_defect(id, traced, &apis, listed));
        let version = items(candidate, "clients")
            .iter()
            .find(|client| text(client, "package") == text(&traced["client"], "name"));
        if !traced.is_null() && version.is_none_or(|c| c["version"] != traced["client"]["version"])
        {
            defects.push(defect("candidate-client-not-run", *id));
        }
        let outcome = items(output, "scenarios")
            .iter()
            .find(|scenario| text(scenario, "id") == *id)
            .map(|scenario| text(scenario, "outcome"));
        if outcome != Some("passed") {
            defects.push(defect("scenario-not-passed", *id));
        }
    }
    let control = items(&output["control"], "scenarios");
    if control.is_empty() {
        defects.push(defect("control-missing", "the run has no control run"));
    }
    for scenario in control {
        match text(scenario, "outcome") {
            "failed" => (),
            "passed" => defects.push(defect("control-passed", text(scenario, "id"))),
            outcome => defects.push(defect(
                "control-inconclusive",
                format!(
                    "{}: {outcome} under the control product, not a recorded failure",
                    text(scenario, "id")
                ),
            )),
        }
    }
    if !control.is_empty() {
        for id in &scenarios {
            if !control.iter().any(|scenario| text(scenario, "id") == *id) {
                defects.push(defect(
                    "control-inconclusive",
                    format!("{id}: no result under the control product"),
                ));
            }
        }
    }
    if output["accepted"] != true {
        defects.push(defect(
            "acceptance-rejected",
            "the acceptance check didn't accept the run",
        ));
    }
    defects
}

fn resolved(output: &Value, comparison: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if output["gap"] == true {
        if items(output, "gaps").is_empty() {
            defects.push(defect(
                "gap-unexplained",
                "a gap needs the evidence or input it lacks",
            ));
        }
        return defects;
    }
    if !comparison.is_null() && versions(&output["versions"]) != versions(&comparison["candidate"])
    {
        defects.push(defect(
            "resolve-version-mismatch",
            "the build didn't test the candidate versions",
        ));
    }
    if output["required"] != output["passed"] {
        defects.push(defect(
            "resolve-unproven",
            "not every required scenario passed",
        ));
    }
    defects
}

fn record(
    output: &Value,
    comparison: &Value,
    prepared: &Value,
    report: &Value,
    tested: &Value,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let given_tested = versions(&tested["versions"]);
    let given_candidate = versions(&comparison["candidate"]);
    if !tested.is_null() && versions(&output["versions"]["tested"]) != given_tested {
        defects.push(defect(
            "version-mismatch",
            "tested versions differ from the tested run's",
        ));
    }
    if !comparison.is_null() && versions(&output["versions"]["candidate"]) != given_candidate {
        defects.push(defect(
            "version-mismatch",
            "candidate versions differ from the comparison's",
        ));
    }
    if !prepared.is_null() && output["commit"] != prepared["commit"] {
        defects.push(defect(
            "commit-mismatch",
            "the commit isn't the one the candidate packaged",
        ));
    }
    let outcome = |id: &str| {
        items(report, "scenarios")
            .iter()
            .find(|scenario| text(scenario, "id") == id)
            .map(|scenario| text(scenario, "outcome"))
    };
    for result in items(output, "results") {
        let id = text(result, "id");
        if outcome(id) != Some(text(result, "outcome")) {
            defects.push(defect("result-mismatch", id));
        }
    }
    let supported = output["supported"] == true;
    if supported {
        for id in items(prepared, "scenarios")
            .iter()
            .filter_map(Value::as_str)
        {
            if outcome(id) != Some("passed") {
                defects.push(defect("support-unproven", id));
            }
        }
    }
    let row = |wanted: &Value| {
        items(output, "matrix")
            .iter()
            .find(|row| versions(row) == *wanted)
    };
    if !tested.is_null() {
        match row(&given_tested) {
            None => defects.push(defect("prior-result-missing", "the tested version's row")),
            Some(found) => {
                let published = (&tested["commit"], &tested["required"], &tested["passed"]);
                if (&found["commit"], &found["required"], &found["passed"]) != published {
                    defects.push(defect("prior-result-changed", "the tested version's row"));
                }
            }
        }
    }
    if supported && !comparison.is_null() {
        match row(&given_candidate) {
            None => defects.push(defect("candidate-row-missing", "the candidate's row")),
            Some(found) => {
                let proven = (&prepared["commit"], &report["required"], &report["passed"]);
                if (&found["commit"], &found["required"], &found["passed"]) != proven {
                    defects.push(defect("candidate-row-mismatch", "the candidate's row"));
                }
            }
        }
    }
    defects
}
