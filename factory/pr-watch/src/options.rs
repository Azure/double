//! The watcher's command line.
use std::path::PathBuf;

pub(crate) const USAGE: &str = "usage: pr-watch review NUMBER --state DIR [--source URL] [--trust LOGIN]... [--dry-run] -- AGENT [ARG]...
       pr-watch watch --state DIR [--source URL] [--trust LOGIN]... [--dry-run] [--once] [--interval SECONDS] [--wait SECONDS] -- AGENT [ARG]...";

/// The shortest `--interval`, so a watcher doesn't call GitHub in a tight loop.
const SHORTEST: u64 = 30;
/// Where the watcher fetches pull requests from by default.
const SOURCE: &str = "https://github.com/Azure/double.git";

/// The options that `agent-dispatch` reads itself, before the agent program's. Each takes a value.
const DISPATCH: [&str; 5] = [
    "--program",
    "--plugin-dir",
    "--cents-per-unit",
    "--model-for",
    "--repair-model",
];
/// The options for the agent program that `agent-dispatch` accepts for an agent that only reads.
/// Each takes a value.
const CHOICES: [&str; 2] = ["--model", "--effort"];

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) command: Command,
    pub(crate) state: PathBuf,
    pub(crate) source: String,
    /// Logins whose markers the watcher reads whatever their association with the repository.
    pub(crate) trust: Vec<String>,
    pub(crate) dry_run: bool,
    pub(crate) once: bool,
    pub(crate) interval: u64,
    pub(crate) wait: u64,
    /// The agent program and its arguments, which go to `agent-dispatch`.
    pub(crate) agent: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Review(u64),
    Watch,
}

/// Parses the arguments after the program's name.
pub(crate) fn parse(args: &[String]) -> Result<Options, String> {
    let (args, agent) = match args.iter().position(|arg| arg == "--") {
        Some(split) => (&args[..split], args[split + 1..].to_vec()),
        None => return Err("the agent program's arguments after `--` are missing".to_owned()),
    };
    if agent.is_empty() {
        return Err("name the agent after `--`, such as `-- copilot`".to_owned());
    }
    accepted(&agent[1..])?;
    let mut args = args.iter();
    let command = match args.next().map(String::as_str) {
        Some("review") => {
            let number = args.next().ok_or("`review` needs a pull request number")?;
            Command::Review(
                number
                    .parse()
                    .map_err(|error| format!("`{number}` isn't a pull request number: {error}"))?,
            )
        }
        Some("watch") => Command::Watch,
        _ => return Err("the command is `review` or `watch`".to_owned()),
    };
    let mut options = Options {
        command,
        state: PathBuf::new(),
        source: SOURCE.to_owned(),
        trust: Vec::new(),
        dry_run: false,
        once: false,
        interval: 120,
        wait: 180,
        agent,
    };
    let watching = options.command == Command::Watch;
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs a value"))
        };
        match arg.as_str() {
            "--state" => options.state = PathBuf::from(value()?),
            "--source" => options.source = value()?,
            "--trust" => options.trust.push(value()?),
            "--dry-run" => options.dry_run = true,
            "--once" if watching => options.once = true,
            "--interval" if watching => {
                options.interval = seconds(arg, &value()?)?;
                if options.interval < SHORTEST {
                    return Err(format!("`--interval` is at least {SHORTEST} seconds"));
                }
            }
            "--wait" if watching => options.wait = seconds(arg, &value()?)?,
            _ => return Err(format!("`{arg}` isn't an option of this command")),
        }
    }
    if options.state.as_os_str().is_empty() {
        return Err("`--state DIR` is missing".to_owned());
    }
    Ok(options)
}

/// Refuses the arguments after the agent program's name that `agent-dispatch` would refuse for
/// the review, which it does only after the watcher claimed a head.
fn accepted(args: &[String]) -> Result<(), String> {
    let mut args = args.iter().peekable();
    while let Some(option) = args.next_if(|arg| DISPATCH.contains(&arg.as_str())) {
        args.next()
            .ok_or_else(|| format!("`{option}` needs a value"))?;
    }
    while let Some(arg) = args.next() {
        let known = match arg.split_once('=') {
            Some((option, _)) => CHOICES.contains(&option),
            None => {
                CHOICES.contains(&arg.as_str())
                    && args.next().is_some_and(|value| !value.starts_with('-'))
            }
        };
        if !known {
            return Err(format!(
                "remove `{arg}`: the review agent only reads and searches files, so the agent program takes only {}, each with a value",
                CHOICES.map(|option| format!("`{option}`")).join(" and ")
            ));
        }
    }
    Ok(())
}

fn seconds(option: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|error| format!("`{option}` takes a number of seconds, not `{value}`: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn review_takes_a_number_the_state_and_the_agent() {
        let options = parse(&args(
            "review 12 --state s --dry-run --trust a --trust b -- copilot --model m",
        ))
        .unwrap();
        assert_eq!(options.command, Command::Review(12));
        assert_eq!(options.state, PathBuf::from("s"));
        assert!(options.dry_run);
        assert_eq!(options.trust, ["a", "b"]);
        assert_eq!(options.agent, ["copilot", "--model", "m"]);
        assert_eq!(options.source, SOURCE);
    }

    #[test]
    fn watch_takes_its_timing() {
        let options = parse(&args(
            "watch --state s --once --interval 60 --wait 0 -- claude",
        ))
        .unwrap();
        assert_eq!(options.command, Command::Watch);
        assert!(options.once);
        assert_eq!((options.interval, options.wait), (60, 0));
    }

    #[test]
    fn wrong_arguments_are_refused() {
        for line in [
            "review 12 --state s",
            "review 12 --state s --",
            "review twelve --state s -- copilot",
            "review 12 -- copilot",
            "review 12 --state s --once -- copilot",
            "review 12 --state s --trust -- copilot",
            "review 12 --state s --trusted-branch feature -- copilot",
            "watch --state s --trusted-branch main -- copilot",
            "watch --state s --interval soon -- copilot",
            "watch --state s --interval 29 -- copilot",
            "watch --state -- copilot",
            "look --state s -- copilot",
            "watch --state s -- copilot --allow-tool=write",
            "watch --state s -- claude --permission-mode auto",
            "watch --state s -- copilot --yolo",
            "watch --state s -- copilot --model m --add-dir /",
            "watch --state s -- claude --tools default",
            "watch --state s -- claude --mcp-config=servers.json",
            "watch --state s -- claude --effort",
            "watch --state s -- claude --model --yolo",
            "watch --state s -- copilot --program",
            "watch --state s -- copilot --model m --program p",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn the_dispatchers_options_and_a_model_and_an_effort_are_accepted() {
        for agent in [
            "copilot",
            "copilot --program p --plugin-dir d --cents-per-unit 5 --model-for reviewer=m --repair-model r",
            "copilot --program p --model m --effort high",
            "claude --effort=high --model=m",
        ] {
            let options = parse(&args(&format!("watch --state s -- {agent}"))).unwrap();
            assert_eq!(options.agent.join(" "), agent);
        }
    }
}
