//! The rules for which files a service build may change. The build-the-fake check holds the
//! build's commit to them, and the check-branch step the whole branch.
use crate::docs::SERVICES;
use crate::late::{changed, declared_crate, text_at};
use crate::lists::{beside_catalog, beside_crate_table, beside_suites};
use crate::pins;
use crate::registry::{self, Registry};
use crate::{Defect, defect};
use azure_double_service_registry::not_emulated::without;
use std::path::Path;

/// What one service build may change.
pub(crate) struct Lane<'a> {
    pub(crate) registry: &'a Registry,
    pub(crate) short: &'a str,
    /// Files every service build may change.
    pub(crate) shared: &'a [String],
    /// The commit that holds the service's registration: its provider crate must be declared
    /// there, and its pin and snapshot entry are compared from there.
    pub(crate) registered: &'a str,
    /// Other files an earlier step of this run may change.
    pub(crate) granted: &'a dyn Fn(&str) -> bool,
}

/// The files `commit` changes since `base` besides the crate table, suite entries, and catalog
/// entry, and a defect for each that `lane` doesn't hold: the service's registered paths, its
/// declared provider crate, the shared files, its own pin and snapshot entry, and what `lane`
/// grants.
pub(crate) fn not_owned(
    root: &Path,
    base: &str,
    commit: &str,
    lane: &Lane<'_>,
) -> Result<(Vec<String>, Vec<Defect>), Defect> {
    let Lane {
        registry,
        short,
        shared,
        registered,
        granted,
    } = *lane;
    let occupied = registry.paths(short);
    let files = changed(root, base, commit)
        .and_then(|files| beside_crate_table(root, base, commit, files))
        .and_then(|files| beside_catalog(root, base, commit, files, short))
        .and_then(|files| {
            beside_suites(root, base, commit, files, |file| {
                occupied
                    .iter()
                    .any(|pattern| registry::matches(pattern, file))
            })
        })
        .map_err(|error| defect("diff-failed", format!("{base}...{commit}: {error}")))?;
    let mut defects = pin_changes(root, registered, commit, short, &files);
    let provider = registry.provider_crate(short).and_then(|directory| {
        let pattern = format!("crates/{directory}/**");
        if !files.iter().any(|file| registry::matches(&pattern, file)) {
            return None;
        }
        match declared_crate(root, registered, directory) {
            Ok(true) => Some(pattern),
            Ok(false) => None,
            Err(error) => {
                defects.push(defect("provider-manifest", error));
                // The manifest defect already explains why this crate cannot pass.
                Some(pattern)
            }
        }
    });
    defects.extend(
        files
            .iter()
            .filter(|file| {
                !matches!(file.as_str(), pins::REGISTRY | pins::SNAPSHOT)
                    && !occupied
                        .iter()
                        .chain(provider.iter())
                        .chain(shared)
                        .any(|pattern| registry::matches(pattern, file))
                    && !granted(file)
            })
            .map(|file| defect("path-not-owned", file.clone())),
    );
    Ok((files, defects))
}

/// A defect for each change to the registry or the operations snapshot beyond the service's
/// own `spec` pin and snapshot entry, for a changed entry of an unchanged pin, for an empty
/// `unpinned` list that the build adds to the pin or keeps with other specification files, and
/// for a wrong `complete_as_of`.
fn pin_changes(
    root: &Path,
    base: &str,
    commit: &str,
    short: &str,
    files: &[String],
) -> Vec<Defect> {
    let mut defects = Vec::new();
    for path in [pins::REGISTRY, pins::SNAPSHOT] {
        if !files.iter().any(|file| file == path) {
            continue;
        }
        let at_both = |path| {
            text_at(root, base, path).and_then(|before| Ok((before, text_at(root, commit, path)?)))
        };
        let detail = match at_both(path) {
            Err(error) => Some(error),
            Ok((before, after)) if path == pins::REGISTRY => match text_at(root, base, SERVICES) {
                Err(error) => Some(error),
                Ok(page) => pins::registry_change(
                    short,
                    page.as_deref().unwrap_or_default(),
                    before.as_deref().unwrap_or_default(),
                    after.as_deref().unwrap_or_default(),
                ),
            },
            Ok((before, after)) => match at_both(pins::REGISTRY) {
                Err(error) => Some(error),
                Ok((registry_before, registry_after)) => pins::snapshot_change(
                    short,
                    registry_before.as_deref().unwrap_or_default(),
                    registry_after.as_deref().unwrap_or_default(),
                    before.as_deref(),
                    after.as_deref(),
                ),
            },
        };
        defects.extend(detail.map(|detail| defect("pin-not-owned", detail)));
    }
    defects
}

/// The check reports edits outside the coverage table, which is read by its markers, and the rows
/// of the services list `own` accepts. When `removes` is true, the build may also remove the
/// service named by `service` from Not Emulated. Every service shares the page.
/// `cargo xtask coverage` writes only the coverage table, and its check fails while a registered
/// service is listed as not emulated.
pub(crate) fn services_page(
    root: &Path,
    base: &str,
    commit: &str,
    removes: bool,
    service: Option<&str>,
    own: &dyn Fn(&str) -> bool,
) -> Option<Defect> {
    // `not_owned` reports a comparison that fails.
    let Ok(files) = changed(root, base, commit) else {
        return None;
    };
    if !files.iter().any(|file| file == SERVICES) {
        return None;
    }
    let texts = text_at(root, base, SERVICES)
        .and_then(|before| Ok((before, text_at(root, commit, SERVICES)?)));
    let detail = match texts {
        Err(error) => error,
        Ok((before, after)) => {
            let around = |page: &Option<String>| {
                let page = without_rows(page.as_deref()?, own);
                crate::docs::around_counts(&page)
                    .map(|(before, after)| (before.to_owned(), after.to_owned()))
            };
            match (around(&before), around(&after)) {
                (Some(before), Some(after))
                    if before == after
                        || service.is_some_and(|name| emulates(&before, name) == after) =>
                {
                    return None;
                }
                (_, None) => {
                    format!("{SERVICES} doesn't hold one coverage table between its markers")
                }
                _ if removes => format!(
                    "{SERVICES}: the build changes more than the coverage table and its own service's entry under Not Emulated"
                ),
                _ => format!("{SERVICES}: the build changes more than the coverage table"),
            }
        }
    };
    Some(defect("table-not-owned", detail))
}

/// Whether `row` of the services list is the service's: its first cell links to the service's
/// documentation or names the service.
pub(crate) fn own_row(registry: &Registry, short: &str, row: &str) -> bool {
    let cell = row.trim_start_matches('|').split('|').next().unwrap_or("");
    let cell = cell.trim();
    let (name, target) = cell
        .strip_prefix('[')
        .and_then(|link| link.split_once("]("))
        .map_or((cell, ""), |(name, target)| (name, target));
    let name = name
        .split(" (")
        .next()
        .unwrap_or(name)
        .trim()
        .to_lowercase();
    target.starts_with(&format!("services/{short}/"))
        || registry
            .forms(short)
            .iter()
            .any(|form| form.to_lowercase() == name)
}

/// The services page around its coverage table once `service` isn't listed as not emulated.
fn emulates((before, after): &(String, String), service: &str) -> (String, String) {
    (without(before, service), without(after, service))
}

/// `page` without the rows of its "Emulated Services" table that `own` accepts.
fn without_rows(page: &str, own: &dyn Fn(&str) -> bool) -> String {
    let mut listed = false;
    page.split_inclusive('\n')
        .filter(|line| {
            if line.starts_with("## ") {
                listed = line.trim_end() == "## Emulated Services";
            }
            !(listed && line.starts_with('|') && own(line))
        })
        .collect()
}
