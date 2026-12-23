//! Reads `cases.json` and the probe suites' output, compares them, and formats the result.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// The fixture identifiers that every probe container receives.
#[derive(Debug)]
pub(super) struct Fixtures {
    pub(super) tenant_id: String,
    pub(super) client_id: String,
    pub(super) subscription_id: String,
    pub(super) user_id: String,
    pub(super) named_host: String,
}

/// One probe that `cases.json` expects, with its client package, its outcome, and the text its
/// detail contains.
#[derive(Debug)]
struct Case {
    id: String,
    package: String,
    expect: String,
    detail: String,
}

/// The contents of `cases.json` that a run uses.
#[derive(Debug)]
pub(super) struct Cases {
    pub(super) fixtures: Fixtures,
    /// Each suite with the version that it must report for each package, in name order.
    versions: Vec<(String, Vec<(String, String)>)>,
    probes: Vec<Case>,
}

fn text(object: &Value, key: &str, context: &str) -> Result<String, String> {
    object[key]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{context} has no text field {key}"))
}

impl Cases {
    /// Reads the fixtures, the expected versions, and the cases from the text of `cases.json`.
    pub(super) fn parse(source: &str) -> Result<Self, String> {
        let root: Value =
            serde_json::from_str(source).map_err(|error| format!("cases.json: {error}"))?;
        let fixtures = &root["fixtures"];
        let field = |key| text(fixtures, key, "cases.json fixtures");
        let fixtures = Fixtures {
            tenant_id: field("tenant_id")?,
            client_id: field("client_id")?,
            subscription_id: field("subscription_id")?,
            user_id: field("user_id")?,
            named_host: field("named_host")?,
        };
        let mut versions = Vec::new();
        for (suite, packages) in root["versions"]
            .as_object()
            .ok_or("cases.json has no versions object")?
        {
            let context = format!("cases.json versions.{suite}");
            let packages = packages
                .as_object()
                .ok_or_else(|| format!("{context} is not an object"))?
                .keys()
                .map(|package| Ok((package.clone(), text(packages, package, &context)?)))
                .collect::<Result<_, String>>()?;
            versions.push((suite.clone(), packages));
        }
        let cases = root["cases"]
            .as_array()
            .ok_or("cases.json has no cases array")?
            .iter()
            .map(|case| {
                Ok(Case {
                    id: text(case, "id", "a case in cases.json")?,
                    package: text(case, "package", "a case in cases.json")?,
                    expect: text(case, "expect", "a case in cases.json")?,
                    detail: text(case, "detail", "a case in cases.json")?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            fixtures,
            versions,
            probes: cases,
        })
    }

    /// The version of `package` that `suite` must report.
    pub(super) fn version(&self, suite: &str, package: &str) -> Option<&str> {
        self.versions
            .iter()
            .find(|(name, _)| name == suite)?
            .1
            .iter()
            .find(|(name, _)| name == package)
            .map(|(_, version)| version.as_str())
    }

    /// The ID of each probe, in the order of `cases.json`.
    pub(super) fn ids(&self) -> impl Iterator<Item = &str> {
        self.probes.iter().map(|case| case.id.as_str())
    }

    /// The ID, client package, and expected outcome of the probe with the ID `id`.
    pub(super) fn probe(&self, id: &str) -> Option<(&str, &str, &str)> {
        self.probes.iter().find(|case| case.id == id).map(|case| {
            (
                case.id.as_str(),
                case.package.as_str(),
                case.expect.as_str(),
            )
        })
    }
}

/// One probe's outcome as a suite reported it.
#[derive(Debug)]
struct Record {
    id: String,
    outcome: String,
    detail: String,
}

/// What the suites reported: one record per probe ID and the package versions of each suite.
#[derive(Debug, Default)]
pub(super) struct Reports {
    /// The records in the order the suites reported them. A later record replaces an earlier
    /// one with the same ID.
    records: Vec<Record>,
    pub(super) versions: BTreeMap<String, Map<String, Value>>,
}

impl Reports {
    /// Adds the JSON lines in one suite's output. Lines that don't start with `{` are the
    /// suite's other output, which the run only logs.
    pub(super) fn add(&mut self, suite: &str, output: &str) -> Result<(), String> {
        for line in output.lines().filter(|line| line.starts_with('{')) {
            let malformed = |reason: String| {
                format!(
                    "The {suite} probes printed a line that is neither a probe result nor a version report ({reason}): {line}"
                )
            };
            let value: Value =
                serde_json::from_str(line).map_err(|error| malformed(error.to_string()))?;
            if let Some(versions) = value.get("versions") {
                let versions = versions
                    .as_object()
                    .ok_or_else(|| malformed("versions is not an object".to_owned()))?;
                self.versions.insert(suite.to_owned(), versions.clone());
                continue;
            }
            let field = |key| text(&value, key, "the line").map_err(malformed);
            let record = Record {
                id: field("id")?,
                outcome: field("outcome")?,
                detail: field("detail")?,
            };
            self.records.retain(|earlier| earlier.id != record.id);
            self.records.push(record);
        }
        Ok(())
    }

    fn record(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|record| record.id == id)
    }
}

/// One row of the result table: a case from `cases.json` and what the suites reported for it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Row {
    probe: String,
    expected: String,
    outcome: String,
    matched: bool,
    detail: String,
}

/// The comparison of the reports with `cases.json`.
#[derive(Debug)]
pub(super) struct Comparison {
    pub(super) rows: Vec<Row>,
    /// One line for each version, probe, or reported ID that differs from `cases.json`.
    pub(super) failures: Vec<String>,
}

/// A reported value as text: a string as it is, a missing value as empty text.
fn display(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

/// Compares the reports with `cases.json`. A run passes when the comparison has no failures.
///
/// Each suite must report each package at the expected version; .NET assemblies report
/// `<version>+<source commit>`, so the text from `+` on is ignored. Each case must be reported
/// with the expected outcome and a detail that contains the expected text, and no other probe
/// ID may be reported.
pub(super) fn compare(cases: &Cases, reports: &Reports) -> Comparison {
    let mut failures = Vec::new();
    for (suite, packages) in &cases.versions {
        for (package, want) in packages {
            let reported = display(
                reports
                    .versions
                    .get(suite)
                    .and_then(|versions| versions.get(package)),
            );
            if reported.split('+').next() != Some(want) {
                failures.push(format!(
                    "{suite} {package} version: expected {want}, reported {reported}"
                ));
            }
        }
    }
    let rows = cases
        .probes
        .iter()
        .map(|case| {
            let (outcome, detail) = reports.record(&case.id).map_or_else(
                || ("missing".to_owned(), String::new()),
                |record| (record.outcome.clone(), record.detail.clone()),
            );
            let matched = outcome == case.expect && detail.contains(&case.detail);
            if !matched {
                failures.push(format!(
                    "{}: expected {} with '{}', got {outcome} with '{detail}'",
                    case.id, case.expect, case.detail
                ));
            }
            Row {
                probe: case.id.clone(),
                expected: case.expect.clone(),
                outcome,
                matched,
                detail,
            }
        })
        .collect();
    for record in &reports.records {
        if !cases.probes.iter().any(|case| case.id == record.id) {
            failures.push(format!("{}: reported but not in cases.json", record.id));
        }
    }
    Comparison { rows, failures }
}

/// The contents of `results.json`: the port, the reported versions, and every row.
pub(super) fn results_json(port: u16, reports: &Reports, rows: &[Row]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "Probe": row.probe,
                "Expected": row.expected,
                "Outcome": row.outcome,
                "Match": row.matched,
                "Detail": row.detail,
            })
        })
        .collect();
    json!({ "port": port, "versions": reports.versions, "results": rows })
}

/// The result table, with a blank line before it and two after it. Each column is as wide as
/// its widest value, and the `Match` column is aligned to the right.
pub(super) fn table(rows: &[Row]) -> String {
    let width = |header: &str, value: fn(&Row) -> &str| {
        rows.iter()
            .map(|row| value(row).len())
            .chain([header.len()])
            .max()
            .unwrap_or_default()
    };
    let probe = width("Probe", |row| &row.probe);
    let expected = width("Expected", |row| &row.expected);
    let outcome = width("Outcome", |row| &row.outcome);
    let matched = |row: &Row| if row.matched { "True" } else { "False" };
    let matched_width = rows
        .iter()
        .map(|row| matched(row).len())
        .chain(["Match".len()])
        .max()
        .unwrap_or_default();
    let line = |cells: [&str; 4]| {
        format!(
            "{:probe$} {:expected$} {:outcome$} {:>matched_width$}\n",
            cells[0], cells[1], cells[2], cells[3]
        )
    };
    let mut table = String::from("\n");
    table.push_str(&line(["Probe", "Expected", "Outcome", "Match"]));
    table.push_str(&line([
        &"-".repeat("Probe".len()),
        &"-".repeat("Expected".len()),
        &"-".repeat("Outcome".len()),
        &"-".repeat("Match".len()),
    ]));
    for row in rows {
        table.push_str(&line([
            &row.probe,
            &row.expected,
            &row.outcome,
            matched(row),
        ]));
    }
    table.push_str("\n\n");
    table
}

/// One line per suite, in suite order, with each reported package and version in package order.
pub(super) fn version_lines(reports: &Reports) -> Vec<String> {
    reports
        .versions
        .iter()
        .map(|(suite, versions)| {
            let mut packages: Vec<_> = versions.iter().collect();
            packages.sort_by_key(|(package, _)| package.to_lowercase());
            let packages: Vec<String> = packages
                .into_iter()
                .map(|(package, version)| format!("{package} {}", display(Some(version))))
                .collect();
            format!("{suite}: {}", packages.join(", "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASES: &str = r#"{
        "fixtures": {
            "tenant_id": "tenant", "client_id": "client", "subscription_id": "subscription",
            "user_id": "user", "named_host": "double.test"
        },
        "versions": {
            "python": { "msal": "1.40.0" },
            "dotnet": { "Azure.Core": "1.64.0" }
        },
        "cases": [
            { "id": "python-msal.authority.loopback", "package": "msal", "expect": "refused", "detail": "https url" },
            { "id": "dotnet-core.loopback", "package": "Azure.Core", "expect": "accepted", "detail": "token received" }
        ]
    }"#;

    const PYTHON: &str = r#"Collecting nothing
{"versions": {"msal": "1.40.0"}}
{"id": "python-msal.authority.loopback", "outcome": "refused", "detail": "ValueError: should be an https url with hostname"}
"#;

    const DOTNET: &str = r#"{"versions":{"Azure.Core":"1.64.0+254a1b693af968afee40958e77d0762b44a1b13c"}}
{"id":"dotnet-core.loopback","outcome":"accepted","detail":"token received"}
"#;

    fn reports(python: &str, dotnet: &str) -> Result<Reports, String> {
        let mut reports = Reports::default();
        reports.add("python", python)?;
        reports.add("dotnet", dotnet)?;
        Ok(reports)
    }

    fn failures(python: &str, dotnet: &str) -> Vec<String> {
        let cases = Cases::parse(CASES).unwrap();
        compare(&cases, &reports(python, dotnet).unwrap()).failures
    }

    #[test]
    fn reports_that_match_every_case_and_version_pass() {
        let cases = Cases::parse(CASES).unwrap();
        let comparison = compare(&cases, &reports(PYTHON, DOTNET).unwrap());
        assert_eq!(comparison.failures, Vec::<String>::new());
        assert_eq!(comparison.rows.len(), 2);
        assert!(comparison.rows.iter().all(|row| row.matched));
    }

    #[test]
    fn a_case_that_no_suite_reports_is_missing() {
        let dotnet = DOTNET.replace("dotnet-core.loopback", "dotnet-core.named");
        let failures = failures(PYTHON, &dotnet);
        assert!(
            failures.contains(
                &"dotnet-core.loopback: expected accepted with 'token received', got missing with ''"
                    .to_owned()
            ),
            "{failures:?}"
        );
    }

    #[test]
    fn a_probe_that_cases_json_does_not_list_fails() {
        let dotnet = format!(
            "{DOTNET}{}\n",
            r#"{"id":"dotnet-extra.loopback","outcome":"accepted","detail":"token received"}"#
        );
        assert_eq!(
            failures(PYTHON, &dotnet),
            ["dotnet-extra.loopback: reported but not in cases.json"]
        );
    }

    #[test]
    fn a_different_outcome_fails() {
        let python = PYTHON.replace(r#""outcome": "refused""#, r#""outcome": "accepted""#);
        assert_eq!(
            failures(&python, DOTNET),
            [
                "python-msal.authority.loopback: expected refused with 'https url', got accepted with 'ValueError: should be an https url with hostname'"
            ]
        );
    }

    #[test]
    fn a_detail_without_the_expected_text_fails() {
        let python = PYTHON.replace("https url", "http url");
        assert_eq!(
            failures(&python, DOTNET),
            [
                "python-msal.authority.loopback: expected refused with 'https url', got refused with 'ValueError: should be an http url with hostname'"
            ]
        );
    }

    #[test]
    fn a_different_or_missing_version_fails_and_a_source_commit_is_ignored() {
        let python = PYTHON.replace("1.40.0", "1.39.0");
        let dotnet = DOTNET.replace(
            r#"{"versions":{"Azure.Core":"1.64.0+254a1b693af968afee40958e77d0762b44a1b13c"}}"#,
            "",
        );
        assert_eq!(
            failures(&python, &dotnet),
            [
                "dotnet Azure.Core version: expected 1.64.0, reported ",
                "python msal version: expected 1.40.0, reported 1.39.0"
            ]
        );
    }

    #[test]
    fn a_line_that_is_not_a_result_or_a_version_report_is_an_error() {
        for line in [
            "{not json",
            r#"{"id": "python-msal.authority.loopback", "outcome": "refused"}"#,
            r#"{"versions": "1.40.0"}"#,
        ] {
            let error = reports(&format!("{PYTHON}{line}\n"), DOTNET).unwrap_err();
            assert!(
                error.starts_with("The python probes printed a line"),
                "{error}"
            );
            assert!(error.ends_with(line), "{error}");
        }
    }

    #[test]
    fn the_table_sizes_each_column_to_its_widest_value() {
        let cases = Cases::parse(CASES).unwrap();
        let python = PYTHON.replace(r#""outcome": "refused""#, r#""outcome": "unauthenticated""#);
        let comparison = compare(&cases, &reports(&python, DOTNET).unwrap());
        assert_eq!(
            table(&comparison.rows),
            "
Probe                          Expected Outcome         Match
-----                          -------- -------         -----
python-msal.authority.loopback refused  unauthenticated False
dotnet-core.loopback           accepted accepted         True


"
        );
    }

    #[test]
    fn version_lines_list_suites_and_packages_in_order() {
        let mut reports = reports(PYTHON, DOTNET).unwrap();
        reports
            .add(
                "python",
                r#"{"versions": {"msal": "1.40.0", "azure-core": "1.41.0", "Zed": "1"}}"#,
            )
            .unwrap();
        assert_eq!(
            version_lines(&reports),
            [
                "dotnet: Azure.Core 1.64.0+254a1b693af968afee40958e77d0762b44a1b13c",
                "python: azure-core 1.41.0, msal 1.40.0, Zed 1",
            ]
        );
    }

    #[test]
    fn results_json_has_the_port_versions_and_rows() {
        let cases = Cases::parse(CASES).unwrap();
        let reports = reports(PYTHON, DOTNET).unwrap();
        let comparison = compare(&cases, &reports);
        let results = results_json(40000, &reports, &comparison.rows);
        assert_eq!(results["port"], 40000);
        assert_eq!(results["versions"]["python"]["msal"], "1.40.0");
        assert_eq!(results["results"][1]["Probe"], "dotnet-core.loopback");
        assert_eq!(results["results"][1]["Match"], true);
        assert_eq!(results["results"][1]["Detail"], "token received");
    }

    #[test]
    fn cases_json_needs_its_fixtures_versions_and_cases() {
        assert_eq!(
            Cases::parse(&CASES.replace("\"user_id\"", "\"user\"")).unwrap_err(),
            "cases.json fixtures has no text field user_id"
        );
        let cases = Cases::parse(CASES).unwrap();
        assert_eq!(cases.version("dotnet", "Azure.Core"), Some("1.64.0"));
        assert_eq!(cases.version("azure-cli", "azure-cli"), None);
    }
}
