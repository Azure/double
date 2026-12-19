//! Checks that the ruleset for `main` requires exactly the checks that the CI
//! workflow reports on a pull request.
//!
//! GitHub names each check after its job's `name`, with every matrix entry
//! filled in, so `runtime (${{ matrix.entry.name }})` reports one check for each
//! entry. A job that the ruleset doesn't require can fail while auto-merge
//! still merges the pull request, and a required name that no job reports
//! blocks every merge. `cargo xtask ci` runs these tests, so a change to either
//! file that lets them drift apart fails CI.

use serde_json::Value;
use yaml_rust2::{Yaml, YamlLoader};

const WORKFLOW: &str = ".github/workflows/ci.yml";
const RULESET: &str = ".github/rulesets/protect-main.json";
/// The GitHub app ID of GitHub Actions, which reports the workflow's checks.
const ACTIONS: u64 = 15368;

/// The name of the check that each run of each job in `workflow` reports.
fn workflow_checks(workflow: &str) -> Result<Vec<String>, String> {
    let docs = YamlLoader::load_from_str(workflow)
        .map_err(|error| format!("can't parse {WORKFLOW}: {error}"))?;
    let jobs = docs
        .first()
        .and_then(|doc| doc["jobs"].as_hash())
        .ok_or(format!("{WORKFLOW} has no jobs"))?;
    let mut checks = Vec::new();
    for (id, job) in jobs {
        let id = id
            .as_str()
            .ok_or(format!("{WORKFLOW} has a job ID that isn't text"))?;
        let name = job["name"].as_str().unwrap_or(id);
        if !name.contains("${{") {
            checks.push(name.to_owned());
            continue;
        }
        let matrix = job["strategy"]["matrix"].as_hash();
        let Some((key, entries)) = matrix
            .filter(|matrix| matrix.len() == 1)
            .and_then(|matrix| matrix.iter().next())
        else {
            return Err(format!(
                "job {id}: its name has an expression, so it needs a matrix with one key"
            ));
        };
        let (Some(key), Some(entries)) = (key.as_str(), entries.as_vec()) else {
            return Err(format!("job {id}: its matrix key must list its entries"));
        };
        for entry in entries {
            checks.push(expand(id, name, key, entry)?);
        }
    }
    Ok(checks)
}

/// `name` with each `${{ matrix.<key> }}` or `${{ matrix.<key>.<field> }}` replaced by its value in `entry`.
fn expand(id: &str, name: &str, key: &str, entry: &Yaml) -> Result<String, String> {
    let unsupported = |expression: &str| {
        format!(
            "job {id}: {name} has the expression {expression}, and only matrix.{key} or matrix.{key}.<field> is supported"
        )
    };
    let mut expanded = String::new();
    let mut rest = name;
    while let Some(start) = rest.find("${{") {
        expanded.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let end = after
            .find("}}")
            .ok_or(format!("job {id}: {name} has an unclosed expression"))?;
        let expression = after[..end].trim();
        let mut path = expression
            .strip_prefix("matrix.")
            .ok_or_else(|| unsupported(expression))?
            .split('.');
        if path.next() != Some(key) {
            return Err(unsupported(expression));
        }
        let value = match (path.next(), path.next()) {
            (None, None) => entry,
            (Some(field), None) => &entry[field],
            _ => return Err(unsupported(expression)),
        };
        match value {
            Yaml::String(text) | Yaml::Real(text) => expanded.push_str(text),
            Yaml::Integer(number) => expanded.push_str(&number.to_string()),
            Yaml::Boolean(flag) => expanded.push_str(&flag.to_string()),
            _ => return Err(format!("job {id}: an entry has no value for {expression}")),
        }
        rest = &after[end + 2..];
    }
    expanded.push_str(rest);
    Ok(expanded)
}

/// One finding for each check in `workflow` that `ruleset` doesn't require from GitHub Actions,
/// and for each check it requires from GitHub Actions that no job reports.
fn findings(workflow: &str, ruleset: &str) -> Result<Vec<String>, String> {
    let checks = workflow_checks(workflow)?;
    let ruleset: Value =
        serde_json::from_str(ruleset).map_err(|error| format!("can't parse {RULESET}: {error}"))?;
    let required: Vec<(&str, Option<u64>)> = ruleset["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|rule| rule["type"] == "required_status_checks")
        .flat_map(|rule| {
            rule["parameters"]["required_status_checks"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|check| {
            check["context"]
                .as_str()
                .map(|context| (context, check["integration_id"].as_u64()))
        })
        .collect();
    let mut findings: Vec<String> = checks
        .iter()
        .filter(|check| !required.contains(&(check.as_str(), Some(ACTIONS))))
        .map(|check| {
            format!(
                "{RULESET} doesn't require '{check}' from GitHub Actions, which {WORKFLOW} reports"
            )
        })
        .collect();
    findings.extend(
        required
            .iter()
            .filter(|(context, app)| {
                *app == Some(ACTIONS) && !checks.iter().any(|check| check == context)
            })
            .map(|(context, _)| {
                format!("{RULESET} requires '{context}', which no job in {WORKFLOW} reports")
            }),
    );
    Ok(findings)
}

mod tests {
    use super::{RULESET, WORKFLOW, findings, workflow_checks};

    const WORKFLOW_FIXTURE: &str = "\
on: pull_request
jobs:
  lint:
    runs-on: ubuntu-24.04
  runtime:
    name: runtime (${{ matrix.entry.name }}, ${{ matrix.entry.jobs }})
    strategy:
      matrix:
        entry:
          - { name: cleanup scope, jobs: 4 }
          - { name: 'release artifacts, arm64', jobs: 2 }
";

    fn ruleset(contexts: &[&str]) -> String {
        let checks: Vec<String> = contexts
            .iter()
            .map(|context| format!(r#"{{ "context": "{context}", "integration_id": 15368 }}"#))
            .collect();
        format!(
            r#"{{ "rules": [{{ "type": "required_status_checks", "parameters": {{ "required_status_checks": [{{ "context": "license/cla" }}, {}] }} }}] }}"#,
            checks.join(", ")
        )
    }

    #[test]
    fn the_ruleset_requires_exactly_the_workflow_checks() {
        let root = crate::workspace_root();
        let read = |path: &str| std::fs::read_to_string(root.join(path)).expect("readable");

        assert_eq!(findings(&read(WORKFLOW), &read(RULESET)), Ok(Vec::new()));
    }

    #[test]
    fn each_matrix_entry_is_a_check() {
        assert_eq!(
            workflow_checks(WORKFLOW_FIXTURE),
            Ok(vec![
                "lint".to_owned(),
                "runtime (cleanup scope, 4)".to_owned(),
                "runtime (release artifacts, arm64, 2)".to_owned(),
            ])
        );
    }

    #[test]
    fn a_check_missing_from_either_file_is_reported() {
        let ruleset = ruleset(&[
            "lint",
            "runtime (cleanup scope, 4)",
            "runtime (removed job)",
        ]);

        assert_eq!(
            findings(WORKFLOW_FIXTURE, &ruleset),
            Ok(vec![
                format!(
                    "{RULESET} doesn't require 'runtime (release artifacts, arm64, 2)' from GitHub Actions, which {WORKFLOW} reports"
                ),
                format!(
                    "{RULESET} requires 'runtime (removed job)', which no job in {WORKFLOW} reports"
                ),
            ])
        );
    }

    #[test]
    fn a_name_expression_outside_the_matrix_is_refused() {
        let workflow = WORKFLOW_FIXTURE.replace("matrix.entry.jobs", "github.ref");

        let error = workflow_checks(&workflow).unwrap_err();

        assert!(error.contains("github.ref"), "{error}");
    }
}
