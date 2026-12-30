//! Copilot as an agent program: the call that runs a step's agent through the Copilot
//! command-line program, and what Copilot says the call spent.
//!
//! The call names the plugin agent the step names, limits the call to the step's spending
//! reservation with `--max-ai-credits`, and keeps Copilot's usage report in `usage.json` and its
//! logs in `copilot-logs`, both beside the order. One AI credit is one cent. The call starts a
//! new session with an ID of its own, unless the arguments for Copilot pick one, so it knows
//! where Copilot keeps its record of the session. While Copilot works, that record says what the
//! session has spent. When Copilot's logs say it dropped events from the stream it prints the
//! reply from, the printed reply can be missing parts, so the record decides: a record that
//! shows the printed reply whole leaves it, a record that holds the session's last assistant
//! message whole gives that message as the reply in its place, and otherwise the reply is
//! `reply-incomplete`. A prompt too long for a command line goes to `prompt/prompt.md` beside
//! the order, which the agent may read, and Copilot gets a short prompt that points to it. An
//! order whose arguments for Copilot include `--trust-folder` is refused, because Copilot does no
//! work when it gets that option beside `--session-id` or another option that picks a session.
#[path = "copilot/stream.rs"]
mod stream;
#[path = "copilot/tally.rs"]
mod tally;

use super::{Backend, Prepared, Recorded, Spending, Step, read};
use azure_double_ambient::Randomness;
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};
use stream::Logs;
use tally::Tally;

/// The longest prompt, in characters, given to Copilot as an argument. Windows limits a whole
/// command line to 32,767 UTF-16 units, quoting can double an argument's length, and the other
/// arguments need room, so a longer prompt goes to a file.
const INLINE: usize = 12_000;

/// The Copilot options that pick the session to run, so the call doesn't start one of its own.
const PICKS: [&str; 4] = ["--session-id", "--resume", "-r", "--continue"];

/// The Copilot option this program refuses. Copilot 1.0.129 exits without doing any work when
/// it gets `--trust-folder` with `--session-id` or any other option in `PICKS`.
const TRUST: &str = "--trust-folder";

/// The smallest `--max-ai-credits` Copilot accepts. Version 1.0.125 refuses a lower limit with
/// "Use at least 30 AI credits." and does no work.
const MINIMUM: u64 = 30;

/// The Copilot command-line program, and what one call to it left behind.
#[derive(Default)]
pub(super) struct Copilot {
    /// Where Copilot writes its usage report.
    usage: PathBuf,
    /// Copilot's process logs, as they were before the call.
    logs: Option<Logs>,
    /// Copilot's record of the call's session, when the call picked the session.
    tally: Option<Tally>,
}

impl Backend for Copilot {
    fn name(&self) -> &'static str {
        "Copilot"
    }

    fn program(&self) -> &'static str {
        "copilot"
    }

    fn prepare(&mut self, step: &Step<'_>) -> Result<Prepared, String> {
        if let Some(trust) = step.extra.iter().find(|arg| gives(arg, TRUST)) {
            return Err(format!(
                "remove `{trust}`: `agent-dispatch copilot` does not accept it. Copilot does no work \
                 when it gets `--trust-folder` with `--session-id`, which `agent-dispatch` adds to \
                 read what a running call has spent, or with `--resume`, `-r`, or `--continue`"
            ));
        }
        let credits = step.cents;
        if credits < MINIMUM {
            let fix = if step.reserved == 0 {
                String::new()
            } else {
                format!(
                    "set --cents-per-unit {} or ",
                    MINIMUM.div_ceil(step.reserved)
                )
            };
            return Err(format!(
                "step `{}` may spend {credits} AI credits, and Copilot needs a limit of at least \
                 {MINIMUM}; {fix}raise the step's spending limit",
                step.name
            ));
        }
        let manifest: Value = serde_json::from_slice(&read(&step.plugin.join("plugin.json"))?)
            .map_err(|error| format!("the plugin manifest isn't JSON: {error}"))?;
        let name = manifest["name"]
            .as_str()
            .ok_or("the plugin manifest has no `name`")?;
        let usage = step.dir.join("usage.json");
        let logs = step.dir.join("copilot-logs");
        let (prompt, file) = given(step.prompt, step.ending, step.dir)?;
        let mut args: Vec<OsString> = vec![
            "-p".into(),
            prompt.into(),
            "--agent".into(),
            format!("{name}:{}", step.agent.to_lowercase()).into(),
            "--plugin-dir".into(),
            step.plugin.into(),
            "--no-ask-user".into(),
            "-s".into(),
            "--disable-client-telemetry".into(),
            "--max-ai-credits".into(),
            credits.to_string().into(),
            "--usage-output-file".into(),
            usage.clone().into(),
            "--log-dir".into(),
            logs.clone().into(),
        ];
        self.tally = session(step.extra, home().as_deref(), &mut args).map(Tally::new);
        // A usage file left from an earlier call would report someone else's spending, and a
        // log line left from one would describe someone else's stream.
        let _ = fs::remove_file(&usage);
        self.usage = usage;
        self.logs = Some(Logs::before(&logs));
        Ok(Prepared {
            args,
            prompt: file,
            input: None,
        })
    }

    fn spending(&mut self) -> Spending {
        match self.tally.as_mut().map(Tally::nano) {
            Some(Some(nano)) => Spending::Nano(nano),
            Some(None) => {
                self.tally = None;
                Spending::Withdrawn
            }
            None => Spending::Unknown,
        }
    }

    fn recover(&self, printed: &str) -> Result<Option<Recorded>, String> {
        match &self.logs {
            Some(logs) => logs.reply(printed, home().as_deref()),
            None => Ok(None),
        }
    }

    /// Copilot starts no session when it rejects an argument, so no directory exists for the
    /// session ID the call picked, and no poll of the call found one. That shows no session
    /// started only when the child is the `copilot` program itself, which uses the home this
    /// program watches; a `--program` wrapper may start Copilot with another home. Without a
    /// tally, because the call picked its own session or something rewrote the record, nothing
    /// shows it either.
    fn unstarted(&self, program: &str) -> bool {
        Path::new(program)
            .file_stem()
            .is_some_and(|name| name.eq_ignore_ascii_case("copilot"))
            && self.tally.as_ref().is_some_and(Tally::unstarted)
    }

    /// Copilot reports AI credits in billionths, as `totalNanoAiu` in its usage report.
    fn spent(&self) -> Result<u64, String> {
        let nano = || {
            let usage: Value = serde_json::from_slice(&fs::read(&self.usage).ok()?).ok()?;
            usage.get("totalNanoAiu")?.as_u64()
        };
        nano().ok_or_else(|| {
            format!(
                "Copilot reported no AI credits in `{}`",
                self.usage.display()
            )
        })
    }
}

/// Where Copilot keeps its records of sessions: the `COPILOT_HOME` Copilot inherits, unless it
/// is empty, which Copilot treats as unset, or `.copilot` in the user's home.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn home() -> Option<PathBuf> {
    env::var_os("COPILOT_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|home| PathBuf::from(home).join(".copilot"))
        })
}

/// The prompt to give Copilot as an argument: `prompt` itself, or, when it's longer than
/// `INLINE`, a short prompt that points to `prompt/prompt.md` in `dir`, which holds it, with that
/// file.
fn given(prompt: &str, ending: &str, dir: &Path) -> Result<(String, Option<PathBuf>), String> {
    let prompt = format!("{prompt}\n\n{ending}");
    if prompt.chars().count() <= INLINE {
        return Ok((prompt, None));
    }
    let file = dir.join("prompt").join("prompt.md");
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&file, prompt))
        .map_err(|error| format!("cannot write the prompt to `{}`: {error}", file.display()))?;
    let pointer = format!(
        "Your instructions are too long for a command line, so they are in the file `{}`. \
         Read that whole file first, and follow it as your prompt.\n\n{ending}",
        file.display()
    );
    Ok((pointer, Some(file)))
}

/// Whether the argument `arg` gives the option `flag`, alone or with a value after `=`.
fn gives(arg: &str, flag: &str) -> bool {
    arg.strip_prefix(flag)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

/// Starts the call as a new session of its own: adds `--session-id` with a new ID to `args`, and
/// returns the path of Copilot's record of that session under `home`. Adds nothing when the
/// arguments passed to Copilot already pick a session or no home locates the records. An ID
/// already in use would resume that session, so the ID has no record yet.
fn session(extra: &[String], home: Option<&Path>, args: &mut Vec<OsString>) -> Option<PathBuf> {
    if extra
        .iter()
        .any(|arg| PICKS.iter().any(|flag| gives(arg, flag)))
    {
        return None;
    }
    let sessions = home?.join("session-state");
    let mut randomness = Randomness::new();
    let id = (0..8)
        .map(|_| randomness.next_guid().to_string())
        .find(|id| !sessions.join(id).exists())?;
    let record = sessions.join(&id).join("events.jsonl");
    args.extend(["--session-id".into(), id.into()]);
    Some(record)
}
