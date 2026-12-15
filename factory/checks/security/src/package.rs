//! Starts the package under test and waits for its ready line.

use serde::Deserialize;
use std::{
    io::{self, BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// A running package. Dropping it stops the process.
#[derive(Debug)]
pub struct Package {
    child: Child,
    /// The URL from the package's ready line.
    pub url: String,
}

/// The first line the package prints on standard output.
#[derive(Deserialize)]
struct Ready {
    url: String,
    ready: bool,
}

/// Starts `artifact` with no arguments and waits up to `wait` for its first output line, a JSON
/// object with `url` and `"ready": true`. The package's later output is read and discarded so
/// it never blocks on a full pipe.
pub fn start(artifact: &Path, wait: Duration) -> Result<Package, String> {
    let mut child = Command::new(artifact)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot start `{}`: {error}", artifact.display()))?;
    let stdout = child.stdout.take();
    let mut package = Package {
        child,
        url: String::new(),
    };
    let stdout = stdout.ok_or("the package's standard output isn't readable")?;
    let (lines, first) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let read = reader.read_line(&mut line);
        let ended = !matches!(read, Ok(1..));
        if lines.send(read.map(|_| line)).is_ok() && !ended {
            // The receiver only wants the first line; the rest is drained until the package exits.
            io::copy(&mut reader, &mut io::sink()).unwrap_or_default();
        }
    });
    let line = match first.recv_timeout(wait) {
        Ok(Ok(line)) if !line.is_empty() => line,
        Ok(Ok(_)) => return Err("the package exited before it printed a ready line".to_owned()),
        Ok(Err(error)) => return Err(format!("cannot read the package's output: {error}")),
        Err(_) => {
            let seconds = wait.as_secs();
            return Err(format!(
                "the package printed no ready line within {seconds} s"
            ));
        }
    };
    let ready: Ready = serde_json::from_str(line.trim())
        .map_err(|error| format!("the ready line `{}` isn't valid: {error}", line.trim()))?;
    if !ready.ready {
        return Err(format!("the ready line `{}` isn't ready", line.trim()));
    }
    package.url = ready.url;
    Ok(package)
}

impl Drop for Package {
    fn drop(&mut self) {
        // The process may have exited already; either way it is gone afterwards.
        self.child.kill().unwrap_or_default();
        self.child.wait().map(drop).unwrap_or_default();
    }
}
