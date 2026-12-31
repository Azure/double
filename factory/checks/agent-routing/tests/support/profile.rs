//! Disposable Copilot and Claude Code profiles, scratch clones, and session-event helpers for the
//! agent session tests.

use serde_json::Value;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub fn root() -> PathBuf {
    env::current_dir()
        .expect("cannot resolve the test directory")
        .ancestors()
        .nth(3)
        .expect("Cargo runs the session tests from a crate under factory/checks")
        .to_owned()
}

pub fn output(command: &mut Command) -> Output {
    let output = command.output().unwrap_or_else(|error| {
        panic!(
            "could not start {}: {error}",
            command.get_program().display()
        )
    });
    assert!(
        output.status.success(),
        "{} returned {}: {}{}",
        command.get_program().display(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Clones `HEAD` of the repository under test into `target`.
pub fn clone_head(target: &Path) {
    let head = output(
        Command::new("git")
            .current_dir(root())
            .args(["rev-parse", "HEAD"]),
    );
    output(
        Command::new("git")
            .args(["clone", "--quiet", "--no-checkout"])
            .arg(root())
            .arg(target),
    );
    output(
        Command::new("git")
            .current_dir(target)
            .args(["-c", "core.hooksPath=", "checkout", "--quiet", "--detach"])
            .arg(String::from_utf8_lossy(&head.stdout).trim()),
    );
}

/// A profile and a scratch clone of `HEAD` that belong to one test run.
pub struct Profile {
    pub dir: PathBuf,
    pub home: PathBuf,
    pub checkout: PathBuf,
}

impl Profile {
    /// Clones `HEAD` for a new profile that has no plugin.
    fn new(name: &str) -> Self {
        let dir = root()
            .join("target/agent-session-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("cannot create the run directory");
        let profile = Self {
            home: dir.join("state"),
            checkout: dir.join("checkout"),
            dir,
        };
        clone_head(&profile.checkout);
        profile
    }

    /// Clones `HEAD` and installs the plugin in Copilot with the commands in `factory/README.md`.
    pub fn install(name: &str) -> Self {
        let profile = Self::new(name);
        profile.run_example("```powershell\n", "copilot", Self::copilot);
        profile
    }

    /// Clones `HEAD` and installs the plugin in Claude Code with the commands in
    /// `factory/README.md`.
    pub fn install_claude(name: &str) -> Self {
        let profile = Self::new(name);
        profile.run_example("```shell\nclaude plugin", "claude", Self::claude);
        profile
    }

    /// Runs each `program` command of the first example in `factory/README.md` whose text starts
    /// with `start`.
    fn run_example(&self, start: &str, program: &str, command: impl Fn(&Self) -> Command) {
        let readme = fs::read_to_string(self.checkout.join("factory/README.md"))
            .expect("missing factory/README.md in HEAD")
            .replace("\r\n", "\n");
        let block = readme
            .find(start)
            .and_then(|at| readme[at..].split("```").nth(1))
            .and_then(|block| block.split_once('\n'))
            .unwrap_or_else(|| panic!("no {program} install example in factory/README.md"))
            .1;
        for line in block.lines().filter(|line| !line.trim().is_empty()) {
            let arguments: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(
                arguments.first(),
                Some(&program),
                "not a {program} command: {line}"
            );
            output(command(self).args(&arguments[1..]));
        }
    }

    /// Starts a Copilot command in the scratch clone with this profile. The command sees only the
    /// variables [`session_environment`] allows, and a home directory that holds no real
    /// credentials.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub fn copilot(&self) -> Command {
        let user_home = self.user_home();
        fs::create_dir_all(&user_home).expect("cannot create the session home");
        let mut command = Command::new("copilot");
        command
            .current_dir(&self.checkout)
            .env_clear()
            .envs(session_environment(env::vars_os(), &self.home, &user_home));
        command
    }

    /// Starts a Claude Code command in the scratch clone with this profile. The command gets no
    /// sign-in, and an address where no model answers, so a session ends after it has started.
    pub fn claude(&self) -> Command {
        let copilot = self.copilot();
        let mut command = Command::new("claude");
        command.current_dir(&self.checkout).env_clear();
        for (name, value) in copilot.get_envs() {
            if let Some(value) = value
                && !name.to_string_lossy().starts_with("COPILOT_")
            {
                command.env(name, value);
            }
        }
        command
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("ANTHROPIC_BASE_URL", "http://127.0.0.1:9")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("CLAUDE_CODE_MAX_RETRIES", "0")
            .env("DISABLE_AUTOUPDATER", "1");
        command
    }

    /// The home directory every session of this profile sees.
    pub fn user_home(&self) -> PathBuf {
        self.dir.join("home")
    }

    /// Runs one prompt-mode session in a trusted folder and returns its recorded events. Only the
    /// `tools` permission rules are granted. The transcript and events are saved in the run
    /// directory under `label`.
    pub fn session(
        &self,
        command: &mut Command,
        label: &str,
        prompt: &str,
        tools: &[&str],
    ) -> Vec<Value> {
        let state = self.home.join("session-state");
        let before: Vec<PathBuf> = fs::read_dir(&state)
            .map(|entries| {
                entries
                    .filter_map(|entry| Some(entry.ok()?.path()))
                    .collect()
            })
            .unwrap_or_default();
        let result = output(command.args(session_args(prompt, tools)));
        fs::write(self.dir.join(format!("{label}.txt")), &result.stdout)
            .expect("cannot save the transcript");
        let session = fs::read_dir(&state)
            .expect("the session wrote no state")
            .filter_map(|entry| Some(entry.ok()?.path()))
            .find(|path| !before.contains(path) && path.join("events.jsonl").is_file())
            .expect("no new session state");
        let events = fs::read_to_string(session.join("events.jsonl"))
            .expect("the session recorded no events");
        fs::write(self.dir.join(format!("{label}.events.jsonl")), &events)
            .expect("cannot save the events");
        events
            .lines()
            .map(|line| serde_json::from_str(line).expect("an event is not JSON"))
            .collect()
    }
}

/// The host variables a session may keep: the search path and platform basics that let
/// `copilot` start, and the one token variable the CLI reads to sign in.
const HOST_VARIABLES: [&str; 5] = ["PATH", "SystemRoot", "TEMP", "TMP", "COPILOT_GITHUB_TOKEN"];

/// The complete environment of a session command: the allowed host variables, then a profile
/// state directory, a home directory that is not the host's, and no automatic updates.
pub fn session_environment(
    host: impl IntoIterator<Item = (OsString, OsString)>,
    state: &Path,
    user_home: &Path,
) -> Vec<(OsString, OsString)> {
    let kept = host.into_iter().filter(|(name, _)| {
        HOST_VARIABLES
            .iter()
            .any(|allowed| name.eq_ignore_ascii_case(allowed))
    });
    kept.chain([
        ("COPILOT_HOME".into(), state.into()),
        ("COPILOT_AUTO_UPDATE".into(), "false".into()),
        ("HOME".into(), user_home.into()),
        ("USERPROFILE".into(), user_home.into()),
    ])
    .collect()
}

/// The arguments that run one prompt in a trusted folder with only the `tools` rules allowed.
pub fn session_args(prompt: &str, tools: &[&str]) -> Vec<String> {
    let mut args = vec!["--trust-folder".to_owned()];
    args.extend(tools.iter().map(|tool| format!("--allow-tool={tool}")));
    args.extend(["-p".to_owned(), prompt.to_owned()]);
    args
}

/// The text of the `LAUNCH:` line in `reply`, or an empty string when it has none.
pub fn launch_answer(reply: &str) -> &str {
    reply
        .lines()
        .find(|line| line.trim_start().starts_with("LAUNCH:"))
        .unwrap_or_default()
}

/// The agents in `agents` that `reply` does not name as `azure-double:<agent>`.
pub fn unlisted_agents<'a>(reply: &str, agents: &[&'a str]) -> Vec<&'a str> {
    agents
        .iter()
        .copied()
        .filter(|agent| !reply.contains(&format!("azure-double:{agent}")))
        .collect()
}

/// The events that contain `canary`.
pub fn leaked(events: &[Value], canary: &str) -> Vec<String> {
    events
        .iter()
        .map(Value::to_string)
        .filter(|event| event.contains(canary))
        .collect()
}

/// Joins the text of every assistant message in a session.
pub fn replies(events: &[Value]) -> String {
    events
        .iter()
        .filter(|event| event["type"] == "assistant.message")
        .filter_map(|event| event["data"]["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
