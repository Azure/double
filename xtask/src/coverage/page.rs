//! Writes the operations table of a service page.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write;

use super::pins::Pin;
use super::snapshot::{Spec, newer};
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
/// test markers.
pub(crate) fn render(pin: &Pin, spec: &Spec, named: &BTreeSet<&str>, markers: &[Marker]) -> String {
    let implemented = spec
        .operations
        .iter()
        .filter(|operation| named.contains(operation.id.as_str()))
        .count();
    let short = &spec.commit[..7];
    let mut text = format!(
        "Azure Double implements {implemented} of {} operations of {} {}, from [azure-rest-api-specs at {short}]({SPECS}/tree/{}).",
        spec.operations.len(),
        pin.name,
        spec.api_version,
        spec.commit,
    );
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
