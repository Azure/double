//! A private run directory and helpers that drive `runner` as a separate process.
use crate::executable_copy::copy_executable;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    env,
    ffi::OsString,
    fs::{self, File},
    mem,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[expect(dead_code, reason = "these tests use only the folder and its removal")]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

/// Two agent steps, then a command step that reads the second agent's output.
pub(crate) const FLOW: &str = r#"
name: flow
inputs: [scope]
required_checks: [scenarios]
start: plan
steps:
  - id: plan
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, plan.json, "{output}"]
    transitions: { success: build, failure: plan }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [plan, scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, build.json, "{output}"]
    checks: [scenarios]
    transitions: { success: record, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 5 }
    after_interruption: { mode: rerun }
  - id: record
    kind: command
    command: [git, hash-object, "{input:build}"]
    inputs: [build]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// The environment variable that sets the time the runner records.
pub(crate) const CLOCK: &str = "FACTORY_RUNNER_CLOCK";

/// The variable that sets how many seconds a minute of a step's time limit lasts.
const MINUTE: &str = "FACTORY_RUNNER_MINUTE";

/// The outputs that pass each agent step's check.
pub(crate) const PLAN: &str = "{\"plan\": 1}\n";
pub(crate) const BUILD: &str = "{\"build\": 1}\n";

/// A runner command started without waiting. Dropping it stops the command if it still runs.
///
/// When the test is failing and the script holds a hanging answer, dropping it first releases
/// the stand-in and gives the command `patience` polls to end by itself, because a command that
/// ends has waited for every stand-in it started. It then gives the stand-ins that outlived the
/// command `patience` polls to end. If one still runs, the scratch folder stays, so that
/// stand-in finds its release marker and finishes. The folder also stays when the command had to
/// be killed, because a stand-in it had just started may have created no file yet.
pub(crate) struct Runner {
    child: Option<Child>,
    script: PathBuf,
    /// How many polls, 50 milliseconds apart, each wait of a failing test's drop lasts.
    pub(crate) patience: usize,
    /// Set when a stand-in outlives the drop or may do so, so the scratch folder isn't removed
    /// under it.
    kept: Arc<AtomicBool>,
}

impl Runner {
    /// Waits for the command to end and returns what it printed.
    pub(crate) fn wait_with_output(mut self) -> std::io::Result<Output> {
        let child = self.child.take().expect("the command is waited for once");
        child.wait_with_output()
    }

    /// Whether the script holds an answer that hangs until the release marker appears.
    fn hangs(&self) -> bool {
        let script = fs::read(&self.script).unwrap_or_default();
        let script: Value = serde_json::from_slice(&script).unwrap_or_default();
        let mut answers = script
            .as_object()
            .into_iter()
            .flat_map(|steps| steps.values())
            .flat_map(|answers| answers.as_array().into_iter().flatten());
        answers.any(|answer| answer["hang"] == true)
    }
}

/// Whether a stand-in that answers from `script` still runs, by the file each one keeps while
/// it does.
pub(crate) fn stand_in_runs(script: &Path) -> bool {
    let Some(name) = script.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let prefix = format!("{name}.");
    script
        .parent()
        .and_then(|folder| fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let entry = entry.file_name();
            let entry = entry.to_string_lossy();
            entry.starts_with(&prefix) && entry.ends_with(".running")
        })
}

impl Deref for Runner {
    type Target = Child;

    fn deref(&self) -> &Child {
        self.child.as_ref().expect("the command is still held")
    }
}

impl DerefMut for Runner {
    fn deref_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("the command is still held")
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // A passing test releases its own stand-in, and may have rearmed the markers since.
        let failing = thread::panicking() && self.hangs();
        if failing {
            let _ = fs::write(self.script.with_extension("json.release"), "");
        }
        let mut killed = false;
        if let Some(child) = &mut self.child {
            // A stand-in that has created no file yet is still this command's child, so only
            // the command can wait for it.
            let polls = if failing { self.patience } else { 0 };
            for _ in 0..polls {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            killed = matches!(child.try_wait(), Ok(None));
            let _ = child.kill();
            let _ = child.wait();
        }
        if !failing {
            return;
        }
        // A stand-in outlives a command that was killed. One the command killed at a time
        // limit left its file behind, and this waits the whole time for it.
        let mut runs = true;
        for _ in 0..self.patience {
            runs = stand_in_runs(&self.script);
            if !runs {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        // A killed command may have started a stand-in that has created no file yet. Nothing
        // here can tell that it ended, so its folder stays too.
        if killed || runs {
            self.kept.store(true, Ordering::Relaxed);
        }
    }
}

/// Tests run at once in one process, so two that ask for the same name must not share a folder.
pub(crate) fn scratch_folders_of_the_same_name_are_separate() {
    let first = Scratch::new("same-name");
    let second = Scratch::new("same-name");
    assert_ne!(first.root, second.root);
    assert!(first.root.is_dir() && second.root.is_dir());
    drop(first);
    assert!(second.root.is_dir());
}

/// A run's private directories under the system temporary directory, outside every repository.
pub(crate) struct Scratch {
    pub(crate) root: PathBuf,
    pub(crate) state: PathBuf,
    pub(crate) work: PathBuf,
    pub(crate) script: PathBuf,
    /// Removes `root` when dropped.
    dir: Option<scratch::Scratch>,
    /// Set by a failing test's runner when a stand-in may still use the folder.
    kept: Arc<AtomicBool>,
    /// The time the next commands record, or `None` for the host's time.
    clock: Cell<Option<&'static str>>,
    /// The seconds a minute of a step's time limit lasts, or `None` for 60.
    minute: Cell<Option<&'static str>>,
    /// The search path of later runner commands, when set; otherwise they inherit this one.
    search: RefCell<Option<OsString>>,
    /// The runner binary later commands start, when set; otherwise the one Cargo built.
    binary: RefCell<Option<PathBuf>>,
    /// Variables set in the environment of later runner commands, which the steps and checks
    /// they start inherit.
    vars: RefCell<Vec<(&'static str, &'static str)>>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.kept.load(Ordering::Relaxed) {
            mem::forget(self.dir.take());
        }
    }
}

impl Scratch {
    /// The shared helper makes the root, because tests in this binary run at once in one
    /// process, and two that ask for the same name must get separate folders.
    pub(crate) fn new(test: &str) -> Self {
        let dir = scratch::Scratch::new("factory-dispatch", test);
        let root = dir.0.clone();
        let (state, work) = (root.join("state"), root.join("work"));
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("result.schema.json"), r#"{"type":"object"}"#).unwrap();
        fs::write(work.join("plan.json"), PLAN).unwrap();
        fs::write(work.join("build.json"), BUILD).unwrap();
        fs::write(work.join("flow.yaml"), FLOW).unwrap();
        fs::write(work.join("scope.txt"), "widgets\n").unwrap();
        let script = root.join("script.json");
        Self {
            root,
            state,
            work,
            script,
            dir: Some(dir),
            kept: Arc::default(),
            clock: Cell::new(None),
            minute: Cell::new(None),
            search: RefCell::new(None),
            binary: RefCell::new(None),
            vars: RefCell::new(Vec::new()),
        }
    }

    /// Sets `name` to `value` in the environment of every later runner command.
    pub(crate) fn var(&self, name: &'static str, value: &'static str) {
        self.vars.borrow_mut().push((name, value));
    }

    /// Makes a minute of a step's time limit last `seconds` in the commands that follow, through
    /// `FACTORY_RUNNER_MINUTE`.
    pub(crate) fn minute(&self, seconds: &'static str) {
        self.minute.set(Some(seconds));
    }

    /// Makes the commands that follow record `at` as their time, through `FACTORY_RUNNER_CLOCK`.
    pub(crate) fn clock(&self, at: &'static str) {
        self.clock.set(Some(at));
    }

    /// Puts `dir` first on the search path of every later runner command.
    pub(crate) fn use_checks(&self, dir: &Path) {
        self.use_checks_from(&[dir]);
    }

    /// Puts `dirs`, in order, first on the search path of every later runner command.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(crate) fn use_checks_from(&self, dirs: &[&Path]) {
        let inherited = env::var_os("PATH").unwrap_or_default();
        let mut search: Vec<PathBuf> = dirs.iter().map(|dir| dir.to_path_buf()).collect();
        search.extend(env::split_paths(&inherited));
        *self.search.borrow_mut() = Some(env::join_paths(search).unwrap());
    }

    /// Makes `dirs`, in order, the whole search path of every later runner command.
    #[cfg(unix)]
    pub(crate) fn search_only(&self, dirs: &[&Path]) {
        *self.search.borrow_mut() = Some(env::join_paths(dirs).unwrap());
    }

    /// Makes later commands start the runner binary at `binary`, such as a copy of it.
    #[cfg(windows)]
    pub(crate) fn use_runner(&self, binary: &Path) {
        *self.binary.borrow_mut() = Some(binary.to_owned());
    }

    /// Two copies of this binary as the check program `judge`, in `old` and `new` under the
    /// scratch root. The new copy has extra bytes at its end, so its SHA-256 differs while it
    /// still runs. Returns the two folders.
    pub(crate) fn judges(&self) -> (PathBuf, PathBuf) {
        let this = env::current_exe().unwrap();
        let name = format!("judge{}", env::consts::EXE_SUFFIX);
        let folders = (self.root.join("old"), self.root.join("new"));
        // The extra bytes go into a file that never runs, because a program that this process has
        // open for writing can't start on Linux.
        let newer = self.root.join("newer-judge");
        fs::copy(&this, &newer).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&newer).unwrap();
        std::io::Write::write_all(&mut file, b"a newer check").unwrap();
        for (from, dir) in [(&this, &folders.0), (&newer, &folders.1)] {
            fs::create_dir_all(dir).unwrap();
            copy_executable(from, &dir.join(&name));
        }
        folders
    }

    /// The number of record versions `run` has written.
    pub(crate) fn versions(&self, run: &str) -> usize {
        let dir = self.state.join("runs").join(run).join("record");
        fs::read_dir(dir)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().path();
                name.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .count()
    }

    /// Sets the stand-in dispatch program's answers for each step.
    pub(crate) fn answers(&self, script: &Value) {
        fs::write(&self.script, script.to_string()).unwrap();
    }

    /// Writes the prompt template for `step` where the runner looks for it.
    pub(crate) fn prompt(&self, step: &str, text: &str) {
        let dir = self.work.join("factory").join("prompts").join("flow");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{step}.md")), text).unwrap();
    }

    /// `runner` with the scratch root as its home directory, so nothing it shows can come from the
    /// home directory of whoever runs the tests, and with the clock `clock` set.
    fn runner(&self) -> Command {
        let mut runner = match self.binary.borrow().as_ref() {
            Some(binary) => Command::new(binary),
            None => Command::new(env!("CARGO_BIN_EXE_runner")),
        };
        runner
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .current_dir(&self.work)
            .stdin(Stdio::null());
        match self.clock.get() {
            Some(at) => runner.env(CLOCK, at),
            None => runner.env_remove(CLOCK),
        };
        match self.minute.get() {
            Some(seconds) => runner.env(MINUTE, seconds),
            None => runner.env_remove(MINUTE),
        };
        if let Some(search) = self.search.borrow().as_ref() {
            runner.env("PATH", search);
        }
        runner.envs(self.vars.borrow().iter().copied());
        runner
    }

    fn command(&self, run: &str, command: &str, rest: &[&str]) -> Command {
        let mut child = self.runner();
        child
            .arg(command)
            .args(["--state", self.state.to_str().unwrap(), "--run", run])
            .args(rest);
        child
    }

    /// The arguments of `runner run` with the stand-in as its dispatch program.
    fn run_args(&self, run: &str, rest: &[&str]) -> Vec<String> {
        let program = env::current_exe().unwrap();
        let state = self.state.to_str().unwrap();
        let mut args: Vec<String> = ["run", "--state", state, "--run", run]
            .iter()
            .chain(rest)
            .map(|arg| (*arg).to_owned())
            .collect();
        args.push("--".to_owned());
        args.push(program.to_str().unwrap().to_owned());
        args.push("stand-in".to_owned());
        args.push(self.script.to_str().unwrap().to_owned());
        args
    }

    /// The command line the runner receives for `invoke`, starting with its own path.
    pub(crate) fn line(&self, run: &str, command: &str, rest: &[&str]) -> Vec<String> {
        let state = self.state.to_str().unwrap();
        [
            env!("CARGO_BIN_EXE_runner"),
            command,
            "--state",
            state,
            "--run",
            run,
        ]
        .iter()
        .chain(rest)
        .map(|arg| (*arg).to_owned())
        .collect()
    }

    /// The command line the runner receives for `run_command`, starting with its own path.
    pub(crate) fn run_line(&self, run: &str, rest: &[&str]) -> Vec<String> {
        let mut line = vec![env!("CARGO_BIN_EXE_runner").to_owned()];
        line.extend(self.run_args(run, rest));
        line
    }

    /// `runner run` with the stand-in as its dispatch program.
    fn run_command(&self, run: &str, rest: &[&str]) -> Command {
        let mut command = self.runner();
        command.args(self.run_args(run, rest));
        command
    }

    /// Runs `runner run` with `rest` before the dispatch program, and waits for it to finish.
    pub(crate) fn launch(&self, run: &str, rest: &[&str]) -> Output {
        self.run_command(run, rest).output().unwrap()
    }

    /// Runs `runner run` with `rest` before the dispatch program and `extra` among the dispatch
    /// program's own arguments.
    pub(crate) fn launch_forwarding(&self, run: &str, rest: &[&str], extra: &[&str]) -> Output {
        let mut args = self.run_args(run, rest);
        args.extend(extra.iter().map(|arg| (*arg).to_owned()));
        self.runner().args(args).output().unwrap()
    }

    /// Starts `run` with the flow workflow and `scope.txt`, and waits for it to finish.
    pub(crate) fn start(&self, run: &str, budget: &str) -> Output {
        self.launch(run, &start_args(budget))
    }

    /// Starts `run` like `start`, with the runner's output streams in files, and waits only for
    /// the runner to exit. `output()` would also wait for every process that inherited the
    /// runner's pipes. Returns the exit status and the error output.
    pub(crate) fn start_to_files(&self, run: &str, budget: &str) -> (ExitStatus, String) {
        let stderr = self.root.join(format!("{run}.stderr"));
        let status = self
            .run_command(run, &start_args(budget))
            .stdout(File::create(self.root.join(format!("{run}.stdout"))).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .status()
            .unwrap();
        (status, fs::read_to_string(stderr).unwrap())
    }

    /// Resumes `run` and waits for it to finish.
    pub(crate) fn resume(&self, run: &str) -> Output {
        self.run_command(run, &[]).output().unwrap()
    }

    /// Starts `run` without waiting, for a test that kills it.
    pub(crate) fn spawn(&self, run: &str, budget: &str) -> Runner {
        self.spawn_with(run, &start_args(budget))
    }

    /// Resumes `run` without waiting, for a test that kills it.
    pub(crate) fn spawn_resume(&self, run: &str) -> Runner {
        self.spawn_with(run, &[])
    }

    /// Runs `runner run` with `rest` before the dispatch program without waiting, for a test
    /// that kills it.
    pub(crate) fn spawn_with(&self, run: &str, rest: &[&str]) -> Runner {
        self.started(self.run_command(run, rest))
    }

    fn started(&self, mut command: Command) -> Runner {
        let child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Runner {
            child: Some(child),
            script: self.script.clone(),
            // About twenty seconds.
            patience: 400,
            kept: Arc::clone(&self.kept),
        }
    }

    /// Runs another record command and waits for it to finish.
    pub(crate) fn invoke(&self, run: &str, command: &str, rest: &[&str]) -> Output {
        self.command(run, command, rest).output().unwrap()
    }

    /// Runs another record command without waiting, for a test that overlaps commands.
    pub(crate) fn spawn_invoke(&self, run: &str, command: &str, rest: &[&str]) -> Runner {
        self.started(self.command(run, command, rest))
    }

    /// Runs another record command, checks that it succeeded, and returns its standard output.
    pub(crate) fn ok(&self, run: &str, command: &str, rest: &[&str]) -> String {
        let out = self.invoke(run, command, rest);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "runner {command} failed: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    pub(crate) fn status(&self, run: &str) -> Value {
        serde_json::from_str(&self.ok(run, "status", &[])).unwrap()
    }

    /// The work orders the stand-in received, in order.
    pub(crate) fn dispatches(&self) -> Vec<Value> {
        let log = self.script.with_extension("json.log");
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The steps of the dispatches the stand-in received, in order.
    pub(crate) fn dispatched_steps(&self) -> Vec<String> {
        self.dispatches()
            .iter()
            .map(|order| order["step"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Waits until the stand-in creates `<script>.<suffix>`.
    pub(crate) fn wait_for(&self, suffix: &str) {
        self.wait_beside(suffix, None);
    }

    /// Waits until the stand-in creates `<script>.<suffix>`, and fails at once if the runner
    /// process `child` exits first.
    pub(crate) fn wait_while_running(&self, child: &mut Child, suffix: &str) {
        self.wait_beside(suffix, Some(child));
    }

    fn wait_beside(&self, suffix: &str, mut child: Option<&mut Child>) {
        let marker = self.script.with_extension(format!("json.{suffix}"));
        // About sixty seconds of polls, counted rather than read from a clock.
        for _ in 0..1200 {
            if marker.exists() {
                return;
            }
            if let Some(status) = child.as_mut().and_then(|child| child.try_wait().unwrap()) {
                let child = child.take().unwrap();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    std::io::Read::read_to_string(&mut pipe, &mut stderr).unwrap();
                }
                panic!("the runner exited with {status} before `{suffix}`: {stderr}");
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("the stand-in never created `{suffix}`");
    }

    /// Lets a hanging stand-in finish.
    pub(crate) fn release(&self) {
        fs::write(self.script.with_extension("json.release"), "").unwrap();
    }

    /// Removes the markers a hanging stand-in created or waited for, so the next one hangs too.
    pub(crate) fn rearm(&self) {
        for suffix in ["started", "release", "done"] {
            fs::remove_file(self.script.with_extension(format!("json.{suffix}"))).unwrap();
        }
    }
}

/// The arguments that start the flow workflow with `scope.txt` and `budget`.
pub(crate) fn start_args(budget: &str) -> [&str; 6] {
    [
        "--workflow",
        "flow.yaml",
        "--budget",
        budget,
        "--input",
        "scope=scope.txt",
    ]
}

/// Commits everything in `dir`, making it a Git repository first if needed, and returns the
/// commit's full ID. The identity is set here, and no host Git configuration or hook applies.
pub(crate) fn commit_all(dir: &Path, message: &str) -> String {
    if !dir.join(".git").exists() {
        git(dir, &["init", "--quiet"]);
    }
    git(dir, &["add", "--all"]);
    git(
        dir,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    git(dir, &["rev-parse", "HEAD"])
}

/// The commit `HEAD` names in the Git working tree `dir`.
pub(crate) fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

/// A `git` command in `dir` that reads no host configuration and runs no hooks: the global and
/// system configuration files are ignored, the identity is set here, and hooks are looked up in
/// the null device.
pub(crate) fn git_command(dir: &Path) -> Command {
    let no_hooks = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("git");
    command
        .args([
            "-c",
            "user.name=Factory Test",
            "-c",
            "user.email=test@example.com",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(["-c", &format!("core.hooksPath={no_hooks}")])
        .env("GIT_CONFIG_GLOBAL", no_hooks)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(dir)
        .stdin(Stdio::null());
    command
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_command(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    text(&out.stdout)
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}
