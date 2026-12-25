//! A process a test starts and supervises. It reads the process's standard output line by line and
//! its standard error as it arrives, bounds every wait, and kills and reaps the process when a
//! wait runs out and when it's dropped. A test that fails while it holds the process gets the
//! process's standard error in its failure report. Each test builds its own command line and
//! checks its own results; this module owns only the process. The tests in `main.rs` reach it
//! through `support`. A test target of its own declares it once, at its root, and the support
//! modules that start Azure Double use it from there.
//!
//! A process the child starts can inherit its outputs and hold them open after the child exits,
//! so the helper never waits for the end of an output without a deadline either: reading what's
//! left after an exit counts against the same limit as the exit, and reading standard error after
//! a kill gets a limit of its own.

use std::env;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::mem;
use std::process::{self, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// Bounds every wait, so a hung server fails the test instead of stalling the run.
pub const HANG_LIMIT: Duration = Duration::from_secs(10);
/// How often a wait checks the process and its outputs. Counting checks bounds the wait without
/// reading a clock.
const POLL: Duration = Duration::from_millis(10);
/// Names the file an instrumented process writes its coverage counters to when it exits.
/// `cargo llvm-cov` sets it.
const COUNTERS: &str = "LLVM_PROFILE_FILE";

/// A running process with standard input closed and both outputs read by threads of their own,
/// so a full pipe never blocks it. Dropping it kills and reaps the process. A process that writes
/// coverage counters is asked to stop first, because it writes them only when it exits by itself.
pub struct Child {
    process: process::Child,
    lines: Receiver<Vec<u8>>,
    errors: Receiver<Vec<u8>>,
    /// Standard error read so far.
    stderr: Vec<u8>,
    /// Whether standard error has had its final read, so dropping the helper doesn't wait for it
    /// again.
    stderr_read: bool,
    /// Whether the process has [`COUNTERS`] to write, on a platform with a signal that asks it
    /// to stop.
    measured: bool,
}

impl Child {
    /// Starts `command` with standard input closed and both outputs piped.
    pub fn spawn(command: &mut Command) -> Self {
        let process = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let (line_sender, lines) = mpsc::channel();
        let (error_sender, errors) = mpsc::channel();
        // Owned before the readers start, so a reader that can't start still kills the process.
        let mut child = Self {
            process,
            lines,
            errors,
            stderr: Vec::new(),
            stderr_read: false,
            measured: cfg!(unix) && has_counters(command),
        };
        let stdout = child
            .process
            .stdout
            .take()
            .expect("standard output is piped");
        let mut stderr = child
            .process
            .stderr
            .take()
            .expect("standard error is piped");
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if line_sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        thread::spawn(move || {
            let mut chunk = [0; 4096];
            loop {
                match stderr.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if error_sender.send(chunk[..read].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        child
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
        self.try_line_within(limit)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    /// Like [`Child::line_within`], but returns the failure for callers that can retry.
    pub fn try_line_within(&mut self, limit: Duration) -> Result<String, String> {
        let reason = match self.lines.recv_timeout(limit) {
            Ok(line) => match String::from_utf8(line) {
                Ok(line) => return Ok(line),
                Err(error) => format!("standard output is not UTF-8: {error}"),
            },
            Err(RecvTimeoutError::Timeout) => format!("nothing within {limit:?}"),
            Err(RecvTimeoutError::Disconnected) => "standard output ended".to_owned(),
        };
        self.kill();
        self.read_stderr_within(polls(limit));
        let stderr = self.take_stderr_lossy();
        Err(format!(
            "azure-double printed no line ({reason}); standard error: {stderr}"
        ))
    }

    /// The JSON object on the next line of standard output, which `--output json` prints when the
    /// process is ready, within [`HANG_LIMIT`].
    pub fn ready(&mut self) -> Value {
        let line = self.line();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
    }

    /// Kills and reaps the process, and returns what it wrote to standard error. Panics if
    /// standard error is still open [`HANG_LIMIT`] after the process stopped.
    #[cfg(target_os = "linux")]
    pub fn stop(&mut self) -> String {
        self.kill();
        if !self.read_stderr_within(polls(HANG_LIMIT)) {
            let stderr = self.take_stderr_lossy();
            panic!(
                "standard error stayed open {HANG_LIMIT:?} after azure-double stopped, so a \
                 process it started holds it; standard error so far: {stderr}"
            );
        }
        String::from_utf8(mem::take(&mut self.stderr)).expect("standard error is UTF-8")
    }

    /// Waits up to `limit` for the process to exit and for both of its outputs to end, and returns
    /// its status, the standard output that no earlier call read, and its standard error. Panics
    /// if either doesn't happen in time. When the process doesn't exit, kills and reaps it first,
    /// and reads its standard error for at most `limit` more.
    pub fn exit_within(&mut self, limit: Duration) -> (ExitStatus, String, String) {
        let mut polls = polls(limit);
        let status = loop {
            if let Some(status) = self.try_wait().expect("the exit status is readable") {
                break status;
            }
            if polls == 0 {
                self.kill();
                self.read_stderr_within(self::polls(limit));
                let stderr = self.take_stderr_lossy();
                panic!("azure-double did not exit within {limit:?}; standard error: {stderr}");
            }
            polls -= 1;
            thread::sleep(POLL);
        };
        let mut stdout = Vec::new();
        let ended = loop {
            let stdout_ended = loop {
                match self.lines.try_recv() {
                    Ok(line) => stdout.extend(line),
                    Err(TryRecvError::Empty) => break false,
                    Err(TryRecvError::Disconnected) => break true,
                }
            };
            if self.read_stderr() && stdout_ended {
                break true;
            }
            if polls == 0 {
                break false;
            }
            polls -= 1;
            thread::sleep(POLL);
        };
        self.stderr_read = true;
        if !ended {
            let stderr = self.take_stderr_lossy();
            panic!(
                "azure-double exited ({status}), but its output stayed open past {limit:?}, so a \
                 process it started holds it; standard error so far: {stderr}"
            );
        }
        let stdout = String::from_utf8(stdout).expect("standard output is UTF-8");
        let stderr =
            String::from_utf8(mem::take(&mut self.stderr)).expect("standard error is UTF-8");
        (status, stdout, stderr)
    }

    fn kill(&mut self) {
        // A killed process writes no coverage counters, so a measured one is asked to stop first.
        if self.measured {
            self.terminate();
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }

    /// Asks the process to stop, and waits up to [`HANG_LIMIT`] for it to exit.
    fn terminate(&mut self) {
        if !matches!(self.process.try_wait(), Ok(None)) {
            return;
        }
        // The shell's own `kill`, because the Azure Linux image has no `kill` program.
        let sent = Command::new("sh")
            .args(["-c", "kill -TERM \"$0\""])
            .arg(self.process.id().to_string())
            .status();
        if !sent.is_ok_and(|status| status.success()) {
            return;
        }
        for _ in 0..polls(HANG_LIMIT) {
            if !matches!(self.process.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(POLL);
        }
    }

    /// Reads standard error into [`Child::stderr`] until it ends, checking `polls` more times
    /// after the first, and returns whether it ended. This is the final read either way.
    fn read_stderr_within(&mut self, mut polls: u128) -> bool {
        self.stderr_read = true;
        loop {
            if self.read_stderr() {
                return true;
            }
            if polls == 0 {
                return false;
            }
            polls -= 1;
            thread::sleep(POLL);
        }
    }

    /// Takes the standard error read so far, for a failure message.
    fn take_stderr_lossy(&mut self) -> String {
        String::from_utf8_lossy(&mem::take(&mut self.stderr)).into_owned()
    }

    /// Reads the standard error that has arrived into [`Child::stderr`], and returns whether it
    /// has ended.
    fn read_stderr(&mut self) -> bool {
        loop {
            match self.errors.try_recv() {
                Ok(chunk) => self.stderr.extend(chunk),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => return true,
            }
        }
    }
}

/// Whether `command` starts its process with [`COUNTERS`] set, by the command or by inheritance.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn has_counters(command: &Command) -> bool {
    command
        .get_envs()
        .find(|(name, _)| *name == COUNTERS)
        .map_or_else(
            || env::var_os(COUNTERS).is_some(),
            |(_, value)| value.is_some(),
        )
}

fn polls(limit: Duration) -> u128 {
    limit.as_millis() / POLL.as_millis()
}

impl Drop for Child {
    /// Kills and reaps the process. When the test is failing, prints the standard error that no
    /// earlier call returned, so the failure report shows what the server said.
    fn drop(&mut self) {
        self.kill();
        if thread::panicking() {
            if !self.stderr_read {
                self.read_stderr_within(polls(HANG_LIMIT));
            }
            if !self.stderr.is_empty() {
                report(&String::from_utf8_lossy(&self.stderr));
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
