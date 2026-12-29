//! The cell length rule: a Markdown table cell on a service's page shows at most [`LIMIT`]
//! characters, because a longer one is hard to read in a column.
//!
//! The rule reads each cell's rendered text with `cell_texts` from `azure-double-markdown`, so a
//! link's target and other markup don't count. It skips a cell that is only a method and a path,
//! and the tables between the markers in [`EXEMPT`], which other tools read cell by cell.

use std::ops::RangeInclusive;

use azure_double_markdown as markdown;

use super::Finding;

/// The most characters that a cell may show.
const LIMIT: usize = 80;

/// The folder whose pages the rule checks.
const SERVICES: &str = "docs/services/";

/// The blocks whose tables may have longer cells: the operations that a service serves and the
/// factory's coverage matrix.
const EXEMPT: &[&str] = &["operations", "operations-matrix", "coverage-matrix"];

/// The methods that begin a route's cell.
const METHODS: &[&str] = &["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"];

/// Checks the cells of the Markdown file at `path`.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    if !path.starts_with(SERVICES) {
        return Vec::new();
    }
    long_cells(text)
        .into_iter()
        .map(|(line, length)| {
            Finding::error(
                path,
                line,
                format!(
                    "The table cell shows {length} characters, over the limit of {LIMIT}. Move the detail into a section below the table or into the code's documentation."
                ),
            )
        })
        .collect()
}

/// The line and the length of each cell over the limit.
fn long_cells(text: &str) -> Vec<(usize, usize)> {
    let exempt = exempt_lines(text);
    markdown::cell_texts(text)
        .into_iter()
        .filter(|(line, cell)| !is_route(cell) && !exempt.iter().any(|block| block.contains(line)))
        .map(|(line, cell)| (line, cell.chars().count()))
        .filter(|&(_, length)| length > LIMIT)
        .collect()
}

/// The lines of each block in [`EXEMPT`] that has both of its markers. A marker in a fenced code
/// block is an example, not a marker.
fn exempt_lines(text: &str) -> Vec<RangeInclusive<usize>> {
    let lines = markdown::lines(text);
    let mut blocks = Vec::new();
    for name in EXEMPT {
        let start = format!("<!-- {name}:start -->");
        let end = format!("<!-- {name}:end -->");
        let mut first = None;
        for &(number, line) in &lines {
            if line.trim_end() == start {
                first = Some(number);
            } else if line.trim_end() == end
                && let Some(first) = first.take()
            {
                blocks.push(first..=number);
            }
        }
    }
    blocks
}

/// Whether a cell is one method and one path, which can't be shortened.
fn is_route(cell: &str) -> bool {
    cell.split_once(' ').is_some_and(|(method, path)| {
        METHODS.contains(&method) && path.starts_with('/') && !path.contains(' ')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "docs/services/a/README.md";

    /// A table with one row for each length in `lengths`, its cell that many characters long.
    fn table(lengths: &[usize]) -> String {
        let rows: Vec<String> = lengths
            .iter()
            .map(|&length| format!("| {} |\n", "a".repeat(length)))
            .collect();
        format!("| A |\n|---|\n{}", rows.concat())
    }

    fn messages(findings: &[Finding]) -> Vec<String> {
        findings.iter().map(Finding::to_string).collect()
    }

    #[test]
    fn a_cell_over_the_limit_is_reported_with_its_line_and_length() {
        assert_eq!(check(PAGE, &table(&[LIMIT])), []);

        assert_eq!(
            messages(&check(PAGE, &table(&[1, LIMIT + 1]))),
            [
                "error: docs/services/a/README.md:4: The table cell shows 81 characters, over the limit of 80. Move the detail into a section below the table or into the code's documentation."
            ]
        );
    }

    #[test]
    fn only_the_rendered_text_counts() {
        let linked = format!(
            "| A |\n|---|\n| [{}](a/long/target/{}.md) |\n",
            "é".repeat(LIMIT),
            "b".repeat(LIMIT)
        );
        let code = format!("```text\n{}```\n", table(&[LIMIT + 1]));

        assert_eq!(check(PAGE, &linked), []);
        assert_eq!(check(PAGE, &code), []);
    }

    #[test]
    fn only_service_pages_are_checked() {
        let long = table(&[LIMIT + 1]);

        assert_eq!(check("docs/mail.md", &long), []);
        assert_eq!(check("CONTRIBUTING.md", &long), []);
        assert_eq!(check(PAGE, &long).len(), 1);
    }

    #[test]
    fn an_exempt_block_and_a_route_may_be_longer() {
        let long = table(&[LIMIT + 1]);
        for name in EXEMPT {
            let block = format!("<!-- {name}:start -->\n{long}<!-- {name}:end -->\n");
            assert_eq!(check(PAGE, &block), [], "{name}");
            // A block with no end exempts nothing, and neither does the text after a block.
            let open = format!("<!-- {name}:start -->\n{long}");
            assert_eq!(check(PAGE, &open).len(), 1, "{name}");
            assert_eq!(check(PAGE, &format!("{block}\n{long}")).len(), 1, "{name}");
        }

        let block = format!("<!-- operations:start -->\n{long}<!-- operations:end -->\n");
        assert_eq!(check(PAGE, &format!("{block}\n{block}")), [], "each block");
        let example = "```\n<!-- operations:start -->\n```\n";
        let after = format!("{example}\n{long}<!-- operations:end -->\n");
        assert_eq!(check(PAGE, &after).len(), 1, "a fenced marker");
        assert_eq!(check(PAGE, &format!("{example}\n{block}")), []);

        let route = format!("| A |\n|---|\n| `GET /{}` |\n", "a".repeat(LIMIT));
        let words = format!("| A |\n|---|\n| GET /a {} |\n", "a".repeat(LIMIT));
        assert_eq!(check(PAGE, &route), []);
        assert_eq!(check(PAGE, &words).len(), 1);
    }
}
