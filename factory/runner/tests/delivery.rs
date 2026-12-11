//! A pending service consumes feedback from its published prerequisite.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Run(PathBuf);
impl Drop for Run {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn git(path: &Path, args: &[&str]) -> String {
    ok(hermetic("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap())
}

fn hermetic(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

impl Run {
    fn new(prefix: &str) -> Self {
        let root = env::current_dir()
            .unwrap()
            .join(format!("{prefix}-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let stack = Self(root);
        let root = &stack.0;
        git(root, &["init", "--bare", "remote.git"]);
        git(root, &["clone", "remote.git", "checkout"]);
        let repo = root.join("checkout");
        git(&repo, &["switch", "-c", "trunk"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        commit(&repo, &["README.md"], "base");
        git(&repo, &["push", "origin", "trunk"]);
        for dir in ["state", "api"] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        stack.run(&[
            "init",
            "trunk",
            "fixture",
            root.join("api").to_str().unwrap(),
        ]);
        stack.refs("trunk");
        stack
    }

    fn cmd(&self, args: &[&str]) -> Output {
        hermetic(env!("CARGO_BIN_EXE_delivery"))
            .env("CARGO_TARGET_DIR", self.0.join("build"))
            .current_dir(self.0.join("checkout"))
            .arg(self.0.join("state"))
            .args(args)
            .output()
            .unwrap()
    }
    fn run(&self, args: &[&str]) -> String {
        ok(self.cmd(args))
    }
    fn tree(&self, name: &str) -> PathBuf {
        self.0.join("state").join(name)
    }
    fn api(&self, name: &str, data: &Value) {
        page(&self.0.join("api"), name, data);
    }
    fn refs(&self, name: &str) -> String {
        let sha = git(&self.0.join("remote.git"), &["rev-parse", name]);
        self.api(&format!("ref-{name}.json"), &json!({"object":{"sha":sha}}));
        sha
    }
    fn pull(&self, id: u64, name: &str, parent: &str) {
        self.api(&format!("{id}-pull.json"),&json!({"state":"open","head":{"ref":name,"sha":self.refs(name),"repo":{"full_name":"Azure/double"}},"base":{"ref":parent,"repo":{"full_name":"Azure/double"}}}));
    }
    fn layer(&self, name: &str, parent: &str, scope: &str, id: Option<u64>) -> String {
        self.run(&["layer", name, parent, scope]);
        let sha = self.change(name, scope, false);
        if let Some(pr) = id {
            git(&self.tree(name), &["push", "origin", name]);
            self.pull(pr, name, parent);
            for kind in ["reviews", "inline", "conversation"] {
                self.api(&format!("{pr}-{kind}-1.json"), &json!([]));
            }
            self.run(&["attach", name, &pr.to_string()]);
        }
        self.check(name);
        sha
    }
    fn change(&self, name: &str, scope: &str, corrected: bool) -> String {
        let dir = self.tree(name).join(scope);
        fs::create_dir_all(dir.join("tests")).unwrap();
        let (dependency, original, repair, prefix) = match name {
            "vault" => (
                "core = { package='fixture-core', path='../../shared/core' }",
                "core::response(n)",
                r#"core::response(n).replace("code=", "vault=")"#,
                "vault=",
            ),
            "storage" => (
                "vault = { package='fixture-vault', path='../vault' }",
                "vault::response(n)",
                r#"vault::response(n).replace("vault=", "storage=")"#,
                "storage=",
            ),
            _ => (
                "",
                r#"format!("raw:{n}")"#,
                r#"format!("code={n}")"#,
                "code=",
            ),
        };
        let manifest = dir.join("Cargo.toml");
        fs::write(&manifest,format!("[workspace]\n[package]\nname='fixture-{name}'\nversion='0.1.0'\nedition='2024'\n[lib]\npath='lib.rs'\n[dependencies]\n{dependency}\n")).unwrap();
        fs::write(
            dir.join("lib.rs"),
            format!(
                "pub fn response(n:u16)->String {{ {} }}",
                if corrected { repair } else { original }
            ),
        )
        .unwrap();
        let expected = if corrected { prefix } else { "raw:" };
        fs::write(dir.join("tests/case.rs"),format!("#[test] fn client_reads_code() {{ for n in [400,429] {{ assert_eq!(fixture_{name}::response(n), format!(\"{expected}{{n}}\")); }} }}")).unwrap();
        fs::write(
            dir.join("README.md"),
            format!("The response has the form `{expected}<status>`."),
        )
        .unwrap();
        ok(hermetic(env!("CARGO"))
            .current_dir(&dir)
            .args(["generate-lockfile", "--offline"])
            .output()
            .unwrap());
        commit(
            &self.tree(name),
            &[],
            if corrected {
                "repair response"
            } else {
                "original response"
            },
        )
    }
    fn check(&self, name: &str) {
        ok(self.scenarios(name));
    }
    fn scenarios(&self, name: &str) -> Output {
        let scope = if name == "core" { "shared" } else { "services" };
        self.cmd(&[
            "check",
            name,
            env!("CARGO"),
            "test",
            "--locked",
            "--offline",
            "--manifest-path",
            &format!("{scope}/{name}/Cargo.toml"),
        ])
    }
    fn regression(&self, name: &str) {
        let result = self.scenarios(name);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("client_reads_code ... FAILED"),
            "{result:?}"
        );
    }
    fn fix(&self, name: &str, scope: &str) -> String {
        let sha = self.change(name, scope, true);
        self.run(&[
            "decide",
            name,
            "1:inline:1",
            "1",
            &sha,
            "applied",
            "Corrected behavior, tests and docs",
        ]);
        self.check(name);
        sha
    }
    fn prepare(&self, name: &str) -> Value {
        serde_json::from_str(&self.run(&["prepare", name])).unwrap()
    }
    fn blocked(&self, args: &[&str]) {
        assert!(!self.cmd(args).status.success(), "{args:?}");
    }
}

#[test]
fn shared_correction_replays_open_and_unpublished_descendants_before_transport() {
    let s = Run::new("repair");
    let trunk = s.refs("trunk");
    let old_core = s.layer("core", "trunk", "shared/core", Some(1));
    let old_vault = s.layer("vault", "core", "services/vault", Some(2));
    s.layer("storage", "vault", "services/storage", None);
    s.layer("queue", "trunk", "services/queue", None);
    let independent = s.prepare("queue");
    s.api(
        "1-inline-1.json",
        &json!([{"id":1,"body":"the shared response is missing a field"}]),
    );
    s.run(&["poll", "core"]);
    s.blocked(&["prepare", "storage"]);
    let scenario = s.tree("core").join("shared/core/tests/case.rs");
    let expected = fs::read_to_string(&scenario)
        .unwrap()
        .replace("raw:", "code=");
    fs::write(scenario, expected).unwrap();
    commit(&s.tree("core"), &[], "lock corrected response scenario");
    s.regression("core");
    let core = s.fix("core", "shared/core");
    assert_eq!(s.refs("core"), old_core);
    let plan = s.prepare("core");
    assert_eq!(plan["lease"], old_core);
    assert_eq!(plan["sha"], core);
    s.blocked(&["transport", "core", &trunk, &old_core, &old_core]);
    // A competing remote commit must not become the lease for this repair.
    let peer = s.0.join("peer");
    git(&s.0, &["clone", "--branch", "core", "remote.git", "peer"]);
    let other = commit(&peer, &["peer"], "concurrent edit");
    git(&peer, &["push", "origin", "core"]);
    s.refs("core");
    s.blocked(&["transport", "core", &trunk, &core, &old_core]);
    assert_eq!(s.prepare("queue"), independent);
    // The competing author restores the original ref in this disposable remote.
    git(
        &peer,
        &[
            "push",
            &format!("--force-with-lease=refs/heads/core:{other}"),
            "origin",
            &format!("{old_core}:refs/heads/core"),
        ],
    );
    s.refs("core");
    update(&s, "core", "trunk", 1, &core, &old_core);
    s.blocked(&["prepare", "vault"]);
    git(&s.tree("vault"), &["rebase", "--onto", &core, &old_core]);
    s.regression("vault");
    let vault = s.fix("vault", "services/vault");
    assert_eq!(s.prepare("vault")["lease"], old_vault);
    update(&s, "vault", "core", 2, &vault, &old_vault);
    s.blocked(&["prepare", "storage"]);
    git(
        &s.tree("storage"),
        &["rebase", "--onto", &vault, &old_vault],
    );
    s.regression("storage");
    let storage = s.fix("storage", "services/storage");
    let pending = s.prepare("storage");
    assert_eq!(pending["sha"], storage);
    assert_eq!(pending["base_sha"], vault);
    assert!(pending["lease"].is_null());
    assert_eq!(s.prepare("queue"), independent);
}

fn update(s: &Run, name: &str, parent: &str, pr: u64, sha: &str, old: &str) {
    let base = s.refs(parent);
    let handoff: Value =
        serde_json::from_str(&s.run(&["transport", name, &base, sha, old])).unwrap();
    assert_eq!(handoff["lease"], old);
    let lease = handoff["lease_arg"].as_str().unwrap();
    let refspec = handoff["refspec"].as_str().unwrap();
    assert_eq!(lease, format!("--force-with-lease=refs/heads/{name}:{old}"));
    assert_eq!(refspec, format!("{sha}:refs/heads/{name}"));
    s.blocked(&["confirm", name]);
    s.blocked(&["transport", name, &base, sha, old]);
    git(&s.tree(name), &["push", lease, "origin", refspec]);
    s.pull(pr, name, parent);
    s.run(&["confirm", name]);
    assert_eq!(s.prepare(name)["lease"], sha);
}

#[test]
fn original_lease_protects_remote_after_transport_preflight() {
    let s = Run::new("lease");
    let base = s.refs("trunk");
    let old = s.layer("core", "trunk", "shared/core", Some(1));
    let next = s.change("core", "shared/core", true);
    s.check("core");
    let plan = s.prepare("core");
    assert_eq!(plan["lease"], old);
    let tree = s.tree("core");
    fs::write(tree.join("local-note"), "keep").unwrap();
    s.blocked(&["transport", "core", &base, &next, &old]);
    assert_eq!(fs::read_to_string(tree.join("local-note")).unwrap(), "keep");
    fs::remove_file(tree.join("local-note")).unwrap();
    let intent: Value =
        serde_json::from_str(&s.run(&["transport", "core", &base, &next, &old])).unwrap();
    git(&s.0, &["clone", "--branch", "core", "remote.git", "peer"]);
    let peer = s.0.join("peer");
    let advanced = commit(&peer, &["shared/core/external"], "concurrent edit");
    git(&peer, &["push", "origin", "core"]);
    let push = hermetic("git")
        .current_dir(tree)
        .args([
            "push",
            intent["lease_arg"].as_str().unwrap(),
            "origin",
            intent["refspec"].as_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!push.status.success());
    assert_eq!(s.refs("core"), advanced);
    s.pull(1, "core", "trunk");
    s.blocked(&["confirm", "core"]);
    s.blocked(&["transport", "core", &base, &next, &advanced]);
    // Diagnosis cannot refresh the lease on the old prepared rewrite.
    s.blocked(&["adopt-published", "core", &old, &advanced]);
    let tree = s.tree("core");
    git(&tree, &["branch", "saved-correction", &next]);
    git(&tree, &["fetch", "origin", "core"]);
    git(&tree, &["rebase", "--onto", &advanced, &next]);
    s.run(&["adopt-published", "core", &old, &advanced]);
    git(&tree, &["cherry-pick", "saved-correction"]);
    let repaired = git(&tree, &["rev-parse", "HEAD"]);
    assert_ne!(repaired, next);
    s.blocked(&["prepare", "core"]);
    s.check("core");
    let replacement = s.prepare("core");
    assert_eq!(replacement["lease"], advanced);
    assert_eq!(replacement["sha"], repaired);
}

fn commit(tree: &Path, files: &[&str], body: &str) -> String {
    for file in files {
        let name = tree.join(file);
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        fs::write(name, body).unwrap();
    }
    git(tree, &["add", "."]);
    git(
        tree,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            body,
        ],
    );
    git(tree, &["rev-parse", "HEAD"])
}

fn page(api: &Path, name: &str, data: &Value) {
    fs::write(api.join(name), data.to_string()).unwrap();
}

#[test]
fn mid_work_review_invalidates_only_descendants_until_reconciled() {
    let run = Run::new("delivery");
    let repo = run.0.join("checkout");
    let state = run.0.join("state");
    let api = run.0.join("api");
    let cmd = |args: &[&str]| run.cmd(args);
    let blocked = |args: &[&str], reason: &str| {
        let output = cmd(args);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
    };

    ok(cmd(&["layer", "core", "trunk", "shared/core"]));
    let core_head = foundation(&state, &api, &cmd);
    ok(cmd(&["layer", "vault", "core", "services/vault"]));
    ok(cmd(&["layer", "queue", "trunk", "services/queue"]));
    let vault = state.join("vault");
    let head = std::thread::scope(|workers| {
        let queue = workers.spawn(|| service(&state.join("queue"), "queue"));
        let vault_head = service(&vault, "vault");
        queue.join().expect("queue author completes");
        vault_head
    });
    for name in ["core", "vault", "queue"] {
        ok(cmd(&["check", name, "git", "diff", "--exit-code"]));
    }
    let intent: Value = serde_json::from_str(&ok(cmd(&["prepare", "vault"]))).unwrap();
    assert_eq!(intent["base"], "core");
    assert_eq!(intent["sha"], head);
    first_review(&api, &vault, &cmd, &blocked, &core_head, &head);
    let d = reconcile_edit(&api, &vault, &cmd, &blocked, &core_head, &head);
    publish(&run, &api, &cmd, &blocked, &core_head, &head, &d);
    ok(cmd(&["layer", "storage", "vault", "services/storage"]));
    for kind in ["reviews", "conversation"] {
        let rows: Vec<_> = (1..=5)
            .map(|id| json!({"id":id,"body":"context"}))
            .collect();
        page(&api, &format!("1-{kind}-1.json"), &json!(rows));
        page(
            &api,
            &format!("1-{kind}-2.json"),
            &json!([{"id":6,"body":"new scope"}]),
        );
    }
    ok(cmd(&["poll", "core"]));
    let record: Value =
        serde_json::from_slice(&fs::read(state.join("delivery.json")).unwrap()).unwrap();
    for layer in ["core", "vault", "storage"] {
        for id in ["1:reviews:6", "1:conversation:6"] {
            assert_eq!(record["layers"][layer]["feedback"][id]["revision"], 1);
        }
    }
    ok(cmd(&["prepare", "queue"]));
    assert!(git(&repo, &["status", "--porcelain"]).is_empty());
}

fn foundation(state: &Path, api: &Path, cmd: &impl Fn(&[&str]) -> Output) -> String {
    let core = state.join("core");
    let core_head = commit(
        &core,
        &[
            "shared/core/lib.rs",
            "shared/core/tests/case.rs",
            "shared/core/README.md",
        ],
        "foundation",
    );
    git(&core, &["push", "origin", "core"]);
    page(
        api,
        "1-pull.json",
        &json!({"state":"open","head":{"ref":"core","sha":core_head,"repo":{"full_name":"Azure/double"}},"base":{"ref":"trunk","repo":{"full_name":"Azure/double"}}}),
    );
    for kind in ["conversation", "reviews", "inline"] {
        page(api, &format!("1-{kind}-1.json"), &json!([]));
    }
    ok(cmd(&["attach", "core", "1"]));
    core_head
}

fn service(tree: &Path, name: &str) -> String {
    let files = ["lib.rs", "README.md", "tests/case.rs"].map(|p| format!("services/{name}/{p}"));
    commit(
        tree,
        &files.each_ref().map(String::as_str),
        &format!("{name} service"),
    )
}

fn first_review(
    api: &Path,
    vault: &Path,
    cmd: &impl Fn(&[&str]) -> Output,
    blocked: &impl Fn(&[&str], &str),
    core_head: &str,
    head: &str,
) {
    // The edit arrives on the second page after an earlier publication check.
    let comments: Vec<_> = (1..=5)
        .map(|i| json!({"id":i,"body":"context","updated_at":"1"}))
        .collect();
    page(api, "1-inline-1.json", &json!(comments));
    page(
        api,
        "1-inline-2.json",
        &json!([{"id":6,"body":"$(touch unsafe)","updated_at":"1"}]),
    );
    let feedback: Value = serde_json::from_str(&ok(cmd(&["poll", "vault"]))).unwrap();
    assert_eq!(feedback["1:inline:6"]["item"]["body"], "$(touch unsafe)");
    blocked(&["prepare", "vault"], "unresolved");
    ok(cmd(&["prepare", "queue"]));
    fs::write(vault.join("personal"), "keep").unwrap();
    blocked(&["prepare", "vault"], "worktree");
    assert_eq!(fs::read_to_string(vault.join("personal")).unwrap(), "keep");
    fs::remove_file(vault.join("personal")).unwrap();
    for (name, sha) in [("core", core_head), ("vault", head)] {
        for id in 1..=6 {
            ok(cmd(&[
                "decide",
                name,
                &format!("1:inline:{id}"),
                "1",
                sha,
                "no-change",
                "Already covered by scenario",
            ]));
        }
    }
    ok(cmd(&["prepare", "vault"]));
}

fn reconcile_edit(
    api: &Path,
    vault: &Path,
    cmd: &impl Fn(&[&str]) -> Output,
    blocked: &impl Fn(&[&str], &str),
    core_head: &str,
    head: &str,
) -> String {
    page(
        api,
        "1-inline-2.json",
        &json!([{"id":6,"body":"New behavior","updated_at":"2"}]),
    );
    blocked(&["prepare", "vault"], "unresolved");
    blocked(
        &[
            "decide",
            "vault",
            "1:inline:6",
            "1",
            head,
            "no-change",
            "Old assessment",
        ],
        "revision",
    );
    ok(cmd(&[
        "decide",
        "core",
        "1:inline:6",
        "2",
        core_head,
        "no-change",
        "Specific to vault",
    ]));
    let code = "services/vault/lib.rs";
    let docs = "services/vault/README.md";
    let test = "services/vault/tests/case.rs";
    let a = commit(vault, &[code, docs], "fix and document");
    blocked(
        &[
            "decide",
            "vault",
            "1:inline:6",
            "2",
            &a,
            "applied",
            "updated",
        ],
        "tests",
    );
    let b = commit(vault, &[test], "new test");
    // Restore the old docs without rewriting history: only tests and code now differ.
    git(vault, &["restore", "--source", head, "--", docs]);
    let c = commit(vault, &[], "restore old docs");
    assert_ne!(b, c);
    blocked(
        &[
            "decide",
            "vault",
            "1:inline:6",
            "2",
            &c,
            "applied",
            "updated",
        ],
        "docs",
    );
    let d = commit(vault, &[docs], "document new behavior");
    for id in 1..6 {
        ok(cmd(&[
            "decide",
            "vault",
            &format!("1:inline:{id}"),
            "1",
            &d,
            "no-change",
            "Still covered",
        ]));
    }
    ok(cmd(&[
        "decide",
        "vault",
        "1:inline:6",
        "2",
        &d,
        "applied",
        "Changed behavior and regression case",
    ]));
    blocked(&["prepare", "vault"], "check");
    ok(cmd(&["check", "vault", "git", "diff", "--exit-code"]));
    assert!(ok(cmd(&["prepare", "vault"])).contains(&d));
    d
}

fn publish(
    run: &Run,
    api: &Path,
    cmd: &impl Fn(&[&str]) -> Output,
    blocked: &impl Fn(&[&str], &str),
    core_head: &str,
    head: &str,
    d: &str,
) {
    git(&run.0.join("state/vault"), &["push", "origin", "vault"]);
    for (branch, sha) in [("vault", d), ("core", core_head)] {
        assert_eq!(
            git(&run.0, &["--git-dir", "remote.git", "rev-parse", branch]),
            *sha
        );
        page(
            api,
            &format!("ref-{branch}.json"),
            &json!({"object":{"sha":sha}}),
        );
    }
    page(api, "open-vault.json", &json!([]));
    let response = json!({"number":2,"state":"open","head":{"ref":"vault","sha":d,"repo":{"full_name":"Azure/double"}},"base":{"ref":"core","repo":{"full_name":"Azure/double"}}});
    page(api, "created-vault.json", &response);
    page(api, "2-pull.json", &response);
    for kind in ["conversation", "reviews", "inline"] {
        page(api, &format!("2-{kind}-1.json"), &json!([]));
    }
    blocked(&["open", "vault", core_head, head], "snapshot");
    ok(cmd(&["open", "vault", core_head, d]));
    let request: Value =
        serde_json::from_slice(&fs::read(api.join("request-vault.json")).unwrap()).unwrap();
    assert_eq!(request["base"], "core");
    assert_eq!(request["head"], "vault");
    assert_eq!(request["draft"], true);
}
