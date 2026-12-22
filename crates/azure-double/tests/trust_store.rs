//! Runs `azure-double certificate trust`, `untrust`, and `rotate` against the system trust store
//! of the container the tests run in, and `azure-double status`, which reads that trust
//! store and the container's name resolution. They change that trust store, so they build only
//! with the `trust-store` feature, refuse to run outside a container or as a user other than
//! root, and must run one at a time:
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

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use instance::Instance;
use serde_json::Value;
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
        executable::write_executable(
            &stand_in.program,
            &format!(
                "#!/bin/sh\necho run >> '{}'\nif [ -e '{}' ]; then\n  echo 'the rebuild fails for \
                 this test' >&2\n  exit 1\nfi\nexec '{}' \"$@\"\n",
                stand_in.runs.display(),
                stand_in.fail.display(),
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
    executable::write_executable(
        legacy,
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    );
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
const VAULTS_DOCS: &str =
    "https://github.com/Azure/double/blob/main/docs/services/key-vault/vaults.md";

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
/// This container has no such file, so glibc asks DNS first.
struct Nsswitch;

impl Nsswitch {
    fn set(hosts: &str) -> SystemFile {
        SystemFile::set("/etc/nsswitch.conf", &format!("{hosts}\n"))
    }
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
            "--app-configuration-port",
            "0",
        ],
    );
    let portal = instance.endpoint("portal");
    let _trusted = Trusted::new(&claim);
    let hosts = HostsFile::new();
    let endpoints = instance.call("GET", "/api/status", None, None).json()["endpoints"].clone();
    for service in ["blob", "appConfiguration"] {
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
        "glibc's default order asks DNS first, so status can't tell how they resolve without a \
         lookup: {unresolved}"
    );

    // Hosts-file lines resolve the concrete names once the hosts file comes first, but no line
    // covers every name under a wildcard.
    hosts.resolve(&concrete.map(str::to_owned));
    let files_first = Nsswitch::set("hosts: files dns");
    let (code, listed) = status(&claim, portal);
    assert_eq!(code, Some(1), "{listed}");
    assert_eq!(
        gaps(&listed),
        [("*.vault.azure-double.localhost".to_owned(), fix)],
        "{listed}"
    );
    drop(files_first);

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
    let server = std::net::UdpSocket::bind("127.0.0.1:53").expect("a DNS server port");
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

#[test]
fn status_reports_root_trust_unknown_without_the_system_bundle() {
    let claim = TrustStoreClaim::new("status-no-bundle");
    let bundle = NoBundle::new();
    let (code, report) = status(&claim, "http://127.0.0.1:1/");
    drop(bundle);
    assert_eq!(code, Some(1), "{report}");
    let trust = checks(&report)
        .iter()
        .find(|check| check["name"] == "root trust")
        .unwrap_or_else(|| panic!("a root trust check: {report}"));
    assert_eq!(trust["state"], "unknown", "{report}");
    assert_eq!(
        trust.get("command"),
        None,
        "certificate trust can't add the root without the bundle: {report}"
    );
    assert!(
        trust["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(AZURE_LINUX.bundle)),
        "{report}"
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
