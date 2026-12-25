//! A key vault, and an application that can use only its secrets.
//!
//! Azure keeps a deleted vault for days, so deleting the run's resource group doesn't remove it for
//! good.

use std::error::Error;

use super::entra::{self, Kind, NOT_TAGGED, create_application, retry, search, tag};
use super::{Names, REGION, Setting, TAG};

/// The role that can manage a vault's secrets and nothing else.
const ROLE: &str = "Key Vault Secrets Officer";

/// Whether a run created a vault.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Made {
    #[default]
    No,
    /// The run asked for it, and doesn't know whether Azure created it.
    Asked,
    Yes,
}

/// Creates the application and the vault, and returns the settings with which a program uses them.
/// `objects` and `made` hold what the run must delete, also when this fails.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    objects: &mut entra::Made,
    made: &mut Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    let tenant = entra::tenant(az, objects)?;
    objects.plan(Kind::ServicePrincipal, 1);
    objects.plan(Kind::Application, 1);
    let application = create_application(az, names, objects, &names.group)?;
    let endpoint = create_vault(az, names, &application.principal, made)?;
    Ok(vec![
        ("KEY_VAULT_ENDPOINT", endpoint),
        ("KEY_VAULT_AZURE_TENANT", tenant),
        ("KEY_VAULT_AZURE_CLIENT", application.client),
        ("KEY_VAULT_AZURE_SECRET", application.secret),
    ])
}

/// Creates the vault, gives the service principal with the ID `principal` the role on it, and
/// returns its address. `made` holds whether the run must delete it, also when this fails.
pub(super) fn create_vault(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    principal: &str,
    made: &mut Made,
) -> Result<String, Box<dyn Error>> {
    let Names { group, account, .. } = names;
    *made = Made::Asked;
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
    *made = Made::Yes;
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
            principal,
            "--assignee-principal-type",
            "ServicePrincipal",
            "--scope",
            scope,
            "--output",
            "none",
        ],
    )?;
    Ok(endpoint.to_owned())
}

/// Deletes for good the vault that [`create`] made. Call it after the resource group is deleted,
/// because Azure purges only a deleted vault. When creating it failed, Azure may still have created
/// it, so this purges only a vault with the run's tag, and leaves any other alone.
pub(super) fn remove(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    made: Made,
) -> Result<(), String> {
    let vault = names.account.as_str();
    let removed = match made {
        Made::No => Ok(()),
        Made::Asked => {
            find(az, names).and_then(|found| if found { purge(az, vault) } else { Ok(()) })
        }
        Made::Yes => purge(az, vault),
    };
    removed.map_err(|error| {
        format!(
            "The deleted key vault {vault} may still exist. If this run created it, purge it \
             yourself. {error}"
        )
    })
}

/// Returns whether Azure has the run's deleted vault. Fails if a vault with its name has another
/// tag.
fn find(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
) -> Result<bool, String> {
    let vault = names.account.as_str();
    let deleted = search(
        az,
        &[
            "keyvault",
            "list-deleted",
            "--resource-type",
            "vault",
            "--query",
            &format!("[?name=='{vault}'].join('=', ['{TAG}', properties.tags.\"{TAG}\" || ''])"),
            "--output",
            "tsv",
        ],
    )?;
    if deleted.is_empty() || deleted == tag(names) {
        Ok(!deleted.is_empty())
    } else {
        Err(NOT_TAGGED.into())
    }
}

fn purge(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    vault: &str,
) -> Result<(), String> {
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

#[cfg(test)]
mod tests;
