//! Behavior of the run lifecycle across independent xtask processes.

use std::fs;
use std::path::Path;
use std::process::Command;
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
    for (op, kind) in [
        ("create", "directory"),
        ("reserve", "container"),
        ("reserve", "image"),
    ] {
        let x = task(&[op, &a, kind, "client"]);
        let y = task(&[op, &b, kind, "client"]);
        assert_ne!(x, y);
        for (name, id, other) in [(&x, &a, &b), (&y, &b, &a)] {
            assert!(name.contains(id));
            let manifest = manifest(id).to_string();
            assert!(manifest.contains(name));
            assert!(!manifest.contains(other));
        }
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

/// Writes `script` to `path` as an executable stand-in for the engine.
///
/// Linux refuses to run a file that any process holds open for writing, with
/// "Text file busy". A process that another test thread starts while this one
/// holds the file open for writing keeps a copy of that handle until it runs
/// its own program, so the stand-in could be busy when xtask runs it. Renaming
/// the file into place doesn't help, because the copy refers to the same file.
/// A child process writes the file instead, so no process that another test
/// starts can hold it open.
#[cfg(unix)]
fn write_stand_in(path: &Path, script: &str) {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 700 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start the stand-in writer");
    writer
        .stdin
        .take()
        .expect("stand-in writer input")
        .write_all(script.as_bytes())
        .expect("send the stand-in");
    assert!(
        writer.wait().expect("stand-in writer exit").success(),
        "write stand-in {}",
        path.display()
    );
}

#[cfg(unix)]
#[test]
fn absence_uses_status_not_diagnostic_text() {
    let id = task(&["start"]);
    let name = task(&["reserve", &id, "container", "client"]);
    let dir = run_dir(&id);
    let shim = dir.join("podman");
    for (status, success) in [(125, false), (1, true)] {
        write_stand_in(
            &shim,
            &format!("#!/bin/sh\necho 'no such container {name}' >&2\nexit {status}\n"),
        );
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .env("PATH", &dir)
            .args(["run", "cleanup", &id, "--runtime", "podman"])
            .output()
            .unwrap();
        assert_eq!(out.status.success(), success, "engine exit {status}");
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Podman picks a free host port when it creates a container and binds the
/// port when the container starts, so another socket can take it in between.
/// This stand-in reports that collision for the first start only, or reports a
/// different start error every time.
#[cfg(unix)]
fn publish_with_start_error(message: &str, once: bool) -> (String, std::process::Output, String) {
    let id = task(&["start"]);
    let dir = run_dir(&id);
    let labels = format!(r#"{{"org.azure.double.run":"{id}"}}"#);
    let shim = format!(
        r#"#!/bin/sh
d='{dir}'
echo "$*" >> "$d/calls"
case "$1 $2" in
"network exists") test -e "$d/network" || exit 1 ;;
"network create") : > "$d/network" ;;
"network inspect") echo '[{{"labels":{labels}}}]' ;;
"container exists") test -e "$d/container" || exit 1 ;;
"container inspect") echo '[{{"Config":{{"Labels":{labels}}}}}]' ;;
"container rm") rm "$d/container" ;;
run*)
  : > "$d/container"
  if [ {once} = false ] || [ ! -e "$d/collided" ]; then
    : > "$d/collided"
    echo 'Error: {message}' >&2
    exit 126
  fi
  echo started ;;
port*) echo 127.0.0.1:40000 ;;
*) exit 2 ;;
esac
"#,
        dir = dir.display(),
    );
    write_stand_in(&dir.join("podman"), &shim);
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .args([
            "run",
            "--runtime",
            "podman",
            "publish",
            &id,
            "web",
            "8080",
            "image",
            "--",
            "serve",
        ])
        .output()
        .expect("launch xtask");
    let calls = fs::read_to_string(dir.join("calls")).unwrap_or_else(|error| {
        panic!(
            "stand-in call log: {error}; xtask {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (id, out, calls)
}

#[cfg(unix)]
#[test]
fn publish_starts_again_when_another_socket_takes_the_chosen_port() {
    let (id, out, calls) = publish_with_start_error(
        "rootlessport listen tcp 127.0.0.1:36437: bind: address already in use",
        true,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "40000");
    let name = format!("double-{id}-web");
    let steps: Vec<_> = calls
        .lines()
        .filter(|call| call.starts_with("run ") || call.starts_with("container rm "))
        .map(|call| call.split(' ').next().unwrap())
        .collect();
    assert_eq!(steps, ["run", "container", "run"], "{calls}");
    assert!(
        calls.contains(&format!("container rm --force {name}\n")),
        "{calls}"
    );
    let container = &manifest(&id)["resources"][1];
    assert_eq!(container["name"], name.as_str());
    assert_eq!(container["state"], "created");
    assert_eq!(container["port"]["host"], 40000);
    fs::remove_dir_all(run_dir(&id)).unwrap();
}

#[cfg(unix)]
#[test]
fn publish_does_not_start_again_after_other_start_errors() {
    let (id, out, calls) = publish_with_start_error("crun: permission denied", false);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("permission denied"));
    assert_eq!(
        calls
            .lines()
            .filter(|call| call.starts_with("run "))
            .count(),
        1,
        "{calls}"
    );
    assert_eq!(manifest(&id)["resources"][1]["state"], "pending");
    fs::remove_dir_all(run_dir(&id)).unwrap();
}

#[test]
fn engine_launch_error_names_runtime() {
    let id = task(&["start"]);
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .env("PATH", run_dir(&id))
        .args([
            "run",
            "create",
            &id,
            "volume",
            "data",
            "--runtime",
            "podman",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("podman"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    let mut attempts: Vec<Vec<&str>> = Vec::new();
    for (op, kind) in [("create", "directory"), ("reserve", "image")] {
        for role in [
            "",
            "client-",
            "-option",
            "../outside",
            "two/parts",
            "UPPER",
            &long,
        ] {
            attempts.push(vec![op, &id, kind, role, "--runtime", "podman"]);
        }
    }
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

/// A new, empty directory that the test owns. Dropping it removes the directory, also when an
/// assertion fails.
struct Scratch(std::path::PathBuf);

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        for index in 0.. {
            let dir = std::env::temp_dir().join(format!(
                "xtask-hermetic-{}-{name}-{index}",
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
fn the_newest_manifest_is_the_highest_numbered_version() {
    let scratch = Scratch::new("versions");
    let dir = &scratch.0;
    assert_eq!(support::manifests::newest(dir).unwrap(), None);
    for name in [
        "2.json",
        "10.json",
        "9.json",
        "11.json.tmp",
        "notes.json",
        "-1.json",
    ] {
        fs::write(dir.join(name), "{}").unwrap();
    }
    fs::create_dir(dir.join("12")).unwrap();
    assert_eq!(
        support::manifests::newest(dir).unwrap(),
        Some(dir.join("10.json"))
    );
    support::manifests::newest(&dir.join("missing")).unwrap_err();
}
