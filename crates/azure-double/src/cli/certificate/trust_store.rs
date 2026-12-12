//! `trust`, `untrust`, and `rotate` on Linux. Each adds or removes the installation root
//! certificate in the directory where the system's CA tool reads certificates a person adds,
//! then runs that tool to rebuild the system certificate bundle:
//! `update-ca-certificates` on Debian and Ubuntu, and `update-ca-trust` on Fedora, Red Hat
//! Enterprise Linux, and Azure Linux. Azure Double names each certificate it adds
//! `azure-double-root-<fingerprint>.crt`, and removes only files named that way.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode, Stdio};

use azure_double_tls::InstallationRoot;

use super::{Command, fail, now};

/// A Linux trust store: the directory where a person adds a certificate authority, and the
/// command that rebuilds the system bundle from it.
struct System {
    anchors: &'static str,
    refresh: &'static [&'static str],
    /// Links the refresh command makes to each anchor but doesn't remove with it.
    links: Option<Links>,
}

/// For each anchor `<name>.crt`, `update-ca-certificates` links `<name>.pem` to it in
/// `directory`, and `openssl rehash` links a subject-hash name such as `5be68a17.0` to that.
/// When a person removes an anchor, `update-ca-certificates` leaves both links behind, so
/// Azure Double removes the first and runs `rehash`, which replaces every hash link.
struct Links {
    directory: &'static str,
    rehash: &'static [&'static str],
}

static SYSTEMS: [System; 2] = [
    // Debian and Ubuntu: update-ca-certificates(8) reads `*.crt` files in this directory.
    System {
        anchors: "/usr/local/share/ca-certificates",
        refresh: &["/usr/sbin/update-ca-certificates"],
        links: Some(Links {
            directory: "/etc/ssl/certs",
            rehash: &["/usr/bin/openssl", "rehash", "/etc/ssl/certs"],
        }),
    },
    // Fedora, Red Hat Enterprise Linux, and Azure Linux: update-ca-trust(8) rebuilds every
    // file it writes from the anchors.
    System {
        anchors: "/etc/pki/ca-trust/source/anchors",
        refresh: &["/usr/bin/update-ca-trust", "extract"],
        links: None,
    },
];

const ANCHOR_PREFIX: &str = "azure-double-root-";
const ANCHOR_SUFFIX: &str = ".crt";
/// The file in the anchor directory that records a change the system bundle doesn't reflect
/// yet. Azure Double writes it before it changes an anchor and removes it once the refresh
/// command succeeds, so a command that follows a failed refresh runs it again. Neither CA tool
/// reads it: `update-ca-certificates` reads only `*.crt` files, and `update-ca-trust` skips a
/// file that holds no certificate.
const REFRESH_PENDING: &str = ".azure-double-refresh-pending";

pub(super) fn trust(state: &Path) -> io::Result<ExitCode> {
    let system = match system(Command::Trust) {
        Ok(system) => system,
        Err(problem) => return fail(problem),
    };
    let root = match InstallationRoot::load_or_create(state, now())
        .and_then(|root| root.publish_certificate(state).map(|_| root))
    {
        Ok(root) => root,
        Err(error) => return fail(error),
    };
    let pem = root.certificate_pem();
    let anchor = system.anchor(&root);
    if fs::read(&anchor).is_ok_and(|contents| contents == pem.as_bytes()) {
        if system.refresh_pending() {
            return finish_refresh(system, "azure-double certificate untrust");
        }
        writeln!(
            io::stdout().lock(),
            "Nothing changed: the system trust store already holds the installation root {}.",
            root.fingerprint()
        )?;
        return Ok(ExitCode::SUCCESS);
    }

    let scope = scope();
    state_change(
        &format!(
            "Add the installation root {} to the trust store of {scope} as {}, then rebuild \
             the system certificate bundle with {}.",
            root.fingerprint(),
            anchor.display(),
            system.refresh_command()
        ),
        &format!(
            "Programs in {scope} that use the system trust store accept the certificates the \
             installation root issues for localhost, 127.0.0.0/8, and ::1."
        ),
        "azure-double certificate untrust",
    )?;
    if let Err(problem) = system.mark_refresh_pending() {
        return fail(problem);
    }
    if let Err(error) = write_anchor(&anchor, &pem) {
        return fail(format!("Cannot write {}: {error}", anchor.display()));
    }
    if let Err(problem) = system.refresh() {
        return fail(undo_anchor(&anchor, &problem, system));
    }
    writeln!(
        io::stdout().lock(),
        "Trusted the installation root {}.",
        root.fingerprint()
    )?;
    Ok(ExitCode::SUCCESS)
}

pub(super) fn untrust() -> io::Result<ExitCode> {
    let system = match system(Command::Untrust) {
        Ok(system) => system,
        Err(problem) => return fail(problem),
    };
    let anchors = match system.anchors() {
        Ok(anchors) => anchors,
        Err(error) => return fail(format!("Cannot read {}: {error}", system.anchors)),
    };
    if anchors.is_empty() {
        if system.refresh_pending() {
            return finish_refresh(system, "azure-double certificate trust");
        }
        writeln!(
            io::stdout().lock(),
            "Nothing changed: the system trust store holds no Azure Double installation root."
        )?;
        return Ok(ExitCode::SUCCESS);
    }

    let scope = scope();
    state_change(
        &format!(
            "Remove {} from the trust store of {scope}{}, then rebuild the system certificate \
             bundle with {}.",
            list(&anchors),
            system.link_removal(anchors.len()),
            system.refresh_command()
        ),
        &format!(
            "Programs in {scope} that use the system trust store stop accepting the \
             certificates {} issues.",
            if anchors.len() == 1 {
                "that installation root"
            } else {
                "each of those installation roots"
            }
        ),
        "azure-double certificate trust",
    )?;
    if let Err(problem) = system.mark_refresh_pending() {
        return fail(problem);
    }
    if let Err(problem) = system.remove(&anchors) {
        return fail(problem);
    }
    if let Err(problem) = system.refresh() {
        return fail(problem);
    }
    writeln!(
        io::stdout().lock(),
        "Removed {} Azure Double installation root{} from the system trust store.",
        anchors.len(),
        if anchors.len() == 1 { "" } else { "s" }
    )?;
    Ok(ExitCode::SUCCESS)
}

pub(super) fn rotate(state: &Path) -> io::Result<ExitCode> {
    let system = match system(Command::Rotate) {
        Ok(system) => system,
        Err(problem) => return fail(problem),
    };
    let old = match InstallationRoot::load(state) {
        Ok(old) => old,
        Err(error) => return fail(error),
    };
    let anchors = match system.anchors() {
        Ok(anchors) => anchors,
        Err(error) => return fail(format!("Cannot read {}: {error}", system.anchors)),
    };

    let scope = scope();
    let replaced = old.as_ref().map_or_else(
        || format!("Create an installation root in {}", state.display()),
        |old| {
            format!(
                "Replace the installation root {} in {} with a new one and delete the old key",
                old.fingerprint(),
                state.display()
            )
        },
    );
    let removed = if anchors.is_empty() {
        String::new()
    } else {
        format!(
            ", remove {} from the trust store{},",
            list(&anchors),
            system.link_removal(anchors.len())
        )
    };
    state_change(
        &format!(
            "{replaced}{removed} add the new root to the trust store of {scope} as {}, then \
             rebuild the system certificate bundle with {}.",
            Path::new(system.anchors)
                .join(format!("{ANCHOR_PREFIX}<fingerprint>{ANCHOR_SUFFIX}"))
                .display(),
            system.refresh_command()
        ),
        &format!(
            "Programs in {scope} that use the system trust store accept certificates from the \
             new root only."
        ),
        "none, because the old root's key is deleted. To stop trusting the new root, run \
         azure-double certificate untrust",
    )?;
    let root = match InstallationRoot::replace(state, now())
        .and_then(|root| root.publish_certificate(state).map(|_| root))
    {
        Ok(root) => root,
        Err(error) => return fail(error),
    };
    if let Err(problem) = system.mark_refresh_pending() {
        return fail(problem);
    }
    if let Err(problem) = system.remove(&anchors) {
        return fail(problem);
    }
    let anchor = system.anchor(&root);
    if let Err(error) = write_anchor(&anchor, &root.certificate_pem()) {
        return fail(format!("Cannot write {}: {error}", anchor.display()));
    }
    if let Err(problem) = system.refresh() {
        return fail(undo_anchor(&anchor, &problem, system));
    }
    writeln!(
        io::stdout().lock(),
        "Rotated the installation root. The system trust store holds only the new root, {}.",
        root.fingerprint()
    )?;
    Ok(ExitCode::SUCCESS)
}

/// The trust store of this system, after checking that `command` runs as the root user.
fn system(command: Command) -> Result<&'static System, String> {
    if !rustix::process::geteuid().is_root() {
        return Err(format!(
            "azure-double certificate {} changes the system trust store, so it runs only as \
             the root user.",
            command.name()
        ));
    }
    SYSTEMS
        .iter()
        .find(|system| Path::new(system.anchors).is_dir() && Path::new(system.refresh[0]).is_file())
        .ok_or_else(|| {
            format!(
                "azure-double certificate {} found no trust store it supports. It supports \
                 update-ca-certificates on Debian and Ubuntu, and update-ca-trust on Fedora, \
                 Red Hat Enterprise Linux, and Azure Linux.",
                command.name()
            )
        })
}

impl System {
    /// The file `root` is added as.
    fn anchor(&self, root: &InstallationRoot) -> PathBuf {
        let fingerprint = root.fingerprint().replace(':', "").to_ascii_lowercase();
        Path::new(self.anchors).join(format!("{ANCHOR_PREFIX}{fingerprint}{ANCHOR_SUFFIX}"))
    }

    /// The installation roots Azure Double added, in name order.
    fn anchors(&self) -> io::Result<Vec<PathBuf>> {
        let mut anchors = Vec::new();
        for entry in fs::read_dir(self.anchors)? {
            let name = entry?.file_name();
            if name.to_str().is_some_and(is_anchor_name) {
                anchors.push(Path::new(self.anchors).join(name));
            }
        }
        anchors.sort();
        Ok(anchors)
    }

    fn refresh_command(&self) -> String {
        self.refresh.join(" ")
    }

    /// How [`System::remove`] describes the links it removes for `count` anchors, or nothing
    /// when it removes none.
    fn link_removal(&self, count: usize) -> String {
        self.links.as_ref().map_or_else(String::new, |links| {
            format!(
                ", remove the links to {} in {} and rebuild the hash links there with {}",
                if count == 1 { "it" } else { "them" },
                links.directory,
                links.rehash.join(" ")
            )
        })
    }

    /// Removes `anchors`, and the links to them that the refresh command leaves behind.
    fn remove(&self, anchors: &[PathBuf]) -> Result<(), String> {
        let mut unlinked = false;
        for anchor in anchors {
            fs::remove_file(anchor)
                .map_err(|error| format!("Cannot remove {}: {error}", anchor.display()))?;
            let Some(links) = &self.links else { continue };
            let Some(stem) = anchor.file_stem() else {
                continue;
            };
            let mut name = stem.to_owned();
            name.push(".pem");
            let link = Path::new(links.directory).join(name);
            if fs::read_link(&link).is_ok_and(|target| target == *anchor) {
                fs::remove_file(&link)
                    .map_err(|error| format!("Cannot remove {}: {error}", link.display()))?;
                unlinked = true;
            }
        }
        match &self.links {
            Some(links) if unlinked => run(links.rehash),
            _ => Ok(()),
        }
    }

    /// Runs the tool that rebuilds the system bundle, then clears the record that a rebuild is
    /// pending. A failed rebuild leaves that record for the next command.
    fn refresh(&self) -> Result<(), String> {
        run(self.refresh)?;
        let pending = self.refresh_pending_path();
        match fs::remove_file(&pending) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(format!("Cannot remove {}: {error}", pending.display()))
            }
            _ => Ok(()),
        }
    }

    fn refresh_pending_path(&self) -> PathBuf {
        Path::new(self.anchors).join(REFRESH_PENDING)
    }

    /// Whether an earlier command changed the anchors and its rebuild didn't succeed.
    fn refresh_pending(&self) -> bool {
        self.refresh_pending_path().exists()
    }

    /// Records that the bundle needs a rebuild, before a command changes an anchor.
    fn mark_refresh_pending(&self) -> Result<(), String> {
        let pending = self.refresh_pending_path();
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&pending)
            .and_then(|mut file| {
                file.write_all(
                    format!(
                        "Azure Double changed this directory and {} hasn't yet succeeded since.\n",
                        self.refresh_command()
                    )
                    .as_bytes(),
                )?;
                file.sync_all()
            })
            .map_err(|error| format!("Cannot write {}: {error}", pending.display()))
    }
}

/// Runs the rebuild an earlier command left pending, when the trust store otherwise already
/// holds what the command asks for.
fn finish_refresh(system: &System, undo: &str) -> io::Result<ExitCode> {
    let scope = scope();
    state_change(
        &format!(
            "Rebuild the system certificate bundle of {scope} with {}, to finish the change an \
             earlier Azure Double command made, whose rebuild failed.",
            system.refresh_command()
        ),
        &format!(
            "Programs in {scope} that use the system trust store accept exactly the \
             certificates it holds, including the earlier command's change."
        ),
        undo,
    )?;
    if let Err(problem) = system.refresh() {
        return fail(problem);
    }
    writeln!(
        io::stdout().lock(),
        "Rebuilt the system certificate bundle, which now matches the trust store."
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Runs `command`. Its output appears only when it fails.
fn run(command: &[&str]) -> Result<(), String> {
    let (program, args) = command.split_first().expect("each command names a program");
    match process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "{} failed ({}):\n{}{}",
            command.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )),
        Err(error) => Err(format!("Cannot run {}: {error}", command.join(" "))),
    }
}

/// Whether `name` is `azure-double-root-<64 lowercase hexadecimal digits>.crt`.
fn is_anchor_name(name: &str) -> bool {
    name.strip_prefix(ANCHOR_PREFIX)
        .and_then(|rest| rest.strip_suffix(ANCHOR_SUFFIX))
        .is_some_and(|fingerprint| {
            fingerprint.len() == 64
                && fingerprint
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

/// Writes `pem` to `anchor` in one step, readable by every user, as trust store files are.
fn write_anchor(anchor: &Path, pem: &str) -> io::Result<()> {
    let name = anchor
        .file_name()
        .and_then(|name| name.to_str())
        .expect("anchor names are UTF-8");
    let temporary = anchor.with_file_name(format!(".{name}.{}.tmp", process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&temporary)?;
    let written = file
        .write_all(pem.as_bytes())
        .and_then(|()| file.set_permissions(Permissions::from_mode(0o644)))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, anchor));
    if written.is_err() && fs::remove_file(&temporary).is_err() {
        return written.map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{error}; {} remains", temporary.display()),
            )
        });
    }
    written
}

/// Removes the anchor a failed refresh left, and describes both.
fn undo_anchor(anchor: &Path, problem: &str, system: &System) -> String {
    let removal = match fs::remove_file(anchor) {
        Ok(()) => format!("Azure Double removed {}", anchor.display()),
        Err(error) => format!(
            "Azure Double could not remove {}: {error}",
            anchor.display()
        ),
    };
    format!(
        "{problem}\n{removal}. Once {} works, run this command again; it rebuilds the bundle.",
        system.refresh_command()
    )
}

fn list(anchors: &[PathBuf]) -> String {
    anchors
        .iter()
        .map(|anchor| anchor.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a change to the trust store affects, as the person running the command sees it.
fn scope() -> &'static str {
    if Path::new("/run/.containerenv").exists() || Path::new("/.dockerenv").exists() {
        "this container"
    } else {
        "this system"
    }
}

/// States a change, what it affects, and how to undo it, before the command makes it.
fn state_change(change: &str, affects: &str, undo: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Change: {change}")?;
    writeln!(stdout, "Affects: {affects}")?;
    writeln!(stdout, "Undo: {undo}")?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_azure_double_anchor_names_match() {
        let fingerprint = "0123456789abcdef".repeat(4);
        assert!(is_anchor_name(&format!(
            "azure-double-root-{fingerprint}.crt"
        )));
        for name in [
            format!("azure-double-root-{}.crt", fingerprint.to_ascii_uppercase()),
            format!("azure-double-root-{fingerprint}.pem"),
            format!("azure-double-root-{}.crt", &fingerprint[1..]),
            format!(".azure-double-root-{fingerprint}.crt.7.tmp"),
            "company-root.crt".to_owned(),
        ] {
            assert!(!is_anchor_name(&name), "{name}");
        }
    }
}
