//! Scoring runner results against the suite's required scenarios.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use factory_exchanges::{RECORDING, RULES, Recording, Rules, Run};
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
    /// Each request the scenario's client sent and the response to it, as the runner saw them.
    #[serde(default)]
    exchanges: Vec<Value>,
    /// The values this scenario's exchanges hold that differ from the ones at the top of the
    /// runner's file, for a runner that starts the service again for each scenario.
    #[serde(default)]
    replacements: BTreeMap<String, String>,
    /// The values of the runner's run that this scenario's exchanges hold: the ones at the top of
    /// its file, then the scenario's own.
    #[serde(skip)]
    run: Run,
    /// The harness records this from the container it read, not the runner's file.
    #[serde(skip)]
    runner: Option<Runner>,
    /// Why a passed scenario's exchanges weren't compared with Azure's.
    #[serde(skip)]
    not_compared: Option<String>,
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
    #[serde(flatten)]
    run: Run,
    cases: Vec<Case>,
}

/// Reads a runner's results file.
pub fn parse(text: &str, runner: Option<&Runner>) -> Result<Vec<Case>, String> {
    let mut results: Results =
        serde_json::from_str(text).map_err(|e| format!("invalid results: {e}"))?;
    for case in &mut results.cases {
        case.runner = runner.cloned();
        case.run = results.run.clone();
        case.run.replacements.append(&mut case.replacements);
    }
    Ok(results.cases)
}

/// Azure's exchanges and the rules that make exchanges comparable, for a suite with a runner
/// that the suite compares.
pub struct Recorded {
    rules: Rules,
    recording: Recording,
}

/// Reads the recording and the rules beside the suite file in `directory`, when the suite compares
/// a runner's exchanges. Nothing when it compares none.
pub fn recorded(directory: &Path, suite: &Suite) -> Result<Option<Recorded>, String> {
    if !suite.client.iter().any(|client| client.exchanges) {
        return Ok(None);
    }
    let read = |name: &str| {
        let file = directory.join(name);
        fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))
    };
    Ok(Some(Recorded {
        rules: Rules::parse(&read(RULES)?)?,
        recording: Recording::parse(&read(RECORDING)?)?,
    }))
}

/// Fails each passed scenario whose exchanges differ from the ones Azure's recording holds for
/// it, for every runner that the suite compares. It prints each difference, and the scenario's
/// detail gives their number and the first. A scenario that the recording can't be compared
/// with stays passed, and carries the reason.
pub fn compare(recorded: &Recorded, suite: &Suite, cases: &mut [Case]) -> Result<(), String> {
    for client in suite.client.iter().filter(|client| client.exchanges) {
        compare_runner(&client.name, &recorded.rules, &recorded.recording, cases)?;
    }
    Ok(())
}

/// Fails each passed scenario of the runner `name` whose exchanges differ from the recorded ones.
fn compare_runner(
    name: &str,
    rules: &Rules,
    recording: &Recording,
    cases: &mut [Case],
) -> Result<(), String> {
    for case in cases.iter_mut() {
        let Some(runner) = case.runner.as_ref().filter(|r| r.name == name) else {
            continue;
        };
        if case.outcome != "passed" {
            continue;
        }
        let own = rules.case(&case.exchanges, &case.run)?;
        let differences = match recording.differences(rules, &case.id, &own, &runner.versions) {
            Ok(differences) => differences,
            Err(reason) => {
                let _ = writeln!(io::stderr(), "{}: not compared: {reason}", case.id);
                case.not_compared = Some(reason);
                continue;
            }
        };
        let Some(first) = differences.first() else {
            continue;
        };
        for difference in &differences {
            let _ = writeln!(io::stderr(), "{}: {difference}", case.id);
        }
        case.outcome = String::from("failed");
        case.detail = format!(
            "Differences from Azure's recorded exchanges: {}. The first: {first}",
            differences.len()
        );
    }
    Ok(())
}

/// Records provenance on a report entry when a runner supplied the result.
fn with_runner(mut entry: Value, runner: Option<&Runner>) -> Value {
    if let Some(runner) = runner {
        entry["runner"] = json!(runner);
    }
    entry
}

/// Counts outcomes for each required scenario and adds a reason for each one that didn't pass.
/// `not_compared` counts the required scenarios whose exchanges weren't compared.
pub fn score(suite: &Suite, cases: &[Case], reasons: &mut Vec<String>) -> Value {
    let mut counts = json!({"required": suite.required.len(), "passed": 0, "failed": 0,
        "skipped": 0, "errors": 0, "missing": 0, "excluded": suite.excluded.len(),
        "not_compared": 0});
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
        if let [case] = found[..]
            && let Some(reason) = &case.not_compared
        {
            entry["not_compared"] = json!(reason);
            counts["not_compared"] = json!(counts["not_compared"].as_u64().unwrap_or_default() + 1);
        }
        scenarios.push(with_runner(entry, runner));
    }
    for case in cases {
        if let Some(reason) = suite.excluded.get(&case.id) {
            let mut entry = json!({"id": case.id, "outcome": case.outcome, "excluded": reason});
            if let Some(reason) = &case.not_compared {
                entry["not_compared"] = json!(reason);
            }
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

    use factory_exchanges::{Recording, Rules};

    use std::path::Path;

    use super::{Runner, compare, compare_runner, parse, recorded, score};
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

    /// A passed scenario whose exchanges differ from Azure's recorded ones fails with the
    /// difference, for the runner that the suite gives a recording, and for no other runner.
    #[test]
    fn a_scenario_whose_exchanges_differ_from_the_recording_fails() {
        let rules =
            Rules::parse(r#"{"description": "", "redact": [], "connection": [], "patterns": []}"#)
                .unwrap();
        let exchange = |status: u16| {
            json!({
                "request": {"method": "GET", "target": "/name", "headers": {}, "body": ""},
                "response": {"status": status, "headers": {}, "body": ""},
            })
        };
        let recorded = json!({
            "suite": "sample", "region": "eastus", "versions": {}, "skipped": {},
            "cases": {"first": [exchange(200)], "second": [exchange(200)], "own": [exchange(200)]},
        });
        let recording = Recording::parse(&recorded.to_string()).unwrap();
        let runner = |name: &str| Runner {
            name: name.to_owned(),
            image: String::new(),
            versions: [].into(),
        };
        let raw = |status: u16| {
            json!({
                "request": {"method": "GET", "target": "/account", "headers": {}, "length": 0,
                    "body": ""},
                "response": {"status": status, "headers": {}, "length": 0, "body": ""},
            })
        };
        let mut started_again = raw(200);
        started_again["request"]["target"] = json!("/another");
        let results = json!({
            "replacements": {"name": "account"},
            "cases": [
                {"id": "first", "outcome": "passed", "exchanges": [raw(200)]},
                {"id": "second", "outcome": "passed", "exchanges": [raw(404)]},
                {"id": "own", "outcome": "passed", "exchanges": [started_again],
                    "replacements": {"name": "another"}},
            ],
        })
        .to_string();

        let mut cases = parse(&results, Some(&runner("runner"))).unwrap();
        compare_runner("runner", &rules, &recording, &mut cases).unwrap();
        assert_eq!(cases[0].outcome, "passed");
        assert_eq!(cases[1].outcome, "failed");
        assert_eq!(cases[2].outcome, "passed", "{}", cases[2].detail);
        assert_eq!(
            cases[1].detail,
            "Differences from Azure's recorded exchanges: 1. The first: exchange 1 (GET /name) \
             response.status: Azure \"200\", Azure Double \"404\""
        );

        let mut other = parse(&results, Some(&runner("other"))).unwrap();
        compare_runner("runner", &rules, &recording, &mut other).unwrap();
        assert_eq!(other[1].outcome, "passed");
    }

    /// A client release that the recording isn't of passes the suite, and the report says which
    /// scenarios weren't compared and why.
    #[test]
    fn a_client_release_without_a_recording_passes_and_is_reported_as_not_compared() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchanges");
        let suite = suite::parse(&format!("{SUITE}exchanges = true\n")).unwrap();
        let read = recorded(&fixtures, &suite).unwrap().unwrap();
        let runner = Runner {
            name: "runner".to_owned(),
            image: String::new(),
            versions: [("Client".to_owned(), "1.2.4".to_owned())].into(),
        };
        let results = r#"{"cases": [{"id": "first", "outcome": "passed"},
            {"id": "second", "outcome": "passed", "not_compared": "forged"}]}"#;
        let mut cases = parse(results, Some(&runner)).unwrap();
        compare(&read, &suite, &mut cases).unwrap();
        let mut reasons = Vec::new();
        let counts = score(&suite, &cases, &mut reasons);

        assert_eq!(reasons, [""; 0]);
        assert_eq!(counts["passed"], 2);
        assert_eq!(counts["not_compared"], 2);
        for scenario in [&counts["scenarios"][0], &counts["scenarios"][1]] {
            assert_eq!(scenario["outcome"], "passed");
            assert_eq!(
                scenario["not_compared"],
                "Azure's recording is of Client 1.2.3, and the client is 1.2.4. \
                 Record it again with --azure to compare."
            );
        }
    }

    /// A suite that compares a runner's exchanges needs the recording and the rules beside its
    /// file, and a suite that compares none reads neither.
    #[test]
    fn the_recording_and_the_rules_are_read_beside_the_suite_file() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let plain = suite::parse(SUITE).unwrap();
        assert!(recorded(&fixtures, &plain).unwrap().is_none());

        let compared = suite::parse(&format!("{SUITE}exchanges = true\n")).unwrap();
        let error = recorded(&fixtures, &compared).err().unwrap();
        assert!(error.contains("exchange-rules.json"), "{error}");

        let read = recorded(&fixtures.join("exchanges"), &compared)
            .unwrap()
            .unwrap();
        let results = r#"{"cases": [{"id": "first", "outcome": "passed"}]}"#;
        let runner = Runner {
            name: "runner".to_owned(),
            image: String::new(),
            versions: [("Client".to_owned(), "1.2.3".to_owned())].into(),
        };
        let mut cases = parse(results, Some(&runner)).unwrap();
        compare(&read, &compared, &mut cases).unwrap();
        assert_eq!(cases[0].outcome, "failed");
        assert_eq!(
            cases[0].detail,
            "Differences from Azure's recorded exchanges: 1. The first: Azure answered 1 request \
             (GET /name), and Azure Double 0 requests ()."
        );
    }
}
