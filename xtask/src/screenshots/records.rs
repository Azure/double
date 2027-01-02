//! The records of the documentation's portal pictures, one file each in `portal/screenshots`, and
//! the fingerprint of what each picture shows. One file for each picture, so changes to different
//! pictures never conflict.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::content::linked;

pub(crate) const RECORDS: &str = "portal/screenshots/";

/// Sources that every page loads and that following a page's references doesn't reach: the page
/// builder, the versions of the bundled components, and the style sheet the extension host adds.
const COMMON: [&str; 4] = [
    "portal/shell.html",
    "portal/build.mjs",
    "portal/package-lock.json",
    "portal/extensions/host.css",
];

/// The modules that start the real `azure-double`.
const LAUNCHERS: [&str; 2] = ["portal/launch.mjs", "portal/supervisor.mjs"];

/// Whether `path` names the portal tests' fixture server, which answers in the product's place.
fn is_fixture_server(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.starts_with("fixture-server"))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub file: String,
    /// The page of documentation the picture is for.
    pub doc: String,
    /// The portal page it shows, a file of `portal/dist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// The script that writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Sources the picture shows that neither its page nor its script loads by name. One that
    /// ends with `/` is a folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// No script produces the picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uncovered: bool,
    /// `false` for a picture in a service's folder that doesn't show the portal.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub portal: bool,
    /// The fingerprint of the picture's inputs when it was last taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// The working tree's record holds an unresolved merge conflict.
    #[serde(skip)]
    pub conflicted: bool,
}

/// `text` without a merge conflict's markers, keeping the first side of each conflict.
fn first_side(text: &str) -> String {
    let mut keep = true;
    let mut kept = String::new();
    for line in text.lines() {
        if line.starts_with("<<<<<<< ") {
            keep = true;
        } else if line.starts_with("|||||||") || line.starts_with("=======") {
            keep = false;
        } else if line.starts_with(">>>>>>> ") {
            keep = true;
        } else if keep {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

fn yes() -> bool {
    true
}

/// The name of the record of the picture at `file`.
pub(crate) fn record_path(file: &str) -> String {
    let stem = file
        .rsplit_once('.')
        .map_or(file, |(stem, _extension)| stem);
    let stem = stem.strip_prefix("docs/").unwrap_or(stem);
    let name = stem.strip_prefix("images/").map_or_else(
        || {
            stem.strip_prefix("services/")
                .unwrap_or(stem)
                .replace("/images/", "--")
                .replace('/', "--")
        },
        str::to_owned,
    );
    format!("{RECORDS}{name}.json")
}

impl Record {
    pub(crate) fn render(&self) -> Result<String, Box<dyn Error>> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }
}

/// Where to read the repository's files from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Source<'a> {
    /// The working tree: tracked files, and new files that Git doesn't ignore.
    Tree,
    Index,
    Commit(&'a str),
}

/// The files of one source, read once each.
pub(crate) struct Files<'a> {
    root: &'a Path,
    source: Source<'a>,
    paths: BTreeSet<String>,
    read: BTreeMap<String, Option<Vec<u8>>>,
}

impl<'a> Files<'a> {
    pub(crate) fn new(root: &'a Path, source: Source<'a>) -> Result<Self, Box<dyn Error>> {
        let args = match source {
            Source::Tree => vec![
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
            Source::Index => vec!["ls-files", "-z"],
            Source::Commit(commit) => vec!["ls-tree", "-r", "-z", "--name-only", commit],
        };
        let listed = git(root, &args)?;
        let paths = listed
            .split(|&byte| byte == 0)
            .filter_map(|path| std::str::from_utf8(path).ok())
            .filter(|path| !path.is_empty())
            .filter(|path| !matches!(source, Source::Tree) || root.join(path).is_file())
            .map(str::to_owned)
            .collect();
        Ok(Self {
            root,
            source,
            paths,
            read: BTreeMap::new(),
        })
    }

    pub(crate) fn read(&mut self, path: &str) -> Result<Option<&[u8]>, Box<dyn Error>> {
        if !self.read.contains_key(path) {
            let bytes = if self.paths.contains(path) {
                Some(match self.source {
                    Source::Tree => fs::read(self.root.join(path))?,
                    Source::Index => git(self.root, &["cat-file", "blob", &format!(":{path}")])?,
                    Source::Commit(commit) => git(
                        self.root,
                        &["cat-file", "blob", &format!("{commit}:{path}")],
                    )?,
                })
            } else {
                None
            };
            self.read.insert(path.to_owned(), bytes);
        }
        Ok(self.read.get(path).and_then(Option::as_deref))
    }

    fn text(&mut self, path: &str) -> Result<String, Box<dyn Error>> {
        Ok(String::from_utf8_lossy(self.read(path)?.unwrap_or_default()).into_owned())
    }

    /// Every record, by the path of its file.
    pub(crate) fn records(&mut self) -> Result<BTreeMap<String, Record>, Box<dyn Error>> {
        let mut records = BTreeMap::new();
        for path in self.expand(RECORDS) {
            if Path::new(&path)
                .extension()
                .is_none_or(|extension| extension != "json")
            {
                continue;
            }
            let mut text = self.text(&path)?;
            // Retaking the picture resolves a conflict, so only the working tree's copy is read
            // through one.
            let conflicted = matches!(self.source, Source::Tree)
                && text.lines().any(|line| line.starts_with("<<<<<<< "));
            if conflicted {
                text = first_side(&text);
            }
            let mut record: Record = serde_json::from_str(&text).map_err(|error| {
                format!(
                    "{path}: {error}. To resolve a merge conflict, run `cargo xtask screenshots`"
                )
            })?;
            record.conflicted = conflicted;
            // Nothing is written or deleted unless every record names a safe output.
            if !matches!(self.source, Source::Commit(_))
                && let Some((named, fault)) = [&path, &record.file]
                    .into_iter()
                    .find_map(|name| link_fault(self.root, name).map(|fault| (name, fault)))
                    .or_else(|| {
                        (!is_output(&record.file)).then_some((
                            &record.file,
                            "isn't a picture in docs/images or a service's images folder",
                        ))
                    })
                    .or_else(|| {
                        record.script.as_ref().and_then(|script| {
                            (!is_script(script))
                                .then_some((script, "isn't a .mjs file under portal"))
                        })
                    })
            {
                return Err(format!("{path}: {named} {fault}").into());
            }
            records.insert(path, record);
        }
        Ok(records)
    }

    /// The files that `source` names: the file, or each file under a folder.
    pub(crate) fn expand(&self, source: &str) -> Vec<String> {
        if source.ends_with('/') {
            self.paths
                .range(source.to_owned()..)
                .take_while(|path| path.starts_with(source))
                .cloned()
                .collect()
        } else {
            self.paths.get(source).into_iter().cloned().collect()
        }
    }

    /// The sources a picture shows: what its page and its script load, followed from file to file,
    /// and its record's other inputs.
    pub(crate) fn inputs(&mut self, record: &Record) -> Result<BTreeSet<String>, Box<dyn Error>> {
        let mut pending: Vec<String> = COMMON.iter().map(|&path| path.to_owned()).collect();
        if let Some(stem) = record
            .page
            .as_deref()
            .and_then(|page| page.strip_suffix(".html"))
        {
            pending.push(format!("portal/pages/{stem}.js"));
        }
        pending.extend(record.script.clone());
        for input in &record.inputs {
            pending.extend(self.expand(input));
        }
        Ok(self.follow(pending)?.0)
    }

    /// The files reached from `pending` by following what each one loads, and every name loaded on
    /// the way, whether or not it's a file.
    fn follow(
        &mut self,
        mut pending: Vec<String>,
    ) -> Result<(BTreeSet<String>, BTreeSet<String>), Box<dyn Error>> {
        let mut found = BTreeSet::new();
        let mut named = BTreeSet::new();
        while let Some(path) = pending.pop() {
            if !self.paths.contains(&path) || !found.insert(path.clone()) {
                continue;
            }
            let extension = Path::new(&path)
                .extension()
                .and_then(|extension| extension.to_str());
            if matches!(extension, Some("js" | "mjs" | "html")) {
                let targets = loaded(&path, &self.text(&path)?);
                named.extend(targets.iter().cloned());
                pending.extend(targets);
            }
        }
        Ok((found, named))
    }

    /// Why `script` can't take its pictures from the real `azure-double`, as far as its imports
    /// show: it imports no launcher, or it names the fixture server. The command also checks
    /// that the script started the executable.
    pub(crate) fn source_fault(&mut self, script: &str) -> Result<Option<String>, Box<dyn Error>> {
        let (found, named) = self.follow(vec![script.to_owned()])?;
        let fault = if let Some(server) = named.iter().find(|name| is_fixture_server(name)) {
            format!("{script} loads {server}")
        } else if LAUNCHERS.iter().any(|&path| found.contains(path)) {
            return Ok(None);
        } else {
            format!(
                "{script} doesn't import azure-double's launcher, {}",
                LAUNCHERS[0]
            )
        };
        Ok(Some(format!(
            "{fault}. Take pictures from the real azure-double, with made-up data seeded through \
             its CLI or REST API, never from the fixture server or hand-written records."
        )))
    }

    /// The fingerprint of a picture's inputs and of the lines of its page of documentation that
    /// show it. Carriage returns don't count, so every checkout gives the same value.
    pub(crate) fn fingerprint(&mut self, record: &Record) -> Result<String, Box<dyn Error>> {
        let mut hash = Sha256::new();
        for input in self.inputs(record)? {
            let bytes: Vec<u8> = self
                .read(&input)?
                .unwrap_or_default()
                .iter()
                .copied()
                .filter(|&byte| byte != b'\r')
                .collect();
            hash.update(format!("{input}\0{}\0", bytes.len()));
            hash.update(bytes);
        }
        let text = self.text(&record.doc)?;
        let shown: BTreeSet<usize> = linked(&record.doc, &text)
            .into_iter()
            .filter_map(|(line, file)| (file == record.file).then_some(line))
            .collect();
        for (number, line) in (1..).zip(text.lines()) {
            if shown.contains(&number) {
                hash.update(format!("{}\n", line.trim()));
            }
        }
        let mut hex = String::new();
        for byte in hash.finalize().iter().take(16) {
            write!(hex, "{byte:02x}")?;
        }
        Ok(hex)
    }

    /// The files that the page of documentation at `doc` links.
    pub(crate) fn links(&mut self, doc: &str) -> Result<BTreeSet<String>, Box<dyn Error>> {
        Ok(linked(doc, &self.text(doc)?)
            .into_iter()
            .map(|(_, file)| file)
            .collect())
    }

    /// Every picture that a Markdown file shows, outside the folders of test data.
    pub(crate) fn referenced(&mut self) -> Result<BTreeSet<String>, Box<dyn Error>> {
        let docs: Vec<String> = self
            .paths
            .iter()
            .filter(|path| {
                Path::new(path).extension().is_some_and(|e| e == "md")
                    && !path.split('/').any(|part| part == "fixtures")
            })
            .cloned()
            .collect();
        let mut pictures = BTreeSet::new();
        for doc in docs {
            pictures.extend(self.links(&doc)?.into_iter().filter(|p| is_picture(p)));
        }
        Ok(pictures)
    }
}

/// The extensions, in lowercase, of the pictures that a record can name.
pub(super) const PICTURE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

pub(crate) fn is_picture(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| PICTURE_EXTENSIONS.contains(&extension))
}

/// Whether each part of `path` is a plain name, so that it stays under the folders it names.
fn is_plain(path: &str) -> bool {
    !path.contains(['\\', ':']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Whether `file` is a picture that a script may write: one in `docs/images` or in a service's
/// `images` folder.
fn is_output(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    is_plain(file)
        && is_picture(file)
        && matches!(
            parts.as_slice(),
            ["docs", "images", _] | ["docs", "services", _, "images", _]
        )
}

fn is_script(script: &str) -> bool {
    is_plain(script)
        && script.starts_with("portal/")
        && Path::new(script).extension().is_some_and(|e| e == "mjs")
}

/// Why `path` mustn't be written or deleted: a link would carry that out of its folder.
pub(crate) fn link_fault(root: &Path, path: &str) -> Option<&'static str> {
    let mut at = root.to_owned();
    path.split('/')
        .any(|part| {
            at.push(part);
            at.symlink_metadata()
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
        })
        .then_some("goes through a symbolic link")
}

/// The repository path that `target` names from the folder of `from`.
fn resolve(from: &str, target: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in target.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The files that the script or page at `path` loads by a relative name: imports, and the `src`
/// and `href` of a page.
fn loaded(path: &str, text: &str) -> Vec<String> {
    let openings: &[&str] = if Path::new(path).extension().is_some_and(|e| e == "html") {
        &["src=\"", "href=\""]
    } else {
        &["from \"", "import \"", "import(\"", "new URL(\""]
    };
    openings
        .iter()
        .flat_map(|opening| text.split(opening).skip(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|target| target.starts_with("./") || target.starts_with("../"))
        .map(|target| resolve(path, target))
        .collect()
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "git {} failed with {}:\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into())
    }
}
