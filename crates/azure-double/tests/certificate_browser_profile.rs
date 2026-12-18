//! Shows that `azure-double certificate trust --browser-profile <dir>` writes a certificate
//! database that SQLite reads as Chromium does, with the installation root as its only, trusted
//! certificate, and that a verifier which trusts only that certificate accepts the authority
//! leaf the root issues. It also shows that the command leaves a database alone when it holds a
//! certificate Azure Double didn't add.
//!
//! The test reads each database with the SQLite built into Node.js, so it needs `node` 22.13 or
//! later on `PATH`, builds only with the `engine` feature, and fails when `node` is missing. Run
//! it with
//! `cargo test --locked -p azure-double --features engine --test certificate_browser_profile`.

#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::SystemTime;

use azure_double_tls::InstallationRoot;
use rustls::RootCertStore;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

/// The schema and `meta` rows Chromium creates in a new profile's certificate database.
const CHROMIUM_DATABASE: &str = "
CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
INSERT INTO meta VALUES ('mmap_status', '-1'), ('version', '1'), ('last_compatible_version', '1');
CREATE TABLE certificates(sha256hash_hex TEXT PRIMARY KEY,der_cert BLOB NOT NULL,trust_settings BLOB NOT NULL);
";

/// Reads, or with `sql` first changes, the SQLite database at argv[1], and prints what Chromium
/// reads from it: the integrity check, then each certificate row in hexadecimal.
const NODE_SCRIPT: &str = r#"
const { DatabaseSync } = require("node:sqlite");
const db = new DatabaseSync(process.argv[1]);
if (process.argv[2]) db.exec(process.argv[2]);
const hex = (bytes) => Buffer.from(bytes).toString("hex");
console.log(db.prepare("PRAGMA integrity_check").get().integrity_check);
for (const row of db.prepare("SELECT sha256hash_hex, der_cert, trust_settings FROM certificates").all())
  console.log([row.sha256hash_hex, hex(row.der_cert), hex(row.trust_settings)].join(" "));
db.close();
"#;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// An empty directory for one test.
fn test_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("browser-profile-{test}"));
    if path.exists() {
        fs::remove_dir_all(&path).expect("the old test directory is removable");
    }
    fs::create_dir_all(&path).expect("the test directory is created");
    path
}

fn azure_double(args: &[&str], home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(args)
        .env_remove("HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("SUDO_UID")
        .env("XDG_STATE_HOME", home)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double starts")
}

/// The lines `NODE_SCRIPT` prints for `database`, after running `sql` on it when given.
fn sqlite(database: &Path, sql: &str) -> Vec<String> {
    let output = Command::new("node")
        .args(["-e", NODE_SCRIPT])
        .arg(database)
        .arg(sql)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("could not start node: {error}"));
    assert!(output.status.success(), "{}", text(&output.stderr));
    text(&output.stdout).lines().map(str::to_owned).collect()
}

fn decode(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hexadecimal"))
        .collect()
}

fn verifies_for_localhost(root: Vec<u8>, leaf: &CertificateDer<'_>) -> bool {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(root))
        .expect("the root parses");
    #[expect(
        deprecated,
        reason = "the crate's server configuration uses the ring provider, so the test verifies \
                  with it too"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::new(provider))
        .build()
        .expect("the verifier builds");
    let name = ServerName::try_from("localhost").expect("localhost is a server name");
    verifier
        .verify_server_cert(leaf, &[], &name, &[], UnixTime::now())
        .is_ok()
}

#[test]
fn the_profile_database_holds_the_root_as_its_only_trusted_certificate() {
    let home = test_directory("trusted");
    let profile = home.join("profile");
    let database = profile.join("Default/ServerCertificate");
    // A profile the browser has started once has an empty database already.
    fs::create_dir_all(database.parent().expect("a parent")).expect("created");
    assert_eq!(sqlite(&database, CHROMIUM_DATABASE), ["ok"]);
    let profile_arg = profile.to_str().expect("a UTF-8 path");

    let trust = azure_double(
        &["certificate", "trust", "--browser-profile", profile_arg],
        &home,
    );
    assert_eq!(trust.status.code(), Some(0), "{}", text(&trust.stderr));

    let root = InstallationRoot::load(&home.join("azure-double"))
        .expect("a readable root")
        .expect("trust creates the root");
    let rows = sqlite(&database, "");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0], "ok");
    let fields: Vec<_> = rows[1].split(' ').collect();
    assert_eq!(
        fields[0],
        root.fingerprint().replace(':', "").to_ascii_lowercase()
    );
    assert_eq!(fields[2], "0a020803", "CERTIFICATE_TRUST_TYPE_TRUSTED");
    let stored = decode(fields[1]);
    assert_eq!(stored, root.certificate_der().as_ref());

    #[expect(
        clippy::disallowed_methods,
        reason = "the root and leaf are valid from the host clock"
    )]
    let now = SystemTime::now();
    let leaf = root.issue_authority_leaf(now).expect("an authority leaf");
    assert!(verifies_for_localhost(stored, &leaf.cert[0]));
    let other = InstallationRoot::load_or_create(&home.join("other"), now).expect("another root");
    assert!(!verifies_for_localhost(
        other.certificate_der().to_vec(),
        &leaf.cert[0]
    ));
}

#[test]
fn a_certificate_azure_double_did_not_add_keeps_the_database_unchanged() {
    let home = test_directory("foreign");
    let profile = home.join("profile");
    let database = profile.join("Default/ServerCertificate");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    assert_eq!(azure_double(&trust, &home).status.code(), Some(0));
    sqlite(
        &database,
        "INSERT INTO certificates VALUES ('ab', x'3000', x'0a020803')",
    );
    let before = fs::read(&database).expect("the database");

    for command in ["trust", "untrust"] {
        let output = azure_double(
            &["certificate", command, "--browser-profile", profile_arg],
            &home,
        );
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(output.stdout, b"", "{command}");
        assert!(
            text(&output.stderr).contains("holds certificates that Azure Double didn't add"),
            "{command}: {}",
            text(&output.stderr)
        );
        assert_eq!(fs::read(&database).expect("kept"), before, "{command}");
    }
}
