//! Rules for the build, evaluation, acceptance, and published outputs against the locked scenarios.
use crate::docs::{COUNTS, SERVICES};
use crate::lists::{beside_catalog, beside_crate_table, beside_suites};
use crate::operations::Place;
use crate::pins;
use crate::record::Attempt;
use crate::registry::{self, Registry};
use crate::{
    Defect, defect,
    scope::{items, text},
    sources::{self, normalize},
};
use azure_double_service_registry::not_emulated::without;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::{Command, Stdio},
};

/// The scenarios output's entries by case id.
fn by_id(scenarios: Option<&Value>) -> BTreeMap<&str, &Value> {
    scenarios
        .map(|scenarios| items(scenarios, "scenarios"))
        .unwrap_or_default()
        .iter()
        .map(|entry| (text(&entry["case"], "id"), entry))
        .collect()
}

fn locked(entry: &Value) -> bool {
    entry["locked"].as_bool() == Some(true)
}

/// Whether `test` names one test: `<file>::<test name>`, with no spaces, rather than a command.
fn named_test(test: &str) -> bool {
    test.split_once("::")
        .is_some_and(|(file, name)| !file.is_empty() && !name.is_empty())
        && !test.contains(char::is_whitespace)
}

/// The build implements every locked scenario as written and nothing that isn't locked, and
/// every implemented scenario names its own tests under every contract: a test another
/// implemented scenario also cites is evidence for at most one of them. Under the current
/// contract, every scenario left unimplemented also says why and cites a location discovery read.
/// A scenario that names a token validator names a client discovery recorded. A requirement the
/// build lists as `unresolved` names only scenarios the build leaves not implemented. A scenario a
/// question in `needs_evidence` names waits for the answer, so it may stay unimplemented. The
/// package may fail while the build waits only when a question names a scenario that exists and
/// that the build leaves not implemented; a question with no such scenario waits for nothing.
/// With `checked`, the check builds the package itself, so the build's record of whether it
/// passed fails nothing here.
pub(crate) fn build(
    build: &Value,
    scenarios: Option<&Value>,
    discovery: Option<&Value>,
    current: bool,
    checked: bool,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let Some(scenarios) = scenarios else {
        return defects;
    };
    let cases = by_id(Some(scenarios));
    let review = build["scenario_review"].as_bool() == Some(true);
    let asked = asked(build);
    let reviewed = |id: &str| {
        (review && items(&build["review"], "scenarios").iter().any(|r| r == id))
            || asked
                .iter()
                .any(|question| items(question, "scenarios").iter().any(|s| s == id))
    };
    let read = discovery.filter(|_| current).map(sources::read);
    let clients: Vec<&Value> = discovery
        .map(|discovery| items(discovery, "clients"))
        .unwrap_or_default()
        .iter()
        .map(|client| &client["client"])
        .collect();
    let mut seen = BTreeSet::new();
    let mut citing: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for entry in items(build, "scenarios") {
        let id = text(entry, "id");
        seen.insert(id);
        let Some(case) = cases.get(id) else {
            defects.push(defect("unknown-scenario", id));
            continue;
        };
        if entry["expected_result"] != case["case"]["expected_result"] {
            defects.push(defect(
                "changed-expectation",
                format!("{id}: the build copies the locked expected result unchanged"),
            ));
        }
        let implemented = text(entry, "status") == "implemented";
        if current && !implemented && text(entry, "reason").trim().is_empty() {
            defects.push(defect("reason-missing", id));
        }
        if let Some(read) = &read
            && !implemented
            && !items(entry, "sources")
                .iter()
                .filter_map(Value::as_str)
                .any(|source| read.contains(&normalize(source)))
        {
            defects.push(defect(
                "untraced-source",
                format!("{id}: none of its sources is a location discovery read"),
            ));
        }
        let validator = &entry["validator"];
        if validator.is_object() && !clients.contains(&validator) {
            defects.push(defect(
                "validator-unpinned",
                format!(
                    "{id}: {} {} {}",
                    text(validator, "language"),
                    text(validator, "package"),
                    text(validator, "version")
                ),
            ));
        }
        if implemented {
            for test in items(entry, "tests").iter().filter_map(Value::as_str) {
                if !named_test(test) {
                    defects.push(defect("test-unnamed", format!("{id}: {test}")));
                }
                citing.entry(test).or_default().insert(id);
            }
        }
        if locked(case) && !implemented && !reviewed(id) {
            defects.push(defect("locked-not-implemented", id));
        }
        if !locked(case) && implemented {
            defects.push(defect("unlocked-implemented", id));
        }
        if implemented && items(entry, "tests").is_empty() {
            defects.push(defect("untested", id));
        }
    }
    for id in cases.keys().filter(|id| !seen.contains(*id)) {
        defects.push(defect("scenario-missing", *id));
    }
    defects.extend(unresolved(build, &cases));
    for (test, ids) in citing.iter().filter(|(_, ids)| ids.len() > 1) {
        let ids: Vec<&str> = ids.iter().copied().collect();
        defects.push(defect(
            "implemented-shared-test",
            format!("{test}: {}", ids.join(", ")),
        ));
    }
    defects.extend(package(build, review, &asked, &cases, checked));
    defects
}

/// The questions the build sends back to scope, discovery, and, for a comparison defect, the
/// scenarios step.
fn asked(build: &Value) -> Vec<&Value> {
    [
        "select-scope",
        "discover-behavior",
        "write-and-validate-scenarios",
    ]
    .iter()
    .flat_map(|step| items(&build["needs_evidence"], step))
    .collect()
}

/// The scenarios that exist, that a question in `asked` names, and that the build leaves not
/// implemented: they wait for the answer, so the package may fail meanwhile.
fn waiting<'a>(
    build: &Value,
    asked: &[&'a Value],
    cases: &BTreeMap<&str, &Value>,
) -> BTreeSet<&'a str> {
    let open = |id: &str| {
        items(build, "scenarios")
            .iter()
            .any(|entry| text(entry, "id") == id && text(entry, "status") != "implemented")
    };
    asked
        .iter()
        .flat_map(|question| items(question, "scenarios"))
        .filter_map(Value::as_str)
        .filter(|id| cases.contains_key(id) && open(id))
        .collect()
}

/// The operations that need no covering test yet: a waiting scenario covers each, and so does no
/// other locked scenario. A scenario that isn't locked can't be implemented.
fn waiting_operations<'a>(build: &Value, scenarios: &'a Value) -> BTreeSet<&'a str> {
    let cases = by_id(Some(scenarios));
    let waiting = waiting(build, &asked(build), &cases);
    let mut held = BTreeSet::new();
    let mut due = BTreeSet::new();
    for (id, case) in &cases {
        let covers = items(case, "covers").iter().filter_map(Value::as_str);
        if waiting.contains(id) {
            held.extend(covers);
        } else if locked(case) {
            due.extend(covers);
        }
    }
    // `covers` also names experiences, in prose; an operation ID has no space.
    held.retain(|name| !due.contains(name) && !name.contains(char::is_whitespace));
    held
}

/// Whether the build's package may fail: during a review, or while a question waits for a
/// scenario, as [`build`] describes. Without the scenarios the check doesn't judge the package.
pub(crate) fn package_may_fail(build: &Value, scenarios: Option<&Value>) -> bool {
    let Some(scenarios) = scenarios else {
        return true;
    };
    build["scenario_review"].as_bool() == Some(true)
        || !waiting(build, &asked(build), &by_id(Some(scenarios))).is_empty()
}

/// A defect for each scenario a question names that doesn't exist, and, unless the check builds
/// the package itself, `package-failed` when the build records a failed package outside a review
/// and no question names a scenario that exists and that the build leaves not implemented.
fn package(
    build: &Value,
    review: bool,
    asked: &[&Value],
    cases: &BTreeMap<&str, &Value>,
    checked: bool,
) -> Vec<Defect> {
    let mut defects: Vec<Defect> = asked
        .iter()
        .flat_map(|question| items(question, "scenarios"))
        .filter_map(Value::as_str)
        .filter(|id| !cases.contains_key(id))
        .map(|id| defect("unknown-scenario", id))
        .collect();
    if !checked
        && text(&build["package"], "result") != "passed"
        && !review
        && waiting(build, asked, cases).is_empty()
    {
        defects.push(defect("package-failed", text(&build["package"], "command")));
    }
    defects
}

/// A requirement the build lists as `unresolved` names only scenarios that exist and that the
/// build leaves not implemented.
fn unresolved(build: &Value, cases: &BTreeMap<&str, &Value>) -> Vec<Defect> {
    let implemented: BTreeSet<&str> = items(build, "scenarios")
        .iter()
        .filter(|entry| text(entry, "status") == "implemented")
        .map(|entry| text(entry, "id"))
        .collect();
    let mut defects = Vec::new();
    for item in items(build, "unresolved") {
        for id in items(item, "scenarios").iter().filter_map(Value::as_str) {
            if implemented.contains(id) {
                defects.push(defect(
                    "unresolved-implemented",
                    format!("{}: {id}", text(item, "requirement")),
                ));
            } else if !cases.contains_key(id) {
                defects.push(defect("unknown-scenario", id));
            }
        }
    }
    defects
}

/// From this contract, an evaluation names the record its own package run left.
pub(crate) const PACKAGE_RECORD_FROM: u8 = 26;

/// From this contract, a missing or invalid `package.result` or scenario `result` is left to the
/// schema, which reports the evaluation's own output, and `package-failed` and `scenario-failed`
/// name only a valid verdict that isn't `passed`.
pub(crate) const VERDICTS_FROM: u8 = 48;

/// The files the evaluation cites are ones its attempt wrote: each scenario's `artifact` and,
/// from [`PACKAGE_RECORD_FROM`], `package.record`. An output no run retains has no attempt to
/// hold them to.
fn cited(evaluation: &Value, attempt: &Attempt, contract: u8) -> Vec<Defect> {
    let mut defects = Vec::new();
    for entry in items(evaluation, "scenarios") {
        let path = text(entry, "artifact");
        let detail = format!("{}: {path}", text(entry, "id"));
        match attempt.wrote(path) {
            None => defects.push(defect("evaluation-file-missing", detail)),
            Some(false) => defects.push(defect("evaluation-file-stale", detail)),
            Some(true) => {}
        }
    }
    match evaluation["package"]["record"].as_str() {
        Some(path) => match attempt.wrote(path) {
            None => defects.push(defect("package-record-missing", path)),
            Some(false) => defects.push(defect("package-record-stale", path)),
            Some(true) => {}
        },
        None if contract >= PACKAGE_RECORD_FROM => defects.push(defect(
            "package-record-missing",
            "package.record names no file",
        )),
        None => {}
    }
    defects
}

/// The evaluation passed every locked scenario it ran and every locked required scenario with
/// fresh values, and cites files its `attempt` wrote. The suite excludes an open scenario, so a
/// result for one isn't a failure. Without the scenarios to say which are locked, every result
/// counts.
pub(crate) fn evaluate(
    evaluation: &Value,
    scenarios: Option<&Value>,
    attempt: Option<&Attempt>,
    contract: u8,
) -> Vec<Defect> {
    let mut defects = attempt.map_or_else(Vec::new, |attempt| cited(evaluation, attempt, contract));
    let package = text(&evaluation["package"], "result");
    if if contract >= VERDICTS_FROM {
        package == "failed"
    } else {
        package != "passed"
    } {
        defects.push(defect(
            "package-failed",
            text(&evaluation["package"], "command"),
        ));
    }
    let cases = by_id(scenarios);
    let judged = |id: &str| scenarios.is_none() || cases.get(id).is_none_or(|case| locked(case));
    let results = items(evaluation, "scenarios");
    for entry in results {
        let id = text(entry, "id");
        if scenarios.is_some() && !cases.contains_key(id) {
            defects.push(defect("unknown-scenario", id));
        }
        let result = text(entry, "result");
        let not_passed = if contract >= VERDICTS_FROM {
            ["failed", "skipped", "error"].contains(&result)
        } else {
            result != "passed"
        };
        if judged(id) && not_passed {
            defects.push(defect(
                "scenario-failed",
                format!("{id}: {}", text(entry, "result")),
            ));
        }
    }
    for (id, case) in &cases {
        let needed = locked(case) && case["required"].as_bool() == Some(true);
        if needed && !results.iter().any(|entry| text(entry, "id") == *id) {
            defects.push(defect("scenario-unevaluated", *id));
        }
    }
    if let Some(scenarios) = scenarios {
        for generated in items(evaluation, "generated") {
            let value = text(generated, "value");
            if !value.is_empty() && seen(scenarios, value) {
                defects.push(defect("generated-value-seen", value));
            }
        }
    }
    defects
}

/// From this contract, an evaluation that records a repair for the builder fails, so the run
/// returns to the build with it, and the result carries each follow-up the evaluation records.
pub(crate) const REPAIRS_ROUTE_FROM: u8 = 51;

/// From [`REPAIRS_ROUTE_FROM`], each repair the evaluation records for the builder fails it as
/// `repair-open`, so the run returns to the build with it. A repair that names no design principle
/// or value it breaks doesn't block. `builder` holds the builder's names, which [`buildable`]
/// compares with the repair's role. The runner returns an evaluation only for defects in its own
/// output and sends every other failure to the build, so failing a repair for any other role would
/// loop on a build that can't make it until its attempts run out. [`follow_ups`] holds the
/// published result to carrying each repair that passes.
pub(crate) fn repairs(evaluation: &Value, builder: &[String]) -> Vec<Defect> {
    items(evaluation, "repairs")
        .iter()
        .filter(|repair| blocks(repair, builder))
        .map(|repair| {
            defect(
                "repair-open",
                format!(
                    "{}: {} (breaks: {}; evidence: {})",
                    text(repair, "role"),
                    text(repair, "defect"),
                    text(repair, "principle"),
                    text(repair, "evidence")
                ),
            )
        })
        .collect()
}

/// Whether `repair` fails the evaluation: the builder can make it, and it names the design
/// principle or value the defect breaks.
fn blocks(repair: &Value, builder: &[String]) -> bool {
    buildable(repair, builder) && !text(repair, "principle").trim().is_empty()
}

/// Whether `repair`'s role is the builder: every word of it is one of the `builder` names or
/// `the`, whatever its case, as in `Rowan` and `the builder (Rowan)`. A role that only mentions the
/// builder, such as `scenario review after the builder`, is another role.
fn buildable(repair: &Value, builder: &[String]) -> bool {
    let role = text(repair, "role");
    let mut words = role
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|word| !word.is_empty() && !word.eq_ignore_ascii_case("the"))
        .peekable();
    words.peek().is_some()
        && words.all(|word| builder.iter().any(|name| word.eq_ignore_ascii_case(name)))
}

/// From [`REPAIRS_ROUTE_FROM`], the published result copies each follow-up the evaluation recorded
/// unchanged, its `item`, `reason`, and `source` alike, so the pull request carries what the build
/// can't do. It also carries each repair [`repairs`] passes, one for another role than the
/// builder's or one that names no principle, as a follow-up whose `item` is the repair's `defect`
/// and whose `source` is its `evidence`. Each published follow-up answers one of these alone, so two
/// repairs with the same defect need two follow-ups. A dropped or rewritten follow-up is named by
/// its `item`, and a dropped repair by its `defect`.
pub(crate) fn follow_ups(
    result: &Value,
    evaluation: Option<&Value>,
    builder: &[String],
) -> Vec<Defect> {
    let Some(evaluation) = evaluation else {
        return vec![defect("input-missing", "check-and-repair")];
    };
    let mut published: Vec<&Value> = items(result, "follow_ups").iter().collect();
    let mut take = |matches: &dyn Fn(&Value) -> bool| match published
        .iter()
        .position(|entry| matches(entry))
    {
        Some(index) => {
            published.swap_remove(index);
            true
        }
        None => false,
    };
    let mut defects = Vec::new();
    for entry in items(evaluation, "follow_ups") {
        if !take(&|published| published == entry) {
            defects.push(defect("follow-up-dropped", text(entry, "item")));
        }
    }
    let passed = items(evaluation, "repairs")
        .iter()
        .filter(|repair| !blocks(repair, builder));
    for repair in passed {
        let (item, source) = (text(repair, "defect"), text(repair, "evidence"));
        if !take(&|entry| text(entry, "item") == item && text(entry, "source") == source) {
            defects.push(defect("follow-up-dropped", item));
        }
    }
    defects
}

/// Whether a string or number field of `document` holds the generated `value`: the field equals
/// it, or holds it as a whole token, with no letter or digit on either side. So a value copied
/// into a message is seen, and `18` inside the identifier `0B18` isn't.
///
/// The rule misses a copy that touches a letter or digit: `18ms`, `vault7f3` after the percent
/// escape in `%3Dvault7f3`, or a value ending in punctuation that the text extends, such as
/// `https://x.test/` in `https://x.test/secrets`.
fn seen(document: &Value, value: &str) -> bool {
    let holds = |field: &str| {
        field.char_indices().any(|(start, _)| {
            field[start..].strip_prefix(value).is_some_and(|after| {
                !field[..start].ends_with(char::is_alphanumeric)
                    && !after.starts_with(char::is_alphanumeric)
            })
        })
    };
    match document {
        Value::String(field) => holds(field),
        Value::Number(field) => holds(&field.to_string()),
        Value::Array(entries) => entries.iter().any(|entry| seen(entry, value)),
        Value::Object(fields) => fields.values().any(|field| seen(field, value)),
        Value::Null | Value::Bool(_) => false,
    }
}

/// An image digest without its `sha256:` prefix.
fn digest(image: &str) -> &str {
    image.strip_prefix("sha256:").unwrap_or(image)
}

/// The acceptance report accepted the image the evaluation built, under a suite that requires
/// every locked required scenario and traces each one to that scenario as locked.
pub(crate) fn accept(
    report: &Value,
    evaluation: Option<&Value>,
    scenarios: Option<&Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let count = |key: &str| report[key].as_u64().unwrap_or_default();
    let clean = ["failed", "skipped", "errors", "missing"]
        .iter()
        .all(|key| count(key) == 0);
    if report["accepted"].as_bool() != Some(true) || count("passed") != count("required") || !clean
    {
        let reasons: Vec<&str> = items(report, "reasons")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        defects.push(defect(
            "not-accepted",
            format!(
                "{} of {} required scenarios passed; {}",
                count("passed"),
                count("required"),
                if reasons.is_empty() {
                    "no reason given".to_owned()
                } else {
                    reasons.join("; ")
                }
            ),
        ));
    }
    if let Some(evaluation) = evaluation {
        let built = text(&evaluation["package"], "image");
        let product = text(report, "product");
        if digest(built) != digest(product) {
            defects.push(defect(
                "image-mismatch",
                format!("acceptance ran {product}, but the evaluation built {built}"),
            ));
        }
    }
    let required: Vec<&str> = items(report, "scenarios")
        .iter()
        .filter(|entry| entry.get("excluded").is_none())
        .map(|entry| text(entry, "id"))
        .collect();
    for (id, entry) in by_id(scenarios) {
        if !locked(entry) || entry["required"].as_bool() != Some(true) {
            continue;
        }
        if !required.contains(&id) {
            defects.push(defect(
                "suite-incomplete",
                format!("{id}: the acceptance suite doesn't require this locked scenario"),
            ));
        }
        trace(report, id, &entry["case"], &mut defects);
    }
    defects
}

/// The report traces `id` to the locked scenario's source, client release, API version, and
/// expected result. A scenario that passed must be traced.
fn trace(report: &Value, id: &str, case: &Value, defects: &mut Vec<Defect>) {
    let Some(traced) = report["trace"].get(id) else {
        let passed = items(report, "scenarios")
            .iter()
            .any(|entry| text(entry, "id") == id && text(entry, "outcome") == "passed");
        if passed {
            defects.push(defect(
                "untraced",
                format!("{id}: the report passes this scenario but doesn't trace it"),
            ));
        }
        return;
    };
    for field in ["source", "client", "api_version", "expected_result"] {
        if traced[field] != case[field] {
            defects.push(defect(
                "trace-mismatch",
                format!("{id}: {field} differs from the locked scenario"),
            ));
        }
    }
}

/// The published counts and gap flag agree with the acceptance report.
fn publish_counts(result: &Value, acceptance: &Value, defects: &mut Vec<Defect>) {
    for key in ["passed", "required"] {
        if result[key] != acceptance[key] {
            defects.push(defect(
                "count-mismatch",
                format!(
                    "{key}: published {}, acceptance {}",
                    result[key], acceptance[key]
                ),
            ));
        }
    }
    if acceptance["accepted"].as_bool() != Some(true) && result["gap"].as_bool() != Some(true) {
        defects.push(defect(
            "gap-unflagged",
            "acceptance didn't accept, so gap must be true",
        ));
    }
}

/// Every scenario is reported or excluded, and the open Azure validations are listed exactly.
fn publish_coverage(
    result: &Value,
    cases: &BTreeMap<&str, &Value>,
    reported: &BTreeSet<&str>,
    defects: &mut Vec<Defect>,
) {
    let excluded: BTreeSet<&str> = items(result, "excluded")
        .iter()
        .map(|e| text(e, "id"))
        .collect();
    for id in cases
        .keys()
        .filter(|id| !reported.contains(*id) && !excluded.contains(*id))
    {
        defects.push(defect("scenario-unreported", *id));
    }
    let open: BTreeSet<&str> = cases
        .iter()
        .filter(|(_, case)| case["azure_validated"].as_bool() != Some(true))
        .map(|(id, _)| *id)
        .collect();
    let listed: BTreeSet<&str> = items(result, "azure_validated_open")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for (ids, correction) in [
        (open.difference(&listed), "missing from"),
        (listed.difference(&open), "remove from"),
    ] {
        let ids = ids.map(|id| format!("{id:?}")).collect::<Vec<_>>();
        if !ids.is_empty() {
            defects.push(defect(
                "azure-validation-unreported",
                format!("{correction} azure_validated_open: {}", ids.join(", ")),
            ));
        }
    }
}

/// The published result reports what acceptance and the scenarios show, and no more.
pub(crate) fn publish(
    result: &Value,
    scenarios: Option<&Value>,
    acceptance: Option<&Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    if let Some(acceptance) = acceptance {
        publish_counts(result, acceptance, &mut defects);
    }
    let accepted: BTreeMap<&str, &str> = acceptance
        .map(|acceptance| items(acceptance, "scenarios"))
        .unwrap_or_default()
        .iter()
        .map(|entry| (text(entry, "id"), text(entry, "outcome")))
        .collect();
    let cases = by_id(scenarios);
    let mut reported = BTreeSet::new();
    for outcome in items(result, "outcomes") {
        let id = text(outcome, "id");
        reported.insert(id);
        if let Some(found) = accepted.get(id)
            && text(outcome, "outcome") != *found
        {
            defects.push(defect(
                "outcome-mismatch",
                format!(
                    "{id}: published {}, acceptance {found}",
                    text(outcome, "outcome")
                ),
            ));
        }
        let validated = outcome["azure_validated"].as_bool() == Some(true);
        let level = text(outcome, "level");
        if level == "released-client passed" && text(outcome, "outcome") != "passed" {
            defects.push(defect(
                "unearned-level",
                format!("{id}: {level} needs a passed outcome"),
            ));
        }
        let Some(case) = cases.get(id) else {
            if scenarios.is_some() {
                defects.push(defect("unknown-scenario", id));
            }
            continue;
        };
        if outcome["required"] != case["required"] {
            defects.push(defect(
                "outcome-mismatch",
                format!("{id}: required differs from the scenario"),
            ));
        }
        let earned = case["azure_validated"].as_bool() == Some(true);
        if validated && !earned {
            defects.push(defect("azure-validation-promoted", id));
        } else if earned && !validated {
            defects.push(defect("azure-validation-misreported", id));
        }
        if level == "reference-compared" && !earned {
            defects.push(defect(
                "unearned-level",
                format!("{id}: {level} needs Azure validation"),
            ));
        }
    }
    if scenarios.is_some() {
        publish_coverage(result, &cases, &reported, &mut defects);
    }
    defects
}

/// Whether `id` is a full commit ID, so it reaches Git as a revision and never as an option.
pub(crate) fn commit_id(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(if stderr.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            stderr.to_owned()
        });
    }
    Ok(output.stdout)
}

/// From contract 10, `scenarios-unlisted` when the build's only defects come from an empty
/// `scenarios` list: its commit is the `HEAD` of the repository that holds `workflow` and its
/// package passed, so the work stands and only the list that describes it is missing. The check
/// then exits 3, and the runner asks the build once for the list instead of counting a failed
/// attempt. With `own_build`, the check built the package itself, and a failure is among `defects`,
/// so the build's record of the package doesn't count. When the check doesn't build the package,
/// the build's record says whether it passed.
pub(crate) fn unlisted(
    build: &Value,
    workflow: &Path,
    defects: &[Defect],
    own_build: bool,
) -> Option<Defect> {
    let empty = build["scenarios"].as_array().is_some_and(Vec::is_empty);
    let missing = defects.iter().any(|found| found.code == "scenario-missing");
    let only = defects.iter().all(|found| {
        found.code == "scenario-missing"
            || (found.code == "schema-invalid" && found.detail.starts_with("/scenarios: "))
    });
    let commit = text(build, "commit");
    if !(empty && missing && only)
        || (!own_build && text(&build["package"], "result") != "passed")
        || !commit_id(commit)
    {
        return None;
    }
    let root = &crate::workflow::root(workflow);
    let head = git(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).ok()?;
    (String::from_utf8_lossy(&head).trim() == commit).then(|| {
        defect(
            "scenarios-unlisted",
            format!(
                "the result lists no scenarios for commit {commit}, whose package passed; return \
                 the result for that commit with each scenario's status"
            ),
        )
    })
}

/// The files the build's commit changed since the commit it started from, in the repository
/// at `root`. Renames count as a removal and an addition, so both paths are checked.
pub(crate) fn changed(root: &Path, base: &str, commit: &str) -> Result<Vec<String>, String> {
    diffed(root, base, commit, &[])
}

/// The files of [`changed`] that `commit` adds or changes, without the ones it deletes.
pub(crate) fn kept(root: &Path, base: &str, commit: &str) -> Result<Vec<String>, String> {
    diffed(root, base, commit, &["--diff-filter=d"])
}

fn diffed(root: &Path, base: &str, commit: &str, filter: &[&str]) -> Result<Vec<String>, String> {
    let range = format!("{base}...{commit}");
    let mut args = vec![
        "-c",
        "core.quotepath=off",
        "diff",
        "--name-only",
        "--no-renames",
    ];
    args.extend_from_slice(filter);
    args.extend([range.as_str(), "--"]);
    let output = git(root, &args)?;
    Ok(String::from_utf8_lossy(&output)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Reads a file's text at `commit`. Only a successful tree lookup with no entry means the
/// path is absent; failure to read an existing blob is an error.
pub(crate) fn text_at(root: &Path, commit: &str, path: &str) -> Result<Option<String>, String> {
    let listing = git(
        root,
        &[
            "ls-tree",
            "--full-tree",
            "--object-only",
            commit,
            "--",
            path,
        ],
    )
    .map_err(|error| format!("{path} at {commit}: cannot look up the file: {error}"))?;
    if listing.is_empty() {
        return Ok(None);
    }
    let object = str::from_utf8(&listing)
        .map_err(|error| format!("{path} at {commit}: invalid Git tree listing: {error}"))?;
    let blob = git(root, &["cat-file", "blob", object.trim()])
        .map_err(|error| format!("{path} at {commit}: cannot read the file: {error}"))?;
    String::from_utf8(blob)
        .map(Some)
        .map_err(|error| format!("{path} at {commit}: invalid UTF-8: {error}"))
}

/// Reads a manifest from the starting commit.
pub(crate) fn manifest_at(
    root: &Path,
    base: &str,
    path: &str,
) -> Result<Option<toml::Table>, String> {
    text_at(root, base, path)?
        .map(|text| {
            text.parse()
                .map_err(|error| format!("{path} at {base}: invalid TOML: {error}"))
        })
        .transpose()
}

/// Whether the starting commit contains this package and the executable links it directly.
pub(crate) fn declared_crate(root: &Path, base: &str, directory: &str) -> Result<bool, String> {
    const EXECUTABLE: &str = "crates/azure-double/Cargo.toml";
    let manifest = manifest_at(root, base, &format!("crates/{directory}/Cargo.toml"))?;
    let Some(package) = manifest
        .as_ref()
        .and_then(|manifest| manifest.get("package"))
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str)
    else {
        return Ok(false);
    };
    let executable = manifest_at(root, base, EXECUTABLE)?;
    let Some(dependencies) = executable
        .as_ref()
        .and_then(|manifest| manifest.get("dependencies"))
        .and_then(toml::Value::as_table)
    else {
        return Ok(false);
    };
    let expected = format!("../{directory}");
    let mut declared = false;
    for (name, dependency) in dependencies {
        let actual = dependency
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(name);
        if actual != package
            || dependency.get("path").and_then(toml::Value::as_str) != Some(expected.as_str())
        {
            continue;
        }
        match dependency.get("optional") {
            None | Some(toml::Value::Boolean(false)) => declared = true,
            Some(toml::Value::Boolean(true)) => {}
            Some(_) => {
                return Err(format!(
                    "{EXECUTABLE} at {base}: dependency `{name}` has non-boolean `optional`"
                ));
            }
        }
    }
    Ok(declared)
}

/// A defect for each change to the registry or the operations snapshot beyond the service's
/// own `spec` pin and snapshot entry, for a changed entry of an unchanged pin, for an empty
/// `unpinned` list that the build adds to the pin or keeps with other specification files, and
/// for a wrong `complete_as_of`.
fn pin_changes(
    root: &Path,
    base: &str,
    commit: &str,
    short: &str,
    files: &[String],
) -> Vec<Defect> {
    let mut defects = Vec::new();
    for path in [pins::REGISTRY, pins::SNAPSHOT] {
        if !files.iter().any(|file| file == path) {
            continue;
        }
        let at_both = |path| {
            text_at(root, base, path).and_then(|before| Ok((before, text_at(root, commit, path)?)))
        };
        let detail = match at_both(path) {
            Err(error) => Some(error),
            Ok((before, after)) if path == pins::REGISTRY => match counts_at(root, base) {
                Err(error) => Some(error),
                Ok(page) => pins::registry_change(
                    short,
                    page.as_deref().unwrap_or_default(),
                    before.as_deref().unwrap_or_default(),
                    after.as_deref().unwrap_or_default(),
                ),
            },
            Ok((before, after)) => match at_both(pins::REGISTRY) {
                Err(error) => Some(error),
                Ok((registry_before, registry_after)) => pins::snapshot_change(
                    short,
                    registry_before.as_deref().unwrap_or_default(),
                    registry_after.as_deref().unwrap_or_default(),
                    before.as_deref(),
                    after.as_deref(),
                ),
            },
        };
        defects.extend(detail.map(|detail| defect("pin-not-owned", detail)));
    }
    defects
}

/// The page at `commit` that holds the coverage table: [`COUNTS`], or the services page before the
/// table moved to it.
fn counts_at(root: &Path, commit: &str) -> Result<Option<String>, String> {
    let page = text_at(root, commit, COUNTS)?;
    if page
        .as_deref()
        .is_some_and(|page| page.contains(azure_double_service_registry::coverage::START))
    {
        return Ok(page);
    }
    text_at(root, commit, SERVICES)
}

/// The step contract from which a build removes its own service from the services page's table of
/// services that aren't emulated.
pub(crate) const NOT_EMULATED: u8 = 54;

/// A defect when the build changes the coverage page, [`COUNTS`], outside the coverage table,
/// which the check reads by its markers, or changes the services page other than, from contract
/// [`NOT_EMULATED`], to remove its own service from the table of services that aren't emulated.
/// Every service shares both pages. `cargo xtask coverage` writes only the coverage table, and its
/// check fails while a registered service is listed as not emulated. A services page that still
/// holds the coverage table, from before the table moved, may change inside the table too.
pub(crate) fn services_page(
    build: &Value,
    scenarios: Option<&Value>,
    registry: &Registry,
    root: &Path,
    contract: u8,
) -> Vec<Defect> {
    let base = text(build, "base");
    let commit = text(build, "commit");
    // `owned` reports a missing commit and a comparison that fails.
    if !commit_id(base) || !commit_id(commit) {
        return Vec::new();
    }
    let Ok(files) = changed(root, base, commit) else {
        return Vec::new();
    };
    let mut defects = Vec::new();
    if files.iter().any(|file| file == COUNTS) {
        let texts = text_at(root, base, COUNTS)
            .and_then(|before| Ok((before, text_at(root, commit, COUNTS)?)));
        let detail = match texts {
            Err(error) => Some(error),
            Ok((before, after)) => {
                let around = before.as_deref().and_then(crate::docs::around_counts);
                match (
                    around,
                    after.as_deref().and_then(crate::docs::around_counts),
                ) {
                    (_, None) => Some(format!(
                        "{COUNTS} doesn't hold one coverage table between its markers"
                    )),
                    (Some(before), Some(after)) if before == after => None,
                    // A base without the page gets the table from the services page.
                    (None, Some(_)) if before.is_none() => None,
                    _ => Some(format!(
                        "{COUNTS}: the build changes more than the coverage table"
                    )),
                }
            }
        };
        defects.extend(detail.map(|detail| defect("table-not-owned", detail)));
    }
    if !files.iter().any(|file| file == SERVICES) {
        return defects;
    }
    // `owned` reports missing scenarios and an unregistered service.
    let removes = contract >= NOT_EMULATED;
    let own = scenarios
        .filter(|_| removes)
        .and_then(|scenarios| registry.serving(text(scenarios, "service")))
        .and_then(|short| registry.name(short));
    let texts = text_at(root, base, SERVICES)
        .and_then(|before| Ok((before, text_at(root, commit, SERVICES)?)));
    let detail = match texts {
        Err(error) => error,
        Ok((before, after)) => {
            // The page around its coverage table, or the whole page once the table has moved.
            let around = |page: &Option<String>| {
                page.as_deref().map(|page| {
                    crate::docs::around_counts(page).map_or_else(
                        || (page.to_owned(), String::new()),
                        |(before, after)| (before.to_owned(), after.to_owned()),
                    )
                })
            };
            let held = before
                .as_deref()
                .is_some_and(|page| crate::docs::around_counts(page).is_some());
            match (around(&before), around(&after)) {
                (Some(before), Some(after))
                    if before == after
                        || own.is_some_and(|own| emulates(&before, own) == after) =>
                {
                    return defects;
                }
                (_, None) => format!("{SERVICES} is missing after the build"),
                _ if removes && held => format!(
                    "{SERVICES}: the build changes more than the coverage table and its own service's entry under Not Emulated"
                ),
                _ if held => format!("{SERVICES}: the build changes more than the coverage table"),
                _ if removes => format!(
                    "{SERVICES}: the build changes more than its own service's entry under Not Emulated"
                ),
                _ => format!("{SERVICES}: the build changes the page"),
            }
        }
    };
    defects.push(defect("table-not-owned", detail));
    defects
}

/// The services page around its coverage table once `service` isn't listed as not emulated.
fn emulates((before, after): &(String, String), service: &str) -> (String, String) {
    (without(before, service), without(after, service))
}

/// The build changes only the files of the service the scenarios describe, its registered
/// and declared crate, the `shared` files every service build may change, the crate table of the
/// architecture page, its own suites' entries in the lists of suites, and its own entry and
/// record in the portal's service catalog. With `package`, the target base's commit, the check
/// also builds the package and runs its tests at the build commit, in `place`, and with `clients`
/// it compiles the service's client test programs there.
#[expect(
    clippy::too_many_arguments,
    reason = "each is an input of its own rule"
)]
pub(crate) fn owned(
    build: &Value,
    scenarios: Option<&Value>,
    registry: &Registry,
    root: &Path,
    shared: &[String],
    place: Option<Place>,
    package: Option<&str>,
    clients: bool,
) -> Vec<Defect> {
    let base = text(build, "base");
    let commit = text(build, "commit");
    // The schema reports a missing or malformed commit ID; Git is never given one.
    if !commit_id(base) || !commit_id(commit) {
        return Vec::new();
    }
    let Some(scenarios) = scenarios else {
        return vec![defect(
            "service-unknown",
            "pass the write-and-validate-scenarios output as an input",
        )];
    };
    let service = text(scenarios, "service");
    let Some(short) = registry.serving(service) else {
        return vec![defect("service-unregistered", service)];
    };
    let occupied = registry.paths(short);
    let files = match changed(root, base, commit)
        .and_then(|files| beside_crate_table(root, base, commit, files))
        .and_then(|files| beside_catalog(root, base, commit, files, short))
        .and_then(|files| {
            beside_suites(root, base, commit, files, |file| {
                occupied
                    .iter()
                    .any(|pattern| registry::matches(pattern, file))
            })
        }) {
        Ok(files) => files,
        Err(error) => return vec![defect("diff-failed", format!("{base}...{commit}: {error}"))],
    };
    let mut defects = pin_changes(root, base, commit, short, &files);
    let page = files.iter().any(|file| file == SERVICES || file == COUNTS);
    let provider = registry.provider_crate(short).and_then(|directory| {
        let pattern = format!("crates/{directory}/**");
        if !files.iter().any(|file| registry::matches(&pattern, file)) {
            return None;
        }
        match declared_crate(root, base, directory) {
            Ok(true) => Some(pattern),
            Ok(false) => None,
            Err(error) => {
                defects.push(defect("provider-manifest", error));
                // The manifest defect already explains why this crate cannot pass.
                Some(pattern)
            }
        }
    });
    defects.extend(
        files
            .into_iter()
            .filter(|file| {
                !matches!(file.as_str(), pins::REGISTRY | pins::SNAPSHOT)
                    && !occupied
                        .iter()
                        .chain(provider.iter())
                        .chain(shared)
                        .any(|pattern| registry::matches(pattern, file))
            })
            .map(|file| defect("path-not-owned", file)),
    );
    if let Some(place) = place {
        let waiting: Vec<(String, String)> = waiting_operations(build, scenarios)
            .iter()
            .map(|operation| (short.to_owned(), (*operation).to_owned()))
            .collect();
        defects.extend(tasks(
            root,
            commit,
            (short, page),
            &waiting,
            place,
            package,
            clients.then_some(occupied),
        ));
    }
    defects
}

/// The defects of the tasks the check runs at the build commit, in `place`: the findings of
/// `cargo xtask coverage --check` when the service has a `spec` pin there or the build changes the
/// services page or the coverage page, whose table counts every pinned service, as `page` says, and,
/// with `package`, whether the package builds and passes its tests. With `clients`, the service's
/// registered paths, also whether each client test program there compiles, unless the build image
/// can't be provisioned. The `waiting` operations need no covering test. The tasks run in the
/// working directory, or the build image's clone of its `HEAD`, so that directory must be at the
/// build commit.
fn tasks(
    root: &Path,
    commit: &str,
    (short, page): (&str, bool),
    waiting: &[(String, String)],
    place: Place,
    package: Option<&str>,
    clients: Option<&[String]>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let coverage = match text_at(root, commit, pins::REGISTRY) {
        Ok(registry) => {
            page || registry
                .as_deref()
                .is_some_and(|registry| pins::pinned(short, registry))
        }
        Err(error) => {
            defects.push(defect("operations-check", error));
            false
        }
    };
    let failed = |defects: &mut Vec<Defect>, error: &dyn Fn(&str) -> String| {
        for (code, runs, task) in [
            (
                "operations-check",
                coverage,
                "`cargo xtask coverage --check` can't check the build",
            ),
            (
                "package-failed",
                package.is_some(),
                "the check can't build the package",
            ),
        ] {
            if runs {
                defects.push(defect(code, error(task)));
            }
        }
    };
    if !coverage && package.is_none() {
        return defects;
    }
    match git(root, &["rev-parse", "HEAD"]) {
        Ok(head) if String::from_utf8_lossy(&head).trim() == commit => {
            let built = crate::operations::build(root, place, coverage, waiting, package);
            let unprovisioned = built
                .iter()
                .any(|found| found.code == crate::operations::UNPROVISIONED);
            defects.extend(built);
            // The engine the compilation needs is the one the build couldn't provision.
            if let Some(patterns) = clients.filter(|_| !unprovisioned) {
                defects.extend(crate::clients::build(root, commit, patterns));
            }
        }
        Ok(head) => failed(&mut defects, &|task| {
            format!(
                "the working directory is at {}, not at the build commit {commit}, so {task}",
                String::from_utf8_lossy(&head).trim()
            )
        }),
        Err(error) => failed(&mut defects, &|_| error.clone()),
    }
    defects
}
