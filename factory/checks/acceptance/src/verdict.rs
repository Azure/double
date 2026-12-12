//! Scoring runner results against the suite's required scenarios.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::suite::Suite;

/// One scenario result as a runner reports it.
#[derive(Deserialize, Serialize)]
pub struct Case {
    /// The scenario's identifier in the suite.
    pub id: String,
    /// `passed`, `failed`, `skipped`, or `error`.
    pub outcome: String,
    /// The runner's explanation, if any.
    #[serde(default)]
    pub detail: String,
    /// The behavior tests the runner ran for this scenario, as the build names them.
    #[serde(default)]
    pub tests: Vec<String>,
}

#[derive(Deserialize)]
struct Results {
    cases: Vec<Case>,
}

/// Reads a runner's results file.
pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    serde_json::from_str::<Results>(text)
        .map(|r| r.cases)
        .map_err(|e| format!("invalid results: {e}"))
}

/// Counts outcomes for each required scenario and adds a reason for each one that didn't pass.
pub fn score(suite: &Suite, cases: &[Case], reasons: &mut Vec<String>) -> Value {
    let mut counts = json!({"required": suite.required.len(), "passed": 0, "failed": 0,
        "skipped": 0, "errors": 0, "missing": 0, "excluded": suite.excluded.len()});
    let mut scenarios = Vec::new();
    for id in &suite.required {
        let found: Vec<&Case> = cases.iter().filter(|c| &c.id == id).collect();
        let (outcome, detail, tests) = match found[..] {
            [] => ("missing", String::new(), &[][..]),
            [case] => (case.outcome.as_str(), case.detail.clone(), &*case.tests),
            _ => ("error", format!("{} results", found.len()), &[][..]),
        };
        let (count, problem, detail) = match outcome {
            "passed" => ("passed", "", detail),
            "failed" => ("failed", "failed", detail),
            "skipped" => ("skipped", "was skipped", detail),
            "missing" => ("missing", "has no result", detail),
            "error" => ("errors", "had an error", detail),
            other => ("errors", "had an error", format!("unknown outcome {other}")),
        };
        counts[count] = json!(counts[count].as_u64().unwrap_or_default() + 1);
        match (problem, detail.as_str()) {
            ("", _) => (),
            (_, "") => reasons.push(format!("required scenario {id} {problem}")),
            _ => reasons.push(format!("required scenario {id} {problem}: {detail}")),
        }
        let mut entry = json!({"id": id, "outcome": outcome, "detail": detail});
        if !tests.is_empty() {
            entry["tests"] = json!(tests);
        }
        scenarios.push(entry);
    }
    for case in cases {
        if let Some(reason) = suite.excluded.get(&case.id) {
            scenarios.push(json!({"id": case.id, "outcome": case.outcome, "excluded": reason}));
        } else if !suite.required.contains(&case.id) {
            reasons.push(format!("result for undeclared scenario {}", case.id));
        }
    }
    counts["scenarios"] = json!(scenarios);
    counts
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{parse, score};
    use crate::suite;

    const SUITE: &str = r#"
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
"#;

    /// Scores a runner's results file against the sample suite.
    fn scored(results: &str) -> (serde_json::Value, Vec<String>) {
        let suite = suite::parse(SUITE).unwrap();
        let cases = parse(results).unwrap();
        let mut reasons = Vec::new();
        let counts = score(&suite, &cases, &mut reasons);
        (counts, reasons)
    }

    #[test]
    fn unknown_outcome_counts_as_an_error() {
        let (counts, reasons) = scored(
            r#"{"cases": [{"id": "first", "outcome": "passed"},
                {"id": "second", "outcome": "flaky"}]}"#,
        );
        assert_eq!(counts["passed"], 1);
        assert_eq!(counts["errors"], 1);
        assert_eq!(
            counts["scenarios"][1],
            json!({"id": "second", "outcome": "flaky", "detail": "unknown outcome flaky"})
        );
        assert_eq!(
            reasons,
            ["required scenario second had an error: unknown outcome flaky"]
        );
    }

    #[test]
    fn repeated_scenario_counts_as_an_error() {
        let (counts, reasons) = scored(
            r#"{"cases": [{"id": "first", "outcome": "passed"},
                {"id": "second", "outcome": "passed"}, {"id": "second", "outcome": "passed"}]}"#,
        );
        assert_eq!(counts["passed"], 1);
        assert_eq!(counts["errors"], 1);
        assert_eq!(
            counts["scenarios"][1],
            json!({"id": "second", "outcome": "error", "detail": "2 results"})
        );
        assert_eq!(
            reasons,
            ["required scenario second had an error: 2 results"]
        );
    }
}
