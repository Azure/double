//! `cargo xtask built-in-roles`: the record of Azure's built-in roles that Resource Manager serves.
//!
//! The record is generated from an export that `xtask/scripts/export-built-in-roles.ps1` makes.
//! It starts with a line that says when and from what the record was made, and holds one role per
//! line after that, in the order of the roles' GUIDs. The export decides what the record holds.
//! Learn's pages only check it, and the task prints each difference.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use azure_double_guid::Guid;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::input_cache::hex;
use crate::operations::replace;
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask built-in-roles <export> --learn <folder> [--output <file>]";

/// The record, relative to the workspace root.
const RECORD: &str = "crates/azure-double-arm/src/built-in-roles.jsonl";

/// The `api-version` an export is made at, whose permissions hold `condition`.
const API_VERSION: &str = "2022-05-01-preview";

/// The starts of a path that names something of the account that made the export, in lowercase.
const ACCOUNT_PATHS: [&str; 3] = [
    "/subscriptions",
    "/resourcegroups",
    "/providers/microsoft.management/managementgroups",
];

/// What the export script writes. A field it doesn't write, such as `createdBy`, is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Export {
    exported_on: String,
    api_version: String,
    roles: Vec<Role>,
}

/// The record's first line.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Header {
    exported_on: String,
    api_version: String,
    /// The SHA-256 of the export's bytes, in lowercase hexadecimal.
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "`roleName` is the property's name in Azure, next to `name`"
)]
struct Role {
    name: String,
    role_name: String,
    r#type: String,
    description: String,
    assignable_scopes: Vec<String>,
    permissions: Vec<Permission>,
    created_on: String,
    updated_on: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Permission {
    actions: Vec<String>,
    not_actions: Vec<String>,
    data_actions: Vec<String>,
    not_data_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition_version: Option<String>,
}

/// The parts of a role's JSON on a Learn page that the task compares.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LearnRole {
    name: String,
    role_name: String,
    permissions: Vec<Permission>,
}

/// Generates the record from an export, and prints how it differs from the record it replaces and
/// from Learn.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, a file can't be read or written, the export
/// holds something the record must not, or a Learn page's role can't be read.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let Arguments {
        export,
        learn,
        output,
    } = parse(args)?;
    let output = output.unwrap_or_else(|| workspace_root().join(RECORD));
    let bytes = read(&export)?;
    let (header, roles) =
        check_export(&bytes).map_err(|error| format!("{}: {error}", export.display()))?;
    let learn = learn_roles(&learn)?;
    let previous = if output.exists() {
        parse_record(&String::from_utf8(read(&output)?)?)
            .map_err(|error| format!("{}: {error}", output.display()))?
    } else {
        BTreeMap::new()
    };
    let report = report(&header, &roles, &previous, &learn);
    replace(&output, &record(&header, &roles)?)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    write!(io::stdout(), "{report}")?;
    Ok(())
}

#[derive(Debug, PartialEq)]
struct Arguments {
    export: PathBuf,
    learn: PathBuf,
    output: Option<PathBuf>,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Arguments, String> {
    let mut args = args.into_iter();
    let (mut export, mut learn, mut output) = (None, None, None);
    while let Some(arg) = args.next() {
        let (slot, value) = match arg.to_str() {
            Some("--learn") => (&mut learn, args.next()),
            Some("--output") => (&mut output, args.next()),
            Some(option) if option.starts_with('-') => {
                return Err(format!("unknown built-in-roles option: {option}\n{USAGE}"));
            }
            _ => (&mut export, Some(arg)),
        };
        let value = value.filter(|value| !value.is_empty()).ok_or(USAGE)?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(USAGE.to_owned());
        }
    }
    Ok(Arguments {
        export: export.ok_or(USAGE)?,
        learn: learn.ok_or(USAGE)?,
        output,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("could not read {}: {error}", path.display()))
}

/// Reads an export, and refuses one that isn't a list of built-in roles or that says anything
/// about the account that made it.
fn check_export(bytes: &[u8]) -> Result<(Header, BTreeMap<String, Role>), Box<dyn Error>> {
    let export: Export = serde_json::from_slice(bytes)?;
    if !is_date(&export.exported_on) {
        return Err(format!(
            "exportedOn is '{}', not a date such as 2027-01-31",
            export.exported_on
        )
        .into());
    }
    if export.api_version != API_VERSION {
        return Err(format!(
            "the export was made at api-version {}, not {API_VERSION}",
            export.api_version
        )
        .into());
    }
    if export.roles.is_empty() {
        return Err("the export holds no role".into());
    }
    let mut roles = BTreeMap::new();
    for mut role in export.roles {
        check_role(&role).map_err(|error| format!("role '{}' {error}", role.name))?;
        // The record's order and uniqueness, and the lookup by name, need one spelling of a GUID.
        role.name.make_ascii_lowercase();
        if let Some(twin) = roles.insert(role.name.clone(), role) {
            return Err(format!("two roles have the name '{}'", twin.name).into());
        }
    }
    let header = Header {
        exported_on: export.exported_on,
        api_version: export.api_version,
        sha256: hex(&Sha256::digest(bytes)),
    };
    Ok((header, roles))
}

fn check_role(role: &Role) -> Result<(), String> {
    if role.name.parse::<Guid>().is_err() {
        return Err("has a name that isn't a GUID".to_owned());
    }
    if role.r#type != "BuiltInRole" {
        return Err(format!("is a {}, not a BuiltInRole", role.r#type));
    }
    if let Some(scope) = role
        .assignable_scopes
        .iter()
        .find(|scope| is_account_path(scope))
    {
        return Err(format!("is assignable at an account's path, '{scope}'"));
    }
    if role
        .permissions
        .iter()
        .any(|permission| permission.condition.is_some() != permission.condition_version.is_some())
    {
        return Err("has a condition without a conditionVersion, or the reverse".to_owned());
    }
    Ok(())
}

fn is_account_path(scope: &str) -> bool {
    let scope = scope.to_ascii_lowercase();
    ACCOUNT_PATHS.iter().any(|path| {
        scope
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }) || scope.contains("/resourcegroups/")
}

/// Whether `text` has the form of a date, `yyyy-MM-dd`.
fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// The record's text: the header, then each role, one JSON object per line.
fn record(header: &Header, roles: &BTreeMap<String, Role>) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(header)? + "\n";
    for role in roles.values() {
        text.push_str(&serde_json::to_string(role)?);
        text.push('\n');
    }
    Ok(text)
}

/// The roles of a record that this task wrote.
fn parse_record(text: &str) -> Result<BTreeMap<String, Role>, serde_json::Error> {
    let mut lines = text.lines();
    serde_json::from_str::<Header>(lines.next().unwrap_or_default())?;
    lines
        .map(|line| {
            let role: Role = serde_json::from_str(line)?;
            Ok((role.name.to_ascii_lowercase(), role))
        })
        .collect()
}

/// The roles that the pages in `folder` define, by name. Each is a fenced `json` block.
fn learn_roles(folder: &Path) -> Result<BTreeMap<String, LearnRole>, Box<dyn Error>> {
    let mut pages = fs::read_dir(folder)
        .map_err(|error| format!("could not read {}: {error}", folder.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    pages.retain(|path| path.extension().is_some_and(|extension| extension == "md"));
    pages.sort();
    let mut roles = BTreeMap::new();
    for page in pages {
        let text = String::from_utf8(read(&page)?)?.replace("\r\n", "\n");
        for block in text.split("```json\n").skip(1) {
            let json = block.split("\n```").next().unwrap_or_default();
            let role: LearnRole = serde_json::from_str(json)
                .map_err(|error| format!("{}: a role's JSON: {error}", page.display()))?;
            roles.insert(role.name.to_ascii_lowercase(), role);
        }
    }
    if roles.is_empty() {
        return Err(format!("no page in {} defines a role", folder.display()).into());
    }
    Ok(roles)
}

/// What the record holds, how it differs from `previous`, and how it differs from Learn.
fn report(
    header: &Header,
    roles: &BTreeMap<String, Role>,
    previous: &BTreeMap<String, Role>,
    learn: &BTreeMap<String, LearnRole>,
) -> String {
    let name = |role: &Role| format!("{} ({})", role.role_name, role.name);
    let missing = |from: &BTreeMap<String, Role>, all: &BTreeMap<String, Role>| -> Vec<String> {
        all.iter()
            .filter(|(id, _)| !from.contains_key(*id))
            .map(|(_, role)| name(role))
            .collect()
    };
    let changed = roles
        .iter()
        .filter(|(id, role)| previous.get(*id).is_some_and(|previous| previous != *role))
        .map(|(_, role)| name(role))
        .collect();
    let not_exported = learn
        .iter()
        .filter(|(id, _)| !roles.contains_key(*id))
        .map(|(_, role)| format!("{} ({})", role.role_name, role.name))
        .collect();
    let different = roles
        .iter()
        .filter(|(id, role)| {
            learn
                .get(*id)
                .is_some_and(|learn| granted(&learn.permissions) != granted(&role.permissions))
        })
        .map(|(_, role)| name(role))
        .collect();
    let mut text = format!(
        "The record holds {} built-in roles, exported on {} at api-version {}.\n\
         The export's SHA-256 is {}.\n\
         Learn defines {} roles.\n",
        roles.len(),
        header.exported_on,
        header.api_version,
        header.sha256,
        learn.len()
    );
    for (title, names) in [
        ("Added to the record", missing(previous, roles)),
        ("Removed from the record", missing(roles, previous)),
        ("Changed in the record", changed),
        ("On Learn but not in the export", not_exported),
        ("With other permissions on Learn", different),
    ] {
        section(&mut text, title, names);
    }
    text
}

fn section(text: &mut String, title: &str, mut names: Vec<String>) {
    names.sort();
    let _ = writeln!(text, "{title}: {}", names.len());
    for name in names {
        let _ = writeln!(text, "  {name}");
    }
}

/// The permissions with each list of actions sorted and without repetition, which grant nothing.
fn granted(permissions: &[Permission]) -> Vec<Permission> {
    let mut permissions = permissions.to_vec();
    for permission in &mut permissions {
        for actions in [
            &mut permission.actions,
            &mut permission.not_actions,
            &mut permission.data_actions,
            &mut permission.not_data_actions,
        ] {
            actions.sort();
            actions.dedup();
        }
    }
    permissions
}

#[cfg(test)]
mod tests;
