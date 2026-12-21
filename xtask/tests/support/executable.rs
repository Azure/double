//! Writes a stand-in program that a test runs.

use std::path::Path;

/// Writes `text` to `path` and makes the file executable, so the test can run it at once.
///
/// On Unix a shell writes the file, not this process. Linux refuses to run a file that any process
/// holds open for writing, with "Text file busy". A process that another test thread starts while
/// this one holds the file open for writing keeps a copy of that handle until it runs its own
/// program. Renaming the file into place doesn't help, because the copy refers to the same file,
/// and retrying only waits out the copies that happen to close in time. Because this process never
/// opens the file, no process that another test starts can hold it open.
pub(crate) fn write_executable(path: &Path, text: &str) {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::process::{Command, Stdio};

        let mut writer = Command::new("/bin/sh")
            .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("the shell starts");
        writer
            .stdin
            .take()
            .expect("the shell reads the program")
            .write_all(text.as_bytes())
            .expect("the program is sent");
        assert!(
            writer.wait().expect("the shell ends").success(),
            "{} is written",
            path.display()
        );
    }
    // Elsewhere no child shares this process's handles, and Git's bash runs a file that starts
    // with `#!` whatever its mode.
    #[cfg(not(unix))]
    std::fs::write(path, text).expect("the stand-in is written");
}
