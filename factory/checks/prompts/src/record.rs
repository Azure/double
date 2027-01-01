//! The accepted outputs of a run's preceding steps, read from the runner's run record. A run
//! under contract 1 validates `run-acceptance` with its output alone, so the check finds the
//! build and the evaluation that run accepted where the runner keeps them:
//! `<state>/runs/<run>/record/<version>.json` cites each step's retained output relative to
//! `<state>`, and the output under validation sits inside `<state>/runs/<run>/`.
use crate::read_json;
use serde_json::Value;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The attempt of a step that returned an output a run retains.
pub(crate) struct Attempt {
    /// The state directory.
    pub(crate) state: PathBuf,
    /// The run's folder, relative to the state directory and ending with `/`.
    pub(crate) run: String,
    /// When the attempt began: the runner writes the attempt's prompt then. `None` when the
    /// record cites no prompt for the attempt.
    pub(crate) began: Option<SystemTime>,
    /// Whether the record already accepts the output, so this check revalidates it. The runner
    /// records a live output only after its check.
    pub(crate) accepted: bool,
}

impl Attempt {
    /// Whether the attempt wrote `cited`, a file named relative to the state directory: `None`
    /// when it isn't a file under the run's folder, and `Some(false)` when it was last written
    /// before the attempt began.
    pub(crate) fn wrote(&self, cited: &str) -> Option<bool> {
        let inside = cited.starts_with(&self.run) && !cited.split('/').any(|part| part == "..");
        let file = fs::metadata(self.state.join(cited))
            .ok()
            .filter(|file| inside && file.is_file())?;
        let earlier = self
            .began
            .is_some_and(|began| file.modified().is_ok_and(|at| at < began));
        Some(!earlier)
    }
}

/// The attempt of `step` that returned `output`. `None` when no run retains `output`. A step a
/// call step runs is pending under its call step's name, as `<call>/<step>`.
pub(crate) fn attempt(output: &Path, step: &str) -> Option<Attempt> {
    let (state, run, record) = newest(output)?;
    let output = std::path::absolute(output).ok()?;
    // A result already recorded is checked against its own attempt, not a later pending one.
    let recorded = record["results"].as_array().and_then(|results| {
        results.iter().find(|result| {
            result["output"]
                .as_str()
                .is_some_and(|cited| state.join(cited) == output)
        })
    });
    let pending = record["pending"]["step"].as_str().unwrap_or_default();
    let called = pending
        .rsplit_once('/')
        .is_some_and(|(_, last)| last == step);
    let entry = recorded.or_else(|| (pending == step || called).then_some(&record["pending"]));
    let began = entry
        .and_then(|entry| entry["prompt"].as_str())
        .and_then(|prompt| fs::metadata(state.join(prompt)).ok()?.modified().ok());
    let accepted = recorded.is_some_and(|result| result["passed"] == true);
    Some(Attempt {
        state,
        run,
        began,
        accepted,
    })
}

/// The folder of the run that retains `output`: its ancestor `<state>/runs/<run>` that holds the
/// run's `record`. `None` when no run retains `output`.
pub(crate) fn folder(output: &Path) -> Option<PathBuf> {
    let output = std::path::absolute(output).ok()?;
    output
        .ancestors()
        .find(|dir| {
            dir.parent().and_then(Path::file_name) == Some(OsStr::new("runs"))
                && dir.join("record").is_dir()
        })
        .map(Path::to_path_buf)
}

/// The state directory, the run's folder relative to it, and the newest record of the run whose
/// directory holds `output`.
fn newest(output: &Path) -> Option<(PathBuf, String, Value)> {
    let run = folder(output)?;
    let run = run.as_path();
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
    let run = format!("runs/{}/", run.file_name()?.to_str()?);
    Some((state, run, record))
}

/// The last accepted output of each of `steps` in the record of the run that retains
/// `output`. A step is left out when there is no record, the record holds no accepted output
/// for it, or that output can't be read as JSON.
pub(crate) fn accepted(output: &Path, steps: &[&str]) -> Vec<(String, Value)> {
    let Some((state, _, record)) = newest(output) else {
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

/// The report lines of every attempt of `step` in the record of the run that retains `output`, in
/// the order the run made them, or `None` when no run retains `output`. A step that a call step
/// runs is recorded as `<call>/<step>`, and counts too.
pub(crate) fn reports(output: &Path, step: &str) -> Option<Vec<String>> {
    let (_, _, record) = newest(output)?;
    let results = record["results"].as_array()?;
    Some(
        results
            .iter()
            .filter(|result| {
                let path = result["step"].as_str().unwrap_or_default();
                path.rsplit('/').next() == Some(step)
            })
            .filter_map(|result| result["reports"].as_array())
            .flatten()
            .filter_map(|line| line.as_str().map(str::to_owned))
            .collect(),
    )
}
