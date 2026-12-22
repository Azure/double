//! Exercises the initializer through the command-line interface, the tenant importer, and a
//! running instance: the seed it writes signs in as its application with a client credential at
//! the instance's authority and lists its subscription from Resource Manager.

use crate::support::authority;
use crate::support::instance;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use authority::{decode, form, send};
use instance::Instance;
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// A path for `test` that doesn't exist, so a directory that an earlier run left behind, under a
/// reused process ID, can't make the initializer refuse it.
fn directory(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("init-{}-{test}", std::process::id()));
    if path.is_dir() {
        fs::remove_dir_all(&path).expect("an old test directory is removed");
    } else if path.exists() {
        fs::remove_file(&path).expect("an old test file is removed");
    }
    path
}

fn init(directory: &std::path::Path) -> Output {
    Command::new(BIN)
        .args(["init", "--directory"])
        .arg(directory)
        .output()
        .expect("the initializer runs")
}

#[test]
fn creates_an_editable_subscription_seed_that_the_importer_accepts_unchanged() {
    let directory = directory("seed");
    let output = init(&directory);
    assert!(output.status.success(), "{output:?}");
    let path = directory.join("tenant.json");
    let bytes = fs::read(&path).expect("the seed exists");
    let seed: Value = serde_json::from_slice(&bytes).expect("the seed is JSON");
    let report: Value = serde_json::from_slice(&output.stdout).expect("the report is JSON");
    assert_eq!(report["seed"], path.to_string_lossy().as_ref());
    let checked = Command::new(BIN)
        .args(["directory", "check"])
        .arg(&path)
        .output()
        .expect("the check runs");
    assert!(checked.status.success(), "{checked:?}");
    let checked: Value = serde_json::from_slice(&checked.stdout).expect("the check is JSON");
    assert_eq!(checked["subscriptions"], 1);
    assert_eq!(checked["applications"], 1);
    let tenant = azure_double_directory::Directory::new()
        .import(seed.as_object().expect("an object"), None)
        .expect("the seed imports");
    let changes = azure_double_directory::changes(seed.as_object().expect("an object"), &tenant);
    assert!(
        changes.is_empty(),
        "the importer changes no fields: {changes:?}"
    );
    fs::remove_dir_all(&directory).expect("only the test's directory is removed");
}

#[test]
fn refuses_existing_files_and_directories_without_changing_them() {
    let directory = directory("existing");
    fs::create_dir(&directory).expect("the directory is created");
    let path = directory.join("tenant.json");
    fs::write(&path, b"keep my seed").expect("the existing seed is written");
    let output = init(&directory);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fs::read(&path).expect("the seed remains"), b"keep my seed");
    assert_eq!(
        fs::read_dir(&directory)
            .expect("the directory remains")
            .count(),
        1
    );
    fs::remove_dir_all(&directory).expect("only the test's directory is removed");
    fs::write(&directory, b"keep my file").expect("an existing file");
    assert!(!init(&directory).status.success());
    assert_eq!(
        fs::read(&directory).expect("the file remains"),
        b"keep my file"
    );
    fs::remove_file(&directory).expect("only the test's file is removed");
}

#[test]
fn rejects_unknown_arguments_before_creating_anything() {
    let directory = directory("invalid");
    let target = directory.to_str().expect("a UTF-8 path");
    for arguments in [
        vec!["init", "--scenario", "azure-cli", "--directory", target],
        vec!["init", "--unexpected", "--directory", target],
        vec!["init", "unexpected", "--directory", target],
        vec!["init", "--directory"],
        vec!["init", "--directory", target, "--directory", target],
    ] {
        let output = Command::new(BIN)
            .args(&arguments)
            .output()
            .expect("the initializer runs");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        assert!(!directory.exists());
    }
}

#[test]
fn rejects_an_invalid_addressing_before_creating_anything() {
    let directory = directory("addressing");
    let target = directory.to_str().expect("a UTF-8 path");
    for (arguments, problem) in [
        (
            vec!["init", "--addressing", "public", "--directory", target],
            "Invalid addressing \"public\".",
        ),
        (
            vec!["init", "--directory", target, "--addressing"],
            "Missing a value for \"--addressing\".",
        ),
        (
            vec![
                "init",
                "--name-suffix",
                "team.localhost",
                "--directory",
                target,
            ],
            "--name-suffix needs --addressing named",
        ),
        (
            vec![
                "init",
                "--addressing",
                "named",
                "--name-suffix",
                "example.com",
                "--directory",
                target,
            ],
            "The name suffix 'example.com' must be a lowercase DNS name that ends in .localhost",
        ),
    ] {
        let output = Command::new(BIN)
            .args(&arguments)
            .output()
            .expect("the initializer runs");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(problem), "{arguments:?}: {error}");
        assert!(
            error
                .trim_end()
                .ends_with("Run 'azure-double init --help' for usage."),
            "{arguments:?}: {error}"
        );
        assert!(!directory.exists());
    }
}

#[test]
fn help_names_the_directory_option_and_creates_nothing() {
    let output = Command::new(BIN)
        .args(["init", "--help"])
        .output()
        .expect("the initializer runs");
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).expect("help text");
    assert!(help.starts_with("Usage: azure-double init [--directory <directory>]"));
    assert!(!help.contains("--scenario"), "{help}");
}

#[test]
fn the_seed_signs_in_and_lists_its_subscription_through_start() {
    let directory = directory("start");
    let output = init(&directory);
    assert!(output.status.success(), "{output:?}");
    let path = directory.join("tenant.json");
    let seed: Value = serde_json::from_slice(&fs::read(&path).expect("the seed exists"))
        .expect("the seed is JSON");
    let application = &seed["applications"][0];
    let client = application["appId"].as_str().expect("an application ID");
    let secret = application["passwordCredentials"][0]["secretText"]
        .as_str()
        .expect("a password");
    let tenant = seed["organization"]["id"].as_str().expect("a tenant ID");
    let instance = Instance::start(BIN, &["--seed", path.to_str().expect("a UTF-8 path")]);
    let issued = send(
        instance.endpoint("authority"),
        "POST",
        &format!("/{tenant}/oauth2/v2.0/token"),
        &form(&[
            ("grant_type", "client_credentials"),
            ("client_id", client),
            ("client_secret", secret),
            ("scope", "https://management.azure.com/.default"),
        ]),
        &[],
    );
    assert_eq!(issued.status, 200, "{}", issued.body);
    let token = issued.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned();
    let claims: Value =
        serde_json::from_slice(&decode(token.split('.').nth(1).expect("a token payload")))
            .expect("the claims are JSON");
    assert_eq!(claims["tid"], tenant, "{claims}");
    let bearer = format!("Bearer {token}");
    let listed = send(
        instance.endpoint("resourceManager"),
        "GET",
        "/subscriptions?api-version=2022-12-01",
        "",
        &[
            ("Accept", "application/json"),
            ("Authorization", bearer.as_str()),
        ],
    );
    assert_eq!(listed.status, 200, "{}", listed.body);
    let listed = listed.json();
    assert_eq!(
        listed["value"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
    assert_eq!(listed["value"][0]["displayName"], "Contoso Test");
    drop(instance);
    fs::remove_dir_all(&directory).expect("only the test's directory is removed");
}

#[test]
fn initialization_errors_print_control_characters_as_text() {
    let path = directory("controls").join("line\n\u{1b}seed");
    let output = init(&path);
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8(output.stderr).expect("an error message");
    assert!(!error.contains('\u{1b}'), "{error:?}");
    assert!(error.contains("line\\n\\u{1b}seed"), "{error:?}");
    assert!(!path.exists());
}
