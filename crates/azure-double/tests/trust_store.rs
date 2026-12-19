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

/// One test's claim on the container's trust store. Creating it fails when another test holds
/// it, so tests that run at once fail instead of mixing their changes.
struct TrustStoreClaim {
    lock: PathBuf,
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

/// Stands in for the rebuild program while it lives: a script at the program's path counts
/// each run, then fails while `fail` exists, or else runs the real program. Dropping it puts
/// the real program back, even when a test panics.
struct RefreshStandIn {
    program: PathBuf,
    real: PathBuf,
    runs: PathBuf,
    fail: PathBuf,
}

impl RefreshStandIn {
    fn new(claim: &TrustStoreClaim) -> Self {
        let program = PathBuf::from(system().refresh);
        let real = program.with_extension("azure-double-test-real");
        let stand_in = Self {
            runs: claim.state_home.join("refresh-runs"),
            fail: claim.state_home.join("refresh-fails"),
            program,
            real,
        };
        fs::rename(&stand_in.program, &stand_in.real).expect("the rebuild program moves aside");
        fs::write(
            &stand_in.program,
            format!(
                "#!/bin/sh\necho run >> '{}'\nif [ -e '{}' ]; then\n  echo 'the rebuild fails for \
                 this test' >&2\n  exit 1\nfi\nexec '{}' \"$@\"\n",
                stand_in.runs.display(),
                stand_in.fail.display(),
                stand_in.real.display()
            ),
        )
        .expect("the stand-in is written");
        fs::set_permissions(&stand_in.program, fs::Permissions::from_mode(0o755))
            .expect("mode 0755");
        stand_in
    }

    fn failing(&self, fails: bool) {
        if fails {
            fs::write(&self.fail, "").expect("the failure switch is set");
        } else {
            fs::remove_file(&self.fail).expect("the failure switch is cleared");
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
fn unavailable_azure_linux_tool_does_not_use_a_debian_tool() {
    let claim = TrustStoreClaim::new("unsupported");
    let before = trust_stores();
    let refresh = RefreshStandIn::new(&claim);
    // Keep the real AL4 tool for Drop to restore, but make its normal path unavailable.
    fs::remove_file(&refresh.program).expect("the stand-in is removed");
    let legacy = Path::new("/usr/sbin/update-ca-certificates");
    assert!(!legacy.exists(), "the AL4 image has no Debian CA tool");
    let legacy_anchors = Path::new("/usr/local/share/ca-certificates");
    let created_directory = !legacy_anchors.exists();
    fs::create_dir_all(legacy_anchors).expect("the legacy anchor directory");
    let marker = claim.state_home.join("legacy-tool-ran");
    fs::write(
        legacy,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .expect("the legacy tool");
    fs::set_permissions(legacy, fs::Permissions::from_mode(0o755)).expect("mode 0755");
    let staged = trust_stores();

    let outputs = ["trust", "untrust", "rotate"].map(|command| claim.certificate(command));
    let ran = marker.exists();
    let state_created = claim.state().exists();
    let changed = changes(&staged, &trust_stores());
    fs::remove_file(legacy).expect("the legacy tool is removed");
    if created_directory {
        fs::remove_dir_all(legacy_anchors).expect("the test's legacy directory is removed");
    }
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
