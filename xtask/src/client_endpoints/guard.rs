//! Removes the pod this run created when the task ends before its own cleanup runs, as after
//! Ctrl+C.

use std::error::Error;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};

/// Reads the ID of the pod the run created, then waits for a second line. When its input ends
/// before an ID arrives, it does nothing. When the input ends after the ID, because the task
/// ended, it removes that pod; `--ignore` makes the removal succeed when the pod is gone.
const WATCH: &str =
    r#"read id || exit 0; read line || podman pod rm --force --ignore "$id" > /dev/null 2>&1"#;

/// A process that removes the run's pod unless the task releases it.
#[derive(Debug)]
pub(crate) struct Guard {
    child: Child,
    stdin: Option<ChildStdin>,
    watching: bool,
}

impl Guard {
    /// Starts the watcher. It runs in its own process group, so the interrupt that Ctrl+C sends
    /// to the task's group doesn't reach it.
    pub(crate) fn start() -> Result<Self, Box<dyn Error>> {
        let mut command = Command::new("sh");
        command
            .args(["-c", WATCH])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("could not start the pod's cleanup watcher: {error}"))?;
        let stdin = child.stdin.take();
        Ok(Self {
            child,
            stdin,
            watching: false,
        })
    }

    /// Gives the watcher the ID of the pod this run created.
    pub(crate) fn watch(&mut self, id: &str) -> Result<(), Box<dyn Error>> {
        if let Some(stdin) = self.stdin.as_mut() {
            writeln!(stdin, "{id}")?;
            self.watching = true;
        }
        Ok(())
    }

    /// Tells the watcher that the task removed the pod itself, or that there is no pod, and
    /// waits for it to end.
    pub(crate) fn release(mut self) -> Result<(), Box<dyn Error>> {
        if let Some(mut stdin) = self.stdin.take()
            && self.watching
        {
            stdin.write_all(b"done\n")?;
        }
        self.child.wait()?;
        Ok(())
    }
}
