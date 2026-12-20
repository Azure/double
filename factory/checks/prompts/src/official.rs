//! The rules a schema can't state for the official-integration workflow's steps: each output
//! against the scope, the pinned package, and the decisions the person running the factory
//! recorded.
use crate::{
    Defect, defect, schema,
    scope::{items, text},
};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

/// The steps this module checks.
pub(crate) const STEPS: &[&str] = &["select-package", "expose-controls"];

/// The defects in `step`'s output. `input` finds a step input by name; a missing input skips
/// the rules that compare with it.
pub(crate) fn check<'v>(
    step: &str,
    output: &Value,
    workflow: &Path,
    contract: u8,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let none = Value::Null;
    let scope = input("select-scope").unwrap_or(&none);
    let package = input("select-package").unwrap_or(&none);
    Ok(match step {
        "select-package" => {
            let decisions = input("package-decisions").unwrap_or(&none);
            let mut defects = decisions_input("package-decisions", decisions, workflow, contract)?;
            defects.extend(select(output, scope, decisions));
            defects
        }
        "expose-controls" => expose(output, package),
        _ => Vec::new(),
    })
}

/// A decisions input against `schemas/decisions.schema.json` beside the workflow.
fn decisions_input(
    name: &str,
    decisions: &Value,
    workflow: &Path,
    contract: u8,
) -> Result<Vec<Defect>, String> {
    if decisions.is_null() {
        return Ok(Vec::new());
    }
    let schema = workflow
        .parent()
        .unwrap_or(Path::new("."))
        .join("schemas/decisions.schema.json");
    Ok(schema::validate(&schema, decisions, contract)?
        .into_iter()
        .map(|found| defect("input-invalid", format!("{name}: {}", found.detail)))
        .collect())
}

/// The items `decisions` settles with `kind`.
fn decided<'v>(decisions: &'v Value, kind: &str) -> BTreeSet<&'v str> {
    items(decisions, "decisions")
        .iter()
        .filter(|decision| text(decision, "decision") == kind)
        .map(|decision| text(decision, "item"))
        .collect()
}

/// The text at `key` in each entry of the array at `list`.
fn names<'v>(value: &'v Value, list: &str, key: &str) -> BTreeSet<&'v str> {
    items(value, list)
        .iter()
        .map(|entry| text(entry, key))
        .collect()
}

fn joined<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names
        .into_iter()
        .map(|name| format!("{name:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The gap flag and block agree with the items no decision settles yet: `gap` is true exactly
/// when one holds the run, and the block lists exactly those items. The block names `input`
/// when decisions in it can settle every item, and names no input when `input` is `None`.
fn held(output: &Value, holding: &BTreeSet<&str>, input: Option<&str>, defects: &mut Vec<Defect>) {
    match output["gap"].as_bool() {
        Some(false) if !holding.is_empty() => defects.push(defect(
            "gap-unreported",
            format!(
                "no decision settles {}, so gap must be true",
                joined(holding.iter().copied())
            ),
        )),
        Some(true) if holding.is_empty() => defects.push(defect(
            "gap-unfounded",
            "every item is supported or decided, so gap must be false",
        )),
        _ => {}
    }
    let Some(block) = output.get("block").filter(|_| !holding.is_empty()) else {
        return;
    };
    let listed: BTreeSet<&str> = items(block, "items")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if listed != *holding {
        defects.push(defect(
            "block-mismatch",
            format!("block.items must be {}", joined(holding.iter().copied())),
        ));
    }
    if block.get("input").and_then(Value::as_str) != input {
        defects.push(defect(
            "block-input",
            input.map_or_else(
                || "no decision settles every item, so block must name no input".to_owned(),
                |input| format!("block.input must be {input}"),
            ),
        ));
    }
}

/// The output pins the digest select-package pinned.
fn same_digest(output: &Value, package: &Value, defects: &mut Vec<Defect>) {
    let pinned = &package["package"]["digest"];
    if !package.is_null() && output["digest"] != *pinned {
        defects.push(defect(
            "digest-mismatch",
            format!("digest must be {pinned}"),
        ));
    }
}

/// select-package pins the scope's official implementation, accounts for every scope
/// operation, and holds the run for each item no decision settles.
fn select(output: &Value, scope: &Value, decisions: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    if !scope.is_null() {
        for key in ["name", "version"] {
            if output["package"][key] != scope["official"][key] {
                defects.push(defect(
                    "package-mismatch",
                    format!("package.{key} differs from the scope's official implementation"),
                ));
            }
        }
        let wanted = names(scope, "operations", "name");
        let mut listed = BTreeSet::new();
        for name in items(output, "operations").iter().map(|o| text(o, "name")) {
            if !wanted.contains(name) {
                defects.push(defect(
                    "operation-unaccounted",
                    format!("{name}: not a scope operation"),
                ));
            } else if !listed.insert(name) {
                defects.push(defect(
                    "operation-unaccounted",
                    format!("{name}: listed twice"),
                ));
            }
        }
        for name in wanted.difference(&listed) {
            defects.push(defect(
                "operation-unaccounted",
                format!("{name}: missing from operations"),
            ));
        }
    }
    let leave = decided(decisions, "leave-unsupported");
    let accepted = decided(decisions, "accept-terms");
    let mut holding = BTreeSet::new();
    let terms = text(&output["terms"], "name");
    if output["terms"]["requires_acceptance"] == true && !accepted.contains(terms) {
        holding.insert(terms);
    }
    for operation in items(output, "operations") {
        let name = text(operation, "name");
        if operation["supported"] == false && !leave.contains(name) {
            holding.insert(name);
        }
    }
    let offline = output["offline"]["runs"] == false;
    if offline {
        holding.insert("offline");
    }
    let input = (!offline).then_some("package-decisions");
    held(output, &holding, input, &mut defects);
    defects
}

/// expose-controls calls only documented controls, accounts for each one, and turns telemetry
/// off with the documented switch.
fn expose(output: &Value, package: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    let mut commands = BTreeSet::new();
    for name in items(output, "commands").iter().map(|c| text(c, "command")) {
        if !commands.insert(name) {
            defects.push(defect("command-duplicate", name));
        }
    }
    if package.is_null() {
        return defects;
    }
    same_digest(output, package, &mut defects);
    let documented = names(package, "controls", "control");
    let called = names(output, "commands", "control");
    let omitted = names(output, "omitted", "control");
    for control in called.union(&omitted).filter(|c| !documented.contains(*c)) {
        defects.push(defect("control-undocumented", *control));
    }
    for control in documented
        .iter()
        .filter(|c| !called.contains(*c) && !omitted.contains(*c))
    {
        defects.push(defect(
            "control-unaccounted",
            format!("{control}: neither called nor omitted"),
        ));
    }
    let switch = &package["telemetry"]["switch"];
    if output["telemetry_off"] != *switch {
        if switch.is_null() {
            defects.push(defect(
                "control-undocumented",
                "telemetry_off sets a switch select-package doesn't record",
            ));
        } else {
            defects.push(defect(
                "telemetry-on",
                format!("telemetry_off must set {switch}"),
            ));
        }
    }
    defects
}
