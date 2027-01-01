//! The tables of a Markdown page: each row's cell count and each cell's source and rendered text.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::{options, parser};

/// One table of a page, as GitHub renders it.
#[derive(Debug, PartialEq, Eq)]
pub struct Table {
    /// The line of the header row, counted from 1. The delimiter row is the line after it.
    pub header: usize,
    /// The number of cells in the header row, which is the table's number of columns.
    pub columns: usize,
    /// The line of each body row, counted from 1, and its number of cells as written.
    pub rows: Vec<(usize, usize)>,
    /// Whether the table is inside a block quote, directly or through other containers.
    pub in_block_quote: bool,
    /// Lines of the header, delimiter, or body rows that start without a pipe.
    pub missing_leading_pipes: Vec<usize>,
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
    let breaks = line_breaks(text);
    let row = |offset: usize| {
        text[offset..]
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default()
    };
    let mut tables = Vec::new();
    let mut quotes = 0;
    for (event, range) in parser(text).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::TableHead) => {
                let header = line_at(&breaks, range.start);
                let source = row(range.start).trim_start_matches([' ', '\t']);
                let delimiter = row(breaks[header - 1] + 1).trim_start_matches([' ', '\t', '>']);
                let missing_leading_pipes = [(header, source), (header + 1, delimiter)]
                    .into_iter()
                    .filter_map(|(number, source)| (!source.starts_with('|')).then_some(number))
                    .collect();
                tables.push(Table {
                    header,
                    columns: cells(source),
                    rows: Vec::new(),
                    in_block_quote: quotes != 0,
                    missing_leading_pipes,
                });
            }
            Event::Start(Tag::TableRow) => {
                if let Some(table) = tables.last_mut() {
                    let number = line_at(&breaks, range.start);
                    let source = row(range.start).trim_start_matches([' ', '\t']);
                    table.rows.push((number, cells(source)));
                    if !source.starts_with('|') {
                        table.missing_leading_pipes.push(number);
                    }
                }
            }
            _ => {}
        }
    }
    tables
}

fn line_breaks(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter_map(|(at, &byte)| {
            (byte == b'\n' || (byte == b'\r' && bytes.get(at + 1) != Some(&b'\n'))).then_some(at)
        })
        .collect()
}

fn line_at(breaks: &[usize], offset: usize) -> usize {
    breaks.partition_point(|&at| at < offset) + 1
}

/// Returns the line, counted from 1, and the text of each table cell of `text`, header cells
/// included, as a reader sees it rendered.
///
/// The text is what remains without the markup: a link's text without its target, a code span's
/// content, and a character reference as its character. An image, an HTML tag or comment, and a
/// footnote reference add nothing. A cell that GitHub drops from a row isn't listed.
#[must_use]
pub fn cell_texts(text: &str) -> Vec<(usize, String)> {
    joined(read_cell_lines(text, cell_events(text)))
}

/// Returns the line, counted from 1, and the rendered lines of each table cell of `text`, header
/// cells included, as [`cell_texts`] reads them, split at each `<br>` tag.
///
/// A `<br>`, `<br/>`, or `<br />` in any letter case starts a new line, so a cell with no such
/// tag has one line, and a cell that ends with one has an empty last line.
#[must_use]
pub fn cell_lines(text: &str) -> Vec<(usize, Vec<String>)> {
    read_cell_lines(text, cell_events(text))
}

fn joined(cells: Vec<(usize, Vec<String>)>) -> Vec<(usize, String)> {
    cells
        .into_iter()
        .map(|(line, lines)| (line, lines.concat()))
        .collect()
}

/// Whether the inline HTML `html` is a line break tag.
fn is_break(html: &str) -> bool {
    html.trim()
        .strip_prefix('<')
        .and_then(|tag| tag.strip_suffix('>'))
        .map(|tag| tag.trim_end().trim_end_matches('/').trim_end())
        .is_some_and(|tag| tag.eq_ignore_ascii_case("br"))
}

/// Returns each table header cell's line and rendered label, with autolinks replaced by spaces.
#[must_use]
pub fn header_cell_labels(text: &str) -> Vec<(usize, String)> {
    let mut header = false;
    let mut autolink = false;
    let labels = cell_events(text).filter_map(|(event, range)| {
        match event {
            Event::Start(Tag::TableHead) => header = true,
            Event::End(TagEnd::TableHead) => header = false,
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) if header => {
                autolink = true;
                return Some((Event::Text(" ".into()), range));
            }
            Event::End(TagEnd::Link) => autolink = false,
            _ => {}
        }
        (header && !autolink).then_some((event, range))
    });
    joined(read_cell_lines(text, labels))
}

fn cell_events(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    // Struck-through text shows without its `~~`.
    Parser::new_ext(text, options() | Options::ENABLE_STRIKETHROUGH).into_offset_iter()
}

fn read_cell_lines<'a>(
    text: &str,
    events: impl Iterator<Item = (Event<'a>, Range<usize>)>,
) -> Vec<(usize, Vec<String>)> {
    let breaks = line_breaks(text);
    let mut cells: Vec<(usize, Vec<String>)> = Vec::new();
    let mut row_line = 1;
    let mut inside = false;
    let mut images = 0_usize;
    for (event, range) in events {
        match event {
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                row_line = line_at(&breaks, range.start);
            }
            Event::Start(Tag::TableCell) => {
                cells.push((row_line, vec![String::new()]));
                inside = true;
            }
            Event::End(TagEnd::TableCell) => inside = false,
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images = images.saturating_sub(1),
            Event::Text(shown) | Event::Code(shown) if inside && images == 0 => {
                if let Some(line) = cells.last_mut().and_then(|(_, lines)| lines.last_mut()) {
                    line.push_str(&shown);
                }
            }
            Event::InlineHtml(html) if inside && images == 0 && is_break(&html) => {
                if let Some((_, lines)) = cells.last_mut() {
                    lines.push(String::new());
                }
            }
            _ => {}
        }
    }
    cells
}

/// One parsed table row with its cells as written.
#[derive(Debug)]
pub struct SourceRow<'a> {
    /// The row's line, counted from 1.
    pub line: usize,
    /// Whether this row is the table's header.
    pub is_header: bool,
    /// The row's source cells, including cells beyond the table's width.
    pub cells: Vec<&'a str>,
}

/// Returns the header and body rows of each parsed table, in source order.
#[must_use]
pub fn source_rows(text: &str) -> Vec<SourceRow<'_>> {
    let breaks = line_breaks(text);
    parser(text)
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Start(tag @ (Tag::TableHead | Tag::TableRow)) => Some(SourceRow {
                line: line_at(&breaks, range.start),
                is_header: matches!(tag, Tag::TableHead),
                cells: row_cells(&text[range]),
            }),
            _ => None,
        })
        .collect()
}

fn row_cells(row: &str) -> Vec<&str> {
    let row = row.trim_ascii();
    let columns = cells(row);
    let header = format!("{}|\n{}|\n", "|x".repeat(columns), "|---".repeat(columns));
    let start = header.len();
    let table = format!("{header}{row}\n");
    let mut inside = false;
    let mut found = Vec::new();
    for (event, range) in parser(&table).into_offset_iter() {
        match event {
            Event::Start(Tag::TableRow) => inside = true,
            Event::End(TagEnd::TableRow) => inside = false,
            Event::Start(Tag::TableCell) if inside => {
                found.push(&row[range.start - start..range.end - start]);
            }
            _ => {}
        }
    }
    found
}

/// Counts the cells of a row: one more than its `|` without a backslash right before them,
/// without the `|` that opens the row and the one that closes it. As on GitHub, a `|` after any
/// backslash, even an escaped one, is text.
fn cells(row: &str) -> usize {
    let row = row.trim_ascii();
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
    use super::{Table, cell_lines, cell_texts, header_cell_labels, tables};

    #[test]
    fn table_readers_agree_on_lines_with_mixed_endings() {
        let text = "Intro.\r\r| Settings | Value |\r\n|---|---|\n| A | B |\r| C | D |\n";
        let table = &tables(text)[0];
        let row_lines = [table.header, table.rows[0].0, table.rows[1].0];
        assert_eq!(row_lines, [3, 5, 6]);
        assert_eq!(
            crate::source_rows(text)
                .iter()
                .map(|row| row.line)
                .collect::<Vec<_>>(),
            row_lines,
        );
        assert_eq!(
            header_cell_labels(text)
                .into_iter()
                .map(|(line, _)| line)
                .collect::<Vec<_>>(),
            [3, 3],
        );
        assert_eq!(
            cell_texts(text)
                .into_iter()
                .map(|(line, _)| line)
                .collect::<Vec<_>>(),
            [3, 3, 5, 5, 6, 6],
        );
    }

    #[test]
    fn a_padded_cell_keeps_its_rows_line_before_a_bare_cr() {
        let text = "| A | B |\n|---|---|\n| x |\r| y | z |\n";
        assert_eq!(
            cell_texts(text),
            [
                (1, "A".to_owned()),
                (1, "B".to_owned()),
                (3, "x".to_owned()),
                (3, String::new()),
                (4, "y".to_owned()),
                (4, "z".to_owned()),
            ],
        );
    }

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
                    in_block_quote: false,
                    missing_leading_pipes: vec![],
                },
                Table {
                    header: 8,
                    columns: 2,
                    rows: vec![(10, 1)],
                    in_block_quote: false,
                    missing_leading_pipes: vec![8, 9],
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
    fn a_cell_holds_the_text_a_reader_sees() {
        let text = "| A | **B** |\n|---|---|\n| [the guide](guide.md#setup \"Title\") | `a\\|b` &amp; <br><!-- note -->![alt](image.png) |\n| ~~old~~ | new |\n";

        assert_eq!(
            cell_texts(text),
            [
                (1, "A".to_owned()),
                (1, "B".to_owned()),
                (3, "the guide".to_owned()),
                (3, "a|b & ".to_owned()),
                (4, "old".to_owned()),
                (4, "new".to_owned()),
            ]
        );
    }

    #[test]
    fn source_rows_keep_escaped_pipes_and_code_delimiters() {
        let text = "# Notes\n\n| Topic | Recommendation |\n|---|---|\n| Provider \\| Azure Resource Manager | Call `/groups`. |\n";
        let source: Vec<_> = crate::source_rows(text)
            .into_iter()
            .map(|row| {
                (
                    row.line,
                    row.cells.into_iter().map(str::trim).collect::<Vec<_>>(),
                )
            })
            .collect();

        assert_eq!(
            source,
            [
                (3, vec!["Topic", "Recommendation"]),
                (
                    5,
                    vec!["Provider \\| Azure Resource Manager", "Call `/groups`."]
                ),
            ]
        );
        assert_eq!(
            cell_texts(text),
            [
                (3, "Topic".to_owned()),
                (3, "Recommendation".to_owned()),
                (5, "Provider | Azure Resource Manager".to_owned()),
                (5, "Call /groups.".to_owned()),
            ]
        );
    }

    #[test]
    fn source_rows_follow_nested_rows_and_ignore_fences() {
        let text = "Notes.\r\n\r\n> | Subject | Detail |\r\n> |---|---|\r\n\
                    > | café \\| tea | `a\\|b` |\r\n> | short |\r\n\
                    > | extra | kept | dropped |\r\n\r\n\
                    ```text\r\n| ignored | cells |\r\n|---|---|\r\n```\r\n";
        let source: Vec<_> = crate::source_rows(text)
            .into_iter()
            .map(|row| {
                (
                    row.line,
                    row.cells.into_iter().map(str::trim).collect::<Vec<_>>(),
                )
            })
            .collect();

        assert_eq!(
            source,
            [
                (3, vec!["Subject", "Detail"]),
                (5, vec!["café \\| tea", "`a\\|b`"]),
                (6, vec!["short"]),
                (7, vec!["extra", "kept", "dropped"]),
            ]
        );
    }

    #[test]
    fn source_rows_include_extra_cells_in_nested_tables() {
        let text = "Topic | Detail\n--- | ---\n\
                    Other | fine | café \\| tea\n\n\
                    > | Topic | Detail |\n> | --- | --- |\n\
                    > | Other | fine | `a\\|b` |\n";
        let rows: Vec<_> = crate::source_rows(text)
            .into_iter()
            .map(|row| {
                (
                    row.line,
                    row.is_header,
                    row.cells.into_iter().map(str::trim).collect::<Vec<_>>(),
                )
            })
            .collect();

        assert_eq!(
            rows,
            [
                (1, true, vec!["Topic", "Detail"]),
                (3, false, vec!["Other", "fine", "café \\| tea"]),
                (5, true, vec!["Topic", "Detail"]),
                (7, false, vec!["Other", "fine", "`a\\|b`"]),
            ]
        );
    }

    #[test]
    fn source_rows_preserve_extra_cells_and_source_markup() {
        let text = "| A | B |\n|---|---|\n | café \\| tea | `a\\|b` | | extra | ";
        let rows = crate::source_rows(text);
        let cells: Vec<_> = rows[1].cells.iter().map(|cell| cell.trim()).collect();

        assert_eq!(cells, ["café \\| tea", "`a\\|b`", "", "extra"]);
    }

    #[test]
    fn source_rows_keep_empty_and_single_cell_rows() {
        let text = "| A | B |\n|---|---|\n| | value ||\n| only one |\n| x \\\\| y | value";
        let found: Vec<Vec<_>> = crate::source_rows(text)
            .into_iter()
            .skip(1)
            .map(|row| row.cells.into_iter().map(str::trim).collect())
            .collect();

        assert_eq!(
            found,
            [
                vec!["", "value", ""],
                vec!["only one"],
                vec!["x \\\\| y", "value"],
            ]
        );
    }

    #[test]
    fn a_break_tag_in_any_form_splits_a_cell_into_lines() {
        let text = "| A<br>B |\n|---|\n| one<br/>two<BR />three |\n| [a](a.md)<br>`b` |\n| x<br> |\n| <b>bold</b> |\n";

        assert_eq!(
            cell_lines(text),
            [
                (1, vec!["A".to_owned(), "B".to_owned()]),
                (
                    3,
                    vec!["one".to_owned(), "two".to_owned(), "three".to_owned()]
                ),
                (4, vec!["a".to_owned(), "b".to_owned()]),
                (5, vec!["x".to_owned(), String::new()]),
                (6, vec!["bold".to_owned()]),
            ]
        );
        assert_eq!(cell_texts(text)[1], (3, "onetwothree".to_owned()));
    }

    #[test]
    fn a_table_in_a_code_block_has_no_cells() {
        assert_eq!(cell_texts("```text\n| A |\n|---|\n| a |\n```\n"), []);
    }

    #[test]
    fn a_header_and_delimiter_row_with_other_cell_counts_make_no_table() {
        assert_eq!(tables("| A | B |\n|---|\n| a | b |\n"), []);
    }
}
