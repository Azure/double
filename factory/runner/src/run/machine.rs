//! Run transitions. Only checks advance a step: the runner runs the step's validation command
//! on the retained output, and an agent's own report of success changes nothing.
use super::record::{Block, Cause, Pending, Record, Repair, Status, StepResult, Store, Transition};
use crate::schema::{
    workflow::{BLOCKED, COMPLETE, Kind, Step, Workflow},
    yaml,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The longest command or validator output kept in a repair task, in bytes.
const DETAIL: usize = 4096;

/// What `next` stopped at.
#[derive(Debug)]
pub(crate) enum Stop {
    /// Agent or child-workflow work to dispatch, with its attempt already recorded.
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
        workdir: &Path,
        inputs: &[(String, PathBuf)],
    ) -> Result<Self, String> {
        crate::validate::validate(definition).map_err(|findings| findings.join("\n"))?;
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.is_empty() {
            return Err(format!(
                "run ID `{id}` must use only ASCII letters, digits, or hyphens"
            ));
        }
        let absolute = std::path::absolute(state).map_err(|error| error.to_string())?;
        if let Some(tree) = absolute.ancestors().find(|dir| dir.join(".git").exists()) {
            return Err(format!(
                "the state directory is inside the Git working tree `{}`; keep run records outside the repository",
                tree.display()
            ));
        }
        let text = fs::read_to_string(definition).map_err(|error| error.to_string())?;
        let workflow = parse(&text)?;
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
                pending: None,
                blocked: None,
                results: Vec::new(),
                transitions: Vec::new(),
                repairs: Vec::new(),
            },
            workflow,
        };
        for (name, file) in inputs {
            run.retain_input(name, file)?;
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
    /// durable before the action it allows, so a restart never repeats or loses a dispatch.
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
                // The command was running when its process stopped; it runs again.
                self.execute(&pending)?;
                continue;
            }
            let id = self.record.current.clone();
            let step = self.step(&id)?;
            let inputs = match self.resolve(step) {
                Ok(inputs) => inputs,
                Err(missing) => {
                    let when = format!("`{missing}` has a checked value");
                    self.block(&id, Cause::MissingInput, when, None)?;
                    continue;
                }
            };
            if let Some(result) = self.reusable(&id, &inputs) {
                let next = result.next.clone();
                self.advance(&id, next, true, true)?;
                continue;
            }
            self.begin(&id, inputs)?;
        }
    }

    /// Checks the attempt limit, then records the attempt before acting.
    fn begin(&mut self, id: &str, inputs: BTreeMap<String, String>) -> Result<(), String> {
        let step = self.step(id)?;
        let limit = step.limits.attempts.unwrap_or(1);
        let command = step.kind == Some(Kind::Command);
        let attempts = self.attempts(id, &inputs);
        if attempts >= limit {
            let when = "a corrected input after diagnosis".to_owned();
            return self.block(id, Cause::Attempts, when, Some("Noor".into()));
        }
        let pending = Pending {
            step: id.to_owned(),
            attempt: attempts + 1,
            inputs,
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
                    .map(|result| result.output.clone())
            };
            inputs.insert(name.clone(), cited.ok_or_else(|| name.clone())?);
        }
        Ok(inputs)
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
        })
    }

    /// Runs a command step whose attempt is recorded, then checks and records its output.
    fn execute(&mut self, pending: &Pending) -> Result<(), String> {
        let step = self.step(&pending.step)?;
        let argv = self.expand(
            step.command.as_deref().unwrap_or_default(),
            &pending.inputs,
            None,
        );
        let (stdout, failure) = match self.spawn(&argv, None) {
            Ok((true, stdout, _)) => (stdout, None),
            Ok((false, stdout, detail)) => (stdout, Some(detail)),
            Err(error) => (Vec::new(), Some(error)),
        };
        let output = self.retain_output(pending, &stdout)?;
        self.finish(pending, output, failure)
    }

    /// Records an agent's output for its dispatched step and checks it.
    pub(crate) fn submit(&mut self, id: &str, output: &Path) -> Result<bool, String> {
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
        self.finish(&pending, output, None)?;
        Ok(self
            .record
            .results
            .last()
            .is_some_and(|result| result.passed))
    }

    fn retain_output(&self, pending: &Pending, bytes: &[u8]) -> Result<String, String> {
        let relative = format!("steps/{}/{}", pending.step, pending.attempt);
        self.store.retain(&relative, bytes)
    }

    /// Runs the validation command on the retained output and takes the success or failure
    /// transition. A failure also records a repair task.
    fn finish(
        &mut self,
        pending: &Pending,
        output: String,
        failure: Option<String>,
    ) -> Result<(), String> {
        let step = self.step(&pending.step)?;
        let validation = self.expand(
            step.validation.as_deref().unwrap_or_default(),
            &pending.inputs,
            Some(&output),
        );
        let bytes = fs::read(self.store.path(&output)).map_err(|error| error.to_string())?;
        let failure = failure.or_else(|| match self.spawn(&validation, Some(&bytes)) {
            Ok((true, ..)) => None,
            Ok((false, _, detail)) => Some(detail),
            Err(error) => Some(error),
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
        if let Some(actual) = &failure {
            let role = self.role(step, &next);
            self.record.repairs.push(Repair {
                step: pending.step.clone(),
                attempt: pending.attempt,
                inputs: pending.inputs.clone(),
                expected: format!("`{}` exits with status 0", validation.join(" ")),
                actual: actual.clone(),
                artifacts: vec![output.clone()],
                role,
            });
        }
        self.record.results.push(StepResult {
            step: pending.step.clone(),
            attempt: pending.attempt,
            inputs: pending.inputs.clone(),
            output,
            validation,
            passed: failure.is_none(),
            next: next.clone(),
        });
        self.record.pending = None;
        self.advance(&pending.step, next, failure.is_none(), false)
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
    ) -> Result<(), String> {
        self.record.transitions.push(Transition {
            from: from.to_owned(),
            to: next.clone(),
            passed,
            reused,
        });
        if next == BLOCKED {
            let when = "a corrected input".to_owned();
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

    /// Runs a program, feeding `stdin` when given. Returns whether it exited with status 0,
    /// its standard output, and a bounded description of how it ended.
    fn spawn(
        &self,
        argv: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<(bool, Vec<u8>, String), String> {
        let mut child = self
            .command(argv)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot start `{}`: {error}", argv.join(" ")))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // A validator may exit without reading its input; its exit status still decides.
            let _ = pipe.write_all(bytes);
        }
        let output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        let mut detail = format!("`{}` exited with {}", argv.join(" "), output.status);
        for stream in [&output.stdout, &output.stderr] {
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
        Ok((output.status.success(), output.stdout, detail))
    }

    /// Supplies or changes a workflow input. A change restarts the walk from the start step, so
    /// results whose inputs still match are reused and only dependent steps run again.
    pub(crate) fn supply(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if let Some(pending) = &self.record.pending {
            return Err(format!(
                "step `{}` is awaiting its result; submit it before changing inputs",
                pending.step
            ));
        }
        if !self.retain_input(name, file)? {
            return Ok(false);
        }
        self.record.current = self.workflow.start.clone();
        self.record.status = Status::Running;
        self.record.blocked = None;
        self.save()?;
        Ok(true)
    }

    /// Retains a new version of an input when its contents differ from the latest version.
    fn retain_input(&mut self, name: &str, file: &Path) -> Result<bool, String> {
        if !self.workflow.inputs.iter().any(|input| input == name) {
            return Err(format!(
                "`{name}` is not an input of workflow `{}`",
                self.workflow.name
            ));
        }
        let bytes =
            fs::read(file).map_err(|error| format!("cannot read input `{name}`: {error}"))?;
        let latest = self.record.inputs.get(name).copied();
        if let Some(version) = latest {
            let cited = format!("runs/{}/inputs/{name}/{version}", self.record.run);
            if fs::read(self.store.path(&cited)).is_ok_and(|retained| retained == bytes) {
                return Ok(false);
            }
        }
        let version = latest.map_or(1, |version| version + 1);
        self.store
            .retain(&format!("inputs/{name}/{version}"), &bytes)?;
        self.record.inputs.insert(name.to_owned(), version);
        Ok(true)
    }
}

fn parse(text: &str) -> Result<Workflow, String> {
    yaml::parse(text)
        .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .map_err(|error| format!("invalid workflow: {error}"))
}
