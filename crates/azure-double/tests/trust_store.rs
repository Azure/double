//! Runs `azure-double certificate trust`, `untrust`, and `rotate` against the system trust store
//! of the container the tests run in, and `azure-double status`, which reads that trust
//! store and the container's name resolution. It also runs `azure-double start` on a machine
//! that's ready for its addressing and on one that isn't, and checks that `start` prints the same
//! on both and changes nothing outside Azure Double's state. They change that trust store, so they
//! build only with the `trust-store` feature, refuse to run outside a container or as a user other
//! than root, and must run one at a time:
//!
//! ```text
//! cargo test -p azure-double --features trust-store --test trust_store -- --test-threads=1
//! ```
//!
//! Each test compares the type, mode, and contents of every file and link in every trust store
//! before and after, which catches every change a hash of them would.

#![cfg(target_os = "linux")]

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "../../../xtask/tests/support/executable.rs"]
mod executable;
#[expect(
    dead_code,
    reason = "these tests need only the process and its endpoints"
)]
#[path = "support/instance.rs"]
mod instance;
#[expect(
    dead_code,
    reason = "these tests need only a key and PEM files for a certificate"
)]
#[path = "support/root_certificate.rs"]
mod root_certificate;
#[path = "support/trust_stores.rs"]
mod trust_stores;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write as _};
use std::net::{IpAddr, ToSocketAddrs as _, UdpSocket};
use std::os::unix::fs::{PermissionsExt as _, chown};
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::panic;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::Duration;

use azure_double_tls::InstallationRoot;
use child::{Child, HANG_LIMIT};
use instance::Instance;
use serde_json::Value;
use trust_stores::{changes, snapshot, trust_stores};

/// Where Azure Linux 4 keeps the certificates a person adds, the bundle it builds, and the
/// command that rebuilds its stores.
struct System {
    anchors: &'static str,
    bundle: &'static str,
    rebuild: (&'static str, &'static [&'static str]),
    /// The rebuild program, by the path Azure Double runs it from.
    refresh: &'static str,
}

const AZURE_LINUX: System = System {
    anchors: "/etc/pki/ca-trust/source/anchors",
    bundle: "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    rebuild: ("update-ca-trust", &["extract"]),
    refresh: "/usr/bin/update-ca-trust",
};

/// The build time every rebuild in these tests uses. p11-kit, which `update-ca-trust` runs,
/// writes the time it runs into each entry of the Java keystore it builds, unless
/// `SOURCE_DATE_EPOCH` names a time. The tests rebuild the stores with this time before they
/// look and pass it to every command, so a comparison sees only certificate changes.
const BUILD_TIME: (&str, &str) = ("SOURCE_DATE_EPOCH", "1");

/// The result line of a command that only finishes an earlier command's rebuild.
const REBUILT: &str = "Rebuilt the system certificate bundle, which now matches the trust store.";

/// One test's claim on the container's trust store. Creating it fails when another test holds
/// it, so tests that run at once fail instead of mixing their changes. The claim is a lock on an
/// open file, which the system releases when the file closes, so a test that is killed doesn't
/// leave a claim that fails every later run.
struct TrustStoreClaim {
    _lock: fs::File,
    state_home: PathBuf,
}

impl TrustStoreClaim {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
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
        let path = std::env::temp_dir().join("azure-double-trust-store-test.lock");
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap_or_else(|error| panic!("could not open the trust store's claim: {error}"));
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                panic!("another test holds the trust store; run with --test-threads=1")
            }
            Err(fs::TryLockError::Error(error)) => {
                panic!("could not claim the trust store: {error}")
            }
        }
        // From here on, dropping the claim closes the file, which releases the lock, even when a
        // step below panics.
        let claim = Self {
            _lock: lock,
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
        self.command(args)
            .envs(variables.iter().copied())
            .output()
            .expect("azure-double starts")
    }

    /// The command that runs `azure-double` with `args`, with its state where the claim keeps
    /// it.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = unseeded::command(env!("CARGO_BIN_EXE_azure-double"));
        command
            .args(args)
            .env_remove("SUDO_UID")
            .env("XDG_STATE_HOME", &self.state_home)
            .env(BUILD_TIME.0, BUILD_TIME.1)
            .stdin(Stdio::null());
        command
    }

    fn state(&self) -> PathBuf {
        self.state_home.join("azure-double")
    }

    fn published_certificate(&self) -> String {
        fs::read_to_string(self.state().join("installation-root-certificate.pem"))
            .expect("the published certificate")
    }
}

/// Set in the copy of this test binary that holds the claim until it's killed.
const HOLDS_CLAIM: &str = "AZURE_DOUBLE_TEST_HOLDS_TRUST_STORE_CLAIM";
/// What that copy prints once it holds the claim.
const CLAIMED: &str = "claimed the trust store";

/// Starts a copy of this test binary that takes the claim and holds it, kills the copy, and takes
/// the claim again.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn a_killed_test_leaves_no_claim() {
    if std::env::var_os(HOLDS_CLAIM).is_some() {
        let _claim = TrustStoreClaim::new("claim-holder");
        io::stdout()
            .write_all(format!("{CLAIMED}\n").as_bytes())
            .expect("standard output is open");
        // Long enough for the test to kill this process, and an end for a copy nothing killed.
        thread::sleep(HANG_LIMIT * 6);
        return;
    }
    let mut holder = Child::spawn(
        Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", "a_killed_test_leaves_no_claim", "--nocapture"])
            .env(HOLDS_CLAIM, "1"),
    );
    // The harness can print the test's name on the same line, before the test prints.
    while !holder
        .line_within(HANG_LIMIT * 3)
        .trim_end()
        .ends_with(CLAIMED)
    {}
    let refused = panic::catch_unwind(|| TrustStoreClaim::new("claim-while-held"))
        .err()
        .expect("a claim succeeded while another process held the trust store");
    assert_eq!(
        refused.downcast_ref::<&str>(),
        Some(&"another test holds the trust store; run with --test-threads=1")
    );

    // Dropping the process kills it, so it runs no cleanup of its own.
    drop(holder);

    let _claim = TrustStoreClaim::new("claim-after-kill");
}

/// Stands in for the rebuild program while it lives: a script at the program's path counts
/// each run, then fails while `fail` exists, kills the command that ran it while `interrupt`
/// exists, or else runs the real program. Dropping it puts the real program back, even when a
/// test panics.
struct RefreshStandIn {
    program: PathBuf,
    real: PathBuf,
    runs: PathBuf,
    fail: PathBuf,
    interrupt: PathBuf,
}

impl RefreshStandIn {
    fn new(claim: &TrustStoreClaim) -> Self {
        let program = PathBuf::from(system().refresh);
        let real = program.with_extension("azure-double-test-real");
        let stand_in = Self {
            runs: claim.state_home.join("refresh-runs"),
            fail: claim.state_home.join("refresh-fails"),
            interrupt: claim.state_home.join("refresh-interrupts"),
            program,
            real,
        };
        fs::rename(&stand_in.program, &stand_in.real).expect("the rebuild program moves aside");
        executable::write_executable(
            &stand_in.program,
            &format!(
                "#!/bin/sh\necho run >> '{}'\nif [ -e '{}' ]; then\n  echo 'the rebuild fails for \
                 this test' >&2\n  exit 1\nfi\nif [ -e '{}' ]; then\n  kill -KILL \"$PPID\"\n  exit 1\n\
                 fi\nexec '{}' \"$@\"\n",
                stand_in.runs.display(),
                stand_in.fail.display(),
                stand_in.interrupt.display(),
                stand_in.real.display()
            ),
        );
        stand_in
    }

    fn failing(&self, fails: bool) {
        if fails {
            fs::write(&self.fail, "").expect("the failure switch is set");
        } else {
            fs::remove_file(&self.fail).expect("the failure switch is cleared");
        }
    }

    fn interrupting(&self, interrupts: bool) {
        if interrupts {
            fs::write(&self.interrupt, "").expect("the interruption switch is set");
        } else {
            fs::remove_file(&self.interrupt).expect("the interruption switch is cleared");
        }
    }

    fn runs(&self) -> usize {
        fs::read_to_string(&self.runs).map_or(0, |runs| runs.lines().count())
    }
}

impl Drop for RefreshStandIn {
    fn drop(&mut self) {
        let _ = fs::rename(&self.real, &self.program);
    }
}

fn system() -> &'static System {
    assert!(
        Path::new(AZURE_LINUX.anchors).is_dir(),
        "the Azure Linux 4 container has its trust store"
    );
    &AZURE_LINUX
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

/// Checks that `output` failed because the rebuild did, and that it says Azure Double removed the
/// anchor for the root it just published.
fn assert_undid_its_anchor(claim: &TrustStoreClaim, output: &Output) {
    assert_eq!(output.status.code(), Some(1), "{}", text(output));
    let root = InstallationRoot::load(&claim.state())
        .expect("the state is readable")
        .expect("the failed command keeps its installation root");
    let fingerprint = root.fingerprint().replace(':', "").to_ascii_lowercase();
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "{refresh} extract failed (exit status: 1):\nthe rebuild fails for this test\n\n\
             Azure Double removed {anchors}/azure-double-root-{fingerprint}.crt. Once {refresh} \
             extract works, run this command again; it rebuilds the bundle.\n",
            refresh = system().refresh,
            anchors = system().anchors,
        )
    );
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
        (&["status", "--portal", "http://127.0.0.1:1/"], &[]),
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

#[test]
fn untrust_after_a_failed_rebuild_rebuilds_before_it_succeeds() {
    let claim = TrustStoreClaim::new("retry");
    let before = trust_stores();
    assert_eq!(claim.certificate("trust").status.code(), Some(0));
    let certificate = claim.published_certificate();
    let refresh = RefreshStandIn::new(&claim);

    refresh.failing(true);
    let failed = claim.certificate("untrust");
    assert_eq!(
        failed.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert_eq!(refresh.runs(), 1, "untrust runs the rebuild once");
    assert!(
        bundle_holds(&certificate),
        "the failed rebuild leaves the root in the bundle"
    );

    refresh.failing(false);
    let retry = claim.certificate("untrust");
    assert_eq!(
        retry.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&retry.stderr)
    );
    assert_eq!(
        refresh.runs(),
        2,
        "the retry runs the rebuild before it succeeds: {}",
        text(&retry)
    );
    assert_eq!(anchors(), Vec::<String>::new());
    assert!(
        !bundle_holds(&certificate),
        "the retry removes the root from the bundle"
    );
    drop(refresh);
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());

    let again = claim.certificate("untrust");
    assert_eq!(again.status.code(), Some(0));
    assert!(text(&again).contains("Nothing changed"), "{}", text(&again));
}

#[test]
fn trust_undoes_its_change_when_the_rebuild_fails() {
    let claim = TrustStoreClaim::new("trust-fails");
    let before = trust_stores();
    let refresh = RefreshStandIn::new(&claim);

    refresh.failing(true);
    assert_undid_its_anchor(&claim, &claim.certificate("trust"));
    assert_eq!(refresh.runs(), 1, "trust runs the rebuild once");
    assert_eq!(anchors(), Vec::<String>::new());

    // No anchor remains, but the bundle might not match, so untrust rebuilds it.
    refresh.failing(false);
    let untrust = claim.certificate("untrust");
    assert_states_change_first(&untrust, "azure-double certificate trust");
    assert_eq!(text(&untrust).lines().last(), Some(REBUILT));
    assert_eq!(refresh.runs(), 2, "untrust runs the rebuild");
    drop(refresh);
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn rotate_undoes_its_anchor_when_the_rebuild_fails_and_a_retry_finishes() {
    let claim = TrustStoreClaim::new("rotate-fails");
    let before = trust_stores();
    assert_eq!(claim.certificate("trust").status.code(), Some(0));
    let old_certificate = claim.published_certificate();
    let refresh = RefreshStandIn::new(&claim);

    refresh.failing(true);
    assert_undid_its_anchor(&claim, &claim.certificate("rotate"));
    assert_eq!(refresh.runs(), 1, "rotate runs the rebuild once");
    assert_ne!(claim.published_certificate(), old_certificate);
    assert_eq!(anchors(), Vec::<String>::new());
    assert!(
        bundle_holds(&old_certificate),
        "the failed rebuild leaves the old root in the bundle"
    );

    refresh.failing(false);
    let retry = claim.certificate("rotate");
    assert_states_change_first(&retry, "azure-double certificate untrust");
    assert_eq!(refresh.runs(), 2, "the retry runs the rebuild");
    assert_eq!(anchors().len(), 1, "{:?}", anchors());
    assert!(bundle_holds(&claim.published_certificate()));
    assert!(!bundle_holds(&old_certificate));
    drop(refresh);

    assert_eq!(claim.certificate("untrust").status.code(), Some(0));
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn trust_finishes_the_rebuild_that_an_interrupted_trust_left() {
    let claim = TrustStoreClaim::new("trust-interrupted");
    let before = trust_stores();
    let refresh = RefreshStandIn::new(&claim);

    refresh.interrupting(true);
    let interrupted = claim.certificate("trust");
    assert_eq!(interrupted.status.signal(), Some(9), "trust is killed");
    let left = anchors();
    assert_eq!(left.len(), 1, "the interrupted trust leaves its anchor");
    let certificate = claim.published_certificate();
    assert!(!bundle_holds(&certificate), "the bundle isn't rebuilt yet");

    refresh.interrupting(false);
    let again = claim.certificate("trust");
    assert_states_change_first(&again, "azure-double certificate untrust");
    assert_eq!(text(&again).lines().last(), Some(REBUILT));
    assert_eq!(refresh.runs(), 2, "the next trust runs the rebuild");
    assert_eq!(anchors(), left);
    assert!(bundle_holds(&certificate));
    drop(refresh);

    assert_eq!(claim.certificate("untrust").status.code(), Some(0));
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn untrust_removes_every_root_azure_double_added() {
    let claim = TrustStoreClaim::new("two-roots");
    let before = trust_stores();
    let certificates = [(); 2].map(|()| {
        assert_eq!(claim.certificate("trust").status.code(), Some(0));
        let certificate = claim.published_certificate();
        fs::remove_dir_all(claim.state()).expect("the installation's state is removable");
        certificate
    });
    let added = anchors();
    assert_eq!(added.len(), 2, "{added:?}");
    for certificate in &certificates {
        assert!(bundle_holds(certificate));
    }

    let untrust = claim.certificate("untrust");
    assert_states_change_first(&untrust, "azure-double certificate trust");
    for anchor in &added {
        assert!(text(&untrust).contains(anchor), "{}", text(&untrust));
    }
    assert_eq!(
        text(&untrust).lines().last(),
        Some("Removed 2 Azure Double installation roots from the system trust store.")
    );
    assert_eq!(anchors(), Vec::<String>::new());
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

#[test]
fn a_user_other_than_root_changes_no_trust_store() {
    let claim = TrustStoreClaim::new("not-root");
    let before = trust_stores();
    // The user can write the state home, so a command that went on would create a root there.
    chown(&claim.state_home, Some(65534), Some(65534)).expect("the state home changes owner");
    for command in ["trust", "untrust", "rotate"] {
        let output = claim
            .command(&["certificate", command])
            .uid(65534)
            .gid(65534)
            .output()
            .expect("azure-double starts as another user");
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(text(&output), "", "{command}");
        // An instrumented build adds a line when this user can't write its coverage profile.
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).lines().next(),
            Some(
                format!(
                    "azure-double certificate {command} changes the system trust store, so it \
                     runs only as the root user."
                )
                .as_str()
            )
        );
    }
    chown(&claim.state_home, Some(0), Some(0)).expect("the state home is root's again");
    assert!(!claim.state().exists(), "no installation root is created");
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

/// A Debian CA tool a test puts at `tool`, and the anchor directory it created for it, if any.
/// Dropping it removes both.
struct LegacyTool<'a> {
    tool: &'a Path,
    anchors: Option<&'a Path>,
}

impl Drop for LegacyTool<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.tool);
        if let Some(anchors) = self.anchors {
            let _ = fs::remove_dir_all(anchors);
        }
    }
}

/// Panics while a guard holds a stand-in tool and its directory, both in a scratch directory, and
/// checks that the panic removed them. A guard with no directory leaves the directory alone.
#[test]
fn a_panic_removes_the_legacy_tool_and_its_directory() {
    // The failure this test triggers. Any other panic is passed on.
    struct Injected;
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("trust-legacy-tool-guard");
    if scratch.exists() {
        fs::remove_dir_all(&scratch).expect("the old scratch directory is removable");
    }
    let tool = scratch.join("update-ca-certificates");
    let anchors = scratch.join("ca-certificates");
    for created in [Some(anchors.as_path()), None] {
        fs::create_dir_all(&anchors).expect("the anchor directory");
        let failure = panic::catch_unwind(|| {
            let _added = LegacyTool {
                tool: &tool,
                anchors: created,
            };
            executable::write_executable(&tool, "#!/bin/sh\nexit 1\n");
            assert!(tool.exists(), "the stand-in tool is in place");
            panic::resume_unwind(Box::new(Injected));
        })
        .expect_err("the closure always fails");
        if !failure.is::<Injected>() {
            panic::resume_unwind(failure);
        }
        assert!(!tool.exists(), "the panic left the tool");
        assert_eq!(
            anchors.exists(),
            created.is_none(),
            "the guard removes the directory only when the test created it"
        );
    }
    fs::remove_dir_all(&scratch).expect("the scratch directory is removed");
}

#[test]
fn unavailable_azure_linux_tool_does_not_use_a_debian_tool() {
    let claim = TrustStoreClaim::new("unsupported");
    let before = trust_stores();
    let refresh = RefreshStandIn::new(&claim);
    // Keep the real AL4 tool for Drop to restore, but make its normal path unavailable.
    fs::remove_file(&refresh.program).expect("the stand-in is removed");
    let legacy = Path::new("/usr/sbin/update-ca-certificates");
    assert!(!legacy.exists(), "the AL4 image has no Debian CA tool");
    let legacy_anchors = Path::new("/usr/local/share/ca-certificates");
    // Removes what the test adds when it ends, even when a step below panics: a later run in
    // this container asserts that the Debian tool is absent.
    let added = LegacyTool {
        tool: legacy,
        anchors: (!legacy_anchors.exists()).then_some(legacy_anchors),
    };
    fs::create_dir_all(legacy_anchors).expect("the legacy anchor directory");
    let marker = claim.state_home.join("legacy-tool-ran");
    executable::write_executable(
        legacy,
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    );
    let staged = trust_stores();

    let outputs = ["trust", "untrust", "rotate"].map(|command| claim.certificate(command));
    let ran = marker.exists();
    let state_created = claim.state().exists();
    let changed = changes(&staged, &trust_stores());
    drop(added);
    assert!(!legacy.exists(), "the legacy tool is removed");
    drop(refresh);

    assert!(!ran, "no trust command runs a Debian CA tool on AL4");
    assert!(
        !state_created,
        "unsupported commands create no installation root"
    );
    for output in outputs {
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Azure Linux 4"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(changed, Vec::<String>::new());
    assert_eq!(changes(&before, &trust_stores()), Vec::<String>::new());
}

/// Runs `azure-double status` against the instance whose portal is at `portal` and
/// returns its exit code and its JSON report.
fn status(claim: &TrustStoreClaim, portal: &str) -> (Option<i32>, Value) {
    let output = claim.run(&["status", "--portal", portal, "--output", "json"], &[]);
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}: {}{}",
            text(&output),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code(), report)
}

fn checks(report: &Value) -> &Vec<Value> {
    report["checks"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of checks: {report}"))
}

/// Each check the report lists that isn't ready or not needed, as its subject and the command or
/// resolver setting that closes it.
fn gaps(report: &Value) -> Vec<(String, String)> {
    checks(report)
        .iter()
        .filter(|check| check["state"] != "ready" && check["state"] != "not needed")
        .map(|check| {
            (
                check["name"].as_str().unwrap_or_default().to_owned(),
                check["command"]
                    .as_str()
                    .or_else(|| check["setting"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
}

/// The command `status` names to start an instance where it looked: `command` with
/// `--portal-port` and the port of `portal`, which these tests never serve on the default port.
fn start_at(command: &str, portal: &str) -> String {
    let Some((_, port)) = portal.trim_end_matches('/').rsplit_once(':') else {
        panic!("a portal address with a port: {portal}");
    };
    format!("{command} --portal-port {port}")
}

/// The vault names of the default, as `status` names them, and one vault's name under them.
const DEFAULT_VAULTS: &str = "*.vault.azure-double.localhost";
const DEFAULT_VAULT_SAMPLE: &str = "azure-double-status.vault.azure-double.localhost";
const RESOLVER_SETTING: &str = "hosts: files myhostname";
const VAULTS_DOCS: &str = "https://github.com/Azure/double/blob/main/docs/services/key-vault/seed.md#before-you-create-a-vault";

/// The claim's installation root in the system trust store, which `certificate untrust` removes
/// again when this is dropped, even when a step panics.
struct Trusted<'a>(&'a TrustStoreClaim);

impl<'a> Trusted<'a> {
    fn new(claim: &'a TrustStoreClaim) -> Self {
        let trust = claim.certificate("trust");
        assert_eq!(trust.status.code(), Some(0), "{}", text(&trust));
        Self(claim)
    }
}

impl Drop for Trusted<'_> {
    fn drop(&mut self) {
        let _ = self.0.certificate("untrust");
    }
}

/// Starts an instance that keeps its state where `claim`'s commands do, with `extra` options.
fn start(claim: &TrustStoreClaim, extra: &[&str]) -> Instance {
    Instance::start_with(
        env!("CARGO_BIN_EXE_azure-double"),
        extra,
        &[
            ("XDG_STATE_HOME", claim.state_home.as_os_str()),
            (BUILD_TIME.0, OsStr::new(BUILD_TIME.1)),
        ],
    )
}

#[test]
fn status_names_the_trust_gap_until_trust_closes_it() {
    let claim = TrustStoreClaim::new("status");
    let before = trust_stores();
    // An HTTPS listener needs the root trusted; with only HTTP ones, root trust isn't needed.
    let instance = start(
        &claim,
        &["--resource-manager-origin", "https://localhost:0"],
    );
    let portal = instance.endpoint("portal");
    let myhostname = Nsswitch::set(RESOLVER_SETTING);

    let (code, untrusted) = status(&claim, portal);
    assert_eq!(code, Some(1), "a gap fails the status: {untrusted}");
    assert_eq!(untrusted["ready"], false, "{untrusted}");
    assert_eq!(untrusted["addressing"], "localhost", "{untrusted}");
    assert_eq!(
        gaps(&untrusted),
        [(
            "root trust".to_owned(),
            "azure-double certificate trust".to_owned()
        )],
        "{untrusted}"
    );
    let names: Vec<&str> = checks(&untrusted)
        .iter()
        .filter_map(|check| check["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "instance",
            "root trust",
            "served certificates",
            DEFAULT_VAULTS
        ],
        "the default serves its listeners at localhost, and created vaults at names under \
         vault.azure-double.localhost: {untrusted}"
    );
    let output = claim.run(&["status", "--portal", portal], &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output).contains("azure-double certificate trust"),
        "the text names the command too: {}",
        text(&output)
    );
    assert_eq!(
        changes(&before, &trust_stores()),
        Vec::<String>::new(),
        "status changes no trust store"
    );

    let trusted = Trusted::new(&claim);
    let (code, ready) = status(&claim, portal);
    assert_eq!(code, Some(0), "{ready}");
    assert_eq!(ready["ready"], true, "{ready}");
    assert_eq!(
        gaps(&ready),
        Vec::new(),
        "a ready machine has no gaps: {ready}"
    );
    let output = claim.run(&["status", "--portal", portal], &[]);
    assert_eq!(output.status.code(), Some(0));
    assert!(text(&output).contains("No gaps"), "{}", text(&output));

    drop(trusted);
    let (code, again) = status(&claim, portal);
    assert_eq!(code, Some(1), "{again}");
    assert_eq!(
        gaps(&again),
        [(
            "root trust".to_owned(),
            "azure-double certificate trust".to_owned()
        )],
        "{again}"
    );
    drop(myhostname);
}

/// Puts `/etc/hosts` back as it was when dropped, even when a step panics. Azure Double never
/// changes the hosts file; only these container tests do, to stand in for a system that resolves
/// every `*.localhost` name to loopback on its own.
struct HostsFile(String);

impl HostsFile {
    const PATH: &str = "/etc/hosts";

    fn new() -> Self {
        Self(fs::read_to_string(Self::PATH).expect("the hosts file"))
    }

    /// Makes each of `names` resolve to loopback in this container.
    fn resolve(&self, names: &[String]) {
        let mut hosts = self.0.clone();
        for name in names {
            hosts.push_str("\n127.0.0.1 ");
            hosts.push_str(name);
            hosts.push('\n');
        }
        fs::write(Self::PATH, hosts).expect("the hosts file");
    }
}

impl Drop for HostsFile {
    fn drop(&mut self) {
        let _ = fs::write(Self::PATH, &self.0);
    }
}

/// Puts a system file back as it was when dropped, or removes it if it didn't exist, even when a
/// step panics. Azure Double never changes these files; only these container tests do.
struct SystemFile {
    path: &'static str,
    before: Option<String>,
}

impl SystemFile {
    fn set(path: &'static str, contents: &str) -> Self {
        let before = fs::read_to_string(path).ok();
        fs::write(path, contents).expect("the system file is written");
        Self { path, before }
    }
}

impl Drop for SystemFile {
    fn drop(&mut self) {
        let _ = match &self.before {
            Some(before) => fs::write(self.path, before),
            None => fs::remove_file(self.path),
        };
    }
}

/// `/etc/nsswitch.conf` with only `hosts`, the order in which glibc asks sources for a host.
/// This container has no such file, so glibc reads the hosts file first and then asks DNS, the
/// default order since glibc 2.35.
struct Nsswitch;

impl Nsswitch {
    const PATH: &str = "/etc/nsswitch.conf";

    fn set(hosts: &str) -> SystemFile {
        SystemFile::set(Self::PATH, &format!("{hosts}\n"))
    }

    /// Removes the file, if any, so glibc asks sources in its default order.
    fn remove() -> SystemFile {
        let before = fs::read_to_string(Self::PATH).ok();
        if before.is_some() {
            fs::remove_file(Self::PATH).expect("the resolver setting is removed");
        }
        SystemFile {
            path: Self::PATH,
            before,
        }
    }
}

#[test]
fn status_repairs_a_queue_name_that_resolves_outside_its_bind() {
    const NAME: &str = "queue.azure-double.localhost";
    let claim = TrustStoreClaim::new("status-queue-bind");
    let instance = start(
        &claim,
        &[
            "--queue-origin",
            "https://queue.azure-double.localhost:0",
            "--bind",
            "127.0.0.2",
        ],
    );
    let _trusted = Trusted::new(&claim);
    let _order = Nsswitch::set(RESOLVER_SETTING);
    let hosts = HostsFile::new();
    hosts.resolve(&[NAME.to_owned()]);
    let portal = instance.endpoint("portal");
    let (code, before) = status(&claim, portal);
    assert_eq!(code, Some(1), "{before}");
    assert_eq!(before["ready"], false, "{before}");
    let name = checks(&before)
        .iter()
        .find(|check| check["name"] == NAME)
        .expect("a Queue name check");
    assert_eq!(name["state"], "gap", "{before}");
    assert_eq!(name["remove"], NAME, "{before}");
    assert_eq!(name["removeAddresses"], serde_json::json!(["127.0.0.1"]));
    let repair = name["hostsLine"]
        .as_str()
        .expect("a replacement hosts line");
    assert_eq!(repair, "127.0.0.2 queue.azure-double.localhost");

    let _replacement = SystemFile::set(HostsFile::PATH, &format!("{}\n{repair}\n", hosts.0));
    let (code, after) = status(&claim, portal);
    assert_eq!(code, Some(0), "{after}");
    assert_eq!(after["ready"], true, "{after}");
}

/// What a client that looks up only IPv4 addresses gets for a request to `origin`, whose name is
/// `name`: curl's exit code, then the response's status, the address curl reached, and the body.
/// curl checks the certificate against the system trust store.
fn ipv4_only_request(origin: &str, name: &str) -> (Option<i32>, String) {
    // curl resolves names under localhost on its own, so glibc's IPv4-only answer comes from
    // getent, whose -A looks up IPv4 addresses on a machine that has only loopback ones too.
    let lookup = Command::new("getent")
        .args(["-A", "ahostsv4", name])
        .output()
        .expect("getent starts");
    assert!(lookup.status.success(), "an IPv4 address for {name}");
    let address = text(&lookup)
        .split_whitespace()
        .next()
        .expect("an IPv4 address");
    let port = origin
        .trim_end_matches('/')
        .rsplit_once(':')
        .expect("an origin with a port")
        .1;
    let output = Command::new("curl")
        .args(["--ipv4", "--silent", "--show-error", "--max-time", "20"])
        .args(["--noproxy", "*"])
        .args(["--resolve", &format!("{name}:{port}:{address}")])
        .args(["--write-out", "\n%{http_code} %{remote_ip}"])
        .arg(format!("{origin}account?comp=list"))
        .output()
        .expect("curl starts");
    (output.status.code(), text(&output).to_owned())
}

#[test]
fn an_ipv4_only_client_reaches_a_queue_name_after_the_bind_that_status_suggests() {
    const NAME: &str = "queue.azure-double.localhost";
    const COULD_NOT_CONNECT: i32 = 7;
    let claim = TrustStoreClaim::new("status-queue-ipv6");
    let _trusted = Trusted::new(&claim);
    let _order = Nsswitch::set(RESOLVER_SETTING);
    let hosts = HostsFile::new();
    let _mapping = SystemFile::set(HostsFile::PATH, &format!("{}\n::1 {NAME}\n", hosts.0));
    let options = [
        "--queue-origin",
        "https://queue.azure-double.localhost:0",
        "--bind",
        "::1",
    ];

    let instance = start(&claim, &options);
    let (code, before) = status(&claim, instance.endpoint("portal"));
    assert_eq!(code, Some(1), "{before}");
    assert_eq!(before["ready"], false, "{before}");
    assert_eq!(
        gaps(&before),
        [(NAME.to_owned(), String::new())],
        "{before}"
    );
    let detail = checks(&before)
        .iter()
        .find(|check| check["name"] == NAME)
        .and_then(|check| check["detail"].as_str())
        .expect("the detail of the Queue name check");
    assert!(
        detail.ends_with("Also give --bind 127.0.0.1 when you start it."),
        "{detail}"
    );
    let (code, output) = ipv4_only_request(instance.endpoint("queue"), NAME);
    assert_eq!(code, Some(COULD_NOT_CONNECT), "{output}");
    drop(instance);

    let instance = start(&claim, &[&options[..], &["--bind", "127.0.0.1"]].concat());
    let (code, after) = status(&claim, instance.endpoint("portal"));
    assert_eq!(code, Some(0), "{after}");
    assert_eq!(after["ready"], true, "{after}");
    let (code, output) = ipv4_only_request(instance.endpoint("queue"), NAME);
    assert_eq!(code, Some(0), "{output}");
    assert!(output.ends_with("\n401 127.0.0.1"), "{output}");
    assert!(
        output.contains("<Code>NoAuthenticationInformation</Code>"),
        "Queue Storage answers the unsigned request: {output}"
    );
}

#[test]
fn status_names_each_served_name_that_does_not_resolve_to_loopback() {
    let claim = TrustStoreClaim::new("status-named");
    // A port option serves a service at 127.0.0.1, so each service gets an origin under the name
    // suffix, with port 0, as named addressing names it.
    let instance = start(
        &claim,
        &[
            "--addressing",
            "named",
            "--resource-manager-origin",
            "https://management.azure-double.localhost:0",
            "--authority-origin",
            "https://login.azure-double.localhost:0",
            "--graph-origin",
            "https://graph.azure-double.localhost:0",
            "--key-vault-origin",
            "https://*.vault.azure-double.localhost:0",
            "--blob-port",
            "0",
            "--queue-port",
            "0",
            "--app-configuration-port",
            "0",
        ],
    );
    let portal = instance.endpoint("portal");
    let _trusted = Trusted::new(&claim);
    let hosts = HostsFile::new();
    let default_order = Nsswitch::remove();
    let endpoints = instance.call("GET", "/api/status", None, None).json()["endpoints"].clone();
    for service in ["blob", "queue", "appConfiguration"] {
        let origin = endpoints[service].as_str().unwrap_or_default();
        assert!(
            origin
                .split_once("://")
                .is_some_and(|(_, rest)| rest.starts_with("localhost:")),
            "{service} keeps a localhost address under named addressing, so no name of it needs \
             resolving: {endpoints}"
        );
    }

    let (code, unresolved) = status(&claim, portal);
    assert_eq!(code, Some(1), "{unresolved}");
    assert_eq!(unresolved["addressing"], "named", "{unresolved}");
    let fix = start_at("azure-double start --addressing localhost", portal);
    let concrete = [
        "management.azure-double.localhost",
        "login.azure-double.localhost",
        "graph.azure-double.localhost",
    ];
    let mut expected: Vec<(String, String)> = concrete
        .iter()
        .map(|name| ((*name).to_owned(), fix.clone()))
        .collect();
    expected.push(("*.vault.azure-double.localhost".to_owned(), fix.clone()));
    assert_eq!(
        gaps(&unresolved),
        expected,
        "the hosts file doesn't list them, and glibc's default order then asks DNS, so status \
         can't tell how they resolve without a lookup: {unresolved}"
    );

    // Hosts-file lines resolve the concrete names, since glibc's default order reads the hosts
    // file before it asks DNS, but no line covers every name under a wildcard. A lookup of each
    // shows that order in this container: the stand-in DNS server is never asked.
    hosts.resolve(&concrete.map(str::to_owned));
    let dns = StandInDns::start();
    for name in concrete {
        let mut addresses: Vec<IpAddr> = (name, 0)
            .to_socket_addrs()
            .unwrap_or_else(|error| panic!("{name} resolves: {error}"))
            .map(|address| address.ip())
            .collect();
        addresses.dedup();
        assert_eq!(addresses, [IpAddr::from([127, 0, 0, 1])], "{name}");
    }
    assert_eq!(
        dns.stop(),
        Vec::<String>::new(),
        "without /etc/nsswitch.conf, glibc answers each listed name from the hosts file"
    );
    let (code, listed) = status(&claim, portal);
    assert_eq!(code, Some(1), "{listed}");
    assert_eq!(
        gaps(&listed),
        [("*.vault.azure-double.localhost".to_owned(), fix)],
        "status follows glibc's default order: {listed}"
    );
    drop(default_order);

    let myhostname = Nsswitch::set(RESOLVER_SETTING);
    let (code, resolved) = status(&claim, portal);
    drop(myhostname);
    drop(hosts);
    assert_eq!(code, Some(0), "{resolved}");
    assert_eq!(resolved["ready"], true, "{resolved}");
    assert_eq!(gaps(&resolved), Vec::new(), "{resolved}");
}

#[test]
fn status_checks_a_key_vault_origin_name_apart_from_the_vault_names() {
    let claim = TrustStoreClaim::new("status-vault");
    let vault = "contoso.vault.azure-double.localhost";
    let origin = format!("https://{vault}:0");
    let instance = start(&claim, &["--key-vault-origin", &origin]);
    let portal = instance.endpoint("portal");
    let _trusted = Trusted::new(&claim);

    let (code, report) = status(&claim, portal);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["addressing"], "localhost", "{report}");
    assert_eq!(
        gaps(&report),
        [
            (vault.to_owned(), start_at("azure-double start", portal)),
            (DEFAULT_VAULTS.to_owned(), RESOLVER_SETTING.to_owned()),
        ],
        "the default without the origin option serves no such name, and serves created vaults \
         at names under vault.azure-double.localhost either way: {report}"
    );
}

#[test]
fn status_names_the_resolver_setting_when_vault_names_do_not_resolve_under_the_default() {
    let claim = TrustStoreClaim::new("status-vault-default");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let _trusted = Trusted::new(&claim);
    let hosts = HostsFile::new();

    let (code, unresolved) = status(&claim, portal);
    assert_eq!(code, Some(1), "{unresolved}");
    assert_eq!(unresolved["addressing"], "localhost", "{unresolved}");
    assert_eq!(
        gaps(&unresolved),
        [(DEFAULT_VAULTS.to_owned(), RESOLVER_SETTING.to_owned())],
        "this container's resolver doesn't apply RFC 6761 to names under localhost: {unresolved}"
    );
    let vaults = checks(&unresolved)
        .iter()
        .find(|check| check["name"] == DEFAULT_VAULTS)
        .unwrap_or_else(|| panic!("a check of the vault names: {unresolved}"));
    assert_eq!(vaults["docs"], VAULTS_DOCS, "{unresolved}");
    assert_eq!(
        vaults.get("command"),
        None,
        "no Azure Double command serves vault names elsewhere under the default: {unresolved}"
    );
    let output = claim.run(&["status", "--portal", portal], &[]);
    assert_eq!(output.status.code(), Some(1));
    for line in [RESOLVER_SETTING, VAULTS_DOCS] {
        assert!(
            text(&output).contains(line),
            "the text names {line}: {}",
            text(&output)
        );
    }

    let myhostname = Nsswitch::set(RESOLVER_SETTING);
    let (code, resolved) = status(&claim, portal);
    drop(myhostname);
    drop(hosts);
    assert_eq!(code, Some(0), "{resolved}");
    assert_eq!(gaps(&resolved), Vec::new(), "{resolved}");
}

/// A hosts-file line maps one vault's name, so status doesn't take it for every vault name: only
/// a source that resolves every name under localhost to loopback does that.
#[test]
fn status_does_not_take_one_hosts_line_for_every_vault_name() {
    let claim = TrustStoreClaim::new("status-vault-line");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let hosts = HostsFile::new();
    hosts.resolve(&[DEFAULT_VAULT_SAMPLE.to_owned()]);
    let files = Nsswitch::set("hosts: files");

    let (code, one_line) = status(&claim, portal);
    assert_eq!(code, Some(1), "{one_line}");
    assert_eq!(
        gaps(&one_line),
        [(DEFAULT_VAULTS.to_owned(), RESOLVER_SETTING.to_owned())],
        "{one_line}"
    );
    drop(files);

    let myhostname = Nsswitch::set(RESOLVER_SETTING);
    let (code, resolved) = status(&claim, portal);
    drop(myhostname);
    drop(hosts);
    assert_eq!(code, Some(0), "{resolved}");
}

/// Status reads how names resolve rather than looking them up, so even when glibc asks a DNS
/// server first, no lookup leaves the machine; status reports it can't tell instead.
#[test]
fn status_sends_no_lookup_to_a_dns_server() {
    let claim = TrustStoreClaim::new("status-no-dns");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let port = portal.trim_end_matches('/').rsplit_once(':').map_or_else(
        || panic!("a portal with a port: {portal}"),
        |(_, port)| port.to_owned(),
    );
    let server = UdpSocket::bind("127.0.0.1:53").expect("a DNS server port");
    server
        .set_nonblocking(true)
        .expect("the DNS server port doesn't block");
    let resolv = SystemFile::set(
        "/etc/resolv.conf",
        "nameserver 127.0.0.1\noptions timeout:1 attempts:1\n",
    );
    let dns = Nsswitch::set("hosts: dns files");

    let (code, report) = status(&claim, portal);
    let (_, by_name) = status(&claim, &format!("http://localhost:{port}/"));
    drop(dns);
    drop(resolv);
    let mut query = [0_u8; 512];
    let received = server.recv_from(&mut query);
    assert!(
        received
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock),
        "status sent a DNS query: {received:?}"
    );
    assert_eq!(code, Some(1), "{report}");
    let vaults = checks(&report)
        .iter()
        .find(|check| check["name"] == DEFAULT_VAULTS)
        .unwrap_or_else(|| panic!("a check of the vault names: {report}"));
    assert_eq!(vaults["state"], "unknown", "{report}");
    assert_eq!(vaults["setting"], RESOLVER_SETTING, "{report}");
    assert_eq!(
        checks(&by_name)[0]["state"],
        "ready",
        "a localhost portal is reached at loopback without a lookup: {by_name}"
    );
}

/// nss-resolve answers only through systemd-resolved, which this container doesn't run, so a
/// lookup goes on past it to DNS, and status can't tell where a vault name resolves.
#[test]
fn status_does_not_take_resolve_without_systemd_resolved_for_an_answer() {
    assert!(
        !Path::new("/run/systemd/resolve/io.systemd.Resolve").exists(),
        "this container doesn't run systemd-resolved"
    );
    let claim = TrustStoreClaim::new("status-no-resolved");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let resolve = Nsswitch::set("hosts: files resolve [!UNAVAIL=return] dns");

    let (code, report) = status(&claim, portal);
    drop(resolve);
    assert_eq!(code, Some(1), "{report}");
    let vaults = checks(&report)
        .iter()
        .find(|check| check["name"] == DEFAULT_VAULTS)
        .unwrap_or_else(|| panic!("a check of the vault names: {report}"));
    assert_eq!(vaults["state"], "unknown", "{report}");
    assert!(
        vaults["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("asks dns")),
        "{report}"
    );
}

/// A listener can present a certificate that doesn't chain to the installation root, such as one
/// `start --host-certificate` names, so a trusted root doesn't make it trusted.
#[test]
fn status_checks_the_certificate_each_listener_serves() {
    let claim = TrustStoreClaim::new("status-host-certificate");
    let key = root_certificate::Key::new();
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
        .expect("certificate parameters");
    params.serial_number = Some(rcgen::SerialNumber::from(vec![1_u8]));
    let certificate = params.self_signed(&key).expect("a self-signed certificate");
    fs::create_dir_all(&claim.state_home).expect("the state home");
    let certificate_file = claim.state_home.join("operator.pem");
    let key_file = claim.state_home.join("operator-key.pem");
    fs::write(
        &certificate_file,
        root_certificate::pem("CERTIFICATE", certificate.der()),
    )
    .expect("the certificate file");
    fs::write(&key_file, root_certificate::pem("PRIVATE KEY", key.pkcs8())).expect("the key file");
    let mapping = format!(
        "localhost={},{}",
        certificate_file.display(),
        key_file.display()
    );
    let instance = start(
        &claim,
        &[
            "--resource-manager-origin",
            "https://localhost:0",
            "--host-certificate",
            &mapping,
        ],
    );
    let portal = instance.endpoint("portal");
    let _trusted = Trusted::new(&claim);
    let myhostname = Nsswitch::set(RESOLVER_SETTING);

    let (code, report) = status(&claim, portal);
    drop(myhostname);
    assert_eq!(code, Some(1), "{report}");
    let served = checks(&report)
        .iter()
        .find(|check| check["name"] == "served certificates")
        .unwrap_or_else(|| panic!("a check of the served certificates: {report}"));
    assert_eq!(served["state"], "unknown", "{report}");
    assert!(
        served["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("--host-certificate")),
        "{report}"
    );
    assert_eq!(
        gaps(&report),
        [("served certificates".to_owned(), String::new())],
        "the root itself is trusted: {report}"
    );
}

#[test]
fn status_needs_no_root_trust_when_the_instance_serves_only_http() {
    let claim = TrustStoreClaim::new("status-http");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let myhostname = Nsswitch::set(RESOLVER_SETTING);

    let (code, report) = status(&claim, portal);
    drop(myhostname);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["ready"], true, "{report}");
    let trust = checks(&report)
        .iter()
        .find(|check| check["name"] == "root trust")
        .unwrap_or_else(|| panic!("a root trust check: {report}"));
    assert_eq!(trust["state"], "not needed", "{report}");
    assert_eq!(trust.get("command"), None, "{report}");
}

#[test]
fn status_names_no_resolver_setting_when_the_vault_names_resolve_elsewhere() {
    let claim = TrustStoreClaim::new("status-vault-elsewhere");
    let instance = start(&claim, &[]);
    let portal = instance.endpoint("portal");
    let hosts = HostsFile::new();
    let mut mapped = hosts.0.clone();
    mapped.push_str("\n10.0.0.1 ");
    mapped.push_str(DEFAULT_VAULT_SAMPLE);
    mapped.push('\n');
    fs::write(HostsFile::PATH, mapped).expect("the hosts file");

    let (code, report) = status(&claim, portal);
    drop(hosts);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(
        gaps(&report),
        [(DEFAULT_VAULTS.to_owned(), String::new())],
        "only the vault names fail: {report}"
    );
    let vaults = checks(&report)
        .iter()
        .find(|check| check["name"] == DEFAULT_VAULTS)
        .unwrap_or_else(|| panic!("a check of the vault names: {report}"));
    assert_eq!(
        vaults["addresses"],
        serde_json::json!(["10.0.0.1"]),
        "{report}"
    );
    assert_eq!(
        vaults.get("setting"),
        None,
        "the resolver setting can't override a hosts line: {report}"
    );
    assert_eq!(vaults["remove"], DEFAULT_VAULT_SAMPLE, "{report}");
    assert_eq!(vaults["file"], "/etc/hosts", "{report}");
}

/// Moves the system certificate bundle aside, and back when dropped, even when a step panics.
struct NoBundle(PathBuf);

impl NoBundle {
    fn new() -> Self {
        let aside = PathBuf::from(format!("{}.status-test", AZURE_LINUX.bundle));
        fs::rename(AZURE_LINUX.bundle, &aside).expect("the bundle moves aside");
        Self(aside)
    }
}

impl Drop for NoBundle {
    fn drop(&mut self) {
        let _ = fs::rename(&self.0, AZURE_LINUX.bundle);
    }
}

/// Checks that the root trust check in `status` is unknown, with a detail that starts with `why`,
/// and names no command.
fn assert_root_trust_unknown(claim: &TrustStoreClaim, why: &str) {
    let (code, report) = status(claim, "http://127.0.0.1:1/");
    assert_eq!(code, Some(1), "{report}");
    let trust = checks(&report)
        .iter()
        .find(|check| check["name"] == "root trust")
        .unwrap_or_else(|| panic!("a root trust check: {report}"));
    assert_eq!(trust["state"], "unknown", "{report}");
    assert_eq!(trust.get("command"), None, "{report}");
    assert!(
        trust["detail"]
            .as_str()
            .is_some_and(|detail| detail.starts_with(why)),
        "{why}: {report}"
    );
}

#[test]
fn status_reports_root_trust_unknown_without_a_usable_system_bundle() {
    let claim = TrustStoreClaim::new("status-no-bundle");
    let aside = NoBundle::new();
    let bundle = AZURE_LINUX.bundle;
    assert_root_trust_unknown(
        &claim,
        &format!("This system has no certificate bundle at {bundle}, "),
    );
    // With a root, only the bundle keeps the answer unknown.
    assert_eq!(claim.certificate("env").status.code(), Some(0));
    fs::write(bundle, b"\xFF").expect("a bundle that isn't text");
    assert_root_trust_unknown(&claim, &format!("Cannot read {bundle}: "));
    fs::write(
        bundle,
        "-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n",
    )
    .expect("a bundle that isn't PEM");
    assert_root_trust_unknown(&claim, &format!("{bundle} isn't a PEM certificate bundle."));
    drop(aside);
}

#[test]
fn status_reports_root_trust_unknown_with_a_damaged_root() {
    let claim = TrustStoreClaim::new("status-damaged-root");
    assert_eq!(claim.certificate("env").status.code(), Some(0));
    let root = claim.state().join("installation-root.pem");
    fs::write(&root, "not a root").expect("the root is replaced");
    assert_root_trust_unknown(
        &claim,
        &format!("{} does not hold an installation root: ", root.display()),
    );
}

#[test]
fn status_names_start_when_no_instance_answers() {
    let claim = TrustStoreClaim::new("status-none");
    let portal = "http://127.0.0.1:1/";
    let (code, report) = status(&claim, portal);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(
        gaps(&report),
        [
            (
                "instance".to_owned(),
                start_at("azure-double start", portal)
            ),
            (
                "root trust".to_owned(),
                "azure-double certificate trust".to_owned()
            ),
        ],
        "{report}"
    );
    assert!(
        !claim.state().join("installation-root.pem").exists(),
        "status creates no installation root"
    );
}

/// The portal's default address. The tests below start Azure Double on its default ports, so
/// every start serves the same addresses and prints the same lines when nothing else differs.
const DEFAULT_PORTAL: &str = "http://127.0.0.1:7400/";

/// The line `start` prints last, once every listener accepts connections.
const READY_LINE: &str = "Press Ctrl+C to stop.\n";

/// Each addressing, by a name for its test directory and the options that select it.
const ADDRESSINGS: [(&str, &[&str]); 2] = [("default", &[]), ("named", &["--addressing", "named"])];

/// Root's home directory, the home of every command these tests run.
const HOME: &str = "/root";

/// Where the Azure CLI and Azure PowerShell keep their configuration in root's home directory:
/// the Azure CLI's clouds and its selection, Azure PowerShell's environments and contexts, and
/// PowerShell's profile, settings, and modules.
const CLIENT_CONFIGURATION: [&str; 5] = [
    "/root/.azure",
    "/root/.Azure",
    "/root/.config/powershell",
    "/root/.local/share/powershell",
    "/root/.cache/powershell",
];

/// Each name a start serves at under either addressing, and one vault's name, which the tests
/// look up to see where they resolve.
const SERVED_NAMES: [&str; 5] = [
    "localhost",
    "management.azure-double.localhost",
    "login.azure-double.localhost",
    "graph.azure-double.localhost",
    DEFAULT_VAULT_SAMPLE,
];

/// A stand-in for the Azure CLI. It answers the commands `cloud register` runs, and keeps the
/// cloud it registers and the one it selects in `clouds.config` and `config` in its
/// configuration directory, as the Azure CLI does. It records each run in `{runs}`.
const AZURE_CLI_STAND_IN: &str = r#"#!/bin/sh
printf 'az %s\n' "$*" >> '{runs}'
configuration="${AZURE_CONFIG_DIR:-$HOME/.azure}"
case "$1 $2" in
'version --output') ;;
'cloud list') echo '[{"name": "AzureCloud", "isActive": true}]' ;;
'cloud register')
  shift 2
  mkdir -p "$configuration"
  while [ $# -gt 0 ]; do
    case "$1" in
    --name) printf '[%s]\n' "$2"; shift 2 ;;
    --skip-endpoint-discovery) shift ;;
    *) printf '%s = %s\n' "$(echo "${1#--}" | tr - _)" "$2"; shift 2 ;;
    esac
  done >> "$configuration/clouds.config" ;;
'cloud set')
  mkdir -p "$configuration"
  printf '[cloud]\nname = %s\n' "$4" > "$configuration/config" ;;
*) echo "this stand-in doesn't answer az $*" >&2; exit 2 ;;
esac
"#;

/// A stand-in for PowerShell without Az.Accounts, which `cloud register` skips. It records each
/// run in `{runs}`.
const POWERSHELL_STAND_IN: &str = r#"#!/bin/sh
printf 'pwsh %s\n' "$*" >> '{runs}'
echo 'azure-double:absent'
"#;

/// Stand-ins for the Azure CLI and PowerShell, first on the `PATH` of each command that gets
/// [`Clients::variables`], so `cloud register` has a client to register the cloud in, and each
/// run of either is recorded.
struct Clients {
    path: String,
    /// The Azure CLI's configuration directory, by `AZURE_CONFIG_DIR`.
    configuration: PathBuf,
    /// The record of each run of either stand-in.
    runs: PathBuf,
}

impl Clients {
    fn new(claim: &TrustStoreClaim) -> Self {
        let directory = claim.state_home.join("clients");
        let programs = directory.join("bin");
        fs::create_dir_all(&programs).expect("the stand-in directory is created");
        let clients = Self {
            path: format!(
                "{}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                programs.display()
            ),
            configuration: directory.join("azure-cli"),
            runs: directory.join("runs.log"),
        };
        let runs = clients.runs.display().to_string();
        for (program, script) in [("az", AZURE_CLI_STAND_IN), ("pwsh", POWERSHELL_STAND_IN)] {
            executable::write_executable(&programs.join(program), &script.replace("{runs}", &runs));
        }
        clients
    }

    fn variables(&self) -> [(&'static str, &OsStr); 3] {
        [
            ("PATH", OsStr::new(&self.path)),
            ("HOME", OsStr::new(HOME)),
            ("AZURE_CONFIG_DIR", self.configuration.as_os_str()),
        ]
    }
}

/// Runs `azure-double start` with `options` on the default ports, with the stand-in clients, until
/// it prints that it's ready; calls `serving` while it serves; then interrupts it as Ctrl+C does.
/// Returns its standard output and its standard error.
fn start_until_interrupted(
    claim: &TrustStoreClaim,
    clients: &Clients,
    options: &[&str],
    serving: impl FnOnce(),
) -> (String, String) {
    let mut start = Child::spawn(
        claim
            .command(&["start"])
            .args(options)
            .envs(clients.variables())
            .env_remove("AZURE_DOUBLE_GRAPH_AUTHORITY")
            .env_remove("AZURE_DOUBLE_GRAPH_SEED"),
    );
    let mut printed = String::new();
    while !printed.ends_with(READY_LINE) {
        printed.push_str(&start.line());
    }
    serving();
    let interrupted = Command::new("sh")
        .args(["-c", "kill -INT \"$0\""])
        .arg(start.id().to_string())
        .status()
        .expect("sh runs");
    assert!(interrupted.success());
    let (exit, rest, stderr) = start.exit_within(HANG_LIMIT);
    assert_eq!(exit.code(), Some(0), "{stderr}");
    (printed + &rest, stderr)
}

/// A machine that's ready for an addressing: the installation root trusted, every name the
/// instance serves resolving to loopback through the resolver setting `status` names, and the
/// cloud registered by `cloud register`. Dropping it untrusts the root and puts the resolver
/// setting back. The registration stays, in the test's own directory.
struct ReadyMachine<'a> {
    _trusted: Trusted<'a>,
    _resolver: SystemFile,
}

impl<'a> ReadyMachine<'a> {
    fn new(claim: &'a TrustStoreClaim, clients: &Clients, options: &[&str]) -> Self {
        let trusted = Trusted::new(claim);
        let resolver = Nsswitch::set(RESOLVER_SETTING);
        start_until_interrupted(claim, clients, options, || {
            let registered = claim
                .command(&["cloud", "register", "--portal", DEFAULT_PORTAL])
                .envs(clients.variables())
                .output()
                .expect("azure-double starts");
            assert_eq!(
                registered.status.code(),
                Some(0),
                "{}{}",
                text(&registered),
                String::from_utf8_lossy(&registered.stderr)
            );
        });
        let selected = fs::read_to_string(clients.configuration.join("config"))
            .expect("the Azure CLI selected a cloud");
        assert!(selected.starts_with("[cloud]\nname = "), "{selected}");
        assert!(
            claim.state().join("cloud-registration.json").exists(),
            "register records what it added"
        );
        Self {
            _trusted: trusted,
            _resolver: resolver,
        }
    }
}

/// The gaps `status` reports for `start` with the options of `addressing`, from [`ADDRESSINGS`],
/// on a machine that isn't ready: the installation root isn't trusted, and this container has no
/// `/etc/nsswitch.conf`, so glibc reads the hosts file, which doesn't list a name the instance
/// serves, and then asks DNS, and `status` can't tell how such a name resolves without a lookup.
/// Under the default, only the vault names aren't `localhost`, and the resolver setting closes
/// their gap. Under `named`, each HTTPS service has a name, and the default addressing closes
/// their gaps.
fn unready_gaps(addressing: &str) -> Vec<(String, String)> {
    let localhost = "azure-double start --addressing localhost";
    let names: &[(&str, &str)] = match addressing {
        "named" => &[
            ("management.azure-double.localhost", localhost),
            ("login.azure-double.localhost", localhost),
            ("graph.azure-double.localhost", localhost),
            (DEFAULT_VAULTS, localhost),
        ],
        _ => &[(DEFAULT_VAULTS, RESOLVER_SETTING)],
    };
    [("root trust", "azure-double certificate trust")]
        .iter()
        .chain(names)
        .map(|&(name, closes)| (name.to_owned(), closes.to_owned()))
        .collect()
}

/// `start` prints its addresses and client settings, which include the `az cloud register` and
/// `az cloud set` commands that point the Azure CLI at it, whether or not the cloud is
/// registered. It prints nothing about whether the root is trusted, the cloud is registered, or
/// its names resolve: its output is the same on a machine that's ready for its addressing as on
/// one that isn't, where `status` reports the gaps.
#[test]
fn start_prints_the_same_on_a_ready_machine_as_on_an_unready_one() {
    for (addressing, options) in ADDRESSINGS {
        let claim = TrustStoreClaim::new(&format!("start-output-{addressing}"));
        let clients = Clients::new(&claim);
        let unready = start_until_interrupted(&claim, &clients, options, || {
            let (code, report) = status(&claim, DEFAULT_PORTAL);
            assert_eq!(code, Some(1), "{report}");
            assert_eq!(report["ready"], false, "{report}");
            assert_eq!(
                gaps(&report),
                unready_gaps(addressing),
                "start {options:?}: {report}"
            );
        });
        let ready_machine = ReadyMachine::new(&claim, &clients, options);
        let ready = start_until_interrupted(&claim, &clients, options, || {
            let (code, report) = status(&claim, DEFAULT_PORTAL);
            assert_eq!(code, Some(0), "{report}");
            assert_eq!(report["ready"], true, "{report}");
        });
        drop(ready_machine);

        assert_eq!(ready, unready, "start {options:?}");
        let (stdout, stderr) = ready;
        assert_eq!(stderr, "", "start {options:?}");
        for command in ["\n  az cloud register --name ", "\n  az cloud set --name "] {
            assert!(
                stdout.contains(command),
                "start {options:?} prints `{}` on both machines:\n{stdout}",
                command.trim()
            );
        }
        for step in [
            "trust",
            "status",
            "nsswitch",
            "resolv",
            "/etc/hosts",
            "registered",
        ] {
            assert!(
                !stdout.to_lowercase().contains(step),
                "start {options:?} names no readiness step ({step}):\n{stdout}"
            );
        }
    }
}

/// A DNS server on this machine that `/etc/resolv.conf` names as the only one while it runs, so a
/// lookup that glibc sends to DNS stays on this machine, whatever network the container has. It
/// answers that no such name exists, and records each name it's asked for.
struct StandInDns {
    asked: mpsc::Receiver<String>,
    /// Dropping it stops the server.
    running: mpsc::Sender<()>,
    server: thread::JoinHandle<()>,
    resolver: SystemFile,
}

impl StandInDns {
    fn start() -> Self {
        let socket = UdpSocket::bind("127.0.0.1:53").expect("a DNS server port");
        socket
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("the DNS server port waits a bounded time");
        let (running, stopped) = mpsc::channel::<()>();
        let (ask, asked) = mpsc::channel();
        let server = thread::spawn(move || {
            let mut query = [0_u8; 512];
            while stopped.try_recv() == Err(TryRecvError::Empty) {
                let Ok((length, client)) = socket.recv_from(&mut query) else {
                    continue;
                };
                let Some((name, answer)) = no_such_name(&query[..length]) else {
                    continue;
                };
                socket
                    .send_to(&answer, client)
                    .expect("the stand-in DNS server answers");
                let _ = ask.send(name);
            }
        });
        let resolver = SystemFile::set(
            "/etc/resolv.conf",
            "nameserver 127.0.0.1\noptions timeout:1 attempts:1\n",
        );
        Self {
            asked,
            running,
            server,
            resolver,
        }
    }

    /// Stops the server, puts `/etc/resolv.conf` back, and returns each name the server was
    /// asked for, sorted, once.
    fn stop(self) -> Vec<String> {
        let Self {
            asked,
            running,
            server,
            resolver,
        } = self;
        drop(running);
        server.join().expect("the stand-in DNS server stops");
        drop(resolver);
        let mut names: Vec<String> = asked.into_iter().collect();
        names.sort();
        names.dedup();
        names
    }
}

/// The name `query`, a DNS query, asks for, and the answer that no such name exists: the query's
/// header and question, marked as a response with response code 3, NXDOMAIN, and no records.
fn no_such_name(query: &[u8]) -> Option<(String, Vec<u8>)> {
    // The name follows the 12-byte header as labels, each after its length, up to a zero length.
    // The question's type and class follow it.
    let mut labels = Vec::new();
    let mut at = 12;
    loop {
        let length = usize::from(*query.get(at)?);
        at += 1;
        if length == 0 {
            break;
        }
        let label = query.get(at..at + length)?;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        at += length;
    }
    let mut answer = query.get(..at + 4)?.to_vec();
    // A response, with recursion available and response code 3, and no records of any kind.
    answer[2] |= 0x80;
    answer[3] = 0x83;
    answer[6..12].fill(0);
    Some((labels.join("."), answer))
}

/// Everything outside Azure Double's state that `start` could change: every file, link, and
/// directory under `/etc`, which holds the system trust store and the files that set name
/// resolution, and in the other trust stores; the clients' configuration and the stand-ins' runs;
/// and where each served name resolves, under a key that starts with `lookup`. A lookup that
/// glibc sends to DNS goes to the [`StandInDns`] the test runs.
fn outside_state(clients: &Clients) -> BTreeMap<PathBuf, String> {
    let mut found = snapshot(["/etc"]);
    found.extend(trust_stores());
    found.extend(snapshot(CLIENT_CONFIGURATION));
    found.extend(snapshot([&clients.configuration, &clients.runs]));
    for name in SERVED_NAMES {
        let answer = match (name, 0).to_socket_addrs() {
            Ok(addresses) => {
                let mut addresses: Vec<String> =
                    addresses.map(|address| address.ip().to_string()).collect();
                addresses.sort();
                addresses.dedup();
                addresses.join(" ")
            }
            Err(error) => format!("no address: {error}"),
        };
        found.insert(PathBuf::from(format!("lookup {name}")), answer);
    }
    found
}

/// Checks that `start` with `options` changes nothing outside Azure Double's state while it
/// serves and after it stops, on the `machine` the test set up.
fn assert_start_changes_nothing(
    claim: &TrustStoreClaim,
    clients: &Clients,
    options: &[&str],
    machine: &str,
) {
    let before = outside_state(clients);
    let mut serving = Vec::new();
    start_until_interrupted(claim, clients, options, || {
        serving = changes(&before, &outside_state(clients));
    });
    let stopped = changes(&before, &outside_state(clients));
    assert_eq!(
        serving,
        Vec::<String>::new(),
        "while start {options:?} serves on the {machine} machine"
    );
    assert_eq!(
        stopped,
        Vec::<String>::new(),
        "after start {options:?} stops on the {machine} machine"
    );
}

/// `start` changes no trust store, no client's configuration, and no name's resolution, and runs
/// neither client, on a machine that's ready for its addressing and on one that isn't, the first
/// time it runs and creates the installation root, and after. For each addressing, across both
/// runs, the [`StandInDns`] saw each served name other than `localhost` at least once and saw no
/// other names.
#[test]
fn start_changes_nothing_outside_its_state() {
    // This container has no `/etc/nsswitch.conf`, and its glibc then reads the hosts file first,
    // which answers `localhost`, and asks DNS for each other name.
    let mut asked: Vec<String> = SERVED_NAMES
        .into_iter()
        .filter(|name| *name != "localhost")
        .map(str::to_owned)
        .collect();
    asked.sort();
    for (addressing, options) in ADDRESSINGS {
        let claim = TrustStoreClaim::new(&format!("start-outside-{addressing}"));
        let clients = Clients::new(&claim);
        let dns = StandInDns::start();
        assert_start_changes_nothing(&claim, &clients, options, "unready");
        let ready = ReadyMachine::new(&claim, &clients, options);
        assert_start_changes_nothing(&claim, &clients, options, "ready");
        drop(ready);
        assert_eq!(
            dns.stop(),
            asked,
            "start {options:?}: the stand-in is asked at least once for each served name the hosts \
             file doesn't answer, and for no other name"
        );
    }
}
