//! Settling a step's work: the check on its retained output, the repair task a failure records,
//! and the move to the next step, which reaches `complete` only when every required check passed.
use super::pins::Program;
use super::reask::expected;
use super::{CANNOT_START, Run};
use crate::run::record::{Cause, Checking, Pending, Repair, Route, Status, StepResult, Transition};
use crate::schema::workflow::{BLOCKED, COMPLETE, Step};
use serde_json::Value;
use std::{collections::BTreeSet, fs};

impl Run {
    /// Settles spending, runs the validation command on the retained output, and takes the
    /// success or failure transition. A failure also records a repair task, and a failure that
    /// another attempt can't fix stops the step instead of taking the transition. `failure`
    /// names the step's own command and what went wrong when that command failed. When the
    /// check program is no longer the pinned file, the result is kept unchecked with the
    /// reservation still held, and the run blocks until `runner pin`. Otherwise the check starts
    /// from the pinned program's file as it was read to compare it with the pin.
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
        let (failure, unlisted, named) = match (failure, &output) {
            (Some(failure), _) => (Some(failure), false, Vec::new()),
            (None, None) => (
                Some((validation.clone(), "no output was retained".to_owned())),
                false,
                Vec::new(),
            ),
            (None, Some(_)) => self.validate(step, &validation, &bytes, held)?,
        };
        let asked = failure
            .as_ref()
            .and_then(|_| self.ask_again(pending, unlisted));
        let halt = match (&failure, &asked) {
            (Some((_, detail)), None) => {
                self.halt(step, pending, output.as_deref(), detail, &named)
            }
            _ => None,
        };
        let (next, exhausted, route) = match (&asked, &halt) {
            (Some(_), _) => (pending.step.clone(), None, None),
            (None, Some(_)) => (BLOCKED.to_owned(), None, None),
            (None, None) => self.next_step(step, &pending.step, failure.is_some(), &bytes),
        };
        if let Some((program, actual)) = &failure {
            let role = self.role(step, &next);
            self.record.repairs.push(Repair {
                step: pending.step.clone(),
                attempt: pending.attempt,
                inputs: pending.inputs.clone(),
                expected: expected(program, asked.as_deref()),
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
            asked_again: asked.is_some(),
            revalidated: None,
            route,
        });
        self.record.pending = None;
        let passed = failure.is_none();
        if let Some(halt) = halt {
            return self.halted(&pending.step, halt);
        }
        if let Some(when) = exhausted {
            return self.limited(&pending.step, passed, false, when);
        }
        let unstarted = failure
            .map(|(_, detail)| detail)
            .filter(|detail| detail.starts_with(CANNOT_START));
        self.advance(&pending.step, next, passed, false, unstarted, route)
    }

    /// The step a settled result moves to, what the blocked run waits for when a route back is
    /// over its limit, and how the move takes part in a route back. A failure takes the failure
    /// transition, a step answering an active route back goes on to the next step asked or returns
    /// to the step that asked, and otherwise the first chosen branch or success applies. A chosen
    /// route back goes first to the earliest step asked in workflow order.
    pub(super) fn next_step(
        &self,
        step: &Step,
        id: &str,
        failed: bool,
        bytes: &[u8],
    ) -> (String, Option<String>, Option<Route>) {
        if failed {
            let next = step.transitions.failure.clone();
            return (next.unwrap_or_else(|| BLOCKED.to_owned()), None, None);
        }
        if let Some(caller) = self.called_by(id) {
            let (next, route) = self.answered(id, caller);
            return (next, None, Some(route));
        }
        let checked: Option<Value> = serde_json::from_slice(bytes).ok();
        let asked = |when: &str| {
            checked
                .as_ref()
                .and_then(|value| value.pointer(when))
                .cloned()
        };
        let taken = step
            .transitions
            .branches
            .iter()
            .find(|branch| asked(&branch.when).is_some_and(|value| chosen(&value)));
        match taken.map(|branch| (branch, branch.route_back)) {
            Some((_, Some(limit))) if self.routed_back(id) >= limit => {
                let open: Vec<String> = step
                    .transitions
                    .branches
                    .iter()
                    .filter(|branch| branch.route_back.is_some())
                    .filter_map(|branch| {
                        let value = asked(&branch.when).filter(chosen)?;
                        Some(format!("from `{}`: {}", branch.to, questions(&value)))
                    })
                    .collect();
                let when = format!(
                    "answers to what `{id}` still needs after {limit} route backs, {}",
                    open.join("; ")
                );
                (BLOCKED.to_owned(), Some(when), None)
            }
            Some((branch, Some(_))) => {
                let first = self.targets(step, bytes).into_iter().next();
                let first = first.unwrap_or_else(|| branch.to.clone());
                (first, None, Some(Route::Back))
            }
            _ => (ordinary(step, bytes), None, None),
        }
    }

    /// The transitions of the current walk: those since the latest changed input restarted the
    /// run from the start step, or all of them.
    pub(super) fn walked(&self) -> &[Transition] {
        let transitions = &self.record.transitions;
        let start = self.record.walk.unwrap_or(0).min(transitions.len());
        &transitions[start..]
    }

    /// The step whose route back to `id` is active: the latest transition into `id` in this walk
    /// from another step, past `id`'s own retries, took that step's `route_back` branch.
    pub(super) fn called_by(&self, id: &str) -> Option<String> {
        let into = self
            .walked()
            .iter()
            .rev()
            .filter(|transition| transition.from != id)
            .find(|transition| transition.to == id)?;
        match into.route {
            Some(Route::Back) => Some(into.from.clone()),
            Some(Route::Next) => self.called_by(&into.from),
            _ => None,
        }
    }

    /// Where step `id`, answering `caller`'s route back, goes next: the next step the caller
    /// asked in workflow order, or back to the caller after the last of them.
    pub(super) fn answered(&self, id: &str, caller: String) -> (String, Route) {
        let asked = self
            .step(&caller)
            .ok()
            .zip(self.asking(&caller))
            .map(|(step, bytes)| self.targets(step, &bytes))
            .unwrap_or_default();
        let later = asked.into_iter().skip_while(|target| target != id).nth(1);
        match later {
            Some(next) => (next, Route::Next),
            None => (caller, Route::Return),
        }
    }

    /// The steps `step`'s output asks through a chosen `route_back` branch, in workflow order.
    fn targets(&self, step: &Step, bytes: &[u8]) -> Vec<String> {
        let checked: Option<Value> = serde_json::from_slice(bytes).ok();
        let asked = |when: &str| checked.as_ref().and_then(|value| value.pointer(when));
        self.workflow
            .steps
            .iter()
            .filter(|target| {
                step.transitions.branches.iter().any(|branch| {
                    branch.route_back.is_some()
                        && branch.to == target.id
                        && asked(&branch.when).is_some_and(chosen)
                })
            })
            .map(|target| target.id.clone())
            .collect()
    }

    /// The output of `caller`'s latest result that took a route back.
    pub(super) fn asking(&self, caller: &str) -> Option<Vec<u8>> {
        let result = self.record.results.iter().rev().find(|result| {
            result.step == caller && result.passed && result.route == Some(Route::Back)
        })?;
        fs::read(self.store.path(result.output.as_ref()?)).ok()
    }

    /// How many times `id` has taken a `route_back` branch in this run, not counting a walk
    /// that reused the result.
    fn routed_back(&self, id: &str) -> u32 {
        let count = self
            .record
            .transitions
            .iter()
            .filter(|transition| {
                transition.from == id && transition.route == Some(Route::Back) && !transition.reused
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

    /// Stops at `id`'s route back limit, waiting for `when`.
    pub(super) fn limited(
        &mut self,
        id: &str,
        passed: bool,
        reused: bool,
        when: String,
    ) -> Result<(), String> {
        self.record.transitions.push(Transition {
            from: id.to_owned(),
            to: BLOCKED.to_owned(),
            passed,
            reused,
            route: None,
        });
        self.block(id, Cause::Attempts, when, Some("Noor".into()))
    }

    /// Moves to `next`. Reaching `complete` requires a passing result for every required check.
    pub(super) fn advance(
        &mut self,
        from: &str,
        next: String,
        passed: bool,
        reused: bool,
        unstarted: Option<String>,
        route: Option<Route>,
    ) -> Result<(), String> {
        self.record.transitions.push(Transition {
            from: from.to_owned(),
            to: next.clone(),
            passed,
            reused,
            route,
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

/// Where a passing result goes outside a route back: the first chosen branch that isn't a route
/// back, or the step's success target.
pub(super) fn ordinary(step: &Step, bytes: &[u8]) -> String {
    let checked: Option<Value> = serde_json::from_slice(bytes).ok();
    step.transitions
        .branches
        .iter()
        .filter(|branch| branch.route_back.is_none())
        .find(|branch| {
            checked
                .as_ref()
                .and_then(|value| value.pointer(&branch.when))
                .is_some_and(chosen)
        })
        .map(|branch| branch.to.clone())
        .or_else(|| step.transitions.success.clone())
        .unwrap_or_else(|| BLOCKED.to_owned())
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
