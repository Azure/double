//! The options that start an agent program for a call that nobody watches, with a spending
//! limit. `agent-dispatch` starts each call with them, and the pull request fixer includes this
//! file with `#[path]` to start its agent runs the same way.
use std::ffi::OsString;

/// The smallest `--max-ai-credits` Copilot accepts. Version 1.0.125 refuses a lower limit with
/// "Use at least 30 AI credits." and does no work.
pub(crate) const MINIMUM: u64 = 30;

/// Copilot's options for `prompt`: no questions, no banner, no client telemetry, and at most
/// `credits` AI credits, which are cents.
pub(crate) fn copilot(prompt: impl Into<OsString>, credits: u64) -> Vec<OsString> {
    vec![
        "-p".into(),
        prompt.into(),
        "--no-ask-user".into(),
        "-s".into(),
        "--disable-client-telemetry".into(),
        "--max-ai-credits".into(),
        credits.to_string().into(),
    ]
}

/// Claude Code's options for a session that isn't kept, has none of the operator's
/// customizations, MCP servers, or browser, and spends at most `cents`.
pub(crate) fn claude(cents: u64) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--safe-mode",
        "--strict-mcp-config",
        "--no-chrome",
        "--no-session-persistence",
    ]
    .map(OsString::from)
    .to_vec();
    args.extend([
        "--max-budget-usd".into(),
        format!("{}.{:02}", cents / 100, cents % 100).into(),
    ]);
    args
}
