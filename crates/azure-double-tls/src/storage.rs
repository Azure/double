//! Reads and writes files in a state directory that no other user can change.
//!
//! The installation root's private key can sign certificates for local names, so another account
//! must not be able to read the root file, replace it, or point it somewhere else. Every check
//! here is made on an open file descriptor, and files are opened relative to the open directory,
//! so a path swapped between the check and the use can't redirect a read or a write.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, Dir, Mode, OFlags};
use rustix::io::Errno;

use crate::root::RootError;

/// The largest file [`StateDirectory::read`] reads. A root file is under 1 KiB.
pub(crate) const MAX_FILE_SIZE: u64 = 64 * 1024;

/// Mode bits that let other users change a directory's entries.
const OTHERS_WRITE: u32 = 0o022;
/// Mode bits that let other users read or change a file.
const OTHERS_ANY: u32 = 0o077;

/// Opens a directory without following a symbolic link.
const DIRECTORY_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// An open state directory that belongs to the current user and that only that user can change.
#[derive(Debug)]
pub(crate) struct StateDirectory {
    directory: File,
    path: PathBuf,
}

impl StateDirectory {
    /// Opens `path`, creating it and any missing parents with owner-only permissions when it does
    /// not exist.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when `path` is a symbolic link, belongs to another user,
    /// or lets other users change its entries, and [`RootError::Io`] when it can't be created or
    /// opened.
    pub(crate) fn open(path: &Path) -> Result<Self, RootError> {
        if let Some(state) = Self::open_existing(path)? {
            return Ok(state);
        }
        create_private_directory(path).map_err(io_error(path))?;
        Self::open_existing(path)?.ok_or_else(|| io_error(path)(io::ErrorKind::NotFound.into()))
    }

    /// Opens `path` like [`StateDirectory::open`], or returns `None` when it does not exist.
    /// Creates nothing.
    ///
    /// # Errors
    ///
    /// Returns the errors [`StateDirectory::open`] returns.
    pub(crate) fn open_existing(path: &Path) -> Result<Option<Self>, RootError> {
        let directory = match rustix::fs::open(path, DIRECTORY_FLAGS, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(Errno::NOENT) => return Ok(None),
            Err(errno) => return Err(directory_refusal(path, errno)),
        };
        Self::checked(directory, path.to_owned()).map(Some)
    }

    /// Opens the directory `name` in this directory, creating it openable only by its owner when
    /// it does not exist. The same checks as [`StateDirectory::open`] apply.
    ///
    /// # Errors
    ///
    /// Returns the errors [`StateDirectory::open`] returns.
    pub(crate) fn child(&self, name: &str) -> Result<Self, RootError> {
        let path = self.path_of(name);
        match rustix::fs::mkdirat(&self.directory, name, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(errno) => return Err(errno_error(&path)(errno)),
        }
        let directory =
            match rustix::fs::openat(&self.directory, name, DIRECTORY_FLAGS, Mode::empty()) {
                Ok(fd) => File::from(fd),
                Err(errno) => return Err(directory_refusal(&path, errno)),
            };
        Self::checked(directory, path)
    }

    /// Keeps an open directory only when it belongs to the current user and no other user can
    /// change its entries.
    fn checked(directory: File, path: PathBuf) -> Result<Self, RootError> {
        let metadata = directory.metadata().map_err(io_error(&path))?;
        if let Some(reason) = privacy_problem(
            metadata.uid(),
            current_user(),
            metadata.mode(),
            OTHERS_WRITE,
        ) {
            return Err(not_private(&path, reason));
        }
        Ok(Self { directory, path })
    }

    /// The path of `name` in this directory, for messages.
    pub(crate) fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Reads the file `name`, or returns `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when the file is a symbolic link, is not a regular file,
    /// belongs to another user, or lets other users read or change it;
    /// [`RootError::Malformed`] when it is larger than [`MAX_FILE_SIZE`]; and [`RootError::Io`]
    /// when it can't be read.
    pub(crate) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, RootError> {
        let path = self.path_of(name);
        // NONBLOCK keeps a planted FIFO from stalling the open before the type check refuses it.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let mut file = match rustix::fs::openat(&self.directory, name, flags, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(Errno::NOENT) => return Ok(None),
            Err(errno) => return Err(refusal(&path, errno)),
        };
        let metadata = file.metadata().map_err(io_error(&path))?;
        let file_type = metadata.file_type();
        if !file_type.is_file() {
            let kind = if file_type.is_dir() {
                "a directory"
            } else if file_type.is_fifo() {
                "a named pipe"
            } else {
                "not a regular file"
            };
            return Err(not_private(&path, format!("it is {kind}")));
        }
        if let Some(reason) =
            privacy_problem(metadata.uid(), current_user(), metadata.mode(), OTHERS_ANY)
        {
            return Err(not_private(&path, reason));
        }
        let mut contents = Vec::new();
        io::Read::by_ref(&mut file)
            .take(MAX_FILE_SIZE + 1)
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

    /// Publishes `contents` as the file `name`, readable only by its owner, unless a file with
    /// that name already exists. Returns `false`, and leaves the existing file unchanged, when one
    /// does.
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
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let owner_only = Mode::RUSR | Mode::WUSR;
        let fd = rustix::fs::openat(&self.directory, temporary, flags, owner_only)
            .map_err(errno_error(&temporary_path))?;
        let written = write_and_sync(fd, contents);
        let linked = written.and_then(|()| {
            match rustix::fs::linkat(
                &self.directory,
                temporary,
                &self.directory,
                name,
                AtFlags::empty(),
            ) {
                Ok(()) => Ok(true),
                Err(Errno::EXIST) => Ok(false),
                Err(errno) => Err(errno.into()),
            }
        });
        rustix::fs::unlinkat(&self.directory, temporary, AtFlags::empty())
            .map_err(errno_error(&temporary_path))?;
        let linked = linked.map_err(io_error(&self.path_of(name)))?;
        rustix::fs::fsync(&self.directory).map_err(errno_error(&self.path))?;
        Ok(linked)
    }

    /// Writes `contents` as the file `name` in `into`, readable only by its owner, replacing any
    /// file with that name in one step.
    ///
    /// The contents go to the new temporary file `temporary` in this directory first, which is
    /// then renamed to `name` in `into`, so a reader never sees a partly written file. `into` is
    /// this directory or one on the same file system. Writing the temporary file outside `into`
    /// keeps it out of a certificate directory that a program reads every file of.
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
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let owner_only = Mode::RUSR | Mode::WUSR;
        let fd = rustix::fs::openat(&self.directory, temporary, flags, owner_only)
            .map_err(errno_error(&temporary_path))?;
        let replaced = write_and_sync(fd, contents)
            .map_err(io_error(&temporary_path))
            .and_then(|()| {
                rustix::fs::renameat(&self.directory, temporary, &into.directory, name)
                    .map_err(errno_error(&into.path_of(name)))
            });
        if let Err(error) = replaced {
            rustix::fs::unlinkat(&self.directory, temporary, AtFlags::empty())
                .map_err(errno_error(&temporary_path))?;
            return Err(error);
        }
        rustix::fs::fsync(&into.directory).map_err(errno_error(&into.path))
    }

    /// Removes every entry in this directory except `keep`. The entries must be files or links.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Io`] when the directory can't be read or an entry can't be removed.
    pub(crate) fn remove_all_but(&self, keep: &str) -> Result<(), RootError> {
        let mut entries = Dir::read_from(&self.directory).map_err(errno_error(&self.path))?;
        let mut others: Vec<CString> = Vec::new();
        while let Some(entry) = entries.read() {
            let entry = entry.map_err(errno_error(&self.path))?;
            let name = entry.file_name();
            let bytes = name.to_bytes();
            if bytes != b"." && bytes != b".." && bytes != keep.as_bytes() {
                others.push(name.to_owned());
            }
        }
        for name in others {
            rustix::fs::unlinkat(&self.directory, name.as_c_str(), AtFlags::empty()).map_err(
                errno_error(&self.path.join(OsStr::from_bytes(name.to_bytes()))),
            )?;
        }
        rustix::fs::fsync(&self.directory).map_err(errno_error(&self.path))
    }
}

fn write_and_sync(fd: OwnedFd, contents: &[u8]) -> io::Result<()> {
    let mut file = File::from(fd);
    file.write_all(contents)?;
    file.sync_all()
}

/// Explains why a file or directory that `owner` owns, with permission bits `mode`, is unsafe
/// for `user` to keep the installation root in, or returns `None` when it is safe. `forbidden`
/// holds the group and other permission bits that must be clear.
pub(crate) fn privacy_problem(owner: u32, user: u32, mode: u32, forbidden: u32) -> Option<String> {
    if owner != user {
        return Some(format!(
            "it belongs to user ID {owner}, not to the user running Azure Double (user ID {user})"
        ));
    }
    if mode & forbidden != 0 {
        let what = if forbidden == OTHERS_WRITE {
            "change its contents"
        } else {
            "read or change it"
        };
        return Some(format!(
            "other users can {what} (mode {:04o})",
            mode & 0o7777
        ));
    }
    None
}

fn current_user() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// Creates `directory` and any missing parents, each one openable only by its owner. A directory
/// that already exists keeps its permissions.
fn create_private_directory(directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
}

/// The refusal for a state directory that [`StateDirectory::open`] would not open. Linux reports
/// `ENOTDIR`, not `ELOOP`, for a symbolic link opened with both `O_DIRECTORY` and `O_NOFOLLOW`,
/// so this looks at the path again to name the refusal. The look only picks the message; the
/// open already refused.
fn directory_refusal(path: &Path, errno: Errno) -> RootError {
    let linked = std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink());
    if linked && matches!(errno, Errno::LOOP | Errno::NOTDIR) {
        return not_private(path, "it is a symbolic link".to_owned());
    }
    refusal(path, errno)
}

/// Turns a failed open into an error. A symbolic link is refused rather than followed.
fn refusal(path: &Path, errno: Errno) -> RootError {
    match errno {
        Errno::LOOP => not_private(path, "it is a symbolic link".to_owned()),
        Errno::NOTDIR => not_private(path, "it is not a directory".to_owned()),
        other => io_error(path)(other.into()),
    }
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

fn errno_error(path: &Path) -> impl FnOnce(Errno) -> RootError + '_ {
    move |errno| io_error(path)(errno.into())
}

#[cfg(test)]
mod tests {
    use super::{OTHERS_ANY, OTHERS_WRITE, privacy_problem};

    #[test]
    fn privacy_problem_accepts_only_the_owners_private_modes() {
        let me = 1000;
        for (owner, mode, forbidden, expected) in [
            (me, 0o40_700, OTHERS_WRITE, None),
            (me, 0o40_755, OTHERS_WRITE, None),
            (me, 0o41_755, OTHERS_WRITE, None),
            (
                me,
                0o40_775,
                OTHERS_WRITE,
                Some("change its contents (mode 0775)"),
            ),
            (
                me,
                0o40_757,
                OTHERS_WRITE,
                Some("change its contents (mode 0757)"),
            ),
            (
                me,
                0o41_777,
                OTHERS_WRITE,
                Some("change its contents (mode 1777)"),
            ),
            (me, 0o100_600, OTHERS_ANY, None),
            (me, 0o100_400, OTHERS_ANY, None),
            (
                me,
                0o100_640,
                OTHERS_ANY,
                Some("read or change it (mode 0640)"),
            ),
            (
                me,
                0o100_604,
                OTHERS_ANY,
                Some("read or change it (mode 0604)"),
            ),
            (0, 0o40_700, OTHERS_WRITE, Some("user ID 0, not")),
            (1001, 0o100_600, OTHERS_ANY, Some("user ID 1001, not")),
        ] {
            let problem = privacy_problem(owner, me, mode, forbidden);
            match (expected, &problem) {
                (None, None) => {}
                (Some(part), Some(reason)) if reason.contains(part) => {}
                _ => panic!("owner {owner} mode {mode:o}: {problem:?}, expected {expected:?}"),
            }
        }
    }
}
