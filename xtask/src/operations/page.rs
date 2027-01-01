//! Reads a YAML file's status labels, notes and table rows, and writes each table into its page between
//! the table's markers, leaving the rest of the page as written.

use azure_double_markdown::lines;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::schema::{self, KINDS, Route};
use super::yaml::{Node, Value};
use super::{Listed, Problem};

/// The keys that hold a legend, which are also the names of the tables that list them, with the
/// heading of the column that shows each legend's labels.
const STATUSES: (&str, &str) = ("statuses", "Status");
const NOTES: (&str, &str) = ("notes", "Note");

/// The tables that a YAML file holds.
#[derive(Debug)]
pub(super) struct Tables {
    /// The status labels, and the notes that narrow a status.
    legends: [Legend; 2],
    named: Vec<Table>,
}

/// The labels that a column of the page's tables can show, and what each means.
#[derive(Debug)]
struct Legend {
    /// The key that holds the legend, which its table's markers carry.
    name: &'static str,
    /// The heading of the column.
    heading: &'static str,
    /// The line of the legend's key.
    line: usize,
    /// Each label with its meaning, in the file's order.
    labels: Vec<(String, String)>,
}

#[derive(Debug)]
struct Table {
    /// The name that the table's markers carry.
    name: String,
    /// The line of the name.
    line: usize,
    /// The heading of the first column, which names what each row describes.
    item: String,
    /// The path that each row's path continues, which the page names before the table.
    prefix: Option<String>,
    rows: Vec<Row>,
    contract: Option<Contract>,
}

#[derive(Debug)]
struct Row {
    /// The line of the row's first key, which the row's link points at.
    line: usize,
    item: String,
    /// The methods and paths of an operation.
    routes: Vec<Route>,
    summary: String,
    status: Option<String>,
    note: Option<String>,
    /// The row's scalar fields, for the contract table's columns.
    fields: Vec<(String, String)>,
}

/// A table that another program reads in its own layout, such as the portal's service catalog.
#[derive(Debug)]
struct Contract {
    /// The line that the collapsed table shows when it's closed.
    summary: String,
    /// The name of the `<!-- <marker>:start -->` and `<!-- <marker>:end -->` comments around it.
    marker: Option<String>,
    /// Each column's heading and the row field it shows.
    columns: Vec<(String, String)>,
}

/// Why a page's tables can't be written, at a line of the page or of its YAML file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unfilled {
    Page(Problem),
    Source(Problem),
}

/// The keys a YAML file and a table may have. `KINDS` adds the file's keys for entries.
const SECTION_KEYS: &[&str] = &["heading", "prefix", "items", "contract"];
const CONTRACT_KEYS: &[&str] = &["summary", "marker", "columns"];
/// The column field that shows an entry's item, as the page's table does.
const ITEM: &str = "item";
/// The field that holds the item in full, where the item is shortened for the page.
const IN_FULL: &str = "in_full";

impl Tables {
    /// Reads the tables from the YAML file's document.
    pub(super) fn read(document: &Node) -> Result<Self, Problem> {
        let keys: Vec<&str> = [STATUSES.0, NOTES.0].iter().chain(KINDS).copied().collect();
        let entries = map(document, &keys)?;
        let legends = [
            Legend::read(STATUSES, &entries)?,
            Legend::read(NOTES, &entries)?,
        ];
        let mut tables: Vec<Table> = Vec::new();
        for &kind in KINDS {
            let Some(sections) = optional(&entries, kind) else {
                continue;
            };
            let Value::Map(named) = &sections.value else {
                return Err(at(
                    sections,
                    &format!("`{kind}` maps each table's name to its entries"),
                ));
            };
            for (key, node) in named {
                let name = line_text(key)?;
                if legends.iter().any(|legend| legend.name == name) {
                    return Err(at(key, &format!("`{name}` names a table of labels")));
                }
                if tables.iter().any(|seen| seen.name == name) {
                    return Err(at(key, &format!("the table `{name}` is defined twice")));
                }
                tables.push(table(kind, name, key.line, node, &legends)?);
            }
        }
        Ok(Self {
            legends,
            named: tables,
        })
    }

    /// Each method and path that the operations tables list, in the tables' order.
    pub(super) fn listed(self) -> Vec<Listed> {
        let rows = self.named.into_iter().flat_map(|table| table.rows);
        rows.flat_map(|row| {
            row.routes.into_iter().map(move |route| Listed {
                line: row.line,
                method: route.method,
                path: route.path,
                status: row.status.clone(),
            })
        })
        .collect()
    }

    /// `page` with each table written between its markers. `source` is the YAML file's name,
    /// which each row links to, and `target` is the page's path.
    pub(super) fn fill(&self, page: &str, source: &str, target: &str) -> Result<String, Unfilled> {
        let name = target.rsplit('/').next().unwrap_or(target);
        let mut out = String::new();
        let mut written = BTreeSet::new();
        let markers = markers(page);
        // The table whose markers the line is between, and the line of its start marker.
        let mut open: Option<(&str, usize)> = None;
        for (index, line) in page.split_inclusive('\n').enumerate() {
            let number = index + 1;
            let problem = |message: String| {
                Unfilled::Page(Problem {
                    line: number,
                    message,
                })
            };
            match (markers.get(&number).copied(), open) {
                (Some((table, "start")), None) => {
                    let text = self
                        .table_text(table, source)
                        .ok_or_else(|| problem(format!("{source} has no table named `{table}`")))?;
                    if !written.insert(table) {
                        return Err(problem(format!("the table `{table}` is marked twice")));
                    }
                    out.push_str(line.trim_end());
                    out.push('\n');
                    // A link in the YAML file to a heading of the page names the page, so that it
                    // resolves from the YAML file too; on the page it becomes a fragment.
                    out.push_str(&text.replace(&format!("]({name}#"), "](#"));
                    open = Some((table, number));
                }
                (Some((table, "end")), Some((opened, _))) if table == opened => {
                    out.push_str(line);
                    open = None;
                }
                (Some((table, edge)), _) => {
                    return Err(problem(format!(
                        "the `{edge}` marker of the table `{table}` is out of place"
                    )));
                }
                (None, Some(_)) => {}
                (None, None) => out.push_str(line),
            }
        }
        if let Some((table, line)) = open {
            return Err(Unfilled::Page(Problem {
                line,
                message: format!("the table `{table}` has no `end` marker"),
            }));
        }
        let unmarked = self
            .legends
            .iter()
            .filter(|legend| !legend.labels.is_empty())
            .map(|legend| (legend.name, legend.line))
            .chain(
                self.named
                    .iter()
                    .map(|table| (table.name.as_str(), table.line)),
            )
            .find(|(table, _)| !written.contains(table));
        match unmarked {
            Some((table, line)) => Err(Unfilled::Source(Problem {
                line,
                message: format!("{target} has no markers for the table `{table}`"),
            })),
            None => Ok(out),
        }
    }

    /// The Markdown of the table named `name`, or `None` when the file has no such table.
    fn table_text(&self, name: &str, source: &str) -> Option<String> {
        let mut out = String::new();
        if let Some(legend) = self.legends.iter().find(|legend| legend.name == name) {
            if legend.labels.is_empty() {
                return None;
            }
            let _ = writeln!(out, "| {} | Meaning |\n| --- | --- |", legend.heading);
            for (label, meaning) in &legend.labels {
                let _ = writeln!(out, "| {} | {} |", cell(label), cell(meaning));
            }
        } else {
            let table = self.named.iter().find(|table| table.name == name)?;
            render_table(&mut out, table, source);
        }
        Some(out)
    }
}

impl Legend {
    /// Reads the legend that the file's `name` key holds, which is empty without the key.
    fn read(
        (name, heading): (&'static str, &'static str),
        entries: &[(&str, &Node)],
    ) -> Result<Self, Problem> {
        let mut legend = Self {
            name,
            heading,
            line: 1,
            labels: Vec::new(),
        };
        let Some(node) = optional(entries, name) else {
            return Ok(legend);
        };
        legend.line = node.line;
        for entry in list(node)? {
            let fields = map(entry, &["label", "meaning"])?;
            let label = required(&fields, "label", entry)?;
            let text = line_text(label)?;
            if legend.has(&text) {
                return Err(at(
                    label,
                    &format!("the {} `{text}` is defined twice", legend.field()),
                ));
            }
            let meaning = line_text(required(&fields, "meaning", entry)?)?;
            legend.labels.push((text, meaning));
        }
        Ok(legend)
    }

    /// The field of a row that holds one of the labels.
    fn field(&self) -> String {
        self.heading.to_lowercase()
    }

    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|(seen, _)| seen == label)
    }
}

/// The number of the first line of `page` that is a table marker, outside fenced code.
pub(super) fn first_marker(page: &str) -> Option<usize> {
    markers(page).keys().next().copied()
}

/// Each table marker of `page` by its line number: the table's name and `start` or `end`. A
/// marker starts its line, and one in a fenced code block is an example, not a marker.
fn markers(page: &str) -> BTreeMap<usize, (&str, &str)> {
    let unfenced: BTreeSet<usize> = lines(page).into_iter().map(|(number, _)| number).collect();
    page.split_inclusive('\n')
        .enumerate()
        .map(|(index, line)| (index + 1, line))
        .filter(|(number, _)| unfenced.contains(number))
        .filter_map(|(number, line)| Some((number, marker(line)?)))
        .collect()
}

/// The table's name and `start` or `end`, when `line` is a table marker.
fn marker(line: &str) -> Option<(&str, &str)> {
    line.trim_end()
        .strip_prefix("<!-- table:")?
        .strip_suffix(" -->")?
        .rsplit_once(':')
        .filter(|(_, edge)| matches!(*edge, "start" | "end"))
}

fn render_table(out: &mut String, table: &Table, source: &str) {
    if let Some(prefix) = &table.prefix {
        let _ = writeln!(out, "Paths are relative to `{prefix}`.\n");
    }
    // A column that no row fills is left out.
    let statuses = table.rows.iter().any(|row| row.status.is_some());
    let notes = table.rows.iter().any(|row| row.note.is_some());
    let labels = |status: &str, note: &str| {
        let mut cells = String::new();
        for (shown, text) in [(statuses, status), (notes, note)] {
            if shown {
                let _ = write!(cells, " {} |", cell(text));
            }
        }
        cells
    };
    let _ = writeln!(
        out,
        "| {} | Summary |{} Details |\n| --- | --- |{} --- |",
        cell(&table.item),
        labels(STATUSES.1, NOTES.1),
        labels("---", "---")
    );
    for row in &table.rows {
        let _ = writeln!(
            out,
            "| {} | {} |{} [Details]({source}#L{}) |",
            cell(&row.item),
            cell(&row.summary),
            labels(
                row.status.as_deref().unwrap_or_default(),
                row.note.as_deref().unwrap_or_default()
            ),
            row.line
        );
    }
    if let Some(contract) = &table.contract {
        let _ = write!(
            out,
            "\n<details>\n<summary>{}</summary>\n\n",
            contract.summary
        );
        if let Some(marker) = &contract.marker {
            let _ = writeln!(out, "<!-- {marker}:start -->");
        }
        let headings: Vec<String> = contract
            .columns
            .iter()
            .map(|(heading, _)| cell(heading))
            .collect();
        let _ = writeln!(
            out,
            "| {} |\n|{}",
            headings.join(" | "),
            "---|".repeat(headings.len())
        );
        for row in &table.rows {
            let cells: Vec<String> = contract
                .columns
                .iter()
                .map(|(_, field)| cell(row.contract_value(field)))
                .collect();
            let _ = writeln!(out, "| {} |", cells.join(" | "));
        }
        if let Some(marker) = &contract.marker {
            let _ = writeln!(out, "<!-- {marker}:end -->");
        }
        out.push_str("\n</details>\n");
    }
}

impl Row {
    /// The row's `field` for a contract column. The `item` column shows the entry's `in_full`
    /// text when it has one, and otherwise the item that the page's table shows.
    fn contract_value(&self, field: &str) -> &str {
        let value = |name: &str| {
            self.fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        if field == ITEM {
            return value(IN_FULL).unwrap_or(&self.item);
        }
        value(field).unwrap_or_default()
    }
}

/// The text of a table cell, with each `|` escaped so that it doesn't end the cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

fn table(
    kind: &str,
    name: String,
    line: usize,
    node: &Node,
    legends: &[Legend],
) -> Result<Table, Problem> {
    let entries = map(node, SECTION_KEYS)?;
    let rows = list(required(&entries, "items", node)?)?;
    if rows.is_empty() {
        return Err(at(node, "a table needs at least one row"));
    }
    let rows = rows
        .iter()
        .map(|row| table_row(kind, row, legends))
        .collect::<Result<Vec<_>, Problem>>()?;
    let contract = optional(&entries, "contract")
        .map(|contract| {
            let fields = map(contract, CONTRACT_KEYS)?;
            let named = required(&fields, "columns", contract)?;
            let columns = list(named)?
                .iter()
                .map(|column| match &column.value {
                    Value::Map(entries) => match entries.as_slice() {
                        [(heading, field)] => {
                            let field = line_text(field)?;
                            if field != ITEM
                                && !rows
                                .iter()
                                .any(|row| row.fields.iter().any(|(key, _)| *key == field))
                            {
                                return Err(at(
                                    column,
                                    &format!(
                                        "the contract column `{field}` names no field of the table's rows"
                                    ),
                                ));
                            }
                            Ok((line_text(heading)?, field))
                        }
                        _ => Err(at(column, "a column maps its heading to one row field")),
                    },
                    _ => Err(at(column, "a column maps its heading to one row field")),
                })
                .collect::<Result<Vec<_>, Problem>>()?;
            if columns.is_empty() {
                return Err(at(named, "a contract needs at least one column"));
            }
            Ok::<_, Problem>(Contract {
                summary: line_text(required(&fields, "summary", contract)?)?,
                marker: optional(&fields, "marker").map(line_text).transpose()?,
                columns,
            })
        })
        .transpose()?;
    if let Some(contract) = &contract {
        for (row, row_node) in rows.iter().zip(list(required(&entries, "items", node)?)?) {
            for (_, field) in &contract.columns {
                let value = row.contract_value(field);
                if value.is_empty() || value.contains('\n') {
                    return Err(at(
                        row_node,
                        &format!(
                            "the row's `{field}` must be one line of text for the contract table"
                        ),
                    ));
                }
            }
        }
    }
    Ok(Table {
        name,
        line,
        item: line_text(required(&entries, "heading", node)?)?,
        prefix: optional(&entries, "prefix").map(line_text).transpose()?,
        rows,
        contract,
    })
}

fn table_row(kind: &str, node: &Node, legends: &[Legend]) -> Result<Row, Problem> {
    let Value::Map(entries) = &node.value else {
        return Err(at(node, "a row maps its fields to their values"));
    };
    let mut seen = BTreeSet::new();
    let mut fields = Vec::new();
    for (key, value) in entries {
        let key_text = line_text(key)?;
        if !seen.insert(key_text.clone()) {
            return Err(at(key, &format!("the row has `{key_text}` twice")));
        }
        match &value.value {
            Value::Scalar(text) => fields.push((key_text, text.clone())),
            Value::List(_) if matches!(key_text.as_str(), "summary" | "status" | "note") => {
                return Err(at(
                    value,
                    &format!("the row's `{key_text}` is text, not a list"),
                ));
            }
            // The entry's schema checks the other fields.
            Value::List(_) | Value::Map(_) => {}
        }
    }
    let Some((first, _)) = entries.first() else {
        return Err(at(node, "an entry needs at least one field"));
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let summary = field("summary").ok_or_else(|| at(node, "the row has no `summary`"))?;
    if summary.contains('\n') || summary.trim().is_empty() {
        return Err(at(node, "the row's `summary` must be one line of text"));
    }
    for legend in legends {
        let name = legend.field();
        if let Some(label) = field(&name)
            && !legend.has(&label)
        {
            return Err(at(
                node,
                &format!(
                    "the {name} `{label}` isn't one of the page's `{}`",
                    legend.name
                ),
            ));
        }
    }
    let (item, routes) = schema::item(kind, node).map_err(|error| at(node, &error))?;
    Ok(Row {
        line: first.line,
        item,
        routes,
        summary,
        status: field("status"),
        note: field("note"),
        fields,
    })
}

fn map<'n>(node: &'n Node, keys: &[&str]) -> Result<Vec<(&'n str, &'n Node)>, Problem> {
    let Value::Map(entries) = &node.value else {
        return Err(at(
            node,
            &format!("expected a map with the keys {}", keys.join(", ")),
        ));
    };
    let mut found: Vec<(&str, &Node)> = Vec::new();
    for (key, value) in entries {
        let name = key.text().unwrap_or_default();
        if !keys.contains(&name) {
            return Err(at(
                key,
                &format!("`{name}` isn't one of the keys {}", keys.join(", ")),
            ));
        }
        if found.iter().any(|(seen, _)| *seen == name) {
            return Err(at(key, &format!("`{name}` appears twice")));
        }
        found.push((name, value));
    }
    Ok(found)
}

fn list(node: &Node) -> Result<&[Node], Problem> {
    match &node.value {
        Value::List(items) => Ok(items),
        _ => Err(at(node, "expected a list")),
    }
}

fn optional<'n>(entries: &[(&str, &'n Node)], key: &str) -> Option<&'n Node> {
    entries
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, node)| *node)
}

fn required<'n>(
    entries: &[(&str, &'n Node)],
    key: &str,
    parent: &Node,
) -> Result<&'n Node, Problem> {
    optional(entries, key).ok_or_else(|| at(parent, &format!("`{key}` is missing")))
}

/// The text of a scalar that a heading or a table cell shows on one line.
fn line_text(node: &Node) -> Result<String, Problem> {
    match node.text() {
        Some(text) if is_blank(text) => Err(at(node, "expected a value")),
        Some(text) if !text.contains('\n') => Ok(text.to_owned()),
        Some(_) => Err(at(node, "expected one line of text")),
        None => Err(at(node, "expected text")),
    }
}

/// Whether `text` is empty or one of YAML's ways to write no value.
pub(super) fn is_blank(text: &str) -> bool {
    matches!(text.trim(), "" | "~" | "null" | "Null" | "NULL")
}

fn at(node: &Node, message: &str) -> Problem {
    Problem {
        line: node.line,
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::yaml::load;
    use super::*;

    const SOURCE: &str = "\
statuses:
  - label: tested
    meaning: A released client | tests it.
operations:
  reads:
    heading: Method and path
    items:
      - method: GET
        path: /widgets
        summary: Lists the widgets, as [Paging](widgets.md#paging) says.
        status: tested
        behavior: Returns every widget.
      - method: GET
        path: /widgets/{id}
        summary: Reads one widget.
        behavior: Returns it.
";

    const PAGE: &str = "\
# Widgets

<!-- table:statuses:start -->
<!-- table:statuses:end -->

Prose stays, with [a link](widgets.md#paging).

<!-- table:reads:start -->
| an old row |
<!-- table:reads:end -->

After.
";

    fn tables(source: &str) -> Result<Tables, String> {
        load(source)
            .and_then(|document| Tables::read(&document))
            .map_err(|problem| problem.to_string())
    }

    fn filled(source: &str, page: &str) -> Result<String, Unfilled> {
        tables(source).expect("the file is read").fill(
            page,
            "widgets.yaml",
            "docs/services/widgets/widgets.md",
        )
    }

    #[test]
    fn each_table_is_written_between_its_markers_and_the_rest_stays() {
        assert_eq!(
            filled(SOURCE, PAGE).unwrap(),
            "\
# Widgets

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| tested | A released client \\| tests it. |
<!-- table:statuses:end -->

Prose stays, with [a link](widgets.md#paging).

<!-- table:reads:start -->
| Method and path | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /widgets` | Lists the widgets, as [Paging](#paging) says. | tested | [Details](widgets.yaml#L8) |
| `GET /widgets/{id}` | Reads one widget. |  | [Details](widgets.yaml#L13) |
<!-- table:reads:end -->

After.
"
        );
    }

    #[test]
    fn a_note_has_its_own_column_and_legend() {
        let source = SOURCE
            .replace(
                "operations:\n",
                "notes:\n  - label: local\n    meaning: The test runs | on one machine.\noperations:\n",
            )
            .replace(
                "        status: tested\n",
                "        status: tested\n        note: local\n",
            );
        let notes = "<!-- table:notes:start -->\n<!-- table:notes:end -->\n";
        let page = filled(&source, &format!("{PAGE}{notes}")).unwrap();
        for expected in [
            "| Status | Meaning |\n| --- | --- |\n| tested | A released client \\| tests it. |\n",
            "| Note | Meaning |\n| --- | --- |\n| local | The test runs \\| on one machine. |\n",
            "| Method and path | Summary | Status | Note | Details |\n| --- | --- | --- | --- | --- |\n",
            " says. | tested | local | [Details](widgets.yaml#L11) |\n",
            "| Reads one widget. |  |  | [Details](widgets.yaml#L17) |\n",
        ] {
            assert!(page.contains(expected), "{expected}\n{page}");
        }
        assert_eq!(
            filled(&source, PAGE),
            Err(Unfilled::Source(Problem {
                line: 5,
                message: "docs/services/widgets/widgets.md has no markers for the table `notes`"
                    .to_owned(),
            }))
        );
    }

    #[test]
    fn a_table_with_a_prefix_names_it_before_the_rows() {
        let source = "operations:\n  reads:\n    heading: Route\n    prefix: /api\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: Returns them.\n";
        assert_eq!(
            filled(
                source,
                "<!-- table:reads:start -->\n<!-- table:reads:end -->\n"
            )
            .unwrap(),
            "<!-- table:reads:start -->\nPaths are relative to `/api`.\n\n| Route | Summary | Details |\n| --- | --- | --- |\n| `GET /widgets` | Lists the widgets. | [Details](widgets.yaml#L6) |\n<!-- table:reads:end -->\n"
        );
    }

    #[test]
    fn a_page_whose_markers_do_not_match_the_tables_names_the_line() {
        let legend = "<!-- table:statuses:start -->\n<!-- table:statuses:end -->\n";
        let reads = "<!-- table:reads:start -->\n<!-- table:reads:end -->\n";
        let on_page = |line, message: &str| {
            Unfilled::Page(Problem {
                line,
                message: message.to_owned(),
            })
        };
        let in_source = |line, message: &str| {
            Unfilled::Source(Problem {
                line,
                message: message.to_owned(),
            })
        };
        for (page, expected) in [
            (
                "<!-- table:writes:start -->\n".to_owned(),
                on_page(1, "widgets.yaml has no table named `writes`"),
            ),
            (
                format!("{reads}{reads}"),
                on_page(3, "the table `reads` is marked twice"),
            ),
            (
                "<!-- table:reads:end -->\n".to_owned(),
                on_page(1, "the `end` marker of the table `reads` is out of place"),
            ),
            (
                "<!-- table:reads:start -->\n<!-- table:statuses:start -->\n".to_owned(),
                on_page(
                    2,
                    "the `start` marker of the table `statuses` is out of place",
                ),
            ),
            (
                "Text.\n<!-- table:reads:start -->\n| row |\n".to_owned(),
                on_page(2, "the table `reads` has no `end` marker"),
            ),
            (
                reads.to_owned(),
                in_source(
                    2,
                    "docs/services/widgets/widgets.md has no markers for the table `statuses`",
                ),
            ),
            (
                legend.to_owned(),
                in_source(
                    5,
                    "docs/services/widgets/widgets.md has no markers for the table `reads`",
                ),
            ),
        ] {
            assert_eq!(filled(SOURCE, &page), Err(expected), "{page}");
        }
    }

    #[test]
    fn a_file_the_tables_cannot_come_from_names_the_line_and_the_problem() {
        let row = "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /\n";
        for (source, message) in [
            (
                "title: T\n",
                "line 1: `title` isn't one of the keys statuses, notes, operations, cases, behaviors, scenarios, clients, settings, dependencies, contributions",
            ),
            (
                "operations: []\n",
                "line 1: `operations` maps each table's name to its entries",
            ),
            (
                "operations:\n  statuses:\n    heading: A\n",
                "line 2: `statuses` names a table of labels",
            ),
            (
                "operations:\n  notes:\n    heading: A\n",
                "line 2: `notes` names a table of labels",
            ),
            (
                "notes:\n  - label: local\n    meaning: A.\n  - label: local\n    meaning: B.\n",
                "line 4: the note `local` is defined twice",
            ),
            (
                &format!("{row}        summary: Root.\n        note: local\n"),
                "line 5: the note `local` isn't one of the page's `notes`",
            ),
            (
                "statuses:\n  - label: tested\n    meaning: A.\n  - label: tested\n    meaning: B.\n",
                "line 4: the status `tested` is defined twice",
            ),
            (
                &format!("{row}        status: tested\n"),
                "line 5: the row has no `summary`",
            ),
            (
                &format!("{row}        summary: Root.\n        status: tested\n"),
                "line 5: the status `tested` isn't one of the page's `statuses`",
            ),
            (
                &format!("{row}        summary: |\n          Two\n          lines\n"),
                "line 5: the row's `summary` must be one line of text",
            ),
            (
                &format!("{row}        summary: Root.\n        summary: Again.\n"),
                "line 8: the row has `summary` twice",
            ),
            (
                "behaviors:\n  reads:\n    heading: Behavior\n    items:\n      - summary: Lists.\n",
                "line 5: missing field `behavior`",
            ),
            (
                "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        summary: Lists.\n",
                "line 5: an operation needs a `method` and `path`, or only a `name`",
            ),
            (
                "operations:\n  reads:\n    heading: Route\n    items: []\n",
                "line 3: a table needs at least one row",
            ),
        ] {
            assert_eq!(tables(source).unwrap_err(), message, "{source}");
        }
        let unknown =
            format!("{row}        summary: Root.\n        behavior: B.\n        route: /\n");
        let error = tables(&unknown).unwrap_err();
        assert!(
            error.starts_with("line 5: unknown field `route`, expected one of `method`"),
            "{error}"
        );
    }

    #[test]
    fn a_list_where_the_page_shows_text_is_refused() {
        for (old, new, field) in [
            ("status: tested", "status: [tested]", "status"),
            ("status: tested", "note: [local]", "note"),
            (
                "summary: Reads one widget.",
                "summary: [Reads one widget.]",
                "summary",
            ),
        ] {
            let Err(error) = tables(&SOURCE.replace(old, new)) else {
                panic!("a list `{field}` is read");
            };
            assert!(
                error.ends_with(&format!("the row's `{field}` is text, not a list")),
                "{error}"
            );
        }
    }

    #[test]
    fn a_field_without_a_value_is_refused() {
        for (old, new, message) in [
            ("path: /widgets\n", "path:\n", "line 8: `path` has no value"),
            (
                "behavior: Returns it.",
                "behavior: ~",
                "line 13: `behavior` has no value",
            ),
            (
                "behavior: Returns it.",
                "behavior: []",
                "line 13: `behavior` has no value",
            ),
            (
                "heading: Method and path",
                "heading: ~",
                "line 6: expected a value",
            ),
        ] {
            assert_eq!(tables(&SOURCE.replace(old, new)).unwrap_err(), message);
        }
    }

    #[test]
    fn an_indented_marker_is_an_example_for_both_checks() {
        let example = "    <!-- table:reads:start -->\n    <!-- table:reads:end -->\n";
        assert_eq!(first_marker(&format!("# Page\n\n{example}")), None);
        let out = filled(SOURCE, &format!("{PAGE}\n{example}")).expect("the page is filled");
        assert!(out.ends_with(example), "{out}");
    }

    #[test]
    fn a_method_or_path_of_two_lines_is_refused() {
        for (old, new) in [
            (
                "method: GET\n        path: /widgets\n",
                "method: \"GET\\nPOST\"\n        path: /widgets\n",
            ),
            ("path: /widgets\n", "path: \"/widgets\\n| x\"\n"),
        ] {
            let error = tables(&SOURCE.replacen(old, new, 1)).unwrap_err();
            assert_eq!(
                error, "line 8: what the first column shows must be one line of text",
                "{new}"
            );
        }
    }

    #[test]
    fn an_operation_with_several_methods_or_paths_lists_each() {
        let source = "operations:\n  reads:\n    heading: Route\n    items:\n      - anchor: a\n        method: [GET, POST]\n        path: /w\n        also:\n          - method: POST\n            path: /t\n        summary: Signs in.\n        behavior: B.\n";
        let out = filled(
            source,
            "<!-- table:reads:start -->\n<!-- table:reads:end -->\n",
        )
        .expect("the page is filled");
        assert!(
            out.contains("| <a id=\"a\"></a>`GET` and `POST /w`, `POST /t` |"),
            "{out}"
        );
    }

    #[test]
    fn a_further_route_with_a_key_twice_is_refused() {
        let source = "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /w\n        also:\n          - method: PUT\n            method: GET\n            path: /t\n        summary: Signs in.\n        behavior: B.\n";
        assert_eq!(
            tables(source).unwrap_err(),
            "line 5: `method` appears twice"
        );
    }

    #[test]
    fn an_operation_shows_its_name_alone_or_after_its_path() {
        let source = "operations:\n  reads:\n    heading: Operation\n    items:\n      - name: ListWidgets\n        summary: Lists.\n      - method: GET\n        path: /w\n        name: GetWidget\n        summary: Reads.\n";
        let out = filled(
            source,
            "<!-- table:reads:start -->\n<!-- table:reads:end -->\n",
        )
        .expect("the page is filled");
        assert!(out.contains("| ListWidgets | Lists. |"), "{out}");
        assert!(out.contains("| `GET /w` (`GetWidget`) | Reads. |"), "{out}");
    }

    #[test]
    fn each_kind_refuses_an_entry_its_schema_does_not_allow() {
        let entry = |kind: &str, fields: &str| {
            format!("{kind}:\n  reads:\n    heading: H\n    items:\n      - summary: S.\n{fields}")
        };
        for kind in [
            "cases",
            "behaviors",
            "scenarios",
            "clients",
            "settings",
            "dependencies",
            "contributions",
        ] {
            let error = tables(&entry(kind, "")).unwrap_err();
            assert!(
                error.starts_with("line 5: missing field"),
                "{kind}: {error}"
            );
            let error = tables(&entry(kind, "        colour: red\n")).unwrap_err();
            assert!(error.contains("unknown field `colour`"), "{kind}: {error}");
        }
        for (fields, message) in [
            (
                "        method: []\n        path: /w\n",
                "line 5: `method` has no value",
            ),
            (
                "        name: N\n        anchor: a\n",
                "line 5: an operation needs a `method` and `path`, or only a `name`",
            ),
        ] {
            assert_eq!(tables(&entry("operations", fields)).unwrap_err(), message);
        }
    }

    #[test]
    fn a_contract_without_a_column_is_refused() {
        let source = "operations:\n  reads:\n    heading: Route\n    contract:\n      summary: All\n      columns: []\n    items:\n      - method: GET\n        path: /w\n        summary: Lists.\n        behavior: B.\n";
        assert_eq!(
            tables(source).unwrap_err(),
            "line 6: a contract needs at least one column"
        );
    }

    #[test]
    fn a_new_field_is_accepted_and_each_required_one_is_needed() {
        let filled_rows = |kind: &str, fields: &[&str]| {
            let mut source = format!("{kind}:\n  reads:\n    heading: H\n    items:\n");
            for (index, field) in fields.iter().enumerate() {
                let start = if index == 0 { "      - " } else { "        " };
                let _ = writeln!(source, "{start}{field}");
            }
            tables(&source).map(drop)
        };
        for (kind, fields) in [
            (
                "dependencies",
                &["dependency: N", "summary: S.", "use: U."][..],
            ),
            (
                "contributions",
                &["contribution: N", "summary: S.", "target: T", "context: C."][..],
            ),
        ] {
            assert_eq!(filled_rows(kind, fields), Ok(()), "{kind}");
            // Each field after the item and its summary is required too.
            for missing in 2..fields.len() {
                let mut without = fields.to_vec();
                let field = without.remove(missing);
                let name = field.split(':').next().expect("a field name");
                let error = filled_rows(kind, &without).unwrap_err();
                assert!(
                    error.contains(&format!("missing field `{name}`")),
                    "{kind}: {error}"
                );
            }
        }
        let scenario = ["scenario: N", "summary: S.", "behavior: B.", "source: D."];
        assert_eq!(filled_rows("scenarios", &scenario), Ok(()));
    }

    #[test]
    fn a_marker_in_a_fenced_code_block_is_an_example() {
        let example = "```markdown\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n```\n";
        let out = filled(SOURCE, &format!("{PAGE}\n{example}")).expect("the page is filled");
        assert!(out.ends_with(example), "{out}");
    }

    #[test]
    fn a_contract_table_follows_its_summary_collapsed_between_its_markers() {
        let source = "\
behaviors:
  matrix:
    heading: Behavior
    contract:
      summary: The matrix that the catalog reads
      marker: coverage-matrix
      columns:
        - 'Behavior | call': item
        - Reason: evidence
    items:
      - behavior: '`list`'
        summary: Lists.
        evidence: Required.
      - behavior: '`list` with…'
        summary: Filters.
        in_full: '`list` with a filter'
        evidence: Optional.
";
        let page = "<!-- table:matrix:start -->\n<!-- table:matrix:end -->\n";
        assert_eq!(
            filled(source, page).unwrap(),
            "\
<!-- table:matrix:start -->
| Behavior | Summary | Details |
| --- | --- | --- |
| `list` | Lists. | [Details](widgets.yaml#L11) |
| `list` with… | Filters. | [Details](widgets.yaml#L14) |

<details>
<summary>The matrix that the catalog reads</summary>

<!-- coverage-matrix:start -->
| Behavior \\| call | Reason |
|---|---|
| `list` | Required. |
| `list` with a filter | Optional. |
<!-- coverage-matrix:end -->

</details>
<!-- table:matrix:end -->
"
        );
    }

    #[test]
    fn a_contract_column_that_cannot_be_shown_is_refused() {
        let table = "behaviors:\n  matrix:\n    heading: Route\n    contract:\n      summary: All\n      columns:\n        - Note: COLUMN\n    items:\n      - behavior: '`GET /`'\n        summary: Root.\n        evidence: |\n          Two\n          lines\n";
        for (column, message) in [
            (
                "nott",
                "line 7: the contract column `nott` names no field of the table's rows",
            ),
            (
                "evidence",
                "line 9: the row's `evidence` must be one line of text for the contract table",
            ),
        ] {
            let error = tables(&table.replace("COLUMN", column));
            assert_eq!(error.err().as_deref(), Some(message), "{column}");
        }
        // Every item needs each column's field, not only some of them.
        let short = format!(
            "{}      - behavior: B\n        summary: S.\n",
            table
                .replace("COLUMN", "evidence")
                .replace("|\n          Two\n          lines", "Listed.")
        );
        assert_eq!(
            tables(&short).unwrap_err(),
            "line 12: the row's `evidence` must be one line of text for the contract table"
        );
    }
}
