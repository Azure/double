//! The fixer's command line.
use std::path::{Path, PathBuf};

pub(crate) const USAGE: &str = "usage: pr-fix watch --state DIR [--skip NUMBER]... [--budget CENTS] [--timeout MINUTES] [--runs COUNT] [--dry-run] [--once] [--interval SECONDS] -- AGENT [ARG]...";

/// The shortest `--interval`, so the fixer doesn't call GitHub in a tight loop.
const SHORTEST: u64 = 30;

/// The agent programs the fixer knows how to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Copilot,
    Claude,
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) state: PathBuf,
    /// Pull requests the fixer leaves alone.
    pub(crate) skip: Vec<u64>,
    /// The most one agent run may spend, in US cents, which is also Copilot's AI credits.
    pub(crate) budget: u64,
    /// The minutes after which the fixer stops an agent run.
    pub(crate) timeout: u64,
    /// The most agent runs on one pull request since a person's latest activity on it.
    pub(crate) runs: usize,
    /// Log the reruns and fixes without starting them.
    pub(crate) dry_run: bool,
    pub(crate) once: bool,
    pub(crate) interval: u64,
    pub(crate) kind: Kind,
    /// The agent program and its arguments.
    pub(crate) agent: Vec<String>,
}

/// Parses the arguments after the program's name.
pub(crate) fn parse(args: &[String]) -> Result<Options, String> {
    let Some(split) = args.iter().position(|arg| arg == "--") else {
        return Err("the agent program's arguments after `--` are missing".to_owned());
    };
    let agent = args[split + 1..].to_vec();
    let kind = match agent
        .first()
        .and_then(|program| Path::new(program).file_stem())
        .and_then(|stem| stem.to_str())
    {
        Some("copilot") => Kind::Copilot,
        Some("claude") => Kind::Claude,
        _ => return Err("name the agent after `--`: `copilot` or `claude`".to_owned()),
    };
    let mut args = args[..split].iter();
    if args.next().map(String::as_str) != Some("watch") {
        return Err("the command is `watch`".to_owned());
    }
    let mut options = Options {
        state: PathBuf::new(),
        skip: Vec::new(),
        budget: 500,
        timeout: 60,
        runs: 2,
        dry_run: false,
        once: false,
        interval: 300,
        kind,
        agent,
    };
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs a value"))
        };
        match arg.as_str() {
            "--state" => options.state = PathBuf::from(value()?),
            "--skip" => options.skip.push(number(arg, &value()?)?),
            "--budget" => options.budget = number(arg, &value()?)?,
            "--timeout" => options.timeout = positive(arg, &value()?)?,
            "--runs" => {
                options.runs = usize::try_from(number(arg, &value()?)?).unwrap_or(usize::MAX);
            }
            "--dry-run" => options.dry_run = true,
            "--once" => options.once = true,
            "--interval" => {
                options.interval = number(arg, &value()?)?;
                if options.interval < SHORTEST {
                    return Err(format!("`--interval` is at least {SHORTEST} seconds"));
                }
            }
            _ => return Err(format!("`{arg}` isn't an option of `watch`")),
        }
    }
    if options.state.as_os_str().is_empty() {
        return Err("`--state DIR` is missing".to_owned());
    }
    Ok(options)
}

fn number(option: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|error| format!("`{option}` takes a whole number, not `{value}`: {error}"))
}

fn positive(option: &str, value: &str) -> Result<u64, String> {
    match number(option, value)? {
        0 => Err(format!("`{option}` is at least 1")),
        value => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn watch_takes_its_options_and_the_agent() {
        let options = parse(&args(
            "watch --state s --skip 1129 --skip 7 --budget 200 --timeout 30 --runs 1 --dry-run \
             --once --interval 60 -- claude --model m",
        ))
        .unwrap();
        assert_eq!(options.state, PathBuf::from("s"));
        assert_eq!(options.skip, [1129, 7]);
        assert_eq!((options.budget, options.interval), (200, 60));
        assert_eq!((options.timeout, options.runs), (30, 1));
        assert!(options.dry_run && options.once);
        assert_eq!(options.kind, Kind::Claude);
        assert_eq!(options.agent, ["claude", "--model", "m"]);
        let options = parse(&args("watch --state s -- /usr/bin/copilot")).unwrap();
        assert_eq!((options.kind, options.budget), (Kind::Copilot, 500));
        assert_eq!((options.timeout, options.runs), (60, 2));
        assert!(!options.dry_run && !options.once);
    }

    #[test]
    fn wrong_arguments_are_refused() {
        for line in [
            "watch --state s",
            "watch --state s --",
            "watch --state s -- codex",
            "watch -- copilot",
            "watch --state -- copilot",
            "look --state s -- copilot",
            "watch --state s --skip next -- copilot",
            "watch --state s --interval 29 -- copilot",
            "watch --state s --timeout 0 -- copilot",
            "watch --state s --trust a -- copilot",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }
}
