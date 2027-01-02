//! Checks the macOS or Windows archive of a release on a machine of that system, with no
//! container: it extracts the archive with the system's `tar`, as a person who downloads it does,
//! and runs the executable.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::{Check, ENDPOINTS, Listed, Listing, UNROUTED, expect, run_id, text, unrouted_answer};
use crate::bench::server::{Instance, READY_LIMIT};
use crate::package::{self, Contents, PACKAGE, SUMS};
use crate::release;

/// The native release target of the machine that runs this task.
const HOST: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(release::MACOS_TARGET)
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some(release::WINDOWS_TARGET)
} else {
    None
};

/// The native target whose archive is the only file `listed` has, as the build for a native
/// target writes it, or `None` when it has other files.
pub(super) fn only_target(listed: &Listed, version: &str) -> Option<&'static str> {
    let [(name, _)] = &**listed else {
        return None;
    };
    release::NATIVE_TARGETS
        .into_iter()
        .find(|target| package::archive_name(version, target) == *name)
}

/// Checks the archive of `target` in `listing`, in a new directory under `target_dir`.
///
/// # Errors
///
/// Returns an error when this machine can't run `target`, the archive doesn't hold the files of
/// that target, or a check fails.
pub(super) fn run(
    listing: &Listing,
    version: &str,
    target: &str,
    target_dir: &Path,
) -> Result<(), Box<dyn Error>> {
    runnable(target, HOST)?;
    let name = package::archive_name(version, target);
    let (bytes, hash) = listing
        .file(&name)
        .ok_or_else(|| format!("{SUMS} does not list {name}."))?;
    let contents = package::check_archive(&name, &bytes, version, target)?;

    let id = run_id();
    let directory = Directory(target_dir.join("hermetic").join(&id));
    fs::create_dir_all(&directory.0)?;
    fs::write(directory.0.join(&name), &bytes)?;
    let installed = Installed {
        prefix: directory.0.clone(),
        executable: directory.0.join(package::executable_path(target)),
    };
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "run {id}")?;
    writeln!(stdout, "sha256 {hash}  {name}")?;
    // Each later check runs the files that the first one extracts.
    installed
        .extract(&name, &contents)
        .map_err(|error| format!("FAILED archive: {error}"))?;
    writeln!(stdout, "ok archive")?;
    installed
        .version(version)
        .map_err(|error| format!("FAILED version: {error}"))?;
    writeln!(stdout, "ok version")?;
    installed
        .start(version, &contents.notices)
        .map_err(|error| format!("FAILED start: {error}"))?;
    writeln!(stdout, "ok start")?;
    Ok(())
}

/// Fails unless a machine whose native target is `host` runs executables for `target`.
fn runnable(target: &str, host: Option<&str>) -> Result<(), String> {
    if host == Some(target) {
        Ok(())
    } else {
        Err(format!(
            "{SUMS} lists only the archive for {target}, whose checks run on a machine of that \
             system."
        ))
    }
}

/// The directory of one run, removed on drop.
struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The files that the archive extracts to.
struct Installed {
    prefix: PathBuf,
    executable: PathBuf,
}

impl Installed {
    /// The system's `tar` extracts the archive `name` to the files that the task read from it.
    fn extract(&self, name: &str, contents: &Contents) -> Check {
        // A relative name, because some `tar` programs on Windows take `C:` as a host's name.
        let output = Command::new("tar")
            .args(["-xzf", name, "--strip-components=1"])
            .current_dir(&self.prefix)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not start tar: {error}"))?;
        expect(output.status.success(), "tar failed", &output)?;
        let documents = self.prefix.join("share/doc").join(PACKAGE);
        for (path, bytes) in [
            (self.executable.clone(), &contents.executable),
            (documents.join("LICENSE"), &contents.license),
            (documents.join("THIRD-PARTY-NOTICES.txt"), &contents.notices),
        ] {
            let extracted = fs::read(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            if extracted != *bytes {
                return Err(format!(
                    "{} differs from the archive's file",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    /// `--version` prints the release's version.
    fn version(&self, version: &str) -> Check {
        let output = Command::new(&self.executable)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not start the executable: {error}"))?;
        expect(
            output.status.success() && text(&output.stdout) == format!("{PACKAGE} {version}\n"),
            "--version did not print the version",
            &output,
        )
    }

    /// `azure-double start` serves the portal and every service on free ports, and keeps its
    /// state in the run's directory.
    fn start(&self, version: &str, notices: &[u8]) -> Check {
        let mut command = Instance::command(&self.executable);
        command.env("XDG_STATE_HOME", &self.prefix);
        let instance = Instance::ready(command, READY_LIMIT).map_err(|error| error.to_string())?;
        let get = |service: &str, path: &str| {
            instance
                .send(service, "GET", path, "")
                .map_err(|error| error.to_string())
        };
        let page = get("portal", "/")?;
        if page.status != 200 || !text(&page.body).contains("<html") {
            return Err(format!("the portal's page gave {}", page.status));
        }
        let status = get("portal", "/api/status")?;
        let report: Value = serde_json::from_slice(&status.body)
            .map_err(|error| format!("/api/status is not JSON: {error}"))?;
        if status.status != 200 || report["status"] != "ready" || report["version"] != version {
            return Err(format!("GET /api/status gave {} {report}", status.status));
        }
        let served = get("portal", "/notices.txt")?;
        if served.status != 200 || served.body != notices {
            return Err("/notices.txt differs from the archive's THIRD-PARTY-NOTICES.txt".into());
        }
        for (service, ..) in &ENDPOINTS[1..] {
            let response = get(service, &format!("/{UNROUTED}?probe=1"))?;
            if response.status != 501
                || serde_json::from_slice::<Value>(&response.body).ok() != Some(unrouted_answer())
            {
                return Err(format!(
                    "GET /{UNROUTED} on {service} gave {} {:?}, not 501 NotImplemented",
                    response.status,
                    text(&response.body)
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(targets: &[&str]) -> Listed {
        targets
            .iter()
            .map(|target| (package::archive_name("1.2.3", target), String::new()))
            .collect()
    }

    #[test]
    fn runs_only_the_archive_of_one_native_build() {
        for target in release::NATIVE_TARGETS {
            assert_eq!(only_target(&listed(&[target]), "1.2.3"), Some(target));
            assert_eq!(only_target(&listed(&[target]), "1.2.4"), None);
        }
        assert_eq!(only_target(&listed(&[]), "1.2.3"), None);
        assert_eq!(
            only_target(&listed(&[release::STATIC_TARGET]), "1.2.3"),
            None
        );
        assert_eq!(
            only_target(&listed(&release::NATIVE_TARGETS), "1.2.3"),
            None
        );
    }

    #[test]
    fn refuses_the_archive_of_another_system() {
        let refused = Err(format!(
            "SHA256SUMS lists only the archive for {}, whose checks run on a machine of that \
             system.",
            release::WINDOWS_TARGET
        ));
        for host in [None, Some(release::MACOS_TARGET)] {
            assert_eq!(runnable(release::WINDOWS_TARGET, host), refused);
        }
        assert_eq!(
            runnable(release::WINDOWS_TARGET, Some(release::WINDOWS_TARGET)),
            Ok(())
        );
    }
}
