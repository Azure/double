//! A dispatch program that answers from a script, so tests control every agent result.
//!
//! The script maps each step to a list of answers. The Nth dispatch of a step gets the Nth
//! answer, or the last one. Every dispatch appends its work order to `<script>.log`.
//!
//! Each answer first prints `{"started": true}`, as a dispatch program reports before it starts
//! work that can spend. `"silent": true` leaves that line out, as a program that failed before
//! it started anything, and so does a `say` that reports `started` itself. `"stderr": "..."`
//! writes that text to standard error.
//! - `{"output": "...", "spent": N}` writes the output and reports N spent.
//! - `{"exit": N, "output": "..."}` writes any output, reports nothing, and exits with N.
//! - `"say": {...}` in any answer prints that object as the last line of standard output, as a
//!   dispatch program's report; a hanging answer prints it after the release.
//! - `{"hang": true}` creates `<script>.started`, waits for `<script>.release`, then exits 1
//!   after creating `<script>.done`. It stands for agent work still running when the runner
//!   process is killed. With `spent`, it reports that spending after the release, before
//!   `<script>.done`, as a program that finished reporting after the runner stopped.
//! - `{"spawn": true}` starts a grandchild that appends to `<script>.heartbeat` about ten
//!   times a second until its folder is removed, creates `<script>.started`, then waits about
//!   three minutes and exits 1. It stands for an agent host that starts its own processes and
//!   outlives a time limit.
use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, ExitCode, Stdio},
    thread,
    time::Duration,
};

pub(crate) fn dispatch(script: &str, order: &str) -> ExitCode {
    // Leave the runner's working directory so a test can remove it while this process waits.
    env::set_current_dir(env::temp_dir()).unwrap();
    let order: Value = serde_json::from_slice(&fs::read(order).unwrap()).unwrap();
    let step = order["step"].as_str().unwrap().to_owned();
    let log = format!("{script}.log");
    let earlier = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).unwrap()["step"] == step.as_str())
        .count();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap();
    writeln!(file, "{order}").unwrap();
    drop(file);
    let script: Value = serde_json::from_slice(&fs::read(script).unwrap()).unwrap();
    let answers = script[&step].as_array().unwrap();
    let answer = &answers[earlier.min(answers.len() - 1)];
    if answer["silent"] != true && answer["say"].get("started").is_none() {
        println!("{}", serde_json::json!({ "started": true }));
    }
    if let Some(error) = answer["stderr"].as_str() {
        std::io::stderr()
            .write_all(format!("{error}\n").as_bytes())
            .unwrap();
    }
    if answer["hang"] == true {
        return hang(
            script_path(&log),
            answer["spent"].as_u64(),
            answer.get("say"),
        );
    }
    if answer["spawn"] == true {
        return spawn(script_path(&log));
    }
    if let Some(output) = answer["output"].as_str() {
        fs::write(order["output"].as_str().unwrap(), output).unwrap();
    }
    if let Some(spent) = answer["spent"].as_u64() {
        println!("{}", serde_json::json!({ "spent": spent }));
    }
    if let Some(report) = answer.get("say") {
        println!("{report}");
    }
    let code = answer["exit"].as_u64().unwrap_or(0);
    ExitCode::from(u8::try_from(code).unwrap())
}

fn script_path(log: &str) -> &str {
    log.strip_suffix(".log").unwrap()
}

fn hang(script: &str, spent: Option<u64>, say: Option<&Value>) -> ExitCode {
    fs::write(format!("{script}.started"), "").unwrap();
    let release = format!("{script}.release");
    // About sixty seconds of polls, counted rather than read from a clock.
    for _ in 0..1200 {
        if Path::new(&release).exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if let Some(spent) = spent {
        println!("{}", serde_json::json!({ "spent": spent }));
    }
    if let Some(report) = say {
        println!("{report}");
    }
    let _ = fs::write(format!("{script}.done"), "");
    ExitCode::FAILURE
}

#[expect(
    clippy::zombie_processes,
    reason = "The grandchild must outlive this process; stopping it is the runner's job under test."
)]
fn spawn(script: &str) -> ExitCode {
    Command::new(env::current_exe().unwrap())
        .args(["heartbeat", &format!("{script}.heartbeat")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    fs::write(format!("{script}.started"), "").unwrap();
    // About three minutes, past any one-minute limit, counted rather than read from a clock.
    for _ in 0..1800 {
        thread::sleep(Duration::from_millis(100));
    }
    ExitCode::FAILURE
}

/// A check program, run as `judge judge <expected> <actual>`: exits 0 when the file `expected`,
/// read from the working directory, has the same bytes as `actual`, and 1 otherwise. A file
/// `reject` beside this program that names `expected` makes it exit 1 as well; it stands for a
/// newer check that rejects an output the older one accepted.
pub(crate) fn judge(expected: &str, actual: &str) -> ExitCode {
    let reject = env::current_exe().unwrap().with_file_name("reject");
    if fs::read_to_string(reject).is_ok_and(|named| named.trim() == expected) {
        println!("the newer check rejects `{expected}`");
        return ExitCode::FAILURE;
    }
    if fs::read(expected).unwrap() == fs::read(actual).unwrap() {
        ExitCode::SUCCESS
    } else {
        println!("`{actual}` differs from `{expected}`");
        ExitCode::FAILURE
    }
}

/// The grandchild: appends a byte to `file` about ten times a second for about three minutes.
/// It stops early once the test removed its folder, so a failing test leaves nothing running.
pub(crate) fn heartbeat(file: &str) -> ExitCode {
    env::set_current_dir(env::temp_dir()).unwrap();
    for _ in 0..1800 {
        let Ok(mut beat) = fs::OpenOptions::new().create(true).append(true).open(file) else {
            return ExitCode::SUCCESS;
        };
        let _ = beat.write_all(b".");
        drop(beat);
        thread::sleep(Duration::from_millis(100));
    }
    ExitCode::SUCCESS
}
