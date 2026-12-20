//! `trust --browser-profile <dir>` and `untrust --browser-profile <dir>`. Microsoft Edge, a
//! Chromium browser, started with `--user-data-dir=<dir>` keeps the certificates a person
//! adds to its profile in `<dir>/Default/ServerCertificate`, and validates server certificates
//! against them as it does against the system's. Azure Double writes the installation root to
//! that database, and changes no other file, profile, or trust store. With `--certificate
//! <file>`, the root comes from a file that holds only its certificate, so a container that runs
//! the browser needs neither the installation state nor the root's key.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};

use azure_double_tls::{InstallationRoot, RootCertificate, RootCertificateError};
use rustix::fs::{
    AtFlags, CWD, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;

use super::super::change::state_change;
use super::{RootSource, fail, now};
use crate::environment::{Environment, Variable};

mod sqlite;

/// The database file, relative to the directory `--user-data-dir` names.
const DATABASE: &str = "Default/ServerCertificate";

/// The database file's name in the profile's `Default` directory.
const DATABASE_NAME: &str = "ServerCertificate";

/// The file a running browser keeps in the profile directory.
const MARKER: &str = "SingletonLock";

pub(super) fn trust(
    source: RootSource<'_>,
    profile: &Path,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let checked = match database(profile, environment) {
        Ok(checked) => checked,
        Err(problem) => return fail(problem),
    };
    let (profile, database) = (&checked.profile, &checked.database);
    // Every check on the database comes before the root is created, so a refusal creates nothing.
    let found = match ours(database) {
        Ok(found) => found,
        Err(problem) => return fail(problem),
    };
    let replaced = match found.root {
        Some(old) if !old.trusted => {
            return fail(format!(
                "{} holds the installation root {}, but its trust setting changed after Azure \
                 Double wrote it, as when a person blocks it in the browser, so Azure Double \
                 doesn't change it. To trust the root again, run this command, then trust again: \
                 azure-double certificate untrust --browser-profile {}",
                database.display(),
                fingerprint(&old.hash),
                shell_word(profile)
            ));
        }
        old => old.map(|old| old.hash),
    };
    let (root_fingerprint, certificate) = match source {
        RootSource::State(state) => match InstallationRoot::load_or_create(state, now()) {
            Ok(root) => (root.fingerprint(), root.certificate_der().clone()),
            Err(error) => return fail(error),
        },
        RootSource::File(file) => match read_root_certificate(file) {
            Ok(root) => (root.fingerprint(), root.certificate_der().clone()),
            Err(problem) => return fail(problem),
        },
    };
    let hash = hash_of(&root_fingerprint);
    if replaced.as_ref() == Some(&hash) {
        writeln!(
            io::stdout().lock(),
            "Nothing changed: the browser profile {} already trusts the installation root {}.",
            profile.display(),
            root_fingerprint
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let contents = match sqlite::database(&hash, &certificate) {
        Ok(contents) => contents,
        Err(problem) => return fail(problem),
    };

    state_change(
        &format!(
            "Write {}, the certificate database of the browser profile {}, to hold only the \
             installation root {}{}.",
            database.display(),
            profile.display(),
            root_fingerprint,
            replaced.map_or_else(String::new, |old| format!(
                " in place of the root {}",
                fingerprint(&old)
            ))
        ),
        &format!(
            "Microsoft Edge started with --user-data-dir={} accepts the certificates the \
             installation root issues, which its name constraints limit to localhost and its \
             subdomains, 127.0.0.0/8, and ::1, and still validates them. The system trust store \
             and other profiles don't change.",
            profile.display()
        ),
        &format!(
            "azure-double certificate untrust --browser-profile {}, or delete {}",
            shell_word(profile),
            shell_word(profile)
        ),
    )?;
    if let Err(problem) = write_database(&checked, &contents, found.version) {
        return fail(problem);
    }
    writeln!(
        io::stdout().lock(),
        "Trusted the installation root {} in the browser profile {}.",
        root_fingerprint,
        profile.display()
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Reads the installation root certificate in `file`, and refuses any file that holds more,
/// or a certificate broader than an installation root.
fn read_root_certificate(file: &Path) -> Result<RootCertificate, String> {
    let contents =
        fs::read(file).map_err(|error| format!("Cannot read {}: {error}", file.display()))?;
    RootCertificate::from_file_contents(&contents, now()).map_err(|problem| {
        format!(
            "Azure Double doesn't trust {} in a browser profile, because {problem}. Use the \
             certificate that 'azure-double certificate export' prints. The browser profile is \
             unchanged.",
            file.display()
        )
    })
}

/// Reads the installation root in `state`, if any, to tell whether `trust` can restore what
/// `untrust` removes.
pub(super) fn untrust(
    state: Option<&Path>,
    profile: &Path,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let checked = match database(profile, environment) {
        Ok(checked) => checked,
        Err(problem) => return fail(problem),
    };
    let (profile, database) = (&checked.profile, &checked.database);
    let (root, version) = match ours(database) {
        Ok(Found {
            root: Some(root),
            version: Some(version),
        }) => (root, version),
        Ok(_) => {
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
            "The browser profile {} no longer adds trust for the installation root, and \
             Microsoft Edge started with --user-data-dir={} creates an empty certificate \
             database. Only this profile's opt-in is removed: trust from the system trust store \
             is unaffected, and other profiles don't change.",
            profile.display(),
            profile.display()
        ),
        &restore(state, profile, &root),
    )?;
    if let Err(problem) = remove_database(&checked, version) {
        return fail(problem);
    }
    writeln!(
        io::stdout().lock(),
        "Removed the Azure Double installation root from the browser profile {}.",
        profile.display()
    )?;
    Ok(ExitCode::SUCCESS)
}

/// The `Undo:` text for removing `removed` from `profile`: a `trust` command that writes back
/// exactly the entry removed, or why no command does. `trust` writes a root trusted, so it
/// can't restore another setting. It writes the installation root in `state`, so when that
/// isn't the removed root, only `--certificate` with a file that holds the removed root restores
/// it, and only if the file import accepts that root now: it refuses an expired root, for
/// example. The check is the import's own, at the same clock.
fn restore(state: Option<&Path>, profile: &Path, removed: &sqlite::Certificate) -> String {
    let old = fingerprint(&removed.hash);
    if !removed.trusted {
        return format!(
            "Azure Double can't restore the removed entry, whose trust setting for the root {old} \
             changed after Azure Double wrote it, as when a person blocks it in the browser: \
             trust would add the root trusted."
        );
    }
    match state.map(InstallationRoot::load) {
        Some(Ok(Some(root))) if hash_of(&root.fingerprint()) == removed.hash => format!(
            "azure-double certificate trust --browser-profile {}",
            shell_word(profile)
        ),
        _ => match RootCertificate::from_file_contents(&removed.der, now()) {
            Ok(_) => format!(
                "azure-double certificate trust --browser-profile {} --certificate <file>, \
                 where <file> holds the root {old}",
                shell_word(profile)
            ),
            Err(problem) => format!(
                "Azure Double can't restore the removed entry: the installation state doesn't \
                 hold the root {old}, and trust --certificate refuses a file that holds it, \
                 because {}.",
                match problem {
                    RootCertificateError::NotRoot(reason) => reason,
                    other => other.to_string(),
                }
            ),
        },
    }
}

/// The lowercase hexadecimal SHA-256 that a root's `fingerprint` writes with colons.
fn hash_of(fingerprint: &str) -> String {
    fingerprint.replace(':', "").to_ascii_lowercase()
}

/// The device and inode that hold a file or directory.
type Identity = (u64, u64);

/// A browser profile that Azure Double may change.
struct Checked {
    /// The profile directory, with its symbolic links and `..` resolved.
    profile: PathBuf,
    /// Its certificate database.
    database: PathBuf,
    /// The identities of the profile directory and its `Default` directory when they were
    /// checked, or `None` for one that didn't exist.
    directories: [Option<Identity>; 2],
}

/// One version of the database: the file that holds it, its size, and when its contents last
/// changed. A browser that writes the database in place changes the last two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Version {
    identity: Identity,
    size: u64,
    modified: (i64, i64),
}

impl Version {
    fn of(metadata: &fs::Metadata) -> Self {
        Self {
            identity: (metadata.dev(), metadata.ino()),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
        }
    }
}

/// What the database holds: the root Azure Double wrote, if any, and the version read, or
/// `None` when the database is missing.
struct Found {
    root: Option<sqlite::Certificate>,
    version: Option<Version>,
}

/// The profile directory, with its symbolic links and `..` resolved, and its certificate
/// database, after checking that Azure Double may change the database. `environment` names the
/// directory where browsers keep everyday profiles, which Azure Double refuses to change.
fn database(profile: &Path, environment: &Environment) -> Result<Checked, String> {
    // Rebuilt from its components, the path has no trailing separator or final `.`, which would
    // make the system follow a final symbolic link instead of reporting it.
    let named: PathBuf = std::path::absolute(profile)
        .map_err(|error| format!("Cannot find {}: {error}", profile.display()))?
        .components()
        .collect();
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
    // The printed `Undo:` and recovery commands name the profile, so a path they can't name
    // exactly is refused before anything changes.
    if profile.to_str().is_none() {
        return Err(format!(
            "{} isn't valid UTF-8, so Azure Double can't print a command that names it exactly, \
             and doesn't change the browser profile. Name a directory whose path is valid UTF-8.",
            profile.display()
        ));
    }
    let everyday = environment
        .get(Variable::XdgConfigHome)
        .map(PathBuf::from)
        .filter(|config| config.is_absolute())
        .or_else(|| {
            environment
                .get(Variable::Home)
                .map(|home| Path::new(home).join(".config"))
        })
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
    let directories = [private(&profile)?, private(&profile.join("Default"))?];
    if fs::symlink_metadata(profile.join(MARKER)).is_ok() {
        return Err(in_use(&profile));
    }
    let sibling = |suffix: &str| {
        let mut name = database.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    if fs::metadata(sibling("-wal")).is_ok()
        || fs::metadata(sibling("-journal")).is_ok_and(|metadata| metadata.len() > 0)
    {
        return Err(unfinished(&database));
    }
    Ok(Checked {
        profile,
        database,
        directories,
    })
}

fn in_use(profile: &Path) -> String {
    format!(
        "A browser is using the profile {}, and reads its certificates only when it starts. \
         Close the browser, then run this command again.",
        profile.display()
    )
}

fn unfinished(database: &Path) -> String {
    format!(
        "{} has changes the browser hasn't finished writing. Start and close the browser with \
         this profile, then run this command again.",
        database.display()
    )
}

/// Checks again, in the open profile directory `top` and its open `Default` directory just
/// before the change, that no browser uses the profile and that the database has no journal,
/// since a browser may have started after the first check. It narrows the time in which a
/// browser that starts goes unnoticed, but can't close it, so the browser must stay closed until
/// the command exits.
fn still_unused(checked: &Checked, top: &File, default: &File) -> Result<(), String> {
    let found = |directory: &File, name: &str, flags| match statat(directory, name, flags) {
        Ok(stat) => Ok(Some(stat.st_size)),
        Err(Errno::NOENT) => Ok(None),
        Err(error) => Err(format!(
            "Cannot read {}: {}",
            checked.profile.display(),
            io::Error::from(error)
        )),
    };
    if found(top, MARKER, AtFlags::SYMLINK_NOFOLLOW)?.is_some() {
        return Err(in_use(&checked.profile));
    }
    let wal = format!("{DATABASE_NAME}-wal");
    let journal = format!("{DATABASE_NAME}-journal");
    if found(default, &wal, AtFlags::empty())?.is_some()
        || found(default, &journal, AtFlags::empty())?.is_some_and(|size| size > 0)
    {
        return Err(unfinished(&checked.database));
    }
    Ok(())
}

/// The identity of `path`, or `None` when it doesn't exist. Refuses `path` when it exists and
/// isn't a directory that the current user owns and that no group or other user can write to,
/// since another user could then swap its contents between this check and the change.
fn private(path: &Path) -> Result<Option<Identity>, String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
        Ok(metadata) => is_private(path, &metadata).map(Some),
    }
}

fn is_private(path: &Path, metadata: &fs::Metadata) -> Result<Identity, String> {
    if metadata.is_dir()
        && metadata.uid() == rustix::process::geteuid().as_raw()
        && metadata.mode() & 0o022 == 0
    {
        Ok((metadata.dev(), metadata.ino()))
    } else {
        Err(format!(
            "{} isn't a directory that only you can change, so Azure Double doesn't change the \
             browser profile. Use a new directory, or one you own that others can't write to.",
            path.display()
        ))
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
/// no certificate, and the version read. It refuses a database that holds any certificate Azure
/// Double didn't write.
fn ours(database: &Path) -> Result<Found, String> {
    let Some((file, version)) = read_file(database)? else {
        return Ok(Found {
            root: None,
            version: None,
        });
    };
    let contents = sqlite::read(&file).map_err(|why| {
        format!(
            "Azure Double doesn't change {}, because {why}. Use a new directory for the \
             browser profile.",
            database.display()
        )
    })?;
    let mut certificates = contents.certificates;
    let found = |root| Found {
        root,
        version: Some(version),
    };
    match (
        certificates.pop(),
        certificates.is_empty(),
        contents.azure_double_root,
    ) {
        (None, _, _) => Ok(found(None)),
        (Some(only), true, Some(root)) if only.hash == root => Ok(found(Some(only))),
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
fn read_file(database: &Path) -> Result<Option<(Vec<u8>, Version)>, String> {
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
    let metadata = file.metadata().map_err(cannot_read)?;
    if !metadata.is_file() {
        return Err(format!(
            "{} isn't a regular file, so Azure Double doesn't change it. Use a new directory \
             for the browser profile.",
            database.display()
        ));
    }
    let mut contents = Vec::new();
    file.read_to_end(&mut contents).map_err(cannot_read)?;
    Ok(Some((contents, Version::of(&metadata))))
}

/// `hash`, a lowercase hexadecimal SHA-256, written as the root's fingerprint is.
fn fingerprint(hash: &str) -> String {
    hash.as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

/// Writes `contents` to the database of `checked` in one step, readable only by its owner, as
/// the browser keeps it, if the database is still the version `expected` that was read, or
/// still missing when `expected` is `None`. It creates the profile directories readable only by
/// their owner.
fn write_database(
    checked: &Checked,
    contents: &[u8],
    expected: Option<Version>,
) -> Result<(), String> {
    let cannot_write =
        |error: io::Error| format!("Cannot write {}: {error}", checked.database.display());
    let (top, directory) = default_directory(checked)?;
    still_unused(checked, &top, &directory)?;
    match publish(&directory, contents, expected) {
        Ok(true) => Ok(()),
        Ok(false) => Err(changed(&checked.database)),
        Err(error) => Err(cannot_write(error)),
    }
}

/// Removes the database of `checked` if it is still the version `expected` that was read.
fn remove_database(checked: &Checked, expected: Version) -> Result<(), String> {
    let (top, directory) = default_directory(checked)?;
    still_unused(checked, &top, &directory)?;
    match remove(&directory, expected) {
        Ok(true) => Ok(()),
        Ok(false) => Err(changed(&checked.database)),
        Err(error) => Err(format!(
            "Cannot remove {}: {error}",
            checked.database.display()
        )),
    }
}

/// `path` as one word of a POSIX shell command: as it is when every character is one a shell
/// reads as itself, otherwise in single quotes, with each `'` written as `'\''`. The path is
/// valid UTF-8, because `database` refuses one that isn't, so the word names it exactly.
fn shell_word(path: &Path) -> String {
    let path = path.to_string_lossy();
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._+=:,@%-".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        path.into_owned()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn changed(database: &Path) -> String {
    format!(
        "{} or a directory that holds it changed after Azure Double checked it, so Azure Double \
         left it as it is. Close the browser that uses the profile, then run this command again.",
        database.display()
    )
}

/// The open profile directory and its open `Default` directory. It refuses a directory that isn't the one checked
/// before, and creates each directory that didn't exist then, readable only by its owner.
///
/// A directory that didn't exist is created only by this call, so one that appeared in the
/// meantime is refused, and `Default` is created inside the profile directory opened and
/// verified first, so nothing is created in a profile that took the checked one's place.
fn default_directory(checked: &Checked) -> Result<(File, File), String> {
    let [profile, default] = checked.directories;
    let path = checked.profile.join("Default");
    if profile.is_none() {
        create_profile(&checked.profile)?;
    }
    let top = open_directory(None, &checked.profile, profile)?;
    if default.is_none() {
        create_directory(&top, &path)?;
    }
    let default = open_directory(Some(&top), &path, default)?;
    Ok((top, default))
}

/// Creates the profile directory `path`, and the directories above it that don't exist.
/// Refuses a profile directory that exists, because it appeared after the check.
fn create_profile(path: &Path) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
    }
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(changed(path)),
        Err(error) => Err(format!("Cannot create {}: {error}", path.display())),
    }
}

/// Creates the directory `path` names inside the open directory `parent`. Refuses one that
/// exists, because it appeared after the check.
fn create_directory(parent: &File, path: &Path) -> Result<(), String> {
    let name = path.file_name().expect("a directory name");
    match mkdirat(parent, name, Mode::from_raw_mode(0o700)) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(changed(path)),
        Err(error) => Err(format!(
            "Cannot create {}: {}",
            path.display(),
            io::Error::from(error)
        )),
    }
}

/// Opens the directory `path`, relative to `parent` when it's given, without following a
/// symbolic link. Refuses a directory other than `expected`, or, when `expected` is `None`, one
/// that isn't private.
fn open_directory(
    parent: Option<&File>,
    path: &Path,
    expected: Option<Identity>,
) -> Result<File, String> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let name = match parent {
        Some(_) => Path::new(path.file_name().expect("a directory name")),
        None => path,
    };
    let opened = match parent {
        Some(parent) => openat(parent, name, flags, Mode::empty()),
        None => openat(CWD, name, flags, Mode::empty()),
    };
    let directory =
        File::from(opened.map_err(|error| {
            format!("Cannot open {}: {}", path.display(), io::Error::from(error))
        })?);
    let metadata = directory
        .metadata()
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    match expected {
        Some(expected) if (metadata.dev(), metadata.ino()) != expected => Err(changed(path)),
        _ => is_private(path, &metadata).map(|_| directory),
    }
}

/// Puts `contents` in place of the database in `directory` in one step, if it is still the
/// version `expected`, or still missing when `expected` is `None`. Returns `false`, and leaves
/// the directory as it was, when the database changed.
///
/// A new database takes a name nothing holds. A replacement swaps with the database in one step,
/// and swaps back when the database it took the place of isn't the version read, so a database
/// that changed in between is never lost.
fn publish(directory: &File, contents: &[u8], expected: Option<Version>) -> io::Result<bool> {
    publish_then(directory, contents, expected, || ())
}

/// [`publish`], running `exchanged` right after a replacement first swaps with the database, so
/// a test can change the directory at that moment.
fn publish_then(
    directory: &File,
    contents: &[u8],
    expected: Option<Version>,
    exchanged: impl FnOnce(),
) -> io::Result<bool> {
    let temporary = format!(".ServerCertificate.{}.tmp", process::id());
    let created = openat(
        directory,
        temporary.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    let mut file = File::from(created);
    let discard = || {
        let _: Result<(), Errno> = unlinkat(directory, temporary.as_str(), AtFlags::empty());
    };
    if let Err(error) = file.write_all(contents).and_then(|()| file.sync_all()) {
        discard();
        return Err(error);
    }
    let ours = Version::of(&file.metadata()?);
    let flags = if expected.is_some() {
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    match renameat_with(
        directory,
        temporary.as_str(),
        directory,
        DATABASE_NAME,
        flags,
    ) {
        Ok(()) => {}
        Err(Errno::EXIST | Errno::NOENT) => {
            discard();
            return Ok(false);
        }
        Err(error) => {
            discard();
            return Err(error.into());
        }
    }
    let Some(expected) = expected else {
        return Ok(true);
    };
    exchanged();
    // The temporary name now holds the database that was in place.
    let same = version_at(directory, &temporary);
    if matches!(same, Ok(Some(version)) if version == expected) {
        discard();
        return Ok(true);
    }
    renameat_with(
        directory,
        temporary.as_str(),
        directory,
        DATABASE_NAME,
        RenameFlags::EXCHANGE,
    )
    .map_err(|error| {
        io::Error::other(format!(
            "it changed, so the database it held is kept as {temporary}: {error}"
        ))
    })?;
    // Another database may have taken the place of the one written between the two swaps, and
    // the temporary name now holds it, so only the file written here is removed.
    if !matches!(version_at(directory, &temporary), Ok(Some(version)) if version == ours) {
        return Err(io::Error::other(format!(
            "it changed while Azure Double put it back, so the database published meanwhile is \
             kept as {temporary}"
        )));
    }
    discard();
    same.map(|_| false)
}
/// Removes the database in `directory` if it is still the version `expected`. Returns `false`,
/// and leaves the directory as it was, when the database changed.
///
/// It moves the database aside in one step, then removes it only when it is the version read,
/// and otherwise moves it back.
fn remove(directory: &File, expected: Version) -> io::Result<bool> {
    let aside = format!(".ServerCertificate.{}.removed", process::id());
    match renameat_with(
        directory,
        DATABASE_NAME,
        directory,
        aside.as_str(),
        RenameFlags::NOREPLACE,
    ) {
        Ok(()) => {}
        Err(Errno::NOENT) => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    let same = version_at(directory, &aside);
    if matches!(same, Ok(Some(version)) if version == expected) {
        unlinkat(directory, aside.as_str(), AtFlags::empty())?;
        return Ok(true);
    }
    renameat_with(
        directory,
        aside.as_str(),
        directory,
        DATABASE_NAME,
        RenameFlags::NOREPLACE,
    )
    .map_err(|error| {
        io::Error::other(format!(
            "it changed, and another database took its place, so the one it held is kept as \
             {aside}: {error}"
        ))
    })?;
    same.map(|_| false)
}

/// The version of the file `name` in `directory`, or `None` when it's missing. It looks at the
/// file without opening it for reading, so it doesn't follow a link or wait on a named pipe.
fn version_at(directory: &File, name: &str) -> io::Result<Option<Version>> {
    match openat(
        directory,
        name,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(file) => Ok(Some(Version::of(&File::from(file).metadata()?))),
        Err(Errno::NOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A new directory under the system's temporary directory, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test harness keeps its scratch directories in the system's temporary directory"
        )]
        fn new(test: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("azure-double-profile-{}-{test}", process::id()));
            drop(fs::remove_dir_all(&path));
            DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .expect("a new directory");
            Self(path)
        }

        fn open(&self) -> File {
            open_directory(None, &self.0, None).expect("a private directory")
        }

        /// Writes `contents` to the database as a new file, and returns its version.
        fn replace(&self, contents: &[u8]) -> Version {
            let new = self.0.join("new");
            fs::write(&new, contents).expect("written");
            fs::rename(&new, self.0.join(DATABASE_NAME)).expect("renamed");
            self.version()
        }

        fn version(&self) -> Version {
            Version::of(&fs::symlink_metadata(self.0.join(DATABASE_NAME)).expect("a database"))
        }

        fn entries(&self) -> Vec<(String, Vec<u8>)> {
            let mut entries: Vec<_> = fs::read_dir(&self.0)
                .expect("readable")
                .map(|entry| {
                    let entry = entry.expect("an entry");
                    let name = entry.file_name().into_string().expect("UTF-8");
                    (name, fs::read(entry.path()).expect("a file"))
                })
                .collect();
            entries.sort();
            entries
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn database(contents: &[u8]) -> Vec<(String, Vec<u8>)> {
        vec![(DATABASE_NAME.to_owned(), contents.to_vec())]
    }

    #[test]
    fn publish_replaces_the_version_it_read() {
        let scratch = Scratch::new("publish-replaces");
        let read = scratch.replace(b"old");
        assert!(publish(&scratch.open(), b"ours", Some(read)).expect("published"));
        assert_eq!(scratch.entries(), database(b"ours"));
        let mode = fs::metadata(scratch.0.join(DATABASE_NAME))
            .expect("a database")
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn publish_creates_a_database_that_is_still_missing() {
        let scratch = Scratch::new("publish-creates");
        assert!(publish(&scratch.open(), b"ours", None).expect("published"));
        assert_eq!(scratch.entries(), database(b"ours"));
    }

    #[test]
    fn publish_keeps_a_database_that_appeared_after_the_check() {
        let scratch = Scratch::new("publish-appeared");
        let directory = scratch.open();
        scratch.replace(b"theirs");
        assert!(!publish(&directory, b"ours", None).expect("checked"));
        assert_eq!(scratch.entries(), database(b"theirs"));
    }

    #[test]
    fn publish_keeps_a_database_replaced_after_it_was_read() {
        let scratch = Scratch::new("publish-replaced");
        let read = scratch.replace(b"old");
        let directory = scratch.open();
        scratch.replace(b"new");
        assert!(!publish(&directory, b"ours", Some(read)).expect("checked"));
        assert_eq!(scratch.entries(), database(b"new"));
    }

    #[test]
    fn publish_keeps_a_database_changed_in_place_after_it_was_read() {
        let scratch = Scratch::new("publish-changed");
        let read = scratch.replace(b"old");
        fs::write(scratch.0.join(DATABASE_NAME), b"changed").expect("written in place");
        assert_eq!(scratch.version().identity, read.identity);
        assert!(!publish(&scratch.open(), b"ours", Some(read)).expect("checked"));
        assert_eq!(scratch.entries(), database(b"changed"));
    }

    #[test]
    fn publish_keeps_a_database_published_while_it_puts_one_back() {
        let scratch = Scratch::new("publish-republished");
        let read = scratch.replace(b"old");
        let directory = scratch.open();
        scratch.replace(b"first");
        let problem = publish_then(&directory, b"ours", Some(read), || {
            scratch.replace(b"second");
        })
        .expect_err("refused");
        let problem = problem.to_string();
        assert!(problem.contains("is kept as"), "{problem}");
        let contents: Vec<_> = scratch
            .entries()
            .into_iter()
            .map(|(_, contents)| contents)
            .collect();
        assert_eq!(contents.len(), 2, "{problem}");
        assert!(contents.contains(&b"first".to_vec()), "{problem}");
        assert!(contents.contains(&b"second".to_vec()), "{problem}");
    }

    #[test]
    fn publish_keeps_a_directory_whose_database_was_removed_after_it_was_read() {
        let scratch = Scratch::new("publish-removed");
        let read = scratch.replace(b"old");
        fs::remove_file(scratch.0.join(DATABASE_NAME)).expect("removed");
        assert!(!publish(&scratch.open(), b"ours", Some(read)).expect("checked"));
        assert_eq!(scratch.entries(), []);
    }

    #[test]
    fn remove_removes_the_version_it_read() {
        let scratch = Scratch::new("remove-removes");
        let read = scratch.replace(b"ours");
        assert!(remove(&scratch.open(), read).expect("removed"));
        assert_eq!(scratch.entries(), []);
    }

    #[test]
    fn remove_keeps_a_database_replaced_after_it_was_read() {
        let scratch = Scratch::new("remove-replaced");
        let read = scratch.replace(b"ours");
        scratch.replace(b"theirs");
        assert!(!remove(&scratch.open(), read).expect("checked"));
        assert_eq!(scratch.entries(), database(b"theirs"));
    }

    #[test]
    fn remove_keeps_a_database_changed_in_place_after_it_was_read() {
        let scratch = Scratch::new("remove-changed");
        let read = scratch.replace(b"ours");
        fs::write(scratch.0.join(DATABASE_NAME), b"changed").expect("written in place");
        assert!(!remove(&scratch.open(), read).expect("checked"));
        assert_eq!(scratch.entries(), database(b"changed"));
    }

    #[test]
    fn open_directory_refuses_a_directory_replaced_after_the_check() {
        let scratch = Scratch::new("directory-replaced");
        let path = scratch.0.join("profile");
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("created");
        let checked = private(&path).expect("private").expect("exists");
        fs::rename(&path, scratch.0.join("moved")).expect("moved");
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("created");
        let problem = open_directory(None, &path, Some(checked)).expect_err("refused");
        assert!(
            problem.contains("changed after Azure Double checked it"),
            "{problem}"
        );
        open_directory(None, &scratch.0.join("moved"), Some(checked)).expect("the same directory");

        // With `Default` missing at the check, nothing is created in the replacement.
        let profile = Checked {
            database: path.join(DATABASE),
            profile: path.clone(),
            directories: [Some(checked), None],
        };
        let problem = default_directory(&profile).expect_err("refused");
        assert!(
            problem.contains("changed after Azure Double checked it"),
            "{problem}"
        );
        assert_eq!(fs::read_dir(&path).expect("readable").count(), 0);
    }

    #[test]
    fn default_directory_refuses_a_profile_created_after_the_check() {
        let scratch = Scratch::new("directory-created");
        let path = scratch.0.join("profile");
        let profile = Checked {
            database: path.join(DATABASE),
            profile: path.clone(),
            directories: [None, None],
        };
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("created");
        let problem = default_directory(&profile).expect_err("refused");
        assert!(
            problem.contains("changed after Azure Double checked it"),
            "{problem}"
        );
        assert_eq!(fs::read_dir(&path).expect("readable").count(), 0);
    }

    /// A browser that starts, or a journal that appears, after the first check stops the change
    /// just before it, and the database stays as it was.
    #[test]
    fn a_browser_or_journal_after_the_check_stops_the_change() {
        let scratch = Scratch::new("in-use-after-check");
        for (marker, contents) in [
            ("SingletonLock", &b""[..]),
            ("Default/ServerCertificate-wal", b""),
            ("Default/ServerCertificate-journal", b"pending"),
        ] {
            let profile = scratch.0.join(marker.replace('/', "-"));
            DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(profile.join("Default"))
                .expect("created");
            fs::write(profile.join(DATABASE), b"theirs").expect("written");
            let checked = super::database(&profile, &Environment::default())
                .expect("a profile it may change");
            let read = read_file(&checked.database)
                .expect("readable")
                .expect("a database")
                .1;
            fs::write(profile.join(marker), contents).expect("written");
            let removed = remove_database(&checked, read).expect_err("refused");
            let written = write_database(&checked, b"ours", Some(read)).expect_err("refused");
            for problem in [removed, written] {
                assert!(
                    problem.contains("A browser is using")
                        || problem.contains("hasn't finished writing"),
                    "{marker}: {problem}"
                );
            }
            assert_eq!(
                fs::read(profile.join(DATABASE)).expect("kept"),
                b"theirs",
                "{marker}"
            );
            assert_eq!(
                fs::read_dir(profile.join("Default"))
                    .expect("readable")
                    .count(),
                if marker.starts_with("Default/") { 2 } else { 1 },
                "{marker}"
            );
        }
    }

    #[test]
    fn default_directory_creates_the_missing_directories() {
        let scratch = Scratch::new("directory-missing");
        let path = scratch.0.join("profile");
        let profile = Checked {
            database: path.join(DATABASE),
            profile: path.clone(),
            directories: [None, None],
        };
        default_directory(&profile).expect("created");
        for directory in [&path, &path.join("Default")] {
            let mode = fs::symlink_metadata(directory).expect("a directory").mode();
            assert_eq!(mode & 0o777, 0o700, "{}", directory.display());
        }
    }
}
