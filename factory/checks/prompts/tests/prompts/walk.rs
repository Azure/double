//! The production workflow under the real runner, with stand-ins for agents and acceptance.
use crate::{
    adapter::script_acceptance,
    support::{Tree, WORKFLOW, authorized, checked, fixture, repo, scenario},
};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

const AGENT_STEPS: &[&str] = &[
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-the-fake",
    "check-and-repair",
    "publish-results",
];

/// Builds the runner into a target directory of its own, so the build doesn't wait on the
/// one running these tests, and copies it into `bin`.
fn install_runner(bin: &Path) {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("runner-build");
    let out = Command::new(cargo)
        .args(["build", "--quiet", "--locked", "--offline", "-j", "6"])
        .args([
            "-p",
            "factory-runner",
            "--bin",
            "runner",
            "--message-format=json",
        ])
        .arg("--manifest-path")
        .arg(repo().join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "building the runner failed: {stdout}");
    let executable = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|message| message["target"]["name"] == "runner" && message["executable"].is_string())
        .unwrap()["executable"]
        .as_str()
        .unwrap()
        .to_owned();
    let name = format!("runner{}", env::consts::EXE_SUFFIX);
    fs::copy(executable, bin.join(name)).unwrap();
}

/// A run of the production workflow in a private tree.
struct Walk {
    tree: Tree,
    script: PathBuf,
    inputs: Vec<String>,
}

impl Walk {
    /// Agents answer with each step's fixture unless `answers` lists other outputs for it. The
    /// tree's copy is a Git repository, and each build starts from and returns its first commit.
    fn new(test: &str, references: &Value, answers: &[(&str, Vec<Value>)]) -> Self {
        let tree = Tree::new(test);
        let base = commit_all(&tree.work(), "Base");
        let bin = tree.root.join("bin");
        install_runner(&bin);
        script_acceptance(&tree, 0, &fixture("run-acceptance"));
        let mut script = Map::new();
        for step in AGENT_STEPS {
            let given = answers.iter().find(|(name, _)| name == step);
            let mut outputs =
                given.map_or_else(|| vec![fixture(step)], |(_, outputs)| outputs.clone());
            if *step == "build-the-fake" {
                for output in &mut outputs {
                    output["commit"] = json!(base);
                    output["base"] = json!(base);
                }
            }
            script.insert((*step).to_owned(), Value::Array(outputs));
        }
        let script_path = tree.write("answers", &Value::Object(script));
        let mut inputs = Vec::new();
        for (name, text) in [
            ("service", "Azure Resource Manager resource groups\n"),
            (
                "use-case",
                "Create, check, list, and delete a resource group.\n",
            ),
            ("target-base", "main\n"),
        ] {
            let path = tree.root.join("files").join(format!("{name}.txt"));
            fs::write(&path, text).unwrap();
            inputs.push(format!("{name}={}", path.display()));
        }
        let versions =
            json!({ "api": ["2022-09-01"], "clients": { "azure-mgmt-resource": "23.1.1" } });
        for (name, value) in [("versions", &versions), ("references", references)] {
            inputs.push(format!("{name}={}", tree.write(name, value).display()));
        }
        Self {
            tree,
            script: script_path,
            inputs,
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("PATH", self.tree.path())
            .env("HOME", &self.tree.root)
            .env("USERPROFILE", &self.tree.root)
            .current_dir(self.tree.work())
            .stdin(Stdio::null());
        command
    }

    fn state(&self) -> String {
        self.tree.root.join("state").display().to_string()
    }

    /// Runs the workflow to its end with the stand-in dispatch program.
    fn run(&self, run: &str) -> Output {
        let mut command = self.command("runner");
        command
            .args(["run", "--state", &self.state(), "--run", run])
            .args(["--workflow", WORKFLOW, "--budget", "1000", "--workdir"])
            .arg(self.tree.work());
        for input in &self.inputs {
            command.args(["--input", input]);
        }
        command
            .arg("--")
            .arg(env::current_exe().unwrap())
            .arg("dispatch")
            .arg(&self.script);
        command.output().unwrap()
    }

    /// Runs a record command and returns its standard output, failing the test if it fails.
    fn runner(&self, run: &str, command: &str, rest: &[&str]) -> String {
        let out = self
            .command("runner")
            .args([command, "--state", &self.state(), "--run", run])
            .args(rest)
            .output()
            .unwrap();
        let result = checked(&out);
        assert_eq!(result.code, Some(0), "runner {command}: {}", result.stderr);
        result.stdout
    }

    /// The work orders the dispatch stand-in received, in order.
    fn orders(&self) -> Vec<Value> {
        fs::read_to_string(self.script.with_extension("json.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn steps(&self) -> Vec<String> {
        self.orders()
            .iter()
            .map(|order| order["step"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// Commits everything in `dir`, making it a Git repository first if needed, and returns the
/// commit's full ID. The identity is set here, so no Git configuration is read or written.
fn commit_all(dir: &Path, message: &str) -> String {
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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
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
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let result = checked(&out);
    assert_eq!(result.code, Some(0), "git {args:?}: {}", result.stderr);
    result.stdout.trim().to_owned()
}

/// With no reference run authorized, the production workflow runs every step with its
/// production prompt and completes, with Azure validation left open in the published result.
pub(crate) fn production_run_completes_without_a_reference() {
    let walk = Walk::new("walk-complete", &fixture("references"), &[]);
    let out = checked(&walk.run("rg-1"));
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(
        out.stdout.contains("run `rg-1` is complete"),
        "{}",
        out.stdout
    );
    assert_eq!(walk.steps(), AGENT_STEPS);
    for order in walk.orders() {
        let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
        assert!(!prompt.trim().is_empty(), "{order}");
        assert!(!prompt.contains("{input:"), "unexpanded input in {order}");
    }
    let summary = walk.runner("rg-1", "summary", &[]);
    assert!(summary.contains("Terminal state: completed."), "{summary}");
}

/// An authorized reference run that hasn't run holds the run before the build: a scenario
/// locked from the contract fails its check, and the corrected output blocks the run.
pub(crate) fn unrun_authorization_holds_the_production_run() {
    let mut waiting = fixture("write-and-validate-scenarios");
    waiting["awaiting_reference"] = json!(true);
    let entry = scenario(&mut waiting, "rg-delete");
    entry["validation"] =
        json!({ "kind": "awaiting-reference", "authorization": "rg-reference-1" });
    entry["locked"] = json!(false);
    let answers = [(
        "write-and-validate-scenarios",
        vec![fixture("write-and-validate-scenarios"), waiting],
    )];
    let walk = Walk::new("walk-held", &authorized("rg-delete"), &answers);
    let out = checked(&walk.run("rg-held"));
    assert_eq!(out.code, Some(3), "{}", out.stderr);
    let blocked: Value = serde_json::from_str(out.stdout.trim()).unwrap();
    assert_eq!(blocked["blocked"]["step"], "write-and-validate-scenarios");
    assert_eq!(
        walk.steps(),
        [
            "select-scope",
            "discover-behavior",
            "write-and-validate-scenarios",
            "write-and-validate-scenarios"
        ]
    );
    let status = walk.runner("rg-held", "status", &[]);
    assert!(
        status.contains("validation-mismatch: rg-delete"),
        "the repair task doesn't name the defect: {status}"
    );
}
