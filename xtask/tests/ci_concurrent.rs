//! Observe two isolated CI runs of the `fmt` and `doc` steps from a third worktree on the engine host.
#![cfg(unix)]

#[path = "support/concurrent.rs"]
mod concurrent;
#[path = "support/manifests.rs"]
mod manifests;

use std::env;
use std::fs;
use std::io::{self, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use concurrent::LABEL;

/// Host configuration that no run may change: engine settings and trust stores.
const HOST_PATHS: [&str; 8] = [
    "/etc/containers",
    "/usr/share/containers",
    "/etc/ssl/certs",
    "/etc/ca-certificates.conf",
    "/usr/share/ca-certificates",
    "/usr/local/share/ca-certificates",
    "/etc/pki/ca-trust",
    "/usr/share/pki/ca-trust-source",
];

/// How long each side's `cargo xtask ci` may run before `timeout` sends it `TERM`.
const SIDE_LIMIT: &str = "35m";

/// How long a side may run after `TERM` before `timeout` kills it.
const SIDE_GRACE: &str = "1m";

use concurrent::COMMAND_LIMIT;

fn say(text: &str) {
    writeln!(io::stdout().lock(), "{text}").expect("write the observer's output");
}

/// Writes `text` during cleanup, where a failed write must not stop the remaining steps.
fn note(text: &str) {
    if let Err(error) = writeln!(io::stdout().lock(), "{text}") {
        let _ = writeln!(
            io::stderr().lock(),
            "could not write the observer's output: {error}"
        );
    }
}

/// Whether a command started and exited with success.
fn succeeded(status: &io::Result<std::process::ExitStatus>) -> bool {
    status.as_ref().is_ok_and(std::process::ExitStatus::success)
}

/// `program` under the command time limit.
fn bounded(program: &str) -> Command {
    let (limit, grace) = COMMAND_LIMIT;
    concurrent::limited(limit, grace, program)
}

/// Runs `command` and returns its trimmed standard output; panics if it fails.
fn checked(command: &mut Command) -> String {
    let out = command
        .output()
        .unwrap_or_else(|error| panic!("could not start {command:?}: {error}"));
    assert!(
        out.status.success(),
        "{command:?}: {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("UTF-8 command output")
        .trim()
        .to_owned()
}

/// The first executable named `name` on `PATH`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn find_on_path(name: &str) -> PathBuf {
    let path = env::var_os("PATH").expect("PATH is set");
    env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| {
            fs::metadata(candidate).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        })
        .unwrap_or_else(|| panic!("could not find an executable named {name} on PATH"))
}

/// Checks that the test still holds its sentinel listener.
fn held(address: SocketAddr) {
    let conflict = TcpListener::bind(address).expect_err("the sentinel listener is held");
    say(&format!("Held listener {address}: {conflict}"));
    assert_eq!(conflict.kind(), io::ErrorKind::AddrInUse);
}

/// A digest of each host configuration path, absent ones included.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn hashes() -> Vec<String> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(
            || PathBuf::from(env::var_os("HOME").expect("HOME is set")).join(".config"),
            PathBuf::from,
        );
    let mut paths: Vec<PathBuf> = HOST_PATHS[..2].iter().map(PathBuf::from).collect();
    paths.push(config.join("containers"));
    paths.extend(HOST_PATHS[2..].iter().map(PathBuf::from));
    let lines: Vec<String> = paths
        .iter()
        .map(|path| {
            let digest = concurrent::digest(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            format!("{} {digest}", path.display())
        })
        .collect();
    say(&lines.join("\n"));
    lines
}

/// One of the two isolated runs, started from its own worktree.
#[derive(Debug)]
struct Side {
    name: &'static str,
    dir: PathBuf,
    log: PathBuf,
    child: Option<Child>,
    /// Whether the side exited with success, once it stopped, or why it couldn't be stopped.
    stopped: Option<Result<bool, String>>,
}

impl Side {
    /// Whether the side still runs. When it has exited, stops what remains of its process group
    /// at once.
    fn running(&mut self) -> bool {
        let child = self.child.as_ref().expect("the side is started");
        if !concurrent::exited(child).unwrap_or_else(|error| panic!("{error}")) {
            return true;
        }
        drop(self.stop());
        false
    }

    /// The side's `<name>.<suffix>` file in the evidence directory, or nothing before the
    /// stand-in writes it.
    fn read(&self, suffix: &str) -> String {
        let path = self.dir.with_file_name(format!("{}.{suffix}", self.name));
        match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => panic!("could not read {}: {error}", path.display()),
        }
    }

    /// Waits for the side to exit, then stops what remains of its process group, as
    /// [`concurrent::stop`] does. Returns whether the side exited with success, or why it
    /// couldn't be stopped.
    fn stop(&mut self) -> Result<bool, String> {
        if let Some(mut child) = self.child.take() {
            let stopped = concurrent::stop(&mut child)
                .map_err(|error| format!("could not stop side {}: {error}", self.name));
            self.stopped = Some(stopped);
        }
        self.stopped.clone().unwrap_or(Ok(false))
    }

    /// Prints the stopped side's log, and after a failure cleans up its run. Removes the
    /// worktree unless a retry needs it, and returns whether it kept the worktree.
    fn finish(
        &mut self,
        root: &Path,
        runtime: &str,
        failed: bool,
        errors: &mut Vec<String>,
    ) -> bool {
        if let Some(Err(error)) = &self.stopped {
            // Cleaning up under processes that may still run could break them or lose evidence.
            errors.push(format!(
                "kept worktree {}: {error}; confirm that side {}'s processes stopped before \
                 cleaning up",
                self.dir.display(),
                self.name
            ));
            return true;
        }
        let log = match fs::read(&self.log) {
            Ok(bytes) => {
                let log = String::from_utf8_lossy(&bytes).into_owned();
                note(&format!("=== {} output ===\n{log}", self.name));
                Some(log)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                errors.push(format!("could not read {}: {error}", self.log.display()));
                None
            }
        };
        // The worktree holds the side's manifest, which a retried cleanup needs.
        let settled = concurrent::settle(root, &self.dir, failed, log.as_deref(), |id| {
            self.clean_up(id, runtime)
        });
        let Err(reason) = settled else {
            return false;
        };
        errors.push(format!(
            "kept worktree {}: {reason}; see \"Concurrent engine-host check\" in \
             docs/hermetic-runs.md to finish the cleanup",
            self.dir.display()
        ));
        true
    }

    /// What the current manifest of run `id` in this side's worktree records. Prints the
    /// manifest.
    fn manifest(&self, id: &str, runtime: &str) -> concurrent::Recorded {
        let versions = self.dir.join("target/hermetic").join(id).join("manifest");
        let file = manifests::newest(&versions)
            .expect("read the side's manifest directory")
            .unwrap_or_else(|| panic!("no saved manifest for {id}"));
        let manifest = fs::read_to_string(&file).expect("read the side's manifest");
        say(&format!("=== {} manifest ===\n{manifest}", self.name));
        let manifest: Value = serde_json::from_str(&manifest).expect("manifest JSON");
        concurrent::recorded(&manifest, id, runtime).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Cleans up run `id` from the side's worktree, or says why that failed.
    fn clean_up(&self, id: &str, runtime: &str) -> Result<(), String> {
        let (limit, grace) = COMMAND_LIMIT;
        let cleanup = concurrent::limited(limit, grace, "cargo")
            .args(["xtask", "run", "cleanup", id, "--runtime", runtime])
            .current_dir(&self.dir)
            .status();
        if succeeded(&cleanup) {
            Ok(())
        } else {
            Err(format!("cargo xtask run cleanup: {cleanup:?}"))
        }
    }
}

/// The observer run, its evidence directory, and both sides. Dropping it releases and waits
/// for the sides, prints their logs, cleans up a failed side's run, removes the worktrees,
/// and cleans up the observer run.
#[derive(Debug)]
struct Observer {
    runtime: String,
    engine: PathBuf,
    root: PathBuf,
    id: String,
    dir: PathBuf,
    sides: Vec<Side>,
}

impl Observer {
    fn start(runtime: String, root: &Path) -> Self {
        let engine = find_on_path(&runtime);
        let mut observer = Self {
            runtime,
            engine,
            root: root.to_owned(),
            id: String::new(),
            dir: PathBuf::new(),
            sides: Vec::new(),
        };
        observer.id = observer.xtask(&["start"]);
        let evidence = observer.xtask(&["create", &observer.id, "directory", "evidence"]);
        observer.dir = root
            .join("target/hermetic")
            .join(&observer.id)
            .join(evidence);
        observer
    }

    fn xtask(&self, args: &[&str]) -> String {
        checked(
            bounded(env!("CARGO_BIN_EXE_xtask"))
                .args(["run", "--runtime", &self.runtime])
                .args(args)
                .current_dir(&self.root),
        )
    }

    /// The real engine, under the command time limit.
    fn engine(&self) -> Command {
        let (limit, grace) = COMMAND_LIMIT;
        concurrent::limited(limit, grace, &self.engine)
    }

    /// Creates a network, a volume, and a running container that the observer owns.
    fn create_sentinels(&self, image: &str) -> [(&'static str, String); 3] {
        let network = self.xtask(&["create", &self.id, "network", "sentinel"]);
        let volume = self.xtask(&["create", &self.id, "volume", "sentinel"]);
        let container = self.xtask(&["reserve", &self.id, "container", "sentinel"]);
        checked(self.engine().args([
            "run",
            "-d",
            "--pull=never",
            "--network",
            "none",
            "--name",
            &container,
            "--label",
            &format!("{LABEL}={}", self.id),
            image,
            "sleep",
            "infinity",
        ]));
        [
            ("container", container),
            ("network", network),
            ("volume", volume),
        ]
    }

    fn sentinels(&self, names: &[(&'static str, String); 3]) -> Vec<Value> {
        names
            .iter()
            .map(|(kind, name)| {
                let inspected = checked(self.engine().args([kind, "inspect", name.as_str()]));
                let value = serde_json::from_str(&inspected).expect("inspect JSON");
                let sentinel = concurrent::sentinel(kind, &value, &self.id)
                    .unwrap_or_else(|| panic!("the {kind} sentinel isn't the observer's: {value}"));
                say(&sentinel.to_string());
                sentinel
            })
            .collect()
    }

    /// Starts `cargo xtask ci` in a new worktree for each side, with the engine stand-in
    /// first on `PATH`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its process's environment, arguments, and scratch directories"
    )]
    fn start_sides(&mut self, rev: &str) {
        let bin = self.dir.join("bin");
        fs::create_dir(&bin).expect("create the engine stand-in directory");
        concurrent::compile_engine(&bin).expect("compile the engine stand-in");
        let path = env::var_os("PATH").expect("PATH is set");
        let path = env::join_paths([bin].into_iter().chain(env::split_paths(&path)))
            .expect("put the engine stand-in first on PATH");
        for name in ["a", "b"] {
            let dir = self.dir.join(name);
            let log = self.dir.join(format!("{name}.log"));
            // Track the worktree first, so cleanup checks for it even if `git worktree add`
            // fails after registering it.
            self.sides.push(Side {
                name,
                dir: dir.clone(),
                log: log.clone(),
                child: None,
                stopped: None,
            });
            checked(
                bounded("git")
                    .args(["worktree", "add", "--quiet", "--detach"])
                    .arg(&dir)
                    .arg(rev)
                    .current_dir(&self.root),
            );
            let head = checked(bounded("git").args(["rev-parse", "HEAD"]).current_dir(&dir));
            assert_eq!(head, rev, "side {name} checks out the observer's commit");
            let out = fs::File::create(&log).expect("create the side's log");
            let err = out.try_clone().expect("share the side's log");
            let child = concurrent::limited(SIDE_LIMIT, SIDE_GRACE, "cargo")
                .args(["xtask", "ci", "--runtime", &self.runtime])
                .current_dir(&dir)
                .env("PATH", &path)
                .env("DOUBLE_TEST_OBSERVER", &self.dir)
                .env("DOUBLE_TEST_SIDE", name)
                .env("DOUBLE_TEST_REAL_PODMAN", &self.engine)
                // The doc step runs long enough for both acceptance containers to overlap.
                .env("DOUBLE_TEST_CI_STEPS", "fmt,doc")
                .stdin(Stdio::null())
                .stdout(out)
                .stderr(err)
                .spawn()
                .expect("start the side's CI run");
            self.sides.last_mut().expect("the side is tracked").child = Some(child);
        }
    }

    /// Waits until both sides are about to start their acceptance containers, releases them,
    /// and watches until both containers run at once.
    fn rendezvous(&mut self) {
        while !self
            .sides
            .iter()
            .all(|side| !side.read("ready").trim().is_empty())
        {
            for side in &mut self.sides {
                assert!(
                    side.running(),
                    "side {} stopped before its acceptance run",
                    side.name
                );
            }
            thread::sleep(Duration::from_secs(1));
        }
        self.release();
        let sides = [self.expected(0), self.expected(1)];
        let mut previous: Result<Value, String> = Err("no inspection yet".to_owned());
        while self.sides.iter_mut().all(Side::running) {
            let overlap = self.inspect(&sides);
            if let (Ok(first), Ok(second)) = (&previous, &overlap)
                && concurrent::same_runs(first, second)
            {
                say(&format!("{first}\n{second}"));
                return;
            }
            previous = overlap;
            thread::sleep(Duration::from_millis(500));
        }
        // A container that hasn't started yet fails the inspection too, so only the last
        // inspection's result says why the test stopped watching.
        panic!(
            "the acceptance containers never ran at once; the last inspection: {}",
            previous
                .err()
                .unwrap_or_else(|| "showed one overlap only".to_owned())
        );
    }

    /// Both sides' acceptance containers, when one inspection shows each running, or what the
    /// inspection showed instead.
    fn inspect(&self, sides: &[concurrent::Expected; 2]) -> Result<Value, String> {
        let out = self
            .engine()
            .args(["container", "inspect", &sides[0].name, &sides[1].name])
            .output()
            .map_err(|error| format!("could not start podman container inspect: {error}"))?;
        let diagnostic = || {
            format!(
                "podman container inspect: {}: {}{}",
                out.status,
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
        };
        if !out.status.success() {
            return Err(diagnostic());
        }
        let inspected = serde_json::from_slice(&out.stdout)
            .map_err(|error| format!("{}: {error}", diagnostic()))?;
        concurrent::overlap(&inspected, sides).ok_or_else(diagnostic)
    }

    /// What side `index` reports before its acceptance container starts: the container's name
    /// from its ready record, its run's ID from its log, and the containers its manifest
    /// records.
    fn expected(&self, index: usize) -> concurrent::Expected {
        let side = &self.sides[index];
        let name = side.read("ready").trim().to_owned();
        let log = fs::read(&side.log).expect("read the side's log");
        let log = String::from_utf8_lossy(&log);
        let owner = concurrent::run_id(&log)
            .unwrap_or_else(|| panic!("side {} prints its run ID", side.name))
            .to_owned();
        let containers = side.manifest(&owner, &self.runtime).containers;
        concurrent::Expected {
            name,
            owner,
            containers,
        }
    }

    fn release(&self) {
        fs::write(self.dir.join("release"), "").expect("release the sides");
    }

    /// Checks one finished side: its manifest, the containers it inspected, its log, and that
    /// none of its resources remain.
    fn check(&mut self, index: usize) -> concurrent::Recorded {
        let side = &mut self.sides[index];
        let passed = side.stop().unwrap_or_else(|error| panic!("{error}"));
        assert!(passed, "side {} failed; its log follows", side.name);
        let log = fs::read_to_string(&side.log).expect("read the side's log");
        let id = concurrent::run_id(&log).expect("the side prints its run ID");
        let recorded = side.manifest(id, &self.runtime);
        let seen: std::collections::BTreeSet<String> =
            fs::read_to_string(self.dir.join(format!("{}.inspected", side.name)))
                .expect("read the inspected containers")
                .lines()
                .map(str::to_owned)
                .collect();
        say(&format!("=== {} inspected ===\n{seen:?}", side.name));
        assert_eq!(
            recorded.containers, seen,
            "side {} inspects exactly its recorded containers",
            side.name
        );
        let inspections =
            concurrent::inspections(&log, id).unwrap_or_else(|error| panic!("{error}"));
        say(&inspections.join("\n"));
        // The run must reach the container with its step list: exactly fmt, then doc.
        assert_eq!(
            concurrent::steps(&log),
            concurrent::STEPS,
            "side {} steps",
            side.name
        );
        for kind in ["container", "network", "volume", "image"] {
            let mut args = vec![kind, "ls", "-q"];
            if kind == "container" || kind == "image" {
                args.push("-a");
            }
            let filter = format!("label={LABEL}={id}");
            let leftovers = checked(self.engine().args(&args).args(["--filter", &filter]));
            say(&format!(
                "{} {} --filter {filter}: '{leftovers}'",
                self.runtime,
                args.join(" ")
            ));
            assert_eq!(
                leftovers, "",
                "side {} left {kind} resources",
                self.sides[index].name
            );
        }
        recorded
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        let failed = thread::panicking();
        let mut errors = Vec::new();
        let mut keep = false;
        if self.dir.is_dir()
            && let Err(error) = fs::write(self.dir.join("release"), "")
        {
            errors.push(format!("could not release the sides: {error}"));
        }
        // Both sides stop before either is cleaned up, so a slow cleanup can't hold up a side.
        for side in &mut self.sides {
            if side.stop().is_err() {
                keep = true;
            }
        }
        for side in &mut self.sides {
            keep |= side.finish(&self.root, &self.runtime, failed, &mut errors);
        }
        // The observer's cleanup would remove the evidence directory with a kept worktree.
        if keep {
            errors.push(format!(
                "kept observer run {}: see \"Concurrent engine-host check\" in \
                 docs/hermetic-runs.md to finish the cleanup from {}",
                self.id,
                self.root.display()
            ));
        } else if !self.id.is_empty() {
            let (limit, grace) = COMMAND_LIMIT;
            let cleanup = concurrent::limited(limit, grace, env!("CARGO_BIN_EXE_xtask"))
                .args(["run", "--runtime", &self.runtime, "cleanup", &self.id])
                .current_dir(&self.root)
                .status();
            if !succeeded(&cleanup) {
                errors.push(format!(
                    "could not clean up observer run {}: {cleanup:?}",
                    self.id
                ));
            }
        }
        if !errors.is_empty() {
            let text = errors.join("\n");
            let _ = writeln!(io::stderr().lock(), "{text}");
            assert!(failed, "{text}");
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment, arguments, and scratch directories"
)]
fn observe(address: SocketAddr) {
    let runtime = env::var("DOUBLE_TEST_RUNTIME").expect("set DOUBLE_TEST_RUNTIME=podman");
    assert_eq!(runtime, "podman", "expected DOUBLE_TEST_RUNTIME=podman");
    let image = env::var("DOUBLE_TEST_IMAGE")
        .expect("set DOUBLE_TEST_IMAGE to a pinned local Azure Linux digest");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let rev = checked(bounded("git").args(["rev-parse", "HEAD"]).current_dir(root));
    let mut observer = Observer::start(runtime, root);
    // Only the observer inventories the host.
    let names = observer.create_sentinels(&image);
    let sentinels = observer.sentinels(&names);
    held(address);
    let before = hashes();
    observer.start_sides(&rev);
    observer.rendezvous();
    held(address);
    let a = observer.check(0);
    let b = observer.check(1);
    for (fields, left, right) in [("names", &a.names, &b.names), ("ports", &a.ports, &b.ports)] {
        let shared: Vec<&String> = left.intersection(right).collect();
        note(&format!("Shared {fields}: {shared:?}"));
        assert!(shared.is_empty(), "the sides share {fields}: {shared:?}");
    }
    assert_eq!(observer.sentinels(&names), sentinels);
    held(address);
    assert_eq!(hashes(), before);
}

#[test]
fn hermetic_concurrent_worktrees() {
    let sentinel = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = sentinel.local_addr().unwrap();
    observe(address);
    let conflict = TcpListener::bind(address).unwrap_err();
    note(&format!("Sentinel listener {address}: {conflict}"));
    assert_eq!(conflict.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(sentinel.local_addr().unwrap(), address);
}
