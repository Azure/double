//! Starts the pull request watcher with an agent program, as `cargo xtask watch pr-watch`.
//!
//! The task builds the watcher's programs from this checkout and puts their folder first on
//! `PATH`. The watcher then runs unattended in this terminal. It starts the agent program itself
//! for each review, and sets what that agent may use. While it runs, the task removes the
//! checkout's worktrees whose pull request merged, as `cargo xtask worktrees clean` does.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{cargo, package, succeeded, workspace_root, worktrees};

const USAGE: &str = "Usage: cargo xtask watch pr-watch <copilot | claude>";

/// The watcher's program, which is also the word that selects it.
const PROGRAM: &str = "pr-watch";

/// The packages whose programs the watcher runs.
const PACKAGES: [&str; 5] = [
    "factory-pr-watch",
    "factory-pr-dispatch",
    "factory-runner",
    "factory-prompts-check",
    "factory-contribution-review-check",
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

/// Starts the watcher in this terminal and waits until it ends.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong. Returns an error when the checkout isn't on
/// `main`, the build fails, or the watcher can't start or ends with a failure.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    start(parse(args).ok_or(USAGE)?)
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Agent> {
    if args.next()? != PROGRAM {
        return None;
    }
    let agent = match args.next()?.to_str()? {
        "copilot" => Agent::Copilot,
        "claude" => Agent::Claude,
        _ => return None,
    };
    args.next().is_none().then_some(agent)
}

fn start(agent: Agent) -> Result<(), Box<dyn Error>> {
    on_main()?;
    let mut build = Command::new(cargo());
    build.args(["build", "--locked"]);
    for package in PACKAGES {
        build.args(["-p", package]);
    }
    let program = package::run_build(build, PROGRAM)?;
    let folder = program.parent().ok_or("the built program has no folder")?;
    let _cleaner = worktrees::keep_clean(workspace_root());
    let status = Command::new(&program)
        .args(["watch", "--state"])
        .arg(home()?.join(format!("{PROGRAM}-{}", agent.program())))
        .args(["--", agent.program()])
        .current_dir(workspace_root())
        .env("PATH", path_with(folder)?)
        .status()
        .map_err(|error| format!("Could not start {PROGRAM}: {error}."))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{PROGRAM} ended with {status}.").into())
    }
}

/// Fails unless this checkout is on `main`, because the watcher's programs come from its files, and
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
        "{} is on {on}. Start the watcher from a checkout of main, because it runs the programs \
         of the checkout.",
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

#[expect(
    clippy::disallowed_methods,
    reason = "tooling keeps the watcher's state in the home folder of the person who runs it"
)]
fn home() -> Result<PathBuf, Box<dyn Error>> {
    env::home_dir()
        .filter(|home| home.is_absolute())
        .ok_or_else(|| "This account has no home folder.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<Agent> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn a_watcher_and_an_agent_are_required() {
        assert_eq!(parsed(&["pr-watch", "claude"]), Some(Agent::Claude));
        for wrong in [
            &[][..],
            &["pr-watch"],
            &["copilot", "pr-watch"],
            &["pr-watch", "other"],
            &["human-review", "claude"],
            &["pr-watch", "copilot", "extra"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }
}
