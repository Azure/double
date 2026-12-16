//! The build changes only the files its service occupies, as `docs/services/services.yaml` lists
//! them, and the shared files the workflow's build-the-fake validation passes as `--shared`. The
//! output a real Microsoft Graph build returned is replayed against a Git repository whose
//! commit changes the same paths that build's commit changed.
use crate::support::{Checked, Tree, WORKFLOW, repo};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Command, Stdio},
};
use yaml_rust2::YamlLoader;

/// The paths the recorded Graph build's commit changed.
const CHANGED: &[&str] = &[
    "Cargo.lock",
    "crates/azure-double/Cargo.toml",
    "crates/azure-double/src/cli/start.rs",
    "crates/azure-double/src/graph.rs",
    "crates/azure-double/src/graph/auth.rs",
    "crates/azure-double/src/graph/membership.rs",
    "crates/azure-double/src/graph/query.rs",
    "crates/azure-double/src/main.rs",
    "crates/azure-double/src/server/respond.rs",
    "crates/azure-double/src/server/routes.rs",
    "docs/architecture.md",
    "docs/services/graph/routes.md",
    "docs/overview.md",
    "tests/acceptance/graph/Fixture.cs",
    "tests/acceptance/graph/Graph.Acceptance.csproj",
    "tests/acceptance/graph/Program.cs",
];

/// The changed paths that belong to neither Microsoft Graph nor the shared list.
const NOT_OWNED: &[&str] = &[
    "crates/azure-double/src/cli/start.rs",
    "crates/azure-double/src/server/respond.rs",
    "crates/azure-double/src/server/routes.rs",
    "docs/architecture.md",
    "docs/overview.md",
];

/// The build-the-fake output the Graph run returned, with the container paths in its test notes
/// written relative to the repository.
fn recorded() -> Value {
    let file =
        repo().join("factory/fixtures/prompts/service-build/recorded/graph-build-the-fake.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// Scenarios that lock each scenario the build implemented and leave the rest unlocked, for
/// the service the run builds.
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
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Commits everything in `dir` and returns the commit's full ID.
fn commit(dir: &Path, message: &str) -> String {
    git(dir, &["add", "--all"]);
    git(
        dir,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    git(dir, &["rev-parse", "HEAD"])
}

/// Makes the tree's copy a Git repository whose base commit holds every changed path, then
/// commits a change to each of `paths`. Returns the base and the change.
fn history(tree: &Tree, paths: &[&str]) -> (String, String) {
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    for path in CHANGED {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "before\n").unwrap();
    }
    let base = commit(&work, "Base");
    for path in paths {
        fs::write(work.join(path), "after\n").unwrap();
    }
    (base, commit(&work, "Build"))
}

/// The arguments of the workflow's build-the-fake validation command, after the program.
fn validation(tree: &Tree) -> Vec<String> {
    let text = fs::read_to_string(tree.work().join(WORKFLOW)).unwrap();
    let docs = YamlLoader::load_from_str(&text).unwrap();
    let step = docs[0]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("build-the-fake"))
        .unwrap()
        .clone();
    step["validation"]
        .as_vec()
        .unwrap()
        .iter()
        .skip(1)
        .map(|arg| arg.as_str().unwrap().to_owned())
        .collect()
}

/// The contract the workflow passes to the build-the-fake check.
fn current(tree: &Tree) -> String {
    let args = validation(tree);
    let at = args.iter().position(|arg| arg == "--contract").unwrap();
    args[at + 1].clone()
}

/// A location discovery read, cited by each scenario the recorded build left unimplemented.
const READ: &str = "https://learn.microsoft.com/en-us/graph/api/overview?view=graph-rest-1.0";

/// Runs the workflow's own build-the-fake validation command on `build`, with `contract` in
/// place of the contract the workflow passes.
fn validate(tree: &Tree, build: &Value, contract: &str) -> Checked {
    let mut build = build.clone();
    for entry in build["scenarios"].as_array_mut().unwrap() {
        if entry["status"] == "not-implemented" {
            entry["sources"] = json!([READ]);
        }
    }
    let output = tree.write("build-the-fake", &build);
    let scenarios = tree.write("input-write-and-validate-scenarios", &scenarios_for(&build));
    let discovery = tree.write("input-discover-behavior", &json!({ "read": [READ] }));
    let mut args: Vec<String> = validation(tree)
        .into_iter()
        .map(|arg| match arg.as_str() {
            "{output}" => output.display().to_string(),
            "{input:write-and-validate-scenarios}" => scenarios.display().to_string(),
            "{input:discover-behavior}" => discovery.display().to_string(),
            _ => arg,
        })
        .collect();
    let at = args.iter().position(|arg| arg == "--contract").unwrap();
    contract.clone_into(&mut args[at + 1]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}
/// The recorded Graph build changed platform files beside its own: each one outside Graph's
/// registered paths and the workflow's shared list is a defect, and nothing else is.
pub(crate) fn build_changes_only_its_service_files() {
    let tree = Tree::new("owned-recorded");
    let (base, head) = history(&tree, CHANGED);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let checked = validate(&tree, &build, &current(&tree));
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let found: BTreeSet<&str> = checked.stderr.lines().collect();
    let wanted: BTreeSet<String> = NOT_OWNED
        .iter()
        .map(|path| format!("build-the-fake: path-not-owned: {path}"))
        .collect();
    let wanted: BTreeSet<&str> = wanted.iter().map(String::as_str).collect();
    assert_eq!(found, wanted);
}

/// A build whose commit changes only Graph's own files and the shared files passes.
pub(crate) fn build_within_its_service_files_passes() {
    let tree = Tree::new("owned-within");
    let within: Vec<&str> = CHANGED
        .iter()
        .copied()
        .filter(|path| !NOT_OWNED.contains(path))
        .collect();
    let (base, head) = history(&tree, &within);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    validate(&tree, &build, &current(&tree)).passes("build-the-fake");
}

/// A run on a contract from before `base` returns no base, and its changed files aren't checked.
pub(crate) fn earlier_contract_skips_the_path_check() {
    let tree = Tree::new("owned-earlier");
    let (_, head) = history(&tree, CHANGED);
    let mut build = recorded();
    build["commit"] = json!(head);
    validate(&tree, &build, "2").passes("build-the-fake");
}
