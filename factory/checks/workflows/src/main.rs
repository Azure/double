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
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str =
    "usage: workflows --workflow <file> --fixtures <dir> [--runner <file>] [--with <path>]...";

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
    let setup = match options(&args, env::current_dir()) {
        Ok(setup) => setup,
        Err(refusal) => return say(&mut io::stderr().lock(), &refusal, 2),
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

/// Reads the flags, or returns the lines that say why they're wrong. Each flag takes one value.
/// `--with` may repeat and every other flag appears at most once; `--runner` defaults to the
/// runner beside this program. `base` is the current directory, which `--with` paths are
/// relative to.
fn options(args: &[String], base: io::Result<PathBuf>) -> Result<Setup, String> {
    let usage = || USAGE.to_owned();
    let mut flags: Vec<(&str, &str)> = Vec::new();
    let mut with = Vec::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else {
            return Err(usage());
        };
        if flag == "--with" {
            with.push(included(value)?);
            continue;
        }
        if !["--workflow", "--fixtures", "--runner"].contains(&flag.as_str())
            || flags.iter().any(|(seen, _)| seen == flag)
        {
            return Err(usage());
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
    });
    let absolute = |path: Option<PathBuf>| path.and_then(|path| std::path::absolute(path).ok());
    Ok(Setup {
        runner: absolute(runner).ok_or_else(usage)?,
        workflow: absolute(value("--workflow")).ok_or_else(usage)?,
        fixtures: absolute(value("--fixtures")).ok_or_else(usage)?,
        with,
        base: base.map_err(|error| format!("cannot read the current directory: {error}"))?,
    })
}

/// A `--with` path: relative, below the current directory, and copied to the same relative path
/// in each case's working directory. An empty or absolute path, or one with a `.` or `..` part,
/// is refused with the path, how to write it, and the usage line. The parts are read as
/// written, because `components` drops a `.` that isn't the first part.
fn included(value: &str) -> Result<(PathBuf, PathBuf), String> {
    let relative = PathBuf::from(value);
    let mut parts = relative.components().peekable();
    let dotted = value
        .split(std::path::is_separator)
        .any(|part| part == "." || part == "..");
    let below =
        !dotted && parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_)));
    match std::path::absolute(&relative) {
        Ok(source) if below => Ok((source, relative)),
        _ => Err(format!(
            "--with `{value}`: write the path relative to the current directory and below it, \
             without `.` or `..` parts\n{USAGE}"
        )),
    }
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
