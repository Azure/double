//! Builds the container image from `container/Containerfile` and a Linux `azure-double`
//! executable, and runs it as a user of the image would. The image holds only the executable, with
//! no shell or other tool, so the test reads the engine's metadata, runs `azure-double` with
//! `podman exec`, and probes the portal through a published loopback port.
//!
//! The test needs Podman on `PATH` and a Linux x86-64 `azure-double` executable that
//! `AZURE_DOUBLE_LINUX_BINARY` names, and fails without either. The build doesn't use the
//! network.

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::thread;
use std::time::Duration;

const LABEL: &str = "org.azure.double.run";
const BINARY_VARIABLE: &str = "AZURE_DOUBLE_LINUX_BINARY";
/// How many times the test asks for readiness, half a second apart, before it gives up.
const READY_ATTEMPTS: u32 = 240;
/// How long one request to the portal may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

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
/// The build needs no network: the recipe copies the executable into an empty image.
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
    podman_ok(&[
        "build",
        "--network",
        "none",
        "--file",
        utf8(&containerfile),
        "--tag",
        &resources.image,
        utf8(&resources.context),
    ]);
}

/// Starts the image's default command with the image's own user, `writable_tmp` as the arguments
/// that give it a writable `/tmp`, and the portal's port published on a loopback port that Podman
/// picks, and waits until the portal answers its readiness request. The image has no `/tmp`, so
/// it starts only with `--read-only`, where Podman mounts one, or with `--tmpfs /tmp`.
fn start_and_wait(resources: &Resources, writable_tmp: &[&str]) {
    let container = resources.container.as_str();
    let label = format!("{LABEL}={container}");
    let mut args = vec!["run", "--detach", "--name", container, "--label", &label];
    args.extend_from_slice(writable_tmp);
    args.extend(["--publish", "127.0.0.1::7400", &resources.image]);
    podman_ok(&args);

    for _ in 0..READY_ATTEMPTS {
        let state = podman_ok(&["inspect", "--format", "{{.State.Running}}", container]);
        assert_eq!(
            state.trim(),
            "true",
            "the container stopped before it was ready:\n{}",
            text(&podman(&["logs", container]).stderr)
        );
        let port = podman_ok(&["port", container, "7400/tcp"]);
        let port = port.trim().rsplit(':').next().and_then(|p| p.parse().ok());
        let answer = port.and_then(get_status);
        if let Some(answer) = answer
            && answer.contains("\"status\":\"ready\"")
        {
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

/// The answer to `GET /api/status` on loopback port `port`, or `None` while the portal doesn't
/// answer.
fn get_status(port: u16) -> Option<String> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, REQUEST_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(REQUEST_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(REQUEST_TIMEOUT)).ok()?;
    write!(
        stream,
        "GET /api/status HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n"
    )
    .ok()?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).ok()?;
    Some(text(&bytes))
}

/// The program runs as the unprivileged account the image names, which `podman inspect` reports
/// for the container and `podman top` for each of its processes.
fn check_user(container: &str) {
    let configured = podman_ok(&["inspect", "--format", "{{.Config.User}}", container]);
    assert_eq!(configured.trim(), "65532:65532", "the container's user");
    let top = podman_ok(&["top", container, "user", "group"]);
    let rows: Vec<Vec<&str>> = top
        .lines()
        .skip(1)
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert!(
        !rows.is_empty() && rows.iter().all(|row| row == &["65532", "65532"]),
        "a process does not run as 65532:65532:\n{top}"
    );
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

/// The installation root is created under `XDG_STATE_HOME`, `/tmp`, and exported from outside as
/// PEM. The root file system is read-only, so the server can write nowhere else.
fn check_state(container: &str) {
    let environment = podman_ok(&["inspect", "--format", "{{json .Config.Env}}", container]);
    assert!(
        environment.contains("\"XDG_STATE_HOME=/tmp\""),
        "XDG_STATE_HOME in the container: {environment}"
    );
    let pem = exec_ok(container, &["azure-double", "certificate", "export"]);
    assert!(
        pem.starts_with("-----BEGIN CERTIFICATE-----"),
        "certificate export does not print a PEM certificate"
    );
    let read_only = podman_ok(&[
        "inspect",
        "--format",
        "{{.HostConfig.ReadonlyRootfs}}",
        container,
    ]);
    assert_eq!(
        read_only.trim(),
        "true",
        "the root file system is read-only"
    );
}

#[test]
fn image_runs_read_only_as_non_root_and_keeps_state_under_xdg_state_home() {
    let resources = Resources::new();
    resources.remove();
    build(&resources);
    start_and_wait(&resources, &["--read-only"]);
    let container = resources.container.as_str();
    check_user(container);
    check_management(container);
    check_state(container);

    // Without --read-only, the image starts when --tmpfs /tmp gives it a writable /tmp.
    podman_ok(&["rm", "--force", "--time", "0", container]);
    start_and_wait(&resources, &["--tmpfs", "/tmp"]);
    check_user(container);
    check_management(container);
}
