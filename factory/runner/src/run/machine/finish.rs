//! Settling a step's work: the check on its retained output, the repair task a failure records,
//! and the move to the next step, which reaches `complete` only when every required check passed.
use super::calls::{beside, caller};
use super::pins::Program;
use super::reask::{OWN_OUTPUT, UNLISTED, UNPROVISIONED, expected};
use super::{CANNOT_START, Run};
use crate::pointer;
use crate::run::record::{
    Block, Cause, Checking, Hold, Pending, Repair, Route, Status, StepResult, Transition,
};
use crate::schema::workflow::{BLOCKED, Branch, COMPLETE, Step};
use serde_json::{Value, value::RawValue};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

type BackMove = (String, Option<String>, Option<Route>);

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
                    self.keep_unchecked(pending, cited, spent, Vec::new());
                    return self.block_changed(&pending.step, changed);
                }
                Program::Pinned(check, file) => held = Some((check, file)),
                Program::Unpinned => {}
            }
        }
        let (workflow, step) = self.located(&pending.step)?;
        let validation = self.expand(
            workflow,
            step,
            step.validation.as_deref().unwrap_or_default(),
            &pending.inputs,
            output.as_deref(),
        );
        let bytes = match &output {
            Some(cited) => fs::read(self.store.path(cited)).map_err(|error| error.to_string())?,
            None => Vec::new(),
        };
        // When the step's own command failed, its validation doesn't run.
        let retained = output.is_some().then_some(bytes.as_slice());
        let validated = self.outcome(step, &validation, retained, held, failure)?;
        let (failure, status, named) = (validated.failure, validated.status, validated.named);
        if status == Some(UNPROVISIONED)
            && let Some(cited) = output.as_deref()
        {
            return self.park_unprovisioned(pending, cited, spent, failure, validated.reports);
        }
        let unlisted = status == Some(UNLISTED);
        let own_output = status == Some(OWN_OUTPUT);
        let asked = failure
            .as_ref()
            .and_then(|_| self.ask_again(pending, unlisted));
        let recovery = self.recovery_move(step, &pending.step, validated.recovery)?;
        // A checked recovery request brings new evidence, so it doesn't halt the step.
        let halt = match (&failure, &asked, &recovery) {
            (Some((_, detail)), None, None) => {
                self.halt(step, pending, output.as_deref(), (status, detail), &named)
            }
            _ => None,
        };
        let (recovery, (next, exhausted, route, holds)) = match (recovery, &asked, &halt) {
            (Some((cited, (next, exhausted, route))), ..) => {
                (Some(cited), (next, exhausted, route, None))
            }
            (None, Some(_), _) => (None, (pending.step.clone(), None, None, None)),
            (None, None, Some(_)) => (None, (BLOCKED.to_owned(), None, None, None)),
            (None, None, None) => (
                None,
                self.settled_move(step, &pending.step, failure.is_some(), own_output, &bytes),
            ),
        };
        if let Some(failure) = &failure {
            let role = self.role(step, &next);
            self.record_repair(pending, failure, asked.as_deref(), output.as_deref(), role);
        }
        self.record.budget.settle(pending.reserved, spent);
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs.clone(),
            output,
            recovery,
            validation,
            passed: failure.is_none(),
            next: next.clone(),
            spent,
            prompt: pending.prompt.clone(),
            prompt_file: self.prompt_file(),
            interrupted: false,
            asked_again: asked.is_some(),
            head: pending.head.clone(),
            asked_about: asked,
            reports: pending.reports_with(validated.reports),
            revalidated: None,
            route,
        });
        self.record.pending = None;
        let passed = failure.is_none();
        if passed {
            let at = self.record.results.len() - 1;
            self.record.walked.insert(pending.step.clone(), at);
        }
        if let Some(halt) = halt {
            return self.halted(&pending.step, halt);
        }
        if let Some(when) = exhausted {
            return self.limited(&pending.step, passed, false, when);
        }
        let unstarted = failure
            .map(|(_, detail)| detail)
            .filter(|detail| detail.starts_with(CANNOT_START));
        let why = unstarted.map(Why::Unstarted).or(holds);
        self.advance(&pending.step, next, passed, false, why, route)
    }

    fn record_repair(
        &mut self,
        pending: &Pending,
        (program, actual): &(Vec<String>, String),
        asked: Option<&str>,
        output: Option<&str>,
        role: String,
    ) {
        self.record.repairs.push(Repair {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs.clone(),
            expected: expected(program, asked),
            actual: actual.clone(),
            artifacts: output.map(str::to_owned).into_iter().collect(),
            role,
        });
    }

    fn recovery_move(
        &self,
        step: &Step,
        id: &str,
        request: Option<Value>,
    ) -> Result<Option<(String, BackMove)>, String> {
        let Some(request) = request else {
            return Ok(None);
        };
        let Some(branch) = recovery_branch(step, &request) else {
            return Ok(None);
        };
        if self.called_by(id).is_some() {
            return Ok(None);
        }
        let cited =
            self.store
                .keep_recovery(id, self.location(id), request.to_string().as_bytes())?;
        Ok(Some((cited, self.route_back(step, id, branch, &request))))
    }

    /// The step a settled result moves to, as `next_step` decides it, and why the run waits when
    /// it moves to `blocked`. A checked output that isn't JSON blocks the run on a corrected
    /// output, and the branch that `next_step` chose for a passing output holds the run with the
    /// block it names, so the move and its hold come from one selection.
    fn settled_move(
        &self,
        step: &Step,
        id: &str,
        failed: bool,
        own_output: bool,
        bytes: &[u8],
    ) -> (String, Option<String>, Option<Route>, Option<Why>) {
        if !failed && let Err(problem) = read_checked(step, bytes) {
            return (
                BLOCKED.to_owned(),
                None,
                None,
                Some(Why::Held(Err(problem))),
            );
        }
        let (next, exhausted, route, branch) =
            self.next_step(step, id, failed.then_some(own_output), bytes);
        let holds = branch.and_then(|branch| self.held(id, Some(branch), bytes));
        (next, exhausted, route, holds)
    }

    /// The step a settled result moves to, what the blocked run waits for when a route back is
    /// over its limit, how the move takes part in a route back, and the branch it took when it
    /// took one that isn't a route back. A failure takes the failure transition, a step answering
    /// an active route back goes on to the next step asked or returns to the step that asked, and
    /// otherwise the first chosen branch or success applies. A chosen route back goes first to the
    /// earliest step asked in workflow order.
    pub(super) fn next_step<'a>(
        &self,
        step: &'a Step,
        id: &str,
        failed: Option<bool>,
        bytes: &[u8],
    ) -> (String, Option<String>, Option<Route>, Option<&'a Branch>) {
        if let Some(own_output) = failed {
            return (
                beside(id, failure_target(step, own_output)),
                None,
                None,
                None,
            );
        }
        if let Some(caller) = self.called_by(id) {
            let (next, route) = self.answered(id, caller);
            return (next, None, Some(route), None);
        }
        let checked: Option<Value> = serde_json::from_slice(bytes).ok();
        let branch = taken(step, checked.as_ref(), true);
        if let (Some(branch), Some(checked)) = (branch, checked.as_ref())
            && branch.route_back.is_some()
        {
            let (next, exhausted, route) = self.route_back(step, id, branch, checked);
            return (next, exhausted, route, None);
        }
        (beside(id, &destination(step, branch)), None, None, branch)
    }

    fn route_back(&self, step: &Step, id: &str, branch: &Branch, request: &Value) -> BackMove {
        if let Some(limit) = branch.route_back
            && self.routed_back(id) >= limit
        {
            let open: Vec<String> = step
                .transitions
                .branches
                .iter()
                .filter(|branch| branch.route_back.is_some())
                .filter_map(|branch| {
                    let value = request
                        .pointer(&branch.when)
                        .filter(|value| chosen(value))?;
                    Some(format!("from `{}`: {}", branch.to, questions(value)))
                })
                .collect();
            let when = format!(
                "answers to what `{id}` still needs after {limit} route backs, {}",
                open.join("; ")
            );
            return (BLOCKED.to_owned(), Some(when), None);
        }
        let first = self.targets(id, request).into_iter().next();
        let first = first.unwrap_or_else(|| beside(id, &branch.to));
        (first, None, Some(Route::Back))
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
            .asking(&caller)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(|request| self.targets(&caller, &request))
            .unwrap_or_default();
        let later = asked.into_iter().skip_while(|target| target != id).nth(1);
        match later {
            Some(next) => (next, Route::Next),
            None => (caller, Route::Return),
        }
    }

    /// The steps that the output of step `path` asks through a chosen `route_back` branch, in
    /// the order of the workflow that defines the step, each as a path.
    fn targets(&self, path: &str, request: &Value) -> Vec<String> {
        let Ok((workflow, step)) = self.located(path) else {
            return Vec::new();
        };
        workflow
            .steps
            .iter()
            .filter(|target| {
                step.transitions.branches.iter().any(|branch| {
                    branch.route_back.is_some()
                        && branch.to == target.id
                        && request.pointer(&branch.when).is_some_and(chosen)
                })
            })
            .map(|target| beside(path, &target.id))
            .collect()
    }

    /// The questions of the result of `caller` that took its active route back.
    pub(super) fn asking(&self, caller: &str) -> Option<Vec<u8>> {
        let result = self.routing(caller)?;
        fs::read(self.store.path(result.route_input()?)).ok()
    }

    /// The result of `caller` that took a route back: the one the current walk ran or reused, or
    /// else `caller`'s latest such result.
    pub(super) fn routing(&self, caller: &str) -> Option<&StepResult> {
        let reused = self
            .walked()
            .iter()
            .rev()
            .find(|transition| transition.from == caller && transition.route == Some(Route::Back))
            .is_some_and(|transition| transition.reused);
        let back = |result: &&StepResult| {
            result.route == Some(Route::Back) && result.route_input().is_some()
        };
        if reused {
            return self.walked_result(caller).filter(back);
        }
        self.record
            .results
            .iter()
            .rev()
            .find(|result| result.step == caller && back(result))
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

    /// Why a passing move of step `path` that took `branch` holds the run: why its checked
    /// output, `bytes`, can't be read, as when the result was checked, or the block that `branch`
    /// names in it, with the inputs of the workflow that defines the step. The caller passes the
    /// branch that chose the move's destination, so the hold comes from the same selection.
    pub(super) fn held(&self, path: &str, branch: Option<&Branch>, bytes: &[u8]) -> Option<Why> {
        let (workflow, step) = self.located(path).ok()?;
        if let Err(problem) = read_checked(step, bytes) {
            return Some(Why::Held(Err(problem)));
        }
        hold_of(step, &workflow.inputs, branch?, bytes)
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

    /// Keeps a finished step's result, reported spending, and reports until its check can run.
    fn keep_unchecked(
        &mut self,
        pending: &Pending,
        output: &str,
        spent: u64,
        reports: Vec<String>,
    ) {
        let mut kept = pending.clone();
        kept.checking = Some(Checking {
            output: output.to_owned(),
            spent,
            reports: pending.reports_with(reports),
        });
        self.record.pending = Some(kept);
    }

    /// Keeps the result of a check that couldn't provision its environment, and blocks the run.
    fn park_unprovisioned(
        &mut self,
        pending: &Pending,
        output: &str,
        spent: u64,
        failure: Option<(Vec<String>, String)>,
        reports: Vec<String>,
    ) -> Result<(), String> {
        self.keep_unchecked(pending, output, spent, reports);
        let detail = failure.map(|(_, detail)| detail).unwrap_or_default();
        self.block_unprovisioned(&pending.step, &detail)
    }

    /// Blocks the run at step `id` because its check or command couldn't provision the
    /// environment it needs, as `detail` says. Resuming the run tries it again.
    pub(super) fn block_unprovisioned(&mut self, id: &str, detail: &str) -> Result<(), String> {
        let when = format!("an operator repairs the environment and resumes the run: {detail}");
        self.block(id, Cause::Environment, when, None)
    }

    /// Moves to `next`. Reaching `complete` requires a passing result for every required check.
    /// `why` says what a move to `blocked` waits for beyond a corrected input.
    pub(super) fn advance(
        &mut self,
        from: &str,
        next: String,
        passed: bool,
        reused: bool,
        why: Option<Why>,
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
            let (when, hold) = match why {
                Some(Why::Unstarted(reason)) => {
                    let when = format!("a new run whose step programs start: {reason}");
                    (when, None)
                }
                Some(Why::Held(Err(problem))) => (format!("a corrected output: {problem}"), None),
                Some(Why::Held(Ok(hold))) => {
                    let when = hold.input().map_or_else(
                        || "a corrected input".to_owned(),
                        |input| format!("a new `{input}` input"),
                    );
                    (when, Some(hold))
                }
                None => ("a corrected input".to_owned(), None),
            };
            self.record.status = Status::Blocked;
            self.record.blocked = Some(Block {
                step: from.to_owned(),
                cause: Cause::FailureTransition,
                resume_when: when,
                role: None,
                decision: None,
                check: None,
                hold,
            });
            return self.save();
        }
        if next == COMPLETE {
            let missing = self.missing_checks(from)?;
            if !missing.is_empty() {
                let when = format!("passing results for {}", missing.join(", "));
                return self.block(from, Cause::MissingChecks, when, None);
            }
            // A step of a called workflow completes that workflow, and its call step checks the
            // returned output. The record is saved first, so a run that stops here resumes by
            // returning it (`unreturned`), not by running the step again.
            if let Some(call) = caller(from) {
                self.save()?;
                return self.returned(call, from);
            }
            self.record.status = Status::Complete;
        }
        self.record.current = next;
        self.save()
    }

    /// The required checks of the workflow that defines step `from` that no step of it with a
    /// passing result covers. A result that `revalidate` turned into a failing one no longer
    /// covers its step's checks.
    fn missing_checks(&self, from: &str) -> Result<Vec<String>, String> {
        let (workflow, _) = self.located(from)?;
        let passed: BTreeSet<&String> = workflow
            .steps
            .iter()
            .filter(|step| {
                let path = beside(from, &step.id);
                self.record
                    .results
                    .iter()
                    .any(|result| result.step == path && result.passed)
            })
            .flat_map(|step| &step.checks)
            .collect();
        Ok(workflow
            .required_checks
            .iter()
            .filter(|check| !passed.contains(check))
            .map(|check| format!("`{check}`"))
            .collect())
    }
}

/// Where a failed check sends `step`, before the destination is resolved beside the step: its
/// `output_failure` transition when the check found only the output itself wrong and the step has
/// one, otherwise its `failure` transition, or `blocked` when it has neither.
pub(super) fn failure_target(step: &Step, own_output: bool) -> &str {
    let rules = &step.transitions;
    let output = rules.output_failure.as_deref().filter(|_| own_output);
    output.or(rules.failure.as_deref()).unwrap_or(BLOCKED)
}

/// Where a passing result goes outside a route back, with the branch it takes: the first chosen
/// branch that isn't a route back, or the step's success target and no branch.
pub(super) fn ordinary<'a>(step: &'a Step, bytes: &[u8]) -> (String, Option<&'a Branch>) {
    let checked: Option<Value> = serde_json::from_slice(bytes).ok();
    let branch = taken(step, checked.as_ref(), false);
    (destination(step, branch), branch)
}

/// Where a passing result goes when it takes `branch`, or the step's success target when it
/// takes none.
fn destination(step: &Step, branch: Option<&Branch>) -> String {
    branch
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

/// What, beyond its transition, sends a step's result to `blocked`.
pub(super) enum Why {
    /// The step's own programs couldn't start.
    Unstarted(String),
    /// The branch the checked output took names the output's block: the block, or why it can't
    /// be read.
    Held(Result<Hold, String>),
}

/// The checked output as JSON for a step whose branches read it, or why it isn't JSON. A step
/// without branches reads nothing from its output. An output that passes its check but isn't
/// JSON, such as one with a byte-order mark, a second value, a number past the range of a double,
/// or a lone surrogate, can't take a branch or a route back, so it holds the run rather than
/// taking `success`.
fn read_checked(step: &Step, bytes: &[u8]) -> Result<Option<Value>, String> {
    if step.transitions.branches.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(bytes)
        .map(Some)
        .map_err(|error| format!("the checked output isn't JSON: {error}"))
}

/// The branch a passing checked output takes: the first whose `when` value is `true` or a
/// non-empty array, among all branches or, with `route_backs` false, among those that aren't
/// route backs. Every move picks its branch here once, through `next_step` or `ordinary`, which
/// return the branch with the destination, and the block a branch holds the run with comes from
/// that branch.
fn taken<'a>(step: &'a Step, checked: Option<&Value>, route_backs: bool) -> Option<&'a Branch> {
    step.transitions
        .branches
        .iter()
        .filter(|branch| route_backs || branch.route_back.is_none())
        .find(|branch| {
            checked
                .and_then(|value| value.pointer(&branch.when))
                .is_some_and(chosen)
        })
}

/// A checked recovery request can choose only route backs in the run's pinned workflow.
fn recovery_branch<'a>(step: &'a Step, request: &Value) -> Option<&'a Branch> {
    let envelope = request.as_object()?;
    if envelope.len() != 1 {
        return None;
    }
    let needs = envelope.get("needs_evidence")?.as_object()?;
    let branches = || {
        step.transitions
            .branches
            .iter()
            .filter(|branch| branch.route_back.is_some())
    };
    if needs.iter().any(|(name, questions)| {
        !questions.is_array()
            || !branches().any(|branch| {
                pointer::tokens(&branch.when)
                    .is_some_and(|tokens| tokens == ["needs_evidence", name])
            })
    }) {
        return None;
    }
    branches().find(|branch| request.pointer(&branch.when).is_some_and(chosen))
}

/// The block at the branch's `hold` pointer in `checked`, the checked output, or why it can't
/// be read or can't resume the run. A block that names an input names an input of the workflow
/// that defines `step`, which `step` reads, because only a new version of such an input runs the
/// step again. `None` when the branch names no block.
fn hold_of(step: &Step, inputs: &[String], branch: &Branch, checked: &[u8]) -> Option<Why> {
    let pointer = branch.hold.as_deref()?;
    let reads = |input: &str| {
        inputs.iter().any(|name| name == input)
            && step.inputs.iter().flatten().any(|read| read == input)
    };
    let text = std::str::from_utf8(checked).ok();
    let block = text
        .and_then(|text| written_at(text, pointer))
        .ok_or_else(|| format!("the checked output has no block at `{pointer}`"))
        .and_then(|block| {
            Hold::read(block.get())
                .map_err(|error| format!("the block at `{pointer}` is malformed: {error}"))
        })
        .and_then(|block| match block.input() {
            Some(input) if !reads(&input) => Err(format!(
                "the block at `{pointer}` names input `{input}`, which isn't a workflow input \
                 that step `{}` reads, so a new version of it can't resume the run",
                step.id
            )),
            _ => Ok(block),
        });
    Some(Why::Held(block))
}

/// The JSON text at `pointer` in `text`, one JSON value, where `Value::pointer` finds a value: a
/// token reads an object's member, the last of that name, or an array's item by its index.
fn written_at<'a>(text: &'a str, pointer: &str) -> Option<&'a RawValue> {
    let root: &RawValue = serde_json::from_str(text).ok()?;
    if pointer.is_empty() {
        return Some(root);
    }
    let mut tokens = pointer.strip_prefix('/')?.split('/');
    tokens.try_fold(root, |value: &'a RawValue, token| {
        let token = token.replace("~1", "/").replace("~0", "~");
        if let Ok(object) = serde_json::from_str::<BTreeMap<String, &RawValue>>(value.get()) {
            return object.get(&token).copied();
        }
        let list: Vec<&RawValue> = serde_json::from_str(value.get()).ok()?;
        let leading = token.starts_with('+') || (token.starts_with('0') && token.len() > 1);
        list.get(token.parse::<usize>().ok().filter(|_| !leading)?)
            .copied()
    })
}
