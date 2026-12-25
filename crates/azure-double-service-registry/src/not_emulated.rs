//! The services page's table of services that Azure Double doesn't emulate.
//!
//! The table sits between [`START`] and [`END`]. Its last column holds service names separated by
//! commas, each of which can be a link.

use azure_double_markdown::between;

/// The comment before the table on the services page.
pub const START: &str = "<!-- not-emulated:start -->";
/// The comment after the table on the services page.
pub const END: &str = "<!-- not-emulated:end -->";

/// The names in the table on `page`, in order, or `None` when the page doesn't have both markers.
#[must_use]
pub fn listed(page: &str) -> Option<Vec<&str>> {
    let [_, table, _] = between(page, START, END)?;
    Some(
        table
            .lines()
            .filter_map(cells)
            .flat_map(|(_, names)| names.split(','))
            .map(name)
            .collect(),
    )
}

/// `page` without `service` in the table. A row that lists only `service` goes with it. A page
/// without the table, or whose table doesn't list `service`, comes back unchanged.
#[must_use]
pub fn without(page: &str, service: &str) -> String {
    let Some([before, table, after]) = between(page, START, END) else {
        return page.to_owned();
    };
    let rows: String = table
        .split_inclusive('\n')
        .map(|line| without_in_row(line, service))
        .collect();
    format!("{before}{rows}{after}")
}

/// Whether `one` and `other` name the same service: in any case, and with or without a leading
/// `Azure` or `Microsoft`, which Microsoft's own pages use for some names and leave out of others.
#[must_use]
pub fn same(one: &str, other: &str) -> bool {
    bare(one) == bare(other)
}

/// The row up to its last cell, and that cell.
fn cells(line: &str) -> Option<(&str, &str)> {
    line.trim().strip_suffix('|')?.rsplit_once('|')
}

/// The table line `line` without `service`, or nothing when it lists no other service.
fn without_in_row(line: &str, service: &str) -> String {
    let Some((row, names)) = cells(line) else {
        return line.to_owned();
    };
    let kept: Vec<&str> = names
        .split(',')
        .map(str::trim)
        .filter(|item| !same(name(item), service))
        .collect();
    if kept.len() == names.split(',').count() {
        line.to_owned()
    } else if kept.is_empty() {
        String::new()
    } else {
        format!("{row}| {} |\n", kept.join(", "))
    }
}

/// The text of `item`, which is a Markdown link or plain text.
fn name(item: &str) -> &str {
    let item = item.trim();
    item.strip_prefix('[')
        .and_then(|link| link.split_once("]("))
        .map_or(item, |(text, _)| text)
}

fn bare(name: &str) -> String {
    let name = name.to_lowercase();
    name.strip_prefix("azure ")
        .or_else(|| name.strip_prefix("microsoft "))
        .unwrap_or(&name)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "# Services\n\n<!-- not-emulated:start -->\n| Area | Services |\n|---|---|\n| Data | [Azure SQL](https://a.example/sql), Azure Files, [Redis](https://a.example/redis) |\n| Things | [Azure IoT Hub](https://a.example/iot) |\n<!-- not-emulated:end -->\n\nAzure Files, too.\n";

    #[test]
    fn the_table_lists_linked_and_plain_names() {
        let names = listed(PAGE).expect("a table");
        assert_eq!(
            names,
            [
                "Services",
                "---",
                "Azure SQL",
                "Azure Files",
                "Redis",
                "Azure IoT Hub"
            ]
        );
        assert_eq!(listed("# Services\n"), None);
        assert_eq!(listed("<!-- not-emulated:start -->\n"), None);
    }

    #[test]
    fn a_service_leaves_the_table_and_nothing_else_changes() {
        for (service, removed) in [
            ("SQL", "[Azure SQL](https://a.example/sql), "),
            ("azure files", "Azure Files, "),
            ("Azure Redis", ", [Redis](https://a.example/redis)"),
            (
                "Azure IoT Hub",
                "| Things | [Azure IoT Hub](https://a.example/iot) |\n",
            ),
        ] {
            assert_eq!(
                without(PAGE, service),
                PAGE.replacen(removed, "", 1),
                "{service}"
            );
        }
        assert_eq!(without(PAGE, "Azure Batch"), PAGE);
        assert_eq!(without("Azure Files\n", "Azure Files"), "Azure Files\n");
    }
}
