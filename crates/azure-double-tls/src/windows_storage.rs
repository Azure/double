//! Reads and writes files in a state directory that no other user can change, on Windows.
//!
//! This is the Windows counterpart of the Unix module of the same name, with the same API and
//! the same refusals. Where Unix checks a file's owner and mode, this checks its owner and its
//! access list: the user running Azure Double, `SYSTEM`, and Administrators may have any access,
//! as the owner and the superuser may on Unix, and no one else may read or change a file, or
//! change a directory's entries.
//!
//! Every check is made on an open handle that was opened without following a symbolic link or
//! junction. The state directory's handle stays open while it is in use and lets no one delete
//! or rename it, so the path the checks covered keeps naming the same directory.

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use azure_double_windows_security::{
    Ace, AceKind, Security, Sid, create_directory, create_file, open_no_follow, security_of,
};

use crate::root::RootError;

/// The largest file [`StateDirectory::read`] reads. A root file is under 1 KiB.
pub(crate) const MAX_FILE_SIZE: u64 = 64 * 1024;

/// `FILE_ATTRIBUTE_DIRECTORY`.
const DIRECTORY: u32 = 0x10;
/// `FILE_ATTRIBUTE_REPARSE_POINT`, which symbolic links and junctions have.
const REPARSE_POINT: u32 = 0x400;

/// The only access rights another user may have on a directory, which let them list and read it:
/// `FILE_LIST_DIRECTORY`, `FILE_READ_EA`, `FILE_TRAVERSE`, `FILE_READ_ATTRIBUTES`,
/// `READ_CONTROL`, `SYNCHRONIZE`, `GENERIC_EXECUTE`, and `GENERIC_READ`, from
/// <https://learn.microsoft.com/en-us/windows/win32/fileio/file-access-rights-constants>.
const READ_ONLY: u32 = 0x1 | 0x8 | 0x20 | 0x80 | 0x2_0000 | 0x10_0000 | 0x2000_0000 | 0x8000_0000;

/// What another user may have on a checked path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A directory, which other users may read but not change.
    Directory,
    /// A file, which other users may neither read nor change.
    File,
}

/// An open state directory that belongs to the current user and that only that user can change.
#[derive(Debug)]
pub(crate) struct StateDirectory {
    /// Held open so that no one can delete or rename the directory while it is in use.
    _directory: File,
    path: PathBuf,
    users: Users,
}

impl StateDirectory {
    /// Opens `path`, creating it and any missing parents with access lists of their own when it
    /// does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when `path` is a symbolic link or junction, belongs to
    /// another user, or lets other users change its entries, and [`RootError::Io`] when it
    /// can't be created or opened.
    pub(crate) fn open(path: &Path) -> Result<Self, RootError> {
        let users = Users::current().map_err(io_error(path))?;
        if let Some(state) = Self::open_with(path, &users)? {
            return Ok(state);
        }
        let mut missing = Vec::new();
        let mut next = Some(path);
        while let Some(directory) = next {
            match std::fs::symlink_metadata(directory) {
                Ok(_) => break,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    missing.push(directory);
                    next = directory
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty());
                }
                Err(error) => return Err(io_error(directory)(error)),
            }
        }
        for directory in missing.into_iter().rev() {
            users.create_directory(directory)?;
        }
        Self::open_with(path, &users)?.ok_or_else(|| io_error(path)(io::ErrorKind::NotFound.into()))
    }

    /// Opens `path` like [`StateDirectory::open`], or returns `None` when it does not exist.
    /// Creates nothing.
    ///
    /// # Errors
    ///
    /// Returns the errors [`StateDirectory::open`] returns.
    pub(crate) fn open_existing(path: &Path) -> Result<Option<Self>, RootError> {
        let users = Users::current().map_err(io_error(path))?;
        Self::open_with(path, &users)
    }

    fn open_with(path: &Path, users: &Users) -> Result<Option<Self>, RootError> {
        let Some(directory) = open_checked(path, users, Kind::Directory)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            _directory: directory,
            path: path.to_owned(),
            users: users.clone(),
        }))
    }

    /// Opens the directory `name` in this directory, creating it with an access list of its own
    /// when it does not exist. The same checks as [`StateDirectory::open`] apply.
    ///
    /// # Errors
    ///
    /// Returns the errors [`StateDirectory::open`] returns.
    pub(crate) fn child(&self, name: &str) -> Result<Self, RootError> {
        let path = self.path_of(name);
        self.users.create_directory(&path)?;
        Self::open_with(&path, &self.users)?
            .ok_or_else(|| io_error(&path)(io::ErrorKind::NotFound.into()))
    }

    /// The path of `name` in this directory, for messages.
    pub(crate) fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Reads the file `name`, or returns `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when the file is a symbolic link or junction, is a
    /// directory, belongs to another user, or lets other users read or change it;
    /// [`RootError::Malformed`] when it is larger than [`MAX_FILE_SIZE`]; and [`RootError::Io`]
    /// when it can't be read.
    pub(crate) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, RootError> {
        let path = self.path_of(name);
        let Some(file) = open_checked(&path, &self.users, Kind::File)? else {
            return Ok(None);
        };
        let mut contents = Vec::new();
        file.take(MAX_FILE_SIZE + 1)
            .read_to_end(&mut contents)
            .map_err(io_error(&path))?;
        if u64::try_from(contents.len()).unwrap_or(u64::MAX) > MAX_FILE_SIZE {
            return Err(RootError::Malformed {
                path,
                reason: format!("it is larger than {} KiB", MAX_FILE_SIZE / 1024),
            });
        }
        Ok(Some(contents))
    }

    /// Publishes `contents` as the file `name`, readable only by the current user, `SYSTEM`, and
    /// Administrators, unless a file with that name already exists. Returns `false`, and leaves
    /// the existing file unchanged, when one does.
    ///
    /// The contents go to a new temporary file first, which is then linked to `name`, so a reader
    /// never sees a partly written file. `temporary` names that file and must be unique.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Io`] when a file can't be written, linked, or removed.
    pub(crate) fn publish(
        &self,
        name: &str,
        temporary: &str,
        contents: &[u8],
    ) -> Result<bool, RootError> {
        let temporary_path = self.path_of(temporary);
        let target = self.path_of(name);
        let linked = self.write_new(&temporary_path, contents).and_then(|()| {
            match std::fs::hard_link(&temporary_path, &target) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                Err(error) => Err(io_error(&target)(error)),
            }
        });
        let removed = match std::fs::remove_file(&temporary_path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(io_error(&temporary_path)(error))
            }
            _ => Ok(()),
        };
        // The first error explains what went wrong; a failed removal after it adds nothing.
        let published = linked?;
        removed.map(|()| published)
    }

    /// Writes `contents` as the file `name` in `into`, readable only by the current user,
    /// `SYSTEM`, and Administrators, replacing any file with that name in one step.
    ///
    /// The contents go to the new temporary file `temporary` in this directory first, which is
    /// then renamed to `name` in `into`, so a reader never sees a partly written file, and a
    /// program that reads every file in `into` never sees the temporary one.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Io`] when a file can't be written, renamed, or removed.
    pub(crate) fn replace(
        &self,
        temporary: &str,
        into: &Self,
        name: &str,
        contents: &[u8],
    ) -> Result<(), RootError> {
        let temporary_path = self.path_of(temporary);
        let target = into.path_of(name);
        let replaced = self
            .write_new(&temporary_path, contents)
            .and_then(|()| std::fs::rename(&temporary_path, &target).map_err(io_error(&target)));
        if let Err(error) = replaced {
            if std::fs::symlink_metadata(&temporary_path).is_ok() {
                std::fs::remove_file(&temporary_path).map_err(io_error(&temporary_path))?;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Removes every entry in this directory except `keep`. The entries must be files or links.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Io`] when the directory can't be read or an entry can't be removed.
    pub(crate) fn remove_all_but(&self, keep: &str) -> Result<(), RootError> {
        let entries = std::fs::read_dir(&self.path).map_err(io_error(&self.path))?;
        for entry in entries {
            let entry = entry.map_err(io_error(&self.path))?;
            if entry.file_name() != keep {
                let path = entry.path();
                std::fs::remove_file(&path).map_err(io_error(&path))?;
            }
        }
        Ok(())
    }

    /// Writes `contents` to the new file `path`, created with the private access list.
    fn write_new(&self, path: &Path, contents: &[u8]) -> Result<(), RootError> {
        let mut file = create_file(path, &self.users.me, &self.users.full_control())
            .map_err(io_error(path))?;
        file.write_all(contents)
            .and_then(|()| file.sync_all())
            .map_err(io_error(path))
    }
}

/// The users who may have any access to the installation root: the current user, `SYSTEM`, and
/// Administrators. The current user owns what Azure Double creates.
#[derive(Debug, Clone)]
struct Users {
    me: Sid,
    system: Sid,
    administrators: Sid,
    owner_rights: Sid,
}

impl Users {
    fn current() -> io::Result<Self> {
        Ok(Self {
            me: Sid::current_user()?,
            system: Sid::local_system(),
            administrators: Sid::administrators(),
            owner_rights: Sid::owner_rights(),
        })
    }

    fn full_control(&self) -> [&Sid; 3] {
        [&self.me, &self.system, &self.administrators]
    }

    /// Whether `sid` is one of these users. `OWNER RIGHTS` counts, because only one of these
    /// users can own a path that passes the owner check.
    fn includes(&self, sid: &Sid) -> bool {
        self.full_control().contains(&sid) || *sid == self.owner_rights
    }

    /// Creates the directory `path` with the private access list, or does nothing when something
    /// is already there.
    fn create_directory(&self, path: &Path) -> Result<(), RootError> {
        match create_directory(path, &self.me, &self.full_control()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(io_error(path)(error)),
        }
    }
}

/// Opens `path` without following a link and keeps it only when it is a `kind` that only
/// `users` can change, or read too for a file. Returns `None` when nothing is at `path`.
fn open_checked(path: &Path, users: &Users, kind: Kind) -> Result<Option<File>, RootError> {
    let file = match open_no_follow(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(path)(error)),
    };
    let attributes = file.metadata().map_err(io_error(path))?.file_attributes();
    if attributes & REPARSE_POINT != 0 {
        return Err(not_private(
            path,
            "it is a symbolic link or junction".to_owned(),
        ));
    }
    match (kind, attributes & DIRECTORY != 0) {
        (Kind::Directory, false) => {
            return Err(not_private(path, "it is not a directory".to_owned()));
        }
        (Kind::File, true) => return Err(not_private(path, "it is a directory".to_owned())),
        _ => {}
    }
    let security = security_of(&file).map_err(io_error(path))?;
    if let Some(reason) = privacy_problem(&security, users, kind, path) {
        return Err(not_private(path, reason));
    }
    Ok(Some(file))
}

/// Explains why a `kind` at `path` with `security` is unsafe to keep the installation root in,
/// or returns `None` when only `users` can change it, or read it too for a file. The
/// explanation ends with the `icacls` command that makes `path` private.
fn privacy_problem(security: &Security, users: &Users, kind: Kind, path: &Path) -> Option<String> {
    if !users.includes(&security.owner) {
        return Some(format!(
            "it belongs to {}, not to the user running Azure Double ({}){}",
            security.owner,
            users.me,
            fix(users, kind, path)
        ));
    }
    let Some(entries) = &security.dacl else {
        return Some(format!(
            "it has no access list, so every user can read and change it{}",
            fix(users, kind, path)
        ));
    };
    let problem = entries
        .iter()
        .find_map(|entry| entry_problem(entry, users, kind))?;
    Some(format!("{problem}{}", fix(users, kind, path)))
}

/// Explains why the access-list entry `entry` lets someone other than `users` into a `kind`.
fn entry_problem(entry: &Ace, users: &Users, kind: Kind) -> Option<String> {
    if entry.inherit_only {
        return None;
    }
    let trustee = match (&entry.kind, &entry.trustee) {
        (AceKind::Denied, _) => return None,
        (AceKind::Allowed, Some(trustee)) => trustee,
        (AceKind::Other(code), _) => {
            return Some(format!(
                "its access list has an entry of type {code}, which Azure Double can't check"
            ));
        }
        (AceKind::Allowed, None) => {
            return Some(
                "its access list grants access to a user Azure Double can't identify".to_owned(),
            );
        }
    };
    if users.includes(trustee) {
        return None;
    }
    let (rights, what) = match kind {
        Kind::Directory => (entry.mask & !READ_ONLY, "change its contents"),
        Kind::File => (entry.mask, "read or change it"),
    };
    if rights == 0 {
        return None;
    }
    let from = if entry.inherited {
        ", inherited from its parent"
    } else {
        ""
    };
    Some(format!(
        "other users can {what}: {trustee} has access mask {:#x}{from}",
        entry.mask
    ))
}

/// The `icacls` command that removes every inherited entry from `path` and grants full control
/// only to `users`, ready to paste into PowerShell.
fn fix(users: &Users, kind: Kind, path: &Path) -> String {
    let inheritance = match kind {
        Kind::Directory => "(OI)(CI)",
        Kind::File => "",
    };
    let grants: Vec<String> = users
        .full_control()
        .iter()
        .map(|sid| powershell_string(&format!("*{sid}:{inheritance}F")))
        .collect();
    format!(
        ". To keep only your own access, review and remove any other entries, then run in \
         PowerShell: icacls {} /inheritance:r /grant:r {}",
        powershell_string(&path.to_string_lossy()),
        grants.join(" ")
    )
}

/// `value` as a PowerShell string literal: in single quotation marks, with each character
/// PowerShell treats as a single quotation mark doubled, so PowerShell reads exactly `value`.
#[must_use]
pub fn powershell_string(value: &str) -> String {
    let mut literal = String::with_capacity(value.len() + 2);
    literal.push('\'');
    for character in value.chars() {
        if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
            literal.push(character);
        }
        literal.push(character);
    }
    literal.push('\'');
    literal
}

fn not_private(path: &Path, reason: String) -> RootError {
    RootError::NotPrivate {
        path: path.to_owned(),
        reason,
    }
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> RootError + '_ {
    move |source| RootError::Io {
        path: path.to_owned(),
        source,
    }
}
