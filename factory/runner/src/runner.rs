//! The factory runner's workflow commands.
mod schema {
    pub(crate) mod workflow;
    pub(crate) mod yaml;
}
mod run {
    pub(crate) mod machine;
    pub(crate) mod record;
    pub(crate) mod spending;
}
mod validate;

use run::machine::{Run, Stop};
use std::{
    env,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: runner validate --workflow <file>
       runner start --state <dir> --run <id> --workflow <file> --budget <units> [--workdir <dir>] [--input <name>=<file>]...
       runner next --state <dir> --run <id>
       runner submit --state <dir> --run <id> --step <step> --output <file> --spent <units>
       runner supply --state <dir> --run <id> --input <name>=<file>
       runner authorize --state <dir> --run <id> --amount <units>
       runner status --state <dir> --run <id>";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if let [command, flag, path] = args.as_slice()
        && command == "validate"
        && flag == "--workflow"
    {
        return match validate::validate(Path::new(path)) {
            Ok(summary) => report(&mut io::stdout().lock(), &[summary], 0),
            Err(findings) => report(&mut io::stderr().lock(), &prefixed(path, findings), 1),
        };
    }
    let Some((command, flags)) = args.split_first().and_then(|(command, rest)| {
        let flags = Flags::parse(rest)?;
        Some((command.as_str(), flags))
    }) else {
        return report(&mut io::stderr().lock(), &[USAGE.to_owned()], 2);
    };
    match execute(command, &flags) {
        Ok(Some(line)) => report(&mut io::stdout().lock(), &[line], 0),
        Ok(None) => report(&mut io::stderr().lock(), &[USAGE.to_owned()], 2),
        Err(error) => report(&mut io::stderr().lock(), &[error], 1),
    }
}

/// Runs one record command. `Ok(None)` means the command or its flags were not recognized.
fn execute(command: &str, flags: &Flags) -> Result<Option<String>, String> {
    let (Some(state), Some(id)) = (flags.one("--state"), flags.one("--run")) else {
        return Ok(None);
    };
    let state = Path::new(state);
    let line = match command {
        "start" => {
            let (Some(workflow), Some(budget)) = (flags.one("--workflow"), flags.one("--budget"))
            else {
                return Ok(None);
            };
            let workdir = flags
                .one("--workdir")
                .map_or_else(|| PathBuf::from("."), PathBuf::from);
            let inputs = flags
                .all("--input")
                .map(pair)
                .collect::<Result<Vec<_>, _>>()?;
            let run = Run::start(
                state,
                id,
                Path::new(workflow),
                units(budget)?,
                &workdir,
                &inputs,
            )?;
            format!("run `{id}` started at step `{}`", run.record.current)
        }
        "next" => match Run::open(state, id)?.next()? {
            Stop::Dispatch(order) => order.to_string(),
            Stop::Blocked(block) => serde_json::json!({ "blocked": block }).to_string(),
            Stop::Complete => format!("run `{id}` is complete"),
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
