//! Changes made to a run from outside it, between the commands that drive it: a new version of
//! an input, and more spending authorization. The record keeps each command that made one, with
//! what it changed, so a reviewer sees every command that shaped the run.
use super::Run;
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
                "step `{}` is awaiting its result; submit it before changing inputs",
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
