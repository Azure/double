//! Rules that hold an accepted acceptance report to the build's implemented claims.
//!
//! Implemented claims must be backed by a named behavior test through the released client. The
//! acceptance suite runs those tests against the built product, then against a control product
//! that answers nothing. A claim is proven only when its tests passed against the product and
//! have a recorded failure against the control: a pass, a skip, an error, or no result under
//! control shows nothing about whether the tests reach the product.
use crate::{
    Defect, defect,
    scope::{items, text},
};
use serde_json::Value;

/// The report's result entry for `id` in `list`.
fn result<'r>(list: &'r Value, id: &str) -> Option<&'r Value> {
    list.as_array()?
        .iter()
        .find(|entry| text(entry, "id") == id)
}

/// Each implemented scenario in the build names at least one test, ran those tests and passed,
/// and failed against the control.
fn claims(report: &Value, build: &Value, defects: &mut Vec<Defect>) {
    let control = &report["control"];
    if control.is_null() {
        defects.push(defect(
            "control-missing",
            "the report has no control run, so nothing shows the tests reached the product",
        ));
    }
    for entry in items(build, "scenarios") {
        if text(entry, "status") != "implemented" {
            continue;
        }
        let id = text(entry, "id");
        let ran = result(&report["scenarios"], id)
            .filter(|found| found.get("excluded").is_none() && text(found, "outcome") == "passed");
        let named: Vec<&Value> = items(entry, "tests").iter().collect();
        let backed = !named.is_empty()
            && ran.is_some_and(|found| {
                let tests = items(found, "tests");
                !tests.is_empty() && named.iter().all(|test| tests.contains(test))
            });
        if !backed {
            defects.push(defect(
                "implemented-untested",
                format!(
                    "{id}: acceptance shows no passed result that ran the build's tests for it"
                ),
            ));
        }
        match result(&control["scenarios"], id).map(|found| text(found, "outcome")) {
            Some("failed") => (),
            Some("passed") => defects.push(defect(
                "implemented-unreached",
                format!("{id}: its tests passed against the control product too"),
            )),
            Some(outcome) => defects.push(defect(
                "implemented-inconclusive",
                format!("{id}: {outcome} under the control product, not a recorded failure"),
            )),
            None if control.is_null() => (),
            None => defects.push(defect(
                "implemented-inconclusive",
                format!("{id}: no result under the control product"),
            )),
        }
    }
}

/// The accepted report proves the build's implemented claims.
pub(crate) fn check(report: &Value, build: Option<&Value>) -> Vec<Defect> {
    let mut defects = Vec::new();
    if let Some(build) = build {
        claims(report, build, &mut defects);
    }
    defects
}
