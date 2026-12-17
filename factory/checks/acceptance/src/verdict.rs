//! Scoring runner results against the suite's required scenarios.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::suite::Suite;

/// One scenario result as a runner reports it.
#[derive(Deserialize)]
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
    /// The harness records this from the container it read, not the runner's file.
    #[serde(skip)]
    runner: Option<Runner>,
}

/// The runner that supplied a result, its resolved image ID, and its verified releases.
#[derive(Clone, Debug, Serialize)]
pub struct Runner {
    /// The client entry that supplied the result.
    pub name: String,
    /// The exact image ID the container ran.
    pub image: String,
    /// The installed releases verified in that image.
    pub versions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Results {
    cases: Vec<Case>,
}

/// Reads a runner's results file.
pub fn parse(text: &str, runner: Option<&Runner>) -> Result<Vec<Case>, String> {
    let mut results: Results =
        serde_json::from_str(text).map_err(|e| format!("invalid results: {e}"))?;
    for case in &mut results.cases {
        case.runner = runner.cloned();
    }
    Ok(results.cases)
}

/// Records provenance on a report entry when a runner supplied the result.
fn with_runner(mut entry: Value, runner: Option<&Runner>) -> Value {
    if let Some(runner) = runner {
        entry["runner"] = json!(runner);
    }
    entry
}

/// Counts outcomes for each required scenario and adds a reason for each one that didn't pass.
pub fn score(suite: &Suite, cases: &[Case], reasons: &mut Vec<String>) -> Value {
    let mut counts = json!({"required": suite.required.len(), "passed": 0, "failed": 0,
        "skipped": 0, "errors": 0, "missing": 0, "excluded": suite.excluded.len()});
    let mut scenarios = Vec::new();
    for id in &suite.required {
        let found: Vec<&Case> = cases.iter().filter(|c| &c.id == id).collect();
        let (outcome, detail, tests, runner) = match found[..] {
            [] => ("missing", String::new(), &[][..], None),
            [case] => (
                case.outcome.as_str(),
                case.detail.clone(),
                &*case.tests,
                case.runner.as_ref(),
            ),
            _ => ("error", format!("{} results", found.len()), &[][..], None),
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
        scenarios.push(with_runner(entry, runner));
    }
    for case in cases {
        if let Some(reason) = suite.excluded.get(&case.id) {
            let entry = json!({"id": case.id, "outcome": case.outcome, "excluded": reason});
            scenarios.push(with_runner(entry, case.runner.as_ref()));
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

    use super::{Runner, parse, score};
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
        let cases = parse(results, None).unwrap();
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

    #[test]
    fn named_results_use_only_the_harness_runner() {
        let suite = suite::parse(SUITE).unwrap();
        let runner = |name, digit: &str, package, version| Runner {
            name: String::from(name),
            image: format!("sha256:{}", digit.repeat(64)),
            versions: [(String::from(package), String::from(version))].into(),
        };
        let dotnet = runner("dotnet", "a", "Azure.Core", "1.64.0");
        let python = runner("python", "b", "azure-core", "1.41.0");
        let mut cases = parse(
            r#"{"cases":[{"id":"first","outcome":"passed","runner":{"name":"forged"}}]}"#,
            Some(&dotnet),
        )
        .unwrap();
        let second = r#"{"cases":[{"id":"second","outcome":"passed"}]}"#;
        let counts = score(&suite, &cases, &mut Vec::new());
        assert_eq!(counts["scenarios"][0]["runner"], json!(&dotnet));
        assert!(counts["scenarios"][1].get("runner").is_none());
        cases.extend(parse(second, Some(&python)).unwrap());
        let counts = score(&suite, &cases, &mut Vec::new());
        assert_eq!(counts["scenarios"][0]["runner"], json!(&dotnet));
        assert_eq!(counts["scenarios"][1]["runner"], json!(&python));
        cases.extend(parse(second, Some(&dotnet)).unwrap());
        let counts = score(&suite, &cases, &mut Vec::new());
        assert_eq!(counts["scenarios"][1]["outcome"], "error");
        assert!(counts["scenarios"][1].get("runner").is_none());
    }
}
