//! Runs the Contoso Expenses sample against Azure Double, signs both fictional users in through
//! Microsoft Edge and checks Adele's sign-out, then checks that the sample's startup stops with a
//! clear error when a port it needs is busy or a package it needs is missing, as
//! `tests/acceptance/contoso-dotnet-sample/README.md` describes.
//!
//! The sample's dev container image runs the sample's one command, `contoso-expenses-sample`, and
//! the portal check image runs `browser/checks.mjs`. Each part runs in its own pod with no
//! network. Each run writes to its own child of the output directory, so a run never reads
//! another run's readiness or exit files.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask contoso-sample --browser-image <image> --sample-image <image> [--output-directory <directory>]";
const SAMPLE: &str = "samples/contoso-dotnet";
const LAUNCHER: &str = "samples/contoso-dotnet/launcher/Cargo.toml";
const CONTAINERFILE: &str = "samples/contoso-dotnet/.devcontainer/Containerfile";
const BROWSER: &str = "tests/acceptance/contoso-dotnet-sample/browser";
/// The sample's one command, which its walkthrough gives readers. It runs in the sample's folder.
const COMMAND: &str = "contoso-expenses-sample";
/// The port the busy-port check occupies before the sample starts: the app's own, where a
/// response from another program could pass for the app.
const BUSY_PORT: u16 = 5000;
/// The package the missing-package check removes from the image's prepared packages.
const MISSING_PACKAGE: &str = "Microsoft.Identity.Web";
/// The folder where the sample image prepares the app's packages: the dev account's global
/// packages folder.
const PREPARED_PACKAGES: &str = "/home/dev/.nuget/packages";
/// The readiness wait checks every two seconds for about 10 minutes.
const POLLS: u32 = 300;
const POLL_SECONDS: u64 = 2;
const READY: &str = "Contoso Expenses is ready";
/// Runs the browser checks in the portal check image, showing their output and saving it to
/// `browser.log`. It records the checks' exit status in `browser-exit` and `tee`'s in
/// `browser-log-exit`, then exits with the checks' status.
const BROWSER_SCRIPT: &str = r#"node /run/browser/checks.mjs 2>&1 | tee /run/sample/browser.log; statuses=("${PIPESTATUS[@]}"); echo "${statuses[1]}" >/run/sample/browser-log-exit; echo "${statuses[0]}" >/run/sample/browser-exit; exit "${statuses[0]}""#;
const PASSED: &str = "The sample signed both users in through Azure Double and showed their accounts, signing Adele out ended her session, and startup stopped with a clear error on a busy port and on a missing package.";

/// What the run found: every check passed, a check failed, or the run couldn't verify the result.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Passed,
    Failed(String),
    Errored(String),
}

/// The container engine the run drives. Tests replace it so they need no images.
trait Engine {
    /// Runs Podman with `args` and returns its exit status, showing its output only when `show`
    /// is set.
    fn podman(&mut self, args: &[&str], show: bool) -> io::Result<i32>;
    /// Waits before the next check.
    fn pause(&mut self, seconds: u64);
}

#[derive(Debug)]
struct Podman;

impl Engine for Podman {
    fn podman(&mut self, args: &[&str], show: bool) -> io::Result<i32> {
        let output = || {
            if show {
                Stdio::inherit()
            } else {
                Stdio::null()
            }
        };
        let status = Command::new("podman")
            .args(args)
            .stdin(Stdio::null())
            .stdout(output())
            .stderr(output())
            .status()?;
        Ok(status.code().unwrap_or(-1))
    }

    fn pause(&mut self, seconds: u64) {
        thread::sleep(Duration::from_secs(seconds));
    }
}

#[derive(Debug)]
struct Options {
    browser_image: String,
    sample_image: String,
    output_directory: PathBuf,
}

/// Runs the sample's acceptance test and exits with status 0 when every check passes, 1 when a
/// check fails, and 2 when the run can't verify the result.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let mut stdout = io::stdout().lock();
    let outcome = match parse(args) {
        Ok(options) => execute(&mut Podman, &options, workspace_root(), &mut stdout),
        Err(error) => Outcome::Errored(error),
    };
    report(&outcome, &mut stdout)
}

fn report(outcome: &Outcome, out: &mut impl Write) -> ExitCode {
    // The exit code reports the outcome even when standard output is closed.
    let (line, code) = match outcome {
        Outcome::Passed => (PASSED.to_owned(), 0),
        Outcome::Failed(reason) => (format!("FAIL {reason}"), 1),
        Outcome::Errored(reason) => (format!("ERROR {reason}"), 2),
    };
    let _ = writeln!(out, "{line}");
    ExitCode::from(code)
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let (mut browser, mut sample, mut output) = (None, None, None);
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or(USAGE)?
            .into_string()
            .map_err(|value| format!("argument is not UTF-8: {}", value.display()))?;
        let slot = match flag.to_str() {
            Some("--browser-image") => &mut browser,
            Some("--sample-image") => &mut sample,
            Some("--output-directory") => &mut output,
            _ => return Err(USAGE.into()),
        };
        if slot.replace(value).is_some() {
            return Err(USAGE.into());
        }
    }
    let browser_image = browser.filter(|image| !image.is_empty()).ok_or(
        "--browser-image is missing: build the portal check image from portal/Containerfile.test, as portal/README.md describes, and name it.",
    )?;
    let sample_image = sample.filter(|image| !image.is_empty()).ok_or(
        "--sample-image is missing: build the sample image from samples/contoso-dotnet/.devcontainer/Containerfile, as the test's README.md describes, and name it.",
    )?;
    Ok(Options {
        browser_image,
        sample_image,
        output_directory: output.map_or_else(std::env::temp_dir, PathBuf::from),
    })
}

/// A fresh 32-digit hexadecimal run ID.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling draws a unique name, not a reproducible value"
)]
fn run_id() -> String {
    let half = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", half(), half())
}

/// Each run's files, in a fresh child of the caller's output directory.
#[derive(Debug)]
struct Receipts {
    directory: PathBuf,
}

impl Receipts {
    /// Creates `<parent>/<pod>/receipts`, with an absolute path because Podman reads a relative
    /// volume source as a volume name. On Unix the pod directory is private to its owner and
    /// the nested receipts directory is writable to the containers' non-root users, which
    /// rootless Podman maps to other host IDs. The caller's directory doesn't change.
    fn create(parent: &Path, pod: &str) -> io::Result<Self> {
        let parent = std::path::absolute(parent)?;
        fs::create_dir_all(&parent)?;
        let private = parent.join(pod);
        fs::create_dir(&private)?;
        let directory = private.join("receipts");
        fs::create_dir(&directory)?;
        share(&private, &directory)?;
        Ok(Self { directory })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// The exit status a container wrote to `name`, or `None` before it writes one.
    fn exit_status(&self, name: &str) -> Option<i32> {
        fs::read_to_string(self.path(name))
            .ok()
            .and_then(|text| text.trim().parse().ok())
    }
}

#[cfg(unix)]
fn share(private: &Path, directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(private, fs::Permissions::from_mode(0o700))?;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o777))
}

/// On Windows the caller chooses an output parent with private ACLs and a Podman share that the
/// containers' non-root users can write to.
#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "it matches the Unix version, which can fail"
)]
fn share(_private: &Path, _directory: &Path) -> io::Result<()> {
    Ok(())
}

/// The resources one run creates, so cleanup removes exactly those.
struct Run<'a> {
    engine: &'a mut dyn Engine,
    pod: String,
    label: String,
    volume: String,
    /// Every pod the run asked Podman to create, in order.
    pods: Vec<String>,
    volume_created: bool,
}

impl Run<'_> {
    fn podman(&mut self, args: &[&str]) -> Result<(), Outcome> {
        match self.engine.podman(args, false) {
            Ok(0) => Ok(()),
            Ok(code) => Err(Outcome::Errored(format!(
                "podman {} failed with exit code {code}",
                args.first().copied().unwrap_or_default()
            ))),
            Err(error) => Err(Outcome::Errored(format!("could not run podman: {error}"))),
        }
    }

    /// Asks the engine for an answer that is 0 or 1. Another status, such as 125 when the
    /// engine's connection drops, answers neither, so the run asks up to three times.
    fn answer(&mut self, args: &[&str]) -> Result<i32, Outcome> {
        let mut last = 0;
        for attempt in 0..3 {
            if attempt > 0 {
                self.engine.pause(5);
            }
            last = self
                .engine
                .podman(args, false)
                .map_err(|error| Outcome::Errored(format!("could not run podman: {error}")))?;
            if last == 0 || last == 1 {
                return Ok(last);
            }
        }
        Err(Outcome::Errored(format!(
            "Podman didn't answer `podman {}` (exit code {last})",
            args.join(" ")
        )))
    }

    /// Removes only this run's pods, with their containers, and its volume. Returns the reason
    /// for any leftover.
    fn cleanup(&mut self, out: &mut dyn Write) -> Option<String> {
        let mut leftover = None;
        for pod in self.pods.clone().into_iter().rev() {
            let removed = (0..3).any(|attempt| {
                if attempt > 0 {
                    self.engine.pause(5);
                }
                let _ = self.engine.podman(&["pod", "rm", "--force", &pod], false);
                matches!(self.engine.podman(&["pod", "exists", &pod], false), Ok(1))
            });
            if !removed {
                let _ = writeln!(
                    out,
                    "ERROR Podman didn't confirm that the pod {pod} is gone. Remove it with: podman pod rm --force {pod}"
                );
                leftover.get_or_insert_with(|| {
                    format!("Podman didn't confirm that the run's pod {pod} is gone.")
                });
            }
        }
        if self.volume_created {
            let volume = self.volume.clone();
            if matches!(self.engine.podman(&["volume", "rm", &volume], false), Ok(0)) {
                let _ = writeln!(out, "Removed the public certificate volume {volume}.");
            } else {
                let _ = writeln!(
                    out,
                    "ERROR Podman didn't remove the public certificate volume {volume}. After removing the pod, run: podman volume rm {volume}"
                );
                leftover.get_or_insert_with(|| {
                    format!("Podman didn't remove the run's public certificate volume {volume}.")
                });
            }
        }
        leftover
    }
}

fn execute(
    engine: &mut dyn Engine,
    options: &Options,
    root: &Path,
    out: &mut dyn Write,
) -> Outcome {
    for required in [LAUNCHER, CONTAINERFILE] {
        if !root.join(required).is_file() {
            return Outcome::Failed(format!("The sample is missing: {required} doesn't exist."));
        }
    }
    let id = run_id();
    let pod = format!("contoso-dotnet-sample-{id}");
    let receipts = match Receipts::create(&options.output_directory, &pod) {
        Ok(receipts) => receipts,
        Err(error) => {
            return Outcome::Errored(format!(
                "could not create this run's directory under {}: {error}",
                options.output_directory.display()
            ));
        }
    };
    let _ = writeln!(out, "Run {id} uses the pod {pod}");
    let mut run = Run {
        engine,
        volume: format!("{pod}-root"),
        label: format!("org.azure.double.run={id}"),
        pod,
        pods: Vec::new(),
        volume_created: false,
    };
    let outcome = check(&mut run, options, root, &receipts, out).err();
    let leftover = run.cleanup(out);
    let _ = writeln!(out, "Results: {}", receipts.directory.display());
    match (outcome, leftover) {
        // A leftover makes the result unverified, whatever the checks found, and the reason
        // keeps the checks' own finding.
        (Some(Outcome::Failed(finding) | Outcome::Errored(finding)), Some(reason)) => {
            Outcome::Errored(format!("{finding} {reason}"))
        }
        (Some(outcome), None) => outcome,
        (Some(Outcome::Passed) | None, Some(reason)) => {
            Outcome::Errored(format!("Every check passed. {reason}"))
        }
        (None, None) => Outcome::Passed,
    }
}

fn check(
    run: &mut Run<'_>,
    options: &Options,
    root: &Path,
    receipts: &Receipts,
    out: &mut dyn Write,
) -> Result<(), Outcome> {
    for (image, recipe) in [
        (&options.browser_image, "portal/Containerfile.test"),
        (&options.sample_image, CONTAINERFILE),
    ] {
        if run.answer(&["image", "exists", image])? != 0 {
            return Err(Outcome::Errored(format!(
                "The image {image} isn't on this machine; build it from {recipe} first."
            )));
        }
    }
    let _ = writeln!(out, "Setup: the sample image is {}", options.sample_image);
    browser_checks(run, options, root, receipts, out)?;
    let _ = writeln!(
        out,
        "Checking that startup stops when port {BUSY_PORT} is busy"
    );
    busy_port(run, options, root, receipts)?;
    let _ = writeln!(
        out,
        "Checking that startup stops when the package {MISSING_PACKAGE} is missing"
    );
    missing_package(run, options, root, receipts)
}

/// The arguments every container of the run shares. `--rm` removes each container and its log
/// when it stops, so each container writes its output and exit status to the receipts
/// directory.
fn common<'a>(pod: &'a str, label: &'a str, bind: &'a str) -> [&'a str; 9] {
    [
        "--rm",
        "--init",
        "--pull=never",
        "--pod",
        pod,
        "--label",
        label,
        "--volume",
        bind,
    ]
}

fn bind(receipts: &Receipts) -> String {
    format!("{}:/run/sample", receipts.directory.display())
}

/// The shell line that copies the sample into the dev account's home and runs its one command
/// there, after `prepare`, writing the output to `<name>.log` and the exit status to `exit`.
fn sample_script(prepare: &str, name: &str, exit: &str) -> String {
    format!(
        r#"{{ {prepare}cp -R /sample "$HOME/contoso-dotnet" && cd "$HOME/contoso-dotnet" && {COMMAND}; }} 2>&1 | tee /run/sample/{name}.log; status=${{PIPESTATUS[0]}}; echo $status >/run/sample/{exit}; exit $status"#
    )
}

/// Starts the sample in the background in `pod`, as the container `name`.
fn start_sample(
    run: &mut Run<'_>,
    options: &Options,
    root: &Path,
    receipts: &Receipts,
    (pod, name): (&str, &str),
    volumes: &[&str],
    script: &str,
) -> Result<(), Outcome> {
    let (label, bind) = (run.label.clone(), bind(receipts));
    let sample = format!("{}:/sample:ro", root.join(SAMPLE).display());
    let mut args = vec!["run", "--detach", "--name", name];
    args.extend(common(pod, &label, &bind));
    args.extend(["--volume", &sample]);
    args.extend(volumes);
    args.extend([options.sample_image.as_str(), "bash", "-c", script]);
    run.podman(&args)
}

/// Runs the sample and has Microsoft Edge sign both users in and check Adele's sign-out.
fn browser_checks(
    run: &mut Run<'_>,
    options: &Options,
    root: &Path,
    receipts: &Receipts,
    out: &mut dyn Write,
) -> Result<(), Outcome> {
    let (pod, label, volume) = (run.pod.clone(), run.label.clone(), run.volume.clone());
    let sample_log = receipts.path("sample.log");
    run.podman(&["volume", "create", "--label", &label, &volume])?;
    run.volume_created = true;
    create_pod(run, &pod)?;
    let app = format!("{pod}-app");
    let sample_root = format!("{volume}:/run/contoso-root:U");
    start_sample(
        run,
        options,
        root,
        receipts,
        (&pod, &app),
        &["--volume", &sample_root],
        &sample_script("", "sample", "app-exit"),
    )?;

    let log = match wait_for_start(run, &app, receipts, "sample.log", "app-exit")? {
        Start::Ready(log) => log,
        Start::Stopped(status, _) => {
            return Err(Outcome::Failed(format!(
                "The sample stopped before it was ready, with exit status {status}; see {}",
                sample_log.display()
            )));
        }
    };
    let password = log
        .split_once("with the password ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .ok_or_else(|| {
            Outcome::Failed(format!(
                "The sample's output has no sign-in password; see {}",
                sample_log.display()
            ))
        })?;
    export_root(run, &app)?;

    let _ = writeln!(out, "Running the browser checks");
    let _ = out.flush();
    let browser = format!("{pod}-browser");
    let bind = bind(receipts);
    let browser_root = format!("{volume}:/run/contoso-root:ro");
    let checks = format!("{}:/run/browser:ro", root.join(BROWSER).display());
    let secret = format!("SIGN_IN_PASSWORD={password}");
    let mut args = vec!["run", "--user", "dev", "--name", &browser];
    args.extend(common(&pod, &label, &bind));
    args.extend([
        "--volume",
        &browser_root,
        "--volume",
        &checks,
        "--env",
        &secret,
        &options.browser_image,
        "bash",
        "-c",
        BROWSER_SCRIPT,
    ]);
    let podman_status = run
        .engine
        .podman(&args, true)
        .map_err(|error| Outcome::Errored(format!("could not run podman: {error}")))?;
    let browser_log = receipts.path("browser.log");
    let Some(checked) = receipts.exit_status("browser-exit") else {
        return Err(Outcome::Errored(format!(
            "The browser checks recorded no exit status, and podman run exited with code {podman_status}; see {}",
            browser_log.display()
        )));
    };
    // The container exits with the checks' status, so a different podman run status is an
    // engine error after the checks, and the run can't tell whether the checks' result holds.
    if checked != podman_status {
        return Err(Outcome::Errored(format!(
            "The browser checks recorded exit status {checked}, but podman run exited with code {podman_status}, so the result is unverified; see {}",
            browser_log.display()
        )));
    }
    match receipts.exit_status("browser-log-exit") {
        Some(0) => {}
        Some(status) => {
            let also = if checked == 0 {
                String::new()
            } else {
                format!("; the browser checks also failed (exit status {checked})")
            };
            return Err(Outcome::Errored(format!(
                "The browser checks' output wasn't saved: tee exited with status {status}; see {}{also}",
                browser_log.display()
            )));
        }
        None => {
            return Err(Outcome::Errored(format!(
                "The browser checks recorded no status for saving their output; see {}",
                browser_log.display()
            )));
        }
    }
    if checked != 0 {
        return Err(Outcome::Failed("The browser checks failed.".into()));
    }
    Ok(())
}

/// Occupies the app's port with another program that answers every request, starts the sample,
/// and expects it to stop with an error that names the port before it starts anything.
fn busy_port(
    run: &mut Run<'_>,
    options: &Options,
    root: &Path,
    receipts: &Receipts,
) -> Result<(), Outcome> {
    let pod = format!("{}-busy-port", run.pod);
    create_pod(run, &pod)?;
    let (label, bind) = (run.label.clone(), bind(receipts));
    let squatter = format!("{pod}-squatter");
    let listen = format!(
        "require('http').createServer((request, response) => response.end('busy')).listen({BUSY_PORT}, '127.0.0.1', () => require('fs').writeFileSync('/run/sample/busy-port-squatter', 'listening'))"
    );
    let mut args = vec!["run", "--detach", "--user", "dev", "--name", &squatter];
    args.extend(common(&pod, &label, &bind));
    args.extend([options.browser_image.as_str(), "node", "-e", &listen]);
    run.podman(&args)?;
    let listening = receipts.path("busy-port-squatter");
    let mut polls = 0;
    while !listening.is_file() {
        polls += 1;
        if polls > 30 {
            return Err(Outcome::Errored(format!(
                "The program that occupies port {BUSY_PORT} for the busy-port check didn't start listening within a minute."
            )));
        }
        run.engine.pause(POLL_SECONDS);
    }

    let container = format!("{pod}-sample");
    start_sample(
        run,
        options,
        root,
        receipts,
        (&pod, &container),
        &[],
        &sample_script("", "busy-port", "busy-port-exit"),
    )?;
    let see = receipts.path("busy-port.log");
    match wait_for_start(run, &container, receipts, "busy-port.log", "busy-port-exit")? {
        Start::Ready(_) => Err(Outcome::Failed(format!(
            "With another program on port {BUSY_PORT}, the sample reported that it was ready; see {}",
            see.display()
        ))),
        Start::Stopped(status, log)
            if status != 0
                && log.contains(&format!("port {BUSY_PORT}, which"))
                && log.contains("is already in use")
                && !log.contains("==> Starting") =>
        {
            Ok(())
        }
        Start::Stopped(status, _) => Err(Outcome::Failed(format!(
            "With another program on port {BUSY_PORT}, the sample didn't stop before starting anything with an error that names the port (exit status {status}); see {}",
            see.display()
        ))),
    }
}

/// Removes one of the packages the image prepared, starts the sample, and expects it to stop
/// with an error that names the package, without looking for it on the network.
fn missing_package(
    run: &mut Run<'_>,
    options: &Options,
    root: &Path,
    receipts: &Receipts,
) -> Result<(), Outcome> {
    let pod = format!("{}-missing-package", run.pod);
    create_pod(run, &pod)?;
    let container = format!("{pod}-sample");
    let prepare = format!(
        r#"rm -rf "${{NUGET_PACKAGES:-$HOME/.nuget/packages}}/{}" && "#,
        MISSING_PACKAGE.to_lowercase()
    );
    start_sample(
        run,
        options,
        root,
        receipts,
        (&pod, &container),
        &[],
        &sample_script(&prepare, "missing-package", "missing-package-exit"),
    )?;
    let see = receipts.path("missing-package.log");
    match wait_for_start(
        run,
        &container,
        receipts,
        "missing-package.log",
        "missing-package-exit",
    )? {
        Start::Ready(_) => Err(Outcome::Failed(format!(
            "Without the package {MISSING_PACKAGE}, the sample reported that it was ready; see {}",
            see.display()
        ))),
        Start::Stopped(status, log) if status != 0 && stopped_without_a_download(&log) => Ok(()),
        Start::Stopped(status, _) => Err(Outcome::Failed(format!(
            "Without the package {MISSING_PACKAGE}, the sample didn't stop with an error that names it, NuGet's NU1101 for exactly that package with only {PREPARED_PACKAGES} as the source, and no package source on the network (exit status {status}); see {}",
            see.display()
        ))),
    }
}

/// Whether the missing-package log names the package and shows that restore looked only in the
/// prepared packages: restore's NU1101 ("unable to find package") for exactly that package with
/// exactly the prepared folder as its only source, and neither NU1301 (a package source it
/// couldn't reach) nor a package source address on the network.
fn stopped_without_a_download(log: &str) -> bool {
    let searched = format!(
        "NU1101: Unable to find package {MISSING_PACKAGE}. No packages exist with this id in source(s): {PREPARED_PACKAGES}"
    );
    log.contains(&format!("the package {MISSING_PACKAGE}"))
        && log.contains("doesn't download packages")
        && log.lines().any(|line| line.trim() == searched)
        && !log.contains("NU1301")
        && !log.contains("http://")
        && !log.contains("https://")
}

/// Creates one of the run's offline pods. Each has a short host name, because a pod's host name
/// is otherwise its name, and Linux rejects a host name longer than 64 bytes when a container
/// starts.
fn create_pod(run: &mut Run<'_>, pod: &str) -> Result<(), Outcome> {
    let label = run.label.clone();
    run.pods.push(pod.to_owned());
    run.podman(&[
        "pod",
        "create",
        "--name",
        pod,
        "--hostname",
        "contoso-sample",
        "--label",
        &label,
        "--network",
        "none",
        "--shm-size",
        "512m",
    ])
}

/// Has the sample export its public root certificate to the volume the browser reads.
fn export_root(run: &mut Run<'_>, app: &str) -> Result<(), Outcome> {
    run.podman(&[
        "exec",
        app,
        "sh",
        "-ec",
        r#"
        umask 077
        pem=/run/contoso-root/root-ca.crt
        if ! azure-double certificate export >"$pem" 2>/dev/null; then
            echo "Could not export the sample public root certificate." >&2
            exit 1
        fi
        if [ ! -s "$pem" ]; then
            echo "The sample public root certificate export is missing or empty." >&2
            exit 1
        fi"#,
    ])
}

/// How a sample this run started got on: it said it was ready, or it stopped with an exit
/// status. Each carries the sample's output so far.
#[derive(Debug)]
enum Start {
    Ready(String),
    Stopped(i32, String),
}

/// Waits until the sample in `container` says it is ready or records its exit status in
/// `exit`, reading only this run's `log`, and reports a lost container or a timeout.
fn wait_for_start(
    run: &mut Run<'_>,
    container: &str,
    receipts: &Receipts,
    log: &str,
    exit: &str,
) -> Result<Start, Outcome> {
    let log_path = receipts.path(log);
    let see = || format!("see {}", log_path.display());
    for poll in 1..=POLLS {
        let text = fs::read_to_string(&log_path).unwrap_or_default();
        if text.contains(READY) {
            return Ok(Start::Ready(text));
        }
        let mut stopped = receipts.exit_status(exit);
        let mut answer = 0;
        if stopped.is_none() {
            // podman container exists exits with status 1 once the container is gone. Any other
            // status, as when the engine's connection drops under load, says nothing about the
            // container, so the run waits on.
            answer = run
                .engine
                .podman(&["container", "exists", container], false)
                .unwrap_or(-1);
            if answer == 1 {
                stopped = receipts.exit_status(exit);
                if stopped.is_none() {
                    return Err(Outcome::Errored(format!(
                        "The sample container {container} is gone and recorded no exit status; {}",
                        see()
                    )));
                }
            }
        }
        if let Some(status) = stopped {
            let text = fs::read_to_string(&log_path).unwrap_or_default();
            return Ok(Start::Stopped(status, text));
        }
        if poll == POLLS {
            return Err(if answer == 0 {
                Outcome::Failed(format!(
                    "The sample in {container} neither got ready nor stopped within 10 minutes; {}",
                    see()
                ))
            } else {
                Outcome::Errored(format!(
                    "Podman didn't say whether the sample container {container} is running (exit code {answer}); {}",
                    see()
                ))
            });
        }
        run.engine.pause(POLL_SECONDS);
    }
    Err(Outcome::Errored(format!(
        "The readiness wait ended early; {}",
        see()
    )))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A Podman whose sample stops before it writes any readiness output.
    #[derive(Debug, Default)]
    struct EarlyExit {
        calls: Vec<Vec<String>>,
    }

    impl Engine for EarlyExit {
        fn podman(&mut self, args: &[&str], _show: bool) -> io::Result<i32> {
            self.calls
                .push(args.iter().map(ToString::to_string).collect());
            Ok(match args {
                ["image" | "volume", ..] | ["pod", "create" | "rm", ..] => 0,
                ["pod", "exists", ..] => 1,
                ["run", "--detach", ..] => {
                    let bind = args
                        .iter()
                        .find_map(|arg| arg.strip_suffix(":/run/sample"))
                        .expect("the app mounts its receipts directory");
                    fs::write(Path::new(bind).join("app-exit"), "42\n")?;
                    0
                }
                _ => panic!(
                    "unexpected Podman command after an early app exit: {}",
                    args.join(" ")
                ),
            })
        }

        fn pause(&mut self, _seconds: u64) {}
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn runs_sharing_a_parent_read_only_their_own_readiness_and_exit_files() {
        let parent = std::env::temp_dir().join(format!("contoso-isolation-{}", run_id()));
        fs::create_dir_all(&parent).unwrap();
        let stale = [
            (
                "sample.log",
                "with the password stale-test-placeholder\nContoso Expenses is ready\n",
            ),
            ("app-exit", "0\n"),
            ("browser-exit", "0\n"),
            ("browser.log", "All 16 checks passed.\n"),
        ];
        for (name, text) in stale {
            fs::write(parent.join(name), text).unwrap();
        }
        let options = Options {
            browser_image: "fixture".into(),
            sample_image: "fixture".into(),
            output_directory: parent.clone(),
        };
        let mut results = Vec::new();
        for run in 1..=2 {
            let mut engine = EarlyExit::default();
            let mut out = Vec::new();
            let outcome = execute(&mut engine, &options, workspace_root(), &mut out);
            let text = String::from_utf8(out).unwrap();
            let Outcome::Failed(reason) = &outcome else {
                panic!(
                    "run {run}: expected the current app's early failure, got {outcome:?}\n{text}"
                );
            };
            assert!(
                reason.contains("before it was ready, with exit status 42"),
                "run {run}: {reason}"
            );
            assert!(
                !engine.calls.iter().any(|call| call[0] == "exec"),
                "{:?}",
                engine.calls
            );
            let result = text
                .lines()
                .find_map(|line| line.strip_prefix("Results: "))
                .map(PathBuf::from)
                .expect("the run names its results");
            assert_eq!(
                result.parent().and_then(Path::parent),
                Some(parent.as_path()),
                "run {run}: the receipts are not in a private child of the parent"
            );
            results.push(result);
        }
        assert_ne!(
            results[0], results[1],
            "run 2 reused the receipts directory"
        );
        for (name, text) in stale {
            assert_eq!(
                fs::read_to_string(parent.join(name)).unwrap(),
                text,
                "{name} changed"
            );
        }
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_relative_output_directory_mounts_as_an_absolute_host_path() {
        let relative = PathBuf::from(format!("contoso-relative-{}", run_id()));
        let options = Options {
            browser_image: "fixture".into(),
            sample_image: "fixture".into(),
            output_directory: relative.clone(),
        };
        let mut engine = EarlyExit::default();
        let outcome = execute(&mut engine, &options, workspace_root(), &mut Vec::new());
        let _ = fs::remove_dir_all(&relative);
        assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        let sources: Vec<&str> = engine
            .calls
            .iter()
            .filter(|call| call[0] == "run")
            .flat_map(|call| call.windows(2))
            .filter(|pair| pair[0] == "--volume")
            .filter_map(|pair| pair[1].strip_suffix(":/run/sample"))
            .collect();
        assert!(!sources.is_empty(), "{:?}", engine.calls);
        for source in sources {
            assert!(
                Path::new(source).is_absolute(),
                "Podman would read {source} as a volume name"
            );
            assert!(source.contains(&*relative.to_string_lossy()), "{source}");
        }
    }

    /// A Podman whose sample gets ready, whose browser checks fail, and whose pods never go.
    #[derive(Debug, Default)]
    struct FailedAndLeft;

    impl Engine for FailedAndLeft {
        fn podman(&mut self, args: &[&str], _show: bool) -> io::Result<i32> {
            let receipts = || {
                args.iter()
                    .find_map(|arg| arg.strip_suffix(":/run/sample"))
                    .map(PathBuf::from)
                    .expect("the container mounts its receipts directory")
            };
            Ok(match args {
                ["run", "--detach", ..] => {
                    fs::write(
                        receipts().join("sample.log"),
                        "with the password test-placeholder\nContoso Expenses is ready\n",
                    )?;
                    0
                }
                ["run", "--user", ..] => {
                    fs::write(receipts().join("browser-exit"), "1\n")?;
                    fs::write(receipts().join("browser-log-exit"), "0\n")?;
                    1
                }
                _ => 0,
            })
        }

        fn pause(&mut self, _seconds: u64) {}
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn a_failed_check_with_an_unconfirmed_cleanup_is_unverified_and_keeps_both_reasons() {
        let parent = std::env::temp_dir().join(format!("contoso-left-{}", run_id()));
        let options = Options {
            browser_image: "fixture".into(),
            sample_image: "fixture".into(),
            output_directory: parent.clone(),
        };
        let outcome = execute(
            &mut FailedAndLeft,
            &options,
            workspace_root(),
            &mut Vec::new(),
        );
        let _ = fs::remove_dir_all(&parent);
        let Outcome::Errored(reason) = &outcome else {
            panic!("expected an unverified result, which exits with status 2, got {outcome:?}");
        };
        assert!(reason.contains("The browser checks failed."), "{reason}");
        assert!(
            reason.contains("Podman didn't confirm that the run's pod"),
            "{reason}"
        );
        let mut out = Vec::new();
        let _ = report(&outcome, &mut out);
        assert!(String::from_utf8(out).unwrap().starts_with("ERROR "));
    }

    /// A Podman on Linux, where every check passes, and a container in a pod whose host name
    /// is longer than the kernel's 64-byte limit fails to start with status 126, as crun's
    /// `sethostname: Invalid argument` does. A pod's host name is its name unless
    /// `--hostname` sets one. `browser` sets what the browser container's run reports.
    #[derive(Debug, Default)]
    struct Passing {
        hosts: HashMap<String, String>,
        browser: Browser,
    }

    /// The browser container's statuses, each 0 unless set: the checks' recorded status, `tee`'s
    /// recorded status and the exit code of `podman run`.
    #[derive(Debug, Default)]
    struct Browser {
        checks: i32,
        tee: i32,
        podman: i32,
    }

    impl Engine for Passing {
        fn podman(&mut self, args: &[&str], _show: bool) -> io::Result<i32> {
            let value = |flag: &str| {
                args.windows(2)
                    .find(|pair| pair[0] == flag)
                    .map(|pair| pair[1].to_owned())
            };
            if let ["pod", "create", ..] = args {
                let name = value("--name").expect("a pod has a name");
                let host = value("--hostname").unwrap_or_else(|| name.clone());
                self.hosts.insert(name, host);
                return Ok(0);
            }
            if args[0] != "run" {
                return Ok(match args {
                    ["pod" | "container", "exists", ..] => 1,
                    _ => 0,
                });
            }
            let pod = value("--pod").expect("every container runs in a pod");
            if self.hosts[&pod].len() > 64 {
                return Ok(126);
            }
            let receipts = PathBuf::from(
                args.iter()
                    .find_map(|arg| arg.strip_suffix(":/run/sample"))
                    .expect("the container mounts its receipts directory"),
            );
            let name = value("--name").expect("every container has a name");
            let write = |file: &str, text: &str| fs::write(receipts.join(file), text);
            if name.ends_with("-app") {
                write(
                    "sample.log",
                    "with the password test-placeholder\nContoso Expenses is ready\n",
                )?;
            } else if name.ends_with("-browser") {
                write("browser-exit", &format!("{}\n", self.browser.checks))?;
                write("browser-log-exit", &format!("{}\n", self.browser.tee))?;
                return Ok(self.browser.podman);
            } else if name.ends_with("-squatter") {
                write("busy-port-squatter", "listening")?;
            } else if name.ends_with("-busy-port-sample") {
                write(
                    "busy-port.log",
                    "contoso-expenses-sample: port 5000, which Contoso Expenses needs, is already in use.\n",
                )?;
                write("busy-port-exit", "1\n")?;
            } else if name.ends_with("-missing-package-sample") {
                write(
                    "missing-package.log",
                    "contoso-expenses-sample: the package Microsoft.Identity.Web isn't among the image's packages, and the sample doesn't download packages.\nNuGet reported:\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): /home/dev/.nuget/packages\n",
                )?;
                write("missing-package-exit", "1\n")?;
            }
            Ok(0)
        }

        fn pause(&mut self, _seconds: u64) {}
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn every_check_starts_its_containers_within_the_kernel_host_name_limit() {
        let parent = std::env::temp_dir().join(format!("contoso-passing-{}", run_id()));
        let options = Options {
            browser_image: "fixture".into(),
            sample_image: "fixture".into(),
            output_directory: parent.clone(),
        };
        let mut engine = Passing::default();
        let outcome = execute(&mut engine, &options, workspace_root(), &mut Vec::new());
        let _ = fs::remove_dir_all(&parent);
        assert!(matches!(outcome, Outcome::Passed), "{outcome:?}");
        assert_eq!(engine.hosts.len(), 3, "{:?}", engine.hosts);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn browser_outcome(browser: Browser) -> Outcome {
        let parent = std::env::temp_dir().join(format!("contoso-browser-{}", run_id()));
        let options = Options {
            browser_image: "fixture".into(),
            sample_image: "fixture".into(),
            output_directory: parent.clone(),
        };
        let mut engine = Passing {
            browser,
            ..Passing::default()
        };
        let outcome = execute(&mut engine, &options, workspace_root(), &mut Vec::new());
        let _ = fs::remove_dir_all(&parent);
        outcome
    }

    #[test]
    fn a_passing_receipt_with_a_podman_error_is_unverified() {
        let outcome = browser_outcome(Browser {
            podman: 125,
            ..Browser::default()
        });
        let Outcome::Errored(reason) = &outcome else {
            panic!("expected an unverified result, got {outcome:?}");
        };
        assert!(
            reason.contains("recorded exit status 0, but podman run exited with code 125"),
            "{reason}"
        );
    }

    #[test]
    fn a_failure_to_save_the_browser_output_is_unverified() {
        let outcome = browser_outcome(Browser {
            tee: 1,
            ..Browser::default()
        });
        let Outcome::Errored(reason) = &outcome else {
            panic!("expected an unverified result, got {outcome:?}");
        };
        assert!(reason.contains("tee exited with status 1"), "{reason}");
        assert!(!reason.contains("also failed"), "{reason}");

        let outcome = browser_outcome(Browser {
            checks: 1,
            tee: 1,
            podman: 1,
        });
        let Outcome::Errored(reason) = &outcome else {
            panic!("expected an unverified result, got {outcome:?}");
        };
        assert!(reason.contains("tee exited with status 1"), "{reason}");
        assert!(
            reason.contains("the browser checks also failed (exit status 1)"),
            "{reason}"
        );
    }

    #[cfg(unix)]
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn the_browser_container_exits_with_the_checks_status_and_records_tees() {
        let script = |checks: &str, tee: &str| {
            let fake = std::env::temp_dir().join(format!("contoso-wrapper-{}", run_id()));
            let script = BROWSER_SCRIPT
                .replace(
                    "node /run/browser/checks.mjs",
                    &format!("( echo checks; exit {checks} )"),
                )
                .replace("tee ", &format!("{tee} "))
                .replace("/run/sample", &fake.to_string_lossy());
            fs::create_dir_all(&fake).unwrap();
            let status = Command::new("bash")
                .args(["-c", &script])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .expect("bash runs");
            let read = |name: &str| {
                fs::read_to_string(fake.join(name))
                    .unwrap()
                    .trim()
                    .to_owned()
            };
            let result = (
                status.code(),
                read("browser-exit"),
                read("browser-log-exit"),
            );
            fs::remove_dir_all(&fake).unwrap();
            result
        };
        assert_eq!(script("0", "tee"), (Some(0), "0".into(), "0".into()));
        assert_eq!(script("3", "tee"), (Some(3), "3".into(), "0".into()));
        assert_eq!(
            script("0", "sh -c 'cat >/dev/null; exit 4' --"),
            (Some(0), "0".into(), "4".into())
        );
    }

    fn parse_error(args: &[&str]) -> String {
        parse(args.iter().map(OsString::from)).expect_err("the arguments are invalid")
    }

    #[test]
    fn both_images_are_required_once() {
        assert!(parse_error(&["--sample-image", "s"]).contains("--browser-image"));
        assert!(parse_error(&["--browser-image", "b"]).contains("--sample-image"));
        assert_eq!(
            parse_error(&[
                "--browser-image",
                "b",
                "--browser-image",
                "c",
                "--sample-image",
                "s"
            ]),
            USAGE
        );
    }

    #[test]
    fn a_missing_package_passes_only_with_nugets_offline_error() {
        let stop = "contoso-expenses-sample: the app needs the package Microsoft.Identity.Web, which isn't among the packages the image prepared in /home/dev/.nuget/packages. The sample doesn't download packages: rebuild the dev container image.";
        let offline = "NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): /home/dev/.nuget/packages";
        assert!(stopped_without_a_download(&format!(
            "{stop}\n  {offline}\n"
        )));
        // The launcher's message alone doesn't show where NuGet looked.
        assert!(!stopped_without_a_download(stop));
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  {offline}\n  NU1301: Unable to load the service index for source https://api.nuget.org/v3/index.json.\n"
        )));
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): https://api.nuget.org/v3/index.json\n"
        )));
        // NU1101 for a longer package ID with the same prefix isn't NU1101 for the package.
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  NU1101: Unable to find package Microsoft.Identity.Web.UI. No packages exist with this id in source(s): /home/dev/.nuget/packages\n"
        )));
        // NU1101 from another local source, alone or with the prepared folder, doesn't show that
        // restore searched only the prepared folder.
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): /tmp/other-packages\n"
        )));
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): /home/dev/.nuget/packages, /tmp/other-packages\n"
        )));
        assert!(!stopped_without_a_download(&format!(
            "{stop}\n  NU1101: Unable to find package Microsoft.Identity.Web. No packages exist with this id in source(s): /home/dev/.nuget/packages-other\n"
        )));
    }
}
