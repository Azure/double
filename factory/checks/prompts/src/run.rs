//! The modes that run the acceptance check: on the package an evaluation built, and to replay a
//! service page's demonstrations on the image acceptance accepted.
use crate::{read_json, scope::text};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

/// A command for `program` found on `PATH`. Setting `PATH` explicitly makes Windows search it
/// before the directory `prompts` runs from, so a stale build beside `prompts` isn't used.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub(crate) fn on_path(program: &str) -> Command {
    let mut command = Command::new(program);
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command.stdin(Stdio::null());
    command
}

/// The contract from which the acceptance check runs its cargo commands in the pinned build image.
const BUILD_IMAGE: u8 = 13;

/// The `acceptance` command, which under `contract` 13 or later runs its cargo commands in the
/// pinned build image, unless `DOUBLE_ACCEPTANCE_HOST_CARGO=1` opts out and keeps the host's cargo.
/// `DOUBLE_ACCEPTANCE_BUILD_IMAGE=1` opts a run on an earlier contract in; it changes only where
/// cargo runs, not what is checked. Setting both is an error.
/// `DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS=1` passes `--disable-selinux-labels`, which the
/// check accepts only in the build image.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn acceptance_check(contract: u8) -> Result<Command, String> {
    let set = |name| std::env::var_os(name).is_some_and(|value| value == "1");
    let host = set("DOUBLE_ACCEPTANCE_HOST_CARGO");
    let image = set("DOUBLE_ACCEPTANCE_BUILD_IMAGE");
    if host && image {
        return Err("DOUBLE_ACCEPTANCE_HOST_CARGO=1 and DOUBLE_ACCEPTANCE_BUILD_IMAGE=1 are both set; \
             set at most one: the first keeps the host's cargo, the second runs cargo in the build image"
            .to_owned());
    }
    let mut command = on_path("acceptance");
    if image || (contract >= BUILD_IMAGE && !host) {
        command.arg("--build-image");
    }
    if set("DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS") {
        command.arg("--disable-selinux-labels");
    }
    Ok(command)
}

/// Runs `acceptance` on the image and suite the evaluation recorded, with the control run,
/// prints its report, and returns its exit status, so a rejection reaches the runner as a
/// failed command.
pub(crate) fn acceptance(evaluation: &Path, contract: u8) -> Result<ExitCode, String> {
    let (image, suite) = package(evaluation)?;
    let image = image.ok_or("the evaluation records no package.image")?;
    let report = scratch("acceptance");
    let mut command = acceptance_check(contract)?;
    command
        .args(["--image", &image, "--suite", &suite, "--report"])
        .arg(&report)
        .arg("--control");
    finish(command, &report)
}

/// Replays the demonstrations of the page the docs output names on the image the acceptance
/// report accepted, with the suite the evaluation recorded, through `acceptance --replay`. Prints
/// the transcript and returns the check's exit status.
pub(crate) fn replay(
    docs: &Path,
    evaluation: &Path,
    acceptance: &Path,
    contract: u8,
) -> Result<ExitCode, String> {
    let docs = json(docs)?;
    let doc = text(&docs, "doc");
    if doc.is_empty() {
        return Err("the docs output names no doc".to_owned());
    }
    let page = fs::read_to_string(doc).map_err(|error| format!("cannot read {doc}: {error}"))?;
    let commands: Vec<String> = crate::docs::demonstrations(&page.replace("\r\n", "\n"))
        .into_iter()
        .map(|shown| shown.command)
        .collect();
    let setup = docs.get("setup").cloned().unwrap_or_else(|| json!([]));
    let (_, suite) = package(evaluation)?;
    let image = text(&json(acceptance)?, "product").to_owned();
    if image.is_empty() {
        return Err("the acceptance report records no product".to_owned());
    }
    let plan = scratch("replay-plan");
    fs::write(
        &plan,
        json!({ "setup": setup, "demonstrations": commands }).to_string(),
    )
    .map_err(|error| format!("cannot write {}: {error}", plan.display()))?;
    let report = scratch("replay");
    let mut command = acceptance_check(contract)?;
    command
        .arg("--replay")
        .arg(&plan)
        .args(["--image", &image, "--suite", &suite, "--report"])
        .arg(&report);
    let finished = finish(command, &report);
    let _ = fs::remove_file(&plan);
    finished
}

fn json(path: &Path) -> Result<Value, String> {
    read_json(path)?.map_err(|error| format!("{} isn't JSON: {error}", path.display()))
}

/// The image and suite an evaluation's `package` records; the suite is required.
fn package(evaluation: &Path) -> Result<(Option<String>, String), String> {
    let evaluation = json(evaluation)?;
    let package = &evaluation["package"];
    let image = Some(text(package, "image").to_owned()).filter(|image| !image.is_empty());
    let suite = text(package, "suite");
    if suite.is_empty() {
        return Err("the evaluation records no package.suite".to_owned());
    }
    Ok((image, suite.to_owned()))
}

/// Where, inside the run's folder, the client tests keep the report of their run.
pub(crate) const CLIENT_REPORT: &str = "client-view/client-tests.json";

/// Runs the released clients of the suite the controls name against the emulator image the
/// package selection pinned by digest, through `acceptance` with the control run, offline. Keeps
/// the report at `client-view/client-tests.json` in the folder of the run that retains the
/// package selection, prints it, and exits 0 whether or not the scenarios passed: the report is
/// the evidence a later step classifies. A report counts as a run only with a run ID and a
/// scenario a client runner reported. When the clients can't run (no `acceptance`, no engine, no
/// local image, no pinned image, no suite or one outside the repository, no run, `acceptance`
/// stopped, exited other than 0 or 1, wrote no report, or ran no client) it leaves no report,
/// prints nothing, says why on standard error, and exits 2.
pub(crate) fn client_tests(
    package: &Path,
    controls: &Path,
    contract: u8,
) -> Result<ExitCode, String> {
    let ran = crate::record::folder(package)
        .ok_or_else(|| format!("no run retains {}", package.display()))
        .and_then(|run| {
            let kept = run.join(CLIENT_REPORT);
            match fs::remove_file(&kept) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("cannot remove {}: {error}", kept.display()));
                }
                _ => {}
            }
            run_clients(package, controls, contract, &kept)
        });
    match ran {
        Ok(report) => {
            io::stdout()
                .lock()
                .write_all(&report)
                .map_err(|error| format!("cannot print the report: {error}"))?;
            Ok(ExitCode::SUCCESS)
        }
        Err(why) => {
            let _ = writeln!(
                io::stderr().lock(),
                "prompts: the client tests didn't run: {why}"
            );
            Ok(ExitCode::from(2))
        }
    }
}

/// Runs the client tests and keeps their report at `kept`; returns the report.
fn run_clients(
    package: &Path,
    controls: &Path,
    contract: u8,
    kept: &Path,
) -> Result<Vec<u8>, String> {
    let image = pinned(&json(package)?)?;
    let suite = text(&json(controls)?, "suite").to_owned();
    if suite.is_empty() {
        return Err("the controls name no suite".to_owned());
    }
    if !repository_path(&suite) {
        return Err(format!(
            "the controls' suite isn't a repository path: {suite}"
        ));
    }
    let report = scratch("client-tests");
    let mut command = acceptance_check(contract)?;
    command
        .args(["--image", &image, "--suite", &suite, "--report"])
        .arg(&report)
        .arg("--control")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let status = command
        .status()
        .map_err(|error| format!("cannot start `acceptance`: {error}"));
    let written = fs::read(&report);
    let _ = fs::remove_file(&report);
    match status?.code() {
        Some(0 | 1) => {}
        Some(code) => return Err(format!("`acceptance` couldn't run the suite (exit {code})")),
        None => return Err("`acceptance` was stopped".to_owned()),
    }
    let written = written.map_err(|error| format!("`acceptance` wrote no report: {error}"))?;
    let report: Value = serde_json::from_slice(&written)
        .map_err(|error| format!("`acceptance` wrote a report that isn't JSON: {error}"))?;
    reached(&report)?;
    if let Some(dir) = kept.parent() {
        fs::create_dir_all(dir)
            .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    }
    fs::write(kept, &written)
        .map_err(|error| format!("cannot write {}: {error}", kept.display()))?;
    Ok(written)
}

/// Whether `suite` is a path relative to the repository that stays inside it: not absolute, and
/// with no `..` part, in either separator.
pub(crate) fn repository_path(suite: &str) -> bool {
    !Path::new(suite).is_absolute()
        && !suite.starts_with(['/', '\\'])
        && suite.get(1..2).is_none_or(|colon| colon != ":")
        && suite.split(['/', '\\']).all(|part| part != "..")
}

/// Checks that the report shows a released client reached the product: a run ID and a scenario a
/// runner reported. `acceptance` exits 1 both when scenarios fail and when no client ran (a
/// required scenario doesn't trace, a client version differs, or a boundary probe fails); only
/// the first is a run.
pub(crate) fn reached(report: &Value) -> Result<(), String> {
    let run = report["run"].as_str().is_some_and(|run| !run.is_empty());
    let ran = report["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|scenario| scenario["runner"].is_object());
    if run && ran {
        return Ok(());
    }
    let reasons: Vec<&str> = report["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    Err(format!(
        "`acceptance` ran no client: {}",
        reasons.join("; ")
    ))
}

/// The image the package selection pinned, as `NAME@DIGEST`: its `package.location` without a
/// tag or digest, and its `package.digest`, the pin select-package records. A tag can move to
/// another image; a digest can't.
pub(crate) fn pinned(selection: &Value) -> Result<String, String> {
    if !crate::official::image(selection) {
        return Err("the package selection pins no container image".to_owned());
    }
    let package = &selection["package"];
    let digest = text(package, "digest");
    if !digest.starts_with("sha256:") {
        return Err("the package selection records no image digest".to_owned());
    }
    let location = text(package, "location");
    let name = location.split_once('@').map_or(location, |(name, _)| name);
    let path_start = name.find('/').map_or(0, |slash| slash + 1);
    let name = match name[path_start..].rfind(':') {
        Some(tag) => &name[..path_start + tag],
        None => name,
    };
    Ok(format!("{name}@{digest}"))
}

/// A file in the temporary directory for this process, named for `purpose`.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn scratch(purpose: &str) -> PathBuf {
    std::env::temp_dir().join(format!("factory-{purpose}-{}.json", std::process::id()))
}

/// Runs the `acceptance` command, prints the report it wrote to `report`, or its standard output
/// when it wrote none, and returns its exit status.
fn finish(mut command: Command, report: &Path) -> Result<ExitCode, String> {
    let ran = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run `acceptance`: {error}"))?;
    let written = fs::read(report).unwrap_or(ran.stdout);
    let _ = fs::remove_file(report);
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&written)
        .map_err(|error| format!("cannot print the report: {error}"))?;
    Ok(match ran.status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(2),
    })
}
