//! Asking an agent step again for a list its output left out. When an attempt committed work
//! and its check rejects the output only because a list that describes that work is missing,
//! another full attempt would redo work that already stands. The step is asked once more, with
//! a repair task that names the commit, and that attempt's output is checked as usual.
use super::Run;
use super::process::{Ended, limit, outcome};
use crate::run::record::{Check, Pending};
use crate::schema::workflow::Step;
use std::{
    fs::File,
    process::{Command, Stdio},
};

/// The exit status with which a check says that the output it rejected leaves out only a list
/// describing work the attempt committed. Any other failing status is an ordinary failure.
pub(super) const UNLISTED: i32 = 3;

/// A failed check paired with its detail, and whether the check exited `UNLISTED`.
type Validated = (Option<(Vec<String>, String)>, bool);

/// What the repair task expects of the next attempt. When the step is asked again, it names the
/// commit the attempt left.
pub(super) fn expected(program: &[String], asked: Option<&str>) -> String {
    let expected = format!("`{}` exits with status 0", program.join(" "));
    match asked {
        Some(head) => format!(
            "{expected}. The attempt's commits stand at `{head}` and its check found only a list \
             missing, so the step is asked once for the result that describes that commit"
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
        let unlisted = matches!(
            &ended,
            Ok(Ended::Exited(status, ..)) if status.code() == Some(UNLISTED)
        );
        let failure = outcome(validation, ended)
            .1
            .map(|detail| (validation.to_vec(), detail));
        Ok((failure, unlisted))
    }

    /// The commit `HEAD` names in the working directory, or `None` when it names none, such as
    /// outside a Git repository.
    pub(super) fn head(&self) -> Option<String> {
        let out = Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
            .current_dir(&self.record.workdir)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (out.status.success() && !id.is_empty()).then_some(id)
    }

    /// The commit the step is asked to describe when the check of `pending` exited `UNLISTED`:
    /// `HEAD` moved since the attempt began, so the attempt committed work, and the step's
    /// previous result on the same inputs wasn't itself asked again. `None` otherwise, and the
    /// failure counts as any other.
    pub(super) fn ask_again(&self, pending: &Pending, unlisted: bool) -> Option<String> {
        let began = pending.head.as_deref().filter(|_| unlisted)?;
        let previous = self
            .record
            .results
            .iter()
            .rev()
            .find(|result| result.step == pending.step && result.inputs == pending.inputs);
        if previous.is_some_and(|result| result.asked_again) {
            return None;
        }
        self.head().filter(|now| now != began)
    }
}
