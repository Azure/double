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
    let scratch = Scratch::new("acceptance")?;
    let report = scratch.file("report.json");
    let mut command = acceptance_check(contract)?;
    command
        .args(["--image", &image, "--suite", &suite, "--report"])
        .arg(&report)
        .arg("--control");
    finish(command, &scratch, &report)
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
    let scratch = Scratch::new("replay")?;
    let plan = scratch.file("plan.json");
    fs::write(
        &plan,
        json!({ "setup": setup, "demonstrations": commands }).to_string(),
    )
    .map_err(|error| format!("cannot write {}: {error}", plan.display()))?;
    let report = scratch.file("report.json");
    let mut command = acceptance_check(contract)?;
    command
        .arg("--replay")
        .arg(&plan)
        .args(["--image", &image, "--suite", &suite, "--report"])
        .arg(&report);
    finish(command, &scratch, &report)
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

/// The folder, inside the run's folder, where the client tests keep the report of their run.
const CLIENT_VIEW: &str = "client-view";

/// The name of the report the client tests keep in [`CLIENT_VIEW`].
const CLIENT_REPORT: &str = "client-tests.json";

/// Runs the released clients of the suite the controls name against the emulator image the
/// package selection pinned by digest, through `acceptance` with the control run, offline. Keeps
/// the report at `client-view/client-tests.json` in the folder of the run that retains the
/// package selection, prints it, and exits 0 whether or not the scenarios passed: the report is
/// the evidence a later step classifies. A report counts as a run only with a run ID and a
/// scenario a client runner reported. When the clients can't run (no `acceptance`, no engine, no
/// local image, no pinned image, no suite or one outside the repository, no run, a package
/// selection that resolves outside its run or through a link that leads nowhere, a run or
/// client-view folder that is a link, a client-view that leads outside the run, `acceptance`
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
            let kept = kept_report(&run)?;
            selected_in(package, &run)?;
            match fs::remove_file(&kept) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("cannot remove {}: {error}", kept.display()));
                }
                _ => {}
            }
            run_clients(package, controls, contract, &run)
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

/// Runs the client tests and keeps their report in `run`'s client-view folder; returns the
/// report.
fn run_clients(
    package: &Path,
    controls: &Path,
    contract: u8,
    run: &Path,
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
    let scratch = Scratch::new("client-tests")?;
    let report = scratch.file("report.json");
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
    let written = fs::read(&report).map(|written| keep_log(written, &scratch));
    drop(scratch);
    match status?.code() {
        Some(0 | 1) => {}
        Some(code) => return Err(format!("`acceptance` couldn't run the suite (exit {code})")),
        None => return Err("`acceptance` was stopped".to_owned()),
    }
    let written = written.map_err(|error| format!("`acceptance` wrote no report: {error}"))??;
    reached(&written)?;
    let view = run.join(CLIENT_VIEW);
    fs::create_dir_all(&view)
        .map_err(|error| format!("cannot create {}: {error}", view.display()))?;
    let kept = kept_report(run)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&kept)
        .and_then(|mut file| file.write_all(&written))
        .map_err(|error| format!("cannot write {}: {error}", kept.display()))?;
    Ok(written)
}

/// The path of the report the client tests keep in `run`'s client-view folder. It refuses a run
/// folder or a client-view that is a link or isn't a folder, and a client-view that resolves
/// outside `run`, so the client tests never remove or write another run's report.
fn kept_report(run: &Path) -> Result<PathBuf, String> {
    own_folder(run)?;
    let view = run.join(CLIENT_VIEW);
    match fs::symlink_metadata(&view) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        _ => {
            own_folder(&view)?;
            let inside = match (fs::canonicalize(&view), fs::canonicalize(run)) {
                (Ok(view), Ok(run)) => view.starts_with(run),
                _ => false,
            };
            if !inside {
                return Err(format!("{} isn't inside {}", view.display(), run.display()));
            }
        }
    }
    Ok(view.join(CLIENT_REPORT))
}

/// Refuses `folder` when it is a link, a junction included, or isn't a folder.
fn own_folder(folder: &Path) -> Result<(), String> {
    match fs::symlink_metadata(folder) {
        Err(error) => Err(format!("cannot read {}: {error}", folder.display())),
        Ok(found) if found.file_type().is_symlink() => Err(format!(
            "{} is a link; the client tests keep their report only in the run's own folder",
            folder.display()
        )),
        Ok(found) if !found.is_dir() => Err(format!("{} isn't a folder", folder.display())),
        Ok(_) => Ok(()),
    }
}

/// Refuses a package selection that resolves outside `run`, through a link anywhere on its path,
/// so the client tests read the selection of the same run that keeps their report. A selection
/// that doesn't exist is judged by the nearest folder on its path that does, so a missing
/// selection in the run still lets the client tests clear the run's old report before they fail.
/// A part of the path that is there but doesn't resolve, a link that leads nowhere, is refused:
/// where it would lead can't be shown to be inside `run`.
fn selected_in(package: &Path, run: &Path) -> Result<(), String> {
    let folder = fs::canonicalize(run)
        .map_err(|error| format!("cannot resolve {}: {error}", run.display()))?;
    let mut path = package;
    let file = loop {
        match fs::canonicalize(path) {
            Ok(file) => break file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if fs::symlink_metadata(path).is_ok() {
                    return Err(format!(
                        "{} is a link that leads nowhere, so it can't be shown to be inside {}",
                        path.display(),
                        run.display()
                    ));
                }
                path = path
                    .parent()
                    .ok_or_else(|| format!("cannot resolve {}: {error}", package.display()))?;
            }
            Err(error) => return Err(format!("cannot resolve {}: {error}", path.display())),
        }
    };
    if file.starts_with(&folder) {
        Ok(())
    } else {
        Err(format!(
            "{} resolves to {}, outside {}",
            path.display(),
            file.display(),
            run.display()
        ))
    }
}

/// Whether `suite` is a path relative to the repository that stays inside it: not absolute, and
/// with no `..` part, in either separator.
fn repository_path(suite: &str) -> bool {
    !Path::new(suite).is_absolute()
        && !suite.starts_with(['/', '\\'])
        && suite.get(1..2).is_none_or(|colon| colon != ":")
        && suite.split(['/', '\\']).all(|part| part != "..")
}

/// Checks that the report shows a released client reached the product: a run ID and a scenario a
/// runner reported. `acceptance` exits 1 both when scenarios fail and when no client ran (a
/// required scenario doesn't trace, a client version differs, or a boundary probe fails); only
/// the first is a run.
fn reached(report: &[u8]) -> Result<(), String> {
    let report: Value = serde_json::from_slice(report)
        .map_err(|error| format!("`acceptance` wrote a report that isn't JSON: {error}"))?;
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
fn pinned(selection: &Value) -> Result<String, String> {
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

/// A folder this invocation creates in the temporary directory for the files it hands
/// `acceptance`, open only to its user where the platform has permissions, and removed when
/// dropped. A name already taken, even by a folder an interrupted run with the same process ID
/// left, is skipped, so a file read from the folder is one this invocation's command wrote.
struct Scratch(PathBuf);

impl Scratch {
    /// Creates a new folder named for `purpose` and this process.
    #[expect(
        clippy::disallowed_methods,
        reason = "tooling reads its configuration from its own command line and environment"
    )]
    fn new(purpose: &str) -> Result<Self, String> {
        let temp = std::env::temp_dir();
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        for attempt in 0..1000_u32 {
            let folder = temp.join(format!(
                "factory-{purpose}-{}-{attempt}",
                std::process::id()
            ));
            match builder.create(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(format!("cannot create {}: {error}", folder.display()));
                }
            }
        }
        Err(format!(
            "cannot create a scratch folder in {}",
            temp.display()
        ))
    }

    /// The file `name` in the folder.
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The report `written` after the build image's provisioning log, which `acceptance` keeps
/// beside its report and names in `provision_log`, is moved out of `scratch` to the temporary
/// directory, under the scratch folder's name and its own, and `provision_log` names it there, so
/// the log outlives `scratch`. A report that isn't JSON, or names no log in `scratch`, is
/// returned as it was.
fn keep_log(written: Vec<u8>, scratch: &Scratch) -> Result<Vec<u8>, String> {
    let Ok(mut report) = serde_json::from_slice::<Value>(&written) else {
        return Ok(written);
    };
    let Some(log) = report["provision_log"].as_str().map(PathBuf::from) else {
        return Ok(written);
    };
    let Some(name) = log.file_name().filter(|_| log.starts_with(&scratch.0)) else {
        return Ok(written);
    };
    let mut kept = scratch.0.clone().into_os_string();
    kept.push("-");
    kept.push(name);
    let kept = PathBuf::from(kept);
    fs::rename(&log, &kept).map_err(|error| {
        format!(
            "cannot keep the provisioning log {}: {error}",
            log.display()
        )
    })?;
    report["provision_log"] = json!(kept);
    serde_json::to_vec_pretty(&report).map_err(|error| format!("cannot print the report: {error}"))
}

/// Runs the `acceptance` command, prints the report it wrote to `report` in `scratch`, or its
/// standard output when it wrote none, with the provisioning log kept, and returns its exit
/// status.
fn finish(mut command: Command, scratch: &Scratch, report: &Path) -> Result<ExitCode, String> {
    let ran = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run `acceptance`: {error}"))?;
    let written = fs::read(report).unwrap_or(ran.stdout);
    let _ = fs::remove_file(report);
    let written = keep_log(written, scratch)?;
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
