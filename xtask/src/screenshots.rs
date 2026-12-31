//! `cargo xtask screenshots` takes the documentation's portal pictures with the portal's own
//! scripts, records what each picture shows, and tells which pictures are out of date. The pre-commit
//! hook runs it with `--hook`, and continuous integration with `--stale`; neither one fails.

mod generate;
pub(crate) mod records;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use generate::{Container, Generator, Host};
use records::{Files, Record, Source, git};

const USAGE: &str = "Usage: cargo xtask screenshots [--all] [--container] | --stale | --hook";

/// Where the hook remembers what it told a contributor who can't take pictures.
const TOLD: &str = "screenshots-told.json";

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let args: Vec<OsString> = args.into_iter().collect();
    let flags: Vec<&str> = args.iter().filter_map(|arg| arg.to_str()).collect();
    let out = &mut io::stdout();
    let root = crate::content::repository()?;
    match flags.as_slice() {
        _ if flags.len() != args.len() => Err(USAGE.into()),
        ["--hook"] => {
            // Screenshots never block a commit.
            if let Err(error) = hook(&root, &mut Host::new(&root), out) {
                writeln!(
                    out,
                    "screenshots: {error}\nIt's fine to commit without them."
                )?;
            }
            Ok(())
        }
        ["--stale"] => {
            let annotate = std::env::var_os("GITHUB_ACTIONS").is_some();
            if let Err(error) = stale(&root, annotate, out) {
                writeln!(out, "screenshots: {error}")?;
            }
            Ok(())
        }
        flags
            if flags
                .iter()
                .all(|&flag| matches!(flag, "--all" | "--container")) =>
        {
            let all = flags.contains(&"--all");
            if flags.contains(&"--container") {
                command(&root, all, &mut Container::new(&root), out)
            } else {
                command(&root, all, &mut Host::new(&root), out)
            }
        }
        _ => Err(USAGE.into()),
    }
}

/// Whether a script takes the picture.
fn taken(record: &Record) -> bool {
    record.portal && !record.uncovered && record.script.is_some()
}

/// Deletes the pictures that no page of documentation shows, then takes the pictures that the
/// current change affects, or every picture.
fn command(
    root: &Path,
    all: bool,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let mut files = Files::new(root, Source::Tree)?;
    let mut records = files.records()?;
    let referenced = files.referenced()?;
    let unused: Vec<String> = records
        .iter()
        .filter(|(_, record)| !referenced.contains(&record.file))
        .map(|(path, _)| path.clone())
        .collect();
    for path in unused {
        if let Some(record) = records.remove(&path) {
            remove(&root.join(&record.file))?;
            remove(&root.join(&path))?;
            writeln!(out, "No page shows {}: deleted it and {path}.", record.file)?;
        }
    }
    let selected = if all {
        records
            .into_iter()
            .filter(|(_, record)| taken(record))
            .collect()
    } else {
        affected(root, &mut files, records)?
    };
    if selected.is_empty() {
        writeln!(
            out,
            "The current change affects no picture. `cargo xtask screenshots --all` takes every one."
        )?;
        return Ok(());
    }
    generator.prepare().map_err(|reason| {
        format!(
            "{reason}\nThese pictures are affected:\n{}To take them in a container, which also \
             keeps them the same on every machine, run `cargo xtask screenshots --container` with \
             Podman.",
            list(selected.values())
        )
    })?;
    for written in take(root, selected, generator, out)? {
        writeln!(out, "Wrote {written}")?;
    }
    Ok(())
}

fn list<'a>(records: impl Iterator<Item = &'a Record>) -> String {
    records.fold(String::new(), |mut listed, record| {
        listed.push_str("  ");
        listed.push_str(&record.file);
        listed.push('\n');
        listed
    })
}

/// The pictures that differ from what the merge base with `origin/main` shows and from what was
/// last taken.
fn affected(
    root: &Path,
    files: &mut Files<'_>,
    records: BTreeMap<String, Record>,
) -> Result<BTreeMap<String, Record>, Box<dyn Error>> {
    let base = git(root, &["merge-base", "HEAD", "origin/main"]).map_err(|error| {
        format!("can't compare with origin/main; fetch it, or pass --all.\n{error}")
    })?;
    let base = String::from_utf8(base)?.trim().to_owned();
    let mut base = Files::new(root, Source::Commit(&base))?;
    let before = base.records()?;
    let mut selected = BTreeMap::new();
    for (path, record) in records {
        if !taken(&record) {
            continue;
        }
        let changed = record.conflicted
            || !root.join(&record.file).is_file()
            || match &record.fingerprint {
                Some(recorded) => {
                    let now = files.fingerprint(&record)?;
                    now != *recorded && now != base.fingerprint(&record)?
                }
                None => match before.get(&path) {
                    Some(old) if old.file == record.file => {
                        files.fingerprint(&record)? != base.fingerprint(&record)?
                    }
                    _ => true,
                },
            };
        if changed {
            selected.insert(path, record);
        }
    }
    Ok(selected)
}

fn remove(path: &Path) -> Result<(), Box<dyn Error>> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("can't delete {}: {error}", path.display()).into())
        }
        _ => Ok(()),
    }
}

/// Every picture in the documentation's picture folders, with its bytes.
fn pictures(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, Box<dyn Error>> {
    let mut folders = vec!["docs/images".to_owned()];
    if let Ok(services) = fs::read_dir(root.join("docs/services")) {
        for service in services {
            let name = service?.file_name().to_string_lossy().into_owned();
            folders.push(format!("docs/services/{name}/images"));
        }
    }
    let mut found = BTreeMap::new();
    for folder in folders {
        let Ok(entries) = fs::read_dir(root.join(&folder)) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if records::is_picture(&path) && records::link_fault(root, &path).is_none() {
                found.insert(path, fs::read(entry.path())?);
            }
        }
    }
    Ok(found)
}

/// Runs each script that takes one of the `selected` pictures, keeps only those pictures, and
/// records their fingerprints. Returns the pictures written. A failure leaves every picture as it
/// was.
fn take(
    root: &Path,
    selected: BTreeMap<String, Record>,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut sources = Files::new(root, Source::Tree)?;
    for script in selected.values().filter_map(|r| r.script.as_deref()) {
        if let Some(fault) = sources.source_fault(script)? {
            return Err(fault.into());
        }
    }
    let before = pictures(root)?;
    let wanted: BTreeSet<&str> = selected.values().map(|r| r.file.as_str()).collect();
    let scripts: BTreeSet<&str> = selected
        .values()
        .filter_map(|r| r.script.as_deref())
        .collect();
    // A picture that's still missing afterwards shows that its script didn't write it.
    for file in &wanted {
        remove(&root.join(file))?;
    }
    let ran = scripts.iter().try_for_each(|script| {
        writeln!(out, "Running {script}")?;
        out.flush()?;
        generator.run(script)
    });
    let ran = ran.and_then(|()| {
        match selected
            .values()
            .find(|record| !root.join(&record.file).is_file())
        {
            None => Ok(()),
            Some(record) => Err(format!(
                "{} didn't write {}",
                record.script.as_deref().unwrap_or_default(),
                record.file
            )
            .into()),
        }
    });
    // Scripts take more pictures than the change affects; the others stay as they were.
    let after = pictures(root)?;
    for path in after.keys() {
        if !before.contains_key(path) && !wanted.contains(path.as_str()) {
            remove(&root.join(path))?;
            writeln!(
                out,
                "Left out {path}, which has no file in portal/screenshots."
            )?;
        }
    }
    for (path, bytes) in &before {
        let restore = ran.is_err() || !wanted.contains(path.as_str());
        if restore && after.get(path) != Some(bytes) {
            fs::write(root.join(path), bytes)?;
        }
    }
    ran?;
    let mut files = Files::new(root, Source::Tree)?;
    let mut written = Vec::new();
    for (path, mut record) in selected {
        record.fingerprint = Some(files.fingerprint(&record)?);
        fs::write(root.join(&path), record.render()?)?;
        written.push(record.file);
    }
    Ok(written)
}

/// Lists each picture whose inputs differ from the ones it was taken from, or that has no
/// recorded fingerprint to compare with.
fn stale(root: &Path, annotate: bool, out: &mut dyn Write) -> Result<(), Box<dyn Error>> {
    let mut files = Files::new(root, Source::Tree)?;
    let mut found = 0;
    for (path, record) in files.records()? {
        if !taken(&record) {
            continue;
        }
        let (label, state) = match &record.fingerprint {
            None => ("No recorded fingerprint", "has no recorded fingerprint"),
            Some(recorded) if files.fingerprint(&record)? != *recorded => {
                ("Out of date", "is out of date")
            }
            Some(_) => continue,
        };
        found += 1;
        if annotate {
            writeln!(
                out,
                "::warning file={path}::{} {state}. Whoever can take screenshots runs \
                 `cargo xtask screenshots --all`; it doesn't block the pull request.",
                record.file
            )?;
        } else {
            writeln!(out, "{label}: {}", record.file)?;
        }
    }
    if found == 0 {
        writeln!(out, "No portal picture is out of date.")?;
    }
    Ok(())
}

/// Takes the pictures that the staged changes affect, or says which they are. It never speaks of a
/// picture that the commit leaves as it was.
fn hook(
    root: &Path,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let mut index = Files::new(root, Source::Index)?;
    let records = index.records()?;
    if records.is_empty() {
        return Ok(());
    }
    let mut head = match git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]) {
        Ok(_) => Some(Files::new(root, Source::Commit("HEAD"))?),
        Err(_) => None,
    };
    let referenced = index.referenced()?;
    let mut selected = BTreeMap::new();
    let mut fingerprints = BTreeMap::new();
    let mut edited = BTreeMap::new();
    for (path, record) in records {
        if !taken(&record) {
            continue;
        }
        let now = index.fingerprint(&record)?;
        if record.fingerprint.as_ref() == Some(&now) {
            continue;
        }
        if let Some(head) = &mut head
            && head.fingerprint(&record)? == now
        {
            continue;
        }
        if !referenced.contains(&record.file) {
            writeln!(
                out,
                "screenshots: no page shows {} now; `cargo xtask screenshots` deletes it.",
                record.file
            )?;
            continue;
        }
        if unstaged(root, &path, &record.file)? {
            edited.insert(record.file.clone(), now);
            continue;
        }
        fingerprints.insert(record.file.clone(), now);
        selected.insert(path, record);
    }
    if !edited.is_empty() {
        let reason = "the picture or its record has unstaged edits, which a new picture would \
                      overwrite";
        tell(root, &edited, reason, out)?;
    }
    if selected.is_empty() {
        return Ok(());
    }
    let reason = match generator.prepare() {
        Ok(()) => match retake(root, selected.clone(), &fingerprints, generator, out) {
            Ok(()) => return Ok(()),
            Err(error) => error.to_string(),
        },
        Err(reason) => reason,
    };
    tell(root, &fingerprints, &reason, out)
}

/// Whether the picture or its record holds changes that the index doesn't.
fn unstaged(root: &Path, record: &str, picture: &str) -> Result<bool, Box<dyn Error>> {
    Ok(
        git(root, &["diff", "--quiet", "--", record, picture]).is_err()
            || !git(root, &["ls-files", "--others", "--", record, picture])?.is_empty(),
    )
}

/// Takes the pictures, and stages each one whose sources in the working tree match the commit.
fn retake(
    root: &Path,
    mut selected: BTreeMap<String, Record>,
    staged: &BTreeMap<String, String>,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let mut tree = Files::new(root, Source::Tree)?;
    let mut stageable = Vec::new();
    for (path, record) in &mut selected {
        if let Some(current) = tree.records()?.remove(path) {
            *record = current;
        }
        if staged.get(&record.file) == Some(&tree.fingerprint(record)?) {
            stageable.push((path.clone(), record.file.clone()));
        }
    }
    let written = take(root, selected, generator, out)?;
    for (record, picture) in &stageable {
        git(root, &["add", "--", record, picture])?;
    }
    for picture in written {
        if stageable.iter().any(|(_, staged)| *staged == picture) {
            writeln!(out, "screenshots: retook and staged {picture}")?;
        } else {
            writeln!(
                out,
                "screenshots: retook {picture}; unstaged edits affect it, so it isn't staged"
            )?;
        }
    }
    Ok(())
}

/// Lists the out-of-date pictures once for each state of their inputs.
fn tell(
    root: &Path,
    fingerprints: &BTreeMap<String, String>,
    reason: &str,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let memory = git(root, &["rev-parse", "--git-path", TOLD])?;
    let memory = root.join(String::from_utf8(memory)?.trim());
    // A memory that can't be read only means saying it again.
    let mut told: BTreeMap<String, String> = fs::read(&memory)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let news: Vec<&String> = fingerprints
        .iter()
        .filter(|(picture, fingerprint)| told.get(*picture) != Some(*fingerprint))
        .map(|(picture, _)| picture)
        .collect();
    if news.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "screenshots: this commit makes these pictures out of date:"
    )?;
    for picture in news {
        writeln!(out, "  {picture}")?;
    }
    writeln!(
        out,
        "They weren't retaken here: {reason}\nIt's fine to commit without them."
    )?;
    told.extend(fingerprints.clone());
    fs::write(memory, serde_json::to_vec(&told)?)?;
    Ok(())
}
