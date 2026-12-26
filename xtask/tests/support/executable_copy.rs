//! Copies a built program that a test runs under another name or from another folder.

use std::path::Path;

/// Copies the program `from` to `to` and makes the copy executable, so the test can run it at once.
/// A file already at `to` is overwritten.
///
/// On Unix a child process makes the copy, so this process never holds the copy open for writing.
/// The `write_executable` helper in `executable.rs` explains why Linux could refuse to run the copy
/// otherwise.
pub(crate) fn copy_executable(from: &Path, to: &Path) {
    #[cfg(unix)]
    {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", r#"cp "$1" "$2" && chmod 755 "$2""#, "sh"])
            .args([from, to])
            .status()
            .expect("the shell starts");
        assert!(
            status.success(),
            "{} is copied to {}",
            from.display(),
            to.display()
        );
    }
    // Elsewhere no child shares this process's handles.
    #[cfg(not(unix))]
    std::fs::copy(from, to).expect("the program is copied");
}
