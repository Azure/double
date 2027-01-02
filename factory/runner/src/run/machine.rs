//! Run transitions. Only checks advance a step: the runner runs the step's validation command
//! on the retained output, and an agent's own report of success changes nothing.
mod calls;
mod changes;
mod evidence;
mod finish;
mod halt;
mod interruption;
mod pins;
mod process;
mod progress;
mod reask;
mod recheck;
mod repairs;
mod work;

pub(crate) use evidence::ending;
pub(crate) use interruption::Recovered;
pub(crate) use progress::Progress;

use process::{limit, outcome};
use reask::{UNPROVISIONED, exit_status};

use super::record::{Block, Cause, Change, Pending, Record, Route, Status, StepResult, Store};
use crate::schema::workflow::{BLOCKED, Kind, Step, Workflow};
use factory_schemas::yaml;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

/// How the error for a program that couldn't start begins.
const CANNOT_START: &str = "cannot start `";

/// Where a reused result leads, how the move takes part in a route back, what the run waits for
/// when the move stops at its route back limit, and why a move to `blocked` holds the run.
type Replayed = (String, Option<Route>, Option<String>, Option<finish::Why>);

/// Checks that `id` can name a run: ASCII letters, digits, and hyphens, so it is one directory
/// under the state directory's `runs`.
pub(crate) fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(format!(
            "run ID `{id}` must use only ASCII letters, digits, or hyphens"
        ));
    }
    Ok(())
}

/// What `next` stopped at.
#[derive(Debug)]
pub(crate) enum Stop {
    /// Agent work to dispatch, with its reservation already recorded.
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
    /// The budget, in spending units, or `None` for the workflow's own budget.
    pub(crate) budget: Option<u64>,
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
    /// Each workflow a call step runs, by name, as the record keeps it.
    children: BTreeMap<String, Workflow>,
    /// The step this process stops before, for `runner run --stop-before`. Not recorded.
    stop_before: Option<String>,
    /// Whether the record holds a resuming command that no saved version has yet.
    resumed_unsaved: bool,
}

impl Run {
    /// Opens a run for a command that changes it. A run an operator ended takes no more
    /// commands, and a record with a change of a kind this runner doesn't know can only be read:
    /// either is refused before anything is written.
    pub(crate) fn open(state: &Path, id: &str) -> Result<Self, String> {
        let run = Self::read(state, id)?;
        if run.record.status == Status::Abandoned {
            return Err(format!(
                "run `{id}` was abandoned, so no command changes it; `status`, `summary`, and \
                 `report` still read it"
            ));
        }
        let unknown = run
            .record
            .invocations
            .iter()
            .find_map(|entry| match &entry.changed {
                Some(other @ Change::Other(_)) => Some(other.kind()),
                _ => None,
            });
        if let Some(kind) = unknown {
            return Err(format!(
                "run `{id}`'s record has a `{kind}` change that this runner doesn't know, so no \
                 command changes the run; `status`, `summary`, and `report` still read it"
            ));
        }
        Ok(run)
    }

    /// Opens a run to read it, whatever kinds of change its record holds.
    pub(crate) fn read(state: &Path, id: &str) -> Result<Self, String> {
        let store = Store::open(state, id)?;
        let (version, record) = store.load()?;
        let workflow = parse(&record.workflow)?;
        let children = record
            .children
            .iter()
            .map(|(name, text)| Ok((name.clone(), parse(text)?)))
            .collect::<Result<_, String>>()?;
        Ok(Self {
            store,
            version,
            record,
            workflow,
            children,
            stop_before: None,
            resumed_unsaved: false,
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
        check_id(id)?;
        let resolved = resolve(state)?;
        if let Some(tree) = resolved.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(format!(
                "the state directory is inside the Git working tree `{}`; keep run records outside the repository",
                tree.display()
            ));
        }
        let workflow = parse(&text)?;
        let budget = budget
            .or(workflow.budget)
            .ok_or("the workflow sets no budget, so give the run's budget with --budget <units>")?;
        let mut called = BTreeMap::new();
        children(
            &workflow,
            folder,
            &mut vec![workflow.name.clone()],
            &mut called,
        )?;
        let (texts, children): (BTreeMap<_, _>, BTreeMap<_, _>) = called
            .into_iter()
            .map(|(name, (text, child))| ((name.clone(), text), (name, child)))
            .unzip();
        calls::refuse_unmatched(&workflow, &children)?;
        // Every input is checked and read before the run directory exists, so a mistake in
        // the command line leaves nothing behind.
        let supplied = inputs
            .iter()
            .map(|(name, file)| Ok((name, read_input(&workflow, &children, name, file)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let mut run = Self {
            store: Store::create(state, id)?,
            version: 0,
            record: Record {
                run: id.to_owned(),
                workflow: text,
                children: texts,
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
                walked: BTreeMap::new(),
                repairs: Vec::new(),
                invocations: vec![evidence::invocation(command.to_vec(), None)?],
                actions: Vec::new(),
                checks: BTreeMap::new(),
                walk: None,
            },
            workflow,
            children,
            stop_before: None,
            resumed_unsaved: false,
        };
        for (name, bytes) in supplied {
            run.retain_input(name, &bytes)?;
        }
        run.pin_new();
        run.save()?;
        Ok(run)
    }

    fn save(&mut self) -> Result<(), String> {
        self.store.save(self.version + 1, &self.record)?;
        self.version += 1;
        self.resumed_unsaved = false;
        Ok(())
    }

    fn step(&self, id: &str) -> Result<&Step, String> {
        self.located(id).map(|(_, step)| step)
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
                Status::Abandoned => {
                    return Err(format!("run `{}` was abandoned", self.record.run));
                }
                Status::Running => {}
            }
            if let Some(pending) = self.record.pending.clone() {
                if let Some(kept) = pending.checking.clone() {
                    self.finish(&pending, Some(kept.output), kept.spent, None, false)?;
                    continue;
                }
                let step = self.step(&pending.step)?;
                if step.kind != Some(Kind::Command) {
                    return Ok(Stop::Dispatch(self.order(&pending)?));
                }
                self.interrupted(pending, Recovered::Unknown)?;
                continue;
            }
            let id = self.record.current.clone();
            if let Some(call) = self.unreturned(&id) {
                self.returned(&call, &id)?;
                continue;
            }
            let inputs = match self.resolve(&id)? {
                Ok(inputs) => inputs,
                Err(missing) => {
                    // `start` refuses a definition that reads a step output before that step
                    // passes, so the missing input is a workflow input that `supply` provides.
                    let when = format!("`{missing}` has a checked value");
                    self.block(&id, Cause::MissingInput, when, None)?;
                    continue;
                }
            };
            if let Some(at) = self.reusable(&id, &inputs).filter(|_| self.walking(&id)) {
                let result = self.record.results.get(at);
                let result = result.ok_or("a reused result is missing from the record")?;
                let (next, route, limit, why) = self.replayed(&id, result)?;
                self.record.walked.insert(id.clone(), at);
                if let Some(when) = limit {
                    self.limited(&id, true, true, when)?;
                    continue;
                }
                self.advance(&id, next, true, true, why, route)?;
                continue;
            }
            if self.stop_before.as_deref() == Some(id.as_str()) {
                return Ok(Stop::Paused(id));
            }
            self.begin(&id, inputs)?;
        }
    }

    /// Checks the step's check program against its pin and the attempt and spending limits,
    /// then records the reservation before acting.
    fn begin(&mut self, id: &str, inputs: BTreeMap<String, String>) -> Result<(), String> {
        if let Some(changed) = self.changed(id)? {
            return self.block_changed(id, changed);
        }
        let step = self.step(id)?;
        let (limit, needed) = (
            step.limits.attempts.unwrap_or(1),
            step.limits.spending.unwrap_or(0),
        );
        let command = step.kind == Some(Kind::Command);
        let agent = step.kind == Some(Kind::Agent);
        let asks_again = agent && step.ask_again_after_commit;
        let (tried, counted) = self.attempts(id, &inputs);
        if counted >= limit {
            let when = "a corrected input after diagnosis".to_owned();
            return self.block(id, Cause::Attempts, when, Some("Noor".into()));
        }
        if let Some(called) = step.workflow.as_deref() {
            // A call step runs its workflow's start step next. It reserves nothing itself: each
            // step of the workflow reserves its own spending from the run's budget.
            let child = self.children.get(called).ok_or_else(|| {
                format!("the run keeps no workflow `{called}` for step `{id}`; start a new run")
            })?;
            self.record.current = format!("{id}/{}", child.start);
            return self.save();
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
                check: None,
                hold: None,
            });
            return self.save();
        }
        let prompt = if agent {
            self.prompt(id, &inputs)?
        } else {
            None
        };
        let answers = self.answers(id, &inputs);
        let pending = Pending {
            step: id.to_owned(),
            attempt: tried + 1,
            inputs,
            reserved: needed,
            prompt,
            checking: None,
            head: if asks_again { self.head() } else { None },
            answers,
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
    /// all but interrupted ones that were charged something, which the budget bounds instead,
    /// and those asked again for a list their output left out.
    fn attempts(&self, id: &str, inputs: &BTreeMap<String, String>) -> (u32, u32) {
        let same = || {
            self.record
                .results
                .iter()
                .filter(|result| result.step == id && &result.inputs == inputs)
        };
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let limited = |result: &&StepResult| {
            (!result.interrupted || result.spent == 0) && !result.asked_again
        };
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
            check: None,
            hold: None,
        });
        self.save()
    }

    /// Maps each input of step `path` to its retained file, as `cited` finds it: a workflow
    /// input's file, or the output of the passing result of another step that the current walk
    /// ran or reused, or else of that step's latest passing result. While a route back to the
    /// step is active, it also reads the output of the result that routed here, and under its own
    /// name the output of its own that this result read, so a replayed question and its answer
    /// come from one walk. An optional input appears only when its step passed on the current
    /// walk. A step with `reads_own_output` reads its latest passing output under its own name
    /// whenever it has one. A call step also maps each input its workflow takes from the run that
    /// has a version, so a new version asks it for new work. The inner error names an input that
    /// has no file yet.
    fn resolve(&self, path: &str) -> Result<Result<BTreeMap<String, String>, String>, String> {
        let step = self.step(path)?;
        let mut inputs = BTreeMap::new();
        for name in step.inputs.iter().flatten() {
            let Some(cited) = self.cited(path, name)? else {
                return Ok(Err(name.clone()));
            };
            inputs.insert(name.clone(), cited);
        }
        if step.reads_own_output {
            let own = self
                .record
                .results
                .iter()
                .rev()
                .find(|result| result.step == path && result.passed && !self.asked(result));
            if let Some(output) = own.and_then(|result| result.output.clone()) {
                inputs.insert(step.id.clone(), output);
            }
        }
        if let Some(caller) = self.called_by(path) {
            let routed = self.routing(&caller);
            if let Some(output) = routed.and_then(|result| result.output.clone()) {
                let id = caller
                    .rsplit_once('/')
                    .map_or(caller.as_str(), |(_, id)| id);
                inputs.insert(id.to_owned(), output);
            }
            // The workflow check makes a route back's target an input of the step that routes
            // back, so its result records the output of the target it read.
            let read = routed.and_then(|result| result.inputs.get(&step.id).cloned());
            if let Some(output) = read.or_else(|| self.passed_output(path)) {
                inputs.insert(step.id.clone(), output);
            }
        }
        for name in &step.optional_inputs {
            let walked = self.walked_result(&calls::beside(path, name));
            if let Some(output) = walked.and_then(|result| result.output.clone()) {
                inputs.insert(name.clone(), output);
            }
        }
        let mut taken = BTreeSet::new();
        calls::taken(&self.children, step, &mut taken);
        for name in taken {
            if let Some(cited) = self.run_input(name) {
                inputs.insert(name.to_owned(), cited);
            }
        }
        Ok(Ok(inputs))
    }

    /// Whether `result` holds a question the step's agent asked instead of its output: the
    /// `reply_question` result `agent-dispatch` writes. A step that reads its own output skips
    /// it and reads the last output it produced.
    fn asked(&self, result: &StepResult) -> bool {
        result.output.as_ref().is_some_and(|cited| {
            fs::read(self.store.path(cited))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|output| output.get("reply_question").is_some())
        })
    }

    /// The passing result of step `id` that the current walk ran or reused.
    fn walked_result(&self, id: &str) -> Option<&StepResult> {
        let at = *self.record.walked.get(id)?;
        self.record.results.get(at).filter(|result| result.passed)
    }

    /// The retained output of the latest passing result of step `id`.
    fn passed_output(&self, id: &str) -> Option<String> {
        self.record
            .results
            .iter()
            .rev()
            .find(|result| result.step == id && result.passed)
            .and_then(|result| result.output.clone())
    }

    /// Whether `next` reached `id` while `supply` walks the run again from the start step, the
    /// only time an earlier pass stands. Only the current walk counts, so a route back that a
    /// changed input ended doesn't ask for new work. A transition from a step that ran, such as a
    /// failure or branch that routes back, asks `id` for new work, and so does a walk that already
    /// reused or ran it and has come round again. A call step that a step that ran routed to asks
    /// each step of its workflow for new work. `walked` holds every step this walk reused or ran.
    fn walking(&self, id: &str) -> bool {
        if self.walked().last().is_some_and(|last| {
            !last.reused && (last.to == id || id.starts_with(&format!("{}/", last.to)))
        }) {
            return false;
        }
        !self.record.walked.contains_key(id)
    }

    /// The position in `results` of the latest passing result of step `path` on `inputs`. A
    /// result that answered a route back also read the asking step's output and the output of its
    /// own that the asking step read; it matches when its other inputs do and no route back is
    /// active, so a walk keeps the answer. An asking step that the step declares an optional
    /// input stays in the comparison while it is absent, so an answer that read it isn't reused
    /// until that step passes on the current walk. The earlier output a step reads with
    /// `reads_own_output` doesn't count: only a changed input runs it again.
    fn reusable(&self, path: &str, inputs: &BTreeMap<String, String>) -> Option<usize> {
        let (workflow, step) = self.located(path).ok()?;
        let id = step.id.as_str();
        let other = |name: &str| !(step.reads_own_output && name == id);
        let sources = workflow
            .routed_from(id)
            .map(|source| source.id.as_str())
            .filter(|source| !step.optional_inputs.iter().any(|name| name == source));
        let own = workflow.routed_to(id).then_some(id);
        let routed: Vec<&str> = sources
            .chain(own)
            .filter(|source| !inputs.contains_key(*source))
            .collect();
        self.record.results.iter().rposition(|result| {
            result.step == path
                && result.passed
                && result
                    .inputs
                    .iter()
                    .filter(|(name, _)| !routed.contains(&name.as_str()) && other(name))
                    .eq(inputs.iter().filter(|(name, _)| other(name)))
        })
    }

    /// Where a reused result leads: where it led before, except that a result that answered a
    /// route back goes on to the next step asked, or returns to the step that asked, only while
    /// that route back is active in this walk, and otherwise takes the step's ordinary transition.
    /// A passing result that stopped at its route back limit stops there again, with what the run
    /// waits for. The last value says why a move to `blocked` holds the run, from the branch that
    /// chose the move and the retained output, when the result has one.
    fn replayed(&self, path: &str, result: &StepResult) -> Result<Replayed, String> {
        let step = self.step(path)?;
        let bytes = || match &result.output {
            Some(cited) => fs::read(self.store.path(cited)).map_err(|error| error.to_string()),
            None => Ok(Vec::new()),
        };
        if result.passed && result.next == BLOCKED && result.route.is_none() {
            let bytes = bytes()?;
            let (next, when, _, branch) = self.next_step(step, path, None, &bytes);
            if when.is_some() {
                return Ok((next, None, when, None));
            }
            let why = result
                .output
                .as_ref()
                .and_then(|_| self.held(path, branch, &bytes));
            return Ok((result.next.clone(), None, None, why));
        }
        if !matches!(result.route, Some(Route::Next | Route::Return)) {
            return Ok((result.next.clone(), result.route, None, None));
        }
        if let Some(caller) = self.called_by(path) {
            let (next, route) = self.answered(path, caller);
            return Ok((next, Some(route), None, None));
        }
        let bytes = bytes()?;
        let (next, branch) = finish::ordinary(step, &bytes);
        let why = result
            .output
            .as_ref()
            .and_then(|_| self.held(path, branch, &bytes));
        Ok((calls::beside(path, &next), None, None, why))
    }

    /// Runs a command step whose reservation is recorded, then checks and records its output.
    fn execute(&mut self, pending: &Pending) -> Result<(), String> {
        let (workflow, step) = self.located(&pending.step)?;
        let argv = self.expand(
            workflow,
            step,
            step.command.as_deref().unwrap_or_default(),
            &pending.inputs,
            None,
        );
        let ended = self.spawn(&argv, None, limit(step)?);
        let unprovisioned = exit_status(&ended) == Some(UNPROVISIONED);
        let (stdout, failure) = outcome(&argv, ended);
        if let Some(detail) = failure.as_ref().filter(|_| unprovisioned) {
            // The command did no work: the reservation is released and no result recorded.
            self.record.budget.settle(pending.reserved, 0);
            self.record.pending = None;
            return self.block_unprovisioned(&pending.step, detail);
        }
        let output = self.retain_output(pending, &stdout)?;
        let failure = failure.map(|detail| (argv, detail));
        self.finish(pending, Some(output), pending.reserved, failure, false)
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
}

/// Reads an input file after checking that the run takes the input: an input of the workflow,
/// or of a workflow a call step runs that the call step neither passes nor derives, which
/// `start` and `supply` supply to the whole run.
fn read_input(
    workflow: &Workflow,
    children: &BTreeMap<String, Workflow>,
    name: &str,
    file: &Path,
) -> Result<Vec<u8>, String> {
    let mut from_run = BTreeSet::new();
    for step in &workflow.steps {
        calls::taken(children, step, &mut from_run);
    }
    let taken = workflow.inputs.iter().any(|input| input == name) || from_run.contains(name);
    if !taken {
        let called = if children.is_empty() {
            ""
        } else {
            " or an input a workflow it calls takes from the run"
        };
        return Err(format!(
            "`{name}` is not an input of workflow `{}`{called}",
            workflow.name
        ));
    }
    fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))
}

/// Reads, checks, and parses each workflow that `workflow`'s call steps run, and each that those
/// run in turn, from `<name>.yaml` in `folder`, beside the definition, into `found`. `calling`
/// holds the workflows already running on the way here, so a workflow that calls itself,
/// directly or through another, is refused.
fn children(
    workflow: &Workflow,
    folder: &Path,
    calling: &mut Vec<String>,
    found: &mut BTreeMap<String, (String, Workflow)>,
) -> Result<(), String> {
    for step in &workflow.steps {
        let Some(name) = step.workflow.as_deref() else {
            continue;
        };
        let id = &step.id;
        if calling.iter().any(|caller| caller == name) {
            let chain = calling.join("` calls `");
            return Err(format!(
                "step `{id}` calls workflow `{name}`, which is already running: `{chain}` calls `{name}`"
            ));
        }
        if found.contains_key(name) {
            continue;
        }
        let file = folder.join(format!("{name}.yaml"));
        let text = fs::read_to_string(&file).map_err(|error| {
            let file = file.display();
            format!(
                "cannot read workflow `{name}`, which step `{id}` calls, from `{file}`: {error}"
            )
        })?;
        crate::validate::validate_text(&text, folder).map_err(|findings| {
            let findings = findings.join("\n");
            format!("workflow `{name}`, which step `{id}` calls, is invalid:\n{findings}")
        })?;
        let child = parse(&text)?;
        if child.name != name {
            return Err(format!(
                "`{}` defines workflow `{}`, but step `{id}` calls `{name}`",
                file.display(),
                child.name
            ));
        }
        calling.push(name.to_owned());
        children(&child, folder, calling, found)?;
        calling.pop();
        found.insert(name.to_owned(), (text, child));
    }
    Ok(())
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
