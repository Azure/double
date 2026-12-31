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
//!
//! The agent of an order with `read_only` gets only the tools that view and search files, in
//! the directories the call gives it. That call has a new, empty Copilot home beside the order,
//! so none of the operator's settings, plugins, MCP servers, or saved approvals reach it.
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
    fs, io,
    path::{Path, PathBuf},
    process::Command,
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

/// The options that keep an agent to viewing and searching files in the directories the call
/// gives it.
const READER: [&str; 3] = [
    "--available-tools=view,grep,glob",
    "--disable-builtin-mcps",
    "--disallow-temp-dir",
];

/// What starts the name of each variable that sets something for Copilot.
const OWN: &str = "COPILOT_";

/// The variables with such a name that reach an agent that only reads, because they say how
/// Copilot signs in and which model it uses.
const SIGN_IN: [&str; 3] = ["COPILOT_GITHUB_TOKEN", "COPILOT_GH_HOST", "COPILOT_MODEL"];

/// What starts the name of each variable that says which provider Copilot calls. These reach
/// such an agent too.
const PROVIDER: &str = "COPILOT_PROVIDER_";

/// The Copilot command-line program, and what one call to it left behind.
#[derive(Default)]
pub(super) struct Copilot {
    /// Where Copilot writes its usage report.
    usage: PathBuf,
    /// Copilot's process logs, as they were before the call.
    logs: Option<Logs>,
    /// Copilot's record of the call's session, when the call picked the session.
    tally: Option<Tally>,
    /// The Copilot home made for the call, when its agent only reads.
    own_home: Option<PathBuf>,
}

impl Copilot {
    /// Where Copilot keeps its records of sessions: the home made for the call, or else the one
    /// Copilot finds itself.
    fn home(&self) -> Option<PathBuf> {
        self.own_home.clone().or_else(home)
    }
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
        if step.read_only {
            args.extend(READER.map(OsString::from));
            self.own_home = Some(empty_home(step.dir)?);
        }
        self.tally = session(step.extra, self.home().as_deref(), &mut args).map(Tally::new);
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

    #[expect(
        clippy::disallowed_methods,
        reason = "tooling reads its configuration from its own command line and environment"
    )]
    fn environment(&self, program: &mut Command) {
        let Some(home) = &self.own_home else {
            return;
        };
        for (name, _) in env::vars_os() {
            let known = name.to_string_lossy().to_uppercase();
            let kept = SIGN_IN.contains(&known.as_str()) || known.starts_with(PROVIDER);
            if known.starts_with(OWN) && !kept {
                program.env_remove(&name);
            }
        }
        program
            .env("COPILOT_HOME", home)
            .env("COPILOT_PLUGIN_DIR_ONLY", "true");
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
            Some(logs) => logs.reply(printed, self.home().as_deref()),
            None => Ok(None),
        }
    }

    /// Copilot starts no session when it rejects an argument, so no directory exists for the
    /// session ID the call picked, and no poll of the call found one. That shows no session
    /// started only when this program launched `copilot` itself, so `copilot` runs with the home
    /// this program watches; any `--program` may be a wrapper that starts Copilot with another
    /// home. Without a tally, because the call picked its own session or something rewrote the
    /// record, nothing shows it either.
    fn unstarted(&self, program_given: bool) -> bool {
        !program_given && self.tally.as_ref().is_some_and(Tally::unstarted)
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

/// Makes `copilot-home` in `dir` as an empty directory, in place of one an earlier call left.
fn empty_home(dir: &Path) -> Result<PathBuf, String> {
    let home = dir.join("copilot-home");
    let made = match fs::remove_dir_all(&home) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => fs::create_dir_all(&home),
    };
    made.map(|()| home.clone()).map_err(|error| {
        format!(
            "cannot make `{}` as an empty Copilot home: {error}",
            home.display()
        )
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
