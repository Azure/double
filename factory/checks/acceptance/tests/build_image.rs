//! With `--build-image`, the check runs its own cargo commands, the pack validator and the run
//! harness, in a build image it provisions, rather than with the host's cargo, and removes
//! what it created when it returns.
//!
//! This test binary also serves as the stand-ins. Copied as `podman`, it records each command
//! in the log the test names, answers `info` as the engine `BUILD_IMAGE_TEST_ENGINE` describes,
//! serves a socket for `system service` unless `BUILD_IMAGE_TEST_SERVICE` is `broken`, and runs
//! the pack validator a container would run with the cargo that built this test, so the trace
//! reads real rows. The run harness's `start` fails, which ends the check before any product
//! starts. With `BUILD_IMAGE_TEST_SCRIPTS` set, it runs each `provision.sh` step it is given
//! with bash in a stand-in container, where stand-ins for every tool that reaches a network
//! record the source they would reach. It keeps the label of each container, image, and volume
//! the check creates in the folder `BUILD_IMAGE_TEST_STATE` names, and answers `exists`,
//! `inspect`, and `rm` from it, with the owner `BUILD_IMAGE_TEST_OWNER` names in place of each
//! label when that is set. Its `image inspect` fails for [`ABSENT`], reports the layers
//! `BUILD_IMAGE_TEST_LAYERS` names, and the labels `BUILD_IMAGE_TEST_LABELS` names, for any other
//! local toolchain image, and knows only the base image `BUILD_IMAGE_TEST_PINS` names, and the
//! toolchain image's `rustc` reports the version it names. Copied as `cargo`
//! ahead of every other directory on `PATH`, it records that the host's cargo ran and fails.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              test and stand-ins fail by panicking, as libtest tests do."
)]

use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// A test's name and body.
type Test = (&'static str, fn(&StandIns));

/// Where the stand-ins record their commands, one JSON array of arguments per line.
const LOG: &str = "BUILD_IMAGE_TEST_LOG";
/// `remote`, or `local:PATH` for a local engine whose default socket is at `PATH`.
const ENGINE: &str = "BUILD_IMAGE_TEST_ENGINE";
/// `broken` makes the stand-in engine service exit at once.
const SERVICE: &str = "BUILD_IMAGE_TEST_SERVICE";
/// The socket a remote stand-in engine reports.
const REMOTE: &str = "/run/user/1000/podman/podman.sock";
/// What the harness's `start` prints when the stand-in engine refuses it.
const REFUSED: &str = "the stand-in engine starts no harness run";
/// What the broken stand-in service prints.
const BROKEN: &str = "the stand-in service can't listen";
/// The variable that names the toolchain image.
const TOOLCHAIN: &str = "DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE";
/// The toolchain image the tests name.
const STAND_IN_IMAGE: &str = "localhost/stand-in-toolchain:1";
/// An image the stand-in engine doesn't have.
const ABSENT: &str = "localhost/absent-toolchain:1";
/// The stand-in container's folder, where the provisioning steps run.
const SCRIPTS: &str = "BUILD_IMAGE_TEST_SCRIPTS";
/// The bash that runs the provisioning steps.
const BASH: &str = "BUILD_IMAGE_TEST_BASH";
/// The crate source the configured Cargo settings name.
const CONFIGURED: &str = "packages.example.test";
/// What the stand-in for the image's package manager records.
const OS_REPOSITORY: &str = "the image's package repository";
/// Where the stand-in engine keeps the labels of the resources the check created.
const STATE: &str = "BUILD_IMAGE_TEST_STATE";
/// The run ID the stand-in engine reports in every resource's label in place of its own.
const OWNER: &str = "BUILD_IMAGE_TEST_OWNER";
/// The base image the stand-in engine has and the version the toolchain image's `rustc` reports,
/// tab-separated.
const PINS: &str = "BUILD_IMAGE_TEST_PINS";
/// The toolchain image's layers, comma-separated, in place of [`BASE_LAYERS`] and one more.
const LAYERS: &str = "BUILD_IMAGE_TEST_LAYERS";
/// The base image and toolchain, tab-separated, that the toolchain image's labels claim; unset,
/// it has no labels.
const LABELS: &str = "BUILD_IMAGE_TEST_LABELS";
/// The layers of the base image the stand-in engine has.
const BASE_LAYERS: [&str; 2] = ["sha256:base-1", "sha256:base-2"];
/// The label that marks each engine resource with the check's run ID.
const LABEL: &str = "org.azure.double.acceptance";

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let exe = env::current_exe().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    match exe.file_stem().and_then(|stem| stem.to_str()) {
        Some("podman") => return podman(&args),
        Some("cargo") => {
            record(&[vec!["host-cargo".to_owned()], args].concat());
            return ExitCode::from(1);
        }
        _ => {}
    }
    let stand_ins = StandIns::new();
    let mut tests: Vec<Test> = vec![
        (
            "cargo_commands_run_in_the_provisioned_image",
            cargo_commands_run_in_the_provisioned_image,
        ),
        (
            "a_local_engine_without_a_socket_gets_a_service",
            a_local_engine_without_a_socket_gets_a_service,
        ),
        (
            "a_service_that_cannot_start_fails_the_check",
            a_service_that_cannot_start_fails_the_check,
        ),
        (
            "provisioning_reads_the_configured_package_source",
            provisioning_reads_the_configured_package_source,
        ),
        (
            "provisioning_needs_a_local_toolchain_image",
            provisioning_needs_a_local_toolchain_image,
        ),
        (
            "provisioning_reaches_only_the_configured_sources",
            provisioning_reaches_only_the_configured_sources,
        ),
        (
            "the_engine_client_installs_from_the_input_cache",
            the_engine_client_installs_from_the_input_cache,
        ),
        (
            "a_client_never_removes_another_clients_resources",
            a_client_never_removes_another_clients_resources,
        ),
        (
            "redirected_run_storage_is_rejected",
            redirected_run_storage_is_rejected,
        ),
        (
            "the_committed_pins_are_checked_not_the_worktree",
            the_committed_pins_are_checked_not_the_worktree,
        ),
        (
            "the_image_tag_follows_the_provisioning_inputs",
            the_image_tag_follows_the_provisioning_inputs,
        ),
        (
            "an_unlabelled_image_with_the_pinned_facts_is_accepted",
            an_unlabelled_image_with_the_pinned_facts_is_accepted,
        ),
        (
            "a_labelled_image_on_another_base_is_rejected",
            a_labelled_image_on_another_base_is_rejected,
        ),
        (
            "a_labelled_image_with_another_rustc_is_rejected",
            a_labelled_image_with_another_rustc_is_rejected,
        ),
        (
            "a_missing_base_image_fails_with_its_name",
            a_missing_base_image_fails_with_its_name,
        ),
        (
            "the_provisioning_log_keeps_each_steps_output",
            the_provisioning_log_keeps_each_steps_output,
        ),
    ];
    tests.extend(unix_only());
    let mut failed = Vec::new();
    for (name, test) in tests {
        if panic::catch_unwind(AssertUnwindSafe(|| test(&stand_ins))).is_ok() {
            println!("test {name} ... ok");
        } else {
            println!("test {name} ... FAILED");
            failed.push(name);
        }
    }
    let _ = fs::remove_dir_all(&stand_ins.dir);
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        println!("failed: {failed:?}");
        ExitCode::FAILURE
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn record(args: &[String]) {
    let log = PathBuf::from(env::var_os(LOG).unwrap());
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    writeln!(file, "{}", serde_json::to_string(args).unwrap()).unwrap();
}

/// The stand-in engine.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn podman(args: &[String]) -> ExitCode {
    record(args);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["info", ..] => {
            let engine = env::var(ENGINE).unwrap();
            match engine.strip_prefix("local:") {
                Some(path) => println!("false {path}"),
                None => println!("true {REMOTE}"),
            }
            ExitCode::SUCCESS
        }
        ["system", "service", "--time=0", socket] => {
            if env::var(SERVICE).as_deref() == Ok("broken") {
                eprintln!("{BROKEN}");
                return ExitCode::from(125);
            }
            serve(Path::new(socket.strip_prefix("unix://").unwrap()))
        }
        ["exec", .., "id", "-u" | "-g", "dev"] => {
            println!("1000");
            ExitCode::SUCCESS
        }
        ["run", "--pull=never", "--rm", .., "rustc", "--version"] => {
            let pins = env::var(PINS).unwrap();
            println!(
                "rustc {} (stand-in 2026-01-01)",
                pins.split_once('\t').unwrap().1
            );
            ExitCode::SUCCESS
        }
        ["run", "--rm", ..] => {
            let at = words.iter().position(|word| *word == "cargo").unwrap();
            if words[at + 1] == "xtask" {
                eprintln!("{REFUSED}");
                return ExitCode::from(1);
            }
            let status = Command::new(env!("CARGO"))
                .args(&words[at + 1..])
                .status()
                .unwrap();
            ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
        }
        ["container" | "image" | "volume", "exists", name] => {
            ExitCode::from(u8::from(!state(words[0], name).exists()))
        }
        ["container" | "image" | "volume", "inspect", name] if state(words[0], name).exists() => {
            inspect(words[0], name)
        }
        ["image", "inspect", image] => toolchain(image),
        ["container" | "image" | "volume", "rm", .., name] => {
            let _ = fs::remove_file(state(words[0], name));
            ExitCode::SUCCESS
        }
        ["rm", .., name] => {
            let _ = fs::remove_file(state("container", name));
            ExitCode::SUCCESS
        }
        ["rmi", .., name] => {
            let _ = fs::remove_file(state("image", name));
            ExitCode::SUCCESS
        }
        ["run", "--pull=never", "--detach", ..] => {
            created(
                "container",
                &options(args, "--name")[0],
                &options(args, "--label")[0],
            );
            if let Some(dir) = env::var_os(SCRIPTS) {
                let cache = options(args, "--volume");
                if let Some(cache) = cache.first() {
                    let cache = cache.strip_suffix(":/input-cache:ro").unwrap();
                    fs::write(Path::new(&dir).join("cache"), cache).unwrap();
                }
            }
            ExitCode::SUCCESS
        }
        ["volume", "create", "--label", label, name] => {
            created("volume", name, label);
            ExitCode::SUCCESS
        }
        ["commit", "--change", change, _, tag] => {
            created("image", tag, change.strip_prefix("LABEL ").unwrap());
            ExitCode::SUCCESS
        }
        ["exec", ..] if env::var_os(SCRIPTS).is_some() => contained(&words),
        ["cp", source, target] if env::var_os(SCRIPTS).is_some() => {
            copy_in(source, target);
            ExitCode::SUCCESS
        }
        ["cp" | "exec", ..] => ExitCode::SUCCESS,
        _ => {
            eprintln!("the stand-in engine has no {words:?}");
            ExitCode::from(125)
        }
    }
}

/// The file where the stand-in engine keeps the label of its `kind` resource `name`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn state(kind: &str, name: &str) -> PathBuf {
    let file: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let dir = PathBuf::from(env::var_os(STATE).unwrap()).join(kind);
    fs::create_dir_all(&dir).unwrap();
    dir.join(file)
}

/// Keeps the run ID that `label`, `LABEL=ID`, gives the `kind` resource `name`.
fn created(kind: &str, name: &str, label: &str) {
    let id = label.strip_prefix(LABEL).and_then(|l| l.strip_prefix('='));
    fs::write(state(kind, name), id.unwrap()).unwrap();
}

/// Prints the `kind` resource `name` as `inspect` does, with its label in the place the
/// engine reports it.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn inspect(kind: &str, name: &str) -> ExitCode {
    let id = env::var(OWNER).unwrap_or_else(|_| fs::read_to_string(state(kind, name)).unwrap());
    let labels = serde_json::json!({ LABEL: id });
    let data = match kind {
        "volume" => serde_json::json!([{ "Labels": labels }]),
        _ => serde_json::json!([{ "Config": { "Labels": labels } }]),
    };
    println!("{data}");
    ExitCode::SUCCESS
}

/// Prints the local `image` as `image inspect` does: the base image [`PINS`] names with
/// [`BASE_LAYERS`], or a toolchain image with the layers of [`LAYERS`] and the labels of
/// [`LABELS`]. It fails for [`ABSENT`] and any other image.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn toolchain(image: &str) -> ExitCode {
    let pins = env::var(PINS).unwrap();
    let data = if image == pins.split_once('\t').unwrap().0 {
        serde_json::json!([{ "Id": "sha256:base", "RootFS": { "Layers": BASE_LAYERS } }])
    } else if image != ABSENT && image.starts_with("localhost/") {
        let layers: Vec<String> = match env::var(LAYERS) {
            Ok(layers) => layers.split(',').map(str::to_owned).collect(),
            Err(_) => [&BASE_LAYERS[..], &["sha256:toolchain"]]
                .concat()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let labels = env::var(LABELS).ok().map(|labels| {
            let (base, channel) = labels.split_once('\t').unwrap().to_owned();
            serde_json::json!({
                "org.azure.double.base": base,
                "org.azure.double.toolchain": channel,
            })
        });
        serde_json::json!([{
            "Id": "sha256:stand-in",
            "RootFS": { "Layers": layers },
            "Config": { "Labels": labels },
        }])
    } else {
        eprintln!("Error: {image}: image not known");
        return ExitCode::from(125);
    };
    println!("{data}");
    ExitCode::SUCCESS
}

/// The stand-in container's folder: the clone copied in at `/build`, dev's home, the tool
/// stand-ins, and the sources they recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn container() -> PathBuf {
    PathBuf::from(env::var_os(SCRIPTS).unwrap())
}

/// Copies `source` where the stand-in container keeps `target`'s path.
fn copy_in(source: &str, target: &str) {
    let path = target.split_once(':').unwrap().1;
    let dir = container();
    if path == "/build" {
        fs::write(dir.join("build"), source).unwrap();
    } else {
        let home = path.strip_prefix("/home/dev/").unwrap();
        let to = dir.join("home").join(home);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(source, to).unwrap();
    }
}

/// Runs a command `exec` gives the stand-in container: a `provision.sh` step runs with bash and
/// the tool stand-ins ahead on `PATH`, with `/build` as the clone and dev's home in the folder.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn contained(words: &[&str]) -> ExitCode {
    let script = "/build/xtask/ci/provision.sh";
    let Some(at) = words.iter().position(|word| *word == script) else {
        return ExitCode::SUCCESS;
    };
    let dir = container();
    let build = fs::read_to_string(dir.join("build")).unwrap();
    let vars: Vec<String> = words[..at].iter().map(|w| (*w).to_owned()).collect();
    let mut command = Command::new(env::var_os(BASH).unwrap());
    command
        .arg("-c")
        .arg(STEP)
        .arg("step")
        .args(&words[at + 1..])
        .env("STEP", words[at + 1])
        .env("STUBS", dir.join("stubs"))
        .env("SOURCES", dir.join("sources"))
        .env("STAND_IN_BUILD", &build)
        .env("STAND_IN_HOME", dir.join("home"))
        .env(
            "STAND_IN_CACHE",
            fs::read_to_string(dir.join("cache")).unwrap_or_default(),
        );
    for var in options(&vars, "--env") {
        let (name, value) = var.split_once('=').unwrap();
        if name != "HOME" {
            command.env(name, value);
        }
    }
    let status = command.status().unwrap();
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Runs a `provision.sh` step as the stand-in container would: `/build` is the copied clone,
/// `$HOME` is dev's home in the container's folder, the input cache is the folder the check
/// mounted at `/input-cache`, and the tool stand-ins come first on `PATH`. Paths convert to
/// bash's own form where bash is Git's, on Windows.
const STEP: &str = r#"
posix() { cygpath -u "$1" 2>/dev/null || printf '%s' "$1"; }
export PATH="$(posix "$STUBS"):$PATH" SOURCES="$(posix "$SOURCES")"
export STAND_IN_BUILD="$(posix "$STAND_IN_BUILD")" HOME="$(posix "$STAND_IN_HOME")"
cd() { if [[ ${1:-} == /build ]]; then builtin cd "$STAND_IN_BUILD"; else builtin cd "$@"; fi; }
export -f cd
source "$STAND_IN_BUILD/xtask/ci/provision.sh"
if [[ -n $STAND_IN_CACHE ]]; then cache=$(posix "$STAND_IN_CACHE"); fi
main "$@"
"#;

/// The tool stand-ins, each a bash script that records, as `<step>\t<source>`, the source the
/// tool would reach. A download fails after it is recorded, as it would with no network.
const TOOLS: [(&str, &str); 12] = [
    (
        "curl",
        r#"for a in "$@"; do [[ $a == http*://* ]] && record "$(host "$a")"; done; exit 22"#,
    ),
    (
        "tdnf",
        r#"[[ $1 == install && " $* " != *" --disablerepo="* ]] && record "the image's package repository"
for a in "$@"; do [[ $a == *.rpm ]] && printf '%s\t%s\n' "$STEP" "${a##*/}" >> "$SOURCES.installed"; done
exit 0"#,
    ),
    (
        "rustup",
        r#"[[ $1 == toolchain && $2 == install ]] && record "$(host "${RUSTUP_DIST_SERVER:-https://static.rust-lang.org}")"; exit 0"#,
    ),
    (
        "cargo",
        r#"case $1 in
fetch)
    config=$HOME/.cargo/config.toml
    if [[ -f $config ]] && grep -q replace-with "$config"; then
        sed -n 's/^registry = "\(.*\)"$/\1/p' "$config" | while read -r url; do record "$(host "$url")"; done
        grep -q '^directory = ' "$config" && record directory
    else
        record crates.io
    fi ;;
deny) [[ $2 == fetch ]] && record github.com ;;
esac
exit 0"#,
    ),
    (
        "npm",
        r#"for a in "$@"; do [[ $a == --registry=* ]] && record "$(host "${a#--registry=}")"; done; exit 0"#,
    ),
    ("useradd", "exit 0"),
    ("install", "exit 0"),
    ("chown", "exit 0"),
    ("ln", "exit 0"),
    ("id", "exit 0"),
    (
        "rpmkeys",
        r#"[[ $1 == --checksig ]] && echo "${*: -1}: digests signatures OK"; exit 0"#,
    ),
    ("rpm", "exit 0"),
];

/// Serves `socket` until the check stops the stand-in service.
#[cfg(unix)]
fn serve(socket: &Path) -> ExitCode {
    let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// Creates `socket` and waits until the check stops the stand-in service. The check takes a
/// socket that exists as served where the standard library has no Unix sockets.
#[cfg(not(unix))]
fn serve(socket: &Path) -> ExitCode {
    fs::write(socket, "").unwrap();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// The stand-ins on `PATH`, and the worktree and suite the check runs on.
struct StandIns {
    dir: PathBuf,
    path: Vec<PathBuf>,
    root: PathBuf,
    suite: PathBuf,
    /// The base image and toolchain the worktree's `HEAD` pins, tab-separated, which is what
    /// [`PINS`] and [`LABELS`] give.
    pins: String,
}

/// What one check printed and what the stand-ins recorded while it ran.
struct Checked {
    code: Option<i32>,
    stderr: String,
    commands: Vec<Vec<String>>,
}

impl StandIns {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new() -> Self {
        let dir = env::temp_dir().join(format!("build-image-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = env::current_exe().unwrap();
        for name in ["podman", "cargo"] {
            let stand_in = dir.join(name).with_extension(env::consts::EXE_EXTENSION);
            fs::copy(&exe, stand_in).unwrap();
        }
        let mut path = vec![dir.clone()];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest.ancestors().find(|p| p.join(".git").exists());
        let root = root.unwrap().to_owned();
        let pins = committed_pins(&root);
        Self {
            dir,
            path,
            root,
            suite: manifest.join("tests/fixtures/pass.toml"),
            pins,
        }
    }

    /// The Cargo settings that point crates.io at [`CONFIGURED`].
    fn settings(&self) -> PathBuf {
        let settings = self.dir.join("config.toml");
        fs::write(
            &settings,
            format!(
                "[source.crates-io]\nreplace-with = \"configured\"\n\n[source.configured]\n\
                 registry = \"sparse+https://{CONFIGURED}/index/\"\n"
            ),
        )
        .unwrap();
        settings
    }

    /// Runs the check with `--build-image` on a stand-in engine that `engine` describes, with
    /// the stand-in toolchain image and the Cargo settings of [`StandIns::settings`].
    fn check(&self, engine: &str, service: &str) -> Checked {
        let settings = self.settings();
        self.check_with(
            engine,
            service,
            &[
                (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
                ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            ],
        )
    }

    /// Runs the check as [`StandIns::check`] does, with only the settings `vars`.
    fn check_with(&self, engine: &str, service: &str, vars: &[(&str, &OsStr)]) -> Checked {
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.env(ENGINE, engine).env(SERVICE, service);
        self.run(command, vars)
    }

    /// Runs the check on a remote stand-in engine in the worktree at `cwd`, with the stand-in
    /// toolchain image, the Cargo settings of [`StandIns::settings`], and `vars`.
    fn check_in(&self, cwd: &Path, vars: &[(&str, &OsStr)]) -> Checked {
        let settings = self.settings();
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.current_dir(cwd).env(ENGINE, "remote");
        let mut all = vec![
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
        ];
        all.extend(vars);
        self.run(command, &all)
    }

    /// Runs the check on a remote stand-in engine that runs each provisioning step in the
    /// stand-in container at `dir`, with the stand-in toolchain image and `vars`.
    fn check_scripts(&self, dir: &Path, vars: &[(&str, &OsStr)]) -> Checked {
        let bash = bash();
        let mut all = vec![
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            (SCRIPTS, dir.as_os_str()),
            (BASH, bash.as_os_str()),
        ];
        all.extend(vars);
        self.check_with("remote", "", &all)
    }

    /// Runs `command`, the check, with `--build-image`, the stand-ins first on `PATH`, a fresh
    /// stand-in engine, and the settings `vars`.
    fn run(&self, command: Command, vars: &[(&str, &OsStr)]) -> Checked {
        self.run_suite(command, vars, &self.suite, OsStr::new("-"))
    }

    /// Runs `command` as [`StandIns::run`] does, on the suite at `suite`, writing the report to
    /// `report`.
    fn run_suite(
        &self,
        mut command: Command,
        vars: &[(&str, &OsStr)],
        suite: &Path,
        report: &OsStr,
    ) -> Checked {
        let log = self.dir.join("commands.log");
        let _ = fs::remove_file(&log);
        let state = self.dir.join("engine");
        let _ = fs::remove_dir_all(&state);
        let output = command
            .args(["--image", "localhost/sample-product", "--suite"])
            .arg(suite)
            .arg("--report")
            .arg(report)
            .arg("--build-image")
            .env("PATH", env::join_paths(&self.path).unwrap())
            .env(LOG, &log)
            .env(STATE, &state)
            .env(PINS, &self.pins)
            .env_remove(OWNER)
            .env_remove(LAYERS)
            .env_remove(LABELS)
            .env_remove("DOUBLE_INPUT_CACHE")
            .env_remove("DOUBLE_CARGO_CONFIG")
            .env_remove(TOOLCHAIN)
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        let text = fs::read_to_string(&log).unwrap_or_default();
        let commands = text
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|args| {
                args.as_array()
                    .unwrap()
                    .iter()
                    .map(|arg| arg.as_str().unwrap().to_owned())
                    .collect()
            })
            .collect();
        Checked {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            commands,
        }
    }
}

impl Checked {
    /// The commands that start with `prefix`.
    fn starting(&self, prefix: &[&str]) -> Vec<&Vec<String>> {
        self.commands
            .iter()
            .filter(|args| {
                args.len() >= prefix.len() && args.iter().zip(prefix).all(|(a, p)| a == p)
            })
            .collect()
    }

    /// Each `podman run` that ran cargo in a container.
    fn containers(&self) -> Vec<&Vec<String>> {
        self.starting(&["run", "--rm"])
    }

    /// Asserts the check reached the stand-in harness and the host's cargo never ran.
    fn reached_the_harness(&self) {
        assert_eq!(self.code, Some(2), "{}", self.stderr);
        assert!(self.stderr.contains(REFUSED), "{}", self.stderr);
        assert!(
            self.starting(&["host-cargo"]).is_empty(),
            "the host's cargo ran: {:?}",
            self.commands
        );
    }

    /// The source the harness's container mounts at the engine's socket path.
    fn harness_socket(&self) -> String {
        let harness = self
            .containers()
            .into_iter()
            .find(|args| args.contains(&"xtask".to_owned()));
        let volumes = options(harness.unwrap(), "--volume");
        let socket = volumes
            .iter()
            .find_map(|v| v.strip_suffix(":/run/podman/podman.sock"));
        socket
            .unwrap_or_else(|| panic!("no socket is mounted: {volumes:?}"))
            .to_owned()
    }
}

/// The values that follow each `option` in `args`.
fn options(args: &[String], option: &str) -> Vec<String> {
    args.windows(2)
        .filter(|pair| pair[0] == option)
        .map(|pair| pair[1].clone())
        .collect()
}

/// The base image and toolchain, tab-separated, that the worktree at `root` commits.
fn committed_pins(root: &Path) -> String {
    let show = |file: &str| {
        let out = Command::new("git")
            .current_dir(root)
            .args(["show", &format!("HEAD:{file}")])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let toolchain = show("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|line| line.strip_prefix("channel = \""))
        .unwrap()
        .trim_end_matches('"');
    format!("{}\t{channel}", show("xtask/ci/azure-linux-image").trim())
}

/// The bash that runs the provisioning steps: on Windows, Git's, which converts paths, rather
/// than whichever `bash` comes first on `PATH`.
fn bash() -> PathBuf {
    if cfg!(unix) {
        return PathBuf::from("bash");
    }
    let out = Command::new("git").arg("--exec-path").output().unwrap();
    let exec = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim());
    exec.ancestors()
        .map(|dir| dir.join("bin").join("bash.exe"))
        .find(|bash| bash.is_file())
        .unwrap()
}

fn git(root: &Path, rev: &str) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", rev])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn cargo_commands_run_in_the_provisioned_image(stand_ins: &StandIns) {
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert!(
        provision[0].contains(&STAND_IN_IMAGE.to_owned()),
        "{provision:?}"
    );
    assert_eq!(options(provision[0], "--user"), ["root"], "{provision:?}");
    assert!(
        checked.starting(&["pull"]).is_empty(),
        "{:?}",
        checked.commands
    );
    let name = options(provision[0], "--name").remove(0);
    let script = "/build/xtask/ci/provision.sh";
    let commit = git(&stand_ins.root, "HEAD");
    let tree = git(&stand_ins.root, "HEAD^{tree}");
    for step in [
        &["system"][..],
        &["engine-client"],
        &["crates", &commit, &tree],
    ] {
        let tail: Vec<String> = std::iter::once(script)
            .chain(step.iter().copied())
            .map(str::to_owned)
            .collect();
        let ran = checked
            .starting(&["exec"])
            .into_iter()
            .any(|args| args.contains(&name) && args.ends_with(&tail));
        assert!(
            ran,
            "provision.sh {step:?} didn't run: {:?}",
            checked.commands
        );
    }
    let commit_args = checked.starting(&["commit"]);
    let tag = commit_args[0].last().unwrap().clone();
    let volume = checked.starting(&["volume", "create"])[0]
        .last()
        .unwrap()
        .clone();

    let validate = [
        "run",
        "-q",
        "--locked",
        "-p",
        "factory-schemas",
        "--",
        "validate",
    ];
    let start = ["xtask", "run", "start", "--runtime", "podman"];
    let containers = checked.containers();
    let ran: Vec<(String, Vec<String>)> = containers
        .iter()
        .map(|args| {
            let at = args.iter().position(|arg| arg == "cargo").unwrap();
            (args[at - 1].clone(), args[at + 1..].to_vec())
        })
        .collect();
    let expected: Vec<(String, Vec<String>)> = [&validate[..], &start[..]]
        .iter()
        .map(|args| (tag.clone(), args.iter().map(|&a| a.to_owned()).collect()))
        .collect();
    assert_eq!(ran, expected);
    for args in &containers {
        runs_like_ci(stand_ins, args, &volume);
    }
    assert_eq!(checked.harness_socket(), REMOTE);
    assert!(
        checked.starting(&["system", "service"]).is_empty(),
        "{:?}",
        checked.commands
    );

    let id = labelled(&checked);
    assert!(
        name.contains(&id) && volume.contains(&id) && tag.ends_with(&format!(":{id}")),
        "{name} {volume} {tag}"
    );
    for (kind, resource) in [("image", &tag), ("volume", &volume), ("container", &name)] {
        assert!(
            checked
                .starting(&[kind, "rm"])
                .iter()
                .any(|args| args.last() == Some(resource)),
            "the {kind} is kept: {:?}",
            checked.commands
        );
    }
}

/// Asserts that every container, image, and volume the check created carries the label with
/// the run ID the check printed, so removing by that label recovers all a killed check left,
/// and returns the run ID.
fn labelled(checked: &Checked) -> String {
    let id = checked
        .stderr
        .lines()
        .find_map(|line| line.strip_prefix("Build image run ID: "))
        .unwrap_or_else(|| panic!("no run ID: {}", checked.stderr))
        .to_owned();
    let label = format!("{LABEL}={id}");
    let creating: Vec<&Vec<String>> = checked
        .commands
        .iter()
        .filter(|args| {
            args[0] == "run"
                || args[0] == "commit"
                || args.get(..2) == Some(&["volume".to_owned(), "create".to_owned()][..])
        })
        .collect();
    assert!(creating.len() >= 4, "{:?}", checked.commands);
    for args in creating {
        let mut labels = options(args, "--label");
        let changes = options(args, "--change");
        labels.extend(
            changes
                .iter()
                .filter_map(|c| c.strip_prefix("LABEL ").map(str::to_owned)),
        );
        assert_eq!(labels, std::slice::from_ref(&label), "{args:?}");
    }
    id
}

/// Asserts a cargo container runs as the CI job's do: as `dev`, with no network, the worktree
/// read-only, the run storage and the build cache writable, the CI job's environment, and the
/// engine's socket only for the harness.
fn runs_like_ci(stand_ins: &StandIns, args: &[String], volume: &str) {
    assert_eq!(options(args, "--network"), ["none"], "{args:?}");
    assert_eq!(options(args, "--user"), ["dev"], "{args:?}");
    assert_eq!(
        options(args, "--userns"),
        ["keep-id:uid=1000,gid=1000"],
        "{args:?}"
    );
    let workdir = options(args, "--workdir").remove(0);
    let mount = workdir.strip_suffix("/factory/checks/acceptance").unwrap();
    let root = stand_ins.root.display();
    let hermetic = stand_ins.root.join("target").join("hermetic");
    let mut volumes = options(args, "--volume");
    volumes.retain(|v| !v.ends_with(":/run/podman/podman.sock"));
    assert_eq!(
        volumes,
        [
            format!("{root}:{mount}:ro"),
            format!("{}:{mount}/target/hermetic", hermetic.display()),
            format!("{volume}:/cargo-target"),
        ],
        "{args:?}"
    );
    let env = options(args, "--env");
    for var in [
        "HOME=/home/dev",
        "CARGO_NET_OFFLINE=true",
        "CARGO_INCREMENTAL=0",
        "CARGO_PROFILE_DEV_DEBUG=0",
        "CARGO_TARGET_DIR=/cargo-target",
    ] {
        assert!(env.contains(&var.to_owned()), "{var} is not set: {args:?}");
    }
    let engine = env.contains(&"CONTAINER_HOST=unix:///run/podman/podman.sock".to_owned());
    let socket = options(args, "--volume")
        .iter()
        .any(|v| v.ends_with(":/run/podman/podman.sock"));
    let harness = args.contains(&"xtask".to_owned());
    assert_eq!(
        (engine, socket),
        (harness, harness),
        "only the harness reaches the engine: {args:?}"
    );
}

fn a_local_engine_without_a_socket_gets_a_service(stand_ins: &StandIns) {
    let absent = stand_ins.dir.join("absent.sock");
    let checked = stand_ins.check(&format!("local:{}", absent.display()), "");
    checked.reached_the_harness();
    let service = checked.starting(&["system", "service", "--time=0"]);
    assert_eq!(service.len(), 1, "{:?}", checked.commands);
    let socket = service[0][3].strip_prefix("unix://").unwrap().to_owned();
    assert_ne!(Path::new(&socket), absent);
    assert_eq!(checked.harness_socket(), socket);
    assert!(
        !Path::new(&socket).exists(),
        "the service's socket outlived the check: {socket}"
    );
}

fn a_service_that_cannot_start_fails_the_check(stand_ins: &StandIns) {
    let absent = stand_ins.dir.join("absent.sock");
    let checked = stand_ins.check(&format!("local:{}", absent.display()), "broken");
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("the engine service could not start")
            && checked.stderr.contains(BROKEN),
        "{}",
        checked.stderr
    );
    assert!(checked.containers().is_empty(), "{:?}", checked.commands);
    let tag = checked.starting(&["commit"])[0].last().unwrap().clone();
    assert!(
        checked
            .starting(&["image", "rm"])
            .iter()
            .any(|args| args.last() == Some(&tag)),
        "the image is kept: {:?}",
        checked.commands
    );
}

fn provisioning_reads_the_configured_package_source(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let name = options(
        checked.starting(&["run", "--pull=never", "--detach"])[0],
        "--name",
    )
    .remove(0);
    let copied = format!("{name}:/home/dev/.cargo/config.toml");
    let at =
        |found: &dyn Fn(&[String]) -> bool| checked.commands.iter().position(|args| found(args));
    let copy = at(&|args| {
        args == [
            "cp".to_owned(),
            settings.display().to_string(),
            copied.clone(),
        ]
    });
    let owned = at(&|args| {
        args.ends_with(&[
            "chown".to_owned(),
            "dev:dev".to_owned(),
            "/home/dev/.cargo/config.toml".to_owned(),
        ])
    });
    let system = at(&|args| args.last().is_some_and(|a| a == "system"));
    let packages = at(&|args| args.contains(&"crates".to_owned()));
    let (Some(copy), Some(owned), Some(system), Some(packages)) = (copy, owned, system, packages)
    else {
        panic!(
            "the settings weren't given to the packages step: {:?}",
            checked.commands
        );
    };
    assert!(
        system < copy && copy < owned && owned < packages,
        "{:?}",
        checked.commands
    );

    let cache = stand_ins.dir.join("input-cache");
    let image = (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE));
    let checked = stand_ins.check_with(
        "remote",
        "",
        &[image, ("DOUBLE_INPUT_CACHE", cache.as_os_str())],
    );
    checked.reached_the_harness();
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert_eq!(
        options(provision[0], "--volume"),
        [format!("{}:/input-cache:ro", cache.display())]
    );
    assert!(
        checked
            .starting(&["cp"])
            .iter()
            .all(|args| !args[2].ends_with("config.toml"))
    );

    let both = [
        image,
        ("DOUBLE_INPUT_CACHE", cache.as_os_str()),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.check_with("remote", "", &both);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(checked.stderr.contains("not both"), "{}", checked.stderr);
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);

    let checked = stand_ins.check_with("remote", "", &[image]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("DOUBLE_CARGO_CONFIG")
            && checked.stderr.contains("DOUBLE_INPUT_CACHE"),
        "{}",
        checked.stderr
    );
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
}

fn provisioning_needs_a_local_toolchain_image(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let config = ("DOUBLE_CARGO_CONFIG", settings.as_os_str());
    let checked = stand_ins.check_with("remote", "", &[config]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(checked.stderr.contains(TOOLCHAIN), "{}", checked.stderr);
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);

    let absent = (TOOLCHAIN, OsStr::new(ABSENT));
    let checked = stand_ins.check_with("remote", "", &[absent, config]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(checked.stderr.contains(ABSENT), "{}", checked.stderr);
    assert!(
        checked.starting(&["pull"]).is_empty() && checked.starting(&["run"]).is_empty(),
        "{:?}",
        checked.commands
    );
}

/// Runs each provisioning step the check gives the engine, with stand-ins that record the
/// network source each tool would reach, and checks that every step reaches only the image's
/// package repository and the configured crate source.
fn provisioning_reaches_only_the_configured_sources(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let settings = stand_ins.settings();
    let checked = stand_ins.check_scripts(&dir, &[("DOUBLE_CARGO_CONFIG", settings.as_os_str())]);
    let text = fs::read_to_string(dir.join("sources")).unwrap_or_default();
    let reached: Vec<(&str, &str)> = text
        .lines()
        .map(|line| line.split_once('\t').unwrap())
        .collect();
    let elsewhere: Vec<_> = reached
        .iter()
        .filter(|(_, source)| ![OS_REPOSITORY, CONFIGURED].contains(source))
        .collect();
    assert!(
        elsewhere.is_empty(),
        "provisioning reaches sources other than the configured ones: {elsewhere:?}"
    );
    for (step, source) in [
        ("system", OS_REPOSITORY),
        ("engine-client", OS_REPOSITORY),
        ("crates", CONFIGURED),
    ] {
        assert!(
            reached.contains(&(step, source)),
            "{step} didn't reach {source}: {reached:?}\n{}",
            checked.stderr
        );
    }
    checked.reached_the_harness();
    let _ = fs::remove_dir_all(&dir);
}

/// The image tag names the provisioning inputs, the toolchain image, the committed tree, and the
/// package source, and the run's ID: two runs with the same inputs share the name and differ in
/// the ID, and another package source gives another name.
fn the_image_tag_follows_the_provisioning_inputs(stand_ins: &StandIns) {
    let tag = |checked: &Checked| {
        checked.reached_the_harness();
        let tag = checked.starting(&["commit"])[0].last().unwrap().clone();
        let (name, id) = tag.rsplit_once(':').unwrap();
        (name.to_owned(), id.to_owned())
    };
    let first = tag(&stand_ins.check("remote", ""));
    let second = tag(&stand_ins.check("remote", ""));
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);
    let other = stand_ins.dir.join("other.toml");
    fs::write(&other, "[net]\nretry = 5\n").unwrap();
    let elsewhere = tag(&stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", other.as_os_str()),
        ],
    ));
    assert_ne!(first.0, elsewhere.0);
}

/// A fresh stand-in container folder, with the tool stand-ins.
fn scripted(stand_ins: &StandIns) -> PathBuf {
    let dir = stand_ins.dir.join("container");
    let _ = fs::remove_dir_all(&dir);
    let stubs = dir.join("stubs");
    fs::create_dir_all(&stubs).unwrap();
    fs::create_dir_all(dir.join("home")).unwrap();
    let common = "#!/usr/bin/env bash\n\
        record() { printf '%s\\t%s\\n' \"$STEP\" \"$1\" >> \"$SOURCES\"; \
        printf 'reached %s\\n' \"$1\" >&2; }\n\
        host() { local u=${1#*://}; printf '%s' \"${u%%/*}\"; }\n";
    for (tool, body) in TOOLS {
        let stub = stubs.join(tool);
        fs::write(&stub, format!("{common}{body}\n")).unwrap();
        executable(&stub);
    }
    dir
}

/// Fills an input cache at `$2` for the worktree at `$1` as `cargo xtask input-cache` does,
/// with a stand-in package for the remote engine client and one for the system packages, under
/// the key that `fill-system` gives them: the full package list, with no `PORTAL` setting.
const FILL: &str = r#"
posix() { cygpath -u "$1" 2>/dev/null || printf '%s' "$1"; }
root=$(posix "$1") filled=$(posix "$2")
cd "$root"
source xtask/ci/provision.sh
cache=$filled
key=$(system_key)
mkdir -p "$cache/system" "$cache/sha256"
for file in podman-remote-0.rpm system-0.rpm; do
    printf 'stand-in %s\n' "$file" > "$cache/new"
    sum=$(sha256sum < "$cache/new")
    sum=${sum%% *}
    mv "$cache/new" "$cache/sha256/$sum"
    printf '%s %s\n' "$sum" "$file" >> "$cache/system/$key"
done
"#;

/// With an input cache, the system step installs the remote engine client from the cache with
/// every repository off, and no step reaches the image's package repository.
fn the_engine_client_installs_from_the_input_cache(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let cache = stand_ins.dir.join("filled-cache");
    let _ = fs::remove_dir_all(&cache);
    let status = Command::new(bash())
        .args(["-c", FILL, "fill"])
        .arg(&stand_ins.root)
        .arg(&cache)
        .status()
        .unwrap();
    assert!(status.success());
    let checked = stand_ins.check_scripts(&dir, &[("DOUBLE_INPUT_CACHE", cache.as_os_str())]);
    let reached = fs::read_to_string(dir.join("sources")).unwrap_or_default();
    assert!(
        reached.is_empty(),
        "with an input cache, provisioning reaches {reached}"
    );
    let installed = fs::read_to_string(dir.join("sources.installed")).unwrap_or_default();
    assert!(
        installed
            .lines()
            .any(|line| line == "system\tpodman-remote-0.rpm"),
        "the client isn't installed from the cache: {installed:?}\n{}",
        checked.stderr
    );
    // The stand-in cache holds no crate, so the crates step, which runs last, fails on the first.
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("The input cache lacks crate"),
        "{}",
        checked.stderr
    );
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&cache);
}

/// Each run of the check has its own run ID, and the check removes no resource whose label
/// names another run: the stand-in engine reports another client's label on each resource, as
/// the engine would if two clients' names collided.
fn a_client_never_removes_another_clients_resources(stand_ins: &StandIns) {
    let first = labelled(&stand_ins.check("remote", ""));
    let second = labelled(&stand_ins.check("remote", ""));
    assert_ne!(first, second);
    assert_eq!(
        first.split_once('-').unwrap().0,
        second.split_once('-').unwrap().0
    );
    let settings = stand_ins.settings();
    let checked = stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (OWNER, OsStr::new(&first)),
        ],
    );
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("ownership label mismatch"),
        "{}",
        checked.stderr
    );
    let removals: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| {
            ["rm", "rmi"].contains(&args[0].as_str())
                || args.get(1).is_some_and(|word| word == "rm")
        })
        .collect();
    assert!(removals.is_empty(), "{removals:?}");
    let left = fs::read_dir(stand_ins.dir.join("engine").join("container")).unwrap();
    assert_eq!(left.count(), 1, "the other client's container is gone");
}

/// A repository at `name` in the scratch folder that commits the stand-in pins.
fn scratch_repo(stand_ins: &StandIns, name: &str) -> PathBuf {
    let repo = stand_ins.dir.join(name);
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(repo.join("xtask/ci")).unwrap();
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    fs::write(repo.join("xtask/ci/azure-linux-image"), format!("{base}\n")).unwrap();
    fs::write(
        repo.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = \"{channel}\"\n"),
    )
    .unwrap();
    for args in [
        &["init", "--quiet"][..],
        &["add", "."],
        &["-c", "user.name=test", "-c", "user.email=test@example.test"],
    ] {
        let mut command = Command::new("git");
        command.current_dir(&repo).args(args);
        if args[0] == "-c" {
            command.args(["commit", "--quiet", "-m", "pins"]);
        }
        assert!(command.status().unwrap().success());
    }
    repo
}

/// Makes `link` a symbolic link, or on Windows a junction, to the directory `to`.
fn link(to: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(not(unix))]
    assert!(
        Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(to)
            .output()
            .unwrap()
            .status
            .success()
    );
}

/// The check refuses run storage that a link sends outside the worktree, before any engine
/// command, and creates nothing where the link points.
fn redirected_run_storage_is_rejected(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "redirected");
    let elsewhere = stand_ins.dir.join("elsewhere");
    let _ = fs::remove_dir_all(&elsewhere);
    fs::create_dir_all(&elsewhere).unwrap();
    link(&elsewhere, &repo.join("target"));
    let checked = stand_ins.check_in(&repo, &[]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("worktree-local"),
        "{}",
        checked.stderr
    );
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
    assert!(!elsewhere.join("hermetic").exists());
    unlink(&repo.join("target"));
}

/// Removes the link that [`link`] made, which is a file on Unix and a directory on Windows.
fn unlink(link: &Path) {
    #[cfg(unix)]
    fs::remove_file(link).unwrap();
    #[cfg(not(unix))]
    fs::remove_dir(link).unwrap();
}

/// The check compares the toolchain image with the pins of the committed `HEAD` it provisions,
/// and an uncommitted pin reaches no engine command.
fn the_committed_pins_are_checked_not_the_worktree(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "dirty");
    let dirty = "example.test/dirty-pin:1";
    fs::write(
        repo.join("xtask/ci/azure-linux-image"),
        format!("{dirty}\n"),
    )
    .unwrap();
    let checked = stand_ins.check_in(&repo, &[]);
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert_eq!(provision.len(), 1, "{}", checked.stderr);
    assert!(
        !checked.commands.iter().flatten().any(|a| a.contains(dirty)),
        "{:?}",
        checked.commands
    );

    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let built = format!("{dirty}\t{channel}");
    let checked = stand_ins.check_in(&repo, &[(PINS, OsStr::new(&built))]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(checked.stderr.contains(base), "{}", checked.stderr);
    assert!(
        checked.starting(&["run"]).is_empty(),
        "{:?}",
        checked.commands
    );
}

/// Runs the check with the stand-in toolchain image and `vars`, and returns what it printed and
/// ran, after asserting it failed before provisioning and ran nothing but the `rustc` check.
fn rejected(stand_ins: &StandIns, vars: &[(&str, &OsStr)]) -> Checked {
    let checked = stand_ins.check_in(&stand_ins.root, vars);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains(STAND_IN_IMAGE) || checked.stderr.contains("base image"),
        "{}",
        checked.stderr
    );
    let ran: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| args[0] == "run" || args[0] == "pull" || args[0] == "commit")
        .filter(|args| !args.ends_with(&["rustc".to_owned(), "--version".to_owned()]))
        .collect();
    assert!(ran.is_empty(), "{ran:?}");
    checked
}

/// An image with no labels is accepted when its layers begin with the pinned base image's and
/// its `rustc`, run with no network and no pull, reports the pinned toolchain.
fn an_unlabelled_image_with_the_pinned_facts_is_accepted(stand_ins: &StandIns) {
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    assert_eq!(checked.starting(&["image", "inspect", base]).len(), 1);
    let rustc = checked.starting(&["run", "--pull=never", "--rm", "--network=none"]);
    assert_eq!(rustc.len(), 1, "{:?}", checked.commands);
    assert!(
        rustc[0].ends_with(&["sha256:stand-in", "rustc", "--version"].map(str::to_owned)),
        "{:?}",
        rustc[0]
    );
    assert!(
        options(rustc[0], "--env").contains(&format!("RUSTUP_TOOLCHAIN={channel}")),
        "{:?}",
        rustc[0]
    );
    labelled(&checked);
}

/// Labels that claim the pins don't make an image whose layers don't begin with the pinned
/// base image's acceptable.
fn a_labelled_image_on_another_base_is_rejected(stand_ins: &StandIns) {
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (LAYERS, OsStr::new("sha256:other-base,sha256:toolchain")),
        ],
    );
    assert!(checked.stderr.contains("layers"), "{}", checked.stderr);
}

/// Labels that claim the pins don't make an image whose `rustc` reports another version
/// acceptable.
fn a_labelled_image_with_another_rustc_is_rejected(stand_ins: &StandIns) {
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let other = format!("{base}\t1.0.0");
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (PINS, OsStr::new(&other)),
        ],
    );
    assert!(
        checked.stderr.contains("rustc 1.0.0") && checked.stderr.contains(channel),
        "{}",
        checked.stderr
    );
}

/// When the pinned base image isn't on the machine, the check pulls nothing and names it.
fn a_missing_base_image_fails_with_its_name(stand_ins: &StandIns) {
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let other = format!("example.test/other-base:1\t{channel}");
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (PINS, OsStr::new(&other)),
        ],
    );
    assert!(
        checked.stderr.contains(base) && checked.stderr.contains("isn't on this machine"),
        "{}",
        checked.stderr
    );
}

/// A successful provisioning keeps a log, beside the report, of each provisioning step's command
/// and output, which names every source the step reached, and the report names the log. The
/// suite's one untraced scenario ends the check with a report before any client runs.
fn the_provisioning_log_keeps_each_steps_output(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let pass = fs::read_to_string(&stand_ins.suite).unwrap();
    let pack = stand_ins.suite.with_file_name("pass-pack.json");
    let suite = stand_ins.dir.join("untraced.toml");
    let text = pass
        .replace(
            "pack = \"pass-pack.json\"",
            &format!("pack = '{}'", pack.display()),
        )
        .replace("required = [", "required = [\"untraced\", ");
    fs::write(&suite, text).unwrap();
    let kept = stand_ins.dir.join("kept");
    let _ = fs::remove_dir_all(&kept);
    fs::create_dir_all(&kept).unwrap();
    let report = kept.join("report.json");
    let settings = stand_ins.settings();
    let bash = bash();
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command.env(ENGINE, "remote").env(SERVICE, "");
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        (SCRIPTS, dir.as_os_str()),
        (BASH, bash.as_os_str()),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.run_suite(command, &vars, &suite, report.as_os_str());
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let report: Value = serde_json::from_str(&fs::read_to_string(&report).unwrap()).unwrap();
    let log = kept.join("provision.log");
    assert_eq!(
        Path::new(report["provision_log"].as_str().unwrap()),
        log,
        "{report}"
    );
    let text = fs::read_to_string(&log).unwrap();
    let steps: Vec<&str> = text.split("\n$ ").collect();
    for (step, source) in [
        ("system", OS_REPOSITORY),
        ("engine-client", OS_REPOSITORY),
        ("crates", CONFIGURED),
    ] {
        let named = format!("provision.sh\" \"{step}\"");
        assert!(
            steps.iter().any(|section| section.contains(&named)
                && section.contains(&format!("reached {source}"))),
            "the log has no output of {step}:\n{text}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Git's bash runs any file that starts with `#!` as a program.
#[cfg(not(unix))]
fn executable(_: &Path) {}

/// The standard library has Unix sockets only on Unix, so only there can a local engine's live
/// socket be stood in. Elsewhere the remote engine's socket, which the first test reuses, is the
/// reuse there is.
#[cfg(unix)]
fn unix_only() -> Vec<Test> {
    vec![(
        "a_local_engine_serving_its_socket_is_reused",
        a_local_engine_serving_its_socket_is_reused,
    )]
}

#[cfg(not(unix))]
fn unix_only() -> Vec<Test> {
    Vec::new()
}

#[cfg(unix)]
fn a_local_engine_serving_its_socket_is_reused(stand_ins: &StandIns) {
    let live = stand_ins.dir.join("live.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&live).unwrap();
    let checked = stand_ins.check(&format!("local:{}", live.display()), "");
    checked.reached_the_harness();
    assert!(
        checked.starting(&["system", "service"]).is_empty(),
        "{:?}",
        checked.commands
    );
    assert_eq!(checked.harness_socket(), live.display().to_string());
}
