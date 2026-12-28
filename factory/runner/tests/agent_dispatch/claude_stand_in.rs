//! A stand-in for the Claude Code command-line program, so tests control what the agent does.
//!
//! It appends its arguments, as one JSON array per line, to `calls.log` in the directory that
//! `STAND_IN_AGENT_PROGRAM` names, and keeps the prompt it read on standard input in
//! `prompt.md` there. `environment.json` there holds the name of each environment variable, with
//! its value for a setting the call gets, and for any other whether it holds the known test
//! value. The stand-in then follows that directory's `answer.json` as the stand-in for Copilot
//! does, where a key applies:
//! - `output`, `reply`, `file`, `file_bytes`, `hold`, and `exit` mean what they mean there. The
//!   reply is the `result` of the last event the stand-in prints.
//! - `nano` is the call's cost in billionths of a cent, printed in dollars as the last event's
//!   `total_cost_usd`. Without it, the event gives no cost.
//! - `failed`, when present, is the last event's `subtype`. The event then has the fields of a
//!   failed call: no `result`, and the reply as the one entry of `errors`. `is_error` is true
//!   unless `quiet` is true.
//! - `errored`, when true, makes the last event one of a call that succeeded and says it failed
//!   all the same: `is_error` is true beside the `result`.
//! - `cost`, when present, is the last event's `total_cost_usd` as given, in place of `nano`.
//! - `silent`, when true, prints no `result` event.
//!
//! Before the last event it prints an event that starts the session, a line that isn't an
//! event, and an earlier `result` event.
use crate::stand_in::{reply, write_file};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
    thread,
    time::Duration,
};

/// The value a test gives a variable to see whether it reaches the call unchanged.
pub(crate) const KNOWN: &str = "a-test-value";

/// The settings whose values `environment.json` holds. None of them can hold a credential.
const SETTINGS: [&str; 5] = [
    "BASH_DEFAULT_TIMEOUT_MS",
    "BASH_MAX_TIMEOUT_MS",
    "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS",
    "DISABLE_ERROR_REPORTING",
    "DISABLE_TELEMETRY",
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn claude(dir: &Path, args: &[String]) -> ExitCode {
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls.log"))
        .unwrap();
    writeln!(log, "{}", json!(args)).unwrap();
    drop(log);
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt).unwrap();
    fs::write(dir.join("prompt.md"), &prompt).unwrap();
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
    let answer: Value =
        serde_json::from_slice(&fs::read(dir.join("answer.json")).unwrap()).unwrap();
    if let Some(hold) = answer["hold"].as_u64() {
        thread::sleep(Duration::from_millis(hold));
    }
    write_file(&answer, &prompt);
    let mut last = match answer["failed"].as_str() {
        Some(subtype) => json!({
            "type": "result",
            "subtype": subtype,
            "is_error": answer["quiet"] != true,
            "errors": [reply(&answer)],
        }),
        None => json!({
            "type": "result",
            "subtype": "success",
            "is_error": answer["errored"] == true,
            "result": reply(&answer),
        }),
    };
    if let Some(nano) = answer["nano"].as_u64() {
        // A cost in billionths of a cent is a decimal number of dollars with eleven places.
        let dollars = format!("{}.{:011}", nano / 100_000_000_000, nano % 100_000_000_000);
        last["total_cost_usd"] = serde_json::from_str(&dollars).unwrap();
    }
    if !answer["cost"].is_null() {
        last["total_cost_usd"] = answer["cost"].clone();
    }
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{}", json!({ "type": "system", "subtype": "init" })).unwrap();
    writeln!(stdout, "a line that isn't an event").unwrap();
    if answer["silent"] != true {
        let earlier = json!({ "type": "result", "result": "an earlier result" });
        writeln!(stdout, "{earlier}\n{last}").unwrap();
    }
    stdout.flush().unwrap();
    let code = answer["exit"].as_u64().unwrap_or(0);
    ExitCode::from(u8::try_from(code).unwrap())
}
