//! Runs `azure-double certificate` as a person or script would. Only Unix systems keep an
//! installation root, so these tests run only there. None of them changes a trust store:
//! `tests/trust_store.rs` covers `trust`, `untrust`, and `rotate` in a container.

#![cfg(unix)]

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const ENVIRONMENT: [&str; 5] = [
    "HOME",
    "XDG_STATE_HOME",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SUDO_UID",
];

/// An empty directory for one test under Cargo's temporary directory for integration tests.
fn test_directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("certificate-{test}"));
    if fs::symlink_metadata(&path).is_ok() {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
            .expect("the old test directory's mode can change");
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

/// The value `sh` sees for each variable after it evaluates `script`.
fn evaluated(script: &str, names: &[&str]) -> Vec<String> {
    let mut printed = String::new();
    for name in names {
        writeln!(printed, "printf '%s\\n' \"${name}\"").expect("a String accepts text");
    }
    let mut child = Command::new("sh")
        .arg("-s")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh starts");
    let mut stdin = child.stdin.take().expect("sh's standard input");
    stdin
        .write_all(format!("{script}\n{printed}").as_bytes())
        .expect("sh reads the script");
    drop(stdin);
    let output = child.wait_with_output().expect("sh finishes");
    assert_eq!(text(&output.stderr), "", "sh reported an error");
    assert!(output.status.success(), "sh failed");
    text(&output.stdout).lines().map(str::to_owned).collect()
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
            "export SSL_CERT_DIR='{}'\nexport NODE_EXTRA_CA_CERTS='{}'\n",
            directory.display(),
            file.display()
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
    let root = fs::read(home.join("azure-double/installation-root.pem")).expect("a root");
    let second = certificate(&["certificate", "env"], &home, &[]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(
        fs::read(home.join("azure-double/installation-root.pem")).expect("a root"),
        root,
        "env keeps the root it finds"
    );
}

#[test]
fn env_keeps_the_certificate_directories_already_set() {
    let home = test_directory("env-existing");
    let ours = home.join("azure-double/certificates");
    let ours = ours.to_str().expect("a UTF-8 path");
    for (existing, expected) in [
        ("/etc/ssl/certs", format!("{ours}:/etc/ssl/certs")),
        ("/a::/b:/a:", format!("{ours}:/a:/b")),
        (&*format!("/a:{ours}"), format!("{ours}:/a")),
        ("", ours.to_owned()),
    ] {
        let output = certificate(
            &["certificate", "env"],
            &home,
            &[("SSL_CERT_DIR", existing)],
        );
        assert_eq!(output.status.code(), Some(0), "{existing}");
        let first = text(&output.stdout).lines().next().unwrap_or_default();
        assert_eq!(
            first,
            format!("export SSL_CERT_DIR='{expected}'"),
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
    assert!(stdout.starts_with("export SSL_CERT_DIR='"), "{stdout}");
    assert!(!stdout.contains("NODE_EXTRA_CA_CERTS"), "{stdout}");
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("NODE_EXTRA_CA_CERTS") && stderr.contains("/etc/company-roots.pem"),
        "{stderr}"
    );

    let file = home.join("azure-double/installation-root-certificate.pem");
    let ours = file.to_str().expect("a UTF-8 path");
    let output = certificate(
        &["certificate", "env"],
        &home,
        &[("NODE_EXTRA_CA_CERTS", ours)],
    );
    assert_eq!(text(&output.stderr), "");
    assert!(text(&output.stdout).ends_with(&format!("export NODE_EXTRA_CA_CERTS='{ours}'\n")));
}

#[test]
fn env_output_sets_the_variables_in_a_shell() {
    let home = test_directory("env-shell").join("it's $HOME `here`");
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
fn env_uses_home_when_xdg_state_home_is_not_absolute() {
    let home = test_directory("env-home");
    let output = certificate(
        &["certificate", "env"],
        &home,
        &[
            ("XDG_STATE_HOME", "relative/state"),
            ("HOME", home.to_str().expect("a UTF-8 path")),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(
        home.join(".local/state/azure-double/installation-root.pem")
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
        stderr.contains("HOME") && stderr.contains("XDG_STATE_HOME"),
        "{stderr}"
    );
}

#[test]
fn env_refuses_a_state_directory_other_users_can_change() {
    let home = test_directory("env-shared");
    let state = home.join("azure-double");
    fs::create_dir(&state).expect("the state directory is created");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o777)).expect("mode 0777");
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
        fs::read_to_string(home.join("azure-double/installation-root-certificate.pem"))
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
