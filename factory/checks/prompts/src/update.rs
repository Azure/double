//! The check for a new target base that a run in progress takes to pick up newer prompts and
//! checks. The update must descend from the run's recorded target base and change only the files
//! the procedure for a run in progress names, so a run never takes other work as its base.

use crate::{Defect, crates, defect, late};
use std::path::Path;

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

/// Defects for taking the commit that the target-base text `to` names in place of the one `from`
/// names, in the repository at `root`.
pub(crate) fn check(root: &Path, from: &str, to: &str) -> Result<Vec<Defect>, String> {
    let resolve = |text: &str| crates::start(root, text);
    let (from, to) = match (resolve(from), resolve(to)) {
        (Ok(from), Ok(to)) => (from, to),
        (from, to) => {
            let errors = [from.err(), to.err()].into_iter().flatten();
            let unresolved = |error: String| defect("target-base-unresolved", error);
            return Ok(errors.map(unresolved).collect());
        }
    };
    let ancestry = late::git(root, &["merge-base", "--is-ancestor", &from, &to]);
    if ancestry.is_err() {
        let detail = format!("{to} doesn't descend from the run's target base {from}");
        return Ok(vec![defect("update-not-descendant", detail)]);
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
    use super::allowed;

    #[test]
    fn only_the_listed_files_and_folders_are_allowed() {
        assert!(allowed("factory/prompts/service-build/build-the-fake.md"));
        assert!(allowed("Cargo.lock"));
        assert!(!allowed("factory/runner/src/main.rs"));
        assert!(!allowed("Cargo.toml.orig"));
        assert!(!allowed("crates/azure-double-cloud-extra/src/lib.rs"));
    }
}
