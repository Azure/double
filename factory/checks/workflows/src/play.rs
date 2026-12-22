//! Plays one case: starts a run in a scratch directory, takes each action, and compares what
//! the runner does with what the case expects.
use crate::{
    case::{Action, Case, Next},
    record::{RUN, Record, Repair, Reuse, Transition},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
    process::{self, Command, Output, Stdio},
};

/// What every case shares: the runner under test, the workflow, the fixtures directory, the
/// files copied into every working directory, each as its source and its relative path there,
/// and `base`, the current directory those paths are relative to and must resolve below.
#[derive(Debug)]
pub(crate) struct Setup {
    pub(crate) runner: PathBuf,
    pub(crate) workflow: PathBuf,
    pub(crate) fixtures: PathBuf,
    pub(crate) with: Vec<(PathBuf, PathBuf)>,
    pub(crate) base: PathBuf,
}

/// One case's result in the report.
#[derive(Debug, Serialize)]
pub(crate) struct Outcome {
    pub(crate) case: String,
    pub(crate) description: String,
    pub(crate) passed: bool,
    pub(crate) transitions: Vec<String>,
    pub(crate) reused: Vec<Reuse>,
    pub(crate) failures: Vec<String>,
}

/// A case in progress: its scratch directories and what the check has seen so far.
#[derive(Debug)]
struct Play<'a> {
    setup: &'a Setup,
    state: PathBuf,
    work: PathBuf,
    /// The run ID the case uses.
    run: &'a str,
    record: Option<Record>,
    seen: usize,
    reused: Vec<Reuse>,
    /// The bytes of each retained output when the check first saw it.
    outputs: BTreeMap<String, Vec<u8>>,
}

/// Plays `case` and reports the result as `name`.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub(crate) fn play(setup: &Setup, name: &str, case: &Case) -> Outcome {
    let root = env::temp_dir().join(format!("factory-workflows-{}-{name}", process::id()));
    let mut play = Play {
        setup,
        state: root.join("state"),
        work: root.join("work"),
        run: case.run.as_deref().unwrap_or(RUN),
        record: None,
        seen: 0,
        reused: Vec::new(),
        outputs: BTreeMap::new(),
    };
    let mut failures = Vec::new();
    match play.prepare(&root).and_then(|()| play.start(case)) {
        Ok(()) => {
            for (index, action) in case.actions.iter().enumerate() {
                if let Err(error) = play.take(action) {
                    failures.push(format!("action {} ({}): {error}", index + 1, action.name()));
                    break;
                }
            }
        }
        Err(error) => failures.push(error),
    }
    let _ = fs::remove_dir_all(&root);
    let (transitions, repairs): (Vec<String>, Vec<String>) =
        play.record
            .as_ref()
            .map_or_else(Default::default, |record| {
                let transitions = record.transitions.iter().map(Transition::notation);
                let repairs = record.repairs.iter().map(Repair::notation);
                (transitions.collect(), repairs.collect())
            });
    if failures.is_empty() {
        if transitions != case.transitions {
            failures.push(format!(
                "the run recorded transitions {transitions:?}, expected {:?}",
                case.transitions
            ));
        }
        if let Some(expected) = case
            .repairs
            .as_ref()
            .filter(|expected| **expected != repairs)
        {
            failures.push(format!(
                "the run recorded repair tasks {repairs:?}, expected {expected:?}"
            ));
        }
    }
    Outcome {
        case: name.to_owned(),
        description: case.description.clone(),
        passed: failures.is_empty(),
        transitions,
        reused: play.reused,
        failures,
    }
}

impl Play<'_> {
    /// Creates empty scratch directories, copies the fixtures' `workdir` into the working one,
    /// and copies each `--with` file or folder to its relative path there.
    fn prepare(&self, root: &Path) -> Result<(), String> {
        let scratch = |error: io::Error| format!("cannot prepare `{}`: {error}", root.display());
        if root.exists() {
            fs::remove_dir_all(root).map_err(scratch)?;
        }
        fs::create_dir_all(&self.state).map_err(scratch)?;
        fs::create_dir_all(&self.work).map_err(scratch)?;
        copy(&self.setup.fixtures.join("workdir"), &self.work).map_err(scratch)?;
        if self.setup.with.is_empty() {
            return Ok(());
        }
        let base = self.setup.base.canonicalize().map_err(|error| {
            let base = self.setup.base.display();
            format!("cannot resolve the current directory `{base}`: {error}")
        })?;
        for (source, relative) in &self.setup.with {
            include(source, &self.work.join(relative), &base, &mut Vec::new())
                .map_err(|error| format!("cannot copy `{}`: {error}", source.display()))?;
        }
        Ok(())
    }

    fn fixture(&self, relative: &str) -> PathBuf {
        self.setup.fixtures.join(relative)
    }

    /// Writes an empty file at each of `files`, relative to the run's folder.
    fn write(&self, files: &[String]) -> Result<(), String> {
        let folder = self.state.join("runs").join(self.run);
        for file in files {
            let plain = Path::new(file)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
            if !plain
                || file.contains('\\')
                || file.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(format!(
                    "cannot write `{file}`: name it below the run's folder without empty, `.`, or `..` parts or backslashes"
                ));
            }
            let path = folder.join(file);
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, b""))
                .map_err(|error| format!("cannot write `{file}`: {error}"))?;
        }
        Ok(())
    }

    fn start(&mut self, case: &Case) -> Result<(), String> {
        let mut args: Vec<OsString> = vec![
            "--workflow".into(),
            self.setup.workflow.clone().into(),
            "--budget".into(),
            case.budget.to_string().into(),
            "--workdir".into(),
            self.work.clone().into(),
        ];
        for (name, file) in &case.inputs {
            args.push("--input".into());
            args.push(input(name, &self.fixture(file)));
        }
        self.ok("start", &args)?;
        self.observe()
    }

    fn take(&mut self, action: &Action) -> Result<(), String> {
        match action {
            Action::Run { argv, stdout, exit } => {
                self.run(argv, stdout.as_deref(), exit.unwrap_or(0))
            }
            Action::Next(expected) => {
                let shown = self.ok("next", &[])?;
                self.observe()?;
                next(&shown, expected, self.run)
            }
            Action::Submit {
                step,
                output,
                spent,
                passed,
                writes,
            } => {
                self.write(writes)?;
                let args = [
                    "--step".into(),
                    step.into(),
                    "--output".into(),
                    self.fixture(output).into(),
                    "--spent".into(),
                    spent.to_string().into(),
                ];
                let shown = self.ok("submit", &args)?;
                self.observe()?;
                let verdict = if *passed {
                    "passed its check"
                } else {
                    "failed its check"
                };
                expect(&shown, &format!("step `{step}` {verdict}"))
            }
            Action::Interrupt(step) => self.interrupt(step),
            Action::Supply {
                input: name,
                file,
                changed,
            } => {
                let shown = self.ok(
                    "supply",
                    &["--input".into(), input(name, &self.fixture(file))],
                )?;
                self.observe()?;
                let effect = if *changed { "changed" } else { "is unchanged" };
                expect(&shown, &format!("input `{name}` {effect}"))
            }
            Action::Authorize(amount) => {
                self.ok("authorize", &["--amount".into(), amount.to_string().into()])?;
                self.observe()
            }
            Action::Budget {
                authorized,
                spent,
                reserved,
            } => {
                self.observe()?;
                let budget = &self.current()?.budget;
                let mut wrong = Vec::new();
                for (name, actual, expected) in [
                    ("authorized", budget.authorized, authorized),
                    ("spent", budget.spent, spent),
                    ("reserved", budget.reserved, reserved),
                ] {
                    if let Some(expected) = expected.filter(|expected| *expected != actual) {
                        wrong.push(format!("{name} is {actual}, expected {expected}"));
                    }
                }
                if wrong.is_empty() {
                    Ok(())
                } else {
                    Err(format!("the budget's {}", wrong.join("; ")))
                }
            }
        }
    }

    fn run(&self, argv: &[String], stdout: Option<&str>, exit: i32) -> Result<(), String> {
        let (program, rest) = argv.split_first().ok_or("`run` needs a program")?;
        let line = argv.join(" ");
        let out = Command::new(program)
            .args(rest)
            .current_dir(&self.work)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("cannot start `{line}`: {error}"))?;
        if out.status.code() != Some(exit) {
            return Err(format!(
                "`{line}` exited with {}, expected {exit}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        stdout.map_or(Ok(()), |expected| {
            expect(&String::from_utf8_lossy(&out.stdout), expected)
        })
    }

    /// Stops the runner after `step`'s command takes effect and before the runner keeps its
    /// output. A file placed where the runner keeps the step's outputs makes the runner's write
    /// fail, whichever attempt number it would use, so `next` exits with an error while the
    /// attempt is still recorded as pending.
    fn interrupt(&mut self, step: &str) -> Result<(), String> {
        self.observe()?;
        let record = self.current()?;
        if record.status != "running" || record.current != step || record.pending.is_some() {
            return Err(format!(
                "cannot interrupt `{step}`: the run is not about to start it"
            ));
        }
        let location = self.state.join(format!("runs/{}/steps/{step}", self.run));
        if location.exists() {
            return Err(format!(
                "cannot interrupt `{step}`: its output location `{}` already exists",
                location.display()
            ));
        }
        fs::write(&location, b"").map_err(|error| error.to_string())?;
        let out = self.invoke("next", &[]);
        let removed = fs::remove_file(&location);
        let out = out?;
        removed.map_err(|error| error.to_string())?;
        if out.status.success() {
            return Err(format!(
                "the runner finished `{step}` without keeping its output"
            ));
        }
        self.observe()?;
        match &self.current()?.pending {
            Some(pending) if pending.step == step => Ok(()),
            _ => Err(format!(
                "after the interruption, no attempt at `{step}` is pending"
            )),
        }
    }

    fn current(&self) -> Result<&Record, String> {
        self.record
            .as_ref()
            .ok_or_else(|| "the run has no record".to_owned())
    }

    fn invoke(&self, command: &str, rest: &[OsString]) -> Result<Output, String> {
        let state = [
            "--state".as_ref(),
            self.state.as_os_str(),
            "--run".as_ref(),
            self.run.as_ref(),
        ];
        Command::new(&self.setup.runner)
            .arg(command)
            .args(state)
            .args(rest)
            .current_dir(&self.work)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("cannot start `{}`: {error}", self.setup.runner.display()))
    }

    /// Runs a runner command that must succeed and returns its standard output.
    fn ok(&self, command: &str, rest: &[OsString]) -> Result<String, String> {
        let out = self.invoke(command, rest)?;
        if !out.status.success() {
            return Err(format!(
                "`runner {command}` exited with {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        String::from_utf8(out.stdout).map_err(|error| error.to_string())
    }

    /// Reads the record, notes each new reused result, and checks that no retained output
    /// changed after the runner recorded it.
    fn observe(&mut self) -> Result<(), String> {
        let status = self.ok("status", &[])?;
        let record: Record = serde_json::from_str(&status)
            .map_err(|error| format!("`runner status` printed an unreadable record: {error}"))?;
        for transition in record.transitions.iter().skip(self.seen) {
            if transition.reused {
                let step = transition.from();
                let reuse = record.reused(self.run, step).ok_or_else(|| {
                    format!("`{step}` was reused, but no passing result matches its inputs")
                })?;
                self.reused.push(reuse);
            }
        }
        self.seen = record.transitions.len();
        let kept = self.keep_outputs(&record);
        self.record = Some(record);
        kept
    }

    /// Notes each retained output's bytes the first time it appears and fails when a later
    /// read differs.
    fn keep_outputs(&mut self, record: &Record) -> Result<(), String> {
        for cited in record
            .results
            .iter()
            .filter_map(|result| result.output.as_ref())
        {
            let bytes = fs::read(self.state.join(cited))
                .map_err(|error| format!("cannot read retained output `{cited}`: {error}"))?;
            match self.outputs.get(cited) {
                Some(first) if *first != bytes => {
                    return Err(format!(
                        "retained output `{cited}` changed after the runner recorded it"
                    ));
                }
                Some(_) => {}
                None => {
                    self.outputs.insert(cited.clone(), bytes);
                }
            }
        }
        Ok(())
    }
}
/// Compares what `next` printed for `run` with what the case expects.
fn next(shown: &str, expected: &Next, run: &str) -> Result<(), String> {
    let shown = shown.trim();
    let value: Value = serde_json::from_str(shown).unwrap_or(Value::Null);
    let wrong = || {
        let expected = serde_json::to_string(expected).unwrap_or_default();
        Err(format!("`next` printed {shown}, expected {expected}"))
    };
    let field = |value: &Value, name: &str| value.get(name).cloned().unwrap_or(Value::Null);
    let matches = match expected {
        Next::Complete => shown == format!("run `{run}` is complete"),
        Next::Dispatch {
            step,
            attempt,
            reserved,
        } => {
            field(&value, "step") == step.as_str()
                && attempt.is_none_or(|attempt| field(&value, "attempt") == attempt)
                && reserved.is_none_or(|reserved| field(&value, "reserved") == reserved)
        }
        Next::Blocked { cause, step, role } => {
            let block = field(&value, "blocked");
            field(&block, "cause") == cause.as_str()
                && step
                    .as_ref()
                    .is_none_or(|step| field(&block, "step") == step.as_str())
                && role
                    .as_ref()
                    .is_none_or(|role| field(&block, "role") == role.as_str())
        }
    };
    if matches { Ok(()) } else { wrong() }
}

fn expect(shown: &str, expected: &str) -> Result<(), String> {
    if shown.trim() == expected {
        Ok(())
    } else {
        Err(format!("printed `{}`, expected `{expected}`", shown.trim()))
    }
}

/// `name=file`, the runner's form for an input.
fn input(name: &str, file: &Path) -> OsString {
    let mut pair = OsString::from(format!("{name}="));
    pair.push(file.as_os_str());
    pair
}

/// Copies the file or directory `from` to `to`, as the content it resolves to. `from`, and each
/// file and directory inside it, must resolve below `base`, the current directory, so a symbolic
/// link that leads outside is refused and never read, and a directory that leads back into one
/// being copied, through `open`, is refused rather than copied without end. A missing `from` is
/// an error.
fn include(from: &Path, to: &Path, base: &Path, open: &mut Vec<PathBuf>) -> io::Result<()> {
    let real = from.canonicalize()?;
    let shown = || (from.display(), real.display());
    if !real.starts_with(base) {
        let (from, real) = shown();
        let refusal = format!("`{from}` resolves to `{real}`, outside the current directory");
        return Err(io::Error::other(refusal));
    }
    if real.is_dir() {
        if open.iter().any(|dir| dir.starts_with(&real)) {
            let (from, real) = shown();
            let refusal = format!("`{from}` leads back into `{real}`, which is being copied");
            return Err(io::Error::other(refusal));
        }
        fs::create_dir_all(to)?;
        open.push(real);
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            include(&entry.path(), &to.join(entry.file_name()), base, open)?;
        }
        open.pop();
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(to, fs::read(&real)?)
}

/// Copies the files under `from` into `to`. A missing `from` copies nothing.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&target)?;
            copy(&entry.path(), &target)?;
        } else {
            // Copies the content only. A file system that reports every file as executable would
            // otherwise give the copy a mode that Git reports when it diffs the copy with a
            // retained output.
            fs::write(&target, fs::read(entry.path())?)?;
        }
    }
    Ok(())
}
