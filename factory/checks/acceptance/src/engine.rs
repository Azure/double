//! The hermetic run harness (`cargo xtask run`) and the container engine, driven as subprocesses.

use std::collections::BTreeMap;
use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::toolchain::Cargo;

/// The label that marks every engine resource a run owns.
const LABEL: &str = "org.azure.double.run";

/// Runs a command and returns its trimmed standard output, or a description of the failure.
///
/// A remote engine client can fail to connect when many clients start at once. That failure
/// happens before any request is sent, so the command is tried again, up to five times.
pub fn output(command: &mut Command) -> Result<String, String> {
    logged(command, None)
}

/// Runs a command as [`output`] does, and when `log` is given, appends to it the command, its
/// standard output and error, and its exit status on each attempt.
pub fn logged(command: &mut Command, mut log: Option<&mut dyn Write>) -> Result<String, String> {
    let mut attempt = 1;
    loop {
        let out = command
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{command:?}: {e}"))?;
        if let Some(log) = log.as_mut() {
            let written = writeln!(log, "$ {command:?}")
                .and_then(|()| log.write_all(&out.stdout))
                .and_then(|()| log.write_all(&out.stderr))
                .and_then(|()| writeln!(log, "[{}]", out.status))
                .and_then(|()| log.flush());
            written.map_err(|e| format!("the provisioning log: {e}"))?;
        }
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if attempt == 5 || !stderr.contains("Cannot connect to Podman") {
            let status = out.status;
            return Err(format!(
                "{command:?} exited with {status}: {}",
                stderr.trim()
            ));
        }
        thread::sleep(Duration::from_secs(attempt));
        attempt += 1;
    }
}

/// Runs `podman` with the given arguments.
pub fn podman(args: &[&str]) -> Result<String, String> {
    output(Command::new("podman").args(args))
}

fn xtask(cargo: &Cargo, args: &[&str]) -> Result<String, String> {
    output(
        cargo
            .harness()
            .args(["xtask", "run"])
            .args(args)
            .args(["--runtime", "podman"]),
    )
}

/// An acceptance run recorded by the run harness, and the containers started in it.
pub struct Run {
    /// The harness's run ID.
    pub id: String,
    /// Every container name reserved for the run, in start order.
    pub started: Vec<String>,
    /// The container name of each role, the latest one when a role starts more than once.
    pub roles: BTreeMap<String, String>,
    /// The address setup container, the only one allowed an added capability, when the suite
    /// has addresses.
    pub setup: Option<String>,
    /// Where the harness's commands run.
    cargo: Cargo,
}

impl Run {
    /// Starts a harness run for the worktree that holds the current directory.
    pub fn start(cargo: &Cargo) -> Result<Self, String> {
        let id = xtask(cargo, &["start"])?;
        Ok(Self {
            id,
            started: Vec::new(),
            roles: BTreeMap::new(),
            setup: None,
            cargo: cargo.clone(),
        })
    }

    /// Creates a directory recorded in the run and returns its path.
    #[expect(
        clippy::disallowed_methods,
        reason = "tooling reads its configuration from its own command line and environment"
    )]
    pub fn directory(&self, role: &str) -> Result<PathBuf, String> {
        let name = xtask(&self.cargo, &["create", &self.id, "directory", role])?;
        let cwd = env::current_dir().map_err(|e| e.to_string())?;
        let root = cwd.ancestors().find(|p| p.join(".git").exists());
        let root = root.ok_or("the current directory is not in a worktree")?;
        Ok(root
            .join("target")
            .join("hermetic")
            .join(&self.id)
            .join(name))
    }

    /// Reserves a container and returns its `podman run` command, up to the image.
    ///
    /// The container gets no mounts, no host entries, no proxy settings, and either no network
    /// or the run's shared loopback-only network namespace. It gets no added capabilities; only
    /// the check's address setup container adds one. The verdict is settled before cleanup, so
    /// cleanup stops each container after one second.
    pub fn container(
        &mut self,
        role: &str,
        network: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<Command, String> {
        let name = xtask(&self.cargo, &["reserve", &self.id, "container", role])?;
        let mut command = Command::new("podman");
        command
            .args(["run", "--pull=never", "--no-hosts", "--http-proxy=false"])
            .args(["--stop-timeout", "1", "--network", network, "--label"])
            .arg(format!("{LABEL}={}", self.id))
            .args(["--name", &name]);
        for (key, value) in env {
            command.arg("--env").arg(format!("{key}={value}"));
        }
        self.roles.insert(role.to_owned(), name.clone());
        self.started.push(name);
        Ok(command)
    }

    /// Removes everything the harness recorded for the run.
    pub fn cleanup(&self) -> Result<String, String> {
        xtask(&self.cargo, &["cleanup", &self.id])
    }
}
