//! The run's evidence for a reviewer: the commands that started, resumed, and changed it, the
//! state it ended in, and each action taken after it ended with the commit that action produced.
use super::Run;
use crate::{
    run::{
        clock,
        record::{Cause, Change, Ending, Followup, Invocation, Recheck, Record, Status},
    },
    schema::workflow::BLOCKED,
};
use std::{
    env,
    fmt::Write as _,
    path::Path,
    process::{Command, Stdio},
};

/// `command` as the record keeps it, with the time the runner received it.
pub(super) fn invocation(command: Vec<String>, changed: Option<Change>) -> Invocation {
    let at = Some(clock::now());
    Invocation {
        command,
        at,
        changed,
    }
}

impl Run {
    /// Records the command that resumed the run before it takes any step.
    pub(crate) fn resumed(&mut self, command: Vec<String>) -> Result<(), String> {
        self.invoked(command, None)
    }

    /// Records `command` and what it changed, and saves the record.
    pub(super) fn invoked(
        &mut self,
        command: Vec<String>,
        changed: Option<Change>,
    ) -> Result<(), String> {
        self.record.invocations.push(invocation(command, changed));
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
        if !record.invocations.is_empty() {
            commands(&mut text, &record.invocations);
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

/// Each command in the order it ran, with what it did and when, as a reviewer reads it. A pull
/// request description is public, so the program is shown by its name, and a path under the
/// home directory starts with `~`.
fn commands(text: &mut String, invocations: &[Invocation]) {
    let home = env::home_dir().and_then(|home| home.to_str().map(str::to_owned));
    let home = home.filter(|home| home.trim_end_matches(['/', '\\']).len() > 1);
    text.push_str("Commands, in the order they ran:\n\n");
    for (number, invocation) in invocations.iter().enumerate() {
        let line: Vec<String> = invocation
            .command
            .iter()
            .enumerate()
            .map(|(index, arg)| match (index, &home) {
                (0, _) => quoted(&program(arg)),
                (_, Some(home)) => quoted(&homed(arg, home)),
                (_, None) => quoted(arg),
            })
            .collect();
        let at = invocation
            .at
            .as_ref()
            .map(|at| format!(" at {at}"))
            .unwrap_or_default();
        let _ = writeln!(
            text,
            "{}. {}{at}:\n   {}",
            number + 1,
            did(number, invocation.changed.as_ref()),
            code(&line.join(" ")),
        );
        if let Some(Change::Revalidate { steps, reset }) = &invocation.changed {
            rechecks(text, steps, reset, home.as_deref());
        }
    }
    text.push('\n');
}

/// One line for each step `revalidate` checked, naming the check program's file and its
/// SHA-256, then the steps that went back to pending.
fn rechecks(text: &mut String, steps: &[Recheck], reset: &[String], home: Option<&str>) {
    for recheck in steps {
        let path = recheck.check.path.display().to_string();
        let path = home.map_or_else(|| path.clone(), |home| homed(&path, home));
        let verdict = if recheck.passed { "passed" } else { "failed" };
        let sent = match recheck.next.as_deref() {
            None => String::new(),
            Some(BLOCKED) => ", and blocked the run".to_owned(),
            Some(next) => format!(", and went back to `{next}`"),
        };
        let _ = writeln!(
            text,
            "   - `{}`, attempt {}: {verdict} with {} at {}, SHA-256 `{}`{sent}",
            recheck.step,
            recheck.attempt,
            code(&recheck.check.program),
            code(&path),
            recheck.check.sha256,
        );
    }
    if !reset.is_empty() {
        let names: Vec<String> = reset.iter().map(|step| code(step)).collect();
        let _ = writeln!(text, "   - Back to pending: {}", names.join(", "));
    }
}

/// What a command did: the first started the run, and a later one without a change resumed it.
fn did(number: usize, changed: Option<&Change>) -> String {
    match changed {
        None if number == 0 => "Started the run".to_owned(),
        None => "Resumed the run".to_owned(),
        Some(Change::Input {
            name,
            from: None,
            to,
        }) => format!("Supplied input `{name}` as version {to}"),
        Some(Change::Input {
            name,
            from: Some(from),
            to,
        }) if from == to => format!("Supplied input `{name}` unchanged from version {to}"),
        Some(Change::Input {
            name,
            from: Some(from),
            to,
        }) => format!("Changed input `{name}` from version {from} to version {to}"),
        Some(Change::Budget { from, to }) => {
            format!("Raised the spending authorization from {from} to {to} units")
        }
        Some(Change::Settled {
            step,
            attempt,
            spent,
        }) => format!("Settled attempt {attempt} of step `{step}`, charging {spent} units"),
        Some(Change::Revalidate { steps, .. }) if steps.len() == 1 => {
            "Checked 1 passing step again".to_owned()
        }
        Some(Change::Revalidate { steps, .. }) => {
            format!("Checked {} passing steps again", steps.len())
        }
        Some(Change::Pin { checks }) if checks.is_empty() => {
            "Kept every check program's pin".to_owned()
        }
        Some(Change::Pin { checks }) => {
            let pinned: Vec<String> = checks
                .iter()
                .map(|repin| format!("`{}` to SHA-256 `{}`", repin.to.program, repin.to.sha256))
                .collect();
            format!("Pinned {}", pinned.join(", "))
        }
    }
}

/// `text` as Markdown inline code, fenced with more backticks than any run inside it.
fn code(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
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
