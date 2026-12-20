//! The control session that shows the required scenarios test the product.
//!
//! The control product runs the tools program's `control` mode from the suite's `tools` image.
//! It accepts and closes every connection on the product's port, so each required scenario's
//! test must fail against it, and the runner must record that failure. A pass shows a test that
//! never reached the product. A skip, an error, or no result shows nothing about whether the
//! test needs the product, so none of them counts as the control's evidence.

use serde_json::{Value, json};

use crate::session::{self, Product, TOOLS};
use crate::suite::Suite;

/// Runs the suite against the control product, records the outcomes under `report.control`,
/// and adds a reason for each required scenario without a recorded failure.
pub fn control(suite: &Suite, timeout: &str, report: &mut Value, reasons: &mut Vec<String>) {
    let args = command(suite);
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
    let scenarios = conclude(suite, &finished, reasons);
    report["control"] = json!({"run": finished.id, "scenarios": scenarios});
}

/// Each required scenario's outcome under the finished control session, with a reason for each
/// one without a recorded failure. A session that stopped on an engine error keeps none of its
/// runners' results, and one in which no runner gave results shows nothing about the tests; for
/// either, one reason stands for the per-scenario reasons, which would only repeat it.
fn conclude(suite: &Suite, finished: &session::Session, reasons: &mut Vec<String>) -> Vec<Value> {
    let why = if finished.reasons.is_empty() {
        String::new()
    } else {
        format!(": {}", finished.reasons.join("; "))
    };
    let unrun = if finished.error.is_some() {
        Some(format!(
            "the control session stopped before its runners finished, so none of its results count{why}"
        ))
    } else if finished.report.get("runners").is_none() {
        Some(format!(
            "no runner gave results against the control product{why}"
        ))
    } else {
        None
    };
    let ran = unrun.is_none();
    reasons.extend(unrun);
    judge(suite, &finished.counts, ran.then_some(reasons))
}

/// Each required scenario's outcome and detail under control. When `reasons` is given, adds a
/// reason for each required scenario whose outcome isn't a recorded failure.
fn judge(suite: &Suite, counts: &Value, mut reasons: Option<&mut Vec<String>>) -> Vec<Value> {
    let entries = counts["scenarios"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut scenarios = Vec::new();
    for id in &suite.required {
        let entry = entries.iter().find(|entry| entry["id"] == id.as_str());
        let field = |name: &str| entry.and_then(|e| e[name].as_str()).unwrap_or_default();
        let outcome = entry.map_or("missing", |_| field("outcome"));
        let problem = match outcome {
            "failed" => None,
            "passed" => Some(format!(
                "required scenario {id} passed against a control product that closes every \
                 connection, so its test never reaches the product"
            )),
            other => {
                let what = match other {
                    "skipped" => "was skipped",
                    "missing" => "has no result",
                    _ => "had an error",
                };
                Some(format!(
                    "required scenario {id} {what} against a control product that closes every \
                     connection; only a recorded failure shows that its test needs the product"
                ))
            }
        };
        if let (Some(problem), Some(reasons)) = (problem, reasons.as_deref_mut()) {
            reasons.push(problem);
        }
        scenarios.push(json!({"id": id, "outcome": outcome, "detail": field("detail")}));
    }
    scenarios
}

/// The control product's command: the tools program's `control` mode on the product's port.
fn command(suite: &Suite) -> Vec<String> {
    vec![
        TOOLS.to_owned(),
        "control".to_owned(),
        suite.product.ready.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{command, conclude, judge};
    use crate::session::Session;
    use crate::{suite, verdict};

    #[test]
    fn control_product_runs_the_tools_program_on_the_ready_port() {
        let suite = suite::parse(
            r#"
name = "sample"
version = "1"
pack = "pack.json"
tools = "tools"
required = ["first"]

[product]
ready = 8080

[[client]]
name = "runner"
image = "runner"
results = "/tmp/results.json"
"#,
        )
        .unwrap();
        assert_eq!(
            command(&suite),
            ["/usr/local/bin/acceptance-tools", "control", "8080"]
        );
    }

    #[test]
    fn only_a_recorded_failure_counts_under_control() {
        let suite = suite::parse(
            r#"
name = "sample"
version = "1"
pack = "pack.json"
tools = "tools"
required = ["failed", "passed", "skipped", "broken", "missing"]

[product]
ready = 8080

[[client]]
name = "runner"
image = "runner"
results = "/tmp/results.json"
"#,
        )
        .unwrap();
        let cases = verdict::parse(
            r#"{"cases": [
                {"id": "failed", "outcome": "failed", "detail": "connection closed"},
                {"id": "passed", "outcome": "passed"},
                {"id": "skipped", "outcome": "skipped"},
                {"id": "broken", "outcome": "error", "detail": "no client"}]}"#,
            None,
        )
        .unwrap();
        let counts = verdict::score(&suite, &cases, &mut Vec::new());
        let mut reasons = Vec::new();
        let scenarios = judge(&suite, &counts, Some(&mut reasons));
        assert_eq!(
            reasons,
            [
                "required scenario passed passed against a control product that closes every \
                 connection, so its test never reaches the product",
                "required scenario skipped was skipped against a control product that closes \
                 every connection; only a recorded failure shows that its test needs the product",
                "required scenario broken had an error against a control product that closes \
                 every connection; only a recorded failure shows that its test needs the product",
                "required scenario missing has no result against a control product that closes \
                 every connection; only a recorded failure shows that its test needs the product",
            ]
        );
        assert_eq!(
            scenarios[0],
            json!({"id": "failed", "outcome": "failed", "detail": "connection closed"})
        );
        assert_eq!(
            scenarios[4],
            json!({"id": "missing", "outcome": "missing", "detail": ""})
        );
    }

    #[test]
    fn a_control_without_runner_results_is_rejected() {
        let suite = suite::parse(
            r#"
name = "sample"
version = "1"
pack = "pack.json"
tools = "tools"
required = ["first", "second"]

[product]
ready = 8080

[[client]]
name = "runner"
image = "runner"
results = "/tmp/results.json"
"#,
        )
        .unwrap();
        let empty = verdict::score(&suite, &[], &mut Vec::new());
        let finished = |error: Option<&str>, report: Value, reasons: &[&str]| Session {
            id: "run".to_owned(),
            counts: empty.clone(),
            reasons: reasons.iter().map(|&r| r.to_owned()).collect(),
            error: error.map(str::to_owned),
            report,
        };

        // No runner gave results; one reason stands for the scenarios that have none.
        let mut reasons = Vec::new();
        let scenarios = conclude(
            &suite,
            &finished(
                None,
                json!({}),
                &["runner gave no results (exit status 3): no file"],
            ),
            &mut reasons,
        );
        assert_eq!(
            reasons,
            [
                "no runner gave results against the control product: runner gave no results \
              (exit status 3): no file"
            ]
        );
        assert!(scenarios.iter().all(|s| s["outcome"] == "missing"));

        // The session stopped on an engine error after a runner gave results, so they don't count.
        let mut reasons = Vec::new();
        conclude(
            &suite,
            &finished(
                Some("podman wait failed"),
                json!({"runners": {"runner": 0}}),
                &["podman wait failed"],
            ),
            &mut reasons,
        );
        assert_eq!(
            reasons,
            [
                "the control session stopped before its runners finished, so none of its results \
              count: podman wait failed"
            ]
        );

        // With a runner's results read, each scenario without a recorded failure is named.
        let mut reasons = Vec::new();
        conclude(
            &suite,
            &finished(None, json!({"runners": {"runner": 0}}), &[]),
            &mut reasons,
        );
        assert_eq!(reasons.len(), 2, "{reasons:?}");
    }
}
