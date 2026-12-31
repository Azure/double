//! The check for a new target base that a run in progress takes to pick up newer prompts and
//! checks. The update must descend from the run's recorded target base and change only the files
//! the procedure for a run in progress names, so a run never takes other work as its base.
//!
//! A run on the `double` outcome that stopped before build-protocol-crates has nothing built on
//! its base, so with `--before-build` its update may change any path, as the later commits of
//! `main` do. The check then requires both itself: the run's record, its scope, and its working
//! directory show that nothing was built, and the update is a commit of `main` in the official
//! repository, which the check reads there. The run's working directory can't answer that, because
//! its agents can move any branch in it. The run's record doesn't hold the branch its change
//! targets, so the operator must name it, and the check refuses any branch but `main`. It doesn't
//! prove that the operator named the right one.
//!
//! A run blocked because a step found what only a new target base fixes takes a corrected one
//! with `--blocked-on-target-base`. Its update may change any path too, so the check requires that
//! the run's record shows that block, and lists the paths the update changes for the operator to
//! review. It doesn't judge them.

use crate::{Defect, crates, defect, late, read_json, run};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(test)]
#[expect(dead_code, reason = "the test needs no path helper")]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

/// The repository whose `main` branch a change targets. It is fixed when the check is built, so
/// nothing a run writes chooses it.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The step a run stops before to take any later commit, and the only steps it may have run.
const STOP: &str = "build-protocol-crates";
const BEFORE: [&str; 3] = [
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
];

/// The only branch a run's change may target for its update to change any path.
const MAIN: &str = "main";

/// Where the run's recorded target base comes from: a file, or the state directory and the ID of
/// the run, whose record names it. With `--before-build` the operator also names the branch the
/// run's change targets, and with `--blocked-on-target-base` the run must be blocked on its base.
pub(crate) enum From {
    File(PathBuf),
    Run {
        target: String,
        state: PathBuf,
        run: String,
    },
    Blocked {
        state: PathBuf,
        run: String,
    },
}

/// Which updates a check takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Only the factory's files changed.
    FactoryFiles,
    /// A later commit of the official `main`, while the run has built nothing.
    BeforeBuild,
    /// Any later commit, for a run blocked on its target base.
    Corrected,
}

/// `target-not-main` when `target`, the branch the operator says the run's change targets, isn't
/// [`MAIN`].
pub(crate) fn other_target(target: &str) -> Option<Defect> {
    let detail = || format!("the run's change targets `{target}`, not `{MAIN}`");
    (target != MAIN).then(|| defect("target-not-main", detail()))
}

/// The paths an update may change: the factory's workflows, schemas, prompts, and checks, and
/// the files outside `factory/` that the checks read or build with.
const ALLOWED: [&str; 11] = [
    "factory/workflows/",
    "factory/schemas/",
    "factory/prompts/",
    "factory/checks/",
    "docs/design/ambient-conditions.md",
    "docs/services/services.yaml",
    "crates/azure-double-service-registry/",
    "crates/azure-double-markdown/",
    "crates/azure-double-cloud/",
    "Cargo.toml",
    "Cargo.lock",
];

/// Whether an update may change `path`.
fn allowed(path: &str) -> bool {
    ALLOWED.iter().any(|entry| {
        if entry.ends_with('/') {
            path.starts_with(entry)
        } else {
            path == *entry
        }
    })
}

/// The first line of a target-base text, blank lines aside.
fn first_line(text: &str) -> &str {
    text.trim().lines().next().unwrap_or_default().trim_end()
}

/// Whether `name` is a full SHA-1 or SHA-256 commit ID, as Git prints it.
fn full_id(name: &str) -> bool {
    let hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    matches!(name.len(), 40 | 64) && name.bytes().all(hex)
}

/// Whether `from` is an ancestor of `to`, or the same commit: Git's `merge-base --is-ancestor`
/// exits 1 for a commit that isn't, and any other failure is an error.
fn descends(root: &Path, from: &str, to: &str) -> Result<bool, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", from, to])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "git merge-base --is-ancestor {from} {to} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// Defects in the working directory at `root` of a run that says it has committed no work above
/// its target base `from`: `work-above-base` when `HEAD` is another commit, and
/// `worktree-changed` for each changed tracked file and each untracked file there.
fn built(root: &Path, from: &str) -> Result<Vec<Defect>, String> {
    let (head, status) = crates::working_directory(root)?;
    if head != from {
        let detail = format!("HEAD is {head}, not the run's target base {from}");
        return Ok(vec![defect("work-above-base", detail)]);
    }
    let changed = status.iter().filter_map(|line| line.get(3..));
    Ok(changed
        .map(|path| defect("worktree-changed", path))
        .collect())
}

/// The working directory of the run `id` and the file that holds its target base, when its record
/// shows that it stopped before anything was built, on the `double` outcome. `run-not-stopped`
/// when the run isn't waiting to begin [`STOP`] or has run a step outside [`BEFORE`], and
/// `outcome-not-double` when its scope names another outcome. A scope without one is of a service
/// with no official implementation, for which `double` is the only outcome.
pub(crate) fn stopped(
    state: &Path,
    id: &str,
) -> Result<Result<(PathBuf, PathBuf), Defect>, String> {
    let record = record(state, id)?;
    let results = record["results"].as_array().ok_or(missing("results"))?;
    let built = results
        .iter()
        .map(|result| result["step"].as_str().unwrap_or_default())
        .find(|step| !BEFORE.contains(step));
    let reason = if let Some(step) = built {
        format!("run `{id}` already ran step `{step}`")
    } else if record["status"] != "running"
        || record["current"] != STOP
        || !record["pending"].is_null()
    {
        let (status, current) = (&record["status"], &record["current"]);
        format!("run `{id}` isn't waiting to begin `{STOP}`: it is {status} at {current}")
    } else {
        let scope = record["walked"][BEFORE[0]]
            .as_u64()
            .and_then(|at| results.get(usize::try_from(at).ok()?)?["output"].as_str())
            .ok_or("the run's record has no scope that passed")?;
        let scope = read_json(&state.join(scope))?
            .map_err(|error| format!("the run's scope isn't JSON: {error}"))?;
        if let Some(outcome) = scope.get("outcome").filter(|outcome| *outcome != "double") {
            let detail = format!("the scope of run `{id}` names the outcome {outcome}");
            return Ok(Err(defect("outcome-not-double", detail)));
        }
        return Ok(Ok(based(state, id, &record)?));
    };
    Ok(Err(defect("run-not-stopped", reason)))
}

/// The working directory of the run `id` and the file that holds its target base, when its record
/// shows that it is blocked with cause `missing-input` on `target-base`;
/// `run-not-blocked-on-target-base` otherwise.
pub(crate) fn blocked(
    state: &Path,
    id: &str,
) -> Result<Result<(PathBuf, PathBuf), Defect>, String> {
    let record = record(state, id)?;
    let block = &record["blocked"];
    // The runner names the inputs a new version of which clears the block before the first colon
    // of `resume_when`; what follows quotes findings, which can mention any input.
    let named = block["resume_when"]
        .as_str()
        .and_then(|when| when.split_once(':'))
        .is_some_and(|(inputs, _)| inputs.contains("`target-base`"));
    if record["status"] == "blocked" && block["cause"] == "missing-input" && named {
        return Ok(Ok(based(state, id, &record)?));
    }
    let status = &record["status"];
    let why = block["cause"].as_str().map_or_else(String::new, |cause| {
        let when = block["resume_when"].as_str().unwrap_or_default();
        format!(" with cause `{cause}`: {when}")
    });
    let detail = format!(
        "run `{id}` isn't blocked with cause `missing-input` on `target-base`: it is {status}{why}"
    );
    Ok(Err(defect("run-not-blocked-on-target-base", detail)))
}

/// The record of the run `id` that `runner status` prints.
fn record(state: &Path, id: &str) -> Result<Value, String> {
    let ran = run::on_path("runner")
        .args(["status", "--run", id, "--state"])
        .arg(state)
        .output()
        .map_err(|error| format!("cannot run `runner status`: {error}"))?;
    if !ran.status.success() {
        let error = String::from_utf8_lossy(&ran.stderr);
        return Err(format!("cannot read the run's record: {}", error.trim()));
    }
    serde_json::from_slice(&ran.stdout)
        .map_err(|error| format!("`runner status` didn't print a record: {error}"))
}

fn missing(field: &str) -> String {
    format!("the run's record has no `{field}`")
}

/// The working directory `record` names for the run `id`, and the file that holds the latest
/// version of its `target-base` input.
fn based(state: &Path, id: &str, record: &Value) -> Result<(PathBuf, PathBuf), String> {
    let workdir = record["workdir"].as_str().ok_or(missing("workdir"))?;
    let version = record["inputs"]["target-base"]
        .as_u64()
        .ok_or(missing("inputs.target-base"))?;
    let inputs = state.join("runs").join(id).join("inputs/target-base");
    Ok((workdir.into(), inputs.join(version.to_string())))
}

/// `update-not-on-main` when `to` isn't a commit of `main` in [`REPOSITORY`]. The check clones that
/// branch's commits into a directory of its own, so the run's working directory takes no part.
fn on_main(to: &str) -> Result<Vec<Defect>, String> {
    let scratch = crates::temporary_directory("factory-target-base")?;
    let clone = [
        "clone",
        "--quiet",
        "--bare",
        "--filter=tree:0",
        "--single-branch",
        "--branch",
        MAIN,
        REPOSITORY,
        MAIN,
    ];
    let branch = format!("refs/heads/{MAIN}");
    let commits = isolated_git(&scratch.0, &clone)
        .and_then(|_| isolated_git(&scratch.0.join(MAIN), &["rev-list", &branch]))
        .map_err(|error| {
            format!(
                "cannot read `main` of {REPOSITORY}, so whether {to} is its commit is unknown: {error}"
            )
        })?;
    if String::from_utf8_lossy(&commits).lines().any(|id| id == to) {
        return Ok(Vec::new());
    }
    let detail = format!("{to} isn't a commit of `main` in {REPOSITORY}");
    Ok(vec![defect("update-not-on-main", detail)])
}

/// What Git prints for `args` in `dir` when it reads no system or user configuration file and none
/// of the `GIT_` variables this process inherited. Either can send Git to another repository: a
/// `url.<base>.insteadOf` setting replaces an address, and `GIT_DIR` replaces the repository in
/// `dir`.
#[expect(
    clippy::disallowed_methods,
    reason = "the names of the inherited variables are read only to remove them"
)]
fn isolated_git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        // Windows compares the names of variables without case.
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    let output = command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "git {} exited with {}: {}",
        args[0],
        output.status,
        error.trim()
    ))
}

/// What a passing [`Rule::Corrected`] check prints: every path that differs between the commits
/// that `from` and `to`, which [`check`] has taken, name.
pub(crate) fn entered(root: &Path, from: &str, to: &str) -> Result<String, String> {
    let mut listed = "the run is blocked on `target-base`, and the update is a later commit that \
                      descends from it and changes:"
        .to_owned();
    for path in late::changed(root, first_line(from), first_line(to))? {
        listed.push_str("\n  ");
        listed.push_str(&path);
    }
    Ok(listed)
}

/// Defects for taking the commit that the target-base text `to` names in place of the one `from`
/// names, in the repository at `root`. Each must name its commit by the commit's own full ID: a
/// branch name resolves to wherever the branch is now, which may already hold the update, and an
/// annotated tag's ID, which Git peels to the commit it tags, isn't a commit's. Under
/// [`Rule::BeforeBuild`] and [`Rule::Corrected`] the update may change any path, and instead it
/// must be another commit than `from`. Under the first, the working directory must also hold no
/// work above `from`, and `to` must be a commit of the official `main`.
pub(crate) fn check(root: &Path, from: &str, to: &str, rule: Rule) -> Result<Vec<Defect>, String> {
    let names = [("--from", first_line(from)), ("--to", first_line(to))];
    let not_commit =
        |flag: &str, name: &str| defect("target-base-not-commit", format!("{flag}: {name}"));
    let symbolic: Vec<Defect> = names
        .iter()
        .filter(|(_, name)| !full_id(name))
        .map(|&(flag, name)| not_commit(flag, name))
        .collect();
    if !symbolic.is_empty() {
        return Ok(symbolic);
    }
    let resolve = |text: &str| crates::start(root, text);
    let (from, to) = match (resolve(from), resolve(to)) {
        (Ok(from), Ok(to)) => (from, to),
        (from, to) => {
            let errors = [from.err(), to.err()].into_iter().flatten();
            let unresolved = |error: String| defect("target-base-unresolved", error);
            return Ok(errors.map(unresolved).collect());
        }
    };
    let peeled: Vec<Defect> = names
        .iter()
        .zip([&from, &to])
        .filter(|((_, name), commit)| *name != commit.as_str())
        .map(|(&(flag, name), _)| not_commit(flag, name))
        .collect();
    if !peeled.is_empty() {
        return Ok(peeled);
    }
    if !descends(root, &from, &to)? {
        let detail = format!("{to} doesn't descend from the run's target base {from}");
        return Ok(vec![defect("update-not-descendant", detail)]);
    }
    if rule != Rule::FactoryFiles {
        if from == to {
            let detail = format!("{to} is already the run's target base");
            return Ok(vec![defect("update-not-later", detail)]);
        }
        if rule == Rule::Corrected {
            return Ok(Vec::new());
        }
        let defects = built(root, &from)?;
        return if defects.is_empty() {
            on_main(&to)
        } else {
            Ok(defects)
        };
    }
    let mut defects = Vec::new();
    for path in late::changed(root, &from, &to)? {
        if !allowed(&path) {
            defects.push(defect("path-not-factory", path));
        }
    }
    Ok(defects)
}

#[cfg(test)]
mod tests {
    use super::scratch::Scratch;
    use super::{allowed, descends};
    use std::process::Command;

    #[test]
    fn only_the_listed_files_and_folders_are_allowed() {
        assert!(allowed("factory/prompts/service-build/build-the-fake.md"));
        assert!(allowed("Cargo.lock"));
        assert!(!allowed("factory/runner/src/main.rs"));
        assert!(!allowed("Cargo.toml.orig"));
        assert!(!allowed("crates/azure-double-cloud-extra/src/lib.rs"));
    }

    /// A commit that isn't an ancestor is a finding, and a Git failure, such as an object the
    /// repository doesn't have, is an error rather than one.
    #[test]
    fn a_git_error_is_not_a_missing_ancestor() {
        // The test repository must sit outside every checkout.
        let scratch = Scratch::new("factory", "update");
        let root = scratch.as_ref();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "--quiet"]);
        let mut commits = Vec::new();
        for message in ["First", "Second"] {
            git(&["commit", "--quiet", "--allow-empty", "-m", message]);
            commits.push(git(&["rev-parse", "HEAD"]));
        }
        let (first, second) = (&commits[0], &commits[1]);
        assert_eq!(descends(root, first, second), Ok(true));
        assert_eq!(descends(root, second, first), Ok(false));
        descends(root, &"0".repeat(40), second).unwrap_err();
    }
}
