//! A new service registers itself before its build. The workflow's `register-service` command
//! writes the registry entry, the provider crate linked from the executable, and the empty test
//! module in a real Git repository holding the workspace's files, and commits them on the
//! protocol crates' commit. The build that starts there passes the ownership check with no hand
//! commit, and its check still refuses a shared file the build doesn't own.
use crate::{
    executable::write_executable,
    owned::{Based, UNBUILT, check_based, check_under, commit, git},
    support::{BEFORE_REGISTERED, Checked, REGISTERED, Tree, WORKFLOW, fixture, repo},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};
use yaml_rust2::YamlLoader;

/// The workspace files registration edits, copied from the repository.
const LINKED: &[&str] = &[
    "Cargo.lock",
    "crates/azure-double/Cargo.toml",
    "crates/azure-double/tests/main.rs",
    "crates/azure-double/tests/registry.rs",
];

/// A service the registry doesn't serve. The product is made up, so no later registration can make
/// it a served service.
pub(crate) const SERVICE: &str = "Azure Contoso Widgets";

/// The short name registration derives from [`SERVICE`].
const SHORT: &str = "contoso-widgets";

/// The test module registration derives from [`SERVICE`].
const MODULE: &str = "contoso_widgets";

/// A protocol registry with one protocol that runs in the server and one that runs in the browser.
const PROTOCOLS: &str = "protocols:
  - name: amqp
    runtime: server
    requires: [listener]
    implementation: crates/azure-double-amqp
  - name: xdm
    runtime: browser
    requires: []
    implementation: portal/protocols/xdm.js
";

/// A Git repository with the workspace files registration edits, at the commit the protocol
/// crates step returned.
pub(crate) fn workspace(test: &str) -> (Tree, String) {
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
pub(crate) fn register(tree: &Tree, service: &str, base: &str) -> Checked {
    let (scope, crates) = (scope(service), crates(base));
    let inputs = [("select-scope", &scope), ("build-protocol-crates", &crates)];
    run(
        tree,
        &substituted(tree, step_list(tree, "command"), &inputs),
    )
}

/// The command's output, which it printed on success.
pub(crate) fn registered(checked: &Checked) -> Value {
    assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    serde_json::from_str(&checked.stdout).unwrap()
}

/// Runs the workflow's `register-service` validation on `output`.
fn validate(tree: &Tree, output: &Value, service: &str, base: &str) -> Checked {
    validate_with(tree, output, service, base, service)
}

/// Runs the workflow's `register-service` validation on `output`, for the scope's `service`,
/// the protocol crates' commit `base`, and scenarios for `described`.
fn validate_with(
    tree: &Tree,
    output: &Value,
    service: &str,
    base: &str,
    described: &str,
) -> Checked {
    let (scope, crates) = (scope(service), crates(base));
    let scenarios = json!({ "service": described, "scenarios": [] });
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
            "short": SHORT,
            "provider_crate": format!("azure-double-{SHORT}"),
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
            &format!("crates/azure-double-{SHORT}/Cargo.toml"),
            &format!("crates/azure-double-{SHORT}/src/lib.rs"),
            "crates/azure-double/Cargo.toml",
            &format!("crates/azure-double/tests/{MODULE}.rs"),
            "crates/azure-double/tests/main.rs",
            "crates/azure-double/tests/registry.rs",
            "docs/services/services.yaml",
        ]
    );

    for (path, contents) in [
        (
            format!("crates/azure-double-{SHORT}/src/lib.rs"),
            "//! Routes.\n",
        ),
        (
            format!("crates/azure-double/tests/{MODULE}.rs"),
            "//! Tests.\n",
        ),
        (
            format!("crates/azure-double/tests/{MODULE}/blobs.rs"),
            "//! Blobs.\n",
        ),
        (
            format!("docs/services/{SHORT}/README.md"),
            "# Azure Contoso Widgets\n",
        ),
        (
            format!("tests/acceptance/{SHORT}/suite.toml"),
            "client = \"curl\"\n",
        ),
        ("Cargo.lock".to_owned(), "# changed\n"),
    ] {
        write(&tree, &path, contents);
    }
    let build = commit(&tree.work(), "Build the new service's fake");
    check_under(&tree, &registration, &build, SERVICE, UNBUILT, &[]).passes("build-the-fake");

    let unrelated = "crates/azure-double/src/cli/start.rs";
    write(&tree, unrelated, "// A listener.\n");
    let mixed = commit(&tree.work(), "Also change the shared start command");
    let checked = check_under(&tree, &registration, &mixed, SERVICE, UNBUILT, &[]);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert_eq!(
        checked.stderr.trim(),
        format!("build-the-fake: path-not-owned: {unrelated}")
    );
}

/// From contract 53 the build of a new service that uses a protocol that runs in the browser
/// changes its own portal module, the module's built files and the module's test. It changes no
/// other file of the portal, and a service whose protocols run in the server changes none.
pub(crate) fn browser_protocol_build_owns_its_portal_module() {
    let step = "build-the-fake";
    let (tree, _) = workspace("register-portal");
    let work = tree.work();
    write(&tree, "factory/protocols.yaml", PROTOCOLS);
    let base = commit(&work, "Register the protocols");
    let registration = registered(&register(&tree, SERVICE, &base));
    let own: [&str; 4] = [
        &format!("portal/extensions/{SHORT}/module.json"),
        &format!("portal/extensions/{SHORT}/page.js"),
        &format!("portal/extensions/modules/{SHORT}/page.js"),
        &format!("portal/extensions/tests/{SHORT}.test.mjs"),
    ];
    let others = [
        "portal/build.mjs",
        &format!("portal/dist/{SHORT}.js"),
        "portal/extensions/build.mjs",
        "portal/extensions/catalog/catalog.js",
        "portal/extensions/modules/catalog/data/all.json",
        "portal/extensions/tests/host.test.mjs",
        &format!("portal/pages/{SHORT}.js"),
        "portal/protocols/xdm.js",
    ];
    for path in own.iter().chain(&others) {
        write(&tree, path, "// Changed.\n");
    }
    let head = commit(&work, "Build the new service's page");
    let mut build = fixture(step);
    build["base"] = registration["commit"].clone();
    build["commit"] = json!(head);
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenarios["service"] = json!(SERVICE);
    let scope = scope(SERVICE);
    let discovery = fixture("discover-behavior");
    let refused = |contract: &str, protocol: &str| -> BTreeSet<String> {
        let crates = json!({
            "base": base,
            "commit": base,
            "protocols": [{ "protocol": protocol, "origin": "existing" }]
        });
        let inputs = [
            ("select-scope", &scope),
            ("write-and-validate-scenarios", &scenarios),
            ("discover-behavior", &discovery),
            ("build-protocol-crates", &crates),
            ("register-service", &registration),
        ];
        tree.check_draft(contract, step, &build, &inputs)
            .stderr
            .lines()
            .filter_map(|line| line.strip_prefix("build-the-fake: path-not-owned: "))
            .map(str::to_owned)
            .collect()
    };
    let others: BTreeSet<String> = others.map(str::to_owned).into();
    let mut every: BTreeSet<String> = own.map(str::to_owned).into();
    every.extend(others.iter().cloned());

    assert_eq!(refused(REGISTERED, "xdm"), others);
    assert_eq!(refused(REGISTERED, "amqp"), every);
    assert_eq!(refused(BEFORE_REGISTERED, "xdm"), every);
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

/// A registered service whose entry lacks its acceptance folder fails the registration's
/// check; the command adds that path alone, and the build may then change the suite.
pub(crate) fn registration_gives_a_served_service_its_acceptance_folder() {
    let (tree, _) = workspace("register-unowned");
    let service = "Azure Key Vault";
    let line = "      - tests/acceptance/key-vault/**";
    edit(&tree, "docs/services/services.yaml", line, "");
    let base = commit(&tree.work(), "An entry without its acceptance folder");
    let unchanged = json!({
        "service": service,
        "short": "key-vault",
        "provider_crate": "azure-double-keyvault",
        "base": base,
        "commit": base,
    });
    validate(&tree, &unchanged, service, &base).names("register-service: acceptance-unowned: ");

    let output = registered(&register(&tree, service, &base));
    let registration = head(&tree);
    assert_eq!(output["commit"], json!(registration));
    validate(&tree, &output, service, &base).passes("register-service");
    assert_eq!(registered(&register(&tree, service, &base)), output);
    assert_eq!(head(&tree), registration);
    let changed = git(&tree.work(), &["diff", "--numstat", &base, &registration]);
    assert!(
        changed.starts_with("1\t") && changed.ends_with("docs/services/services.yaml"),
        "{changed}"
    );

    write(&tree, "tests/acceptance/key-vault/suite.toml", "# suite\n");
    let build = commit(&tree.work(), "Add the acceptance suite");
    check_under(&tree, &registration, &build, service, UNBUILT, &[]).passes("build-the-fake");

    git(
        &tree.work(),
        &["checkout", "--quiet", "--detach", &registration],
    );
    let mut wider = output.clone();
    wider["commit"] = json!(amended(&tree, |tree| edit(
        tree,
        "docs/services/services.yaml",
        "name: Microsoft Graph",
        "name: Microsoft Graph API",
    )));
    fails_with(
        &validate(&tree, &wider, service, &base),
        "registration-differs",
    );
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
        &format!("docs/services/{SHORT}/README.md"),
        "# Contoso Widgets\n",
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

/// The defect codes `checked` printed, one per line as `STEP: CODE: DETAIL`.
fn codes(checked: &Checked) -> BTreeSet<String> {
    checked
        .stderr
        .lines()
        .filter_map(|line| line.split(": ").nth(1))
        .map(str::to_owned)
        .collect()
}

/// Asserts the command refused `service` with exactly the code `code`, and left `HEAD` at `at`
/// and the working tree's status as `status`.
fn refuses(tree: &Tree, service: &str, base: &str, code: &str, (at, status): (&str, &str)) {
    let checked = register(tree, service, base);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert_eq!(
        codes(&checked),
        BTreeSet::from([code.to_owned()]),
        "{}",
        checked.stderr
    );
    assert_eq!(head(tree), at);
    assert_eq!(git(&tree.work(), &["status", "--porcelain"]), status);
}

/// From contract 21, so under the workflow's contract too, the build starts from the
/// registration's commit, not the protocol crates': a build from the protocol crates' commit
/// fails `base-mismatch`, and a build with no registration fails `input-missing`. The tree holds
/// no package that builds, so the build is checked under [`UNBUILT`].
pub(crate) fn contract_21_build_starts_from_the_registration() {
    let (tree, base) = workspace("register-based");
    let output = registered(&register(&tree, SERVICE, &base));
    let registration = head(&tree);
    assert_ne!(registration, base);
    write(
        &tree,
        &format!("docs/services/{SHORT}/README.md"),
        "# Contoso Widgets\n",
    );
    let build = commit(&tree.work(), "Build");
    let workflow: u8 = contract(&tree).parse().unwrap();
    assert!(workflow >= 21, "the workflow passes contract {workflow}");
    let under = UNBUILT;
    let from = |registration| Based {
        target: &base,
        crates: &base,
        registration,
    };

    check_based(
        &tree,
        (&registration, &build),
        SERVICE,
        under,
        &from(Some(&output)),
    )
    .passes("build-the-fake");
    check_based(&tree, (&base, &build), SERVICE, under, &from(Some(&output))).names(&format!(
        "build-the-fake: base-mismatch: the build starts from {base}, not the registration's \
         commit {registration}"
    ));
    check_based(&tree, (&registration, &build), SERVICE, under, &from(None))
        .names("build-the-fake: input-missing: register-service");
}

/// The command refuses a working tree that moved from the protocol crates' commit or holds
/// changes, a crate or test module that already exists, and a name that leaves no short name,
/// each with its own code, and writes nothing.
pub(crate) fn registration_refuses_each_unready_tree() {
    let (tree, base) = workspace("register-moved");
    write(&tree, "README.md", "# Moved\n");
    let moved = commit(&tree.work(), "Move on");
    refuses(&tree, SERVICE, &base, "head-moved", (&moved, ""));

    let (tree, base) = workspace("register-dirty");
    write(&tree, "Cargo.lock", "# changed\n");
    refuses(
        &tree,
        SERVICE,
        &base,
        "worktree-dirty",
        (&base, "M Cargo.lock"),
    );

    let (tree, _) = workspace("register-crate");
    write(
        &tree,
        &format!("crates/azure-double-{SHORT}/README.md"),
        "# Taken\n",
    );
    let base = commit(&tree.work(), "Take the crate");
    refuses(&tree, SERVICE, &base, "crate-taken", (&base, ""));

    let (tree, _) = workspace("register-module");
    write(
        &tree,
        &format!("crates/azure-double/tests/{MODULE}.rs"),
        "//! Taken.\n",
    );
    let base = commit(&tree.work(), "Take the test module");
    refuses(&tree, SERVICE, &base, "test-module-taken", (&base, ""));

    let (tree, base) = workspace("register-empty");
    refuses(&tree, "Microsoft !!!", &base, "short-empty", (&base, ""));
}

/// A short name whose test module would start with a digit or be a Rust keyword can't be
/// declared with `mod`, so the command refuses it before writing anything.
pub(crate) fn registration_refuses_a_short_name_that_isnt_a_module() {
    let (tree, base) = workspace("register-invalid");
    for service in ["Azure 365 Things", "Azure Type", "Microsoft Async"] {
        refuses(&tree, service, &base, "short-invalid", (&base, ""));
    }
}

/// Select-scope refuses a new service's name with a parenthesized part under every contract, and
/// gives the plain name. A plain name passes, and so does a registered service's name before one.
/// The new names use a made-up product, so no later registration can make them a served service.
pub(crate) fn new_service_name_has_no_parenthesized_part() {
    let tree = Tree::new("scope-parenthesized");
    let mut scope = fixture("select-scope");
    for (service, wanted) in [
        ("Azure Contoso (Microsoft.Contoso)", "`Azure Contoso`"),
        ("Azure (new (v2)) Contoso", "`Azure Contoso`"),
        ("Azure Contoso (Microsoft.Contoso", "`Azure Contoso`"),
        ("(Microsoft.Contoso)", "the product's plain name"),
    ] {
        scope["service"] = json!(service);
        let refusal = format!(
            "select-scope: service-parenthesized: `{service}`: a new service's crate and test \
             names come from its name, so write {wanted}, without"
        );
        tree.check_with("select-scope", &scope, &[]).names(&refusal);
        tree.check_pinned("select-scope", &scope, &[])
            .names(&refusal);
    }
    for service in ["Azure Contoso", "Azure Key Vault (Microsoft.KeyVault)"] {
        scope["service"] = json!(service);
        tree.check_with("select-scope", &scope, &[])
            .passes("select-scope");
    }
}

/// A run whose scope passed with a parenthesized name can't change it, so that scope still passes
/// when a route back returns it, and its registration still succeeds and validates.
pub(crate) fn accepted_parenthesized_name_still_registers() {
    let service = "Azure Contoso (Microsoft.Contoso)";
    let (tree, base) = workspace("register-parenthesized");
    let mut scope = fixture("select-scope");
    scope["service"] = json!(service);
    tree.check_with("select-scope", &scope, &[("select-scope", &scope)])
        .passes("select-scope");

    let output = registered(&register(&tree, service, &base));
    assert_eq!(output["short"], "contoso-microsoft-contoso");
    validate(&tree, &output, service, &base).passes("register-service");
}

/// Registration commits without the repository's hooks, so a hook that is on builds nothing.
pub(crate) fn registration_runs_no_commit_hook() {
    let (tree, base) = workspace("register-hook");
    write_executable(
        &tree.work().join(".git/hooks/pre-commit"),
        "#!/bin/sh\nexit 1\n",
    );
    registered(&register(&tree, SERVICE, &base));
    assert_ne!(head(&tree), base);
}

/// A commit that fails leaves the working tree as it was, so the next run registers again
/// rather than reading the partial registration as an earlier run's.
pub(crate) fn failed_registration_commit_leaves_the_tree_clean() {
    let (tree, base) = workspace("register-failed");
    git(&tree.work(), &["config", "user.name", ""]);
    let checked = register(&tree, SERVICE, &base);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert_eq!(head(&tree), base);
    assert_eq!(git(&tree.work(), &["status", "--porcelain"]), "");

    git(&tree.work(), &["config", "user.name", "Factory Test"]);
    let output = registered(&register(&tree, SERVICE, &base));
    assert_ne!(head(&tree), base);
    validate(&tree, &output, SERVICE, &base).passes("register-service");
}

/// Amends the registration commit after `change` edits the working tree, and returns the new
/// commit.
fn amended(tree: &Tree, change: impl FnOnce(&Tree)) -> String {
    change(tree);
    git(
        &tree.work(),
        &["commit", "--quiet", "--all", "--amend", "--no-edit"],
    );
    head(tree)
}

/// `path` in the working tree with `from` replaced by `to`.
fn edit(tree: &Tree, path: &str, from: &str, to: &str) {
    let file = tree.work().join(path);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(from), "{path} has no `{from}`");
    fs::write(&file, text.replacen(from, to, 1)).unwrap();
}

/// Asserts the registration check named `code` among its defects.
fn fails_with(checked: &Checked, code: &str) {
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert!(
        codes(checked).contains(code),
        "no `{code}` in:\n{}",
        checked.stderr
    );
}

/// The registration check refuses each hand-made commit or output that isn't the registration
/// the command makes, with the code for what is wrong.
pub(crate) fn registration_check_refuses_each_hand_made_registration() {
    let registered_in = |test: &str| {
        let (tree, base) = workspace(test);
        let output = registered(&register(&tree, SERVICE, &base));
        (tree, base, output)
    };

    // Another entry changed beside the new one.
    let (tree, base, mut output) = registered_in("register-check-registry");
    output["commit"] = json!(amended(&tree, |tree| edit(
        tree,
        "docs/services/services.yaml",
        "name: Microsoft Graph",
        "name: Microsoft Graph API",
    )));
    fails_with(
        &validate(&tree, &output, SERVICE, &base),
        "registry-changed",
    );

    // The executable doesn't link the provider crate.
    let (tree, base, mut output) = registered_in("register-check-link");
    output["commit"] = json!(amended(&tree, |tree| edit(
        tree,
        "crates/azure-double/Cargo.toml",
        &format!(
            "azure-double-{SHORT} = {{ version = \"0.1.0\", path = \"../azure-double-{SHORT}\" }}"
        ),
        "",
    )));
    let checked = validate(&tree, &output, SERVICE, &base);
    fails_with(&checked, "crate-undeclared");
    fails_with(&checked, "registration-differs");

    // A generated file that isn't the one registration writes.
    let (tree, base, mut output) = registered_in("register-check-differs");
    output["commit"] = json!(amended(&tree, |tree| write(
        tree,
        &format!("crates/azure-double-{SHORT}/src/lib.rs"),
        "//! Routes.\n",
    )));
    validate(&tree, &output, SERVICE, &base).names(&format!(
        "register-service: registration-differs: \
         crates/azure-double-{SHORT}/src/lib.rs at "
    ));

    let (tree, base, output) = registered_in("register-check-output");
    let registration = head(&tree);
    let mut other = output.clone();
    other["service"] = json!("Azure Key Vault");
    fails_with(&validate(&tree, &other, SERVICE, &base), "service-mismatch");
    let mut other = output.clone();
    other["base"] = json!(registration);
    fails_with(&validate(&tree, &other, SERVICE, &base), "base-mismatch");
    let mut other = output.clone();
    other["provider_crate"] = json!("azure-double-keyvault");
    fails_with(
        &validate(&tree, &other, SERVICE, &base),
        "provider-crate-mismatch",
    );
    fails_with(
        &validate_with(&tree, &output, SERVICE, &base, "Azure Key Vault"),
        "scenarios-unserved",
    );

    // A registration that doesn't descend from the protocol crates' commit.
    git(&tree.work(), &["checkout", "--quiet", "--detach", &base]);
    write(&tree, "README.md", "# Elsewhere\n");
    let elsewhere = commit(&tree.work(), "Protocol crates elsewhere");
    let mut other = output.clone();
    other["base"] = json!(elsewhere);
    fails_with(
        &validate(&tree, &other, SERVICE, &elsewhere),
        "registration-unrooted",
    );
}
