use crate::pack::{Pack, Scenario};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Serialize)]
pub(crate) struct Row<'a> {
    pub(crate) scenario: &'a str,
    pub(crate) level: &'static str,
    pub(crate) investigation: Option<&'a str>,
    azure_validated: bool,
    complete: bool,
    evidence: &'a Scenario,
}

fn plain_id(id: &str) -> bool {
    id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn check_artifacts(scenario: &Scenario) -> Result<(), &'static str> {
    let locations = [
        scenario
            .implementation
            .as_ref()
            .map(|run| (&run.artifact, None)),
        scenario
            .reference
            .as_ref()
            .map(|run| (&run.artifact, Some(run.run_id.as_str()))),
        scenario
            .comparison
            .as_ref()
            .map(|run| (&run.artifact, None)),
        scenario
            .released_client
            .as_ref()
            .map(|run| (&run.artifact, None)),
    ];
    for (artifact, expected_run) in locations.into_iter().flatten() {
        if same_document(artifact.as_str(), scenario.case.source_location()) {
            return Err("execution evidence cannot use the case source location");
        }
        let run = artifact_run(artifact.as_str())
            .ok_or("artifact must identify a normalized runs/<run-id>/<output> record")?;
        if expected_run.is_some_and(|expected| expected != run) {
            return Err("reference artifact must identify an output of its run_id");
        }
    }
    for (run, message) in [
        (
            &scenario.implementation,
            "implementation requires a passing result",
        ),
        (&scenario.comparison, "comparison requires a passing result"),
    ] {
        if run
            .as_ref()
            .is_some_and(|run| run.result.as_str() != "passed")
        {
            return Err(message);
        }
    }
    Ok(())
}

fn artifact_run(artifact: &str) -> Option<&str> {
    fn component(value: &str) -> bool {
        let bytes = value.as_bytes();
        bytes.first().is_some_and(u8::is_ascii_alphanumeric)
            && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    }
    let (run, output) = artifact.strip_prefix("runs/")?.split_once('/')?;
    (component(run) && output.split('/').all(component)).then_some(run)
}

// Compare the supplied locators without reading files or resolving symlinks.
fn same_document(left: &str, right: &str) -> bool {
    fn document(location: &str) -> &str {
        location.split_once('#').map_or(location, |(path, _)| path)
    }
    fn parts(path: &str) -> Vec<&str> {
        let mut parts = Vec::new();
        for part in path.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." if parts.last().is_some_and(|last| *last != "..") => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        parts
    }
    let (a, b) = (document(left), document(right));
    a == b
        || (!a.contains("://")
            && !b.contains("://")
            && a.starts_with(['/', '\\']) == b.starts_with(['/', '\\'])
            && parts(a) == parts(b))
}

fn row(scenario: &Scenario) -> Result<Row<'_>, &'static str> {
    let id = scenario.case.id.as_str();
    if !plain_id(id) {
        return Err("case.id must contain only ASCII letters, digits or hyphens");
    }
    check_artifacts(scenario)?;
    let question = scenario.case.investigation()?;
    if let Some((_, investigation)) = question {
        if !plain_id(investigation) {
            return Err("investigation must contain only ASCII letters, digits or hyphens");
        }
        if scenario.implementation.is_some()
            || scenario.reference.is_some()
            || scenario.comparison.is_some()
            || scenario.released_client.is_some()
        {
            return Err("unresolved expected result cannot qualify execution evidence");
        }
    }
    if let Some(run) = &scenario.reference
        && (run.result.as_str() != "passed" || run.case != scenario.case)
    {
        return Err(
            "reference must be a passed Azure run for the same case, versions and conditions",
        );
    }
    let implemented = scenario.implementation.is_some();
    let azure_validated = scenario.reference.is_some();
    let compared = scenario.comparison.is_some();
    if compared && !(implemented && azure_validated) {
        return Err("comparison requires implementation and an applicable reference");
    }
    let complete = scenario.released_client.is_some();
    if let Some(client) = &scenario.released_client
        && (client.result.as_str() != "passed"
            || !compared
            || !scenario
                .case
                .client
                .as_ref()
                .is_some_and(|target| client.matches(target)))
    {
        return Err(
            "released_client requires a passing result for the specified client release and a comparison",
        );
    }
    let level = if let Some((status, _)) = question {
        status
    } else if complete {
        "released-client passed"
    } else if compared {
        "reference-compared"
    } else if implemented {
        "implemented"
    } else {
        "inventoried"
    };
    Ok(Row {
        scenario: id,
        level,
        investigation: question.map(|(_, route)| route),
        azure_validated,
        complete,
        evidence: scenario,
    })
}

pub(crate) fn checked(pack: &Pack) -> Result<Vec<Row<'_>>, String> {
    let mut ids = BTreeSet::new();
    pack.scenarios
        .iter()
        .map(|scenario| {
            let row =
                row(scenario).map_err(|why| format!("{}: {why}", scenario.case.id.as_str()))?;
            if !ids.insert(row.scenario) {
                return Err(format!("duplicate case.id: {}", row.scenario));
            }
            Ok(row)
        })
        .collect()
}
