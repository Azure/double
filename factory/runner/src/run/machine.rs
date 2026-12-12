//! Run transitions. Only checks advance a step: the runner runs the step's validation command
//! on the retained output, and an agent's own report of success changes nothing.
use super::record::{Block, Cause, Pending, Record, Repair, Status, StepResult, Store, Transition};
use crate::schema::{
    workflow::{BLOCKED, COMPLETE, Interruption, Kind, Step, Workflow},
    yaml,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

/// How the error for a program that couldn't start begins.
const CANNOT_START: &str = "cannot start `";

/// How long the runner waits between checks on a program it started.
const POLL: Duration = Duration::from_millis(10);

/// The longest command or validator output kept in a repair task, in bytes.
const DETAIL: usize = 4096;

/// How a program that the runner started ended.
#[derive(Debug)]
enum Ended {
    /// It exited with this status, standard output, and standard error.
    Exited(ExitStatus, Vec<u8>, Vec<u8>),
    /// It ran past the step's time limit, and the runner stopped it.
    Stopped,
}

/// What `next` stopped at.
#[derive(Debug)]
pub(crate) enum Stop {
    /// Agent or child-workflow work to dispatch, with its reservation already recorded.
    Dispatch(Value),
    Blocked(Block),
    Complete,
}

/// A loaded run: the store, the record's version, and the workflow it was started with.
#[derive(Debug)]
pub(crate) struct Run {
    store: Store,
    version: u64,
    pub(crate) record: Record,
    workflow: Workflow,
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
        })
    }

    /// Starts a run from a valid workflow. The state directory must be outside every Git
    /// working tree, so the run never writes into the repository.
    pub(crate) fn start(
        state: &Path,
        id: &str,
        definition: &Path,
        budget: u64,
        workdir: &Path,
        inputs: &[(String, PathBuf)],
    ) -> Result<Self, String> {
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
            },
            workflow,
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
                self.interrupted(pending)?;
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
        let attempts = self.attempts(id, &inputs);
        if attempts >= limit {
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
        let pending = Pending {
            step: id.to_owned(),
            attempt: attempts + 1,
            inputs,
            reserved: needed,
        };
        self.record.pending = Some(pending.clone());
        self.save()?;
        if command {
            self.execute(&pending)
        } else {
            Ok(())
        }
    }

    /// Counts attempts on the same inputs; a changed input starts a new count.
    fn attempts(&self, id: &str, inputs: &BTreeMap<String, String>) -> u32 {
        let count = self
            .record
            .results
            .iter()
            .filter(|result| result.step == id && &result.inputs == inputs)
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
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

    /// The work order for a dispatched agent or child workflow.
    fn order(&self, step: &Step, pending: &Pending) -> Value {
        let inputs: BTreeMap<&String, PathBuf> = pending
            .inputs
            .iter()
            .map(|(name, cited)| (name, self.store.path(cited)))
            .collect();
        json!({
            "run": self.record.run,
            "step": step.id,
            "agent": step.agent,
            "workflow": step.workflow,
            "attempt": pending.attempt,
            "inputs": inputs,
            "minutes": step.limits.minutes,
            "reserved": pending.reserved,
        })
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
        self.finish(pending, output, pending.reserved, failure)
    }

    /// Records an agent's output for its dispatched step and checks it.
    pub(crate) fn submit(&mut self, id: &str, output: &Path, spent: u64) -> Result<bool, String> {
        let pending = match &self.record.pending {
            Some(pending) if pending.step == id && self.step(id)?.kind != Some(Kind::Command) => {
                pending.clone()
            }
            _ => {
                return Err(format!(
                    "step `{id}` has no dispatched work awaiting a result"
                ));
            }
        };
        let bytes = fs::read(output).map_err(|error| format!("cannot read the output: {error}"))?;
        let output = self.retain_output(&pending, &bytes)?;
        self.finish(&pending, output, spent, None)?;
        Ok(self
            .record
            .results
            .last()
            .is_some_and(|result| result.passed))
    }

    /// Retains an output at the step's next unused location. Locations are numbered per step
    /// across all inputs, apart from the attempt number. They follow the step's result count and
    /// the highest number any of its results cites, so a new result never replaces an output
    /// that an earlier result or a dependent step cites.
    fn retain_output(&self, pending: &Pending, bytes: &[u8]) -> Result<String, String> {
        let results = || {
            self.record
                .results
                .iter()
                .filter(|result| result.step == pending.step)
        };
        let cited = results()
            .filter_map(|result| result.output.as_deref())
            .filter_map(|output| output.rsplit('/').next()?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        let first = u32::try_from(cited.max(results().count()) + 1)
            .map_err(|error| format!("step `{}` has too many results: {error}", pending.step))?;
        self.store.keep_output(&pending.step, first, bytes)
    }

    /// Settles spending, runs the validation command on the retained output, and takes the
    /// success or failure transition. A failure also records a repair task. `failure` names the
    /// step's own command and what went wrong when that command failed.
    fn finish(
        &mut self,
        pending: &Pending,
        output: String,
        spent: u64,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<(), String> {
        let step = self.step(&pending.step)?;
        let validation = self.expand(
            step.validation.as_deref().unwrap_or_default(),
            &pending.inputs,
            Some(&output),
        );
        let bytes = fs::read(self.store.path(&output)).map_err(|error| error.to_string())?;
        // When the step's own command failed, its validation doesn't run.
        let failure = failure.or_else(|| {
            outcome(
                &validation,
                self.spawn(&validation, Some(&bytes), limit(step)),
            )
            .1
            .map(|detail| (validation.clone(), detail))
        });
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
                artifacts: vec![output.clone()],
                role,
            });
        }
        self.record.budget.settle(pending.reserved, spent);
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs.clone(),
            output: Some(output),
            validation,
            passed: failure.is_none(),
            next: next.clone(),
            spent,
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

    /// Handles a command step that was running when the process stopped. The possible charge
    /// counts as spent. `rerun` starts a new attempt. `verify` exits 0 when the action took
    /// effect, 1 when it did not, and anything else leaves the outcome unknown for diagnosis.
    fn interrupted(&mut self, pending: Pending) -> Result<(), String> {
        let step = self.step(&pending.step)?;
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
                return self.finish(&pending, output, pending.reserved, None);
            }
            Some(None) => {
                self.record
                    .budget
                    .settle(pending.reserved, pending.reserved);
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
        self.record
            .budget
            .settle(pending.reserved, pending.reserved);
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs,
            output: None,
            validation: Vec::new(),
            passed: false,
            next: pending.step.clone(),
            spent: pending.reserved,
        });
        self.record.pending = None;
        self.save()
    }

    fn verify(&self, argv: &[String], limit: Duration) -> Option<(bool, Vec<u8>)> {
        let Ok(Ended::Exited(status, stdout, _)) = self.spawn(argv, None, limit) else {
            return None;
        };
        match status.code() {
            Some(0) => Some((true, stdout)),
            Some(1) => Some((false, stdout)),
            _ => None,
        }
    }

    /// Replaces `{output}` and `{input:NAME}` arguments with retained file locations.
    fn expand(
        &self,
        argv: &[String],
        inputs: &BTreeMap<String, String>,
        output: Option<&str>,
    ) -> Vec<String> {
        argv.iter()
            .map(|arg| {
                let cited = match arg
                    .strip_prefix("{input:")
                    .and_then(|rest| rest.strip_suffix('}'))
                {
                    Some(name) => inputs.get(name).map(String::as_str),
                    None if arg == "{output}" => output,
                    None => None,
                };
                cited.map_or_else(
                    || arg.clone(),
                    |cited| self.store.path(cited).display().to_string(),
                )
            })
            .collect()
    }

    fn command(&self, argv: &[String]) -> Command {
        let mut command = Command::new(argv.first().map_or("", String::as_str));
        command
            .args(argv.iter().skip(1))
            .current_dir(&self.record.workdir);
        command
    }

    /// Runs a program, feeding `stdin` when given, and stops it when it runs past `limit`. On
    /// Unix the program starts a process group, and stopping it stops every process in the group.
    fn spawn(
        &self,
        argv: &[String],
        stdin: Option<&[u8]>,
        limit: Duration,
    ) -> Result<Ended, String> {
        let mut command = self.command(argv);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{CANNOT_START}{}`: {error}", argv.join(" ")))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let bytes = bytes.to_vec();
            // A validator may exit without reading its input; its exit status still decides.
            thread::spawn(move || pipe.write_all(&bytes));
        }
        let streams = [
            child.stdout.take().map(read_all),
            child.stderr.take().map(read_all),
        ];
        let ended = wait(&mut child, streams.each_ref().map(Option::as_ref), limit);
        if !matches!(ended, Ok(Ended::Exited(..))) {
            stop(&mut child);
        }
        ended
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
                    "submit it"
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

/// The step's time limit, which bounds each program the runner starts for the step.
fn limit(step: &Step) -> Duration {
    Duration::from_secs(u64::from(step.limits.minutes.unwrap_or(1)) * 60)
}

/// Reads a stream to its end on another thread.
fn read_all(mut stream: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stream.read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send(read);
    });
    receiver
}

/// Waits up to `limit` for `child` to exit and for its standard output and error to close.
#[expect(
    clippy::disallowed_methods,
    reason = "A step's time limit bounds a real process, and P7 allows real elapsed time for \
              process timeouts."
)]
fn wait(
    child: &mut Child,
    streams: [Option<&Receiver<io::Result<Vec<u8>>>>; 2],
    limit: Duration,
) -> Result<Ended, String> {
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            return Ok(Ended::Stopped);
        }
        thread::sleep(POLL);
    };
    // A process that the program left running can hold its output open.
    let mut read = [Vec::new(), Vec::new()];
    for (bytes, stream) in read.iter_mut().zip(streams) {
        let Some(stream) = stream else { continue };
        let remaining = deadline.saturating_duration_since(Instant::now());
        match stream.recv_timeout(remaining) {
            Ok(result) => *bytes = result.map_err(|error| error.to_string())?,
            Err(_) => return Ok(Ended::Stopped),
        }
    }
    let [stdout, stderr] = read;
    Ok(Ended::Exited(status, stdout, stderr))
}

/// A program's standard output and, unless it exited with status 0, a bounded description of
/// how it ended for the repair task.
fn outcome(argv: &[String], ended: Result<Ended, String>) -> (Vec<u8>, Option<String>) {
    let (status, stdout, stderr) = match ended {
        Ok(Ended::Exited(status, stdout, stderr)) => (status, stdout, stderr),
        Ok(Ended::Stopped) => {
            let detail = format!(
                "`{}` ran past the step's time limit and was stopped",
                argv.join(" ")
            );
            return (Vec::new(), Some(detail));
        }
        Err(error) => return (Vec::new(), Some(error)),
    };
    if status.success() {
        return (stdout, None);
    }
    let ended = status.code().map_or_else(
        || format!("ended without an exit status ({status})"),
        |code| format!("exited with status {code}"),
    );
    let mut detail = format!("`{}` {ended}", argv.join(" "));
    for stream in [&stdout, &stderr] {
        let text = String::from_utf8_lossy(stream);
        let text = text.trim();
        if !text.is_empty() {
            let end = (0..=DETAIL.min(text.len()))
                .rev()
                .find(|&end| text.is_char_boundary(end))
                .unwrap_or(0);
            detail = format!("{detail}\n{}", &text[..end]);
        }
    }
    (stdout, Some(detail))
}

/// Stops a program and reaps it. On Unix this also stops every other process in its group.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    let _ = rustix::process::kill_process_group(
        rustix::process::Pid::from_child(child),
        rustix::process::Signal::KILL,
    );
    let _ = child.kill();
    let _ = child.wait();
}

fn parse(text: &str) -> Result<Workflow, String> {
    yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| format!("invalid workflow: {error}"))
}
