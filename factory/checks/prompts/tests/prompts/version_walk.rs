//! The version-update workflow under the real runner, with stand-ins for agents, the service
//! build its call step runs, and acceptance.
use crate::{
    stand_in,
    support::{Tree, checked},
    version::{RESOLVED_COMMIT, WORKFLOW, changed, fixture, requirement, tree, two_amqp_variants},
    walk::build_runner,
};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

/// The steps the dispatch program answers: the agents and the stand-in service build's step.
const DISPATCHED: &[&str] = &[
    "compare-versions",
    "prepare-candidate",
    RESOLVING,
    "record-coverage",
];

/// The stand-in service build's one step, as the run names it under `resolve-difference`. Its
/// output is the service build's result, which `resolve-difference`'s check checks.
const RESOLVING: &str = "resolve-difference/publish-results";

/// A one-step service build that takes the inputs of the production one and returns the
/// result its dispatch answers.
const SERVICE_BUILD: &str = r#"
name: service-build
inputs: [service, use-case, target-base, versions, references]
required_checks: [scenarios]
start: publish-results
steps:
  - id: publish-results
    kind: agent
    agent: Sage
    inputs: [service, use-case, target-base, versions, references]
    output_schema: schemas/service-result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 60, spending: 10 }
    after_interruption: { mode: rerun }
"#;

/// The suite a service build that resolved the difference wrote for the candidate client.
const RESOLVED_SUITE: &str =
    "tests/acceptance/resource-groups/azure-mgmt-resource-23.3.0/resolved/suite.toml";

/// The image that service build packaged.
const RESOLVED_IMAGE: &str =
    "sha256:2b7e9c4a1d6f3e8b0c5a9d2f7e4b1c8a6d3f0e9b2c5a8d1f4e7b0c3a6d9f2e5b";

/// A run of the version-update workflow in a private tree.
struct Walk {
    tree: Tree,
    runner: PathBuf,
    script: PathBuf,
    inputs: Vec<String>,
}

impl Walk {
    /// Agents answer with each step's fixture unless `answers` lists other outputs for it.
    fn new(test: &str, answers: &[(&str, Vec<Value>)]) -> Self {
        let tree = tree(test);
        let service_build = tree.work().join("factory/workflows/service-build.yaml");
        fs::write(service_build, SERVICE_BUILD).unwrap();
        let runner = build_runner();
        stand_in::install_acceptance(&tree);
        let mut script = Map::new();
        for step in DISPATCHED {
            let given = answers.iter().find(|(name, _)| name == step);
            let name = if *step == RESOLVING {
                "resolve-difference"
            } else {
                step
            };
            let outputs = given.map_or_else(|| vec![fixture(name)], |(_, outputs)| outputs.clone());
            script.insert((*step).to_owned(), Value::Array(outputs));
        }
        let script = tree.write("answers", &Value::Object(script));
        let mut inputs = Vec::new();
        for (name, text) in [
            ("service", "Azure Resource Manager resource groups\n"),
            ("target-base", "main\n"),
        ] {
            let path = tree.root.join("files").join(format!("{name}.txt"));
            fs::write(&path, text).unwrap();
            inputs.push(format!("{name}={}", path.display()));
        }
        for name in ["candidate", "tested", "references"] {
            let path = tree.write(&format!("given-{name}"), &fixture(name));
            inputs.push(format!("{name}={}", path.display()));
        }
        Self {
            tree,
            runner,
            script,
            inputs,
        }
    }

    /// Scripts the acceptance stand-in for `suite`: it exits with `exit` and reports `report`.
    fn suite(&self, suite: &str, exit: u8, report: &Value) {
        let path = self.tree.work().join(suite);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "# The required scenarios for azure-mgmt-resource 23.3.0.\n",
        )
        .unwrap();
        let script = json!({ "exit": exit, "report": report });
        fs::write(
            path.with_extension("toml.stand-in.json"),
            script.to_string(),
        )
        .unwrap();
    }

    fn run(&self, run: &str) -> Output {
        let state = self.tree.root.join("state");
        let mut command = Command::new(&self.runner);
        self.tree.environment(&mut command);
        command
            .env("HOME", &self.tree.root)
            .env("USERPROFILE", &self.tree.root)
            .env_remove("FACTORY_RUNNER_MINUTE")
            .current_dir(self.tree.work())
            .stdin(Stdio::null())
            .arg("run")
            .arg("--state")
            .arg(&state)
            .args(["--run", run, "--workflow", WORKFLOW, "--budget", "1000"])
            .arg("--workdir")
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

/// A candidate with no behavior change runs its required scenarios with the released 23.3.0
/// client against the packaged product and records support beside the tested version.
pub(crate) fn unchanged_candidate_records_support() {
    let walk = Walk::new("version-walk-same", &[]);
    let prepared = fixture("prepare-candidate");
    let suite = prepared["package"]["suite"].as_str().unwrap();
    walk.suite(suite, 0, &fixture("exercise-candidate"));
    let out = checked(&walk.run("rg-v1"));
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("run `rg-v1` is complete"),
        "{}",
        out.stdout
    );
    assert_eq!(
        walk.steps(),
        ["compare-versions", "prepare-candidate", "record-coverage"]
    );
    let record = &walk.orders()[2];
    let compare = fs::read_to_string(walk.orders()[0]["prompt"].as_str().unwrap()).unwrap();
    assert!(compare.contains("Find the candidate clients"), "{compare}");
    assert!(compare.contains("`resolve-transport-missing`"), "{compare}");
    assert!(
        !compare.contains("Leave out `tested.transports`"),
        "{compare}"
    );
    let prompt = fs::read_to_string(record["prompt"].as_str().unwrap()).unwrap();
    assert!(!prompt.contains("{input:"), "unexpanded input in {record}");
    let inputs = record["inputs"].as_object().unwrap();
    let report: Value =
        serde_json::from_slice(&fs::read(inputs["exercise-candidate"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["product"], prepared["package"]["image"]);
    assert_eq!(
        report["clients"][0]["versions"]["azure-mgmt-resource"],
        "23.3.0"
    );
}

/// A candidate run that fails returns to the comparison, which finds the behavior change and
/// calls the service build for the candidate versions. The runner runs the service build's step
/// in the same run, with the use case and versions it derives from the comparison's resolve
/// section, and checks the returned result with `resolve-difference`'s check. The rebuilt
/// product then passes and the coverage records the resolved commit.
pub(crate) fn failed_candidate_resolves_through_the_service_build() {
    let failing = fixture("prepare-candidate");
    let mut rebuilt = failing.clone();
    rebuilt["commit"] = json!(RESOLVED_COMMIT);
    rebuilt["package"]["image"] = json!(RESOLVED_IMAGE);
    rebuilt["package"]["suite"] = json!(RESOLVED_SUITE);
    let mut record = fixture("record-coverage");
    record["commit"] = json!(RESOLVED_COMMIT);
    record["matrix"][1]["commit"] = json!(RESOLVED_COMMIT);
    let answers = [
        (
            "compare-versions",
            vec![fixture("compare-versions"), changed()],
        ),
        ("prepare-candidate", vec![failing.clone(), rebuilt.clone()]),
        ("record-coverage", vec![record]),
    ];
    let walk = Walk::new("version-walk-resolve", &answers);
    let mut rejected = fixture("exercise-candidate");
    rejected["scenarios"][4]["outcome"] = json!("failed");
    rejected["scenarios"][4]["detail"] =
        json!("begin_delete(...).result() didn't reach a terminal state");
    rejected["passed"] = json!(4);
    rejected["failed"] = json!(1);
    rejected["accepted"] = json!(false);
    rejected["reasons"] = json!(["required scenario rg-delete failed"]);
    walk.suite(failing["package"]["suite"].as_str().unwrap(), 1, &rejected);
    walk.suite(RESOLVED_SUITE, 0, &fixture("exercise-candidate"));
    let out = checked(&walk.run("rg-v2"));
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(
        walk.steps(),
        [
            "compare-versions",
            "prepare-candidate",
            "compare-versions",
            RESOLVING,
            "prepare-candidate",
            "record-coverage",
        ]
    );
    let resolve = &walk.orders()[3];
    let inputs = resolve["inputs"].as_object().unwrap();
    let names: Vec<&str> = inputs.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "references",
            "service",
            "target-base",
            "use-case",
            "versions"
        ],
        "{resolve}"
    );
    let read = |name: &str| fs::read_to_string(inputs[name].as_str().unwrap()).unwrap();
    let wanted = changed();
    assert_eq!(
        read("use-case"),
        wanted["resolve"]["use_case"].as_str().unwrap()
    );
    let versions: Value = serde_json::from_str(&read("versions")).unwrap();
    assert_eq!(versions, wanted["resolve"]["versions"]);
    let record = &walk.orders()[5];
    let report = record["inputs"]["exercise-candidate"].as_str().unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(report["product"], rebuilt["package"]["image"]);
    assert_eq!(report["accepted"], true);
}

/// The workflow's own exercise-candidate validation accepts a candidate run whose traced case
/// lists each API version its request sends, one of them the candidate's, so the run records
/// support without returning to the comparison.
pub(crate) fn listed_candidate_api_version_records_support() {
    let walk = Walk::new("version-walk-listed", &[]);
    let suite = fixture("prepare-candidate")["package"]["suite"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut report = fixture("exercise-candidate");
    report["trace"]["rg-delete"]["api_version"] = json!("2022-09-01, 2024-11-01");
    walk.suite(&suite, 0, &report);
    let out = checked(&walk.run("rg-v4"));
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(
        walk.steps(),
        ["compare-versions", "prepare-candidate", "record-coverage"]
    );
}

/// A service build that returns a gap instead of a tested change stops the update at
/// `resolve-difference`, whose check passes the gap, before any coverage is recorded.
pub(crate) fn resolution_gap_blocks_the_update() {
    let mut gap = fixture("resolve-difference");
    gap["gap"] = json!(true);
    gap["passed"] = json!(4);
    gap["gaps"] = json!([
        "No recorded Azure session shows ResourceGroups_Delete's 202 at api-version 2024-11-01, and no reference run is authorized, so the changed expectation can't be validated."
    ]);
    let answers = [
        ("compare-versions", vec![changed()]),
        (RESOLVING, vec![gap]),
    ];
    let walk = Walk::new("version-walk-gap", &answers);
    let out = checked(&walk.run("rg-v3"));
    assert_eq!(out.code, Some(3), "{}", out.stderr);
    let blocked: Value = serde_json::from_str(out.stdout.trim()).unwrap();
    assert_eq!(blocked["blocked"]["step"], "resolve-difference");
    assert_eq!(walk.steps(), ["compare-versions", RESOLVING]);
}

/// A comparison whose use case states the AMQP variant on 5671 but not the one on 443 goes back
/// to the comparison, so the service build the update calls receives a requirement for each in
/// the use case the runner derives from the comparison.
pub(crate) fn child_receives_every_port_variant() {
    let both = two_amqp_variants();
    let changes = both["changes"].as_array().unwrap();
    let (first, second) = (
        requirement(&changes[changes.len() - 2]),
        requirement(&changes[changes.len() - 1]),
    );
    let stated = |items: &[&str]| {
        let mut comparison = both.clone();
        let use_case = format!(
            "{}\n{}",
            comparison["resolve"]["use_case"].as_str().unwrap(),
            items.concat()
        );
        comparison["resolve"]["use_case"] = json!(use_case);
        comparison
    };
    let mut gap = fixture("resolve-difference");
    gap["gap"] = json!(true);
    gap["passed"] = json!(4);
    gap["gaps"] = json!(["No recorded Azure session shows the AMQP transport."]);
    let answers = [
        (
            "compare-versions",
            vec![stated(&[&first]), stated(&[&first, &second])],
        ),
        (RESOLVING, vec![gap]),
    ];
    let walk = Walk::new("version-walk-ports", &answers);
    let out = checked(&walk.run("rg-v4"));
    assert_eq!(out.code, Some(3), "{}", out.stderr);
    assert_eq!(
        walk.steps(),
        ["compare-versions", "compare-versions", RESOLVING]
    );
    let resolve = &walk.orders()[2];
    let given = resolve["inputs"]["use-case"].as_str().unwrap();
    let use_case = fs::read_to_string(given).unwrap();
    for item in [&first, &second] {
        assert!(use_case.contains(item.trim()), "{item} missing: {use_case}");
    }
}

/// A run pinned to the contract 3 workflow, which passes the comparison the same inputs as the
/// current one, dispatches the comparison prompt without the transport inventory instructions,
/// and tells the agent to leave out the inventories the current schema lists as required.
pub(crate) fn pinned_comparison_skips_the_inventory() {
    let mut comparison = fixture("compare-versions");
    for side in ["tested", "candidate"] {
        comparison[side]
            .as_object_mut()
            .unwrap()
            .remove("transports");
    }
    let walk = Walk::new(
        "version-walk-pinned",
        &[("compare-versions", vec![comparison])],
    );
    let workflow = walk.tree.work().join(WORKFLOW);
    let current = fs::read_to_string(&workflow).unwrap();
    let at = current.find("--contract, \"").unwrap() + "--contract, \"".len();
    let contract = &current[at..at + current[at..].find('"').unwrap()];
    let pinned = current.replace(&format!("--contract, \"{contract}\""), "--contract, \"3\"");
    assert_ne!(pinned, current);
    fs::write(&workflow, &pinned).unwrap();
    let prepared = fixture("prepare-candidate");
    walk.suite(
        prepared["package"]["suite"].as_str().unwrap(),
        0,
        &fixture("exercise-candidate"),
    );
    let out = checked(&walk.run("rg-v3-pinned"));
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    let compare = &walk.orders()[0];
    assert_eq!(compare["step"], "compare-versions");
    let prompt = fs::read_to_string(compare["prompt"].as_str().unwrap()).unwrap();
    assert!(!prompt.contains("{input:"), "{prompt}");
    assert!(!prompt.contains("{contract"), "{prompt}");
    assert!(!prompt.contains("Find the candidate clients"), "{prompt}");
    assert!(!prompt.contains("`resolve-transport-missing`"), "{prompt}");
    assert!(
        prompt.contains("Leave out `tested.transports` and `candidate.transports`"),
        "{prompt}"
    );
    assert!(prompt.contains("Copy the tested API versions"), "{prompt}");
}
