//! Installs a release in a clean Azure Linux 4 container and checks the installed CLI and the
//! listeners `azure-double start` runs.
//!
//! The container runs the pinned base image unchanged, with no network, no source tree, no
//! compiler, and no container-engine socket. The checks add a `dev` account, as a first login on
//! a new machine finds it, and run the installer and the CLI as `dev`.

use std::collections::hash_map::{DefaultHasher, RandomState};
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::hash::{BuildHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

use crate::package::{self, PACKAGE, SUMS};
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask artifact-check [--dir <directory>]";
/// The container engine the check runs.
const ENGINE: &str = "podman";
/// Azure Linux 4 core, tag `4-2026120601`, pinned by digest so every run starts from the same
/// files. `.github/workflows/ci.yml` pins the same image.
const IMAGE: &str = "mcr.microsoft.com/azurelinux/core@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5";
const LABEL: &str = "org.azure.double.run";
const HOME: &str = "/home/dev";
/// The documented default ports of `azure-double start`, in the order it reports them.
const ENDPOINTS: [(&str, u16); 5] = [
    ("portal", 7400),
    ("resourceManager", 7401),
    ("authority", 7402),
    ("graph", 7403),
    ("keyVault", 7404),
];
const CHECKS: usize = 27;
/// A path that no Azure service API uses, so no provider route serves it.
const UNROUTED: &str = "azure-double-artifact-check/unrouted";
/// The first port Linux lets every program listen on, as it is on a host. The check sets it, since
/// an engine's settings can lower it in the container, as Docker's defaults do to 0, which would
/// hide the port permission the installer gives.
const UNPRIVILEGED_PORT_START: &str = "1024";
/// The hosts file as the container started, which the checks compare `/etc/hosts` with.
const ORIGINAL_HOSTS: &str = "/var/tmp/hosts.original";
/// The block `azure-double hosts apply` writes before the first start: the host names released
/// clients have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph.
const BLOCK: &str = "# BEGIN azure-double hosts\n\
    # Written by azure-double hosts apply. Run azure-double hosts remove to take it out.\n\
    127.0.0.1 management.azure.com\n\
    127.0.0.1 login.microsoftonline.com\n\
    127.0.0.1 graph.microsoft.com\n\
    # END azure-double hosts\n";
/// What `azure-double hosts show` says after the change when a person runs it. Before the
/// question, the installer is about to make the change itself, so it doesn't say this.
const SHOW_ONLY: &str = "This only shows the change.";
/// The file capabilities that let a program listen on ports below 1024, as `getcap` prints them.
const PORT_PERMISSION: &str = "cap_net_bind_service=ep";
/// What the installer says, in place of the question, when `azure-double hosts apply` would
/// change nothing because the change is already in place.
const SET_UP: &str = "Name resolution is already set up: /etc/hosts has the entries Azure Double needs, and 'azure-double hosts apply' would change nothing.";
/// What `azure-double hosts show` says while an instance runs whose listeners name no host, and
/// the hosts file has no block.
const NO_NAMES: &str = "Azure Double lists no host names, because every listener uses localhost or an IP address, and the hosts file has no Azure Double block. Nothing to change.";
/// What the installer says, in place of the question, when `azure-double hosts apply` would add
/// nothing and only take out entries that the running instance doesn't use. The entries follow.
const UNUSED: &str = "Name resolution needs nothing added for the Azure Double running now, so the installer leaves /etc/hosts as it is. That Azure Double doesn't use these entries, and 'azure-double hosts apply' would take them out while it runs:";
/// What the installer says, as root, when the installed program has the port permission and
/// installing would take it away without giving it back.
const KEPT: &str = "azure-double: /usr/local/bin/azure-double has the permission to listen on ports below 1024 that 'azure-double hosts apply' gave it, and installing replaces that file, which takes the permission away. The installer gives the permission back only when it points Azure's host names at Azure Double, which it didn't, so ";

type Check = Result<(), String>;

/// Checks the release in `--dir`, or in `target/package` by default.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, Podman isn't on `PATH`, a checksum doesn't
/// match `SHA256SUMS`, the container can't start, any check fails, or cleanup fails.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let dir = parse(args)?;
    let engine = ENGINE;
    if !Command::new(engine)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return Err("artifact-check needs Podman on PATH".into());
    }
    let metadata = package::metadata()?;
    let dir = dir.unwrap_or_else(|| package::default_out_dir(&metadata));
    let version = metadata.version;
    let sums = fs::read_to_string(dir.join(SUMS))
        .map_err(|error| format!("could not read {}: {error}", dir.join(SUMS).display()))?;
    let mut files = Vec::new();
    for name in [
        package::installer_name(&version),
        package::archive_name(&version),
    ] {
        let path = dir.join(&name);
        let bytes = fs::read(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let hash = package::sha256_hex(&bytes);
        if !sums.lines().any(|line| line == format!("{hash}  {name}")) {
            return Err(format!("{name} has SHA-256 {hash}, which {SUMS} does not list").into());
        }
        files.push((name, bytes, hash));
    }

    let id = run_id();
    let mut run = Run {
        engine,
        id: id.clone(),
        manifest: metadata
            .target_dir
            .join("hermetic")
            .join(&id)
            .join("manifest.json"),
        containers: Vec::new(),
    };
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "run {id}")?;
    writeln!(stdout, "engine {engine}")?;
    writeln!(stdout, "image {IMAGE}")?;
    for (name, _, hash) in &files {
        writeln!(stdout, "sha256 {hash}  {name}")?;
    }
    stdout.flush()?;
    drop(stdout);

    let release = Release {
        version,
        files,
        sums,
    };
    let result = check(&mut run, &release);
    let cleanup = run.cleanup();
    let failed = result?;
    cleanup?;
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("artifact checks failed: {failed} of {CHECKS}").into())
    }
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<PathBuf>, String> {
    let mut dir = None;
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(USAGE)?;
        if flag == "--dir" && dir.is_none() {
            dir = Some(PathBuf::from(value));
        } else {
            return Err(USAGE.into());
        }
    }
    Ok(dir)
}

/// A stable hash of the workspace path followed by a fresh random value.
fn run_id() -> String {
    let mut workspace = DefaultHasher::new();
    fs::canonicalize(workspace_root())
        .unwrap_or_else(|_| workspace_root().to_path_buf())
        .hash(&mut workspace);
    let random = RandomState::new().build_hasher().finish();
    format!("{:08x}{:08x}", workspace.finish() >> 32, random >> 32)
}

/// The files the check installs: the installer and the archive, with their checksums.
struct Release {
    version: String,
    files: Vec<(String, Vec<u8>, String)>,
    sums: String,
}

impl Release {
    fn installer(&self) -> &str {
        &self.files[0].0
    }
}

/// The containers one check creates, recorded in its manifest before each is created.
struct Run {
    engine: &'static str,
    id: String,
    manifest: PathBuf,
    containers: Vec<String>,
}

impl Run {
    fn engine(&self, args: &[&str]) -> Result<Output, String> {
        Command::new(self.engine)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not start {}: {error}", self.engine))
    }

    fn engine_ok(&self, args: &[&str]) -> Result<Output, String> {
        let output = self.engine(args)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(format!(
                "{} {} failed: {}",
                self.engine,
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    fn record(&mut self, container: &str) -> Result<(), Box<dyn Error>> {
        self.containers.push(container.to_owned());
        let resources: Vec<Value> = self
            .containers
            .iter()
            .map(|name| json!({ "kind": "container", "name": name }))
            .collect();
        let manifest = json!({ "run": self.id, "runtime": self.engine, "resources": resources });
        if let Some(dir) = self.manifest.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.manifest, serde_json::to_vec_pretty(&manifest)?)?;
        Ok(())
    }

    /// Removes exactly the recorded containers. The base image stays, since other runs share it.
    fn cleanup(&self) -> Result<(), String> {
        let mut errors = Vec::new();
        for name in &self.containers {
            let remove = self.engine(&["rm", "--force", name])?;
            let stderr = String::from_utf8_lossy(&remove.stderr);
            if !remove.status.success() && !stderr.to_lowercase().contains("no such") {
                errors.push(format!(
                    "could not remove container {name}: {}",
                    stderr.trim()
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{}; the manifest is {}",
                errors.join("; "),
                self.manifest.display()
            ))
        }
    }
}

/// Starts a container of the base image named `double-<run>-<role>`, with no network, where Linux
/// lets every program listen on ports from `port_start` up, and adds the `dev` account to it.
fn container(run: &mut Run, role: &str, port_start: &str) -> Result<String, Box<dyn Error>> {
    let container = format!("double-{}-{role}", run.id);
    run.record(&container)?;
    let label = format!("{LABEL}={}", run.id);
    run.engine_ok(&[
        "run",
        "--detach",
        "--name",
        &container,
        "--label",
        &label,
        "--network",
        "none",
        "--sysctl",
        &format!("net.ipv4.ip_unprivileged_port_start={port_start}"),
        "--pull=never",
        IMAGE,
        "sleep",
        "infinity",
    ])?;
    Target {
        engine: run.engine,
        container: &container,
    }
    .add_dev()?;
    Ok(container)
}

/// Starts the containers and runs each check. Returns the number of checks that failed.
fn check(run: &mut Run, release: &Release) -> Result<usize, Box<dyn Error>> {
    // The base image is pulled by digest only when it is missing. A run never removes it.
    if !run.engine(&["image", "inspect", IMAGE])?.status.success() {
        run.engine_ok(&["pull", IMAGE])?;
    }
    let main = container(run, "artifact", UNPRIVILEGED_PORT_START)?;
    // A second machine where every program may listen on port 443, as in a container that
    // Docker starts with its defaults, so the program needs no port permission.
    let open = container(run, "open-ports", "0")?;
    let target = Target {
        engine: run.engine,
        container: &main,
    };
    let open = Target {
        engine: run.engine,
        container: &open,
    };

    let checks: [(&str, &dyn Fn() -> Check); CHECKS] = [
        ("environment", &|| target.environment()),
        ("archive", &|| target.archive(release)),
        ("install-refused", &|| target.install_refused(release)),
        ("install-usage", &|| target.install_usage(release)),
        ("install", &|| target.install(release)),
        ("install-declined", &|| target.install_declined(release)),
        ("install-yes-refused", &|| {
            target.install_yes_refused(release)
        }),
        ("install-damaged", &|| target.install_damaged(release)),
        ("install-root", &|| target.install_root(release)),
        ("install-root-unpermitted", &|| {
            target.install_root_unpermitted(release)
        }),
        ("install-root-accepted", &|| {
            target.install_root_accepted(release)
        }),
        ("install-root-yes", &|| target.install_root_yes(release)),
        ("install-root-again", &|| target.install_root_again(release)),
        ("install-root-upgrade-kept", &|| {
            target.install_root_upgrade_kept(release)
        }),
        ("install-root-set-up", &|| open.install_root_set_up(release)),
        ("install-root-unused-names", &|| {
            open.install_root_unused_names(release)
        }),
        ("install-root-yes-unused-names", &|| {
            open.install_root_yes_unused_names(release)
        }),
        ("version", &|| target.version(&release.version)),
        ("help", &|| target.help()),
        ("unknown-command", &|| target.unknown_command()),
        ("headless", &|| target.headless()),
        ("portal", &|| target.portal()),
        ("start", &|| target.start(&release.version)),
        ("uninstall-refused", &|| target.uninstall_refused(release)),
        ("uninstall-root", &|| target.uninstall_root(release)),
        ("install-root-no-names", &|| {
            target.install_root_no_names(release)
        }),
        ("uninstall", &|| target.uninstall(release)),
    ];
    let mut failed = 0;
    let mut stdout = io::stdout().lock();
    for (name, check) in checks {
        match check() {
            Ok(()) => writeln!(stdout, "ok {name}")?,
            Err(reason) => {
                failed += 1;
                writeln!(stdout, "FAILED {name}: {}", reason.replace('\n', "\\n"))?;
            }
        }
        stdout.flush()?;
    }
    Ok(failed)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The program the installer installs as root.
const ROOT_PROGRAM: &str = "/usr/local/bin/azure-double";

/// Where `install-root-upgrade-kept` moves the program it installed as root, to put a symbolic
/// link to it at [`ROOT_PROGRAM`].
const LINKED: &str = "/usr/local/lib/azure-double-linked";

/// The program the installer installs as `dev`.
fn dev_program() -> String {
    format!("{HOME}/.local/bin/{PACKAGE}")
}

/// [`dev_program`] quoted for a shell, as the installer and `azure-double hosts` print it.
fn dev_program_quoted() -> String {
    format!("'{}'", dev_program())
}

/// The line the installer ends with when it doesn't point the host names at Azure Double, where
/// `program` runs the CLI: `azure-double` as root. As another user, `program` is the quoted path,
/// and the image has no sudo, so the installer says to run it as the root user.
fn later(program: &str) -> String {
    let how = if program == PACKAGE {
        "run:"
    } else {
        "run as the root user:"
    };
    format!("To point Azure's host names at Azure Double later, {how} {program} hosts apply")
}

/// The line the installer ends with as root when it pointed the host names at Azure Double.
fn undo() -> String {
    format!("To undo this, run: {PACKAGE} hosts remove")
}

/// The line after [`SET_UP`] as root.
fn undo_set_up() -> String {
    format!("To undo it, run: {PACKAGE} hosts remove")
}

/// The line after [`UNUSED`] and its entries as root.
fn undo_unused() -> String {
    format!("To undo the setup, run: {PACKAGE} hosts remove")
}

/// [`UNUSED`], the block's entries, and [`undo_unused`], as the installer prints them as root.
fn unused_entries() -> String {
    format!(
        "{UNUSED}\n\
         - 127.0.0.1 management.azure.com\n\
         - 127.0.0.1 login.microsoftonline.com\n\
         - 127.0.0.1 graph.microsoft.com\n\
         {}\n",
        undo_unused()
    )
}

/// The lines after [`KEPT`] and its ending as root, which say how to upgrade.
fn upgrade(release: &Release) -> String {
    format!(
        "To install {PACKAGE} {} and give it the permission, run: sh {} --name-resolution yes\n\
         To install it without the permission, first undo the change with: {PACKAGE} hosts remove\n",
        release.version,
        release.installer()
    )
}

fn describe(output: &Output) -> String {
    format!(
        "exit {:?}, stdout {:?}, stderr {:?}",
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr)
    )
}

fn expect(condition: bool, what: &str, output: &Output) -> Check {
    if condition {
        Ok(())
    } else {
        Err(format!("{what}; {}", describe(output)))
    }
}

/// The running container.
struct Target<'a> {
    engine: &'static str,
    container: &'a str,
}

/// A listener's response to one GET.
struct Response {
    status: String,
    content_type: String,
    body: String,
}

impl Target<'_> {
    /// The working directory and the `HOME` setting for `user`.
    fn account(user: &str) -> (&'static str, &'static str) {
        if user == "root" {
            ("/", "HOME=/root")
        } else {
            (HOME, "HOME=/home/dev")
        }
    }

    /// Runs `args` in the container as `user`, with the engine's default `PATH`.
    fn exec_as(&self, user: &str, args: &[&str]) -> Result<Output, String> {
        let (workdir, home) = Self::account(user);
        Command::new(self.engine)
            .args(["exec", "--user", user, "--workdir", workdir, "--env", home])
            .arg(self.container)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not start {}: {error}", self.engine))
    }

    /// Runs `script` as `dev` in a login shell, as a terminal on the machine would.
    fn login(&self, script: &str, args: &[&str]) -> Result<Output, String> {
        let mut all = vec!["bash", "-l", "-c", script, "bash"];
        all.extend_from_slice(args);
        self.exec_as("dev", &all)
    }

    /// Runs `script` as root in a login shell.
    fn root(&self, script: &str, args: &[&str]) -> Result<Output, String> {
        let mut all = vec!["bash", "-l", "-c", script, "bash"];
        all.extend_from_slice(args);
        self.exec_as("root", &all)
    }

    /// Runs `script` as `user` in a login shell on a terminal, as a person at the machine would,
    /// and types `input` into it. The terminal merges standard error into standard output, which
    /// this returns with `\n` line endings, and echoes `input` where the terminal receives it,
    /// which can be before the script asks for it.
    fn terminal(
        &self,
        user: &str,
        script: &str,
        args: &[&str],
        input: &str,
    ) -> Result<Output, String> {
        let (workdir, home) = Self::account(user);
        let mut child = Command::new(self.engine)
            .args(["exec", "--interactive", "--tty", "--user", user])
            .args(["--workdir", workdir, "--env", home])
            .args([self.container, "bash", "-l", "-c", script, "bash"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start {}: {error}", self.engine))?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin
            .write_all(input.as_bytes())
            .map_err(|error| error.to_string())?;
        drop(stdin);
        let mut output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        output.stdout = text(&output.stdout).replace("\r\n", "\n").into_bytes();
        Ok(output)
    }

    /// The system's hosts file, and the hosts file as the container started.
    fn hosts(&self) -> Result<(String, String), String> {
        let output = self.root(
            "cat /etc/hosts && printf '\\0' && cat \"$1\"",
            &[ORIGINAL_HOSTS],
        )?;
        expect(
            output.status.success(),
            "reading /etc/hosts failed",
            &output,
        )?;
        let both = text(&output.stdout);
        let (now, original) = both
            .split_once('\0')
            .ok_or_else(|| format!("unexpected output reading /etc/hosts: {both:?}"))?;
        Ok((now.to_owned(), original.to_owned()))
    }

    /// Checks that `/etc/hosts` is byte for byte as the container started.
    fn hosts_unchanged(&self, after: &str) -> Check {
        let (now, original) = self.hosts()?;
        if now == original {
            Ok(())
        } else {
            Err(format!(
                "{after}, /etc/hosts is {now:?}, not as it was: {original:?}"
            ))
        }
    }

    /// Checks that `/etc/hosts` is as the container started, followed by [`BLOCK`].
    fn hosts_have_the_block(&self, after: &str) -> Check {
        let (now, original) = self.hosts()?;
        if now == format!("{original}{BLOCK}") {
            Ok(())
        } else {
            Err(format!(
                "{after}, /etc/hosts is {now:?}, not {original:?} followed by {BLOCK:?}"
            ))
        }
    }

    /// The file capabilities of `program`, as `getcap` prints them, or an empty string when it
    /// has none.
    fn capabilities(&self, program: &str) -> Result<String, String> {
        let output = self.root(
            "PATH=/usr/sbin:/usr/bin:/sbin:/bin getcap \"$1\"",
            &[program],
        )?;
        expect(
            output.status.success(),
            &format!("getcap {program} failed"),
            &output,
        )?;
        Ok(text(&output.stdout)
            .trim()
            .strip_prefix(program)
            .unwrap_or_default()
            .trim()
            .to_owned())
    }

    /// Checks that `program` has the file capabilities `expected`.
    fn capabilities_are(&self, program: &str, expected: &str, after: &str) -> Check {
        let held = self.capabilities(program)?;
        if held == expected {
            Ok(())
        } else {
            Err(format!(
                "{after}, {program} has the file capabilities {held:?}, not {expected:?}"
            ))
        }
    }

    /// The inode number of `file`, which a rename keeps and a new file doesn't.
    fn inode(&self, file: &str) -> Result<String, String> {
        let output = self.root("stat -c %i \"$1\"", &[file])?;
        expect(
            output.status.success(),
            &format!("stat {file} failed"),
            &output,
        )?;
        Ok(text(&output.stdout).trim().to_owned())
    }

    /// Checks that no hidden file, such as one the installer set aside or staged, is left beside
    /// the files the installer installs as root.
    fn no_hidden_files(&self, after: &str) -> Check {
        let output = self.root(
            "for file in /usr/local/bin/.* /usr/local/share/doc/azure-double/.*; do \
             case \"$file\" in */. | */..) ;; *) [ ! -e \"$file\" ] || echo \"$file\" ;; esac; \
             done",
            &[],
        )?;
        expect(
            output.status.success() && output.stdout.is_empty(),
            &format!("{after}, the installer left hidden files beside the installed files"),
            &output,
        )
    }

    /// Puts name resolution in place from a known start, so a check doesn't depend on the checks
    /// before it: copies in the release, puts `/etc/hosts` back as the container started, and
    /// installs as root with `--name-resolution yes`, which writes the block.
    fn set_up_name_resolution(&self, release: &Release) -> Check {
        self.archive(release)?;
        let reset = self.root("cat \"$1\" > /etc/hosts", &[ORIGINAL_HOSTS])?;
        expect(
            reset.status.success(),
            "could not put /etc/hosts back as the container started",
            &reset,
        )?;
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.root("sh \"$1\" --name-resolution yes", &[&installer])?;
        expect(
            output.status.success(),
            "--name-resolution yes as root failed while setting up the check",
            &output,
        )?;
        self.hosts_have_the_block("after --name-resolution yes while setting up the check")
    }

    /// Checks that `dev` can start `program` with a listener on port 443 and no other step, which
    /// needs the port permission where Linux keeps that port for privileged programs.
    fn starts_on_443(&self, program: &str, after: &str) -> Check {
        let (pid, _, ready) = self
            .launch_program(
                "port-443",
                program,
                &[
                    "start",
                    "--graph-origin",
                    "https://localhost",
                    "--output",
                    "json",
                ],
            )
            .map_err(|error| {
                format!(
                    "{after}, dev could not start {program} with a listener on port 443: {error}"
                )
            })?;
        let result =
            if ready["ready"] == true && ready["endpoints"]["graph"] == "https://localhost/" {
                Ok(())
            } else {
                Err(format!(
                    "{after}, the readiness line {ready} doesn't report graph at https://localhost/"
                ))
            };
        self.stopping("port-443", &pid, result)
    }

    /// Adds the `dev` account, with a home directory copied from `/etc/skel`, and keeps a copy of
    /// the hosts file as it is. The image has no `useradd`, so the check writes the account
    /// entries directly.
    fn add_dev(&self) -> Result<(), String> {
        let output = self.exec_as(
            "root",
            &[
                "sh",
                "-c",
                "echo 'dev:x:1000:1000::/home/dev:/bin/bash' >> /etc/passwd && \
                 echo 'dev:x:1000:' >> /etc/group && \
                 cp -R /etc/skel /home/dev && chown -R 1000:1000 /home/dev && \
                 cp /etc/hosts \"$1\"",
                "sh",
                ORIGINAL_HOSTS,
            ],
        )?;
        expect(output.status.success(), "adding dev failed", &output)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Check {
        let mut child = Command::new(self.engine)
            .args(["exec", "--interactive", "--user", "dev", "--workdir", HOME])
            .args([self.container, "sh", "-c", "cat > \"$1\"", "sh", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start {}: {error}", self.engine))?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(bytes).map_err(|error| error.to_string())?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        expect(
            output.status.success(),
            &format!("copying {name} failed"),
            &output,
        )
    }

    fn environment(&self) -> Check {
        let user = self.login("id -un", &[])?;
        expect(
            text(&user.stdout) == "dev\n",
            "the account is not dev",
            &user,
        )?;
        let net = self.login("ls /sys/class/net", &[])?;
        expect(
            text(&net.stdout) == "lo\n",
            "an interface other than lo exists",
            &net,
        )?;
        let tools = self.login("command -v cargo rustc cc gcc c++ tar gzip || true", &[])?;
        expect(
            tools.stdout.is_empty(),
            "a compiler or an archive tool is installed",
            &tools,
        )?;
        // The refusal checks need an image without sudo, as the pinned image is.
        let sudo = self.login("command -v sudo || true", &[])?;
        expect(sudo.stdout.is_empty(), "sudo is installed", &sudo)?;
        let ports = self.login("cat /proc/sys/net/ipv4/ip_unprivileged_port_start", &[])?;
        expect(
            text(&ports.stdout) == format!("{UNPRIVILEGED_PORT_START}\n"),
            &format!("ports below {UNPRIVILEGED_PORT_START} are not reserved, as on a host"),
            &ports,
        )?;
        // Any Unix socket under /run could be an engine API, so none may exist.
        let sockets = self.login(
            "for s in /run/* /run/*/* /run/*/*/* /run/*/*/*/*; do \
             test -S \"$s\" && echo \"$s\"; done; true",
            &[],
        )?;
        expect(
            sockets.stdout.is_empty(),
            "a Unix socket exists under /run",
            &sockets,
        )?;
        let home = self.login("ls \"$HOME\"; command -v azure-double || true", &[])?;
        expect(
            home.stdout.is_empty(),
            "the home directory holds files, or azure-double is already installed",
            &home,
        )
    }

    fn archive(&self, release: &Release) -> Check {
        for (name, bytes, _) in &release.files {
            self.write(name, bytes)?;
        }
        self.write(SUMS, release.sums.as_bytes())?;
        let sums = self.login("sha256sum --check --strict SHA256SUMS", &[])?;
        expect(sums.status.success(), "sha256sum --check failed", &sums)
    }

    /// Without its install directory on `PATH`, the installer installs nothing and says why.
    fn install_refused(&self, release: &Release) -> Check {
        let output = self.exec_as(
            "dev",
            &["env", "PATH=/usr/bin:/bin", "sh", release.installer()],
        )?;
        expect(
            output.status.code() == Some(1)
                && text(&output.stderr).contains("/home/dev/.local/bin is not on PATH"),
            "the installer did not refuse a directory that is not on PATH",
            &output,
        )?;
        let left = self.login("ls -A \"$HOME/.local\" 2>/dev/null || true", &[])?;
        expect(
            left.stdout.is_empty(),
            "the refused install left files",
            &left,
        )
    }

    /// The documented command, then the CLI in the same shell with no other step. Without a
    /// terminal, the installer asks nothing, changes nothing else, and prints the command that
    /// points the host names at Azure Double later.
    fn install(&self, release: &Release) -> Check {
        let output = self.login(
            "sh \"$1\" && azure-double --version && command -v azure-double && \
             ls \"$HOME/.local/share/doc/azure-double\"",
            &[release.installer()],
        )?;
        let version = &release.version;
        let later = later(&dev_program_quoted());
        expect(
            output.status.success()
                && text(&output.stdout)
                    == format!(
                        "Installed {PACKAGE} {version} in {HOME}/.local/bin/{PACKAGE}.\n\
                         {later}\n\
                         {PACKAGE} {version}\n{HOME}/.local/bin/{PACKAGE}\n\
                         LICENSE\nTHIRD-PARTY-NOTICES.txt\n"
                    ),
            "sh <installer> did not install azure-double on dev's PATH",
            &output,
        )?;
        self.hosts_unchanged("after an install without a terminal")?;
        self.capabilities_are(&dev_program(), "", "after an install without a terminal")
    }

    /// A wrong option, or `--uninstall` with another option, changes nothing and shows the
    /// usage on standard error with exit status 2. `--help` shows the options.
    fn install_usage(&self, release: &Release) -> Check {
        let installer = release.installer();
        let usage = format!("Usage: sh {installer} [--name-resolution yes|no] [--uninstall]");
        for args in [
            &["--name-resolution", "maybe"][..],
            &["--name-resolution"],
            &["--bogus"],
            &["--name-resolution", "yes", "--name-resolution", "no"],
            &["--uninstall", "--name-resolution", "no"],
        ] {
            let output = self.login("sh \"$@\"", &[&[installer][..], args].concat())?;
            let stderr = text(&output.stderr);
            expect(
                output.status.code() == Some(2)
                    && output.stdout.is_empty()
                    && stderr.contains("so nothing changed.")
                    && stderr.ends_with(&format!("{usage}\n")),
                &format!("sh <installer> {args:?} did not refuse with the usage and exit 2"),
                &output,
            )?;
        }
        let help = self.login("sh \"$1\" --help", &[installer])?;
        let stdout = text(&help.stdout);
        expect(
            help.status.success()
                && help.stderr.is_empty()
                && stdout.starts_with(&format!("{usage}\n"))
                && stdout.contains("--name-resolution yes")
                && stdout.contains("--name-resolution no")
                && stdout.contains("--uninstall"),
            "sh <installer> --help did not show the options with exit 0",
            &help,
        )?;
        let left = self.login("ls -A \"$HOME/.local\" 2>/dev/null || true", &[])?;
        expect(
            left.stdout.is_empty(),
            "a refused option or --help installed files",
            &left,
        )?;
        self.hosts_unchanged("after a refused option")
    }

    /// On a terminal, a user who can't make the change, without the root user or sudo, isn't
    /// asked and gets the command to run as root. As root, the installer shows the change, says
    /// that Azure becomes unreachable at the names, and asks. Answering no changes nothing else,
    /// and the installer prints only the command for later.
    fn install_declined(&self, release: &Release) -> Check {
        let version = &release.version;
        let unasked = self.terminal("dev", "sh \"$1\"", &[release.installer()], "")?;
        expect(
            unasked.status.success()
                && text(&unasked.stdout)
                    == format!(
                        "Installed {PACKAGE} {version} in {HOME}/.local/bin/{PACKAGE}.\n{}\n",
                        later(&dev_program_quoted())
                    ),
            "a user without the root user or sudo was asked, or not told what to run as root",
            &unasked,
        )?;
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
        let stdout = text(&output.stdout);
        let later = later(PACKAGE);
        // After the question comes the echoed answer, unless the terminal echoed it before the
        // question, and then only the command for later.
        let after = stdout
            .rsplit_once("[y/N] ")
            .map(|(_, after)| after.strip_prefix("n\n").unwrap_or(after));
        expect(
            output.status.success()
                && stdout.contains(&format!(
                    "Installed {PACKAGE} {version} in /usr/local/bin/{PACKAGE}.\n"
                ))
                && stdout.contains(
                    "+ 127.0.0.1 management.azure.com\n\
                     + 127.0.0.1 login.microsoftonline.com\n\
                     + 127.0.0.1 graph.microsoft.com\n",
                )
                && stdout.contains(&format!("+ {PORT_PERMISSION}"))
                && stdout.contains(
                    "the real Azure endpoints at these names are unreachable from this machine until",
                )
                && stdout.contains("Make this change now? [y/N] ")
                && !stdout.contains(SHOW_ONLY)
                && after == Some(format!("{later}\n").as_str()),
            "answering n did not end with only the command for later",
            &output,
        )?;
        self.hosts_unchanged("after answering n")?;
        self.capabilities_are(ROOT_PROGRAM, "", "after answering n")
    }

    /// `--name-resolution yes` without the root user and without sudo installs the CLI, changes
    /// nothing else, and says what to run as root.
    fn install_yes_refused(&self, release: &Release) -> Check {
        let output = self.login(
            "sh \"$1\" --name-resolution yes; status=$?; azure-double --version; exit $status",
            &[release.installer()],
        )?;
        let version = &release.version;
        let stdout = text(&output.stdout);
        let stderr = text(&output.stderr);
        expect(
            output.status.code() == Some(1)
                && stdout.starts_with(&format!(
                    "Installed {PACKAGE} {version} in {HOME}/.local/bin/{PACKAGE}.\n"
                ))
                && stdout.ends_with(&format!("{PACKAGE} {version}\n"))
                && stderr.contains("sudo isn't installed")
                && stderr.contains(&format!(
                    "As the root user, run: {} hosts apply",
                    dev_program_quoted()
                )),
            "--name-resolution yes without sudo did not refuse with the root command and a working CLI",
            &output,
        )?;
        self.hosts_unchanged("after --name-resolution yes without sudo")?;
        self.capabilities_are(
            &dev_program(),
            "",
            "after --name-resolution yes without sudo",
        )
    }

    /// An installer read from standard input, or cut short, installs nothing and leaves the
    /// installed CLI as it was.
    fn install_damaged(&self, release: &Release) -> Check {
        let output = self.login(
            "before=$(sha256sum < \"$HOME/.local/bin/azure-double\") && \
             size=$(wc -c < \"$1\") && head -c $((size - 100)) \"$1\" > short.sh && \
             if sh < \"$1\"; then echo piped-installed; fi && \
             if sh short.sh; then echo short-installed; fi && \
             rm short.sh && \
             test \"$(sha256sum < \"$HOME/.local/bin/azure-double\")\" = \"$before\" && \
             ls -A \"$HOME/.local/bin\" && azure-double --version",
            &[release.installer()],
        )?;
        let version = &release.version;
        let stderr = text(&output.stderr);
        expect(
            output.status.success()
                && text(&output.stdout) == format!("{PACKAGE}\n{PACKAGE} {version}\n")
                && stderr.contains("azure-double: run this installer as: sh <file>")
                && stderr
                    .contains("azure-double: short.sh is incomplete, so nothing was installed."),
            "a piped or incomplete installer changed the installed CLI",
            &output,
        )
    }

    /// As root, the installer installs into `/usr/local`, on the default `PATH` of every account.
    fn install_root(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.exec_as(
            "root",
            &[
                "sh",
                "-c",
                // /usr/local/sbin, first on the default PATH, can be a link to /usr/local/bin.
                "sh \"$1\" && readlink -f \"$(command -v azure-double)\" && azure-double --version && \
                 ls /usr/local/share/doc/azure-double",
                "sh",
                &installer,
            ],
        )?;
        let version = &release.version;
        let later = later(PACKAGE);
        expect(
            output.status.success()
                && text(&output.stdout)
                    == format!(
                        "Installed {PACKAGE} {version} in /usr/local/bin/{PACKAGE}.\n\
                         {later}\n\
                         /usr/local/bin/{PACKAGE}\n{PACKAGE} {version}\n\
                         LICENSE\nTHIRD-PARTY-NOTICES.txt\n"
                    ),
            "sh <installer> as root did not install into /usr/local",
            &output,
        )?;
        self.hosts_unchanged("after an install as root without a terminal")?;
        self.capabilities_are(
            ROOT_PROGRAM,
            "",
            "after an install as root without a terminal",
        )
    }

    /// As root without `CAP_SETFCAP`, the capability that changes a file's capabilities, which a
    /// container can drop, `--name-resolution yes` can't give the program the port permission.
    /// Before the first start, Azure Double can't listen on port 443 without it, so the change
    /// leaves `/etc/hosts` and the program as they were. The installer says the CLI works and
    /// names the commands that undo any part of the change and that make it later.
    fn install_root_unpermitted(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.root(
            "/usr/sbin/capsh --drop=cap_setfcap -- -c 'sh \"$0\" --name-resolution yes' \"$1\"",
            &[&installer],
        )?;
        let stderr = text(&output.stderr);
        expect(
            output.status.code() == Some(1)
                && stderr.starts_with("AccessDenied: ")
                && stderr.contains(&format!(
                    "{PACKAGE} is installed and works, but the installer couldn't make the whole change, for the reason above.\n\
                     If any part of the change was made, undo it with: {PACKAGE} hosts remove\n"
                ))
                && stderr.ends_with(&format!("{}\n", later(PACKAGE))),
            "--name-resolution yes as root without CAP_SETFCAP did not refuse and name the commands that undo and retry",
            &output,
        )?;
        self.hosts_unchanged("after --name-resolution yes without CAP_SETFCAP")?;
        self.capabilities_are(
            ROOT_PROGRAM,
            "",
            "after --name-resolution yes without CAP_SETFCAP",
        )
    }

    /// As root on a terminal, answering yes writes the block and gives the installed program the
    /// port permission, as `azure-double hosts apply` does.
    fn install_root_accepted(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.terminal("root", "sh \"$1\"", &[&installer], "y\n")?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && stdout.contains("+ 127.0.0.1 graph.microsoft.com\n")
                && stdout.contains("Make this change now? [y/N] ")
                && !stdout.contains(SHOW_ONLY)
                && stdout.contains(&format!(
                    "Gave {ROOT_PROGRAM} the permission to listen on ports below 1024."
                ))
                && stdout.contains("Wrote the Azure Double block in /etc/hosts.")
                && stdout.ends_with(&format!("{}\n", undo())),
            "answering y as root did not make the change and say how to undo it",
            &output,
        )?;
        self.hosts_have_the_block("after answering y")?;
        self.capabilities_are(ROOT_PROGRAM, PORT_PERMISSION, "after answering y")
    }

    /// As root, `--name-resolution yes` makes the change without asking. Installing again
    /// replaces the program, which loses its port permission, and the change gives it back and
    /// leaves one block.
    fn install_root_yes(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.root("sh \"$1\" --name-resolution yes", &[&installer])?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && stdout.contains(&format!(
                    "Gave {ROOT_PROGRAM} the permission to listen on ports below 1024."
                ))
                && stdout.ends_with(&format!("{}\n", undo())),
            "--name-resolution yes as root did not give the permission back",
            &output,
        )?;
        self.hosts_have_the_block("after --name-resolution yes")?;
        self.capabilities_are(ROOT_PROGRAM, PORT_PERMISSION, "after --name-resolution yes")
    }

    /// Installing again on a terminal after the change replaces the program, which loses its port
    /// permission, while `/etc/hosts` keeps the entries. Half the change is in place, so the
    /// installer shows the half that's missing and asks, as on a first install, and answering yes
    /// gives the permission back without writing `/etc/hosts`.
    fn install_root_again(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.terminal("root", "sh \"$1\"", &[&installer], "y\n")?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && stdout.contains(
                    "  127.0.0.1 management.azure.com\n\
                     \x20 127.0.0.1 login.microsoftonline.com\n\
                     \x20 127.0.0.1 graph.microsoft.com\n",
                )
                && stdout.contains(&format!("+ {PORT_PERMISSION}"))
                && stdout.contains("Make this change now? [y/N] ")
                && !stdout.contains(SET_UP)
                && stdout.contains(&format!(
                    "Gave {ROOT_PROGRAM} the permission to listen on ports below 1024."
                ))
                && !stdout.contains("Wrote the Azure Double block")
                && stdout.ends_with(&format!("{}\n", undo())),
            "installing again with the entries in place but no port permission did not ask and give the permission back",
            &output,
        )?;
        self.hosts_have_the_block("after installing again and answering y")?;
        self.capabilities_are(
            ROOT_PROGRAM,
            PORT_PERMISSION,
            "after installing again and answering y",
        )?;
        self.no_hidden_files("after installing again and answering y")
    }

    /// With name resolution set up where port 443 needs the port permission, installing again
    /// replaces the program, which takes the permission away. When the installer doesn't give it
    /// back, because the person answers `n` on a terminal, passes `--name-resolution no`, or
    /// runs it without a terminal, it keeps the program that was installed, which still has the
    /// permission, exits with status 1, and says how to upgrade. `dev` can then start Azure
    /// Double on port 443 with no other step. The same holds where the program is a symbolic
    /// link.
    fn install_root_upgrade_kept(&self, release: &Release) -> Check {
        self.set_up_name_resolution(release)?;
        self.capabilities_are(
            ROOT_PROGRAM,
            PORT_PERMISSION,
            "after --name-resolution yes while setting up the check",
        )?;
        let inode = self.inode(ROOT_PROGRAM)?;
        let installer = format!("{HOME}/{}", release.installer());
        let upgrade = upgrade(release);
        let declined = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
        let after = "after answering n to installing again";
        self.starts_on_443(ROOT_PROGRAM, after)?;
        let stdout = text(&declined.stdout);
        expect(
            declined.status.code() == Some(1)
                && stdout.contains(&format!("+ {PORT_PERMISSION}"))
                && stdout.contains(
                    "The azure-double that was installed before has the permission to listen on ports below 1024. If you don't make the change, the installer puts that azure-double back, so it keeps the permission.\n",
                )
                && stdout.contains("Make this change now? [y/N] ")
                && stdout.contains(&format!(
                    "{KEPT}it put back the {PACKAGE} that was installed before.\n{upgrade}"
                )),
            "answering n to installing again did not put back the program with the permission and say how to upgrade",
            &declined,
        )?;
        self.unchanged_install(&inode, after)?;
        for (option, after) in [
            (
                "--name-resolution no",
                "after installing again with --name-resolution no",
            ),
            ("", "after installing again without a terminal"),
        ] {
            let output = self.root(&format!("sh \"$1\" {option}"), &[&installer])?;
            self.starts_on_443(ROOT_PROGRAM, after)?;
            expect(
                output.status.code() == Some(1)
                    && output.stdout.is_empty()
                    && text(&output.stderr) == format!("{KEPT}it installed nothing.\n{upgrade}"),
                &format!("{after}, the installer did not install nothing and say how to upgrade"),
                &output,
            )?;
            self.unchanged_install(&inode, after)?;
        }
        self.upgrade_kept_through_a_link(&installer, &upgrade)
    }

    /// The same, where the installed program is a symbolic link to the file with the permission,
    /// as when it was installed some other way. `getcap` reads a link itself, which has no
    /// capabilities, and `hosts apply` gives the permission to the file the link leads to, so
    /// answering `n` must still keep the link, and the file it leads to, as they were. The check
    /// then puts the program back where it was, for the checks after it.
    fn upgrade_kept_through_a_link(&self, installer: &str, upgrade: &str) -> Check {
        let linked = self.root(
            "mkdir -p \"${2%/*}\" && mv \"$1\" \"$2\" && ln -s \"$2\" \"$1\"",
            &[ROOT_PROGRAM, LINKED],
        )?;
        expect(
            linked.status.success(),
            "could not make the program a symbolic link to the file with the permission",
            &linked,
        )?;
        let declined = self.terminal("root", "sh \"$1\"", &[installer], "n\n")?;
        let after = "after answering n to installing again over a symbolic link";
        self.starts_on_443(ROOT_PROGRAM, after)?;
        expect(
            declined.status.code() == Some(1)
                && text(&declined.stdout).contains(&format!(
                    "{KEPT}it put back the {PACKAGE} that was installed before.\n{upgrade}"
                )),
            &format!("{after}, the installer did not put back the link and say how to upgrade"),
            &declined,
        )?;
        let link = self.root(
            "[ -L \"$1\" ] && [ \"$(readlink \"$1\")\" = \"$2\" ] && [ -f \"$2\" ] && echo kept",
            &[ROOT_PROGRAM, LINKED],
        )?;
        expect(
            link.status.success() && text(&link.stdout) == "kept\n",
            &format!("{after}, {ROOT_PROGRAM} is not the link to {LINKED} it was"),
            &link,
        )?;
        self.capabilities_are(LINKED, PORT_PERMISSION, after)?;
        self.hosts_have_the_block(after)?;
        self.no_hidden_files(after)?;
        let restored = self.root("rm \"$1\" && mv \"$2\" \"$1\"", &[ROOT_PROGRAM, LINKED])?;
        expect(
            restored.status.success(),
            "could not put the program back where the link was",
            &restored,
        )?;
        self.capabilities_are(
            ROOT_PROGRAM,
            PORT_PERMISSION,
            "after putting the program back",
        )
    }

    /// Checks that the program the installer installs as root is the file `inode` names, with
    /// the port permission, that `/etc/hosts` has the block, and that no hidden file is left.
    fn unchanged_install(&self, inode: &str, after: &str) -> Check {
        let now = self.inode(ROOT_PROGRAM)?;
        if now != inode {
            return Err(format!(
                "{after}, {ROOT_PROGRAM} is a new file, inode {now}, not the one installed before, inode {inode}"
            ));
        }
        self.capabilities_are(ROOT_PROGRAM, PORT_PERMISSION, after)?;
        self.hosts_have_the_block(after)?;
        self.no_hidden_files(after)
    }

    /// Where every program may listen on port 443, the program needs no port permission, so
    /// `--name-resolution yes` makes the whole change by writing the block. Installing again on a
    /// terminal then finds nothing to change: the installer doesn't ask, says that name
    /// resolution is already set up, and names the command that undoes it.
    fn install_root_set_up(&self, release: &Release) -> Check {
        self.archive(release)?;
        let installer = format!("{HOME}/{}", release.installer());
        let first = self.root("sh \"$1\" --name-resolution yes", &[&installer])?;
        let stdout = text(&first.stdout);
        expect(
            first.status.success()
                && stdout.contains("Wrote the Azure Double block in /etc/hosts.")
                && !stdout.contains("permission to listen")
                && stdout.ends_with(&format!("{}\n", undo())),
            "--name-resolution yes with port 443 open to every program did not write only the block",
            &first,
        )?;
        self.hosts_have_the_block("after --name-resolution yes with port 443 open")?;
        let version = &release.version;
        // A wrong question would read this answer, and the terminal may echo it anywhere.
        let again = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
        let stdout = text(&again.stdout);
        expect(
            again.status.success()
                && stdout.contains(&format!(
                    "Installed {PACKAGE} {version} in /usr/local/bin/{PACKAGE}.\n"
                ))
                && stdout.contains(&format!("{SET_UP}\n{}\n", undo_set_up()))
                && !stdout.contains("[y/N]")
                && !stdout.contains("Hosts file:")
                && !stdout.contains(&later(PACKAGE)),
            "installing again with the change in place asked, or did not say that name resolution is set up",
            &again,
        )?;
        self.hosts_have_the_block("after installing again with the change in place")?;
        self.capabilities_are(
            ROOT_PROGRAM,
            "",
            "after installing again with the change in place",
        )?;
        // A line outside the block that maps a name elsewhere may win, so the installer still
        // shows the warning that `hosts show` gives for it.
        let added = self.root(
            "printf '10.1.2.3 graph.microsoft.com\\n' >> /etc/hosts",
            &[],
        )?;
        expect(
            added.status.success(),
            "could not add a line to /etc/hosts",
            &added,
        )?;
        let conflict = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
        let stdout = text(&conflict.stdout);
        expect(
            conflict.status.success()
                && stdout.contains("Warning: line ")
                && stdout.contains(
                    " of /etc/hosts maps graph.microsoft.com to 10.1.2.3, outside the Azure Double block.",
                )
                && stdout.contains(&format!("{SET_UP}\n{}\n", undo_set_up()))
                && !stdout.contains("[y/N]"),
            "installing again with a conflicting line outside the block did not warn",
            &conflict,
        )
    }

    /// With the block in place, while an instance runs whose listeners name no host,
    /// `hosts apply` would add nothing and only take the block's entries out, which isn't the
    /// change the question offers. Installing again on a terminal doesn't ask, lists the entries
    /// that instance doesn't use, names the command that undoes the setup, and leaves
    /// `/etc/hosts` as it was.
    fn install_root_unused_names(&self, release: &Release) -> Check {
        self.set_up_name_resolution(release)?;
        let (pid, _, ready) = self.launch("unused-names", &["start", "--output", "json"])?;
        let result = (|| {
            if ready["ready"] != true {
                return Err(format!("readiness line {ready} lacks ready: true"));
            }
            let installer = format!("{HOME}/{}", release.installer());
            let output = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
            let stdout = text(&output.stdout);
            expect(
                output.status.success()
                    && stdout.contains(&unused_entries())
                    && !stdout.contains("[y/N]")
                    && !stdout.contains("Hosts file:")
                    && !stdout.contains(&later(PACKAGE)),
                "installing again with the block in place, while an instance without host names runs, asked, or did not list the entries that instance doesn't use",
                &output,
            )?;
            self.hosts_have_the_block(
                "after installing again while an instance without host names runs",
            )
        })();
        self.stopping("unused-names", &pid, result)
    }

    /// The same case without a question: with the block in place, while an instance runs whose
    /// listeners name no host, `--name-resolution yes` doesn't run `hosts apply`, which would
    /// only take the block's entries out. It says so, as on a terminal, and leaves `/etc/hosts`
    /// byte for byte as it was.
    fn install_root_yes_unused_names(&self, release: &Release) -> Check {
        self.set_up_name_resolution(release)?;
        let (pid, _, ready) = self.launch("yes-unused-names", &["start", "--output", "json"])?;
        let result = (|| {
            if ready["ready"] != true {
                return Err(format!("readiness line {ready} lacks ready: true"));
            }
            let installer = format!("{HOME}/{}", release.installer());
            let output = self.root("sh \"$1\" --name-resolution yes", &[&installer])?;
            self.hosts_have_the_block(&format!(
                "after --name-resolution yes while an instance without host names runs ({})",
                describe(&output)
            ))?;
            let stdout = text(&output.stdout);
            expect(
                output.status.success()
                    && stdout.contains(&unused_entries())
                    && !stdout.contains("Removed the Azure Double block"),
                "--name-resolution yes with the block in place, while an instance without host names runs, did not leave the block and list the entries that instance doesn't use",
                &output,
            )
        })();
        self.stopping("yes-unused-names", &pid, result)
    }

    /// While an instance runs whose listeners name no host, `hosts apply` has no entry to write
    /// and no port to give, so installing again on a terminal doesn't ask. Nothing is set up
    /// either, so the installer says what `hosts show` says and prints the command for later.
    fn install_root_no_names(&self, release: &Release) -> Check {
        let (pid, _, ready) = self.launch("no-names", &["start", "--output", "json"])?;
        let result = (|| {
            if ready["ready"] != true {
                return Err(format!("readiness line {ready} lacks ready: true"));
            }
            let installer = format!("{HOME}/{}", release.installer());
            let output = self.terminal("root", "sh \"$1\"", &[&installer], "n\n")?;
            let stdout = text(&output.stdout);
            expect(
                output.status.success()
                    && stdout.contains(&format!(
                        "Installed {PACKAGE} {} in /usr/local/bin/{PACKAGE}.\n",
                        release.version
                    ))
                    && stdout.contains(&format!("{NO_NAMES}\n{}\n", later(PACKAGE)))
                    && !stdout.contains("[y/N]")
                    && !stdout.contains(SET_UP),
                "installing again while an instance without host names runs asked, or did not say why nothing changes",
                &output,
            )?;
            self.hosts_unchanged("after installing again with no host names to point")?;
            self.capabilities_are(
                ROOT_PROGRAM,
                "",
                "after installing again with no host names to point",
            )?;
            let removed = self.root("sh \"$1\" --uninstall", &[&installer])?;
            expect(
                removed.status.success(),
                "--uninstall as root after installing again failed",
                &removed,
            )
        })();
        self.stopping("no-names", &pid, result)
    }

    /// `--uninstall` without the root user, while the block is in place and sudo isn't installed,
    /// removes nothing and says what to run as root.
    fn uninstall_refused(&self, release: &Release) -> Check {
        let output = self.login(
            "sh \"$1\" --uninstall; status=$?; azure-double --version; exit $status",
            &[release.installer()],
        )?;
        let stderr = text(&output.stderr);
        expect(
            output.status.code() == Some(1)
                && text(&output.stdout).ends_with(&format!("{PACKAGE} {}\n", release.version))
                && stderr.contains("sudo isn't installed")
                && stderr.contains("nothing was removed")
                && stderr.contains(&format!(
                    "As the root user, run: {} hosts remove",
                    dev_program_quoted()
                )),
            "--uninstall without sudo did not refuse with the root command and keep the CLI",
            &output,
        )?;
        self.hosts_have_the_block("after --uninstall without sudo")?;
        self.capabilities_are(
            ROOT_PROGRAM,
            PORT_PERMISSION,
            "after --uninstall without sudo",
        )
    }

    /// As root, `--uninstall` takes the block out, which restores `/etc/hosts` byte for byte, and
    /// removes the installed files.
    fn uninstall_root(&self, release: &Release) -> Check {
        let installer = format!("{HOME}/{}", release.installer());
        let output = self.root(
            "sh \"$1\" --uninstall && test ! -e /usr/local/bin/azure-double && \
             test ! -e /usr/local/share/doc/azure-double && echo gone",
            &[&installer],
        )?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && stdout.contains(&format!(
                    "Took away the permission to listen on ports below 1024 from {ROOT_PROGRAM}."
                ))
                && stdout.contains("Removed the Azure Double block from /etc/hosts.")
                && stdout.ends_with(&format!("Removed {PACKAGE} from /usr/local.\ngone\n")),
            "--uninstall as root did not take the block out and remove the files",
            &output,
        )?;
        self.hosts_unchanged("after --uninstall as root")
    }

    /// Without the block, `--uninstall` needs no privilege, and a second run finds nothing to
    /// remove.
    fn uninstall(&self, release: &Release) -> Check {
        let output = self.login(
            "sh \"$1\" --uninstall && sh \"$1\" --uninstall && \
             test ! -e \"$HOME/.local/bin/azure-double\" && \
             test ! -e \"$HOME/.local/share/doc/azure-double\" && echo gone",
            &[release.installer()],
        )?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && stdout.contains(&format!("Removed {PACKAGE} from {HOME}/.local.\n"))
                && stdout.ends_with(&format!(
                    "{PACKAGE} is not installed in {HOME}/.local, so there is nothing to remove.\ngone\n"
                )),
            "--uninstall did not remove dev's files, or a second run did not find nothing to remove",
            &output,
        )?;
        self.hosts_unchanged("after --uninstall")
    }

    fn version(&self, version: &str) -> Check {
        let output = self.login("azure-double --version", &[])?;
        expect(
            output.status.success()
                && text(&output.stdout) == format!("{PACKAGE} {version}\n")
                && output.stderr.is_empty(),
            &format!("--version is not exactly \"{PACKAGE} {version}\" with exit 0"),
            &output,
        )
    }

    fn help(&self) -> Check {
        let output = self.login("azure-double --help", &[])?;
        let stdout = text(&output.stdout);
        expect(
            output.status.success()
                && output.stderr.is_empty()
                && stdout.contains("Usage: azure-double")
                && stdout.contains("test double"),
            "--help does not show usage and the test-double notice with exit 0",
            &output,
        )
    }

    fn unknown_command(&self) -> Check {
        let output = self.login("azure-double nonesuch", &[])?;
        let stderr = text(&output.stderr);
        expect(
            output.status.code() == Some(2)
                && output.stdout.is_empty()
                && stderr.contains("\"nonesuch\"")
                && stderr.contains("azure-double --help"),
            "an unknown command does not exit 2 naming it and the help command",
            &output,
        )
    }

    /// Closed standard input, redirected standard error, and `NO_COLOR`, each under a 5 s limit.
    fn headless(&self) -> Check {
        let script = "timeout 5 azure-double \"$@\" <&- 2>\"$HOME/.stderr\"; status=$?; \
                      cat \"$HOME/.stderr\" >&2; rm -f \"$HOME/.stderr\"; exit $status";
        for args in [
            &[][..],
            &["--help"],
            &["--version"],
            &["portal", "--help"],
            &["start", "--help"],
        ] {
            let output = self.login(script, args)?;
            expect(
                output.status.success(),
                &format!("{args:?} with closed standard input did not exit 0 within 5 s"),
                &output,
            )?;
            expect(
                !output.stdout.contains(&0x1b) && !output.stderr.contains(&0x1b),
                &format!("{args:?} wrote ANSI escapes without a terminal"),
                &output,
            )?;
        }
        let output = self.login("NO_COLOR=1 timeout 5 azure-double --help <&-", &[])?;
        expect(
            output.status.success() && !output.stdout.contains(&0x1b),
            "NO_COLOR=1 --help wrote ANSI escapes",
            &output,
        )
    }

    /// Starts `azure-double <args>` in the background as `dev` and waits up to 10 s for its first
    /// line of standard output. Returns the process ID, the time from launch to that line in
    /// milliseconds, and the line.
    fn launch(&self, name: &str, args: &[&str]) -> Result<(String, u64, Value), String> {
        self.launch_program(name, PACKAGE, args)
    }

    /// [`Self::launch`] with `program`, which can be a path, in place of `azure-double`.
    fn launch_program(
        &self,
        name: &str,
        program: &str,
        args: &[&str],
    ) -> Result<(String, u64, Value), String> {
        let script = "name=$1; shift
            rm -f \"$name\".*
            start=$(date +%s%N)
            sh -c 'name=$1; shift; \"$@\" >\"$name.out\" 2>\"$name.err\" & \
                   echo $! >\"$name.pid\"; wait $!; echo $? >\"$name.status\"' sh \"$name\" \"$@\" \
                   >/dev/null 2>&1 &
            i=0
            until [ -s \"$name.out\" ]; do
              if [ -e \"$name.status\" ] || [ $i -ge 1000 ]; then
                echo \"no readiness line; exit $(cat \"$name.status\" 2>/dev/null)\" >&2
                cat \"$name.err\" >&2
                exit 1
              fi
              i=$((i + 1))
              sleep 0.01
            done
            ready=$(date +%s%N)
            cat \"$name.pid\"
            echo $(( (ready - start) / 1000000 ))
            head -n 1 \"$name.out\"";
        let mut all = vec![name, program];
        all.extend_from_slice(args);
        let output = self.login(script, &all)?;
        expect(
            output.status.success(),
            "the process did not report readiness",
            &output,
        )?;
        let stdout = text(&output.stdout);
        let mut lines = stdout.lines();
        let (Some(pid), Some(ms), Some(ready)) = (lines.next(), lines.next(), lines.next()) else {
            return Err(format!("unexpected launch output; {}", describe(&output)));
        };
        let ms = ms.parse().map_err(|error| format!("{ms:?}: {error}"))?;
        let ready = serde_json::from_str(ready)
            .map_err(|error| format!("readiness line {ready:?} is not JSON: {error}"))?;
        Ok((pid.to_owned(), ms, ready))
    }

    /// Sends SIGINT to the process [`Self::launch`] started and waits up to 5 s for exit 0.
    fn interrupt(&self, name: &str, pid: &str) -> Check {
        let output = self.login(
            "kill -INT \"$2\" || exit 1
             i=0
             until [ -e \"$1.status\" ]; do
               [ $i -ge 500 ] && { echo 'still running 5 s after SIGINT' >&2; exit 1; }
               i=$((i + 1)); sleep 0.01
             done
             cat \"$1.status\"",
            &[name, pid],
        )?;
        expect(
            output.status.success() && text(&output.stdout) == "0\n",
            "the process did not exit with status 0 after SIGINT",
            &output,
        )
    }

    /// Stops the process `launch` started, then reports `result`, or the stop's failure.
    fn stopping(&self, name: &str, pid: &str, result: Check) -> Check {
        let stopped = self.interrupt(name, pid);
        result.and(stopped)
    }

    fn get(&self, url: &str) -> Result<Response, String> {
        let output = self.login(
            "curl -sS --max-time 5 -w '\\n%{http_code}\\n%{content_type}' \"$1\"",
            &[url],
        )?;
        expect(
            output.status.success(),
            &format!("GET {url} failed"),
            &output,
        )?;
        let stdout = text(&output.stdout);
        let mut parts = stdout.rsplitn(3, '\n');
        let (Some(content_type), Some(status), Some(body)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Err(format!("GET {url}: unexpected curl output {stdout:?}"));
        };
        Ok(Response {
            status: status.to_owned(),
            content_type: content_type.to_owned(),
            body: body.to_owned(),
        })
    }

    /// Checks that each port listens on 127.0.0.1 only, from the kernel's socket tables.
    fn loopback_only(&self, ports: &[u16]) -> Check {
        let sockets = self.login("cat /proc/net/tcp /proc/net/tcp6", &[])?;
        for port in ports {
            let listening: Vec<String> = text(&sockets.stdout)
                .lines()
                .filter_map(|line| {
                    let fields: Vec<&str> = line.split_whitespace().collect();
                    let (address, local) = fields.get(1)?.split_once(':')?;
                    (fields.get(3) == Some(&"0A")
                        && u16::from_str_radix(local, 16).ok() == Some(*port))
                    .then(|| address.to_owned())
                })
                .collect();
            if listening.is_empty() || listening.iter().any(|address| address != "0100007F") {
                return Err(format!(
                    "port {port} listens on {listening:?}, not 127.0.0.1 only"
                ));
            }
        }
        Ok(())
    }

    fn shell_page(&self, url: &str) -> Check {
        let page = self.get(url)?;
        if page.status == "200"
            && page.content_type.starts_with("text/html")
            && page.body.to_lowercase().starts_with("<!doctype html")
            && page.body.contains("Test double")
        {
            Ok(())
        } else {
            Err(format!(
                "GET {url} gave {} {} instead of the portal shell",
                page.status, page.content_type
            ))
        }
    }

    fn portal(&self) -> Check {
        let (pid, _, ready) = self.launch(
            "portal",
            &["portal", "start", "--port", "0", "--output", "json"],
        )?;
        let result = (|| {
            let url = ready["url"].as_str().unwrap_or_default();
            let port = url
                .strip_prefix("http://127.0.0.1:")
                .and_then(|rest| rest.strip_suffix('/'))
                .and_then(|port| port.parse::<u16>().ok())
                .filter(|_| ready["ready"] == true)
                .ok_or_else(|| {
                    format!("readiness line {ready} has no loopback URL and ready: true")
                })?;
            self.shell_page(url)?;
            self.loopback_only(&[port])
        })();
        self.stopping("portal", &pid, result)
    }

    /// Runs `azure-double start` with its default ports, reports the cold-start time, and checks
    /// the documented response of every listener it reports.
    fn start(&self, version: &str) -> Check {
        let (pid, ms, ready) = self.launch("start", &["start", "--output", "json"])?;
        // The cold-start time is evidence, not a gate: from launch to the readiness line, which
        // `start` prints once every listener accepts connections.
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "cold-start-ms {ms}");
        let _ = stdout.flush();
        drop(stdout);
        let result = (|| {
            if ready["ready"] != true {
                return Err(format!("readiness line {ready} lacks ready: true"));
            }
            let mut ports = Vec::new();
            for (key, port) in ENDPOINTS {
                let expected = format!("http://127.0.0.1:{port}/");
                if ready["endpoints"][key] != expected.as_str() {
                    return Err(format!(
                        "readiness line {ready} does not report {key} at {expected}"
                    ));
                }
                ports.push(port);
            }
            let portal = format!("http://127.0.0.1:{}/", ENDPOINTS[0].1);
            self.shell_page(&portal)?;
            let status = self.get(&format!("{portal}api/status"))?;
            let report: Value = serde_json::from_str(&status.body)
                .map_err(|error| format!("/api/status is not JSON: {error}"))?;
            if status.status != "200"
                || status.content_type != "application/json"
                || report["status"] != "ready"
                || report["version"] != version
                || report["portal"]["address"] != portal.as_str()
            {
                return Err(format!("GET /api/status gave {} {report}", status.status));
            }
            // The image has no cmp, so the check compares checksums.
            let notices = self.login(
                "set -o pipefail
                 curl -sS --max-time 5 --fail \"$1\" | sha256sum
                 sha256sum < \"$HOME/.local/share/doc/azure-double/THIRD-PARTY-NOTICES.txt\"",
                &[&format!("{portal}notices.txt")],
            )?;
            let sums = text(&notices.stdout);
            let mut lines = sums.lines();
            expect(
                notices.status.success()
                    && lines.next().is_some()
                    && lines.next() == sums.lines().next(),
                "/notices.txt differs from the installed THIRD-PARTY-NOTICES.txt",
                &notices,
            )?;
            // Every service listener answers a path that no provider route serves with the `501`
            // that docs/providers.md documents, naming the method and the path without its query.
            for (key, port) in &ENDPOINTS[1..] {
                let url = format!("http://127.0.0.1:{port}/{UNROUTED}?probe=1");
                let response = self.get(&url)?;
                let expected = json!({ "error": {
                    "code": "NotImplemented",
                    "message": format!("Azure Double doesn't emulate GET /{UNROUTED}."),
                }});
                if response.status != "501"
                    || response.content_type != "application/json"
                    || serde_json::from_str::<Value>(&response.body).ok() != Some(expected)
                {
                    return Err(format!(
                        "GET {url} ({key}) gave {} {} {:?}, not 501 NotImplemented",
                        response.status, response.content_type, response.body
                    ));
                }
            }
            self.loopback_only(&ports)
        })();
        self.stopping("start", &pid, result)
    }
}
