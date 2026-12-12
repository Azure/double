//! Settling a step's work: the check on its retained output, the transition it takes, and the
//! repair task a failure records.
use super::pins::Program;
use super::process::{limit, outcome};
use super::{CANNOT_START, Run};
use crate::run::record::{Checking, Pending, Repair, StepResult};
use crate::schema::workflow::{BLOCKED, Step};
use serde_json::Value;
use std::fs;

impl Run {
    /// Settles spending, runs the validation command on the retained output, and takes the
    /// success or failure transition. A failure also records a repair task. `failure` names the
    /// step's own command and what went wrong when that command failed. When the check program
    /// is no longer the pinned file, the result is kept unchecked with the reservation still
    /// held, and the run blocks until `runner pin`. Otherwise the check starts from the pinned
    /// program's file as it was read to compare it with the pin.
    pub(super) fn finish(
        &mut self,
        pending: &Pending,
        output: Option<String>,
        spent: u64,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<(), String> {
        let mut held = None;
        if failure.is_none()
            && let Some(cited) = &output
        {
            match self.check_program(&pending.step)? {
                Program::Changed(changed) => {
                    let mut kept = pending.clone();
                    kept.checking = Some(Checking {
                        output: cited.clone(),
                        spent,
                    });
                    self.record.pending = Some(kept);
                    return self.block_changed(&pending.step, changed);
                }
                Program::Pinned(check, file) => held = Some((check, file)),
                Program::Unpinned => {}
            }
        }
        let step = self.step(&pending.step)?;
        let validation = self.expand(
            step.validation.as_deref().unwrap_or_default(),
            &pending.inputs,
            output.as_deref(),
        );
        let bytes = match &output {
            Some(cited) => fs::read(self.store.path(cited)).map_err(|error| error.to_string())?,
            None => Vec::new(),
        };
        // When the step's own command failed, its validation doesn't run.
        let failure = match (failure, &output) {
            (Some(failure), _) => Some(failure),
            (None, None) => Some((validation.clone(), "no output was retained".to_owned())),
            (None, Some(_)) => {
                let ended = match held {
                    Some((check, file)) => {
                        let stdin = Some(bytes.as_slice());
                        self.spawn_at(&check.path, &validation, stdin, limit(step), Some(file))
                    }
                    None => self.spawn(&validation, Some(&bytes), limit(step)),
                };
                outcome(&validation, ended)
                    .1
                    .map(|detail| (validation.clone(), detail))
            }
        };
        let rules = &step.transitions;
        let next = if failure.is_some() {
            rules.failure.clone()
        } else {
            let checked: Option<Value> = serde_json::from_slice(&bytes).ok();
            rules
                .branches
                .iter()
                .find(|branch| {
                    checked
                        .as_ref()
                        .and_then(|value| value.pointer(&branch.when))
                        == Some(&Value::Bool(true))
                })
                .map(|branch| branch.to.clone())
                .or_else(|| rules.success.clone())
        }
        .unwrap_or_else(|| BLOCKED.to_owned());
        if let Some((program, actual)) = &failure {
            let role = self.role(step, &next);
            self.record.repairs.push(Repair {
                step: pending.step.clone(),
                attempt: pending.attempt,
                inputs: pending.inputs.clone(),
                expected: format!("`{}` exits with status 0", program.join(" ")),
                actual: actual.clone(),
                artifacts: output.iter().cloned().collect(),
                role,
            });
        }
        self.record.budget.settle(pending.reserved, spent);
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs.clone(),
            output,
            validation,
            passed: failure.is_none(),
            next: next.clone(),
            spent,
            prompt: pending.prompt.clone(),
            prompt_file: self.prompt_file(),
            interrupted: false,
            revalidated: None,
        });
        self.record.pending = None;
        let passed = failure.is_none();
        let unstarted = failure
            .map(|(_, detail)| detail)
            .filter(|detail| detail.starts_with(CANNOT_START));
        self.advance(&pending.step, next, passed, false, unstarted)
    }

    /// The role that receives a repair task: the agent of the step the failure leads to, the
    /// failing step's own agent, or diagnosis when no agent owns the fix.
    pub(super) fn role(&self, step: &Step, next: &str) -> String {
        self.step(next)
            .ok()
            .and_then(|target| target.agent.clone())
            .or_else(|| step.agent.clone())
            .unwrap_or_else(|| "Noor".into())
    }
}
