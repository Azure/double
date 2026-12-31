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

pub(super) use crate::isolate::resolve;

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
    /// Notes the command that resumes the run before it takes any step, and lifts a block that
    /// waited for a repaired environment, so this command tries once more. The record keeps it
    /// with the run's next save, or with `kept` when the command made none, so a command that
    /// fails first leaves no entry.
    pub(crate) fn resumed(&mut self, command: Vec<String>) -> Result<(), String> {
        self.record.invocations.push(invocation(command, None)?);
        self.resumed_unsaved = true;
        if self.environment_blocked() {
            self.record.status = Status::Running;
            self.record.blocked = None;
        }
        Ok(())
    }

    pub(crate) fn environment_blocked(&self) -> bool {
        let blocked = self.record.blocked.as_ref();
        blocked.is_some_and(|block| block.cause == Cause::Environment)
    }

    /// What a finished step's result, waiting for its check, needs before the check runs.
    pub(super) fn awaited(&self) -> &'static str {
        if self.environment_blocked() {
            "repair the environment and resume the run"
        } else {
            "confirm the changed check program and run `runner pin`"
        }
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
    /// Each of `supersedes` names the commit of an earlier action that `commit` replaces.
    /// Recorded actions never change.
    pub(crate) fn act(
        &mut self,
        by: &str,
        action: &str,
        reason: &str,
        commit: &str,
        supersedes: &[&str],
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
        let commit = resolve(&self.record.workdir, commit)?;
        let supersedes = self.replaced(&commit, supersedes)?;
        let action = Followup {
            by: by.to_owned(),
            action: action.to_owned(),
            reason: reason.to_owned(),
            commit,
            supersedes,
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

    /// The full ID of each commit `supersedes` names, which `commit` replaces. Each must be the
    /// commit of an earlier action, and must not be `commit` or one of its replacements.
    fn replaced(&self, commit: &str, supersedes: &[&str]) -> Result<Vec<String>, String> {
        let actions = &self.record.actions;
        let mut later = vec![commit];
        let mut next = 0;
        while let Some(&from) = later.get(next) {
            next += 1;
            for action in actions {
                if action.supersedes.iter().any(|id| id == from)
                    && !later.contains(&action.commit.as_str())
                {
                    later.push(&action.commit);
                }
            }
        }
        let mut replaced = Vec::new();
        for name in supersedes {
            // A commit an earlier action recorded needs no lookup, so Git may have pruned it.
            let id = if actions.iter().any(|action| action.commit == *name) {
                (*name).to_owned()
            } else {
                resolve(&self.record.workdir, name)?
            };
            if !actions.iter().any(|action| action.commit == id) {
                return Err(format!(
                    "no earlier action recorded commit `{id}`, so `--supersedes` can't name it"
                ));
            }
            if later.contains(&id.as_str()) {
                return Err(format!(
                    "commit `{commit}` can't supersede `{id}`, which would lead back to it"
                ));
            }
            if !replaced.contains(&id) {
                replaced.push(id);
            }
        }
        Ok(replaced)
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
        (Status::Abandoned, _) => Ending::Abandoned,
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
