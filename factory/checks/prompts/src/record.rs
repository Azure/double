//! The accepted outputs of a run's earlier steps, read from the runner's run record. A run
//! pinned to the first workflow validates `run-acceptance` with its output alone, so the
//! check finds the build and the evaluation that run accepted where the runner keeps them:
//! `<state>/runs/<run>/record/<version>.json` cites each step's retained output relative to
//! `<state>`, and the output under validation sits inside `<state>/runs/<run>/`.
use crate::read_json;
use serde_json::Value;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// The state directory and the newest record of the run whose directory holds `output`.
fn newest(output: &Path) -> Option<(PathBuf, Value)> {
    let output = std::path::absolute(output).ok()?;
    let run = output.ancestors().find(|dir| {
        dir.parent().and_then(Path::file_name) == Some(OsStr::new("runs"))
            && dir.join("record").is_dir()
    })?;
    let state = run.parent()?.parent()?.to_path_buf();
    let version = fs::read_dir(run.join("record"))
        .ok()?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            name.to_str()?.strip_suffix(".json")?.parse::<u64>().ok()
        })
        .max()?;
    let record = read_json(&run.join("record").join(format!("{version}.json")))
        .ok()?
        .ok()?;
    Some((state, record))
}

/// The last accepted output of each of `steps` in the record of the run that retains
/// `output`. A step is left out when there is no record, the record holds no accepted output
/// for it, or that output can't be read as JSON.
pub(crate) fn accepted(output: &Path, steps: &[&str]) -> Vec<(String, Value)> {
    let Some((state, record)) = newest(output) else {
        return Vec::new();
    };
    let results = record["results"].as_array().map_or(&[][..], Vec::as_slice);
    steps
        .iter()
        .filter_map(|step| {
            let result = results
                .iter()
                .rev()
                .find(|result| result["step"] == *step && result["passed"] == true)?;
            let value = read_json(&state.join(result["output"].as_str()?))
                .ok()?
                .ok()?;
            Some(((*step).to_owned(), value))
        })
        .collect()
}
