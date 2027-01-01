//! Checks that a pull request description shows a factory run's evidence: each runner command
//! the run's record keeps, the state the run ended in, and each action taken after it ended,
//! with a commit the pull request adds. For a layer of a stack, a commit that another layer
//! adds passes too, as does one that another pull request of the run adds or has landed, and so
//! does a commit that a later action replaced with a passing one.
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

const USAGE: &str = "usage: evidence --body <file> --state <directory> --run <run-id> --base <revision> --head <revision> [--stack-head <revision> --trunk <revision>] [--other-head <revision> [--other-base <revision>]]";

/// The options, each given once. `stack` holds the stack head and the trunk, given together, and
/// `other` the head of another pull request that delivers part of the same run, with its base
/// once it has landed.
#[derive(Debug)]
struct Options {
    body: PathBuf,
    state: PathBuf,
    run: String,
    base: String,
    head: String,
    stack: Option<(String, String)>,
    other: Option<(String, Option<String>)>,
}

/// Reads the options, or explains what's wrong with them.
fn options(args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    const FLAGS: [&str; 9] = [
        "--body",
        "--state",
        "--run",
        "--base",
        "--head",
        "--stack-head",
        "--trunk",
        "--other-head",
        "--other-base",
    ];
    let mut values: [Option<OsString>; 9] = Default::default();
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
        other,
        other_base,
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
        other: match (other, other_base) {
            (Some(other), other_base) => Some((
                text("--other-head", other)?,
                other_base
                    .map(|base| text("--other-base", base))
                    .transpose()?,
            )),
            (None, None) => None,
            (None, Some(_)) => return Err("--other-head is missing".to_owned()),
        },
    })
}

/// The description, without a byte order mark, which GitHub ignores and the Markdown parser
/// doesn't, and with Windows line endings read as `\n`. GitHub and the Markdown parser split
/// lines differently at any other carriage return, a vertical tab, or a form feed, so a
/// description with one can't be checked.
fn read(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?
        .replace("\r\n", "\n");
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if let Some(at) = text.find(['\r', '\x0b', '\x0c']) {
        return Err(format!(
            "{} has the control character {:?} on line {}: remove it",
            path.display(),
            &text[at..=at],
            text[..at].matches('\n').count() + 1
        ));
    }
    Ok(text.to_owned())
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
    let other = other(options, &range, stack.as_ref())?;
    let findings = check::problems(&evidence, &body, &range, stack.as_ref(), other.as_ref())?;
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
    if let Some(other) = other {
        report["other_head"] = json!(other.head.1);
        if let Some(landed) = &other.landed {
            report["other_base"] = json!(landed.base.1);
            report["other_fork_point"] = json!(landed.fork_point);
        }
        report["other_pull_request"] = json!(listed(&findings.other_pull_request));
    }
    if !findings.replaced.is_empty() {
        report["replaced"] = json!(listed(&findings.replaced));
    }
    Ok((report, findings.problems.is_empty()))
}

/// The other pull request the options name, if any: open, or landed when its base is given. While
/// it's open, the pull request's head, or its stack head, mustn't contain its head.
fn other(
    options: &Options,
    range: &check::Range,
    stack: Option<&check::Stack>,
) -> Result<Option<check::Other>, String> {
    options
        .other
        .as_ref()
        .map(|(head, other_base)| {
            let head = (head.clone(), git::commit(head)?);
            let Some(other_base) = other_base else {
                let reach = stack.map_or(&range.head, |stack| &stack.head);
                return if git::contains(&reach.1, &head.1)? {
                    Err(format!(
                        "`{}` already contains other head `{}`, so it isn't another pull request",
                        reach.0, head.0
                    ))
                } else {
                    Ok(check::Other { head, landed: None })
                };
            };
            // A pull request merged while behind its target has a base its head doesn't contain,
            // so its commits are the ones since the two last shared a commit.
            let base = (other_base.clone(), git::commit(other_base)?);
            let fork_point = git::merge_base(&base.1, &head.1)?.ok_or_else(|| {
                format!(
                    "other head `{}` shares no history with other base `{other_base}`",
                    head.0
                )
            })?;
            let trunk = stack.map_or(&range.base, |stack| &stack.trunk);
            let landed = format!("{fork_point}..{}", trunk.1);
            let patches = git::patch_ids(&[
                "log",
                "--no-merges",
                "--no-color",
                "--no-ext-diff",
                "--pretty=medium",
                "-p",
                &landed,
            ])?;
            let whole =
                git::patch_ids(&["diff", "--no-color", "--no-ext-diff", &fork_point, &head.1])?;
            let squashed = whole.iter().any(|id| patches.contains(id));
            Ok(check::Other {
                head,
                landed: Some(check::Landed {
                    base,
                    fork_point,
                    patches,
                    squashed,
                }),
            })
        })
        .transpose()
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
