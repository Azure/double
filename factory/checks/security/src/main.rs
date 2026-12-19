//! Runs authentication, authorization, and tenant-isolation cases against a built package. Each
//! case starts the package afresh, sends its requests in order, and compares each response with
//! the one the case expects. Each case names the source that establishes its expected responses,
//! and a case without one fails. The report names every case, its source, and each response that
//! differed.
mod case;
mod http;
mod package;

use case::{Case, Kind};
use factory_schemas::Source;
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

const USAGE: &str = "usage: security --artifact <package> --fixtures <dir> --report <file|->";

/// How long a package has to print its ready line.
const READY: Duration = Duration::from_secs(30);

/// How long connecting, sending, and each read of a response can take.
const REQUEST: Duration = Duration::from_secs(10);

/// The check's report: every case's outcome and the counts.
#[derive(Debug, Serialize)]
struct Report {
    artifact: PathBuf,
    cases: Vec<Outcome>,
    passed: usize,
    failed: usize,
}

/// One case's result. `kind` and `source` are empty when the case file can't be read.
#[derive(Debug, Serialize)]
struct Outcome {
    case: String,
    kind: Option<Kind>,
    description: String,
    source: Option<Source>,
    passed: bool,
    failures: Vec<String>,
}

/// The command's inputs, with paths made absolute.
#[derive(Debug)]
struct Setup {
    artifact: PathBuf,
    fixtures: PathBuf,
    report: Option<PathBuf>,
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
    let report = match check(&setup) {
        Ok(report) => report,
        Err(error) => return say(&mut io::stderr().lock(), &error, 1),
    };
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    let written = match &setup.report {
        Some(file) => fs::write(file, format!("{text}\n"))
            .map_err(|error| format!("cannot write `{}`: {error}", file.display())),
        None => writeln!(io::stdout().lock(), "{text}").map_err(|error| error.to_string()),
    };
    if let Err(error) = written {
        return say(&mut io::stderr().lock(), &error, 1);
    }
    let mut stderr = io::stderr().lock();
    let named = report
        .cases
        .iter()
        .filter(|case| !case.passed)
        .try_for_each(|case| {
            let failures = case.failures.join("; ");
            writeln!(stderr, "case `{}` failed: {failures}", case.case)
        });
    match named {
        Ok(()) => ExitCode::from(u8::from(report.failed != 0)),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Writes `line` and returns `code`, or 1 when the line can't be written.
fn say(out: &mut impl Write, line: &str, code: u8) -> ExitCode {
    match writeln!(out, "{line}") {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Reads the three flags. Each takes one value and appears exactly once; a report of `-` means
/// standard output.
fn options(args: &[String]) -> Option<Setup> {
    let mut flags: Vec<(&str, &str)> = Vec::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else { return None };
        if !["--artifact", "--fixtures", "--report"].contains(&flag.as_str())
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
            .map(|(_, value)| *value)
    };
    let path = |name: &str| std::path::absolute(value(name)?).ok();
    let report = match value("--report")? {
        "-" => None,
        file => Some(std::path::absolute(file).ok()?),
    };
    Some(Setup {
        artifact: path("--artifact")?,
        fixtures: path("--fixtures")?,
        report,
    })
}

/// Runs every case file directly under the fixtures directory, in name order.
fn check(setup: &Setup) -> Result<Report, String> {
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
    let cases: Vec<Outcome> = files
        .iter()
        .map(|file| outcome(&setup.artifact, file))
        .collect();
    let failed = cases.iter().filter(|case| !case.passed).count();
    Ok(Report {
        artifact: setup.artifact.clone(),
        passed: cases.len() - failed,
        failed,
        cases,
    })
}

/// Reads one case file and runs it. An unreadable file is a failed case.
fn outcome(artifact: &Path, file: &Path) -> Outcome {
    let name = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parsed = fs::read(file)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_slice::<Case>(&text).map_err(|e| e.to_string()));
    let (kind, description, source, failures) = match parsed {
        Ok(case) => {
            let failures = run(artifact, &case);
            (
                Some(case.kind),
                case.description,
                Some(case.source),
                failures,
            )
        }
        Err(error) => (
            None,
            String::new(),
            None,
            vec![format!("cannot read the case file: {error}")],
        ),
    };
    Outcome {
        case: name,
        kind,
        description,
        source,
        passed: failures.is_empty(),
        failures,
    }
}

/// Starts the package, sends each step's request, and returns every difference from the
/// expected responses. A request that gets no response ends the case.
fn run(artifact: &Path, case: &Case) -> Vec<String> {
    if case.steps.is_empty() {
        return vec!["the case has no steps".to_owned()];
    }
    let package = match package::start(artifact, READY) {
        Ok(package) => package,
        Err(error) => return vec![error],
    };
    let base = match http::base(&package.url) {
        Ok(base) => base,
        Err(error) => return vec![error],
    };
    let mut failures = Vec::new();
    for (number, step) in (1..).zip(&case.steps) {
        let request = &step.request;
        let caller = request.token.as_deref().unwrap_or("anonymous");
        let label = format!(
            "step {number} ({} {} as {caller})",
            request.method, request.path
        );
        let response = match http::send(&base, request, REQUEST) {
            Ok(response) => response,
            Err(error) => {
                failures.push(format!("{label}: {error}"));
                break;
            }
        };
        let expected = &step.response;
        if response.status != expected.status {
            failures.push(format!(
                "{label}: status {}, expected {}",
                response.status, expected.status
            ));
        }
        if let Some(body) = expected
            .body
            .as_ref()
            .filter(|body| **body != response.body)
        {
            failures.push(format!(
                "{label}: body `{}`, expected `{body}`",
                response.body
            ));
        }
    }
    drop(package);
    failures
}
