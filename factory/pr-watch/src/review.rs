//! Reviews one pull request head with the pr-review workflow and returns the report.
//!
//! The watcher keeps a repository under its state directory. For each review it fetches the
//! trusted branch, the target branch, and the pull request's head into the clone, writes the
//! commits bundle and the `pull-request` input, makes the run's own repository from the trusted
//! branch with `runner isolate`, and runs the workflow with `agent-dispatch`, as
//! docs/factory/workflows/pr-review.md describes. The workflow, the prompt, the agent, and the
//! checks come from the trusted branch, so a pull request stacked on a branch nobody reviewed
//! can't supply anything that runs; that branch's commits reach the agent only in the bundle.
use crate::process::{self, text};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What a review needs to know about the pull request and how to run it.
pub(crate) struct Request<'a> {
    pub(crate) number: u64,
    pub(crate) head: &'a str,
    pub(crate) checks: &'a str,
    pub(crate) pull: &'a crate::github::Pull,
    /// The run's name, unique in the state directory.
    pub(crate) run: String,
}

/// Where the watcher keeps its files, where it fetches from, and the agent program's arguments.
pub(crate) struct Setup<'a> {
    pub(crate) state: &'a Path,
    pub(crate) source: &'a str,
    /// The branch whose workflow, prompt, agent, and checks run, as review.rs's top says.
    pub(crate) trusted: &'a str,
    pub(crate) agent: &'a [String],
}

/// What the workflow returned.
#[derive(Debug, Deserialize)]
pub(crate) struct Review {
    pub(crate) head: String,
    pub(crate) report: String,
}

#[derive(Deserialize)]
struct Status {
    status: String,
    #[serde(default)]
    results: Vec<StepResult>,
}

#[derive(Deserialize)]
struct StepResult {
    output: String,
    passed: bool,
}

/// A run ready to start: the run's repository and its inputs.
pub(crate) struct Prepared {
    run: String,
    dir: PathBuf,
    work: PathBuf,
    input: PathBuf,
    bundle: PathBuf,
}

/// What preparing a review found.
pub(crate) enum Preparation {
    Ready(Prepared),
    /// The review can't run, for the reason given, and nothing went wrong.
    Skip(String),
}

/// The file in the trusted branch that the review runs.
const WORKFLOW: &str = "factory/workflows/pr-review.yaml";

/// Fetches the pull request, its target branch, and the trusted branch and prepares the run, as far as it can go
/// before a watcher claims the head.
pub(crate) fn prepare(setup: &Setup<'_>, request: Request<'_>) -> Result<Preparation, String> {
    let repository = repository(setup)?;
    let number = request.number;
    let branch = &request.pull.base_ref_name;
    let local = format!("review-{number}");
    let target = format!("target-{number}");
    let trusted = format!("trusted-{number}");
    git(
        &repository,
        &[
            "fetch",
            "--quiet",
            "--force",
            "--no-tags",
            setup.source,
            &format!("+refs/heads/{branch}:refs/heads/{target}"),
            &format!("+refs/heads/{}:refs/heads/{trusted}", setup.trusted),
            &format!("+refs/pull/{number}/head:refs/heads/{local}"),
        ],
    )?;
    let head = text("git", &["rev-parse", &local], Some(&repository))?;
    if head != request.head {
        return Ok(Preparation::Skip(format!(
            "the pull request moved to {head}"
        )));
    }
    let listed = text(
        "git",
        &["ls-tree", "--name-only", &trusted, "--", WORKFLOW],
        Some(&repository),
    )?;
    if listed.is_empty() {
        return Ok(Preparation::Skip(format!(
            "the trusted branch `{}` has no {WORKFLOW}",
            setup.trusted
        )));
    }
    let target = text("git", &["rev-parse", &target], Some(&repository))?;
    let base = text("git", &["merge-base", &local, &target], Some(&repository))?;
    let trusted = text("git", &["rev-parse", &trusted], Some(&repository))?;
    // The bundle holds every commit the trusted branch lacks, the target branch's among them.
    let trusted_base = text("git", &["merge-base", &local, &trusted], Some(&repository))?;

    let dir = setup.state.join("runs").join(&request.run);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let bundle = dir.join("commits.bundle");
    let exclude = format!("^{trusted_base}");
    git(
        &repository,
        &[
            "bundle",
            "create",
            "--quiet",
            path(&bundle)?,
            &local,
            &exclude,
        ],
    )?;
    let input = dir.join("pull-request.json");
    write_input(&input, &request, &base)?;
    let work = dir.join("work");
    process::run(
        "runner",
        &[
            "isolate",
            "--source",
            path(&repository)?,
            "--base",
            &trusted,
            "--branch",
            "review",
            "--dir",
            path(&work)?,
        ],
        None,
        &[],
    )?;
    Ok(Preparation::Ready(Prepared {
        run: request.run,
        dir,
        work,
        input,
        bundle,
    }))
}

impl Prepared {
    /// The run's folder in the state directory.
    pub(crate) fn dir(&self) -> PathBuf {
        self.dir.clone()
    }
}

/// Runs the prepared review and returns what it returned.
pub(crate) fn run(setup: &Setup<'_>, prepared: &Prepared) -> Result<Review, String> {
    let result = run_workflow(setup, prepared);
    // The run's repository is a full checkout; the run's record keeps what the review used.
    let _ = fs::remove_dir_all(&prepared.work);
    result
}

/// Removes a prepared run's repository when the review doesn't run.
pub(crate) fn discard(prepared: &Prepared) {
    let _ = fs::remove_dir_all(&prepared.work);
}
/// The repository under the state directory, created on first use. It isn't bare, because Git can
/// refuse to work in a bare repository it wasn't pointed at explicitly, and nothing checks it out.
fn repository(setup: &Setup<'_>) -> Result<PathBuf, String> {
    let mirror = setup.state.join("repository");
    if !mirror.join(".git").exists() {
        fs::create_dir_all(&mirror)
            .map_err(|error| format!("cannot create {}: {error}", mirror.display()))?;
        // Another watcher sharing the state directory may create it at the same moment.
        let created = git(&mirror, &["init", "--quiet"]);
        if created.is_err() && !mirror.join(".git").join("HEAD").is_file() {
            return created.map(|()| mirror);
        }
    }
    Ok(mirror)
}

/// Writes the `pull-request` input.
/// The watcher runs first reviews, so `earlier` is `null`.
fn write_input(file: &Path, request: &Request<'_>, base: &str) -> Result<(), String> {
    let input = json!({
        "repository": crate::gh::REPOSITORY,
        "number": request.number,
        "title": request.pull.title,
        "description": request.pull.body,
        "head": request.head,
        "base": base,
        "checks": request.checks,
        "earlier": null,
    });
    fs::write(file, format!("{input:#}\n"))
        .map_err(|error| format!("cannot write {}: {error}", file.display()))
}

/// Runs the workflow in `work` and returns the review its step returned.
fn run_workflow(setup: &Setup<'_>, prepared: &Prepared) -> Result<Review, String> {
    let Prepared {
        run,
        work,
        input,
        bundle,
        ..
    } = prepared;
    let state = setup.state.join("runner");
    let workflow = work.join(WORKFLOW);
    let pull_request = format!("pull-request={}", path(input)?);
    let commits = format!("commits={}", path(bundle)?);
    let mut args = vec![
        "run",
        "--state",
        path(&state)?,
        "--run",
        run,
        "--workflow",
        path(&workflow)?,
        "--workdir",
        path(work)?,
        "--input",
        &pull_request,
        "--input",
        &commits,
        "--",
        "agent-dispatch",
    ];
    args.extend(setup.agent.iter().map(String::as_str));
    let out = process::run("runner", &args, None, &[])?;
    crate::log(String::from_utf8_lossy(&out).trim_end());
    let status = process::run(
        "runner",
        &["status", "--state", path(&state)?, "--run", run],
        None,
        &[],
    )?;
    let status: Status = serde_json::from_slice(&status)
        .map_err(|error| format!("runner status returned unexpected JSON: {error}"))?;
    if status.status != "complete" {
        return Err(format!("run `{run}` is {}, not complete", status.status));
    }
    let output = status
        .results
        .iter()
        .rev()
        .find(|result| result.passed)
        .ok_or_else(|| format!("run `{run}` has no passed review"))?;
    let file = state.join(&output.output);
    let review =
        fs::read(&file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    serde_json::from_slice(&review)
        .map_err(|error| format!("the review in {} isn't JSON: {error}", file.display()))
}

/// Runs Git in `dir`.
fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    process::run("git", args, Some(dir), &[]).map(drop)
}

/// `path` as text, for a program's argument.
fn path(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{} isn't valid UTF-8", path.display()))
}
