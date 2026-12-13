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
    "write-service-docs",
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
    /// Agents answer with each step's fixture unless `answers` lists other outputs for it.
    fn new(test: &str, references: &Value, answers: &[(&str, Vec<Value>)]) -> Self {
        let tree = Tree::new(test);
        crate::catalog::prepare(&tree);
        let catalog = crate::catalog::generate(&tree, &[]);
        assert_eq!(catalog.code, Some(0), "{}", catalog.stderr);
        let bin = tree.root.join("bin");
        install_runner(&bin);
        script_acceptance(&tree, 0, &fixture("run-acceptance"));
        let mut script = Map::new();
        for step in AGENT_STEPS {
            let given = answers.iter().find(|(name, _)| name == step);
            let outputs = given.map_or_else(|| vec![fixture(step)], |(_, outputs)| outputs.clone());
            script.insert((*step).to_owned(), Value::Array(outputs));
        }
        let script_path = tree.write("answers", &Value::Object(script));
        let mut inputs = Vec::new();
        let use_case = fixture("use-case");
        for (name, text) in [
            ("service", "Azure Resource Manager resource groups\n"),
            ("use-case", use_case.as_str().unwrap()),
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

/// The published draft carries the runner's summary of the run: the command, the terminal
/// state, and each action after the run ended. A missing or altered summary fails.
pub(crate) fn pull_request_carries_the_run_summary() {
    let walk = Walk::new("walk-summary", &fixture("references"), &[]);
    assert_eq!(walk.run("rg-pr").status.code(), Some(0));
    let notes = walk.tree.work().join("services/resource-groups/NOTES.md");
    fs::create_dir_all(notes.parent().unwrap()).unwrap();
    fs::write(
        &notes,
        "Resource group names are case-insensitive in requests.\n",
    )
    .unwrap();
    let commit = commit_all(&walk.tree.work(), "Note name case for resource groups");
    walk.runner(
        "rg-pr",
        "act",
        &[
            "--by",
            "Operator",
            "--action",
            "Noted name case in the service notes",
            "--reason",
            "Discovery recorded it; the workflow has no step for service notes",
            "--commit",
            &commit,
        ],
    );
    let summary = walk.runner("rg-pr", "summary", &[]);
    assert!(summary.contains(&commit), "{summary}");
    let body = fixture("publish-results")["pull_request"]["body"]
        .as_str()
        .unwrap()
        .to_owned();
    let check = |name: &str, draft: &str| {
        let path = walk.tree.root.join("files").join(name);
        fs::write(&path, draft).unwrap();
        let state = walk.state();
        let path = path.display().to_string();
        let args = ["--pull-request", &path, "--state", &state, "--run", "rg-pr"];
        let out = walk
            .command(env!("CARGO_BIN_EXE_prompts"))
            .args(args)
            .output()
            .unwrap();
        checked(&out)
    };
    let draft = format!("{body}\n\n## Workflow run\n\n{summary}");
    let passed = check("draft.md", &draft);
    assert_eq!(passed.code, Some(0), "{}", passed.stderr);

    check("bare.md", &body).names("publish-results: workflow-run-missing: ");
    let altered = draft.replace("Terminal state: completed.", "Terminal state: failed.");
    assert_ne!(altered, draft);
    check("altered.md", &altered).names("publish-results: workflow-run-mismatch: ");
}

/// A run in progress takes newer prompts, schemas, and check program from its working
/// directory, but keeps the workflow it started with, and so its contract.
pub(crate) fn in_flight_run_takes_newer_files_but_keeps_its_contract() {
    let walk = Walk::new("walk-upgrade", &fixture("references"), &[]);
    let work = walk.tree.work();
    let workflow = work.join(WORKFLOW);
    let current = fs::read_to_string(&workflow).unwrap();
    // The first workflow passed no contract and gave select-scope no use case to check against.
    let pinned = current
        .replace(", --contract, \"4\"", "")
        .replace(", --contract, \"5\"", "")
        .replace(", --input, use-case, \"{input:use-case}\"", "");
    assert_ne!(pinned, current);
    let template = work.join("factory/prompts/service-build/discover-behavior.md");
    let newer = fs::read_to_string(&template).unwrap();
    fs::write(&workflow, &pinned).unwrap();
    fs::write(&template, "Earlier discovery prompt.\n").unwrap();

    let mut start = vec!["--workflow", WORKFLOW, "--budget", "1000", "--workdir"];
    let dir = work.display().to_string();
    start.push(&dir);
    for input in &walk.inputs {
        start.extend(["--input", input]);
    }
    walk.runner("up", "start", &start);
    let order =
        |walk: &Walk| -> Value { serde_json::from_str(&walk.runner("up", "next", &[])).unwrap() };
    let submit = |walk: &Walk, step: &str, output: &Value| {
        let file = walk.tree.write(&format!("{step}-output"), output);
        let file = file.display().to_string();
        let args = ["--step", step, "--output", &file, "--spent", "1"];
        walk.runner("up", "submit", &args);
    };
    // The earlier contract recorded no experiences in scope or discovery.
    let mut scope = fixture("select-scope");
    scope.as_object_mut().unwrap().remove("experiences");
    assert_eq!(order(&walk)["step"], "select-scope");
    submit(&walk, "select-scope", &scope);

    // The operator puts the newer workflow, schemas, and prompts in the working directory.
    fs::write(&workflow, &current).unwrap();
    fs::write(&template, &newer).unwrap();

    let dispatched = order(&walk);
    assert_eq!(dispatched["step"], "discover-behavior");
    let prompt = fs::read_to_string(dispatched["prompt"].as_str().unwrap()).unwrap();
    let first = newer.lines().find(|line| !line.trim().is_empty()).unwrap();
    assert!(
        prompt.contains(first),
        "the newer prompt wasn't dispatched: {prompt}"
    );

    // A rule that applies under every contract takes effect.
    let mut discovery = fixture("discover-behavior");
    discovery.as_object_mut().unwrap().remove("experiences");
    let mut unsourced = discovery.clone();
    unsourced["external_operations"] = json!([{
        "name": "Acquire a token with a client secret",
        "method": "POST",
        "path": "/{tenant}/oauth2/v2.0/token",
        "provided_by": "Microsoft Entra ID",
        "sources": ["https://learn.microsoft.com/entra/identity-platform/v2-oauth2-client-creds-grant-flow"]
    }]);
    submit(&walk, "discover-behavior", &unsourced);
    let status = walk.runner("up", "status", &[]);
    assert!(status.contains("external-unsourced"), "{status}");

    // A field the newer contract requires stays optional for the run's pinned contract.
    assert_eq!(order(&walk)["step"], "discover-behavior");
    submit(&walk, "discover-behavior", &discovery);
    let next = order(&walk);
    let status = walk.runner("up", "status", &[]);
    assert_eq!(next["step"], "write-and-validate-scenarios", "{status}");
}

/// The workflow that writes the docs for a run that finished without the docs step.
const DOCS_WORKFLOW: &str = "factory/workflows/service-docs.yaml";

fn accepted_output(state: &str, record: &Value, step: &str) -> PathBuf {
    let result = record["results"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|result| result["step"] == step && result["passed"] == true)
        .unwrap();
    Path::new(state).join(result["output"].as_str().unwrap())
}

fn docs_command(walk: &Walk, record: &Value, run: &str) -> Command {
    let state = walk.state();
    let mut command = walk.command("runner");
    command
        .args(["run", "--state", &state, "--run", run])
        .args(["--workflow", DOCS_WORKFLOW, "--budget", "45", "--workdir"])
        .arg(walk.tree.work());
    for step in [
        "select-scope",
        "discover-behavior",
        "write-and-validate-scenarios",
        "build-the-fake",
        "run-acceptance",
    ] {
        let output = accepted_output(&state, record, step);
        command.args(["--input", &format!("{step}={}", output.display())]);
    }
    command
        .arg("--")
        .arg(env::current_exe().unwrap())
        .arg("dispatch")
        .arg(&walk.script);
    command
}

/// A contract-3 run from before the docs step has no portal-page scope and finishes without
/// the service's page.
/// A docs run started from the finished run's accepted outputs dispatches the production docs
/// prompt, checks the page with the production check, retries a page that fails it, and the
/// finished run records the commit as an action after it ended.
pub(crate) fn finished_run_gets_its_docs_from_its_record() {
    let mut outdated = fixture("write-service-docs");
    outdated["matrix_sha256"] = json!("1".repeat(64));
    let mut scope = fixture("select-scope");
    scope.as_object_mut().unwrap().remove("portal_pages");
    let answers = [
        (
            "write-service-docs",
            vec![outdated, fixture("write-service-docs")],
        ),
        ("select-scope", vec![scope]),
    ];
    let walk = Walk::new("walk-docs", &fixture("references"), &answers);
    let work = walk.tree.work();
    let workflow = work.join(WORKFLOW);
    let current = fs::read_to_string(&workflow).unwrap();
    let start = current
        .find("  # 7. Write the service's user documentation")
        .unwrap();
    let end = current.find("  # 8. Publish results").unwrap();
    let pinned = format!("{}{}", &current[..start], &current[end..])
        .replace("success: write-service-docs", "success: publish-results")
        .replace(", --contract, \"4\"", ", --contract, \"3\"")
        .replace(", write-service-docs, target-base", ", target-base");
    assert!(!pinned.contains("write-service-docs"), "{pinned}");
    fs::write(&workflow, &pinned).unwrap();
    let out = checked(&walk.run("rg-old"));
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(!walk.steps().iter().any(|step| step == "write-service-docs"));
    fs::write(&workflow, &current).unwrap();

    // The documented sequence: each input is the finished run's last accepted output.
    let record: Value = serde_json::from_str(&walk.runner("rg-old", "status", &[])).unwrap();
    let state = walk.state();
    let selected: Value = serde_json::from_slice(
        &fs::read(accepted_output(&state, &record, "select-scope")).unwrap(),
    )
    .unwrap();
    assert!(selected.get("portal_pages").is_none());
    let out = checked(
        &docs_command(&walk, &record, "rg-old-docs")
            .output()
            .unwrap(),
    );
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(
        out.stdout.contains("run `rg-old-docs` is complete"),
        "{}",
        out.stdout
    );
    let orders = walk.orders();
    let docs: Vec<&Value> = orders
        .iter()
        .filter(|order| order["step"] == "write-service-docs")
        .collect();
    assert_eq!(docs.len(), 2, "the outdated page wasn't retried");
    let template =
        fs::read_to_string(work.join("factory/prompts/service-build/write-service-docs.md"))
            .unwrap();
    let heading = template.lines().next().unwrap();
    let prompt = fs::read_to_string(docs[0]["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.contains(heading), "{prompt}");
    assert!(!prompt.contains("{input:"), "{prompt}");
    let status = walk.runner("rg-old-docs", "status", &[]);
    assert!(status.contains("matrix-hash"), "{status}");

    let commit = commit_all(&work, "Write the resource groups docs page");
    walk.runner(
        "rg-old",
        "act",
        &[
            "--by",
            "Operator",
            "--action",
            "Wrote the service docs page in run rg-old-docs",
            "--reason",
            "The run's workflow predates the docs step",
            "--commit",
            &commit,
        ],
    );
    let summary = walk.runner("rg-old", "summary", &[]);
    assert!(summary.contains(&commit), "{summary}");
    fs::remove_file(work.join("docs/services/resource-groups.coverage.json")).unwrap();
    let out = docs_command(&walk, &record, "rg-old-no-catalog")
        .output()
        .unwrap();
    assert!(!out.status.success(), "a backfill must publish its catalog");
    let rejected = walk.runner("rg-old-no-catalog", "status", &[]);
    assert!(rejected.contains("catalog-missing"), "{rejected}");
}
