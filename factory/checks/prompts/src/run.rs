//! The mode that runs the acceptance check on the package an evaluation built.
use crate::{read_json, scope::text};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Command, ExitCode, Stdio},
};

/// A command for `program` found on `PATH`. Setting `PATH` explicitly makes Windows search it
/// before the directory `prompts` runs from, so a stale build beside `prompts` isn't used.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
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
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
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
