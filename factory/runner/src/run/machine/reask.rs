//! Asking an agent step again for a list its output left out. When an attempt of an agent step
//! with `ask_again_after_commit` committed work and its check rejects the output only because a
//! list that describes that work is missing, another full attempt would redo work that already
//! stands. The step is asked once more, with a repair task that names the commit, and that
//! attempt's output is checked as usual. Without the opt-in, status 3 is an ordinary failure.
use super::Run;
use super::evidence::resolve;
use super::halt::INPUT_ONLY;
use super::process::{Ended, limit, outcome};
use crate::run::record::{Check, Pending};
use crate::schema::workflow::Step;
use std::{collections::BTreeMap, fs::File};

/// The exit status with which a check says that the output it rejected leaves out only a list
/// describing work the attempt committed. Any other failing status is an ordinary failure.
pub(super) const UNLISTED: i32 = 3;

/// A failed check paired with its detail, whether the check exited `UNLISTED`, and the inputs
/// it named as the only fix when it exited `INPUT_ONLY`.
type Validated = (Option<(Vec<String>, String)>, bool, Vec<String>);

/// What the repair task expects of the next attempt. When the step is asked again, it names the
/// commit the attempt left.
pub(super) fn expected(program: &[String], asked: Option<&str>) -> String {
    let expected = format!("`{}` exits with status 0", program.join(" "));
    match asked {
        Some(head) => format!(
            "{expected}. The attempt's commits stand at `{head}` and its check found only a list \
             missing, so the step is asked once for the result that describes that commit. Leave the \
             working tree and that commit unchanged, make no new commit, and return the complete \
             result for that commit"
        ),
        None => expected,
    }
}

impl Run {
    /// Runs `validation` on the retained output `bytes`, from the pinned file when `held` has one.
    pub(super) fn validate(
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
        let code = match &ended {
            Ok(Ended::Exited(status, ..)) => status.code(),
            _ => None,
        };
        let (stdout, failure) = outcome(validation, ended);
        let named = if code == Some(INPUT_ONLY) {
            String::from_utf8_lossy(&stdout)
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            Vec::new()
        };
        let failure = failure.map(|detail| (validation.to_vec(), detail));
        Ok((failure, code == Some(UNLISTED), named))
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
    /// the step opts in with `ask_again_after_commit`, so its attempt recorded the `HEAD` it
    /// began at, `HEAD` moved since, so the attempt committed work, and the attempt doesn't itself
    /// answer an ask. `None` otherwise, and the failure counts as any other.
    pub(super) fn ask_again(&self, pending: &Pending, unlisted: bool) -> Option<String> {
        let began = pending
            .head
            .as_deref()
            .filter(|_| unlisted && !pending.answers)?;
        self.head().filter(|now| now != began)
    }
}
