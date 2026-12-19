//! Checks that a pull request description shows a factory run's evidence: each runner command
//! the run's record keeps, the state the run ended in, and each action taken after it ended,
//! with a commit the pull request adds.
//!
//! The check prints one JSON report and exits nonzero when it finds a problem.

mod check;
mod git;

use serde_json::json;
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: evidence --body <file> --state <directory> --run <run-id> --base <revision> --head <revision>";

/// The options, each given once.
#[derive(Debug)]
struct Options {
    body: PathBuf,
    state: PathBuf,
    run: String,
    base: String,
    head: String,
}

/// Reads the options, or explains what's wrong with them.
fn options(args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    const FLAGS: [&str; 5] = ["--body", "--state", "--run", "--base", "--head"];
    let mut values: [Option<OsString>; 5] = Default::default();
    let mut args = args;
    while let Some(flag) = args.next() {
        let Some(slot) = FLAGS.iter().position(|known| flag.to_str() == Some(known)) else {
            return Err(format!("unknown argument {}", flag.display()));
        };
        let value = args
            .next()
            .ok_or_else(|| format!("{} needs a value", FLAGS[slot]))?;
        if values[slot].replace(value).is_some() {
            return Err(format!("{} is given more than once", FLAGS[slot]));
        }
    }
    let [Some(body), Some(state), Some(run), Some(base), Some(head)] = values else {
        let missing = FLAGS
            .iter()
            .zip(&values)
            .find_map(|(flag, value)| value.is_none().then_some(*flag))
            .unwrap_or_default();
        return Err(format!("{missing} is missing"));
    };
    let text = |flag: &str, value: OsString| {
        value
            .into_string()
            .map_err(|value| format!("{flag} {} isn't UTF-8", value.display()))
    };
    Ok(Options {
        body: body.into(),
        state: state.into(),
        run: text("--run", run)?,
        base: text("--base", base)?,
        head: text("--head", head)?,
    })
}

/// The description, with Windows line endings read as `\n`.
fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// Checks the description against the run's record and the pull request's commits, and returns
/// the report and whether it found no problems.
fn evidence(options: &Options) -> Result<(serde_json::Value, bool), String> {
    let body = read(&options.body)?;
    let evidence = factory_runner::evidence::read(&options.state, &options.run)?;
    let range = check::Range {
        base: (options.base.clone(), git::commit(&options.base)?),
        head: (options.head.clone(), git::commit(&options.head)?),
    };
    let problems = check::problems(&evidence, &body, &range)?;
    let report = json!({
        "run": evidence.run,
        "version": evidence.version,
        "state": evidence.state,
        "base": range.base.1,
        "head": range.head.1,
        "commands": evidence.commands.len(),
        "actions": evidence.actions.len(),
        "problems": problems.iter().map(|problem| json!({
            "kind": problem.kind,
            "subject": problem.subject,
            "message": problem.message,
        })).collect::<Vec<_>>(),
    });
    Ok((report, problems.is_empty()))
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let options = match options(env::args_os().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            let _ = writeln!(io::stderr().lock(), "{message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (report, passed) = match evidence(&options) {
        Ok(result) => result,
        Err(message) => (json!({ "error": message }), false),
    };
    let written = writeln!(io::stdout().lock(), "{report:#}");
    if passed && written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
