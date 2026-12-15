//! Runs `azure-double start` with and without `--bind`, and checks which addresses each listener
//! accepts connections on, what readiness reports about them, and the warning that an address
//! beyond loopback gets.
//!
//! The portal serves the management API, which has no authentication, so it stays on
//! `127.0.0.1` whatever `--bind` says (CWE-306, missing authentication for a critical function).
//! The tests that connect to another address run on Linux, where all of 127.0.0.0/8 reaches this
//! machine. The tests that need `::1` first check whether this machine has it, and the ones that
//! can check the other outcome when it doesn't, so a run in a container without IPv6 covers it.

use std::io::{BufRead, BufReader, Read};
#[cfg(target_os = "linux")]
use std::net::{Ipv6Addr, TcpStream};
use std::net::{TcpListener, UdpSocket};
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
/// The services `start` reports, in order.
const SERVICES: [&str; 5] = [
    "portal",
    "resourceManager",
    "authority",
    "graph",
    "keyVault",
];
/// The warning `start` writes for an address that other machines can reach.
#[cfg(target_os = "linux")]
fn warning(address: &str) -> String {
    format!(
        "Warning: --bind {address} lets any machine that reaches this address call the emulated \
         services. The portal and the management API stay on 127.0.0.1.\n"
    )
}

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    ready: Value,
    _ports: Vec<UdpSocket>,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        Self::spawn(start_command(args))
    }

    /// [`Server::start`], with an empty state directory named for `test`, for HTTPS listeners
    /// whose certificate comes from the installation root.
    #[cfg(target_os = "linux")]
    fn start_https(test: &str, args: &[&str]) -> Self {
        let (mut command, ports) = start_command(args);
        command.env("XDG_STATE_HOME", state_home(test));
        Self::spawn((command, ports))
    }

    fn spawn((mut command, ports): (Command, Vec<UdpSocket>)) -> Self {
        let mut child = command
            .args(["--output", "json"])
            .spawn()
            .expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let stderr = stop(&mut child);
                panic!("the server printed no first line ({other:?}); standard error: {stderr}");
            }
        };
        let ready = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self {
            child,
            ready,
            _ports: ports,
        }
    }

    /// Stops the server and returns what it wrote to standard error.
    #[cfg(target_os = "linux")]
    fn stop(mut self) -> String {
        stop(&mut self.child)
    }

    /// Each service's `hosts` entry, in [`SERVICES`] order.
    fn hosts(&self) -> Vec<&Value> {
        SERVICES
            .iter()
            .map(|service| {
                self.ready["hosts"]
                    .as_array()
                    .and_then(|hosts| hosts.iter().find(|host| host["service"] == *service))
                    .unwrap_or_else(|| panic!("no {service} entry in {}", self.ready))
            })
            .collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Kills `child` and returns what it wrote to standard error.
fn stop(child: &mut Child) -> String {
    let _ = child.kill();
    let _ = child.wait();
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    stderr
}

/// `start` with distinct test ports, including origins whose port is zero.
fn start_command(args: &[&str]) -> (Command, Vec<UdpSocket>) {
    let mut args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    let mut ports = Vec::new();
    let mut command = Command::new(BIN);
    command.arg("start");
    for (port, origin) in [
        ("--portal-port", None),
        ("--resource-manager-port", Some("--resource-manager-origin")),
        ("--authority-port", Some("--authority-origin")),
        ("--graph-port", Some("--graph-origin")),
        ("--key-vault-port", Some("--key-vault-origin")),
    ] {
        if !set_test_port(&mut args, port, &mut ports)
            && origin.is_none_or(|origin| !set_test_port(&mut args, origin, &mut ports))
        {
            command.args([port, &test_port(&mut ports).to_string()]);
        }
    }
    set_test_port(&mut args, "--managed-identity-origin", &mut ports);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    (command, ports)
}

fn set_test_port(args: &mut [String], option: &str, ports: &mut Vec<UdpSocket>) -> bool {
    let Some(index) = args.iter().position(|arg| arg == option) else {
        return false;
    };
    let value = &mut args[index + 1];
    if let Some(origin) = value.strip_suffix(":0") {
        *value = format!("{origin}:{}", test_port(ports));
    } else if value == "0" {
        *value = test_port(ports).to_string();
    }
    true
}

/// A wildcard TCP bind finds an available port across addresses. Keeping the same UDP port
/// prevents another test from selecting that number after TCP hands it to the child process.
/// UDP and TCP have separate port spaces, so the reservation doesn't prevent the child's bind.
fn test_port(ports: &mut Vec<UdpSocket>) -> u16 {
    for _ in 0..32 {
        let available = TcpListener::bind(("0.0.0.0", 0)).expect("a TCP test port is available");
        let port = available
            .local_addr()
            .expect("the socket has an address")
            .port();
        match UdpSocket::bind(("0.0.0.0", port)) {
            Ok(reservation) => {
                ports.push(reservation);
                return port;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {}
            Err(error) => panic!("the test port can't be reserved: {error}"),
        }
    }
    panic!("no distinct test port was available after 32 attempts");
}

/// Runs `start` with `args` for a command that's expected to stop before it's ready, and returns
/// its status, standard output, and standard error.
fn run_start(args: &[&str]) -> (ExitStatus, String, String) {
    let (mut command, _ports) = start_command(args);
    let child = command.spawn().expect("azure-double starts");
    let (sender, receiver) = mpsc::channel();
    let id = child.id();
    thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    let Ok(output) = receiver.recv_timeout(HANG_LIMIT) else {
        panic!("azure-double (process {id}) did not exit within {HANG_LIMIT:?}");
    };
    let output = output.expect("the output is readable");
    (
        output.status,
        String::from_utf8(output.stdout).expect("standard output is UTF-8"),
        String::from_utf8(output.stderr).expect("standard error is UTF-8"),
    )
}

/// An empty state home for one test, openable only by its owner.
#[cfg(target_os = "linux")]
fn state_home(test: &str) -> PathBuf {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let state_home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bind-{test}"));
    if state_home.exists() {
        fs::remove_dir_all(&state_home).expect("the old state is removable");
    }
    fs::create_dir_all(&state_home).expect("the state home is created");
    fs::set_permissions(&state_home, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    state_home
}

fn port(entry: &Value) -> u16 {
    entry["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .unwrap_or_else(|| panic!("{entry} has a port"))
}

/// Whether a connection to `address` on the entry's port succeeds.
#[cfg(target_os = "linux")]
fn accepts(address: &str, entry: &Value) -> bool {
    TcpStream::connect((address, port(entry))).is_ok()
}

/// Whether this machine has the IPv6 loopback address `::1`.
#[cfg(target_os = "linux")]
fn has_ipv6_loopback() -> bool {
    TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok()
}

#[test]
fn readiness_lists_each_host_with_its_port_and_address() {
    let server = Server::start(&[]);
    for (service, entry) in SERVICES.iter().zip(server.hosts()) {
        assert_eq!(entry["scheme"], "http", "{entry}");
        let host = if *service == "portal" {
            "127.0.0.1"
        } else {
            "localhost"
        };
        assert_eq!(entry["host"], host, "{entry}");
        assert_eq!(entry["bind"], json!(["127.0.0.1"]), "{entry}");
        assert_eq!(
            server.ready["endpoints"][service],
            format!("http://{host}:{}/", port(entry)),
            "{}",
            server.ready
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn every_listener_stays_on_127_0_0_1_by_default() {
    let server = Server::start(&[]);
    for entry in server.hosts() {
        assert!(accepts("127.0.0.1", entry), "{entry}");
        assert!(!accepts("127.0.0.2", entry), "{entry}");
        assert!(!accepts("::1", entry), "{entry}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn bind_moves_every_service_but_the_portal() {
    let server = Server::start(&["--bind", "127.0.0.2"]);
    let hosts = server.hosts();
    let (portal, services) = hosts.split_first().expect("the portal comes first");
    assert_eq!(portal["bind"], json!(["127.0.0.1"]), "{portal}");
    assert!(accepts("127.0.0.1", portal), "{portal}");
    assert!(!accepts("127.0.0.2", portal), "{portal}");
    for (service, entry) in SERVICES[1..].iter().zip(services) {
        assert_eq!(entry["bind"], json!(["127.0.0.2"]), "{entry}");
        assert_eq!(entry["host"], "127.0.0.2", "{entry}");
        assert_eq!(
            server.ready["endpoints"][service],
            format!("http://127.0.0.2:{}/", port(entry)),
            "{}",
            server.ready
        );
        assert!(accepts("127.0.0.2", entry), "{entry}");
        assert!(!accepts("127.0.0.1", entry), "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, "", "a loopback address needs no warning");
}

/// Each `--bind` adds an address, and every listener it moves listens on each one, on one port.
#[cfg(target_os = "linux")]
#[test]
fn bind_is_repeatable() {
    let server = Server::start(&["--bind", "127.0.0.2", "--bind", "127.0.0.3"]);
    for entry in &server.hosts()[1..] {
        assert_eq!(entry["bind"], json!(["127.0.0.2", "127.0.0.3"]), "{entry}");
        assert_eq!(entry["host"], "127.0.0.2", "{entry}");
        assert!(accepts("127.0.0.2", entry), "{entry}");
        assert!(accepts("127.0.0.3", entry), "{entry}");
        assert!(!accepts("127.0.0.1", entry), "{entry}");
    }
}

/// Released clients look for the managed identity endpoints only at the address its origin names,
/// so `--bind` doesn't move that listener.
#[cfg(target_os = "linux")]
#[test]
fn bind_leaves_the_managed_identity_listener_at_its_origin() {
    let server = Server::start(&[
        "--bind",
        "127.0.0.2",
        "--managed-identity-origin",
        "http://127.0.0.3:0",
    ]);
    let entry = server.ready["hosts"]
        .as_array()
        .and_then(|hosts| {
            hosts
                .iter()
                .find(|host| host["service"] == "managedIdentity")
        })
        .unwrap_or_else(|| panic!("no managedIdentity entry in {}", server.ready));
    assert_eq!(entry["host"], "127.0.0.3", "{entry}");
    assert_eq!(entry["bind"], json!(["127.0.0.3"]), "{entry}");
    assert!(accepts("127.0.0.3", entry), "{entry}");
    assert!(!accepts("127.0.0.2", entry), "{entry}");
    for entry in &server.hosts()[1..] {
        assert_eq!(entry["bind"], json!(["127.0.0.2"]), "{entry}");
    }
}

/// Every address includes the ones other machines reach, so `start` says what that exposes.
#[cfg(target_os = "linux")]
#[test]
fn binding_beyond_loopback_warns() {
    let server = Server::start(&["--bind", "0.0.0.0"]);
    let hosts = server.hosts();
    assert_eq!(hosts[0]["bind"], json!(["127.0.0.1"]), "{}", hosts[0]);
    for entry in &hosts[1..] {
        assert_eq!(entry["bind"], json!(["0.0.0.0"]), "{entry}");
        // Clients on this machine reach every address through loopback.
        assert_eq!(entry["host"], "127.0.0.1", "{entry}");
        assert!(accepts("127.0.0.1", entry), "{entry}");
        assert!(accepts("127.0.0.2", entry), "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, warning("0.0.0.0"));
}

/// An IPv6 socket accepts only IPv6 connections, so every IPv4 address and every IPv6 address can
/// share a port. On Linux, an IPv6 socket otherwise also takes the port on every IPv4 address.
/// Without IPv6 on the machine, `::` still binds, and only IPv4 clients can connect.
#[cfg(target_os = "linux")]
#[test]
fn every_ipv4_and_every_ipv6_address_share_a_port() {
    let ipv6 = has_ipv6_loopback();
    let server = Server::start(&["--bind", "0.0.0.0", "--bind", "::"]);
    for entry in &server.hosts()[1..] {
        assert_eq!(entry["bind"], json!(["0.0.0.0", "::"]), "{entry}");
        assert_eq!(entry["host"], "127.0.0.1", "{entry}");
        assert!(accepts("127.0.0.1", entry), "{entry}");
        assert_eq!(accepts("::1", entry), ipv6, "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, warning("0.0.0.0") + &warning("::"));
}

/// A client can resolve `localhost` to `::1` before `127.0.0.1`, as Debian's `/etc/hosts` does,
/// so a listener whose origin names `localhost` listens on both when this machine has `::1`.
#[cfg(target_os = "linux")]
#[test]
fn a_localhost_origin_also_listens_on_ipv6_loopback() {
    let ipv6 = has_ipv6_loopback();
    let server = Server::start_https("localhost", &["--graph-origin", "https://localhost:0"]);
    let hosts = server.hosts();
    let graph = hosts[3];
    assert_eq!(graph["host"], "localhost", "{graph}");
    assert!(accepts("127.0.0.1", graph), "{graph}");
    if ipv6 {
        assert_eq!(graph["bind"], json!(["127.0.0.1", "::1"]), "{graph}");
        assert!(accepts("::1", graph), "{graph}");
    } else {
        assert_eq!(graph["bind"], json!(["127.0.0.1"]), "{graph}");
    }
    for entry in [hosts[0], hosts[1], hosts[2], hosts[4]] {
        assert_eq!(entry["bind"], json!(["127.0.0.1"]), "{entry}");
    }
}

/// `--bind` names every address a listener it moves listens on, so `::1` isn't added.
#[cfg(target_os = "linux")]
#[test]
fn bind_replaces_the_ipv6_loopback_of_a_localhost_origin() {
    let server = Server::start_https(
        "localhost-bind",
        &[
            "--graph-origin",
            "https://localhost:0",
            "--bind",
            "127.0.0.2",
        ],
    );
    let graph = server.hosts()[3];
    assert_eq!(graph["bind"], json!(["127.0.0.2"]), "{graph}");
    assert!(accepts("127.0.0.2", graph), "{graph}");
    assert!(!accepts("::1", graph), "{graph}");
}

/// An address that `--bind` names must exist. Without IPv6, `::1` doesn't.
#[cfg(target_os = "linux")]
#[test]
fn binding_ipv6_loopback_needs_it() {
    if has_ipv6_loopback() {
        let server = Server::start(&["--bind", "::1"]);
        for (service, entry) in SERVICES[1..].iter().zip(&server.hosts()[1..]) {
            assert_eq!(entry["bind"], json!(["::1"]), "{entry}");
            assert_eq!(entry["host"], "[::1]", "{entry}");
            assert_eq!(
                server.ready["endpoints"][service],
                format!("http://[::1]:{}/", port(entry)),
                "{}",
                server.ready
            );
            assert!(accepts("::1", entry), "{entry}");
        }
        assert_eq!(server.stop(), "", "a loopback address needs no warning");
    } else {
        let (status, stdout, stderr) = run_start(&["--bind", "::1"]);
        assert_eq!(status.code(), Some(1), "{stderr}");
        assert_eq!(stdout, "");
        assert!(
            stderr.starts_with("The Resource Manager listener can't listen on ::1: ")
                && stderr.ends_with(". Choose an address this machine has with --bind.\n"),
            "{stderr}"
        );
    }
}

#[test]
fn a_bind_address_is_an_ip_address() {
    for address in ["localhost", "[::1]", "127.0.0.1:7401", "256.0.0.1", ""] {
        let (status, stdout, stderr) = run_start(&["--bind", address]);
        assert_eq!(status.code(), Some(2), "{address}: {stderr}");
        assert_eq!(stdout, "", "{address}");
        assert_eq!(
            stderr,
            format!(
                "Invalid bind address \"{address}\". Run 'azure-double start --help' for usage.\n"
            ),
            "{address}"
        );
    }
}

/// An IPv4-mapped IPv6 address names an IPv4 address, which `--bind` takes in its IPv4 form.
#[test]
fn a_bind_address_isnt_ipv4_mapped() {
    for address in ["::ffff:127.0.0.1", "::ffff:0.0.0.0"] {
        let (status, stdout, stderr) = run_start(&["--bind", address]);
        assert_eq!(status.code(), Some(2), "{address}: {stderr}");
        assert_eq!(stdout, "", "{address}");
        assert_eq!(
            stderr,
            format!(
                "Give --bind the IPv4 form of the IPv4-mapped address \"{address}\". \
                 Run 'azure-double start --help' for usage.\n"
            ),
            "{address}"
        );
    }
}

/// Two addresses that overlap can't share a port, so `start` refuses them before it binds any.
#[test]
fn bind_addresses_must_not_overlap() {
    for (args, problem) in [
        (
            ["--bind", "127.0.0.2", "--bind", "127.0.0.2"],
            "--bind 127.0.0.2 is given twice.",
        ),
        (
            ["--bind", "0.0.0.0", "--bind", "127.0.0.2"],
            "--bind 0.0.0.0 covers --bind 127.0.0.2, since 0.0.0.0 is every IPv4 address on this \
             machine. Give only one of them.",
        ),
        (
            ["--bind", "::1", "--bind", "::"],
            "--bind :: covers --bind ::1, since :: is every IPv6 address on this machine. Give \
             only one of them.",
        ),
    ] {
        let (status, stdout, stderr) = run_start(&args);
        assert_eq!(status.code(), Some(2), "{args:?}: {stderr}");
        assert_eq!(stdout, "", "{args:?}");
        assert_eq!(
            stderr,
            format!("{problem} Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
    }
}

/// Another test's listener must not answer a connection this server is expected to refuse.
#[cfg(target_os = "linux")]
#[test]
fn parallel_servers_keep_connections_on_their_own_addresses() {
    let (default, other) = thread::scope(|scope| {
        let default = scope.spawn(|| Server::start(&[]));
        let other = scope.spawn(|| Server::start(&["--bind", "127.0.0.2", "--bind", "127.0.0.3"]));
        (
            default.join().expect("the default server starts"),
            other.join().expect("the other server starts"),
        )
    });
    for entry in default.hosts() {
        assert!(accepts("127.0.0.1", entry), "{entry}");
        assert!(!accepts("127.0.0.2", entry), "{entry}");
    }
    for entry in &other.hosts()[1..] {
        assert!(accepts("127.0.0.2", entry), "{entry}");
        assert!(accepts("127.0.0.3", entry), "{entry}");
        assert!(!accepts("127.0.0.1", entry), "{entry}");
    }
}
