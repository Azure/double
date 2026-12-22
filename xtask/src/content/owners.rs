//! Each file under `crates/azure-double/tests/` has exactly one owner: one service whose `paths`
//! in the service registry match it, or the registry's `shared` list. A service build may change
//! only its own service's paths and the shared files, so a test file without an owner fails the
//! build that must change it, and a file with two owners leaves it unclear whose build may.

use azure_double_service_registry::{matches, paths, services, shared};

use super::Finding;

/// The service registry, relative to the repository.
pub(super) const REGISTRY: &str = "docs/services/services.yaml";

/// The folder whose files need an owner.
const TESTS: &str = "crates/azure-double/tests/";

/// What the owner check reads of a tracked path.
pub(super) fn applies(path: &str) -> bool {
    path.starts_with(TESTS)
}

/// A finding for each tracked file under the tests folder that the registry text `registry`
/// gives no owner, or more than one. A registry that can't be read is one finding.
pub(super) fn check(paths_in_repository: &[String], registry: &str) -> Vec<Finding> {
    let tests: Vec<&String> = paths_in_repository
        .iter()
        .filter(|path| applies(path))
        .collect();
    if tests.is_empty() {
        return Vec::new();
    }
    let owners = match owners(registry) {
        Ok(owners) => owners,
        Err(error) => {
            return vec![Finding::error(
                REGISTRY,
                1,
                format!("The test file owner check can't read the registry: {error}."),
            )];
        }
    };
    tests
        .into_iter()
        .filter_map(|file| {
            let matched: Vec<&str> = owners
                .iter()
                .filter(|(_, patterns)| patterns.iter().any(|pattern| matches(pattern, file)))
                .map(|(name, _)| name.as_str())
                .collect();
            match matched.as_slice() {
                [_] => None,
                [] => Some(Finding::error(
                    file,
                    1,
                    format!(
                        "No service's `paths` and no `shared` entry in {REGISTRY} match this test file, so a build that changes it fails `path-not-owned`. Add it to the `paths` of the service it tests, or to `shared` when it tests none."
                    ),
                )),
                several => Some(Finding::error(
                    file,
                    1,
                    format!(
                        "{} owners match this test file: {}. Keep it in the `paths` of one service, or in `shared`.",
                        several.len(),
                        several.join(", ")
                    ),
                )),
            }
        })
        .collect()
}

/// Each service's short name with its `paths`, then `shared` with the shared list.
fn owners(registry: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut owners = Vec::new();
    for service in services(registry)? {
        let short = service["short"]
            .as_str()
            .ok_or("every service needs a `short`")?;
        let patterns = paths(&service).map_err(|error| format!("{short}: {error}"))?;
        owners.push((short.to_owned(), patterns));
    }
    owners.push(("shared".to_owned(), shared(registry)?));
    Ok(owners)
}
