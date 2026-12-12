//! `runner run`: takes steps until the run completes or is blocked, and hands each piece of
//! agent or child-workflow work to a dispatch program.
//!
//! The dispatch program receives the work order's file as its last argument. It writes the
//! work's result to the order's `output` file, may print `{"spent": N}` as its last line of
//! standard output, and exits with status 0 when the work finished. The runner then checks the
//! output itself; the program's own report of success changes nothing.
mod tree;

use super::{
    machine::{Run, Stop},
    record::Block,
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    thread,
    time::Duration,
};

/// The longest part of a dispatch program's error output kept in a repair task, in bytes.
const DETAIL: usize = 4096;

/// How often the runner checks whether the dispatch program has finished.
const POLL: Duration = Duration::from_millis(200);

/// Where `drive` stopped.
#[derive(Debug)]
pub(crate) enum Outcome {
    Complete,
    Blocked(Block),
    /// Stopped where the named step would begin a new attempt, as `--stop-before` asked.
    Paused(String),
}

/// Runs `run` to completion or a block. Work left pending by a runner process that stopped
/// first counts as interrupted: its reservation is spent and the step's interruption rule
/// decides what happens next.
pub(crate) fn drive(
    run: &mut Run,
    program: &[String],
    log: &mut impl Write,
) -> Result<Outcome, String> {
    if let Some(pending) = &run.record.pending {
        let step = pending.step.clone();
        say(log, &format!("step `{step}` was interrupted"));
    }
    run.recover()?;
    loop {
        match run.next()? {
            Stop::Complete => return Ok(Outcome::Complete),
            Stop::Blocked(block) => return Ok(Outcome::Blocked(block)),
            Stop::Paused(step) => return Ok(Outcome::Paused(step)),
            Stop::Dispatch(order) => dispatch(run, program, &order, log)?,
        }
    }
}

/// Starts the dispatch program on one work order, waits for it within the step's time limit,
/// and records how it ended.
fn dispatch(
    run: &mut Run,
    program: &[String],
    order: &Value,
    log: &mut impl Write,
) -> Result<(), String> {
    let field = |name: &str| {
        order[name]
            .as_str()
            .ok_or_else(|| format!("the work order has no `{name}`"))
    };
    let step = field("step")?.to_owned();
    let output = PathBuf::from(field("output")?);
    let dir = output
        .parent()
        .ok_or("the work order's output has no directory")?;
    let files = Files {
        order: dir.join("order.json"),
        stdout: dir.join("stdout.log"),
        stderr: dir.join("stderr.log"),
    };
    let prepared = fs::create_dir_all(dir)
        .and_then(|()| fs::write(&files.order, format!("{order:#}\n")))
        .and_then(|()| match fs::remove_file(&output) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        });
    if let Err(error) = prepared {
        run.release(&step)?;
        return Err(format!("cannot prepare the work order: {error}"));
    }
    let attempt = &order["attempt"];
    say(
        log,
        &format!("dispatching step `{step}`, attempt {attempt}"),
    );
    let shown = program.join(" ");
    let mut child = match start(program, &files, &run.record.workdir) {
        Ok(child) => child,
        Err(error) => {
            run.release(&step)?;
            return Err(format!("cannot start `{shown}`: {error}"));
        }
    };
    let limit = order["minutes"]
        .as_u64()
        .map(|minutes| Duration::from_secs(minutes * 60));
    let status = wait(&mut child, limit).map_err(|error| error.to_string())?;
    let failure = match status {
        Ended::Stopped(tree) => Some(format!(
            "`{shown}` ran past the step's {} minute limit and was stopped{}",
            order["minutes"],
            tree.err().map_or_else(String::new, |reason| format!(
                ", but the processes it started may still run: {reason}"
            ))
        )),
        Ended::Exited(status) if !status.success() => Some(format!(
            "`{shown}` exited with {status}{}",
            tail(&files.stderr)
        )),
        Ended::Exited(_) if !output.is_file() => Some(format!(
            "`{shown}` exited with status 0 but wrote no output to `{}`",
            output.display()
        )),
        Ended::Exited(_) => None,
    };
    let bytes = fs::read(&output).ok();
    let spent = reported(&files.stdout);
    let failure = failure.map(|detail| (program.to_vec(), detail));
    let passed = run.complete(&step, bytes.as_deref(), spent, failure)?;
    let verdict = if passed {
        "passed its check"
    } else {
        "failed its check"
    };
    say(log, &format!("step `{step}` {verdict}"));
    Ok(())
}

/// The files one dispatch keeps beside its output.
struct Files {
    order: PathBuf,
    stdout: PathBuf,
    stderr: PathBuf,
}

/// Starts the program with the order file as its last argument. Its output streams go to
/// files, so a talkative program can't block on a full pipe. The program and the processes it
/// starts can be stopped together.
fn start(
    program: &[String],
    files: &Files,
    workdir: &Path,
) -> std::io::Result<std::process::Child> {
    let (name, args) = program
        .split_first()
        .ok_or_else(|| std::io::Error::other("no dispatch program"))?;
    let mut command = Command::new(name);
    command
        .args(args)
        .arg(&files.order)
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(File::create(&files.stdout)?)
        .stderr(File::create(&files.stderr)?);
    tree::contain(&mut command);
    command.spawn()
}

/// How a dispatch program ended.
enum Ended {
    Exited(ExitStatus),
    /// Stopped at the time limit. `Err` says why the processes it started may still run.
    Stopped(Result<(), String>),
}

/// Waits for the child to exit. Past `limit`, stops it with the processes it started. The
/// wait is counted in polls, which keeps the clock out of the runner and makes the limit a
/// lower bound.
fn wait(child: &mut std::process::Child, limit: Option<Duration>) -> std::io::Result<Ended> {
    let mut waited = Duration::ZERO;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Ended::Exited(status));
        }
        if limit.is_some_and(|limit| waited >= limit) {
            return Ok(Ended::Stopped(tree::stop(child)?));
        }
        thread::sleep(POLL);
        waited += POLL;
    }
}

/// The spending the program reported: the last standard output line that is a JSON object
/// with a whole-number `spent`. `None` when it reported none.
fn reported(stdout: &Path) -> Option<u64> {
    let text = fs::read_to_string(stdout).ok()?;
    text.lines().rev().find_map(|line| {
        serde_json::from_str::<Value>(line.trim())
            .ok()?
            .get("spent")?
            .as_u64()
    })
}

/// The end of the program's error output, bounded for a repair task.
fn tail(stderr: &Path) -> String {
    let text = fs::read_to_string(stderr).unwrap_or_default();
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let start = (text.len().saturating_sub(DETAIL)..=text.len())
        .find(|&start| text.is_char_boundary(start))
        .unwrap_or(text.len());
    format!("\n{}", &text[start..])
}

fn say(log: &mut impl Write, line: &str) {
    // Progress is advisory; the run record is the evidence.
    let _ = writeln!(log, "{line}");
}
