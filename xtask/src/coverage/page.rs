//! Writes the operations table of a service page.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write;

use super::pins::Pin;
use super::snapshot::{Spec, file_version, newer};
use super::sources::Marker;

/// The comment before the generated table.
pub(crate) const START: &str = "<!-- operations:start -->";
/// The comment after the generated table.
pub(crate) const END: &str = "<!-- operations:end -->";
/// The specs repository on GitHub.
const SPECS: &str = "https://github.com/Azure/azure-rest-api-specs";
/// The path from a service page to the workspace root.
const ROOT: &str = "../../../";

/// The text between the markers: the summary sentence and one row per operation of `spec`.
/// `named` holds the operations that the service's routes name, and `markers` the service's
/// test markers. When the pinned files carry more than one API version, the sentence counts
/// each file's operations at its own version and names the surface that serves them.
pub(crate) fn render(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>, markers: &[Marker]) -> String {
    let counted = |file: Option<&str>| {
        let operations: Vec<_> = spec
            .operations
            .iter()
            .filter(|operation| file.is_none_or(|file| operation.file == file))
            .collect();
        let implemented = operations
            .iter()
            .filter(|operation| named.contains(operation.id.as_str()))
            .count();
        (implemented, operations.len())
    };
    let (implemented, total) = counted(None);
    let short = &spec.commit[..7];
    let source = format!(
        "[azure-rest-api-specs at {short}]({SPECS}/tree/{})",
        spec.commit
    );
    let versions: BTreeSet<&str> = spec
        .files
        .iter()
        .map(|file| file_version(file).unwrap_or(&spec.api_version))
        .collect();
    let mut text = if versions.len() > 1 {
        let parts: Vec<String> = spec
            .files
            .iter()
            .map(|file| {
                let (implemented, total) = counted(Some(file));
                let name = file.rsplit('/').next().unwrap_or(file);
                let version = file_version(file).unwrap_or(&spec.api_version);
                format!(
                    "{implemented} of {total} operations of `{name}` at {version}{}",
                    surface(file)
                )
            })
            .collect();
        format!(
            "Azure Double implements {implemented} of {total} operations of {}, from {source}: {}.",
            pin.name,
            joined(&parts),
        )
    } else {
        format!(
            "Azure Double implements {implemented} of {total} operations of {} {}, from {source}.",
            pin.name, spec.api_version,
        )
    };
    if newer(&spec.newest_stable, &spec.api_version) == Ordering::Greater {
        let _ = write!(
            text,
            " The pinned specifications also publish the newer stable version {}.",
            spec.newest_stable
        );
    }
    text.push_str(
        "\n\n| Operation | Method and path | Status | Covering test |\n| --- | --- | --- | --- |\n",
    );
    for operation in &spec.operations {
        let (status, tests) = if named.contains(operation.id.as_str()) {
            let tests: BTreeSet<String> = markers
                .iter()
                .filter(|marker| marker.operation == operation.id)
                .map(|marker| format!("[`{}`]({ROOT}{})", marker.test, marker.file))
                .collect();
            (
                "Implemented",
                tests.into_iter().collect::<Vec<_>>().join(", "),
            )
        } else {
            ("Not implemented", "None".to_owned())
        };
        let _ = writeln!(
            text,
            "| [{id}]({SPECS}/blob/{commit}/{file}#L{line}) | `{method} {path}` | {status} | {tests} |",
            id = operation.id,
            commit = spec.commit,
            file = operation.file,
            line = operation.line,
            method = operation.method,
            path = operation.path,
        );
    }
    text
}

/// The surface that serves the operations of `file`, as a phrase that follows its version.
fn surface(file: &str) -> &'static str {
    if file.contains("/resource-manager/") {
        " through the Resource Manager"
    } else if file.contains("/data-plane/") {
        " on the data plane"
    } else {
        ""
    }
}

/// `parts` joined as an English list: `a and b`, or `a, b, and c`.
fn joined(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// The page with `block` between its markers, or `None` when the page lacks either marker.
pub(crate) fn replace(page: &str, block: &str) -> Option<String> {
    let start = page.find(START)? + START.len();
    let end = start + page[start..].find(END)?;
    Some(format!("{}\n{block}{}", &page[..start], &page[end..]))
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::Operation;
    use super::*;

    fn spec(newest: &str) -> Spec {
        let operation = |id: &str, method: &str, line| Operation {
            id: id.to_owned(),
            method: method.to_owned(),
            path: "/secrets/{name}".to_owned(),
            file: "specification/vault/stable/7.5/secrets.json".to_owned(),
            line,
        };
        Spec {
            short: "vault".to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: vec!["specification/vault/stable/7.5/secrets.json".to_owned()],
            newest_stable: newest.to_owned(),
            operations: vec![
                operation("SetSecret", "PUT", 5),
                operation("GetSecret", "GET", 8),
            ],
        }
    }

    fn pin() -> Pin {
        Pin {
            short: "vault".to_owned(),
            name: "Vault secrets".to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: Vec::new(),
            optional_version: Vec::new(),
            endpoint_paths: Vec::new(),
            owns: Vec::new(),
        }
    }

    fn marker(operation: &str, file: &str, test: &str) -> Marker {
        Marker {
            service: "vault".to_owned(),
            operation: operation.to_owned(),
            file: file.to_owned(),
            line: 1,
            test: test.to_owned(),
        }
    }

    #[test]
    fn the_table_lists_each_operation_with_its_status_and_tests() {
        let named = BTreeSet::from(["SetSecret"]);
        let markers = [marker(
            "SetSecret",
            "crates/server/tests/vault.rs",
            "sets_a_secret",
        )];

        let text = render(&pin(), &spec("7.5"), &named, &markers);

        assert_eq!(
            text,
            "Azure Double implements 1 of 2 operations of Vault secrets 7.5, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567).\n\
             \n\
             | Operation | Method and path | Status | Covering test |\n\
             | --- | --- | --- | --- |\n\
             | [SetSecret](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json#L5) | `PUT /secrets/{name}` | Implemented | [`sets_a_secret`](../../../crates/server/tests/vault.rs) |\n\
             | [GetSecret](https://github.com/Azure/azure-rest-api-specs/blob/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json#L8) | `GET /secrets/{name}` | Not implemented | None |\n"
        );
    }

    #[test]
    fn files_at_two_versions_are_counted_at_each_version_and_surface() {
        let mut spec = spec("7.5");
        let secrets = "specification/vault/data-plane/stable/7.5/secrets.json";
        let vaults = "specification/vault/resource-manager/stable/2026-05-15/vaults.json";
        spec.files = vec![secrets.to_owned(), vaults.to_owned()];
        for operation in &mut spec.operations {
            operation.file = secrets.to_owned();
        }
        spec.operations.push(Operation {
            id: "Vaults_Get".to_owned(),
            method: "GET".to_owned(),
            path: "/vaults/{name}".to_owned(),
            file: vaults.to_owned(),
            line: 3,
        });
        let named = BTreeSet::from(["SetSecret", "Vaults_Get"]);

        let text = render(&pin(), &spec, &named, &[]);

        assert!(
            text.starts_with(
                "Azure Double implements 2 of 3 operations of Vault secrets, from [azure-rest-api-specs at 0123456](https://github.com/Azure/azure-rest-api-specs/tree/0123456789abcdef0123456789abcdef01234567): 1 of 2 operations of `secrets.json` at 7.5 on the data plane and 1 of 1 operations of `vaults.json` at 2026-05-15 through the Resource Manager.\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_newer_stable_version_is_noted() {
        let text = render(&pin(), &spec("2026-04-01"), &BTreeSet::new(), &[]);

        assert!(
            text.contains(
                "/tree/0123456789abcdef0123456789abcdef01234567). The pinned specifications also publish the newer stable version 2026-04-01.\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn the_block_replaces_only_the_text_between_the_markers() {
        let page = "# Vault\n\n<!-- operations:start -->\nold\n<!-- operations:end -->\n\nAfter.\n";

        assert_eq!(
            replace(page, "new\n").unwrap(),
            "# Vault\n\n<!-- operations:start -->\nnew\n<!-- operations:end -->\n\nAfter.\n"
        );
        assert_eq!(replace("# Vault\n", "new\n"), None);
    }
}
