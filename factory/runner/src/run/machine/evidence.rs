//! The run's evidence for a reviewer: the commands that started and resumed it, the state it
//! ended in, and each action taken after it ended with the commit that action produced.
use super::Run;
use crate::run::record::{Cause, Ending, Followup, Invocation, Record, Status};
use std::{
    fmt::Write as _,
    path::Path,
    process::{Command, Stdio},
};

impl Run {
    /// Records the command that resumed the run before it takes any step.
    pub(crate) fn resumed(&mut self, command: Vec<String>) -> Result<(), String> {
        self.record.invocations.push(Invocation { command });
        self.save()
    }

    /// Adds an action taken after the run ended. `commit` names a commit in the run's working
    /// directory, and the record keeps its full ID. Recorded actions never change.
    pub(crate) fn act(
        &mut self,
        by: &str,
        action: &str,
        reason: &str,
        commit: &str,
    ) -> Result<Followup, String> {
        let parts = [
            ("--by", by),
            ("--action", action),
            ("--reason", reason),
            ("--commit", commit),
        ];
        if let Some((flag, _)) = parts.iter().find(|(_, value)| value.trim().is_empty()) {
            return Err(format!("`{flag}` needs a value that isn't blank"));
        }
        let action = Followup {
            by: by.to_owned(),
            action: action.to_owned(),
            reason: reason.to_owned(),
            commit: resolve(&self.record.workdir, commit)?,
            after: ending(&self.record),
        };
        self.record.actions.push(action.clone());
        self.save()?;
        Ok(action)
    }

    /// The commands, the state the run ended in, and the actions after it ended, in Markdown
    /// that can go into a pull request description.
    pub(crate) fn summary(&self) -> String {
        let record = &self.record;
        let mut text = format!("### Workflow run `{}`\n\n", record.run);
        if let Some((first, rest)) = record.invocations.split_first() {
            commands(&mut text, "Started with:", std::slice::from_ref(first));
            if !rest.is_empty() {
                commands(&mut text, "Resumed with:", rest);
            }
        }
        let ended = ending(record);
        let (state, _) = words(ended);
        match (&record.blocked, ended) {
            (Some(block), Ending::Failed | Ending::StoppedOverBudget | Ending::Blocked) => {
                let cause = cause(block.cause);
                let _ = writeln!(
                    text,
                    "Terminal state: {state} at step `{}` (`{cause}`). The run continues after {}.\n",
                    block.step, block.resume_when
                );
            }
            (_, Ending::Interrupted) => {
                let step = record
                    .pending
                    .as_ref()
                    .map_or(&record.current, |pending| &pending.step);
                let _ = writeln!(
                    text,
                    "Terminal state: interrupted at step `{step}`. The runner stopped before the run completed or was blocked.\n"
                );
            }
            _ => {
                let _ = writeln!(text, "Terminal state: {state}.\n");
            }
        }
        if record.actions.is_empty() {
            text.push_str("Actions after the run ended: none.");
            return text;
        }
        text.push_str("Actions after the run ended:\n");
        for (number, action) in record.actions.iter().enumerate() {
            let (_, after) = words(action.after);
            let _ = write!(
                text,
                "\n{}. {}, after the run {after}:\n   - Action: {}\n   - Why: {}\n   - Commit: {}",
                number + 1,
                flat(&action.by),
                flat(&action.action),
                flat(&action.reason),
                action.commit,
            );
        }
        text
    }
}

/// The state the run is in, as a reviewer reads it. A run still marked running has no runner
/// working on it once the runner has exited, so it was interrupted.
pub(crate) fn ending(record: &Record) -> Ending {
    match (
        record.status,
        record.blocked.as_ref().map(|block| block.cause),
    ) {
        (Status::Complete, _) => Ending::Completed,
        (Status::Blocked, Some(Cause::Attempts | Cause::FailureTransition)) => Ending::Failed,
        (Status::Blocked, Some(Cause::Spending)) => Ending::StoppedOverBudget,
        (Status::Blocked, _) => Ending::Blocked,
        (Status::Running, _) => Ending::Interrupted,
    }
}

/// The state's name, and how it reads after "the run".
fn words(ending: Ending) -> (&'static str, &'static str) {
    match ending {
        Ending::Completed => ("completed", "completed"),
        Ending::Failed => ("failed", "failed"),
        Ending::StoppedOverBudget => ("stopped over budget", "stopped over budget"),
        Ending::Blocked => ("blocked", "was blocked"),
        Ending::Interrupted => ("interrupted", "was interrupted"),
    }
}

/// The cause as the record spells it.
fn cause(cause: Cause) -> String {
    serde_json::to_value(cause)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn commands(text: &mut String, title: &str, invocations: &[Invocation]) {
    let _ = writeln!(text, "{title}\n\n```text");
    for invocation in invocations {
        let line: Vec<String> = invocation.command.iter().map(|arg| quoted(arg)).collect();
        let _ = writeln!(text, "{}", line.join(" "));
    }
    text.push_str("```\n\n");
}

/// An argument as a shell reads it: quoted when it is empty or has whitespace.
fn quoted(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(char::is_whitespace) {
        format!("\"{arg}\"")
    } else {
        arg.to_owned()
    }
}

/// Text on one line, so a list item stays one item.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The full ID of `commit` in `workdir`'s Git repository.
fn resolve(workdir: &Path, commit: &str) -> Result<String, String> {
    let unknown = || format!("`{commit}` is not a commit in `{}`", workdir.display());
    if commit.starts_with('-') {
        return Err(unknown());
    }
    let out = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{commit}^{{commit}}"))
        .current_dir(workdir)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("can't run git in `{}`: {error}", workdir.display()))?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !id.is_empty() {
        Ok(id)
    } else {
        Err(unknown())
    }
}
