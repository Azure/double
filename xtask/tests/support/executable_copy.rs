//! Copies a built program that a test runs under another name or from another folder.

use std::io;
use std::path::Path;

/// Copies the program `from` to `to` and makes the copy executable, so the test can run it at once.
/// A file already at `to` is overwritten.
///
/// On Unix a child process makes the copy, so this process never holds the copy open for writing.
/// The `write_executable` helper in `executable.rs` explains why Linux could refuse to run the copy
/// otherwise.
pub(crate) fn copy_executable(from: &Path, to: &Path) {
    if let Err(error) = try_copy_executable(from, to) {
        panic!("the program is copied: {error}");
    }
}

/// Copies like [`copy_executable`] and returns the failure, for a caller that reports it itself.
/// The error names both paths.
pub(crate) fn try_copy_executable(from: &Path, to: &Path) -> io::Result<()> {
    let failed = |reason: &dyn std::fmt::Display| {
        io::Error::other(format!(
            "cannot copy {} to {}: {reason}",
            from.display(),
            to.display()
        ))
    };
    #[cfg(unix)]
    {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", r#"cp "$1" "$2" && chmod 755 "$2""#, "sh"])
            .args([from, to])
            .status()
            .map_err(|error| failed(&error))?;
        if status.success() {
            Ok(())
        } else {
            Err(failed(&status))
        }
    }
    // Elsewhere no child shares this process's handles.
    #[cfg(not(unix))]
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| failed(&error))
}
