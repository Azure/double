//! The control session that shows the required scenarios test the product.
//!
//! The control product accepts and closes every connection on the product's port, so a required
//! scenario that passes against it never reached the product.

use serde_json::{Value, json};

use crate::session::{self, Product};
use crate::suite::Suite;

const CONTROL: &str = include_str!("control.py");

/// Runs the suite against the control product, records the outcomes under `report.control`,
/// and adds a reason for each required scenario that passed.
pub fn control(suite: &Suite, timeout: &str, report: &mut Value, reasons: &mut Vec<String>) {
    let args = [
        "python3".to_owned(),
        "-c".to_owned(),
        CONTROL.replace('\r', ""),
        suite.product.ready.to_string(),
    ];
    let none = std::collections::BTreeMap::new();
    let product = Product {
        image: &suite.tools,
        args: &args,
        env: &none,
    };
    let finished = match session::run(&product, suite, timeout) {
        Ok(finished) => finished,
        Err(error) => {
            reasons.push(format!("the control session didn't run: {error}"));
            return;
        }
    };
    // A control that never reached its runners shows nothing about them.
    if finished.error.is_some() || finished.report.get("runners").is_none() {
        reasons.push(format!(
            "the control session ran no client: {}",
            finished.reasons.join("; ")
        ));
    }
    let mut scenarios = Vec::new();
    for entry in finished.counts["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let id = entry["id"].as_str().unwrap_or_default();
        if !suite.required.iter().any(|r| r == id) {
            continue;
        }
        if entry["outcome"] == "passed" {
            reasons.push(format!(
                "required scenario {id} passed against a control product that closes every \
                 connection, so its test never reaches the product"
            ));
        }
        scenarios.push(json!({"id": id, "outcome": entry["outcome"]}));
    }
    report["control"] = json!({"run": finished.id, "scenarios": scenarios});
}
