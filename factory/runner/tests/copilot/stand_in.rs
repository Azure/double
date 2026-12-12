//! A stand-in for the Copilot command-line program, so tests control what the agent does.
//!
//! It appends its arguments, as one JSON array per line, to `calls.log` in the directory that
//! `STAND_IN_COPILOT` names, and then follows that directory's `answer.json`:
//! - `output` is the JSON object that ends its reply. The reply starts with a sentence that
//!   holds another object, as an agent's working notes might, and puts the result in a fenced
//!   block. Without `output`, the reply is `done.` without a line ending.
//! - `nano` is written as `totalNanoAiu` to the `--usage-output-file` file.
//! - `exit` is the exit code, or 0.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

/// The variable that makes the test binary act as the stand-in.
pub(crate) const VAR: &str = "STAND_IN_COPILOT";

pub(crate) fn copilot(dir: &Path) -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls.log"))
        .unwrap();
    writeln!(log, "{}", json!(args)).unwrap();
    drop(log);
    let answer: Value =
        serde_json::from_slice(&fs::read(dir.join("answer.json")).unwrap()).unwrap();
    if let Some(nano) = answer["nano"].as_u64() {
        let usage = json!({ "totalNanoAiu": nano, "totalPremiumRequestCost": 1 });
        fs::write(value(&args, "--usage-output-file"), usage.to_string()).unwrap();
    }
    let reply = answer["output"].as_str().map_or_else(
        || "done.".to_owned(),
        |output| {
            let output = output.trim_end();
            format!("A result looks like {{\"example\": {{}}}}.\n\n```json\n{output}\n```\n")
        },
    );
    let mut stdout = io::stdout().lock();
    write!(stdout, "{reply}").unwrap();
    stdout.flush().unwrap();
    let code = answer["exit"].as_u64().unwrap_or(0);
    ExitCode::from(u8::try_from(code).unwrap())
}

/// The argument after `flag`.
pub(crate) fn value<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|arg| arg == flag).unwrap();
    &args[at + 1]
}
