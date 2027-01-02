//! Starts one bounded agent run that fixes one pull request with the pr-fix skill.
use crate::classify::Work;
use crate::options::{Kind, Options};
use crate::{clock, tree};
use std::{
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// The GitHub CLI commands an agent run may not use, though the skill names none of them. The
/// skill forbids approving and merging too. Copilot matches a shell rule by the command and its
/// first subcommand only, so it can't refuse `gh pr merge` and still allow `gh pr comment`.
const DENIED: [&str; 6] = ["auth", "api", "secret", "release", "repo", "workflow"];

/// The `gh pr` commands a Claude Code run may not use.
const DENIED_PR: [&str; 2] = ["merge", "review"];

/// How often the fixer checks whether the agent ended.
const POLL: Duration = Duration::from_millis(250);

/// What the agent reads first: the pull request, what it needs, its head, and the skill.
pub(crate) fn prompt(number: u64, work: Work, head: &str) -> String {
    format!(
        "Fix pull request #{number} in Azure/double. The pull request fixer found `{}` at head \
         {head}. Follow the pr-fix skill in factory/skills/pr-fix/SKILL.md of this checkout. \
         Change nothing if the head is no longer {head}.",
        work.name()
    )
}

/// The agent program's arguments: the prompt, no questions, every tool but the denied ones, the
/// spending limit in `cents`, then the arguments from the command line, such as a model.
pub(crate) fn arguments(kind: Kind, extra: &[String], prompt: &str, cents: u64) -> Vec<String> {
    let mut args: Vec<String> = match kind {
        Kind::Copilot => {
            let mut args = vec![
                "-p".into(),
                prompt.into(),
                "--no-ask-user".into(),
                "-s".into(),
                "--disable-client-telemetry".into(),
                "--allow-all-tools".into(),
                "--allow-all-paths".into(),
            ];
            for command in DENIED {
                args.push(format!("--deny-tool=shell(gh {command})"));
            }
            args.extend(["--max-ai-credits".into(), cents.to_string()]);
            args
        }
        Kind::Claude => {
            let mut args = vec![
                "--print".into(),
                prompt.into(),
                "--permission-mode".into(),
                "bypassPermissions".into(),
                "--no-session-persistence".into(),
                "--disallowedTools".into(),
            ];
            args.extend(DENIED_PR.map(|command| format!("Bash(gh pr {command}:*)")));
            args.extend(DENIED.map(|command| format!("Bash(gh {command}:*)")));
            args.extend([
                "--max-budget-usd".into(),
                format!("{}.{:02}", cents / 100, cents % 100),
            ]);
            args
        }
    };
    args.extend(extra.iter().cloned());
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
    command.args(arguments(
        options.kind,
        &options.agent[1..],
        &prompt(number, work, head),
        options.budget,
    ));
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
            let minutes = options.timeout;
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            return Ok(match stopped {
                Ok(_) => format!("a stop after {minutes} {unit}"),
                Err(reason) => format!(
                    "a stop after {minutes} {unit}, though the processes it started may still \
                     run: {reason}"
                ),
            });
        }
        thread::sleep(POLL);
        waited += POLL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_gets_the_prompt_the_limits_and_the_extra_arguments() {
        let extra = ["--model".to_owned(), "m".to_owned()];
        let copilot = arguments(Kind::Copilot, &extra, "go", 250);
        assert_eq!(&copilot[..2], ["-p", "go"]);
        assert!(copilot.contains(&"--deny-tool=shell(gh api)".to_owned()));
        assert!(copilot.contains(&"--deny-tool=shell(gh auth)".to_owned()));
        assert!(copilot.ends_with(&[
            "--max-ai-credits".into(),
            "250".into(),
            "--model".into(),
            "m".into()
        ]));
        let claude = arguments(Kind::Claude, &extra, "go", 205);
        assert_eq!(&claude[..2], ["--print", "go"]);
        for rule in [
            "Bash(gh pr merge:*)",
            "Bash(gh pr review:*)",
            "Bash(gh auth:*)",
        ] {
            assert!(claude.contains(&rule.to_owned()), "{rule}");
        }
        assert!(claude.ends_with(&[
            "--max-budget-usd".into(),
            "2.05".into(),
            "--model".into(),
            "m".into()
        ]));
    }

    #[test]
    fn the_prompt_names_the_work_the_head_and_the_skill() {
        let prompt = prompt(7, Work::FailedCi, "abc");
        for part in [
            "#7",
            "`failed-ci`",
            "head abc",
            "factory/skills/pr-fix/SKILL.md",
        ] {
            assert!(prompt.contains(part), "{part}");
        }
    }
}
