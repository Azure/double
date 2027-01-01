//! The runner's command line: each command, its flags, and what it prints.
use crate::{
    run::{
        clock,
        dispatch::{self, Outcome},
        machine::{Run, Start, Stop},
        record::{Block, Cause},
    },
    runs_report, schema, validate,
};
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
    /// A flag without a value: given or not.
    Switch,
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
const INPUTS: FlagSpec = FlagSpec {
    arity: Arity::Repeated,
    ..INPUT
};
const WORKDIR: FlagSpec = FlagSpec {
    arity: Arity::Optional,
    ..FlagSpec::required("--workdir", "<dir>")
};
const STOP_BEFORE: FlagSpec = FlagSpec {
    arity: Arity::Optional,
    ..FlagSpec::required("--stop-before", "<step>")
};
const STEP: FlagSpec = FlagSpec::required("--step", "<step>");
const ONLY: FlagSpec = FlagSpec {
    arity: Arity::Optional,
    ..STEP
};
const OUTPUT: FlagSpec = FlagSpec::required("--output", "<file>");
const BUDGET: FlagSpec = FlagSpec {
    arity: Arity::Optional,
    ..FlagSpec::required("--budget", "<units>")
};
const SPENT: FlagSpec = FlagSpec::required("--spent", "<units>");
const AMOUNT: FlagSpec = FlagSpec::required("--amount", "<units>");
const BY: FlagSpec = FlagSpec::required("--by", "<who>");
const ACTION: FlagSpec = FlagSpec::required("--action", "<what>");
const REASON: FlagSpec = FlagSpec::required("--reason", "<why>");
const COMMIT: FlagSpec = FlagSpec::required("--commit", "<commit>");
const SUPERSEDES: FlagSpec = FlagSpec {
    arity: Arity::Repeated,
    ..FlagSpec::required("--supersedes", "<commit>")
};
const SOURCE: FlagSpec = FlagSpec::required("--source", "<repository>");
const BASE: FlagSpec = FlagSpec::required("--base", "<commit>");
const BRANCH: FlagSpec = FlagSpec::required("--branch", "<name>");
const DIR: FlagSpec = FlagSpec::required("--dir", "<dir>");
const JSON: FlagSpec = FlagSpec {
    arity: Arity::Switch,
    ..FlagSpec::required("--json", "")
};

/// The line a command prints on standard output and the status it exits with, or why it failed.
type Exit = Result<(String, u8), String>;

/// What a command does with the flags it admits.
#[derive(Clone, Copy, Debug)]
enum Execute {
    /// Prints one line on standard output and exits 0.
    Record(fn(&Flags<'_>) -> Result<String, String>),
    /// Prints one line on standard output and exits with the status that comes with it.
    Judge(fn(&Flags<'_>) -> Exit),
    /// Dispatches the run's work to the program after `--`, then prints where the run stopped
    /// and exits with that stop's status.
    Dispatch(fn(&Flags<'_>, &[String]) -> Exit),
}

#[derive(Debug)]
struct Command {
    name: &'static str,
    options: &'static [FlagSpec],
    execute: Execute,
}

/// The commands, in the order usage lists them. A command listed twice has two forms, and a
/// command line runs the first form it fits.
const COMMANDS: &[Command] = &[
    Command {
        name: "validate",
        options: &[WORKFLOW],
        execute: Execute::Record(validate_workflow),
    },
    Command {
        name: "run",
        options: &[STATE, RUN, WORKFLOW, BUDGET, WORKDIR, INPUTS, STOP_BEFORE],
        execute: Execute::Dispatch(drive),
    },
    Command {
        name: "run",
        options: &[STATE, RUN, STOP_BEFORE],
        execute: Execute::Dispatch(drive),
    },
    Command {
        name: "start",
        options: &[STATE, RUN, WORKFLOW, BUDGET, WORKDIR, INPUTS],
        execute: Execute::Record(start),
    },
    Command {
        name: "next",
        options: &[STATE, RUN],
        execute: Execute::Record(next),
    },
    Command {
        name: "submit",
        options: &[STATE, RUN, STEP, OUTPUT, SPENT],
        execute: Execute::Judge(submit),
    },
    Command {
        name: "supply",
        options: &[STATE, RUN, INPUT],
        execute: Execute::Record(supply),
    },
    Command {
        name: "authorize",
        options: &[STATE, RUN, AMOUNT],
        execute: Execute::Record(authorize),
    },
    Command {
        name: "settle",
        options: &[STATE, RUN],
        execute: Execute::Record(settle),
    },
    Command {
        name: "revalidate",
        options: &[STATE, RUN, ONLY],
        execute: Execute::Judge(revalidate),
    },
    Command {
        name: "pin",
        options: &[STATE, RUN],
        execute: Execute::Record(pin),
    },
    Command {
        name: "status",
        options: &[STATE, RUN],
        execute: Execute::Record(status),
    },
    Command {
        name: "act",
        options: &[STATE, RUN, BY, ACTION, REASON, COMMIT, SUPERSEDES],
        execute: Execute::Record(act),
    },
    Command {
        name: "summary",
        options: &[STATE, RUN],
        execute: Execute::Record(summary),
    },
    Command {
        name: "isolate",
        options: &[SOURCE, BASE, BRANCH, DIR],
        execute: Execute::Record(isolate),
    },
    Command {
        name: "report",
        options: &[STATE, JSON],
        execute: Execute::Record(runs),
    },
];

impl Command {
    /// Whether `program`, the arguments after `--`, fits the command.
    fn admits(&self, program: Option<&[String]>) -> bool {
        match self.execute {
            Execute::Record(_) | Execute::Judge(_) => program.is_none(),
            Execute::Dispatch(_) => program.is_some_and(|program| !program.is_empty()),
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runner {}", self.name)?;
        for option in self.options {
            let FlagSpec { name, value, arity } = option;
            match arity {
                Arity::Required => write!(f, " {name} {value}")?,
                Arity::Optional => write!(f, " [{name} {value}]")?,
                Arity::Repeated => write!(f, " [{name} {value}]...")?,
                Arity::Switch => write!(f, " [{name}]")?,
            }
        }
        if let Execute::Dispatch(_) = self.execute {
            write!(f, " -- <program> [<arg>...]")?;
        }
        Ok(())
    }
}

/// `runner run`'s exit status when the run stops at a block, and `runner revalidate`'s when a
/// failed check's transition blocks the run.
const BLOCKED: u8 = 3;

/// `runner run`'s exit status when it stops before the step `--stop-before` names.
const PAUSED: u8 = 4;

/// `runner revalidate`'s exit status when a check failed and its step went back to repair.
const SENT_TO_REPAIR: u8 = 5;

/// Runs the command the process's arguments name, and returns the status it exits with. A
/// well-formed command fails before it reads or changes anything when `FACTORY_RUNNER_MINUTE`
/// is outside its range.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub fn main() -> ExitCode {
    // An argument that isn't Unicode names no command, option, or value the runner can use.
    let Ok(line) = env::args_os()
        .map(std::ffi::OsString::into_string)
        .collect::<Result<Vec<String>, _>>()
    else {
        return usage(COMMANDS);
    };
    let mut args = line.get(1..).unwrap_or_default().to_vec();
    let program = args
        .iter()
        .position(|arg| arg == "--")
        .map(|split| args.split_off(split).split_off(1));
    let Some((name, rest)) = args.split_first() else {
        return usage(COMMANDS);
    };
    let forms: Vec<&Command> = COMMANDS
        .iter()
        .filter(|command| command.name == name)
        .collect();
    if forms.is_empty() {
        return usage(COMMANDS);
    }
    let Some((command, flags)) = forms.iter().find_map(|command| {
        let flags = Flags::parse(rest, command.options, &line)?;
        command
            .admits(program.as_deref())
            .then_some((*command, flags))
    }) else {
        return usage(forms);
    };
    let outcome = clock::check_minute().and_then(|()| match command.execute {
        Execute::Record(execute) => execute(&flags).map(|out| (out, 0)),
        Execute::Judge(execute) => execute(&flags),
        Execute::Dispatch(execute) => execute(&flags, program.as_deref().unwrap_or_default()),
    });
    match outcome {
        Ok((out, status)) => report(&mut io::stdout().lock(), &out, status),
        Err(error) => report(&mut io::stderr().lock(), &error, 1),
    }
}

/// Prints the usage of `commands` and exits 2.
fn usage<'a>(commands: impl IntoIterator<Item = &'a Command>) -> ExitCode {
    let usage = commands
        .into_iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n       ");
    report(&mut io::stderr().lock(), &format!("usage: {usage}"), 2)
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

/// Starts or resumes a run and dispatches its work to `program` until it completes or is
/// blocked, or until the step `--stop-before` names would begin a new attempt. Progress goes to
/// standard error; the final line and status say where it stopped. The record keeps the whole
/// command line as the command that started or resumed the run.
fn drive(flags: &Flags<'_>, program: &[String]) -> Result<(String, u8), String> {
    let id = flags.one(RUN);
    let started = flags.optional(WORKFLOW).is_some();
    let mut run = if started {
        if let Some(step) = flags.optional(STOP_BEFORE) {
            Run::defines(Path::new(flags.one(WORKFLOW)), step)?;
        }
        begin(flags)?
    } else {
        Run::open(Path::new(flags.one(STATE)), id)?
    };
    if let Some(step) = flags.optional(STOP_BEFORE) {
        run.stop_before(step)?;
    }
    if !started {
        run.resumed(flags.line.to_vec())?;
    }
    let outcome = dispatch::drive(&mut run, program, &mut io::stderr().lock())?;
    run.kept()?;
    Ok(match outcome {
        Outcome::Complete => (format!("run `{id}` is complete"), 0),
        Outcome::Blocked(block) => (blocked(&block)?, BLOCKED),
        Outcome::Paused(step) => {
            let line = serde_json::json!({ "stopped": { "before": step } }).to_string();
            (line, PAUSED)
        }
    })
}

/// The line `{"blocked": BLOCK}`, written from the block itself, so its hold keeps the block as
/// the checked output wrote it.
fn blocked(block: &Block) -> Result<String, String> {
    let block = serde_json::to_string(block).map_err(|error| error.to_string())?;
    Ok(format!(r#"{{"blocked":{block}}}"#))
}

/// Starts a run from the flags `start` and `run` share, and keeps the whole command line as the
/// command that started it.
fn begin(flags: &Flags<'_>) -> Result<Run, String> {
    let state = Path::new(flags.one(STATE));
    let workflow = Path::new(flags.one(WORKFLOW));
    let workdir = Path::new(flags.optional(WORKDIR).unwrap_or("."));
    crate::isolate::require_isolated(workdir)?;
    let inputs = flags.all(INPUT).map(pair).collect::<Result<Vec<_>, _>>()?;
    let budget = flags.optional(BUDGET).map(units).transpose()?;
    Run::start(&Start {
        state,
        id: flags.one(RUN),
        definition: workflow,
        budget,
        workdir,
        inputs: &inputs,
        command: flags.line,
    })
}

fn start(flags: &Flags<'_>) -> Result<String, String> {
    let run = begin(flags)?;
    Ok(format!(
        "run `{}` started at step `{}`",
        flags.one(RUN),
        run.record.current
    ))
}

fn open(flags: &Flags<'_>) -> Result<Run, String> {
    Run::open(Path::new(flags.one(STATE)), flags.one(RUN))
}

/// Dispatches the run's next work, recording the command as resuming the run first.
fn next(flags: &Flags<'_>) -> Result<String, String> {
    let id = flags.one(RUN);
    let mut run = open(flags)?;
    run.resumed(flags.line.to_vec())?;
    let halt = run.next()?;
    run.kept()?;
    Ok(match halt {
        Stop::Dispatch(order) => order.to_string(),
        Stop::Blocked(block) => blocked(&block)?,
        Stop::Complete => format!("run `{id}` is complete"),
        Stop::Paused(step) => serde_json::json!({ "stopped": { "before": step } }).to_string(),
    })
}

/// Records and checks a dispatched step's result. When the step's check program is no longer the
/// file the run pinned, or the check can't provision its environment, the result is kept
/// unchecked, and the line names the block and the status is `BLOCKED`.
fn submit(flags: &Flags<'_>) -> Exit {
    let step = flags.one(STEP);
    let output = Path::new(flags.one(OUTPUT));
    let spent = units(flags.one(SPENT))?;
    let mut run = open(flags)?;
    let passed = run.submit(step, output, spent, flags.line.to_vec())?;
    let changed = run.record.blocked.as_ref();
    let unchecked = [Cause::CheckBinaryChanged, Cause::Environment];
    if let Some(block) = changed.filter(|block| unchecked.contains(&block.cause)) {
        return Ok((blocked(block)?, BLOCKED));
    }
    let verdict = if passed {
        "passed its check"
    } else {
        "failed its check"
    };
    Ok((format!("step `{step}` {verdict}"), 0))
}

fn supply(flags: &Flags<'_>) -> Result<String, String> {
    let (name, file) = pair(flags.one(INPUT))?;
    let changed = open(flags)?.supply(&name, &file, flags.line.to_vec())?;
    let effect = if changed { "changed" } else { "is unchanged" };
    Ok(format!("input `{name}` {effect}"))
}

fn authorize(flags: &Flags<'_>) -> Result<String, String> {
    let amount = units(flags.one(AMOUNT))?;
    let mut run = open(flags)?;
    run.authorize(amount, flags.line.to_vec())?;
    Ok(serde_json::json!({ "budget": run.record.budget }).to_string())
}

/// Checks each passing step again, or only `--step`'s, with the check programs found now. The
/// line printed is what the record keeps. The status is 0 when every check passed,
/// `SENT_TO_REPAIR` when one failed and its step went to repair, and `BLOCKED` when one failed
/// and its failure transition blocked the run.
fn revalidate(flags: &Flags<'_>) -> Exit {
    let mut run = open(flags)?;
    let (change, sent) = run.revalidate(flags.optional(ONLY), flags.line.to_vec())?;
    let printed = serde_json::to_string(&change).map_err(|error| error.to_string())?;
    let status = match sent.as_deref() {
        None => 0,
        Some(schema::workflow::BLOCKED) => BLOCKED,
        Some(_) => SENT_TO_REPAIR,
    };
    Ok((printed, status))
}

/// Pins each check program to the file found now and lifts a block that waited for it. The
/// line printed is what the record keeps.
fn pin(flags: &Flags<'_>) -> Result<String, String> {
    let change = open(flags)?.pin(flags.line.to_vec())?;
    serde_json::to_string(&change).map_err(|error| error.to_string())
}

fn settle(flags: &Flags<'_>) -> Result<String, String> {
    let mut run = open(flags)?;
    let spent = dispatch::recovered(&run);
    let change = run.settle(spent, flags.line.to_vec())?;
    serde_json::to_string(&change).map_err(|error| error.to_string())
}

fn status(flags: &Flags<'_>) -> Result<String, String> {
    let run = Run::read(Path::new(flags.one(STATE)), flags.one(RUN))?;
    serde_json::to_string_pretty(&run.record).map_err(|error| error.to_string())
}

fn act(flags: &Flags<'_>) -> Result<String, String> {
    let (by, action) = (flags.one(BY), flags.one(ACTION));
    let (reason, commit) = (flags.one(REASON), flags.one(COMMIT));
    let supersedes: Vec<&str> = flags.all(SUPERSEDES).collect();
    let line = flags.line.to_vec();
    let action = open(flags)?.act(by, action, reason, commit, &supersedes, line)?;
    Ok(serde_json::json!({ "action": action }).to_string())
}

fn summary(flags: &Flags<'_>) -> Result<String, String> {
    Ok(Run::read(Path::new(flags.one(STATE)), flags.one(RUN))?.summary())
}

/// One row for each run in the state directory, as a Markdown table or, with `--json`, as JSON.
fn runs(flags: &Flags<'_>) -> Result<String, String> {
    runs_report::report(Path::new(flags.one(STATE)), flags.given(JSON))
}

/// Creates the repository a run's agents work in, as [`crate::isolate`] describes.
fn isolate(flags: &Flags<'_>) -> Result<String, String> {
    let (source, base) = (Path::new(flags.one(SOURCE)), flags.one(BASE));
    let (branch, dir) = (flags.one(BRANCH), Path::new(flags.one(DIR)));
    let id = crate::isolate::isolate(source, base, branch, dir)?;
    Ok(format!(
        "`{}` holds {id} and its history, on branch `{branch}`",
        dir.display()
    ))
}

/// Flag and value pairs admitted by the command, and the whole command line, which the record
/// keeps for each command that starts, resumes, or changes a run.
#[derive(Debug)]
struct Flags<'a> {
    pairs: Vec<(&'static str, &'a str)>,
    line: &'a [String],
}

impl<'a> Flags<'a> {
    fn parse(args: &'a [String], options: &[FlagSpec], line: &'a [String]) -> Option<Self> {
        let mut pairs = Vec::new();
        let mut rest = args.iter();
        while let Some(name) = rest.next() {
            let option = options.iter().find(|option| option.name == name)?;
            if option.arity != Arity::Repeated && pairs.iter().any(|(name, _)| *name == option.name)
            {
                return None;
            }
            let value = if option.arity == Arity::Switch {
                ""
            } else {
                rest.next()?.as_str()
            };
            pairs.push((option.name, value));
        }
        options
            .iter()
            .all(|option| {
                option.arity != Arity::Required
                    || pairs.iter().any(|(name, _)| *name == option.name)
            })
            .then_some(Self { pairs, line })
    }

    fn one(&self, option: FlagSpec) -> &str {
        self.optional(option).expect("parsed required option")
    }

    fn optional(&self, option: FlagSpec) -> Option<&str> {
        self.all(option).next()
    }

    /// Whether a switch was given.
    fn given(&self, option: FlagSpec) -> bool {
        self.all(option).next().is_some()
    }

    fn all(&self, option: FlagSpec) -> impl Iterator<Item = &str> {
        self.pairs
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
