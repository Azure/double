//! Disposable Copilot profiles, scratch clones, and session-event helpers for the agent session
//! tests.

use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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

/// A Copilot profile and a scratch clone of `HEAD` that belong to one test run.
pub struct Profile {
    pub dir: PathBuf,
    pub home: PathBuf,
    pub checkout: PathBuf,
}

impl Profile {
    /// Clones `HEAD` and installs the plugin with the commands in `factory/README.md`.
    pub fn install(name: &str) -> Self {
        let dir = root()
            .join("target/agent-session-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("cannot create the run directory");
        let profile = Self {
            home: dir.join("copilot-home"),
            checkout: dir.join("checkout"),
            dir,
        };
        clone_head(&profile.checkout);
        let readme = fs::read_to_string(profile.checkout.join("factory/README.md"))
            .expect("missing factory/README.md in HEAD");
        let block = readme
            .split("```powershell\n")
            .nth(1)
            .and_then(|rest| rest.split("```").next())
            .expect("no PowerShell install example in factory/README.md");
        for line in block.lines().filter(|line| !line.trim().is_empty()) {
            let arguments: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(
                arguments.first(),
                Some(&"copilot"),
                "not a Copilot command: {line}"
            );
            output(profile.copilot().args(&arguments[1..]));
        }
        profile
    }

    /// Starts a Copilot command in the scratch clone with this profile.
    pub fn copilot(&self) -> Command {
        let mut command = Command::new("copilot");
        command
            .current_dir(&self.checkout)
            .env("COPILOT_HOME", &self.home)
            .env("COPILOT_AUTO_UPDATE", "false");
        command
    }

    /// Runs one prompt-mode session in a trusted folder and returns its recorded events. The
    /// transcript and events are saved in the run directory under `label`.
    pub fn session(&self, command: &mut Command, label: &str, prompt: &str) -> Vec<Value> {
        let state = self.home.join("session-state");
        let before: Vec<PathBuf> = fs::read_dir(&state)
            .map(|entries| {
                entries
                    .filter_map(|entry| Some(entry.ok()?.path()))
                    .collect()
            })
            .unwrap_or_default();
        let result = output(command.args(["--trust-folder", "--allow-all-tools", "-p", prompt]));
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

/// Joins the text of every assistant message in a session.
pub fn replies(events: &[Value]) -> String {
    events
        .iter()
        .filter(|event| event["type"] == "assistant.message")
        .filter_map(|event| event["data"]["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
