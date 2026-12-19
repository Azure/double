//! Runs workflow fixture cases against the factory runner. The report names each transition,
//! each paid result the runner reused, and each case that does not behave as its file expects.
mod case;
mod play;
mod record;

use play::{Outcome, Setup};
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: workflows --workflow <file> --fixtures <dir> [--runner <file>]";

/// The check's report: every case's outcome and the counts.
#[derive(Debug, Serialize)]
struct Report {
    workflow: PathBuf,
    cases: Vec<Outcome>,
    passed: usize,
    failed: usize,
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(setup) = options(&args) else {
        return say(&mut io::stderr().lock(), USAGE, 2);
    };
    match check(setup) {
        Ok(report) => {
            let text = serde_json::to_string_pretty(&report).unwrap_or_default();
            let written = writeln!(io::stdout().lock(), "{text}").and_then(|()| {
                let mut stderr = io::stderr().lock();
                report
                    .cases
                    .iter()
                    .filter(|case| !case.passed)
                    .try_for_each(|case| {
                        let failures = case.failures.join("; ");
                        writeln!(stderr, "case `{}` failed: {failures}", case.case)
                    })
            });
            match written {
                Ok(()) => ExitCode::from(u8::from(report.failed != 0)),
                Err(_) => ExitCode::FAILURE,
            }
        }
        Err(error) => say(&mut io::stderr().lock(), &error, 1),
    }
}

/// Writes `line` and returns `code`, or 1 when the line can't be written.
fn say(out: &mut impl Write, line: &str, code: u8) -> ExitCode {
    match writeln!(out, "{line}") {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Reads the flags. Each takes one value and appears at most once; `--runner` defaults to the
/// runner beside this program.
fn options(args: &[String]) -> Option<Setup> {
    let mut flags: Vec<(&str, &str)> = Vec::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else { return None };
        if !["--workflow", "--fixtures", "--runner"].contains(&flag.as_str())
            || flags.iter().any(|(seen, _)| seen == flag)
        {
            return None;
        }
        flags.push((flag, value));
    }
    let value = |name: &str| {
        flags
            .iter()
            .find(|(flag, _)| *flag == name)
            .map(|(_, value)| PathBuf::from(value))
    };
    let runner = value("--runner").or_else(|| {
        let name = format!("runner{}", env::consts::EXE_SUFFIX);
        env::current_exe().ok().map(|exe| exe.with_file_name(name))
    })?;
    Some(Setup {
        runner: std::path::absolute(runner).ok()?,
        workflow: std::path::absolute(value("--workflow")?).ok()?,
        fixtures: std::path::absolute(value("--fixtures")?).ok()?,
    })
}

/// Plays every case file directly under the fixtures directory, in name order.
fn check(setup: Setup) -> Result<Report, String> {
    let fixtures = &setup.fixtures;
    let unreadable = |error: io::Error| format!("cannot read `{}`: {error}", fixtures.display());
    let mut files: Vec<PathBuf> = fs::read_dir(fixtures)
        .map_err(unreadable)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(unreadable)?;
    files.retain(|file| file.is_file() && file.extension().is_some_and(|ext| ext == "json"));
    files.sort();
    if files.is_empty() {
        return Err(format!("`{}` has no case files", fixtures.display()));
    }
    let cases: Vec<Outcome> = files.iter().map(|file| outcome(&setup, file)).collect();
    let failed = cases.iter().filter(|case| !case.passed).count();
    Ok(Report {
        workflow: setup.workflow,
        passed: cases.len() - failed,
        failed,
        cases,
    })
}

/// Reads and plays one case file. An unreadable file is a failed case.
fn outcome(setup: &Setup, file: &Path) -> Outcome {
    let name = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parsed = fs::read(file)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_slice(&text).map_err(|error| error.to_string()));
    match parsed {
        Ok(case) => play::play(setup, &name, &case),
        Err(error) => Outcome {
            case: name,
            description: String::new(),
            passed: false,
            transitions: Vec::new(),
            reused: Vec::new(),
            failures: vec![format!("cannot read the case file: {error}")],
        },
    }
}
