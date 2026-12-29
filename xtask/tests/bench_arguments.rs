//! Invalid arguments to `cargo xtask bench` print the usage and exit 1 before anything is
//! built, started, or timed.

use std::process::Command;

#[test]
fn bench_rejects_invalid_arguments_before_building_or_timing() {
    let too_many = usize::MAX.to_string();
    for args in [
        vec!["--samples"],
        vec!["--samples", too_many.as_str()],
        vec!["--samples", "0"],
        vec!["--samples", "many"],
        vec!["--exe"],
        vec!["--exe", "one", "--exe", "two"],
        vec!["--table", "--table"],
        vec!["--quick"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("bench")
            .args(&args)
            .env("CARGO", "nonexistent-cargo-for-argument-test")
            .output()
            .expect("the xtask executable starts");

        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(
            stderr.contains("Usage: cargo xtask bench [--exe <path>] [--samples <count>]"),
            "{args:?}: {stderr}"
        );
        assert_eq!(out.stdout, Vec::<u8>::new(), "{args:?}");
    }
}

#[test]
fn bench_reports_an_executable_that_does_not_start() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "bench",
            "--exe",
            "nonexistent-azure-double",
            "--samples",
            "1",
        ])
        .output()
        .expect("the xtask executable starts");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("could not start nonexistent-azure-double"),
        "{stderr}"
    );
    assert_eq!(out.stdout, Vec::<u8>::new());
}
