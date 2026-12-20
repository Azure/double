//! A child process that a test starts: it spawns the process, reads its standard output and
//! standard error on threads of their own, bounds every wait by a deadline, and kills and reaps the
//! process when it's dropped, so a test that fails, times out or panics leaves no process running.
//! A test keeps its own command line and reads what it needs from the lines the process prints:
//! the first line, such as a readiness report, or every line after it.

use std::fmt;
use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// Bounds every wait, so a hung process fails the test instead of stalling the run.
pub const HANG_LIMIT: Duration = Duration::from_secs(10);
/// How often a wait for the process to exit checks it.
const POLL: Duration = Duration::from_millis(10);

/// A running child process, killed and reaped when dropped.
pub struct ChildProcess {
    child: Child,
    lines: Receiver<String>,
    stderr: Receiver<String>,
}

/// Why a child process printed no line: it kept running past the deadline, or it closed its
/// standard output, usually by exiting. Either way the process is killed and reaped.
#[derive(Debug)]
pub enum Silence {
    TimedOut {
        id: u32,
        limit: Duration,
        stderr: String,
    },
    Ended {
        id: u32,
        status: Option<ExitStatus>,
        stderr: String,
    },
}

impl fmt::Display for Silence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut { id, limit, stderr } => write!(
                f,
                "process {id} printed no line within {limit:?}, so it was stopped; standard \
                 error: {stderr}"
            ),
            Self::Ended { id, status, stderr } => {
                let status = status.map_or_else(|| "unknown".to_owned(), |code| code.to_string());
                write!(
                    f,
                    "process {id} ended its standard output before the next line (status \
                     {status}); standard error: {stderr}"
                )
            }
        }
    }
}

impl ChildProcess {
    /// Spawns `command` with standard input closed and standard output and standard error read by
    /// this process.
    pub fn spawn(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("{command:?} starts: {error}"));
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut pipe = child.stderr.take().expect("standard error is piped");
        let (sender, stderr) = mpsc::channel();
        thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.read_to_end(&mut text);
            let _ = sender.send(String::from_utf8_lossy(&text).into_owned());
        });
        Self {
            child,
            lines,
            stderr,
        }
    }

    /// The operating system's identifier for the process.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The process itself, for a test that checks or signals it.
    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// The next line of standard output, with its line ending. Panics, after stopping the process,
    /// if none arrives within [`HANG_LIMIT`].
    pub fn line(&mut self) -> String {
        self.line_within(HANG_LIMIT)
            .unwrap_or_else(|silence| panic!("{silence}"))
    }

    /// The next line of standard output, with its line ending, if it arrives within `limit`.
    /// Otherwise stops the process and returns why no line came.
    pub fn line_within(&mut self, limit: Duration) -> Result<String, Silence> {
        match self.lines.recv_timeout(limit) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => {
                let id = self.id();
                let stderr = self.stop();
                Err(Silence::TimedOut { id, limit, stderr })
            }
            Err(RecvTimeoutError::Disconnected) => {
                let id = self.id();
                let status = self.exit_within(HANG_LIMIT);
                let stderr = self.stop();
                Err(Silence::Ended { id, status, stderr })
            }
        }
    }

    /// Kills and reaps the process and returns what it wrote to standard error.
    pub fn stop(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stderr.recv_timeout(HANG_LIMIT).unwrap_or_default()
    }

    /// Waits up to [`HANG_LIMIT`] for the process to exit, as [`ChildProcess::finish_within`]
    /// does.
    pub fn finish(self) -> (ExitStatus, String, String) {
        self.finish_within(HANG_LIMIT)
    }

    /// Waits up to `limit` for the process to exit and returns its status, the standard output it
    /// printed after the lines already read, and its standard error. Kills it and panics if it
    /// doesn't exit in time.
    pub fn finish_within(mut self, limit: Duration) -> (ExitStatus, String, String) {
        let id = self.id();
        let Some(status) = self.exit_within(limit) else {
            let stderr = self.stop();
            panic!(
                "process {id} did not exit within {limit:?}, so it was stopped; standard error: \
                 {stderr}"
            );
        };
        let mut stdout = String::new();
        loop {
            match self.lines.recv_timeout(HANG_LIMIT) {
                Ok(line) => stdout.push_str(&line),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    panic!("process {id} exited, but its standard output stayed open")
                }
            }
        }
        let stderr = self
            .stderr
            .recv_timeout(HANG_LIMIT)
            .unwrap_or_else(|_| panic!("process {id} exited, but its standard error stayed open"));
        (status, stdout, stderr)
    }

    /// The process's exit status, if it exits within `limit`.
    fn exit_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        for _ in 0..=limit.as_millis() / POLL.as_millis() {
            if let Some(status) = self.child.try_wait().expect("the exit status is readable") {
                return Some(status);
            }
            thread::sleep(POLL);
        }
        None
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
