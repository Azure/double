//! A private run directory, and helpers that run `runner` and `agent-dispatch` as separate
//! processes with this test binary standing in for the agent program.
use crate::{executable_copy::copy_executable, stand_in};
use serde_json::Value;
use std::{
    cell::Cell,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

#[expect(dead_code, reason = "these tests let the guard remove its folder")]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

/// One agent step whose check compares its output with `plan.json`.
const FLOW: &str = r#"
name: flow
inputs: [scope]
required_checks: [plan]
start: plan
steps:
  - id: plan
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, plan.json, "{output}"]
    checks: [plan]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 4 }
    after_interruption: { mode: rerun }
"#;

/// The output that passes the step's check.
pub(crate) const PLAN: &str = "{\"plan\": 1}\n";

/// The plugin name the test plugin declares.
pub(crate) const PLUGIN: &str = "test-plugin";

/// The instructions of the test plugin's agent.
pub(crate) const INSTRUCTIONS: &str = "# Sage\n\nSage plans the work.";

thread_local! {
    /// The agent program the test on this thread dispatches to.
    static PROGRAM: Cell<&'static str> = const { Cell::new("copilot") };
}

/// Runs `test` with `program` as the agent program its dispatches name.
pub(crate) fn with(program: &'static str, test: fn()) {
    PROGRAM.set(program);
    test();
}

/// The agent program this thread's test dispatches to.
pub(crate) fn program() -> &'static str {
    PROGRAM.get()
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
    /// Where the stand-in reads its answer and records its calls.
    stand_in: PathBuf,
    /// Removes `root` when dropped.
    _dir: scratch::Scratch,
}

impl Scratch {
    /// The shared helper makes the root, because tests in this binary run at once in one
    /// process, and two that ask for the same name must get separate folders.
    pub(crate) fn new(test: &str) -> Self {
        let dir = scratch::Scratch::new(&format!("factory-{}", program()), test);
        let root = dir.0.clone();
        let (state, work, stand_in) = (root.join("state"), root.join("work"), root.join("copilot"));
        let agents = work
            .join("plugin")
            .join("com.github.copilot")
            .join("agents");
        for dir in [&state, &work, &stand_in, &agents] {
            fs::create_dir_all(dir).unwrap();
        }
        let agent = format!(
            "---\ndescription: \"Plans the work.\"\ntools: [read, search, shell]\n---\n\n\
             {INSTRUCTIONS}\n"
        );
        for name in ["sage", "rowan"] {
            fs::write(agents.join(format!("{name}.agent.md")), &agent).unwrap();
        }
        let plugin = serde_json::json!({ "name": PLUGIN, "version": "0.1.0" });
        fs::write(work.join("plugin").join("plugin.json"), plugin.to_string()).unwrap();
        fs::write(work.join("result.schema.json"), r#"{"type":"object"}"#).unwrap();
        fs::write(work.join("plan.json"), PLAN).unwrap();
        fs::write(work.join("flow.yaml"), FLOW).unwrap();
        fs::write(work.join("scope.txt"), "widgets\n").unwrap();
        Self {
            root,
            state,
            work,
            stand_in,
            _dir: dir,
        }
    }

    /// Sets what the stand-in agent program does when it's called.
    pub(crate) fn answer(&self, answer: &Value) {
        fs::write(self.stand_in.join("answer.json"), answer.to_string()).unwrap();
    }

    /// Writes the plan step's prompt template where the runner looks for it.
    pub(crate) fn prompt(&self, text: &str) {
        let dir = self.work.join("factory").join("prompts").join("flow");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plan.md"), text).unwrap();
    }

    /// The arguments of each call the stand-in received, in order.
    pub(crate) fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.stand_in.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The prompt the stand-in for Claude Code read on standard input, or nothing.
    pub(crate) fn sent(&self) -> String {
        fs::read_to_string(self.stand_in.join("prompt.md")).unwrap_or_default()
    }

    /// The environment variables the stand-in for Claude Code started with: the value of each
    /// setting the call gets, and for any other whether it holds the known test value.
    pub(crate) fn environment(&self) -> serde_json::Map<String, Value> {
        serde_json::from_slice(&fs::read(self.stand_in.join("environment.json")).unwrap()).unwrap()
    }

    /// Replaces the definition of the test plugin's agent with `text`.
    pub(crate) fn define(&self, text: &str) {
        let agents = self.work.join("plugin").join("com.github.copilot");
        fs::write(agents.join("agents").join("sage.agent.md"), text).unwrap();
    }

    /// What the stand-in read from the file its prompt pointed to, or nothing.
    pub(crate) fn read(&self) -> String {
        fs::read_to_string(self.stand_in.join("read.md")).unwrap_or_default()
    }

    /// A process in the working directory, with the stand-in in place of the agent program and
    /// a Copilot home of its own, where the stand-in for Copilot keeps its session records. It
    /// starts without the credentials and Claude Code settings of whoever runs the tests.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn process(&self, program: &str) -> Command {
        let mut process = Command::new(program);
        for (name, _) in env::vars_os() {
            if private(&name.to_string_lossy()) {
                process.env_remove(&name);
            }
        }
        process
            .env(stand_in::VAR, &self.stand_in)
            .env("COPILOT_HOME", self.root.join("copilot-home"))
            .env_remove("FACTORY_RUNNER_MINUTE")
            .current_dir(&self.work)
            .stdin(Stdio::null());
        process
    }

    /// Starts `run` of the flow workflow with `agent-dispatch` as its dispatch program, given
    /// `extra` after the options that point it at the stand-in, and waits for it to finish.
    pub(crate) fn run(&self, run: &str, extra: &[&str]) -> Output {
        self.runner(run, extra).output().unwrap()
    }

    /// Starts `run` as [`Scratch::run`] does, with a minute of `minute` seconds, so the step's
    /// time limit passes quickly.
    pub(crate) fn run_with_minute(&self, run: &str, minute: &str, extra: &[&str]) -> Output {
        let mut runner = self.runner(run, extra);
        runner.env("FACTORY_RUNNER_MINUTE", minute);
        runner.output().unwrap()
    }

    fn runner(&self, run: &str, extra: &[&str]) -> Command {
        let state = self.state.to_str().unwrap();
        let mut runner = self.process(env!("CARGO_BIN_EXE_runner"));
        runner
            .args([
                "run",
                "--state",
                state,
                "--run",
                run,
                "--workflow",
                "flow.yaml",
            ])
            .args(["--budget", "20", "--input", "scope=scope.txt", "--"])
            .arg(env!("CARGO_BIN_EXE_agent-dispatch"))
            .arg(program())
            .args(options())
            .args(extra);
        runner
    }

    /// Continues `run` with `agent-dispatch` as its dispatch program, given `extra` after the
    /// options that point it at the stand-in, and waits for it to finish or stop.
    pub(crate) fn resume(&self, run: &str, extra: &[&str]) -> Output {
        let state = self.state.to_str().unwrap();
        let mut runner = self.process(env!("CARGO_BIN_EXE_runner"));
        runner
            .args(["run", "--state", state, "--run", run, "--"])
            .arg(env!("CARGO_BIN_EXE_agent-dispatch"))
            .arg(program())
            .args(options())
            .args(extra);
        runner.output().unwrap()
    }

    /// The agent's reply to the last order given to `dispatch`, kept beside the order.
    pub(crate) fn reply(&self) -> String {
        fs::read_to_string(self.root.join("order").join("reply.md")).unwrap()
    }

    /// Runs `agent-dispatch` on its own with `order` as the work order, as the runner would.
    pub(crate) fn dispatch(&self, order: &Value, options: &[String]) -> Output {
        self.dispatcher(order, options).output().unwrap()
    }

    /// The `agent-dispatch` process that [`Scratch::dispatch`] runs, not yet started, so a
    /// test can change its environment first.
    pub(crate) fn dispatcher(&self, order: &Value, options: &[String]) -> Command {
        self.dispatcher_for(program(), order, options)
    }

    /// The process that [`Scratch::dispatcher`] makes, with `program` as the agent program.
    pub(crate) fn dispatcher_for(
        &self,
        program: &str,
        order: &Value,
        options: &[String],
    ) -> Command {
        let dir = self.root.join("order");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("order.json");
        fs::write(&file, order.to_string()).unwrap();
        let mut dispatch = self.process(env!("CARGO_BIN_EXE_agent-dispatch"));
        dispatch.arg(program).args(options).arg(&file);
        dispatch
    }

    /// The process that [`Scratch::dispatcher`] makes when `agent-dispatch` itself launches the
    /// default `copilot`: no `--program`, and the stand-in, named `copilot`, first on `PATH`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(crate) fn dispatcher_on_path(&self, order: &Value, extra: &[&str]) -> Command {
        let bin = self.root.join("bin");
        let copy = copilot_copy(&bin);
        let options: Vec<String> = ["--plugin-dir", "plugin"]
            .iter()
            .chain(extra)
            .map(|option| (*option).to_owned())
            .collect();
        let mut dispatch = self.dispatcher(order, &options);
        let path = env::join_paths(
            std::iter::once(bin).chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
        )
        .unwrap();
        dispatch.env("PATH", path);
        assert!(copy.is_file());
        dispatch
    }

    /// A work order for the plan step, as the runner writes one.
    pub(crate) fn order(&self, prompt: Option<&Path>) -> Value {
        let dir = self.root.join("order");
        serde_json::json!({
            "run": "solo",
            "step": "plan",
            "agent": "Sage",
            "attempt": 1,
            "inputs": { "scope": self.work.join("scope.txt") },
            "prompt": prompt,
            "output": dir.join("output.json"),
            "minutes": 5,
            "reserved": 30,
        })
    }

    pub(crate) fn status(&self, run: &str) -> Value {
        let state = self.state.to_str().unwrap();
        let out = self
            .process(env!("CARGO_BIN_EXE_runner"))
            .args(["status", "--state", state, "--run", run])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

/// The options that point `agent-dispatch` at the stand-in and the test plugin.
pub(crate) fn options() -> Vec<String> {
    let program = env::current_exe().unwrap();
    let program = program.to_str().unwrap();
    ["--program", program, "--plugin-dir", "plugin"]
        .map(str::to_owned)
        .to_vec()
}

/// The options as [`options`] gives them, with `--program` naming a copy of the stand-in called
/// `copilot` in `dir`, as a wrapper that is named like Copilot would be.
pub(crate) fn options_as_copilot(dir: &Path) -> Vec<String> {
    let mut options = options();
    copilot_copy(dir)
        .to_str()
        .unwrap()
        .clone_into(&mut options[1]);
    options
}

/// A copy of the stand-in named `copilot`, or `copilot.exe` on Windows, in `dir`.
fn copilot_copy(dir: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "copilot.exe"
    } else {
        "copilot"
    };
    fs::create_dir_all(dir).unwrap();
    let copy = dir.join(name);
    copy_executable(&env::current_exe().unwrap(), &copy);
    copy
}

/// Whether the environment variable `name` can hold a credential, or is one that Claude Code
/// reads or sets.
fn private(name: &str) -> bool {
    let name = name.to_uppercase();
    name.starts_with("CLAUDE")
        || name.starts_with("ANTHROPIC")
        || ["TOKEN", "KEY", "SECRET", "PASSWORD", "CREDENTIAL"]
            .iter()
            .any(|part| name.contains(part))
}

/// Whether two paths name the same existing file or directory.
pub(crate) fn same(left: &Path, right: &Path) -> bool {
    fs::canonicalize(left).unwrap() == fs::canonicalize(right).unwrap()
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// What `agent-dispatch` prints for a call that spent `spent` units: the line that
/// says it started the agent program, then its spending.
pub(crate) fn started_then_spent(spent: u64) -> String {
    format!(
        "{}\n{}",
        serde_json::json!({ "started": true }),
        serde_json::json!({ "spent": spent })
    )
}
