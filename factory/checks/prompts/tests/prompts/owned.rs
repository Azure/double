//! The build changes only the files its service occupies, as `docs/services/services.yaml` lists
//! them, and the shared files the registry's `shared` list gives from contract 25. The
//! output a real Microsoft Graph build returned is replayed against a Git repository whose
//! commit changes the same paths that build's commit changed.
use crate::adapter::script_acceptance;
use crate::branch;
use crate::support::{CONTRACT, Checked, Tree, WORKFLOW, WRONG_COUNT, fixture, repo};
use azure_double_service_registry::not_emulated::{END, START};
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
    "docs/services.md",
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
                "covers": entry["covers"],
                "locked": entry["status"] == "implemented",
                "required": true
            })
        })
        .collect();
    json!({ "service": "graph", "awaiting_reference": false, "unsupported": [], "scenarios": scenarios })
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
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
pub(crate) fn commit(dir: &Path, message: &str) -> String {
    git(dir, &["add", "--all"]);
    git(
        dir,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    git(dir, &["rev-parse", "HEAD"])
}

/// Makes the tree's copy a Git repository whose base commit holds every changed path and a
/// registry without Graph's `spec` pin, then commits a change to each of `paths`. Returns the base
/// and the change.
fn history(tree: &Tree, paths: &[&str]) -> (String, String) {
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    unpin_graph(tree);
    for path in CHANGED {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content(path, "before")).unwrap();
    }
    let base = commit(&work, "Base");
    for path in paths {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content(path, "after")).unwrap();
    }
    (base, commit(&work, "Build"))
}

/// Takes the `spec` pin out of Graph's entry in the copy's registry, so that a test can add its own.
/// The pin is the last field of the entry.
pub(crate) fn unpin_graph(tree: &Tree) {
    let registry = fs::read_to_string(tree.work().join(REGISTRY)).unwrap();
    let entry = registry.find("  - short: graph\n").unwrap();
    let pin = entry + registry[entry..].find("    spec:\n").unwrap();
    let next = pin + registry[pin..].find("\n  - short: ").unwrap() + 1;
    assert!(
        !registry[entry + 1..pin].contains("  - short: "),
        "the registry pins Graph"
    );
    let unpinned = format!("{}{}", &registry[..pin], &registry[next..]);
    write(tree, REGISTRY, &unpinned);
}

/// What `history` writes in the file `path`: `word`, which on the services page is the row of the
/// coverage table, the only part of that page a build may change.
fn content(path: &str, word: &str) -> String {
    if path == SERVICES {
        format!("# Services\n\n{COUNTS_START}\n{word}\n{COUNTS_END}\n\n## Not emulated\n")
    } else {
        format!("{word}\n")
    }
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

/// The last contract before the check builds the package. These trees hold placeholder files
/// that no package builds, and the ownership, list, and trailer rules they test are the same
/// from this contract on, so they're checked under it. The package build's own tests check the
/// workflow's contract on a tree that builds.
pub(crate) const UNBUILT: &str = "26";

/// A location discovery read, cited by each scenario the recorded build left unimplemented.
const READ: &str = "https://learn.microsoft.com/en-us/graph/api/overview?view=graph-rest-1.0";

/// Runs the workflow's own build-the-fake validation command on `build`, with `contract` in
/// place of the contract the workflow passes.
fn validate(tree: &Tree, build: &Value, contract: &str, service: &str) -> Checked {
    validate_against(tree, build, build, contract, service, &[])
}

/// Runs the workflow's build-the-fake validation command on `build`, with scenarios that lock
/// each scenario `listed` implemented.
fn validate_against(
    tree: &Tree,
    build: &Value,
    listed: &Value,
    contract: &str,
    service: &str,
    vars: &[(&str, &str)],
) -> Checked {
    validate_shared(tree, build, listed, contract, service, vars, &[])
}

/// Like `validate_against`, with a `--shared` argument for each of `shared`, as a workflow
/// pinned to contract 24 or earlier passes.
fn validate_shared(
    tree: &Tree,
    build: &Value,
    listed: &Value,
    contract: &str,
    service: &str,
    vars: &[(&str, &str)],
    shared: &[&str],
) -> Checked {
    let registration =
        json!({ "service": service, "base": build["base"], "commit": build["base"] });
    let base = build["base"].as_str().unwrap_or_default();
    let based = Based {
        target: base,
        crates: base,
        registration: Some(&registration),
    };
    let passed = Passed { vars, shared };
    validate_based(tree, build, listed, contract, service, &passed, &based)
}

/// The commits a build-the-fake check reads the build's start from: the target base, or an empty
/// string to leave that input out, the protocol crates' commit, and the registration's output, or
/// `none` for no registration.
pub(crate) struct Based<'a> {
    pub(crate) target: &'a str,
    pub(crate) crates: &'a str,
    pub(crate) registration: Option<&'a Value>,
}

/// Runs the workflow's build-the-fake check on a build from `base` to `head`, with the
/// protocol crates' commit and the registration `based` gives.
pub(crate) fn check_based(
    tree: &Tree,
    (base, head): (&str, &str),
    service: &str,
    contract: &str,
    based: &Based<'_>,
) -> Checked {
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(head);
    let passed = Passed {
        vars: &[],
        shared: &[],
    };
    validate_based(tree, &build, &build, contract, service, &passed, based)
}

/// The environment variables and the `--shared` paths a validation passes besides its inputs.
struct Passed<'a> {
    vars: &'a [(&'a str, &'a str)],
    shared: &'a [&'a str],
}

fn validate_based(
    tree: &Tree,
    build: &Value,
    listed: &Value,
    contract: &str,
    service: &str,
    passed: &Passed<'_>,
    based: &Based<'_>,
) -> Checked {
    let mut args = arguments(tree, build, listed, contract, service, based);
    for path in passed.shared {
        args.extend(["--shared".to_owned(), (*path).to_owned()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts_env(&args, passed.vars)
}

/// The arguments of the workflow's build-the-fake validation command on `build`, after the
/// program, with scenarios that lock each scenario `listed` implemented, `contract` in place of
/// the contract the workflow passes, and the start commits `based` gives.
fn arguments(
    tree: &Tree,
    build: &Value,
    listed: &Value,
    contract: &str,
    service: &str,
    based: &Based<'_>,
) -> Vec<String> {
    let mut build = build.clone();
    for entry in build["scenarios"].as_array_mut().unwrap() {
        if entry["status"] == "not-implemented" {
            entry["sources"] = json!([READ]);
        }
    }
    let output = tree.write("build-the-fake", &build);
    let mut scenarios = scenarios_for(listed);
    scenarios["service"] = json!(service);
    let scenarios = tree.write("input-write-and-validate-scenarios", &scenarios);
    let discovery = tree.write("input-discover-behavior", &json!({ "read": [READ] }));
    let scope = tree.write("input-select-scope", &json!({ "operations": [] }));
    let crates = tree.write(
        "input-build-protocol-crates",
        &json!({ "base": based.crates, "commit": based.crates, "crates": [] }),
    );
    let target = if based.target.is_empty() {
        "none".to_owned()
    } else {
        let text = format!("{}\n", based.target);
        let file = tree.write_text("input-target-base", &text);
        file.display().to_string()
    };
    let registration = based.registration.map_or_else(
        || "none".to_owned(),
        |registration| {
            tree.write("input-register-service", registration)
                .display()
                .to_string()
        },
    );
    let mut args: Vec<String> = validation(tree)
        .into_iter()
        .map(|arg| match arg.as_str() {
            "{output}" => output.display().to_string(),
            "{input:write-and-validate-scenarios}" => scenarios.display().to_string(),
            "{input:discover-behavior}" => discovery.display().to_string(),
            "{input:select-scope}" => scope.display().to_string(),
            "{input:build-protocol-crates}" => crates.display().to_string(),
            "{input:register-service}" => registration.clone(),
            "{input:target-base}" => target.clone(),
            _ => arg,
        })
        .collect();
    let at = args.iter().position(|arg| arg == "--contract").unwrap();
    contract.clone_into(&mut args[at + 1]);
    args
}

/// The recorded Graph build changed platform files beside its own: each one outside Graph's
/// registered paths and the workflow's shared list is a defect, and nothing else is.
pub(crate) fn build_changes_only_its_service_files() {
    let tree = Tree::new("owned-recorded");
    let (base, head) = history(&tree, CHANGED);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let checked = validate(&tree, &build, UNBUILT, "graph");
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let found: BTreeSet<&str> = checked.stderr.lines().collect();
    let wanted: BTreeSet<String> = NOT_OWNED
        .iter()
        .map(|path| format!("build-the-fake: path-not-owned: {path}"))
        .collect();
    let wanted: BTreeSet<&str> = wanted.iter().map(String::as_str).collect();
    assert_eq!(found, wanted);
}

/// From contract 25 the shared files come from the registry's `shared` list, so the workflow
/// passes no `--shared`; an earlier contract reads only what the workflow passes.
pub(crate) fn shared_files_come_from_the_registry_from_contract_25() {
    let tree = Tree::new("owned-shared-registry");
    let (base, head) = history(&tree, CHANGED);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let shared = [
        "Cargo.lock",
        "crates/azure-double/Cargo.toml",
        "crates/azure-double/src/main.rs",
    ];

    let earlier = validate(&tree, &build, "24", "graph");
    let current = validate(&tree, &build, "25", "graph");

    for path in shared {
        let defect = format!("build-the-fake: path-not-owned: {path}");
        assert!(
            earlier.stderr.lines().any(|line| line == defect),
            "{}",
            earlier.stderr
        );
        assert!(
            !current.stderr.lines().any(|line| line == defect),
            "{}",
            current.stderr
        );
    }
}

/// From contract 25 the check refuses a `--shared` argument, so a workflow can't widen or
/// narrow the shared files the registry lists.
pub(crate) fn shared_argument_is_refused_from_contract_25() {
    let tree = Tree::new("owned-shared-refused");
    let (base, head) = history(&tree, &within());
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let refused = validate_shared(&tree, &build, &build, "25", "graph", &[], &["Cargo.lock"]);
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(
        refused.stderr.contains(
            "`--shared` isn't accepted from contract 25; list shared files under `shared` in docs/services/services.yaml"
        ),
        "{}",
        refused.stderr
    );
}

/// A build that adds a path to the registry's `shared` list widens what every build may change,
/// so the check fails it with `pin-not-owned`, at contract 25 and under an earlier contract.
pub(crate) fn a_build_cannot_change_the_shared_list() {
    let tree = Tree::new("owned-shared-pin");
    let (base, own, pinned) = pin_graph(&tree);
    let widened = pinned.replacen(
        "shared:\n  - Cargo.lock\n",
        "shared:\n  - Cargo.lock\n  - crates/azure-double/src/server/**\n",
        1,
    );
    assert_ne!(widened, pinned, "the registry lists Cargo.lock first");
    write(&tree, REGISTRY, &widened);
    let head = commit(&tree.work(), "Add a shared path");
    assert_ne!(head, own);
    for contract in ["25", "24"] {
        let result = check_under(&tree, &base, &head, "graph", contract, &[]);
        assert_eq!(result.code, Some(1), "{contract}: {}", result.stderr);
        assert_eq!(
            defects(&result),
            "build-the-fake: pin-not-owned: docs/services/services.yaml: the build changes more than the `spec` pin of graph",
            "{contract}"
        );
    }
}

/// The repository's architecture page, with `row` last in its crate table and `after` at its end.
pub(crate) fn architecture(row: &str, after: &str) -> String {
    let page = fs::read_to_string(repo().join("docs/architecture.md")).unwrap();
    let listed = page.replace(TABLE_END, &format!("{row}{TABLE_END}"));
    assert_eq!(listed.matches(TABLE_END).count(), 1);
    format!("{listed}\n{after}\n")
}

const TABLE_END: &str = "<!-- crates:end -->";

/// A build may change the crate table of the architecture page, so a crate it adds or describes
/// again can have its row. The page's other text isn't its own, and neither is the page when the
/// build takes the table's markers away.
pub(crate) fn a_build_changes_only_the_crate_table_of_the_architecture_page() {
    const PAGE: &str = "docs/architecture.md";
    let tree = Tree::new("owned-crate-table");
    history(&tree, &within());
    write(&tree, PAGE, &architecture("", "After."));
    let base = commit(&tree.work(), "Add the crate table");

    let row = "| `new` | [crates/new](../crates/new) | New. |\n";
    write(&tree, PAGE, &architecture(row, "After."));
    let listed = commit(&tree.work(), "List a crate");
    check_under(&tree, &base, &listed, "graph", UNBUILT, &[]).passes("build-the-fake");

    for (page, change) in [
        (architecture(row, "Something else."), "Change the text"),
        (
            architecture(row, "After.").replace(TABLE_END, ""),
            "Remove a marker",
        ),
    ] {
        write(&tree, PAGE, &page);
        let changed = commit(&tree.work(), change);
        refuses(
            &check_under(&tree, &base, &changed, "graph", UNBUILT, &[]),
            PAGE,
        );
    }

    // The page's file mode isn't part of the crate table, so a commit that changes it is
    // refused, whether it also adds a row or changes nothing else.
    let work = tree.work();
    for (page, change) in [
        (
            architecture(row, "After."),
            "List a crate and change the mode",
        ),
        (architecture("", "After."), "Change only the mode"),
    ] {
        write(&tree, PAGE, &page);
        git(&work, &["add", "--all"]);
        git(&work, &["update-index", "--chmod=+x", PAGE]);
        git(
            &work,
            &["commit", "--quiet", "--no-verify", "--message", change],
        );
        let changed = git(&work, &["rev-parse", "HEAD"]);
        refuses(
            &check_under(&tree, &base, &changed, "graph", UNBUILT, &[]),
            PAGE,
        );
    }

    // The page is executable at the last commit above. A commit that keeps that mode and only
    // lists a crate is refused too: the build may edit a plain file, not any file whose mode
    // stays the same.
    let executable = git(&work, &["rev-parse", "HEAD"]);
    write(&tree, PAGE, &architecture(row, "After."));
    git(&work, &["add", "--all"]);
    git(&work, &["update-index", "--chmod=+x", PAGE]);
    let message = "List a crate in an executable page";
    git(
        &work,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    let listed = git(&work, &["rev-parse", "HEAD"]);
    refuses(
        &check_under(&tree, &executable, &listed, "graph", UNBUILT, &[]),
        PAGE,
    );

    // A directory in the page's place has no crate table, so the page and the file in the
    // directory are both refused.
    fs::remove_file(work.join(PAGE)).unwrap();
    write(&tree, &format!("{PAGE}/inner.md"), "Text.\n");
    let replaced = commit(&work, "Replace the page with a directory");
    let result = check_under(&tree, &base, &replaced, "graph", UNBUILT, &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let refused = |path: &str| format!("build-the-fake: path-not-owned: {path}");
    let expected = [refused(PAGE), refused(&format!("{PAGE}/inner.md"))].join("\n");
    assert_eq!(result.stderr.trim(), expected);
}

/// A repair keeps the suite that check-and-repair committed and its entries in the lists of
/// suites. The build owns no other part of those lists, so another service's entry isn't its own.
pub(crate) fn a_build_changes_only_its_own_suites_in_the_lists_of_suites() {
    const TASK: &str = "xtask/src/acceptance_suite.rs";
    const WORKFLOW: &str = ".github/workflows/ci-acceptance.yml";
    let read = |path: &str| fs::read_to_string(repo().join(path)).unwrap();
    let insert = |text: &str, before: &str, entry: &str| {
        assert_eq!(text.matches(before).count(), 1);
        text.replace(before, &format!("{entry}{before}"))
    };
    let task = |text: &str, suite: &str| {
        let entry = format!(
            "    Suite {{\n        name: \"{suite}\",\n        product: \"{suite}/Product.Containerfile\",\n        \
             clients: &[],\n        input: None,\n        azure: None,\n    }},\n"
        );
        insert(text, "    Suite {\n        name: \"graph\",\n", &entry)
    };
    let matrix = |text: &str, suite: &str| {
        let entry = format!("          - {{ suite: {suite} }}\n");
        insert(text, "          - { suite: graph }\n", &entry)
    };
    let tree = Tree::new("owned-suites");
    history(&tree, &within());
    let (tasks, workflow) = (read(TASK), read(WORKFLOW));
    write(&tree, TASK, &tasks);
    write(&tree, WORKFLOW, &workflow);
    let base = commit(&tree.work(), "Add the lists of suites");

    write(&tree, "tests/acceptance/graph/new/suite.toml", "name = 1\n");
    write(&tree, TASK, &task(&tasks, "graph/new"));
    write(&tree, WORKFLOW, &matrix(&workflow, "graph/new"));
    commit(&tree.work(), "Add the suite");
    write(&tree, "crates/azure-double/src/graph.rs", "repaired\n");
    let repaired = commit(&tree.work(), "Repair the build");
    check_under(&tree, &base, &repaired, "graph", UNBUILT, &[]).passes("build-the-fake");

    let (task_added, row_added) = (task(&tasks, "graph/new"), matrix(&workflow, "graph/new"));
    let within_task = |old: &str, new: &str| {
        let at = task_added.find("name: \"graph/new\"").unwrap();
        let (before, entry) = task_added.split_at(at);
        assert!(entry.contains(old));
        format!("{before}{}", entry.replacen(old, new, 1))
    };
    let own_row = "{ suite: graph/new }";
    for (path, own, others) in [
        (
            TASK,
            &task_added,
            vec![
                task(&tasks, "key-vault/new"),
                task(&tasks, "graph/../key-vault"),
                format!("{task_added}// More.\n"),
                within_task(
                    "        azure: None,\n",
                    "        azure: None,\n    }, Suite {\n        name: \"key-vault/new\",\n",
                ),
                within_task(
                    "        azure: None,\n",
                    "        azure: None }, Suite { name: \"key-vault/new\",\n",
                ),
                within_task(
                    "        azure: None,\n",
                    "        azure: None }]; fn more() {} const MORE: &[Suite] = &[Suite {\n",
                ),
                within_task("        input: None,\n", "        input: None, // }\n"),
                tasks.replace(
                    "const SUITES: ",
                    "    Suite {\n        name: \"graph/new\",\n    },\nconst SUITES: ",
                ),
            ],
        ),
        (
            WORKFLOW,
            &row_added,
            vec![
                matrix(&workflow, "key-vault/new"),
                matrix(&workflow, "graph/../key-vault"),
                format!("{row_added}# More.\n"),
                row_added.replace(own_row, "{ suite: graph/new, os: other }"),
                row_added.replace(own_row, "{ suite: graph/new } # More."),
                format!("{workflow}          - {own_row}\n"),
            ],
        ),
    ] {
        for text in others {
            write(&tree, path, &text);
            let changed = commit(&tree.work(), "Change more of a list");
            refuses(
                &check_under(&tree, &base, &changed, "graph", UNBUILT, &[]),
                path,
            );
        }
        write(&tree, path, own);
    }
}

/// The portal's service catalog, which a test in `xtask` compares with the one its generator
/// builds from the registry.
const CATALOG: &str = "portal/extensions/modules/catalog/data/all.json";

/// Registration lists a new service in the registry, and the portal's service catalog then has an
/// entry for it. A build may add that entry and the service's record, and may change nothing
/// else in the catalog, which isn't its service's own.
pub(crate) fn a_build_changes_only_its_own_entry_in_the_service_catalog() {
    let catalog = |schema: u32, services: &[(&str, &str)], records: &[&str]| {
        let services: Vec<Value> = services
            .iter()
            .map(|(id, title)| json!({ "id": id, "title": title }))
            .collect();
        let records: serde_json::Map<String, Value> = records
            .iter()
            .map(|id| ((*id).to_owned(), json!({ "service": id, "entries": [] })))
            .collect();
        let value = json!({ "schema": schema, "services": services, "records": records });
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap())
    };
    let entra = ("entra", "Microsoft Entra ID");
    let graph = ("graph", "Microsoft Graph");
    let tree = Tree::new("owned-catalog");
    let work = tree.work();
    history(&tree, &within());
    write(&tree, CATALOG, &catalog(1, &[entra], &["entra"]));
    let base = commit(&work, "Add the service catalog");

    for (text, change) in [
        (catalog(1, &[entra, graph], &["entra"]), "List the service"),
        (
            catalog(1, &[entra, graph], &["entra", "graph"]),
            "List the service and its record",
        ),
    ] {
        write(&tree, CATALOG, &text);
        let listed = commit(&work, change);
        check_under(&tree, &base, &listed, "graph", UNBUILT, &[]).passes("build-the-fake");
    }

    let own = catalog(1, &[entra, graph], &["entra", "graph"]);
    for text in [
        catalog(2, &[entra, graph], &["entra", "graph"]),
        catalog(1, &[("entra", "Entra"), graph], &["entra", "graph"]),
        catalog(1, &[graph], &["graph"]),
        catalog(
            1,
            &[entra, graph, ("key-vault", "Azure Key Vault")],
            &["entra", "graph"],
        ),
        catalog(1, &[entra, graph], &["entra", "graph", "key-vault"]),
        format!("{own}}}\n"),
    ] {
        write(&tree, CATALOG, &text);
        let changed = commit(&work, "Change more of the catalog");
        refuses(
            &check_under(&tree, &base, &changed, "graph", UNBUILT, &[]),
            CATALOG,
        );
    }

    a_build_updates_only_its_own_record(&tree);

    write(&tree, CATALOG, &own);
    git(&work, &["add", "--all"]);
    git(&work, &["update-index", "--chmod=+x", CATALOG]);
    let message = "List the service and change the mode";
    git(
        &work,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    let changed = git(&work, &["rev-parse", "HEAD"]);
    refuses(
        &check_under(&tree, &base, &changed, "graph", UNBUILT, &[]),
        CATALOG,
    );
}

/// A build may update its service's existing entry and record in a catalog that already lists both
/// services, and may not change only the other service's existing record.
fn a_build_updates_only_its_own_record(tree: &Tree) {
    let work = tree.work();
    let both = |title: &str, graph_entries: Value, entra_entries: Value| {
        let value = json!({
            "schema": 1,
            "services": [{ "id": "entra", "title": "Microsoft Entra ID" }, { "id": "graph", "title": title }],
            "records": {
                "entra": { "service": "entra", "entries": entra_entries },
                "graph": { "service": "graph", "entries": graph_entries },
            },
        });
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap())
    };
    write(
        tree,
        CATALOG,
        &both("Microsoft Graph", json!(["get-user"]), json!(["sign-in"])),
    );
    let listed = commit(&work, "List both services and their records");
    write(
        tree,
        CATALOG,
        &both(
            "Graph",
            json!(["get-user", "list-users"]),
            json!(["sign-in"]),
        ),
    );
    let updated = commit(&work, "Update the service's entry and record");
    check_under(tree, &listed, &updated, "graph", UNBUILT, &[]).passes("build-the-fake");
    write(
        tree,
        CATALOG,
        &both(
            "Microsoft Graph",
            json!(["get-user"]),
            json!(["sign-in", "sign-out"]),
        ),
    );
    let other = commit(&work, "Change another service's record");
    refuses(
        &check_under(tree, &listed, &other, "graph", UNBUILT, &[]),
        CATALOG,
    );
}

/// A build changes only Graph's own files and the shared files.
fn within() -> Vec<&'static str> {
    CHANGED
        .iter()
        .copied()
        .filter(|path| !NOT_OWNED.contains(path))
        .collect()
}

/// Checks the recorded build, committed as `paths` at the repository's `HEAD` with its package
/// passing, after it returned an empty `scenarios` list, under `contract`.
fn unlisted_under(test: &str, paths: &[&str], contract: Option<&str>) -> Checked {
    unlisted_after(test, paths, contract, |_, _| {})
}

/// Checks the recorded build as `unlisted_under` does, after `change` edits the empty-list
/// output or the repository.
fn unlisted_after(
    test: &str,
    paths: &[&str],
    contract: Option<&str>,
    change: impl Fn(&Tree, &mut Value),
) -> Checked {
    let tree = Tree::new(test);
    let (base, head) = history(&tree, paths);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let mut unlisted = build.clone();
    unlisted["scenarios"] = json!([]);
    change(&tree, &mut unlisted);
    let contract = contract.unwrap_or(UNBUILT);
    validate_against(&tree, &unlisted, &build, contract, "graph", &[])
}

/// Asserts that `checked` failed as an ordinary failure: exit status 1, scenarios missing, and
/// no `scenarios-unlisted`.
fn fails_listed(checked: &Checked) {
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("build-the-fake: scenario-missing: ")
            && !checked.stderr.contains("scenarios-unlisted"),
        "{}",
        checked.stderr
    );
}

/// A build that committed work whose package passed, and returned an empty scenario list with
/// no other defect, exits 3 with `scenarios-unlisted`, so the runner asks it once for the list.
pub(crate) fn committed_build_without_its_scenarios_is_unlisted() {
    let checked = unlisted_under("owned-unlisted", &within(), None);
    assert_eq!(checked.code, Some(3), "{}", checked.stderr);
    let codes: BTreeSet<&str> = checked
        .stderr
        .lines()
        .map(|line| line.split(": ").nth(1).unwrap())
        .collect();
    assert_eq!(
        codes,
        BTreeSet::from(["scenario-missing", "scenarios-unlisted", "schema-invalid"]),
        "{}",
        checked.stderr
    );
}

/// A run pinned to contract 7, 8, or 9 keeps the exit status its check returned for the same
/// output.
pub(crate) fn unlisted_build_fails_as_before_under_earlier_contract() {
    for contract in ["7", "8", "9"] {
        let test = format!("owned-unlisted-earlier-{contract}");
        fails_listed(&unlisted_under(&test, &within(), Some(contract)));
    }
}

/// An empty list from a build whose package failed is an ordinary failure: the work doesn't
/// stand, so the build isn't asked only for its list. The build holds for scenario review,
/// where a failed package is no defect of its own, so under the workflow's contract the check
/// doesn't build the package and the build's record says it failed.
pub(crate) fn unlisted_build_with_failed_package_fails() {
    let checked = unlisted_after(
        "owned-unlisted-failed",
        &within(),
        Some(CONTRACT),
        |_, build| {
            let locked = recorded()["scenarios"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["status"] == "implemented")
                .unwrap()["id"]
                .clone();
            build["package"]["result"] = json!("failed");
            build["scenario_review"] = json!(true);
            build["review"] = json!({
                "scenarios": [locked],
                "reason": "The locked expectation contradicts the service's documented response.",
                "sources": [READ]
            });
        },
    );
    fails_listed(&checked);
}

/// An empty list for a commit that is no longer the repository's `HEAD` is an ordinary
/// failure: the list would describe work other than what the repository holds.
pub(crate) fn unlisted_build_behind_head_fails() {
    let checked = unlisted_after("owned-unlisted-behind", &within(), None, |tree, _| {
        let work = tree.work();
        fs::write(work.join("crates/azure-double/src/graph.rs"), "later\n").unwrap();
        commit(&work, "Later");
    });
    fails_listed(&checked);
}

/// An empty list beside any other defect, such as a file outside the service's paths, fails
/// as an ordinary defect.
pub(crate) fn unlisted_build_with_another_defect_fails() {
    let checked = unlisted_under("owned-unlisted-other", CHANGED, None);
    checked.names("build-the-fake: path-not-owned: ");
    assert!(
        !checked.stderr.contains("scenarios-unlisted"),
        "{}",
        checked.stderr
    );
}

/// Commits a change to Graph's routes with `message` on top of the history, and returns the
/// recorded build that names that commit, with the repository's trailers as real Git parses them.
fn trailer_build(tree: &Tree, message: &str) -> (Value, String) {
    let (base, _) = history(tree, &within());
    let work = tree.work();
    fs::write(work.join("crates/azure-double/src/graph.rs"), "trailers\n").unwrap();
    let head = commit(&work, message);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    let mut parse = Command::new("git")
        .args(["interpret-trailers", "--parse"])
        .current_dir(&work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut parse.stdin.take().unwrap(), message.as_bytes()).unwrap();
    let parsed = parse.wait_with_output().unwrap();
    (build, String::from_utf8_lossy(&parsed.stdout).into_owned())
}

const COPILOT: &str = "Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>";
const SECOND: &str = "Co-authored-by: Second <second@example.com>";

/// A commit that ends in one trailer block passes, and Git reads both co-authors from it.
pub(crate) fn contiguous_trailers_pass() {
    let tree = Tree::new("owned-trailers-block");
    let (build, parsed) = trailer_build(&tree, &format!("Build\n\nBody\n\n{COPILOT}\n{SECOND}\n"));
    assert_eq!(parsed.lines().collect::<Vec<_>>(), [COPILOT, SECOND]);
    validate(&tree, &build, UNBUILT, "graph").passes("build-the-fake");
}

/// A blank line between two `Co-authored-by` lines leaves Git only the last one, and the check
/// names the commit. A run pinned to an earlier contract keeps accepting it.
pub(crate) fn split_trailers_fail() {
    let tree = Tree::new("owned-trailers-split");
    let (build, parsed) = trailer_build(&tree, &format!("Build\n\n{COPILOT}\n\n{SECOND}\n"));
    assert_eq!(parsed.lines().collect::<Vec<_>>(), [SECOND]);
    let id = build["commit"].as_str().unwrap()[..12].to_owned();
    let checked = validate(&tree, &build, UNBUILT, "graph");
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains(&format!("build-the-fake: commit-trailers-split: {id}: ")),
        "{}",
        checked.stderr
    );
    assert!(
        checked
            .stderr
            .contains("Copilot <223556219+Copilot@users.noreply.github.com>"),
        "{}",
        checked.stderr
    );
    assert!(!checked.stderr.contains("Second <"), "{}", checked.stderr);
    let pinned = [
        "Cargo.lock",
        "crates/azure-double/Cargo.toml",
        "crates/azure-double/src/main.rs",
        "docs/services.md",
    ];
    validate_shared(&tree, &build, &build, "17", "graph", &[], &pinned).passes("build-the-fake");
}

/// A body that repeats a co-author, as a squash merge's message does, passes when the final
/// block lists every co-author, because Git still reads each one.
pub(crate) fn repeated_trailers_pass() {
    let tree = Tree::new("owned-trailers-repeated");
    let message = format!(
        "Build\n\n* First\n\n{COPILOT}\n\n* Second\n\n{SECOND}\n\n---------\n\n{COPILOT}\n{SECOND}\n"
    );
    let (build, parsed) = trailer_build(&tree, &message);
    assert_eq!(parsed.lines().collect::<Vec<_>>(), [COPILOT, SECOND]);
    validate(&tree, &build, UNBUILT, "graph").passes("build-the-fake");
}

/// A fictional Shared Key as long as a storage account's, so rustfmt moves it to its own line.
const LONG_KEY: &str =
    "ZmljdGlvbmFsLXNoYXJlZC1rZXktZm9yLWF6dXJlLWRvdWJsZS1mYWN0b3J5LXRlc3RzLW5vdC1yZWFsLWtleXMh";

/// A fictional 128-bit key.
const SHORT_KEY: &str = "ZmljdGlvbmFsLWtleS1mb3ItdGVzdHM=";

/// Graph source the build adds that reads a Queue key from the process environment and holds
/// keys as constants, the way a build that needs startup credentials does, beside the same lines
/// in its tests, a header name, and a version Cargo sets. The constants are written the ways
/// rustfmt wraps them.
fn startup_source() -> String {
    format!(
        "\
#[cfg(test)]
mod tests;

pub(crate) fn account() -> Option<String> {{
    std::env::var(\"AZURE_DOUBLE_QUEUE_KEY\").ok()
}}
// std::env::var(\"AZURE_DOUBLE_QUEUE_KEY\") isn't read here.
pub(crate) const ACCOUNT_KEY: &str =
    \"{LONG_KEY}\";
pub(crate) static SHARED_KEY: &str = \"x-ms-queue-shared-key\";
static SIGNING_SECRET: &[u8] = b\"{SHORT_KEY}\";
const STORAGE: &str = \"AccountName=fictional;AccountKey={SHORT_KEY};\";
pub(crate) const VERSION: &str = env!(\"CARGO_PKG_VERSION\");

#[cfg(test)]
mod more {{
    const TEST_KEY: &str = \"{SHORT_KEY}\";
    fn key() -> Option<String> {{
        std::env::var(\"AZURE_DOUBLE_QUEUE_KEY\").ok()
    }}
}}

pub(crate) fn port() -> Option<String> {{
    std::env::var(\"AZURE_DOUBLE_QUEUE_PORT\").ok()
}}
use std::env::var;
pub(crate) const RAW_KEY: &[u8; 88] =
    b\"{LONG_KEY}\";
const CONNECTION: &str = concat!(
    \"AccountName=fictional;\",
    \"AccountKey={SHORT_KEY};\",
);
"
    )
}

/// Azurite's well-known account key, which its publisher documents.
const AZURITE_KEY: &str =
    "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw==";

/// The Azure Cosmos DB emulator's well-known key, which its publisher documents.
const COSMOS_KEY: &str =
    "C2y6yDjf5/R+ob0N8A7Cgv30VRDJIWEHLM+4QDU5DE2nQ9nDuVTqobD4b8mGGyPMbIZnqyMsEcaGQy67XIw/Jw==";

/// The page that documents Azurite's well-known key.
const AZURITE_PAGE: &str = "learn.microsoft.com/azure/storage/common/storage-connect-azurite";

/// Graph source the build adds that holds published emulator keys as constants: Azurite's,
/// cited with and without a locale, and past an attribute rustfmt wraps, beside the same key
/// uncited, a fictional key that cites Azurite's page, and the Cosmos DB emulator's key citing
/// a page whose path only starts with its page's.
fn published_source() -> String {
    format!(
        "\
// Azurite's well-known account key, from
// https://learn.microsoft.com/de-de/azure/storage/common/storage-connect-azurite.
pub(crate) const ACCOUNT_KEY: &str =
    \"{AZURITE_KEY}\";
/// Azurite's well-known connection string, from
/// <https://{AZURITE_PAGE}>
#[expect(
    dead_code,
    reason = \"the connection string a released client is given\"
)]
const CONNECTION: &str = concat!(
    \"AccountName=devstoreaccount1;\",
    \"AccountKey={AZURITE_KEY};\",
);

const UNCITED_KEY: &str =
    \"{AZURITE_KEY}\";
// https://{AZURITE_PAGE}
const FABRICATED_KEY: &str = \"{SHORT_KEY}\";
// https://learn.microsoft.com/azure/cosmos-db/emulator-release-notes
const COSMOS_KEY: &str =
    \"{COSMOS_KEY}\";
"
    )
}

/// Commits Graph `source` at `path`, and checks the build as a draft under `contract`, which
/// leaves the package build out.
fn startup_credentials(test: &str, path: &str, contract: &str, source: &str) -> Checked {
    let tree = Tree::new(test);
    let (base, _) = history(&tree, &within());
    let work = tree.work();
    let file = work.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, source).unwrap();
    let head = commit(&work, "Read the Queue key at startup");
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(head);
    draft(&tree, &build, contract)
}

/// Checks the Graph `build` as a draft under `contract`, which leaves the package build out.
fn draft(tree: &Tree, build: &Value, contract: &str) -> Checked {
    let registration =
        json!({ "service": "graph", "base": build["base"], "commit": build["base"] });
    let based = Based {
        target: build["base"].as_str().unwrap(),
        crates: build["base"].as_str().unwrap(),
        registration: Some(&registration),
    };
    let mut args = arguments(tree, build, build, contract, "graph", &based);
    args.push("--draft".to_owned());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// Asserts that neither output stream of the shipped check holds any of `secrets`, the source
/// text and synthetic key material the build added.
fn hides_source(checked: &Checked, secrets: &[&str]) {
    for secret in secrets {
        assert!(
            !checked.stdout.contains(secret) && !checked.stderr.contains(secret),
            "`{secret}` reached the output:\n{}\n{}",
            checked.stdout,
            checked.stderr
        );
    }
}

/// From contract 38, a build whose service reads a credential from the process environment or
/// holds one as a constant fails, naming each line outside the items its `#[cfg(test)]`
/// attributes mark, and a wrapped constant at the line it starts on, but never the line's text. A
/// header name and a version Cargo sets aren't credentials, and a comment reads nothing.
pub(crate) fn startup_credentials_fail_the_build() {
    let path = "crates/azure-double/src/graph/queue.rs";
    let checked = startup_credentials("owned-credentials", path, CONTRACT, &startup_source());
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let mut found: Vec<&str> = checked
        .stderr
        .lines()
        .filter(|line| line.contains("environment-read") || line.contains("credential-constant"))
        .collect();
    found.sort_unstable();
    let mut expected = [
        format!("build-the-fake: environment-read: {path}:5"),
        format!("build-the-fake: environment-read: {path}:24"),
        format!("build-the-fake: environment-read: {path}:26"),
        format!("build-the-fake: credential-constant: {path}:8"),
        format!("build-the-fake: credential-constant: {path}:11"),
        format!("build-the-fake: credential-constant: {path}:12"),
        format!("build-the-fake: credential-constant: {path}:27"),
        format!("build-the-fake: credential-constant: {path}:29"),
    ];
    expected.sort_unstable();
    assert_eq!(found, expected, "{}", checked.stderr);
    hides_source(
        &checked,
        &[LONG_KEY, SHORT_KEY, "AZURE_DOUBLE_QUEUE", "std::env"],
    );
}

/// The same lines in a file that holds only tests pass, and a run pinned to contract 37 doesn't
/// read the build's lines.
pub(crate) fn startup_credentials_in_tests_or_earlier_contracts_pass() {
    for (test, path, contract) in [
        (
            "owned-credentials-tests",
            "crates/azure-double/src/graph/tests.rs",
            CONTRACT,
        ),
        (
            "owned-credentials-37",
            "crates/azure-double/src/graph/queue.rs",
            "37",
        ),
    ] {
        let checked = startup_credentials(test, path, contract, &startup_source());
        assert!(
            !checked.stderr.contains("environment-read")
                && !checked.stderr.contains("credential-constant"),
            "{path} under {contract}: {}",
            checked.stderr
        );
    }
}

/// A build whose commit changes only Graph's own files and the shared files passes.
pub(crate) fn build_within_its_service_files_passes() {
    let tree = Tree::new("owned-within");
    let within = within();
    let (base, head) = history(&tree, &within);
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    validate(&tree, &build, UNBUILT, "graph").passes("build-the-fake");
}

/// A provider that declares a management operation changes the routes `azure-double management`
/// lists, so its build updates the route list the management test asserts and the reference page
/// generated from it, and the workflow's check accepts both. A build that implements a pinned
/// operation changes the count on the services page, which the check accepts too.
pub(crate) fn build_may_change_the_management_reference() {
    let tree = Tree::new("owned-management");
    tree.install_engine();
    let (base, head) = history(
        &tree,
        &[
            "crates/azure-double/src/graph.rs",
            "crates/azure-double/tests/management.rs",
            "docs/management-reference.md",
            "docs/services.md",
        ],
    );
    let mut build = recorded();
    build["commit"] = json!(head);
    build["base"] = json!(base);
    validate(&tree, &build, UNBUILT, "graph").passes("build-the-fake");
}

/// A build may change its own service's `spec` pin and snapshot entry, and no other service's,
/// and not its own entry's other fields. A build of a pinned service also passes
/// `cargo xtask coverage --check`.
pub(crate) fn build_may_change_only_its_own_spec_pin() {
    let tree = Tree::new("owned-spec-pin");
    tree.install_engine();
    let (base, own, pinned) = pin_graph(&tree);
    check(&tree, &base, &own, "graph").passes("build-the-fake");

    fs::write(
        tree.work().join("findings"),
        "crates/azure-double/src/graph.rs:9 answers `GET /users`, but the pinned specification defines user_get as `GET /users/{id}`.\n",
    )
    .unwrap();
    let result = check(&tree, &base, &own, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        "build-the-fake: operations-check: crates/azure-double/src/graph.rs:9 answers `GET /users`, but the pinned specification defines user_get as `GET /users/{id}`."
    );
    fs::remove_file(tree.work().join("findings")).unwrap();

    write(&tree, "docs/services/graph/routes.md", "later\n");
    let later = commit(&tree.work(), "Change Graph's routes after the build");
    let result = check(&tree, &base, &own, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        format!(
            "build-the-fake: operations-check: the working directory is at {later}, not at the build commit {own}, so `cargo xtask coverage --check` can't check the build"
        )
    );

    write(
        &tree,
        SNAPSHOT,
        "{\"services\": [{\"short\": \"graph\"}, {\"short\": \"arm\"}]}\n",
    );
    let other_entry = commit(&tree.work(), "Add an entry for Resource Manager");
    let result = check(&tree, &base, &other_entry, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        "build-the-fake: pin-not-owned: docs/services/specs.json: the build changes the entries of services other than graph"
    );
    write(
        &tree,
        SNAPSHOT,
        "{\"services\": [{\"short\": \"graph\"}]}\n",
    );

    let paths = pinned.replacen(
        "      - tests/acceptance/graph/**\n",
        "      - tests/acceptance/graph/**\n      - crates/azure-double/src/server/**\n",
        1,
    );
    write(&tree, REGISTRY, &paths);
    let own_paths = commit(&tree.work(), "Widen Graph's paths");
    let result = check(&tree, &base, &own_paths, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        "build-the-fake: pin-not-owned: docs/services/services.yaml: the build changes more than the `spec` pin of graph"
    );

    let moved = pinned.replace("api_version: \"2026-04-01\"", "api_version: \"7.5\"");
    assert_ne!(moved, pinned, "the registry pins Key Vault at 2026-04-01");
    write(&tree, REGISTRY, &moved);
    let other = commit(&tree.work(), "Move the Key Vault pin");
    let result = check(&tree, &base, &other, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        "build-the-fake: pin-not-owned: docs/services/services.yaml: the build changes more than the `spec` pin of graph"
    );
}

/// A build changes its service's snapshot entry only together with what its `spec` pin reads.
pub(crate) fn build_changes_its_snapshot_entry_only_with_its_pin() {
    let tree = Tree::new("owned-snapshot-entry");
    tree.install_engine();
    let (_, _, pinned) = pin_graph(&tree);
    let name = "      name: Microsoft Graph\n";
    let registry = |commit: &str| {
        let spec = format!(
            "{name}      commit: {commit}\n      api_version: \"1.0\"\n      files:\n        - stable/1.0/graph.json\n"
        );
        pinned.replacen(name, &spec, 1)
    };
    let (old, new) = ("a".repeat(40), "b".repeat(40));
    let entry = |commit: &str| {
        json!({
            "short": "graph",
            "commit": commit,
            "api_version": "1.0",
            "files": ["stable/1.0/graph.json"],
            "newer_stable": ["stable/2.0/graph.json"],
            "operations": [{"id": "Users_Get"}, {"id": "Users_List"}],
        })
    };
    let snapshot = |entries: &[Value]| format!("{}\n", json!({ "services": entries }));
    write(&tree, REGISTRY, &registry(&old));
    write(&tree, SNAPSHOT, &snapshot(&[entry(&old)]));
    let base = commit(&tree.work(), "Pin Graph's files");

    let mut current = entry(&old);
    current["newer_stable"] = json!([]);
    let lost_note = snapshot(&[current]);
    let mut current = entry(&old);
    current["operations"].as_array_mut().unwrap().pop();
    let lost_operation = snapshot(&[current]);
    for (case, text) in [
        ("newer_stable", lost_note),
        ("operation", lost_operation),
        ("entry", snapshot(&[])),
    ] {
        write(&tree, SNAPSHOT, &text);
        let head = commit(&tree.work(), "Damage Graph's snapshot entry");
        let result = check(&tree, &base, &head, "graph");
        assert_eq!(result.code, Some(1), "{case}: {}", result.stderr);
        assert_eq!(
            defects(&result),
            "build-the-fake: pin-not-owned: docs/services/specs.json: the build changes the entry of graph but not the `repository`, `commit`, `api_version`, `files`, or `only_paths` of its `spec` pin; restore the entry the base has",
            "{case}"
        );
    }

    let reformatted = serde_json::to_string_pretty(&json!({ "services": [entry(&old)] })).unwrap();
    write(&tree, SNAPSHOT, &reformatted);
    let unchanged = commit(&tree.work(), "Reformat the snapshot");
    check(&tree, &base, &unchanged, "graph").passes("build-the-fake");

    let mut refreshed = entry(&new);
    refreshed["newer_stable"] = json!([]);
    write(&tree, REGISTRY, &registry(&new));
    write(&tree, SNAPSHOT, &snapshot(&[refreshed]));
    let moved = commit(&tree.work(), "Move Graph's pin and refresh");
    check(&tree, &base, &moved, "graph").passes("build-the-fake");

    let mut counted = entry(&old);
    counted["operations"].as_array_mut().unwrap().pop();
    let only_paths = "      only_paths:\n        stable/1.0/graph.json: [/users]\n";
    write(
        &tree,
        REGISTRY,
        &registry(&old).replacen(name, &format!("{name}{only_paths}"), 1),
    );
    write(&tree, SNAPSHOT, &snapshot(&[counted]));
    let narrowed = commit(&tree.work(), "Count part of Graph's file");
    check(&tree, &base, &narrowed, "graph").passes("build-the-fake");
}

/// A build may not add `unpinned: []` to its service's pin, or keep it with another `commit`,
/// `api_version`, or `files`. A build that changes one of them and names the APIs left out passes,
/// when it also records the version at which the base shows the service as complete.
pub(crate) fn build_may_not_claim_every_api() {
    let tree = Tree::new("owned-every-api");
    tree.install_engine();
    let (_, unclaimed, pinned) = pin_graph(&tree);
    let name = "      name: Microsoft Graph\n";
    let pin = |commit: &str, version: &str, file: &str, unpinned: &str| {
        let spec = format!(
            "{name}      commit: {commit}\n      api_version: \"{version}\"\n      files:\n        - {file}\n      unpinned: {unpinned}\n"
        );
        let registry = pinned.replacen(name, &spec, 1);
        assert_ne!(registry, pinned, "the registry pins Graph");
        registry
    };
    let (old, new) = ("a".repeat(40), "b".repeat(40));
    let refused = |base: &str, head: &str, case: &str| {
        let result = check(&tree, base, head, "graph");
        assert_eq!(result.code, Some(1), "{case}: {}", result.stderr);
        let found = defects(&result);
        assert!(
            found.starts_with(
                "build-the-fake: pin-not-owned: docs/services/services.yaml: the `spec` pin of graph has `unpinned: []`, which only a maintainer adds"
            ) && found.lines().count() == 1,
            "{case}: {found}"
        );
    };

    write(&tree, REGISTRY, &pin(&old, "1.0", "graph.json", "[]"));
    let claimed = commit(&tree.work(), "Claim every API of Graph");
    refused(&unclaimed, &claimed, "added");

    for (case, registry) in [
        ("commit", pin(&new, "1.0", "graph.json", "[]")),
        ("api_version", pin(&old, "2.0", "graph.json", "[]")),
        ("files", pin(&old, "1.0", "users.json", "[]")),
    ] {
        write(&tree, REGISTRY, &registry);
        let head = commit(&tree.work(), "Change Graph's pin and keep the claim");
        refused(&claimed, &head, case);
    }

    write(&tree, REGISTRY, &pin(&new, "1.0", "graph.json", "[Groups]"));
    let named = commit(&tree.work(), "Name the API that Graph's pin leaves out");
    check(&tree, &claimed, &named, "graph").passes("build-the-fake");

    let table = format!(
        "{COUNTS_START}\n| ✅ | [Microsoft Graph](services/graph/README.md) |\n{COUNTS_END}\n"
    );
    write(&tree, REGISTRY, &pin(&old, "1.0", "graph.json", "[]"));
    write(&tree, SERVICES, &table);
    let complete = commit(&tree.work(), "Show Graph as complete");
    let moved = pin(&new, "2.0", "graph.json", "[Groups]");
    write(&tree, REGISTRY, &moved);
    let unrecorded = commit(&tree.work(), "Move Graph's pin");
    let result = check(&tree, &complete, &unrecorded, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        defects(&result),
        "build-the-fake: pin-not-owned: docs/services/services.yaml: the `spec` pin of graph needs `complete_as_of: \"1.0\"`, the version at which the base shows the service as complete, because the build takes away its empty `unpinned` list"
    );
    let recorded = moved.replacen(name, &format!("{name}      complete_as_of: \"1.0\"\n"), 1);
    write(&tree, REGISTRY, &recorded);
    let head = commit(
        &tree.work(),
        "Record the version at which Graph was complete",
    );
    check(&tree, &complete, &head, "graph").passes("build-the-fake");
}

/// A build may change the services page only between the coverage table's markers, from the
/// contract that shares the page. A change before or after the table fails, and so does a page
/// that loses a marker, repeats one, or moves the table over other text.
pub(crate) fn build_may_change_only_the_coverage_table() {
    let tree = Tree::new("owned-services-page");
    tree.install_engine();
    let (base, table) = history(&tree, &["crates/azure-double/src/graph.rs", SERVICES]);
    let page = content(SERVICES, "after");
    let outside = "docs/services.md: the build changes more than the coverage table";
    let markers = "docs/services.md doesn't hold one coverage table between its markers";
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(table);
    validate(&tree, &build, UNBUILT, "graph").passes("build-the-fake");

    for (change, text, expected) in [
        (
            "before the table",
            page.replace("# Services\n", "# Services\n\nGraph works.\n"),
            outside,
        ),
        (
            "after the table",
            page.replace("## Not emulated\n", ""),
            outside,
        ),
        (
            "table moved below the heading",
            format!("# Services\n\n## Not emulated\n\n{COUNTS_START}\nafter\n{COUNTS_END}\n"),
            outside,
        ),
        ("no start marker", page.replace(COUNTS_START, ""), markers),
        ("no end marker", page.replace(COUNTS_END, ""), markers),
        (
            "second table",
            format!("{page}{COUNTS_START}\n{COUNTS_END}\n"),
            markers,
        ),
        (
            "text kept between two start markers",
            page.replace(COUNTS_START, &format!("{COUNTS_START}\n{COUNTS_START}")),
            markers,
        ),
    ] {
        write(&tree, SERVICES, &text);
        build["commit"] = json!(commit(&tree.work(), change));
        let result = validate(&tree, &build, UNBUILT, "graph");
        assert_eq!(result.code, Some(1), "{change}: {}", result.stderr);
        assert_eq!(
            defects(&result),
            format!("build-the-fake: table-not-owned: {expected}"),
            "{change}"
        );
    }

    fs::remove_file(tree.work().join(SERVICES)).unwrap();
    build["commit"] = json!(commit(&tree.work(), "page removed"));
    validate(&tree, &build, UNBUILT, "graph")
        .names(&format!("build-the-fake: table-not-owned: {markers}"));
}

/// The services page with a list of emulated services and `rows` under Not Emulated.
fn not_emulated_page(rows: &str) -> String {
    let page = content(SERVICES, "count").replace(
        "# Services\n",
        "# Services\n\n## Emulated Services\n\n- Key Vault\n",
    );
    format!("{page}\n{START}\n| Area | Services |\n|---|---|\n{rows}{END}\n")
}

/// A build removes its own service from the table of services that aren't emulated, alone in its
/// row or not, also while it updates the coverage table. It can't remove or change another
/// service's entry, reword its own, or change other text with the removal. A run pinned to
/// contract 53 or earlier can't remove any entry.
pub(crate) fn build_may_remove_only_itself_from_not_emulated() {
    let graph = "[Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview)";
    let table = not_emulated_page;
    let outside = "docs/services.md: the build changes more than the coverage table and its own service's entry under Not Emulated";
    let shared = table(&format!(
        "| Identity | Azure Files, {graph}, Azure Batch |\n"
    ));
    let alone = table(&format!(
        "| Identity | {graph} |\n| Other | Azure Batch |\n"
    ));
    let tree = Tree::new("owned-not-emulated");
    tree.install_engine();
    history(&tree, &["crates/azure-double/src/graph.rs", SERVICES]);
    let mut build = recorded();
    let recounted =
        table("| Identity | Azure Files, Azure Batch |\n").replace("\ncount\n", "\nrecount\n");
    for (change, before, after, accepted) in [
        (
            "own entry with the coverage table",
            &shared,
            recounted.clone(),
            true,
        ),
        (
            "emulated list edited with the removal and the coverage table",
            &shared,
            recounted.replace("- Key Vault\n", "- Key Vault\n- Microsoft Graph\n"),
            false,
        ),
        (
            "own entry among others",
            &shared,
            table("| Identity | Azure Files, Azure Batch |\n"),
            true,
        ),
        (
            "own entry alone in its row",
            &alone,
            table("| Other | Azure Batch |\n"),
            true,
        ),
        (
            "another entry",
            &shared,
            table(&format!("| Identity | Azure Files, {graph} |\n")),
            false,
        ),
        (
            "own and another entry",
            &shared,
            table("| Identity | Azure Batch |\n"),
            false,
        ),
        (
            "another entry reworded with the removal",
            &shared,
            table("| Identity | Azure File Storage, Azure Batch |\n"),
            false,
        ),
        (
            "own entry reworded",
            &shared,
            shared.replace(graph, "Microsoft Graph"),
            false,
        ),
        (
            "text changed with the removal",
            &shared,
            table("| Identity | Azure Files, Azure Batch |\n").replace("# Services\n", "# All\n"),
            false,
        ),
        (
            "markers removed with the entry",
            &shared,
            table("| Identity | Azure Files, Azure Batch |\n").replace(START, ""),
            false,
        ),
    ] {
        write(&tree, SERVICES, before);
        build["base"] = json!(commit(&tree.work(), "Base page"));
        write(&tree, SERVICES, &after);
        build["commit"] = json!(commit(&tree.work(), change));
        let result = draft(&tree, &build, "54");
        if accepted {
            assert_eq!(result.code, Some(0), "{change}: {}", result.stderr);
            let pinned = draft(&tree, &build, "53");
            assert_eq!(pinned.code, Some(1), "{change}: {}", pinned.stderr);
            assert_eq!(
                defects(&pinned),
                "build-the-fake: table-not-owned: docs/services.md: the build changes more than the coverage table",
                "{change}"
            );
        } else {
            assert_eq!(result.code, Some(1), "{change}: {}", result.stderr);
            assert_eq!(
                defects(&result),
                format!("build-the-fake: table-not-owned: {outside}"),
                "{change}"
            );
        }
    }
}

/// Writes `count` as the services page's coverage table and commits only that page, not what the
/// check left in the worktree. Returns the commit.
fn commit_count(tree: &Tree, count: &str) -> String {
    let work = tree.work();
    write(tree, SERVICES, &content(SERVICES, count));
    let message = "Change a count";
    git(&work, &["add", SERVICES]);
    git(
        &work,
        &["commit", "--quiet", "--no-verify", "--message", message],
    );
    git(&work, &["rev-parse", "HEAD"])
}

/// The coverage table counts every pinned service, so a build that changes the services page passes
/// `cargo xtask coverage --check` even when its own service has no `spec` pin. A build that leaves
/// the page alone and has no pin doesn't run it.
pub(crate) fn build_without_a_pin_may_not_change_a_count() {
    let tree = Tree::new("owned-services-count");
    tree.install_engine();
    let (base, code) = history(&tree, &["crates/azure-double/src/graph.rs"]);
    let findings = tree.work().join("findings");
    fs::write(
        &findings,
        "docs/services.md has a stale coverage table. Run `cargo xtask coverage`.\n",
    )
    .unwrap();
    check(&tree, &base, &code, "graph").passes("build-the-fake");

    let count = commit_count(&tree, "another count");
    let result = check(&tree, &base, &count, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let found = defects(&result);
    assert!(
        found.starts_with(
            "build-the-fake: operations-check: docs/services.md has a stale coverage table."
        ),
        "{found}"
    );
    fs::remove_file(&findings).unwrap();
    check(&tree, &base, &count, "graph").passes("build-the-fake");
}

/// The check reads the committed services page, so a wrong count that is corrected only in the
/// worktree stays a finding until the correction is committed.
pub(crate) fn a_count_corrected_only_in_the_worktree_is_still_wrong() {
    let tree = Tree::new("owned-services-uncommitted");
    tree.install_engine();
    let (base, _) = history(&tree, &["crates/azure-double/src/graph.rs"]);
    let wrong = commit_count(&tree, WRONG_COUNT);
    let stale = "build-the-fake: operations-check: docs/services.md has a stale coverage table.";
    let result = check(&tree, &base, &wrong, "graph");
    assert!(defects(&result).starts_with(stale), "{}", result.stderr);

    write(&tree, SERVICES, &content(SERVICES, "the right count"));
    let result = check(&tree, &base, &wrong, "graph");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(defects(&result).starts_with(stale), "{}", result.stderr);

    let right = commit_count(&tree, "the right count");
    check(&tree, &base, &right, "graph").passes("build-the-fake");
}

const GUIDE: &str = "docs/guide.md";
const BUILT: &str = "crates/azure-double/src/graph.rs";
/// The run that retains the replay of its docs step and the rebuild after it.
const RETAINED: &str = "state/runs/r1";

/// Graph's row of the services list.
const GRAPH_ROW: &str = "| [Microsoft Graph](services/graph/README.md) |\n";

/// The services page with `rows` under its list of emulated services.
fn listed(rows: &str) -> String {
    format!(
        "{}\n## Emulated Services\n\n| Service |\n| --- |\n| [Other](services/other/README.md) |\n{rows}",
        content(SERVICES, "before")
    )
}

/// A run whose docs step committed guide text and Graph's row of the services list after
/// Graph's build, and whose replay of that page then ran. Returns the build's base and the
/// replay's output.
fn documented(tree: &Tree) -> (String, String) {
    documented_with(tree, &listed(GRAPH_ROW))
}

/// [`documented`] for a docs step that commits `page` as the services page.
fn documented_with(tree: &Tree, page: &str) -> (String, String) {
    tree.install_engine();
    history(tree, &[BUILT]);
    let work = tree.work();
    write(tree, SERVICES, &listed(""));
    write(tree, GUIDE, "# Guide\n\nGraph is planned.\n");
    let base = commit(&work, "Base");
    write(tree, BUILT, "built\n");
    commit(&work, "Build");
    write(tree, GUIDE, "# Guide\n\nGraph is documented.\n");
    write(tree, SERVICES, page);
    commit(&work, "Document Graph");

    let replayed = {
        script_acceptance(tree, 0, &fixture("run-acceptance"));
        let docs = tree.write("docs", &fixture("write-service-docs"));
        let evaluation = tree.write("evaluation", &fixture("check-and-repair"));
        let acceptance = tree.write("acceptance", &fixture("run-acceptance"));
        tree.prompts(&[
            "--replay-demonstrations",
            "--docs",
            docs.to_str().unwrap(),
            "--evaluation",
            evaluation.to_str().unwrap(),
            "--acceptance",
            acceptance.to_str().unwrap(),
        ])
    };
    assert_eq!(replayed.code, Some(0), "{}", replayed.stderr);
    (base, replayed.stdout)
}

/// Keeps `replayed` as the output the run's replay-demonstrations step passed with.
fn retain(tree: &Tree, replayed: &str) {
    let run = tree.root.join(RETAINED);
    let cited = "runs/r1/steps/replay-demonstrations/1/output.json";
    let output = tree.root.join("state").join(cited);
    fs::create_dir_all(output.parent().unwrap()).unwrap();
    fs::write(output, replayed).unwrap();
    fs::create_dir_all(run.join("record")).unwrap();
    let record = json!({ "results": [
        { "step": "replay-demonstrations", "passed": true, "output": cited }
    ] });
    fs::write(run.join("record/1.json"), record.to_string()).unwrap();
}

/// Commits `contents` as the file `path` in a rebuild and runs the build-the-fake check on the
/// rebuild's output, which the run retains.
fn rebuild(tree: &Tree, base: &str, path: &str, contents: &str) -> Checked {
    write(tree, path, contents);
    let work = tree.work();
    git(&work, &["add", path]);
    git(
        &work,
        &["commit", "--quiet", "--no-verify", "-m", "Rebuild"],
    );
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(git(&work, &["rev-parse", "HEAD"]));
    let registration = json!({ "service": "graph", "base": base, "commit": base });
    let based = Based {
        target: base,
        crates: base,
        registration: Some(&registration),
    };
    let mut args = arguments(tree, &build, &build, UNBUILT, "graph", &based);
    let at = args.iter().position(|arg| arg == "--output").unwrap() + 1;
    let retained = tree.root.join(RETAINED).join("steps/build-the-fake/2");
    fs::create_dir_all(&retained).unwrap();
    fs::copy(&args[at], retained.join("output.json")).unwrap();
    args[at] = retained.join("output.json").display().to_string();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts_env(&args, &[])
}

/// A rebuild after the docs step committed keeps the guide text and services row that step
/// left. Without the run's passed replay, the build's own rules refuse both.
pub(crate) fn a_rebuild_keeps_what_the_docs_step_committed() {
    let tree = Tree::new("owned-after-docs");
    let (base, replayed) = documented(&tree);
    let before = rebuild(&tree, &base, BUILT, "rebuilt\n");
    before.names(&format!("build-the-fake: path-not-owned: {GUIDE}"));
    before.names("build-the-fake: table-not-owned: ");

    retain(&tree, &replayed);
    rebuild(&tree, &base, BUILT, "repaired\n").passes("build-the-fake");
}

/// A rebuild compares the services page with its base, so it may restore another service's row
/// that the docs step changed, and keeping that change fails.
pub(crate) fn a_rebuild_may_restore_another_services_row() {
    let tree = Tree::new("owned-after-docs-row");
    let changed = listed(GRAPH_ROW).replace("[Other]", "[Another]");
    let (base, replayed) = documented_with(&tree, &changed);
    retain(&tree, &replayed);
    let kept = rebuild(&tree, &base, BUILT, "rebuilt\n");
    kept.names("build-the-fake: table-not-owned: ");

    rebuild(&tree, &base, SERVICES, &listed(GRAPH_ROW)).passes("build-the-fake");
}

/// A rebuild may not change the guides the docs step edited further, or another service's row of
/// the services list. It may change its own service's row.
pub(crate) fn a_rebuild_may_not_change_the_docs_step_files_further() {
    let tree = Tree::new("owned-after-docs-changed");
    let (base, replayed) = documented(&tree);
    retain(&tree, &replayed);
    let page = fs::read_to_string(tree.work().join(SERVICES)).unwrap();

    let result = rebuild(&tree, &base, GUIDE, "# Guide\n\nRewritten.\n");
    assert_eq!(
        defects(&result),
        format!("build-the-fake: path-not-owned: {GUIDE}")
    );
    rebuild(&tree, &base, GUIDE, "# Guide\n\nGraph is documented.\n").passes("build-the-fake");

    let own = page.replace("[Microsoft Graph]", "[Microsoft Graph (all of it)]");
    rebuild(&tree, &base, SERVICES, &own).passes("build-the-fake");
    let other = own.replace("[Other]", "[Another]");
    let result = rebuild(&tree, &base, SERVICES, &other);
    assert_eq!(
        defects(&result),
        "build-the-fake: table-not-owned: docs/services.md: the build changes more than the \
         coverage table"
    );
}

/// A rebuild that keeps the guide the docs step committed and also changes a file outside its
/// lane is refused for that file alone, whether it's a platform file or a guide the docs step
/// didn't edit.
pub(crate) fn a_rebuild_keeps_the_docs_step_guide_beside_a_refused_file() {
    let tree = Tree::new("owned-after-docs-beside");
    let (base, replayed) = documented(&tree);
    retain(&tree, &replayed);
    let platform = "crates/azure-double/src/server/routes.rs";
    let guide = "docs/other.md";

    let result = rebuild(&tree, &base, platform, "routed\n");
    assert_eq!(
        defects(&result),
        format!("build-the-fake: path-not-owned: {platform}")
    );
    let result = rebuild(&tree, &base, guide, "# Other\n\nGraph is here too.\n");
    assert_eq!(
        defects(&result),
        format!(
            "build-the-fake: path-not-owned: {platform}\nbuild-the-fake: path-not-owned: {guide}"
        )
    );
}

/// A rebuild may change its own service's row of the services list, but a change beside it to
/// the list's header row or to a line of the list that isn't a row is refused.
pub(crate) fn a_rebuild_may_change_its_own_row_but_not_the_list_around_it() {
    let tree = Tree::new("owned-after-docs-row-beside");
    let (base, replayed) = documented(&tree);
    retain(&tree, &replayed);
    let page = fs::read_to_string(tree.work().join(SERVICES)).unwrap();
    let own = page.replace("[Microsoft Graph]", "[Microsoft Graph (all of it)]");
    let refused = "build-the-fake: table-not-owned: docs/services.md: the build changes more \
                   than the coverage table";

    let list = "## Emulated Services\n\n| Service |\n| --- |\n";
    let header = own.replacen(
        list,
        &list.replace("| Service |", "| Emulated service |"),
        1,
    );
    assert_eq!(defects(&rebuild(&tree, &base, SERVICES, &header)), refused);
    let note = own.replacen(list, &format!("{list}Graph is listed first.\n"), 1);
    assert!(header != own && note != own);
    assert_eq!(defects(&rebuild(&tree, &base, SERVICES, &note)), refused);
    rebuild(&tree, &base, SERVICES, &own).passes("build-the-fake");
}

/// A branch check that fails after the docs step returns the run to a build that removes what it
/// names and keeps the docs step's commit, and both the build's check and the branch check pass.
pub(crate) fn a_rebuild_after_a_failed_branch_check_passes() {
    let tree = Tree::new("owned-after-branch");
    let (base, replayed) = documented(&tree);
    retain(&tree, &replayed);
    let stray = "crates/azure-double/src/arm/stray.rs";
    let work = tree.work();
    // The stand-in replay's suite files are no part of the branch.
    fs::remove_dir_all(work.join("tests/acceptance/resource-groups")).unwrap();
    write(&tree, stray, "stray\n");
    commit(&work, "Stray file");
    let inputs = branch::inputs("graph", &base);
    branch::check_branch(&tree, &inputs)
        .1
        .names(&format!("check-branch: path-not-owned: {stray}"));

    git(&work, &["rm", "--quiet", stray]);
    rebuild(&tree, &base, BUILT, "repaired\n").passes("build-the-fake");
    branch::check_branch(&tree, &inputs)
        .1
        .passes("check-branch");
}

/// The branch check reports another service's row that the docs step changed, and the rebuild that
/// restores it passes both checks.
pub(crate) fn a_rebuild_after_a_failed_branch_check_restores_another_services_row() {
    let tree = Tree::new("owned-after-branch-row");
    let changed = listed(GRAPH_ROW).replace("[Other]", "[Another]");
    let (base, replayed) = documented_with(&tree, &changed);
    retain(&tree, &replayed);
    // The stand-in replay's suite files are no part of the branch.
    fs::remove_dir_all(tree.work().join("tests/acceptance/resource-groups")).unwrap();
    let inputs = branch::inputs("graph", &base);
    branch::check_branch(&tree, &inputs)
        .1
        .names("check-branch: table-not-owned: ");

    rebuild(&tree, &base, SERVICES, &listed(GRAPH_ROW)).passes("build-the-fake");
    branch::check_branch(&tree, &inputs)
        .1
        .passes("check-branch");
}

/// The check's defect lines, without the lines that report the build image it provisioned.
fn defects(result: &Checked) -> String {
    result
        .stderr
        .lines()
        .filter(|line| {
            !line.starts_with("Build image run ID: ")
                && !line.starts_with("Provisioning the build image ")
                && !line.starts_with("Provisioning log: ")
                && !line.starts_with("Engine socket: ")
                && !line.starts_with("Worktree mount: ")
                && !line.starts_with("Run storage mount: ")
                && !line.starts_with("The coverage task runs: ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const SERVICES: &str = "docs/services.md";
const COUNTS_START: &str = "<!-- coverage:start -->";
const COUNTS_END: &str = "<!-- coverage:end -->";
const REGISTRY: &str = "docs/services/services.yaml";
const SNAPSHOT: &str = "docs/services/specs.json";

/// Makes the tree's copy a Git repository whose last commit, the build's, pins Graph's
/// specification and adds Graph's snapshot entry. Returns the base, the build commit, and the
/// pinned registry.
pub(crate) fn pin_graph(tree: &Tree) -> (String, String, String) {
    let (base, _) = history(tree, &["docs/services/graph/routes.md"]);
    let registry = fs::read_to_string(tree.work().join(REGISTRY)).unwrap();
    let pinned = registry.replacen(
        "      - tests/acceptance/graph/**\n",
        "      - tests/acceptance/graph/**\n    spec:\n      name: Microsoft Graph\n",
        1,
    );
    assert_ne!(
        pinned, registry,
        "the registry lists Graph's acceptance tests"
    );
    write(tree, REGISTRY, &pinned);
    write(tree, SNAPSHOT, "{\"services\": [{\"short\": \"graph\"}]}\n");
    let own = commit(&tree.work(), "Pin Graph");
    (base, own, pinned)
}

/// A run on a contract from before `base` returns no base, and its changed files aren't checked.
pub(crate) fn earlier_contract_skips_the_path_check() {
    let tree = Tree::new("owned-earlier");
    let (_, head) = history(&tree, CHANGED);
    let mut build = recorded();
    build["commit"] = json!(head);
    validate(&tree, &build, "2", "graph").passes("build-the-fake");
}

fn write(tree: &Tree, path: &str, contents: &str) {
    let file = tree.work().join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

/// Runs the workflow's build-the-fake validation on the recorded build at `head` from `base`,
/// under [`UNBUILT`].
fn check(tree: &Tree, base: &str, head: &str, service: &str) -> Checked {
    check_under(tree, base, head, service, UNBUILT, &[])
}

/// Runs the workflow's build-the-fake validation on the recorded build at `head` from `base`,
/// under `contract` and with the environment variables `vars`.
pub(crate) fn check_under(
    tree: &Tree,
    base: &str,
    head: &str,
    service: &str,
    contract: &str,
    vars: &[(&str, &str)],
) -> Checked {
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(head);
    validate_against(tree, &build, &build, contract, service, vars)
}

/// Runs the workflow's build-the-fake validation, under the contract the workflow passes and
/// with `flags` after its arguments, on the recorded build at `head` from `base`, registered at
/// `base`, with `claim` as the package result the build records.
pub(crate) fn check_claim(
    tree: &Tree,
    base: &str,
    head: &str,
    claim: &str,
    flags: &[&str],
) -> Checked {
    check_claim_with(tree, (base, head), claim, flags, |_| {})
}

/// Runs the check as [`check_under`] does under contract 14, on a build that leaves its first
/// scenario, which covers `operation`, waiting on a question for discovery.
pub(crate) fn check_waiting(tree: &Tree, base: &str, head: &str, operation: &str) -> Checked {
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(head);
    let waiting = &mut build["scenarios"][0];
    waiting["status"] = json!("not-implemented");
    waiting["reason"] = json!("It waits on a question for discovery.");
    let id = waiting["id"].clone();
    build["needs_evidence"] =
        json!({ "discover-behavior": [{ "question": "What happens?", "scenarios": [id] }] });
    let mut listed = build.clone();
    listed["scenarios"][0]["covers"] = json!([operation]);
    validate_against(tree, &build, &listed, "14", "graph", &[])
}

/// Runs the check as [`check_claim`] does, with `vars` in its environment.
pub(crate) fn check_claim_under(
    tree: &Tree,
    base: &str,
    head: &str,
    claim: &str,
    vars: &[(&str, &str)],
) -> Checked {
    let based = (base, base, base);
    claimed(tree, based, head, (claim, &[]), |_| {}, vars)
}

/// Runs the check as [`check_claim`] does, after `change` edits the build's output. The
/// scenarios still lock each scenario the recorded build implemented.
pub(crate) fn check_claim_with(
    tree: &Tree,
    (base, head): (&str, &str),
    claim: &str,
    flags: &[&str],
    change: impl Fn(&mut Value),
) -> Checked {
    let based = (base, base, base);
    claimed(tree, based, head, (claim, flags), change, &[])
}

/// Runs the check as [`check_claim`] does on a run whose earlier steps committed `base` on top of
/// the target base `target`.
pub(crate) fn check_claim_from(tree: &Tree, target: &str, base: &str, head: &str) -> Checked {
    let based = (target, target, base);
    claimed(tree, based, head, ("passed", &[]), |_| {}, &[])
}

/// Runs the check as [`check_claim`] does on a run whose integration step committed `integrated`,
/// where the protocol crates and the build start, and whose `target-base` input is `target`.
pub(crate) fn check_claim_integrated(
    tree: &Tree,
    target: &str,
    integrated: &str,
    head: &str,
) -> Checked {
    let based = (target, integrated, integrated);
    claimed(tree, based, head, ("passed", &[]), |_| {}, &[])
}

/// Runs the check as [`check_claim_with`] does on a run with the target base `target`, whose
/// protocol crates start from `crates` and whose build starts from `base`, with `vars` in its
/// environment.
fn claimed(
    tree: &Tree,
    (target, crates, base): (&str, &str, &str),
    head: &str,
    (claim, flags): (&str, &[&str]),
    change: impl Fn(&mut Value),
    vars: &[(&str, &str)],
) -> Checked {
    let mut build = recorded();
    build["base"] = json!(base);
    build["commit"] = json!(head);
    build["package"]["result"] = json!(claim);
    let mut output = build.clone();
    change(&mut output);
    let registration = json!({ "service": "graph", "base": base, "commit": base });
    let based = Based {
        target,
        crates,
        registration: Some(&registration),
    };
    let mut args = arguments(tree, &output, &build, &current(tree), "graph", &based);
    args.extend(flags.iter().map(|flag| (*flag).to_owned()));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts_env(&args, vars)
}

fn refuses(result: &Checked, path: &str) {
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(
        result.stderr.trim(),
        format!("build-the-fake: path-not-owned: {path}")
    );
}

/// Key Vault's existing crate, page, images, and suite pass, but Entra's crate does not.
pub(crate) fn existing_provider_crate_files_pass_only_for_their_service() {
    let tree = Tree::new("owned-provider-crate");
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    for path in [
        "Cargo.toml",
        "crates/azure-double/Cargo.toml",
        "crates/azure-double-keyvault/Cargo.toml",
        "crates/azure-double-keyvault/src/lib.rs",
        "crates/azure-double-entra/Cargo.toml",
        "crates/azure-double-entra/src/lib.rs",
        "docs/services/key-vault/README.md",
        "tests/acceptance/key-vault/suite.toml",
    ] {
        write(&tree, path, &fs::read_to_string(repo().join(path)).unwrap());
    }
    let base = commit(&work, "Provider files from the workspace");
    for path in [
        "crates/azure-double-keyvault/src/lib.rs",
        "docs/services/key-vault/README.md",
        "tests/acceptance/key-vault/suite.toml",
    ] {
        let mut contents = fs::read_to_string(work.join(path)).unwrap();
        contents.push('\n');
        write(&tree, path, &contents);
    }
    write(
        &tree,
        "docs/services/key-vault/images/example.svg",
        "<svg/>",
    );
    let owned = commit(&work, "Change only Key Vault files");
    check(&tree, &base, &owned, "Azure Key Vault secrets").passes("build-the-fake");

    let unrelated = "crates/azure-double-entra/src/lib.rs";
    let mut contents = fs::read_to_string(work.join(unrelated)).unwrap();
    contents.push('\n');
    write(&tree, unrelated, &contents);
    let mixed = commit(&work, "Also change Entra");
    refuses(&check(&tree, &base, &mixed, "key-vault"), unrelated);
}

/// An ARM path gains crate ownership only after the base has the crate and declares it.
pub(crate) fn synthetic_arm_crate_needs_a_manifest_and_declaration() {
    const SOURCE: &str = "crates/azure-double-arm/src/lib.rs";
    const ARM_MANIFEST: &str = "crates/azure-double-arm/Cargo.toml";
    const EXECUTABLE: &str = "crates/azure-double/Cargo.toml";
    const PACKAGE: &str =
        "[package]\nname = \"azure-double\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    const LINK: &str = "[dependencies]\nazure-double-arm = { path = \"../azure-double-arm\" }\n";
    let tree = Tree::new("owned-synthetic-arm");
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    write(
        &tree,
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
    );
    write(&tree, EXECUTABLE, PACKAGE);
    write(&tree, "crates/azure-double/src/main.rs", "fn main() {}\n");
    let legacy = commit(&work, "Legacy workspace");
    let old_arm = "crates/azure-double/src/arm/fixture.rs";
    write(&tree, old_arm, "// legacy ARM\n");
    let legacy_build = commit(&work, "Change legacy ARM");
    check(&tree, &legacy, &legacy_build, "arm").passes("build-the-fake");

    write(&tree, EXECUTABLE, &format!("{PACKAGE}{LINK}"));
    let missing = commit(&work, "Declare an ARM dependency without a crate");
    write(&tree, SOURCE, "// a directory is not a crate\n");
    let lookalike = commit(&work, "Add an ARM source path without a manifest");
    refuses(&check(&tree, &missing, &lookalike, "arm"), SOURCE);

    write(&tree, EXECUTABLE, PACKAGE);
    write(
        &tree,
        ARM_MANIFEST,
        "[package]\nname = \"azure-double-arm\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    let unlinked = commit(&work, "ARM crate without an executable dependency");
    write(&tree, SOURCE, "pub const FIXTURE: u8 = 1;\n");
    let undeclared_build = commit(&work, "Change undeclared ARM crate");
    refuses(&check(&tree, &unlinked, &undeclared_build, "arm"), SOURCE);

    write(&tree, EXECUTABLE, &format!("{PACKAGE}{LINK}"));
    let registered = commit(&work, "Declare the synthetic ARM crate");
    write(&tree, SOURCE, "pub const FIXTURE: u8 = 2;\n");
    let registered_build = commit(&work, "Change registered ARM crate");
    check(&tree, &registered, &registered_build, "arm").passes("build-the-fake");
    refuses(
        &check(&tree, &registered, &registered_build, "graph"),
        SOURCE,
    );
}

/// A malformed manifest matters only when the build changes the registered crate's files.
pub(crate) fn malformed_relevant_provider_manifests_are_reported() {
    const SOURCE: &str = "crates/azure-double-arm/src/lib.rs";
    const MANIFEST: &str = "crates/azure-double-arm/Cargo.toml";
    const EXECUTABLE: &str = "crates/azure-double/Cargo.toml";
    let tree = Tree::new("owned-malformed-manifest");
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    write(&tree, MANIFEST, "[missing-closing-bracket\n");
    let base = commit(&work, "Malformed provider manifest");
    write(
        &tree,
        "crates/azure-double/src/arm/fixture.rs",
        "// legacy ARM\n",
    );
    let legacy = commit(&work, "Change only legacy ARM");
    check(&tree, &base, &legacy, "arm").passes("build-the-fake");
    write(&tree, SOURCE, "// provider change\n");
    let changed = commit(&work, "Change the registered crate");
    check(&tree, &base, &changed, "arm").names(&format!(
        "build-the-fake: provider-manifest: {MANIFEST} at {base}: invalid TOML"
    ));

    fs::write(work.join(MANIFEST), [0xff]).unwrap();
    let base = commit(&work, "Non-UTF-8 provider manifest");
    write(&tree, SOURCE, "// another provider change\n");
    let changed = commit(&work, "Change the registered crate");
    check(&tree, &base, &changed, "arm").names(&format!(
        "build-the-fake: provider-manifest: {MANIFEST} at {base}: invalid UTF-8"
    ));

    write(&tree, MANIFEST, "[package]\nname = \"azure-double-arm\"\n");
    write(&tree, EXECUTABLE, "[missing-closing-bracket\n");
    let base = commit(&work, "Malformed executable manifest");
    write(&tree, SOURCE, "// executable manifest is needed\n");
    let changed = commit(&work, "Change the registered crate");
    check(&tree, &base, &changed, "arm").names(&format!(
        "build-the-fake: provider-manifest: {EXECUTABLE} at {base}: invalid TOML"
    ));

    write(
        &tree,
        EXECUTABLE,
        "[dependencies]\nazure-double-arm = { path = \"../azure-double-arm\", optional = \"false\" }\n",
    );
    let base = commit(&work, "Dependency with a non-boolean optional field");
    write(
        &tree,
        SOURCE,
        "// malformed dependency does not grant ownership\n",
    );
    let changed = commit(&work, "Change the registered crate");
    check(&tree, &base, &changed, "arm").names(&format!(
        "build-the-fake: provider-manifest: {EXECUTABLE} at {base}: dependency `azure-double-arm` has non-boolean `optional`"
    ));
}

/// Azure Storage's registered page, suite, executable test and provider crate pass a build of
/// Storage, by its short or display name, and none of them passes a build of Key Vault.
pub(crate) fn storage_files_pass_only_for_storage() {
    const PAGE: &str = "docs/services/storage/README.md";
    const SUITE: &str = "tests/acceptance/storage/suite.toml";
    const EXECUTABLE_TEST: &str = "crates/azure-double/tests/storage.rs";
    const SOURCE: &str = "crates/azure-double-storage/src/lib.rs";
    let tree = Tree::new("owned-storage");
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    write(
        &tree,
        "Cargo.toml",
        &fs::read_to_string(repo().join("Cargo.toml")).unwrap(),
    );
    let empty = commit(&work, "Workspace manifest only");
    write(&tree, PAGE, "# Azure Storage\n");
    write(&tree, SUITE, "client = \"azure-cli\"\n");
    write(&tree, EXECUTABLE_TEST, "//! Azure Storage.\n");
    let pages = commit(&work, "Add Storage's page, suite and executable test");
    check(&tree, &empty, &pages, "storage").passes("build-the-fake");

    for path in [
        "crates/azure-double/Cargo.toml",
        "crates/azure-double-storage/Cargo.toml",
        SOURCE,
    ] {
        write(&tree, path, &fs::read_to_string(repo().join(path)).unwrap());
    }
    let base = commit(&work, "Registered Storage crate from the workspace");
    let mut contents = fs::read_to_string(work.join(SOURCE)).unwrap();
    contents.push('\n');
    write(&tree, SOURCE, &contents);
    let build = commit(&work, "Change only Storage's crate");
    check(&tree, &base, &build, "storage").passes("build-the-fake");
    check(&tree, &base, &build, "Azure Storage").passes("build-the-fake");
    refuses(&check(&tree, &base, &build, "key-vault"), SOURCE);
}

/// Azure App Configuration's registered page, suite, executable test and provider crate pass a
/// build of App Configuration, by its short or display name, and none of them passes a build of
/// Key Vault.
pub(crate) fn app_configuration_files_pass_only_for_app_configuration() {
    const PAGE: &str = "docs/services/app-configuration/README.md";
    const SUITE: &str = "tests/acceptance/app-configuration/suite.toml";
    const EXECUTABLE_TEST: &str = "crates/azure-double/tests/app_configuration.rs";
    const SOURCE: &str = "crates/azure-double-app-configuration/src/lib.rs";
    let tree = Tree::new("owned-app-configuration");
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    write(
        &tree,
        "Cargo.toml",
        &fs::read_to_string(repo().join("Cargo.toml")).unwrap(),
    );
    let empty = commit(&work, "Workspace manifest only");
    write(&tree, PAGE, "# Azure App Configuration\n");
    write(&tree, SUITE, "client = \"azure-cli\"\n");
    write(&tree, EXECUTABLE_TEST, "//! App Configuration.\n");
    let pages = commit(
        &work,
        "Add App Configuration's page, suite and executable test",
    );
    check(&tree, &empty, &pages, "app-configuration").passes("build-the-fake");

    for path in [
        "crates/azure-double/Cargo.toml",
        "crates/azure-double-app-configuration/Cargo.toml",
        SOURCE,
    ] {
        write(&tree, path, &fs::read_to_string(repo().join(path)).unwrap());
    }
    let base = commit(
        &work,
        "Registered App Configuration crate from the workspace",
    );
    let mut contents = fs::read_to_string(work.join(SOURCE)).unwrap();
    contents.push('\n');
    write(&tree, SOURCE, &contents);
    let build = commit(&work, "Change only App Configuration's crate");
    check(&tree, &base, &build, "app-configuration").passes("build-the-fake");
    check(&tree, &base, &build, "Azure App Configuration").passes("build-the-fake");
    refuses(&check(&tree, &base, &build, "key-vault"), SOURCE);
}

/// From contract 38, a constant that holds a key an official emulator's publisher documents
/// passes when a comment directly above it cites that page, with or without a locale and past
/// its attributes. The same key uncited, or citing a page that only starts the same, fails as
/// `credential-uncited`, and a fictional key fails as `credential-constant` whatever it cites.
pub(crate) fn published_emulator_keys_pass_only_when_cited() {
    let path = "crates/azure-double/src/graph/queue.rs";
    let checked = startup_credentials(
        "owned-credentials-published",
        path,
        CONTRACT,
        &published_source(),
    );
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let mut found: Vec<&str> = checked
        .stderr
        .lines()
        .filter(|line| line.contains("credential-"))
        .collect();
    found.sort_unstable();
    let mut expected = [
        format!(
            "build-the-fake: credential-uncited: {path}:16: cite https://{AZURITE_PAGE} in a comment above it"
        ),
        format!("build-the-fake: credential-constant: {path}:19"),
        format!(
            "build-the-fake: credential-uncited: {path}:21: cite https://learn.microsoft.com/azure/cosmos-db/emulator in a comment above it"
        ),
    ];
    expected.sort_unstable();
    assert_eq!(found, expected, "{}", checked.stderr);
    hides_source(&checked, &[AZURITE_KEY, COSMOS_KEY, SHORT_KEY]);
}
