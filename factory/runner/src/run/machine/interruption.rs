//! Work left pending when a runner process stopped: what it may have charged, and whether its
//! step runs again, takes the verified result, or waits for diagnosis.
use super::{Run, process::limit};
use crate::{
    run::record::{Cause, Pending, StepResult},
    schema::workflow::Interruption,
};

/// What pending work's dispatch program reported before the runner process that started it
/// stopped.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Recovered {
    /// The program said it never started the work and reported no spending.
    Unstarted,
    /// The program reported this spending.
    Spent(u64),
    /// No report was saved, such as when the program was stopped first, or the work was a
    /// command step.
    Unknown,
}

impl Recovered {
    /// What the work is charged: what its program reported, or without a report the whole
    /// reservation, because a possible charge the runner can't recover counts as spent.
    pub(crate) fn charge(self, reserved: u64) -> u64 {
        match self {
            Self::Unstarted => 0,
            Self::Spent(spent) => spent,
            Self::Unknown => reserved,
        }
    }
}

impl Run {
    /// Handles a step whose work was pending when the process stopped. Work its program said
    /// it never started is released, as when the runner watched it not start: nothing is
    /// charged and no attempt is counted. Other work is charged as `recovered` says. `rerun`
    /// starts a new attempt. `verify` exits 0 when the action took effect, 1 when it did not,
    /// and anything else leaves the outcome unknown for diagnosis. An attempt that runs again
    /// is recorded as interrupted, so it is numbered and charged. A charged interruption is
    /// bounded by the budget, so it doesn't use up the step's attempt limit; one charged
    /// nothing is bounded by the limit instead.
    pub(super) fn interrupted(
        &mut self,
        pending: Pending,
        recovered: Recovered,
    ) -> Result<(), String> {
        if matches!(recovered, Recovered::Unstarted) {
            self.record.budget.settle(pending.reserved, 0);
            self.record.pending = None;
            return self.save();
        }
        let (workflow, step) = self.located(&pending.step)?;
        let charge = recovered.charge(pending.reserved);
        let verified = match &step.after_interruption {
            Some(Interruption::Verify { command }) => {
                let argv = self.expand(workflow, step, command, &pending.inputs, None);
                Some(self.verify(&argv, limit(step)?))
            }
            _ => None,
        };
        match verified {
            Some(Some((true, stdout))) => {
                let output = self.retain_output(&pending, &stdout)?;
                return self.finish(&pending, Some(output), charge, None);
            }
            Some(None) => {
                self.record.budget.settle(pending.reserved, charge);
                self.record.pending = None;
                let when = "diagnosis establishes whether the interrupted action took effect";
                return self.block(
                    &pending.step,
                    Cause::UnknownOutcome,
                    when.into(),
                    Some("Noor".into()),
                );
            }
            Some(Some((false, _))) | None => {}
        }
        self.record.budget.settle(pending.reserved, charge);
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs,
            output: None,
            recovery: None,
            validation: Vec::new(),
            passed: false,
            next: pending.step.clone(),
            spent: charge,
            prompt: pending.prompt,
            prompt_file: self.prompt_file(),
            interrupted: true,
            asked_again: false,
            head: pending.head,
            asked_about: None,
            reports: Vec::new(),
            revalidated: None,
            route: None,
        });
        self.record.pending = None;
        self.save()
    }
}
