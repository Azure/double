//! Stores the installation root in a state directory and loads it back. Only Unix systems keep a
//! root, so these tests run only there.

#![cfg(unix)]

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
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

/// Writes a new file that only its owner can read, as Azure Double writes the root file.
fn write_private(path: &Path, contents: &str) {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .expect("a new file")
        .write_all(contents.as_bytes())
        .expect("a writable file");
}

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn state_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("root-storage-{test}"));
    if fs::symlink_metadata(&path).is_ok() {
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
    write_private(&directory.join(ROOT_FILE_NAME), "not a root\n");
    let refused = InstallationRoot::load_or_create(&directory, now());
    assert!(
        matches!(refused, Err(RootError::Malformed { .. })),
        "{refused:?}"
    );
    let message = refused.expect_err("refused").to_string();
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

/// Checks that the root can't be loaded from `directory`, that the error names `path` and gives
/// `reason`, and that `path` still holds `before`.
fn assert_refused(directory: &Path, path: &Path, reason: &str) {
    let before = fs::symlink_metadata(path).ok().map(|_| snapshot(path));
    let refused = InstallationRoot::load_or_create(directory, now());
    let Err(RootError::NotPrivate {
        path: named,
        reason: given,
    }) = &refused
    else {
        panic!("{}: {refused:?}", path.display());
    };
    assert_eq!(named, path);
    assert!(given.contains(reason), "{given}");
    let message = refused.expect_err("refused").to_string();
    assert!(
        message.contains(&path.display().to_string()) && message.contains(reason),
        "{message}"
    );
    let after = fs::symlink_metadata(path).ok().map(|_| snapshot(path));
    assert_eq!(before, after, "{} changed", path.display());
}

/// The type, mode, and contents of a path, without following a symbolic link at the path.
fn snapshot(path: &Path) -> (String, u32, Vec<u8>) {
    use std::os::unix::fs::PermissionsExt as _;

    let metadata = fs::symlink_metadata(path).expect("the path exists");
    let contents = if metadata.is_file() {
        fs::read(path).expect("a readable file")
    } else if metadata.is_symlink() {
        fs::read_link(path)
            .expect("a readable link")
            .into_os_string()
            .into_encoded_bytes()
    } else {
        Vec::new()
    };
    (
        format!("{:?}", metadata.file_type()),
        metadata.permissions().mode(),
        contents,
    )
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("a mode the owner can set");
}

/// Another user who can change the state directory could replace the root file, so the root is
/// neither read from nor written to such a directory.
#[test]
fn a_state_directory_other_users_can_change_is_refused() {
    for (test, mode) in [
        ("directory-group-writable", 0o770),
        ("directory-world-writable", 0o1777),
    ] {
        let directory = state_directory(test);
        fs::create_dir_all(&directory).unwrap();
        set_mode(&directory, mode);
        assert_refused(
            &directory,
            &directory,
            "other users can change its contents",
        );
        assert!(!directory.join(ROOT_FILE_NAME).exists(), "{test}");
    }
}

#[test]
fn a_state_directory_that_is_a_symbolic_link_is_refused() {
    let target = state_directory("linked-target");
    fs::create_dir_all(&target).unwrap();
    set_mode(&target, 0o700);
    let link = state_directory("linked-directory");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_refused(&link, &link, "symbolic link");
    assert!(!target.join(ROOT_FILE_NAME).exists());
}

/// Another user who can read the root file has the root's private key.
#[test]
fn a_root_file_other_users_can_read_or_change_is_refused() {
    for (test, mode) in [
        ("file-group-readable", 0o640),
        ("file-world-writable", 0o602),
    ] {
        let directory = state_directory(test);
        InstallationRoot::load_or_create(&directory, now()).unwrap();
        let path = directory.join(ROOT_FILE_NAME);
        set_mode(&path, mode);
        assert_refused(&directory, &path, "other users can read or change it");
    }
}

#[test]
fn a_root_file_that_is_a_symbolic_link_is_refused() {
    let elsewhere = state_directory("linked-file-target");
    InstallationRoot::load_or_create(&elsewhere, now()).unwrap();
    let directory = state_directory("linked-file");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(ROOT_FILE_NAME);
    std::os::unix::fs::symlink(elsewhere.join(ROOT_FILE_NAME), &path).unwrap();
    assert_refused(&directory, &path, "symbolic link");
}

#[test]
fn a_root_file_that_is_not_a_regular_file_is_refused() {
    let directory = state_directory("not-a-file");
    let path = directory.join(ROOT_FILE_NAME);
    fs::create_dir_all(&path).unwrap();
    set_mode(&path, 0o700);
    assert_refused(&directory, &path, "a directory");

    // Opening a named pipe for reading would wait for a writer, so the check must not stall.
    let directory = state_directory("named-pipe");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(ROOT_FILE_NAME);
    let made = std::process::Command::new("mkfifo")
        .args(["-m", "600"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo: {made}");
    assert_refused(&directory, &path, "a named pipe");
}

#[test]
fn an_oversized_root_file_is_reported() {
    let directory = state_directory("oversized");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    let path = directory.join(ROOT_FILE_NAME);
    let padded = format!(
        "{}{}",
        fs::read_to_string(&path).unwrap(),
        "\n".repeat(64 * 1024)
    );
    fs::remove_file(&path).unwrap();
    write_private(&path, &padded);
    let refused = InstallationRoot::load_or_create(&directory, now());
    assert!(
        matches!(&refused, Err(RootError::Malformed { reason, .. }) if reason.contains("64 KiB")),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), padded);
}

/// The names in `directory`, sorted.
fn file_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .expect("a readable directory")
        .map(|entry| {
            entry
                .expect("a directory entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    names
}

/// `load` never creates a root or a directory, so commands that only read the root, such as
/// `untrust`, leave the state as they found it.
#[test]
fn load_finds_no_root_and_creates_nothing() {
    let directory = state_directory("load-missing");
    let loaded = InstallationRoot::load(&directory).unwrap();
    assert!(loaded.is_none(), "{loaded:?}");
    assert!(
        fs::symlink_metadata(&directory).is_err(),
        "load created {}",
        directory.display()
    );

    fs::create_dir_all(&directory).unwrap();
    set_mode(&directory, 0o700);
    let loaded = InstallationRoot::load(&directory).unwrap();
    assert!(loaded.is_none(), "{loaded:?}");
    assert_eq!(file_names(&directory), Vec::<String>::new());
}

#[test]
fn load_returns_the_stored_root() {
    let directory = state_directory("load-stored");
    let created = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let loaded = InstallationRoot::load(&directory)
        .unwrap()
        .expect("a stored root");
    assert_eq!(created.fingerprint(), loaded.fingerprint());
}

#[test]
fn load_refuses_a_root_file_other_users_can_read() {
    let directory = state_directory("load-readable");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    let path = directory.join(ROOT_FILE_NAME);
    set_mode(&path, 0o644);
    let refused = InstallationRoot::load(&directory);
    assert!(
        matches!(&refused, Err(RootError::NotPrivate { path: named, .. }) if *named == path),
        "{refused:?}"
    );
}

/// Rotation replaces the root file in one step, so a reader sees the old root or the new one and
/// never a partly written file.
#[test]
fn replace_stores_a_new_root_in_place_of_the_old_one() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = state_directory("replace");
    let old = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let new = InstallationRoot::replace(&directory, now()).unwrap();
    assert_ne!(old.fingerprint(), new.fingerprint());
    let loaded = InstallationRoot::load(&directory)
        .unwrap()
        .expect("a stored root");
    assert_eq!(loaded.fingerprint(), new.fingerprint());
    assert_eq!(file_names(&directory), [ROOT_FILE_NAME]);
    let mode = fs::metadata(directory.join(ROOT_FILE_NAME))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
}

#[test]
fn replace_creates_a_root_when_there_is_none() {
    let directory = state_directory("replace-missing");
    let created = InstallationRoot::replace(&directory, now()).unwrap();
    let loaded = InstallationRoot::load(&directory)
        .unwrap()
        .expect("a stored root");
    assert_eq!(created.fingerprint(), loaded.fingerprint());
}

#[test]
fn replace_refuses_a_state_directory_other_users_can_change() {
    let directory = state_directory("replace-shared");
    fs::create_dir_all(&directory).unwrap();
    set_mode(&directory, 0o777);
    let refused = InstallationRoot::replace(&directory, now());
    assert!(
        matches!(&refused, Err(RootError::NotPrivate { path, .. }) if *path == directory),
        "{refused:?}"
    );
    assert_eq!(file_names(&directory), Vec::<String>::new());
}
