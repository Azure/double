//! Checks the tables in generated Markdown the way GitHub reads them.

/// Each table row in `page` with another number of cells than its table's header row, as
/// `<columns> columns, <cells> cells: <row>`. Like GitHub, it splits a row on every `|` without a
/// backslash before it, even inside a code span.
pub fn uneven_rows(page: &str) -> Vec<String> {
    let mut columns = None;
    let mut uneven = Vec::new();
    for line in page.lines() {
        if !line.starts_with('|') {
            columns = None;
            continue;
        }
        let pipes = line
            .match_indices('|')
            .filter(|(at, _)| !line[..*at].ends_with('\\'))
            .count();
        let cells = pipes.saturating_sub(1);
        match columns {
            None => columns = Some(cells),
            Some(header) if cells != header => {
                uneven.push(format!("{header} columns, {cells} cells: {line}"));
            }
            Some(_) => {}
        }
    }
    uneven
}
