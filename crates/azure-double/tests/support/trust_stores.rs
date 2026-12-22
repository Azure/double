//! A snapshot of every trust store a Debian, Ubuntu, Fedora, or Azure Linux system keeps, or of
//! any other files, for tests that check which commands change them.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

/// Every place such a system keeps trusted certificates: the sources `update-ca-certificates`
/// and `update-ca-trust` read, the files they write, the NSS database, and the .NET store in
/// root's home directory.
const TRUST_STORES: [&str; 9] = [
    "/etc/ssl",
    "/etc/ca-certificates",
    "/etc/ca-certificates.conf",
    "/usr/local/share/ca-certificates",
    "/usr/share/ca-certificates",
    "/etc/pki",
    "/usr/share/pki",
    "/root/.pki",
    "/root/.dotnet/corefx/cryptography/x509stores",
];

/// Every file, link, and directory in the trust stores, with its mode and contents, its link
/// target, or why it couldn't be read.
pub fn trust_stores() -> BTreeMap<PathBuf, String> {
    snapshot(TRUST_STORES)
}

/// Every file, link, and directory at or under each of `paths`, recorded as [`trust_stores`]
/// records them.
pub fn snapshot<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    for path in paths {
        record(path.as_ref(), &mut found);
    }
    found
}

/// The paths that differ between two snapshots, each marked `added`, `removed`, or `changed`,
/// so a failed comparison names the paths instead of printing every certificate.
pub fn changes(
    before: &BTreeMap<PathBuf, String>,
    after: &BTreeMap<PathBuf, String>,
) -> Vec<String> {
    let mut changes = Vec::new();
    for (path, entry) in before {
        match after.get(path) {
            None => changes.push(format!("removed {}", path.display())),
            Some(now) if now != entry => changes.push(format!("changed {}", path.display())),
            Some(_) => {}
        }
    }
    for (path, entry) in after {
        if !before.contains_key(path) {
            let summary: String = entry.chars().take(120).collect();
            changes.push(format!("added {} ({summary})", path.display()));
        }
    }
    changes
}

fn record(path: &Path, found: &mut BTreeMap<PathBuf, String>) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    let mode = metadata.permissions().mode();
    let entry = if metadata.is_symlink() {
        match fs::read_link(path) {
            Ok(target) => format!("link to {}", target.display()),
            Err(error) => format!("unreadable link: {error}"),
        }
    } else if metadata.is_dir() {
        match fs::read_dir(path) {
            Ok(children) => {
                for child in children.flatten() {
                    record(&child.path(), found);
                }
                format!("directory {mode:o}")
            }
            Err(error) => format!("unreadable directory {mode:o}: {error}"),
        }
    } else {
        match fs::read(path) {
            Ok(contents) => format!("file {mode:o} {}", String::from_utf8_lossy(&contents)),
            Err(error) => format!("unreadable file {mode:o}: {error}"),
        }
    };
    found.insert(path.to_owned(), entry);
}
