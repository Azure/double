//! Failed checks that another attempt can't fix. A check can find something only a new version
//! of a run input fixes, the step's agent can report that it is blocked on such an input, or an
//! agent step's attempt can return the same output and get the same findings as the attempt
//! before it. In each case the step stops at once instead of spending another attempt.
use super::Run;
use super::calls::beside;
use super::finish::failure_target;
use crate::{
    run::{
        record::{Cause, Pending, Transition},
        report::reported,
    },
    schema::workflow::{BLOCKED, Kind, Step},
};
use std::fs;

/// The exit status with which a check says that only a new version of a run input fixes what
/// it found. It prints each such input's name on its own line of standard output.
pub(super) const INPUT_ONLY: i32 = 5;

/// Why a failed attempt stops its step, and what lets the run continue.
pub(super) struct Halt {
    cause: Cause,
    when: String,
    role: Option<String>,
}

impl Run {
    /// Why the failed attempt `pending` stops its step instead of taking its failure
    /// transition: its check named run inputs in `named` as the only fix, its agent reported a
    /// block that names a run input the step reads, or it returned the same `output` and got
    /// the same exit status and `detail` as the step's previous attempt on the same inputs.
    /// `own_output` says this failure takes the step's `output_failure` transition.
    /// `None` when another attempt might pass.
    pub(super) fn halt(
        &self,
        step: &Step,
        pending: &Pending,
        output: Option<&str>,
        (own_output, detail): (bool, &str),
        named: &[String],
    ) -> Option<Halt> {
        let findings = findings(detail);
        let inputs = self.run_inputs(step, &pending.step, |name| {
            named.iter().any(|given| given == name)
        });
        if !inputs.is_empty() {
            return Some(Halt {
                cause: Cause::MissingInput,
                when: format!(
                    "a corrected {}: the step's check found what only that input fixes, so \
                     another attempt can't pass: {findings}",
                    inputs.join(", ")
                ),
                role: None,
            });
        }
        let blocked = self
            .pending_dispatch()
            .and_then(|folder| reported(&folder.join("stdout.log")).blocked);
        if let Some(reason) = blocked {
            let inputs = self.run_inputs(step, &pending.step, |name| mentions(&reason, name));
            if !inputs.is_empty() {
                return Some(Halt {
                    cause: Cause::MissingInput,
                    when: format!(
                        "a corrected {}: the step's agent reported \"Blocked: {reason}\", and its \
                         check failed: {findings}",
                        inputs.join(", ")
                    ),
                    role: None,
                });
            }
        }
        let previous = self.repeated(step, pending, output?, (own_output, detail))?;
        Some(Halt {
            cause: Cause::Attempts,
            when: format!(
                "a corrected input after diagnosis: attempts {previous} and {} returned the same \
                 output and their check found the same, so another attempt can't pass: \
                 {findings}",
                pending.attempt
            ),
            role: Some("Noor".into()),
        })
    }

    /// Blocks the run at `id` for `halt`.
    pub(super) fn halted(&mut self, id: &str, halt: Halt) -> Result<(), String> {
        self.record.transitions.push(Transition {
            from: id.to_owned(),
            to: BLOCKED.to_owned(),
            passed: false,
            reused: false,
            route: None,
        });
        self.block(id, halt.cause, halt.when, halt.role)
    }

    /// The run inputs that `step`, at `path`, reads and `names` picks, each as `` `NAME` ``. A
    /// step's output that another step reads isn't one: a route back, not the operator,
    /// changes it.
    fn run_inputs(&self, step: &Step, path: &str, names: impl Fn(&str) -> bool) -> Vec<String> {
        step.inputs
            .iter()
            .flatten()
            .filter(|name| names(name) && self.is_run_input(path, name))
            .map(|name| format!("`{name}`"))
            .collect()
    }

    /// The number of the previous attempt of agent step `step` on the same inputs when that
    /// attempt failed its check with the same output bytes and the same `detail`, which holds
    /// the exit status, its own output's path aside, and this failure's transition, `failure`
    /// or `output_failure` as `own_output` decides, leads back to the step. A command step's
    /// attempts aren't compared: a program that failed the same way twice can still pass, as
    /// after a passing network fault. Nor is a result `revalidate` rejected, which no attempt
    /// failed.
    fn repeated(
        &self,
        step: &Step,
        pending: &Pending,
        output: &str,
        (own_output, detail): (bool, &str),
    ) -> Option<u32> {
        let target = failure_target(step, own_output);
        if step.kind != Some(Kind::Agent) || beside(&pending.step, target) != pending.step {
            return None;
        }
        let previous = self.record.results.iter().rev().find(|result| {
            result.step == pending.step && result.inputs == pending.inputs && !result.interrupted
        })?;
        if previous.passed || previous.asked_again || previous.revalidated.is_some() {
            return None;
        }
        let earlier = previous.output.as_deref()?;
        let repair = self.record.repairs.iter().rev().find(|repair| {
            repair.step == previous.step
                && repair.attempt == previous.attempt
                && repair.inputs == previous.inputs
        })?;
        let read = |cited: &str| fs::read(self.store.path(cited)).ok();
        let same_output = read(earlier)? == read(output)?;
        let same_findings = self.unplaced(&repair.actual, earlier) == self.unplaced(detail, output);
        (same_output && same_findings).then_some(previous.attempt)
    }

    /// `detail` with the path of the output it checked replaced, so two attempts' findings
    /// compare equal when only their output locations differ.
    fn unplaced(&self, detail: &str, output: &str) -> String {
        let path = self.store.path(output).display().to_string();
        detail.replace(&path, "{output}")
    }
}

/// What a check found: its failure detail after the line naming the command, or the whole
/// detail when it has nothing more.
fn findings(detail: &str) -> &str {
    detail
        .split_once('\n')
        .map(|(_, rest)| rest.trim())
        .filter(|rest| !rest.is_empty())
        .unwrap_or_else(|| detail.trim())
}

/// Whether `text` names `name` as a whole word: no letter, digit, `-`, or `_` touches it.
fn mentions(text: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + name.len()..].chars().next().is_some_and(part)
    })
}
