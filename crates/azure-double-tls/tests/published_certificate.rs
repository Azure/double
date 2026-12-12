//! Publishes the installation root's certificate where programs that read `SSL_CERT_DIR` or
//! `NODE_EXTRA_CA_CERTS` find it. Only Unix systems keep a root, so these tests run only there.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_tls::{
    CERTIFICATE_DIRECTORY_NAME, CERTIFICATE_FILE_NAME, InstallationRoot, ROOT_FILE_NAME, RootError,
};

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn state_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("published-{test}"));
    if fs::symlink_metadata(&path).is_ok() {
        fs::remove_dir_all(&path).expect("the old test directory is removable");
    }
    path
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

/// The one file in a published certificate directory, which OpenSSL names `<subject hash>.0`.
fn only_hash_name(directory: &Path) -> String {
    let names = file_names(directory);
    let [name] = names.as_slice() else {
        panic!("expected one file in {}: {names:?}", directory.display());
    };
    let hash = name.strip_suffix(".0").unwrap_or_default();
    assert!(
        hash.len() == 8
            && hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{name} is not an OpenSSL subject-hash name"
    );
    name.clone()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("the path exists")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn publishing_writes_the_certificate_and_never_the_key() {
    let directory = state_directory("contents");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let published = root.publish_certificate(&directory).unwrap();

    assert_eq!(
        published.directory(),
        directory.join(CERTIFICATE_DIRECTORY_NAME)
    );
    assert_eq!(published.file(), directory.join(CERTIFICATE_FILE_NAME));
    let name = only_hash_name(published.directory());
    for path in [
        published.directory().join(name),
        published.file().to_owned(),
    ] {
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, root.certificate_pem(), "{}", path.display());
        assert!(!text.contains("PRIVATE KEY"), "{}", path.display());
    }
    assert_eq!(
        file_names(&directory),
        [
            CERTIFICATE_DIRECTORY_NAME,
            CERTIFICATE_FILE_NAME,
            ROOT_FILE_NAME
        ]
    );
}

#[test]
fn only_the_owner_can_open_the_published_files() {
    let directory = state_directory("modes");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let published = root.publish_certificate(&directory).unwrap();
    let name = only_hash_name(published.directory());
    assert_eq!(mode(published.directory()), 0o700);
    assert_eq!(mode(&published.directory().join(name)), 0o600);
    assert_eq!(mode(published.file()), 0o600);
}

#[test]
fn publishing_again_changes_nothing() {
    let directory = state_directory("again");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let first = root.publish_certificate(&directory).unwrap();
    let first_name = only_hash_name(first.directory());
    let second = root.publish_certificate(&directory).unwrap();
    assert_eq!(first.directory(), second.directory());
    assert_eq!(first.file(), second.file());
    assert_eq!(only_hash_name(second.directory()), first_name);
    assert_eq!(
        fs::read_to_string(second.file()).unwrap(),
        root.certificate_pem()
    );
}

/// The paths stay the same after a rotation, so settings printed before it still find the new
/// root once it is published.
#[test]
fn publishing_a_replaced_root_replaces_the_old_certificate() {
    let directory = state_directory("rotated");
    let old = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let old_published = old.publish_certificate(&directory).unwrap();
    let old_name = only_hash_name(old_published.directory());

    let new = InstallationRoot::replace(&directory, now()).unwrap();
    let new_published = new.publish_certificate(&directory).unwrap();
    assert_eq!(new_published.directory(), old_published.directory());
    assert_eq!(new_published.file(), old_published.file());
    let new_name = only_hash_name(new_published.directory());
    assert_ne!(new_name, old_name);
    assert_eq!(
        fs::read_to_string(new_published.directory().join(new_name)).unwrap(),
        new.certificate_pem()
    );
    assert_eq!(
        fs::read_to_string(new_published.file()).unwrap(),
        new.certificate_pem()
    );
}

/// .NET on Linux loads every file in an `SSL_CERT_DIR` directory, so the directory holds only the
/// current root.
#[test]
fn publishing_removes_other_files_from_the_certificate_directory() {
    let directory = state_directory("stale");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let certificates = directory.join(CERTIFICATE_DIRECTORY_NAME);
    fs::create_dir(&certificates).unwrap();
    fs::set_permissions(&certificates, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(certificates.join("0badc0de.0"), "stale").unwrap();
    fs::write(certificates.join("notes.txt"), "stale").unwrap();

    let published = root.publish_certificate(&directory).unwrap();
    only_hash_name(published.directory());
}

#[test]
fn publishing_refuses_a_certificate_directory_other_users_can_change() {
    let directory = state_directory("shared");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let certificates = directory.join(CERTIFICATE_DIRECTORY_NAME);
    fs::create_dir(&certificates).unwrap();
    fs::set_permissions(&certificates, fs::Permissions::from_mode(0o777)).unwrap();

    let refused = root.publish_certificate(&directory);
    assert!(
        matches!(&refused, Err(RootError::NotPrivate { path, .. }) if *path == certificates),
        "{refused:?}"
    );
    assert_eq!(file_names(&certificates), Vec::<String>::new());
}

#[test]
fn publishing_refuses_a_certificate_directory_that_is_a_symbolic_link() {
    let elsewhere = state_directory("linked-target");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o700)).unwrap();
    let directory = state_directory("linked");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    let certificates = directory.join(CERTIFICATE_DIRECTORY_NAME);
    std::os::unix::fs::symlink(&elsewhere, &certificates).unwrap();

    let refused = root.publish_certificate(&directory);
    assert!(
        matches!(&refused, Err(RootError::NotPrivate { path, reason })
            if *path == certificates && reason.contains("symbolic link")),
        "{refused:?}"
    );
    assert_eq!(file_names(&elsewhere), Vec::<String>::new());
}

#[test]
fn publishing_refuses_a_state_directory_other_users_can_change() {
    let directory = state_directory("shared-state");
    let root = InstallationRoot::load_or_create(&directory, now()).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o777)).unwrap();
    let refused = root.publish_certificate(&directory);
    assert!(
        matches!(&refused, Err(RootError::NotPrivate { path, .. }) if *path == directory),
        "{refused:?}"
    );
    assert_eq!(file_names(&directory), [ROOT_FILE_NAME]);
}
