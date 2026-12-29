//! Runs `azure-double start` with and without `--bind`, and checks which addresses each listener
//! accepts connections on, what readiness reports about them, and the warning that an address
//! beyond loopback gets.
//!
//! The portal serves the management API, which has no authentication, so it stays on
//! `127.0.0.1` whatever `--bind` says (CWE-306, missing authentication for a critical function).
//! The tests that connect to another address run on Linux, where all of 127.0.0.0/8 reaches this
//! machine. Linux probes also check who owns the listening socket: a successful connection can
//! reach a different process on the same numerical port. A service on another address can also
//! have the portal's port number, so the portal is told apart by its answer. The tests that need
//! `::1` first check whether this machine has it, and the ones that can check the other outcome
//! when it doesn't, so a run in a container without IPv6 covers it.

use crate::support::child;
use crate::support::instance;
use std::cell::RefCell;
use std::fs;
use std::io::ErrorKind;
use std::net::{Ipv6Addr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
#[cfg(target_os = "linux")]
use std::{collections::HashSet, io, net::IpAddr, path::Path};

#[cfg(target_os = "linux")]
use rustix::io::Errno;
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
use socket2::{Domain, Protocol, Socket, Type};

use child::Child;
#[cfg(target_os = "linux")]
use child::HANG_LIMIT;
use instance::{run_start, start_command};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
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
    child: RefCell<Child>,
    ready: Value,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        Self::spawn(start_command(BIN, args))
    }

    /// [`Server::start`], with an empty state directory named for `test`, for HTTPS listeners
    /// whose certificate comes from the installation root.
    fn start_https(test: &str, args: &[&str]) -> Self {
        let mut command = start_command(BIN, args);
        command.env("XDG_STATE_HOME", state_home(test));
        Self::spawn(command)
    }

    fn spawn(mut command: Command) -> Self {
        let mut child = Child::spawn(command.args(["--output", "json"]));
        let ready = child.ready();
        Self {
            child: RefCell::new(child),
            ready,
        }
    }

    /// Stops the server and returns what it wrote to standard error.
    #[cfg(target_os = "linux")]
    fn stop(mut self) -> String {
        self.child.get_mut().stop()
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

    fn accepts(&self, address: &str, entry: &Value) -> bool {
        let mut child = self.child.borrow_mut();
        let target_port = port(entry);
        assert_child_running(&mut child, address, target_port);
        let accepted = probe_child(child.id(), address, target_port);
        assert_child_running(&mut child, address, target_port);
        accepted
    }

    /// Whether the service of `entry` accepts connections at `address`. The operating system picks
    /// each port 0 on its own address, so services on different addresses can get one port number.
    /// When another service reports `address` and that port, it holds them, and no other listener
    /// can have them, so a connection there reaches that other service.
    #[cfg(target_os = "linux")]
    fn service_accepts(&self, address: &str, entry: &Value) -> bool {
        let anothers = self.ready["hosts"]
            .as_array()
            .expect("readiness hosts")
            .iter()
            .any(|host| {
                host["service"] != entry["service"]
                    && port(host) == port(entry)
                    && host["bind"]
                        .as_array()
                        .is_some_and(|bind| bind.contains(&json!(address)))
            });
        self.accepts(address, entry) && !anothers
    }

    /// Whether this server's portal answers at `address` on `port`. The operating system can give
    /// a service on another address the portal's port number, so a listener the child owns there
    /// isn't necessarily the portal. Only the portal serves the management API, so this compares
    /// what the child's listener there answers with the portal's own answer at 127.0.0.1. A
    /// listener the child doesn't own isn't the portal.
    #[cfg(target_os = "linux")]
    fn portal_answers(&self, address: &str, port: u16) -> bool {
        let mut child = self.child.borrow_mut();
        let pid = child.id();
        let portal = self::port(self.hosts()[0]);
        assert_child_running(&mut child, address, port);
        let listing = management_answer(pid, "127.0.0.1", portal).expect("the portal listens");
        assert_eq!(listing.status, 200, "{}", listing.text());
        let answers = management_answer(pid, address, port)
            .is_some_and(|answer| answer.status == listing.status && answer.body == listing.body);
        assert_child_running(&mut child, address, port);
        answers
    }
}

/// What the child's listener at `address` on `port` answers to a request for the management API,
/// or `None` when no listener of the child's accepts the connection.
#[cfg(target_os = "linux")]
fn management_answer(pid: u32, address: &str, port: u16) -> Option<instance::Answer> {
    connect_to_child(pid, address, port).map(|stream| {
        instance::send_on(
            stream,
            &format!("127.0.0.1:{port}"),
            "GET",
            "/api/management",
            &[],
            b"",
        )
    })
}

fn assert_child_running(child: &mut Child, address: &str, port: u16) {
    let pid = child.id();
    match child.try_wait() {
        Ok(None) => {}
        Ok(Some(status)) => panic!("child {pid} exited ({status}) while probing {address}:{port}"),
        Err(error) => panic!("cannot check child {pid} while probing {address}:{port}: {error}"),
    }
}

fn state_path(test: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bind-{test}"))
}

/// An empty state home for one test, openable only by its owner.
fn state_home(test: &str) -> PathBuf {
    let state_home = state_path(test);
    if state_home.exists() {
        fs::remove_dir_all(&state_home).expect("the old state is removable");
    }
    fs::create_dir_all(&state_home).expect("the state home is created");
    #[cfg(unix)]
    fs::set_permissions(&state_home, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    state_home
}

fn port(entry: &Value) -> u16 {
    entry["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .unwrap_or_else(|| panic!("{entry} has a port"))
}

#[cfg(not(target_os = "linux"))]
fn probe_child(_pid: u32, address: &str, port: u16) -> bool {
    TcpStream::connect((address, port)).is_ok()
}

#[cfg(target_os = "linux")]
fn probe_child(pid: u32, address: &str, port: u16) -> bool {
    connect_to_child(pid, address, port).is_some()
}

/// A connection to `address` on `port`, if the listener that accepts it belongs to the child.
/// Nothing is sent on it before ownership is known, so another process's listener on that port
/// can't hold up or fool a probe.
#[cfg(target_os = "linux")]
fn connect_to_child(pid: u32, address: &str, port: u16) -> Option<TcpStream> {
    let ip = address.parse::<IpAddr>().expect("a numeric probe address");
    let target = std::net::SocketAddr::new(ip, port);
    match TcpStream::connect_timeout(&target, HANG_LIMIT) {
        Ok(stream) => listener_is_owned(pid, ip, port, read_tcp_table).then_some(stream),
        Err(error)
            if error.kind() == ErrorKind::ConnectionRefused
                || (ip == Ipv6Addr::LOCALHOST
                    && (ipv6_family_unavailable(&error)
                        || matches!(
                            error.kind(),
                            ErrorKind::AddrNotAvailable | ErrorKind::NetworkUnreachable
                        ))) =>
        {
            None
        }
        Err(error) => panic!("cannot probe {target} for child {pid}: {error}"),
    }
}

#[cfg(target_os = "linux")]
fn ipv6_family_unavailable(error: &io::Error) -> bool {
    error.raw_os_error() == Some(Errno::AFNOSUPPORT.raw_os_error())
}

/// A missing `tcp6` table is expected only if the kernel also rejects creating an IPv6 socket.
#[cfg(target_os = "linux")]
fn tcp6_table(
    table: io::Result<String>,
    ipv6_socket: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<String>> {
    match table {
        Err(missing) if missing.kind() == ErrorKind::NotFound => match ipv6_socket() {
            Err(error) if ipv6_family_unavailable(&error) => Ok(None),
            Ok(()) => Err(missing),
            Err(error) => Err(error),
        },
        other => other.map(Some),
    }
}

#[cfg(target_os = "linux")]
fn read_tcp_table(path: &Path, ipv6: bool) -> io::Result<Option<String>> {
    let table = fs::read_to_string(path);
    if !ipv6 {
        return table.map(Some);
    }
    tcp6_table(table, || {
        Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP)).map(drop)
    })
}

/// Attribute a successful connection to a listening inode, not just a numerical port.
#[cfg(target_os = "linux")]
fn listener_is_owned(
    pid: u32,
    ip: IpAddr,
    port: u16,
    read_table: impl Fn(&Path, bool) -> io::Result<Option<String>>,
) -> bool {
    let process = PathBuf::from(format!("/proc/{pid}"));
    let sockets = child_sockets(&process);
    let net = process.join("net");
    let mut matching = HashSet::new();
    let mut matching_owned = false;
    let mut child_listens_on_port = false;
    let mut child_v6_wildcard = false;
    for (file, ipv6) in [("tcp", false), ("tcp6", true)] {
        let path = net.join(file);
        let table = read_table(&path, ipv6)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let Some(table) = table else { continue };
        for line in table.lines().skip(1) {
            let mut columns = line.split_ascii_whitespace();
            let local = columns.nth(1).expect("a local address in the TCP table");
            if columns.nth(1).expect("a TCP socket state") != "0A" {
                continue; // Only LISTEN sockets, not connections or TIME_WAIT entries.
            }
            let (address, hex_port) = local.split_once(':').expect("a TCP address and port");
            if u16::from_str_radix(hex_port, 16).expect("a hexadecimal TCP port") != port {
                continue;
            }
            let inode = columns.nth(5).expect("a listening socket inode");
            let owned = sockets.contains(inode);
            child_listens_on_port |= owned;
            let address = proc_ip(address, ipv6);
            if address == ip || (address.is_unspecified() && address.is_ipv4() == ip.is_ipv4()) {
                // A paginated procfs read can repeat a row when other listeners change.
                // Count distinct sockets, not rows or ownership flags.
                matching.insert(
                    inode
                        .parse::<std::num::NonZeroU64>()
                        .expect("a matching listener has a nonzero inode"),
                );
                matching_owned |= owned;
            } else if ip.is_ipv4() && address == IpAddr::V6(Ipv6Addr::UNSPECIFIED) {
                child_v6_wildcard |= owned;
            }
        }
    }
    assert!(
        child_listens_on_port,
        "no TCP listener observed on port {port} for child {pid} while probing {ip}"
    );

    // An IPv4 listener takes precedence. Without one, procfs cannot tell us whether the child's
    // `::` socket accepted the IPv4 connection or is IPv6-only. Don't turn that ambiguity into
    // a passing negative check.
    match matching.len() {
        1 => matching_owned,
        0 if !child_v6_wildcard => false,
        _ => panic!("ambiguous TCP listener for {ip}:{port} probing child {pid}"),
    }
}

#[cfg(target_os = "linux")]
fn child_sockets(process: &Path) -> HashSet<String> {
    let fd = process.join("fd");
    fs::read_dir(&fd)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", fd.display()))
        .filter_map(|entry| {
            let path = entry.expect("read a child descriptor entry").path();
            match fs::read_link(&path) {
                Ok(target) => target
                    .to_str()
                    .and_then(|target| target.strip_prefix("socket:[")?.strip_suffix(']'))
                    .map(str::to_owned),
                // A short-lived accepted connection may close during enumeration. The child's
                // listening sockets stay open for the lifetime of the fixture.
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => panic!("cannot inspect {}: {error}", path.display()),
            }
        })
        .collect()
}

/// Procfs prints TCP addresses as one or four native-endian 32-bit words.
#[cfg(target_os = "linux")]
fn proc_ip(address: &str, ipv6: bool) -> IpAddr {
    let word = |hex| {
        u32::from_str_radix(hex, 16)
            .expect("a hexadecimal TCP address word")
            .to_ne_bytes()
    };
    if ipv6 {
        assert_eq!(address.len(), 32, "invalid TCPv6 address {address}");
        let mut octets = [0; 16];
        for (index, octets) in octets.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let start = 8 * index;
            *octets = word(&address[start..start + 8]);
        }
        let ip = Ipv6Addr::from(octets);
        ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4)
    } else {
        assert_eq!(address.len(), 8, "invalid TCPv4 address {address}");
        word(address).into()
    }
}

/// Whether this machine has the IPv6 loopback address `::1`.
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

#[test]
fn readiness_lists_opt_in_listeners_after_the_default_listeners() {
    let server = Server::start(&[
        "--devops-port",
        "0",
        "--blob-port",
        "0",
        "--queue-port",
        "0",
        "--app-configuration-port",
        "0",
    ]);
    let services: Vec<_> = server.ready["hosts"]
        .as_array()
        .expect("readiness hosts")
        .iter()
        .map(|entry| &entry["service"])
        .collect();
    assert_eq!(
        services,
        [
            "portal",
            "resourceManager",
            "authority",
            "graph",
            "keyVault",
            "devOps",
            "blob",
            "queue",
            "appConfiguration",
        ],
        "{}",
        server.ready
    );
}

#[cfg(target_os = "linux")]
#[test]
fn every_listener_stays_on_127_0_0_1_by_default() {
    let server = Server::start(&[]);
    for entry in server.hosts() {
        assert!(server.accepts("127.0.0.1", entry), "{entry}");
        assert!(!server.accepts("127.0.0.2", entry), "{entry}");
        assert!(!server.accepts("::1", entry), "{entry}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn bind_moves_every_service_but_the_portal() {
    let server = Server::start(&["--bind", "127.0.0.2"]);
    let hosts = server.hosts();
    let (portal, services) = hosts.split_first().expect("the portal comes first");
    assert_eq!(portal["bind"], json!(["127.0.0.1"]), "{portal}");
    assert!(server.accepts("127.0.0.1", portal), "{portal}");
    assert!(server.portal_answers("127.0.0.1", port(portal)), "{portal}");
    assert!(
        !server.portal_answers("127.0.0.2", port(portal)),
        "{portal}"
    );
    for (service, entry) in SERVICES[1..].iter().zip(services) {
        assert_eq!(entry["bind"], json!(["127.0.0.2"]), "{entry}");
        assert_eq!(entry["host"], "127.0.0.2", "{entry}");
        assert_eq!(
            server.ready["endpoints"][service],
            format!("http://127.0.0.2:{}/", port(entry)),
            "{}",
            server.ready
        );
        assert!(server.accepts("127.0.0.2", entry), "{entry}");
        assert!(!server.service_accepts("127.0.0.1", entry), "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, "", "a loopback address needs no warning");
}

/// A service that `--bind` moves to 127.0.0.2 can get the port number the portal has on
/// 127.0.0.1, since the operating system picks each port 0 on its own address. `start` refuses to
/// give the portal and a service one port, so each service's own port stands in for that
/// collision: the child owns a listener on 127.0.0.2 at that port number, and it isn't the portal.
#[cfg(target_os = "linux")]
#[test]
fn a_service_with_the_portals_port_number_on_another_address_isnt_the_portal() {
    let server = Server::start(&["--bind", "127.0.0.2"]);
    let hosts = server.hosts();
    let (portal, services) = hosts.split_first().expect("the portal comes first");
    for entry in services {
        let mut collided = (*portal).clone();
        collided["port"] = entry["port"].clone();
        assert!(server.accepts("127.0.0.2", &collided), "{collided}");
        assert!(!server.portal_answers("127.0.0.2", port(entry)), "{entry}");
    }
}

/// Another process's listener at the portal's port number on another address isn't the portal.
/// This one is the test's own: the kernel accepts the connection, and nothing ever answers on it,
/// so the check must decide without sending it a request. Waiting for an answer would panic after
/// the bounded read timeout instead of returning.
#[cfg(target_os = "linux")]
#[test]
fn a_silent_listener_of_another_process_at_the_portals_port_isnt_the_portal() {
    let server = Server::start(&[]);
    let portal = port(server.hosts()[0]);
    let address = "127.0.12.2";
    let _silent = TcpListener::bind((address, portal)).expect("a listener at the portal's port");
    TcpStream::connect((address, portal)).expect("the silent listener accepts a connection");
    assert!(!server.portal_answers(address, portal), "{portal}");
}

/// Each `--bind` adds an address, and every listener it moves listens on each one, on one port.
#[cfg(target_os = "linux")]
#[test]
fn bind_is_repeatable() {
    let server = Server::start(&["--bind", "127.0.0.2", "--bind", "127.0.0.3"]);
    for entry in &server.hosts()[1..] {
        assert_eq!(entry["bind"], json!(["127.0.0.2", "127.0.0.3"]), "{entry}");
        assert_eq!(entry["host"], "127.0.0.2", "{entry}");
        assert!(server.accepts("127.0.0.2", entry), "{entry}");
        assert!(server.accepts("127.0.0.3", entry), "{entry}");
        assert!(!server.service_accepts("127.0.0.1", entry), "{entry}");
    }
}

/// A connection to the portal's address on the portal's port reaches the portal, even when a
/// service on another address has the same port number. The portal's own port stands in for that
/// collision, because `start` can't be told to make it. A service that does listen on 127.0.0.1
/// is still found there.
#[cfg(target_os = "linux")]
#[test]
fn a_service_with_the_portals_port_number_isnt_found_at_the_portals_address() {
    let server = Server::start(&["--bind", "127.0.0.2"]);
    let hosts = server.hosts();
    for entry in &hosts[1..] {
        let mut collided = (*entry).clone();
        collided["port"] = hosts[0]["port"].clone();
        assert!(server.accepts("127.0.0.1", &collided), "{collided}");
        assert!(
            !server.service_accepts("127.0.0.1", &collided),
            "{collided}"
        );
    }

    let unmoved = Server::start(&[]);
    for entry in &unmoved.hosts()[1..] {
        assert!(unmoved.service_accepts("127.0.0.1", entry), "{entry}");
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
    assert!(server.accepts("127.0.0.3", entry), "{entry}");
    assert!(!server.service_accepts("127.0.0.2", entry), "{entry}");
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
        assert!(server.accepts("127.0.0.1", entry), "{entry}");
        assert!(server.accepts("127.0.0.2", entry), "{entry}");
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
        assert!(server.accepts("127.0.0.1", entry), "{entry}");
        assert_eq!(server.accepts("::1", entry), ipv6, "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, warning("0.0.0.0") + &warning("::"));
}

/// A client can resolve `localhost` to `::1` before `127.0.0.1`, as Debian's `/etc/hosts` does,
/// so a listener whose origin names `localhost` listens on both when this machine has `::1`.
#[test]
fn a_localhost_origin_also_listens_on_ipv6_loopback() {
    let ipv6 = has_ipv6_loopback();
    let server = Server::start_https("localhost", &["--graph-origin", "https://localhost:0"]);
    let hosts = server.hosts();
    let graph = hosts[3];
    assert_eq!(graph["host"], "localhost", "{graph}");
    assert!(server.accepts("127.0.0.1", graph), "{graph}");
    if ipv6 {
        assert_eq!(graph["bind"], json!(["127.0.0.1", "::1"]), "{graph}");
        assert!(server.accepts("::1", graph), "{graph}");
    } else {
        assert_eq!(graph["bind"], json!(["127.0.0.1"]), "{graph}");
    }
    for entry in [hosts[0], hosts[1], hosts[2], hosts[4]] {
        assert_eq!(entry["bind"], json!(["127.0.0.1"]), "{entry}");
    }
}

/// `--bind` names every address a listener it moves listens on, so `::1` isn't added.
#[test]
fn bind_replaces_the_ipv6_loopback_of_a_localhost_origin() {
    let address = if cfg!(target_os = "linux") {
        "127.0.0.2"
    } else {
        "127.0.0.1"
    };
    let server = Server::start_https(
        "localhost-bind",
        &["--graph-origin", "https://localhost:0", "--bind", address],
    );
    let graph = server.hosts()[3];
    assert_eq!(graph["bind"], json!([address]), "{graph}");
    assert!(server.accepts(address, graph), "{graph}");
    assert!(!server.accepts("::1", graph), "{graph}");
}

#[test]
fn concrete_local_dns_origins_but_not_numeric_origins_add_ipv6_loopback() {
    let server = Server::start_https(
        "concrete-local-name",
        &[
            "--key-vault-origin",
            "https://Contoso.Vault.Azure-Double.LocalHost:0",
            "--graph-origin",
            "https://127.0.0.1:0",
        ],
    );
    let hosts = server.hosts();
    let (graph, vault) = (hosts[3], hosts[4]);
    assert_eq!(vault["host"], "contoso.vault.azure-double.localhost");
    let ipv6 = has_ipv6_loopback();
    let vault_bind = if ipv6 {
        json!(["127.0.0.1", "::1"])
    } else {
        json!(["127.0.0.1"])
    };
    assert_eq!(vault["bind"], vault_bind, "{vault}");
    assert_eq!(server.accepts("::1", vault), ipv6, "{vault}");
    assert_eq!(graph["bind"], json!(["127.0.0.1"]), "{graph}");
    assert!(!server.accepts("::1", graph), "{graph}");
}

#[cfg(target_os = "linux")]
#[test]
fn status_does_not_probe_a_named_queue_origin_at_an_unadvertised_address() {
    let test = "queue-named-status";
    let server = Server::start_https(
        test,
        &[
            "--queue-origin",
            "https://queue.azure-double.localhost:0",
            "--bind",
            "127.0.0.2",
        ],
    );
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("the portal origin");
    let output = Command::new(BIN)
        .args(["status", "--portal", portal, "--output", "json"])
        .env("XDG_STATE_HOME", state_path(test))
        .output()
        .expect("status runs");
    let report: Value = serde_json::from_slice(&output.stdout).expect("a JSON status report");
    let certificate = report["checks"]
        .as_array()
        .expect("status checks")
        .iter()
        .find(|check| check["name"] == "served certificates")
        .expect("the certificate check");
    assert_eq!(certificate["state"], "unknown", "{certificate}");
    assert_eq!(report["ready"], false, "{report}");
    assert_eq!(output.status.code(), Some(1), "{report}");
}

#[cfg(target_os = "linux")]
#[test]
fn status_checks_the_certificate_and_reports_an_unreachable_queue_origin() {
    let test = "queue-status";
    let server = Server::start_https(
        test,
        &[
            "--queue-origin",
            "https://localhost:0",
            "--bind",
            "127.0.0.2",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let portal = endpoints["portal"].as_str().expect("the portal origin");
    let queue = endpoints["queue"].as_str().expect("the queue origin");

    let output = Command::new(BIN)
        .args(["status", "--portal", portal, "--output", "json"])
        .env("XDG_STATE_HOME", state_path(test))
        .output()
        .expect("status runs");
    let report: Value = serde_json::from_slice(&output.stdout).expect("a JSON status report");
    assert_eq!(output.status.code(), Some(1), "{report}");
    let checks = report["checks"].as_array().expect("status checks");
    let check = |name: &str| {
        checks
            .iter()
            .find(|check| check["name"] == name)
            .unwrap_or_else(|| panic!("missing check for {name}: {report}"))
    };
    let queue_port = queue.trim_end_matches('/').rsplit(':').next().unwrap();
    let certificate = check("served certificates");
    assert_eq!(certificate["state"], "ready", "{certificate}");
    assert!(
        certificate["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(&format!("localhost on port {queue_port}"))),
        "{certificate}"
    );
    let gap = check("queue");
    assert_eq!(gap["state"], "gap", "{gap}");
    assert_eq!(gap["addresses"], json!(["127.0.0.2"]), "{gap}");
    assert!(
        gap["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("--bind 127.0.0.1")),
        "{gap}"
    );

    let api = instance::send(port(server.hosts()[0]), "GET", "/api/status", &[], b"");
    assert_eq!(api.status, 200, "{}", api.text());
    let binds = api.json();
    assert_eq!(binds["bindAddresses"]["portal"], json!(["127.0.0.1"]));
    assert_eq!(binds["bindAddresses"]["queue"], json!(["127.0.0.2"]));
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
            assert!(server.accepts("::1", entry), "{entry}");
        }
        assert_eq!(server.stop(), "", "a loopback address needs no warning");
    } else {
        let (status, stdout, stderr) = run_start(BIN, &["--bind", "::1"]);
        assert_eq!(status.code(), Some(1), "{stderr}");
        assert_eq!(stdout, "");
        assert!(
            stderr.starts_with("The Resource Manager listener can't listen on ::1: ")
                && stderr.ends_with(". Choose an address this machine has with --bind.\n"),
            "{stderr}"
        );
    }
}

/// 192.0.2.1 is reserved for documentation (RFC 5737), but a machine can still have it or let a
/// program listen on an address it lacks. The test first requires that this machine refuses it,
/// and is skipped when it doesn't.
#[expect(
    clippy::print_stderr,
    reason = "A skipped test says why in its output."
)]
#[test]
fn an_address_this_machine_lacks_is_explained_with_the_bind_option() {
    match TcpListener::bind(("192.0.2.1", 0)) {
        Err(error) if error.kind() == ErrorKind::AddrNotAvailable => {}
        other => {
            eprintln!("skipped: this machine doesn't report 192.0.2.1 as unavailable: {other:?}");
            return;
        }
    }
    let (status, stdout, stderr) = run_start(BIN, &["--bind", "192.0.2.1"]);
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    assert!(
        stderr.starts_with("The Resource Manager listener can't listen on 192.0.2.1: ")
            && stderr.ends_with(". Choose an address this machine has with --bind.\n"),
        "{stderr}"
    );
}

/// The port may be free on 127.0.0.1, so the message names the address where it's taken.
#[test]
fn a_port_in_use_on_a_bind_address_is_explained_with_that_address() {
    let address = if has_ipv6_loopback() {
        "::1"
    } else {
        "127.0.0.2"
    };
    let taken = TcpListener::bind((address, 0)).expect("a free port");
    let port = taken.local_addr().expect("a bound address").port();
    let (status, stdout, stderr) = run_start(
        BIN,
        &["--bind", address, "--key-vault-port", &port.to_string()],
    );
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    assert_eq!(
        stderr,
        format!(
            "Port {port} on {address} is already in use, so the Key Vault listener can't start. \
             Stop the program that uses it, or choose another port with --key-vault-port.\n"
        )
    );
}

#[test]
fn a_bind_address_is_an_ip_address() {
    for address in ["localhost", "[::1]", "127.0.0.1:7401", "256.0.0.1", ""] {
        let (status, stdout, stderr) = run_start(BIN, &["--bind", address]);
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

/// The warning `start` writes for a portal bind address that other machines can reach.
#[cfg(target_os = "linux")]
fn portal_warning(address: &str) -> String {
    format!(
        "Warning: --portal-bind {address} lets any machine that reaches this address use the \
         portal and its management API, which have no authentication. In a container, publish \
         its port only on the host's loopback address, as in -p 127.0.0.1:7400:7400.\n"
    )
}

/// `--portal-bind 127.0.0.1` keeps the portal where it is, with no warning.
#[test]
fn portal_bind_accepts_loopback() {
    let server = Server::start(&["--portal-bind", "127.0.0.1"]);
    let portal = server.hosts()[0];
    assert_eq!(portal["bind"], json!(["127.0.0.1"]), "{portal}");
    assert_eq!(portal["host"], "127.0.0.1", "{portal}");
}

/// `--portal-bind` moves only the portal's listener.
#[cfg(target_os = "linux")]
#[test]
fn portal_bind_moves_only_the_portal() {
    let server = Server::start(&["--portal-bind", "0.0.0.0"]);
    let hosts = server.hosts();
    let (portal, services) = hosts.split_first().expect("the portal comes first");
    assert_eq!(portal["bind"], json!(["0.0.0.0"]), "{portal}");
    // Clients on this machine reach every address through loopback.
    assert_eq!(portal["host"], "127.0.0.1", "{portal}");
    assert!(server.accepts("127.0.0.1", portal), "{portal}");
    assert!(server.accepts("127.0.0.2", portal), "{portal}");
    for entry in services {
        assert_eq!(entry["bind"], json!(["127.0.0.1"]), "{entry}");
        assert!(server.accepts("127.0.0.1", entry), "{entry}");
        assert!(!server.accepts("127.0.0.2", entry), "{entry}");
    }
    let stderr = server.stop();
    assert_eq!(stderr, portal_warning("0.0.0.0"));
}

/// The image's command binds every address for both options, and `start` warns about each.
#[cfg(target_os = "linux")]
#[test]
fn portal_bind_beyond_loopback_warns() {
    let server = Server::start(&["--bind", "0.0.0.0", "--portal-bind", "0.0.0.0"]);
    let portal = server.hosts()[0];
    assert_eq!(portal["bind"], json!(["0.0.0.0"]), "{portal}");
    let stderr = server.stop();
    assert_eq!(
        stderr,
        format!(
            "Warning: --bind 0.0.0.0 lets any machine that reaches this address call the \
             emulated services.\n{}",
            portal_warning("0.0.0.0")
        )
    );
}

/// A portal on every address still answers management requests only when they name a loopback
/// host, as a published port's do, and refuses one that names another address.
#[cfg(target_os = "linux")]
#[test]
fn the_management_api_on_every_address_answers_only_loopback_names() {
    let server = Server::start(&["--portal-bind", "0.0.0.0"]);
    let port = port(server.hosts()[0]);
    let named = format!("127.0.0.1:{port}");
    let answered = instance::send_to(
        "127.0.0.2",
        &named,
        port,
        "GET",
        "/api/management",
        &[],
        b"",
    );
    assert_eq!(answered.status, 200, "{}", answered.text());
    let other = format!("127.0.0.2:{port}");
    let refused = instance::send_to(
        "127.0.0.2",
        &other,
        port,
        "GET",
        "/api/management",
        &[],
        b"",
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(
        refused.json()["error"]["code"],
        "HostRefused",
        "{}",
        refused.text()
    );
}

/// A portal bind address is `0.0.0.0`, `::`, `127.0.0.1`, or `::1`, given once. The portal's page
/// needs its management API, which answers only requests that name a loopback host.
#[test]
fn a_portal_bind_address_is_one_address_the_management_api_answers() {
    for (args, problem) in [
        (
            vec!["--portal-bind", "localhost"],
            "Invalid portal bind address \"localhost\".",
        ),
        (
            vec!["--portal-bind", "::ffff:0.0.0.0"],
            "Give --portal-bind the IPv4 form of the IPv4-mapped address \"::ffff:0.0.0.0\".",
        ),
        (
            vec!["--portal-bind", "127.0.0.2"],
            "Give --portal-bind 0.0.0.0, ::, 127.0.0.1, or ::1, not \"127.0.0.2\".",
        ),
        (
            vec!["--portal-bind", "192.0.2.1"],
            "Give --portal-bind 0.0.0.0, ::, 127.0.0.1, or ::1, not \"192.0.2.1\".",
        ),
        (
            vec!["--portal-bind", "0.0.0.0", "--portal-bind", "127.0.0.1"],
            "Give --portal-bind once. It is given again with \"127.0.0.1\".",
        ),
    ] {
        let (status, stdout, stderr) = run_start(BIN, &args);
        assert_eq!(status.code(), Some(2), "{args:?}: {stderr}");
        assert_eq!(stdout, "", "{args:?}");
        assert_eq!(
            stderr,
            format!("{problem} Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
    }
}

/// An IPv4-mapped IPv6 address names an IPv4 address, which `--bind` takes in its IPv4 form.
#[test]
fn a_bind_address_isnt_ipv4_mapped() {
    for address in ["::ffff:127.0.0.1", "::ffff:0.0.0.0"] {
        let (status, stdout, stderr) = run_start(BIN, &["--bind", address]);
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
        let (status, stdout, stderr) = run_start(BIN, &args);
        assert_eq!(status.code(), Some(2), "{args:?}: {stderr}");
        assert_eq!(stdout, "", "{args:?}");
        assert_eq!(
            stderr,
            format!("{problem} Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
    }
}

/// Check which child accepts connections when both servers are running.
#[cfg(target_os = "linux")]
#[test]
fn parallel_servers_keep_connections_on_their_own_addresses() {
    let (default, other) = std::thread::scope(|scope| {
        let default = scope.spawn(|| Server::start(&[]));
        let other = scope.spawn(|| Server::start(&["--bind", "127.0.0.2", "--bind", "127.0.0.3"]));
        (
            default.join().expect("the default server starts"),
            other.join().expect("the other server starts"),
        )
    });
    for entry in default.hosts() {
        assert!(default.accepts("127.0.0.1", entry), "{entry}");
        assert!(!default.accepts("127.0.0.2", entry), "{entry}");
    }
    for entry in &other.hosts()[1..] {
        assert!(other.accepts("127.0.0.2", entry), "{entry}");
        assert!(other.accepts("127.0.0.3", entry), "{entry}");
        assert!(!other.service_accepts("127.0.0.1", entry), "{entry}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_same_port_listener_is_not_reachable_through_the_wrong_process() {
    let server = Server::start(&["--bind", "127.0.10.1", "--bind", "127.0.10.3"]);
    let entry = server.hosts()[1];
    // Keep the foreign listener open on the child's port, without reserving or releasing the
    // child's socket. These addresses are distinct from those used by the other bind cases.
    let foreign =
        TcpListener::bind(("127.0.10.2", port(entry))).expect("same-port foreign listener");
    let foreign_addr = foreign.local_addr().expect("foreign listener address");
    let _foreign_connection = TcpStream::connect(foreign_addr).expect("foreign listener answers");
    assert!(
        server.accepts("127.0.10.1", entry),
        "intended listener: {entry}"
    );
    assert!(
        server.accepts("127.0.10.3", entry),
        "second child listener: {entry}"
    );
    assert!(
        !server.accepts("127.0.10.2", entry),
        "unexpected child listener: {entry}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_negative_probe_rejects_an_exited_child() {
    let mut server = Server::start(&[]);
    let target_port = port(server.hosts()[0]);
    // Keep the forbidden endpoint bound but not listening, so no peer can answer it once the
    // child exits. The child still selected its own port at startup.
    let address = "127.0.10.4";
    let target =
        std::net::SocketAddr::new(address.parse().expect("a numeric address"), target_port);
    let quiet_socket =
        Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).expect("an IPv4 socket");
    quiet_socket
        .bind(&target.into())
        .expect("bind without listening");

    server.child.get_mut().stop();
    let refusal =
        TcpStream::connect(target).expect_err("the negative endpoint refuses a connection");
    assert_eq!(refusal.kind(), ErrorKind::ConnectionRefused);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert!(!server.accepts(address, server.hosts()[0]));
    }));
    let failure = result.expect_err("the negative probe passed after the child exited");
    assert!(
        failure
            .downcast_ref::<String>()
            .is_some_and(|message| message.contains("exited") && message.contains("while probing")),
        "expected the probe to report the child's exit, got {failure:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn repeated_procfs_rows_do_not_add_listeners() {
    let address = std::net::Ipv4Addr::new(127, 0, 11, 1);
    let peer = std::net::Ipv4Addr::new(127, 0, 11, 2);
    let server = Server::start(&["--bind", "127.0.11.1"]);
    let pid = server.child.borrow().id();
    let target_port = port(server.hosts()[1]);
    let foreign = TcpListener::bind((peer, target_port)).expect("same-port foreign listener");
    let _intended = TcpStream::connect((address, target_port)).expect("the child answers");
    let _foreign = TcpStream::connect(foreign.local_addr().unwrap()).expect("the peer answers");
    let tcp = fs::read_to_string(format!("/proc/{pid}/net/tcp")).expect("the kernel TCP table");
    let endpoint = |ip: std::net::Ipv4Addr| {
        format!("{:08X}:{target_port:04X}", u32::from_ne_bytes(ip.octets()))
    };
    let row = |ip| {
        let local = endpoint(ip);
        tcp.lines()
            .find(|row| {
                let mut fields = row.split_ascii_whitespace();
                fields.nth(1) == Some(local.as_str()) && fields.nth(1) == Some("0A")
            })
            .expect("a real listener row")
    };
    let owned_row = row(address);
    let foreign_row = row(peer);
    let sockets = child_sockets(&PathBuf::from(format!("/proc/{pid}")));
    assert!(sockets.contains(owned_row.split_ascii_whitespace().nth(9).unwrap()));
    assert!(!sockets.contains(foreign_row.split_ascii_whitespace().nth(9).unwrap()));
    let probe = |ip, extra| {
        listener_is_owned(pid, IpAddr::V4(ip), target_port, |path, ipv6| {
            if ipv6 {
                read_tcp_table(path, ipv6)
            } else {
                Ok(Some(format!("{}\n{extra}\n", tcp.trim_end())))
            }
        })
    };
    // Reproduce a repeated row without depending on where a kernel read splits its output.
    assert!(probe(address, owned_row));
    assert!(!probe(peer, foreign_row));
    // Distinct inodes for the same endpoint remain ambiguous, regardless of ownership.
    let competing = foreign_row.replace(&endpoint(peer), &endpoint(address));
    let failure = std::panic::catch_unwind(|| probe(address, &competing))
        .expect_err("distinct listeners must remain ambiguous");
    assert!(
        failure
            .downcast_ref::<String>()
            .is_some_and(|message| message.contains("ambiguous TCP listener"))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn only_a_confirmed_unavailable_ipv6_family_allows_a_missing_tcp6_table() {
    let missing = || Err(io::Error::from(ErrorKind::NotFound));
    let unsupported = || {
        Err(io::Error::from_raw_os_error(
            Errno::AFNOSUPPORT.raw_os_error(),
        ))
    };
    // Keep the child, TCP connection, IPv4 table and descriptor scan real. Simulate only
    // the absent TCPv6 proc entry and the kernel's address-family error.
    let server = Server::start(&[]);
    let port = port(server.hosts()[0]);
    let address = std::net::Ipv4Addr::LOCALHOST;
    let _stream = TcpStream::connect((address, port)).expect("the IPv4 endpoint answers");
    assert!(listener_is_owned(
        server.child.borrow().id(),
        IpAddr::V4(address),
        port,
        |path, ipv6| if ipv6 {
            tcp6_table(missing(), unsupported)
        } else {
            read_tcp_table(path, ipv6)
        }
    ));
    assert_eq!(
        tcp6_table(missing(), || Ok(()))
            .expect_err("IPv6 exists")
            .kind(),
        ErrorKind::NotFound
    );
    let denied = || io::Error::from(ErrorKind::PermissionDenied);
    assert_eq!(
        tcp6_table(Err(denied()), unsupported)
            .expect_err("unreadable procfs")
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        tcp6_table(missing(), || Err(denied()))
            .expect_err("unconfirmed IPv6 absence")
            .kind(),
        ErrorKind::PermissionDenied
    );
}
