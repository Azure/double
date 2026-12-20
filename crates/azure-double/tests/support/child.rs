//! A process a test starts and supervises. It reads the process's standard output line by line and
//! its standard error to the end, bounds every wait, and kills and reaps the process when a wait
//! runs out and when it's dropped. A test that fails while it holds the process gets the
//! process's standard error in its failure report. Each test builds its own command line and
//! checks its own results; this module owns only the process. A test declares this module once,
//! at its root, and the support modules that start Azure Double use it from there.

use std::io::{self, BufRead as _, BufReader, Read as _};
use std::process::{self, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

/// Bounds every wait, so a hung server fails the test instead of stalling the run.
pub const HANG_LIMIT: Duration = Duration::from_secs(10);
/// How often [`Child::exit_within`] checks whether the process has exited. Counting checks bounds
/// the wait without reading a clock.
const POLL: Duration = Duration::from_millis(10);

/// A running process with standard input closed and both outputs read by threads of their own,
/// so a full pipe never blocks it. Dropping it kills and reaps the process.
pub struct Child {
    process: process::Child,
    lines: Receiver<String>,
    stderr: Option<JoinHandle<String>>,
}

impl Child {
    /// Starts `command` with standard input closed and both outputs piped.
    pub fn spawn(command: &mut Command) -> Self {
        let mut process = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let stdout = process.stdout.take().expect("standard output is piped");
        let mut stderr = process.stderr.take().expect("standard error is piped");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&line).into_owned();
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let stderr = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        Self {
            process,
            lines,
            stderr: Some(stderr),
        }
    }

    /// The process ID.
    pub fn id(&self) -> u32 {
        self.process.id()
    }

    /// The exit status, if the process has exited.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.process.try_wait()
    }

    /// The next line of standard output, with its line ending, within [`HANG_LIMIT`].
    pub fn line(&mut self) -> String {
        self.line_within(HANG_LIMIT)
    }

    /// The next line of standard output, with its line ending, within `limit`. Kills the process
    /// and panics with its standard error when no line arrives in time or the output ends.
    pub fn line_within(&mut self, limit: Duration) -> String {
        match self.lines.recv_timeout(limit) {
            Ok(line) => line,
            Err(error) => {
                let reason = match error {
                    RecvTimeoutError::Timeout => format!("nothing within {limit:?}"),
                    RecvTimeoutError::Disconnected => "standard output ended".to_owned(),
                };
                let stderr = self.stop();
                panic!("azure-double printed no line ({reason}); standard error: {stderr}");
            }
        }
    }

    /// The JSON object on the next line of standard output, which `--output json` prints when the
    /// process is ready, within [`HANG_LIMIT`].
    pub fn ready(&mut self) -> Value {
        let line = self.line();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
    }

    /// Kills and reaps the process, and returns what it wrote to standard error.
    pub fn stop(&mut self) -> String {
        let _ = self.process.kill();
        let _ = self.process.wait();
        self.stderr()
    }

    /// Waits up to `limit` for the process to exit, and returns its status, the standard output
    /// that no earlier call read, and its standard error. Kills the process and panics if it
    /// doesn't exit in time.
    pub fn exit_within(&mut self, limit: Duration) -> (ExitStatus, String, String) {
        for _ in 0..limit.as_millis() / POLL.as_millis() {
            if let Some(status) = self.try_wait().expect("the exit status is readable") {
                let stdout = self.lines.iter().collect();
                return (status, stdout, self.stderr());
            }
            thread::sleep(POLL);
        }
        let stderr = self.stop();
        panic!("azure-double did not exit within {limit:?}; standard error: {stderr}");
    }

    /// Standard error to its end, which comes once the process has exited. Empty after the first
    /// call.
    fn stderr(&mut self) -> String {
        self.stderr
            .take()
            .map(|reader| reader.join().unwrap_or_default())
            .unwrap_or_default()
    }
}

impl Drop for Child {
    /// Kills and reaps the process. When the test is failing, prints the standard error that no
    /// earlier call returned, so the failure report shows what the server said.
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        if thread::panicking() {
            let stderr = self.stderr();
            if !stderr.is_empty() {
                report(&stderr);
            }
        }
    }
}

#[expect(
    clippy::print_stderr,
    reason = "the test harness shows this with the failure"
)]
fn report(stderr: &str) {
    eprintln!("azure-double standard error:\n{stderr}");
}
