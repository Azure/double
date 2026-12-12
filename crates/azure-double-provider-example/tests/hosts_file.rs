//! Checks, inside a Linux container, the one-time setup that lets released clients reach Azure
//! Double at their built-in host names on port 443. Run as root, `azure-double hosts apply` lets
//! the program listen on ports below 1024 and points the names at its listeners, and
//! `azure-double hosts remove` undoes both. Azure Double and the client run as user 65534, an
//! account with no privileges, as a person's own account would.
//!
//! The test changes `/etc/hosts`, the system trust store, and a program file's capabilities, so it
//! builds only with the `hosts-file` feature, and refuses to run outside a container or as a user
//! other than root. Run it with the network off, and with ports below 1024 kept for privileged
//! programs, the Linux default that some container engines change:
//!
//! ```text
//! podman run --network none --sysctl net.ipv4.ip_unprivileged_port_start=1024 ...
//! cargo test -p azure-double-provider-example --features hosts-file --test hosts_file -- --test-threads=1
//! ```
//!
//! It runs the `azure-double-example` executable, which is Azure Double's runtime with the example
//! provider added, because the example provider's routes echo the `Host` header a client sends and
//! give each item a vault host name. The `hosts` command and the listeners are the same code in
//! `azure-double`.

#![cfg(target_os = "linux")]

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "this test needs the server and the operator's root, not the HTTPS client helpers"
)]
mod support;

use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt as _, chown};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use support::{BIN, OperatorAuthority, Scratch, Server, manage};

const HOSTS: &str = "/etc/hosts";
const MANAGEMENT: &str = "management.azure.com";
const LOGIN: &str = "login.microsoftonline.com";
const GRAPH: &str = "graph.microsoft.com";
const VAULTS: &str = "*.vault.azure.net";
const VAULT: &str = "contoso.vault.azure.net";
/// The account that runs Azure Double and the client: `nobody`, which has no privileges.
const USER: u32 = 65534;
/// curl's exit code when it can't resolve the host name.
const COULD_NOT_RESOLVE: i32 = 6;
/// The file capability that lets a program listen on ports below 1024, as `getcap` prints it.
const CAPABILITY: &str = "cap_net_bind_service=ep";

/// The setup in the order a person follows it on a new machine. Before it, the unprivileged
/// account can't listen on port 443, and `start` names the command that fixes that. Without root,
/// `apply` changes nothing, and as root without the capability that changes file capabilities, it
/// changes nothing either. As root before the first start, as an installer runs it, `apply` gives
/// the program the permission and points the host names that released clients have built in for
/// Azure Resource Manager, the sign-in authority, and Microsoft Graph at this machine, and a second
/// `apply` changes nothing. Then the unprivileged account starts Azure Double with those three
/// services and every vault on port 443. `apply` finds the block it wrote before the first start
/// is the one the instance needs, byte for byte, and adds a vault's name after the vault is
/// created. A plain `curl`, with no option that names an address or a certificate, reaches each
/// listener by its public name. `remove` gives back `/etc/hosts` byte for byte and takes the
/// permission away, and a second `remove` changes nothing. Before `apply` and after `remove`, the
/// names don't resolve, which shows the network is off and the entries did the work.
#[test]
fn the_setup_lets_an_unprivileged_instance_serve_the_public_names_on_port_443() {
    let claim = Claim::new();
    let original = fs::read(HOSTS).expect("/etc/hosts is readable");
    let operator = OperatorAuthority::new();
    let _trust = TrustedRoot::add(&operator);
    let start = start_arguments(&claim.scratch, &operator);
    let program = claim.install();

    without_the_setup_nothing_changes(&program, &start, &claim.scratch, &original);
    a_permission_it_cannot_give_changes_nothing(&program, &original);
    graph_does_not_resolve(&claim.scratch, "before apply");
    for first in [true, false] {
        apply_before_the_first_start(&program, first, &original);
    }
    let before_start = fs::read(HOSTS).expect("readable");

    let server = Server::try_spawn(
        &claim.scratch,
        as_user(start_command(&program, &start, &claim.scratch)),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    for service in ["resourceManager", "authority", "graph", "keyVault"] {
        let entry = server.ready["hosts"]
            .as_array()
            .and_then(|hosts| hosts.iter().find(|host| host["service"] == service))
            .unwrap_or_else(|| panic!("no {service} entry in {}", server.ready));
        assert_eq!(entry["port"], 443, "{entry}");
    }
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal origin")
        .to_owned();

    let applied = run(hosts(
        &program,
        &["apply", "--portal", &portal, "--output", "json"],
    ));
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    let applied: Value = serde_json::from_slice(&applied.stdout).expect("JSON");
    assert_eq!(applied["answered"], true, "{applied}");
    assert_eq!(applied["written"], false, "{applied}");
    assert_eq!(
        fs::read(HOSTS).expect("readable"),
        before_start,
        "the block written before the first start is the one the instance needs"
    );
    manage(
        &claim.scratch,
        &portal,
        &[
            "example", "item", "set", "--name", "contoso", "--value", "blue",
        ],
    );
    let applied = run(hosts(&program, &["apply", "--portal", &portal]));
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    assert_eq!(names_in_hosts(), [MANAGEMENT, LOGIN, GRAPH, VAULT]);

    each_name_reaches_its_listener(&claim.scratch);
    an_upgrade_gets_the_permission_again(&program, &portal, &claim.scratch);

    for first in [true, false] {
        remove_restores_the_machine(&program, first, &original);
    }
    graph_does_not_resolve(&claim.scratch, "after remove");
}

/// Before the setup, the unprivileged account can't listen on port 443, and `start` names the
/// command that fixes that. Without root, `apply` changes neither the program nor `/etc/hosts`.
fn without_the_setup_nothing_changes(
    program: &Path,
    start: &[String],
    scratch: &Scratch,
    original: &[u8],
) {
    let refused = run(as_user(start_command(program, start, scratch)));
    assert_eq!(refused.status.code(), Some(1), "{}", report(&refused));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("port 443") && stderr.contains("sudo ") && stderr.contains("hosts apply"),
        "start names the setup command: {stderr}"
    );

    let denied = run(as_user(hosts(program, &["apply"])));
    assert_eq!(denied.status.code(), Some(1), "{}", report(&denied));
    let stderr = String::from_utf8_lossy(&denied.stderr);
    assert!(
        stderr.starts_with("AccessDenied: ") && stderr.contains("sudo "),
        "{stderr}"
    );
    assert_eq!(capabilities(program), "");
    assert_eq!(fs::read(HOSTS).expect("readable"), original);
}

/// As root without `CAP_SETFCAP`, the capability that changes a file's capabilities, which a
/// container can drop, `apply` before the first start can't give the program the permission. A
/// start on port 443 fails without it, so the command changes neither the program nor
/// `/etc/hosts`, whose entries would send the names to a port nothing listens on.
fn a_permission_it_cannot_give_changes_nothing(program: &Path, original: &[u8]) {
    let mut command = Command::new("/usr/sbin/capsh");
    command
        .args([
            "--drop=cap_setfcap",
            "--",
            "-c",
            "exec \"$0\" hosts apply --yes --output json",
        ])
        .arg(program)
        .stdin(Stdio::null());
    let refused = run(command);
    assert_eq!(refused.status.code(), Some(1), "{}", report(&refused));
    let error: Value = serde_json::from_slice(&refused.stderr).expect("a JSON error");
    assert_eq!(error["error"]["code"], "AccessDenied", "{error}");
    let plan: Value = serde_json::from_slice(&refused.stdout).expect("JSON");
    assert_eq!(plan["answered"], false, "{plan}");
    assert_eq!(plan["written"], false, "{plan}");
    assert_eq!(plan["port_permission"]["after"], "", "{plan}");
    assert_eq!(capabilities(program), "");
    assert_eq!(fs::read(HOSTS).expect("readable"), original);
}

/// As root before the first start, `apply` gives the program the permission and points the
/// built-in host names of Azure Resource Manager, the sign-in authority, and Microsoft Graph at
/// 127.0.0.1, after every line `/etc/hosts` had. It writes only the `first` time.
fn apply_before_the_first_start(program: &Path, first: bool, original: &[u8]) {
    let applied = run(hosts(program, &["apply", "--output", "json"]));
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    let applied: Value = serde_json::from_slice(&applied.stdout).expect("JSON");
    assert_eq!(applied["answered"], false, "{applied}");
    assert_eq!(applied["written"], first, "{applied}");
    assert_eq!(applied["port_permission"]["after"], CAPABILITY, "{applied}");
    assert_eq!(capabilities(program), CAPABILITY);
    assert_eq!(names_in_hosts(), [MANAGEMENT, LOGIN, GRAPH]);
    assert!(
        fs::read(HOSTS).expect("readable").starts_with(original),
        "every line /etc/hosts had stays in place"
    );
}

/// A plain `curl` reaches each listener by its public name, at 127.0.0.1 on port 443, and trusts
/// its certificate. The Resource Manager listener answers with every listener's origin, its own
/// among them, and the others with the name the client sent in the `Host` header.
fn each_name_reaches_its_listener(scratch: &Scratch) {
    for (name, path) in [
        (MANAGEMENT, "/example/v1.0/origins"),
        (LOGIN, "/example/v1.0/authority/host"),
        (GRAPH, "/example/v1.0/graph/host"),
        (VAULT, "/example/v1.0/host"),
    ] {
        let reached = curl(scratch, name, path);
        assert_eq!(
            reached.status.code(),
            Some(0),
            "{name}: {}",
            report(&reached)
        );
        assert_eq!(
            String::from_utf8_lossy(&reached.stdout),
            "200 127.0.0.1 443 0",
            "curl reaches {name} at 127.0.0.1 on port 443 and trusts its certificate"
        );
        let body = fs::read_to_string(scratch.path().join("body")).expect("curl wrote the body");
        if name == MANAGEMENT {
            let origins: Value = serde_json::from_str(&body).expect("JSON");
            let origin = origins["resourceManager"].as_str().unwrap_or_default();
            assert!(
                origin.starts_with("https://management.azure.com"),
                "the Resource Manager listener answered {body}"
            );
        } else {
            assert_eq!(body, name, "the listener saw {name} in the Host header");
        }
    }
}

/// An upgrade replaces the program file, and the new file has no file capabilities, so its next
/// start on port 443 would fail. With Azure Double still running, `show` plans the permission
/// and says there's a change to make. Without root, `apply` to a hosts file the account may write
/// writes it, then says it couldn't give the permission and how to. As root, `apply` gives the new
/// file the permission and leaves `/etc/hosts` as it is, since its names are in place already.
fn an_upgrade_gets_the_permission_again(program: &Path, portal: &str, scratch: &Scratch) {
    let before = fs::read(HOSTS).expect("readable");
    let upgrade = program.with_file_name("azure-double.new");
    fs::copy(BIN, &upgrade).expect("the upgrade is copied");
    fs::set_permissions(&upgrade, fs::Permissions::from_mode(0o755))
        .expect("the upgrade is executable");
    fs::rename(&upgrade, program).expect("the upgrade replaces the program");
    assert_eq!(
        capabilities(program),
        "",
        "the new file has no capabilities"
    );
    let granted = format!("+ {CAPABILITY} ");

    let shown = run(hosts(program, &["show", "--portal", portal]));
    assert_eq!(shown.status.code(), Some(0), "{}", report(&shown));
    let stdout = String::from_utf8_lossy(&shown.stdout);
    assert!(
        stdout.lines().any(|line| line.starts_with(&granted)),
        "show plans the permission: {stdout}"
    );
    assert!(
        stdout.contains("This only shows the change.") && !stdout.contains("Nothing to change"),
        "show says there's a change to make: {stdout}"
    );

    let own = scratch.path().join("hosts");
    fs::write(&own, "127.0.0.1 localhost\n").expect("the account's hosts file is written");
    chown(&own, Some(USER), Some(USER)).expect("the account's hosts file is given away");
    let own_path = own.to_str().expect("a UTF-8 path");
    let partly = run(as_user(hosts(
        program,
        &["apply", "--portal", portal, "--hosts-file", own_path],
    )));
    assert_eq!(partly.status.code(), Some(1), "{}", report(&partly));
    let stderr = String::from_utf8_lossy(&partly.stderr);
    assert!(
        stderr.starts_with("AccessDenied: ")
            && stderr.contains("The hosts file changed as shown.")
            && stderr.contains("sudo ")
            && !stderr.contains("nothing changed"),
        "{stderr}"
    );
    let written = fs::read_to_string(&own).expect("readable");
    assert!(
        written.contains(&format!("127.0.0.1 {GRAPH}\n")),
        "a failed grant doesn't stop the write: {written}"
    );
    assert_eq!(capabilities(program), "");

    let applied = run(hosts(program, &["apply", "--portal", portal]));
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    let stdout = String::from_utf8_lossy(&applied.stdout);
    assert!(
        stdout.lines().any(|line| line.starts_with(&granted)),
        "apply shows the permission it gives: {stdout}"
    );
    let gave = format!(
        "Gave {} the permission to listen on ports below 1024.",
        program.display()
    );
    assert!(stdout.contains(&gave), "{stdout}");
    assert_eq!(capabilities(program), CAPABILITY);
    assert_eq!(fs::read(HOSTS).expect("readable"), before);
}

/// `remove` gives back `/etc/hosts` byte for byte and takes the permission away. It writes only
/// the `first` time.
fn remove_restores_the_machine(program: &Path, first: bool, original: &[u8]) {
    let removed = run(hosts(program, &["remove", "--output", "json"]));
    assert_eq!(removed.status.code(), Some(0), "{}", report(&removed));
    let removed: Value = serde_json::from_slice(&removed.stdout).expect("JSON");
    assert_eq!(removed["written"], first, "{removed}");
    assert_eq!(
        fs::read(HOSTS).expect("readable"),
        original,
        "remove restores /etc/hosts byte for byte"
    );
    assert_eq!(
        capabilities(program),
        "",
        "remove takes the permission away"
    );
}

/// With no entry for it and the network off, curl can't resolve Microsoft Graph's name. `when`
/// says which step the check follows.
fn graph_does_not_resolve(scratch: &Scratch, when: &str) {
    let output = curl(scratch, GRAPH, "/");
    assert_eq!(
        output.status.code(),
        Some(COULD_NOT_RESOLVE),
        "{when}, {GRAPH} doesn't resolve; is the network off? {}",
        report(&output)
    );
}

/// The `start` arguments that put Azure Resource Manager, the sign-in authority, Microsoft Graph,
/// and every vault on port 443, with the operator's certificates.
fn start_arguments(scratch: &Scratch, operator: &OperatorAuthority) -> Vec<String> {
    let mut arguments: Vec<String> = [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-origin",
        "https://management.azure.com",
        "--authority-origin",
        "https://login.microsoftonline.com",
        "--graph-origin",
        "https://graph.microsoft.com",
        "--key-vault-origin",
        "https://*.vault.azure.net",
        "--output",
        "json",
    ]
    .map(str::to_owned)
    .into();
    for name in [MANAGEMENT, LOGIN, GRAPH, VAULTS] {
        arguments.push("--host-certificate".to_owned());
        arguments.push(operator.issue_files(scratch, name));
    }
    arguments
}

fn start_command(program: &Path, start: &[String], scratch: &Scratch) -> Command {
    let mut command = Command::new(program);
    command
        .args(start)
        .env("XDG_STATE_HOME", scratch.path())
        .stdin(Stdio::null());
    command
}

/// Runs `azure-double hosts <args>` against `/etc/hosts`. `apply` gets `--yes`, as a script
/// passes it.
fn hosts(program: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.arg("hosts").args(args).stdin(Stdio::null());
    if args.first() == Some(&"apply") {
        command.arg("--yes");
    }
    command
}

/// Runs `command` as the unprivileged account.
fn as_user(mut command: Command) -> Command {
    command.uid(USER).gid(USER);
    command
}

fn run(mut command: Command) -> Output {
    command.output().expect("the program starts")
}

/// The program file's capabilities, as `getcap` prints them, or nothing when it has none.
fn capabilities(program: &Path) -> String {
    let output = Command::new("getcap")
        .arg(program)
        .output()
        .expect("getcap starts");
    assert!(output.status.success(), "{}", report(&output));
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .strip_prefix(&*program.to_string_lossy())
        .unwrap_or(&text)
        .trim()
        .to_owned()
}

/// The names `/etc/hosts` maps to 127.0.0.1, in order, read the way a resolver reads them.
fn names_in_hosts() -> Vec<String> {
    let text = fs::read_to_string(HOSTS).expect("/etc/hosts is text");
    let mut names = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        if words.next() == Some("127.0.0.1") {
            names.extend(words.filter(|name| name.contains('.')).map(str::to_owned));
        }
    }
    names
}

/// Runs, as the unprivileged account, `curl -sS -o <scratch>/body -w '<status> <address> <port>
/// <verify result>' https://<name><path>`: a plain request with curl's own resolver and trust
/// store, and no option that names either.
fn curl(scratch: &Scratch, name: &str, path: &str) -> Output {
    let mut command = Command::new("curl");
    command
        .args(["-sS", "--max-time", "20", "-o"])
        .arg(scratch.path().join("body"))
        .args([
            "-w",
            "%{http_code} %{remote_ip} %{remote_port} %{ssl_verify_result}",
        ])
        .arg(format!("https://{name}{path}"))
        .env_remove("CURL_CA_BUNDLE")
        .env_remove("SSL_CERT_FILE")
        .env_remove("SSL_CERT_DIR")
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy")
        .stdin(Stdio::null());
    run(as_user(command))
}

fn report(output: &Output) -> String {
    format!(
        "status {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The test's claim on the container's `/etc/hosts`, which restores the file when dropped, even
/// when a step panics. Creating it fails outside a container, as a user other than root, where
/// every user may listen on port 443, or when another test holds the claim.
struct Claim {
    lock: PathBuf,
    hosts: Vec<u8>,
    scratch: Scratch,
}

impl Claim {
    fn new() -> Self {
        assert!(
            Path::new("/run/.containerenv").exists() || Path::new("/.dockerenv").exists(),
            "hosts-file tests change /etc/hosts, so they run only in a container"
        );
        let user = Command::new("id").arg("-u").output().expect("id starts");
        assert_eq!(
            String::from_utf8_lossy(&user.stdout).trim(),
            "0",
            "hosts-file tests run as root"
        );
        let open = fs::read_to_string("/proc/sys/net/ipv4/ip_unprivileged_port_start")
            .expect("the kernel reports its first unprivileged port");
        let open: u16 = open.trim().parse().expect("a port number");
        assert!(
            open > 443,
            "every user may listen on ports from {open} here, so the test can't show the \
             permission the setup gives; run the container with \
             --sysctl net.ipv4.ip_unprivileged_port_start=1024"
        );
        let lock = std::env::temp_dir().join("azure-double-hosts-file-test.lock");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                panic!("another test holds /etc/hosts; run with --test-threads=1")
            }
            Err(error) => panic!("could not claim /etc/hosts: {error}"),
        }
        let scratch = Scratch::new("hosts-file");
        chown(scratch.path(), Some(USER), Some(USER)).expect("the scratch directory is given away");
        Self {
            lock,
            hosts: fs::read(HOSTS).expect("/etc/hosts is readable"),
            scratch,
        }
    }

    /// Installs a copy of the executable, owned by root, the way a release installs
    /// `azure-double`, so the capability goes on the copy, not on the build output.
    fn install(&self) -> PathBuf {
        let directory = self.scratch.path().join("bin");
        fs::create_dir(&directory).expect("the bin directory is created");
        let program = directory.join("azure-double");
        fs::copy(BIN, &program).expect("the executable is copied");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
            .expect("the copy is executable");
        program
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if fs::read(HOSTS).ok().as_deref() != Some(&self.hosts) {
            let _ = fs::write(HOSTS, &self.hosts);
        }
        let _ = fs::remove_file(&self.lock);
    }
}

/// The operator's root in the system trust store, removed again when dropped.
struct TrustedRoot {
    anchor: PathBuf,
    rebuild: (&'static str, &'static [&'static str]),
}

impl TrustedRoot {
    fn add(operator: &OperatorAuthority) -> Self {
        let (anchors, rebuild): (&str, (&'static str, &'static [&'static str])) =
            if Path::new("/usr/sbin/update-ca-certificates").exists() {
                (
                    "/usr/local/share/ca-certificates",
                    ("update-ca-certificates", &[]),
                )
            } else {
                (
                    "/etc/pki/ca-trust/source/anchors",
                    ("update-ca-trust", &["extract"]),
                )
            };
        let anchor = Path::new(anchors).join("azure-double-hosts-file-test.crt");
        let pem = pem::encode(&pem::Pem::new(
            "CERTIFICATE",
            operator.certificate().as_ref().to_vec(),
        ));
        fs::write(&anchor, pem).expect("the anchor is written");
        let trusted = Self { anchor, rebuild };
        let (program, args) = trusted.rebuild;
        let updated = run({
            let mut command = Command::new(program);
            command.args(args).stdin(Stdio::null());
            command
        });
        assert!(updated.status.success(), "{}", report(&updated));
        trusted
    }
}

impl Drop for TrustedRoot {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.anchor);
        let (program, args) = self.rebuild;
        let _ = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output();
    }
}
