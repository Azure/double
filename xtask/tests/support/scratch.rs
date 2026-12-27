//! A new, empty directory that a test owns. Dropping it removes the directory, also when an
//! assertion fails, and discards a failure to remove it. A test that must not leave the directory
//! ends with [`Scratch::remove`], which reports that failure.

use std::fs;
use std::io::{self, ErrorKind};
use std::mem::{self, ManuallyDrop};
use std::path::{Path, PathBuf};
use std::process;

#[derive(Debug)]
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    /// Creates `<prefix>-<name>-<process>-<attempt>` in the system's temporary directory. A
    /// directory that already exists belongs to another run, so the next free name is used.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub(crate) fn new(prefix: &str, name: &str) -> Self {
        let base = std::env::temp_dir();
        for attempt in 0.. {
            let dir = base.join(format!("{prefix}-{name}-{}-{attempt}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create {}: {error}", dir.display()),
            }
        }
        unreachable!("some attempt finds a free name")
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Removes the directory and returns the failure that dropping the guard would discard. The
    /// directory is removed once: the guard isn't dropped afterwards.
    pub(crate) fn remove(self) -> io::Result<()> {
        let mut scratch = ManuallyDrop::new(self);
        fs::remove_dir_all(mem::take(&mut scratch.0))
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The explicit removal reports a directory it can't remove, here one that is already gone.
#[test]
fn remove_reports_a_directory_it_cannot_remove() {
    let scratch = Scratch::new("xtask-scratch", "removed");
    fs::remove_dir(&scratch.0).expect("the empty directory is removed");
    let error = scratch.remove().expect_err("the removal fails");
    assert_eq!(error.kind(), ErrorKind::NotFound, "{error}");
}
