//! Runs `azure-double certificate trust`, `untrust`, and `rotate` against the system trust store
//! of the container the tests run in. They change that trust store, so they build only with the
//! `trust-store` feature, refuse to run outside a container or as a user other than root, and
//! must run one at a time:
//!
//! ```text
//! cargo test -p azure-double --features trust-store --test trust_store -- --test-threads=1
//! ```
//!
//! Each test compares the type, mode, and contents of every file and link in every trust store
//! before and after, which catches every change a hash of them would.

#![cfg(target_os = "linux")]

#[path = "support/trust_stores.rs"]
mod trust_stores;

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use trust_stores::{changes, trust_stores};

/// Where a supported system keeps the certificates a person adds, the bundle it builds, and the
/// command that rebuilds its stores.
struct System {
    anchors: &'static str,
    bundle: &'static str,
    rebuild: (&'static str, &'static [&'static str]),
}

const DEBIAN: System = System {
    anchors: "/usr/local/share/ca-certificates",
    bundle: "/etc/ssl/certs/ca-certificates.crt",
    rebuild: ("update-ca-certificates", &[]),
};

const FEDORA: System = System {
    anchors: "/etc/pki/ca-trust/source/anchors",
    bundle: "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    rebuild: ("update-ca-trust", &["extract"]),
};

/// The build time every rebuild in these tests uses. p11-kit, which `update-ca-trust` runs,
/// writes the time it runs into each entry of the Java keystore it builds, unless
/// `SOURCE_DATE_EPOCH` names a time. The tests rebuild the stores with this time before they
/// look and pass it to every command, so a comparison sees only certificate changes.
const BUILD_TIME: (&str, &str) = ("SOURCE_DATE_EPOCH", "1");

/// One test's claim on the container's trust store. Creating it fails when another test holds
/// it, so tests that run at once fail instead of mixing their changes.
struct TrustStoreClaim {
    lock: PathBuf,
    state_home: PathBuf,
}

impl TrustStoreClaim {
    fn new(test: &str) -> Self {
        assert!(
            Path::new("/run/.containerenv").exists() || Path::new("/.dockerenv").exists(),
            "trust-store tests change the system trust store, so they run only in a container"
        );
        let user = Command::new("id").arg("-u").output().expect("id starts");
        assert_eq!(
            String::from_utf8_lossy(&user.stdout).trim(),
            "0",
            "trust-store tests run as root"
        );
        let lock = std::env::temp_dir().join("azure-double-trust-store-test.lock");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                panic!("another test holds the trust store; run with --test-threads=1")
            }
            Err(error) => panic!("could not claim the trust store: {error}"),
        }
        // From here on, dropping the claim releases the lock, even when a step below panics.
        let claim = Self {
            lock,
            state_home: PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("trust-{test}")),
        };
        if claim.state_home.exists() {
            fs::remove_dir_all(&claim.state_home).expect("the old state is removable");
        }
        fs::create_dir_all(&claim.state_home).expect("the state home is created");
        fs::set_permissions(&claim.state_home, fs::Permissions::from_mode(0o700))
            .expect("mode 0700");
        let (program, args) = system().rebuild;
        let rebuilt = Command::new(program)
            .args(args)
            .env(BUILD_TIME.0, BUILD_TIME.1)
            .stdin(Stdio::null())
            .output()
            .expect("the rebuild command starts");
        assert!(
            rebuilt.status.success(),
            "{}",
            String::from_utf8_lossy(&rebuilt.stderr)
        );
        claim
    }

    fn certificate(&self, command: &str) -> Output {
        self.run(&["certificate", command], &[])
    }

    fn run(&self, args: &[&str], variables: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_azure-double"))
            .args(args)
            .env_remove("SUDO_UID")
            .env("XDG_STATE_HOME", &self.state_home)
            .env(BUILD_TIME.0, BUILD_TIME.1)
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .output()
            .expect("azure-double starts")
    }

    fn state(&self) -> PathBuf {
        self.state_home.join("azure-double")
    }

    fn published_certificate(&self) -> String {
        fs::read_to_string(self.state().join("installation-root-certificate.pem"))
            .expect("the published certificate")
    }
}

impl Drop for TrustStoreClaim {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock);
    }
}

fn system() -> &'static System {
    if Path::new(DEBIAN.anchors).is_dir() {
        &DEBIAN
    } else if Path::new(FEDORA.anchors).is_dir() {
        &FEDORA
    } else {
        panic!("the container has no supported trust store")
    }
}

/// The anchors `trust` added, by name.
fn anchors() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(system().anchors)
        .expect("the anchor directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .filter(|name| name.starts_with("azure-double-"))
        .collect();
    names.sort();
    names
}

/// The base64 body of a PEM certificate, which a bundle holds unchanged.
fn pem_body(pem: &str) -> String {
    pem.lines()
        .filter(|line| !line.starts_with("-----"))
        .collect()
}

fn bundle_holds(pem: &str) -> bool {
    let bundle = fs::read_to_string(system().bundle).expect("the system bundle");
    let bundle: String = bundle.lines().collect();
    bundle.contains(&pem_body(pem))
}

fn text(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).expect("UTF-8 output")
}

/// Checks that `output` succeeded and states the change, what it affects, and its undo, in that
/// order, before the result line.
fn assert_states_change_first(output: &Output, undo: &str) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<&str> = text(output).lines().collect();
    assert!(lines.len() >= 4, "{lines:?}");
    assert!(lines[0].starts_with("Change: "), "{lines:?}");
    assert!(lines[1].starts_with("Affects: "), "{lines:?}");
    assert!(lines[1].contains("this container"), "{lines:?}");
    assert!(lines[2].starts_with("Undo: "), "{lines:?}");
    assert!(lines[2].contains(undo), "{lines:?}");
}

/// The fingerprint in an anchor's name, `azure-double-root-<SHA-256 in hexadecimal>.crt`.
fn fingerprint(anchor: &str) -> &str {
    let fingerprint = anchor
        .strip_prefix("azure-double-root-")
        .and_then(|rest| rest.strip_suffix(".crt"))
        .unwrap_or_default();
    assert!(
        fingerprint.len() == 64
            && fingerprint
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{anchor} is not named for a SHA-256 fingerprint"
    );
    fingerprint
}

#[test]
fn trust_stores_change_only_when_a_command_says_so() {
    let claim = TrustStoreClaim::new("none");
    let before = trust_stores();
    assert_eq!(
        anchors(),
        Vec::<String>::new(),
        "the container starts without an anchor"
    );
    for (args, variables) in [
        (&["--help"][..], &[][..]),
        (&["--version"], &[]),
        (&["certificate", "--help"], &[]),
        (&["certificate", "env"], &[]),
        (&["certificate", "env"], &[]),
        (&["certificate", "untrust"], &[]),
        (&["certificate", "trust"], &[("SUDO_UID", "1000")]),
        (&["certificate", "rotate"], &[("SUDO_UID", "1000")]),
        (&["certificate", "trust", "--help"], &[]),
        (&["portal", "--help"], &[]),
    ] {
        let output = claim.run(args, variables);
        assert!(
            output.status.code().is_some(),
            "{args:?} exits with a status"
        );
    }
    let untrust = claim.certificate("untrust");
    assert_eq!(untrust.status.code(), Some(0));
    assert!(
        text(&untrust).contains("Nothing changed"),
        "{}",
        text(&untrust)
    );
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn trust_then_untrust_restores_every_trust_store() {
    let claim = TrustStoreClaim::new("restore");
    let before = trust_stores();

    let trust = claim.certificate("trust");
    assert_states_change_first(&trust, "azure-double certificate untrust");
    let certificate = claim.published_certificate();
    let added = anchors();
    let [anchor] = added.as_slice() else {
        panic!("trust adds one anchor: {added:?}");
    };
    fingerprint(anchor);
    assert_eq!(
        fs::read_to_string(Path::new(system().anchors).join(anchor)).expect("the anchor"),
        certificate
    );
    assert!(
        bundle_holds(&certificate),
        "the system bundle holds the root"
    );
    assert_ne!(changes(&before, &trust_stores()), Vec::<String>::new());

    let untrust = claim.certificate("untrust");
    assert_states_change_first(&untrust, "azure-double certificate trust");
    assert_eq!(anchors(), Vec::<String>::new());
    assert!(!bundle_holds(&certificate));
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn trusting_again_changes_nothing() {
    let claim = TrustStoreClaim::new("again");
    let before = trust_stores();
    assert_eq!(claim.certificate("trust").status.code(), Some(0));
    let trusted = trust_stores();

    let again = claim.certificate("trust");
    assert_eq!(again.status.code(), Some(0));
    assert!(text(&again).contains("Nothing changed"), "{}", text(&again));
    assert_eq!(changes(&trusted, &trust_stores()), Vec::<String>::new());

    assert_eq!(claim.certificate("untrust").status.code(), Some(0));
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn rotate_leaves_exactly_one_root_with_a_new_fingerprint() {
    let claim = TrustStoreClaim::new("rotate");
    let before = trust_stores();
    assert_eq!(claim.certificate("trust").status.code(), Some(0));
    let old_certificate = claim.published_certificate();
    let old_root = fs::read(claim.state().join("installation-root.pem")).expect("the root");
    let old_anchors = anchors();

    let rotate = claim.certificate("rotate");
    assert_states_change_first(&rotate, "azure-double certificate untrust");
    let new_anchors = anchors();
    let [anchor] = new_anchors.as_slice() else {
        panic!("rotate leaves one anchor: {new_anchors:?}");
    };
    assert_ne!(fingerprint(anchor), fingerprint(&old_anchors[0]));
    let new_certificate = claim.published_certificate();
    assert_ne!(new_certificate, old_certificate);
    assert_eq!(
        fs::read_to_string(Path::new(system().anchors).join(anchor)).expect("the anchor"),
        new_certificate
    );
    assert_ne!(
        fs::read(claim.state().join("installation-root.pem")).expect("the root"),
        old_root
    );
    assert!(bundle_holds(&new_certificate));
    assert!(!bundle_holds(&old_certificate));

    assert_eq!(claim.certificate("untrust").status.code(), Some(0));
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}
