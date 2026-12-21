//! Writes an explicit, editable tenant seed for the Azure CLI without starting services or
//! configuring a client.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::usage_error;
use serde_json::{Value, json};

const HELP: &str = "\
Usage: azure-double init [--directory <directory>]

Create tenant.json with a fictional tenant, application credential, service principals,
and subscription for signing in with the Azure CLI. Start with --seed <directory>/tenant.json.
The directory defaults to .double and must not already exist.
The credentials are public test data. Never use them outside Azure Double.

Options:
  --directory <directory> Write the seed in a new directory.
  --help                  Show this help.
";
const HELP_COMMAND: &str = "azure-double init --help";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let mut directory = None;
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
            _ => return usage_error("Unexpected argument", &argument, HELP_COMMAND),
        }
    }
    let directory = directory.unwrap_or_else(|| PathBuf::from(".double"));
    match write(&directory) {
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

fn write(directory: &std::path::Path) -> io::Result<PathBuf> {
    fs::create_dir(directory)?;
    let path = directory.join("tenant.json");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    serde_json::to_writer_pretty(&mut file, &seed())?;
    file.write_all(b"\n")?;
    Ok(path)
}

fn seed() -> Value {
    let client = "33333333-3333-4333-8333-333333333333";
    let arm = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
    // The Azure CLI asks for a Resource Manager audience the default setup publishes, so the
    // seed names Resource Manager by each one the public profile accepts.
    let public = CloudProfile::public();
    let mut names = vec![arm];
    names.extend(public.accepted_resource_manager_audiences());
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
            {"id": "77777777-7777-4777-8777-777777777777", "appId": client},
            {
                "id": "88888888-8888-4888-8888-888888888888", "appId": arm,
                "servicePrincipalNames": names
            }
        ],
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
