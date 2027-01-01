//! A stand-in for the Copilot command-line program, so tests control what the agent does.
//!
//! It appends its arguments, as one JSON array per line, to `calls.log` in the directory that
//! `STAND_IN_AGENT_PROGRAM` names, and then follows that directory's `answer.json`:
//! - `output` is the JSON object that ends its reply. The reply starts with a sentence that
//!   holds another object, as an agent's working notes might, and puts the result in a fenced
//!   block. Without `output`, the reply is `done.` without a line ending.
//! - `reply`, when present, is the whole reply, in place of the one `output` makes.
//! - `record`, when present, is the record of the session's events that Copilot keeps as it
//!   works, written to `session-state/ID/events.jsonl` under `COPILOT_HOME` for the ID given
//!   with `--session-id`, before anything else the stand-in does.
//! - `home`, when present, is the Copilot home to write the `record` under, in place of
//!   `COPILOT_HOME`, as a wrapper that starts Copilot with a home of its own would.
//! - `shrink`, when present, is how many milliseconds after writing its `record` the stand-in
//!   empties it, as something rewriting the record would.
//! - `remove_after`, when present, is a file the stand-in waits for, after writing its `record`,
//!   before it deletes the session's directory.
//! - `hold`, when present, is how many milliseconds the stand-in works, after it writes its
//!   `record`, before it writes its usage and replies.
//! - `nano` is written as `totalNanoAiu` to the `--usage-output-file` file.
//! - `log`, when present, is written to a process log in the `--log-dir` directory, as Copilot
//!   writes its warnings there.
//! - `session`, when present, holds an `id` and the `events` text that Copilot keeps as its
//!   record of the session, in `session-state/ID/events.jsonl` under `COPILOT_HOME`.
//! - `file`, when present, is what the agent writes to the file its prompt asks it to write the
//!   result to, as an agent with a tool that writes files would. A prompt that asks for no file
//!   gets none.
//! - `file_bytes`, when present, is the same as `file` for a file that isn't text: an array of
//!   bytes.
//! - `exit` is the exit code, or 0.
//!
//! When the prompt names a file between backticks that lies in a directory given with `--add-dir`,
//! the stand-in reads the file, as an agent would, and keeps what it read in `read.md`.
//!
//! `environment.json` there holds the name of each environment variable, with its value for a
//! setting the call gets, and for any other whether it holds the known test value.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::Duration,
};

/// The variable that makes the test binary act as the stand-in.
pub(crate) const VAR: &str = "STAND_IN_AGENT_PROGRAM";

/// The value a test gives a variable to see whether it reaches the call unchanged.
pub(crate) const KNOWN: &str = "a-test-value";

/// The settings whose values `environment.json` holds. None of them can hold a credential.
const SETTINGS: [&str; 7] = [
    "BASH_DEFAULT_TIMEOUT_MS",
    "BASH_MAX_TIMEOUT_MS",
    "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS",
    "COPILOT_HOME",
    "COPILOT_PLUGIN_DIR_ONLY",
    "DISABLE_ERROR_REPORTING",
    "DISABLE_TELEMETRY",
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn copilot(dir: &Path) -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls.log"))
        .unwrap();
    writeln!(log, "{}", json!(args)).unwrap();
    drop(log);
    keep_environment(dir);
    if let Some(text) = pointed(&args) {
        fs::write(dir.join("read.md"), text).unwrap();
    }
    let answer: Value =
        serde_json::from_slice(&fs::read(dir.join("answer.json")).unwrap()).unwrap();
    let id = args
        .iter()
        .position(|arg| arg == "--session-id")
        .map(|at| &args[at + 1]);
    if let (Some(record), Some(id)) = (answer["record"].as_str(), id) {
        let session = answer["home"]
            .as_str()
            .map_or_else(home, PathBuf::from)
            .join("session-state")
            .join(id);
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("events.jsonl"), record).unwrap();
        if let Some(shrink) = answer["shrink"].as_u64() {
            thread::sleep(Duration::from_millis(shrink));
            fs::write(session.join("events.jsonl"), "").unwrap();
        }
        if let Some(release) = answer["remove_after"].as_str() {
            wait_for(Path::new(release));
            fs::remove_dir_all(&session).unwrap();
        }
    }
    if let Some(hold) = answer["hold"].as_u64() {
        thread::sleep(Duration::from_millis(hold));
    }
    if let Some(nano) = answer["nano"].as_u64() {
        let usage = json!({ "totalNanoAiu": nano, "totalPremiumRequestCost": 1 });
        fs::write(value(&args, "--usage-output-file"), usage.to_string()).unwrap();
    }
    if let Some(log) = answer["log"].as_str() {
        let logs = Path::new(value(&args, "--log-dir"));
        fs::create_dir_all(logs).unwrap();
        fs::write(logs.join("process-1-1.log"), log).unwrap();
    }
    if let Some(id) = answer["session"]["id"].as_str() {
        let home = env::var_os("COPILOT_HOME").unwrap();
        let record = Path::new(&home).join("session-state").join(id);
        fs::create_dir_all(&record).unwrap();
        let events = answer["session"]["events"].as_str().unwrap();
        fs::write(record.join("events.jsonl"), events).unwrap();
    }
    write_file(&answer, value(&args, "-p"));
    let reply = reply(&answer);
    let mut stdout = io::stdout().lock();
    write!(stdout, "{reply}").unwrap();
    stdout.flush().unwrap();
    let code = answer["exit"].as_u64().unwrap_or(0);
    ExitCode::from(u8::try_from(code).unwrap())
}

/// Keeps the environment variables the stand-in started with in `environment.json` in `dir`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn keep_environment(dir: &Path) {
    // A variable that isn't one of the settings is kept as whether it holds the known test
    // value, so a secret in the environment stays out of the file.
    let variables: serde_json::Map<String, Value> = env::vars_os()
        .map(|(name, value)| {
            let name = name.to_string_lossy().into_owned();
            let value = if SETTINGS.contains(&name.as_str()) {
                json!(value.to_string_lossy())
            } else {
                json!(value == KNOWN)
            };
            (name, value)
        })
        .collect();
    fs::write(dir.join("environment.json"), json!(variables).to_string()).unwrap();
}

/// Waits until `file` exists, for at most a minute.
fn wait_for(file: &Path) {
    for _ in 0..600 {
        if file.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("`{}` never appeared", file.display());
}

/// Where Copilot keeps its records: a non-empty `COPILOT_HOME`, or `.copilot` in the user's home.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn home() -> PathBuf {
    env::var_os("COPILOT_HOME")
        .filter(|home| !home.is_empty())
        .map_or_else(
            || {
                let user = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                PathBuf::from(user.unwrap()).join(".copilot")
            },
            PathBuf::from,
        )
}

/// Writes what `answer` gives as `file` or `file_bytes` to the file `prompt` asks for.
pub(crate) fn write_file(answer: &Value, prompt: &str) {
    let Some(path) = asked_file(prompt) else {
        return;
    };
    if let Some(content) = answer["file"].as_str() {
        fs::write(path, content).unwrap();
    }
    if let Some(bytes) = answer["file_bytes"].as_array() {
        let bytes: Vec<u8> = bytes
            .iter()
            .filter_map(|byte| u8::try_from(byte.as_u64()?).ok())
            .collect();
        fs::write(path, bytes).unwrap();
    }
}

/// The agent's reply: `answer`'s `reply`, or else the one its `output` makes.
pub(crate) fn reply(answer: &Value) -> String {
    let made = answer["output"].as_str().map_or_else(
        || "done.".to_owned(),
        |output| {
            let output = output.trim_end();
            format!("A result looks like {{\"example\": {{}}}}.\n\n```json\n{output}\n```\n")
        },
    );
    answer["reply"].as_str().map_or(made, str::to_owned)
}

/// The file the prompt asks the agent to write its result to: the path between backticks after
/// `write the JSON object to the file`.
fn asked_file(prompt: &str) -> Option<&str> {
    let (_, after) = prompt.split_once("write the JSON object to the file `")?;
    after.split_once('`').map(|(path, _)| path)
}

/// The file the prompt points to, read through a directory the agent may read: the first path
/// between backticks in the prompt that names a file in one of the `--add-dir` directories.
fn pointed(args: &[String]) -> Option<String> {
    let added: Vec<&Path> = args
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| Path::new(&pair[1]))
        .collect();
    value(args, "-p")
        .split('`')
        .skip(1)
        .step_by(2)
        .map(Path::new)
        .find(|file| file.is_file() && added.iter().any(|dir| file.starts_with(dir)))
        .map(|file| fs::read_to_string(file).unwrap())
}

/// The argument after `flag`.
pub(crate) fn value<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|arg| arg == flag).unwrap();
    &args[at + 1]
}
