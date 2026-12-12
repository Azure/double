//! The factory runner's workflow commands.
mod schema {
    pub(crate) mod workflow;
    pub(crate) mod yaml;
}
mod run {
    pub(crate) mod dispatch;
    pub(crate) mod machine;
    pub(crate) mod record;
    pub(crate) mod spending;
}
mod validate;

use run::{
    dispatch::{self, Outcome},
    machine::{Run, Stop},
};
use std::{
    env,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: runner validate --workflow <file>
       runner run --state <dir> --run <id> [--workflow <file> --budget <units> [--workdir <dir>] [--input <name>=<file>]...] [--stop-before <step>] -- <program> [<arg>...]
       runner start --state <dir> --run <id> --workflow <file> --budget <units> [--workdir <dir>] [--input <name>=<file>]...
       runner next --state <dir> --run <id>
       runner submit --state <dir> --run <id> --step <step> --output <file> --spent <units>
       runner supply --state <dir> --run <id> --input <name>=<file>
       runner authorize --state <dir> --run <id> --amount <units>
       runner status --state <dir> --run <id>
       runner act --state <dir> --run <id> --by <who> --action <what> --reason <why> --commit <commit>
       runner summary --state <dir> --run <id>";

/// `runner run`'s exit status when the run stops at a block.
const BLOCKED: u8 = 3;

/// `runner run`'s exit status when it stops before the step `--stop-before` names.
const PAUSED: u8 = 4;

fn main() -> ExitCode {
    let line: Vec<String> = env::args().collect();
    let mut args = line.get(1..).unwrap_or_default().to_vec();
    if let [command, flag, path] = args.as_slice()
        && command == "validate"
        && flag == "--workflow"
    {
        return match validate::validate(Path::new(path)) {
            Ok(summary) => report(&mut io::stdout().lock(), &[summary], 0),
            Err(findings) => report(&mut io::stderr().lock(), &prefixed(path, findings), 1),
        };
    }
    let program = args
        .iter()
        .position(|arg| arg == "--")
        .map(|split| args.split_off(split).split_off(1));
    let Some((command, flags)) = args.split_first().and_then(|(command, rest)| {
        let flags = Flags::parse(rest)?;
        Some((command.as_str(), flags))
    }) else {
        return report(&mut io::stderr().lock(), &[USAGE.to_owned()], 2);
    };
    let outcome = match (command, program) {
        ("run", Some(program)) if !program.is_empty() => drive(&flags, &program, &line),
        (_, None) => execute(command, &flags, &line).map(|out| out.map(|out| (out, 0))),
        _ => Ok(None),
    };
    match outcome {
        Ok(Some((line, status))) => report(&mut io::stdout().lock(), &[line], status),
        Ok(None) => report(&mut io::stderr().lock(), &[USAGE.to_owned()], 2),
        Err(error) => report(&mut io::stderr().lock(), &[error], 1),
    }
}

/// Starts or resumes a run and dispatches its work to `program` until it completes or is
/// blocked, or until the step `--stop-before` names would begin a new attempt. Progress goes to
/// standard error; the final line and status say where it stopped. The record keeps line, the
/// whole command line, as the command that started or resumed it.
fn drive(
    flags: &Flags,
    program: &[String],
    line: &[String],
) -> Result<Option<(String, u8)>, String> {
    let (Some(state), Some(id)) = (flags.one("--state"), flags.one("--run")) else {
        return Ok(None);
    };
    let pause = flags.one("--stop-before");
    let state = Path::new(state);
    let mut run = if flags.one("--workflow").is_some() {
        match start(state, id, flags, line)? {
            Some(mut run) => {
                if let Some(step) = pause {
                    run.stop_before(step)?;
                }
                run
            }
            None => return Ok(None),
        }
    } else if flags.len() == 2 + usize::from(pause.is_some()) {
        let mut run = Run::open(state, id)?;
        if let Some(step) = pause {
            run.stop_before(step)?;
        }
        run.resumed(line.to_vec())?;
        run
    } else {
        return Ok(None);
    };
    Ok(Some(
        match dispatch::drive(&mut run, program, &mut io::stderr().lock())? {
            Outcome::Complete => (format!("run `{id}` is complete"), 0),
            Outcome::Blocked(block) => {
                let line = serde_json::json!({ "blocked": block }).to_string();
                (line, BLOCKED)
            }
            Outcome::Paused(step) => {
                let line = serde_json::json!({ "stopped": { "before": step } }).to_string();
                (line, PAUSED)
            }
        },
    ))
}

/// Starts a run from the `start` flags. `Ok(None)` means a required flag is missing.
fn start(state: &Path, id: &str, flags: &Flags, line: &[String]) -> Result<Option<Run>, String> {
    let (Some(workflow), Some(budget)) = (flags.one("--workflow"), flags.one("--budget")) else {
        return Ok(None);
    };
    let workdir = flags
        .one("--workdir")
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    let inputs = flags
        .all("--input")
        .map(pair)
        .collect::<Result<Vec<_>, _>>()?;
    Run::start(
        state,
        id,
        Path::new(workflow),
        units(budget)?,
        &workdir,
        &inputs,
        line.to_vec(),
    )
    .map(Some)
}

/// Runs one record command. `Ok(None)` means the command or its flags were not recognized.
fn execute(command: &str, flags: &Flags, line: &[String]) -> Result<Option<String>, String> {
    let (Some(state), Some(id)) = (flags.one("--state"), flags.one("--run")) else {
        return Ok(None);
    };
    let state = Path::new(state);
    let line = match command {
        "start" => {
            let Some(run) = start(state, id, flags, line)? else {
                return Ok(None);
            };
            format!("run `{id}` started at step `{}`", run.record.current)
        }
        "next" => match Run::open(state, id)?.next()? {
            Stop::Dispatch(order) => order.to_string(),
            Stop::Blocked(block) => serde_json::json!({ "blocked": block }).to_string(),
            Stop::Complete => format!("run `{id}` is complete"),
            Stop::Paused(step) => serde_json::json!({ "stopped": { "before": step } }).to_string(),
        },
        "submit" => {
            let (Some(step), Some(output), Some(spent)) = (
                flags.one("--step"),
                flags.one("--output"),
                flags.one("--spent"),
            ) else {
                return Ok(None);
            };
            let passed = Run::open(state, id)?.submit(step, Path::new(output), units(spent)?)?;
            let verdict = if passed {
                "passed its check"
            } else {
                "failed its check"
            };
            format!("step `{step}` {verdict}")
        }
        "supply" => {
            let Some(input) = flags.one("--input") else {
                return Ok(None);
            };
            let (name, file) = pair(input)?;
            let changed = Run::open(state, id)?.supply(&name, &file)?;
            let effect = if changed { "changed" } else { "is unchanged" };
            format!("input `{name}` {effect}")
        }
        "authorize" => {
            let Some(amount) = flags.one("--amount") else {
                return Ok(None);
            };
            let mut run = Run::open(state, id)?;
            run.authorize(units(amount)?)?;
            serde_json::json!({ "budget": run.record.budget }).to_string()
        }
        "status" => serde_json::to_string_pretty(&Run::open(state, id)?.record)
            .map_err(|error| error.to_string())?,
        "act" => {
            let (Some(by), Some(action), Some(reason), Some(commit)) = (
                flags.one("--by"),
                flags.one("--action"),
                flags.one("--reason"),
                flags.one("--commit"),
            ) else {
                return Ok(None);
            };
            let action = Run::open(state, id)?.act(by, action, reason, commit)?;
            serde_json::json!({ "action": action }).to_string()
        }
        "summary" => Run::open(state, id)?.summary(),
        _ => return Ok(None),
    };
    Ok(Some(line))
}

/// Flag and value pairs. Every flag takes one value; only `--input` may repeat.
#[derive(Debug)]
struct Flags(Vec<(String, String)>);

impl Flags {
    fn parse(args: &[String]) -> Option<Self> {
        let pairs: Vec<(String, String)> = args
            .chunks(2)
            .map(|pair| match pair {
                [flag, value] if flag.starts_with("--") => Some((flag.clone(), value.clone())),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let repeated = pairs.iter().enumerate().any(|(index, (flag, _))| {
            flag != "--input" && pairs[..index].iter().any(|(earlier, _)| earlier == flag)
        });
        (!repeated).then_some(Self(pairs))
    }

    fn one(&self, flag: &str) -> Option<&str> {
        self.all(flag).next()
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn all(&self, flag: &str) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(name, _)| name == flag)
            .map(|(_, value)| value.as_str())
    }
}

fn pair(text: &str) -> Result<(String, PathBuf), String> {
    text.split_once('=')
        .map(|(name, file)| (name.to_owned(), PathBuf::from(file)))
        .ok_or_else(|| format!("`{text}` is not of the form <name>=<file>"))
}

fn units(text: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|error| format!("`{text}` is not a whole number of budget units: {error}"))
}

fn prefixed(path: &str, findings: Vec<String>) -> Vec<String> {
    findings
        .into_iter()
        .map(|finding| format!("{path}: {finding}"))
        .collect()
}

fn report(out: &mut impl Write, lines: &[String], status: u8) -> ExitCode {
    for line in lines {
        if writeln!(out, "{line}").is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::from(status)
}
