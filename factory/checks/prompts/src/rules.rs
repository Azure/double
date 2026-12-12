//! Rules a JSON Schema cannot state: they compare the output with the inputs it was built from.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Every failure for `step`; an empty list means the output passes.
pub(crate) fn check(step: &str, output: &Value, inputs: &BTreeMap<String, Value>) -> Vec<String> {
    let scenarios = inputs.get("write-and-validate-scenarios");
    match step {
        "write-and-validate-scenarios" => scenarios_rules(output, inputs.get("references")),
        "build-the-fake" => scenarios.map_or_else(Vec::new, |locked| build_rules(output, locked)),
        "check-and-repair" => {
            scenarios.map_or_else(Vec::new, |locked| evaluation_rules(output, locked))
        }
        "run-acceptance" => acceptance_rules(output),
        "publish-results" => scenarios.map_or_else(Vec::new, |locked| {
            publish_rules(output, locked, inputs.get("run-acceptance"))
        }),
        _ => Vec::new(),
    }
}

fn items<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// Locked scenarios by case ID.
fn locked(scenarios: &Value) -> BTreeMap<&str, &Value> {
    items(scenarios, "/scenarios")
        .iter()
        .map(|scenario| (text(scenario, "/case/id"), scenario))
        .collect()
}

fn required_ids(scenarios: &Value) -> BTreeSet<&str> {
    items(scenarios, "/scenarios")
        .iter()
        .filter(|scenario| scenario["required"] == Value::Bool(true))
        .map(|scenario| text(scenario, "/case/id"))
        .collect()
}

fn scenarios_rules(output: &Value, references: Option<&Value>) -> Vec<String> {
    let mut failures = Vec::new();
    let authorized: BTreeMap<&str, &Value> = references
        .map(|value| items(value, "/authorizations"))
        .unwrap_or_default()
        .iter()
        .map(|authorization| (text(authorization, "/id"), authorization))
        .collect();
    let mut seen = BTreeSet::new();
    let mut awaiting = false;
    for scenario in items(output, "/scenarios") {
        let id = text(scenario, "/case/id");
        if !seen.insert(id) {
            failures.push(format!("case `{id}` appears more than once"));
        }
        let kind = text(scenario, "/validation/kind");
        let validated = scenario["azure_validated"] == Value::Bool(true);
        if validated != matches!(kind, "azure" | "recorded") {
            failures.push(format!(
                "case `{id}`: `azure_validated` is {validated} for `{kind}` validation; only `azure` and `recorded` validate against Azure"
            ));
        }
        let question = scenario.pointer("/case/expected_result").is_some_and(Value::is_object);
        if question != (kind == "open") {
            failures.push(format!(
                "case `{id}`: an `open` case gives its expected result as a question, and every other case gives it as text"
            ));
        }
        if kind != "open" && scenario["locked"] != Value::Bool(true) {
            failures.push(format!("case `{id}` is validated as `{kind}` but not locked"));
        }
        if matches!(kind, "azure" | "awaiting-reference") {
            let authorization = text(scenario, "/validation/authorization");
            match authorized.get(authorization) {
                None => failures.push(format!(
                    "case `{id}` cites authorization `{authorization}`, which the `references` input does not list"
                )),
                Some(found) => {
                    let covers = items(found, "/cases").iter().any(|case| case.as_str() == Some(id));
                    if !covers {
                        failures.push(format!(
                            "authorization `{authorization}` does not cover case `{id}`"
                        ));
                    }
                }
            }
            awaiting |= kind == "awaiting-reference";
        }
    }
    if output["awaiting_reference"] != Value::Bool(awaiting) {
        failures.push(format!(
            "`awaiting_reference` must be {awaiting}: it is true exactly when a case awaits an authorized reference run"
        ));
    }
    failures
}

fn build_rules(output: &Value, scenarios: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    let cases = locked(scenarios);
    let mut built = BTreeSet::new();
    for scenario in items(output, "/scenarios") {
        let id = text(scenario, "/id");
        built.insert(id);
        match cases.get(id) {
            None => failures.push(format!("scenario `{id}` is not a locked scenario")),
            Some(case) => {
                if scenario.get("expected_result") != case.pointer("/case/expected_result") {
                    failures.push(format!(
                        "scenario `{id}`: the expected result differs from the locked one"
                    ));
                }
            }
        }
    }
    for id in required_ids(scenarios).difference(&built) {
        failures.push(format!("required scenario `{id}` is missing from the build"));
    }
    if output["scenario_review"] != Value::Bool(true) && text(output, "/package/result") != "passed"
    {
        failures.push("the package command did not pass".to_owned());
    }
    failures
}

fn evaluation_rules(output: &Value, scenarios: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    let cases = locked(scenarios);
    let required = required_ids(scenarios);
    let mut evaluated = BTreeSet::new();
    for scenario in items(output, "/scenarios") {
        let id = text(scenario, "/id");
        evaluated.insert(id);
        if !cases.contains_key(id) {
            failures.push(format!("scenario `{id}` is not a locked scenario"));
        }
        let result = text(scenario, "/result");
        if required.contains(id) && result != "passed" {
            failures.push(format!("required scenario `{id}` {result}"));
        }
    }
    for id in required.difference(&evaluated) {
        failures.push(format!("required scenario `{id}` was not evaluated"));
    }
    if text(output, "/package/result") != "passed" {
        failures.push("the package command did not pass".to_owned());
    }
    if let Some(Value::Object(faulty)) = output.get("faulty_examples") {
        for (name, example) in faulty {
            if example.get("not_applicable").is_some() {
                continue;
            }
            if text(example, "/result") != "failed" || items(example, "/failing").is_empty() {
                failures.push(format!(
                    "the `{name}` faulty example must fail at least one scenario"
                ));
            }
        }
    }
    failures
}

fn count(value: &Value, field: &str) -> u64 {
    value.get(field).and_then(Value::as_u64).unwrap_or(0)
}

fn acceptance_rules(output: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    let cases = items(output, "/cases");
    let mut tally = BTreeMap::new();
    for case in cases {
        *tally.entry(text(case, "/outcome")).or_insert(0_u64) += 1;
    }
    for (field, outcome) in [("passed", "passed"), ("failed", "failed"), ("skipped", "skipped"), ("errors", "error")] {
        let stated = count(output, field);
        let counted = tally.get(outcome).copied().unwrap_or(0);
        if stated != counted {
            failures.push(format!("`{field}` is {stated} but {counted} cases are `{outcome}`"));
        }
    }
    if count(output, "failed") + count(output, "errors") > 0 {
        failures.push("acceptance has failed or errored cases".to_owned());
    }
    if count(output, "passed") < count(output, "required") {
        failures.push("fewer cases passed than acceptance requires".to_owned());
    }
    failures
}

fn publish_rules(output: &Value, scenarios: &Value, acceptance: Option<&Value>) -> Vec<String> {
    let mut failures = Vec::new();
    let cases = locked(scenarios);
    let open: BTreeSet<&str> = items(scenarios, "/scenarios")
        .iter()
        .filter(|scenario| scenario["azure_validated"] != Value::Bool(true))
        .map(|scenario| text(scenario, "/case/id"))
        .collect();
    let reported: BTreeSet<&str> = items(output, "/azure_validated_open")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for id in open.difference(&reported) {
        failures.push(format!("scenario `{id}` has open Azure validation but is not reported as open"));
    }
    for outcome in items(output, "/outcomes") {
        let id = text(outcome, "/id");
        match cases.get(id) {
            None => failures.push(format!("outcome `{id}` is not a locked scenario")),
            Some(case) => {
                if outcome["azure_validated"] == Value::Bool(true)
                    && case["azure_validated"] != Value::Bool(true)
                {
                    failures.push(format!(
                        "outcome `{id}` claims Azure validation the scenarios do not record"
                    ));
                }
            }
        }
    }
    if let Some(acceptance) = acceptance
        && count(acceptance, "failed") + count(acceptance, "errors") > 0
        && output["gap"] != Value::Bool(true)
    {
        failures.push("acceptance has failed or errored cases, so `gap` must be true".to_owned());
    }
    failures
}
