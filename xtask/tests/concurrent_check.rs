//! The parts of the concurrent engine-host check that need no engine: reading each side's log,
//! manifest, and inspections, the host digest, and the engine stand-in.
#![cfg(unix)]

#[path = "support/concurrent.rs"]
mod concurrent;

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

struct Scratch(PathBuf);

impl Scratch {
    /// Creates a new directory, so the test removes only what it created.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its process's environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        for index in 0.. {
            let dir = std::env::temp_dir().join(format!(
                "xtask-concurrent-{}-{name}-{index}",
                std::process::id()
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create {}: {error}", dir.display()),
            }
        }
        unreachable!("an unused directory name")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_run_id_comes_from_the_first_run_id_line() {
    let log = "Building\nRun ID: double-1\nRun ID: double-2\n";
    assert_eq!(concurrent::run_id(log), Some("double-1"));
    assert_eq!(concurrent::run_id("no run here\n"), None);
}

#[test]
fn both_inspections_must_carry_the_run_label() {
    let log = "\
Run ID: double-1
Run inspection: 1a2b /double-1-provision 2026-12-18 double-1 slirp4netns
Run inspections are printed below
Run inspection: 3c4d /double-1-accept 2026-12-18 double-1 none
";
    let lines = concurrent::inspections(log, "double-1").expect("two labeled inspections");
    assert_eq!(lines.len(), 2);
    assert!(lines[1].contains("double-1-accept"), "{lines:?}");

    let other = log.replace("2026-12-18 double-1 none", "2026-12-18 double-2 none");
    let error = concurrent::inspections(&other, "double-1").expect_err("a foreign label");
    assert!(error.contains("double-2"), "{error}");

    let one = log.lines().take(3).collect::<Vec<_>>().join("\n");
    let error = concurrent::inspections(&one, "double-1").expect_err("one inspection");
    assert!(error.contains("expected 2 inspections, found 1"), "{error}");

    let three = format!("{log}Run inspection: 5e6f /x 2026-12-18 double-1 none\n");
    let error = concurrent::inspections(&three, "double-1").expect_err("three inspections");
    assert!(error.contains("found 3"), "{error}");
}

#[test]
fn the_step_lines_keep_the_count_each_step_name_and_the_summary() {
    let log = "\
Run ID: double-1
Runs 2 of 11 steps.
==> fmt: cargo fmt --all -- --check
ok fmt
  ==> build: cargo build
==> Doc: cargo doc
==> doc: cargo doc --workspace --no-deps
Runs many of 11 steps.
all 2 steps passed!
all 2 steps passed
";
    assert_eq!(concurrent::steps(log), concurrent::STEPS);
    let failing = log.replace("all 2 steps passed\n", "1 of 2 steps failed: doc\n");
    assert_eq!(
        concurrent::steps(&failing),
        ["Runs 2 of 11 steps.", "==> fmt", "==> doc"]
    );
    let extra = log.replace("ok fmt", "==> lint-map: cargo xtask lint-map");
    assert_eq!(concurrent::steps(&extra)[2], "==> lint-map");
}

#[test]
fn a_manifest_records_its_names_ports_and_containers() {
    let manifest = json!({
        "run": "double-1",
        "runtime": "podman",
        "resources": [
            { "kind": "container", "name": "double-1-accept", "port": null },
            { "kind": "container", "name": "double-1-listener", "port": { "container": 80, "host": 40123 } },
            { "kind": "network", "name": "double-1-net" },
            { "kind": "image", "name": "double-1-prepared" },
        ],
    });
    let recorded = concurrent::recorded(&manifest, "double-1", "podman").expect("its manifest");
    let set = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
    assert_eq!(
        recorded,
        concurrent::Recorded {
            names: set(&[
                "double-1-accept",
                "double-1-listener",
                "double-1-net",
                "double-1-prepared"
            ]),
            ports: set(&["40123"]),
            containers: set(&["double-1-accept", "double-1-listener"]),
        }
    );
    concurrent::recorded(&manifest, "double-2", "podman").unwrap_err();
    concurrent::recorded(&manifest, "double-1", "docker").unwrap_err();
}

/// Side `side`'s acceptance container as `podman container inspect` shows it, running with no
/// network and no mounts.
fn accepted(side: &str) -> Value {
    json!({
        "Id": format!("{side}-id"),
        "Name": format!("double-run-{side}-accept"),
        "State": { "Running": true, "StartedAt": format!("{side}-start") },
        "Config": { "Labels": { "org.azure.double.run": format!("run-{side}") } },
        "HostConfig": { "NetworkMode": "none" },
        "Mounts": [],
    })
}

/// What the test expects of sides `a` and `b`, from their ready records, logs, and manifests.
fn expected() -> [concurrent::Expected; 2] {
    ["a", "b"].map(|side| concurrent::Expected {
        name: format!("double-run-{side}-accept"),
        owner: format!("run-{side}"),
        containers: [
            format!("double-run-{side}-accept"),
            format!("double-run-{side}-provision"),
        ]
        .into_iter()
        .collect(),
    })
}

/// `container` with the value at `pointer` replaced, or removed when `value` is `None`.
fn with(mut container: Value, pointer: &str, value: Option<Value>) -> Value {
    let (parent, key) = pointer.rsplit_once('/').expect("a pointer with a key");
    let parent = container
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .expect("an object at the pointer's parent");
    match value {
        Some(value) => parent.insert(key.to_owned(), value),
        None => parent.remove(key),
    };
    container
}

#[test]
fn an_overlap_is_each_sides_own_isolated_container_running_at_once() {
    let sides = expected();
    let (a, b) = (accepted("a"), accepted("b"));
    let overlap = concurrent::overlap(&json!([a, b]), &sides).expect("both run at once");
    assert_eq!(overlap[1]["name"], "double-run-b-accept");
    assert_eq!(overlap[0]["owner"], "run-a");
    assert_eq!(overlap[1]["mounts"], 0);
    let unmounted = with(b.clone(), "/Mounts", Some(Value::Null));
    assert!(concurrent::overlap(&json!([a, unmounted]), &sides).is_some());

    let fails = [
        (
            "stopped",
            with(b.clone(), "/State/Running", Some(json!(false))),
        ),
        (
            "networked",
            with(b.clone(), "/HostConfig/NetworkMode", Some(json!("bridge"))),
        ),
        (
            "mounted",
            with(
                b.clone(),
                "/Mounts",
                Some(json!([{ "Destination": "/build" }])),
            ),
        ),
        (
            "mounts not a list",
            with(b.clone(), "/Mounts", Some(json!({ "build": "/build" }))),
        ),
        ("mounts missing", with(b.clone(), "/Mounts", None)),
        ("no ID", with(b.clone(), "/Id", None)),
        ("same ID", with(b.clone(), "/Id", Some(json!("a-id")))),
        (
            "same owner",
            with(
                b.clone(),
                "/Config/Labels/org.azure.double.run",
                Some(json!("run-a")),
            ),
        ),
        (
            "other name",
            with(b.clone(), "/Name", Some(json!("double-run-b-provision"))),
        ),
    ];
    for (case, b) in fails {
        assert_eq!(concurrent::overlap(&json!([a, b]), &sides), None, "{case}");
    }
    assert_eq!(
        concurrent::overlap(&json!([b, a]), &sides),
        None,
        "swapped sides"
    );
    assert_eq!(
        concurrent::overlap(&json!([a, a]), &sides),
        None,
        "one side twice"
    );
    assert_eq!(
        concurrent::overlap(&json!([a]), &sides),
        None,
        "one container"
    );

    let mut shared = expected();
    shared[1].owner = "run-a".to_owned();
    let same = with(
        b.clone(),
        "/Config/Labels/org.azure.double.run",
        Some(json!("run-a")),
    );
    assert_eq!(
        concurrent::overlap(&json!([a, same]), &shared),
        None,
        "one run on both sides"
    );
    let mut unrecorded = expected();
    unrecorded[1].containers.remove("double-run-b-accept");
    assert_eq!(
        concurrent::overlap(&json!([a, b]), &unrecorded),
        None,
        "not in the manifest"
    );
}

#[test]
fn an_overlap_holds_when_a_second_inspection_shows_the_same_runs() {
    let sides = expected();
    let started = |side: &str, at: &str| with(accepted(side), "/State/StartedAt", Some(json!(at)));
    let observe = |a: Value, b: Value| concurrent::overlap(&json!([a, b]), &sides);
    let first = observe(started("a", "t1"), started("b", "t2")).unwrap();
    let again = observe(started("a", "t1"), started("b", "t2")).unwrap();
    assert!(concurrent::same_runs(&first, &again));

    let restarted = observe(started("a", "t3"), started("b", "t2")).unwrap();
    assert!(
        !concurrent::same_runs(&first, &restarted),
        "a restarted container"
    );
    let replaced = with(started("a", "t1"), "/Id", Some(json!("a2-id")));
    let replaced = observe(replaced, started("b", "t2")).unwrap();
    assert!(
        !concurrent::same_runs(&first, &replaced),
        "another container"
    );
    // Back to back: A stopped before the second inspection, so it shows no overlap at all.
    let stopped = with(started("a", "t1"), "/State/Running", Some(json!(false)));
    assert_eq!(observe(stopped, started("b", "t2")), None);
    assert!(
        !concurrent::same_runs(&Value::Null, &first),
        "no first overlap"
    );
    assert_eq!(
        observe(
            with(started("a", "t1"), "/State/StartedAt", Some(json!(""))),
            started("b", "t2")
        ),
        None,
        "no start time"
    );
}

#[test]
fn a_worktree_lists_each_run_with_a_manifest() {
    let scratch = Scratch::new("runs");
    assert_eq!(concurrent::runs(&scratch.0).unwrap(), Vec::<String>::new());
    let hermetic = scratch.0.join("target/hermetic");
    fs::create_dir_all(hermetic.join("run-b/manifest")).unwrap();
    fs::create_dir_all(hermetic.join("run-a/manifest")).unwrap();
    fs::create_dir_all(hermetic.join("half-made")).unwrap();
    fs::write(hermetic.join("notes"), "").unwrap();
    assert_eq!(concurrent::runs(&scratch.0).unwrap(), ["run-a", "run-b"]);
    fs::write(hermetic.join("run-c"), "").unwrap();
    assert_eq!(
        concurrent::runs(&scratch.0).unwrap(),
        ["run-a", "run-b"],
        "a file isn't a run"
    );

    // A run that can't be read is an error, not a missing run. A link to itself fails for every
    // account, root included.
    symlink("run-d", hermetic.join("run-d")).unwrap();
    concurrent::runs(&scratch.0).unwrap_err();
    fs::remove_file(hermetic.join("run-d")).unwrap();

    fs::remove_dir_all(scratch.0.join("target")).unwrap();
    fs::write(scratch.0.join("target"), "").unwrap();
    concurrent::runs(&scratch.0).unwrap_err();
}

#[test]
fn cleanup_finds_a_failed_sides_run_with_or_without_its_log() {
    use concurrent::Cleanup;

    let one = || Ok(vec!["run-a".to_owned()]);
    let log = "Building\nRun ID: run-a\n";
    assert_eq!(
        concurrent::cleanup(false, Some(log), one()),
        Cleanup::Remove,
        "a passing test"
    );
    assert_eq!(
        concurrent::cleanup(true, Some(log), one()),
        Cleanup::Run("run-a".to_owned()),
        "the log names the run"
    );
    assert_eq!(
        concurrent::cleanup(true, None, one()),
        Cleanup::Run("run-a".to_owned()),
        "a missing log"
    );
    assert_eq!(
        concurrent::cleanup(true, Some("Building\n"), one()),
        Cleanup::Run("run-a".to_owned()),
        "a log without the run ID"
    );
    assert_eq!(
        concurrent::cleanup(true, None, Ok(Vec::new())),
        Cleanup::Remove,
        "a side that never started a run"
    );
    let several = concurrent::cleanup(true, None, Ok(vec!["run-a".into(), "run-c".into()]));
    assert!(
        matches!(&several, Cleanup::Keep(reason) if reason.contains("run-a, run-c")),
        "{several:?}"
    );
    let unreadable = concurrent::cleanup(true, None, Err(std::io::Error::other("denied")));
    assert!(
        matches!(&unreadable, Cleanup::Keep(reason) if reason.contains("denied")),
        "{unreadable:?}"
    );
    let kept = [
        (
            "unreadable runs",
            concurrent::cleanup(true, Some(log), Err(std::io::Error::other("denied"))),
        ),
        (
            "several runs",
            concurrent::cleanup(true, Some(log), Ok(vec!["run-a".into(), "run-c".into()])),
        ),
        (
            "another run",
            concurrent::cleanup(true, Some(log), Ok(vec!["run-c".into()])),
        ),
        (
            "no manifest",
            concurrent::cleanup(true, Some(log), Ok(Vec::new())),
        ),
    ];
    for (case, plan) in kept {
        assert!(
            matches!(plan, Cleanup::Keep(_)),
            "{case} with a logged run ID: {plan:?}"
        );
    }
}

#[test]
fn the_side_limit_kills_a_side_that_ignores_term() {
    use std::os::unix::process::ExitStatusExt as _;

    let child = concurrent::limited("1s", "1s", "sh")
        .args(["-c", "trap '' TERM; sleep 30"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let out = finished(Running(Some(child)));
    // `timeout` kills its whole process group, itself included, or reports the kill as 137.
    let killed = out.status.signal() == Some(9) || out.status.code() == Some(137);
    assert!(killed, "the side ends by KILL: {}", out.status);
}

#[test]
fn a_sentinel_has_an_id_a_creation_time_and_the_observer_label() {
    let container = json!([{
        "Id": "c1",
        "Created": "2026-12-18T00:00:00Z",
        "Config": { "Labels": { "org.azure.double.run": "double-1" } },
    }]);
    assert_eq!(
        concurrent::sentinel("container", &container, "double-1"),
        Some(json!({
            "kind": "container",
            "id": "c1",
            "created": "2026-12-18T00:00:00Z",
            "owner": "double-1",
        }))
    );
    let network = json!([{
        "id": "n1",
        "created": "2026-12-18T00:00:00Z",
        "labels": { "org.azure.double.run": "double-1" },
    }]);
    assert_eq!(
        concurrent::sentinel("network", &network, "double-1").unwrap()["id"],
        "n1"
    );
    let volume = json!([{
        "Name": "v1",
        "CreatedAt": "2026-12-18T00:00:00Z",
        "Labels": { "org.azure.double.run": "double-1" },
    }]);
    assert_eq!(
        concurrent::sentinel("volume", &volume, "double-1").unwrap()["created"],
        "2026-12-18T00:00:00Z"
    );
    assert_eq!(concurrent::sentinel("volume", &volume, "double-2"), None);
    let unnamed =
        json!([{ "Name": "", "CreatedAt": "x", "Labels": { "org.azure.double.run": "double-1" } }]);
    assert_eq!(concurrent::sentinel("volume", &unnamed, "double-1"), None);
    assert_eq!(concurrent::sentinel("volume", &json!([]), "double-1"), None);
}

fn tree(root: &Path) {
    fs::create_dir_all(root.join("certs/nested")).expect("create the tree");
    fs::write(root.join("certs/one.pem"), "one").expect("write a file");
    fs::set_permissions(
        root.join("certs/one.pem"),
        fs::Permissions::from_mode(0o644),
    )
    .expect("set the file's mode");
    fs::write(root.join("certs/nested/two.pem"), "two").expect("write a nested file");
    symlink("one.pem", root.join("certs/link.pem")).expect("link a file");
}

#[test]
fn the_host_digest_changes_with_any_path_contents_mode_or_link() {
    let scratch = Scratch::new("digest");
    let (left, right) = (scratch.0.join("left"), scratch.0.join("right"));
    tree(&left);
    tree(&right);
    assert_eq!(concurrent::digest(&left.join("missing")).unwrap(), "absent");
    let base = concurrent::digest(&left.join("certs")).unwrap();
    assert_eq!(base.len(), 64);
    assert_eq!(concurrent::digest(&right.join("certs")).unwrap(), base);
    assert_ne!(
        concurrent::digest(&left.join("certs/one.pem")).unwrap(),
        base
    );

    let certs = right.join("certs");
    let mut seen = vec![base];
    let mut changed = |change: &str| {
        let digest = concurrent::digest(&certs).unwrap();
        assert!(
            !seen.contains(&digest),
            "the digest misses the {change} change"
        );
        seen.push(digest);
    };
    fs::write(certs.join("nested/two.pem"), "tw0").unwrap();
    changed("contents");
    fs::set_permissions(certs.join("one.pem"), fs::Permissions::from_mode(0o600)).unwrap();
    changed("mode");
    fs::remove_file(certs.join("link.pem")).unwrap();
    symlink("nested/two.pem", certs.join("link.pem")).unwrap();
    changed("link");
    fs::write(certs.join("nested/three.pem"), "").unwrap();
    changed("new file");
    fs::rename(certs.join("one.pem"), certs.join("uno.pem")).unwrap();
    changed("rename");
}

/// A started stand-in. Dropping it stops the stand-in if it still runs, so a failed assertion
/// leaves no process behind.
struct Running(Option<Child>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The child's output once it exits. It fails the test, rather than hanging it, when the child
/// still runs after 30 seconds.
fn finished(mut running: Running) -> Output {
    let mut child = running.0.take().expect("a running child");
    for _ in 0..600 {
        if child.try_wait().expect("check the child").is_some() {
            return child.wait_with_output().expect("read the child's output");
        }
        thread::sleep(Duration::from_millis(50));
    }
    child.kill().expect("stop the child");
    child.wait().expect("reap the child");
    panic!("the child still runs after 30 seconds");
}

#[test]
fn the_engine_stand_in_records_inspections_and_holds_the_acceptance_run() {
    let scratch = Scratch::new("engine");
    let engine = concurrent::compile_engine(&scratch.0).expect("compile the engine stand-in");
    let run = |args: &[&str]| {
        let mut command = Command::new(&engine);
        command
            .args(args)
            .env("DOUBLE_TEST_OBSERVER", &scratch.0)
            .env("DOUBLE_TEST_SIDE", "a")
            .env("DOUBLE_TEST_REAL_PODMAN", "echo");
        command
    };
    let echoed = |out: Output| {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };

    let out = run(&[
        "container",
        "inspect",
        "--format",
        "{{.Id}}",
        "double-1-accept",
    ])
    .output()
    .unwrap();
    assert_eq!(
        echoed(out),
        "container inspect --format {{.Id}} double-1-accept\n"
    );
    run(&["container", "inspect", "double-1-provision"])
        .output()
        .unwrap();
    run(&["image", "inspect", "double-1-prepared"])
        .output()
        .unwrap();
    assert_eq!(
        fs::read_to_string(scratch.0.join("a.inspected")).unwrap(),
        "double-1-accept\ndouble-1-provision\n"
    );

    // A run with a network or another working directory isn't the acceptance run.
    let out = run(&[
        "run",
        "--network",
        "none",
        "--workdir",
        "/src",
        "--name",
        "double-1-provision",
        "image",
    ])
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    let out = finished(Running(Some(out)));
    assert_eq!(
        echoed(out),
        "run --network none --workdir /src --name double-1-provision image\n"
    );
    assert!(!scratch.0.join("a.ready").exists());

    let accept = [
        "run",
        "--detach",
        "--network",
        "none",
        "--workdir",
        "/build",
        "--name",
        "double-1-accept",
        "image",
    ];
    let mut held = Running(Some(run(&accept).stdout(Stdio::piped()).spawn().unwrap()));
    let ready = scratch.0.join("a.ready");
    for _ in 0..600 {
        if ready.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fs::read_to_string(&ready).unwrap(), "double-1-accept\n");
    thread::sleep(Duration::from_millis(500));
    assert!(
        held.0.as_mut().unwrap().try_wait().unwrap().is_none(),
        "the acceptance run waits for the release"
    );
    fs::write(scratch.0.join("release"), "").unwrap();
    let out = finished(held);
    assert_eq!(echoed(out), format!("{}\n", accept.join(" ")));
}

/// Linux keeps file names as bytes, so two names that aren't UTF-8 can differ only in bytes
/// that `Path::display` would replace.
#[cfg(target_os = "linux")]
#[test]
fn the_host_digest_tells_apart_names_that_are_not_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let scratch = Scratch::new("bytes");
    let (left, right) = (scratch.0.join("left"), scratch.0.join("right"));
    fs::create_dir(&left).unwrap();
    fs::create_dir(&right).unwrap();
    fs::write(left.join(OsStr::from_bytes(b"ca\xfe")), "").unwrap();
    fs::write(right.join(OsStr::from_bytes(b"ca\xff")), "").unwrap();
    assert_ne!(
        concurrent::digest(&left).unwrap(),
        concurrent::digest(&right).unwrap()
    );
}

#[test]
fn the_host_digest_keeps_a_link_target_apart_from_the_next_name() {
    let scratch = Scratch::new("framing");
    let (left, right) = (scratch.0.join("left"), scratch.0.join("right"));
    for (root, target, name) in [(&left, "ab", "c"), (&right, "a", "bc")] {
        fs::create_dir(root).unwrap();
        symlink(target, root.join("a-link")).unwrap();
        fs::write(root.join(name), "").unwrap();
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert_ne!(
        concurrent::digest(&left).unwrap(),
        concurrent::digest(&right).unwrap()
    );
}

#[test]
fn the_host_digest_tells_a_pipe_from_a_socket_without_opening_either() {
    let scratch = Scratch::new("special");
    let (left, right) = (scratch.0.join("left"), scratch.0.join("right"));
    fs::create_dir(&left).unwrap();
    fs::create_dir(&right).unwrap();
    let made = Command::new("mkfifo")
        .arg(left.join("entry"))
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo: {made}");
    let _socket = std::os::unix::net::UnixListener::bind(right.join("entry")).unwrap();
    for dir in [&left, &right] {
        fs::set_permissions(dir.join("entry"), fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_ne!(
        concurrent::digest(&left).unwrap(),
        concurrent::digest(&right).unwrap()
    );
}

#[test]
fn the_host_digest_tells_a_hard_link_from_a_copy() {
    let scratch = Scratch::new("hard");
    let (left, right) = (scratch.0.join("left"), scratch.0.join("right"));
    for dir in [&left, &right] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("a.pem"), "same").unwrap();
        fs::set_permissions(dir.join("a.pem"), fs::Permissions::from_mode(0o644)).unwrap();
    }
    fs::hard_link(left.join("a.pem"), left.join("b.pem")).unwrap();
    fs::copy(right.join("a.pem"), right.join("b.pem")).unwrap();
    fs::set_permissions(right.join("b.pem"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_ne!(
        concurrent::digest(&left).unwrap(),
        concurrent::digest(&right).unwrap()
    );
}

/// The heartbeat count in `file`, which a test process rewrites every 100 milliseconds.
fn beats(file: &Path) -> String {
    fs::read_to_string(file).unwrap_or_default()
}

/// Whether the heartbeat in `file` changes within a second.
fn beating(file: &Path) -> bool {
    let before = beats(file);
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(50));
        if beats(file) != before {
            return true;
        }
    }
    false
}

#[test]
fn a_group_member_counts_until_it_is_a_zombie() {
    let line = |state: &str, pgrp: u32| format!("41 (a (b) c) {state} 1 {pgrp} 41 0 -1");
    assert!(concurrent::live_in_group(&line("S", 7), 7));
    assert!(concurrent::live_in_group(&line("R", 7), 7));
    assert!(!concurrent::live_in_group(&line("Z", 7), 7));
    assert!(!concurrent::live_in_group(&line("X", 7), 7));
    assert!(!concurrent::live_in_group(&line("S", 8), 7));
    assert!(!concurrent::live_in_group("41 S 1 7", 7));
}

#[test]
fn stopping_the_group_kills_a_descendant_that_ignored_term() {
    let scratch = Scratch::new("group");
    let beat = scratch.0.join("beat");
    // The leader exits on `TERM`. Its descendant ignores `TERM`, outlives `timeout`, and counts
    // in `beat` for as long as it runs, which is 30 seconds at most, also when the test fails.
    // The path is an argument, not shell source, so any temporary directory works.
    let script = r#"sh -c 'trap "" TERM; i=0; while [ $i -lt 300 ]; do i=$((i+1)); echo $i > "$1"; sleep 0.1; done' heartbeat "$1" & wait"#;
    let mut child = concurrent::limited("1s", "30s", "sh")
        .args(["-c", script, "group"])
        .arg(&beat)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    // Waits for the leader without reaping it, so the group's ID stays reserved.
    for _ in 0..600 {
        if concurrent::exited(&child).unwrap() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        concurrent::exited(&child).unwrap(),
        "the leader ended on TERM"
    );
    assert!(beating(&beat), "the descendant outlived timeout");
    assert_eq!(
        concurrent::stop(&mut child),
        Ok(false),
        "timeout reports the TERM"
    );
    // `stop` returns only once the group is empty, so nothing beats from then on.
    assert!(!beating(&beat), "the descendant is gone");
}

#[test]
fn checking_a_leader_leaves_its_exit_for_the_reaper() {
    let mut child = Command::new("sh").args(["-c", "exit 3"]).spawn().unwrap();
    for _ in 0..600 {
        if concurrent::exited(&child).unwrap() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(concurrent::exited(&child).unwrap(), "the child exited");
    // A reaped child's status would be gone.
    let status = child
        .try_wait()
        .unwrap()
        .expect("the child is still unreaped");
    assert_eq!(status.code(), Some(3));
    let running = Running(Some(Command::new("sleep").arg("30").spawn().unwrap()));
    assert!(!concurrent::exited(running.0.as_ref().unwrap()).unwrap());
}

#[test]
fn stopping_a_group_that_is_gone_finds_nothing_to_kill() {
    // An exited `timeout` that isn't reaped yet keeps its group's ID, so the test signals only
    // the group it started.
    let mut child = concurrent::limited("30s", "1s", "true").spawn().unwrap();
    for _ in 0..600 {
        if concurrent::exited(&child).unwrap() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(concurrent::exited(&child).unwrap(), "timeout exited");
    assert_eq!(concurrent::stop_group(child.id()), Ok(false));
    child.wait().unwrap();
}

/// A Git checkout with one commit, and a worktree of it at `side`, as the observer makes one.
fn checkout(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let root = scratch.0.join("root");
    let side = scratch.0.join("evidence/a");
    fs::create_dir_all(&root).expect("set up the checkout");
    fs::create_dir_all(side.parent().expect("set up the checkout")).expect("set up the checkout");
    // The test's own Git settings, not the host's.
    let git = |args: &[&str]| {
        let out = Command::new("git")
            // A hook's repository settings would point the fixture at another checkout.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .current_dir(&root)
            .output()
            .expect("set up the checkout");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "start"]);
    git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        side.to_str().expect("set up the checkout"),
    ]);
    (root, side)
}

/// Gives the worktree at `side` run `id` with a saved manifest, and returns the manifest.
fn saved_run(side: &Path, id: &str) -> PathBuf {
    let manifest = side
        .join("target/hermetic")
        .join(id)
        .join("manifest/1.json");
    fs::create_dir_all(manifest.parent().expect("set up the checkout"))
        .expect("set up the checkout");
    fs::write(&manifest, "{}").expect("set up the checkout");
    manifest
}

#[test]
fn a_failed_cleanup_keeps_the_worktree_and_its_manifest() {
    let scratch = Scratch::new("settle-kept");
    let (root, side) = checkout(&scratch);
    let manifest = saved_run(&side, "run-a");
    let mut cleaned = Vec::new();
    let settled = concurrent::settle(&root, &side, true, Some("Run ID: run-a\n"), |id| {
        cleaned.push(id.to_owned());
        Err("the engine is gone".to_owned())
    });
    assert_eq!(cleaned, ["run-a"]);
    let reason = settled.unwrap_err();
    assert!(
        reason.contains("run-a") && reason.contains("the engine is gone"),
        "{reason}"
    );
    assert!(manifest.is_file(), "the manifest stays for a retry");
    assert!(side.join(".git").is_file(), "the worktree stays registered");
}

#[test]
fn a_cleaned_up_run_lets_the_worktree_go() {
    let scratch = Scratch::new("settle-removed");
    let (root, side) = checkout(&scratch);
    saved_run(&side, "run-a");
    let mut cleaned = Vec::new();
    // Without a log, the worktree's only run is the side's run.
    concurrent::settle(&root, &side, true, None, |id| {
        cleaned.push(id.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(cleaned, ["run-a"]);
    assert!(!side.exists(), "the worktree is gone");
    let listed = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&listed.stdout).contains("evidence"),
        "Git forgot it"
    );
}

#[test]
fn a_passing_side_goes_without_a_cleanup() {
    let scratch = Scratch::new("settle-passed");
    let (root, side) = checkout(&scratch);
    saved_run(&side, "run-a");
    concurrent::settle(&root, &side, false, None, |_| {
        panic!("no cleanup after a pass")
    })
    .unwrap();
    assert!(!side.exists());
}

#[test]
fn an_interrupted_add_is_cleaned_up_or_kept_by_whether_git_registered_it() {
    let scratch = Scratch::new("settle-partial");
    let (root, side) = checkout(&scratch);
    // An add that stopped before Git registered the worktree leaves a plain directory.
    let unregistered = side.with_file_name("b");
    fs::create_dir_all(unregistered.join("partial")).unwrap();
    concurrent::settle(&root, &unregistered, true, None, |_| {
        panic!("no run to clean up")
    })
    .unwrap();
    assert!(!unregistered.exists(), "the unregistered directory is gone");
    // An add that stopped after Git registered the worktree, but before it wrote `.git`.
    fs::remove_file(side.join(".git")).unwrap();
    let reason =
        concurrent::settle(&root, &side, true, None, |_| panic!("no run to clean up")).unwrap_err();
    assert!(reason.contains("git worktree remove"), "{reason}");
    assert!(side.is_dir(), "the registered directory stays for Git");
}

#[test]
fn a_worktree_that_was_never_added_needs_nothing() {
    let scratch = Scratch::new("settle-missing");
    let (root, side) = checkout(&scratch);
    let missing = side.with_file_name("c");
    concurrent::settle(&root, &missing, true, None, |_| {
        panic!("no run to clean up")
    })
    .unwrap();
}
