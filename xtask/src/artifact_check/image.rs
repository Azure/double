//! Loads the release's container image for the engine's architecture and runs it as a user of
//! the image would, with a read-only root file system and no network. The image holds only the
//! executable, with no shell or other tool, so the checks read the engine's metadata, run
//! `azure-double` with `podman exec`, and send requests from a helper container: the pinned Azure
//! Linux image, which has `curl`, joined to the container's network with `--network container:`.
//! That works through a remote engine's socket too, where the host's loopback isn't the engine's.

use std::error::Error;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::{Check, ENDPOINTS, LABEL, Release, Run, UNROUTED, expect, listening, text};
use crate::package::{self, PACKAGE};

/// The names of the image checks, in the order they run.
pub(super) const CHECKS: [&str; 5] = [
    "image-load",
    "image-start",
    "image-version",
    "image-user",
    "image-read-only",
];
/// How many times the check asks for readiness, a quarter second apart, before it gives up.
const READY_ATTEMPTS: u32 = 240;

/// The image file of a static Linux build in the release, which [`package::check_image`] checked.
pub(super) struct Image {
    pub target: &'static str,
    pub name: String,
    /// The image ID: the SHA-256 of the image's configuration.
    pub id: String,
}

/// Loads `image`, the image file for the engine's architecture, runs it, and returns the result
/// of each of [`CHECKS`]. When a check that the others need fails, the others fail naming it.
///
/// # Errors
///
/// Returns an error when the run's manifest can't be written.
pub(super) fn check(
    run: &mut Run,
    release: &Release,
    image: &Image,
) -> Result<Vec<(&'static str, Check)>, Box<dyn Error>> {
    let tag = package::image_tag(&release.version);
    let mut results = Vec::new();
    let loaded = load(run, release, image, &tag)?;
    let blocked = |results: &mut Vec<(&'static str, Check)>, from: usize, why: &str| {
        for name in &CHECKS[from..] {
            results.push((*name, Err(why.to_owned())));
        }
    };
    let failed = loaded.is_err();
    results.push((CHECKS[0], loaded));
    if failed {
        blocked(&mut results, 1, "the image did not load");
        return Ok(results);
    }
    let container = format!("double-{}-image", run.id);
    run.record(&container)?;
    let started = start(run, &container, &tag, &release.version);
    let failed = started.is_err();
    results.push((CHECKS[1], started));
    if failed {
        blocked(&mut results, 2, "the image did not start");
        return Ok(results);
    }
    results.push((CHECKS[2], version(run, &container, &release.version)));
    results.push((CHECKS[3], user(run, &container)));
    results.push((CHECKS[4], read_only(run, &container)));
    Ok(results)
}

/// Loads the checked bytes of `image` with `podman load`, from standard input, and checks that
/// Podman reports the image ID, architecture, system, and user of the file. Fails when Podman
/// already has an image named `tag`, so the check never confuses another image with the
/// release's, and never removes one it didn't load.
fn load(
    run: &mut Run,
    release: &Release,
    image: &Image,
    tag: &str,
) -> Result<Check, Box<dyn Error>> {
    if super::image_exists(run.engine, tag)? {
        return Ok(Err(format!(
            "Podman already has {tag}; remove it with `podman rmi {tag}` so the check loads the \
             release's image"
        )));
    }
    let Some((_, bytes, _)) = release.files.iter().find(|(name, ..)| *name == image.name) else {
        return Ok(Err(format!("the release has no {}", image.name)));
    };
    run.record_image(tag)?;
    let mut child = Command::new(run.engine)
        .args(["load", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", run.engine))?;
    let mut stdin = child.stdin.take().ok_or("no standard input")?;
    let written = stdin.write_all(bytes);
    drop(stdin);
    let output = child.wait_with_output()?;
    if let Err(error) = written {
        return Ok(Err(format!(
            "could not send {} to podman load: {error}",
            image.name
        )));
    }
    if let Err(error) = expect(output.status.success(), "podman load failed", &output) {
        return Ok(Err(error));
    }
    let inspect = run.engine(&[
        "image",
        "inspect",
        "--format",
        "{{.Id}} {{.Architecture}} {{.Os}} {{.User}}",
        tag,
    ])?;
    let expected = format!(
        "{} {} linux {}\n",
        image.id,
        package::image_arch(image.target),
        package::IMAGE_USER
    );
    Ok(expect(
        inspect.status.success() && text(&inspect.stdout) == expected,
        &format!(
            "{tag} is not the image of {} as Podman inspects it",
            image.name
        ),
        &inspect,
    ))
}

/// Runs the image's default command with a read-only root file system and no network, waits until
/// `/api/status` reports ready with the release version, and checks that each service listener
/// answers a path no provider serves with `501` over HTTPS, verified against the root that
/// `certificate export` prints in the container. The requests come from a helper container on
/// the container's network, so each listener answers on its own loopback address, and the listeners
/// must listen on every address, which `podman run --publish` needs.
fn start(run: &Run, container: &str, tag: &str, version: &str) -> Check {
    let label = format!("{LABEL}={}", run.id);
    run.engine_ok(&[
        "run",
        "--detach",
        "--name",
        container,
        "--label",
        &label,
        "--network",
        "none",
        "--read-only",
        "--pull=never",
        tag,
    ])?;
    let (_, _, _, portal) = ENDPOINTS[0];
    let status_url = format!("http://127.0.0.1:{portal}/api/status");
    let mut last = String::new();
    let mut ready = false;
    for _ in 0..READY_ATTEMPTS {
        let state = run.engine(&["inspect", "--format", "{{.State.Running}}", container])?;
        if text(&state.stdout).trim() != "true" {
            let logs = run.engine(&["logs", container])?;
            return Err(format!(
                "the container stopped before it was ready: {}",
                text(&logs.stderr).trim()
            ));
        }
        let probe = request(run, container, &status_url, None)?;
        last.clone_from(&probe.1);
        let report: Value = serde_json::from_str(&probe.1).unwrap_or_default();
        if probe.0 == "200" && report["status"] == "ready" {
            if report["version"] != version {
                return Err(format!(
                    "GET {status_url} reports {report}, not version {version}"
                ));
            }
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    if !ready {
        return Err(format!(
            "GET {status_url} did not report ready after {READY_ATTEMPTS} attempts: {last}"
        ));
    }
    let export = run.engine_ok(&["exec", container, PACKAGE, "certificate", "export"])?;
    for (key, _, _, port) in &ENDPOINTS[1..] {
        let url = format!("https://localhost:{port}/{UNROUTED}");
        let (status, body) = request(run, container, &url, Some(&export.stdout))?;
        if status != "501" {
            return Err(format!("GET {url} ({key}) gave {status} {body:?}, not 501"));
        }
    }
    // The helper shares the container's network, so its `/proc/net/tcp` lists the container's
    // sockets. A published port reaches a listener only when it listens on every address.
    let network = format!("container:{container}");
    let sockets = run.engine_ok(&[
        "run",
        "--rm",
        "--pull=never",
        "--network",
        &network,
        crate::azure_linux_image(),
        "cat",
        "/proc/net/tcp",
        "/proc/net/tcp6",
    ])?;
    for (_, _, _, port) in ENDPOINTS {
        let addresses = listening(&text(&sockets.stdout), port);
        if !addresses
            .iter()
            .any(|address| address.chars().all(|c| c == '0'))
        {
            return Err(format!(
                "port {port} listens on {addresses:?}, not every address, so --publish can't \
                 reach it"
            ));
        }
    }
    Ok(())
}

/// Runs `curl` in the helper container, which shares `container`'s network, and sends `root`, a
/// PEM certificate, on its standard input when there is one. `--disable` skips any curl
/// configuration file and `--noproxy '*'` any proxy setting that Podman passes in, so the
/// request goes to the listener. `--max-time` ends each request within 5 seconds. `--cacert`
/// makes `curl` validate the certificate for `localhost` against `root`.
const CURL: &str = "if [ \"$1\" = tls ]; then cat > /tmp/root.pem; set -- --cacert /tmp/root.pem \"$2\"; \
    else set -- \"$2\"; fi; \
    exec curl --disable --noproxy '*' -sS --max-time 5 -w '\\n%{http_code}' \"$@\"";

/// The status code and body of `GET url`, sent from the helper container. The status is empty,
/// and the body says why, when the request fails, such as before the listener accepts
/// connections.
fn request(
    run: &Run,
    container: &str,
    url: &str,
    root: Option<&[u8]>,
) -> Result<(String, String), String> {
    let network = format!("container:{container}");
    let mode = if root.is_some() { "tls" } else { "plain" };
    let mut child = Command::new(run.engine)
        .args(["run", "--rm", "-i", "--pull=never", "--network", &network])
        .arg(crate::azure_linux_image())
        .args(["sh", "-c", CURL, "sh", mode, url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", run.engine))?;
    let mut stdin = child.stdin.take().ok_or("no standard input")?;
    // A helper that exits before it reads its input closes the pipe, which isn't an error here.
    let _ = stdin.write_all(root.unwrap_or_default());
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|error| format!("could not read from {}: {error}", run.engine))?;
    let response = text(&output.stdout);
    match response.rsplit_once('\n') {
        Some((body, status)) if output.status.success() => Ok((status.to_owned(), body.to_owned())),
        _ => Ok((String::new(), text(&output.stderr).trim().to_owned())),
    }
}

fn version(run: &Run, container: &str, version: &str) -> Check {
    let output = run.engine(&["exec", container, PACKAGE, "--version"])?;
    expect(
        output.status.success()
            && text(&output.stdout) == format!("{PACKAGE} {version}\n")
            && output.stderr.is_empty(),
        &format!("--version in the image is not exactly \"{PACKAGE} {version}\" with exit 0"),
        &output,
    )
}

/// The server, process 1, runs as the image's user, which isn't root: the engine records that
/// user for the image, and `podman top` lists the user and group of the container's processes.
fn user(run: &Run, container: &str) -> Check {
    let configured = run.engine(&["inspect", "--format", "{{.Config.User}}", container])?;
    expect(
        configured.status.success() && text(&configured.stdout).trim() == package::IMAGE_USER,
        &format!(
            "the container's user is not {}, not root",
            package::IMAGE_USER
        ),
        &configured,
    )?;
    let (uid, gid) = package::IMAGE_USER.split_once(':').unwrap_or_default();
    let top = run.engine(&["top", container, "user", "group"])?;
    let listing = text(&top.stdout);
    let rows: Vec<Vec<&str>> = listing
        .lines()
        .skip(1)
        .map(|line| line.split_whitespace().collect())
        .collect();
    expect(
        top.status.success() && !rows.is_empty() && rows.iter().all(|row| row == &[uid, gid]),
        &format!(
            "a process of the container does not run as {}, not root",
            package::IMAGE_USER
        ),
        &top,
    )
}

/// The root file system is mounted read-only, the server keeps its state under
/// `XDG_STATE_HOME`, `/tmp`, which Podman mounts writable, and `certificate export` prints the
/// root from the installation root there, which HTTPS startup created.
fn read_only(run: &Run, container: &str) -> Check {
    let readonly = run.engine(&[
        "inspect",
        "--format",
        "{{.HostConfig.ReadonlyRootfs}}",
        container,
    ])?;
    expect(
        readonly.status.success() && text(&readonly.stdout).trim() == "true",
        "the root file system is not mounted read-only",
        &readonly,
    )?;
    let environment = run.engine(&["inspect", "--format", "{{json .Config.Env}}", container])?;
    expect(
        environment.status.success()
            && text(&environment.stdout).contains("\"XDG_STATE_HOME=/tmp\""),
        "XDG_STATE_HOME in the container is not /tmp",
        &environment,
    )?;
    let export = run.engine(&["exec", container, PACKAGE, "certificate", "export"])?;
    expect(
        export.status.success() && text(&export.stdout).starts_with("-----BEGIN CERTIFICATE-----"),
        "certificate export did not print a PEM certificate",
        &export,
    )
}
