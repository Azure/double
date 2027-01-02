//! The service icon rule: a row that a person writes in `docs/services.md` may have a ✅ or a 🚧
//! only when the service's row in the generated coverage table on `docs/api-coverage.md` has the
//! same icon. `cargo xtask coverage` writes a ✅ there only when every operation of every API of the service is implemented,
//! and a 🚧 only when that was so at an earlier version, so a service without a row in that table
//! can't have either.

use std::collections::BTreeSet;

use azure_double_markdown as markdown;

use azure_double_service_registry::coverage::{
    COMPLETE, COMPLETE_BEFORE, END as COVERAGE_END, START as COVERAGE_START, row,
};

use super::Finding;

/// A finding for each row of the services page `text` at `path` whose first cell has a ✅ or a 🚧
/// that the first cell of the service's row in the coverage table on the API coverage page
/// `coverage` doesn't have. A coverage page without the table shows no icon.
pub(super) fn check(path: &str, text: &str, coverage: &str) -> Vec<Finding> {
    let generated = markdown::between(coverage, COVERAGE_START, COVERAGE_END)
        .map_or("", |[_, generated, _]| generated);
    let shown: BTreeSet<(&str, &str)> = generated.lines().filter_map(claim).collect();
    text.lines()
        .zip(1..)
        .filter_map(|(line, number)| Some((claim(line)?, number)))
        .filter(|(claim, _)| claim.1.is_empty() || !shown.contains(claim))
        .map(|((icon, _), number)| {
            Finding::error(
                path,
                number,
                format!(
                    "The row has a {icon}, but the service has no {icon} in the generated table under API Coverage. Use 🟡 when part of the service is implemented, or ❌ when nothing is."
                ),
            )
        })
        .collect()
}

/// The ✅ or 🚧 in the first cell of a table row, and the service that the row links, or an empty
/// string when it links none. Any other line has no claim, including a row with the icon in another
/// cell, which isn't the service's status.
fn claim(line: &str) -> Option<(&'static str, &str)> {
    let (cell, service) = row(line)?;
    let icon = [COMPLETE, COMPLETE_BEFORE]
        .into_iter()
        .find(|icon| cell.contains(icon))?;
    Some((icon, service))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines with a finding on a services page with `row` on its first and third lines, beside
    /// a coverage table in which only the vault is complete and only the store was at an earlier
    /// version.
    fn lines(row: &str) -> Vec<usize> {
        let page = format!("{row}\n\n{row}\n");
        let coverage = format!(
            "# API coverage\n\n{COVERAGE_START}\n| ✅ | [Vault](services/vault/README.md) | 2 of 2 |\n| 🟡 | [Queue](services/queue/README.md) | 1 of 2 | ✅ Queues: 1 of 1 |\n| 🚧 | [Store](services/store/README.md) | 1 of 2 |\n{COVERAGE_END}\n"
        );
        check("docs/services.md", &page, &coverage)
            .iter()
            .map(|finding| finding.line)
            .collect()
    }

    #[test]
    fn a_row_may_have_the_icon_of_the_generated_row() {
        for row in [
            "| ✅ | [Vault](services/vault/README.md) | All |",
            "| ✅ | [Vault](services/vault/README.md#coverage) | Uses [Queue](services/queue/README.md) |",
            "| 🟡 | [Queue](services/queue/README.md) | Part |",
            "| 🟡 | [Queue](services/queue/README.md) | ✅ Queues, ❌ messages |",
            "| 🚧 | [Store](services/store/README.md) | Part |",
            "| 🟡 | [Store](services/store/README.md) | Part |",
            "| ❌ | Mail | Nothing |",
            "✅ Implemented. 🟡 Partially implemented.",
        ] {
            assert_eq!(lines(row), [0; 0], "{row}");
        }
    }

    #[test]
    fn a_row_may_not_claim_more_than_the_generated_row() {
        for row in [
            "| ✅ | [Queue](services/queue/README.md) | Part |",
            "| ✅ Implemented | [Queue](services/queue/README.md#coverage) | Part |",
            "|✅| [Queue](services/queue/README.md) | Uses [Vault](services/vault/README.md) |",
            "| ✅ | [Graph](services/graph/README.md) | A service without a pin |",
            "| ✅ | Mail | A service without a page |",
            "| ✅ | [Store](services/store/README.md) | Complete at an earlier version |",
            "| 🚧 | [Vault](services/vault/README.md) | Complete now |",
            "| 🚧 | [Queue](services/queue/README.md) | Never complete |",
            "| 🚧 | Mail | A service without a page |",
        ] {
            assert_eq!(lines(row), [1, 3], "{row}");
        }
    }

    #[test]
    fn a_page_without_the_coverage_table_allows_no_icon() {
        let page = "# Services\n\n| ✅ | [Vault](services/vault/README.md) | All |\n";
        let coverage = "# API coverage\n\n| ✅ | [Vault](services/vault/README.md) | All |\n";

        assert_eq!(check("docs/services.md", page, coverage).len(), 1);
    }
}
