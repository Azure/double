//! Where a factory check's own cargo commands run: the acceptance check's run harness,
//! `cargo xtask run`, and pack validator, `cargo run -p factory-schemas`, and the `prompts`
//! check's `cargo xtask coverage`, `cargo xtask lint-content`, and the build-the-fake package
//! build, `cargo test --workspace --locked`. Every one of them builds product crates, so a check
//! runs them here in the pinned build image rather than with the host's cargo.
//!
//! They run in a build image, as the CI job that drives the engine from a container does. The
//! check provisions the image for this run with `xtask/ci/provision.sh`, the script the isolated
//! run uses, from a clone of the worktree's committed `HEAD`. It starts from the local image
//! [`TOOLCHAIN_IMAGE`] names, which already has the pinned toolchain, such as the dev container
//! image, after checking that the image starts from the layers of the base image the commit
//! pins and that its `rustc` reports the toolchain the commit pins. It provisions from that
//! image's ID, not its tag. It never pulls an image or downloads a tool: it installs the system
//! packages and the remote engine client from the image's own package repository, or from the
//! input cache, and fetches the locked crates from the configured source only. From an input
//! cache it also installs cargo-deny, the advisory database, and the portal's npm packages, which
//! the build-the-fake package build's workspace tests need. Each cargo
//! command then runs in a container of the provisioned image's ID as `dev`, mapped to the
//! engine's user, with no network, the committed Rust channel with no automatic toolchain
//! install, the worktree mounted read-only, the worktree's `target/hermetic` mounted
//! read-write, so the harness's run storage is the worktree's own, and a build cache volume.
//! Only the harness's containers get the engine's socket. A command that must write part of the
//! worktree or reach the network says so with an [`Access`]. [`Cargo::Host`] runs them with the
//! host's cargo instead.
//!
//! Each run writes a new provisioning log named after its run ID, with every provisioning
//! command and its output, the `rustc` probe and the target volume's creation included, the
//! toolchain image facts the check accepted, the engine socket, the worktree mounts, both
//! resolved cargo commands, and what cleanup removed. Read-only engine queries, the image
//! inspections, `podman info`, and the ownership checks, go to the log only as the facts they
//! establish, and each cleanup removal as one line. The check records each resource for cleanup before the
//! engine command that creates it runs, so a failure after the engine created it, writing the
//! log included, still removes it. That holds for the `rustc` probe and every cargo container
//! too: each gets a name of the run's, which the check reserves before it starts the container,
//! so one that the engine created but `--rm` didn't remove can't keep the image or the volume in
//! use.
//!
//! The check names its engine resources and checks their ownership as the run harness does,
//! with a run ID that no other client of the engine shares. Every resource, the cargo
//! containers too, carries the label [`LABEL`] with the run ID, so an operator can remove what
//! a killed check left behind, and the check removes only resources that carry it. It removes
//! the cargo containers, the `rustc` probe, the provisioning container, the image, the volume,
//! and the engine service it started when it returns, containers first.
//!
//! With [`SCOPE`] set to a reuse scope, such as a factory run's name, the check keeps one thing:
//! the build cache volume. It is named after the scope and a key of what its artifacts were
//! compiled with that Cargo doesn't check: the toolchain image's ID, the packages the provisioned
//! container has installed, the package source, and the worktree's path. Its label carries
//! `scope-<scope>` in place of a run ID. The next check of the scope mounts the same volume,
//! removes the artifacts of every crate whose source is a local folder, and reuses the rest: the
//! dependencies from a registry or a Git repository. A check that passes in the scope's volume,
//! the one that created it included, runs its commands again in an empty volume of its own, as
//! [`Build::fresh`] says, and that result decides. The image and every container stay the check's
//! own. A check that finds a running container with the volume mounted fails, because two checks at
//! different commits would run each other's test programs.

#[path = "../../../xtask/src/run/ownership.rs"]
mod ownership;

use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// Why a build image couldn't be provisioned or used. Its kind is decided where the error
/// happens, never from what the message says.
#[derive(Debug)]
pub enum Failure {
    /// This machine lacks what the build needs, such as a crate in the input cache, a local
    /// image, or a running engine. It judges nothing about the work being checked, even when the
    /// commit being checked is what locks the crate or pins the image.
    Environment(String),
    /// Anything else, which may be the work's own, such as a `Cargo.lock` that its manifests no
    /// longer match.
    Other(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Environment(message) | Self::Other(message)) = self;
        f.write_str(message)
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// The status with which `xtask/ci/provision.sh` ends when the input cache or the image lacks
/// what a step needs.
const UNAVAILABLE: i32 = 69;

/// Runs a command and returns its trimmed standard output, or a description of the failure.
///
/// A remote engine client can fail to connect when many clients start at once. That failure
/// happens before any request is sent, so the command is tried again, up to five times.
///
/// # Errors
///
/// The command's exit status and standard error when it fails, or why it couldn't start.
pub fn output(command: &mut Command) -> Result<String, String> {
    logged(command, None)
}

/// Runs a command as [`output`] does, and when `log` is given, appends to it the command, its
/// standard output and error, and its exit status on each attempt.
///
/// # Errors
///
/// As [`output`], or why the log couldn't be written.
pub fn logged(command: &mut Command, log: Option<&mut dyn Write>) -> Result<String, String> {
    run(command, log, None, None).map_err(|failure| failure.to_string())
}

/// Runs a command as [`logged`] does, with `input`, when given, on its standard input, which
/// each attempt writes again in full. It failed for want of something this machine provides
/// when it couldn't connect to the engine, or ended with the status `lacking`.
fn run(
    command: &mut Command,
    mut log: Option<&mut dyn Write>,
    lacking: Option<i32>,
    input: Option<&[u8]>,
) -> Result<String, Failure> {
    let mut attempt = 1;
    loop {
        let out = complete(command, input).map_err(|e| format!("{command:?}: {e}"))?;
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
        let unreachable = stderr.contains("Cannot connect to Podman");
        if attempt == 5 || !unreachable {
            let status = out.status;
            let message = format!("{command:?} exited with {status}: {}", stderr.trim());
            // Podman's own errors end with 125, so a command in a container that only prints
            // the engine's message isn't one.
            let environment = (unreachable && status.code() == Some(125))
                || (lacking.is_some() && status.code() == lacking);
            return Err(if environment {
                Failure::Environment(message)
            } else {
                Failure::Other(message)
            });
        }
        thread::sleep(Duration::from_secs(attempt));
        attempt += 1;
    }
}

/// Runs `command` to its end and collects its output, with `input` on its standard input, or
/// with none. A thread of its own writes the input while the output is read, so neither pipe
/// can fill and stall the other, and closes the input once it's written. A command that ends
/// before it reads all its input closes the pipe, and its exit status then says why, unless it
/// succeeded, which makes the unread input a failure.
fn complete(command: &mut Command, input: Option<&[u8]>) -> io::Result<Output> {
    let Some(input) = input else {
        return command.stdin(Stdio::null()).output();
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.map_or(Ok(()), |mut pipe| pipe.write_all(input)));
        let out = child.wait_with_output();
        let written = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the input writer panicked")));
        let out = out?;
        match written {
            Err(e) if out.status.success() => Err(e),
            _ => Ok(out),
        }
    })
}

/// Runs `podman` with the given arguments.
///
/// # Errors
///
/// As [`output`].
pub fn podman(args: &[&str]) -> Result<String, String> {
    output(Command::new("podman").args(args))
}

/// Where the engine's socket is mounted in the harness's containers.
const SOCKET: &str = "/run/podman/podman.sock";
/// Where the run's build cache is mounted in each container.
const TARGET: &str = "/cargo-target";
/// The environment of each container, as the CI job sets it.
const ENV: [&str; 6] = [
    "HOME=/home/dev",
    "PATH=/home/dev/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
    "CARGO_NET_OFFLINE=true",
    "CARGO_INCREMENTAL=0",
    "CARGO_PROFILE_DEV_DEBUG=0",
    "CARGO_TARGET_DIR=/cargo-target",
];
/// The variable that names the local image with the toolchain `rust-toolchain.toml` pins.
pub const TOOLCHAIN_IMAGE: &str = "DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE";
/// The label on every engine resource the check creates for its build image, set to the run ID,
/// or on a build cache volume that [`SCOPE`] keeps, to `scope-<scope>`.
pub const LABEL: &str = "org.azure.double.acceptance";
/// The variable that names a reuse scope. Checks with the same scope share one build cache
/// volume, which outlives them. Unset or empty, each check creates and removes its own.
pub const SCOPE: &str = "DOUBLE_BUILD_CACHE_SCOPE";

/// Where the check's cargo commands run.
#[derive(Clone, Debug)]
pub enum Cargo {
    /// The host's cargo.
    Host,
    /// A container of the provisioned build image.
    Image(Box<Image>),
}

/// A provisioned build image and how a container of it sees the worktree and the engine.
#[derive(Clone, Debug)]
pub struct Image {
    /// The ID of the provisioned image, which no later tag can move.
    id: String,
    /// The Rust channel the committed `rust-toolchain.toml` pins.
    channel: String,
    label: String,
    userns: String,
    workdir: String,
    /// The worktree's read-only mount and the harness's run storage.
    volumes: Vec<String>,
    /// The build cache volume.
    target: String,
    socket: String,
    /// Whether the harness's containers run without `SELinux` labelling.
    disable_selinux_labels: bool,
    /// The run ID, which names each cargo container.
    run: String,
    /// How many cargo container names the run has reserved, shared with [`Build`], which
    /// removes every one of them.
    issued: Arc<AtomicUsize>,
    /// The worktree's root as the engine's host sees it.
    root: PathBuf,
    /// Where a container sees the worktree's root.
    mount: String,
    /// Whether the build cache volume may still hold local crates' artifacts that an earlier
    /// check compiled, for the image's clone of the commit and for the worktree, in that order.
    stale: Arc<[AtomicBool; 2]>,
    /// The provisioning log, if the check opened one.
    log: Option<PathBuf>,
}

/// What a cargo command needs beyond the read-only worktree, the build cache, and no network.
#[derive(Clone, Debug, Default)]
pub struct Access {
    /// The worktree folders and files, relative to its root, that the command writes.
    pub writes: Vec<String>,
    /// Whether the command reaches the network.
    pub network: bool,
    /// Whether the command runs in the image's own clone of the worktree's committed `HEAD`,
    /// [`CLONE`], with no part of the worktree mounted, so it sees only what is committed and
    /// can't write the worktree. `writes` must then be empty.
    pub committed: bool,
}

/// Where a container of the provisioned image holds its clone of the worktree's committed
/// `HEAD`, owned by `dev`, which provisioning copied in.
pub const CLONE: &str = "/build";

/// The engine resources, engine service, and scratch directory the check created for its build
/// image, each removed when dropped.
///
/// A resource is removed only while it carries the run's label, and stays on the cleanup list
/// until it's removed or gone.
#[derive(Debug, Default)]
pub struct Build {
    id: String,
    log: Option<PathBuf>,
    resources: Vec<(&'static str, String)>,
    service: Option<Child>,
    scratch: Option<PathBuf>,
    /// Holds the engine service's socket when its path in `scratch` is too long to bind.
    socket_dir: Option<PathBuf>,
    /// How many cargo container names [`Image`] has reserved.
    cargo: Arc<AtomicUsize>,
    /// The owner, `scope-<scope>`, of the build cache volume the check keeps, when [`SCOPE`]
    /// names a scope.
    scope: Option<String>,
    /// Whether the check's commands mount the scope's build cache volume, which another check of
    /// the scope can write, so a result they give can depend on that check.
    shared: bool,
}

/// The name of the run `id`'s cargo container `n`.
fn cargo_container(id: &str, n: impl fmt::Display) -> String {
    ownership::resource_name(id, "container", &format!("acceptance-cargo-{n}"))
        .unwrap_or_else(|_| format!("double-{id}-acceptance-cargo-{n}"))
}

impl Build {
    /// The provisioning log, which the check keeps after it returns.
    #[must_use]
    pub fn log(&self) -> Option<&Path> {
        self.log.as_deref()
    }

    /// Where a check whose commands all passed with `cargo` runs them again before it passes, or
    /// nothing when that result stands. A check that mounted its scope's build cache volume runs
    /// them again in the same image with an empty volume of its own, which it removes when it
    /// returns, and that second result decides. That holds for the check that created the scope's
    /// volume too, because another check can mount that volume before the first cargo command
    /// runs. So no passing result depends on what another check compiled.
    ///
    /// # Errors
    ///
    /// Why the empty volume couldn't be created.
    pub fn fresh(&mut self, cargo: &Cargo) -> Result<Option<Cargo>, Failure> {
        let Cargo::Image(image) = cargo else {
            return Ok(None);
        };
        if !self.shared {
            return Ok(None);
        }
        let volume = self.own_volume()?;
        self.shared = false;
        let line = format!(
            "Build cache volume: the check passed with the scope's volume, so it runs again in \
             {volume}, which is empty, and that result decides"
        );
        let _ = writeln!(io::stderr(), "{line}");
        self.note(&line);
        let mut image = image.clone();
        image.target = format!("{volume}:{TARGET}");
        image.stale = Arc::default();
        Ok(Some(Cargo::Image(image)))
    }

    /// Creates an empty build cache volume that the check removes when it returns.
    fn own_volume(&mut self) -> Result<String, Failure> {
        let volume = ownership::resource_name(&self.id, "volume", "acceptance-target")?;
        self.track("volume", &volume);
        let label = format!("{LABEL}={}", self.id);
        self.step(&["volume", "create", "--label", &label, &volume])?;
        self.created("volume", &volume)?;
        Ok(volume)
    }

    /// Appends `bytes` to the provisioning log, if the check opened one. The log is opened for
    /// each append and never created again, so a log that is gone fails the append.
    fn append(&self, bytes: &[u8]) -> Result<(), String> {
        append(self.log.as_deref(), bytes)
    }

    /// Appends `line` to the provisioning log, if the check opened one, and reports on standard
    /// error when it can't.
    pub fn note(&self, line: &str) {
        if let Err(e) = self.append(format!("{line}\n").as_bytes()) {
            let _ = writeln!(io::stderr(), "{e}");
        }
    }

    /// Runs `podman` with `args`, and appends the command, its output, and its exit status to
    /// the provisioning log.
    fn step(&self, args: &[&str]) -> Result<String, Failure> {
        self.recorded(args, None, None)
    }

    /// Runs, as [`Self::step`] does, an `exec` of `xtask/ci/provision.sh`, whose status says
    /// whether the machine lacks what the script needs.
    fn script(&self, args: &[&str]) -> Result<String, Failure> {
        self.recorded(args, Some(UNAVAILABLE), None)
    }

    /// Runs, as [`Self::script`] does, a command that reads `input` on its standard input and
    /// ends with the same status when the machine lacks what it checks.
    fn fed(&self, args: &[&str], input: &[u8]) -> Result<String, Failure> {
        self.recorded(args, Some(UNAVAILABLE), Some(input))
    }

    fn recorded(
        &self,
        args: &[&str],
        lacking: Option<i32>,
        input: Option<&[u8]>,
    ) -> Result<String, Failure> {
        let mut record = Vec::new();
        let out = run(
            Command::new("podman").args(args),
            Some(&mut record),
            lacking,
            input,
        );
        let kept = self.append(&record);
        let out = out?;
        kept?;
        Ok(out)
    }

    /// Records the `kind` resource `name` for cleanup before the engine command that creates it
    /// runs. Cleanup takes a resource that doesn't exist as gone, and removes one only while it
    /// carries the run's label.
    fn track(&mut self, kind: &'static str, name: &str) {
        self.resources.push((kind, name.to_owned()));
    }

    /// Fails unless the `kind` resource `name` that the check just created carries the run's
    /// label.
    fn created(&self, kind: &'static str, name: &str) -> Result<(), String> {
        if ownership::owned("podman", LABEL, &self.id, kind, name)? {
            Ok(())
        } else {
            Err(format!("the created {kind} {name} is not found"))
        }
    }

    /// Removes the `kind` resource `name` if it carries the run's label, and says whether it did.
    /// The resource leaves the cleanup list only once it's removed or found gone, so cleanup
    /// tries again a removal that failed.
    fn remove(&mut self, kind: &'static str, name: &str) -> Result<bool, String> {
        let removed = if ownership::owned("podman", LABEL, &self.id, kind, name)? {
            let args = match kind {
                "container" => ["container", "rm", "--force", "--time", "0", name].to_vec(),
                "image" => ["image", "rm", "--no-prune", name].to_vec(),
                _ => [kind, "rm", name].to_vec(),
            };
            podman(&args)?;
            true
        } else {
            false
        };
        self.resources
            .retain(|(k, n)| (*k, n.as_str()) != (kind, name));
        Ok(removed)
    }
}

impl Drop for Build {
    /// Cleans up, and records in the provisioning log what it removed and what it couldn't.
    fn drop(&mut self) {
        if let Some(mut child) = self.service.take() {
            stop(&mut child);
            self.note(&format!(
                "cleanup: stopped the engine service {}",
                child.id()
            ));
        }
        // Newest first, containers before the rest, since an engine keeps an image or a volume
        // that a container still uses. Each resource is tried once. Every cargo container name
        // the run reserved is tried, since one the engine created may outlive its `--rm`.
        let cargo = (0..self.cargo.load(Ordering::SeqCst))
            .rev()
            .map(|n| ("container", cargo_container(&self.id, n)));
        let mut pending: Vec<_> = cargo.chain(self.resources.iter().rev().cloned()).collect();
        pending.sort_by_key(|(kind, _)| *kind != "container");
        for (kind, name) in pending {
            let line = match self.remove(kind, &name) {
                Ok(true) => format!("cleanup: removed the {kind} {name}"),
                Ok(false) => format!("cleanup: the {kind} {name} is gone"),
                Err(e) => {
                    let _ = writeln!(io::stderr(), "cleanup: {e}");
                    format!("cleanup: failed: {e}")
                }
            };
            self.note(&line);
        }
        for dir in [self.socket_dir.take(), self.scratch.take()]
            .into_iter()
            .flatten()
        {
            let line = match fs::remove_dir_all(&dir) {
                Ok(()) => format!("cleanup: removed the scratch folder {}", dir.display()),
                Err(e) => {
                    let _ = writeln!(io::stderr(), "cleanup: {}: {e}", dir.display());
                    format!("cleanup: failed: {}: {e}", dir.display())
                }
            };
            self.note(&line);
        }
    }
}

/// Stops the engine service: a signal to end, then a kill if it doesn't within five seconds.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status();
        for _ in 0..50 {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The capabilities no container but the acceptance check's address setup container may hold.
///
/// Podman's default set has neither, so this names the two that reach network and mount
/// configuration rather than listing the defaults, which an engine's configuration can change.
pub const DENIED: [&str; 2] = ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"];

/// The engine options that drop each capability the acceptance inventory denies, so a container
/// the check starts holds none of them even when the engine's default set does.
fn dropped<'a>() -> impl Iterator<Item = &'a str> {
    DENIED.iter().flat_map(|cap| ["--cap-drop", *cap])
}

impl Cargo {
    /// A `cargo` command that runs in the check's working directory without the engine.
    ///
    /// # Errors
    ///
    /// As [`Self::with`].
    pub fn command(&self) -> Result<Command, String> {
        self.cargo(false, &Access::default())
    }

    /// A `cargo` command for the run harness, which drives the engine.
    ///
    /// # Errors
    ///
    /// As [`Self::with`].
    pub fn harness(&self) -> Result<Command, String> {
        self.cargo(true, &Access::default())
    }

    /// A `cargo` command, without the engine, that also has `access`: it writes the worktree
    /// folders and files that it names, and reaches the network when it asks to.
    ///
    /// # Errors
    ///
    /// When the check reuses a build cache volume and the local crates' artifacts couldn't be
    /// removed from it for the checkout the command builds.
    pub fn with(&self, access: &Access) -> Result<Command, String> {
        self.cargo(false, access)
    }

    fn cargo(&self, engine: bool, access: &Access) -> Result<Command, String> {
        let Self::Image(image) = self else {
            return Ok(Command::new("cargo"));
        };
        image.forget_local(access.committed)?;
        Ok(image.command(engine, &image.reserve(), access))
    }

    /// The cargo command with `engine` as [`Self::harness`] or [`Self::command`] gives it, with
    /// the container name a placeholder, for the log; it reserves no name.
    #[must_use]
    pub fn shown(&self, engine: bool) -> Command {
        match self {
            Self::Host => Command::new("cargo"),
            Self::Image(image) => image.command(
                engine,
                &cargo_container(&image.run, "<n>"),
                &Access::default(),
            ),
        }
    }
}

impl Image {
    /// The name of the run's next cargo container. It is reserved before the container exists,
    /// so cleanup removes it whatever happens once the engine creates it.
    fn reserve(&self) -> String {
        cargo_container(&self.run, self.issued.fetch_add(1, Ordering::SeqCst))
    }

    /// Removes the local crates' artifacts from a build cache volume the check reuses, before the
    /// first command that builds the clone of the commit, when `committed`, or the worktree. A
    /// local crate is one whose source is a folder: every workspace crate, and every path
    /// dependency, in the workspace or not. `cargo metadata` lists them and `cargo clean` removes
    /// them, each in a container that works where that command will, so the command compiles every
    /// local crate from the source it has and reuses only the dependencies from a registry or a
    /// Git repository. Cargo decides by file times whether a local crate is current, and a source
    /// file can be older than an artifact an earlier check built from other source, so the check
    /// doesn't leave that decision to Cargo. Another dependency's artifact is named for its
    /// version and its checksum or commit, which the lock file fixes.
    ///
    /// A clean that fails leaves the checkout marked, so every later command for it fails the
    /// same way and none builds with what the volume holds.
    fn forget_local(&self, committed: bool) -> Result<(), String> {
        let stale = &self.stale[usize::from(!committed)];
        if !stale.load(Ordering::SeqCst) {
            return Ok(());
        }
        let place = if committed { "commit" } else { "worktree" };
        self.clean_local(committed).map_err(|e| {
            format!("the reused build cache's local artifacts weren't removed for the {place}, so nothing builds it: {e}")
        })?;
        stale.store(false, Ordering::SeqCst);
        let line = format!(
            "Build cache volume: removed the local crates' artifacts for the {place}, so this \
             check compiles them from its own source"
        );
        let _ = writeln!(io::stderr(), "{line}");
        if let Err(e) = append(self.log.as_deref(), format!("{line}\n").as_bytes()) {
            let _ = writeln!(io::stderr(), "{e}");
        }
        Ok(())
    }

    /// Runs the two commands of [`Self::forget_local`]. The log gets the first one without its
    /// output, which describes every dependency. The clean covers the `dev` profile for the
    /// image's own target, which is what every command of the checks builds.
    fn clean_local(&self, committed: bool) -> Result<(), String> {
        let access = Access {
            committed,
            ..Access::default()
        };
        let mut list = self.command(false, &self.reserve(), &access);
        list.args(["metadata", "--format-version", "1", "--locked"]);
        append(self.log.as_deref(), format!("$ {list:?}\n").as_bytes())?;
        let local = local(&output(&mut list)?)?;
        let mut clean = self.command(false, &self.reserve(), &access);
        clean.args(["clean", "--locked"]);
        for name in &local {
            clean.args(["--package", name]);
        }
        let mut record = Vec::new();
        let out = logged(&mut clean, Some(&mut record));
        let kept = append(self.log.as_deref(), &record);
        out?;
        kept
    }

    /// A `cargo` command in a container `name` of the image, with `access`.
    fn command(&self, engine: bool, name: &str, access: &Access) -> Command {
        let mut command = Command::new("podman");
        command
            .args(["run", "--rm", "--interactive", "--pull=never"])
            .args(["--name", name, "--label", &self.label]);
        if !access.network {
            command.args(["--network", "none"]);
        }
        command
            .args(["--user", "dev", "--userns", &self.userns])
            .args([
                "--workdir",
                if access.committed {
                    CLONE
                } else {
                    &self.workdir
                },
            ])
            .args(dropped());
        if !access.committed {
            for volume in &self.volumes {
                command.args(["--volume", volume]);
            }
        }
        command.args(["--volume", &self.target]);
        debug_assert!(!access.committed || access.writes.is_empty());
        for folder in &access.writes {
            let folder = folder.trim_matches('/');
            let host = folder
                .split('/')
                .fold(self.root.clone(), |dir, part| dir.join(part));
            command
                .arg("--volume")
                .arg(format!("{}:{}/{folder}", host.display(), self.mount));
        }
        if engine {
            // An enforcing SELinux host denies a labelled container the socket. Only a caller
            // that asks for it turns the labelling off.
            if self.disable_selinux_labels {
                command.args(["--security-opt", "label=disable"]);
            }
            command
                .arg("--volume")
                .arg(format!("{}:{SOCKET}", self.socket))
                .arg("--env")
                .arg(format!("CONTAINER_HOST=unix://{SOCKET}"));
        }
        for var in ENV {
            command.args(["--env", var]);
        }
        // The worktree's own rust-toolchain.toml may be uncommitted, so the committed channel
        // decides, and rustup installs nothing.
        command
            .arg("--env")
            .arg(format!("RUSTUP_TOOLCHAIN={}", self.channel))
            .args(["--env", "RUSTUP_AUTO_INSTALL=0"]);
        command.args([&self.id, "cargo"]);
        command
    }
}

/// The names of the packages in `metadata`, what `cargo metadata` printed, whose source is a local
/// folder. Cargo gives every other package the registry or repository it comes from.
fn local(metadata: &str) -> Result<BTreeSet<String>, String> {
    let metadata: Value =
        serde_json::from_str(metadata).map_err(|e| format!("`cargo metadata`: {e}"))?;
    let local: BTreeSet<String> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|package| package["source"].is_null())
        .filter_map(|package| package["name"].as_str().map(str::to_owned))
        .collect();
    if local.is_empty() {
        return Err("`cargo metadata` lists no local package".to_owned());
    }
    Ok(local)
}

/// The worktree the check runs in, as the engine's host sees it.
struct Worktree {
    /// The worktree's root.
    root: PathBuf,
    /// The check's working directory, relative to the root.
    relative: PathBuf,
    /// The harness's run storage, `target/hermetic`, checked to be the worktree's own.
    hermetic: PathBuf,
}

/// Provisions the build image for the worktree that holds `dir`, where cargo commands run.
///
/// It gives the [`Cargo`] that runs each command in the image, and the [`Build`] that holds what
/// the check created for it. Everything the check needs from the machine is checked before the
/// first engine command. The provisioning log, a new `provision-<run ID>.log`, goes to the
/// folder `kept`, or, without one, to the worktree's `target/acceptance/<run ID>/`.
///
/// # Errors
///
/// [`Failure::Environment`] for what the machine lacks, or [`Failure::Other`] for why
/// provisioning or an engine command failed.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment; a Unix \
              socket path must stay short, so the engine service's socket lives in the system's \
              temporary directory, as the CI job's does"
)]
pub fn build_image(
    dir: &Path,
    kept: Option<&Path>,
    disable_selinux_labels: bool,
) -> Result<(Cargo, Build), Failure> {
    let cwd = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let root = cwd.ancestors().find(|p| p.join(".git").exists());
    let root = root.ok_or_else(|| format!("{} is not in a worktree", dir.display()))?;
    let toolchain = env::var(TOOLCHAIN_IMAGE)
        .ok()
        .filter(|image| !image.is_empty())
        .ok_or_else(|| {
            Failure::Environment(format!(
                "the build image needs {TOOLCHAIN_IMAGE} to name a local image with the Rust \
                 toolchain rust-toolchain.toml pins, such as the dev container image built from \
                 .devcontainer/Containerfile; the check downloads no toolchain"
            ))
        })?;
    let sources = Sources::new(
        env::var_os("DOUBLE_INPUT_CACHE").as_deref(),
        env::var_os("DOUBLE_CARGO_CONFIG"),
    )
    .map_err(|why| Failure::Environment(format!("cannot use the package source: {why}")))?;
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let worktree = Worktree {
        root: host(&canonical),
        relative: cwd
            .strip_prefix(root)
            .map_err(|e| format!("{}: {e}", cwd.display()))?
            .to_owned(),
        hermetic: host(&ownership::storage(&canonical, true)?),
    };
    let id = ownership::run_id(&canonical);
    let _ = writeln!(io::stderr(), "Build image run ID: {id}");
    let mut build = Build::default();
    build.id = id;
    build.scope = scope(env::var(SCOPE).ok().filter(|name| !name.is_empty()))?;
    let scratch = env::temp_dir().join(format!("double-acceptance-{}", build.id));
    private_dir(&scratch)?;
    build.scratch = Some(scratch.clone());
    // Each run writes a new log of its own, so no run, nor a replay beside it, overwrites another's.
    let name = format!("provision-{}.log", build.id);
    let log = match kept {
        Some(dir) => dir.join(name),
        None => canonical
            .join("target/acceptance")
            .join(&build.id)
            .join(name),
    };
    let dir = log.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(&log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let _ = writeln!(io::stderr(), "Provisioning log: {}", host(&log).display());
    build.log = Some(host(&log));
    let cargo = image(
        &worktree,
        &scratch,
        &toolchain,
        &sources,
        disable_selinux_labels,
        &mut build,
    )?;
    Ok((cargo, build))
}

/// `path` without the `\\?\` prefix that canonical Windows drive paths carry, which other
/// programs don't read.
fn host(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(local) if !local.starts_with(r"UNC\") => PathBuf::from(local),
        _ => path.to_owned(),
    }
}

/// The owner of the build cache volume that the reuse scope `name` keeps, after checking that
/// the name can be part of a volume's name.
fn scope(name: Option<String>) -> Result<Option<String>, String> {
    let Some(name) = name else { return Ok(None) };
    ownership::resource_name("", "volume", &name)
        .map_err(|rule| format!("{SCOPE} names a reuse scope, and {name:?} can't: {rule}"))?;
    Ok(Some(format!("scope-{name}")))
}

#[cfg(unix)]
fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(not(unix))]
fn private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Provisions the build image for `worktree`, and finds or starts the engine service the
/// harness's containers reach. `scratch` is a private directory the check removes.
fn image(
    worktree: &Worktree,
    scratch: &Path,
    toolchain: &str,
    sources: &Sources,
    disable_selinux_labels: bool,
    build: &mut Build,
) -> Result<Cargo, Failure> {
    let mount = mount(&worktree.root)?;
    let mut workdir = mount.clone();
    for part in worktree.relative.components() {
        workdir.push('/');
        workdir.push_str(&part.as_os_str().to_string_lossy());
    }
    // The engine's socket is settled first, so an engine the harness can't reach fails the
    // check before it provisions anything.
    let (socket, which) = socket(scratch, build)?;
    let labelling = if disable_selinux_labels {
        ", which run without SELinux labelling"
    } else {
        ""
    };
    let line = format!(
        "Engine socket: {socket}, {which}, mounted only in the run harness's containers{labelling}"
    );
    let _ = writeln!(io::stderr(), "{line}");
    build.note(&line);
    let Provisioned {
        id,
        channel,
        user,
        compiled,
    } = provision(&worktree.root, scratch, toolchain, sources, build)?;
    let label = format!("{LABEL}={}", build.id);
    let (volume, reused) = if let (Some(scope), Some(compiled)) = (build.scope.clone(), compiled) {
        build.shared = true;
        kept_volume(&scope, &compiled, build)?
    } else {
        (build.own_volume()?, false)
    };
    for line in [
        format!(
            "Worktree mount: {} at {mount}, read-only",
            worktree.root.display()
        ),
        format!(
            "Run storage mount: {} at {mount}/target/hermetic",
            worktree.hermetic.display()
        ),
    ] {
        let _ = writeln!(io::stderr(), "{line}");
        build.note(&line);
    }
    Ok(Cargo::Image(Box::new(Image {
        id,
        channel,
        label,
        userns: format!("keep-id:uid={},gid={}", user.0, user.1),
        workdir,
        volumes: vec![
            format!("{}:{mount}:ro", worktree.root.display()),
            format!("{}:{mount}/target/hermetic", worktree.hermetic.display()),
        ],
        target: format!("{volume}:{TARGET}"),
        socket,
        disable_selinux_labels,
        run: build.id.clone(),
        issued: Arc::clone(&build.cargo),
        root: worktree.root.clone(),
        mount,
        stale: Arc::new([AtomicBool::new(reused), AtomicBool::new(reused)]),
        log: build.log.clone(),
    })))
}

/// Appends `bytes` to the provisioning log `log`, if the check opened one. The log is opened for
/// each append and never created again, so a log that is gone fails the append.
fn append(log: Option<&Path>, bytes: &[u8]) -> Result<(), String> {
    let Some(log) = log else { return Ok(()) };
    fs::OpenOptions::new()
        .append(true)
        .open(log)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("the provisioning log {}: {e}", log.display()))
}

/// The build cache volume that the checks of the reuse scope `scope` keep for artifacts compiled
/// with what `compiled` names, created when the engine has none, and whether the engine had it.
/// The check doesn't record it for cleanup, so it stays when the check returns. A volume of that
/// name whose label names another owner fails the check. So does a running container that mounts
/// the volume: Cargo gives a test program the same file name at every commit, so a check at
/// another commit would replace the programs this check is about to run.
fn kept_volume(scope: &str, compiled: &str, build: &Build) -> Result<(String, bool), Failure> {
    let volume = ownership::resource_name(scope, "volume", &format!("target-{compiled}"))?;
    let kept = ownership::owned("podman", LABEL, scope, "volume", &volume)?;
    if kept {
        let filter = format!("volume={volume}");
        let users = podman(&["ps", "--filter", &filter, "--format", "{{.Names}}"])?;
        if !users.is_empty() {
            return Err(format!(
                "the build cache volume {volume} is in use by {}: run one check of a reuse scope \
                 at a time, or unset {SCOPE}",
                users.split_whitespace().collect::<Vec<_>>().join(", ")
            )
            .into());
        }
    } else {
        let label = format!("{LABEL}={scope}");
        build.step(&["volume", "create", "--label", &label, &volume])?;
        if !ownership::owned("podman", LABEL, scope, "volume", &volume)? {
            return Err(format!("the created volume {volume} is not found").into());
        }
    }
    let line = format!(
        "Build cache volume: {volume}, {} for the reuse scope {}, and kept when the check returns",
        if kept { "reused" } else { "created" },
        scope.strip_prefix("scope-").unwrap_or(scope)
    );
    let _ = writeln!(io::stderr(), "{line}");
    build.note(&line);
    Ok((volume, kept))
}

/// The commit or tree `rev` names in the repository at `dir`.
fn revision(dir: &Path, rev: &str) -> Result<String, String> {
    output(
        Command::new("git")
            .current_dir(dir)
            .args(["rev-parse", rev]),
    )
}

/// Where provisioning gets its packages, as the isolated run takes them: the input cache that
/// `DOUBLE_INPUT_CACHE` names, mounted read-only at `/input-cache`, or the Cargo settings file
/// that `DOUBLE_CARGO_CONFIG` names, read once and copied in as the `dev` user's, so
/// `cargo fetch` reads the machine's configured package source. One of them is required, and
/// the settings must replace crates.io with a source they define, so no crate comes from a
/// registry the machine didn't configure.
#[derive(Debug, Default)]
struct Sources {
    cache: Option<String>,
    /// The settings file's text, as the check read it before provisioning.
    config: Option<Vec<u8>>,
}

impl Sources {
    fn new(cache: Option<&OsStr>, config: Option<OsString>) -> Result<Self, String> {
        let Some(cache) = cache else {
            let config = PathBuf::from(config.ok_or(
                "the build image fetches the locked crates only from a configured source: set \
                 DOUBLE_CARGO_CONFIG to a Cargo settings file that names it, or \
                 DOUBLE_INPUT_CACHE to a filled input cache",
            )?);
            let text = fs::read(&config).map_err(|e| format!("{}: {e}", config.display()))?;
            let text = canonical(&text).map_err(|why| format!("{}: {why}", config.display()))?;
            return Ok(Self {
                cache: None,
                config: Some(text),
            });
        };
        if config.is_some() {
            return Err("set DOUBLE_INPUT_CACHE or DOUBLE_CARGO_CONFIG, not both".to_owned());
        }
        let path = cache
            .to_str()
            .filter(|path| Path::new(path).has_root())
            .ok_or_else(|| {
                format!(
                    "DOUBLE_INPUT_CACHE names a directory by its full path on the engine's \
                     host, not {}",
                    cache.display()
                )
            })?;
        Ok(Self {
            cache: Some(format!("{path}:/input-cache:ro")),
            config: None,
        })
    }

    /// What the provisioned packages depend on: the cache's mount or the settings' text.
    fn key(&self) -> Vec<u8> {
        match (&self.cache, &self.config) {
            (Some(cache), _) => cache.clone().into_bytes(),
            (None, Some(config)) => config.clone(),
            (None, None) => Vec::new(),
        }
    }
}

/// The tables a Cargo settings file for `--build-image` may set: those that choose where and how
/// `cargo fetch` gets the locked crates. Provisioning removes the file after the fetch, and the
/// cargo commands run with the settings CI uses, so any other table would be read and discarded.
const FETCH_TABLES: [&str; 5] = ["source", "registries", "registry", "http", "net"];

/// The schemes of the one source kind whose fetched crates survive into the build image: a sparse
/// registry, whose cache provisioning links under crates.io's name before it removes the settings.
const SPARSE: [&str; 2] = ["sparse+http://", "sparse+https://"];

/// The Cargo settings `text` in the canonical form the check copies into the image, after
/// checking that they replace crates.io, through `[source.crates-io] replace-with`, with a sparse
/// registry they define, replace no other source, and set only the tables in `FETCH_TABLES`. A
/// directory, local-registry, git, or git-index registry source is refused: provisioning removes
/// the settings after `cargo fetch`, and only a sparse registry's crates stay usable offline under
/// crates.io's name. The check is the one reader of the settings' TOML: it accepts any form TOML
/// allows, quoted keys, dotted keys, and inline tables included, and writes the whole document
/// back with bare keys where TOML allows them, standard tables, and no multi-line strings, the
/// only form `provision.sh crates` reads.
fn canonical(text: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(text).map_err(|e| format!("it isn't text: {e}"))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("it isn't Cargo settings: {e}"))?;
    if let Some((key, _)) = table
        .iter()
        .find(|(key, value)| !FETCH_TABLES.contains(&key.as_str()) || !value.is_table())
    {
        return Err(format!(
            "it sets `{key}`, which the build image's cargo commands don't read: the file may \
             only choose where cargo fetch gets the locked crates, with {}",
            FETCH_TABLES.map(|table| format!("[{table}]")).join(", ")
        ));
    }
    let sources = table.get("source").and_then(toml::Value::as_table);
    let keeps = "so cargo would fetch from crates.io; --build-image fetches the locked crates only \
                 from the source that `[source.crates-io] replace-with` names and the file defines";
    let name = sources
        .and_then(|sources| sources.get("crates-io"))
        .and_then(|crates_io| crates_io.get("replace-with"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("it doesn't replace crates.io, {keeps}"))?;
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "it replaces crates.io with the source {name:?}, whose name isn't a bare TOML key"
        ));
    }
    if let Some(other) = sources.into_iter().flatten().find_map(|(source, value)| {
        (source != "crates-io" && value.get("replace-with").is_some()).then_some(source)
    }) {
        return Err(format!(
            "it replaces the source {other}, but provisioning keeps only the replacement of \
             crates.io"
        ));
    }
    let source = sources
        .and_then(|sources| sources.get(name))
        .and_then(toml::Value::as_table)
        .filter(|_| name != "crates-io");
    let located = |key: &str| {
        source
            .and_then(|source| source.get(key))
            .and_then(toml::Value::as_str)
            .is_some_and(|location| !location.is_empty())
    };
    if !["registry", "directory", "local-registry", "git"]
        .iter()
        .any(|key| located(key))
    {
        return Err(format!(
            "it replaces crates.io with the source {name}, which it doesn't define, {keeps}"
        ));
    }
    let sparse = source
        .and_then(|source| source.get("registry"))
        .and_then(toml::Value::as_str)
        .is_some_and(|url| {
            SPARSE
                .iter()
                .any(|scheme| url.len() > scheme.len() && url.starts_with(scheme))
        });
    if !sparse
        || ["directory", "local-registry", "git"]
            .iter()
            .any(|key| located(key))
    {
        return Err(format!(
            "it replaces crates.io with the source {name}, which isn't a sparse registry \
             (`registry = \"sparse+https://...\"`): provisioning removes the settings after \
             cargo fetch, and only a sparse registry's crates stay usable offline in the build \
             image; for vendored crates, set DOUBLE_INPUT_CACHE to an input cache filled with \
             cargo xtask input-cache instead"
        ));
    }
    let written = toml::to_string(&table).map_err(|e| format!("it can't be rewritten: {e}"))?;
    if written.contains("\"\"\"") || written.contains("'''") {
        return Err("it holds a string with a line break".to_owned());
    }
    Ok(written.into_bytes())
}

/// A clone of the worktree's `HEAD` in `scratch`, with its commit and tree.
fn checkout(root: &Path, scratch: &Path) -> Result<(PathBuf, String, String), String> {
    let checkout = scratch.join("checkout");
    output(
        Command::new("git")
            .args([
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.eol=lf",
                "clone",
                "--quiet",
                "--no-local",
            ])
            .args(["--depth", "1", "--no-tags"])
            .arg(root)
            .arg(&checkout),
    )?;
    let commit = revision(&checkout, "HEAD")?;
    let tree = revision(&checkout, "HEAD^{tree}")?;
    if commit != revision(root, "HEAD")? {
        return Err(format!(
            "the clone of {} is not at its HEAD",
            root.display()
        ));
    }
    Ok((checkout, commit, tree))
}

/// The engine's description of the local image `image`, which the check never pulls.
fn inspect(image: &str) -> Option<Value> {
    let text = podman(&["image", "inspect", image]).ok()?;
    serde_json::from_str::<Value>(&text).ok()?.get(0).cloned()
}

/// The IDs of the layers of the image `data` describes, from its base up.
fn layers(data: &Value) -> Vec<String> {
    data["RootFS"]["Layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|layer| layer.as_str().map(str::to_owned))
        .collect()
}

/// The ID of the local `toolchain` image and the pinned channel, after checking from facts the engine reports that it
/// has the base image and Rust toolchain that the clone at `checkout`, of `commit`, pins: the
/// pinned base image's layers begin its layers, and its `rustc`, run without a network as `dev`
/// with the pinned channel, reports the pinned version. The check reads no label to decide,
/// because any image can carry one. The `rustc` container carries the run's label, and `build`
/// records it for cleanup before it starts. The provisioning log records the probe's command,
/// output, and exit status, and a line for each fact the check read.
/// With an input cache in `sources`, it first runs [`preflight`] in the image,
/// so a cache that lacks a committed input stops the check before the probe.
fn toolchain_image(
    toolchain: &str,
    checkout: &Path,
    commit: &str,
    sources: &Sources,
    build: &mut Build,
) -> Result<(String, String), Failure> {
    let id = build.id.clone();
    let rebuild = "build it from .devcontainer/Containerfile with the arguments \
                   xtask/ci/build-args.sh prints";
    let data = inspect(toolchain).ok_or_else(|| {
        Failure::Environment(format!(
            "the image {toolchain} that {TOOLCHAIN_IMAGE} names isn't on this machine, and the \
             check pulls none: {rebuild}"
        ))
    })?;
    let read = |file: &str| {
        fs::read_to_string(checkout.join(file)).map_err(|e| format!("{commit}:{file}: {e}"))
    };
    let pinned: toml::Table = toml::from_str(&read("rust-toolchain.toml")?)
        .map_err(|e| format!("{commit}:rust-toolchain.toml: {e}"))?;
    let channel = pinned["toolchain"]["channel"]
        .as_str()
        .ok_or_else(|| format!("{commit}:rust-toolchain.toml names no channel"))?
        .to_owned();
    let base = read("xtask/ci/azure-linux-image")?.trim().to_owned();
    let base_layers = inspect(&base).map(|data| layers(&data)).ok_or_else(|| {
        Failure::Environment(format!(
            "the base image {base} that commit {commit} pins isn't on this machine, and the \
             check pulls none: pull it, then {rebuild}"
        ))
    })?;
    if base_layers.is_empty() || !layers(&data).starts_with(&base_layers) {
        return Err(Failure::Environment(format!(
            "the image {toolchain} isn't built on the base image {base} that commit {commit} \
             pins, because its layers don't begin with that image's: {rebuild}"
        )));
    }
    let image = data["Id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("the engine reports no ID for {toolchain}"))?;
    if let Some(cache) = sources.cache.as_deref() {
        preflight(&image, cache, checkout, commit, build)?;
    }
    let name = ownership::resource_name(&id, "container", "acceptance-rustc")?;
    let label = format!("{LABEL}={id}");
    let rustup = format!("RUSTUP_TOOLCHAIN={channel}");
    let mut run = vec![
        "run",
        "--pull=never",
        "--rm",
        "--network=none",
        "--name",
        &name,
        "--label",
        &label,
        "--user",
        "dev",
    ];
    run.extend(dropped());
    for var in [ENV[0], ENV[1], &rustup, "RUSTUP_AUTO_INSTALL=0"] {
        run.extend(["--env", var]);
    }
    run.extend([image.as_str(), "rustc", "--version"]);
    build.note(&format!(
        "Toolchain image: {toolchain} is {image}, whose layers begin with the {} layers of the \
         base image {base} that commit {commit} pins",
        base_layers.len()
    ));
    build.track("container", &name);
    let version = build.step(&run).map_err(|e| {
        Failure::Environment(format!(
            "the image {toolchain} can't run the Rust toolchain {channel} that commit {commit} \
             pins: {e}"
        ))
    })?;
    if version.split_whitespace().nth(1) != Some(channel.as_str()) {
        return Err(Failure::Environment(format!(
            "the image {toolchain} runs {version}, and commit {commit} pins Rust {channel}: \
             {rebuild}"
        )));
    }
    build.note(&format!(
        "Toolchain: {version}, the Rust {channel} that commit {commit} pins"
    ));
    Ok((image, channel))
}

/// The input cache preflight's script, which `bash -s` reads on its standard input in a container
/// whose working folder is the cache. It first copies the rest of its input, the fields that
/// [`preflight_input`] gives, to a file and reads each field from there, so bash never reads a
/// field as script. It sources the committed `provision.sh`, so the system package key comes from
/// the committed scripts and image pin and the engine's machine, with `PORTAL=true` and no
/// `CI_TASK`, as the system step runs from a cache. It checks only that each file is in the
/// cache: the system package list under that key, each package the list names, the remote engine
/// client included, and the archive of each locked crate. The provisioning steps check each
/// file's content. It names every missing item with the message and status of `provision.sh`'s
/// `missing`, after a line of its own that keeps the names off the line of the failed command.
/// It passes when the committed script lacks a function it calls, so provisioning checks the
/// cache as before.
const PREFLIGHT: &str = r#"{
set -euo pipefail
input=$(mktemp -d)
trap 'rm -rf "$input"' EXIT
cat > "$input/fields"
exec 3< "$input/fields"
for file in provision.sh prepare.sh azure-linux-image; do
    IFS= read -r -d '' -u 3 text
    printf '%s' "$text" > "$input/$file"
done
PORTAL=true
unset CI_TASK
source "$input/provision.sh"
cache=$PWD
if ! declare -F missing system_key held_system_keys > /dev/null; then
    exit 0
fi
status=0
preflight_report() {
    ((status != 0)) || echo "Before provisioning, the check found gaps in the input cache on the engine's host:" >&2
    (missing "$@") || status=$?
}
preflight_gaps() {
    local part=$1 text
    shift
    (($# > 0)) || return 0
    text=$(printf '%s, ' "$@")
    preflight_report "${text%, }" "$part"
}
gaps=()
key=$(system_key)
if [[ -f $cache/system/$key ]]; then
    while read -r sum file; do
        [[ $file != *.rpm || $file == */* || $file == .* ]] && continue
        [[ -f $cache/sha256/$sum ]] || gaps+=("system package $file")
    done < "$cache/system/$key"
    preflight_gaps system ${gaps[@]+"${gaps[@]}"}
else
    preflight_report "the system packages of this image under key $key. The cache holds: $(held_system_keys)" system
fi
gaps=()
while IFS= read -r -d '' -u 3 name && IFS= read -r -d '' -u 3 version \
    && IFS= read -r -d '' -u 3 sum; do
    [[ -f $cache/sha256/$sum ]] || gaps+=("crate $name $version")
done
preflight_gaps crates ${gaps[@]+"${gaps[@]}"}
exit "$status"
}
"#;

/// Runs the input cache preflight, [`PREFLIGHT`], in a container of the toolchain image `image`
/// with no network, the input cache mounted read-only from `cache` as its only mount, and the
/// input [`preflight_input`] reads from the clone at `checkout`, of `commit`, on its standard
/// input, so no committed input reaches its arguments, whatever its size. The container runs as
/// root, as the system step that first reads the cache does, carries the run's label, and removes
/// itself, and `build` records it for cleanup before it starts. The provisioning log records its
/// command, output, and exit status. It fails as [`Failure::Environment`] when the cache lacks an
/// input.
fn preflight(
    image: &str,
    cache: &str,
    checkout: &Path,
    commit: &str,
    build: &mut Build,
) -> Result<(), Failure> {
    let Some(input) = preflight_input(checkout, commit)? else {
        return Ok(());
    };
    let name = ownership::resource_name(&build.id, "container", "acceptance-preflight")?;
    let label = format!("{LABEL}={}", build.id);
    let mut run = vec![
        "run",
        "--pull=never",
        "--rm",
        "--network=none",
        "--interactive",
        "--name",
        &name,
        "--label",
        &label,
        "--user",
        "root",
    ];
    run.extend(dropped());
    run.extend([
        "--volume",
        cache,
        "--workdir",
        "/input-cache",
        image,
        "bash",
        "-s",
    ]);
    build.track("container", &name);
    build.fed(&run, &input)?;
    Ok(())
}

/// The input cache preflight's standard input: [`PREFLIGHT`], then, each ending with a NUL byte,
/// the committed `xtask/ci/provision.sh`, `xtask/ci/prepare.sh`, and `xtask/ci/azure-linux-image`
/// of the clone at `checkout`, of `commit`, then the name, version, and checksum of each crate
/// that its `Cargo.lock` locks with a checksum, once each, in the lock file's order, as the crates
/// step reads them. Nothing when the commit has no `provision.sh` to check the cache with. A lock
/// file that is missing or isn't TOML adds no crate, so the crates step fails on it as before.
fn preflight_input(checkout: &Path, commit: &str) -> Result<Option<Vec<u8>>, String> {
    let read = |file: &str| match fs::read(checkout.join(file)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{commit}:{file}: {e}")),
    };
    let Some(provision) = read("xtask/ci/provision.sh")? else {
        return Ok(None);
    };
    let mut fields = vec![provision];
    for file in ["xtask/ci/prepare.sh", "xtask/ci/azure-linux-image"] {
        fields.push(read(file)?.ok_or_else(|| format!("{commit}:{file} is missing"))?);
    }
    let lock = read("Cargo.lock")?.unwrap_or_default();
    let lock = std::str::from_utf8(&lock)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let packages = lock.get("package").and_then(toml::Value::as_array);
    for package in packages.into_iter().flatten() {
        let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(version), Some(sum)) =
            (field("name"), field("version"), field("checksum"))
        else {
            continue;
        };
        if seen.insert((name, version, sum)) {
            fields.extend([name, version, sum].map(|text| text.as_bytes().to_vec()));
        }
    }
    if fields.iter().any(|field| field.contains(&0)) {
        return Err(format!(
            "commit {commit}'s provisioning scripts, image pin, or Cargo.lock hold a NUL byte, \
             which the input cache preflight can't pass on"
        ));
    }
    let mut input = PREFLIGHT.as_bytes().to_vec();
    for field in fields {
        input.extend(field);
        input.push(0);
    }
    Ok(Some(input))
}

/// A key of what the artifacts of a reuse scope's build cache are compiled with that Cargo's
/// fingerprints don't name: the toolchain image `image`, the packages `rpm -qa` lists in the
/// provisioned container `name`, the package source, and the path of the worktree at `root`. The
/// provisioning log keeps the package list.
fn compiled_with(
    name: &str,
    image: &str,
    sources: &Sources,
    root: &Path,
    build: &Build,
) -> Result<String, Failure> {
    let installed = build.step(&["exec", name, "rpm", "-qa"])?;
    let mut packages: Vec<&str> = installed.lines().collect();
    packages.sort_unstable();
    let packages = packages.join("\n");
    let compiled = [
        image.as_bytes(),
        packages.as_bytes(),
        &sources.key(),
        root.as_os_str().as_encoded_bytes(),
    ];
    Ok(ownership::hash(&compiled.join(&0)))
}

/// What provisioning made.
struct Provisioned {
    /// The ID of the provisioned image.
    id: String,
    /// The Rust channel the commit pins.
    channel: String,
    /// The user and group IDs of the image's `dev` user.
    user: (String, String),
    /// With a reuse scope, a key of what the build cache's artifacts are compiled with that
    /// Cargo's fingerprints don't name.
    compiled: Option<String>,
}

/// Provisions the build image in a networked container of the local `toolchain` image with
/// `xtask/ci/provision.sh`, as the isolated run does, from a clone of the worktree's `HEAD`, and
/// returns its image ID, the pinned Rust channel, and the IDs of its `dev` user. The provisioning
/// container starts from the toolchain image's ID that the facts were checked on, not from its
/// tag, which a local build could move in between, and the cargo containers start from the ID
/// the commit reports, not from the provisioned tag. The `crates` step downloads no tool, so the
/// container reaches only the image's package repository and the configured crate source. The
/// tag names the inputs, the toolchain image, the commit's tree, and the package source, and the
/// run ID. Each engine command of the provisioning, with its output and exit status, is appended
/// to the provisioning log, so a successful provisioning leaves a record of what each step
/// fetched and from where. The container and the image are recorded for cleanup before the
/// commands that create them run. With a reuse scope, the result also keys the scope's build
/// cache by the toolchain image's ID, the packages the provisioned container reports installed,
/// the package source, and the worktree's path. Cargo's fingerprints name the rest: the compiler,
/// each locked crate, the profile, and the workspace's source files.
fn provision(
    root: &Path,
    scratch: &Path,
    toolchain: &str,
    sources: &Sources,
    build: &mut Build,
) -> Result<Provisioned, Failure> {
    let (checkout, commit, tree) = checkout(root, scratch)?;
    let (verified, channel) = toolchain_image(toolchain, &checkout, &commit, sources, build)?;
    let inputs = [
        verified.clone().into_bytes(),
        tree.clone().into_bytes(),
        sources.key(),
    ];
    let key = ownership::hash(&inputs.join(&0));
    let tag = ownership::resource_name(&build.id, "image", &format!("acceptance-{key}"))?;
    let _ = writeln!(
        io::stderr(),
        "Provisioning the build image {tag} at {commit} from {toolchain}, image {verified}"
    );
    let name = ownership::resource_name(&build.id, "container", "acceptance-provision")?;
    let label = format!("{LABEL}={}", build.id);
    let mut run = vec![
        "run",
        "--pull=never",
        "--detach",
        "--name",
        &name,
        "--label",
        &label,
        "--user",
        "root",
    ];
    run.extend(dropped());
    if let Some(volume) = &sources.cache {
        run.extend(["--volume", volume]);
    }
    run.extend([verified.as_str(), "sleep", "infinity"]);
    build.track("container", &name);
    build.step(&run)?;
    build.created("container", &name)?;
    build.step(&[
        "cp",
        &checkout.to_string_lossy(),
        &format!("{name}:{CLONE}"),
    ])?;
    let script = "/build/xtask/ci/provision.sh";
    let dev = [
        "--user",
        "dev",
        "--env",
        "HOME=/home/dev",
        "--workdir",
        CLONE,
    ];
    // `cargo xtask input-cache` keys the cached system packages by the full list, Node.js
    // included, so the system step installs that list from a cache. With a cache, the crates step
    // then installs the portal's packages with that Node.js, for the workspace tests.
    let portal = if sources.cache.is_some() {
        "PORTAL=true"
    } else {
        "PORTAL=false"
    };
    build.script(&["exec", "--env", portal, &name, "bash", script, "system"])?;
    if let Some(text) = &sources.config {
        // The copy holds the text the key names, whatever the settings file holds by now.
        let config = scratch.join("config.toml");
        fs::write(&config, text).map_err(|e| format!("{}: {e}", config.display()))?;
        let settings = "/home/dev/.cargo/config.toml";
        build.step(&[
            "cp",
            &config.to_string_lossy(),
            &format!("{name}:{settings}"),
        ])?;
        build.step(&["exec", &name, "chown", "dev:dev", settings])?;
    }
    build.script(&["exec", &name, "bash", script, "engine-client"])?;
    // The crates step checks for and fetches with the channel this check read from the
    // committed rust-toolchain.toml, so the script never reads that file itself.
    let rustup = format!("RUSTUP_TOOLCHAIN={channel}");
    build.script(
        &[
            &["exec", "--env", portal, "--env", &rustup][..],
            &dev,
            &[&name, "bash", script, "crates", &commit, &tree],
        ]
        .concat(),
    )?;
    let compiled = match build.scope {
        Some(_) => Some(compiled_with(&name, &verified, sources, root, build)?),
        None => None,
    };
    let uid = build.step(&["exec", &name, "id", "-u", "dev"])?;
    let gid = build.step(&["exec", &name, "id", "-g", "dev"])?;
    build.track("image", &tag);
    let committed = build.step(&["commit", "--change", &format!("LABEL {label}"), &name, &tag])?;
    build.created("image", &tag)?;
    if build.remove("container", &name)? {
        build.note(&format!("cleanup: removed the container {name}"));
    }
    let id = committed
        .lines()
        .last()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("the engine reports no ID for the committed image {tag}"))?
        .to_owned();
    Ok(Provisioned {
        id,
        channel,
        user: (uid, gid),
        compiled,
    })
}

/// The engine's socket as the engine's host sees it, where container mounts are resolved.
///
/// A remote engine, such as a Podman machine, serves the socket its client reaches it through,
/// so the check uses that socket. A local engine's socket is used when it accepts a connection,
/// as a running `podman.socket` unit's does. Otherwise the check starts `podman system service`
/// on a socket in `scratch`, or in a private folder under `/tmp` when that path is too long for a
/// Unix socket, and stops it when the check returns.
fn socket(scratch: &Path, build: &mut Build) -> Result<(String, &'static str), Failure> {
    let format = "{{.Host.ServiceIsRemote}} {{.Host.RemoteSocket.Path}}";
    let info = run(
        Command::new("podman").args(["info", "--format", format]),
        None,
        None,
        None,
    )?;
    let (remote, path) = info.split_once(' ').unwrap_or((&info, ""));
    let path = path.trim().trim_start_matches("unix://");
    if remote == "true" {
        if path.is_empty() {
            return Err(format!("the remote engine reports no socket: {info}").into());
        }
        return Ok((path.to_owned(), "the remote engine's socket"));
    }
    if !path.is_empty() && serving(Path::new(path)) {
        return Ok((path.to_owned(), "the local engine's socket"));
    }
    let private = service_socket(scratch, build)?;
    let log = scratch.join("service.log");
    let errors = File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let child = Command::new("podman")
        .args(["system", "service", "--time=0"])
        .arg(format!("unix://{}", private.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors)
        .spawn()
        .map_err(|e| Failure::Environment(format!("the engine service could not start: {e}")))?;
    let child = build.service.insert(child);
    for _ in 0..100 {
        if serving(&private) {
            return Ok((
                private.to_string_lossy().into_owned(),
                "the socket of the engine service the check started",
            ));
        }
        if let Ok(Some(status)) = child.try_wait() {
            let said = fs::read_to_string(&log).unwrap_or_default();
            return Err(Failure::Environment(format!(
                "the engine service could not start: podman system service exited with \
                 {status}: {}",
                said.trim()
            )));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(Failure::Environment(format!(
        "the engine service could not start: no socket at {} after 10 seconds",
        private.display()
    )))
}

/// Where the engine service the check starts listens: in `scratch`, or, when that path is too
/// long for a Unix socket, in a private folder under `/tmp`.
fn service_socket(scratch: &Path, build: &mut Build) -> Result<PathBuf, String> {
    // macOS has the shortest limit: 104 bytes, including the closing NUL.
    const LIMIT: usize = 104;
    let path = scratch.join("podman.sock");
    if !cfg!(unix) || path.as_os_str().len() < LIMIT {
        return Ok(path);
    }
    let dir = Path::new("/tmp").join(format!("double-{}", build.id));
    private_dir(&dir)?;
    build.socket_dir = Some(dir.clone());
    Ok(dir.join("podman.sock"))
}

/// Whether a service accepts connections on the socket at `path`.
#[cfg(unix)]
fn serving(path: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(path).is_ok()
}

/// Whether a service created the socket at `path`. A local engine on this platform is a test's
/// stand-in, since the engine of a Windows host is a Podman machine and is remote.
#[cfg(not(unix))]
fn serving(path: &Path) -> bool {
    path.exists()
}

/// Where a container sees the worktree at `root`: the same path, or for a Windows drive path,
/// the path under `/mnt` where a Podman machine mounts the drive. A Podman machine mounts no
/// network share, so a UNC path is refused.
fn mount(root: &Path) -> Result<String, String> {
    let text = root.to_string_lossy().replace('\\', "/");
    let text = match (text.strip_prefix("//?/UNC/"), text.strip_prefix("//?/")) {
        (Some(share), _) => format!("//{share}"),
        (None, Some(local)) => local.to_owned(),
        (None, None) => text,
    };
    match text.as_bytes() {
        [drive, b':', rest @ ..] if drive.is_ascii_alphabetic() => Ok(format!(
            "/mnt/{}{}",
            char::from(drive.to_ascii_lowercase()),
            String::from_utf8_lossy(rest).trim_end_matches('/')
        )),
        [b'/', b'/', ..] => Err(format!(
            "{} is a network path, which a Podman machine can't mount; use a worktree on a drive",
            root.display()
        )),
        _ => Ok(text.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_drives_map_under_mnt() {
        assert_eq!(
            mount(Path::new(r"Q:\wt\double")).unwrap(),
            "/mnt/q/wt/double"
        );
        assert_eq!(
            mount(Path::new(r"c:\Users\a b\double\")).unwrap(),
            "/mnt/c/Users/a b/double"
        );
        assert_eq!(
            mount(Path::new(r"\\?\D:\src\double")).unwrap(),
            "/mnt/d/src/double"
        );
        assert_eq!(
            mount(Path::new("/home/dev/double")).unwrap(),
            "/home/dev/double"
        );
    }

    #[test]
    fn network_paths_are_refused() {
        let error = mount(Path::new(r"\\server\share\double")).unwrap_err();
        assert!(error.contains("network path"), "{error}");
        mount(Path::new(r"\\?\UNC\server\share\double")).unwrap_err();
    }
}
