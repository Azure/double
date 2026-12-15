//! Stores the installation root in a state directory and loads it back.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_tls::{InstallationRoot, ROOT_FILE_NAME, RootError};
use rustls::RootCertStore;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

const NOW_SECONDS: u64 = 1_800_000_000;

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(NOW_SECONDS)
}

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn state_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("root-storage-{test}"));
    if path.exists() {
        fs::remove_dir_all(&path).expect("the old test directory is removable");
    }
    path
}

fn verifies_for_localhost(root: &CertificateDer<'static>, leaf: &CertificateDer<'_>) -> bool {
    let mut roots = RootCertStore::empty();
    roots.add(root.clone()).expect("the root parses");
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
    let at = UnixTime::since_unix_epoch(Duration::from_secs(NOW_SECONDS));
    verifier
        .verify_server_cert(leaf, &[], &name, &[], at)
        .is_ok()
}

#[test]
fn load_or_create_creates_the_root_once_and_then_loads_it() {
    let directory = state_directory("create-once");
    let created = InstallationRoot::load_or_create(&directory, now()).unwrap();
    assert!(directory.join(ROOT_FILE_NAME).is_file());
    let loaded = InstallationRoot::load_or_create(&directory, now()).unwrap();
    assert_eq!(created.fingerprint(), loaded.fingerprint());
    assert_eq!(created.certificate_der(), loaded.certificate_der());
}

#[test]
fn a_loaded_root_issues_leaves_that_chain_to_the_stored_certificate() {
    let directory = state_directory("loaded-issues");
    let created = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let loaded = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let leaf = loaded.issue_authority_leaf(now()).unwrap();
    assert!(verifies_for_localhost(
        created.certificate_der(),
        &leaf.cert[0]
    ));
}

#[test]
fn each_state_directory_gets_its_own_root() {
    let first = InstallationRoot::load_or_create(&state_directory("own-a"), now()).unwrap();
    let second = InstallationRoot::load_or_create(&state_directory("own-b"), now()).unwrap();
    assert_ne!(first.fingerprint(), second.fingerprint());
    let leaf = second.issue_authority_leaf(now()).unwrap();
    assert!(!verifies_for_localhost(
        first.certificate_der(),
        &leaf.cert[0]
    ));
}

#[test]
fn the_root_file_holds_the_key_and_then_the_certificate_without_carriage_returns() {
    let directory = state_directory("file-format");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let text = fs::read_to_string(directory.join(ROOT_FILE_NAME)).unwrap();
    assert!(text.starts_with("-----BEGIN PRIVATE KEY-----\n"), "{text}");
    assert!(text.ends_with(&root.certificate_pem()), "{text}");
    assert!(!text.contains('\r'));
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_the_root_file() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = state_directory("file-mode");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    let mode = fs::metadata(directory.join(ROOT_FILE_NAME))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
}

/// The state directory and any parent it creates are private to the owner, so another account
/// can't add or replace a root file.
#[cfg(unix)]
#[test]
fn only_the_owner_can_open_the_directories_it_creates() {
    use std::os::unix::fs::PermissionsExt as _;

    let parent = state_directory("directory-mode");
    let directory = parent.join("state");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    for created in [&parent, &directory] {
        let mode = fs::metadata(created).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}: {mode:o}", created.display());
    }
}
#[test]
fn creating_the_root_leaves_no_other_files() {
    let directory = state_directory("no-leftovers");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    let names: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [ROOT_FILE_NAME]);
}

#[test]
fn a_root_file_without_a_root_is_reported() {
    let directory = state_directory("malformed");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(ROOT_FILE_NAME), "not a root\n").unwrap();
    let refused = InstallationRoot::load_or_create(&directory, now());
    assert!(
        matches!(refused, Err(RootError::Malformed { .. })),
        "{refused:?}"
    );
    let message = refused.unwrap_err().to_string();
    assert!(
        message.ends_with("Azure Double leaves the file unchanged."),
        "{message}"
    );
    let unchanged = fs::read_to_string(directory.join(ROOT_FILE_NAME)).unwrap();
    assert_eq!(
        unchanged, "not a root\n",
        "a malformed file is never replaced"
    );
}

#[test]
fn a_root_file_whose_key_does_not_belong_to_its_certificate_is_reported() {
    let first = state_directory("mismatch-a");
    let second = state_directory("mismatch-b");
    InstallationRoot::load_or_create(&first, now()).unwrap();
    let other = InstallationRoot::load_or_create(&second, now()).unwrap();
    let text = fs::read_to_string(first.join(ROOT_FILE_NAME)).unwrap();
    let (key, _certificate) = text.split_at(text.find("-----BEGIN CERTIFICATE-----").unwrap());
    let mixed = format!("{key}{}", other.certificate_pem());
    fs::write(first.join(ROOT_FILE_NAME), &mixed).unwrap();
    let refused = InstallationRoot::load_or_create(&first, now());
    assert!(
        matches!(refused, Err(RootError::Malformed { .. })),
        "{refused:?}"
    );
    let unchanged = fs::read_to_string(first.join(ROOT_FILE_NAME)).unwrap();
    assert_eq!(unchanged, mixed, "a malformed file is never replaced");
}
