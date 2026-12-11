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
    env, fmt,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arity {
    Required,
    Optional,
    Repeated,
}

#[derive(Clone, Copy, Debug)]
struct FlagSpec {
    name: &'static str,
    value: &'static str,
    arity: Arity,
}

impl FlagSpec {
    const fn required(name: &'static str, value: &'static str) -> Self {
        Self {
            name,
            value,
            arity: Arity::Required,
        }
    }
}

const STATE: FlagSpec = FlagSpec::required("--state", "<dir>");
const RUN: FlagSpec = FlagSpec::required("--run", "<id>");
const WORKFLOW: FlagSpec = FlagSpec::required("--workflow", "<file>");
const INPUT: FlagSpec = FlagSpec::required("--input", "<name>=<file>");
const WORKDIR: FlagSpec = FlagSpec {
    arity: Arity::Optional,
    ..FlagSpec::required("--workdir", "<dir>")
};
const STEP: FlagSpec = FlagSpec::required("--step", "<step>");
const OUTPUT: FlagSpec = FlagSpec::required("--output", "<file>");
const BUDGET: FlagSpec = FlagSpec::required("--budget", "<units>");
const SPENT: FlagSpec = FlagSpec::required("--spent", "<units>");
const AMOUNT: FlagSpec = FlagSpec::required("--amount", "<units>");

#[derive(Debug)]
struct Command {
    name: &'static str,
    options: &'static [FlagSpec],
    execute: fn(&Flags<'_>) -> Result<String, String>,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "validate",
        options: &[WORKFLOW],
        execute: validate_workflow,
    },
    Command {
        name: "start",
        options: &[
            STATE,
            RUN,
            WORKFLOW,
            BUDGET,
            WORKDIR,
            FlagSpec {
                arity: Arity::Repeated,
                ..INPUT
            },
        ],
        execute: start,
    },
    Command {
        name: "next",
        options: &[STATE, RUN],
        execute: next,
    },
    Command {
        name: "submit",
        options: &[STATE, RUN, STEP, OUTPUT, SPENT],
        execute: submit,
    },
    Command {
        name: "supply",
        options: &[STATE, RUN, INPUT],
        execute: supply,
    },
    Command {
        name: "authorize",
        options: &[STATE, RUN, AMOUNT],
        execute: authorize,
    },
    Command {
        name: "status",
        options: &[STATE, RUN],
        execute: status,
    },
];

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runner {}", self.name)?;
        for option in self.options {
            let FlagSpec { name, value, arity } = option;
            match arity {
                Arity::Required => write!(f, " {name} {value}")?,
                Arity::Optional => write!(f, " [{name} {value}]")?,
                Arity::Repeated => write!(f, " [{name} {value}]...")?,
            }
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first().and_then(|(name, rest)| {
        let command = COMMANDS.iter().find(|command| command.name == name)?;
        Some((command, rest))
    }) else {
        let usage = COMMANDS
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n       ");
        return report(&mut io::stderr().lock(), &format!("usage: {usage}"), 2);
    };
    let Some(flags) = Flags::parse(rest, command.options) else {
        return report(&mut io::stderr().lock(), &format!("usage: {command}"), 2);
    };
    match (command.execute)(&flags) {
        Ok(line) => report(&mut io::stdout().lock(), &line, 0),
        Err(error) => report(&mut io::stderr().lock(), &error, 1),
    }
}

fn validate_workflow(flags: &Flags<'_>) -> Result<String, String> {
    let path = flags.one(WORKFLOW);
    validate::validate(Path::new(path)).map_err(|findings| {
        findings
            .into_iter()
            .map(|finding| format!("{path}: {finding}"))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn start(flags: &Flags<'_>) -> Result<String, String> {
    let state = Path::new(flags.one(STATE));
    let id = flags.one(RUN);
    let workflow = Path::new(flags.one(WORKFLOW));
    let workdir = Path::new(flags.optional(WORKDIR).unwrap_or("."));
    let inputs = flags.all(INPUT).map(pair).collect::<Result<Vec<_>, _>>()?;
    let budget = units(flags.one(BUDGET))?;
    let run = Run::start(state, id, workflow, budget, workdir, &inputs)?;
    Ok(format!(
        "run `{id}` started at step `{}`",
        run.record.current
    ))
}

fn next(flags: &Flags<'_>) -> Result<String, String> {
    let id = flags.one(RUN);
    Ok(match Run::open(Path::new(flags.one(STATE)), id)?.next()? {
        Stop::Dispatch(order) => order.to_string(),
        Stop::Blocked(block) => serde_json::json!({ "blocked": block }).to_string(),
        Stop::Complete => format!("run `{id}` is complete"),
    })
}

fn submit(flags: &Flags<'_>) -> Result<String, String> {
    let step = flags.one(STEP);
    let output = Path::new(flags.one(OUTPUT));
    let spent = units(flags.one(SPENT))?;
    let mut run = Run::open(Path::new(flags.one(STATE)), flags.one(RUN))?;
    let passed = run.submit(step, output, spent)?;
    let verdict = if passed {
        "passed its check"
    } else {
        "failed its check"
    };
    Ok(format!("step `{step}` {verdict}"))
}

fn supply(flags: &Flags<'_>) -> Result<String, String> {
    let (name, file) = pair(flags.one(INPUT))?;
    let changed = Run::open(Path::new(flags.one(STATE)), flags.one(RUN))?.supply(&name, &file)?;
    let effect = if changed { "changed" } else { "is unchanged" };
    Ok(format!("input `{name}` {effect}"))
}

fn authorize(flags: &Flags<'_>) -> Result<String, String> {
    let amount = units(flags.one(AMOUNT))?;
    let mut run = Run::open(Path::new(flags.one(STATE)), flags.one(RUN))?;
    run.authorize(amount)?;
    Ok(serde_json::json!({ "budget": run.record.budget }).to_string())
}

fn status(flags: &Flags<'_>) -> Result<String, String> {
    let run = Run::open(Path::new(flags.one(STATE)), flags.one(RUN))?;
    serde_json::to_string_pretty(&run.record).map_err(|error| error.to_string())
}

/// Flag and value pairs admitted by the command.
#[derive(Debug)]
struct Flags<'a>(Vec<(&'static str, &'a str)>);

impl<'a> Flags<'a> {
    fn parse(args: &'a [String], options: &[FlagSpec]) -> Option<Self> {
        let mut pairs = Vec::new();
        for pair in args.chunks(2) {
            let [name, value] = pair else {
                return None;
            };
            let option = options.iter().find(|option| option.name == name)?;
            if option.arity != Arity::Repeated && pairs.iter().any(|(name, _)| *name == option.name)
            {
                return None;
            }
            pairs.push((option.name, value.as_str()));
        }
        options
            .iter()
            .all(|option| {
                option.arity != Arity::Required
                    || pairs.iter().any(|(name, _)| *name == option.name)
            })
            .then_some(Self(pairs))
    }

    fn one(&self, option: FlagSpec) -> &str {
        self.optional(option).expect("parsed required option")
    }

    fn optional(&self, option: FlagSpec) -> Option<&str> {
        self.all(option).next()
    }

    fn all(&self, option: FlagSpec) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(name, _)| *name == option.name)
            .map(|(_, value)| *value)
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

fn report(out: &mut impl Write, text: &str, status: u8) -> ExitCode {
    if writeln!(out, "{text}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(status)
}
