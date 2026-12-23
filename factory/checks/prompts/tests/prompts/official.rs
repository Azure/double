//! The official-integration workflow's step checks, through the shipped `prompts` binary, on the
//! Azure App Configuration emulator 1.2.0 serving the key-value API to azure-appconfiguration
//! 1.7.1.
use crate::{
    late::{BEFORE, DURING, STARTED, retain},
    stand_in,
    support::{
        CLIENT_ERROR, CLIENT_REPAIR, CLIENT_RUN, Checked, REPORT_PATH, ROUTING, SUITE_CHECKED,
        Tree, UNSERVED, checked, repo,
    },
    walk::{build_runner, commit_all, git},
};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    path::Path,
    process::{Command, Stdio},
};

/// The workflow file, relative to the copy's root.
const WORKFLOW: &str = "factory/workflows/official-integration.yaml";

/// The Microsoft page that states what the emulator serves.
const LEARN: &str =
    "https://learn.microsoft.com/en-us/azure/azure-app-configuration/emulator-overview";

/// The acceptance suites the official-integration cases' controls name, with the specification
/// pack they cite, in the cases' working directory.
const SUITES: &str =
    "factory/fixtures/workflows/official-integration/workdir/tests/acceptance/app-configuration";

/// A private copy with the official-integration workflow beside the service build, and the
/// suites and pack the controls fixtures name at the paths they name.
fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    fs::copy(repo().join(WORKFLOW), tree.work().join(WORKFLOW)).unwrap();
    let suites = tree.work().join("tests/acceptance/app-configuration");
    fs::create_dir_all(&suites).unwrap();
    for entry in fs::read_dir(repo().join(SUITES)).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), suites.join(entry.file_name())).unwrap();
    }
    tree
}

/// A step's passing fixture output, a workflow input, or with `files/` a file of the workflow
/// cases.
fn fixture(name: &str) -> Value {
    let base = repo().join("factory/fixtures");
    let file = match name {
        "select-scope" => base.join("prompts/official-integration/inputs/select-scope.json"),
        "package-decisions" | "test-decisions" => {
            base.join("prompts/official-integration/inputs/decisions.json")
        }
        _ => match name.strip_prefix("files/") {
            Some(file) => base.join(format!("workflows/official-integration/files/{file}.json")),
            None => base.join(format!("prompts/official-integration/returned/{name}.json")),
        },
    };
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The inputs each step's validation passes, in the workflow's order.
fn inputs_of(step: &str) -> &'static [&'static str] {
    match step {
        "select-package" => &["select-scope", "package-decisions"],
        "expose-controls" => &["select-scope", "select-package"],
        "run-client-tests" => &["select-scope", "select-package", "expose-controls"],
        "test-client-view" => &[
            "select-scope",
            "select-package",
            "expose-controls",
            "run-client-tests",
            "test-decisions",
        ],
        "return-result" => &[
            "select-scope",
            "select-package",
            "expose-controls",
            "test-client-view",
        ],
        _ => &[],
    }
}

/// Checks `output` as `step`'s output, with `inputs` replacing the step's fixture inputs.
fn check(tree: &Tree, step: &str, output: &Value, inputs: &[(&str, &Value)]) -> Checked {
    check_at(tree, ROUTING, step, output, inputs)
}

/// Checks `output` as `step`'s output under `contract`, with `inputs` replacing the step's
/// fixture inputs.
fn check_at(
    tree: &Tree,
    contract: &str,
    step: &str,
    output: &Value,
    inputs: &[(&str, &Value)],
) -> Checked {
    let output = tree.write(step, output);
    check_file(tree, contract, step, &output, inputs)
}

/// Checks the output at `output` as `step`'s output under `contract`, with `inputs` replacing
/// the step's fixture inputs. An input given as `null` is left out.
fn check_file(
    tree: &Tree,
    contract: &str,
    step: &str,
    output: &Path,
    inputs: &[(&str, &Value)],
) -> Checked {
    let output = output.display().to_string();
    let mut args: Vec<String> = ["--workflow", WORKFLOW, "--step", step, "--output", &output]
        .into_iter()
        .map(str::to_owned)
        .collect();
    args.extend(["--contract".to_owned(), contract.to_owned()]);
    for name in inputs_of(step) {
        let value = inputs
            .iter()
            .find(|(given, _)| given == name)
            .map_or_else(|| fixture(name), |(_, value)| (*value).clone());
        if value.is_null() {
            continue;
        }
        let path = tree.write(&format!("input-{name}"), &value);
        args.extend(["--input".to_owned(), (*name).to_owned()]);
        args.push(path.display().to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// Checks `output` as the service build's call step does, with the scope it passes.
fn check_call(tree: &Tree, output: &Value, scope: &Value) -> Checked {
    check_call_at(tree, ROUTING, output, scope)
}

/// Checks `output` as the service build's call step does under `contract`, with the scope it
/// passes.
fn check_call_at(tree: &Tree, contract: &str, output: &Value, scope: &Value) -> Checked {
    let output = tree.write("official-integration", output);
    let scope = tree.write("input-select-scope", scope);
    tree.prompts(&[
        "--workflow",
        "factory/workflows/service-build.yaml",
        "--step",
        "official-integration",
        "--output",
        output.to_str().unwrap(),
        "--contract",
        contract,
        "--input",
        "select-scope",
        scope.to_str().unwrap(),
    ])
}

/// The block a decision clears, for `items` held until `input` decides them.
fn block(items: &[&str], input: &str) -> Value {
    json!({
        "cause": "An item needs a decision.",
        "items": items,
        "input": input,
        "clears": format!("A decision for each item in {input}."),
    })
}

/// The runner validates the workflow: every input resolves, every branch reads a boolean, and
/// every path ends at complete or blocked.
pub(crate) fn official_integration_workflow_is_valid() {
    let tree = tree("official-valid");
    let out = Command::new(build_runner())
        .args(["validate", "--workflow", WORKFLOW])
        .env("PATH", tree.path())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "workflow `official-integration` is valid: 5 steps\n"
    );
}

/// The runner runs the workflow to completion with the stand-in dispatch program answering
/// each agent step with its passing fixture, and the `run-client-tests` command running the
/// stand-in `acceptance`, which reports the client test fixture's scenarios. The command step
/// takes no work order. Each work order carries the step's rendered prompt,
/// which names the retained file of every input the order lists and leaves no `{input:`
/// placeholder, so a missing template or an unresolved input fails here.
pub(crate) fn runner_dispatches_each_step_with_its_prompt() {
    let tree = tree("official-run");
    let order = returned_order(&tree, false);
    assert_eq!(order["agent"], "Rowan");
    let text = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    assert!(text.contains("\nYou are Rowan. "), "{text}");
    assert!(!text.contains("You are Sage. "), "{text}");
    assert!(text.contains("\n9. Commit the integration "), "{text}");
    assert!(!text.contains("{contract:"), "{text}");
}

/// A run that keeps a contract 22 definition dispatches return-result to Sage, who has no shell,
/// so the prompt is Sage's and asks for no commit.
pub(crate) fn contract_22_asks_the_return_step_for_no_commit() {
    let tree = tree("official-run-22");
    let file = tree.work().join(WORKFLOW);
    let text = fs::read_to_string(&file).unwrap();
    let text = text.replace("--contract, \"61\"", "--contract, \"22\"");
    fs::write(&file, text).unwrap();
    tree.edit(
        WORKFLOW,
        ", --input, target-base, \"{input:target-base}\"]",
        "]",
    );
    tree.edit(
        WORKFLOW,
        "  - id: return-result\n    kind: agent\n    agent: Rowan\n",
        "  - id: return-result\n    kind: agent\n    agent: Sage\n",
    );
    let order = returned_order(&tree, true);
    assert_eq!(order["agent"], "Sage");
    let text = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    assert!(text.contains("\nYou are Sage. "), "{text}");
    assert!(text.contains("\n1. Record the service, "), "{text}");
    assert!(
        text.contains("\n3. List the integration's test files "),
        "{text}"
    );
    for absent in ["Rowan", "git -c", "Commit the integration", "{contract:"] {
        assert!(!text.contains(absent), "{absent} in {text}");
    }
}

/// Runs the workflow of `tree` to completion, checks each work order's rendered prompt, and
/// returns return-result's work order. With `agent_files`, each client scenario cites a file of
/// its own, which an older contract has test-client-view write.
fn returned_order(tree: &Tree, agent_files: bool) -> Value {
    const STEPS: [&str; 4] = [
        "select-package",
        "expose-controls",
        "test-client-view",
        "return-result",
    ];
    stand_in::install_acceptance(tree);
    let suite = tree.work().join(SUITE).with_extension("toml.stand-in.json");
    fs::create_dir_all(suite.parent().unwrap()).unwrap();
    let script = json!({ "exit": 0, "report": fixture("run-client-tests") });
    fs::write(suite, script.to_string()).unwrap();
    let mut result = fixture("return-result");
    let mut client = fixture("test-client-view");
    if agent_files {
        cite_own_files(&mut client, &mut result);
    }
    let answers: Map<String, Value> = STEPS
        .iter()
        .map(|step| match *step {
            "return-result" => ((*step).to_owned(), json!([result])),
            "test-client-view" => ((*step).to_owned(), json!([client])),
            _ => ((*step).to_owned(), json!([fixture(step)])),
        })
        .collect();
    let (out, orders) = run_official(tree, "oi-1", answers);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("run `oi-1` is complete"),
        "{}",
        out.stdout
    );
    let steps: Vec<&str> = orders.iter().map(|o| o["step"].as_str().unwrap()).collect();
    assert_eq!(steps, STEPS);
    check_rendered(&orders, agent_files);
    orders.into_iter().next_back().unwrap()
}

/// Has each client scenario, and each matrix row's implementation evidence, cite a file of its own.
fn cite_own_files(client: &mut Value, result: &mut Value) {
    let file = |case: &Value| {
        let id = case["id"].as_str().unwrap();
        json!(format!("runs/app-configuration/client-view/{id}.json"))
    };
    for scenario in client["scenarios"].as_array_mut().unwrap() {
        scenario["artifact"] = file(&scenario["case"]);
    }
    for row in result["matrix"].as_array_mut().unwrap() {
        let evidence = &mut row["evidence"];
        evidence["implementation"]["artifact"] = file(&evidence["case"]);
    }
}

/// Checks that each work order's rendered prompt names its inputs.
fn check_rendered(orders: &[Value], agent_files: bool) {
    for order in orders {
        let Some(prompt) = order["prompt"].as_str() else {
            panic!("no rendered prompt in {order}");
        };
        let text = fs::read_to_string(prompt).unwrap();
        assert!(!text.contains("{input:"), "unresolved input in {prompt}");
        let inputs = order["inputs"].as_object().unwrap();
        assert!(!inputs.is_empty(), "{order}");
        for (name, path) in inputs {
            // Before contract 57, the prompt doesn't name the run-client-tests report.
            if agent_files && name == "run-client-tests" {
                continue;
            }
            let path = path.as_str().unwrap();
            assert!(
                text.contains(path),
                "{prompt} doesn't name `{name}` at {path}"
            );
        }
    }
}

/// Runs the official integration workflow as run `run` to its end with the runner, the stand-in
/// dispatch program answering each agent step with `answers`' outputs for it in turn, and the
/// shipped prompts. Returns how the runner ended and every work order it dispatched, in order.
fn run_official(tree: &Tree, run: &str, answers: Map<String, Value>) -> (Checked, Vec<Value>) {
    let prompts = "factory/prompts/official-integration";
    fs::create_dir_all(tree.work().join(prompts)).unwrap();
    for entry in fs::read_dir(repo().join(prompts)).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            tree.work().join(prompts).join(entry.file_name()),
        )
        .unwrap();
    }
    // The stand-in commits the integration on the target base, as return-result's agent does.
    let base = commit_all(&tree.work(), "Base");
    // The stand-in records its run beside the suite, which the real command doesn't.
    fs::write(
        tree.work().join(".git/info/exclude"),
        "*.toml.args\n*.toml.report-path\n",
    )
    .unwrap();
    let mut answers = answers;
    let mut result = answers["return-result"][0].clone();
    integrate(&tree.work(), &result);
    result["base"] = json!(base);
    result["commit"] = json!(commit_all(&tree.work(), "Integrate the emulator"));
    answers.insert("return-result".to_owned(), json!([result]));
    let script = tree.write("answers", &Value::Object(answers));
    let target = tree.write_text("target-base", &format!("{base}\n"));
    let mut inputs = vec![format!("target-base={}", target.display())];
    for name in ["select-scope", "package-decisions", "test-decisions"] {
        inputs.push(format!(
            "{name}={}",
            tree.write(name, &fixture(name)).display()
        ));
    }
    let versions = tree.write("versions", &fixture("files/versions"));
    inputs.push(format!("versions={}", versions.display()));
    let mut command = Command::new(build_runner());
    command
        .args(["run", "--state"])
        .arg(tree.root.join("state"))
        .args(["--run", run, "--workflow", WORKFLOW, "--budget", "100"])
        .arg("--workdir")
        .arg(tree.work());
    for input in &inputs {
        command.args(["--input", input]);
    }
    tree.environment(&mut command);
    let out = command
        .arg("--")
        .arg(env::current_exe().unwrap())
        .arg("dispatch")
        .arg(&script)
        .env("HOME", &tree.root)
        .env("USERPROFILE", &tree.root)
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let orders = fs::read_to_string(script.with_extension("json.log"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (checked(&out), orders)
}

/// The service build's call step checks what the workflow returns: the result that passes
/// return-result's check also passes the call step's check.
pub(crate) fn call_step_takes_the_returned_result() {
    let tree = tree("official-call");
    let result = fixture("return-result");
    check(&tree, "return-result", &result, &[]).passes("return-result");
    check_call(&tree, &result, &fixture("select-scope")).passes("official-integration");
}

/// Checks `output` as `step` does under `contract`, with the target base `main`: the service
/// build's `official-integration` call step with the scope it passes, or the integration's own
/// `return-result` step with its fixture inputs.
fn check_committed(tree: &Tree, step: &str, contract: &str, output: &Value) -> Checked {
    let output = tree.write(step, output);
    let target = tree.write_text("input-target-base", "main\n");
    let (workflow, inputs): (&str, &[&str]) = if step == "return-result" {
        (WORKFLOW, inputs_of(step))
    } else {
        ("factory/workflows/service-build.yaml", &["select-scope"])
    };
    let mut args: Vec<String> = [
        "--workflow",
        workflow,
        "--step",
        step,
        "--contract",
        contract,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend(["--output".to_owned(), output.display().to_string()]);
    for name in inputs {
        let path = tree.write(&format!("input-{name}"), &fixture(name));
        args.extend(["--input".to_owned(), (*name).to_owned()]);
        args.push(path.display().to_string());
    }
    args.extend(["--input".to_owned(), "target-base".to_owned()]);
    args.push(target.display().to_string());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// Changes in `work` each file the returned `result` lists in `tests` and `documentation` and
/// each file the expose-controls fixture lists in `files`.
fn integrate(work: &Path, result: &Value) {
    let controls = fixture("expose-controls");
    for files in [
        &result["tests"],
        &result["documentation"],
        &controls["files"],
    ] {
        for file in files.as_array().unwrap() {
            let path = work.join(file.as_str().unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut text = fs::read_to_string(&path).unwrap_or_default();
            // A suite has to stay valid TOML.
            if path
                .extension()
                .is_some_and(|extension| extension == "toml")
            {
                text.push_str("\n# The emulator's integration.\n");
            } else {
                text.push_str("\nThe emulator's integration.\n");
            }
            fs::write(path, text).unwrap();
        }
    }
}

/// From contract 52 `step` takes the integration only as a commit on the target base, with the
/// worktree at it and nothing uncommitted, since the double builds on that commit. A result that
/// returns its base as `commit` with the integration left uncommitted, or a commit that leaves
/// out or deletes a file it lists, fails, and so does a `base` that isn't the target base's
/// commit. Return-result also fails a commit that leaves out a file expose-controls lists. Under
/// contract 51 these results keep their passing verdict.
fn takes_only_a_committed_integration(step: &str) {
    let tree = tree(&format!("official-committed-{step}"));
    let work = tree.work();
    let mut result = fixture("return-result");
    // The listed files exist on the base, so a commit can delete one.
    integrate(&work, &result);
    let base = commit_all(&work, "Base");
    integrate(&work, &result);
    result["base"] = json!(base);
    result["commit"] = json!(base);
    check_committed(&tree, step, "51", &result).passes(step);
    let checked = check_committed(&tree, step, "52", &result);
    checked.names(&format!("{step}: integration-uncommitted: "));
    checked.names(&format!("{step}: worktree-unchecked: "));

    let documentation = result["documentation"][0].as_str().unwrap().to_owned();
    git(&work, &["checkout", "--quiet", "-b", "integration"]);
    git(
        &work,
        &["add", "--all", "--", ".", &format!(":!{documentation}")],
    );
    git(
        &work,
        &["commit", "--quiet", "--no-verify", "--message", "Tests"],
    );
    result["commit"] = json!(git(&work, &["rev-parse", "HEAD"]));
    let checked = check_committed(&tree, step, "52", &result);
    checked.names(&format!(
        "{step}: integration-uncommitted: {} doesn't add or change {documentation:?}",
        result["commit"].as_str().unwrap()
    ));
    checked.names(&format!("{step}: worktree-unchecked: "));

    let complete = commit_all(&work, "Integrate the emulator");
    result["commit"] = json!(complete);
    check_committed(&tree, step, "52", &result).passes(step);
    for list in ["tests", "documentation"] {
        let file = result[list][0].as_str().unwrap().to_owned();
        git(&work, &["rm", "--quiet", "--", &file]);
        result["commit"] = json!(commit_all(&work, "Delete a listed file"));
        check_committed(&tree, step, "52", &result).names(&format!(
            "{step}: integration-uncommitted: {} doesn't add or change {file:?}",
            result["commit"].as_str().unwrap()
        ));
        git(&work, &["reset", "--quiet", "--hard", &complete]);
    }
    // A clean commit that leaves out a file expose-controls lists. Only return-result reads the
    // controls.
    let controls = "crates/azure-double-appconfig/src/lib.rs";
    git(&work, &["checkout", "--quiet", &base, "--", controls]);
    result["commit"] = json!(commit_all(&work, "Leave out the command group"));
    let checked = check_committed(&tree, step, "52", &result);
    if step == "return-result" {
        checked.names(&format!(
            "{step}: integration-uncommitted: {} doesn't add or change {controls:?}",
            result["commit"].as_str().unwrap()
        ));
    } else {
        checked.passes(step);
    }
    check_committed(&tree, step, "51", &result).passes(step);
    git(&work, &["reset", "--quiet", "--hard", &complete]);
    result["commit"] = json!(complete);
    result["base"] = json!("main");
    check_committed(&tree, step, "52", &result).names(&format!("{step}: base-mismatch: "));
}

/// The service build's call step takes the official integration only as a commit.
pub(crate) fn call_step_takes_only_a_committed_integration() {
    takes_only_a_committed_integration("official-integration");
}

/// The integration's last step returns it only as a commit, so a result its agent didn't commit
/// fails that step's own check, which retries the step, before the call step, which has one
/// attempt, takes it.
pub(crate) fn return_step_returns_only_a_committed_integration() {
    takes_only_a_committed_integration("return-result");
}

/// Each package and controls fixture passes its checks with its inputs: the step fixtures, and
/// the control-plane scope held for a decision and then decided.
pub(crate) fn package_fixtures_pass() {
    let tree = tree("official-package-fixtures");
    for step in ["select-package", "expose-controls"] {
        check(&tree, step, &fixture(step), &[]).passes(step);
    }
    let scope = fixture("files/select-scope-control-plane");
    let held = fixture("files/select-package-control-plane");
    let package = fixture("files/select-package-control-plane-decided");
    let leave = fixture("files/decisions-control-plane");
    let step = "select-package";
    check(&tree, step, &held, &[("select-scope", &scope)]).passes(step);
    check(
        &tree,
        step,
        &package,
        &[("select-scope", &scope), ("package-decisions", &leave)],
    )
    .passes(step);
}

/// The schema holds a gap to a block, a block to a gap, the digest to its form, and each
/// decision to its kind.
pub(crate) fn package_outputs_follow_their_schemas() {
    let tree = tree("official-package-schemas");
    let step = "select-package";
    let mut unblocked = fixture(step);
    unblocked["gap"] = json!(true);
    check(&tree, step, &unblocked, &[]).names("select-package: evidence-missing: ");
    let mut stray = fixture(step);
    stray["block"] = block(&["MIT License"], "package-decisions");
    check(&tree, step, &stray, &[]).names("select-package: schema-invalid: ");
    let mut tagged = fixture(step);
    tagged["package"]["digest"] = json!("1.2.0");
    check(&tree, step, &tagged, &[]).names("select-package: schema-invalid: /package/digest");
    let rebuilt = json!({ "decisions": [{
        "item": "GetKeyValues",
        "decision": "build-replacement",
        "reason": "The emulator lacks the operation."
    }] });
    let decided = [("package-decisions", &rebuilt)];
    check(&tree, step, &fixture(step), &decided)
        .names("select-package: input-invalid: package-decisions");
}

/// Package selection pins the scope's official implementation, accounts for every scope
/// operation, and holds the run for exactly the items no decision settles. A block names the
/// decisions input only when a decision can settle every item it lists; a package that can't run
/// offline is one no decision settles, so that block names no input.
pub(crate) fn package_selection_holds_undecided_items() {
    let tree = tree("official-package");
    let step = "select-package";
    let mut other = fixture(step);
    other["package"]["version"] = json!("1.1.0");
    check(&tree, step, &other, &[]).names("select-package: package-mismatch: package.version");
    let mut dropped = fixture(step);
    dropped["operations"].as_array_mut().unwrap().pop();
    check(&tree, step, &dropped, &[])
        .names("select-package: operation-unaccounted: DeleteKeyValue");
    let mut terms = fixture(step);
    terms["terms"]["requires_acceptance"] = json!(true);
    check(&tree, step, &terms, &[]).names("select-package: gap-unreported: ");
    terms["gap"] = json!(true);
    terms["block"] = block(&["MIT License"], "package-decisions");
    check(&tree, step, &terms, &[]).passes(step);
    let accepted = json!({ "decisions": [{
        "item": "MIT License",
        "decision": "accept-terms",
        "reason": "The license allows redistribution in tests."
    }] });
    check(&tree, step, &terms, &[("package-decisions", &accepted)])
        .names("select-package: gap-unfounded: ");
    terms["block"]["input"] = json!("test-decisions");
    check(&tree, step, &terms, &[]).names("select-package: block-input: ");
    terms["block"].as_object_mut().unwrap().remove("input");
    check(&tree, step, &terms, &[]).names("select-package: block-input: ");

    let mut offline = fixture(step);
    offline["offline"]["runs"] = json!(false);
    offline["gap"] = json!(true);
    offline["block"] = json!({
        "cause": "The emulator image pulls its configuration from the network at startup.",
        "items": ["offline"],
        "clears": "An official implementation that runs offline, or the double outcome."
    });
    check(&tree, step, &offline, &[]).passes(step);
    offline["block"]["items"] = json!(["offline", "GetKeyValues"]);
    check(&tree, step, &offline, &[]).names("select-package: block-mismatch: ");
    offline["block"]["items"] = json!(["offline"]);
    offline["block"]["input"] = json!("package-decisions");
    check(&tree, step, &offline, &[]).names("select-package: block-input: ");
    let mut mixed = offline.clone();
    mixed["terms"]["requires_acceptance"] = json!(true);
    mixed["block"]["items"] = json!(["MIT License", "offline"]);
    check(&tree, step, &mixed, &[]).names("select-package: block-input: ");
}

/// The command group calls only controls select-package documented, accounts for each one,
/// and turns telemetry off with the documented switch.
pub(crate) fn controls_come_from_the_package() {
    let tree = tree("official-controls");
    let step = "expose-controls";
    let mut invented = fixture(step);
    invented["commands"][0]["control"] = json!("GET http://localhost:8483/metrics");
    check(&tree, step, &invented, &[])
        .names("expose-controls: control-undocumented: GET http://localhost:8483/metrics");
    let mut forgotten = fixture(step);
    forgotten["omitted"].as_array_mut().unwrap().pop();
    check(&tree, step, &forgotten, &[]).names("expose-controls: control-unaccounted: ");
    let mut twice = fixture(step);
    let copy = twice["commands"][0].clone();
    twice["commands"].as_array_mut().unwrap().push(copy);
    check(&tree, step, &twice, &[]).names("expose-controls: command-duplicate: status");
    let mut moved = fixture(step);
    moved["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &moved, &[]).names("expose-controls: digest-mismatch: ");
    let mut package = fixture("select-package");
    package["telemetry"]["switch"] = json!("-e Telemetry:Enabled=false");
    check(&tree, step, &fixture(step), &[("select-package", &package)])
        .names("expose-controls: telemetry-on: ");
    let mut off = fixture(step);
    off["telemetry_off"] = json!("-e Telemetry:Enabled=false");
    check(&tree, step, &off, &[("select-package", &package)]).passes(step);
}

/// Each client test and returned-result fixture passes its checks with its inputs, and the
/// service build's call step accepts each returned result with the scope it passes.
pub(crate) fn client_fixtures_pass() {
    let tree = tree("official-client-fixtures");
    for step in ["test-client-view", "return-result"] {
        check(&tree, step, &fixture(step), &[]).passes(step);
    }
    let entra = fixture("files/decisions-entra");
    let decided = fixture("files/test-client-view-entra-decided");
    let step = "test-client-view";
    check(
        &tree,
        step,
        &fixture("files/test-client-view-entra-limited"),
        &[],
    )
    .passes(step);
    check(&tree, step, &decided, &[("test-decisions", &entra)]).passes(step);
    let entra_result = fixture("files/return-result-entra");
    check(
        &tree,
        "return-result",
        &entra_result,
        &[("test-client-view", &decided)],
    )
    .passes("return-result");

    let scope = fixture("files/select-scope-control-plane");
    let package = fixture("files/select-package-control-plane-decided");
    let view = fixture("files/test-client-view-control-plane");
    let given = [("select-scope", &scope), ("select-package", &package)];
    check(&tree, "test-client-view", &view, &given).passes("test-client-view");
    let control_result = fixture("files/return-result-control-plane");
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("test-client-view", &view),
    ];
    check(&tree, "return-result", &control_result, &given).passes("return-result");

    let call = "official-integration";
    check_call(&tree, &entra_result, &fixture("select-scope")).passes(call);
    check_call(&tree, &control_result, &scope).passes(call);
}

/// The schema holds a block to what clears it, the client test to the offline environment, the
/// result to its matrix, and each decision to its kind.
pub(crate) fn client_outputs_follow_their_schemas() {
    let tree = tree("official-client-schemas");
    let mut unclear = fixture("files/test-client-view-entra-limited");
    unclear["block"].as_object_mut().unwrap().remove("clears");
    check(&tree, "test-client-view", &unclear, &[])
        .names("test-client-view: evidence-missing: /block");
    let mut offline = fixture("test-client-view");
    offline["offline"] = json!(false);
    check(&tree, "test-client-view", &offline, &[])
        .names("test-client-view: schema-invalid: /offline");
    let mut result = fixture("return-result");
    result.as_object_mut().unwrap().remove("matrix");
    check(&tree, "return-result", &result, &[]).names("return-result: evidence-missing: ");
    let rebuilt = json!({ "decisions": [{
        "item": "appconfig-entra-read",
        "decision": "build-replacement",
        "reason": "The emulator lacks Entra ID authentication."
    }] });
    check(
        &tree,
        "test-client-view",
        &fixture("test-client-view"),
        &[("test-decisions", &rebuilt)],
    )
    .names("test-client-view: input-invalid: test-decisions");
}

/// A limitation of the client test holds the run until a decision in test-decisions settles
/// it, so its block names that input.
pub(crate) fn client_view_blocks_name_the_test_decisions() {
    let tree = tree("official-client-block");
    let step = "test-client-view";
    let mut limited = fixture("files/test-client-view-entra-limited");
    limited["block"]["input"] = json!("package-decisions");
    check(&tree, step, &limited, &[]).names("test-client-view: block-input: ");
    limited["block"].as_object_mut().unwrap().remove("input");
    check(&tree, step, &limited, &[]).names("test-client-view: block-input: ");
}
/// The client test runs every command and covers every scope operation with a pinned released
/// client, and a failure is an integration defect unless it is a cited limitation.
pub(crate) fn client_view_tells_defects_from_limitations() {
    let tree = tree("official-view");
    let step = "test-client-view";
    check(
        &tree,
        step,
        &fixture("files/test-client-view-unauthorized"),
        &[],
    )
    .names("test-client-view: scenario-failed: appconfig-set-get");
    let mut skipped = fixture(step);
    skipped["commands"].as_array_mut().unwrap().pop();
    check(&tree, step, &skipped, &[]).names("test-client-view: command-untested: ");
    let mut broken = fixture(step);
    broken["commands"][0]["outcome"] = json!("failed");
    check(&tree, step, &broken, &[]).names("test-client-view: command-failed: status");
    let mut uncovered = fixture(step);
    uncovered["scenarios"].as_array_mut().unwrap().pop();
    check(&tree, step, &uncovered, &[])
        .names("test-client-view: operation-uncovered: DeleteKeyValue");
    let mut unpinned = fixture(step);
    unpinned["scenarios"][0]["case"]["client"]["version"] = json!("1.6.0");
    check(&tree, step, &unpinned, &[]).names(
        "test-client-view: client-unpinned: appconfig-set-get: case.client must name a \
             released client the scope pins, with its package as name, one of: azure-appconfiguration \
             1.7.1",
    );
    let mut optional = fixture("files/test-client-view-entra-decided");
    optional["limitations"][0]["required"] = json!(false);
    check(&tree, step, &optional, &[])
        .names("test-client-view: limitation-mismatch: appconfig-entra-read");
    let mut uncited = fixture("files/test-client-view-entra-limited");
    uncited["limitations"][0]["sources"] = json!(["https://example.com/emulator-limits"]);
    check(&tree, step, &uncited, &[])
        .names("test-client-view: limitation-uncited: appconfig-entra-read");
    let mut hidden = fixture("files/test-client-view-entra-decided");
    hidden["limitations"][0]["sources"] = json!([LEARN]);
    check(&tree, step, &hidden, &[]).names("test-client-view: gap-unreported: ");
    let mut moved = fixture(step);
    moved["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &moved, &[]).names("test-client-view: digest-mismatch: ");
}

/// The official implementation's required set is the selected operations and the credential
/// forms released clients send for them: a scenario that covers a selected operation is
/// required, and a released-client operation outside the scope is reported without a gap.
pub(crate) fn client_view_requires_the_selected_operations() {
    let tree = tree("official-required");
    let step = "test-client-view";
    let mut dodged = fixture("files/test-client-view-entra-limited");
    let scenarios = dodged["scenarios"].as_array_mut().unwrap();
    scenarios.last_mut().unwrap()["required"] = json!(false);
    dodged["limitations"][0]["required"] = json!(false);
    dodged["gap"] = json!(false);
    dodged.as_object_mut().unwrap().remove("block");
    check(&tree, step, &dodged, &[])
        .names("test-client-view: scenario-unrequired: appconfig-entra-read");
    let outside = fixture("files/test-client-view-outside-scope");
    check(&tree, step, &outside, &[]).passes(step);
    let mut required = outside.clone();
    required["limitations"][0]["required"] = json!(true);
    check(&tree, step, &required, &[])
        .names("test-client-view: limitation-mismatch: ConfigurationStores_Create");
    let reported = fixture("files/return-result-outside-scope");
    check(
        &tree,
        "return-result",
        &reported,
        &[("test-client-view", &outside)],
    )
    .passes("return-result");
    let call = "official-integration";
    check_call(&tree, &reported, &fixture("select-scope")).passes(call);
}

/// The returned result reports exactly what the client test established, carries the case of
/// each required scenario that didn't pass as the client test ran it and no other case, and a
/// required behavior the official implementation lacks makes it a gap.
pub(crate) fn returned_result_reports_the_client_view() {
    let tree = tree("official-result");
    let step = "return-result";
    let mut other = fixture(step);
    other["package"]["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &other, &[]).names("return-result: package-mismatch: ");
    let mut renamed = fixture(step);
    renamed["command_group"] = json!("appconfig");
    check(&tree, step, &renamed, &[]).names("return-result: command-unreported: ");
    let mut clients = fixture(step);
    clients["versions"]["clients"][0]["version"] = json!("1.6.0");
    check(&tree, step, &clients, &[]).names("return-result: version-mismatch: ");
    let mut claimed = fixture(step);
    claimed["outcomes"][2]["outcome"] = json!("failed");
    check(&tree, step, &claimed, &[]).names("return-result: result-mismatch: appconfig-delete");
    let mut counted = fixture(step);
    counted["passed"] = json!(2);
    check(&tree, step, &counted, &[]).names("return-result: count-mismatch: passed must be 3");
    let mut validated = fixture(step);
    validated["outcomes"][0]["azure_validated"] = json!(true);
    check(&tree, step, &validated, &[]).names("return-result: level-unearned: appconfig-set-get");
    let mut closed = fixture(step);
    closed["azure_validated_open"].as_array_mut().unwrap().pop();
    check(&tree, step, &closed, &[]).names("return-result: azure-validation-unreported: ");
    let mut referenced = fixture(step);
    referenced["matrix"][0]["evidence"]["released_client"] = json!({
        "result": "passed",
        "artifact": "runs/app-configuration/azure/appconfig-set-get.json"
    });
    check(&tree, step, &referenced, &[]).names("return-result: level-unearned: appconfig-set-get");
    let mut missing = fixture(step);
    missing["matrix"].as_array_mut().unwrap().pop();
    check(&tree, step, &missing, &[]).names("return-result: matrix-mismatch: appconfig-delete");
    let view = fixture("files/test-client-view-entra-decided");
    let given = [("test-client-view", &view)];
    let mut unreported = fixture("files/return-result-entra");
    unreported["unsupported"] = json!([]);
    check(&tree, step, &unreported, &given)
        .names("return-result: limitation-unreported: appconfig-entra-read");
    let mut uncited = fixture("files/return-result-entra");
    uncited["unsupported"][0]["sources"] = json!(["https://example.com/emulator-limits"]);
    check(&tree, step, &uncited, &given)
        .names("return-result: unsupported-uncited: appconfig-entra-read");
    let mut replaced = fixture("files/return-result-entra");
    replaced["gap"] = json!(false);
    replaced["gaps"] = json!([]);
    check(&tree, step, &replaced, &given).names("return-result: gap-unflagged: ");
    let call = check_call(&tree, &replaced, &fixture("select-scope"));
    call.names("official-integration: gap-unflagged: ");
    let mut dropped = fixture("files/return-result-entra");
    dropped["cases"] = json!([]);
    check(&tree, step, &dropped, &given)
        .names("return-result: case-mismatch: appconfig-entra-read");
    check_call(&tree, &dropped, &fixture("select-scope"))
        .names("official-integration: case-mismatch: appconfig-entra-read");
    let mut rewritten = fixture("files/return-result-entra");
    rewritten["cases"][0]["expected_result"] = json!("The read fails with status 401.");
    check(&tree, step, &rewritten, &given)
        .names("return-result: case-mismatch: appconfig-entra-read");
    let mut passed = fixture("files/return-result-entra");
    let cases = passed["cases"].as_array_mut().unwrap();
    cases.push(view["scenarios"][0]["case"].clone());
    check(&tree, step, &passed, &given).names("return-result: case-mismatch: appconfig-set-get");
}

/// A limitation cites a run that failed. A required scenario that was skipped never ran, so it
/// can't cite itself.
pub(crate) fn skipped_runs_are_no_limitation_evidence() {
    let tree = tree("official-skipped");
    let step = "test-client-view";
    let mut skipped = fixture("files/test-client-view-entra-limited");
    skipped["scenarios"][3]["outcome"] = json!("skipped");
    skipped["limitations"][0]["sources"] = json!(["appconfig-entra-read"]);
    check(&tree, step, &skipped, &[])
        .names("test-client-view: limitation-uncited: appconfig-entra-read");
    let view = fixture("files/test-client-view-entra-decided");
    let mut unrun = view.clone();
    unrun["scenarios"][3]["outcome"] = json!("skipped");
    let mut result = fixture("files/return-result-entra");
    result["unsupported"][0]["sources"] = json!(["appconfig-entra-read"]);
    result["outcomes"][3]["outcome"] = json!("skipped");
    check(
        &tree,
        "return-result",
        &result,
        &[("test-client-view", &unrun)],
    )
    .names("return-result: unsupported-uncited: appconfig-entra-read");
}

/// Each scenario appears once in the client test and in the returned result, so a passing
/// scenario listed twice, with the counts raised to match, fails both checks.
pub(crate) fn scenario_ids_are_unique() {
    let tree = tree("official-unique");
    let step = "test-client-view";
    let mut view = fixture(step);
    let first = view["scenarios"][0].clone();
    view["scenarios"].as_array_mut().unwrap().push(first);
    check(&tree, step, &view, &[]).names("test-client-view: scenario-duplicate: appconfig-set-get");
    let step = "return-result";
    let mut result = fixture(step);
    let first = result["outcomes"][0].clone();
    result["outcomes"].as_array_mut().unwrap().push(first);
    for key in ["required", "passed"] {
        result[key] = json!(result[key].as_u64().unwrap() + 1);
    }
    check(&tree, step, &result, &[("test-client-view", &view)])
        .names("return-result: scenario-duplicate: appconfig-set-get");
    check_call(&tree, &result, &fixture("select-scope"))
        .names("official-integration: scenario-duplicate: appconfig-set-get");
}

/// The call step reads the scope, so a returned result that lists a selected operation as
/// unsupported must flag the gap, while an operation outside the scope doesn't.
pub(crate) fn call_step_flags_an_unserved_scope_operation() {
    let tree = tree("official-unserved");
    let scope = fixture("files/select-scope-control-plane");
    let mut unflagged = fixture("files/return-result-control-plane");
    unflagged["gap"] = json!(false);
    unflagged["gaps"] = json!([]);
    check_call(&tree, &unflagged, &scope)
        .names("official-integration: gap-unflagged: ConfigurationStores_Create");
    let outside = fixture("files/return-result-outside-scope");
    check_call(&tree, &outside, &fixture("select-scope")).passes("official-integration");
}

/// Under the `both` outcome the double serves every required scenario, so a documented
/// limitation of the official implementation holds nothing: package selection and the client
/// test report it without a gap, and the result still reports it as the official side's gap.
/// An uncited limitation and a failure that isn't a limitation stay defects.
pub(crate) fn both_outcome_leaves_limitations_to_the_double() {
    let tree = tree("official-both");
    let both = fixture("files/select-scope-both");
    let step = "test-client-view";
    let view = fixture("files/test-client-view-entra-decided");
    check(&tree, step, &view, &[]).names("test-client-view: gap-unreported: ");
    check(&tree, step, &view, &[("select-scope", &both)]).passes(step);
    let held = fixture("files/test-client-view-entra-limited");
    check(&tree, step, &held, &[("select-scope", &both)])
        .names("test-client-view: gap-unfounded: ");
    let mut uncited = view.clone();
    uncited["limitations"][0]["sources"] = json!(["https://example.com/emulator-limits"]);
    check(&tree, step, &uncited, &[("select-scope", &both)])
        .names("test-client-view: limitation-uncited: appconfig-entra-read");
    let mut broken = view.clone();
    broken["commands"][0]["outcome"] = json!("failed");
    check(&tree, step, &broken, &[("select-scope", &both)])
        .names("test-client-view: command-failed: status");

    let result = fixture("files/return-result-entra");
    let given = [("select-scope", &both), ("test-client-view", &view)];
    check(&tree, "return-result", &result, &given).passes("return-result");
    let mut hidden = result.clone();
    hidden["gap"] = json!(false);
    hidden["gaps"] = json!([]);
    check(&tree, "return-result", &hidden, &given).names("return-result: gap-unflagged: ");

    let mut scope = fixture("files/select-scope-control-plane");
    scope["outcome"] = json!("both");
    let step = "select-package";
    let mut package = fixture("files/select-package-control-plane");
    check(&tree, step, &package, &[("select-scope", &scope)])
        .names("select-package: gap-unfounded: ");
    package["gap"] = json!(false);
    package.as_object_mut().unwrap().remove("block");
    check(&tree, step, &package, &[("select-scope", &scope)]).passes(step);
    package["offline"]["runs"] = json!(false);
    check(&tree, step, &package, &[("select-scope", &scope)])
        .names("select-package: gap-unreported: ");
}

/// Under the `both` outcome an operation select-package marks unsupported holds nothing, so the
/// client test and the returned result still report it: the client test as a cited limitation,
/// and the result in `unsupported`, where the service build's double takes it over. A client
/// test that claims a passing scenario covers the operation, instead of or beside the
/// limitation, and a result that leaves it out of `unsupported`, fail their checks.
pub(crate) fn both_outcome_reports_each_unsupported_package_operation() {
    let tree = tree("official-both-unsupported");
    let item = "ConfigurationStores_Create";
    let mut scope = fixture("files/select-scope-control-plane");
    scope["outcome"] = json!("both");
    let mut package = fixture("files/select-package-control-plane");
    package["gap"] = json!(false);
    package.as_object_mut().unwrap().remove("block");
    check(
        &tree,
        "select-package",
        &package,
        &[("select-scope", &scope)],
    )
    .passes("select-package");

    let step = "test-client-view";
    let view = fixture("files/test-client-view-control-plane");
    let mut claimed = view.clone();
    claimed["limitations"] = json!([]);
    let covers = claimed["scenarios"][0]["covers"].as_array_mut().unwrap();
    covers.push(json!(item));
    let given = [("select-scope", &scope), ("select-package", &package)];
    check(&tree, step, &view, &given).passes(step);
    check(&tree, step, &claimed, &given).names(&format!("{step}: package-unsupported: {item}"));
    let mut both_claims = view.clone();
    let covers = both_claims["scenarios"][0]["covers"]
        .as_array_mut()
        .unwrap();
    covers.push(json!(item));
    let refused = check(&tree, step, &both_claims, &given);
    refused.names(&format!("{step}: limitation-covered: appconfig-set-get: "));
    assert!(refused.stderr.contains(item), "{}", refused.stderr);

    let step = "return-result";
    let listed = fixture("files/return-result-control-plane");
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("test-client-view", &view),
    ];
    check(&tree, step, &listed, &given).passes(step);
    let mut omitted = listed.clone();
    omitted["unsupported"] = json!([]);
    omitted["gap"] = json!(false);
    omitted["gaps"] = json!([]);
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("test-client-view", &claimed),
    ];
    check(&tree, step, &omitted, &given).names(&format!("{step}: package-unsupported: {item}"));
}

/// A scenario that passed shows the official implementation serves what it tests. Under the
/// `both` outcome, where a limitation holds nothing, a client test that also lists that scenario
/// as a limitation, or lists an operation the scenario covers as one for any reason, such as a
/// Microsoft Learn page, fails its check.
pub(crate) fn passing_scenario_is_no_limitation() {
    let tree = tree("official-passed-limited");
    let mut scope = fixture("files/select-scope-control-plane");
    scope["outcome"] = json!("both");
    let mut package = fixture("files/select-package-control-plane");
    package["gap"] = json!(false);
    package.as_object_mut().unwrap().remove("block");
    let given = [("select-scope", &scope), ("select-package", &package)];
    let step = "test-client-view";
    let view = fixture("files/test-client-view-control-plane");
    check(&tree, step, &view, &given).passes(step);
    let limitation = |item: &str| {
        json!({
            "item": item,
            "required": true,
            "reason": "The emulator answers this differently from Azure.",
            "sources": [LEARN]
        })
    };
    let mut listed = view.clone();
    let limitations = listed["limitations"].as_array_mut().unwrap();
    limitations.push(limitation("appconfig-list"));
    check(&tree, step, &listed, &given)
        .names(&format!("{step}: limitation-passed: appconfig-list"));
    let mut covered = view;
    let limitations = covered["limitations"].as_array_mut().unwrap();
    limitations.push(limitation("GetKeyValues"));
    let refused = check(&tree, step, &covered, &given);
    refused.names(&format!("{step}: limitation-covered: appconfig-list: "));
    assert!(
        refused.stderr.contains("GetKeyValues"),
        "{}",
        refused.stderr
    );
}

/// A returned result saved under the contract its run started with still passes under that
/// contract. Before contract 22 a result carries no `cases`, so a result whose required scenario
/// didn't pass, saved without them, passes return-result, the service build's call step, and,
/// embedded as `official`, its published result; from contract 22 the same result misses that
/// evidence, and the result with its cases passes.
pub(crate) fn official_results_keep_their_contract() {
    let tree = tree("official-result-contract");
    let step = "return-result";
    let view = fixture("files/test-client-view-entra-decided");
    let given = [("test-client-view", &view)];
    let current = fixture("files/return-result-entra");
    let mut saved = current.clone();
    saved.as_object_mut().unwrap().remove("cases");
    let scope = fixture("select-scope");
    check_at(&tree, "5", step, &saved, &given).passes(step);
    check_call_at(&tree, "12", &saved, &scope).passes("official-integration");
    check_at(&tree, ROUTING, step, &saved, &given).names("return-result: evidence-missing: ");
    check_call_at(&tree, ROUTING, &saved, &scope).names("official-integration: evidence-missing: ");
    check_at(&tree, ROUTING, step, &current, &given).passes(step);

    let step = "publish-results";
    let mut official = crate::support::fixture("integrate-before-double");
    assert!(official["cases"].is_array(), "{official}");
    official.as_object_mut().unwrap().remove("cases");
    let mut published = crate::support::fixture(step);
    published["official"] = official.clone();
    let given = [("integrate-before-double", &official)];
    tree.check_under(Some("14"), step, &published, &given)
        .passes(step);
    tree.check_under(Some(ROUTING), step, &published, &given)
        .names("publish-results: evidence-missing: /official");
}

/// A client test or returned result saved under the contract its run started with still passes
/// under that contract. Before contract 22 a passing scenario may be listed as a limitation or
/// cover one, and an operation select-package marks unsupported needn't be a limitation or in
/// `unsupported`; from contract 22 each of the same outputs fails as
/// [`both_outcome_reports_each_unsupported_package_operation`] and
/// [`passing_scenario_is_no_limitation`] show.
pub(crate) fn official_limitation_rules_keep_their_contract() {
    let tree = tree("official-limitation-contract");
    let item = "ConfigurationStores_Create";
    let mut scope = fixture("files/select-scope-control-plane");
    scope["outcome"] = json!("both");
    let mut package = fixture("files/select-package-control-plane");
    package["gap"] = json!(false);
    package.as_object_mut().unwrap().remove("block");
    let view = fixture("files/test-client-view-control-plane");
    let limitation = |item: &str| {
        json!({
            "item": item,
            "required": true,
            "reason": "The emulator answers this differently from Azure.",
            "sources": [LEARN]
        })
    };
    let mut claimed = view.clone();
    claimed["limitations"] = json!([]);
    let covers = claimed["scenarios"][0]["covers"].as_array_mut().unwrap();
    covers.push(json!(item));
    let mut both_claims = view.clone();
    let covers = both_claims["scenarios"][0]["covers"]
        .as_array_mut()
        .unwrap();
    covers.push(json!(item));
    let mut listed = view.clone();
    let limitations = listed["limitations"].as_array_mut().unwrap();
    limitations.push(limitation("appconfig-list"));
    let mut covered = view;
    let limitations = covered["limitations"].as_array_mut().unwrap();
    limitations.push(limitation("GetKeyValues"));
    let step = "test-client-view";
    let given = [("select-scope", &scope), ("select-package", &package)];
    let rows = [
        (&claimed, format!("package-unsupported: {item}")),
        (
            &both_claims,
            "limitation-covered: appconfig-set-get: ".to_owned(),
        ),
        (&listed, "limitation-passed: appconfig-list".to_owned()),
        (&covered, "limitation-covered: appconfig-list: ".to_owned()),
    ];
    for (saved, defect) in rows {
        check_at(&tree, "5", step, saved, &given).passes(step);
        check_at(&tree, ROUTING, step, saved, &given).names(&format!("{step}: {defect}"));
    }

    let step = "return-result";
    let mut omitted = fixture("files/return-result-control-plane");
    omitted["unsupported"] = json!([]);
    omitted["gap"] = json!(false);
    omitted["gaps"] = json!([]);
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("test-client-view", &claimed),
    ];
    check_at(&tree, "5", step, &omitted, &given).passes(step);
    check_at(&tree, ROUTING, step, &omitted, &given)
        .names(&format!("{step}: package-unsupported: {item}"));
}

/// The run that retains the client test, which the service build's call step runs inside it.
const RUN: &str = "runs/oi";

/// The suite the controls fixture names, relative to the service worktree.
const SUITE: &str = "tests/acceptance/app-configuration/suite.toml";

/// Where run `oi` keeps the client test's output and the prompt of the attempt that wrote it.
const VIEW_OUTPUT: &str = "runs/oi/steps/integrate-before-double/test-client-view/1";
const VIEW_PROMPT: &str = "runs/oi/dispatch/integrate-before-double/test-client-view/1/prompt.md";

/// The record of run `oi` while the call step's client test attempt is pending.
fn view_pending() -> Value {
    json!({
        "pending": { "step": "integrate-before-double/test-client-view", "prompt": VIEW_PROMPT },
        "results": []
    })
}

/// The record of run `oi` once it keeps the client test's result.
fn view_recorded() -> Value {
    json!({ "results": [{
        "step": "integrate-before-double/test-client-view",
        "output": VIEW_OUTPUT,
        "prompt": VIEW_PROMPT
    }] })
}

/// Checks `view` as the runner does in run `oi`: the attempt's prompt is written when it
/// begins, and `record` cites it.
fn check_view_in_run(tree: &Tree, view: &Value, record: &Value) -> Checked {
    retain(tree, "runs/oi/record/1.json", &record.to_string(), STARTED);
    retain(tree, VIEW_PROMPT, "Test what the client sees", STARTED);
    retain(tree, VIEW_OUTPUT, &view.to_string(), DURING);
    let output = tree.root.join("state").join(VIEW_OUTPUT);
    check_file(tree, ROUTING, "test-client-view", &output, &[])
}

/// The client test fixture citing, for each scenario, a client run output in run `oi`, last
/// modified at `seconds`.
fn client_ran(tree: &Tree, seconds: u64) -> Value {
    let mut view = fixture("test-client-view");
    for scenario in view["scenarios"].as_array_mut().unwrap() {
        let id = scenario["case"]["id"].as_str().unwrap();
        let cited = format!("{RUN}/client-view/{id}.json");
        retain(tree, &cited, "{}", seconds);
        scenario["artifact"] = json!(cited);
    }
    view
}

/// A client test that ran nothing still reports passes, citing client runs it never wrote.
pub(crate) fn client_view_citing_no_run_is_named() {
    let tree = tree("client-hollow");
    check_view_in_run(&tree, &fixture("test-client-view"), &view_pending()).names(
        "test-client-view: client-file-missing: appconfig-set-get: \
         runs/app-configuration/client-view/client-tests.json",
    );

    // A file another run wrote is not this run's client output.
    let mut borrowed = client_ran(&tree, DURING);
    let other = "runs/other/client-view/appconfig-list.json";
    retain(&tree, other, "{}", DURING);
    borrowed["scenarios"][1]["artifact"] = json!(other);
    check_view_in_run(&tree, &borrowed, &view_pending()).names(&format!(
        "test-client-view: client-file-missing: appconfig-list: {other}"
    ));
}

/// Client outputs written before the attempt began are from an earlier attempt or step, whether
/// the attempt is pending or the runner checks its kept result again.
pub(crate) fn client_view_from_before_the_attempt_is_named() {
    let tree = tree("client-earlier");
    let stale = client_ran(&tree, BEFORE);
    let named = format!(
        "test-client-view: client-file-stale: appconfig-delete: {RUN}/client-view/appconfig-delete.json"
    );
    check_view_in_run(&tree, &stale, &view_pending()).names(&named);
    check_view_in_run(&tree, &stale, &view_recorded()).names(&named);
}

/// Client outputs the attempt wrote pass, both while it is pending and once the run keeps it.
pub(crate) fn client_view_run_in_the_attempt_passes() {
    let tree = tree("client-written");
    let view = client_ran(&tree, DURING);
    check_view_in_run(&tree, &view, &view_pending()).passes("test-client-view");
    check_view_in_run(&tree, &view, &view_recorded()).passes("test-client-view");
}

/// A client run output is in the run's `client-view` folder, where the prompt has the agent write
/// it, so a fresh file the runner wrote, such as the attempt's own prompt or the run's record,
/// isn't one.
pub(crate) fn client_view_citing_runner_files_is_named() {
    let tree = tree("client-runner-files");
    let elsewhere = format!("{RUN}/steps/appconfig-delete.json");
    retain(&tree, &elsewhere, "{}", DURING);
    for cited in [VIEW_PROMPT, "runs/oi/record/1.json", elsewhere.as_str()] {
        let mut view = client_ran(&tree, DURING);
        view["scenarios"][1]["artifact"] = json!(cited);
        check_view_in_run(&tree, &view, &view_pending()).names(&format!(
            "test-client-view: client-file-missing: appconfig-list: {cited}"
        ));
    }
}

/// A pinned image runs only when a command calls one of its controls, so an empty command group
/// for an image integrates nothing: both the integration and the client test that ran none of
/// its commands fail. A package that isn't an image may leave the group empty.
pub(crate) fn image_with_no_command_is_named() {
    let tree = tree("no-commands");
    let mut controls = fixture("expose-controls");
    let commands = controls["commands"].take();
    for command in commands.as_array().unwrap() {
        let omitted = controls["omitted"].as_array_mut().unwrap();
        omitted.push(json!({ "control": command["control"], "reason": "No command calls it." }));
    }
    controls["commands"] = json!([]);
    check(&tree, "expose-controls", &controls, &[]).names("expose-controls: commands-empty: ");
    let mut view = fixture("test-client-view");
    view["commands"] = json!([]);
    let given = [("expose-controls", &controls)];
    check(&tree, "test-client-view", &view, &given).names("test-client-view: commands-empty: ");

    let mut package = fixture("select-package");
    package["package"]["location"] =
        json!("https://example.com/app-configuration-emulator-1.2.0.tar.gz");
    let given = [("select-package", &package)];
    check(&tree, "expose-controls", &controls, &given).passes("expose-controls");
}

/// Only a location that is a container image reference, whose first part names a registry host,
/// needs a command: a path, a drive, a package URL, a Git remote, or a URL doesn't.
pub(crate) fn image_is_a_registry_reference() {
    let tree = tree("image-reference");
    let mut controls = fixture("expose-controls");
    let commands = controls["commands"].take();
    for command in commands.as_array().unwrap() {
        let omitted = controls["omitted"].as_array_mut().unwrap();
        omitted.push(json!({ "control": command["control"], "reason": "No command calls it." }));
    }
    controls["commands"] = json!([]);
    let images = [
        "localhost:5000/x",
        "localhost/x:1.0",
        "registry:5000/x",
        "mcr.microsoft.com/x@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "mcr.microsoft.com/x:tag",
    ];
    let others = [
        "./x/y",
        "../x",
        "C:/x",
        "pkg:npm/x",
        "git@host:org/repo",
        "https://mcr.microsoft.com/x",
        "x/y",
    ];
    let cases = images
        .map(|location| (location, true))
        .into_iter()
        .chain(others.map(|location| (location, false)));
    for (location, image) in cases {
        let mut package = fixture("select-package");
        package["package"]["location"] = json!(location);
        let given = [("select-package", &package)];
        let checked = check(&tree, "expose-controls", &controls, &given);
        if image {
            checked.names(&format!(
                "expose-controls: commands-empty: select-package pins the image {location}"
            ));
        } else {
            checked.passes("expose-controls");
        }
    }
}

/// Where run `oi` keeps the report its `run-client-tests` step kept, which a client test cites.
const KEPT: &str = "runs/oi/client-view/client-tests.json";

/// Where run `oi` keeps the output of its `run-client-tests` step.
const TESTS_OUTPUT: &str = "runs/oi/steps/integrate-before-double/run-client-tests/1";

/// The client test fixture with each scenario citing the report run `oi` kept.
fn cites_report() -> Value {
    let mut view = fixture("test-client-view");
    for scenario in view["scenarios"].as_array_mut().unwrap() {
        scenario["artifact"] = json!(KEPT);
    }
    view
}

/// Checks `view` as the runner does in run `oi` under `contract`, the client tests having kept
/// `kept` before the attempt began, when given, and returned `report`.
fn check_view_kept(
    tree: &Tree,
    contract: &str,
    view: &Value,
    kept: Option<&Value>,
    report: &Value,
) -> Checked {
    check_view_given(tree, contract, view, kept, &[("run-client-tests", report)])
}

/// Checks `view` as `check_view_kept` does, with `given` replacing the fixture inputs.
fn check_view_given(
    tree: &Tree,
    contract: &str,
    view: &Value,
    kept: Option<&Value>,
    given: &[(&str, &Value)],
) -> Checked {
    retain(
        tree,
        "runs/oi/record/1.json",
        &view_pending().to_string(),
        STARTED,
    );
    retain(tree, VIEW_PROMPT, "Test what the client sees", STARTED);
    let path = tree.root.join("state").join(KEPT);
    match kept {
        Some(kept) => retain(tree, KEPT, &kept.to_string(), BEFORE),
        None if path.exists() => fs::remove_file(path).unwrap(),
        None => {}
    }
    retain(tree, VIEW_OUTPUT, &view.to_string(), DURING);
    let output = tree.root.join("state").join(VIEW_OUTPUT);
    check_file(tree, contract, "test-client-view", &output, given)
}

/// Checks `report` as run `oi`'s `run-client-tests` output under the client-run contract, with
/// `kept` the report the command kept, when given, and `inputs` replacing the fixture inputs.
fn check_tests_kept(
    tree: &Tree,
    report: &Value,
    kept: Option<&Value>,
    inputs: &[(&str, &Value)],
) -> Checked {
    check_tests_kept_at(tree, CLIENT_RUN, report, kept, inputs)
}

/// Checks `report` as run `oi`'s `run-client-tests` output under `contract`, with `kept` the
/// report the command kept, when given, and `inputs` replacing the fixture inputs.
fn check_tests_kept_at(
    tree: &Tree,
    contract: &str,
    report: &Value,
    kept: Option<&Value>,
    inputs: &[(&str, &Value)],
) -> Checked {
    retain(tree, "runs/oi/record/1.json", r#"{"results":[]}"#, STARTED);
    let path = tree.root.join("state").join(KEPT);
    match kept {
        Some(kept) => retain(tree, KEPT, &kept.to_string(), DURING),
        None if path.exists() => fs::remove_file(path).unwrap(),
        None => {}
    }
    retain(tree, TESTS_OUTPUT, &report.to_string(), DURING);
    let output = tree.root.join("state").join(TESTS_OUTPUT);
    check_file(tree, contract, "run-client-tests", &output, inputs)
}

/// The report the client tests returned passes `run-client-tests`' check when it names the
/// pinned image by digest, a client runner reported a scenario in a run with an ID, the suite's
/// clients include the scope's released client at its version, and the run keeps the same report.
pub(crate) fn client_tests_report_passes_its_step() {
    let tree = tree("client-tests-step");
    let report = fixture("run-client-tests");
    check_at(&tree, CLIENT_RUN, "run-client-tests", &report, &[]).passes("run-client-tests");
    check_tests_kept(&tree, &report, Some(&report), &[]).passes("run-client-tests");

    let mut moved = report.clone();
    moved["product"] = json!(format!(
        "mcr.microsoft.com/azure-app-configuration/app-configuration-emulator@sha256:{}",
        "f".repeat(64)
    ));
    check_tests_kept(&tree, &moved, Some(&moved), &[])
        .names("run-client-tests: product-mismatch: ");
    let mut no_runner = report.clone();
    for scenario in no_runner["scenarios"].as_array_mut().unwrap() {
        scenario.as_object_mut().unwrap().remove("runner");
    }
    check_tests_kept(&tree, &no_runner, Some(&no_runner), &[])
        .names("run-client-tests: client-run-missing: ");
    let mut other = report.clone();
    for scenario in other["scenarios"].as_array_mut().unwrap() {
        scenario["runner"]["versions"]["azure-appconfiguration"] = json!("1.6.0");
    }
    check_tests_kept(&tree, &other, Some(&other), &[])
        .names("run-client-tests: client-untested: azure-appconfiguration 1.7.1");
    check_tests_kept(&tree, &report, None, &[])
        .names(&format!("run-client-tests: client-report-missing: {KEPT}"));
    check_tests_kept(&tree, &report, Some(&other), &[])
        .names(&format!("run-client-tests: client-report-changed: {KEPT}"));
}

/// From the client-run contract a client test classifies the report run-client-tests kept: each
/// scenario cites it and has the report's outcome, whether the attempt is pending or the run
/// keeps its result, and the kept report is the one the step returned. A report written before
/// the client test began is its input, not stale evidence.
pub(crate) fn client_view_classifies_the_kept_report() {
    let tree = tree("client-view-kept");
    let report = fixture("run-client-tests");
    let view = cites_report();
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&report), &report).passes("test-client-view");
    retain(
        &tree,
        "runs/oi/record/1.json",
        &view_recorded().to_string(),
        STARTED,
    );
    let output = tree.root.join("state").join(VIEW_OUTPUT);
    let given = [("run-client-tests", &report)];
    check_file(&tree, CLIENT_RUN, "test-client-view", &output, &given).passes("test-client-view");

    check_view_kept(&tree, CLIENT_RUN, &view, None, &report)
        .names(&format!("test-client-view: client-report-missing: {KEPT}"));
    let mut changed = report.clone();
    changed["scenarios"][0]["outcome"] = json!("failed");
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&changed), &report)
        .names(&format!("test-client-view: client-report-changed: {KEPT}"));
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&report), &Value::Null)
        .names("test-client-view: input-missing: run-client-tests");
}

/// A client test's outcome is the report's: a scenario it reports differently, one the report
/// lacks, and one the report marks missing all fail.
pub(crate) fn client_view_outcomes_follow_the_report() {
    let tree = tree("client-view-outcomes");
    let view = cites_report();
    let mut failed = fixture("run-client-tests");
    failed["scenarios"][1]["outcome"] = json!("failed");
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&failed), &failed).names(
        "test-client-view: client-outcome-mismatch: appconfig-list: passed, but the client \
         tests report failed",
    );
    let mut lacking = fixture("run-client-tests");
    lacking["scenarios"].as_array_mut().unwrap().remove(2);
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&lacking), &lacking)
        .names("test-client-view: client-scenario-unreported: appconfig-delete");
    let mut missing = fixture("run-client-tests");
    missing["scenarios"][2]["outcome"] = json!("missing");
    check_view_kept(&tree, CLIENT_RUN, &view, Some(&missing), &missing)
        .names("test-client-view: client-scenario-unreported: appconfig-delete");
}

/// Under the client-run contract each output the per-file rule refused still fails: client
/// files the agent wrote in the attempt, files written before it, files no run wrote, and
/// runner-written files are none of them the report the step kept. An image with no command
/// still fails.
pub(crate) fn client_run_contract_keeps_the_file_rejections() {
    let tree = tree("client-run-rejections");
    let report = fixture("run-client-tests");
    let uncited = |id: &str, cited: &str| {
        format!(
            "test-client-view: client-report-uncited: {id}: {cited} isn't the report \
             run-client-tests kept, {KEPT}"
        )
    };
    let fresh = client_ran(&tree, DURING);
    check_view_kept(&tree, CLIENT_RUN, &fresh, Some(&report), &report).names(&uncited(
        "appconfig-set-get",
        &format!("{RUN}/client-view/appconfig-set-get.json"),
    ));
    let stale = client_ran(&tree, BEFORE);
    check_view_kept(&tree, CLIENT_RUN, &stale, Some(&report), &report).names(&uncited(
        "appconfig-delete",
        &format!("{RUN}/client-view/appconfig-delete.json"),
    ));
    let elsewhere = fixture("test-client-view");
    check_view_kept(&tree, CLIENT_RUN, &elsewhere, Some(&report), &report).names(&uncited(
        "appconfig-list",
        "runs/app-configuration/client-view/client-tests.json",
    ));
    for cited in [VIEW_PROMPT, "runs/oi/record/1.json", TESTS_OUTPUT] {
        let mut view = cites_report();
        view["scenarios"][1]["artifact"] = json!(cited);
        check_view_kept(&tree, CLIENT_RUN, &view, Some(&report), &report)
            .names(&uncited("appconfig-list", cited));
    }

    let mut controls = fixture("expose-controls");
    let commands = controls["commands"].take();
    for command in commands.as_array().unwrap() {
        let omitted = controls["omitted"].as_array_mut().unwrap();
        omitted.push(json!({ "control": command["control"], "reason": "No command calls it." }));
    }
    controls["commands"] = json!([]);
    check_at(&tree, CLIENT_RUN, "expose-controls", &controls, &[])
        .names("expose-controls: commands-empty: ");
    let mut view = cites_report();
    view["commands"] = json!([]);
    let given = [("expose-controls", &controls)];
    check_at(&tree, CLIENT_RUN, "test-client-view", &view, &given)
        .names("test-client-view: commands-empty: ");
}

/// A run on a contract before the client-run contract keeps its verdicts: the controls need no
/// suite, client files the attempt wrote pass, and the kept report, written before the attempt
/// began, is stale evidence there.
pub(crate) fn client_view_before_the_client_run_contract_keeps_its_verdicts() {
    let tree = tree("client-run-earlier");
    let before = "56";
    let mut unnamed = fixture("expose-controls");
    unnamed.as_object_mut().unwrap().remove("suite");
    check_at(&tree, before, "expose-controls", &unnamed, &[]).passes("expose-controls");
    check_at(&tree, CLIENT_RUN, "expose-controls", &unnamed, &[])
        .names("expose-controls: evidence-missing: ");
    let report = fixture("run-client-tests");
    let fresh = client_ran(&tree, DURING);
    check_view_kept(&tree, before, &fresh, Some(&report), &report).passes("test-client-view");
    check_view_kept(&tree, before, &cites_report(), Some(&report), &report).names(&format!(
        "test-client-view: client-file-stale: appconfig-set-get: {KEPT}"
    ));
}

/// A released client counts as tested only when it ran a scenario. A report whose suite declares
/// the scope's client but runs every scenario with another client fails `run-client-tests`, and
/// a client test that names the scope's client for a scenario another client ran fails, as does
/// one that names a client the scope doesn't pin, whatever ran it.
pub(crate) fn client_runs_count_only_the_clients_that_ran() {
    let tree = tree("client-runs-observed");
    let mut elsewhere = fixture("run-client-tests");
    for scenario in elsewhere["scenarios"].as_array_mut().unwrap() {
        scenario["runner"] = json!({
            "name": "node",
            "image": format!("sha256:{}", "e".repeat(64)),
            "versions": { "@azure/app-configuration": "1.8.0" }
        });
    }
    let declared = &elsewhere["clients"][0]["versions"]["azure-appconfiguration"];
    assert_eq!(declared, "1.7.1", "the suite declares the scope's client");
    check_tests_kept(&tree, &elsewhere, Some(&elsewhere), &[])
        .names("run-client-tests: client-untested: azure-appconfiguration 1.7.1");
    check_view_kept(
        &tree,
        CLIENT_RUN,
        &cites_report(),
        Some(&elsewhere),
        &elsewhere,
    )
    .names("test-client-view: client-runner-mismatch: appconfig-set-get");

    let mut older = fixture("run-client-tests");
    for scenario in older["scenarios"].as_array_mut().unwrap() {
        scenario["runner"]["versions"]["azure-appconfiguration"] = json!("1.6.0");
    }
    let mut unpinned = cites_report();
    unpinned["scenarios"][0]["case"]["client"]["version"] = json!("1.6.0");
    check_view_kept(&tree, CLIENT_RUN, &unpinned, Some(&older), &older)
        .names("test-client-view: client-runner-mismatch: appconfig-set-get");
}

/// The specification pack the controls fixture's suite cites, relative to the copy's root.
const PACK: &str = "tests/acceptance/app-configuration/pack.json";

/// From the suite-checked contract, expose-controls reads the suite it names and the
/// specification pack that suite cites with the parsers the client tests run, so a suite or pack
/// they would refuse fails here, naming the file and what it needs. A run on the client-run
/// contract keeps its verdict.
pub(crate) fn controls_suite_and_pack_are_checked() {
    let tree = tree("controls-suite-checked");
    let controls = fixture("expose-controls");
    check_at(&tree, SUITE_CHECKED, "expose-controls", &controls, &[]).passes("expose-controls");

    tree.edit(SUITE, "version_command = ", "# version_command = ");
    check_at(&tree, SUITE_CHECKED, "expose-controls", &controls, &[]).names(&format!(
        "expose-controls: suite-invalid: {SUITE}: client python declares versions, so it needs \
         a version_command"
    ));
    check_at(&tree, CLIENT_RUN, "expose-controls", &controls, &[]).passes("expose-controls");
    tree.edit(SUITE, "# version_command = ", "version_command = ");

    tree.edit(PACK, "\"scenarios\":", "scenarios:");
    check_at(&tree, SUITE_CHECKED, "expose-controls", &controls, &[]).names(&format!(
        "expose-controls: pack-invalid: {PACK}: key must be a string at line 2 column 3"
    ));
    check_at(&tree, CLIENT_RUN, "expose-controls", &controls, &[]).passes("expose-controls");

    let mut absent = controls.clone();
    absent["suite"] = json!("tests/acceptance/app-configuration/absent.toml");
    check_at(&tree, SUITE_CHECKED, "expose-controls", &absent, &[])
        .names("expose-controls: suite-invalid: tests/acceptance/app-configuration/absent.toml: ");
}

/// From the suite-checked contract, expose-controls refuses a suite that isn't a repository path,
/// though the file it names reads and parses, and a suite whose pack can't be read.
pub(crate) fn controls_suite_must_be_a_repository_path_with_a_pack() {
    let tree = tree("controls-suite-path");
    let mut controls = fixture("expose-controls");
    let absolute = tree.work().join(SUITE).display().to_string();
    for suite in [absolute, format!("tests/../{SUITE}")] {
        controls["suite"] = json!(suite);
        check_at(&tree, SUITE_CHECKED, "expose-controls", &controls, &[]).names(&format!(
            "expose-controls: suite-invalid: {suite}: isn't a path relative to the repository"
        ));
    }
    let controls = fixture("expose-controls");
    fs::remove_file(tree.work().join(PACK)).unwrap();
    check_at(&tree, SUITE_CHECKED, "expose-controls", &controls, &[]).names(&format!(
        "expose-controls: pack-invalid: {PACK}: cannot read it: "
    ));
}

/// A scope on the `both` outcome with a Resource Manager client whose one operation
/// select-package marks unsupported, beside the data-plane client the emulator serves, and that
/// package.
fn unserved_scope() -> (Value, Value) {
    let mut scope = fixture("select-scope");
    scope["outcome"] = json!("both");
    scope["integrate_only"] = json!(false);
    scope["integrate_then_build"] = json!(true);
    scope["clients"].as_array_mut().unwrap().push(json!({
        "language": "Python",
        "package": "azure-mgmt-appconfiguration",
        "version": "5.0.0"
    }));
    let mut operation = scope["operations"][0].clone();
    operation["name"] = json!("ConfigurationStores_Get");
    operation["plane"] = json!("control");
    operation["method"] = json!("GET");
    operation["path"] = json!(
        "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/\
         Microsoft.AppConfiguration/configurationStores/{configStoreName}"
    );
    scope["operations"].as_array_mut().unwrap().push(operation);
    let mut package = fixture("select-package");
    package["operations"].as_array_mut().unwrap().push(json!({
        "name": "ConfigurationStores_Get",
        "supported": false,
        "sources": [LEARN]
    }));
    (scope, package)
}

/// From the unserved-client contract, a scope client whose every operation select-package marks
/// unsupported needs no scenario it ran: expose-controls lists it in `unserved` with those
/// operations, and run-client-tests reports it there rather than failing it. A client with a
/// served operation still needs a scenario it ran, and a run on the suite-checked contract keeps
/// its verdict.
pub(crate) fn unserved_clients_are_reported_not_failed() {
    let tree = tree("unserved-clients");
    let (scope, package) = unserved_scope();
    let mut controls = fixture("expose-controls");
    controls["unserved"] = json!([{
        "client": scope["clients"][1],
        "operations": ["ConfigurationStores_Get"]
    }]);
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("expose-controls", &controls),
    ];
    check_at(&tree, UNSERVED, "select-package", &package, &given).passes("select-package");
    check_at(&tree, UNSERVED, "expose-controls", &controls, &given).passes("expose-controls");
    let report = fixture("run-client-tests");
    check_tests_kept_at(&tree, UNSERVED, &report, Some(&report), &given).passes("run-client-tests");
    check_tests_kept_at(&tree, SUITE_CHECKED, &report, Some(&report), &given)
        .names("run-client-tests: client-untested: azure-mgmt-appconfiguration 5.0.0");

    let mut other = report.clone();
    for scenario in other["scenarios"].as_array_mut().unwrap() {
        scenario["runner"]["versions"]["azure-appconfiguration"] = json!("1.6.0");
    }
    check_tests_kept_at(&tree, UNSERVED, &other, Some(&other), &given)
        .names("run-client-tests: client-untested: azure-appconfiguration 1.7.1");

    let mut served = controls.clone();
    served["unserved"] = json!([{
        "client": scope["clients"][0],
        "operations": ["PutKeyValue"]
    }]);
    let given_served = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("expose-controls", &served),
    ];
    check_at(&tree, UNSERVED, "expose-controls", &served, &given_served).names(
        "expose-controls: unserved-invalid: azure-appconfiguration 1.7.1: PutKeyValue: \
         select-package marks it supported, so the client needs a scenario it ran",
    );
    check_tests_kept_at(&tree, UNSERVED, &other, Some(&other), &given_served)
        .names("run-client-tests: client-untested: azure-appconfiguration 1.7.1");

    let mut unknown = controls.clone();
    unknown["unserved"] = json!([{
        "client": { "language": "Python", "package": "azure-mgmt-other", "version": "1.0.0" },
        "operations": ["Absent_Get"]
    }]);
    check_at(&tree, UNSERVED, "expose-controls", &unknown, &given).names(
        "expose-controls: unserved-invalid: azure-mgmt-other 1.0.0: isn't a released client of \
         the scope",
    );
    check_at(&tree, UNSERVED, "expose-controls", &unknown, &given).names(
        "expose-controls: unserved-invalid: azure-mgmt-other 1.0.0: Absent_Get: isn't an \
         operation of the scope",
    );
}

/// From the unserved-client contract, a client's plane comes from each language's Azure SDK
/// management naming: every management spelling below is exempt when it sends only the
/// unsupported Resource Manager operation, and each language's data-plane package with a
/// served operation and no scenario it ran still fails `client-untested`.
pub(crate) fn unserved_client_plane_follows_sdk_naming() {
    let tree = tree("unserved-naming");
    let management = [
        ("Python", "azure-mgmt-appconfiguration"),
        ("JavaScript", "@azure/arm-appconfiguration"),
        (".NET", "Azure.ResourceManager"),
        (".NET", "Azure.ResourceManager.AppConfiguration"),
        ("Java", "com.azure.resourcemanager"),
        (
            "Java",
            "com.azure.resourcemanager:azure-resourcemanager-appconfiguration",
        ),
        ("Java", "com.azure.resourcemanager:azure-resourcemanager"),
        ("Java", "azure-resourcemanager"),
        ("Java", "azure-resourcemanager-appconfiguration"),
        (
            "Go",
            "github.com/Azure/azure-sdk-for-go/sdk/resourcemanager/appconfiguration/armappconfiguration/v2",
        ),
        ("Go", "armappconfiguration"),
    ];
    let data = [
        ("Python", "azure-appconfiguration"),
        ("JavaScript", "@azure/app-configuration"),
        (".NET", "Azure.Data.AppConfiguration"),
        ("Java", "com.azure:azure-data-appconfiguration"),
        ("Java", "azure-data-appconfiguration"),
        (
            "Go",
            "github.com/Azure/azure-sdk-for-go/sdk/data/azappconfig",
        ),
        ("Go", "azappconfig"),
    ];
    let report = fixture("run-client-tests");
    for (language, name) in management.into_iter().chain(data) {
        let (mut scope, package) = unserved_scope();
        let client = json!({ "language": language, "package": name, "version": "1.0.0" });
        scope["clients"][1] = client.clone();
        let mut controls = fixture("expose-controls");
        let exempt = management.contains(&(language, name));
        controls["unserved"] = json!([{
            "client": client,
            "operations": [if exempt { "ConfigurationStores_Get" } else { "PutKeyValue" }]
        }]);
        let given = [
            ("select-scope", &scope),
            ("select-package", &package),
            ("expose-controls", &controls),
        ];
        let checked = check_at(&tree, UNSERVED, "expose-controls", &controls, &given);
        let tested = check_tests_kept_at(&tree, UNSERVED, &report, Some(&report), &given);
        if exempt {
            checked.passes("expose-controls");
            tested.passes("run-client-tests");
        } else {
            checked.names(&format!(
                "expose-controls: unserved-invalid: {name} 1.0.0: PutKeyValue: select-package \
                 marks it supported, so the client needs a scenario it ran"
            ));
            tested.names(&format!("run-client-tests: client-untested: {name} 1.0.0"));
        }
    }
}

/// From the unserved-client contract, a client is exempt only when select-package marks every
/// scope operation of the client's plane unsupported: a data-plane client listed with a
/// Resource Manager operation alone is refused, and still needs a scenario it ran.
pub(crate) fn unserved_client_sends_its_planes_operations() {
    let tree = tree("unserved-plane");
    let (mut scope, package) = unserved_scope();
    let data = json!({
        "language": "JavaScript",
        "package": "@azure/app-configuration",
        "version": "1.8.0"
    });
    scope["clients"].as_array_mut().unwrap().push(data.clone());
    let mut controls = fixture("expose-controls");
    controls["unserved"] = json!([
        { "client": scope["clients"][1], "operations": ["ConfigurationStores_Get"] },
        { "client": data, "operations": ["ConfigurationStores_Get"] }
    ]);
    let given = [
        ("select-scope", &scope),
        ("select-package", &package),
        ("expose-controls", &controls),
    ];
    check_at(&tree, UNSERVED, "select-package", &package, &given).passes("select-package");
    let checked = check_at(&tree, UNSERVED, "expose-controls", &controls, &given);
    checked.names(
        "expose-controls: unserved-invalid: @azure/app-configuration 1.8.0: \
         ConfigurationStores_Get: isn't one of the scope's data-plane operations",
    );
    checked.names(
        "expose-controls: unserved-invalid: @azure/app-configuration 1.8.0: PutKeyValue: \
         select-package marks it supported, so the client needs a scenario it ran",
    );
    assert!(
        !checked.stderr.contains("azure-mgmt-appconfiguration"),
        "{}",
        checked.stderr
    );
    let report = fixture("run-client-tests");
    check_tests_kept_at(&tree, UNSERVED, &report, Some(&report), &given)
        .names("run-client-tests: client-untested: @azure/app-configuration 1.8.0");
}

/// The error a client recorded for a failed case reaches the next expose-controls attempt: the
/// run-client-tests step passes with the report it kept, test-client-view's check fails the
/// scenario with that case's recorded error, and the repair task the runner hands expose-controls
/// carries it. The error reaches the prompt on one line, cut to a bound, and with a bearer token
/// it holds replaced.
pub(crate) fn failed_case_error_reaches_the_repair() {
    let tree = tree("official-client-error");
    stand_in::install_acceptance(&tree);
    let token = format!("eyJ{}", "a1B2".repeat(20));
    let message = "HttpResponseError: (BadRequest) Status: 400. Code: SC1001. \
                   Message: Syntax error, incorrect syntax near 'value'.";
    let detail = format!(
        "{message}\nAuthorization: Bearer {token}\n{}",
        "trace ".repeat(2000)
    );
    let script = tree
        .work()
        .join("tests/acceptance/app-configuration/unauthorized.toml.stand-in.json");
    let mut failing: Value = serde_json::from_slice(&fs::read(&script).unwrap()).unwrap();
    failing["report"]["scenarios"][0]["detail"] = json!(detail);
    fs::write(&script, failing.to_string()).unwrap();
    let suite = tree.work().join(SUITE).with_extension("toml.stand-in.json");
    let passing = json!({ "exit": 0, "report": fixture("run-client-tests") });
    fs::write(suite, passing.to_string()).unwrap();
    let mut answers = Map::new();
    for step in ["select-package", "return-result"] {
        answers.insert(step.to_owned(), json!([fixture(step)]));
    }
    for step in ["expose-controls", "test-client-view"] {
        let first = fixture(&format!("files/{step}-unauthorized"));
        answers.insert(step.to_owned(), json!([first, fixture(step)]));
    }
    let (_, orders) = run_official(&tree, "app-configuration", answers);
    let repaired: Vec<&Value> = orders
        .iter()
        .filter(|order| order["step"] == "expose-controls")
        .collect();
    assert_eq!(repaired.len(), 2, "{orders:?}");
    let prompt = fs::read_to_string(repaired[1]["prompt"].as_str().unwrap()).unwrap();
    let finding =
        format!("test-client-view: scenario-failed: appconfig-set-get: failed: {message}");
    assert!(prompt.contains(&finding), "no `{finding}` in:\n{prompt}");
    assert!(
        !prompt.contains(&token),
        "the token reached the prompt:\n{prompt}"
    );
    assert!(
        !prompt.contains(&"trace ".repeat(100)),
        "the error reached the prompt unbounded:\n{prompt}"
    );
}

/// From the client-error contract, run-client-tests refuses a failed case whose detail records
/// no error message, only nothing or the error's type, and passes one whose detail holds the
/// status, service error code, and message the client saw. A run on the unserved contract keeps
/// its verdict.
pub(crate) fn failed_case_needs_its_error() {
    let tree = tree("client-error-recorded");
    let mut report = fixture("run-client-tests");
    report["scenarios"][0]["outcome"] = json!("failed");
    for detail in [
        "",
        "CosmosHttpResponseError",
        "azure.core.exceptions.HttpResponseError:",
        "System.Net.Http.HttpRequestException",
    ] {
        report["scenarios"][0]["detail"] = json!(detail);
        check_tests_kept_at(&tree, CLIENT_ERROR, &report, Some(&report), &[])
            .names("run-client-tests: case-error-missing: appconfig-set-get: ");
        check_tests_kept_at(&tree, UNSERVED, &report, Some(&report), &[])
            .passes("run-client-tests");
    }
    report["scenarios"][0]
        .as_object_mut()
        .unwrap()
        .remove("detail");
    check_tests_kept_at(&tree, CLIENT_ERROR, &report, Some(&report), &[])
        .names("run-client-tests: case-error-missing: appconfig-set-get: ");
    report["scenarios"][0]["detail"] = json!(
        "HttpResponseError: (BadRequest) Status: 400. Code: SC1001. \
         Message: Syntax error, incorrect syntax near 'value'."
    );
    check_tests_kept_at(&tree, CLIENT_ERROR, &report, Some(&report), &[])
        .passes("run-client-tests");
}

/// The `scenario-failed` findings test-client-view gives under `contract` when the kept report's
/// first cases fail with `details`, in scenario order.
fn failed_findings(tree: &Tree, contract: &str, details: &[&str]) -> Vec<String> {
    let mut report = fixture("run-client-tests");
    let mut view = cites_report();
    for (index, detail) in details.iter().enumerate() {
        report["scenarios"][index]["outcome"] = json!("failed");
        report["scenarios"][index]["detail"] = json!(detail);
        view["scenarios"][index]["outcome"] = json!("failed");
    }
    let checked = check_view_kept(tree, contract, &view, Some(&report), &report);
    assert_eq!(
        checked.code,
        Some(1),
        "expected defects: {}",
        checked.stderr
    );
    checked
        .stderr
        .lines()
        .filter(|line| line.starts_with("test-client-view: scenario-failed: "))
        .map(str::to_owned)
        .collect()
}

/// The error test-client-view's `scenario-failed` finding quotes, under the client-error
/// contract, for a failed `appconfig-set-get` case whose detail is `detail`.
fn quoted(tree: &Tree, detail: &str) -> String {
    let findings = failed_findings(tree, CLIENT_ERROR, &[detail]);
    assert_eq!(findings.len(), 1, "{findings:?}");
    findings[0]
        .strip_prefix("test-client-view: scenario-failed: appconfig-set-get: failed: ")
        .unwrap_or_else(|| panic!("no quoted error in `{}`", findings[0]))
        .to_owned()
}

/// The word after an authorization scheme is redacted however short it is.
pub(crate) fn case_error_redacts_a_scheme_credential() {
    let tree = tree("case-error-scheme");
    assert_eq!(
        quoted(&tree, "Status: 401. Authorization: Bearer abc"),
        "Status: 401. Authorization: Bearer [redacted]"
    );
}

/// A word that assigns a key, signature, token, password, or secret, such as a connection
/// string's `AccountKey` or a SAS URL's `sig`, is redacted.
pub(crate) fn case_error_redacts_assignments() {
    let tree = tree("case-error-assigned");
    assert_eq!(
        quoted(
            &tree,
            "Status: 403. AccountKey=abc https://acct.blob.example/c?sv=1&sig=abc token=abc \
             password=abc secret=abc signature=abc"
        ),
        "Status: 403. [redacted] [redacted] [redacted] [redacted] [redacted] [redacted]"
    );
}

/// A credential's value is redacted in the `name: value`, `name = value`, and JSON forms too,
/// for a name that ends in key, signature, token, password, or secret, whatever its case.
pub(crate) fn case_error_redacts_named_values() {
    let tree = tree("case-error-named");
    assert_eq!(
        quoted(
            &tree,
            r#"Status: 401. Password: hunter2 "client_secret": "abc123" api-key: abcd1234 password = hunter2 {"api_key":"abc"} API_KEY=abcd X-Api-Key: abcd"#
        ),
        r#"Status: 401. Password: [redacted] "client_secret": [redacted] api-key: [redacted] password = [redacted] [redacted] [redacted] X-Api-Key: [redacted]"#
    );
}

/// The quoted error is on one line, its words joined by single spaces.
pub(crate) fn case_error_is_one_line() {
    let tree = tree("case-error-line");
    assert_eq!(
        quoted(
            &tree,
            "HttpResponseError: (BadRequest)\nStatus: 400.\r\n\tMessage: Syntax error."
        ),
        "HttpResponseError: (BadRequest) Status: 400. Message: Syntax error."
    );
}

/// An error of 400 characters is quoted whole, and one of 401 is cut after its 400th character.
pub(crate) fn case_error_is_cut_at_400_characters() {
    let tree = tree("case-error-cut");
    let at = format!("{}abcde", "abcd ".repeat(79));
    let over = format!("{}abcdef", "abcd ".repeat(79));
    assert_eq!((at.chars().count(), over.chars().count()), (400, 401));
    let mut findings = failed_findings(&tree, CLIENT_ERROR, &[&at, &over]);
    findings.sort();
    assert_eq!(
        findings,
        [
            format!("test-client-view: scenario-failed: appconfig-list: failed: {at}..."),
            format!("test-client-view: scenario-failed: appconfig-set-get: failed: {at}"),
        ]
    );
}

/// Before the client-error contract, `scenario-failed` names the scenario and its outcome only.
pub(crate) fn scenario_failed_before_the_client_error_contract_quotes_nothing() {
    let tree = tree("case-error-before");
    assert_eq!(
        failed_findings(
            &tree,
            UNSERVED,
            &["HttpResponseError: Status: 400. Message: Syntax error."]
        ),
        ["test-client-view: scenario-failed: appconfig-set-get: failed"]
    );
}

/// From the client-repair contract, test-client-view's prompt says `case.client.name` is the
/// package select-scope pins, at the version the scenario's `runner.versions` reports for it,
/// never the suite's runner label, and the check refuses the runner label and passes the package.
pub(crate) fn client_view_names_the_pinned_package() {
    let tree = tree("client-view-package");
    let (_, _, prompt) = client_view_prompt(&tree);
    for rule in [
        "`case.client.name` is the `package` of the released client",
        "never the report's `runner.name`, which labels the suite's runner",
        "`case.client.version` is the version the scenario's `runner.versions` reports for that \
         package",
    ] {
        assert!(prompt.contains(rule), "no `{rule}` in:\n{prompt}");
    }

    let report = fixture("run-client-tests");
    let mut labelled = cites_report();
    for scenario in labelled["scenarios"].as_array_mut().unwrap() {
        scenario["case"]["client"]["name"] = json!("python");
    }
    check_view_kept(&tree, CLIENT_REPAIR, &labelled, Some(&report), &report)
        .repairs_itself("test-client-view: client-runner-mismatch: appconfig-set-get: python");
    check_view_kept(
        &tree,
        CLIENT_REPAIR,
        &cites_report(),
        Some(&report),
        &report,
    )
    .passes("test-client-view");
}

/// From the client-repair contract, a test-client-view failure whose every finding is about its
/// own output exits so that its repair returns to test-client-view; one with any other finding,
/// or a run on the client-error contract, fails as before and its repair goes to
/// expose-controls.
pub(crate) fn client_view_output_findings_repair_the_client_view() {
    let tree = tree("client-view-own");
    let report = fixture("run-client-tests");
    let mut uncited = cites_report();
    uncited["scenarios"][0]["artifact"] = json!("runs/oi/client-view/other.json");
    check_view_kept(&tree, CLIENT_REPAIR, &uncited, Some(&report), &report)
        .repairs_itself("test-client-view: client-report-uncited: appconfig-set-get: ");
    check_view_kept(&tree, CLIENT_ERROR, &uncited, Some(&report), &report)
        .names("test-client-view: client-report-uncited: appconfig-set-get: ");

    let mut failed = report.clone();
    failed["scenarios"][0]["outcome"] = json!("failed");
    failed["scenarios"][0]["detail"] =
        json!("HttpResponseError: (BadRequest) Status: 400. Code: SC1001. Message: Syntax error.");
    let mut mixed = uncited.clone();
    mixed["scenarios"][0]["outcome"] = json!("failed");
    let checked = check_view_kept(&tree, CLIENT_REPAIR, &mixed, Some(&failed), &failed);
    checked.names("test-client-view: scenario-failed: appconfig-set-get: ");
    checked.names("test-client-view: client-report-uncited: appconfig-set-get: ");
}

/// A test-client-view attempt that fails only on its own output, a scenario citing a file other
/// than the kept report, is dispatched again with the findings quoted, and expose-controls isn't
/// dispatched again: the run advances to return-result and completes.
pub(crate) fn client_view_output_failure_returns_to_the_client_view() {
    let tree = tree("client-view-repair");
    stand_in::install_acceptance(&tree);
    let suite = tree.work().join(SUITE).with_extension("toml.stand-in.json");
    let passing = json!({ "exit": 0, "report": fixture("run-client-tests") });
    fs::write(suite, passing.to_string()).unwrap();
    let mut uncited = fixture("test-client-view");
    uncited["scenarios"][0]["artifact"] = json!("runs/app-configuration/client-view/other.json");
    let mut answers = Map::new();
    for step in ["select-package", "expose-controls", "return-result"] {
        answers.insert(step.to_owned(), json!([fixture(step)]));
    }
    answers.insert(
        "test-client-view".to_owned(),
        json!([uncited, fixture("test-client-view")]),
    );
    let (run, orders) = run_official(&tree, "app-configuration", answers);
    let dispatched = |step: &str| -> Vec<&Value> {
        orders
            .iter()
            .filter(|order| order["step"] == step)
            .collect()
    };
    assert_eq!(dispatched("expose-controls").len(), 1, "{orders:?}");
    let views = dispatched("test-client-view");
    assert_eq!(views.len(), 2, "{orders:?}");
    assert_eq!(dispatched("return-result").len(), 1, "{orders:?}");
    let prompt = fs::read_to_string(views[1]["prompt"].as_str().unwrap()).unwrap();
    let finding = "test-client-view: client-report-uncited: appconfig-set-get: \
                   runs/app-configuration/client-view/other.json isn't the report";
    assert!(prompt.contains(finding), "no `{finding}` in:\n{prompt}");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// When the scenario's `runner.versions` reports no version for `case.client.name`,
/// `client-runner-mismatch` names the packages the runner does report, not another client.
pub(crate) fn client_runner_mismatch_names_the_reported_packages() {
    let tree = tree("client-runner-reported");
    let report = fixture("run-client-tests");
    let mut view = cites_report();
    view["scenarios"][0]["case"]["client"]["name"] = json!("python");
    let checked = check_view_kept(&tree, CLIENT_ERROR, &view, Some(&report), &report);
    checked.names(
        "test-client-view: client-runner-mismatch: appconfig-set-get: python 1.7.1, but the \
         runner that ran it reports azure-appconfiguration 1.7.1, not python, and the scope pins \
         azure-appconfiguration 1.7.1",
    );
    assert!(
        !checked.stderr.contains("another client"),
        "{}",
        checked.stderr
    );
}

/// Runs the official integration workflow as run `app-configuration` with the passing fixtures,
/// the client tests reporting acceptance run `stand-in`, and returns how the runner ended and the
/// prompt of its first test-client-view dispatch.
fn client_view_prompt(tree: &Tree) -> (Checked, Vec<Value>, String) {
    stand_in::install_acceptance(tree);
    let suite = tree.work().join(SUITE).with_extension("toml.stand-in.json");
    let passing = json!({ "exit": 0, "report": fixture("run-client-tests") });
    fs::write(suite, passing.to_string()).unwrap();
    let mut answers = Map::new();
    for step in [
        "select-package",
        "expose-controls",
        "test-client-view",
        "return-result",
    ] {
        answers.insert(step.to_owned(), json!([fixture(step)]));
    }
    let (run, orders) = run_official(tree, "app-configuration", answers);
    let order = orders
        .iter()
        .find(|order| order["step"] == "test-client-view")
        .unwrap_or_else(|| panic!("no test-client-view order in {orders:?}"));
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    (run, orders, prompt)
}

/// A run pinned to the client-error contract keeps that contract's test-client-view prompt: it
/// isn't told what `case.client` names or that a repair can return to the client test.
pub(crate) fn client_view_before_the_client_repair_contract_keeps_its_prompt() {
    let tree = tree("client-view-prompt-before");
    let workflow = tree.work().join(WORKFLOW);
    let current = fs::read_to_string(&workflow).unwrap();
    let pinned = current.replace(
        &format!("--contract, \"{REPORT_PATH}\""),
        &format!("--contract, \"{CLIENT_ERROR}\""),
    );
    assert_ne!(pinned, current);
    fs::write(&workflow, pinned).unwrap();
    let (run, _, prompt) = client_view_prompt(&tree);
    let old = "a client that isn't the released client the report's `runner` names for the \
               scenario at its version";
    assert!(prompt.contains(old), "no `{old}` in:\n{prompt}");
    for rule in [
        "`case.client.name` is the `package`",
        "the repair returns to this step",
    ] {
        assert!(!prompt.contains(rule), "`{rule}` in:\n{prompt}");
    }
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// The Microsoft Learn page about the emulator, which a limitation may cite.
const EMULATOR_PAGE: &str =
    "https://learn.microsoft.com/en-us/azure/azure-app-configuration/emulator-overview";

/// The client test citing the kept report with one limitation of `item`, cited by `source`,
/// and, with `block`, the gap flag set and a block that lists that item from that input.
fn limited(item: &str, required: bool, source: &str, block: Option<(&str, &str)>) -> Value {
    let mut view = cites_report();
    view["limitations"] = json!([{
        "item": item,
        "required": required,
        "reason": "The emulator doesn't serve it.",
        "sources": [source],
    }]);
    if let Some((listed, input)) = block {
        view["gap"] = json!(true);
        view["block"] = json!({
            "cause": "No decision settles it.",
            "items": [listed],
            "input": input,
            "clears": "A decision for it.",
        });
    }
    view
}

/// The client test citing the kept report, changed by `change`.
fn changed_view(change: impl FnOnce(&mut Value)) -> Value {
    let mut view = cites_report();
    change(&mut view);
    view
}

/// The finding codes test-client-view's check printed.
fn view_codes(checked: &Checked) -> BTreeSet<String> {
    checked
        .stderr
        .lines()
        .filter_map(|line| line.strip_prefix("test-client-view: "))
        .filter_map(|rest| rest.split_once(": ").map(|(code, _)| code.to_owned()))
        .collect()
}

/// The client tests' decisions, which a limitation's block names.
const DECISIONS: &str = "test-decisions";

/// Client test outputs that each fail, against the fixture report and scope, with exactly the
/// own-output findings listed beside each.
fn own_output_views() -> Vec<(&'static [&'static str], Value)> {
    vec![
        (
            &["client-report-uncited"],
            changed_view(|view| {
                view["scenarios"][0]["artifact"] = json!("runs/oi/client-view/other.json");
            }),
        ),
        (
            &["client-runner-mismatch", "client-unpinned"],
            changed_view(|view| {
                view["scenarios"][0]["case"]["client"]["name"] = json!("python");
            }),
        ),
        (
            &["gap-unfounded"],
            changed_view(|view| {
                view["gap"] = json!(true);
                view["block"] = json!({
                    "cause": "No decision settles it.",
                    "items": ["status"],
                    "input": DECISIONS,
                    "clears": "A decision for it.",
                });
            }),
        ),
        (
            &["gap-unreported"],
            limited("status", true, EMULATOR_PAGE, None),
        ),
        (
            &["block-mismatch"],
            limited("status", true, EMULATOR_PAGE, Some(("open", DECISIONS))),
        ),
        (
            &["block-input"],
            limited(
                "status",
                true,
                EMULATOR_PAGE,
                Some(("status", "package-decisions")),
            ),
        ),
        (
            &["limitation-mismatch"],
            limited(
                "Elsewhere",
                true,
                EMULATOR_PAGE,
                Some(("Elsewhere", DECISIONS)),
            ),
        ),
        (
            &["limitation-uncited"],
            limited("status", false, "https://example.com/status", None),
        ),
        (
            &["limitation-passed"],
            limited(
                "appconfig-list",
                true,
                EMULATOR_PAGE,
                Some(("appconfig-list", DECISIONS)),
            ),
        ),
        (
            &["limitation-covered"],
            limited(
                "GetKeyValues",
                true,
                EMULATOR_PAGE,
                Some(("GetKeyValues", DECISIONS)),
            ),
        ),
        (
            &["digest-mismatch"],
            changed_view(|view| {
                view["digest"] = json!(format!("sha256:{}", "1".repeat(64)));
            }),
        ),
        (
            &["scenario-duplicate"],
            changed_view(|view| {
                let again = view["scenarios"][0].clone();
                view["scenarios"].as_array_mut().unwrap().push(again);
            }),
        ),
        (
            &["scenario-unrequired"],
            changed_view(|view| {
                let covers = view["scenarios"][0]["covers"].as_array_mut().unwrap();
                covers.push(json!("GetKeyValues"));
                view["scenarios"][1]["required"] = json!(false);
            }),
        ),
    ]
}

/// From the client-repair contract, each finding about test-client-view's own output, which a
/// new output corrects without another client run, fails alone with exit status 4, so its
/// repair returns to test-client-view. A client the scope doesn't pin is also one the runner
/// doesn't report at that version, so `client-unpinned` comes with `client-runner-mismatch`. An
/// operation select-package marks unsupported that the output doesn't list as a limitation
/// fails `package-unsupported`, which a new output corrects by listing it.
pub(crate) fn client_view_own_output_findings_each_repair_the_client_view() {
    let tree = tree("client-view-own-each");
    let report = fixture("run-client-tests");
    let scope = fixture("select-scope");
    let mut two_pins = scope.clone();
    two_pins["clients"].as_array_mut().unwrap().push(json!({
        "language": "Python",
        "package": "azure-appconfiguration",
        "version": "1.6.0",
    }));
    let mut failed = report.clone();
    failed["scenarios"][0]["outcome"] = json!("failed");
    failed["scenarios"][0]["detail"] =
        json!("HttpResponseError: (BadRequest) Status: 400. Code: SC1001. Message: Syntax error.");
    let mut cases: Vec<(&[&str], Value, &Value, &Value)> = vec![
        (
            &["client-outcome-mismatch"],
            cites_report(),
            &failed,
            &scope,
        ),
        (
            &["client-runner-mismatch"],
            changed_view(|view| {
                view["scenarios"][0]["case"]["client"]["version"] = json!("1.6.0");
            }),
            &report,
            &two_pins,
        ),
    ];
    for (codes, view) in own_output_views() {
        cases.push((codes, view, &report, &scope));
    }
    for (codes, view, report, scope) in cases {
        let given = [("run-client-tests", report), ("select-scope", scope)];
        let checked = check_view_given(&tree, CLIENT_REPAIR, &view, Some(report), &given);
        let expected: BTreeSet<String> = codes.iter().map(|code| (*code).to_owned()).collect();
        assert_eq!(view_codes(&checked), expected, "{}", checked.stderr);
        assert_eq!(checked.code, Some(4), "{codes:?}: {}", checked.stderr);
    }
    let mut package = fixture("select-package");
    package["operations"].as_array_mut().unwrap().push(json!({
        "name": "status",
        "supported": false,
        "sources": [EMULATOR_PAGE],
    }));
    let given = [
        ("run-client-tests", &report),
        ("select-scope", &scope),
        ("select-package", &package),
    ];
    let checked = check_view_given(&tree, CLIENT_REPAIR, &cites_report(), Some(&report), &given);
    let expected = BTreeSet::from(["package-unsupported".to_owned()]);
    assert_eq!(view_codes(&checked), expected, "{}", checked.stderr);
    assert_eq!(checked.code, Some(4), "{}", checked.stderr);
}

/// From the client-repair contract, a scenario whose runner reports no client the scope pins at
/// its pinned version fails `client-run-unpinned`, which no client test output corrects, so the
/// check exits 1 and the repair goes to expose-controls, whose suite ran the wrong client. Under
/// the client-error contract the finding is `client-runner-mismatch`, as before.
pub(crate) fn client_view_run_of_an_unpinned_client_repairs_the_suite() {
    let tree = tree("client-view-run-unpinned");
    let mut report = fixture("run-client-tests");
    report["scenarios"][0]["runner"]["versions"] = json!({ "azure-appconfiguration": "1.6.0" });
    let view = cites_report();
    let checked = check_view_kept(&tree, CLIENT_REPAIR, &view, Some(&report), &report);
    checked.names(
        "test-client-view: client-run-unpinned: appconfig-set-get: the runner that ran it \
         reports azure-appconfiguration 1.6.0, and the scope pins azure-appconfiguration 1.7.1",
    );
    assert!(
        !checked.stderr.contains("client-runner-mismatch"),
        "{}",
        checked.stderr
    );
    check_view_kept(&tree, CLIENT_ERROR, &view, Some(&report), &report)
        .names("test-client-view: client-runner-mismatch: appconfig-set-get: ");
}

/// From the report-path contract, the runner writes the exact path of the report
/// run-client-tests kept into test-client-view's prompt, `runs/app-configuration/...` for run
/// `app-configuration`, though the report's own `run` is `stand-in`. The prompt says the path is
/// relative to the state directory, that `run-client-tests`' input holds the same report, and
/// never to build the path from the report's `run`. A client test whose every scenario cites
/// that path passes, and the run completes.
pub(crate) fn client_view_prompt_gives_the_kept_report_path() {
    let tree = tree("client-view-report-path");
    let (run, orders, prompt) = client_view_prompt(&tree);
    let path = "runs/app-configuration/client-view/client-tests.json";
    assert!(
        prompt.contains(&format!("`{path}`")),
        "no `{path}` in:\n{prompt}"
    );
    for said in [
        "relative to the state directory, the folder above `runs/`",
        "holds the same report",
        "The report's own `run` is the acceptance run's ID, not this run's folder, so never \
         build the path from it.",
    ] {
        assert!(prompt.contains(said), "no `{said}` in:\n{prompt}");
    }
    for derived in ["runs/<run>", "{run-folder}"] {
        assert!(!prompt.contains(derived), "`{derived}` in:\n{prompt}");
    }
    assert_eq!(fixture("run-client-tests")["run"], "stand-in");
    for scenario in fixture("test-client-view")["scenarios"].as_array().unwrap() {
        assert_eq!(scenario["artifact"], path);
    }
    let views = orders
        .iter()
        .filter(|order| order["step"] == "test-client-view")
        .count();
    assert_eq!(views, 1, "{orders:?}");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// A run pinned to the client-repair contract keeps that contract's test-client-view prompt,
/// which has the agent derive the report's path from `runs/<run>`.
pub(crate) fn client_view_before_the_report_path_contract_derives_it() {
    let tree = tree("client-view-report-path-before");
    let workflow = tree.work().join(WORKFLOW);
    let current = fs::read_to_string(&workflow).unwrap();
    let pinned = current.replace(
        &format!("--contract, \"{REPORT_PATH}\""),
        &format!("--contract, \"{CLIENT_REPAIR}\""),
    );
    fs::write(&workflow, pinned).unwrap();
    let (run, _, prompt) = client_view_prompt(&tree);
    let derived = "kept its report at `runs/<run>/client-view/client-tests.json`";
    assert!(prompt.contains(derived), "no `{derived}` in:\n{prompt}");
    let path = "`runs/app-configuration/client-view/client-tests.json`";
    assert!(!prompt.contains(path), "`{path}` in:\n{prompt}");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// A client test that cites `runs/<report run>/...`, the report's own `run` in place of the run's
/// folder, is refused with the path of the report run-client-tests kept, and the finding says the
/// report's `run` is the acceptance run's ID; the repair returns to test-client-view.
pub(crate) fn client_view_citing_the_acceptance_run_is_refused() {
    let tree = tree("client-view-acceptance-run");
    let report = fixture("run-client-tests");
    let mut view = cites_report();
    for scenario in view["scenarios"].as_array_mut().unwrap() {
        scenario["artifact"] = json!("runs/stand-in/client-view/client-tests.json");
    }
    check_view_kept(&tree, REPORT_PATH, &view, Some(&report), &report).repairs_itself(
        "test-client-view: client-report-uncited: appconfig-set-get: \
         runs/stand-in/client-view/client-tests.json isn't the report run-client-tests kept, \
         runs/oi/client-view/client-tests.json; stand-in is the report's `run`, the acceptance \
         run's ID, not the run's folder",
    );
}

/// A client test that cites a wrong run folder other than the report's own `run` fails
/// `client-report-uncited` with the kept path and no word about the acceptance run.
pub(crate) fn client_view_citing_another_run_has_no_acceptance_hint() {
    let tree = tree("client-view-other-run");
    let report = fixture("run-client-tests");
    let mut view = cites_report();
    for scenario in view["scenarios"].as_array_mut().unwrap() {
        scenario["artifact"] = json!("runs/other/client-view/client-tests.json");
    }
    let checked = check_view_kept(&tree, REPORT_PATH, &view, Some(&report), &report);
    let exact = "test-client-view: client-report-uncited: appconfig-set-get: \
                 runs/other/client-view/client-tests.json isn't the report run-client-tests \
                 kept, runs/oi/client-view/client-tests.json";
    assert!(
        checked.stderr.lines().any(|line| line == exact),
        "no line `{exact}` in:\n{}",
        checked.stderr
    );
    checked.repairs_itself("test-client-view: client-report-uncited: appconfig-set-get: ");
}
