//! What the run's evidence is made of: the commands that started, resumed, and changed it, and
//! each action taken after it ended with the commit that action produced.
use super::Run;
use crate::{
    evidence::Evidence,
    run::{
        clock,
        record::{Cause, Change, Ending, Followup, Invocation, Record, Status},
    },
};
use std::{
    path::Path,
    process::{Command, Stdio},
};

/// `command` as the record keeps it, with the time the runner received it.
pub(super) fn invocation(
    command: Vec<String>,
    changed: Option<Change>,
) -> Result<Invocation, String> {
    Ok(Invocation {
        command,
        at: Some(clock::now()?),
        changed,
    })
}

impl Run {
    /// Notes the command that resumes the run before it takes any step. The record keeps it
    /// with the run's next save, or with `kept` when the command made none, so a command that
    /// fails first leaves no entry.
    pub(crate) fn resumed(&mut self, command: Vec<String>) -> Result<(), String> {
        self.record.invocations.push(invocation(command, None)?);
        self.resumed_unsaved = true;
        Ok(())
    }

    /// Saves the resuming command noted by `resumed` unless a save already kept it.
    pub(crate) fn kept(&mut self) -> Result<(), String> {
        if self.resumed_unsaved {
            self.save()?;
        }
        Ok(())
    }

    /// Records `command` and what it changed, and saves the record.
    pub(super) fn invoked(
        &mut self,
        command: Vec<String>,
        changed: Option<Change>,
    ) -> Result<(), String> {
        self.record.invocations.push(invocation(command, changed)?);
        self.save()
    }

    /// Adds an action taken after the run ended, and records `command` with the action's number.
    /// `commit` names a commit in the run's working directory, and the record keeps its full ID.
    /// Recorded actions never change.
    pub(crate) fn act(
        &mut self,
        by: &str,
        action: &str,
        reason: &str,
        commit: &str,
        command: Vec<String>,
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
        let number = self.record.actions.len();
        let changed = Change::Acted { action: number };
        self.record
            .invocations
            .push(invocation(command, Some(changed))?);
        self.save()?;
        Ok(action)
    }

    /// The commands, the state the run ended in, and the actions after it ended, in Markdown
    /// that can go into a pull request description.
    pub(crate) fn summary(&self) -> String {
        Evidence::of(self.version, &self.record).summary()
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

/// The full ID of `commit` in `workdir`'s Git repository.
pub(super) fn resolve(workdir: &Path, commit: &str) -> Result<String, String> {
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
