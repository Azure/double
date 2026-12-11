//! Behavior of the run lifecycle across independent xtask processes.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

mod support;
use support::{call, manifest, run_dir, snapshot};

fn task(args: &[&str]) -> String {
    let result = call(&[args, &["--runtime", "podman"]].concat());
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .expect("UTF-8 run name")
        .trim()
        .to_owned()
}

#[test]
fn concurrent_runs_have_disjoint_names_and_manifests() {
    let first = thread::spawn(|| task(&["start"]));
    let b = task(&["start"]);
    let a = first.join().unwrap();
    assert_ne!(a, b);
    let x = task(&["create", &a, "directory", "client"]);
    let y = task(&["create", &b, "directory", "client"]);
    assert_ne!(x, y);
    for (name, id, other) in [(&x, &a, &b), (&y, &b, &a)] {
        assert!(name.contains(id));
        let manifest = manifest(id).to_string();
        assert!(manifest.contains(name));
        assert!(!manifest.contains(other));
    }
    for id in [a, b] {
        fs::remove_dir_all(run_dir(&id)).unwrap();
    }
}

#[test]
fn concurrent_creates_in_one_run_are_all_recorded_and_removed() {
    let id = task(&["start"]);
    let dir = run_dir(&id);
    let creates: Vec<_> = (0..8)
        .map(|n| {
            let id = id.clone();
            thread::spawn(move || task(&["create", &id, "directory", &format!("worker-{n}")]))
        })
        .collect();
    let names: Vec<_> = creates.into_iter().map(|t| t.join().unwrap()).collect();
    for name in &names {
        assert!(dir.join(name).is_dir(), "{name}");
    }
    task(&["cleanup", &id]);
    for name in &names {
        assert!(!dir.join(name).exists(), "cleanup left {name}");
    }
    let recorded = manifest(&id)["resources"].to_string();
    for name in &names {
        assert!(recorded.contains(&format!("\"{name}\"")), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_create_leaves_a_directory_another_process_made() {
    // A peer makes the directory as soon as the run's files change, so it can
    // win the race with `create`. Some attempts lose the race; only a win counts.
    for _ in 0..100 {
        let id = task(&["start"]);
        let dir = run_dir(&id);
        let target = dir.join(format!("double-{id}-client"));
        let before = snapshot(&dir);
        let done = AtomicBool::new(false);
        let (created, peer) = thread::scope(|s| {
            let peer = s.spawn(|| {
                while snapshot(&dir) == before && !done.load(Ordering::Acquire) {
                    std::hint::spin_loop();
                }
                fs::create_dir(&target).is_ok()
            });
            let created = call(&["create", &id, "directory", "client", "--runtime", "podman"]);
            done.store(true, Ordering::Release);
            (created, peer.join().unwrap())
        });
        if peer {
            assert!(!created.status.success());
            task(&["cleanup", &id]);
            assert!(target.is_dir(), "cleanup removed the peer's directory");
            fs::remove_dir_all(dir).unwrap();
            return;
        }
        fs::remove_dir_all(dir).unwrap();
    }
    panic!("the peer never created the directory first, so nothing was checked");
}

#[test]
fn directory_cleanup_resumes_after_partial_removal() {
    let id = task(&["start"]);
    let dir = run_dir(&id);
    let a = dir.join(task(&["create", &id, "directory", "input"]));
    let b = dir.join(task(&["create", &id, "directory", "output"]));
    let sentinel = b.with_file_name(format!("double-{id}-sentinel"));
    fs::create_dir(&sentinel).unwrap();
    assert!(a.is_dir() && b.is_dir());
    // The creator is gone. One recorded resource has already been removed.
    fs::remove_dir(&a).unwrap();
    task(&["cleanup", &id]);
    task(&["cleanup", &id]);
    assert!(!b.exists());
    assert!(sentinel.is_dir());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn runtime_position_is_independent_of_operation() {
    let output = call(&["--runtime", "podman", "start"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id = String::from_utf8(output.stdout).unwrap();
    let id = id.trim();
    assert!(
        call(&["cleanup", "--runtime", "podman", id])
            .status
            .success()
    );
    assert!(
        !call(&["start", "--runtime", "podman", "--runtime", "podman"])
            .status
            .success()
    );
    fs::remove_dir_all(run_dir(id)).unwrap();
}

#[test]
fn docker_runtime_is_rejected_with_the_supported_runtime() {
    let output = call(&["start", "--runtime", "docker"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("expected --runtime podman"), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[test]
fn workspace_identity_uses_fnv1a() {
    let id = task(&["start"]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap();
    let hash = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
        });
    assert!(id.starts_with(&format!("{hash:016x}-")), "{id}");
    fs::remove_dir_all(run_dir(&id)).unwrap();
}

#[test]
fn invalid_runtime_or_resource_cannot_change_a_run() {
    for args in [vec!["start"], vec!["start", "--runtime", "other"]] {
        let output = call(&args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--runtime"));
    }
    let id = task(&["start"]);
    let dir = run_dir(&id);
    let original = snapshot(&dir);
    let long = "a".repeat(33);
    let mut attempts: Vec<Vec<&str>> = [
        "",
        "client-",
        "-option",
        "../outside",
        "two/parts",
        "UPPER",
        &long,
    ]
    .into_iter()
    .map(|role| vec!["create", &id, "directory", role, "--runtime", "podman"])
    .collect();
    attempts.push(vec!["cleanup", &id, "--runtime", "docker"]);
    for args in attempts {
        assert!(!call(&args).status.success(), "{args:?}");
        assert_eq!(snapshot(&dir), original, "{args:?}");
    }
    task(&["create", &id, "directory", "client-2"]);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn create_does_not_claim_an_existing_dangling_symlink() {
    let id = task(&["start"]);
    let dir = run_dir(&id);
    let link = dir.join(format!("double-{id}-client"));
    std::os::unix::fs::symlink("missing", &link).unwrap();
    assert!(
        !call(&["create", &id, "directory", "client", "--runtime", "podman"])
            .status
            .success()
    );
    task(&["cleanup", &id]);
    assert!(link.is_symlink());
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn non_utf8_run_argument_reports_an_error() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    use std::process::Command;

    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("run")
        .arg(OsStr::from_bytes(b"\xff"))
        .output()
        .expect("launch xtask");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("UTF-8"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
