//! Run the acceptance check against sample suites in Podman.

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::env;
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

mod support;

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
const LABEL: &str = "org.azure.double.run";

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

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scratch(name: &str) -> PathBuf {
    env::temp_dir().join(format!("acceptance-{}-{name}", std::process::id()))
}

/// Writes a copy of a fixture suite with each `(from, to)` replacement applied once. The copy
/// names the fixture's specification pack by its full path, since it lives in another directory.
fn edited(name: &str, copy: &str, edits: &[(&str, &str)]) -> PathBuf {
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
    let path = scratch(copy);
    fs::write(&path, text).expect("write the edited suite");
    path
}

/// The check on `suite`, writing `report`, with Podman's default capabilities whatever the
/// engine host's settings give its containers.
fn command(suite: &Path, report: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command
        .args(["--image", IMAGE, "--suite"])
        .arg(suite)
        .arg("--report")
        .arg(report)
        .env("CONTAINERS_CONF_OVERRIDE", support::defaults());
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
    let report = scratch(&format!("{name}.json"));
    let output = command(suite, &report)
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
    let unready = check(
        &edited(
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
    let socket = check(
        &edited(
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
    let declared = check(
        &edited(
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
    ] {
        assert_eq!(counts.report[field], value, "{field}");
    }
    assert_eq!(counts.report["accepted"], false);
    assert!(
        counts
            .stderr
            .contains("required 4: passed 1, failed 0, skipped 1, errors 1, missing 1, excluded 1"),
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
    let absent = check(
        &edited(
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
    id: String,
    resources: Vec<(&'static str, String)>,
}

impl Sentinel {
    fn new() -> Self {
        let id = xtask(&["start"]);
        let mut sentinel = Self {
            id: id.clone(),
            resources: Vec::new(),
        };
        for kind in ["network", "volume"] {
            let name = xtask(&["create", &id, kind, "sentinel"]);
            sentinel.resources.push((kind, name));
        }
        let name = xtask(&["reserve", &id, "container", "sentinel"]);
        let label = format!("{LABEL}={id}");
        podman(&[
            "run",
            "-d",
            "--pull=never",
            "--network",
            "none",
            "--label",
            &label,
            "--name",
            &name,
            IMAGE,
            "sleep",
            "infinity",
        ]);
        sentinel.resources.push(("container", name));
        sentinel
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

impl Drop for Sentinel {
    fn drop(&mut self) {
        let _ = Command::new("cargo")
            .args(["xtask", "run", "cleanup", &self.id, "--runtime", "podman"])
            .current_dir(root())
            .status();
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

struct Running {
    child: Child,
    id: String,
    log: JoinHandle<String>,
    report: PathBuf,
}

fn spawn(suite: &Path, name: &str) -> Running {
    let report = scratch(&format!("{name}.json"));
    let mut child = command(suite, &report)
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
    let id = receiver
        .recv_timeout(Duration::from_secs(300))
        .expect("the check prints its run ID");
    Running {
        child,
        id,
        log,
        report,
    }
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
    let suite = edited(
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
    for run in runs {
        let Running {
            mut child,
            id,
            log,
            report,
        } = run;
        let status = child.wait().unwrap();
        let log = log.join().unwrap();
        writeln!(io::stdout().lock(), "=== run {id}: {status}\n{log}").unwrap();
        assert!(status.success(), "{log}");
        let report = read_report(&report, &log);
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
    let conflict = TcpListener::bind(address).unwrap_err();
    assert_eq!(conflict.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(listener.local_addr().unwrap(), address);
    assert_eq!(host_settings(), settings);
}
