//! Scratch space for the paths a product image declares as volumes: the check gives each one a
//! memory-backed mount of its own and accepts exactly those, so no volume outlives the run, and
//! it still refuses a host path, a named volume, or any other mount.
//!
//! The check reaches Podman and cargo through `PATH`. Linked onto `PATH` under either name, this
//! test binary stands in for it, so one plain test harness plays both parts:
//!
//! - As `podman`, it keeps each container's record in a state folder, as Podman 5.8 shows it:
//!   a path the image declares as a volume gets an anonymous volume, which the state folder
//!   keeps until it's removed, unless the run gives that path a mount of its own; a
//!   `--mount type=tmpfs` mount appears in the record's `HostConfig.Tmpfs` and not in `Mounts`,
//!   at its destination cleaned as Podman cleans it, and a second mount there is refused;
//!   and `-v` or `--volume` mounts appear in `Mounts`. `STAND_IN_ADD` adds one more mount to the
//!   product's record, as an engine configured to add it would. Each runner reports
//!   `product-answers` passed, or failed against the control product.
//! - As `cargo`, it plays `cargo xtask run` with run IDs from a counter, and its cleanup removes
//!   the run's containers and leaves their volumes, as `podman container rm --force` does. It
//!   passes every other command, such as the pack validator, to the real cargo.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]

#[path = "../../../../runner/tests/shared/harness.rs"]
mod harness;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::{Value, json};

/// The released client image the runner uses.
const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
/// A product image that declares `VOLUME /data`, as the pinned Azurite image does.
const VOLUME_IMAGE: &str = "localhost/acceptance-volume-fixture";
/// A product image that declares the same volume spelled `/data/`, as a Containerfile may.
const TRAILING_IMAGE: &str = "localhost/acceptance-trailing-volume-fixture";
/// The tools program, as the tools image holds it.
const TOOLS: &str = "/usr/local/bin/acceptance-tools";
/// The capabilities Podman's defaults give a container.
const DEFAULT_CAPABILITIES: [&str; 11] = [
    "CAP_CHOWN",
    "CAP_DAC_OVERRIDE",
    "CAP_FOWNER",
    "CAP_FSETID",
    "CAP_KILL",
    "CAP_NET_BIND_SERVICE",
    "CAP_SETFCAP",
    "CAP_SETGID",
    "CAP_SETPCAP",
    "CAP_SETUID",
    "CAP_SYS_CHROOT",
];

const TESTS: &[harness::Test] = &[
    (
        "a_declared_volume_gets_scratch_space_and_leaves_no_volume",
        a_declared_volume_gets_scratch_space_and_leaves_no_volume,
    ),
    (
        "a_declared_path_gets_scratch_space_at_its_clean_form",
        a_declared_path_gets_scratch_space_at_its_clean_form,
    ),
    (
        "a_host_path_mount_is_still_refused",
        a_host_path_mount_is_still_refused,
    ),
    (
        "a_named_volume_or_another_mount_is_still_refused",
        a_named_volume_or_another_mount_is_still_refused,
    ),
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let executable = env::current_exe().expect("the test binary has a path");
    match executable.file_stem().and_then(|stem| stem.to_str()) {
        Some("podman") => podman(&args),
        Some("cargo") => cargo(&args),
        _ => harness::main(TESTS, &args),
    }
}

/// The folder in which the stand-ins keep the containers, volumes, and run counter.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn state() -> PathBuf {
    PathBuf::from(env::var_os("STAND_IN_STATE").expect("the test names the state folder"))
}

/// Writes `text` and a line end to standard output and exits 0.
fn answer(text: &str) -> ExitCode {
    writeln!(io::stdout().lock(), "{text}").expect("write the answer");
    ExitCode::SUCCESS
}

/// Writes `message` to standard error and exits 125, as Podman does for a usage error.
fn refuse(message: &str) -> ExitCode {
    writeln!(io::stderr().lock(), "stand-in: {message}").expect("write the refusal");
    ExitCode::from(125)
}

/// An image ID the stand-in can read back: the reference in hexadecimal.
fn image_id(reference: &str) -> String {
    reference.bytes().fold(String::new(), |mut id, byte| {
        write!(id, "{byte:02x}").expect("write to a string");
        id
    })
}

/// The reference an ID from [`image_id`] stands for.
fn reference(id: &str) -> String {
    let bytes = (0..id.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&id[i..i + 2], 16).expect("an ID the stand-in gave"))
        .collect();
    String::from_utf8(bytes).expect("an ID the stand-in gave")
}

/// The volumes an image declares, as `.Config.Volumes` shows them.
fn declared(reference: &str) -> Value {
    match reference {
        VOLUME_IMAGE => json!({"/data": {}}),
        TRAILING_IMAGE => json!({"/data/": {}}),
        _ => Value::Null,
    }
}

/// `path` as Podman cleans a mount's destination and an image's volume path, with Go's
/// `path.Clean`: repeated slashes collapse, `.` goes, `..` removes the name before it, and no
/// trailing slash remains.
fn clean(path: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    format!("/{}", names.join("/"))
}

/// The stand-in `podman`.
fn podman(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let containers = state().join("containers");
    match args.as_slice() {
        ["--version"] => answer("podman version 5.8.11"),
        ["image", "inspect", "--format", format, image] => match *format {
            "{{.Id}}" => answer(&image_id(image)),
            "{{json .Config.Volumes}}" => answer(&declared(&reference(image)).to_string()),
            _ => refuse(&format!("no image format {format}")),
        },
        ["run", rest @ ..] => run(rest),
        ["container", "inspect", name] => match fs::read_to_string(containers.join(name)) {
            Ok(text) => {
                let saved: Value = serde_json::from_str(&text).expect("a saved record");
                answer(&json!([saved["record"]]).to_string())
            }
            Err(_) => refuse(&format!("no such container {name}")),
        },
        ["wait", _] => answer("0"),
        ["logs", _] => ExitCode::SUCCESS,
        ["cp", source, destination] => {
            let (name, _) = source.split_once(':').expect("a container path");
            let prefix = name.rsplit_once('-').expect("a run's container name").0;
            let product = fs::read_to_string(containers.join(format!("{prefix}-product")))
                .expect("the run's product");
            let product: Value = serde_json::from_str(&product).expect("a saved record");
            let control = product["command"]
                .as_array()
                .expect("a saved command")
                .iter()
                .any(|arg| arg == "control");
            let case = if control {
                json!({"id": "product-answers", "outcome": "failed",
                    "detail": "the control product closed the connection"})
            } else {
                json!({"id": "product-answers", "outcome": "passed"})
            };
            let results = json!({"cases": [case]}).to_string();
            fs::write(destination, results).expect("write the results");
            ExitCode::SUCCESS
        }
        _ => refuse(&format!("no command {args:?}")),
    }
}

/// Starts a container: records what Podman would show for it, prints what its command prints,
/// and keeps an anonymous volume for each declared path the run gives no mount of its own.
fn run(args: &[&str]) -> ExitCode {
    let mut name = "";
    let mut detached = false;
    let mut entrypoint = false;
    let mut env = vec![Value::from("PATH=/usr/bin")];
    let mut mounts = Vec::new();
    let mut binds = Vec::new();
    let mut tmpfs = serde_json::Map::new();
    let mut rest = args.iter().copied();
    let image = loop {
        let Some(arg) = rest.next() else {
            return refuse("run names no image");
        };
        match arg {
            "--pull=never" | "--no-hosts" | "--http-proxy=false" | "--read-only" => {}
            "-d" => detached = true,
            "--stop-timeout" | "--network" | "--label" | "--timeout" | "--cap-drop"
            | "--cap-add" | "--security-opt" => {
                rest.next();
            }
            "--name" => name = rest.next().unwrap_or_default(),
            "--env" => env.push(Value::from(rest.next().unwrap_or_default())),
            "--entrypoint" => {
                rest.next();
                entrypoint = true;
            }
            "--mount" => {
                let options = rest.next().unwrap_or_default();
                let Some(destination) = options
                    .strip_prefix("type=tmpfs,destination=")
                    .filter(|d| !d.contains(','))
                else {
                    return refuse(&format!("no mount {options}"));
                };
                let destination = clean(destination);
                if tmpfs.contains_key(&destination) {
                    return refuse(&format!("duplicate mount destination {destination}"));
                }
                tmpfs.insert(destination, json!("rprivate,nosuid,nodev,tmpcopyup"));
            }
            "-v" | "--volume" => {
                let spec = rest.next().unwrap_or_default();
                let (source, destination) = spec.split_once(':').expect("SOURCE:DESTINATION");
                mounts.push(mount(source, destination));
                binds.push(json!(format!("{source}:{destination}:rprivate,rw,rbind")));
            }
            other if other.starts_with('-') => return refuse(&format!("no option {other}")),
            image => break image,
        }
    };
    let command: Vec<&str> = rest.collect();
    if name.ends_with("-product") && command.first() != Some(&TOOLS) {
        added(&mut mounts, &mut tmpfs);
    }
    let covered =
        |path: &str| tmpfs.contains_key(path) || mounts.iter().any(|m| m["Destination"] == path);
    let image_reference = reference(image);
    let declared = declared(&image_reference);
    let paths: Vec<String> = declared
        .as_object()
        .into_iter()
        .flat_map(|paths| paths.keys().map(|path| clean(path)))
        .filter(|path| !covered(path))
        .collect();
    for path in paths {
        let volume = image_id(&format!("{name}{path}"));
        fs::write(state().join("volumes").join(&volume), "").expect("keep the volume");
        let source = format!("/home/user/.local/share/containers/storage/volumes/{volume}/_data");
        mounts.push(json!({"Type": "volume", "Name": volume, "Source": source,
            "Destination": path, "Driver": "local", "RW": true}));
        binds.push(json!(format!("{volume}:{path}:rprivate,rw,rbind")));
    }
    let record = json!({
        "Name": name,
        "Image": image,
        "Config": {"Env": env},
        "HostConfig": {"CapAdd": [], "Privileged": false, "Tmpfs": tmpfs, "Binds": binds},
        "EffectiveCaps": DEFAULT_CAPABILITIES,
        "Mounts": mounts,
    });
    let saved = json!({"record": record, "command": command}).to_string();
    fs::write(state().join("containers").join(name), saved).expect("save the record");
    if detached {
        answer(&image_id(name))
    } else if command.first() == Some(&TOOLS) {
        answer(r#"{"findings": [], "observed": {}}"#)
    } else if entrypoint {
        answer("3.12.16")
    } else {
        ExitCode::SUCCESS
    }
}

/// The record of a `-v SOURCE:DESTINATION` mount: a host path when the source is a path, and a
/// named volume otherwise.
fn mount(source: &str, destination: &str) -> Value {
    if source.starts_with('/') {
        json!({"Type": "bind", "Source": source, "Destination": destination, "RW": true})
    } else {
        json!({"Type": "volume", "Name": source, "Destination": destination, "Driver": "local",
            "RW": true})
    }
}

/// Adds the mount `STAND_IN_ADD` names to the product's record: `bind SOURCE DESTINATION`,
/// `volume NAME DESTINATION`, or `tmpfs - DESTINATION`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn added(mounts: &mut Vec<Value>, tmpfs: &mut serde_json::Map<String, Value>) {
    let Ok(spec) = env::var("STAND_IN_ADD") else {
        return;
    };
    match spec.split(' ').collect::<Vec<_>>().as_slice() {
        ["bind" | "volume", source, destination] => mounts.push(mount(source, destination)),
        ["tmpfs", _, destination] => {
            tmpfs.insert((*destination).to_owned(), json!("rw"));
        }
        _ => panic!("no mount {spec}"),
    }
}

/// The stand-in `cargo`: plays `cargo xtask run` and passes anything else to the real cargo in
/// the workspace.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn cargo(args: &[String]) -> ExitCode {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["xtask", "run", "start", ..] => {
            let counter = state().join("runs");
            let count = fs::read_to_string(&counter).map_or(0, |n| n.trim().parse().unwrap());
            fs::write(&counter, (count + 1).to_string()).expect("count the run");
            answer(&format!("{:016x}", count + 1))
        }
        ["xtask", "run", "reserve", id, "container", role, ..] => {
            answer(&format!("double-{id}-{role}"))
        }
        ["xtask", "run", "create", id, "directory", role, ..] => {
            let cwd = env::current_dir().expect("a current directory");
            let folder = cwd.join("target/hermetic").join(id).join(role);
            fs::create_dir_all(folder).expect("create the run's directory");
            answer(role)
        }
        ["xtask", "run", "cleanup", id, ..] => {
            let containers = state().join("containers");
            let prefix = format!("double-{id}-");
            for entry in fs::read_dir(&containers).expect("list the containers") {
                let entry = entry.expect("a container");
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    fs::remove_file(entry.path()).expect("remove the container");
                }
            }
            ExitCode::SUCCESS
        }
        ["xtask", ..] => refuse(&format!("no xtask command {words:?}")),
        _ => {
            let path = env::var_os("STAND_IN_PATH").expect("the test keeps the real PATH");
            let workspace = env::var_os("STAND_IN_WORKSPACE").expect("the test names the crate");
            let status = Command::new("cargo")
                .args(args)
                .env("PATH", path)
                .current_dir(workspace)
                .status()
                .expect("start cargo");
            ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
        }
    }
}

/// A test's own folder, with the stand-ins on its `PATH` and their state beside it. Removed
/// when the test ends, whether it passes or not.
struct Folder {
    root: PathBuf,
    bin: PathBuf,
}

/// What a check in a [`Folder`] did: its exit status, its standard error, and its report.
struct Checked {
    status: Option<i32>,
    stderr: String,
    report: Value,
}

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("scratch-{}-{test}", std::process::id());
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&name);
        let _ = fs::remove_dir_all(&root);
        // The run harness keeps the run's directories under the worktree that holds the
        // current directory, which the check finds by its `.git`.
        for folder in [".git", "state/containers", "state/volumes"] {
            fs::create_dir_all(root.join(folder)).expect("create the test folder");
        }
        // The temporary folder can be on another file system, so the stand-ins are linked
        // beside the built test binary, as a folder of their own.
        let executable = env::current_exe().expect("the test binary has a path");
        let bin = executable.with_file_name(&name);
        let _ = fs::remove_dir_all(&bin);
        fs::create_dir(&bin).expect("create the stand-in folder");
        for program in ["podman", "cargo"] {
            let link = bin.join(format!("{program}{}", env::consts::EXE_SUFFIX));
            fs::hard_link(&executable, link).expect("link the stand-in");
        }
        Self { root, bin }
    }

    /// Writes a suite with a runner whose one required scenario calls the product, and the
    /// sample pack.
    fn suite(&self) -> PathBuf {
        let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pass-pack.json");
        let text = format!(
            r#"name = "scratch"
version = "1"
pack = '{}'
tools = "localhost/acceptance-check-tools"
required = ["product-answers"]

[product]
ready = 10000

[[client]]
name = "runner"
image = "{IMAGE}"
results = "/tmp/results.json"
versions = {{ python = "3.12.16" }}
version_command = ["python3", "--version"]
args = ["python3", "run.py"]
"#,
            pack.display()
        );
        let path = self.root.join("suite.toml");
        fs::write(&path, text).expect("write the suite");
        path
    }

    /// The anonymous volumes Podman keeps after the check.
    fn volumes(&self) -> Vec<String> {
        fs::read_dir(self.root.join("state/volumes"))
            .expect("list the volumes")
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// Runs the check with `--control` on `image` with the stand-ins first on `PATH`, and with
    /// `add` as the mount the engine adds to the product, if any.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn check(&self, image: &str, add: Option<&str>) -> Checked {
        let suite = self.suite();
        let report = self.root.join("report.json");
        let path = env::var_os("PATH").unwrap_or_default();
        let stand_ins = std::iter::once(self.bin.clone()).chain(env::split_paths(&path));
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command
            .args(["--image", image, "--suite"])
            .arg(&suite)
            .arg("--report")
            .arg(&report)
            .arg("--control")
            .current_dir(&self.root)
            .env("PATH", env::join_paths(stand_ins).expect("join PATH"))
            .env("STAND_IN_PATH", &path)
            .env("STAND_IN_STATE", self.root.join("state"))
            .env("STAND_IN_WORKSPACE", env!("CARGO_MANIFEST_DIR"))
            .env_remove("STAND_IN_ADD");
        if let Some(add) = add {
            command.env("STAND_IN_ADD", add);
        }
        let output = command.output().expect("start the acceptance check");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let report = fs::read(&report).unwrap_or_else(|e| panic!("no report: {e}\n{stderr}"));
        Checked {
            status: output.status.code(),
            stderr,
            report: serde_json::from_slice(&report).expect("the report is JSON"),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
        let _ = fs::remove_dir_all(&self.bin);
    }
}

/// The inventory entry of the run's product.
fn product(checked: &Checked) -> &Value {
    let run = checked.report["run"]
        .as_str()
        .expect("the report names the run");
    let name = format!("double-{run}-product");
    checked.report["inventory"]
        .as_array()
        .expect("the report lists the inventory")
        .iter()
        .find(|entry| entry["container"] == name.as_str())
        .unwrap_or_else(|| panic!("no product entry: {:#}", checked.report))
}

fn a_declared_volume_gets_scratch_space_and_leaves_no_volume() {
    // The product image declares /data, as the pinned Azurite image does. The check gives that
    // path scratch space of its own, accepts it, runs the control, and leaves no volume behind.
    let folder = Folder::new("declared");
    let checked = folder.check(VOLUME_IMAGE, None);
    assert_eq!(checked.status, Some(0), "{}", checked.stderr);
    assert_eq!(checked.report["accepted"], true, "{:#}", checked.report);
    assert_eq!(checked.report["reasons"], json!([]));
    assert_eq!(product(&checked)["mounts"], json!(["/data"]));
    assert_eq!(
        checked.report["control"]["scenarios"][0]["outcome"], "failed",
        "the control ran: {:#}",
        checked.report
    );
    assert_eq!(folder.volumes(), Vec::<String>::new(), "no volume remains");
}

fn a_declared_path_gets_scratch_space_at_its_clean_form() {
    // The product image declares /data/. Podman cleans the mount's destination and lists the
    // mount at /data, so the check gives the path one mount there, accepts it, and leaves no
    // volume behind.
    let folder = Folder::new("clean");
    let checked = folder.check(TRAILING_IMAGE, None);
    assert_eq!(checked.status, Some(0), "{}", checked.stderr);
    assert_eq!(checked.report["accepted"], true, "{:#}", checked.report);
    assert_eq!(checked.report["reasons"], json!([]));
    assert_eq!(product(&checked)["mounts"], json!(["/data"]));
    assert_eq!(folder.volumes(), Vec::<String>::new(), "no volume remains");
}

fn a_host_path_mount_is_still_refused() {
    // A host path mounted at the declared path itself is refused, and so is one elsewhere.
    let folder = Folder::new("bind");
    for destination in ["/data", "/host"] {
        let checked = folder.check(VOLUME_IMAGE, Some(&format!("bind /tmp {destination}")));
        assert_eq!(checked.status, Some(1), "{}", checked.stderr);
        let run = checked.report["run"].as_str().unwrap();
        assert_eq!(
            checked.report["reasons"],
            json!([format!("double-{run}-product mounts {destination}")]),
            "{:#}",
            checked.report
        );
        assert!(checked.report.get("control").is_none(), "no control runs");
    }
}

fn a_named_volume_or_another_mount_is_still_refused() {
    // A named volume persists, and scratch space at a path the image doesn't declare isn't the
    // check's own, so each is refused, on an image that declares a volume or none.
    let folder = Folder::new("named");
    for image in [VOLUME_IMAGE, IMAGE] {
        for (add, destination) in [
            ("volume cache /data", "/data"),
            ("volume cache /cache", "/cache"),
            ("tmpfs - /scratch", "/scratch"),
        ] {
            let checked = folder.check(image, Some(add));
            assert_eq!(checked.status, Some(1), "{add}: {}", checked.stderr);
            let run = checked.report["run"].as_str().unwrap();
            assert_eq!(
                checked.report["reasons"],
                json!([format!("double-{run}-product mounts {destination}")]),
                "{image} {add}: {:#}",
                checked.report
            );
        }
    }
    // A product image that declares no volume gets no scratch space and keeps no mount.
    let checked = folder.check(IMAGE, None);
    assert_eq!(checked.status, Some(0), "{}", checked.stderr);
    assert_eq!(product(&checked)["mounts"], json!([]));
}
