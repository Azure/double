//! From contract 21, the service-build workflow registers a new service before its build. The
//! `register-service` step runs `prompts --register-service`, which writes the registry entry,
//! an empty provider crate linked from the `azure-double` executable, and an empty test module,
//! and commits them on the protocol crates' commit. The build then starts from that commit, so
//! the service's registry paths and its provider crate are its own when the ownership check
//! reads them. A service the registry already serves needs nothing when its entry lists its
//! acceptance folder, and otherwise gets that one path added. A second run for a service an
//! earlier run registered writes nothing.
//!
//! The step's check requires the entry to list the acceptance folder. It holds the commit to
//! that one added path, or to the registration files of exactly one new, well-formed entry,
//! and generates those files again from the protocol crates' commit and compares them byte for
//! byte, so registration can't widen what a build may change.
use crate::{
    Defect, defect, late,
    registry::{self, Registry},
};
use serde_json::{Value, json};
use std::{fmt::Write as _, fs, path::Path};

/// The first contract whose workflow registers a new service before the build, and whose
/// build starts from the registration's commit.
pub(crate) const FROM: u8 = 21;

/// The executable that links every provider crate.
const EXECUTABLE: &str = "crates/azure-double/Cargo.toml";
const LOCK: &str = "Cargo.lock";
/// The test that lists every service that starts with no `--service` selection.
const STARTED: &str = "crates/azure-double/tests/registry.rs";
/// The function in [`STARTED`] whose list registration extends.
const STARTED_TEST: &str = "fn with_no_selection_every_service_starts_and_each_is_served_as_before";
/// The tests crate root that declares each test file as a module.
const MODULES: &str = "crates/azure-double/tests/main.rs";
/// The crate every provider crate depends on.
const PROVIDER: &str = "azure-double-provider";

/// The Rust keywords, strict and reserved, in every edition: none can name a module.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// The names a new service is registered under, all derived from the scope's `service`.
struct Names {
    /// The display name: the scope's `service`, trimmed.
    name: String,
    /// The short name: the display name in lower case without a leading `Azure` or
    /// `Microsoft`, with each run of other characters than letters and digits as one `-`.
    short: String,
    /// The provider crate's directory under `crates/`, and its package name.
    directory: String,
    /// The test module the service's HTTP tests live in.
    module: String,
}

impl Names {
    fn of(service: &str) -> Self {
        let name = service.trim().to_owned();
        let lower = name.to_lowercase();
        let rest = ["azure ", "microsoft "]
            .iter()
            .find_map(|prefix| lower.strip_prefix(prefix))
            .unwrap_or(&lower);
        let mut short = String::new();
        for character in rest.chars() {
            if character.is_ascii_alphanumeric() {
                short.push(character);
            } else if !short.is_empty() && !short.ends_with('-') {
                short.push('-');
            }
        }
        let short = short.trim_end_matches('-').to_owned();
        Self {
            directory: format!("azure-double-{short}"),
            module: short.replace('-', "_"),
            name,
            short,
        }
    }

    /// Why the test module's name isn't a Rust identifier that `mod` can declare: it starts with
    /// a digit, or it is a keyword.
    fn invalid(&self) -> Option<String> {
        if self.module.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(format!(
                "the test module `{}` starts with a digit",
                self.module
            ));
        }
        KEYWORDS
            .contains(&self.module.as_str())
            .then(|| format!("the test module `{}` is a Rust keyword", self.module))
    }

    /// The files registration writes, relative to the repository.
    fn files(&self) -> [String; 8] {
        [
            registry::PATH.to_owned(),
            EXECUTABLE.to_owned(),
            LOCK.to_owned(),
            STARTED.to_owned(),
            MODULES.to_owned(),
            format!("crates/{}/Cargo.toml", self.directory),
            format!("crates/{}/src/lib.rs", self.directory),
            format!("crates/azure-double/tests/{}.rs", self.module),
        ]
    }

    /// The paths the new entry lists: the service's test module and its folder, its pages, and
    /// its acceptance suite.
    fn paths(&self) -> [String; 4] {
        [
            format!("crates/azure-double/tests/{}.rs", self.module),
            format!("crates/azure-double/tests/{}/**", self.module),
            format!("docs/services/{}/**", self.short),
            registry::acceptance(&self.short),
        ]
    }
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// The registry at `commit`, or the reason it can't be read.
fn registry_at(root: &Path, commit: &str) -> Result<Registry, String> {
    let file = late::text_at(root, commit, registry::PATH)?
        .ok_or(format!("{} at {commit}: no such file", registry::PATH))?;
    Registry::parse(&file, &format!("{} at {commit}", registry::PATH))
}

fn head(root: &Path) -> Result<String, String> {
    late::git(root, &["rev-parse", "HEAD"]).map(|out| String::from_utf8_lossy(&out).trim().into())
}

/// The step output for `service`, registered under `short`, from `base` at `commit`.
fn output(service: &str, short: &str, registry: &Registry, base: &str, commit: &str) -> Value {
    json!({
        "service": service,
        "short": short,
        "provider_crate": registry.provider_crate(short),
        "base": base,
        "commit": commit,
    })
}

/// Registers the scope's service in the repository at `root`, which is at the protocol crates'
/// commit, and returns the step output, or the defects that refuse it without writing anything.
pub(crate) fn run(
    root: &Path,
    scope: &Value,
    crates: &Value,
) -> Result<Result<Value, Vec<Defect>>, String> {
    let service = text(scope, "service").trim();
    if service.is_empty() {
        return Ok(Err(vec![defect(
            "service-missing",
            "the scope names no `service`",
        )]));
    }
    let base = text(crates, "commit");
    if !late::commit_id(base) {
        return Ok(Err(vec![defect(
            "base-missing",
            "the build-protocol-crates output names no `commit`",
        )]));
    }
    let before = registry_at(root, base)?;
    let served = before.serving(service);
    if let Some(short) = served
        && before.owns_acceptance(short)
    {
        return Ok(Ok(output(service, short, &before, base, base)));
    }
    // A failed earlier run leaves nothing behind, so changes here aren't registration's own.
    if dirty(root)? {
        return Ok(Err(vec![defect(
            "worktree-dirty",
            "the working tree has uncommitted changes; registration commits only its own files",
        )]));
    }
    let current = Registry::read(&root.join(registry::PATH))?;
    if let Some(short) = current.serving(service)
        && (served.is_none() || current.owns_acceptance(short))
    {
        // An earlier run registered it; the step's check holds that commit to the rules.
        return Ok(Ok(output(service, short, &current, base, &head(root)?)));
    }
    if let Some(short) = served {
        return claim(root, base, service, short);
    }
    let names = Names::of(service);
    let refused = refusals(root, base, &names, &current)?;
    if !refused.is_empty() {
        return Ok(Err(refused));
    }
    let read = |file: &str| {
        fs::read_to_string(root.join(file)).map_err(|error| format!("cannot read {file}: {error}"))
    };
    let written = generated(&names, &read)?;
    let registered = Registry::parse(&written[0].1, registry::PATH)?;
    if registered.serving(service) != Some(names.short.as_str()) {
        return Err(format!("the new entry doesn't serve `{service}`"));
    }
    let message = format!(
        "Register {} as `{}`\n\nAdd the service registry entry, the provider crate crates/{} \
         with a declaration that serves no route, its link from azure-double, and the empty \
         test module, so the service build can change them.\n",
        names.name, names.short, names.directory
    );
    if let Err(error) = commit(root, &written, &message) {
        // Put the clean tree back, so a rerun registers again rather than reading a partial
        // registration as an earlier run's.
        let restored = late::git(root, &["reset", "--quiet", "--hard", "HEAD"])
            .and_then(|_| {
                fs::remove_dir_all(root.join("crates").join(&names.directory))
                    .or_else(|error| match error.kind() {
                        std::io::ErrorKind::NotFound => Ok(()),
                        _ => Err(error),
                    })
                    .map_err(|error| error.to_string())
            })
            .and_then(|()| {
                let test = root.join(format!("crates/azure-double/tests/{}.rs", names.module));
                match fs::remove_file(test) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        Err(error.to_string())
                    }
                    _ => Ok(()),
                }
            });
        return Err(match restored {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; restoring the working tree also failed: {cleanup}"),
        });
    }
    Ok(Ok(output(
        service,
        &names.short,
        &registered,
        base,
        &head(root)?,
    )))
}

/// Adds the acceptance folder to the registered service `short`, in one commit on `base`.
fn claim(
    root: &Path,
    base: &str,
    service: &str,
    short: &str,
) -> Result<Result<Value, Vec<Defect>>, String> {
    let at = head(root)?;
    if at != base {
        return Ok(Err(vec![moved(&at, base)]));
    }
    let text = fs::read_to_string(root.join(registry::PATH))
        .map_err(|error| format!("cannot read {}: {error}", registry::PATH))?;
    let claimed = claimed(&text, short).map_err(|error| format!("{}: {error}", registry::PATH))?;
    let after = Registry::parse(&claimed, registry::PATH)?;
    let message = format!(
        "Give `{short}` its acceptance folder\n\nAdd {} to the service's registry paths, so \
         the service build can change its acceptance suite.\n",
        registry::acceptance(short)
    );
    if let Err(error) = commit(root, &[(registry::PATH.to_owned(), claimed)], &message) {
        return Err(
            match late::git(root, &["reset", "--quiet", "--hard", "HEAD"]) {
                Ok(_) => error,
                Err(cleanup) => {
                    format!("{error}; restoring the working tree also failed: {cleanup}")
                }
            },
        );
    }
    Ok(Ok(output(service, short, &after, base, &head(root)?)))
}

/// The registry `text` with the acceptance folder of the service `short` as its last path.
fn claimed(text: &str, short: &str) -> Result<String, String> {
    let n = ending(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let header = format!("  - short: {short}");
    let start = lines
        .iter()
        .position(|line| line.trim_end() == header)
        .ok_or(format!("no `{header}` line"))?;
    let paths = lines[start + 1..]
        .iter()
        .take_while(|line| !line.starts_with("  - "))
        .position(|line| line.trim_end() == "    paths:")
        .map(|at| start + 1 + at)
        .ok_or(format!("`{short}` has no `paths:` list"))?;
    let after = paths
        + 1
        + lines[paths + 1..]
            .iter()
            .take_while(|line| line.starts_with("      "))
            .count();
    let mut out = lines[..after].concat();
    if !out.ends_with('\n') {
        out.push_str(n);
    }
    let _ = write!(out, "      - {}{n}", registry::acceptance(short));
    out.push_str(&lines[after..].concat());
    Ok(out)
}

/// The defect of a working tree at `at` rather than the protocol crates' commit `base`.
fn moved(at: &str, base: &str) -> Defect {
    defect(
        "head-moved",
        format!("the working tree is at {at}, not the protocol crates' commit {base}"),
    )
}

/// Whether the working tree has uncommitted changes to tracked files.
fn dirty(root: &Path) -> Result<bool, String> {
    late::git(root, &["status", "--porcelain", "--untracked-files=no"]).map(|out| !out.is_empty())
}

/// The eight registration files for `names`, each with its contents: the five shared files
/// edited from the contents `read` gives, then the three new files.
fn generated(
    names: &Names,
    read: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let mut written = Vec::new();
    for (file, edit) in [
        (
            registry::PATH,
            entry as fn(&str, &Names) -> Result<String, String>,
        ),
        (EXECUTABLE, linked),
        (LOCK, locked),
        (STARTED, started),
        (MODULES, declared),
    ] {
        let after = edit(&read(file)?, names).map_err(|error| format!("{file}: {error}"))?;
        written.push((file.to_owned(), after));
    }
    written.extend([
        (
            format!("crates/{}/Cargo.toml", names.directory),
            manifest(names),
        ),
        (
            format!("crates/{}/src/lib.rs", names.directory),
            library(names),
        ),
        (
            format!("crates/azure-double/tests/{}.rs", names.module),
            module(names),
        ),
    ]);
    Ok(written)
}

/// Writes `written` in the repository at `root` and commits those files. It runs no hook, because
/// the repository's pre-commit hook builds its crates with the host's tools.
fn commit(root: &Path, written: &[(String, String)], message: &str) -> Result<(), String> {
    for (file, content) in written {
        let path = root.join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("cannot create {file}: {error}"))?;
        }
        fs::write(&path, content).map_err(|error| format!("cannot write {file}: {error}"))?;
    }
    let mut add = vec!["add", "--"];
    add.extend(written.iter().map(|(file, _)| file.as_str()));
    late::git(root, &add)?;
    late::git(
        root,
        &[
            "-c",
            "core.hooksPath=",
            "commit",
            "--quiet",
            "--message",
            message,
        ],
    )
    .map(|_| ())
}

/// Why `names` can't be registered in the repository at `root`, at `base`: the working tree
/// moved, the short name is empty or can't name a test module, or a name, the crate, or the test
/// module is already taken.
fn refusals(
    root: &Path,
    base: &str,
    names: &Names,
    current: &Registry,
) -> Result<Vec<Defect>, String> {
    let mut refused = Vec::new();
    let at = head(root)?;
    if at != base {
        refused.push(moved(&at, base));
    }
    if names.short.is_empty() {
        refused.push(defect(
            "short-empty",
            format!("`{}` leaves no short name", names.name),
        ));
        return Ok(refused);
    }
    if let Some(reason) = names.invalid() {
        refused.push(defect("short-invalid", reason));
        return Ok(refused);
    }
    for form in [&names.short, &names.name] {
        if let Some(owner) = current.resolve(form) {
            refused.push(defect(
                "name-taken",
                format!("`{form}` already names the registered service `{owner}`"),
            ));
        }
    }
    if current.crates().any(|taken| taken == names.directory)
        || root.join("crates").join(&names.directory).exists()
    {
        refused.push(defect(
            "crate-taken",
            format!("crates/{} already exists or is registered", names.directory),
        ));
    }
    let test = format!("crates/azure-double/tests/{}.rs", names.module);
    if root.join(&test).exists() || root.join(test.trim_end_matches(".rs")).exists() {
        refused.push(defect("test-module-taken", test));
    }
    Ok(refused)
}

/// The line ending `text` uses.
fn ending(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// `value` as a YAML scalar: plain when it is only letters, digits, spaces, and `()./_-`, and
/// a double-quoted JSON string otherwise.
fn scalar(value: &str) -> String {
    let plain = value.chars().next().is_some_and(char::is_alphanumeric)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || " ()./_-".contains(c));
    if plain {
        value.to_owned()
    } else {
        Value::String(value.to_owned()).to_string()
    }
}

/// The registry with the new entry appended.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every edit registration makes has the same signature"
)]
fn entry(text: &str, names: &Names) -> Result<String, String> {
    let n = ending(text);
    let mut out = text.to_owned();
    if !out.ends_with('\n') {
        out.push_str(n);
    }
    let _ = write!(
        out,
        "  - short: {short}{n}    name: {name}{n}    aliases: []{n}    provider_crate: \
         {directory}{n}    paths:{n}",
        short = names.short,
        name = scalar(&names.name),
        directory = names.directory,
    );
    for path in names.paths() {
        let _ = write!(out, "      - {path}{n}");
    }
    Ok(out)
}

/// The executable's manifest with the provider crate as a dependency, in name order.
fn linked(text: &str, names: &Names) -> Result<String, String> {
    let n = ending(text);
    let dir = &names.directory;
    let line = format!("{dir} = {{ version = \"0.1.0\", path = \"../{dir}\" }}{n}");
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = lines
        .iter()
        .position(|line| line.trim_end() == "[dependencies]")
        .ok_or("no `[dependencies]` table")?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with('['))
        .map_or(lines.len(), |at| start + 1 + at);
    let key = |line: &str| -> Option<String> {
        let (key, _) = line.split_once(" = ")?;
        let key = key.trim();
        (!key.is_empty() && !key.starts_with('#')).then(|| key.to_owned())
    };
    let mut at = None;
    let mut last = start + 1;
    for (index, line) in lines.iter().enumerate().take(end).skip(start + 1) {
        let Some(key) = key(line) else { continue };
        if key == *dir {
            return Err(format!("`{dir}` is already a dependency"));
        }
        last = index + 1;
        if at.is_none() && key.as_str() > dir.as_str() {
            // A comment above a dependency belongs to it, so the new line goes above both.
            let mut above = index;
            while above > start + 1 && lines[above - 1].trim_start().starts_with('#') {
                above -= 1;
            }
            at = Some(above);
        }
    }
    let at = at.unwrap_or(last);
    let mut out: String = lines[..at].concat();
    out.push_str(&line);
    out.push_str(&lines[at..].concat());
    Ok(out)
}

/// The lockfile with the provider crate's package, in name order, and with it among the
/// executable's dependencies.
fn locked(text: &str, names: &Names) -> Result<String, String> {
    let n = ending(text);
    let dir = &names.directory;
    let header = |name: &str| format!("[[package]]{n}name = \"{name}\"{n}");
    if text.contains(&header(dir)) {
        return Err(format!("`{dir}` is already locked"));
    }
    let block = format!(
        "[[package]]{n}name = \"{dir}\"{n}version = \"0.1.0\"{n}dependencies = [{n} \"{PROVIDER}\",{n}]{n}{n}"
    );
    let marker = format!("[[package]]{n}name = \"");
    let mut at = None;
    let mut from = 0;
    while let Some(found) = text[from..].find(&marker) {
        let start = from + found;
        let name_start = start + marker.len();
        let name_end = text[name_start..]
            .find('"')
            .map(|end| name_start + end)
            .ok_or("a package name has no closing quote")?;
        if &text[name_start..name_end] > dir.as_str() {
            at = Some(start);
            break;
        }
        from = name_end;
    }
    let mut out = match at {
        Some(at) => format!("{}{block}{}", &text[..at], &text[at..]),
        None => format!("{}{n}{n}{}{n}", text.trim_end(), block.trim_end()),
    };
    let executable = header("azure-double");
    let package = out.find(&executable).ok_or("no `azure-double` package")?;
    let list = format!("dependencies = [{n}");
    let open = out[package..]
        .find(&list)
        .map(|at| package + at + list.len())
        .ok_or("the `azure-double` package lists no dependencies")?;
    let close = out[open..]
        .find(&format!("]{n}"))
        .map(|at| open + at)
        .ok_or("the `azure-double` dependency list isn't closed")?;
    let entry = format!(" \"{dir}\",{n}");
    let mut insert = close;
    let mut offset = open;
    for line in out[open..close].split_inclusive('\n') {
        let name = line.trim().trim_end_matches(',').trim_matches('"');
        if name > dir.as_str() {
            insert = offset;
            break;
        }
        offset += line.len();
    }
    out.insert_str(insert, &entry);
    Ok(out)
}

/// The index of the first line in `lines` from `from` that opens a list with `[` alone, and of
/// the line that closes it.
fn quoted_list(lines: &[&str], from: usize) -> Option<(usize, usize)> {
    let open = from + lines[from..].iter().position(|line| line.trim() == "[")?;
    let close = open
        + lines[open..]
            .iter()
            .position(|line| line.trim().starts_with(']'))?;
    Some((open, close))
}

/// Rewrites the lines between `open` and `close` as `items`, sorted, each on its own line with
/// the indent of the first item, a comma after all but the last unless the last had one.
fn rewritten(lines: &[&str], open: usize, close: usize, mut items: Vec<String>, n: &str) -> String {
    let old = &lines[open + 1..close];
    let indent: String = old
        .first()
        .map(|line| line.chars().take_while(|c| *c == ' ').collect())
        .unwrap_or_default();
    let trailing = old
        .last()
        .is_some_and(|line| line.trim_end().ends_with(','));
    items.sort();
    let count = items.len();
    let mut body = String::new();
    for (index, item) in items.iter().enumerate() {
        let comma = if index + 1 < count || trailing {
            ","
        } else {
            ""
        };
        let _ = write!(body, "{indent}\"{item}\"{comma}{n}");
    }
    format!(
        "{}{body}{}",
        lines[..=open].concat(),
        lines[close..].concat()
    )
}

/// The registry test with the new service among those that start with no selection.
fn started(text: &str, names: &Names) -> Result<String, String> {
    let n = ending(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let found = lines
        .iter()
        .position(|line| line.contains(STARTED_TEST))
        .ok_or(format!("no `{STARTED_TEST}`"))?;
    let (open, close) =
        quoted_list(&lines, found).ok_or("the test has no list of started services")?;
    let mut items: Vec<String> = lines[open + 1..close]
        .iter()
        .map(|line| {
            line.trim()
                .trim_end_matches(',')
                .trim_matches('"')
                .to_owned()
        })
        .collect();
    if items.contains(&names.short) {
        return Err(format!("`{}` already starts", names.short));
    }
    items.push(names.short.clone());
    Ok(rewritten(&lines, open, close, items, n))
}

/// The tests crate root with the service's test module declared, in name order.
fn declared(text: &str, names: &Names) -> Result<String, String> {
    let n = ending(text);
    let line = format!("mod {};", names.module);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.iter().any(|existing| existing.trim_end() == line) {
        return Err(format!("`{line}` is already declared"));
    }
    // The modules after `mod support;` and its blank line are in name order.
    let modules: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, existing)| {
            existing.starts_with("mod ") && existing.trim_end() != "mod support;"
        })
        .map(|(index, _)| index)
        .collect();
    let last = *modules.last().ok_or("no test modules")?;
    let at = modules
        .iter()
        .copied()
        .find(|index| lines[*index].trim_end() > line.as_str())
        .unwrap_or(last + 1);
    Ok(format!(
        "{}{line}{n}{}",
        lines[..at].concat(),
        lines[at..].concat()
    ))
}

/// The provider crate's manifest.
fn manifest(names: &Names) -> String {
    let description = toml::Value::String(format!("{} provider for Azure Double", names.name));
    format!(
        "[package]
name = \"{directory}\"
version = \"0.1.0\"
description = {description}
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
publish.workspace = true

[package.metadata.azure-double]
# This crate declares a provider with `declaration()`. The azure-double build calls it.
provider = true

[dependencies]
{PROVIDER} = {{ version = \"0.1.0\", path = \"../{PROVIDER}\" }}

[lints]
workspace = true
",
        directory = names.directory,
    )
}

/// The provider crate's library: a declaration of the service that serves no route.
fn library(names: &Names) -> String {
    // Constants keep the call one short line whatever the names' lengths, as rustfmt leaves it.
    format!(
        "//! The `{short}` provider for Azure Double.
//!
//! Registration declares the service before its build. It serves no route, so a request
//! for it is answered `501` until the build adds its routes.

use azure_double_provider::registry::{{Built, Declaration}};

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = {name:?};

/// The service's one-line summary.
const SUMMARY: &str = {summary:?};

/// The service `{short}`. It serves no route.
#[must_use]
pub fn declaration() -> Declaration {{
    Declaration::new(NAME, SUMMARY, |_| Ok(Built::new()))
}}
",
        short = names.short,
        name = names.short,
        summary = format!("{}.", names.name),
    )
}

/// The service's test module, which its build fills.
fn module(names: &Names) -> String {
    format!(
        "//! The HTTP tests of the `{}` service. The service registry lists this file among the
//! service's paths, so its build adds its tests here without changing the shared list of test
//! modules in `main.rs`.
",
        names.short
    )
}

/// The `register-service` step's defects: the output starts from the protocol crates' commit
/// and resolves the scope's service, and its commit changes only the registration files of one
/// new, well-formed entry for that service, whose provider crate the executable links, each
/// exactly as registration generates it from the protocol crates' commit.
pub(crate) fn check<'v>(
    output: &Value,
    root: &Path,
    input: &dyn Fn(&str) -> Option<&'v Value>,
) -> Vec<Defect> {
    let mut defects: Vec<Defect> = ["select-scope", "build-protocol-crates"]
        .into_iter()
        .filter(|name| input(name).is_none())
        .map(|name| defect("input-missing", name))
        .collect();
    let (Some(scope), Some(crates)) = (input("select-scope"), input("build-protocol-crates"))
    else {
        return defects;
    };
    let (base, commit) = (text(output, "base"), text(output, "commit"));
    let service = text(scope, "service").trim();
    if text(output, "service") != service {
        defects.push(defect(
            "service-mismatch",
            format!(
                "the output registers `{}`, not the scope's `{service}`",
                text(output, "service")
            ),
        ));
    }
    let holding = text(crates, "commit");
    if base != holding {
        defects.push(defect(
            "base-mismatch",
            format!(
                "the registration starts from {base}, not the protocol crates' commit {holding}"
            ),
        ));
    }
    if !late::commit_id(base) || !late::commit_id(commit) {
        return defects;
    }
    if late::git(root, &["merge-base", "--is-ancestor", base, commit]).is_err() {
        defects.push(defect(
            "registration-unrooted",
            format!("{commit} doesn't descend from {base}"),
        ));
        return defects;
    }
    let registries =
        registry_at(root, base).and_then(|before| Ok((before, registry_at(root, commit)?)));
    let (before, after) = match registries {
        Ok(found) => found,
        Err(error) => {
            defects.push(defect("registry-unreadable", error));
            return defects;
        }
    };
    let short = text(output, "short");
    if after.serving(service) != Some(short) {
        defects.push(defect(
            "service-unregistered",
            format!("the registry at {commit} doesn't serve `{service}` as `{short}`"),
        ));
        return defects;
    }
    if text(output, "provider_crate") != after.provider_crate(short).unwrap_or_default() {
        defects.push(defect(
            "provider-crate-mismatch",
            format!("the output's `provider_crate` isn't the registry's for `{short}`"),
        ));
    }
    if !after.owns_acceptance(short) {
        defects.push(defect(
            "acceptance-unowned",
            format!(
                "`{short}` doesn't list `{}` in its paths at {commit}",
                registry::acceptance(short)
            ),
        ));
    }
    if let Some(scenarios) = input("write-and-validate-scenarios") {
        let described = text(scenarios, "service");
        if after.serving(described) != Some(short) {
            defects.push(defect(
                "scenarios-unserved",
                format!("the scenarios' service `{described}` doesn't resolve to `{short}`"),
            ));
        }
    }
    defects.extend(changes(
        root,
        (base, commit),
        service,
        short,
        &before,
        &after,
    ));
    defects
}

/// The defects of the registration's changes from `base` to `commit`: for a service the
/// registry served at `base`, none but the acceptance folder its entry lacked, and otherwise
/// only the registration files of one new entry for `short`, whose provider crate the
/// executable links.
fn changes(
    root: &Path,
    (base, commit): (&str, &str),
    service: &str,
    short: &str,
    before: &Registry,
    after: &Registry,
) -> Vec<Defect> {
    let files = match late::changed(root, base, commit) {
        Ok(files) => files,
        Err(error) => return vec![defect("diff-failed", format!("{base}...{commit}: {error}"))],
    };
    if before.serving(service).is_some() {
        let claims = !before.owns_acceptance(short) && after.owns_acceptance(short);
        let mut defects: Vec<Defect> = files
            .into_iter()
            .filter(|file| !claims || file != registry::PATH)
            .map(|file| defect("path-not-owned", file))
            .collect();
        if claims {
            defects.extend(reclaimed(root, (base, commit), short));
        }
        return defects;
    }
    let mut defects = Vec::new();
    let names = Names::of(service);
    let allowed = names.files();
    defects.extend(
        files
            .into_iter()
            .filter(|file| !allowed.contains(file))
            .map(|file| defect("path-not-owned", file)),
    );
    if let Some(reason) = names.invalid() {
        defects.push(defect("short-invalid", reason));
    }
    defects.extend(entry_defects(root, base, commit, &names, short));
    defects.extend(regenerated(root, (base, commit), &names));
    defects.extend(after.duplicates());
    match late::declared_crate(root, commit, &names.directory) {
        Ok(true) => {}
        Ok(false) => defects.push(defect(
            "crate-undeclared",
            format!(
                "{EXECUTABLE} at {commit} doesn't link crates/{}",
                names.directory
            ),
        )),
        Err(error) => defects.push(defect("provider-manifest", error)),
    }
    defects
}

/// The defect of a registry at `commit` that differs from the one at `base` by more than the
/// acceptance folder registration adds to `short`.
fn reclaimed(root: &Path, (base, commit): (&str, &str), short: &str) -> Option<Defect> {
    let at = |commit: &str| {
        late::text_at(root, commit, registry::PATH)?
            .ok_or(format!("{} at {commit}: no such file", registry::PATH))
    };
    match at(base).and_then(|before| Ok((claimed(&before, short)?, at(commit)?))) {
        Ok((expected, found)) if expected == found => None,
        Ok(_) => Some(defect(
            "registration-differs",
            format!(
                "{} at {commit} isn't the file registration writes",
                registry::PATH
            ),
        )),
        Err(error) => Some(defect("registration-differs", error)),
    }
}

/// The defects of the registration files at `commit` that differ from the files registration
/// generates for `names` from `base`, byte for byte.
fn regenerated(root: &Path, (base, commit): (&str, &str), names: &Names) -> Vec<Defect> {
    let read = |file: &str| {
        late::text_at(root, base, file)?.ok_or(format!("{file} at {base}: no such file"))
    };
    let expected = match generated(names, &read) {
        Ok(files) => files,
        Err(error) => return vec![defect("registration-ungenerated", error)],
    };
    let mut defects = Vec::new();
    for (file, contents) in expected {
        match late::text_at(root, commit, &file) {
            Ok(Some(found)) if found == contents => {}
            Ok(_) => defects.push(defect(
                "registration-differs",
                format!("{file} at {commit} isn't the file registration writes"),
            )),
            Err(error) => defects.push(defect("registration-differs", error)),
        }
    }
    defects
}

/// The defects of the registry change from `base` to `commit`: it appends exactly one entry,
/// for `short`, with the names registration derives, the provider crate, the four standard
/// paths at most, and no `spec` pin, and leaves every other entry as it was.
fn entry_defects(root: &Path, base: &str, commit: &str, names: &Names, short: &str) -> Vec<Defect> {
    let entries = |at: &str| {
        late::text_at(root, at, registry::PATH).and_then(|file| {
            azure_double_service_registry::services(&file.unwrap_or_default())
                .map_err(|error| format!("{} at {at} {error}", registry::PATH))
        })
    };
    let (before, after) = match entries(base).and_then(|before| Ok((before, entries(commit)?))) {
        Ok(found) => found,
        Err(error) => return vec![defect("registry-unreadable", error)],
    };
    let changed = || {
        defect(
            "registry-changed",
            "registration appends one entry and changes no other",
        )
    };
    if after.len() != before.len() + 1 || after[..before.len()] != before[..] {
        return vec![changed()];
    }
    let Some(added) = after.last() else {
        return vec![changed()];
    };
    let mut defects = Vec::new();
    let mut malformed = |detail: String| defects.push(defect("entry-malformed", detail));
    if short != names.short || added["short"].as_str() != Some(names.short.as_str()) {
        malformed(format!(
            "the short name is `{}`, not `{short}`",
            names.short
        ));
    }
    if added["name"].as_str().map(str::trim) != Some(names.name.as_str()) {
        malformed(format!("the name isn't the scope's `{}`", names.name));
    }
    if added["provider_crate"].as_str() != Some(names.directory.as_str()) {
        malformed(format!("the provider crate isn't `{}`", names.directory));
    }
    if !added["spec"].is_badvalue() {
        malformed("a new entry has no `spec` pin; the build adds it".to_owned());
    }
    let standard = names.paths();
    for path in added["paths"].as_vec().map_or(&[][..], Vec::as_slice) {
        let path = path.as_str().unwrap_or_default();
        if !standard.iter().any(|allowed| allowed == path) {
            malformed(format!(
                "`{path}` isn't one of the paths registration lists"
            ));
        }
    }
    defects
}
