//! A dispatch program that answers from a script, so tests control every agent result.
//!
//! The script maps each step to a list of answers. The Nth dispatch of a step gets the Nth
//! answer, or the last one. Every dispatch appends its work order to `<script>.log`.
//! `<script>.<PID>.running` exists from the stand-in's first step until it returns, so a test can
//! wait for a stand-in that has created no other marker. A stand-in that is killed leaves the file.
//! While `<script>.late` exists, a stand-in creates `<script>.spawned` and waits up to about a
//! minute for a test to remove `<script>.late` before it creates that file, as a program that is
//! slow to start.
//!
//! Each answer first prints `{"started": true}`, as a dispatch program reports before it starts
//! work that can spend. `"silent": true` leaves that line out, as a program that failed before
//! it started anything, and so does a `say` that reports `started` itself. `"stderr": "..."`
//! writes that text to standard error.
//! - `{"output": "...", "spent": N}` writes the output and reports N spent.
//! - `"commit": DIR` in any answer that isn't hanging changes a file in the Git working tree
//!   `DIR`, or each file `"paths"` lists, and commits it, as an agent that commits its work,
//!   before it writes the output. `{head}` in the output becomes the commit `HEAD` names in that
//!   tree, or in the tree `"at": DIR` names when the answer commits nothing.
//! - `"check": {...}` in an answer runs the check command the prompt shows on a draft, as `run_check`
//!   describes, before the answer's output is written.
//! - `{"exit": N, "output": "..."}` writes any output, reports nothing, and exits with N.
//! - `"say": {...}` in any answer prints that object as the last line of standard output, as a
//!   dispatch program's report; a hanging answer prints it after the release.
//! - `{"hang": true}` creates `<script>.started`, waits for `<script>.release`, then exits 1
//!   after creating `<script>.done`. It stands for agent work still running when the runner
//!   process is killed. With `spent`, it reports that spending after the release, before
//!   `<script>.done`, as a program that finished reporting after the runner stopped. With
//!   `output`, it writes that output after the release and exits 0, as work that finished
//!   while the test changed something around it.
//!   `"pause": MS` waits that many milliseconds before it creates `<script>.started`, as a
//!   program that is slow to report.
//! - `{"spawn": true}` starts a grandchild that appends to `<script>.heartbeat` about ten
//!   times a second until its folder is removed, creates `<script>.started`, then waits about
//!   three minutes and exits 1. It stands for an agent host that starts its own processes and
//!   outlives a time limit.
//! - `"slot": [MS, ...]` waits that many milliseconds for each entry, as work queued for a
//!   shared slot, and after each wait appends its length in seconds as a line to the file
//!   `FACTORY_RUNNER_WAITS` names, as the slot's queue reports a wait. `"work": MS` then works
//!   that many milliseconds before the answer goes on. `"claim": [SECONDS, ...]` first appends
//!   those lines at once, as a program that reports waiting it never did. `"garbage": true`
//!   appends a line that isn't valid UTF-8 to that file before the waits.
use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, ExitCode, Stdio},
    thread,
    time::Duration,
};

/// The file that exists while this stand-in runs.
struct Running(String);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Running {
    /// Creates the file, after the wait that `<script>.late` asks for.
    fn start(script: &str) -> Self {
        let late = format!("{script}.late");
        if Path::new(&late).exists() {
            fs::write(format!("{script}.spawned"), "").unwrap();
            // About sixty seconds of polls, counted rather than read from a clock.
            for _ in 0..1200 {
                if !Path::new(&late).exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        let running = Self(format!("{script}.{}.running", std::process::id()));
        fs::write(&running.0, "").unwrap();
        running
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn dispatch(script: &str, order: &str) -> ExitCode {
    let _running = Running::start(script);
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
        return hang(script_path(&log), answer, &order);
    }
    if answer["spawn"] == true {
        return spawn(script_path(&log));
    }
    let report = |seconds: f64| {
        if let Some(waits) = env::var_os("FACTORY_RUNNER_WAITS") {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(waits)
                .unwrap();
            writeln!(file, "{seconds}").unwrap();
        }
    };
    for claim in answer["claim"].as_array().into_iter().flatten() {
        report(claim.as_f64().unwrap());
    }
    if answer["garbage"] == true {
        let waits = env::var_os("FACTORY_RUNNER_WAITS").unwrap();
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(waits)
            .unwrap();
        file.write_all(b"\xff\xfe not UTF-8\n").unwrap();
    }
    for wait in answer["slot"].as_array().into_iter().flatten() {
        let wait = Duration::from_millis(wait.as_u64().unwrap());
        thread::sleep(wait);
        report(wait.as_secs_f64());
    }
    if let Some(work) = answer["work"].as_u64() {
        thread::sleep(Duration::from_millis(work));
    }
    if let Some(dir) = answer["commit"].as_str() {
        let dir = Path::new(dir);
        let changed = format!("{step} {earlier}\n");
        match answer["paths"].as_array() {
            Some(paths) => {
                for path in paths {
                    let file = dir.join(path.as_str().unwrap());
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(file, &changed).unwrap();
                }
            }
            None => fs::write(dir.join("work.txt"), &changed).unwrap(),
        }
        crate::support::commit_all(dir, "Work");
    }
    if let Some(check) = answer.get("check") {
        run_check(script_path(&log), &order, check);
    }
    if let Some(output) = answer["output"].as_str() {
        let output = match answer["commit"].as_str().or(answer["at"].as_str()) {
            Some(dir) => output.replace("{head}", &crate::support::head(Path::new(dir))),
            None => output.to_owned(),
        };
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

/// `"check": {"first": "...", "fixed": "...", "dir": DIR}` makes the answer work as an agent
/// that follows its prompt's check section: it writes `first` as its draft, runs the command the
/// prompt shows on the line that holds `--output`, in `DIR`, and expects it to fail, keeping
/// that report in `<script>.first`. It then writes `fixed`, expects the command to pass, and
/// replies with `fixed`.
fn run_check(script: &str, order: &Value, check: &Value) {
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|line| line.contains(" --output "))
        .unwrap();
    let words: Vec<&str> = line.split_whitespace().collect();
    let at = words.iter().position(|word| *word == "--output").unwrap();
    let draft = Path::new(words[at + 1]);
    fs::create_dir_all(draft.parent().unwrap()).unwrap();
    let run = || {
        Command::new(words[0])
            .args(&words[1..])
            .current_dir(check["dir"].as_str().unwrap())
            .output()
            .unwrap()
    };
    fs::write(draft, check["first"].as_str().unwrap()).unwrap();
    let first = run();
    assert!(!first.status.success());
    fs::write(format!("{script}.first"), &first.stderr).unwrap();
    fs::write(draft, check["fixed"].as_str().unwrap()).unwrap();
    let second = run();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    fs::write(
        order["output"].as_str().unwrap(),
        check["fixed"].as_str().unwrap(),
    )
    .unwrap();
}

fn hang(script: &str, answer: &Value, order: &Value) -> ExitCode {
    if let Some(pause) = answer["pause"].as_u64() {
        thread::sleep(Duration::from_millis(pause));
    }
    fs::write(format!("{script}.started"), "").unwrap();
    let release = format!("{script}.release");
    // About sixty seconds of polls, counted rather than read from a clock.
    for _ in 0..1200 {
        if Path::new(&release).exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let output = answer["output"].as_str();
    if let Some(output) = output {
        fs::write(order["output"].as_str().unwrap(), output).unwrap();
    }
    if let Some(spent) = answer["spent"].as_u64() {
        println!("{}", serde_json::json!({ "spent": spent }));
    }
    if let Some(report) = answer.get("say") {
        println!("{report}");
    }
    let _ = fs::write(format!("{script}.done"), "");
    if output.is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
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
///
/// Two more files change a later check while the runner is between checks:
/// - When `judged.log` exists in the folder above this program's, the judge first appends its
///   own SHA-256 to it, so a test learns which file each check ran.
/// - A file `swap` beside this program names two files, one per line. The judge copies the
///   first over the second once, moving a file already there aside, and removes `swap`.
///
/// When `reject` has a second line `own`, the judge exits 4 instead, as a check that finds only
/// defects in the step's own output.
pub(crate) fn judge(expected: &str, actual: &str) -> ExitCode {
    let this = env::current_exe().unwrap();
    let log = this.parent().unwrap().parent().unwrap().join("judged.log");
    if log.exists() {
        let digest = crate::revalidate::sha256(&this);
        let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(file, "{digest}").unwrap();
    }
    let swap = this.with_file_name("swap");
    if let Ok(named) = fs::read_to_string(&swap) {
        fs::remove_file(&swap).unwrap();
        let (from, to) = named.trim().split_once('\n').unwrap();
        if Path::new(to).exists() {
            fs::rename(to, format!("{to}.replaced")).unwrap();
        }
        fs::copy(from, to).unwrap();
    }
    let reject = fs::read_to_string(this.with_file_name("reject")).unwrap_or_default();
    let mut lines = reject.lines().map(str::trim);
    if lines.next() == Some(expected) {
        println!("the newer check rejects `{expected}`");
        return if lines.next() == Some("own") {
            ExitCode::from(4)
        } else {
            ExitCode::FAILURE
        };
    }
    let own = this.with_file_name("own-output");
    if fs::read_to_string(own).is_ok_and(|named| named.trim() == expected) {
        println!("the newer check finds only the output itself wrong in `{expected}`");
        return ExitCode::from(4);
    }
    if fs::read(expected).unwrap() == fs::read(actual).unwrap() {
        ExitCode::SUCCESS
    } else {
        println!("`{actual}` differs from `{expected}`");
        ExitCode::FAILURE
    }
}

/// A check program, run as `graded graded <expected> <actual>`: reads the `verdict` of the JSON file
/// `actual`. `ok` exits 0, `own` exits 4 as a check that finds only the output itself wrong, and
/// anything else prints `defect` and the file's `note` and exits 1.
pub(crate) fn graded(_expected: &str, actual: &str) -> ExitCode {
    let value: Value = serde_json::from_slice(&fs::read(actual).unwrap()).unwrap_or_default();
    match value["verdict"].as_str() {
        Some("ok") => ExitCode::SUCCESS,
        Some("own") => {
            println!("the output itself is wrong");
            ExitCode::from(4)
        }
        _ => {
            println!("defect {}", value["note"].as_str().unwrap_or_default());
            ExitCode::FAILURE
        }
    }
}

/// A check program, run as `listed listed <expected> <actual>`: exits 0 when the file `expected`,
/// read from the working directory, has the same bytes as `actual`, 3 when `actual` holds an
/// empty `items` list, as a check that finds only a list missing, 4 when `actual` sets `own`, as
/// a check that finds only defects in the step's own output, and 1 otherwise.
pub(crate) fn listed(expected: &str, actual: &str) -> ExitCode {
    let output = fs::read(actual).unwrap();
    if fs::read(expected).unwrap() == output {
        return ExitCode::SUCCESS;
    }
    let value: Value = serde_json::from_slice(&output).unwrap_or_default();
    if value["items"].as_array().is_some_and(Vec::is_empty) {
        println!("`{actual}` lists no items");
        return ExitCode::from(3);
    }
    if value["own"] == true {
        println!("`{actual}` is wrong only in itself");
        return ExitCode::from(4);
    }
    println!("`{actual}` differs from `{expected}`");
    ExitCode::FAILURE
}

/// A check program, run as `noisy noisy <expected> <actual>`: exits 0 when the file `expected`,
/// read from the working directory, has the same bytes as `actual`, and 1 otherwise. Either way it
/// first writes the file `check-stderr.txt` from the working directory to standard error, as a
/// check that prints a long setup log before its verdict.
pub(crate) fn noisy(expected: &str, actual: &str) -> ExitCode {
    std::io::stderr()
        .write_all(&fs::read("check-stderr.txt").unwrap())
        .unwrap();
    if fs::read(expected).unwrap() == fs::read(actual).unwrap() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// A check program, run as `needs needs <expected> <actual>`: exits 0 when the file `expected`,
/// read from the working directory, has the same bytes as `actual`. When `actual` holds a
/// `needs` string, it exits 5 and prints that string, as a check that finds what only that run
/// input fixes; otherwise it exits 1. While the working directory holds a file `cache-missing`,
/// it exits 6, as a check that can't provision its environment.
pub(crate) fn needs(expected: &str, actual: &str) -> ExitCode {
    if let Ok(mut printed) = fs::read("cache-missing") {
        printed.extend_from_slice(b"The input cache lacks crate diffy 0.5.2.\n");
        std::io::stderr().write_all(&printed).unwrap();
        return ExitCode::from(6);
    }
    let output = fs::read(actual).unwrap();
    if fs::read(expected).unwrap() == output {
        return ExitCode::SUCCESS;
    }
    let value: Value = serde_json::from_slice(&output).unwrap_or_default();
    if let Some(input) = value["needs"].as_str() {
        println!("{input}");
        std::io::stderr()
            .write_all(format!("`{input}` names nothing this step can build\n").as_bytes())
            .unwrap();
        return ExitCode::from(5);
    }
    println!("`{actual}` differs from `{expected}`");
    ExitCode::FAILURE
}

/// The grandchild: appends a byte to `file` about ten times a second for about three minutes.
/// It stops early once the test removed its folder, so a failing test leaves nothing running.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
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
