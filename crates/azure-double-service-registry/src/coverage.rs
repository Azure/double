//! The generated table of the API coverage of each pinned service, on the API coverage page.
//!
//! `cargo xtask coverage` writes the table between [`START`] and [`END`] in
//! `docs/api-coverage.md`. The first cell of a row holds the service's icon, and the second links
//! the service's page.

use azure_double_markdown::between;

/// The comment before the table on the API coverage page.
pub const START: &str = "<!-- coverage:start -->";
/// The comment after the table on the API coverage page.
pub const END: &str = "<!-- coverage:end -->";
/// The icon that says all of a service is implemented.
pub const COMPLETE: &str = "✅";
/// The icon that says all of a service was implemented at an earlier version.
pub const COMPLETE_BEFORE: &str = "🚧";

/// The start of a link from the services page or the API coverage page to a page of a service.
const LINK: &str = "(services/";

/// The first cell of the table row `line`, and the service whose folder the second cell links to,
/// or an empty string when it links to none. `None` when the line isn't a table row.
#[must_use]
pub fn row(line: &str) -> Option<(&str, &str)> {
    let mut cells = line.trim_start().strip_prefix('|')?.split('|');
    let icon = cells.next()?;
    let service = cells
        .next()
        .and_then(|cell| cell.split_once(LINK))
        .and_then(|(_, rest)| rest.split_once('/'))
        .map_or("", |(short, _)| short);
    Some((icon, service))
}

/// Whether the table on `page` shows that all of the service `short` is implemented. A page
/// without the table, or whose table has no row for the service, doesn't show it.
#[must_use]
pub fn complete(page: &str, short: &str) -> bool {
    between(page, START, END).is_some_and(|[_, table, _]| {
        table
            .lines()
            .filter_map(row)
            .any(|(icon, service)| service == short && icon.contains(COMPLETE))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_gives_its_icon_and_the_service_that_its_second_cell_links() {
        for (line, expected) in [
            (
                "| ✅ | [Vault](services/vault/README.md#coverage) | [Queue](services/queue/README.md) |",
                Some((" ✅ ", "vault")),
            ),
            ("| ❌ | Mail | Nothing |", Some((" ❌ ", ""))),
            ("|---|---|", Some(("---", ""))),
            ("✅ [Vault](services/vault/README.md)", None),
        ] {
            assert_eq!(row(line), expected, "{line}");
        }
    }

    #[test]
    fn only_a_marked_row_of_the_table_shows_a_complete_service() {
        let page = format!(
            "| ✅ | [Graph](services/graph/README.md) |\n{START}\n| ✅ | [Vault](services/vault/README.md) | 2 of 2 |\n| 🟡 | [Queue](services/queue/README.md) | ✅ |\n{END}\n"
        );

        assert!(complete(&page, "vault"));
        for short in ["queue", "graph", ""] {
            assert!(!complete(&page, short), "{short}");
        }
        assert!(!complete(&page.replace(END, ""), "vault"));
    }
}
