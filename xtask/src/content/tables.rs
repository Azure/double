//! The table rule: each line of a tracked Markdown file that starts with `|`
//! outside a code block is a row of a table that GitHub renders, and each row
//! starts with `|` and has as many cells as its table's header. Tables in
//! list items are valid, but tables in block quotes are not.
//!
//! The rule reads the tables with `tables` from `azure-double-markdown`. A line
//! that starts with `|` outside a table renders as text with its pipes, as
//! happens when an empty line splits a table. GitHub drops a row's extra cells
//! and leaves missing ones empty.

use std::collections::HashSet;

use azure_double_markdown as markdown;

use super::Finding;

/// Whether the rule reads the file: Markdown, except fixtures, which hold test
/// data.
pub(super) fn applies(path: &str) -> bool {
    super::links::applies(path)
}

/// Checks the tables of the Markdown file at `path`.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    // Use the same line numbers for parsed rows and the scan for stray pipes.
    let normalized;
    let text = if text
        .match_indices('\r')
        .any(|(at, _)| !text[at + 1..].starts_with('\n'))
    {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        text
    };
    let tables = markdown::tables(text);
    let mut in_table = HashSet::new();
    let mut findings = Vec::new();
    for table in &tables {
        in_table.extend([table.header, table.header + 1]);
        if table.in_block_quote {
            findings.push(Finding::error(
                path,
                table.header,
                "Move the table out of its block quote.",
            ));
        }
        for &number in &table.missing_leading_pipes {
            findings.push(Finding::error(
                path,
                number,
                "Start the table row with a leading pipe (`|`).",
            ));
        }
        for &(number, cells) in &table.rows {
            in_table.insert(number);
            if cells != table.columns {
                findings.push(Finding::error(
                    path,
                    number,
                    format!(
                        "The row has {cells} cells and its table's header has {}, so GitHub drops or fills cells. Escape a `|` inside a cell as `\\|`, also in inline code.",
                        table.columns
                    ),
                ));
            }
        }
    }
    // The line of the last line outside a table that starts with `|`, so a
    // block of such lines is reported once, at its first line.
    let mut stray = 0;
    for (number, line) in markdown::outside_code(text) {
        if !line.trim_start().starts_with('|') || in_table.contains(&number) {
            continue;
        }
        if stray == 0 || stray + 1 != number {
            findings.push(Finding::error(
                path,
                number,
                "The line starts with `|` but isn't in a table, so GitHub renders it as text. A table starts with a header row and a delimiter row, such as `|---|---|`, with as many cells, and ends at an empty line or another block. Remove an empty line that splits a table, or add a header and a delimiter row.",
            ));
        }
        stray = number;
    }
    findings.sort_by_key(|finding| finding.line);
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(findings: &[Finding]) -> Vec<usize> {
        findings.iter().map(|finding| finding.line).collect()
    }

    #[test]
    fn tables_pass() {
        let text = "Text.\n\n| A | B |\n|:--|--:|\n| `a\\|b` | c |\n\n```text\n| code |\n```\n";

        assert_eq!(check("page.md", text), []);
    }

    #[test]
    fn rows_without_leading_pipes_are_reported() {
        let text = "A | B\n---|---\na | b\n| c | d |\n";
        let findings = check("page.md", text);

        assert_eq!(lines(&findings), [1, 2, 3]);
        assert!(
            findings
                .iter()
                .all(|finding| finding.message.contains("leading pipe"))
        );
    }

    #[test]
    fn table_rows_with_bare_carriage_returns_are_checked() {
        let text = "| A | B |\r|---|---|\ra | b\r";
        let findings = check("page.md", text);

        assert_eq!(lines(&findings), [3]);
        assert!(findings[0].message.contains("leading pipe"));
    }

    #[test]
    fn a_table_with_mixed_line_endings_passes() {
        let text = "Intro.\r\r| A | B |\n|---|---|\r\n| a | b |\n";

        assert_eq!(check("page.md", text), []);
    }

    #[test]
    fn a_nonbreaking_space_before_a_pipe_is_a_cell() {
        let text = "| A | B |\n|---|---|\n\u{a0}| a | b |\n";
        let findings = check("page.md", text);

        assert_eq!(lines(&findings), [3, 3]);
        assert!(findings[0].message.contains("leading pipe"));
        assert!(findings[1].message.contains("3 cells"));
    }

    #[test]
    fn a_table_inside_a_block_quote_is_reported() {
        let text = "> - Item:\n>\n>   | A | B |\n>   |---|---|\n>   | a | b |\n";
        let findings = check("page.md", text);

        assert_eq!(lines(&findings), [3]);
        assert!(findings[0].message.contains("block quote"));
    }

    #[test]
    fn a_table_inside_a_list_item_passes() {
        let text = "- Item:\n\n  | A | B |\n  |---|---|\n  | a | b |\n";

        assert_eq!(check("page.md", text), []);
    }

    #[test]
    fn an_escaped_pipe_inside_a_cell_passes() {
        let text = "| A | B |\n|---|---|\n| a \\| b | c |\n";

        assert_eq!(check("page.md", text), []);
    }

    #[test]
    fn an_empty_line_that_splits_a_table_is_reported_once() {
        let text = "| A | B |\n|---|---|\n| a | b |\n\n| c | d |\n| e | f |\n";
        let findings = check("docs/page.md", text);

        assert_eq!(lines(&findings), [5]);
        assert!(
            findings[0].to_string().starts_with(
                "error: docs/page.md:5: The line starts with `|` but isn't in a table"
            )
        );
    }

    #[test]
    fn a_line_after_a_block_that_ends_a_table_is_reported() {
        let text = "| A |\n|---|\n| a |\n# Heading\n| b |\n";

        assert_eq!(lines(&check("page.md", text)), [5]);
    }

    #[test]
    fn a_pipe_in_inline_code_splits_a_cell_unless_escaped() {
        let text = "| Path | Command |\n|---|---|\n| `a` | `check [--check | --refresh]` |\n| `b` | `check [--check \\| --refresh]` |\n";
        let findings = check("page.md", text);

        assert_eq!(lines(&findings), [3]);
        assert!(
            findings[0]
                .message
                .starts_with("The row has 3 cells and its table's header has 2")
        );
    }

    #[test]
    fn a_header_and_delimiter_row_with_other_cell_counts_are_reported() {
        assert_eq!(
            lines(&check("page.md", "| A | B |\n|---|\n| a | b |\n")),
            [1]
        );
    }
}
