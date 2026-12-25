//! A key vault, and an application that can use only its secrets.
//!
//! The application is an object of the subscription's Microsoft Entra tenant, and Azure keeps a
//! deleted vault for days, so deleting the run's resource group removes neither for good.

use std::error::Error;
use std::thread;
use std::time::Duration;

use super::{Names, REGION, Setting, TAG};

const GRAPH: &str = "https://graph.microsoft.com/v1.0";
/// The role that can manage a vault's secrets and nothing else.
const ROLE: &str = "Key Vault Secrets Officer";
/// How often a request is sent when Microsoft Entra doesn't know a new or deleted object yet.
const ATTEMPTS: usize = 12;
/// How often a search that finds nothing is sent, because Azure can take a while to list an object.
const SEARCHES: usize = 3;
const NOT_TAGGED: &str =
    "Something with this name doesn't have this run's tag, so the run left it alone.";
const PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

/// What a run created, or may have created.
#[derive(Default)]
pub(super) struct Made {
    /// Whether the run asked for the application, so it can exist when `application` is empty.
    started: bool,
    application: Option<String>,
    principal: Option<String>,
    vault: bool,
    /// The subscription's and the tenant's ID, and what an error shows instead.
    private: Vec<(String, &'static str)>,
}

impl Made {
    /// Returns `text` without the IDs of the subscription and the tenant.
    pub(super) fn hide(&self, text: &str) -> String {
        self.private
            .iter()
            .fold(text.to_owned(), |text, (id, shown)| text.replace(id, shown))
    }
}

/// Creates the application and the vault, and returns the settings with which a program uses them.
/// `made` holds what [`remove`] must delete, also when this fails.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: &mut Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    let Names { group, account, .. } = names;
    let ids = az(&[
        "account",
        "show",
        "--query",
        "join(' ', [id, tenantId])",
        "--output",
        "tsv",
    ])?;
    let (subscription, tenant) = ids
        .split_once(' ')
        .ok_or("The Azure CLI didn't return the subscription's and the tenant's ID.")?;
    made.private = vec![
        (subscription.to_owned(), "<subscription>"),
        (tenant.to_owned(), "<tenant>"),
    ];
    let (client, secret, principal) = create_application(az, names, made)?;
    let vault = az(&[
        "keyvault",
        "create",
        "--name",
        account,
        "--resource-group",
        group,
        "--location",
        REGION,
        "--retention-days",
        "7",
        "--enable-rbac-authorization",
        "true",
        "--tags",
        &tag(names),
        "--query",
        "join(' ', [id, properties.vaultUri])",
        "--output",
        "tsv",
    ])?;
    made.vault = true;
    let (scope, endpoint) = vault
        .split_once(' ')
        .ok_or("The Azure CLI didn't return the vault's ID and address.")?;
    retry(
        az,
        &[
            "role",
            "assignment",
            "create",
            "--role",
            ROLE,
            "--assignee-object-id",
            &principal,
            "--assignee-principal-type",
            "ServicePrincipal",
            "--scope",
            scope,
            "--output",
            "none",
        ],
    )?;
    Ok(vec![
        ("KEY_VAULT_ENDPOINT", endpoint.to_owned()),
        ("KEY_VAULT_AZURE_TENANT", tenant.to_owned()),
        ("KEY_VAULT_AZURE_CLIENT", client),
        ("KEY_VAULT_AZURE_SECRET", secret),
    ])
}

/// What the run puts on everything it creates. Its value is random on its own, so an object that
/// only has the run's name doesn't have it.
fn tag(names: &Names) -> String {
    format!("{TAG}={}", names.run)
}

/// Creates the application and its service principal. Returns the application's client ID and
/// secret, and the service principal's ID.
fn create_application(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: &mut Made,
) -> Result<(String, String, String), Box<dyn Error>> {
    made.started = true;
    let group = &names.group;
    let tag = tag(names);
    let body = format!(
        r#"{{"displayName":"{group}","signInAudience":"AzureADMyOrg","tags":["{tag}"],"passwordCredentials":[{{"displayName":"{group}"}}]}}"#
    );
    let application = az(&[
        "rest",
        "--method",
        "post",
        "--url",
        &format!("{GRAPH}/applications"),
        "--body",
        &body,
        "--query",
        "join(' ', [id, appId, passwordCredentials[0].secretText])",
        "--output",
        "tsv",
    ])?;
    let mut fields = application.splitn(3, ' ');
    let (Some(id), Some(client), Some(secret)) = (fields.next(), fields.next(), fields.next())
    else {
        return Err("The Azure CLI didn't return the application's IDs and secret.".into());
    };
    made.application = Some(id.to_owned());
    let principal = retry(
        az,
        &[
            "rest",
            "--method",
            "post",
            "--url",
            &format!("{GRAPH}/servicePrincipals"),
            "--body",
            &format!(r#"{{"appId":"{client}","tags":["{tag}"]}}"#),
            "--query",
            "id",
            "--output",
            "tsv",
        ],
    )?;
    made.principal = Some(principal.clone());
    Ok((client.to_owned(), secret.to_owned(), principal))
}

/// Deletes for good what [`create`] made. Call it after the resource group is deleted, because
/// Azure purges only a deleted vault. The error names everything that may still exist.
pub(super) fn remove(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: &Made,
) -> Result<(), String> {
    if !made.started {
        return Ok(());
    }
    let Names { group, account, .. } = names;
    let principal = delete_object(az, "servicePrincipals", names, made.principal.as_deref())
        .map_err(|error| {
            format!(
                "The service principal {group} may still exist in Microsoft Entra ID. If this run \
                 created it, delete it yourself. {error}"
            )
        });
    let application = delete_object(az, "applications", names, made.application.as_deref())
        .map_err(|error| {
            format!(
                "The application {group} may still exist in Microsoft Entra ID. If this run \
                 created it, delete its app registration yourself, and then delete it \
                 permanently. {error}"
            )
        });
    let vault = purge(az, names, made.vault).map_err(|error| {
        format!(
            "The deleted key vault {account} may still exist. If this run created it, purge it \
             yourself. {error}"
        )
    });
    let left: Vec<_> = [principal, application, vault]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if left.is_empty() {
        Ok(())
    } else {
        Err(left.join("\n"))
    }
}

/// Deletes an object, and then the deleted object that Microsoft Entra ID keeps for 30 days.
/// Without an ID, finds the object by the run's name, because a creation that failed on this side
/// can have succeeded in Azure. This deletes only an object with the run's tag, and leaves any
/// other alone.
fn delete_object(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    kind: &str,
    names: &Names,
    id: Option<&str>,
) -> Result<(), String> {
    let found = match id {
        Some(id) => format!("{id} {}", tag(names)),
        None => search(
            az,
            &[
                "rest",
                "--method",
                "get",
                "--url",
                &format!("{GRAPH}/{kind}?$filter=displayName eq '{}'", names.group),
                "--query",
                "value[].join(' ', [id, join(' ', tags)])",
                "--output",
                "tsv",
            ],
        )?,
    };
    let mut others = false;
    for object in found.lines() {
        let mut fields = object.split_whitespace();
        let Some(id) = fields.next() else { continue };
        if !fields.any(|field| field == tag(names)) {
            others = true;
            continue;
        }
        for url in [
            format!("{GRAPH}/{kind}/{id}"),
            format!("{GRAPH}/directory/deletedItems/{id}"),
        ] {
            retry(az, &["rest", "--method", "delete", "--url", &url])?;
        }
    }
    if others {
        Err(NOT_TAGGED.into())
    } else {
        Ok(())
    }
}

/// Purges the deleted vault. When creating it failed, Azure may still have created it, so this
/// purges only a vault with the run's tag, and leaves any other alone.
fn purge(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: bool,
) -> Result<(), String> {
    let vault = names.account.as_str();
    if !made {
        let deleted = search(
            az,
            &[
                "keyvault",
                "list-deleted",
                "--resource-type",
                "vault",
                "--query",
                &format!(
                    "[?name=='{vault}'].join('=', ['{TAG}', properties.tags.\"{TAG}\" || ''])"
                ),
                "--output",
                "tsv",
            ],
        )?;
        if deleted.is_empty() {
            return Ok(());
        }
        if deleted != tag(names) {
            return Err(NOT_TAGGED.into());
        }
    }
    let args = [
        "keyvault",
        "purge",
        "--name",
        vault,
        "--location",
        REGION,
        "--output",
        "none",
    ];
    retry(az, &args).map(drop)
}

/// Sends a search, and repeats it while it finds nothing.
fn search(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    args: &[&str],
) -> Result<String, String> {
    for _ in 1..SEARCHES {
        let found = az(args)?;
        if !found.is_empty() {
            return Ok(found);
        }
        thread::sleep(PAUSE);
    }
    az(args)
}

fn retry(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    args: &[&str],
) -> Result<String, String> {
    for _ in 1..ATTEMPTS {
        if let Ok(answer) = az(args) {
            return Ok(answer);
        }
        thread::sleep(PAUSE);
    }
    az(args)
}

#[cfg(test)]
mod tests;
