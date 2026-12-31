//! Run the acceptance check against sample suites in Podman.

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::env;
use std::ffi::OsStr;
#[cfg(unix)]
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

#[cfg(unix)]
#[path = "../../../../xtask/tests/support/executable.rs"]
mod executable;
mod support;

use support::Scratch;

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
const LABEL: &str = "org.azure.double.run";
/// The tools image the sample suites name by tag.
const TOOLS: &str = "localhost/acceptance-check-tools";
/// The variable that gives the address tests the tools image by digest.
const TOOLS_VARIABLE: &str = "ACCEPTANCE_TOOLS_IMAGE";
/// The addresses the sample address suite declares: one with a `/32` suffix and one bare.
const DECLARED: &str = "addresses = [\"169.254.169.254/32\", \"169.254.170.2\"]";
/// The end of the sample address product's arguments, which give the addresses it listens on.
const LISTENED: &str = "''', \"169.254.169.254\", \"169.254.170.2\"]";
/// The sample's scenarios that call the product at each of its addresses.
const LINK_LOCAL: [(&str, &str); 2] = [
    ("link-local-answers", "http://169.254.169.254/"),
    ("second-link-local-answers", "http://169.254.170.2/"),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the check lives at factory/checks/acceptance")
        .to_owned()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// A new folder for one check or one suite copy, removed when dropped.
fn scratch(name: &str) -> Scratch {
    Scratch::new("acceptance", name)
}

/// Writes a copy of a fixture suite into `scratch` with each `(from, to)` replacement applied
/// once. The copy names the fixture's specification pack by its full path, since it lives in
/// another directory.
fn edited(scratch: &Scratch, name: &str, copy: &str, edits: &[(&str, &str)]) -> PathBuf {
    let mut text = fs::read_to_string(fixture(name)).expect("read the fixture suite");
    let line = text
        .lines()
        .find(|line| line.starts_with("pack = \""))
        .expect("the fixture suite names a pack")
        .to_owned();
    let pack = fixture(line.trim_start_matches("pack = \"").trim_end_matches('"'));
    text = text.replacen(&line, &format!("pack = '{}'", pack.display()), 1);
    for (from, to) in edits {
        assert!(text.contains(from), "{name} has no `{from}`");
        text = text.replacen(from, to, 1);
    }
    let path = scratch.path(copy);
    fs::write(&path, text).expect("write the edited suite");
    path
}

/// The check on `suite`, writing `report`, with Podman's default capabilities in `settings`,
/// whatever the engine host's settings give its containers.
fn command(suite: &Path, report: &Path, settings: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command.env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION");
    command
        .args(["--image", IMAGE, "--suite"])
        .arg(suite)
        .arg("--report")
        .arg(report)
        .env("CONTAINERS_CONF_OVERRIDE", settings);
    command
}

fn read_report(path: &Path, log: &str) -> Value {
    let text = fs::read(path).unwrap_or_else(|error| panic!("no report: {error}\n{log}"));
    serde_json::from_slice(&text).expect("the report is JSON")
}

struct Checked {
    status: ExitStatus,
    stderr: String,
    report: Value,
}

fn check(suite: &Path, name: &str) -> Checked {
    check_with(suite, name, &[])
}

/// Runs the check on `suite` with the `extra` arguments and reads the report it writes.
fn check_with(suite: &Path, name: &str, extra: &[&str]) -> Checked {
    let scratch = scratch(name);
    let report = scratch.path("report.json");
    let settings = support::defaults(&scratch);
    let output = command(suite, &report, &settings)
        .args(extra)
        .output()
        .expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    writeln!(
        io::stdout().lock(),
        "=== {name}: {}\n{stderr}",
        output.status
    )
    .expect("write the run log");
    Checked {
        status: output.status,
        report: read_report(&report, &stderr),
        stderr,
    }
}

fn reasons(report: &Value) -> Vec<&str> {
    report["reasons"]
        .as_array()
        .expect("the report lists reasons")
        .iter()
        .map(|reason| reason.as_str().expect("each reason is text"))
        .collect()
}

#[test]
fn local_works_external_fails() {
    let pass = check(&fixture("pass.toml"), "boundary");
    assert!(pass.status.success(), "{}", pass.stderr);
    for scenario in pass.report["scenarios"].as_array().unwrap() {
        assert_eq!(
            scenario["runner"],
            json!({"name": "runner", "image": pass.report["images"][IMAGE],
                "versions": {"python": "3.12.16"}}),
            "{scenario}"
        );
    }
    let observed = &pass.report["environment"]["boundary"]["observed"];
    assert_eq!(observed["local"]["8080"], "connected");
    for address in ["1.1.1.1", "2606:4700:4700::1111"] {
        let result = observed["external"][address].as_str().unwrap();
        assert!(result.contains("unreachable"), "{address}: {result}");
    }
    let lookup = observed["public name example.com"].as_str().unwrap();
    assert!(lookup.contains("not known"), "{lookup}");
    let destinations = pass.report["destinations"].as_array().unwrap();
    assert!(
        destinations
            .iter()
            .any(|d| d["name"] == "status.sample.test" && d["answer"] == "127.0.0.1"),
        "{destinations:?}"
    );
    assert!(
        destinations.iter().all(|d| d["name"] != "example.com"),
        "the probe's lookup is not a client destination"
    );

    // A product that never listens on its ready port fails the local half of the boundary.
    let scratch = scratch("unready-suite");
    let unready = check(
        &edited(
            &scratch,
            "pass.toml",
            "unready.toml",
            &[
                ("ready = 8080", "ready = 8081"),
                ("ready_seconds = 60", "ready_seconds = 3"),
            ],
        ),
        "unready",
    );
    assert_eq!(unready.status.code(), Some(1), "{}", unready.stderr);
    assert!(
        reasons(&unready.report)
            .iter()
            .any(|r| r.starts_with("no listener on 127.0.0.1:8081")),
        "{}",
        unready.stderr
    );
    assert_eq!(unready.report["missing"], 3);
}

#[test]
fn no_credentials_or_socket() {
    let pass = check(&fixture("pass.toml"), "inventory");
    assert!(pass.status.success(), "{}", pass.stderr);
    let inventory = pass.report["inventory"].as_array().unwrap();
    let roles: BTreeSet<&str> = inventory
        .iter()
        .map(|entry| {
            entry["container"]
                .as_str()
                .unwrap()
                .rsplit('-')
                .next()
                .unwrap()
        })
        .collect();
    let expected = [
        "app",
        "boundary",
        "product",
        "readiness",
        "recorder",
        "runner",
    ];
    assert_eq!(roles, expected.into_iter().collect());
    for entry in inventory {
        assert_eq!(entry["mounts"], json!([]), "{entry}");
        for name in entry["environment"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(
                !name.contains("PROXY") && !name.starts_with("DOCKER") && name != "CONTAINER_HOST",
                "{entry}"
            );
        }
    }

    // The same inventory reports an engine socket handed to a client.
    let scratch = scratch("socket-suite");
    let socket = check(
        &edited(
            &scratch,
            "pass.toml",
            "socket.toml",
            &[(
                "results = \"/tmp/results.json\"",
                "results = \"/tmp/results.json\"\nenv = { DOCKER_HOST = \"unix:///run/podman/podman.sock\" }",
            )],
        ),
        "socket",
    );
    assert_eq!(socket.status.code(), Some(1), "{}", socket.stderr);
    assert!(
        reasons(&socket.report)
            .iter()
            .any(|r| r.ends_with("-runner receives DOCKER_HOST")),
        "{}",
        socket.stderr
    );
}

#[test]
fn client_versions_come_from_the_image() {
    // The pinned image holds Python 3.12.16. The app declares another version, so no client runs
    // and each required scenario has no result.
    let scratch = scratch("versions-suite");
    let declared = check(
        &edited(
            &scratch,
            "pass.toml",
            "versions.toml",
            &[(
                "versions = { python = \"3.12.16\" }",
                "versions = { python = \"3.12.9\" }",
            )],
        ),
        "versions",
    );
    assert_eq!(declared.status.code(), Some(1), "{}", declared.stderr);
    assert_eq!(
        reasons(&declared.report),
        [
            "client app has python 3.12.16 installed, but the suite declares 3.12.9",
            "required scenario product-answers has no result",
            "required scenario app-answers has no result",
            "required scenario name-resolves-locally has no result",
        ]
    );
    assert_eq!(declared.report["missing"], 3);
    assert!(declared.report["runners"].is_null(), "no client ran");
    let containers: Vec<&str> = declared.report["inventory"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["container"].as_str().unwrap())
        .collect();
    for role in ["-version-app", "-version-runner"] {
        assert!(
            containers.iter().any(|c| c.ends_with(role)),
            "{containers:?}"
        );
    }
    let id = declared.report["run"].as_str().unwrap();
    for role in ["app", "runner", "boundary"] {
        let name = format!("double-{id}-{role}");
        assert!(!containers.contains(&name.as_str()), "{containers:?}");
    }
}

#[test]
fn counts_must_match() {
    let counts = check(&fixture("counts.toml"), "counts");
    assert_eq!(counts.status.code(), Some(1), "{}", counts.stderr);
    for (field, value) in [
        ("required", 4),
        ("passed", 1),
        ("failed", 0),
        ("skipped", 1),
        ("errors", 1),
        ("missing", 1),
        ("excluded", 1),
        ("not_compared", 0),
    ] {
        assert_eq!(counts.report[field], value, "{field}");
    }
    assert_eq!(counts.report["accepted"], false);
    assert!(
        counts
            .stderr
            .contains("required 4: passed 1, failed 0, skipped 1, errors 1, missing 1, excluded 1, not compared 0"),
        "{}",
        counts.stderr
    );
    // The skip of the excluded scenario is expected, so only the three required ones fail.
    assert_eq!(
        reasons(&counts.report),
        [
            "required scenario skipped-scenario was skipped: the runner skipped it",
            "required scenario error-scenario had an error: the runner raised an error",
            "required scenario missing-scenario has no result",
        ]
    );
}

#[test]
fn runner_without_results_is_not_recorded_as_run() {
    // The runner exits 0 but leaves no file where the suite reads its results.
    let scratch = scratch("absent-suite");
    let absent = check(
        &edited(
            &scratch,
            "pass.toml",
            "absent.toml",
            &[(
                "results = \"/tmp/results.json\"",
                "results = \"/tmp/absent.json\"",
            )],
        ),
        "absent",
    );
    assert_eq!(absent.status.code(), Some(1), "{}", absent.stderr);
    assert!(
        absent.report["runners"].get("runner").is_none(),
        "a runner whose results weren't read isn't listed: {:#}",
        absent.report
    );
    assert!(
        reasons(&absent.report)
            .iter()
            .any(|r| r.starts_with("runner gave no results (exit status 0): ")),
        "{}",
        absent.stderr
    );
    assert_eq!(absent.report["missing"], 3);
}

fn xtask(args: &[&str]) -> String {
    let output = Command::new("cargo")
        .args(["xtask", "run"])
        .args(args)
        .args(["--runtime", "podman"])
        .current_dir(root())
        .output()
        .expect("start cargo xtask");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "cargo xtask run {args:?}: {stderr}"
    );
    String::from_utf8(output.stdout)
        .expect("xtask prints text")
        .trim()
        .to_owned()
}

/// Runs podman, trying again when the remote client fails to connect, as the check does.
fn podman(args: &[&str]) -> String {
    for attempt in 1..=5 {
        let output = Command::new("podman")
            .args(args)
            .output()
            .expect("start podman");
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() {
            return String::from_utf8(output.stdout).expect("podman prints text");
        }
        assert!(
            attempt < 5 && stderr.contains("Cannot connect to Podman"),
            "podman {args:?}: {stderr}"
        );
        thread::sleep(Duration::from_secs(attempt));
    }
    unreachable!("the last attempt returns or panics")
}

/// A third run's container, network, and volume that the checks must leave alone.
struct Sentinel {
    run: Owned,
    resources: Vec<(&'static str, String)>,
}

impl Sentinel {
    fn new() -> Self {
        let run = Owned::start();
        let id = run.id().to_owned();
        let mut resources = Vec::new();
        for kind in ["network", "volume"] {
            let name = xtask(&["create", &id, kind, "sentinel"]);
            resources.push((kind, name));
        }
        let (name, owned) = run.reserve("sentinel");
        let mut args = vec!["run", "-d", "--pull=never", "--network", "none"];
        args.extend(owned.iter().map(String::as_str));
        args.extend([IMAGE, "sleep", "infinity"]);
        podman(&args);
        resources.push(("container", name));
        Self { run, resources }
    }

    /// The identity, creation time, and owner of each resource.
    fn snapshot(&self) -> Vec<Value> {
        self.resources
            .iter()
            .map(|(kind, name)| {
                let data: Value = serde_json::from_str(&podman(&[kind, "inspect", name]))
                    .expect("inspect output is JSON");
                let it = &data[0];
                let pick =
                    |keys: &[&str]| keys.iter().map(|k| &it[k]).find(|v| !v.is_null()).cloned();
                let labels = [&it["Config"]["Labels"], &it["Labels"], &it["labels"]]
                    .into_iter()
                    .find(|v| !v.is_null())
                    .expect("the resource has labels");
                json!({
                    "kind": kind,
                    "id": pick(&["Id", "id", "Name"]),
                    "created": pick(&["Created", "CreatedAt", "created"]),
                    "started": it["State"]["StartedAt"],
                    "owner": labels[LABEL],
                })
            })
            .collect()
    }
}

/// Container engine settings on this machine, as file contents keyed by path.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn host_settings() -> Vec<(PathBuf, u64)> {
    let home = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"));
    let mut stack: Vec<PathBuf> = home
        .map(|home| PathBuf::from(home).join(".config/containers"))
        .into_iter()
        .chain([PathBuf::from("/etc/containers")])
        .chain(env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("containers")))
        .collect();
    let mut files = Vec::new();
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            for entry in fs::read_dir(&path).expect("list engine settings") {
                stack.push(entry.expect("list engine settings").path());
            }
        } else if path.is_file() {
            let mut hash = DefaultHasher::new();
            fs::read(&path)
                .expect("read engine settings")
                .hash(&mut hash);
            files.push((path, hash.finish()));
        }
    }
    files.sort();
    files
}

/// A started acceptance check, which runs in its own process group on Unix. Dropping it while
/// the check still runs kills the check and, on Unix, every process in its group. It waits up
/// to 10 seconds for the group to empty, and then runs `cargo xtask run cleanup` for the run
/// once the check has printed its ID. A test that fails by an assertion drops it. A test that
/// is killed from outside drops nothing, so its check keeps running and removes what the run
/// owns when it ends.
struct Running {
    child: Child,
    /// The run's ID, empty until the check prints it.
    id: String,
    log: Option<JoinHandle<String>>,
    report: PathBuf,
    /// The folder of the report and of the engine settings the check reads, kept until the check
    /// ends.
    _scratch: Scratch,
}

impl Running {
    /// Kills every process in the check's group and waits up to 10 seconds for the group to
    /// empty. A `podman` command the check started is in the group, so it can't ask the engine
    /// for a resource afterward.
    #[cfg(unix)]
    fn stop(&mut self) {
        let group = format!("-{}", self.child.id());
        let signal = |signal: &str| {
            Command::new("kill")
                .args([signal, "--", &group])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        signal("-KILL");
        let _ = self.child.wait();
        // A killed process stays in its group until its new parent collects it, so poll for up
        // to 10 seconds.
        for _ in 0..100 {
            if !signal("-0") {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    #[cfg(not(unix))]
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // A check that has ended may have a group ID that already names another group.
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        self.stop();
        // A killed check removes nothing itself. The test already reports its own failure, so
        // a cleanup failure here has nowhere to go.
        if !self.id.is_empty() {
            let _ = Command::new("cargo")
                .args(["xtask", "run", "cleanup", &self.id, "--runtime", "podman"])
                .current_dir(root())
                .status();
        }
    }
}

fn spawn(suite: &Path, name: &str) -> Running {
    spawn_on(suite, name, None)
}

/// Starts the check like `spawn`, with `search` as its `PATH` when given.
fn spawn_on(suite: &Path, name: &str, search: Option<&OsStr>) -> Running {
    let scratch = scratch(name);
    let report = scratch.path("report.json");
    let settings = support::defaults(&scratch);
    let mut command = command(suite, &report, &settings);
    if let Some(search) = search {
        command.env("PATH", search);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the acceptance check");
    let stderr = child.stderr.take().expect("the check's stderr is piped");
    let (sender, receiver) = mpsc::channel();
    let log = thread::spawn(move || {
        let mut text = String::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(id) = line.strip_prefix("Run ID: ") {
                let _ = sender.send(id.to_owned());
            }
            text.push_str(&line);
            text.push('\n');
        }
        text
    });
    let mut running = Running {
        child,
        id: String::new(),
        log: Some(log),
        report,
        _scratch: scratch,
    };
    running.id = receiver
        .recv_timeout(Duration::from_secs(300))
        .expect("the check prints its run ID");
    running
}

/// The names of the resources a run recorded, read from its current manifest: the
/// highest-numbered version the run saved under `target/hermetic/<id>/manifest`.
fn manifest_names(id: &str) -> BTreeSet<String> {
    let versions = root().join("target/hermetic").join(id).join("manifest");
    let latest = fs::read_dir(&versions)
        .expect("the run keeps its manifest versions")
        .filter_map(|entry| {
            entry
                .expect("a manifest version is listed")
                .file_name()
                .to_str()?
                .strip_suffix(".json")?
                .parse::<u64>()
                .ok()
        })
        .max()
        .expect("the run saved a manifest");
    let manifest =
        fs::read(versions.join(format!("{latest}.json"))).expect("the run keeps its manifest");
    let manifest: Value = serde_json::from_slice(&manifest).expect("the manifest is JSON");
    manifest["resources"]
        .as_array()
        .expect("the manifest lists resources")
        .iter()
        .filter_map(|r| r["name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn acceptance_is_hermetic() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let settings = host_settings();
    let sentinel = Sentinel::new();
    let before = sentinel.snapshot();
    // Each runner holds its environment open long enough for the two runs to overlap.
    let scratch = scratch("hold-suite");
    let suite = edited(
        &scratch,
        "pass.toml",
        "hold.toml",
        &[(
            "import json, urllib.request\n",
            "import json, time, urllib.request\ntime.sleep(20)\n",
        )],
    );
    let mut runs = [spawn(&suite, "a"), spawn(&suite, "b")];
    assert_ne!(runs[0].id, runs[1].id);

    let products = runs
        .each_ref()
        .map(|run| format!("double-{}-product", run.id));
    // Poll every half second for up to ten minutes.
    for poll in 0.. {
        assert!(poll < 1200, "the runs never overlapped");
        let output = Command::new("podman")
            .args(["container", "inspect"])
            .args(&products)
            .output()
            .unwrap();
        let both: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
        let isolated = |c: &Value| {
            c["State"]["Running"] == true
                && c["HostConfig"]["NetworkMode"] == "none"
                && c["Mounts"] == json!([])
        };
        if output.status.success() && both.as_array().is_some_and(|all| all.iter().all(isolated)) {
            writeln!(io::stdout().lock(), "Both products running: {products:?}").unwrap();
            break;
        }
        for run in &mut runs {
            assert!(
                run.child.try_wait().unwrap().is_none(),
                "run {} ended before the overlap",
                run.id
            );
        }
        thread::sleep(Duration::from_millis(500));
    }

    let mut owned = Vec::new();
    for mut run in runs {
        let status = run.child.wait().unwrap();
        let log = run.log.take().expect("the log is read once");
        let log = log.join().unwrap();
        let id = run.id.clone();
        writeln!(io::stdout().lock(), "=== run {id}: {status}\n{log}").unwrap();
        assert!(status.success(), "{log}");
        let report = read_report(&run.report, &log);
        assert_eq!(report["run"], id.as_str());
        for entry in report["inventory"].as_array().unwrap() {
            assert!(
                entry["container"].as_str().unwrap().contains(&id),
                "{entry}"
            );
        }
        for kind in ["container", "network", "volume", "image"] {
            let filter = format!("label={LABEL}={id}");
            let mut args = vec![kind, "ls", "-q", "--filter", &filter];
            if matches!(kind, "container" | "image") {
                args.push("-a");
            }
            assert_eq!(podman(&args).trim(), "", "{kind} left behind by {id}");
        }
        owned.push(manifest_names(&id));
    }
    assert!(owned.iter().all(|names| !names.is_empty()));
    assert!(owned[0].is_disjoint(&owned[1]), "{owned:?}");
    assert_eq!(sentinel.snapshot(), before);
    sentinel.run.finish();
    let conflict = TcpListener::bind(address).unwrap_err();
    assert_eq!(conflict.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(listener.local_addr().unwrap(), address);
    assert_eq!(host_settings(), settings);
}

/// The stand-in `podman`, after the lines that set `PATH` and `state`. It passes the first
/// `run` command, which starts the product, to the real program. It holds the second one: it
/// creates `held`, waits about a minute without calling the engine, and exits 1. It passes every
/// other call to the real program.
#[cfg(unix)]
const HELD: &str = r#"if [ "$1" = run ] && ! mkdir "$state/passed" 2>/dev/null && mkdir "$state/held" 2>/dev/null; then
  polls=0
  while [ "$polls" -lt 600 ]; do
    sleep 0.1
    polls=$((polls + 1))
  done
  echo "stand-in podman held this command" >&2
  exit 1
fi
exec podman "$@"
"#;

/// A stand-in `podman` that the check finds first on its `PATH` and that holds the check's
/// second `podman run` open, so a test can fail while that command runs and the product
/// container exists.
#[cfg(unix)]
struct Held {
    root: PathBuf,
}

#[cfg(unix)]
impl Held {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(test: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("acceptance-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (bin, state) = (root.join("bin"), root.join("state"));
        fs::create_dir_all(&bin).expect("create the stand-in folder");
        fs::create_dir_all(&state).expect("create the stand-in state folder");
        let path = env::var("PATH").expect("the test has a PATH");
        let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
        let script = format!(
            "#!/bin/sh\nPATH={}; export PATH\nstate={}\n{HELD}",
            quoted(&path),
            quoted(&state.display().to_string())
        );
        executable::write_executable(&bin.join("podman"), &script);
        Self { root }
    }

    /// The `PATH` that puts the stand-in first.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn path(&self) -> OsString {
        let mut path = self.root.join("bin").into_os_string();
        path.push(":");
        path.push(env::var_os("PATH").expect("the test has a PATH"));
        path
    }

    /// Whether the stand-in holds a `podman run` command.
    fn holds(&self) -> bool {
        self.root.join("state/held").exists()
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// What the forced-failure test unwinds with, so it can tell its own failure from any other.
#[cfg(unix)]
struct Injected;

/// The IDs of the containers that carry the label of run `id`, running or not.
#[cfg(unix)]
fn labeled_containers(id: &str) -> String {
    let filter = format!("label={LABEL}={id}");
    let listed = podman(&["container", "ls", "-a", "-q", "--filter", &filter]);
    listed.trim().to_owned()
}

/// A test that fails while a `podman run` command the check started is held open leaves no
/// process in the check's group and nothing the run owns. The product container exists when the
/// test fails, so only the guard's cleanup removes it. The held command is a stand-in that only
/// the kill of the whole group stops, so killing the check alone leaves the group alive.
#[cfg(unix)]
#[test]
fn a_failed_test_stops_the_check_and_removes_what_its_run_owns() {
    let suite = fixture("pass.toml");
    let held = Held::new("unwound");
    let mut started = None;
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut run = spawn_on(&suite, "unwound", Some(&held.path()));
        started = Some((run.id.clone(), run.child.id(), String::new()));
        // Poll every 100 milliseconds for up to five minutes.
        for poll in 0.. {
            assert!(poll < 3000, "the check never ran a second `podman run`");
            if held.holds() {
                break;
            }
            if let Some(status) = run.child.try_wait().unwrap() {
                let log = run.log.take().expect("the log is read once");
                let log = log.join().unwrap();
                panic!("the check ended before its second `podman run`: {status}\n{log}");
            }
            thread::sleep(Duration::from_millis(100));
        }
        // The check ran the second command only after the first one started the product.
        started = Some((run.id.clone(), run.child.id(), labeled_containers(&run.id)));
        // This unwinds like a failed assertion and prints no message.
        std::panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(
        failure.is::<Injected>(),
        "the test failed before the check's second `podman run` was held"
    );
    let (id, group, product) = started.expect("the check started");
    assert_ne!(product, "", "no product container existed for {id}");
    assert_eq!(
        product.lines().count(),
        1,
        "more than the product container existed for {id}: {product}"
    );
    let alive = Command::new("kill")
        .args(["-0", "--", &format!("-{group}")])
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        !alive.success(),
        "a process in the check's group still runs"
    );
    assert_eq!(labeled_containers(&id), "", "container left behind by {id}");
    for kind in ["network", "volume", "image"] {
        let filter = format!("label={LABEL}={id}");
        let mut args = vec![kind, "ls", "-q", "--filter", &filter];
        if kind == "image" {
            args.push("-a");
        }
        assert_eq!(podman(&args).trim(), "", "{kind} left behind by {id}");
    }
}

/// The tools image by digest, from `ACCEPTANCE_TOOLS_IMAGE`, and the image ID Podman gives it.
/// A suite with addresses names its tools image by digest, and a digest can't move to another
/// build, so every address test runs the same image.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn pinned_tools() -> (String, String) {
    let pinned = env::var(TOOLS_VARIABLE).unwrap_or_default();
    assert!(
        pinned.starts_with(&format!("{TOOLS}@sha256:")),
        "set {TOOLS_VARIABLE} to {TOOLS}@ and the digest `podman image inspect --format \
         '{{{{.Digest}}}}' {TOOLS}` prints after building the Containerfile, not {pinned:?}"
    );
    let id = podman(&["image", "inspect", "--format", "{{.Id}}", "--", &pinned]);
    (pinned, id.trim().to_owned())
}

fn case<'a>(list: &'a Value, id: &str) -> &'a Value {
    list.as_array()
        .expect("a list of scenario results")
        .iter()
        .find(|case| case["id"] == id)
        .unwrap_or_else(|| panic!("no result for {id}"))
}

/// Checks each container's capabilities and restrictions. The setup container, whose name ends
/// in `-addresses`, adds and holds only `CAP_NET_ADMIN`, on a read-only root with no new
/// privileges and a 30-second limit. No other container adds a capability or holds one that
/// reaches network or mount configuration. Returns each container's role, in start order.
fn capabilities(inventory: &Value) -> Vec<String> {
    let mut roles = Vec::new();
    for entry in inventory.as_array().expect("an inventory") {
        let name = entry["container"].as_str().expect("a container name");
        let setup = name.ends_with("-addresses");
        let expected: &[&str] = if setup { &["CAP_NET_ADMIN"] } else { &[] };
        assert_eq!(entry["capabilities"], json!(expected), "{entry}");
        assert_eq!(entry["privileged"], json!(false), "{entry}");
        let effective = entry["effective"]
            .as_array()
            .expect("effective capabilities");
        if setup {
            assert_eq!(entry["effective"], json!(["CAP_NET_ADMIN"]), "{entry}");
            assert_eq!(entry["read_only"], json!(true), "{entry}");
            assert_eq!(entry["no_new_privileges"], json!(true), "{entry}");
            assert_eq!(entry["timeout"], json!(30), "{entry}");
        } else {
            for denied in ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"] {
                assert!(!effective.contains(&json!(denied)), "{entry}");
            }
        }
        roles.push(name.rsplit('-').next().expect("a role").to_owned());
    }
    roles
}

/// Asserts that each container the tools image runs, the holder, the setup container, the name
/// recorder, and the boundary probe, started from the image `id`.
fn ran_tools(inventory: &Value, id: &str) {
    let entries = inventory.as_array().expect("an inventory");
    for role in ["network", "addresses", "recorder", "boundary"] {
        let suffix = format!("-{role}");
        let entry = entries
            .iter()
            .find(|e| {
                e["container"]
                    .as_str()
                    .is_some_and(|n| n.ends_with(&suffix))
            })
            .unwrap_or_else(|| panic!("no {role} container: {inventory:#}"));
        assert_eq!(entry["image"], json!(id), "{entry}");
    }
}

/// Asserts the clients looked up the suite's host and got the recorder's loopback answer, and
/// that the boundary probe's own lookup isn't listed.
fn resolved_locally(report: &Value) {
    let destinations = report["destinations"].as_array().expect("destinations");
    assert!(
        destinations
            .iter()
            .any(|d| d["name"] == "status.sample.test" && d["answer"] == "127.0.0.1"),
        "{destinations:?}"
    );
    assert!(
        destinations.iter().all(|d| d["name"] != "example.com"),
        "the probe's lookup is not a client destination"
    );
}

#[test]
fn declared_address_reaches_the_product() {
    let (pinned, id) = pinned_tools();
    let tools = format!("tools = \"{pinned}\"");
    let scratch = scratch("added-suite");
    let suite = edited(
        &scratch,
        "addresses.toml",
        "added.toml",
        &[(&format!("tools = \"{TOOLS}\""), &tools)],
    );
    let added = check_with(&suite, "added", &["--control"]);
    let report = &added.report;
    assert!(added.status.success(), "{}", added.stderr);
    // The client reaches the product at each address the suite lists, so setup added every
    // address, not only the first.
    let link_local = LINK_LOCAL.map(|(scenario, _)| scenario);
    for scenario in ["product-answers"].iter().chain(&link_local) {
        let outcome = &case(&report["scenarios"], scenario)["outcome"];
        assert_eq!(outcome, "passed", "{scenario}: {report:#}");
    }
    // The trace ties each link-local case to the pack's case for that address.
    let pack: Value = serde_json::from_slice(
        &fs::read(fixture("addresses-pack.json")).expect("read the sample pack"),
    )
    .expect("the pack is JSON");
    for scenario in link_local {
        let expected = &pack["scenarios"]
            .as_array()
            .expect("pack scenarios")
            .iter()
            .find(|s| s["case"]["id"] == scenario)
            .unwrap_or_else(|| panic!("the pack has {scenario}"))["case"]["expected_result"];
        assert_eq!(
            &report["trace"][scenario]["expected_result"], expected,
            "{report:#}"
        );
    }
    assert_eq!(
        report["environment"]["addresses"],
        json!(["169.254.169.254/32", "169.254.170.2"])
    );
    // Address setup runs only on rootless Podman, which scopes the capability to the engine's
    // own user namespace.
    assert_eq!(report["environment"]["rootless"], json!(true), "{report:#}");
    // The report resolves the pinned tools image to its image ID, and every tools container
    // started from that ID.
    assert_eq!(report["images"][&pinned], json!(id), "{}", report["images"]);
    ran_tools(&report["inventory"], &id);
    // Adding the address leaves the boundary closed, and the recorder in the holder's namespace
    // still answers the suite's host.
    let external = &report["environment"]["boundary"]["observed"]["external"];
    for address in ["1.1.1.1", "2606:4700:4700::1111"] {
        let result = external[address].as_str().expect("an external result");
        assert!(result.contains("unreachable"), "{address}: {result}");
    }
    resolved_locally(report);
    // Only the check's own setup container gets the capability that adds the address, and a
    // holder owns the namespace so the address exists before the product starts.
    let roles = capabilities(&report["inventory"]);
    assert_eq!(roles[..3], ["network", "addresses", "product"], "{roles:?}");
    // The control product accepts and then closes every connection on the ready port, so the
    // call by name reaches it and records the closed connection, not a failed name lookup. The
    // control run adds the same addresses, where nothing listens, so each link-local call records
    // a failure because it is refused rather than unroutable. Its session follows the same rules
    // and runs the same tools image.
    let control = &report["control"];
    assert_eq!(
        control["environment"]["rootless"],
        json!(true),
        "{control:#}"
    );
    assert_eq!(
        control["environment"]["addresses"],
        json!(["169.254.169.254/32", "169.254.170.2"])
    );
    let closed = case(&control["scenarios"], "product-answers");
    assert_eq!(closed["outcome"], "failed", "{control:#}");
    let detail = closed["detail"].as_str().expect("a detail");
    assert!(
        ["RemoteDisconnected", "ECONNRESET"]
            .iter()
            .any(|code| detail.starts_with(&format!("http://status.sample.test:8080/: {code}:"))),
        "{detail}"
    );
    for (scenario, url) in LINK_LOCAL {
        let refused = case(&control["scenarios"], scenario);
        assert_eq!(refused["outcome"], "failed", "{control:#}");
        let detail = refused["detail"].as_str().expect("a detail");
        assert!(
            detail.starts_with(&format!("{url}: ECONNREFUSED:")),
            "{detail}"
        );
    }
    let roles = capabilities(&control["inventory"]);
    assert_eq!(roles[..3], ["network", "addresses", "product"], "{roles:?}");
    ran_tools(&control["inventory"], &id);
}

#[test]
fn undeclared_address_is_unreachable() {
    // The suite leaves out the addresses, and the product doesn't listen on them. It runs the
    // same pinned tools image as the other address tests.
    let (pinned, _) = pinned_tools();
    let tools = format!("tools = \"{pinned}\"");
    let scratch = scratch("undeclared-addresses-suite");
    let suite = edited(
        &scratch,
        "addresses.toml",
        "undeclared-addresses.toml",
        &[
            (&format!("tools = \"{TOOLS}\""), &tools),
            (DECLARED, ""),
            (LISTENED, "''']"),
        ],
    );
    let absent = check(&suite, "undeclared-addresses");
    let report = &absent.report;
    assert_eq!(absent.status.code(), Some(1), "{}", absent.stderr);
    // The product still answers by name on loopback, so the run reached the runner, and only the
    // calls to the undeclared addresses fail: no interface holds them, so they have no route.
    assert_eq!(
        case(&report["scenarios"], "product-answers")["outcome"],
        "passed",
        "{report:#}"
    );
    for (scenario, url) in LINK_LOCAL {
        let link_local = case(&report["scenarios"], scenario);
        assert_eq!(link_local["outcome"], "failed", "{report:#}");
        let detail = link_local["detail"].as_str().expect("a detail");
        assert!(
            detail.starts_with(&format!("{url}: ENETUNREACH:")),
            "{detail}"
        );
    }
    assert!(report["environment"].get("addresses").is_none(), "{report}");
    resolved_locally(report);
    let roles = capabilities(&report["inventory"]);
    assert!(
        !roles.iter().any(|r| r == "network" || r == "addresses"),
        "{roles:?}"
    );
}

#[test]
fn replay_reaches_a_declared_address() {
    // A service page's demonstrations replay in the product image in the run's namespace, so a
    // demonstration that calls a declared address reaches the product there, as a client does.
    let (pinned, id) = pinned_tools();
    let tools = format!("tools = \"{pinned}\"");
    let scratch = scratch("replayed-suite");
    let suite = edited(
        &scratch,
        "addresses.toml",
        "replayed.toml",
        &[(&format!("tools = \"{TOOLS}\""), &tools)],
    );
    let demonstrations = LINK_LOCAL.map(|(_, url)| {
        let call = format!("print(urllib.request.urlopen(\"{url}\").status)");
        format!("python3 -c 'import urllib.request; {call}'")
    });
    let plan = scratch.path("plan.json");
    let text = json!({"setup": [], "demonstrations": demonstrations}).to_string();
    fs::write(&plan, text).expect("write the plan");
    let plan = plan.to_str().expect("a UTF-8 scratch path");
    let replayed = check_with(&suite, "replayed", &["--replay", plan]);
    let report = &replayed.report;
    assert!(replayed.status.success(), "{}", replayed.stderr);
    assert_eq!(report["replayed"], json!(true), "{report:#}");
    let shown = report["demonstrations"].as_array().expect("a transcript");
    assert_eq!(shown.len(), demonstrations.len(), "{report:#}");
    for (entry, command) in shown.iter().zip(&demonstrations) {
        assert_eq!(entry["command"], json!(command), "{report:#}");
        assert_eq!(entry["status"], json!(0), "{report:#}");
        let printed = entry["output"].as_str().expect("the command's output");
        assert_eq!(printed.trim(), "200", "{report:#}");
    }
    assert_eq!(
        report["environment"]["addresses"],
        json!(["169.254.169.254/32", "169.254.170.2"])
    );
    assert_eq!(report["environment"]["rootless"], json!(true), "{report:#}");
    // The replay starts the product as a client run does: the holder owns the namespace, and
    // only the setup container adds a capability. The demonstrations run last.
    let roles = capabilities(&report["inventory"]);
    assert_eq!(roles[..3], ["network", "addresses", "product"], "{roles:?}");
    assert_eq!(roles.last().map(String::as_str), Some("demonstrations"));
    ran_tools(&report["inventory"], &id);
}

/// A harness run for a test that starts resources of its own. The run reserves and labels each
/// resource before it exists. `finish` removes them all and fails the test if the cleanup
/// fails; when a test fails before it finishes the run, dropping the run removes them instead.
/// Either way, other runs' resources stay.
struct Owned(Option<String>);

impl Owned {
    fn start() -> Self {
        Self(Some(xtask(&["start"])))
    }

    fn id(&self) -> &str {
        self.0.as_deref().expect("the run isn't finished")
    }

    /// Reserves a container for `role` and returns its name and the `podman run` arguments
    /// that name and label it.
    fn reserve(&self, role: &str) -> (String, Vec<String>) {
        let name = xtask(&["reserve", self.id(), "container", role]);
        let args = vec![
            "--name".to_owned(),
            name.clone(),
            "--label".to_owned(),
            format!("{LABEL}={}", self.id()),
        ];
        (name, args)
    }

    /// Removes everything the run owns, and fails the test if the cleanup fails.
    fn finish(mut self) {
        let id = self.0.take().expect("the run isn't finished");
        xtask(&["cleanup", &id]);
    }
}

impl Drop for Owned {
    /// Removes the run's resources after a test failed before it finished the run. The test
    /// already reports its own failure, so a cleanup failure here has nowhere to go.
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            let _ = Command::new("cargo")
                .args(["xtask", "run", "cleanup", &id, "--runtime", "podman"])
                .current_dir(root())
                .status();
        }
    }
}

/// The loopback interface's addresses in the namespace `network` names, as `ip` lists them,
/// from a container reserved in `run` for `role`.
fn loopback(run: &Owned, role: &str, network: &str, image: &str) -> String {
    let (_, owned) = run.reserve(role);
    let mut args = vec!["run", "--pull=never", "--network", network];
    args.extend(owned.iter().map(String::as_str));
    args.extend([
        "--entrypoint",
        "/usr/sbin/ip",
        image,
        "-o",
        "address",
        "show",
        "dev",
        "lo",
    ]);
    podman(&args)
}

#[test]
fn setup_refuses_any_other_address_and_adds_nothing() {
    // The setup mode checks every argument before it adds the first, so a valid address before
    // a refused one leaves the loopback interface as it was. Each call runs in a holder's
    // namespace with the capability and restrictions the check gives the setup container, and
    // like the check it runs only on rootless Podman, so a regression that lets an address
    // through changes only that namespace, and the test sees it. The run harness reserves,
    // labels, and removes every container the test starts, as it does for the check's own.
    assert_eq!(
        podman(&["info", "--format", "{{.Host.Security.Rootless}}"]).trim(),
        "true",
        "this test gives a container NET_ADMIN, which only rootless Podman keeps inside the \
         user's namespace"
    );
    let (_, image) = pinned_tools();
    let run = Owned::start();
    let (holder, owned) = run.reserve("holder");
    let mut args = vec!["run", "-d", "--pull=never", "--network", "none"];
    args.extend(owned.iter().map(String::as_str));
    args.extend([
        "--entrypoint",
        "/usr/local/bin/acceptance-tools",
        &image,
        "hold",
    ]);
    podman(&args);
    let network = format!("container:{holder}");
    let before = loopback(&run, "loopback-before", &network, &image);
    assert!(before.contains("127.0.0.1"), "{before}");
    let refused = [
        "1.1.1.1",
        "127.0.0.2",
        "169.254.169.254/24",
        "fe80::1",
        "169.254.169.254;id",
        "dev",
    ];
    // Each refused address after a valid one, and an empty list, exits 2 and adds nothing.
    let calls = refused
        .iter()
        .map(|address| vec!["169.254.169.254", *address])
        .chain([Vec::new()]);
    for (index, addresses) in calls.enumerate() {
        let (_, owned) = run.reserve(&format!("setup-{index}"));
        let output = Command::new("podman")
            .args(["run", "--pull=never", "--network", &network])
            .args(&owned)
            .args(["--cap-drop", "all", "--cap-add", "NET_ADMIN"])
            .args(["--security-opt", "no-new-privileges", "--read-only"])
            .args(["--timeout", "30"])
            .args(["--entrypoint", "/usr/local/bin/acceptance-tools"])
            .args([image.as_str(), "addresses"])
            .args(&addresses)
            .output()
            .expect("start podman");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{addresses:?}: {stderr}");
        if let Some(address) = addresses.get(1) {
            assert!(
                stderr.contains(&format!(
                    "address {address} is not a single link-local IPv4 address in 169.254.0.0/16"
                )),
                "{address}: {stderr}"
            );
        }
    }
    assert_eq!(
        loopback(&run, "loopback-after", &network, &image),
        before,
        "the refused calls change nothing on loopback"
    );
    run.finish();
}
