//! Finds the license and notice texts of a crate: the files its published
//! source ships, or a reviewed override for a crate that ships none.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::Path;

use toml::{Table, Value};

use super::graph::Crate;

/// The file holding reviewed license texts for crates that ship none, in the
/// workspace root.
pub const OVERRIDES: &str = "THIRD-PARTY-NOTICES.overrides.toml";

/// File name prefixes, compared in uppercase, of the license and notice files
/// a crate ships.
const PREFIXES: [&str; 6] = [
    "LICENSE",
    "LICENCE",
    "COPYING",
    "COPYRIGHT",
    "NOTICE",
    "UNLICENSE",
];

/// File names, compared in uppercase, that end with one of these name a license file too, as in
/// `MIT-LICENSE` and `Apache-LICENSE`.
const SUFFIXES: [&str; 2] = ["-LICENSE", "-LICENCE"];

/// One license or notice text and the heading that says where it came from.
#[derive(Debug)]
pub struct Text {
    pub heading: String,
    pub body: String,
}

/// A reviewed license text for one crate version that ships none.
#[derive(Debug)]
struct Override {
    source: String,
    text: String,
}

/// The overrides in a workspace's [`OVERRIDES`] file, keyed by crate name and
/// version.
#[derive(Debug, Default)]
pub struct Overrides(BTreeMap<(String, String), Override>);

impl Overrides {
    /// Reads the overrides file in `root`. A missing file holds no overrides.
    ///
    /// # Errors
    ///
    /// Returns an error when the file can't be read or an entry lacks a field.
    pub fn load(root: &Path) -> Result<Self, Box<dyn Error>> {
        let path = root.join(OVERRIDES);
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("could not read {OVERRIDES}: {error}").into()),
        };
        let table: Table = source
            .parse()
            .map_err(|error| format!("{OVERRIDES} is not valid TOML: {error}"))?;
        let mut overrides = BTreeMap::new();
        for (key, value) in table {
            let (Some(entries), "override") = (value.as_array(), key.as_str()) else {
                return Err(
                    format!("{OVERRIDES} holds only [[override]] entries, not {key}").into(),
                );
            };
            for entry in entries {
                let field = |name: &str| {
                    entry
                        .get(name)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .ok_or_else(|| format!("an entry in {OVERRIDES} has no text field {name}"))
                };
                let key = (field("name")?, field("version")?);
                let value = Override {
                    source: field("source")?,
                    text: field("text")?,
                };
                if overrides.insert(key.clone(), value).is_some() {
                    return Err(format!("{OVERRIDES} lists {} {} twice", key.0, key.1).into());
                }
            }
        }
        Ok(Self(overrides))
    }

    /// Returns the override text for `krate`, and marks the override as used.
    fn take(&mut self, krate: &Crate) -> Option<Text> {
        self.0
            .remove(&(krate.name.clone(), krate.version.clone()))
            .map(|entry| Text {
                heading: format!("override from {}", entry.source),
                body: normalize(&entry.text),
            })
    }

    /// The crates whose overrides no shipped crate used.
    pub fn unused(&self) -> impl Iterator<Item = String> + '_ {
        self.0
            .keys()
            .map(|(name, version)| format!("{name} {version}"))
    }
}

/// Folders, compared in lowercase, that hold nothing a program links, so a license file in one
/// doesn't apply to the program.
const SKIPPED_FOLDERS: [&str; 7] = [
    "benches", "examples", "fixtures", "target", "test", "testdata", "tests",
];

/// Returns the texts for `krate`: the license and notice files it ships, or
/// its override when it ships none, followed by those its subfolders hold for
/// parts of the crate. A file in a subfolder doesn't license the whole crate,
/// so it never stands in for the crate's own text.
///
/// # Errors
///
/// Returns a message naming the crate when it ships no text and has no
/// override, when it ships text and also has an override, or when a file
/// can't be read as UTF-8 text.
pub fn for_crate(krate: &Crate, overrides: &mut Overrides) -> Result<Vec<Text>, String> {
    let id = format!("{} {}", krate.name, krate.version);
    let failed = |error: Box<dyn Error>| format!("{id}: {error}");
    let own = own_files(krate).map_err(failed)?;
    let nested = nested_files(&krate.directory, &own).map_err(failed)?;
    let mut shipped = read(krate, own).map_err(failed)?;
    let nested = read(krate, nested).map_err(failed)?;
    match (shipped.is_empty(), overrides.take(krate)) {
        (false, None) => {
            shipped.extend(nested);
            Ok(shipped)
        }
        (true, Some(text)) => Ok([text].into_iter().chain(nested).collect()),
        (true, None) => Err(format!(
            "{id} ships no license text: its published source has no {}* file and no \
             license-file. Add a reviewed entry with the license text and its source URL \
             to {OVERRIDES}.",
            PREFIXES.join("*, ")
        )),
        (false, Some(_)) => Err(format!(
            "{id} ships its own license text, so its entry in {OVERRIDES} is no longer \
             needed. Remove the override."
        )),
    }
}

fn named_as_license(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
        || SUFFIXES.iter().any(|suffix| upper.ends_with(suffix))
}

/// The license and notice files in the crate's root folder, and its
/// `license-file`.
fn own_files(krate: &Crate) -> Result<BTreeSet<String>, Box<dyn Error>> {
    let mut files = BTreeSet::new();
    if let Some(file) = &krate.license_file {
        files.insert(file.replace('\\', "/"));
    }
    for entry in fs::read_dir(&krate.directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() && named_as_license(&name) {
            files.insert(name);
        }
    }
    Ok(files)
}

/// The license and notice files in the subfolders of `root` that aren't in
/// `own`, as paths relative to `root`. The search leaves out hidden folders,
/// [`SKIPPED_FOLDERS`], folders that are another package, and Rust source
/// files such as `license.rs`.
fn nested_files(root: &Path, own: &BTreeSet<String>) -> Result<BTreeSet<String>, Box<dyn Error>> {
    let mut files = BTreeSet::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !name.starts_with('.')
                    && !SKIPPED_FOLDERS.contains(&name.to_ascii_lowercase().as_str())
                    && !entry.path().join("Cargo.toml").is_file()
                {
                    folders.push(format!("{folder}{name}/"));
                }
            } else if kind.is_file()
                && !folder.is_empty()
                && named_as_license(&name)
                && !name.to_ascii_lowercase().ends_with(".rs")
            {
                let path = format!("{folder}{name}");
                if !own.contains(&path) {
                    files.insert(path);
                }
            }
        }
    }
    Ok(files)
}

/// Reads `files` of the crate, in path order. Empty files don't count.
fn read(krate: &Crate, files: BTreeSet<String>) -> Result<Vec<Text>, Box<dyn Error>> {
    let mut texts = Vec::new();
    for file in files {
        let bytes = fs::read(krate.directory.join(&file))
            .map_err(|error| format!("could not read {file}: {error}"))?;
        let text =
            String::from_utf8(bytes).map_err(|error| format!("{file} is not UTF-8: {error}"))?;
        let body = normalize(&text);
        if !body.is_empty() {
            texts.push(Text {
                heading: file,
                body,
            });
        }
    }
    Ok(texts)
}

/// Keeps every line's text and drops only line-ending differences, trailing
/// whitespace, and blank lines at the start and end, so the output is the
/// same on every platform and passes `git diff --check`.
pub fn normalize(text: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches(|c: char| c.is_whitespace()))
        .collect();
    let first = lines.iter().position(|line| !line.is_empty());
    let last = lines.iter().rposition(|line| !line.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_text_and_drops_line_ending_differences() {
        assert_eq!(
            normalize("\r\n  Title \r\n\r\nBody\ttext\t\r\n\u{c}\r\n\r\n"),
            "  Title\n\nBody\ttext"
        );
        assert_eq!(normalize(" \n\t\n"), "");
    }
}
