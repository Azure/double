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
const TENANT_FIELDS: &[&str] = &["organization", "users", "groups", "applications"];
const ORGANIZATION_FIELDS: &[&str] = &["id", "displayName", "verifiedDomains"];
const VERIFIED_DOMAIN_FIELDS: &[&str] = &["capabilities", "isDefault", "isInitial", "name", "type"];
const USER_FIELDS: &[&str] = &[
    "id",
    "userPrincipalName",
    "displayName",
    "accountEnabled",
    "mailNickname",
    "passwordProfile",
];
const PASSWORD_PROFILE_FIELDS: &[&str] = &[
    "password",
    "forceChangePasswordNextSignIn",
    "forceChangePasswordNextSignInWithMfa",
];
const GROUP_FIELDS: &[&str] = &[
    "id",
    "displayName",
    "mailNickname",
    "mailEnabled",
    "securityEnabled",
    "members",
];
const MEMBER_FIELDS: &[&str] = &["id"];
const APPLICATION_FIELDS: &[&str] = &[
    "id",
    "appId",
    "displayName",
    "web",
    "keyCredentials",
    "requiredResourceAccess",
];
const WEB_FIELDS: &[&str] = &["redirectUris"];
const KEY_CREDENTIAL_FIELDS: &[&str] = &["keyId", "type", "usage"];
const REQUIRED_RESOURCE_ACCESS_FIELDS: &[&str] = &["resourceAppId", "resourceAccess"];
const RESOURCE_ACCESS_FIELDS: &[&str] = &["id", "type"];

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
    let mut organization_ids = HashSet::new();
    let mut verified_domains = HashSet::new();

    for (tenant_index, tenant) in tenants.iter().enumerate() {
        let tenant_path = format!("tenants[{tenant_index}]");
        let tenant = object(tenant, &tenant_path)?;
        unknown_fields(tenant, TENANT_FIELDS, &tenant_path, unknown);
        check_organization(
            tenant,
            &tenant_path,
            &mut organization_ids,
            &mut verified_domains,
            unknown,
        )?;
        let users = array_field(tenant, "users", &tenant_path)?;
        let groups = array_field(tenant, "groups", &tenant_path)?;
        let applications = array_field(tenant, "applications", &tenant_path)?;
        let mut object_ids = HashSet::new();
        check_users(users, &tenant_path, &mut object_ids, unknown)?;
        let memberships = check_groups(groups, &tenant_path, &mut object_ids, unknown)?;
        for (member_id, member_path) in memberships {
            if !object_ids.contains(&member_id) {
                return Err(format!("{member_path}: no user or group has this ID"));
            }
        }
        check_applications(applications, &tenant_path, unknown)?;

        counts.tenants += 1;
        counts.users += users.len();
        counts.groups += groups.len();
        counts.applications += applications.len();
    }

    Ok(counts)
}

fn check_organization(
    tenant: &serde_json::Map<String, Value>,
    tenant_path: &str,
    organization_ids: &mut HashSet<String>,
    verified_domains: &mut HashSet<String>,
    unknown: &mut Vec<String>,
) -> Result<(), String> {
    let path = field_path(tenant_path, "organization");
    let organization = object(field(tenant, "organization", tenant_path)?, &path)?;
    unknown_fields(organization, ORGANIZATION_FIELDS, &path, unknown);
    let id = guid_field(organization, "id", &path)?;
    if !organization_ids.insert(id.to_ascii_lowercase()) {
        return Err(format!("{path}.id: duplicate organization ID"));
    }
    non_empty_string_field(organization, "displayName", &path)?;

    let domains = array_field(organization, "verifiedDomains", &path)?;
    if domains.is_empty() {
        return Err(format!(
            "{path}.verifiedDomains: expected at least one domain"
        ));
    }
    for (index, domain) in domains.iter().enumerate() {
        let domain_path = format!("{path}.verifiedDomains[{index}]");
        let domain = object(domain, &domain_path)?;
        unknown_fields(domain, VERIFIED_DOMAIN_FIELDS, &domain_path, unknown);
        let name = non_empty_string_field(domain, "name", &domain_path)?;
        if !verified_domains.insert(name.to_ascii_lowercase()) {
            return Err(format!("{domain_path}.name: duplicate verified domain"));
        }
        string_field(domain, "capabilities", &domain_path)?;
        boolean_field(domain, "isDefault", &domain_path)?;
        boolean_field(domain, "isInitial", &domain_path)?;
        non_empty_string_field(domain, "type", &domain_path)?;
    }
    Ok(())
}

fn check_users(
    users: &[Value],
    tenant_path: &str,
    object_ids: &mut HashSet<String>,
    unknown: &mut Vec<String>,
) -> Result<(), String> {
    for (index, user) in users.iter().enumerate() {
        let path = format!("{tenant_path}.users[{index}]");
        let user = object(user, &path)?;
        unknown_fields(user, USER_FIELDS, &path, unknown);
        let id = guid_field(user, "id", &path)?;
        if !object_ids.insert(id.to_ascii_lowercase()) {
            return Err(format!("{path}.id: duplicate object ID"));
        }
        non_empty_string_field(user, "userPrincipalName", &path)?;
        non_empty_string_field(user, "displayName", &path)?;
        boolean_field(user, "accountEnabled", &path)?;
        non_empty_string_field(user, "mailNickname", &path)?;
        let profile_path = field_path(&path, "passwordProfile");
        let profile = object(field(user, "passwordProfile", &path)?, &profile_path)?;
        unknown_fields(profile, PASSWORD_PROFILE_FIELDS, &profile_path, unknown);
        non_empty_string_field(profile, "password", &profile_path)?;
        optional_boolean_field(profile, "forceChangePasswordNextSignIn", &profile_path)?;
        optional_boolean_field(
            profile,
            "forceChangePasswordNextSignInWithMfa",
            &profile_path,
        )?;
    }
    Ok(())
}

fn check_groups(
    groups: &[Value],
    tenant_path: &str,
    object_ids: &mut HashSet<String>,
    unknown: &mut Vec<String>,
) -> Result<Vec<(String, String)>, String> {
    let mut memberships = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let path = format!("{tenant_path}.groups[{index}]");
        let group = object(group, &path)?;
        unknown_fields(group, GROUP_FIELDS, &path, unknown);
        let id = guid_field(group, "id", &path)?;
        if !object_ids.insert(id.to_ascii_lowercase()) {
            return Err(format!("{path}.id: duplicate object ID"));
        }
        non_empty_string_field(group, "displayName", &path)?;
        non_empty_string_field(group, "mailNickname", &path)?;
        boolean_field(group, "mailEnabled", &path)?;
        boolean_field(group, "securityEnabled", &path)?;
        let members = array_field(group, "members", &path)?;
        for (index, member) in members.iter().enumerate() {
            let member_path = format!("{path}.members[{index}]");
            let member = object(member, &member_path)?;
            unknown_fields(member, MEMBER_FIELDS, &member_path, unknown);
            let id = guid_field(member, "id", &member_path)?;
            memberships.push((id.to_ascii_lowercase(), field_path(&member_path, "id")));
        }
    }
    Ok(memberships)
}

fn check_applications(
    applications: &[Value],
    tenant_path: &str,
    unknown: &mut Vec<String>,
) -> Result<(), String> {
    let mut application_ids = HashSet::new();
    for (index, application) in applications.iter().enumerate() {
        let path = format!("{tenant_path}.applications[{index}]");
        let application = object(application, &path)?;
        unknown_fields(application, APPLICATION_FIELDS, &path, unknown);
        guid_field(application, "id", &path)?;
        let app_id = guid_field(application, "appId", &path)?;
        if !application_ids.insert(app_id.to_ascii_lowercase()) {
            return Err(format!("{path}.appId: duplicate application ID"));
        }
        non_empty_string_field(application, "displayName", &path)?;
        let web_path = field_path(&path, "web");
        let web = object(field(application, "web", &path)?, &web_path)?;
        unknown_fields(web, WEB_FIELDS, &web_path, unknown);
        string_array_field(web, "redirectUris", &web_path)?;
        let credentials = array_field(application, "keyCredentials", &path)?;
        for (index, credential) in credentials.iter().enumerate() {
            let credential_path = format!("{path}.keyCredentials[{index}]");
            let credential = object(credential, &credential_path)?;
            unknown_fields(credential, KEY_CREDENTIAL_FIELDS, &credential_path, unknown);
            guid_field(credential, "keyId", &credential_path)?;
            non_empty_string_field(credential, "type", &credential_path)?;
            non_empty_string_field(credential, "usage", &credential_path)?;
        }

        let resources = array_field(application, "requiredResourceAccess", &path)?;
        for (index, resource) in resources.iter().enumerate() {
            let resource_path = format!("{path}.requiredResourceAccess[{index}]");
            let resource = object(resource, &resource_path)?;
            unknown_fields(
                resource,
                REQUIRED_RESOURCE_ACCESS_FIELDS,
                &resource_path,
                unknown,
            );
            non_empty_string_field(resource, "resourceAppId", &resource_path)?;
            let accesses = array_field(resource, "resourceAccess", &resource_path)?;
            for (index, access) in accesses.iter().enumerate() {
                let access_path = format!("{resource_path}.resourceAccess[{index}]");
                let access = object(access, &access_path)?;
                unknown_fields(access, RESOURCE_ACCESS_FIELDS, &access_path, unknown);
                guid_field(access, "id", &access_path)?;
                let kind = string_field(access, "type", &access_path)?;
                if !matches!(kind, "Scope" | "Role") {
                    return Err(format!("{access_path}.type: expected Scope or Role"));
                }
            }
        }
    }
    Ok(())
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

fn optional_boolean_field(
    value: &serde_json::Map<String, Value>,
    name: &str,
    parent: &str,
) -> Result<(), String> {
    if value.contains_key(name) {
        boolean_field(value, name, parent)?;
    }
    Ok(())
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
