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
    let root = env::current_dir()
        .unwrap()
        .join(format!("delivery-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let run = Run(root);
    let repo = run.0.join("checkout");
    let state = run.0.join("state");
    let api = run.0.join("api");
    git(&run.0, &["init", "--bare", "remote.git"]);
    git(&run.0, &["clone", "remote.git", "checkout"]);
    git(&repo, &["switch", "-c", "trunk"]);
    commit(&repo, &["README.md"], "base");
    git(&repo, &["push", "origin", "trunk"]);
    for dir in [&api, &state] {
        fs::create_dir(dir).unwrap();
    }
    let cmd = |args: &[&str]| {
        hermetic(env!("CARGO_BIN_EXE_delivery"))
            .current_dir(&repo)
            .arg(&state)
            .args(args)
            .output()
            .unwrap()
    };
    let blocked = |args: &[&str], reason: &str| {
        let output = cmd(args);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
    };
    ok(cmd(&["init", "trunk", "fixture", api.to_str().unwrap()]));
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
