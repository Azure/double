//! The portal picture rule: each portal picture in the documentation has its own record in
//! `portal/screenshots`, which names the script that produces it. The rule reads no pixels and
//! starts no browser, and it doesn't fail on a picture that's out of date.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;

use super::Finding;
use crate::screenshots::records::{Files, Record, Source, is_fixture, is_picture, record_path};

/// Whether the repository has a portal whose pictures the rule covers.
pub(super) fn applies(path: &str) -> bool {
    path == "portal/shell.html" || path.starts_with("portal/screenshots/")
}

/// A finding for each portal picture with no record, and for each record that doesn't hold.
pub(super) fn check(root: &Path, tracked: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    let tracked: BTreeSet<&str> = tracked.iter().map(String::as_str).collect();
    let mut files = Files::new(root, Source::Tree)?;
    let records = match files.records() {
        Ok(records) => records,
        Err(error) => {
            return Ok(vec![Finding::error(
                "portal/screenshots",
                1,
                error.to_string(),
            )]);
        }
    };
    let overview = files.links("docs/portal.md")?;
    let mut findings = Vec::new();
    let covered: BTreeSet<&str> = records.values().map(|r| r.file.as_str()).collect();
    for &picture in &tracked {
        let portal = is_picture(picture)
            && (picture.starts_with("docs/images/portal-")
                || (picture.starts_with("docs/services/") && picture.contains("/images/"))
                || overview.contains(picture));
        if portal && !covered.contains(picture) {
            findings.push(Finding::error(
                picture,
                1,
                format!(
                    "No script produces this portal picture. Add {} and run `cargo xtask screenshots`.",
                    record_path(picture)
                ),
            ));
        }
    }
    let mut links = BTreeMap::new();
    for (path, record) in &records {
        if !links.contains_key(&record.doc) {
            links.insert(record.doc.clone(), files.links(&record.doc)?);
        }
        let shown = links
            .get(&record.doc)
            .is_some_and(|links| links.contains(&record.file));
        let mut messages = faults(path, record, shown, &tracked, &files);
        if record.portal
            && !record.uncovered
            && let Some(script) = &record.script
            && tracked.contains(script.as_str())
        {
            messages.extend(files.source_fault(script)?);
        }
        for message in messages {
            findings.push(Finding::error(path, 1, message));
        }
    }
    Ok(findings)
}

fn faults(
    path: &str,
    record: &Record,
    shown: bool,
    tracked: &BTreeSet<&str>,
    files: &Files<'_>,
) -> Vec<String> {
    let mut faults = Vec::new();
    if record.conflicted {
        faults.push("It has a merge conflict. Run `cargo xtask screenshots`.".to_owned());
    }
    if path != record_path(&record.file) {
        faults.push(format!("Name the file {}.", record_path(&record.file)));
    }
    if !tracked.contains(record.file.as_str()) {
        faults.push(format!(
            "{} isn't a tracked file. Delete this record, or take the picture.",
            record.file
        ));
    }
    if !shown {
        faults.push(format!(
            "{} doesn't show {}. Name the page that does, or run `cargo xtask screenshots` to \
             delete an unused picture.",
            record.doc, record.file
        ));
    }
    if record.uncovered || !record.portal {
        return faults;
    }
    match &record.script {
        None => faults.push("Name the script that writes the picture.".to_owned()),
        Some(script) if !tracked.contains(script.as_str()) => {
            faults.push(format!("{script} isn't a tracked file."));
        }
        Some(_) => {}
    }
    match &record.page {
        None => faults.push("Name the portal page that the picture shows.".to_owned()),
        Some(page) if !tracked.contains(format!("portal/dist/{page}").as_str()) => {
            faults.push(format!("portal/dist has no page {page}."));
        }
        Some(_) => {}
    }
    for input in &record.inputs {
        if files.expand(input).is_empty() {
            faults.push(format!("The input {input} names no file."));
        } else if is_fixture(input) {
            faults.push(format!(
                "The input {input} is a test fixture. A picture shows data seeded into the real \
                 azure-double."
            ));
        }
    }
    faults
}
