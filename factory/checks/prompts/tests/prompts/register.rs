//! A new service registers itself before its build. The workflow's `register-service` command
//! writes the registry entry, the provider crate linked from the executable, and the empty test
//! module in a real Git repository holding the workspace's files, and commits them on the
//! protocol crates' commit. The build that starts there passes the ownership check with no hand
//! commit, and its check still refuses a shared file the build doesn't own.
use crate::{
    owned::{check_under, commit, git},
    support::{Checked, Tree, WORKFLOW, repo},
};
use serde_json::{Value, json};
use std::fs;
use yaml_rust2::YamlLoader;

/// The workspace files registration edits, copied from the repository.
const LINKED: &[&str] = &[
    "Cargo.lock",
    "crates/azure-double/Cargo.toml",
    "crates/azure-double/tests/main.rs",
    "crates/azure-double/tests/registry.rs",
];

const SERVICE: &str = "Azure Container Registry";

/// A Git repository with the workspace files registration edits, at the commit the protocol
/// crates step returned.
fn workspace(test: &str) -> (Tree, String) {
    let tree = Tree::new(test);
    let work = tree.work();
    for path in LINKED {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(repo().join(path), file).unwrap();
    }
    git(&work, &["init", "--quiet"]);
    // The command commits with the repository's own identity, as an operator's worktree has.
    git(&work, &["config", "user.name", "Factory Test"]);
    git(&work, &["config", "user.email", "test@example.com"]);
    git(&work, &["config", "commit.gpgsign", "false"]);
    let base = commit(&work, "Protocol crates");
    (tree, base)
}

/// The production step's `key` list, after its program.
fn step_list(tree: &Tree, key: &str) -> Vec<String> {
    let text = fs::read_to_string(tree.work().join(WORKFLOW)).unwrap();
    let docs = YamlLoader::load_from_str(&text).unwrap();
    let step = docs[0]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("register-service"))
        .expect("the service-build workflow has a register-service step")
        .clone();
    step[key]
        .as_vec()
        .unwrap()
        .iter()
        .skip(1)
        .map(|arg| arg.as_str().unwrap().to_owned())
        .collect()
}

/// `args` with each input placeholder replaced by the file written for it.
fn substituted(tree: &Tree, args: Vec<String>, inputs: &[(&str, &Value)]) -> Vec<String> {
    args.into_iter()
        .map(|arg| {
            let Some(name) = arg
                .strip_prefix("{input:")
                .and_then(|rest| rest.strip_suffix('}'))
            else {
                return arg;
            };
            inputs.iter().find(|(given, _)| *given == name).map_or_else(
                || "none".to_owned(),
                |(given, value)| {
                    let file = tree.write(&format!("input-{given}"), value);
                    file.display().to_string()
                },
            )
        })
        .collect()
}

fn run(tree: &Tree, args: &[String]) -> Checked {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

fn scope(service: &str) -> Value {
    json!({ "service": service, "operations": [] })
}

fn crates(base: &str) -> Value {
    json!({ "base": base, "commit": base, "crates": [] })
}

/// Runs the workflow's `register-service` command for `service` on the protocol crates' commit
/// `base`.
fn register(tree: &Tree, service: &str, base: &str) -> Checked {
    let (scope, crates) = (scope(service), crates(base));
    let inputs = [("select-scope", &scope), ("build-protocol-crates", &crates)];
    run(
        tree,
        &substituted(tree, step_list(tree, "command"), &inputs),
    )
}

/// The command's output, which it printed on success.
fn registered(checked: &Checked) -> Value {
    assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    serde_json::from_str(&checked.stdout).unwrap()
}

/// Runs the workflow's `register-service` validation on `output`.
fn validate(tree: &Tree, output: &Value, service: &str, base: &str) -> Checked {
    let (scope, crates) = (scope(service), crates(base));
    let scenarios = json!({ "service": service, "scenarios": [] });
    let path = tree.write("register-service", output);
    let args: Vec<String> = step_list(tree, "validation")
        .into_iter()
        .map(|arg| {
            if arg == "{output}" {
                path.display().to_string()
            } else {
                arg
            }
        })
        .collect();
    let inputs = [
        ("select-scope", &scope),
        ("build-protocol-crates", &crates),
        ("write-and-validate-scenarios", &scenarios),
    ];
    run(tree, &substituted(tree, args, &inputs))
}

fn head(tree: &Tree) -> String {
    git(&tree.work(), &["rev-parse", "HEAD"])
}

fn write(tree: &Tree, path: &str, contents: &str) {
    let file = tree.work().join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

/// The contract the workflow passes to its step checks.
fn contract(tree: &Tree) -> String {
    let args = step_list(tree, "validation");
    let at = args.iter().position(|arg| arg == "--contract").unwrap();
    args[at + 1].clone()
}

/// A new service's build passes the ownership check from the registration's commit with no
/// hand commit, and the same build that also changes an unrelated shared file fails on it.
pub(crate) fn new_service_build_passes_ownership_after_registration() {
    let (tree, base) = workspace("register-build");
    let output = registered(&register(&tree, SERVICE, &base));
    let registration = head(&tree);
    assert_ne!(registration, base, "registration commits");
    assert_eq!(
        output,
        json!({
            "service": SERVICE,
            "short": "container-registry",
            "provider_crate": "azure-double-container-registry",
            "base": base,
            "commit": registration,
        })
    );
    validate(&tree, &output, SERVICE, &base).passes("register-service");
    let listed = git(
        &tree.work(),
        &["diff", "--name-only", &format!("{base}..{registration}")],
    );
    assert_eq!(
        listed.lines().collect::<Vec<_>>(),
        [
            "Cargo.lock",
            "crates/azure-double-container-registry/Cargo.toml",
            "crates/azure-double-container-registry/src/lib.rs",
            "crates/azure-double/Cargo.toml",
            "crates/azure-double/tests/container_registry.rs",
            "crates/azure-double/tests/main.rs",
            "crates/azure-double/tests/registry.rs",
            "docs/services/services.yaml",
        ]
    );

    for (path, contents) in [
        (
            "crates/azure-double-container-registry/src/lib.rs",
            "//! Routes.\n",
        ),
        (
            "crates/azure-double/tests/container_registry.rs",
            "//! Tests.\n",
        ),
        (
            "crates/azure-double/tests/container_registry/blobs.rs",
            "//! Blobs.\n",
        ),
        (
            "docs/services/container-registry/README.md",
            "# Azure Container Registry\n",
        ),
        (
            "tests/acceptance/container-registry/suite.toml",
            "client = \"oras\"\n",
        ),
        ("Cargo.lock", "# changed\n"),
    ] {
        write(&tree, path, contents);
    }
    let build = commit(&tree.work(), "Build the Container Registry fake");
    let current = contract(&tree);
    check_under(&tree, &registration, &build, SERVICE, &current, &[]).passes("build-the-fake");

    let unrelated = "crates/azure-double/src/cli/start.rs";
    write(&tree, unrelated, "// A listener.\n");
    let mixed = commit(&tree.work(), "Also change the shared start command");
    let checked = check_under(&tree, &registration, &mixed, SERVICE, &current, &[]);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert_eq!(
        checked.stderr.trim(),
        format!("build-the-fake: path-not-owned: {unrelated}")
    );
}

/// A second run for the service the first run registered writes nothing and prints the same
/// output, and a service the registry already serves needs no commit at all.
pub(crate) fn registration_is_idempotent() {
    let (tree, base) = workspace("register-again");
    let first = registered(&register(&tree, SERVICE, &base));
    let registration = head(&tree);
    let second = registered(&register(&tree, SERVICE, &base));
    assert_eq!(second, first);
    assert_eq!(head(&tree), registration);
    assert_eq!(git(&tree.work(), &["status", "--porcelain"]), "");
    validate(&tree, &second, SERVICE, &base).passes("register-service");

    let (tree, base) = workspace("register-served");
    let served = "Azure Key Vault secrets";
    let output = registered(&register(&tree, served, &base));
    assert_eq!(
        output,
        json!({
            "service": served,
            "short": "key-vault",
            "provider_crate": "azure-double-keyvault",
            "base": base,
            "commit": base,
        })
    );
    assert_eq!(head(&tree), base);
    validate(&tree, &output, served, &base).passes("register-service");
}

/// A name whose short name another service already registers is refused, with nothing
/// written or committed.
pub(crate) fn registration_refuses_a_taken_name() {
    let (tree, base) = workspace("register-taken");
    let checked = register(&tree, "Azure Graph", &base);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert_eq!(
        checked.stderr.trim(),
        "register-service: name-taken: `graph` already names the registered service `graph`"
    );
    assert_eq!(head(&tree), base);
    assert_eq!(git(&tree.work(), &["status", "--porcelain"]), "");
}

/// The registration's check refuses a commit that changes more than the registration files, or
/// an entry that lists a path registration doesn't give.
pub(crate) fn registration_check_refuses_more_than_registration() {
    let (tree, base) = workspace("register-more");
    let mut output = registered(&register(&tree, SERVICE, &base));
    write(&tree, "docs/services.md", "# Services\n");
    output["commit"] = json!(commit(&tree.work(), "Also list the service"));
    validate(&tree, &output, SERVICE, &base)
        .names("register-service: path-not-owned: docs/services.md");

    let (tree, base) = workspace("register-wide");
    let mut output = registered(&register(&tree, SERVICE, &base));
    let registry = tree.work().join("docs/services/services.yaml");
    let text = fs::read_to_string(&registry).unwrap();
    fs::write(
        &registry,
        format!("{text}      - crates/azure-double/src/**\n"),
    )
    .unwrap();
    git(
        &tree.work(),
        &["commit", "--quiet", "--all", "--amend", "--no-edit"],
    );
    output["commit"] = json!(head(&tree));
    validate(&tree, &output, SERVICE, &base).names(
        "register-service: entry-malformed: `crates/azure-double/src/**` isn't one of the paths",
    );
}

/// A run pinned to an earlier contract has no registration step, and its build of a registered
/// service passes from the protocol crates' commit as before.
pub(crate) fn pinned_build_needs_no_registration() {
    let (tree, base) = workspace("register-pinned");
    write(&tree, "docs/services/key-vault/README.md", "# Key Vault\n");
    let build = commit(&tree.work(), "Build");
    check_under(&tree, &base, &build, "Azure Key Vault", "19", &[]).passes("build-the-fake");

    // Without registration a new service's build owns nothing, so its check fails as it did.
    write(
        &tree,
        "docs/services/container-registry/README.md",
        "# ACR\n",
    );
    let build = commit(&tree.work(), "Build a new service");
    let checked = check_under(&tree, &base, &build, SERVICE, "19", &[]);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("build-the-fake: service-unregistered: "),
        "{}",
        checked.stderr
    );
}
