//! Reviews one pull request head with the pr-review workflow and returns the report.
//!
//! The watcher keeps a repository under its state directory. For each review it fetches the
//! trusted branch (`main`), the target branch, and the pull request's head into the clone, writes the
//! `pull-request` input and the text files that the agent reads, makes the run's own repository from the trusted
//! branch with `runner isolate`, and runs the workflow with `agent-dispatch`, as
//! docs/factory/workflows/pr-review.md describes. The workflow, the prompt, the agent, and the
//! checks come from the trusted branch, so a pull request stacked on a branch nobody reviewed
//! can't supply anything that runs; that branch's changes reach the agent only as text.
use crate::claim::{self, DiscussionCutoffs, DiscussionEntry, Earlier};
use crate::evidence::{self, Revisions};
use crate::process::{self, text};
use serde::Deserialize;
use serde_json::{Value, json};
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
    pub(crate) discussion: Vec<DiscussionEntry>,
    /// The run's name, unique in the state directory.
    pub(crate) run: String,
}

/// The review that this one follows.
pub(crate) enum Prior {
    /// A first review, or a re-review of an earlier head or base.
    Ordinary(Option<Earlier>),
    /// A refresh of the watcher's own review of the same head after new maintainer discussion.
    Refresh {
        earlier: Earlier,
        answered: Option<String>,
    },
}

/// Where the watcher keeps its files, where it fetches from, and the agent program's arguments.
pub(crate) struct Setup<'a> {
    pub(crate) state: &'a Path,
    pub(crate) source: &'a str,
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
    /// The text files, in the order of [`evidence::INPUTS`].
    texts: [PathBuf; 4],
    /// The step contract that the trusted branch's workflow holds the review to.
    pub(crate) contract: u8,
    /// The base that the review compares the head with: where it left the target branch.
    pub(crate) base: String,
    /// The newest delivered timestamp in each stream of maintainer discussion.
    pub(crate) answered: DiscussionCutoffs,
}

/// What preparing a review found.
pub(crate) enum Preparation {
    Ready(Box<Prepared>),
    /// The review can't run, for the reason given, and nothing went wrong.
    Skip(String),
}

/// The branch whose workflow, prompt, agent, checks, and rules every review uses. No option changes
/// it, because another branch can hold rules that nobody reviewed.
const TRUSTED: &str = "main";

/// The file in the trusted branch that the review runs.
const WORKFLOW: &str = "factory/workflows/pr-review.yaml";

/// Fetches the pull request, its target branch, and the trusted branch and prepares the run, as far as it can go
/// before a watcher claims the head.
pub(crate) fn prepare(
    setup: &Setup<'_>,
    request: Request<'_>,
    prior: Prior,
) -> Result<Preparation, String> {
    supports_read_only()?;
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
            &format!("+refs/heads/{TRUSTED}:refs/heads/{trusted}"),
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
            "the trusted branch `{TRUSTED}` has no {WORKFLOW}"
        )));
    }
    let target = text("git", &["rev-parse", &target], Some(&repository))?;
    let base = text("git", &["merge-base", &local, &target], Some(&repository))?;
    let trusted = text("git", &["rev-parse", &trusted], Some(&repository))?;
    let workflow = factory_schemas::yaml::parse(&text(
        "git",
        &["show", &format!("{trusted}:{WORKFLOW}")],
        Some(&repository),
    )?)
    .map_err(|error| format!("can't read {WORKFLOW} on the trusted branch: {error}"))?;
    if !only_reads(&workflow) {
        return Ok(Preparation::Skip(format!(
            "the trusted branch `{TRUSTED}` has a {WORKFLOW} whose review step doesn't take the files that this watcher prepares, or isn't `read_only`"
        )));
    }
    let contract = contract(&workflow);
    let trusted_base = text("git", &["merge-base", &local, &trusted], Some(&repository))?;
    let revisions = Revisions {
        repository: &repository,
        head: request.head,
        base: &base,
        trusted: &trusted_base,
    };
    let earlier = resolve_earlier(setup, &revisions, number, &target, prior);
    let dir = setup.state.join("runs").join(&request.run);
    let (texts, input, work) =
        prepare_run_files(&dir, &revisions, &request, earlier.as_ref(), &trusted)?;
    Ok(Preparation::Ready(Box::new(Prepared {
        answered: DiscussionCutoffs::delivered(&request.discussion),
        run: request.run,
        dir,
        work,
        input,
        texts,
        contract,
        base,
    })))
}

/// Writes the workflow's inputs and isolates the run's repository at `trusted`. Returns the
/// text files, the `pull-request` input, and the run's repository.
fn prepare_run_files(
    dir: &Path,
    revisions: &Revisions<'_>,
    request: &Request<'_>,
    earlier: Option<&Again>,
    trusted: &str,
) -> Result<([PathBuf; 4], PathBuf, PathBuf), String> {
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let diff = earlier.map(|again| again.diff.as_str());
    let texts = evidence::write(dir, revisions, diff)?;
    let input = dir.join("pull-request.json");
    write_input(&input, request, revisions.base, earlier)?;
    let work = dir.join("work");
    process::run(
        "runner",
        &[
            "isolate",
            "--source",
            path(revisions.repository)?,
            "--base",
            trusted,
            "--branch",
            "review",
            "--dir",
            path(&work)?,
        ],
        None,
        &[],
    )?;
    Ok((texts, input, work))
}

/// Fails unless the `agent-dispatch` that the run would start sets the limits of a `read_only`
/// step. One from before that ignores `read_only` and gives the agent its usual tools.
fn supports_read_only() -> Result<(), String> {
    let (code, answer) =
        process::output("agent-dispatch", &["--supports", "read-only"], None, &[])?;
    if code == Some(0) && answer.trim_ascii() == b"read-only" {
        return Ok(());
    }
    Err(
        "the `agent-dispatch` on `PATH` is older than this watcher and doesn't support steps that only read; build `factory-runner` again from the checkout that `pr-watch` comes from"
            .to_owned(),
    )
}

/// The `review` step of `workflow`.
fn review_step(workflow: &Value) -> Option<&Value> {
    workflow["steps"]
        .as_array()?
        .iter()
        .find(|step| step["id"] == "review")
}

/// Whether `workflow`'s `review` step takes each file of [`evidence::INPUTS`] and is `read_only`.
fn only_reads(workflow: &Value) -> bool {
    review_step(workflow).is_some_and(|step| {
        let takes = |name: &str| {
            step["inputs"]
                .as_array()
                .is_some_and(|inputs| inputs.iter().any(|input| input == name))
        };
        step["read_only"] == true && evidence::INPUTS.into_iter().all(takes)
    })
}

/// The contract that the validation of `workflow`'s `review` step passes to the `prompts` check,
/// or 1, the check's default, when it passes none.
fn contract(workflow: &Value) -> u8 {
    review_step(workflow)
        .and_then(|step| step["validation"].as_array())
        .and_then(|validation| {
            let at = validation.iter().position(|word| word == "--contract")?;
            validation.get(at + 1)?.as_str()?.parse().ok()
        })
        .unwrap_or(1)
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

/// An earlier review, the base it read, and what the contribution-review check reports the fix
/// changed.
struct Again {
    earlier: Earlier,
    base: String,
    fix: String,
    /// The text of the `fix` input: the fix diff and how the commits changed.
    diff: String,
    /// The earlier review's discussion cutoff, if recorded and this is a refresh.
    answered: Option<String>,
}

/// Prepares an earlier review for comparison, or keeps it as context for a same-head refresh.
fn resolve_earlier(
    setup: &Setup<'_>,
    revisions: &Revisions<'_>,
    number: u64,
    target: &str,
    prior: Prior,
) -> Option<Again> {
    match prior {
        Prior::Ordinary(earlier) => {
            earlier.and_then(|earlier| fetch_earlier(setup, revisions, number, target, earlier))
        }
        Prior::Refresh { earlier, answered } => {
            Some(discussion_refresh(earlier, revisions.base, answered))
        }
    }
}

/// Prepares the earlier review for a refresh of the same head after new maintainer discussion.
fn discussion_refresh(earlier: Earlier, base: &str, answered: Option<String>) -> Again {
    Again {
        base: claim::report_revisions(&earlier.report)
            .filter(|(head, _)| *head == earlier.head)
            .map_or_else(|| base.to_owned(), |(_, base)| base.to_owned()),
        earlier,
        fix: String::new(),
        diff: "No code changed since the earlier review; the maintainers' discussion changed."
            .to_owned(),
        answered,
    }
}

/// Fetches the earlier head into `earlier-NUMBER` and reports what the fix changed with the
/// contribution-review check, against the tip of the `target` branch, with the earlier change
/// starting at the base the earlier review read. Returns the earlier review
/// with its base, that report, and the fix diff, or `None` when the earlier head can't be fetched or checked,
/// and the review becomes a first review.
fn fetch_earlier(
    setup: &Setup<'_>,
    revisions: &Revisions<'_>,
    number: u64,
    target: &str,
    earlier: Earlier,
) -> Option<Again> {
    let mirror = revisions.repository;
    let reference = format!("+{}:refs/heads/earlier-{number}", earlier.head);
    let fetched = git(
        mirror,
        &["fetch", "--quiet", "--no-tags", setup.source, &reference],
    );
    let found = fetched.and_then(|()| {
        let head = format!("review-{number}");
        let base = earlier_base(mirror, &earlier, target, &head)?;
        let args = [
            "--base",
            target,
            "--head",
            &head,
            "--since",
            &earlier.head,
            "--since-base",
            &base,
        ];
        let (code, report) = process::output("contribution-review", &args, Some(mirror), &[])?;
        let report = String::from_utf8_lossy(&report).trim().to_owned();
        // Exit code 1 with a report means code changed without tests or documentation, which
        // the re-review reads. Without a report, the check failed.
        match code {
            Some(0 | 1) if !report.is_empty() => {
                let diff = evidence::fix(revisions, &earlier.head, &base)?;
                Ok((base, report, diff))
            }
            _ => Err(format!(
                "contribution-review exited with {code:?} and no report"
            )),
        }
    });
    match found {
        Ok((base, fix, diff)) => Some(Again {
            earlier,
            base,
            fix,
            diff,
            answered: None,
        }),
        Err(error) => {
            crate::log(&format!(
                "#{number}: reviewing from the start, because the earlier review of {} can't be compared: {error}",
                earlier.head
            ));
            None
        }
    }
}

/// The base the earlier review read: the one its report names, when that commit is in the
/// earlier head's history, even if the target branch was rewritten since, or else where the
/// earlier head left the target branch. A review of the `current` head has no such second choice: it
/// read another base, and comparing the head with itself would show no change.
fn earlier_base(
    mirror: &Path,
    earlier: &Earlier,
    target: &str,
    current: &str,
) -> Result<String, String> {
    let named = earlier
        .report
        .split_once(" against base `")
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(base, _)| base)
        .filter(|base| base.len() == 40 && base.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if let Some(base) = named {
        let held = process::output(
            "git",
            &["merge-base", "--is-ancestor", base, &earlier.head],
            Some(mirror),
            &[],
        )?;
        if held.0 == Some(0) {
            return Ok(base.to_owned());
        }
    }
    if text("git", &["rev-parse", current], Some(mirror))? == earlier.head {
        return Err("it read another base, which isn't in the head's history".to_owned());
    }
    text("git", &["merge-base", &earlier.head, target], Some(mirror))
}

/// Writes the `pull-request` input.
fn write_input(
    file: &Path,
    request: &Request<'_>,
    base: &str,
    earlier: Option<&Again>,
) -> Result<(), String> {
    let earlier_review = earlier.map_or(Value::Null, |again| {
        json!({
            "head": again.earlier.head,
            "base": again.base,
            "report": again.earlier.report,
            "fix": again.fix,
        })
    });
    let mut input = json!({
        "repository": crate::gh::REPOSITORY,
        "number": request.number,
        "title": request.pull.title,
        "description": request.pull.body,
        "head": request.head,
        "base": base,
        "checks": request.checks,
        "earlier": earlier_review,
        "discussion": request.discussion,
    });
    if let Some(answered) = earlier.and_then(|again| again.answered.as_deref()) {
        input["answered"] = json!(answered);
    }
    fs::write(file, format!("{input:#}\n"))
        .map_err(|error| format!("cannot write {}: {error}", file.display()))
}

/// Runs the workflow in `work` and returns the review its step returned.
fn run_workflow(setup: &Setup<'_>, prepared: &Prepared) -> Result<Review, String> {
    let Prepared {
        run,
        work,
        input,
        texts,
        ..
    } = prepared;
    let state = setup.state.join("runner");
    let workflow = work.join(WORKFLOW);
    let pull_request = format!("pull-request={}", path(input)?);
    let mut inputs = Vec::new();
    for (name, file) in evidence::INPUTS.iter().zip(texts) {
        inputs.push(format!("{name}={}", path(file)?));
    }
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
    ];
    for input in &inputs {
        args.extend(["--input", input]);
    }
    args.extend(["--", "agent-dispatch"]);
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
