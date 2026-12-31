//! The workflow file: the schema each step's output must match, and the design's conditions.
use std::{
    fs,
    path::{Path, PathBuf},
};
use yaml_rust2::{Yaml, YamlLoader};

/// The schema file the workflow names as `step`'s `output_schema`, resolved beside the workflow.
pub(crate) fn output_schema(workflow: &Path, step: &str) -> Result<PathBuf, String> {
    let found = entry(workflow, step)?;
    let schema = found["output_schema"]
        .as_str()
        .ok_or_else(|| format!("step `{step}` names no output_schema"))?;
    Ok(workflow.parent().unwrap_or(Path::new(".")).join(schema))
}

/// The workflow's entry for `step`.
fn entry(workflow: &Path, step: &str) -> Result<Yaml, String> {
    let text = fs::read_to_string(workflow)
        .map_err(|error| format!("cannot read {}: {error}", workflow.display()))?;
    let docs = YamlLoader::load_from_str(&text)
        .map_err(|error| format!("{} isn't YAML: {error}", workflow.display()))?;
    let steps = docs
        .first()
        .and_then(|doc| doc["steps"].as_vec())
        .ok_or_else(|| format!("{} has no steps", workflow.display()))?;
    steps
        .iter()
        .find(|entry| entry["id"].as_str() == Some(step))
        .cloned()
        .ok_or_else(|| format!("{} has no step `{step}`", workflow.display()))
}

/// The step that `step`'s `failure` transition leads to and its agent, which the runner gives
/// the repair task of each failed check.
pub(crate) fn failure_target(workflow: &Path, step: &str) -> Result<(String, String), String> {
    let found = entry(workflow, step)?;
    let target = found["transitions"]["failure"]
        .as_str()
        .ok_or_else(|| format!("step `{step}` has no failure transition"))?;
    let agent = entry(workflow, target)?["agent"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("step `{target}` names no agent"))?;
    Ok((target.to_owned(), agent))
}

/// The steps `step` routes back to, each with the pointer in its output that asks it.
pub(crate) fn route_backs(workflow: &Path, step: &str) -> Result<Vec<(String, String)>, String> {
    let found = entry(workflow, step)?;
    let branches = found["transitions"]["branches"].as_vec().cloned();
    Ok(branches
        .unwrap_or_default()
        .iter()
        .filter(|branch| !branch["route_back"].is_badvalue())
        .filter_map(|branch| {
            Some((
                branch["to"].as_str()?.to_owned(),
                branch["when"].as_str()?.to_owned(),
            ))
        })
        .collect())
}

/// The repository root: the workflow sits in `factory/workflows`.
pub(crate) fn root(workflow: &Path) -> PathBuf {
    workflow.parent().unwrap_or(Path::new(".")).join("../..")
}

/// The anchors of the conditions in the ambient-conditions design's `## Conditions` table, such
/// as `time` and `identity-and-sign-in-conditions`.
pub(crate) fn ambient_conditions(workflow: &Path) -> Result<Vec<String>, String> {
    let doc = root(workflow).join("docs/design/ambient-conditions.md");
    let text = fs::read_to_string(&doc)
        .map_err(|error| format!("cannot read {}: {error}", doc.display()))?;
    let mut anchors = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("## ") {
            inside = line.trim() == "## Conditions";
            continue;
        }
        if !inside {
            continue;
        }
        let Some(cell) = line.strip_prefix("| [") else {
            continue;
        };
        let anchor = cell
            .split_once("](#")
            .and_then(|(_, rest)| rest.split_once(')'))
            .map(|(anchor, _)| anchor.to_owned());
        if let Some(anchor) = anchor {
            anchors.push(anchor);
        }
    }
    if anchors.is_empty() {
        return Err(format!("{} lists no conditions", doc.display()));
    }
    Ok(anchors)
}
