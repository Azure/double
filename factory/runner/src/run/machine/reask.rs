//! Asking an agent step again for a list its output left out. When an agent step with
//! `ask_again_after_commit` has committed work, in this attempt or an earlier one on the same
//! inputs, and its check rejects the output only because a list that describes that work is
//! missing, another full attempt would redo work that already stands. The step is asked once
//! more, with a repair task that names the commit, and that attempt's output is checked as usual.
//! Without the opt-in, status 3 is an ordinary failure.
use super::Run;
use super::evidence::resolve;
use super::halt::INPUT_ONLY;
use super::process::{Ended, checked, limit, reports};
use crate::run::record::{Check, Pending};
use crate::schema::workflow::Step;
use serde_json::Value;
use std::{collections::BTreeMap, fs::File};

/// The exit status with which a check says that the output it rejected leaves out only a list
/// describing work the step committed.
pub(super) const UNLISTED: i32 = 3;

/// The exit status with which a check says that every finding is about the output itself, and
/// none names a defect in the work of an earlier step. A step with an `output_failure` transition
/// takes it; any other step takes its `failure` transition.
pub(super) const OWN_OUTPUT: i32 = 4;

/// The exit status with which a check, or a command step's command, says that it couldn't
/// provision the environment it needs. It judges nothing, so no attempt is counted.
pub(super) const UNPROVISIONED: i32 = 6;

/// The status a program exited with, or `None` when it didn't exit.
pub(super) fn exit_status(ended: &Result<Ended, String>) -> Option<i32> {
    match ended {
        Ok(Ended::Exited(status, ..)) => status.code(),
        _ => None,
    }
}

/// A refused output whose validator separately checked a recovery request on standard output.
const RECOVERY: i32 = 7;

/// What a step's validation decided about a settled result.
#[derive(Default)]
pub(super) struct Validated {
    /// The program that failed and its detail, or `None` when the result passed.
    pub(super) failure: Option<(Vec<String>, String)>,
    /// The status the check exited with, or `None` when it didn't run or didn't exit.
    pub(super) status: Option<i32>,
    /// The inputs the check named as the only fix when it exited `INPUT_ONLY`.
    pub(super) named: Vec<String>,
    /// What the check reported for the pull request, whether it passed or failed.
    pub(super) reports: Vec<String>,
    /// The recovery request the check wrote when it exited `RECOVERY`.
    pub(super) recovery: Option<Value>,
}

/// What the repair task expects of the next attempt. When the step is asked again, it names the
/// commit that holds the step's work.
pub(super) fn expected(program: &[String], asked: Option<&str>) -> String {
    let expected = format!("`{}` exits with status 0", program.join(" "));
    match asked {
        Some(head) => format!(
            "{expected}. The step's commits stand at `{head}` and its check found only a list \
             missing, so the step is asked once for the result that describes that commit. Leave the \
             working tree and that commit unchanged, make no new commit, and return the complete \
             result for that commit"
        ),
        None => expected,
    }
}

impl Run {
    /// The outcome of a settled result. A step whose own command failed, as `failure` says, or
    /// that retained no output isn't validated.
    pub(super) fn outcome(
        &self,
        step: &Step,
        validation: &[String],
        retained: Option<&[u8]>,
        held: Option<(Check, File)>,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<Validated, String> {
        match (failure, retained) {
            (Some(failure), _) => Ok(Validated {
                failure: Some(failure),
                ..Validated::default()
            }),
            (None, None) => Ok(Validated {
                failure: Some((validation.to_vec(), "no output was retained".to_owned())),
                ..Validated::default()
            }),
            (None, Some(bytes)) => self.validate(step, validation, bytes, held),
        }
    }

    /// Runs `validation` on the retained output `bytes`, from the pinned file when `held` has one.
    fn validate(
        &self,
        step: &Step,
        validation: &[String],
        bytes: &[u8],
        held: Option<(Check, File)>,
    ) -> Result<Validated, String> {
        let ended = match held {
            Some((check, file)) => self.spawn_at(
                &check.path,
                validation,
                Some(bytes),
                limit(step)?,
                Some(file),
            ),
            None => self.spawn(validation, Some(bytes), limit(step)?),
        };
        let status = exit_status(&ended);
        let recovery = match &ended {
            Ok(Ended::Exited(_, stdout, _)) if status == Some(RECOVERY) => {
                serde_json::from_slice(stdout).ok()
            }
            _ => None,
        };
        let reports = reports(&ended);
        let (stdout, failure) = checked(&step.id, validation, ended);
        let named = if status == Some(INPUT_ONLY) {
            String::from_utf8_lossy(&stdout)
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            Vec::new()
        };
        Ok(Validated {
            failure: failure.map(|detail| (validation.to_vec(), detail)),
            status,
            named,
            reports,
            recovery,
        })
    }

    /// The commit `HEAD` names in the working directory, or `None` when it names none, such as
    /// outside a Git repository.
    pub(super) fn head(&self) -> Option<String> {
        resolve(&self.record.workdir, "HEAD").ok()
    }

    /// Whether an attempt of `step` on `inputs` answers an ask for a list: the step's latest
    /// result on the same inputs, passing over attempts a stopped process interrupted, was
    /// asked again.
    pub(super) fn answers(&self, step: &str, inputs: &BTreeMap<String, String>) -> bool {
        self.record
            .results
            .iter()
            .rev()
            .filter(|result| !result.interrupted)
            .find(|result| result.step == step && &result.inputs == inputs)
            .is_some_and(|result| result.asked_again)
    }

    /// The commit the step is asked to describe when the check of `pending` exited `UNLISTED`:
    /// the step opts in with `ask_again_after_commit`, so its attempts recorded the `HEAD` they
    /// began at, `HEAD` has moved since the first of them on the same inputs, so the step's work
    /// is committed, no earlier result of the step was asked about the commit `HEAD` names, and
    /// this attempt doesn't itself answer an ask. `None` otherwise, and the failure counts as
    /// any other.
    pub(super) fn ask_again(&self, pending: &Pending, unlisted: bool) -> Option<String> {
        let current = pending
            .head
            .as_deref()
            .filter(|_| unlisted && !pending.answers)?;
        let first = self
            .record
            .results
            .iter()
            .filter(|result| result.step == pending.step && result.inputs == pending.inputs)
            .find_map(|result| result.head.as_deref())
            .unwrap_or(current);
        let asked = |now: &String| {
            self.record.results.iter().any(|result| {
                result.step == pending.step && result.asked_about.as_ref() == Some(now)
            })
        };
        self.head().filter(|now| now != first && !asked(now))
    }
}
