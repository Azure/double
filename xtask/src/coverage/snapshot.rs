//! The operations snapshot: each pinned specification's operations, read once from the pin's
//! repository and checked in, so the coverage check runs offline.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use azure_double_service_registry::SPECS;

use super::pins::{Pin, under};

/// GitHub's raw file host, which serves a file under its repository and commit.
const RAW: &str = "https://raw.githubusercontent.com";
/// GitHub's API for a repository, whose `contents` lists a folder without a sign-in.
const REPOSITORIES: &str = "https://api.github.com/repos";
/// The HTTP methods a path item of an `OpenAPI` 2.0 document can hold, in lowercase.
const METHODS: [&str; 7] = ["get", "put", "post", "patch", "delete", "head", "options"];

/// One operation of a specification file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Operation {
    pub(crate) id: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) file: String,
    /// The line of the operation's `operationId` in the file.
    pub(crate) line: u64,
}

/// One pinned specification as the snapshot records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) short: String,
    pub(crate) repository: String,
    pub(crate) commit: String,
    pub(crate) api_version: String,
    pub(crate) files: Vec<String>,
    /// The paths whose operations the entry holds, for each file that the pin counts in part.
    pub(crate) only_paths: BTreeMap<String, Vec<String>>,
    /// The paths of each area whose operations the entry holds, when the pin counts by area.
    pub(crate) areas: BTreeMap<String, Vec<String>>,
    /// The files that the pin leaves out of a stable version newer than a pinned file's own, in the
    /// same surface at the pinned commit.
    pub(crate) newer_stable: Vec<String>,
    /// The `info.version` of each pinned file in an area's version folder, such as `7.2-preview`
    /// for a file in `7.2`, whose folder doesn't say whether it is a preview.
    pub(crate) info_versions: BTreeMap<String, String>,
    pub(crate) operations: Vec<Operation>,
}

impl Spec {
    /// The API version of the pinned or newer stable `file`: its `info.version` in an area's
    /// folder, else its version folder, else the pin's version.
    pub(crate) fn version<'s>(&'s self, file: &'s str) -> &'s str {
        self.info_versions
            .get(file)
            .map(String::as_str)
            .or_else(|| file_version(file))
            .unwrap_or(&self.api_version)
    }

    /// Whether the snapshot entry was read for `pin`'s repository, commit, version, files, paths,
    /// and areas.
    pub(crate) fn matches(&self, pin: &Pin) -> bool {
        self.short == pin.short
            && self.repository == pin.repository
            && self.commit == pin.commit
            && self.api_version == pin.api_version
            && self.files == pin.files
            && self.only_paths == pin.only_paths
            && self.areas == pin.areas
    }

    /// The name of the area that holds the operations at `path`, when the pin counts by area.
    pub(crate) fn area_of(&self, path: &str) -> Option<&str> {
        self.areas
            .iter()
            .find(|(_, paths)| paths.iter().any(|one| one == path))
            .map(|(area, _)| area.as_str())
    }
}

/// Writes `specs` as the snapshot's JSON text, ending with a newline.
pub(crate) fn to_text(specs: &[Spec]) -> String {
    let services: Vec<Value> = specs
        .iter()
        .map(|spec| {
            let operations: Vec<Value> = spec
                .operations
                .iter()
                .map(|operation| {
                    json!({
                        "id": operation.id,
                        "method": operation.method,
                        "path": operation.path,
                        "file": operation.file,
                        "line": operation.line,
                    })
                })
                .collect();
            let mut service = json!({
                "short": spec.short,
                "commit": spec.commit,
                "api_version": spec.api_version,
                "files": spec.files,
                "newer_stable": spec.newer_stable,
                "operations": operations,
            });
            if spec.repository != SPECS {
                service["repository"] = json!(spec.repository);
            }
            if !spec.only_paths.is_empty() {
                service["only_paths"] = json!(spec.only_paths);
            }
            if !spec.info_versions.is_empty() {
                service["info_versions"] = json!(spec.info_versions);
            }
            if !spec.areas.is_empty() {
                service["areas"] = json!(spec.areas);
            }
            service
        })
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "services": services }))
        .unwrap_or_else(|error| unreachable!("a JSON value always serializes: {error}"));
    text + "\n"
}

/// Reads the snapshot's JSON text.
pub(crate) fn from_text(text: &str) -> Result<Vec<Spec>, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("The operations snapshot isn't JSON: {error}."))?;
    let malformed = || {
        "The operations snapshot doesn't have the shape `cargo xtask coverage --refresh` writes. Run it again.".to_owned()
    };
    let string = |value: &Value, key: &str| value[key].as_str().map(str::to_owned);
    value["services"]
        .as_array()
        .ok_or_else(malformed)?
        .iter()
        .map(|service| {
            let operations = service["operations"]
                .as_array()
                .ok_or_else(malformed)?
                .iter()
                .map(|operation| {
                    Some(Operation {
                        id: string(operation, "id")?,
                        method: string(operation, "method")?,
                        path: string(operation, "path")?,
                        file: string(operation, "file")?,
                        line: operation["line"].as_u64()?,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(malformed)?;
            let strings = |key: &str| {
                service[key]
                    .as_array()?
                    .iter()
                    .map(|file| file.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            };
            let files = strings("files").ok_or_else(malformed)?;
            let paths = |key: &str| match &service[key] {
                Value::Null => Some(BTreeMap::new()),
                paths => serde_json::from_value(paths.clone()).ok(),
            };
            let only_paths = paths("only_paths").ok_or_else(malformed)?;
            let areas = paths("areas").ok_or_else(malformed)?;
            let info_versions: BTreeMap<String, String> = match &service["info_versions"] {
                Value::Null => BTreeMap::new(),
                versions => serde_json::from_value(versions.clone())
                    .ok()
                    .ok_or_else(malformed)?,
            };
            if info_versions.keys().any(|file| !files.contains(file)) {
                return Err(malformed());
            }
            let repository = match &service["repository"] {
                Value::Null => SPECS.to_owned(),
                repository => repository.as_str().ok_or_else(malformed)?.to_owned(),
            };
            let newer_stable = strings("newer_stable").ok_or_else(malformed)?;
            // The page names each of these files with its version and says that it isn't pinned.
            if newer_stable
                .iter()
                .any(|file| files.contains(file) || file_version(file).is_none())
            {
                return Err(malformed());
            }
            Ok(Spec {
                short: string(service, "short").ok_or_else(malformed)?,
                repository,
                commit: string(service, "commit").ok_or_else(malformed)?,
                api_version: string(service, "api_version").ok_or_else(malformed)?,
                newer_stable,
                info_versions,
                files,
                only_paths,
                areas,
                operations,
            })
        })
        .collect()
}

/// Reads each pin's specification files and newer stable versions through `fetch`, which returns
/// the body of a URL. Each file sits in the folder of its own version, which may differ from the
/// pin's `api_version`, such as a resource-manager file beside a data-plane one, so each file is
/// compared with the stable versions of its own surface. A file in an area's folder has the version
/// of its `info.version`, so a preview file is behind a stable file in its own version folder.
pub(crate) fn refresh(
    pins: &[Pin],
    fetch: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Vec<Spec>, String> {
    pins.iter()
        .map(|pin| {
            let mut operations = Vec::new();
            let mut newer_stable: Vec<String> = Vec::new();
            let mut info_versions = BTreeMap::new();
            for file in &pin.files {
                let text = fetch(&raw(pin, file))?;
                operations.extend(counted_in(pin, file, &text)?);
                let folder = location(file).ok_or_else(|| {
                    format!(
                        "The specification file {file} isn't in a `stable/<version>/`, `preview/<version>/`, `specification/<area>/<version>/`, or `openapi/v<version>/` folder, where the version of an area or of `openapi` starts with a digit."
                    )
                })?;
                if folder.kind == Kind::Area {
                    info_versions.insert(file.clone(), info_version(file, &text)?);
                }
                let folder = Location {
                    version: info_versions.get(file).map_or(folder.version, String::as_str),
                    ..folder
                };
                for missing in newer_than(&folder, pin, fetch)? {
                    if !newer_stable.contains(&missing) {
                        newer_stable.push(missing);
                    }
                }
            }
            if let Some((area, path)) = without_operation(pin, &operations) {
                return Err(format!(
                    "The spec pin of {} gives the area {area} the path `{path}` in `areas`, but the pinned files have no operation there.",
                    pin.short
                ));
            }
            Ok(Spec {
                short: pin.short.clone(),
                repository: pin.repository.clone(),
                commit: pin.commit.clone(),
                api_version: pin.api_version.clone(),
                files: pin.files.clone(),
                only_paths: pin.only_paths.clone(),
                areas: pin.areas.clone(),
                newer_stable,
                info_versions,
                operations,
            })
        })
        .collect()
}

/// The URL of the text of `file` at the commit of `pin`.
fn raw(pin: &Pin, file: &str) -> String {
    format!("{RAW}/{}/{}/{file}", pin.repository, pin.commit)
}

/// The operations of `file`, whose text is `text`, that `pin` counts, in file order. A path in the
/// pin's `only_paths` without an operation is an error, so that a mistyped path can't leave
/// operations out unseen.
fn counted_in(pin: &Pin, file: &str, text: &str) -> Result<Vec<Operation>, String> {
    let mut operations = operations_in(file, text)?;
    let empty = pin.only_paths.get(file).and_then(|paths| {
        paths.iter().find(|only| {
            !operations
                .iter()
                .any(|operation| under(only, &operation.path))
        })
    });
    if let Some(only) = empty {
        return Err(format!(
            "The spec pin of {} gives {file} the path `{only}` in `only_paths`, but the file has no operation there.",
            pin.short
        ));
    }
    operations.retain(|operation| pin.counts(file, &operation.path));
    Ok(operations)
}

/// The first path in the pin's `areas` that none of `operations` has, with its area.
fn without_operation<'p>(pin: &'p Pin, operations: &[Operation]) -> Option<(&'p str, &'p str)> {
    pin.areas
        .iter()
        .flat_map(|(area, paths)| paths.iter().map(move |path| (area.as_str(), path.as_str())))
        .find(|(_, path)| !operations.iter().any(|operation| operation.path == *path))
}

/// The files that `pin` leaves out of the newest stable version that is newer than `folder`'s own
/// and that the pin doesn't hold whole, or none without such a version. They can be other files
/// than the pinned one, such as `DiskRP.json` for `ComputeRP.json`.
fn newer_than(
    folder: &Location<'_>,
    pin: &Pin,
    fetch: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    let contents = |path: &str| {
        fetch(&format!(
            "{REPOSITORIES}/{}/contents/{path}?ref={}",
            pin.repository, pin.commit
        ))
    };
    if folder.kind == Kind::Preview
        && !names_in(&contents(folder.surface)?, "dir")?
            .iter()
            .any(|name| name == "stable")
    {
        return Ok(Vec::new());
    }
    let parent = match folder.kind {
        Kind::Stable | Kind::Preview => format!("{}/stable", folder.surface),
        Kind::Area | Kind::Release => folder.surface.to_owned(),
    };
    let written_as = if folder.kind == Kind::Release {
        "yaml"
    } else {
        "json"
    };
    let mut versions = names_in(&contents(&parent)?, "dir")?;
    versions.retain(|version| newer(version, folder.version) == Ordering::Greater);
    versions.sort_by(|left, right| newer(right, left));
    for version in versions {
        let path = format!("{parent}/{version}");
        let mut files = names_in(&contents(&path)?, "file")?;
        files.retain(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(written_as))
        });
        if files.is_empty() {
            return Err(format!(
                "The folder {path} holds no specification file, so the task can't tell whether the pin of {} is behind it.",
                pin.short
            ));
        }
        let mut missing: Vec<String> = files
            .iter()
            .map(|name| format!("{path}/{name}"))
            .filter(|file| !pin.files.contains(file))
            .collect();
        if folder.kind == Kind::Area {
            let mut stable = Vec::new();
            for file in missing {
                if !is_preview(&file, &fetch(&raw(pin, &file))?)? {
                    stable.push(file);
                }
            }
            missing = stable;
        }
        if !missing.is_empty() {
            return Ok(missing);
        }
    }
    Ok(Vec::new())
}

/// Whether `text`, the specification `file`, gives a preview version in its `info.version`, such as
/// `7.2-preview`. Only the document says so in an area's version folder, `7.2`.
fn is_preview(file: &str, text: &str) -> Result<bool, String> {
    Ok(info_version(file, text)?.contains("-preview"))
}

/// The `info.version` of `text`, the specification `file`.
fn info_version(file: &str, text: &str) -> Result<String, String> {
    document(file, text)?["info"]["version"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "The specification {file} has no `info.version`, so the task can't tell whether it is a stable version."
            )
        })
}

/// Returns the body of `url` from `curl`, which fails on an HTTP error.
pub(crate) fn curl(url: &str) -> Result<String, String> {
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--header", "Accept: application/json"])
        .arg(url)
        .output()
        .map_err(|error| format!("Couldn't start curl to read {url}: {error}."))?;
    if !output.status.success() {
        return Err(format!(
            "curl couldn't read {url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("The body of {url} isn't UTF-8: {error}."))
}

/// The JSON document `text`, which `file` names. Some specifications start with a byte order mark,
/// which JSON doesn't allow.
fn document(file: &str, text: &str) -> Result<Value, String> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|error| format!("The specification {file} isn't JSON: {error}."))
}

/// Whether `file` is a YAML document.
pub(crate) fn is_yaml(file: &str) -> bool {
    Path::new(file)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("yaml"))
}

/// The operations of the `OpenAPI` document `text`, which `file` names, in file order.
pub(crate) fn operations_in(file: &str, text: &str) -> Result<Vec<Operation>, String> {
    if is_yaml(file) {
        return yaml_operations(file, text);
    }
    let document = document(file, text)?;
    let mut operations = Vec::new();
    for key in ["paths", "x-ms-paths"] {
        let Some(paths) = document[key].as_object() else {
            continue;
        };
        for (path, item) in paths {
            for method in METHODS {
                let Some(id) = item[method]["operationId"].as_str() else {
                    continue;
                };
                operations.push(Operation {
                    id: id.to_owned(),
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                    file: file.to_owned(),
                    line: line_of(text, id).ok_or_else(|| {
                        format!("The specification {file} has no `operationId` line for {id}.")
                    })?,
                });
            }
        }
    }
    operations.sort_by_key(|operation| operation.line);
    Ok(operations)
}

/// The operations of the `OpenAPI` 3.0 document `text`, which `file` names, in file order. It reads
/// the lines of a document whose mappings are indented by two spaces for each level, as Microsoft
/// Graph's is, because that document is too large to parse whole. A method without an `operationId`
/// is an error, so that an operation the task can't read doesn't go missing unseen.
fn yaml_operations(file: &str, text: &str) -> Result<Vec<Operation>, String> {
    let mut operations = Vec::new();
    let mut in_paths = false;
    let mut path = None;
    let mut method: Option<String> = None;
    let mut unnamed = None;
    for (index, line) in text.lines().enumerate() {
        let entry = line.trim_start_matches(' ');
        if entry.is_empty() || entry.starts_with('#') {
            continue;
        }
        let indent = line.len() - entry.len();
        if indent <= 4 && unnamed.is_some() {
            break;
        }
        match indent {
            0 => in_paths = entry.trim_end() == "paths:",
            2 if in_paths => {
                path = yaml_key(entry).filter(|key| key.starts_with('/'));
                method = None;
            }
            4 if in_paths => {
                method = yaml_key(entry).filter(|key| METHODS.contains(&key.as_str()));
                unnamed = method.as_ref().map(|_| index + 1);
            }
            6 if in_paths => {
                let Some(id) = entry.strip_prefix("operationId: ") else {
                    continue;
                };
                let (Some(path), Some(method)) = (&path, &method) else {
                    continue;
                };
                unnamed = None;
                operations.push(Operation {
                    id: id.trim_end().to_owned(),
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                    file: file.to_owned(),
                    line: u64::try_from(index + 1).unwrap_or(u64::MAX),
                });
            }
            _ => {}
        }
    }
    if let Some(line) = unnamed {
        return Err(format!(
            "The specification {file} has a method on line {line} without an `operationId` that the task can read."
        ));
    }
    if operations.is_empty() {
        return Err(format!(
            "The specification {file} has no operation that the task can read. Its mappings must be indented by two spaces for each level."
        ));
    }
    Ok(operations)
}

/// The key that `entry` gives a nested mapping, such as `/users:`, or `None` when it isn't such an
/// entry. A key in single quotes writes each quote it holds twice.
fn yaml_key(entry: &str) -> Option<String> {
    let key = entry.trim_end().strip_suffix(':')?;
    let quoted = key
        .strip_prefix('\'')
        .and_then(|key| key.strip_suffix('\''));
    Some(quoted.map_or_else(|| key.to_owned(), |key| key.replace("''", "'")))
}

/// The 1-based line that holds the `operationId` key with the value `id`.
fn line_of(text: &str, id: &str) -> Option<u64> {
    let quoted = format!("\"{id}\"");
    let index = text
        .lines()
        .position(|line| line.contains("\"operationId\"") && line.contains(&quoted))?;
    u64::try_from(index + 1).ok()
}

/// The folder that holds a specification file's version folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Stable,
    Preview,
    /// The folder of an area, such as `specification/git`, which holds stable and preview versions
    /// alike.
    Area,
    /// The folder `openapi`, which holds the version folders of one API, such as `v1.0` and `beta`.
    Release,
}

/// Where a specification file sits: the surface folder, which holds its `stable` and `preview`
/// folders, is its area's folder, or is the folder `openapi`, the kind of folder, and the version
/// folder within it.
struct Location<'f> {
    surface: &'f str,
    kind: Kind,
    version: &'f str,
}

/// The location of `file`, from the last `stable/<version>/` or `preview/<version>/` folder in its
/// path, or else from its `specification/<area>/<version>/` or `openapi/v<version>/` folder, or none
/// when it sits in none of them.
fn location(file: &str) -> Option<Location<'_>> {
    let staged = file.rmatch_indices('/').find_map(|(index, _)| {
        let rest = &file[index + 1..];
        let (kind, after) = rest.split_once('/')?;
        let kind = match kind {
            "stable" => Kind::Stable,
            "preview" => Kind::Preview,
            _ => return None,
        };
        let (version, _) = after.split_once('/')?;
        (!version.is_empty()).then_some(Location {
            surface: &file[..index],
            kind,
            version,
        })
    });
    staged.or_else(|| {
        let (folder, _) = file.rsplit_once('/')?;
        let (surface, version) = folder.rsplit_once('/')?;
        let numbered = |version: &str| version.starts_with(|first: char| first.is_ascii_digit());
        if surface == "openapi" && version.strip_prefix('v').is_some_and(numbered) {
            return Some(Location {
                surface,
                kind: Kind::Release,
                version,
            });
        }
        let area = surface.strip_prefix("specification/")?;
        (!area.contains('/') && numbered(version)).then_some(Location {
            surface,
            kind: Kind::Area,
            version,
        })
    })
}

/// The API version of `file`, from the version folder that holds it.
pub(crate) fn file_version(file: &str) -> Option<&str> {
    location(file).map(|location| location.version)
}

/// Whether `file` sits in an area's version folder, whose name doesn't say whether it is a
/// preview.
pub(crate) fn in_area(file: &str) -> bool {
    location(file).is_some_and(|location| location.kind == Kind::Area)
}

/// The title of the API that `file` specifies, from the folder that holds its `stable` or `preview`
/// folder, or from its area's folder: its words apart and capitalized, without a `Microsoft.`
/// prefix, such as `Blob Storage` for `Microsoft.BlobStorage`. An area can have several files, so
/// one whose name differs from its area's adds that name, such as `Distributed Task: Task Agent`.
/// `None` when no folder gives the API a name, as `openapi` doesn't.
pub(crate) fn api_title(file: &str) -> Option<String> {
    let location = location(file).filter(|location| location.kind != Kind::Release)?;
    let title = folder_title(location.surface);
    let name = file.rsplit('/').next().unwrap_or(file);
    let part = folder_title(name.strip_suffix(".json").unwrap_or(name));
    if location.kind == Kind::Area && part != title {
        return Some(format!("{title}: {part}"));
    }
    Some(title)
}

/// The folder of the area that `file` specifies, such as `specification/git`, or none when the
/// file's version folder isn't directly in an area's folder.
pub(crate) fn area(file: &str) -> Option<&str> {
    let location = location(file)?;
    (location.kind == Kind::Area).then_some(location.surface)
}

/// The API's name from the last segment of `surface`, with a space before each capital letter
/// that follows a lowercase one.
pub(crate) fn folder_title(surface: &str) -> String {
    let folder = surface.rsplit('/').next().unwrap_or(surface);
    let name = folder.strip_prefix("Microsoft.").unwrap_or(folder);
    let mut title = String::new();
    let mut after_lowercase = false;
    for (index, letter) in name.chars().enumerate() {
        if index == 0 {
            title.push(letter.to_ascii_uppercase());
        } else {
            if after_lowercase && letter.is_ascii_uppercase() {
                title.push(' ');
            }
            title.push(letter);
        }
        after_lowercase = letter.is_ascii_lowercase();
    }
    title
}

/// The names in a contents listing of the entries of the type `kind`, such as `dir`.
fn names_in(listing: &str, kind: &str) -> Result<Vec<String>, String> {
    let entries: Value = serde_json::from_str(listing)
        .map_err(|error| format!("The folder listing isn't JSON: {error}."))?;
    let entries = entries
        .as_array()
        .ok_or("The folder listing isn't a list of entries.")?;
    Ok(entries
        .iter()
        .filter(|entry| entry["type"] == kind)
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .collect())
}

/// Orders two API versions. A date version, such as `2026-04-01`, is newer than a numbered one,
/// such as `7.6`. Dates compare as text and numbers compare part by part. A version with a
/// suffix, such as `2026-05-01-preview` or `7.6-preview.1`, comes just before the same version
/// without one, and suffixes compare part by part. A leading `v`, as in `v1.0`, doesn't count, and a
/// version without a number, such as `beta`, is older than each numbered one.
pub(crate) fn newer(left: &str, right: &str) -> Ordering {
    fn parts(text: &str) -> Vec<u64> {
        text.split(['-', '.'])
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    }
    fn key(version: &str) -> (bool, Vec<u64>, bool, Vec<u64>) {
        let version = version.strip_prefix('v').unwrap_or(version);
        let (release, suffix) = version
            .match_indices('-')
            .find(|(index, _)| {
                version[index + 1..]
                    .bytes()
                    .next()
                    .is_some_and(|byte| byte.is_ascii_alphabetic())
            })
            .map_or((version, None), |(index, _)| {
                (&version[..index], Some(&version[index + 1..]))
            });
        let date = release.len() == 10
            && release
                .bytes()
                .enumerate()
                .all(|(index, byte)| matches!(index, 4 | 7) == (byte == b'-'));
        (
            date,
            parts(release),
            suffix.is_none(),
            suffix.map(parts).unwrap_or_default(),
        )
    }
    key(left).cmp(&key(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = r#"{
  "paths": {
    "/secrets/{name}": {
      "put": {
        "operationId": "SetSecret"
      },
      "get": {
        "operationId": "GetSecret"
      }
    }
  },
  "x-ms-paths": {
    "/secrets?restore": {
      "post": {
        "operationId": "RestoreSecret"
      }
    }
  }
}
"#;

    fn pin() -> Pin {
        Pin {
            service: "Vault".to_owned(),
            short: "vault".to_owned(),
            name: "Vault secrets".to_owned(),
            repository: SPECS.to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: vec!["specification/vault/stable/7.5/secrets.json".to_owned()],
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            optional_version: Vec::new(),
            endpoint_paths: Vec::new(),
            unpinned: Some(Vec::new()),
            complete_as_of: None,
            owns: Vec::new(),
        }
    }

    #[test]
    fn an_api_title_is_its_folder_in_capitalized_words() {
        for (folder, title) in [
            ("Microsoft.Resources/subscriptions", "Subscriptions"),
            ("data-plane/Secrets", "Secrets"),
            ("Microsoft.KeyVault/KeyVault", "Key Vault"),
            ("data-plane/Microsoft.BlobStorage", "Blob Storage"),
        ] {
            let file = format!("specification/{folder}/stable/2026-04-06/api.json");
            assert_eq!(api_title(&file).as_deref(), Some(title), "{file}");
        }
        for (file, title) in [
            ("git/7.1/git.json", "Git"),
            ("distributedTask/7.1/task.json", "Distributed Task: Task"),
            (
                "distributedTask/7.1/taskAgent.json",
                "Distributed Task: Task Agent",
            ),
        ] {
            let file = format!("specification/{file}");
            assert_eq!(api_title(&file).as_deref(), Some(title), "{file}");
        }
        assert_eq!(api_title("specification/api.json"), None);
        assert_eq!(api_title("openapi/v1.0/openapi.yaml"), None);
    }

    #[test]
    fn operations_are_read_in_file_order_with_their_lines() {
        let operations = operations_in("secrets.json", DOCUMENT).unwrap();
        let read: Vec<(&str, &str, &str, u64)> = operations
            .iter()
            .map(|operation| {
                (
                    operation.id.as_str(),
                    operation.method.as_str(),
                    operation.path.as_str(),
                    operation.line,
                )
            })
            .collect();

        assert_eq!(
            read,
            [
                ("SetSecret", "PUT", "/secrets/{name}", 5),
                ("GetSecret", "GET", "/secrets/{name}", 8),
                ("RestoreSecret", "POST", "/secrets?restore", 15),
            ]
        );
    }

    #[test]
    fn a_byte_order_mark_changes_no_operation() {
        let marked = format!("\u{feff}{DOCUMENT}");

        let operations = operations_in("secrets.json", &marked).unwrap();

        assert_eq!(operations.len(), 3);
        assert_eq!(operations, operations_in("secrets.json", DOCUMENT).unwrap());
    }

    #[test]
    fn date_versions_are_newer_than_numbered_ones() {
        assert_eq!(newer("2026-04-01", "7.6"), Ordering::Greater);
        assert_eq!(newer("7.6", "7.5"), Ordering::Greater);
        assert_eq!(newer("7.10", "7.9"), Ordering::Greater);
        assert_eq!(newer("2022-12-01", "2025-07-01"), Ordering::Less);
        assert_eq!(newer("2022-12-01", "2022-12-01"), Ordering::Equal);
        assert_eq!(newer("v2.0", "v1.0"), Ordering::Greater);
        assert_eq!(newer("beta", "v1.0"), Ordering::Less);
    }

    #[test]
    fn a_preview_version_comes_between_the_stable_ones_around_it() {
        assert_eq!(newer("2026-05-01-preview", "2026-05-01"), Ordering::Less);
        assert_eq!(newer("2026-05-01-preview", "2026-04-01"), Ordering::Greater);
        assert_eq!(newer("2026-05-01-preview", "7.6"), Ordering::Greater);
        assert_eq!(newer("7.6-preview.1", "7.5"), Ordering::Greater);
        assert_eq!(newer("7.6-preview.1", "7.6"), Ordering::Less);
        assert_eq!(newer("7.6-preview.2", "7.6-preview.1"), Ordering::Greater);
    }

    #[test]
    fn refresh_reads_each_file_and_its_newer_stable_version() {
        let fetch = |url: &str| -> Result<String, String> {
            match url {
                "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json" => Ok(DOCUMENT.to_owned()),
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/vault/stable?ref=0123456789abcdef0123456789abcdef01234567" => Ok(r#"[{"name":"7.5","type":"dir"},{"name":"2026-04-01","type":"dir"},{"name":"readme.md","type":"file"}]"#.to_owned()),
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/vault/stable/2026-04-01?ref=0123456789abcdef0123456789abcdef01234567" => Ok(r#"[{"name":"secrets.json","type":"file"}]"#.to_owned()),
                other => Err(format!("unexpected {other}")),
            }
        };

        let specs = refresh(&[pin()], &fetch).unwrap();

        assert_eq!(
            specs[0].newer_stable,
            ["specification/vault/stable/2026-04-01/secrets.json"]
        );
        assert_eq!(specs[0].operations.len(), 3);
        assert!(specs[0].matches(&pin()));
        assert_eq!(from_text(&to_text(&specs)).unwrap(), specs);
    }

    #[test]
    fn refresh_keeps_only_the_operations_under_the_pins_paths() {
        let file = pin().files.remove(0);
        let document = r#"{"paths": {
"/secrets/{name}": {"get": {
"operationId": "GetSecret"}},
"/keys/{name}": {"get": {
"operationId": "GetKey"}}}}"#;
        let fetch = |url: &str| -> Result<String, String> {
            Ok(if url.starts_with(RAW) {
                document
            } else {
                r#"[{"name":"7.5","type":"dir"}]"#
            }
            .to_owned())
        };
        let only = |paths: &[&str]| {
            let mut pin = pin();
            let paths = paths.iter().map(ToString::to_string).collect();
            pin.only_paths = BTreeMap::from([(file.clone(), paths)]);
            pin
        };

        let specs = refresh(&[only(&["/keys"])], &fetch).unwrap();

        let ids: Vec<&str> = specs[0]
            .operations
            .iter()
            .map(|one| one.id.as_str())
            .collect();
        assert_eq!(ids, ["GetKey"]);
        assert_eq!(from_text(&to_text(&specs)).unwrap(), specs);
        let shapeless = to_text(&specs).replace("\"/keys\"\n", "7\n");
        assert_eq!(
            from_text(&shapeless).unwrap_err(),
            "The operations snapshot doesn't have the shape `cargo xtask coverage --refresh` writes. Run it again."
        );
        assert!(specs[0].matches(&only(&["/keys"])));
        assert!(!specs[0].matches(&only(&["/keys", "/secrets"])));
        assert!(!specs[0].matches(&pin()));
        assert_eq!(
            refresh(&[only(&["/keys", "/certificates"])], &fetch).unwrap_err(),
            "The spec pin of vault gives specification/vault/stable/7.5/secrets.json the path `/certificates` in `only_paths`, but the file has no operation there."
        );
    }

    #[test]
    fn a_file_outside_a_version_folder_is_refused() {
        let fetch = |_: &str| Ok(DOCUMENT.to_owned());
        for file in [
            "specification/vault/beta/7.5/secrets.json",
            "specification/vault/server-9.1/secrets.json",
        ] {
            let mut pin = pin();
            pin.files = vec![file.to_owned()];

            assert_eq!(
                refresh(&[pin], &fetch).unwrap_err(),
                format!(
                    "The specification file {file} isn't in a `stable/<version>/`, `preview/<version>/`, `specification/<area>/<version>/`, or `openapi/v<version>/` folder, where the version of an area or of `openapi` starts with a digit."
                )
            );
        }
    }

    /// A pin of `specification/vault/7.1/secrets.json`, whose `info.version` is `7.1`, in the
    /// repository `Contoso/specs`, and a stub whose area folder also holds the version `7.2`, a
    /// newer one, `7.3`, and a server's own `server-9.1`. The file at `7.2` is stable, and the one at
    /// `7.3` has the document `newest`.
    fn area(newest: &str) -> (Pin, impl Fn(&str) -> Result<String, String>) {
        let mut pin = pin();
        pin.repository = "Contoso/specs".to_owned();
        pin.api_version = "7.1".to_owned();
        pin.files = vec!["specification/vault/7.1/secrets.json".to_owned()];
        let newest = newest.to_owned();
        let pinned = DOCUMENT.replacen('{', r#"{"info": {"version": "7.1"},"#, 1);
        let fetch = move |url: &str| -> Result<String, String> {
            Ok(match url {
                "https://raw.githubusercontent.com/Contoso/specs/0123456789abcdef0123456789abcdef01234567/specification/vault/7.1/secrets.json" => pinned.as_str(),
                "https://raw.githubusercontent.com/Contoso/specs/0123456789abcdef0123456789abcdef01234567/specification/vault/7.2/secrets.json" => r#"{"info": {"version": "7.2"}}"#,
                "https://raw.githubusercontent.com/Contoso/specs/0123456789abcdef0123456789abcdef01234567/specification/vault/7.3/secrets.json" => newest.as_str(),
                "https://api.github.com/repos/Contoso/specs/contents/specification/vault?ref=0123456789abcdef0123456789abcdef01234567" => r#"[{"name":"7.1","type":"dir"},{"name":"7.2","type":"dir"},{"name":"7.3","type":"dir"},{"name":"server-9.1","type":"dir"}]"#,
                "https://api.github.com/repos/Contoso/specs/contents/specification/vault/7.2?ref=0123456789abcdef0123456789abcdef01234567"
                | "https://api.github.com/repos/Contoso/specs/contents/specification/vault/7.3?ref=0123456789abcdef0123456789abcdef01234567" => r#"[{"name":"secrets.json","type":"file"}]"#,
                other => return Err(format!("unexpected {other}")),
            }
            .to_owned())
        };
        (pin, fetch)
    }

    #[test]
    fn refresh_reads_a_pin_of_another_repository() {
        let (pin, fetch) = area(r#"{"info": {"version": "7.3"}}"#);

        let specs = refresh(std::slice::from_ref(&pin), &fetch).unwrap();

        assert_eq!(specs[0].operations.len(), 3);
        assert_eq!(file_version(&specs[0].files[0]), Some("7.1"));
        assert_eq!(
            specs[0].newer_stable,
            ["specification/vault/7.3/secrets.json"]
        );
        assert_eq!(from_text(&to_text(&specs)).unwrap(), specs);
        assert!(specs[0].matches(&pin));
        let mut moved = pin;
        moved.repository = SPECS.to_owned();
        assert!(!specs[0].matches(&moved));
    }

    #[test]
    fn a_newer_preview_in_an_area_folder_is_skipped() {
        let (pin, fetch) = area(r#"{"info": {"version": "7.3-preview"}}"#);

        let specs = refresh(&[pin], &fetch).unwrap();

        assert_eq!(
            specs[0].newer_stable,
            ["specification/vault/7.2/secrets.json"]
        );
    }

    #[test]
    fn a_pinned_file_in_an_area_folder_without_a_version_is_refused() {
        let mut pin = pin();
        pin.files = vec!["specification/vault/7.1/secrets.json".to_owned()];
        let fetch = |_: &str| Ok(DOCUMENT.to_owned());

        assert_eq!(
            refresh(&[pin], &fetch).unwrap_err(),
            "The specification specification/vault/7.1/secrets.json has no `info.version`, so the task can't tell whether it is a stable version."
        );
    }

    #[test]
    fn a_newer_file_in_an_area_folder_without_a_version_is_refused() {
        let (pin, fetch) = area("{}");

        assert_eq!(
            refresh(&[pin], &fetch).unwrap_err(),
            "The specification specification/vault/7.3/secrets.json has no `info.version`, so the task can't tell whether it is a stable version."
        );
    }

    const YAML: &str = "openapi: 3.0.4
info:
  title: Directory
paths:
  /people:
    description: The people.
    get:
      tags:
        - people
      operationId: people.List
      parameters:
        - name: operationId
    post:
      operationId: people.Create
  '/people(name=''{name}'')':
    parameters:
      - name: name
    get:
      operationId: people.GetByName
  /places:
    get:
      operationId: places.List
components:
  /places:
    get:
      operationId: components.List
";

    #[test]
    fn a_yaml_document_gives_its_operations_in_file_order_with_their_lines() {
        let file = "openapi/v1.0/openapi.yaml";

        let operations = operations_in(file, YAML).unwrap();

        let read: Vec<(&str, &str, &str, u64)> = operations
            .iter()
            .map(|one| {
                (
                    one.id.as_str(),
                    one.method.as_str(),
                    one.path.as_str(),
                    one.line,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("people.List", "GET", "/people", 10),
                ("people.Create", "POST", "/people", 14),
                ("people.GetByName", "GET", "/people(name='{name}')", 19),
                ("places.List", "GET", "/places", 22),
            ]
        );
        assert_eq!(
            operations_in(file, "paths:\n    /people:\n        get:\n").unwrap_err(),
            "The specification openapi/v1.0/openapi.yaml has no operation that the task can read. Its mappings must be indented by two spaces for each level."
        );
        for rest in ["", "    post:\n      operationId: people.Create\n"] {
            let text =
                format!("paths:\n  /people:\n    get:\n      summary: Lists people.\n{rest}");
            assert_eq!(
                operations_in(file, &text).unwrap_err(),
                "The specification openapi/v1.0/openapi.yaml has a method on line 3 without an `operationId` that the task can read."
            );
        }
    }

    /// A pin of `openapi/v1.0/openapi.yaml` that counts the area `People` at `paths`.
    fn people(paths: &[&str]) -> Pin {
        let mut pin = pin();
        pin.api_version = "v1.0".to_owned();
        pin.files = vec!["openapi/v1.0/openapi.yaml".to_owned()];
        let paths = paths.iter().map(ToString::to_string).collect();
        pin.areas = BTreeMap::from([("People".to_owned(), paths)]);
        pin
    }

    #[test]
    fn refresh_keeps_only_the_operations_of_the_pins_areas() {
        let folders = |versions: &'static str| {
            move |url: &str| -> Result<String, String> {
                Ok(if url.starts_with(RAW) {
                    YAML
                } else if url.contains("/contents/openapi?") {
                    versions
                } else if url.contains("/contents/openapi/v2.0?") {
                    r#"[{"name":"openapi.yaml","type":"file"},{"name":"notes.json","type":"file"}]"#
                } else {
                    return Err(format!("unexpected {url}"));
                }
                .to_owned())
            }
        };
        let current = folders(r#"[{"name":"beta","type":"dir"},{"name":"v1.0","type":"dir"}]"#);
        let pin = people(&["/people"]);

        let specs = refresh(std::slice::from_ref(&pin), &current).unwrap();

        let ids: Vec<&str> = specs[0]
            .operations
            .iter()
            .map(|one| one.id.as_str())
            .collect();
        assert_eq!(ids, ["people.List", "people.Create"]);
        assert_eq!(specs[0].area_of("/people"), Some("People"));
        assert_eq!(specs[0].area_of("/places"), None);
        assert_eq!(specs[0].newer_stable, Vec::<String>::new());
        assert_eq!(from_text(&to_text(&specs)).unwrap(), specs);
        assert!(specs[0].matches(&pin));
        assert!(!specs[0].matches(&people(&["/people", "/places"])));

        let behind = folders(r#"[{"name":"v1.0","type":"dir"},{"name":"v2.0","type":"dir"}]"#);
        assert_eq!(
            refresh(&[pin], &behind).unwrap()[0].newer_stable,
            ["openapi/v2.0/openapi.yaml"]
        );
        assert_eq!(
            refresh(&[people(&["/people", "/person"])], &current).unwrap_err(),
            "The spec pin of vault gives the area People the path `/person` in `areas`, but the pinned files have no operation there."
        );
    }

    /// A pin of the preview file `specification/config/data-plane/preview/2026-05-01-preview/
    /// config.json`, and a stub whose surface folder holds `preview` and, with `stable`, a
    /// `stable` folder of two versions.
    fn preview(stable: bool) -> (Pin, impl Fn(&str) -> Result<String, String>) {
        let mut pin = pin();
        pin.api_version = "2026-05-01-preview".to_owned();
        pin.files = vec![
            "specification/config/data-plane/preview/2026-05-01-preview/config.json".to_owned(),
        ];
        let fetch = move |url: &str| -> Result<String, String> {
            match url {
                "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/0123456789abcdef0123456789abcdef01234567/specification/config/data-plane/preview/2026-05-01-preview/config.json" => {
                    Ok(DOCUMENT.to_owned())
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/config/data-plane?ref=0123456789abcdef0123456789abcdef01234567" => {
                    Ok(if stable {
                        r#"[{"name":"preview","type":"dir"},{"name":"stable","type":"dir"},{"name":"readme.md","type":"file"}]"#
                    } else {
                        r#"[{"name":"preview","type":"dir"},{"name":"readme.md","type":"file"}]"#
                    }
                    .to_owned())
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/config/data-plane/stable?ref=0123456789abcdef0123456789abcdef01234567"
                    if stable =>
                {
                    Ok(r#"[{"name":"2026-04-01","type":"dir"},{"name":"2026-06-01","type":"dir"}]"#.to_owned())
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/config/data-plane/stable/2026-06-01?ref=0123456789abcdef0123456789abcdef01234567"
                    if stable =>
                {
                    Ok(r#"[{"name":"config.json","type":"file"}]"#.to_owned())
                }
                other => Err(format!("unexpected {other}")),
            }
        };
        (pin, fetch)
    }

    #[test]
    fn a_preview_file_is_compared_with_the_stable_versions_of_its_surface() {
        let (pin, fetch) = preview(true);

        let specs = refresh(std::slice::from_ref(&pin), &fetch).unwrap();

        assert_eq!(specs[0].operations.len(), 3);
        assert_eq!(
            file_version(&specs[0].operations[0].file),
            Some("2026-05-01-preview")
        );
        assert_eq!(
            specs[0].newer_stable,
            ["specification/config/data-plane/stable/2026-06-01/config.json"]
        );
        assert!(specs[0].matches(&pin));
    }

    #[test]
    fn a_preview_file_without_a_stable_folder_has_no_newer_version() {
        let (pin, fetch) = preview(false);

        let specs = refresh(std::slice::from_ref(&pin), &fetch).unwrap();

        assert_eq!(specs[0].operations.len(), 3);
        assert_eq!(specs[0].newer_stable, Vec::<String>::new());
    }

    #[test]
    fn refresh_compares_each_file_with_the_versions_of_its_own_surface() {
        let mut pin = pin();
        pin.files
            .push("specification/vault/resource-manager/stable/2026-05-15/vaults.json".to_owned());
        let fetch = |url: &str| -> Result<String, String> {
            match url {
                "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json" => {
                    Ok(DOCUMENT.to_owned())
                }
                "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/0123456789abcdef0123456789abcdef01234567/specification/vault/resource-manager/stable/2026-05-15/vaults.json" => {
                    Ok(
                        r#"{"paths": {"/vaults/{name}": {"get": {"operationId": "Vaults_Get"}}}}"#
                            .to_owned(),
                    )
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/vault/stable?ref=0123456789abcdef0123456789abcdef01234567" => {
                    Ok(r#"[{"name":"7.5","type":"dir"},{"name":"7.4","type":"dir"}]"#.to_owned())
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/vault/resource-manager/stable?ref=0123456789abcdef0123456789abcdef01234567" => {
                    Ok(r#"[{"name":"2026-05-15","type":"dir"},{"name":"2026-06-15","type":"dir"}]"#.to_owned())
                }
                "https://api.github.com/repos/Azure/azure-rest-api-specs/contents/specification/vault/resource-manager/stable/2026-06-15?ref=0123456789abcdef0123456789abcdef01234567" => {
                    Ok(r#"[{"name":"vaults.json","type":"file"}]"#.to_owned())
                }
                other => Err(format!("unexpected {other}")),
            }
        };

        let specs = refresh(std::slice::from_ref(&pin), &fetch).unwrap();

        let versions: Vec<Option<&str>> = specs[0]
            .files
            .iter()
            .map(|file| file_version(file))
            .collect();
        assert_eq!(versions, [Some("7.5"), Some("2026-05-15")]);
        let read: Vec<(&str, Option<&str>)> = specs[0]
            .operations
            .iter()
            .map(|operation| (operation.id.as_str(), file_version(&operation.file)))
            .collect();
        assert_eq!(
            read,
            [
                ("SetSecret", Some("7.5")),
                ("GetSecret", Some("7.5")),
                ("RestoreSecret", Some("7.5")),
                ("Vaults_Get", Some("2026-05-15")),
            ]
        );
        assert_eq!(
            specs[0].newer_stable,
            ["specification/vault/resource-manager/stable/2026-06-15/vaults.json"]
        );
        assert!(specs[0].matches(&pin));
    }

    /// What `refresh` finds newer than `files`, in a surface whose folder `7.6` holds `entries`.
    fn newer_files(
        files: &[&str],
        api_version: &str,
        entries: &str,
    ) -> Result<Vec<String>, String> {
        let mut pin = pin();
        api_version.clone_into(&mut pin.api_version);
        pin.files = files
            .iter()
            .map(|file| format!("specification/vault/stable/{file}"))
            .collect();
        let fetch = |url: &str| -> Result<String, String> {
            Ok(if url.starts_with(RAW) {
                r#"{"paths": {}}"#.to_owned()
            } else if url.contains("/stable?") {
                r#"[{"name":"7.5","type":"dir"},{"name":"7.6","type":"dir"}]"#.to_owned()
            } else if url.contains("/stable/7.6?") {
                format!("[{entries}]")
            } else {
                return Err(format!("unexpected {url}"));
            })
        };
        refresh(&[pin], &fetch).map(|mut specs| specs.remove(0).newer_stable)
    }

    const EXAMPLES: &str = r#"{"name":"examples","type":"dir"}"#;
    const KEYS: &str = r#"{"name":"keys.json","type":"file"}"#;
    const SECRETS: &str = r#"{"name":"secrets.json","type":"file"}"#;

    #[test]
    fn a_file_is_behind_at_a_version_other_than_the_pins() {
        assert_eq!(
            newer_files(
                &["7.5/secrets.json"],
                "9.0",
                &format!("{SECRETS},{EXAMPLES}")
            )
            .unwrap(),
            ["specification/vault/stable/7.6/secrets.json"]
        );
    }

    #[test]
    fn a_newer_version_without_the_pinned_file_names_the_file_it_holds() {
        assert_eq!(
            newer_files(&["7.5/secrets.json"], "7.5", KEYS).unwrap(),
            ["specification/vault/stable/7.6/keys.json"]
        );
    }

    #[test]
    fn a_newer_file_of_two_pinned_files_is_named_once() {
        assert_eq!(
            newer_files(&["7.5/secrets.json", "7.5/keys.json"], "7.5", KEYS).unwrap(),
            ["specification/vault/stable/7.6/keys.json"]
        );
    }

    #[test]
    fn a_newer_version_counts_as_held_only_when_the_pin_lists_all_its_files() {
        let files = ["7.5/secrets.json", "7.6/keys.json"];

        assert_eq!(
            newer_files(&files, "7.6", &format!("{KEYS},{EXAMPLES}")).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            newer_files(&files, "7.6", &format!("{KEYS},{SECRETS}")).unwrap(),
            ["specification/vault/stable/7.6/secrets.json"]
        );
    }

    #[test]
    fn a_newer_version_without_a_specification_file_is_refused() {
        assert_eq!(
            newer_files(&["7.5/secrets.json"], "7.5", EXAMPLES).unwrap_err(),
            "The folder specification/vault/stable/7.6 holds no specification file, so the task can't tell whether the pin of vault is behind it."
        );
    }

    #[test]
    fn a_newer_file_that_is_pinned_or_has_no_version_is_refused() {
        for file in [pin().files[0].as_str(), "other.json"] {
            let text = to_text(&[Spec {
                short: "vault".to_owned(),
                repository: pin().repository,
                commit: pin().commit,
                api_version: "7.5".to_owned(),
                files: pin().files,
                only_paths: BTreeMap::new(),
                areas: BTreeMap::new(),
                newer_stable: vec![file.to_owned()],
                info_versions: BTreeMap::new(),
                operations: Vec::new(),
            }]);

            assert_eq!(
                from_text(&text).unwrap_err(),
                "The operations snapshot doesn't have the shape `cargo xtask coverage --refresh` writes. Run it again."
            );
        }
    }

    #[test]
    fn a_version_of_a_file_that_isnt_pinned_is_refused() {
        let text = to_text(&[Spec {
            short: "vault".to_owned(),
            repository: pin().repository,
            commit: pin().commit,
            api_version: "7.5".to_owned(),
            files: pin().files,
            only_paths: BTreeMap::new(),
            areas: BTreeMap::new(),
            newer_stable: Vec::new(),
            info_versions: BTreeMap::from([(
                "specification/vault/7.2/other.json".to_owned(),
                "7.2-preview".to_owned(),
            )]),
            operations: Vec::new(),
        }]);

        assert_eq!(
            from_text(&text).unwrap_err(),
            "The operations snapshot doesn't have the shape `cargo xtask coverage --refresh` writes. Run it again."
        );
    }
}
