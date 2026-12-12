//! Changes made to a run from outside it, between the commands that drive it: a new version of
//! an input, more spending authorization, and settling work a stopped runner left pending. The record keeps each command that made one, with
//! what it changed, so a reviewer sees every command that shaped the run.
use super::{Run, evidence::invocation};
use crate::run::record::{Cause, Change, Status};
use std::{fs, path::Path};

impl Run {
    /// Supplies or changes a workflow input. A change restarts the walk from the start step, so
    /// results whose inputs still match are reused and only dependent steps run again. The
    /// record keeps `command` with the input's version before and after, even when the file
    /// matched the latest version and nothing changed.
    pub(crate) fn supply(
        &mut self,
        name: &str,
        file: &Path,
        command: Vec<String>,
    ) -> Result<bool, String> {
        if let Some(pending) = &self.record.pending {
            return Err(format!(
                "step `{}` is awaiting its result; submit it, or end it with `runner settle` if no \
                 process will, before changing inputs",
                pending.step
            ));
        }
        let from = self.record.inputs.get(name).copied();
        let changed = self.retain_input(name, file)?;
        if changed {
            self.record.current = self.workflow.start.clone();
            self.record.status = Status::Running;
            self.record.blocked = None;
        }
        let to = self.record.inputs.get(name).copied().unwrap_or_default();
        let name = name.to_owned();
        self.invoked(command, Some(Change::Input { name, from, to }))?;
        Ok(changed)
    }

    /// Ends work a stopped runner process left pending, as `runner run` does when it resumes,
    /// without dispatching anything. `spent` is what the work's dispatch program reported
    /// before it stopped; without a report the whole reservation is charged. The record keeps
    /// `command` with the attempt it ended and the charge. Use it only when no process can still
    /// submit the work's result.
    pub(crate) fn settle(
        &mut self,
        spent: Option<u64>,
        command: Vec<String>,
    ) -> Result<Change, String> {
        let Some(pending) = self.record.pending.clone() else {
            return Err("no work is pending, so there is nothing to settle".into());
        };
        if pending.checking.is_some() {
            return Err(format!(
                "step `{}`'s work finished and its result waits for its check; confirm the \
                 changed check program and run `runner pin` instead",
                pending.step
            ));
        }
        let change = Change::Settled {
            step: pending.step.clone(),
            attempt: pending.attempt,
            spent: spent.unwrap_or(pending.reserved),
        };
        // The interruption saves the record once, with this command in it.
        let entry = invocation(command, Some(change.clone()));
        self.record.invocations.push(entry);
        self.interrupted(pending, spent)?;
        Ok(change)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    pub(super) fn retain_input(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if !self.workflow.inputs.iter().any(|input| input == name) {
            return Err(format!(
                "`{name}` is not an input of workflow `{}`",
                self.workflow.name
            ));
        }
        let bytes =
            fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))?;
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let version = latest.map_or(1, |version| version + 1);
        self.store
            .retain(&format!("inputs/{name}/{version}"), &bytes)?;
        self.record.inputs.insert(name.to_owned(), version);
        Ok(true)
    }

    /// Adds spending authorization and lifts a block that was waiting for it. The record keeps
    /// `command` with the authorized total before and after.
    pub(crate) fn authorize(&mut self, amount: u64, command: Vec<String>) -> Result<(), String> {
        let from = self.record.budget.authorized;
        self.record.budget.authorize(amount)?;
        if self
            .record
            .blocked
            .as_ref()
            .is_some_and(|block| block.cause == Cause::Spending)
        {
            self.record.blocked = None;
            self.record.status = Status::Running;
        }
        let to = self.record.budget.authorized;
        self.invoked(command, Some(Change::Budget { from, to }))
    }
}
