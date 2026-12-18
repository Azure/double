//! `trust --browser-profile <dir>` and `untrust --browser-profile <dir>`. A Chromium browser,
//! such as Microsoft Edge, started with `--user-data-dir=<dir>` keeps the certificates a person
//! adds to its profile in `<dir>/Default/ServerCertificate`, and validates server certificates
//! against them as it does against the system's. Azure Double writes the installation root to
//! that database, and changes no other file, profile, or trust store.

use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read as _, Write};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};

use azure_double_tls::InstallationRoot;

use super::trust_store::state_change;
use super::{fail, now};

mod sqlite;

/// The database file, relative to the directory `--user-data-dir` names.
const DATABASE: &str = "Default/ServerCertificate";

pub(super) fn trust(state: &Path, profile: &Path) -> io::Result<ExitCode> {
    let (profile, database) = match database(profile) {
        Ok(paths) => paths,
        Err(problem) => return fail(problem),
    };
    // Every check on the database comes before the root is created, so a refusal creates nothing.
    let replaced = match ours(&database) {
        Ok(Some(old)) if !old.trusted => {
            return fail(format!(
                "{} holds the installation root {}, but its trust setting changed after Azure \
                 Double wrote it, as when a person blocks it in the browser, so Azure Double \
                 doesn't change it. To trust the root again, run 'azure-double certificate \
                 untrust --browser-profile {}', then this command.",
                database.display(),
                fingerprint(&old.hash),
                profile.display()
            ));
        }
        Ok(old) => old.map(|old| old.hash),
        Err(problem) => return fail(problem),
    };
    let root = match InstallationRoot::load_or_create(state, now()) {
        Ok(root) => root,
        Err(error) => return fail(error),
    };
    let hash = root.fingerprint().replace(':', "").to_ascii_lowercase();
    if replaced.as_ref() == Some(&hash) {
        writeln!(
            io::stdout().lock(),
            "Nothing changed: the browser profile {} already trusts the installation root {}.",
            profile.display(),
            root.fingerprint()
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let contents = match sqlite::database(&hash, root.certificate_der()) {
        Ok(contents) => contents,
        Err(problem) => return fail(problem),
    };

    state_change(
        &format!(
            "Write {}, the certificate database of the browser profile {}, to hold only the \
             installation root {}{}.",
            database.display(),
            profile.display(),
            root.fingerprint(),
            replaced.map_or_else(String::new, |old| format!(
                " in place of the root {}",
                fingerprint(&old)
            ))
        ),
        &format!(
            "Microsoft Edge or Chromium started with --user-data-dir={} accepts the \
             certificates the installation root issues for localhost, 127.0.0.0/8, and ::1, \
             and still validates them. The system trust store and other profiles don't change.",
            profile.display()
        ),
        &format!(
            "azure-double certificate untrust --browser-profile {}, or delete {}",
            profile.display(),
            profile.display()
        ),
    )?;
    if let Err(problem) = write_database(&profile, &database, &contents) {
        return fail(problem);
    }
    writeln!(
        io::stdout().lock(),
        "Trusted the installation root {} in the browser profile {}.",
        root.fingerprint(),
        profile.display()
    )?;
    Ok(ExitCode::SUCCESS)
}

pub(super) fn untrust(profile: &Path) -> io::Result<ExitCode> {
    let (profile, database) = match database(profile) {
        Ok(paths) => paths,
        Err(problem) => return fail(problem),
    };
    let root = match ours(&database) {
        Ok(Some(root)) => root,
        Ok(None) => {
            writeln!(
                io::stdout().lock(),
                "Nothing changed: the browser profile {} holds no Azure Double installation \
                 root.",
                profile.display()
            )?;
            return Ok(ExitCode::SUCCESS);
        }
        Err(problem) => return fail(problem),
    };

    state_change(
        &format!(
            "Remove {}, the certificate database of the browser profile {}, which holds only \
             the installation root {}.",
            database.display(),
            profile.display(),
            fingerprint(&root.hash)
        ),
        &format!(
            "Microsoft Edge or Chromium started with --user-data-dir={} stops accepting the \
             certificates that root issues, and creates an empty certificate database.",
            profile.display()
        ),
        &format!(
            "azure-double certificate trust --browser-profile {}",
            profile.display()
        ),
    )?;
    if let Err(error) = fs::remove_file(&database) {
        return fail(format!("Cannot remove {}: {error}", database.display()));
    }
    writeln!(
        io::stdout().lock(),
        "Removed the Azure Double installation root from the browser profile {}.",
        profile.display()
    )?;
    Ok(ExitCode::SUCCESS)
}

/// The profile directory, with its symbolic links and `..` resolved, and its certificate
/// database, after checking that Azure Double may change the database.
fn database(profile: &Path) -> Result<(PathBuf, PathBuf), String> {
    let named = std::path::absolute(profile)
        .map_err(|error| format!("Cannot find {}: {error}", profile.display()))?;
    if fs::symlink_metadata(&named).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(format!(
            "{} is a symbolic link, so Azure Double doesn't change the browser profile.",
            named.display()
        ));
    }
    let profile = resolve(&named).map_err(|error| match error.kind() {
        io::ErrorKind::InvalidInput => format!(
            "{} has '..' after a directory that doesn't exist, so Azure Double can't tell \
             where it leads. Create the directories first, or name the profile without '..'.",
            named.display()
        ),
        _ => format!("Cannot find {}: {error}", named.display()),
    })?;
    let everyday = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|config| config.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .filter(|config| config.is_absolute())
        .map(|config| resolve(&config).unwrap_or(config));
    if let Some(everyday) = everyday.filter(|config| profile.starts_with(config)) {
        return Err(format!(
            "{} is in {}, where browsers keep the profiles people use every day. Name a new \
             directory for a browser profile only tests use.",
            profile.display(),
            everyday.display()
        ));
    }
    let database = profile.join(DATABASE);
    for path in [&profile.join("Default"), &database] {
        if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(format!(
                "{} is a symbolic link, so Azure Double doesn't change the browser profile {}.",
                path.display(),
                profile.display()
            ));
        }
    }
    private(&profile)?;
    private(&profile.join("Default"))?;
    if fs::symlink_metadata(profile.join("SingletonLock")).is_ok() {
        return Err(format!(
            "A browser is using the profile {}, and reads its certificates only when it starts. \
             Close the browser, then run this command again.",
            profile.display()
        ));
    }
    let sibling = |suffix: &str| {
        let mut name = database.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let journal = sibling("-journal");
    if fs::metadata(sibling("-wal")).is_ok()
        || fs::metadata(&journal).is_ok_and(|metadata| metadata.len() > 0)
    {
        return Err(format!(
            "{} has changes the browser hasn't finished writing. Start and close the browser \
             with this profile, then run this command again.",
            database.display()
        ));
    }
    Ok((profile, database))
}

/// Refuses `path` when it exists and isn't a directory that the current user owns and that
/// no group or other user can write to, since another user could then swap its contents
/// between this check and the change.
fn private(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
        Ok(metadata)
            if metadata.is_dir()
                && metadata.uid() == rustix::process::geteuid().as_raw()
                && metadata.mode() & 0o022 == 0 =>
        {
            Ok(())
        }
        Ok(_) => Err(format!(
            "{} isn't a directory that only you can change, so Azure Double doesn't change the \
             browser profile. Use a new directory, or one you own that others can't write to.",
            path.display()
        )),
    }
}

/// `path` as an absolute path with its symbolic links and `..` resolved, as the system resolves
/// it once the directories it names that don't exist yet are created. A `..` after a directory
/// that doesn't exist is an `InvalidInput` error, since a symbolic link it leads to stays
/// unresolved.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let components: Vec<_> = std::path::absolute(path)?
        .components()
        .map(|component| component.as_os_str().to_owned())
        .collect();
    for split in (1..=components.len()).rev() {
        match fs::canonicalize(components[..split].iter().collect::<PathBuf>()) {
            Ok(mut resolved) => {
                for component in &components[split..] {
                    if component == ".." {
                        return Err(io::ErrorKind::InvalidInput.into());
                    } else if component != "." {
                        resolved.push(component);
                    }
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

/// The root Azure Double wrote to `database`, or `None` when the database is missing or holds
/// no certificate. It refuses a database that holds any certificate Azure Double didn't write.
fn ours(database: &Path) -> Result<Option<sqlite::Certificate>, String> {
    let Some(file) = read_file(database)? else {
        return Ok(None);
    };
    let contents = sqlite::read(&file).map_err(|why| {
        format!(
            "Azure Double doesn't change {}, because {why}. Use a new directory for the \
             browser profile.",
            database.display()
        )
    })?;
    let mut certificates = contents.certificates;
    match (certificates.pop(), certificates.is_empty(), contents.azure_double_root) {
        (None, _, _) => Ok(None),
        (Some(only), true, Some(root)) if only.hash == root => Ok(Some(only)),
        _ => Err(format!(
            "{} holds certificates that Azure Double didn't add, so Azure Double doesn't \
             change it. Use a new directory for the browser profile.",
            database.display()
        )),
    }
}

/// The bytes of `database`, or `None` when it's missing. It opens the path without following a
/// symbolic link and without waiting for a writer, then refuses anything but a regular file, so
/// a named pipe or device at the path can't make the command wait.
fn read_file(database: &Path) -> Result<Option<Vec<u8>>, String> {
    use rustix::fs::OFlags;

    let cannot_read = |error: io::Error| format!("Cannot read {}: {error}", database.display());
    let flags = (OFlags::NONBLOCK | OFlags::NOFOLLOW).bits().cast_signed();
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(database)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(cannot_read(error)),
    };
    if !file.metadata().map_err(cannot_read)?.is_file() {
        return Err(format!(
            "{} isn't a regular file, so Azure Double doesn't change it. Use a new directory \
             for the browser profile.",
            database.display()
        ));
    }
    let mut contents = Vec::new();
    file.read_to_end(&mut contents).map_err(cannot_read)?;
    Ok(Some(contents))
}

/// `hash`, a lowercase hexadecimal SHA-256, written as the root's fingerprint is.
fn fingerprint(hash: &str) -> String {
    hash.as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

/// Writes `contents` to `database` in one step, readable only by its owner, as the browser
/// keeps it. It creates the profile directories readable only by their owner, and checks them
/// again once they exist, since another user may have created them first.
fn write_database(profile: &Path, database: &Path, contents: &[u8]) -> Result<(), String> {
    let directory = database.parent().expect("the database is in a directory");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .map_err(|error| format!("Cannot create {}: {error}", directory.display()))?;
    private(profile)?;
    private(directory)?;
    let temporary = directory.join(format!(".ServerCertificate.{}.tmp", process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| {
            let written = file
                .write_all(contents)
                .and_then(|()| file.sync_all())
                .and_then(|()| fs::rename(&temporary, database));
            if written.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            written
        });
    written.map_err(|error| format!("Cannot write {}: {error}", database.display()))
}
