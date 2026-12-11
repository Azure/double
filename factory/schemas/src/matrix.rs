use crate::pack::{Pack, Scenario};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Serialize)]
pub(crate) struct Row<'a> {
    pub(crate) scenario: &'a str,
    pub(crate) level: &'static str,
    azure_validated: bool,
    complete: bool,
    evidence: &'a Scenario,
}

fn row(scenario: &Scenario) -> Result<Row<'_>, &'static str> {
    let id = &scenario.case.id.0;
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("case.id must contain only ASCII letters, digits or hyphens");
    }
    if let Some(run) = &scenario.reference
        && (run.result.0 != "passed" || run.case != scenario.case)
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
        && (client.result.0 != "passed"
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
    let level = if complete {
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
            let row = row(scenario).map_err(|why| format!("{}: {why}", scenario.case.id.0))?;
            if !ids.insert(row.scenario) {
                return Err(format!("duplicate case.id: {}", row.scenario));
            }
            Ok(row)
        })
        .collect()
}
