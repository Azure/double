//! Runs `azure-double certificate` as a person or script would, on Unix and on Windows. None of
//! them changes a trust store: `tests/trust_store.rs` covers `trust`, `untrust`, and `rotate` in
//! a container.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[path = "support/shell.rs"]
mod shell;

use shell::{ENVIRONMENT, SEPARATOR, evaluated, let_others_change, setting};

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn test_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("certificate-{test}"));
    if fs::symlink_metadata(&path).is_ok() {
        shell::make_removable(&path);
        fs::remove_dir_all(&path).expect("the old test directory is removable");
    }
    fs::create_dir_all(&path).expect("the test directory is created");
    path
}

/// `azure-double` with `args`, `XDG_STATE_HOME` set to `state_home`, and the other variables the
/// command reads set only as `variables` says.
fn certificate(args: &[&str], state_home: &Path, variables: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_azure-double"));
    command.args(args).stdin(Stdio::null());
    for name in ENVIRONMENT {
        command.env_remove(name);
    }
    command.env("XDG_STATE_HOME", state_home);
    command.envs(variables.iter().copied());
    command.output().expect("azure-double starts")
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("UTF-8 output")
}

#[test]
fn certificate_help_lists_the_commands() {
    let home = test_directory("help");
    for args in [&["certificate"][..], &["certificate", "--help"]] {
        let output = certificate(args, &home, &[]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(text(&output.stderr), "");
        let help = text(&output.stdout);
        assert!(help.starts_with("Usage: azure-double certificate <command>"));
        for command in ["env", "export", "trust", "untrust", "rotate"] {
            assert!(
                help.lines()
                    .any(|line| line.trim_start().starts_with(&format!("{command} "))),
                "help lists {command}:\n{help}"
            );
        }
    }
    assert!(
        fs::read_dir(&home).expect("readable").next().is_none(),
        "help creates nothing"
    );
}

#[test]
fn unknown_certificate_commands_are_usage_errors() {
    let home = test_directory("usage");
    for args in [
        &["certificate", "install"][..],
        &["certificate", "env", "--bash"],
        &["certificate", "trust", "now"],
    ] {
        let output = certificate(args, &home, &[]);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"");
        assert!(
            text(&output.stderr).contains("Run 'azure-double certificate --help' for usage."),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
}

#[test]
fn env_prints_settings_that_trust_the_published_root() {
    let home = test_directory("env");
    let output = certificate(&["certificate", "env"], &home, &[]);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    let state = home.join("azure-double");
    let directory = state.join("certificates");
    let file = state.join("installation-root-certificate.pem");
    assert_eq!(
        text(&output.stdout),
        format!(
            "{}{}",
            setting("SSL_CERT_DIR", &directory.display().to_string()),
            setting("NODE_EXTRA_CA_CERTS", &file.display().to_string())
        )
    );
    let names: Vec<_> = fs::read_dir(&directory)
        .expect("the certificate directory exists")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
    let published = fs::read_to_string(&file).expect("the certificate file exists");
    assert!(published.starts_with("-----BEGIN CERTIFICATE-----"));
    assert!(!published.contains("PRIVATE KEY"));
    assert!(state.join("installation-root.pem").is_file());
}

#[test]
fn env_prints_the_same_settings_every_time() {
    let home = test_directory("env-again");
    let first = certificate(&["certificate", "env"], &home, &[]);
    let root_file = home.join("azure-double").join("installation-root.pem");
    let root = fs::read(&root_file).expect("a root");
    let second = certificate(&["certificate", "env"], &home, &[]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(
        fs::read(&root_file).expect("a root"),
        root,
        "env keeps the root it finds"
    );
}

#[test]
fn env_keeps_the_certificate_directories_already_set() {
    let home = test_directory("env-existing");
    let ours = home.join("azure-double").join("certificates");
    let ours = ours.to_str().expect("a UTF-8 path");
    let s = SEPARATOR;
    for (existing, expected) in [
        (
            "/etc/ssl/certs".to_owned(),
            format!("{ours}{s}/etc/ssl/certs"),
        ),
        (format!("/a{s}{s}/b{s}/a{s}"), format!("{ours}{s}/a{s}/b")),
        (format!("/a{s}{ours}"), format!("{ours}{s}/a")),
        (String::new(), ours.to_owned()),
    ] {
        let existing = existing.as_str();
        let output = certificate(
            &["certificate", "env"],
            &home,
            &[("SSL_CERT_DIR", existing)],
        );
        assert_eq!(output.status.code(), Some(0), "{existing}");
        let first = text(&output.stdout).lines().next().unwrap_or_default();
        assert_eq!(
            format!("{first}\n"),
            setting("SSL_CERT_DIR", &expected),
            "{existing}"
        );
    }
}

#[test]
fn env_leaves_another_node_certificate_file_in_place() {
    let home = test_directory("env-node");
    let output = certificate(
        &["certificate", "env"],
        &home,
        &[("NODE_EXTRA_CA_CERTS", "/etc/company-roots.pem")],
    );
    assert_eq!(output.status.code(), Some(0));
    let stdout = text(&output.stdout);
    assert!(
        stdout.starts_with(setting("SSL_CERT_DIR", "").trim_end_matches(['\'', '\n'])),
        "{stdout}"
    );
    assert!(!stdout.contains("NODE_EXTRA_CA_CERTS"), "{stdout}");
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("NODE_EXTRA_CA_CERTS") && stderr.contains("/etc/company-roots.pem"),
        "{stderr}"
    );

    let file = home
        .join("azure-double")
        .join("installation-root-certificate.pem");
    let ours = file.to_str().expect("a UTF-8 path");
    let output = certificate(
        &["certificate", "env"],
        &home,
        &[("NODE_EXTRA_CA_CERTS", ours)],
    );
    assert_eq!(text(&output.stderr), "");
    assert!(
        text(&output.stdout).ends_with(&setting("NODE_EXTRA_CA_CERTS", ours)),
        "{}",
        text(&output.stdout)
    );
}

#[test]
fn env_output_sets_the_variables_in_a_shell() {
    let home = test_directory("env-shell").join(shell::AWKWARD_NAME);
    fs::create_dir_all(&home).expect("the state home is created");
    let output = certificate(&["certificate", "env"], &home, &[]);
    assert_eq!(output.status.code(), Some(0));
    let state = home.join("azure-double");
    assert_eq!(
        evaluated(
            text(&output.stdout),
            &["SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS"]
        ),
        [
            state.join("certificates").display().to_string(),
            state
                .join("installation-root-certificate.pem")
                .display()
                .to_string(),
        ]
    );
}

#[test]
fn env_uses_the_fallback_when_xdg_state_home_is_not_absolute() {
    let home = test_directory("env-home");
    let output = certificate(
        &["certificate", "env"],
        &home,
        &[
            ("XDG_STATE_HOME", "relative/state"),
            (shell::FALLBACK, home.to_str().expect("a UTF-8 path")),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(
        home.join(shell::FALLBACK_STATE)
            .join("installation-root.pem")
            .is_file()
    );
}

#[test]
fn env_without_a_home_reports_the_missing_variable() {
    let home = test_directory("env-no-home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_azure-double"));
    for name in ENVIRONMENT {
        command.env_remove(name);
    }
    let output = command
        .args(["certificate", "env"])
        .current_dir(&home)
        .output()
        .expect("azure-double starts");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(shell::FALLBACK) && stderr.contains("XDG_STATE_HOME"),
        "{stderr}"
    );
}

#[test]
fn env_refuses_a_state_directory_other_users_can_change() {
    let home = test_directory("env-shared");
    let state = home.join("azure-double");
    fs::create_dir(&state).expect("the state directory is created");
    let_others_change(&state);
    let output = certificate(&["certificate", "env"], &home, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&state.display().to_string())
            && stderr.contains("other users can change its contents"),
        "{stderr}"
    );
    assert!(
        fs::read_dir(&state).expect("readable").next().is_none(),
        "nothing is written"
    );
}

#[test]
fn export_prints_the_root_certificate_that_env_publishes() {
    let home = test_directory("export");
    let output = certificate(&["certificate", "export"], &home, &[]);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    let pem = text(&output.stdout);
    assert!(pem.starts_with("-----BEGIN CERTIFICATE-----\n"), "{pem}");
    assert!(pem.ends_with("-----END CERTIFICATE-----\n"), "{pem}");
    assert_eq!(pem.matches("-----BEGIN ").count(), 1, "{pem}");

    let again = certificate(&["certificate", "export"], &home, &[]);
    assert_eq!(
        again.stdout, output.stdout,
        "export keeps the root it finds"
    );
    assert_eq!(
        certificate(&["certificate", "env"], &home, &[])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        fs::read_to_string(
            home.join("azure-double")
                .join("installation-root-certificate.pem")
        )
        .expect("env publishes the certificate"),
        pem,
        "export and env name the same root"
    );
}

#[test]
fn trust_and_rotate_refuse_to_run_under_sudo() {
    let home = test_directory("sudo");
    for command in ["trust", "rotate"] {
        let output = certificate(&["certificate", command], &home, &[("SUDO_UID", "1000")]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(
            output.stdout, b"",
            "{command} states no change it won't make"
        );
        let stderr = text(&output.stderr);
        assert!(stderr.contains("sudo"), "{command}: {stderr}");
        assert!(
            fs::read_dir(&home).expect("readable").next().is_none(),
            "{command} creates nothing"
        );
    }
}
