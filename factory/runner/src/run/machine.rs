//! Run transitions. Only checks advance a step: the runner runs the step's validation command
//! on the retained output, and an agent's own report of success changes nothing.
mod evidence;
mod interruption;
mod process;
mod work;

pub(crate) use interruption::Recovered;

use process::{limit, outcome};

use super::record::{
    Block, Cause, Invocation, Pending, Record, Repair, Status, StepResult, Store, Transition,
};
use crate::schema::{
    workflow::{BLOCKED, COMPLETE, Kind, Step, Workflow},
    yaml,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

/// How the error for a program that couldn't start begins.
const CANNOT_START: &str = "cannot start `";

/// What `next` stopped at.
#[derive(Debug)]
pub(crate) enum Stop {
    /// Agent or child-workflow work to dispatch, with its reservation already recorded.
    Dispatch(Value),
    Blocked(Block),
    Complete,
    /// The step the caller asked to stop before would begin a new attempt. Nothing is reserved
    /// for it and the run stays running.
    Paused(String),
}

/// What a new run starts from: the flags `runner start` and `runner run` share.
#[derive(Debug)]
pub(crate) struct Start<'a> {
    /// The state directory, outside every Git working tree.
    pub(crate) state: &'a Path,
    /// The run's ID.
    pub(crate) id: &'a str,
    /// The workflow file.
    pub(crate) definition: &'a Path,
    /// The budget, in spending units.
    pub(crate) budget: u64,
    /// The directory step programs run in.
    pub(crate) workdir: &'a Path,
    /// Each named input and the file that supplies it.
    pub(crate) inputs: &'a [(String, PathBuf)],
    /// The whole command line that starts the run, as the runner received it.
    pub(crate) command: &'a [String],
}

/// A loaded run: the store, the record's version, and the workflow it was started with.
#[derive(Debug)]
pub(crate) struct Run {
    store: Store,
    version: u64,
    pub(crate) record: Record,
    workflow: Workflow,
    /// The step this process stops before, for `runner run --stop-before`. Not recorded.
    stop_before: Option<String>,
}

impl Run {
    pub(crate) fn open(state: &Path, id: &str) -> Result<Self, String> {
        let store = Store::open(state, id)?;
        let (version, record) = store.load()?;
        let workflow = parse(&record.workflow)?;
        Ok(Self {
            store,
            version,
            record,
            workflow,
            stop_before: None,
        })
    }

    /// Makes `next` stop where step `id` would begin a new attempt.
    pub(crate) fn stop_before(&mut self, id: &str) -> Result<(), String> {
        self.step(id)?;
        self.stop_before = Some(id.to_owned());
        Ok(())
    }

    /// Checks that the valid workflow at `definition` has step `id`, so a command that names a
    /// step can be refused before it creates a run.
    pub(crate) fn defines(definition: &Path, id: &str) -> Result<(), String> {
        crate::validate::validate(definition).map_err(|findings| findings.join("\n"))?;
        let text = fs::read_to_string(definition).map_err(|error| error.to_string())?;
        if parse(&text)?.steps.iter().any(|step| step.id == id) {
            Ok(())
        } else {
            Err(format!("the workflow has no step `{id}`"))
        }
    }

    /// Starts a run from a valid workflow, recording the start command as the command that
    /// started it. The state directory must be outside every Git working tree, so the run never
    /// writes into the repository.
    pub(crate) fn start(options: &Start<'_>) -> Result<Self, String> {
        let Start {
            state,
            id,
            definition,
            budget,
            workdir,
            inputs,
            command,
        } = *options;
        let text = fs::read_to_string(definition)
            .map_err(|error| format!("cannot read the workflow: {error}"))?;
        let folder = definition.parent().unwrap_or_else(|| Path::new("."));
        crate::validate::validate_text(&text, folder).map_err(|findings| findings.join("\n"))?;
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.is_empty() {
            return Err(format!(
                "run ID `{id}` must use only ASCII letters, digits, or hyphens"
            ));
        }
        let resolved = resolve(state)?;
        if let Some(tree) = resolved.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(format!(
                "the state directory is inside the Git working tree `{}`; keep run records outside the repository",
                tree.display()
            ));
        }
        let workflow = parse(&text)?;
        // Every input is checked and read before the run directory exists, so a mistake in
        // the command line leaves nothing behind.
        let supplied = inputs
            .iter()
            .map(|(name, file)| Ok((name, read_input(&workflow, name, file)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let mut run = Self {
            store: Store::create(state, id)?,
            version: 0,
            record: Record {
                run: id.to_owned(),
                workflow: text,
                workdir: std::path::absolute(workdir).map_err(|error| error.to_string())?,
                status: Status::Running,
                current: workflow.start.clone(),
                inputs: BTreeMap::new(),
                budget: super::spending::Budget {
                    authorized: budget,
                    ..Default::default()
                },
                pending: None,
                blocked: None,
                results: Vec::new(),
                transitions: Vec::new(),
                repairs: Vec::new(),
                invocations: vec![Invocation {
                    command: command.to_vec(),
                }],
                actions: Vec::new(),
            },
            workflow,
            stop_before: None,
        };
        for (name, bytes) in supplied {
            run.retain_input(name, &bytes)?;
        }
        run.save()?;
        Ok(run)
    }

    fn save(&mut self) -> Result<(), String> {
        self.store.save(self.version + 1, &self.record)?;
        self.version += 1;
        Ok(())
    }

    fn step(&self, id: &str) -> Result<&Step, String> {
        self.workflow
            .steps
            .iter()
            .find(|step| step.id == id)
            .ok_or_else(|| format!("the workflow has no step `{id}`"))
    }

    /// Takes steps until the run needs agent work, is blocked, or is complete. Each change is
    /// durable before the action it allows, so a restart never repeats or loses a paid dispatch.
    pub(crate) fn next(&mut self) -> Result<Stop, String> {
        loop {
            match self.record.status {
                Status::Complete => return Ok(Stop::Complete),
                Status::Blocked => {
                    let block = self.record.blocked.clone();
                    return block
                        .map(Stop::Blocked)
                        .ok_or("blocked without a cause".into());
                }
                Status::Running => {}
            }
            if let Some(pending) = self.record.pending.clone() {
                let step = self.step(&pending.step)?;
                if step.kind != Some(Kind::Command) {
                    return Ok(Stop::Dispatch(self.order(step, &pending)));
                }
                self.interrupted(pending, Recovered::Unknown)?;
                continue;
            }
            let id = self.record.current.clone();
            let step = self.step(&id)?;
            let inputs = match self.resolve(step) {
                Ok(inputs) => inputs,
                Err(missing) => {
                    // `start` refuses a definition that reads a step output before that step
                    // passes, so the missing input is a workflow input that `supply` provides.
                    let when = format!("`{missing}` has a checked value");
                    self.block(&id, Cause::MissingInput, when, None)?;
                    continue;
                }
            };
            if let Some(result) = self.reusable(&id, &inputs).filter(|_| self.walking(&id)) {
                let next = result.next.clone();
                self.advance(&id, next, true, true, None)?;
                continue;
            }
            if self.stop_before.as_deref() == Some(id.as_str()) {
                return Ok(Stop::Paused(id));
            }
            self.begin(&id, inputs)?;
        }
    }

    /// Checks the attempt and spending limits, then records the reservation before acting.
    fn begin(&mut self, id: &str, inputs: BTreeMap<String, String>) -> Result<(), String> {
        let step = self.step(id)?;
        let (limit, needed) = (
            step.limits.attempts.unwrap_or(1),
            step.limits.spending.unwrap_or(0),
        );
        let command = step.kind == Some(Kind::Command);
        let agent = step.kind == Some(Kind::Agent);
        let (tried, counted) = self.attempts(id, &inputs);
        if counted >= limit {
            let when = "a corrected input after diagnosis".to_owned();
            return self.block(id, Cause::Attempts, when, Some("Noor".into()));
        }
        if let Err(decision) = self.record.budget.reserve(needed) {
            let when = format!(
                "an operator authorizes at least {} more",
                decision.needed - decision.remaining
            );
            self.record.status = Status::Blocked;
            self.record.blocked = Some(Block {
                step: id.to_owned(),
                cause: Cause::Spending,
                resume_when: when,
                role: None,
                decision: Some(decision),
            });
            return self.save();
        }
        let prompt = if agent {
            self.prompt(id, &inputs)?
        } else {
            None
        };
        let pending = Pending {
            step: id.to_owned(),
            attempt: tried + 1,
            inputs,
            reserved: needed,
            prompt,
        };
        self.record.pending = Some(pending.clone());
        self.save()?;
        if command {
            self.execute(&pending)
        } else {
            Ok(())
        }
    }

    /// Counts attempts on the same inputs; a changed input starts a new count. Returns every
    /// attempt, which numbers the next one, and those that count toward the attempt limit:
    /// all but interrupted ones that were charged something, which the budget bounds instead.
    fn attempts(&self, id: &str, inputs: &BTreeMap<String, String>) -> (u32, u32) {
        let same = || {
            self.record
                .results
                .iter()
                .filter(|result| result.step == id && &result.inputs == inputs)
        };
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let limited = |result: &&StepResult| !result.interrupted || result.spent == 0;
        (count(same().count()), count(same().filter(limited).count()))
    }

    fn block(
        &mut self,
        id: &str,
        cause: Cause,
        when: String,
        role: Option<String>,
    ) -> Result<(), String> {
        self.record.status = Status::Blocked;
        self.record.blocked = Some(Block {
            step: id.to_owned(),
            cause,
            resume_when: when,
            role,
            decision: None,
        });
        self.save()
    }

    /// Maps each step input to its retained file: a workflow input's latest version, or the
    /// output of another step's latest passing result.
    fn resolve(&self, step: &Step) -> Result<BTreeMap<String, String>, String> {
        let mut inputs = BTreeMap::new();
        for name in step.inputs.iter().flatten() {
            let cited = if self.workflow.inputs.contains(name) {
                self.record
                    .inputs
                    .get(name)
                    .map(|version| format!("runs/{}/inputs/{name}/{version}", self.record.run))
            } else {
                self.record
                    .results
                    .iter()
                    .rev()
                    .find(|result| &result.step == name && result.passed)
                    .and_then(|result| result.output.clone())
            };
            inputs.insert(name.clone(), cited.ok_or_else(|| name.clone())?);
        }
        Ok(inputs)
    }

    /// Whether `next` reached `id` while `supply` walks the run again from the start step, the
    /// only time an earlier pass stands. A transition from a step that ran, such as a failure or
    /// branch that routes back, asks `id` for new work, and so does a walk that already reused it
    /// and has come round again.
    fn walking(&self, id: &str) -> bool {
        let mut transitions = self.record.transitions.iter().rev().peekable();
        if transitions
            .peek()
            .is_some_and(|last| last.to == id && !last.reused)
        {
            return false;
        }
        !transitions
            .take_while(|transition| transition.reused)
            .any(|transition| transition.from == id)
    }

    fn reusable(&self, id: &str, inputs: &BTreeMap<String, String>) -> Option<&StepResult> {
        self.record
            .results
            .iter()
            .rev()
            .find(|result| result.step == id && result.passed && &result.inputs == inputs)
    }

    /// Runs a command step whose reservation is recorded, then checks and records its output.
    fn execute(&mut self, pending: &Pending) -> Result<(), String> {
        let step = self.step(&pending.step)?;
        let argv = self.expand(
            step.command.as_deref().unwrap_or_default(),
            &pending.inputs,
            None,
        );
        let (stdout, failure) = outcome(&argv, self.spawn(&argv, None, limit(step)));
        let output = self.retain_output(pending, &stdout)?;
        let failure = failure.map(|detail| (argv, detail));
        self.finish(pending, Some(output), pending.reserved, failure)
    }

    /// The step's next result number. It numbers the step's next dispatch directory and is the
    /// first output location tried. It follows the step's result count and the highest number
    /// any of its results cites, so a skipped number never lets a new result cite a location an
    /// earlier result or a dependent step already cites.
    fn location(&self, id: &str) -> usize {
        let results = || {
            self.record
                .results
                .iter()
                .filter(|result| result.step == id)
        };
        let cited = results()
            .filter_map(|result| result.output.as_deref())
            .filter_map(|output| output.rsplit('/').next()?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        cited.max(results().count()) + 1
    }

    /// Keeps an output at the step's first free location from its next result number on.
    fn retain_output(&self, pending: &Pending, bytes: &[u8]) -> Result<String, String> {
        let first = u32::try_from(self.location(&pending.step))
            .map_err(|error| format!("step `{}` has too many results: {error}", pending.step))?;
        self.store.keep_output(&pending.step, first, bytes)
    }

    /// Settles spending, runs the validation command on the retained output, and takes the
    /// success or failure transition. A failure also records a repair task. `failure` names the
    /// step's own command and what went wrong when that command failed.
    fn finish(
        &mut self,
        pending: &Pending,
        output: Option<String>,
        spent: u64,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<(), String> {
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
            (None, Some(_)) => outcome(
                &validation,
                self.spawn(&validation, Some(&bytes), limit(step)),
            )
            .1
            .map(|detail| (validation.clone(), detail)),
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
            interrupted: false,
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
    fn role(&self, step: &Step, next: &str) -> String {
        self.step(next)
            .ok()
            .and_then(|target| target.agent.clone())
            .or_else(|| step.agent.clone())
            .unwrap_or_else(|| "Noor".into())
    }

    /// Moves to `next`. Reaching `complete` requires a passing result for every required check.
    fn advance(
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

    fn missing_checks(&self) -> Vec<String> {
        let passed: BTreeSet<&String> = self
            .workflow
            .steps
            .iter()
            .filter(|step| {
                self.record
                    .transitions
                    .iter()
                    .any(|transition| transition.from == step.id && transition.passed)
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

    /// Supplies or changes a workflow input. A change restarts the walk from the start step, so
    /// results whose inputs still match are reused and only dependent steps run again.
    pub(crate) fn supply(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if let Some(pending) = &self.record.pending {
            return Err(format!(
                "step `{}` is awaiting its result; {} before changing inputs",
                pending.step,
                if self.step(&pending.step)?.kind == Some(Kind::Command) {
                    "run `next` to settle it"
                } else {
                    "submit it, or end it with `runner settle` if no process will"
                }
            ));
        }
        let bytes = read_input(&self.workflow, name, file)?;
        if !self.retain_input(name, &bytes)? {
            return Ok(false);
        }
        self.record.current = self.workflow.start.clone();
        self.record.status = Status::Running;
        self.record.blocked = None;
        self.save()?;
        Ok(true)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    fn retain_input(&mut self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let first = latest.map_or(1, |version| version + 1);
        let version = self.store.retain_input(name, first, bytes)?;
        self.record.inputs.insert(name.to_owned(), version);
        Ok(true)
    }

    /// Adds spending authorization and lifts a block that was waiting for it.
    pub(crate) fn authorize(&mut self, amount: u64) -> Result<(), String> {
        self.record.budget.authorize(amount)?;
        if self
            .record
            .blocked
            .as_ref()
            .is_some_and(|block| block.cause == Cause::Spending)
        {
            self.record.blocked = None;
            self.record.status = Status::Running;
        }
        self.save()
    }
}

/// Reads an input file after checking that the workflow defines the input.
fn read_input(workflow: &Workflow, name: &str, file: &Path) -> Result<Vec<u8>, String> {
    if !workflow.inputs.iter().any(|input| input == name) {
        return Err(format!(
            "`{name}` is not an input of workflow `{}`",
            workflow.name
        ));
    }
    fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))
}

/// Makes `path` absolute and resolves `..` and symbolic links in the part of it that exists.
/// The part that doesn't exist yet can't contain a link, so it is resolved by its names.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Prefix(_) | Component::RootDir => resolved.push(component),
            Component::Normal(name) => {
                resolved.push(name);
                if let Ok(real) = fs::canonicalize(&resolved) {
                    resolved = real;
                }
            }
        }
    }
    Ok(resolved)
}

fn parse(text: &str) -> Result<Workflow, String> {
    yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| format!("invalid workflow: {error}"))
}
