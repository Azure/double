//! The programs a run starts itself: command steps, validators, and interruption checks. Each
//! one is bounded by its step's time limit.
use super::{CANNOT_START, Run};
use crate::{
    run::{
        clock,
        quote::{ending, findings},
    },
    schema::workflow::{Step, Workflow, cited_input},
};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

/// How long the runner waits between checks on a program it started.
const POLL: Duration = Duration::from_millis(10);

/// How a program that the runner started ended.
#[derive(Debug)]
pub(super) enum Ended {
    /// It exited with this status, standard output, and standard error.
    Exited(ExitStatus, Vec<u8>, Vec<u8>),
    /// It ran past the step's time limit, and the runner stopped it.
    Stopped,
}

impl Run {
    /// Runs an interruption check. `Some(true)` with its output means the interrupted action
    /// took effect, `Some(false)` that it did not, and `None` that the outcome is unknown.
    pub(super) fn verify(&self, argv: &[String], limit: Duration) -> Option<(bool, Vec<u8>)> {
        let Ok(Ended::Exited(status, stdout, _)) = self.spawn(argv, None, limit) else {
            return None;
        };
        match status.code() {
            Some(0) => Some((true, stdout)),
            Some(1) => Some((false, stdout)),
            _ => None,
        }
    }

    /// Replaces `{output}` and `{input:NAME}` arguments of `step`, a step of `workflow`, with
    /// retained file locations. An `{input:NAME}` that `inputs` lacks and that `step` declares
    /// optional, an optional input whose step hasn't passed, becomes an empty argument, even when
    /// that step takes part in a route back. Any other `{input:STEP}` that names a step of
    /// `workflow` routing back, or a step's own earlier output, with no route back active or no
    /// earlier output, is `none`.
    pub(super) fn expand(
        &self,
        workflow: &Workflow,
        step: &Step,
        argv: &[String],
        inputs: &BTreeMap<String, String>,
        output: Option<&str>,
    ) -> Vec<String> {
        let file = |cited: &str| self.store.path(cited).display().to_string();
        argv.iter()
            .map(|arg| match cited_input(arg) {
                Some(name)
                    if !inputs.contains_key(name)
                        && !step.optional_inputs.iter().any(|optional| optional == name)
                        && (workflow.routes_back(name)
                            || workflow.routed_to(name)
                            || workflow.reads_own_output(name)) =>
                {
                    "none".to_owned()
                }
                Some(name) => inputs
                    .get(name)
                    .map(String::as_str)
                    .map_or_else(String::new, file),
                None if arg == "{output}" => output.map_or_else(|| arg.clone(), file),
                None => arg.clone(),
            })
            .collect()
    }

    /// Runs a program, feeding `stdin` when given, and stops it when it runs past `limit`. On
    /// Unix the program starts a process group, and stopping it stops every process in the group.
    pub(super) fn spawn(
        &self,
        argv: &[String],
        stdin: Option<&[u8]>,
        limit: Duration,
    ) -> Result<Ended, String> {
        let program = argv.first().map_or("", String::as_str);
        let found = locate(program, &self.record.workdir);
        let file = found.as_deref().unwrap_or_else(|| Path::new(program));
        self.spawn_at(file, argv, stdin, limit, None)
    }

    /// Runs `argv` as `spawn` does, starting the file `program` without looking it up again.
    /// `held`, the program's open file, is closed as soon as the program has started.
    pub(super) fn spawn_at(
        &self,
        program: &Path,
        argv: &[String],
        stdin: Option<&[u8]>,
        limit: Duration,
        held: Option<File>,
    ) -> Result<Ended, String> {
        let mut command = Command::new(program);
        crate::isolate::scrub(&mut command)
            .args(argv.iter().skip(1))
            .current_dir(&self.record.workdir);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{CANNOT_START}{}`: {error}", argv.join(" ")))?;
        drop(held);
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let bytes = bytes.to_vec();
            // A validator may exit without reading its input; its exit status still decides.
            thread::spawn(move || pipe.write_all(&bytes));
        }
        let streams = [
            child.stdout.take().map(read_all),
            child.stderr.take().map(read_all),
        ];
        let ended = wait(&mut child, streams.each_ref().map(Option::as_ref), limit);
        if !matches!(ended, Ok(Ended::Exited(..))) {
            stop(&mut child);
        }
        ended
    }
}
/// The step's time limit, which bounds each program the runner starts for the step.
pub(super) fn limit(step: &Step) -> Result<Duration, String> {
    clock::minutes(u64::from(step.limits.minutes.unwrap_or(1)))
}

/// The file the runner starts for `program`, a command's first argument, when it starts the
/// program in `workdir`; `None` when there is no such file. Every program the run starts is
/// found here, so `revalidate` names the same file a step's check would run.
///
/// A program with a directory part is that path, relative to `workdir`. On Windows `.exe` is
/// tried first when the name doesn't end in it. A bare name is searched for as the platform
/// does: on Windows in the runner's own directory, the system directories, and then each `PATH`
/// entry, adding `.exe` when the name has no extension; elsewhere in each `PATH` entry, with
/// an empty or relative entry taken from `workdir`, for an executable file.
pub(super) fn locate(program: &str, workdir: &Path) -> Option<PathBuf> {
    let path = Path::new(program);
    if program.is_empty() {
        return None;
    }
    let found = if path.is_absolute() || path.components().count() > 1 {
        exact(&workdir.join(path))
    } else {
        search(program, workdir)
    }?;
    std::path::absolute(found).ok()
}

#[cfg(windows)]
fn exact(path: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        let mut exe = path.as_os_str().to_owned();
        exe.push(".exe");
        candidates.push(PathBuf::from(exe));
    }
    candidates.push(path.to_owned());
    candidates.into_iter().find(|candidate| runnable(candidate))
}

#[cfg(not(windows))]
fn exact(path: &Path) -> Option<PathBuf> {
    runnable(path).then(|| path.to_owned())
}

#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn search(program: &str, _workdir: &Path) -> Option<PathBuf> {
    let name = if program.contains('.') {
        program.to_owned()
    } else {
        format!("{program}.exe")
    };
    let mut dirs: Vec<PathBuf> = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .into_iter()
        .collect();
    if let Some(root) = env::var_os("SystemRoot").map(PathBuf::from) {
        dirs.push(root.join("System32"));
        dirs.push(root);
    }
    dirs.extend(env::var_os("PATH").iter().flat_map(env::split_paths));
    dirs.into_iter()
        .map(|dir| dir.join(&name))
        .find(|candidate| runnable(candidate))
}

#[cfg(not(windows))]
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn search(program: &str, workdir: &Path) -> Option<PathBuf> {
    env::var_os("PATH")
        .iter()
        .flat_map(env::split_paths)
        .map(|dir| workdir.join(dir).join(program))
        .find(|candidate| runnable(candidate))
}

#[cfg(windows)]
fn runnable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(not(windows))]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Reads a stream to its end on another thread.
fn read_all(mut stream: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stream.read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send(read);
    });
    receiver
}

/// Waits up to `limit` for `child` to exit and for its standard output and error to close.
#[expect(
    clippy::disallowed_methods,
    reason = "A step's time limit bounds a real process, and P7 allows real elapsed time for \
              process timeouts."
)]
fn wait(
    child: &mut Child,
    streams: [Option<&Receiver<io::Result<Vec<u8>>>>; 2],
    limit: Duration,
) -> Result<Ended, String> {
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            return Ok(Ended::Stopped);
        }
        thread::sleep(POLL);
    };
    // A process that the program left running can hold its output open.
    let mut read = [Vec::new(), Vec::new()];
    for (bytes, stream) in read.iter_mut().zip(streams) {
        let Some(stream) = stream else { continue };
        let remaining = deadline.saturating_duration_since(Instant::now());
        match stream.recv_timeout(remaining) {
            Ok(result) => *bytes = result.map_err(|error| error.to_string())?,
            Err(_) => return Ok(Ended::Stopped),
        }
    }
    let [stdout, stderr] = read;
    Ok(Ended::Exited(status, stdout, stderr))
}

/// What a check reports for the pull request: each line of its standard error that starts with
/// `report: `, without those words, whatever status the check exited with.
pub(super) fn reports(ended: &Result<Ended, String>) -> Vec<String> {
    match ended {
        Ok(Ended::Exited(_, _, stderr)) => String::from_utf8_lossy(stderr)
            .lines()
            .filter_map(|line| line.strip_prefix("report: "))
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// A program's standard output and, unless it exited with status 0, a bounded description of
/// how it ended for the repair task, with the `ending` of each output stream.
pub(super) fn outcome(argv: &[String], ended: Result<Ended, String>) -> (Vec<u8>, Option<String>) {
    described(argv, ended, None)
}

/// The `outcome` of a check of step `step`. Its standard error is quoted by its `findings` about
/// the step when it reports any.
pub(super) fn checked(
    step: &str,
    argv: &[String],
    ended: Result<Ended, String>,
) -> (Vec<u8>, Option<String>) {
    described(argv, ended, Some(step))
}

fn described(
    argv: &[String],
    ended: Result<Ended, String>,
    step: Option<&str>,
) -> (Vec<u8>, Option<String>) {
    let (status, stdout, stderr) = match ended {
        Ok(Ended::Exited(status, stdout, stderr)) => (status, stdout, stderr),
        Ok(Ended::Stopped) => {
            let detail = format!(
                "`{}` ran past the step's time limit and was stopped",
                argv.join(" ")
            );
            return (Vec::new(), Some(detail));
        }
        Err(error) => return (Vec::new(), Some(error)),
    };
    if status.success() {
        return (stdout, None);
    }
    let ended = status.code().map_or_else(
        || format!("ended without an exit status ({status})"),
        |code| format!("exited with status {code}"),
    );
    let mut detail = format!("`{}` {ended}", argv.join(" "));
    let (out, err) = (
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr),
    );
    let err = match step {
        Some(step) => findings(step, "standard error", &err),
        None => ending("standard error", &err),
    };
    for quote in [ending("standard output", &out), err].into_iter().flatten() {
        detail = format!("{detail}\n{quote}");
    }
    (stdout, Some(detail))
}

/// Stops a program and reaps it. On Unix this also stops every other process in its group.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    let _ = rustix::process::kill_process_group(
        rustix::process::Pid::from_child(child),
        rustix::process::Signal::KILL,
    );
    let _ = child.kill();
    let _ = child.wait();
}
