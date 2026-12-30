//! Writes an explicit, editable tenant seed for the Azure CLI without starting services or
//! configuring a client.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use azure_double_provider::Host;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::usage_error;
use serde_json::{Value, json};

use super::addressing::{ADDRESSING_OPTION, AddressingOptions, NAME_SUFFIX_OPTION, default_origin};

const HELP: &str = "\
Usage: azure-double init [--directory <directory>]
                         [--addressing localhost|named [--name-suffix <suffix>]]

Create tenant.json with a fictional tenant, application credential, service principals,
subscription, two users, and a group for signing in with the Azure CLI and running az ad.
Start with --seed <directory>/tenant.json and the same --addressing and --name-suffix, since
the Resource Manager and Microsoft Graph service principals are named for the audiences of the
cloud they choose. Microsoft Graph's is also named for its default address, on port 7403.
The directory defaults to .double and must not already exist.
The credentials are public test data. Never use them outside Azure Double.

Options:
  --directory <directory> Write the seed in a new directory.
  --addressing localhost|named
                          The addressing start uses. The default, localhost, names the public
                          cloud's audiences. named names Azure Double's own cloud's, under
                          the name suffix.
  --name-suffix <suffix>  With --addressing named, the name suffix, which ends in .localhost.
                          Defaults to azure-double.localhost.
  --help                  Show this help.
";
const HELP_COMMAND: &str = "azure-double init --help";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let mut directory = None;
    let mut addressing = AddressingOptions::default();
    while let Some(argument) = args.next() {
        match argument.to_str() {
            Some("--help") if directory.is_none() => {
                if let Some(extra) = args.next() {
                    return usage_error("Unexpected argument", &extra, HELP_COMMAND);
                }
                io::stdout().lock().write_all(HELP.as_bytes())?;
                return Ok(ExitCode::SUCCESS);
            }
            Some("--directory") if directory.is_none() => {
                let Some(path) = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.to_string_lossy().starts_with('-'))
                else {
                    return usage_error("Missing directory after", &argument, HELP_COMMAND);
                };
                directory = Some(PathBuf::from(path));
            }
            Some(option @ (ADDRESSING_OPTION | NAME_SUFFIX_OPTION)) => {
                let Some(value) = args.next() else {
                    return usage_error("Missing a value for", &argument, HELP_COMMAND);
                };
                let applied = if option == ADDRESSING_OPTION {
                    addressing.set_addressing(value.to_str())
                } else {
                    addressing.set_name_suffix(value.to_str())
                };
                if let Err(problem) = applied {
                    return usage_error(problem, &value, HELP_COMMAND);
                }
            }
            _ => return usage_error("Unexpected argument", &argument, HELP_COMMAND),
        }
    }
    let cloud = match addressing.profile() {
        Ok(cloud) => cloud,
        Err(problem) => {
            writeln!(
                io::stderr().lock(),
                "{problem} Run '{HELP_COMMAND}' for usage."
            )?;
            return Ok(ExitCode::from(2));
        }
    };
    let directory = directory.unwrap_or_else(|| PathBuf::from(".double"));
    match write(&directory, &seed(&cloud)) {
        Ok(path) => {
            writeln!(
                io::stdout().lock(),
                "{}",
                json!({"seed": path.to_string_lossy()})
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            writeln!(
                io::stderr().lock(),
                "Could not initialize {}: {error}. Use a new writable directory.",
                directory.to_string_lossy().escape_debug()
            )?;
            Ok(ExitCode::FAILURE)
        }
    }
}

fn write(directory: &std::path::Path, seed: &Value) -> io::Result<PathBuf> {
    fs::create_dir(directory)?;
    let path = directory.join("tenant.json");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    serde_json::to_writer_pretty(&mut file, seed)?;
    file.write_all(b"\n")?;
    Ok(path)
}

/// The seed, with Resource Manager's service principal under `cloud`'s Resource Manager
/// application ID and the Microsoft Graph service principal, named for each audience the service
/// accepts in `cloud`, with and without its final `/`, as the Azure CLI may ask for either. The
/// Azure CLI asks for a Graph token for the address its cloud registers, so Graph's is also named
/// for the address `start` serves it at by default. The application may read the seed's users and
/// groups, the first of whom is the group's one member.
fn seed(cloud: &CloudProfile) -> Value {
    let client = "33333333-3333-4333-8333-333333333333";
    let client_principal = "77777777-7777-4777-8777-777777777777";
    let arm = cloud.resource_manager_app_id;
    let mut names = vec![arm];
    names.extend(cloud.accepted_resource_manager_audiences());
    let graph = cloud.graph_app_id;
    let graph_principal = "99999999-9999-4999-8999-999999999999";
    let mut graph_names = vec![graph.to_owned()];
    graph_names.extend(
        cloud
            .accepted_graph_audiences()
            .into_iter()
            .filter(|audience| *audience != graph)
            .map(str::to_owned),
    );
    if let Some(origin) = default_origin(cloud, Host::Graph) {
        graph_names.extend([format!("{origin}/"), origin]);
    }
    let member = "bbbbbbbb-1111-4111-8111-111111111111";
    // The Graph permissions reference gives each application permission's ID:
    // https://learn.microsoft.com/en-us/graph/permissions-reference
    let read_users = "df021288-bdef-4463-88db-98f22de89214";
    let read_groups = "98830695-27a2-44f7-8c18-0c3ebc9698f6";
    json!({
        "organization": {
            "id": "11111111-1111-4111-8111-111111111111",
            "displayName": "Contoso",
            "verifiedDomains": [{"name": "contoso.example", "isDefault": true}]
        },
        "applications": [{
            "id": client, "appId": client, "displayName": "Azure CLI Test",
            "passwordCredentials": [{
                "keyId": "55555555-5555-4555-8555-555555555555",
                "secretText": "not-a-real-secret", "hint": "not",
                "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"
            }]
        }],
        "servicePrincipals": [
            {"id": client_principal, "appId": client},
            {
                "id": "88888888-8888-4888-8888-888888888888", "appId": arm,
                "servicePrincipalNames": names
            },
            {
                "id": graph_principal, "appId": graph,
                "servicePrincipalNames": graph_names,
                "appRoles": [
                    {
                        "id": read_users, "value": "User.Read.All",
                        "displayName": "Read all users' full profiles",
                        "allowedMemberTypes": ["Application"], "isEnabled": true
                    },
                    {
                        "id": read_groups, "value": "GroupMember.Read.All",
                        "displayName": "Read all group memberships",
                        "allowedMemberTypes": ["Application"], "isEnabled": true
                    }
                ]
            }
        ],
        "appRoleAssignments": [
            {
                "id": "eeeeeeee-1111-4111-8111-111111111111", "appRoleId": read_users,
                "principalId": client_principal, "resourceId": graph_principal
            },
            {
                "id": "eeeeeeee-2222-4222-8222-222222222222", "appRoleId": read_groups,
                "principalId": client_principal, "resourceId": graph_principal
            }
        ],
        "users": [
            {
                "id": member, "displayName": "Alex Example",
                "userPrincipalName": "alex@contoso.example", "accountEnabled": true
            },
            {
                "id": "bbbbbbbb-2222-4222-8222-222222222222", "displayName": "Blake Example",
                "userPrincipalName": "blake@contoso.example", "accountEnabled": true
            }
        ],
        "groups": [{
            "id": "cccccccc-1111-4111-8111-111111111111", "displayName": "Operators",
            "groupTypes": [], "mailEnabled": false, "mailNickname": "operators",
            "securityEnabled": true,
            "members@odata.bind": [format!("directoryObjects/{member}")]
        }],
        "subscriptions": [{
            "id": "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001",
            "subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
            "tenantId": "11111111-1111-4111-8111-111111111111", "state": "Enabled",
            "displayName": "Contoso Test",
            "subscriptionPolicies": {
                "locationPlacementId": "Internal_2014-09-01",
                "quotaId": "Internal_2014-09-01", "spendingLimit": "Off"
            }
        }]
    })
}
