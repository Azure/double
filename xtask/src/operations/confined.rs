//! Reads and replaces pages without following a link, so that a path that changes after it was
//! checked can't take the task outside the workspace. Unix opens each part of a path inside the
//! folder before it. Windows holds each folder open so that nothing can rename or replace it.

pub(super) use self::system::{read, replace};

#[cfg(unix)]
mod system {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use rustix::fs::{AtFlags, CWD, Mode, OFlags, openat, renameat, unlinkat};

    /// The text of the file at `path`, relative to `root`.
    pub(crate) fn read(root: &Path, path: &str) -> io::Result<String> {
        let (folder, name) = folder(root, path)?;
        let mut text = String::new();
        open(&folder, name)?.read_to_string(&mut text)?;
        Ok(text)
    }

    /// Puts a new file with `text` in the place of the file at `path`, relative to `root`, with
    /// the same permissions. The old file is never written to, so another name for it keeps its
    /// text.
    pub(crate) fn replace(root: &Path, path: &str, text: &str) -> io::Result<()> {
        let (folder, name) = folder(root, path)?;
        let permissions = open(&folder, name)?.metadata()?.permissions();
        let next = format!(".{name}.{}.tmp", std::process::id());
        let mut file = File::from(openat(
            &folder,
            &next,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )?);
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| {
                file.set_permissions(std::fs::Permissions::from_mode(permissions.mode() & 0o777))
            })
            .and_then(|()| Ok(renameat(&folder, &next, &folder, name)?));
        if written.is_err() {
            // The write's own error says more than a failure to remove the new file.
            let _ = unlinkat(&folder, &next, AtFlags::empty());
        }
        written
    }

    /// The folder that holds `path`, opened one part at a time, and the file's name in it.
    fn folder<'a>(root: &Path, path: &'a str) -> io::Result<(OwnedFd, &'a str)> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let mut folder = openat(CWD, root, flags, Mode::empty())?;
        let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
        for part in folders.split('/').filter(|part| !part.is_empty()) {
            folder = openat(&folder, part, flags | OFlags::NOFOLLOW, Mode::empty())?;
        }
        Ok((folder, name))
    }

    /// The regular file `name` in `folder`.
    fn open(folder: &OwnedFd, name: &str) -> io::Result<File> {
        // `NONBLOCK` keeps a pipe in the file's place from holding the task up.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(openat(folder, name, flags, Mode::empty())?);
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "it isn't a regular file",
            ));
        }
        Ok(file)
    }
}

#[cfg(windows)]
mod system {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    // `CreateFileW` values from the Windows headers.
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    /// Opens a link or junction itself instead of what it points to.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    /// Lets a folder be opened.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

    /// The text of the file at `path`, relative to `root`.
    pub(crate) fn read(root: &Path, path: &str) -> io::Result<String> {
        let held = hold(root, path)?;
        let mut text = String::new();
        held.open()?.read_to_string(&mut text)?;
        Ok(text)
    }

    /// Puts a new file with `text` in the place of the file at `path`, relative to `root`. The
    /// old file is never written to, so another name for it keeps its text.
    pub(crate) fn replace(root: &Path, path: &str, text: &str) -> io::Result<()> {
        let held = hold(root, path)?;
        // Open until the new file is in the folder, so that the folder is never empty.
        let page = held.open()?;
        let mut next = held.file.clone().into_os_string();
        next.push(format!(".{}.tmp", std::process::id()));
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&next)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .and_then(|()| {
                drop(page);
                fs::rename(&next, &held.file)
            });
        if written.is_err() {
            // The write's own error says more than a failure to remove the new file.
            let _ = fs::remove_file(&next);
        }
        written
    }

    /// A file's full path, with the folders down to it held open.
    pub(super) struct Held {
        file: PathBuf,
        folders: Vec<File>,
    }

    impl Held {
        /// Opens the regular file there without sharing it for deletion, and checks that its
        /// folder is still a folder. A folder with a file in it can't be made into a junction.
        fn open(&self) -> io::Result<File> {
            let file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&self.file)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "it isn't a regular file",
                ));
            }
            if let Some(folder) = self.folders.last() {
                plain(folder)?;
            }
            Ok(file)
        }
    }

    /// Opens the folders down to `path`, relative to `root`, one at a time. None is shared for
    /// deletion, so until the handles close, none can be renamed or removed, and the file's full
    /// path keeps leading through the same folders.
    pub(super) fn hold(root: &Path, path: &str) -> io::Result<Held> {
        let mut at = fs::canonicalize(root)?;
        let mut folders = vec![folder(&at)?];
        let (parents, name) = path.rsplit_once('/').unwrap_or(("", path));
        for part in parents.split('/').filter(|part| !part.is_empty()) {
            at.push(part);
            folders.push(folder(&at)?);
        }
        at.push(name);
        Ok(Held { file: at, folders })
    }

    /// A handle that holds the folder at `path`, which must not be a link or a junction.
    fn folder(path: &Path) -> io::Result<File> {
        let folder = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        plain(&folder)?;
        Ok(folder)
    }

    /// An error unless the handle's folder is a folder and not a link or a junction.
    fn plain(folder: &File) -> io::Result<()> {
        if folder.metadata()?.is_dir() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a folder on the way to it is a link or isn't a folder",
            ))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::operations::confined::tests::scratch;

        #[test]
        fn a_folder_on_the_way_to_a_page_cannot_be_swapped_while_it_is_held() {
            let root = scratch("held");
            fs::write(root.join("pages/page.md"), "old\n").expect("the page is written");

            let held = hold(&root, "pages/page.md").expect("the folders are held");
            fs::rename(root.join("pages"), root.join("moved")).expect_err("the folder is held");
            drop(held);

            fs::rename(root.join("pages"), root.join("moved")).expect("the folder is released");
            fs::remove_dir_all(&root).expect("the scratch folder is removed");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    /// An empty folder of this test's own, with a `pages` folder in it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(super) fn scratch(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("xtask-confined-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("pages")).expect("the folders are created");
        root
    }

    /// Makes `link` lead to the folder `target`: a symbolic link, or on Windows a junction,
    /// which needs no privilege.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("a folder link");
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([link, target])
                .status()
                .expect("cmd starts")
                .success(),
            "a junction"
        );
    }

    #[test]
    fn a_linked_folder_that_appears_after_the_check_is_neither_read_nor_written_through() {
        let root = scratch("folder-link");
        fs::create_dir(root.join("outside")).expect("a folder");
        fs::write(root.join("outside/page.md"), "outside\n").expect("the target is written");
        link_folder(&root.join("outside"), &root.join("linked"));
        // A link where the page should be.
        // `cmd` would read a forward slash in a path as the start of a switch.
        link_folder(&root.join("outside"), &root.join("pages").join("page.md"));

        for path in ["linked/page.md", "pages/page.md"] {
            read(&root, path).expect_err(path);
            replace(&root, path, "new\n").expect_err(path);
        }
        assert_eq!(
            fs::read_to_string(root.join("outside/page.md")).expect("the target is readable"),
            "outside\n"
        );
        fs::remove_dir_all(&root).expect("the scratch folder is removed");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_page_that_appears_after_the_check_is_neither_read_nor_written_through() {
        let root = scratch("file-link");
        fs::write(root.join("outside.md"), "outside\n").expect("the target is written");
        std::os::unix::fs::symlink(root.join("outside.md"), root.join("pages/page.md"))
            .expect("a file link");

        read(&root, "pages/page.md").expect_err("a link is not read");
        replace(&root, "pages/page.md", "new\n").expect_err("a link is not replaced");
        assert_eq!(
            fs::read_to_string(root.join("outside.md")).expect("the target is readable"),
            "outside\n"
        );
        fs::remove_dir_all(&root).expect("the scratch folder is removed");
    }

    #[test]
    fn a_replaced_page_is_a_new_file() {
        let root = scratch("replace");
        let page = root.join("pages/page.md");
        fs::write(&page, "old\n").expect("the page is written");
        #[cfg(unix)]
        set_mode(&page, 0o640);
        fs::hard_link(&page, root.join("other.md")).expect("a second name");

        replace(&root, "pages/page.md", "new\n").expect("the page is replaced");

        assert_eq!(read(&root, "pages/page.md").expect("readable"), "new\n");
        assert_eq!(read(&root, "other.md").expect("readable"), "old\n");
        #[cfg(unix)]
        assert_eq!(mode(&page), 0o640, "the permissions are kept");
        assert_eq!(fs::read_dir(root.join("pages")).expect("listed").count(), 1);
        fs::remove_dir_all(&root).expect("the scratch folder is removed");
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("a mode");
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }
}
