//! Starts one bounded agent run that fixes one pull request with the pr-fix skill.
//!
//! The run starts with the runner's options for a call that nobody watches, from `call.rs`, and
//! may spend [`BUDGET`]. It gets only shell commands and file changes, and none of the agent
//! program's MCP servers. Copilot may write in this checkout and in every folder in its parent
//! folder, and gets no other tool. Claude Code gets only its tools that read, search, change files,
//! and run commands, asks for no approval, and reaches every file the account can.
use crate::classify::Work;
use crate::options::{Kind, Options};
use crate::{call, clock, minutes, tree};
use std::{
    ffi::OsString,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// The most one agent run may spend, in US cents, which are also Copilot's AI credits.
const BUDGET: u64 = 500;
const _: () = assert!(BUDGET >= call::MINIMUM, "Copilot refuses a lower limit");

/// Copilot's tools: shell commands and file changes, in this checkout's folder and the whole
/// parent folder that `--add-dir=..` opens, sibling worktrees and every other folder there,
/// without its built-in MCP servers. It refuses every other tool, because a
/// run that nobody watches can't approve one.
const COPILOT: [&str; 4] = [
    "--allow-tool=shell",
    "--allow-tool=write",
    "--add-dir=..",
    "--disable-builtin-mcps",
];

/// Claude Code's tools, which [`call::claude`] keeps from every MCP server.
const CLAUDE: [&str; 4] = [
    "--tools",
    "Read,Glob,Grep,Edit,Write,Bash",
    "--permission-mode",
    "bypassPermissions",
];

/// The GitHub CLI commands an agent run may not use, though the skill names none of them. The
/// skill forbids approving and merging too. Copilot matches a shell rule by the command and its
/// first subcommand only, so it can't refuse `gh pr merge` and still allow `gh pr comment`.
const DENIED: [&str; 6] = ["auth", "api", "secret", "release", "repo", "workflow"];

/// How often the fixer checks whether the agent ended.
const POLL: Duration = Duration::from_millis(250);

/// What the agent reads first: the pull request, what it needs, its head, and the skill.
fn prompt(number: u64, work: Work, head: &str) -> String {
    format!(
        "Fix pull request #{number} in Azure/double. The pull request fixer found `{}` at head \
         {head}. Follow the pr-fix skill in factory/skills/pr-fix/SKILL.md of this checkout. \
         Change nothing if the head is no longer {head}.",
        work.name()
    )
}

/// The agent program's arguments, then the arguments from the command line, such as a model.
fn arguments(options: &Options, prompt: String) -> Vec<OsString> {
    let mut args = match options.kind {
        Kind::Copilot => {
            let mut args = call::copilot(prompt, BUDGET);
            args.extend(COPILOT.map(OsString::from));
            args.extend(DENIED.map(|command| format!("--deny-tool=shell(gh {command})").into()));
            args
        }
        Kind::Claude => {
            let mut args = vec!["--print".into(), prompt.into()];
            args.extend(call::claude(BUDGET));
            args.extend(CLAUDE.map(OsString::from));
            args.push("--disallowedTools".into());
            args.extend(
                ["pr merge", "pr review"]
                    .iter()
                    .chain(&DENIED)
                    .map(|command| format!("Bash(gh {command}:*)").into()),
            );
            args
        }
    };
    args.extend(options.agent[1..].iter().map(OsString::from));
    args
}

/// Runs the agent for pull request `number` in the fixer's folder, with its output in the
/// fixer's terminal, and returns how it ended. It stops the agent and the processes it started
/// after `--timeout` minutes.
pub(crate) fn fix(
    options: &Options,
    number: u64,
    work: Work,
    head: &str,
) -> Result<String, String> {
    let limit = clock::minutes(options.timeout)?;
    let program = &options.agent[0];
    let mut command = Command::new(program);
    command.args(arguments(options, prompt(number, work, head)));
    command.stdin(Stdio::null());
    tree::contain(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    let mut waited = Duration::ZERO;
    loop {
        let ended = child
            .try_wait()
            .map_err(|error| format!("cannot wait for {program}: {error}"))?;
        if let Some(status) = ended {
            return Ok(status.to_string());
        }
        if waited >= limit {
            let stopped = tree::stop(&mut child)
                .map_err(|error| format!("cannot stop {program}: {error}"))?;
            let after = format!("a stop after {}", minutes(options.timeout));
            return Ok(match stopped {
                Ok(_) => after,
                Err(reason) => {
                    format!("{after}, though the processes it started may still run: {reason}")
                }
            });
        }
        thread::sleep(POLL);
        waited += POLL;
    }
}
