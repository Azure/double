//! Agent and child-workflow work: its work order and prompt, and how the dispatched work ends.
use super::{Recovered, Run};
use crate::{
    run::{
        record::{Change, Pending},
        report::reported,
    },
    schema::workflow::{Kind, Step},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

impl Run {
    /// The work order for a dispatched agent or child workflow. `output` is where the work's
    /// result goes when the runner dispatches it; `submit` accepts a result from any file.
    pub(super) fn order(&self, step: &Step, pending: &Pending) -> Value {
        let inputs: BTreeMap<&String, PathBuf> = pending
            .inputs
            .iter()
            .map(|(name, cited)| (name, self.store.path(cited)))
            .collect();
        let output = self
            .store
            .cite(&format!("{}/output.json", self.dispatch(&step.id)));
        json!({
            "run": self.record.run,
            "step": step.id,
            "agent": step.agent,
            "workflow": step.workflow,
            "attempt": pending.attempt,
            "inputs": inputs,
            "repairs": self.repair_orders(&step.id, &pending.inputs),
            "prompt": pending.prompt.as_ref().map(|cited| self.store.path(cited)),
            "output": self.store.path(&output),
            "minutes": step.limits.minutes,
            "reserved": pending.reserved,
            "route_back": self.route_backs(step),
        })
    }

    /// The step's route backs as `{"to": target, "when": pointer}`, in the workflow order of their
    /// targets, so a dispatch program can turn a question its agent asks into a route back.
    fn route_backs(&self, step: &Step) -> Vec<Value> {
        let branches = &step.transitions.branches;
        self.workflow
            .steps
            .iter()
            .filter_map(|target| {
                branches
                    .iter()
                    .find(|branch| branch.route_back.is_some() && branch.to == target.id)
            })
            .map(|branch| json!({ "to": branch.to, "when": branch.when }))
            .collect()
    }

    /// The directory, relative to the run, for the step's next dispatch: its prompt, work
    /// order, output, and logs. Its number is the step's next result number, the first output
    /// location tried.
    fn dispatch(&self, id: &str) -> String {
        format!("dispatch/{id}/{}", self.location(id))
    }

    /// Expands the step's prompt template, `factory/prompts/<workflow>/<step>.md` under the
    /// working directory, by replacing each `{input:NAME}` with the input's retained file,
    /// adds the step's repair tasks, and retains the result. A step without a template is
    /// dispatched without a prompt; its work order still lists the repair tasks.
    pub(super) fn prompt(
        &self,
        id: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<String>, String> {
        let template = self
            .record
            .workdir
            .join("factory")
            .join("prompts")
            .join(&self.workflow.name)
            .join(format!("{id}.md"));
        let text = match fs::read_to_string(&template) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                let template = template.display();
                return Err(format!("cannot read the prompt `{template}`: {error}"));
            }
        };
        let mut expanded = inputs.iter().fold(text, |text, (name, cited)| {
            let file = self.store.path(cited).display().to_string();
            text.replace(&format!("{{input:{name}}}"), &file)
        });
        // A step reads the output of a step that routes back to it, and its own earlier output,
        // only during a route back, or, with `reads_own_output`, once it has an earlier output.
        // Its own placeholder reads `none` otherwise, also in a newer prompt that a run pinned to
        // a workflow without `reads_own_output` dispatches.
        let routed = self
            .workflow
            .routed_from(id)
            .map(|source| source.id.as_str());
        for name in routed.chain([id]) {
            expanded = expanded.replace(&format!("{{input:{name}}}"), "none");
        }
        expanded.push_str(&self.repair_section(id, inputs));
        let relative = format!("{}/prompt.md", self.dispatch(id));
        self.store.retain(&relative, expanded.as_bytes()).map(Some)
    }

    /// The dispatched work awaiting a result for step `id`.
    fn dispatched(&self, id: &str) -> Result<Pending, String> {
        match &self.record.pending {
            Some(pending) if pending.step == id && pending.checking.is_some() => Err(format!(
                "step `{id}`'s result is recorded and waits for `runner pin` to check it"
            )),
            Some(pending) if pending.step == id && self.step(id)?.kind != Some(Kind::Command) => {
                Ok(pending.clone())
            }
            _ => Err(format!(
                "step `{id}` has no dispatched work awaiting a result"
            )),
        }
    }

    /// Records an agent's output for its dispatched step and checks it. `command` is recorded
    /// with the attempt it ends and the spending it reports, in the same save as the result.
    pub(crate) fn submit(
        &mut self,
        id: &str,
        output: &Path,
        spent: u64,
        command: Vec<String>,
    ) -> Result<bool, String> {
        let pending = self.dispatched(id)?;
        let bytes = fs::read(output).map_err(|error| format!("cannot read the output: {error}"))?;
        let changed = Change::Submitted {
            step: pending.step,
            attempt: pending.attempt,
            spent,
        };
        let submitted = super::evidence::invocation(command, Some(changed))?;
        self.record.invocations.push(submitted);
        self.complete(id, Some(&bytes), Some(spent), None)
    }

    /// Records how dispatched work ended and checks any output. A `failure`, which names the
    /// program that failed and what went wrong, skips the check.
    /// Spending the work didn't report counts as its whole reservation. Returns whether the
    /// result passed.
    pub(crate) fn complete(
        &mut self,
        id: &str,
        output: Option<&[u8]>,
        spent: Option<u64>,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<bool, String> {
        let pending = self.dispatched(id)?;
        let output = output
            .map(|bytes| self.retain_output(&pending, bytes))
            .transpose()?;
        let spent = spent.unwrap_or(pending.reserved);
        self.finish(&pending, output, spent, failure)?;
        Ok(self
            .record
            .results
            .last()
            .is_some_and(|result| result.passed))
    }

    /// Cancels dispatched work that never started, such as when the dispatch program can't
    /// be found or reports that it couldn't start the work. Nothing was spent, so the
    /// reservation is released and no attempt is counted.
    pub(crate) fn release(&mut self, id: &str) -> Result<(), String> {
        let pending = self.dispatched(id)?;
        self.record.budget.settle(pending.reserved, 0);
        self.record.pending = None;
        self.save()
    }

    /// Settles dispatched work left by a runner process that stopped, as after any
    /// interruption, charging it as its dispatch program's saved report says. Use it only when
    /// no other process can still submit the work's result.
    pub(crate) fn recover(&mut self, recovered: Recovered) -> Result<(), String> {
        match self.record.pending.clone() {
            Some(pending) if pending.checking.is_none() => self.interrupted(pending, recovered),
            _ => Ok(()),
        }
    }

    /// Where the pending attempt's dispatch keeps its work order and the dispatch program's
    /// logs. `None` when nothing is pending or the pending step is a command.
    pub(crate) fn pending_dispatch(&self) -> Option<PathBuf> {
        let pending = self.record.pending.as_ref()?;
        let step = self.step(&pending.step).ok()?;
        if step.kind == Some(Kind::Command) {
            return None;
        }
        Some(self.store.path(&self.store.cite(&self.dispatch(&step.id))))
    }

    /// The file the pending attempt's dispatch program reported giving the agent in place of
    /// its prompt, cited when it lies under the state directory and as reported otherwise.
    pub(super) fn prompt_file(&self) -> Option<String> {
        let folder = self.pending_dispatch()?;
        let file = reported(&folder.join("stdout.log")).prompt?;
        Some(self.store.citation(Path::new(&file)).unwrap_or(file))
    }
}
