//! Drafts an issue for each flaky test the build's checks reported, for the
//! `draft-flaky-test-issues` step. The drafts go into the run's own records and nothing here files
//! one: after the run, the agent that runs the factory asks its person which to file.
use crate::{flaky, record};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

/// The step whose checks report flaky tests.
const BUILD: &str = "build-the-fake";

/// The step's output: one draft for each flaky test that a check of the run which retains `build`
/// reported. Test names come from code the build may have written, so a draft is a fixed text with
/// only an entry that [`flaky::reported`] accepts in it.
pub(crate) fn drafts(build: &Path) -> Result<Value, String> {
    let reports = record::reports(build, BUILD).ok_or_else(|| {
        format!(
            "no run record holds {}, so its flaky tests can't be read",
            build.display()
        )
    })?;
    let tests: BTreeSet<String> = reports
        .iter()
        .flat_map(|line| flaky::reported(line))
        .collect();
    let issues: Vec<Value> = tests
        .into_iter()
        .map(|test| {
            json!({
                "title": format!("Flaky test: {test}"),
                "body": format!(
                    "{test} failed in the package check of a factory run and passed when the same command ran again. The run hadn't added or changed the test when it failed, so the failure isn't the fault of the person who ran the factory.\n\nFind why it fails sometimes and fix the cause.\n\nThe factory drafted this issue, and a person chose to file it."
                ),
            })
        })
        .collect();
    Ok(json!({ "issues": issues }))
}
