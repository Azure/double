//! Checks with OpenSSL that the published certificate directory works as an `SSL_CERT_DIR`
//! directory: OpenSSL looks a certificate up by the file name `<subject hash>.0`.
//!
//! The test needs the `openssl` command on `PATH` and fails when it is missing. Run it with
//! `cargo test --locked -p azure-double-tls --features engine --test published_certificate_openssl`.
//! It runs only on Unix systems, where OpenSSL is the verifier that reads these files and
//! the `openssl` command is part of the system.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

use azure_double_tls::{InstallationRoot, ROOT_FILE_NAME};

fn openssl(directory: &Path, arguments: &[&str]) -> Output {
    Command::new("openssl")
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap_or_else(|error| panic!("could not start openssl; put OpenSSL on PATH: {error}"))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The current time. OpenSSL checks validity against the host clock.
fn now() -> SystemTime {
    #[expect(
        clippy::disallowed_methods,
        reason = "OpenSSL checks validity against the host clock"
    )]
    SystemTime::now()
}

fn state_directory(test: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("openssl-{test}"));
    if fs::symlink_metadata(&directory).is_ok() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    directory
}

#[test]
fn the_published_file_is_named_by_openssls_subject_hash() {
    let directory = state_directory("subject-hash");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let published = root.publish_certificate(&directory).unwrap();
    let hashed = openssl(
        &directory,
        &["x509", "-in", ROOT_FILE_NAME, "-noout", "-subject_hash"],
    );
    assert!(hashed.status.success(), "{}", text(&hashed));
    let hash = String::from_utf8_lossy(&hashed.stdout).trim().to_owned();
    let names: Vec<String> = fs::read_dir(published.directory())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, [format!("{hash}.0")]);
}

/// `-no-CAfile` and `-no-CAstore` leave the published directory as the only place OpenSSL looks
/// for the root, so the check can't pass through the system's own trust store.
#[test]
fn openssl_finds_the_root_in_the_published_directory() {
    let directory = state_directory("capath");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let published = root.publish_certificate(&directory).unwrap();
    let leaf = root.issue_leaf(std::iter::empty(), now()).unwrap();
    fs::write(directory.join("authority.der"), leaf.cert[0].as_ref()).unwrap();
    let converted = openssl(
        &directory,
        &[
            "x509",
            "-inform",
            "DER",
            "-in",
            "authority.der",
            "-out",
            "authority.pem",
        ],
    );
    assert!(converted.status.success(), "{}", text(&converted));
    let certificates = published.directory().to_str().expect("a UTF-8 path");

    let verified = openssl(
        &directory,
        &[
            "verify",
            "-no-CAfile",
            "-no-CAstore",
            "-CApath",
            certificates,
            "-purpose",
            "sslserver",
            "-verify_hostname",
            "localhost",
            "authority.pem",
        ],
    );
    assert!(verified.status.success(), "{}", text(&verified));

    let empty = directory.join("empty");
    fs::create_dir(&empty).unwrap();
    let unverified = openssl(
        &directory,
        &[
            "verify",
            "-no-CAfile",
            "-no-CAstore",
            "-CApath",
            empty.to_str().expect("a UTF-8 path"),
            "authority.pem",
        ],
    );
    assert!(!unverified.status.success(), "{}", text(&unverified));
}
