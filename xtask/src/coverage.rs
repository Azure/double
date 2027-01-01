//! Reports which operations of each pinned REST specification Azure Double implements, as
//! `cargo xtask coverage`.
//!
//! The service registry pins each service's specification: a commit of the repository that holds it,
//! the API version Azure Double emulates, and the specification files. The operations snapshot
//! holds each pinned file's operations, so the task runs offline; `--refresh` reads the snapshot
//! again from that repository. A `Route` expression names its operation in its `operation`
//! field, and a `#[route]` in a `routes!` declaration in its `operation` argument. The task reads
//! both from the Rust sources under each `src` folder in `crates`. A test marks each operation it
//! sends over HTTP with a `// covers: <service> <OperationId>` comment, which the task reads from
//! each `tests` folder in `crates`. The task writes each service's operations table between the
//! markers of its coverage page, `docs/services/<short>/coverage.md`, and one
//! table that counts the implemented operations of every pinned service in
//! `docs/api-coverage.md`. `--check` fails instead when a table is stale, when a route, a
//! marker, a page, or the snapshot disagrees, or when `docs/services.md` lists a registered service
//! as not emulated.
//!
//! A service without a pinned specification can list its operations by hand, in the
//! `coverage.yaml` beside its coverage page. `--check` then compares that list with the
//! routes that the service's `routes!` declarations declare, and with the endpoints saved in
//! `discovery.json` from the service's live discovery document. `--refresh-discovery` reads that
//! document again.

mod check;
mod discovery;
mod listed;
mod not_emulated;
mod operations;
mod page;
mod pins;
mod snapshot;
pub(crate) mod sources;

use std::collections::BTreeSet;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use self::check::{REGISTRY, SNAPSHOT};
use self::page::{END, START};
use self::pins::Pin;
use self::snapshot::Spec;
use self::sources::{DeclaredRoute, Marker, NamedRoute};
use crate::operations::{page_file, page_path, regular};
use crate::rust_files::rust_files;
use crate::workspace_root;
use azure_double_service_registry::coverage::{END as COVERAGE_END, START as COVERAGE_START};

const USAGE: &str =
    "Usage: cargo xtask coverage [--check | --refresh | --refresh-discovery] [<root>]";
/// The folder whose Rust sources hold the routes and the tests.
const SOURCES: &str = "crates";
/// The folder that holds a folder for each service's pages.
const PAGES: &str = "docs/services";
/// The page in a service's folder that holds its operations table.
const REFERENCE: &str = "coverage.md";
/// The file beside a service's coverage page that lists its operations by hand.
const LISTED: &str = "coverage.yaml";
/// The file beside a service's coverage page that holds the saved endpoints of its
/// discovery document.
const DISCOVERY: &str = "discovery.json";
/// The API coverage page, which counts the implemented operations of every pinned service.
pub(crate) const COVERAGE: &str = "docs/api-coverage.md";
/// The services page, whose table under Not Emulated lists the services that Azure Double doesn't
/// emulate.
pub(crate) const SERVICES: &str = "docs/services.md";

/// What the task does with the tables it renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Writes each stale table.
    Write,
    /// Fails on each stale table and writes nothing.
    Check,
    /// Reads the snapshot again from the pinned repositories, then writes each stale table.
    Refresh,
    /// Reads each saved discovery document again from its source, then writes each stale table. The
    /// live documents can change at any time, so `Refresh`, which reads pinned commits, leaves them.
    RefreshDiscovery,
}

/// Whether the workspace at `root` has coverage to check: its registry pins a specification, or it
/// has an operations snapshot. A registry whose pins can't be read counts, so the task reports why.
pub(crate) fn applies(root: &Path) -> bool {
    root.join(SNAPSHOT).is_file()
        || read(root, REGISTRY)
            .is_ok_and(|registry| !pins::read(&registry).is_ok_and(|pins| pins.is_empty()))
}

/// Runs the task with its command-line arguments.
///
/// # Errors
///
/// Returns an error that lists every finding, or says what the task couldn't read or write.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut mode = Mode::Write;
    let mut root = None;
    for arg in args {
        match arg.to_str() {
            Some("--check") if mode == Mode::Write => mode = Mode::Check,
            Some("--refresh") if mode == Mode::Write => mode = Mode::Refresh,
            Some("--refresh-discovery") if mode == Mode::Write => mode = Mode::RefreshDiscovery,
            Some(other) if !other.starts_with('-') && root.is_none() => {
                root = Some(PathBuf::from(other));
            }
            _ => return Err(USAGE.into()),
        }
    }
    let root = root.as_deref().unwrap_or_else(|| workspace_root());
    let registry = read(root, REGISTRY)?;
    let pins = pins::read(&registry)?;
    let specs = if mode == Mode::Refresh {
        let specs = snapshot::refresh(&pins, &snapshot::curl)?;
        write(root, SNAPSHOT, &snapshot::to_text(&specs))?;
        specs
    } else {
        snapshot::from_text(&read(root, SNAPSHOT)?)?
    };
    let Scan {
        routes,
        declared,
        markers,
        stray,
    } = scan(root)?;
    let mut findings = check::findings(&pins, &specs, &routes, &markers);
    findings.extend(stray);
    findings.extend(orphans(root, &pins)?);
    let (stale, missing) = tables(root, &pins, &specs, &routes, &markers)?;
    findings.extend(missing);
    if mode == Mode::Check {
        findings.extend(stale.iter().map(|(file, _)| {
            format!(
                "{file} has a stale {}. Run `cargo xtask coverage`.",
                table_in(file)
            )
        }));
        if root.join(SERVICES).is_file() {
            findings.extend(not_emulated::findings(
                &registry,
                SERVICES,
                &read(root, SERVICES)?,
            )?);
        }
    }
    let mut out = io::stdout();
    if matches!(mode, Mode::Check | Mode::RefreshDiscovery) {
        for service in pins::unpinned(&registry)? {
            let Some((file, text)) = page_file(root, &service.short, LISTED)? else {
                continue;
            };
            if mode == Mode::Check {
                findings.extend(listed::findings(&service, &file, &text, &declared)?);
            }
            let Some((saved, endpoints)) = page_file(root, &service.short, DISCOVERY)? else {
                continue;
            };
            let mut document = discovery::from_text(&saved, &endpoints)?;
            if mode == Mode::RefreshDiscovery {
                document = document.refresh(&snapshot::curl)?;
                let live = document.to_text()?;
                if live == endpoints {
                    writeln!(out, "{saved} is current.")?;
                } else {
                    write(root, &saved, &live)?;
                    writeln!(out, "Wrote {saved}.")?;
                }
            }
            findings.extend(document.findings(&saved, &file, &text)?);
        }
    }
    if !findings.is_empty() {
        return Err(findings.join("\n").into());
    }
    if mode == Mode::Check || stale.is_empty() {
        match pins.len() {
            1 => writeln!(
                out,
                "The operations table of 1 service and the API coverage table are current."
            )?,
            count => writeln!(
                out,
                "The operations tables of {count} services and the API coverage table are current."
            )?,
        }
    } else {
        for (file, updated) in &stale {
            write(root, file, updated)?;
            writeln!(out, "Wrote the {} in {file}.", table_in(file))?;
        }
    }
    Ok(())
}

/// The name of the table that the task writes in `file`.
fn table_in(file: &str) -> &'static str {
    if file == COVERAGE {
        "coverage table"
    } else {
        "operations table"
    }
}

/// The pages whose tables changed, each with its new text, and the findings about the pages.
type Tables = (Vec<(String, String)>, Vec<String>);

/// Each pinned service's coverage page, and the API coverage page, whose table differs
/// from the rendered one, with its new text, and a finding for each page that doesn't exist or
/// lacks the markers.
fn tables(
    root: &Path,
    pins: &[Pin],
    specs: &[Spec],
    routes: &[NamedRoute],
    markers: &[Marker],
) -> Result<Tables, String> {
    let mut stale = Vec::new();
    let mut findings = Vec::new();
    let mut rows = Vec::new();
    let mut unmatched = false;
    for pin in pins {
        let Some(spec) = specs.iter().find(|spec| spec.matches(pin)) else {
            unmatched = true;
            continue;
        };
        let named: BTreeSet<&str> = routes
            .iter()
            .filter(|route| pin.contains(&route.file))
            .map(|route| route.operation.as_str())
            .collect();
        rows.push(page::coverage_row(pin, spec, &named));
        let file = page_path(root, &pin.short, REFERENCE)?;
        if !root.join(&file).is_file() {
            findings.push(format!(
                "{file} doesn't exist. Create the coverage page with the `{START}` and `{END}` markers."
            ));
            continue;
        }
        let current = read(root, &file)?;
        let own: Vec<Marker> = markers
            .iter()
            .filter(|marker| marker.service == pin.short)
            .cloned()
            .collect();
        match page::replace(&current, &page::render(pin, spec, &named, &own)) {
            None => findings.push(format!(
                "{file} has no `{START}` and `{END}` markers. Add them where the operations table belongs."
            )),
            Some(updated) if updated != current => stale.push((file, updated)),
            Some(_) => {}
        }
    }
    // The check reports a pin without its snapshot entry, and the table would lack its row.
    if unmatched {
        return Ok((stale, findings));
    }
    regular(root, COVERAGE)?;
    if !root.join(COVERAGE).is_file() {
        findings.push(format!(
            "{COVERAGE} doesn't exist. Create it with the `{COVERAGE_START}` and `{COVERAGE_END}` markers."
        ));
        return Ok((stale, findings));
    }
    let current = read(root, COVERAGE)?;
    match page::replace_coverage(&current, &page::coverage(rows)) {
        None => findings.push(format!(
            "{COVERAGE} has no `{COVERAGE_START}` and `{COVERAGE_END}` markers. Add them where the coverage table belongs."
        )),
        Some(updated) if updated != current => stale.push((COVERAGE.to_owned(), updated)),
        Some(_) => {}
    }
    Ok((stale, findings))
}

/// A finding for each coverage page with an operations table whose service has no pin.
fn orphans(root: &Path, pins: &[Pin]) -> Result<Vec<String>, String> {
    let folder = root.join(PAGES);
    let mut names = fs::read_dir(&folder)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| format!("Couldn't read {PAGES}: {error}."))?;
    names.sort();
    let mut findings = Vec::new();
    for short in names {
        let file = format!("{PAGES}/{short}/{REFERENCE}");
        if pins.iter().any(|pin| pin.short == short) || !root.join(&file).is_file() {
            continue;
        }
        if read(root, &file)?.contains(START) {
            findings.push(format!(
                "{file} has an operations table, but {short} has no spec pin in {REGISTRY}. Remove the table and its `{START}` and `{END}` markers, or pin the service's specification."
            ));
        }
    }
    Ok(findings)
}

/// What the Rust sources hold, in path order.
#[derive(Default)]
struct Scan {
    /// The routes that name an operation in each source under a `src` folder.
    routes: Vec<NamedRoute>,
    /// The routes that each source under a `src` folder declares with `routes!`.
    declared: Vec<DeclaredRoute>,
    /// The markers in each source under a `tests` folder.
    markers: Vec<Marker>,
    /// A finding for each marker in any other source.
    stray: Vec<String>,
}

fn scan(root: &Path) -> Result<Scan, Box<dyn Error>> {
    let mut found = Scan::default();
    for file in rust_files(root, Path::new(SOURCES), &[])? {
        let folders: Vec<&str> = file.split('/').collect();
        let source = read(root, &file)?;
        if folders.contains(&"tests") {
            found.markers.extend(sources::markers_in(&file, &source)?);
            continue;
        }
        found.stray.extend(sources::stray_markers(&file, &source));
        if folders.contains(&"src") {
            let routes = sources::routes_in(&file, &source)?;
            found.routes.extend(routes.named);
            found.declared.extend(routes.declared);
        }
    }
    Ok(found)
}

fn read(root: &Path, file: &str) -> Result<String, String> {
    fs::read_to_string(root.join(file)).map_err(|error| format!("Couldn't read {file}: {error}."))
}

fn write(root: &Path, file: &str, text: &str) -> Result<(), String> {
    fs::write(root.join(file), text).map_err(|error| format!("Couldn't write {file}: {error}."))
}
