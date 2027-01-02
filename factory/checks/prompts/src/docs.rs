//! Rules for the service documentation step: the page, its generated coverage matrix, its Portal
//! screenshots, the commands it shows, and its links, and the rules that compare the page's
//! demonstrations with what the accepted build printed when they were replayed.
//!
//! The coverage matrix is generated from the step's inputs by [`matrix`], never written by hand.
//! The service's tested-clients page, `clients.md` beside the root page, holds that exact text
//! between the [`START`] and [`END`] markers, and the output records its SHA-256.
use crate::{
    Defect, defect,
    digest::sha256,
    late::{commit_id, text_at},
    registry::Registry,
    scope::{items, text},
};
use azure_double_markdown::{anchors, between, decoded, headings, names, source_rows};
use azure_double_service_registry::coverage::{END as COUNTS_END, START as COUNTS_START};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

/// The line before the generated coverage matrix in a service's tested-clients page.
pub(crate) const START: &str = "<!-- coverage-matrix:start -->\n";
/// The line after the generated coverage matrix in a service's tested-clients page.
pub(crate) const END: &str = "<!-- coverage-matrix:end -->";
/// The page that lists every service.
pub(crate) const SERVICES: &str = "docs/services.md";
/// The page that holds the generated coverage table, which counts every pinned service's
/// operations.
pub(crate) const COUNTS: &str = "docs/api-coverage.md";

/// The inputs the step and the matrix read, in the order `--coverage-matrix` names them.
pub(crate) const INPUTS: [&str; 5] = [
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-the-fake",
    "run-acceptance",
];

/// Text safe inside one Markdown table cell.
fn cell(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

/// The directory that holds each service's folder. A service's root page is
/// `docs/services/<short>/README.md`, and the matrix's links must resolve from that folder.
const PAGES: &str = "docs/services";

/// The file name of a service's root page in its folder.
const ROOT_PAGE: &str = "README.md";

/// The file name of a service's tested-clients page, which holds the coverage matrix, in its
/// folder.
const CLIENTS_PAGE: &str = "clients.md";

/// The file name of a service's coverage page, which holds the generated operations
/// table, in its folder.
const OPERATIONS_PAGE: &str = "coverage.md";

/// The file name of a service's Connect a client guide, which holds each pinned client's
/// setting, in its folder.
const CONNECT_PAGE: &str = "connect.md";

/// The file name of a service's Differences from Azure page in its folder.
const DIFFERENCES_PAGE: &str = "differences.md";

/// The title of the root page's section that lists the service's how-to guides.
const GUIDES_HEADING: &str = "How-to guides";

/// The pages that the How-to guides table of the root page `page` at `doc` links, in row order:
/// the file name of each row's first link when it resolves to a Markdown page in the same folder,
/// such as `seed.md` or `./seed.md`.
fn guide_order(doc: &str, page: &str) -> Vec<String> {
    let mut sections = headings(page);
    sections.sort_by_key(|heading| heading.line);
    let Some(at) = sections
        .iter()
        .position(|heading| heading.level == 2 && heading.title == GUIDES_HEADING)
    else {
        return Vec::new();
    };
    let start = sections[at].line;
    let end = sections[at + 1..]
        .iter()
        .find(|heading| heading.level <= 2)
        .map_or(usize::MAX, |heading| heading.line);
    let folder = directory(doc);
    source_rows(page)
        .into_iter()
        .filter(|row| !row.is_header && row.line > start && row.line < end)
        .filter_map(|row| {
            row.cells
                .iter()
                .find_map(|cell| links(cell).into_iter().next())
        })
        .filter(|link| !external(&link.target))
        .filter_map(|link| {
            let path = resolve(folder, &link.target)?;
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
            (dir == folder && markdown_page(name)).then(|| name.to_owned())
        })
        .collect()
}
/// Whether the file `name` is a Markdown page.
fn markdown_page(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// Every page the docs step wrote, each with its repository-relative path and text, or `None`
/// when the page `doc` can't be read. For a service's root page, that is the root page, then the
/// pages its How-to guides table links in row order, then the folder's other Markdown pages by
/// name; for any other page, the page alone. Demonstrations run in this order.
pub(crate) fn folder(root: &Path, doc: &str) -> Option<Vec<(String, String)>> {
    let page = read(root, doc)?;
    let mut names = Vec::new();
    if root_page(doc).is_some() {
        names = guide_order(doc, &page);
        let mut others: Vec<String> = fs::read_dir(root.join(directory(doc)))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| markdown_page(name))
            .collect();
        others.sort();
        names.extend(others);
    }
    let mut pages = vec![(doc.to_owned(), page)];
    for name in names {
        let path = beside(doc, &name);
        if pages.iter().any(|(seen, _)| *seen == path) {
            continue;
        }
        if let Some(text) = read(root, &path) {
            pages.push((path, text));
        }
    }
    Some(pages)
}

/// The demonstrations of `pages`, in the order [`folder`] gives the pages, then in page order.
pub(crate) fn folder_demonstrations(pages: &[(String, String)]) -> Vec<Demonstration> {
    pages
        .iter()
        .flat_map(|(_, text)| demonstrations(text))
        .collect()
}

/// The text of `pages`, one after another, with a blank line between each.
fn joined(pages: &[(String, String)]) -> String {
    pages
        .iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The repository-relative path of the page `name` in the folder of the page `doc`.
fn beside(doc: &str, name: &str) -> String {
    let folder = directory(doc);
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The path of the page `name` in the folder of the page `doc`, with its text, which is empty when
/// the page doesn't exist.
fn sibling(root: &Path, doc: &str, name: &str) -> (String, String) {
    let path = beside(doc, name);
    let text = read(root, &path).unwrap_or_default();
    (path, text)
}

/// The step contract from which select-scope passes the content wording rules in the text the
/// matrix copies from its output.
pub(crate) const MATRIX_WORDING: u8 = 56;

/// Text copied from a step output into one matrix cell. The outputs link repository files from
/// the repository root, so each such link is rewritten to resolve from a folder in [`PAGES`].
fn copied(value: &str) -> String {
    cell(&from_pages(value))
}

/// `text` with the target of each inline link or image that names a repository file rewritten
/// from the repository root to a service's folder in [`PAGES`]. An absolute URL, a `#anchor`, and a target that
/// climbs out of the repository stay as they are.
fn from_pages(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let (head, tail) = rest.split_at(at + 2);
        out.push_str(head);
        let end = tail.find([')', ' ', '\n']).unwrap_or(tail.len());
        out.push_str(&page_relative(&tail[..end]));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// A repository-root `target` as a path from a service's folder in [`PAGES`], keeping its
/// fragment. The path is the same from every service's folder: it reaches another file under
/// [`PAGES`] through `../`, including a file in the service's own folder.
fn page_relative(target: &str) -> String {
    if target.is_empty() || target.starts_with('#') || external(target) {
        return target.to_owned();
    }
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| (path, Some(fragment)));
    let Some(path) = resolve("", path.trim_start_matches('/')).filter(|path| !path.is_empty())
    else {
        return target.to_owned();
    };
    let page: Vec<&str> = PAGES.split('/').collect();
    let parts: Vec<&str> = path.split('/').collect();
    let shared = page
        .iter()
        .zip(&parts[..parts.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    // One more step up leaves the service's own folder.
    let mut relative = "../".repeat(page.len() - shared + 1);
    relative.push_str(&parts[shared..].join("/"));
    if let Some(fragment) = fragment {
        relative.push('#');
        relative.push_str(fragment);
    }
    relative
}

/// The link a matrix row ends its evidence cell with when the detailed evidence table under the
/// page's `Coverage details` heading has a row for it.
const DETAILS_LINK: &str = "[Details](#coverage-details)";

/// The name a matrix row goes by in `details`: its first cell without the code marks around it.
fn row_key(behavior: &str) -> &str {
    behavior
        .strip_prefix('`')
        .and_then(|inner| inner.strip_suffix('`'))
        .filter(|inner| !inner.contains('`'))
        .unwrap_or(behavior)
}

/// The coverage matrix: one row per build scenario, Supported or Not implemented with the build's
/// reason, then one Unsupported row per in-scope item the scenarios don't cover and per experience
/// the scope doesn't emulate, with its sources, then one Provided by row per scope operation
/// another service answers, under the display name `registry` gives it, linking its page.
///
/// Each row that `details` names, by its first cell without code marks, ends its evidence cell
/// with [`DETAILS_LINK`].
///
/// From contract 16, when a scope operation speaks a protocol other than HTTP, `by_protocol` is
/// set and the rows are organized by protocol:
/// one table per protocol, in name order, each after a line that names it, then one for rows no
/// scope operation ties to a protocol. A row whose operations speak more than one protocol
/// appears in the table of each. A matrix for HTTP alone, or one for a run that started under
/// contract 15 or earlier, is one table without that line.
///
/// A provider the registry doesn't list is a `provider-unregistered` defect; its row names the
/// provider as given, without a link. A name in `details` that no row has is a
/// `details-row-unknown` defect.
pub(crate) fn matrix(
    registry: &Registry,
    [scope, discovery, scenarios, build, acceptance]: [&Value; 5],
    details: &[String],
    by_protocol: bool,
) -> (String, Vec<Defect>) {
    let (rows, mut defects) = rows(registry, [scope, discovery, scenarios, build, acceptance]);
    let mut lines = Vec::new();
    for (protocols, behavior, status, evidence) in &rows {
        let link = if details.iter().any(|name| name == row_key(behavior)) {
            format!(" {DETAILS_LINK}")
        } else {
            String::new()
        };
        lines.push((
            protocols.clone(),
            row_line(behavior, status, &format!("{evidence}{link}")),
        ));
    }
    for name in details {
        if !rows
            .iter()
            .any(|(_, behavior, _, _)| row_key(behavior) == name)
        {
            defects.push(defect("details-row-unknown", name.as_str()));
        }
    }
    (tables(scope, lines, by_protocol), defects)
}

/// The status cell of a row for behavior the double doesn't offer.
const UNSUPPORTED: &str = "Unsupported";

fn row_line(behavior: &str, status: &str, evidence: &str) -> String {
    format!("| {behavior} | {status} | {evidence} |\n")
}

/// A matrix row: the protocols its operations speak, then its behavior, status, and evidence or
/// reason cells.
type Row = (BTreeSet<String>, String, String, String);

/// The matrix's rows, in the order [`matrix`] gives them, and the providers the registry doesn't
/// list.
fn rows(
    registry: &Registry,
    [scope, discovery, scenarios, build, acceptance]: [&Value; 5],
) -> (Vec<Row>, Vec<Defect>) {
    let cases: BTreeMap<&str, &Value> = items(scenarios, "scenarios")
        .iter()
        .map(|entry| (text(&entry["case"], "id"), entry))
        .collect();
    let mut results = BTreeMap::new();
    for entry in items(acceptance, "scenarios") {
        results
            .entry(text(entry, "id"))
            .and_modify(|result| *result = None)
            .or_insert(Some(entry));
    }
    let mut rows = Vec::new();
    for entry in items(build, "scenarios") {
        let id = text(entry, "id");
        let scenario = cases.get(id);
        let spoken = spoken(
            registry,
            scope,
            discovery,
            scenario.map_or(&[][..], |scenario| items(scenario, "covers")),
        );
        if text(entry, "status") == "implemented" {
            let required = scenario.is_some_and(|entry| entry["required"].as_bool() == Some(true));
            let need = if required { "Required" } else { "Optional" };
            let client = scenario
                .filter(|entry| entry["locked"].as_bool() == Some(true))
                .map(|entry| &entry["case"]["client"]);
            let acceptance = match results.get(id) {
                Some(Some(result)) => acceptance_evidence(result, client),
                Some(None) => "ambiguous result".to_owned(),
                None => "not run".to_owned(),
            };
            let evidence = cell(&format!("{need}. Acceptance: {acceptance}."));
            rows.push((spoken, format!("`{id}`"), "Supported".to_owned(), evidence));
        } else {
            let reason = copied(text(entry, "reason"));
            rows.push((
                spoken,
                format!("`{id}`"),
                "Not implemented".to_owned(),
                reason,
            ));
        }
    }
    for (behavior, why) in unsupported(scope, scenarios) {
        let named = [Value::String(behavior.clone())];
        rows.push((
            spoken(registry, scope, discovery, &named),
            behavior,
            UNSUPPORTED.to_owned(),
            why,
        ));
    }
    let mut defects = Vec::new();
    for (operation, protocol, given) in provided(registry, scope, discovery) {
        let (status, service) = provider_cell(registry, &given).unwrap_or_else(|| {
            defects.push(defect(
                "provider-unregistered",
                format!("{operation}: {given}"),
            ));
            (format!("Provided by {given}"), given.clone())
        });
        rows.push((
            BTreeSet::from([protocol]),
            format!("`{operation}`"),
            status,
            format!("{service} serves this operation; this service's build doesn't implement it."),
        ));
    }
    (rows, defects)
}

/// The header of each matrix table.
const HEADER: &str = "| Behavior | Status | Evidence or reason |\n|---|---|---|\n";

/// The protocols of the scope operations `names` names, or none when it names none. A name this
/// service answers stays this service's, as the scenarios check holds, so an operation another
/// service provides under the same name in another protocol doesn't add its protocol.
fn spoken(
    registry: &Registry,
    scope: &Value,
    discovery: &Value,
    names: &[Value],
) -> BTreeSet<String> {
    let operations = items(scope, "operations");
    let mut protocols = BTreeSet::new();
    for given in names.iter().filter_map(Value::as_str) {
        let matching: Vec<&Value> = operations
            .iter()
            .filter(|operation| {
                let name = text(operation, "name");
                given == name || given.trim_matches('`') == name || cell(name) == given
            })
            .collect();
        let answered: Vec<&Value> = matching
            .iter()
            .copied()
            .filter(|operation| {
                crate::external::provider(operation, Some(discovery), registry).is_none()
            })
            .collect();
        let chosen = if answered.is_empty() {
            matching
        } else {
            answered
        };
        protocols.extend(
            chosen
                .into_iter()
                .map(|operation| crate::scope::protocol(operation).to_owned()),
        );
    }
    protocols
}

/// The matrix from its `(protocols, row)` pairs: one table when `by_protocol` is unset or every
/// scope operation speaks HTTP, otherwise one table per protocol after a line that names it, holding each row whose
/// operations speak it, and last the rows no scope operation ties to a protocol.
fn tables(scope: &Value, rows: Vec<(BTreeSet<String>, String)>, by_protocol: bool) -> String {
    let mut out = String::from(HEADER);
    let only_http = items(scope, "operations")
        .iter()
        .all(|operation| crate::scope::protocol(operation) == "http");
    if !by_protocol || only_http {
        for (_, row) in rows {
            out.push_str(&row);
        }
        return out;
    }
    let mut groups: BTreeMap<(bool, String), String> = BTreeMap::new();
    for (protocols, row) in rows {
        if protocols.is_empty() {
            groups
                .entry((true, String::new()))
                .or_default()
                .push_str(&row);
        }
        for protocol in protocols {
            groups.entry((false, protocol)).or_default().push_str(&row);
        }
    }
    out.clear();
    for ((untied, protocol), body) in groups {
        if !out.is_empty() {
            out.push('\n');
        }
        if untied {
            out.push_str("Not tied to one protocol:\n\n");
        } else {
            let _ = write!(out, "Over `{protocol}`:\n\n");
        }
        out.push_str(HEADER);
        out.push_str(&body);
    }
    out
}

/// Credits the locked case's client release and the runner that ran it, only if that pinned runner
/// carries the exact release. The runner's other packages are listed apart as suite dependencies,
/// so a row never credits a client the case didn't run with.
fn acceptance_evidence(result: &Value, client: Option<&Value>) -> String {
    let outcome = text(result, "outcome");
    let runner = &result["runner"];
    let name = text(runner, "name").trim();
    let image = text(runner, "image");
    let digest = image.strip_prefix("sha256:").unwrap_or(image);
    if outcome == "passed"
        && result.get("excluded").is_none()
        && !name.is_empty()
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && let Some(versions) = runner["versions"].as_object()
        && let Some(client) = client
        && let Some(package) = client["name"].as_str()
        && let Some(version) = client["version"].as_str()
        && !package.trim().is_empty()
        && !version.trim().is_empty()
        && versions.get(package).and_then(Value::as_str) == Some(version)
        && let Some(dependencies) = versions
            .iter()
            .filter(|(other, _)| other.as_str() != package)
            .map(|(package, version)| {
                let version = version.as_str()?;
                (!package.trim().is_empty() && !version.trim().is_empty())
                    .then(|| format!("{package} {version}"))
            })
            .collect::<Option<Vec<_>>>()
    {
        let mut evidence = format!("passed with {package} {version} on runner {name}");
        if !dependencies.is_empty() {
            let _ = write!(
                evidence,
                "; suite dependencies: {}",
                dependencies.join(", ")
            );
        }
        return evidence;
    }
    outcome.to_owned()
}

/// The status cell of a Provided by row for the provider `given`,
/// `Provided by [Name](../short/README.md)`, and the provider's display name, or `None` when the registry doesn't list it.
fn provider_cell(registry: &Registry, given: &str) -> Option<(String, String)> {
    let short = registry.resolve(given)?;
    let name = cell(registry.name(short)?);
    Some((
        format!("Provided by [{name}](../{short}/{ROOT_PAGE})"),
        name,
    ))
}

/// The operations another service provides, as (operation, protocol, service): each scope operation
/// that discovery records under `external_operations` or `dependencies`, named by the registered
/// service it and the scope's `provided_by` agree on, or else as discovery gives it, then each
/// operation discovery records there that no scope operation matches.
fn provided(
    registry: &Registry,
    scope: &Value,
    discovery: &Value,
) -> Vec<(String, String, String)> {
    let operations = items(scope, "operations");
    let recorded: Vec<&Value> = ["external_operations", "dependencies"]
        .into_iter()
        .flat_map(|list| items(discovery, list))
        .collect();
    let mut rows: Vec<(String, String, String)> = operations
        .iter()
        .filter_map(|operation| {
            let entry = crate::external::entry(operation, discovery)?;
            let service = crate::external::provider(operation, Some(discovery), registry)
                .unwrap_or_else(|| text(entry, "provided_by").trim());
            Some((
                cell(text(operation, "name")),
                crate::scope::protocol(operation).to_owned(),
                cell(service),
            ))
        })
        .collect();
    for entry in recorded {
        // Join in the direction `external::provider` does, so a scope operation that names its
        // method and path only in its name still claims its entry.
        let entries = std::slice::from_ref(entry);
        if !operations
            .iter()
            .any(|operation| crate::scope::matching(operation, entries, "name").is_some())
        {
            rows.push((
                cell(text(entry, "name")),
                crate::scope::protocol(entry).to_owned(),
                cell(text(entry, "provided_by").trim()),
            ));
        }
    }
    rows
}

/// A reason cell for `reason` with the sources of `entry`.
fn sourced(reason: &str, entry: &Value) -> String {
    copied(&format!("{reason} Sources: {}", joined_sources(entry)))
}

fn joined_sources(entry: &Value) -> String {
    items(entry, "sources")
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The behavior and reason cells of the Unsupported row for an experience the scope doesn't
/// emulate.
fn experience_cells(experience: &Value) -> (String, String) {
    (
        copied(text(experience, "experience")),
        sourced(text(experience, "tradeoffs"), experience),
    )
}

/// The matrix's Unsupported rows as (behavior, reason with sources) cells: each in-scope item
/// the scenarios mark `unsupported`, then each experience the scope doesn't emulate that isn't
/// already listed.
fn unsupported(scope: &Value, scenarios: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = items(scenarios, "unsupported")
        .iter()
        .map(|entry| {
            (
                copied(text(entry, "item")),
                sourced(text(entry, "reason"), entry),
            )
        })
        .collect();
    for experience in items(scope, "experiences") {
        if text(experience, "choice") != "not-emulated" {
            continue;
        }
        let (behavior, why) = experience_cells(experience);
        if !rows.iter().any(|(listed, _)| *listed == behavior) {
            rows.push((behavior, why));
        }
    }
    rows
}

/// The content wording rules that the text the matrix copies from `scope` breaks: each
/// experience the double doesn't emulate, with its tradeoffs and sources. A docs attempt can't
/// change that text, so select-scope fixes it.
///
/// Each field is read alone, so a finding names it, and then in its matrix row, which is the line
/// the content lint reads.
pub(crate) fn wording(scope: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    for (index, experience) in items(scope, "experiences").iter().enumerate() {
        if text(experience, "choice") != "not-emulated" {
            continue;
        }
        let sources = joined_sources(experience);
        let mut named = Vec::new();
        for (field, value) in [
            ("experience", text(experience, "experience")),
            ("tradeoffs", text(experience, "tradeoffs")),
            ("sources", &sources),
        ] {
            for finding in azure_double_markdown::wording::check(&copied(value)) {
                defects.push(defect(
                    "matrix-wording",
                    format!("experiences[{index}].{field}: {finding}"),
                ));
                named.push(finding);
            }
        }
        let (behavior, why) = experience_cells(experience);
        let row = row_line(&behavior, UNSUPPORTED, &why);
        for finding in azure_double_markdown::wording::check(row.trim_end()) {
            if !named.contains(&finding) {
                defects.push(defect(
                    "matrix-wording",
                    format!("experiences[{index}] matrix row: {finding}"),
                ));
            }
        }
    }
    defects
}

/// One Markdown link or image in a page.
pub(crate) struct Link {
    pub(crate) image: bool,
    pub(crate) text: String,
    pub(crate) target: String,
}

/// The inline links and images in `page`, in order.
fn links(page: &str) -> Vec<Link> {
    let mut found = Vec::new();
    let mut rest = page;
    let mut offset = 0;
    while let Some(open) = rest.find('[') {
        let start = offset + open;
        let after = &page[start + 1..];
        let Some(close) = after.find(']') else { break };
        let label = &after[..close];
        let tail = &after[close + 1..];
        if !label.contains(['[', '\n'])
            && let Some(inner) = tail.strip_prefix('(')
            && let Some(end) = inner.find(')')
        {
            let target = inner[..end].split_whitespace().next().unwrap_or_default();
            found.push(Link {
                image: page[..start].ends_with('!'),
                text: label.to_owned(),
                target: target.to_owned(),
            });
        }
        offset = start + 1;
        rest = &page[offset..];
    }
    found
}

pub(crate) fn external(target: &str) -> bool {
    target.contains("://") || target.starts_with("mailto:")
}

/// `target` resolved from the directory `base` (both repository-relative, `/`-separated) without
/// its fragment, or `None` when it climbs out of the repository.
pub(crate) fn resolve(base: &str, target: &str) -> Option<String> {
    let path = target.split('#').next().unwrap_or_default();
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// The directory part of a repository-relative path.
pub(crate) fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// A file's text with Windows line endings made `\n`, or `None` when it can't be read.
pub(crate) fn read(root: &Path, path: &str) -> Option<String> {
    fs::read_to_string(root.join(path))
        .ok()
        .map(|text| text.replace("\r\n", "\n"))
}

/// Whether any of `pages`, each a path, its worktree text, and the start marker of its generated
/// table, holds that table: at HEAD when the check is `committed`, or else in the worktree, or at
/// the `build` commit.
fn holds_tables(root: &Path, pages: &[(&str, &str, &str)], committed: bool, build: &str) -> bool {
    pages.iter().any(|&(path, worktree, start)| {
        let checked = if committed {
            held(root, "HEAD", path, start)
        } else {
            worktree.contains(start)
        };
        checked || (commit_id(build) && held(root, build, path, start))
    })
}

/// Checks the docs step's output against the repository that holds `workflow` and the step's
/// inputs, which `input` finds by name. The matrix is regenerated in the layout of `contract`.
/// `tasks` holds the `place` where `cargo xtask coverage` runs and, with `lint`, so does
/// `cargo xtask lint-content`; a draft check passes `None` and runs neither.
pub(crate) fn check<'v>(
    registry: &Registry,
    docs: &Value,
    workflow: &Path,
    contract: u8,
    input: impl Fn(&str) -> Option<&'v Value>,
    tasks: Option<(crate::operations::Place, bool)>,
) -> Vec<Defect> {
    let root = &crate::workflow::root(workflow);

    let inputs = INPUTS.map(input);
    let mut defects = Vec::new();
    let doc = text(docs, "doc");
    let Some(pages) = folder(root, doc) else {
        defects.push(defect("doc-missing", doc));
        return defects;
    };
    let page = pages[0].1.clone();
    let written = joined(&pages);
    let page_links = links(&written);
    let connect = beside(doc, CONNECT_PAGE);
    let connect = pages
        .iter()
        .find(|(path, _)| *path == connect)
        .map_or("", |(_, text)| text.as_str());
    let (clients_path, clients) = sibling(root, doc, CLIENTS_PAGE);
    let (reference_path, reference) = sibling(root, doc, OPERATIONS_PAGE);
    match inputs {
        [
            Some(scope),
            Some(discovery),
            Some(scenarios),
            Some(build),
            Some(acceptance),
        ] => {
            let inputs = [scope, discovery, scenarios, build, acceptance];
            let details: Vec<String> = items(docs, "details")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let (generated, unregistered) = matrix(registry, inputs, &details, contract >= 16);
            defects.extend(unregistered);
            defects.extend(coverage(
                registry,
                docs,
                &clients_path,
                &clients,
                &generated,
                inputs,
            ));
            let pinned = root_page(doc).is_some_and(|short| registry.pinned(short));
            defects.extend(scope_rules(&written, connect, scope, discovery, pinned));
            let (_, different) = sibling(root, doc, DIFFERENCES_PAGE);
            defects.extend(differences(
                &different,
                &generated,
                &recorded([scope, discovery]),
            ));
            defects.extend(commands(docs, &written, scope, root));
            if contract >= crate::guides::FROM {
                defects.extend(crate::guides::check(
                    registry,
                    root,
                    doc,
                    &written,
                    &page_links,
                    scope,
                    build,
                ));
            }
        }
        _ => {
            for (name, given) in INPUTS.iter().zip(inputs) {
                if given.is_none() {
                    defects.push(defect("input-missing", *name));
                }
            }
        }
    }
    defects.extend(screenshots(docs, root, doc, &page_links, inputs[0]));
    defects.extend(link_rules(docs, root, doc, &page_links, registry));
    let services = read(root, SERVICES).unwrap_or_default();
    if let Some((place, lint)) = tasks {
        let build = inputs[3].map_or("", |build| text(build, "commit"));
        let committed = lint && place == crate::operations::Place::Image;
        let counts = read(root, COUNTS).unwrap_or_default();
        // The root page and the services page held the tables before each moved to its own page.
        let pages = [
            (
                reference_path.as_str(),
                reference.as_str(),
                crate::operations::START,
            ),
            (COUNTS, counts.as_str(), COUNTS_START),
            (doc, page.as_str(), crate::operations::START),
            (SERVICES, services.as_str(), COUNTS_START),
        ];
        let tables = holds_tables(root, &pages, committed, build);
        defects.extend(crate::operations::page(root, tables, place, lint));
    }
    if !links(&without_counts(&services))
        .iter()
        .any(|link| resolve("docs", &link.target).as_deref() == Some(doc))
    {
        defects.push(defect("services-unlinked", doc));
    }
    defects
}

/// Whether the file at `path` holds `marker` at `commit`. The coverage task runs when the tree it
/// reads has a table: the committed `HEAD` in the build image from contract 14, else the worktree.
/// It also runs when the build's commit, where this step started, has one, so an edit that removes
/// a table doesn't also remove its check. A commit the repository doesn't hold has nothing to read:
/// the build's own check requires the build's commit, and the content lint fails without a `HEAD`.
fn held(root: &Path, commit: &str, path: &str, marker: &str) -> bool {
    text_at(root, commit, path)
        .ok()
        .flatten()
        .is_some_and(|text| text.contains(marker))
}

/// The text around the coverage table in `services`, the page that holds it, with the markers, or
/// `None` when the page doesn't hold exactly one start marker with exactly one end marker after it.
pub(crate) fn around_counts(services: &str) -> Option<(&str, &str)> {
    let [before, _, after] = between(services, COUNTS_START, COUNTS_END)?;
    let once = |marker: &str| services.matches(marker).count() == 1;
    (once(COUNTS_START) && once(COUNTS_END)).then_some((before, after))
}

/// The services page without the coverage table that `cargo xtask coverage` writes, whose rows
/// link every pinned service's page whether or not the catalog has a row for the service. A page
/// without both markers comes back unchanged, and `cargo xtask coverage --check` rejects it.
fn without_counts(services: &str) -> String {
    between(services, COUNTS_START, COUNTS_END).map_or_else(
        || services.to_owned(),
        |[before, _, after]| format!("{before}{after}"),
    )
}

/// The matrix of the tested-clients page `page`, at `path`, is the generated one, its hash is
/// recorded, and each scenario and unsupported experience has its row.
fn coverage(
    registry: &Registry,
    docs: &Value,
    path: &str,
    page: &str,
    generated: &str,
    [scope, discovery, scenarios, build, _]: [&Value; 5],
) -> Vec<Defect> {
    let mut defects = Vec::new();
    if text(docs, "matrix_sha256") != sha256(generated.as_bytes()) {
        defects.push(defect(
            "matrix-hash",
            "matrix_sha256 is the SHA-256 of the generated coverage matrix",
        ));
    }
    let block = page
        .split_once(START)
        .and_then(|(_, after)| after.split_once(END))
        .map(|(block, _)| block);
    let Some(block) = block else {
        defects.push(defect("matrix-missing", path));
        return defects;
    };
    if block != generated {
        defects.push(defect(
            "matrix-stale",
            "the tested-clients page's coverage matrix differs from `prompts --coverage-matrix` output",
        ));
    }
    // A provider row can share a scenario's label, so a scenario's row is the one with its ID
    // and its status together, not the first with its ID.
    let row = |id: &str, status: &str, reason: Option<&str>| {
        let prefix = format!("| `{id}` | {status} |");
        block.lines().any(|line| {
            line.starts_with(&prefix) && reason.is_none_or(|reason| line.contains(reason))
        })
    };
    for entry in items(build, "scenarios") {
        let id = text(entry, "id");
        if text(entry, "status") == "implemented" {
            if !row(id, "Supported", None) {
                defects.push(defect("matrix-missing-scenario", id));
            }
        } else if !row(id, "Not implemented", Some(&cell(text(entry, "reason")))) {
            defects.push(defect("matrix-missing-reason", id));
        }
    }
    for (behavior, _) in unsupported(scope, scenarios) {
        if !block
            .lines()
            .any(|line| line.starts_with(&format!("| {behavior} | Unsupported |")))
        {
            defects.push(defect("matrix-missing-unsupported", behavior));
        }
    }
    for (operation, _, given) in provided(registry, scope, discovery) {
        let status = provider_cell(registry, &given)
            .map_or_else(|| format!("Provided by {given}"), |(status, _)| status);
        let start = format!("| `{operation}` | {status} |");
        if !block.lines().any(|line| line.starts_with(&start)) {
            defects.push(defect("matrix-missing-provided", &operation));
        }
    }
    defects
}

/// The first cell of each matrix row that is Unsupported or Not implemented.
fn difference_rows(generated: &str) -> Vec<String> {
    generated
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("| ")?;
            let mut at = 0;
            let end = loop {
                let found = at + rest[at..].find(" | ")?;
                if !rest[..found].ends_with('\\') {
                    break found;
                }
                at = found + 1;
            };
            let status = &rest[end + 3..];
            (status.starts_with("Unsupported |") || status.starts_with("Not implemented |"))
                .then(|| rest[..end].replace("\\|", "|"))
        })
        .collect()
}

/// A link target without its fragment.
fn unfragmented(target: &str) -> &str {
    target.split('#').next().unwrap_or_default()
}

/// Every https URL written in a string of `outputs`, without its fragment.
fn recorded(outputs: [&Value; 2]) -> Vec<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::String(text) => found.extend(
                text.split_whitespace()
                    .filter(|token| token.starts_with("https://"))
                    .map(|token| {
                        unfragmented(token.trim_end_matches(['.', ',', ';', ':', ')', '"', '\'']))
                            .to_owned()
                    }),
            ),
            Value::Array(values) => values.iter().for_each(|value| walk(value, found)),
            Value::Object(fields) => fields.values().for_each(|value| walk(value, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for output in outputs {
        walk(output, &mut found);
    }
    found
}

/// The items of the Differences from Azure page `page`: each body row of its tables and each
/// item of its lists.
fn difference_items(page: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut header = true;
    for line in page.lines().map(str::trim) {
        if !line.starts_with('|') {
            header = true;
            if let Some(item) = line.strip_prefix("- ") {
                items.push(item);
            }
        } else if header {
            header = false;
        } else if !line.starts_with("|-") && !line.starts_with("|:") {
            items.push(line);
        }
    }
    items
}

/// The Differences from Azure page names each Unsupported and Not implemented row of the
/// generated matrix, and each row of its table, or item of its list, names such a row or links a
/// source in `recorded`.
fn differences(page: &str, generated: &str, recorded: &[String]) -> Vec<Defect> {
    let mut defects = Vec::new();
    let section = difference_items(page);
    let rows = difference_rows(generated);
    for row in &rows {
        if !section.iter().any(|item| item.contains(row.as_str())) {
            defects.push(defect("difference-missing", row.trim_matches('`')));
        }
    }
    for item in section {
        let names_row = rows.iter().any(|row| item.contains(row.as_str()));
        if names_row {
            continue;
        }
        let targets: Vec<String> = links(item)
            .into_iter()
            .map(|link| link.target)
            .filter(|target| target.starts_with("https://"))
            .collect();
        if targets.is_empty() {
            defects.push(defect("difference-unsourced", item));
        } else if !targets
            .iter()
            .any(|target| recorded.iter().any(|url| url == unfragmented(target)))
        {
            defects.push(defect("difference-source-unrecorded", item));
        }
    }
    defects
}

/// The commit and file of a link to the REST specifications pinned to a commit, without the
/// line fragment, the query, or a note after a space.
fn specification(target: &str) -> Option<(&str, &str)> {
    target
        .strip_prefix("https://github.com/Azure/azure-rest-api-specs/blob/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(commit, path)| {
            (
                commit,
                path.split(['#', '?', ' ']).next().unwrap_or_default(),
            )
        })
        .filter(|(commit, path)| {
            commit.len() == 40
                && commit
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && !path.is_empty()
        })
}

/// The pages, `page`, link each operation to Microsoft Learn or to the REST specification file at
/// the commit the scope's `source.location` pins for it, on any page, and the Connect a client
/// guide, `connect`, names each pinned client with its version beside a link to the client's
/// documentation for the setting that reaches the emulator. When discovery lists the client's
/// `documentation`, that link is one of them.
///
/// With `generated`, `cargo xtask coverage` writes the page's operations table, which links each
/// operation at the commit the service registry pins. The scope can lack that commit or differ
/// from it, so only the links outside the table must match the scope's. A link in the table
/// documents an operation when it matches. An older scope can name an operation by its method and
/// path, so a row also names the operation whose full route it stands for. Without `generated`, a
/// person wrote every row, so every link must match.
fn scope_rules(
    page: &str,
    connect: &str,
    scope: &Value,
    discovery: &Value,
    generated: bool,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let external_links = |line: &str| -> Vec<String> {
        links(line)
            .into_iter()
            .map(|link| link.target)
            .filter(|target| target.starts_with("https://"))
            .collect()
    };
    let naming = |part: &str, name: &str| -> Vec<String> {
        part.lines()
            .filter(|line| line.contains(name))
            .flat_map(external_links)
            .collect()
    };
    let written = if generated {
        crate::operations::around_table(page)
    } else {
        [page, ""]
    };
    let rows = if generated {
        crate::operations::rows(page)
    } else {
        Vec::new()
    };
    for operation in items(scope, "operations") {
        let name = text(operation, "name");
        let mut targets = naming(page, name);
        targets.extend(
            rows.iter()
                .filter(|(_, route)| route == name)
                .flat_map(|(row, _)| external_links(row)),
        );
        let pinned = specification(text(&operation["source"], "location"));
        let mismatched = written
            .iter()
            .flat_map(|part| naming(part, name))
            .any(|target| specification(&target).is_some_and(|spec| Some(spec) != pinned));
        let accepted = targets.iter().any(|target| {
            target.starts_with("https://learn.microsoft.com/")
                || specification(target).is_some_and(|spec| Some(spec) == pinned)
        });
        if targets.is_empty() {
            defects.push(defect("operation-undocumented", name));
        } else if mismatched {
            defects.push(defect("operation-spec-mismatch", name));
        } else if !accepted {
            defects.push(defect("operation-link-unaccepted", name));
        }
    }
    for client in items(scope, "clients") {
        let package = text(client, "package");
        let version = text(client, "version");
        let named: Vec<&str> = connect
            .lines()
            .filter(|line| names_client(line, client))
            .collect();
        let documented: Option<Vec<&str>> = items(discovery, "clients")
            .iter()
            .find(|entry| {
                text(&entry["client"], "package") == package
                    && text(&entry["client"], "version") == version
            })
            .and_then(|entry| entry["documentation"].as_array())
            .map(|sources| {
                sources
                    .iter()
                    .map(|source| unfragmented(text(source, "location")))
                    .collect()
            });
        let targets: Vec<String> = named.iter().flat_map(|line| external_links(line)).collect();
        if named.is_empty() {
            defects.push(defect("client-undocumented", package));
        } else if targets.is_empty() {
            defects.push(defect("client-setting-unsourced", package));
        } else if documented.is_some_and(|documented| {
            !targets
                .iter()
                .any(|target| documented.contains(&unfragmented(target)))
        }) {
            defects.push(defect("client-setting-unrecorded", package));
        }
    }
    defects
}

/// Whether line names the pinned client: its package and its version.
pub(crate) fn names_client(line: &str, client: &Value) -> bool {
    line.contains(text(client, "package")) && line.contains(text(client, "version"))
}

/// Each listed screenshot is a PNG with its recorded checksum, shown in the page with its alt
/// text, which says the values it shows are fictional; each Portal page the scope lists has both themes, and no other page is captured; and
/// the page shows no image the output doesn't list, wherever it comes from. A scope from before
/// contract 4 lists no pages, so only the pages the output records need both themes.
fn screenshots(
    docs: &Value,
    root: &Path,
    doc: &str,
    page_links: &[Link],
    scope: Option<&Value>,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let portal_pages: Option<Vec<&str>> = scope
        .and_then(|scope| scope.get("portal_pages"))
        .and_then(Value::as_array)
        .map(|pages| pages.iter().filter_map(Value::as_str).collect());
    if !docs["screenshots"].is_array() {
        for page in portal_pages.iter().flatten() {
            defects.push(defect("screenshots-missing", *page));
        }
    }
    let base = directory(doc);
    let folder = format!("{base}/images/");
    let shown: Vec<(String, &str)> = page_links
        .iter()
        .filter(|link| link.image)
        .map(|link| {
            let target = if external(&link.target) {
                None
            } else {
                resolve(base, &link.target)
            };
            (
                target.unwrap_or_else(|| link.target.clone()),
                link.text.as_str(),
            )
        })
        .collect();
    let listed = items(docs, "screenshots");
    let mut themes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    if docs["screenshots"].is_array() {
        for page in portal_pages.iter().flatten() {
            themes.entry(page).or_default();
        }
    }
    let mut unlisted = BTreeSet::new();
    for shot in listed {
        let path = text(shot, "path");
        let page = text(shot, "page");
        if portal_pages
            .as_ref()
            .is_some_and(|pages| !pages.contains(&page))
        {
            unlisted.insert(page);
        }
        themes.entry(page).or_default().insert(text(shot, "theme"));
        if !path.starts_with(&folder) {
            defects.push(defect("image-outside", path));
        }
        match fs::read(root.join(path)) {
            Err(_) => defects.push(defect("image-missing", path)),
            Ok(bytes) => {
                if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    defects.push(defect("image-not-png", path));
                }
                if sha256(&bytes) != text(shot, "sha256") {
                    defects.push(defect("image-checksum", path));
                }
            }
        }
        let alt = text(shot, "alt").trim();
        if alt.is_empty()
            || !shown
                .iter()
                .any(|(target, text)| target == path && text.trim() == alt)
        {
            defects.push(defect("image-alt-missing", path));
        }
        if !alt.is_empty()
            && !alt
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.eq_ignore_ascii_case("fictional"))
        {
            defects.push(defect("image-alt-not-fictional", path));
        }
    }
    for page in unlisted {
        defects.push(defect("portal-page-unlisted", page));
    }
    for (page, seen) in themes {
        for theme in ["light", "dark"] {
            if !seen.contains(theme) {
                defects.push(defect("theme-missing", format!("{page}: {theme}")));
            }
        }
    }
    let recorded: BTreeSet<&str> = listed.iter().map(|shot| text(shot, "path")).collect();
    for (target, _) in &shown {
        if !recorded.contains(target.as_str()) {
            defects.push(defect("image-unlisted", target.clone()));
        }
    }
    defects
}

/// The text of each fenced `console` block in `page`, ending with a newline. A fence indented
/// to sit in a list item counts too, and its lines lose that indentation, as Markdown shows them.
fn console_blocks(page: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for line in page.lines() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        match open.as_mut() {
            None if line.trim() == "```console" => open = Some((indent, String::new())),
            None => {}
            Some((_, block)) if line.trim() == "```" => {
                blocks.push(std::mem::take(block));
                open = None;
            }
            Some((fence, block)) => {
                block.push_str(&line[indent.min(*fence)..]);
                block.push('\n');
            }
        }
    }
    blocks
}

/// One demonstration a page shows: a command after `$ ` in a `console` block, and the lines after
/// it up to the next command or the end of the block, which are the output the page shows. A
/// command line that ends with ` \` continues on the next line, as it does in a shell.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Demonstration {
    pub(crate) command: String,
    pub(crate) output: Vec<String>,
}

impl Demonstration {
    /// The command's first line, which names it in a defect.
    fn title(&self) -> &str {
        self.command.lines().next().unwrap_or_default()
    }
}

/// The demonstrations in `page`'s `console` blocks, in page order.
pub(crate) fn demonstrations(page: &str) -> Vec<Demonstration> {
    let mut found: Vec<Demonstration> = Vec::new();
    for block in console_blocks(page) {
        let mut continued = false;
        let mut current: Option<Demonstration> = None;
        for line in block.lines() {
            if continued {
                if let Some(open) = current.as_mut() {
                    open.command.push('\n');
                    open.command.push_str(line);
                }
                continued = line.ends_with('\\');
            } else if let Some(command) = line.strip_prefix("$ ") {
                found.extend(current.take());
                current = Some(Demonstration {
                    command: command.to_owned(),
                    output: Vec::new(),
                });
                continued = command.ends_with('\\');
            } else if let Some(open) = current.as_mut() {
                open.output.push(line.to_owned());
            }
        }
        found.extend(current);
    }
    found
}

/// From contract 6, each `setup` entry assigns a literal value to a variable that a demonstration
/// on the service's pages expands, as [`crate::setup::environment`] requires, so nothing the page doesn't
/// show changes what a demonstration prints. An earlier contract has no rule for `setup`.
pub(crate) fn setup(docs: &Value, workflow: &Path, contract: u8) -> Vec<Defect> {
    if contract < 6 {
        return Vec::new();
    }
    setup_rules(docs, &crate::workflow::root(workflow))
}

/// The `setup` rules [`setup`] applies, for the repository at `root`.
fn setup_rules(docs: &Value, root: &Path) -> Vec<Defect> {
    let Some(pages) = folder(root, text(docs, "doc")) else {
        return Vec::new();
    };
    let setup: Vec<String> = items(docs, "setup")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let shown: Vec<String> = folder_demonstrations(&pages)
        .into_iter()
        .map(|shown| shown.command)
        .collect();
    crate::setup::environment(&setup, &shown)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|reason| defect("setup-invalid", reason))
        .collect()
}

/// From contract 6, the demonstrations on the service's pages are what the accepted build
/// printed, not what the docs step says it printed. The `replay-demonstrations` step runs the
/// image the acceptance report accepted, with no network, gives it the variables the docs
/// output's setup assigns, then runs each command the pages show, in the order of [`folder`], and
/// records what each printed and its exit status. This check compares that transcript with the
/// pages: the setup is one [`setup`] allows, the replay ran the accepted image, under the
/// recorded setup, without an environment finding, and each command the pages show ran, exited 0,
/// and printed the output the page shows under it. In the shown output, a `...` line stands for
/// any number of lines and `[..]` within a line for any text, such as a time that differs on
/// every run.
pub(crate) fn replayed(
    transcript: &Value,
    docs: &Value,
    acceptance: &Value,
    root: &Path,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let product = text(transcript, "product");
    let accepted = text(acceptance, "product");
    let image = |report: &Value| report["images"][accepted].as_str().map(str::to_owned);
    let resolved = image(acceptance).zip(image(transcript));
    if product != accepted || resolved.is_some_and(|(left, right)| left != right) {
        defects.push(defect("replay-image-mismatch", product));
    }
    for reason in items(transcript, "reasons")
        .iter()
        .filter_map(Value::as_str)
    {
        defects.push(defect("replay-environment", reason));
    }
    let setup = &transcript["setup"];
    let recorded = docs
        .get("setup")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if setup["commands"] != recorded {
        defects.push(defect(
            "replay-setup-mismatch",
            "the replay read other setup than the docs output records",
        ));
    }
    defects.extend(setup_rules(docs, root));
    if let Some(status) = setup["status"].as_i64().filter(|status| *status != 0) {
        defects.push(defect(
            "demonstration-setup-failed",
            format!("exit {status}"),
        ));
    }
    let doc = text(docs, "doc");
    let Some(pages) = folder(root, doc) else {
        defects.push(defect("doc-missing", doc));
        return defects;
    };
    let ran = items(transcript, "demonstrations");
    for (index, shown) in folder_demonstrations(&pages).iter().enumerate() {
        let entry = ran
            .get(index)
            .filter(|entry| text(entry, "command") == shown.command);
        let Some(entry) = entry else {
            defects.push(defect("demonstration-unreproduced", shown.title()));
            continue;
        };
        match entry["status"].as_i64() {
            Some(0) => {}
            status => {
                let status = status.map_or("no exit status".to_owned(), |s| format!("exit {s}"));
                defects.push(defect(
                    "demonstration-unreproduced",
                    format!("{}: {status}", shown.title()),
                ));
                continue;
            }
        }
        if !crate::shown::matches(&shown.output, text(entry, "output")) {
            defects.push(defect("demonstration-output-mismatch", shown.title()));
        }
    }
    defects
}

/// The words of a command, without the quotes around each.
fn words(command: &str) -> impl Iterator<Item = &str> {
    command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\''].as_slice()))
}

/// Whether `command` names `method` as a word of its own, such as `-X PUT` or `--method get`.
fn names_method(command: &str, method: &str) -> bool {
    words(command).any(|word| {
        word.eq_ignore_ascii_case(method)
            || word
                .strip_prefix("-X")
                .is_some_and(|rest| rest.eq_ignore_ascii_case(method))
    })
}

/// The request path a command word holds: what follows a leading `$VARIABLE`, `${VARIABLE}`, or
/// `scheme://host`, up to the query or fragment.
fn request_path(word: &str) -> Option<&str> {
    let rest = if let Some(variable) = word.strip_prefix('$') {
        &variable[variable.find('/')?..]
    } else if let Some((_, after)) = word.split_once("://") {
        &after[after.find('/')?..]
    } else {
        word.strip_prefix('/').map(|_| word)?
    };
    rest.split(['?', '#']).next()
}

/// Whether `path` matches the operation's path `template`, segment by segment: a `{name}`
/// segment matches any non-empty segment, and other segments compare without regard to case.
fn matches_template(path: &str, template: &str) -> bool {
    let path: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    let template: Vec<&str> = template.trim_end_matches('/').split('/').collect();
    path.len() == template.len()
        && path.iter().zip(&template).all(|(given, expected)| {
            if expected.starts_with('{') && expected.ends_with('}') {
                !given.is_empty()
            } else {
                given.eq_ignore_ascii_case(expected)
            }
        })
}

/// The page the platform's management routes are documented in, from the repository root.
const MANAGEMENT: &str = "docs/management.md";

/// The method and path of `name` when it is a platform management route,
/// `METHOD /api/management/...`, that `management` documents in a code span with that method.
fn management_route<'n>(name: &'n str, management: Option<&str>) -> Option<(String, &'n str)> {
    let (method, path) = name.split_once(' ')?;
    let documented = path.starts_with("/api/management/")
        && !path.contains(char::is_whitespace)
        && management?.contains(&format!("`{name}`"));
    documented.then(|| (method.to_uppercase(), path))
}

/// The page shows a command that writes data and one that reads it back. Each recorded command
/// calls a scope operation, or a platform management route [`MANAGEMENT`] documents, whose
/// method fits its purpose; it names that method and sends a request path that the operation's
/// path template, or the route's path, matches. A `console` block shows the command after `$ `
/// followed by the output the entry lists. This check compares the page with the entry's text;
/// [`replayed`] compares the page with what the accepted build printed.
fn commands(docs: &Value, page: &str, scope: &Value, root: &Path) -> Vec<Defect> {
    let mut defects = Vec::new();
    let blocks = console_blocks(page);
    let management = read(root, MANAGEMENT);
    let mut purposes = BTreeSet::new();
    for entry in items(docs, "commands") {
        let purpose = text(entry, "purpose");
        purposes.insert(purpose);
        let name = text(entry, "operation");
        let command = text(entry, "command");
        let called = items(scope, "operations")
            .iter()
            .find(|operation| text(operation, "name") == name)
            .map(|operation| {
                (
                    text(operation, "method").to_uppercase(),
                    text(operation, "path"),
                )
            })
            .or_else(|| management_route(name, management.as_deref()));
        match called {
            None => defects.push(defect("command-operation-unknown", name)),
            Some((method, template)) => {
                let fits = match purpose {
                    "write" => ["PUT", "PATCH", "POST", "DELETE"].contains(&method.as_str()),
                    _ => ["GET", "HEAD"].contains(&method.as_str()),
                };
                if !method.is_empty() && !fits {
                    defects.push(defect("command-purpose", name));
                } else if !method.is_empty() && !names_method(command, &method) {
                    defects.push(defect("command-method-missing", name));
                } else if !template.is_empty()
                    && !words(command)
                        .filter_map(request_path)
                        .any(|path| matches_template(path, template))
                {
                    defects.push(defect("command-path-mismatch", name));
                }
            }
        }
        let output = text(entry, "output").replace("\r\n", "\n");
        let shown = format!("\n$ {command}\n{}\n", output.trim_end_matches('\n'));
        if !blocks
            .iter()
            .any(|block| format!("\n{block}").contains(&shown))
        {
            defects.push(defect("command-not-shown", command));
        }
    }
    for purpose in ["write", "read"] {
        if !purposes.contains(purpose) {
            defects.push(defect("command-missing", purpose));
        }
    }
    defects
}

/// Every relative link in the page resolves inside the repository, and the output records every
/// link the page holds.
///
/// A link to a registered service's root page in `docs/services/` is left to the stack-top check,
/// `prompts --service-links`: services provide operations to each other in a cycle, so a
/// provider's page can be added in a later pull request of the same stack.
fn link_rules(
    docs: &Value,
    root: &Path,
    doc: &str,
    page_links: &[Link],
    registry: &Registry,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let checked: BTreeSet<&str> = items(docs, "links")
        .iter()
        .map(|link| text(link, "target"))
        .collect();
    for link in page_links {
        let target = link.target.as_str();
        if target.is_empty() || target.starts_with('#') {
            continue;
        }
        if !external(target)
            && !resolve(directory(doc), target)
                .is_some_and(|path| root.join(&path).exists() || service_page(registry, &path))
        {
            defects.push(defect("link-broken", target));
        }
        if !checked.contains(target) {
            defects.push(defect("link-unchecked", target));
        }
    }
    defects
}

/// The `<short>` of the repository-relative `path` when it is a service's root page,
/// `docs/services/<short>/README.md`.
fn root_page(path: &str) -> Option<&str> {
    path.strip_prefix(PAGES)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix(ROOT_PAGE))
        .and_then(|folder| folder.strip_suffix('/'))
}

/// Whether the repository-relative `path` is a registered service's root page.
fn service_page(registry: &Registry, path: &str) -> bool {
    root_page(path).is_some_and(|short| registry.has_short(short))
}
/// The stack-top check of the service folders in `dir`, normally `docs/services`: the registry
/// beside them names no service twice, each folder is a registered service's and holds its root
/// page, no page lies outside a folder, and every relative link in each of the folder's pages
/// resolves, to a file and, in a Markdown page, to the heading its fragment names. As the link
/// rule of `cargo xtask lint-content` does, it decodes the `%` escapes of the fragment with
/// `decoded` and finds a page's headings with `anchors`, both from `azure_double_markdown`.
/// It reads the path as written, so a `%` escape can't turn a relative path into an absolute or
/// network one.
pub(crate) fn service_links(dir: &Path) -> Result<Vec<Defect>, String> {
    let registry = Registry::read(&dir.join("services.yaml"))?;
    let mut defects = registry.duplicates();
    let mut pages = Vec::new();
    // A page beside the folders is a leftover of a service that has a folder, or of none.
    for page in listing(dir, markdown)? {
        defects.push(defect("page-misplaced", page));
    }
    for folder in listing(dir, Path::is_dir)? {
        if !registry.has_short(&folder) {
            defects.push(defect("page-unregistered", folder.clone()));
        }
        let found = listing(&dir.join(&folder), markdown)?;
        if !found.iter().any(|page| page == ROOT_PAGE) {
            defects.push(defect("page-missing", format!("{folder}/{ROOT_PAGE}")));
        }
        pages.extend(found.into_iter().map(|page| (folder.clone(), page)));
    }
    for (folder, page) in pages {
        let page = format!("{folder}/{page}");
        let text = fs::read_to_string(dir.join(&page))
            .map_err(|error| format!("cannot read {page}: {error}"))?;
        for link in links(&text) {
            let target = link.target.as_str();
            if external(target) {
                continue;
            }
            let (path, written) = target.split_once('#').unwrap_or((target, ""));
            let fragment = decoded(written);
            let file = if path.is_empty() {
                dir.join(&page)
            } else {
                dir.join(&folder).join(path)
            };
            if !file.exists() {
                defects.push(defect("link-broken", format!("{page}: {target}")));
            } else if !fragment.is_empty() && fragment != "top" && markdown(&file) {
                let linked = fs::read_to_string(&file)
                    .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
                if !names(&anchors(&linked), written) {
                    defects.push(defect("heading-missing", format!("{page}: {target}")));
                }
            }
        }
    }
    Ok(defects)
}

/// Whether `path` names a Markdown page.
fn markdown(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// The names in `dir` whose paths `keep` accepts, in order.
fn listing(dir: &Path, keep: impl Fn(&Path) -> bool) -> Result<Vec<String>, String> {
    let entries =
        fs::read_dir(dir).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| keep(&entry.path()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(names)
}
