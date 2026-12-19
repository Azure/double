//! Runs the Contoso Expenses sample against Azure Double, signs both fictional users in through
//! Microsoft Edge, and checks Adele's sign-out, as `tests/acceptance/contoso-dotnet-sample/README.md` describes.
//!
//! The sample's dev container image runs the sample's one command, `./run.sh`, and the portal
//! check image runs `browser/checks.mjs`. Both run in one pod with no network. Each run writes
//! to its own child of the output directory, so a run never reads another run's readiness or
//! exit files.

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
const CONTAINERFILE: &str = "samples/contoso-dotnet/.devcontainer/Containerfile";
const BROWSER: &str = "tests/acceptance/contoso-dotnet-sample/browser";
/// The readiness wait checks every two seconds for about 10 minutes.
const POLLS: u32 = 300;
const POLL_SECONDS: u64 = 2;
const READY: &str = "Contoso Expenses is ready";
const PASSED: &str = "The sample signed both users in through Azure Double and showed their accounts, and signing Adele out ended her session.";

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
fn share(_private: &Path, _directory: &Path) -> io::Result<()> {
    Ok(())
}

/// The resources one run creates, so cleanup removes exactly those.
struct Run<'a> {
    engine: &'a mut dyn Engine,
    pod: String,
    label: String,
    volume: String,
    pod_created: bool,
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

    /// Removes only this run's pod, with its containers, and its volume. Returns the reason
    /// for any leftover.
    fn cleanup(&mut self, out: &mut dyn Write) -> Option<String> {
        let mut leftover = None;
        if self.pod_created {
            let pod = self.pod.clone();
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
                leftover = Some(format!(
                    "Podman didn't confirm that the run's pod {pod} is gone."
                ));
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
    for required in [format!("{SAMPLE}/run.sh"), CONTAINERFILE.to_owned()] {
        if !root.join(&required).is_file() {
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
        pod_created: false,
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

    let (pod, label, volume) = (run.pod.clone(), run.label.clone(), run.volume.clone());
    let sample_log = receipts.path("sample.log");
    // --rm removes each container and its log when it stops, so each container writes its
    // output and exit status to the receipts directory.
    let bind = format!("{}:/run/sample", receipts.directory.display());
    let common = [
        "--rm",
        "--init",
        "--pull=never",
        "--pod",
        &pod,
        "--label",
        &label,
        "--volume",
        &bind,
    ];

    create_pod(run, &pod, &label, &volume)?;
    let app = format!("{pod}-app");
    let sample_root = format!("{volume}:/run/contoso-root:U");
    let sample = format!("{}:/sample:ro", root.join(SAMPLE).display());
    let mut args = vec!["run", "--detach", "--name", &app];
    args.extend(common);
    args.extend([
        "--volume",
        &sample_root,
        "--volume",
        &sample,
        &options.sample_image,
        "bash",
        "-c",
        r#"{ cp -R /sample "$HOME/contoso-dotnet" && "$HOME/contoso-dotnet/run.sh"; } 2>&1 | tee /run/sample/sample.log; status=${PIPESTATUS[0]}; echo $status >/run/sample/app-exit; exit $status"#,
    ]);
    run.podman(&args)?;

    let log = wait_until_ready(run, &app, receipts)?;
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
    let browser_root = format!("{volume}:/run/contoso-root:ro");
    let checks = format!("{}:/run/browser:ro", root.join(BROWSER).display());
    let secret = format!("SIGN_IN_PASSWORD={password}");
    let mut args = vec!["run", "--user", "dev", "--name", &browser];
    args.extend(common);
    args.extend([
        "--volume",
        &browser_root,
        "--volume",
        &checks,
        "--env",
        &secret,
        &options.browser_image,
        "sh",
        "-c",
        "{ node /run/browser/checks.mjs; echo $? >/run/sample/browser-exit; } 2>&1 | tee /run/sample/browser.log",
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
    if checked != podman_status {
        let _ = writeln!(
            out,
            "podman run exited with code {podman_status}; the result uses the browser checks' recorded status, {checked}."
        );
    }
    if checked != 0 {
        return Err(Outcome::Failed("The browser checks failed.".into()));
    }
    Ok(())
}

/// Creates this run's offline pod and the volume the sample exports its public root to.
fn create_pod(run: &mut Run<'_>, pod: &str, label: &str, volume: &str) -> Result<(), Outcome> {
    run.podman(&["volume", "create", "--label", label, volume])?;
    run.volume_created = true;
    run.pod_created = true;
    run.podman(&[
        "pod",
        "create",
        "--name",
        pod,
        "--label",
        label,
        "--network",
        "none",
        "--shm-size",
        "512m",
    ])?;
    Ok(())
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

/// Waits until this run's sample log says the app is ready and returns the log, or reports an
/// early exit or a timeout.
fn wait_until_ready(run: &mut Run<'_>, app: &str, receipts: &Receipts) -> Result<String, Outcome> {
    let sample_log = receipts.path("sample.log");
    let see = || format!("see {}", sample_log.display());
    for poll in 1..=POLLS {
        let log = fs::read_to_string(&sample_log).unwrap_or_default();
        if log.contains(READY) {
            return Ok(log);
        }
        let mut stopped = receipts.exit_status("app-exit");
        let mut answer = 0;
        if stopped.is_none() {
            // podman container exists exits with status 1 once the container is gone. Any other
            // status, as when the engine's connection drops under load, says nothing about the
            // container, so the run waits on.
            answer = run
                .engine
                .podman(&["container", "exists", app], false)
                .unwrap_or(-1);
            if answer == 1 {
                stopped = receipts.exit_status("app-exit");
                if stopped.is_none() {
                    return Err(Outcome::Errored(format!(
                        "The sample container is gone and recorded no exit status; {}",
                        see()
                    )));
                }
            }
        }
        if let Some(status) = stopped {
            return Err(Outcome::Failed(format!(
                "The sample stopped before it was ready, with exit status {status}; {}",
                see()
            )));
        }
        if poll == POLLS {
            return Err(if answer == 0 {
                Outcome::Failed(format!(
                    "The sample wasn't ready within 10 minutes; {}",
                    see()
                ))
            } else {
                Outcome::Errored(format!(
                    "Podman didn't say whether the sample container is running (exit code {answer}); {}",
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
                    1
                }
                _ => 0,
            })
        }

        fn pause(&mut self, _seconds: u64) {}
    }

    #[test]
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
}
