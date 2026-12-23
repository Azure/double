//! Checks that a pull request description shows a factory run's evidence: each runner command
//! the run's record keeps, the state the run ended in, and each action taken after it ended,
//! with a commit the pull request adds. For a layer of a stack, a commit that another layer
//! adds passes too, and so does a commit that a later action replaced with a passing one.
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

const USAGE: &str = "usage: evidence --body <file> --state <directory> --run <run-id> --base <revision> --head <revision> [--stack-head <revision> --trunk <revision>]";

/// The options, each given once. `stack` holds the stack head and the trunk, given together.
#[derive(Debug)]
struct Options {
    body: PathBuf,
    state: PathBuf,
    run: String,
    base: String,
    head: String,
    stack: Option<(String, String)>,
}

/// Reads the options, or explains what's wrong with them.
fn options(args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    const FLAGS: [&str; 7] = [
        "--body",
        "--state",
        "--run",
        "--base",
        "--head",
        "--stack-head",
        "--trunk",
    ];
    let mut values: [Option<OsString>; 7] = Default::default();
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
    let [
        Some(body),
        Some(state),
        Some(run),
        Some(base),
        Some(head),
        stack_head,
        trunk,
    ] = values
    else {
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
    let stack = match (stack_head, trunk) {
        (Some(stack_head), Some(trunk)) => {
            Some((text("--stack-head", stack_head)?, text("--trunk", trunk)?))
        }
        (None, None) => None,
        (Some(_), None) => return Err("--trunk is missing".to_owned()),
        (None, Some(_)) => return Err("--stack-head is missing".to_owned()),
    };
    Ok(Options {
        body: body.into(),
        state: state.into(),
        run: text("--run", run)?,
        base: text("--base", base)?,
        head: text("--head", head)?,
        stack,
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
    let stack = options
        .stack
        .as_ref()
        .map(|(head, trunk)| {
            let stack = check::Stack {
                head: (head.clone(), git::commit(head)?),
                trunk: (trunk.clone(), git::commit(trunk)?),
            };
            if !git::contains(&stack.head.1, &range.head.1)? {
                Err(format!(
                    "stack head `{head}` doesn't contain head `{}`",
                    range.head.0
                ))
            } else if git::contains(&stack.trunk.1, &range.head.1)? {
                Err(format!(
                    "trunk `{trunk}` already contains head `{}`",
                    range.head.0
                ))
            } else {
                Ok(stack)
            }
        })
        .transpose()?;
    let findings = check::problems(&evidence, &body, &range, stack.as_ref())?;
    let listed = |found: &[check::Problem]| {
        found
            .iter()
            .map(|problem| {
                json!({
                    "kind": problem.kind,
                    "subject": problem.subject,
                    "message": problem.message,
                })
            })
            .collect::<Vec<_>>()
    };
    let mut report = json!({
        "run": evidence.run,
        "version": evidence.version,
        "state": evidence.state,
        "base": range.base.1,
        "head": range.head.1,
        "commands": evidence.commands.len(),
        "actions": evidence.actions.len(),
        "problems": listed(&findings.problems),
    });
    if let Some(stack) = stack {
        report["stack_head"] = json!(stack.head.1);
        report["trunk"] = json!(stack.trunk.1);
        report["other_layers"] = json!(listed(&findings.other_layers));
    }
    if !findings.replaced.is_empty() {
        report["replaced"] = json!(listed(&findings.replaced));
    }
    Ok((report, findings.problems.is_empty()))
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
