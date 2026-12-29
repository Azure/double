//! Makes a named pipe for a test and removes it when the test ends.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// A named pipe a test made, removed when the test ends, whether it passes or fails. A tool that
/// opens a leftover pipe to clean its folder would wait for a writer. The field is the pipe's
/// path.
pub(crate) struct Pipe(pub(crate) PathBuf);

impl Pipe {
    /// Makes a named pipe at `path`, which must not exist.
    pub(crate) fn make(path: PathBuf) -> Self {
        let made = Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo starts");
        assert!(made.success(), "mkfifo: {made}");
        // The guard exists only once the pipe does. A file that was already at the path isn't
        // this test's to remove.
        Self(path)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
