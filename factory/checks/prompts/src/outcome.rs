//! The outcome select-scope records for a service with an official implementation: the one the
//! build request names, as `docs/design/official-emulators.md` describes, and the branch flags
//! that route the build by it. Under the `both` outcome the scenarios take over each required
//! scenario the official implementation didn't pass, and the published result reports the
//! official side's result beside the double's.
use crate::{
    Defect, defect,
    scope::{items, text},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The outcomes a request can name.
const OUTCOMES: [&str; 3] = ["official", "double", "both"];

/// What a build request's `Outcome:` lines say.
#[derive(Debug, PartialEq, Eq)]
enum Requested<'r> {
    /// The request has no `Outcome:` line.
    Absent,
    /// Every `Outcome:` line names this outcome.
    Named(&'r str),
    /// A line names a value that isn't an outcome, or two lines name different outcomes: what
    /// the lines name.
    Unclear(String),
}

/// The request's `Outcome:` lines. A value may be in backticks.
fn requested(request: &str) -> Requested<'_> {
    let mut named = None;
    for line in request.lines() {
        let Some(value) = line.trim().strip_prefix("Outcome:") else {
            continue;
        };
        let value = value_of(value);
        if !OUTCOMES.contains(&value) {
            return Requested::Unclear(format!("`{value}`, which isn't an outcome"));
        }
        if let Some(seen) = named
            && seen != value
        {
            return Requested::Unclear(format!("both `{seen}` and `{value}`"));
        }
        named = Some(value);
    }
    named.map_or(Requested::Absent, Requested::Named)
}

/// The value an `Outcome:` line names, given the rest of the line after `Outcome:`: all of it,
/// trimmed and out of backticks. A request names an outcome only when this is one.
fn value_of(rest: &str) -> &str {
    rest.trim().trim_matches('`')
}

/// Why the run holds at scope selection, and the outcomes a new request can name.
struct Hold {
    reason: String,
    usable: &'static [&'static str],
}

/// What the scope must record for `request`: the outcome, or the hold until a new request
/// names an outcome the service can take.
fn expected<'r>(scope: &Value, request: &'r str) -> Result<Option<&'r str>, Hold> {
    let asked = requested(request);
    let official = scope["official_implementation"] == true;
    let runtime = text(&scope["official"], "kind") == "local-runtime";
    match (official, runtime, asked) {
        (_, _, Requested::Unclear(named)) => hold(
            format!("the request's `Outcome:` lines name {named}"),
            usable(official, runtime),
        ),
        (false, _, Requested::Absent | Requested::Named("double")) => Ok(None),
        (false, _, Requested::Named(outcome)) => hold(
            format!(
                "the request names `{outcome}`, and the scope records no official implementation"
            ),
            &["double"],
        ),
        (true, true, Requested::Absent | Requested::Named("official")) => Ok(Some("official")),
        (true, true, Requested::Named(outcome)) => hold(
            format!(
                "the request names `{outcome}` for a local runtime, which the factory \
                 integrates and doesn't double"
            ),
            &["official"],
        ),
        (true, false, Requested::Named(outcome)) => Ok(Some(outcome)),
        (true, false, Requested::Absent) => hold(
            "the request names no outcome for a service with an official emulator".to_owned(),
            &OUTCOMES,
        ),
    }
}

/// The run holds for `reason` until a new request names one of `usable`.
fn hold<T>(reason: String, usable: &'static [&'static str]) -> Result<T, Hold> {
    Err(Hold { reason, usable })
}

/// The outcomes a request can name for a scope: `double` without an official implementation,
/// `official` for a local runtime, and any of the three for an official emulator.
fn usable(official: bool, runtime: bool) -> &'static [&'static str] {
    match (official, runtime) {
        (false, _) => &["double"],
        (true, true) => &["official"],
        (true, false) => &OUTCOMES,
    }
}

/// The scope records the outcome `request` names, sets each branch flag to agree with it, and
/// holds the run with a block that names the usable `Outcome:` lines when the request names no
/// outcome the service can take, or names one unclearly. A scope that names an implementation
/// in `official` sets `official_implementation`, even when the implementation serves only some
/// of the selected operations, so `both` can keep it and the double covers the rest. Without
/// the request, the run's workflow is one from before outcomes, which routes by
/// `official_implementation` alone, and the scope records only what that route takes.
pub(crate) fn check(scope: &Value, request: Option<&str>) -> Vec<Defect> {
    let mut defects = Vec::new();
    let recorded = scope["outcome"].as_str();
    let needed = scope["outcome_needed"] == true;
    for (flag, outcome) in [
        ("integrate_only", "official"),
        ("integrate_then_build", "both"),
    ] {
        let wanted = recorded == Some(outcome);
        if (scope[flag] == true) != wanted {
            defects.push(defect(
                "outcome-flag",
                format!(
                    "{flag} must be {wanted} when outcome is {}",
                    shown(recorded)
                ),
            ));
        }
    }
    let Some(request) = request else {
        defects.extend(pinned(scope));
        return defects;
    };
    let official = &scope["official"];
    if official.is_object() && scope["official_implementation"] != true {
        defects.push(defect(
            "official-dropped",
            "official names a Microsoft implementation of the service, so \
             official_implementation must be true, even when it serves only some of the selected \
             operations: keep each operation it doesn't serve in operations, which the double \
             covers under `both`",
        ));
        return defects;
    }
    if scope["official_implementation"] == true && text(official, "kind").is_empty() {
        defects.push(defect(
            "official-kind",
            "official.kind must say whether the official implementation is an `emulator` or a \
             `local-runtime`",
        ));
        return defects;
    }
    match expected(scope, request) {
        Err(hold) if !needed => defects.push(defect(
            "outcome-unheld",
            format!(
                "{}, so outcome_needed must be true, with a block that names the `service` \
                 input and clears with {}",
                hold.reason,
                lines(hold.usable)
            ),
        )),
        Err(hold) => {
            let named = cleared(text(&scope["block"], "clears"));
            if hold.usable.iter().any(|outcome| !named.contains(*outcome)) {
                defects.push(defect(
                    "outcome-unnamed",
                    format!(
                        "{}, so block.clears must name the line a new request needs: {}",
                        hold.reason,
                        lines(hold.usable)
                    ),
                ));
            }
            let unusable = |name: &&&str| !name.is_empty() && !hold.usable.contains(*name);
            for offered in named.iter().filter(unusable) {
                defects.push(defect(
                    "outcome-unusable",
                    format!(
                        "block.clears offers `Outcome: {offered}`, which this service can't \
                         take: {} clears the hold",
                        lines(hold.usable)
                    ),
                ));
            }
        }
        Ok(_) if needed => defects.push(defect(
            "outcome-unfounded",
            "the request names an outcome this service can take, so outcome_needed must be false",
        )),
        Ok(outcome) if outcome != recorded => defects.push(defect(
            "outcome-mismatch",
            format!("outcome must be {}", shown(outcome)),
        )),
        Ok(_) => {}
    }
    defects
}

/// The values `clears` writes on `Outcome:` lines, each read as the request reads the line a
/// person copies from it: everything after `Outcome:` to the end of its code span, when a
/// backtick opens one just before `Outcome:`, or else to the end of the line, so
/// `Outcome: double-only` names `double-only` and `Outcome: official/both` names
/// `official/both`, neither of them an outcome. A bare `Outcome:` names nothing.
fn cleared(clears: &str) -> BTreeSet<&str> {
    clears
        .match_indices("Outcome:")
        .filter_map(|(at, tag)| {
            let rest = &clears[at + tag.len()..];
            let line = rest.lines().next().unwrap_or_default();
            let copied = if clears[..at].ends_with('`') {
                line.split('`').next().unwrap_or_default()
            } else {
                line
            };
            Some(value_of(copied)).filter(|value| !value.is_empty())
        })
        .collect()
}

/// A workflow from before outcomes passes select-scope no request and sends a scope with an
/// official implementation to official integration and any other scope to the double, so the
/// scope can't take `double` or `both` for an official implementation, or hold the run.
fn pinned(scope: &Value) -> Option<Defect> {
    let official = scope["official_implementation"] == true;
    let recorded = scope["outcome"].as_str();
    let held = scope["outcome_needed"] == true;
    if !held && recorded.is_none_or(|outcome| official && outcome == "official") {
        return None;
    }
    let (route, record) = if official {
        ("official integration", "no outcome or `official`")
    } else {
        ("the double", "no outcome")
    };
    let asked = if held {
        "a hold".to_owned()
    } else {
        shown(recorded)
    };
    Some(defect(
        "outcome-pinned",
        format!(
            "this run's workflow passes select-scope no request and routes this scope to \
             {route}, so it can't take {asked}: record {record} with outcome_needed false, or \
             start a new run of factory/workflows/service-build.yaml"
        ),
    ))
}

/// Under the `both` outcome the double takes over what the official implementation misses, as
/// required scenarios that the double doesn't list as unsupported. A required scenario that
/// didn't pass keeps, unchanged, the case the official result carries for it, so the double runs
/// the same test: the same starting state, conditions, API version, action, expected result,
/// comparison rules, kind, source, and client. The scenarios check locks it only when its
/// expected result is settled, by the answer a passing reference run records, a recording, or the
/// contract.
/// When the official case's expected result is a question and an authorized reference run passed
/// the case and records its answer, that answer settles it: the only change, validated `azure`,
/// which the scenario rules compare with the answer the run records. Otherwise it stays unlocked
/// and still counts as taken over: unchanged while its authorized reference run is pending, which
/// holds the run, and `open`, with its question as the only change, when the reference run didn't
/// pass it or records no answer, when the run's answer contradicts the official case's, or when no
/// reference run covers it and the sources disagree.
/// The build implements only locked scenarios and reports each open one with its reason. A
/// selected operation the official result lists as unsupported is covered by such a scenario.
pub(crate) fn takeover(
    scenarios: &Value,
    scope: Option<&Value>,
    official: Option<&Value>,
) -> Vec<Defect> {
    let Some(official) = official else {
        if scope.is_some_and(|scope| scope["outcome"] == "both") {
            return vec![defect(
                "official-result-missing",
                "the `both` outcome integrates the official implementation first: pass its \
                 checked result as `--input integrate-before-double`",
            )];
        }
        return Vec::new();
    };
    let unsupported: BTreeSet<&str> = items(scenarios, "unsupported")
        .iter()
        .map(|entry| text(entry, "item"))
        .collect();
    let taken: Vec<&Value> = items(scenarios, "scenarios")
        .iter()
        .filter(|entry| entry["required"] == true)
        .filter(|entry| !unsupported.contains(text(&entry["case"], "id")))
        .collect();
    let cases: BTreeMap<&str, &Value> = items(official, "cases")
        .iter()
        .map(|case| (text(case, "id"), case))
        .collect();
    let mut defects = Vec::new();
    let missed = items(official, "outcomes")
        .iter()
        .filter(|outcome| outcome["required"] == true && outcome["outcome"] != "passed")
        .map(|outcome| text(outcome, "id"));
    for id in missed {
        let same = |entry: &&Value| {
            text(&entry["case"], "id") == id && cases.get(id).is_some_and(|case| kept(entry, case))
        };
        if !taken.iter().any(same) {
            defects.push(defect(
                "takeover-missing",
                format!(
                    "{id}: the official implementation didn't pass this required scenario, so \
                     the double takes it over as a required scenario whose case equals the \
                     official result's case in every field, including its starting state, \
                     conditions, API version, action, and expected result, which only an `open` \
                     validation replaces with its question, or an `azure` validation replaces \
                     with the answer the passing reference run records for the official case's \
                     question, and doesn't list it as unsupported"
                ),
            ));
        }
    }
    let selected: BTreeSet<&str> = scope
        .map(|scope| items(scope, "operations"))
        .unwrap_or_default()
        .iter()
        .map(|operation| text(operation, "name"))
        .collect();
    let unserved = items(official, "unsupported")
        .iter()
        .map(|entry| text(entry, "item"))
        .filter(|item| selected.contains(item));
    for item in unserved {
        let covered = taken.iter().any(|entry| {
            items(entry, "covers")
                .iter()
                .any(|covers| covers.as_str() == Some(item))
        });
        if !covered || unsupported.contains(item) {
            defects.push(defect(
                "takeover-missing",
                format!(
                    "{item}: the official implementation doesn't serve this selected operation, \
                     so a required scenario of the double covers it, and the double doesn't list \
                     it as unsupported"
                ),
            ));
        }
    }
    defects
}

/// Whether the double's scenario `entry` keeps the official result's `case`: unchanged, or
/// unchanged but for its expected result, which an `open` validation replaces with its question
/// and an `azure` validation replaces with the answer to the official case's question. Which
/// answer is the scenario rules' to judge: only the one the passing reference run records.
fn kept(entry: &Value, case: &Value) -> bool {
    let ours = &entry["case"];
    if ours == case {
        return true;
    }
    let mut asked = case.clone();
    asked["expected_result"] = ours["expected_result"].clone();
    if *ours != asked {
        return false;
    }
    match text(&entry["validation"], "kind") {
        "open" => ours["expected_result"].is_object(),
        "azure" => case["expected_result"].is_object() && ours["expected_result"].is_string(),
        _ => false,
    }
}

/// The published result reports the official side's checked result as `official`, unchanged,
/// beside the double's coverage, and has no `official` when the run integrated nothing.
pub(crate) fn published(result: &Value, official: Option<&Value>) -> Option<Defect> {
    match (official, result.get("official")) {
        (Some(official), reported) if reported != Some(official) => Some(defect(
            "official-unreported",
            "official must be integrate-before-double's checked result, unchanged",
        )),
        (None, Some(_)) => Some(defect(
            "official-unfounded",
            "the run integrated no official implementation, so the result has no official",
        )),
        _ => None,
    }
}

/// `Outcome:` lines as a defect names them.
fn lines(outcomes: &[&str]) -> String {
    let named: Vec<String> = outcomes
        .iter()
        .map(|outcome| format!("`Outcome: {outcome}`"))
        .collect();
    match named.as_slice() {
        [one] => one.clone(),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
        [] => String::new(),
    }
}

/// An outcome as a defect names it.
fn shown(outcome: Option<&str>) -> String {
    outcome.map_or_else(|| "absent".to_owned(), |outcome| format!("`{outcome}`"))
}
