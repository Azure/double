//! The `check-branch` step holds the whole branch of a service build, from the target base to
//! `HEAD`, to the rules for which files a service build may change, and reports the changes to
//! files other services use. Each test runs the production step's command, then its check, on a
//! real Git history.
use crate::{
    owned::{commit, git},
    register::{SERVICE as NEW_SERVICE, register, registered, workspace},
    support::{Checked, Tree, WORKFLOW},
};
use serde_json::{Value, json};
use std::{fs, path::Path};
use yaml_rust2::YamlLoader;

/// A service the registry serves as `arm`, whose provider crate is `azure-double-arm`.
const SERVICE: &str = "Azure Resource Manager resource groups";
const OWN: &str = "crates/azure-double/src/arm/groups.rs";
const OTHER: &str = "crates/azure-double/src/graph.rs";
const SHARED: &str = "crates/azure-double/src/main.rs";
const GUIDE: &str = "docs/start-azure-double.md";

const SERVICES_PAGE: &str = "# Services

## Emulated Services

| Service | Status |
|---|---|
| Azure Resource Manager | Not implemented |
| Microsoft Graph | Partially implemented |

## API Coverage

<!-- coverage:start -->
| Service | Implemented |
<!-- coverage:end -->
";

const GUIDE_PAGE: &str = "# Start

Azure Resource Manager serves no route yet.

Microsoft Graph serves directory reads.
";

fn write(work: &Path, path: &str, contents: &str) {
    let file = work.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

const ARCHITECTURE: &str = "docs/architecture.md";

const ARCHITECTURE_PAGE: &str = "# Architecture

## Workspace

<!-- crates:start -->
| Crate | Purpose |
|---|---|
| `azure-double` | The emulator. |
<!-- crates:end -->

Azure Double is one program.
";

/// The crate table's page with a row for `name`.
fn listing(name: &str) -> String {
    ARCHITECTURE_PAGE.replace(
        "| The emulator. |\n",
        &format!("| The emulator. |\n| `{name}` | Serves one service. |\n"),
    )
}

/// A repository holding the check's files, an existing service and shared files, at the commit
/// the target base names.
fn repository(test: &str) -> (Tree, String) {
    let tree = Tree::new(test);
    let work = tree.work();
    write(&work, ARCHITECTURE, ARCHITECTURE_PAGE);
    write(&work, OTHER, "// Graph\n");
    write(&work, SHARED, "fn main() {}\n// last\n");
    write(&work, "docs/services.md", SERVICES_PAGE);
    write(&work, GUIDE, GUIDE_PAGE);
    write(
        &work,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/azure-double\"]\n",
    );
    git(&work, &["init", "--quiet"]);
    let base = commit(&work, "Target base");
    (tree, base)
}

/// Commits `contents` as `path` and returns the commit.
fn change(tree: &Tree, path: &str, contents: &str) -> String {
    write(&tree.work(), path, contents);
    commit(&tree.work(), path)
}

/// The production step's `key` list after its program, with each placeholder replaced: an
/// input by a file that holds it, or `none` when the run gave it none.
fn args(tree: &Tree, key: &str, inputs: &[(&str, Value)], output: &Path) -> Vec<String> {
    let text = fs::read_to_string(tree.work().join(WORKFLOW)).unwrap();
    let docs = YamlLoader::load_from_str(&text).unwrap();
    let step = docs[0]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("check-branch"))
        .expect("the service-build workflow has a check-branch step")
        .clone();
    step[key]
        .as_vec()
        .unwrap()
        .iter()
        .skip(1)
        .map(|arg| {
            let arg = arg.as_str().unwrap();
            if arg == "{output}" {
                return output.display().to_string();
            }
            let Some(name) = arg
                .strip_prefix("{input:")
                .and_then(|rest| rest.strip_suffix('}'))
            else {
                return arg.to_owned();
            };
            match inputs.iter().find(|(given, _)| *given == name) {
                Some((_, Value::String(text))) => tree.write_text(name, text),
                Some((_, value)) => tree.write(&format!("input-{name}"), value),
                None => return "none".to_owned(),
            }
            .display()
            .to_string()
        })
        .collect()
}

fn run(tree: &Tree, args: &[String]) -> Checked {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// The inputs of a run for `service` from the target base `base`, whose docs step wrote the
/// service's page.
pub(crate) fn inputs(service: &str, base: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("target-base", json!(format!("{base}\nnotes\n"))),
        (
            "select-scope",
            json!({ "service": service, "operations": [], "clients": [] }),
        ),
        (
            "write-and-validate-scenarios",
            json!({ "service": service, "scenarios": [] }),
        ),
        (
            "build-the-fake",
            json!({ "scenarios": [{ "status": "implemented" }] }),
        ),
        (
            "write-service-docs",
            json!({ "doc": "docs/services/arm/README.md" }),
        ),
    ]
}

/// Runs the step's command and then its check on what the command printed.
pub(crate) fn check_branch(tree: &Tree, inputs: &[(&str, Value)]) -> (Value, Checked) {
    let none = Path::new("unused");
    let ran = run(tree, &args(tree, "command", inputs, none));
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let output: Value = serde_json::from_str(&ran.stdout).unwrap();
    let file = tree.write("check-branch", &output);
    let checked = run(tree, &args(tree, "validation", inputs, &file));
    (output, checked)
}

/// A file outside the service's lane, committed after the build, fails the step.
pub(crate) fn a_later_change_outside_the_service_fails_the_branch() {
    let (tree, base) = repository("branch-outside");
    change(&tree, OWN, "// groups\n");
    change(&tree, "docs/services/arm/README.md", "# Resource Manager\n");
    let (output, checked) = check_branch(&tree, &inputs(SERVICE, &base));
    checked.passes("check-branch");
    assert_eq!(output["base"], base.as_str());
    let head = change(&tree, OTHER, "// Graph, edited by the docs step\n");
    let (output, checked) = check_branch(&tree, &inputs(SERVICE, &base));
    assert_eq!(output["commit"], head.as_str());
    checked.names(&format!("check-branch: path-not-owned: {OTHER}"));
}

/// Commits a new protocol crate, its protocol registry entry, and `manifest` as the workspace
/// manifest, and returns the build-protocol-crates input that reports it.
fn protocol(tree: &Tree, manifest: &str) -> (&'static str, Value) {
    let work = tree.work();
    write(&work, "crates/azure-double-mqtt/src/lib.rs", "//\n");
    let mut registry = fs::read_to_string(work.join("factory/protocols.yaml")).unwrap();
    registry.push_str(
        "  - name: mqtt\n    runtime: server\n    requires: [listener]\n    \
         implementation: crates/azure-double-mqtt\n",
    );
    write(&work, "factory/protocols.yaml", &registry);
    let commit = change(tree, "Cargo.toml", manifest);
    let report =
        json!({ "commit": commit, "protocols": [{ "protocol": "mqtt", "origin": "new" }] });
    ("build-protocol-crates", report)
}

const ENROLLED: &str =
    "[workspace]\nmembers = [\"crates/azure-double\", \"crates/azure-double-mqtt\"]\n";

/// A large change to a shared file passes, and the output gives its line counts. The service's
/// own files and new protocol crate aren't listed.
pub(crate) fn a_large_shared_branch_change_is_a_warning() {
    let (tree, base) = repository("branch-shared");
    let report = protocol(&tree, ENROLLED);
    change(&tree, OWN, "// groups\n");
    change(
        &tree,
        SHARED,
        &("fn main() {}\n".to_owned() + &"//\n".repeat(600)),
    );
    let mut inputs = inputs(SERVICE, &base);
    inputs.push(report);
    let (output, checked) = check_branch(&tree, &inputs);
    checked.passes("check-branch");
    assert_eq!(
        output["warnings"],
        json!([
            { "path": "Cargo.toml", "added": 1, "removed": 1 },
            { "path": SHARED, "added": 600, "removed": 1 },
            { "path": "factory/protocols.yaml", "added": 4, "removed": 0 },
        ])
    );
    let mut altered = output;
    altered["warnings"] = json!([]);
    let file = tree.write("check-branch", &altered);
    run(&tree, &args(&tree, "validation", &inputs, &file)).names("check-branch: warnings-differ:");
}

/// Both the command and the check refuse a worktree with uncommitted files.
pub(crate) fn a_dirty_branch_is_refused() {
    let (tree, base) = repository("branch-dirty");
    change(&tree, OWN, "// groups\n");
    let inputs = inputs(SERVICE, &base);
    let (output, checked) = check_branch(&tree, &inputs);
    checked.passes("check-branch");
    write(&tree.work(), "notes.txt", "uncommitted\n");
    let ran = run(&tree, &args(&tree, "command", &inputs, Path::new("unused")));
    assert_eq!(ran.code, Some(2), "{}", ran.stderr);
    assert!(ran.stderr.contains("uncommitted"), "{}", ran.stderr);
    let file = tree.write("check-branch", &output);
    run(&tree, &args(&tree, "validation", &inputs, &file)).names("check-branch: worktree-dirty:");
}

/// The docs step's row in the services page and its guide lines about the service pass;
/// another service's row or guide line doesn't.
pub(crate) fn the_branch_holds_docs_to_their_row_and_guide_lines() {
    let (tree, base) = repository("branch-docs");
    let row = SERVICES_PAGE
        .replace(
            "| Azure Resource Manager | Not implemented |",
            "| [Azure Resource Manager](services/arm/README.md) | Partially implemented |",
        )
        .replace(
            "| Service | Implemented |\n<!--",
            "| Service | Count |\n<!--",
        );
    change(&tree, "docs/services.md", &row);
    let guide = GUIDE_PAGE.replace("serves no route yet", "serves resource groups");
    change(&tree, GUIDE, &guide);
    let inputs = inputs(SERVICE, &base);
    check_branch(&tree, &inputs).1.passes("check-branch");
    change(
        &tree,
        "docs/services.md",
        &row.replace("Partially implemented |\n\n", "Implemented |\n\n"),
    );
    change(&tree, GUIDE, &guide.replace("directory reads", "all reads"));
    let (_, checked) = check_branch(&tree, &inputs);
    checked.names("check-branch: table-not-owned:");
    checked.names(&format!("check-branch: guide-edit-outside: {GUIDE}:5"));
}

/// A new service's registration files pass over the whole branch.
pub(crate) fn a_new_services_registration_passes_the_branch() {
    let (tree, base) = workspace("branch-registration");
    let registration = registered(&register(&tree, NEW_SERVICE, &base));
    change(
        &tree,
        "crates/azure-double-contoso-widgets/src/store.rs",
        "//\n",
    );
    let mut inputs = inputs(NEW_SERVICE, &base);
    inputs.push(("register-service", registration));
    check_branch(&tree, &inputs).1.passes("check-branch");
}

/// The registration's commit, after the target base, declares the provider crate and holds the
/// new registry entry, so the branch may change that crate. A file outside the lane beside it is
/// refused, and so is a later edit to another service's registry entry.
pub(crate) fn a_registration_after_the_base_admits_only_its_crate() {
    let (tree, base) = workspace("branch-registration-beside");
    let registration = registered(&register(&tree, NEW_SERVICE, &base));
    assert_ne!(registration["commit"], base.as_str());
    let outside = "crates/azure-double/src/server/routes.rs";
    change(
        &tree,
        "crates/azure-double-contoso-widgets/src/store.rs",
        "//\n",
    );
    change(&tree, outside, "// routes\n");
    let mut inputs = inputs(NEW_SERVICE, &base);
    inputs.push(("register-service", registration));
    let refused = |tree: &Tree| -> Vec<String> {
        let (_, checked) = check_branch(tree, &inputs);
        checked
            .stderr
            .lines()
            .filter(|line| line.starts_with("check-branch: "))
            .map(str::to_owned)
            .collect()
    };
    let path = format!("check-branch: path-not-owned: {outside}");
    assert_eq!(refused(&tree), std::slice::from_ref(&path));

    let services = "docs/services/services.yaml";
    let registry = fs::read_to_string(tree.work().join(services)).unwrap();
    let edited = registry.replacen(
        "      - tests/acceptance/graph/**\n",
        "      - tests/acceptance/graph/**\n      - tests/acceptance/graph-more/**\n",
        1,
    );
    assert_ne!(edited, registry);
    change(&tree, services, &edited);
    let pin = format!(
        "check-branch: pin-not-owned: {services}: the build changes more than the `spec` pin of \
         contoso-widgets"
    );
    assert_eq!(refused(&tree), [path, pin]);
}

/// The crate table's row for a new provider crate passes.
pub(crate) fn a_new_services_crate_row_passes_the_branch() {
    let (tree, _) = workspace("branch-provider-row");
    write(&tree.work(), ARCHITECTURE, ARCHITECTURE_PAGE);
    let base = commit(&tree.work(), "Crate table");
    let registration = registered(&register(&tree, NEW_SERVICE, &base));
    change(
        &tree,
        ARCHITECTURE,
        &listing("azure-double-contoso-widgets"),
    );
    let mut inputs = inputs(NEW_SERVICE, &base);
    inputs.push(("register-service", registration));
    check_branch(&tree, &inputs).1.passes("check-branch");
}

/// The crate table's row for a new protocol crate passes, and the rest of that page stays the
/// docs step's to change only about the service.
pub(crate) fn a_new_protocol_crates_row_passes_the_branch() {
    let (tree, base) = repository("branch-protocol-row");
    let report = protocol(&tree, ENROLLED);
    let page = listing("azure-double-mqtt");
    change(&tree, ARCHITECTURE, &page);
    let mut inputs = inputs(SERVICE, &base);
    inputs.push(report);
    check_branch(&tree, &inputs).1.passes("check-branch");
    change(
        &tree,
        ARCHITECTURE,
        &page.replace("one program", "two programs"),
    );
    check_branch(&tree, &inputs).1.names(&format!(
        "check-branch: guide-edit-outside: {ARCHITECTURE}:11"
    ));
}

/// Under `both`, the ownership, services page, guide and manifest rules start at the
/// integration's commit, so a later step may change the files the integration changed.
pub(crate) fn a_both_branch_is_compared_from_the_integration() {
    let (tree, base) = repository("branch-integrated-docs");
    let page = SERVICES_PAGE.replace("Partially implemented", "Implemented");
    write(&tree.work(), "docs/services.md", &page);
    let guide = GUIDE_PAGE.replace("directory reads", "directory writes");
    write(&tree.work(), GUIDE, &guide);
    let manifest = "[workspace]\nmembers = [\"crates/azure-double\"]\nresolver = \"2\"\n";
    let integrated = change(&tree, "Cargo.toml", manifest);
    let report = protocol(&tree, &format!("{ENROLLED}resolver = \"2\"\n"));
    change(
        &tree,
        "docs/services.md",
        &page.replace(
            "| Azure Resource Manager | Not implemented |",
            "| Azure Resource Manager | Partially implemented |",
        ),
    );
    change(
        &tree,
        GUIDE,
        &guide.replace("serves no route yet", "serves resource groups"),
    );
    let mut inputs = inputs(SERVICE, &base);
    inputs.push(("integrate-before-double", json!({ "commit": integrated })));
    inputs.push(report);
    check_branch(&tree, &inputs).1.passes("check-branch");
}

/// The check refuses an output whose base, commit, or service isn't the branch's.
pub(crate) fn the_branch_check_holds_the_output_to_the_branch() {
    let (tree, base) = repository("branch-altered");
    change(&tree, OWN, "// groups\n");
    let inputs = inputs(SERVICE, &base);
    let (output, checked) = check_branch(&tree, &inputs);
    checked.passes("check-branch");
    for (key, code) in [
        ("base", "base-mismatch"),
        ("commit", "commit-mismatch"),
        ("service", "service-mismatch"),
    ] {
        let mut altered = output.clone();
        altered[key] = json!("0000000000000000000000000000000000000000");
        let file = tree.write("check-branch", &altered);
        run(&tree, &args(&tree, "validation", &inputs, &file))
            .names(&format!("check-branch: {code}:"));
    }
}

/// The check needs the target base and the scenarios, and a service the registry serves.
pub(crate) fn the_branch_check_needs_its_inputs_and_service() {
    let (tree, base) = repository("branch-inputs");
    change(&tree, OWN, "// groups\n");
    let all = inputs(SERVICE, &base);
    let (output, checked) = check_branch(&tree, &all);
    checked.passes("check-branch");
    let file = tree.write("check-branch", &output);
    for missing in ["target-base", "write-and-validate-scenarios"] {
        let mut inputs = all.clone();
        inputs.retain(|(name, _)| *name != missing);
        run(&tree, &args(&tree, "validation", &inputs, &file))
            .names(&format!("check-branch: input-missing: {missing}"));
    }
    let unknown = inputs("Azure Nothing", &base);
    run(&tree, &args(&tree, "validation", &unknown, &file))
        .names("check-branch: service-unregistered: Azure Nothing");
}

/// A branch without the registration's commit, a workspace setting a new protocol crate doesn't
/// need, and another service's registry entry each fail.
pub(crate) fn the_branch_holds_registration_manifest_and_pins() {
    let (tree, base) = repository("branch-rules");
    let lost = change(&tree, OWN, "// registered\n");
    git(&tree.work(), &["reset", "--quiet", "--hard", &base]);
    let report = protocol(&tree, &format!("{ENROLLED}resolver = \"2\"\n"));
    let registry = fs::read_to_string(tree.work().join("docs/services/services.yaml")).unwrap();
    let edited = registry.replacen(
        "      - tests/acceptance/graph/**\n",
        "      - tests/acceptance/graph/**\n      - tests/acceptance/graph-more/**\n",
        1,
    );
    assert_ne!(edited, registry);
    change(&tree, "docs/services/services.yaml", &edited);
    let mut inputs = inputs(SERVICE, &base);
    inputs.push(("register-service", json!({ "commit": lost })));
    inputs.push(report);
    let (_, checked) = check_branch(&tree, &inputs);
    checked.names("check-branch: registration-dropped:");
    checked.names("check-branch: workspace-manifest-changed:");
    checked.names("check-branch: pin-not-owned:");
}

/// Under `both`, the files the official integration committed pass until a later step changes
/// them.
pub(crate) fn integration_files_pass_the_branch_until_changed_again() {
    let (tree, base) = repository("branch-integration");
    let integrated = change(&tree, OTHER, "// integration\n");
    change(&tree, OWN, "// groups\n");
    let mut inputs = inputs(SERVICE, &base);
    inputs.push(("integrate-before-double", json!({ "commit": integrated })));
    check_branch(&tree, &inputs).1.passes("check-branch");
    change(&tree, OTHER, "// changed after the integration\n");
    check_branch(&tree, &inputs)
        .1
        .names(&format!("check-branch: path-not-owned: {OTHER}"));
}
