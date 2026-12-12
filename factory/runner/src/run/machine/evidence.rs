//! The run's evidence for a reviewer: the commands that started and resumed it, the state it
//! ended in, and each action taken after it ended with the commit that action produced.
use super::Run;
use crate::run::record::{Cause, Ending, Followup, Invocation, Record, Status};
use std::{
    env,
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
        let begun = record
            .invocations
            .first()
            .is_some_and(|first| starts(&first.command));
        let (first, rest) = record.invocations.split_at(usize::from(begun));
        if !first.is_empty() {
            commands(&mut text, "Started with:", first);
        }
        if !rest.is_empty() {
            commands(&mut text, "Resumed with:", rest);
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
            (_, Ending::NotFinished) => {
                let _ = writeln!(
                    text,
                    "Terminal state: not finished at step `{}`. No work is pending, and the run continues when the runner runs it again.\n",
                    record.current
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
/// working on it once the runner has exited: with work pending it was interrupted, and without,
/// it was started or paused and is not finished.
pub(crate) fn ending(record: &Record) -> Ending {
    match (
        record.status,
        record.blocked.as_ref().map(|block| block.cause),
    ) {
        (Status::Complete, _) => Ending::Completed,
        (Status::Blocked, Some(Cause::Attempts)) => Ending::Failed,
        // A passing step routed to `blocked` stopped the run by design; it did not fail.
        (Status::Blocked, Some(Cause::FailureTransition))
            if record.transitions.last().is_some_and(|last| !last.passed) =>
        {
            Ending::Failed
        }
        (Status::Blocked, Some(Cause::Spending)) => Ending::StoppedOverBudget,
        (Status::Blocked, _) => Ending::Blocked,
        (Status::Running, _) if record.pending.is_some() => Ending::Interrupted,
        (Status::Running, _) => Ending::NotFinished,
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
        Ending::NotFinished => ("not finished", "was not finished"),
    }
}

/// The cause as the record spells it.
fn cause(cause: Cause) -> String {
    serde_json::to_value(cause)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Whether `command` started the run: `start`, or a `run` that names the workflow before the
/// dispatch program. Any other command resumed it.
fn starts(command: &[String]) -> bool {
    let own = &command[..command
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(command.len())];
    own.get(1).is_some_and(|name| {
        name == "start" || (name == "run" && own.iter().any(|arg| arg == "--workflow"))
    })
}

/// Each command as a reviewer reads it. A pull request description is public, so the program is
/// shown by its name, a path under the home directory starts with `~`, and the arguments after
/// the dispatch program, which can hold a token, are counted and not shown.
fn commands(text: &mut String, title: &str, invocations: &[Invocation]) {
    let home = env::home_dir().and_then(|home| home.to_str().map(str::to_owned));
    let home = home.filter(|home| home.trim_end_matches(['/', '\\']).len() > 1);
    let _ = writeln!(text, "{title}\n\n```text");
    for invocation in invocations {
        let command = &invocation.command;
        let end = command
            .iter()
            .position(|arg| arg == "--")
            .map_or(command.len(), |split| (split + 2).min(command.len()));
        let mut line: Vec<String> = command[..end]
            .iter()
            .enumerate()
            .map(|(index, arg)| match (index, &home) {
                (0, _) => quoted(&program(arg)),
                (_, Some(home)) => quoted(&homed(arg, home)),
                (_, None) => quoted(arg),
            })
            .collect();
        match command.len() - end {
            0 => {}
            1 => line.push("(1 argument not shown)".to_owned()),
            hidden => line.push(format!("({hidden} arguments not shown)")),
        }
        let _ = writeln!(text, "{}", line.join(" "));
    }
    text.push_str("```\n\n");
}

/// The program's name without its directory or extension, such as `runner`.
fn program(arg: &str) -> String {
    Path::new(arg)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(arg)
        .to_owned()
}

/// `arg` with each `home` that begins a path replaced by `~`. A longer name that only starts
/// the same way, such as a sibling directory, stays as written.
fn homed(arg: &str, home: &str) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    let mut shown = String::new();
    let mut rest = arg;
    while let Some(at) = rest.find(home) {
        let after = &rest[at + home.len()..];
        let whole = after.is_empty() || after.starts_with(['/', '\\']);
        shown.push_str(&rest[..at]);
        shown.push_str(if whole { "~" } else { home });
        rest = after;
    }
    shown.push_str(rest);
    shown
}

/// An argument for one line of code: in double quotes when it is empty or has whitespace, a
/// quote, or a control character, with a backslash before each quote and backslash inside, and
/// a line break, tab, or other control character spelled out, so it can't end the line.
fn quoted(arg: &str) -> String {
    let plain = !arg.is_empty()
        && !arg
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c.is_control());
    if plain {
        return arg.to_owned();
    }
    let mut text = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '\\' => {
                text.push('\\');
                text.push(c);
            }
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            c if c.is_control() || (c.is_whitespace() && c != ' ') => {
                let _ = write!(text, "\\u{{{:x}}}", u32::from(c));
            }
            c => text.push(c),
        }
    }
    text.push('"');
    text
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

#[cfg(test)]
mod tests {
    use super::*;

    /// An argument with a backtick, a pipe, a quote, and blank lines stays on its command's one
    /// line, so it can't close the code block or add Markdown to the pull request description.
    #[test]
    fn awkward_arguments_stay_on_one_line() {
        let command = ["runner", "start", "a `b` | \"c\"\n\n# Heading", "", "x\\y"];
        let invocation = Invocation {
            command: command.iter().map(|arg| (*arg).to_owned()).collect(),
        };
        let mut text = String::new();
        commands(&mut text, "Started with:", &[invocation]);
        let line = "runner start \"a `b` | \\\"c\\\"\\n\\n# Heading\" \"\" x\\y\n";
        assert_eq!(text, format!("Started with:\n\n```text\n{line}```\n\n"));
    }
}
