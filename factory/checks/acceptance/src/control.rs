//! The control session that shows the required scenarios test the product.
//!
//! The control product runs the tools program's `control` mode from the suite's `tools` image.
//! It accepts and closes every connection on the product's port, so each required scenario's
//! test must fail against it, and the runner must record that failure. A pass shows a test that
//! never reached the product. A skip, an error, or no result shows nothing about whether the
//! test needs the product, so none of them counts as the control's evidence.

use serde_json::{Value, json};

use crate::session::{self, Product, Session, TOOLS};
use crate::suite::Suite;
use factory_build_image::Cargo;

/// Runs the suite against the control product, records the outcomes, the control session's
/// environment, and its inventory under `report.control`, and adds a reason for each required
/// scenario without a recorded failure and each inventory finding.
pub fn control(
    suite: &Suite,
    timeout: &str,
    cargo: &Cargo,
    report: &mut Value,
    reasons: &mut Vec<String>,
) {
    let args = command(suite);
    let none = std::collections::BTreeMap::new();
    let product = Product {
        image: &suite.tools,
        args: &args,
        env: &none,
    };
    match session::run(&product, suite, timeout, cargo) {
        Ok(finished) => record(suite, &finished, report, reasons),
        Err(error) => reasons.push(format!("the control session didn't run: {error}")),
    }
}

/// Records a finished control session under `report.control` and adds its reasons: each
/// inventory finding, a failed cleanup, and each required scenario without a recorded failure.
fn record(suite: &Suite, finished: &Session, report: &mut Value, reasons: &mut Vec<String>) {
    let scenarios = conclude(suite, finished, reasons);
    report["control"] = json!({
        "run": finished.id,
        "scenarios": scenarios,
        "environment": finished.report["environment"],
        "inventory": finished.inventory,
    });
}

/// Each required scenario's outcome under the finished control session, with a reason for each
/// one without a recorded failure, each inventory finding, and a failed cleanup. A session that
/// stopped on an engine error keeps none of its runners' results, and one in which no runner gave
/// results shows nothing about the tests; for either, one reason stands for the per-scenario
/// reasons, which would only repeat it.
fn conclude(suite: &Suite, finished: &Session, reasons: &mut Vec<String>) -> Vec<Value> {
    // The control session starts the same supporting and client containers as the product
    // session, so the same mount, setting, and capability rule applies to it.
    reasons.extend(
        finished
            .policy
            .iter()
            .map(|finding| format!("the control session: {finding}")),
    );
    // A control that left its containers behind fails the check, whatever its scenarios show.
    if let Some(failure) = &finished.cleanup {
        reasons.push(format!("the control session's cleanup failed: {failure}"));
    }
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

    use super::{command, conclude, judge, record};
    use crate::session::{self, Session};
    use crate::suite::{self, Suite};
    use crate::verdict;

    fn sample() -> Suite {
        suite::parse(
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
        .unwrap()
    }

    /// A control session whose runner ran and whose required scenario has a recorded failure, as
    /// a control should, scored as `verdict::score` scores it, with the given inventory and its
    /// findings.
    fn finished(inventory: Value, policy: Vec<String>) -> Session {
        Session {
            id: "control-run".to_owned(),
            counts: json!({"scenarios": [{"id": "first", "outcome": "failed", "detail": "closed"}]}),
            reasons: vec!["required scenario first failed: closed".to_owned()],
            error: None,
            report: json!({"runners": {"runner": 0}, "environment": {"boundary": {"findings": []}}}),
            inventory,
            policy,
            cleanup: None,
        }
    }

    #[test]
    fn control_product_runs_the_tools_program_on_the_ready_port() {
        assert_eq!(
            command(&sample()),
            ["/usr/local/bin/acceptance-tools", "control", "8080"]
        );
    }

    #[test]
    fn a_failed_control_cleanup_rejects_the_check() {
        // The control's required scenario fails, as it should, but the harness couldn't remove
        // the session's containers, so the check is rejected.
        let mut report = json!({});
        let mut reasons = Vec::new();
        let mut left = finished(json!([]), Vec::new());
        left.cleanup = Some("cargo xtask run cleanup exited with 1".to_owned());
        record(&sample(), &left, &mut report, &mut reasons);
        assert_eq!(
            reasons,
            ["the control session's cleanup failed: cargo xtask run cleanup exited with 1"]
        );
        assert_eq!(report["control"]["run"], json!("control-run"));
    }

    #[test]
    fn a_passing_scenario_or_a_finding_under_control_rejects_the_check() {
        let mut report = json!({});
        let mut reasons = Vec::new();
        record(
            &sample(),
            &finished(json!([]), Vec::new()),
            &mut report,
            &mut reasons,
        );
        assert_eq!(
            reasons,
            Vec::<String>::new(),
            "a clean control adds nothing"
        );
        assert_eq!(
            report["control"],
            json!({
                "run": "control-run",
                "scenarios": [{"id": "first", "outcome": "failed", "detail": "closed"}],
                "environment": {"boundary": {"findings": []}},
                "inventory": [],
            })
        );
        // A required scenario that passes under control rejects the check.
        let mut passed = finished(json!([]), Vec::new());
        passed.counts = json!({"scenarios": [{"id": "first", "outcome": "passed", "detail": ""}]});
        record(&sample(), &passed, &mut report, &mut reasons);
        assert_eq!(
            report["control"]["scenarios"],
            json!([{"id": "first", "outcome": "passed", "detail": ""}])
        );
        assert_eq!(
            reasons,
            [
                "required scenario first passed against a control product that closes every \
              connection, so its test never reaches the product"
            ]
        );
        // A control container whose record shows an added capability: the inventory's own
        // entry and findings for that record reject the check and appear in the report.
        let record_json = json!({
            "Mounts": [],
            "Config": {"Env": ["PATH=/usr/bin"]},
            "HostConfig": {"CapAdd": ["CAP_NET_ADMIN"], "Privileged": false},
            "EffectiveCaps": ["CAP_CHOWN", "CAP_NET_ADMIN"],
        });
        let mut policy = Vec::new();
        let listed = session::entry("sample-1-runner", false, &[], &record_json, &mut policy);
        reasons.clear();
        record(
            &sample(),
            &finished(json!([listed]), policy),
            &mut report,
            &mut reasons,
        );
        assert_eq!(
            reasons,
            [
                "the control session: sample-1-runner adds capabilities [\"CAP_NET_ADMIN\"]",
                "the control session: sample-1-runner holds capabilities [\"CAP_NET_ADMIN\"]",
            ]
        );
        assert_eq!(
            report["control"]["inventory"],
            json!([{
                "container": "sample-1-runner",
                "image": null,
                "mounts": [],
                "environment": ["PATH"],
                "capabilities": ["CAP_NET_ADMIN"],
                "effective": ["CAP_CHOWN", "CAP_NET_ADMIN"],
                "privileged": false,
                "read_only": null,
                "no_new_privileges": null,
                "timeout": null,
            }])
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
            inventory: json!([]),
            policy: Vec::new(),
            cleanup: None,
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
