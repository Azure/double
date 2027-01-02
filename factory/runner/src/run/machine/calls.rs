//! Call steps. A `workflow` step runs its workflow's steps in the same run, each under the step
//! path `CALL/STEP`, and takes the output of the step that completes that workflow as its own
//! result, which its check then checks.
use super::Run;
use crate::{
    run::record::{Cause, Pending},
    schema::workflow::{BLOCKED, COMPLETE, Derived, Step, Workflow},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

/// The call step whose workflow defines step `path`; `None` for a step of the run's workflow.
pub(super) fn caller(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(call, _)| call)
}

/// The path of `id`, a step of the workflow that defines step `path`, or `complete` or
/// `blocked` as they are.
pub(super) fn beside(path: &str, id: &str) -> String {
    match caller(path) {
        Some(call) if id != COMPLETE && id != BLOCKED => format!("{call}/{id}"),
        _ => id.to_owned(),
    }
}

/// Whether call step `step` passes its own input `name` to its workflow.
fn passes(step: &Step, name: &str) -> bool {
    step.inputs.iter().flatten().any(|input| input == name)
}

/// Adds to `taken` each input that call step `step`'s workflow, or a workflow it calls in turn,
/// takes from the run: one its call step neither passes nor derives.
pub(super) fn taken<'w>(
    children: &'w BTreeMap<String, Workflow>,
    step: &'w Step,
    taken: &mut BTreeSet<&'w str>,
) {
    let Some(child) = step.workflow.as_deref().and_then(|name| children.get(name)) else {
        return;
    };
    for name in &child.inputs {
        if !passes(step, name) && !step.derived_inputs.contains_key(name) {
            taken.insert(name);
        }
    }
    for inner in &child.steps {
        self::taken(children, inner, taken);
    }
}

/// Refuses a call step that derives a name its workflow doesn't take, or that passes an input
/// that its workflow, or one it calls in turn, also takes from the run, because one name would
/// cite two files.
pub(super) fn refuse_unmatched(
    workflow: &Workflow,
    children: &BTreeMap<String, Workflow>,
) -> Result<(), String> {
    let workflows = std::iter::once(workflow).chain(children.values());
    for step in workflows.flat_map(|workflow| &workflow.steps) {
        let Some(child) = step.workflow.as_deref().and_then(|name| children.get(name)) else {
            continue;
        };
        let id = &step.id;
        if let Some(name) = step
            .derived_inputs
            .keys()
            .find(|name| !child.inputs.contains(name))
        {
            let called = &child.name;
            return Err(format!(
                "step `{id}` derives `{name}`, which is not an input of workflow `{called}`"
            ));
        }
        let mut from_run = BTreeSet::new();
        taken(children, step, &mut from_run);
        if let Some(name) = from_run.into_iter().find(|name| passes(step, name)) {
            return Err(format!(
                "step `{id}` passes `{name}`, and a workflow it calls takes `{name}` from the run; \
                 pass it on at each call step instead"
            ));
        }
    }
    Ok(())
}

impl Run {
    /// The workflow that defines step `path`, and the step.
    pub(super) fn located(&self, path: &str) -> Result<(&Workflow, &Step), String> {
        let unknown = || format!("the workflow has no step `{path}`");
        let mut workflow = &self.workflow;
        let mut parts = path.split('/').peekable();
        while let Some(id) = parts.next() {
            let step = workflow
                .steps
                .iter()
                .find(|step| step.id == id)
                .ok_or_else(unknown)?;
            if parts.peek().is_none() {
                return Ok((workflow, step));
            }
            let name = step.workflow.as_deref().ok_or_else(unknown)?;
            workflow = self.children.get(name).ok_or_else(|| {
                format!("the run keeps no workflow `{name}` for step `{id}`; start a new run")
            })?;
        }
        Err(unknown())
    }

    /// The retained file for input `name` of step `path`: the output of another step's passing
    /// result that the current walk ran or reused, or else of its latest passing result, or an
    /// input of the workflow that defines the step. A workflow input comes from the call step
    /// that runs the workflow when that step passes or derives it, and from the run's inputs
    /// otherwise. `None` when it has no file yet.
    pub(super) fn cited(&self, path: &str, name: &str) -> Result<Option<String>, String> {
        let (workflow, _) = self.located(path)?;
        if !workflow.inputs.iter().any(|input| input == name) {
            let other = beside(path, name);
            let walked = self
                .walked_result(&other)
                .and_then(|result| result.output.clone());
            return Ok(walked.or_else(|| self.passed_output(&other)));
        }
        let Some(call) = caller(path) else {
            return Ok(self.run_input(name));
        };
        let (_, step) = self.located(call)?;
        if passes(step, name) {
            self.cited(call, name)
        } else if let Some(derived) = step.derived_inputs.get(name) {
            self.derive(call, name, derived)
        } else {
            Ok(self.run_input(name))
        }
    }

    /// Whether step `path` reads `name` from a run input, so that `supply` changes it: an input
    /// of its workflow that each call step above it passes on or takes from the run.
    pub(super) fn is_run_input(&self, path: &str, name: &str) -> bool {
        let Ok((workflow, _)) = self.located(path) else {
            return false;
        };
        if !workflow.inputs.iter().any(|input| input == name) {
            return false;
        }
        let Some(call) = caller(path) else {
            return true;
        };
        self.located(call).is_ok_and(|(_, step)| {
            if passes(step, name) {
                self.is_run_input(call, name)
            } else {
                !step.derived_inputs.contains_key(name)
            }
        })
    }

    /// The latest version of run input `name`.
    pub(super) fn run_input(&self, name: &str) -> Option<String> {
        let version = self.record.inputs.get(name)?;
        Some(format!("runs/{}/inputs/{name}/{version}", self.record.run))
    }

    /// Keeps the value at `derived.at` in call step `call`'s input `derived.from` as the file
    /// for the derived input `name`: a string as its text, and any other value as JSON. The
    /// same value keeps the same file.
    fn derive(&self, call: &str, name: &str, derived: &Derived) -> Result<Option<String>, String> {
        let Some(source) = self.cited(call, &derived.from)? else {
            return Ok(None);
        };
        let (from, at) = (&derived.from, &derived.at);
        let unread = |detail: String| {
            format!("step `{call}` can't derive input `{name}` from `{from}` at `{at}`: {detail}")
        };
        let bytes =
            fs::read(self.store.path(&source)).map_err(|error| unread(error.to_string()))?;
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|error| unread(error.to_string()))?;
        let found = value
            .pointer(at)
            .ok_or_else(|| unread(format!("`{source}` has no value there")))?;
        let bytes = match found {
            Value::String(text) => text.clone().into_bytes(),
            other => serde_json::to_vec_pretty(other).map_err(|error| unread(error.to_string()))?,
        };
        self.store
            .keep_output(&format!("{call}/{name}"), 1, &bytes)
            .map(Some)
    }

    /// The call step that hasn't yet taken the output of `id`, the step of its workflow whose
    /// transition to `complete` is the last one of the current walk: a run that stopped after
    /// that save resumes by returning the output, without running `id` again. A changed input
    /// starts a new walk, where `id` runs again on it.
    pub(super) fn unreturned(&self, id: &str) -> Option<String> {
        let last = self.walked().last()?;
        let call = caller(id)?;
        (last.from == id && last.to == COMPLETE && last.passed).then(|| call.to_owned())
    }

    /// Records the output of `last`, the step that completed the workflow call step `call` runs,
    /// as `call`'s next result, and checks it with `call`'s check.
    pub(super) fn returned(&mut self, call: &str, last: &str) -> Result<(), String> {
        let output = self
            .passed_output(last)
            .ok_or_else(|| format!("step `{last}` completed its workflow without an output"))?;
        let inputs = match self.resolve(call)? {
            Ok(inputs) => inputs,
            Err(missing) => {
                let when = format!("`{missing}` has a checked value");
                return self.block(call, Cause::MissingInput, when, None);
            }
        };
        let bytes = fs::read(self.store.path(&output)).map_err(|error| error.to_string())?;
        let pending = Pending {
            step: call.to_owned(),
            attempt: self.attempts(call, &inputs).0 + 1,
            inputs,
            reserved: 0,
            prompt: None,
            checking: None,
            head: None,
            answers: false,
        };
        let output = self.retain_output(&pending, &bytes)?;
        self.finish(&pending, Some(output), 0, None, false)
    }
}
