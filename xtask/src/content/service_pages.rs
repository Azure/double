//! The service page rule: each folder `docs/services/<short>/` of a service in the service
//! registry has the pages, titles, breadcrumbs, sections, and table header rows that the service
//! documentation design's page layouts give, lists languages in the order of [`LANGUAGES`], and
//! has no paragraph longer than [`WORDS`] words.
//!
//! The rule reads each Markdown page directly in the folder. It skips the lines of each generated
//! block, between `<!-- name:start -->` and `<!-- name:end -->`, which a task writes. The full
//! check runs it, with the test link rule in [`super::test_links`], because a missing page and a
//! linked test file are files that the staged check may not see. The staged check runs only the
//! test link rule, on a root page whose commit stages the page or a test file that it links.

use std::collections::BTreeMap;
use std::error::Error;
use std::ops::Range;
use std::path::Path;

use azure_double_markdown::{self as markdown, Block, Heading, SourceRow};

use super::owners::REGISTRY;
use super::{Finding, Scope, links, read, test_links};

/// The folder that holds each service's folder.
pub(crate) const FOLDER: &str = "docs/services/";

/// The pages every service has, root page first, then the how-to guide every service has, then
/// the reference pages in the order the root page lists them.
pub(crate) const REQUIRED: [&str; 6] = [
    ROOT,
    "connect.md",
    "operations.md",
    "coverage.md",
    "differences.md",
    "clients.md",
];

/// The service's root page.
const ROOT: &str = "README.md";

/// The most words a paragraph may have.
const WORDS: usize = 60;

/// The title that starts the differences page, before the name of what the service is compared
/// with, such as `Azure` or `Azure DevOps`.
const DIFFERENCES: &str = "Differences from ";

/// The sections of the root page, each one required, in order.
const SECTIONS: [&str; 3] = ["How-to guides", SCENARIOS, "Reference"];

/// The root page's section whose table links the tests of each scenario.
pub(super) const SCENARIOS: &str = "Emulated scenarios";

/// The header of each root page section's table.
const SECTION_TABLES: [(&str, &[&str]); 3] = [
    ("How-to guides", &["Guide", "Task"]),
    (SCENARIOS, &["Scenario", "What your test sees", "Tests", ""]),
    ("Reference", &["Page", "Answers"]),
];

/// The pages that the root page's Reference table links, in order.
const REFERENCES: [&str; 4] = [
    "operations.md",
    "coverage.md",
    "differences.md",
    "clients.md",
];

/// The section of `connect.md` with a subsection for each language.
const RELEASED_CLIENT: &str = "Connect a released client";

/// The section of `clients.md` with the languages table, and the table's header.
const LANGUAGES_TABLE: (&str, &[&str]) = ("Languages", &["Language", "Clients", "Data", "Run"]);

/// The section of `clients.md` that holds the generated coverage matrix.
const CASES: &str = "Cases by client";

/// The languages in the order that each page lists them, as a heading or a table names each one.
pub(super) const LANGUAGES: [&str; 7] = [
    ".NET",
    "Python",
    "JavaScript",
    "Java",
    "Azure CLI",
    "Rust",
    "Shell",
];

/// What opens each language subsection of `connect.md`.
const SAMPLE: &str = "**Sample:**";

/// Each registered service's short name and name, in registry order.
///
/// # Errors
///
/// Returns the problem when the registry can't be read or an entry lacks either field.
pub(crate) fn registered(registry: &str) -> Result<Vec<(String, String)>, String> {
    azure_double_service_registry::services(registry)?
        .iter()
        .map(|service| {
            let short = service["short"]
                .as_str()
                .ok_or("has a service without a `short`")?;
            let name = service["name"]
                .as_str()
                .ok_or_else(|| format!("has no `name` for the service `{short}`"))?;
            Ok((short.to_owned(), name.to_owned()))
        })
        .collect()
}

/// Runs the service page rule and the test link rule on the folder of each registered service
/// that Git tracks a file in. A repository without the registry has no service to check.
pub(super) fn check_all(root: &Path, paths: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    if !paths.iter().any(|path| path == REGISTRY) {
        return Ok(Vec::new());
    }
    let Some(registry) = read(root, Scope::Tree, REGISTRY)? else {
        return Ok(Vec::new());
    };
    let services = match registered(&String::from_utf8_lossy(&registry)) {
        Ok(services) => services,
        Err(error) => {
            return Ok(vec![Finding::error(
                REGISTRY,
                1,
                format!("The service page rule can't read the registry: it {error}."),
            )]);
        }
    };
    let mut findings = Vec::new();
    for (short, _) in &services {
        let folder = format!("{FOLDER}{short}/");
        if !paths.iter().any(|path| path.starts_with(&folder)) {
            continue;
        }
        let mut pages = BTreeMap::new();
        for path in paths {
            let Some(name) = path.strip_prefix(&folder) else {
                continue;
            };
            if name.contains('/') || !links::applies(path) {
                continue;
            }
            if let Some(bytes) = read(root, Scope::Tree, path)? {
                pages.insert(
                    name.to_owned(),
                    String::from_utf8_lossy(&bytes).into_owned(),
                );
            }
        }
        findings.extend(check(short, &pages));
        if let Some(text) = pages.get(ROOT) {
            let page = format!("{folder}{ROOT}");
            findings.extend(test_link_findings(
                root,
                Scope::Tree,
                &page,
                text,
                |target| paths.iter().any(|path| path == target),
            )?);
        }
    }
    Ok(findings)
}

/// Runs the test link rule on the root page of each registered service, as the index holds it,
/// when the commit stages the page or a file that one of its test links names. A commit that
/// moves a test then fails until `cargo xtask test-links` updates the link.
pub(super) fn check_staged(root: &Path, paths: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    let Some(registry) = read(root, Scope::Staged, REGISTRY)? else {
        return Ok(Vec::new());
    };
    // The full check reports a registry that it can't read.
    let Ok(services) = registered(&String::from_utf8_lossy(&registry)) else {
        return Ok(Vec::new());
    };
    let staged = |path: &str| paths.iter().any(|staged| staged == path);
    let mut findings = Vec::new();
    for (short, _) in &services {
        let page = format!("{FOLDER}{short}/{ROOT}");
        let Some(bytes) = read(root, Scope::Staged, &page)? else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if staged(&page)
            || test_links::targets(&page, &text)
                .iter()
                .any(|target| staged(target))
        {
            findings.extend(test_link_findings(
                root,
                Scope::Staged,
                &page,
                &text,
                |_| true,
            )?);
        }
    }
    Ok(findings)
}

/// The test link rule's findings for the root page `text` at `page`, reading each linked file
/// that `tracked` accepts as `scope` selects it.
fn test_link_findings(
    root: &Path,
    scope: Scope,
    page: &str,
    text: &str,
    tracked: impl Fn(&str) -> bool,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let mut sources = BTreeMap::new();
    for target in test_links::targets(page, text) {
        if tracked(&target)
            && let Some(bytes) = read(root, scope, &target)?
        {
            sources.insert(target, String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    Ok(test_links::check(page, text, &sources))
}

/// Checks the pages of the service whose short name is `short`. `pages` maps the file name of
/// each Markdown page directly in the service's folder to its text.
pub(super) fn check(short: &str, pages: &BTreeMap<String, String>) -> Vec<Finding> {
    let mut findings = Vec::new();
    for name in REQUIRED {
        if !pages.contains_key(name) {
            findings.push(Finding::error(
                &format!("{FOLDER}{short}/{name}"),
                1,
                format!(
                    "The service has no {name}, a page every service has. Run `cargo xtask service-docs {short}` to write it from its template."
                ),
            ));
        }
    }
    let root_title = pages
        .get(ROOT)
        .and_then(|text| title(&markdown::headings(&without_generated(text))));
    for (name, text) in pages {
        let path = format!("{FOLDER}{short}/{name}");
        let page = Page::read(&path, text);
        findings.extend(page.title(name));
        if name != ROOT
            && let Some(root_title) = &root_title
        {
            findings.extend(page.breadcrumb(root_title));
        }
        findings.extend(page.paragraphs());
        match name.as_str() {
            ROOT => findings.extend(page.root()),
            "connect.md" => findings.extend(page.connect()),
            "differences.md" => findings.extend(page.differences()),
            "clients.md" => findings.extend(page.clients()),
            _ => {}
        }
    }
    findings
}

/// The title of the page's first level 1 heading.
fn title(headings: &[Heading]) -> Option<String> {
    headings
        .iter()
        .find(|heading| heading.level == 1)
        .map(|heading| heading.title.clone())
}

/// `text` with each line of a generated block, its markers included, left empty, so the lines
/// keep their numbers. A start marker without its end marker opens no block.
fn without_generated(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let marker = |line: &str| {
        line.trim()
            .strip_prefix("<!-- ")
            .and_then(|rest| rest.strip_suffix(" -->"))
            .map(str::to_owned)
    };
    let mut generated = vec![false; lines.len()];
    let mut at = 0;
    while at < lines.len() {
        let end = marker(lines[at])
            .and_then(|marker| {
                marker
                    .strip_suffix(":start")
                    .map(|name| format!("{name}:end"))
            })
            .and_then(|end| {
                (at + 1..lines.len()).find(|&after| marker(lines[after]).as_deref() == Some(&end))
            });
        if let Some(end) = end {
            generated[at..=end].fill(true);
            at = end;
        }
        at += 1;
    }
    lines
        .iter()
        .zip(generated)
        .map(|(line, generated)| {
            if !generated {
                *line
            } else if line.ends_with('\n') {
                "\n"
            } else {
                ""
            }
        })
        .collect()
}

/// A page of a service folder, read once for every check of it.
struct Page<'p> {
    path: &'p str,
    /// The page's text without its generated blocks.
    text: String,
    headings: Vec<Heading>,
}

impl<'p> Page<'p> {
    fn read(path: &'p str, text: &str) -> Self {
        let text = without_generated(text);
        let headings = markdown::headings(&text);
        Self {
            path,
            text,
            headings,
        }
    }

    fn error(&self, line: usize, message: impl Into<String>) -> Finding {
        Finding::error(self.path, line, message)
    }

    fn h1(&self) -> Option<&Heading> {
        self.headings.iter().find(|heading| heading.level == 1)
    }

    /// A finding when the page has no title, or, for a page whose file name fixes its title, a
    /// title other than that one.
    fn title(&self, name: &str) -> Option<Finding> {
        let expected = match name {
            "connect.md" => "Connect a client",
            "operations.md" => "Operations",
            "coverage.md" => "Coverage",
            "clients.md" => "Tested clients",
            "differences.md" => "Differences from Azure",
            _ => "the service's name",
        };
        let Some(h1) = self.h1() else {
            return Some(self.error(
                1,
                format!("The page has no title. Start it with `# {expected}`."),
            ));
        };
        let matches = match name {
            "differences.md" => h1
                .title
                .strip_prefix(DIFFERENCES)
                .is_some_and(|other| !other.trim().is_empty()),
            "connect.md" | "operations.md" | "coverage.md" | "clients.md" => h1.title == expected,
            _ => true,
        };
        (!matches).then(|| {
            self.error(
                h1.line,
                format!(
                    "The page's title is `# {}`. Use `# {expected}`, the title this page has in every service folder.",
                    h1.title
                ),
            )
        })
    }

    /// A finding when the first line after the title isn't the breadcrumb back to the root page,
    /// whose title is `root`.
    fn breadcrumb(&self, root: &str) -> Option<Finding> {
        let h1 = self.h1()?;
        let expected = format!("[{root}]({ROOT}) / {}", h1.title);
        let first = self
            .text
            .lines()
            .enumerate()
            .skip(h1.line)
            .find(|(_, line)| {
                let line = line.trim();
                !line.is_empty() && !line.chars().all(|character| character == '=')
            });
        match first {
            Some((_, line)) if line.trim() == expected => None,
            found => Some(self.error(
                found.map_or(h1.line, |(index, _)| index + 1),
                format!(
                    "Put the breadcrumb `{expected}` on the first line after the title, so a reader who lands on this page can get back to the service's root page."
                ),
            )),
        }
    }

    /// A finding for each paragraph over [`WORDS`] words.
    fn paragraphs(&self) -> Vec<Finding> {
        markdown::top_level(&self.text)
            .into_iter()
            .filter_map(|block| match block {
                Block::Paragraph(paragraph) => Some(paragraph),
                Block::Heading(_) => None,
            })
            .filter_map(|paragraph| {
                let words = paragraph.split_whitespace().count();
                let offset = paragraph.as_ptr().addr() - self.text.as_ptr().addr();
                let line = self.text[..offset].matches('\n').count() + 1;
                (words > WORDS).then(|| {
                    self.error(
                        line,
                        format!(
                            "The paragraph has {words} words, over the limit of {WORDS}. Split it, or turn it into a list or a table."
                        ),
                    )
                })
            })
            .collect()
    }

    /// The lines of the level 2 section titled `title`, from its heading up to the next heading of
    /// level 1 or 2.
    fn section(&self, title: &str) -> Option<Range<usize>> {
        let at = self
            .headings
            .iter()
            .position(|heading| heading.level == 2 && heading.title == title)?;
        let end = self.headings[at + 1..]
            .iter()
            .find(|heading| heading.level <= 2)
            .map_or(usize::MAX, |heading| heading.line);
        Some(self.headings[at].line..end)
    }

    /// The header row and body rows of the first table whose header is in `lines`.
    fn table_in(&self, lines: &Range<usize>) -> Option<(SourceRow<'_>, Vec<SourceRow<'_>>)> {
        table_in(&self.text, lines)
    }

    /// A finding when the level 2 section titled `section` is missing, has no table, or its first
    /// table's header isn't `header`.
    fn section_table(&self, section: &str, header: &[&str]) -> Vec<Finding> {
        let Some(lines) = self.section(section) else {
            return vec![self.error(
                self.h1().map_or(1, |h1| h1.line),
                format!("The page has no `## {section}` section. Add it, with a table whose header is `{}`.", row(header)),
            )];
        };
        self.table_header(section, &lines, header)
            .into_iter()
            .collect()
    }

    /// A finding when the section at `lines` has no table, or its first table's header isn't
    /// `header`.
    fn table_header(
        &self,
        section: &str,
        lines: &Range<usize>,
        header: &[&str],
    ) -> Option<Finding> {
        let Some((found, _)) = self.table_in(lines) else {
            return Some(self.error(
                lines.start,
                format!(
                    "The `## {section}` section has no table. Add one whose header is `{}`.",
                    row(header)
                ),
            ));
        };
        let cells: Vec<&str> = found.cells.iter().map(|cell| cell.trim()).collect();
        (cells != header).then(|| {
            self.error(
                found.line,
                format!(
                    "The `## {section}` table's header is `{}`. Use `{}`, the columns this table has on every service's page.",
                    row(&cells),
                    row(header)
                ),
            )
        })
    }

    /// The root page's findings: its sections and their order, and the tables in them.
    fn root(&self) -> Vec<Finding> {
        let order = SECTIONS
            .iter()
            .map(|title| format!("`## {title}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut findings = Vec::new();
        let mut last: Option<(usize, &str)> = None;
        for heading in self.headings.iter().filter(|heading| heading.level == 2) {
            let Some(at) = SECTIONS.iter().position(|title| *title == heading.title) else {
                findings.push(self.error(
                    heading.line,
                    format!(
                        "The root page can't have the section `## {}`. Move its content to the page that covers it, and keep only {order}.",
                        heading.title
                    ),
                ));
                continue;
            };
            match last {
                Some((before, previous)) if at <= before => findings.push(self.error(
                    heading.line,
                    format!(
                        "The section `## {}` comes after `## {previous}`. Keep one of each section, in this order: {order}.",
                        heading.title
                    ),
                )),
                _ => last = Some((at, &heading.title)),
            }
        }
        for title in SECTIONS {
            if self.section(title).is_none() {
                findings.push(self.error(
                    self.h1().map_or(1, |h1| h1.line),
                    format!(
                        "The root page has no `## {title}` section. Add it, in this order: {order}."
                    ),
                ));
            }
        }
        for (section, header) in SECTION_TABLES {
            let Some(lines) = self.section(section) else {
                continue;
            };
            if let Some(finding) = self.table_header(section, &lines, header) {
                findings.push(finding);
                continue;
            }
            let Some((found, rows)) = self.table_in(&lines) else {
                continue;
            };
            let targets: Vec<String> = rows
                .iter()
                .map(|row| {
                    row.cells
                        .first()
                        .and_then(|cell| links::targets(cell).into_iter().next())
                        .map(|target| target.split('#').next().unwrap_or_default().to_owned())
                        .unwrap_or_default()
                })
                .collect();
            match section {
                "How-to guides" if targets.first().is_none_or(|first| first != "connect.md") => {
                    findings.push(self.error(
                        rows.first().map_or(found.line, |row| row.line),
                        "The first row of `## How-to guides` links connect.md. Put the row `[Connect a client](connect.md)` first.",
                    ));
                }
                "Reference" if targets != REFERENCES => findings.push(self.error(
                    found.line,
                    format!(
                        "The `## Reference` table's first column links {}. List {}, one per row, in that order.",
                        if targets.is_empty() { "no page".to_owned() } else { targets.join(", ") },
                        REFERENCES.join(", ")
                    ),
                )),
                _ => {}
            }
        }
        findings
    }

    /// The findings of `connect.md`: its released clients section, and the sample that opens each
    /// language's subsection.
    fn connect(&self) -> Vec<Finding> {
        let Some(lines) = self.section(RELEASED_CLIENT) else {
            return vec![self.error(
                self.h1().map_or(1, |h1| h1.line),
                format!("The page has no `## {RELEASED_CLIENT}` section. Add it, with a `### <language>` subsection for each released client language."),
            )];
        };
        let languages: Vec<&Heading> = self
            .headings
            .iter()
            .filter(|heading| heading.level == 3 && lines.contains(&heading.line))
            .collect();
        if languages.is_empty() {
            return vec![self.error(
                lines.start,
                format!("The `## {RELEASED_CLIENT}` section has no language subsection. Add a `### <language>` subsection for each released client language."),
            )];
        }
        let text: Vec<&str> = self.text.lines().collect();
        let mut findings = out_of_order(
            self.path,
            languages.iter().map(|language| {
                (
                    language.line,
                    format!("`### {}`", language.title),
                    language.title.as_str(),
                )
            }),
            "subsections",
        );
        findings.extend(languages
            .into_iter()
            .filter(|language| {
                !text
                    .iter()
                    .skip(language.line)
                    .find(|line| !line.trim().is_empty())
                    .is_some_and(|line| line.trim_start().starts_with(SAMPLE))
            })
            .map(|language| {
                self.error(
                    language.line,
                    format!(
                        "Open the `### {}` subsection with `{SAMPLE}`, a link to a working sample, and the command that runs it.",
                        language.title
                    ),
                )
            }));
        findings
    }

    /// The findings of `clients.md`: its languages table, with a row for each language in the
    /// language order, and the section after it that holds the generated matrix.
    fn clients(&self) -> Vec<Finding> {
        let (section, header) = LANGUAGES_TABLE;
        let mut findings = self.section_table(section, header);
        let languages_at = self.section(section).map(|lines| lines.start);
        match (languages_at, self.section(CASES)) {
            (_, None) => findings.push(self.error(
                self.h1().map_or(1, |h1| h1.line),
                format!("The page has no `## {CASES}` section. Add it after `## {section}`, with the generated `coverage-matrix` block."),
            )),
            (Some(languages), Some(cases)) if cases.start < languages => findings.push(self.error(
                cases.start,
                format!("The section `## {CASES}` comes before `## {section}`. Move it after `## {section}` and any runs against Azure."),
            )),
            _ => {}
        }
        if !findings.is_empty() {
            return findings;
        }
        let Some((_, rows)) = self
            .section(section)
            .and_then(|lines| self.table_in(&lines))
        else {
            return findings;
        };
        let languages: Vec<(usize, String)> = rows
            .iter()
            .map(|row| {
                (
                    row.line,
                    plain(row.cells.first().copied().unwrap_or_default()),
                )
            })
            .collect();
        findings.extend(out_of_order(
            self.path,
            languages
                .iter()
                .map(|(line, name)| (*line, format!("`{name}`"), name.as_str())),
            "rows of the table",
        ));
        findings
    }

    /// A finding when the differences table's header isn't `Feature | Azure Double | <compared> |
    /// Source`, where `<compared>` is what the title compares the service with.
    fn differences(&self) -> Option<Finding> {
        let compared = self
            .h1()
            .and_then(|h1| h1.title.strip_prefix(DIFFERENCES))
            .filter(|compared| !compared.trim().is_empty())
            .unwrap_or("Azure");
        let header = ["Feature", "Azure Double", compared, "Source"];
        let lines = 1..usize::MAX;
        let Some((found, _)) = self.table_in(&lines) else {
            return Some(self.error(
                self.h1().map_or(1, |h1| h1.line),
                format!(
                    "The page has no table. Add one whose header is `{}`, with a row for each difference that an application can see.",
                    row(&header)
                ),
            ));
        };
        let cells: Vec<&str> = found.cells.iter().map(|cell| cell.trim()).collect();
        (cells != header).then(|| {
            self.error(
                found.line,
                format!(
                    "The differences table's header is `{}`. Use `{}`, the columns this table has on every service's page.",
                    row(&cells),
                    row(&header)
                ),
            )
        })
    }
}

/// The header row and body rows of the first table of `text` whose header is in `lines`.
pub(super) fn table_in<'t>(
    text: &'t str,
    lines: &Range<usize>,
) -> Option<(SourceRow<'t>, Vec<SourceRow<'t>>)> {
    let mut rows = markdown::source_rows(text)
        .into_iter()
        .skip_while(|row| !(row.is_header && lines.contains(&row.line)));
    let header = rows.next()?;
    let body = rows.take_while(|row| !row.is_header).collect();
    Some((header, body))
}

/// The lines of the root page's section titled `title`, as [`Page::section`] finds them.
pub(super) fn section(text: &str, title: &str) -> Option<Range<usize>> {
    Page::read("", text).section(title)
}

/// The place of the language that `name` names in [`LANGUAGES`], or `None` for a name that
/// names none. The name may go on after the language, as in `.NET (C#)`.
fn language(name: &str) -> Option<usize> {
    let name = name.trim().to_lowercase();
    let known = |language: &str| {
        let language = language.to_lowercase();
        name == language
            || name
                .strip_prefix(&language)
                .is_some_and(|rest| rest.starts_with([' ', '(', ',']))
    };
    LANGUAGES
        .iter()
        .position(|language| known(language))
        .or_else(|| {
            [("C#", 0), ("TypeScript", 2), ("Node.js", 2), ("Bash", 6)]
                .into_iter()
                .find(|(alias, _)| known(alias))
                .map(|(_, at)| at)
        })
}

/// A finding for each of `items`, a line, a label, and a language's name, that comes after an
/// item of a later language. Items that name no language keep no place in the order.
pub(super) fn out_of_order<'i>(
    path: &str,
    items: impl IntoIterator<Item = (usize, String, &'i str)>,
    what: &str,
) -> Vec<Finding> {
    let mut latest: Option<(usize, String)> = None;
    let mut findings = Vec::new();
    for (line, label, name) in items {
        let Some(at) = language(name) else {
            continue;
        };
        match &latest {
            Some((before, previous)) if at < *before => findings.push(Finding::error(
                path,
                line,
                format!(
                    "{label} comes after {previous}. Order the {what} by language: {}.",
                    LANGUAGES.join(", ")
                ),
            )),
            _ => latest = Some((at, label)),
        }
    }
    findings
}

/// The text of the table cell `cell` without link targets and the marks of emphasis and code.
fn plain(cell: &str) -> String {
    let mut text = String::new();
    let mut rest = cell;
    while let Some(open) = rest.find("](") {
        text.push_str(&rest[..open]);
        rest = rest[open + 2..]
            .find(')')
            .map_or("", |close| &rest[open + 3 + close..]);
    }
    text.push_str(rest);
    text.replace(['[', '*', '`'], "").trim().to_owned()
}

/// A table row that holds `cells`, as Markdown writes it.
fn row(cells: &[&str]) -> String {
    let cells: Vec<String> = cells
        .iter()
        .map(|cell| {
            if cell.is_empty() {
                " ".to_owned()
            } else {
                format!(" {cell} ")
            }
        })
        .collect();
    format!("|{}|", cells.join("|"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: &str = "vault";

    /// The pages that `cargo xtask service-docs` writes for a service named Vault.
    fn scaffold() -> BTreeMap<String, String> {
        crate::service_docs::render("Vault", SHORT)
            .into_iter()
            .map(|(name, text)| (name.to_owned(), text))
            .collect()
    }

    /// The findings for the scaffolded pages after `change` edits them, as `line: message` with
    /// the path left out when it is `page`.
    fn findings(change: impl FnOnce(&mut BTreeMap<String, String>)) -> Vec<String> {
        let mut pages = scaffold();
        change(&mut pages);
        check(SHORT, &pages)
            .iter()
            .map(|finding| {
                let path = finding.path.trim_start_matches("docs/services/vault/");
                format!("{path}:{}: {}", finding.line, finding.message)
            })
            .collect()
    }

    fn edit(pages: &mut BTreeMap<String, String>, name: &str, from: &str, to: &str) {
        let page = pages.get_mut(name).expect("the scaffold has the page");
        assert!(page.contains(from), "{name} has {from:?}");
        *page = page.replacen(from, to, 1);
    }

    #[test]
    fn a_scaffolded_folder_passes() {
        assert_eq!(findings(|_| {}), [""; 0]);
    }

    #[test]
    fn a_missing_page_and_a_wrong_title_are_reported() {
        let found = findings(|pages| {
            pages.remove("clients.md");
            edit(pages, "operations.md", "# Operations", "# Resource Manager");
            edit(
                pages,
                "differences.md",
                "# Differences from Azure",
                "# Gaps",
            );
        });

        assert_eq!(
            found,
            [
                "clients.md:1: The service has no clients.md, a page every service has. Run `cargo xtask service-docs vault` to write it from its template.",
                "differences.md:1: The page's title is `# Gaps`. Use `# Differences from Azure`, the title this page has in every service folder.",
                "differences.md:3: Put the breadcrumb `[Vault](README.md) / Gaps` on the first line after the title, so a reader who lands on this page can get back to the service's root page.",
                "operations.md:1: The page's title is `# Resource Manager`. Use `# Operations`, the title this page has in every service folder.",
                "operations.md:3: Put the breadcrumb `[Vault](README.md) / Resource Manager` on the first line after the title, so a reader who lands on this page can get back to the service's root page.",
            ]
        );
    }

    #[test]
    fn the_differences_table_compares_with_what_the_title_names() {
        let renamed = |pages: &mut BTreeMap<String, String>| {
            for (from, to) in [
                (
                    "# Differences from Azure",
                    "# Differences from Azure DevOps",
                ),
                (
                    "/ Differences from Azure",
                    "/ Differences from Azure DevOps",
                ),
            ] {
                edit(pages, "differences.md", from, to);
            }
        };

        assert_eq!(
            findings(renamed),
            [
                "differences.md:7: The differences table's header is `| Feature | Azure Double | Azure | Source |`. Use `| Feature | Azure Double | Azure DevOps | Source |`, the columns this table has on every service's page."
            ]
        );
        assert_eq!(
            findings(|pages| {
                renamed(pages);
                edit(pages, "differences.md", "| Azure |", "| Azure DevOps |");
            }),
            [""; 0]
        );
    }

    #[test]
    fn a_page_without_its_breadcrumb_is_reported() {
        assert_eq!(
            findings(|pages| edit(
                pages,
                "connect.md",
                "[Vault](README.md) / Connect a client\n\n",
                ""
            )),
            [
                "connect.md:3: Put the breadcrumb `[Vault](README.md) / Connect a client` on the first line after the title, so a reader who lands on this page can get back to the service's root page."
            ]
        );
    }

    #[test]
    fn the_root_page_keeps_its_sections_in_order() {
        let found = findings(|pages| {
            edit(pages, "README.md", "## Reference", "## What it emulates");
            edit(
                pages,
                "README.md",
                "I check again? |\n",
                "I check again? |\n\n## How-to guides\n\nText.\n",
            );
        });

        assert_eq!(
            found,
            [
                "README.md:16: The root page can't have the section `## What it emulates`. Move its content to the page that covers it, and keep only `## How-to guides`, `## Emulated scenarios`, `## Reference`.",
                "README.md:25: The section `## How-to guides` comes after `## Emulated scenarios`. Keep one of each section, in this order: `## How-to guides`, `## Emulated scenarios`, `## Reference`.",
                "README.md:1: The root page has no `## Reference` section. Add it, in this order: `## How-to guides`, `## Emulated scenarios`, `## Reference`.",
            ]
        );
    }

    #[test]
    fn the_root_page_tables_have_their_headers_and_links() {
        let found = findings(|pages| {
            edit(
                pages,
                "README.md",
                "| Scenario | What your test sees | Tests | |",
                "| Scenario | What your test sees | Tests | Differs |",
            );
            edit(
                pages,
                "README.md",
                "| [Connect a client](connect.md) |",
                "| [Seed test data](seed.md) |",
            );
            edit(
                pages,
                "README.md",
                "| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |\n",
                "",
            );
        });

        assert_eq!(
            found,
            [
                "README.md:9: The first row of `## How-to guides` links connect.md. Put the row `[Connect a client](connect.md)` first.",
                "README.md:13: The `## Emulated scenarios` table's header is `| Scenario | What your test sees | Tests | Differs |`. Use `| Scenario | What your test sees | Tests | |`, the columns this table has on every service's page.",
                "README.md:18: The `## Reference` table's first column links operations.md, differences.md, clients.md. List operations.md, coverage.md, differences.md, clients.md, one per row, in that order.",
            ]
        );
    }

    #[test]
    fn each_language_of_connect_opens_with_its_sample() {
        assert_eq!(
            findings(|pages| edit(pages, "connect.md", "**Sample:** Link", "Link")),
            [
                "connect.md:13: Open the `### {language}` subsection with `**Sample:**`, a link to a working sample, and the command that runs it."
            ]
        );
        assert_eq!(
            findings(|pages| edit(
                pages,
                "clients.md",
                "| Language | Clients | Data | Run |\n|---|---|---|---|\n",
                ""
            )),
            [
                "clients.md:7: The `## Languages` section has no table. Add one whose header is `| Language | Clients | Data | Run |`."
            ]
        );
    }

    #[test]
    fn languages_follow_the_language_order() {
        let found = findings(|pages| {
            edit(
                pages,
                "connect.md",
                "### {language}",
                "### Rust\n\n**Sample:** A.\n\n### Go\n\n**Sample:** B.\n\n### Python (azure-keyvault)",
            );
            edit(
                pages,
                "clients.md",
                "|---|---|---|---|\n",
                "|---|---|---|---|\n| Java | A | B | C |\n| [.NET](connect.md) | A | B | C |\n",
            );
        });

        assert_eq!(
            found,
            [
                "clients.md:12: `.NET` comes after `Java`. Order the rows of the table by language: .NET, Python, JavaScript, Java, Azure CLI, Rust, Shell.",
                "connect.md:21: `### Python (azure-keyvault)` comes after `### Rust`. Order the subsections by language: .NET, Python, JavaScript, Java, Azure CLI, Rust, Shell.",
            ]
        );
    }

    #[test]
    fn the_cases_by_client_section_follows_the_languages() {
        assert_eq!(
            findings(|pages| edit(pages, "clients.md", "## Cases by client", "## Matrix")),
            [
                "clients.md:1: The page has no `## Cases by client` section. Add it after `## Languages`, with the generated `coverage-matrix` block."
            ]
        );
        assert_eq!(
            findings(|pages| {
                edit(pages, "clients.md", "## Cases by client", "## Matrix");
                edit(
                    pages,
                    "clients.md",
                    "## Languages",
                    "## Cases by client\n\nThe matrix.\n\n## Languages",
                );
            }),
            [
                "clients.md:7: The section `## Cases by client` comes before `## Languages`. Move it after `## Languages` and any runs against Azure."
            ]
        );
    }

    #[test]
    fn the_root_page_refuses_a_before_you_start_section() {
        assert_eq!(
            findings(|pages| edit(
                pages,
                ROOT,
                "## How-to guides",
                "## Before you start\n\nText.\n\n## How-to guides"
            )),
            [
                "README.md:5: The root page can't have the section `## Before you start`. Move its content to the page that covers it, and keep only `## How-to guides`, `## Emulated scenarios`, `## Reference`."
            ]
        );
    }

    #[test]
    fn a_long_paragraph_is_reported_outside_lists_tables_and_generated_blocks() {
        let long = "word ".repeat(WORDS + 1);
        let allowed = format!(
            "- {long}\n\n| {long} |\n|---|\n\n<!-- table:start -->\n{long}\n<!-- table:end -->\n\n> {long}\n\n{}\n",
            "word ".repeat(WORDS)
        );

        assert_eq!(
            findings(|pages| edit(
                pages,
                "operations.md",
                "## {interface}",
                &format!("{allowed}\n{long}\n\n## {{interface}}")
            )),
            [
                "operations.md:20: The paragraph has 61 words, over the limit of 60. Split it, or turn it into a list or a table."
            ]
        );
    }
}
