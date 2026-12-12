//! Work left pending when a runner process stopped: what it may have charged, and whether its
//! step runs again, takes the verified result, or waits for diagnosis.
use super::{Run, process::limit};
use crate::{
    run::record::{Cause, Pending, StepResult},
    schema::workflow::Interruption,
};

impl Run {
    /// Handles a step whose work was pending when the process stopped. `spent` is what the
    /// work's dispatch program reported before it stopped; without a report, the possible
    /// charge, the whole reservation, counts as spent. `rerun` starts a new attempt. `verify` exits 0 when the action took
    /// effect, 1 when it did not, and anything else leaves the outcome unknown for diagnosis.
    /// An attempt that runs again is recorded as interrupted, so it is numbered and charged
    /// but doesn't use up the step's attempt limit; the budget still bounds the reruns.
    pub(super) fn interrupted(
        &mut self,
        pending: Pending,
        spent: Option<u64>,
    ) -> Result<(), String> {
        let step = self.step(&pending.step)?;
        let charge = spent.unwrap_or(pending.reserved);
        let verified = match &step.after_interruption {
            Some(Interruption::Verify { command }) => {
                let argv = self.expand(command, &pending.inputs, None);
                Some(self.verify(&argv, limit(step)))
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
            validation: Vec::new(),
            passed: false,
            next: pending.step.clone(),
            spent: charge,
            prompt: pending.prompt,
            interrupted: true,
            revalidated: None,
        });
        self.record.pending = None;
        self.save()
    }
}
