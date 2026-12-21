//! A new, empty directory that a test owns. Dropping it removes the directory, also when an
//! assertion fails.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process;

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
