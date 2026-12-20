//! Builds the container image from `container/Containerfile` and a Linux `azure-double`
//! executable, and runs it as a user of the image would, with no network.
//!
//! The test needs Podman on `PATH` and a Linux x86-64 `azure-double` executable that
//! `AZURE_DOUBLE_LINUX_BINARY` names, and fails without either. The final build and the
//! container use no network. Before them, the test runs `cargo xtask image --prepare`, which
//! downloads the Azure CLI and installs its Python package only when Podman holds no runtime for
//! the current inputs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::thread;
use std::time::Duration;

const LABEL: &str = "org.azure.double.run";
const BINARY_VARIABLE: &str = "AZURE_DOUBLE_LINUX_BINARY";
/// How many times the test asks for readiness, half a second apart, before it gives up.
const READY_ATTEMPTS: u32 = 240;
/// A request to the portal's `/api/status`, sent from inside the container. The image holds no
/// HTTP client, so the probe uses the shell's `/dev/tcp`.
const PROBE: &str = "exec 3<>/dev/tcp/127.0.0.1/7400 && \
    printf 'GET /api/status HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n' >&3 && cat <&3";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace contains xtask")
        .to_path_buf()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn utf8(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

fn podman(args: &[&str]) -> Output {
    Command::new("podman")
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("could not start podman; put it on PATH: {error}"))
}

/// Runs Podman and returns its standard output, failing with everything it printed.
fn podman_ok(args: &[&str]) -> String {
    let output = podman(args);
    assert!(
        output.status.success(),
        "podman {} failed with {}:\n{}{}",
        args.join(" "),
        output.status,
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

/// Runs a command in the container as the container's own user.
fn exec(container: &str, command: &[&str]) -> Output {
    let mut args = vec!["exec", container];
    args.extend_from_slice(command);
    podman(&args)
}

/// Runs a command in the container, requires it to succeed, and returns its standard output.
fn exec_ok(container: &str, command: &[&str]) -> String {
    let output = exec(container, command);
    assert!(
        output.status.success(),
        "{} failed with {}: {}",
        command.join(" "),
        output.status,
        text(&output.stderr)
    );
    text(&output.stdout)
}

/// The image, container, and build directory this run created. Dropping it removes only those.
struct Resources {
    image: String,
    container: String,
    context: PathBuf,
}

impl Resources {
    /// Names the resources after the process, so concurrent runs never touch each other's.
    fn new() -> Self {
        let id = format!("{:x}", process::id());
        Self {
            image: format!("localhost/azure-double-image-test:{id}"),
            container: format!("double-{id}-image"),
            context: PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("container-image-{id}")),
        }
    }

    fn remove(&self) {
        let _ = podman(&["rm", "--force", "--time", "0", &self.container]);
        let _ = podman(&["rmi", "--force", &self.image]);
        let _ = fs::remove_dir_all(&self.context);
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Builds the image from the recipe and the executable that `AZURE_DOUBLE_LINUX_BINARY` names.
/// The build needs no network: the recipe copies the executable into the base image.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn build(resources: &Resources) {
    let binary = std::env::var_os(BINARY_VARIABLE).map_or_else(
        || panic!("set {BINARY_VARIABLE} to a Linux x86-64 azure-double executable"),
        PathBuf::from,
    );
    assert!(binary.is_file(), "{} is not a file", binary.display());
    fs::create_dir_all(&resources.context).expect("the build context is created");
    fs::copy(&binary, resources.context.join("azure-double")).expect("the executable is copied");

    let containerfile = workspace().join("container/Containerfile");
    assert!(
        containerfile.is_file(),
        "{} does not exist",
        containerfile.display()
    );
    let prepared = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["image", "--prepare"])
        .output()
        .expect("the image task starts");
    assert!(
        prepared.status.success(),
        "prepare the runtime before the offline test: {}",
        text(&prepared.stderr)
    );
    let base = format!("AZURE_DOUBLE_RUNTIME={}", text(&prepared.stdout).trim());
    podman_ok(&[
        "build",
        "--pull=never",
        "--network",
        "none",
        "--build-arg",
        &base,
        "--file",
        utf8(&containerfile),
        "--tag",
        &resources.image,
        utf8(&resources.context),
    ]);
}

/// Starts the image's default command with the image's own user, a read-only root file system,
/// and no network, then waits until the portal answers its readiness request.
fn start_and_wait(resources: &Resources) {
    let container = resources.container.as_str();
    let label = format!("{LABEL}={container}");
    podman_ok(&[
        "run",
        "--detach",
        "--name",
        container,
        "--label",
        &label,
        "--network",
        "none",
        "--read-only",
        &resources.image,
    ]);

    for _ in 0..READY_ATTEMPTS {
        let state = podman_ok(&["inspect", "--format", "{{.State.Running}}", container]);
        assert_eq!(
            state.trim(),
            "true",
            "the container stopped before it was ready:\n{}",
            text(&podman(&["logs", container]).stderr)
        );
        let probe = exec(container, &["bash", "-c", PROBE]);
        let answer = text(&probe.stdout);
        if probe.status.success() && answer.contains("\"status\":\"ready\"") {
            assert!(
                answer.starts_with("HTTP/1.0 200") || answer.starts_with("HTTP/1.1 200"),
                "the readiness answer is not 200: {answer}"
            );
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }
    panic!("the portal did not report ready after {READY_ATTEMPTS} attempts");
}

/// The program runs as the unprivileged account the image names.
fn check_user(container: &str) {
    assert_eq!(exec_ok(container, &["id", "-u"]).trim(), "65532", "user");
    assert_eq!(exec_ok(container, &["id", "-g"]).trim(), "65532", "group");
}

/// A management operation changes the running instance, and a second one reads the change back.
fn check_management(container: &str) {
    exec_ok(
        container,
        &[
            "azure-double",
            "fault",
            "set",
            "--name",
            "users",
            "--path",
            "/v1.0/users",
            "--count",
            "4",
            "--retry-after",
            "1",
        ],
    );
    let list = exec_ok(container, &["azure-double", "fault", "list"]);
    assert!(
        list.contains("users") && list.contains("/v1.0/users"),
        "fault list does not show the rule:\n{list}"
    );
}

/// The installation root is created under `XDG_STATE_HOME`, readable only by the user, and
/// exported from outside as PEM. The root file system accepts no other write.
fn check_state(container: &str) {
    let home = exec_ok(container, &["sh", "-c", "printf %s \"$XDG_STATE_HOME\""]);
    assert_eq!(home, "/tmp", "XDG_STATE_HOME in the container");
    let pem = exec_ok(container, &["azure-double", "certificate", "export"]);
    assert!(
        pem.starts_with("-----BEGIN CERTIFICATE-----"),
        "certificate export does not print a PEM certificate"
    );
    let state = exec_ok(container, &["stat", "-c", "%u:%g %a", "/tmp/azure-double"]);
    assert_eq!(state.trim(), "65532:65532 700", "the state directory");
    let files = exec_ok(container, &["ls", "/tmp/azure-double"]);
    assert!(
        !files.trim().is_empty(),
        "the state directory holds no files"
    );

    let write = exec(container, &["sh", "-c", "touch /usr/local/bin/changed"]);
    assert!(
        !write.status.success(),
        "the root file system accepted a write"
    );
}

#[test]
fn image_runs_without_network_as_non_root_and_keeps_state_under_xdg_state_home() {
    let resources = Resources::new();
    resources.remove();
    build(&resources);
    start_and_wait(&resources);
    let container = resources.container.as_str();
    check_user(container);
    check_management(container);
    check_state(container);
}
