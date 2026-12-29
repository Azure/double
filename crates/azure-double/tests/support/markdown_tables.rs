//! Checks the tables in generated Markdown the way GitHub reads them.

/// Each table row in `page` with another number of cells than its table's header row, as
/// `<columns> columns, <cells> cells: <row>`. The tables and their cells come from
/// `azure_double_markdown::tables`, which splits a row as GitHub does.
pub fn uneven_rows(page: &str) -> Vec<String> {
    let lines: Vec<&str> = page.lines().collect();
    let mut uneven = Vec::new();
    for table in azure_double_markdown::tables(page) {
        for (number, cells) in table.rows {
            if cells != table.columns {
                uneven.push(format!(
                    "{} columns, {cells} cells: {}",
                    table.columns,
                    lines[number - 1]
                ));
            }
        }
    }
    uneven
}
