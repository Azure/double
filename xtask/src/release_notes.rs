//! `cargo xtask release-notes` labels merged pull requests with the areas of the files they
//! change. GitHub's generated release notes group pull requests by those labels, as
//! `.github/release.yml` says.
//!
//! [docs/releases.md](../../docs/releases.md#release-note-headings) has the rules.

#[expect(dead_code, reason = "the factory tools use the rest of the module")]
#[path = "../../factory/checks/pr-dispatch/src/gh.rs"]
mod gh;

use std::collections::BTreeSet;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use azure_double_service_registry::{matches, paths, provider_crate, services};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{content, succeeded};

/// The host every API call goes to, whatever `GH_HOST` or the current repository says.
const HOST: [&str; 2] = ["--hostname", "github.com"];

const USAGE: &str = "\
Usage: cargo xtask release-notes label --since <revision> [--until <revision>]
                                       [--repository <owner/name>] [--dry-run]";

const REGISTRY: &str = "docs/services/services.yaml";

/// The registry service that is listed with the Azure platform, not under a heading of its own.
const PLATFORM_SERVICE: &str = "arm";

/// Azure work that cuts across services: Resource Manager, role-based access, and Azure Monitor.
const PLATFORM: &[&str] = &[
    "crates/azure-double-monitor/**",
    "crates/azure-double-provider/src/authorization.rs",
    "crates/azure-double-provider/src/authorization/**",
    "crates/azure-double-provider/src/resource_manager.rs",
    "crates/azure-double/src/server/resource_manager.rs",
    "crates/azure-double/src/server/resource_manager/**",
    "crates/azure-double/tests/monitor.rs",
    "docs/design/arm-control-plane.md",
    "docs/design/azure-monitor.md",
    "docs/providers/monitor/**",
];

const PORTAL: &[&str] = &[
    "portal/**",
    "crates/azure-double-portal-extension/**",
    "crates/azure-double/src/cli/portal.rs",
    "crates/azure-double/src/server/assets.rs",
    "crates/azure-double/tests/portal.rs",
    "docs/portal.md",
    "docs/design/portal-extension-host.md",
    "docs/design/portal-extensions.md",
    "docs/design/portal-observability.md",
    "docs/design/portal-service-catalog.md",
];

/// Generated files under [`PORTAL`] that service and dependency changes rewrite.
const NOT_PORTAL: &[&str] = &[
    "portal/extensions/modules/catalog/data/**",
    "portal/dist/notices.txt",
];

const FACTORY: &[&str] = &["factory/**", "docs/factory/**"];

/// One label and the files that give it to a pull request.
struct Area {
    label: String,
    patterns: Vec<String>,
    excluded: &'static [&'static str],
}

impl Area {
    fn holds(&self, file: &str) -> bool {
        self.patterns.iter().any(|pattern| matches(pattern, file))
            && !self.excluded.iter().any(|pattern| matches(pattern, file))
    }
}

/// The areas, with each registered service's first, so that a service's own portal page counts
/// for the service and not for the portal.
fn areas(registry: &str) -> Result<Vec<Area>, String> {
    let owned = |patterns: &[&str]| patterns.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
    let mut platform = owned(PLATFORM);
    let mut areas = Vec::new();
    for service in services(registry).map_err(|error| format!("{REGISTRY} {error}"))? {
        let short = service["short"]
            .as_str()
            .ok_or_else(|| format!("{REGISTRY}: every service needs a `short`"))?;
        let mut patterns = paths(&service).map_err(|error| format!("{short}: {error}"))?;
        if let Some(name) = provider_crate(&service).map_err(|error| format!("{short}: {error}"))? {
            patterns.push(format!("crates/{name}/**"));
        }
        if short == PLATFORM_SERVICE {
            platform.append(&mut patterns);
        } else {
            areas.push(Area {
                label: format!("service: {short}"),
                patterns,
                excluded: &[],
            });
        }
    }
    for (label, patterns, excluded) in [
        ("area: azure-platform", platform, &[][..]),
        ("area: portal", owned(PORTAL), NOT_PORTAL),
        ("area: factory", owned(FACTORY), &[][..]),
    ] {
        areas.push(Area {
            label: label.to_owned(),
            patterns,
            excluded,
        });
    }
    Ok(areas)
}

/// The labels of a pull request that changes `files`. Each file counts for the first area that
/// holds it.
fn labels<'a>(areas: &'a [Area], files: &[&str]) -> BTreeSet<&'a str> {
    files
        .iter()
        .filter_map(|file| areas.iter().find(|area| area.holds(file)))
        .map(|area| area.label.as_str())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    since: String,
    until: String,
    repository: String,
    dry_run: bool,
}

fn options(args: impl Iterator<Item = OsString>) -> Result<Options, Box<dyn Error>> {
    let mut args = args.map(|arg| arg.into_string().map_err(|_arg| USAGE));
    let (mut since, mut until, mut repository) = (None, None, None);
    let mut dry_run = false;
    while let Some(flag) = args.next() {
        let flag = flag?;
        let slot = match flag.as_str() {
            "--since" => &mut since,
            "--until" => &mut until,
            "--repository" => &mut repository,
            "--dry-run" => {
                dry_run = true;
                continue;
            }
            _ => return Err(USAGE.into()),
        };
        let value = args.next().ok_or(USAGE)??;
        // A value that starts with `-` would reach Git as an option.
        if value.is_empty() || value.starts_with('-') {
            return Err(USAGE.into());
        }
        *slot = Some(value);
    }
    Ok(Options {
        since: since.ok_or(USAGE)?,
        until: until.unwrap_or_else(|| "HEAD".to_owned()),
        repository: repository.unwrap_or_else(|| gh::REPOSITORY.to_owned()),
        dry_run,
    })
}

/// A pull request that GitHub associates with a commit. An unmerged one has no `merged_at`.
#[derive(Deserialize)]
struct PullRequest {
    number: u64,
    merged_at: Option<String>,
}

/// A file that a pull request changes. A renamed one also has its earlier path.
#[derive(Deserialize)]
struct ChangedFile {
    filename: String,
    previous_filename: Option<String>,
}

/// Every item of the GitHub list at `path`, from all its pages. The path names the repository,
/// which `--repository` can set to one other than the factory's.
fn list<T: DeserializeOwned>(path: &str) -> Result<Vec<T>, String> {
    let pages: Vec<Vec<T>> = gh::json(&["api", "--paginate", "--slurp", path, HOST[0], HOST[1]])?;
    Ok(pages.into_iter().flatten().collect())
}

/// The merged pull requests that brought in the commits after `since` up to `until`.
fn merged(root: &Path, options: &Options) -> Result<BTreeSet<u64>, Box<dyn Error>> {
    let range = format!("{}..{}", options.since, options.until);
    // A reversed range is empty, which would look like a run with nothing to label.
    let ancestor = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "merge-base",
            "--is-ancestor",
            &options.since,
            &options.until,
        ])
        .output()?;
    if ancestor.status.code() == Some(1) {
        return Err(format!(
            "`{}` isn't an ancestor of `{}`. Give the earlier revision to --since.",
            options.since, options.until
        )
        .into());
    }
    succeeded(ancestor, "git merge-base --is-ancestor")?;
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-list", &range, "--"])
        .output()?;
    let commits = succeeded(output, &format!("git rev-list {range}"))?;
    let mut numbers = BTreeSet::new();
    for commit in commits.lines() {
        let path = format!("repos/{}/commits/{commit}/pulls", options.repository);
        let merged = list::<PullRequest>(&path)?
            .into_iter()
            .filter(|pull| pull.merged_at.is_some());
        numbers.extend(merged.map(|pull| pull.number));
    }
    Ok(numbers)
}

/// The paths a pull request changes, with the earlier path of each renamed file.
fn files(repository: &str, number: u64) -> Result<Vec<String>, String> {
    let path = format!("repos/{repository}/pulls/{number}/files");
    Ok(list::<ChangedFile>(&path)?
        .into_iter()
        .flat_map(|file| std::iter::once(file.filename).chain(file.previous_filename))
        .collect())
}

/// Creates the label in the repository, or sets its color and description when it exists.
fn create(repository: &str, label: &str) -> Result<(), String> {
    let (color, description) = if label.starts_with("service: ") {
        ("1d76db", "Release notes: a service")
    } else {
        ("5319e7", "Release notes: an area")
    };
    // The lists are read from github.com, so the writes name it too, whatever `GH_HOST` says.
    gh::run(&[
        "label",
        "create",
        label,
        "--repo",
        &format!("github.com/{repository}"),
        "--color",
        color,
        "--description",
        description,
        "--force",
    ])
    .map(|_| ())
}

/// Adds each merged pull request's area labels. It removes no label, so a second run changes
/// nothing.
fn label(root: &Path, options: &Options, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let registry = fs::read_to_string(root.join(REGISTRY))
        .map_err(|error| format!("cannot read {REGISTRY}: {error}"))?;
    let areas = areas(&registry)?;
    let repository = &options.repository;
    let mut created = BTreeSet::new();
    let numbers = merged(root, options)?;
    for &number in &numbers {
        let files = files(repository, number)?;
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let labels = labels(&areas, &files);
        let shown = labels.iter().copied().collect::<Vec<_>>().join(", ");
        if labels.is_empty() {
            writeln!(out, "#{number}: no area")?;
            continue;
        }
        if options.dry_run {
            writeln!(out, "#{number}: would add {shown}")?;
            continue;
        }
        for &label in &labels {
            if !created.contains(label) {
                create(repository, label)?;
                created.insert(label);
            }
        }
        let path = format!("repos/{repository}/issues/{number}/labels");
        let fields: Vec<String> = labels.iter().map(|l| format!("labels[]={l}")).collect();
        let mut args = vec!["api", "--method", "POST", &path, HOST[0], HOST[1]];
        for field in &fields {
            args.extend(["-f", field]);
        }
        gh::run(&args)?;
        writeln!(out, "#{number}: added {shown}")?;
    }
    writeln!(out, "Merged pull requests read: {}.", numbers.len())?;
    Ok(())
}

/// Labels merged pull requests.
///
/// # Errors
///
/// Returns an error when an argument is unknown, the registry can't be read, or Git or GitHub
/// CLI fails.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    if args.next().as_deref().and_then(|task| task.to_str()) != Some("label") {
        return Err(USAGE.into());
    }
    let options = options(args)?;
    label(&content::repository()?, &options, &mut io::stdout())
}
