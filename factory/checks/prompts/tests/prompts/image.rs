//! From contract 14 the check runs `cargo xtask coverage` in the pinned build image, never with
//! the host's cargo, carries out a finding's remedy there, and `prompts --xtask-coverage` runs
//! the task's modes there too. This
//! test binary, linked onto `PATH` as `podman`, is the stand-in engine, and linked as `cargo`, it
//! records each host cargo run and fails. A small workspace whose `xtask` prints given findings
//! stands in for the task.
use crate::build_check_command;
use crate::engine::{
    BREAK, BUILD_FAILS, CHECKED, CRATES_FAIL, CSHARP_ERROR, FAIL_CREATED, MOVE, NO_CARGO,
    NOT_FOUND, PROVISIONED, RESTORE_FAILS, SDK_PULL_FAILS, STAND_IN_IMAGE, committed_pins, options,
};
use crate::owned::{
    check_claim, check_claim_from, check_claim_integrated, check_claim_under, check_claim_with,
    check_under, check_waiting, commit, git, pin_graph, unpin_graph, validation_under,
};
use crate::support::{Checked, Tree, repo};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// The task's check, as the container and the host's cargo receive it.
const CHECK: [&str; 5] = ["--quiet", "--locked", "xtask", "coverage", "--check"];

/// The task's refresh, which the check runs to carry out a finding's remedy.
const REFRESH: [&str; 5] = ["--quiet", "--locked", "xtask", "coverage", "--refresh"];

/// The task's table write, which the check runs to carry out a finding's remedy.
const WRITE: [&str; 4] = ["--quiet", "--locked", "xtask", "coverage"];

/// The copy's root as the engine's host sees it.
fn root(tree: &Tree) -> PathBuf {
    let canonical = tree.work().canonicalize().unwrap();
    let text = canonical.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

/// The Rust channel the repository's committed `rust-toolchain.toml` pins.
fn channel() -> String {
    committed_pins(&repo())
        .split_once('\t')
        .unwrap()
        .1
        .to_owned()
}

/// The content lint, as the container and the host's cargo receive it.
const LINT: [&str; 4] = ["--quiet", "--locked", "xtask", "lint-content"];

/// Each `cargo` container the engine ran, as its arguments.
fn cargo_containers(tree: &Tree) -> Vec<Vec<String>> {
    tree.engine_commands()
        .into_iter()
        .filter(|args| args.get(..2) == Some(&["run".to_owned(), "--rm".to_owned()][..]))
        .collect()
}

/// Whether the cargo container `args` runs the content lint.
fn lints(args: &[String]) -> bool {
    args.ends_with(&LINT.map(str::to_owned))
}

/// The package build and tests, as the container and the host's cargo receive them.
const PACKAGE: [&str; 4] = ["--quiet", "test", "--workspace", "--locked"];

/// Whether the cargo container `args` builds the package and runs its tests.
fn packages(args: &[String]) -> bool {
    args.ends_with(&PACKAGE.map(str::to_owned))
}

/// Whether the cargo container `args` lists the local crates or removes their artifacts, to clean a
/// reused build cache.
fn cleans(args: &[String]) -> bool {
    let at = args.iter().position(|arg| arg == "cargo").unwrap();
    ["metadata", "clean"].contains(&args[at + 1].as_str())
}

/// Each `cargo xtask coverage` container the engine ran, as its arguments: every cargo container
/// but the content lint, the package build, and those that clean a reused build cache.
fn containers(tree: &Tree) -> Vec<Vec<String>> {
    cargo_containers(tree)
        .into_iter()
        .filter(|args| !lints(args) && !packages(args) && !cleans(args))
        .collect()
}

/// Each package build container the engine ran, as its arguments.
fn package_containers(tree: &Tree) -> Vec<Vec<String>> {
    cargo_containers(tree)
        .into_iter()
        .filter(|args| packages(args))
        .collect()
}

/// Each content lint container the engine ran, as its arguments.
fn lint_containers(tree: &Tree) -> Vec<Vec<String>> {
    cargo_containers(tree)
        .into_iter()
        .filter(|args| lints(args))
        .collect()
}

/// Each host cargo run, as its arguments.
fn host_cargo(tree: &Tree) -> Vec<Vec<String>> {
    tree.engine_commands()
        .into_iter()
        .filter(|args| args[0] == "host-cargo")
        .map(|args| args[1..].to_vec())
        .collect()
}

/// Asserts `args` runs `cargo` with `task` in the image the check provisioned, by the ID its
/// commit printed, with the committed Rust channel and no automatic toolchain install, the
/// worktree read-only, `docs/services` and `docs/services.md` writable only when `writes`, and the
/// network only when `network`.
fn in_image(tree: &Tree, args: &[String], task: &[&str], writes: bool, network: bool) {
    let committed = tree
        .engine_commands()
        .into_iter()
        .filter(|args| args[0] == "commit")
        .count();
    assert!(committed > 0, "no image was committed");
    let at = args.iter().position(|arg| arg == "cargo").unwrap();
    assert_eq!(args[at - 1], PROVISIONED, "{args:?}");
    assert_eq!(&args[at + 1..], task, "{args:?}");
    let env = options(args, "--env");
    assert!(
        env.contains(&format!("RUSTUP_TOOLCHAIN={}", channel()))
            && env.contains(&"RUSTUP_AUTO_INSTALL=0".to_owned()),
        "the container doesn't pin the committed channel: {args:?}"
    );
    assert_eq!(
        options(args, "--cap-drop"),
        ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"],
        "{args:?}"
    );
    let expected: &[&str] = if network { &[] } else { &["none"] };
    assert_eq!(options(args, "--network"), expected, "{args:?}");
    let mount = options(args, "--workdir").remove(0);
    let root = root(tree);
    let volumes = options(args, "--volume");
    assert!(
        volumes.contains(&format!("{}:{mount}:ro", root.display())),
        "the worktree isn't read-only: {args:?}"
    );
    let docs = ["services", "services.md"].map(|name| {
        format!(
            "{}:{mount}/docs/{name}",
            root.join("docs").join(name).display()
        )
    });
    for path in &docs {
        assert_eq!(volumes.contains(path), writes, "{args:?}");
    }
    assert!(
        volumes
            .iter()
            .filter(|volume| volume.starts_with(&root.display().to_string()))
            .all(|volume| volume.ends_with(":ro")
                || volume.ends_with("/target/hermetic")
                || docs.contains(volume)),
        "{args:?}"
    );
}

/// Asserts `args` runs `cargo` with `task` in the image the check provisioned, in the image's clone
/// of the committed `HEAD` with no part of the worktree mounted and no network, and with the
/// committed Rust channel.
fn in_clone(tree: &Tree, args: &[String], task: &[&str]) {
    let at = args.iter().position(|arg| arg == "cargo").unwrap();
    assert_eq!(args[at - 1], PROVISIONED, "{args:?}");
    assert_eq!(&args[at + 1..], task, "{args:?}");
    assert_eq!(options(args, "--workdir"), ["/build"], "{args:?}");
    assert_eq!(options(args, "--network"), ["none"], "{args:?}");
    let root = root(tree).display().to_string();
    let volumes = options(args, "--volume");
    assert!(
        !volumes.iter().any(|volume| volume.starts_with(&root)),
        "the container mounts the worktree: {args:?}"
    );
    assert!(
        options(args, "--env").contains(&format!("RUSTUP_TOOLCHAIN={}", channel())),
        "{args:?}"
    );
}

/// Asserts the check ran `cargo xtask coverage --check` in `runs` containers of the build image,
/// each in the image's clone of the committed `HEAD`, and never with the host's cargo.
pub(crate) fn checked_in_image(tree: &Tree, runs: usize) {
    ran_in_image(tree, runs, &[]);
}

/// Asserts the check ran `runs` containers of the build image and never the host's cargo: the
/// table write, with `docs/services` and `docs/services.md` writable and no network, in the
/// containers that `writes` lists by position, and `cargo xtask coverage --check` in the image's
/// clone of the committed `HEAD` in the rest.
pub(crate) fn ran_in_image(tree: &Tree, runs: usize, writes: &[usize]) {
    let containers = containers(tree);
    assert_eq!(containers.len(), runs, "{containers:?}");
    for (at, args) in containers.iter().enumerate() {
        if writes.contains(&at) {
            in_image(tree, args, &WRITE, true, false);
        } else {
            in_clone(tree, args, &CHECK);
        }
    }
    assert_eq!(host_cargo(tree), Vec::<Vec<String>>::new());
}

/// A build-the-fake run that pins a specification runs `cargo xtask coverage --check` in the
/// build image's clone of the committed `HEAD`, never with the host's cargo. When a finding's remedy
/// refreshes the snapshot, the check carries it out in the same image, `--refresh` with
/// `docs/services` and `docs/services.md` writable and the network, then the table write without
/// the network, and tells the build to commit the changes instead of naming a command to run.
pub(crate) fn build_the_fake_runs_coverage_in_the_build_image() {
    let tree = Tree::new("image-build");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    check_under(&tree, &base, &own, "graph", "14", &[]).passes("build-the-fake");
    let runs = containers(&tree);
    assert_eq!(runs.len(), 1, "{runs:?}");
    in_clone(&tree, &runs[0], &CHECK);

    fs::write(
        tree.work().join("findings"),
        "docs/services/specs.json has no entry for the spec pin of graph. Run `cargo xtask coverage --refresh`.\n",
    )
    .unwrap();
    let result = check_under(&tree, &base, &own, "graph", "14", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.lines().any(|line| line
            == "build-the-fake: operations-check: docs/services/specs.json has no entry for the spec pin of graph. The check ran `cargo xtask coverage --refresh` in the build image, which left its changes under `docs/services` and in `docs/services.md` in the worktree; commit them."),
        "{}",
        result.stderr
    );
    let runs = containers(&tree);
    assert_eq!(runs.len(), 4, "{runs:?}");
    in_clone(&tree, &runs[1], &CHECK);
    in_image(&tree, &runs[2], &REFRESH, true, true);
    in_image(&tree, &runs[3], &WRITE, true, false);
    assert_eq!(
        fs::read_to_string(tree.work().join("docs/services/specs.json")).unwrap(),
        "[\"coverage\"]\n"
    );
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}

/// The write modes fail while a waiting operation has no test. The check still tells the build to
/// commit the refreshed snapshot, and reports neither the missing marker nor the failed write.
pub(crate) fn a_refresh_is_carried_out_past_a_waiting_operation() {
    let tree = Tree::new("image-refresh-waiting");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    fs::write(tree.work().join("uncovered"), "graph Users_Get").unwrap();
    fs::write(
        tree.work().join("findings"),
        "docs/services/specs.json has no entry for the spec pin of graph. Run `cargo xtask coverage --refresh`.\n\
         crates/graph/src/lib.rs:1 names the operation Users_Get, but no test has a `// covers: graph Users_Get` marker. Mark the HTTP test that sends it.\n",
    )
    .unwrap();
    let result = check_waiting(&tree, &base, &own, "Users_Get");
    let found: Vec<&str> = result
        .stderr
        .lines()
        .filter(|line| line.starts_with("build-the-fake: operations-check: "))
        .collect();
    assert_eq!(
        found,
        [
            "build-the-fake: operations-check: docs/services/specs.json has no entry for the spec pin of graph. The check ran `cargo xtask coverage --refresh` in the build image, which left its changes under `docs/services` and in `docs/services.md` in the worktree; commit them."
        ],
        "{}",
        result.stderr
    );
    assert_eq!(
        fs::read_to_string(tree.work().join("docs/services/specs.json")).unwrap(),
        "[\"coverage\", \"--refresh\"]\n"
    );
}

/// With the host's cargo the check carries out no remedy, so a finding keeps the task's own.
pub(crate) fn host_coverage_names_the_remedy() {
    let tree = Tree::new("image-host-remedy");
    let (base, own, _) = pin_graph(&tree);
    let specs = tree.work().join("docs/services/specs.json");
    let before = fs::read(&specs).ok();
    fs::write(
        tree.work().join("findings"),
        "docs/services/specs.json has no entry for the spec pin of graph. Run `cargo xtask coverage --refresh`.\n",
    )
    .unwrap();
    let result = check_under(&tree, &base, &own, "graph", "14", &[]);
    assert!(
        result.stderr.lines().any(|line| line
            == "build-the-fake: operations-check: docs/services/specs.json has no entry for the spec pin of graph. Run `cargo xtask coverage --refresh`."),
        "{}",
        result.stderr
    );
    assert_eq!(fs::read(&specs).ok(), before);
}

/// Asserts the check ran the task with the host's cargo, which the stand-in fails, and no
/// container.
fn on_the_host(tree: &Tree, result: &Checked, runs: usize) {
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.lines().any(|line| line.starts_with(
            "build-the-fake: operations-check: `cargo xtask coverage --check` failed with"
        )),
        "{}",
        result.stderr
    );
    assert_eq!(
        host_cargo(tree),
        vec![CHECK.map(str::to_owned).to_vec(); runs]
    );
    assert_eq!(containers(tree), Vec::<Vec<String>>::new());
}

/// A run on contract 13, and one that sets `DOUBLE_PROMPTS_HOST_CARGO=1`, keep the host's cargo.
pub(crate) fn earlier_contract_and_opt_out_keep_host_coverage() {
    let tree = Tree::new("image-earlier");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let earlier = check_under(&tree, &base, &own, "graph", "13", &[]);
    on_the_host(&tree, &earlier, 1);
    let opted = check_under(
        &tree,
        &base,
        &own,
        "graph",
        "14",
        &[("DOUBLE_PROMPTS_HOST_CARGO", "1")],
    );
    on_the_host(&tree, &opted, 2);
}

/// The variable that opts a run on an earlier contract into the build image.
const OPT_IN: (&str, &str) = ("DOUBLE_PROMPTS_BUILD_IMAGE", "1");

/// A build-the-fake run on contract 10, whose frozen commands predate the build image, keeps the
/// host's cargo, and `DOUBLE_PROMPTS_BUILD_IMAGE=1` moves its coverage task into the build image
/// without changing what the check checks.
pub(crate) fn opt_in_runs_an_earlier_contract_in_the_build_image() {
    let tree = Tree::new("image-opt-in");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let earlier = check_under(&tree, &base, &own, "graph", "10", &[]);
    on_the_host(&tree, &earlier, 1);

    let tree = Tree::new("image-opt-in-set");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    check_under(&tree, &base, &own, "graph", "10", &[OPT_IN]).passes("build-the-fake");
    checked_in_image(&tree, 1);
    fs::write(
        tree.work().join("findings"),
        "graph: the route GET /me has no covering test.\n",
    )
    .unwrap();
    let found = check_under(&tree, &base, &own, "graph", "10", &[OPT_IN]);
    assert_eq!(found.code, Some(1), "{}", found.stderr);
    assert!(
        found.stderr.lines().any(|line| line
            == "build-the-fake: operations-check: graph: the route GET /me has no covering test."),
        "{}",
        found.stderr
    );
    checked_in_image(&tree, 2);
}

/// A docs check with no `--contract`, as a frozen command runs it, counts as contract 1 and keeps
/// the host's cargo, and `DOUBLE_PROMPTS_BUILD_IMAGE=1` runs its coverage task in the build image.
pub(crate) fn opt_in_runs_a_run_without_a_contract_in_the_build_image() {
    let step = "write-service-docs";
    let docs = crate::support::fixture(step);
    let tree = Tree::new("image-opt-in-none");
    tree.install_engine();
    crate::docs::with_operations_table(&tree);
    let host = tree.check_env(None, step, &docs, &[], &[]);
    assert_eq!(host.code, Some(1), "{}", host.stderr);
    assert_eq!(
        host_cargo(&tree),
        vec![CHECK.map(str::to_owned).to_vec()],
        "{}",
        host.stderr
    );
    assert_eq!(containers(&tree), Vec::<Vec<String>>::new());

    let tree = Tree::new("image-opt-in-none-set");
    tree.install_engine();
    crate::docs::with_operations_table(&tree);
    tree.check_env(None, step, &docs, &[], &[OPT_IN])
        .passes(step);
    let runs = containers(&tree);
    assert_eq!(runs.len(), 1, "{runs:?}");
    in_image(&tree, &runs[0], &CHECK, false, false);
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}

/// From contract 14 the docs check runs `cargo xtask lint-content` in the build image, in the
/// image's clone of the committed `HEAD` with no part of the worktree mounted and no network,
/// and never with the host's cargo. It checks only what is committed, and a lint failure fails
/// the step with `content-lint` and what the lint printed. Contract 13 runs no lint, and
/// `DOUBLE_PROMPTS_HOST_CARGO=1` runs it with the host's cargo.
pub(crate) fn docs_check_runs_the_content_lint_in_the_build_image() {
    let step = "write-service-docs";
    let docs = crate::support::fixture(step);
    let tree = Tree::new("image-lint");
    tree.install_engine();
    tree.commit_all();
    tree.check_env(Some("14"), step, &docs, &[], &[])
        .passes(step);
    let runs = lint_containers(&tree);
    assert_eq!(runs.len(), 1, "{runs:?}");
    in_clone(&tree, &runs[0], &LINT);
    assert_eq!(containers(&tree), Vec::<Vec<String>>::new());
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());

    let findings = tree.work().join("lint-findings");
    fs::write(
        &findings,
        "docs/services/graph/README.md:3: a broken link\n",
    )
    .unwrap();
    tree.check_env(Some("14"), step, &docs, &[], &[])
        .passes(step);
    tree.commit_all();
    let failed = tree.check_env(Some("14"), step, &docs, &[], &[]);
    failed.names("write-service-docs: content-lint: The tracked files break the content rules.");
    assert!(
        failed
            .stderr
            .lines()
            .any(|line| line == "  docs/services/graph/README.md:3: a broken link"),
        "{}",
        failed.stderr
    );
    assert_eq!(lint_containers(&tree).len(), 3);
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());

    let earlier = tree.check_env(Some("13"), step, &docs, &[], &[]);
    earlier.passes(step);
    assert_eq!(lint_containers(&tree).len(), 3);
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());

    let opted = tree.check_env(
        Some("14"),
        step,
        &docs,
        &[],
        &[("DOUBLE_PROMPTS_HOST_CARGO", "1")],
    );
    assert_eq!(opted.code, Some(1), "{}", opted.stderr);
    assert!(
        opted
            .stderr
            .contains("write-service-docs: content-lint: `cargo xtask lint-content` failed with"),
        "{}",
        opted.stderr
    );
    assert_eq!(host_cargo(&tree), [LINT.map(str::to_owned).to_vec()]);
    assert_eq!(lint_containers(&tree).len(), 3);
}

/// The repair prompt of a docs step that failed the content lint keeps the line that names the
/// file, line, and rule, however much the lint printed on standard error before it.
pub(crate) fn docs_repair_prompt_keeps_the_content_lint_finding() {
    let step = "write-service-docs";
    let docs = crate::support::fixture(step);
    let finding = "error: docs/services/graph/README.md:3: \"yet\" dates the statement.";
    let tree = Tree::new("image-lint-repair");
    tree.install_engine();
    let work = tree.work();
    fs::write(work.join("lint-findings"), format!("{finding}\n")).unwrap();
    fs::write(
        work.join("lint-log"),
        "warning: a line the lint logs\n".repeat(300),
    )
    .unwrap();
    let mut validation = tree.step_args(Some("14"), step, &docs, &[], &[]);
    let at = validation.iter().position(|arg| arg == "--output").unwrap();
    "{output}".clone_into(&mut validation[at + 1]);
    validation.insert(0, "prompts".to_owned());
    let flow = json!({
        "name": "lint-flow",
        "inputs": ["scope"],
        "required_checks": ["docs"],
        "start": step,
        "steps": [{
            "id": step,
            "kind": "agent",
            "agent": "Rowan",
            "inputs": ["scope"],
            "output_schema": "lint-flow.schema.json",
            "validation": validation,
            "checks": ["docs"],
            "transitions": { "success": "complete", "failure": step },
            "limits": { "attempts": 2, "minutes": 5, "spending": 5 },
            "after_interruption": { "mode": "rerun" }
        }]
    });
    fs::write(work.join("lint-flow.yaml"), flow.to_string()).unwrap();
    fs::write(work.join("lint-flow.schema.json"), r#"{"type":"object"}"#).unwrap();
    let prompts = work.join("factory/prompts/lint-flow");
    fs::create_dir_all(&prompts).unwrap();
    fs::write(
        prompts.join(format!("{step}.md")),
        "Write `{input:scope}`.\n",
    )
    .unwrap();
    tree.commit_all();
    let script = tree.write("answers", &json!({ step: [docs] }));
    let scope = tree.write_text("scope", "graph\n");
    let mut command = Command::new(crate::walk::build_runner());
    tree.environment(&mut command);
    command
        .env("HOME", &tree.root)
        .env("USERPROFILE", &tree.root)
        .current_dir(&work)
        .args(["run", "--run", "lint", "--state"])
        .arg(tree.root.join("state"))
        .args(["--workflow", "lint-flow.yaml", "--budget", "100"])
        .arg("--workdir")
        .arg(&work)
        .args(["--input", &format!("scope={}", scope.display())])
        .arg("--")
        .arg(env::current_exe().unwrap())
        .arg("dispatch")
        .arg(&script);
    let out = command.output().unwrap();
    let orders = fs::read_to_string(script.with_extension("json.log")).unwrap_or_default();
    let second: Value = serde_json::from_str(
        orders
            .lines()
            .nth(1)
            .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&out.stderr))),
    )
    .unwrap();
    let prompt = fs::read_to_string(second["prompt"].as_str().unwrap()).unwrap();
    assert!(prompt.contains(finding), "{prompt}");
    assert!(
        prompt.contains("earlier bytes of finding details omitted]"),
        "{prompt}"
    );
}

/// With `--draft` the docs check reports the defects a full run reports, except the ones that need
/// the build image: it lists the content lint as skipped and runs no container and no host cargo.
pub(crate) fn draft_check_skips_what_needs_the_build_image() {
    let step = "write-service-docs";
    let docs = crate::support::fixture(step);
    let tree = Tree::new("image-draft");
    tree.install_engine();
    tree.edit(
        "docs/services.md",
        "- [Resource groups](services/resource-groups/README.md)\n",
        "",
    );
    fs::write(
        tree.work().join("lint-findings"),
        "docs/services/graph/README.md:3: a broken link\n",
    )
    .unwrap();
    tree.commit_all();

    let full = tree.check_env(Some("20"), step, &docs, &[], &[]);
    full.names("write-service-docs: services-unlinked: docs/services/resource-groups/README.md");
    full.names("write-service-docs: content-lint: The tracked files break the content rules.");
    let image_backed = tree.engine_commands().len();
    assert!(image_backed > 0);

    let draft = tree.check_draft("20", step, &docs, &[]);
    draft.names("write-service-docs: services-unlinked: docs/services/resource-groups/README.md");
    let defects = |checked: &Checked| -> Vec<String> {
        checked
            .stderr
            .lines()
            .filter(|line| {
                line.starts_with("write-service-docs: ") && !line.contains(": content-lint: ")
            })
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(defects(&draft), defects(&full));
    assert!(!draft.stderr.contains("content-lint"), "{}", draft.stderr);
    assert!(
        !draft.stderr.contains("Provisioning the build image"),
        "{}",
        draft.stderr
    );
    assert!(
        draft
            .stdout
            .lines()
            .any(|line| line.starts_with("write-service-docs: skipped: content-lint:")),
        "{}",
        draft.stdout
    );
    assert_eq!(tree.engine_commands().len(), image_backed);
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}

/// A Graph source that compiles and passes its one test.
const COMPILES: &str = "pub fn answer() -> u32 {\n    42\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn answers() {\n        assert_eq!(super::answer(), 42);\n    }\n}\n";

/// A Graph source that doesn't compile: it returns text where a number is due.
const BROKEN: &str = "pub fn answer() -> u32 {\n    \"forty-two\"\n}\n";

/// A Graph source that compiles and fails its one test.
const FAILS_TEST: &str = "pub fn answer() -> u32 {\n    41\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn answers() {\n        assert_eq!(super::answer(), 42);\n    }\n}\n";

/// The Graph source the base holds before the build changes it.
const STARTED: &str = "pub fn answer() -> u32 {\n    0\n}\n";

/// Writes the lock file of the workspace at `work`.
fn lock(work: &Path) {
    let locked = Command::new(env!("CARGO"))
        .args(["generate-lockfile", "--offline"])
        .current_dir(work)
        .output()
        .unwrap();
    assert!(
        locked.status.success(),
        "{}",
        String::from_utf8_lossy(&locked.stderr)
    );
}

/// Makes the tree's copy a Git repository whose base holds a workspace with one crate, built
/// from Graph's `crates/azure-double/src/graph.rs`, and whose last commit, the build's, writes
/// `source` there. Returns the base and the build commit.
fn package_graph(tree: &Tree, source: &str) -> (String, String) {
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    for (path, contents) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/azure-double\"]\nresolver = \"2\"\n",
        ),
        (
            "crates/azure-double/Cargo.toml",
            "[package]\nname = \"package-check-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\npath = \"src/graph.rs\"\n",
        ),
        ("crates/azure-double/src/graph.rs", STARTED),
    ] {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    lock(&work);
    unpin_graph(tree);
    let base = commit(&work, "Base");
    fs::write(work.join("crates/azure-double/src/graph.rs"), source).unwrap();
    (base, commit(&work, "Build Graph"))
}

/// A build whose committed tree doesn't compile fails `package-failed` with the compiler's
/// output, even though the build records that its package passed.
pub(crate) fn a_claimed_pass_on_a_tree_that_does_not_compile_fails() {
    let tree = Tree::new("package-broken");
    tree.install_engine();
    let (base, own) = package_graph(&tree, BROKEN);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.contains(
            "build-the-fake: package-failed: `cargo test --workspace --locked` failed with"
        ),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains("error[E0308]: mismatched types"),
        "the defect doesn't carry the compiler's output: {}",
        result.stderr
    );
}

/// The SDK image the fixture's suite pins.
const SDK: &str = "mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd";

/// Runs the check under `contract` on a Graph build whose Rust package compiles and whose suite
/// holds a .NET test program with the statement `statement`. As in the Key Vault suite, the
/// program sits in a folder below the Containerfile that names its SDK image, which the suite
/// `image` holds.
fn check_client_program(tree: &Tree, image: &str, statement: &str, contract: &str) -> Checked {
    check_client_project(
        tree,
        image,
        &format!("FROM {SDK}"),
        "dotnet/Client.csproj",
        statement,
        contract,
    )
}

/// [`check_client_program`] with the project at `project` below the Graph suite, in the image
/// that the Containerfile instruction `from` names.
fn check_client_project(
    tree: &Tree,
    image: &str,
    from: &(impl AsRef<[u8]> + ?Sized),
    project: &str,
    statement: &str,
    contract: &str,
) -> Checked {
    let (base, own) = client_project(tree, image, from, project, statement);
    check_under(tree, &base, &own, "graph", contract, &[])
}

/// The base and build commits of the Graph build that [`check_client_project`] checks.
fn client_project(
    tree: &Tree,
    image: &str,
    from: &(impl AsRef<[u8]> + ?Sized),
    project: &str,
    statement: &str,
) -> (String, String) {
    let work = tree.work();
    let containerfile = work
        .join("tests/acceptance")
        .join(image)
        .join("Client.Containerfile");
    fs::create_dir_all(containerfile.parent().unwrap()).unwrap();
    // A test that puts a link there keeps it.
    if !containerfile.is_symlink() {
        fs::write(containerfile, [from.as_ref(), b" AS dotnet\n"].concat()).unwrap();
    }
    let (base, _) = package_graph(tree, COMPILES);
    let project = work.join("tests/acceptance/graph").join(project);
    let folder = project.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::write(&project, "<Project Sdk=\"Microsoft.NET.Sdk\" />\n").unwrap();
    fs::write(folder.join("packages.lock.json"), "{}\n").unwrap();
    fs::write(folder.join("Program.cs"), statement).unwrap();
    (base, commit(&work, "Write the client test program"))
}

/// The images of the containers that compiled a .NET program.
fn sdk_containers(tree: &Tree) -> Vec<String> {
    tree.engine_commands()
        .into_iter()
        .filter(|args| args.iter().any(|arg| arg.contains("dotnet build")))
        .map(|args| {
            let script = args.iter().position(|arg| arg == "-euc").unwrap();
            args[script - 2].clone()
        })
        .collect()
}

/// A project in a folder with a space in its name compiles.
pub(crate) fn a_client_test_program_in_a_folder_with_a_space_compiles() {
    let tree = Tree::new("client-space");
    tree.install_engine();
    let result = check_client_project(
        &tree,
        "graph",
        &format!("FROM {SDK}"),
        "client tests/Client.csproj",
        "int answer = 42;",
        "58",
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// A project file with a quote in its name compiles.
pub(crate) fn a_client_test_program_with_a_quote_in_its_name_compiles() {
    let tree = Tree::new("client-quote");
    tree.install_engine();
    let result = check_client_project(
        &tree,
        "graph",
        &format!("FROM {SDK}"),
        "dotnet/Client's.csproj",
        "int answer = 42;",
        "58",
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// A project file whose name starts with a dash compiles, since `dotnet` doesn't read it as an
/// option.
pub(crate) fn a_client_test_program_named_with_a_leading_dash_compiles() {
    let tree = Tree::new("client-dash");
    tree.install_engine();
    let result = check_client_project(
        &tree,
        "graph",
        &format!("FROM {SDK}"),
        "dotnet/-Client.csproj",
        "int answer = 42;",
        "58",
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// An SDK image without both a tag and a digest fails the check, naming the Containerfile, and
/// never reaches the engine.
pub(crate) fn an_unpinned_client_sdk_image_never_reaches_the_engine() {
    let (tagged, digest) = SDK.split_once('@').unwrap();
    let untagged = format!("mcr.microsoft.com/dotnet/sdk@{digest}");
    refuses_sdk("client-tag", "FROM", tagged);
    refuses_sdk("client-digest", "FROM", &untagged);
}

/// A Containerfile can name an SDK "image" that the engine would read as one of its own
/// options. The check refuses it, naming the Containerfile, and never starts the engine.
pub(crate) fn a_client_sdk_image_that_reads_as_an_option_never_reaches_the_engine() {
    let (pin, digest) = SDK.split_once('@').unwrap();
    let (_, tag) = pin.rsplit_once(':').unwrap();
    let mount = format!("-v/:/host/dotnet/sdk:{tag}@{digest}");
    refuses_sdk("client-option-mount", "FROM", &mount);
    let privileged = format!("-privileged/dotnet/sdk:{tag}@{digest}");
    refuses_sdk("client-option-privileged", "FROM", &privileged);
}

/// An empty tag isn't a tag.
pub(crate) fn a_client_sdk_image_with_an_empty_tag_is_refused() {
    let (_, digest) = SDK.split_once('@').unwrap();
    let sdk = format!("mcr.microsoft.com/dotnet/sdk:@{digest}");
    refuses_sdk("client-empty-tag", "FROM", &sdk);
}

/// A `from` in lower case names the suite's image too.
pub(crate) fn a_client_sdk_image_after_a_lowercase_from_is_read() {
    let (tagged, _) = SDK.split_once('@').unwrap();
    refuses_sdk("client-lowercase", "from", tagged);
}

/// A flag of `FROM` comes before the suite's image.
pub(crate) fn a_client_sdk_image_after_a_from_flag_is_read() {
    let (tagged, _) = SDK.split_once('@').unwrap();
    refuses_sdk("client-platform", "FROM --platform=linux/amd64", tagged);
}

/// The start of a `FROM` instruction continued over several lines, with a comment among them.
const CONTINUED_FROM: &str = "FROM \\\n    --platform=linux/amd64 \\\n# The SDK.\n   ";

/// An unpinned image on a later line of its `FROM` instruction is refused.
pub(crate) fn a_client_sdk_image_on_a_continued_line_is_refused() {
    let (tagged, _) = SDK.split_once('@').unwrap();
    refuses_sdk("client-continued", CONTINUED_FROM, tagged);
}

/// A pinned image on a later line of its `FROM` instruction is the one that compiles.
pub(crate) fn a_client_sdk_image_on_a_continued_line_is_read() {
    let tree = Tree::new("client-continued-pinned");
    tree.install_engine();
    let result = check_client_project(
        &tree,
        "graph",
        &format!("{CONTINUED_FROM} {SDK}"),
        "dotnet/Client.csproj",
        "int answer = 42;",
        "58",
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// A Containerfile's `escape` directive names the character that continues a line, so an
/// unpinned image on a line continued with it is refused.
pub(crate) fn a_client_sdk_image_on_a_line_continued_by_the_escape_character_is_refused() {
    let (tagged, _) = SDK.split_once('@').unwrap();
    refuses_sdk("client-escape", "# escape=`\nFROM `\n   ", tagged);
}

/// A pinned image on a line continued with the escape character is the one that compiles. The
/// directive's name is in any case, spaces can surround its parts, and it can follow another.
pub(crate) fn a_client_sdk_image_on_a_line_continued_by_the_escape_character_is_read() {
    let tree = Tree::new("client-escape-pinned");
    tree.install_engine();
    let from = "# syntax=docker/dockerfile:1\n#  Escape = ` \nFROM `\n# The SDK.\n   ";
    let result = check_client_project(
        &tree,
        "graph",
        &format!("{from} {SDK}"),
        "dotnet/Client.csproj",
        "int answer = 42;",
        "58",
    );
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// A byte order mark before the first instruction doesn't hide it.
pub(crate) fn a_client_sdk_image_after_a_byte_order_mark_is_read() {
    let (tagged, _) = SDK.split_once('@').unwrap();
    refuses_sdk("client-bom", "\u{feff}FROM", tagged);
}

/// An image that a build argument gives isn't a literal one, so the check doesn't compile in
/// another suite's image instead.
pub(crate) fn a_client_sdk_image_from_a_build_argument_is_refused() {
    refuses_sdk("client-argument", "ARG SDK\nFROM", "$SDK");
    let (_, pin) = SDK.split_once(':').unwrap();
    let sdk = format!("${{REGISTRY}}/dotnet/sdk:{pin}");
    refuses_sdk("client-argument-registry", "ARG REGISTRY\nFROM", &sdk);
}

/// A Containerfile that can't be read, here because it isn't UTF-8, is refused too.
pub(crate) fn an_unreadable_client_containerfile_is_refused() {
    let containerfile = [b"# \xff\nFROM ", SDK.as_bytes()].concat();
    refuses_containerfile("client-unreadable", &containerfile);
}

/// A Containerfile that is a link is refused, whether it leads to a pinned one or nowhere: a
/// link can lead out of the committed files.
#[cfg(unix)]
pub(crate) fn a_client_containerfile_that_is_a_link_is_refused() {
    for (name, target) in [
        ("client-link", "../key-vault/Client.Containerfile"),
        ("client-dangling-link", "missing"),
    ] {
        let tree = Tree::new(name);
        tree.install_engine();
        let suites = tree.work().join("tests/acceptance");
        for suite in ["graph", "key-vault"] {
            fs::create_dir_all(suites.join(suite)).unwrap();
        }
        fs::write(
            suites.join("key-vault/Client.Containerfile"),
            format!("FROM {SDK}\n"),
        )
        .unwrap();
        std::os::unix::fs::symlink(target, suites.join("graph/Client.Containerfile")).unwrap();
        let result = check_client_program(&tree, "graph", "int answer = 42;", "58");
        assert_refused(&tree, name, "graph", &result);
    }
}

/// Where Git makes no links, as is common on Windows, it checks out a committed link as a file
/// that holds the link's target. The commit still says it's a link, so it's refused.
pub(crate) fn a_client_containerfile_committed_as_a_link_is_refused() {
    let tree = Tree::new("client-committed-link");
    tree.install_engine();
    let work = tree.work();
    git(&work, &["init", "--quiet"]);
    git(&work, &["config", "core.symlinks", "false"]);
    let containerfile = "tests/acceptance/graph/Client.Containerfile";
    fs::create_dir_all(work.join("tests/acceptance/graph")).unwrap();
    fs::write(work.join(containerfile), "placeholder").unwrap();
    let blob = git(&work, &["hash-object", "-w", containerfile]);
    let link = format!("120000,{blob},{containerfile}");
    git(&work, &["update-index", "--add", "--cacheinfo", &link]);
    // The target reads as a pinned Containerfile, so only its mode tells that it's a link.
    let result = check_client_program(&tree, "graph", "int answer = 42;", "58");
    let entry = git(&work, &["ls-tree", "HEAD", "--", containerfile]);
    assert!(entry.starts_with("120000 "), "{entry}");
    assert_refused(&tree, "client-committed-link", "graph", &result);
    assert!(
        result.stderr.contains("must be a regular file"),
        "{}",
        result.stderr
    );
}

/// The Containerfile of the suite that stands in isn't read through a linked folder either.
#[cfg(unix)]
pub(crate) fn a_client_containerfile_in_a_linked_folder_is_refused() {
    let tree = Tree::new("client-linked-folder");
    tree.install_engine();
    let suites = tree.work().join("tests/acceptance");
    fs::create_dir_all(suites.join("images")).unwrap();
    std::os::unix::fs::symlink("images", suites.join("key-vault")).unwrap();
    // The project is the Graph suite's, which has no Containerfile of its own.
    let result = check_client_program(&tree, "key-vault", "int answer = 42;", "58");
    assert_refused(&tree, "client-linked-folder", "key-vault", &result);
}

/// Asserts that the check failed, naming the suite's Containerfile, and compiled in no image.
fn assert_refused(tree: &Tree, name: &str, suite: &str, result: &Checked) {
    assert_eq!(result.code, Some(1), "{name}: {}", result.stderr);
    assert!(
        result.stderr.contains("client-tests-build-failed")
            && result
                .stderr
                .contains(&format!("tests/acceptance/{suite}/Client.Containerfile")),
        "{name}: {}",
        result.stderr
    );
    assert_eq!(sdk_containers(tree), [""; 0], "{name}");
}

/// Asserts that the check refuses the image `sdk` that `instruction` names, naming the
/// Containerfile, and compiles in no image at all.
fn refuses_sdk(name: &str, instruction: &str, sdk: &str) {
    refuses_containerfile(name, format!("{instruction} {sdk}").as_bytes());
}

/// [`refuses_sdk`] for a whole Containerfile.
fn refuses_containerfile(name: &str, containerfile: &[u8]) {
    let tree = Tree::new(name);
    tree.install_engine();
    // A pinned image that the check must not fall back to.
    let fallback = tree.work().join("tests/acceptance/key-vault");
    fs::create_dir_all(&fallback).unwrap();
    fs::write(
        fallback.join("Client.Containerfile"),
        format!("FROM {SDK}\n"),
    )
    .unwrap();
    let result = check_client_project(
        &tree,
        "graph",
        containerfile,
        "dotnet/Client.csproj",
        "int answer = 42;",
        "58",
    );
    assert_refused(&tree, name, "graph", &result);
}

/// A .NET test program that doesn't compile fails the check with the compiler's output.
pub(crate) fn a_client_test_program_that_does_not_compile_fails() {
    let tree = Tree::new("client-broken");
    tree.install_engine();
    let result = check_client_program(&tree, "graph", CSHARP_ERROR, "58");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.contains(
            "build-the-fake: client-tests-build-failed: tests/acceptance/graph/dotnet/Client.csproj"
        ),
        "{}",
        result.stderr
    );
    assert!(result.stderr.contains("error CS0029"), "{}", result.stderr);
    assert!(
        !result.stderr.contains("package-failed"),
        "{}",
        result.stderr
    );
}

/// A .NET test program that compiles passes, compiled in the SDK image its suite pins.
pub(crate) fn a_client_test_program_that_compiles_passes() {
    let tree = Tree::new("client-compiles");
    tree.install_engine();
    let result = check_client_program(&tree, "graph", "int answer = 42;", "58");
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// Code that only the `Test` configuration compiles, which the suites that define it publish,
/// is compiled too.
pub(crate) fn a_client_test_program_compiles_its_test_configuration() {
    let tree = Tree::new("client-test-configuration");
    tree.install_engine();
    let statement = format!("#if AZURE_DOUBLE_TEST\n{CSHARP_ERROR}\n#endif\n");
    let result = check_client_program(&tree, "graph", &statement, "58");
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(result.stderr.contains("error CS0029"), "{}", result.stderr);
}

/// Each of two programs in one folder compiles, since the command names its project file.
pub(crate) fn two_client_test_programs_in_one_folder_compile() {
    let tree = Tree::new("client-two-projects");
    tree.install_engine();
    let folder = tree.work().join("tests/acceptance/graph/dotnet");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("Other.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\" />\n",
    )
    .unwrap();
    let result = check_client_program(&tree, "graph", "int answer = 42;", "58");
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK, SDK]);
}

/// A suite with no `Client.Containerfile` yet compiles in the image the Key Vault suite pins.
pub(crate) fn a_client_test_program_of_a_suite_without_an_image_compiles() {
    let tree = Tree::new("client-no-image");
    tree.install_engine();
    let result = check_client_program(&tree, "key-vault", "int answer = 42;", "58");
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), [SDK]);
}

/// A run pinned to an earlier contract doesn't compile the test programs.
pub(crate) fn an_earlier_contract_compiles_no_client_test_program() {
    let tree = Tree::new("client-earlier-contract");
    tree.install_engine();
    let result = check_client_program(&tree, "graph", CSHARP_ERROR, "57");
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), Vec::<String>::new());
}

/// A driver defect the build routes back to the scenarios step excuses a failed package only
/// while it names a scenario the build leaves not implemented: then the check doesn't build the
/// package, and a defect that names only implemented scenarios still fails `package-failed`.
pub(crate) fn driver_defect_excuses_a_failed_package_only_for_a_waiting_scenario() {
    let tree = Tree::new("package-driver-defect");
    tree.install_engine();
    let (base, own) = package_graph(&tree, BROKEN);
    let routed = |waits: bool| {
        move |output: &mut Value| {
            let entry = output["scenarios"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|entry| entry["status"] == "implemented")
                .unwrap();
            let id = entry["id"].clone();
            if waits {
                entry["status"] = json!("not-implemented");
                entry["tests"] = json!([]);
                entry["reason"] = json!("The driver compares the message text whole.");
                entry["sources"] = json!(["docs/design/principles.md"]);
            }
            output["needs_evidence"] = json!({ "write-and-validate-scenarios": [{
                "question": "The driver compares the message text whole.",
                "scenarios": [id],
                "assertion": "tests/drivers/groups.rs::create",
                "actual": "message ends with a tracking ID",
                "expected": "message equals the recorded text",
                "sources": ["docs/design/principles.md"]
            }] });
        }
    };
    let waiting = check_claim_with(&tree, (&base, &own), "failed", &[], routed(true));
    assert!(
        !waiting.stderr.contains("package-failed"),
        "{}",
        waiting.stderr
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
    let implemented = check_claim_with(&tree, (&base, &own), "failed", &[], routed(false));
    assert!(
        implemented
            .stderr
            .contains("build-the-fake: package-failed: "),
        "{}",
        implemented.stderr
    );
}

/// A build whose committed tree compiles but fails a test fails `package-failed` with the failing
/// test's output, even though the build records that its package passed.
pub(crate) fn a_claimed_pass_on_a_tree_whose_test_fails_fails() {
    let tree = Tree::new("package-test-fails");
    tree.install_engine();
    let (base, own) = package_graph(&tree, FAILS_TEST);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.contains(
            "build-the-fake: package-failed: `cargo test --workspace --locked` failed with"
        ),
        "{}",
        result.stderr
    );
    for printed in ["---- tests::answers stdout ----", "left: 41"] {
        assert!(
            result.stderr.contains(printed),
            "the defect doesn't carry the failing test's output: {}",
            result.stderr
        );
    }
    // Every later line of the finding is indented, and the failing test's name comes after what
    // cargo logs on standard error, where the end of the finding keeps it.
    let (_, detail) = result
        .stderr
        .split_once("build-the-fake: package-failed: ")
        .unwrap();
    let detail: Vec<&str> = detail.lines().skip(1).collect();
    let line = |text: &str| detail.iter().position(|line| line.contains(text));
    let (log, name) = (line("error: test failed"), line("    tests::answers"));
    assert!(
        detail.iter().all(|line| line.starts_with("  "))
            && log.is_some()
            && name.is_some()
            && log < name,
        "{}",
        result.stderr
    );
    // The build changed the file that holds the test, so the check didn't run it again.
    assert_eq!(package_containers(&tree).len(), 1);
    assert_eq!(result.stderr.matches("package-failed").count(), 1);
}

/// A source whose one test fails in the first run of a build and passes in each later one:
/// it leaves a file in the workspace's `target` folder, which the runs of one check share.
const FAILS_ONCE: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn answers_late() {\n        let ran = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../target/ran\");\n        let first = !ran.exists();\n        std::fs::write(&ran, \"\").unwrap();\n        assert!(!first, \"the first run fails\");\n    }\n}\n";

/// Writes `source` as an integration test of the package's crate.
fn write_test(tree: &Tree, source: &str) {
    let tests = tree.work().join("crates/azure-double/tests");
    fs::create_dir_all(&tests).unwrap();
    fs::write(tests.join("late.rs"), source).unwrap();
}

/// Asserts that the check failed on a flaky test's first failure, without a second run, and says
/// that the build added or changed the file `path`.
fn fails_at_once(tree: &Tree, result: &Checked, path: &str) {
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(package_containers(tree).len(), 1);
    let why = format!(
        "wasn't run again because the build added or changed `{path}`, which names `tests::answers_late`:"
    );
    assert!(result.stderr.contains(&why), "{}", result.stderr);
    assert!(!result.stderr.contains("report: "), "{}", result.stderr);
}

/// A build whose committed tree fails a test the target base holds in the check's first run and
/// passes in its second passes, and the check reports the test and its file on one line that the
/// runner keeps for the pull request.
pub(crate) fn a_tree_whose_unchanged_test_fails_once_passes_and_reports_the_test() {
    let tree = Tree::new("package-test-fails-once");
    tree.install_engine();
    write_test(&tree, FAILS_ONCE);
    let (base, own) = package_graph(&tree, COMPILES);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    result.passes("build-the-fake");
    let runs = package_containers(&tree);
    assert_eq!(runs.len(), 2, "{runs:?}");
    // Both runs are the same command in the same image and build cache, in containers of
    // their own.
    let unnamed = |args: &[String]| {
        let name = args.iter().position(|arg| arg == "--name").unwrap();
        [&args[..=name], &args[name + 2..]].concat()
    };
    assert_eq!(unnamed(&runs[0]), unnamed(&runs[1]));
    assert_ne!(options(&runs[0], "--name"), options(&runs[1], "--name"));
    let reports: Vec<&str> = result
        .stderr
        .lines()
        .filter_map(|line| line.strip_prefix("report: "))
        .collect();
    let [report] = reports.as_slice() else {
        panic!("expected one report: {}", result.stderr);
    };
    assert!(
        report.starts_with("`cargo test --workspace --locked` failed with ")
            && report.ends_with(
                " and passed when run again. Flaky tests: `tests::answers_late` in `crates/azure-double/tests/late.rs`."
            ),
        "{report}"
    );
    let log = fs::read_to_string(run_log(&tree, &result)).unwrap();
    for kept in [report, "error: test failed, to rerun pass `--test late`"] {
        assert!(
            log.contains(kept),
            "the provisioning log lacks the note:\n{log}"
        );
    }
}

/// A test the build added or changed isn't run again: its first failure fails the package, even
/// when a second run would pass.
pub(crate) fn a_changed_test_that_fails_once_fails_without_a_second_run() {
    let tree = Tree::new("package-changed-test-fails-once");
    tree.install_engine();
    let (base, own) = package_graph(&tree, FAILS_ONCE);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    fails_at_once(&tree, &result, "crates/azure-double/src/graph.rs");
}

/// A test that an earlier step of the same run added, before the commit the build starts from,
/// counts as one the build added.
pub(crate) fn a_test_an_earlier_step_added_fails_without_a_second_run() {
    let tree = Tree::new("package-earlier-test-fails-once");
    tree.install_engine();
    let (target, _) = package_graph(&tree, COMPILES);
    write_test(&tree, FAILS_ONCE);
    let base = commit(&tree.work(), "Build the protocol crates");
    let graph = tree.work().join("crates/azure-double/src/graph.rs");
    fs::write(graph, format!("{COMPILES}\n")).unwrap();
    let own = commit(&tree.work(), "Build Graph");
    let result = check_claim_from(&tree, &target, &base, &own);
    fails_at_once(&tree, &result, "crates/azure-double/tests/late.rs");
}

/// Under `both`, the protocol crates start from the commit of the run's own integration step, and a
/// test that step added or changed gets no second run. Neither does any test when the target base
/// is missing, is a name and not a full commit ID, even one for the integration's own commit, or
/// is a commit the run made later.
pub(crate) fn a_test_the_integration_added_or_changed_fails_without_a_second_run() {
    for (name, held) in [("added", false), ("changed", true)] {
        let tree = Tree::new(&format!("package-integration-test-{name}"));
        tree.install_engine();
        if held {
            write_test(&tree, COMPILES);
        }
        let (target, _) = package_graph(&tree, COMPILES);
        write_test(&tree, FAILS_ONCE);
        let integrated = commit(&tree.work(), "Integrate the emulator");
        let graph = tree.work().join("crates/azure-double/src/graph.rs");
        fs::write(graph, format!("{COMPILES}\n")).unwrap();
        let own = commit(&tree.work(), "Build Graph");
        let result = check_claim_integrated(&tree, &target, &integrated, &own);
        fails_at_once(&tree, &result, "crates/azure-double/tests/late.rs");
    }
    for (name, target) in [
        ("missing", ""),
        ("unknown", "0000000000000000000000000000000000000000"),
        ("branch", "integrated"),
        ("later", "the build's own commit"),
    ] {
        let tree = Tree::new(&format!("package-target-base-{name}"));
        tree.install_engine();
        write_test(&tree, FAILS_ONCE);
        let (base, own) = package_graph(&tree, COMPILES);
        git(&tree.work(), &["branch", "integrated", &base]);
        let target = if name == "later" {
            own.as_str()
        } else {
            target
        };
        let result = check_claim_integrated(&tree, target, &base, &own);
        assert_eq!(result.code, Some(1), "{name}: {}", result.stderr);
        assert_eq!(package_containers(&tree).len(), 1, "{name}");
        let why = "the check has no target base commit to compare its failing tests with";
        assert!(result.stderr.contains(why), "{name}: {}", result.stderr);
    }
}

/// A source with a test that fails only in the first run of a build and one that fails only in the
/// second. Each leaves its own file in the workspace's `target` folder.
const FAILS_DIFFERENTLY: &str = "#[cfg(test)]\nmod tests {\n    fn first(name: &str) -> bool {\n        let ran = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../target\").join(name);\n        let first = !ran.exists();\n        std::fs::write(&ran, \"\").unwrap();\n        first\n    }\n    #[test]\n    fn answers_late() {\n        assert!(!first(\"late\"), \"the first run fails\");\n    }\n    #[test]\n    fn answers_next() {\n        assert!(first(\"next\"), \"the second run fails\");\n    }\n}\n";

/// When the second run fails too, but on another test, the package fails with the second run's
/// output, and a report names the test that failed only in the first run without calling it flaky.
pub(crate) fn a_second_run_that_fails_another_test_reports_the_first_failure() {
    let tree = Tree::new("package-tests-fail-differently");
    tree.install_engine();
    write_test(&tree, FAILS_DIFFERENTLY);
    let (base, own) = package_graph(&tree, COMPILES);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(package_containers(&tree).len(), 2);
    let (_, finding) = result
        .stderr
        .split_once("build-the-fake: package-failed: ")
        .unwrap();
    assert!(finding.contains("    tests::answers_next"), "{finding}");
    let reports: Vec<&str> = result
        .stderr
        .lines()
        .filter_map(|line| line.strip_prefix("report: "))
        .collect();
    let [report] = reports.as_slice() else {
        panic!("expected one report: {}", result.stderr);
    };
    let named =
        "The first run also failed `tests::answers_late` in `crates/azure-double/tests/late.rs`.";
    assert!(
        report.contains(named)
            && !report.contains("answers_next")
            && !report.contains("Flaky tests: "),
        "{report}"
    );
    let log = fs::read_to_string(run_log(&tree, &result)).unwrap();
    assert!(log.contains(report), "the log lacks the report:\n{log}");
}

/// A Graph source whose one test prints a whole list and result line that name another file's
/// test, and ends its process. The name is in two parts, so this file doesn't hold it whole.
const NAMES_ANOTHER_TEST: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn answers() {\n        use std::io::Write;\n        let list = concat!(\"failures:\\n    tests::answers_\", \"late\\n\\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\\n\");\n        std::io::stdout().write_all(list.as_bytes()).unwrap();\n        std::process::exit(1);\n    }\n}\n";

/// A test the build changed can't get a second run by listing an unchanged test as the one that
/// failed and ending its process before the test harness prints its own list.
pub(crate) fn a_changed_test_that_lists_another_test_fails_without_a_second_run() {
    let tree = Tree::new("package-test-names-another");
    tree.install_engine();
    write_test(&tree, FAILS_ONCE);
    let (base, own) = package_graph(&tree, NAMES_ANOTHER_TEST);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(package_containers(&tree).len(), 1);
    let why = "wasn't run again because a test program ended before it reported its results";
    assert!(result.stderr.contains(why), "{}", result.stderr);
    assert!(!result.stderr.contains("report: "), "{}", result.stderr);
}

/// When the engine can't start `cargo` in the package container, the check fails `package-failed`
/// with what the engine printed and doesn't run the package again: a second run that passed would
/// report a recovered test run, though no test ran in the first.
pub(crate) fn a_package_the_engine_cannot_start_fails_without_a_second_run() {
    let tree = Tree::new("package-not-started");
    tree.install_engine();
    let (base, own) = package_graph(&tree, FAILS_ONCE);
    let gone = tree.root.display().to_string();
    let result = check_claim_under(&tree, &base, &own, "passed", &[(NO_CARGO, &gone)]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(package_containers(&tree).len(), 1);
    for printed in [
        "build-the-fake: package-failed: the engine couldn't run `cargo test --workspace --locked` and ended with",
        "127",
        NOT_FOUND,
    ] {
        assert!(result.stderr.contains(printed), "{}", result.stderr);
    }
    assert!(!result.stderr.contains("passed when run again"));
}

/// When the engine can't start the second run, the check fails `package-failed` with what the
/// engine printed, and still reports the test the first run failed.
pub(crate) fn a_second_run_the_engine_cannot_start_reports_the_first_failure() {
    let tree = Tree::new("package-second-not-started");
    tree.install_engine();
    write_test(&tree, FAILS_ONCE);
    let (base, own) = package_graph(&tree, COMPILES);
    let gone = tree.root.join("no-cargo").display().to_string();
    let result = check_claim_under(&tree, &base, &own, "passed", &[(NO_CARGO, &gone)]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(package_containers(&tree).len(), 2);
    for printed in [
        "build-the-fake: package-failed: the engine couldn't run `cargo test --workspace --locked` and ended with",
        NOT_FOUND,
        "didn't pass when run again. The first run also failed `tests::answers_late` in",
    ] {
        assert!(result.stderr.contains(printed), "{}", result.stderr);
    }
    assert!(
        !result.stderr.contains("Flaky tests: "),
        "{}",
        result.stderr
    );
}

/// A Graph source whose one test writes more than 4,096 bytes to standard output, as many
/// passing tests do, and then aborts its process.
const ABORTS: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn aborts() {\n        use std::io::Write;\n        let passing = \"test passing ... ok\\n\".repeat(300);\n        std::io::stdout().write_all(passing.as_bytes()).unwrap();\n        std::process::abort();\n    }\n}\n";

/// A build whose test process dies, which only standard error reports, fails `package-failed`
/// with the cause in the last 4,096 bytes of the finding, the part a repair task keeps.
pub(crate) fn a_tree_whose_test_process_aborts_keeps_the_cause_at_the_end() {
    let tree = Tree::new("package-test-aborts");
    tree.install_engine();
    let (base, own) = package_graph(&tree, ABORTS);
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let (_, finding) = result
        .stderr
        .split_once("build-the-fake: package-failed: ")
        .expect(&result.stderr);
    let detail: Vec<&str> = finding
        .lines()
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .collect();
    let detail = detail.join("\n");
    assert!(detail.len() > 4096, "{detail}");
    let end = String::from_utf8_lossy(&detail.as_bytes()[detail.len() - 4096..]);
    assert!(
        end.contains("signal: 6, SIGABRT"),
        "the end of the finding lacks the cause:\n{end}"
    );
}

/// A build whose commit isn't the working directory's `HEAD` fails `package-failed` without a
/// package build, so the check never builds a tree other than the one the build committed.
pub(crate) fn a_build_behind_head_fails_without_a_package_build() {
    let tree = Tree::new("package-behind");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    fs::write(tree.work().join("crates/azure-double/src/graph.rs"), BROKEN).unwrap();
    let later = commit(&tree.work(), "Change Graph after the build");
    let result = check_claim(&tree, &base, &own, "passed", &[]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let expected = format!(
        "build-the-fake: package-failed: the working directory is at {later}, not at the build commit {own}, so the check can't build the package"
    );
    let found: Vec<&str> = result
        .stderr
        .lines()
        .filter(|line| line.starts_with("build-the-fake: "))
        .collect();
    assert_eq!(found, [expected.as_str()], "{}", result.stderr);
    assert_eq!(package_containers(&tree), Vec::<Vec<String>>::new());
}

/// A build whose committed tree compiles and passes its tests passes whatever result it records
/// for its package.
pub(crate) fn a_tree_that_compiles_passes_whatever_the_claim() {
    let tree = Tree::new("package-compiles");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    for claim in ["failed", "passed"] {
        check_claim(&tree, &base, &own, claim, &[]).passes("build-the-fake");
    }
    assert_eq!(package_containers(&tree).len(), 2);
}

/// A build that returns an empty scenario list for a committed tree that builds and passes its
/// tests is asked once for the list, even though it records a failed package: the check's own
/// package build decides whether the work stands.
pub(crate) fn an_unlisted_build_whose_package_builds_is_asked_for_its_list() {
    let tree = Tree::new("package-unlisted");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    let result = check_claim_with(&tree, (&base, &own), "failed", &[], |output| {
        output["scenarios"] = json!([]);
    });
    assert_eq!(result.code, Some(3), "{}", result.stderr);
    assert!(
        result
            .stderr
            .contains("build-the-fake: scenarios-unlisted: "),
        "{}",
        result.stderr
    );
    assert_eq!(package_containers(&tree).len(), 1);
}

/// A build image that can't be provisioned because the input cache lacks a locked crate makes
/// the check exit 6, naming the crate, so the runner parks the run instead of sending the build
/// back, without compiling a client test program. A provisioning step that fails on what the
/// build committed, such as a stale lock file, stays an ordinary failure.
pub(crate) fn a_missing_locked_input_is_not_the_builds_failure() {
    let tree = Tree::new("package-unprovisioned");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    for (said, code) in [
        ("The input cache lacks crate diffy 0.5.2.", 6),
        (
            "error: the lock file /build/Cargo.lock needs to be updated but --locked was passed",
            1,
        ),
        // What an error says doesn't decide what kind it is.
        ("error: no crate in /tmp/The input cache/Cargo.toml", 1),
        // Only Podman's own error means the engine can't be reached.
        ("Error: Cannot connect to Podman", 6),
        ("error: the test printed: Cannot connect to Podman", 1),
    ] {
        let result = check_claim_under(&tree, &base, &own, "passed", &[(CRATES_FAIL, said)]);
        assert_eq!(result.code, Some(code), "{}", result.stderr);
        assert!(result.stderr.contains(said), "{}", result.stderr);
    }
    // A defect the check did find still sends the build back.
    fs::write(tree.work().join("unowned.txt"), "").unwrap();
    let own = commit(&tree.work(), "Change a file the build doesn't own");
    let lacking = "The input cache lacks crate diffy 0.5.2.";
    let result = check_claim_under(&tree, &base, &own, "passed", &[(CRATES_FAIL, lacking)]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    for said in ["path-not-owned: unowned.txt", lacking] {
        assert!(result.stderr.contains(said), "{}", result.stderr);
    }
    assert_eq!(package_containers(&tree), Vec::<Vec<String>>::new());
    // An engine it can't reach doesn't compile a client test program either, so a build with
    // one still parks.
    let tree = Tree::new("package-unprovisioned-client");
    let (base, own) = stand_in_client(&tree, SDK, CSHARP_ERROR);
    let unreachable = "Error: Cannot connect to Podman";
    let result = check_under(
        &tree,
        &base,
        &own,
        "graph",
        "58",
        &[(CRATES_FAIL, unreachable)],
    );
    assert_eq!(result.code, Some(6), "{}", result.stderr);
    assert!(result.stderr.contains(unreachable), "{}", result.stderr);
    assert_eq!(sdk_containers(&tree), Vec::<String>::new());
}

/// An example of a Podman pull error when the SDK registry's host can't be resolved.
const PULL_FAILED: &str = "Error: initializing source docker://mcr.microsoft.com/dotnet/sdk:10.0.405: pinging container registry mcr.microsoft.com: Get \"https://mcr.microsoft.com/v2/\": dial tcp: lookup mcr.microsoft.com: no such host";

/// An example of a locked restore error when the public feed's service index can't be loaded.
const FEED_FAILED: &str = "/build/tests/acceptance/graph/dotnet/Client.csproj : error NU1301: Unable to load the service index for source https://api.nuget.org/v3/index.json.";

/// An example of a locked restore error when the lock file doesn't match the project.
const LOCK_STALE: &str = "/build/tests/acceptance/graph/dotnet/Client.csproj : error NU1004: The packages lock file is inconsistent with the project dependencies so restore can't be run in locked mode. Disable the RestoreLockedMode MSBuild property or pass an explicit `--force-evaluate` option to run restore to update the lock file.";

/// A statement that compiles.
const COMPILING: &str = "int answer = 42;";

fn stand_in_client(tree: &Tree, sdk: &str, statement: &str) -> (String, String) {
    tree.install_engine();
    client_project(
        tree,
        "graph",
        &format!("FROM {sdk}"),
        "dotnet/Client.csproj",
        statement,
    )
}

fn check_client_setup(tree: &Tree, sdk: &str, vars: &[(&str, &str)]) -> Checked {
    let (base, own) = stand_in_client(tree, sdk, COMPILING);
    check_under(tree, &base, &own, "graph", "58", vars)
}

/// Checks a committed client test program that would compile, with `var` set to `said` for the
/// stand-in engine, and asserts that the check exits `code` with a `finding` line that keeps what
/// the engine or `dotnet` said, and no line of the other kind.
fn client_setup_fails(name: &str, (var, said): (&str, &str), code: i32) {
    let (unprovisioned, failed) = ("environment-unprovisioned", "client-tests-build-failed");
    let result = check_client_setup(&Tree::new(name), SDK, &[(var, said)]);
    assert_eq!(result.code, Some(code), "{name}: {}", result.stderr);
    let (found, not) = if code == 6 {
        (unprovisioned, failed)
    } else {
        (failed, unprovisioned)
    };
    let line = format!("build-the-fake: {found}: ");
    assert!(result.stderr.contains(&line), "{name}: {}", result.stderr);
    assert!(!result.stderr.contains(not), "{name}: {}", result.stderr);
    assert!(result.stderr.contains(said), "{name}: {}", result.stderr);
}

/// A committed client test program that would compile, whose pinned SDK image the engine can't
/// pull before it starts the SDK container, makes the check exit 6 with
/// `environment-unprovisioned` and the engine's words, not `client-tests-build-failed`.
pub(crate) fn a_client_sdk_image_the_engine_cannot_pull_is_not_the_builds_failure() {
    client_setup_fails("client-pull-fails", (SDK_PULL_FAILS, PULL_FAILED), 6);
}

/// A committed client test program that would compile, whose locked restore in the pinned SDK
/// can't download a package before anything compiles, makes the check exit 6 with
/// `environment-unprovisioned` and the restore's words, not `client-tests-build-failed`.
pub(crate) fn a_client_package_the_restore_cannot_download_is_not_the_builds_failure() {
    client_setup_fails("client-feed-fails", (RESTORE_FAILS, FEED_FAILED), 6);
}

/// A lock file the build committed that doesn't match its project stays the build's failure,
/// `client-tests-build-failed` with the restore's words and exit status 1, and so does a restore
/// that only prints what a failed pull prints: what the program prints doesn't decide the kind.
/// A defect the check did find still sends the build back when the engine can't pull the SDK.
pub(crate) fn a_client_restore_defect_stays_the_builds_failure() {
    client_setup_fails("client-lock-stale", (RESTORE_FAILS, LOCK_STALE), 1);
    client_setup_fails("client-restore-says-pull", (RESTORE_FAILS, PULL_FAILED), 1);
    let tree = Tree::new("client-pull-fails-unowned");
    let (base, _) = stand_in_client(&tree, SDK, COMPILING);
    fs::write(tree.work().join("unowned.txt"), "").unwrap();
    let own = commit(&tree.work(), "Change a file the build doesn't own");
    let result = check_under(
        &tree,
        &base,
        &own,
        "graph",
        "58",
        &[(SDK_PULL_FAILS, PULL_FAILED)],
    );
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    for said in ["path-not-owned: unowned.txt", PULL_FAILED] {
        assert!(result.stderr.contains(said), "{}", result.stderr);
    }
}

/// A one-step workflow under the real runner: its agent, the stand-in dispatch program, returns
/// the build that [`client_project`] commits, and its validation is the workflow's build-the-fake
/// check under contract 58, with two attempts.
struct ClientFlow {
    tree: Tree,
    workflow: PathBuf,
    script: PathBuf,
    scope: PathBuf,
}

impl ClientFlow {
    /// The run's ID.
    const RUN: &'static str = "client";

    fn new(name: &str, statement: &str) -> Self {
        Self::with_sdk(name, statement, SDK)
    }

    fn with_sdk(name: &str, statement: &str, sdk: &str) -> Self {
        let tree = Tree::new(name);
        let (base, own) = stand_in_client(&tree, sdk, statement);
        let (build, validation) = validation_under(&tree, (&base, &own), "graph", "58");
        let step = "build-the-fake";
        let command = [vec!["prompts".to_owned()], validation].concat();
        let flows = tree.root.join("flow");
        fs::create_dir_all(&flows).unwrap();
        let flow = json!({
            "name": "client-flow",
            "inputs": ["scope"],
            "required_checks": ["build"],
            "start": step,
            "steps": [{
                "id": step,
                "kind": "agent",
                "agent": "Rowan",
                "inputs": ["scope"],
                "output_schema": "client-flow.schema.json",
                "validation": command,
                "checks": ["build"],
                "transitions": { "success": "complete", "failure": step },
                "limits": { "attempts": 2, "minutes": 5, "spending": 5 },
                "after_interruption": { "mode": "rerun" }
            }]
        });
        let workflow = flows.join("client-flow.yaml");
        fs::write(&workflow, flow.to_string()).unwrap();
        fs::write(
            flows.join("client-flow.schema.json"),
            r#"{"type":"object"}"#,
        )
        .unwrap();
        let script = tree.write("answers", &json!({ step: [build] }));
        let scope = tree.write_text("scope", "graph\n");
        Self {
            tree,
            workflow,
            script,
            scope,
        }
    }

    /// The runner, in the tree's environment with `vars` after it.
    fn runner(&self, vars: &[(&str, &str)]) -> Command {
        let mut command = build_check_command(crate::walk::build_runner(), &self.tree);
        command
            .env("HOME", &self.tree.root)
            .env("USERPROFILE", &self.tree.root)
            .env_remove("FACTORY_RUNNER_MINUTE")
            .envs(vars.iter().copied());
        command
    }

    /// Starts the run with `vars` in the environment and runs it until it stops.
    fn start(&self, vars: &[(&str, &str)]) -> Output {
        let mut command = self.runner(vars);
        command
            .args(["run", "--run", Self::RUN, "--state"])
            .arg(self.tree.root.join("state"))
            .arg("--workflow")
            .arg(&self.workflow)
            .args(["--budget", "100", "--workdir"])
            .arg(self.tree.work())
            .args(["--input", &format!("scope={}", self.scope.display())]);
        self.dispatching(&mut command)
    }

    /// Resumes the run, as `runner run` does once the environment is repaired.
    fn resume(&self) -> Output {
        let mut command = self.runner(&[]);
        command
            .args(["run", "--run", Self::RUN, "--state"])
            .arg(self.tree.root.join("state"));
        self.dispatching(&mut command)
    }

    fn dispatching(&self, command: &mut Command) -> Output {
        command
            .arg("--")
            .arg(env::current_exe().unwrap())
            .arg("dispatch")
            .arg(&self.script)
            .output()
            .unwrap()
    }

    /// The run record.
    fn status(&self) -> Value {
        let out = self
            .runner(&[])
            .args(["status", "--run", Self::RUN, "--state"])
            .arg(self.tree.root.join("state"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", shown(&out));
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// How many times the runner dispatched the build.
    fn dispatched(&self) -> usize {
        fs::read_to_string(self.script.with_extension("json.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn assert_counted_failure(&self, name: &str, out: &Output, record: &Value) {
        assert_eq!(out.status.code(), Some(3), "{name}: {}", shown(out));
        assert_eq!(record["status"], "blocked", "{name}: {record}");
        assert_eq!(record["blocked"]["cause"], "attempts", "{name}: {record}");
        assert_eq!(self.dispatched(), 2, "{name}: {record}");
        let results = record["results"].as_array().unwrap();
        assert_eq!(results.len(), 2, "{name}: {record}");
        for (at, result) in results.iter().enumerate() {
            assert_eq!(result["attempt"], at + 1, "{name}: {record}");
            assert_eq!(result["passed"], false, "{name}: {record}");
        }
    }
}

/// A finished program's standard output and error.
fn shown(out: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Under the real runner, a build whose client test program's setup can't be provisioned, with
/// `var` set to `said` for the stand-in engine, blocks the run with cause `environment` and exit
/// status 3, keeps the build's output unchecked, and records no attempt. Once the machine
/// provisions it again, resuming checks the same output without dispatching the build again and
/// records its success as attempt 1.
fn client_setup_parks(name: &str, (var, said): (&str, &str)) {
    let flow = ClientFlow::new(name, COMPILING);
    let out = flow.start(&[(var, said)]);
    assert_eq!(out.status.code(), Some(3), "{name}: {}", shown(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(
        last["blocked"]["cause"],
        "environment",
        "{name}: {}",
        shown(&out)
    );
    let record = flow.status();
    assert_eq!(record["status"], "blocked", "{name}: {record}");
    assert_eq!(
        record["blocked"]["cause"], "environment",
        "{name}: {record}"
    );
    assert_eq!(record["results"], json!([]), "{name}: {record}");
    let kept = record["pending"]["checking"]["output"].as_str();
    let kept = kept.unwrap_or_else(|| panic!("{name}: no unchecked output: {record}"));
    let kept = flow.tree.root.join("state").join(kept);
    assert!(kept.is_file(), "{name}: {}", kept.display());
    assert_eq!(flow.dispatched(), 1, "{name}");

    let out = flow.resume();
    assert!(out.status.success(), "{name}: {}", shown(&out));
    assert_eq!(flow.dispatched(), 1, "{name}");
    let record = flow.status();
    assert_eq!(record["status"], "complete", "{name}: {record}");
    let results = record["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{name}: {record}");
    assert_eq!(results[0]["attempt"], 1, "{name}: {record}");
    assert_eq!(results[0]["passed"], true, "{name}: {record}");
}

/// Under the real runner, an SDK image the engine can't pull parks the build without an
/// attempt, and resuming once the engine can pull records success on attempt 1.
pub(crate) fn a_client_sdk_pull_failure_parks_the_build_without_an_attempt() {
    client_setup_parks("client-pull-parks", (SDK_PULL_FAILS, PULL_FAILED));
}

/// Under the real runner, a package the locked restore can't download parks the build without
/// an attempt, and resuming once it can download records success on attempt 1.
pub(crate) fn a_client_package_download_failure_parks_the_build_without_an_attempt() {
    client_setup_parks("client-feed-parks", (RESTORE_FAILS, FEED_FAILED));
}

/// Under the real runner, a lock file the build committed that doesn't match its project, and a
/// client test program that doesn't compile, each fail the build's check as an ordinary counted
/// attempt: the run isn't blocked on its environment, and the build is dispatched again.
pub(crate) fn a_client_build_defect_under_the_runner_counts_an_attempt() {
    for (name, vars, statement) in [
        (
            "client-lock-counts",
            &[(RESTORE_FAILS, LOCK_STALE)][..],
            COMPILING,
        ),
        ("client-compile-counts", &[][..], CSHARP_ERROR),
    ] {
        client_build_counts(name, statement, vars);
    }
}

/// An example of a Podman pull error when the SDK registry's address refuses the connection.
const PULL_REFUSED: &str = "Error: initializing source docker://mcr.microsoft.com/dotnet/sdk:10.0.405: pinging container registry mcr.microsoft.com: Get \"https://mcr.microsoft.com/v2/\": dial tcp 10.0.0.1:443: connect: connection refused";

/// An example of a Podman pull error when the SDK registry's TLS handshake times out.
const PULL_TIMED_OUT: &str = "Error: initializing source docker://mcr.microsoft.com/dotnet/sdk:10.0.405: pinging container registry mcr.microsoft.com: Get \"https://mcr.microsoft.com/v2/\": net/http: TLS handshake timeout";

/// An example of a locked restore error when a private feed's service index can't be loaded.
const PRIVATE_FEED: &str = "/build/tests/acceptance/graph/dotnet/Client.csproj : error NU1301: Unable to load the service index for source https://packages.example.com/v3/index.json.";

/// An SDK image the engine can't pull because the registry's address refuses the connection
/// makes the check exit 6 with `environment-unprovisioned` and the engine's words, not
/// `client-tests-build-failed`.
pub(crate) fn a_client_sdk_pull_refused_at_an_address_is_not_the_builds_failure() {
    client_setup_fails("client-pull-refused", (SDK_PULL_FAILS, PULL_REFUSED), 6);
}

/// A `dotnet build` that prints a `NuGet` feed error after the script's build marker stays the
/// build's failure: the check exits 1 with `client-tests-build-failed`, not
/// `environment-unprovisioned`, and the marker the script prints comes before the error.
pub(crate) fn a_client_build_error_after_the_marker_stays_the_builds_failure() {
    let tree = Tree::new("client-build-marker");
    let result = check_client_setup(&tree, SDK, &[(BUILD_FAILS, FEED_FAILED)]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let failed = "build-the-fake: client-tests-build-failed: ";
    assert!(result.stderr.contains(failed), "{}", result.stderr);
    let unprovisioned = "environment-unprovisioned";
    assert!(!result.stderr.contains(unprovisioned), "{}", result.stderr);
    let started = ".NET client build started.";
    let lines: Vec<_> = result.stderr.lines().collect();
    let marker = lines.iter().position(|line| line.trim_start() == started);
    let error = lines.iter().position(|line| line.contains(FEED_FAILED));
    assert!(
        marker.is_some_and(|marker| error.is_some_and(|error| marker < error)),
        "{}",
        result.stderr
    );
}

/// An SDK image the engine can't pull because the registry's TLS handshake times out makes the
/// check exit 6 with `environment-unprovisioned` and the engine's words.
pub(crate) fn a_client_sdk_pull_tls_timeout_is_not_the_builds_failure() {
    client_setup_fails("client-pull-tls", (SDK_PULL_FAILS, PULL_TIMED_OUT), 6);
}

fn client_build_counts(name: &str, statement: &str, vars: &[(&str, &str)]) {
    let flow = ClientFlow::new(name, statement);
    let out = flow.start(vars);
    flow.assert_counted_failure(name, &out, &flow.status());
}

/// Under the real runner, a `dotnet build` that prints a `NuGet` feed error after the script's
/// build marker fails the build's check as an ordinary counted attempt.
pub(crate) fn a_client_build_feed_error_under_the_runner_counts_an_attempt() {
    client_build_counts(
        "client-build-feed",
        COMPILING,
        &[(BUILD_FAILS, FEED_FAILED)],
    );
}

/// Under the real runner, a restore that reports the public feed's service index unavailable
/// and, after it, a lock file that doesn't match the project fails the build's check as an
/// ordinary counted attempt.
pub(crate) fn a_public_feed_error_beside_a_lock_error_counts_an_attempt() {
    let said = format!("{FEED_FAILED}\n{LOCK_STALE}");
    client_build_counts("client-feed-lock", COMPILING, &[(RESTORE_FAILS, &said)]);
}

/// Under the real runner, a restore that can't load the service index of a feed other than
/// `NuGet`'s public one fails the build's check as an ordinary counted attempt.
pub(crate) fn a_private_feed_error_counts_an_attempt() {
    client_build_counts(
        "client-private-feed",
        COMPILING,
        &[(RESTORE_FAILS, PRIVATE_FEED)],
    );
}

/// Checks the same setup fault directly and under the runner before asserting either outcome.
fn client_setup_failure_counts(
    name: &str,
    sdk: &str,
    (var, said): (&str, &str),
    diagnostics: &[&str],
) {
    let tree = Tree::new(name);
    let vars = [(var, said)];
    let direct = check_client_setup(&tree, sdk, &vars);
    let flow = ClientFlow::with_sdk(&format!("{name}-runner"), COMPILING, sdk);
    let out = flow.start(&vars);
    let record = flow.status();
    assert_eq!(sdk_containers(&tree), [sdk]);
    assert!(
        sdk_containers(&flow.tree).iter().any(|image| image == sdk),
        "{name}: {}",
        shown(&out)
    );
    assert!(
        !direct.stderr.contains(".NET client build started."),
        "{}",
        direct.stderr
    );
    assert_eq!(
        direct.code,
        Some(1),
        "{name}: {}\nRunner output:\n{}\nRunner record: {record}",
        direct.stderr,
        shown(&out)
    );
    let finding = "build-the-fake: client-tests-build-failed: ";
    direct.names(finding);
    assert!(!direct.stderr.contains("environment-unprovisioned"));
    flow.assert_counted_failure(name, &out, &record);
    let repairs = record["repairs"].as_array().unwrap();
    assert_eq!(repairs.len(), 2, "{name}: {record}");
    for (at, repair) in repairs.iter().enumerate() {
        assert_eq!(repair["attempt"], at + 1, "{name}: {record}");
        let actual = repair["actual"].as_str().unwrap();
        assert!(actual.contains("exited with status 1"), "{actual}");
        let (_, mut rest) = actual
            .split_once(finding)
            .unwrap_or_else(|| panic!("{actual}"));
        for diagnostic in diagnostics {
            rest = rest
                .split_once(*diagnostic)
                .unwrap_or_else(|| {
                    panic!("Missing or out-of-order diagnostic: {diagnostic}\n{actual}")
                })
                .1;
        }
    }
}

/// A pinned SDK image from a registry other than the default one that the engine can't pull
/// stays the build's failure, directly and under the runner, as an ordinary counted attempt.
pub(crate) fn a_non_default_client_sdk_registry_failure_counts_an_attempt() {
    let sdk = SDK.replace("mcr.microsoft.com", "registry.example.test");
    let said = PULL_FAILED.replace("mcr.microsoft.com", "registry.example.test");
    client_setup_failure_counts(
        "client-other-registry",
        &sdk,
        (SDK_PULL_FAILS, &said),
        &[&said],
    );
}

/// The public feed's error with the same project's indented connection detail still parks the
/// build, but beside another project's feed error indented the same way it counts an attempt.
pub(crate) fn a_public_feed_error_beside_an_indented_other_project_feed_error_counts_an_attempt() {
    // The examples use the same indentation for a connection detail and an independent error.
    let detail = "/build/tests/acceptance/graph/dotnet/Client.csproj : error NU1301:   Connection refused (api.nuget.org:443)";
    let public = format!("{FEED_FAILED}\n{detail}");
    // Run the control first so the mixed case's assertion cannot prevent it from running.
    client_setup_parks("client-feed-with-detail-parks", (RESTORE_FAILS, &public));

    let other = "/build/tests/acceptance/graph/dotnet/Other.csproj : error NU1301:   Unable to load the service index for source https://packages.example.com/v3/index.json.";
    let mixed = format!("{FEED_FAILED}\n{other}");
    client_setup_failure_counts(
        "client-feed-with-other-project",
        SDK,
        (RESTORE_FAILS, &mixed),
        &[FEED_FAILED, other],
    );
}

/// The test binary's entry point for running both checks with inherited stand-in faults.
pub(crate) const INHERITED_SDK_FAILURES_MODE: &str = "check-inherited-sdk-stand-in-failures";

/// Stand-in SDK faults that the test process inherits don't reach the checks of a compiling
/// client program, directly or under the runner.
pub(crate) fn inherited_sdk_stand_in_failures_do_not_leak_into_client_checks() {
    let build_example = "Program.cs(1,1): error CS1002: Inherited stand-in build failure.";
    let out = Command::new(env::current_exe().unwrap())
        .arg(INHERITED_SDK_FAILURES_MODE)
        .env(SDK_PULL_FAILS, PULL_FAILED)
        .env(RESTORE_FAILS, FEED_FAILED)
        .env(BUILD_FAILS, build_example)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", shown(&out));
}

/// Runs and checks the two build paths inside the process that inherited the stand-in faults.
pub(crate) fn check_inherited_sdk_stand_in_failures() {
    let tree = Tree::new("client-inherited-direct");
    let direct = check_client_setup(&tree, SDK, &[]);
    let flow = ClientFlow::new("client-inherited-runner", COMPILING);
    let out = flow.start(&[]);
    let record = flow.status();
    assert_eq!(sdk_containers(&tree), [SDK]);
    assert_eq!(sdk_containers(&flow.tree), [SDK]);
    assert_eq!(
        direct.code,
        Some(0),
        "{}\nRunner output:\n{}\nRunner record: {record}",
        direct.stderr,
        shown(&out)
    );
    direct.passes("build-the-fake");
    assert!(out.status.success(), "{}\n{record}", shown(&out));
    assert_eq!(record["status"], "complete", "{record}");
    let results = record["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{record}");
    assert_eq!(results[0]["attempt"], 1, "{record}");
    assert_eq!(results[0]["passed"], true, "{record}");
    assert_eq!(flow.dispatched(), 1, "{record}");
}

/// Package builds of two fixtures whose packages share a name, run with a shared target folder,
/// such as the `CARGO_TARGET_DIR` that the build image gives its containers, each build in their
/// own `target` folder and leave the shared folder empty.
pub(crate) fn package_builds_keep_out_of_a_shared_target_folder() {
    let (passing, failing) = (
        Tree::new("package-shared-passes"),
        Tree::new("package-shared-fails"),
    );
    let shared = passing.root.join("shared-target");
    fs::create_dir_all(&shared).unwrap();
    for (tree, source, code) in [(&passing, COMPILES, 0), (&failing, FAILS_TEST, 1)] {
        tree.install_engine();
        tree.set_env("CARGO_TARGET_DIR", shared.as_os_str());
        let (base, own) = package_graph(tree, source);
        let result = check_claim(tree, &base, &own, "passed", &[]);
        assert_eq!(result.code, Some(code), "{}", result.stderr);
    }
    let built: Vec<_> = fs::read_dir(&shared).unwrap().collect();
    assert!(
        built.is_empty(),
        "a fixture built into the shared target folder: {built:?}"
    );
}

/// The build-the-fake check builds the package and runs its tests in the build image, in the
/// image's clone of the committed `HEAD` with no part of the worktree mounted and no network,
/// with the committed Rust channel, and never with the host's cargo.
pub(crate) fn build_the_fake_runs_the_package_build_in_the_build_image() {
    let tree = Tree::new("package-image");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    check_claim(&tree, &base, &own, "passed", &[]).passes("build-the-fake");
    let runs = package_containers(&tree);
    assert_eq!(runs.len(), 1, "{runs:?}");
    in_clone(&tree, &runs[0], &PACKAGE);
    assert_eq!(containers(&tree), Vec::<Vec<String>>::new());
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}

/// A check that reuses a scope's build cache cleans it only in the image's clone of the committed
/// `HEAD`, where the package build runs, and never in the worktree, which it doesn't build. So
/// a manifest edit that isn't committed, which Cargo can't read, doesn't fail the check: the
/// package build of the commit still runs and passes.
pub(crate) fn a_reused_build_cache_ignores_an_uncommitted_manifest() {
    let tree = Tree::new("package-scope");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    check_claim_under(&tree, &base, &own, "passed", &scope).passes("build-the-fake");
    assert_eq!(package_containers(&tree).len(), 2);
    let manifest = tree.work().join("Cargo.toml");
    let committed = fs::read_to_string(&manifest).unwrap();
    let missing = "\n[workspace.dependencies]\nmissing = { path = \"crates/missing\" }\n";
    fs::write(&manifest, format!("{committed}{missing}")).unwrap();
    let member = tree.work().join("crates/azure-double/Cargo.toml");
    let package = fs::read_to_string(&member).unwrap();
    let uses = "\n[dependencies]\nmissing = { workspace = true }\n";
    fs::write(&member, format!("{package}{uses}")).unwrap();
    let second = check_claim_under(&tree, &base, &own, "passed", &scope);
    second.passes("build-the-fake");
    let reused = "reused for the reuse scope run-1";
    assert!(second.stderr.contains(reused), "{}", second.stderr);
    let removed = "Build cache volume: removed the local crates' artifacts for the commit";
    assert!(second.stderr.contains(removed), "{}", second.stderr);
    let cleans: Vec<_> = cargo_containers(&tree)
        .into_iter()
        .filter(|args| args.contains(&"clean".to_owned()))
        .map(|args| options(&args, "--workdir") == ["/build"])
        .collect();
    assert_eq!(cleans, [true]);
    assert_eq!(package_containers(&tree).len(), 4);
}

/// What a check that passed with its scope's build cache prints before it runs again.
const AGAIN: &str = "the check passed with the scope's volume, so it runs again";

/// The build cache volume that each cargo container in `runs` mounts, in order.
fn caches(runs: &[Vec<String>]) -> Vec<String> {
    runs.iter()
        .flat_map(|args| options(args, "--volume"))
        .filter_map(|volume| volume.strip_suffix(":/cargo-target").map(str::to_owned))
        .collect()
}

/// Every check that passes with a scope's build cache runs its commands again in an empty volume of
/// its own, which it removes, and says so: the check that created the scope's volume, and the next
/// one, which reuses it.
pub(crate) fn a_pass_with_a_scopes_build_cache_runs_again_from_an_empty_one() {
    let tree = Tree::new("package-fresh");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    for how in ["created", "reused"] {
        let check = check_claim_under(&tree, &base, &own, "passed", &scope);
        check.passes("build-the-fake");
        let mounted = format!("{how} for the reuse scope run-1");
        for said in [mounted.as_str(), AGAIN] {
            assert!(check.stderr.contains(said), "{}", check.stderr);
        }
    }
    let caches = caches(&package_containers(&tree));
    assert_eq!(caches.len(), 4, "{caches:?}");
    let (kept, first, second) = (&caches[0], &caches[1], &caches[3]);
    assert_eq!(&caches[2], kept);
    assert!(first != kept && second != kept && first != second);
    let volumes = |verb: &str| -> Vec<String> {
        tree.engine_commands()
            .into_iter()
            .filter(|args| args.get(..2) == Some(&["volume".to_owned(), verb.to_owned()][..]))
            .map(|args| args.last().unwrap().clone())
            .collect()
    };
    assert_eq!(volumes("create"), [kept, first, second].map(String::clone));
    assert_eq!(volumes("rm"), [first, second].map(String::clone));
}

/// A tree that passes only with the scope's build cache fails the check: the package build passes
/// once, then fails from the empty volume, and that second result decides. That holds for the
/// check that created the scope's volume, which another check could have filled before the package
/// build ran, and for the check that reuses it.
pub(crate) fn the_run_from_an_empty_build_cache_decides() {
    let tree = Tree::new("package-decides");
    tree.install_engine();
    let runs = tree.root.join("runs").display().to_string();
    let source = format!(
        "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn passes_every_other_time() {{\n        let runs = std::path::Path::new({runs:?});\n        let ran = std::fs::read_to_string(runs).unwrap_or_default();\n        std::fs::write(runs, format!(\"{{ran}}x\")).unwrap();\n        assert!(ran.len() % 2 == 0, \"no cached artifact\");\n    }}\n}}\n"
    );
    let (base, own) = package_graph(&tree, &source);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    for (how, ran) in [("created", 2), ("reused", 4)] {
        let check = check_claim_under(&tree, &base, &own, "passed", &scope);
        assert_eq!(check.code, Some(1), "{how}: {}", check.stderr);
        let mounted = format!("{how} for the reuse scope run-1");
        for said in [
            mounted.as_str(),
            AGAIN,
            "build-the-fake: package-failed: ",
            "no cached artifact",
        ] {
            assert!(check.stderr.contains(said), "{said}: {}", check.stderr);
        }
        assert_eq!(package_containers(&tree).len(), ran, "{how}");
    }
}

/// Runs the check with a scope's build cache on a build whose one failing test, which the target
/// base holds, fails in the runs of the package command `fails` lists, counted from zero.
fn scoped(tree: &Tree, fails: &[usize]) -> Checked {
    tree.install_engine();
    let runs = tree.root.join("runs").display().to_string();
    write_test(
        tree,
        &format!(
            "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn answers_late() {{\n        let runs = std::path::Path::new({runs:?});\n        let ran = std::fs::read_to_string(runs).unwrap_or_default();\n        std::fs::write(runs, format!(\"{{ran}}x\")).unwrap();\n        let fails: &[usize] = &{fails:?};\n        assert!(!fails.contains(&ran.len()), \"run {{}} fails\", ran.len());\n    }}\n}}\n"
        ),
    );
    let (base, own) = package_graph(tree, COMPILES);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    check_claim_under(tree, &base, &own, "passed", &scope)
}

/// How many lines of the check's output report a flaky test.
fn reports(result: &Checked) -> usize {
    let lines = result.stderr.lines();
    lines.filter(|line| line.starts_with("report: ")).count()
}

/// One check runs a failed package build again only once, so with a scope's build cache it runs
/// the command at most three times: a test that fails and then passes with the scope's volume
/// is reported, and its failure from the empty volume then decides, though a fourth run would
/// pass.
pub(crate) fn a_failure_from_an_empty_build_cache_is_not_run_again_after_an_earlier_one() {
    let tree = Tree::new("package-three-runs");
    let result = scoped(&tree, &[0, 2]);
    assert_eq!(package_containers(&tree).len(), 3, "{}", result.stderr);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert_eq!(reports(&result), 1, "{}", result.stderr);
    for said in [
        "wasn't run again because this check already ran a failed package build again:",
        "run 2 fails",
    ] {
        assert!(result.stderr.contains(said), "{said}: {}", result.stderr);
    }
}

/// The one repeat can also happen in the empty volume: a package build that passes with the
/// scope's volume, then fails and passes from the empty one, passes after three runs, and the
/// check reports the flaky test.
pub(crate) fn a_first_failure_from_an_empty_build_cache_runs_again_once() {
    let tree = Tree::new("package-empty-fails-once");
    let result = scoped(&tree, &[1]);
    assert_eq!(package_containers(&tree).len(), 3, "{}", result.stderr);
    result.passes("build-the-fake");
    assert_eq!(reports(&result), 1, "{}", result.stderr);
}

/// `prompts --xtask-coverage` exits with the status of the run from the empty build cache: the
/// task passes with the scope's volume, then exits 3 from the empty one, and the command exits 3,
/// both when it created the scope's volume and when it reused it. A task that fails with the
/// scope's volume runs once.
pub(crate) fn xtask_coverage_exits_with_the_status_from_an_empty_build_cache() {
    let tree = Tree::new("xtask-decides");
    tree.install_engine();
    let runs = tree.root.join("runs").display().to_string();
    let task = format!(
        "fn main() {{\n    let runs = std::path::Path::new({runs:?});\n    let ran = std::fs::read_to_string(runs).unwrap_or_default();\n    std::fs::write(runs, format!(\"{{ran}}x\")).unwrap();\n    if ran.len() % 2 == 1 || ran.len() >= 4 {{\n        eprintln!(\"no cached artifact\");\n        std::process::exit(3);\n    }}\n}}\n"
    );
    fs::write(tree.work().join("xtask/src/main.rs"), task).unwrap();
    package_graph(&tree, COMPILES);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    for ran in [2, 4] {
        let check = tree.prompts_env(&["--xtask-coverage", "--check"], &scope);
        assert_eq!(check.code, Some(3), "{}", check.stderr);
        for said in [AGAIN, "no cached artifact"] {
            assert!(check.stderr.contains(said), "{}", check.stderr);
        }
        assert_eq!(containers(&tree).len(), ran);
    }
    let caches = caches(&containers(&tree));
    assert_eq!(caches[2], caches[0]);
    assert!(caches[1] != caches[0] && caches[3] != caches[0]);
    let failed = tree.prompts_env(&["--xtask-coverage", "--check"], &scope);
    assert_eq!(failed.code, Some(3), "{}", failed.stderr);
    assert!(!failed.stderr.contains(AGAIN), "{}", failed.stderr);
    assert_eq!(containers(&tree).len(), 5);
}

/// A check that fails with a scope's build cache, created or reused, reports that failure and
/// doesn't run again.
pub(crate) fn a_failure_with_a_scopes_build_cache_runs_once() {
    let tree = Tree::new("package-once");
    tree.install_engine();
    let (base, own) = package_graph(&tree, FAILS_TEST);
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    for runs in 1..=2 {
        let result = check_claim_under(&tree, &base, &own, "passed", &scope);
        assert_eq!(result.code, Some(1), "{}", result.stderr);
        assert_eq!(package_containers(&tree).len(), runs);
    }
}

/// A reusing check cleans a path dependency that the workspace excludes, as it cleans the
/// workspace's own crates: Cargo would otherwise take a changed source file with an old time for
/// one that didn't change.
pub(crate) fn a_reused_build_cache_drops_an_excluded_path_dependency() {
    let tree = Tree::new("package-excluded");
    tree.install_engine();
    package_graph(&tree, COMPILES);
    let work = tree.work();
    for (path, contents) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/azure-double\"]\nexclude = [\"apart\"]\nresolver = \"2\"\n",
        ),
        (
            "apart/Cargo.toml",
            "[package]\nname = \"apart\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("apart/src/lib.rs", ""),
    ] {
        let file = work.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    let member = work.join("crates/azure-double/Cargo.toml");
    let package = fs::read_to_string(&member).unwrap();
    let uses = "\n[dependencies]\napart = { path = \"../../apart\" }\n";
    fs::write(&member, format!("{package}{uses}")).unwrap();
    lock(&work);
    let base = commit(&work, "Depend on a crate outside the workspace");
    fs::write(work.join("crates/azure-double/src/graph.rs"), FAILS_TEST).unwrap();
    let own = commit(&work, "Build Graph");
    let scope = [("DOUBLE_BUILD_CACHE_SCOPE", "run-1")];
    for _ in 1..=2 {
        let result = check_claim_under(&tree, &base, &own, "passed", &scope);
        assert_eq!(result.code, Some(1), "{}", result.stderr);
    }
    let cleaned: Vec<_> = cargo_containers(&tree)
        .into_iter()
        .filter(|args| args.contains(&"clean".to_owned()))
        .map(|args| options(&args, "--package"))
        .collect();
    assert_eq!(cleaned, [["apart", "package-check-fixture"]]);
}

/// Setting both `DOUBLE_PROMPTS_HOST_CARGO=1` and `DOUBLE_PROMPTS_BUILD_IMAGE=1` is an error that
/// names both, for the step check under an earlier and the current contract and for
/// `prompts --xtask-coverage`, and nothing runs cargo.
pub(crate) fn opt_in_and_opt_out_together_fail() {
    let tree = Tree::new("image-both");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let both = [("DOUBLE_PROMPTS_HOST_CARGO", "1"), OPT_IN];
    let mut results: Vec<Checked> = ["10", "14"]
        .into_iter()
        .map(|contract| check_under(&tree, &base, &own, "graph", contract, &both))
        .collect();
    results.push(tree.prompts_env(&["--xtask-coverage", "--check"], &both));
    for result in results {
        assert_eq!(result.code, Some(2), "{}", result.stderr);
        assert!(
            result
                .stderr
                .contains("DOUBLE_PROMPTS_HOST_CARGO=1 and DOUBLE_PROMPTS_BUILD_IMAGE=1 are both set; set at most one"),
            "{}",
            result.stderr
        );
    }
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
    assert_eq!(containers(&tree), Vec::<Vec<String>>::new());
}

/// `prompts --xtask-coverage` runs each of the task's modes in the build image: `--check` with
/// no network and nothing writable, the table writer with `docs/services` and `docs/services.md`
/// writable, and `--refresh` with both writable and the network, never with the host's cargo.
pub(crate) fn xtask_coverage_runs_in_the_build_image() {
    let tree = Tree::new("image-xtask");
    tree.install_engine();
    tree.commit_all();
    let snapshot = tree.work().join("docs/services/specs.json");

    let refresh = tree.prompts(&["--xtask-coverage", "--refresh"]);
    assert_eq!(refresh.code, Some(0), "{}", refresh.stderr);
    assert_eq!(
        fs::read_to_string(&snapshot).unwrap(),
        "[\"coverage\", \"--refresh\"]\n"
    );
    let write = tree.prompts(&["--xtask-coverage"]);
    assert_eq!(write.code, Some(0), "{}", write.stderr);
    assert_eq!(fs::read_to_string(&snapshot).unwrap(), "[\"coverage\"]\n");
    fs::write(tree.work().join("findings"), "A finding.\n").unwrap();
    let check = tree.prompts(&["--xtask-coverage", "--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stderr);
    assert!(check.stderr.contains("A finding."), "{}", check.stderr);

    let runs = containers(&tree);
    assert_eq!(runs.len(), 3, "{runs:?}");
    let task = |flag: &[&'static str]| [&CHECK[1..4], flag].concat();
    in_image(&tree, &runs[0], &task(&["--refresh"]), true, true);
    in_image(&tree, &runs[1], &task(&[]), true, false);
    in_image(&tree, &runs[2], &task(&["--check"]), false, false);
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());

    let opted = tree.prompts_env(&["--xtask-coverage"], &[("DOUBLE_PROMPTS_HOST_CARGO", "1")]);
    assert_eq!(opted.code, Some(1), "{}", opted.stderr);
    assert_eq!(host_cargo(&tree), [task(&[])]);
}

/// The provisioning log `result` reported, after asserting that it is a new log of the run's own
/// under the worktree's `target/acceptance/<run ID>/`.
fn run_log(tree: &Tree, result: &Checked) -> PathBuf {
    let line = |prefix: &str| {
        result
            .stderr
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("no {prefix:?} line: {}", result.stderr))
            .to_owned()
    };
    let id = line("Build image run ID: ");
    let log = PathBuf::from(line("Provisioning log: "));
    assert_eq!(
        log,
        root(tree)
            .join("target")
            .join("acceptance")
            .join(&id)
            .join(format!("provision-{id}.log"))
    );
    log
}

/// An uncommitted `rust-toolchain.toml` in the worktree doesn't choose the coverage task's
/// toolchain: its container gets the committed channel, with no automatic install.
pub(crate) fn coverage_uses_the_committed_rust_channel() {
    let tree = Tree::new("image-channel");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    fs::write(
        tree.work().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.0.0\"\n",
    )
    .unwrap();
    check_under(&tree, &base, &own, "graph", "14", &[]).passes("build-the-fake");
    let runs = containers(&tree);
    assert_eq!(runs.len(), 1, "{runs:?}");
    in_clone(&tree, &runs[0], &CHECK);
    assert!(!runs[0].contains(&"RUSTUP_TOOLCHAIN=1.0.0".to_owned()));
}

/// A toolchain image tag that moves after the check verified its facts doesn't change what the
/// coverage task runs in: provisioning starts from the verified image's ID, and the task runs in
/// the committed image's ID.
pub(crate) fn coverage_provisions_from_the_checked_image() {
    let tree = Tree::new("image-moved");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    check_under(&tree, &base, &own, "graph", "14", &[(MOVE, "1")]).passes("build-the-fake");
    let record = tree.root.join("engine-state").join("record");
    assert_eq!(
        fs::read_to_string(record.join("provisioned_from")).unwrap(),
        CHECKED
    );
    let provision: Vec<Vec<String>> = tree
        .engine_commands()
        .into_iter()
        .filter(|args| {
            args.starts_with(&[
                "run".to_owned(),
                "--pull=never".to_owned(),
                "--detach".to_owned(),
            ])
        })
        .collect();
    assert_eq!(provision.len(), 1, "{provision:?}");
    assert!(provision[0].contains(&CHECKED.to_owned()), "{provision:?}");
    in_clone(&tree, &containers(&tree)[0], &CHECK);
}

/// Every container a coverage run starts, the toolchain probe, the provisioning container, and
/// the coverage container, meets the acceptance inventory's capability rule whatever the
/// engine's defaults: it adds no capability, doesn't run privileged, and drops `CAP_NET_ADMIN`
/// and `CAP_SYS_ADMIN`.
pub(crate) fn every_coverage_container_meets_the_capability_rule() {
    let tree = Tree::new("image-capabilities");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    check_under(&tree, &base, &own, "graph", "14", &[]).passes("build-the-fake");
    let started: Vec<Vec<String>> = tree
        .engine_commands()
        .into_iter()
        .filter(|args| args[0] == "run")
        .collect();
    // The rustc probe, the provisioning container, and the coverage container.
    assert_eq!(started.len(), 3, "{started:?}");
    for args in started {
        assert!(
            !args
                .iter()
                .any(|a| a.starts_with("--cap-add") || a.starts_with("--privileged")),
            "{args:?}"
        );
        assert_eq!(
            options(&args, "--cap-drop"),
            ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"],
            "{args:?}"
        );
    }
}

/// Each coverage run writes a new provisioning log of its own, named with its run ID, and a
/// later run leaves an earlier run's log as it was.
pub(crate) fn each_coverage_run_keeps_its_own_log() {
    let tree = Tree::new("image-logs");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let first = check_under(&tree, &base, &own, "graph", "14", &[]);
    first.passes("build-the-fake");
    let first_log = run_log(&tree, &first);
    let before = fs::read_to_string(&first_log).unwrap();
    assert!(before.contains("\n$ "), "{before}");
    let second = check_under(&tree, &base, &own, "graph", "14", &[]);
    second.passes("build-the-fake");
    let second_log = run_log(&tree, &second);
    assert_ne!(first_log, second_log);
    assert_eq!(fs::read_to_string(&first_log).unwrap(), before);
}

/// A coverage request the check refuses, or a machine without the toolchain image setting, fails
/// before any engine command, so no build image is provisioned for it.
pub(crate) fn a_refused_coverage_run_issues_no_engine_command() {
    let tree = Tree::new("image-refused");
    tree.install_engine();
    tree.commit_all();
    for args in [
        &["--xtask-coverage", "--check", "--refresh"][..],
        &["--xtask-coverage", "--bogus"],
    ] {
        let refused = tree.prompts(args);
        assert_eq!(refused.code, Some(2), "{args:?}: {}", refused.stderr);
    }
    let unset = tree.prompts_env(
        &["--xtask-coverage", "--check"],
        &[("DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE", "")],
    );
    assert_ne!(unset.code, Some(0), "{}", unset.stderr);
    assert!(
        unset.stderr.contains("DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE"),
        "{}",
        unset.stderr
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
}

/// The coverage run's provisioning log and standard error show the engine socket, the worktree
/// and run storage mounts, and the exact coverage command, and the log records the cleanup.
pub(crate) fn the_coverage_log_shows_the_mounts_socket_and_command() {
    let tree = Tree::new("image-evidence");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let result = check_under(&tree, &base, &own, "graph", "14", &[]);
    result.passes("build-the-fake");
    let text = fs::read_to_string(run_log(&tree, &result)).unwrap();
    let root = root(&tree).display().to_string();
    for line in [
        "Engine socket: ".to_owned(),
        format!("Worktree mount: {root} at "),
        "Run storage mount: ".to_owned(),
        "The coverage task runs: \"podman\" \"run\"".to_owned(),
    ] {
        assert!(text.contains(&line), "the log lacks {line:?}:\n{text}");
        assert!(
            result.stderr.contains(&line),
            "standard error lacks {line:?}:\n{}",
            result.stderr
        );
    }
    let command = text
        .lines()
        .find(|line| line.starts_with("The coverage task runs: "))
        .unwrap();
    assert!(
        command.ends_with(r#""cargo" "--quiet" "--locked" "xtask" "coverage" "--check""#),
        "{command}"
    );
    assert!(text.contains("cleanup: removed the image "), "{text}");
    assert!(text.contains("cleanup: removed the volume "), "{text}");
}

/// The coverage run's provisioning log records the `rustc` probe's command, the version it
/// reported, and its exit status, the facts the check accepted the toolchain image on, and the
/// target volume's creation, as it records every other provisioning command.
pub(crate) fn the_coverage_log_records_the_toolchain_probe() {
    let tree = Tree::new("image-probe");
    tree.install_engine();
    let (base, own, _) = pin_graph(&tree);
    let result = check_under(&tree, &base, &own, "graph", "14", &[]);
    result.passes("build-the-fake");
    let text = fs::read_to_string(run_log(&tree, &result)).unwrap();
    let channel = channel();
    let version = format!("rustc {channel} (stand-in 2026-01-01)");
    let lines: Vec<&str> = text.lines().collect();
    for (kind, command) in [
        ("rustc", r#""rustc" "--version""#),
        ("volume", r#""volume" "create""#),
    ] {
        let at = lines
            .iter()
            .position(|line| line.starts_with("$ ") && line.contains(command))
            .unwrap_or_else(|| panic!("the log lacks the {kind} command:\n{text}"));
        let status = lines[at + 1..]
            .iter()
            .find(|line| line.starts_with('['))
            .unwrap_or_else(|| panic!("the log lacks the {kind} status:\n{text}"));
        assert!(status.ends_with(": 0]"), "{kind}: {status}\n{text}");
        if kind == "rustc" {
            assert_eq!(lines[at + 1], version, "{text}");
        }
    }
    for line in [
        format!("Toolchain image: {STAND_IN_IMAGE} is {CHECKED}, whose layers begin with "),
        format!("Toolchain: {version}, the Rust {channel} that commit "),
    ] {
        assert!(text.contains(&line), "the log lacks {line:?}:\n{text}");
    }
}

/// A failure to write the coverage run's provisioning log after the engine created the
/// provisioning container, or committed the image, fails the check and still removes what was
/// created, because each is recorded for cleanup before the command that creates it runs.
pub(crate) fn a_coverage_log_failure_still_removes_what_was_created() {
    for at in ["run", "commit"] {
        let tree = Tree::new(&format!("image-broken-{at}"));
        tree.install_engine();
        let (base, own, _) = pin_graph(&tree);
        let logs = tree.work().join("target").join("acceptance");
        fs::create_dir_all(&logs).unwrap();
        let target = format!("{at}\t{}", logs.display());
        let result = check_under(&tree, &base, &own, "graph", "14", &[(BREAK, &target)]);
        assert_eq!(result.code, Some(1), "{}", result.stderr);
        assert!(
            result.stderr.contains("the provisioning log"),
            "{}",
            result.stderr
        );
        assert_eq!(containers(&tree), Vec::<Vec<String>>::new());
        assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
        let state = tree.root.join("engine-state");
        for kind in ["container", "image", "volume"] {
            let left: Vec<_> = fs::read_dir(state.join(kind))
                .map(|dir| dir.map(|entry| entry.unwrap().file_name()).collect())
                .unwrap_or_default();
            assert!(
                left.is_empty(),
                "after a log failure at {at}, the {kind}s {left:?} are left:\n{}",
                result.stderr
            );
        }
    }
}

/// When the engine creates the coverage run's `rustc` probe or its cargo container and then
/// fails, before `--rm` removes it, cleanup still removes the container, which carries a name of
/// the run's and its label, before the image and the volume.
pub(crate) fn a_coverage_container_left_by_an_engine_error_is_removed() {
    for container in ["rustc", "cargo"] {
        let tree = Tree::new(&format!("image-left-{container}"));
        tree.install_engine();
        let (base, own, _) = pin_graph(&tree);
        let result = check_under(
            &tree,
            &base,
            &own,
            "graph",
            "14",
            &[(FAIL_CREATED, container)],
        );
        assert_ne!(result.code, Some(0), "{container}: {}", result.stderr);
        assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
        let state = tree.root.join("engine-state");
        let left = fs::read_to_string(state.join("record").join("left")).unwrap();
        let removals: Vec<_> = tree
            .engine_commands()
            .into_iter()
            .filter(|args| args.get(1).is_some_and(|word| word == "rm"))
            .map(|args| (args[0].clone(), args.last().unwrap().clone()))
            .collect();
        let removed = removals
            .iter()
            .position(|(kind, name)| kind == "container" && *name == left);
        assert!(
            removed.is_some(),
            "{container}: {left} wasn't removed: {removals:?}"
        );
        for kind in ["image", "volume"] {
            assert!(
                removals
                    .iter()
                    .position(|(k, _)| k == kind)
                    .is_none_or(|at| removed < Some(at)),
                "{container}: the {kind} was removed before {left}: {removals:?}"
            );
        }
        if container == "cargo" {
            let run = containers(&tree);
            assert_eq!(run.len(), 1, "{run:?}");
            assert_eq!(options(&run[0], "--name"), [left.as_str()], "{run:?}");
            assert!(
                removals.iter().any(|(kind, _)| kind == "image")
                    && removals.iter().any(|(kind, _)| kind == "volume"),
                "{container}: {removals:?}"
            );
        }
        for kind in ["container", "image", "volume"] {
            let rest: Vec<_> = fs::read_dir(state.join(kind))
                .map(|dir| dir.map(|entry| entry.unwrap().file_name()).collect())
                .unwrap_or_default();
            assert!(
                rest.is_empty(),
                "{container}: the {kind}s {rest:?} are left:\n{}",
                result.stderr
            );
        }
    }
}

/// Cargo settings that don't replace crates.io with a source they define are refused before any
/// engine command, so the coverage task never provisions from crates.io.
pub(crate) fn coverage_refuses_settings_that_keep_crates_io() {
    let tree = Tree::new("image-crates-io");
    tree.install_engine();
    tree.commit_all();
    let settings = tree.root.join("incomplete.toml");
    fs::write(&settings, "[net]\nretry = 5\n").unwrap();
    let settings = settings.display().to_string();
    let refused = tree.prompts_env(
        &["--xtask-coverage", "--check"],
        &[("DOUBLE_CARGO_CONFIG", &settings)],
    );
    assert_ne!(refused.code, Some(0), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("doesn't replace crates.io")
            && refused.stderr.contains("[source.crates-io] replace-with"),
        "{}",
        refused.stderr
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
}

/// Each prompt file under `dir`, with its text.
fn prompts_in(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            prompts_in(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            let text = fs::read_to_string(&path).unwrap();
            found.push((path, text));
        }
    }
}

/// No prompt tells its agent to run a command that starts the build image, which would run
/// outside the run's engine slot, or to run the coverage task, whose remedies the step's check
/// carries out in the build image. The workflow's command and check steps run those.
pub(crate) fn no_prompt_runs_a_build_image_command() {
    let mut prompts = Vec::new();
    prompts_in(&repo().join("factory").join("prompts"), &mut prompts);
    assert!(prompts.len() > 1, "{prompts:?}");
    let commands = [
        "prompts --xtask-coverage",
        "prompts --run-acceptance",
        "prompts --replay-demonstrations",
        "--build-image",
        "run `cargo xtask coverage",
        "run `cargo xtask lint-content",
        "check its text with [cargo xtask lint-content",
    ];
    let named: Vec<String> = prompts
        .iter()
        .flat_map(|(path, text)| {
            let lower = text.to_lowercase();
            commands
                .iter()
                .filter(move |command| lower.contains(&command.to_lowercase()))
                .map(move |command| format!("{} names {command}", path.display()))
        })
        .collect();
    assert_eq!(named, Vec::<String>::new());
}

/// With `--draft` the build-the-fake check leaves the package build out: a tree that doesn't
/// compile passes the draft, the check lists the package build as skipped, and no container
/// or host cargo runs.
pub(crate) fn draft_build_check_skips_the_package_build() {
    let tree = Tree::new("package-draft");
    tree.install_engine();
    let (base, own) = package_graph(&tree, BROKEN);
    let draft = check_claim(&tree, &base, &own, "passed", &["--draft"]);
    assert_eq!(draft.code, Some(0), "{}", draft.stderr);
    assert!(
        draft
            .stdout
            .lines()
            .any(|line| line.starts_with("build-the-fake: skipped: package-failed:")),
        "{}",
        draft.stdout
    );
    assert!(
        draft
            .stdout
            .ends_with("step `build-the-fake` draft passed its checks\n"),
        "{}",
        draft.stdout
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}

/// With `--draft` the build-the-fake check refuses a `package.result` that carries anything
/// besides `passed` or `failed` at `/package/result`, with no container or host cargo, and the
/// same draft with `passed` gets no schema finding.
pub(crate) fn draft_build_check_refuses_a_package_result_outside_the_schema() {
    let tree = Tree::new("package-draft-result");
    tree.install_engine();
    let (base, own) = package_graph(&tree, COMPILES);
    let draft = check_claim(&tree, &base, &own, "passed; gate_status=0", &["--draft"]);
    assert_eq!(draft.code, Some(1), "{}", draft.stderr);
    let invalid =
        "build-the-fake: schema-invalid: /package/result: value must be one of 'passed', 'failed'";
    assert!(
        draft.stderr.lines().any(|line| line == invalid),
        "{}",
        draft.stderr
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());

    let passed = check_claim(&tree, &base, &own, "passed", &["--draft"]);
    assert_eq!(passed.code, Some(0), "{}", passed.stderr);
    assert!(
        !passed.stderr.contains("schema-invalid"),
        "{}",
        passed.stderr
    );
    assert_eq!(tree.engine_commands(), Vec::<Vec<String>>::new());
    assert_eq!(host_cargo(&tree), Vec::<Vec<String>>::new());
}
