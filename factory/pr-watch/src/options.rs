//! The watcher's command line.
use std::path::PathBuf;

pub(crate) const USAGE: &str = "usage: pr-watch review NUMBER --state DIR [--source URL] [--trusted-branch BRANCH] [--trust LOGIN]... [--dry-run] -- AGENT [ARG]...";

/// The branch whose workflow, prompt, agent, and checks the watcher runs by default.
const TRUSTED_BRANCH: &str = "main";

/// Where the watcher fetches pull requests from by default.
const SOURCE: &str = "https://github.com/Azure/double.git";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) command: Command,
    pub(crate) state: PathBuf,
    pub(crate) source: String,
    /// The branch the run's repository comes from, whatever branch the pull request merges into.
    pub(crate) trusted_branch: String,
    /// Logins whose markers the watcher reads whatever their association with the repository.
    pub(crate) trust: Vec<String>,
    pub(crate) dry_run: bool,
    /// The agent program and its arguments, which go to `agent-dispatch`.
    pub(crate) agent: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Review(u64),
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
        _ => return Err("the command is `review`".to_owned()),
    };
    let mut options = Options {
        command,
        state: PathBuf::new(),
        source: SOURCE.to_owned(),
        trusted_branch: TRUSTED_BRANCH.to_owned(),
        trust: Vec::new(),
        dry_run: false,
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
            "--source" => options.source = value()?,
            "--trusted-branch" => options.trusted_branch = value()?,
            "--trust" => options.trust.push(value()?),
            "--dry-run" => options.dry_run = true,

            _ => return Err(format!("`{arg}` isn't an option of this command")),
        }
    }
    if options.state.as_os_str().is_empty() {
        return Err("`--state DIR` is missing".to_owned());
    }
    Ok(options)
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
            "review 12 --state s --dry-run --trust a --trust b -- copilot --allow-tool=write",
        ))
        .unwrap();
        assert_eq!(options.command, Command::Review(12));
        assert_eq!(options.state, PathBuf::from("s"));
        assert!(options.dry_run);
        assert_eq!(options.trust, ["a", "b"]);
        assert_eq!(options.agent, ["copilot", "--allow-tool=write"]);
        assert_eq!(options.source, SOURCE);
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
            "review 12 --state -- copilot",
            "watch --state s -- copilot",
            "look --state s -- copilot",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }
}
