//! Behavior of the run lifecycle across independent xtask processes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

fn call(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("run")
        .args(args)
        .output()
        .expect("launch xtask")
}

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

fn run_dir(id: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("target/hermetic")
        .join(id)
}

#[test]
fn concurrent_runs_have_disjoint_names_and_manifests() {
    let first = thread::spawn(|| task(&["start"]));
    let b = task(&["start"]);
    let a = first.join().unwrap();
    assert_ne!(a, b);
    for kind in ["container", "image"] {
        let x = task(&["reserve", &a, kind, "client"]);
        let y = task(&["reserve", &b, kind, "client"]);
        assert_ne!(x, y);
        for (name, id, other) in [(&x, &a, &b), (&y, &b, &a)] {
            assert!(name.contains(id));
            let manifest = fs::read_to_string(run_dir(id).join("manifest.json")).unwrap();
            assert!(manifest.contains(name));
            assert!(!manifest.contains(other));
        }
    }
    for id in [a, b] {
        fs::remove_dir_all(run_dir(&id)).unwrap();
    }
}

#[test]
fn cleanup_removes_only_recorded_resources() {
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
fn invalid_runtime_or_resource_cannot_change_a_run() {
    for args in [vec!["start"], vec!["start", "--runtime", "other"]] {
        let output = call(&args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--runtime"));
    }
    let id = task(&["start"]);
    let file = run_dir(&id).join("manifest.json");
    let original = fs::read(&file).unwrap();
    for args in [
        vec![
            "create",
            &id,
            "directory",
            "../outside",
            "--runtime",
            "podman",
        ],
        vec!["cleanup", &id, "--runtime", "docker"],
    ] {
        assert!(!call(&args).status.success());
        assert_eq!(fs::read(&file).unwrap(), original);
    }
    fs::remove_dir_all(run_dir(&id)).unwrap();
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
