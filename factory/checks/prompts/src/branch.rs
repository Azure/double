//! The `check-branch` step: the whole branch of a service build, from the target base to
//! `HEAD`, holds to the ownership rules, and each changed file other services use is reported.
use crate::late::{self, commit_id, git};
use crate::ownership::{self, Lane};
use crate::protocols::{self, Protocols};
use crate::registry::{self, Registry};
use crate::{
    Defect, crates, defect, guides,
    scope::{items, text},
};
use serde_json::{Value, json};
use std::path::Path;

/// The first contract whose service build checks its branch.
pub(crate) const FROM: u8 = 63;

/// The branch under check.
struct Branch {
    base: String,
    commit: String,
    short: String,
}

fn needed<'v>(input: &dyn Fn(&str) -> Option<&'v Value>, name: &str) -> Result<&'v Value, Defect> {
    input(name).ok_or_else(|| defect("input-missing", name))
}

fn branch<'v>(
    root: &Path,
    registry: &Registry,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Branch, Defect> {
    let target = needed(input, "target-base")?;
    let service = text(needed(input, "write-and-validate-scenarios")?, "service");
    let base = crates::start(root, target.as_str().unwrap_or_default())
        .map_err(|error| defect("diff-failed", format!("target base: {error}")))?;
    let commit = crates::start(root, "HEAD").map_err(|error| defect("diff-failed", error))?;
    let short = registry
        .serving(service)
        .ok_or_else(|| defect("service-unregistered", service))?
        .to_owned();
    Ok(Branch {
        base,
        commit,
        short,
    })
}

/// The uncommitted files in the worktree, one per line.
fn uncommitted(root: &Path) -> Result<String, String> {
    Ok(crates::working_directory(root)?.1.join("\n"))
}

/// The step's output: the service, the range checked, and, for each changed file other services
/// use, the lines it adds and removes. A warning never fails the step. An error refuses a
/// worktree with uncommitted files, which the range wouldn't cover.
pub(crate) fn run<'v>(
    root: &Path,
    registry: &Registry,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Result<Value, Vec<Defect>>, String> {
    let files = uncommitted(root)?;
    if !files.is_empty() {
        return Err(format!(
            "the worktree has uncommitted changes; commit or remove them first:\n{files}"
        ));
    }
    let branch = match branch(root, registry, input) {
        Ok(branch) => branch,
        Err(found) => return Ok(Err(vec![found])),
    };
    let warnings = warnings(root, registry, &branch, input)?;
    Ok(Ok(json!({
        "service": branch.short,
        "base": branch.base,
        "commit": branch.commit,
        "warnings": warnings,
    })))
}

/// The protocols the run's report lists.
fn listed(report: Option<&Value>) -> Vec<&Value> {
    report
        .map(|report| items(report, "protocols"))
        .unwrap_or_default()
        .iter()
        .collect()
}

/// Each file the branch changes outside the service's registered paths, its provider crate, its
/// portal module, and the implementations of the protocols it adds, with its added and removed
/// line counts (null for a binary file).
fn warnings<'v>(
    root: &Path,
    registry: &Registry,
    branch: &Branch,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Value>, String> {
    let range = format!("{}...{}", branch.base, branch.commit);
    let counts = git(
        root,
        &[
            "-c",
            "core.quotepath=off",
            "diff",
            "--numstat",
            "--no-renames",
            &range,
            "--",
        ],
    )?;
    let mut own: Vec<String> = registry.paths(&branch.short).to_vec();
    own.extend(
        registry
            .provider_crate(&branch.short)
            .map(|directory| format!("crates/{directory}/**")),
    );
    let report = input("build-protocol-crates");
    own.extend(protocols::portal_module(
        root,
        &branch.commit,
        report,
        &branch.short,
    ));
    let implemented = Protocols::at(root, &branch.commit).ok().flatten();
    own.extend(
        listed(report)
            .into_iter()
            .filter(|entry| text(entry, "origin") == "new")
            .filter_map(|entry| implemented.as_ref()?.get(text(entry, "protocol")))
            .flat_map(|added| {
                let path = &added.implementation;
                [path.clone(), format!("{path}/**")]
            }),
    );
    Ok(String::from_utf8_lossy(&counts)
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (added, removed) = (fields.next()?, fields.next()?);
            let path = fields.next()?;
            (!own.iter().any(|pattern| registry::matches(pattern, path))).then(|| {
                json!({
                    "path": path,
                    "added": added.parse::<u64>().ok(),
                    "removed": removed.parse::<u64>().ok(),
                })
            })
        })
        .collect())
}

/// The step's defects: an output that doesn't describe the branch as it is, a worktree with
/// uncommitted files, and each change the service build may not make.
pub(crate) fn check<'v>(
    output: &Value,
    root: &Path,
    registry: &Registry,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Result<Vec<Defect>, String> {
    let mut defects = Vec::new();
    let files = uncommitted(root)?;
    if !files.is_empty() {
        defects.push(defect("worktree-dirty", files));
    }
    let branch = match branch(root, registry, input) {
        Ok(branch) => branch,
        Err(found) => {
            defects.push(found);
            return Ok(defects);
        }
    };
    for (key, code, actual) in [
        ("base", "base-mismatch", &branch.base),
        ("commit", "commit-mismatch", &branch.commit),
        ("service", "service-mismatch", &branch.short),
    ] {
        if text(output, key) != actual {
            defects.push(defect(
                code,
                format!("the output reports {}, not {actual}", text(output, key)),
            ));
        }
    }
    let warnings = warnings(root, registry, &branch, input)?;
    if items(output, "warnings") != warnings.as_slice() {
        defects.push(defect(
            "warnings-differ",
            "the output's warnings aren't the branch's changes to files other services use",
        ));
    }
    defects.extend(rules(root, registry, &branch, input));
    Ok(defects)
}

/// Whether `ancestor` is a commit that `commit` descends from.
fn descends(root: &Path, ancestor: &str, commit: &str) -> bool {
    commit_id(ancestor) && matches!(late::descends(root, ancestor, commit), Ok(true))
}

/// The ownership defects of the whole branch: the files each step of this run may change, held
/// to the rules that step's check holds them to.
fn rules<'v>(
    root: &Path,
    registry: &Registry,
    branch: &Branch,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let Branch {
        base,
        commit,
        short,
    } = branch;
    let mut defects = Vec::new();
    // Under `both` the official integration builds first, and its own checks accept what it
    // committed, so the comparisons start at its commit.
    let start = input("integrate-before-double")
        .map(|result| text(result, "commit"))
        .filter(|integrated| descends(root, integrated, commit))
        .unwrap_or(base);
    let mut registered = start;
    if let Some(registration) = input("register-service") {
        let commit_of = text(registration, "commit");
        if descends(root, commit_of, commit) {
            registered = commit_of;
        } else {
            defects.push(defect(
                "registration-dropped",
                format!("the branch doesn't hold the registration's commit {commit_of}"),
            ));
        }
    }
    let shared = registry.shared();
    let docs = input("select-scope")
        .zip(input("build-the-fake"))
        .zip(input("write-service-docs"));
    let report = input("build-protocol-crates");
    let protocols = listed(report);
    let implementations = if protocols.is_empty() {
        Vec::new()
    } else {
        crates::implemented(root, start, commit, &protocols, &mut defects)
    };
    let enrolls: Vec<String> = implementations
        .iter()
        .filter(|path| crates::shared(path))
        .cloned()
        .collect();
    let portal = protocols::portal_module(root, commit, report, short);
    let granted = |file: &str| {
        implementations.iter().any(|path| {
            file.strip_prefix(path.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        }) || portal
            .iter()
            .any(|pattern| registry::matches(pattern, file))
            || (!protocols.is_empty() && (file == "Cargo.toml" || file == protocols::PATH))
            || (docs.is_some() && guides::is_guide(file))
    };
    let lane = Lane {
        registry,
        short,
        shared,
        registered,
        granted: &granted,
    };
    let files = match ownership::not_owned(root, start, commit, &lane) {
        Ok((files, found)) => {
            defects.extend(found);
            files
        }
        Err(found) => {
            defects.push(found);
            return defects;
        }
    };
    if !protocols.is_empty() && files.iter().any(|file| file == "Cargo.toml") {
        defects.extend(crates::enrolling(root, start, commit, &enrolls));
    }
    let own = |row: &str| ownership::own_row(registry, short, row);
    // The check runs from contract FROM, which lets the build remove its own service from the
    // services that aren't emulated.
    defects.extend(ownership::services_page(
        root,
        start,
        commit,
        true,
        registry.name(short),
        &own,
    ));
    // The docs step corrects guide text about the service only. Shared guides stay open to every
    // step.
    if let Some(((scope, build), docs)) = docs {
        let edits = guides::outside(registry, root, text(docs, "doc"), scope, build, start);
        defects.extend(edits.into_iter().filter(|found| {
            let path = found
                .detail
                .rsplit_once(':')
                .map_or(found.detail.as_str(), |(path, _)| path);
            !shared
                .iter()
                .any(|pattern| registry::matches(pattern, path))
        }));
    }
    defects
}
