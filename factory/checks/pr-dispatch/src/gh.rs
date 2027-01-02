//! The GitHub CLI calls of the factory's pull request tools. `pr-dispatch`, `pr-watch`, `pr-fix`,
//! `human-review`, and `cargo xtask worktrees` include this file, so each runs GitHub CLI one
//! way: without prompts or telemetry.
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Output, Stdio},
};

/// The repository the tools read and comment on, as `OWNER/NAME`.
pub(crate) const REPOSITORY: &str = "Azure/double";

/// The query for the signed-in login.
pub(crate) const LOGIN: [&str; 6] = [
    "api",
    "graphql",
    "--hostname",
    "github.com",
    "-f",
    "query=query { viewer { login } }",
];

/// The signed-in login.
pub(crate) fn login() -> Result<String, String> {
    let viewer: Value = json(&LOGIN)?;
    viewer
        .pointer("/data/viewer/login")
        .and_then(Value::as_str)
        .filter(|login| !login.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "GitHub did not return the signed-in login.".to_owned())
}

/// Runs GitHub CLI with `args` and parses its output as JSON.
pub(crate) fn json<T: DeserializeOwned>(args: &[&str]) -> Result<T, String> {
    parse(&run(args)?)
}

/// Parses the output of GitHub CLI as JSON.
pub(crate) fn parse<T: DeserializeOwned>(out: &[u8]) -> Result<T, String> {
    serde_json::from_slice(out)
        .map_err(|error| format!("GitHub CLI returned unexpected JSON: {error}"))
}

/// Runs GitHub CLI with `args` and returns its output.
pub(crate) fn run(args: &[&str]) -> Result<Vec<u8>, String> {
    call(Path::new("gh"), args)
}

/// Runs `program` as GitHub CLI with `args` and returns its output.
pub(crate) fn call(program: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = output(program, args, Stdio::inherit())?;
    if !out.status.success() {
        return Err(match out.status.code() {
            Some(code) => format!("GitHub CLI failed with exit code {code}."),
            None => "GitHub CLI failed without an exit code.".to_owned(),
        });
    }
    Ok(out.stdout)
}

/// Runs `program` as GitHub CLI with `args`, with its standard error going to `stderr`, and
/// returns how it exited and what it wrote, whatever the exit code, for a caller that reads a
/// failure's message.
pub(crate) fn output(program: &Path, args: &[&str], stderr: Stdio) -> Result<Output, String> {
    Command::new(program)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_TELEMETRY", "0")
        .stdin(Stdio::null())
        .stderr(stderr)
        .output()
        .map_err(|error| format!("cannot run GitHub CLI: {error}"))
}
