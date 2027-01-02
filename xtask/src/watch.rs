//! Starts the pull request watcher, the pull request fixer, or a human review session with an
//! agent program, as `cargo xtask watch pr-watch`, `cargo xtask watch pr-fix`, or
//! `cargo xtask watch human-review`.
//!
//! The task builds the program's packages from this checkout and puts their folder first on
//! `PATH`. The watcher and the fixer then run unattended in this terminal. They start the agent
//! program themselves for each review or fix, and set what that agent may use. While they run, the
//! task removes the checkout's worktrees whose pull request merged, as `cargo xtask worktrees
//! clean` does.
//!
//! A human review session is the agent program itself, which asks the person at this terminal for
//! each decision and runs `human-review` as its skill says. The task sets nothing that the agent
//! may use, and removes no worktrees, because what that prints would break up the agent's screen.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{cache, cargo, package, succeeded, workspace_root, worktrees};

const USAGE: &str =
    "Usage: cargo xtask watch <pr-watch | pr-fix | human-review> <copilot | claude> [OPTION]...";

/// The program that an interactive session runs, instead of a program that runs the agent.
const HUMAN_REVIEW: &str = "human-review";

/// What the agent reads first in a human review session.
const PROMPT: &str = "Walk me through the pull requests that need a human review. Follow the \
                      human-review skill in factory/skills/human-review/SKILL.md of this \
                      checkout. The human-review program is built and on PATH.";

/// Each program the task builds, which is also the word that selects it, and its packages, the
/// program's own first.
const PROGRAMS: [(&str, &[&str]); 3] = [
    (
        "pr-watch",
        &[
            "factory-pr-watch",
            "factory-pr-dispatch",
            "factory-runner",
            "factory-prompts-check",
            "factory-contribution-review-check",
        ],
    ),
    ("pr-fix", &["factory-pr-fix"]),
    (HUMAN_REVIEW, &["factory-human-review"]),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Agent {
    Copilot,
    Claude,
}

impl Agent {
    fn program(self) -> &'static str {
        match self {
            Self::Copilot => "copilot",
            Self::Claude => "claude",
        }
    }
}

/// Starts the program, or the agent program for a human review session, in this terminal and waits
/// until it ends.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong. Returns an error when the checkout isn't on
/// `main`, the build fails, or the program can't start or ends with a failure.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let (program, agent, options) = parse(args).ok_or(USAGE)?;
    start(program, agent, &options)
}

/// The program, the agent, and the options that follow them, which the watcher and the fixer get
/// before `--`, and the agent program gets in a human review session.
fn parse(mut args: impl Iterator<Item = OsString>) -> Option<(usize, Agent, Vec<OsString>)> {
    let word = args.next()?;
    let program = PROGRAMS.iter().position(|(name, _)| word == *name)?;
    let agent = match args.next()?.to_str()? {
        "copilot" => Agent::Copilot,
        "claude" => Agent::Claude,
        _ => return None,
    };
    Some((program, agent, args.collect()))
}

fn start(index: usize, agent: Agent, options: &[OsString]) -> Result<(), Box<dyn Error>> {
    let (name, packages) = PROGRAMS[index];
    on_main()?;
    let state = cache_folder(name)?;
    let mut build = Command::new(cargo());
    build.args(["build", "--locked"]);
    for package in packages {
        build.args(["-p", package]);
    }
    let program = package::run_build(build, name)?;
    let folder = program.parent().ok_or("the built program has no folder")?;
    if name == HUMAN_REVIEW {
        return wait(agent.program(), session(agent, options), folder);
    }
    let _cleaner = worktrees::keep_clean(workspace_root());
    let mut command = Command::new(&program);
    command
        .args(["watch", "--state"])
        .arg(state.join(agent.program()))
        .args(options)
        .args(["--", agent.program()]);
    wait(name, command, folder)
}

/// The agent program with its first prompt, as a session that a person answers.
fn session(agent: Agent, options: &[OsString]) -> Command {
    let mut command = Command::new(agent.program());
    if agent == Agent::Copilot {
        command.arg("--interactive");
    }
    command.arg(PROMPT).args(options);
    command
}

/// Runs `command`, which `name` names in errors, in this checkout with `folder` first on `PATH`.
fn wait(name: &str, mut command: Command, folder: &Path) -> Result<(), Box<dyn Error>> {
    let status = command
        .current_dir(workspace_root())
        .env("PATH", path_with(folder)?)
        .status()
        .map_err(|error| format!("Could not start {name}: {error}."))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{name} ended with {status}.").into())
    }
}

/// Fails unless this checkout is on `main`, because the started programs come from its files, and
/// a pull request's branch could change them. It reads only the branch's name, not whether the
/// checkout has changes of its own.
fn on_main() -> Result<(), Box<dyn Error>> {
    let output = Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(workspace_root())
        .output()?;
    let branch = succeeded(output, "git branch --show-current")?;
    let on = match branch.trim() {
        "main" => return Ok(()),
        "" => "no branch".to_owned(),
        branch => format!("the branch {branch}"),
    };
    Err(format!(
        "{} is on {on}. Run this task from a checkout of main, because it runs the programs of the \
         checkout.",
        workspace_root().display()
    )
    .into())
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn path_with(folder: &Path) -> Result<OsString, Box<dyn Error>> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = [folder.to_owned()].into_iter();
    Ok(env::join_paths(folders.chain(env::split_paths(&path)))?)
}

/// The program's folder in Azure Double's cache folder.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling keeps the program's state in the cache folder of the person who runs it"
)]
fn cache_folder(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    cache::folder(name, env::var_os).ok_or_else(|| {
        "This account has no cache folder. Set XDG_CACHE_HOME to an absolute path.".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<(usize, Agent)> {
        parse(args.iter().map(OsString::from)).map(|(program, agent, _)| (program, agent))
    }

    #[test]
    fn a_program_and_an_agent_are_required() {
        assert_eq!(parsed(&["pr-watch", "claude"]), Some((0, Agent::Claude)));
        assert_eq!(parsed(&["pr-fix", "copilot"]), Some((1, Agent::Copilot)));
        assert_eq!(
            parsed(&["human-review", "claude"]),
            Some((2, Agent::Claude))
        );
        for wrong in [
            &[][..],
            &["pr-watch"],
            &["copilot", "pr-watch"],
            &["pr-watch", "other"],
            &["human-review"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }
}
