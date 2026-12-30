//! A run's evidence for a reviewer, in the parts `runner summary` prints.
//!
//! The parts are the heading, each command that started, resumed, or changed the run, the state
//! it ended in, each report a step's check made, and each action taken after it ended with the
//! commit that action produced and any earlier commits it replaced.
use crate::{
    run::{
        machine::{check_id, ending},
        record::{Cause, Change, Ending, Followup, Invocation, Recheck, Record, Status, Store},
    },
    schema::workflow::BLOCKED,
};
use paths::{Roots, owners};
use std::{fmt::Write as _, path::Path};

mod paths;

/// The line the summary prints when the run keeps no actions after it ended.
pub const NO_ACTIONS: &str = "Actions after the run ended: none.";

/// What the summary shows in place of the run's state directory.
pub const STATE: &str = "STATE";

/// What the summary shows in place of the run's working directory.
pub const WORKDIR: &str = "WORKDIR";

/// What the summary shows in place of any other absolute path.
pub const PLACEHOLDER: &str = "<path>";

/// A run's evidence, read from the newest version of its record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    /// The run's ID.
    pub run: String,
    /// The record version the evidence comes from.
    pub version: u64,
    /// The state the run is in, as the summary names it: `completed`, `abandoned`, `failed`,
    /// `stopped over budget`, `blocked`, `interrupted`, or `not finished`.
    pub state: &'static str,
    /// The step a run still marked running is at: the one it had started, or else its current
    /// step. `None` once the run completed or was blocked.
    pub running: Option<String>,
    /// The heading the run's evidence starts with.
    pub heading: String,
    /// Each command in the order it ran, as its numbered list item: what it did and when, then
    /// the command as inline code, and under `revalidate`, a line for each step it checked
    /// again and for the steps it sent back to pending.
    pub commands: Vec<String>,
    /// The line that states the run's terminal state.
    pub terminal: String,
    /// Each report a step's check made for the pull request, such as a test that failed once and
    /// passed when run again, as its list item: the step, the attempt, and the report.
    pub reports: Vec<String>,
    /// Each action taken after the run ended, in the order it was taken.
    pub actions: Vec<Action>,
}

/// An action taken after the run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// The action as its numbered list item, ending with any commits it replaced and then its
    /// commit.
    pub item: String,
    /// The full ID of the commit the action produced.
    pub commit: String,
    /// The later actions that replaced this action's commit, by position in the list.
    pub replacements: Vec<usize>,
}

/// Reads the evidence of run `run` from the newest version of its record in the state
/// directory `state`.
///
/// # Errors
///
/// When `run` isn't a valid run ID, or the run's record can't be read.
pub fn read(state: &Path, run: &str) -> Result<Evidence, String> {
    check_id(run)?;
    let (version, record) = Store::open(state, run)?.load()?;
    Ok(Evidence::of(version, &record))
}

impl Evidence {
    /// The evidence of `record`, version `version` of the run's record.
    pub(crate) fn of(version: u64, record: &Record) -> Self {
        let roots = Roots::of(record);
        let ended = ending(record);
        let (state, _) = words(ended);
        let running = (record.status == Status::Running).then(|| {
            record
                .pending
                .as_ref()
                .map_or(&record.current, |pending| &pending.step)
                .clone()
        });
        Self {
            run: record.run.clone(),
            version,
            state,
            heading: format!("### Workflow run `{}`", record.run),
            commands: record
                .invocations
                .iter()
                .enumerate()
                .map(|(number, invocation)| command(number, invocation, &roots))
                .collect(),
            terminal: terminal(record, ended, running.as_deref()),
            running,
            reports: record
                .results
                .iter()
                .flat_map(|result| {
                    result.reports.iter().map(|report| {
                        format!(
                            "- `{}`, attempt {}: {}",
                            result.step,
                            result.attempt,
                            flat(report)
                        )
                    })
                })
                .collect(),
            actions: record
                .actions
                .iter()
                .enumerate()
                .map(|(number, action)| Action {
                    item: item(number, action),
                    commit: action.commit.clone(),
                    replacements: (number + 1..record.actions.len())
                        .filter(|&later| record.actions[later].supersedes.contains(&action.commit))
                        .collect(),
                })
                .collect(),
        }
    }

    /// The evidence in Markdown that can go into a pull request description, as `runner
    /// summary` prints it.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut text = format!("{}\n\n", self.heading);
        if !self.commands.is_empty() {
            text.push_str("Commands, in the order they ran:\n\n");
            for command in &self.commands {
                let _ = writeln!(text, "{command}");
            }
            text.push('\n');
        }
        let _ = write!(text, "{}\n\n", self.terminal);
        if !self.reports.is_empty() {
            text.push_str("Reported by the run's checks:\n\n");
            for report in &self.reports {
                let _ = writeln!(text, "{report}");
            }
            text.push('\n');
        }
        if self.actions.is_empty() {
            text.push_str(NO_ACTIONS);
            return text;
        }
        text.push_str("Actions after the run ended:\n");
        for action in &self.actions {
            let _ = write!(text, "\n{}", action.item);
        }
        text
    }
}

/// The line that states the run's terminal state, `ended`. `running` is the step a run still
/// marked running is at.
fn terminal(record: &Record, ended: Ending, running: Option<&str>) -> String {
    let (state, _) = words(ended);
    match (&record.blocked, ended, running) {
        (Some(block), Ending::Failed | Ending::StoppedOverBudget | Ending::Blocked, _) => format!(
            "Terminal state: {state} at step `{}` (`{}`). The run continues after {}.",
            block.step,
            cause(block.cause),
            block.resume_when
        ),
        (_, Ending::Interrupted, Some(step)) => format!(
            "Terminal state: interrupted at step `{step}`. The runner stopped with that step's work pending, and the run continues from that step when the runner runs it again."
        ),
        (_, Ending::NotFinished, Some(step)) => format!(
            "Terminal state: not finished at step `{step}`. No work is pending, and the run continues when the runner runs it again."
        ),
        _ => format!("Terminal state: {state}."),
    }
}

/// The state's name, and how it reads after "the run".
fn words(ending: Ending) -> (&'static str, &'static str) {
    match ending {
        Ending::Completed => ("completed", "completed"),
        Ending::Abandoned => ("abandoned", "was abandoned"),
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

/// Command `number` as its list item. A pull request description is public, so the program is
/// shown by its name, and the rest of the line as [`line`] gives it.
fn command(number: usize, invocation: &Invocation, roots: &Roots) -> String {
    let at = invocation
        .at
        .as_ref()
        .map(|at| format!(" at {at}"))
        .unwrap_or_default();
    let mut item = format!(
        "{}. {}{at}:\n   {}",
        number + 1,
        did(&invocation.command, invocation.changed.as_ref()),
        code(&line(&invocation.command, roots)),
    );
    if let Some(Change::Revalidate { steps, reset }) = &invocation.changed {
        rechecks(&mut item, steps, reset, roots);
    }
    item
}

/// A recorded command line as the summary shows it: the program by its name, the value of
/// `--state` as [`STATE`], the value of `--workdir` as [`WORKDIR`], and each other argument as
/// [`Roots::shown`] gives it. The arguments after the dispatch program, which can hold a token,
/// are counted and not shown.
fn line(command: &[String], roots: &Roots) -> String {
    let owners = owners(command);
    let end = command
        .iter()
        .position(|arg| arg == "--")
        .map_or(command.len(), |split| (split + 2).min(command.len()));
    let mut shown: Vec<String> = command[..end]
        .iter()
        .zip(owners)
        .enumerate()
        .map(|(index, (arg, owner))| match (index, owner) {
            (0, _) => quoted(&program(arg)),
            (_, Some("--state")) => STATE.to_owned(),
            (_, Some("--workdir")) => WORKDIR.to_owned(),
            _ => quoted(&roots.shown(arg)),
        })
        .collect();
    match command.len() - end {
        0 => {}
        1 => shown.push("(1 argument not shown)".to_owned()),
        hidden => shown.push(format!("({hidden} arguments not shown)")),
    }
    shown.join(" ")
}

/// One line for each step `revalidate` checked, naming the check program's file and its
/// SHA-256, then the steps that went back to pending.
fn rechecks(item: &mut String, steps: &[Recheck], reset: &[String], roots: &Roots) {
    for recheck in steps {
        let path = roots.shown(&recheck.check.path.display().to_string());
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

/// Action `number` as its list item, with the commits it replaced and the commit it produced.
fn item(number: usize, action: &Followup) -> String {
    let (_, after) = words(action.after);
    let supersedes = if action.supersedes.is_empty() {
        String::new()
    } else {
        format!("\n   - Supersedes: {}", action.supersedes.join(", "))
    };
    format!(
        "{}. {}, after the run {after}:\n   - Action: {}\n   - Why: {}{supersedes}\n   - Commit: {}",
        number + 1,
        flat(&action.by),
        flat(&action.action),
        flat(&action.reason),
        action.commit,
    )
}

/// What a command did: `start`, or a `run` that names the workflow, started the run, and any
/// other command without a change resumed it.
fn did(command: &[String], changed: Option<&Change>) -> String {
    match changed {
        None if starts(command) => "Started the run".to_owned(),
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
        Some(Change::Submitted {
            step,
            attempt,
            spent,
        }) => format!("Submitted attempt {attempt} of step `{step}`, reporting {spent} units"),
        Some(Change::Acted { action }) => format!("Recorded action {action}"),
        Some(Change::Revalidate { steps, .. }) if steps.len() == 1 => {
            "Checked 1 passing step again".to_owned()
        }
        Some(Change::Revalidate { steps, .. }) => {
            format!("Checked {} passing steps again", steps.len())
        }
        Some(Change::Restore { record, step, .. }) => {
            format!("Restored the run from record version {record}, back to step `{step}`")
        }
        Some(other @ Change::Other(_)) => {
            format!(
                "Recorded a change of kind `{}` that this runner doesn't describe",
                other.kind()
            )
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

/// Whether `command` started the run: `start`, or a `run` that names the workflow before the
/// dispatch program.
fn starts(command: &[String]) -> bool {
    let own = &command[..command
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(command.len())];
    own.get(1).is_some_and(|name| {
        name == "start" || (name == "run" && own.iter().any(|arg| arg == "--workflow"))
    })
}

/// The program's name without its directory or final extension. An ASCII drive prefix takes
/// precedence. A leading `/`, `./`, or `../` makes only `/` a separator; other paths can use
/// either separator so an unprefixed Windows path such as `tools\runner.exe` still works.
fn program(arg: &str) -> String {
    let name = match arg.as_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => {
            let path = &arg[2..];
            path.rsplit(['/', '\\']).next().unwrap_or(path)
        }
        _ if arg.starts_with('/') || arg.starts_with("./") || arg.starts_with("../") => {
            arg.rsplit('/').next().unwrap_or(arg)
        }
        _ => arg.rsplit(['/', '\\']).next().unwrap_or(arg),
    };
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() && name != ".." => stem,
        _ => name,
    }
    .to_owned()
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

#[cfg(test)]
mod tests {
    use super::{Invocation, Roots, code, command, line, quoted};

    fn rendered(args: &[&str]) -> String {
        let invocation = Invocation {
            command: args.iter().map(|arg| (*arg).to_owned()).collect(),
            at: None,
            changed: None,
        };
        command(0, &invocation, &Roots::default())
    }

    /// An argument with a backtick, a pipe, a quote, and blank lines stays on its command's one
    /// line, so it can't end the code span or add Markdown to the pull request description.
    #[test]
    fn awkward_arguments_stay_on_one_line() {
        let text = rendered(&["runner", "start", "a `b` | \"c\"\n\n# Heading", "", "x\\y"]);
        let line = "``runner start \"a `b` | \\\"c\\\"\\n\\n# Heading\" \"\" x\\y``";
        assert!(text.contains(line), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
    }

    /// The first command of a record from before `start` and `run --workflow` were told apart
    /// may be a resumption, so only those two commands are labeled as starting the run.
    #[test]
    fn only_start_and_run_with_a_workflow_start_the_run() {
        let resumed = rendered(&["runner", "run", "--run", "r", "--", "pwsh"]);
        assert!(resumed.contains("1. Resumed the run"), "{resumed}");
        let started = rendered(&["runner", "run", "--workflow", "f.yaml", "--", "pwsh"]);
        assert!(started.contains("1. Started the run"), "{started}");
        let started = rendered(&["runner", "start", "--workflow", "f.yaml"]);
        assert!(started.contains("1. Started the run"), "{started}");
    }

    /// A summary can be printed on a different platform from the one that recorded the command.
    #[test]
    fn recorded_program_names_are_portable() {
        for (path, name) in [
            ("runner", "runner"),
            ("./tools/runner.exe", "runner"),
            ("/build/tools/run jobs.v2.exe", "\"run jobs.v2\""),
            (r"D:\build\tools\runner.exe", "runner"),
            (r"tools\run jobs.v2.exe", "\"run jobs.v2\""),
        ] {
            assert_rendered_program(path, name);
        }
    }

    #[test]
    fn recorded_drive_relative_program_omits_the_drive() {
        assert_rendered_program("D:runner.exe", "runner");
    }

    #[test]
    fn recorded_unix_program_keeps_a_literal_backslash() {
        assert_rendered_program(r"/example/bin/run\jobs.exe", r"run\jobs");
    }

    fn assert_rendered_program(path: &str, name: &str) {
        let text = rendered(&[
            path,
            "run",
            "--state",
            "data",
            "--workdir",
            ".",
            "--",
            "dispatch",
            "one",
            "two",
        ]);
        let args = "run --state STATE --workdir WORKDIR -- dispatch (2 arguments not shown)";
        assert_eq!(
            text,
            format!("1. Resumed the run:\n   `{name} {args}`"),
            "{path}"
        );
    }

    /// Arguments forwarded to the dispatch program, such as a token, are counted, not shown.
    #[test]
    fn forwarded_arguments_are_not_shown() {
        let text = rendered(&["runner", "run", "--", "pwsh", "-token", "SECRET"]);
        assert!(!text.contains("SECRET"), "{text}");
        assert!(text.contains("-- pwsh (2 arguments not shown)"), "{text}");
    }

    /// Inline code uses a fence longer than any backtick run inside it, and pads text that
    /// starts or ends with a backtick.
    #[test]
    fn code_fences_outlast_backticks_inside() {
        assert_eq!(code("runner run"), "`runner run`");
        assert_eq!(code("a `b` c"), "``a `b` c``");
        assert_eq!(code("`a``"), "``` `a`` ```");
    }

    /// The value of the runner's own `--state` and `--workdir` shows by role, even when it is
    /// relative. After `--`, the dispatch program's arguments, even one named `--state`, are counted and\n    /// not shown.
    #[test]
    fn state_and_workdir_values_show_by_role() {
        let command: Vec<String> = [
            "/home/operator/src/double/target/release/runner",
            "run",
            "--state",
            "state",
            "--run",
            "r",
            "--workdir",
            ".",
            "--",
            "/usr/local/bin/dispatch",
            "--state",
            "/srv/elsewhere",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            line(&command, &Roots::default()),
            "runner run --state STATE --run r --workdir WORKDIR -- <path> (2 arguments not shown)"
        );
    }

    /// An empty argument or one with whitespace is quoted; others aren't.
    #[test]
    fn arguments_with_whitespace_are_quoted() {
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("a\tb"), "\"a\\tb\"");
        assert_eq!(quoted("--run"), "--run");
    }
}
