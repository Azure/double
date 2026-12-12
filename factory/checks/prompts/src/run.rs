//! Modes that run the programs around a step: the acceptance check and the runner's summary.
use crate::{Defect, defect, read_json, scope::text};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Command, ExitCode, Stdio},
};

/// A command for `program` found on `PATH`. Setting `PATH` explicitly makes Windows search it
/// before the directory `prompts` runs from, so a stale build beside `prompts` isn't used.
fn on_path(program: &str) -> Command {
    let mut command = Command::new(program);
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command.stdin(Stdio::null());
    command
}

/// Runs `acceptance` on the image and suite the evaluation recorded, with the control run,
/// prints its report, and returns its exit status, so a rejection reaches the runner as a
/// failed command.
pub(crate) fn acceptance(evaluation: &Path) -> Result<ExitCode, String> {
    let evaluation = read_json(evaluation)?
        .map_err(|error| format!("{} isn't JSON: {error}", evaluation.display()))?;
    let package = &evaluation["package"];
    let image = text(package, "image");
    if image.is_empty() {
        return Err("the evaluation records no package.image".to_owned());
    }
    let suite = text(package, "suite");
    if suite.is_empty() {
        return Err("the evaluation records no package.suite".to_owned());
    }
    let report =
        std::env::temp_dir().join(format!("factory-acceptance-{}.json", std::process::id()));
    let ran = on_path("acceptance")
        .args(["--image", image, "--suite", suite, "--report"])
        .arg(&report)
        .arg("--control")
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run `acceptance`: {error}"))?;
    let written = fs::read(&report).unwrap_or(ran.stdout);
    let _ = fs::remove_file(&report);
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&written)
        .map_err(|error| format!("cannot print the report: {error}"))?;
    Ok(match ran.status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(2),
    })
}

/// Line endings made uniform, so a draft saved on any system compares the same.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The draft has a `## Workflow run` section that carries the runner's summary of the run.
pub(crate) fn pull_request(draft: &Path, state: &str, run: &str) -> Result<Vec<Defect>, String> {
    let draft = fs::read_to_string(draft)
        .map_err(|error| format!("cannot read {}: {error}", draft.display()))?;
    let summarized = on_path("runner")
        .args(["summary", "--state", state, "--run", run])
        .output()
        .map_err(|error| format!("cannot run `runner summary`: {error}"))?;
    if !summarized.status.success() {
        return Err(format!(
            "`runner summary` failed: {}",
            String::from_utf8_lossy(&summarized.stderr).trim()
        ));
    }
    let summary = lines(&String::from_utf8_lossy(&summarized.stdout));
    let summary = summary.trim();
    let draft = lines(&draft);
    if !draft
        .lines()
        .any(|line| line.trim_end() == "## Workflow run")
    {
        return Ok(vec![defect(
            "workflow-run-missing",
            format!("the draft has no `## Workflow run` section with run `{run}`'s summary"),
        )]);
    }
    if !draft.contains(summary) {
        return Ok(vec![defect(
            "workflow-run-mismatch",
            format!(
                "the draft's `## Workflow run` section isn't `runner summary` for run `{run}`, unchanged"
            ),
        )]);
    }
    Ok(Vec::new())
}
