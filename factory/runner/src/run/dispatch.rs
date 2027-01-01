//! `runner run`: takes steps until the run completes or is blocked, and hands each piece of
//! agent work to a dispatch program. A call step's workflow runs in the same loop.
//!
//! The dispatch program receives the work order's file as its last argument. Before it starts
//! anything that can spend, it prints `{"started": true}` on a line of standard output. It
//! writes the work's result to the order's `output` file, may print `{"spent": N}` on a line of
//! standard output, of which the runner takes the last that holds `spent`, and exits with
//! status 0 when the work finished. The runner then checks the
//! output itself; the program's own report of success changes nothing. A program that could
//! not start the work at all, such as when the agent host is missing, prints
//! `{"started": false, "reason": "..."}` instead and spends nothing; the runner releases the
//! reservation, counts no attempt, and stops with the reason so the operator can fix it. A
//! program that exits without reporting a start or spending, and without output, ends the same
//! way, with its error output as the reason, as when a wrapper script can't find the program it
//! calls. Work stopped at its time limit, or left pending by a runner that stopped, is charged
//! its reservation when it reported nothing, because it may still have spent. While it works,
//! a program may print `{"spending": N}`, the spending so far; work stopped at its time limit
//! together with every process it started, without a `spent` line, is charged the last such
//! amount, since nothing it started can spend any more. A
//! program that gave the agent its prompt in a file, because it was too long for a command
//! line, may report `{"prompt": FILE}`; the attempt's result names that file as `prompt_file`.
//! The time limit leaves out the waits for shared resources that the program and the processes
//! it starts report in the file `FACTORY_RUNNER_WAITS` names, up to the limit again.
//! A program whose agent said it is blocked may report `{"blocked": REASON}`; when the check
//! fails and the reason names a run input the step reads, the run blocks on that input.
mod tree;

use super::{
    clock,
    machine::{Recovered, Run, Stop},
    quote,
    record::Block,
    report::{Report, reported},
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

/// How often the runner checks whether the dispatch program has finished.
const POLL: Duration = Duration::from_millis(200);

/// The environment variable that names the file in which the dispatch program, and every
/// process it starts, reports each finished wait for a shared resource, such as a slot on a
/// container engine that several runs take turns on.
const WAITS: &str = "FACTORY_RUNNER_WAITS";

/// Where `drive` stopped.
#[derive(Debug)]
pub(crate) enum Outcome {
    Complete,
    Blocked(Block),
    /// Stopped where the named step would begin a new attempt, as `--stop-before` asked.
    Paused(String),
}

/// Runs `run` to completion or a block. Work left pending by a runner process that stopped
/// first counts as interrupted: it is charged as `recovered` says, and the step's interruption
/// rule decides what happens next.
pub(crate) fn drive(
    run: &mut Run,
    program: &[String],
    log: &mut impl Write,
) -> Result<Outcome, String> {
    if let Some(pending) = &run.record.pending
        && pending.checking.is_none()
    {
        let step = pending.step.clone();
        say(log, &format!("step `{step}` was interrupted"));
    }
    run.recover(recovered(run))?;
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
        waits: dir.join("waits.log"),
    };
    let absent = |path: &Path| match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    let prepared = fs::create_dir_all(dir)
        .and_then(|()| fs::write(&files.order, format!("{order:#}\n")))
        .and_then(|()| absent(&output))
        .and_then(|()| absent(&files.waits));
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
            let hint = lookup_hint(program, &error);
            return Err(format!("cannot start `{shown}`: {error}{hint}"));
        }
    };
    let limit = order["minutes"].as_u64().map(clock::minutes).transpose()?;
    let status = wait(&mut child, limit, &files.waits).map_err(|error| error.to_string())?;
    let report = reported(&files.stdout);
    if matches!(status, Ended::Exited(_)) && report.unstarted() {
        run.release(&step)?;
        let stderr = tail(&files.stderr);
        let reason = report
            .reason
            .or_else(|| Some(stderr.trim().to_owned()).filter(|text| !text.is_empty()))
            .unwrap_or_else(|| "it gave no reason".to_owned());
        return Err(format!("`{shown}` didn't start the work: {reason}"));
    }
    // A program that ends without saying it started, without spending, and without output
    // failed before it started anything that can spend, such as a wrapper script whose own
    // program is missing.
    if let Ended::Exited(exit) = &status
        && !report.began()
        && !output.is_file()
    {
        run.release(&step)?;
        return Err(format!(
            "`{shown}` exited with {exit} before it reported starting the work, so it uses no \
             attempt and spends nothing{}",
            tail(&files.stderr)
        ));
    }
    // Once the program and every process it started were stopped at the limit, nothing more
    // can spend, so the spending it last reported while it worked is what the work spent.
    let spent = charged(&status, &report);
    let at_limit = matches!(status, Ended::Stopped { .. });
    let failure = match status {
        Ended::Stopped { tree, waits } => Some(stopped(&shown, &order["minutes"], tree, waits)),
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
    let failure = failure.map(|detail| (program.to_vec(), detail));
    let passed = run.complete(&step, bytes.as_deref(), spent, failure, at_limit)?;
    let verdict = if run.record.pending.is_some() && run.environment_blocked() {
        "finished, and its check couldn't provision its environment"
    } else if run.record.pending.is_some() {
        "finished, and its check waits for `runner pin`"
    } else if passed {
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
    /// The file `FACTORY_RUNNER_WAITS` names.
    waits: PathBuf,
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
    crate::isolate::scrub(&mut command)
        .args(args)
        .arg(&files.order)
        .current_dir(workdir)
        .env(WAITS, &files.waits)
        .stdin(Stdio::null())
        .stdout(File::create(&files.stdout)?)
        .stderr(File::create(&files.stderr)?);
    tree::contain(&mut command);
    command.spawn()
}

/// How a dispatch program ended.
enum Ended {
    Exited(ExitStatus),
    /// Stopped at the time limit. `tree`'s `Err` says why the processes it started may still
    /// run. `waits` is the waiting it reported for shared resources.
    Stopped {
        tree: Result<tree::Stopped, String>,
        waits: Waits,
    },
}

/// What the work spent, when the program reported it. Once the stop reached every process,
/// including when some had already exited, nothing more can spend, so the spending last
/// reported while it worked counts.
fn charged(status: &Ended, report: &Report) -> Option<u64> {
    match status {
        Ended::Stopped { tree: Ok(_), .. } => report.spent.or(report.spending),
        _ => report.spent,
    }
}

/// The waiting a dispatch program reported for shared resources, and how much of it the
/// time limit left out.
#[derive(Clone, Copy, Default)]
struct Waits {
    /// The total of the reported waits.
    reported: Duration,
    /// The part the limit left out. Each report counts only up to the time the program had
    /// run when the runner read it, so waits that overlap, or a report of more waiting than
    /// there was time for, can't count in full. The total counts at most the limit itself, so
    /// a step never runs past twice its limit.
    counted: Duration,
}

impl Waits {
    /// Takes in the total that `file` reports after the program ran for `ran`, with the
    /// time limit `limit`.
    fn read(&mut self, file: &Path, ran: Duration, limit: Duration) {
        let reported = reported_waits(file);
        if reported > self.reported {
            self.counted = self
                .counted
                .saturating_add(reported.saturating_sub(self.reported))
                .min(ran)
                .min(limit);
            self.reported = reported;
        }
    }
}

/// Waits for the child to exit. Past `limit`, stops it with the processes it started. The
/// time is counted in polls, which keeps the clock out of the runner and makes the limit a
/// lower bound. The waits for shared resources that `waits` reports don't count: at each
/// poll the runner reads the file and moves the limit on by the waits it counts, as `Waits`
/// describes, so a step queued behind other runs gets its limit for its own work. A wait
/// counts once it ends and is reported.
fn wait(
    child: &mut std::process::Child,
    limit: Option<Duration>,
    waits: &Path,
) -> std::io::Result<Ended> {
    let mut ran = Duration::ZERO;
    let mut reported = Waits::default();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Ended::Exited(status));
        }
        if let Some(limit) = limit {
            reported.read(waits, ran, limit);
            if ran >= limit.saturating_add(reported.counted) {
                let tree = tree::stop(child)?;
                return Ok(Ended::Stopped {
                    tree,
                    waits: reported,
                });
            }
        }
        thread::sleep(POLL);
        ran += POLL;
    }
}

/// The total of the waits reported in `file`, one a line, each a number of seconds. A line
/// still being written, without its line break, a line that isn't valid UTF-8, and a line that
/// isn't a number of seconds count nothing, and don't hide the other lines.
fn reported_waits(file: &Path) -> Duration {
    let bytes = fs::read(file).unwrap_or_default();
    let complete = bytes
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(&[][..], |end| &bytes[..end]);
    complete
        .split(|&byte| byte == b'\n')
        .filter_map(|line| {
            let seconds = std::str::from_utf8(line).ok()?.trim().parse().ok()?;
            Duration::try_from_secs_f64(seconds).ok()
        })
        .fold(Duration::ZERO, Duration::saturating_add)
}

/// The repair task's account of a program stopped at the step's time limit of `minutes`.
fn stopped(
    shown: &str,
    minutes: &Value,
    tree: Result<tree::Stopped, String>,
    waits: Waits,
) -> String {
    let seconds = |time: Duration| match time.as_secs() {
        1 => "1 second".to_owned(),
        seconds => format!("{seconds} seconds"),
    };
    let (waited, capped) = if waits.reported.is_zero() {
        (String::new(), "")
    } else if waits.counted == waits.reported {
        (
            format!(
                ", not counting {} it reported waiting for shared resources,",
                seconds(waits.counted)
            ),
            "",
        )
    } else {
        (
            format!(
                ", not counting {} of the {} it reported waiting for shared resources,",
                waits.counted.as_secs(),
                seconds(waits.reported)
            ),
            ". A limit leaves out no more waiting than the program has run, and at most the \
             limit again",
        )
    };
    let rest = match tree {
        Ok(tree::Stopped::All) => String::new(),
        Ok(tree::Stopped::Exited) => ", together with the processes it started that still \
                                      ran; the others had already exited"
            .to_owned(),
        Err(reason) => format!(", but the processes it started may still run: {reason}"),
    };
    format!(
        "`{shown}` ran past the step's {minutes} minute limit{waited} and was stopped{rest}{capped}"
    )
}
/// What the dispatch program of the pending attempt reported before the runner process that
/// started it stopped, read from the standard output it saved beside the work order. With no
/// saved report, such as when it is still running or was stopped first, the attempt is charged
/// its whole reservation.
pub(crate) fn recovered(run: &Run) -> Recovered {
    let Some(folder) = run.pending_dispatch() else {
        return Recovered::Unknown;
    };
    let report = reported(&folder.join("stdout.log"));
    if report.unstarted() {
        return Recovered::Unstarted;
    }
    report.spent.map_or(Recovered::Unknown, Recovered::Spent)
}

/// What to check when the dispatch program can't be found by its name alone: the system looks
/// for such a name on PATH.
fn lookup_hint(program: &[String], error: &std::io::Error) -> String {
    let name = program.first().map_or("", String::as_str);
    if error.kind() != std::io::ErrorKind::NotFound || name.contains(['/', '\\']) {
        return String::new();
    }
    format!(
        ". A program named without a folder is looked up on PATH, so put the folder of \
         `{name}` on PATH or name the program by its path"
    )
}

/// The end of the program's error output, bounded for a repair task, on its own lines.
fn tail(stderr: &Path) -> String {
    let text = fs::read(stderr).unwrap_or_default();
    quote::ending("standard error", &String::from_utf8_lossy(&text))
        .map_or_else(String::new, |quote| format!("\n{quote}"))
}

fn say(log: &mut impl Write, line: &str) {
    // Progress is advisory; the run record is the evidence.
    let _ = writeln!(log, "{line}");
}

#[cfg(test)]
mod tests {
    use super::{Ended, Report, Waits, charged, stopped, tree};
    use serde_json::json;
    use std::time::Duration;

    fn stopped_with(tree: Result<tree::Stopped, String>) -> Ended {
        Ended::Stopped {
            tree,
            waits: Waits::default(),
        }
    }

    #[test]
    fn a_stop_that_reached_every_process_is_charged_the_spending_reported() {
        let report = Report {
            spending: Some(3),
            ..Report::default()
        };
        for tree in [tree::Stopped::All, tree::Stopped::Exited] {
            assert_eq!(charged(&stopped_with(Ok(tree)), &report), Some(3));
        }
        let still_running = stopped_with(Err("`taskkill` exited with 1".into()));
        assert_eq!(charged(&still_running, &report), None);
    }

    #[test]
    fn a_stop_that_found_exited_processes_says_so_with_the_waits_it_left_out() {
        let waits = Waits {
            reported: Duration::from_secs(90),
            counted: Duration::from_secs(90),
        };
        assert_eq!(
            stopped("agent", &json!(5), Ok(tree::Stopped::Exited), waits),
            "`agent` ran past the step's 5 minute limit, not counting 90 seconds it reported \
             waiting for shared resources, and was stopped, together with the processes it \
             started that still ran; the others had already exited"
        );
    }

    #[test]
    fn a_stop_says_how_much_of_the_reported_waiting_the_limit_left_out() {
        let waits = Waits {
            reported: Duration::from_secs(1000),
            counted: Duration::from_secs(300),
        };
        assert_eq!(
            stopped("agent", &json!(5), Ok(tree::Stopped::All), waits),
            "`agent` ran past the step's 5 minute limit, not counting 300 of the 1000 seconds \
             it reported waiting for shared resources, and was stopped. A limit leaves out no \
             more waiting than the program has run, and at most the limit again"
        );
    }
}
