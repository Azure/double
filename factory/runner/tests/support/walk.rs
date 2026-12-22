//! Walks a production workflow through the real runner with `git` stand-ins for its checks.

use serde_json::{Map, Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};
use yaml_rust2::{Yaml, YamlLoader};

/// The production workflow directory, two levels above the runner crate.
pub(crate) fn workflows() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../workflows")
}

fn runner(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_runner"))
        .args(args)
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Runs `runner validate` on a production workflow.
pub(crate) fn validate(name: &str) -> Output {
    let file = workflows().join(format!("{name}.yaml"));
    runner(
        &["validate", "--workflow", file.to_str().unwrap()],
        &workflows(),
    )
}

/// A private copy of one production workflow under the system temporary directory, outside
/// every repository. Each validation and command is replaced with a `git` stand-in, so the
/// runner walks the production steps, inputs, transitions, checks, and limits unchanged.
pub(crate) struct Walk {
    pub(crate) root: PathBuf,
    state: PathBuf,
    run: &'static str,
}

impl Drop for Walk {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

impl Walk {
    /// Copies `name`, each workflow it calls, their schemas and the shared schemas they cite, and
    /// starts a run with each of `inputs` as a file named after itself. `failing` command steps
    /// exit 1; every other step passes when its output equals `pass/<step>.json`.
    pub(crate) fn new(name: &str, test: &str, failing: &[&str], inputs: &[&str]) -> Self {
        Self::budgeted(name, test, failing, inputs, Some("100000"))
    }

    /// Starts the run as [`Walk::new`] does, with `budget` as `--budget`, or with the
    /// workflow's own budget when it's `None`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(crate) fn budgeted(
        name: &str,
        test: &str,
        failing: &[&str],
        inputs: &[&str],
        budget: Option<&str>,
    ) -> Self {
        let root = env::temp_dir().join(format!("factory-workflow-{test}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let (state, work) = (root.join("state"), root.join("work"));
        for dir in [
            &state,
            &work.join("schemas"),
            &work.join("pass"),
            &root.join("schemas"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        // The workflow schemas cite the shared schemas in `factory/schemas` as `../../schemas/`,
        // which from `work/schemas` is the `schemas` folder beside `work`.
        let copies = [
            (workflows().join("schemas"), work.join("schemas")),
            (workflows().join("../schemas"), root.join("schemas")),
        ];
        for (from, to) in copies {
            for entry in fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
                }
            }
        }
        fs::write(work.join("pass/differs.json"), "{}\n").unwrap();
        copy(name, "workflow.yaml", &work, failing);
        for input in inputs {
            fs::write(work.join(input), format!("{input}\n")).unwrap();
        }
        let walk = Self {
            root,
            state,
            run: "walk",
        };
        let mut args = vec!["--workflow", "workflow.yaml"];
        if let Some(budget) = budget {
            args.extend(["--budget", budget]);
        }
        let pairs: Vec<String> = inputs
            .iter()
            .map(|input| format!("{input}={input}"))
            .collect();
        for pair in &pairs {
            args.extend(["--input", pair.as_str()]);
        }
        walk.ok("start", &args);
        walk
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    /// Runs a runner command on this run.
    pub(crate) fn invoke(&self, command: &str, rest: &[&str]) -> Output {
        let state = self.state.to_str().unwrap();
        let mut args = vec![command, "--state", state, "--run", self.run];
        args.extend_from_slice(rest);
        runner(&args, &self.work())
    }

    /// Runs a runner command on this run and returns its standard output.
    pub(crate) fn ok(&self, command: &str, rest: &[&str]) -> String {
        let out = self.invoke(command, rest);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "runner {command} {rest:?} failed: {stderr}"
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Removes each saved version of the run record after the latest one that `stopped` picks,
    /// as if the runner had stopped right after saving it.
    pub(crate) fn stop_at(&self, stopped: impl Fn(&Value) -> bool) {
        let records = self.state.join("runs").join(self.run).join("record");
        let mut versions: Vec<(u64, PathBuf)> = fs::read_dir(&records)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let stem = path.file_stem().unwrap().to_str().unwrap();
                (stem.parse().unwrap(), path)
            })
            .collect();
        versions.sort();
        let kept = versions
            .iter()
            .rposition(|(_, path)| {
                stopped(&serde_json::from_slice(&fs::read(path).unwrap()).unwrap())
            })
            .expect("no saved record matches");
        for (_, path) in &versions[kept + 1..] {
            fs::remove_file(path).unwrap();
        }
    }

    /// The next work order, or the blocked or complete message as a string.
    pub(crate) fn next(&self) -> Value {
        let out = self.ok("next", &[]);
        serde_json::from_str(&out).unwrap_or_else(|_| Value::String(out.trim().to_owned()))
    }

    /// Makes `output` the passing answer of `step`, whose check compares the file named for the
    /// step's own ID, the last part of its path.
    pub(crate) fn pass(&self, step: &str, output: &Value) {
        let id = step.rsplit('/').next().unwrap_or(step);
        fs::write(
            self.work().join(format!("pass/{id}.json")),
            output.to_string(),
        )
        .unwrap();
    }

    /// Submits `output` for the dispatched `step`. When `passes`, the output becomes the step's
    /// passing answer first; otherwise its check fails. Asserts the runner's verdict.
    pub(crate) fn submit(&self, step: &str, output: &Value, passes: bool) {
        let text = output.to_string();
        if passes {
            self.pass(step, output);
        }
        let file = self
            .root
            .join(format!("{}-output.json", step.replace('/', "-")));
        fs::write(&file, &text).unwrap();
        let said = self.ok(
            "submit",
            &[
                "--step",
                step,
                "--output",
                file.to_str().unwrap(),
                "--spent",
                "0",
            ],
        );
        let verdict = if passes { "passed" } else { "failed" };
        assert_eq!(said.trim(), format!("step `{step}` {verdict} its check"));
    }

    /// Takes each dispatched step in turn, answering with passing `outputs`, and returns the
    /// steps with their agents in dispatch order.
    pub(crate) fn dispatches(&self, outputs: &[(&str, Value)]) -> Vec<(String, String)> {
        let mut order = Vec::new();
        for (expected, output) in outputs {
            let work = self.next();
            let step = work["step"].as_str().unwrap_or_default().to_owned();
            let agent = work["agent"].as_str().unwrap_or_default().to_owned();
            assert_eq!(&step, expected, "unexpected work order {work}");
            self.submit(&step, output, true);
            order.push((step, agent));
        }
        order
    }

    /// The run record.
    pub(crate) fn status(&self) -> Value {
        serde_json::from_str(&self.ok("status", &[])).unwrap()
    }

    /// The `(from, to, passed, reused)` transitions in order.
    pub(crate) fn transitions(&self) -> Vec<(String, String, bool, bool)> {
        self.status()["transitions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|transition| {
                (
                    transition["from"].as_str().unwrap().to_owned(),
                    transition["to"].as_str().unwrap().to_owned(),
                    transition["passed"] == true,
                    transition["reused"] == true,
                )
            })
            .collect()
    }
}

/// Writes production workflow `name` to `file` in `work` with each validation and command
/// replaced with a `git` stand-in, and each workflow its call steps run to `<name>.yaml` beside
/// it, where the runner reads a called workflow.
fn copy(name: &str, file: &str, work: &Path, failing: &[&str]) {
    let source = fs::read_to_string(workflows().join(format!("{name}.yaml"))).unwrap();
    let mut workflow = to_value(&YamlLoader::load_from_str(&source).unwrap()[0]);
    let mut called = Vec::new();
    for step in workflow["steps"].as_array_mut().unwrap() {
        let id = step["id"].as_str().unwrap().to_owned();
        let pass = format!("pass/{id}.json");
        if let Some(child) = step["workflow"].as_str() {
            called.push(child.to_owned());
        }
        if step.get("command").is_some() {
            let command = if failing.contains(&id.as_str()) {
                json!([
                    "git",
                    "diff",
                    "--no-index",
                    "--quiet",
                    "pass/differs.json",
                    &pass
                ])
            } else {
                json!(["git", "hash-object", &pass])
            };
            step["command"] = command;
            step["validation"] = json!(["git", "hash-object", "{output}"]);
            fs::write(work.join(&pass), "{\"command\": true}\n").unwrap();
        } else {
            step["validation"] = json!(["git", "diff", "--no-index", "--quiet", pass, "{output}"]);
        }
    }
    // JSON is YAML, so the runner reads the edited copy as written.
    fs::write(work.join(file), workflow.to_string()).unwrap();
    for child in called {
        copy(&child, &format!("{child}.yaml"), work, failing);
    }
}

fn to_value(yaml: &Yaml) -> Value {
    match yaml {
        Yaml::String(text) | Yaml::Real(text) => Value::String(text.clone()),
        Yaml::Integer(number) => json!(number),
        Yaml::Boolean(flag) => json!(flag),
        Yaml::Array(items) => Value::Array(items.iter().map(to_value).collect()),
        Yaml::Hash(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.as_str().unwrap().to_owned(), to_value(value)))
                .collect::<Map<_, _>>(),
        ),
        _ => Value::Null,
    }
}
