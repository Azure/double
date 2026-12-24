//! Runs `azure-double certificate` as a person or script would, on Unix and on Windows. None of
//! them changes a trust store: `tests/trust_store.rs` covers `trust`, `untrust`, and `rotate` in
//! a container.

#[cfg(target_os = "linux")]
use crate::support::root_certificate;
use crate::support::shell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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
    certificate_command(args, state_home, variables)
        .output()
        .expect("azure-double starts")
}

/// The command [`certificate`] runs, for a test that changes more of it.
fn certificate_command(args: &[&str], state_home: &Path, variables: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_azure-double"));
    command.args(args).stdin(Stdio::null());
    for name in ENVIRONMENT {
        command.env_remove(name);
    }
    command.env("XDG_STATE_HOME", state_home);
    command.envs(variables.iter().copied());
    command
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
fn export_out_writes_the_certificate_to_a_file_and_prints_where() {
    let home = test_directory("export-out");
    let file = home.join("root.pem");
    let path = file.to_str().expect("a UTF-8 path");
    let printed = certificate(&["certificate", "export"], &home, &[]);

    let output = certificate(&["certificate", "export", "--out", path], &home, &[]);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    let answer: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("one JSON line on standard output");
    assert_eq!(answer, serde_json::json!({ "certificate": path }));
    assert_eq!(
        fs::read(&file).expect("the file is written"),
        printed.stdout,
        "the file holds what export prints"
    );

    fs::write(&file, "old contents that are longer than nothing\n").expect("a file is written");
    let again = certificate(&["certificate", "export", "--out", path], &home, &[]);
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(
        fs::read(&file).expect("the file is replaced"),
        printed.stdout,
        "export --out replaces a file that is there"
    );
}

#[test]
fn export_out_names_a_file_it_cannot_write_and_prints_nothing() {
    let home = test_directory("export-out-failure");
    for target in [home.join("missing/root.pem"), home.clone()] {
        let path = target.to_str().expect("a UTF-8 path");
        let output = certificate(&["certificate", "export", "--out", path], &home, &[]);
        assert_eq!(output.status.code(), Some(1), "{path}");
        assert_eq!(output.stdout, b"", "{path}");
        let message = text(&output.stderr);
        assert!(
            message.starts_with(&format!("Could not write {}: ", path.escape_debug())),
            "{message}"
        );
        assert!(message.ends_with(". Name a writable file.\n"), "{message}");
    }
}

#[test]
fn export_out_arguments_are_checked_before_anything_is_written() {
    let home = test_directory("export-out-usage");
    let file = home.join("root.pem");
    let path = file.to_str().expect("a UTF-8 path");
    for args in [
        &["certificate", "export", "--out"][..],
        &["certificate", "export", "--out", ""],
        &["certificate", "export", "--out", "-root.pem"],
        &["certificate", "export", "--out", path, "--out", path],
        &["certificate", "env", "--out", path],
        &["certificate", "--out", path, "export"],
    ] {
        let output = certificate(args, &home, &[]);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert!(
            text(&output.stderr).contains("Run 'azure-double certificate --help' for usage."),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
    assert!(!file.exists(), "a usage error writes no file");
    assert!(
        !home.join("azure-double").exists(),
        "a usage error creates no root"
    );
}

#[test]
fn certificate_help_names_the_out_option() {
    let home = test_directory("help-out");
    let output = certificate(&["certificate", "--help"], &home, &[]);
    let help = text(&output.stdout);
    assert!(help.contains("  --out <file>\n"), "{help}");
    assert!(help.contains("{\"certificate\":\"<file>\"}"), "{help}");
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

/// Every file and directory under `directory`, relative to it, with its Unix mode.
#[cfg(target_os = "linux")]
fn tree(directory: &Path) -> Vec<(PathBuf, u32)> {
    use std::os::unix::fs::PermissionsExt as _;

    let mut found = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("readable") {
            let path = entry.expect("an entry").path();
            let metadata = fs::symlink_metadata(&path).expect("metadata");
            if metadata.is_dir() {
                pending.push(path.clone());
            }
            let relative = path.strip_prefix(directory).expect("under the directory");
            found.push((relative.to_owned(), metadata.permissions().mode() & 0o7777));
        }
    }
    found.sort();
    found
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_writes_only_its_certificate_database() {
    let home = test_directory("browser-profile");
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    let output = certificate(&trust, &home, &[]);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));

    let root = azure_double_tls::InstallationRoot::load(&home.join("azure-double"))
        .expect("a readable root")
        .expect("trust creates the root");
    let stdout = text(&output.stdout);
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert!(
        lines[0].starts_with("Change: Write ") && lines[0].contains(root.fingerprint().as_str())
    );
    assert!(
        lines[1].contains(&format!("--user-data-dir={profile_arg}")),
        "{stdout}"
    );
    assert!(lines[1].contains("other profiles don't change"), "{stdout}");
    assert_eq!(
        lines[2],
        format!(
            "Undo: azure-double certificate untrust --browser-profile {profile_arg}, or delete {profile_arg}"
        )
    );
    assert_eq!(
        lines[3],
        format!(
            "Trusted the installation root {} in the browser profile {profile_arg}.",
            root.fingerprint()
        )
    );
    assert_eq!(
        tree(&profile),
        [
            (PathBuf::from("Default"), 0o700),
            (PathBuf::from("Default/ServerCertificate"), 0o600),
        ]
    );

    // The row holds the root's hash, its certificate, and the protocol buffer that marks it
    // trusted, one after another.
    let database = fs::read(profile.join("Default/ServerCertificate")).expect("the database");
    assert!(database.starts_with(b"SQLite format 3\0"));
    let hash = root.fingerprint().replace(':', "").to_ascii_lowercase();
    let row = [
        hash.as_bytes(),
        root.certificate_der(),
        &[0x0a, 0x02, 0x08, 0x03],
    ]
    .concat();
    assert_eq!(
        database
            .windows(row.len())
            .filter(|window| *window == row)
            .count(),
        1
    );

    let again = certificate(&trust, &home, &[]);
    assert_eq!(again.status.code(), Some(0));
    assert!(
        text(&again.stdout).starts_with("Nothing changed: "),
        "{}",
        text(&again.stdout)
    );
    assert_eq!(
        fs::read(profile.join("Default/ServerCertificate")).expect("kept"),
        database
    );

    let untrust = ["certificate", "untrust", "--browser-profile", profile_arg];
    let removed = certificate(&untrust, &home, &[]);
    assert_eq!(text(&removed.stderr), "");
    assert_eq!(removed.status.code(), Some(0));
    assert!(
        text(&removed.stdout).starts_with("Change: Remove "),
        "{}",
        text(&removed.stdout)
    );
    assert_eq!(tree(&profile), [(PathBuf::from("Default"), 0o700)]);
    let none = certificate(&untrust, &home, &[]);
    assert_eq!(none.status.code(), Some(0));
    assert!(
        text(&none.stdout).starts_with("Nothing changed: "),
        "{}",
        text(&none.stdout)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_profiles_it_mustn_t_change() {
    let home = test_directory("browser-profile-refused");
    let running = home.join("running");
    fs::create_dir(&running).expect("created");
    std::os::unix::fs::symlink("host-1234", running.join("SingletonLock")).expect("a lock");
    let linked = home.join("linked");
    std::os::unix::fs::symlink(&running, &linked).expect("a link");
    // A link to a directory the command could otherwise change, named with the trailing slash
    // that shell completion adds, which makes the system follow the link.
    let plain = home.join("plain");
    fs::create_dir(&plain).expect("created");
    let linked_plain = home.join("linked-plain");
    std::os::unix::fs::symlink(&plain, &linked_plain).expect("a link");
    let everyday = home.join(".config/microsoft-edge");
    let home_variable = home.to_str().expect("a UTF-8 path");
    let path = |profile: &Path| profile.to_str().expect("UTF-8").to_owned();
    for (profile, reason) in [
        (path(&running), "A browser is using the profile"),
        (path(&linked), "is a symbolic link"),
        (format!("{}/", path(&linked_plain)), "is a symbolic link"),
        (format!("{}//", path(&linked_plain)), "is a symbolic link"),
        (format!("{}/.", path(&linked_plain)), "is a symbolic link"),
        (
            path(&everyday),
            "where browsers keep the profiles people use every day",
        ),
    ] {
        for command in ["trust", "untrust"] {
            let output = certificate(
                &["certificate", command, "--browser-profile", &profile],
                &home,
                &[("HOME", home_variable)],
            );
            assert_eq!(output.status.code(), Some(1), "{command} {profile}");
            assert_eq!(output.stdout, b"", "{command} {profile}");
            assert!(
                text(&output.stderr).contains(reason),
                "{command} {profile}: {}",
                text(&output.stderr)
            );
        }
    }
    assert_eq!(tree(&running), [(PathBuf::from("SingletonLock"), 0o777)]);
    assert_eq!(tree(&plain), []);
    assert!(!home.join(".config").exists());
    assert!(!home.join("azure-double").exists(), "no state is created");

    let missing = certificate(&["certificate", "trust", "--browser-profile"], &home, &[]);
    assert_eq!(missing.status.code(), Some(2));
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_everyday_profiles_by_any_path() {
    let home = test_directory("browser-profile-everyday");
    let work = home.join("work");
    fs::create_dir_all(home.join(".config/microsoft-edge/Default")).expect("created");
    fs::create_dir(&work).expect("created");
    std::os::unix::fs::symlink(home.join(".config"), home.join("cfg")).expect("a link");
    let database = home.join(".config/microsoft-edge/Default/ServerCertificate");
    fs::write(&database, b"the everyday database").expect("written");
    let home_variable = home.to_str().expect("a UTF-8 path");
    let through_link = home.join("cfg/microsoft-edge");
    for profile in [
        "../.config/microsoft-edge",
        through_link.to_str().expect("UTF-8"),
    ] {
        for command in ["trust", "untrust"] {
            let output = certificate_command(
                &["certificate", command, "--browser-profile", profile],
                &home,
                &[("HOME", home_variable)],
            )
            .current_dir(&work)
            .output()
            .expect("azure-double starts");
            assert_eq!(output.status.code(), Some(1), "{command} {profile}");
            assert_eq!(output.stdout, b"", "{command} {profile}");
            assert!(
                text(&output.stderr)
                    .contains("where browsers keep the profiles people use every day"),
                "{command} {profile}: {}",
                text(&output.stderr)
            );
        }
    }
    assert_eq!(fs::read(&database).expect("kept"), b"the everyday database");
    assert!(!work.join("missing").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_dot_dot_after_a_missing_directory() {
    let home = test_directory("browser-profile-dot-dot");
    let work = home.join("work");
    fs::create_dir_all(home.join(".config/microsoft-edge/Default")).expect("created");
    fs::create_dir(&work).expect("created");
    std::os::unix::fs::symlink(home.join(".config"), work.join("cfg")).expect("a link");
    std::os::unix::fs::symlink(home.join(".config/microsoft-edge"), work.join("edge"))
        .expect("a link");
    let home_variable = home.to_str().expect("a UTF-8 path");
    let everyday = tree(&home.join(".config"));
    let through_config = work.join("missing/../cfg/microsoft-edge");
    let through_profile = work.join("missing/../edge");
    for profile in [
        through_config.to_str().expect("UTF-8"),
        through_profile.to_str().expect("UTF-8"),
        "missing/../../.config/microsoft-edge",
    ] {
        for command in ["trust", "untrust"] {
            let output = certificate_command(
                &["certificate", command, "--browser-profile", profile],
                &home,
                &[("HOME", home_variable)],
            )
            .current_dir(&work)
            .output()
            .expect("azure-double starts");
            assert_eq!(output.status.code(), Some(1), "{command} {profile}");
            assert_eq!(output.stdout, b"", "{command} {profile}");
            let stderr = text(&output.stderr);
            assert!(
                stderr.contains(&format!("{} has '..'", work.join(profile).display()))
                    && stderr
                        .contains("Create the directories first, or name the profile without '..'"),
                "{command} {profile}: {stderr}"
            );
        }
    }
    assert_eq!(tree(&home.join(".config")), everyday);
    assert!(!work.join("missing").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_a_profile_in_xdg_config_home() {
    let home = test_directory("browser-profile-xdg");
    let config = home.join("xdg");
    let profile = config.join("microsoft-edge");
    fs::create_dir_all(profile.join("Default")).expect("created");
    fs::write(
        profile.join("Default/ServerCertificate"),
        b"the everyday database",
    )
    .expect("written");
    let before = tree(&home);
    let variables = [
        ("HOME", home.to_str().expect("a UTF-8 path")),
        ("XDG_CONFIG_HOME", config.to_str().expect("a UTF-8 path")),
    ];
    for command in ["trust", "untrust"] {
        let output = certificate(
            &[
                "certificate",
                command,
                "--browser-profile",
                profile.to_str().expect("UTF-8"),
            ],
            &home,
            &variables,
        );
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(output.stdout, b"", "{command}");
        assert!(
            text(&output.stderr).contains(&format!(
                "is in {}, where browsers keep the profiles people use every day",
                config.display()
            )),
            "{command}: {}",
            text(&output.stderr)
        );
    }
    assert_eq!(tree(&home), before);
    assert_eq!(
        fs::read(profile.join("Default/ServerCertificate")).expect("kept"),
        b"the everyday database"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_a_database_with_unfinished_changes() {
    let home = test_directory("browser-profile-unfinished");
    let other_state = home.join("other");
    fs::create_dir(&other_state).expect("created");
    let profile = home.join("profile");
    let run = |command: &str, state: &Path| {
        certificate_command(&["certificate", command, "--browser-profile"], state, &[])
            .arg(&profile)
            .output()
            .expect("azure-double starts")
    };
    for (suffix, contents) in [("-wal", &b""[..]), ("-journal", b"a journal")] {
        let trusted = run("trust", &home);
        assert_eq!(trusted.status.code(), Some(0), "{}", profile.display());
        let database = profile.join("Default/ServerCertificate");
        let written = fs::read(&database).expect("the database");
        let mut sibling = database.as_os_str().to_owned();
        sibling.push(suffix);
        fs::write(&sibling, contents).expect("written");
        for (command, state) in [("trust", &other_state), ("untrust", &home)] {
            let output = run(command, state);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.code(),
                Some(1),
                "{command} with {suffix} in {}: {stderr}",
                profile.display()
            );
            assert_eq!(output.stdout, b"", "{command} {suffix}");
            assert!(
                stderr.contains("has changes the browser hasn't finished writing"),
                "{command} {suffix}: {stderr}"
            );
            assert_eq!(fs::read(&database).expect("kept"), written);
        }
        fs::remove_file(&sibling).expect("removed");
    }
    assert_eq!(tree(&other_state), []);
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_a_linked_default_directory_or_database() {
    let home = test_directory("browser-profile-linked-parts");
    let other_state = home.join("other");
    fs::create_dir(&other_state).expect("created");
    let target = home.join("target");
    let target_arg = target.to_str().expect("a UTF-8 path");
    let trusted = certificate(
        &["certificate", "trust", "--browser-profile", target_arg],
        &home,
        &[],
    );
    assert_eq!(trusted.status.code(), Some(0), "{}", text(&trusted.stderr));
    let target_database = target.join("Default/ServerCertificate");
    let written = fs::read(&target_database).expect("the database");
    let target_tree = tree(&target);

    let linked_default = home.join("linked-default");
    fs::create_dir(&linked_default).expect("created");
    std::os::unix::fs::symlink(target.join("Default"), linked_default.join("Default"))
        .expect("a link");
    let linked_database = home.join("linked-database");
    fs::create_dir_all(linked_database.join("Default")).expect("created");
    std::os::unix::fs::symlink(
        &target_database,
        linked_database.join("Default/ServerCertificate"),
    )
    .expect("a link");
    for (profile, link) in [
        (&linked_default, "Default"),
        (&linked_database, "Default/ServerCertificate"),
    ] {
        for (command, state) in [("trust", &other_state), ("untrust", &home)] {
            let output = certificate(
                &[
                    "certificate",
                    command,
                    "--browser-profile",
                    profile.to_str().expect("UTF-8"),
                ],
                state,
                &[],
            );
            assert_eq!(output.status.code(), Some(1), "{command} {link}");
            assert_eq!(output.stdout, b"", "{command} {link}");
            assert!(
                text(&output.stderr).contains(&format!("/{link} is a symbolic link")),
                "{command} {link}: {}",
                text(&output.stderr)
            );
            assert!(
                fs::symlink_metadata(profile.join(link))
                    .expect("kept")
                    .file_type()
                    .is_symlink(),
                "{command} {link}"
            );
        }
    }
    assert_eq!(fs::read(&target_database).expect("kept"), written);
    assert_eq!(tree(&target), target_tree);
    assert_eq!(tree(&other_state), []);
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_replaces_an_older_root() {
    let home = test_directory("browser-profile-replaced");
    let newer = home.join("newer");
    fs::create_dir(&newer).expect("created");
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    let first = certificate(&trust, &home, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let second = certificate(&trust, &newer, &[]);
    assert_eq!(text(&second.stderr), "");
    assert_eq!(second.status.code(), Some(0));

    let load = |state: &Path| {
        azure_double_tls::InstallationRoot::load(&state.join("azure-double"))
            .expect("a readable root")
            .expect("trust creates the root")
    };
    let (old, new) = (load(&home), load(&newer));
    assert_ne!(old.fingerprint(), new.fingerprint());
    let database = profile.join("Default/ServerCertificate");
    let stdout = text(&second.stdout);
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert_eq!(
        lines[0],
        format!(
            "Change: Write {}, the certificate database of the browser profile {profile_arg}, \
             to hold only the installation root {} in place of the root {}.",
            database.display(),
            new.fingerprint(),
            old.fingerprint()
        )
    );
    assert_eq!(
        lines[3],
        format!(
            "Trusted the installation root {} in the browser profile {profile_arg}.",
            new.fingerprint()
        )
    );
    let contents = fs::read(&database).expect("the database");
    let count = |certificate: &[u8]| {
        contents
            .windows(certificate.len())
            .filter(|window| *window == certificate)
            .count()
    };
    assert_eq!(count(new.certificate_der()), 1);
    assert_eq!(count(old.certificate_der()), 0);
    assert_eq!(
        tree(&profile),
        [
            (PathBuf::from("Default"), 0o700),
            (PathBuf::from("Default/ServerCertificate"), 0o600),
        ]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_directories_others_can_change() {
    use std::os::unix::fs::PermissionsExt as _;

    let home = test_directory("browser-profile-shared");
    let shared = home.join("shared");
    fs::create_dir_all(shared.join("Default")).expect("created");
    fs::set_permissions(shared.join("Default"), fs::Permissions::from_mode(0o777))
        .expect("others can write");
    let open = home.join("open");
    fs::create_dir(&open).expect("created");
    fs::set_permissions(&open, fs::Permissions::from_mode(0o775)).expect("the group can write");
    for profile in [&shared, &open] {
        for command in ["trust", "untrust"] {
            let output = certificate(
                &[
                    "certificate",
                    command,
                    "--browser-profile",
                    profile.to_str().expect("UTF-8"),
                ],
                &home,
                &[],
            );
            assert_eq!(
                output.status.code(),
                Some(1),
                "{command} {}",
                profile.display()
            );
            assert_eq!(output.stdout, b"", "{command} {}", profile.display());
            assert!(
                text(&output.stderr).contains("that only you can change"),
                "{}",
                text(&output.stderr)
            );
        }
    }
    assert_eq!(tree(&shared), [(PathBuf::from("Default"), 0o777)]);
    assert_eq!(tree(&open), []);

    let private = home.join("private");
    fs::create_dir(&private).expect("created");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).expect("private");
    let private_arg = private.to_str().expect("UTF-8");
    let output = certificate(
        &["certificate", "trust", "--browser-profile", private_arg],
        &home,
        &[],
    );
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        tree(&private),
        [
            (PathBuf::from("Default"), 0o700),
            (PathBuf::from("Default/ServerCertificate"), 0o600),
        ]
    );
}
#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_never_takes_an_option_as_its_directory() {
    let home = test_directory("browser-profile-option");
    let state = home.join("state");
    let work = home.join("work");
    fs::create_dir(&state).expect("created");
    fs::create_dir(&work).expect("created");
    for command in ["trust", "untrust"] {
        // An empty option stands for a missing directory: the arguments end after the option.
        for option in ["--help", "--browser-profile", ""] {
            let mut args = vec!["certificate", command, "--browser-profile"];
            args.extend(Some(option).filter(|option| !option.is_empty()));
            let output = certificate_command(&args, &state, &[])
                .current_dir(&work)
                .output()
                .expect("azure-double starts");
            assert_eq!(output.status.code(), Some(2), "{command} {option}");
            assert_eq!(output.stdout, b"", "{command} {option}");
            assert!(
                text(&output.stderr).starts_with("Missing a directory for \"--browser-profile\""),
                "{command} {option}: {}",
                text(&output.stderr)
            );
        }
    }
    assert_eq!(tree(&work), []);
    assert_eq!(tree(&state), []);
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_its_root_with_a_changed_trust_setting() {
    let home = test_directory("browser-profile-trust-setting");
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    let first = certificate(&trust, &home, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let database = profile.join("Default/ServerCertificate");
    let mut contents = fs::read(&database).expect("the database");
    // The certificate row ends the fourth page with the protocol buffer that marks it trusted:
    // CERTIFICATE_TRUST_TYPE_TRUSTED (3). Mark it CERTIFICATE_TRUST_TYPE_DISTRUSTED (2), as a
    // person who blocks the certificate in the browser does.
    let trust_type = 4 * 4096 - 1;
    let marked = &contents[trust_type - 3..=trust_type];
    assert_eq!(marked, [0x0a, 0x02, 0x08, 0x03]);
    contents[trust_type] = 0x02;
    fs::write(&database, &contents).expect("written");

    let again = certificate(&trust, &home, &[]);
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stdout));
    assert_eq!(again.stdout, b"");
    assert!(
        text(&again.stderr).contains("trust setting"),
        "{}",
        text(&again.stderr)
    );
    assert_eq!(fs::read(&database).expect("kept"), contents);

    let load = |state: &Path| {
        azure_double_tls::InstallationRoot::load(&state.join("azure-double"))
            .expect("a readable root")
            .expect("trust creates the root")
            .fingerprint()
    };
    let old = load(&home);
    let undo = |output: &Output| {
        text(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("Undo: "))
            .expect("an Undo line")
            .to_owned()
    };

    // `trust` writes the root trusted, so it can't restore the block `untrust` removes.
    let untrust = ["certificate", "untrust", "--browser-profile", profile_arg];
    let removed = certificate(&untrust, &home, &[]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert!(!database.exists());
    assert_eq!(
        undo(&removed),
        format!(
            "Azure Double can't restore the removed entry, whose trust setting for the root \
             {old} changed after Azure Double wrote it, as when a person blocks it in the \
             browser: trust would add the root trusted."
        )
    );
    let restored = certificate(&trust, &home, &[]);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    let mut trusted = contents;
    trusted[trust_type] = 0x03;
    assert_eq!(fs::read(&database).expect("written"), trusted);

    // After the installation root rotates, here to the root of another state directory, `trust`
    // would add the new root, so only a file that holds the old one restores it.
    let newer = home.join("newer");
    fs::create_dir(&newer).expect("created");
    let other = home.join("other");
    let other_arg = other.to_str().expect("a UTF-8 path");
    let created = certificate(
        &["certificate", "trust", "--browser-profile", other_arg],
        &newer,
        &[],
    );
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let new = load(&newer);
    assert_ne!(new, old);
    let rotated = certificate(&untrust, &newer, &[]);
    assert_eq!(rotated.status.code(), Some(0), "{}", text(&rotated.stderr));
    assert!(!database.exists());
    let from_file = format!(
        "azure-double certificate trust --browser-profile {profile_arg} --certificate <file>, \
         where <file> holds the root {old}"
    );
    assert_eq!(undo(&rotated), from_file);

    // Without an installation root, too, only a file that holds the old root restores it.
    let restored = certificate(&trust, &home, &[]);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    let empty = home.join("empty");
    fs::create_dir(&empty).expect("created");
    let missing = certificate(&untrust, &empty, &[]);
    assert_eq!(missing.status.code(), Some(0), "{}", text(&missing.stderr));
    assert!(!database.exists());
    assert_eq!(undo(&missing), from_file);
    assert_eq!(tree(&empty), []);
}

/// The output of `command`, or a failure once it runs for more than about ten seconds: 200
/// checks 50 milliseconds apart, a process timeout rather than an input the test controls.
#[cfg(target_os = "linux")]
fn output_within_ten_seconds(mut command: Command) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double starts");
    for _ in 0..200 {
        if child.try_wait().expect("the status").is_some() {
            return child.wait_with_output().expect("the output");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().expect("killed");
    child.wait().expect("ended");
    panic!("azure-double still runs after ten seconds");
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_a_database_that_isn_t_a_file() {
    use std::os::unix::fs::FileTypeExt as _;

    let home = test_directory("browser-profile-fifo");
    let state = home.join("state");
    fs::create_dir(&state).expect("created");
    let profile = home.join("profile");
    fs::create_dir_all(profile.join("Default")).expect("created");
    let database = profile.join("Default/ServerCertificate");
    let made = Command::new("mkfifo")
        .arg(&database)
        .status()
        .expect("mkfifo starts");
    assert!(made.success());
    for command in ["trust", "untrust"] {
        let mut run =
            certificate_command(&["certificate", command, "--browser-profile"], &state, &[]);
        run.arg(&profile);
        let output = output_within_ten_seconds(run);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(output.stdout, b"", "{command}");
        assert!(
            text(&output.stderr).contains("isn't a regular file"),
            "{command}: {}",
            text(&output.stderr)
        );
    }
    assert!(
        fs::symlink_metadata(&database)
            .expect("kept")
            .file_type()
            .is_fifo()
    );
    assert_eq!(tree(&state), []);
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refusal_creates_no_installation_root() {
    let home = test_directory("browser-profile-no-root");
    let state = home.join("state");
    fs::create_dir(&state).expect("created");
    let profile = home.join("profile");
    fs::create_dir_all(profile.join("Default")).expect("created");
    let database = profile.join("Default/ServerCertificate");
    fs::write(&database, b"not a certificate database").expect("written");
    let output = certificate(
        &[
            "certificate",
            "trust",
            "--browser-profile",
            profile.to_str().expect("UTF-8"),
        ],
        &state,
        &[],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert!(
        text(&output.stderr).contains("because it isn't a SQLite database"),
        "{}",
        text(&output.stderr)
    );
    assert_eq!(tree(&state), []);
    assert_eq!(
        fs::read(&database).expect("kept"),
        b"not a certificate database"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_untrust_and_trust_again_with_a_browser_profile() {
    let home = test_directory("browser-profile-cycle");
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    let untrust = ["certificate", "untrust", "--browser-profile", profile_arg];
    let database = profile.join("Default/ServerCertificate");
    let affects = |output: &Output| {
        text(&output.stdout)
            .lines()
            .find(|line| line.starts_with("Affects: "))
            .map(str::to_owned)
            .unwrap_or_default()
    };

    let first = certificate(&trust, &home, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    assert!(
        affects(&first).contains("localhost and its subdomains, 127.0.0.0/8, and ::1"),
        "{}",
        text(&first.stdout)
    );
    let trusted = fs::read(&database).expect("the database");

    let removed = certificate(&untrust, &home, &[]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    // Only the profile's own trust goes: the system trust store may still trust the root.
    let removed_affects = affects(&removed);
    assert!(
        removed_affects.contains("no longer adds trust for the installation root")
            && removed_affects.contains(
                "trust from the system trust store is unaffected, and other profiles don't change."
            )
            && !removed_affects.contains("stops accepting"),
        "{}",
        text(&removed.stdout)
    );
    assert_eq!(tree(&profile), [(PathBuf::from("Default"), 0o700)]);

    let again = certificate(&trust, &home, &[]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert_eq!(fs::read(&database).expect("the database"), trusted);

    // A new root, here from another state directory, replaces the old one in the profile.
    let newer = home.join("newer");
    fs::create_dir(&newer).expect("created");
    let refreshed = certificate(&trust, &newer, &[]);
    assert_eq!(
        refreshed.status.code(),
        Some(0),
        "{}",
        text(&refreshed.stderr)
    );
    assert_ne!(fs::read(&database).expect("the database"), trusted);
    assert_eq!(
        tree(&profile),
        [
            (PathBuf::from("Default"), 0o700),
            (PathBuf::from("Default/ServerCertificate"), 0o600),
        ]
    );
}

/// `command` run by a POSIX shell in which `azure-double` is the binary under test, with the
/// variables the command reads set only as `variables` says.
#[cfg(target_os = "linux")]
fn in_shell(command: &str, state_home: &Path) -> Output {
    // Bash, because the function's name has a hyphen, which some shells that are `sh` refuse.
    let mut shell = Command::new("bash");
    shell
        .args([
            "-c",
            &format!("azure-double() {{ \"$AZURE_DOUBLE\" \"$@\"; }}\n{command}"),
        ])
        .env("AZURE_DOUBLE", env!("CARGO_BIN_EXE_azure-double"))
        .stdin(Stdio::null());
    for name in ENVIRONMENT {
        shell.env_remove(name);
    }
    shell.env("XDG_STATE_HOME", state_home);
    shell.output().expect("the shell starts")
}

/// The public export and the source root. The source state stays under `home/host`.
#[cfg(target_os = "linux")]
fn exported_root(home: &Path) -> (Vec<u8>, azure_double_tls::InstallationRoot) {
    let output = certificate(&["certificate", "export"], &home.join("host"), &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let root = azure_double_tls::InstallationRoot::load(&home.join("host/azure-double"))
        .expect("a readable root")
        .expect("export creates the root");
    assert_eq!(output.stdout, root.certificate_pem().as_bytes());
    (output.stdout, root)
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_prints_commands_a_shell_runs_as_printed() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::DirBuilderExt as _;

    let home = test_directory("browser-profile-quoted");
    let profile = home.join(shell::AWKWARD_NAME);
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let quoted = format!("'{}'", profile_arg.replace('\'', "'\\''"));
    let database = profile.join("Default/ServerCertificate");
    let undo = |output: &Output| {
        text(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("Undo: "))
            .expect("an Undo line")
            .to_owned()
    };

    let trust = ["certificate", "trust", "--browser-profile", profile_arg];
    let trusted = certificate(&trust, &home, &[]);
    assert_eq!(trusted.status.code(), Some(0), "{}", text(&trusted.stderr));
    let contents = fs::read(&database).expect("the database");
    let printed = undo(&trusted);
    assert_eq!(
        printed,
        format!("azure-double certificate untrust --browser-profile {quoted}, or delete {quoted}")
    );

    // The printed command removes this profile's opt-in.
    let (command, _) = printed
        .split_once(", or delete ")
        .expect("two ways to undo");
    let removed = in_shell(command, &home);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert!(!database.exists());

    // The command untrust prints puts it back.
    let restore = undo(&removed);
    assert_eq!(
        restore,
        format!("azure-double certificate trust --browser-profile {quoted}")
    );
    let restored = in_shell(&restore, &home);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    assert_eq!(fs::read(&database).expect("the database"), contents);

    // A root whose trust setting changed is refused with a command that removes it.
    let mut distrusted = contents;
    let trust_type = 4 * 4096 - 1;
    distrusted[trust_type] = 0x02;
    fs::write(&database, &distrusted).expect("written");
    let refused = certificate(&trust, &home, &[]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stdout));
    let (_, recovery) = text(&refused.stderr)
        .trim_end()
        .rsplit_once(": ")
        .expect("a command after the reason");
    assert_eq!(
        recovery,
        format!("azure-double certificate untrust --browser-profile {quoted}")
    );
    let recovered = in_shell(recovery, &home);
    assert_eq!(
        recovered.status.code(),
        Some(0),
        "{}",
        text(&recovered.stderr)
    );
    assert!(!database.exists());

    // A path that isn't UTF-8 can't be printed as one exact shell word, so both commands refuse
    // it before anything changes: no installation root, and the profile as it was.
    let state = home.join("not-utf-8-state");
    fs::create_dir(&state).expect("created");
    let profile = home.join(OsStr::from_bytes(b"profile-\xff"));
    for existing in [false, true] {
        if existing {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&profile)
                .expect("created");
        }
        for command in ["trust", "untrust"] {
            let output =
                certificate_command(&["certificate", command, "--browser-profile"], &state, &[])
                    .arg(&profile)
                    .output()
                    .expect("azure-double starts");
            let stderr = text(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{command}: {stderr}");
            assert_eq!(output.stdout, b"", "{command}");
            assert!(stderr.contains("isn't valid UTF-8"), "{command}: {stderr}");
            assert_eq!(tree(&state), [], "{command} changed the state");
            if existing {
                assert_eq!(tree(&profile), [], "{command} changed the profile");
            } else {
                assert!(
                    fs::symlink_metadata(&profile).is_err(),
                    "{command} created the profile"
                );
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_and_a_certificate_file_needs_no_state() {
    let home = test_directory("browser-profile-certificate");
    let (exported, root) = exported_root(&home);
    let fingerprint = root.fingerprint();
    let file = home.join("root.pem");
    fs::write(&file, &exported).expect("written");
    let file_arg = file.to_str().expect("a UTF-8 path");
    let no_state = home.join("no-state");
    let no_state_arg = no_state.to_str().expect("a UTF-8 path");
    let without_state = [("HOME", no_state_arg)];
    let profile = home.join("from-file");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trust = [
        "certificate",
        "trust",
        "--browser-profile",
        profile_arg,
        "--certificate",
        file_arg,
    ];

    let output = certificate(&trust, &no_state, &without_state);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        text(&output.stdout).lines().last(),
        Some(
            format!(
                "Trusted the installation root {fingerprint} in the browser profile {profile_arg}."
            )
            .as_str()
        )
    );
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );
    assert_eq!(
        tree(&profile),
        [
            (PathBuf::from("Default"), 0o700),
            (PathBuf::from("Default/ServerCertificate"), 0o600),
        ]
    );

    // The database is the one trust writes from the installation state for the same root.
    let from_state = home.join("from-state");
    let from_state_arg = from_state.to_str().expect("a UTF-8 path");
    let output = certificate(
        &["certificate", "trust", "--browser-profile", from_state_arg],
        &home.join("host"),
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let database = fs::read(profile.join("Default/ServerCertificate")).expect("the database");
    assert_eq!(
        database,
        fs::read(from_state.join("Default/ServerCertificate")).expect("the database")
    );

    let again = certificate(&trust, &no_state, &without_state);
    assert_eq!(again.status.code(), Some(0));
    assert!(text(&again.stdout).starts_with("Nothing changed: "));

    let untrust = ["certificate", "untrust", "--browser-profile", profile_arg];
    let removed = certificate(&untrust, &no_state, &without_state);
    assert_eq!(text(&removed.stderr), "");
    assert_eq!(removed.status.code(), Some(0));
    assert!(
        text(&removed.stdout).starts_with("Change: Remove "),
        "{}",
        text(&removed.stdout)
    );
    // Without the installation state, the printed command names the file that restores the root.
    let undo = text(&removed.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Undo: "))
        .expect("an Undo line");
    let (command, holds) = undo.split_once(", where ").expect("a command and its file");
    let trust_from_file = format!(
        "azure-double certificate trust --browser-profile {profile_arg} --certificate <file>"
    );
    assert_eq!(command, trust_from_file);
    assert_eq!(holds, format!("<file> holds the root {fingerprint}"));
    assert_eq!(tree(&profile), [(PathBuf::from("Default"), 0o700)]);
    let restore: Vec<_> = command
        .split(' ')
        .skip(1)
        .map(|word| if word == "<file>" { file_arg } else { word })
        .collect();
    let restored = certificate(&restore, &no_state, &without_state);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    assert_eq!(
        fs::read(profile.join("Default/ServerCertificate")).expect("the restored database"),
        database
    );
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );
}

/// After `untrust` removes a root that the installation state doesn't hold, a file import is the
/// only way back, and a file import refuses an expired root. So for an expired root the `Undo:`
/// line says why the entry can't be restored rather than naming a command that fails. The root's
/// validity is fixed in the past, so the test doesn't depend on when it runs.
#[cfg(target_os = "linux")]
#[test]
fn untrust_with_a_browser_profile_says_an_expired_root_cant_be_restored() {
    use std::io::Write as _;
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    use std::time::{Duration, UNIX_EPOCH};

    use root_certificate::{Key, pem, root_params};

    let home = test_directory("browser-profile-expired");
    // A stored root shaped as `generate` makes one, which expired at 2024-01-01T00:00:00Z.
    let expired = UNIX_EPOCH + Duration::from_hours(19_723 * 24);
    let key = Key::new();
    let stored = root_params(&key, expired - Duration::from_hours(3650 * 24 + 1), expired)
        .self_signed(&key)
        .expect("a certificate");
    let exported = pem("CERTIFICATE", stored.der());
    let host = home.join("host");
    let state = host.join("azure-double");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&state)
        .expect("created");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(state.join("installation-root.pem"))
        .expect("created")
        .write_all(format!("{}{exported}", pem("PRIVATE KEY", key.pkcs8())).as_bytes())
        .expect("written");
    let fingerprint = azure_double_tls::InstallationRoot::load(&state)
        .expect("a readable root")
        .expect("the stored root")
        .fingerprint();
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let trusted = certificate(
        &["certificate", "trust", "--browser-profile", profile_arg],
        &host,
        &[],
    );
    assert_eq!(trusted.status.code(), Some(0), "{}", text(&trusted.stderr));
    let host_before = tree(&host);

    // Without the state, untrust removes the root and says why it can't come back.
    let no_state = home.join("no-state");
    let without_state = [("HOME", no_state.to_str().expect("a UTF-8 path"))];
    let removed = certificate(
        &["certificate", "untrust", "--browser-profile", profile_arg],
        &no_state,
        &without_state,
    );
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    let undo = text(&removed.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Undo: "))
        .expect("an Undo line");
    assert_eq!(
        undo,
        format!(
            "Azure Double can't restore the removed entry: the installation state doesn't hold \
             the root {fingerprint}, and trust --certificate refuses a file that holds it, \
             because it expired on 2024-01-01."
        )
    );
    assert_eq!(tree(&profile), [(PathBuf::from("Default"), 0o700)]);
    assert_eq!(tree(&host), host_before);
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );

    // The file import gives the same reason, and leaves the profile unchanged.
    let file = home.join("expired.pem");
    fs::write(&file, &exported).expect("written");
    let file_arg = file.to_str().expect("a UTF-8 path");
    let restore = [
        "certificate",
        "trust",
        "--browser-profile",
        profile_arg,
        "--certificate",
    ];
    let refused = certificate(
        &[&restore[..], &[file_arg]].concat(),
        &no_state,
        &without_state,
    );
    let stderr = text(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("it expired on 2024-01-01"), "{stderr}");
    assert_eq!(tree(&profile), [(PathBuf::from("Default"), 0o700)]);
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_never_takes_an_option_as_its_certificate_file() {
    let home = test_directory("browser-profile-certificate-option");
    let (exported, root) = exported_root(&home);
    let state = home.join("state");
    let work = home.join("work");
    fs::create_dir(&state).expect("created");
    fs::create_dir(&work).expect("created");
    // Files named like options hold a valid root, so only the parser can refuse them.
    for name in ["--help", "-root.pem"] {
        fs::write(work.join(name), &exported).expect("written");
    }
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    // An empty option stands for a missing file: the arguments end after the option.
    for option in ["--help", "-root.pem", "--browser-profile", ""] {
        let mut args = vec![
            "certificate",
            "trust",
            "--browser-profile",
            profile_arg,
            "--certificate",
        ];
        args.extend(Some(option).filter(|option| !option.is_empty()));
        let output = certificate_command(&args, &state, &[])
            .current_dir(&work)
            .output()
            .expect("azure-double starts");
        assert_eq!(output.status.code(), Some(2), "{option}");
        assert_eq!(output.stdout, b"", "{option}");
        assert!(
            text(&output.stderr).starts_with("Missing a file for \"--certificate\""),
            "{option}: {}",
            text(&output.stderr)
        );
        assert!(
            fs::symlink_metadata(&profile).is_err(),
            "{option} created the profile"
        );
    }
    assert_eq!(tree(&state), []);

    // A file whose name starts with `-` is named `./-name`.
    let output = certificate_command(
        &[
            "certificate",
            "trust",
            "--browser-profile",
            profile_arg,
            "--certificate",
            "./--help",
        ],
        &state,
        &[],
    )
    .current_dir(&work)
    .output()
    .expect("azure-double starts");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout).lines().last(),
        Some(
            format!(
                "Trusted the installation root {} in the browser profile {profile_arg}.",
                root.fingerprint()
            )
            .as_str()
        )
    );
    assert_eq!(tree(&state), []);
}

/// A file trust refuses: its name, its contents, and the reason trust gives.
#[cfg(target_os = "linux")]
type Refused = (&'static str, Vec<u8>, &'static str);

/// Files trust refuses for reasons other than validity. The certificate fixtures use fixed
/// dates because the validator checks their structure and signature before checking the clock.
#[cfg(target_os = "linux")]
fn refused_certificates(exported: &str, der: &[u8]) -> Vec<Refused> {
    use std::time::{Duration, UNIX_EPOCH};

    use root_certificate::{Key, pem, root_params};

    let not_before = UNIX_EPOCH + Duration::from_hours(482_136);
    let not_after = not_before + Duration::from_hours(3650 * 24);
    let key = Key::new();
    let signed = |params: rcgen::CertificateParams| {
        pem(
            "CERTIFICATE",
            params.self_signed(&key).expect("a certificate").der(),
        )
        .into_bytes()
    };
    let params = || root_params(&key, not_before, not_after);
    let not_a_ca = {
        let mut params = params();
        params.is_ca = rcgen::IsCa::ExplicitNoCa;
        signed(params)
    };
    let not_self_signed = {
        let other = Key::new();
        let issuer_params = params();
        let issuer = rcgen::Issuer::from_params(&issuer_params, &other);
        let certificate = params().signed_by(&key, &issuer).expect("a certificate");
        pem("CERTIFICATE", certificate.der()).into_bytes()
    };
    let unconstrained = {
        let mut params = params();
        params.name_constraints = None;
        signed(params)
    };
    let not_root = "the certificate field 'extensions' differs from the installation root's";
    let not_certificate = "isn't exactly one PEM or DER certificate";
    vec![
        (
            "private-key",
            format!("{exported}{}", pem("PRIVATE KEY", key.pkcs8())).into_bytes(),
            "holds a private key",
        ),
        ("empty", Vec::new(), "holds no certificate"),
        (
            "two",
            format!("{exported}{exported}").into_bytes(),
            "holds 2 certificates",
        ),
        ("garbage", b"not a certificate\n".to_vec(), not_certificate),
        (
            "pem-with-leading-note",
            format!("Root certificate for the test browser\n{exported}").into_bytes(),
            not_certificate,
        ),
        (
            "pem-with-trailing-note",
            format!("{exported}Root certificate for the test browser\n").into_bytes(),
            not_certificate,
        ),
        (
            "der-with-trailing-newline",
            [der, b"\n"].concat(),
            not_certificate,
        ),
        ("not-a-ca", not_a_ca, not_root),
        (
            "not-self-signed",
            not_self_signed,
            "isn't an Azure Double installation root: its key didn't sign it",
        ),
        ("unconstrained", unconstrained, not_root),
    ]
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_and_a_certificate_file_refuses_all_but_a_root() {
    let home = test_directory("browser-profile-certificate-refused");
    let (exported, root) = exported_root(&home);
    let der = root.certificate_der().as_ref();
    let cases = refused_certificates(text(&exported), der);
    let no_state = home.join("no-state");
    let no_state_arg = no_state.to_str().expect("a UTF-8 path");
    let run = |name: &str, extension: &str, contents: &[u8]| {
        let file = home.join(format!("{name}.{extension}"));
        fs::write(&file, contents).expect("written");
        let profile = home.join(name);
        let output = certificate(
            &[
                "certificate",
                "trust",
                "--browser-profile",
                profile.to_str().expect("a UTF-8 path"),
                "--certificate",
                file.to_str().expect("a UTF-8 path"),
            ],
            &no_state,
            &[("HOME", no_state_arg)],
        );
        (output, profile)
    };

    let (output, pem_profile) = run("root-pem", "pem", &exported);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    let (output, der_profile) = run("root-der", "der", der);
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read(der_profile.join("Default/ServerCertificate")).expect("the DER database"),
        fs::read(pem_profile.join("Default/ServerCertificate")).expect("the PEM database")
    );
    for (name, contents, reason) in cases {
        let (output, profile) = run(name, "crt", &contents);
        let stderr = text(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{name}: {stderr}");
        assert_eq!(output.stdout, b"", "{name}");
        assert!(stderr.contains(reason), "{name}: {stderr}");
        assert!(
            stderr.contains("azure-double certificate export"),
            "{name}: {stderr}"
        );
        assert!(fs::symlink_metadata(&profile).is_err(), "{name}");
    }
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );

    let file = home.join("root-pem.pem");
    let alone = certificate(
        &[
            "certificate",
            "trust",
            "--certificate",
            file.to_str().expect("a UTF-8 path"),
        ],
        &no_state,
        &[("HOME", no_state_arg)],
    );
    assert_eq!(alone.status.code(), Some(2), "{}", text(&alone.stderr));
    assert!(
        text(&alone.stderr).contains("--certificate"),
        "{}",
        text(&alone.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_an_export_with_data_after_it() {
    let home = test_directory("browser-profile-certificate-trailing");
    // A profile that already trusts this installation's root, from its state.
    let profile = home.join("profile");
    let profile_arg = profile.to_str().expect("a UTF-8 path");
    let output = certificate(
        &["certificate", "trust", "--browser-profile", profile_arg],
        &home.join("host"),
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let before = fs::read(profile.join("Default/ServerCertificate")).expect("the database");

    // Another installation's export with a note after it.
    let (exported, _) = exported_root(&home.join("other"));
    let file = home.join("root.pem");
    fs::write(
        &file,
        [exported.as_slice(), b"Copied from the build host\n"].concat(),
    )
    .expect("written");
    let no_state = home.join("no-state");
    let no_state_arg = no_state.to_str().expect("a UTF-8 path");
    let output = certificate(
        &[
            "certificate",
            "trust",
            "--browser-profile",
            profile_arg,
            "--certificate",
            file.to_str().expect("a UTF-8 path"),
        ],
        &no_state,
        &[("HOME", no_state_arg)],
    );
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(output.stdout, b"");
    assert!(
        stderr.contains("isn't exactly one PEM or DER certificate"),
        "{stderr}"
    );
    assert_eq!(
        fs::read(profile.join("Default/ServerCertificate")).expect("the database"),
        before
    );
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );
}

/// Serial numbers RFC 5280 section 4.1.2.2 forbids: each is the contents of a DER INTEGER.
#[cfg(target_os = "linux")]
const INVALID_SERIAL_NUMBERS: [(&str, &[u8]); 5] = [
    ("empty", &[]),
    ("zero", &[0x00]),
    ("non-minimal", &[0x00, 0x01]),
    ("negative", &[0x80, 0x01]),
    ("21 bytes", &[0x01; 21]),
];

#[cfg(target_os = "linux")]
#[test]
fn trust_with_a_browser_profile_refuses_a_root_whose_serial_number_isnt_valid() {
    use std::time::{Duration, UNIX_EPOCH};

    use root_certificate::{Key, pem, root_params, with_serial_number};

    let home = test_directory("browser-profile-certificate-serial");
    // For each case, a profile that already trusts this installation's root, from its state.
    let trusted_profile = |name: &str| {
        let profile = home.join(name);
        let output = certificate(
            &[
                "certificate",
                "trust",
                "--browser-profile",
                profile.to_str().expect("a UTF-8 path"),
            ],
            &home.join("host"),
            &[],
        );
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let database = fs::read(profile.join("Default/ServerCertificate")).expect("the database");
        (profile, database)
    };

    // A root built like the installation root, valid from 2025 to 2035.
    let not_before = UNIX_EPOCH + Duration::from_hours(482_136);
    let not_after = not_before + Duration::from_hours(3650 * 24);
    let key = Key::new();
    let built = root_params(&key, not_before, not_after)
        .self_signed(&key)
        .expect("a certificate");
    let no_state = home.join("no-state");
    let no_state_arg = no_state.to_str().expect("a UTF-8 path");
    let trust = |profile: &Path, serial: &[u8]| {
        let file = home.join("root.pem");
        let certificate_der = with_serial_number(built.der(), serial, &key);
        fs::write(&file, pem("CERTIFICATE", &certificate_der)).expect("written");
        certificate(
            &[
                "certificate",
                "trust",
                "--browser-profile",
                profile.to_str().expect("a UTF-8 path"),
                "--certificate",
                file.to_str().expect("a UTF-8 path"),
            ],
            &no_state,
            &[("HOME", no_state_arg)],
        )
    };

    // The serial number is checked before the validity, so each refusal below names the serial
    // number whatever the host's clock says. The same root with a valid serial number is accepted
    // at a fixed time by `a_root_with_a_short_positive_serial_number_reads_at_a_fixed_time` in
    // crates/azure-double-tls/src/root.rs, so only the serial number differs.
    let mut accepted = Vec::new();
    for (name, serial) in INVALID_SERIAL_NUMBERS {
        let (profile, before) = trusted_profile(name);
        let output = trust(&profile, serial);
        let stderr = text(&output.stderr);
        if output.status.code() != Some(1)
            || !output.stdout.is_empty()
            || !stderr.contains("the certificate field 'serial number'")
            || !stderr.contains("RFC 5280 section 4.1.2.2")
        {
            accepted.push(format!("{name}: {:?} {stderr}", output.status.code()));
        }
        if fs::read(profile.join("Default/ServerCertificate")).expect("the database") != before {
            accepted.push(format!("{name}: the profile changed"));
        }
    }
    assert!(
        accepted.is_empty(),
        "not refused, or the profile changed: {accepted:#?}"
    );
    assert!(
        fs::symlink_metadata(&no_state).is_err(),
        "no state is created"
    );
}
