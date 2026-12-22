//! Check pins. A run pins each check program to the file the runner finds for it and that
//! file's SHA-256 when the run starts. A check runs only the file it is pinned to: when the file
//! found later differs, the run blocks before the check, and `runner pin` accepts the file found
//! now. A program the run has no pin for, such as in a run started before pins, is pinned to
//! the file found when it is first needed. The runner starts that exact file, not one found
//! again by name, and reads its SHA-256 again as it starts it.
use super::{
    CANNOT_START, Run,
    process::{Ended, locate},
};
use crate::{
    run::{
        digest,
        record::{Block, Cause, Change, Changed, Check, Repin, Status},
    },
    schema::workflow::Step,
};
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::Path,
    time::Duration,
};

/// Lets other programs read a file the runner holds open, and nothing else.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;

/// A step's check program found now, against its pin.
pub(super) enum Program {
    /// The step's check has no program with a fixed name, or none is found, so nothing pins it.
    Unpinned,
    /// The file found now is the pinned one, or the program had no pin and is pinned to it now.
    /// The file is still open from the read that took its SHA-256.
    Pinned(Check, File),
    /// The file found now differs from the pin.
    Changed(Changed),
}

/// How starting a check from the file the runner read went.
pub(super) enum Started {
    /// The file was unchanged, and the check ran, or failed to start, as `spawn` reports.
    Ran(Result<Ended, String>),
    /// The file's SHA-256 changed, so the check didn't start. Names the file as found now.
    Changed(Check),
}

/// The program a step's check starts, as the workflow names it. `None` for a step without a
/// check, or whose program is a placeholder that the step's inputs fill in.
pub(super) fn program(step: &Step) -> Option<&str> {
    let first = step.validation.as_deref()?.first()?;
    (!first.contains('{')).then_some(first.as_str())
}

/// The file the runner would start for `program` now and its SHA-256. `None` when there is no
/// such file or it can't be read, so starting the check fails as it would without a pin.
pub(super) fn found(program: &str, workdir: &Path) -> Option<Check> {
    opened(program, workdir).map(|(check, _)| check)
}

/// The file `found` gives for `program`, still open from the read that took its SHA-256.
fn opened(program: &str, workdir: &Path) -> Option<(Check, File)> {
    let path = locate(program, workdir)?;
    let (file, sha256) = read(&path).ok()?;
    let check = Check {
        program: program.to_owned(),
        sha256,
        path,
    };
    Some((check, file))
}

impl Run {
    /// Every check program the workflow and the workflows its call steps run name, once each.
    fn programs(&self) -> BTreeSet<String> {
        std::iter::once(&self.workflow)
            .chain(self.children.values())
            .flat_map(|workflow| &workflow.steps)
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

    /// Step `id`'s check program found now, against its pin. A program without a pin is pinned
    /// to the file found now, and the caller saves the record.
    pub(super) fn check_program(&mut self, id: &str) -> Result<Program, String> {
        let Some(program) = program(self.step(id)?).map(str::to_owned) else {
            return Ok(Program::Unpinned);
        };
        let Some((now, file)) = opened(&program, &self.record.workdir) else {
            return Ok(Program::Unpinned);
        };
        Ok(match self.record.checks.get(&program) {
            Some(pinned) if pinned.sha256 != now.sha256 => Program::Changed(Changed {
                pinned: pinned.clone(),
                found: now,
            }),
            Some(_) => Program::Pinned(now, file),
            None => {
                self.record.checks.insert(program, now.clone());
                Program::Pinned(now, file)
            }
        })
    }

    /// The pinned and found files when step `id`'s check program is now a different file from
    /// its pin, as `check_program` finds it.
    pub(super) fn changed(&mut self, id: &str) -> Result<Option<Changed>, String> {
        Ok(match self.check_program(id)? {
            Program::Changed(changed) => Some(changed),
            Program::Unpinned | Program::Pinned(..) => None,
        })
    }

    /// Runs the check `argv` from the file `check` names, not a file found again by name. The
    /// runner reads the file again as it starts the check, and the check doesn't start when the
    /// file's SHA-256 is no longer `check`'s. On Windows the file stays open from that read until
    /// the check has started, so nothing can change it in between.
    pub(super) fn run_check(
        &self,
        check: &Check,
        argv: &[String],
        stdin: Option<&[u8]>,
        limit: Duration,
    ) -> Started {
        let (file, sha256) = match read(&check.path) {
            Ok(read) => read,
            Err(error) => {
                let path = check.path.display();
                let argv = argv.join(" ");
                return Started::Ran(Err(format!(
                    "{CANNOT_START}{argv}`: can't read `{path}`: {error}"
                )));
            }
        };
        if sha256 != check.sha256 {
            return Started::Changed(Check {
                sha256,
                ..check.clone()
            });
        }
        Started::Ran(self.spawn_at(&check.path, argv, stdin, limit, Some(file)))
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
            hold: None,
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

/// Opens the file at `path` and reads its SHA-256, keeping it open. On Windows no other program
/// can write, rename, or delete the file while it is open.
fn read(path: &Path) -> io::Result<(File, String)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, FILE_SHARE_READ);
    let mut file = options.open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok((file, digest::sha256(&bytes)))
}
