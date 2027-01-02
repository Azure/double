//! The runner with the shipped `prompts` check: a build that committed its work and returned an
//! empty scenario list is asked once for the list, and the answer that lists it passes. An agent
//! can check its draft, and a target base with notes after the commit doesn't repeat a step. Each
//! shipped step whose prompt commits goes to an agent that can run commands.
use crate::support::{Scratch, commit_all, head, text};
use factory_runner::agent;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use yaml_rust2::YamlLoader;

/// The repository this test runs from.
pub(crate) fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Files the build check reads, relative to the repository root.
const FILES: &[&str] = &[
    "factory/workflows/service-build.yaml",
    "factory/schemas/pack.schema.json",
    "docs/services/services.yaml",
    "factory/protocols.yaml",
];

/// Directories the build check reads, copied whole, relative to the repository root.
const DIRS: &[&str] = &["factory/workflows/schemas", "factory/prompts/service-build"];

/// Files of the Microsoft Graph service the build changes, all within the paths the registry
/// gives it.
const CHANGED: &[&str] = &[
    "crates/azure-double/src/graph.rs",
    "crates/azure-double/src/graph/auth.rs",
    "crates/azure-double/src/graph/membership.rs",
    "crates/azure-double/src/graph/query.rs",
    "docs/services/graph/routes.md",
    "tests/acceptance/graph/Fixture.cs",
    "tests/acceptance/graph/Program.cs",
];

/// A location discovery read, cited by each scenario the recorded build left unimplemented.
const READ: &str = "https://learn.microsoft.com/en-us/graph/api/overview?view=graph-rest-1.0";

/// A package at the root of the working tree that builds and passes its tests, with a lockfile
/// so that `--locked` passes, and a `.gitignore` that keeps its build output out of Git. From
/// contract 27 the shipped check builds the package at the build's commit.
const PACKAGE: &[(&str, &str)] = &[
    (".gitignore", "target/\n"),
    (
        "Cargo.toml",
        "[package]\nname = \"graph\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n",
    ),
    (
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"graph\"\nversion = \"0.1.0\"\n",
    ),
    (
        "src/lib.rs",
        "//! The package the stand-in build commits.\n",
    ),
];

/// Builds the shipped `prompts` check in the directory that holds this test's own build, where
/// the workspace build has usually left it, and returns the executable.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn prompts_binary() -> PathBuf {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args(["build", "--quiet", "--locked", "--offline", "-j", "6"])
        .args(["-p", "factory-prompts-check", "--bin", "prompts"])
        .arg("--message-format=json")
        .arg("--manifest-path")
        .arg(repo().join("Cargo.toml"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|message| message["target"]["name"] == "prompts" && message["executable"].is_string())
        .unwrap()["executable"]
        .as_str()
        .map(PathBuf::from)
        .unwrap()
}

/// Copies the files the build check reads into the scratch working tree.
fn copy_inputs(work: &Path) {
    for file in FILES {
        let to = work.join(file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(repo().join(file), to).unwrap();
    }
    for dir in DIRS {
        let to = work.join(dir);
        fs::create_dir_all(&to).unwrap();
        for entry in fs::read_dir(repo().join(dir)).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// The production `step`'s `inputs` list, as written, such as
/// `[write-and-validate-scenarios, target-base]`.
pub(crate) fn production_inputs(work: &Path, step: &str) -> String {
    let production = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let step = production
        .split(&format!("  - id: {step}\n"))
        .nth(1)
        .unwrap();
    let line = step
        .lines()
        .find(|line| line.trim_start().starts_with("inputs:"));
    line.unwrap()
        .trim()
        .trim_start_matches("inputs:")
        .trim()
        .to_owned()
}

/// A workflow with one build step whose inputs and check are the production build-the-fake
/// step's, as the production workflow runs it, so the dispatch renders every prompt line the
/// production step gets. The step opts in to being asked again after a commit as production does.
fn workflow(work: &Path, limits: &str) -> String {
    let production = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let validation = production
        .lines()
        .find(|line| line.contains("--step, build-the-fake,"))
        .unwrap()
        .trim();
    let inputs = production_inputs(work, "build-the-fake");
    format!(
        "name: flow
inputs: {inputs}
required_checks: [scenarios]
start: build
steps:
  - id: build
    kind: agent
    agent: Rowan
    inputs: {inputs}
    ask_again_after_commit: true
    output_schema: result.schema.json
    {validation}
    checks: [scenarios]
    transitions: {{ success: complete, failure: build }}
    {limits}
    after_interruption: {{ mode: rerun }}
"
    )
}

/// Makes the production build-the-fake prompt the prompt of the flow's `build` step.
fn production_prompt(work: &Path) {
    let prompts = work.join("factory/prompts");
    fs::create_dir_all(prompts.join("flow")).unwrap();
    let from = prompts.join("service-build/build-the-fake.md");
    fs::copy(from, prompts.join("flow/build.md")).unwrap();
}

/// The build-the-fake output the Graph run returned, based on `base` and committed at the head
/// the stand-in substitutes, with sources for the scenarios it left unimplemented.
fn recorded(base: &str) -> Value {
    let file =
        repo().join("factory/fixtures/prompts/service-build/recorded/graph-build-the-fake.json");
    let mut build: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    build["base"] = json!(base);
    build["commit"] = json!("{head}");
    for entry in build["scenarios"].as_array_mut().unwrap() {
        if entry["status"] == "not-implemented" {
            entry["sources"] = json!([READ]);
        }
    }
    build
}

/// Scenarios that lock each scenario `build` implemented and leave the rest unlocked.
fn scenarios_for(build: &Value) -> Value {
    let scenarios: Vec<Value> = build["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            json!({
                "case": { "id": entry["id"], "expected_result": entry["expected_result"] },
                "locked": entry["status"] == "implemented",
                "required": true
            })
        })
        .collect();
    json!({ "service": "graph", "awaiting_reference": false, "unsupported": [], "scenarios": scenarios })
}

/// Takes the `spec` pin out of Graph's entry in the copied registry, because the copy has no
/// `cargo xtask coverage` to check the pin's operations with. The pin is the last field of the
/// entry.
fn unpin_graph(work: &Path) {
    let file = work.join("docs/services/services.yaml");
    let registry = fs::read_to_string(&file).unwrap();
    let entry = registry.find("  - short: graph\n").unwrap();
    let pin = entry + registry[entry..].find("    spec:\n").unwrap();
    let next = pin + registry[pin..].find("\n  - short: ").unwrap() + 1;
    assert!(
        !registry[entry + 1..pin].contains("  - short: "),
        "the registry pins Graph"
    );
    fs::write(file, format!("{}{}", &registry[..pin], &registry[next..])).unwrap();
}

/// A build that committed its Graph files and returned an empty scenario list fails the shipped
/// check with exit status 3, so the runner asks the step once for the list instead of using its
/// only attempt. The production prompt the second dispatch reads names the commit and asks for its
/// result without new work, and the answer that lists the same commit passes the same check. The
/// tree holds a package that builds, which the check builds with the host's cargo, since the test
/// has no build image.
pub(crate) fn shipped_check_asks_a_committed_build_for_its_list() {
    let scratch = Scratch::new("shipped-unlisted");
    let work = scratch.work.clone();
    copy_inputs(&work);
    unpin_graph(&work);
    production_prompt(&work);
    let limits = "limits: { attempts: 1, minutes: 5, spending: 5 }";
    fs::write(work.join("flow.yaml"), workflow(&work, limits)).unwrap();
    for path in CHANGED {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "before\n").unwrap();
    }
    for (path, text) in PACKAGE {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = commit_all(&work, "Base");
    let build = recorded(&base);
    let mut unlisted = build.clone();
    unlisted["scenarios"] = json!([]);
    let scenarios = scratch.root.join("scenarios.json");
    fs::write(&scenarios, scenarios_for(&build).to_string()).unwrap();
    let discovery = scratch.root.join("discovery.json");
    fs::write(&discovery, json!({ "read": [READ] }).to_string()).unwrap();

    let prompts = prompts_binary();
    scratch.use_checks(prompts.parent().unwrap());
    scratch.var("DOUBLE_PROMPTS_HOST_CARGO", "1");
    let dir = work.to_str().unwrap();
    scratch.answers(&json!({
        "build": [
            { "output": unlisted.to_string(), "spent": 1, "commit": dir, "paths": CHANGED },
            { "output": build.to_string(), "spent": 1, "at": dir },
        ],
    }));
    let target = scratch.root.join("target-base.txt");
    fs::write(&target, format!("{base}\n")).unwrap();
    let scope = scratch.root.join("scope.json");
    fs::write(&scope, json!({ "service": "graph" }).to_string()).unwrap();
    let crates = scratch.root.join("crates.json");
    fs::write(
        &crates,
        json!({ "base": base, "commit": base, "protocols": [] }).to_string(),
    )
    .unwrap();
    let registration = scratch.root.join("registration.json");
    fs::write(
        &registration,
        json!({ "service": "graph", "base": base, "commit": base }).to_string(),
    )
    .unwrap();
    let given = [
        ("write-and-validate-scenarios", scenarios),
        ("build-protocol-crates", crates),
        ("register-service", registration),
        ("discover-behavior", discovery),
        ("select-scope", scope),
        ("target-base", target),
    ];
    let mut args = ["--workflow", "flow.yaml", "--budget", "20"]
        .map(String::from)
        .to_vec();
    for name in production_inputs(&work, "build-the-fake")
        .trim_matches(['[', ']'])
        .split(", ")
    {
        let (_, file) = given.iter().find(|(given, _)| *given == name).unwrap();
        args.extend(["--input".to_owned(), format!("{name}={}", file.display())]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = scratch.launch("shipped-unlisted", &args);
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{shown}");

    assert_eq!(scratch.dispatched_steps(), ["build", "build"]);
    let committed = head(&work);
    let second = &scratch.dispatches()[1];
    asks_for_the_commit(second, &committed);
    let repairs = &second["repairs"];
    let actual = repairs[0]["actual"].as_str().unwrap();
    assert!(
        actual.contains("exited with status 3") && actual.contains("scenarios-unlisted"),
        "{actual}"
    );
    let status = scratch.status("shipped-unlisted");
    assert_eq!(status["status"], "complete", "{status}");
    let answer = fs::read(second["output"].as_str().unwrap()).unwrap();
    let answer: Value = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer["commit"], json!(committed), "{answer}");
    assert_eq!(head(&work), committed);
}

/// Asserts that the second dispatch's rendered prompt, the production build prompt with its
/// repair task, asks for the result of `commit` and tells the build to leave it unchanged.
fn asks_for_the_commit(dispatch: &Value, commit: &str) {
    let prompt = fs::read_to_string(dispatch["prompt"].as_str().unwrap()).unwrap();
    let (template, repair) = prompt
        .split_once("## Earlier attempts failed their checks")
        .unwrap();
    assert!(template.starts_with("# Build the fake"), "{template}");
    let section = template
        .split_once("## Asked for the result of a commit")
        .unwrap()
        .1;
    for wanted in [
        "Don't do steps 1 to 10 again",
        "don't start from",
        "Leave the service worktree and the named commit unchanged",
        "make no new commit",
        "Return the complete result for the named commit",
    ] {
        assert!(section.contains(wanted), "{wanted:?} is not in:\n{section}");
    }
    let expected = dispatch["repairs"][0]["expected"].as_str().unwrap();
    for text in [repair, expected] {
        assert!(text.contains(commit), "{commit} is not in:\n{text}");
        assert!(text.contains("make no new commit"), "{text}");
    }
}

/// The production check-and-repair step and its production failure routing in a flow whose
/// success ends the run and whose other step is a stand-in for build-the-fake. The step has two
/// attempts, so a run that keeps failing it blocks.
fn evaluation_workflow(work: &Path) -> String {
    let production = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let validation = production
        .lines()
        .find(|line| line.contains("--step, check-and-repair,"))
        .unwrap()
        .trim();
    let step = production
        .split("  - id: check-and-repair\n")
        .nth(1)
        .unwrap();
    let step = step.split("\n  - id: ").next().unwrap();
    let transitions = step
        .lines()
        .find(|line| line.trim_start().starts_with("transitions:"))
        .unwrap()
        .trim()
        .replace("run-acceptance", "complete");
    format!(
        "name: flow
inputs: [write-and-validate-scenarios]
required_checks: [package]
start: check-and-repair
steps:
  - id: check-and-repair
    kind: agent
    agent: Ellis
    inputs: [write-and-validate-scenarios]
    output_schema: result.schema.json
    {validation}
    checks: [package]
    {transitions}
    limits: {{ attempts: 2, minutes: 5, spending: 5 }}
    after_interruption: {{ mode: rerun }}
  - id: build-the-fake
    kind: agent
    agent: Rowan
    inputs: [write-and-validate-scenarios]
    output_schema: result.schema.json
    validation: [git, hash-object, \"{{output}}\"]
    transitions: {{ success: check-and-repair, failure: build-the-fake }}
    limits: {{ attempts: 4, minutes: 5, spending: 5 }}
    after_interruption: {{ mode: rerun }}
"
    )
}

/// An evaluation of one locked scenario that matches the evaluation schema. A `result` of
/// `failed` is a defect in the build; the files it cites don't exist, which is a defect in the
/// evaluation's own output.
fn evaluation(result: &str, seed: &str) -> String {
    json!({
        "commit": "0".repeat(40),
        "package": {
            "command": "cargo test",
            "result": "passed",
            "image": "1".repeat(64),
            "suite": "tests/acceptance/suite.yaml",
            "record": "runs/flow/package.log"
        },
        "seed": seed,
        "generated": [{ "scenario": "s1", "field": "name", "value": "fresh-value" }],
        "scenarios": [{ "id": "s1", "result": result, "artifact": "runs/flow/s1.log" }],
        "repairs": []
    })
    .to_string()
}

/// Runs the flow with the production check-and-repair step against the answers the stand-in gives
/// it, and returns each work order the runner dispatched.
fn evaluation_orders(name: &str, answers: &[String]) -> Vec<Value> {
    let scratch = Scratch::new(name);
    let work = scratch.work.clone();
    copy_inputs(&work);
    fs::write(work.join("flow.yaml"), evaluation_workflow(&work)).unwrap();
    let scenarios = scratch.root.join("scenarios.json");
    let locked = json!({
        "service": "graph",
        "awaiting_reference": false,
        "unsupported": [],
        "scenarios": [{ "case": { "id": "s1", "expected_result": "ok" }, "locked": true, "required": true }]
    });
    fs::write(&scenarios, locked.to_string()).unwrap();
    let prompts = prompts_binary();
    scratch.use_checks(prompts.parent().unwrap());
    let evaluations: Vec<Value> = answers
        .iter()
        .map(|output| json!({ "output": output, "spent": 1 }))
        .collect();
    scratch.answers(&json!({
        "check-and-repair": evaluations,
        "build-the-fake": [{ "output": "{}", "spent": 1 }],
    }));
    let input = format!("write-and-validate-scenarios={}", scenarios.display());
    let out = scratch.launch(
        name,
        &[
            "--workflow",
            "flow.yaml",
            "--budget",
            "20",
            "--input",
            &input,
        ],
    );
    assert!(
        !text(&out.stderr).contains("error"),
        "{}",
        text(&out.stderr)
    );
    scratch.dispatches()
}

/// The step and attempt number of each work order [`evaluation_orders`] returns.
fn evaluation_route(name: &str, answers: &[String]) -> Vec<(String, u64)> {
    evaluation_orders(name, answers)
        .iter()
        .map(|order| {
            (
                order["step"].as_str().unwrap().to_owned(),
                order["attempt"].as_u64().unwrap(),
            )
        })
        .collect()
}

/// A check-and-repair output whose only findings are about the evaluation's own output, a seed
/// that isn't 16 hexadecimal digits, is checked again by the same step, which spends its own
/// attempts, and never goes to the build.
pub(crate) fn evaluation_output_findings_retry_check_and_repair() {
    let bad = evaluation("passed", "2026-12-30");
    let steps = evaluation_route("evaluation-output", &[bad.clone(), bad]);
    let expected = [
        ("check-and-repair".to_owned(), 1),
        ("check-and-repair".to_owned(), 2),
    ];
    assert_eq!(steps, expected);
}

/// A finding that names a defect in the build, a failed scenario, sends the run to the build even
/// when the evaluation's own files are also missing.
pub(crate) fn build_defect_findings_still_route_to_the_build() {
    let failed = evaluation("failed", "0123456789abcdef");
    let steps = evaluation_route("evaluation-build-defect", &[failed]);
    let expected = [
        ("check-and-repair".to_owned(), 1),
        ("build-the-fake".to_owned(), 1),
    ];
    assert_eq!(steps[..2], expected);
}

/// A repair the evaluation records for the builder sends the run to the build, although every
/// scenario passed and the evaluation's own files are missing, and the build's work order carries
/// the repair's defect and evidence.
pub(crate) fn builder_repair_reaches_the_build_work_order() {
    let mut evaluation: Value =
        serde_json::from_str(&evaluation("passed", "0123456789abcdef")).unwrap();
    let defect = "the listener ignores its port setting";
    let principle = "P7: Tests control every input";
    let evidence = "runs/flow/listener.log";
    evaluation["repairs"] = json!([{ "defect": defect, "principle": principle, "role": "Rowan", "evidence": evidence }]);
    let orders = evaluation_orders("evaluation-builder-repair", &[evaluation.to_string()]);
    let build = &orders[1];
    assert_eq!(build["step"], "build-the-fake", "{build}");
    assert_eq!(build["attempt"], 1, "{build}");
    let repair =
        format!("repair-open: Rowan: {defect} (breaks: {principle}; evidence: {evidence})");
    assert!(
        build["repairs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|task| task["actual"].as_str().unwrap().contains(&repair)),
        "{repair:?} is not in the repairs of:\n{build}"
    );
}

/// Copies the shipped agent definitions into the scratch working tree, so the runner reads each
/// step's agent, and whether it may run commands, as production does.
fn copy_agents(work: &Path) {
    let agents = "factory/com.github.copilot/agents";
    fs::create_dir_all(work.join(agents)).unwrap();
    for entry in fs::read_dir(repo().join(agents)).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), work.join(agents).join(entry.file_name())).unwrap();
    }
}

/// Runs the production build-protocol-crates step, with its prompt, inputs and check, the check
/// pinned to `contract` or else at the production contract, as `agent` under the shipped agent
/// definitions, in a one-step flow with three attempts, in a tree that ignores `target` as the
/// repository does. The target base names the base commit on its first line and goes on with
/// notes, and `answers` gives the stand-in's answers for that commit. Returns the step's contract
/// and what the runner printed.
fn run_crates(
    scratch: &Scratch,
    run: &str,
    agent: &str,
    contract: Option<&str>,
    answers: impl FnOnce(&str) -> Value,
) -> (String, String) {
    let work = scratch.work.clone();
    copy_inputs(&work);
    copy_agents(&work);
    let step = "build-protocol-crates";
    let prompts = work.join("factory/prompts");
    fs::create_dir_all(prompts.join("flow")).unwrap();
    fs::copy(
        prompts.join(format!("service-build/{step}.md")),
        prompts.join(format!("flow/{step}.md")),
    )
    .unwrap();
    let production = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let validation = production
        .lines()
        .find(|line| line.contains(&format!("--step, {step},")))
        .unwrap()
        .trim();
    // The flow has no official integration, so its check gets none, as a production run outside
    // the `both` outcome gets it empty, which the check reads as absent.
    let pair = ", --input, integrate-before-double, \"{input:integrate-before-double}\"";
    assert!(validation.contains(pair), "{validation}");
    let validation = validation.replace(pair, "");
    let shipped = production_contract(&validation);
    let contract = contract.unwrap_or(&shipped).to_owned();
    let validation = validation.replace(
        &format!(", --contract, \"{shipped}\","),
        &format!(", --contract, \"{contract}\","),
    );
    let inputs = production_inputs(&work, step);
    fs::write(
        work.join("flow.yaml"),
        format!(
            "name: flow
inputs: {inputs}
required_checks: [scenarios]
start: {step}
steps:
  - id: {step}
    kind: agent
    agent: {agent}
    inputs: {inputs}
    output_schema: result.schema.json
    {validation}
    checks: [scenarios]
    transitions: {{ success: complete, failure: {step} }}
    limits: {{ attempts: 3, minutes: 5, spending: 5 }}
    after_interruption: {{ mode: rerun }}
"
        ),
    )
    .unwrap();
    // The repository ignores `target`, where the runner puts the agent's draft.
    fs::write(work.join(".gitignore"), "/target/\n").unwrap();
    let base = commit_all(&work, "Base");

    let fixtures = repo().join("factory/fixtures/prompts/service-build/returned");
    let target = scratch.root.join("target-base.md");
    fs::write(
        &target,
        format!("{base}\n\n# Target base\n\nStart from the commit above.\n"),
    )
    .unwrap();
    let given = [
        ("discover-behavior", fixtures.join("discover-behavior.json")),
        ("select-scope", fixtures.join("select-scope.json")),
        ("target-base", target),
    ];
    let binary = prompts_binary();
    scratch.use_checks(binary.parent().unwrap());
    scratch.answers(&json!({ step: answers(&base) }));
    let mut args = ["--workflow", "flow.yaml", "--budget", "20"]
        .map(String::from)
        .to_vec();
    for (name, file) in &given {
        args.extend(["--input".to_owned(), format!("{name}={}", file.display())]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = scratch.launch(run, &args);
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    (contract, shown)
}

/// A `target-base` input that names the commit on its first line and goes on with notes for the
/// agents reaches the shipped check through the production crate step's command. The correct
/// all-HTTP result passes on the first attempt instead of failing `target-base-unresolved` until
/// the attempts run out.
pub(crate) fn target_base_notes_do_not_repeat_the_crate_step() {
    let scratch = Scratch::new("shipped-target-base");
    run_crates(&scratch, "shipped-target-base", "Rowan", None, |base| {
        let output = json!({ "base": base, "commit": base, "protocols": [] }).to_string();
        let answer = json!({ "output": output, "spent": 1 });
        json!([answer, answer, answer])
    });

    let status = scratch.status("shipped-target-base");
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(scratch.dispatched_steps(), ["build-protocol-crates"]);
}

/// The production crate agent, whose definition grants `shell`, gets the crate prompt's draft
/// check section from contract 20, with the step's check rendered for a draft, and runs it. Its
/// first draft lists a protocol no discovered operation uses, which the check fails
/// as `protocol-crate-unneeded` before any check that runs cargo; the corrected draft passes,
/// and the step passes on its first attempt. The section's last line says the draft leaves out the checks that run cargo.
pub(crate) fn crate_agent_runs_its_draft_check() {
    let scratch = Scratch::new("shipped-crates-draft");
    let work = scratch.work.clone();
    let (contract, shown) = run_crates(&scratch, "shipped-crates-draft", "Rowan", None, |base| {
        let unneeded = json!({
            "protocol": "amqp",
            "origin": "existing",
            "contract": "unknown",
            "dependencies": []
        });
        let first = json!({ "base": base, "commit": base, "protocols": [unneeded] }).to_string();
        let fixed = json!({ "base": base, "commit": base, "protocols": [] }).to_string();
        json!([{ "check": { "first": first, "fixed": fixed, "dir": work }, "spent": 1 }])
    });

    assert_eq!(
        scratch.dispatched_steps(),
        ["build-protocol-crates"],
        "{shown}"
    );
    let prompt = scratch.dispatches()[0]["prompt"]
        .as_str()
        .unwrap()
        .to_owned();
    let prompt = fs::read_to_string(prompt).unwrap();
    assert!(prompt.contains(DRAFT_HEADING), "{prompt}");
    let draft = prompt
        .lines()
        .find_map(|line| line.strip_prefix("1. Write your draft of the output to `"))
        .and_then(|rest| rest.strip_suffix("`."))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        Path::new(draft).ends_with("target/factory-draft/build-protocol-crates.json"),
        "{prompt}"
    );
    let command = prompt
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(" --draft"))
        .unwrap_or_else(|| panic!("{prompt}"));
    let program = Path::new(command.split(' ').next().unwrap());
    assert_eq!(program.file_stem().unwrap(), "prompts", "{command}");
    assert!(program.is_absolute(), "{command}");
    for wanted in [
        " --step build-protocol-crates ".to_owned(),
        format!(" --output {draft} "),
        format!(" --contract {contract} "),
    ] {
        assert!(command.contains(&wanted), "{wanted:?} is not in {command}");
    }
    assert!(
        !prompt.contains("{check}") && !prompt.contains("{draft}"),
        "{prompt}"
    );
    assert!(
        prompt.contains("leaves out the checks that run cargo on the commit"),
        "{prompt}"
    );

    let first = fs::read_to_string(scratch.root.join("script.json.first")).unwrap();
    assert!(
        first.contains("build-protocol-crates: protocol-crate-unneeded: amqp: "),
        "{first}"
    );
    let status = scratch.status("shipped-crates-draft");
    assert_eq!(status["status"], "complete", "{status}");
    let results = status["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{status}");
    assert_eq!(results[0]["passed"], true, "{status}");
}

/// A crate agent whose definition grants no `shell`, and a crate run pinned to a contract before
/// 20, get none of the crate prompt's draft check section.
pub(crate) fn crate_agent_without_a_shell_or_before_contract_20_gets_no_draft_check() {
    for (run, agent, contract) in [
        ("shipped-crates-no-shell", "Sage", None),
        ("shipped-crates-older", "Rowan", Some("19")),
    ] {
        let scratch = Scratch::new(run);
        let exit = json!({ "exit": 1 });
        run_crates(&scratch, run, agent, contract, |_| {
            json!([exit, exit, exit])
        });
        let dispatches = scratch.dispatches();
        let prompt = fs::read_to_string(dispatches[0]["prompt"].as_str().unwrap()).unwrap();
        has_no_draft_check(&prompt);
        assert!(prompt.contains("\n## Output\n"), "{prompt}");
        assert!(!scratch.work.join("target/factory-draft").exists());
    }
}
/// The scenarios step's production validation and prompt in a one-step flow whose step runs as
/// `agent` with `attempts` attempts.
fn scenarios_workflow(work: &Path, agent: &str, attempts: u32) -> String {
    let production = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let mut validation = production
        .lines()
        .find(|line| line.contains("--step, write-and-validate-scenarios,"))
        .unwrap()
        .trim()
        .to_owned();
    let step = production
        .split("  - id: write-and-validate-scenarios\n")
        .nth(1)
        .unwrap();
    let step = step.split("\n  - id: ").next().unwrap();
    let optional = step
        .lines()
        .find_map(|line| line.trim().strip_prefix("optional_inputs:"))
        .unwrap_or_default()
        .trim()
        .trim_matches(['[', ']']);
    // The flow has no step that an optional input names, so its check gets none of them, as a
    // production run that didn't take that step gets each one empty, which the check reads as
    // absent.
    for name in optional.split(", ").filter(|name| !name.is_empty()) {
        let pair = format!(", --input, {name}, \"{{input:{name}}}\"");
        assert!(validation.contains(&pair), "{validation}");
        validation = validation.replace(&pair, "");
    }
    // The flow has no build step to route a comparison defect back, so its check gets no build
    // result, as a production run whose build didn't route back gets it empty.
    let routed = ", --input, build-the-fake, \"{input:build-the-fake}\"";
    assert!(validation.contains(routed), "{validation}");
    validation = validation.replace(routed, "");
    let inputs = production_inputs(work, "write-and-validate-scenarios");
    format!(
        "name: flow
inputs: {inputs}
required_checks: [scenarios]
start: write-and-validate-scenarios
steps:
  - id: write-and-validate-scenarios
    kind: agent
    agent: {agent}
    inputs: {inputs}
    reads_own_output: true
    output_schema: result.schema.json
    {validation}
    checks: [scenarios]
    transitions: {{ success: complete, failure: write-and-validate-scenarios }}
    limits: {{ attempts: {attempts}, minutes: 5, spending: 5 }}
    after_interruption: {{ mode: rerun }}
"
    )
}

/// The scenarios output the shipped check passes, and the same output with a requirement
/// paraphrased, which the check reports as `requirement-narrowed`.
fn scenarios_outputs() -> (String, String) {
    let fixtures = repo().join("factory/fixtures/prompts/service-build");
    let fixed =
        fs::read_to_string(fixtures.join("returned/write-and-validate-scenarios.json")).unwrap();
    let paraphrase = "the poller reaches a terminal state";
    assert!(fixed.contains(paraphrase));
    let narrowed = fixed.replace(paraphrase, "the delete completes");
    (fixed, narrowed)
}

/// Runs the scenarios step of `scenarios_workflow` as `agent` under the shipped check, with the
/// production prompt and the shipped agent definitions, and the stand-in's `answers` for it.
fn run_scenarios(scratch: &Scratch, run: &str, agent: &str, attempts: u32, answers: &Value) {
    let work = scratch.work.clone();
    copy_inputs(&work);
    copy_agents(&work);

    let prompts = work.join("factory/prompts");
    fs::create_dir_all(prompts.join("flow")).unwrap();
    fs::copy(
        prompts.join("service-build/write-and-validate-scenarios.md"),
        prompts.join("flow/write-and-validate-scenarios.md"),
    )
    .unwrap();
    fs::write(
        work.join("flow.yaml"),
        scenarios_workflow(&work, agent, attempts),
    )
    .unwrap();

    let fixtures = repo().join("factory/fixtures/prompts/service-build");
    let kept = |from: &str, to: &str| {
        let file = scratch.root.join(to);
        fs::copy(fixtures.join(from), &file).unwrap();
        file
    };
    let binary = prompts_binary();
    scratch.use_checks(binary.parent().unwrap());
    scratch.answers(&json!({ "write-and-validate-scenarios": answers }));
    let given = [
        (
            "references",
            kept("inputs/references.json", "references.json"),
        ),
        (
            "discover-behavior",
            kept("returned/discover-behavior.json", "discovery.json"),
        ),
        (
            "select-scope",
            kept("returned/select-scope.json", "scope.json"),
        ),
    ];
    let mut args = ["--workflow", "flow.yaml", "--budget", "20"]
        .map(String::from)
        .to_vec();
    for (name, file) in &given {
        args.extend(["--input".to_owned(), format!("{name}={}", file.display())]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = scratch.launch(run, &args);
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{shown}");
}

/// An agent that can run commands, whose first scenarios draft paraphrases a requirement, so the
/// shipped check reports `requirement-narrowed`, runs the check command its prompt gives,
/// corrects the draft, and replies. The step passes on its only attempt.
pub(crate) fn agent_runs_the_step_check_on_its_draft() {
    let scratch = Scratch::new("shipped-draft");
    let (fixed, narrowed) = scenarios_outputs();
    let dir = scratch.work.clone();
    let answers = json!([{
        "check": { "first": narrowed, "fixed": fixed, "dir": dir },
        "spent": 1
    }]);
    run_scenarios(&scratch, "shipped-draft", "Marin", 1, &answers);

    assert_eq!(scratch.dispatched_steps(), ["write-and-validate-scenarios"]);
    let first = fs::read_to_string(scratch.root.join("script.json.first")).unwrap();
    assert!(
        first.contains("write-and-validate-scenarios: requirement-narrowed: rg-delete: poller"),
        "{first}"
    );
    let status = scratch.status("shipped-draft");
    assert_eq!(status["status"], "complete", "{status}");
    let results = status["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{status}");
    assert_eq!(results[0]["passed"], true, "{status}");
}

/// The command a step prompt gives its agent to commit, the one every factory step commits with.
const COMMITS: &str = "git -c core.hooksPath= commit";

/// Each shipped agent step whose prompt tells its agent to commit dispatches an agent whose
/// definition grants `shell`, since an agent without it can't run Git and returns no commit.
pub(crate) fn steps_that_commit_go_to_an_agent_with_a_shell() {
    let mut committing = Vec::new();
    let mut unable = Vec::new();
    for entry in fs::read_dir(repo().join("factory/workflows")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "yaml") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let workflow = &YamlLoader::load_from_str(&text).unwrap()[0];
        let name = workflow["name"].as_str().unwrap();
        for step in workflow["steps"].as_vec().unwrap() {
            let (Some(id), Some(agent)) = (step["id"].as_str(), step["agent"].as_str()) else {
                continue;
            };
            let prompt = repo().join(format!("factory/prompts/{name}/{id}.md"));
            if !fs::read_to_string(prompt).unwrap().contains(COMMITS) {
                continue;
            }
            committing.push(format!("{name}/{id}"));
            let file = agent.to_lowercase();
            let definition =
                repo().join(format!("factory/com.github.copilot/agents/{file}.agent.md"));
            if !agent::read(agent, &fs::read_to_string(definition).unwrap()).runs_commands() {
                unable.push(format!("{name}/{id} dispatches {agent}"));
            }
        }
    }
    assert!(!committing.is_empty(), "no shipped step prompt commits");
    assert!(
        unable.is_empty(),
        "these steps tell an agent without `shell` to commit: {unable:?}"
    );
}

/// The heading of the production prompts' draft check section.
const DRAFT_HEADING: &str = "## Check your draft before you reply\n";

/// An agent whose definition grants `shell` gets the production prompt's draft check section:
/// its heading, the draft's path in the worktree's `target/factory-draft` folder, and the step's
/// check as a command line that starts the shipped check on that draft with `--draft`.
pub(crate) fn agent_with_a_shell_gets_the_draft_check() {
    let scratch = Scratch::new("shipped-shell");
    let (fixed, _) = scenarios_outputs();
    let answers = json!([{ "output": fixed, "spent": 1 }]);
    run_scenarios(&scratch, "shipped-shell", "Marin", 1, &answers);

    let prompt = fs::read_to_string(scratch.dispatches()[0]["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.contains(DRAFT_HEADING), "{prompt}");
    let draft = prompt
        .lines()
        .find_map(|line| line.strip_prefix("1. Write your draft of the output to `"))
        .and_then(|rest| rest.strip_suffix("`."))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        Path::new(draft).ends_with("target/factory-draft/write-and-validate-scenarios.json"),
        "{prompt}"
    );
    let command = prompt
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(" --draft"))
        .unwrap_or_else(|| panic!("{prompt}"));
    let program = Path::new(command.split(' ').next().unwrap());
    assert_eq!(program.file_stem().unwrap(), "prompts", "{command}");
    assert!(program.is_absolute(), "{command}");
    assert!(
        command.contains(" --step write-and-validate-scenarios "),
        "{command}"
    );
    assert!(
        command.contains(&format!(" --output {draft} ")),
        "{command}"
    );
    assert!(
        !prompt.contains("{check}") && !prompt.contains("{draft}"),
        "{prompt}"
    );
}

/// Asserts that `prompt` has no part of the draft check section: no heading, command, draft
/// path, or instruction to run it.
fn has_no_draft_check(prompt: &str) {
    for text in [
        DRAFT_HEADING.trim_end(),
        "Run it yourself",
        "draft check",
        "--draft",
        "factory-draft",
        "{check}",
        "{draft}",
    ] {
        assert!(!prompt.contains(text), "`{text}` in:\n{prompt}");
    }
}

/// An agent whose definition grants no `shell` gets none of the production prompt's draft check
/// section, since it can't run the command, and the runner makes no draft folder for it.
pub(crate) fn agent_without_a_shell_gets_no_draft_check() {
    let scratch = Scratch::new("shipped-no-shell");
    let (fixed, _) = scenarios_outputs();
    let answers = json!([{ "output": fixed, "spent": 1 }]);
    run_scenarios(&scratch, "shipped-no-shell", "Sage", 1, &answers);

    let prompt = fs::read_to_string(scratch.dispatches()[0]["prompt"].as_str().unwrap()).unwrap();
    has_no_draft_check(&prompt);
    assert!(prompt.contains("\n## Output\n"), "{prompt}");
    assert!(!scratch.work.join("target/factory-draft").exists());
    let status = scratch.status("shipped-no-shell");
    assert_eq!(status["status"], "complete", "{status}");
}

/// The contract the production build-the-fake step's check passes in `flow`.
fn production_contract(flow: &str) -> String {
    let (_, rest) = flow.split_once(", --contract, \"").unwrap();
    rest.split_once('"').unwrap().0.to_owned()
}

fn build_prompt(
    scratch: &Scratch,
    run: &str,
    agent: &str,
    contract: Option<&str>,
) -> (String, String) {
    let (order, contract) = dispatch_build_prompt(scratch, run, agent, contract);
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    (prompt, contract)
}

/// Dispatches the shipped build prompt and validation. A pinned run starts under its saved
/// contract and resumes after the source workflow moves to the current one.
fn dispatch_build_prompt(
    scratch: &Scratch,
    run: &str,
    agent: &str,
    pinned: Option<&str>,
) -> (Value, String) {
    let work = scratch.work.clone();
    copy_inputs(&work);
    copy_agents(&work);

    production_prompt(&work);
    let shipped = fs::read_to_string(work.join("factory/workflows/service-build.yaml")).unwrap();
    let (_, build) = shipped.split_once("\n  - id: build-the-fake\n").unwrap();
    let limits = build
        .split("\n  - id: ")
        .next()
        .unwrap()
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("limits:"))
        .unwrap();
    let flow = workflow(&work, limits).replace("agent: Rowan", &format!("agent: {agent}"));
    let production = production_contract(&flow);
    let contract = pinned.unwrap_or(&production).to_owned();
    let saved = flow.replace(
        &format!(", --contract, \"{production}\","),
        &format!(", --contract, \"{contract}\","),
    );
    let source = work.join("flow.yaml");
    fs::write(&source, saved).unwrap();
    let base = commit_all(&work, "Base");

    let binary = prompts_binary();
    scratch.use_checks(binary.parent().unwrap());
    scratch.answers(&json!({ "build": [{ "exit": 1, "say": { "started": false } }] }));
    let file = |name: &str, value: &Value| {
        let path = scratch.root.join(name);
        fs::write(&path, value.to_string()).unwrap();
        path
    };
    let scenarios = file("scenarios.json", &json!({ "scenarios": [] }));
    let crates = json!({ "base": base, "commit": base, "crates": [] });
    let crates = file("crates.json", &crates);
    let registration = json!({ "service": "graph", "base": base, "commit": base });
    let registration = file("registration.json", &registration);
    let discovery = file("discovery.json", &json!({ "read": [READ] }));
    let scope = file("scope.json", &json!({ "service": "graph" }));
    let target = scratch.root.join("target-base.txt");
    fs::write(&target, format!("{base}\n")).unwrap();
    let given = [
        ("write-and-validate-scenarios", scenarios),
        ("build-protocol-crates", crates),
        ("register-service", registration),
        ("discover-behavior", discovery),
        ("select-scope", scope),
        ("target-base", target),
    ];
    let mut args = ["--workflow", "flow.yaml", "--budget", "60"]
        .map(String::from)
        .to_vec();
    for (name, file) in &given {
        args.extend(["--input".to_owned(), format!("{name}={}", file.display())]);
    }
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = if pinned.is_some() {
        args.extend(["--stop-before", "build"]);
        let paused = scratch.launch(run, &args);
        assert_eq!(paused.status.code(), Some(4), "{}", text(&paused.stderr));
        assert_eq!(scratch.dispatches(), [] as [Value; 0]);
        fs::write(source, flow).unwrap();
        scratch.resume(run)
    } else {
        scratch.launch(run, &args)
    };
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    let mut orders = scratch.dispatches();
    assert_eq!(orders.len(), 1, "{shown}");
    let order = orders.pop().unwrap();
    assert_eq!(order["step"], "build", "{order}");
    (order, contract)
}

fn prompt_sentences(prompt: &str) -> impl Iterator<Item = &str> {
    prompt.lines().flat_map(|line| line.split(". "))
}

fn mentions_package_check_owner(prompt: &str, owner: &str) -> bool {
    prompt_sentences(prompt).any(|sentence| {
        sentence.contains("package")
            && sentence.contains("check")
            && [
                "own",
                " run ",
                " runs ",
                "responsib",
                "decid",
                "determin",
                "belongs",
            ]
            .into_iter()
            .any(|assignment| sentence.contains(assignment))
            && sentence
                .split(|ch: char| !ch.is_ascii_alphabetic())
                .any(|word| word == owner)
    })
}

/// Contract 11 keeps the agent's package check on resume. Canceling while waiting for a slot
/// supplies no package result; a check that completes can pass or fail.
pub(crate) fn build_package_check_uses_the_saved_agent_contract() {
    let run = "shipped-build-package-agent";
    let scratch = Scratch::new(run);
    let (prompt, _) = build_prompt(&scratch, run, "Rowan", Some("11"));
    assert!(
        prompt
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Saved contract:"))
            .map(|contract| contract.trim().trim_matches(['`', '.']))
            .eq(["11"]),
        "The resumed build prompt must display saved contract 11:\n{prompt}"
    );
    assert!(!prompt.contains(DRAFT_HEADING), "{prompt}");
    let prompt = prompt.to_ascii_lowercase();
    assert!(!mentions_package_check_owner(&prompt, "runner"), "{prompt}");
    assert!(
        prompt.split("\n\n").any(|section| {
            ["cancel", "before", "slot"]
                .into_iter()
                .all(|word| section.contains(word))
                && (section.contains("queue") || section.contains("wait"))
        }),
        "The agent needs instructions for canceling before it gets a slot:\n{prompt}"
    );
    assert!(
        prompt_sentences(&prompt).any(|sentence| {
            (sentence.contains("complet") || sentence.contains("finish"))
                && sentence.contains("pass")
                && sentence.contains("fail")
        }),
        "The agent needs instructions for reporting a completed pass or fail:\n{prompt}"
    );
    assert!(
        prompt_sentences(&prompt).any(|sentence| {
            (sentence.contains("queue") || sentence.contains("wait") || sentence.contains("cancel"))
                && sentence.contains("package")
                && sentence.contains("fail")
                && ["don't", "do not", "never", "not a", "cannot", "must not"]
                    .into_iter()
                    .any(|negation| sentence.contains(negation))
        }),
        "The agent must not report a canceled queue wait as package-failed:\n{prompt}"
    );
    assert!(
        prompt.split("\n\n").any(|section| {
            ["cancel", "before", "slot"]
                .into_iter()
                .all(|word| section.contains(word))
                && prompt_sentences(section).any(|sentence| {
                    let Some((before, after)) = sentence.split_once("submit") else {
                        return false;
                    };
                    ["don't ", "do not ", "never "]
                        .into_iter()
                        .any(|negation| before.trim_start().starts_with(negation))
                        && !before.contains(" but ")
                        && after.contains("completed build result")
                })
        }),
        "The agent must not submit a completed build result for a canceled queue wait:\n{prompt}"
    );
    assert!(
        mentions_package_check_owner(&prompt, "agent")
            || mentions_package_check_owner(&prompt, "you"),
        "The prompt must identify the agent as responsible for the package check:\n{prompt}"
    );
}

/// The shipped contract gives the package verdict to the runner without changing its command
/// or the time and spending limits sent to the agent.
pub(crate) fn build_package_check_uses_the_current_runner_contract() {
    let run = "shipped-build-package-runner";
    let scratch = Scratch::new(run);
    let (order, contract) = dispatch_build_prompt(&scratch, run, "Rowan", None);
    assert_eq!(order["minutes"], 240, "{order}");
    assert_eq!(order["reserved"], 60, "{order}");
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    let draft = prompt
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(" --draft"))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        draft.contains(" --workflow factory/workflows/service-build.yaml --step build-the-fake ")
            && draft.contains(&format!(" --contract {contract} ")),
        "{draft}"
    );
    let prompt = prompt.to_ascii_lowercase();
    assert!(
        prompt.contains("cargo test --workspace --locked"),
        "{prompt}"
    );
    assert!(
        prompt_sentences(&prompt).any(|sentence| {
            (sentence.contains("don't") || sentence.contains("do not"))
                && sentence.contains("package")
                && sentence.contains("run")
                && sentence.contains("test")
        }),
        "The agent must not run its own package check:\n{prompt}"
    );
    assert!(
        mentions_package_check_owner(&prompt, "runner"),
        "The prompt must identify the runner as responsible for the package check:\n{prompt}"
    );
}

/// The production build agent, whose definition grants `shell`, gets the build prompt's draft
/// check section from contract 20: the draft's path in the worktree's `target/factory-draft`
/// folder, and the build step's check on that draft with `--draft`.
pub(crate) fn build_agent_gets_the_draft_check() {
    let scratch = Scratch::new("shipped-build-shell");
    let (prompt, contract) = build_prompt(&scratch, "shipped-build-shell", "Rowan", None);
    assert!(prompt.contains(DRAFT_HEADING), "{prompt}");
    let draft = prompt
        .lines()
        .find_map(|line| line.strip_prefix("1. Write your draft of the output to `"))
        .and_then(|rest| rest.strip_suffix("`."))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        Path::new(draft).ends_with("target/factory-draft/build.json"),
        "{prompt}"
    );
    let command = prompt
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(" --draft"))
        .unwrap_or_else(|| panic!("{prompt}"));
    let program = Path::new(command.split(' ').next().unwrap());
    assert_eq!(program.file_stem().unwrap(), "prompts", "{command}");
    assert!(program.is_absolute(), "{command}");
    for wanted in [
        " --step build-the-fake ".to_owned(),
        format!(" --output {draft} "),
        format!(" --contract {contract} "),
    ] {
        assert!(command.contains(&wanted), "{wanted:?} is not in {command}");
    }
    assert!(
        !prompt.contains("{check}") && !prompt.contains("{draft}"),
        "{prompt}"
    );
    leaves_out_the_package_build(&prompt, true);
    for contract in ["20", "26"] {
        let run = format!("shipped-build-pinned-{contract}");
        let pinned = Scratch::new(&run);
        let (prompt, _) = build_prompt(&pinned, &run, "Rowan", Some(contract));
        assert!(prompt.contains(DRAFT_HEADING), "{prompt}");
        leaves_out_the_package_build(&prompt, false);
    }
}

/// Asserts that the build prompt's draft check says the draft leaves out the package build, from
/// contract 27, or only the coverage check, before it, and not the other.
fn leaves_out_the_package_build(prompt: &str, package: bool) {
    let with = "leaves out `cargo xtask coverage --check` and the package build, which need the build image";
    let without = "leaves out `cargo xtask coverage --check`, which needs the build image";
    assert_eq!(prompt.contains(with), package, "{prompt}");
    assert_eq!(prompt.contains(without), !package, "{prompt}");
}

/// What step 2 of the build prompt says before the services page, from contract 25.
const OWNED_FILES: &str = "\
    Change only the service's registered `paths`, its registered `provider_crate` if it meets \
    the rule in the [service-build workflow \
    guide](../../../docs/factory/workflows/service-build.md), the shared files in the \
    `shared` list in `docs/services/services.yaml`, the crate table in \
    `docs/architecture.md`, the service's own entry and record in the portal's service \
    catalog, and, for step 7, the service's own `spec` pin in `docs/services/services.yaml` \
    and its own entry in `docs/services/specs.json`. The check reports `path-not-owned` for \
    changes outside those paths, and `pin-not-owned` for a change to another service's entry \
    or to anything else in those two files.";

/// What step 2 then says from contract 25 to 53.
const COVERAGE_TABLE_ONLY: &str = "\
    On the services page, `docs/services.md`, change only the generated table between the \
    `<!-- coverage:start -->` and `<!-- coverage:end -->` lines, or the check reports \
    `table-not-owned`. If the build needs such a change, stop and describe it in your \
    output's `documentation` instead of making it.";

/// What step 2 then says from contract 54.
const COVERAGE_TABLE_AND_OWN_ENTRY: &str = "\
    On the services page, `docs/services.md`, make only two changes: update the generated \
    table between the `<!-- coverage:start -->` and `<!-- coverage:end -->` lines, and remove \
    the service's own entry under Not Emulated as step 8 says. The check reports \
    `table-not-owned` for any other change to that page. If the build needs any other \
    change, stop and describe it in your output's `documentation` instead of making it.";

/// What step 8 adds from contract 54.
const REMOVE_OWN_ENTRY: &str = "\
    Remove the service from the table under Not Emulated in `docs/services.md`, if the table \
    lists it under its name in the registry, in any case and with or without a leading \
    `Azure` or `Microsoft`, and remove its row if no other service is left in it. Leave the \
    other entries as they are. If the table lists the service under another name, leave that \
    entry too, and name it in your output's `documentation`.";

/// The build prompt tells a build to remove its own service from the services that aren't
/// emulated, and a build run pinned to contract 25 or 53 keeps its earlier instruction, because
/// its check refuses that removal.
pub(crate) fn build_removes_its_not_emulated_entry_from_contract_54() {
    for (run, contract, page, removal) in [
        (
            "shipped-build-removes-entry",
            None,
            COVERAGE_TABLE_AND_OWN_ENTRY,
            Some(REMOVE_OWN_ENTRY),
        ),
        (
            "shipped-build-keeps-entry",
            Some("53"),
            COVERAGE_TABLE_ONLY,
            None,
        ),
        (
            "shipped-build-keeps-entry-25",
            Some("25"),
            COVERAGE_TABLE_ONLY,
            None,
        ),
    ] {
        let scratch = Scratch::new(run);
        let (prompt, _) = build_prompt(&scratch, run, "Rowan", contract);
        let lines = |of: fn(&str) -> bool| -> Vec<&str> {
            prompt
                .lines()
                .map(str::trim)
                .filter(|line| of(line))
                .collect()
        };
        assert_eq!(
            lines(|line| line.starts_with("2. Change only") || line.contains("table-not-owned")),
            [format!("2. {OWNED_FILES} {page}")],
            "{run}"
        );
        assert_eq!(
            lines(|line| line.contains("table under Not Emulated")),
            Vec::from_iter(removal),
            "{run}"
        );
    }
}

/// A build agent whose definition grants no `shell`, and a build run pinned to a contract before
/// 20, get none of the build prompt's draft check section.
pub(crate) fn build_without_a_shell_or_before_contract_20_gets_no_draft_check() {
    let scratch = Scratch::new("shipped-build-no-shell");
    let (prompt, _) = build_prompt(&scratch, "shipped-build-no-shell", "Sage", None);
    has_no_draft_check(&prompt);
    assert!(prompt.contains("\n## Output\n"), "{prompt}");
    assert!(!scratch.work.join("target/factory-draft").exists());

    let older = Scratch::new("shipped-build-older");
    let (prompt, _) = build_prompt(&older, "shipped-build-older", "Rowan", Some("19"));
    has_no_draft_check(&prompt);
    assert!(prompt.contains("\n## Output\n"), "{prompt}");
}

/// The check the runner runs after the reply still decides the step of an agent that gets no
/// draft check: a reply that paraphrases a requirement fails it with `requirement-narrowed`, and
/// the corrected reply on the next attempt passes.
pub(crate) fn reply_without_a_draft_check_still_fails_the_step_check() {
    let scratch = Scratch::new("shipped-no-shell-fails");
    let (fixed, narrowed) = scenarios_outputs();
    let answers = json!([
        { "output": narrowed, "spent": 1 },
        { "output": fixed, "spent": 1 },
    ]);
    run_scenarios(&scratch, "shipped-no-shell-fails", "Sage", 2, &answers);

    let dispatches = scratch.dispatches();
    assert_eq!(dispatches.len(), 2);
    has_no_draft_check(&fs::read_to_string(dispatches[0]["prompt"].as_str().unwrap()).unwrap());
    let actual = dispatches[1]["repairs"][0]["actual"].as_str().unwrap();
    assert!(
        actual.contains("write-and-validate-scenarios: requirement-narrowed: rg-delete: poller"),
        "{actual}"
    );
    let status = scratch.status("shipped-no-shell-fails");
    let results = status["results"].as_array().unwrap();
    assert_eq!(
        results
            .iter()
            .map(|result| &result["passed"])
            .collect::<Vec<_>>(),
        [&json!(false), &json!(true)],
        "{status}"
    );
    assert_eq!(status["status"], "complete", "{status}");
}
