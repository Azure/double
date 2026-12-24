//! Reads a page's YAML file into its title, prose, status labels, and tables, and renders the
//! Markdown page.

use std::collections::BTreeSet;
use std::fmt::Write;

use super::Problem;
use super::yaml::{Node, Value};

/// The heading of the section that defines the page's status labels.
const LEGEND: &str = "Status labels";

/// A page as its YAML file describes it.
#[derive(Debug)]
pub(super) struct Page {
    title: String,
    intro: Vec<Block>,
    /// Each status label with its meaning, in the file's order.
    statuses: Vec<(String, String)>,
    sections: Vec<Section>,
}

#[derive(Debug)]
struct Section {
    title: String,
    content: Vec<Block>,
    sections: Vec<Section>,
}

#[derive(Debug)]
enum Block {
    /// Markdown that the page holds as written: a paragraph, a list, or a code block.
    Text(String),
    Table(Table),
    /// The operations table that `cargo xtask coverage` writes between its markers.
    SpecCoverage,
}

#[derive(Debug)]
struct Table {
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
    summary: String,
    status: Option<String>,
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

/// The keys a page, a section, a table, and a contract may have.
const PAGE_KEYS: &[&str] = &["title", "intro", "statuses", "sections"];
const SECTION_KEYS: &[&str] = &["title", "content", "sections"];
const TABLE_KEYS: &[&str] = &["item", "prefix", "rows", "contract"];
const CONTRACT_KEYS: &[&str] = &["summary", "marker", "columns"];
/// The row field that holds the item in full, where the item is shortened for the page.
const IN_FULL: &str = "in_full";

impl Page {
    /// Reads the page from the YAML file's document.
    pub(super) fn read(document: &Node) -> Result<Self, Problem> {
        let entries = map(document, PAGE_KEYS)?;
        let mut statuses: Vec<(String, String)> = Vec::new();
        if let Some(node) = optional(&entries, "statuses") {
            for status in list(node)? {
                let fields = map(status, &["label", "meaning"])?;
                let label = required(&fields, "label", status)?;
                let text = line_text(label)?;
                if statuses.iter().any(|(seen, _)| *seen == text) {
                    return Err(at(label, &format!("the status `{text}` is defined twice")));
                }
                statuses.push((text, line_text(required(&fields, "meaning", status)?)?));
            }
        }
        let labels: BTreeSet<&str> = statuses.iter().map(|(label, _)| label.as_str()).collect();
        let title = line_text(required(&entries, "title", document)?)?;
        let intro = blocks(optional(&entries, "intro"), &labels)?;
        let sections = sections(optional(&entries, "sections"), &labels)?;
        Ok(Self {
            title,
            intro,
            statuses,
            sections,
        })
    }

    /// The Markdown page. `source` is the YAML file's name, which each row links to, and
    /// `coverage` the text between the coverage markers on the current page.
    pub(super) fn render(&self, source: &str, coverage: Option<&str>) -> String {
        let mut out = format!(
            "# {}\n\n<!-- `cargo xtask pages` writes this page from {source}. Edit {source} and run the task. -->\n",
            self.title
        );
        render_blocks(&mut out, &self.intro, source, coverage);
        if !self.statuses.is_empty() {
            let _ = write!(
                out,
                "\n## {LEGEND}\n\nEach row's details in [{source}]({source}) say more about its status.\n\n| Status | Meaning |\n| --- | --- |\n"
            );
            for (label, meaning) in &self.statuses {
                let _ = writeln!(out, "| {} | {} |", cell(label), cell(meaning));
            }
        }
        for section in &self.sections {
            render_section(&mut out, section, 2, source, coverage);
        }
        // The YAML file links a heading of the page through the page's name, so that the link
        // resolves from the YAML file too; on the page itself it becomes a fragment.
        let page = format!("]({}#", super::page_of(source));
        out.replace(&page, "](#")
    }

    /// Whether the page holds the operations table of `cargo xtask coverage`.
    pub(super) fn has_spec_coverage(&self) -> bool {
        fn any(blocks: &[Block], sections: &[Section]) -> bool {
            blocks
                .iter()
                .any(|block| matches!(block, Block::SpecCoverage))
                || sections
                    .iter()
                    .any(|section| any(&section.content, &section.sections))
        }
        any(&self.intro, &self.sections)
    }
}

fn render_section(
    out: &mut String,
    section: &Section,
    level: usize,
    source: &str,
    coverage: Option<&str>,
) {
    let _ = write!(out, "\n{} {}\n", "#".repeat(level), section.title);
    render_blocks(out, &section.content, source, coverage);
    for child in &section.sections {
        render_section(out, child, level + 1, source, coverage);
    }
}

fn render_blocks(out: &mut String, blocks: &[Block], source: &str, coverage: Option<&str>) {
    for block in blocks {
        out.push('\n');
        match block {
            Block::Text(text) => {
                out.push_str(text.trim_end());
                out.push('\n');
            }
            Block::Table(table) => render_table(out, table, source),
            Block::SpecCoverage => {
                let _ = write!(
                    out,
                    "{}\n{}{}\n",
                    super::COVERAGE_START,
                    coverage.unwrap_or_default(),
                    super::COVERAGE_END
                );
            }
        }
    }
}

fn render_table(out: &mut String, table: &Table, source: &str) {
    if let Some(prefix) = &table.prefix {
        let _ = writeln!(out, "Paths are relative to `{prefix}`.\n");
    }
    let statuses = table.rows.iter().any(|row| row.status.is_some());
    let (status_heading, status_rule) = if statuses {
        (" Status |", " --- |")
    } else {
        ("", "")
    };
    let _ = writeln!(
        out,
        "| {} | Summary |{status_heading} Details |\n| --- | --- |{status_rule} --- |",
        cell(&table.item)
    );
    for row in &table.rows {
        let status = if statuses {
            format!(" {} |", cell(row.status.as_deref().unwrap_or_default()))
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "| {} | {} |{status} [Details]({source}#L{}) |",
            cell(&row.item),
            cell(&row.summary),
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
    /// The row's `field` for a contract column. A column that shows the item shows its
    /// `in_full` text when the row has one.
    fn contract_value(&self, field: &str) -> &str {
        let value = |name: &str| {
            self.fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let full = (self.fields.first().map(|(key, _)| key.as_str()) == Some(field))
            .then(|| value(IN_FULL))
            .flatten();
        full.or_else(|| value(field)).unwrap_or_default()
    }
}

/// The text of a table cell, with each `|` escaped so that it doesn't end the cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

fn sections(node: Option<&Node>, labels: &BTreeSet<&str>) -> Result<Vec<Section>, Problem> {
    let Some(node) = node else {
        return Ok(Vec::new());
    };
    list(node)?
        .iter()
        .map(|section| {
            let entries = map(section, SECTION_KEYS)?;
            Ok(Section {
                title: line_text(required(&entries, "title", section)?)?,
                content: blocks(optional(&entries, "content"), labels)?,
                sections: sections(optional(&entries, "sections"), labels)?,
            })
        })
        .collect()
}

fn blocks(node: Option<&Node>, labels: &BTreeSet<&str>) -> Result<Vec<Block>, Problem> {
    let Some(node) = node else {
        return Ok(Vec::new());
    };
    list(node)?
        .iter()
        .map(|block| match &block.value {
            Value::Scalar(text) => Ok(Block::Text(text.clone())),
            Value::Map(entries) => match entries.as_slice() {
                [(key, value)] if key.text() == Some("table") => {
                    Ok(Block::Table(table(value, labels)?))
                }
                [(key, value)] if key.text() == Some("spec_coverage") => {
                    value
                        .text()
                        .ok_or_else(|| at(value, "spec_coverage takes a line of text"))?;
                    Ok(Block::SpecCoverage)
                }
                _ => Err(at(
                    block,
                    "a block is Markdown text, a `table`, or `spec_coverage`",
                )),
            },
            Value::List(_) => Err(at(
                block,
                "a block is Markdown text, a `table`, or `spec_coverage`",
            )),
        })
        .collect()
}

fn table(node: &Node, labels: &BTreeSet<&str>) -> Result<Table, Problem> {
    let entries = map(node, TABLE_KEYS)?;
    let rows = list(required(&entries, "rows", node)?)?;
    if rows.is_empty() {
        return Err(at(node, "a table needs at least one row"));
    }
    let rows = rows
        .iter()
        .map(|row| table_row(row, labels))
        .collect::<Result<Vec<_>, Problem>>()?;
    let contract = optional(&entries, "contract")
        .map(|contract| {
            let fields = map(contract, CONTRACT_KEYS)?;
            let columns = list(required(&fields, "columns", contract)?)?
                .iter()
                .map(|column| match &column.value {
                    Value::Map(entries) => match entries.as_slice() {
                        [(heading, field)] => {
                            let field = line_text(field)?;
                            if !rows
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
            Ok::<_, Problem>(Contract {
                summary: line_text(required(&fields, "summary", contract)?)?,
                marker: optional(&fields, "marker").map(line_text).transpose()?,
                columns,
            })
        })
        .transpose()?;
    if let Some(contract) = &contract {
        for (row, row_node) in rows.iter().zip(list(required(&entries, "rows", node)?)?) {
            for (_, field) in &contract.columns {
                if row.contract_value(field).contains('\n') {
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
        item: line_text(required(&entries, "item", node)?)?,
        prefix: optional(&entries, "prefix").map(line_text).transpose()?,
        rows,
        contract,
    })
}

fn table_row(node: &Node, labels: &BTreeSet<&str>) -> Result<Row, Problem> {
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
            Value::List(items) if items.iter().all(|item| item.text().is_some()) => {}
            _ => return Err(at(value, "a row field is text or a list of text")),
        }
    }
    let Some((first, item)) = entries.first() else {
        return Err(at(node, "a row needs its item as its first field"));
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
    let status = field("status");
    if let Some(status) = &status
        && !labels.contains(status.as_str())
    {
        return Err(at(
            node,
            &format!("the status `{status}` isn't one of the page's `statuses`"),
        ));
    }
    Ok(Row {
        line: first.line,
        item: line_text(item)?,
        summary,
        status,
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
        Some(text) if !text.contains('\n') => Ok(text.to_owned()),
        Some(_) => Err(at(node, "expected one line of text")),
        None => Err(at(node, "expected text")),
    }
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
title: Widgets
intro:
  - Widgets answer on the widget host.
statuses:
  - label: tested
    meaning: A released client | tests it.
sections:
  - title: Reads
    content:
      - Reads take no body.
      - table:
          item: Method and path
          rows:
            - route: '`GET /widgets`'
              summary: Lists the widgets.
              status: tested
              behavior: Returns every widget.
            - route: '`GET /widgets/{id}`'
              summary: Reads one widget.
      - Unknown IDs answer 404.
    sections:
      - title: Paging
        content:
          - |
            ```console
            $ curl /widgets
            ```
";

    fn page(source: &str) -> Result<Page, String> {
        load(source)
            .and_then(|document| Page::read(&document))
            .map_err(|problem| problem.to_string())
    }

    #[test]
    fn the_page_has_its_prose_a_legend_and_a_summary_table_that_links_each_row() {
        assert_eq!(
            page(SOURCE).unwrap().render("widgets.yaml", None),
            "\
# Widgets

<!-- `cargo xtask pages` writes this page from widgets.yaml. Edit widgets.yaml and run the task. -->

Widgets answer on the widget host.

## Status labels

Each row's details in [widgets.yaml](widgets.yaml) say more about its status.

| Status | Meaning |
| --- | --- |
| tested | A released client \\| tests it. |

## Reads

Reads take no body.

| Method and path | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /widgets` | Lists the widgets. | tested | [Details](widgets.yaml#L14) |
| `GET /widgets/{id}` | Reads one widget. |  | [Details](widgets.yaml#L18) |

Unknown IDs answer 404.

### Paging

```console
$ curl /widgets
```
"
        );
    }

    #[test]
    fn a_table_with_a_prefix_names_it_before_the_rows() {
        let source = "title: T\nsections:\n  - title: S\n    content:\n      - table:\n          item: Route\n          prefix: /api\n          rows:\n            - route: '`GET /widgets`'\n              summary: Lists the widgets.\n";
        assert_eq!(
            page(source).unwrap().render("t.yaml", None),
            "# T\n\n<!-- `cargo xtask pages` writes this page from t.yaml. Edit t.yaml and run the task. -->\n\n## S\n\nPaths are relative to `/api`.\n\n| Route | Summary | Details |\n| --- | --- | --- |\n| `GET /widgets` | Lists the widgets. | [Details](t.yaml#L9) |\n"
        );
    }

    #[test]
    fn a_link_to_a_heading_of_the_page_becomes_a_fragment_on_the_page() {
        let source = "title: T\nintro:\n  - See [Reads](t.md#reads), [the guide](guide.md#reads) and [Details](t.yaml#L1).\n";
        assert_eq!(
            page(source).unwrap().render("t.yaml", None),
            "# T\n\n<!-- `cargo xtask pages` writes this page from t.yaml. Edit t.yaml and run the task. -->\n\nSee [Reads](#reads), [the guide](guide.md#reads) and [Details](t.yaml#L1).\n"
        );
    }

    #[test]
    fn a_contract_table_follows_its_summary_collapsed_between_its_markers() {
        let source = "\
title: Widgets
sections:
  - title: Matrix
    content:
      - table:
          item: Behavior
          contract:
            summary: The matrix that the catalog reads
            marker: coverage-matrix
            columns:
              - Behavior: behavior
              - Reason: reason
          rows:
            - behavior: '`list`'
              summary: Lists.
              reason: Required.
            - behavior: '`list` with…'
              summary: Filters.
              in_full: '`list` with a filter'
              reason: Optional.
";
        assert_eq!(
            page(source).unwrap().render("README.yaml", None),
            "\
# Widgets

<!-- `cargo xtask pages` writes this page from README.yaml. Edit README.yaml and run the task. -->

## Matrix

| Behavior | Summary | Details |
| --- | --- | --- |
| `list` | Lists. | [Details](README.yaml#L14) |
| `list` with… | Filters. | [Details](README.yaml#L17) |

<details>
<summary>The matrix that the catalog reads</summary>

<!-- coverage-matrix:start -->
| Behavior | Reason |
|---|---|
| `list` | Required. |
| `list` with a filter | Optional. |
<!-- coverage-matrix:end -->

</details>
"
        );
    }

    #[test]
    fn a_contract_heading_with_a_pipe_stays_one_cell() {
        let source = "title: T\nsections:\n  - title: S\n    content:\n      - table:\n          item: Route\n          contract:\n            summary: All\n            columns:\n              - 'Left | detail': route\n          rows:\n            - route: '`GET /`'\n              summary: Root.\n";
        assert!(
            page(source)
                .unwrap()
                .render("t.yaml", None)
                .contains("| Left \\| detail |\n|---|\n| `GET /` |\n"),
        );
    }

    #[test]
    fn the_coverage_block_keeps_the_text_between_its_markers() {
        let source = "title: Vault\nintro:\n  - spec_coverage: The table that cargo xtask coverage writes\n  - After.\n";
        let read = page(source).unwrap();
        assert!(read.has_spec_coverage());
        assert_eq!(
            read.render(
                "README.yaml",
                Some("Azure Double implements 1 of 2 operations.\n")
            ),
            "# Vault\n\n<!-- `cargo xtask pages` writes this page from README.yaml. Edit README.yaml and run the task. -->\n\n<!-- operations:start -->\nAzure Double implements 1 of 2 operations.\n<!-- operations:end -->\n\nAfter.\n"
        );
    }

    #[test]
    fn a_file_the_page_cannot_render_names_the_line_and_the_problem() {
        let row = "title: T\nsections:\n  - title: S\n    content:\n      - table:\n          item: Route\n          rows:\n            - route: '`GET /`'\n";
        for (source, message) in [
            (
                "title: T\nsubtitle: S\n",
                "line 2: `subtitle` isn't one of the keys title, intro, statuses, sections",
            ),
            ("intro: []\n", "line 1: `title` is missing"),
            (
                "title: T\nstatuses:\n  - label: tested\n    meaning: A.\n  - label: tested\n    meaning: B.\n",
                "line 5: the status `tested` is defined twice",
            ),
            (
                &format!("{row}              status: tested\n"),
                "line 8: the row has no `summary`",
            ),
            (
                &format!("{row}              summary: Root.\n              status: tested\n"),
                "line 8: the status `tested` isn't one of the page's `statuses`",
            ),
            (
                &format!(
                    "{row}              summary: |\n                Two\n                lines\n"
                ),
                "line 8: the row's `summary` must be one line of text",
            ),
            (
                &format!("{row}              summary: Root.\n              summary: Again.\n"),
                "line 10: the row has `summary` twice",
            ),
            (
                "title: T\nintro:\n  - [a, b]\n",
                "line 3: a block is Markdown text, a `table`, or `spec_coverage`",
            ),
            (
                "title: T\nsections:\n  - title: S\n    content:\n      - table:\n          item: Route\n          rows: []\n",
                "line 6: a table needs at least one row",
            ),
            (
                &format!(
                    "{row}              summary: Root.\n              note: |\n                Two\n                lines\n          contract:\n            summary: All\n            columns:\n              - Note: note\n"
                ),
                "line 8: the row's `note` must be one line of text for the contract table",
            ),
            (
                &format!(
                    "{row}              summary: Root.\n          contract:\n            summary: All\n            columns:\n              - Note: nott\n"
                ),
                "line 13: the contract column `nott` names no field of the table's rows",
            ),
        ] {
            assert_eq!(page(source).unwrap_err(), message, "{source}");
        }
    }
}
