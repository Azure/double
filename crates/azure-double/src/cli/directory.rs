use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use serde_json::{Value, json};

const HELP: &str = "\
Usage: azure-double directory <command> [arguments]

Commands:
  check <file>  Validate a directory configuration file.

Options:
  --help        Show this help.
";
const CHECK_USAGE: &str = "Usage: azure-double directory check <file>";

const ROOT_FIELDS: &[&str] = &["tenants"];
const TENANT_FIELDS: &[&str] = &[
    "id",
    "domain",
    "displayName",
    "users",
    "groups",
    "applications",
];
const USER_FIELDS: &[&str] = &["id", "userPrincipalName", "displayName", "password"];
const GROUP_FIELDS: &[&str] = &[
    "id",
    "displayName",
    "mailNickname",
    "securityEnabled",
    "members",
];
const APPLICATION_FIELDS: &[&str] = &[
    "appId",
    "displayName",
    "redirectUris",
    "certificates",
    "graphApplicationPermissions",
];

#[derive(Default)]
struct Counts {
    tenants: usize,
    users: usize,
    groups: usize,
    applications: usize,
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let mut args = args;
    let Some(command) = args.next() else {
        return usage_error("Missing directory command", None);
    };

    if command == "--help" {
        return help(args);
    }
    if command != "check" {
        return usage_error("Unknown directory command", Some(&command));
    }

    let Some(path) = args.next() else {
        return usage_error("Missing directory file", None);
    };
    if path == "--help" {
        return help(args);
    }
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", Some(&extra));
    }

    check_file(path)
}

fn help(mut args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", Some(&extra));
    }
    io::stdout().lock().write_all(HELP.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn usage_error(problem: &str, argument: Option<&OsStr>) -> io::Result<ExitCode> {
    let mut stderr = io::stderr().lock();
    if let Some(argument) = argument {
        let argument = argument.to_string_lossy();
        writeln!(
            stderr,
            "{problem} \"{}\". {CHECK_USAGE}",
            argument.escape_debug()
        )?;
    } else {
        writeln!(stderr, "{problem}. {CHECK_USAGE}")?;
    }
    Ok(ExitCode::from(2))
}

fn check_file(path: OsString) -> io::Result<ExitCode> {
    let Ok(input) = fs::read(path) else {
        return report_errors(&[
            "file: could not be read; check that it exists and is readable".to_owned(),
        ]);
    };
    let document = match serde_json::from_slice::<Value>(&input) {
        Ok(document) => document,
        Err(error) => {
            return report_errors(&[format!(
                "document: invalid JSON at line {} column {}",
                error.line(),
                error.column()
            )]);
        }
    };
    let counts = match validate_directory(&document) {
        Ok(counts) => counts,
        Err(errors) => return report_errors(&errors),
    };

    let report = json!({
        "valid": true,
        "tenants": counts.tenants,
        "users": counts.users,
        "groups": counts.groups,
        "applications": counts.applications
    });
    writeln!(io::stdout().lock(), "{report}")?;
    Ok(ExitCode::SUCCESS)
}

fn report_errors(errors: &[String]) -> io::Result<ExitCode> {
    let report = json!({
        "valid": false,
        "errors": errors
    });
    writeln!(io::stderr().lock(), "{report}")?;
    Ok(ExitCode::FAILURE)
}

/// Validates `document` and returns its counts, or its errors: each unknown field that the check
/// reached, by path, then the first rule that the document breaks.
fn validate_directory(document: &Value) -> Result<Counts, Vec<String>> {
    let mut unknown = Vec::new();
    match check_directory(document, &mut unknown) {
        Ok(counts) if unknown.is_empty() => Ok(counts),
        Ok(_) => Err(unknown),
        Err(error) => {
            unknown.push(error);
            Err(unknown)
        }
    }
}

fn check_directory(document: &Value, unknown: &mut Vec<String>) -> Result<Counts, String> {
    let root = object(document, "document")?;
    unknown_fields(root, ROOT_FIELDS, "", unknown);
    let tenants = array_field(root, "tenants", "")?;
    if tenants.is_empty() {
        return Err("tenants: expected at least one tenant".to_owned());
    }

    let mut counts = Counts::default();
    let mut tenant_ids = HashSet::new();
    let mut domains = HashSet::new();

    for (tenant_index, tenant) in tenants.iter().enumerate() {
        let tenant_path = format!("tenants[{tenant_index}]");
        let tenant = object(tenant, &tenant_path)?;
        unknown_fields(tenant, TENANT_FIELDS, &tenant_path, unknown);
        let id = guid_field(tenant, "id", &tenant_path)?;
        if !tenant_ids.insert(id.to_ascii_lowercase()) {
            return Err(format!("{tenant_path}.id: duplicate tenant ID"));
        }

        let domain = non_empty_string_field(tenant, "domain", &tenant_path)?;
        if !domains.insert(domain.to_ascii_lowercase()) {
            return Err(format!("{tenant_path}.domain: duplicate tenant domain"));
        }
        non_empty_string_field(tenant, "displayName", &tenant_path)?;

        let users = array_field(tenant, "users", &tenant_path)?;
        let groups = array_field(tenant, "groups", &tenant_path)?;
        let applications = array_field(tenant, "applications", &tenant_path)?;
        let mut object_ids = HashSet::new();

        for (user_index, user) in users.iter().enumerate() {
            let user_path = format!("{tenant_path}.users[{user_index}]");
            let user = object(user, &user_path)?;
            unknown_fields(user, USER_FIELDS, &user_path, unknown);
            let id = guid_field(user, "id", &user_path)?;
            if !object_ids.insert(id.to_ascii_lowercase()) {
                return Err(format!("{user_path}.id: duplicate object ID"));
            }
            non_empty_string_field(user, "userPrincipalName", &user_path)?;
            non_empty_string_field(user, "displayName", &user_path)?;
            non_empty_string_field(user, "password", &user_path)?;
        }

        let mut memberships = Vec::new();
        for (group_index, group) in groups.iter().enumerate() {
            let group_path = format!("{tenant_path}.groups[{group_index}]");
            let group = object(group, &group_path)?;
            unknown_fields(group, GROUP_FIELDS, &group_path, unknown);
            let id = guid_field(group, "id", &group_path)?;
            if !object_ids.insert(id.to_ascii_lowercase()) {
                return Err(format!("{group_path}.id: duplicate object ID"));
            }
            non_empty_string_field(group, "displayName", &group_path)?;
            non_empty_string_field(group, "mailNickname", &group_path)?;
            boolean_field(group, "securityEnabled", &group_path)?;
            let members = array_field(group, "members", &group_path)?;
            for (member_index, member) in members.iter().enumerate() {
                let member_path = format!("{group_path}.members[{member_index}]");
                let id = guid(member, &member_path)?;
                memberships.push((id.to_ascii_lowercase(), member_path));
            }
        }

        for (member_id, member_path) in memberships {
            if !object_ids.contains(&member_id) {
                return Err(format!("{member_path}: no user or group has this ID"));
            }
        }

        let mut application_ids = HashSet::new();
        for (application_index, application) in applications.iter().enumerate() {
            let application_path = format!("{tenant_path}.applications[{application_index}]");
            let application = object(application, &application_path)?;
            unknown_fields(application, APPLICATION_FIELDS, &application_path, unknown);
            let app_id = guid_field(application, "appId", &application_path)?;
            if !application_ids.insert(app_id.to_ascii_lowercase()) {
                return Err(format!(
                    "{application_path}.appId: duplicate application ID"
                ));
            }
            non_empty_string_field(application, "displayName", &application_path)?;
            string_array_field(application, "redirectUris", &application_path)?;
            string_array_field(application, "certificates", &application_path)?;
            string_array_field(
                application,
                "graphApplicationPermissions",
                &application_path,
            )?;
        }

        counts.tenants += 1;
        counts.users += users.len();
        counts.groups += groups.len();
        counts.applications += applications.len();
    }

    Ok(counts)
}

fn object<'a>(value: &'a Value, path: &str) -> Result<&'a serde_json::Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{path}: expected an object"))
}

/// Adds the path of each field in `value` that `known` doesn't name. The path names the field
/// but never its value.
fn unknown_fields(
    value: &serde_json::Map<String, Value>,
    known: &[&str],
    parent: &str,
    unknown: &mut Vec<String>,
) {
    for name in value.keys() {
        if !known.contains(&name.as_str()) {
            unknown.push(format!("{}: unknown field", field_path(parent, name)));
        }
    }
}

fn field<'a>(
    value: &'a serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<&'a Value, String> {
    value.get(name).ok_or_else(|| {
        let path = field_path(parent, name);
        format!("{path}: required field is missing")
    })
}

fn field_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}.{name}")
    }
}

fn array_field<'a>(
    value: &'a serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<&'a [Value], String> {
    let path = field_path(parent, name);
    field(value, name, parent)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{path}: expected an array"))
}

fn string_field<'a>(
    value: &'a serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<&'a str, String> {
    let path = field_path(parent, name);
    field(value, name, parent)?
        .as_str()
        .ok_or_else(|| format!("{path}: expected a string"))
}

fn non_empty_string_field<'a>(
    value: &'a serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<&'a str, String> {
    let path = field_path(parent, name);
    let content = string_field(value, name, parent)?;
    if content.trim().is_empty() {
        return Err(format!("{path}: expected a non-empty string"));
    }
    Ok(content)
}

fn boolean_field(
    value: &serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<bool, String> {
    let path = field_path(parent, name);
    field(value, name, parent)?
        .as_bool()
        .ok_or_else(|| format!("{path}: expected a boolean"))
}

fn guid_field<'a>(
    value: &'a serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<&'a str, String> {
    let path = field_path(parent, name);
    guid(field(value, name, parent)?, &path)
}

fn guid<'a>(value: &'a Value, path: &str) -> Result<&'a str, String> {
    let id = value
        .as_str()
        .ok_or_else(|| format!("{path}: expected a GUID string"))?;
    if !is_guid(id) {
        return Err(format!("{path}: expected a GUID string"));
    }
    Ok(id)
}

fn is_guid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23]
            .into_iter()
            .all(|index| bytes[index] == b'-')
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| [8, 13, 18, 23].contains(&index) || byte.is_ascii_hexdigit())
}

fn string_array_field(
    value: &serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<(), String> {
    let path = field_path(parent, name);
    let values = array_field(value, name, parent)?;
    for (index, value) in values.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let item = value
            .as_str()
            .ok_or_else(|| format!("{item_path}: expected a string"))?;
        if item.trim().is_empty() {
            return Err(format!("{item_path}: expected a non-empty string"));
        }
    }
    Ok(())
}
