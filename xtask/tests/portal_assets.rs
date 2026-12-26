//! Exercise the public asset task with a missing or failing Node.js executable or
//! `portal/node_modules`, and exercise `--check`'s staleness detection against the real
//! portal build. The staleness tests build into a throwaway `dist` directory (set with
//! `XTASK_PORTAL_DIST`, which the task reads) instead of the real `portal/dist`, so a killed
//! test run can never corrupt the checkout.

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_xtask");

fn build_with_path(path: &Path) -> std::io::Result<Output> {
    Command::new(XTASK)
        .arg("portal-assets")
        .env("PATH", path)
        .output()
}

/// A scratch directory unique to this test process and this test's label, under the system
/// temp directory, never inside the checkout.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scratch_dir(label: &str) -> PathBuf {
    env::temp_dir().join(format!(
        "xtask-portal-assets-test-{}-{label}",
        process::id()
    ))
}

fn build_into(dist: &Path) -> std::io::Result<Output> {
    Command::new(XTASK)
        .arg("portal-assets")
        .env("XTASK_PORTAL_DIST", dist)
        .output()
}

fn check_into(dist: &Path) -> std::io::Result<Output> {
    Command::new(XTASK)
        .args(["portal-assets", "--check"])
        .env("XTASK_PORTAL_DIST", dist)
        .output()
}

/// A stand-in `portal` directory with an empty `node_modules`, so this test needs neither the
/// real `portal/` checkout nor Node.js installed to prove the task's missing-Node.js message.
#[test]
fn missing_node_explains_how_to_build() -> Result<(), Box<dyn Error>> {
    let portal = scratch_dir("missing-node");
    let _ = fs::remove_dir_all(&portal);
    fs::create_dir_all(portal.join("node_modules"))?;

    let result = Command::new(XTASK)
        .arg("portal-assets")
        .env("XTASK_PORTAL_DIR", &portal)
        .env("PATH", Path::new(XTASK).with_extension("missing-tools"))
        .output();
    fs::remove_dir_all(&portal)?;
    let result = result?;

    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("node") && message.contains("PATH"),
        "{message}"
    );
    Ok(())
}

#[test]
fn failed_node_build_fails_the_task() -> Result<(), Box<dyn Error>> {
    let bin = env::current_exe()?.with_file_name(format!("portal-tools-{}", process::id()));
    fs::create_dir(&bin)?;
    // Link the stand-in so parallel process launches cannot inherit a write handle to it.
    let result = fs::hard_link(XTASK, bin.join(format!("node{}", env::consts::EXE_SUFFIX)))
        .and_then(|()| build_with_path(&bin));
    fs::remove_dir_all(&bin)?;
    let result = result?;
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(message.contains("Usage: cargo xtask"), "{message}");
    assert!(message.contains("portal asset build failed"), "{message}");
    Ok(())
}

/// A stand-in `portal` directory with no `node_modules`, so the task must fail before it ever
/// tries to start Node.js.
#[test]
fn missing_node_modules_explains_how_to_install() -> Result<(), Box<dyn Error>> {
    let portal = scratch_dir("missing-node-modules");
    let _ = fs::remove_dir_all(&portal);
    fs::create_dir_all(&portal)?;

    let result = Command::new(XTASK)
        .arg("portal-assets")
        .env("XTASK_PORTAL_DIR", &portal)
        .output();
    fs::remove_dir_all(&portal)?;
    let result = result?;

    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("portal/node_modules")
            && message.contains("bash xtask/ci/prepare.sh portal"),
        "{message}"
    );
    Ok(())
}

/// Builds the real portal sources into a throwaway `dist`, corrupts a file there, shows
/// `--check` fails (red) and leaves the throwaway `dist` exactly as corrupted, then restores
/// the original content and shows `--check` passes again (green). Runs as one test, not two,
/// so nothing else can race on the shared throwaway directory in between.
#[test]
fn check_fails_on_stale_dist_and_passes_once_it_matches_the_build() -> Result<(), Box<dyn Error>> {
    let dist = scratch_dir("stale-dist");
    let _ = fs::remove_dir_all(&dist);

    let result = build_into(&dist)?;
    assert!(
        result.status.success(),
        "expected the throwaway dist to build: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    // Green: the just-built dist already matches what the sources build.
    let result = check_into(&dist)?;
    assert!(
        result.status.success(),
        "expected a freshly built dist to pass --check: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let target = dist.join("shell.css");
    let original = fs::read(&target)?;

    // Red: corrupt a file so the build no longer matches it.
    fs::write(
        &target,
        b"/* corrupted by check_fails_on_stale_dist test */",
    )?;
    let result = check_into(&dist);
    let corrupted_after_check = fs::read(&target);

    let result = result?;
    assert!(
        !result.status.success(),
        "expected a corrupted dist file to fail --check"
    );
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("shell.css") && message.contains("stale"),
        "{message}"
    );

    // --check must restore the throwaway dist to exactly what it found, corrupted content
    // included, whether the check passes or fails.
    assert_eq!(
        corrupted_after_check?,
        b"/* corrupted by check_fails_on_stale_dist test */"
    );

    // Green again: restoring the original content makes --check pass.
    fs::write(&target, &original)?;
    let result = check_into(&dist)?;
    assert!(
        result.status.success(),
        "expected the restored dist to pass --check: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    fs::remove_dir_all(&dist)?;
    Ok(())
}

/// `portal/dist` is `-text` and embedded byte for byte, so a file a checkout reintroduced
/// Windows line endings into must count as stale, not be tolerated as equivalent.
#[test]
fn check_fails_on_crlf_converted_file_and_leaves_it_untouched() -> Result<(), Box<dyn Error>> {
    let dist = scratch_dir("crlf-dist");
    let _ = fs::remove_dir_all(&dist);

    let result = build_into(&dist)?;
    assert!(
        result.status.success(),
        "expected the throwaway dist to build: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let target = dist.join("shell.css");
    let original = fs::read(&target)?;
    assert!(
        !original.contains(&b'\r'),
        "fixture assumption: the built file starts with no CR bytes"
    );

    // Simulate a checkout that reintroduced CRLF line endings.
    let mut crlf = Vec::with_capacity(original.len());
    for &byte in &original {
        if byte == b'\n' {
            crlf.push(b'\r');
        }
        crlf.push(byte);
    }
    assert_ne!(
        crlf, original,
        "fixture assumption: the file has line breaks to convert"
    );
    fs::write(&target, &crlf)?;

    let result = check_into(&dist)?;
    assert!(
        !result.status.success(),
        "expected a CRLF-converted file to fail --check"
    );
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("shell.css") && message.contains("stale"),
        "{message}"
    );

    // The CRLF content must be left exactly as found, not silently normalized or restored.
    assert_eq!(fs::read(&target)?, crlf);

    // Restoring the real (LF) content makes --check pass again.
    fs::write(&target, &original)?;
    let result = check_into(&dist)?;
    assert!(
        result.status.success(),
        "expected the LF original to pass --check again: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    fs::remove_dir_all(&dist)?;
    Ok(())
}

/// The service catalog is built from the service pages and the acceptance suites, so a change
/// outside `portal` can make the committed copy stale. `--check` reports that copy and leaves it
/// as it found it.
#[test]
fn check_fails_on_a_stale_extension_module() -> Result<(), Box<dyn Error>> {
    let dist = scratch_dir("extension-dist");
    let modules = scratch_dir("extension-modules");
    for directory in [&dist, &modules] {
        let _ = fs::remove_dir_all(directory);
    }
    let result = build_into(&dist)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../portal/extensions/modules");
    copy_tree(&committed, &modules)?;
    let check = || {
        Command::new(XTASK)
            .args(["portal-assets", "--check"])
            .env("XTASK_PORTAL_DIST", &dist)
            .env("XTASK_PORTAL_MODULES", &modules)
            .output()
    };

    let result = check()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let catalog = modules.join("catalog/data/all.json");
    fs::write(&catalog, "{}\n")?;
    let result = check()?;
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("modules/catalog/data/all.json differs from a clean build")
            && message.contains("portal extension check failed"),
        "{message}"
    );
    assert_eq!(fs::read_to_string(&catalog)?, "{}\n");

    fs::remove_dir_all(&dist)?;
    fs::remove_dir_all(&modules)?;
    Ok(())
}

/// Copies the files and folders of `from` into the new folder `to`.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// `--check` only writes back a file whose content actually changed, so an unchanged file
/// keeps its original modified time instead of forcing a downstream tool to treat it as new.
#[test]
fn check_leaves_an_unchanged_files_mtime_alone() -> Result<(), Box<dyn Error>> {
    let dist = scratch_dir("stable-mtime");
    let _ = fs::remove_dir_all(&dist);

    let result = build_into(&dist)?;
    assert!(
        result.status.success(),
        "expected the throwaway dist to build: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let target = dist.join("shell.css");
    let before = fs::metadata(&target)?.modified()?;

    let result = check_into(&dist)?;
    assert!(
        result.status.success(),
        "expected a freshly built dist to pass --check: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let after = fs::metadata(&target)?.modified()?;
    assert_eq!(
        before, after,
        "expected --check to leave an unchanged file's modified time alone"
    );

    fs::remove_dir_all(&dist)?;
    Ok(())
}
