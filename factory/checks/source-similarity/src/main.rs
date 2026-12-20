//! Reports code spans in a source tree that match spans in reference sources. Each match names
//! both locations for a maintainer to review. A match doesn't decide whether copying occurred:
//! short, common, or generated code can match without being copied.
mod spans;
mod tree;

use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const USAGE: &str = "usage: source-similarity --source <dir> --references <dir> --report <file|-> [--min-lines <n>]";

/// The shortest span reported when `--min-lines` isn't given.
const MIN_LINES: usize = 6;

/// The check's report. It holds locations only, so a reader can't mistake it for a verdict.
#[derive(Debug, Serialize)]
struct Report {
    source: PathBuf,
    references: PathBuf,
    min_lines: usize,
    matches: Vec<spans::Span>,
    skipped: Skipped,
}

/// Files left out because they aren't UTF-8 text, by tree.
#[derive(Debug, Serialize)]
struct Skipped {
    source: Vec<String>,
    references: Vec<String>,
}

/// The command's inputs, with paths made absolute.
#[derive(Debug)]
struct Setup {
    source: PathBuf,
    references: PathBuf,
    report: Option<PathBuf>,
    min_lines: usize,
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Option<Vec<String>> = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().ok())
        .collect();
    let Some(setup) = args.as_deref().and_then(options) else {
        return say(&mut io::stderr().lock(), USAGE, 2);
    };
    let report = match check(setup.source, setup.references, setup.min_lines) {
        Ok(report) => report,
        Err(error) => return say(&mut io::stderr().lock(), &error, 1),
    };
    let text = match serde_json::to_string_pretty(&report) {
        Ok(text) => text,
        Err(error) => {
            let line = format!("cannot write the report as JSON: {error}");
            return say(&mut io::stderr().lock(), &line, 1);
        }
    };
    let written = match &setup.report {
        Some(file) => fs::write(file, format!("{text}\n"))
            .map_err(|error| format!("cannot write `{}`: {error}", file.display())),
        None => writeln!(io::stdout().lock(), "{text}").map_err(|error| error.to_string()),
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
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

/// Reads the flags. Each takes one value and appears at most once. `--min-lines` is optional
/// and must be a positive whole number; a report of `-` means standard output.
fn options(args: &[String]) -> Option<Setup> {
    let mut flags: Vec<(&str, &str)> = Vec::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else { return None };
        if !["--source", "--references", "--report", "--min-lines"].contains(&flag.as_str())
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
    let min_lines = match value("--min-lines") {
        Some(text) => text.parse().ok().filter(|lines| *lines > 0)?,
        None => MIN_LINES,
    };
    Some(Setup {
        source: path("--source")?,
        references: path("--references")?,
        report,
        min_lines,
    })
}

/// Reads both trees and lists every span of at least `min_lines` significant lines that a
/// source file shares with a reference file, in source path and line order.
fn check(source: PathBuf, references: PathBuf, min_lines: usize) -> Result<Report, String> {
    let mine = tree::read(&source)?;
    let theirs = tree::read(&references)?;
    let index = spans::Index::new(&theirs.files, min_lines);
    let matches = mine
        .files
        .iter()
        .flat_map(|file| index.spans(file))
        .collect();
    Ok(Report {
        source,
        references,
        min_lines,
        matches,
        skipped: Skipped {
            source: mine.skipped,
            references: theirs.skipped,
        },
    })
}
