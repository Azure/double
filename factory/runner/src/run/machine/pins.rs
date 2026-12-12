//! Check pins. A run pins each check program to the file the runner finds for it and that
//! file's SHA-256 when the run starts. A check runs only the file it is pinned to: when the file
//! found later differs, the run blocks before the check, and `runner pin` accepts the file found
//! now. A program the run has no pin for, such as in a run started before pins, is pinned to
//! the file found when it is first needed.
use super::{Run, process::locate};
use crate::{
    run::{
        digest,
        record::{Block, Cause, Change, Changed, Check, Repin, Status},
    },
    schema::workflow::Step,
};
use std::{collections::BTreeSet, fs, path::Path};

/// The program a step's check starts, as the workflow names it. `None` for a step without a
/// check, or whose program is a placeholder that the step's inputs fill in.
pub(super) fn program(step: &Step) -> Option<&str> {
    let first = step.validation.as_deref()?.first()?;
    (!first.contains('{')).then_some(first.as_str())
}

/// The file the runner would start for `program` now and its SHA-256. `None` when there is no
/// such file or it can't be read, so starting the check fails as it would without a pin.
pub(super) fn found(program: &str, workdir: &Path) -> Option<Check> {
    let path = locate(program, workdir)?;
    let bytes = fs::read(&path).ok()?;
    Some(Check {
        program: program.to_owned(),
        sha256: digest::sha256(&bytes),
        path,
    })
}

impl Run {
    /// Every check program the workflow names, once each.
    fn programs(&self) -> BTreeSet<String> {
        self.workflow
            .steps
            .iter()
            .filter_map(program)
            .map(str::to_owned)
            .collect()
    }

    /// Pins each check program found now that has no pin yet. The caller saves the record.
    pub(super) fn pin_new(&mut self) {
        for program in self.programs() {
            if !self.record.checks.contains_key(&program)
                && let Some(check) = found(&program, &self.record.workdir)
            {
                self.record.checks.insert(program, check);
            }
        }
    }

    /// The pinned and found files when step `id`'s check program is now a different file from
    /// its pin. A program without a pin is pinned to the file found now, and the caller saves
    /// the record.
    pub(super) fn changed(&mut self, id: &str) -> Result<Option<Changed>, String> {
        let Some(program) = program(self.step(id)?).map(str::to_owned) else {
            return Ok(None);
        };
        let Some(now) = found(&program, &self.record.workdir) else {
            return Ok(None);
        };
        Ok(match self.record.checks.get(&program) {
            Some(pinned) if pinned.sha256 != now.sha256 => Some(Changed {
                pinned: pinned.clone(),
                found: now,
            }),
            Some(_) => None,
            None => {
                self.record.checks.insert(program, now);
                None
            }
        })
    }

    /// Blocks the run at step `id` until an operator accepts the changed check program.
    pub(super) fn block_changed(&mut self, id: &str, changed: Changed) -> Result<(), String> {
        let when = format!(
            "an operator confirms the `{}` found now and runs `runner pin`",
            changed.found.program
        );
        self.record.status = Status::Blocked;
        self.record.blocked = Some(Block {
            step: id.to_owned(),
            cause: Cause::CheckBinaryChanged,
            resume_when: when,
            role: None,
            decision: None,
            check: Some(Box::new(changed)),
        });
        self.save()
    }

    /// Pins each check program to the file found now where that file differs from its pin or
    /// the program has none, and lifts a block that waited for it. A program that can't be
    /// found keeps its pin. The record keeps `command` with each pin before and after.
    pub(crate) fn pin(&mut self, command: Vec<String>) -> Result<Change, String> {
        let mut checks = Vec::new();
        for program in self.programs() {
            let Some(now) = found(&program, &self.record.workdir) else {
                continue;
            };
            let from = self.record.checks.get(&program).cloned();
            if from.as_ref().is_some_and(|pin| pin.sha256 == now.sha256) {
                continue;
            }
            self.record.checks.insert(program, now.clone());
            checks.push(Repin { from, to: now });
        }
        let waiting = self.record.blocked.as_ref();
        if waiting.is_some_and(|block| block.cause == Cause::CheckBinaryChanged) {
            self.record.status = Status::Running;
            self.record.blocked = None;
        }
        let change = Change::Pin { checks };
        self.invoked(command, Some(change.clone()))?;
        Ok(change)
    }

    /// An error when `check`, which `revalidate` is about to run, differs from its pin.
    pub(super) fn refuse_changed(&self, step: &str, check: &Check) -> Result<(), String> {
        match self.record.checks.get(&check.program) {
            Some(pinned) if pinned.sha256 != check.sha256 => Err(format!(
                "check-binary-changed: the check program `{}` for step `{step}` is now `{}` with \
                 SHA-256 {}, but the run pinned `{}` with SHA-256 {}; confirm the new file and \
                 run `runner pin` first",
                check.program,
                check.path.display(),
                check.sha256,
                pinned.path.display(),
                pinned.sha256,
            )),
            _ => Ok(()),
        }
    }
}
