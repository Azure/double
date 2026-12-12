//! Checks, inside a Linux container, that `azure-double hosts apply` lets an unmodified `curl`
//! reach Azure Double at `graph.microsoft.com`, and that `hosts remove` gives back the container's
//! `/etc/hosts` byte for byte. The tests change `/etc/hosts`, the system trust store, and port
//! 443, so they build only with the `hosts-file` feature, refuse to run outside a container or as
//! a user other than root, and must run one at a time with the network turned off:
//!
//! ```text
//! cargo test -p azure-double-provider-example --features hosts-file --test hosts_file -- --test-threads=1
//! ```
//!
//! They run the `azure-double-example` executable, which is Azure Double's runtime with the
//! example provider added, because the example provider's routes echo the `Host` header a client
//! sends. The `hosts` command and the listeners are the same code in `azure-double`.

#![cfg(target_os = "linux")]

#[path = "support/https.rs"]
mod support;

use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use support::{BIN, OperatorAuthority, Scratch, Server};

const HOSTS: &str = "/etc/hosts";
const GRAPH: &str = "graph.microsoft.com";
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
/// curl's exit code when it can't resolve the host name.
const COULD_NOT_RESOLVE: i32 = 6;

/// After `hosts apply`, a plain `curl https://graph.microsoft.com/`, with no option that names an
/// address or a certificate, reaches the Microsoft Graph listener: the system resolver reads the
/// new entry and the system trust store holds the operator's root. Before `apply` and after
/// `remove`, the name doesn't resolve, which shows the network is off and the entry did the work.
/// A user without root is refused and changes nothing.
#[test]
fn an_unmodified_client_reaches_the_listener_by_its_public_name() {
    let claim = Claim::new();
    let original = fs::read(HOSTS).expect("/etc/hosts is readable");
    let before = curl(&claim.scratch, "/");
    assert_eq!(
        before.status.code(),
        Some(COULD_NOT_RESOLVE),
        "before apply, {GRAPH} doesn't resolve; is the network off? {}",
        report(&before)
    );

    let operator = OperatorAuthority::new();
    let _trust = TrustedRoot::add(&operator);
    let graph = operator.issue_files(&claim.scratch, GRAPH);
    let server = Server::start(&claim.scratch, &graph);
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal origin")
        .to_owned();
    assert_eq!(
        server.ready["endpoints"]["graph"],
        "https://graph.microsoft.com/"
    );

    let mut refused = hosts(&claim.scratch, &["apply", "--portal", &portal]);
    refused.uid(65534).gid(65534);
    let refused = refused.output().expect("azure-double-example starts");
    assert_eq!(refused.status.code(), Some(1), "{}", report(&refused));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("sudo "), "{stderr}");
    assert_eq!(fs::read(HOSTS).expect("readable"), original);

    let applied = hosts(&claim.scratch, &["apply", "--portal", &portal])
        .output()
        .expect("azure-double-example starts");
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    let written = fs::read_to_string(HOSTS).expect("/etc/hosts is text");
    assert!(
        written
            .lines()
            .any(|line| line.split_whitespace().eq(["127.0.0.1", GRAPH])),
        "{written}"
    );

    let reached = curl(&claim.scratch, "/");
    assert_eq!(reached.status.code(), Some(0), "{}", report(&reached));
    assert_eq!(
        String::from_utf8_lossy(&reached.stdout),
        "404 127.0.0.1 0",
        "curl gets the listener's answer from 127.0.0.1 and trusts its certificate"
    );
    assert_eq!(
        fs::read(claim.scratch.path().join("body")).expect("curl wrote the body"),
        b"Not found.\n"
    );
    let echoed = curl(&claim.scratch, "/example/v1.0/graph/host");
    assert_eq!(echoed.status.code(), Some(0), "{}", report(&echoed));
    assert_eq!(String::from_utf8_lossy(&echoed.stdout), "200 127.0.0.1 0");
    assert_eq!(
        fs::read(claim.scratch.path().join("body")).expect("curl wrote the body"),
        GRAPH.as_bytes(),
        "the listener saw the public name in the Host header"
    );

    let removed = hosts(&claim.scratch, &["remove"])
        .output()
        .expect("azure-double-example starts");
    assert_eq!(removed.status.code(), Some(0), "{}", report(&removed));
    assert_eq!(
        fs::read(HOSTS).expect("readable"),
        original,
        "remove restores /etc/hosts byte for byte"
    );
    let after = curl(&claim.scratch, "/");
    assert_eq!(
        after.status.code(),
        Some(COULD_NOT_RESOLVE),
        "{}",
        report(&after)
    );
}

/// Runs `curl -sS -o <scratch>/body -w '<status> <address> <verify result>' https://graph.microsoft.com<path>`:
/// a plain request with curl's own resolver and trust store, and no option that names either.
fn curl(scratch: &Scratch, path: &str) -> Output {
    Command::new("curl")
        .args(["-sS", "--max-time", "20", "-o"])
        .arg(scratch.path().join("body"))
        .args(["-w", "%{http_code} %{remote_ip} %{ssl_verify_result}"])
        .arg(format!("https://{GRAPH}{path}"))
        .env_remove("CURL_CA_BUNDLE")
        .env_remove("SSL_CERT_FILE")
        .env_remove("SSL_CERT_DIR")
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy")
        .stdin(Stdio::null())
        .output()
        .expect("curl starts")
}

/// Runs `azure-double-example hosts <args>` against `/etc/hosts`.
fn hosts(scratch: &Scratch, args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command
        .arg("hosts")
        .args(args)
        .env("XDG_STATE_HOME", scratch.path())
        .stdin(Stdio::null());
    command
}

fn report(output: &Output) -> String {
    format!(
        "status {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The test's claim on the container's `/etc/hosts` and trust store, which restores
/// `/etc/hosts` when dropped, even when a step panics. Creating it fails outside a container,
/// as a user other than root, or when another test holds the claim.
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
        Self {
            lock,
            hosts: fs::read(HOSTS).expect("/etc/hosts is readable"),
            scratch: Scratch::new("hosts-file"),
        }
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
        trusted.rebuild();
        trusted
    }

    fn rebuild(&self) {
        let (program, args) = self.rebuild;
        let rebuilt = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("the rebuild command starts");
        assert!(rebuilt.status.success(), "{}", report(&rebuilt));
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
