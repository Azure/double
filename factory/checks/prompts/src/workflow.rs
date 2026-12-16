//! The workflow file: the schema each step's output must match, and the design's conditions.
use std::{
    fs,
    path::{Path, PathBuf},
};
use yaml_rust2::YamlLoader;

/// The schema file the workflow names as `step`'s `output_schema`, resolved beside the workflow.
pub(crate) fn output_schema(workflow: &Path, step: &str) -> Result<PathBuf, String> {
    let text = fs::read_to_string(workflow)
        .map_err(|error| format!("cannot read {}: {error}", workflow.display()))?;
    let docs = YamlLoader::load_from_str(&text)
        .map_err(|error| format!("{} isn't YAML: {error}", workflow.display()))?;
    let steps = docs
        .first()
        .and_then(|doc| doc["steps"].as_vec())
        .ok_or_else(|| format!("{} has no steps", workflow.display()))?;
    let found = steps
        .iter()
        .find(|entry| entry["id"].as_str() == Some(step))
        .ok_or_else(|| format!("{} has no step `{step}`", workflow.display()))?;
    let schema = found["output_schema"]
        .as_str()
        .ok_or_else(|| format!("step `{step}` names no output_schema"))?;
    Ok(workflow.parent().unwrap_or(Path::new(".")).join(schema))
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
