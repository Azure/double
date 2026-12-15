//! Runs `azure-double start` and checks which address each listener accepts connections on, and
//! what readiness reports about it.
//!
//! The tests that connect to another loopback address run on Linux, where all of 127.0.0.0/8
//! reaches this machine.

use std::io::{BufRead, BufReader, Read};
#[cfg(target_os = "linux")]
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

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

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        let mut child = start_command(args)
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
        Self { child, ready }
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

/// `start` with `args`, and port 0 for every listener.
fn start_command(args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command
        .arg("start")
        .args(["--portal-port", "0", "--resource-manager-port", "0"])
        .args(["--authority-port", "0", "--graph-port", "0"])
        .args(["--key-vault-port", "0"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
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
    }
}
