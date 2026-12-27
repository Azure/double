//! The hermetic run harness (`cargo xtask run`) and the container engine, driven as subprocesses.

use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use std::process::Command;

pub use factory_build_image::{output, podman};

use factory_build_image::Cargo;

/// The label that marks every engine resource a run owns.
const LABEL: &str = "org.azure.double.run";

fn xtask(cargo: &Cargo, args: &[&str]) -> Result<String, String> {
    output(
        cargo
            .harness()?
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
    /// The paths of the memory-backed scratch mounts the check gave each container, by name:
    /// the only mounts the inventory accepts.
    pub scratch: BTreeMap<String, Vec<String>>,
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
            scratch: BTreeMap::new(),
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
    /// or the run's shared loopback-only network namespace; only the product gets the scratch
    /// mounts [`Self::scratch`] records. It gets no added capabilities; only the check's address
    /// setup container adds one. The verdict is settled before cleanup, so cleanup stops each
    /// container after one second.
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
