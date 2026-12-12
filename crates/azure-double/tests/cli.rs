//! Exercises the CLI as a person or script running the executable.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static NEXT_DIRECTORY_FILE: AtomicU64 = AtomicU64::new(0);

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(args)
        .output()
        .expect("azure-double starts")
}

struct DirectoryFile(PathBuf);

impl DirectoryFile {
    fn new(contents: &[u8]) -> Self {
        let sequence = NEXT_DIRECTORY_FILE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "azure-double-directory-{}-{sequence}.json",
            std::process::id()
        ));
        fs::write(&path, contents).expect("directory file is written");
        Self(path)
    }

    fn from_value(value: &serde_json::Value) -> Self {
        Self::new(&serde_json::to_vec(value).expect("directory JSON is serialized"))
    }
}

impl Drop for DirectoryFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn run_directory_check(file: &DirectoryFile) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(["directory", "check"])
        .arg(&file.0)
        .output()
        .expect("azure-double starts")
}

fn valid_directory(password: &str) -> serde_json::Value {
    serde_json::json!({
        "tenants": [{
            "organization": {
                "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
                "displayName": "Home",
                "verifiedDomains": [{
                    "capabilities": "Email, OfficeCommunicationsOnline",
                    "isDefault": true,
                    "isInitial": true,
                    "name": "home.test",
                    "type": "Managed"
                }]
            },
            "users": [{
                "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
                "userPrincipalName": "member@home.test",
                "displayName": "Member",
                "accountEnabled": true,
                "mailNickname": "home-user",
                "passwordProfile": {
                    "password": password,
                    "forceChangePasswordNextSignIn": true
                }
            }],
            "groups": [{
                "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
                "displayName": "Administrators",
                "mailNickname": "administrators",
                "mailEnabled": false,
                "securityEnabled": true,
                "members": [{
                    "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb"
                }]
            }],
            "applications": [{
                "id": "d302a4d5-f369-4a90-97d8-43521d09c12e",
                "appId": "4011f379-f70e-4593-837d-9a40242fb760",
                "displayName": "Web app",
                "web": {
                    "redirectUris": ["http://localhost:5080/signin-oidc"]
                },
                "keyCredentials": [{
                    "keyId": "c0fd8166-d256-4c8a-9b82-d62dff44d8e5",
                    "type": "AsymmetricX509Cert",
                    "usage": "Verify"
                }],
                "requiredResourceAccess": [{
                    "resourceAppId": "00000003-0000-0000-c000-000000000000",
                    "resourceAccess": [{
                        "id": "df021288-bdef-4463-88db-98f22de89214",
                        "type": "Role"
                    }]
                }]
            }]
        }]
    })
}

#[test]
fn help_lists_groups_and_notice() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("<group> [<subgroup>] <command> [arguments]"));
    assert!(help.contains("Command groups:"));
    assert!(help.contains("portal") && help.contains("Run the Azure Double portal"));
    assert!(help.contains("--help") && help.contains("--version"));
    assert!(help.lines().any(|line| line.contains("test double")
        && line.contains("never stands in for Azure in production")));
    let default = run(&[]);
    assert_eq!(default.status.code(), Some(0));
    assert_eq!(default.stderr, b"");
    assert_eq!(default.stdout, help.as_bytes());
}

#[test]
fn version_output_is_machine_readable() {
    let output = run(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    assert_eq!(
        output.stdout,
        format!("azure-double {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
}

#[test]
fn closed_stdin_does_not_block() {
    for args in [&[][..], &["--help"], &["--version"], &["nonesuch"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_azure-double"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        drop(child.stdin.take());
        wait_within_five_seconds(&mut child, args);
    }
}

/// Waits for `child` to exit, and kills it and panics after five seconds.
#[expect(
    clippy::disallowed_methods,
    reason = "The test bounds a real child process, so it measures real elapsed time."
)]
fn wait_within_five_seconds(child: &mut Child, args: &[&str]) {
    let start = Instant::now();
    while child.try_wait().expect("azure-double status").is_none() {
        if start.elapsed() >= Duration::from_secs(5) {
            child.kill().expect("azure-double stops");
            child.wait().expect("azure-double exits");
            panic!("azure-double {args:?} did not exit within five seconds");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn unknown_command_is_actionable() {
    for (args, unexpected) in [
        (&["nonesuch"][..], "nonesuch"),
        (&["--bogus"], "--bogus"),
        (&["--help", "extra"], "extra"),
        (&["--version", "extra"], "extra"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(unexpected) && error.contains("azure-double --help"),
            "{error}"
        );
    }
}

#[test]
fn help_lists_the_start_command() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("start ")
                && line.contains("Run Azure Double on this machine.")),
        "{help}"
    );
    assert!(
        help.contains("Run 'azure-double start --help' for its options."),
        "{help}"
    );
}

#[test]
fn start_help_lists_each_listener_option_and_its_default() {
    let output = run(&["start", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(help.starts_with("Usage: azure-double start"), "{help}");
    for (option, default) in [
        ("--portal-port <port>", "7400"),
        ("--resource-manager-port <port>", "7401"),
        ("--authority-port <port>", "7402"),
        ("--graph-port <port>", "7403"),
        ("--key-vault-port <port>", "7404"),
    ] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(option))
            .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
        assert!(line.contains(&format!("Default: {default}.")), "{line}");
    }
    for expected in ["--output json", "127.0.0.1", "az cloud register", "Ctrl+C"] {
        assert!(help.contains(expected), "{expected}: {help}");
    }
}

#[test]
fn start_rejects_invalid_arguments_with_its_help() {
    for (args, expected) in [
        (&["start", "--bogus"][..], "Unexpected argument \"--bogus\""),
        (&["start", "extra"], "Unexpected argument \"extra\""),
        (
            &["start", "--portal-port"],
            "Missing a value for \"--portal-port\"",
        ),
        (
            &["start", "--graph-port", "70000"],
            "Invalid port \"70000\"",
        ),
        (&["start", "--authority-port", "-1"], "Invalid port \"-1\""),
        (
            &["start", "--resource-manager-port", "x"],
            "Invalid port \"x\"",
        ),
        (
            &["start", "--output", "xml"],
            "Unsupported output format \"xml\"",
        ),
        (
            &[
                "start",
                "--portal-port",
                "7411",
                "--resource-manager-port",
                "7411",
            ],
            "--portal-port and --resource-manager-port both choose port \"7411\"",
        ),
        (
            &["start", "--graph-port", "7400"],
            "--portal-port and --graph-port both choose port \"7400\"",
        ),
        (
            &["start", "--key-vault-port", "7403"],
            "--graph-port and --key-vault-port both choose port \"7403\"",
        ),
        (
            &["start", "--key-vault-port", "vault"],
            "Invalid port \"vault\"",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert_eq!(
            String::from_utf8(output.stderr).expect("error is UTF-8"),
            format!("{expected}. Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
    }
}

#[test]
fn portal_help_lists_start_options() {
    for args in [
        &["portal"][..],
        &["portal", "--help"],
        &["portal", "start", "--help"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let help = String::from_utf8(output.stdout).expect("help is UTF-8");
        for expected in [
            "azure-double portal start",
            "--port <port>",
            "--output json",
        ] {
            assert!(help.contains(expected), "{args:?}: {help}");
        }
    }
}

#[test]
fn portal_rejects_invalid_arguments_with_group_help() {
    for (args, unexpected) in [
        (&["portal", "nonesuch"][..], "nonesuch"),
        (&["portal", "start", "--port", "65536"], "65536"),
        (&["portal", "start", "--port"], "--port"),
        (&["portal", "start", "--output", "yaml"], "yaml"),
        (&["portal", "start", "extra"], "extra"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let error = String::from_utf8(output.stderr).expect("error is UTF-8");
        assert!(
            error.contains(unexpected) && error.contains("azure-double portal --help"),
            "{args:?}: {error}"
        );
    }
}

#[test]
fn directory_check_reports_counts_for_valid_configuration() {
    let password = format!(
        "directory-check-{}-{}",
        std::process::id(),
        NEXT_DIRECTORY_FILE.load(Ordering::Relaxed)
    );
    let file = DirectoryFile::from_value(&valid_directory(&password));
    let output = run_directory_check(&file);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("success output is JSON");
    assert_eq!(report["valid"], true);
    assert_eq!(report["tenants"], 1);
    assert_eq!(report["users"], 1);
    assert_eq!(report["groups"], 1);
    assert_eq!(report["applications"], 1);
    assert!(!String::from_utf8_lossy(&output.stdout).contains(&password));
}

/// Collects every string value in `value`, skipping blank strings, which any message contains.
fn string_values(value: &serde_json::Value, values: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) if !text.trim().is_empty() => values.push(text.clone()),
        serde_json::Value::Array(items) => {
            for item in items {
                string_values(item, values);
            }
        }
        serde_json::Value::Object(fields) => {
            for field in fields.values() {
                string_values(field, values);
            }
        }
        _ => {}
    }
}

/// Checks that `directory check` rejects `directory` with exit status 1, exactly the `expected`
/// errors, and a standard error that repeats none of the file's string values.
fn assert_rejected(case: &str, directory: &serde_json::Value, expected: &[&str]) {
    let file = DirectoryFile::from_value(directory);
    let output = run_directory_check(&file);

    assert_eq!(output.status.code(), Some(1), "{case}");
    assert_eq!(output.stdout, b"", "{case}");
    let error = String::from_utf8_lossy(&output.stderr);
    let report: serde_json::Value =
        serde_json::from_slice(&output.stderr).expect("failure output is JSON");
    assert_eq!(
        report,
        serde_json::json!({ "valid": false, "errors": expected }),
        "{case}"
    );
    let mut values = Vec::new();
    string_values(directory, &mut values);
    for value in values {
        assert!(
            !error.contains(&value),
            "{case}: standard error repeats {value:?}: {error}"
        );
    }
}

/// A second tenant whose users, groups, and applications reuse the first tenant's IDs, which
/// is allowed because those IDs only need to be unique in their own tenant.
fn second_tenant(directory: &serde_json::Value, id: &str, domain: &str) -> serde_json::Value {
    let mut tenant = directory["tenants"][0].clone();
    tenant["organization"]["id"] = serde_json::json!(id);
    tenant["organization"]["verifiedDomains"][0]["name"] = serde_json::json!(domain);
    tenant
}

#[test]
fn directory_check_rejects_broken_membership_without_leaking_values() {
    let mut directory = valid_directory("broken-membership-password");
    directory["tenants"][0]["groups"][0]["members"][0]["id"] =
        serde_json::json!("1357d8f2-ac4a-451d-8017-ea8d6c296fb8");

    assert_rejected(
        "member ID that no user or group has",
        &directory,
        &["tenants[0].groups[0].members[0].id: no user or group has this ID"],
    );
}

#[test]
fn directory_check_accepts_ids_that_differ_only_across_tenants() {
    let mut directory = valid_directory("second-tenant-password");
    let tenant = second_tenant(
        &directory,
        "0b8d2f3e-5a41-4c7e-9d26-1f0a8b7c6e54",
        "away.test",
    );
    directory["tenants"].as_array_mut().unwrap().push(tenant);
    directory["tenants"][0]["groups"][0]["members"] = serde_json::json!([
        {"id": "E89B2E30-8B27-434E-886E-AB6C6DED30CB"},
        {"id": "3b200c10-c256-4a6e-ab17-77b4b5825602"}
    ]);
    let file = DirectoryFile::from_value(&directory);
    let output = run_directory_check(&file);

    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    assert_eq!(output.stderr, b"");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("success output is JSON");
    assert_eq!(
        report,
        serde_json::json!({
            "valid": true, "tenants": 2, "users": 2, "groups": 2, "applications": 2
        })
    );
}

#[test]
fn directory_check_rejects_a_misspelled_field() {
    let mut directory = valid_directory("misspelled-field-password");
    directory["tenants"][0]["users"][0]["acountEnabled"] = serde_json::json!(false);

    assert_rejected(
        "misspelled accountEnabled",
        &directory,
        &["tenants[0].users[0].acountEnabled: unknown field"],
    );
}

#[test]
fn directory_check_names_every_unknown_field_without_its_value() {
    let mut directory = valid_directory("unknown-fields-password");
    directory["extra"] = serde_json::json!("root-extra-value");
    let tenant = &mut directory["tenants"][0];
    tenant["domain"] = serde_json::json!("tenant-extra-value");
    tenant["users"][0]["password"] = serde_json::json!("user-extra-value");
    tenant["groups"][0]["visibility"] = serde_json::json!(["group-extra-value"]);
    tenant["applications"][0]["redirectUris"] =
        serde_json::json!(["application-extra-redirect-uri"]);
    tenant["applications"][0]["certificates"] =
        serde_json::json!([{ "value": "application-extra-value" }]);
    tenant["applications"][0]["graphApplicationPermissions"] =
        serde_json::json!(["permission-extra-value"]);

    assert_rejected(
        "unknown field on every object",
        &directory,
        &[
            "extra: unknown field",
            "tenants[0].domain: unknown field",
            "tenants[0].users[0].password: unknown field",
            "tenants[0].groups[0].visibility: unknown field",
            "tenants[0].applications[0].certificates: unknown field",
            "tenants[0].applications[0].graphApplicationPermissions: unknown field",
            "tenants[0].applications[0].redirectUris: unknown field",
        ],
    );

    directory["tenants"][0]["users"][0]["id"] = serde_json::json!(784);
    assert_rejected(
        "unknown fields before a rule violation",
        &directory,
        &[
            "extra: unknown field",
            "tenants[0].domain: unknown field",
            "tenants[0].users[0].password: unknown field",
            "tenants[0].users[0].id: expected a GUID string",
        ],
    );
}

/// An edit that breaks one rule in the valid directory.
type Edit = fn(&mut serde_json::Value);

/// Applies each edit to its own copy of the valid directory and checks that `directory check`
/// rejects the result with exactly the expected error.
fn assert_each_rejected(cases: &[(&str, Edit, &str)]) {
    for (case, edit, expected) in cases {
        let mut directory = valid_directory("rule-case-password");
        edit(&mut directory);
        assert_rejected(case, &directory, &[*expected]);
    }
}

/// Replaces the value at the JSON `pointer`.
fn set(directory: &mut serde_json::Value, pointer: &str, value: serde_json::Value) {
    *directory.pointer_mut(pointer).expect("pointer exists") = value;
}

/// Removes `field` from the object at the JSON `pointer`.
fn without(directory: &mut serde_json::Value, pointer: &str, field: &str) {
    let object = directory
        .pointer_mut(pointer)
        .and_then(serde_json::Value::as_object_mut);
    drop(object.expect("pointer names an object").remove(field));
}

/// Appends `value` to the array at the JSON `pointer`.
fn push(directory: &mut serde_json::Value, pointer: &str, value: serde_json::Value) {
    let array = directory
        .pointer_mut(pointer)
        .and_then(serde_json::Value::as_array_mut);
    array.expect("pointer names an array").push(value);
}

#[test]
fn directory_check_rejects_each_root_rule_by_field_path() {
    assert_each_rejected(&[
        (
            "document that is not an object",
            |d| *d = serde_json::json!(["document-not-an-object"]),
            "document: expected an object",
        ),
        (
            "missing tenants",
            |d| without(d, "", "tenants"),
            "tenants: required field is missing",
        ),
        (
            "tenants that is not an array",
            |d| set(d, "/tenants", serde_json::json!("tenants-not-an-array")),
            "tenants: expected an array",
        ),
        (
            "empty tenants",
            |d| set(d, "/tenants", serde_json::json!([])),
            "tenants: expected at least one tenant",
        ),
    ]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    clippy::semicolon_if_nothing_returned,
    reason = "Keep the complete per-field rejection matrix explicit in one table."
)]
fn directory_check_rejects_each_tenant_rule_by_field_path() {
    assert_each_rejected(&[
        (
            "tenant that is not an object",
            |d| set(d, "/tenants/0", serde_json::json!("not-an-object")),
            "tenants[0]: expected an object",
        ),
        (
            "organization that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/organization",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].organization: expected an object",
        ),
        (
            "organization ID that is not a string",
            |d| set(d, "/tenants/0/organization/id", serde_json::json!(784)),
            "tenants[0].organization.id: expected a GUID string",
        ),
        (
            "organization ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/id",
                    serde_json::json!("tenant-id-not-a-guid"),
                )
            },
            "tenants[0].organization.id: expected a GUID string",
        ),
        (
            "organization ID with a non-hex digit",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/id",
                    serde_json::json!("784a16c7-f35a-4302-aea4-6f8c3619f42g"),
                )
            },
            "tenants[0].organization.id: expected a GUID string",
        ),
        (
            "organization ID with a misplaced hyphen",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/id",
                    serde_json::json!("784a16c7f-35a-4302-aea4-6f8c3619f42c"),
                )
            },
            "tenants[0].organization.id: expected a GUID string",
        ),
        (
            "duplicate organization ID in another case",
            |d| {
                let tenant = second_tenant(d, "784A16C7-F35A-4302-AEA4-6F8C3619F42C", "away.test");
                push(d, "/tenants", tenant);
            },
            "tenants[1].organization.id: duplicate organization ID",
        ),
        (
            "missing verifiedDomains",
            |d| without(d, "/tenants/0/organization", "verifiedDomains"),
            "tenants[0].organization.verifiedDomains: required field is missing",
        ),
        (
            "verifiedDomains that is not an array",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/verifiedDomains",
                    serde_json::json!("not-an-array"),
                );
            },
            "tenants[0].organization.verifiedDomains: expected an array",
        ),
        (
            "organization without a verified domain",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/verifiedDomains",
                    serde_json::json!([]),
                )
            },
            "tenants[0].organization.verifiedDomains: expected at least one domain",
        ),
        (
            "verified domain that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/verifiedDomains/0",
                    serde_json::json!("not-an-object"),
                );
            },
            "tenants[0].organization.verifiedDomains[0]: expected an object",
        ),
        (
            "missing verified domain name",
            |d| without(d, "/tenants/0/organization/verifiedDomains/0", "name"),
            "tenants[0].organization.verifiedDomains[0].name: required field is missing",
        ),
        (
            "blank verified domain name",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/verifiedDomains/0/name",
                    serde_json::json!(" \t "),
                )
            },
            "tenants[0].organization.verifiedDomains[0].name: expected a non-empty string",
        ),
        (
            "duplicate verified domain in another case",
            |d| {
                let tenant = second_tenant(d, "0b8d2f3e-5a41-4c7e-9d26-1f0a8b7c6e54", "HOME.TEST");
                push(d, "/tenants", tenant);
            },
            "tenants[1].organization.verifiedDomains[0].name: duplicate verified domain",
        ),
        (
            "blank organization display name",
            |d| {
                set(
                    d,
                    "/tenants/0/organization/displayName",
                    serde_json::json!(""),
                )
            },
            "tenants[0].organization.displayName: expected a non-empty string",
        ),
        (
            "missing organization display name",
            |d| without(d, "/tenants/0/organization", "displayName"),
            "tenants[0].organization.displayName: required field is missing",
        ),
        (
            "users that is not an array",
            |d| set(d, "/tenants/0/users", serde_json::json!("not-an-array")),
            "tenants[0].users: expected an array",
        ),
        (
            "missing groups",
            |d| without(d, "/tenants/0", "groups"),
            "tenants[0].groups: required field is missing",
        ),
        (
            "applications that is not an array",
            |d| set(d, "/tenants/0/applications", serde_json::json!({})),
            "tenants[0].applications: expected an array",
        ),
    ]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    clippy::semicolon_if_nothing_returned,
    reason = "Keep the complete per-field rejection matrix explicit in one table."
)]
fn directory_check_rejects_each_user_rule_by_field_path() {
    assert_each_rejected(&[
        (
            "user that is not an object",
            |d| set(d, "/tenants/0/users/0", serde_json::json!("not-an-object")),
            "tenants[0].users[0]: expected an object",
        ),
        (
            "user ID that is not a string",
            |d| set(d, "/tenants/0/users/0/id", serde_json::json!(784)),
            "tenants[0].users[0].id: expected a GUID string",
        ),
        (
            "user ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/id",
                    serde_json::json!("user-id-not-a-guid"),
                )
            },
            "tenants[0].users[0].id: expected a GUID string",
        ),
        (
            "duplicate user ID in another case",
            |d| {
                let mut user = d["tenants"][0]["users"][0].clone();
                user["id"] = serde_json::json!("E89B2E30-8B27-434E-886E-AB6C6DED30CB");
                push(d, "/tenants/0/users", user);
            },
            "tenants[0].users[1].id: duplicate object ID",
        ),
        (
            "blank user principal name",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/userPrincipalName",
                    serde_json::json!("   "),
                )
            },
            "tenants[0].users[0].userPrincipalName: expected a non-empty string",
        ),
        (
            "missing user display name",
            |d| without(d, "/tenants/0/users/0", "displayName"),
            "tenants[0].users[0].displayName: required field is missing",
        ),
        (
            "accountEnabled that is not a boolean",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/accountEnabled",
                    serde_json::json!("true"),
                )
            },
            "tenants[0].users[0].accountEnabled: expected a boolean",
        ),
        (
            "missing accountEnabled",
            |d| without(d, "/tenants/0/users/0", "accountEnabled"),
            "tenants[0].users[0].accountEnabled: required field is missing",
        ),
        (
            "missing mailNickname",
            |d| without(d, "/tenants/0/users/0", "mailNickname"),
            "tenants[0].users[0].mailNickname: required field is missing",
        ),
        (
            "missing passwordProfile",
            |d| without(d, "/tenants/0/users/0", "passwordProfile"),
            "tenants[0].users[0].passwordProfile: required field is missing",
        ),
        (
            "passwordProfile that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/passwordProfile",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].users[0].passwordProfile: expected an object",
        ),
        (
            "password that is not a string",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/passwordProfile/password",
                    serde_json::json!({ "value": "password-in-an-object" }),
                )
            },
            "tenants[0].users[0].passwordProfile.password: expected a string",
        ),
        (
            "blank password",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/passwordProfile/password",
                    serde_json::json!("\n"),
                )
            },
            "tenants[0].users[0].passwordProfile.password: expected a non-empty string",
        ),
        (
            "password profile flag that is not a boolean",
            |d| {
                set(
                    d,
                    "/tenants/0/users/0/passwordProfile/forceChangePasswordNextSignIn",
                    serde_json::json!("true"),
                )
            },
            "tenants[0].users[0].passwordProfile.forceChangePasswordNextSignIn: expected a boolean",
        ),
    ]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    clippy::semicolon_if_nothing_returned,
    reason = "Keep the complete per-field rejection matrix explicit in one table."
)]
fn directory_check_rejects_each_group_rule_by_field_path() {
    assert_each_rejected(&[
        (
            "group that is not an object",
            |d| set(d, "/tenants/0/groups/0", serde_json::json!("not-an-object")),
            "tenants[0].groups[0]: expected an object",
        ),
        (
            "group ID that is not a string",
            |d| set(d, "/tenants/0/groups/0/id", serde_json::json!(784)),
            "tenants[0].groups[0].id: expected a GUID string",
        ),
        (
            "group ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/id",
                    serde_json::json!("group-id-not-a-guid"),
                )
            },
            "tenants[0].groups[0].id: expected a GUID string",
        ),
        (
            "group ID that a user has",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/id",
                    serde_json::json!("E89B2E30-8B27-434E-886E-AB6C6DED30CB"),
                )
            },
            "tenants[0].groups[0].id: duplicate object ID",
        ),
        (
            "blank group display name",
            |d| set(d, "/tenants/0/groups/0/displayName", serde_json::json!(" ")),
            "tenants[0].groups[0].displayName: expected a non-empty string",
        ),
        (
            "missing mail nickname",
            |d| without(d, "/tenants/0/groups/0", "mailNickname"),
            "tenants[0].groups[0].mailNickname: required field is missing",
        ),
        (
            "missing mailEnabled",
            |d| without(d, "/tenants/0/groups/0", "mailEnabled"),
            "tenants[0].groups[0].mailEnabled: required field is missing",
        ),
        (
            "mailEnabled that is a string",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/mailEnabled",
                    serde_json::json!("not-a-boolean"),
                )
            },
            "tenants[0].groups[0].mailEnabled: expected a boolean",
        ),
        (
            "missing securityEnabled",
            |d| without(d, "/tenants/0/groups/0", "securityEnabled"),
            "tenants[0].groups[0].securityEnabled: required field is missing",
        ),
        (
            "securityEnabled that is a string",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/securityEnabled",
                    serde_json::json!("true"),
                )
            },
            "tenants[0].groups[0].securityEnabled: expected a boolean",
        ),
        (
            "members that is not an array",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/members",
                    serde_json::json!("not-an-array"),
                )
            },
            "tenants[0].groups[0].members: expected an array",
        ),
        (
            "member that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/members/0",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].groups[0].members[0]: expected an object",
        ),
        (
            "member ID that is not a string",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/members/0/id",
                    serde_json::json!(784),
                )
            },
            "tenants[0].groups[0].members[0].id: expected a GUID string",
        ),
        (
            "member ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/members/0/id",
                    serde_json::json!("member-not-a-guid"),
                )
            },
            "tenants[0].groups[0].members[0].id: expected a GUID string",
        ),
        (
            "members as bare IDs instead of directory-object references",
            |d| {
                set(
                    d,
                    "/tenants/0/groups/0/members",
                    serde_json::json!(["e89b2e30-8b27-434e-886e-ab6c6ded30cb"]),
                )
            },
            "tenants[0].groups[0].members[0]: expected an object",
        ),
        (
            "member from another tenant",
            |d| {
                let away_user = "9f4c1d7a-2b3e-4a5f-8c6d-7e8f9a0b1c2d";
                let mut tenant =
                    second_tenant(d, "0b8d2f3e-5a41-4c7e-9d26-1f0a8b7c6e54", "away.test");
                tenant["users"][0]["id"] = serde_json::json!(away_user);
                tenant["groups"][0]["members"] = serde_json::json!([]);
                push(d, "/tenants", tenant);
                set(
                    d,
                    "/tenants/0/groups/0/members/0/id",
                    serde_json::json!(away_user),
                );
            },
            "tenants[0].groups[0].members[0].id: no user or group has this ID",
        ),
    ]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    clippy::semicolon_if_nothing_returned,
    reason = "Keep the complete per-field rejection matrix explicit in one table."
)]
fn directory_check_rejects_each_application_rule_by_field_path() {
    assert_each_rejected(&[
        (
            "application that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].applications[0]: expected an object",
        ),
        (
            "missing application object ID",
            |d| without(d, "/tenants/0/applications/0", "id"),
            "tenants[0].applications[0].id: required field is missing",
        ),
        (
            "application object ID that is not a string",
            |d| set(d, "/tenants/0/applications/0/id", serde_json::json!(784)),
            "tenants[0].applications[0].id: expected a GUID string",
        ),
        (
            "missing application client ID",
            |d| without(d, "/tenants/0/applications/0", "appId"),
            "tenants[0].applications[0].appId: required field is missing",
        ),
        (
            "application ID that is not a string",
            |d| set(d, "/tenants/0/applications/0/appId", serde_json::json!(784)),
            "tenants[0].applications[0].appId: expected a GUID string",
        ),
        (
            "application client ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/appId",
                    serde_json::json!("app-id-not-a-guid"),
                )
            },
            "tenants[0].applications[0].appId: expected a GUID string",
        ),
        (
            "blank application client ID",
            |d| set(d, "/tenants/0/applications/0/appId", serde_json::json!(" ")),
            "tenants[0].applications[0].appId: expected a GUID string",
        ),
        (
            "duplicate application ID in another case",
            |d| {
                let mut application = d["tenants"][0]["applications"][0].clone();
                application["appId"] = serde_json::json!("4011F379-F70E-4593-837D-9A40242FB760");
                push(d, "/tenants/0/applications", application);
            },
            "tenants[0].applications[1].appId: duplicate application ID",
        ),
        (
            "blank application display name",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/displayName",
                    serde_json::json!("\t"),
                )
            },
            "tenants[0].applications[0].displayName: expected a non-empty string",
        ),
        (
            "redirect URI that is blank",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/web/redirectUris/0",
                    serde_json::json!(" "),
                )
            },
            "tenants[0].applications[0].web.redirectUris[0]: expected a non-empty string",
        ),
        (
            "web that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/web",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].applications[0].web: expected an object",
        ),
        (
            "redirectUris outside the web object",
            |d| {
                d["tenants"][0]["applications"][0]["redirectUris"] =
                    serde_json::json!(["https://example.test/callback"]);
            },
            "tenants[0].applications[0].redirectUris: unknown field",
        ),
        (
            "key credentials that are not an array",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/keyCredentials",
                    serde_json::json!("not-an-array"),
                )
            },
            "tenants[0].applications[0].keyCredentials: expected an array",
        ),
        (
            "key credential that is not an object",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/keyCredentials/0",
                    serde_json::json!("not-an-object"),
                )
            },
            "tenants[0].applications[0].keyCredentials[0]: expected an object",
        ),
        (
            "key credential ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/keyCredentials/0/keyId",
                    serde_json::json!("not-a-guid"),
                )
            },
            "tenants[0].applications[0].keyCredentials[0].keyId: expected a GUID string",
        ),
        (
            "key credential type that is not a string",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/keyCredentials/0/type",
                    serde_json::json!(7),
                )
            },
            "tenants[0].applications[0].keyCredentials[0].type: expected a string",
        ),
        (
            "blank key credential usage",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/keyCredentials/0/usage",
                    serde_json::json!(" "),
                )
            },
            "tenants[0].applications[0].keyCredentials[0].usage: expected a non-empty string",
        ),
        (
            "required resource access with wrong type",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/requiredResourceAccess",
                    serde_json::json!("User.Read.All"),
                )
            },
            "tenants[0].applications[0].requiredResourceAccess: expected an array",
        ),
        (
            "resource access list that is not an array",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/requiredResourceAccess/0/resourceAccess",
                    serde_json::json!("User.Read.All"),
                )
            },
            "tenants[0].applications[0].requiredResourceAccess[0].resourceAccess: expected an array",
        ),
        (
            "resource access ID that is not a GUID",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/requiredResourceAccess/0/resourceAccess/0/id",
                    serde_json::json!("not-a-guid"),
                )
            },
            "tenants[0].applications[0].requiredResourceAccess[0].resourceAccess[0].id: expected a GUID string",
        ),
        (
            "resource access type outside the Graph values",
            |d| {
                set(
                    d,
                    "/tenants/0/applications/0/requiredResourceAccess/0/resourceAccess/0/type",
                    serde_json::json!("Application"),
                )
            },
            "tenants[0].applications[0].requiredResourceAccess[0].resourceAccess[0].type: expected Scope or Role",
        ),
    ]);
}
#[test]
fn directory_check_rejects_malformed_json_without_echoing_input() {
    let password = format!(
        "directory-check-{}-{}",
        std::process::id(),
        NEXT_DIRECTORY_FILE.load(Ordering::Relaxed)
    );
    let file = DirectoryFile::new(format!(r#"{{"password":"{password}""#).as_bytes());
    let output = run_directory_check(&file);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let error = String::from_utf8_lossy(&output.stderr);
    let report: serde_json::Value =
        serde_json::from_slice(&output.stderr).expect("failure output is JSON");
    assert_eq!(report["valid"], false);
    assert!(!error.contains(&password));
}

#[test]
fn directory_check_usage_errors_show_the_command_syntax() {
    for args in [&["directory"][..], &["directory", "check"]] {
        let output = run(args);

        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("azure-double directory check <file>"),
            "{:?}",
            output.stderr
        );
    }
}

#[test]
fn directory_help_lists_the_check_command() {
    let root_help = run(&["--help"]);
    assert_eq!(root_help.status.code(), Some(0));
    // The summaries align to the longest group name, so compare the row's words, not its padding.
    let help = String::from_utf8_lossy(&root_help.stdout);
    assert!(
        help.lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")
                == "directory Check directory configuration."),
        "{help}"
    );

    for args in [
        &["directory", "--help"][..],
        &["directory", "check", "--help"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(output.stderr, b"", "{args:?}");
        let help = String::from_utf8_lossy(&output.stdout);
        assert!(help.contains("Usage: azure-double directory"), "{help}");
        assert!(help.contains("check <file>"), "{help}");
    }
}

/// Checks that run the executable with its standard streams on a pseudo-terminal.
#[cfg(target_os = "linux")]
mod terminal {
    use super::{Command, Stdio, run};
    use std::fs;
    use std::path::{Path, PathBuf};

    const ESCAPE: u8 = 0x1b;

    struct Terminal {
        status: Option<i32>,
        shown: Vec<u8>,
    }

    /// Runs a shell command on a pseudo-terminal that `script` from util-linux creates. The
    /// command finds the executable in `$AZURE_DOUBLE`. Returns the exit status and the bytes the
    /// terminal displayed, without the terminal's carriage returns.
    fn run_on_terminal(command: &str, env: &[(&str, &str)]) -> Terminal {
        let output = Command::new("script")
            .args(["--quiet", "--return", "--command", command, "/dev/null"])
            .env("AZURE_DOUBLE", env!("CARGO_BIN_EXE_azure-double"))
            .env("SHELL", "/bin/sh")
            .env_remove("NO_COLOR")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output()
            .expect("script from util-linux starts");
        let shown = output.stdout.into_iter().filter(|&byte| byte != b'\r');
        Terminal {
            status: output.status.code(),
            shown: shown.collect(),
        }
    }

    /// Runs a shell command on a pseudo-terminal, expects success, and returns what it showed.
    fn show(command: &str, env: &[(&str, &str)]) -> Vec<u8> {
        let terminal = run_on_terminal(command, env);
        assert_eq!(terminal.status, Some(0), "{command}");
        terminal.shown
    }

    /// The banner draws its art with block elements, which the help and errors never contain.
    fn has_banner_art(bytes: &[u8]) -> bool {
        String::from_utf8_lossy(bytes).contains(['▀', '▄', '█'])
    }

    fn temp_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
    }

    #[test]
    fn banner_only_on_terminal() {
        let terminal = show(r#""$AZURE_DOUBLE""#, &[]);
        assert!(has_banner_art(&terminal), "banner on the terminal");
        assert!(terminal.contains(&ESCAPE), "color on the terminal");

        let stderr_file = temp_file("banner_only_on_terminal.stderr");
        let stderr_path = stderr_file.to_str().unwrap();
        let terminal = show(r#""$AZURE_DOUBLE" 2>"$OUT""#, &[("OUT", stderr_path)]);
        let redirected = fs::read(&stderr_file).unwrap();
        for shown in [terminal, redirected] {
            assert!(!has_banner_art(&shown), "no banner art");
            assert!(!shown.contains(&ESCAPE), "no ANSI escape bytes");
        }
    }

    #[test]
    fn no_color_respected() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "1")]);
        assert!(!terminal.contains(&ESCAPE), "no ANSI escape bytes");
    }

    #[test]
    fn no_color_keeps_banner() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "1")]);
        let help = run(&["--help"]).stdout;
        let banner = terminal.strip_suffix(help.as_slice());
        assert!(
            banner.is_some_and(has_banner_art),
            "the banner, then the help:\n{}",
            String::from_utf8_lossy(&terminal)
        );
        assert!(!terminal.contains(&ESCAPE), "no ANSI escape bytes");
    }

    #[test]
    fn empty_no_color_keeps_color() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "")]);
        assert!(has_banner_art(&terminal), "banner on the terminal");
        assert!(terminal.contains(&ESCAPE), "color on the terminal");
    }

    #[test]
    fn banner_precedes_help() {
        let terminal = show(r#""$AZURE_DOUBLE""#, &[]);
        let help = run(&["--help"]).stdout;
        let banner = terminal.strip_suffix(help.as_slice());
        assert!(
            banner.is_some_and(has_banner_art),
            "the banner, then the help:\n{}",
            String::from_utf8_lossy(&terminal)
        );
    }

    #[test]
    fn help_redirected_to_file_stays_plain() {
        let stdout_file = temp_file("help_redirected_to_file_stays_plain.stdout");
        let stdout_path = stdout_file.to_str().unwrap();
        let terminal = show(r#""$AZURE_DOUBLE" --help >"$OUT""#, &[("OUT", stdout_path)]);
        let redirected = fs::read(&stdout_file).unwrap();
        assert_eq!(
            redirected,
            run(&["--help"]).stdout,
            "the file holds the help"
        );
        assert!(
            !redirected.contains(&ESCAPE),
            "no ANSI escape bytes in the file"
        );
        assert!(has_banner_art(&terminal), "banner on the terminal");
    }

    #[test]
    fn usage_errors_on_terminal_show_only_the_error() {
        for args in [&["nonesuch"][..], &["--help", "extra"]] {
            let terminal = run_on_terminal(&format!(r#""$AZURE_DOUBLE" {}"#, args.join(" ")), &[]);
            assert_eq!(terminal.status, Some(2), "{args:?}");
            let error = run(args).stderr;
            assert_eq!(String::from_utf8_lossy(&error).lines().count(), 1);
            assert_eq!(
                terminal.shown,
                error,
                "{args:?} shows only the error:\n{}",
                String::from_utf8_lossy(&terminal.shown)
            );
        }
    }

    #[test]
    fn version_on_terminal_has_no_banner() {
        let terminal = show(r#""$AZURE_DOUBLE" --version"#, &[]);
        assert_eq!(
            terminal,
            format!("azure-double {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
        );
    }
}
