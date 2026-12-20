//! Settling a step's work: the check on its retained output, the repair task a failure records,
//! and the move to the next step, which reaches `complete` only when every required check passed.
use super::pins::Program;
use super::process::{limit, outcome};
use super::{CANNOT_START, Run};
use crate::run::record::{Cause, Checking, Pending, Repair, Status, StepResult, Transition};
use crate::schema::workflow::{BLOCKED, COMPLETE, Step};
use serde_json::Value;
use std::{collections::BTreeSet, fs};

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
                        self.spawn_at(&check.path, &validation, stdin, limit(step)?, Some(file))
                    }
                    None => self.spawn(&validation, Some(&bytes), limit(step)?),
                };
                outcome(&validation, ended)
                    .1
                    .map(|detail| (validation.clone(), detail))
            }
        };
        let (next, exhausted) = self.next_step(step, &pending.step, failure.is_some(), &bytes);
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
        if let Some(when) = exhausted {
            self.record.transitions.push(Transition {
                from: pending.step.clone(),
                to: BLOCKED.to_owned(),
                passed,
                reused: false,
            });
            return self.block(&pending.step, Cause::Attempts, when, Some("Noor".into()));
        }
        let unstarted = failure
            .map(|(_, detail)| detail)
            .filter(|detail| detail.starts_with(CANNOT_START));
        self.advance(&pending.step, next, passed, false, unstarted)
    }

    /// The step a settled result moves to, and, when a route back is over its limit, what the
    /// blocked run waits for. A failure takes the failure transition, a step answering a route
    /// back returns to its caller, and otherwise the first chosen branch or success applies.
    fn next_step(
        &self,
        step: &Step,
        id: &str,
        failed: bool,
        bytes: &[u8],
    ) -> (String, Option<String>) {
        let rules = &step.transitions;
        let mut exhausted = None;
        let next = if failed {
            rules.failure.clone()
        } else if let Some(caller) = self.called_by(id) {
            Some(caller)
        } else {
            let checked: Option<Value> = serde_json::from_slice(bytes).ok();
            let asked = |when: &str| {
                checked
                    .as_ref()
                    .and_then(|value| value.pointer(when))
                    .cloned()
            };
            let taken = rules
                .branches
                .iter()
                .find(|branch| asked(&branch.when).is_some_and(|value| chosen(&value)));
            match taken {
                Some(branch) => match branch.route_back {
                    Some(limit) if self.routed_back(step) >= limit => {
                        let open = asked(&branch.when)
                            .map(|value| questions(&value))
                            .unwrap_or_default();
                        exhausted = Some(format!(
                            "answers to what `{id}` still needs from `{}` after {limit} route \
                             backs: {open}",
                            branch.to
                        ));
                        Some(BLOCKED.to_owned())
                    }
                    _ => Some(branch.to.clone()),
                },
                None => rules.success.clone(),
            }
        };
        (next.unwrap_or_else(|| BLOCKED.to_owned()), exhausted)
    }

    /// The step that routed back to `id` when `id` runs to answer it: the latest transition into
    /// `id` from another step, past `id`'s own retries, is that step's route back.
    fn called_by(&self, id: &str) -> Option<String> {
        let into = self
            .record
            .transitions
            .iter()
            .rev()
            .filter(|transition| transition.from != id)
            .find(|transition| transition.to == id)?;
        let routed = into.passed
            && !into.reused
            && self
                .workflow
                .routed_from(id)
                .any(|step| step.id == into.from);
        routed.then(|| into.from.clone())
    }

    /// How many times `step` has routed back in this run.
    fn routed_back(&self, step: &Step) -> u32 {
        let targets: BTreeSet<&str> = step
            .transitions
            .branches
            .iter()
            .filter(|branch| branch.route_back.is_some())
            .map(|branch| branch.to.as_str())
            .collect();
        let count = self
            .record
            .transitions
            .iter()
            .filter(|transition| {
                transition.from == step.id
                    && transition.passed
                    && !transition.reused
                    && targets.contains(transition.to.as_str())
            })
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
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

    /// Moves to `next`. Reaching `complete` requires a passing result for every required check.
    pub(super) fn advance(
        &mut self,
        from: &str,
        next: String,
        passed: bool,
        reused: bool,
        unstarted: Option<String>,
    ) -> Result<(), String> {
        self.record.transitions.push(Transition {
            from: from.to_owned(),
            to: next.clone(),
            passed,
            reused,
        });
        if next == BLOCKED {
            let when = unstarted.map_or_else(
                || "a corrected input".to_owned(),
                |reason| format!("a new run whose step programs start: {reason}"),
            );
            return self.block(from, Cause::FailureTransition, when, None);
        }
        if next == COMPLETE {
            let missing = self.missing_checks();
            if !missing.is_empty() {
                let when = format!("passing results for {}", missing.join(", "));
                return self.block(from, Cause::MissingChecks, when, None);
            }
            self.record.status = Status::Complete;
        }
        self.record.current = next;
        self.save()
    }

    /// The required checks that no step with a passing result covers. A result that
    /// `revalidate` turned into a failing one no longer covers its step's checks.
    fn missing_checks(&self) -> Vec<String> {
        let passed: BTreeSet<&String> = self
            .workflow
            .steps
            .iter()
            .filter(|step| {
                self.record
                    .results
                    .iter()
                    .any(|result| result.step == step.id && result.passed)
            })
            .flat_map(|step| &step.checks)
            .collect();
        self.workflow
            .required_checks
            .iter()
            .filter(|check| !passed.contains(check))
            .map(|check| format!("`{check}`"))
            .collect()
    }
}

/// Whether a branch's `when` value takes the branch: `true`, or an array with something in it,
/// such as the questions a route back asks.
fn chosen(value: &Value) -> bool {
    match value {
        Value::Bool(taken) => *taken,
        Value::Array(items) => !items.is_empty(),
        _ => false,
    }
}

/// The questions a route back asks, each as its `question` text or as written, joined with `; `.
fn questions(value: &Value) -> String {
    let asked: Vec<String> = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| match item.get("question").and_then(Value::as_str) {
            Some(question) => question.to_owned(),
            None => item
                .as_str()
                .map_or_else(|| item.to_string(), str::to_owned),
        })
        .collect();
    asked.join("; ")
}
