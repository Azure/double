//! The pieces of the evidence `runner summary` prints for a record, rendered exactly as the
//! runner renders them, so the check can look for each piece in a pull request description.

use crate::record::{Cause, Change, Ending, Followup, Invocation, Recheck, Record, Status};
use std::{env, fmt::Write, path::Path};

/// The step a failed check sends the run to when it blocks the run instead of returning it to an
/// earlier step.
const BLOCKED: &str = "blocked";

/// The line the summary prints when the run keeps no actions after it ended.
pub(crate) const NO_ACTIONS: &str = "Actions after the run ended: none.";

/// The heading the run's evidence starts with.
pub(crate) fn heading(record: &Record) -> String {
    format!("### Workflow run `{}`", record.run)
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
pub(crate) fn words(ending: Ending) -> (&'static str, &'static str) {
    match ending {
        Ending::Completed => ("completed", "completed"),
        Ending::Failed => ("failed", "failed"),
        Ending::StoppedOverBudget => ("stopped over budget", "stopped over budget"),
        Ending::Blocked => ("blocked", "was blocked"),
        Ending::Interrupted => ("interrupted", "was interrupted"),
    }
}

/// The line that states the run's terminal state.
pub(crate) fn terminal(record: &Record) -> String {
    let ended = ending(record);
    let (state, _) = words(ended);
    match (&record.blocked, ended) {
        (Some(block), Ending::Failed | Ending::StoppedOverBudget | Ending::Blocked) => format!(
            "Terminal state: {state} at step `{}` (`{}`). The run continues after {}.",
            block.step,
            block.cause.name(),
            block.resume_when
        ),
        (_, Ending::Interrupted) => format!(
            "Terminal state: interrupted at step `{}`. The runner stopped before the run completed or was blocked.",
            step(record)
        ),
        _ => format!("Terminal state: {state}."),
    }
}

/// The step a running run is at: the one it had started, or else its current step.
pub(crate) fn step(record: &Record) -> &str {
    record
        .pending
        .as_ref()
        .map_or(&record.current, |pending| &pending.step)
}

/// Each command as its numbered list item: what it did and when, then the command as inline
/// code. The program is shown by its name, and a path under the home directory starts with `~`.
pub(crate) fn commands(record: &Record) -> Vec<String> {
    let home = env::home_dir().and_then(|home| home.to_str().map(str::to_owned));
    let home = home.filter(|home| home.trim_end_matches(['/', '\\']).len() > 1);
    record
        .invocations
        .iter()
        .enumerate()
        .map(|(number, invocation)| command(number, invocation, home.as_deref()))
        .collect()
}

fn command(number: usize, invocation: &Invocation, home: Option<&str>) -> String {
    let line: Vec<String> = invocation
        .command
        .iter()
        .enumerate()
        .map(|(index, arg)| match (index, home) {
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
    let mut item = format!(
        "{}. {}{at}:\n   {}",
        number + 1,
        did(number, invocation.changed.as_ref()),
        code(&line.join(" ")),
    );
    if let Some(Change::Revalidate { steps, reset }) = &invocation.changed {
        rechecks(&mut item, steps, reset, home);
    }
    item
}

/// One line for each step `revalidate` checked, naming the check program's file and its
/// SHA-256, then the steps that went back to pending.
fn rechecks(item: &mut String, steps: &[Recheck], reset: &[String], home: Option<&str>) {
    for recheck in steps {
        let path = home.map_or_else(
            || recheck.check.path.clone(),
            |home| homed(&recheck.check.path, home),
        );
        let verdict = if recheck.passed { "passed" } else { "failed" };
        let sent = match recheck.next.as_deref() {
            None => String::new(),
            Some(BLOCKED) => ", and blocked the run".to_owned(),
            Some(next) => format!(", and went back to `{next}`"),
        };
        let _ = write!(
            item,
            "\n   - `{}`, attempt {}: {verdict} with {} at {}, SHA-256 `{}`{sent}",
            recheck.step,
            recheck.attempt,
            code(&recheck.check.program),
            code(&path),
            recheck.check.sha256,
        );
    }
    if !reset.is_empty() {
        let names: Vec<String> = reset.iter().map(|step| code(step)).collect();
        let _ = write!(item, "\n   - Back to pending: {}", names.join(", "));
    }
}

/// Each action as its numbered list item, with the commit it produced.
pub(crate) fn actions(record: &Record) -> Vec<String> {
    record
        .actions
        .iter()
        .enumerate()
        .map(|(number, action)| item(number, action))
        .collect()
}

fn item(number: usize, action: &Followup) -> String {
    let (_, after) = words(action.after);
    format!(
        "{}. {}, after the run {after}:\n   - Action: {}\n   - Why: {}\n   - Commit: {}",
        number + 1,
        flat(&action.by),
        flat(&action.action),
        flat(&action.reason),
        action.commit,
    )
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

#[cfg(test)]
mod tests {
    use super::{code, homed, quoted};

    /// Inline code uses a fence longer than any backtick run inside it, and pads text that
    /// starts or ends with a backtick.
    #[test]
    fn code_fences_outlast_backticks_inside() {
        assert_eq!(code("runner run"), "`runner run`");
        assert_eq!(code("a `b` c"), "``a `b` c``");
        assert_eq!(code("`a``"), "``` `a`` ```");
    }

    /// Only the home directory itself, or a path under it, becomes `~`.
    #[test]
    fn only_whole_home_paths_become_tilde() {
        let home = "/home/operator/";
        assert_eq!(homed("/home/operator", home), "~");
        assert_eq!(homed("/home/operator/bin/x", home), "~/bin/x");
        assert_eq!(homed("x=/home/operator\\a", home), "x=~\\a");
        assert_eq!(homed("/home/operator2/bin", home), "/home/operator2/bin");
    }

    /// An empty argument or one with whitespace is quoted; others aren't.
    #[test]
    fn arguments_with_whitespace_are_quoted() {
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("a\tb"), "\"a\tb\"");
        assert_eq!(quoted("--run"), "--run");
    }
}
