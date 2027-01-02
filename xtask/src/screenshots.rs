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

/// Where the hook remembers which pictures it already listed.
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
            if let Err(error) = hook(&root, out) {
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
    for written in take(root, &selected, generator, out)? {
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

/// The pictures that differ from what was last taken. One without a recorded fingerprint is
/// affected when it also differs from what the merge base with `origin/main` shows.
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
        let changed = record.conflicted || !root.join(&record.file).is_file() || {
            let now = files.fingerprint(&record)?;
            match &record.fingerprint {
                Some(recorded) => *recorded != now,
                None => base_fingerprint(&mut base, &before, &path, &record)? != Some(now),
            }
        };
        if changed {
            selected.insert(path, record);
        }
    }
    Ok(selected)
}

/// The fingerprint of the picture as the base's own record describes it, or `None` where the base
/// had no script for that picture.
fn base_fingerprint(
    base: &mut Files<'_>,
    before: &BTreeMap<String, Record>,
    path: &str,
    record: &Record,
) -> Result<Option<String>, Box<dyn Error>> {
    match before.get(path) {
        Some(old) if old.file == record.file && taken(old) => Ok(Some(base.fingerprint(old)?)),
        _ => Ok(None),
    }
}

fn remove(path: &Path) -> Result<(), Box<dyn Error>> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("can't delete {}: {error}", path.display()).into())
        }
        _ => Ok(()),
    }
}

fn restore(root: &Path, path: &str, bytes: Option<&[u8]>) -> Result<(), Box<dyn Error>> {
    let file = root.join(path);
    match bytes {
        None => remove(&file),
        Some(bytes) if fs::read(&file).as_deref().ok() != Some(bytes) => {
            fs::write(&file, bytes).map_err(|error| format!("can't restore {path}: {error}").into())
        }
        Some(_) => Ok(()),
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

/// Reads selected pictures that enumeration missed, for record-write rollback.
fn picture_snapshot(
    root: &Path,
    wanted: &BTreeSet<&str>,
    enumerated: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, Vec<u8>>, Box<dyn Error>> {
    let mut unlisted = BTreeMap::new();
    for &path in wanted
        .iter()
        .filter(|path| !enumerated.contains_key(**path))
    {
        // A folder that can't be listed may still contain a readable selected picture.
        match fs::read(root.join(path)) {
            Ok(bytes) => {
                unlisted.insert(path.to_owned(), bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("can't read {path}: {error}").into()),
        }
    }
    Ok(unlisted)
}

/// Runs each script that takes one of the `selected` pictures, keeps only those pictures, and
/// records their fingerprints. Returns the pictures written. If deleting the selected pictures,
/// running a script, or finding a selected picture afterwards fails, rolls back using the
/// enumerated pictures. If a record write fails, restores the selected records and
/// pictures.
fn take(
    root: &Path,
    selected: &BTreeMap<String, Record>,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut sources = Files::new(root, Source::Tree)?;
    for script in selected.values().filter_map(|r| r.script.as_deref()) {
        if let Some(fault) = sources.source_fault(script)? {
            return Err(fault.into());
        }
    }
    let before = Snapshot::read(root, selected)?;
    let ran = capture(root, selected, &before.wanted, generator, out);
    restore_pictures(root, &before, ran.is_err())?;
    leave_out(root, &before, out)?;
    ran?;
    write_records(root, selected, &before)
}

/// The selected records and the pictures as they were before the scripts ran.
struct Snapshot<'a> {
    records: Vec<(&'a str, Vec<u8>)>,
    wanted: BTreeSet<&'a str>,
    pictures: BTreeMap<String, Vec<u8>>,
    unlisted_pictures: BTreeMap<String, Vec<u8>>,
}

impl<'a> Snapshot<'a> {
    fn read(root: &Path, selected: &'a BTreeMap<String, Record>) -> Result<Self, Box<dyn Error>> {
        let records = selected
            .keys()
            .map(|path| {
                fs::read(root.join(path))
                    .map(|bytes| (path.as_str(), bytes))
                    .map_err(|error| format!("can't read {path}: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let wanted: BTreeSet<&str> = selected.values().map(|r| r.file.as_str()).collect();
        let pictures = pictures(root)?;
        let unlisted_pictures = picture_snapshot(root, &wanted, &pictures)?;
        Ok(Self {
            records,
            wanted,
            pictures,
            unlisted_pictures,
        })
    }
}

/// Deletes the selected pictures, runs the scripts that take them, and checks that each one
/// exists.
fn capture(
    root: &Path,
    selected: &BTreeMap<String, Record>,
    wanted: &BTreeSet<&str>,
    generator: &mut dyn Generator,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let scripts: BTreeSet<&str> = selected
        .values()
        .filter_map(|r| r.script.as_deref())
        .collect();
    // A picture that's still missing afterwards shows that its script didn't write it. A
    // delete that fails is a failure like any other, so the pictures deleted before it return.
    wanted
        .iter()
        .try_for_each(|file| remove(&root.join(file)))
        .and_then(|()| {
            scripts.iter().try_for_each(|script| {
                writeln!(out, "Running {script}")?;
                out.flush()?;
                generator.run(script)
            })
        })?;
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
}

/// Puts back unaffected pictures, or rolls back a failed capture using the enumerated pictures.
fn restore_pictures(
    root: &Path,
    before: &Snapshot<'_>,
    failed: bool,
) -> Result<(), Box<dyn Error>> {
    // Scripts take more pictures than the change affects; the others stay as they were. Pictures
    // go back before anything else that can fail, and one that can't be written doesn't keep
    // the others from going back.
    let mut unrestored = Ok(());
    for (path, bytes) in &before.pictures {
        if (failed || !before.wanted.contains(path.as_str()))
            && let Err(error) = restore(root, path, Some(bytes.as_slice()))
        {
            unrestored = Err(error);
        }
    }
    // After a failed capture, remove selected pictures that enumeration missed.
    if failed {
        for path in before
            .wanted
            .iter()
            .filter(|path| !before.pictures.contains_key(**path))
        {
            if let Err(error) = restore(root, path, None) {
                unrestored = Err(error);
            }
        }
    }
    unrestored
}

/// Deletes each new picture that no selected record names.
fn leave_out(
    root: &Path,
    before: &Snapshot<'_>,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    for path in pictures(root)?.keys() {
        if !before.pictures.contains_key(path) && !before.wanted.contains(path.as_str()) {
            remove(&root.join(path))?;
            writeln!(
                out,
                "Left out {path}, which has no file in portal/screenshots."
            )?;
        }
    }
    Ok(())
}

/// Records each selected picture's fingerprint, and rolls back the selected records and pictures
/// when a write fails.
fn write_records(
    root: &Path,
    selected: &BTreeMap<String, Record>,
    before: &Snapshot<'_>,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut files = Files::new(root, Source::Tree)?;
    let mut written = Vec::new();
    for (path, record) in selected {
        let mut record = record.clone();
        record.fingerprint = Some(files.fingerprint(&record)?);
        if let Err(error) = write_record(&root.join(path), record.render()?.as_bytes()) {
            return Err(roll_back(
                root,
                before,
                format!("can't write {path}: {error}"),
            ));
        }
        written.push(record.file);
    }
    Ok(written)
}

/// Restores the selected records and pictures, continuing past each restore that fails, and
/// returns the write failure with every restore failure.
fn roll_back(root: &Path, before: &Snapshot<'_>, failure: String) -> Box<dyn Error> {
    let mut errors = vec![failure];
    let records = before
        .records
        .iter()
        .map(|(path, bytes)| (*path, Some(bytes.as_slice())));
    let pictures = before.wanted.iter().map(|&path| {
        let bytes = before
            .pictures
            .get(path)
            .or_else(|| before.unlisted_pictures.get(path));
        (path, bytes.map(Vec::as_slice))
    });
    for (path, bytes) in records.chain(pictures) {
        if let Err(error) = restore(root, path, bytes) {
            errors.push(error.to_string());
        }
    }
    errors.join("\n").into()
}

/// A test's view of each record write, which may fail the write instead of letting it happen.
#[cfg(test)]
type RecordWrite = Box<dyn FnMut(&Path) -> Option<io::Result<()>>>;

#[cfg(test)]
thread_local! {
    static RECORD_WRITE: std::cell::RefCell<Option<RecordWrite>> =
        const { std::cell::RefCell::new(None) };
}

/// Writes a taken picture's record.
fn write_record(path: &Path, contents: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    if let Some(result) =
        RECORD_WRITE.with(|hook| hook.borrow_mut().as_mut().and_then(|hook| hook(path)))
    {
        return result;
    }
    fs::write(path, contents)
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

/// Says which pictures the staged changes put out of date. It takes, writes and stages nothing,
/// because whoever takes a picture opens it before committing it. It never speaks of a picture
/// that the commit leaves as it was.
fn hook(root: &Path, out: &mut dyn Write) -> Result<(), Box<dyn Error>> {
    let mut index = Files::new(root, Source::Index)?;
    let records = index.records()?;
    if records.is_empty() {
        return Ok(());
    }
    let mut head = match git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]) {
        Ok(_) => Some(Files::new(root, Source::Commit("HEAD"))?),
        Err(_) => None,
    };
    let before = match &mut head {
        Some(head) => head.records()?,
        None => BTreeMap::new(),
    };
    let referenced = index.referenced()?;
    let mut fingerprints = BTreeMap::new();
    for (path, record) in records {
        if !taken(&record) {
            continue;
        }
        let now = index.fingerprint(&record)?;
        if record.fingerprint.as_ref() == Some(&now) {
            continue;
        }
        // Older staleness isn't this commit's, unless the commit records another fingerprint.
        if let Some(head) = &mut head
            && before
                .get(&path)
                .is_some_and(|old| old.fingerprint == record.fingerprint)
            && base_fingerprint(head, &before, &path, &record)?.as_ref() == Some(&now)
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
        fingerprints.insert(record.file.clone(), now);
    }
    tell(root, &fingerprints, out)
}

/// Lists the out-of-date pictures once for each state of their inputs.
fn tell(
    root: &Path,
    fingerprints: &BTreeMap<String, String>,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    if fingerprints.is_empty() {
        return Ok(());
    }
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
        "Whoever can take screenshots runs `cargo xtask screenshots` and opens each picture before \
         committing it.\nIt's fine to commit without them."
    )?;
    told.extend(fingerprints.clone());
    fs::write(memory, serde_json::to_vec(&told)?)?;
    Ok(())
}
