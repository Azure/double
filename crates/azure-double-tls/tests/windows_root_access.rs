//! Windows keeps the installation root under access lists that grant only the user, `SYSTEM`,
//! and Administrators, the counterpart of the owner-only modes Unix keeps it under. These tests
//! cover what only Windows has: access-list entries a path inherits from its parent, and
//! junctions.

#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_tls::{InstallationRoot, ROOT_FILE_NAME, RootError};
use azure_double_windows_security::{Sid, create_file, open_no_follow, security_of};

#[path = "support/access.rs"]
#[expect(
    dead_code,
    reason = "these tests grant access and check it; they never make a symbolic link"
)]
mod access;

use access::{assert_private, make_private};

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn scratch(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("windows-{test}"));
    if fs::symlink_metadata(&path).is_ok() {
        fs::remove_dir_all(&path).expect("the old test directory is removable");
    }
    fs::create_dir_all(&path).expect("a test directory");
    path
}

/// Gives every path created under `directory` the entry `grant`, as a shared parent does.
fn inherit(directory: &Path, grant: &str) {
    let output = Command::new("icacls")
        .arg(directory)
        .args(["/grant", grant])
        .output()
        .expect("icacls runs");
    assert!(output.status.success(), "icacls: {output:?}");
}

fn assert_not_private(refused: &Result<InstallationRoot, RootError>, path: &Path, reason: &str) {
    let Err(RootError::NotPrivate {
        path: named,
        reason: given,
    }) = refused
    else {
        panic!("{}: {refused:?}", path.display());
    };
    assert_eq!(named, path);
    assert!(given.contains(reason), "{given}");
}

/// A root file written where Users inherit read access gives every user the key.
#[test]
fn a_root_file_that_inherits_read_access_for_users_is_refused() {
    let shared = scratch("inherited-file");
    let directory = shared.join("state");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    let path = directory.join(ROOT_FILE_NAME);
    let pem = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    // Let the file inherit from the state directory, and the state directory grant Users read.
    inherit(&directory, "*S-1-5-32-545:(OI)(R)");
    fs::write(&path, &pem).unwrap();

    let refused = InstallationRoot::load_or_create(&directory, now());
    assert_not_private(&refused, &path, "other users can read or change it");
    let message = refused.expect_err("refused").to_string();
    assert!(message.contains("icacls"), "{message}");
    assert_eq!(
        fs::read(&path).unwrap(),
        pem,
        "a refused file is never replaced"
    );
}

/// A state directory created under a parent that lets Everyone change its children could have
/// its root file replaced by another user.
#[test]
fn a_state_directory_that_inherits_change_access_for_everyone_is_refused() {
    let shared = scratch("inherited-directory");
    inherit(&shared, "*S-1-1-0:(OI)(CI)(M)");
    let directory = shared.join("state");
    fs::create_dir(&directory).unwrap();

    let refused = InstallationRoot::load_or_create(&directory, now());
    assert_not_private(&refused, &directory, "other users can change its contents");
    assert!(!directory.join(ROOT_FILE_NAME).exists());
}

/// Any right beyond reading a directory lets another user change it: with only the right to
/// write its attributes, a user can make an empty directory a junction.
#[test]
fn a_state_directory_others_can_write_the_attributes_of_is_refused() {
    let shared = scratch("inherited-attributes");
    inherit(&shared, "*S-1-1-0:(OI)(CI)(WA)");
    let directory = shared.join("state");
    fs::create_dir(&directory).unwrap();

    let refused = InstallationRoot::load_or_create(&directory, now());
    assert_not_private(&refused, &directory, "other users can change its contents");
}

/// The refusal ends with a PowerShell command, and running it lets the root load.
#[test]
fn the_command_in_a_refusal_makes_the_state_directory_private() {
    let shared = scratch("suggested-command");
    inherit(&shared, "*S-1-1-0:(OI)(CI)(M)");
    let directory = shared.join("it's \u{2018}(state)\u{2019} `$HOME");
    fs::create_dir(&directory).unwrap();
    let Err(RootError::NotPrivate { reason, .. }) =
        InstallationRoot::load_or_create(&directory, now())
    else {
        panic!("a directory Everyone can change is refused");
    };
    let (_, command) = reason
        .split_once("in PowerShell: ")
        .unwrap_or_else(|| panic!("the refusal names a PowerShell command: {reason}"));

    let script = shared.join("fix.ps1");
    // A UTF-8 byte order mark makes Windows PowerShell read the script as UTF-8.
    fs::write(&script, format!("\u{feff}{command}\nexit $LASTEXITCODE\n")).unwrap();
    let output = Command::new("powershell")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"])
        .arg(&script)
        .output()
        .expect("PowerShell runs");
    assert!(output.status.success(), "{command}: {output:?}");

    InstallationRoot::load_or_create(&directory, now()).unwrap();
    assert_private(&directory);
}

/// Azure Double creates its directories and the root file with access lists of their own, so a
/// broad entry on a parent it did not create doesn't reach them.
#[test]
fn a_root_created_under_a_shared_parent_inherits_nothing() {
    let shared = scratch("shared-parent");
    inherit(&shared, "*S-1-1-0:(OI)(CI)(R)");
    let directory = shared.join("azure-double").join("state");
    InstallationRoot::load_or_create(&directory, now()).unwrap();
    assert_private(directory.parent().unwrap());
    assert_private(&directory);
    assert_private(&directory.join(ROOT_FILE_NAME));
}

#[test]
fn private_file_creation_sets_the_owner_and_does_not_replace_an_existing_file() {
    let shared = scratch("private-file");
    inherit(&shared, "*S-1-1-0:(OI)(R)");
    let path = shared.join("private.txt");
    let owner = Sid::current_user().expect("the process has a user SID");
    let system = Sid::local_system();
    let admins = Sid::administrators();
    let trustees = [&owner, &system, &admins];

    let mut created = create_file(&path, &owner, &trustees).expect("create a new private file");
    std::io::Write::write_all(&mut created, b"synthetic contents").expect("write fixture");
    drop(created);

    let opened = open_no_follow(&path).expect("reopen the file");
    assert_eq!(security_of(&opened).expect("read the owner").owner, owner);
    drop(opened);
    assert_private(&path);

    let error = create_file(&path, &owner, &trustees).expect_err("the file already exists");
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read(&path).expect("the file is still readable"),
        b"synthetic contents"
    );
    assert_private(&path);
    fs::remove_dir_all(shared).expect("remove the test directory");
}

fn junction(link: &Path, target: &Path) {
    let output = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("cmd runs");
    assert!(output.status.success(), "mklink /J: {output:?}");
}

#[test]
fn a_state_directory_that_is_a_junction_is_refused() {
    let base = scratch("junction");
    let target = base.join("target");
    fs::create_dir(&target).unwrap();
    make_private(&target);
    let link = base.join("state");
    junction(&link, &target);

    let refused = InstallationRoot::load_or_create(&link, now());
    assert_not_private(&refused, &link, "symbolic link");
    assert!(!target.join(ROOT_FILE_NAME).exists());
}
