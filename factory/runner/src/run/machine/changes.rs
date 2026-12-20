//! Changes made to a run from outside it, between the commands that drive it: a new version of
//! an input, more spending authorization, and settling work a stopped runner left pending. The
//! record keeps each command that made one, with what it changed, so a reviewer sees every
//! command that shaped the run.
use super::{Recovered, Run, evidence::invocation, read_input};
use crate::{
    run::record::{Cause, Change, Status},
    schema::workflow::Kind,
};
use std::{fs, path::Path};

impl Run {
    /// Supplies or changes a workflow input. A change restarts the walk from the start step, so
    /// results whose inputs still match are reused and only dependent steps run again, and it
    /// ends any route back, so the walk keeps the workflow's ordinary step order. An optional
    /// input then reads only results the new walk runs or reuses. The record keeps `command` with
    /// the input's version before and after, even when the file matched the latest version and
    /// nothing changed.
    pub(crate) fn supply(
        &mut self,
        name: &str,
        file: &Path,
        command: Vec<String>,
    ) -> Result<bool, String> {
        if let Some(pending) = &self.record.pending {
            if pending.checking.is_some() {
                return Err(format!(
                    "step `{}`'s work finished and its result waits for its check; confirm the \
                     changed check program and run `runner pin` before changing inputs",
                    pending.step
                ));
            }
            return Err(format!(
                "step `{}` is awaiting its result; {}, before changing inputs",
                pending.step,
                if self.step(&pending.step)?.kind == Some(Kind::Command) {
                    "run `next` to settle it"
                } else {
                    "submit it, or end it with `runner settle` if no process will"
                }
            ));
        }
        let bytes = read_input(&self.workflow, &self.children, name, file)?;
        // Stamped before anything is written, so a refused command leaves nothing behind.
        let mut entry = invocation(command, None)?;
        let from = self.record.inputs.get(name).copied();
        let changed = self.retain_input(name, &bytes)?;
        if changed {
            self.record.walk = Some(self.record.transitions.len());
            self.record.current = self.workflow.start.clone();
            self.record.status = Status::Running;
            self.record.blocked = None;
            self.record.walked.clear();
        }
        let to = self.record.inputs.get(name).copied().unwrap_or_default();
        let name = name.to_owned();
        entry.changed = Some(Change::Input { name, from, to });
        self.record.invocations.push(entry);
        self.save()?;
        Ok(changed)
    }

    /// Ends work a stopped runner process left pending, as `runner run` does when it resumes,
    /// without dispatching anything. It is charged as its dispatch program's saved report says.
    /// The record keeps `command` with the attempt it ended and the charge. Use it only when no
    /// process can still submit the work's result.
    pub(crate) fn settle(
        &mut self,
        recovered: Recovered,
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
            spent: recovered.charge(pending.reserved),
        };
        // The interruption saves the record once, with this command in it.
        let entry = invocation(command, Some(change.clone()))?;
        self.record.invocations.push(entry);
        self.interrupted(pending, recovered)?;
        Ok(change)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    pub(super) fn retain_input(&mut self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let first = latest.map_or(1, |version| version + 1);
        let version = self.store.retain_input(name, first, bytes)?;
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
