//! Claude Code as an agent program: the call that runs a step's agent through the Claude Code
//! command-line program, and what Claude Code says the call spent.
//!
//! Claude Code doesn't load the factory's plugin, so the call builds the agent from its
//! definition: the tools the definition grants become Claude Code's own tools, and its
//! instructions go after Claude Code's system prompt, with a sentence that points to the
//! repository's `AGENTS.md` and one that says no one answers. The prompt goes in on standard
//! input, so its length doesn't matter. The call limits its spending to the step's reservation
//! with `--max-budget-usd`. It starts without the operator's own customizations, and without
//! the variables a Claude Code session sets for the commands it runs, so a session that starts
//! the run doesn't change the step. Claude Code prints the call as a stream of JSON events,
//! kept in `claude-events.jsonl` beside the order. The last `result` event holds the agent's
//! reply, whether the call failed, and what it cost in dollars at list prices.
use super::{Backend, Failed, Prepared, Step, brief, read, warn};
use factory_runner::agent;
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

/// The options every call gets: one reply, printed as a stream of JSON events, from a session
/// that isn't kept and has none of the operator's customizations, MCP servers, or browser.
const FIXED: [&str; 8] = [
    "--print",
    "--output-format",
    "stream-json",
    "--verbose",
    "--safe-mode",
    "--strict-mcp-config",
    "--no-chrome",
    "--no-session-persistence",
];

/// What starts the name of each variable a Claude Code session sets for the commands it runs.
const SESSION: &str = "CLAUDE";

/// The variables with such a name that reach the call all the same, because they say how
/// Claude Code signs in: a token and the directory that holds the operator's sign-in.
const SIGN_IN: [&str; 2] = ["CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CONFIG_DIR"];

/// What starts the name of each variable that says which provider Claude Code calls. These
/// reach the call too.
const PROVIDER: &str = "CLAUDE_CODE_USE_";

/// The settings each call gets in its environment. An agent runs long builds in the
/// foreground, so a command may run for 30 minutes by default and two hours at most, and no
/// command runs in the background, where it could outlive the step. Claude Code's client
/// telemetry and error reporting are off.
const SETTINGS: [(&str, &str); 5] = [
    ("BASH_DEFAULT_TIMEOUT_MS", "1800000"),
    ("BASH_MAX_TIMEOUT_MS", "7200000"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DISABLE_TELEMETRY", "1"),
];

/// The sentence after the agent's instructions that points to the repository's own.
const REPOSITORY: &str = "The repository's own instructions are in `AGENTS.md` at the root of \
                          the working directory. Read that file before you start, and follow it.";

/// The sentence after the agent's instructions that says the run is unattended.
const UNATTENDED: &str = "Nobody watches this session, so don't wait for an answer. Change \
                          files only in the working directory and in the directory of the \
                          result file.";

/// The sentence that takes [`UNATTENDED`]'s place for an agent that only reads.
const UNATTENDED_READER: &str = "Nobody watches this session, so don't wait for an answer. You \
                                 can read and search files, and you change none.";

/// The options that keep an agent to the files in the directories the call gives it, and deny
/// what would need someone's approval.
const READER: [&str; 3] = ["--restricted", "--permission-mode", "dontAsk"];

/// The kinds of tool an agent that only reads gets, of those its definition grants.
const READS: [&str; 2] = ["read", "search"];

/// A dollar in the billionths of a cent that backends report spending in.
const DOLLAR: f64 = 100_000_000_000.0;

/// Claude Code's tools for `kind`, a kind of tool an agent definition grants.
fn tools(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        "read" => Some(&["Read"]),
        "search" => Some(&["Glob", "Grep"]),
        "edit" => Some(&["Edit", "Write"]),
        "shell" => Some(&["Bash"]),
        "web" => Some(&["WebFetch", "WebSearch"]),
        _ => None,
    }
}

/// The Claude Code command-line program, and what one call to it left behind.
#[derive(Default)]
pub(super) struct Claude {
    /// Where the events Claude Code printed are kept.
    events: PathBuf,
    /// What the final event says the call cost, in dollars.
    cost: Option<f64>,
    /// Whether that cost is a 0 that a crash can have put in place of what the call spent.
    zeroed: bool,
}

impl Backend for Claude {
    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn program(&self) -> &'static str {
        "claude"
    }

    fn prepare(&mut self, step: &Step<'_>) -> Result<Prepared, String> {
        if step.cents == 0 {
            return Err(format!(
                "step `{}` may spend nothing, and Claude Code needs a limit above 0; raise the \
                 step's spending limit",
                step.name
            ));
        }
        let (granted, instructions) = definition(step.plugin, step.agent, step.read_only)?;
        let mut system = instructions;
        if step.work.join("AGENTS.md").is_file() {
            system = format!("{system}\n\n{REPOSITORY}");
        }
        let unattended = if step.read_only {
            UNATTENDED_READER
        } else {
            UNATTENDED
        };
        let system = format!("{system}\n\n{unattended}\n");
        let keep = |name: &str, text: String| {
            let file = step.dir.join(name);
            fs::write(&file, text)
                .map(|()| file)
                .map_err(|error| format!("cannot write `{name}` beside the work order: {error}"))
        };
        let instructions = keep("claude-system-prompt.md", system)?;
        let prompt = keep(
            "claude-prompt.md",
            format!("{}\n\n{}\n", step.prompt, step.ending),
        )?;
        let mut args: Vec<OsString> = FIXED.map(OsString::from).to_vec();
        args.extend([
            "--max-budget-usd".into(),
            format!("{}.{:02}", step.cents / 100, step.cents % 100).into(),
            "--tools".into(),
            granted.join(",").into(),
            "--append-system-prompt-file".into(),
            instructions.into(),
        ]);
        if step.read_only {
            args.extend(READER.map(OsString::from));
        }
        self.events = step.dir.join("claude-events.jsonl");
        match fs::remove_file(&self.events) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!(
                    "cannot remove an earlier call's `{}`: {error}",
                    self.events.display()
                ));
            }
            _ => {}
        }
        Ok(Prepared {
            args,
            prompt: None,
            input: Some(prompt),
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "tooling reads its configuration from its own command line and environment"
    )]
    fn environment(&self, program: &mut Command) {
        for (name, _) in env::vars_os() {
            let known = name.to_string_lossy();
            let kept = SIGN_IN.contains(&&*known) || known.starts_with(PROVIDER);
            if known.starts_with(SESSION) && !kept {
                program.env_remove(&name);
            }
        }
        program.envs(SETTINGS);
    }

    fn reply(&mut self, printed: &[u8]) -> Result<String, Failed> {
        if let Err(error) = fs::write(&self.events, printed) {
            warn(&format!(
                "cannot keep Claude Code's events in `{}`: {error}",
                self.events.display()
            ));
        }
        let last = printed
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .rfind(|event| event["type"] == "result");
        let Some(last) = last else {
            return Err(Failed {
                reply: String::new(),
                why: "Claude Code printed no `result` event, so the call has no reply".to_owned(),
            });
        };
        self.cost = last["total_cost_usd"].as_f64();
        let reply = last["result"].as_str().unwrap_or_default().to_owned();
        let subtype = last["subtype"].as_str().unwrap_or("success");
        if last["is_error"].as_bool() == Some(true) || subtype != "success" {
            // The result of a session that crashed can carry its cost zeroed after it spent.
            self.zeroed = subtype == "error_during_execution" && self.cost == Some(0.0);
            // An event of a failed call has `errors` in place of `result`.
            let errors: Vec<&str> = last["errors"]
                .as_array()
                .map(|errors| errors.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let said = if reply.is_empty() {
                errors.join("; ")
            } else {
                reply.clone()
            };
            let why = format!(
                "Claude Code says the call failed as `{subtype}`: {}",
                brief(&said)
            );
            return Err(Failed { reply, why });
        }
        Ok(reply)
    }

    /// Claude Code reports a call's cost in dollars, as `total_cost_usd` in its last `result`
    /// event.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the cost is checked to be finite and not negative, and a cost too large for \
                  the cast is charged as the largest one"
    )]
    fn spent(&self) -> Result<u64, String> {
        if self.zeroed {
            return Err(
                "Claude Code reported a cost of 0 in an `error_during_execution` result, which \
                 can hide what the call spent"
                    .to_owned(),
            );
        }
        self.cost
            .filter(|cost| cost.is_finite() && *cost >= 0.0)
            .map(|cost| (cost * DOLLAR).round() as u64)
            .ok_or_else(|| "Claude Code reported no cost in a `result` event".to_owned())
    }
}

/// Claude Code's tools for agent `agent` of the plugin in `plugin`, and the agent's
/// instructions, from its definition. An agent that only reads gets the tools that read and
/// search, and no others.
fn definition(
    plugin: &Path,
    agent: &str,
    read_only: bool,
) -> Result<(Vec<&'static str>, String), String> {
    let file = agent::file(plugin, agent);
    let name = file.display().to_string();
    let text = String::from_utf8(read(&file)?)
        .map_err(|error| format!("the agent definition `{name}` isn't UTF-8: {error}"))?;
    let definition = agent::read(&name, &text);
    if !definition.problems.is_empty() {
        let problems: Vec<String> = definition
            .problems
            .into_iter()
            .map(|problem| problem.message)
            .collect();
        return Err(format!(
            "the agent definition `{name}` is invalid: {}",
            problems.join("; ")
        ));
    }
    // A definition without problems grants only kinds that `tools` knows.
    let granted: Vec<&str> = definition
        .tools
        .unwrap_or_default()
        .iter()
        .filter(|kind| !read_only || READS.contains(&kind.as_str()))
        .filter_map(|kind| tools(kind))
        .flatten()
        .copied()
        .collect();
    if read_only && granted.is_empty() {
        return Err(format!(
            "the agent definition `{name}` grants neither `read` nor `search`, and its step \
             allows no other tool"
        ));
    }
    Ok((granted, agent::instructions(&text)))
}

#[cfg(test)]
mod tests {
    use super::tools;
    use factory_runner::agent;

    /// Every kind of tool an agent definition can grant has Claude Code tools, so a kind added
    /// to the definitions can't reach a run without them.
    #[test]
    fn every_kind_of_tool_has_claude_code_tools() {
        for kind in agent::TOOLS {
            assert!(tools(kind).is_some_and(|tools| !tools.is_empty()), "{kind}");
        }
    }
}
