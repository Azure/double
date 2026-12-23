//! The tables of a Markdown page, with the number of cells each row has as written.

use pulldown_cmark::{Event, Tag};

use crate::parser;

/// One table of a page, as GitHub renders it.
#[derive(Debug, PartialEq, Eq)]
pub struct Table {
    /// The line of the header row, counted from 1. The delimiter row is the line after it.
    pub header: usize,
    /// The number of cells in the header row, which is the table's number of columns.
    pub columns: usize,
    /// The line of each body row, counted from 1, and its number of cells as written.
    pub rows: Vec<(usize, usize)>,
}

/// Returns each table of `text`, read as `CommonMark` with GitHub's tables, so a table ends
/// where an empty line or another block starts, and a table in a list item or a block quote
/// counts.
///
/// GitHub drops a row's extra cells and leaves its missing ones empty, so `rows` counts the cells
/// as written. Like GitHub, it splits a row at each `|` without a backslash before it, even in
/// inline code.
#[must_use]
pub fn tables(text: &str) -> Vec<Table> {
    let breaks: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let line = |offset: usize| breaks.partition_point(|&at| at < offset) + 1;
    let row = |offset: usize| {
        let rest = &text[offset..];
        cells(rest.lines().next().unwrap_or(rest))
    };
    let mut tables = Vec::new();
    for (event, range) in parser(text).into_offset_iter() {
        match event {
            Event::Start(Tag::TableHead) => tables.push(Table {
                header: line(range.start),
                columns: row(range.start),
                rows: Vec::new(),
            }),
            Event::Start(Tag::TableRow) => {
                if let Some(table) = tables.last_mut() {
                    table.rows.push((line(range.start), row(range.start)));
                }
            }
            _ => {}
        }
    }
    tables
}

/// Counts the cells of a row: one more than its `|` without a backslash right before them,
/// without the `|` that opens the row and the one that closes it. As on GitHub, a `|` after any
/// backslash, even an escaped one, is text.
fn cells(row: &str) -> usize {
    let row = row.trim();
    let pipes = row
        .match_indices('|')
        .filter(|&(at, _)| !row[..at].ends_with('\\'))
        .count();
    let outer = usize::from(row.starts_with('|'))
        + usize::from(row.len() > 1 && row.ends_with('|') && !row.ends_with("\\|"));
    pipes + 1 - outer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_has_its_header_columns_and_rows_as_written() {
        let text = "Text.\n\n| A | B |\n|:--|--:|\n| `a\\|b` | c |\n| d | e | f |\n\nA | B\n--|--\n| a |\n";

        assert_eq!(
            tables(text),
            [
                Table {
                    header: 3,
                    columns: 2,
                    rows: vec![(5, 2), (6, 3)],
                },
                Table {
                    header: 8,
                    columns: 2,
                    rows: vec![(10, 1)],
                },
            ]
        );
    }

    #[test]
    fn a_pipe_in_inline_code_splits_a_cell() {
        let text = "| A | B |\n|---|---|\n| `check [--check | --refresh]` | c |\n";

        assert_eq!(tables(text)[0].rows, [(3, 3)]);
    }

    #[test]
    fn a_pipe_after_any_backslash_is_text() {
        let text = "| A |\n|---|\n| x \\| y |\n| x \\\\| y |\n";

        assert_eq!(tables(text)[0].rows, [(3, 1), (4, 1)]);
    }

    #[test]
    fn a_table_ends_where_another_block_starts() {
        let text = "| A |\n|---|\n| a |\n# Heading\n| b |\n\n| C |\n|---|\n```text\n| c |\n```\n";
        let rows: Vec<_> = tables(text).into_iter().map(|table| table.rows).collect();

        assert_eq!(rows, [vec![(3, 1)], vec![]]);
    }

    #[test]
    fn a_table_in_a_list_item_or_a_block_quote_counts() {
        let text =
            "- Item:\n\n  | A | B |\n  |---|---|\n  | a | b |\n\n> | C |\n> |---|\n> | c |\n";
        let found: Vec<_> = tables(text)
            .into_iter()
            .map(|table| (table.header, table.columns, table.rows))
            .collect();

        assert_eq!(found, [(3, 2, vec![(5, 2)]), (7, 1, vec![(9, 1)])]);
    }

    #[test]
    fn a_header_and_delimiter_row_with_other_cell_counts_make_no_table() {
        assert_eq!(tables("| A | B |\n|---|\n| a | b |\n"), []);
    }
}
