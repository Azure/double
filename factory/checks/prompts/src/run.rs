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
    finish(command, &report, None)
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
    let head = crate::late::git(Path::new("."), &["rev-parse", "--verify", "HEAD"])
        .ok()
        .map(|head| String::from_utf8_lossy(&head).trim().to_owned());
    let finished = finish(command, &report, head.as_deref());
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

/// A file in the temporary directory for this process, named for `purpose`.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn scratch(purpose: &str) -> PathBuf {
    std::env::temp_dir().join(format!("factory-{purpose}-{}.json", std::process::id()))
}

/// Runs the `acceptance` command, prints the report it wrote to `report`, or its standard output
/// when it wrote none, and returns its exit status. A report gains `head` when given.
fn finish(mut command: Command, report: &Path, head: Option<&str>) -> Result<ExitCode, String> {
    let ran = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run `acceptance`: {error}"))?;
    let mut written = fs::read(report).unwrap_or(ran.stdout);
    let _ = fs::remove_file(report);
    if let Some(head) = head
        && let Ok(Value::Object(mut fields)) = serde_json::from_slice(&written)
    {
        fields.insert("head".to_owned(), head.into());
        written = Value::Object(fields).to_string().into_bytes();
    }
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
