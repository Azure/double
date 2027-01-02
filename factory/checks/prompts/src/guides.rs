//! From contract 42, the docs step's page agrees with the repository's guides: the Markdown files
//! directly under `docs/` other than `docs/services.md`. A service page that contradicts a guide
//! leaves a reader with two answers, and a build that adds routes makes a guide's statement that
//! they are unserved false, so the docs step corrects that statement, within the guide text about
//! this service.
//!
//! A guide's text is about the service when a section's heading names it, or a claim names it,
//! by a registry form of the service or its provider crate, outside link targets and URLs, or a
//! claim names a request path of the scope's operations. A claim is a sentence of prose, or, in a
//! table row, a sentence of a cell led by the row's first cell. The setting rule also reads the
//! guide sections the page links. Stale recommendations use physical line numbers, counting LF,
//! CRLF, and bare CR each as one line break.
use crate::{
    Defect, defect,
    docs::{Link, directory, external, links, names_client, read, resolve},
    late::{commit_id, git},
    lists::in_crate_table,
    registry::Registry,
    scope::{items, text},
};
use azure_double_markdown::{
    Heading, header_cell_labels, headings, names, outside_code, source_rows,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::Path,
};

/// The first contract whose docs step reconciles the page with the guides.
pub(crate) const FROM: u8 = 42;

/// Text in a claim that says a route has no provider, besides a `501` status.
const UNSERVED: [&str; 5] = [
    "no provider",
    "without a provider",
    "no route",
    "serves no",
    "unserved",
];

/// Text in a claim that gives `501` as the answer to a path no route serves, or as a status the
/// request log is filtered by, rather than saying a route is unserved.
const UNROUTED: [&str; 6] = [
    "unknown path",
    "unrouted",
    "matches no route",
    "no route matches",
    "--status",
    "status=",
];

/// Words that show the variables a claim names in code as settings a reader gives.
const SETTING: [&str; 11] = [
    "set",
    "sets",
    "setting",
    "settings",
    "read",
    "reads",
    "variable",
    "variables",
    "export",
    "exported",
    "environment",
];

/// A guide's prose lines, each with its number from 1, every line, and its headings, in order.
struct Guide {
    lines: Vec<(usize, String)>,
    raw: Vec<String>,
    headings: Vec<Heading>,
    rows: BTreeMap<usize, GuideRow>,
    end: usize,
}

struct GuideRow {
    settings_header: Option<bool>,
    cells: Vec<String>,
}

impl Guide {
    fn parse(text: &str) -> Self {
        let normalized;
        let text = if text.contains('\r') {
            normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            text
        };
        let lines: Vec<(usize, String)> = outside_code(text)
            .into_iter()
            .map(|(number, line)| (number, line.to_owned()))
            .collect();
        let raw: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let mut headings = headings(text);
        headings.sort_by_key(|heading| heading.line);
        let settings_headers: BTreeSet<_> = header_cell_labels(text)
            .into_iter()
            .filter_map(|(number, label)| {
                let label = label.to_lowercase();
                SETTING
                    .iter()
                    .any(|setting| word(&label, setting, '_'))
                    .then_some(number)
            })
            .collect();
        let rows = source_rows(text)
            .into_iter()
            .map(|row| {
                (
                    row.line,
                    GuideRow {
                        settings_header: row
                            .is_header
                            .then(|| settings_headers.contains(&row.line)),
                        cells: row
                            .cells
                            .into_iter()
                            .map(|cell| cell.trim().to_owned())
                            .collect(),
                    },
                )
            })
            .collect();
        Self {
            lines,
            end: raw.len() + 1,
            raw,
            headings,
            rows,
        }
    }

    /// The sentences on a line. A table row uses its first cell as the subject.
    fn claims(&self, number: usize, line: &str) -> Vec<String> {
        if let Some(row) = self.rows.get(&number)
            && let Some((subject, cells)) = row.cells.split_first()
        {
            let claims: Vec<String> = cells
                .iter()
                .flat_map(|cell| sentences(cell))
                .map(|sentence| format!("{subject} {sentence}"))
                .collect();
            if !claims.is_empty() {
                return claims;
            }
            return sentences(subject).into_iter().map(str::to_owned).collect();
        }
        sentences(line).into_iter().map(str::to_owned).collect()
    }

    /// The lines from the heading at `index` to the next heading that `stops` ends it at.
    fn span(&self, index: usize, stops: impl Fn(&Heading) -> bool) -> (usize, usize) {
        let start = self.headings[index].line;
        let end = self.headings[index + 1..]
            .iter()
            .find(|heading| stops(heading))
            .map_or(self.end, |heading| heading.line);
        (start, end)
    }

    /// The section under the heading at `index`, with its subsections.
    fn section(&self, index: usize) -> (usize, usize) {
        let level = self.headings[index].level;
        self.span(index, |heading| heading.level <= level)
    }

    /// The text under the heading at `index` before its first subsection.
    fn leaf(&self, index: usize) -> (usize, usize) {
        self.span(index, |_| true)
    }

    fn lines_in(&self, (start, end): (usize, usize)) -> impl Iterator<Item = &(usize, String)> {
        self.lines
            .iter()
            .filter(move |(number, _)| (start..end).contains(number))
    }
}

/// Whether line `number` lies in one of `ranges`.
fn within(ranges: &[(usize, usize)], number: usize) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| (start..end).contains(&number))
}

/// What ties a guide's text to the service: the forms that name it, the guide sections the page
/// links, by path and fragment, and, once the build serves the scope, its operations' paths.
struct Service {
    terms: Vec<String>,
    linked: BTreeSet<(String, String)>,
    routes: Vec<String>,
}

impl Service {
    fn new(
        registry: &Registry,
        scope: &Value,
        doc: &str,
        page_links: &[Link],
        served: bool,
    ) -> Self {
        let mut terms = Vec::new();
        if let Some(short) = registry.serving(text(scope, "service")) {
            for form in registry.forms(short) {
                terms.push(form.clone());
                terms.push(form.replace('-', " "));
            }
            if let Some(provider) = registry.provider_crate(short) {
                terms.push(provider.to_lowercase());
            }
        }
        terms.retain(|term| !term.is_empty());
        terms.sort();
        terms.dedup();
        let linked = page_links
            .iter()
            .filter(|link| !link.image && !external(&link.target))
            .filter_map(|link| {
                let (_, fragment) = link.target.split_once('#')?;
                let path = resolve(directory(doc), &link.target)?;
                Some((path, fragment.to_owned()))
            })
            .collect();
        let routes = if served {
            items(scope, "operations")
                .iter()
                .map(|operation| text(operation, "path").to_lowercase())
                .filter(|path| path.starts_with('/'))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            terms,
            linked,
            routes,
        }
    }

    /// Whether `claim` names the service, outside its link targets and URLs.
    fn named(&self, claim: &str) -> bool {
        let prose = prose(claim);
        self.terms.iter().any(|term| word(&prose, term, '-'))
    }

    /// Whether `claim` names the request path of a route this build serves.
    fn names_route(&self, claim: &str) -> bool {
        paths(claim)
            .iter()
            .any(|path| self.routes.iter().any(|route| same_route(route, path)))
    }

    /// The sections of `guide` whose heading names the service, with their subsections.
    fn titled(&self, guide: &Guide) -> Vec<(usize, usize)> {
        (0..guide.headings.len())
            .filter(|&index| self.named(&guide.headings[index].title))
            .map(|index| guide.section(index))
            .collect()
    }

    /// Whether the page links the heading `anchor` of the guide at `path`, with its fragment as
    /// written or with its `%` escapes decoded, as the page's link check reads it.
    fn links(&self, path: &str, anchor: &str) -> bool {
        let anchors = HashSet::from([anchor.to_owned()]);
        self.linked
            .iter()
            .any(|(linked, fragment)| linked == path && names(&anchors, fragment))
    }

    /// The sections of the guide at `path` that the page links, with their subsections.
    fn linked_in(&self, path: &str, guide: &Guide) -> Vec<(usize, usize)> {
        (0..guide.headings.len())
            .filter(|&index| self.links(path, &guide.headings[index].anchor))
            .map(|index| guide.section(index))
            .collect()
    }

    /// The numbers of the lines of `guide` with a claim that a route this build serves is
    /// unserved: a claim that names one of its paths, or that names no request path and names
    /// the service or lies in a section whose heading names it.
    fn stale(&self, guide: &Guide) -> BTreeSet<usize> {
        let titled = self.titled(guide);
        guide
            .lines
            .iter()
            .filter(|(number, line)| {
                let inside = within(&titled, *number);
                guide.claims(*number, line).iter().any(|claim| {
                    unserved(claim)
                        && if paths(claim).is_empty() {
                            inside || self.named(claim)
                        } else {
                            self.names_route(claim)
                        }
                })
            })
            .map(|(number, _)| *number)
            .collect()
    }

    /// The numbers of the lines of `guide` that are about the service: every line of a section
    /// whose heading names it, and each line with a claim that names it or a route this build
    /// serves.
    fn about(&self, guide: &Guide) -> BTreeSet<usize> {
        let titled = self.titled(guide);
        (1..guide.end)
            .filter(|number| within(&titled, *number))
            .chain(
                guide
                    .lines
                    .iter()
                    .filter(|(number, line)| {
                        guide
                            .claims(*number, line)
                            .iter()
                            .any(|claim| self.named(claim) || self.names_route(claim))
                    })
                    .map(|(number, _)| *number),
            )
            .collect()
    }
}

/// The sentences of `text`, split after `.`, `?`, or `!` and a space, outside code.
fn sentences(line: &str) -> Vec<&str> {
    let mut claims = Vec::new();
    let mut start = 0;
    let mut code = false;
    for (at, character) in line.char_indices() {
        match character {
            '`' => code = !code,
            '.' | '?' | '!' if !code && line[at + 1..].starts_with(' ') => {
                claims.push(&line[start..=at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    claims.push(&line[start..]);
    claims.retain(|claim| !claim.trim().is_empty());
    claims
}

/// `claim` in lower case without its link targets and URLs, so that a service's name in an
/// address doesn't name the service.
fn prose(claim: &str) -> String {
    let mut kept = String::new();
    let mut rest = claim;
    while let Some(at) = rest.find("](") {
        kept.push_str(&rest[..=at]);
        let target = &rest[at + 2..];
        rest = target.find(')').map_or("", |close| &target[close + 1..]);
    }
    kept.push_str(rest);
    kept.split(' ')
        .filter(|token| !token.contains("://"))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The request paths `claim` names in code, in lower case: each code span's word that starts
/// with `/`, or a URL's path, without its query or fragment.
fn paths(claim: &str) -> Vec<String> {
    claim
        .split('`')
        .skip(1)
        .step_by(2)
        .flat_map(str::split_whitespace)
        .filter_map(|token| {
            let path = match token.find("://") {
                Some(at) => {
                    let address = &token[at + 3..];
                    &address[address.find('/').unwrap_or(address.len())..]
                }
                None => token,
            };
            let path = path.split(['?', '#']).next().unwrap_or_default();
            path.starts_with('/').then(|| path.to_lowercase())
        })
        .collect()
}

/// Whether the guide's `path` is the operation path `route`, where a segment in `{` or `<` on
/// either side stands for any segment.
fn same_route(route: &str, path: &str) -> bool {
    let route: Vec<&str> = route.trim_matches('/').split('/').collect();
    let path: Vec<&str> = path.trim_matches('/').split('/').collect();
    let any = |segment: &str| segment.starts_with('{') || segment.starts_with('<');
    route.len() == path.len()
        && route
            .iter()
            .zip(&path)
            .all(|(&route, &path)| route == path || ((any(route) || any(path)) && !path.is_empty()))
}

/// Whether `needle` occurs in `hay` as a whole word: with no letter, digit, `_`, or `joiner` on
/// either side.
fn word(hay: &str, needle: &str, joiner: char) -> bool {
    let inside = |c: char| c.is_alphanumeric() || c == '_' || c == joiner;
    hay.match_indices(needle).any(|(at, _)| {
        !hay[..at].chars().next_back().is_some_and(inside)
            && !hay[at + needle.len()..].chars().next().is_some_and(inside)
    })
}

/// Whether `claim` says a route has no provider or answers `501`, other than as the answer to a
/// path no route serves or a status the request log is filtered by.
fn unserved(claim: &str) -> bool {
    let prose = prose(claim);
    (word(&prose, "501", '_') || UNSERVED.iter().any(|marker| prose.contains(marker)))
        && !UNROUTED.iter().any(|marker| prose.contains(marker))
}

/// Whether `name` reads as an environment variable: capitals, digits, and at least one `_`.
fn variable(name: &str) -> bool {
    name.len() >= 3
        && name.contains('_')
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The indices, in `claim` split on backticks, of the code spans the claim says to leave or keep
/// unset: those after a `leave` or `keep` and before the `unset` that ends the phrase, with no
/// setting word between. In "Set `A` and leave `B` unset", that's `B` and not `A`. The words are
/// read as `prose` reads them, without link destinations and URLs but with link text.
fn left_unset(claim: &str) -> BTreeSet<usize> {
    let mut unset = BTreeSet::new();
    let mut pending = Vec::new();
    let mut open = false;
    for (index, segment) in claim.split('`').enumerate() {
        if index % 2 == 1 {
            if open {
                pending.push(index);
            }
            continue;
        }
        for token in prose(segment).split(|c: char| !c.is_alphanumeric() && c != '_') {
            match token {
                "leave" | "keep" => {
                    open = true;
                    pending.clear();
                }
                "unset" => {
                    unset.extend(pending.drain(..));
                    open = false;
                }
                other if SETTING.contains(&other) => {
                    open = false;
                    pending.clear();
                }
                _ => {}
            }
        }
    }
    unset
}

/// The environment variables the lines `range` of the guide show as settings a reader gives: in
/// a claim that sets, reads, or exports them, in a table whose header names such a word, as
/// `NAME=value` in code, or assigned or exported at the start of a line, in a code block too. A
/// variable a claim says to leave or keep unset isn't one, though the claim's other variables
/// still are.
fn settings(guide: &Guide, range: (usize, usize)) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut settings_table = false;
    for (number, line) in guide.lines_in(range) {
        let row = guide.rows.get(number);
        if let Some(header) = row.and_then(|row| row.settings_header) {
            settings_table = header;
        }
        for claim in guide.claims(*number, line) {
            let lower = prose(&claim);
            let shown = (row.is_some() && settings_table)
                || SETTING.iter().any(|setting| word(&lower, setting, '_'));
            let unset = left_unset(&claim);
            for (_, span) in claim
                .split('`')
                .enumerate()
                .skip(1)
                .step_by(2)
                .filter(|(index, _)| !unset.contains(index))
            {
                let name = match span.split_once('=') {
                    Some((name, _)) => name,
                    None if shown => span,
                    None => continue,
                };
                if variable(name) {
                    found.insert(name.to_owned());
                }
            }
        }
    }
    let (start, end) = range;
    for line in guide.raw.iter().take(end - 1).skip(start - 1) {
        let line = line.trim();
        let line = line.strip_prefix("$ ").unwrap_or(line);
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((name, _)) = line.split_once('=')
            && variable(name)
        {
            found.insert(name.to_owned());
        }
    }
    found
}

/// The guides under `root`: each Markdown file directly under `docs/` but the services index,
/// by repository-relative path.
fn guides(root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = fs::read_dir(root.join("docs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|name| format!("docs/{name}"))
        .filter(|path| is_guide(path))
        .collect();
    paths.sort();
    paths
}

/// Whether `path` is one of the guides.
pub(crate) fn is_guide(path: &str) -> bool {
    path.strip_prefix("docs/").is_some_and(|name| {
        !name.contains('/')
            && name != "services.md"
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "md")
    })
}

/// Checks the page at `doc`, with its text `page` and links `page_links`, against the guides
/// under `root`, for the service in `scope` and its pinned clients, after the build `build`.
pub(crate) fn check(
    registry: &Registry,
    root: &Path,
    doc: &str,
    page: &str,
    page_links: &[Link],
    scope: &Value,
    build: &Value,
) -> Vec<Defect> {
    let served = serves(build);
    let service = Service::new(registry, scope, doc, page_links, served);
    let mut defects = Vec::new();
    let mut reported = BTreeSet::new();
    for path in guides(root) {
        let Ok(body) = fs::read_to_string(root.join(&path)) else {
            continue;
        };
        let guide = Guide::parse(&body);
        let mut sections = service.titled(&guide);
        sections.extend(service.linked_in(&path, &guide));
        for index in 0..guide.headings.len() {
            let heading = &guide.headings[index];
            if !within(&sections, heading.line) || service.links(&path, &heading.anchor) {
                continue;
            }
            let leaf = guide.leaf(index);
            if !items(scope, "clients").iter().any(|client| {
                guide
                    .lines_in(leaf)
                    .any(|(_, line)| names_client(line, client))
            }) {
                continue;
            }
            for setting in settings(&guide, leaf) {
                if !word(page, &setting, '_') && reported.insert(setting.clone()) {
                    defects.push(defect(
                        "guide-setting-unmentioned",
                        format!("{setting} ({path}#{})", heading.anchor),
                    ));
                }
            }
        }
        if served {
            for number in service.stale(&guide) {
                defects.push(defect("guide-stale", format!("{path}:{number}")));
            }
        }
    }
    defects.extend(edits(
        root,
        &service,
        text(build, "commit"),
        served,
        &|_, _, _| false,
    ));
    defects
}

/// Whether the build serves any scenario.
fn serves(build: &Value) -> bool {
    items(build, "scenarios")
        .iter()
        .any(|scenario| text(scenario, "status") == "implemented")
}

/// The guide changes since `commit` outside the guide text about the service of the page `doc`,
/// as [`check`] reports them. The crate table takes a row for each new crate and isn't judged.
pub(crate) fn outside(
    registry: &Registry,
    root: &Path,
    doc: &str,
    scope: &Value,
    build: &Value,
    commit: &str,
) -> Vec<Defect> {
    let page = read(root, doc).unwrap_or_default();
    let page_links = links(&page);
    let served = serves(build);
    let service = Service::new(registry, scope, doc, &page_links, served);
    edits(root, &service, commit, served, &|path, old, new| {
        in_crate_table(root, commit, path, old, new)
    })
}

/// Whether a change, given its path and its old and new line ranges, is left unjudged.
type Exempt<'a> = dyn Fn(&str, (usize, usize), (usize, usize)) -> bool + 'a;

/// From `commit`, each guide change in the working tree, committed or not, outside the
/// guide text about the service there, by its path and its line at that commit or, for added
/// lines, in the working tree. A build that serves nothing changes no guide. A commit the
/// repository doesn't hold has nothing to compare with; the build's own check requires it.
/// A change `exempt` accepts, given its path and its old and new line ranges, isn't reported.
fn edits(
    root: &Path,
    service: &Service,
    commit: &str,
    served: bool,
    exempt: &Exempt<'_>,
) -> Vec<Defect> {
    if !commit_id(commit)
        || git(root, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err()
    {
        return Vec::new();
    }
    let Ok(diff) = git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--unified=0",
            "--no-color",
            "--no-renames",
            "--no-ext-diff",
            commit,
            "--",
            "docs",
        ],
    ) else {
        return Vec::new();
    };
    let diff = String::from_utf8_lossy(&diff);
    let mut about: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut defects = Vec::new();
    let (mut old, mut new) = (String::new(), String::new());
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("--- ") {
            path.strip_prefix("a/").unwrap_or(path).clone_into(&mut old);
        } else if let Some(path) = line.strip_prefix("+++ ") {
            path.strip_prefix("b/").unwrap_or(path).clone_into(&mut new);
        } else if let Some(header) = line.strip_prefix("@@ -") {
            let path = if new == "/dev/null" { &old } else { &new };
            if !is_guide(path) {
                continue;
            }
            let Some(((from, removed), (to, added))) = hunk(header) else {
                continue;
            };
            if exempt(path, (from, removed), (to, added)) {
                continue;
            }
            let lines = about.entry(old.clone()).or_insert_with(|| {
                if !served || old == "/dev/null" {
                    return BTreeSet::new();
                }
                let shown = git(root, &["show", &format!("{commit}:{old}")]).unwrap_or_default();
                let body = String::from_utf8_lossy(&shown);
                git_lines(&body, &service.about(&Guide::parse(&body)))
            });
            // A hunk that removes no line adds its lines after line `from`, so they belong to the
            // text around that place.
            let outside = if removed == 0 {
                (!lines.contains(&from) && !lines.contains(&(from + 1))).then_some(to)
            } else {
                (from..from + removed).find(|number| !lines.contains(number))
            };
            if let Some(number) = outside {
                defects.push(defect("guide-edit-outside", format!("{path}:{number}")));
            }
        }
    }
    if let Ok(untracked) = git(
        root,
        &[
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--exclude-standard",
            "--",
            "docs",
        ],
    ) {
        for path in String::from_utf8_lossy(&untracked).lines() {
            if is_guide(path) {
                defects.push(defect("guide-edit-outside", format!("{path}:1")));
            }
        }
    }
    defects
}

/// A Git hunk counts LF only. A Git line belongs to the service only if every physical
/// line it contains does.
fn git_lines(text: &str, about: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut start = 1;
    text.split_terminator('\n')
        .enumerate()
        .filter_map(|(index, line)| {
            let end = start + line.strip_suffix('\r').unwrap_or(line).split('\r').count();
            let allowed = (start..end).all(|number| about.contains(&number));
            start = end;
            allowed.then_some(index + 1)
        })
        .collect()
}

/// The old and new start and length of a hunk header after its `@@ -`.
fn hunk(header: &str) -> Option<((usize, usize), (usize, usize))> {
    let (old, rest) = header.split_once(" +")?;
    let new = rest.split(' ').next()?;
    let range = |text: &str| -> Option<(usize, usize)> {
        match text.split_once(',') {
            Some((start, length)) => Some((start.parse().ok()?, length.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    Some((range(old)?, range(new)?))
}
