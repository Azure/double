//! Suites with `addresses` that the acceptance check refuses before a harness run or any
//! container starts, for a client run and for a replay.
//!
//! The check reaches Podman through `PATH`. Linked onto `PATH` as `podman`, this test binary
//! stands in for it: it appends each command it gets to the file `PODMAN_CALLS` names, answers
//! `podman info` with `PODMAN_ROOTLESS`, and fails any other command, so a check that went
//! further than it should would show it. A plain test harness lets one binary play both parts.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]

#[path = "../../../../runner/tests/shared/harness.rs"]
mod harness;

use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
/// The tools image the sample suite names by tag.
const TOOLS: &str = "localhost/acceptance-check-tools";
/// A tools image named by a full digest, as a suite with addresses requires. Nothing runs it.
const PINNED: &str = "localhost/acceptance-check-tools@sha256:0000000000000000000000000000000000000000000000000000000000000000";
/// The addresses the sample suite declares.
const DECLARED: &str = "addresses = [\"169.254.169.254/32\", \"169.254.170.2\"]";
/// The variable in which the operator approves the tools image for address setup.
const APPROVED: &str = "ACCEPTANCE_TOOLS_IMAGE";
const ADMISSION: &str = "DOUBLE_FACTORY_ENGINE_ADMISSION";

const TESTS: &[harness::Test] = &[
    (
        "admission_refusal_prevents_engine_use",
        admission_refusal_prevents_engine_use,
    ),
    (
        "admission_is_released_after_a_failed_check",
        admission_is_released_after_a_failed_check,
    ),
    (
        "a_stalled_admission_hook_times_out",
        a_stalled_admission_hook_times_out,
    ),
    (
        "a_release_failure_is_recorded_in_the_acceptance_report",
        a_release_failure_is_recorded_in_the_acceptance_report,
    ),
    (
        "a_rootful_engine_is_refused_before_any_run_starts",
        a_rootful_engine_is_refused_before_any_run_starts,
    ),
    (
        "only_link_local_addresses_are_added",
        only_link_local_addresses_are_added,
    ),
    (
        "addresses_need_a_pinned_tools_image",
        addresses_need_a_pinned_tools_image,
    ),
    (
        "addresses_need_the_approved_tools_image",
        addresses_need_the_approved_tools_image,
    ),
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    match env::current_exe()
        .expect("the test binary has a path")
        .file_stem()
        .and_then(OsStr::to_str)
    {
        Some("podman") => return podman(),
        Some("admission") => return admission(),
        _ => {}
    }
    let args: Vec<String> = env::args().skip(1).collect();
    harness::main(TESTS, &args)
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test stand-in reads its command and log location"
)]
fn admission() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let calls = env::var_os("PODMAN_CALLS").expect("the test names the calls file");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(calls)
        .expect("open the calls file");
    writeln!(file, "{}", args.join(" ")).expect("record the admission call");
    if env::var_os("STALL_SLOT")
        .is_some_and(|verb| args.first().is_some_and(|arg| verb == arg.as_str()))
    {
        std::thread::sleep(std::time::Duration::from_secs(8));
    }
    match args.as_slice() {
        [verb] if verb == "acquire" && env::var_os("REFUSE_SLOT").is_none() => {
            writeln!(io::stdout().lock(), "slot-1").expect("write the lease");
            ExitCode::SUCCESS
        }
        [verb, lease]
            if verb == "release"
                && lease == "slot-1"
                && env::var_os("REFUSE_RELEASE").is_none() =>
        {
            ExitCode::SUCCESS
        }
        _ => {
            writeln!(io::stderr().lock(), "engine busy").expect("write the refusal");
            ExitCode::from(1)
        }
    }
}

/// The stand-in `podman`: records its arguments, answers `info` with `PODMAN_ROOTLESS`, and
/// fails anything else.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn podman() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let calls = env::var_os("PODMAN_CALLS").expect("the test names the calls file");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(calls)
        .expect("open the calls file");
    writeln!(file, "{}", args.join(" ")).expect("record the call");
    if args.first().is_some_and(|arg| arg == "info") {
        let answer = env::var("PODMAN_ROOTLESS").unwrap_or_default();
        writeln!(io::stdout().lock(), "{answer}").expect("answer podman info");
        return ExitCode::SUCCESS;
    }
    writeln!(io::stderr().lock(), "the stand-in runs only podman info").expect("write the refusal");
    ExitCode::from(125)
}

/// A test's own folder, with the stand-in on its `PATH`. Removed when the test ends, whether it
/// passes or not.
struct Folder {
    root: PathBuf,
    bin: PathBuf,
}

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("refused-{}-{test}", std::process::id());
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create the test folder");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        fs::copy(
            fixtures.join("addresses-pack.json"),
            root.join("addresses-pack.json"),
        )
        .expect("place the pack");
        // The temporary folder can be on another file system, so the stand-in is linked beside
        // the built test binary, as a folder of its own.
        let executable = env::current_exe().expect("the test binary has a path");
        let bin = executable.with_file_name(&name);
        let _ = fs::remove_dir_all(&bin);
        fs::create_dir(&bin).expect("create the stand-in folder");
        let podman = bin.join(format!("podman{}", env::consts::EXE_SUFFIX));
        fs::hard_link(&executable, podman).expect("link the stand-in");
        Self { root, bin }
    }

    /// Writes the sample suite with each `(from, to)` replacement applied once.
    fn suite(&self, edits: &[(&str, &str)]) -> PathBuf {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut text =
            fs::read_to_string(fixtures.join("addresses.toml")).expect("read the sample suite");
        for (from, to) in edits {
            assert!(text.contains(from), "the sample suite has no `{from}`");
            text = text.replacen(from, to, 1);
        }
        let path = self.root.join("suite.toml");
        fs::write(&path, text).expect("write the suite");
        path
    }

    fn calls(&self) -> PathBuf {
        self.root.join("calls")
    }

    fn report(&self) -> PathBuf {
        self.root.join("report.json")
    }

    /// Runs the check on `suite` with the stand-in first on `PATH`, answering `rootless`, with
    /// the suite's pinned tools image approved.
    fn check(&self, suite: &Path, rootless: &str) -> Output {
        self.invoke(suite, rootless, Some(PINNED), &[])
    }

    /// Runs the check on `suite` with the stand-in first on `PATH`, answering `rootless`, with
    /// `approved` as the operator's approved tools image and `extra` after the other arguments.
    fn invoke(
        &self,
        suite: &Path,
        rootless: &str,
        approved: Option<&str>,
        extra: &[&OsStr],
    ) -> Output {
        self.command(suite, rootless, approved, extra)
            .output()
            .expect("start the acceptance check")
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment"
    )]
    fn command(
        &self,
        suite: &Path,
        rootless: &str,
        approved: Option<&str>,
        extra: &[&OsStr],
    ) -> Command {
        let _ = fs::remove_file(self.calls());
        let _ = fs::remove_file(self.report());
        let path = env::var_os("PATH").unwrap_or_default();
        let path =
            env::join_paths(std::iter::once(self.bin.clone()).chain(env::split_paths(&path)))
                .expect("join PATH");
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command
            .args(["--image", IMAGE, "--suite"])
            .arg(suite)
            .arg("--report")
            .arg(self.report())
            .args(extra)
            .env("PATH", path)
            .env("PODMAN_CALLS", self.calls())
            .env("PODMAN_ROOTLESS", rootless)
            .env_remove(ADMISSION)
            .env_remove(APPROVED);
        if let Some(approved) = approved {
            command.env(APPROVED, approved);
        }
        command
    }

    /// Writes a replay plan whose setup assigns nothing and whose one demonstration prints a
    /// word, which the check would run if it got that far.
    fn plan(&self) -> PathBuf {
        let path = self.root.join("plan.json");
        let plan = r#"{"setup": [], "demonstrations": ["echo replayed"]}"#;
        fs::write(&path, plan).expect("write the plan");
        path
    }

    /// Asserts the check exited 2 with `message` first on standard error, started no run,
    /// wrote no report, and made exactly the `calls` to Podman.
    fn refused(&self, output: &Output, message: &str, calls: &str, case: &str) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{case}: {stderr}");
        assert!(stderr.starts_with(message), "{case}: {stderr}");
        assert!(
            !stderr.contains("Run ID:"),
            "{case}: no run starts: {stderr}"
        );
        assert!(
            !self.report().exists(),
            "{case}: no report for a run that can't start"
        );
        let recorded = fs::read_to_string(self.calls()).unwrap_or_default();
        assert_eq!(recorded, calls, "{case}: the check's calls to Podman");
    }
}

fn with_admission(name: &str, refuse: bool, stall: Option<&str>) -> (Folder, Output) {
    let folder = Folder::new(name);
    let suite = folder.suite(&[(
        &format!("tools = \"{TOOLS}\""),
        &format!("tools = \"{PINNED}\""),
    )]);
    let hook = folder
        .bin
        .join(format!("admission{}", env::consts::EXE_SUFFIX));
    fs::hard_link(
        folder
            .bin
            .join(format!("podman{}", env::consts::EXE_SUFFIX)),
        &hook,
    )
    .expect("link the admission stand-in");
    let plan = folder.plan();
    let mut command = folder.command(
        &suite,
        "false",
        Some(PINNED),
        &[OsStr::new("--replay"), plan.as_os_str()],
    );
    command
        .env(ADMISSION, hook)
        .env_remove("REFUSE_SLOT")
        .env_remove("REFUSE_RELEASE")
        .env_remove("STALL_SLOT")
        .env("DOUBLE_FACTORY_ENGINE_ADMISSION_TIMEOUT_SECONDS", "1");
    if refuse {
        command.env("REFUSE_SLOT", "1");
    }
    if let Some(verb) = stall {
        command.env("STALL_SLOT", verb);
    }
    let output = command.output().expect("start the acceptance check");
    (folder, output)
}

fn admission_refusal_prevents_engine_use() {
    let (folder, output) = with_admission("admission-refusal", true, None);
    folder.refused(&output, "engine admission", "acquire\n", "refused lease");
    assert!(String::from_utf8_lossy(&output.stderr).contains("engine busy"));
}

fn admission_is_released_after_a_failed_check() {
    let (folder, output) = with_admission("admission-release", false, None);
    assert_eq!(output.status.code(), Some(2));
    let calls = fs::read_to_string(folder.calls()).expect("read the calls");
    assert!(calls.starts_with("acquire\ninfo "), "{calls}");
    assert!(calls.ends_with("\nrelease slot-1\n"), "{calls}");
}

fn a_stalled_admission_hook_times_out() {
    let (folder, output) = with_admission("admission-stalled-acquire", false, Some("acquire"));
    folder.refused(&output, "engine admission", "acquire\n", "stalled acquire");
    assert!(String::from_utf8_lossy(&output.stderr).contains("acquire timed out"));
    let (_, output) = with_admission("admission-stalled-release", false, Some("release"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("rootless"), "{stderr}");
    assert!(stderr.contains("release timed out"), "{stderr}");
}

fn a_release_failure_is_recorded_in_the_acceptance_report() {
    let folder = Folder::new("admission-report");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut pack: serde_json::Value = serde_json::from_slice(
        &fs::read(fixtures.join("counts-pack.json")).expect("read the trace fixture"),
    )
    .expect("parse the trace fixture");
    pack["scenarios"]
        .as_array_mut()
        .expect("read scenarios")
        .retain(|scenario| scenario["case"]["id"] != "product-answers");
    fs::write(folder.root.join("counts-pack.json"), pack.to_string())
        .expect("write the trace fixture with one omitted scenario");
    let suite = folder.root.join("counts.toml");
    fs::copy(fixtures.join("counts.toml"), &suite).expect("copy the suite");
    let hook = folder
        .bin
        .join(format!("admission{}", env::consts::EXE_SUFFIX));
    fs::hard_link(
        folder
            .bin
            .join(format!("podman{}", env::consts::EXE_SUFFIX)),
        &hook,
    )
    .expect("link the admission stand-in");
    let output = folder
        .command(&suite, "true", None, &[])
        .env(ADMISSION, hook)
        .env("DOUBLE_FACTORY_ENGINE_ADMISSION_TIMEOUT_SECONDS", "5")
        .env("REFUSE_RELEASE", "1")
        .env_remove("REFUSE_SLOT")
        .env_remove("STALL_SLOT")
        .output()
        .expect("run acceptance");
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(folder.report()).expect("read acceptance report"))
            .expect("parse acceptance report");
    assert_eq!(report["accepted"], false);
    let reasons = report["reasons"].as_array().expect("read reasons");
    assert!(
        reasons
            .iter()
            .any(|reason| reason.as_str().is_some_and(|s| s.contains("has no case"))),
        "{report}"
    );
    assert!(
        reasons.iter().any(|reason| reason
            .as_str()
            .is_some_and(|s| s.contains("engine admission: release"))),
        "{report}"
    );
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
        let _ = fs::remove_dir_all(&self.bin);
    }
}

fn a_rootful_engine_is_refused_before_any_run_starts() {
    let folder = Folder::new("rootful");
    let suite = folder.suite(&[(
        &format!("tools = \"{TOOLS}\""),
        &format!("tools = \"{PINNED}\""),
    )]);
    // Rootful Podman answers false; an engine that gives no answer is refused too. The check asks
    // Podman only whether it runs rootless, for a client run and for a replay alike.
    let plan = folder.plan();
    let replay = [OsStr::new("--replay"), plan.as_os_str()];
    for (mode, extra) in [("run", &[][..]), ("replay", &replay[..])] {
        for answer in ["false", ""] {
            let output = folder.invoke(&suite, answer, Some(PINNED), extra);
            let message = format!(
                "a suite with addresses runs only on rootless Podman, which keeps the setup \
                 container's NET_ADMIN inside the user's namespace; Podman reports rootless \
                 {answer:?}\n"
            );
            let calls = "info --format {{.Host.Security.Rootless}}\n";
            folder.refused(&output, &message, calls, &format!("{mode} {answer:?}"));
        }
    }
}

fn only_link_local_addresses_are_added() {
    // A public address on the loopback interface would answer calls meant to leave the host, and
    // a loopback or wider range is either already local or larger than one endpoint. The suite
    // file itself is refused, so the check never asks Podman anything, even on a rootless engine.
    let folder = Folder::new("link-local");
    let pinned = format!("tools = \"{PINNED}\"");
    for address in [
        "1.1.1.1",
        "10.0.0.1/32",
        "127.0.0.2",
        "169.254.0.0/16",
        "169.254.169.254/24",
        "fe80::1",
        "169.254.169.254; ip link",
    ] {
        let with = format!("addresses = [\"{address}\"]");
        let tools = format!("tools = \"{TOOLS}\"");
        let suite = folder.suite(&[(DECLARED, &with), (&tools, &pinned)]);
        let output = folder.check(&suite, "true");
        let message =
            format!("address {address} is not a single link-local IPv4 address in 169.254.0.0/16");
        folder.refused(&output, &message, "", address);
    }
}

fn addresses_need_a_pinned_tools_image() {
    // The setup container runs from the tools image with NET_ADMIN, so a suite that adds
    // addresses names that image by its name and a full digest, as Podman gives a local build.
    // A digest with no image name, a name that isn't an image name, and a digest in capitals are
    // refused too, before Podman sees them.
    let folder = Folder::new("pinned");
    let named = format!("tools = \"{TOOLS}\"");
    let zeros = "0".repeat(64);
    for tools in [
        TOOLS.to_owned(),
        format!("{TOOLS}:latest"),
        format!("{TOOLS}@sha256:"),
        format!("{TOOLS}@sha256:4d3592bd"),
        format!("{TOOLS}@sha256:{}", "A".repeat(64)),
        format!("@sha256:{zeros}"),
        format!(" @sha256:{zeros}"),
        format!("Local/Tools@sha256:{zeros}"),
    ] {
        let unpinned = format!("tools = \"{tools}\"");
        let suite = folder.suite(&[(&named, &unpinned)]);
        let output = folder.check(&suite, "true");
        let message = "a suite with addresses names its tools image by digest: set tools to the \
                       image name, @, and the full digest Podman prints, sha256: and 64 lowercase \
                       hexadecimal digits";
        folder.refused(&output, message, "", &tools);
    }
}

fn addresses_need_the_approved_tools_image() {
    // The suite names the tools image that gets NET_ADMIN, so the check runs it only when the
    // operator approves that same image in ACCEPTANCE_TOOLS_IMAGE. Without an approval, with an
    // approval that isn't a digest reference, or with another valid digest, the check exits 2
    // before it asks Podman anything, for a client run and for a replay alike.
    let folder = Folder::new("approved");
    let suite = folder.suite(&[(
        &format!("tools = \"{TOOLS}\""),
        &format!("tools = \"{PINNED}\""),
    )]);
    let other = format!("{TOOLS}@sha256:{}", "1".repeat(64));
    let plan = folder.plan();
    let replay = [OsStr::new("--replay"), plan.as_os_str()];
    for (mode, extra) in [("run", &[][..]), ("replay", &replay[..])] {
        let missing = "a suite with addresses runs its tools image with NET_ADMIN, so the \
                       operator approves that image: set ACCEPTANCE_TOOLS_IMAGE"
            .to_owned();
        let output = folder.invoke(&suite, "true", None, extra);
        folder.refused(&output, &missing, "", &format!("{mode} with no approval"));
        let output = folder.invoke(&suite, "true", Some(""), extra);
        folder.refused(
            &output,
            &missing,
            "",
            &format!("{mode} with an empty approval"),
        );
        let tagged = format!("{TOOLS}:latest");
        let output = folder.invoke(&suite, "true", Some(&tagged), extra);
        let message = "ACCEPTANCE_TOOLS_IMAGE names the approved tools image by digest";
        folder.refused(&output, message, "", &format!("{mode} with a tag"));
        let output = folder.invoke(&suite, "true", Some(&other), extra);
        let message = format!(
            "the suite's tools image {PINNED} isn't the image ACCEPTANCE_TOOLS_IMAGE approves, \
             {other}\n"
        );
        folder.refused(
            &output,
            &message,
            "",
            &format!("{mode} with another digest"),
        );
    }
}
