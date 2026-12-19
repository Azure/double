//! `cargo xtask package --target x86_64-unknown-linux-musl` stops before it runs Cargo when musl's
//! C compiler doesn't run.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A directory that this test created, which it removes when it ends, also when an assertion
/// fails.
struct Scratch(PathBuf);

impl Scratch {
    /// Creates a directory that no earlier run left behind. `create_dir` fails for an existing
    /// path, so the test never takes over another run's directory.
    fn new() -> Self {
        let parent = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(parent).expect("the test directory exists");
        (0..1000)
            .map(|index| parent.join(format!("package-musl-{}-{index}", std::process::id())))
            .find(|dir| fs::create_dir(dir).is_ok())
            .map(Self)
            .expect("a new scratch directory")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_static_build_without_a_c_compiler_stops_before_cargo_runs() {
    let scratch = Scratch::new();
    let scratch = &scratch.0;
    // A Cargo that records each call, so the test can tell that the task never ran Cargo.
    let cargo = scratch.join("cargo");
    fs::write(&cargo, "#!/bin/sh\necho \"$*\" >> \"$0.calls\"\nexit 1\n").expect("written");
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).expect("executable");
    let missing = scratch.join("missing-gcc");
    for (variable, value) in [
        ("CC_x86_64_unknown_linux_musl", missing.as_os_str()),
        ("CC_x86_64-unknown-linux-musl", "".as_ref()),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["package", "--target", "x86_64-unknown-linux-musl"])
            .env("CARGO", &cargo)
            .env_remove("CC_x86_64_unknown_linux_musl")
            .env_remove("CC_x86_64-unknown-linux-musl")
            .env(variable, value)
            .output()
            .expect("xtask starts");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains(&format!("{variable} names "))
                && stderr.contains("--version` doesn't run."),
            "{stderr}"
        );
        assert!(
            out.stdout.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    assert!(
        !scratch.join("cargo.calls").exists(),
        "the task ran Cargo: {}",
        fs::read_to_string(scratch.join("cargo.calls")).unwrap_or_default()
    );
}
