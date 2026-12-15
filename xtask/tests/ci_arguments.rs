//! Invalid runtime arguments, including any runtime other than Podman, must not start any CI steps.

use std::process::Command;

#[test]
fn ci_rejects_missing_unknown_or_extra_runtime_arguments() {
    for args in [
        vec!["--runtime"],
        vec!["--runtime", "other"],
        vec!["podman"],
        vec!["--runtime", "docker"],
        vec!["--runtime", "podman", "extra"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("ci")
            .args(args)
            .env("CARGO", "nonexistent-cargo-for-argument-test")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("--runtime podman"), "{stderr}");
        assert_eq!(out.stdout, Vec::<u8>::new());
    }
}
